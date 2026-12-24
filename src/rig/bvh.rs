//! Biovision text motion, decoded into the same quaternion tracks as glTF.
use super::*;

pub(crate) const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_JOINTS: usize = 256;
const MAX_SAMPLES: usize = 4_000_000;
pub(super) const RETARGET_KEYS: usize = 500_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AxisChannel { Position(usize), Rotation(usize) }

struct Joint {
    name: String,
    parent: Option<usize>,
    offset: Vec3,
    columns: Vec<AxisChannel>,
}

struct Reader<'a>(std::iter::Peekable<std::str::SplitWhitespace<'a>>);
impl<'a> Reader<'a> {
    fn word(&mut self) -> Result<&'a str> {
        self.0.next().context("Unexpected end of BVH")
    }
    fn expect(&mut self, expected: &str) -> Result<()> {
        let word = self.word()?;
        ensure!(word.eq_ignore_ascii_case(expected), "Expected BVH {expected}, got {word}");
        Ok(())
    }
    fn header(&mut self, expected: &str) -> Result<()> {
        let word = self.word()?;
        ensure!(word.trim_end_matches(':').eq_ignore_ascii_case(expected), "Expected BVH {expected}, got {word}");
        if self.0.peek() == Some(&":") { self.word()?; }
        Ok(())
    }
    fn value(&mut self) -> Result<f32> {
        let value: f32 = self.word()?.parse().context("Invalid BVH number")?;
        ensure!(value.is_finite() && value.abs() <= 1e7, "BVH number out of range");
        Ok(value)
    }
    fn offset(&mut self) -> Result<Vec3> {
        self.expect("OFFSET")?;
        Ok(Vec3::new(self.value()?, self.value()?, self.value()?))
    }
    fn joint(&mut self, parent: Option<usize>, depth: usize, joints: &mut Vec<Joint>) -> Result<()> {
        ensure!(depth < 64 && joints.len() < MAX_JOINTS, "BVH hierarchy exceeds joint or depth limit");
        let name = self.word()?;
        ensure!(name.len() <= 128 && !name.contains(['{','}']), "Invalid BVH joint name");
        self.expect("{")?;
        let offset = self.offset()?;
        self.expect("CHANNELS")?;
        let count: usize = self.word()?.parse().context("Invalid BVH channel count")?;
        ensure!(count <= 6, "Too many BVH joint channels");
        let mut columns = Vec::with_capacity(count);
        for _ in 0..count {
            let word = self.word()?.to_ascii_lowercase();
            let axis = match word.as_bytes().first() { Some(b'x') => 0, Some(b'y') => 1, Some(b'z') => 2,
                _ => anyhow::bail!("Unknown BVH channel: {word}"), };
            let column = match &word[1..] {
                "position" => AxisChannel::Position(axis),
                "rotation" => AxisChannel::Rotation(axis),
                _ => anyhow::bail!("Unknown BVH channel: {word}"),
            };
            ensure!(!columns.contains(&column), "Duplicate BVH channel on {name}");
            columns.push(column);
        }
        let index = joints.len();
        joints.push(Joint { name: name.into(), parent, offset, columns });
        loop {
            match self.word()?.to_ascii_lowercase().as_str() {
                "joint" => self.joint(Some(index), depth + 1, joints)?,
                "end" => {
                    self.expect("SITE")?;
                    self.expect("{")?;
                    if self.0.peek().is_some_and(|w| w.eq_ignore_ascii_case("OFFSET")) { self.offset()?; }
                    self.expect("}")?;
                }
                "}" => break,
                other => anyhow::bail!("Unexpected token in BVH hierarchy: {other}"),
            }
        }
        Ok(())
    }
}

