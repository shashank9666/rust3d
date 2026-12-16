//! Matching and rest-relative retargeting for humanoid rotation and hips translation.
//! Rig import/sampling owns source discovery, hierarchy traversal, and clip persistence.

use anyhow::{ensure, Result};
use glam::{Quat, Vec3, Vec4};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const BONES: &[&str] = &[
    "hips",
    "spine",
    "chest",
    "upperChest",
    "neck",
    "head",
    "leftEye",
    "rightEye",
    "jaw",
    "leftShoulder",
    "rightShoulder",
    "leftUpperArm",
    "rightUpperArm",
    "leftLowerArm",
    "rightLowerArm",
    "leftHand",
    "rightHand",
    "leftUpperLeg",
    "rightUpperLeg",
    "leftLowerLeg",
    "rightLowerLeg",
    "leftFoot",
    "rightFoot",
    "leftToes",
    "rightToes",
    "leftThumbMetacarpal",
    "leftThumbProximal",
    "leftThumbDistal",
    "leftIndexProximal",
    "leftIndexIntermediate",
    "leftIndexDistal",
    "leftMiddleProximal",
    "leftMiddleIntermediate",
    "leftMiddleDistal",
    "leftRingProximal",
    "leftRingIntermediate",
    "leftRingDistal",
    "leftLittleProximal",
    "leftLittleIntermediate",
    "leftLittleDistal",
    "rightThumbMetacarpal",
    "rightThumbProximal",
    "rightThumbDistal",
    "rightIndexProximal",
    "rightIndexIntermediate",
    "rightIndexDistal",
    "rightMiddleProximal",
    "rightMiddleIntermediate",
    "rightMiddleDistal",
    "rightRingProximal",
    "rightRingIntermediate",
    "rightRingDistal",
    "rightLittleProximal",
    "rightLittleIntermediate",
    "rightLittleDistal",
];

pub(crate) type Bindings = BTreeMap<&'static str, usize>;

fn normalized_name(name: &str) -> String {
    let leaf = name.rsplit([':', '|', '/']).next().unwrap_or(name);
    let key: String = leaf
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    key.strip_prefix("mixamorig").unwrap_or(&key).to_owned()
}

// Resolve common mannequin-style suffixes on actual skin joints only. Do
// not guess from a substring: twist, IK and auxiliary joints are independent.
fn mannequin_bone(key: &str) -> Option<&'static str> {
    let (side, stem) = if let Some(s) = key.strip_suffix('l') {
        ("left", s)
    } else {
        ("right", key.strip_suffix('r')?)
    };
    let part = match stem {
        "clavicle" => "Shoulder",
        "upperarm" => "UpperArm",
        "lowerarm" => "LowerArm",
        "hand" => "Hand",
        "thigh" => "UpperLeg",
        "calf" => "LowerLeg",
        "foot" => "Foot",
        "ball" => "Toes",
        _ => {
            let (digit, segment) = stem.split_at_checked(stem.len().checked_sub(2)?)?;
            let finger = match digit {
                "index" => "Index",
                "middle" => "Middle",
                "ring" => "Ring",
                "pinky" => "Little",
                "thumb" => "Thumb",
                _ => return None,
            };
            let section = match (digit, segment) {
                ("thumb", "01") => "Metacarpal",
                ("thumb", "02") | (_, "01") => "Proximal",
                (_, "02") => "Intermediate",
                (_, "03") => "Distal",
                _ => return None,
            };
            return BONES.iter().copied().find(|b| {
                b.strip_prefix(side).and_then(|s| s.strip_prefix(finger)) == Some(section)
            });
        }
    };
    BONES.iter().copied().find(|b| b.strip_prefix(side) == Some(part))
}

fn glb_name(name: &str) -> Option<&'static str> {
    let key = normalized_name(name);
    let mixamo_alias = match key.as_str() {
        "pelvis" => "hips",
        "spine01" => "spine",
        "spine02" => "chest",
        "spine03" => "upperChest",
        "neck01" => "neck",
        "spine1" => "chest",
        "spine2" => "upperChest",
        "leftarm" => "leftUpperArm",
        "rightarm" => "rightUpperArm",
        "leftforearm" => "leftLowerArm",
        "rightforearm" => "rightLowerArm",
        "leftupleg" => "leftUpperLeg",
        "rightupleg" => "rightUpperLeg",
        "leftleg" => "leftLowerLeg",
        "rightleg" => "rightLowerLeg",
        "lefttoebase" => "leftToes",
        "righttoebase" => "rightToes",
        _ => return BONES.iter().copied().find(|b| b.eq_ignore_ascii_case(&key))
            .or_else(|| mannequin_bone(&key)),
    };
    Some(mixamo_alias)
}

