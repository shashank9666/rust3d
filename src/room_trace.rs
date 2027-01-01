use super::{cube::Cube, validate_bounds, Bounds, Probe, ProbeSet, EDGE, HIGH_EDGE};
use crate::{
    light_bake::Fingerprint,
    mesh::{Material, Mesh, TexCoords},
    project::SceneActor,
};
use anyhow::{ensure, Result};
use glam::{Mat4, Vec2, Vec3};

#[path = "room_emission.rs"]
mod emission;
use emission::Emitters;

const BIAS: f32 = 0.002;
const FAR: f32 = 50_000.;

pub(crate) struct MeshInput<'a> {
    pub mesh: &'a Mesh,
    pub world: Mat4,
    pub tint: Vec3,
}

pub(crate) struct Light {
    kind: u8,
    position: Vec3,
    forward: Vec3,
    power: Vec3,
    range: f32,
    outer: f32,
    inner: Option<f32>,
    area: f32,
    inverse_square: bool,
}

impl Light {
    pub(crate) fn from_actor(scene: SceneActor, world: Mat4) -> Option<Self> {
        // Match the direct-light units of the Rust3D viewport. This bake is for
        // stable room lights, not timeline sun/sky/weather.
        let (kind, l) = match scene {
            SceneActor::DirectionalLight(l) if !l.atmosphere_sun => (1, l),
            SceneActor::PointLight(l) => (2, l),
            SceneActor::SpotLight(l) => (3, l),
            SceneActor::RectLight(l) => (4, l),
            _ => return None,
        };
        Some(Self {
            kind,
            position: world.w_axis.truncate(),
            forward: world.transform_vector3(-Vec3::Z).normalize_or_zero(),
            power: Vec3::from_array(l.effective_color()) * l.intensity,
            range: l.range.max(0.01),
            outer: l.cone_deg.to_radians().cos(),
            inner: if kind == 3 { l.spot_inner_cone_cos() } else { None },
            area: l.width * l.height * world.x_axis.truncate().length_squared() * 0.25,
            inverse_square: l.inverse_square_falloff,
        })
    }

    pub(crate) fn signature(&self, hash: &mut Fingerprint) {
        hash.integer(u64::from(self.kind));
        hash.integer(u64::from(self.inverse_square));
        for f in self
            .position
            .to_array()
            .into_iter()
            .chain(self.forward.to_array())
            .chain(self.power.to_array())
            .chain([self.range, self.outer, self.area])
        {
            hash.float(f);
        }
        // Keep fingerprints of existing legacy bakes valid.
        if let Some(inner) = self.inner {
            hash.integer(0x5350_4f54_5f43_4f4e);
            hash.float(inner);
        }
    }

    fn at(&self, p: Vec3) -> (Vec3, f32, Vec3) {
        if self.kind == 1 {
            return (-self.forward, FAR, self.power);
        }
        let delta = self.position - p;
        let d2 = delta.length_squared();
        let d = d2.sqrt();
        let ray = delta / d.max(1e-4);
        let ratio = d2 / (self.range * self.range);
        let mut attenuation = if self.inverse_square {
            (1. - ratio * ratio).max(0.).powi(2) / d2.max(0.0025)
        } else {
            (1. - ratio).max(0.).powi(2) / (1. + 0.10 * d2)
        };
        let face = (-ray).dot(self.forward);
        if self.kind == 3 {
            let width = self.inner.map_or(
                (0.24 * (1. - self.outer)).max(0.0001),
                |inner| inner - self.outer,
            );
            if width <= 0. {
                attenuation *= f32::from(face >= self.outer);
            } else {
                let t = ((face - self.outer) / width).clamp(0., 1.);
                attenuation *= t * t * (3. - 2. * t);
            }
        }
        if self.kind == 4 {
            attenuation *= face.max(0.) * self.area / (self.area + 0.16 * d2 + 1e-4);
        }
        (ray, d, self.power * attenuation)
    }
}

#[derive(Clone, Copy)]
struct Face<'a> {
    p: [Vec3; 3],
    color: [Vec3; 3],
    // Borrow all per-slot UVs rather than copying more data into each BVH face.
    uvs: &'a [TexCoords],
    material: Option<&'a Material>,
}

impl Face<'_> {
    fn mean(self) -> Vec3 {
        (self.p[0] + self.p[1] + self.p[2]) / 3.
    }
    fn normal(self) -> Vec3 {
        (self.p[1] - self.p[0])
            .cross(self.p[2] - self.p[0])
            .normalize_or_zero()
    }

    fn intersect(self, o: Vec3, ray: Vec3, maximum: f32) -> Option<(f32, Vec3)> {
        let a = self.p[1] - self.p[0];
        let b = self.p[2] - self.p[0];
        let cross = ray.cross(b);
        let det = a.dot(cross);
        if det.abs() < 1e-10 {
            return None;
        }
        let h = o - self.p[0];
        let u = h.dot(cross) / det;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let cross_h = h.cross(a);
        let v = ray.dot(cross_h) / det;
        if v < 0. || u + v > 1. {
            return None;
        }
        let t = b.dot(cross_h) / det;
        (t >= BIAS && t < maximum).then_some((t, Vec3::new(1. - u - v, u, v)))
    }

    fn optics(self, w: Vec3) -> Option<(Vec3, Vec3)> {
        let color = self.color[0] * w.x + self.color[1] * w.y + self.color[2] * w.z;
        let Some(m) = self.material else {
            return Some((color.clamp(Vec3::ZERO, Vec3::ONE), Vec3::ZERO));
        };
        let tint = m.base_color;
        let uv = |slot: fn(&TexCoords) -> [f32; 2]| {
            let at = |i: usize| self.uvs.get(i).map_or(Vec2::ZERO, |v| Vec2::from_array(slot(v)));
            (at(0) * w.x + at(1) * w.y + at(2) * w.z) * Vec2::from_array(m.uv_tiling)
        };
        let [r, g, b, a] = m
            .base_color_texture
            .as_ref()
            .map_or([1.; 4], |map| room_texture::color(map, uv(|v| v.base)));
        if m.alpha_cutoff.is_some_and(|cut| tint[3] * a < cut) {
            return None;
        }
        let base =
            (color * Vec3::new(tint[0] * r, tint[1] * g, tint[2] * b)).clamp(Vec3::ZERO, Vec3::ONE);
        let [r, g, b, _] = m
            .emissive_texture
            .as_ref()
            .map_or([1.; 4], |map| room_texture::color(map, uv(|v| v.emissive)));
        let glow = Vec3::new(r, g, b) * Vec3::from_array(m.emissive);
        if m.unlit {
            Some((Vec3::ZERO, glow + base))
        } else {
            // Match the viewport: glTF stores metalness as linear data in B.
            // Neither roughness (G) nor sRGB decoding belongs in diffuse energy.
            let mut metal = m.metallic;
            if metal != 0. {
                if let Some(map) = &m.metal_rough_texture {
                    metal *= room_texture::metalness(map, uv(|v| v.metal_rough));
                }
            }
            Some((base * (1. - metal.clamp(0., 1.)), glow))
        }
    }
}

#[path = "room_texture.rs"]
mod room_texture;

struct Node {
    min: Vec3,
    max: Vec3,
    start: usize,
    count: usize,
    children: [usize; 2],
}

struct Bvh<'a> {
    nodes: Vec<Node>,
    faces: Vec<Face<'a>>,
}

