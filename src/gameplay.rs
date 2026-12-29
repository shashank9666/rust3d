//! A disposable first-person play session. It owns collision and input state;
//! it never writes to a Project or takes control of the Sequencer.
use glam::{Mat4, Vec3};
use rapier3d::control::KinematicCharacterController;
use rapier3d::na::{DMatrix, Quaternion, Translation3, Unit, UnitQuaternion};
use rapier3d::parry::shape::{HeightFieldCellStatus, HeightFieldFlags};
use rapier3d::prelude::*;

const STEP: f32 = 1. / 120.;
const WALK_SPEED: f32 = 4.5;
const SPRINT_SPEED: f32 = 7.5;
const GROUND_ACCELERATION: f32 = 28.;
const GROUND_BRAKING: f32 = 38.;
const AIR_ACCELERATION: f32 = 9.;
const JUMP_BUFFER_SECONDS: f32 = 0.12;
const EYE_HEIGHT: f32 = 1.6;
const HALF_HEIGHT: f32 = 0.85;
const RADIUS: f32 = 0.28;
const GRAVITY: f32 = 9.81;

/// Use the same vertices, cell diagonal and visibility as the rendered Landscape.
fn landscape_collider(terrain: &crate::landscape::Terrain, world: Mat4) -> Option<Collider> {
    crate::physics::GroundTransform::new(world)?;
    let (scale, rotation, translation) = world.to_scale_rotation_translation();
    if scale.min_element() <= 0. || !scale.is_finite() || !rotation.is_finite() {
        return None;
    }
    let grid = terrain.record.grid();
    let [width, depth] = grid.dimensions();
    let half = grid.half();
    let height = DMatrix::from_fn(depth, width, |z, x| terrain.grid_y(x, z));
    let mut shape = HeightField::new(
        height, Vector::new(half.x * 2. * scale.x, scale.y, half.y * 2. * scale.z),
    );
    for z in 0..depth - 1 {
        for x in 0..width - 1 {
            if terrain.cell_hidden(x, z) {
                shape.set_cell_status(z, x, HeightFieldCellStatus::CELL_REMOVED);
            }
        }
    }
    shape.set_flags(HeightFieldFlags::FIX_INTERNAL_EDGES);
    let pose = Isometry::from_parts(
        Translation3::new(translation.x, translation.y, translation.z),
        UnitQuaternion::new_normalize(Quaternion::new(rotation.w, rotation.x, rotation.y, rotation.z)),
    );
    Some(ColliderBuilder::new(SharedShape::new(shape)).position(pose).build())
}

