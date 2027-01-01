//! Stateless, seed-driven particles evaluated at a timeline time in seconds.
use crate::{
    blueprint::Blueprint,
    mesh::{ImportedImage, Material, Mesh, Primitive, TexCoords, TextureMap, Vertex, Wrap},
    project::Actor,
    sequence::Sequence,
};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

pub const MAX_PARTICLES: usize = 192;
const FADE_STEPS: usize = 12;
const MAX_TIMELINE_SECONDS: f32 = 86_400.;

fn is_zero(value: &f32) -> bool {
    *value == 0.
}

fn no_burst(value: &u16) -> bool {
    *value == 0
}

/// A world-space plane, independent from rigid-body and Landscape colliders.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorCollision {
    pub height: f32,
    pub restitution: f32,
}

impl Default for FloorCollision {
    fn default() -> Self {
        Self { height: 0., restitution: 0.45 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Emitter {
    pub rate: f32,
    pub lifetime: f32,
    pub speed: f32,
    pub spread_deg: f32,
    pub size: f32,
    /// Signed acceleration along world Y.
    pub gravity: f32,
    pub color: [f32; 3],
    pub seed: u32,
    /// Sequencer time at which deterministic emission starts.
    #[serde(skip_serializing_if = "is_zero")]
    pub start_seconds: f32,
    /// Zero emits continuously after the start. Existing particles outlive the stop.
    #[serde(skip_serializing_if = "is_zero")]
    pub duration_seconds: f32,
    /// Zero uses rate emission. Otherwise all particles are born at start_seconds.
    #[serde(skip_serializing_if = "no_burst")]
    pub burst_count: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor_collision: Option<FloorCollision>,
}

impl Default for Emitter {
    fn default() -> Self {
        Self {
            rate: 35.,
            lifetime: 1.6,
            speed: 4.,
            spread_deg: 28.,
            size: 0.18,
            gravity: -4.5,
            color: [1., 0.46, 0.10],
            seed: 1,
            start_seconds: 0.,
            duration_seconds: 0.,
            burst_count: 0,
            floor_collision: None,
        }
    }
}

impl Emitter {
    pub fn valid(self) -> bool {
        (0. ..=200.).contains(&self.rate)
            && (0.05..=20.).contains(&self.lifetime)
            && (0. ..=100.).contains(&self.speed)
            && (0. ..=180.).contains(&self.spread_deg)
            && (0.005..=10.).contains(&self.size)
            && (-100. ..=100.).contains(&self.gravity)
            && (0. ..=MAX_TIMELINE_SECONDS).contains(&self.start_seconds)
            && (0. ..=MAX_TIMELINE_SECONDS).contains(&self.duration_seconds)
            && usize::from(self.burst_count) <= MAX_PARTICLES
            && self.floor_collision.is_none_or(|floor|
                (-100_000. ..=100_000.).contains(&floor.height)
                    && (0. ..=1.).contains(&floor.restitution))
            && self
                .color
                .into_iter()
                .all(|channel| (0. ..=1.).contains(&channel))
    }
}

/// All renderer inputs that affect a particle mesh, including birth poses. This
/// lets repeated stationary frames reuse GPU meshes without hiding path edits
/// made earlier on the timeline.
#[derive(Clone, PartialEq)]
pub(crate) struct RenderInput {
    settings: Emitter,
    current: Mat4,
    birth_poses: Vec<Mat4>,
}

impl RenderInput {
    pub(crate) fn stationary(settings: Emitter, current: Mat4) -> Self {
        Self { settings, current, birth_poses: Vec::new() }
    }

    pub(crate) fn timeline(
        settings: Emitter,
        current: Mat4,
        time: f32,
        actor: &Actor,
        index: usize,
        sequence: &Sequence,
        blueprint: &Blueprint,
        use_keys: bool,
    ) -> Self {
        let mut input = Self::stationary(settings, current);
        let keyed = use_keys && sequence.tracks.get(&index).is_some_and(|keys| !keys.is_empty());
        let procedural = blueprint.affects_actor(index);
        if keyed || procedural {
            let fps = sequence.fps.max(1);
            input.birth_poses = live_births(settings, time).map(|(_, born, _)| {
                let frame = born * fps as f32;
                let pose = keyed.then(|| sequence.sample_subframe(index, frame)).flatten();
                let adjustment = blueprint.adjustment_subframe(index, frame, fps);
                actor.authored_transform(pose, adjustment.as_ref())
            }).collect();
        }
        input
    }

    pub(crate) fn mesh(&self, time: f32, eye: Vec3) -> Mesh {
        if self.birth_poses.is_empty() {
            mesh(self.settings, time, self.current, eye)
        } else {
            let mut history = self.birth_poses.iter().copied();
            mesh_with(self.settings, time, |_| history.next().unwrap_or(self.current), eye)
        }
    }
}

fn live_births(settings: Emitter, time_seconds: f32) -> impl Iterator<Item = (u32, f32, f32)> {
    let valid = settings.valid()
        && (settings.burst_count > 0 || settings.rate > 0.)
        && (settings.start_seconds..=MAX_TIMELINE_SECONDS).contains(&time_seconds);
    let rate = f64::from(settings.rate);
    let start = f64::from(settings.start_seconds);
    let time = f64::from(time_seconds) - start;
    let burst = settings.burst_count > 0;
    let (earliest, latest) = if valid && burst && time < f64::from(settings.lifetime) {
        (0, u32::from(settings.burst_count) - 1)
    } else if valid && !burst {
        let mut latest = (time * rate).floor() as u32;
        if settings.duration_seconds > 0. {
            let duration = f64::from(settings.duration_seconds);
            let last_in_window = (duration * rate).ceil() as u32 - 1;
            latest = latest.min(last_in_window);
        }
        let earliest = (((time - settings.lifetime as f64) * rate).ceil().max(0.) as u32)
            .max(latest.saturating_sub(MAX_PARTICLES as u32 - 1));
        (earliest, latest)
    } else {
        (1, 0)
    };
    (earliest..=latest).filter_map(move |id| {
        let birth_time = if burst { 0. } else { f64::from(id) / rate };
        let age = (time - birth_time) as f32;
        (age >= 0. && age < settings.lifetime).then_some((id, (start + birth_time) as f32, age))
    })
}

/// Evaluate vertical motion from the birth state without accumulating a simulation
/// history. Repeated bounces form a geometric series under downward gravity.
fn bounced_y(start: f32, vy: f32, acceleration: f32, age: f32, floor: FloorCollision) -> f32 {
    let base = f64::from(floor.height);
    let height = (f64::from(start) - base).max(0.);
    let (v, a, t, r) = (f64::from(vy), f64::from(acceleration), f64::from(age),
        f64::from(floor.restitution));
    let ballistic = || height + v * t + 0.5 * a * t * t;
    let discriminant = v * v - 2. * a * height;
    let y = if a >= 0. && (v >= 0. || discriminant <= 0.) {
        ballistic()
    } else {
        let impact = discriminant.sqrt();
        let first = if v < 0. {
            2. * height / (impact - v)
        } else {
            (impact + v) / -a
        };
        if t < first {
            ballistic()
        } else {
            let remaining = t - first;
            let kick = r * impact;
            if a >= 0. {
                kick * remaining + 0.5 * a * remaining * remaining
            } else if kick <= 0.05 {
                0.
            } else {
                let period = 2. * kick / -a;
                if r == 1. {
                    let dt = remaining.rem_euclid(period);
                    kick * dt + 0.5 * a * dt * dt
                } else {
                    let fraction = (1. - r) * (remaining / period);
                    if fraction >= 1. {
                        0.
                    } else {
                        let n = ((-fraction).ln_1p() / r.ln()).floor();
                        let log_decay = n * r.ln();
                        let strength = kick * log_decay.exp();
                        if strength <= 0.05 {
                            0.
                        } else {
                            let elapsed = -period * log_decay.exp_m1() / (1. - r);
                            let dt = (remaining - elapsed).max(0.);
                            strength * dt + 0.5 * a * dt * dt
                        }
                    }
                }
            }
        }
    };
    (base + y.max(0.)) as f32
}

fn draw_random(seed: u32, birth_index: u32, channel: u32) -> f32 {
    let mut x = seed ^ birth_index.wrapping_mul(0x9e3779b9) ^ channel.wrapping_mul(0x85ebca6b);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.
}

fn sprite() -> TextureMap {
    static IMAGE: OnceLock<Arc<ImportedImage>> = OnceLock::new();
    let image = IMAGE.get_or_init(|| {
        const EDGE: u32 = 24;
        let mut rgba = Vec::with_capacity((EDGE * EDGE * 4) as usize);
        for y in 0..EDGE {
            for x in 0..EDGE {
                let axis = |n| (2. * (n as f32 + 0.5) / EDGE as f32) - 1.;
                let d = axis(x).hypot(axis(y));
                let t = ((1. - d) / 0.67).clamp(0., 1.);
                let a = t * t * (3. - 2. * t);
                rgba.extend([255, 255, 255, (a * 255.).round() as u8]);
            }
        }
        Arc::new(ImportedImage {
            name: "Particle feather".into(),
            width: EDGE,
            height: EDGE,
            rgba,
        })
    });
    TextureMap {
        image: Arc::clone(image),
        tex_coord: 0,
        uv_transform: glam::Affine2::IDENTITY,
        wrap_u: Wrap::Clamp,
        wrap_v: Wrap::Clamp,
        min_linear: true,
        mag_linear: true,
        mip_linear: None,
    }
}

/// Build one sortable transparent quad per live particle. Simulation is independent
/// of play direction and step size; re-evaluating an identical time and emitter
/// transform yields identical output. Positions and gravity are in world space.
pub fn mesh(
    settings: Emitter,
    time_seconds: f32,
    emitter_transform: Mat4,
    camera_position: Vec3,
) -> Mesh {
    mesh_with(
        settings,
        time_seconds,
        |_| emitter_transform,
        camera_position,
    )
}

/// The transform callback receives each particle's birth time. Passing sampled
/// animation transforms keeps already emitted particles independent of emitter motion.
pub fn mesh_with(
    settings: Emitter,
    time_seconds: f32,
    mut transform_at_birth: impl FnMut(f32) -> Mat4,
    camera_position: Vec3,
) -> Mesh {
    let mut mesh = Mesh {
        name: "Particles".into(),
        ..Mesh::default()
    };
    if !camera_position.is_finite() {
        return mesh;
    }
    let mut births = live_births(settings, time_seconds).peekable();
    if births.peek().is_none() {
        return mesh;
    }
    let count = births.size_hint().1.unwrap_or(MAX_PARTICLES).min(MAX_PARTICLES);
    mesh.vertices.reserve(count * 6);
    mesh.uvs.reserve(count * 6);
    mesh.primitives.reserve(count);
    let sprite = sprite();
    for i in 0..FADE_STEPS {
        mesh.materials.push(Material {
            name: format!("Particle opacity {}", i + 1),
            base_color: [1., 1., 1., (i + 1) as f32 / FADE_STEPS as f32],
            metallic: 0.,
            roughness: 1.,
            clearcoat: [0.; 2], transmission: 0., transmission_texture: None, volume: Default::default(),
            base_color_texture: Some(sprite.clone()),
            metal_rough_texture: None,
            normal_texture: None,
            normal_scale: 1.,
            uv_tiling: crate::mesh::identity_tiling(),
            alpha_cutoff: None,
            alpha_blend: true,
            emissive: [0.; 3],
            emissive_texture: None,
            occlusion_strength: 0.,
            occlusion_texture: None,
            unlit: true,
        });
    }
    let cone_min = settings.spread_deg.to_radians().cos();
    for (id, birth_time, age) in births {
        let transform = transform_at_birth(birth_time);
        if !transform.is_finite() {
            continue;
        }
        let rng = |channel| draw_random(settings.seed, id, channel);
        let y = cone_min + (1. - cone_min) * rng(1);
        let side = (1. - y * y).max(0.).sqrt();
        let (sin, cos) = (rng(2) * std::f32::consts::TAU).sin_cos();
        let direction = Vec3::new(cos * side, y, sin * side);
        let direction = transform
            .transform_vector3(direction)
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let velocity = direction * settings.speed * (0.65 + 0.7 * rng(3));
        let mut position = transform.w_axis.truncate()
            + velocity * age
            + Vec3::Y * (0.5 * settings.gravity * age * age);
        if let Some(floor) = settings.floor_collision {
            position.y = bounced_y(transform.w_axis.y, velocity.y, settings.gravity, age, floor);
        }
        if !position.is_finite() {
            continue;
        }
        let normal = (camera_position - position)
            .try_normalize()
            .unwrap_or(Vec3::Z);
        let axis = if normal.y.abs() < 0.995 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        let right = axis.cross(normal).normalize();
        let up = normal.cross(right);
        let life = (age / settings.lifetime).clamp(0., 1.);
        let fade = ((1. - life) * 2.).min(1.);
        let radius = 0.5 * settings.size * (0.72 + 0.58 * rng(4)) * (1. + 0.5 * life);
        let color = settings.color.map(|x| x * (0.72 + 0.28 * rng(5)));
        let first = mesh.vertices.len() as u32;
        let points = [
            (-1., -1., [0., 1.]),
            (1., -1., [1., 1.]),
            (1., 1., [1., 0.]),
            (-1., 1., [0., 0.]),
        ];
        for point in [0, 1, 2, 0, 2, 3] {
            let (x, y, uv) = points[point];
            mesh.vertices.push(Vertex {
                position: (position + radius * (x * right + y * up)).to_array(),
                normal: normal.to_array(),
                color,
            });
            mesh.uvs.push(TexCoords {
                base: uv,
                ..TexCoords::default()
            });
        }
        let material = ((fade * FADE_STEPS as f32).ceil() as usize)
            .saturating_sub(1)
            .min(FADE_STEPS - 1);
        mesh.primitives.push(Primitive {
            first,
            count: 6,
            material,
        });
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positions(m: &Mesh) -> Vec<[f32; 3]> {
        m.vertices.iter().map(|v| v.position).collect()
    }

    #[test]
    fn seeking_is_repeatable_and_bounded() {
        let mut emitter = Emitter::default();
        let at = |e, t| mesh(e, t, Mat4::IDENTITY, Vec3::Z * 10.);
        let old = positions(&at(emitter, 0.7));
        assert!(!old.is_empty());
        let _ = at(emitter, 3.25);
        assert_eq!(old, positions(&at(emitter, 0.7)));
        emitter.seed = 15;
        assert_ne!(old, positions(&at(emitter, 0.7)));
        emitter.rate = 200.;
        emitter.lifetime = 20.;
        let burst = at(emitter, 20.);
        assert_eq!(burst.primitives.len(), MAX_PARTICLES);
        assert_eq!(burst.vertices.len(), burst.uvs.len());
        assert!(burst.materials.iter().all(|m| m.alpha_blend && m.unlit));
        assert!(at(emitter, f32::NAN).vertices.is_empty());
        let sparse = Emitter {
            rate: 1.,
            lifetime: 0.05,
            ..Emitter::default()
        };
        assert!(at(sparse, 2.9).vertices.is_empty());
        emitter.size = f32::NAN;
        assert!(at(emitter, 1.).vertices.is_empty());
    }

    #[test]
    fn animated_render_input_keeps_old_births_and_tracks_path_edits() -> anyhow::Result<()> {
        use crate::{
            blueprint::{Channel, Node, NodeKind, Wire},
            project::{Project, SceneActorKind},
            sequence::Pose,
        };
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let index = project.place_scene_actor(SceneActorKind::ParticleEmitter, Vec3::ZERO)?;
        let actor = &project.actors[index];
        let settings = Emitter { rate: 1., speed: 0., gravity: 0., ..Emitter::default() };
        let start = Pose::capture(actor);
        let end = Pose { position: Vec3::X * 12., ..start };
        project.sequence.key(index, 0, start)?;
        project.sequence.key(index, 30, end)?;
        let current = actor.authored_transform(Some(end), None);
        let eye = Vec3::new(0., 5., 10.);
        let center = |mesh: &Mesh, start: usize| {
            (Vec3::from_array(mesh.vertices[start].position)
                + Vec3::from_array(mesh.vertices[start + 2].position)) * 0.5
        };
        let render = |sequence: &Sequence, blueprint: &Blueprint, use_keys| {
            RenderInput::timeline(settings, current, 1.25, actor, index, sequence, blueprint, use_keys)
        };
        let original = render(&project.sequence, &project.blueprint, true);
        let mesh = original.mesh(1.25, eye);
        assert_eq!(mesh.primitives.len(), 2);
        assert!(center(&mesh, 0).abs_diff_eq(Vec3::ZERO, 1e-5));
        assert!(center(&mesh, 6).abs_diff_eq(9.6 * Vec3::X, 1e-5));

        let free = render(&project.sequence, &project.blueprint, false).mesh(1.25, eye);
        assert!(center(&free, 0).abs_diff_eq(end.position, 1e-5));

        project.sequence.key(index, 0, Pose { position: Vec3::X * 3., ..start })?;
        let edited = render(&project.sequence, &project.blueprint, true);
        assert!(original != edited, "past key edits must invalidate a mesh at the same current pose");
        let mesh = edited.mesh(1.25, eye);
        assert!(center(&mesh, 0).abs_diff_eq(3. * Vec3::X, 1e-5));

        let mut graph = Blueprint::default();
        graph.nodes.insert(0, Node { position: [0., 0.], kind: NodeKind::Time });
        graph.nodes.insert(1, Node { position: [130., 0.],
            kind: NodeKind::Output { actor: Some(index), channel: Channel::MoveX },
        });
        graph.wires.push(Wire { source: 0, target: 1, input: 0 });
        let mesh = render(&project.sequence, &graph, false).mesh(1.25, eye);
        assert!(center(&mesh, 0).abs_diff_eq(Vec3::ZERO, 1e-5));
        assert!(center(&mesh, 6).abs_diff_eq(Vec3::X, 1e-5));
        Ok(())
    }

    #[test]
    fn timed_emission_keeps_the_tail_and_uses_absolute_birth_time() -> anyhow::Result<()> {
        let old: Emitter = serde_json::from_str("{}")?;
        assert_eq!(old, Emitter::default());
        let e = Emitter {
            rate: 4., lifetime: 1., start_seconds: 2., duration_seconds: 0.5,
            ..old
        };
        assert_eq!(serde_json::from_str::<Emitter>(&serde_json::to_string(&e)?)?, e);
        let births = |t| live_births(e, t).map(|(_, born, _)| born).collect::<Vec<_>>();
        assert!(births(1.99).is_empty());
        assert_eq!(births(2.), [2.]);
        assert_eq!(births(2.5), [2., 2.25]);
        assert_eq!(births(3.125), [2.25]);
        assert!(births(3.25).is_empty());
        assert_eq!(births(2.5), [2., 2.25], "seeking back is deterministic");
        assert!(!Emitter { duration_seconds: f32::NAN, ..e }.valid());
        Ok(())
    }

    #[test]
    fn burst_fires_at_start_without_rate_and_roundtrips() -> anyhow::Result<()> {
        let old: Emitter = serde_json::from_str(r#"{"rate":0.0,"start_seconds":2.5}"#)?;
        let old_value = serde_json::to_value(old)?;
        assert!(old_value.get("burst_count").is_none());
        assert!(old_value.get("floor_collision").is_none());
        let emitter = Emitter {
            burst_count: 16,
            lifetime: 0.75,
            duration_seconds: 0.05,
            floor_collision: Some(FloorCollision { height: -1.5, restitution: 0.3 }),
            ..old
        };
        let mut project = {
            let dir = tempfile::tempdir()?;
            let mut project = crate::project::Project::open(dir.path())?;
            let index = project.place_scene_actor(crate::project::SceneActorKind::ParticleEmitter, Vec3::Y)?;
            project.actors[index].scene = Some(crate::project::SceneActor::ParticleEmitter(emitter));
            project.save()?;
            crate::project::Project::open_existing(dir.path())?
        };
        let restored = project.actors.pop().unwrap().scene.unwrap();
        assert!(matches!(restored, crate::project::SceneActor::ParticleEmitter(e) if e == emitter));
        let at = |t| mesh(emitter, t, Mat4::IDENTITY, Vec3::Z * 10.);
        assert!(at(2.49).vertices.is_empty());
        assert_eq!(at(2.5).primitives.len(), 16);
        assert_eq!(at(3.).primitives.len(), 16);
        assert!(at(3.25).vertices.is_empty());
        let mut birth_calls = Vec::new();
        let _ = mesh_with(emitter, 3., |birth| {
            birth_calls.push(birth);
            Mat4::IDENTITY
        }, Vec3::Z);
        assert_eq!(birth_calls, vec![2.5; 16]);
        let mut invalid = emitter;
        invalid.burst_count = MAX_PARTICLES as u16 + 1;
        assert!(!invalid.valid());
        Ok(())
    }

    #[test]
    fn particles_bounce_analytically_and_hold_on_floor() {
        let floor = FloorCollision { height: -1., restitution: 0.5 };
        let at = |t| bounced_y(3., 0., -8., t, floor);
        assert_eq!(at(0.5), 2.);
        assert_eq!(at(1.), -1.);
        assert_eq!(at(1.5), 0.);
        assert_eq!(at(2.), -1.);
        assert_eq!(at(2.25), -0.75);
        assert_eq!(at(9.), -1.);
        assert_eq!(at(1.5), 0., "seeking backward does not change the bounce");
        let elastic = FloorCollision { restitution: 1., ..floor };
        assert_eq!(bounced_y(3., 0., -8., 10., elastic), 3.);
        assert_eq!(bounced_y(1., -4., 0., 1., floor), 0.);
        assert_eq!(bounced_y(-5., 0., -8., 1., floor), -1.);
        assert_eq!(bounced_y(-1., 0., 0., 1., floor), -1.);

        let emitter = Emitter { burst_count: 1, lifetime: 10., speed: 0., gravity: -8.,
            floor_collision: Some(floor), ..Emitter::default() };
        let render = RenderInput::stationary(emitter, Mat4::from_translation(Vec3::Y * 3.));
        let at = |time| render.mesh(time, Vec3::Z * 10.);
        let a = positions(&at(1.5));
        let b = positions(&at(3.));
        assert_ne!(a, b);
        assert_eq!(positions(&at(1.5)), a);
    }

    #[test]
    fn birth_transform_and_gravity_are_world_space() {
        let emitter = Emitter {
            rate: 1.,
            speed: 0.,
            gravity: -8.,
            ..Emitter::default()
        };
        let scene = mesh_with(
            emitter,
            1.25,
            |birth| Mat4::from_translation(Vec3::new(birth, 10., 0.)),
            Vec3::new(0., 10., 10.),
        );
        let center = |start: usize| {
            (Vec3::from_array(scene.vertices[start].position)
                + Vec3::from_array(scene.vertices[start + 2].position))
                * 0.5
        };
        assert!(center(0).abs_diff_eq(Vec3::new(0., 3.75, 0.), 0.0001));
        assert!(center(6).abs_diff_eq(Vec3::new(1., 9.75, 0.), 0.0001));
    }
}
