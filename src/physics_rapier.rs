//! Opt-in angular rigid bodies. The legacy solver remains unchanged for projects
//! in which every actor uses Legacy Box.
use super::{Body, State, GRAVITY, REST_SPEED, STEP, STEP_HZ};
use glam::{Mat4, Quat, Vec3};
use rapier3d::na::{Quaternion, Translation3, UnitQuaternion};
use rapier3d::prelude::*;
use std::collections::BTreeMap;

const CHECKPOINT_INTERVAL: usize = 4 * STEP_HZ as usize;
const MAX_CHECKPOINTS: usize = 32;

#[derive(Clone)]
struct World {
    islands: IslandManager,
    broad: DefaultBroadPhase,
    narrow: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    ccd: CCDSolver,
    // Lives in each checkpoint, never in the original mesh or project.
    damage: BTreeMap<usize, super::dents::Damage>,
}

impl World {
    fn new() -> Self {
        Self {
            islands: IslandManager::new(),
            broad: DefaultBroadPhase::new(),
            narrow: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            ccd: CCDSolver::new(),
            damage: BTreeMap::new(),
        }
    }
}

struct Shape {
    rigid: RigidBodyHandle,
    collider: ColliderHandle,
    local_center: Vec3,
    scale: Vec3,
    legacy: bool,
}

pub(super) struct RigidPlayback {
    pipeline: PhysicsPipeline,
    world: World,
    shapes: Vec<Option<Shape>>,
    saved: BTreeMap<usize, World>,
    tick: usize,
}

fn to_vector(p: Vec3) -> Vector<Real> {
    Vector::new(p.x, p.y, p.z)
}

fn center(rigid: &RigidBody) -> Vec3 {
    let p = rigid.translation();
    Vec3::new(p.x, p.y, p.z)
}

fn rotation(rigid: &RigidBody) -> Quat {
    let q = rigid.rotation().quaternion();
    Quat::from_xyzw(q.i, q.j, q.k, q.w).normalize()
}

// Match the cinematic collider dimensions and orientation without creating
// dynamic rigid bodies or exposing their mutable state to a play session.
pub(crate) fn fixed_play_collider(body: &Body) -> Option<Collider> {
    if body.settings.enabled { return None; }
    let (pose, shape) = collision_proxy(body)?;
    Some(ColliderBuilder::new(shape).position(pose).build())
}

fn collision_proxy(body: &Body) -> Option<(Isometry<Real>, SharedShape)> {
    use super::ColliderShape::*;
    let proxy = State::from_body(body)?;
    let legacy = body.settings.collider == LegacyBox;
    let (scale, rot, _) = body.transform.to_scale_rotation_translation();
    if !legacy && (!scale.is_finite() || scale.abs().min_element() < 1e-6 || !rot.is_finite()) {
        return None;
    }
    let half = if legacy { proxy.half } else {
        ((body.bounds_max - body.bounds_min) * 0.5 * scale.abs()).max(Vec3::splat(0.005))
    };
    let rotation = if legacy { UnitQuaternion::identity() } else {
        UnitQuaternion::new_normalize(Quaternion::new(rot.w, rot.x, rot.y, rot.z))
    };
    let shape = match body.settings.collider {
        LegacyBox | Box => SharedShape::cuboid(half.x, half.y, half.z),
        Sphere => SharedShape::ball(half.max_element()),
        Capsule => {
            let radius = half.x.min(half.z).min(half.y);
            SharedShape::capsule_y((half.y - radius).max(0.0001), radius)
        }
    };
    Some((Isometry::from_parts(Translation3::from(to_vector(proxy.center)), rotation), shape))
}

