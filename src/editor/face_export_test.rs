//! Test the actual Face inputs, shared preview sampler and movie worker.
use super::*;
use crate::{
    editor::{commands::Action, tests::offscreen_gpu_preferred, theme},
    project::Project,
    rig::face_bones::{self, Channel::*},
};
use glam::Vec3;

#[path = "face_layers_test.rs"]
mod layers;

// Inspect the movie worker's pose sampler without constructing render meshes.
// The separate start_movie calls below exercise real output.
fn pose_snapshot(app: &Editor) -> MovieScene {
    MovieScene {
        actors: app.project.actors.clone(),
        meshes: vec![],
        rigs: movie_rigs(&app.project),
        sequence: app.project.sequence.clone(),
        blueprint: app.project.blueprint.clone(),
        widget_blueprint: Default::default(),
        camera: app.camera,
        view: app.free_view_config(),
        exposure_ev: 0.,
        display_grade: Default::default(),
        outdoor: false,
        unlit: false,
        cinematic_shadows: false,
        ambient_occlusion: false,
        baked_shadow: None, room_lighting: None,
        environment: None,
        dents: Default::default(),
        physics: Default::default(),
        physics_ground: None,
        dialogue: None,
        captions: None,
    }
}

#[test]
#[ignore = "native wgpu adapter required"]
fn auto_blink_and_camera_gaze_match_viewport_and_movie_samples() -> Result<()> {
    use crate::{mouth::Face, rig::face_bones::EyeMotion};
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Eye Motion adapter: {:?}", gpu.adapter.get_info());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("eye-motion.vrm");
    face_bones::test_avatar(&file)?;
    let mut project = Project::open(dir.path())?;
    let asset = project.import(&file)?;
    let actor = project.place(asset)?;
    project.actors[actor].eye_motion = Some(EyeMotion {
        blink: false, interval: 1., close: 0.125, hold: 0.125,
        open: 0.25, camera: false, strength: 0.8,
    });
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.camera.target = Vec3::new(0.4, 0.6, 0.);
    app.camera.distance = 2.;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720., 500.))),
            events,
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.eye_motion_menu(ui, actor, 0));
        });
    };
    for id in ["test-eye-camera", "test-eye-auto-blink"] {
        draw(&mut app, vec![]);
        let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id))).unwrap().center();
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    }
    let settings = app.project.actors[actor].eye_motion.unwrap();
    assert!(settings.camera && settings.blink);
    let movie = pose_snapshot(&app);
    for frame in [27, 0, 35, 27] {
        app.transport.seek(frame);
        app.refresh_rig_poses(None);
        let posed = &app.posed_meshes[&actor];
        let sample = movie.rig_pose_at(actor, &posed.rig, frame as f32, Mat4::IDENTITY);
        assert_eq!(posed.sample, sample);
        assert!(sample.eye_target.is_some());
        if frame == 27 { assert_eq!(sample.face[Face::Blink.slot()], 1.); }
    }
    let previous = app.posed_meshes[&actor].sample;
    app.camera.yaw += 0.7;
    app.refresh_rig_poses(None);
    assert_ne!(app.posed_meshes[&actor].sample.eye_target, previous.eye_target);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter and FFmpeg required"]
