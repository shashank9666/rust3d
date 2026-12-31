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

fn tie_hash(index: u32) -> u32 {
    let mut key = index.wrapping_add(0x352c_3e53);
    key = (key ^ (key >> 16)).wrapping_mul(0x45d9_f3b);
    key = (key ^ (key >> 16)).wrapping_mul(0x45d9_f3b);
    key ^ (key >> 16)
}

// Only a flat block of equal, ambiguous samples is eligible. Keep
// distinct foliage edges and all clear texels on the old per-texel path.
// A shuffled rank per 2x2 patch keeps neighbouring decisions coherent;
// the four patches in a tile occupy different quartiles. This avoids
// large holes and the rapid flips produced by independent white noise.
fn remap_ties(
    rgba: &mut [u8],
    width: usize,
    cutoff: u8,
    alpha: u8,
    gain: f32,
    keep: u64,
    sparse: bool,
) {
    let height = rgba.len() / 4 / width;
    #[cfg(test)]
    let independent = std::env::var_os("RUST3D_INDEPENDENT_MASK_TIES").is_some();
    #[cfg(not(test))]
    let independent = false;
    // In sparse mixed tiles the adjacent texels can be fully clear.
    // A small margin over the cutoff disappears during interpolation.
    // With a clear neighbour, twice the threshold puts the crossing at
    // the midpoint of the pair, limited by the alpha channel's range.
    let high = if sparse {
        cutoff.saturating_mul(2)
    } else {
        cutoff.saturating_add(16)
    };
    let low = cutoff.saturating_sub(16);
    // Bilinear filtering erodes the minority side of a binary split.
    // Shift the two levels together without changing which centres pass.
    let fraction = keep as f32 / 4294967296.;
    // Sparse 1-2 texel islands also lose area between mip levels.
    let bias = ((0.5 - fraction) * 8.).round() as i16
        + i16::from(sparse && fraction <= 0.125);
    let above = (i16::from(cutoff) + 16 + bias).min(255) as u8;
    let below = (i16::from(cutoff) - 16 + bias).max(0) as u8;
    for y in (0..height).step_by(4) {
        for x in (0..width).step_by(4) {
            let origin = y * width + x;
            let flat = !independent
                && x + 4 <= width
                && y + 4 <= height
                && (0..4).all(|j| {
                    let row = 4 * (origin + j * width);
                    rgba[row..row + 16].chunks_exact(4).all(|p| p[3] == alpha)
                });
            if flat {
                let seed = tie_hash(origin as u32);
                // Two different nonzero two-bit vectors form a basis.
                let a = 1 + (seed >> 2) % 3;
                let b = 1 + (a + ((seed >> 6) & 1)) % 3;
                // Round the fractional remainder per tile rather than
                // losing an entire 2x2 patch at non-quarter densities.
                let quota = ((keep * 16 + u64::from(tie_hash(seed))) >> 32) as u32;
                for block in 0..4 {
                    let rank = (seed & 3) ^ ((block & 1) * a) ^ ((block >> 1) * b);
                    let start = origin + 2 * ((block & 1) as usize + (block >> 1) as usize * width);
                    let flip = (seed >> (8 + 2 * block)) & 3;
                    for (i, index) in [start, start + 1, start + width, start + width + 1]
                        .into_iter()
                        .enumerate()
                    {
                        let order = 4 * rank + (i as u32 ^ flip);
                        rgba[4 * index + 3] = if order < quota { above } else { below };
                    }
                }
            } else {
                for j in y..(y + 4).min(height) {
                    for i in x..(x + 4).min(width) {
                        let index = j * width + i;
                        let v = &mut rgba[4 * index + 3];
                        *v = if *v != alpha {
                            scaled(*v, gain)
                        } else if u64::from(tie_hash(index as u32)) < keep {
                            high
                        } else {
                            low
                        };
                    }
                }
            }
        }
    }
}

