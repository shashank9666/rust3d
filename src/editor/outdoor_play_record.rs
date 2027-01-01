use super::*;

#[cfg(test)]
#[path = "outdoor_play_fixture.rs"]
mod outdoor_play_fixture;

#[cfg(test)]
#[test]
#[ignore = "native wgpu and licensed outdoor assets; optionally records a playthrough"]
fn outdoor_course_walk_sprint_brake_and_check_asset_collision() -> anyhow::Result<()> {
    use crate::game_course::Shot;
    use egui::{Event, Key, Modifiers};
    let temporary = tempfile::tempdir()?;
    let output = std::env::var_os("RUST3D_OUTDOOR_RECORD").map(PathBuf::from);
    let root = output.as_deref().unwrap_or(temporary.path());
    let asset_var = std::env::var_os("RUST3D_OUTDOOR_ASSETS")
        .ok_or_else(|| anyhow::anyhow!("Set RUST3D_OUTDOOR_ASSETS to the licensed GLB directories/files"))?;
    let assets: Vec<_> = std::env::split_paths(&asset_var).collect();
    let frames = root.join("frames");
    if output.is_some() { std::fs::create_dir_all(&frames)?; }
    let project = outdoor_play_fixture::stage_outdoor(root, &assets)?;
    let course = Course {
        logic: None,
        title: "SUNRIDGE OUTPOST".into(), objective: "Reach the trail marker".into(), success: "Route complete".into(),
        spawn_eye: Vec3::new(0.,1.6,4.), spawn_look_at: Vec3::new(0.,1.1,-10.),
        goal: Vec3::new(0.,0.,-10.), goal_radius: 1.5, challenge: None, movement: None, footstep_gain: None,
        intro_blend_seconds: None, intro_blend_control: None, intro: vec![Shot { fov_deg: None,
            eye_from: Vec3::new(5.5,3.5,5.), eye_to: Vec3::new(2.,2.4,4.),
            look_at: Vec3::new(0.,0.8,-6.), seconds: 1.5,
        }],
        outro: vec![Shot { fov_deg: None,
            eye_from: Vec3::new(4.,2.4,-7.), eye_to: Vec3::new(2.8,2.9,-10.),
            look_at: Vec3::new(0.,0.8,-11.5), seconds: 1.3,
        }],
    };
    let level = project.root.clone();
    std::fs::write(level.join(Course::FILE), serde_json::to_vec_pretty(&course)?)?;
    std::fs::write(level.join("project-settings.re5.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "realtime": true, "temporal_aa": false, "msaa4": true, "occlusion": false,
        "screen_percent": null, "draw_distance": null, "fov": 57.0, "exposure": -0.15,
        "filmic": true, "aces_sdr": true, "contrast": 1.0, "saturation": 1.02,
        "vignette": 0.06, "bloom": 0.08, "bloom_threshold": 1.1,
    }))?)?;
    drop(project);
    let project = Project::open_existing(&level)?;
    let state = super::tests::offscreen_gpu()?;
    eprintln!("Outdoor gameplay adapter: {:?}", state.adapter.get_info());
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.chrome.performance.override_percent = Some(100);
    app.chrome.performance.shadow_tier = 5;
    app.chrome.performance.msaa4 = true;

    let prop = app.project.actors.iter().find(|a| a.physics.is_some() && a.scene.is_none())
        .ok_or_else(|| anyhow::anyhow!("No licensed gameplay obstacle was staged"))?;
    let (bounds_min, bounds_max) = Viewport::local_bounds(&app.meshes[prop.asset]).unwrap();
    let center = prop.transform().transform_point3((bounds_min + bounds_max) * 0.5);
    let landscape = app.project.physics_landscape().map(|(idx, _, terrain)| (terrain, app.project.actors[idx].transform()));
    let terrain_y = |x,z| app.project.physics_landscape().and_then(|(_, ground, terrain)| ground.height(terrain,x,z)).unwrap_or(0.);
    let eye_z = center.z + 4.;
    let start = Vec3::new(center.x, terrain_y(center.x, eye_z) + 1.6, eye_z);
    let mut collision = crate::gameplay::PlaySession::new(
        OrbitCamera { target: start - Vec3::Z, distance: 1., yaw: 0., pitch: 0., roll: 0. },
        [crate::physics::Body { transform: prop.transform(), bounds_min, bounds_max, settings: prop.physics.unwrap() }],
        landscape,
    );
    for _ in 0..100 { collision.tick(1./120., 0., 1., glam::Vec2::ZERO, false, true); }
    anyhow::ensure!(collision.feet().z > center.z + 0.20 && collision.feet().z < eye_z - 0.50,
        "Sprint should reach the imported obstacle but not cross it: {:?} vs {center:?}", collision.feet());
    eprintln!("Imported prop stopped sprint at {:?}; collider center {center:?}", collision.feet());

    app.start_play_test();
    anyhow::ensure!(app.play_test.is_some(), "{}", app.status.1);
    let ctx = egui::Context::default();
    theme(&ctx);
    const FPS: u32 = 24;
    let mut held = false;
    let mut walking = 0u32;
    let mut end_hold = 0;
    let mut phases = Vec::new();
    let mut speeds = Vec::new();
    for frame in 0..FPS*12 {
        let play = app.play_test.as_ref().unwrap();
        let phase = play.course.as_ref().unwrap().phase;
        let previous = play.session.feet();
        let mut events = Vec::new();
        if phase == Phase::Playing { walking += 1; }
        let sprint = phase == Phase::Playing && (19..43).contains(&walking);
        let mods = Modifiers { shift: sprint, ..Modifiers::NONE };
        let wants_walk = phase == Phase::Playing;
        if wants_walk != held {
            events.push(Event::Key {
                key: Key::W, physical_key: None, pressed: wants_walk, repeat: false, modifiers: mods,
            });
            held = wants_walk;
        }
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 440.))),
            time: Some(f64::from(frame) / f64::from(FPS)),
            predicted_dt: 1. / FPS as f32,
            modifiers: mods,
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
        let play = app.play_test.as_ref().unwrap();
        let phase = play.course.as_ref().unwrap().phase;
        if phase == Phase::Playing {
            let delta = play.session.feet() - previous;
            speeds.push((walking, Vec2::new(delta.x, delta.z).length() * FPS as f32));
        }
        phases.push(if sprint && phase == Phase::Playing { "Sprint".to_owned() } else { format!("{phase:?}") });
        if output.is_some() {
            let size = app.gpu.drawable_extent();
            let mut rgba = Vec::new();
            app.gpu.read_rgba(size, &mut None, &mut rgba)?;
            let mut image = image::RgbaImage::from_raw(size[0], size[1], rgba).unwrap();
            anyhow::ensure!(size[0] >= 640 && size[1] >= 360, "Capture gate too small: {size:?}");
            image::imageops::crop(&mut image, (size[0] - 640) / 2, (size[1] - 360) / 2, 640, 360)
                .to_image().save(frames.join(format!("frame_{frame:04}.png")))?;
        }
        if phase == Phase::Complete {
            end_hold += 1;
            if end_hold == 12 { break; }
        }
    }
    let max_speed = |start, end| speeds.iter().filter(|(frame,_)| (start..end).contains(frame))
        .map(|(_,speed)| *speed).fold(0_f32, f32::max);
    let (walk, sprint, brake) = (max_speed(12,18), max_speed(32,42), max_speed(51,64));
    let play = app.play_test.as_ref().unwrap();
    assert_eq!(play.course.as_ref().unwrap().phase, Phase::Complete, "Ended at {:?}", play.session.feet());
    assert!(walk > 3.5 && sprint > walk + 1.5 && brake < sprint - 1.0,
        "Walk {walk:.2}, sprint {sprint:.2}, returned walk {brake:.2}");
    eprintln!("Outdoor control verification: walk {walk:.2}, sprint {sprint:.2}, returned walk {brake:.2} m/s");
    if output.is_some() {
        std::fs::write(root.join("recording.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "fps": FPS, "frames": phases.len(), "phases": phases,
            "walk": walk, "sprint": sprint, "returned_walk": brake,
            "adapter": state.adapter.get_info().name, "project": level,
        }))?)?;
    }
    Ok(())
}

