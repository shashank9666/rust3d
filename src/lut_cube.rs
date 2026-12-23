use anyhow::{Context, Result, bail};

pub struct CubeLut {
    pub size: u32,
    pub data_rgba16f: Vec<u8>,
}

fn f32_to_f16_bits(v: f32) -> u16 {
    let x = v.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let mut mant = x & 0x007fffff;
    let exp = ((x >> 23) & 0xff) as i32;
    if exp == 0xff { return sign | 0x7c00 | if mant != 0 { 1 } else { 0 }; }
    let new_exp = exp - 127 + 15;
    if new_exp >= 0x1f { return sign | 0x7c00; }
    if new_exp <= 0 {
        if new_exp < -10 { return sign; }
        mant |= 0x00800000;
        let shift = 14 - new_exp;
        let half_mant = (mant >> shift) as u16;
        let round = ((mant >> (shift - 1)) & 1) as u16;
        return sign | (half_mant + round);
    }
    let half_mant = (mant >> 13) as u16;
    let round = ((mant >> 12) & 1) as u16;
    let bits = sign | (((new_exp as u16) & 0x1f) << 10) | (half_mant & 0x3ff);
    bits.wrapping_add(round)
}

pub fn parse_cube(text: &str) -> Result<CubeLut> {
    let mut size: Option<u32> = None;
    let mut domain_min = [0.0f32; 3];
    let mut domain_max = [1.0f32; 3];
    let mut values: Vec<[f32;3]> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let mut parts = line.split_whitespace();
        let Some(head) = parts.next() else { continue; };
        match head {
            "TITLE" | "DOMAIN_MIN" | "DOMAIN_MAX" | "LUT_1D_SIZE" => {
                if head == "DOMAIN_MIN" {
                    for i in 0..3 { domain_min[i] = parts.next().context("DOMAIN_MIN")?.parse()?; }
                } else if head == "DOMAIN_MAX" {
                    for i in 0..3 { domain_max[i] = parts.next().context("DOMAIN_MAX")?.parse()?; }
                } else if head == "LUT_1D_SIZE" {
                    bail!("1D LUT not supported");
                }
            }
            "LUT_3D_SIZE" => { size = Some(parts.next().context("LUT_3D_SIZE")?.parse()?); }
            _ => {
                let r: f32 = head.parse().context("lut r")?;
                let g: f32 = parts.next().context("lut g")?.parse()?;
                let b: f32 = parts.next().context("lut b")?.parse()?;
                let mut rgb = [r,g,b];
                for i in 0..3 {
                    let d = (domain_max[i]-domain_min[i]).abs().max(1e-6);
                    rgb[i] = ((rgb[i]-domain_min[i]) / d).clamp(0.0, 1.0);
                }
                values.push(rgb);
            }
        }
    }
    let size = size.context("missing LUT_3D_SIZE")?;
    if !(2..=128).contains(&size) { bail!("unsupported LUT size {size}"); }
    let expected = (size as usize).pow(3);
    if values.len() != expected { bail!("LUT data length {} != {}", values.len(), expected); }
    let mut data_rgba16f = Vec::with_capacity(expected * 8);
    for rgb in values {
        for c in rgb { data_rgba16f.extend_from_slice(&f32_to_f16_bits(c).to_le_bytes()); }
        data_rgba16f.extend_from_slice(&f32_to_f16_bits(1.0).to_le_bytes());
    }
    Ok(CubeLut { size, data_rgba16f })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_parses_size_and_domain_and_rejects_bad_data() {
        let ramp = "0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let lut = parse_cube(&format!("TITLE test\nLUT_3D_SIZE 2\n{ramp}")).unwrap();
        assert_eq!(lut.size, 2);
        assert_eq!(lut.data_rgba16f.len(), 8 * 8);
        // DOMAIN_MAX rescales input values into the sampled 0..1 range.
        let wide = parse_cube(&format!("LUT_3D_SIZE 2\nDOMAIN_MAX 2 2 2\n{ramp}")).unwrap();
        assert_eq!(wide.size, 2);
        assert!(parse_cube("LUT_1D_SIZE 2\n0 0 0\n1 1 1\n").is_err());
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 0\n").is_err());
        assert!(parse_cube("0 0 0\n").is_err());
        assert!(parse_cube("LUT_3D_SIZE 200\n").is_err());
    }
}
