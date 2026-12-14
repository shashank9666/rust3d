//! Material texture minification. Level zero is retained byte-for-byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MipKind {
    None,
    Linear,
    Srgb,
    SrgbAlpha,
    Coverage(u8),
}

pub(super) fn chain(mut width: u32, mut height: u32, rgba: &[u8], kind: MipKind) -> (u32, Vec<u8>) {
    if let MipKind::Coverage(cutoff) = kind {
        return crate::alpha_mips::chain(width, height, rgba, cutoff);
    }
    let mut output = rgba.to_vec();
    if kind == MipKind::None { return (1, output); }
    let color = matches!(kind, MipKind::Srgb | MipKind::SrgbAlpha);
    let premultiply = kind == MipKind::SrgbAlpha;
    let decode: [f32; 256] = std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        if color { crate::alpha_mips::linear(v) } else { v }
    });
    let quantize = |v: f32| (255.0 * v).round().clamp(0.0, 255.0) as u8;
    let mut start = 0;
    let mut levels = 1;
    while width > 1 || height > 1 {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let split = output.len();
        output.resize(split + (w * h * 4) as usize, 0);
        let (input, next) = output.split_at_mut(split);
        let input = &input[start..];
        // Work in integer subpixel units so odd-size mip edges contribute
        // proportionally, including the last texel of narrow textures.
        for y in 0..h {
            let (y0, y1) = (y * height, (y + 1) * height);
            for x in 0..w {
                let (x0, x1) = (x * width, (x + 1) * width);
                let mut rgb = [0.0; 3];
                let mut alpha = 0.0;
                for sy in y0 / h..y1.div_ceil(h) {
                    let dy = y1.min((sy + 1) * h) - y0.max(sy * h);
                    for sx in x0 / w..x1.div_ceil(w) {
                        let dx = x1.min((sx + 1) * w) - x0.max(sx * w);
                        let weight = (dx * dy) as f32;
                        let i = ((sy * width + sx) * 4) as usize;
                        let a = input[i + 3] as f32 / 255.0;
                        alpha += a * weight;
                        let rgb_weight = if premultiply { a * weight } else { weight };
                        for c in 0..3 {
                            rgb[c] += decode[input[i + c] as usize] * rgb_weight;
                        }
                    }
                }
                let area = (width * height) as f32;
                let denominator = if premultiply { alpha.max(1e-12) } else { area };
                let texel = rgb.map(|v| if color { crate::alpha_mips::srgb(v / denominator) } else { quantize(v / denominator) });
                let i = ((y * w + x) * 4) as usize;
                next[i..i + 3].copy_from_slice(&texel);
                next[i + 3] = quantize(alpha / area);
            }
        }
        start = split;
        (width, height) = (w, h);
        levels += 1;
    }
    (levels, output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_mips_keep_level_zero_and_use_channel_encoding() {
        let bytes = [0, 64, 255, 255, 255, 192, 0, 0];
        let (linear_levels, linear) = chain(2, 1, &bytes, MipKind::Linear);
        let (color_levels, color) = chain(2, 1, &bytes, MipKind::Srgb);
        let (blend_levels, blend) = chain(2, 1, &bytes, MipKind::SrgbAlpha);
        assert_eq!([linear_levels, color_levels, blend_levels], [2; 3]);
        for data in [&linear, &color, &blend] { assert_eq!(&data[..8], &bytes); }
        assert_eq!(&linear[8..], &[128, 128, 128, 128]);
        assert_eq!(color[8], 188);
        assert_eq!(color[10], 188);
        assert_eq!(&blend[8..], &[0, 64, 255, 128]);
        assert_eq!(chain(2, 1, &bytes, MipKind::None), (1, bytes.to_vec()));
    }

    #[test]
    fn material_mips_weight_npot_footprints() {
        let source = [0u8, 0, 255, 0, 255].into_iter().flat_map(|v| [v,v,v,255]).collect::<Vec<_>>();
        let (levels, bytes) = chain(5, 1, &source, MipKind::Linear);
        assert_eq!(levels, 3);
        assert_eq!([bytes[20], bytes[24], bytes[28]], [51, 153, 102]);
    }
}
