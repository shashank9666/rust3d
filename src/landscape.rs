//! Original, deterministic starter landscape. Y-up; dimensions are scene units.
//! The meshes are ordinary transformable scene geometry, not a viewport backdrop.
use crate::mesh::{Mesh, Vertex};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) mod heightmap;
pub(crate) mod weightmap;

fn hill(x: f32, z: f32, cx: f32, cz: f32, sx: f32, sz: f32) -> f32 {
    (-((x - cx) / sx).powi(2) - ((z - cz) / sz).powi(2)).exp()
}

fn height(x: f32, z: f32) -> f32 {
    // Art-directed landforms frame an open valley. Domain warping breaks up
    // smooth crests without high-frequency mesh noise or per-frame rebuilds.
    let u = x + 3.8 * (z * 0.09 + x * 0.038).sin() + 0.85 * (z * 0.19).cos();
    let v = z + 4.3 * (x * 0.081).sin() + 1.6 * (x * 0.22 + z * 0.13).sin();
    let r = (x * x + z * z).sqrt();
    let horizon = ((r - 18.0) / 75.0).clamp(0.0, 1.0);
    let ridge_signal = 0.57 * (u * 0.079 + v * 0.021).sin() + 0.43 * (v * 0.126 - u * 0.048).cos();
    let ridge = 1.0 - (ridge_signal * ridge_signal + 0.055).sqrt();
    let detail = ((r - 15.0) / 33.0).clamp(0.0, 1.0);
    let wind =
        0.55 * (x * 0.29 + z * 0.16 + (z * 0.18).sin()).cos() + 0.24 * (x * 0.49 - z * 0.32).cos();
    let line = (r - 114.0 - 10.0 * (u * 0.039).sin()) / 18.0;
    let sweep = 11.6 * (-((v + 23.0) / 13.0).powi(2)).exp();
    let saddle = u - (6.0 - 0.49 * (v + 19.0) - sweep) + 1.4 * (v * 0.18).sin();
    let crest = 4.15
        * (-(saddle / 6.8).powi(2)).exp()
        * (-((v + 30.0) / 22.0).powi(2)).exp()
        * (0.9 + 0.18 * (v * 0.26).sin());
    let far_detail =
        ((-v - 44.0) / 42.0).clamp(0.0, 1.0) * (0.33 + 0.67 * ((13.0 - u) / 19.0).clamp(0.0, 1.0));
    let crags = 0.82 * (u * 0.34 + v * 0.24 + 0.54 * (v * 0.21).cos()).sin()
        + 0.41 * (u * 0.54 - v * 0.31 + 0.63 * (u * 0.48).sin()).cos();
    -1.0 + crest
        + 1.15 * hill(u, v, -26.0, -34.0, 17.0, 15.0)
        + 4.1 * hill(u, v, 8.0, -53.0, 12.0, 12.0)
        + 11.1 * hill(u, v, 26.0, -70.0, 25.0, 16.0)
        + 1.6 * hill(u, v, -48.0, -69.0, 21.0, 17.0)
        + 6.0 * hill(u, v, 10.0, 52.0, 22.0, 11.0)
        + 3.0 * hill(u, v, -39.0, 4.0, 10.0, 21.0)
        + (-line * line).exp() * (6.15 + 3.0 * ridge)
        + detail * wind * ridge
        + 1.4 * hill(u + v * 0.31, v, -19.0, -66.0, 14.0, 12.0)
        + 2.5 * hill(u, v, 15.0, -19.0, 15.0, 11.0)
        + 1.7 * hill(u + v * 0.47, v, -33.0, -92.0, 19.0, 13.0)
        + 0.80 * hill(u + v * 0.52, v, -58.0, -61.0, 11.0, 11.0)
        + far_detail * crags * (0.68 + 0.36 * ridge)
        + horizon * (1.7 * ridge * ridge + 0.9 * (u * 0.13 + v * 0.052).sin())
}
// Soft baked sun visibility for this fixed procedural surface only. Shader
// supplies the matching directional/hemispherical preview lighting.
const N: usize = 156;
pub(crate) const WIDTH: usize = N + 1;
pub(crate) const COMPONENT_QUADS: usize = 32;
const SAMPLES: usize = WIDTH * WIDTH;
const STEP: f32 = 1.9;
pub(crate) const HALF: f32 = N as f32 * STEP * 0.5;
const DEFAULT_COLOR: [f32; 3] = [0.66, 0.54, 0.43];
const HEIGHT_LIMIT_CM: i16 = 6400;

