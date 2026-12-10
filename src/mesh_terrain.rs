//! Native mesh partitions: real triangle surfaces, not heightfields.
//! Definitions remain independent of baked meshes and evaluate modifiers in order.

use crate::mesh::{Mesh, Vertex};
use anyhow::{ensure, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Preset {
    #[default]
    NaturalArch,
    Tunnel,
}

impl Preset {
    pub fn label(self) -> &'static str {
        match self {
            Self::NaturalArch => "Natural Arch",
            Self::Tunnel => "Tunnel",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TerrainDefinition {
    pub preset: Preset,
    pub length: f32,
    pub radius: f32,
    pub wall_thickness: f32,
    pub sections: u8,
    pub modifiers: Vec<Modifier>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Modifier {
    Elevate {
        center: [f32; 3],
        radius: f32,
        amount: f32,
    },
    Noise {
        center: [f32; 3],
        radius: f32,
        amplitude: f32,
        seed: u32,
    },
    Tint {
        center: [f32; 3],
        radius: f32,
        color: [f32; 3],
        strength: f32,
    },
}

impl Default for TerrainDefinition {
    fn default() -> Self {
        Self {
            preset: Preset::NaturalArch,
            length: 8.,
            radius: 5.,
            wall_thickness: 2.25,
            sections: 4,
            modifiers: Vec::new(),
        }
    }
}

impl Modifier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Elevate { .. } => "Elevate",
            Self::Noise { .. } => "Noise",
            Self::Tint { .. } => "Tint",
        }
    }

    pub fn volume(&mut self) -> (&mut [f32; 3], &mut f32) {
        match self {
            Self::Elevate { center, radius, .. }
            | Self::Noise { center, radius, .. }
            | Self::Tint { center, radius, .. } => (center, radius),
        }
    }

    fn apply(self, p: &mut Vec3, tint: &mut Vec3) {
        let (center, radius) = match self {
            Self::Elevate { center, radius, .. }
            | Self::Noise { center, radius, .. }
            | Self::Tint { center, radius, .. } => (Vec3::from_array(center), radius),
        };
        let t = (1. - p.distance(center) / radius).clamp(0., 1.);
        let weight = t * t * (3. - 2. * t);
        match self {
            Self::Elevate { amount, .. } => p.y += amount * weight,
            Self::Noise {
                amplitude, seed, ..
            } => {
                let phase = (seed % 65521) as f32 * 0.381_966;
                let q = *p * 1.17;
                let v = (q.x * 2.1 + q.z + phase).sin() * (q.y * 1.9 + q.z * 2.7 - phase).cos();
                p.y += v * amplitude * weight;
            }
            Self::Tint {
                color, strength, ..
            } => *tint = tint.lerp(Vec3::from_array(color), strength * weight),
        }
    }
}

impl TerrainDefinition {
    pub(crate) const MAX_MODIFIERS: usize = 32;

    pub fn validate(&self) -> Result<()> {
        ensure!(
            (0.5..=256.).contains(&self.length),
            "Mesh Terrain length is outside its supported range"
        );
        ensure!(
            (0.5..=128.).contains(&self.radius),
            "Mesh Terrain radius is outside its supported range"
        );
        ensure!(
            (0.15..=128.).contains(&self.wall_thickness),
            "Mesh Terrain wall thickness is outside its supported range"
        );
        ensure!(
            (1..=32).contains(&self.sections),
            "Use between 1 and 32 base sections"
        );
        ensure!(
            self.modifiers.len() <= Self::MAX_MODIFIERS,
            "Too many Mesh Terrain modifiers"
        );
        for &modifier in &self.modifiers {
            let mut params = modifier;
            let (center, radius) = params.volume();
            ensure!(
                center.iter().all(|v| (-1000. ..=1000.).contains(v))
                    && (0.1..=1000.).contains(radius),
                "Invalid modifier region"
            );
            let valid = match modifier {
                Modifier::Elevate { amount, .. } => (-32. ..=32.).contains(&amount),
                Modifier::Noise { amplitude, .. } => (0. ..=8.).contains(&amplitude),
                Modifier::Tint {
                    color, strength, ..
                } => color.iter().all(|v| (0. ..=1.).contains(v)) && (0. ..=1.).contains(&strength),
            };
            ensure!(valid, "Invalid modifier settings");
        }
        Ok(())
    }

    pub fn build(&self, name: &str) -> Result<Mesh> {
        self.validate()?;
        const SIDES: usize = 32;
        const SEGMENTS_PER_SECTION: usize = 6;
        let sections = usize::from(self.sections);
        let steps = sections * SEGMENTS_PER_SECTION;
        let mut mesh = Mesh {
            name: name.to_owned(),
            vertices: Vec::with_capacity((steps + 1) * SIDES * 12),
            ..Mesh::default()
        };
        let vertex = |step: usize, side: usize, inside: bool| {
            let angle = (side % SIDES) as f32 / SIDES as f32 * std::f32::consts::TAU;
            let z01 = step as f32 / steps as f32;
            let (s, c) = angle.sin_cos();
            let rocky =
                (angle * 5. + z01 * 4.).sin() * 0.08 + (angle * 9. - z01 * 11.).sin() * 0.04;
            let (xscale, yscale, profile) = match self.preset {
                Preset::NaturalArch => (
                    1.12,
                    0.9,
                    1. + rocky + 0.14 * (z01 * std::f32::consts::PI).sin(),
                ),
                Preset::Tunnel => (1., 0.85, 1.),
            };
            let radius = if inside {
                self.radius * profile
            } else {
                self.radius * profile + self.wall_thickness * (1. + rocky)
            };
            let mut p = Vec3::new(
                c * radius * xscale,
                s * radius * yscale + self.radius * 0.45,
                (z01 - 0.5) * self.length,
            );
            let rock = if inside {
                Vec3::new(0.31, 0.24, 0.19)
            } else {
                Vec3::new(0.43, 0.35, 0.26)
            };
            let mut color = rock * (1. + rocky);
            for &modifier in &self.modifiers {
                modifier.apply(&mut p, &mut color);
            }
            (p, color.clamp(Vec3::ZERO, Vec3::ONE))
        };
        for section in 0..sections {
            let first = mesh.vertices.len() as u32;
            for step in section * SEGMENTS_PER_SECTION..(section + 1) * SEGMENTS_PER_SECTION {
                for side in 0..SIDES {
                    for inside in [false, true] {
                        let a = vertex(step, side, inside);
                        let b = vertex(step, side + 1, inside);
                        let c = vertex(step + 1, side, inside);
                        let d = vertex(step + 1, side + 1, inside);
                        if inside {
                            quad(&mut mesh, b, a, d, c);
                        } else {
                            quad(&mut mesh, a, b, c, d);
                        }
                    }
                }
            }
            // Cap only the rock ring at the two entrances, never the tunnel bore.
            for end in [0, steps] {
                if (end == 0 && section != 0) || (end != 0 && section + 1 != sections) {
                    continue;
                }
                for side in 0..SIDES {
                    let a = vertex(end, side, false);
                    let b = vertex(end, side + 1, false);
                    let c = vertex(end, side, true);
                    let d = vertex(end, side + 1, true);
                    if end == 0 {
                        quad(&mut mesh, b, a, d, c);
                    } else {
                        quad(&mut mesh, a, b, c, d);
                    }
                }
            }
            mesh.draw_sections.push(first..mesh.vertices.len() as u32);
        }
        Ok(mesh)
    }
}

type Sample = (Vec3, Vec3);

fn quad(mesh: &mut Mesh, a: Sample, b: Sample, c: Sample, d: Sample) {
    for tri in [[a, b, c], [c, b, d]] {
        let n = (tri[1].0 - tri[0].0).cross(tri[2].0 - tri[0].0);
        if let Some(normal) = n.try_normalize() {
            mesh.vertices.extend(tri.map(|(p, color)| Vertex {
                position: p.to_array(),
                normal: normal.to_array(),
                color: color.to_array(),
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_tunnel_is_open_and_sections_cover_the_triangle_stream() -> Result<()> {
        let draft = TerrainDefinition {
            preset: Preset::Tunnel,
            ..Default::default()
        };
        let mesh = draft.build("Tunnel")?;
        assert_eq!(mesh.draw_sections.len(), usize::from(draft.sections));
        assert_eq!(
            mesh.draw_sections.iter().map(|r| r.len()).sum::<usize>(),
            mesh.vertices.len()
        );
        assert!(mesh
            .draw_sections
            .windows(2)
            .all(|pair| pair[0].end == pair[1].start));
        let center_y = draft.radius * 0.45;
        let span: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.position[2].abs() < 0.001 && v.position[0].abs() < 0.001)
            .map(|v| v.position[1])
            .collect();
        assert!(span.iter().any(|v| *v > center_y + draft.radius * 0.8));
        assert!(span.iter().any(|v| *v < center_y - draft.radius * 0.8));
        assert!(mesh.vertices.chunks_exact(3).all(|tri| {
            let centroid = tri
                .iter()
                .map(|v| Vec3::from_array(v.position))
                .sum::<Vec3>()
                / 3.;
            centroid.x.hypot((centroid.y - center_y) / 0.85) > draft.radius * 0.95
        }));
        Ok(())
    }

    #[test]
    fn modifier_definition_round_trips_and_order_is_significant() -> Result<()> {
        let tint = Modifier::Tint {
            center: [0.; 3],
            radius: 20.,
            color: [1., 0., 0.],
            strength: 1.,
        };
        let lift = Modifier::Elevate {
            center: [0.; 3],
            radius: 24.,
            amount: 7.,
        };
        let mut draft = TerrainDefinition {
            modifiers: vec![lift, tint],
            ..Default::default()
        };
        let saved = serde_json::to_vec(&draft)?;
        let recovered: TerrainDefinition = serde_json::from_slice(&saved)?;
        assert_eq!(draft, recovered);
        let first = draft.build("Arch")?;
        draft.modifiers.reverse();
        let second = draft.build("Arch")?;
        assert_eq!(first.vertices.len(), second.vertices.len());
        assert!(first
            .vertices
            .iter()
            .zip(&second.vertices)
            .any(|(a, b)| a.color != b.color));
        draft.modifiers.clear();
        let clean = draft.build("Arch")?;
        assert!(clean
            .vertices
            .iter()
            .zip(&first.vertices)
            .any(|(a, b)| a.position != b.position));
        Ok(())
    }
}
