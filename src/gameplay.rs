//! A disposable first-person play session. It owns collision and input state;
//! it never writes to a Project or takes control of the Sequencer.
use glam::{Mat4, Vec3};
use rapier3d::control::KinematicCharacterController;
use rapier3d::na::{DMatrix, Quaternion, Translation3, Unit, UnitQuaternion};
use rapier3d::parry::shape::{HeightFieldCellStatus, HeightFieldFlags};
use rapier3d::prelude::*;

const STEP: f32 = 1. / 120.;

/// Movement, mission timers and noise must consume the same frame budget.
/// At 10 FPS this permits twelve physics steps; longer stalls stay bounded.
pub(crate) fn simulation_dt(dt: f32) -> f32 {
    if dt.is_finite() { dt.clamp(0., 0.1) } else { 0. }
}

const WALK_SPEED: f32 = 4.5;
const SPRINT_SPEED: f32 = 7.5;
const GROUND_ACCELERATION: f32 = 28.;
const GROUND_BRAKING: f32 = 38.;
const AIR_ACCELERATION: f32 = 9.;
const JUMP_BUFFER_SECONDS: f32 = 0.12;
const EYE_HEIGHT: f32 = 1.6;
const HALF_HEIGHT: f32 = 0.85;
const RADIUS: f32 = 0.28;
// Explicitly preserve Rapier's 1% separation for the 1.7 m capsule.
const SKIN: f32 = 2. * HALF_HEIGHT * 0.01;
const CURB_LIMIT: f32 = 0.19;
// A 15 cm lip hits the rounded bottom at about 60 degrees. Never
// relax the normal limit for a vertical face or the side of a ramp.
const LIP_ANGLE: f32 = 70_f32.to_radians();
const GRAVITY: f32 = 9.81;

pub(crate) fn valid_pace(walk_mps: f32, sprint_mps: f32) -> bool {
    (0.5..=6.).contains(&walk_mps) && (walk_mps..=12.).contains(&sprint_mps)
}

/// A distance-driven, presentation-only gait. No acceleration, angular sway,
/// or movement is fed back to the collision capsule.
#[derive(Default)]
struct CameraSway {
    enabled: bool,
    phase: f32,
    weight: f32,
    run_mix: f32,
    previous: glam::Vec2,
    current: glam::Vec2,
}

impl CameraSway {
    fn reset(&mut self) {
        *self = Self { enabled: self.enabled, ..Self::default() };
    }

    fn advance(&mut self, speed: f32) -> bool {
        self.previous = self.current;
        let mut contact = false;
        // At a 1.65 m/s walk, an 82 cm step gives about 2.0 contacts/s.
        // At a 4 m/s run, stretch to 1.25 m (3.2 contacts/s). Cap high-speed
        // cadence so old fast navigation presets don't produce a buzzing view.
        let run = ((speed - 1.65) / (4. - 1.65)).clamp(0., 1.);
        let target = if speed > 0.08 { (speed / 1.65).min(1.) } else { 0. };
        let response = if target > self.weight { 12. } else { 22. };
        self.weight += (target - self.weight) * (1. - (-response * STEP).exp());
        if target > 0. {
            self.run_mix += (run - self.run_mix) * (1. - (-12. * STEP).exp());
            let step_length = 0.82 + (1.25 - 0.82) * run;
            let contacts = (speed / step_length).min(3.6);
            // Full cycle = same foot to same foot, two vertical impulses.
            let next = self.phase + std::f32::consts::PI * contacts * STEP;
            contact = (next / std::f32::consts::PI).floor()
                > (self.phase / std::f32::consts::PI).floor();
            self.phase = next.rem_euclid(std::f32::consts::TAU);
        } else if self.weight < 0.001 {
            self.phase = 0.;
            self.weight = 0.;
            self.run_mix = 0.;
        }
        if self.enabled {
            self.current = glam::Vec2::new(
                self.phase.sin() * (0.009 + 0.005 * self.run_mix),
                -(2. * self.phase).cos() * (0.014 + 0.010 * self.run_mix),
            ) * self.weight;
        }
        contact
    }
}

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

