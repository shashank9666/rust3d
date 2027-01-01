//! Native editor proof with real key events and full viewport + HUD capture.
use super::*;
use crate::game_course::{Challenge, Interaction, Movement, Noise, Shot, SuccessMotion};
use egui::{Event, Key, Modifiers};

#[path = "horror_level_fixture.rs"]
mod horror_level_fixture;

#[test]
#[ignore = "needs native Vulkan and the credited Last Shift assets in RUST3D_HORROR_ASSETS"]
fn horror_sprint_is_heard_then_quiet_retry_escapes() -> anyhow::Result<()> {
    let assets = PathBuf::from(std::env::var_os("RUST3D_HORROR_ASSETS")
        .ok_or_else(|| anyhow::anyhow!("RUST3D_HORROR_ASSETS not set"))?);
    let temporary = tempfile::tempdir()?;
    let recording = std::env::var_os("RUST3D_HORROR_RECORD").map(PathBuf::from);
    let root = recording.as_deref().unwrap_or(temporary.path());
    std::fs::create_dir_all(root)?;
    let frames = root.join("frames");
    if recording.is_some() { std::fs::create_dir_all(&frames)?; }
    let existing = std::env::var_os("RUST3D_HORROR_PROJECT").map(PathBuf::from);
    let level = match existing {
        Some(ref path) => path.clone(),
        None => horror_level_fixture::stage_horror_level(root, &assets)?.root,
    };
    let step = |x, z, objective: &str, prompt: &str| Interaction {
        center: Vec3::new(x, 0., z), radius: 1.62,
        objective: objective.into(), prompt: prompt.into(),
    };
    let course = Course {
        logic: None,
        title: "LAST SHIFT".into(),
        objective: "Reach the exit. Do not let it hear you.".into(),
        success: "Escaped the service tunnel".into(),
        spawn_eye: Vec3::new(0., 1.6, 3.5),
        spawn_look_at: Vec3::new(0., 1.6, -8.),
        goal: Vec3::new(0., 0., -10.5),
        goal_radius: 1.0,
        movement: Some(Movement { walk_mps: 1.65, sprint_mps: 4.0 }),
        footstep_gain: Some(0.72),
        challenge: Some(Challenge {
            seconds: 14.,
            steps: vec![
                step(2.05, 1.4, "Reset the alarm relay", "Reset alarm relay"),
                step(-2.05, -5.5, "Restore exit power. Walk quietly.", "Throw breaker"),
            ],
            exit_prompt: "Open the exit".into(),
            focus_height: None,
            failed: "Lockdown. You ran out of time.".into(),
            success_motion: Some(SuccessMotion { actor: "Exit shutter".into(), offset: Vec3::Y * 2.42, seconds: 0.68 }),
            noise: Some(Noise {
                exposure_seconds: 0.68, recovery_per_second: 0.65,
                failure: "Something heard you running.".into(),
            }),
        }),
        intro_blend_seconds: None, intro_blend_control: None, intro: vec![Shot { fov_deg: None,
            eye_from: Vec3::new(-0.8, 1.83, 4.2), eye_to: Vec3::new(0., 1.6, 3.5),
            look_at: Vec3::new(0., 1.5, -7.), seconds: 0.85,
        }],
        outro: vec![Shot { fov_deg: None,
            eye_from: Vec3::new(0., 1.6, -9.6), eye_to: Vec3::new(0., 1.65, -10.1),
            look_at: Vec3::new(0., 1.42, -12.9), seconds: 1.15,
        }],
    };
    if existing.is_none() {
        std::fs::write(level.join(Course::FILE), serde_json::to_vec_pretty(&course)?)?;
        std::fs::write(level.join("project-settings.re5.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "realtime": true, "temporal_aa": false, "msaa4": true, "occlusion": false,
        "screen_percent": null, "draw_distance": null, "fov": 63.0, "exposure": 0.1,
        "filmic": true, "aces_sdr": true, "contrast": 1.02, "saturation": 0.93,
        "vignette": 0.14, "bloom": 0.10, "bloom_threshold": 1.2,
        }))?)?;
    }
    let project = Project::open_existing(&level)?;
    let gpu = crate::editor::tests::offscreen_gpu()?;
    eprintln!("Last Shift GPU: {:?}", gpu.adapter.get_info());
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.chrome.performance.msaa4 = recording.is_some();
    app.chrome.performance.override_percent = Some(if recording.is_some() { 100 } else { 25 });
    app.chrome.performance.shadow_tier = if recording.is_some() { 4 } else { 0 };
    app.start_play_test();
    anyhow::ensure!(app.play_test.is_some(), "{}", app.status.1);
    let ctx = egui::Context::default();
    theme(&ctx);
    const SIZE: [u32; 2] = [768, 432];
    const FPS: u32 = 20;
    let key = |key, pressed, modifiers| Event::Key {
        key, physical_key: None, pressed, repeat: false, modifiers,
    };
    let mut walk = false;
    let mut strafe_left = false;
    let mut strafe_right = false;
    let mut e_held = false;
    let mut failed = 0;
    let mut complete = 0;
    let mut retried = false;
    let mut release_retry = false;
    let mut decoded_phases = Vec::new();
    let mut quiet_interactions = Vec::new();
    let mut prompt_hold = 0;
    let mut premature_exit_tested = false;
    for frame in 0..FPS * 26 {
        let play = app.play_test.as_ref().unwrap();
        let run = play.course.as_ref().unwrap();
        let phase = run.phase;
        let feet = play.session.feet();
        let prompt = run.interaction_prompt(feet, |target| play.session.can_focus(target)).map(str::to_owned);
        let sprint = !retried && run.remaining().is_some() && phase == Phase::Playing;
        let modifiers = Modifiers { shift: sprint, ..Modifiers::NONE };
        let mut events = Vec::new();
        if release_retry {
            events.push(key(Key::R, false, modifiers));
            release_retry = false;
        }
        if phase == Phase::Failed {
            assert_eq!(run.failure_text(), Some("Something heard you running."));
            failed += 1;
            if failed == 17 {
                events.push(key(Key::R, true, modifiers));
                retried = true;
                release_retry = true;
                prompt_hold = 0;
            }
        }
        let mut interact = false;
        if let Some(ref label) = prompt {
            prompt_hold += 1;
            if prompt_hold >= 6 {
                interact = true;
                prompt_hold = 0;
                if retried { quiet_interactions.push(label.clone()); }
            }
        } else {
            prompt_hold = 0;
        }
        if phase == Phase::Playing && !premature_exit_tested {
            // E at spawn must not activate the reset relay or start the timer.
            assert!(prompt.is_none());
            premature_exit_tested = true;
            interact = true;
        }
        let (target_x, target_z) = match run.objective() {
            "Reset the alarm relay" => (1.06, 1.4),
            "Restore exit power. Walk quietly." => (-1.04, -5.5),
            _ => (0., -10.5),
        };
        let moving = phase == Phase::Playing && prompt.is_none();
        let left = moving && feet.x > target_x + 0.16;
        let right = moving && feet.x < target_x - 0.16;
        if left != strafe_left { events.push(key(Key::A, left, modifiers)); strafe_left = left; }
        if right != strafe_right { events.push(key(Key::D, right, modifiers)); strafe_right = right; }
        let wants_walk = moving && feet.z > target_z + 0.1;
        if wants_walk != walk {
            walk = wants_walk;
            events.push(key(Key::W, walk, modifiers));
        }
        if e_held {
            events.push(key(Key::E, false, modifiers));
        }
        if interact { events.push(key(Key::E, true, modifiers)); }
        e_held = interact;
        let result = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(SIZE[0] as f32, SIZE[1] as f32))),
            time: Some(f64::from(frame) / f64::from(FPS)),
            predicted_dt: 1. / FPS as f32,
            modifiers,
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
        let run = app.play_test.as_ref().unwrap().course.as_ref().unwrap();
        decoded_phases.push(format!("{:?}", run.phase));
        if recording.is_some() {
            crate::editor::tests::snapshot(&gpu, &ctx, result.shapes, result.textures_delta,
                SIZE, frames.join(format!("frame_{frame:04}.png")))?;
        }
        if run.phase == Phase::Complete {
            complete += 1;
            if complete >= 12 { break; }
        }
    }
    anyhow::ensure!(failed == 17 && retried && complete >= 12,
        "Did not verify failure, retry, and escape: {failed}/{retried}/{complete}, feet {:?}",
        app.play_test.as_ref().unwrap().session.feet());
    let shutter = app.project.actors.iter().find(|a| a.name == "Exit shutter").unwrap();
    assert_eq!(shutter.position, Vec3::ZERO, "Play Test must not modify authored shutter");
    assert!(app.play_test.as_ref().unwrap().course.as_ref().unwrap().success_offset().y > 2.4);
    assert_eq!(quiet_interactions, ["Reset alarm relay", "Throw breaker", "Open the exit"]);
    if recording.is_some() {
        std::fs::write(root.join("recording.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "project": level, "resolution": SIZE, "fps": FPS, "frames": decoded_phases.len(),
            "adapter": gpu.adapter.get_info().name, "phases": decoded_phases,
            "quiet_interactions": quiet_interactions,
        }))?)?;
    }
    eprintln!("Last Shift: sprint failure, R retry, three quiet actions, and escape verified ({} frames).", decoded_phases.len());
    Ok(())
}
