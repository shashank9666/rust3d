//! Opt-in room-contained static lighting. Bakes are derived level caches, not
//! part of project geometry. Probes add no render passes and sample no history.
#[path = "room_cube.rs"]
pub(crate) mod cube;
#[path = "room_gpu.rs"]
pub(crate) mod gpu;
#[path = "room_trace.rs"]
mod trace;

use anyhow::{ensure, Context, Result};
use glam::Vec3;
use std::{
    io::{Read, Write},
    path::Path,
};
pub(crate) use trace::{bake_configured, Light, MeshInput};
#[cfg(test)]
pub(crate) use trace::{bake_spatial, bake_spatial_comparison, bake_with_sky, local_comparison, sky_comparison};
#[cfg(test)]
pub(crate) use trace::bake;

pub(crate) const EDGE: u32 = 32;
pub(crate) const HIGH_EDGE: u32 = 64;
pub(crate) const MAX: usize = 4;
const MAGIC: &[u8; 8] = b"R3DRL001";
const SPATIAL_MAGIC: &[u8; 8] = b"R3DRL002";
const ORIGINS_MAGIC: &[u8; 8] = b"R3DRL003";
const VISIBILITY_MAGIC: &[u8; 8] = b"R3DRL004";
const REFLECTION_DEPTH_MAGIC: &[u8; 8] = b"R3DRL005";
const REFLECTION_FLAG_BYTES: usize = 4;
const REFLECTION_HIRES_MAGIC: &[u8; 8] = b"R3DRL006";
const RESOLUTION_BYTES: usize = 4;
// V7 retains all V6 fields, with a larger visibility slot. Mode 3
// still addresses the original 8³ grid, including in mixed cache files.
const FINE_MAGIC: &[u8; 8] = b"R3DRL007";
const LEGACY_EDGE: usize = 8;
const VIS_EDGE: usize = 16;
const VIS_HEIGHT: usize = 8;
const VIS_BYTES: usize = LEGACY_EDGE.pow(3);
const FINE_BYTES: usize = VIS_EDGE * VIS_HEIGHT * VIS_EDGE;
type VisibilityGrid = [[u32; 4]];
pub(crate) const DIFFUSE_SAMPLES: usize = 8;
pub(crate) type DiffuseGrid = [[[f32; 4]; 9]; DIFFUSE_SAMPLES];
const EMPTY_GRID: DiffuseGrid = [[[0.; 4]; 9]; DIFFUSE_SAMPLES];
const GRID_BYTES: usize = 4 + DIFFUSE_SAMPLES * 9 * 4 * 4;
const ORIGIN_BYTES: usize = DIFFUSE_SAMPLES * 4 * 4;
pub(crate) type SampleOrigins = [[f32; 4]; DIFFUSE_SAMPLES];
const EMPTY_ORIGINS: SampleOrigins = [[0.; 4]; DIFFUSE_SAMPLES];
const fn cube_bytes(edge: u32) -> usize {
    (4 * edge as usize * edge as usize - 1) / 3 * 6 * 8
}
pub(crate) const BYTES_PER_CUBE: usize = cube_bytes(EDGE);
const BASE_HEADER_BYTES: usize = (6 + 9 * 4) * 4;
const MAX_PROBE_BYTES: usize = BASE_HEADER_BYTES + cube_bytes(HIGH_EDGE);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub centre: Vec3,
    pub half: Vec3,
}

impl Bounds {
    fn valid(self) -> bool {
        self.centre.is_finite()
            && self.centre.abs().max_element() <= 1_000_000.
            && self.half.is_finite()
            && self.half.min_element() >= 0.025
            && self.half.max_element() <= 10_000.
    }

    pub(crate) fn min(self) -> Vec3 {
        self.centre - self.half
    }
    pub(crate) fn max(self) -> Vec3 {
        self.centre + self.half
    }
}

pub(crate) fn validate_bounds<'a>(bounds: impl IntoIterator<Item = &'a Bounds>) -> Result<()> {
    let bounds = bounds.into_iter().copied().collect::<Vec<_>>();
    ensure!(
        !bounds.is_empty() && bounds.len() <= MAX,
        "Enable Room Lighting on one to {MAX} visible, static Bounds Volumes"
    );
    for (i, a) in bounds.iter().copied().enumerate() {
        ensure!(a.valid(), "Invalid room {i} centre or extent");
        for b in bounds.iter().copied().take(i) {
            ensure!(
                (a.max() + 0.002).cmple(b.min()).any() || (b.max() + 0.002).cmple(a.min()).any(),
                "Room volumes touch or overlap. Leave a small gap within the shared wall."
            );
        }
    }
    Ok(())
}

