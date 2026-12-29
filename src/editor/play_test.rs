//! Dedicated editor entry point for the disposable game preview.
use super::*;
use crate::game_course::{Course, Phase, Run};

pub(super) struct PlayTest {
    session: crate::gameplay::PlaySession,
    old_view_mode: crate::viewport::ViewMode,
    fov: f32,
    course: Option<Run>,
    success_actor: Option<usize>,
    camera_sway: bool,
    footsteps: Option<crate::audio::steps::StepPlayer>,
}

impl Editor {
    pub(super) fn start_play_test(&mut self) {
        if self.play_test.is_some() { return; }
        let (view, config) = self.displayed_view();
        let course = match Course::load(&self.project.root) {
            Ok(course) => course,
            Err(error) => {
                self.status = (false, format!("Play Test: {error:#}"));
                return;
            }
        };
        let mut success_actor = None;
        if let Some(target) = course.as_ref().and_then(|c| c.challenge.as_ref())
            .and_then(|c| c.success_motion.as_ref()) {
            let mut matches = self.project.actors.iter().enumerate().filter(|(_, a)|
                a.visible && a.scene.is_none() && a.name == target.actor);
            success_actor = matches.next().map(|(index, _)| index);
            if success_actor.is_none() || matches.next().is_some() {
                self.status = (false, format!("Play Test: success motion needs one visible mesh named {}", target.actor));
                return;
            }
        }
        let view = course.as_ref().map_or(view, Course::spawn);
        let landscape = self.project.physics_landscape().map(|(index, _, terrain)| {
            (terrain, self.project.actors[index].transform())
        });
        let collision = self.project.actors.iter().filter_map(|actor| {
            if self.project.assets.get(actor.asset)?.builtin == Some(crate::project::Builtin::Landscape) {
                return None;
            }
            let settings = actor.physics.filter(|s| !s.enabled && actor.visible && actor.scene.is_none())?;
            let (bounds_min, bounds_max) = Viewport::local_bounds(self.meshes.get(actor.asset)?)?;
            Some(crate::physics::Body {
                transform: actor.transform(), bounds_min, bounds_max, settings,
            })
        });
        let mut session = crate::gameplay::PlaySession::new(view, collision, landscape);
        let movement = course.as_ref().and_then(|c| c.movement);
        if let Some(pace) = movement { session.set_pace(pace.walk_mps, pace.sprint_mps); }
        let camera_sway = movement.is_some();
        session.set_camera_sway(camera_sway);
        let footsteps = course.as_ref().and_then(|c| c.footstep_gain)
            .filter(|gain| *gain > 0.).map(crate::audio::steps::StepPlayer::new);
        self.transport.pause();
        self.dialogue_preview.stop();
        self.play_test = Some(PlayTest { session, old_view_mode: self.gpu.active_view_mode(), fov: config.fov_deg, course: course.map(Run::new), success_actor, camera_sway, footsteps });
        self.gpu.set_view_mode(crate::viewport::ViewMode::Lit);
    }

    pub(super) fn stop_play_test(&mut self) {
        if let Some(play) = self.play_test.take() {
            self.gpu.set_view_mode(play.old_view_mode);
        }
    }

    pub(super) fn draw_play_test(&mut self, ctx: &egui::Context) {
        self.draw_play_session(ctx, false);
    }

