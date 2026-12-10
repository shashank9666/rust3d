//! Named, bounded, 8-bit landscape material weights.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufReader, Read, Write},
    path::Path,
};

const MAX_LAYERS: usize = 8;
// Hex-encoded project payload stays below 4 MiB, leaving room for scene data.
const MAX_TOTAL_SAMPLES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WeightLayer {
    pub name: String,
    pub color: [u8; 3],
    #[serde(with = "compact_samples")]
    pub samples: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct WeightLayers(Vec<WeightLayer>);

impl WeightLayers {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn layers(&self) -> &[WeightLayer] {
        &self.0
    }

    pub fn validate(&self, width: usize, height: usize) -> Result<()> {
        let count = sample_count(width, height)?;
        ensure!(
            self.0.len() <= MAX_LAYERS,
            "Too many landscape target layers"
        );
        ensure!(
            count * self.0.len() <= MAX_TOTAL_SAMPLES,
            "The landscape weightmaps exceed the project size limit"
        );
        for (i, layer) in self.0.iter().enumerate() {
            ensure!(
                valid_name(&layer.name),
                "Invalid landscape target layer name"
            );
            ensure!(
                layer.samples.len() == count,
                "Weightmap dimensions do not match the landscape"
            );
            ensure!(
                !self.0[..i]
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&layer.name)),
                "Duplicate landscape target layer name"
            );
        }
        Ok(())
    }

    pub fn set_layer(
        &mut self,
        name: &str,
        color: [u8; 3],
        samples: Vec<u8>,
        width: usize,
        height: usize,
    ) -> Result<()> {
        let count = sample_count(width, height)?;
        let name = name.trim();
        ensure!(
            valid_name(name),
            "Use a layer name of 1–64 characters without control characters"
        );
        ensure!(
            samples.len() == count,
            "Weightmap dimensions do not match the landscape"
        );
        let existing = self
            .0
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name));
        let total = self.0.len() + usize::from(existing.is_none());
        ensure!(
            total <= MAX_LAYERS,
            "A landscape supports up to {MAX_LAYERS} target layers"
        );
        ensure!(
            total * count <= MAX_TOTAL_SAMPLES,
            "The landscape weightmaps exceed the project size limit"
        );
        let layer = WeightLayer {
            name: name.to_owned(),
            color,
            samples,
        };
        if let Some(index) = existing {
            self.0[index] = layer;
        } else {
            self.0.push(layer);
        }
        Ok(())
    }

    pub fn rename_layer(&mut self, old: &str, new: &str, color: [u8; 3]) -> Result<()> {
        let new = new.trim();
        ensure!(
            valid_name(new),
            "Use a layer name of 1–64 characters without control characters"
        );
        let i = self
            .0
            .iter()
            .position(|layer| layer.name == old)
            .context("Select a target layer first")?;
        ensure!(
            !self
                .0
                .iter()
                .enumerate()
                .any(|(j, l)| j != i && l.name.eq_ignore_ascii_case(new)),
            "A target layer with this name already exists"
        );
        self.0[i].name = new.to_owned();
        self.0[i].color = color;
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let Some(index) = self.0.iter().position(|p| p.name == name) else {
            return false;
        };
        self.0.remove(index);
        true
    }

    /// Uncovered vertices retain the base material. When several layers overlap
    /// above full coverage, normalize their weights so the blend does not clip.
    pub fn color_at(&self, index: usize, base: [f32; 3]) -> [f32; 3] {
        let mut sum = 0_u32;
        let mut mix = [0_f32; 3];
        for layer in &self.0 {
            let w = u32::from(layer.samples.get(index).copied().unwrap_or_default());
            sum += w;
            for (result, c) in mix.iter_mut().zip(layer.color) {
                *result += f32::from(c) * w as f32 / 255.;
            }
        }
        if sum == 0 {
            return base;
        }
        let base_weight = 255_u32.saturating_sub(sum) as f32;
        let total = sum.max(255) as f32;
        std::array::from_fn(|i| (mix[i] + base[i] * base_weight) / total)
    }

    pub fn paint_sample(&mut self, name: &str, index: usize, delta: f32) -> bool {
        if !delta.is_finite() {
            return false;
        }
        let Some(sample) = self
            .0
            .iter_mut()
            .find(|p| p.name == name)
            .and_then(|p| p.samples.get_mut(index))
        else {
            return false;
        };
        let updated = (f32::from(*sample) + 255. * delta).clamp(0., 255.).round() as u8;
        let changed = updated != *sample;
        *sample = updated;
        changed
    }
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

