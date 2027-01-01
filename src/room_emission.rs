//! Deterministic next-event samples for small HDR mesh lights. This is
//! strictly an offline room bake; keep the directional and sky gathers,
//! camera-visible emission and the runtime probe layout independent.
use super::{surface_hit, Bounds, Bvh, Face, Vec3, BIAS, SECONDARY_RAYS};

const TARGETS: usize = 8;

#[derive(Default)]
pub(super) struct Emitters {
    // Cumulative area times peak authored emission, in post-build BVH order.
    cdf: Vec<(f64, usize)>,
    total: f64,
}

fn power(face: Face<'_>) -> f64 {
    let peak = face.material.map_or(0., |m| Vec3::from_array(m.emissive).max_element());
    if peak > 1. && peak.is_finite() { f64::from(peak) } else { 0. }
}

impl Emitters {
    pub(super) fn new(bvh: &Bvh<'_>, bounds: Bounds) -> Self {
        let mut list = Self::default();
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
                list.total = next;
                list.cdf.push((next, index));
            }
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
        &self, bvh: &Bvh<'_>, index: usize, delta: Vec3, n: Vec3, source: Vec3,
    ) -> f32 {
        if self.cdf.is_empty() || self.cdf.binary_search_by_key(&index, |e| e.1).is_err() {
            return 1.;
        }
        let d2 = f64::from(delta.length_squared());
        let cos = f64::from(delta.dot(n).max(0.)) * f64::from(delta.dot(source).abs());
        let a = power(bvh.faces[index]) / self.total;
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
            let slot = self.cdf.partition_point(|entry| entry.0 <= pick * self.total);
            let index = self.cdf[slot].1;
            let [a, b, c] = bvh.faces[index].p;
            let u = (k * 0.7548776662466927 + 0.5).fract().sqrt() as f32;
            let v = (k * 0.5698402909980532 + 0.5).fract() as f32;
            let delta = a + (b - a) * (u * (1. - v)) + (c - a) * (u * v) - origin;
            if delta.dot(n) <= 0. || delta.length_squared() < BIAS * BIAS { continue; }
            // Use exactly the same exit distance, alpha test, texture and
            // closest-hit policy as a cosine ray. A different hit means
            // occlusion, even if the intervening triangle also emits.
            let Some((q, qn, _, glow, hit)) = surface_hit(bvh, bounds, origin, delta.normalize()) else {
                continue;
            };
            if hit == index {
                result += glow * self.weight(bvh, hit, q - origin, n, qn);
            }
        }
        result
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
