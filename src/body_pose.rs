//! Timeline-only body overrides, evaluated after clips and before face and IK.
use super::{similarity_rotation, Pose, Rig};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};

// This list deliberately excludes eyes and jaw: those retain their dedicated
// facial controls. Head and Pelvis preserve their existing serialized names.
macro_rules! channels {
    ($($variant:ident => ($role:literal, $label:literal),)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        pub(crate) enum Channel { Pelvis, Head, $($variant),* }
        impl Channel {
            pub(crate) const ALL: [Self; 2 $(+ { let _ = stringify!($variant); 1 })*] =
                [Self::Pelvis, Self::Head, $(Self::$variant),*];
            pub(crate) fn label(self) -> &'static str {
                match self { Self::Pelvis => "Pelvis Offset", Self::Head => "Head Rotation", $(Self::$variant => $label),* }
            }
            pub(crate) fn role(self) -> &'static str {
                match self { Self::Pelvis => "hips", Self::Head => "head", $(Self::$variant => $role),* }
            }
        }
    };
}
channels! {
    HipsRotation => ("hips", "Hips Rotation"),
    Spine => ("spine", "Spine"),
    Chest => ("chest", "Chest"),
    UpperChest => ("upperChest", "Upper Chest"),
    Neck => ("neck", "Neck"),
    LeftShoulder => ("leftShoulder", "Left Shoulder"),
    RightShoulder => ("rightShoulder", "Right Shoulder"),
    LeftUpperArm => ("leftUpperArm", "Left Upper Arm"),
    RightUpperArm => ("rightUpperArm", "Right Upper Arm"),
    LeftLowerArm => ("leftLowerArm", "Left Lower Arm"),
    RightLowerArm => ("rightLowerArm", "Right Lower Arm"),
    LeftHand => ("leftHand", "Left Hand"),
    RightHand => ("rightHand", "Right Hand"),
    LeftUpperLeg => ("leftUpperLeg", "Left Upper Leg"),
    RightUpperLeg => ("rightUpperLeg", "Right Upper Leg"),
    LeftLowerLeg => ("leftLowerLeg", "Left Lower Leg"),
    RightLowerLeg => ("rightLowerLeg", "Right Lower Leg"),
    LeftFoot => ("leftFoot", "Left Foot"),
    RightFoot => ("rightFoot", "Right Foot"),
    LeftToes => ("leftToes", "Left Toes"),
    RightToes => ("rightToes", "Right Toes"),
    LeftThumbMetacarpal => ("leftThumbMetacarpal", "Left Thumb Metacarpal"),
    LeftThumbProximal => ("leftThumbProximal", "Left Thumb Proximal"),
    LeftThumbDistal => ("leftThumbDistal", "Left Thumb Distal"),
    LeftIndexProximal => ("leftIndexProximal", "Left Index Proximal"),
    LeftIndexIntermediate => ("leftIndexIntermediate", "Left Index Intermediate"),
    LeftIndexDistal => ("leftIndexDistal", "Left Index Distal"),
    LeftMiddleProximal => ("leftMiddleProximal", "Left Middle Proximal"),
    LeftMiddleIntermediate => ("leftMiddleIntermediate", "Left Middle Intermediate"),
    LeftMiddleDistal => ("leftMiddleDistal", "Left Middle Distal"),
    LeftRingProximal => ("leftRingProximal", "Left Ring Proximal"),
    LeftRingIntermediate => ("leftRingIntermediate", "Left Ring Intermediate"),
    LeftRingDistal => ("leftRingDistal", "Left Ring Distal"),
    LeftLittleProximal => ("leftLittleProximal", "Left Little Proximal"),
    LeftLittleIntermediate => ("leftLittleIntermediate", "Left Little Intermediate"),
    LeftLittleDistal => ("leftLittleDistal", "Left Little Distal"),
    RightThumbMetacarpal => ("rightThumbMetacarpal", "Right Thumb Metacarpal"),
    RightThumbProximal => ("rightThumbProximal", "Right Thumb Proximal"),
    RightThumbDistal => ("rightThumbDistal", "Right Thumb Distal"),
    RightIndexProximal => ("rightIndexProximal", "Right Index Proximal"),
    RightIndexIntermediate => ("rightIndexIntermediate", "Right Index Intermediate"),
    RightIndexDistal => ("rightIndexDistal", "Right Index Distal"),
    RightMiddleProximal => ("rightMiddleProximal", "Right Middle Proximal"),
    RightMiddleIntermediate => ("rightMiddleIntermediate", "Right Middle Intermediate"),
    RightMiddleDistal => ("rightMiddleDistal", "Right Middle Distal"),
    RightRingProximal => ("rightRingProximal", "Right Ring Proximal"),
    RightRingIntermediate => ("rightRingIntermediate", "Right Ring Intermediate"),
    RightRingDistal => ("rightRingDistal", "Right Ring Distal"),
    RightLittleProximal => ("rightLittleProximal", "Right Little Proximal"),
    RightLittleIntermediate => ("rightLittleIntermediate", "Right Little Intermediate"),
    RightLittleDistal => ("rightLittleDistal", "Right Little Distal"),
}
impl Channel {
    pub(crate) fn from_role(role: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|&c| c != Self::Pelvis && c.role() == role)
    }
    pub(crate) fn limit(self) -> f32 { if self == Self::Pelvis { 5. } else { 180. } }
    pub(crate) fn valid(self, v: Vec3) -> bool {
        v.is_finite() && v.abs().max_element() <= self.limit()
    }
}
pub(crate) const COUNT: usize = Channel::ALL.len();
pub(crate) type Offsets = [Vec3; COUNT];
pub(crate) fn offsets(keys: &Keys, frame: f32) -> Offsets {
    let mut result = [Vec3::ZERO; COUNT];
    for &channel in keys.keys() {
        result[channel as usize] = sample(keys, channel, frame);
    }
    result
}
pub(crate) type Keys = BTreeMap<Channel, BTreeMap<u32, Vec3>>;