fn remap_coverage(rgba: &mut [u8], width: u32, cutoff: u8, fraction: f32) {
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
    // Thin, repeating details can reduce to one nonzero alpha value
    // below the 4x gain limit. Split just this tie; the other texels
    // are all clear. Never amplify an unrelated gradient or faint edge.
    let nonzero = rgba.len() / 4 - histogram[0];
    if covered == 0
        && desired > 0
        && desired < nonzero
        && width >= 4
        && rgba.len() / 4 / width as usize >= 4
    {
        // Keep thin lattices on the same interpolation path even if 4x
        // just reaches the cutoff. Otherwise a stricter cutoff can make
        // *more* of the shadow visible. Two hits per 4x4 tile average
        // to 32/255. Only admit a single, below-cutoff nonzero bin.
        let below = cutoff.saturating_sub(1);
        let sparse_limit = if fraction <= 2. / 16. {
            (below / 4).max(below.min(32))
        } else {
            below / 4
        };
        if let Some(alpha) = (1..=sparse_limit).find(|&a| histogram[a as usize] == nonzero) {
            let keep = ((desired as u64) << 32) / nonzero as u64;
            remap_ties(rgba, width as usize, cutoff, alpha, 1., keep, true);
            return;
        }
    }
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
    if let Some((alpha, threshold_gain, keep)) = split {
        remap_ties(rgba, width as usize, cutoff, alpha, threshold_gain, keep, false);
    } else {
        for p in rgba.chunks_exact_mut(4) {
            p[3] = scaled(p[3], gain);
        }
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
        // Measure overlap in integer subtexels, just like opaque material
        // mips. A 5 -> 2 reduction gives each half of the middle texel
        // to its neighbour instead of rounding the boundary to the left.
        // Even axes and one-texel strips need only whole source pixels.
        let units = |src: u32, dst: u32| {
            if src % dst == 0 { (src / dst, 1) } else { (src, dst) }
        };
        let (step_x, unit_x) = units(width, w);
        let (step_y, unit_y) = units(height, h);
        let area = (step_x * step_y) as f32;
        for y in 0..h {
            let (y0, y1) = (y * step_y, (y + 1) * step_y);
            for x in 0..w {
                let (x0, x1) = (x * step_x, (x + 1) * step_x);
                let mut rgb = [0.; 3];
                let mut alpha = 0.;
                for sy in y0 / unit_y..y1.div_ceil(unit_y) {
                    let dy = y1.min((sy + 1) * unit_y) - y0.max(sy * unit_y);
                    for sx in x0 / unit_x..x1.div_ceil(unit_x) {
                        let dx = x1.min((sx + 1) * unit_x) - x0.max(sx * unit_x);
                        let i = (sy * width + sx) as usize * 4;
                        let a = f32::from(source[i + 3]) * (dx * dy) as f32;
                        alpha += a;
                        for c in 0..3 {
                            rgb[c] += encode_lut[source[i + c] as usize] * a;
                        }
                    }
                }
                result.extend(rgb.map(|c| srgb(c / alpha.max(1e-10))));
                result.push((alpha / area).round() as u8);
            }
        }
        let start = output.len();
        output.extend_from_slice(&result);
        remap_coverage(&mut output[start..], w, cutoff, threshold_fraction);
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
    fn cutout_mips_split_odd_centre_texels_without_background_bleed() {
        for (w, h) in [(5, 1), (1, 5), (5, 5), (5, 2), (2, 5)] {
            let mut pixels = vec![];
            for y in 0..h {
                for x in 0..w {
                    let rib = (w != 5 || x == 2) && (h != 5 || y == 2);
                    pixels.extend(if rib { [48, 151, 7, 255] } else { [250, 0, 255, 0] });
                }
            }
            let (count, mips) = chain(w, h, &pixels, 128);
            assert_eq!(count, 3);
            assert_eq!(&mips[..pixels.len()], pixels.as_slice());
            // All footprints see 1/5 or 1/25 opacity. Gain 1 already
            // matches the closest available count in these small mips.
            let alpha = if w == 5 && h == 5 { 10 } else { 51 };
            for pixel in mips[pixels.len()..].chunks_exact(4) {
                assert_eq!(pixel, [48, 151, 7, alpha], "{w} x {h}");
            }
        }
    }

    #[test]
    fn masked_opaque_colors_follow_linear_area_at_every_level() {
        for (w, h) in [(65, 33), (64, 64), (18, 3), (1, 15)] {
            let pixels: Vec<u8> = (0..w * h)
                .flat_map(|i| [(i * 31) as u8, (i * 13) as u8, (i * 17) as u8, 255])
                .collect();
            let (levels, masked) = chain(w, h, &pixels, 128);
            let (n, reference) = crate::material_mips::chain(
                w, h, &pixels, crate::material_mips::MipKind::Srgb,
            );
            assert_eq!(levels, n);
            assert_eq!(masked.len(), reference.len());
            assert!(masked.iter().zip(reference).all(|(&a, b)| a.abs_diff(b) <= 1));
        }
    }

    #[test]
    fn sparse_masks_keep_area_after_the_gain_limit() {
        for period in [4, 8] {
            let mut pixels = vec![];
            for y in 0..128 {
                for x in 0..128 {
                    pixels.extend(if x % period == 0 && y % 2 == 0 {
                        [19, 73, 23, 255]
                    } else {
                        [255, 0, 255, 0]
                    });
                }
            }
            let (_, pyramid) = chain(128, 128, &pixels, 153);
            assert_eq!(&pyramid[..pixels.len()], pixels);
            let mut start = pixels.len();
            for edge in [64, 32, 16, 8, 4] {
                let end = start + edge * edge * 4;
                if edge <= 128 / period {
                    let mip = &pyramid[start..end];
                    assert!(mip.chunks_exact(4).all(|p| p[..3] == [19, 73, 23]));
                    let passed = mip.chunks_exact(4).filter(|p| p[3] >= 153).count();
                    assert_eq!(passed, edge * edge / (2 * period), "edge {edge}");
                }
                start = end;
            }
            // Tiny levels still use the unmodified averages.
            assert!(pyramid[start..].chunks_exact(4).all(|p| p[3] < 153));
        }
    }

    #[test]
    fn sparse_linear_filtering_does_not_collapse_at_default_cutoff() {
        // Each occupied column borders a clear column at this mip.
        // The fourfold gain boundary for byte 32 is exactly 128.
        for cutoff in [102u8, 127, 128, 129, 131, 153] {
            let mut pixels = [0u8; 16 * 16 * 4];
            for texel in pixels.chunks_exact_mut(4).step_by(2) {
                texel[3] = 32;
            }
            remap_coverage(&mut pixels, 16, cutoff, 1. / 16.);
            let mut hits = 0;
            for pair in pixels.chunks_exact(8) {
                assert_eq!(pair[7], 0);
                if pair[3] >= cutoff {
                    hits += 1;
                    // A sample 1/3 of the way toward the clear texel
                    // must still pass linear filtering.
                    assert!(2 * u16::from(pair[3]) >= 3 * u16::from(cutoff));
                }
            }
            assert!(hits > 0);
        }
    }

    #[test]
    fn sparse_rescue_respects_clear_texels_and_skips_mixed_alpha() {
        let mut pixels = [[20, 33, 44, 32]; 32].concat();
        pixels[64..].fill(0);
        remap_coverage(&mut pixels, 4, 153, 0.125);
        assert!(pixels[64..].iter().all(|&c| c == 0));
        assert_eq!(pixels.chunks_exact(4).filter(|p| p[3] >= 153).count(), 4);

        for (alpha, fraction) in [(31, 0.125), (32, 0.)] {
            let mut mixed = [[20, 33, 44, 32]; 32].concat();
            mixed[3] = alpha;
            let original = mixed.clone();
            remap_coverage(&mut mixed, 8, 153, fraction);
            assert_eq!(mixed, original);
        }
    }

    #[test]
    fn dense_quarter_masks_keep_area_in_each_flat_tile() {
        for count in [1usize, 2, 3] {
            let mut source = Vec::new();
            for y in 0..64 {
                for x in 0..64 {
                    let alpha = if x % 2 + 2 * (y % 2) < count { 255 } else { 0 };
                    source.extend([5, 111, 19, alpha]);
                }
            }
            let (_, pyramid) = chain(64, 64, &source, 153);
            assert_eq!(&pyramid[..source.len()], source);
            let mut offset = source.len();
            for edge in [32, 16, 8, 4] {
                for y in (0..edge).step_by(4) {
                    for x in (0..edge).step_by(4) {
                        let mut passed = 0;
                        for j in 0..4 {
                            for i in 0..4 {
                                let pos = offset + ((y + j) * edge + x + i) * 4;
                                assert_eq!(&pyramid[pos..pos + 3], &[5, 111, 19]);
                                passed += usize::from(pyramid[pos + 3] >= 153);
                            }
                        }
                        assert_eq!(passed, 4 * count, "density {count}/4 at {edge}");
                    }
                }
                offset += 4 * edge * edge;
            }
        }
    }

    #[test]
    fn every_sixteenth_of_a_tied_tile_is_representable() {
        for cutoff in [1, 128, 153, 255] {
            for count in 1..16 {
                let mut data = [128u8; 64];
                remap_ties(&mut data, 4, cutoff, 128, 1., count << 28, false);
                let passed = data.chunks_exact(4).filter(|p| p[3] >= cutoff).count();
                assert_eq!(passed, count as usize);
            }
        }
    }

    #[test]
    fn mixed_and_incomplete_tiles_keep_individual_edge_decisions() {
        for (width, height) in [(7, 5), (1, 32), (16, 7)] {
            let mut pixels = vec![[12u8, 17, 94, 128]; width * height].concat();
            for (i, texel) in pixels.chunks_exact_mut(4).enumerate() {
                if i % 4 == 0 {
                    texel[3] = 0;
                }
                if i % 4 == 1 {
                    texel[3] = 255;
                }
            }
            let original = pixels.clone();
            remap_ties(&mut pixels, width, 153, 128, 153. / 128., 1 << 31, false);
            for (i, p) in pixels.chunks_exact(4).enumerate() {
                assert_eq!(&p[..3], &original[i * 4..i * 4 + 3]);
                let expected = match original[i * 4 + 3] {
                    128 if tie_hash(i as u32) < 1 << 31 => 169,
                    128 => 137,
                    other => other,
                };
                assert_eq!(p[3], expected);
            }
        }
    }

    #[test]
    fn handles_odd_sizes_and_never_makes_empty_masks_visible() {
        let (n, bytes) = chain(7, 3, &[0; 7 * 3 * 4], 128);
        assert_eq!(n, 3);
        assert_eq!(bytes.len(), (21 + 3 + 1) * 4);
        assert!(bytes.iter().all(|&c| c == 0));
    }
}
