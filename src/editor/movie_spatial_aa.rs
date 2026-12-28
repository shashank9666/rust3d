//! Shared PNG/MP4 area resolve. Capture bytes are display-referred sRGB;
//! convert to display-linear for coverage averaging, then encode once.
use anyhow::{ensure, Result};
use std::sync::OnceLock;

#[derive(Clone, Copy)]
struct Footprint {
    start: usize,
    count: usize,
    weights: [f32; 3],
}

fn axis(source: u32, output: u32) -> Vec<Footprint> {
    (0..output).map(|x| {
        let (src, dst) = (u64::from(source), u64::from(output));
        let first = u64::from(x) * src;
        let end = first + src;
        let start = first / dst;
        let last = end.div_ceil(dst);
        let mut weights = [0.0; 3];
        for j in start..last {
            let overlap = end.min((j + 1) * dst) - first.max(j * dst);
            weights[(j - start) as usize] = overlap as f32 / source as f32;
        }
        Footprint { start: start as usize, count: (last - start) as usize, weights }
    }).collect()
}

/// Resolve raw half-float RGBA into planar linear channels without an SDR clamp.
pub(super) fn linear_exr_channels(
    size: [u32; 2], output: [u32; 2], bytes: &[u8],
) -> Result<[Vec<f32>; 4]> {
    let [width, height] = size;
    ensure!(bytes.len() == width as usize * height as usize * 8, "Unexpected linear RGBA byte count");
    ensure!(size.into_iter().zip(output).all(|(src, dst)| dst > 0 && dst <= src
        && src <= 8192 && src <= dst.saturating_mul(2)), "Invalid linear resolve size");
    let [out_w, out_h] = output;
    let ys = axis(height, out_h);
    let xs = axis(width, out_w);
    let capacity = out_w as usize * out_h as usize;
    let mut channels: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::with_capacity(capacity));
    for y in &ys {
        for x in &xs {
            let mut rgba = [0.; 4];
            for dy in 0..y.count {
                for dx in 0..x.count {
                    let offset = (width as usize * (y.start + dy) + x.start + dx) * 8;
                    let weight = y.weights[dy] * x.weights[dx];
                    for (acc, sample) in rgba.iter_mut().zip(bytes[offset..offset + 8].chunks_exact(2)) {
                        *acc += crate::exr::f16_to_f32(u16::from_le_bytes([sample[0], sample[1]])) * weight;
                    }
                }
            }
            for (channel, value) in channels.iter_mut().zip(rgba) {
                channel.push(value);
            }
        }
    }
    Ok(channels)
}

struct ColorLuts {
    decode: [f32; 256],
    encode: Vec<u8>,
}

fn luts() -> &'static ColorLuts {
    static TABLES: OnceLock<ColorLuts> = OnceLock::new();
    TABLES.get_or_init(|| ColorLuts {
        decode: std::array::from_fn(|i| {
            let a = i as f32 / 255.;
            if a <= 0.04045 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) }
        }),
        encode: (0..=65535).map(|i| {
            let a = i as f32 / 65535.;
            let b = if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1. / 2.4) - 0.055 };
            (b * 255.).round() as u8
        }).collect(),
    })
}

pub(super) struct Resolve {
    input_width: usize,
    input_len: usize,
    x: Vec<Footprint>,
    y: Vec<Footprint>,
    output: Vec<u8>,
}

impl Resolve {
    pub(super) fn new(source: [u32; 2], output: [u32; 2]) -> Result<Self> {
        ensure!(source.iter().zip(output).all(|(&src, dst)| dst > 0 && dst <= src
            && src <= 8192 && src <= dst.saturating_mul(2)), "Invalid spatial resolve size");
        Ok(Self {
            input_width: source[0] as usize,
            input_len: source[0] as usize * source[1] as usize * 4,
            x: axis(source[0], output[0]),
            y: axis(source[1], output[1]),
            output: vec![255; output[0] as usize * output[1] as usize * 4],
        })
    }

    pub(super) fn frame(&mut self, pixels: &[u8]) -> Result<&[u8]> {
        ensure!(pixels.len() == self.input_len, "Unexpected RGBA capture byte count");
        let ColorLuts { decode, encode } = luts();
        for (row, y) in self.output.chunks_exact_mut(self.x.len() * 4).zip(&self.y) {
            let mut rows = [&[][..]; 3];
            for (dy, src) in rows.iter_mut().enumerate().take(y.count) {
                let begin = (y.start + dy) * self.input_width * 4;
                *src = &pixels[begin..begin + self.input_width * 4];
            }
            for (out, x) in row.chunks_exact_mut(4).zip(&self.x) {
                let mut rgb = [0.; 3];
                for (dy, source) in rows.iter().enumerate().take(y.count) {
                    for dx in 0..x.count {
                        let i = (x.start + dx) * 4;
                        let w = y.weights[dy] * x.weights[dx];
                        rgb[0] += decode[source[i] as usize] * w;
                        rgb[1] += decode[source[i + 1] as usize] * w;
                        rgb[2] += decode[source[i + 2] as usize] * w;
                    }
                }
                for (channel, linear) in out[..3].iter_mut().zip(rgb) {
                    *channel = encode[(linear.clamp(0., 1.) * 65535.).round() as usize];
                }
                // The viewport display resolve is always opaque, including camera bars.
                out[3] = 255;
            }
        }
        Ok(&self.output)
    }
}

#[cfg(test)]
#[test]
fn spatial_resolve_averages_in_linear_light_and_preserves_flat_colors() -> Result<()> {
    let mut resolve = Resolve::new([2, 1], [1, 1])?;
    assert_eq!(resolve.frame(&[0, 0, 0, 255, 255, 255, 255, 255])?, [188, 188, 188, 255]);
    let mut actual = Resolve::new([5, 5], [4, 4])?;
    let solid = [23, 128, 202, 255];
    let flat = solid.repeat(25);
    assert_eq!(actual.frame(&flat)?, solid.repeat(16));
    assert!(actual.frame(&flat[..99]).is_err());
    assert!(Resolve::new([1, 1], [2, 2]).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn spatial_resolve_five_to_four_uses_fractional_edge_coverage() -> Result<()> {
    let mut resolve = Resolve::new([5, 1], [4, 1])?;
    let mut input = [255; 20];
    input[..3].fill(0);
    let out = resolve.frame(&input)?;
    assert_eq!(out, [124, 124, 124, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255]);
    Ok(())
}
