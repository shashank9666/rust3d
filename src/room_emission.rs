//! Deterministic next-event samples for small HDR mesh lights. This is
//! strictly an offline room bake; keep the directional and sky gathers,
//! camera-visible emission and the runtime probe layout independent.
use super::{surface_hit, Bounds, Bvh, Face, Vec3, BIAS, SECONDARY_RAYS};

const TARGETS: usize = 8;

#[derive(Default)]
pub(super) struct Emitters {
    // Cumulative area times proposal brightness, in post-build BVH order.
    cdf: Vec<(f64, usize)>,
    total: f64,
    masks: Vec<Mask>,
}

// Equal-area subtriangles in the mesh's barycentric coordinates. Addresses
// recurse from the parent down through the three corners and the inverted
// middle. This works even when the UVs wrap, overlap or collapse to a line.
struct Mask {
    index: usize,
    cdf: Vec<f64>,
}

impl Mask {
    fn point(mut cell: usize, mut count: usize, mut b: Vec3) -> Vec3 {
        while count > 1 {
            let child = cell & 3;
            if child == 3 {
                b = Vec3::ONE - b;
            } else {
                b[child] += 1.;
            }
            b *= 0.5;
            cell >>= 2;
            count >>= 2;
        }
        b
    }

    fn cell(&self, mut b: Vec3) -> usize {
        let mut cell = 0;
        let mut count = self.cdf.len();
        while count > 1 {
            b *= 2.;
            let child = if b.x >= 1. {
                0
            } else if b.y >= 1. {
                1
            } else if b.z >= 1. {
                2
            } else {
                3
            };
            if child == 3 {
                b = Vec3::ONE - b;
            } else {
                b[child] -= 1.;
            }
            cell = 4 * cell + child;
            count >>= 2;
        }
        cell
    }

    fn build(index: usize, face: Face<'_>, budget: usize) -> Option<Self> {
        if budget < 16
            || !face
                .material?
                .emissive_texture
                .as_ref()
                .is_some_and(|map| map.image.width > 1 || map.image.height > 1)
        {
            return None;
        }
        let mut count = 16;
        while 4 * count <= budget {
            count *= 4;
        }
        let mut cdf: Vec<f64> = (0..count)
            .map(|cell| {
                let b = Self::point(cell, count, Vec3::splat(1. / 3.));
                face.optics(b)
                    .map_or(0., |(_, glow)| f64::from(glow.max_element().max(0.)))
            })
            .collect();
        // Preserve support for bright details between centroids. The
        // proposal redistributes rays only; actual radiance always comes
        // from the visibility-tested, filtered texture at the hit.
        let average = (cdf.iter().sum::<f64>() / count as f64).max(power(face) * 1e-5);
        let mut sum = 0.;
        for entry in &mut cdf {
            sum += 0.95 * *entry + 0.05 * average;
            *entry = sum;
        }
        Some(Self { index, cdf })
    }

    fn mean(&self) -> f64 {
        self.cdf[self.cdf.len() - 1] / self.cdf.len() as f64
    }

    fn sample(&self, fraction: f64, b: Vec3) -> Vec3 {
        let pick = fraction * self.cdf[self.cdf.len() - 1];
        let cell = self
            .cdf
            .partition_point(|&x| x <= pick)
            .min(self.cdf.len() - 1);
        Self::point(cell, self.cdf.len(), b)
    }

    fn density(&self, b: Vec3) -> f64 {
        let at = |p| {
            let i = self.cell(p);
            self.cdf[i] - if i == 0 { 0. } else { self.cdf[i - 1] }
        };
        let mut result = at(b);
        // A grid ray can lie exactly on a subtriangle edge (including a
        // nearest-filter texel boundary). Either adjacent PDF is valid on
        // that zero-area set. Prefer the denser one so a bright edge isn't
        // charged the entire grid footprint as if it belonged to a dark cell.
        if result < self.mean() {
            let scale = (self.cdf.len() as f32).sqrt();
            let q = b * scale;
            if (q - q.round()).abs().min_element() <= scale * 4. * f32::EPSILON {
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    let d = (axis * 3. - Vec3::ONE) * (8. * f32::EPSILON);
                    for p in [b + d, b - d] {
                        if p.min_element() >= 0. { result = result.max(at(p)); }
                    }
                }
            }
        }
        result
    }
}

