//! Original first-pass bake: one fixed-resolution directional occlusion atlas.
//! No UV channel, indirect-light transport, or GPU ray tracing is required.
use anyhow::{ensure, Context as _, Result};
use glam::{Mat4, Vec3};
use std::path::Path;

pub(crate) const CACHE_NAME: &str = "directional-shadows.re5cache";
const CACHE_MAGIC: &[u8; 8] = b"RE5DS001";
const CACHE_HEADER: usize = 8 + 8 + 16 * 4;
const CACHE_BYTES: usize = CACHE_HEADER + 8 + 4 * SIZE as usize * SIZE as usize;

/// Stable little-endian FNV-1a for cache identity and accidental corruption detection.
/// It isn't a cryptographic digest; the on-disk cache is disposable derived data.
pub(crate) struct Fingerprint(u64);

impl Fingerprint {
    pub(crate) fn new() -> Self {
        Self(0xcbf29ce484222325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }

    pub(crate) fn integer(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    pub(crate) fn float(&mut self, value: f32) {
        self.bytes(&value.to_bits().to_le_bytes());
    }

    pub(crate) fn finish(self) -> u64 {
        self.0
    }
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Fingerprint::new();
    hash.bytes(bytes);
    hash.finish()
}

impl Shadow {
    pub(crate) fn save_cache(&self, path: &Path, scene_key: u64) -> Result<()> {
        use std::io::Write as _;
        ensure!(
            self.matrix.is_finite()
                && self.depth.len() == SIZE as usize * SIZE as usize
                && self.depth.iter().all(|z| (0.0..=1.0).contains(z)),
            "Invalid shadow data"
        );
        let mut data = Vec::with_capacity(CACHE_BYTES);
        data.extend_from_slice(CACHE_MAGIC);
        data.extend_from_slice(&scene_key.to_le_bytes());
        for value in self
            .matrix
            .to_cols_array()
            .into_iter()
            .chain(self.depth.iter().copied())
        {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&checksum(&data).to_le_bytes());

        let mut temp =
            tempfile::NamedTempFile::new_in(path.parent().context("Cache has no parent folder")?)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        temp.persist(path)
            .context("Replace directional shadow cache")?;
        Ok(())
    }

    pub(crate) fn load_cache(
        path: &Path,
        scene_key: u64,
        light_slot: usize,
    ) -> Result<Option<Self>> {
        use std::io::Read as _;
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            file.metadata()?.is_file(),
            "Shadow cache is not a regular file"
        );
        let mut data = Vec::with_capacity(CACHE_BYTES);
        file.take((CACHE_BYTES + 1) as u64).read_to_end(&mut data)?;
        ensure!(data.len() == CACHE_BYTES, "Wrong shadow cache size");
        ensure!(
            &data[..8] == CACHE_MAGIC,
            "Unsupported shadow cache version"
        );
        let (payload, trailer) = data.split_at(CACHE_BYTES - 8);
        ensure!(
            checksum(payload) == u64::from_le_bytes(trailer.try_into()?),
            "Damaged shadow cache"
        );
        ensure!(
            u64::from_le_bytes(data[8..16].try_into()?) == scene_key,
            "Scene changed since the last bake"
        );
        let floats = |bytes: &[u8]| {
            bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect::<Vec<_>>()
        };
        let cols: [f32; 16] = floats(&data[16..CACHE_HEADER])
            .try_into()
            .map_err(|_| anyhow::anyhow!("Wrong shadow matrix size"))?;
        let matrix = Mat4::from_cols_array(&cols);
        let depth = floats(&payload[CACHE_HEADER..]);
        ensure!(
            matrix.is_finite() && depth.iter().all(|z| (0.0..=1.0).contains(z)),
            "Invalid shadow cache data"
        );
        Ok(Some(Self {
            matrix,
            depth,
            light_slot,
        }))
    }
}

pub const SIZE: u32 = 512;
pub(crate) const MAX_TRIANGLES: usize = 650_000;
const MAX_RASTER_WORK: usize = 26_000_000;

#[derive(Debug)]
pub(crate) struct Shadow {
    pub matrix: Mat4,
    pub depth: Vec<f32>,
    pub light_slot: usize,
}

pub(crate) fn bake(triangles: &[[Vec3; 3]], forward: Vec3, light_slot: usize) -> Result<Shadow> {
    ensure!(!triangles.is_empty(), "No eligible static mesh geometry");
    ensure!(
        triangles.len() <= MAX_TRIANGLES,
        "Bake limit: {MAX_TRIANGLES} triangles"
    );
    let forward = forward.normalize_or_zero();
    ensure!(
        forward != Vec3::ZERO && forward.is_finite(),
        "Invalid light direction"
    );
    let up = if forward.y.abs() > 0.98 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(up).normalize();
    let up = right.cross(forward);
    let light_basis = Mat4::from_cols(
        right.extend(0.),
        up.extend(0.),
        forward.extend(0.),
        glam::Vec4::W,
    )
    .transpose();
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    for vertex in triangles.iter().flatten() {
        let p = light_basis.transform_point3(*vertex);
        ensure!(p.is_finite(), "Invalid mesh coordinates");
        low = low.min(p);
        high = high.max(p);
    }
    let span = (high - low).max(Vec3::splat(0.02));
    low -= span * 0.015;
    let span = span * 1.03;
    let matrix = Mat4::from_scale(span.recip()) * Mat4::from_translation(-low) * light_basis;
    let size = SIZE as usize;
    let mut depth = vec![1f32; size * size];
    let mut work = 0usize;
    for points in triangles {
        let [a, b, c] =
            points.map(|v| matrix.transform_point3(v) * Vec3::new(SIZE as f32, SIZE as f32, 1.));
        let edge =
            |a: Vec3, b: Vec3, p: Vec3| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        let area = edge(a, b, c);
        if area.abs() < 1.0e-6 {
            continue;
        }
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        let x0 = (lo.x.floor() as usize).min(size - 1);
        let y0 = (lo.y.floor() as usize).min(size - 1);
        let x1 = (hi.x.ceil() as usize).min(size - 1);
        let y1 = (hi.y.ceil() as usize).min(size - 1);
        work += (x1 - x0 + 1) * (y1 - y0 + 1);
        ensure!(
            work <= MAX_RASTER_WORK,
            "Bake is too dense; isolate a smaller set"
        );
        let inv = area.recip();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, 0.);
                let v = edge(c, a, p) * inv;
                let w = edge(a, b, p) * inv;
                let u = 1. - v - w;
                if u >= -1.0e-5_f32 && v >= -1.0e-5_f32 && w >= -1.0e-5_f32 {
                    let z = u * a.z + v * b.z + w * c.z;
                    let slot = &mut depth[y * size + x];
                    *slot = slot.min(z.clamp(0., 1.));
                }
            }
        }
    }
    Ok(Shadow {
        matrix,
        depth,
        light_slot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_opaque_surface_wins_on_both_windings() -> Result<()> {
        let triangle = [
            Vec3::new(-2., 0., -2.),
            Vec3::new(2., 0., -2.),
            Vec3::new(0., 0., 2.),
        ];
        let mut blocker = triangle.map(|p| p * 0.25 + Vec3::Y);
        blocker.swap(0, 1);
        let atlas = bake(&[triangle, blocker], -Vec3::Y, 0)?;
        let sample = |p| {
            let p = atlas.matrix.transform_point3(p);
            let depth = atlas.depth
                [(p.y * SIZE as f32) as usize * SIZE as usize + (p.x * SIZE as f32) as usize];
            (p.z, depth)
        };
        let (ground, shadow) = sample(Vec3::ZERO);
        assert!(ground - shadow > 0.5);
        let (ground, lit) = sample(Vec3::new(0., 0., 1.));
        assert!((ground - lit).abs() < 1.0e-4_f32);
        assert!(bake(&[], Vec3::Y, 0).is_err());
        Ok(())
    }
}
