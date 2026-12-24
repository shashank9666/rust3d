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
    heel_offset: Option<Vec3>,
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
    fn sole_points(&self, ankle: usize, toe: usize) -> impl Iterator<Item = Vec3> + '_ {
        self.spans.iter().flat_map(move |span| {
            let skin = &self.skins[span.skin];
            span.vertices.iter().enumerate().filter_map(move |(i, v)| {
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
                if weight <= 0.5 { return None; }
                let point = Vec3::from_array(self.source.get(span.first + i)?.position);
                point.is_finite().then_some(point)
            })
        })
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
            let toe_direction = (rest[toe].w_axis.truncate() - point).with_y(0.);
            let axis = toe_direction.try_normalize()?;
            let bottom = self.sole_points(ankle, toe).map(|p| p.y).fold(f32::INFINITY, f32::min);
            let clearance = point.y - bottom;
            if !(0.0..=0.4).contains(&clearance) { return None; }
            // Estimate the heel from the back of the weighted sole, not a guessed
            // bone length. Ignore shoe uppers and center the pivot across the foot.
            let band = (toe_direction.length() * 0.12).clamp(0.002, 0.03);
            let rear = self.sole_points(ankle, toe).filter(|p| p.y <= bottom + band)
                .map(|p| (p - point).dot(axis)).fold(f32::INFINITY, f32::min);
            let heel_offset = (rear <= -0.002).then(|| {
                neutral.conjugate() * (axis * rear - Vec3::Y * clearance)
            });
            Some(Sole {
                neutral,
                axis,
                yaw: Quat::from_rotation_y(axis.x.atan2(axis.z)),
                clearance,
                heel_offset,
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

        // Never move the pelvis from one guessed contact or change the basis
        // under an authored foot. A lifted swing foot is not a second support.
        if !allowed.into_iter().all(std::convert::identity) || self.landscape_pelvis_joint().is_none() {
            return;
        }
        let ([Some(left), Some(right)], [Some(left_chain), Some(right_chain)], Some(up)) =
            (sample.foot_targets, self.legs, inverse.transform_vector3(Vec3::Y).try_normalize())
        else { return; };
        let legs = [(left_chain, left), (right_chain, right)].map(|(chain, contact)| {
            let joints = chain.map(|node| global[node].w_axis.truncate());
            (joints, contact)
        });
        sample.landscape_pelvis_offset = -up * support_drop(up, legs);
    }

    fn landscape_pelvis_joint(&self) -> Option<usize> {
        let hips = *self.humanoid.get("hips")?;
        if self.local.get(hips)?.matrix.is_some() { return None; }
        for foot in Foot::ALL {
            let [upper, _, _] = self.legs[foot.slot()]?;
            let mut node = self.parents[upper];
            while node != Some(hips) {
                node = self.parents[node?];
            }
        }
        Some(hips)
    }

    pub(super) fn apply_landscape_pelvis_offset(&self, local: &mut [Pose], offset: Vec3) {
        let Some(hips) = self.landscape_pelvis_joint() else { return; };
        let offset = if let Some(parent) = self.parents[hips] {
            self.global_poses(local)[parent].inverse().transform_vector3(offset)
        } else {
            offset
        };
        if crate::pose_ik::valid_target(offset) { local[hips].location += offset; }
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

    pub(crate) fn supports_heel_strike(&self, foot: Foot) -> bool {
        self.grounded_soles[foot.slot()].is_some_and(|sole| sole.heel_offset.is_some())
    }

    pub(crate) fn heel_strike_plant(
        &self, foot: Foot, plant: FootKey, world: Mat4, degrees: f32, frames: u32,
    ) -> Option<FootKey> {
        let sole = self.grounded_soles[foot.slot()]?;
        let heel = sole.heel_offset?;
        let FootKey::Grounded { position, rotation, toe_local } = plant else { return None; };
        similarity_rotation(world)?;
        let scale = world.x_axis.truncate().length();
        let axis = sole.neutral.conjugate() * Vec3::Y.cross(sole.axis).normalize();
        let key = FootKey::HeelStrike {
            position, rotation, toe_local, pivot_offset: heel * scale, axis, degrees, frames,
        };
        key.valid().then_some(key)
    }

    pub(super) fn hold_toe(&self, foot: Foot, local: &mut [Pose], rotation: Quat, weight: f32) {
        if let Some(toe) = self.toe_joint(foot) {
            local[toe].rotation = local[toe].rotation.slerp(rotation, weight).normalize();
        }
    }
}

/// Find the smallest downward shift that brings both targets within the
/// legs' reachable spheres. Keep the knee off exact extension, and limit
/// the shift so the second leg stays outside its over-folding radius.
fn support_drop(up: Vec3, legs: [([Vec3; 3], FootContact); 2]) -> f32 {
    let mut requested = 0_f32;
    let mut maximum = 0.12_f32;
    let mut confidence = 1_f32;
    for ([hip, knee, ankle], contact) in legs {
        let upper = hip.distance(knee);
        let lower = knee.distance(ankle);
        let short = upper.min(lower);
        if !short.is_finite() || short < 1e-5 { return 0.; }

        let outer = upper + lower - short * 0.01;
        let inner = (upper - lower).abs() + short * 0.01;
        let delta = hip - contact.position;
        let height = delta.dot(up);
        let horizontal2 = (delta - up * height).length_squared();
        if height <= 0. || horizontal2 >= outer * outer { return 0.; }
        let outer_height = (outer * outer - horizontal2).sqrt();
        let inner_height = (inner * inner - horizontal2).max(0.).sqrt();
        requested = requested.max(height - outer_height);
        maximum = maximum.min((height - inner_height).max(0.)).min(short * 0.22);
        confidence = confidence.min(contact.weight);
    }
    requested.min(maximum) * confidence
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
    pub(crate) fn test_double_support_avatar(path: &std::path::Path) -> Result<()> {
        use serde_json::json;
        Self::test_groundable_avatar(path)?;
        let bytes = std::fs::read(path)?;
        let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
        let mut value: serde_json::Value = serde_json::from_slice(&glb.json)?;
        value["nodes"] = json!([
            {"name":"Mesh", "mesh":0, "skin":0},
            {"name":"Hips", "translation":[0.,1.52,0.], "children":[2,6]},
            {"name":"Left thigh", "translation":[-0.18,0.,0.], "children":[3]},
            {"name":"Left shin", "translation":[0.,-0.7,0.], "children":[4]},
            {"name":"Left foot", "translation":[0.,-0.7,0.], "children":[5]},
            {"name":"Left toes", "translation":[0.,-0.04,0.15]},
            {"name":"Right thigh", "translation":[0.18,0.,0.], "children":[7]},
            {"name":"Right shin", "translation":[0.,-0.7,0.], "children":[8]},
            {"name":"Right foot", "translation":[0.,-0.7,0.], "children":[9]},
            {"name":"Right toes", "translation":[0.,-0.04,0.15]}
        ]);
        value["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"] = json!({
            "hips":{"node":1},
            "leftUpperLeg":{"node":2}, "leftLowerLeg":{"node":3}, "leftFoot":{"node":4}, "leftToes":{"node":5},
            "rightUpperLeg":{"node":6}, "rightLowerLeg":{"node":7}, "rightFoot":{"node":8}, "rightToes":{"node":9}
        });
        value["skins"][0]["joints"] = json!([1,2,3,4,5,6,7,8,9]);
        let data = glb.bin.as_mut().unwrap().to_mut();
        let points = [
            [-0.23_f32, 0.04, 0.], [-0.13, 0.04, 0.1],
            [-0.16, 1.52, 0.], [0.16, 1.52, 0.],
            [0.13, 0.04, 0.1], [0.23, 0.04, 0.],
        ];
        for (vertex, point) in points.into_iter().enumerate() {
            for (component, coordinate) in point.into_iter().enumerate() {
                let at = vertex * 12 + 4 * component;
                data[at..at+4].copy_from_slice(&coordinate.to_le_bytes());
            }
            let j = 144 + vertex * 8;
            let joint = [3,3,0,0,7,7][vertex];
            data[j..j+8].copy_from_slice(&[joint,0,0,0,0,0,0,0]);
            let w = 192 + vertex * 16;
            data[w..w+16].fill(0);
            data[w..w+4].copy_from_slice(&1_f32.to_le_bytes());
        }
        value["accessors"][0]["min"] = json!([-0.23, 0.04, 0.]);
        value["accessors"][0]["max"] = json!([0.23, 1.52, 0.1]);
        let offset = data.len();
        for p in [
            [0.,1.52,0.],
            [-0.18,1.52,0.], [-0.18,0.82,0.], [-0.18,0.12,0.], [-0.18,0.08,0.15],
            [0.18,1.52,0.], [0.18,0.82,0.], [0.18,0.12,0.], [0.18,0.08,0.15],
        ] {
            for value in Mat4::from_translation(-Vec3::from_array(p)).to_cols_array() {
                data.extend(value.to_le_bytes());
            }
        }
        value["buffers"][0]["byteLength"] = json!(data.len());
        value["bufferViews"][5]["byteOffset"] = json!(offset);
        value["bufferViews"][5]["byteLength"] = json!(576);
        value["accessors"][5]["count"] = json!(9);
        glb.json = serde_json::to_vec(&value)?.into();
        std::fs::write(path, glb.to_vec()?)?;
        Ok(())
    }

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
            data[y + 4..y + 8].copy_from_slice(&(-0.07_f32).to_le_bytes());
            let joints = 144 + vertex * 8;
            data[joints..joints + 8].copy_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0]);
            let weights = 192 + vertex * 16;
            data[weights..weights + 16].fill(0);
            data[weights..weights + 4].copy_from_slice(&1_f32.to_le_bytes());
        }
        value["accessors"][0]["max"] = json!([0.3, 1.4, 0.]);
        value["accessors"][0]["min"][2] = json!(-0.07);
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
fn heel_strike_holds_calibrated_world_pivot_then_settles_and_reopens() -> Result<()> {
    use crate::{pose_ik::foot_contact, project::Project};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("heel.vrm");
    Rig::test_groundable_avatar(&path)?;
    let mut scene = Project::create(dir.path(), "Heel strike")?;
    let asset = scene.import(&path)?;
    let id = scene.place(asset)?;
    let rig = scene.assets[asset].mesh.rig.clone().unwrap();
    let foot = Foot::Left;
    let toe = rig.toe_joint(foot).unwrap();
    let [_, _, ankle] = rig.legs[foot.slot()].unwrap();
    let normal = Vec3::new(0.1, 1., -0.2).normalize();
    let surface = Vec3::new(0.24, 1.08, 0.15);
    let plant = rig.surface_foot_plant(foot, Mat4::IDENTITY, 1., surface, normal).unwrap();
    let strike = rig.heel_strike_plant(foot, plant, Mat4::IDENTITY, 22., 6).unwrap();
    let FootKey::HeelStrike { position, rotation, pivot_offset, .. } = strike else { unreachable!() };
    assert!(rig.heel_strike_plant(foot, plant, Mat4::from_scale(Vec3::new(2., 1., 1.)), 22., 6).is_none());
    assert!(rig.heel_strike_plant(foot, plant, Mat4::IDENTITY, 0., 6).is_none());
    assert!(rig.heel_strike_plant(foot, plant, Mat4::IDENTITY, 22., 0).is_none());
    assert_eq!(strike.settled_ground(5), None);
    assert_eq!(strike.settled_ground(6), Some(plant));
    let toe_roll = rig.toe_roll_plant(foot, strike.settled_ground(6).unwrap(), Mat4::IDENTITY, 30., 4).unwrap();
    scene.actors[id].foot_keys.insert(foot, [(2, strike), (11, toe_roll), (16, FootKey::BlendOut)].into());
    scene.save()?;
    let scene = Project::open_existing(&scene.root)?;
    let actor = &scene.actors[id];
    assert_eq!(actor.foot_keys[&foot][&2], strike);
    let expected_pivot = position + rotation * pivot_offset;
    assert!((expected_pivot - surface).dot(normal).abs() < 1e-5);
    let expected_toe = position + rotation * rig.local[toe].location;
    let sample = |frame| foot_contact(&actor.foot_keys, foot, frame);
    assert!(sample(1.99).is_none());
    for frame in [7.75, 2., 8., 4.5, 5., 10.99, 11.] {
        let world = Mat4::from_rotation_translation(Quat::from_rotation_y(frame * 0.009), Vec3::X * frame * 0.001);
        let pose = scene.character_pose_sample(id, actor, &rig, frame, 24, world, None);
        let (_, solved) = rig.solved_pose(pose);
        let ankle_pose = world * solved[ankle];
        assert!(ankle_pose.transform_point3(pivot_offset).distance(expected_pivot) < 1e-4, "heel drifts at {frame}");
        let toe_height = ((world * solved[toe]).w_axis.truncate() - expected_toe).dot(normal);
        if frame == 2. { assert!(toe_height > 0.06, "forefoot should be raised: {toe_height}"); }
        if frame >= 8. { assert!(toe_height.abs() < 1e-4, "forefoot should settle: {toe_height}"); }
    }
    assert_eq!(sample(8.), sample(10.99));
    let mut early = actor.foot_keys.clone();
    early.get_mut(&foot).unwrap().insert(4, FootKey::BlendOut);
    let faded = foot_contact(&early, foot, 5.).unwrap();
    assert_eq!(Some(faded.position), sample(4.).map(|c| c.position));
    assert_eq!(Some(faded.rotation), sample(4.).map(|c| c.rotation));
    assert!(faded.weight < 1.);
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

#[test]
fn terrain_pelvis_reduces_ankle_error_and_leaves_swing_and_manual_feet() -> Result<()> {
    use crate::{landscape::{GridSpec, TerrainRecord}, project::Project};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("double-support.vrm");
    Rig::test_double_support_avatar(&path)?;
    let mut project = Project::create(dir.path(), "Pelvis compensation")?;
    let asset = project.import(&path)?;
    let id = project.place(asset)?;
    let rig = project.assets[asset].mesh.rig.clone().context("missing rig")?;
    let hips = rig.landscape_pelvis_joint().context("missing common hips")?;
    let both = rig.legs.map(|chain| chain.unwrap()[2]);
    let terrain = project.create_terrain_with_record(Some(TerrainRecord::flat().with_native_heightmap(
        GridSpec::new(2, 2, [4.,4.])?,
        vec![32768 - 20, 32768 + 20, 32768 - 20, 32768 + 20],
        100.,
    )?))?;
    project.actors[id].landscape_foot_ik = true;
    project.actors[id].playback = Some(Playback::new(0));
    let sample = |project: &Project, frame, world| {
        project.character_pose_sample(id, &project.actors[id], &rig, frame, 24, world, None)
    };
    let world = Mat4::from_translation(Vec3::Y * -0.015);
    let supported = sample(&project, 0., world);
    assert!(supported.landscape_pelvis_offset.y < -0.01);
    assert!(supported.landscape_pelvis_offset.y >= -0.12);
    assert_eq!(supported.landscape_pelvis_offset.with_y(0.), Vec3::ZERO);
    let (_, lowered) = rig.solved_pose(supported);
    let (_, original) = rig.solved_pose(Sample { landscape_pelvis_offset: Vec3::ZERO, ..supported });
    assert!((lowered[hips].w_axis.truncate() - original[hips].w_axis.truncate())
        .abs_diff_eq(supported.landscape_pelvis_offset, 1e-5));
    for (slot, ankle) in both.into_iter().enumerate() {
        let target = supported.foot_targets[slot].context("missing support")?.position;
        let error = |joints: &[Mat4]| target.distance(joints[ankle].w_axis.truncate());
        assert!(error(&lowered) + 0.003 < error(&original),
            "ankle {slot} did not approach its target: {} -> {}", error(&original), error(&lowered));
    }

    let swing = sample(&project, 24., world);
    assert!(swing.foot_targets[0].is_none() && swing.foot_targets[1].is_some());
    assert_eq!(swing.landscape_pelvis_offset, Vec3::ZERO);
    assert_eq!(sample(&project, 0., world), supported, "jumping over a swing must not change a prior pose");
    let subframe = sample(&project, 0.25, world);
    assert!(subframe.landscape_pelvis_offset.distance(supported.landscape_pelvis_offset) < 0.001);
    project.actors[terrain].visible = false;
    assert_eq!(sample(&project, 0., world).landscape_pelvis_offset, Vec3::ZERO);
    project.actors[terrain].visible = true;

    let manual = Vec3::new(-0.18, 0.10, 0.);
    project.actors[id].foot_keys.entry(Foot::Left).or_default().insert(0, FootKey::Plant(manual));
    let authored = sample(&project, 0., world);
    assert_eq!(authored.landscape_pelvis_offset, Vec3::ZERO);
    assert_eq!(authored.foot_targets[1], supported.foot_targets[1]);
    assert!(world.transform_point3(authored.foot_targets[0].unwrap().position)
        .abs_diff_eq(manual, 1e-5));
    project.save()?;
    let reopened = Project::open_existing(&project.root)?;
    assert_eq!(sample(&reopened, 0., world), authored);
    Ok(())
}
