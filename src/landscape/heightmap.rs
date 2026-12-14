//! Bounded heightmap decoding and lossless single-file export.
use anyhow::{bail, ensure, Context, Result};
use std::io::{BufReader, Read, Write};
use std::path::Path;

const MAX_SIDE: u32 = 4097;
const MAX_RAW_BYTES: u64 = MAX_SIDE as u64 * MAX_SIDE as u64 * 2;

#[derive(Debug)]
pub(crate) struct Heightmap {
    pub width: u32,
    pub height: u32,
    pub samples: Vec<u16>,
}

#[derive(serde::Deserialize)]
struct RawFormat {
    width: u32,
    height: u32,
    #[serde(alias = "bpp", alias = "bit_depth")]
    bbp: u8,
}

impl Heightmap {
    pub fn load(path: &Path) -> Result<Self> {
        let ext = extension(path);
        if ext == "png" {
            let file = std::fs::File::open(path)?;
            ensure!(
                file.metadata()?.len() <= MAX_RAW_BYTES * 2,
                "PNG file is too large"
            );
            let mut reader =
                image::ImageReader::with_format(BufReader::new(file), image::ImageFormat::Png);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(MAX_SIDE);
            limits.max_image_height = Some(MAX_SIDE);
            limits.max_alloc = Some(MAX_RAW_BYTES * 3);
            reader.limits(limits);
            let image = reader.decode().context("Could not decode heightmap PNG")?;
            let gray = match image {
                image::DynamicImage::ImageLuma16(gray) => gray,
                image::DynamicImage::ImageLuma8(gray) => image::ImageBuffer::from_vec(
                    gray.width(),
                    gray.height(),
                    gray.into_raw()
                        .into_iter()
                        .map(|s| u16::from(s) * 257)
                        .collect(),
                )
                .context("Invalid PNG dimensions")?,
                _ => bail!("Use a single-channel grayscale PNG"),
            };
            ensure!(
                gray.width() >= 2 && gray.height() >= 2,
                "Heightmaps need at least 2 x 2 samples"
            );
            return Ok(Self {
                width: gray.width(),
                height: gray.height(),
                samples: gray.into_raw(),
            });
        }
        let mut raw = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_RAW_BYTES + 1)
            .read_to_end(&mut raw)?;
        ensure!(
            raw.len() as u64 <= MAX_RAW_BYTES,
            "Heightmap file is too large"
        );
        let RawFormat { width, height, bbp } = match ext.as_str() {
            "raw" => {
                let mut sidecar = Vec::new();
                std::fs::File::open(path.with_extension("json"))
                    .context("RAW needs a matching JSON sidecar")?
                    .take(8193)
                    .read_to_end(&mut sidecar)?;
                ensure!(sidecar.len() <= 8192, "RAW sidecar is too large");
                serde_json::from_slice(&sidecar)
                    .context("Invalid RAW sidecar: supply width, height and bbp")?
            }
            "r8" | "r16" => {
                let bbp = if ext == "r8" { 8 } else { 16 };
                let count = raw.len() / usize::from(bbp / 8);
                let side = count.isqrt() as u32;
                RawFormat {
                    width: side,
                    height: side,
                    bbp,
                }
            }
            _ => bail!("Choose a PNG, R8, R16, or RAW heightmap"),
        };
        ensure!(
            (2..=MAX_SIDE).contains(&width) && (2..=MAX_SIDE).contains(&height),
            "Invalid heightmap dimensions"
        );
        ensure!(
            matches!(bbp, 8 | 16),
            "Heightmaps must use 8 or 16 bits per sample"
        );
        ensure!(raw.len() == (width * height) as usize * usize::from(bbp / 8),
            "File size does not match the dimensions. For rectangular raw data use .raw with a JSON sidecar.");
        let samples = if bbp == 8 {
            raw.into_iter().map(|s| u16::from(s) * 257).collect()
        } else {
            raw.chunks_exact(2)
                .map(|s| u16::from_le_bytes([s[0], s[1]]))
                .collect()
        };
        Ok(Self {
            width,
            height,
            samples,
        })
    }

    /// Stitch a complete rectangular set of tiles named `<name>_x0_y0.<ext>`.
    /// Each neighboring tile must repeat its shared edge, including corners.
    /// Axes increase with columns and rows; apply Flip Y to the assembled map.
    pub fn load_tiled(selected_tile: &Path) -> Result<Self> {
        use std::collections::BTreeMap;
        const MAX_TILES: usize = 1024;

        let (prefix, _, _) = tile_name(selected_tile)
            .context("Choose a tile named <name>_x0_y0.png (or .r8, .r16, .raw)")?;
        let ext = extension(selected_tile);
        ensure!(
            matches!(ext.as_str(), "png" | "r8" | "r16" | "raw"),
            "Choose a PNG, R8, R16, or RAW heightmap tile"
        );
        ensure!(selected_tile.is_file(), "The selected tile does not exist");
        let parent = selected_tile
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut tiles = BTreeMap::new();
        for entry in std::fs::read_dir(parent).context("Could not list heightmap tiles")? {
            let entry = entry?;
            let path = entry.path();
            if extension(&path) != ext {
                continue;
            }
            let Some((other_prefix, x, y)) = tile_name(&path) else {
                continue;
            };
            if prefix != other_prefix || !entry.file_type()?.is_file() {
                continue;
            }
            ensure!(
                tiles.insert((y, x), path).is_none(),
                "Duplicate tile coordinates x{x}, y{y}"
            );
            ensure!(
                tiles.len() <= MAX_TILES,
                "Too many heightmap tiles (max {MAX_TILES})"
            );
        }
        ensure!(!tiles.is_empty(), "No heightmap tiles found");
        let lo_x = tiles.keys().map(|(_, x)| *x).min().unwrap();
        let hi_x = tiles.keys().map(|(_, x)| *x).max().unwrap();
        let lo_y = tiles.keys().map(|(y, _)| *y).min().unwrap();
        let hi_y = tiles.keys().map(|(y, _)| *y).max().unwrap();
        let cols = i64::from(hi_x) - i64::from(lo_x) + 1;
        let rows = i64::from(hi_y) - i64::from(lo_y) + 1;
        ensure!(
            cols.checked_mul(rows) == Some(tiles.len() as i64),
            "Heightmap tiles must form a complete rectangle (x{lo_x}..{hi_x}, y{lo_y}..{hi_y})"
        );

        let mut assembled: Option<Self> = None;
        let mut tile_size = (0, 0);
        for ((y, x), path) in tiles {
            let tile = Self::load(&path)
                .with_context(|| format!("Could not load tile x{x}, y{y}: {}", path.display()))?;
            let map = match &mut assembled {
                Some(map) => map,
                place @ None => {
                    tile_size = (tile.width, tile.height);
                    let width = 1 + cols * i64::from(tile.width - 1);
                    let height = 1 + rows * i64::from(tile.height - 1);
                    ensure!(
                        width <= i64::from(MAX_SIDE) && height <= i64::from(MAX_SIDE),
                        "Stitched heightmap exceeds the {MAX_SIDE} x {MAX_SIDE} input limit"
                    );
                    place.insert(Self {
                        width: width as u32,
                        height: height as u32,
                        samples: vec![0; (width * height) as usize],
                    })
                }
            };
            ensure!(
                (tile.width, tile.height) == tile_size,
                "Tile x{x}, y{y} does not match the first tile's {} x {} resolution",
                tile_size.0,
                tile_size.1
            );
            let dx = (i64::from(x) - i64::from(lo_x)) as usize * (tile.width as usize - 1);
            let dy = (i64::from(y) - i64::from(lo_y)) as usize * (tile.height as usize - 1);
            let w = tile.width as usize;
            for (row, src) in tile.samples.chunks_exact(w).enumerate() {
                let i = (dy + row) * map.width as usize + dx;
                let dst = &mut map.samples[i..i + w];
                if row == 0 && y > lo_y {
                    ensure!(dst == src, "Tile x{x}, y{y} has a mismatched top seam");
                } else if x > lo_x {
                    ensure!(
                        dst[0] == src[0],
                        "Tile x{x}, y{y} has a mismatched left seam at row {row}"
                    );
                }
                dst.copy_from_slice(src);
            }
        }
        assembled.context("Could not assemble heightmap tiles")
    }

    #[cfg(test)]
    pub fn onto_grid(&self, side: usize, flip: bool, resample: bool) -> Result<Vec<u16>> {
        self.onto_dimensions([side; 2], flip, resample)
    }

    pub fn onto_dimensions(&self, [width, depth]: [usize; 2], flip: bool, resample: bool) -> Result<Vec<u16>> {
        ensure!((2..=MAX_SIDE as usize).contains(&width) && (2..=MAX_SIDE as usize).contains(&depth),
            "Invalid target Landscape grid");
        if self.width as usize == width && self.height as usize == depth {
            return Ok(if flip {
                self.samples.chunks_exact(width).rev().flatten().copied().collect()
            } else {
                self.samples.clone()
            });
        }
        ensure!(resample, "Heightmap dimensions do not match target grid {width} x {depth}");
        let at = |x: usize, y: usize| {
            let y = if flip {
                self.height as usize - 1 - y
            } else {
                y
            };
            f32::from(self.samples[y * self.width as usize + x])
        };
        let mut out = Vec::with_capacity(width * depth);
        for y in 0..depth {
            let sy = y as f32 * (self.height - 1) as f32 / (depth - 1) as f32;
            let j = sy.floor() as usize;
            let j1 = (j + 1).min(self.height as usize - 1);
            for x in 0..width {
                let sx = x as f32 * (self.width - 1) as f32 / (width - 1) as f32;
                let i = sx.floor() as usize;
                let i1 = (i + 1).min(self.width as usize - 1);
                let blend = |a: f32, b: f32, t: f32| a + (b - a) * t;
                let v = blend(
                    blend(at(i, j), at(i1, j), sx.fract()),
                    blend(at(i, j1), at(i1, j1), sx.fract()),
                    sy.fract(),
                );
                out.push(v.round() as u16);
            }
        }
        Ok(out)
    }
}

