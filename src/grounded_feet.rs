//! Create an editable plant from a local patch of the Landscape, not from
//! history-dependent collision queries during pose evaluation.
use super::*;
use crate::pose_ik::{Foot, FootKey};

impl Rig {
    fn toe_joint(&self, foot: Foot) -> Option<usize> {
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let toe = *self.humanoid.get(match foot {
            Foot::Left => "leftToes",
            Foot::Right => "rightToes",
        })?;
        (self.parents[toe] == Some(ankle) && self.local[toe].matrix.is_none()).then_some(toe)
    }

    /// A neutral sole offset from the loaded skin, in mesh units. Read once
    /// when authoring the key. A dominant foot/toe weight excludes skirt/leg mesh.
    fn sole_clearance(&self, ankle: usize, toe: usize, ankle_height: f32) -> Option<f32> {
        let mut bottom = f32::INFINITY;
        for span in &self.spans {
            let skin = &self.skins[span.skin];
            for (i, v) in span.vertices.iter().enumerate() {
                let weight: f32 = v
                    .joints
                    .iter()
                    .zip(v.weights)
                    .filter_map(|(&j, w)| {
                        skin.joints
                            .get(j as usize)
                            .filter(|&&n| n == ankle || n == toe)
                            .map(|_| w)
                    })
                    .sum();
                if weight > 0.5 {
                    bottom = bottom.min(self.source[span.first + i].position[1]);
                }
            }
        }
        let gap = ankle_height - bottom;
        (gap.is_finite() && (0.0..=0.4).contains(&gap)).then_some(gap)
    }

    pub(crate) fn surface_foot_plant(
        &self,
        foot: Foot,
        pose: Mat4,
        scale: f32,
        point: Vec3,
        normal: Vec3,
    ) -> Option<FootKey> {
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let toe = self.toe_joint(foot)?;
        let rest = self.global_poses(&self.local);
        let ankle_point = rest[ankle].w_axis.truncate();
        let neutral = similarity_rotation(rest[ankle])?;
        let axis = (rest[toe].w_axis.truncate() - ankle_point)
            .with_y(0.)
            .try_normalize()?;
        let neutral_yaw = Quat::from_rotation_y(axis.x.atan2(axis.z));
        let oriented = similarity_rotation(pose)? * neutral.conjugate();
        let n = normal.try_normalize()?;
        // The same heading, on the measured supporting plane.
        let heading = (oriented * axis)
            .reject_from_normalized(n)
            .try_normalize()?;
        let tilt = Quat::from_mat3(&glam::Mat3::from_cols(n.cross(heading), n, heading));
        let clearance = self.sole_clearance(ankle, toe, ankle_point.y)? * scale;
        let key = FootKey::Grounded {
            position: point + n * clearance,
            rotation: (tilt * neutral_yaw.conjugate() * neutral).normalize(),
            toe_local: self.local[toe].rotation.normalize(),
        };
        key.valid().then_some(key)
    }

    pub(crate) fn toe_roll_plant(
        &self, foot: Foot, plant: FootKey, ankle_pose: Mat4, degrees: f32, frames: u32,
    ) -> Option<FootKey> {
        let FootKey::Grounded { position, rotation, toe_local } = plant else { return None; };
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let toe = self.toe_joint(foot)?;
        // The ankle's current scale must be a positive uniform similarity.
        similarity_rotation(ankle_pose)?;
        let scale = ankle_pose.x_axis.truncate().length();
        let rest = self.global_poses(&self.local);
        let neutral_up = similarity_rotation(rest[ankle])?.conjugate() * Vec3::Y;
        let toe_offset = self.local[toe].location;
        let axis = neutral_up.cross(toe_offset).try_normalize()?;
        let key = FootKey::ToeRoll {
            position, rotation, toe_local, pivot_offset: toe_offset * scale, axis, degrees, frames,
        };
        key.valid().then_some(key)
    }

    pub(super) fn hold_toe(&self, foot: Foot, local: &mut [Pose], rotation: Quat, weight: f32) {
        if let Some(toe) = self.toe_joint(foot) {
            local[toe].rotation = local[toe].rotation.slerp(rotation, weight).normalize();
        }
    }
}