impl Emitters {
    fn mask(&self, index: usize) -> Option<&Mask> {
        self.masks
            .binary_search_by_key(&index, |m| m.index)
            .ok()
            .map(|i| &self.masks[i])
    }

    fn area_density(&self, face: Face<'_>, hit: (usize, Vec3)) -> f64 {
        self.mask(hit.0)
            .map_or_else(|| power(face), |mask| mask.density(hit.1))
            / self.total
    }

    fn sample(&self, fraction: f64, u: f32, v: f32) -> (usize, Vec3) {
        let pick = fraction * self.total;
        let slot = self
            .cdf
            .partition_point(|e| e.0 <= pick)
            .min(self.cdf.len() - 1);
        let (hi, index) = self.cdf[slot];
        let mut b = Vec3::new(1. - u, u * (1. - v), u * v);
        if let Some(mask) = self.mask(index) {
            let lo = if slot == 0 { 0. } else { self.cdf[slot - 1].0 };
            b = mask.sample((pick - lo) / (hi - lo), b);
        }
        (index, b)
    }
}

fn power(face: Face<'_>) -> f64 {
    let peak = face.material.map_or(0., |m| Vec3::from_array(m.emissive).max_element());
    if peak > 1. && peak.is_finite() { f64::from(peak) } else { 0. }
}

impl Emitters {
    pub(super) fn new(bvh: &Bvh<'_>, bounds: Bounds) -> Self {
        let mut list = Self::default();
        let mut textured = false;
        let min = bounds.min() - 0.01;
        let max = bounds.max() + 0.01;
        for (index, &face) in bvh.faces.iter().enumerate() {
            let strength = power(face);
            if strength == 0. { continue; }
            let [a, b, c] = face.p;
            if a.max(b).max(c).cmplt(min).any() || a.min(b).min(c).cmpgt(max).any() {
                continue;
            }
            let area = 0.5 * f64::from((b - a).cross(c - a).length());
            let next = list.total + strength * area;
            if next.is_finite() && next > list.total {
                textured |= face.material.is_some_and(|m| m.emissive_texture.is_some());
                list.total = next;
                list.cdf.push((next, index));
            }
        }
        if textured {
            // One bounded preprocessing budget per room, shared by every
            // centre, spatial and secondary gather. No extra visibility rays.
            const CELLS: usize = 32_768;
            let mut previous = 0.;
            let mut total = 0.;
            for (end, index) in &mut list.cdf {
                let mass = *end - previous;
                previous = *end;
                let budget = (CELLS as f64 * mass / list.total).floor() as usize;
                let face = bvh.faces[*index];
                total += if let Some(mask) = Mask::build(*index, face, budget) {
                    let adjusted = mass * mask.mean() / power(face);
                    list.masks.push(mask);
                    adjusted
                } else { mass };
                *end = total;
            }
            list.total = total;
        }
        list
    }

    // Balance heuristic, expressed in area measure. A cosine ray has
    // density C = cos(receiver)*abs(cos(source))/(pi*d²) on the triangle.
    // Every hit from either technique contributes L*C/(16*C + 8*A),
    // A = area density of selecting this emitter. The caller divides the
    // combined sum by 16. Only shared emission is weighted, never reflected
    // illumination at that hit. Faces outside the distribution stay intact.
    pub(super) fn weight(
        &self, bvh: &Bvh<'_>, hit: (usize, Vec3), delta: Vec3, n: Vec3, source: Vec3,
    ) -> f32 {
        if self.cdf.is_empty() || self.cdf.binary_search_by_key(&hit.0, |e| e.1).is_err() {
            return 1.;
        }
        let d2 = f64::from(delta.length_squared());
        let cos = f64::from(delta.dot(n).max(0.)) * f64::from(delta.dot(source).abs());
        let a = self.area_density(bvh.faces[hit.0], hit);
        let c = cos / (std::f64::consts::PI * d2 * d2);
        if !c.is_finite() || c <= 0. { return 0.; }
        let weighted = f64::from(SECONDARY_RAYS) * c;
        (weighted / (weighted + TARGETS as f64 * a)) as f32
    }

