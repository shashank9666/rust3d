use crate::{
    project::Project,
    sequence::{Interpolation, Pose},
};
use anyhow::{ensure, Context, Result};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hierarchy {
    pub parents: Vec<Option<usize>>,
    pub rest: Vec<[f32; 16]>,
    pub joints: Vec<usize>,
    pub bindings: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Socket {
    pub name: String,
    pub joint: usize,
    pub aim: Option<usize>,
    pub offset: Vec3,
    pub degrees: Vec3,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Skeleton {
    pub name: String,
    pub hierarchy: Hierarchy,
    pub hip_motion: bool,
    pub sockets: Vec<Socket>,
    /// Optional authoring names. Source nodes, bind pose and humanoid IDs remain unchanged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joint_aliases: BTreeMap<usize, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bone_lod: Option<BoneLod>,
}

pub(crate) const MAX_LOD_JOINTS: usize = 32;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoneLod {
    pub distance: f32,
    pub joints: Vec<usize>,
}

impl Default for BoneLod {
    fn default() -> Self {
        Self { distance: 20., joints: Vec::new() }
    }
}

impl Hierarchy {
    /// Source hierarchy nodes include non-skin helpers; traverse them to find
    /// skin joints in the branch rather than assuming contiguous node IDs.
    pub(crate) fn skin_branch(&self, root: usize) -> Vec<usize> {
        self.joints.iter().copied().filter(|&joint| {
            let mut cursor = Some(joint);
            while let Some(node) = cursor {
                if node == root { return true; }
                cursor = self.parents[node];
            }
            false
        }).collect()
    }
}

impl BoneLod {
    fn validate(&self, hierarchy: &Hierarchy) -> Result<()> {
        ensure!((1. ..=10000.).contains(&self.distance), "Bone LOD distance must be 1–10,000 m");
        ensure!(!self.joints.is_empty() && self.joints.len() <= MAX_LOD_JOINTS,
            "Choose between 1 and {MAX_LOD_JOINTS} joints for Bone LOD");
        ensure!(self.joints.windows(2).all(|pair| pair[0] < pair[1])
            && self.joints.iter().all(|node| hierarchy.joints.binary_search(node).is_ok()),
            "Bone LOD must contain unique, sorted skin joint IDs");
        for &joint in &self.joints {
            ensure!(hierarchy.skin_branch(joint).iter().all(|node| self.joints.binary_search(node).is_ok()),
                "Collapse whole skin branches so retained joints still have their original parent motion");
            let mut cursor = hierarchy.parents[joint];
            let mut found_parent = false;
            while let Some(node) = cursor {
                if hierarchy.joints.binary_search(&node).is_ok() && self.joints.binary_search(&node).is_err() {
                    found_parent = true;
                    break;
                }
                cursor = hierarchy.parents[node];
            }
            ensure!(found_parent, "Bone LOD cannot collapse root joints or branches without a retained skin ancestor");
        }
        Ok(())
    }
}

/// The far tier changes only deformation: rig state, sockets and edits remain full detail.
pub(crate) fn apply_bone_lod(
    profiles: &[Skeleton], rig: &crate::rig::Rig, eye: Vec3, world: Mat4, sample: &mut crate::rig::Sample,
) {
    sample.bone_lod.fill(None);
    let distance = eye.distance(world.w_axis.truncate());
    if !distance.is_finite() || !profiles.iter().any(|p| p.bone_lod.as_ref().is_some_and(|lod| distance >= lod.distance)) {
        return;
    }
    let hierarchy = rig.hierarchy();
    if let Some(lod) = profiles.iter()
        .find(|p| p.hierarchy == hierarchy)
        .and_then(|p| p.bone_lod.as_ref())
        .filter(|lod| distance >= lod.distance)
    {
        // Profiles pass validation on editing/loading. An over-limit list can
        // only come from a transient caller, and should never affect skinning.
        if let Some(out) = sample.bone_lod.get_mut(..lod.joints.len()) {
            out.iter_mut().zip(&lod.joints).for_each(|(out, &joint)| *out = Some(joint));
        }
    }
}

/// A persistent prop link. Targets are terminal nodes, not rig sources.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct LiveSocket {
    pub owner: usize,
    pub profile: usize,
    pub socket: String,
}

pub(crate) fn validate_live(seq: &crate::sequence::Sequence, actors: &[crate::project::Actor]) -> Result<()> {
    ensure!(seq.socket_attachments.len() <= 64, "Too many live socket attachments");
    for (&target, link) in &seq.socket_attachments {
        ensure!(target != link.owner && actors.get(target).is_some_and(|a| a.scene.is_none())
            && actors.get(link.owner).is_some_and(|a| a.scene.is_none())
            && !seq.socket_attachments.contains_key(&link.owner),
            "Invalid or nested live socket attachment");
        ensure!(seq.skeletons.get(link.profile).is_some_and(|profile| {
            profile.sockets.iter().any(|socket| socket.name == link.socket)
        }), "Live attachment refers to a missing socket");
    }
    Ok(())
}

pub(crate) fn attach_live(project: &mut Project, target: usize, owner: usize, profile: usize, socket: &str) -> Result<()> {
    let prop = project.actors.get(target).context("Choose a prop")?;
    let asset = &project.assets[prop.asset];
    ensure!(prop.scene.is_none() && prop.physics.is_none()
        && asset.builtin.is_none() && asset.mesh.rig.is_none(),
        "Live attachment requires a static mesh prop without physics");
    let driver = project.actors.get(owner).context("Choose a character")?;
    let rig = project.assets[driver.asset].mesh.rig.as_ref().context("Missing character rig")?;
    ensure!(project.sequence.skeletons.get(profile).is_some_and(|p| p.hierarchy == rig.hierarchy()),
        "Socket profile does not match the driving rig");
    ensure!(!project.sequence.socket_attachments.contains_key(&target),
        "Detach the prop's existing live socket first");
    let link = LiveSocket { owner, profile, socket: socket.to_owned() };
    project.sequence.socket_attachments.insert(target, link);
    if let Err(error) = validate_live(&project.sequence, &project.actors) {
        project.sequence.socket_attachments.remove(&target);
        return Err(error);
    }
    project.actors[target].mobility = crate::project::Mobility::Movable;
    Ok(())
}

pub(crate) fn live_transform(
    seq: &crate::sequence::Sequence,
    blueprint: &crate::blueprint::Blueprint,
    link: &LiveSocket,
    owner: &crate::project::Actor,
    rig: &crate::rig::Rig,
    owner_world: Mat4,
    prop_world: Mat4,
    frame: f32,
) -> Option<Mat4> {
    let socket = seq.skeletons.get(link.profile)?.sockets.iter().find(|s| s.name == link.socket)?;
    let sample = blueprint.pose_sample(link.owner, owner, rig, frame, seq.fps, owner_world, None);
    let socket = joint_matrix(rig, sample, socket, owner_world)?;
    let x = socket.x_axis.truncate().try_normalize()?;
    let z = x.cross(socket.y_axis.truncate()).try_normalize()?;
    let rotation = Quat::from_mat3(&glam::Mat3::from_cols(x, z.cross(x), z));
    let scale = Vec3::new(prop_world.x_axis.truncate().length(),
        prop_world.y_axis.truncate().length(), prop_world.z_axis.truncate().length());
    let result = Mat4::from_scale_rotation_translation(scale, rotation, socket.w_axis.truncate());
    result.is_finite().then_some(result)
}

fn name_valid(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.len() <= 96 && !s.chars().any(char::is_control)
}

impl Skeleton {
    pub(crate) fn export(&self, path: &std::path::Path) -> Result<()> {
        validate(std::slice::from_ref(self))?;
        let directory = path.parent().context("Select an output directory")?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)
            .context("Cannot write skeleton. Choose an unused file name")?;
        Ok(())
    }

    pub(crate) fn import(path: &std::path::Path, expected: &Hierarchy) -> Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        let limit = 16 * 1024 * 1024;
        std::fs::File::open(path)?
            .take(limit + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= limit, "Skeleton file exceeds 16 MiB");
        let profile: Self = serde_json::from_slice(&bytes)?;
        validate(std::slice::from_ref(&profile))?;
        ensure!(
            &profile.hierarchy == expected,
            "Skeleton hierarchy, rest pose or humanoid mapping differs from the selected mesh"
        );
        Ok(profile)
    }
}

