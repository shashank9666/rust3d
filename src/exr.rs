//! Minimal, self-contained OpenEXR 2.0 multi-channel scanline writer (no external crate).
//! Supports FLOAT (32-bit) and HALF (16-bit IEEE-754) uncompressed AOV channels
//! plus SMPTE timeCode attribute so renders open in Blender, Nuke, Resolve, and Natron.

use anyhow::{ensure, Result};
use std::io::Write;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum PixelType {
    Half = 1,
    Float = 2,
}

pub struct ExrChannel<'a> {
    pub name: &'a str,
    pub pixel_type: PixelType,
    pub data: &'a [f32],
}

/// Convert IEEE-754 f32 to IEEE-754 binary16 (round-to-nearest-even).
pub fn f32_to_f16(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 255 {
        if mant == 0 {
            return sign | 0x7c00;
        }
        return sign | 0x7e00 | ((mant >> 13) as u16).max(1);
    }
    let unbiased = exp - 127 + 15;
    if unbiased >= 31 {
        return sign | 0x7c00;
    }
    let round_even = |value: u32, shift: u32| {
        let high = value >> shift;
        let remainder = value & ((1 << shift) - 1);
        let halfway = 1 << (shift - 1);
        high + u32::from(remainder > halfway || remainder == halfway && high & 1 != 0)
    };
    if unbiased <= 0 {
        if unbiased < -10 {
            return sign;
        }
        return sign | round_even(mant | 0x0080_0000, (14 - unbiased) as u32) as u16;
    }
    sign | (((unbiased as u16) << 10) + round_even(mant, 13) as u16)
}

/// Decode a GPU binary16 channel without quantizing it through an SDR buffer.
pub(crate) fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 31);
    let fraction = u32::from(bits & 1023);
    match exponent {
        0 => {
            let magnitude = fraction as f32 * (1. / 16_777_216.);
            magnitude.copysign(f32::from_bits(sign))
        }
        31 => f32::from_bits(sign | 0x7f80_0000 | (fraction << 13)),
        e => f32::from_bits(sign | ((e + 112) << 23) | (fraction << 13)),
    }
}

fn write_cstr(w: &mut Vec<u8>, s: &str) {
    w.extend_from_slice(s.as_bytes());
    w.push(0);
}

fn write_attr(w: &mut Vec<u8>, name: &str, attr_type: &str, payload: &[u8]) {
    write_cstr(w, name);
    write_cstr(w, attr_type);
    w.extend_from_slice(&(payload.len() as i32).to_le_bytes());
    w.extend_from_slice(payload);
}

fn pack_smpte_timecode_bcd(frame: u32, fps: u32, drop_frame: bool) -> [u8; 8] {
    let rate = fps.max(1);
    let frames_per_min = rate * 60;
    let frames_per_hour = frames_per_min * 60;
    let h = ((frame / frames_per_hour) % 24) as u8;
    let rem = frame % frames_per_hour;
    let m = (rem / frames_per_min) as u8;
    let rem = rem % frames_per_min;
    let s = (rem / rate) as u8;
    let f = (rem % rate) as u8;
    let bcd = |v: u8| ((v / 10) << 4) | (v % 10);
    let mut time_and_flags = 0u32;
    time_and_flags |= u32::from(bcd(f) & 0x3f);
    if drop_frame {
        time_and_flags |= 1 << 6;
    }
    time_and_flags |= u32::from(bcd(s) & 0x7f) << 8;
    time_and_flags |= u32::from(bcd(m) & 0x7f) << 16;
    time_and_flags |= u32::from(bcd(h) & 0x3f) << 24;
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&time_and_flags.to_le_bytes());
    out
}

