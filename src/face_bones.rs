//! Independent, additive eye aim and jaw opening on mapped humanoid joints.
//! Resolve bind-space axes at import, never by looking up names during playback.
use super::{similarity_rotation, Pose, Rig};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::{collections::BTreeMap, ops::RangeInclusive};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum Channel {
    EyeYaw,
    EyePitch,
    JawOpen,
}

impl Channel {
    pub(crate) const ALL: [Self; 3] = [Self::EyeYaw, Self::EyePitch, Self::JawOpen];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::EyeYaw => "Eye yaw",
            Self::EyePitch => "Eye pitch",
            Self::JawOpen => "Jaw open",
        }
    }
}

pub(crate) type Keys = BTreeMap<Channel, BTreeMap<u32, f32>>;

#[derive(Clone, Copy, Debug)]
struct Joint {
    node: usize,
    right: Vec3,
    up: Vec3,
}

#[derive(Clone, Debug)]
struct Eyes {
    pair: [Joint; 2],
    yaw: f32,
    down: f32,
    up: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Controls {
    eyes: Option<Eyes>,
    jaw: Option<Joint>,
}

impl Controls {
    pub(super) fn read(rig: &Rig, global: &[Mat4], json: &Value) -> Self {
        let bone = |name| rig.humanoid.get(name).copied();
        let Some(head) = bone("head") else {
            return Self::default();
        };
        // glTF is Y-up. Infer the character's right from anatomical labels,
        // not a fixed +/-X convention or a particular exporter's bone roll.
        let right = [
            ("leftEye", "rightEye"),
            ("leftUpperArm", "rightUpperArm"),
            ("leftUpperLeg", "rightUpperLeg"),
        ]
        .into_iter()
        .find_map(|(l, r)| {
            let delta = global[bone(r)?].w_axis - global[bone(l)?].w_axis;
            delta.truncate().with_y(0.).try_normalize()
        });
        let Some(right) = right else {
            return Self::default();
        };
        let joint = |name| -> Option<Joint> {
            let node = bone(name)?;
            // A face joint may have helper parents, but must not be a body
            // joint, a sibling rig, or the target of a later VRM constraint.
            let mut parent = rig.parents[node]?;
            while parent != head {
                if rig.humanoid.values().any(|&i| i == parent) {
                    return None;
                }
                parent = rig.parents[parent]?;
            }
            if rig.local[node].matrix.is_some()
                || json["nodes"][node]
                    .pointer("/extensions/VRMC_node_constraint")
                    .is_some()
                || !rig.spans.iter().any(|span| {
                    let skin = &rig.skins[span.skin];
                    let Some(index) = skin.joints.iter().position(|&i| i == node) else {
                        return false;
                    };
                    span.vertices.iter().any(|v| {
                        v.joints
                            .into_iter()
                            .zip(v.weights)
                            .any(|(j, w)| usize::from(j) == index && w > 0.)
                    })
                })
            {
                return None;
            }
            let inverse = similarity_rotation(global[node])?.conjugate();
            Some(Joint {
                node,
                right: inverse * right,
                up: inverse * Vec3::Y,
            })
        };
        let look = &json["extensions"]["VRMC_vrm"]["lookAt"];
        let morph_gaze = look["type"] == "expression"
            || json
                .pointer("/extensions/VRM/firstPerson/lookAtTypeName")
                .and_then(Value::as_str)
                == Some("BlendShape");
        // The track stores the actual bone offset in degrees (not a look-at
        // input angle). Use the smaller inner/outer limit for conjugate gaze.
        let limit = |name: &str, max: f32| {
            look[name]["outputScale"]
                .as_f64()
                .map_or(max, |v| (v as f32).clamp(0., max))
        };
        let eyes = if morph_gaze {
            None
        } else {
            joint("leftEye").zip(joint("rightEye")).map(|(l, r)| Eyes {
                pair: [l, r],
                yaw: limit("rangeMapHorizontalInner", 30.)
                    .min(limit("rangeMapHorizontalOuter", 30.)),
                up: limit("rangeMapVerticalUp", 20.),
                down: limit("rangeMapVerticalDown", 25.),
            })
        };
        Self {
            eyes,
            jaw: joint("jaw"),
        }
    }

    pub(crate) fn range(&self, channel: Channel) -> Option<RangeInclusive<f32>> {
        let allowed = match channel {
            Channel::EyeYaw => {
                let y = self.eyes.as_ref()?.yaw;
                -y..=y
            }
            Channel::EyePitch => {
                let eyes = self.eyes.as_ref()?;
                -eyes.down..=eyes.up
            }
            Channel::JawOpen => {
                self.jaw?;
                0.0..=30.0
            }
        };
        (allowed.start() < allowed.end()).then_some(allowed)
    }