/// Prefer explicit VRM bindings; only ordinary GLBs use conservative unique name matches.
/// Caller supplies eligible animation joints only (e.g. joints of the chosen skin).
pub(crate) fn bindings<'a>(
    json: &Value,
    joints: impl IntoIterator<Item = (usize, Option<&'a str>)>,
) -> Result<Bindings> {
    let joints: BTreeMap<usize, Option<&str>> = joints.into_iter().collect();
    let mut out = Bindings::new();
    let mut reverse = BTreeSet::new();
    if let Some(bones) = json.pointer("/extensions/VRMC_vrm/humanoid/humanBones")
        .or_else(|| json.pointer("/extensions/VRMC_vrm_animation/humanoid/humanBones"))
    {
        let bones = bones
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("Invalid VRM 1 humanBones"))?;
        for &name in BONES {
            if let Some(bone) = bones.get(name) {
                explicit_binding(&mut out, &mut reverse, &joints, name, bone)?;
            }
        }
    } else if let Some(bones) = json.pointer("/extensions/VRM/humanoid/humanBones") {
        let bones = bones
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("Invalid VRM 0 humanBones"))?;
        for bone in bones {
            let Some(raw) = bone.get("bone").and_then(Value::as_str) else {
                continue;
            };
            // VRM 0 thumb labels start at proximal; VRM 1 starts at metacarpal.
            let raw = match raw {
                "leftThumbProximal" => "leftThumbMetacarpal",
                "rightThumbProximal" => "rightThumbMetacarpal",
                "leftThumbIntermediate" => "leftThumbProximal",
                "rightThumbIntermediate" => "rightThumbProximal",
                _ => raw,
            };
            if let Some(name) = BONES.iter().copied().find(|&b| b == raw) {
                explicit_binding(&mut out, &mut reverse, &joints, name, bone)?;
            }
        }
    } else if json.pointer("/extensions/VRMC_vrm").is_none()
        && json.pointer("/extensions/VRM").is_none()
    {
        let mut ambiguous = BTreeSet::new();
        for (node, label) in joints {
            let Some(name) = label.and_then(glb_name) else {
                continue;
            };
            if out.insert(name, node).is_some() {
                ambiguous.insert(name);
            }
        }
        out.retain(|name, _| !ambiguous.contains(name));
    }
    Ok(out)
}

