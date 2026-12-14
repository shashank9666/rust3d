//! Mipmap generation for alpha-tested base colors. Level zero is untouched.
//! Average colors in linear, premultiplied space to avoid transparent-edge halos.
pub(super) fn linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
pub(super) fn srgb(x: f32) -> u8 {
    let y = if x <= 0.0031308 {
        x * 12.92
    } else {
        x.powf(1. / 2.4) * 1.055 - 0.055
    };
    (y * 255.).round().clamp(0., 255.) as u8
}
fn scaled(alpha: u8, gain: f32) -> u8 {
    (f32::from(alpha) * gain).round().min(255.) as u8
}
fn coverage_scale(rgba: &[u8], cutoff: u8, fraction: f32) -> f32 {
    let mut histogram = [0usize; 256];
    for p in rgba.chunks_exact(4) {
        histogram[p[3] as usize] += 1;
    }
    let target = fraction * (rgba.len() / 4) as f32;
    let covered = |s| {
        histogram
            .iter()
            .enumerate()
            .filter(|(a, _)| scaled(*a as u8, s) >= cutoff)
            .map(|(_, n)| *n)
            .sum::<usize>() as f32
    };
    let error = |s| (covered(s) - target).abs();
    // Bounded correction; exact coverage isn't always representable, especially at 1x1.
    let mut best = 1.;
    let mut lo = 0.25;
    let mut hi = 4.;
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        let e = error(mid);
        let old = error(best);
        if e < old || (e == old && (mid - 1.).abs() < (best - 1.).abs()) {
            best = mid;
        }
        if covered(mid) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    best
}

fn remap_coverage(rgba: &mut [u8], cutoff: u8, fraction: f32) {
    let gain = coverage_scale(rgba, cutoff, fraction);
    let desired = (fraction * (rgba.len() / 4) as f32).round() as usize;
    let mut histogram = [0usize; 256];
    for p in rgba.chunks_exact(4) {
        histogram[p[3] as usize] += 1;
    }
    let covered = histogram
        .iter()
        .enumerate()
        .filter(|(a, _)| scaled(*a as u8, gain) >= cutoff)
        .map(|(_, n)| *n)
        .sum::<usize>();
    // Box filtering can make many texels identical. A single gain cannot split
    // that tie, so use a deterministic texture-space threshold only on the tied bin.
    // Keep genuinely transparent texels clear and leave tiny mips unperturbed.
    let mut split = None;
    if rgba.len() >= 64 && desired > 0 && covered.abs_diff(desired) > 1 {
        let mut above = 0;
        for alpha in (1..=255u8).rev() {
            let count = histogram[alpha as usize];
            if above < desired && desired < above + count {
                let threshold_gain = f32::from(cutoff) / f32::from(alpha);
                if (0.25..=4.).contains(&threshold_gain) {
                    split = Some((
                        alpha,
                        threshold_gain,
                        (desired - above) as u64 * (1u64 << 32) / count as u64,
                    ));
                }
                break;
            }
            above += count;
        }
    }
    for (i, p) in rgba.chunks_exact_mut(4).enumerate() {
        p[3] = if let Some((alpha, gain, keep)) = split {
            if p[3] == alpha {
                let mut key = (i as u32).wrapping_add(0x352c_3e53);
                key = (key ^ (key >> 16)).wrapping_mul(0x45d9_f3b);
                key = (key ^ (key >> 16)).wrapping_mul(0x45d9_f3b);
                let sample = u64::from(key ^ (key >> 16));
                if sample < keep {
                    cutoff.saturating_add(16)
                } else {
                    cutoff.saturating_sub(16)
                }
            } else {
                scaled(p[3], gain)
            }
        } else {
            scaled(p[3], gain)
        };
    }
}

pub(super) fn chain(mut width: u32, mut height: u32, rgba: &[u8], cutoff: u8) -> (u32, Vec<u8>) {
    let threshold_fraction =
        rgba.chunks_exact(4).filter(|p| p[3] >= cutoff).count() as f32 / (rgba.len() / 4) as f32;
    let encode_lut: [f32; 256] = std::array::from_fn(|n| linear(n as f32 / 255.));
    let mut output = rgba.to_vec();
    let mut source = rgba;
    let mut storage;
    let mut levels = 1;
    while width > 1 || height > 1 {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let mut result = Vec::with_capacity((w * h) as usize * 4);
        for y in 0..h {
            let (y0, y1) = (y * height / h, (y + 1) * height / h);
            for x in 0..w {
                let (x0, x1) = (x * width / w, (x + 1) * width / w);
                let mut rgb = [0.; 3];
                let mut alpha = 0.;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let i = (sy * width + sx) as usize * 4;
                        let a = f32::from(source[i + 3]);
                        alpha += a;
                        for c in 0..3 {
                            rgb[c] += encode_lut[source[i + c] as usize] * a;
                        }
                    }
                }
                result.extend(rgb.map(|c| srgb(c / alpha.max(1e-10))));
                result.push((alpha / ((x1 - x0) * (y1 - y0)) as f32).round() as u8);
            }
        }
        let start = output.len();
        output.extend_from_slice(&result);
        remap_coverage(&mut output[start..], cutoff, threshold_fraction);
        // Build lower levels from the true averages, not from the adjusted masks.
        storage = result;
        source = &storage;
        (width, height) = (w, h);
        levels += 1;
    }
    (levels, output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_cutout_coverage_and_rejects_color_from_clear_texels() {
        let mut pixels = Vec::new();
        for y in 0..16 {
            for x in 0..16 {
                // Alternate sparse tiles and somewhat denser ones. Both have alpha
                // below cutoff after ordinary 2x2 box filtering.
                let opaque = x % 2 == 0 && (y % 2 == 0 || x % 4 == 0);
                pixels.extend(if opaque {
                    [175, 200, 40, 255]
                } else {
                    [235, 0, 248, 0]
                });
            }
        }
        let (n, mips) = chain(16, 16, &pixels, 153);
        assert_eq!(n, 5);
        assert_eq!(&mips[..pixels.len()], &pixels);
        let first = &mips[pixels.len()..pixels.len() + 8 * 8 * 4];
        assert!(first.chunks_exact(4).all(|p| p[..3] == [175, 200, 40]));
        let visible = first.chunks_exact(4).filter(|p| p[3] >= 153).count();
        assert!((visible as i32 - 24).abs() < 10, "coverage: {visible}/64");
    }

    #[test]
    fn handles_odd_sizes_and_never_makes_empty_masks_visible() {
        let (n, bytes) = chain(7, 3, &[0; 7 * 3 * 4], 128);
        assert_eq!(n, 3);
        assert_eq!(bytes.len(), (21 + 3 + 1) * 4);
        assert!(bytes.iter().all(|&c| c == 0));
    }
}
