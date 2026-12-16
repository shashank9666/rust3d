//! Matched locked viewport and movie capture of a rack focus and a rail shot.
use super::*;
use crate::{
    editor::commands::Action,
    mesh::{Mesh, Vertex},
    project::{CineLens, SceneActor},
    sequence::Pose,
};

const CUT: u32 = 8;
const END: u32 = 56;

fn charts(path: &Path, sensor_height_mm: f32) -> Result<()> {
    let mut mesh = Mesh::default();
    // Put alternating grey stripes on separate focal planes. Choose their
    // world size from the lens so each stripe projects to six pixels.
    let mut card = |left: u32, width: u32, depth: f32, color: f32| {
        let unit = depth * sensor_height_mm / (60. * SIZE[1] as f32);
        let x = (left as f32 - SIZE[0] as f32 * 0.5) * unit;
        let w = width as f32 * unit;
        let y = 45. * unit;
        let z = -depth;
        for position in [[x,-y,z],[x+w,-y,z],[x+w,y,z],[x,-y,z],[x+w,y,z],[x,y,z]] {
            mesh.vertices.push(Vertex { position, normal: [0., 0., 1.], color: [color; 3] });
        }
    };
    for (start, depth) in [(288, 2.), (768, 9.)] {
        for i in 0..36 {
            card(start + 6 * i, 6, depth, if i % 2 == 0 { 0.4 } else { 0.035 });
        }
    }
    card(557, 166, 9., 0.18);
    crate::model_export::write(path, &mesh)
}

fn sample(pixels: &[u8], x: u32) -> u8 {
    pixels[((SIZE[1] / 2 * SIZE[0] + x) * 4) as usize]
}

fn modulation(pixels: &[u8], start: u32) -> i32 {
    let (mut bright, mut dark) = (0, 0);
    for i in (4..32).step_by(2) {
        bright += i32::from(sample(pixels, start + 6 * i + 3));
        dark += i32::from(sample(pixels, start + 6 * (i + 1) + 3));
    }
    (bright - dark) / 14
}