impl<'a> Bvh<'a> {
    fn new(mut faces: Vec<Face<'a>>) -> Self {
        fn build(nodes: &mut Vec<Node>, faces: &mut [Face<'_>], start: usize) -> usize {
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = -min;
            for p in faces.iter().flat_map(|f| f.p) {
                min = min.min(p);
                max = max.max(p);
            }
            let at = nodes.len();
            nodes.push(Node {
                min: min - 1e-5,
                max: max + 1e-5,
                start,
                count: faces.len(),
                children: [0; 2],
            });
            if faces.len() > 8 {
                let span = max - min;
                let axis = if span.x >= span.y.max(span.z) {
                    0
                } else if span.y >= span.z {
                    1
                } else {
                    2
                };
                let middle = faces.len() / 2;
                faces.select_nth_unstable_by(middle, |a, b| {
                    a.mean()[axis].total_cmp(&b.mean()[axis])
                });
                let (left, right) = faces.split_at_mut(middle);
                nodes[at].children = [
                    build(nodes, left, start),
                    build(nodes, right, start + middle),
                ];
            }
            at
        }
        let mut nodes = Vec::new();
        if !faces.is_empty() {
            build(&mut nodes, &mut faces, 0);
        }
        Self { nodes, faces }
    }

    fn trace(&self, o: Vec3, ray: Vec3, far: f32, any: bool) -> Option<(usize, f32, Vec3)> {
        let inv = ray.map(|x| if x.abs() > 1e-20 { x.recip() } else { 1e20 });
        let mut closest = far;
        let mut hit = None;
        let mut stack = [0usize; 64];
        let mut size = usize::from(!self.nodes.is_empty());
        while size > 0 {
            size -= 1;
            let n = &self.nodes[stack[size]];
            let a = (n.min - o) * inv;
            let b = (n.max - o) * inv;
            if a.min(b).max_element().max(0.) > a.max(b).min_element().min(closest) {
                continue;
            }
            if n.children[0] > 0 {
                stack[size] = n.children[0];
                stack[size + 1] = n.children[1];
                size += 2;
            } else {
                for index in n.start..n.start + n.count {
                    let f = self.faces[index];
                    if let Some((t, w)) = f.intersect(o, ray, closest) {
                        if f.material.is_some_and(|m| m.alpha_cutoff.is_some())
                            && f.optics(w).is_none()
                        {
                            continue;
                        }
                        if any {
                            return Some((index, t, w));
                        }
                        closest = t;
                        hit = Some((index, t, w));
                    }
                }
            }
        }
        hit
    }
}

// Use the existing radiometric convention for direct hits. The secondary
// gather cosine-samples the diffuse lobe, so cos(theta)/pi cancels its PDF.
const SECONDARY_RAYS: u32 = 16;
const EXTENDED_SECONDARY_HITS: u32 = 3;

// Local light and emission previously used the same 16 directions at
// every hit on a flat surface. If those missed a small bright patch,
// the entire probe could miss its contribution. Keep the same cost per
// hit but distribute 16 sub-patterns across neighbouring probe texels.
#[derive(Clone, Copy)]
enum LocalRule {
    Guided,
    #[cfg(test)]
    Tiled,
    #[cfg(test)]
    Fixed,
    #[cfg(test)]
    Reference(u32),
    #[cfg(test)]
    Disabled,
}

impl LocalRule {
    fn count(self) -> u32 {
        match self {
            #[cfg(test)]
            Self::Reference(count) => count,
            #[cfg(test)]
            Self::Disabled => 0,
            _ => SECONDARY_RAYS,
        }
    }

    fn sample(self, i: u32, phase: usize) -> (f32, f32, u32) {
        let radical = (i.reverse_bits() as f64 / 4_294_967_296.) as f32;
        match self {
            #[cfg(test)]
            Self::Tiled => Self::Guided.sample(i, phase),
            Self::Guided => {
                let k = phase as u32;
                let phases = PROBE_PHASES as u32;
                let radial = ((k * 5 % phases) as f32 + 0.5) / phases as f32;
                let sub_bin = (k as f32 + 0.5) / phases as f32;
                let angle = ((k * 7 % SECONDARY_RAYS) as f32 + sub_bin) / SECONDARY_RAYS as f32;
                let r2 = (i as f32 + radial) / SECONDARY_RAYS as f32;
                (r2, std::f32::consts::TAU * (radical + angle), i + k * SECONDARY_RAYS)
            }
            #[cfg(test)]
            Self::Fixed => ((i as f32 + 0.5) / SECONDARY_RAYS as f32, std::f32::consts::TAU * radical, i),
            #[cfg(test)]
            Self::Reference(count) => ((i as f32 + 0.5) / count as f32, 2.3999631 * i as f32 + 0.321, i),
            #[cfg(test)]
            Self::Disabled => unreachable!("disabled gather has no samples"),
        }
    }
}

#[test]
fn local_tile_stratifies_azimuth_area_and_later_paths() {
    let count = SECONDARY_RAYS as usize * PROBE_PHASES;
    let mut radius = vec![false; count];
    let mut angle = vec![false; count];
    let mut seeds = vec![false; count];
    for k in 0..PROBE_PHASES {
        for i in 0..SECONDARY_RAYS {
            let (r2, phi, seed) = LocalRule::Tiled.sample(i, k);
            assert!(r2 > 0. && r2 < 1.);
            radius[(r2 * count as f32) as usize] = true;
            angle[((phi / std::f32::consts::TAU).fract() * count as f32) as usize] = true;
            seeds[seed as usize] = true;
        }
    }
    assert!(radius.into_iter().chain(angle).chain(seeds).all(|seen| seen));
}

#[test]
fn local_gather_recovers_light_between_fixed_directions() {
    // From an upward-facing receiver, an illuminated red panel spans
    // 0.06..0.26 radians. The old 16-ray disk misses it at every point.
    // Height 64 covers every sampled elevation; the finite-height error
    // is smaller than 0.00001 for this narrow interval.
    let panel = |p| Face {
        p, color: [Vec3::X; 3], uvs: &[], material: None,
    };
    let a = Vec3::new(-1., 0., 0.06_f32.tan());
    let b = Vec3::new(-1., 0., 0.26_f32.tan());
    let h = Vec3::Y * 64.;
    let bvh = Bvh::new(vec![panel([a, b, a + h]), panel([b, b + h, a + h])]);
    let bounds = Bounds { centre: Vec3::ZERO, half: Vec3::splat(65.) };
    let lights = [Light {
        kind: 1, position: Vec3::ZERO, forward: -Vec3::X, power: Vec3::ONE,
        range: 1., outer: 0., inner: None, area: 1., inverse_square: false,
    }];
    let gather = |rule, phase| secondary_gather(
        &bvh, bounds, &lights, Vec3::ZERO, Vec3::Y, rule,
        Vec3::ZERO, false, SkyRule::Interleaved, phase, &Emitters::default(),
    );
    assert_eq!(gather(LocalRule::Fixed, 0), Vec3::ZERO);
    let mean = (0..PROBE_PHASES).map(|k| gather(LocalRule::Tiled, k)).sum::<Vec3>()
        / PROBE_PHASES as f32;
    let expected = Vec3::X * (0.2 / std::f32::consts::TAU);
    assert!(mean.abs_diff_eq(expected, 1. / (PROBE_PHASES as f32 * SECONDARY_RAYS as f32)));
    assert_eq!(mean.y + mean.z, 0.);
}

// Continue a cosine-weighted path with decorrelated deterministic dimensions.
// Additional bounces reuse the original ray budget instead of spawning an
// exponential tree. The path throughput is the product of diffuse albedos.
fn continuation_direction(n: Vec3, sample: u32, bounce: u32) -> Vec3 {
    let hash = |mut x: u32| {
        x ^= x >> 16;
        x = x.wrapping_mul(0x7feb352d);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846ca68b);
        x ^ (x >> 16)
    };
    let unit = |x: u32| ((x >> 9) as f32 + 0.5) * (1. / 8388608.);
    let seed = sample.wrapping_add(bounce.wrapping_mul(0x9e3779b9));
    let r2 = unit(hash(seed));
    let phi = std::f32::consts::TAU * unit(hash(seed ^ 0xad90777d));
    let reference = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let tangent = reference.cross(n).normalize();
    let bitangent = n.cross(tangent);
    let (sin, cos) = phi.sin_cos();
    (tangent * cos + bitangent * sin) * r2.sqrt() + n * (1. - r2).sqrt()
}

fn continue_diffuse(
    bvh: &Bvh<'_>, bounds: Bounds, lights: &[Light],
    mut p: Vec3, mut n: Vec3, mut throughput: Vec3,
    sample: u32, sky: Vec3,
) -> Vec3 {
    let mut incoming = Vec3::ZERO;
    for bounce in 1..EXTENDED_SECONDARY_HITS {
        if throughput == Vec3::ZERO { break; }
        let origin = p + n * BIAS;
        let ray = continuation_direction(n, sample, bounce);
        let Some((q, qn, color, glow, _)) = surface_hit(bvh, bounds, origin, ray) else {
            incoming += throughput * escaped_sky(bvh, origin, ray, sky);
            break;
        };
        incoming += throughput * glow;
        throughput *= color;
        if throughput != Vec3::ZERO {
            incoming += throughput * direct(bvh, lights, q, qn);
        }
        p = q;
        n = qn;
    }
    incoming
}

