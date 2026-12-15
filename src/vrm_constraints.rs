//! VRMC_node_constraint 1.0: solve helper bones once per sampled pose, after IK.
//! https://github.com/vrm-c/vrm-specification/tree/master/specification/VRMC_node_constraint-1.0
use super::{similarity_rotation, Pose};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy)]
enum Kind {
    Aim(Vec3),
    Roll(Vec3),
    Rotation,
}

#[derive(Debug, Clone, Copy)]
struct Constraint {
    source: usize,
    weight: f32,
    kind: Kind,
}

impl Constraint {
    fn read(node: &Value, dst: usize, rest: &[Pose]) -> Option<Self> {
        let ext = node.pointer("/extensions/VRMC_node_constraint")?;
        if ext["specVersion"] != "1.0" || rest[dst].matrix.is_some() {
            return None;
        }
        let data = ext["constraint"].as_object()?;
        if data.len() != 1 {
            return None;
        }
        let (name, body) = data.iter().next()?;
        let source = usize::try_from(body["source"].as_u64()?).ok()?;
        if source == dst || rest.get(source)?.matrix.is_some() {
            return None;
        }
        let weight = match body.get("weight") {
            None => 1.,
            Some(w) => w.as_f64()? as f32,
        };
        if !(0.0..=1.0).contains(&weight) {
            return None;
        }
        let kind = match name.as_str() {
            "rotation" => Kind::Rotation,
            "aim" => Kind::Aim(match body["aimAxis"].as_str()? {
                "PositiveX" => Vec3::X,
                "PositiveY" => Vec3::Y,
                "PositiveZ" => Vec3::Z,
                "NegativeX" => -Vec3::X,
                "NegativeY" => -Vec3::Y,
                "NegativeZ" => -Vec3::Z,
                _ => return None,
            }),
            "roll" => Kind::Roll(match body["rollAxis"].as_str()? {
                "X" => Vec3::X,
                "Y" => Vec3::Y,
                "Z" => Vec3::Z,
                _ => return None,
            }),
            _ => return None,
        };
        Some(Self {
            source,
            weight,
            kind,
        })
    }

    fn solve(
        &self,
        dst: usize,
        parent: Mat4,
        rest: &[Pose],
        local: &[Pose],
        global: &[Mat4],
    ) -> Option<Quat> {
        let bind = rest[dst].rotation;
        let src = self.source;
        let target = match self.kind {
            Kind::Aim(axis) => {
                let position = parent.transform_point3(local[dst].location);
                let dir = (global[src].w_axis.truncate() - position).try_normalize()?;
                let local_dir = similarity_rotation(parent)?.conjugate() * dir;
                Quat::from_rotation_arc(bind * axis, local_dir) * bind
            }
            Kind::Rotation => bind * rest[src].rotation.conjugate() * local[src].rotation,
            Kind::Roll(axis) => {
                let delta = local[src].rotation * rest[src].rotation.conjugate();
                let q = bind.conjugate() * delta * bind;
                // Project onto the twist axis; a pure half-turn of swing has no unique twist.
                let component = axis * q.xyz().dot(axis);
                let twist = Quat::from_xyzw(component.x, component.y, component.z, q.w);
                if twist.length_squared() < 1e-10 {
                    return Some(bind);
                }
                bind * twist.normalize()
            }
        };
        let rotation = bind.slerp(target.normalize(), self.weight).normalize();
        rotation.is_finite().then_some(rotation)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Plan(Vec<(usize, Option<Constraint>)>);

impl Plan {
    pub(super) fn read(json: &Value, parents: &[Option<usize>], rest: &[Pose]) -> Self {
        let Some(nodes) = json["nodes"].as_array().filter(|a| a.len() == rest.len()) else {
            return Self::default();
        };
        let rules: Vec<_> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| Constraint::read(n, i, rest))
            .collect();
        if rules.iter().all(Option::is_none) {
            return Self::default();
        }
        // Parent and constraint edges share a topological pass. A cycle falls back
        // to the original animation for the affected nodes instead of recursing.
        let mut children = vec![Vec::new(); parents.len()];
        let mut degree = vec![0u8; parents.len()];
        let mut ready = VecDeque::new();
        for (i, &parent) in parents.iter().enumerate() {
            for dependency in [parent, rules[i].map(|c| c.source)].into_iter().flatten() {
                children[dependency].push(i);
                degree[i] += 1;
            }
            if degree[i] == 0 {
                ready.push_back(i);
            }
        }
        let mut order = Vec::new();
        while let Some(i) = ready.pop_front() {
            order.push((i, rules[i]));
            for &child in &children[i] {
                degree[child] -= 1;
                if degree[child] == 0 {
                    ready.push_back(child);
                }
            }
        }
        Self(order)
    }

    pub(super) fn apply(
        &self,
        parents: &[Option<usize>],
        rest: &[Pose],
        local: &mut [Pose],
        global: &mut [Mat4],
    ) {
        for &(i, rule) in &self.0 {
            let parent = parents[i].map_or(Mat4::IDENTITY, |p| global[p]);
            if let Some(q) = rule.and_then(|c| c.solve(i, parent, rest, local, global)) {
                local[i].rotation = q;
            }
            global[i] = parent * local[i].matrix();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(rule: Value) -> Value {
        json!({"extensions":{"VRMC_node_constraint":{"specVersion":"1.0","constraint":rule}}})
    }

    fn pose() -> Pose {
        Pose {
            location: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            matrix: None,
        }
    }

    #[test]
    fn sleeves_follow_aim_and_twist_after_parent_and_source_motion() {
        let doc = json!({"nodes":[
            node(json!({"aim":{"source":3,"aimAxis":"PositiveX"}})),
            node(json!({"roll":{"source":3,"rollAxis":"X","weight":0.5}})),
            {},
            {},
            node(json!({"rotation":{"source":1}})),
            {}
        ]});
        let rest = [pose(); 6];
        let parents = [Some(2), Some(0), None, None, None, Some(1)];
        let mut local = rest;
        local[2].rotation = Quat::from_rotation_y(0.7);
        local[3].location = -Vec3::Y;
        local[3].rotation = Quat::from_rotation_y(0.8) * Quat::from_rotation_x(1.0);
        local[5].location = Vec3::X;
        let mut world = [Mat4::IDENTITY; 6];
        Plan::read(&doc, &parents, &rest).apply(&parents, &rest, &mut local, &mut world);
        assert!(world[5].w_axis.truncate().abs_diff_eq(-Vec3::Y, 1e-5));
        assert!(local[4]
            .rotation
            .abs_diff_eq(Quat::from_rotation_x(0.5), 1e-5));
    }

    #[test]
    fn cycles_and_invalid_constraint_sources_do_not_poison_valid_nodes() {
        let doc = json!({"nodes":[
            node(json!({"rotation":{"source":1}})), node(json!({"rotation":{"source":0}})),
            node(json!({"roll":{"source":55,"rollAxis":"X"}})), node(json!({"aim":{"source":2,"aimAxis":"PositiveY"}}))
        ]});
        let rest = [pose(); 4];
        let mut local = rest;
        local[0].rotation = Quat::from_rotation_x(0.42);
        let mut world = [Mat4::IDENTITY; 4];
        let plan = Plan::read(&doc, &[None; 4], &rest);
        assert_eq!(plan.0.len(), 2);
        plan.apply(&[None; 4], &rest, &mut local, &mut world);
        assert_eq!(local[0].rotation, Quat::from_rotation_x(0.42));
        assert!(world.iter().all(|m| m.is_finite()));
    }
}
