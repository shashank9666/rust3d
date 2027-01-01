//! Display grade stages must reach the rendered picture, not just the settings.

use super::*;
use anyhow::Result;

fn pixels(view: &Viewport, size: [u32; 2]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    view.read_rgba(size, &mut None, &mut bytes)?;
    Ok(bytes)
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn film_curve_and_range_grades_change_rendered_pixels() -> Result<()> {
    let state =
        crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let mut view = Viewport::new(&state);
    let model = crate::import::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/demo/Studio sculpture.obj"),
    )?;
    let mesh = view.upload(&model);
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4.5, yaw: 0., pitch: 0., roll: 0., };
    let output = [96, 64];
    view.show_grid = false;
    view.temporal_aa = false;
    view.unlit = false;
    let mut draw = |view: &mut Viewport, grade: DisplayGrade| -> Result<Vec<u8>> {
        view.display_grade = grade;
        view.render(
            output,
            &camera,
            &[Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }],
        );
        pixels(view, output)
    };
    let base = draw(&mut view, DisplayGrade::default())?;
    let curved = draw(
        &mut view,
        DisplayGrade { film_toe: 1., film_shoulder: 1., ..Default::default() },
    )?;
    assert_ne!(base, curved, "the film tone curve must reach the picture");
    let range = draw(
        &mut view,
        DisplayGrade {
            shadows: [0.7, 0.8, 0.9],
            highlights: [1.4, 1.2, 1.0],
            ..Default::default()
        },
    )?;
    assert_ne!(base, range, "range grading must reach the picture");
    let clipped = draw(
        &mut view,
        DisplayGrade { film_black_clip: 0.2, film_white_clip: 0.8, ..Default::default() },
    )?;
    assert_ne!(base, clipped, "black/white clip must reach the picture");
    let bounced = draw(
        &mut view,
        DisplayGrade { gi: 1.0, gi_radius: 32., ..Default::default() },
    )?;
    assert_ne!(base, bounced, "screen-space GI must reach the picture");
    let pinned = draw(
        &mut view,
        DisplayGrade {
            auto_exposure: 1.0,
            exposure_min_ev: 0.0,
            exposure_max_ev: 0.0,
            ..Default::default()
        },
    )?;
    assert_eq!(pinned, base, "a zero EV window pins auto exposure to 1");
    let auto = draw(&mut view, DisplayGrade { auto_exposure: 1.0, ..Default::default() })?;
    assert_ne!(base, auto, "auto exposure must reach the picture");

    // A custom .cube LUT replaces the ACES volume and can be cleared again.
    let brightness = |bytes: &[u8]| {
        bytes
            .chunks_exact(4)
            .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
            .sum::<u64>()
    };
    let identity = crate::lut_cube::parse_cube(
        "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
    )?;
    view.set_color_lut(Some(&identity));
    assert_eq!(view.custom_lut, Some(2));
    let graded = draw(&mut view, DisplayGrade::default())?;
    assert!(
        brightness(&graded) * 2 > brightness(&base),
        "an identity LUT keeps the image: base {} graded {}",
        brightness(&base),
        brightness(&graded)
    );
    // Exercise both sides of the sRGB toe and a midtone. A pure
    // power pair would pass the identity check but not this one.
    let swatch = crate::lut_cube::parse_cube(&format!(
        "LUT_3D_SIZE 2\n{}", "0.02 0.06 0.5\n".repeat(8)
    ))?;
    view.set_color_lut(Some(&swatch));
    let codes = draw(&mut view, DisplayGrade::default())?;
    let center = (output[1] / 2 * output[0] + output[0] / 2) as usize * 4;
    eprintln!("sRGB LUT codes {:?}", &codes[center..center + 3]);
    for (channel, code) in [5, 15, 128].into_iter().enumerate() {
        assert!(codes[center + channel].abs_diff(code) <= 1);
    }
    let black = crate::lut_cube::parse_cube(&format!(
        "LUT_3D_SIZE 2\n{}",
        "0 0 0\n".repeat(8)
    ))?;
    view.set_color_lut(Some(&black));
    let dark = draw(&mut view, DisplayGrade::default())?;
    assert!(brightness(&dark) * 8 < brightness(&base), "a black LUT darkens");
    view.set_color_lut(None);
    assert_eq!(view.custom_lut, None);
    let restored = draw(&mut view, DisplayGrade::default())?;
    assert_eq!(restored, base, "clearing restores the ACES path");
    // An installed cube must not leak through the viewport grading switch.
    // Re-enabling it should not allocate a new LUT or lose the exported look.
    let aces = DisplayGrade { aces_sdr: true, ..Default::default() };
    let stock = draw(&mut view, aces)?;
    let mut inset = Viewport::new(&state);
    inset.show_grid = false;
    inset.temporal_aa = false;
    view.set_color_lut(Some(&black));
    inset.sync_color_lut(&view);
    let revision = inset.lut_revision;
    assert_eq!(draw(&mut inset, DisplayGrade::default())?, dark);
    assert_eq!(draw(&mut inset, DisplayGrade { bypass_custom_lut: true, ..aces })?, stock);
    inset.sync_color_lut(&view);
    assert_eq!(revision, inset.lut_revision);
    view.set_color_lut(Some(&identity));
    inset.sync_color_lut(&view);
    assert_eq!(draw(&mut inset, DisplayGrade::default())?, graded);
    view.set_color_lut(None);
    inset.sync_color_lut(&view);
    assert_eq!(draw(&mut inset, aces)?, stock);
    Ok(())
}

