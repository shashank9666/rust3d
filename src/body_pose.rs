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

#[test]
fn layered_offsets_do_not_leak_before_first_key_and_interpolate_to_reset() {
    let keys = [(Channel::Pelvis, [(8, Vec3::ONE), (12, Vec3::ZERO)].into())].into();
    assert_eq!(sample(&keys, Channel::Pelvis, 7.5), Vec3::ZERO);
    assert_eq!(sample(&keys, Channel::Pelvis, 8.), Vec3::ONE);
    assert_eq!(sample(&keys, Channel::Pelvis, 9.5), Vec3::splat(0.625));
    assert_eq!(sample(&keys, Channel::Pelvis, 12.), Vec3::ZERO);
    assert_eq!(sample(&keys, Channel::Head, 8.), Vec3::ZERO);
}
