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

const IMPACT_SECONDS: f64 = 0.42;
const RING_TILE: u32 = 32;
const RING_PHASES: u32 = 8;
type Streak = (f32, Vec3, Vec3, Vec3, Vec3, f32);

fn drop_origin(cell: IVec3, stream: u32) -> glam::DVec3 {
    let axis = |channel| f64::from(random(cell, stream, channel));
    (cell.as_dvec3() + glam::DVec3::new(axis(1), axis(2), axis(3))) * f64::from(CELL)
}

fn visibility(distance: f32) -> f32 {
    ((MAX_RADIUS - distance) / 3.).clamp(0., 1.) * ((distance - 0.8) / 0.9).clamp(0., 1.)
}

fn ring_texture() -> TextureMap {
    static IMAGE: OnceLock<Arc<ImportedImage>> = OnceLock::new();
    let image = IMAGE.get_or_init(|| {
        let (width, height) = (RING_TILE * RING_PHASES, RING_TILE);
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let axis = |v| 2. * (v as f32 + 0.5) / RING_TILE as f32 - 1.;
                let r = axis(x % RING_TILE).hypot(axis(y));
                let crest = (1. - (r - 0.72).abs() / 0.13).clamp(0., 1.);
                let phase = (x / RING_TILE) as f32 / RING_PHASES as f32;
                let alpha = crest * (1. - phase).powi(2);
                rgba.extend_from_slice(&[255, 255, 255, (alpha * 255.) as u8]);
            }
        }
        Arc::new(ImportedImage { name: "Rain impact ring phases".into(), width, height, rgba })
    });
    TextureMap { image: Arc::clone(image), ..streak_texture() }
}

fn quad(mesh: &mut Mesh, points: [(Vec3, [f32; 2]); 4], normal: Vec3, luminance: f32) {
    for i in [0, 1, 2, 0, 2, 3] {
        let (position, base) = points[i];
        mesh.vertices.push(Vertex { position: position.to_array(), normal: normal.to_array(), color: [luminance; 3] });
        mesh.uvs.push(TexCoords { base, ..TexCoords::default() });
    }
}

fn material(mesh: &mut Mesh, first: usize, label: &str, texture: TextureMap, opacity: f32) {
    let slot = mesh.materials.len();
    mesh.materials.push(Material {
        name: label.into(),
        base_color: [0.83, 0.90, 1.0, opacity],
        metallic: 0., roughness: 1., clearcoat: [0.; 2], transmission: 0., transmission_texture: None, volume: Default::default(),
        base_color_texture: Some(texture), metal_rough_texture: None,
        normal_texture: None, normal_scale: 1.,
        uv_tiling: crate::mesh::identity_tiling(), alpha_cutoff: None, alpha_blend: true,
        emissive: [0.; 3], emissive_texture: None,
        occlusion_strength: 0., occlusion_texture: None, unlit: true,
    });
    mesh.primitives.push(Primitive { first: first as u32, count: (mesh.vertices.len() - first) as u32, material: slot });
}

#[derive(Clone, Copy)]
struct Impact {
    cell: IVec3,
    stream: u32,
    position: Vec3,
    age: f32,
    distance: f32,
}

fn stream_impacts(
    eye: Vec3, height: f32, velocity: Vec3, stream: u32,
    intensity: f32, time: f64, impacts: &mut Vec<Impact>,
) {
    if (eye.y - height).abs() >= MAX_RADIUS || time < 0. { return; }
    let fall_speed = -f64::from(velocity.y);
    let start = time - IMPACT_SECONDS;
    let center = (eye.as_dvec3() - velocity.as_dvec3() * time) / f64::from(CELL);
    let source_y = |t| (f64::from(height) + fall_speed * t) / f64::from(CELL);
    if center.abs().max_element() > 1_000_000_000. || source_y(time).abs() > 1_000_000_000. { return; }
    let center = center.floor().as_ivec3();
    let extent = CELLS + ((velocity.x.abs().max(velocity.z.abs()) * IMPACT_SECONDS as f32) / CELL).ceil() as i32 + 1;
    // Select the source layers that can hit the plane in the visible interval
    // and reconstruct the exact collision without depending on playback steps.
    for y in source_y(start).floor() as i32..=source_y(time).floor() as i32 {
        for z in -extent..=extent {
            for x in -extent..=extent {
                let cell = IVec3::new(center.x + x, y, center.z + z);
                let origin = drop_origin(cell, stream);
                let hit_time = (origin.y - f64::from(height)) / fall_speed;
                if !(start..=time).contains(&hit_time) { continue; }
                let hit = (origin + velocity.as_dvec3() * hit_time).as_vec3().with_y(height + 0.012);
                let distance = eye.distance(hit);
                if random(cell, stream, 0) >= intensity * visibility(distance) { continue; }
                impacts.push(Impact { cell, stream, position: hit, age: (time-hit_time) as f32, distance });
            }
        }
    }
}

fn paint_ring(mesh: &mut Mesh, impact: Impact, size: f32, flash: f32) {
    let t = (impact.age / IMPACT_SECONDS as f32).clamp(0., 1.);
    let radius = size * (0.045 + t * 0.20) * (0.7 + 0.6 * random(impact.cell, impact.stream, 7));
    let x = Vec3::X * radius;
    let z = Vec3::Z * radius;
    let tile = ((RING_PHASES as f32 * t).floor() as u32).min(RING_PHASES - 1);
    let atlas = (RING_TILE * RING_PHASES) as f32;
    let lo = (RING_TILE as f32 * tile as f32 + 0.5) / atlas;
    let hi = (RING_TILE as f32 * (tile + 1) as f32 - 0.5) / atlas;
    let p = impact.position;
    quad(mesh, [(p-x-z, [lo,0.]), (p-x+z, [lo,1.]), (p+x+z, [hi,1.]), (p+x-z, [hi,0.])],
        Vec3::Y, 0.61 + flash * 0.55);
}