    pub(super) fn draw_play_session(&mut self, ctx: &egui::Context, standalone: bool) {
        use egui::{Key, PointerButton};
        if self.play_test.is_none() { return; }
        self.tick_environment_probe(ctx);
        let Some(mut play) = self.play_test.take() else { return; };
        let mut stop = ctx.input(|i| i.key_pressed(Key::Escape));
        egui::TopBottomPanel::top("play-test-toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if !standalone { ui.strong("Play Test"); }
                stop |= ui.button(if standalone { "Quit (Esc)" } else { "Stop (Esc)" }).clicked();
                let retry = play.course.as_ref().is_some_and(|r| r.phase == Phase::Failed)
                    && ctx.input(|i| i.focused && i.key_pressed(Key::R));
                let restart = ui.button("Restart (R after failure)").clicked();
                if retry || restart {
                    play.session.reset();
                    if let Some(run) = &mut play.course { run.restart(); }
                    if let Some(audio) = &mut play.footsteps { audio.stop(); }
                }
                ui.label("WASD: walk · Shift: sprint · Right-drag: look · Space: jump");
                if ui.checkbox(&mut play.camera_sway, "Camera sway")
                    .on_hover_text("Disable step-driven camera motion without changing movement").changed() {
                    play.session.set_camera_sway(play.camera_sway);
                }
            });
            if let Some(run) = &play.course {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&run.course.title);
                    if run.course.challenge.is_some() { ui.label("E: interact"); }
                    ui.strong(match run.phase {
                        Phase::Intro => "Intro · Enter to skip",
                        Phase::Playing => run.objective(),
                        Phase::Outro | Phase::Complete => &run.course.success,
                        Phase::Failed => run.failure_text().unwrap_or("Try again"),
                    });
                    if let Some(audio) = &mut play.footsteps {
                        let toggle = ui.add_enabled(cfg!(windows) && audio.error.is_none(),
                            egui::Checkbox::new(&mut audio.enabled, "Footsteps"));
                        let toggle = toggle.on_disabled_hover_text(audio.error.as_deref()
                            .unwrap_or("Native footstep output currently requires Windows"));
                        if toggle.changed() && !audio.enabled { audio.stop(); }
                    }
                });
            }
        });
        if stop {
            if standalone { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
            self.gpu.set_view_mode(play.old_view_mode);
            ctx.request_repaint();
            return;
        }

        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::drag());
            let focused = ctx.input(|i| i.focused);
            if focused {
                ctx.input(|i| {
                    let mods = i.modifiers;
                    let enabled = !mods.ctrl && !mods.command && !mods.alt;
                    let held = |a, b| enabled && (i.key_down(a) || i.key_down(b));
                    let x = f32::from(held(Key::D, Key::ArrowRight)) - f32::from(held(Key::A, Key::ArrowLeft));
                    let z = f32::from(held(Key::W, Key::ArrowUp)) - f32::from(held(Key::S, Key::ArrowDown));
                    let delta = if response.dragged_by(PointerButton::Secondary) {
                        i.pointer.motion().unwrap_or_else(|| i.pointer.delta())
                    } else { Vec2::ZERO };
                    let jump = enabled && i.events.iter().any(|event| matches!(event,
                        egui::Event::Key { key: Key::Space, pressed: true, repeat: false, .. }));
                    let can_play = play.course.as_ref().is_none_or(|run| run.phase == Phase::Playing);
                    if can_play {
                        play.session.tick(i.stable_dt, x, z, glam::Vec2::new(delta.x, delta.y), jump, enabled && mods.shift);
                        let interact = enabled && i.events.iter().any(|event| matches!(event,
                            egui::Event::Key { key: Key::E, pressed: true, repeat: false, .. }));
                        if let Some(run) = &mut play.course {
                            let running = enabled && mods.shift && play.session.ground_speed() > run.running_threshold();
                            run.update_play(play.session.feet(), interact, running, i.stable_dt);
                        }
                        let contact = play.session.take_step_contact();
                        if let Some(audio) = &mut play.footsteps {
                            if play.course.as_ref().is_some_and(|run| run.phase != Phase::Playing) {
                                audio.stop();
                            } else if let Some(speed) = contact { audio.play(speed); }
                        }
                    } else if let Some(run) = &mut play.course {
                        if let Some(audio) = &mut play.footsteps { audio.stop(); }
                        run.update_shot(i.stable_dt, i.key_pressed(Key::Enter));
                    }
                });
            } else {
                play.session.clear_input();
                if let Some(audio) = &mut play.footsteps { audio.stop(); }
            }

            let view = play.course.as_ref().and_then(Run::shot_camera).unwrap_or_else(|| play.session.camera());
            let grade = self.display_grade();
            let exposure = self.viewport_exposure_ev();
            let room = self.active_room_lighting();
            let shadow = self.active_baked_shadow();
            let env = self.active_environment_probe();
            let performance = self.chrome.performance;
            self.gpu.projection = Projection::Perspective;
            self.gpu.fov_deg = play.fov;
            self.gpu.near_clip = None;
            self.gpu.far_clip = None;
            self.gpu.sensor_aspect = None;
            self.gpu.focus_blur = None;
            self.gpu.exposure_ev = exposure;
            self.gpu.show_grid = false;
            self.gpu.realtime = true;
            self.gpu.temporal_aa = false;
            self.gpu.msaa4 = performance.msaa4;
            self.gpu.occlusion_enabled = false;
            self.gpu.set_gpu_instancing(performance.gpu_instancing);
            self.gpu.draw_distance = performance.draw_distance;
            self.gpu.material_quality = performance.material as u8;
            self.gpu.outdoor = self.project.outdoor;
            self.gpu.display_grade = grade;
            self.gpu.set_room_lighting(room);
            self.gpu.set_baked_shadow(shadow);
            self.gpu.set_environment(env.as_ref());
            self.gpu.particle_time = 0.;
            self.gpu.cloud_time = 0.;
            self.gpu.set_scene_effects(self.project.actors.iter().filter_map(|actor| {
                let scene = actor.scene.as_ref().filter(|_| actor.visible)?;
                Some((scene, actor.transform()))
            }));
            self.gpu.apply_shadow_tier(performance.shadow_tier);
            let offset = play.course.as_ref().map_or(Vec3::ZERO, Run::success_offset);
            let instances: Vec<_> = self.project.actors.iter().enumerate().filter_map(|(index, actor)| {
                if !actor.visible || actor.scene.is_some() { return None; }
                let transform = if Some(index) == play.success_actor {
                    glam::Mat4::from_translation(offset) * actor.transform()
                } else { actor.transform() };
                Some(Instance { mesh: self.meshes.get(actor.asset)?, transform, selected: false })
            }).collect();
            let scale = ctx.pixels_per_point();
            let px = performance.scaled([
                (rect.width() * scale).round().max(1.) as u32,
                (rect.height() * scale).round().max(1.) as u32,
            ]);
            let image = self.gpu.draw(px, &view, &instances);
            let painter = ui.painter();
            painter.image(image, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)), C::WHITE);
            if let Some(run) = &play.course {
                if run.course.challenge.is_some() {
                    let center = rect.center();
                    if run.phase == Phase::Playing {
                        painter.circle_filled(center, 2., C::WHITE);
                        if let Some(left) = run.remaining() {
                            painter.text(rect.right_top() + Vec2::new(-16., 15.),
                                egui::Align2::RIGHT_TOP, format!("{:.1} s", left),
                                egui::FontId::monospace(22.), C::from_rgb(255, 154, 126));
                        }
                        if let Some(noise) = run.noise_level() {
                            let left = rect.right_top() + Vec2::new(-126., 44.);
                            let bar = Rect::from_min_size(left, Vec2::new(110., 5.));
                            painter.rect_filled(bar, 2., C::from_black_alpha(220));
                            painter.rect_filled(Rect::from_min_size(left, Vec2::new(110. * noise, 5.)),
                                2., C::from_rgb(255, 110, 81));
                            painter.text(left + Vec2::new(0., 8.), egui::Align2::LEFT_TOP,
                                "RUNNING NOISE", egui::FontId::monospace(11.), C::WHITE);
                        }
                        if let Some(prompt) = run.interaction_prompt(play.session.feet()) {
                            let at = center + Vec2::new(0., 36.);
                            painter.rect_filled(Rect::from_center_size(at, Vec2::new(
                                rect.width().min(prompt.chars().count() as f32 * 9. + 52.), 34.)),
                                5., C::from_black_alpha(200));
                            painter.text(at, egui::Align2::CENTER_CENTER, format!("E  {prompt}"),
                                egui::FontId::proportional(16.), C::WHITE);
                        }
                    } else if let Some(failure) = (run.phase == Phase::Failed).then(|| run.failure_text()).flatten() {
                        painter.rect_filled(rect, 0., C::from_black_alpha(190));
                        painter.text(center - Vec2::new(0., 16.), egui::Align2::CENTER_CENTER,
                            failure,
                            egui::FontId::proportional(24.), C::from_rgb(255, 155, 136));
                        painter.text(center + Vec2::new(0., 17.), egui::Align2::CENTER_CENTER, "R  Retry",
                            egui::FontId::proportional(17.), C::WHITE);
                    }
                }
            }
        });
        self.play_test = Some(play);
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a wgpu adapter; exercises toolbar and runtime input"]
fn play_test_toolbar_walks_and_esc_restores_authoring() -> anyhow::Result<()> {
    use egui::{Event, Key, Modifiers, PointerButton};
    let state = super::tests::offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let project = Project::open(folder.path())?;
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.chrome.performance.override_percent = Some(25);
    app.camera = OrbitCamera { target: Vec3::new(0., 1.6, -1.), distance: 1., yaw: 0., pitch: 0., roll: 0. };
    app.transport.seek(12);
    app.gpu.set_view_mode(crate::viewport::ViewMode::Wireframe);
    let camera = app.camera;
    let dirty = app.dirty;
    let actor_count = app.project.actors.len();
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    let rect: Rect = ctx.data(|d| d.get_temp(egui::Id::new("test-workspace-play-test"))).unwrap();
    let pos = rect.center();
    for pressed in [true, false] {
        draw(&mut app, vec![Event::PointerMoved(pos), Event::PointerButton {
            pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
        }]);
    }
    let eye = |app: &Editor| app.play_test.as_ref().unwrap().session.camera().eye();
    let spawn = eye(&app);
    let key = |key, pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    draw(&mut app, vec![key(Key::W, true)]);
    for _ in 0..3 { draw(&mut app, vec![]); }
    assert!(eye(&app).z < spawn.z - 0.05, "W must move the play camera");
    assert!(!app.transport.playing);
    assert_eq!(app.transport.frame(), 12);
    draw(&mut app, vec![key(Key::W, false), key(Key::Escape, true)]);
    assert!(app.play_test.is_none());
    assert_eq!(app.camera, camera);
    assert_eq!(app.transport.frame(), 12);
    assert_eq!(app.gpu.active_view_mode(), crate::viewport::ViewMode::Wireframe);
    assert_eq!(app.dirty, dirty);
    assert_eq!(app.project.actors.len(), actor_count);
    Ok(())
}

