//! VRM 1.0 spring-bone posing. Bounded replay makes any timeline sample independent of seek order.
//! First pass: model/center-space spring chains, without collider volumes.
use super::{body_pose, similarity_rotation, Moment, Playback, Pose, Rig, Sample, Section};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;

const STEPS: usize = 9;
const STEP: f32 = 1. / 30.;
const MAX_LINKS: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Driver {
    primary: Option<Moment>,
    blend: Option<(Moment, f32)>,
    body: [Vec3; 2],
    time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct History {
    past: [Driver; STEPS],
    now: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Plan {
    links: Vec<Link>,
}

#[derive(Clone, Debug)]
struct Link {
    joint: usize,
    tail: usize,
    center: Option<usize>,
    axis: Vec3,
    stiffness: f32,
    drag: f32,
    gravity: Vec3,
    // Topological order over the affected subtree only.
    update: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chain {
    center: Option<usize>,
    joints: Vec<Joint>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Joint {
    node: usize,
    stiffness: f32,
    drag_force: f32,
    gravity_power: f32,
    gravity_dir: [f32; 3],
}

impl Default for Joint {
    fn default() -> Self {
        Self { node: usize::MAX, stiffness: 1., drag_force: 0.5, gravity_power: 0., gravity_dir: [0., -1., 0.] }
    }
}

#[derive(Clone, Copy)]
struct Tail {
    prev: Vec3,
    current: Vec3,
}

impl Plan {
    pub(super) fn read(rig: &Rig, json: &serde_json::Value, rest: &[Mat4]) -> Self {
        let Some(ext) = json.pointer("/extensions/VRMC_springBone") else { return Self::default(); };
        if ext["specVersion"].as_str() != Some("1.0") {
            return Self::default();
        }
        let Some(springs) = ext["springs"].as_array() else { return Self::default(); };
        let mut links = Vec::new();
        let mut seen = vec![false; rig.parents.len()];
        let is_ancestor = |parent: usize, mut child: usize| {
            while let Some(next) = rig.parents.get(child).copied().flatten() {
                if next == parent { return true; }
                child = next;
            }
            false
        };
        let mut order_index = vec![0; rig.parents.len()];
        for (i, &node) in rig.order.iter().enumerate() { order_index[node] = i; }
        for chain in springs.iter().take(MAX_LINKS) {
            let Ok(chain) = Chain::deserialize(chain) else { continue; };
            if chain.center.is_some_and(|c| chain.joints.first().is_none_or(|j| !is_ancestor(c, j.node))) {
                continue;
            }
            for pair in chain.joints.windows(2).take(MAX_LINKS) {
                if links.len() == MAX_LINKS { break; }
                let [head, tail] = pair else { continue; };
                if head.node >= rest.len() || tail.node >= rest.len()
                    || !is_ancestor(head.node, tail.node) || seen[head.node]
                    || rig.local[head.node].matrix.is_some()
                    || rig.humanoid.values().any(|&node| node == head.node)
                    || !head.stiffness.is_finite() || !(0. ..=128.).contains(&head.stiffness)
                    || !head.drag_force.is_finite() || !(0. ..=1.).contains(&head.drag_force)
                    || !head.gravity_power.is_finite() || !(-128. ..=128.).contains(&head.gravity_power)
                    || json["nodes"][head.node].pointer("/extensions/VRMC_node_constraint").is_some()
                { continue; }
                let gravity_dir = Vec3::from_array(head.gravity_dir);
                if !gravity_dir.is_finite() { continue; }
                let inverse = rest[head.node].inverse();
                let offset = inverse.transform_point3(rest[tail.node].w_axis.truncate());
                let Some(axis) = offset.try_normalize() else { continue; };
                if !axis.is_finite() { continue; }
                seen[head.node] = true;
                links.push(Link {
                    joint: head.node, tail: tail.node, center: chain.center, axis,
                    stiffness: head.stiffness, drag: head.drag_force,
                    gravity: gravity_dir.normalize_or_zero() * head.gravity_power,
                    update: rig.order.iter().copied()
                        .filter(|&node| node == head.node || is_ancestor(head.node, node)).collect(),
                });
            }
        }
        links.sort_by_key(|link| order_index[link.joint]);
        Self { links }
    }

    pub(super) fn len(&self) -> usize { self.links.len() }

    pub(super) fn apply(&self, rig: &Rig, history: History, local: &mut [Pose], global: &mut [Mat4]) {
        if self.links.is_empty() { return; }
        let mut state = vec![None; self.links.len()];
        let mut elapsed = history.past[0].time;
        for (i, driver) in history.past.into_iter().enumerate() {
            if i > 0 && driver.time <= elapsed { continue; }
            let sample = Sample { primary: driver.primary, blend: driver.blend, ..Default::default() };
            let mut past_local = rig.blended_pose(sample);
            rig.body_pose.apply(&mut past_local, driver.body);
            let mut past_global = rig.global_poses(&past_local);
            rig.constraints.apply(&rig.parents, &rig.local, &mut past_local, &mut past_global);
            self.step(rig, &mut state, driver.time - elapsed, &mut past_local, &mut past_global);
            elapsed = driver.time;
        }
        self.step(rig, &mut state, history.now - elapsed, local, global);
    }

    fn step(&self, rig: &Rig, state: &mut [Option<Tail>], dt: f32, local: &mut [Pose], global: &mut [Mat4]) {
        for (link, memory) in self.links.iter().zip(state) {
            let node = link.joint;
            let center = link.center.map_or(Mat4::IDENTITY, |i| global[i]);
            let inverse = center.inverse();
            let parent = rig.parents[node].map_or(Mat4::IDENTITY, |i| global[i]);
            let Some(parent_q) = similarity_rotation(parent) else { *memory = None; continue; };
            let root = global[node].w_axis.truncate();
            let head = inverse.transform_point3(root);
            let target = inverse.transform_point3(global[link.tail].w_axis.truncate());
            let length = (target - head).length();
            let axis = inverse.transform_vector3(global[node].transform_vector3(link.axis)).normalize_or_zero();
            if !head.is_finite() || !length.is_finite() || length <= 1e-6 || axis == Vec3::ZERO || !axis.is_finite() {
                *memory = None;
                continue;
            }
            let prev = memory.unwrap_or(Tail { prev: target, current: target });
            if dt <= 0. || memory.is_none() {
                *memory = Some(Tail { prev: target, current: target });
                continue;
            }
            let inertia = (prev.current - prev.prev) * (1. - link.drag).powf(dt * 60.);
            let gravity = inverse.transform_vector3(link.gravity) * dt;
            let next = prev.current + inertia + axis * (dt * link.stiffness) + gravity;
            let direction = (next - head).try_normalize().unwrap_or(axis);
            let next = head + direction * length;
            let goal = (center.transform_point3(next) - root).normalize_or_zero();
            let original = global[node].transform_vector3(link.axis).normalize_or_zero();
            if !goal.is_finite() || goal == Vec3::ZERO || !original.is_finite() || original == Vec3::ZERO {
                *memory = None;
                continue;
            }
            *memory = Some(Tail { prev: prev.current, current: next });
            let offset = Quat::from_rotation_arc(original, goal);
            local[node].rotation = (parent_q.conjugate() * offset * parent_q * local[node].rotation).normalize();
            for &i in &link.update {
                global[i] = rig.parents[i].map_or_else(|| local[i].matrix(), |p| global[p] * local[i].matrix());
            }
        }
    }
}

impl Rig {
    pub(crate) fn spring_link_count(&self) -> usize { self.springs.len() }

    pub(crate) fn spring_history(
        &self, playback: Option<Playback>, sections: &[Section], keys: &body_pose::Keys,
        frame: f32, fps: u32,
    ) -> Option<History> {
        if self.spring_link_count() == 0 || !frame.is_finite() || frame <= 0. { return None; }
        let fps = fps.max(1) as f32;
        let now = frame / fps;
        let past = std::array::from_fn(|i| {
            let time = (now - STEP * (STEPS - i) as f32).max(0.);
            let frame = time * fps;
            let sample = self.sample(playback, sections, frame, fps as u32);
            Driver {
                primary: sample.primary,
                blend: sample.blend,
                body: body_pose::Channel::ALL.map(|c| body_pose::sample(keys, c, frame)),
                time,
            }
        });
        Some(History { past, now })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context, Result};

    #[test]
    fn vrm1_spring_follow_through_is_opt_in_and_survives_reopen() -> Result<()> {
        // This fixture contains a short skinned VRM with an authored spring chain.
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("spring-chain.vrm");
        write_fixture(&file)?;
        let mut scene = crate::project::Project::open(dir.path())?;
        let asset = scene.import(&file)?;
        let actor = scene.place(asset)?;
        let rig = scene.assets[asset].mesh.rig.as_ref().context("fixture rig")?;
        assert_eq!(rig.spring_link_count(), 1);
        assert!(!scene.actors[actor].spring_bones);

        let measure = |scene: &crate::project::Project, enabled, frame| {
            let mut avatar = scene.actors[actor].clone();
            avatar.spring_bones = enabled;
            let rig = scene.assets[asset].mesh.rig.as_ref().unwrap();
            let pose = rig.solved_pose(avatar.rig_sample(rig, frame, 30)).1;
            (pose[0].w_axis.truncate(), pose[1].w_axis.truncate())
        };
        let rest = measure(&scene, false, 15.);
        let spring = measure(&scene, true, 15.);
        assert!(rest.1.distance(spring.1) > 0.02, "gravity should bend the spring");
        assert!(((spring.0.distance(spring.1)) - 1.).abs() < 0.0001);
        let _late = measure(&scene, true, 90.);
        assert_eq!(measure(&scene, true, 15.), spring, "out-of-order sampling");
        assert_eq!(measure(&scene, true, 0.), measure(&scene, false, 0.), "rest at frame zero");
        scene.actors[actor].spring_bones = true;
        scene.save()?;
        let loaded = crate::project::Project::open_existing(dir.path())?;
        assert!(loaded.actors[actor].spring_bones);
        assert_eq!(measure(&loaded, true, 15.), spring);
        Ok(())
    }

    fn write_fixture(path: &std::path::Path) -> Result<()> {
        use serde_json::json;
        use std::io::Write;
        let mut data = Vec::new();
        for x in [0f32, 0., 0., 0.2, 0., 0., 0., 0.2, 0.] { data.extend(x.to_le_bytes()); }
        for _ in 0..3 { data.extend([0, 0, 0, 0]); }
        for _ in 0..3 {
            for x in [1f32, 0., 0., 0.] { data.extend(x.to_le_bytes()); }
        }
        let model = json!({
            "asset": {"version":"2.0"},
            "extensionsUsed": ["VRMC_springBone"],
            "extensions": {"VRMC_springBone": {"specVersion":"1.0","springs":[{"joints":[
                {"node":0,"stiffness":0.9,"dragForce":0.3,"gravityPower":1.,"gravityDir":[0.,-1.,0.]},
                {"node":1}
            ]}]}},
            "scene":0,"scenes":[{"nodes":[0,2]}],
            "nodes":[{"children":[1],"name":"HairRoot"},{"translation":[1,0,0],"name":"HairTail"},{"mesh":0,"skin":0}],
            "skins":[{"joints":[0,1]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}],
            "buffers":[{"byteLength":data.len()}],
            "bufferViews":[
                {"buffer":0,"byteOffset":0,"byteLength":36},
                {"buffer":0,"byteOffset":36,"byteLength":12},
                {"buffer":0,"byteOffset":48,"byteLength":48}
            ],
            "accessors":[
                {"bufferView":0,"count":3,"componentType":5126,"type":"VEC3","min":[0,0,0],"max":[0.2,0.2,0]},
                {"bufferView":1,"count":3,"componentType":5121,"type":"VEC4"},
                {"bufferView":2,"count":3,"componentType":5126,"type":"VEC4"}
            ]
        });
        let mut json = serde_json::to_vec(&model)?;
        while json.len() % 4 != 0 { json.push(b' '); }
        let mut file = std::fs::File::create(path)?;
        file.write_all(b"glTF")?;
        file.write_all(&2u32.to_le_bytes())?;
        file.write_all(&((28 + json.len() + data.len()) as u32).to_le_bytes())?;
        file.write_all(&(json.len() as u32).to_le_bytes())?;
        file.write_all(b"JSON")?;
        file.write_all(&json)?;
        file.write_all(&(data.len() as u32).to_le_bytes())?;
        file.write_all(b"BIN\0")?;
        file.write_all(&data)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires R3D_SPRING_AVATAR pointing to a real VRM 1.0 model with authored spring bones"]
    fn real_vrm_hair_changes_with_springs_and_head_motion() -> Result<()> {
        let model = std::env::var_os("R3D_SPRING_AVATAR").context("Set R3D_SPRING_AVATAR")?;
        let dir = tempfile::tempdir()?;
        let mut project = crate::project::Project::open(dir.path())?;
        let asset = project.import(std::path::Path::new(&model))?;
        let actor = project.place(asset)?;
        let avatar = &mut project.actors[actor];
        avatar.body_pose_keys.insert(body_pose::Channel::Head, [
            (0, Vec3::ZERO), (3, Vec3::Y * 50.), (5, Vec3::Y * 65.)
        ].into());
        let rig = project.assets[asset].mesh.rig.as_ref().context("avatar rig")?;
        assert!(rig.body_pose.supports(body_pose::Channel::Head));
        assert!(rig.spring_link_count() > 0);
        let before = rig.skin_sample(avatar.rig_sample(rig, 4.75, 24)).context("skin")?;
        avatar.spring_bones = true;
        let after = rig.skin_sample(avatar.rig_sample(rig, 4.75, 24)).context("skin")?;
        let changed = before.iter().zip(&after).filter(|(a,b)| {
            Vec3::from(a.position).distance_squared(Vec3::from(b.position)) > 1e-8
        }).count();
        eprintln!("{} VRM spring links, {changed} changed vertices", rig.spring_link_count());
        assert!(changed > 50);
        Ok(())
    }
}