#[derive(Clone, Copy, Debug)]
pub enum Brush {
    Raise,
    Lower,
    Smooth,
    Flatten,
    Erase,
    Noise { seed: u32 },
    Erosion,
    Hydro,
    Ramp { start: Vec3, end: Vec3 },
    Visibility { hidden: bool },
    Mirror { axis: MirrorAxis, plane: f32 },
    Copy { source: Vec3 },
    Paint([f32; 3]),
    LayerWeight { layer: usize, subtract: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorAxis {
    X,
    Z,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrushShape {
    #[default]
    Circle,
    Square,
    Diamond,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Falloff {
    #[default]
    Smooth,
    Linear,
    Spherical,
    Tip,
}

#[derive(Clone, Copy, Debug)]
pub struct BrushSettings {
    pub radius: f32,
    pub strength: f32,
    /// Width of the falloff band relative to the radius.
    pub falloff: f32,
    pub shape: BrushShape,
    pub curve: Falloff,
    pub clay: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            radius: 9.,
            strength: 0.30,
            falloff: 1.0,
            shape: BrushShape::Circle,
            curve: Falloff::Smooth,
            clay: false,
        }
    }
}

impl BrushSettings {
    pub fn weight(self, offset: Vec2) -> f32 {
        let radius = self.radius.clamp(1., 60.);
        let power = self.strength.clamp(0., 1.);
        let dist = match self.shape {
            BrushShape::Circle => offset.length(),
            BrushShape::Square => offset.abs().max_element(),
            BrushShape::Diamond => offset.x.abs() + offset.y.abs(),
        } / radius;
        if dist >= 1.0 {
            return 0.;
        }
        let band = self.falloff.clamp(0., 1.);
        let t = ((1.0 - dist) / band.max(f32::EPSILON)).clamp(0., 1.);
        let weight = match self.curve {
            Falloff::Smooth => t * t * (3. - 2. * t),
            Falloff::Linear => t,
            Falloff::Spherical => (t * (2. - t)).sqrt(),
            Falloff::Tip => t * t,
        };
        weight * power
    }
}

// A keyed, spatially coherent value field. The same seed and local sample
// coordinates always produce the same noise instead of accumulating random spikes.
fn brush_noise(p: Vec2, seed: u32) -> f32 {
    let hash = |x: i32, y: i32| {
        let mut r =
            seed ^ (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        r ^= r >> 16;
        r = r.wrapping_mul(0x7feb_352d);
        r ^= r >> 15;
        r = r.wrapping_mul(0x846c_a68b);
        r ^= r >> 16;
        (r >> 8) as f32 / 16_777_215.0 * 2. - 1.
    };
    let layer = |p: Vec2| {
        let i = p.floor().as_ivec2();
        let f = p - p.floor();
        let w = f * f * (Vec2::splat(3.) - 2. * f);
        let mix = |a, b, t| a + (b - a) * t;
        mix(
            mix(hash(i.x, i.y), hash(i.x + 1, i.y), w.x),
            mix(hash(i.x, i.y + 1), hash(i.x + 1, i.y + 1), w.x),
            w.y,
        )
    };
    0.71 * layer(p * 0.18 + Vec2::new(0.51, 0.37)) + 0.29 * layer(p * 0.40 + Vec2::new(0.11, 0.73))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    #[serde(default, skip_serializing_if = "is_zero")]
    offset_cm: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paint: Option<[u8; 3]>,
    /// Hides the quad immediately +X/+Z of the vertex, not its neighbors.
    #[serde(default, skip_serializing_if = "is_false")]
    hidden: bool,
}
fn is_zero(v: &i16) -> bool {
    *v == 0
}
fn is_false(v: &bool) -> bool {
    !*v
}

/// Sparse authored data, independent of generated normals, GPU buffers and triangles.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TerrainRecord {
    #[serde(default, skip_serializing_if = "is_false")]
    flat: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    edits: BTreeMap<u16, Sample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    imported_base: Option<ImportedBase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    component_quads: Option<u16>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    removed_components: BTreeSet<[u16; 2]>,
    #[serde(default, skip_serializing_if = "weightmap::WeightLayers::is_empty")]
    pub(crate) weights: weightmap::WeightLayers,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportedBase {
    samples: Vec<u16>,
    z_scale: f32,
}

impl ImportedBase {
    fn height(&self, x: usize, z: usize) -> f32 {
        (f32::from(self.samples[index(x, z)]) - 32768.) * (self.z_scale / 12800.)
    }
}

impl TerrainRecord {
    pub const COMPONENT_PRESETS: [u16; 7] = [13, 26, 32, 39, 52, 78, 156];

    pub fn component_quads(&self) -> u16 {
        self.component_quads.unwrap_or(COMPONENT_QUADS as u16)
    }

    pub fn component_count(&self) -> usize {
        N.div_ceil(self.component_quads() as usize)
    }

    pub fn component_enabled(&self, x: usize, z: usize) -> bool {
        !self.removed_components.contains(&[x as u16, z as u16])
    }

    pub fn set_component_quads(&mut self, quads: u16) -> anyhow::Result<()> {
        anyhow::ensure!(
            Self::COMPONENT_PRESETS.contains(&quads),
            "Unsupported component size"
        );
        anyhow::ensure!(
            quads == self.component_quads() || self.removed_components.is_empty(),
            "Restore deleted components before changing component size."
        );
        self.component_quads = (quads != COMPONENT_QUADS as u16).then_some(quads);
        Ok(())
    }

    pub fn set_component_enabled(
        &mut self,
        x: usize,
        z: usize,
        enabled: bool,
    ) -> anyhow::Result<bool> {
        let count = self.component_count();
        anyhow::ensure!(x < count && z < count, "Component is out of bounds");
        let coord = [x as u16, z as u16];
        if enabled {
            Ok(self.removed_components.remove(&coord))
        } else if self.removed_components.contains(&coord) {
            Ok(false)
        } else {
            anyhow::ensure!(
                self.removed_components.len() + 1 < count * count,
                "Keep at least one Landscape component"
            );
            Ok(self.removed_components.insert(coord))
        }
    }

    fn cell_in_removed_component(&self, x: usize, z: usize) -> bool {
        let size = self.component_quads() as usize;
        !self.component_enabled(x / size, z / size)
    }

    pub fn component_at(&self, point: Vec3) -> Option<[usize; 2]> {
        let q = (Vec2::new(point.x, point.z) + Vec2::splat(HALF)) / STEP;
        if !q.is_finite() || q.min_element() < 0. || q.max_element() > N as f32 {
            return None;
        }
        let size = self.component_quads() as usize;
        Some([
            (q.x as usize).min(N - 1) / size,
            (q.y as usize).min(N - 1) / size,
        ])
    }

    pub fn component_bounds(&self, x: usize, z: usize) -> [Vec2; 2] {
        let size = self.component_quads() as usize;
        [
            Vec2::new(coord(x * size), coord(z * size)),
            Vec2::new(
                coord(((x + 1) * size).min(N)),
                coord(((z + 1) * size).min(N)),
            ),
        ]
    }

    pub fn component_center(&self, x: usize, z: usize) -> Vec2 {
        let size = self.component_quads() as usize;
        let axis = |i: usize| (coord(i * size) + coord(((i + 1) * size).min(N))) * 0.5;
        Vec2::new(axis(x), axis(z))
    }

    pub fn with_heightmap(mut self, samples: Vec<u16>, z_scale: f32) -> Self {
        self.flat = true;
        self.imported_base = Some(ImportedBase { samples, z_scale });
        self
    }
    pub fn heightmap_scale(&self) -> f32 {
        self.imported_base.as_ref().map_or(100., |b| b.z_scale)
    }
    pub fn procedural_default(&self) -> bool {
        !self.flat
            && self.edits.is_empty()
            && self.component_quads.is_none()
            && self.removed_components.is_empty()
            && self.weights.is_empty()
    }
    pub fn flat() -> Self {
        Self {
            flat: true,
            edits: BTreeMap::new(),
            imported_base: None,
            ..Self::default()
        }
    }
    pub fn without_edits(&self) -> Self {
        Self {
            flat: self.flat,
            edits: BTreeMap::new(),
            imported_base: self.imported_base.clone(),
            component_quads: self.component_quads,
            removed_components: self.removed_components.clone(),
            weights: self.weights.clone(),
        }
    }
}

/// Height field lives on the asset, so all actor instances see the same edits.
pub(crate) struct Terrain {
    pub record: TerrainRecord,
    base: Vec<f32>,
    grid: Vec<Vertex>,
}

fn coord(i: usize) -> f32 {
    STEP * i as f32 - HALF
}
fn index(x: usize, z: usize) -> usize {
    z * WIDTH + x
}
fn vertex(x: usize, z: usize) -> Vec3 {
    Vec3::new(coord(x), 0., coord(z))
}

impl Terrain {
    pub fn new(record: TerrainRecord) -> anyhow::Result<Self> {
        anyhow::ensure!(
            record.edits.iter().all(|(&k, e)| (k as usize) < SAMPLES
                && (-HEIGHT_LIMIT_CM..=HEIGHT_LIMIT_CM).contains(&e.offset_cm)
                && (!e.hidden || ((k as usize) % WIDTH < N && (k as usize) / WIDTH < N))),
            "invalid landscape edit sample"
        );
        anyhow::ensure!(
            record.imported_base.as_ref().is_none_or(
                |base| base.samples.len() == SAMPLES && (1. ..=1000.).contains(&base.z_scale)
            ),
            "invalid imported landscape base"
        );
        anyhow::ensure!(
            TerrainRecord::COMPONENT_PRESETS.contains(&record.component_quads()),
            "Invalid Landscape component size"
        );
        let count = record.component_count();
        anyhow::ensure!(
            record.removed_components.len() < count * count
                && record
                    .removed_components
                    .iter()
                    .all(|[x, z]| usize::from(*x) < count && usize::from(*z) < count),
            "Invalid deleted Landscape components"
        );
        record.weights.validate(WIDTH, WIDTH)?;
        let flat = record.flat;
        let mut base = Vec::with_capacity(SAMPLES);
        let mut grid = Vec::with_capacity(SAMPLES);
        for z in 0..WIDTH {
            for x in 0..WIDTH {
                let pos = vertex(x, z);
                let y = if let Some(base) = &record.imported_base {
                    base.height(x, z)
                } else if flat {
                    0.
                } else {
                    height(pos.x, pos.z)
                };
                let surface = record
                    .edits
                    .get(&(index(x, z) as u16))
                    .copied()
                    .unwrap_or_default();
                let base_color = surface
                    .paint
                    .map(|rgb| rgb.map(|v| f32::from(v) / 255.))
                    .unwrap_or(DEFAULT_COLOR);
                let color = record.weights.color_at(index(x, z), base_color);
                base.push(y);
                grid.push(Vertex {
                    position: [pos.x, y + f32::from(surface.offset_cm) * 0.01, pos.z],
                    normal: [0., 1., 0.],
                    color,
                });
            }
        }
        let mut state = Self { record, base, grid };
        for z in 0..WIDTH {
            for x in 0..WIDTH {
                if !flat || state.record.imported_base.is_some() || !state.record.edits.is_empty() {
                    state.update_grid_normal(x, z);
                }
            }
        }
        Ok(state)
    }

    pub fn heightmap_pixels(&self, z_scale: f32, flip: bool) -> anyhow::Result<Vec<u16>> {
        anyhow::ensure!(
            (1. ..=1000.).contains(&z_scale),
            "Invalid Heightmap Z Scale"
        );
        let mut pixels = Vec::with_capacity(SAMPLES);
        for z in 0..WIDTH {
            let row = if flip { N - z } else { z };
            for x in 0..WIDTH {
                let v = self.grid_y(x, row) * (12800. / z_scale) + 32768.;
                anyhow::ensure!(
                    (0. ..=65535.).contains(&v.round()),
                    "Height exceeds the export range. Increase Heightmap Z Scale."
                );
                pixels.push(v.round() as u16);
            }
        }
        Ok(pixels)
    }

    fn grid_y(&self, x: usize, z: usize) -> f32 {
        self.grid[index(x, z)].position[1]
    }

    fn interpolate(x: f32, z: f32, sample: impl Fn(usize, usize) -> f32) -> f32 {
        let a = Vec2::new(x, z) / STEP + Vec2::splat(N as f32 * 0.5);
        let a = a.clamp(Vec2::ZERO, Vec2::splat(N as f32));
        let i = a.x.floor() as usize;
        let j = a.y.floor() as usize;
        let u = a.x.fract();
        let v = a.y.fract();
        let p = sample(i, j);
        let q = sample((i + 1).min(N), j);
        let r = sample(i, (j + 1).min(N));
        let s = sample((i + 1).min(N), (j + 1).min(N));
        if u + v <= 1. {
            p + (q - p) * u + (r - p) * v
        } else {
            s + (r - s) * (1. - u) + (q - s) * (1. - v)
        }
    }

    fn height_at(&self, x: f32, z: f32) -> f32 {
        if self.record.imported_base.is_some() {
            return Self::interpolate(x, z, |i, j| self.grid_y(i, j));
        }
        let base = if self.record.flat { 0. } else { height(x, z) };
        if self.record.edits.is_empty() {
            return base;
        }
        base + Self::interpolate(x, z, |i, j| self.grid_y(i, j) - self.base[index(i, j)])
    }

    /// Height on the actual triangle mesh, not the smooth surface used for lighting.
    pub fn surface_height(&self, x: f32, z: f32) -> Option<f32> {
        ((-HALF..=HALF).contains(&x) && (-HALF..=HALF).contains(&z))
            .then(|| {
                let [cx, cz] = self.record.component_at(Vec3::new(x, 0., z))?;
                self.record
                    .component_enabled(cx, cz)
                    .then(|| Self::interpolate(x, z, |i, j| self.grid_y(i, j)))
            })
            .flatten()
    }

    fn update_grid_normal(&mut self, x: usize, z: usize) {
        let k = index(x, z);
        let p = Vec3::from(self.grid[k].position);
        let pos = p + Vec3::new(0.3, 0., 0.3);
        let neg = p - Vec3::new(0.3, 0., 0.3);
        let sample = |x, z| self.height_at(x, z);
        let normal = Vec3::new(
            sample(neg.x, p.z) - sample(pos.x, p.z),
            0.6,
            sample(p.x, neg.z) - sample(p.x, pos.z),
        )
        .normalize();
        let visibility = {
            let horizon = [2., 4., 6., 9., 13., 18., 25.]
                .into_iter()
                .filter_map(|d| {
                    let q = Vec2::new(p.x + 0.90 * d, p.z - 0.435 * d);
                    (!self.hidden_at(q)).then(|| (self.height_at(q.x, q.y) - p.y - 0.07) / d)
                })
                .fold(0.0_f32, f32::max);
            let t = ((horizon - 0.255) / 0.092).clamp(0., 1.);
            1. - t * t * (3. - 2. * t)
        };
        // Built-in landscape only: the vertex shader extracts baked visibility
        // from normal length, then restores the unit shading normal. This keeps
        // the built-in mesh compatible with the renderer's shared vertex layout.
        self.grid[k].normal = (normal * (0.5 + 0.5 * visibility)).to_array();
    }

    /// Local rainfall preview. Route flow over a descending height DAG, erode
    /// where it accelerates, and settle transported material at flatter cells.
    fn hydraulic_deltas(
        &self,
        center: Vec2,
        settings: BrushSettings,
        x_bounds: (usize, usize),
        z_bounds: (usize, usize),
    ) -> Vec<f32> {
        let mut cells = Vec::new();
        let mut rainfall = vec![0.; SAMPLES];
        let mut water = vec![0.; SAMPLES];
        let mut sediment = vec![0.; SAMPLES];
        let mut deltas = vec![0.; SAMPLES];
        for z in z_bounds.0..=z_bounds.1 {
            for x in x_bounds.0..=x_bounds.1 {
                let rain = settings.weight(Vec2::new(coord(x), coord(z)) - center);
                if rain <= 0. {
                    continue;
                }
                let k = index(x, z);
                rainfall[k] = rain;
                water[k] = rain * 0.92;
                cells.push(k);
            }
        }
        cells.sort_unstable_by(|&a, &b| {
            self.grid[b].position[1]
                .total_cmp(&self.grid[a].position[1])
                .then(a.cmp(&b))
        });
        for k in cells {
            let (x, z) = (k % WIDTH, k / WIDTH);
            let y = self.grid[k].position[1];
            let target = [
                (x.saturating_sub(1), z),
                ((x + 1).min(N), z),
                (x, z.saturating_sub(1)),
                (x, (z + 1).min(N)),
            ]
            .into_iter()
            .map(|(x, z)| index(x, z))
            .filter(|&next| rainfall[next] > 0. && y - self.grid[next].position[1] > 0.006)
            .min_by(|&a, &b| {
                self.grid[a].position[1]
                    .total_cmp(&self.grid[b].position[1])
                    .then(a.cmp(&b))
            });
            if let Some(next) = target {
                let incline = (y - self.grid[next].position[1]) / STEP;
                let capacity = water[k] * incline.min(2.0) * 1.35;
                let carried = sediment[k];
                let exchange = if carried < capacity {
                    -(capacity - carried).min(rainfall[k] * 0.65)
                } else {
                    (carried - capacity) * 0.6
                };
                deltas[k] += exchange;
                sediment[next] += carried - exchange;
                water[next] += water[k] * 0.86;
            } else {
                deltas[k] += sediment[k];
            }
        }
        deltas
    }

    fn hidden_at(&self, p: Vec2) -> bool {
        let q = (p + Vec2::splat(HALF)) / STEP;
        if q.min_element() < 0. || q.max_element() >= N as f32 {
            return false;
        }
        self.cell_hidden(q.x as usize, q.y as usize)
    }

    fn cell_hidden(&self, x: usize, z: usize) -> bool {
        self.record.cell_in_removed_component(x, z)
            || self
                .record
                .edits
                .get(&(index(x, z) as u16))
                .is_some_and(|sample| sample.hidden)
    }

    pub fn mesh(&self) -> Mesh {
        let mut vertices = Vec::with_capacity(N * N * 6);
        let mut draw_sections = Vec::new();
        let component_quads = self.record.component_quads() as usize;
        for tile_z in (0..N).step_by(component_quads) {
            for tile_x in (0..N).step_by(component_quads) {
                if self.record.cell_in_removed_component(tile_x, tile_z) {
                    continue;
                }
                let first = vertices.len() as u32;
                for z in tile_z..(tile_z + component_quads).min(N) {
                    for x in tile_x..(tile_x + component_quads).min(N) {
                        if self.cell_hidden(x, z) {
                            continue;
                        }
                        let a = index(x, z);
                        let b = a + WIDTH;
                        for k in [a, b, a + 1, a + 1, b, b + 1] {
                            vertices.push(self.grid[k]);
                        }
                    }
                }
                let end = vertices.len() as u32;
                if first != end {
                    draw_sections.push(first..end);
                }
            }
        }
        Mesh {
            name: "Landscape".into(),
            vertices,
            draw_sections,
            ..Mesh::default()
        }
    }

    /// Ray/triangle hit, walking only the ordered cells the ray actually crosses.
    pub fn ray_hit(&self, o: Vec3, d: Vec3) -> Option<Vec3> {
        self.ray_lookup(o, d, false)
    }

    pub fn ray_hit_through_holes(&self, o: Vec3, d: Vec3) -> Option<Vec3> {
        self.ray_lookup(o, d, true)
    }

    fn ray_lookup(&self, o: Vec3, d: Vec3, include_holes: bool) -> Option<Vec3> {
        if !o.is_finite() || !d.is_finite() || d.length_squared() < 1e-12 {
            return None;
        }
        let side = |origin: f32, dir: f32| -> Option<(f32, f32)> {
            if dir.abs() < 1e-8 {
                return (-HALF..=HALF)
                    .contains(&origin)
                    .then_some((f32::NEG_INFINITY, f32::INFINITY));
            }
            let a = (-HALF - origin) / dir;
            let b = (HALF - origin) / dir;
            Some((a.min(b), a.max(b)))
        };
        let (a, b) = side(o.x, d.x)?;
        let (c, e) = side(o.z, d.z)?;
        let t = a.max(c).max(0.);
        let end = b.min(e);
        if t > end {
            return None;
        }
        let p = o + d * t;
        let cell = |v: f32| ((v + HALF) / STEP).floor().clamp(0., N as f32 - 1.) as usize;
        let (mut x, mut z) = (cell(p.x), cell(p.z));
        let edge = |i: usize, origin: f32, dir: f32| {
            if dir.abs() < 1e-8 {
                f32::INFINITY
            } else {
                (coord(if dir > 0. { i + 1 } else { i }) - origin) / dir
            }
        };
        let tri = |a: usize, b: usize, c: usize| -> Option<f32> {
            let a = Vec3::from(self.grid[a].position);
            let ab = Vec3::from(self.grid[b].position) - a;
            let ac = Vec3::from(self.grid[c].position) - a;
            let p = d.cross(ac);
            let det = ab.dot(p);
            if det.abs() < 1e-7 {
                return None;
            }
            let delta = o - a;
            let u = delta.dot(p) / det;
            let q = delta.cross(ab);
            let v = d.dot(q) / det;
            let t = ac.dot(q) / det;
            (u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 && t >= 0. && t <= end + 0.001)
                .then_some(t)
        };
        for _ in 0..N * 2 + 2 {
            let k = index(x, z);
            let l = k + WIDTH;
            if !self.record.cell_in_removed_component(x, z)
                && (include_holes || !self.cell_hidden(x, z))
            {
                let hit = tri(k, l, k + 1)
                    .into_iter()
                    .chain(tri(k + 1, l, l + 1))
                    .min_by(f32::total_cmp);
                if let Some(t) = hit {
                    return Some(o + d * t);
                }
            }
            let next_x = edge(x, o.x, d.x);
            let next_z = edge(z, o.z, d.z);
            if next_x.min(next_z) >= end || !next_x.min(next_z).is_finite() {
                break;
            }
            if next_x <= next_z {
                x = x.checked_add_signed(if d.x < 0. { -1 } else { 1 })?;
                if x >= N {
                    break;
                }
            } else {
                z = z.checked_add_signed(if d.z < 0. { -1 } else { 1 })?;
                if z >= N {
                    break;
                }
            }
        }
        None
    }

    #[cfg(test)]
    pub fn dab(
        &mut self,
        p: Vec3,
        radius: f32,
        strength: f32,
        brush: Brush,
    ) -> anyhow::Result<bool> {
        self.dab_with(
            p,
            BrushSettings {
                radius,
                strength,
                ..Default::default()
            },
            brush,
        )
    }

    pub fn dab_with(
        &mut self,
        p: Vec3,
        settings: BrushSettings,
        brush: Brush,
    ) -> anyhow::Result<bool> {
        let valid_point = |v: Vec3| v.is_finite() && v.abs().max_element() <= 100_000.;
        anyhow::ensure!(
            valid_point(p)
                && settings.radius.is_finite()
                && settings.strength.is_finite()
                && settings.falloff.is_finite(),
            "invalid landscape brush"
        );
        match brush {
            Brush::Paint(c) => anyhow::ensure!(
                c.iter().all(|v| (0.0..=1.0).contains(v)),
                "invalid landscape paint color"
            ),
            Brush::Ramp { start, end } => anyhow::ensure!(
                valid_point(start)
                    && valid_point(end)
                    && Vec2::new(end.x - start.x, end.z - start.z).length_squared() >= 0.25,
                "choose two distinct ramp endpoints"
            ),
            Brush::Mirror { plane, .. } => anyhow::ensure!(
                plane.is_finite() && plane.abs() <= HALF,
                "mirror plane is outside the landscape"
            ),
            Brush::Copy { source } => anyhow::ensure!(
                valid_point(source) && self.surface_height(source.x, source.z).is_some(),
                "copy source is outside the landscape"
            ),
            _ => {}
        }
        let size = settings.radius.clamp(1., 60.);
        let power = settings.strength.clamp(0., 1.);
        if power == 0. {
            return Ok(false);
        }
        let point = |v: Vec3| Vec2::new(v.x, v.z);
        let (start, end) = match brush {
            Brush::Ramp { start, end } => (start, end),
            _ => (p, p),
        };
        let a = point(start);
        let b = point(end);
        let at = |v: f32| ((v + HALF) / STEP).clamp(0., N as f32) as usize;
        let min = a.min(b) - Vec2::splat(size + STEP);
        let max = a.max(b) + Vec2::splat(size + STEP);
        let (x0, x1, z0, z1) = (at(min.x), at(max.x), at(min.y), at(max.y));
        let hydro = matches!(brush, Brush::Hydro)
            .then(|| self.hydraulic_deltas(a, settings, (x0, x1), (z0, z1)));
        let mut changes = Vec::new();
        let mut geometry = false;
        let mut weight_changed = false;
        let weight_target = if let Brush::LayerWeight { layer, subtract } = brush {
            let name = self
                .record
                .weights
                .layers()
                .get(layer)
                .ok_or_else(|| anyhow::anyhow!("Select a target layer first"))?
                .name
                .clone();
            Some((name, if subtract { -1. } else { 1. }))
        } else {
            None
        };
        for z in z0..=z1 {
            for x in x0..=x1 {
                let q = Vec2::new(coord(x), coord(z));
                let k = index(x, z);
                let is_visibility = matches!(brush, Brush::Visibility { .. });
                if is_visibility && (x >= N || z >= N) {
                    continue;
                }
                let center_sample = if is_visibility {
                    q + Vec2::splat(STEP * 0.5)
                } else {
                    q
                };
                let t = if matches!(brush, Brush::Ramp { .. }) {
                    ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0., 1.)
                } else {
                    0.
                };
                let center = a.lerp(b, t);
                let amount = settings.weight(center_sample - center);
                if amount <= 0. {
                    continue;
                }
                if self
                    .record
                    .cell_in_removed_component(x.min(N - 1), z.min(N - 1))
                    && self
                        .record
                        .cell_in_removed_component(x.saturating_sub(1), z.saturating_sub(1))
                    && self
                        .record
                        .cell_in_removed_component(x.saturating_sub(1), z.min(N - 1))
                    && self
                        .record
                        .cell_in_removed_component(x.min(N - 1), z.saturating_sub(1))
                {
                    continue;
                }
                let old = self
                    .record
                    .edits
                    .get(&(k as u16))
                    .copied()
                    .unwrap_or_default();
                let unweighted_color = old
                    .paint
                    .map(|rgb| rgb.map(|v| f32::from(v) / 255.))
                    .unwrap_or(DEFAULT_COLOR);
                if let Some((name, sign)) = &weight_target {
                    if self
                        .record
                        .weights
                        .paint_sample(name, k, amount * sign * 0.18)
                    {
                        self.grid[k].color = self.record.weights.color_at(k, unweighted_color);
                        weight_changed = true;
                    }
                    continue;
                }
                let mut new = old;
                let y = self.grid_y(x, z);
                let mut write_y = |target: f32| {
                    let cm = ((y + (target - y) * amount - self.base[k]) * 100.).round();
                    new.offset_cm =
                        cm.clamp(f32::from(-HEIGHT_LIMIT_CM), f32::from(HEIGHT_LIMIT_CM)) as i16;
                };
                let paint = |target: [f32; 3]| {
                    let current = unweighted_color;
                    let mixed = std::array::from_fn(|i| {
                        ((current[i] + (target[i] - current[i]) * amount) * 255.).round() as u8
                    });
                    let base = DEFAULT_COLOR.map(|v| (v * 255.).round() as u8);
                    (mixed != base).then_some(mixed)
                };
                match brush {
                    Brush::LayerWeight { .. } => unreachable!("handled above"),
                    Brush::Raise => write_y(if settings.clay {
                        y.max(p.y + 1.8)
                    } else {
                        y + 1.8
                    }),
                    Brush::Lower => write_y(if settings.clay {
                        y.min(p.y - 1.8)
                    } else {
                        y - 1.8
                    }),
                    Brush::Erase => {
                        write_y(self.base[k]);
                        if old.paint.is_some() {
                            new.paint = paint(DEFAULT_COLOR);
                        }
                    }
                    Brush::Noise { seed } => write_y(y + 1.8 * brush_noise(q, seed)),
                    Brush::Flatten => write_y(p.y),
                    Brush::Smooth | Brush::Erosion => {
                        let neighbors = [
                            (x.saturating_sub(1), z),
                            ((x + 1).min(N), z),
                            (x, z.saturating_sub(1)),
                            (x, (z + 1).min(N)),
                        ];
                        if matches!(brush, Brush::Erosion) {
                            // Talus relaxation. Pairwise downhill exchange above
                            // the resting angle largely preserves local volume.
                            let slide = neighbors
                                .into_iter()
                                .map(|(u, v)| {
                                    let w = settings.weight(Vec2::new(coord(u), coord(v)) - center);
                                    let dh = self.grid_y(u, v) - y;
                                    dh.signum() * (dh.abs() - 0.065 * STEP).max(0.) * w.min(amount)
                                        / amount
                                })
                                .sum::<f32>();
                            write_y(y + 0.235 * slide);
                        } else {
                            // Isotropic 5x5 Gaussian instead of a cross-shaped stencil.
                            // Sample a stable snapshot so each stroke is scan-order independent.
                            let weights = [1., 4., 6., 4., 1.];
                            let mut weighted = 0.;
                            for (j, wz) in weights.into_iter().enumerate() {
                                for (i, wx) in weights.into_iter().enumerate() {
                                    let sx = x.saturating_add(i).saturating_sub(2).min(N);
                                    let sz = z.saturating_add(j).saturating_sub(2).min(N);
                                    weighted += self.grid_y(sx, sz) * wx * wz;
                                }
                            }
                            write_y(weighted / 256.);
                        }
                    }
                    Brush::Ramp { .. } => write_y(start.y + (end.y - start.y) * t),
                    Brush::Hydro => write_y(y + hydro.as_ref().unwrap()[k] / amount),
                    Brush::Visibility { hidden } => {
                        if amount >= 0.12 * power {
                            new.hidden = hidden;
                        }
                    }
                    Brush::Paint(rgb) => new.paint = paint(rgb),
                    Brush::Copy { .. } | Brush::Mirror { .. } => {
                        let (source_pos, vertical_shift) = match brush {
                            Brush::Copy { source } => (point(source) + q - center, p.y - source.y),
                            Brush::Mirror {
                                axis: MirrorAxis::X,
                                plane,
                            } => (Vec2::new(2. * plane - q.x, q.y), 0.),
                            Brush::Mirror {
                                axis: MirrorAxis::Z,
                                plane,
                            } => (Vec2::new(q.x, 2. * plane - q.y), 0.),
                            _ => unreachable!(),
                        };
                        if let Some(src_y) = self.surface_height(source_pos.x, source_pos.y) {
                            write_y(src_y + vertical_shift);
                            new.paint = paint(std::array::from_fn(|channel| {
                                Self::interpolate(source_pos.x, source_pos.y, |u, v| {
                                    self.grid[index(u, v)].color[channel]
                                })
                            }));
                        }
                    }
                }
                if new != old {
                    geometry |= new.offset_cm != old.offset_cm || new.hidden != old.hidden;
                    changes.push((k, new));
                }
            }
        }
        if changes.is_empty() {
            return Ok(weight_changed);
        }
        for (k, new) in changes {
            self.grid[k].position[1] = self.base[k] + f32::from(new.offset_cm) * 0.01;
            let base_color = new
                .paint
                .map(|rgb| rgb.map(|v| f32::from(v) / 255.))
                .unwrap_or(DEFAULT_COLOR);
            self.grid[k].color = self.record.weights.color_at(k, base_color);
            if new == Sample::default() {
                self.record.edits.remove(&(k as u16));
            } else {
                self.record.edits.insert(k as u16, new);
            }
        }
        if geometry {
            // The sun trace looks +X/-Z for up to 25 units. Update only changed
            // vertices, their normal neighbors and the affected lee-side region.
            const CAST: usize = 16;
            for z in z0.saturating_sub(2)..=(z1 + CAST).min(N) {
                for x in x0.saturating_sub(CAST)..=(x1 + 2).min(N) {
                    self.update_grid_normal(x, z);
                }
            }
        }
        Ok(true)
    }
}
#[cfg(test)]
pub fn terrain() -> Mesh {
    Terrain::new(TerrainRecord::default()).unwrap().mesh()
}

pub fn stage() -> Mesh {
    // Physical slab including its sides so orbiting around its edge is valid.
    let rotation = glam::Quat::from_rotation_y(0.13);
    let corners = [[-13.0, -2.1], [13.0, -2.1], [13.0, 24.0], [-13.0, 24.0]];
    let p = |i: usize, h| (rotation * Vec3::new(corners[i][0], h, corners[i][1])).to_array();
    let mut vertices = Vec::new();
    let mut face = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
        let n = (Vec3::from(b) - Vec3::from(a))
            .cross(Vec3::from(c) - Vec3::from(a))
            .normalize()
            .to_array();
        vertices.extend([a, b, c, a, c, d].map(|position| Vertex {
            position,
            normal: n,
            color: [0.60, 0.52, 0.43],
        }));
    };
    face(p(0, 0.0), p(3, 0.0), p(2, 0.0), p(1, 0.0));
    face(p(0, -1.5), p(1, -1.5), p(2, -1.5), p(3, -1.5));
    for i in 0..4 {
        let j = (i + 1) % 4;
        face(p(j, 0.0), p(j, -1.5), p(i, -1.5), p(i, 0.0));
    }
    Mesh {
        name: "Tiled Platform".into(),
        vertices,
        ..Mesh::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn component_retiling_and_removal_preserve_height_samples() -> anyhow::Result<()> {
        let mut record = TerrainRecord::flat().with_heightmap(vec![33000; WIDTH * WIDTH], 100.);
        record.set_component_quads(26)?;
        let original = Terrain::new(record.clone())?;
        assert_eq!(original.mesh().draw_sections.len(), 36);
        let c = record.component_center(2, 3);
        let o = Vec3::new(c.x, 10., c.y);
        assert_eq!(record.component_at(o), Some([2, 3]));
        assert!(record.set_component_enabled(2, 3, false)?);
        assert!(record.set_component_quads(39).is_err());
        let reopened: TerrainRecord = serde_json::from_str(&serde_json::to_string(&record)?)?;
        let removed = Terrain::new(reopened)?;
        assert_eq!(removed.mesh().draw_sections.len(), 35);
        assert!(removed.ray_hit(o, -Vec3::Y).is_none());
        assert!(removed.ray_hit_through_holes(o, -Vec3::Y).is_none());
        assert!(removed.surface_height(c.x, c.y).is_none());
        assert_eq!(
            original.heightmap_pixels(100., false)?,
            removed.heightmap_pixels(100., false)?
        );
        assert!(record.set_component_enabled(2, 3, true)?);
        record.set_component_quads(39)?;
        let restored = Terrain::new(record)?;
        assert_eq!(restored.mesh().draw_sections.len(), 16);
        assert!(restored.ray_hit(o, -Vec3::Y).is_some());
        Ok(())
    }

    #[test]
    fn layer_brush_roundtrips_and_changes_rendered_vertex_color() -> anyhow::Result<()> {
        let mut record = TerrainRecord::flat();
        record
            .weights
            .set_layer("Rock", [24, 64, 180], vec![0; WIDTH * WIDTH], WIDTH, WIDTH)?;
        let mut t = Terrain::new(record)?;
        let initial = t.grid[index(N / 2, N / 2)].color;
        let brush = BrushSettings {
            radius: 10.,
            strength: 1.,
            ..Default::default()
        };
        assert!(t.dab_with(
            Vec3::ZERO,
            brush,
            Brush::LayerWeight {
                layer: 0,
                subtract: false
            }
        )?);
        let color = t.grid[index(N / 2, N / 2)].color;
        assert_ne!(initial, color);
        let mut reopened = Terrain::new(serde_json::from_str(&serde_json::to_string(&t.record)?)?)?;
        assert_eq!(reopened.grid[index(N / 2, N / 2)].color, color);
        assert!(reopened.dab_with(
            Vec3::ZERO,
            brush,
            Brush::LayerWeight {
                layer: 0,
                subtract: true
            }
        )?);
        assert_eq!(reopened.grid[index(N / 2, N / 2)].color, initial);
        Ok(())
    }

    #[test]
    fn brush_raises_smooths_flattens_paints_and_lowers() {
        let mut t = Terrain::new(TerrainRecord::flat()).unwrap();
        let origin = Vec3::new(0., 15., 0.);
        let hit = |t: &Terrain| t.ray_hit(origin, -Vec3::Y).unwrap();
        assert_eq!(hit(&t).y, 0.);
        assert!(t.ray_hit(Vec3::new(1000., 15., 0.), -Vec3::Y).is_none());
        assert!(t.dab(Vec3::ZERO, 4.0, 1.0, Brush::Raise).unwrap());
        let raised = hit(&t).y;
        assert!((raised - 1.8).abs() < 1e-3);
        assert!(t.dab(Vec3::ZERO, 4.0, 1.0, Brush::Smooth).unwrap());
        assert!(hit(&t).y < raised);
        assert!(t
            .dab(Vec3::new(0., 4., 0.), 4.0, 1.0, Brush::Flatten)
            .unwrap());
        assert!((hit(&t).y - 4.).abs() < 1e-3);
        assert!(t
            .dab(Vec3::ZERO, 4.0, 1.0, Brush::Paint([0.12, 0.41, 0.72]))
            .unwrap());
        let center = t.grid[index(N / 2, N / 2)];
        assert!((center.color[2] - 0.72).abs() < 0.004);
        assert_eq!(hit(&t).y, 4.);
        let p = Vec3::new(0.1, 20., -0.6);
        assert!(
            (t.ray_hit(p, -Vec3::Y).unwrap().y - t.surface_height(p.x, p.z).unwrap()).abs() < 1e-4
        );
        assert!(t.surface_height(f32::NAN, 0.).is_none());
        assert!(t.surface_height(HALF + STEP, 0.).is_none());
        assert!(t.dab(Vec3::ZERO, 4.0, 1.0, Brush::Lower).unwrap());
        assert!((hit(&t).y - 2.2).abs() < 1e-3);
        assert!(t
            .dab(Vec3::ZERO, 4.0, 0.0, Brush::Raise)
            .is_ok_and(|changed| !changed));
        assert!(t
            .dab(Vec3::ZERO, 4.0, 1.0, Brush::Paint([f32::NAN, 1., 1.]))
            .is_err());
    }

    #[test]
    fn brush_shapes_falloffs_and_clay_change_the_actual_footprint() {
        let mut profile = BrushSettings {
            radius: 4.,
            strength: 1.,
            ..Default::default()
        };
        let offset = Vec2::new(3., 3.);
        assert_eq!(profile.weight(offset), 0.);
        profile.shape = BrushShape::Square;
        assert!(profile.weight(offset) > 0.);
        profile.shape = BrushShape::Diamond;
        assert_eq!(profile.weight(offset), 0.);
        let p = Vec2::new(3., 0.);
        profile.curve = Falloff::Linear;
        let linear = profile.weight(p);
        profile.curve = Falloff::Tip;
        assert!(profile.weight(p) < linear);
        profile.curve = Falloff::Spherical;
        assert!(profile.weight(p) > linear);
        profile.falloff = 0.1;
        assert_eq!(profile.weight(p), 1.);
        let mut t = Terrain::new(TerrainRecord::flat()).unwrap();
        assert!(t.dab_with(Vec3::ZERO, profile, Brush::Raise).unwrap());
        profile.clay = true;
        let _ = t.dab_with(Vec3::ZERO, profile, Brush::Raise).unwrap();
        assert!((t.surface_height(0., 0.).unwrap() - 1.8).abs() < 0.001);
    }

    #[test]
    fn advanced_brushes_edit_and_restore_the_mesh() {
        let mut t = Terrain::new(TerrainRecord::flat()).unwrap();
        let profile = BrushSettings {
            radius: 5.,
            strength: 1.,
            falloff: 0.2,
            ..Default::default()
        };
        let sample = |t: &Terrain, x: f32, z: f32| t.surface_height(x, z).unwrap();
        let start = Vec3::new(0., 1., 0.);
        let end = Vec3::new(11.4, 7., 0.);
        assert!(t
            .dab_with(end, profile, Brush::Ramp { start, end })
            .unwrap());
        assert!((sample(&t, 5.7, 0.) - 4.).abs() < 0.02);
        assert!((sample(&t, 11.4, 0.) - 7.).abs() < 0.02);
        assert!(t
            .dab_with(
                Vec3::new(-11.4, 0., 0.),
                profile,
                Brush::Mirror {
                    axis: MirrorAxis::X,
                    plane: 0.
                }
            )
            .unwrap());
        assert!((sample(&t, -11.4, 0.) - 7.).abs() < 0.02);
        let source = Vec3::new(11.4, 7., 0.);
        let target = Vec3::new(25., 0., 0.);
        // Relative height around the sampled source center is preserved.
        assert!(t.dab_with(target, profile, Brush::Copy { source }).unwrap());
        assert!(sample(&t, 22.8, 0.) < -0.25);
        let ray = Vec3::new(-11.2, 20., 0.6);
        let initial = t.mesh().vertices.len();
        let p = t.ray_hit(ray, -Vec3::Y).unwrap();
        assert!(t
            .dab_with(p, profile, Brush::Visibility { hidden: true })
            .unwrap());
        assert!(t.mesh().vertices.len() < initial);
        assert!(t.ray_hit(ray, -Vec3::Y).is_none());
        assert_eq!(t.ray_hit_through_holes(ray, -Vec3::Y), Some(p));
        let encoded = serde_json::to_vec(&t.record).unwrap();
        let before = serde_json::from_slice(&encoded).unwrap();
        let mut reopened = Terrain::new(before).unwrap();
        assert!(reopened.ray_hit(ray, -Vec3::Y).is_none());
        assert!(reopened
            .dab_with(p, profile, Brush::Visibility { hidden: false })
            .unwrap());
        assert_eq!(reopened.ray_hit(ray, -Vec3::Y), Some(p));
        assert_eq!(reopened.mesh().vertices.len(), initial);
        assert!(reopened
            .dab_with(Vec3::new(-11.4, 0., 0.), profile, Brush::Erase)
            .unwrap());
        assert!(sample(&reopened, -11.4, 0.).abs() < 0.02);
    }

    #[test]
    fn default_erosion_strength_changes_a_gently_sculpted_hill() {
        let profile = BrushSettings::default();
        let center = Vec3::ZERO;
        for brush in [Brush::Erosion, Brush::Hydro] {
            let mut terrain = Terrain::new(TerrainRecord::flat()).unwrap();
            assert!(
                !terrain.dab_with(center, profile, brush).unwrap(),
                "a level surface should not erode"
            );
            for _ in 0..4 {
                terrain.dab_with(center, profile, Brush::Raise).unwrap();
            }
            let before = terrain.record.clone();
            let mut changed = false;
            for _ in 0..5 {
                changed |= terrain.dab_with(center, profile, brush).unwrap();
            }
            assert!(changed, "{brush:?} should work at default UI strength");
            assert_ne!(before.edits, terrain.record.edits);
        }
    }

    #[test]
    fn noise_is_seeded_and_erosion_tools_transport_height() {
        let mut a = Terrain::new(TerrainRecord::flat()).unwrap();
        let mut b = Terrain::new(TerrainRecord::flat()).unwrap();
        let profile = BrushSettings {
            radius: 7.,
            strength: 1.,
            ..Default::default()
        };
        let center = Vec3::ZERO;
        assert!(a
            .dab_with(center, profile, Brush::Noise { seed: 170 })
            .unwrap());
        assert!(b
            .dab_with(center, profile, Brush::Noise { seed: 170 })
            .unwrap());
        assert_eq!(a.record.edits, b.record.edits);
        let slope = [Brush::Erosion, Brush::Hydro].map(|brush| {
            let mut t = Terrain::new(TerrainRecord::flat()).unwrap();
            let peak = Vec3::new(0., 12., 0.);
            t.dab(peak, 2.0, 1.0, Brush::Flatten).unwrap();
            let before = t.grid_y(N / 2, N / 2);
            let valley = t.grid_y(N / 2 + 1, N / 2);
            assert!(t.dab_with(center, profile, brush).unwrap());
            assert!(t.grid_y(N / 2, N / 2) < before);
            assert!([
                (N / 2 + 1, N / 2),
                (N / 2 - 1, N / 2),
                (N / 2, N / 2 + 1),
                (N / 2, N / 2 - 1)
            ]
            .into_iter()
            .any(|(i, j)| t.grid_y(i, j) > valley));
            t.grid_y(N / 2, N / 2)
        });
        assert_ne!(slope[0], slope[1]);
    }

    #[test]
    fn serialized_edit_samples_are_bounded() {
        for input in [
            r#"{"edits":{"65535":{"offset_cm":8}}}"#,
            r#"{"edits":{"12":{"offset_cm":6401}}}"#,
        ] {
            let record = serde_json::from_str(input).unwrap();
            assert!(Terrain::new(record).is_err());
        }
    }

    #[test]
    fn terrain_is_repeatable_bounded_and_finite() {
        let a = terrain();
        assert_eq!(
            bytemuck::cast_slice::<Vertex, u8>(&a.vertices),
            bytemuck::cast_slice::<Vertex, u8>(&terrain().vertices)
        );
        assert!(a.vertices.len() <= 150_000);
        assert!(a
            .vertices
            .iter()
            .all(|v| (0.499..=1.001).contains(&Vec3::from(v.normal).length())));
        assert!(a.vertices.iter().any(|v| v.position[1] > 9.));
        assert!(height(0., 10.) < 0.);
        assert_eq!(stage().vertices.len(), 36);
    }
}