#[cfg(test)]
#[path = "play_course_fixture.rs"]
mod play_course_fixture;

#[cfg(test)]
#[test]
#[ignore = "requires native wgpu; records a real input-driven Play Test run"]
fn relay_course_plays_intro_jumps_barrier_and_reaches_outro() -> anyhow::Result<()> {
    use crate::game_course::Shot;
    use egui::{Event, Key, Modifiers};
    use std::io::Write;
    let temporary = tempfile::tempdir()?;
    let output = std::env::var_os("RUST3D_PLAY_RECORD").map(PathBuf::from);
    let root = output.as_deref().unwrap_or(temporary.path());
    let frames = root.join("frames");
    if output.is_some() { std::fs::create_dir_all(&frames)?; }
    let level_root = root.join("Relay 07");
    std::fs::create_dir_all(&level_root)?;
    let project = play_course_fixture::stage_relay_level(&level_root)?;
    let shot = |eye_from, eye_to, look_at, seconds| Shot { eye_from, eye_to, look_at, seconds };
    let course = Course {
        title: "RELAY 07".into(),
        objective: "Reach the signal tower".into(),
        success: "Relay online".into(),
        spawn_eye: Vec3::new(0., 1.6, 3.),
        spawn_look_at: Vec3::new(0., 1.45, -8.),
        goal: Vec3::new(0., 0., -8.),
        challenge: None,
        movement: None,
        footstep_gain: None,
        goal_radius: 0.75,
        intro: vec![
            shot(Vec3::new(8.,5.,7.), Vec3::new(5.,3.8,4.), Vec3::new(0.,1.,-7.), 1.4),
            shot(Vec3::new(-2.5,1.8,4.), Vec3::new(-0.7,1.55,2.8), Vec3::new(0.,1.6,-8.), 0.85),
        ],
        outro: vec![
            shot(Vec3::new(-3.5,2.1,-5.6), Vec3::new(-1.8,2.9,-7.), Vec3::new(0.,1.7,-8.2), 1.6),
        ],
    };
    let project_root = project.root.clone();
    std::fs::write(project_root.join(Course::FILE), serde_json::to_vec_pretty(&course)?)?;
    std::fs::write(project_root.join("project-settings.re5.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "realtime": true, "temporal_aa": false, "msaa4": true, "occlusion": false,
        "screen_percent": null, "draw_distance": null, "fov": 55.0, "exposure": 0.18,
        "filmic": true, "aces_sdr": true, "contrast": 1.04, "saturation": 1.01,
        "vignette": 0.15, "bloom": 0.18, "bloom_threshold": 0.72,
    }))?)?;
    drop(project);
    let project = Project::open_existing(&project_root)?;
    let state = super::tests::offscreen_gpu()?;
    eprintln!("Relay gameplay recording adapter: {:?}", state.adapter.get_info());
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.chrome.performance.override_percent = Some(100);
    app.chrome.performance.shadow_tier = 4;
    app.chrome.performance.msaa4 = true;
    app.chrome.performance.edge_aa = false;
    app.start_play_test();
    assert!(app.play_test.is_some(), "{}", app.status.1);
    let ctx = egui::Context::default();
    theme(&ctx);
    let key = |key, pressed| Event::Key {
        key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE,
    };
    const FPS: u32 = 24;
    let mut held = false;
    let mut jumped = false;
    let mut released_jump = false;
    let mut peak = 0.0_f32;
    let mut phases = Vec::new();
    let mut completed = 0;
    for frame in 0..(FPS * 10) {
        let play = app.play_test.as_ref().unwrap();
        let phase = play.course.as_ref().unwrap().phase;
        let mut events = Vec::new();
        if phase == Phase::Playing && !held {
            events.push(key(Key::W, true)); held = true;
        }
        if phase == Phase::Playing && !jumped && play.session.feet().z < -0.12 {
            events.push(key(Key::Space, true)); jumped = true;
        } else if jumped && !released_jump {
            events.push(key(Key::Space, false)); released_jump = true;
        }
        if phase == Phase::Outro && held {
            events.push(key(Key::W, false)); held = false;
        }
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 440.))),
            time: Some(f64::from(frame) / f64::from(FPS)),
            predicted_dt: 1. / FPS as f32,
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
        let play = app.play_test.as_ref().unwrap();
        let phase = play.course.as_ref().unwrap().phase;
        peak = peak.max(play.session.feet().y);
        phases.push(format!("{phase:?}"));
        if output.is_some() {
            let size = app.gpu.drawable_extent();
            let mut rgba = Vec::new();
            app.gpu.read_rgba(size, &mut None, &mut rgba)?;
            let mut image = image::RgbaImage::from_raw(size[0], size[1], rgba).unwrap();
            // Toolbar wrapping changes the viewport height across phases.
            // Keep the recording gate fixed so every encoded frame matches.
            anyhow::ensure!(size[0] >= 640 && size[1] >= 360, "Play Test recording gate is too small: {size:?}");
            image::imageops::crop(&mut image, (size[0] - 640) / 2, (size[1] - 360) / 2, 640, 360)
                .to_image().save(frames.join(format!("frame_{frame:04}.png")))?;
        }
        if phase == Phase::Complete {
            completed += 1;
            if completed == 13 { break; }
        }
    }
    assert!(jumped && peak > 0.5, "jump was not recorded: {peak}");
    assert_eq!(app.play_test.as_ref().unwrap().course.as_ref().unwrap().phase,
        Phase::Complete, "route ended at {:?}", app.play_test.as_ref().unwrap().session.feet());
    assert!(phases.iter().any(|p| p == "Intro") && phases.iter().any(|p| p == "Outro"));
    assert!(!app.transport.playing);
    if output.is_some() {
        let mut f = std::fs::File::create(root.join("recording.json"))?;
        serde_json::to_writer_pretty(&mut f, &serde_json::json!({
            "fps": FPS, "frames": phases.len(), "phases": phases, "peak_jump_m": peak,
            "adapter": state.adapter.get_info().name, "project": project_root,
        }))?;
        f.write_all(b"\n")?;
    }
    eprintln!("Relay completed in {} recorded frames. Jump peak {peak:.3} m.", phases.len());
    Ok(())
}

#[cfg(test)]
#[path = "outdoor_play_record.rs"]
mod outdoor_play_record;

#[cfg(test)]
#[path = "horror_play_record.rs"]
mod horror_play_record;