pub(crate) struct Probe {
    pub bounds: Bounds,
    pub sh: [[f32; 4]; 9],
    pub spatial: Option<Box<DiffuseGrid>>,
    pub sample_origins: Option<SampleOrigins>,
    pub visibility: Option<Box<VisibilityGrid>>,
    /// Level-zero alpha stores normalized first-hit distance (1 = no hit).
    /// The RGB samples and all roughness mip levels retain their meaning.
    pub reflection_depth: bool,
    pub mips: Vec<(u32, Vec<u16>)>,
}

impl Probe {
    fn spatial_mode(&self) -> u32 {
        match &self.visibility {
            Some(grid) if grid.len() == FINE_BYTES / 16 => 4,
            Some(_) => 3,
            None if self.sample_origins.is_some() => 2,
            None => u32::from(self.spatial.is_some()),
        }
    }

    pub(crate) fn edge(&self) -> u32 {
        self.mips.first().map_or(0, |(edge, _)| *edge)
    }
}

pub(crate) struct ProbeSet {
    pub probes: Vec<Probe>,
}

impl ProbeSet {
    fn validate(&self) -> Result<()> {
        validate_bounds(self.probes.iter().map(|p| &p.bounds))?;
        ensure!(
            self.probes.iter().all(|p| {
                let base_edge = p.edge();
                (base_edge == EDGE || base_edge == HIGH_EDGE) && p.sh
                .iter()
                .flatten()
                .all(|x| x.is_finite() && x.abs() <= 300_000.)
                && p.spatial.as_ref().is_none_or(|grid| grid.iter().flatten().flatten()
                    .all(|x| x.is_finite() && x.abs() <= 300_000.))
                && p.sample_origins.as_ref().is_none_or(|origins| p.spatial.is_some()
                    && origins.iter().all(|o| {
                        let v = Vec3::new(o[0], o[1], o[2]);
                        v.cmpge(p.bounds.min()).all() && v.cmple(p.bounds.max()).all()
                            && (o[3] == 0. || o[3] == 1.)
                    }))
                && p.visibility.as_ref().is_none_or(|grid| p.sample_origins.is_some()
                    && (grid.len() == VIS_BYTES / 16 || grid.len() == FINE_BYTES / 16))
                && (!p.reflection_depth || p.mips.first().is_some_and(|(_, rgba)|
                    rgba.chunks_exact(4).all(|v| v[3] > 0 && v[3] <= 0x3c00)))
                && p.mips.len() == (base_edge.ilog2() + 1) as usize
                && p.mips
                    .iter()
                    .enumerate()
                    .all(|(m, (edge, data))| *edge == base_edge >> m
                        && data.len() == (*edge as usize).pow(2) * 6 * 4
                        && data.iter().all(|&x| x <= 0x7bff)) }),
            "Invalid room lighting cache data"
        );
        Ok(())
    }