fn surface_hit(
    bvh: &Bvh<'_>,
    bounds: Bounds,
    origin: Vec3,
    ray: Vec3,
) -> Option<(Vec3, Vec3, Vec3, Vec3, (usize, Vec3))> {
    // All probe rays start inside the padded bounds. Stop each ray at its
    // own exit so a bounce beside a wall cannot see a neighboring room.
    let exit = ((bounds.half - (origin - bounds.centre) * ray.signum())
        / ray.abs().max(Vec3::splat(1e-7)))
    .min_element()
        + 0.01;
    let (index, t, bary) = bvh.trace(origin, ray, exit, false)?;
    let face = bvh.faces[index];
    let (color, glow) = face.optics(bary)?;
    let normal = face.normal();
    let n = if normal.dot(ray) > 0. { -normal } else { normal };
    Some((origin + ray * t, n, color, glow, (index, bary)))
}

fn direct(bvh: &Bvh<'_>, lights: &[Light], p: Vec3, n: Vec3) -> Vec3 {
    lights
        .iter()
        .map(|l| {
            let (direction, d, rgb) = l.at(p);
            let cosine = direction.dot(n).max(0.);
            if cosine == 0.
                || rgb == Vec3::ZERO
                || bvh
                    .trace(p + n * BIAS, direction, (d - BIAS).max(0.), true)
                    .is_some()
            {
                Vec3::ZERO
            } else {
                rgb * cosine
            }
        })
        .sum()
}

/// The volume bounds only scope local reflectors. Real static geometry outside
/// those bounds still blocks the sky, including walls just beyond a fitted box.
fn escaped_sky(bvh: &Bvh<'_>, origin: Vec3, ray: Vec3, sky: Vec3) -> Vec3 {
    if sky == Vec3::ZERO || ray.y <= 0. || bvh.trace(origin, ray, FAR, true).is_some() {
        Vec3::ZERO
    } else {
        sky
    }
}

// Project the cosine lobe onto its unit disk. At lateral coordinate x
// the horizon cuts the disk at -normal.y * sqrt(1-x*x). Mapping only
// the portion above that chord gives (1+n.y)/2 exactly for open sky.
// These rays only replace direct sky visibility at the first reflector;
// local emitters and longer paths retain their original sampling pattern.
const SKY_RAYS: usize = 32;
#[derive(Clone, Copy)]
enum SkyRule {
    Interleaved,
    #[cfg(test)]
    Projected,
    #[cfg(test)]
    Legacy,
    #[cfg(test)]
    Reference,
}

// Interleave 16 disk orientations over each 4x4 block. Use probe texels,
// never the viewer, world position, or traversal order, to select a phase.
const PROBE_PHASES: usize = 16;
type SkyDisk = [(f32, f32, f32); SKY_RAYS];

fn probe_sample(ray: Vec3, edge: u32) -> usize {
    let (face, uv) = super::cube::from_direction(ray);
    let pixel = (uv * edge as f32).as_uvec2();
    let tile = (pixel.x & 3) + 4 * (pixel.y & 3);
    let phase = (tile as usize + face * 5) % PROBE_PHASES;
    let side = edge as usize / 4;
    let group = (face * side + pixel.y as usize / 4) * side + pixel.x as usize / 4;
    group * PROBE_PHASES + phase
}

fn sky_disk(radial: f32, angular: f32) -> SkyDisk {
    std::array::from_fn(|i| {
        let r = ((i as f32 + radial) / SKY_RAYS as f32).sqrt();
        let turns = (i as u32).reverse_bits() as f32 / 4_294_967_296. + angular;
        let (s, c) = (std::f32::consts::TAU * turns).sin_cos();
        let x = r * c;
        (x, r * s, (1. - x * x).max(0.).sqrt())
    })
}

fn sky_pattern(phase: usize) -> &'static SkyDisk {
    static DISKS: std::sync::OnceLock<[SkyDisk; PROBE_PHASES]> = std::sync::OnceLock::new();
    &DISKS.get_or_init(|| std::array::from_fn(|k| {
        // Coprime strides permute the radial sub-bins and rotate the
        // angular strata. Across the tile every fine bin is occupied once.
        let radial = ((k * 7 % PROBE_PHASES) as f32 + 0.5) / PROBE_PHASES as f32;
        let sub_bin = (k as f32 + 0.5) / PROBE_PHASES as f32;
        let angular = ((k * 13 % SKY_RAYS) as f32 + sub_bin) / SKY_RAYS as f32;
        sky_disk(radial, angular)
    }))[phase]
}

fn projected_sky(bvh: &Bvh<'_>, origin: Vec3, n: Vec3, sky: Vec3, disk: &SkyDisk) -> Vec3 {
    let fraction = (0.5 + 0.5 * n.y).clamp(0., 1.);
    if fraction == 0. || sky == Vec3::ZERO { return Vec3::ZERO; }
    let lateral = Vec3::Y.cross(n).try_normalize().unwrap_or(Vec3::X);
    let up = n.cross(lateral);
    let mut clear = 0;
    for &(x, y, height) in disk {
        let v = height + (y - height) * fraction;
        let z = (height*height - v*v).max(0.).sqrt();
        let ray = lateral*x + up*v + n*z;
        if ray.y > 0. && bvh.trace(origin, ray, FAR, true).is_none() {
            clear += 1;
        }
    }
    sky * (fraction * clear as f32 / SKY_RAYS as f32)
}

#[cfg(test)]
fn reference_sky(bvh: &Bvh<'_>, origin: Vec3, n: Vec3, sky: Vec3) -> Vec3 {
    // Independent full cosine disk, with below-horizon rays rejected.
    const COUNT: usize = 256;
    let axis = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let t = axis.cross(n).normalize();
    let b = n.cross(t);
    let mut sum = Vec3::ZERO;
    for i in 0..COUNT {
        let r2 = (i as f32 + 0.5) / COUNT as f32;
        let (s, c) = (2.3999631 * i as f32 + 0.321).sin_cos();
        let ray = (t*c + b*s) * r2.sqrt() + n * (1.-r2).sqrt();
        sum += escaped_sky(bvh, origin, ray, sky);
    }
    sum / COUNT as f32
}

fn secondary_gather(
    bvh: &Bvh<'_>,
    bounds: Bounds,
    lights: &[Light],
    p: Vec3,
    n: Vec3,
    local: LocalRule,
    sky: Vec3,
    extended: bool,
    sky_rule: SkyRule,
    sample: usize,
    emitters: &Emitters,
) -> Vec3 {
    let phase = sample % PROBE_PHASES;
    let sample_count = local.count();
    if sample_count == 0 {
        return Vec3::ZERO;
    }
    let reference = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let tangent = reference.cross(n).normalize();
    let bitangent = n.cross(tangent);
    let origin = p + n * BIAS;
    let mut incoming = emitters.gather(bvh, bounds, origin, n, sample);
    // Deterministic low-discrepancy samples: no frame-dependent noise or
    // extra runtime GPU work. The finite ray count is an offline bake budget.
    for i in 0..sample_count {
        let (r2, phi, seed) = local.sample(i, phase);
        let (sin, cos) = phi.sin_cos();
        let ray = (tangent * cos + bitangent * sin) * r2.sqrt() + n * (1. - r2).sqrt();
        if let Some((q, qn, color, glow, hit)) = surface_hit(bvh, bounds, origin, ray) {
            if glow != Vec3::ZERO {
                incoming += glow * emitters.weight(bvh, hit, q - origin, n, qn);
            }
            if color != Vec3::ZERO {
                incoming += color * direct(bvh, lights, q, qn);
                if extended {
                    incoming += continue_diffuse(bvh, bounds, lights, q, qn, color, seed, sky);
                }
            }
        } else {
            #[cfg(test)]
            if matches!(sky_rule, SkyRule::Legacy) {
                incoming += escaped_sky(bvh, origin, ray, sky);
            }
        }
    }
    let visible = match sky_rule {
        SkyRule::Interleaved if sky == Vec3::ZERO => Vec3::ZERO,
        SkyRule::Interleaved => projected_sky(bvh, origin, n, sky, sky_pattern(phase)),
        #[cfg(test)]
        SkyRule::Projected => {
            static FIXED: std::sync::OnceLock<SkyDisk> = std::sync::OnceLock::new();
            projected_sky(bvh, origin, n, sky, FIXED.get_or_init(|| sky_disk(0.5, 0.5 / SKY_RAYS as f32)))
        }
        #[cfg(test)]
        SkyRule::Legacy => Vec3::ZERO,
        #[cfg(test)]
        SkyRule::Reference => reference_sky(bvh, origin, n, sky),
    };
    incoming / sample_count as f32 + visible
}