fn spray(drops: &mut Vec<Streak>, impact: Impact, size: f32, eye: Vec3, flash: f32) {
    if impact.age > 0.14 || impact.distance > 9. { return; }
    let t = impact.age;
    for i in 0..2 {
        let angle = std::f32::consts::TAU * random(impact.cell, impact.stream, 8 + i);
        let (sin, cos) = angle.sin_cos();
        let across = Vec3::new(cos, 0., sin) * ((0.36 + i as f32 * 0.25) * size);
        let lift = (1.25 * size * t - 5.0 * t * t).max(0.);
        let pos = impact.position + across * t + Vec3::Y * lift;
        let Some(facing) = (eye - pos).try_normalize() else { continue; };
        let motion = (across + Vec3::Y * (1.25 * size - 10.0 * t)).normalize();
        let Some(side) = facing.cross(motion).try_normalize() else { continue; };
        let length = 0.026 * size * (1. - t / 0.17);
        drops.push((eye.distance(pos), pos, facing, motion * length, side * size * 0.005, 0.7 + flash * 0.5));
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
    let mut drops: Vec<Streak> = Vec::new();
    let mut impacts = Vec::new();
    let plane = sample.splash_height.filter(|h| h.is_finite());
    // Several independent terminal velocities prevent the field from falling
    // as a sheet. f64 retains sub-cell precision across long shots.
    for stream in 0..4 {
        let velocity = wind + Vec3::NEG_Y * (6.0 + 1.25 * stream as f32);
        if let Some(height) = plane {
            stream_impacts(eye, height, velocity, stream, intensity, time, &mut impacts);
        }
        let drift = velocity.as_dvec3() * time;
        let source = (eye.as_dvec3() - drift) / f64::from(CELL);
        if source.abs().max_element() > 1_000_000_000. { continue; }
        let center = source.floor().as_ivec3();
        for z in -CELLS..=CELLS {
            for y in -CELLS..=CELLS {
                for x in -CELLS..=CELLS {
                    let cell = center + IVec3::new(x, y, z);
                    let rng = |channel| random(cell, stream, channel);
                    let pos = (drop_origin(cell, stream) + drift).as_vec3();
                    if plane.is_some_and(|height| pos.y <= height) { continue; }
                    let delta = eye - pos;
                    let d = delta.length();
                    if rng(0) >= intensity * visibility(d) { continue; }
                    let facing = delta / d;
                    let axis = velocity.normalize();
                    let Some(side) = facing.cross(axis).try_normalize() else { continue; };
                    let half_length = axis * size * (0.075 + 0.14 * rng(4));
                    let half_width = side * size * (0.007 + 0.007 * rng(5));
                    let luminance = 0.62 + rng(6) * 0.24 + sample.flash * 0.6;
                    // Keep the streak head on the analytic impact path.
                    let center = if plane.is_some() { pos - half_length } else { pos };
                    drops.push((d, center, facing, half_length, half_width, luminance));
                }
            }
        }
    }
    for impact in &impacts { spray(&mut drops, *impact, size, eye, sample.flash); }
    drops.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    for (_, pos, facing, axial, side, luminance) in drops {
        let clamp = |p: Vec3| if let Some(h) = plane { p.with_y(p.y.max(h)) } else { p };
        quad(&mut mesh, [(clamp(pos-axial-side), [0.,1.]), (clamp(pos+axial-side), [0.,0.]),
            (clamp(pos+axial+side), [1.,0.]), (clamp(pos-axial+side), [1.,1.])], facing, luminance);
    }
    if !mesh.vertices.is_empty() { material(&mut mesh, 0, "Weather streaks", streak_texture(), 0.64); }
    let first = mesh.vertices.len();
    impacts.sort_unstable_by(|a,b| b.distance.total_cmp(&a.distance));
    for impact in impacts { paint_ring(&mut mesh, impact, size, sample.flash); }
    if mesh.vertices.len() > first { material(&mut mesh, first, "Rain impact rings", ring_texture(), 0.64); }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_hits_stay_at_world_height_and_repeat_on_seek() {
        let mut settings = crate::weather::Settings::default();
        settings.mode = crate::weather::Mode::Manual;
        settings.start.rain_intensity = 1.;
        settings.wind_speed = 14.;
        let base = settings.sample(2.5, None).unwrap();
        let height = -3.0;
        let sample = Sample { splash_height: Some(height), ..base };
        let eye = Vec3::new(0., 0., 3.);
        let wet = rain_mesh(sample, eye);
        let no_plane = rain_mesh(base, eye);
        let rings = wet.primitives.last().expect("rings");
        assert_eq!(wet.primitives.len(), 2);
        assert!(rings.count > 60 && rings.count < 6_000);
        assert!(wet.vertices.iter().all(|v| v.position[1] >= height));
        assert!(no_plane.vertices.iter().any(|v| v.position[1] < height));
        assert!(wet.vertices[rings.first as usize..].iter().all(|v| (v.position[1] - height - 0.012).abs() < 1e-5));
        let reverse = rain_mesh(Sample { precipitation_time: 0.7, ..sample }, eye);
        assert_ne!(reverse.vertices.last().unwrap().position, wet.vertices.last().unwrap().position);
        let replay = rain_mesh(sample, eye);
        assert_eq!(wet.vertices.last().unwrap().position, replay.vertices.last().unwrap().position);
    }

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
