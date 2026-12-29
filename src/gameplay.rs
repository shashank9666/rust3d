//! A disposable first-person play session. It owns collision and input state;
//! it never writes to a Project or takes control of the Sequencer.
use glam::Vec3;
use rapier3d::control::KinematicCharacterController;
use rapier3d::na::Unit;
use rapier3d::prelude::*;

const STEP: f32 = 1. / 120.;
const SPEED: f32 = 4.5;
const EYE_HEIGHT: f32 = 1.6;
const HALF_HEIGHT: f32 = 0.85;
const RADIUS: f32 = 0.28;
const GRAVITY: f32 = 9.81;

pub(crate) struct PlaySession {
    spawn: crate::viewport::OrbitCamera,
    position: Vec3,
    yaw: f32,
    pitch: f32,
    velocity_y: f32,
    grounded: bool,
    accumulator: f32,
    jump_queued: bool,
    controller: KinematicCharacterController,
    capsule: Capsule,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    queries: QueryPipeline,
}

impl PlaySession {
    pub(crate) fn new(
        mut spawn: crate::viewport::OrbitCamera,
        geometry: impl IntoIterator<Item = crate::physics::Body>,
    ) -> Self {
        let eye = spawn.eye();
        spawn.distance = 1.;
        spawn.roll = 0.;
        spawn.pitch = spawn.pitch.clamp(-1.5, 1.5);
        // Keep the chosen eye position when changing the orbit radius.
        spawn.target = eye - spawn.eye() + spawn.target;
        let mut colliders = ColliderSet::new();
        colliders.insert(ColliderBuilder::halfspace(Unit::new_unchecked(Vector::y())).build());
        for body in geometry {
            if let Some(collider) = crate::physics::fixed_play_collider(&body) {
                colliders.insert(collider);
            }
        }
        let mut queries = QueryPipeline::new();
        queries.update(&colliders);
        let mut session = Self {
            spawn, position: Vec3::ZERO, yaw: 0., pitch: 0., velocity_y: 0.,
            grounded: false, accumulator: 0., jump_queued: false,
            controller: KinematicCharacterController::default(),
            capsule: Capsule::new_y(HALF_HEIGHT - RADIUS, RADIUS),
            bodies: RigidBodySet::new(), colliders, queries,
        };
        session.reset();
        session
    }

    pub(crate) fn reset(&mut self) {
        let eye = self.spawn.eye();
        self.position = Vec3::new(eye.x, (eye.y - EYE_HEIGHT).max(0.), eye.z);
        self.yaw = self.spawn.yaw;
        self.pitch = self.spawn.pitch;
        self.velocity_y = 0.;
        self.grounded = false;
        self.accumulator = 0.;
        self.jump_queued = false;
    }

    pub(crate) fn camera(&self) -> crate::viewport::OrbitCamera {
        let mut camera = crate::viewport::OrbitCamera {
            target: Vec3::ZERO, distance: 1., yaw: self.yaw, pitch: self.pitch, roll: 0.,
        };
        camera.target = self.position + Vec3::Y * EYE_HEIGHT - camera.eye();
        camera
    }

    pub(crate) fn clear_input(&mut self) {
        self.accumulator = 0.;
        self.jump_queued = false;
    }

    pub(crate) fn tick(&mut self, dt: f32, right: f32, forward: f32, look: glam::Vec2, jump: bool) {
        if look.is_finite() {
            self.yaw = (self.yaw - look.x * 0.003).rem_euclid(std::f32::consts::TAU);
            self.pitch = (self.pitch + look.y * 0.003).clamp(-1.5, 1.5);
        }
        if !dt.is_finite() { return; }
        self.jump_queued |= jump;
        self.accumulator += dt.clamp(0., STEP * 8.);
        let (sin, cos) = self.yaw.sin_cos();
        let horizontal = (Vec3::new(cos, 0., -sin) * right - Vec3::new(sin, 0., cos) * forward)
            .clamp_length_max(1.) * SPEED;
        while self.accumulator + 1e-7 >= STEP {
            self.accumulator = (self.accumulator - STEP).max(0.);
            if std::mem::take(&mut self.jump_queued) && self.grounded {
                self.velocity_y = 4.8;
                self.grounded = false;
            }
            self.velocity_y = (self.velocity_y - GRAVITY * STEP).max(-35.);
            let offset = self.position + Vec3::Y * HALF_HEIGHT;
            let motion = (horizontal + Vec3::Y * self.velocity_y) * STEP;
            let result = self.controller.move_shape(
                STEP, &self.bodies, &self.colliders, &self.queries, &self.capsule,
                &Isometry::translation(offset.x, offset.y, offset.z),
                Vector::new(motion.x, motion.y, motion.z), QueryFilter::default(), |_| {},
            );
            let moved = result.translation;
            self.position += Vec3::new(moved.x, moved.y, moved.z);
            self.grounded = result.grounded;
            if (self.grounded && self.velocity_y < 0.)
                || (self.velocity_y > 0. && moved.y < motion.y - 0.0001) {
                self.velocity_y = 0.;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::OrbitCamera;

    fn session(walls: Vec<crate::physics::Body>) -> PlaySession {
        PlaySession::new(OrbitCamera {
            target: Vec3::new(0., EYE_HEIGHT, -1.), distance: 1., yaw: 0., pitch: 0., roll: 0.,
        }, walls)
    }

    #[test]
    fn play_walk_is_frame_rate_independent_and_resets_to_spawn() {
        let (mut a, mut b) = (session(vec![]), session(vec![]));
        for _ in 0..60 { a.tick(1./60., 0., 1., glam::Vec2::ZERO, false); }
        for _ in 0..120 { b.tick(STEP, 0., 1., glam::Vec2::ZERO, false); }
        assert!(a.position.distance(b.position) < 0.0001);
        assert!((a.position.z + SPEED).abs() < 0.02, "{:?}", a.position);
        a.reset();
        assert!(a.camera().eye().distance(Vec3::Y * EYE_HEIGHT) < 0.0001);
    }

    #[test]
    fn play_walk_blocks_wall_and_jump_lands() {
        let wall = crate::physics::Body {
            transform: glam::Mat4::from_translation(Vec3::new(0., 1., -1.5)),
            bounds_min: Vec3::new(-2., -1., -0.15),
            bounds_max: Vec3::new(2., 1., 0.15),
            settings: crate::physics::PhysicsSettings::default(),
        };
        let mut play = session(vec![wall]);
        for _ in 0..90 { play.tick(STEP, 0., 1., glam::Vec2::ZERO, false); }
        assert!((-1.10..-0.90).contains(&play.position.z), "{:?}", play.position);
        assert!(play.grounded);
        play.tick(STEP, 0., 0., glam::Vec2::ZERO, true);
        for _ in 0..30 { play.tick(STEP, 0., 0., glam::Vec2::ZERO, false); }
        assert!(play.position.y > 0.6 && !play.grounded);
        for _ in 0..120 { play.tick(STEP, 0., 0., glam::Vec2::ZERO, false); }
        assert!(play.grounded && play.position.y < 0.05);
    }
}