pub(crate) fn sample(keys: &Keys, channel: Channel, frame: f32) -> Vec3 {
    let Some(keys) = keys.get(&channel) else { return Vec3::ZERO; };
    let floor = frame.floor().max(0.) as u32;
    let Some((&a, &start)) = keys.range(..=floor).next_back() else {
        // No pose-layer offset leaks into the clip before the first key.
        return Vec3::ZERO;
    };
    let Some((&b, &end)) = keys.range((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded)).next() else {
        return start;
    };
    start.lerp(end, ((frame - a as f32) / (b - a) as f32).clamp(0., 1.))
}

#[derive(Clone, Debug)]
pub(crate) struct Joint {
    pub(crate) node: usize,
    pub(crate) depth: usize,
    pub(crate) label: String,
    pub(crate) role: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Controls {
    pelvis: Option<(usize, Mat4)>,
    rotations: [Option<usize>; COUNT],
    pub(crate) skeleton: Vec<Joint>,
}

impl Default for Controls {
    fn default() -> Self { Self { pelvis: None, rotations: [None; COUNT], skeleton: Vec::new() } }
}

impl Controls {
    pub(super) fn read(rig: &Rig, document: &gltf::Document, global: &[Mat4], json: &serde_json::Value) -> Self {
        let joints: BTreeSet<_> = rig.skins.iter().flat_map(|s| s.joints.iter().copied()).collect();
        let names: Vec<_> = document.nodes().map(|n| n.name()).collect();
        let roles: BTreeMap<_, _> = rig.humanoid.iter().map(|(&role, &node)| (node, role)).collect();
        let mut depth = vec![0; rig.local.len()];
        let mut skeleton = Vec::with_capacity(joints.len());
        for &node in &rig.order {
            if let Some(parent) = rig.parents[node] {
                depth[node] = depth[parent] + usize::from(joints.contains(&parent));
            }
            if joints.contains(&node) {
                skeleton.push(Joint {
                    node,
                    depth: depth[node],
                    label: names.get(node).and_then(|name| *name).filter(|name| !name.is_empty())
                        .map(|name| name.chars().take(96).collect()).unwrap_or_else(|| format!("Joint {node}")),
                    role: roles.get(&node).map(|role| (*role).to_owned()),
                });
            }
        }
        let mapped = |role| rig.humanoid.get(role).copied().filter(|&node|
            joints.contains(&node) && rig.local[node].matrix.is_none()
                && json["nodes"][node].pointer("/extensions/VRMC_node_constraint").is_none());
        let pelvis = mapped("hips").and_then(|node| {
            let parent = rig.parents[node].map_or(Mat4::IDENTITY, |p| global[p]);
            similarity_rotation(parent)?;
            Some((node, parent.inverse()))
        });
        Self { pelvis, rotations: Channel::ALL.map(|c| mapped(c.role())), skeleton }
    }

