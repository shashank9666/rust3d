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

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct EyeMotion {
    pub blink: bool,
    pub interval: f32,
    pub close: f32,
    pub hold: f32,
    pub open: f32,
    pub camera: bool,
    pub strength: f32,
}

impl Default for EyeMotion {
    fn default() -> Self {
        Self { blink: false, interval: 2., close: 0.08, hold: 0.04, open: 0.14,
            camera: false, strength: 1. }
    }
}

impl EyeMotion {
    pub(crate) fn valid(self) -> bool {
        (0.2..=30.).contains(&self.interval) && (0.01..=0.8).contains(&self.close)
            && (0. ..=0.8).contains(&self.hold) && (0.01..=0.8).contains(&self.open)
            && self.close + self.hold + self.open <= self.interval + 1e-6
            && (0. ..=1.).contains(&self.strength)
    }

    pub(crate) fn blink_weight(self, frame: f32, fps: u32) -> f32 {
        if !self.blink || !self.valid() || !frame.is_finite() || frame < 0. { return 0.; }
        let seconds = f64::from(frame) / f64::from(fps.max(1));
        if seconds < f64::from(self.interval) { return 0.; }
        let t = seconds.rem_euclid(f64::from(self.interval)) as f32;
        let ease = |x: f32| { let x = x.clamp(0., 1.); x * x * (3. - 2. * x) };
        if t < self.close {
            ease(t / self.close)
        } else if t < self.close + self.hold {
            1.
        } else {
            ease(1. - (t - self.close - self.hold) / self.open)
        }
    }

    pub(crate) fn supports_blink(rig: &Rig) -> bool {
        use crate::mouth::Face::*;
        rig.supports_face(Blink) || (rig.supports_face(BlinkLeft) && rig.supports_face(BlinkRight))
    }
}

#[derive(Clone, Copy, Debug)]
struct Joint {
    node: usize,
    right: Vec3,
    up: Vec3,
}

#[derive(Clone, Debug)]
struct Eyes {
    pair: [Joint; 2],
    head: usize,
    head_right: Vec3,
    head_up: Vec3,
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
            joint("leftEye").zip(joint("rightEye")).and_then(|(l, r)| {
                let head_inverse = similarity_rotation(global[head])?.conjugate();
                Some(Eyes {
                    pair: [l, r],
                    head,
                    head_right: head_inverse * right,
                    head_up: head_inverse * Vec3::Y,
                    yaw: limit("rangeMapHorizontalInner", 30.)
                        .min(limit("rangeMapHorizontalOuter", 30.)),
                    up: limit("rangeMapVerticalUp", 20.),
                    down: limit("rangeMapVerticalDown", 25.),
                })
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

    pub(crate) fn supports_camera_gaze(&self) -> bool {
        self.range(Channel::EyeYaw).is_some() || self.range(Channel::EyePitch).is_some()
    }

    pub(super) fn with_camera_gaze(
        &self, mut degrees: [f32; 3], global: &[Mat4], target: Vec3, strength: f32,
    ) -> [f32; 3] {
        let Some(eyes) = &self.eyes else { return degrees; };
        let points = eyes.pair.map(|eye| global[eye.node].w_axis.truncate());
        let origin = (points[0] + points[1]) * 0.5;
        let (Some(direction), Some(head)) = (
            (target - origin).try_normalize(),
            similarity_rotation(global[eyes.head]),
        ) else { return degrees; };
        let right = head * eyes.head_right;
        let up = head * eyes.head_up;
        let forward = up.cross(right);
        let x = direction.dot(right);
        let y = direction.dot(up);
        let z = direction.dot(forward);
        // Do not turn the pupils backwards or snap when a camera crosses
        // behind the head; fade authority smoothly near the side of the face.
        let side = (z / 0.2).clamp(0., 1.);
        let blend = strength.clamp(0., 1.) * side * side * (3. - 2. * side);
        let yaw = x.atan2(z).to_degrees().clamp(-eyes.yaw, eyes.yaw);
        let pitch = y.atan2(x.hypot(z)).to_degrees().clamp(-eyes.down, eyes.up);
        degrees[Channel::EyeYaw as usize] += blend * (yaw - degrees[Channel::EyeYaw as usize]);
        degrees[Channel::EyePitch as usize] += blend * (pitch - degrees[Channel::EyePitch as usize]);
        degrees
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
    fn auto_eye_settings_roundtrip_and_procedural_pose_is_deterministic() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("procedural-eyes.vrm");
        test_avatar(&path)?;
        let mut project = Project::open(dir.path())?;
        let asset = project.import(&path)?;
        let actor = project.place(asset)?;
        project.save()?;
        assert!(Project::open_existing(dir.path())?.actors[actor].eye_motion.is_none());
        let motion = EyeMotion { blink: true, interval: 1., close: 0.125, hold: 0.125,
            open: 0.25, camera: true, strength: 0.5 };
        project.actors[actor].eye_motion = Some(motion);
        project.save()?;
        let reopened = Project::open_existing(dir.path())?;
        let item = &reopened.actors[actor];
        let rig = reopened.assets[asset].mesh.rig.as_ref().unwrap();
        assert_eq!(item.eye_motion, Some(motion));
        assert!(item.has_skeletal_animation());
        let blink_at = |f| item.rig_sample(rig, f, 24).face[Face::Blink.slot()];
        for (frame, weight) in [(27., 1.), (0., 0.), (25.5, 0.5), (33., 0.5), (36., 0.), (51., 1.)] {
            assert!((blink_at(frame) - weight).abs() < 1e-6, "frame {frame}");
        }
        let neutral = item.rig_sample(rig, 0., 24);
        let (_, poses) = rig.solved_pose(neutral);
        let eyes = rig.face_bones.eyes.as_ref().unwrap();
        let head = similarity_rotation(poses[eyes.head]).unwrap();
        let right = head * eyes.head_right;
        let up = head * eyes.head_up;
        let origin = eyes.pair.into_iter().map(|j| poses[j.node].w_axis.truncate()).sum::<Vec3>() * 0.5;
        let eye = origin + 2. * up.cross(right) + right;
        let world = Mat4::from_translation(Vec3::new(3., 2., -4.));
        let sample = item.evaluated_rig_sample_for_eye(rig, 0., 24, || world, world.transform_point3(eye));
        assert!((sample.eye_target.unwrap().0 - eye).length() < 1e-5);
        let angles = rig.face_bones.with_camera_gaze(neutral.face_angles, &poses, eye, 0.5);
        assert!((angles[EyeYaw as usize] - 7.5).abs() < 1e-5);
        let changed = rig.solved_pose(sample).1;
        assert_eq!(changed[eyes.head], poses[eyes.head]);
        assert!(!changed[eyes.pair[0].node].abs_diff_eq(poses[eyes.pair[0].node], 1e-4));
        assert_eq!(
            rig.face_bones.with_camera_gaze(neutral.face_angles, &poses, origin - up.cross(right), 1.),
            neutral.face_angles,
        );
        project.actors[actor].eye_motion = Some(EyeMotion { interval: 0.2, ..motion });
        assert!(project.save().is_err());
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
