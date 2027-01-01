//! Fixed-step rigid-body simulation for cinematic staging.
//! Legacy worlds use translation-only proxies. A scene with an explicit
//! Box, Sphere, or Capsule uses the opt-in Rapier solver.
//!
//! Simulate at 120 Hz from authored initial transforms regardless of playback
//! direction. Bounds stay axis aligned in world space: no contact torque,
//! or continuous collision detection. Static landscape support is a height sample,
//! not a general triangle-mesh collider.

use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

#[path = "physics_rapier.rs"]
mod rigid;
#[path = "impact_dents.rs"]
pub(crate) mod dents;
pub(crate) use rigid::fixed_play_collider;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColliderShape {
    #[default]
    LegacyBox,
    Box,
    Sphere,
    Capsule,
}

impl ColliderShape {
    const fn is_legacy(&self) -> bool { matches!(self, Self::LegacyBox) }
}

fn is_false(value: &bool) -> bool { !*value }
const DEFAULT_FRICTION: f32 = 0.65;
fn default_friction(value: &f32) -> bool { *value == DEFAULT_FRICTION }

const STEP_HZ: f32 = 120.0;
const STEP: f32 = 1.0 / STEP_HZ;
const CHECKPOINT_STEPS: usize = STEP_HZ as usize;
const GRAVITY: f32 = 9.81;
const REST_SPEED: f32 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhysicsSettings {
    /// A supplied body with simulation disabled is a stationary collider.
    pub enabled: bool,
    pub mass: f32,
    pub gravity_scale: f32,
    pub restitution: f32,
    pub linear_velocity: Vec3,
    /// Fallback ground plane used only when no visible landscape covers the body.
    pub floor_height: f32,
    #[serde(skip_serializing_if = "ColliderShape::is_legacy")]
    pub collider: ColliderShape,
    #[serde(skip_serializing_if = "is_false")]
    pub lock_rotation: bool,
    #[serde(skip_serializing_if = "default_friction")]
    pub friction: f32,
    /// Cosmetic, bounded collision dents for simulated, non-skinned rigid meshes.
    #[serde(skip_serializing_if = "is_false")]
    pub impact_dents: bool,
    /// Static Play Test collision only. Cinematic bodies keep their proxy.
    #[serde(skip_serializing_if = "is_false")]
    pub play_mesh: bool,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mass: 1.0,
            gravity_scale: 1.0,
            restitution: 0.3,
            linear_velocity: Vec3::ZERO,
            floor_height: 0.0,
            collider: ColliderShape::LegacyBox,
            lock_rotation: false,
            friction: DEFAULT_FRICTION,
            impact_dents: false,
            play_mesh: false,
        }
    }
}

impl PhysicsSettings {
    pub fn valid(&self) -> bool {
        (0.01..=100_000.0).contains(&self.mass)
            && (0.0..=8.0).contains(&self.gravity_scale)
            && (0.0..=1.0).contains(&self.restitution)
            && (0.0..=1.0).contains(&self.friction)
            && self.linear_velocity.is_finite()
            && self.linear_velocity.abs().max_element() <= 250.0
            && self.floor_height.is_finite()
            && self.floor_height.abs() <= 100_000.0
    }
}

