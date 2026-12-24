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
    Ok(())
}
