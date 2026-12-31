//! Mip-zero sampling for room-bake point hits. A single ray has no screen
//! derivatives, so use the authored magnification filter, not a guessed LOD.
use crate::mesh::{TextureMap, Wrap};
use glam::{Vec2, Vec4};
use std::sync::OnceLock;

fn address(i: i64, size: u32, mode: Wrap) -> usize {
    let n = i64::from(size);
    (match mode {
        Wrap::Clamp => i.clamp(0, n - 1),
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Mirror => {
            let p = i.rem_euclid(2 * n);
            p.min(2 * n - 1 - p)
        }
    }) as usize
}

fn sample(map: &TextureMap, uv: Vec2, decode: impl Fn([u8; 4]) -> Vec4) -> Vec4 {
    let image = &map.image;
    let (w, h) = (image.width, image.height);
    if w == 0 || h == 0 || !uv.is_finite() {
        return Vec4::ONE;
    }
    let read = |x: i64, y: i64| {
        let column = address(x, w, map.wrap_u);
        let row = address(y, h, map.wrap_v);
        let at = (row * w as usize + column).checked_mul(4)?;
        let bytes = image.rgba.get(at..at.checked_add(4)?)?;
        Some(decode(bytes.try_into().ok()?))
    };
    let pixel = uv * Vec2::new(w as f32, h as f32);
    if !pixel.is_finite() {
        return Vec4::ONE;
    }
    if !map.mag_linear || (w == 1 && h == 1) {
        return read(pixel.x.floor() as i64, pixel.y.floor() as i64).unwrap_or(Vec4::ONE);
    }
    // Texel centres are at (i + 0.5) / size. Apply wrapping independently
    // to each tap, including the neighbour across a repeating seam.
    let pos = pixel - 0.5;
    let lo = pos.floor();
    let f = pos - lo;
    let (x, y) = (lo.x as i64, lo.y as i64);
    let (xx, yy) = (x.saturating_add(1), y.saturating_add(1));
    let tap = |x, y| read(x, y).unwrap_or(Vec4::ONE);
    tap(x, y).lerp(tap(xx, y), f.x).lerp(tap(x, yy).lerp(tap(xx, yy), f.x), f.y)
}

pub(super) fn color(map: &TextureMap, uv: Vec2) -> [f32; 4] {
    // Decode before interpolation. Alpha is coverage, not an sRGB channel.
    static LINEAR: OnceLock<[f32; 256]> = OnceLock::new();
    let lut = LINEAR.get_or_init(|| std::array::from_fn(|v| crate::alpha_mips::linear(v as f32 / 255.)));
    sample(map, uv, |[r, g, b, a]| {
        Vec4::new(lut[r as usize], lut[g as usize], lut[b as usize], f32::from(a) / 255.)
    }).to_array()
}