/// Only an explicit frame-zero key overrides the actor's starting pose.
pub(crate) fn initial_transform(
    actor: &crate::project::Actor,
    key_at_zero: Option<&crate::sequence::Pose>,
) -> Mat4 {
    if let Some(key) = key_at_zero {
        let mut start = actor.clone();
        key.apply(&mut start);
        start.transform()
    } else {
        actor.transform()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GroundTransform {
    to_world: Mat4,
    from_world: Mat4,
}

impl GroundTransform {
    /// An upright Landscape is single-valued in world X/Z, even after yaw or scaling.
    pub(crate) fn new(to_world: Mat4) -> Option<Self> {
        if !to_world.is_finite() || to_world.y_axis.y <= 0.
            || to_world.y_axis.truncate().normalize_or_zero().dot(Vec3::Y) < 1. - 1e-6
            || to_world.x_axis.y.abs() > 1e-5 || to_world.z_axis.y.abs() > 1e-5
        {
            return None;
        }
        let from_world = to_world.inverse();
        from_world.is_finite().then_some(Self { to_world, from_world })
    }

    pub(crate) fn height(self, terrain: &crate::landscape::Terrain, x: f32, z: f32) -> Option<f32> {
        let p = self.from_world.transform_point3(Vec3::new(x, 0., z));
        let y = terrain.physics_surface_height(p.x, p.z)?;
        let world_y = self.to_world.transform_point3(Vec3::new(p.x, y, p.z)).y;
        world_y.is_finite().then_some(world_y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub transform: Mat4,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub settings: PhysicsSettings,
}

#[derive(Clone, Copy)]
struct State {
    center: Vec3,
    half: Vec3,
    velocity: Vec3,
    inverse_mass: f32,
    gravity: f32,
    restitution: f32,
    floor: f32,
}

impl State {
    fn from_body(body: &Body) -> Option<Self> {
        if !body.settings.valid()
            || !body.transform.is_finite()
            || !body.bounds_min.is_finite()
            || !body.bounds_max.is_finite()
            || !body.bounds_min.cmple(body.bounds_max).all()
        {
            return None;
        }
        let mid = body.bounds_min * 0.5 + body.bounds_max * 0.5;
        let extent = body.bounds_max * 0.5 - body.bounds_min * 0.5;
        let half = body.transform.x_axis.truncate().abs() * extent.x
            + body.transform.y_axis.truncate().abs() * extent.y
            + body.transform.z_axis.truncate().abs() * extent.z;
        let center = body.transform.transform_point3(mid);
        if !center.is_finite() || !half.is_finite() {
            return None;
        }
        let dynamic = body.settings.enabled;
        Some(Self {
            center,
            // Colliders from flat or point-like meshes still need finite thickness.
            half: half.max(Vec3::splat(0.005)),
            velocity: if dynamic {
                body.settings.linear_velocity
            } else {
                Vec3::ZERO
            },
            inverse_mass: if dynamic {
                1.0 / body.settings.mass
            } else {
                0.0
            },
            gravity: body.settings.gravity_scale * GRAVITY,
            restitution: body.settings.restitution,
            floor: body.settings.floor_height,
        })
    }

    fn floor_contact(&mut self, ground: &impl Fn(f32, f32) -> Option<f32>) {
        if self.inverse_mass == 0.0 {
            return;
        }
        // The plane is a fallback, not a second surface under the whole scene.
        // Otherwise a valley below Floor Y leaves characters resting in midair.
        let floor = ground(self.center.x, self.center.z)
            .filter(|height| height.is_finite())
            .unwrap_or(self.floor);
        if self.center.y - self.half.y >= floor {
            return;
        }
        self.center.y = floor + self.half.y;
        if self.velocity.y < 0.0 {
            let bounce = -self.velocity.y * self.restitution;
            self.velocity.y = if bounce >= REST_SPEED { bounce } else { 0.0 };
        }
    }
}

fn collide(a: &mut State, b: &mut State) {
    let combined = a.inverse_mass + b.inverse_mass;
    if combined == 0.0 {
        return;
    }
    let delta = b.center - a.center;
    let depth = a.half + b.half - delta.abs();
    if depth.min_element() <= 0.0 {
        return;
    }
    // Fixed axis ordering gives stable results at symmetric corner contacts.
    let axis = if depth.x <= depth.y && depth.x <= depth.z {
        0
    } else if depth.y <= depth.z {
        1
    } else {
        2
    };
    let mut normal = Vec3::ZERO;
    normal[axis] = if delta[axis] >= 0.0 { 1.0 } else { -1.0 };
    let correction = normal * (depth[axis] / combined);
    a.center -= correction * a.inverse_mass;
    b.center += correction * b.inverse_mass;

    let relative = (b.velocity - a.velocity).dot(normal);
    if relative < 0.0 {
        let restitution = if relative < -REST_SPEED {
            a.restitution.min(b.restitution)
        } else {
            0.0
        };
        let impulse = normal * (-(1.0 + restitution) * relative / combined);
        a.velocity -= impulse * a.inverse_mass;
        b.velocity += impulse * b.inverse_mass;
    }
}

fn step(states: &mut [Option<State>], order: &mut [usize], ground: &impl Fn(f32, f32) -> Option<f32>) {
    for state in states.iter_mut().flatten() {
        if state.inverse_mass > 0.0 {
            state.velocity.y -= state.gravity * STEP;
            state.center += state.velocity * STEP;
            state.floor_contact(ground);
        }
    }

    // A deterministic X sweep prunes bodies before testing full box overlap.
    // Re-sort on the second solver pass because positional correction can move
    // bodies across sweep boundaries, e.g. in stacks or adjacent contacts.
    for _ in 0..2 {
        let left = |i: usize| states[i].map_or(f32::INFINITY, |s| s.center.x - s.half.x);
        order.sort_unstable_by(|&a, &b| left(a).total_cmp(&left(b)).then_with(|| a.cmp(&b)));
        for (rank, &a) in order.iter().enumerate() {
            if states[a].is_none() {
                break;
            }
            for &b in &order[rank + 1..] {
                let (Some(mut first), Some(mut second)) = (states[a], states[b]) else {
                    break;
                };
                if second.center.x - second.half.x >= first.center.x + first.half.x {
                    break;
                }
                collide(&mut first, &mut second);
                states[a] = Some(first);
                states[b] = Some(second);
            }
        }
        states.iter_mut().flatten().for_each(|state| state.floor_contact(ground));
    }
}

/// Per-preview or per-export timeline. Rebuild it when frame-zero bodies or
/// landscape data change. Checkpoint complete solver state once a second, not
/// interpolated poses: seeking and out-of-order shutter samples stay exact.
#[derive(Default)]
pub(crate) struct Playback {
    inputs: Vec<(usize, Body)>,
    checkpoints: Vec<Vec<Option<State>>>,
    states: Vec<Option<State>>,
    tick: usize,
    order: Vec<usize>,
    rigid: Option<rigid::RigidPlayback>,
    show_damage: bool,
}

impl Playback {
    pub(crate) fn new(inputs: Vec<(usize, Body)>) -> Self {
        let states: Vec<_> = inputs.iter().map(|(_, body)| State::from_body(body)).collect();
        let rigid = inputs.iter().any(|(_, body)| !body.settings.collider.is_legacy())
            .then(|| rigid::RigidPlayback::new(&inputs));
        Self {
            rigid,
            show_damage: false,
            inputs,
            checkpoints: vec![states.clone()],
            order: (0..states.len()).collect(),
            states,
            tick: 0,
        }
    }

    pub(crate) fn inputs(&self) -> &[(usize, Body)] {
        &self.inputs
    }

    /// Only completed solver ticks count. Do not show future damage at frame zero
    /// or take contacts from an interpolated shutter sample's lookahead world.
    pub(crate) fn damage(&self) -> Option<&std::collections::BTreeMap<usize, dents::Damage>> {
        if !self.show_damage { return None; }
        Some(self.rigid.as_ref()?.damage())
    }

    pub(crate) fn transforms(
        &mut self,
        time: f32,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> std::collections::BTreeMap<usize, Mat4> {
        let poses = self.sample(time, ground);
        self.inputs.iter().zip(poses)
            .filter(|((_, body), _)| body.settings.enabled)
            .map(|((id, _), pose)| (*id, pose))
            .collect()
    }

    fn sample(&mut self, time: f32, ground: impl Fn(f32, f32) -> Option<f32>) -> Vec<Mat4> {
        self.show_damage = time.is_finite() && time > 0.;
        if !self.show_damage || self.inputs.is_empty() {
            return self.inputs.iter().map(|(_, body)| body.transform).collect();
        }
        // Bound malformed requests by the existing sequence envelope, never
        // by a shorter independent simulation duration.
        let slowest_fps = crate::sequence::RATES.into_iter().min().unwrap_or(1);
        let max_time = crate::sequence::MAX_DURATION_FRAMES as f32 / slowest_fps as f32;
        let frame = time.min(max_time) * STEP_HZ;
        if let Some(rigid) = &mut self.rigid {
            return rigid.sample(&self.inputs, frame, ground);
        }
        let target = frame.floor() as usize;
        let checkpoint = (target / CHECKPOINT_STEPS).min(self.checkpoints.len() - 1);
        let restore_tick = checkpoint * CHECKPOINT_STEPS;
        if self.tick > target || self.tick < restore_tick {
            self.states.clone_from(&self.checkpoints[checkpoint]);
            self.tick = restore_tick;
        }
        // The sweep sorts by position and body index on every pass, so its
        // scratch ordering is not part of a checkpoint.
        while self.tick < target {
            step(&mut self.states, &mut self.order, &ground);
            self.tick += 1;
            if self.tick == self.checkpoints.len() * CHECKPOINT_STEPS {
                self.checkpoints.push(self.states.clone());
            }
        }
        let fraction = frame.fract();
        let next = (fraction > 0.0).then(|| {
            let mut next = self.states.clone();
            step(&mut next, &mut self.order, &ground);
            next
        });
        self.inputs.iter().enumerate().map(|(i, (_, body))| {
            let mut transform = body.transform;
            if let (Some(state), Some(start)) = (self.states[i], self.checkpoints[0][i]) {
                if state.inverse_mass > 0.0 {
                    let center = next.as_ref().and_then(|next| next[i])
                        .map_or(state.center, |next| state.center.lerp(next.center, fraction));
                    transform.w_axis += Vec4::from((center - start.center, 0.0));
                }
            }
            transform
        }).collect()
    }
}

#[cfg(test)]
pub fn sample_bodies(bodies: &[Body], time: f32) -> Vec<Mat4> {
    sample_bodies_with_ground(bodies, time, |_, _| None)
}

#[cfg(test)]
fn sample_bodies_with_ground(
    bodies: &[Body],
    time: f32,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Vec<Mat4> {
    Playback::new(bodies.iter().copied().enumerate().collect()).sample(time, ground)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(x: f32, y: f32) -> Body {
        Body {
            transform: Mat4::from_translation(Vec3::new(x, y, 0.0)),
            bounds_min: Vec3::splat(-0.5),
            bounds_max: Vec3::splat(0.5),
            settings: PhysicsSettings {
                enabled: true,
                ..PhysicsSettings::default()
            },
        }
    }

    #[test]
    fn full_minute_advances_through_30s_without_replaying_each_frame() {
        use std::cell::Cell;
        let mut moving = body(0., 1.);
        // Exactly 1/64 unit per step, so added roundoff cannot mask a dropped tick.
        moving.settings.linear_velocity = Vec3::X * 1.875;
        let mut playback = Playback::new(vec![(37, moving)]);
        let calls = Cell::new(0usize);
        let ground = |_, _| {
            calls.set(calls.get() + 1);
            Some(2.)
        };
        for frame in 0..=1440 {
            let time = frame as f32 / 24.;
            let position = playback.transforms(time, ground)[&37].w_axis;
            assert!((position.x - time * 1.875).abs() < 0.0001, "frame {frame}");
            assert_eq!(position.y, if frame == 0 { 1. } else { 2.5 });
        }
        assert_eq!(playback.tick, 7200);
        assert_eq!(playback.checkpoints.len(), 61);
        // Three terrain probes per tick plus at most one extra tick per subframe.
        assert!(calls.get() <= 3 * (7200 + 1440));
        let probes = calls.get();
        for time in [30., 10., 60.] {
            assert_eq!(playback.transforms(time, ground)[&37].w_axis.x, time * 1.875);
        }
        assert_eq!(calls.get(), probes, "whole-second seeks should restore snapshots");
    }

    #[test]
    fn late_collision_and_shuffled_shutter_samples_match_cold_replay() {
        let mut moving = body(0., 2.);
        moving.settings.gravity_scale = 0.;
        moving.settings.restitution = 1.;
        moving.settings.linear_velocity = Vec3::X * 1.875;
        let mut wall = body(76., 2.);
        wall.settings.enabled = false;
        wall.settings.restitution = 1.;
        let bodies = [moving, wall];
        let mut playback = Playback::new(vec![(7, moving), (9, wall)]);
        let poses = playback.transforms(60., |_, _| None);
        assert_eq!(poses.len(), 1, "static collider must not override animation");
        assert!((poses[&7].w_axis.x - 37.5).abs() < 0.02, "bounce after second 40");
        for time in [40.25, 40.0125, 39.9875, 30.004, 0., 49.0125, 60., 40.0125] {
            let poses = playback.sample(time, |_, _| None);
            assert_eq!(poses, sample_bodies(&bodies, time), "seek {time}");
            assert_eq!(poses[1], wall.transform);
        }
        assert_eq!(playback.checkpoints.len(), 61);
    }

    #[test]
    fn physics_covers_the_longest_authored_sequence_but_bounds_invalid_times() {
        let mut moving = body(0., 2.);
        moving.settings.gravity_scale = 0.;
        moving.settings.linear_velocity = Vec3::X * 1.875;
        let mut playback = Playback::new(vec![(2, moving)]);
        let fps = crate::sequence::RATES.into_iter().min().unwrap() as f32;
        let end = crate::sequence::MAX_LAST_FRAME as f32 / fps;
        let last = playback.transforms(end, |_, _| None)[&2];
        assert!((last.w_axis.x - end * 1.875).abs() < 0.001);
        playback.transforms(f32::MAX, |_, _| None);
        assert!(playback.tick <= ((end + 1. / fps) * STEP_HZ).ceil() as usize);
        for time in [-1., 0., f32::NAN, f32::INFINITY] {
            assert_eq!(playback.transforms(time, |_, _| None)[&2], moving.transform);
        }
        assert_eq!(playback.transforms(end, |_, _| None)[&2], last);
    }

    #[test]
    fn frame_zero_transform_key_sets_the_actual_simulation_start() -> anyhow::Result<()> {
        use crate::{project::{Project, SceneActorKind}, sequence::Pose};
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let i = project.place_scene_actor(SceneActorKind::Empty, Vec3::new(1., 3., 2.))?;
        let actor = &project.actors[i];
        assert_eq!(initial_transform(actor, None), actor.transform());
        let mut key = Pose::capture(actor);
        key.position = Vec3::new(8., 6., 4.);
        key.scale = 2.;
        let mut simulated = body(0., 0.);
        simulated.transform = initial_transform(actor, Some(&key));
        assert_eq!(sample_bodies(&[simulated], 0.)[0].w_axis.truncate(), key.position);
        let falling = sample_bodies(&[simulated], 0.5)[0];
        assert!(falling.w_axis.y < 6. && falling.w_axis.y > 3.);
        assert_eq!(falling.w_axis.x, 8.);
        assert_eq!(falling.x_axis.length(), 2.);
        assert_eq!(actor.position, Vec3::new(1., 3., 2.));
        Ok(())
    }

    #[test]
    fn falls_then_rests_on_the_ground() {
        let body = body(0.0, 4.0);
        let input = [body];
        let y = |t| sample_bodies(&input, t)[0].w_axis.y;
        assert_eq!(y(0.0), 4.0);
        assert!(y(0.5) < 4.0);
        assert_eq!(y(5.0), 0.5);
        assert_eq!(y(9.0), 0.5);
        assert_eq!(y(0.5), y(0.5)); // repeated random-access sample
    }

    #[test]
    fn elevated_landscape_catches_a_body_and_absent_landscape_uses_floor() -> anyhow::Result<()> {
        let terrain = crate::landscape::Terrain::new(crate::landscape::TerrainRecord::flat())?;
        let world = Mat4::from_scale_rotation_translation(
            Vec3::new(2., 3., 2.),
            glam::Quat::from_rotation_y(0.4),
            Vec3::new(7., 2., -8.),
        );
        let mapped = GroundTransform::new(world).unwrap();
        assert_eq!(mapped.height(&terrain, 7., -8.), Some(2.));
        assert_eq!(mapped.height(&terrain, 100_000., 100_000.), None);
        assert!(GroundTransform::new(Mat4::from_rotation_x(0.35)).is_none());

        let mut moving = body(7., 9.);
        moving.transform.w_axis.z = -8.;
        let bodies = [moving];
        let sample = |time| sample_bodies_with_ground(&bodies, time, |x, z| mapped.height(&terrain, x, z));
        assert_eq!(sample(0.)[0], moving.transform);
        assert!(sample(0.5)[0].w_axis.y < 9.);
        assert_eq!(sample(5.)[0].w_axis.y, 2.5);
        assert_eq!(sample_bodies(&bodies, 5.)[0].w_axis.y, 0.5);
        let rewind = sample(0.5);
        assert_eq!(rewind, sample(0.5));
        Ok(())
    }

    #[test]
    fn landscape_below_floor_takes_priority_but_holes_use_fallback() {
        let mut grounded = body(0., 2.);
        grounded.settings.restitution = 0.;
        let mut over_hole = grounded;
        over_hole.transform.w_axis.x = 3.;
        let mut solver = Playback::new(vec![(0, grounded), (1, over_hole)]);
        let ground = |x: f32, _| (x < 1.).then_some(-0.75);
        assert_eq!(solver.transforms(2., ground)[&0].w_axis.y, -0.25);
        assert_eq!(solver.transforms(2., ground)[&1].w_axis.y, 0.5);
        assert_eq!(solver.transforms(0., ground)[&0], grounded.transform);
        assert_eq!(solver.transforms(2., ground)[&0].w_axis.y, -0.25);
    }

    #[test]
    fn rigid_shapes_keep_legacy_defaults_serializable() {
        let old: PhysicsSettings = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(old.collider, ColliderShape::LegacyBox);
        assert!(old.valid());
        let json = serde_json::to_value(old).unwrap();
        for field in ["collider", "lock_rotation", "friction", "impact_dents"] {
            assert!(json.get(field).is_none(), "{field}");
        }
        let settings = PhysicsSettings {
            collider: ColliderShape::Capsule,
            lock_rotation: true,
            friction: 0.4,
            ..old
        };
        assert_eq!(serde_json::from_value::<PhysicsSettings>(
            serde_json::to_value(settings).unwrap()
        ).unwrap(), settings);
    }

    #[test]
    fn rigid_off_center_impact_rotates_and_replays() {
        let mut block = body(0., 4.);
        block.settings.collider = ColliderShape::Box;
        block.settings.gravity_scale = 0.;
        let mut striker = body(-2., 4.38);
        striker.bounds_min = Vec3::splat(-0.2);
        striker.bounds_max = Vec3::splat(0.2);
        striker.settings.collider = ColliderShape::Sphere;
        striker.settings.gravity_scale = 0.;
        striker.settings.linear_velocity = Vec3::X * 5.;
        let inputs = [block, striker];
        let mut live = Playback::new(vec![(0, block), (1, striker)]);
        let pose = live.transforms(1.05, |_, _| None)[&0];
        assert!((pose.x_axis.truncate() - Vec3::X).length() > 0.06);
        assert!(pose.w_axis.x > 0.1);
        for time in [8.0, 4.25, 0.1, 1.05, 4.25, 8.0] {
            let sampled = live.transforms(time, |_, _| None);
            let cold = sample_bodies(&inputs, time);
            for i in 0..2 {
                assert!(sampled[&i].abs_diff_eq(cold[i], 0.00001), "frame {time} actor {i}");
            }
        }
        block.settings.lock_rotation = true;
        assert_eq!(sample_bodies(&[block, striker], 1.05)[0].x_axis.truncate(), Vec3::X);
    }

    #[test]
    fn rigid_capsule_lands_on_landscape_below_fallback() {
        let mut avatar = body(0., 2.);
        avatar.bounds_min = Vec3::new(-0.3, 0., -0.3);
        avatar.bounds_max = Vec3::new(0.3, 1.8, 0.3);
        avatar.settings.collider = ColliderShape::Capsule;
        avatar.settings.lock_rotation = true;
        avatar.settings.restitution = 0.;
        let projected = sample_bodies_with_ground(&[avatar], 3., |_, _| Some(-0.75))[0];
        assert!((projected.w_axis.y + 0.75).abs() < 0.00001);
        assert_eq!(projected.y_axis.truncate(), Vec3::Y);
    }

    #[test]
    fn stationary_collider_blocks_linear_motion_without_moving() {
        let mut moving = body(-2.0, 2.0);
        moving.settings.gravity_scale = 0.0;
        moving.settings.linear_velocity = Vec3::X * 4.0;
        let mut wall = body(0.0, 2.0);
        wall.settings.enabled = false;
        let result = sample_bodies(&[moving, wall], 1.0);
        assert!(result[0].w_axis.x < -1.1);
        assert_eq!(result[1], wall.transform);
    }

    #[test]
    fn transfers_momentum_between_dynamic_bodies() {
        let mut first = body(-2.0, 3.0);
        first.settings.gravity_scale = 0.0;
        first.settings.restitution = 1.0;
        first.settings.linear_velocity = Vec3::X * 4.0;
        let mut second = body(0.0, 3.0);
        second.settings.gravity_scale = 0.0;
        second.settings.restitution = 1.0;
        let bodies = [first, second];
        let result = sample_bodies(&bodies, 1.0);
        assert!((result[0].w_axis.x + 1.0).abs() < 0.04);
        assert!((result[1].w_axis.x - 3.0).abs() < 0.04);
        assert_eq!(result, sample_bodies(&bodies, 1.0));
    }

    #[test]
    fn retains_authored_rotation_scale_and_subframe_continuity() {
        let mut body = body(0.0, 10.0);
        body.transform = Mat4::from_scale_rotation_translation(
            Vec3::new(1.0, 2.0, 1.0),
            glam::Quat::from_rotation_z(0.4),
            Vec3::Y * 10.0,
        );
        let result = sample_bodies(&[body], STEP * 0.5)[0];
        assert_eq!(result.x_axis, body.transform.x_axis);
        assert_eq!(result.y_axis, body.transform.y_axis);
        assert!(result.w_axis.y < 10.0);
        let complete = sample_bodies(&[body], STEP)[0];
        assert!((result.w_axis.y - (10.0 + complete.w_axis.y) * 0.5).abs() < 0.00001);
    }
}