fn explicit_binding(
    out: &mut Bindings,
    reverse: &mut BTreeSet<usize>,
    joints: &BTreeMap<usize, Option<&str>>,
    name: &'static str,
    bone: &Value,
) -> Result<()> {
    let node = bone
        .get("node")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| anyhow::anyhow!("Invalid node for humanoid bone {name}"))?;
    // Optional bones outside the selected skin, e.g. unused eye joints, do not map.
    if joints.contains_key(&node) {
        ensure!(
            !out.contains_key(name) && reverse.insert(node),
            "Duplicate humanoid binding: {name}"
        );
        out.insert(name, node);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RestJoint {
    pub local_rotation: Quat,
    /// Rest orientation after ancestry and the model-to-common-frame conversion.
    pub common_rotation: Quat,
    pub local_translation: Vec3,
    /// Parent rotation in the common frame (including the model correction).
    pub common_parent_rotation: Quat,
}

fn unit(q: Quat) -> Option<Quat> {
    let l2 = q.length_squared();
    (l2.is_finite() && l2 > 1.0e-12).then(|| q.normalize())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct JointMap {
    pub target: usize,
    left: Quat,
    right: Quat,
    hips_motion: Option<HipsMotion>,
}

#[derive(Clone, Copy, Debug)]
struct HipsMotion {
    source_rest: Vec3,
    target_rest: Vec3,
    basis: Quat,
    ratio: f32,
}

impl JointMap {
    fn new(
        target: usize,
        source: RestJoint,
        dest: RestJoint,
        hips_ratio: Option<f32>,
    ) -> Option<Self> {
        let source_local = unit(source.local_rotation)?;
        let dest_local = unit(dest.local_rotation)?;
        let bridge = unit(dest.common_rotation)?.conjugate() * unit(source.common_rotation)?;
        let hips_motion = if let Some(ratio) = hips_ratio {
            if !source.local_translation.is_finite() || !dest.local_translation.is_finite() {
                return None;
            }
            Some(HipsMotion {
                source_rest: source.local_translation,
                target_rest: dest.local_translation,
                basis: unit(dest.common_parent_rotation)?.conjugate()
                    * unit(source.common_parent_rotation)?,
                ratio,
            })
        } else {
            None
        };
        Some(Self {
            target,
            left: dest_local * bridge * source_local.conjugate(),
            right: bridge.conjugate(),
            hips_motion,
        })
    }

    /// The same linear quaternion basis transform applies to cubic tangents. Do not normalize
    /// tangents or flip individual sample signs: that would change a glTF cubic curve.
    pub(crate) fn rotation(self, value: Vec4, tangent: bool) -> Option<Vec4> {
        if !value.is_finite() {
            return None;
        }
        let q = self.left * Quat::from_array(value.to_array()) * self.right;
        if tangent {
            q.is_finite().then(|| Vec4::from_array(q.to_array()))
        } else {
            unit(q).map(|q| Vec4::from_array(q.to_array()))
        }
    }

    /// Hips only. The rest offset is never added to cubic derivative values.
    pub(crate) fn translation(self, value: Vec3, tangent: bool) -> Option<Vec3> {
        let h = self.hips_motion?;
        let v = if tangent {
            (h.basis * value) * h.ratio
        } else {
            h.target_rest + (h.basis * (value - h.source_rest)) * h.ratio
        };
        v.is_finite().then_some(v)
    }
}

/// Build once per source/target pair. Supply hip heights in corresponding parent-local distance
/// units if known, to account for character size and uniform model scale. Matrix-authored or
/// reflected/sheared joints should be omitted by the caller rather than decomposed incorrectly.
pub(crate) fn map_joints(
    source: &Bindings,
    target: &Bindings,
    source_pose: &[Option<RestJoint>],
    target_pose: &[Option<RestJoint>],
    hip_heights: Option<(f32, f32)>,
) -> Result<BTreeMap<usize, JointMap>> {
    let ratio = if let Some((src, dst)) = hip_heights {
        ensure!(src > 0. && dst > 0., "Hip heights must be positive");
        let ratio = dst / src;
        ensure!((0.01..=100.).contains(&ratio), "Unsupported hip size ratio");
        ratio
    } else {
        1.
    };
    let mut map = BTreeMap::new();
    for (&bone, &src) in source {
        let Some(&dst) = target.get(bone) else {
            continue;
        };
        let (Some(Some(a)), Some(Some(b))) = (source_pose.get(src), target_pose.get(dst)) else {
            continue;
        };
        if let Some(joint) = JointMap::new(dst, *a, *b, (bone == "hips").then_some(ratio)) {
            map.insert(src, joint);
        }
    }
    ensure!(!map.is_empty(), "No compatible humanoid joints");
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn as_vec(q: Quat) -> Vec4 {
        Vec4::from_array(q.to_array())
    }
    fn close_quat(a: Quat, b: Quat) {
        assert!(a.dot(b).abs() > 0.99999, "{a:?} != {b:?}");
    }

    #[test]
    fn bindings_use_vrm_first_translate_thumb_and_omit_ambiguous_glb_names() -> Result<()> {
        let joints = [
            (0, Some("mixamorig:Hips")),
            (1, Some("LeftArm")),
            (2, Some("left_upper_arm")),
            (3, Some("mixamorigRightForeArm")),
            (4, Some("Rig|Head")),
            (5, None),
        ];
        assert_eq!(
            bindings(&Value::Null, joints)?,
            Bindings::from([("head", 4), ("hips", 0), ("rightLowerArm", 3)])
        );
        let vrm1 = json!({"extensions":{"VRMC_vrm":{"humanoid":{"humanBones":{"hips":{"node":5},"leftUpperArm":{"node":2}}}}}});
        assert_eq!(
            bindings(&vrm1, joints)?,
            Bindings::from([("hips", 5), ("leftUpperArm", 2)])
        );
        let vrm0 = json!({"extensions":{"VRM":{"humanoid":{"humanBones":[{"bone":"leftThumbProximal","node":4},{"bone":"leftThumbIntermediate","node":5}]}}}});
        assert_eq!(
            bindings(&vrm0, joints)?,
            Bindings::from([("leftThumbMetacarpal", 4), ("leftThumbProximal", 5)])
        );
        let invalid = json!({"extensions":{"VRMC_vrm":{"humanoid":{"humanBones":{"hips":{"node":5},"leftUpperArm":{"node":5}}}}}});
        assert!(bindings(&invalid, joints).is_err());
        Ok(())
    }

    #[test]
    fn mannequin_suffixes_resolve_without_guessing_twists_or_overriding_vrm() -> Result<()> {
        let labels = [
            "rig|pelvis", "spine_01", "spine_02", "spine_03", "neck_01", "thigh_l",
            "calf_L", "foot_l", "ball_l", "clavicle_r", "upperarm_r", "lowerarm_r",
            "hand_r", "pinky_02_l", "thumb_01_r", "thumb_02_r", "index_03_l",
            "upperarm_twist_01_r", "ik_foot_l", "lowerarm_prox_l", "index_metacarpal_l",
        ];
        let joints = labels.iter().copied().map(Some).enumerate();
        let mapped = bindings(&Value::Null, joints.clone())?;
        let wanted = [
            "hips", "spine", "chest", "upperChest", "neck", "leftUpperLeg", "leftLowerLeg",
            "leftFoot", "leftToes", "rightShoulder", "rightUpperArm", "rightLowerArm",
            "rightHand", "leftLittleIntermediate", "rightThumbMetacarpal",
            "rightThumbProximal", "leftIndexDistal",
        ];
        assert_eq!(mapped.len(), wanted.len());
        for (i, bone) in wanted.iter().enumerate() { assert_eq!(mapped[*bone], i); }
        let mixed = bindings(&Value::Null, joints.clone().chain([(100, Some("LeftFoot"))]))?;
        assert!(!mixed.contains_key("leftFoot"));
        let vrm = json!({"extensions":{"VRMC_vrm":{"humanoid":{"humanBones":{"hips":{"node":1}}}}}});
        assert_eq!(bindings(&vrm, joints)?, Bindings::from([("hips", 1)]));
        Ok(())
    }

    #[test]
    fn retargets_rest_delta_in_common_frame_and_scales_only_hips_travel() -> Result<()> {
        let a = RestJoint {
            local_rotation: Quat::from_rotation_y(0.3),
            common_rotation: Quat::from_rotation_z(-0.8),
            local_translation: Vec3::Y,
            common_parent_rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        };
        let b = RestJoint {
            local_rotation: Quat::from_rotation_x(-0.4),
            common_rotation: Quat::from_rotation_y(1.2),
            local_translation: Vec3::Y * 6.,
            common_parent_rotation: Quat::IDENTITY,
        };
        let src = Bindings::from([("hips", 0), ("head", 1)]);
        let dst = Bindings::from([("head", 0), ("hips", 1)]);
        let map = map_joints(&src, &dst, &[Some(a); 2], &[Some(b); 2], Some((1., 2.)))?;
        let hips = map[&0];
        assert_eq!(hips.target, 1);
        assert_eq!(map[&1].target, 0);
        close_quat(
            Quat::from_array(
                hips.rotation(as_vec(a.local_rotation), false)
                    .unwrap()
                    .to_array(),
            ),
            b.local_rotation,
        );
        let delta = Quat::from_axis_angle(Vec3::new(1., 2., 3.).normalize(), 0.7);
        let out = Quat::from_array(
            hips.rotation(as_vec(a.local_rotation * delta), false)
                .unwrap()
                .to_array(),
        );
        close_quat(
            b.common_rotation
                * (b.local_rotation.conjugate() * out)
                * b.common_rotation.conjugate(),
            a.common_rotation * delta * a.common_rotation.conjugate(),
        );
        let p = hips.translation(Vec3::Y + Vec3::Z, false).unwrap();
        assert!(p.abs_diff_eq(Vec3::Y * 6. + Vec3::X * 2., 1e-5));
        assert!(hips
            .translation(Vec3::Z, true)
            .unwrap()
            .abs_diff_eq(Vec3::X * 2., 1e-5));
        assert!(map[&1].translation(Vec3::ONE, false).is_none());
        assert!(map_joints(&src, &dst, &[None; 2], &[Some(b); 2], None).is_err());
        assert!(map_joints(&src, &dst, &[Some(a); 2], &[Some(b); 2], Some((0., 2.))).is_err());
        Ok(())
    }

    #[test]
    fn quaternion_tangent_transform_is_linear_and_keeps_zero_and_sign() {
        let rest = RestJoint {
            local_rotation: Quat::IDENTITY,
            common_rotation: Quat::IDENTITY,
            local_translation: Vec3::ZERO,
            common_parent_rotation: Quat::IDENTITY,
        };
        let target = RestJoint {
            common_rotation: Quat::from_rotation_y(1.2),
            ..rest
        };
        let m = JointMap::new(9, rest, target, None).unwrap();
        let a = Vec4::new(-0.4, 2., -12., 3.);
        let b = Vec4::new(4., 2., 1., -4.);
        let f = |v| m.rotation(v, true).unwrap();
        assert!(f(a + b).abs_diff_eq(f(a) + f(b), 1e-5));
        assert_eq!(f(Vec4::ZERO), Vec4::ZERO);
        assert!(f(-a).abs_diff_eq(-f(a), 1e-6));
        assert!(m.rotation(Vec4::ZERO, false).is_none());
    }
}