fn occluded_anchor(bvh: &Bvh<'_>, centre: Vec3, candidate: Vec3, clearance: f32) -> bool {
    let delta = candidate - centre;
    let distance = delta.length();
    if distance > BIAS && bvh.trace(centre, delta / distance, distance + BIAS * 2., true).is_some() {
        return true;
    }
    let diag = 1. / 3f32.sqrt();
    let axis_rays = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
    let diagonal_rays = (0..8).map(|i| {
        Vec3::new(
            if i & 1 == 0 { -diag } else { diag },
            if i & 2 == 0 { -diag } else { diag },
            if i & 4 == 0 { -diag } else { diag },
        )
    });
    axis_rays.into_iter().chain(diagonal_rays)
        .any(|ray| bvh.trace(candidate, ray, clearance, true).is_some())
}

/// Choose the closest evaluated position to the nominal grid anchor, within
/// its original octant. Reject opaque surfaces and masked texels using the
/// same traversal as the bake. This is conservative placement, not per-pixel
/// probe visibility; separate rooms still need separate volumes.
fn spatial_origin(bvh: &Bvh<'_>, bounds: Bounds, octant: Vec3, expanded: bool) -> Option<Vec3> {
    let axis = octant * bounds.half;
    let target = bounds.centre + axis * 0.5;
    let clearance = (bounds.half.min_element() * 0.12).clamp(BIAS * 4., 0.15);
    if !occluded_anchor(bvh, bounds.centre, target, clearance) {
        return Some(target);
    }
    let nearest_clear = |steps: &[f32]| {
        let mut nearest = f32::INFINITY;
        let mut found = None;
        for &x in steps {
            for &y in steps {
                for &z in steps {
                    let point = bounds.centre + axis * Vec3::new(x, y, z);
                    let d2 = point.distance_squared(target);
                    if d2 > 0. && d2 < nearest
                        && !occluded_anchor(bvh, bounds.centre, point, clearance)
                    {
                        nearest = d2;
                        found = Some(point);
                    }
                }
            }
        }
        found
    };
    nearest_clear(&[0.5, 0.32, 0.68]).or_else(|| {
        // Large galleries can be obstructed at every regular candidate.
        // Search farther toward a clear walkway without crossing octants.
        expanded.then(|| nearest_clear(&[0.18, 0.25, 0.5, 0.68, 0.8])).flatten()
    })
}

// Sample static line-of-sight independently of captured radiance. The bounded
// grid still cannot represent moving occluders. Only bake it on request.
fn visibility_grid(bvh: &Bvh<'_>, bounds: Bounds, origins: &super::SampleOrigins, edge: usize) -> Box<super::VisibilityGrid> {
    debug_assert!(edge == super::VIS_EDGE || edge == super::LEGACY_EDGE);
    let height = super::VIS_HEIGHT;
    let dims = Vec3::new(edge as f32, height as f32, edge as f32);
    let mut grid = vec![[0u32; 4]; edge * height * edge / 16].into_boxed_slice();
    for z in 0..edge {
        for y in 0..height {
            for x in 0..edge {
                let p = bounds.min() + 2. * bounds.half *
                    ((Vec3::new(x as f32, y as f32, z as f32) + 0.5) / dims);
                let mut visible = 0u32;
                for (i, o) in origins.iter().enumerate() {
                    let delta = p - Vec3::new(o[0], o[1], o[2]);
                    let d = delta.length();
                    if d <= 2. * BIAS || bvh.trace(Vec3::new(o[0], o[1], o[2]),
                        delta / d, d - BIAS, true).is_none() {
                        visible |= 1 << i;
                    }
                }
                let linear = x + edge * (y + height * z);
                grid[linear / 16][linear / 4 % 4] |= visible << (8 * (linear % 4));
            }
        }
    }
    grid
}

#[derive(Clone, Copy)]
enum Placement<'a> {
    // Empty flags keep the spatial bake test helpers' original defaults.
    GeometryAware(&'a [bool]),
    #[cfg(test)]
    Fixed,
    #[cfg(test)]
    PriorGeometryAware,
}

#[derive(Default, Debug)]
pub(crate) struct PlacementAudit {
    pub unchanged: usize,
    pub relocated: usize,
    pub centre_fallback: usize,
}

