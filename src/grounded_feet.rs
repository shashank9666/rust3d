//! Terrain contact authoring and stateless, optional runtime foot placement.
//! Runtime sampling depends only on the pose and Landscape, not playback history.
use super::*;
use crate::pose_ik::{Foot, FootContact, FootKey};
use crate::{landscape::Terrain, physics::GroundTransform, project::Actor};

#[derive(Clone, Copy, Debug)]
pub(super) struct Sole {
    neutral: Quat,
    axis: Vec3,
    yaw: Quat,
    clearance: f32,
    toe_local: Quat,
}

type Ground<'a> = (GroundTransform, &'a Terrain);

impl Rig {
    fn toe_joint(&self, foot: Foot) -> Option<usize> {
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let toe = *self.humanoid.get(match foot {
            Foot::Left => "leftToes",
            Foot::Right => "rightToes",
        })?;
        (self.parents[toe] == Some(ankle) && self.local[toe].matrix.is_none()).then_some(toe)
    }

    /// A neutral sole offset from the loaded skin, in mesh units. A dominant
    /// foot/toe weight excludes skirt/leg mesh. Computed once when importing.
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
                    bottom = bottom.min(self.source.get(span.first + i)?.position[1]);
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
        let sole = self.grounded_soles[foot.slot()]?;
        let oriented = similarity_rotation(pose)? * sole.neutral.conjugate();
        let n = normal.try_normalize()?;
        // The same heading, on the measured supporting plane.
        let heading = (oriented * sole.axis)
            .reject_from_normalized(n)
            .try_normalize()?;
        let tilt = Quat::from_mat3(&glam::Mat3::from_cols(n.cross(heading), n, heading));
        let key = FootKey::Grounded {
            position: point + n * (sole.clearance * scale),
            rotation: (tilt * sole.yaw.conjugate() * sole.neutral).normalize(),
            toe_local: sole.toe_local,
        };
        key.valid().then_some(key)
    }

    pub(crate) fn calibrate_grounded_soles(&mut self) {
        let rest = self.global_poses(&self.local);
        self.grounded_soles = Foot::ALL.map(|foot| {
            let [_, _, ankle] = self.legs[foot.slot()]?;
            let toe = self.toe_joint(foot)?;
            let point = rest[ankle].w_axis.truncate();
            let neutral = similarity_rotation(rest[ankle])?;
            let axis = (rest[toe].w_axis.truncate() - point).with_y(0.).try_normalize()?;
            Some(Sole {
                neutral,
                axis,
                yaw: Quat::from_rotation_y(axis.x.atan2(axis.z)),
                clearance: self.sole_clearance(ankle, toe, point.y)?,
                toe_local: self.local[toe].rotation.normalize(),
            })
        });
    }

    pub(crate) fn supports_landscape_foot_ik(&self) -> bool {
        self.grounded_soles.iter().any(Option::is_some)
    }

    pub(crate) fn apply_landscape_foot_ik(
        &self, actor: &Actor, world: Mat4, ground: Option<Ground<'_>>, sample: &mut Sample,
    ) {
        if !actor.landscape_foot_ik || actor.physics.is_some_and(|p| p.enabled) {
            return;
        }
        let Some((map, terrain)) = ground else { return; };
        let allowed = Foot::ALL.map(|foot| {
            self.grounded_soles[foot.slot()].is_some()
                && sample.foot_targets[foot.slot()].is_none()
                && actor.foot_keys.get(&foot).is_none_or(|k| k.is_empty())
                && actor.foot_target_keys.get(&foot).is_none_or(|k| k.is_empty())
                && actor.foot_pole_keys.get(&foot).is_none_or(|k| k.is_empty())
                && actor.foot_ik_blend.get(&foot).is_none_or(|k| k.is_empty())
        });
        if !allowed.into_iter().any(std::convert::identity) { return; }
        let Some(actor_rotation) = similarity_rotation(world) else { return; };
        let scale = world.x_axis.truncate().length();
        let inverse = world.inverse();
        if !inverse.is_finite() { return; }
        let (_, global) = self.solved_pose(*sample);
        for foot in Foot::ALL.into_iter().filter(|f| allowed[f.slot()]) {
            let Some([_, _, ankle]) = self.legs[foot.slot()] else { continue; };
            let pose = world * global[ankle];
            let p = pose.w_axis.truncate();
            let Some((point, normal)) = sample_support_patch(p, scale, map, terrain) else { continue; };
            let Some(FootKey::Grounded { position, rotation, toe_local }) =
                self.surface_foot_plant(foot, pose, scale, point, normal)
            else { continue; };
            // Weight only near ground; keep the animated swing clear. Recover
            // modest penetration without catching a foot on an overhead ledge.
            let gap = (p - position).dot(normal);
            let fade = if gap > 0. {
                gap / (0.075 * scale).clamp(0.02, 0.2)
            } else {
                (-gap - 0.10 * scale).max(0.) / (0.12 * scale).clamp(0.03, 0.26)
            };
            let weight = crate::pose_ik::smooth_fade(fade);
            let position = inverse.transform_point3(position);
            if weight > 0. && crate::pose_ik::valid_target(position) {
                sample.foot_targets[foot.slot()] = Some(FootContact {
                    position,
                    rotation: Some((actor_rotation.conjugate() * rotation).normalize()),
                    toe_local: Some(toe_local),
                    weight,
                });
            }
        }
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

fn sample_support_patch(ankle: Vec3, scale: f32, map: GroundTransform, terrain: &Terrain)
    -> Option<(Vec3, Vec3)>
{
    let radius = (0.045 * scale).clamp(0.015, 0.12);
    let above = (0.25 * scale).clamp(0.07, 0.55);
    let below = (0.45 * scale).clamp(0.12, 0.8);
    let probe = |offset: Vec3| {
        let p = ankle + offset;
        let y = map.height(terrain, p.x, p.z)?;
        (y >= ankle.y - below && y <= ankle.y + above).then_some(p.with_y(y))
    };
    let center = probe(Vec3::ZERO)?;
    let [x0, x1, z0, z1] = [-Vec3::X, Vec3::X, -Vec3::Z, Vec3::Z].map(|dir| probe(dir * radius));
    let [x0, x1, z0, z1] = [x0?, x1?, z0?, z1?];
    let up = (z1 - z0).cross(x1 - x0).try_normalize()?;
    let planar = [x0, x1, z0, z1].iter().all(|p| (*p - center).dot(up).abs() < radius * 0.45);
    (planar && up.y > 0.5).then_some((center, up))
}

#[cfg(test)]
impl Rig {
    pub(crate) fn test_groundable_avatar(path: &std::path::Path) -> Result<()> {
        use serde_json::json;
        Self::test_toed_avatar(path)?;
        let bytes = std::fs::read(path)?;
        let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
        let mut value: serde_json::Value = serde_json::from_slice(&glb.json)?;
        let data = glb.bin.as_mut().unwrap().to_mut();
        for vertex in 4..6 {
            // The two face corners represent the synthetic shoe sole, weighted
            // rigidly to the ankle at rest mesh height 1.50 m.
            let y = vertex * 12 + 4;
            data[y..y + 4].copy_from_slice(&1.40_f32.to_le_bytes());
            let joints = 144 + vertex * 8;
            data[joints..joints + 8].copy_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0]);
            let weights = 192 + vertex * 16;
            data[weights..weights + 16].fill(0);
            data[weights..weights + 4].copy_from_slice(&1_f32.to_le_bytes());
        }
        value["accessors"][0]["max"] = json!([0.3, 1.4, 0.]);
        glb.json = serde_json::to_vec(&value)?.into();
        std::fs::write(path, glb.to_vec()?)?;
        Ok(())
    }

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