impl RigidPlayback {
    pub(super) fn new(inputs: &[(usize, Body)]) -> Self {
        use super::ColliderShape::*;
        let mut world = World::new();
        let shapes = inputs.iter().enumerate().map(|(slot, (_, body))| {
            let (pose, shared_shape) = collision_proxy(body)?;
            let settings = body.settings;
            let legacy = settings.collider == LegacyBox;
            let (scale, _, _) = body.transform.to_scale_rotation_translation();
            let local_center = (body.bounds_min + body.bounds_max) * 0.5;
            let mut builder = if settings.enabled {
                RigidBodyBuilder::dynamic()
                    .linvel(to_vector(settings.linear_velocity))
                    .gravity_scale(settings.gravity_scale)
                    .ccd_enabled(true)
            } else {
                RigidBodyBuilder::fixed()
            };
            if legacy || settings.lock_rotation {
                builder = builder.lock_rotations();
            }
            let rigid = world.bodies.insert(builder.position(pose));
            let collider = ColliderBuilder::new(shared_shape)
            .mass(settings.mass)
            .friction(if legacy { 0. } else { settings.friction })
            .restitution(settings.restitution)
            .restitution_combine_rule(CoefficientCombineRule::Min);
            let collider = if settings.enabled && !legacy && settings.impact_dents {
                collider.user_data(slot as u128)
                    .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
                    .contact_force_event_threshold(2. * settings.mass / STEP)
            } else {
                collider
            };
            let collider = world.colliders.insert_with_parent(collider, rigid, &mut world.bodies);
            Some(Shape { rigid, collider, local_center, scale, legacy })
        }).collect();
        Self {
            pipeline: PhysicsPipeline::new(),
            saved: BTreeMap::from([(0, world.clone())]),
            world,
            shapes,
            tick: 0,
        }
    }

    pub(super) fn damage(&self) -> &BTreeMap<usize, super::dents::Damage> {
        &self.world.damage
    }

    fn advance(
        pipeline: &mut PhysicsPipeline,
        world: &mut World,
        shapes: &[Option<Shape>],
        inputs: &[(usize, Body)],
        ground: &impl Fn(f32, f32) -> Option<f32>,
    ) {
        let params = IntegrationParameters { dt: STEP, ..Default::default() };
        let events = ImpactEvents { shapes, inputs, damage: std::sync::Mutex::new(&mut world.damage) };
        pipeline.step(
            &Vector::new(0., -GRAVITY, 0.), &params, &mut world.islands, &mut world.broad,
            &mut world.narrow, &mut world.bodies, &mut world.colliders, &mut world.impulse_joints,
            &mut world.multibody_joints, &mut world.ccd, None, &(), &events,
        );

        // Landscape is still the existing deterministic height sampler. It
        // supplies support, not a full polygon manifold or contact torque.
        for (shape, (_, input)) in shapes.iter().zip(inputs) {
            let Some(shape) = shape.as_ref().filter(|_| input.settings.enabled) else { continue };
            let rigid = &mut world.bodies[shape.rigid];
            let bottom = world.colliders[shape.collider].shape().compute_aabb(rigid.position()).mins.y;
            let p = center(rigid);
            let floor = ground(p.x, p.z).filter(|height| height.is_finite())
                .unwrap_or(input.settings.floor_height);
            if bottom >= floor {
                continue;
            }
            rigid.set_translation(to_vector(p + Vec3::Y * (floor - bottom)), false);
            let mut v = *rigid.linvel();
            if v.y < 0. {
                let bounce = -v.y * input.settings.restitution;
                v.y = if bounce >= REST_SPEED { bounce } else { 0. };
                if !shape.legacy {
                    let drag = 1. - input.settings.friction * 6. * STEP;
                    v.x *= drag;
                    v.z *= drag;
                }
                rigid.set_linvel(v, false);
            }
        }
    }