    pub(crate) fn save(&self, path: &Path, key: u64) -> Result<()> {
        self.validate()?;
        let fine = self.probes.iter().any(|p| p.spatial_mode() == 4);
        let vis_bytes = if fine { FINE_BYTES } else { VIS_BYTES };
        let has_hires = fine || self.probes.iter().any(|p| p.edge() == HIGH_EDGE);
        let has_depth = has_hires || self.probes.iter().any(|p| p.reflection_depth);
        // Version five contains the previous optional slots plus a per-room
        // depth flag. Versions one through four are written as before.
        let has_spatial = has_depth || self.probes.iter().any(|p| p.spatial.is_some());
        let has_origins = has_depth || self.probes.iter().any(|p| p.sample_origins.is_some());
        let has_visibility = has_depth || self.probes.iter().any(|p| p.visibility.is_some());
        let header_bytes = BASE_HEADER_BYTES + if has_spatial { GRID_BYTES } else { 0 }
            + if has_origins { ORIGIN_BYTES } else { 0 }
            + if has_visibility { vis_bytes } else { 0 }
            + if has_depth { REFLECTION_FLAG_BYTES } else { 0 }
            + if has_hires { RESOLUTION_BYTES } else { 0 };
        let mut bytes = Vec::with_capacity(24 + self.probes.iter()
            .map(|p| header_bytes + cube_bytes(p.edge())).sum::<usize>());
        bytes.extend_from_slice(if fine { FINE_MAGIC } else if has_hires { REFLECTION_HIRES_MAGIC } else if has_depth { REFLECTION_DEPTH_MAGIC } else if has_visibility { VISIBILITY_MAGIC } else if has_origins { ORIGINS_MAGIC } else if has_spatial { SPATIAL_MAGIC } else { MAGIC });
        bytes.extend_from_slice(&key.to_le_bytes());
        bytes.extend_from_slice(&(self.probes.len() as u32).to_le_bytes());
        for p in &self.probes {
            for x in p
                .bounds
                .centre
                .to_array()
                .into_iter()
                .chain(p.bounds.half.to_array())
                .chain(p.sh.into_iter().flatten())
            {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
            if has_spatial {
                let mode = p.spatial_mode();
                bytes.extend_from_slice(&mode.to_le_bytes());
                for &f in p.spatial.as_deref().unwrap_or(&EMPTY_GRID).iter().flatten().flatten() {
                    bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
            if has_origins {
                for &f in p.sample_origins.as_ref().unwrap_or(&EMPTY_ORIGINS).iter().flatten() {
                    bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
            if has_visibility {
                let slot_end = bytes.len() + vis_bytes;
                for &word in p.visibility.as_deref().unwrap_or(&[]).iter().flatten() {
                    bytes.extend_from_slice(&word.to_le_bytes());
                }
                bytes.resize(slot_end, 0);
            }
            if has_depth { bytes.extend_from_slice(&u32::from(p.reflection_depth).to_le_bytes()); }
            if has_hires { bytes.extend_from_slice(&p.edge().to_le_bytes()); }
            for (_, data) in &p.mips {
                for &x in data {
                    bytes.extend_from_slice(&x.to_le_bytes());
                }
            }
        }
        bytes.extend_from_slice(&crc32fast::hash(&bytes).to_le_bytes());
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().context("Missing cache parent")?)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(path)
            .context("Replace disposable room-lighting cache")?;
        Ok(())
    }

    pub(crate) fn load(path: &Path, key: u64) -> Result<Option<Self>> {
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        ensure!(
            metadata.file_type().is_file(),
            "Room lighting cache is not a regular file"
        );
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take((25 + MAX * (MAX_PROBE_BYTES + GRID_BYTES + ORIGIN_BYTES + FINE_BYTES + REFLECTION_FLAG_BYTES + RESOLUTION_BYTES)) as u64)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() >= 24 && [MAGIC, SPATIAL_MAGIC, ORIGINS_MAGIC, VISIBILITY_MAGIC, REFLECTION_DEPTH_MAGIC, REFLECTION_HIRES_MAGIC, FINE_MAGIC].iter().any(|m| &bytes[..8] == *m),
            "Unsupported room lighting cache"
        );
        let read_u32 = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let count = read_u32(16) as usize;
        let fine = &bytes[..8] == FINE_MAGIC;
        let vis_bytes = if fine { FINE_BYTES } else { VIS_BYTES };
        let has_hires = fine || &bytes[..8] == REFLECTION_HIRES_MAGIC;
        let has_depth = has_hires || &bytes[..8] == REFLECTION_DEPTH_MAGIC;
        let has_visibility = has_depth || &bytes[..8] == VISIBILITY_MAGIC;
        let has_origins = has_visibility || &bytes[..8] == ORIGINS_MAGIC;
        let has_spatial = has_origins || &bytes[..8] == SPATIAL_MAGIC;
        let header_bytes = BASE_HEADER_BYTES + if has_spatial { GRID_BYTES } else { 0 }
            + if has_origins { ORIGIN_BYTES } else { 0 }
            + if has_visibility { vis_bytes } else { 0 }
            + if has_depth { REFLECTION_FLAG_BYTES } else { 0 }
            + if has_hires { RESOLUTION_BYTES } else { 0 };
        ensure!((1..=MAX).contains(&count), "Wrong room lighting probe count");
        let min_bytes = 24 + count * (header_bytes + cube_bytes(EDGE));
        let max_bytes = 24 + count * (header_bytes + cube_bytes(if has_hires { HIGH_EDGE } else { EDGE }));
        ensure!((min_bytes..=max_bytes).contains(&bytes.len()), "Wrong room lighting cache size");
        let end = bytes.len() - 4;
        ensure!(
            read_u32(end) == crc32fast::hash(&bytes[..end]),
            "Damaged room lighting cache"
        );
        ensure!(
            u64::from_le_bytes(bytes[8..16].try_into()?) == key,
            "Scene changed since room lighting was baked"
        );
        let mut offset = 20;
        let mut probes = Vec::with_capacity(count);
        for _ in 0..count {
            ensure!(offset + header_bytes <= end, "Truncated room lighting probe header");
            let (bounds, sh) = {
                let mut f = || {
                    let v = f32::from_bits(read_u32(offset));
                    offset += 4;
                    v
                };
                (
                    Bounds {
                        centre: Vec3::new(f(), f(), f()),
                        half: Vec3::new(f(), f(), f()),
                    },
                    std::array::from_fn(|_| std::array::from_fn(|_| f())),
                )
            };
            let (spatial, mode) = if has_spatial {
                let mode = read_u32(offset);
                ensure!(mode <= if fine { 4 } else if has_visibility { 3 } else if has_origins { 2 } else { 1 }, "Invalid spatial room cache flag");
                offset += 4;
                let grid = (mode > 0).then(|| Box::new(std::array::from_fn(|i|
                    std::array::from_fn(|j| std::array::from_fn(|k| {
                        f32::from_bits(read_u32(offset + (i * 9 * 4 + j * 4 + k) * 4))
                    }))
                )));
                offset += GRID_BYTES - 4;
                (grid, mode)
            } else { (None, 0) };
            let sample_origins = if has_origins {
                let origins = (mode >= 2).then(|| std::array::from_fn(|i| std::array::from_fn(|j| {
                    f32::from_bits(read_u32(offset + (i * 4 + j) * 4))
                })));
                offset += ORIGIN_BYTES;
                origins
            } else { None };
            let visibility = if has_visibility {
                let grid = (mode >= 3).then(|| {
                    let size = if mode == 4 { FINE_BYTES } else { VIS_BYTES };
                    (0..size / 16).map(|i| std::array::from_fn(|j|
                        read_u32(offset + (i * 4 + j) * 4))).collect::<Box<VisibilityGrid>>()
                });
                offset += vis_bytes;
                grid
            } else { None };
            let reflection_depth = if has_depth {
                let mode = read_u32(offset);
                ensure!(mode <= 1, "Invalid room reflection depth flag");
                offset += REFLECTION_FLAG_BYTES;
                mode == 1
            } else { false };
            let base_edge = if has_hires {
                let value = read_u32(offset);
                offset += RESOLUTION_BYTES;
                ensure!(value == EDGE || value == HIGH_EDGE, "Invalid reflection capture resolution");
                value
            } else { EDGE };
            ensure!(offset + cube_bytes(base_edge) <= end, "Truncated reflection capture");
            let mips = (0..=base_edge.ilog2())
                .map(|m| {
                    let edge = base_edge >> m;
                    let n = (edge as usize).pow(2) * 6 * 8;
                    let data = bytes[offset..offset + n]
                        .chunks_exact(2)
                        .map(|x| u16::from_le_bytes([x[0], x[1]]))
                        .collect();
                    offset += n;
                    (edge, data)
                })
                .collect();
            probes.push(Probe { bounds, sh, spatial, sample_origins, visibility, reflection_depth, mips });
        }
        ensure!(offset == end, "Unexpected trailing room lighting data");
        let result = Self { probes };
        result.validate()?;
        Ok(Some(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_cache_exact_round_trip_rejects_overlap_stale_and_damage() -> Result<()> {
        let bounds = Bounds {
            centre: Vec3::ZERO,
            half: Vec3::ONE,
        };
        let second = Bounds {
            centre: Vec3::X * 2.1,
            ..bounds
        };
        assert!(validate_bounds([&bounds, &bounds]).is_err());
        assert!(validate_bounds([&bounds, &second]).is_ok());
        let raw = cube::Cube::capture(EDGE, |n| (n + 1.) * 0.25);
        let set = ProbeSet {
            probes: vec![Probe {
                bounds,
                sh: raw.diffuse(),
                spatial: None,
                sample_origins: None,
                visibility: None,
                reflection_depth: false,
                mips: raw.mips(),
            }],
        };
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("derived.re5cache");
        assert!(ProbeSet::load(&file, 7)?.is_none());
        set.save(&file, 7)?;
        assert_eq!(std::fs::metadata(&file)?.len() as usize, 24 + BASE_HEADER_BYTES + BYTES_PER_CUBE);
        let loaded = ProbeSet::load(&file, 7)?.context("cache not loaded")?;
        assert_eq!(loaded.probes[0].sh, set.probes[0].sh);
        assert_eq!(loaded.probes[0].mips, set.probes[0].mips);
        assert!(ProbeSet::load(&file, 8).is_err());
        let mut bad = std::fs::read(&file)?;
        bad[41] ^= 0x40;
        std::fs::write(&file, bad)?;
        assert!(ProbeSet::load(&file, 7).is_err());
        Ok(())
    }
}

#[cfg(test)]
#[path = "room_light_test.rs"]
mod room_tests;

#[test]
fn depth_room_cache_preserves_mixed_legacy_and_depth_flags() -> Result<()> {
    let cube=cube::Cube::capture(EDGE, |_| Vec3::splat(0.25));
    let mut depth=cube.mips();
    depth[0].1[3]=cube::to_f16(0.4);
    let mk=|centre,reflection_depth,mips| Probe {
        bounds:Bounds{centre,half:Vec3::ONE},sh:cube.diffuse(),
        spatial:None,sample_origins:None,visibility:None,reflection_depth,mips,
    };
    let mut set=ProbeSet{probes:vec![
        mk(Vec3::ZERO,false,cube.mips()),
        mk(Vec3::X*2.1,true,depth),
    ]};
    let dir=tempfile::tempdir()?;
    let file=dir.path().join("mixed.re5cache");
    set.save(&file,19)?;
    assert_eq!(&std::fs::read(&file)?[..8],REFLECTION_DEPTH_MAGIC);
    let re=ProbeSet::load(&file,19)?.unwrap();
    assert!(!re.probes[0].reflection_depth && re.probes[1].reflection_depth);
    assert_eq!(re.probes[0].mips,set.probes[0].mips);
    assert_eq!(re.probes[1].mips,set.probes[1].mips);
    set.probes[1].mips[0].1[3]=0x4000; // depth must not exceed one
    assert!(set.save(&file,19).is_err());
    assert!(ProbeSet::load(&file,19)?.unwrap().probes[1].reflection_depth);
    Ok(())
}

#[test]
fn room_cache_v6_mixed_resolution_and_malformed_edge() -> Result<()> {
    let make = |edge, centre| {
        let raw = cube::Cube::capture(edge, |_| Vec3::splat(0.25));
        Probe { bounds:Bounds{centre,half:Vec3::ONE},sh:raw.diffuse(),
            spatial:None,sample_origins:None,visibility:None, reflection_depth:edge==HIGH_EDGE,
            mips:raw.mips() }
    };
    let set=ProbeSet{probes:vec![make(EDGE,Vec3::ZERO),make(HIGH_EDGE,Vec3::X*2.1)]};
    let dir=tempfile::tempdir()?;
    let file=dir.path().join("mixed-resolution.re5cache");
    set.save(&file,23)?;
    let original=std::fs::read(&file)?;
    assert_eq!(&original[..8],REFLECTION_HIRES_MAGIC);
    let read=ProbeSet::load(&file,23)?.unwrap();
    assert_eq!(read.probes[0].edge(),EDGE);
    assert_eq!(read.probes[1].edge(),HIGH_EDGE);
    for (a,b) in read.probes.iter().zip(&set.probes) { assert_eq!(a.mips,b.mips); }
    let mut malformed=original;
    let offset=20+BASE_HEADER_BYTES+GRID_BYTES+ORIGIN_BYTES+VIS_BYTES+REFLECTION_FLAG_BYTES;
    malformed[offset..offset+4].copy_from_slice(&128u32.to_le_bytes());
    let end=malformed.len()-4;
    let crc=crc32fast::hash(&malformed[..end]);
    malformed[end..].copy_from_slice(&crc.to_le_bytes());
    std::fs::write(&file,malformed)?;
    assert!(ProbeSet::load(&file,23).is_err(),"unsupported resolution must not be used for allocation");
    Ok(())
}