fn eye_jaw_keys_reach_sequencer_and_export_without_a_body_track() -> Result<()> {
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Face controls adapter: {:?}", gpu.adapter.get_info());
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let file = dir.path().join("face.vrm");
    face_bones::test_avatar(&file)?;
    let asset = project.import(&file)?;
    let actor = project.place(asset)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.select_actor(actor);
    app.show_sequencer = true;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720., 512.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.face_keys_menu(ui, actor, app.transport.frame());
                });
            },
        );
    };
    let gesture = |app: &mut Editor, channel: face_bones::Channel, button: &str, drag: f32| {
        for _ in 0..2 {
            draw(app, vec![]);
        }
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("face-bone", channel, button))))
            .unwrap();
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let start = rect.center();
        draw(
            app,
            vec![egui::Event::PointerMoved(start), event(start, true)],
        );
        let offset = egui::vec2(drag, 0.);
        // Overshoot the limit, stay clamped for a tick and then reverse
        // without releasing. Undo must still remove this entire drag.
        for t in [0.4, 0.8, 1.2, 1.35, 0.8, 1.] {
            draw(app, vec![egui::Event::PointerMoved(start + offset * t)]);
        }
        draw(app, vec![event(start + offset, false)]);
    };
    assert!(!app.edit_face_bone(actor, EyeYaw, 0, Some(16.), false));
    assert!(!app.edit_face_bone(actor, JawOpen, 0, Some(f32::NAN), false));
    assert!(!app.edit_face_bone(actor, JawOpen, 240, Some(12.), false));
    app.transport.seek(0);
    gesture(&mut app, EyeYaw, "key", 0.);
    assert_eq!(app.project.actors[actor].face_bone_keys[&EyeYaw][&0], 0.);
    app.transport.seek(2);
    gesture(&mut app, EyeYaw, "input", 160.);
    let yaw = app.project.actors[actor].face_bone_keys[&EyeYaw][&2];
    assert!((10.0..=15.0).contains(&yaw), "dragged yaw {yaw}");
    app.run_command(&ctx, Action::Undo);
    assert!(!app.project.actors[actor].face_bone_keys[&EyeYaw].contains_key(&2));
    app.run_command(&ctx, Action::Redo);
    assert_eq!(app.project.actors[actor].face_bone_keys[&EyeYaw][&2], yaw);
    app.transport.seek(4);
    gesture(&mut app, EyeYaw, "zero", 0.);
    gesture(&mut app, JawOpen, "key", 0.);
    app.transport.seek(6);
    gesture(&mut app, JawOpen, "input", 290.);
    let jaw = app.project.actors[actor].face_bone_keys[&JawOpen][&6];
    assert!((18.0..=30.0).contains(&jaw), "dragged jaw {jaw}");
    gesture(&mut app, JawOpen, "delete", 0.);
    assert!(!app.project.actors[actor].face_bone_keys[&JawOpen].contains_key(&6));
    app.run_command(&ctx, Action::Undo);
    assert_eq!(app.project.actors[actor].face_bone_keys[&JawOpen][&6], jaw);
    app.transport.seek(8);
    gesture(&mut app, JawOpen, "zero", 0.);
    assert!(app.save());
    let reopened = Project::open_existing(dir.path())?;
    assert_eq!(
        reopened.actors[actor].face_bone_keys,
        app.project.actors[actor].face_bone_keys
    );
    let mut app = Editor::from_project(Viewport::new(&gpu), reopened)?;
    app.show_sequencer = true;
    app.camera = OrbitCamera {
        target: Vec3::Y * 0.8,
        distance: 3.,
        yaw: 0.,
        pitch: 0.,
        roll: 0.,
    };
    let movie = pose_snapshot(&app);
    let rig = movie.rigs[actor]
        .as_ref()
        .context("missing face-only movie rig")?;
    let fps = movie.sequence.fps;
    for frame in [8, 0, 1, 2, 3, 4, 5, 6, 7] {
        app.transport.seek(frame);
        app.refresh_rig_poses(Some(actor));
        let sample = app.posed_meshes[&actor].sample;
        assert_eq!(
            sample,
            movie.rig_pose_at(actor, rig, frame as f32, Mat4::IDENTITY)
        );
        match frame {
            0 | 4 | 8 => assert_eq!(sample.face_angles, [0.; 3]),
            2 => assert_eq!(sample.face_angles, [yaw, 0., 0.]),
            6 => assert_eq!(sample.face_angles, [0., 0., jaw]),
            _ => {}
        }
        if frame > 0 {
            app.transport.seek(frame - 1);
            app.transport.play();
            app.transport.tick(1.001 / fps as f32, fps);
            assert_eq!(app.transport.frame(), frame);
            app.refresh_rig_poses(Some(actor));
            assert_eq!(app.posed_meshes[&actor].sample, sample);
            app.transport.pause();
        }
    }
    let opts = Options::new(dir.path(), "eyes-jaw.mp4", [320, 180], 0, 8)?;
    app.start_movie(opts.clone(), &ctx)?;
    let deadline = Instant::now() + Duration::from_secs(240);
    while app.movie.job.is_some() && Instant::now() < deadline {
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
        std::thread::sleep(Duration::from_millis(25));
    }
    ensure!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
    let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let result = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(&opts.path)
        .args(["-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stride = 320 * 180 * 3;
    assert_eq!(result.stdout.len(), 9 * stride);
    let frame = |i: usize| &result.stdout[i * stride..(i + 1) * stride];
    // Only the eye joints move at frame 2 and only the jaw at frame 6.
    // Ignore low-level H.264 residuals on a nominally still image.
    let changed = |a, b| {
        frame(a)
            .chunks_exact(3)
            .zip(frame(b).chunks_exact(3))
            .filter(|(x, y)| (0..3).any(|j| x[j].abs_diff(y[j]) > 32))
            .count()
    };
    let eyes = changed(0, 2);
    let jaw = changed(4, 6);
    let still = changed(0, 8);
    eprintln!("Decoded 9 frames. Pixels changed: eye {eyes}, jaw {jaw}, neutral {still}");
    assert!(eyes > still + 25 && jaw > still + 25);
    Ok(())
}