#[test]
#[ignore = "native high-performance GPU; locked viewport, depth of field, and PNG export"]
fn cine_rack_focus_rail_exposure_and_cut_match_after_reopen() -> Result<()> {
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Cine camera adapter: {:?}", gpu.adapter.get_info());
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(&dir.path().join("project"))?;
    let lens = CineLens { unconstrained: true, ..Default::default() };
    let path = dir.path().join("focus-charts.glb");
    charts(&path, lens.sensor_height_mm)?;
    let mesh = project.import(&path)?;
    project.place(mesh)?;
    let near = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    let rail = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    for (index, focal, aperture, focus, ev) in [
        (near, 60., 1.2, 2., None),
        (rail, 45., 3.4, 9., Some(1.)),
    ] {
        let Some(SceneActor::CineCamera(camera)) = &mut project.actors[index].scene else { unreachable!() };
        // The rail camera is a legacy camera without an authored filmback; its focal keys supply one.
        camera.lens = (index == near).then_some(lens);
        camera.fov_deg = lens.vertical_fov(focal);
        camera.aperture = aperture;
        camera.focus_distance = focus;
        camera.depth_of_field = index == near;
        camera.exposure_ev = ev;
    }
    project.actors[near].lens_keys.focus = [(1, 2.), (7, 9.)].into();
    project.actors[rail].lens_keys.focal = [(CUT, 45.), (END, 55.)].into();
    let start = Pose::capture(&project.actors[rail]);
    let middle = Pose { position: Vec3::new(0.04, 0.02, 0.01), ..start };
    let end = Pose { position: Vec3::new(0.26, 0.05, 0.05), ..start };
    for (frame, pose) in [(CUT, start), (34, middle), (END, end)] {
        project.sequence.key(rail, frame, pose)?;
    }
    project.sequence.set_cut(1, near, &project.actors)?;
    project.sequence.set_cut(CUT, rail, &project.actors)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.show_sequencer = true;
    app.select_actor(rail);
    let ctx = egui::Context::default();
    theme(&ctx);

    app.fit_camera_rail_speed(rail);
    assert_eq!(app.project.sequence.tracks[&rail].len(), 3);
    let knot = *app.project.sequence.tracks[&rail].keys().nth(1).unwrap();
    assert!(knot < 28, "shorter rail segment needs less time: {knot}");
    assert_eq!(app.project.sequence.tracks[&rail][&knot].position, middle.position);
    assert_eq!(app.project.actors[rail].lens_keys.focal[&END], 55.);
    app.run_command(&ctx, Action::Undo);
    assert!(app.project.sequence.tracks[&rail].contains_key(&34));
    app.run_command(&ctx, Action::Redo);
    assert!(app.project.sequence.tracks[&rail].contains_key(&knot));

    // Author the keyed exposure through the real Lens menu, then undo/redo.
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 500.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.lens_keys_menu(ui, rail, CUT));
        });
    };
    draw(&mut app, vec![]);
    let key = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-exposure-key")))
        .context("Exposure key button")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(key), egui::Event::PointerButton {
            pos: key, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }]);
    }
    assert_eq!(app.project.actors[rail].lens_keys.exposure[&CUT], 1.);
    app.run_command(&ctx, Action::Undo);
    assert!(app.project.actors[rail].lens_keys.exposure.is_empty());
    app.run_command(&ctx, Action::Redo);
    assert_eq!(app.project.actors[rail].lens_keys.exposure[&CUT], 1.);
    // A key wins over the saved camera EV, but the latter remains authored.
    let Some(SceneActor::CineCamera(camera)) = &mut app.project.actors[rail].scene else { unreachable!() };
    camera.exposure_ev = Some(2.);
    app.project.actors[rail].lens_keys.exposure.insert(END, -1.);
    assert!(app.save());
    let root = app.project.root.clone();
    let mut app = Editor::from_project(app.gpu, Project::open_existing(&root)?)?;
    app.select_actor(rail);
    app.gpu.unlit = true;
    app.set_project_display(-1., Default::default());

    let seq = &app.project.sequence;
    let steps = (0..2 * (END - CUT)).map(|i| {
        let pos = |f| seq.sample_subframe(rail, f).unwrap().position;
        let t = CUT as f32 + i as f32 * 0.5;
        pos(t).distance(pos(t + 0.5))
    });
    let (low, high) = steps.fold((f32::INFINITY, 0_f32), |(lo, hi), d| (lo.min(d), hi.max(d)));
    assert!(low > 0. && high / low < 1.12, "rail half-frame travel: {low}..{high} m");
    assert_eq!(seq.cut_at(CUT), Some(rail));
    assert_eq!(app.project.actors[rail].lens_keys.exposure[&CUT], 1.);
    assert!(matches!(app.project.actors[rail].scene, Some(SceneActor::CineCamera(c)) if c.exposure_ev == Some(2.)));

    let opts = Options::for_format(dir.path(), "Cine Camera", SIZE, 1, 9, ExportFormat::PngSequence)?;
    let scene = app.movie_snapshot(&opts)?;
    let mut capture = Viewport::new_capture(&gpu);
    let output = render_png_sequence(&scene, &mut capture, &opts, &Progress::default(), SIZE)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let near_frame = preview(&mut app, &ctx, 1, false)?;
    assert_eq!(app.gpu.exposure_ev, -1.);
    check(&near_frame, &pixels(&output, 1)?, 1, "near focus preview/export")?;
    let sharp_near = modulation(&near_frame, 288);
    let soft_far = modulation(&near_frame, 768);
    let rack = preview(&mut app, &ctx, 7, false)?;
    check(&rack, &pixels(&output, 7)?, 7, "far focus preview/export")?;
    let soft_near = modulation(&rack, 288);
    let sharp_far = modulation(&rack, 768);
    assert!(sharp_near > soft_near + 25 && sharp_far > soft_far + 25,
        "rack focus moved real detail: near {sharp_near}->{soft_near}, far {soft_far}->{sharp_far}");
    let post_cut = preview(&mut app, &ctx, CUT, false)?;
    check(&post_cut, &pixels(&output, CUT)?, CUT, "first bright rail frame")?;
    assert_eq!(app.gpu.exposure_ev, 1.);
    assert!(app.gpu.focus_blur.is_none());
    assert_eq!(app.gpu.sensor_aspect, CineLens::default().gate_aspect());
    assert!((app.gpu.fov_deg - lens.vertical_fov(45.)).abs() < 1e-5);
    let (before, after) = (sample(&rack, 640), sample(&post_cut, 640));
    assert!(before > 20 && after > before.saturating_add(40), "gray card exposure: {before}->{after}");
    let _ = ctx.run(egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720., 520.))),
        ..Default::default()
    }, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| app.animation_preview(ui));
    });
    let monitor = app.animation_workspace.preview.as_ref().context("detached camera monitor")?;
    assert_eq!(monitor.exposure_ev, 1.);
    assert_eq!(monitor.fov_deg, app.gpu.fov_deg);
    assert_eq!(monitor.sensor_aspect, app.gpu.sensor_aspect);

    // Next-shot shutters must not inherit outgoing exposure or focus; compare
    // a warm capture spanning the cut with an isolated capture of the next shot.
    let mut warm = opts.clone();
    warm.path = dir.path().join("warm");
    warm.first = CUT - 1;
    warm.last = CUT;
    warm.shutter.samples = 4;
    let warm = render_png_sequence(&scene, &mut capture, &warm, &Progress::default(), SIZE)?;
    let mut cold = opts.clone();
    cold.path = dir.path().join("cold");
    cold.first = CUT;
    cold.last = CUT;
    cold.shutter.samples = 4;
    drop(capture);
    let mut capture = Viewport::new_capture(&gpu);
    let cold = render_png_sequence(&scene, &mut capture, &cold, &Progress::default(), SIZE)?;
    check(&pixels(&warm, CUT)?, &pixels(&cold, CUT)?, CUT, "cine camera cut shutter")?;

    let between = (CUT as f32 + END as f32) * 0.5 + 0.5;
    scene.render(&mut capture, [64, 64], between as u32, between, None)?;
    let expected_ev = 1. - (between - CUT as f32) * 2. / (END - CUT) as f32;
    assert!((capture.exposure_ev - expected_ev).abs() < 1e-6);
    assert!((capture.fov_deg - lens.vertical_fov(50. + 5. / (END - CUT) as f32)).abs() < 1e-5);

    eprintln!("rail knot 34 -> {knot}, half-frame travel {:.2}–{:.2} mm; near detail {sharp_near}->{soft_near}, far {soft_far}->{sharp_far}; 2 EV card {before}->{after}",
        low * 1000., high * 1000.);
    Ok(())
}