const PLAY_TRIANGLES: usize = 250_000;

pub(crate) fn can_walk_mesh(mesh: &crate::mesh::Mesh) -> bool {
    let count = mesh.vertices.len();
    !mesh.reference_grid && mesh.rig.is_none() && count % 3 == 0
        && (3..=PLAY_TRIANGLES * 3).contains(&count)
}

fn static_triangles(mesh: &crate::mesh::Mesh, world: Mat4) -> anyhow::Result<Collider> {
    anyhow::ensure!(can_walk_mesh(mesh), "expected an unskinned mesh up to {PLAY_TRIANGLES} triangles");
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    let mut indices = Vec::with_capacity(mesh.vertices.len() / 3);
    for face in mesh.vertices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|k| world.transform_point3(Vec3::from_array(face[k].position)));
        anyhow::ensure!([a,b,c].iter().all(|p| p.is_finite() && p.abs().max_element() <= 1e6),
            "invalid collision coordinates");
        if (b - a).cross(c - a).length_squared() <= 1e-16 { continue; }
        let start = vertices.len() as u32;
        vertices.extend([a, b, c].map(|p| Point::new(p.x, p.y, p.z)));
        indices.push([start, start + 1, start + 2]);
    }
    anyhow::ensure!(!indices.is_empty(), "no valid collision triangles");
    Ok(ColliderBuilder::trimesh_with_flags(vertices, indices,
        rapier3d::parry::shape::TriMeshFlags::MERGE_DUPLICATE_VERTICES).build())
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
    walk_mps: f32,
    sprint_mps: f32,
    ground_speed: f32,
    step_contact: Option<f32>,
    sway: CameraSway,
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
            walk_mps: WALK_SPEED, sprint_mps: SPRINT_SPEED, ground_speed: 0., step_contact: None,
            sway: CameraSway::default(),
            grounded: false, accumulator: 0., jump_buffer: 0.,
            controller: KinematicCharacterController {
                offset: rapier3d::control::CharacterLength::Absolute(SKIN),
                ..Default::default()
            },
            capsule: Capsule::new_y(HALF_HEIGHT - RADIUS, RADIUS),
            bodies: RigidBodySet::new(), colliders, queries,
        };
        session.reset();
        session
    }

    // One spatial-index update at level start. Errors discard the new session
    // instead of silently filling a doorway with a box or removing a wall.
    pub(crate) fn add_static_meshes<'a>(&mut self, meshes: impl IntoIterator<
        Item = (&'a str, &'a crate::mesh::Mesh, Mat4)>,
    ) -> anyhow::Result<()> {
        use anyhow::Context;
        let mut left = PLAY_TRIANGLES;
        for (name, mesh, world) in meshes {
            let count = mesh.vertices.len() / 3;
            anyhow::ensure!(count <= left, "{name}: Play Test exceeds {PLAY_TRIANGLES} mesh triangles; use a simpler collider");
            left -= count;
            let collider = static_triangles(mesh, world).with_context(|| format!("Collider for {name}"))?;
            self.colliders.insert(collider);
        }
        if left != PLAY_TRIANGLES { self.queries.update(&self.colliders); }
        Ok(())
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
        self.ground_speed = 0.;
        self.step_contact = None;
        self.sway.reset();
    }

    pub(crate) fn set_pace(&mut self, walk_mps: f32, sprint_mps: f32) -> bool {
        if !valid_pace(walk_mps, sprint_mps) { return false; }
        self.walk_mps = walk_mps;
        self.sprint_mps = sprint_mps;
        true
    }

    pub(crate) fn set_camera_sway(&mut self, enabled: bool) {
        if self.sway.enabled != enabled {
            self.sway.enabled = enabled;
            self.sway.previous = glam::Vec2::ZERO;
            self.sway.current = glam::Vec2::ZERO;
        }
    }

    pub(crate) fn ground_speed(&self) -> f32 { self.ground_speed }

    /// At most one contact per bounded simulation update. Render frequency
    /// and the accessibility camera toggle cannot create or duplicate it.
    pub(crate) fn take_step_contact(&mut self) -> Option<f32> {
        self.step_contact.take()
    }

    pub(crate) fn feet(&self) -> Vec3 { self.position }

    /// Sweep the camera centre with a small safety margin, not the full
    /// player capsule. Check once on entry, after play meshes are installed.
    pub(crate) fn camera_segment_clear(&self, start: Vec3, end: Vec3) -> bool {
        use rapier3d::parry::query::ShapeCastOptions;
        if !start.is_finite() || !end.is_finite() { return false; }
        let delta = end - start;
        let pose = Isometry::translation(start.x, start.y, start.z);
        let probe = Ball::new(0.08);
        if delta.length_squared() < 1e-12 {
            return self.queries.intersection_with_shape(&self.bodies, &self.colliders,
                &pose, &probe, QueryFilter::default()).is_none();
        }
        self.queries.cast_shape(&self.bodies, &self.colliders, &pose,
            &Vector::new(delta.x, delta.y, delta.z), &probe,
            ShapeCastOptions::with_max_time_of_impact(1.), QueryFilter::default()).is_none()
    }

    /// Query the same static collision world as movement, from the stable
    /// (unbobbed) player eye. The authored target must be in free space.
    pub(crate) fn can_focus(&self, target: Vec3) -> bool {
        let eye = self.position + Vec3::Y * EYE_HEIGHT;
        let delta = target - eye;
        let distance = delta.length();
        if !distance.is_finite() { return false; }
        // At the exact marker there is no meaningful aim direction.
        if distance <= 0.001 { return true; }
        let direction = delta / distance;
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let forward = -Vec3::new(sy * cp, sp, cy * cp);
        // 30 degree cone around the center of the view.
        if direction.dot(forward) < 0.8660254 { return false; }
        let ray = Ray::new(Point::new(eye.x, eye.y, eye.z),
            Vector::new(direction.x, direction.y, direction.z));
        self.queries.cast_ray(&self.bodies, &self.colliders, &ray, distance,
            true, QueryFilter::default()).is_none()
    }

    pub(crate) fn camera(&self) -> crate::viewport::OrbitCamera {
        let mut camera = crate::viewport::OrbitCamera {
            target: Vec3::ZERO, distance: 1., yaw: self.yaw, pitch: self.pitch, roll: 0.,
        };
        let sway = if self.sway.enabled {
            // Interpolate the smooth offset only. The camera's base position
            // and aim continue to follow the live collision/aim state.
            let alpha = (self.accumulator / STEP).clamp(0., 1.);
            let offset = self.sway.previous.lerp(self.sway.current, alpha);
            let (sin, cos) = self.yaw.sin_cos();
            Vec3::new(cos, 0., -sin) * offset.x + Vec3::Y * offset.y
        } else {
            Vec3::ZERO
        };
        camera.target = self.position + Vec3::Y * EYE_HEIGHT + sway - camera.eye();
        camera
    }

    pub(crate) fn clear_input(&mut self) {
        self.accumulator = 0.;
        self.jump_buffer = 0.;
        self.planar_velocity = Vec3::ZERO;
        self.ground_speed = 0.;
        self.step_contact = None;
        self.sway.reset();
    }

    // On a square curb the *capsule* hits a rounded contact normal before
    // reaching the flat tread. A normal alone cannot distinguish that edge
    // from a steep hillside. Only retry the sweep for a low, level box top.
    fn low_tread(&self, handle: ColliderHandle) -> bool {
        let collider = &self.colliders[handle];
        let Some(shape) = collider.shape().as_cuboid() else { return false; };
        let up = collider.rotation().inverse_transform_vector(&Vector::y());
        let half = shape.half_extents;
        let top = collider.translation().y + half.y;
        let rise = top - (self.position.y - SKIN);
        up.y.abs() > 0.999999 && half.x.min(half.z) >= 0.10
            && (0.0..=CURB_LIMIT).contains(&rise)
    }

    pub(crate) fn tick(&mut self, dt: f32, right: f32, forward: f32, look: glam::Vec2, jump: bool, sprint: bool) {
        self.step_contact = None;
        if look.is_finite() {
            self.yaw = (self.yaw - look.x * 0.003).rem_euclid(std::f32::consts::TAU);
            self.pitch = (self.pitch + look.y * 0.003).clamp(-1.5, 1.5);
        }
        if !dt.is_finite() { return; }
        if jump { self.jump_buffer = JUMP_BUFFER_SECONDS; }
        self.accumulator += simulation_dt(dt);
        let (sin, cos) = self.yaw.sin_cos();
        let direction = (Vec3::new(cos, 0., -sin) * right - Vec3::new(sin, 0., cos) * forward)
            .clamp_length_max(1.);
        // Sprint never increases backwards/sideways-only speed or grants an
        // instant midair boost. Normalize diagonal input at both speeds.
        let speed = if sprint && forward > 0. { self.sprint_mps } else { self.walk_mps };
        let desired = direction * speed;
        while self.accumulator + 1e-7 >= STEP {
            self.accumulator = (self.accumulator - STEP).max(0.);
            let acceleration = if self.grounded {
                if desired == Vec3::ZERO { GROUND_BRAKING } else { GROUND_ACCELERATION }
            } else {
                AIR_ACCELERATION
            };
            let air_speed = self.planar_velocity.length().max(self.walk_mps).min(speed);
            let target = if self.grounded { desired } else { direction * air_speed };
            self.planar_velocity += (target - self.planar_velocity).clamp_length_max(acceleration * STEP);
            if self.jump_buffer > 0. && self.grounded {
                self.jump_buffer = 0.;
                self.velocity_y = 4.8;
                self.grounded = false;
            } else {
                self.jump_buffer = (self.jump_buffer - STEP).max(0.);
            }
            let was_grounded = self.grounded;
            self.velocity_y = (self.velocity_y - GRAVITY * STEP).max(-35.);
            let offset = self.position + Vec3::Y * HALF_HEIGHT;
            let motion = (self.planar_velocity + Vec3::Y * self.velocity_y) * STEP;
            let mut planar_velocity = self.planar_velocity;
            let mut hit_ceiling = false;
            let min_up = self.controller.max_slope_climb_angle.cos();
            let lip_up = LIP_ANGLE.cos();
            let mut edge = None;
            let mut stop = None;
            let pose = Isometry::translation(offset.x, offset.y, offset.z);
            let desired_motion = Vector::new(motion.x, motion.y, motion.z);
            let mut result = self.controller.move_shape(
                STEP, &self.bodies, &self.colliders, &self.queries, &self.capsule,
                &pose, desired_motion, QueryFilter::default(), |collision| {
                    let normal = collision.hit.normal1;
                    hit_ceiling |= normal.y < -0.15;
                    if was_grounded && (lip_up..min_up).contains(&normal.y) {
                        edge = Some(collision.handle);
                    }
                    if normal.y.abs() < min_up {
                        let flat = Vec3::new(normal.x, 0., normal.z).normalize_or_zero();
                        let into = planar_velocity.dot(flat).min(0.);
                        planar_velocity -= flat * into;
                        if was_grounded && into < 0. && planar_velocity.length_squared() < 0.0001 {
                            stop.get_or_insert(collision.translation_applied);
                        }
                    }
                },
            );
            // Iterative collision nudges can slowly lift a capsule pushing
            // straight into a steep face. Keep travel up to contact, without
            // taking away wall slides, falling or the jump impulse.
            if let Some(at_wall) = stop {
                if result.translation.y > at_wall.y && result.grounded {
                    result.translation = at_wall;
                }
            }
            if let Some(handle) = edge.filter(|&h| self.low_tread(h)) {
                // Follow the rounded foot over the lip for one fixed tick,
                // rather than teleporting up. Sweep the full capsule and
                // discard this retry if it would climb any other surface.
                let climb = KinematicCharacterController {
                    max_slope_climb_angle: LIP_ANGLE,
                    min_slope_slide_angle: LIP_ANGLE,
                    ..self.controller
                };
                let mut blocked = false;
                let retry = climb.move_shape(
                    STEP, &self.bodies, &self.colliders, &self.queries, &self.capsule,
                    &pose, desired_motion, QueryFilter::default(), |collision| {
                        let y = collision.hit.normal1.y;
                        blocked |= y < lip_up || (collision.handle != handle && y < min_up);
                    },
                );
                if !blocked && retry.grounded && retry.translation.y >= result.translation.y {
                    result = retry;
                    planar_velocity = self.planar_velocity;
                }
            }
            self.planar_velocity = planar_velocity;
            let moved = result.translation;
            self.position += Vec3::new(moved.x, moved.y, moved.z);
            if self.position.y < self.fall_limit {
                self.reset();
                break;
            }
            self.grounded = result.grounded;
            // Use the solved horizontal displacement, not requested or
            // pre-collision velocity. A wall stops cadence and footstep noise.
            self.ground_speed = if was_grounded && self.grounded {
                moved.x.hypot(moved.z) / STEP
            } else {
                0.
            };
            if self.sway.advance(self.ground_speed) { self.step_contact = Some(self.ground_speed); }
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

    fn authored_session(walls: Vec<crate::physics::Body>) -> PlaySession {
        let mut player = session(walls);
        assert!(player.set_pace(1.65, 4.));
        player.set_camera_sway(true);
        player
    }

    fn obstacle(height: f32, degrees: f32) -> crate::physics::Body {
        crate::physics::Body {
            transform: Mat4::from_rotation_translation(
                glam::Quat::from_rotation_x(degrees.to_radians()), Vec3::new(0., height, -1.)),
            bounds_min: Vec3::new(-2., -0.4, -8.),
            bounds_max: Vec3::new(2., 0., 0.),
            settings: crate::physics::PhysicsSettings {
                collider: crate::physics::ColliderShape::Box, ..Default::default()
            },
        }
    }

    #[test]
    fn static_triangle_uses_world_transform_for_walk_and_focus() {
        use crate::mesh::{Mesh, Vertex};
        let mut mesh = Mesh::default();
        // A single transformed triangle, not a closed volume.
        for position in [[-1., -1., 0.], [1., -1., 0.], [0., 2., 0.]] {
            mesh.vertices.push(Vertex { position, normal: [0., 0., 1.], color: [1.; 3] });
        }
        let pose = Mat4::from_scale_rotation_translation(
            Vec3::new(-3., 2., 1.), glam::Quat::IDENTITY, Vec3::new(0., 1., -2.));
        let mut player = session(vec![]);
        let behind = Vec3::new(0., EYE_HEIGHT, -4.);
        assert!(player.can_focus(behind));
        player.add_static_meshes([("wall", &mesh, pose)]).unwrap();
        assert!(!player.can_focus(behind));
        for _ in 0..20 { player.tick(0.1, 0., 1., glam::Vec2::ZERO, false, true); }
        assert!((-1.75..-1.65).contains(&player.feet().z));
        assert!(static_triangles(&mesh, Mat4::ZERO).is_err());
        assert!(static_triangles(&mesh, Mat4::from_translation(Vec3::NAN)).is_err());
        mesh.vertices.pop();
        assert!(!can_walk_mesh(&mesh));
    }

    #[test]
    fn walkable_curbs_and_slopes_keep_contact_without_jumps() {
        for (height, angle) in [(0.15, 0.), (0., 25.)] {
            let make = || authored_session(vec![obstacle(height, angle)]);
            let mut player = make();
            let mut slow = make();
            let mut peak = 0f32;
            for tick in 0..216 {
                let before = player.feet();
                player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false);
                if tick > 15 {
                    assert!(player.grounded, "lost ground at {tick}: {:?}", player.feet());
                    let rise = player.feet().y - before.y;
                    assert!(rise >= -0.001, "dip at {tick}: {rise}");
                    peak = peak.max(rise);
                }
                if tick == 209 {
                    eprintln!("1.75s rise={height} angle={angle} feet={:?}", player.feet());
                }
                if tick % 12 == 11 {
                    slow.tick(0.1, 0., 1., glam::Vec2::ZERO, false, false);
                    assert!(slow.feet().distance(player.feet()) < 0.0001);
                }
            }
            let feet = player.feet();
            eprintln!("height={height} slope={angle} feet={feet:?} peak={peak}");
            assert!(feet.z < -2.0 && peak < 0.02);
            let expected = height + (-feet.z - 1.) * angle.to_radians().tan();
            assert!((feet.y - expected).abs() < 0.06);
        }
    }

    #[test]
    fn high_barrier_and_steep_incline_stay_blocked() {
        for (height, angle) in [(0.22, 0.), (0.4, 0.), (0., 55.)] {
            let mut player = authored_session(vec![obstacle(height, angle)]);
            let mut max_y = 0f32;
            let mut min_y = f32::MAX;
            for tick in 0..240 {
                player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, true);
                if tick > 90 {
                    max_y = max_y.max(player.feet().y);
                    min_y = min_y.min(player.feet().y);
                    assert!(player.take_step_contact().is_none());
                }
            }
            eprintln!("blocked height={height} slope={angle} feet={:?} range={}", player.feet(), max_y-min_y);
            assert!(player.feet().z > -1. && max_y < 0.04 && max_y - min_y < 0.002);
        }
    }

    #[test]
    fn successive_steps_require_headroom_and_preserve_wall_sliding() {
        let mut stairs = vec![];
        for i in 0..3 {
            let mut step = obstacle(0.15 * (i + 1) as f32, 0.);
            step.transform.w_axis.z -= 0.4 * i as f32;
            stairs.push(step);
        }
        let mut player = authored_session(stairs.clone());
        for _ in 0..240 {
            player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false);
            assert!(player.grounded);
        }
        let feet = player.feet();
        assert!(feet.z < -2. && (feet.y - 0.45).abs() < 0.025, "{feet:?}");

        // Enough space to walk underneath, but not to climb the curb.
        let mut roof = obstacle(2.2, 0.);
        roof.transform.w_axis.z = 0.5;
        stairs.push(roof);
        let mut confined = authored_session(stairs);
        for _ in 0..180 {
            confined.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false);
            assert!(confined.feet().y + 2. * HALF_HEIGHT <= 1.8);
        }
        assert!(confined.feet().z > -1.);

        let mut slide = authored_session(vec![obstacle(0.4, 0.)]);
        for _ in 0..120 {
            slide.tick(STEP, 0.65, 1., glam::Vec2::ZERO, false, false);
        }
        assert!(slide.feet().x > 0.8 && slide.feet().z > -0.75);
    }

    fn eye_offset(player: &PlaySession) -> Vec3 {
        player.camera().eye() - (player.feet() + Vec3::Y * EYE_HEIGHT)
    }

    #[test]
    fn authored_pace_and_sway_follow_measured_contact_cadence() {
        for (sprint, expected_speed, expected_contacts) in [(false, 1.65, 2.), (true, 4., 3.2)] {
            let mut player = authored_session(vec![]);
            assert!(!player.set_pace(f32::NAN, 4.));
            assert!(!player.set_pace(1.65, 1.));
            assert!(!player.set_pace(0.49, 12.));
            assert!(!player.set_pace(6., 12.01));
            for _ in 0..120 { player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, sprint); }
            let mut phase_delta = 0.;
            let mut max_bob = 0_f32;
            let start = player.feet();
            for _ in 0..120 {
                let phase = player.sway.phase;
                player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, sprint);
                phase_delta += (player.sway.phase - phase).rem_euclid(std::f32::consts::TAU);
                max_bob = max_bob.max(eye_offset(&player).length());
            }
            assert!((player.ground_speed() - expected_speed).abs() < 0.02);
            assert!((player.feet().distance(start) - expected_speed).abs() < 0.02);
            assert!((phase_delta / std::f32::consts::PI - expected_contacts).abs() < 0.06);
            assert!((0.012..=0.03).contains(&max_bob), "max sway: {max_bob}");
            player.set_camera_sway(false);
            assert!(eye_offset(&player).length() < 0.0001);
            assert!((player.ground_speed() - expected_speed).abs() < 0.02);
        }
        assert!(valid_pace(1.65, 1.65));
    }

    #[test]
    fn sway_settles_on_stop_wall_or_jump_and_focus_loss_clears_immediately() {
        let wall = crate::physics::Body {
            transform: Mat4::from_translation(Vec3::new(0., 1., -1.5)),
            bounds_min: Vec3::new(-2., -1., -0.15),
            bounds_max: Vec3::new(2., 1., 0.15),
            settings: crate::physics::PhysicsSettings::default(),
        };
        let mut blocked = authored_session(vec![wall]);
        for _ in 0..240 { blocked.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false); }
        assert!((-1.10..-0.90).contains(&blocked.feet().z), "feet: {:?}", blocked.feet());
        assert!(blocked.ground_speed() < 0.08);
        assert!(eye_offset(&blocked).length() < 0.0001);

        let mut player = authored_session(vec![]);
        for _ in 0..120 { player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false); }
        assert!(eye_offset(&player).length() > 0.003);
        player.tick(STEP, 0., 1., glam::Vec2::ZERO, true, false);
        assert!(!player.grounded && player.ground_speed() == 0.);
        for _ in 0..50 { player.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false); }
        assert!(!player.grounded && eye_offset(&player).length() < 0.0001);
        for _ in 0..180 { player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false); }
        assert!(player.ground_speed() > 1.5 && eye_offset(&player).length() > 0.003);
        player.clear_input();
        assert_eq!(player.ground_speed(), 0.);
        assert!(eye_offset(&player).length() < 0.0001);
        for _ in 0..60 { player.tick(STEP, 0., 1., glam::Vec2::ZERO, false, false); }
        for _ in 0..75 { player.tick(STEP, 0., 0., glam::Vec2::ZERO, false, false); }
        assert!(player.ground_speed() < 0.001 && eye_offset(&player).length() < 0.0001);
        player.reset();
        assert!(player.feet().distance(Vec3::ZERO) < 0.0001);
        assert!(player.sway.enabled && eye_offset(&player).length() < 0.0001);
    }

    #[test]
    fn authored_sway_is_fixed_step_and_preserves_aim_and_capsule_motion() {
        let (mut a, mut b, mut stable) =
            (authored_session(vec![]), authored_session(vec![]), authored_session(vec![]));
        stable.set_camera_sway(false);
        let look = glam::Vec2::new(91., -25.);
        a.tick(0., 0., 0., look, false, false);
        b.tick(0., 0., 0., look, false, false);
        stable.tick(0., 0., 0., look, false, false);
        for _ in 0..60 {
            a.tick(STEP * 2., 0.5, 1., glam::Vec2::ZERO, false, false);
            stable.tick(STEP * 2., 0.5, 1., glam::Vec2::ZERO, false, false);
        }
        for _ in 0..120 { b.tick(STEP, 0.5, 1., glam::Vec2::ZERO, false, false); }
        assert!(a.camera().eye().distance(b.camera().eye()) < 0.0001);
        assert_eq!(a.feet(), stable.feet());
        assert_eq!((a.camera().yaw, a.camera().pitch, a.camera().roll),
                   (stable.camera().yaw, stable.camera().pitch, stable.camera().roll));
        let before = a.camera().eye();
        a.tick(STEP * 0.5, 0.5, 1., glam::Vec2::ZERO, false, false);
        assert_eq!(a.feet(), stable.feet());
        let interpolated_change = before.distance(a.camera().eye());
        assert!((0.00001..0.003).contains(&interpolated_change),
                "half-step sway change: {interpolated_change}");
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
    fn slow_frames_preserve_walk_and_jump_distance_without_unbounded_catchup() {
        let mut reference = session(vec![]);
        let mut slow = session(vec![]);
        let mut stalled = session(vec![]);
        for frame in 0..10 {
            let jump = frame == 3;
            for step in 0..12 {
                reference.tick(STEP, 0., 1., glam::Vec2::ZERO, jump && step == 0, false);
            }
            slow.tick(0.1, 0., 1., glam::Vec2::ZERO, jump, false);
            stalled.tick(2., 0., 1., glam::Vec2::ZERO, jump, false);
            assert!(reference.feet().distance(slow.feet()) < 0.0001);
            assert_eq!(slow.feet(), stalled.feet());
        }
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