pub fn write_exr(
    path: &Path,
    width: u32,
    height: u32,
    channels: &[ExrChannel<'_>],
    timecode: Option<(u32, u32, bool)>,
    linear_beauty: bool,
) -> Result<()> {
    ensure!(width > 0 && height > 0 && !channels.is_empty(), "Invalid EXR image dimensions or channels");
    let pixel_count = (width as usize) * (height as usize);
    for ch in channels {
        ensure!(ch.data.len() == pixel_count, "EXR channel '{}' length mismatch", ch.name);
    }
    // OpenEXR spec requires chlist sorted in lexicographical ASCII order.
    let mut sorted: Vec<&ExrChannel<'_>> = channels.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(b.name));

    let mut out = Vec::with_capacity(pixel_count * channels.len() * 2 + 1024);
    // Magic (0x76, 0x2f, 0x31, 0x01) + version 2 (single-part scanline)
    out.extend_from_slice(&20_000_630_u32.to_le_bytes());
    out.extend_from_slice(&2_u32.to_le_bytes());

    let mut chlist = Vec::new();
    for ch in &sorted {
        write_cstr(&mut chlist, ch.name);
        chlist.extend_from_slice(&(ch.pixel_type as i32).to_le_bytes());
        chlist.push(0); // pLinear
        chlist.extend_from_slice(&[0u8; 3]); // reserved
        chlist.extend_from_slice(&1_i32.to_le_bytes()); // xSampling
        chlist.extend_from_slice(&1_i32.to_le_bytes()); // ySampling
    }
    chlist.push(0);
    write_attr(&mut out, "channels", "chlist", &chlist);
    write_attr(&mut out, "compression", "compression", &[0]); // NO_COMPRESSION

    let mut win = [0u8; 16];
    win[8..12].copy_from_slice(&((width as i32) - 1).to_le_bytes());
    win[12..16].copy_from_slice(&((height as i32) - 1).to_le_bytes());
    write_attr(&mut out, "dataWindow", "box2i", &win);
    write_attr(&mut out, "displayWindow", "box2i", &win);
    write_attr(&mut out, "lineOrder", "lineOrder", &[0]); // INCREASING_Y
    write_attr(&mut out, "pixelAspectRatio", "float", &1.0_f32.to_le_bytes());
    write_attr(&mut out, "screenWindowCenter", "v2f", &[0u8; 8]);
    write_attr(&mut out, "screenWindowWidth", "float", &1.0_f32.to_le_bytes());
    if let Some((frame, fps, df)) = timecode {
        write_attr(
            &mut out,
            "timeCode",
            "timecode",
            &pack_smpte_timecode_bcd(frame, fps, df),
        );
    }
    if linear_beauty {
        // Linear sRGB/Rec.709 primaries, D65 white, as used by scene shading.
        let xy: [f32; 8] = [0.64, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.3290];
        let payload: Vec<_> = xy.into_iter().flat_map(f32::to_le_bytes).collect();
        write_attr(&mut out, "chromaticities", "chromaticities", &payload);
    }
    out.push(0); // end of header

    let offset_table_pos = out.len();
    out.resize(offset_table_pos + (height as usize) * 8, 0);

    let row_bytes: usize = sorted
        .iter()
        .map(|c| {
            width as usize
                * match c.pixel_type {
                    PixelType::Half => 2,
                    PixelType::Float => 4,
                }
        })
        .sum();

    for y in 0..height as usize {
        let scanline_offset = out.len() as u64;
        let off_slot = offset_table_pos + y * 8;
        out[off_slot..off_slot + 8].copy_from_slice(&scanline_offset.to_le_bytes());

        out.extend_from_slice(&(y as i32).to_le_bytes());
        out.extend_from_slice(&(row_bytes as i32).to_le_bytes());
        let row_start = y * (width as usize);
        for ch in &sorted {
            let slice = &ch.data[row_start..row_start + (width as usize)];
            match ch.pixel_type {
                PixelType::Half => {
                    for &v in slice {
                        out.extend_from_slice(&f32_to_f16(v).to_le_bytes());
                    }
                }
                PixelType::Float => {
                    for &v in slice {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
    }

    let mut file = std::fs::File::create(path)?;
    file.write_all(&out)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_conversion_handles_normal_zero_and_infinity() {
        assert_eq!(f32_to_f16(0.0), 0x0000);
        assert_eq!(f32_to_f16(1.0), 0x3c00);
        assert_eq!(f32_to_f16(-2.0), 0xc000);
        assert_eq!(f32_to_f16(f32::INFINITY), 0x7c00);
        assert_eq!(f32_to_f16(1. + 1. / 2048.), 0x3c00); // Halfway; lower mantissa even.
        assert_eq!(f32_to_f16(1. + 3. / 2048.), 0x3c02); // Halfway; upper mantissa even.
        assert_eq!(f32_to_f16(1. / 33_554_432.), 0);
        assert_eq!(f32_to_f16(3. / 33_554_432.), 2);
    }

    #[test]
    fn write_exr_produces_valid_multichannel_header_and_scanlines() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("aov_0000.exr");
        let r = vec![1.0_f32; 4];
        let g = vec![0.5_f32; 4];
        let b = vec![0.25_f32; 4];
        let z = vec![12.5_f32; 4];
        write_exr(
            &path,
            2,
            2,
            &[
                ExrChannel { name: "R", pixel_type: PixelType::Half, data: &r },
                ExrChannel { name: "G", pixel_type: PixelType::Half, data: &g },
                ExrChannel { name: "B", pixel_type: PixelType::Half, data: &b },
                ExrChannel { name: "Z", pixel_type: PixelType::Float, data: &z },
            ],
            Some((25, 24, false)),
            true,
        )?;
        let bytes = std::fs::read(&path)?;
        assert_eq!(&bytes[..4], &[0x76, 0x2f, 0x31, 0x01]);
        assert!(bytes.windows(8).any(|w| w == b"timeCode"));
        assert!(bytes.windows(8).any(|w| w == b"channels"));
        assert!(bytes.windows(14).any(|w| w == b"chromaticities"));
        Ok(())
    }
}