    pub(super) fn apply(&self, local: &mut [Pose], degrees: [f32; 3]) {
        let [yaw, pitch, jaw] = degrees.map(f32::to_radians);
        let add = |pose: &mut Pose, delta: Quat| {
            // Compose in the joint's bind axes. Keep its clip rotation and
            // follow the animated parent, including through clip crossfades.
            pose.rotation = (pose.rotation * delta).normalize();
        };
        if yaw != 0. || pitch != 0. {
            if let Some(eyes) = &self.eyes {
                for eye in eyes.pair {
                    let delta = Quat::from_axis_angle(eye.up, -yaw)
                        * Quat::from_axis_angle(eye.right, pitch);
                    add(&mut local[eye.node], delta);
                }
            }
        }
        if let Some(hinge) = self.jaw.filter(|_| jaw != 0.) {
            add(
                &mut local[hinge.node],
                Quat::from_axis_angle(hinge.right, -jaw),
            );
        }
    }
}

#[cfg(test)]
pub(crate) fn test_avatar(path: &std::path::Path) -> anyhow::Result<()> {
    // Exercise import and skinning with the original six-vertex fixture. The
    // moving head carries two oppositely rolled eyes and a separate jaw.
    use serde_json::json;
    crate::mouth::test_blink_avatar(path)?;
    let bytes = std::fs::read(path)?;
    let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
    let mut v: Value = serde_json::from_slice(&glb.json)?;
    v["nodes"][2]["children"] = json!([3, 4, 5]);
    let data = glb.bin.as_mut().unwrap().to_mut();
    let offset = data.len();
    data.extend_from_within(312..440);
    for (pos, roll) in [
        (Vec3::new(0.3, 0.9, -0.4), 1.2),
        (Vec3::new(-0.3, 0.9, -0.4), -0.8),
        (Vec3::new(0., -0.55, -0.45), 0.2),
    ] {
        let q = Quat::from_rotation_z(roll);
        v["nodes"].as_array_mut().unwrap().push(json!({
            "translation":pos.to_array(), "rotation":q.to_array()
        }));
        let bind = Mat4::from_rotation_translation(q, pos + Vec3::Y * 0.75);
        for n in bind.inverse().to_cols_array() {
            data.extend(n.to_le_bytes());
        }
    }
    for (i, joint) in [4_u16, 4, 1, 1, 3, 2].into_iter().enumerate() {
        data[144 + i * 8..146 + i * 8].copy_from_slice(&joint.to_le_bytes());
    }
    v["skins"][0]["joints"] = json!([1, 2, 3, 4, 5]);
    v["buffers"][0]["byteLength"] = json!(data.len());
    v["bufferViews"][5]["byteOffset"] = json!(offset);
    v["bufferViews"][5]["byteLength"] = json!(320);
    v["accessors"][5]["count"] = json!(5);
    let vrm = &mut v["extensions"]["VRMC_vrm"];
    vrm["humanoid"] = json!({"humanBones":{
        "hips":{"node":1},"head":{"node":2},"leftEye":{"node":3},"rightEye":{"node":4},"jaw":{"node":5}
    }});
    vrm["lookAt"] = json!({
        "type":"bone", "rangeMapHorizontalInner":{"outputScale":15},
        "rangeMapHorizontalOuter":{"outputScale":18},
        "rangeMapVerticalUp":{"outputScale":9}, "rangeMapVerticalDown":{"outputScale":12}
    });
    glb.json = serde_json::to_vec(&v)?.into();
    std::fs::write(path, glb.to_vec()?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Channel::*, *};
    use crate::{
        mouth::{Face, Shape},
        project::Project,
        rig::{Playback, Sample},
    };
    use anyhow::Result;

    #[test]
    fn signed_offsets_survive_reopen_and_preserve_animated_head_morphs_and_bind_roll() -> Result<()>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("face-bones.vrm");
        test_avatar(&path)?;
        let mut p = Project::open(dir.path())?;
        let asset = p.import(&path)?;
        let actor = p.place(asset)?;
        p.save()?;
        let legacy = Project::open_existing(dir.path())?;
        assert!(legacy.actors[actor].face_bone_keys.is_empty());
        let a = &mut p.actors[actor];
        a.face_bone_keys = [
            (EyeYaw, [(0, 0.), (10, 15.)].into()),
            (EyePitch, [(0, 0.), (10, -12.)].into()),
            (JawOpen, [(0, 0.), (10, 30.)].into()),
        ]
        .into();
        assert!(a.has_skeletal_animation());
        a.playback = Some(Playback::new(0));
        a.face_keys.insert(Face::Blink, [(10, 0.4)].into());
        a.mouth_keys.insert(10, Shape::A);
        assert!(p.sequence.set_duration(10, &p.actors).is_err());
        p.save()?;
        let saved = Project::open_existing(dir.path())?;
        let item = &saved.actors[actor];
        let rig = saved.assets[asset].mesh.rig.as_ref().unwrap();
        assert_eq!(item.face_bone_keys, p.actors[actor].face_bone_keys);
        assert_eq!(rig.face_bones.range(EyeYaw), Some(-15.0..=15.0));
        assert_eq!(rig.face_bones.range(EyePitch), Some(-12.0..=9.0));
        for f in [10., 5., 3.5, 0., 10.] {
            let sample = item.rig_sample(rig, f, 24);
            assert_eq!(sample, p.actors[actor].rig_sample(rig, f, 24));
            let t = f / 10.;
            let eased = t * t * (3. - 2. * t);
            assert!((sample.face_angles[0] - 15. * eased).abs() < 1e-5);
        }
        let sample = item.rig_sample(rig, 10., 24);
        assert_eq!(sample.face[Face::Blink.slot()], 0.4);
        assert!(sample.mouth[Shape::A.slot().unwrap()] > 0.);
        let neutral = Sample {
            face_angles: [0.; 3],
            ..sample
        };
        let (_, baseline) = rig.solved_pose(neutral);
        let (_, animated) = rig.solved_pose(sample);
        assert_eq!(baseline[..3], animated[..3]);
        assert_ne!(baseline[2], rig.solved_pose(Sample::default()).1[2]);
        let gaze = Quat::from_rotation_y(-15.0_f32.to_radians())
            * Quat::from_rotation_x(12.0_f32.to_radians());
        for (i, delta) in [
            (3, gaze),
            (4, gaze),
            (5, Quat::from_rotation_x(30.0_f32.to_radians())),
        ] {
            let local = baseline[2].inverse() * baseline[i];
            let expected = baseline[2]
                * Mat4::from_rotation_translation(
                    delta * similarity_rotation(local).unwrap(),
                    local.w_axis.truncate(),
                );
            assert!(animated[i].abs_diff_eq(expected, 1e-5));
        }
        for face_angles in [[12., 0., 0.], [0., 9., 0.], [0., 0., 22.]] {
            let vertices = rig
                .skin_sample(Sample {
                    face_angles,
                    ..neutral
                })
                .unwrap();
            let base = rig.skin_sample(neutral).unwrap();
            assert!(vertices
                .iter()
                .zip(base)
                .any(|(v, b)| { Vec3::from(v.position).distance(Vec3::from(b.position)) > 0.04 }));
        }
        p.actors[actor]
            .face_bone_keys
            .get_mut(&EyeYaw)
            .unwrap()
            .insert(2, 16.);
        assert!(p.save().is_err());
        p.actors[actor].face_bone_keys = [(EyePitch, BTreeMap::new())].into();
        assert!(p.save().is_err());
        Ok(())
    }

