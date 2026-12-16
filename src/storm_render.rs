//! Stateless camera-near precipitation, built in world space for scene-depth testing.
use crate::mesh::{ImportedImage, Material, Mesh, Primitive, TexCoords, TextureMap, Vertex, Wrap};
use crate::weather::Sample;
use glam::{IVec3, Vec3};
use std::sync::{Arc, OnceLock};

const CELL: f32 = 3.0;
const CELLS: i32 = 5;
const MAX_RADIUS: f32 = 15.0;

fn random(cell: IVec3, index: u32, channel: u32) -> f32 {
    let mut key = (cell.x as u32).wrapping_mul(0x9e3779b9)
        ^ (cell.y as u32).wrapping_mul(0x85ebca6b)
        ^ (cell.z as u32).wrapping_mul(0xc2b2ae35)
        ^ index.wrapping_mul(0x27d4eb2d)
        ^ channel.wrapping_mul(0x165667b1);
    key ^= key >> 16;
    key = key.wrapping_mul(0x7feb352d);
    key ^= key >> 15;
    key = key.wrapping_mul(0x846ca68b);
    key ^= key >> 16;
    (key >> 8) as f32 / 16_777_216.
}

fn streak_texture() -> TextureMap {
    static IMAGE: OnceLock<Arc<ImportedImage>> = OnceLock::new();
    let image = IMAGE.get_or_init(|| {
        let (width, height) = (8, 16);
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let across = (2. * (x as f32 + 0.5) / width as f32 - 1.).abs();
                let down = (y as f32 + 0.5) / height as f32;
                let alpha = (1. - across).powi(2) * (4. * down * (1. - down)).powi(2);
                rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.) as u8]);
            }
        }
        Arc::new(ImportedImage { name: "Weather rain streak".into(), width, height, rgba })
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

// Each stream is anchored to a world lattice moving with gravity and wind. The
// camera only selects nearby cells, never determines their positions or seeds.
pub(super) fn rain_mesh(sample: Sample, eye: Vec3) -> Mesh {
    let mut mesh = Mesh { name: "Weather rain".into(), ..Mesh::default() };
    let intensity = sample.conditions.rain_intensity;
    if intensity <= 0. || !eye.is_finite() || !sample.precipitation_time.is_finite() {
        return mesh;
    }
    let size = sample.conditions.rain_drop_size;
    let wind = Vec3::new(sample.wind_xz[0], 0., sample.wind_xz[1]).clamp_length_max(24.) * 0.65;
    let time = f64::from(sample.precipitation_time);
    let mut drops = Vec::new();
    // Several independent terminal velocities prevent the field from falling
    // as a sheet. f64 retains sub-cell precision across long shots.
    for stream in 0..4 {
        let velocity = wind + Vec3::NEG_Y * (6.0 + 1.25 * stream as f32);
        let drift = velocity.as_dvec3() * time;
        let source = (eye.as_dvec3() - drift) / f64::from(CELL);
        if source.abs().max_element() > 1_000_000_000. { continue; }
        let center = source.floor().as_ivec3();
        for z in -CELLS..=CELLS {
            for y in -CELLS..=CELLS {
                for x in -CELLS..=CELLS {
                    let cell = center + IVec3::new(x, y, z);
                    let rng = |channel| random(cell, stream, channel);
                    let offset = Vec3::new(rng(1), rng(2), rng(3));
                    let pos = (((cell.as_dvec3() + offset.as_dvec3()) * f64::from(CELL)) + drift).as_vec3();
                    let delta = eye - pos;
                    let d = delta.length();
                    let visibility = ((MAX_RADIUS - d) / 3.).clamp(0., 1.) * ((d - 0.8) / 0.9).clamp(0., 1.);
                    if rng(0) >= intensity * visibility { continue; }
                    let facing = delta / d;
                    let axis = velocity.normalize();
                    let Some(side) = facing.cross(axis).try_normalize() else { continue; };
                    let half_length = axis * size * (0.075 + 0.14 * rng(4));
                    let half_width = side * size * (0.007 + 0.007 * rng(5));
                    let luminance = 0.62 + rng(6) * 0.24 + sample.flash * 0.6;
                    drops.push((d, pos, facing, half_length, half_width, luminance));
                }
            }
        }
    }
    drops.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    for (_, pos, facing, axial, side, luminance) in drops {
        let points = [(pos - axial - side, [0.,1.]), (pos + axial - side, [0.,0.]),
            (pos + axial + side, [1.,0.]), (pos - axial + side, [1.,1.])];
        for i in [0, 1, 2, 0, 2, 3] {
            let (position, base) = points[i];
            mesh.vertices.push(Vertex { position: position.to_array(), normal: facing.to_array(), color: [luminance; 3] });
            mesh.uvs.push(TexCoords { base, ..TexCoords::default() });
        }
    }
    if !mesh.vertices.is_empty() {
        mesh.materials.push(Material {
            name: "Weather streaks".into(),
            base_color: [0.83, 0.90, 1.0, 0.64],
            metallic: 0.,
            roughness: 1.,
            clearcoat: [0.; 2],
            base_color_texture: Some(streak_texture()),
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
        mesh.primitives.push(Primitive { first: 0, count: mesh.vertices.len() as u32, material: 0 });
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_streaks_are_spatial_bounded_and_repeatable() {
        let mut settings = crate::weather::Settings::default();
        settings.mode = crate::weather::Mode::Manual;
        settings.start.rain_intensity = 1.;
        settings.wind_speed = 14.;
        let mesh_at = |t| rain_mesh(settings.sample(t, None).unwrap(), Vec3::Y * 10.);
        let a = mesh_at(0.25);
        let b = mesh_at(0.25);
        let c = mesh_at(0.45);
        assert!(a.vertices.len() > 2000);
        assert!(a.vertices.len() <= (2 * CELLS + 1).pow(3) as usize * 4 * 6);
        assert_eq!(a.primitives.len(), 1);
        assert_eq!(a.vertices[20].position, b.vertices[20].position);
        assert_ne!(a.vertices[20].position, c.vertices[20].position);
        assert!(a.vertices.iter().all(|v| (Vec3::from_array(v.position) - Vec3::Y * 10.).length() <= MAX_RADIUS + 1.));
        settings.start.rain_intensity = 0.;
        assert!(rain_mesh(settings.sample(0., None).unwrap(), Vec3::ZERO).vertices.is_empty());
    }
}