#[cfg(test)]
impl Rig {
    pub(crate) fn test_toed_avatar(path: &std::path::Path) -> Result<()> {
        use serde_json::json;
        test_foot_avatar(path)?;
        let bytes = std::fs::read(path)?;
        let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
        let mut value: serde_json::Value = serde_json::from_slice(&glb.json)?;
        value["nodes"][3]["children"] = json!([4]);
        value["nodes"].as_array_mut().unwrap().push(json!({
            "name": "Toe", "translation": [0., -0.05, 0.15]
        }));
        value["skins"][0]["joints"] = json!([1, 2, 3, 4]);
        let inverse_offset = value["bufferViews"][5]["byteOffset"].as_u64().unwrap() as usize;
        let data = glb.bin.as_mut().unwrap().to_mut();
        let offset = data.len();
        data.extend_from_within(inverse_offset..inverse_offset + 192);
        for value in Mat4::from_translation(Vec3::new(0., -1.45, -0.15)).to_cols_array() {
            data.extend(value.to_le_bytes());
        }
        value["buffers"][0]["byteLength"] = json!(data.len());
        value["bufferViews"][5]["byteOffset"] = json!(offset);
        value["bufferViews"][5]["byteLength"] = json!(256);
        value["accessors"][5]["count"] = json!(4);
        value["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["leftToes"] = json!({"node":4});
        glb.json = serde_json::to_vec(&value)?.into();
        std::fs::write(path, glb.to_vec()?)?;
        Ok(())
    }
}

#[test]
fn toe_off_holds_world_pivot_on_a_slope_and_reopens() -> Result<()> {
    use crate::{pose_ik::foot_contact, project::Project};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("toe.vrm");
    Rig::test_toed_avatar(&path)?;
    let mut scene = Project::create(dir.path(), "Toe-off")?;
    let asset = scene.import(&path)?;
    let id = scene.place(asset)?;
    let rig = scene.assets[asset].mesh.rig.clone().unwrap();
    let foot = Foot::Left;
    let toe = rig.toe_joint(foot).unwrap();
    let ankle = rig.legs[foot.slot()].unwrap()[2];
    let normal_pose = Quat::from_rotation_x(0.12);
    let plant = FootKey::Grounded {
        position: Vec3::new(0.24, 1.18, 0.15),
        rotation: normal_pose,
        toe_local: Quat::IDENTITY,
    };
    let roll = rig.toe_roll_plant(foot, plant, Mat4::IDENTITY, 40., 6).unwrap();
    assert!(rig.toe_roll_plant(foot, plant, Mat4::from_scale(Vec3::new(2., 1., 1.)), 40., 6).is_none());
    assert!(rig.toe_roll_plant(foot, plant, Mat4::IDENTITY, 200., 6).is_none());
    scene.actors[id].foot_keys.insert(foot, [(0, plant), (6, roll), (12, FootKey::BlendOut)].into());
    scene.save()?;
    let scene = Project::open_existing(&scene.root)?;
    let actor = &scene.actors[id];
    assert_eq!(actor.foot_keys[&foot][&6], roll);
    let expected_toe = Vec3::new(0.24, 1.18, 0.15) + normal_pose * rig.local[toe].location;
    let sample = |frame| foot_contact(&actor.foot_keys, foot, frame).unwrap();
    assert_eq!(sample(5.999), sample(6.));
    for frame in [6., 6.25, 8.5, 11.999, 12.] {
        let world = Mat4::from_rotation_translation(Quat::from_rotation_y(0.01 * frame),
            Vec3::new(frame * 0.001, 0., 0.));
        let sample = actor.evaluated_rig_sample(&rig, frame, 24, || world);
        let (_, joints) = rig.solved_pose(sample);
        let actual = world * joints[toe];
        assert!(actual.w_axis.truncate().distance(expected_toe) < 1e-4, "toe drift at {frame}: {:?}", actual.w_axis);
        assert!(similarity_rotation(actual).unwrap().dot(normal_pose).abs() > 0.99999);
        if frame == 12. {
            let moved_heel = (world * joints[ankle]).w_axis.truncate();
            assert!(moved_heel.y > 1.22, "ankle should rise: {moved_heel:?}");
        }
    }
    assert_eq!(sample(13.).position, sample(12.).position);
    assert_eq!(sample(14.).weight, 0.5);
    assert!(foot_contact(&actor.foot_keys, foot, 16.).is_none());
    // Early release freezes the ramp at the release frame, not at its eventual end.
    let mut shortened = actor.foot_keys.clone();
    shortened.get_mut(&foot).unwrap().insert(9, FootKey::BlendOut);
    let faded = foot_contact(&shortened, foot, 10.).unwrap();
    assert_eq!(faded.position, sample(9.).position);
    assert_eq!(faded.rotation, sample(9.).rotation);
    Ok(())
}