#[test]
fn runtime_grounding_keeps_swing_and_authored_contacts_independent() -> Result<()> {
    use crate::{landscape::{GridSpec, TerrainRecord}, project::Project};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sole.vrm");
    Rig::test_groundable_avatar(&path)?;
    let mut scene = Project::create(dir.path(), "Foot placement")?;
    let asset = scene.import(&path)?;
    let id = scene.place(asset)?;
    let ground = scene.create_terrain_with_record(Some(TerrainRecord::flat().with_native_heightmap(
        GridSpec::new(2, 2, [4., 4.])?, vec![32768 - 50, 32768 - 50, 32768 + 50, 32768 + 50], 100.,
    )?))?;
    let rig = scene.assets[asset].mesh.rig.clone().unwrap();
    assert!(rig.supports_landscape_foot_ik());
    let ankle = rig.legs[Foot::Left.slot()].unwrap()[2];
    let pose = |scene: &Project, world: Mat4, frame: f32| {
        scene.character_pose_sample(id, &scene.actors[id], &rig, frame, 24, world, None)
    };
    let near = Mat4::from_translation(Vec3::new(0., -1.365, 0.));
    assert!(pose(&scene, near, 0.).foot_targets[0].is_none());
    scene.actors[id].landscape_foot_ik = true;
    let sample = pose(&scene, near, 0.);
    let contact = sample.foot_targets[0].context("stance foot was not grounded")?;
    assert!((0.4..1.).contains(&contact.weight));
    let up = contact.rotation.unwrap() * Vec3::Y;
    assert!(up.y > 0.95 && up.z.abs() > 0.1, "toe sole normal {up:?}");
    let (_, solved) = rig.solved_pose(sample);
    assert!(near.transform_point3(solved[ankle].w_axis.truncate()).y < 0.13);
    let high = Mat4::from_translation(Vec3::new(0., -1., 0.));
    assert!(pose(&scene, high, 1.).foot_targets[0].is_none(), "do not catch swing feet");
    assert_eq!(pose(&scene, near, 0.), sample, "sampling later frames must not change stance");
    let exterior = Mat4::from_translation(Vec3::new(4., -1.365, 0.));
    assert!(pose(&scene, exterior, 0.).foot_targets[0].is_none());
    scene.actors[ground].visible = false;
    assert!(pose(&scene, near, 0.).foot_targets[0].is_none());
    scene.actors[ground].visible = true;
    scene.actors[id].foot_keys.entry(Foot::Left).or_default().insert(10, FootKey::Plant(Vec3::new(0.1, 0.12, -0.02)));
    assert!(pose(&scene, near, 0.).foot_targets[0].is_none(), "authored foot track owns its timing");
    let key = pose(&scene, near, 10.).foot_targets[0].context("authored plant missing")?;
    assert!(near.transform_point3(key.position).abs_diff_eq(Vec3::new(0.1, 0.12, -0.02), 1e-5));
    scene.save()?;
    let reopened = Project::open_existing(&scene.root)?;
    assert!(reopened.actors[id].landscape_foot_ik);
    assert_eq!(pose(&reopened, near, 10.).foot_targets[0], Some(key));
    Ok(())
}