pub(crate) struct PlaySession {
    spawn: crate::viewport::OrbitCamera,
    spawn_feet: Vec3,
    fall_limit: f32,
    position: Vec3,
    yaw: f32,
    pitch: f32,
    velocity_y: f32,
    planar_velocity: Vec3,
    grounded: bool,
    accumulator: f32,
    jump_buffer: f32,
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
        landscape: Option<(&crate::landscape::Terrain, Mat4)>,
    ) -> Self {
        let eye = spawn.eye();
        spawn.pitch = spawn.pitch.clamp(-1.5, 1.5);
        let mut colliders = ColliderSet::new();
        let mut spawn_feet = eye - Vec3::Y * EYE_HEIGHT;
        let mut fall_limit = spawn_feet.y.min(0.) - 30.;
        let landscape = landscape.and_then(|(terrain, world)| {
            let collider = landscape_collider(terrain, world)?;
            let min_y = collider.compute_aabb().mins.y;
            fall_limit = fall_limit.min(min_y - 30.);
            if let Some(y) = crate::physics::GroundTransform::new(world)
                .and_then(|g| g.height(terrain, eye.x, eye.z)) {
                // When the editor camera is below the ground, start the capsule
                // just above the surface instead of intersecting a collider.
                spawn_feet.y = spawn_feet.y.max(y + 0.05);
            }
            Some(collider)
        });
        if let Some(collider) = landscape {
            colliders.insert(collider);
        } else {
            spawn_feet.y = spawn_feet.y.max(0.);
            colliders.insert(ColliderBuilder::halfspace(Unit::new_unchecked(Vector::y())).build());
        }
        for body in geometry {
            if let Some(collider) = crate::physics::fixed_play_collider(&body) {
                colliders.insert(collider);
            }
        }
        let mut queries = QueryPipeline::new();
        queries.update(&colliders);
        let mut session = Self {
            spawn, spawn_feet, fall_limit, position: Vec3::ZERO, yaw: 0., pitch: 0., velocity_y: 0.,
            planar_velocity: Vec3::ZERO,
            grounded: false, accumulator: 0., jump_buffer: 0.,
            controller: KinematicCharacterController::default(),
            capsule: Capsule::new_y(HALF_HEIGHT - RADIUS, RADIUS),
            bodies: RigidBodySet::new(), colliders, queries,
        };
        session.reset();
        session
    }

    pub(crate) fn reset(&mut self) {
        self.position = self.spawn_feet;
        self.yaw = self.spawn.yaw;
        self.pitch = self.spawn.pitch;
        self.velocity_y = 0.;
        self.grounded = false;
        self.accumulator = 0.;
        self.jump_buffer = 0.;
        self.planar_velocity = Vec3::ZERO;
    }

    pub(crate) fn feet(&self) -> Vec3 { self.position }

    pub(crate) fn camera(&self) -> crate::viewport::OrbitCamera {
        let mut camera = crate::viewport::OrbitCamera {
            target: Vec3::ZERO, distance: 1., yaw: self.yaw, pitch: self.pitch, roll: 0.,
        };
        camera.target = self.position + Vec3::Y * EYE_HEIGHT - camera.eye();
        camera
    }

    pub(crate) fn clear_input(&mut self) {
        self.accumulator = 0.;
        self.jump_buffer = 0.;
        self.planar_velocity = Vec3::ZERO;
    }

    pub(crate) fn tick(&mut self, dt: f32, right: f32, forward: f32, look: glam::Vec2, jump: bool, sprint: bool) {
        if look.is_finite() {
            self.yaw = (self.yaw - look.x * 0.003).rem_euclid(std::f32::consts::TAU);
            self.pitch = (self.pitch + look.y * 0.003).clamp(-1.5, 1.5);
        }
        if !dt.is_finite() { return; }
        if jump { self.jump_buffer = JUMP_BUFFER_SECONDS; }
        self.accumulator += dt.clamp(0., STEP * 8.);
        let (sin, cos) = self.yaw.sin_cos();
        let direction = (Vec3::new(cos, 0., -sin) * right - Vec3::new(sin, 0., cos) * forward)
            .clamp_length_max(1.);
        // Sprint never increases backwards/sideways-only speed or grants an
        // instant midair boost. Normalize diagonal input at both speeds.
        let speed = if sprint && forward > 0. { SPRINT_SPEED } else { WALK_SPEED };
        let desired = direction * speed;
        while self.accumulator + 1e-7 >= STEP {
            self.accumulator = (self.accumulator - STEP).max(0.);
            let acceleration = if self.grounded {
                if desired == Vec3::ZERO { GROUND_BRAKING } else { GROUND_ACCELERATION }
            } else {
                AIR_ACCELERATION
            };
            let air_speed = self.planar_velocity.length().max(WALK_SPEED).min(speed);
            let target = if self.grounded { desired } else { direction * air_speed };
            self.planar_velocity += (target - self.planar_velocity).clamp_length_max(acceleration * STEP);
            if self.jump_buffer > 0. && self.grounded {
                self.jump_buffer = 0.;
                self.velocity_y = 4.8;
                self.grounded = false;
            } else {
                self.jump_buffer = (self.jump_buffer - STEP).max(0.);
            }
            self.velocity_y = (self.velocity_y - GRAVITY * STEP).max(-35.);
            let offset = self.position + Vec3::Y * HALF_HEIGHT;
            let motion = (self.planar_velocity + Vec3::Y * self.velocity_y) * STEP;
            let mut planar_velocity = self.planar_velocity;
            let mut hit_ceiling = false;
            let result = self.controller.move_shape(
                STEP, &self.bodies, &self.colliders, &self.queries, &self.capsule,
                &Isometry::translation(offset.x, offset.y, offset.z),
                Vector::new(motion.x, motion.y, motion.z), QueryFilter::default(), |collision| {
                    let normal = collision.hit.normal1;
                    hit_ceiling |= normal.y < -0.15;
                    if normal.y.abs() < 0.70 {
                        let flat = Vec3::new(normal.x, 0., normal.z).normalize_or_zero();
                        planar_velocity -= flat * planar_velocity.dot(flat).min(0.);
                    }
                },
            );
            self.planar_velocity = planar_velocity;
            let moved = result.translation;
            self.position += Vec3::new(moved.x, moved.y, moved.z);
            if self.position.y < self.fall_limit {
                self.reset();
                break;
            }
            self.grounded = result.grounded;
            if (self.grounded && self.velocity_y < 0.)
                || (self.velocity_y > 0. && hit_ceiling) {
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
        }, walls, None)
    }

    #[test]
    fn play_walk_is_frame_rate_independent_and_resets_to_spawn() {
        let (mut a, mut b) = (session(vec![]), session(vec![]));
        for _ in 0..60 { a.tick(1./60., 0., 1., glam::Vec2::ZERO, false, false); }
        for _ in 0..120 { b.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false); }
        assert!(a.position.distance(b.position) < 0.0001);
        assert!((-WALK_SPEED..-4.0).contains(&a.position.z), "{:?}", a.position);
        a.reset();
        assert!(a.camera().eye().distance(Vec3::Y * EYE_HEIGHT) < 0.0001);
    }

    #[test]
    fn sprint_accelerates_brakes_and_does_not_boost_diagonal_input() {
        let (mut walk, mut sprint, mut diagonal) = (session(vec![]), session(vec![]), session(vec![]));
        sprint.tick(STEP, 0., 1., glam::Vec2::ZERO, false, true);
        assert!(sprint.planar_velocity.length() < 0.25, "sprint must not snap to speed");
        for _ in 0..120 {
            walk.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false);
            sprint.tick(STEP, 0., 1., glam::Vec2::ZERO, false, true);
            diagonal.tick(STEP, 1., 1., glam::Vec2::ZERO, false, true);
        }
        assert!((sprint.planar_velocity.length() - SPRINT_SPEED).abs() < 0.01);
        assert!(sprint.position.z < walk.position.z - 2.0);
        assert!(diagonal.planar_velocity.length() <= SPRINT_SPEED + 1e-5);
        let before = sprint.planar_velocity.length();
        sprint.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false);
        assert!(sprint.planar_velocity.length() < before && sprint.planar_velocity.length() > 6.);
        for _ in 0..30 { sprint.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false); }
        assert_eq!(sprint.planar_velocity, Vec3::ZERO);
    }

    #[test]
    fn a_jump_pressed_just_before_landing_is_buffered() {
        let mut player = session(vec![]);
        player.position.y = 0.12;
        player.velocity_y = -2.;
        player.tick(STEP, 0., 0., glam::Vec2::ZERO, true, false);
        for _ in 0..18 { player.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false); }
        assert!(player.position.y > 0.28 && player.velocity_y > 0.);
        player.clear_input();
        assert_eq!(player.jump_buffer, 0.);
        assert_eq!(player.planar_velocity, Vec3::ZERO);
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
        for _ in 0..90 { play.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false); }
        assert!((-1.10..-0.90).contains(&play.position.z), "{:?}", play.position);
        assert!(play.grounded);
        play.tick(STEP, 0., 0., glam::Vec2::ZERO, true, false);
        for _ in 0..30 { play.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false); }
        assert!(play.position.y > 0.6 && !play.grounded);
        for _ in 0..120 { play.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false); }
        assert!(play.grounded && play.position.y < 0.05);
    }
}