    pub(super) fn sample(
        &mut self,
        inputs: &[(usize, Body)],
        frame: f32,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> Vec<Mat4> {
        let target = frame.floor() as usize;
        let (&at, checkpoint) = self.saved.range(..=target).next_back().unwrap();
        if self.tick > target || self.tick < at {
            self.world.clone_from(checkpoint);
            self.tick = at;
        }
        while self.tick < target {
            Self::advance(&mut self.pipeline, &mut self.world, &self.shapes, inputs, &ground);
            self.tick += 1;
            if self.tick % CHECKPOINT_INTERVAL == 0 {
                self.saved.entry(self.tick).or_insert_with(|| self.world.clone());
                if self.saved.len() > MAX_CHECKPOINTS {
                    if let Some(oldest) = self.saved.keys().nth(1).copied() {
                        self.saved.remove(&oldest);
                    }
                }
            }
        }
        let alpha = frame.fract();
        let next = (alpha > 0.).then(|| {
            let mut world = self.world.clone();
            Self::advance(&mut self.pipeline, &mut world, &self.shapes, inputs, &ground);
            world
        });
        self.shapes.iter().zip(inputs).map(|(shape, (_, input))| {
            let Some(shape) = shape.as_ref().filter(|_| input.settings.enabled) else {
                return input.transform;
            };
            let rigid = &self.world.bodies[shape.rigid];
            let next_rigid = next.as_ref().map(|next| &next.bodies[shape.rigid]);
            let p = next_rigid.map_or_else(|| center(rigid), |next| center(rigid).lerp(center(next), alpha));
            if shape.legacy {
                let mut transform = input.transform;
                transform.w_axis += (p - input.transform.transform_point3(shape.local_center)).extend(0.);
                return transform;
            }
            let q = next_rigid.map_or_else(|| rotation(rigid), |next| rotation(rigid).slerp(rotation(next), alpha));
            Mat4::from_scale_rotation_translation(shape.scale, q, p - q * (shape.scale * shape.local_center))
        }).collect()
    }
}

// Capture solved impulses here, before Rapier refreshes its narrow phase.
// A rebounding body can already have lost contact by the end of the tick.
struct ImpactEvents<'a> {
    shapes: &'a [Option<Shape>],
    inputs: &'a [(usize, Body)],
    damage: std::sync::Mutex<&'a mut BTreeMap<usize, super::dents::Damage>>,
}

impl EventHandler for ImpactEvents<'_> {
    fn handle_collision_event(
        &self,
        _: &RigidBodySet,
        _: &ColliderSet,
        _: CollisionEvent,
        _: Option<&ContactPair>,
    ) {
    }

    fn handle_contact_force_event(
        &self,
        _: Real,
        _: &RigidBodySet,
        colliders: &ColliderSet,
        pair: &ContactPair,
        _: Real,
    ) {
        for (first, handle) in [(true, pair.collider1), (false, pair.collider2)] {
            let collider = &colliders[handle];
            if !collider.active_events().contains(ActiveEvents::CONTACT_FORCE_EVENTS) {
                continue;
            }
            let slot = collider.user_data as usize;
            let Some(shape) = self.shapes[slot].as_ref() else { continue };
            let (id, input) = &self.inputs[slot];
            let dimensions = (input.bounds_max - input.bounds_min) * shape.scale.abs();
            // The proxies are single shapes centred on each rigid body. Local
            // contact coordinates are already in scaled body space. One stamp
            // at the centre of pressure avoids four dents from a flat box face.
            for manifold in &pair.manifolds {
                let mut weighted = Vec3::ZERO;
                let mut total = 0.;
                for contact in &manifold.points {
                    let j = contact.data.impulse;
                    if !j.is_finite() || j <= 0. {
                        continue;
                    }
                    let p = if first { contact.local_p1 } else { contact.local_p2 };
                    weighted += j * Vec3::new(p.x, p.y, p.z);
                    total += j;
                }
                let delta_v = total / input.settings.mass;
                if !delta_v.is_finite() || delta_v <= 2. {
                    continue;
                }
                let n = if first { manifold.local_n1 } else { manifold.local_n2 };
                let mut damage = self.damage.lock().expect("impact accumulator");
                let entry = damage.entry(*id).or_insert_with(|| super::dents::Damage {
                    origin: shape.local_center,
                    scale: shape.scale,
                    dents: Vec::new(),
                });
                entry.record(weighted / total, -Vec3::new(n.x, n.y, n.z), delta_v, dimensions);
            }
        }
    }
}