    pub(super) fn gather(
        &self, bvh: &Bvh<'_>, bounds: Bounds, origin: Vec3, n: Vec3, sample: usize,
    ) -> Vec3 {
        if self.cdf.is_empty() { return Vec3::ZERO; }
        let mut result = Vec3::ZERO;
        for i in 0..TARGETS {
            // Interleave strata across a 4x4 probe tile. Use separate
            // low-discrepancy dimensions for the two barycentric variables.
            let group = sample / super::PROBE_PHASES;
            let stratum = i * super::PROBE_PHASES + sample % super::PROBE_PHASES;
            let strata = TARGETS * super::PROBE_PHASES;
            // Vary the sub-stratum and triangle coordinates between tiles
            // so large meshes aren't permanently reduced to just 128 points.
            let offset = (group as u32 + 1).reverse_bits() as f64 / 4_294_967_296.;
            let pick = (stratum as f64 + offset) / strata as f64;
            let k = (group * strata + stratum) as f64;
            let u = (k * 0.7548776662466927 + 0.5).fract().sqrt() as f32;
            let v = (k * 0.5698402909980532 + 0.5).fract() as f32;
            let (index, bary) = self.sample(pick, u, v);
            let [a, b, c] = bvh.faces[index].p;
            let delta = a + (b - a) * bary.y + (c - a) * bary.z - origin;
            if delta.dot(n) <= 0. || delta.length_squared() < BIAS * BIAS { continue; }
            // Use exactly the same exit distance, alpha test, texture and
            // closest-hit policy as a cosine ray. A different hit means
            // occlusion, even if the intervening triangle also emits.
            let Some((q, qn, _, glow, hit)) = surface_hit(bvh, bounds, origin, delta.normalize()) else {
                continue;
            };
            if hit.0 == index {
                result += glow * self.weight(bvh, hit, q - origin, n, qn);
            }
        }
        result
    }
}

// At the probe itself the uniform cube grid can miss a small bright panel
// completely, or hit it once with much too large a footprint. Pair that grid
// with a fixed per-probe (not per-texel) set of emitter-area samples.
const PRIMARY_TARGETS: usize = 256;

impl Emitters {
    pub(super) fn active(&self) -> bool {
        !self.cdf.is_empty()
    }

    // Solid angle per sample, not the PDF. dOmega = abs(n.L) dA / r².
    // A cube cell's Jacobian is max(abs(direction))^3. Use the power
    // heuristic so the denser estimator dominates. Both weights are
    // evaluated for the same path, never for all light at that pixel.
    fn primary_weights(&self, face: Face<'_>, hit: (usize, Vec3), ray: Vec3, distance2: f32, edge: u32) -> (f32, f32) {
        if distance2 <= 0. || !distance2.is_finite() {
            return (1., 0.);
        }
        let area = 1. / (PRIMARY_TARGETS as f64 * self.area_density(face, hit));
        let light = area * f64::from(face.normal().dot(ray).abs()) / f64::from(distance2);
        let cell = 4. * f64::from(ray.abs().max_element()).powi(3) / f64::from(edge * edge);
        let denom = light * light + cell * cell;
        (
            (light * light / denom) as f32,
            (light * cell * cell / denom) as f32,
        )
    }

    pub(super) fn grid_emission(
        &self,
        bvh: &Bvh<'_>,
        hit: (usize, Vec3),
        ray: Vec3,
        distance2: f32,
        edge: u32,
        glow: Vec3,
    ) -> Vec3 {
        if glow == Vec3::ZERO || self.cdf.binary_search_by_key(&hit.0, |e| e.1).is_err() {
            return glow;
        }
        glow * self
            .primary_weights(bvh.faces[hit.0], hit, ray, distance2, edge)
            .0
    }

