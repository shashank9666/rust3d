//! Stateless, seed-driven particles evaluated at a timeline time in seconds.
use crate::mesh::{ImportedImage, Material, Mesh, Primitive, TexCoords, TextureMap, Vertex, Wrap};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

pub const MAX_PARTICLES: usize = 192;
const FADE_STEPS: usize = 12;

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
            && self
                .color
                .into_iter()
                .all(|channel| (0. ..=1.).contains(&channel))
    }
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
    if !settings.valid()
        || settings.rate == 0.
        || !time_seconds.is_finite()
        || !(0. ..=86_400.).contains(&time_seconds)
        || !camera_position.is_finite()
    {
        return mesh;
    }
    let rate = settings.rate as f64;
    let time = time_seconds as f64;
    let latest = (time * rate).floor() as u32;
    let earliest = (((time - settings.lifetime as f64) * rate).ceil().max(0.) as u32)
        .max(latest.saturating_sub(MAX_PARTICLES as u32 - 1));
    if earliest > latest {
        return mesh;
    }
    let count = (latest - earliest + 1) as usize;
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
    for id in earliest..=latest {
        let birth_time = f64::from(id) / rate;
        let age = (time - birth_time) as f32;
        if age < 0. || age >= settings.lifetime {
            continue;
        }
        let transform = transform_at_birth(birth_time as f32);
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
        let position = transform.w_axis.truncate()
            + velocity * age
            + Vec3::Y * (0.5 * settings.gravity * age * age);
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