    pub(crate) fn supports(&self, channel: Channel) -> bool {
        if channel == Channel::Pelvis { self.pelvis.is_some() }
        else { self.rotations[channel as usize].is_some() }
    }

    /// Map a world-space pelvis displacement to the stored bind-space channel.
    pub(crate) fn pelvis_drag_basis(&self, posed_parent: Mat4, world: Mat4) -> Option<Mat4> {
        let (_, model_to_bind_parent) = self.pelvis?;
        let basis = model_to_bind_parent.inverse() * (world * posed_parent).inverse();
        basis.is_finite().then_some(basis)
    }

    pub(super) fn apply(&self, pose: &mut [Pose], offsets: &Offsets) {
        let pelvis = offsets[Channel::Pelvis as usize];
        if pelvis != Vec3::ZERO && Channel::Pelvis.valid(pelvis) {
            if let Some((joint, model_to_bind_parent)) = self.pelvis {
                pose[joint].location += model_to_bind_parent.transform_vector3(pelvis);
            }
        }
        for &channel in &Channel::ALL[1..] {
            let v = offsets[channel as usize];
            if v == Vec3::ZERO || !channel.valid(v) { continue; }
            let Some(joint) = self.rotations[channel as usize] else { continue; };
            let v = v * (std::f32::consts::PI / 180.);
            let delta = Quat::from_euler(EulerRot::YXZ, v.y, v.x, v.z);
            pose[joint].rotation = (pose[joint].rotation * delta).normalize();
        }
    }
}

impl Rig {
    /// A joint's own rotation cannot move its origin. A supported path edits
    /// the direct parent's local FK rotation, or the mapped pelvis offset.
    pub(crate) fn trail_driver(&self, joint: usize) -> Option<Channel> {
        if self.body_pose.pelvis.is_some_and(|(hips, _)| hips == joint) {
            return Some(Channel::Pelvis);
        }
        let parent = self.joint_parent(joint)?;
        Channel::ALL[1..].iter().copied().find(|&channel| {
            self.body_pose.rotations[channel as usize] == Some(parent)
        })
    }