#[test]
#[ignore = "native GPU auto exposure and shutter/preview normalization"]
fn exposure_meter_uses_picture_and_normalized_samples() -> Result<()> {
    let state = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let mut view = Viewport::new(&state);
    view.show_grid = false;
    view.unlit = true;
    view.temporal_aa = false;
    view.sensor_aspect = Some(2.4);
    let size = [95, 79];
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0. };
    let mesh = view.upload(&Mesh {
        vertices: [[-20.,-20.,0.],[20.,-20.,0.],[0.,20.,0.]]
            .map(|position| Vertex { position, normal: [0.,0.,1.], color: [0.09;3] }).to_vec(),
        ..Mesh::default()
    });
    let scene = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
    let center = |v: &Viewport| -> Result<u8> {
        let rgba = pixels(v,size)?;
        Ok(rgba[((size[1]/2 * size[0] + size[0]/2)*4) as usize])
    };
    view.render(size, &camera, &scene);
    let manual = center(&view)?;
    assert!(view.meter.is_none());
    view.display_grade.auto_exposure = 1.;
    view.render(size, &camera, &scene);
    assert!(view.meter.is_some());
    let neutral = center(&view)?;
    assert!(neutral.abs_diff(118) <= 1, "18% gray should be sRGB 118, got {neutral}");
    for i in 0..4 {
        view.render_movie_sample(size, &camera, &scene, Some((i,4)));
    }
    assert!(center(&view)?.abs_diff(neutral) <= 1);
    view.temporal_aa = true;
    view.reprojected_taa = false;
    view.last_grade = None;
    for i in 0..4 {
        view.render(size, &camera, &scene);
        assert_eq!(view.taa_samples, i+1);
        assert!(center(&view)?.abs_diff(neutral) <= 1, "brightness changed on sample {i}");
    }
    view.temporal_aa = false;
    view.display_grade.exposure_max_ev = 0.;
    view.render(size, &camera, &scene);
    assert_eq!(center(&view)?, manual, "upper EV bound");
    view.display_grade.exposure_max_ev = 2.;
    view.exposure_ev = 2.;
    view.display_grade.exposure_min_ev = 0.;
    view.render(size, &camera, &scene);
    let bounded = center(&view)?;
    view.display_grade.auto_exposure = 0.;
    view.render(size, &camera, &scene);
    assert_eq!(center(&view)?, bounded, "lower EV bound");
    view.exposure_ev = 0.;
    view.render(size, &camera, &scene);
    assert_eq!(center(&view)?, manual, "stale adaptation after disabling");
    Ok(())
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn sharpen_changes_detail_not_solid_color_in_preview_and_shutter() -> Result<()> {
    let state = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let mut view = Viewport::new_capture(&state);
    view.show_grid = false;
    view.unlit = true;
    view.temporal_aa = false;
    let mut vertices = vec![];
    // A grayscale transition: chroma-only gain cannot sharpen this.
    for (left, right, value) in [(-10., 0., 0.21), (0., 10., 0.42)] {
        for [x,y] in [[left,-10.],[right,-10.],[right,10.],[left,-10.],[right,10.],[left,10.]] {
            vertices.push(Vertex { position: [x, y, 0.], normal: [0.,0.,1.], color: [value;3] });
        }
    }
    let mesh = view.upload(&Mesh { vertices, ..Mesh::default() });
    let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
    let size = [96,64];
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0. };
    let mut draw = |amount: f32, shutter: bool| -> Result<Vec<u8>> {
        view.display_grade.sharpen = amount;
        if shutter {
            for i in 0..4 { view.render_movie_sample(size, &camera, &instances, Some((i,4))); }
        } else {
            view.render(size, &camera, &instances);
        }
        pixels(&view, size)
    };
    for shutter in [false,true] {
        let off = draw(0., shutter)?;
        let on = draw(1., shutter)?;
        let channel = |p: &[u8], x: usize| i32::from(p[(32*96+x)*4]);
        let contrast = |p: &[u8]| channel(p,48) - channel(p,47);
        assert!(contrast(&on)>contrast(&off), "shutter={shutter} off={} on={}", contrast(&off), contrast(&on));
        for x in 0..96 {
            if !(46..=49).contains(&x) { assert_eq!(channel(&on,x), channel(&off,x)); }
        }
        assert_eq!(off, draw(0., shutter)?);
    }
    Ok(())
}