pub(crate) fn validate(profiles: &[Skeleton]) -> Result<()> {
    ensure!(profiles.len() <= 128, "Too many skeletons");
    for (i, s) in profiles.iter().enumerate() {
        let h = &s.hierarchy;
        let count = h.parents.len();
        ensure!(
            name_valid(&s.name)
                && !profiles[..i]
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&s.name) || p.hierarchy == *h),
            "Duplicate skeleton or invalid name"
        );
        ensure!(
            count > 0
                && count == h.rest.len()
                && h.rest.iter().flatten().all(|x| x.is_finite())
                && h.bindings.values().all(|&n| n < count),
            "Invalid skeleton"
        );
        ensure!(
            !h.joints.is_empty()
                && h.joints.iter().all(|&n| n < count)
                && h.joints.windows(2).all(|w| w[0] < w[1]),
            "Invalid skeleton joints"
        );
        let mut mark = vec![0u8; count];
        for start in 0..count {
            let mut node = Some(start);
            while let Some(n) = node {
                ensure!(
                    n < count && mark[n] != 1,
                    "Invalid or cyclic skeleton hierarchy"
                );
                if mark[n] == 2 {
                    break;
                }
                mark[n] = 1;
                node = h.parents[n];
            }
            node = Some(start);
            while let Some(n) = node {
                if mark[n] == 2 {
                    break;
                }
                mark[n] = 2;
                node = h.parents[n];
            }
        }
        ensure!(
            s.joint_aliases.len() <= h.joints.len()
                && s.joint_aliases.iter().all(|(joint, name)| {
                    h.joints.binary_search(joint).is_ok() && name_valid(name)
                }),
            "Joint aliases require a skin joint and a name between 1 and 96 bytes"
        );
        if let Some(lod) = &s.bone_lod {
            lod.validate(h)?;
            ensure!(s.sockets.iter().all(|socket| {
                lod.joints.binary_search(&socket.joint).is_err()
                    && socket.aim.is_none_or(|aim| lod.joints.binary_search(&aim).is_err())
            }), "Bone LOD must preserve every socket parent and virtual bone target");
        }
        ensure!(s.sockets.len() <= 256, "Too many sockets");
        for (j, a) in s.sockets.iter().enumerate() {
            ensure!(
                name_valid(&a.name)
                    && !s.sockets[..j]
                        .iter()
                        .any(|x| x.name.eq_ignore_ascii_case(&a.name)),
                "Socket names must be unique and between 1 and 96 bytes"
            );
            ensure!(
                h.joints.contains(&a.joint)
                    && a.aim
                        .is_none_or(|target| target != a.joint && h.joints.contains(&target)),
                "Choose distinct skin joints"
            );
            ensure!(
                a.offset.is_finite()
                    && a.degrees.is_finite()
                    && a.offset.abs().max_element() <= 10000.
                    && a.degrees.abs().max_element() <= 360000.,
                "Invalid socket offset"
            );
        }
    }
    Ok(())
}

