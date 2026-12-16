//! Timeline-only body overrides, evaluated after clips and before face and IK.
use super::{similarity_rotation, Pose, Rig};
use glam::{EulerRot, Mat4, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum Channel { Pelvis, Head }

impl Channel {
    pub(crate) const ALL: [Self; 2] = [Self::Pelvis, Self::Head];

    pub(crate) fn label(self) -> &'static str {
        match self { Self::Pelvis => "Pelvis Offset", Self::Head => "Head Rotation" }
    }

    pub(crate) fn limit(self) -> f32 { match self { Self::Pelvis => 5., Self::Head => 180. } }

    pub(crate) fn valid(self, v: Vec3) -> bool {
        v.is_finite() && v.abs().max_element() <= self.limit()
    }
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

#[derive(Clone, Debug, Default)]
pub(crate) struct Controls {
    pelvis: Option<(usize, Mat4)>,
    head: Option<usize>,
    pub(crate) skeleton: Vec<Joint>,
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
        Self { pelvis, head: mapped("head"), skeleton }
    }

    pub(crate) fn supports(&self, channel: Channel) -> bool {
        match channel { Channel::Pelvis => self.pelvis.is_some(), Channel::Head => self.head.is_some() }
    }

    pub(super) fn apply(&self, pose: &mut [Pose], offsets: [Vec3; 2]) {
        let [pelvis, head] = offsets;
        if pelvis != Vec3::ZERO && Channel::Pelvis.valid(pelvis) {
            if let Some((joint, model_to_bind_parent)) = self.pelvis {
                pose[joint].location += model_to_bind_parent.transform_vector3(pelvis);
            }
        }
        if head != Vec3::ZERO && Channel::Head.valid(head) {
            if let Some(joint) = self.head {
                let v = head * (std::f32::consts::PI / 180.);
                let delta = Quat::from_euler(EulerRot::YXZ, v.y, v.x, v.z);
                pose[joint].rotation = (pose[joint].rotation * delta).normalize();
            }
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