/// XSens's anatomical labels differ from Mixamo's shoulder/arm terminology.
fn humanoid(joints: &[Joint]) -> Result<Bindings> {
    let keys: Vec<_> = joints.iter().map(|j| j.name.rsplit([':', '|', '/']).next().unwrap_or(&j.name)).collect();
    let xsens = keys.iter().any(|n| n.eq_ignore_ascii_case("LeftCollar"))
        && keys.iter().any(|n| n.eq_ignore_ascii_case("LeftElbow"));
    let recognized = keys.iter().enumerate().map(|(i, &name)| {
        let lower = name.to_ascii_lowercase();
        let mapped = if xsens {
            match lower.as_str() {
                "chest" => "spine", "chest2" => "chest", "chest3" => "upperChest",
                "leftcollar" => "leftShoulder", "rightcollar" => "rightShoulder",
                "leftshoulder" => "leftUpperArm", "rightshoulder" => "rightUpperArm",
                "leftelbow" => "leftLowerArm", "rightelbow" => "rightLowerArm",
                "leftwrist" => "leftHand", "rightwrist" => "rightHand",
                "lefthip" => "leftUpperLeg", "righthip" => "rightUpperLeg",
                "leftknee" => "leftLowerLeg", "rightknee" => "rightLowerLeg",
                "leftankle" => "leftFoot", "rightankle" => "rightFoot",
                "lefttoe" => "leftToes", "righttoe" => "rightToes",
                _ => name,
            }
        } else {
            match lower.as_str() {
                "lhipjoint" | "rhipjoint" | "lowerbackaux" => "", // auxiliary segments
                "lowerback" => "spine", "upperback" => "chest", "thorax" => "upperChest",
                "lowerneck" => "neck",
                "lclavicle" | "leftcollar" => "leftShoulder", "rclavicle" | "rightcollar" => "rightShoulder",
                "lhumerus" => "leftUpperArm", "rhumerus" => "rightUpperArm",
                "lradius" | "leftelbow" => "leftLowerArm", "rradius" | "rightelbow" => "rightLowerArm",
                "lwrist" | "leftwrist" => "leftHand", "rwrist" | "rightwrist" => "rightHand",
                "lfemur" | "leftthigh" => "leftUpperLeg", "rfemur" | "rightthigh" => "rightUpperLeg",
                "ltibia" | "leftshin" | "leftknee" => "leftLowerLeg", "rtibia" | "rightshin" | "rightknee" => "rightLowerLeg",
                "lfoot" | "leftankle" => "leftFoot", "rfoot" | "rightankle" => "rightFoot",
                "ltoes" => "leftToes", "rtoes" => "rightToes",
                _ => name,
            }
        };
        (i, Some(mapped))
    });
    let mut bindings = clip_retarget::bindings(&serde_json::Value::Null, recognized)?;
    if !bindings.contains_key("hips") &&
        ["Root", "Hip"].iter().any(|n| keys[0].eq_ignore_ascii_case(n)) {
        bindings.insert("hips", 0);
    }
    ensure!(bindings.get("hips") == Some(&0) && bindings.len() >= 2,
        "BVH needs a recognizable humanoid root (Hips/Pelvis/Root) and named body joints");
    Ok(bindings)
}