    pub(super) fn add_primary(
        &self,
        bvh: &Bvh<'_>,
        bounds: Bounds,
        origin: Vec3,
        edge: u32,
        sh: &mut [[f32; 4]; 9],
    ) {
        if !self.active() {
            return;
        }
        use super::super::cube::{sh_basis, DIFFUSE_KERNEL};
        let mut sum = [Vec3::ZERO; 9];
        for i in 0..PRIMARY_TARGETS {
            let k = i as f64 + 0.5;
            let jitter = if self.masks.is_empty() { 0.5 } else { (k * 0.6180339887498949).fract() };
            let pick = (i as f64 + jitter) / PRIMARY_TARGETS as f64;
            let u = (k * 0.7548776662466927).fract().sqrt() as f32;
            let v = (k * 0.5698402909980532).fract() as f32;
            let (index, bary) = self.sample(pick, u, v);
            let face = bvh.faces[index];
            let [a, b, c] = face.p;
            let delta = (a - origin) + (b - a) * bary.y + (c - a) * bary.z;
            let ray = delta.normalize_or_zero();
            if ray == Vec3::ZERO {
                continue;
            }
            // Respect the same room exit, occlusion, coverage and UV sampling
            // as cube rays. A nearer light is not a sample of this emitter.
            let Some((p, _, _, glow, hit)) = surface_hit(bvh, bounds, origin, ray) else {
                continue;
            };
            if hit.0 != index || glow == Vec3::ZERO {
                continue;
            }
            let weight = self
                .primary_weights(face, hit, ray, p.distance_squared(origin), edge)
                .1;
            for (coefficient, basis) in sum.iter_mut().zip(sh_basis(ray)) {
                *coefficient += glow * (basis * weight);
            }
        }
        for ((dst, extra), kernel) in sh.iter_mut().zip(sum).zip(DIFFUSE_KERNEL) {
            for (c, value) in dst[..3].iter_mut().zip((extra * kernel).to_array()) {
                *c += value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{secondary_gather, LocalRule, SkyRule, PROBE_PHASES};
    use crate::mesh::Material;

    fn emitter() -> Material {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut m = crate::import::load(&path).unwrap().materials.remove(0);
        m.base_color = [0., 0., 0., 1.];
        m.emissive = [16., 4., 0.];
        m.base_color_texture = None;
        m.emissive_texture = None;
        m.alpha_cutoff = None;
        m.unlit = false;
        m
    }

    fn panel(half: f32, y: f32, material: Option<&Material>) -> [Face<'_>; 2] {
        let a = Vec3::new(-half, y, -half);
        let b = Vec3::new(half, y, -half);
        let c = Vec3::new(half, y, half);
        let d = Vec3::new(-half, y, half);
        [[a, b, c], [a, c, d]].map(|p| Face {
            p, color: [Vec3::ONE; 3], uvs: &[], material,
        })
    }

    fn integrate(faces: Vec<Face<'_>>, guided: bool) -> Vec3 {
        let bvh = Bvh::new(faces);
        let bounds = Bounds { centre: Vec3::ZERO, half: Vec3::splat(3.) };
        let list = if guided { Emitters::new(&bvh, bounds) } else { Emitters::default() };
        (0..PROBE_PHASES).map(|phase| secondary_gather(
            &bvh, bounds, &[], -Vec3::Y * BIAS, Vec3::Y, LocalRule::Guided,
            Vec3::ZERO, false, SkyRule::Interleaved, phase, &list,
        )).sum::<Vec3>() / PROBE_PHASES as f32
    }

    #[test]
    fn every_mask_cell_roundtrips_to_its_own_density() {
        for n in [16, 64, 1024, 16384] {
            let mask = Mask { index:0, cdf:vec![0.;n] };
            for i in 0..n {
                let b = Mask::point(i,n,Vec3::new(0.17,0.54,0.29));
                assert_eq!(mask.cell(b),i);
                assert!((b.element_sum()-1.).abs()<1e-6 && b.min_element()>0.);
            }
        }
    }

    #[test]
    fn textured_secondary_gather_tracks_lit_area_and_respects_blockers() {
        use crate::mesh::{ImportedImage, TextureMap, Wrap, TexCoords};
        let mut m=emitter();
        let mut pixels=vec![0;64*4];
        pixels[32*4..33*4].fill(255);
        m.emissive_texture=Some(TextureMap {
            image:std::sync::Arc::new(ImportedImage{name:"Test strip".into(),width:64,height:1,rgba:pixels}),
            wrap_u:Wrap::Clamp,wrap_v:Wrap::Clamp,tex_coord:1,uv_transform:glam::Affine2::IDENTITY,
            min_linear:false,mag_linear:false,mip_linear:None,
        });
        let mut faces=panel(0.5,1.,Some(&m)).to_vec();
        let uvs:Vec<_>=faces.iter().map(|f| f.p.map(|p|TexCoords{emissive:[p.x+0.5,0.5],..Default::default()})).collect();
        for (f,t) in faces.iter_mut().zip(&uvs) { f.uvs=t; }
        let mut result=0f64;
        // Numerical reference: integrate cos(theta)^2 / (pi * distance^2)
        // over the lit portion of the parallel source, not the entire panel.
        for i in 0..128 {
            for j in 0..512 {
                let x=(i as f64+0.5)/(128.*64.);
                let z=(j as f64+0.5)/512.-0.5;
                result+=1./(1.+x*x+z*z).powi(2);
            }
        }
        let expected=16.*result/(128.*512.*64.*std::f64::consts::PI);
        let observed=integrate(faces.clone(),true);
        eprintln!("textured second bounce red={} expected={expected}",observed.x);
        assert!((f64::from(observed.x)/expected-1.).abs()<0.05);
        faces.extend(panel(0.6,0.5,None));
        assert_eq!(integrate(faces,true),Vec3::ZERO);
    }

    #[test]
    fn tiny_visible_emitter_matches_analytic_form_factor_and_respects_occluders() {
        let mut m = emitter();
        let h = 0.02_f32;
        let faces = panel(h, 1., Some(&m)).to_vec();
        assert_eq!(integrate(faces.clone(), false), Vec3::ZERO);
        let got = integrate(faces.clone(), true);
        let t = h / (1. + h*h).sqrt();
        let expected = Vec3::from_array(m.emissive) * (4. / std::f32::consts::PI * t * t.atan());
        eprintln!("small panel: guided={got:?}, exact={expected:?}");
        assert!(got.abs_diff_eq(expected, 0.003 * expected.x));
        let mut blocked = faces;
        blocked.extend(panel(0.5, 0.5, None));
        assert_eq!(integrate(blocked, true), Vec3::ZERO);
        assert_eq!(integrate(panel(h, 4., Some(&m)).to_vec(), true), Vec3::ZERO);
        assert_eq!(integrate(panel(h, -1., Some(&m)).to_vec(), true), Vec3::ZERO);
        m.alpha_cutoff = Some(0.5);
        m.base_color[3] = 0.;
        assert_eq!(integrate(panel(h, 1., Some(&m)).to_vec(), true), Vec3::ZERO);
    }

    #[test]
    fn restored_source_strength_scales_baked_emission_without_changing_hue() {
        let mut m = emitter();
        m.emissive = [64., 32., 16.];
        let old = integrate(panel(0.03, 1., Some(&m)).to_vec(), true);
        m.emissive = [1500., 750., 375.];
        let new = integrate(panel(0.03, 1., Some(&m)).to_vec(), true);
        assert!(old.min_element() > 0. && new.is_finite());
        assert!(new.abs_diff_eq(old * (1500. / 64.), 0.0001));
    }

    #[test]
    fn broad_emitter_is_not_counted_twice() {
        let m = emitter();
        let got = integrate(panel(1., 1., Some(&m)).to_vec(), true);
        let t = std::f32::consts::FRAC_1_SQRT_2;
        let expected = Vec3::from_array(m.emissive) * (4. / std::f32::consts::PI * t * t.atan());
        eprintln!("large panel: guided={got:?}, exact={expected:?}");
        assert!(got.abs_diff_eq(expected, 0.04 * expected.x));
    }
}