pub(super) fn metalness(map: &TextureMap, uv: Vec2) -> f32 {
    sample(map, uv, |rgba| Vec4::splat(f32::from(rgba[2]) / 255.)).x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::ImportedImage;

    fn checker() -> TextureMap {
        TextureMap {
            image: std::sync::Arc::new(ImportedImage {
                name: "room sampler".into(), width: 2, height: 2,
                rgba: vec![0,0,0,0, 255,0,128,255, 0,255,255,255, 255,255,0,0],
            }),
            tex_coord: 0, uv_transform: glam::Affine2::IDENTITY,
            wrap_u: Wrap::Clamp, wrap_v: Wrap::Clamp,
            min_linear: false, mag_linear: true, mip_linear: None,
        }
    }

    #[test]
    fn color_is_linear_before_filtering_but_data_and_alpha_are_not_gamma_decoded() {
        let mut map = checker();
        let uv = Vec2::splat(0.5);
        let [r,g,b,a] = color(&map, uv);
        assert_eq!([r,g,a], [0.5; 3]);
        assert!((b - 0.30396512).abs() < 1e-6);
        assert!((metalness(&map, uv) - 383. / 1020.).abs() < 1e-6);
        assert_eq!(color(&map, Vec2::new(0.25, 0.25)), [0.; 4]);
        map.mag_linear = false;
        map.min_linear = true;
        assert_eq!(color(&map, uv), [1.,1.,0.,0.]);
        assert_eq!(metalness(&map, uv), 0.);
        assert_eq!(color(&map, Vec2::NAN), [1.; 4]);
    }

    #[test]
    fn linear_filter_wraps_each_tap_before_blending() {
        let mut map = checker();
        for (mode, expected) in [(Wrap::Clamp, 0.), (Wrap::Repeat, 0.75), (Wrap::Mirror, 0.)] {
            map.wrap_u = mode;
            map.wrap_v = mode;
            let [r,g,_,_] = color(&map, Vec2::splat(-0.125));
            assert_eq!([r,g], [expected; 2]);
        }
        assert_eq!(color(&map, Vec2::splat(1.25)), [1.,1.,0.,0.]);
        map.wrap_u = Wrap::Repeat;
        let edge = |x| color(&map, Vec2::new(x, 0.25));
        assert_eq!(edge(0.), edge(1.));
        assert_eq!(edge(0.)[0], 0.5);
        assert!((edge(-0.0001)[0] - edge(0.0001)[0]).abs() < 0.001);
    }

    #[test]
    fn cutout_threshold_uses_filtered_coverage_without_changing_glow_color_space() {
        use crate::mesh::TexCoords;
        use glam::Vec3;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut material = crate::import::load(&path).unwrap().materials.remove(0);
        material.alpha_cutoff = Some(0.6);
        material.uv_tiling = [1.; 2];
        material.base_color = [1.; 4];
        material.emissive = [1.; 3];
        material.unlit = false;
        material.base_color_texture = Some(checker());
        material.emissive_texture = Some(checker());
        let sample = |u| {
            let uvs = [TexCoords { base: [u, 0.25], emissive: [0.5, 0.5], ..Default::default() }; 3];
            super::super::Face {
                p: [Vec3::ZERO, Vec3::X, Vec3::Y],
                color: [Vec3::ONE; 3], uvs: &uvs, material: Some(&material),
            }.optics(Vec3::X)
        };
        assert!(sample(0.5).is_none(), "50% coverage is below cutoff");
        let (_, glow) = sample(0.625).expect("75% coverage passes");
        assert!(glow.abs_diff_eq(Vec3::new(0.5, 0.5, 0.30396512), 1e-6));
    }

    #[test]
    #[ignore = "needs a native wgpu adapter; checks level-zero room and viewport samples"]
    fn native_baker_matches_unlit_viewport_samples() -> anyhow::Result<()> {
        use crate::{
            mesh::{Mesh, Primitive, TexCoords, Vertex},
            viewport::{Instance, OrbitCamera, Viewport},
        };
        use glam::{Mat4, Vec3};
        let gpu = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("sampler adapter {:?}", gpu.adapter.get_info());
        let mut view = Viewport::new_capture(&gpu);
        view.show_grid = false;
        view.outdoor = false;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mat = crate::import::load(&path)?.materials.remove(0);
        mat.base_color = [1.; 4];
        mat.uv_tiling = [1.; 2];
        mat.emissive = [0.; 3];
        mat.alpha_cutoff = None;
        mat.alpha_blend = false;
        mat.unlit = true;
        let mut mesh = Mesh {
            vertices: [[-2.,-2.,0.], [2.,-2.,0.], [2.,2.,0.],
                       [-2.,-2.,0.], [2.,2.,0.], [-2.,2.,0.]]
                .into_iter().map(|position| Vertex {
                    position, normal: [0., 0., 1.], color: [1.; 3],
                }).collect(),
            primitives: vec![Primitive { first: 0, count: 6, material: 0 }],
            materials: vec![mat],
            ..Mesh::default()
        };
        let camera = OrbitCamera {
            target: Vec3::ZERO, distance: 3., yaw: 0., pitch: 0., roll: 0.,
        };
        let mut staging = None;
        let mut worst = 0_f32;
        let mut worst_nearest = 0_f32;
        for mode in [Wrap::Clamp, Wrap::Mirror, Wrap::Repeat] {
            for pair in [[0.375,0.625], [0.5,0.5], [-0.125,0.75], [1.125,-0.125], [0.,1.]] {
                let mut map = checker();
                map.wrap_u = mode;
                map.wrap_v = mode;
                mesh.materials[0].base_color_texture = Some(map.clone());
                mesh.uvs = vec![TexCoords { base: pair, ..Default::default() }; 6];
                let model = view.upload(&mesh);
                view.render([64,64], &camera, &[Instance {
                    mesh: &model, transform: Mat4::IDENTITY, selected: false,
                }]);
                let mut bytes = Vec::new();
                view.read_linear_rgba([64,64], &mut staging, &mut bytes)?;
                let at = (32 * 64 + 32) * 8;
                let rgb = Vec3::from_array(std::array::from_fn(|i| {
                    let p = at + i * 2;
                    crate::exr::f16_to_f32(u16::from_le_bytes([bytes[p], bytes[p+1]]))
                }));
                let expected = Vec4::from_array(color(&map, Vec2::from_array(pair))).truncate();
                map.mag_linear = false;
                let old = Vec4::from_array(color(&map, Vec2::from_array(pair))).truncate();
                worst = worst.max((rgb - expected).abs().max_element());
                worst_nearest = worst_nearest.max((rgb - old).abs().max_element());
                assert!(rgb.abs_diff_eq(expected, 0.005), "{mode:?} {pair:?}: {rgb:?} vs {expected:?}");
            }
        }
        eprintln!("15 UV cases: peak absolute RGB difference nearest={worst_nearest}, authored={worst}");
        assert!(worst_nearest > 0.4);
        Ok(())
    }
}