impl Rig {
    pub(crate) fn read_bvh(bytes: &[u8], label: &str) -> Result<Self> {
        ensure!(bytes.len() as u64 <= MAX_BYTES, "BVH file exceeds 16 MiB");
        let content = std::str::from_utf8(bytes).context("BVH must contain UTF-8/ASCII text")?;
        let spaced = content.trim_start_matches('\u{feff}').replace('{', " { ").replace('}', " } ");
        let mut read = Reader(spaced.split_whitespace().peekable());
        read.expect("HIERARCHY")?;
        read.expect("ROOT")?;
        let mut joints = Vec::new();
        read.joint(None, 0, &mut joints)?;
        let bindings = humanoid(&joints)?;
        read.expect("MOTION")?;
        read.header("Frames")?;
        let frames: usize = read.word()?.parse().context("Invalid BVH frame count")?;
        read.expect("Frame")?;
        read.header("Time")?;
        let step = read.value()?;
        let columns: usize = joints.iter().map(|j| j.columns.len()).sum();
        ensure!((0.0001..=5.).contains(&step) && (1..=50_000).contains(&frames) && columns > 0
            && frames <= MAX_SAMPLES / columns && (frames.max(2) - 1) as f32 * step <= 7200.,
            "Unsupported BVH frame timing or sample count");

        // BVH has no unit metadata. Normalize using rest hip-to-foot height
        // when available, then let the existing retargeter scale to the avatar.
        let mut heights = Vec::with_capacity(joints.len());
        for j in &joints {
            heights.push(j.offset.y + j.parent.map_or(0., |i| heights[i]));
        }
        let height = ["leftFoot", "rightFoot"].iter().filter_map(|name| bindings.get(name))
            .map(|&i| heights[0] - heights[i]).reduce(f32::max).unwrap_or(1.);
        let scale = if height.is_finite() && height > 1e-4 { 1. / height } else { 1. };
        let supported: std::collections::BTreeSet<_> = bindings.values().copied().collect();
        let times: Vec<f32> = (0..frames.max(2)).map(|i| i as f32 * step).collect();
        let mut channels = Vec::new();
        let mut slots = Vec::with_capacity(joints.len());
        for (i, joint) in joints.iter().enumerate() {
            let mut make = |kind| {
                let index = channels.len();
                channels.push(Channel { node: i, kind, interpolation: Interpolation::Linear,
                    times: times.clone(), values: Vec::with_capacity(times.len()) });
                index
            };
            let rotates = supported.contains(&i) && joint.columns.iter().any(|c| matches!(c, AxisChannel::Rotation(_)));
            let translates = i == 0 && joint.columns.iter().any(|c| matches!(c, AxisChannel::Position(_)));
            slots.push((rotates.then(|| make(Property::Rotation)), translates.then(|| make(Property::Translation))));
        }
        ensure!(channels.iter().any(|c| c.kind == Property::Rotation)
            && channels.len() * times.len() <= RETARGET_KEYS, "BVH has no usable rotations or exceeds the clip key limit");
        let mut first_root = Vec3::ZERO;
        let mut rotations = vec![Quat::IDENTITY; joints.len()];
        for frame in 0..frames {
            for (i, (joint, &(_, translation))) in joints.iter().zip(&slots).enumerate() {
                let mut q = Quat::IDENTITY;
                let mut t = Vec3::ZERO;
                for column in &joint.columns {
                    let value = read.value()?;
                    match *column {
                        AxisChannel::Rotation(axis) => {
                            q *= Quat::from_axis_angle([Vec3::X, Vec3::Y, Vec3::Z][axis], value.rem_euclid(360.).to_radians());
                        }
                        AxisChannel::Position(axis) => t[axis] = value,
                    }
                }
                rotations[i] = q;
                if let Some(index) = translation {
                    if frame == 0 { first_root = t; }
                    channels[index].values.push(((joint.offset + t - first_root) * scale).extend(0.));
                }
            }
            // A BVH can have more spinal segments than a VRM. Preserve their
            // rotational contribution at the next mapped joint of each branch.
            for (i, &(slot, _)) in slots.iter().enumerate() {
                let Some(slot) = slot else { continue; };
                let mut q = rotations[i];
                let mut parent = joints[i].parent;
                while let Some(index) = parent.filter(|p| !supported.contains(p)) {
                    q = rotations[index] * q;
                    parent = joints[index].parent;
                }
                channels[slot].values.push(Vec4::from_array(q.normalize().to_array()));
            }
        }
        ensure!(read.0.next().is_none(), "BVH has extra data after its declared frames");
        if frames == 1 {
            for channel in &mut channels { channel.values.push(channel.values[0]); }
        }
        Ok(Self {
            node_names: joints.iter().map(|j| j.name.clone()).collect(),
            local: joints.iter().map(|j| Pose { matrix: None, location: j.offset * scale,
                rotation: Quat::IDENTITY, scale: Vec3::ONE }).collect(),
            order: (0..joints.len()).collect(), parents: joints.iter().map(|j| j.parent).collect(),
            skins: Vec::new(), embedded_count: 1,
            clips: vec![Clip { name: label.into(), duration: *times.last().unwrap(), channels, raw_morphs: Vec::new() }],
            constraints: Default::default(), springs: Default::default(),
            humanoid: bindings, vrm_humanoid: false, bvh_source: true,
            spans: Vec::new(), source: Vec::new(), binary_morphs: [false; crate::mouth::MORPH_COUNT],
            raw_names: Vec::new(), raw_semantic_names: Vec::new(), raw_rest: [0.; crate::mouth::RAW_MORPH_LIMIT], blink_rules: Default::default(),
            face_bones: Default::default(), body_pose: Default::default(),
            left_arm: None, right_arm: None, legs: [None; 2], grounded_soles: [None; 2],
        })
    }
}

#[cfg(test)]
pub(crate) const TEST_MOTION: &str = "HIERARCHY
ROOT Hips {
 OFFSET 0 100 0
 CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
 JOINT LeftArm { OFFSET 0 25 0 CHANNELS 3 Zrotation Xrotation Yrotation
   JOINT LeftForeArm { OFFSET 0 25 0 CHANNELS 3 Xrotation Yrotation Zrotation
     JOINT LeftHand { OFFSET 0 25 0 CHANNELS 0 End Site { OFFSET 0 10 0 } }
   }
 }
 JOINT LeftFoot { OFFSET 0 -100 0 CHANNELS 0 End Site { OFFSET 0 0 10 } }
}
MOTION
Frames: 3
Frame Time: 0.04
40 0 -10 0 0 0  0 0 0  0 0 0
55 0 -10 0 0 0  30 35 19  20 30 40
65 0 -10 0 0 0  60 23 33  40 50 60
";

