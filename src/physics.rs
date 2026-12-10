//! Deterministic translation-only rigid-body proxies for cinematic staging.
//!
//! Simulate at 120 Hz from authored initial transforms regardless of playback
//! direction. Bounds stay axis aligned in world space: no contact torque,
//! continuous collision detection, or triangle-mesh/heightfield collisions.

use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

const STEP_HZ: f32 = 120.0;
const STEP: f32 = 1.0 / STEP_HZ;
const MAX_TIME: f32 = 30.0;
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
    pub floor_height: f32,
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
        }
    }
}

impl PhysicsSettings {
    pub fn valid(&self) -> bool {
        (0.01..=100_000.0).contains(&self.mass)
            && (0.0..=8.0).contains(&self.gravity_scale)
            && (0.0..=1.0).contains(&self.restitution)
            && self.linear_velocity.is_finite()
            && self.linear_velocity.abs().max_element() <= 250.0
            && self.floor_height.is_finite()
            && self.floor_height.abs() <= 100_000.0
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

    fn floor_contact(&mut self) {
        if self.inverse_mass == 0.0 || self.center.y - self.half.y >= self.floor {
            return;
        }
        self.center.y = self.floor + self.half.y;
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

fn step(states: &mut [Option<State>], order: &mut [usize]) {
    for state in states.iter_mut().flatten() {
        if state.inverse_mass > 0.0 {
            state.velocity.y -= state.gravity * STEP;
            state.center += state.velocity * STEP;
            state.floor_contact();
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
        states.iter_mut().flatten().for_each(State::floor_contact);
    }
}

/// Sample world transforms at a specific sequence time in seconds. The
/// original input is never mutated, so seeking backward is deterministic.
/// Simulation is bounded to the first 30 seconds and subframes interpolate
/// two consecutive fixed steps rather than integrating a variable last step.
pub fn sample_bodies(bodies: &[Body], time: f32) -> Vec<Mat4> {
    if !time.is_finite() || time <= 0.0 || !bodies.iter().any(|body| body.settings.enabled) {
        return bodies.iter().map(|body| body.transform).collect();
    }
    let mut states: Vec<_> = bodies.iter().map(State::from_body).collect();
    let starts: Vec<_> = states.iter().map(|state| state.map(|s| s.center)).collect();
    let mut order: Vec<_> = (0..states.len()).collect();
    let frame = time.min(MAX_TIME) * STEP_HZ;
    for _ in 0..frame.floor() as usize {
        step(&mut states, &mut order);
    }
    let fraction = frame.fract();
    let next = if fraction > 0.0 {
        let mut next = states.clone();
        step(&mut next, &mut order);
        Some(next)
    } else {
        None
    };
    bodies
        .iter()
        .enumerate()
        .map(|(i, body)| {
            let mut transform = body.transform;
            if let (Some(state), Some(start)) = (states[i], starts[i]) {
                if state.inverse_mass > 0.0 {
                    let center = next
                        .as_ref()
                        .and_then(|next| next[i])
                        .map_or(state.center, |next| {
                            state.center.lerp(next.center, fraction)
                        });
                    transform.w_axis += Vec4::from((center - start, 0.0));
                }
            }
            transform
        })
        .collect()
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
