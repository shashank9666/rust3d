//! Compact, replayable visual damage for rigid meshes. Coordinates in scaled
//! body space (metres relative to the collider centre); never change source vertices.
use crate::mesh::Vertex;
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dent {
    pub center: Vec3,
    pub inward: Vec3,
    pub radius: f32,
    pub depth: f32,
}

impl Dent {
    pub(crate) fn from_impact(
        center: Vec3,
        inward: Vec3,
        delta_v: f32,
        radius: f32,
        limit: f32,
    ) -> Option<Self> {
        if !center.is_finite()
            || !delta_v.is_finite()
            || delta_v <= 2.0
            || !radius.is_finite()
            || radius <= 0.0
            || !limit.is_finite()
            || limit <= 0.0
        {
            return None;
        }
        let inward = inward.try_normalize()?;
        // max derivative of (1 - x*x)^3 is < 1.72; cap before inversion.
        let depth = (limit.min(radius * 0.30) * (1.0 - (-(delta_v - 2.0) / 8.0).exp())).max(0.0);
        (depth > 1.0e-5).then_some(Self {
            center,
            inward,
            radius,
            depth,
        })
    }

    fn warp(self, point: &mut Vec3, normal: &mut Vec3) -> bool {
        let q = (*point - self.center) / self.radius;
        let w = 1.0 - q.length_squared();
        if !(w > 0.0) {
            return false;
        }
        // Smooth value, tangent and curvature at the edge. J = I + inward * gradient^T.
        let gradient = q * (-6.0 * self.depth / self.radius * w * w);
        let denom = 1.0 + self.inward.dot(gradient);
        if !denom.is_finite() || denom < 0.45 {
            return false;
        }
        *point += self.inward * (self.depth * w * w * w);
        *normal -= gradient * (self.inward.dot(*normal) / denom);
        true
    }
}

pub(crate) fn deformed_vertices(
    src: &[Vertex],
    origin: Vec3,
    scale: Vec3,
    dents: &[Dent],
) -> Option<Vec<Vertex>> {
    if dents.is_empty()
        || !origin.is_finite()
        || !scale.is_finite()
        || scale.abs().min_element() < 1.0e-6
    {
        return None;
    }
    let mut any = false;
    let mut vertices = src.to_vec();
    for v in &mut vertices {
        let mut p = (Vec3::from_array(v.position) - origin) * scale;
        let mut n = Vec3::from_array(v.normal) / scale;
        let mut moved = false;
        for dent in dents {
            moved |= dent.warp(&mut p, &mut n);
        }
        if !moved {
            continue;
        }
        let position = origin + p / scale;
        if !position.is_finite() {
            continue;
        }
        any = true;
        v.position = position.to_array();
        if let Some(normal) = (n * scale).try_normalize() {
            v.normal = normal.to_array();
        }
    }
    any.then_some(vertices)
}

