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
            .join("fixtures/import/material-panels.glb"),
    )?;
    let mesh = view.upload(&model);
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4.5, yaw: 0., pitch: 0. };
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
    Ok(())
}