#[test]
fn bvh_respects_channel_order_timing_and_normalizes_travel() -> Result<()> {
    let rig = Rig::read_bvh(TEST_MOTION.as_bytes(), "Gesture")?;
    let clip = &rig.clips[0];
    assert_eq!(clip.duration, 0.08);
    let arm = rig.humanoid["leftUpperArm"];
    let track = clip.channels.iter().find(|c| c.node == arm && c.kind == Property::Rotation).unwrap();
    let expect = Quat::from_rotation_z(30_f32.to_radians()) * Quat::from_rotation_x(35_f32.to_radians())
        * Quat::from_rotation_y(19_f32.to_radians());
    let midpoint = Quat::from_array(track.sample(0.02).to_array());
    assert!(midpoint.dot(Quat::IDENTITY.slerp(expect, 0.5)).abs() > 0.99999);
    let travel = clip.channels.iter().find(|c| c.kind == Property::Translation).unwrap();
    assert!(travel.sample(0.).truncate().abs_diff_eq(Vec3::Y, 1e-5));
    assert!(travel.sample(0.04).truncate().abs_diff_eq(Vec3::new(0.15, 1., 0.), 1e-5));
    for value in [
        TEST_MOTION.replace("Frames: 3", "Frames: 4"),
        TEST_MOTION.replace("Frames: 3", "Frames: 2"),
        TEST_MOTION.replace("0.04", "NaN"),
        TEST_MOTION.replace("Zrotation Xrotation", "Xrotation Xrotation"),
    ] {
        assert!(Rig::read_bvh(value.as_bytes(), "Invalid").is_err());
    }
    Ok(())
}

#[test]
fn imported_bvh_drives_avatar_and_reopens_without_external_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Gesture.bvh");
    std::fs::write(&file, TEST_MOTION)?;
    let actor_path = dir.path().join("Test.vrm");
    super::test_hand_avatar(&actor_path)?;
    let mut project = crate::project::Project::create(dir.path(), "BVH Test")?;
    let target = project.import(&actor_path)?;
    let source = project.import(&file)?;
    assert!(project.assets[source].animation_only() && project.place(source).is_err());
    let actor = project.place(target)?;
    let clip = project.install_retargeted_clip(target, source, 0, false)?;
    assert_eq!(project.install_retargeted_clip(target, source, 0, false)?, clip);
    project.actors[actor].animation_sections.push(Section { playback: Playback {
        repeat: false, ..Playback::new(clip)
    }, end: 3 });
    project.save()?;
    std::fs::remove_file(file)?;
    let reopened = crate::project::Project::open_existing(&project.root)?;
    let skin = |at, p: &crate::project::Project| {
        let rig = p.assets[target].mesh.rig.as_ref().unwrap();
        assert_eq!(rig.clips[clip].name, "BVH: Gesture");
        rig.skin_sample(p.actors[actor].rig_sample(rig, at, 24)).unwrap()
            .into_iter().map(|v| v.position).collect::<Vec<_>>()
    };
    assert_ne!(skin(0., &reopened), skin(1.5, &reopened));
    assert_eq!(skin(1.5, &project), skin(1.5, &reopened));
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires the local motion shelf and a test VRM"]
fn curated_motion_shelf_retargets_every_installed_take() -> Result<()> {
    let folder = std::path::PathBuf::from(std::env::var_os("R3D_CURATED_MOTION_ROOT")
        .context("motion shelf fixture")?);
    let fixture = std::path::PathBuf::from(std::env::var_os("R3D_BVH_TEST_VRM")
        .context("VRM fixture")?);
    let avatar = crate::import::load(&fixture)?.rig.context("VRM rig")?;
    let mut count = 0;
    for sub in ["100STYLE", "ACCAD Everyday Actions", "Quaternius CC0"] {
        let mut category = 0;
        for entry in std::fs::read_dir(folder.join(sub))? {
            let path = entry?.path();
            if !path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e, "bvh" | "glb")) { continue; }
            let rig = crate::import::load(&path)
                .with_context(|| format!("Read {}", path.display()))?.rig.context("Source rig")?;
            ensure!(!rig.retarget_sources().is_empty(), "No takes in {}", path.display());
            for (i, original) in rig.retarget_sources().iter().enumerate() {
                let clip = avatar.retarget_clip(&rig, i, false, true)
                    .with_context(|| format!("{} / {}", path.display(), original.name))?;
                assert!(clip.duration > 0. && !clip.channels.is_empty());
                category += 1;
            }
        }
        println!("{sub}: {category} compatible takes");
        count += category;
    }
    assert!(count >= 50, "Expected the curated starter shelf");
    Ok(())
}