fn tile_name(path: &Path) -> Option<(&str, i32, i32)> {
    let stem = path.file_stem()?.to_str()?;
    let (prefix_and_x, y) = stem.rsplit_once("_y")?;
    let (prefix, x) = prefix_and_x.rsplit_once("_x")?;
    if prefix.is_empty() {
        return None;
    }
    Some((prefix, x.parse().ok()?, y.parse().ok()?))
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[cfg(test)]
pub(crate) fn export(path: &Path, side: usize, pixels: &[u16]) -> Result<()> {
    export_dimensions(path, [side; 2], pixels)
}

pub(crate) fn export_dimensions(path: &Path, [width, depth]: [usize; 2], pixels: &[u16]) -> Result<()> {
    use image::ImageEncoder;
    ensure!(
        (2..=MAX_SIDE as usize).contains(&width) && (2..=MAX_SIDE as usize).contains(&depth)
            && width * depth == pixels.len(), "Invalid export dimensions"
    );
    let ext = extension(path);
    ensure!(
        matches!(ext.as_str(), "r16" | "png"),
        "Export as .png or .r16"
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    if ext == "r16" {
        ensure!(width == depth, "Use 16-bit PNG for a rectangular Landscape; R16 does not encode dimensions.");
        let bytes: Vec<_> = pixels.iter().flat_map(|p| p.to_le_bytes()).collect();
        file.write_all(&bytes)?;
    } else {
        let bytes: Vec<_> = pixels.iter().flat_map(|p| p.to_ne_bytes()).collect();
        image::codecs::png::PngEncoder::new(&mut file).write_image(
            &bytes,
            width as u32,
            depth as u32,
            image::ExtendedColorType::L16,
        )?;
    }
    file.flush()?;
    file.persist_noclobber(path)
        .context("Could not save heightmap (existing files are not overwritten)")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiled_heightmaps_join_shared_samples_and_reject_bad_sets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let tile = |name: &str| dir.path().join(name);
        let top_left = tile("ridge_x-1_y3.r16");
        let top_right = tile("ridge_x0_y3.r16");
        let bottom_left = tile("ridge_x-1_y4.r16");
        let bottom_right = tile("ridge_x0_y4.r16");
        export(&top_left, 2, &[1, 2, 4, 5])?;
        export(&top_right, 2, &[2, 3, 5, 6])?;
        export(&bottom_left, 2, &[4, 5, 7, 8])?;
        assert!(Heightmap::load_tiled(&top_right)
            .unwrap_err()
            .to_string()
            .contains("complete rectangle"));
        export(&bottom_right, 2, &[5, 6, 8, 9])?;
        export(&tile("unrelated_x0_y0.r16"), 2, &[42; 4])?;
        let stitched = Heightmap::load_tiled(&top_right)?;
        assert_eq!((stitched.width, stitched.height), (3, 3));
        assert_eq!(stitched.samples, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(
            stitched.onto_grid(3, true, false)?,
            [7, 8, 9, 4, 5, 6, 1, 2, 3]
        );
        std::fs::write(
            &bottom_right,
            [99_u16, 6, 8, 9].map(u16::to_le_bytes).concat(),
        )?;
        assert!(Heightmap::load_tiled(&top_left)
            .unwrap_err()
            .to_string()
            .contains("mismatched top seam"));
        export(&tile("ridge_x00_y3.r16"), 2, &[2, 3, 5, 6])?;
        assert!(Heightmap::load_tiled(&top_left)
            .unwrap_err()
            .to_string()
            .contains("Duplicate tile"));
        Ok(())
    }

    #[test]
    fn round_trip_l16_r16_and_validate_raw() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let px = [1, 32767, 40001, 65531];
        for ext in ["png", "r16"] {
            let p = dir.path().join(format!("height.{ext}"));
            export(&p, 2, &px)?;
            assert!(export(&p, 2, &px).is_err());
            let map = Heightmap::load(&p)?;
            assert_eq!(map.onto_grid(2, false, false)?, px);
            assert_eq!(map.onto_grid(2, true, false)?, [40001, 65531, 1, 32767]);
            assert!(map.onto_grid(3, false, false).is_err());
            let resampled = map.onto_grid(3, false, true)?;
            assert_eq!([resampled[0], resampled[8]], [1, 65531]);
        }
        let p = dir.path().join("rectangle.raw");
        std::fs::write(&p, [0, 1, 2, 3, 4, 255])?;
        assert!(Heightmap::load(&p).is_err());
        std::fs::write(
            p.with_extension("json"),
            r#"{"width":3,"height":2,"bbp":8}"#,
        )?;
        let map = Heightmap::load(&p)?;
        assert_eq!((map.width, map.height, map.samples[5]), (3, 2, 65535));
        Ok(())
    }
}