#[cfg(test)]
mod landscape_tests {
    use super::*;
    use crate::{landscape::Terrain, viewport::OrbitCamera};

    fn fixture(hole: bool) -> Terrain {
        let mut edits = serde_json::Map::new();
        for z in 0..3 {
            for x in 0..5 {
                let height = x * 20 + z * 11 + (x * z % 3) * 8;
                edits.insert((z * 5 + x).to_string(), serde_json::json!({
                    "offset_cm": height, "hidden": hole && x == 2 && z == 1
                }));
            }
        }
        Terrain::new(serde_json::from_value(serde_json::json!({
            "flat":true, "grid":{"width":5,"depth":3,"spacing_m":[2.,3.]},"edits":edits
        })).unwrap()).unwrap()
    }

    fn view_at(eye: Vec3) -> OrbitCamera {
        OrbitCamera { target: eye - Vec3::Z, distance: 1., yaw: 0., pitch: 0., roll: 0. }
    }

    #[test]
    fn play_landscape_matches_authored_triangles_and_open_holes() {
        let terrain = fixture(true);
        let world = Mat4::from_scale_rotation_translation(
            Vec3::new(1.25, 1.4, 0.8), glam::Quat::from_rotation_y(0.57), Vec3::new(8., -5., -3.),
        );
        let ground = crate::physics::GroundTransform::new(world).unwrap();
        let play = PlaySession::new(view_at(Vec3::new(8., 1., -3.)), [], Some((&terrain, world)));
        assert_eq!(play.colliders.len(), 1, "no hidden Y=0 plane");
        for p in [Vec3::new(0.25, 0., -1.75), Vec3::new(1.75, 0., -0.45),
                  Vec3::new(-3.45, 0., 1.65), Vec3::new(1., 0., 1.5)] {
            let w = world.transform_point3(p);
            let ray = Ray::new(Point::new(w.x, 5., w.z), -Vector::y());
            let physics = play.queries.cast_ray(&play.bodies, &play.colliders, &ray, 100., true,
                QueryFilter::default()).map(|(_, t)| 5. - t);
            match ground.height(&terrain, w.x, w.z) {
                Some(expected) => assert!((physics.unwrap() - expected).abs() < 0.002),
                None => assert!(physics.is_none(), "a sculpt hole must not have a floor"),
            }
        }
    }

    #[test]
    fn play_walk_follows_a_valley_and_respawns_below_the_level() {
        let terrain = fixture(false);
        let world = Mat4::from_translation(Vec3::new(0., -4., 0.));
        let ground = crate::physics::GroundTransform::new(world).unwrap();
        let origin = Vec3::new(-2.5, -2.4, -0.5);
        let mut play = PlaySession::new(view_at(origin), [], Some((&terrain, world)));
        for _ in 0..120 { play.tick(STEP, 1., 0., glam::Vec2::ZERO, false, false); }
        let h = ground.height(&terrain, play.position.x, play.position.z).unwrap();
        assert!(play.position.x > 0.8 && play.position.y < -3., "{:?}", play.position);
        assert!((play.position.y - h).abs() < 0.12, "feet: {:?}, height: {h}", play.position);
        play.position.y = play.fall_limit - 1.;
        play.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false);
        assert_eq!(play.position, play.spawn_feet);
        assert_eq!(play.velocity_y, 0.);
    }
}