#[test]
#[ignore = "native wgpu and the existing CC0 Sunlit Trail project; writes two matched frames"]
fn native_outdoor_shadow_ab_for_saved_project() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use crate::project::SceneActor;
    let root = std::env::var_os("RUST3D_OUTDOOR_EXISTING").context("Set RUST3D_OUTDOOR_EXISTING")?;
    let dest = PathBuf::from(std::env::var_os("RUST3D_OUTDOOR_AB").context("Set RUST3D_OUTDOOR_AB")?);
    std::fs::create_dir_all(&dest)?;
    let state = super::tests::offscreen_gpu()?;
    let project = Project::open_existing(&PathBuf::from(root))?;
    let mut app = Editor::from_project(Viewport::new_capture(&state), project)?;
    let eye = Vec3::new(4.3, 2.9, 4.4);
    let target = Vec3::new(-0.6, 0.1, -6.);
    let delta = eye - target;
    let camera = OrbitCamera {
        target, distance: delta.length(), yaw: delta.x.atan2(delta.z),
        pitch: (delta.y / delta.length()).asin(), roll: 0.,
    };
    let actors = &app.project.actors;
    let objects = actors.iter().filter(|a| a.visible && a.scene.is_none())
        .map(|a| Instance { mesh: &app.meshes[a.asset], transform: a.transform(), selected: false })
        .collect::<Vec<_>>();
    assert!(objects.len() >= 3, "Expected Landscape and licensed props");
    let size = [640, 360];
    app.gpu.outdoor = app.project.outdoor;
    app.gpu.show_grid = false;
    app.gpu.msaa4 = true;
    app.gpu.fov_deg = 51.;
    app.gpu.display_grade = app.display_grade();
    let mut images = Vec::new();
    for live_shadows in [false, true] {
        let effects = actors.iter().filter(|a| a.visible).filter_map(|a| a.scene.map(|mut scene| {
            if let SceneActor::DirectionalLight(ref mut l) = scene { l.live_shadows = Some(live_shadows); }
            (scene, a.transform())
        })).collect::<Vec<_>>();
        app.gpu.set_scene_effects(effects.iter().map(|(a, m)| (a, *m)));
        app.gpu.apply_shadow_tier(5);
        app.gpu.render(size, &camera, &objects);
        let mut pixels = Vec::new();
        app.gpu.read_rgba(size, &mut None, &mut pixels)?;
        image::save_buffer(dest.join(if live_shadows { "sun-shadows.png" } else { "no-sun-shadows.png" }),
            &pixels, size[0], size[1], image::ColorType::Rgba8)?;
        images.push(pixels);
    }
    let darker = images[0].chunks_exact(4).zip(images[1].chunks_exact(4))
        .filter(|(a, b)| a[1] > b[1].saturating_add(8)).count();
    eprintln!("Sunlit Trail: {darker} pixels darkened >8 green codes with shadows; adapter {:?}",
        state.adapter.get_info());
    assert!(darker > 50, "Outdoor land and props must receive directional shadows");
    Ok(())
}