    /// Solve a single frame without touching keyframes. A rotational edit
    /// stays on the arc around its parent and does not change bone length.
    pub(crate) fn move_trail_joint(
        &self, sample: super::Sample, joint: usize, target: Vec3,
    ) -> anyhow::Result<(Channel, Vec3)> {
        use anyhow::{Context, ensure};
        ensure!(target.is_finite(), "Invalid joint trail target");
        let driver = self.trail_driver(joint).context("This joint path has no editable FK driver")?;
        let (_, posed) = self.solved_pose(sample);
        let origin = posed.get(joint).context("Missing posed joint")?.w_axis.truncate();
        let current = sample.body_offsets[driver as usize];
        let (next, expected) = if driver == Channel::Pelvis {
            let parent = self.joint_parent(joint).map_or(Mat4::IDENTITY, |p| posed[p]);
            let basis = self.body_pose.pelvis_drag_basis(parent, Mat4::IDENTITY)
                .context("Could not solve the pelvis in its bind space")?;
            (current + basis.transform_vector3(target - origin), target)
        } else {
            let parent = self.joint_parent(joint).context("Missing FK pivot")?;
            let pivot = posed[parent].w_axis.truncate();
            let radial = origin - pivot;
            let radius = radial.length();
            ensure!(radius > 1e-5, "This joint shares its FK parent's pivot");
            let aim = (target - pivot).try_normalize().context("Drag away from the FK pivot")?;
            let from = radial / radius;
            ensure!(from.dot(aim) > -0.9995, "Drag through a smaller arc to avoid a 180-degree flip");
            let parent = similarity_rotation(posed[parent])
                .context("FK path edits need uniform scale at the pivot")?;
            let arc = Quat::from_rotation_arc(from, aim);
            let old = current * (std::f32::consts::PI / 180.);
            let offset = Quat::from_euler(EulerRot::YXZ, old.y, old.x, old.z);
            let updated = (offset * parent.conjugate() * arc * parent).normalize();
            let (y, x, z) = updated.to_euler(EulerRot::YXZ);
            let base = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
            // Choose the equivalent YXZ representation closest to the old
            // key to reduce avoidable interpolation flips near gimbal lock.
            let wrap = |v: f32| (v + 180.).rem_euclid(360.) - 180.;
            let alt = Vec3::new(wrap(180. - base.x), wrap(base.y + 180.), wrap(base.z + 180.));
            let next = if alt.distance_squared(current) < base.distance_squared(current) { alt } else { base };
            (next, pivot + aim * radius)
        };
        ensure!(driver.valid(next), "That motion is beyond the supported FK range");
        let mut changed = sample;
        changed.body_offsets[driver as usize] = next;
        let (_, result) = self.solved_pose(changed);
        let pos = |j: usize| result[j].w_axis.truncate();
        let tolerance = 0.001;
        ensure!(pos(joint).distance(expected) < tolerance,
            "An IK, spring or rig constraint controls this key; edit its target instead");
        // An unrelated swing or gesture may still be edited, but not if the
        // requested FK change would move a hand grip or a planted endpoint.
        let oriented = sample.foot_targets.map(|foot| {
            foot.is_some_and(|c| c.rotation.is_some() || c.toe_local.is_some())
        });
        for (chain, locked, keep_orientation) in [
            (self.left_arm, (sample.left_hand.is_some() || sample.left_hand_pole.is_some()) && sample.left_hand_ik_blend > 0., false),
            (self.right_arm, (sample.right_hand.is_some() || sample.right_hand_pole.is_some()) && sample.right_hand_ik_blend > 0., false),
            (self.legs[0], (sample.foot_targets[0].is_some() || sample.foot_poles[0].is_some()) && sample.foot_ik_blend[0] > 0., oriented[0]),
            (self.legs[1], (sample.foot_targets[1].is_some() || sample.foot_poles[1].is_some()) && sample.foot_ik_blend[1] > 0., oriented[1]),
        ] {
            if let Some(chain) = chain.filter(|_| locked) {
                let endpoint = chain[2];
                ensure!(pos(endpoint).distance(posed[endpoint].w_axis.truncate()) < tolerance,
                    "That FK change would move an active IK target");
                if keep_orientation {
                    let preserved = [Vec3::X, Vec3::Y, Vec3::Z].into_iter().all(|axis| {
                        result[endpoint].transform_vector3(axis).normalize_or_zero()
                            .distance(posed[endpoint].transform_vector3(axis).normalize_or_zero()) < 0.005
                    });
                    ensure!(preserved, "That FK change would rotate an active foot contact");
                }
            }
        }
        Ok((driver, next))
    }
}

#[test]
fn layered_offsets_do_not_leak_before_first_key_and_interpolate_to_reset() {
    let keys = [(Channel::Pelvis, [(8, Vec3::ONE), (12, Vec3::ZERO)].into())].into();
    assert_eq!(sample(&keys, Channel::Pelvis, 7.5), Vec3::ZERO);
    assert_eq!(sample(&keys, Channel::Pelvis, 8.), Vec3::ONE);
    assert_eq!(sample(&keys, Channel::Pelvis, 9.5), Vec3::splat(0.625));
    assert_eq!(sample(&keys, Channel::Pelvis, 12.), Vec3::ZERO);
    assert_eq!(sample(&keys, Channel::Head, 8.), Vec3::ZERO);
}


#[test]
fn pelvis_trail_maps_edit_through_bind_parent_scale() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let (source, _) = crate::rig::test_retarget_pair_with_motion(dir.path())?;
    let mut project = crate::project::Project::open(dir.path())?;
    let index = project.import(&source)?;
    let rig = project.assets[index].mesh.rig.as_ref().unwrap();
    let hip = rig.body_pose.pelvis.unwrap().0;
    let before = rig.sample(Some(super::Playback::new(0)), &[], 12., 24);
    let original = rig.joint_position(before, hip).unwrap();
    let target = original + Vec3::new(0.14, -0.08, 0.09);
    let (channel, value) = rig.move_trail_joint(before, hip, target)?;
    assert_eq!(channel, Channel::Pelvis);
    let mut after = before;
    after.body_offsets[channel as usize] = value;
    assert!(target.distance(rig.joint_position(after, hip).unwrap()) < 1e-5);
    assert_eq!(before.body_offsets[channel as usize], Vec3::ZERO);
    Ok(())
}