/// Bound replay memory and the amount of work when a state changes.
pub(crate) const MAX_VERTICES: usize = 240_000;
const MAX_CONTACTS: usize = 8;
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Damage {
    pub origin: Vec3,
    pub scale: Vec3,
    pub dents: Vec<Dent>,
}
impl Damage {
    pub(super) fn record(&mut self, point: Vec3, inward: Vec3, delta_v: f32, dimensions: Vec3) {
        if self.dents.len() >= MAX_CONTACTS || !dimensions.is_finite() {
            return;
        }
        let thickness = dimensions.min_element();
        // A global displacement budget bounds cumulative distortion, including overlapping hits.
        let remaining =
            (thickness * 0.22).min(0.42) - self.dents.iter().map(|d| d.depth).sum::<f32>();
        let radius = (thickness * 0.65).min(1.1);
        if let Some(dent) = Dent::from_impact(point, inward, delta_v, radius, remaining) {
            self.dents.push(dent);
        }
    }
    pub(crate) fn vertices(&self, src: &[Vertex]) -> Option<Vec<Vertex>> {
        deformed_vertices(src, self.origin, self.scale, &self.dents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{Body, ColliderShape, PhysicsSettings, Playback};
    use glam::{Mat4, Quat};

    fn body(x: f32, shape: ColliderShape, speed: f32) -> Body {
        Body {
            transform: Mat4::from_translation(Vec3::new(x, 3., 0.)),
            bounds_min: Vec3::splat(-0.5),
            bounds_max: Vec3::splat(0.5),
            settings: PhysicsSettings {
                enabled: speed != 0.,
                linear_velocity: Vec3::X * speed,
                gravity_scale: 0.,
                restitution: 0.,
                lock_rotation: true,
                collider: shape,
                impact_dents: true,
                ..Default::default()
            },
        }
    }
    #[test]
    fn rebound_keeps_one_hit_but_never_shows_it_on_the_previous_shutter_sample() {
        let mut ball = body(-3., ColliderShape::Sphere, 8.);
        let mut wall = body(0., ColliderShape::Box, 0.);
        ball.settings.restitution = 0.65;
        wall.settings.restitution = 0.65;
        let mut playback = Playback::new(vec![(5, ball), (8, wall)]);
        let mut first = None;
        for tick in 1..60 {
            playback.transforms(tick as f32 / 120., |_, _| None);
            if playback.damage().is_some_and(|hits| hits.contains_key(&5)) {
                first = Some(tick);
                break;
            }
        }
        let first = first.expect("separating impact was not recorded");
        let before_hit = (first as f32 - 0.5) / 120.;
        for _ in 0..2 {
            let poses = playback.transforms(0.6, |_, _| None);
            assert!(poses[&5].w_axis.x < -2.);
            assert_eq!(playback.damage().unwrap()[&5].dents.len(), 1);
            playback.transforms(before_hit, |_, _| None);
            assert!(playback.damage().unwrap().is_empty());
        }
    }

    #[test]
    fn hard_contact_is_local_and_preserved_through_checkpoint_and_rewind() {
        for sign in [-1., 1.] {
            let mut moving = body(-2. * sign, ColliderShape::Box, 8. * sign);
            // Place the long side on local Z. Impact coordinates must be in that basis.
            moving.transform = Mat4::from_scale_rotation_translation(
                Vec3::new(1., 1., 1.5),
                Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                Vec3::new(-2. * sign, 3., 0.),
            );
            let stop = body(0., ColliderShape::Sphere, 0.);
            let inputs = if sign > 0. {
                vec![(9, moving), (4, stop)]
            } else {
                vec![(4, stop), (9, moving)]
            };
            let mut enabled = Playback::new(inputs.clone());
            let mut off = inputs;
            for (_, b) in &mut off {
                b.settings.impact_dents = false;
            }
            let mut plain = Playback::new(off);
            let mut expected = None;
            for t in [0.03, 0.5, 4.2, 5.4, 0., 0.02, 4.25, 0.5] {
                assert_eq!(
                    enabled.transforms(t, |_, _| None),
                    plain.transforms(t, |_, _| None)
                );
                assert!(plain.damage().is_none_or(|d| d.is_empty()));
                if t < 0.1 {
                    assert!(enabled.damage().is_none_or(|d| d.is_empty()));
                    continue;
                }
                let hits = enabled.damage().unwrap();
                assert_eq!(hits.len(), 1);
                let result = &hits[&9];
                assert_eq!(result.dents.len(), 1);
                let d = result.dents[0];
                assert!(d.center.abs_diff_eq(sign * Vec3::Z * 0.75, 0.015), "{d:?}");
                assert!(
                    d.inward.dot(-sign * Vec3::Z) > 0.98 && d.depth > 0.04,
                    "{d:?}"
                );
                assert_eq!(result, expected.get_or_insert_with(|| result.clone()));
            }
        }
    }

    #[test]
    fn impacts_ignore_slow_contacts_and_ground_and_scale_with_impulse() {
        let mut previous = 0.;
        for speed in [1., 4., 10.] {
            let moving = body(-2., ColliderShape::Sphere, speed);
            let mut playback =
                Playback::new(vec![(0, moving), (1, body(0., ColliderShape::Box, 0.))]);
            playback.transforms(1.5, |_, _| None);
            let hits = playback.damage().unwrap();
            if speed == 1. {
                assert!(hits.is_empty());
                continue;
            }
            let d = hits[&0].dents[0];
            assert!(d.depth > previous && d.depth <= 0.22);
            assert!(d.inward.x < -0.99);
            previous = d.depth;
        }
        let mut falling = body(0., ColliderShape::Box, 1.);
        falling.settings.gravity_scale = 1.;
        let mut p = Playback::new(vec![(7, falling)]);
        p.transforms(1.6, |_, _| None);
        assert!(p.damage().unwrap().is_empty());
    }

    #[test]
    fn bounded_warp_preserves_source_seams_and_corrects_normals() {
        let mut hits = Damage {
            origin: Vec3::new(1., 0., 0.),
            scale: Vec3::new(-2., 1., 0.5),
            dents: vec![],
        };
        let mut gentle = hits.clone();
        for _ in 0..100 {
            gentle.record(Vec3::ZERO, Vec3::Z, 2.01, Vec3::ONE);
            hits.record(Vec3::ZERO, Vec3::Z, 10., Vec3::ONE);
        }
        assert_eq!(gentle.dents.len(), MAX_CONTACTS);
        assert!(hits.dents.iter().map(|d| d.depth).sum::<f32>() <= 0.22001);
        let vertex = |x| Vertex {
            position: [x, 0., 0.],
            normal: [0., 0., 1.],
            color: [0.5; 3],
        };
        let src = [
            vertex(1.),
            vertex(1.1),
            vertex(1.1),
            vertex(2.),
            vertex(1.0999),
            vertex(1.1001),
        ];
        let out = hits.vertices(&src).unwrap();
        assert_eq!(out[1].position, out[2].position);
        assert_eq!(out[1].normal, out[2].normal);
        assert_eq!(out[3].position, src[3].position);
        assert_eq!(src[0].position, [1., 0., 0.]);
        assert!(out[0].position[2] > out[1].position[2] && out[1].position[2] > 0.);
        let n = Vec3::from_array(out[1].normal);
        let tangent =
            (Vec3::from_array(out[5].position) - Vec3::from_array(out[4].position)).normalize();
        assert!(n.is_normalized() && n.dot(tangent).abs() < 0.002);
        assert!(Dent::from_impact(Vec3::ZERO, Vec3::ZERO, 7., 1., 0.3).is_none());
        assert!(Dent::from_impact(Vec3::ZERO, Vec3::Z, f32::NAN, 1., 0.3).is_none());
    }
}