#[cfg(test)]
pub(crate) fn bake(
    bounds: &[Bounds],
    inputs: &[MeshInput<'_>],
    lights: &[Light],
) -> Result<ProbeSet> {
    bake_with_sky(bounds, inputs, lights, &[])
}

#[cfg(test)]
pub(crate) fn bake_with_sky(
    bounds: &[Bounds],
    inputs: &[MeshInput<'_>],
    lights: &[Light],
    room_sky: &[Vec3],
) -> Result<ProbeSet> {
    bake_spatial(bounds, inputs, lights, room_sky, &[], &[], &[], &[])
}

#[cfg(test)]
pub(crate) fn bake_spatial(
    bounds: &[Bounds],
    inputs: &[MeshInput<'_>],
    lights: &[Light],
    room_sky: &[Vec3],
    spatial_rooms: &[bool],
    extended_rooms: &[bool],
    depth_rooms: &[bool],
    hires_rooms: &[bool],
) -> Result<ProbeSet> {
    bake_configured(bounds, inputs, lights, room_sky, spatial_rooms, extended_rooms, depth_rooms, hires_rooms, &[])
}

pub(crate) fn bake_configured(
    bounds: &[Bounds],
    inputs: &[MeshInput<'_>],
    lights: &[Light],
    room_sky: &[Vec3],
    spatial_rooms: &[bool],
    extended_rooms: &[bool],
    depth_rooms: &[bool],
    hires_rooms: &[bool],
    visibility_rooms: &[bool],
) -> Result<ProbeSet> {
    ensure!(visibility_rooms.is_empty() || visibility_rooms.len() == bounds.len(),
        "Invalid per-room probe visibility flags");
    bake_impl(SkyRule::Interleaved, bounds, inputs, lights, LocalRule::Guided, room_sky, spatial_rooms, extended_rooms, depth_rooms, hires_rooms,
        Placement::GeometryAware(visibility_rooms), &mut PlacementAudit::default())
}

#[cfg(test)]
pub(crate) fn bake_spatial_comparison(
    bounds: &[Bounds],
    inputs: &[MeshInput<'_>],
    lights: &[Light],
    room_sky: &[Vec3],
    spatial_rooms: &[bool],
    geometry_aware: bool,
    prior_spatial: bool,
    extended_rooms: &[bool],
    depth_rooms: &[bool],
    hires_rooms: &[bool],
) -> Result<(ProbeSet, PlacementAudit)> {
    let mut audit = PlacementAudit::default();
    let placement = if !geometry_aware { Placement::Fixed } else if prior_spatial {
        Placement::PriorGeometryAware
    } else { Placement::GeometryAware(&[]) };
    let probes = bake_impl(SkyRule::Interleaved, bounds, inputs, lights, LocalRule::Guided, room_sky, spatial_rooms, extended_rooms, depth_rooms, hires_rooms,
        placement, &mut audit)?;
    Ok((probes, audit))
}

#[cfg(test)]
pub(crate) fn sky_comparison(
    bounds: Bounds, inputs: &[MeshInput<'_>], sky: Vec3, variant: &str,
) -> Result<ProbeSet> {
    let rule = match variant {
        "interleaved" => SkyRule::Interleaved,
        "legacy" => SkyRule::Legacy,
        "projected" => SkyRule::Projected,
        "reference" => SkyRule::Reference,
        _ => anyhow::bail!("unknown comparison path: {variant}"),
    };
    bake_impl(rule, &[bounds], inputs, &[], LocalRule::Fixed, &[sky], &[], &[], &[], &[],
        Placement::GeometryAware(&[]), &mut PlacementAudit::default())
}

#[test]
fn projected_sky_matches_open_hemisphere_for_all_slopes() {
    let bvh = Bvh::new(Vec::new());
    let sky = Vec3::new(0.25, 1., 1.5);
    for i in -10..=10 {
        let y = i as f32 / 10.;
        for phi in [0_f32, 0.5, 1.6, 2.7] {
            let h = (1.-y*y).sqrt();
            let n = Vec3::new(h*phi.cos(), y, h*phi.sin());
            for phase in 0..PROBE_PHASES {
                let observed = projected_sky(&bvh, Vec3::ZERO, n, sky, sky_pattern(phase));
                assert!(observed.abs_diff_eq(sky*(0.5+0.5*y), 1e-5), "{n:?}: {observed:?}");
            }
        }
    }
}

#[test]
fn sky_phases_cover_every_probe_tile_independent_of_capture_order() {
    for edge in [EDGE / 2, EDGE, HIGH_EDGE] {
        let mut phases = Vec::new();
        Cube::capture(edge, |ray| {
            phases.push(probe_sample(ray, edge));
            Vec3::ZERO
        });
        let mut sorted = phases.clone();
        sorted.sort_unstable();
        assert!(sorted.iter().copied().eq(0..sorted.len()));
        let edge = edge as usize;
        for face in phases.chunks_exact(edge * edge) {
            for y in (0..edge).step_by(4) {
                for x in (0..edge).step_by(4) {
                    let mut used = [false; PROBE_PHASES];
                    for row in y..y + 4 {
                        for column in x..x + 4 {
                            used[face[row * edge + column] % PROBE_PHASES] = true;
                        }
                    }
                    assert!(used.into_iter().all(|flag| flag));
                }
            }
        }
        let (_, depth) = Cube::capture_with_distance(edge as u32, |ray| {
            let index = probe_sample(ray, edge as u32) % PROBE_PHASES;
            (Vec3::ZERO, index as f32 / PROBE_PHASES as f32)
        });
        for (index, bits) in phases.into_iter().zip(depth) {
            assert_eq!(bits, super::cube::to_f16((index % PROBE_PHASES) as f32 / PROBE_PHASES as f32));
        }
    }
}

#[test]
fn sky_tile_resolves_narrow_occluders_between_fixed_rays() {
    // A vertical screen centred on +X subtends +/- half_width radians.
    // With an upward normal azimuth is uniform, so blocked energy is
    // half_width / pi. A height of 1000 exceeds every sample's crossing.
    let screen = |p| Face {
        p, color: [Vec3::ONE; 3], uvs: &[], material: None,
    };
    for half_width in [0.04_f32, 0.15, 0.32, 0.93] {
        let d = half_width.tan();
        let a = Vec3::new(1., 0., -d);
        let b = Vec3::new(1., 0., d);
        let h = Vec3::Y * 1000.;
        let bvh = Bvh::new(vec![screen([a, b, a + h]), screen([b, b + h, a + h])]);
        let visibility = |disk| projected_sky(&bvh, Vec3::ZERO, Vec3::Y, Vec3::ONE, disk).x;
        let target = 1. - half_width / std::f32::consts::PI;
        let mean = (0..PROBE_PHASES).map(|k| visibility(sky_pattern(k))).sum::<f32>()
            / PROBE_PHASES as f32;
        assert!((mean - target).abs() <= 1. / (SKY_RAYS * PROBE_PHASES) as f32);
        let fixed = visibility(&sky_disk(0.5, 0.5 / SKY_RAYS as f32));
        assert!((mean - target).abs() < (fixed - target).abs());
    }
}

#[cfg(test)]
pub(super) fn bake_without_secondary_rays(
    bounds: &[Bounds], inputs: &[MeshInput<'_>], lights: &[Light],
) -> Result<ProbeSet> {
    bake_impl(SkyRule::Interleaved, bounds, inputs, lights, LocalRule::Disabled, &[], &[], &[], &[], &[],
        Placement::GeometryAware(&[]), &mut PlacementAudit::default())
}

#[cfg(test)]
pub(crate) fn local_comparison(
    bounds: Bounds, inputs: &[MeshInput<'_>], lights: &[Light], variant: &str,
) -> Result<ProbeSet> {
    let local = if variant == "reference" {
        let dense = std::env::var_os("RUST3D_LOCAL_DENSE_CHECK").is_some();
        LocalRule::Reference(if dense { 1024 } else { 128 })
    } else if variant == "tiled" { LocalRule::Tiled } else { LocalRule::Fixed };
    bake_impl(SkyRule::Interleaved, &[bounds], inputs, lights, local, &[], &[], &[], &[], &[],
        Placement::GeometryAware(&[]), &mut PlacementAudit::default())
}

#[cfg(test)]
pub(super) fn bake_reflection_resolution(
    bounds: &[Bounds], inputs: &[MeshInput<'_>], edge: u32,
) -> Result<ProbeSet> {
    ensure!(edge == EDGE || edge == HIGH_EDGE, "Unsupported reflection resolution");
    bake_impl(SkyRule::Interleaved, bounds, inputs, &[], LocalRule::Guided, &[], &[], &[], &vec![true; bounds.len()],
        &vec![edge == HIGH_EDGE; bounds.len()], Placement::GeometryAware(&[]), &mut PlacementAudit::default())
}

fn bake_impl(
    sky_rule: SkyRule,
    bounds: &[Bounds],
    inputs: &[MeshInput<'_>],
    lights: &[Light],
    local: LocalRule,
    room_sky: &[Vec3],
    spatial_rooms: &[bool],
    extended_rooms: &[bool],
    depth_rooms: &[bool],
    hires_rooms: &[bool],
    placement: Placement<'_>,
    audit: &mut PlacementAudit,
) -> Result<ProbeSet> {
    ensure!(hires_rooms.is_empty() || hires_rooms.len() == bounds.len(), "Invalid per-room reflection resolution flags");
    ensure!(hires_rooms.iter().enumerate().all(|(i,&high)| !high || depth_rooms.get(i).copied().unwrap_or(false)),
        "High detail reflection requires depth correction");
    ensure!(depth_rooms.is_empty() || depth_rooms.len() == bounds.len(),
        "Invalid per-room reflection depth flags");
    ensure!(extended_rooms.is_empty() || extended_rooms.len() == bounds.len(),
        "Invalid per-room extended bounce flags");
    ensure!(spatial_rooms.is_empty() || spatial_rooms.len() == bounds.len(),
        "Invalid per-room diffuse sampling flags");
    ensure!(room_sky.is_empty() || (room_sky.len() == bounds.len()
        && room_sky.iter().all(|&c| c.cmpge(Vec3::ZERO).all() && c.cmple(Vec3::splat(64.)).all())),
        "Invalid per-room skylight");
    validate_bounds(bounds.iter())?;
    let mut faces = Vec::new();
    for input in inputs {
        let mesh = input.mesh;
        // Reuse the bounded static CPU work budget of the directional bake;
        // this does not affect project or asset loading.
        ensure!(
            faces.len() + mesh.vertices.len() / 3 <= crate::light_bake::MAX_TRIANGLES,
            "Room bake geometry is too dense; hide unrelated Static actors and retry"
        );
        let mut prims = mesh.primitives.iter().peekable();
        for (i, v) in mesh.vertices.chunks_exact(3).enumerate() {
            let first = i * 3;
            while prims
                .peek()
                .is_some_and(|p| (p.first + p.count) as usize <= first)
            {
                prims.next();
            }
            let material = prims
                .peek()
                .filter(|p| p.first as usize <= first)
                .and_then(|p| mesh.materials.get(p.material));
            if material.is_some_and(|m| m.uses_blending()) {
                continue;
            }
            let face = Face {
                p: std::array::from_fn(|k| {
                    input
                        .world
                        .transform_point3(Vec3::from_array(v[k].position))
                }),
                color: std::array::from_fn(|k| Vec3::from_array(v[k].color) * input.tint),
                uvs: mesh.uvs.get(first..).map_or(&[], |uvs| &uvs[..uvs.len().min(3)]),
                material,
            };
            ensure!(
                face.p.iter().all(|p| p.is_finite()),
                "Invalid room-bake geometry"
            );
            if face.normal() != Vec3::ZERO {
                faces.push(face);
            }
        }
    }
    ensure!(
        !faces.is_empty(),
        "Room Lighting needs visible Static geometry"
    );
    let bvh = Bvh::new(faces);
    let probes = bounds
        .iter()
        .enumerate()
        .map(|(i, &bounds)| {
            let sky = room_sky.get(i).copied().unwrap_or(Vec3::ZERO);
            let extended = extended_rooms.get(i).copied().unwrap_or(false);
            let reflection_depth = depth_rooms.get(i).copied().unwrap_or(false);
            let depth_edge = if hires_rooms.get(i).copied().unwrap_or(false) { HIGH_EDGE } else { EDGE };
            let distance_scale = bounds.half.length() + 0.01;
            // When comparing secondary ray patterns, hold the primary
            // diffuse estimate fixed across all of them. Only the no-gather
            // test control uses the original cube grid for both channels.
            let emitters = if local.count() > 0 {
                Emitters::new(&bvh, bounds)
            } else { Emitters::default() };
            let unguided = Emitters::default();
            let secondary = if matches!(local, LocalRule::Guided) { &emitters } else { &unguided };
            let evaluate = |origin, ray, edge| {
                let Some((p, n, color, glow, hit)) = surface_hit(&bvh, bounds, origin, ray) else {
                    let air = escaped_sky(&bvh, origin, ray, sky);
                    return (air, 1., air);
                };
                // Keep miss=1 distinct after binary16 rounding; normalize so
                // very large rooms cannot overflow the existing cube payload.
                let depth = (p.distance(origin) / distance_scale).clamp(0.000001, 0.999);
                let diffuse_glow = emitters.grid_emission(
                    &bvh, hit, ray, p.distance_squared(origin), edge, glow,
                );
                if color == Vec3::ZERO {
                    return (glow, depth, diffuse_glow);
                }
                let irradiance = direct(&bvh, lights, p, n);
                let sample = probe_sample(ray, edge);
                let indirect = secondary_gather(&bvh, bounds, lights, p, n, local, sky, extended, sky_rule, sample, secondary);
                let reflected = color * (irradiance + indirect);
                (glow + reflected, depth, diffuse_glow + reflected)
            };
            let project = |cube: &Cube, origin, edge| {
                let mut sh = cube.diffuse();
                emitters.add_primary(&bvh, bounds, origin, edge, &mut sh);
                sh
            };
            let capture_diffuse = |edge, origin| {
                let cube = Cube::capture_room(edge, |ray| evaluate(origin, ray, edge).2);
                project(&cube, origin, edge)
            };
            // High detail refines the reflection only. Keep primary-light
            // quadrature on the same 32px diffuse grid at both resolutions.
            let (cap, distances, sh) = if reflection_depth && depth_edge != EDGE {
                let (cap, depths) = Cube::capture_with_distance(depth_edge, |ray| {
                    let (rgb, depth, _) = evaluate(bounds.centre, ray, depth_edge);
                    (rgb, depth)
                });
                (cap, depths, capture_diffuse(EDGE, bounds.centre))
            } else if emitters.active() {
                let (cap, depths, weighted) =
                    Cube::capture_split(EDGE, |ray| evaluate(bounds.centre, ray, EDGE));
                (cap, depths, project(&weighted, bounds.centre, EDGE))
            } else {
                let (cap, depths) = if reflection_depth {
                    Cube::capture_with_distance(EDGE, |ray| {
                        let (rgb, depth, _) = evaluate(bounds.centre, ray, EDGE);
                        (rgb, depth)
                    })
                } else {
                    (Cube::capture_room(EDGE, |ray| evaluate(bounds.centre, ray, EDGE).0), Vec::new())
                };
                let sh = cap.diffuse();
                (cap, depths, sh)
            };
            let mut origins = [[0.; 4]; 8];
            let spatial = spatial_rooms.get(i).copied().unwrap_or(false).then(|| {
                Box::new(std::array::from_fn(|corner| {
                    let octant = Vec3::new(
                        f32::from(corner & 1 != 0) * 2. - 1.,
                        f32::from(corner & 2 != 0) * 2. - 1.,
                        f32::from(corner & 4 != 0) * 2. - 1.,
                    );
                    let nominal = bounds.centre + bounds.half * (octant * 0.5);
                    let recommended = match placement {
                        Placement::GeometryAware(_) => spatial_origin(&bvh, bounds, octant, true),
                        #[cfg(test)]
                        Placement::PriorGeometryAware => spatial_origin(&bvh, bounds, octant, false),
                        #[cfg(test)]
                        Placement::Fixed => {
                            let crowded = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z]
                                .into_iter().any(|axis| bvh.trace(nominal, axis, BIAS * 4., true).is_some());
                            (!crowded).then_some(nominal)
                        }
                    };
                    let Some(origin) = recommended else {
                        audit.centre_fallback += 1;
                        origins[corner] = bounds.centre.extend(0.).to_array();
                        return sh;
                    };
                    if origin.distance_squared(nominal) > 1e-8 {
                        audit.relocated += 1;
                    } else {
                        audit.unchanged += 1;
                    }
                    origins[corner] = origin.extend(1.).to_array();
                    capture_diffuse(EDGE / 2, origin)
                }))
            });
            let sample_origins = (spatial.is_some() && matches!(placement, Placement::GeometryAware(_)))
                .then_some(origins);
            let visibility = match (sample_origins.as_ref(), placement) {
                (Some(o), Placement::GeometryAware(flags)) if flags.get(i).copied().unwrap_or(true) => {
                    let edge = super::VIS_EDGE;
                    #[cfg(test)]
                    let edge = if std::env::var_os("RUST3D_LEGACY_ROOM_GRID").is_some() {
                        super::LEGACY_EDGE
                    } else { edge };
                    Some(visibility_grid(&bvh, bounds, o, edge))
                }
                _ => None,
            };
            #[cfg(test)]
            if std::env::var_os("RUST3D_AUDIT_RECEIVER_VISIBILITY").is_some() {
                if let (Some(o), Some(grid)) = (&sample_origins, &visibility) {
                    for offset in [Vec3::ZERO, Vec3::new(0.07, -0.05, 0.11)] {
                        audit_receiver_visibility(&bvh, bounds, o, grid, offset);
                    }
                    if std::env::var_os("RUST3D_AUDIT_EXTRA_ORIGIN").is_some() {
                        audit_receiver_visibility(&bvh, bounds, o, grid, Vec3::new(-0.2, 0.02, -0.23));
                    }
                }
            }
            let mut mips = cap.mips();
            if reflection_depth {
                debug_assert_eq!(mips[0].1.len() / 4, distances.len());
                for (rgba, distance) in mips[0].1.chunks_exact_mut(4).zip(distances) {
                    rgba[3] = distance;
                }
            }
            Probe { bounds, sh, spatial, sample_origins, visibility, reflection_depth, mips }
        })
        .collect();
    let set = ProbeSet { probes };
    set.validate()?;
    Ok(set)
}

#[test]
fn authored_cone_shapes_baked_illumination_and_invalidates_old_bake() {
    let crate::project::SceneActor::SpotLight(base) =
        crate::project::SceneActorKind::SpotLight.settings()
    else { unreachable!() };
    let base = crate::project::LightSettings { cone_deg: 60., range: 8., ..base };
    let make = |spot_inner_cone_deg| Light::from_actor(
        SceneActor::SpotLight(crate::project::LightSettings { spot_inner_cone_deg, ..base }),
        Mat4::IDENTITY,
    ).unwrap();
    let legacy = make(None);
    let soft = make(Some(12.));
    let hard = make(Some(60.));
    let light_at = |light: &Light, degrees: f32| {
        let theta = degrees.to_radians();
        light.at(Vec3::new(theta.sin(), 0., -theta.cos()) * 2.).2.x
    };
    let full = light_at(&legacy, 0.);
    assert!(full > 0.);
    assert_eq!(light_at(&soft, 0.), full);
    assert!((light_at(&hard, 45.) - full).abs() < 1e-5);
    assert!(light_at(&soft, 45.) < light_at(&legacy, 45.) * 0.7);
    assert_eq!(light_at(&soft, 65.), 0.);
    assert_eq!(light_at(&hard, 65.), 0.);
    let key = |light: &Light| {
        let mut hash = Fingerprint::new();
        light.signature(&mut hash);
        hash.finish()
    };
    assert_ne!(key(&legacy), key(&soft));
    assert_ne!(key(&soft), key(&hard));
}

#[test]
fn geometry_aware_probe_stays_on_the_visible_side_of_a_partition() {
    let bounds = Bounds { centre: Vec3::ZERO, half: Vec3::splat(2.) };
    let wall = |x| {
        let [a, b, c, d] = [
            Vec3::new(x, -2., -2.), Vec3::new(x, 2., -2.),
            Vec3::new(x, 2., 2.), Vec3::new(x, -2., 2.),
        ];
        Bvh::new(vec![[a, b, c], [a, c, d]].into_iter().map(|p| Face {
            p, color: [Vec3::ONE; 3], uvs: &[], material: None,
        }).collect())
    };
    let geometry = wall(0.88);
    assert!(occluded_anchor(&geometry, bounds.centre, Vec3::ONE, 0.15));
    let moved = spatial_origin(&geometry, bounds, Vec3::ONE, true).unwrap();
    assert!(moved.distance(Vec3::new(0.64, 1., 1.)) < 1e-5);
    assert!(!occluded_anchor(&geometry, bounds.centre, moved, 0.15));
    assert_eq!(spatial_origin(&geometry, bounds, -Vec3::ONE, true), Some(-Vec3::ONE));
    let close = wall(0.60);
    assert_eq!(spatial_origin(&close, bounds, Vec3::ONE, false), None);
    let expanded = spatial_origin(&close, bounds, Vec3::ONE, true).unwrap();
    assert!(expanded.x < 0.45);
    assert_eq!(spatial_origin(&wall(0.50), bounds, Vec3::ONE, true), None,
        "when no safe in-octant candidate remains, the caller must use the centre sample");
}

#[test]
fn spatial_visibility_masks_do_not_pass_through_an_opaque_divider() {
    let bounds = Bounds { centre: Vec3::ZERO, half: Vec3::splat(2.) };
    let [a, b, c, d] = [
        Vec3::new(0., -2., -2.), Vec3::new(0., 2., -2.),
        Vec3::new(0., 2., 2.), Vec3::new(0., -2., 2.),
    ];
    let bvh = Bvh::new(vec![[a, b, c], [a, c, d]].into_iter().map(|p| Face {
        p, color: [Vec3::ONE; 3], uvs: &[], material: None,
    }).collect());
    let origins = std::array::from_fn(|i| [
        if i & 1 == 0 { -1. } else { 1. },
        if i & 2 == 0 { -1. } else { 1. },
        if i & 4 == 0 { -1. } else { 1. }, 1.
    ]);
    let grid = visibility_grid(&bvh, bounds, &origins, super::LEGACY_EDGE);
    for z in 0..8 {
        for y in 0..8 {
            for x in 0..8 {
                let i = x + 8 * (y + 8 * z);
                let m = (grid[i / 16][i / 4 % 4] >> (8 * (i % 4))) & 255;
                assert_eq!(m, if x < 4 { 0x55 } else { 0xaa });
            }
        }
    }
}

#[test]
fn diffuse_transport_uses_linear_metallic_blue_and_its_own_coordinates() -> Result<()> {
    use crate::mesh::{ImportedImage, TextureMap, Wrap};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/import/material-panels.glb");
    let mut m = crate::import::load(&path)?.materials.remove(0);
    m.base_color = [1.; 4];
    m.base_color_texture = None;
    m.alpha_cutoff = None;
    m.emissive_texture = None;
    m.emissive = [0.25, 0., 0.];
    m.unlit = false;
    m.metallic = 0.75;
    m.uv_tiling = [2., 1.];
    m.metal_rough_texture = Some(TextureMap {
        image: std::sync::Arc::new(ImportedImage {
            name: "packed".into(), width: 3, height: 1,
            rgba: vec![255, 255, 0, 255, 0, 0, 128, 255, 0, 0, 255, 255],
        }),
        tex_coord: 1, uv_transform: glam::Affine2::IDENTITY,
        wrap_u: Wrap::Repeat, wrap_v: Wrap::Clamp,
        min_linear: false, mag_linear: false, mip_linear: None,
    });
    let uvs = [0., 0.25, 0.40].map(|x| TexCoords {
        metal_rough: [x, 0.], ..Default::default()
    });
    let sample = |mat: &Material, w| {
        Face {
            p: [Vec3::ZERO, Vec3::X, Vec3::Y],
            color: [Vec3::ONE; 3], uvs: &uvs, material: Some(mat),
        }.optics(w).unwrap()
    };
    let glow = Vec3::X * 0.25;
    assert_eq!(sample(&m, Vec3::X), (Vec3::ONE, glow));
    let mid = Vec3::splat(1. - 0.75 * (128. / 255.));
    assert_eq!(sample(&m, Vec3::Y), (mid, glow));
    assert_eq!(sample(&m, Vec3::new(0.5, 0., 0.5)), (mid, glow));
    assert_eq!(sample(&m, Vec3::Z), (Vec3::splat(0.25), glow));
    m.metallic = 1.;
    assert_eq!(sample(&m, Vec3::Z), (Vec3::ZERO, glow));
    m.metal_rough_texture = None;
    assert_eq!(sample(&m, Vec3::X), (Vec3::ZERO, glow));
    Ok(())
}

// Compare grid interpolation to fresh line-of-sight rays, before SH
// weighting. This measures mask accuracy, not final rendered brightness.
#[cfg(test)]
fn audit_receiver_visibility(
    bvh: &Bvh<'_>,
    bounds: Bounds,
    origins: &super::SampleOrigins,
    grid: &super::VisibilityGrid,
    offset: Vec3,
) {
    let edge = if grid.len() == super::FINE_BYTES / 16 { super::VIS_EDGE } else { super::LEGACY_EDGE };
    let height = super::VIS_HEIGHT;
    let dims = Vec3::new(edge as f32, height as f32, edge as f32);
    let mut error = [[0.0f64; 2]; 3];
    let mut mixed = 0usize;
    let mut blocked_share = [0f64; 2];
    let mut affected = 0usize;
    let mut worsened = 0usize;
    let smooth = |lo: f32, hi: f32, x: f32| {
        let t = ((x - lo) / (hi - lo)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let origin = bounds.centre + offset * bounds.half;
    let mut counts = [0usize; 2];
    const RAYS: usize = 4096;
    for i in 0..RAYS {
        let y = 1. - (i as f32 + 0.5) * 2. / RAYS as f32;
        let r = (1. - y * y).sqrt();
        let (s, c) = (i as f32 * 2.3999631).sin_cos();
        let ray = Vec3::new(c * r, y, s * r);
        let Some((p, n, _, _, _)) = surface_hit(bvh, bounds, origin, ray) else {
            continue;
        };
        let pos = ((p - bounds.min()) / (2. * bounds.half) * dims - 0.5)
            .clamp(Vec3::ZERO, dims - 1.);
        let grid_n = (n * bounds.half / dims).normalize();
        let fade = if edge == super::LEGACY_EDGE { 0.25 } else { 0.1 + 0.15 * grid_n.y.abs() };
        let mut estimate = [[0.0f32; 8]; 2];
        let mut sum = [0.0f32; 2];
        let mut obstructed = 0.;
        let mut open_links = 0.;
        for corner in 0usize..8 {
            let ix = |bit: usize| ((corner >> bit) & 1usize) as f32;
            let cell = pos.floor() + Vec3::new(ix(0), ix(1), ix(2));
            let d = cell - pos;
            let w = (1. - d.x.abs()) * (1. - d.y.abs()) * (1. - d.z.abs());
            if w == 0. {
                continue;
            }
            let a = (1. + grid_n.dot(d) / fade).clamp(0., 1.);
            let k = cell.x as usize + edge * (cell.y as usize + height * cell.z as usize);
            let mask = grid[k / 16][k / 4 % 4] >> (8 * (k % 4));
            for (j, weight) in [w, w * a * a * (3. - 2. * a)].into_iter().enumerate() {
                sum[j] += weight;
                if j == 1 {
                    if mask & 255 != 255 { obstructed += weight; }
                    open_links += weight * (mask & 255).count_ones() as f32;
                }
                for (slot, v) in estimate[j].iter_mut().enumerate() {
                    *v += weight * ((mask >> slot) & 1) as f32;
                }
            }
        }
        // Estimate normalized probe contribution (flat geometric normal,
        // no normal map), not just unweighted visibility classification.
        let t = ((p - bounds.centre) / bounds.half + 0.5).clamp(Vec3::ZERO, Vec3::ONE);
        let openness = (open_links / (8. * sum[1])).clamp(0., 1.);
        let mut total = [0f32; 4];
        let mut blocked = [0f32; 4];
        let mut raw = 0.;
        let mut visible_count = 0;
        let mut front_support = 0f32;
        for (k, o) in origins.iter().enumerate() {
            let q = p + n * (2. * BIAS);
            let to_probe = Vec3::new(o[0], o[1], o[2]) - q;
            let d = to_probe.length();
            let visible =
                usize::from(d <= 2. * BIAS || bvh.trace(q, to_probe / d, d - BIAS, true).is_none());
            counts[visible] += 1;
            let sided = (estimate[1][k] / sum[1]).clamp(0., 1.);
            let delta = Vec3::new(o[0], o[1], o[2]) - p;
            let cosine = delta.dot(n) / delta.length().max(1e-4);
            let original = receiver_confidence(sided, cosine);
            let (horizon, refined) = if edge == super::LEGACY_EDGE {
                (original, original)
            } else {
                front_support = front_support.max(front_evidence(sided, cosine));
                let rear = original * receiver_horizon(cosine, -delta.dot(n));
                (rear, rear * front_link_gain(original, cosine, openness))
            };
            let blend = |bit: usize| if k & (1 << bit) != 0 { t[bit] } else { 1. - t[bit] };
            let face = 0.08 + 0.92 * smooth(-0.12, 0.45, cosine);
            let base = blend(0) * blend(1) * blend(2) * face;
            let available = base + obstructed / sum[1] * 0.0125 * face;
            raw += available * sided * sided;
            visible_count += visible;
            for (j, w) in [base, available * original * original,
                           available * horizon * horizon, available * refined * refined]
                .into_iter().enumerate()
            {
                total[j] += w;
                if visible == 0 { blocked[j] += w; }
            }
            for (j, value) in [estimate[0][k] / sum[0], sided, refined].into_iter().enumerate() {
                error[j][visible] += f64::from((value - visible as f32).abs());
            }
        }
        if (1..8).contains(&visible_count) {
            mixed += 1;
            let prior = smooth(0.001, 0.03, raw.max(total[1]));
            let fractions = [prior, prior.max(front_support)].map(|confidence| {
                let trust = confidence * smooth(0., 0.001, total[1]);
                (1. - trust) * blocked[0] / total[0].max(1e-6)
                    + trust * blocked[3] / total[3].max(1e-6)
            });
            for (sum, fraction) in blocked_share.iter_mut().zip(fractions) {
                *sum += f64::from(fraction);
            }
            affected += usize::from((fractions[1] - fractions[0]).abs() > 1e-6);
            worsened += usize::from(fractions[1] > fractions[0] + 1e-6);
        }
    }
    if mixed > 0 {
        let mean = blocked_share.map(|v| v / mixed as f64);
        eprintln!("Mixed receivers {mixed}; mean blocked weight [front, reserve] {mean:?}; affected {affected}; worsened {worsened}");
    }
    eprintln!(
        "Probe {edge}×{height}×{edge} {offset:?} [blocked, visible] counts {counts:?}; absolute error sums [raw, sided, refined] {error:?}"
    );
}

// Mirror the extra evidence used only by fine-grid fallback. It
// changes the normalized mixture, never the binary visibility record.
#[cfg(test)]
fn front_evidence(coverage: f32, cosine: f32) -> f32 {
    let ease = |x: f32| {
        let t = x.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    ease((cosine - 0.05) / 0.4) * ease(2. * coverage - 1.)
}

#[test]
fn reserve_requires_a_clear_front_majority() {
    assert_eq!(front_evidence(1., 0.8), 1.);
    for i in 0..=100 {
        let t = i as f32 / 100.;
        assert_eq!(front_evidence(t, -0.5), 0.);
        assert_eq!(front_evidence(0.5 * t, 1.), 0.);
        let v = front_evidence(t, 0.8);
        assert!(v >= front_evidence(t - 0.01, 0.8) && v <= 1.);
    }
}

// CPU mirror of the spatial visibility response in viewport.wgsl. This
// only runs in tests: the bake still writes the original binary masks.
#[cfg(test)]
fn receiver_confidence(coverage: f32, cosine: f32) -> f32 {
    let smooth = |x: f32| {
        let t = x.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let front = smooth(1. + 8. * cosine);
    smooth(coverage / 0.95) * (front + (1. - front) * coverage * coverage)
}

// Test mirror of the fine-grid front-facing confidence adjustment.
#[cfg(test)]
fn front_link_gain(confidence: f32, cosine: f32, openness: f32) -> f32 {
    let t = ((cosine - 0.05) / 0.4).clamp(0., 1.);
    let facing = t * t * (3. - 2. * t);
    1. + facing * (1. - confidence) * (confidence - (0.4 + 0.1 * openness))
}

#[test]
fn front_links_recover_majorities_without_opening_sealed_paths() {
    for openness in [0., 0.25, 0.5, 1.] {
        for cosine in [-1., 0., 0.05, 0.25, 0.45, 1.] {
            let curve = |v| v * front_link_gain(v, cosine, openness);
            assert_eq!(curve(0.), 0.);
            assert_eq!(curve(1.), 1.);
            let mut last = 0.;
            for i in 0..=100 {
                let v = i as f32 / 100.;
                let adjusted = curve(v);
                assert!((last..=1.).contains(&adjusted));
                if cosine <= 0.05 { assert_eq!(adjusted, v); }
                last = adjusted;
            }
            if cosine >= 0.45 {
                assert!(curve(0.75) > 0.75 && curve(0.25) < 0.25);
            }
        }
    }
}

// Fine-grid geometric horizon, before the shader's confidence squaring.
#[cfg(test)]
fn receiver_horizon(cosine: f32, rear_distance: f32) -> f32 {
    let smooth = |x: f32| {
        let t = x.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let rear = smooth((-cosine - 0.4) / 0.25)
        * smooth((rear_distance - 2. * BIAS) / (2. * BIAS));
    1. - 0.75 * rear
}

#[test]
fn fine_horizon_preserves_front_grazing_and_near_plane_links() {
    for cosine in [-0.4, -0.15, 0., 0.5, 1.] {
        assert_eq!(receiver_horizon(cosine, 1.), 1.);
    }
    assert_eq!(receiver_horizon(-1., 2. * BIAS), 1.);
    assert_eq!(receiver_horizon(-1., 4. * BIAS), 0.25);
    let mut previous = 1.;
    for step in 0..=100 {
        let current = receiver_horizon(-(step as f32) / 100., 0.5);
        assert!((0.25..=previous).contains(&current));
        previous = current;
    }
}

#[test]
fn mixed_visibility_fades_behind_the_wall_without_clipping_open_probes() {
    for i in -16..=16 {
        let cosine = i as f32 / 16.;
        assert_eq!(receiver_confidence(0., cosine), 0.);
        assert_eq!(receiver_confidence(1., cosine), 1.);
        let mut previous = 0.;
        for j in 1..=100 {
            let v = receiver_confidence(j as f32 / 100., cosine);
            assert!((previous..=1.).contains(&v));
            previous = v;
        }
    }
    assert!(receiver_confidence(0.5, -1.) < 0.15);
    assert!(receiver_confidence(0.5, 0.) > 0.5);
}

#[test]
fn fine_visibility_resolves_a_thin_opening_between_legacy_cells() {
    let bounds = Bounds { centre: Vec3::ZERO, half: Vec3::splat(2.) };
    let panel = |lo, hi| {
        let a = Vec3::new(0., -2., lo);
        let b = Vec3::new(0., -2., hi);
        let c = Vec3::new(0., 2., hi);
        let d = Vec3::new(0., 2., lo);
        [[a, b, c], [a, c, d]].map(|p| Face {
            p, color: [Vec3::ONE; 3], uvs: &[], material: None,
        })
    };
    // The ray to (9/8, 1/4, 1/8) crosses x=0 at z=1/17 m.
    let origins = [[-1., 0., 0., 1.]; 8];
    let bvh = Bvh::new(panel(-2., 0.045).into_iter().chain(panel(0.07, 2.)).collect());
    let mask = |grid: &super::VisibilityGrid, edge: usize, x: usize, y: usize, z: usize| {
        let i: usize = x + edge * (y + super::VIS_HEIGHT * z);
        (grid[i / 16][i / 4 % 4] >> (8 * (i % 4))) & 255
    };
    let coarse = visibility_grid(&bvh, bounds, &origins, 8);
    for x in 5..=6 {
        for y in 3..=4 {
            for z in 3..=4 {
                assert_eq!(mask(&coarse, 8, x, y, z), 0);
            }
        }
    }
    let fine = visibility_grid(&bvh, bounds, &origins, 16);
    assert_eq!(mask(&fine, 16, 12, 4, 8), 255);
    assert_eq!(mask(&fine, 16, 12, 4, 7), 0);
    assert_eq!(mask(&fine, 16, 12, 4, 9), 0);
    let closed = Bvh::new(panel(-2., 2.).to_vec());
    let sealed = visibility_grid(&closed, bounds, &origins, 16);
    assert_eq!(mask(&sealed, 16, 12, 4, 8), 0);
}