fn sample_count(width: usize, height: usize) -> Result<usize> {
    ensure!(
        width >= 2 && height >= 2,
        "Weightmaps need at least 2 by 2 samples"
    );
    width
        .checked_mul(height)
        .filter(|&n| n <= MAX_TOTAL_SAMPLES)
        .context("Weightmap dimensions exceed the project size limit")
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn flip_rows(samples: &mut [u8], width: usize, height: usize) {
    for y in 0..height / 2 {
        let top = y * width;
        let bottom = (height - y - 1) * width;
        let (first, second) = samples.split_at_mut(bottom);
        first[top..top + width].swap_with_slice(&mut second[..width]);
    }
}

/// PNG dimensions must exactly match the current vertex grid; R8/RAW are
/// interpreted using that grid because those files have no dimensions.
pub(crate) fn load(path: &Path, width: usize, height: usize, flip_y: bool) -> Result<Vec<u8>> {
    let count = sample_count(width, height)?;
    let file = std::fs::File::open(path).context("Could not open weightmap")?;
    let mut samples = match extension(path).as_str() {
        "png" => {
            ensure!(
                file.metadata()?.len() <= 16 * 1024 * 1024,
                "Weightmap PNG is too large"
            );
            let mut reader =
                image::ImageReader::with_format(BufReader::new(file), image::ImageFormat::Png);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4097);
            limits.max_image_height = Some(4097);
            limits.max_alloc = Some(16 * 1024 * 1024);
            reader.limits(limits);
            let decoded = reader.decode().context("Could not decode weightmap PNG")?;
            ensure!(
                decoded.width() as usize == width && decoded.height() as usize == height,
                "Weightmap is {} × {}; the landscape requires {width} × {height}",
                decoded.width(),
                decoded.height()
            );
            match decoded {
                image::DynamicImage::ImageLuma8(gray) => gray.into_raw(),
                image::DynamicImage::ImageLuma16(gray) => gray
                    .into_raw()
                    .into_iter()
                    .map(|v| ((u32::from(v) + 128) / 257) as u8)
                    .collect(),
                _ => bail!("Use a single-channel grayscale PNG for a material weightmap"),
            }
        }
        "r8" | "raw" => {
            let mut samples = Vec::with_capacity(count);
            file.take(count as u64 + 1).read_to_end(&mut samples)?;
            ensure!(
                samples.len() == count,
                "Weightmap file size does not match the landscape; expected {count} bytes for {width} × {height}"
            );
            samples
        }
        _ => bail!("Choose a grayscale PNG, R8, or 8-bit RAW weightmap"),
    };
    if flip_y {
        flip_rows(&mut samples, width, height);
    }
    Ok(samples)
}

pub(crate) fn export(
    path: &Path,
    width: usize,
    height: usize,
    samples: &[u8],
    flip_y: bool,
) -> Result<()> {
    use image::ImageEncoder;
    ensure!(
        sample_count(width, height)? == samples.len(),
        "Weightmap dimensions do not match the landscape"
    );
    let ext = extension(path);
    ensure!(
        matches!(ext.as_str(), "png" | "r8" | "raw"),
        "Export a weightmap as .png, .r8 or .raw"
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut corrected = Vec::new();
    let pixels = if flip_y {
        corrected.extend_from_slice(samples);
        flip_rows(&mut corrected, width, height);
        &corrected
    } else {
        samples
    };
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    if ext == "png" {
        image::codecs::png::PngEncoder::new(&mut file).write_image(
            pixels,
            width as u32,
            height as u32,
            image::ExtendedColorType::L8,
        )?;
    } else {
        file.write_all(pixels)?;
    }
    file.flush()?;
    file.persist_noclobber(path)
        .context("Could not save weightmap (existing files are not overwritten)")?;
    Ok(())
}

mod compact_samples {
    use super::MAX_TOTAL_SAMPLES;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(samples: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let mut text = String::with_capacity(samples.len() * 2);
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for &sample in samples {
            text.push(char::from(HEX[usize::from(sample >> 4)]));
            text.push(char::from(HEX[usize::from(sample & 15)]));
        }
        s.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        use serde::de::Error;
        let text = String::deserialize(d)?;
        if text.len() > MAX_TOTAL_SAMPLES * 2 || text.len() % 2 != 0 {
            return Err(D::Error::custom("invalid landscape weightmap length"));
        }
        let digit = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        text.as_bytes()
            .chunks_exact(2)
            .map(|pair| match (digit(pair[0]), digit(pair[1])) {
                (Some(a), Some(b)) => Ok(a * 16 + b),
                _ => Err(D::Error::custom("invalid landscape weightmap sample")),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blends_weights_preserves_base_and_round_trips_manifest() -> Result<()> {
        let mut layers = WeightLayers::default();
        assert!(layers.is_empty());
        layers.set_layer("Grass", [0, 255, 0], vec![0, 255, 128, 255], 2, 2)?;
        layers.set_layer("Rock", [255, 0, 0], vec![0, 0, 0, 255], 2, 2)?;
        assert_eq!(layers.color_at(0, [0., 0., 1.]), [0., 0., 1.]);
        assert_eq!(layers.color_at(1, [0., 0., 1.]), [0., 1., 0.]);
        assert_eq!(
            layers.color_at(2, [0., 0., 1.]),
            [0., 128. / 255., 127. / 255.]
        );
        assert_eq!(layers.color_at(3, [0., 0., 1.]), [0.5, 0.5, 0.]);
        assert!(layers.paint_sample("Grass", 0, 0.5));
        assert!(!layers.paint_sample("Grass", 0, f32::NAN));
        assert!(layers.validate(3, 2).is_err());
        assert!(layers.rename_layer("Grass", "rock", [0; 3]).is_err());
        layers.rename_layer("Grass", "Fern", [1, 2, 3])?;
        assert!(layers.remove("Rock"));
        layers.validate(2, 2)?;
        let bytes = serde_json::to_string_pretty(&layers)?;
        assert!(bytes.contains("80ff80ff"));
        assert_eq!(serde_json::from_str::<WeightLayers>(&bytes)?, layers);
        assert!(serde_json::from_str::<WeightLayers>(&bytes.replace("80ff80ff", "zz")).is_err());
        Ok(())
    }

    #[test]
    fn imports_and_exports_rectangular_grayscale_without_overwriting() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let values = [0, 1, 130, 217, 254, 255];
        for ext in ["png", "r8", "raw"] {
            let path = dir.path().join(format!("grass.{ext}"));
            export(&path, 3, 2, &values, true)?;
            assert_eq!(load(&path, 3, 2, true)?, values);
            assert_eq!(load(&path, 3, 2, false)?, [217, 254, 255, 0, 1, 130]);
            assert!(load(&path, 2, 2, false).is_err());
            assert!(export(&path, 3, 2, &values, false).is_err());
        }
        Ok(())
    }
}