    #[test]
    fn unsupported_joint_or_expression_only_gaze_does_not_take_over_a_clip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("eyes.vrm");
        test_avatar(&path)?;
        let bytes = std::fs::read(&path)?;
        let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
        let mut json: Value = serde_json::from_slice(&glb.json)?;
        json["extensions"]["VRMC_vrm"]["lookAt"]["type"] = "expression".into();
        glb.json = serde_json::to_vec(&json)?.into();
        std::fs::write(&path, glb.to_vec()?)?;
        let mut p = Project::open(dir.path())?;
        let asset = p.import(&path)?;
        let actor = p.place(asset)?;
        let rig = p.assets[asset].mesh.rig.as_ref().unwrap();
        assert!(rig.face_bones.range(EyeYaw).is_none());
        assert!(rig.face_bones.range(EyePitch).is_none());
        assert!(rig.face_bones.range(JawOpen).is_some());
        p.actors[actor]
            .face_bone_keys
            .insert(EyeYaw, [(0, 0.)].into());
        assert!(p.save().is_err());
        Ok(())
    }

    #[test]
    #[ignore = "RE5_TEST_VRM: a real, weighted bone-gaze VRM"]
    fn imported_bone_gaze_moves_visible_vertices_without_a_jaw() -> Result<()> {
        let path = std::path::PathBuf::from(std::env::var("RE5_TEST_VRM")?);
        let mesh = crate::import::load(&path)?;
        let rig = mesh.rig.as_ref().unwrap();
        let neutral = rig.skin_sample(Sample::default()).unwrap();
        assert!(rig.face_bones.range(JawOpen).is_none());
        for axis in [EyeYaw, EyePitch] {
            let range = rig.face_bones.range(axis).unwrap();
            let mut sample = Sample::default();
            sample.face_angles[axis as usize] = *range.end();
            let vertices = rig.skin_sample(sample).unwrap();
            let offsets = vertices
                .iter()
                .zip(&neutral)
                .map(|(v, b)| Vec3::from(v.position).distance(Vec3::from(b.position)));
            let affected = offsets.clone().filter(|&x| x > 1e-5).count();
            let maximum = offsets.fold(0_f32, f32::max);
            eprintln!(
                "{axis:?}: range {range:?}, affected {affected} of {}, max offset {maximum}",
                vertices.len()
            );
            assert!(affected > 0 && affected < vertices.len() / 2);
            assert!(maximum > 1e-4);
        }
        Ok(())
    }
}