pub(crate) fn socket_world(
    project: &Project,
    owner: usize,
    socket: &Socket,
    frame: u32,
) -> Result<Mat4> {
    let a = project.actors.get(owner).context("Missing character")?;
    let rig = project.assets[a.asset]
        .mesh
        .rig
        .as_ref()
        .context("No skeleton")?;
    let seq = &project.sequence;
    let world = a.authored_transform(
        seq.sample(owner, frame),
        project.blueprint.adjustment(owner, frame, seq.fps).as_ref(),
    );
    let sample = project.blueprint.pose_sample(owner, a, rig, frame as f32, seq.fps, world, None);
    joint_matrix(rig, sample, socket, world)
        .context("Missing joint or invalid socket transform")
}

fn joint_matrix(rig: &crate::rig::Rig, sample: crate::rig::Sample, socket: &Socket, world: Mat4)
    -> Option<Mat4> {
    let joint = rig.socket_pose(sample, socket.joint, socket.aim)?;
    let [x, y, z] = socket.degrees.to_array().map(f32::to_radians);
    let result = world * joint
        * Mat4::from_rotation_translation(Quat::from_euler(EulerRot::XYZ, x, y, z), socket.offset);
    result.is_finite().then_some(result)
}

pub(crate) fn bake(
    project: &mut Project,
    owner: usize,
    target: usize,
    socket: &Socket,
    start: u32,
    end: u32,
    hand: bool,
    replace: bool,
) -> Result<()> {
    ensure!(
        start <= end && end <= project.sequence.last_frame(),
        "Invalid frame range"
    );
    ensure!(owner != target, "Choose a different actor");
    let prop = project.actors.get(target).context("Missing target")?;
    let mut sequence = project.sequence.clone();
    let mut hands = prop.left_hand_keys.clone();
    if hand {
        ensure!(
            project.assets[prop.asset]
                .mesh
                .rig
                .as_ref()
                .is_some_and(|r| r.supports_left_hand()),
            "Target needs a left arm IK chain"
        );
        ensure!(
            replace || hands.range(start..=end).next().is_none(),
            "Target has hand keys in this range"
        );
    } else {
        ensure!(
            replace
                || sequence
                    .tracks
                    .get(&target)
                    .is_none_or(|k| k.range(start..=end).next().is_none()),
            "Target has transform keys in this range"
        );
    }
    let mut previous = sequence
        .tracks
        .get(&target)
        .and_then(|keys| keys.range(..start).next_back())
        .map(|(_, p)| p.rotation);
    for frame in start..=end {
        let matrix = socket_world(project, owner, socket, frame)?;
        let position = matrix.w_axis.truncate();
        let adjustment = project.blueprint.adjustment(target, frame, sequence.fps);
        if hand {
            let local = prop
                .authored_transform(sequence.sample(target, frame), adjustment.as_ref())
                .inverse()
                .transform_point3(position);
            ensure!(
                crate::pose_ik::valid_target(local),
                "Invalid hand target at frame {frame}"
            );
            hands.insert(frame, local);
        } else {
            ensure!(
                adjustment.is_none(),
                "Disable procedural transforms on the prop before baking"
            );
            let x = matrix
                .x_axis
                .truncate()
                .try_normalize()
                .context("Degenerate socket axis")?;
            let z = x
                .cross(matrix.y_axis.truncate())
                .try_normalize()
                .context("Degenerate socket axes")?;
            let q = Quat::from_mat3(&glam::Mat3::from_cols(x, z.cross(x), z));
            let (a, b, c) = q.to_euler(EulerRot::XYZ);
            let mut rotation = Vec3::new(a.to_degrees(), b.to_degrees(), c.to_degrees());
            if let Some(prev) = previous {
                rotation -= ((rotation - prev) / 360.).round() * 360.;
            }
            previous = Some(rotation);
            let mut pose = project
                .sequence
                .sample(target, frame)
                .unwrap_or_else(|| Pose::capture(prop));
            pose.position = position;
            pose.rotation = rotation;
            sequence.key(target, frame, pose)?;
            sequence.set_interpolation(target, frame, Interpolation::Linear);
        }
    }
    sequence.validate(&project.actors)?;
    if hand {
        project.actors[target].left_hand_keys = hands;
    } else {
        project.sequence = sequence;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::SceneActorKind;
    use std::path::Path;

    fn exercise(file: &Path, character: bool) -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut p = Project::create(dir.path(), "Sockets")?;
        let asset = p.import(file)?;
        let owner = p.place(asset)?;
        let prop = p.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let rig = p.assets[asset].mesh.rig.as_ref().context("no rig")?;
        let h = rig.hierarchy();
        let joint = if character {
            *h.bindings.get("rightHand").context("hand")?
        } else {
            *h.joints.last().unwrap()
        };
        if !rig.clips.is_empty() {
            p.actors[owner].playback = Some(crate::rig::Playback::new(0));
        }
        let socket = Socket {
            name: "Grip".into(),
            joint,
            offset: Vec3::X * 0.16,
            ..Default::default()
        };
        let profile = Skeleton {
            name: "Character".into(),
            hierarchy: h.clone(),
            hip_motion: true,
            sockets: vec![socket.clone()],
            joint_aliases: [(joint, "Prop grip joint".to_owned())].into(),
            bone_lod: None,
        };
        // Projects and external profiles written before aliases omitted the field.
        let mut legacy = serde_json::to_value(&profile)?;
        legacy.as_object_mut().unwrap().remove("joint_aliases");
        let legacy: Skeleton = serde_json::from_value(legacy)?;
        assert!(legacy.joint_aliases.is_empty());
        validate(&[legacy])?;
        let mut invalid = profile.clone();
        invalid.joint_aliases.insert(h.parents.len(), "Unknown".into());
        assert!(validate(&[invalid]).is_err());
        let mut invalid = profile.clone();
        invalid.joint_aliases.insert(joint, "  ".into());
        assert!(validate(&[invalid]).is_err());
        let path = dir.path().join("character.skeleton.json");
        profile.export(&path)?;
        assert!(profile.export(&path).is_err());
        let mut wrong = h.clone();
        wrong.rest[joint][12] += 1.;
        assert!(Skeleton::import(&path, &wrong).is_err());
        let shared = Skeleton::import(&path, &h)?;
        assert_eq!(shared, profile);
        p.sequence.skeletons.push(shared);
        if !character {
            let bytes = std::fs::read(file)?;
            let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
            let mut json: serde_json::Value = serde_json::from_slice(&glb.json)?;
            json["meshes"][0]["name"] = serde_json::json!("Alternative sleeve");
            json["materials"] =
                serde_json::json!([{"pbrMetallicRoughness":{"baseColorFactor":[0.2,0.5,0.7,1.0]}}]);
            json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
            glb.json = serde_json::to_vec(&json)?.into();
            let variant = dir.path().join("sleeve.glb");
            std::fs::write(&variant, glb.to_vec()?)?;
            let second = p.import(&variant)?;
            assert_ne!(asset, second);
            let match_h = p.assets[second].mesh.rig.as_ref().unwrap().hierarchy();
            let found = p
                .sequence
                .skeletons
                .iter()
                .find(|s| s.hierarchy == match_h)
                .context("No shared skeleton")?;
            assert_eq!(found.sockets[0], socket);
            assert_eq!(found.joint_aliases[&joint], "Prop grip joint");
            assert!(found.hip_motion);
        }
        let mut invalid = profile.clone();
        invalid.hierarchy.parents[joint] = Some(joint);
        assert!(validate(&[invalid]).is_err());
        assert!(validate(&[profile.clone(), profile.clone()]).is_err());
        let mut pose = Pose::capture(&p.actors[owner]);
        p.sequence.key(owner, 0, pose)?;
        pose.position.z += 1.;
        p.sequence.key(owner, 24, pose)?;
        bake(&mut p, owner, prop, &socket, 0, 24, false, false)?;
        let original = p.sequence.tracks.clone();
        assert!(bake(&mut p, owner, prop, &socket, 0, 24, false, false).is_err());
        assert_eq!(original, p.sequence.tracks);
        let mut virtual_bone = socket.clone();
        virtual_bone.aim = Some(h.joints.iter().copied().find(|&n| n != joint).unwrap());
        assert!(socket_world(&p, owner, &virtual_bone, 0)?.is_finite());
        if character {
            let other = p.place(asset)?;
            bake(&mut p, owner, other, &socket, 0, 12, true, false)?;
            assert_eq!(p.actors[other].left_hand_keys.len(), 13);
        }
        p.save()?;
        let loaded = Project::open_existing(&p.root)?;
        assert_eq!(loaded.sequence.skeletons, vec![profile]);
        assert_eq!(
            loaded.assets[asset].mesh.rig.as_ref().unwrap().hierarchy(),
            h
        );
        for frame in 0..=24 {
            let actual = loaded.sequence.sample(prop, frame).unwrap();
            let expected = socket_world(&loaded, owner, &socket, frame)?;
            assert!(actual.position.distance(expected.w_axis.truncate()) < 0.0001);
        }
        Ok(())
    }
    #[test]
    fn animated_attachment_roundtrip() -> Result<()> {
        exercise(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb"),
            false,
        )
    }
    #[test]
    fn distance_bone_lod_freezes_leaf_deformation_without_changing_bind_or_pose() -> Result<()> {
        use crate::rig::{Playback, Sample};
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Far bone LOD")?;
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
        let asset = project.import(&path)?;
        let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
        let h = rig.hierarchy();
        let leaf = *h.joints.last().unwrap();
        let lod = BoneLod { distance: 20., joints: vec![leaf] };
        let profile = Skeleton {
            name: "Arm".into(), hierarchy: h.clone(), hip_motion: false, sockets: Vec::new(),
            joint_aliases: Default::default(), bone_lod: Some(lod.clone()),
        };
        validate(std::slice::from_ref(&profile))?;
        let mut invalid = profile.clone();
        invalid.bone_lod.as_mut().unwrap().joints = h.joints.clone();
        assert!(validate(&[invalid]).is_err());
        let mut invalid = profile.clone();
        invalid.sockets.push(Socket { name: "must retain".into(), joint: leaf, ..Socket::default() });
        assert!(validate(&[invalid]).is_err());
        let profile_path = dir.path().join("arm.skeleton.json");
        profile.export(&profile_path)?;
        assert_eq!(Skeleton::import(&profile_path, &h)?.bone_lod, Some(lod));

        let profiles = [profile];
        let world = Mat4::from_translation(Vec3::Z * 10.);
        let poses = |sample| rig.skin_sample(sample).unwrap().into_iter()
            .map(|vertex| Vec3::from_array(vertex.position)).collect::<Vec<_>>();
        let reduce = |sample: Sample, eye: Vec3| {
            let mut reduced = sample;
            apply_bone_lod(&profiles, rig, eye, world, &mut reduced);
            reduced
        };
        let rest = Sample::default();
        let rest_far = reduce(rest, Vec3::Z * 30.);
        assert_eq!(rest_far.bone_lod[0], Some(leaf));
        assert!(poses(rest).iter().zip(poses(rest_far)).all(|(a, b)| a.distance(b) < 1e-5));
        let sample = rig.sample(Some(Playback::new(0)), &[], 18., 24);
        assert_eq!(reduce(sample, Vec3::Z * 29.), sample, "near must remain full detail");
        let far = reduce(sample, Vec3::Z * 30.);
        let far_again_near = reduce(far, Vec3::Z * 29.);
        assert_eq!(far_again_near, sample);
        assert_ne!(sample, far);
        let least = poses(sample).iter().zip(poses(far)).map(|(a, b)| a.distance(b)).fold(0.0_f32, f32::max);
        assert!(least > 0.1, "fixture did not exercise independently animated leaf deformation: {least}");
        assert_eq!(rig.posed_joint_matrices(sample), rig.posed_joint_matrices(far));
        let full_palette = rig.gpu_skin_palette(sample).unwrap();
        let far_palette = rig.gpu_skin_palette(far).unwrap();
        assert_eq!(full_palette.len(), far_palette.len());
        assert_eq!(full_palette[0].point, far_palette[0].point);
        assert_ne!(full_palette[1].point, far_palette[1].point);
        Ok(())
    }

    #[test]
    fn live_prop_follows_socket_at_subframes_and_preserves_target_keys() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Live socket")?;
        let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import");
        let source = project.import(&files.join("two-joint-arm.glb"))?;
        let prop_asset = project.import(&files.join("triangle.glb"))?;
        project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let owner = project.place(source)?;
        let prop = project.place(prop_asset)?;
        let rig = project.assets[source].mesh.rig.clone().unwrap();
        let h = rig.hierarchy();
        let socket = Socket { name: "Grip".into(), joint: *h.joints.last().unwrap(), offset: Vec3::X * 0.24, ..Default::default() };
        project.sequence.skeletons.push(Skeleton {
            name: "Character".into(), hierarchy: h, hip_motion: false, sockets: vec![socket.clone()], joint_aliases: Default::default(), bone_lod: None,
        });
        project.actors[owner].playback = Some(crate::rig::Playback::new(0));
        project.actors[prop].scale = 2.;
        let prop_pose = Pose::capture(&project.actors[prop]);
        project.sequence.key(prop, 0, prop_pose)?;
        attach_live(&mut project, prop, owner, 0, "Grip")?;
        assert_eq!(project.sequence.tracks[&prop][&0], prop_pose);
        assert_eq!(project.actors[prop].mobility, crate::project::Mobility::Movable);
        assert!(attach_live(&mut project, owner, prop, 0, "Grip").is_err());
        let resolve = |p: &Project, frame: f32| {
            let seq = &p.sequence;
            let actor = &p.actors[owner];
            let owner_world = actor.authored_transform(seq.sample_subframe(owner, frame), None);
            live_transform(seq, &p.blueprint, &seq.socket_attachments[&prop], actor, &rig,
                owner_world, p.actors[prop].transform(), frame).unwrap()
        };
        let origin = resolve(&project, 0.);
        let halfway = resolve(&project, 5.5);
        assert!(origin.w_axis.truncate().distance(halfway.w_axis.truncate()) > 0.01);
        assert!((halfway.x_axis.truncate().length() - 2.).abs() < 1e-5);
        project.sequence.skeletons[0].sockets[0].offset = Vec3::X * 0.55;
        let updated = resolve(&project, 5.5);
        assert!(updated.w_axis.truncate().distance(halfway.w_axis.truncate()) > 0.2);
        project.save()?;
        let loaded = Project::open_existing(&project.root)?;
        assert!(resolve(&loaded, 5.5).abs_diff_eq(updated, 1e-5));
        let mut sequence = loaded.sequence;
        sequence.actor_removed(0);
        assert_eq!(sequence.socket_attachments[&(prop - 1)].owner, owner - 1);
        sequence.actor_removed(owner - 1);
        assert!(sequence.socket_attachments.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires RUST3D_CHARACTER pointing to a VRM with a humanoid left arm and right hand"]
    fn character_attachment_roundtrip() -> Result<()> {
        exercise(Path::new(&std::env::var("RUST3D_CHARACTER")?), true)
    }
}
