//! Dedicated editor entry point for the disposable game preview.
use super::*;
use crate::game_course::{Course, Phase, Run};
use egui::{Key, PointerButton, ViewportCommand};

const PLAY_KEYS: [Key; 12] = [
    Key::D, Key::ArrowRight, Key::A, Key::ArrowLeft,
    Key::W, Key::ArrowUp, Key::S, Key::ArrowDown,
    Key::Space, Key::E, Key::Enter, Key::R,
];

#[derive(Default)]
struct PlayKeys {
    held: [bool; PLAY_KEYS.len()],
    blocked_until_release: [bool; PLAY_KEYS.len()],
    wait_for_shift_release: bool,
}

impl PlayKeys {
    fn clear(&mut self, input: &egui::InputState) {
        // A focus change can produce a synthetic release before the OS
        // resumes auto-repeat. Quarantine old controls until a release is
        // observed while focused again, not just while the window was lost.
        for (index, key) in PLAY_KEYS.iter().enumerate() {
            self.blocked_until_release[index] |= self.held[index] || input.key_down(*key);
        }
        self.held.fill(false);
        self.wait_for_shift_release |= input.modifiers.shift;
    }

    fn observe_while_paused(&mut self, input: &egui::InputState) {
        if !input.modifiers.shift { self.wait_for_shift_release = false; }
        for event in &input.events {
            if let egui::Event::Key { key, pressed, .. } = event {
                if let Some(index) = PLAY_KEYS.iter().position(|candidate| candidate == key) {
                    self.blocked_until_release[index] = *pressed;
                }
            }
        }
    }

    fn allowed(&self, key: Key) -> bool {
        PLAY_KEYS.iter().position(|candidate| *candidate == key)
            .is_none_or(|index| !self.blocked_until_release[index])
    }

    fn update(&mut self, input: &egui::InputState, enabled: bool) -> (f32, f32, bool) {
        if !input.modifiers.shift { self.wait_for_shift_release = false; }
        for event in &input.events {
            if let egui::Event::Key { key, pressed, repeat, .. } = event {
                if let Some(index) = PLAY_KEYS.iter().position(|candidate| candidate == key) {
                    if !pressed {
                        self.held[index] = false;
                        self.blocked_until_release[index] = false;
                    } else if enabled && !repeat && !self.blocked_until_release[index] {
                        self.held[index] = true;
                    }
                }
            }
        }
        if !enabled { return (0., 0., false); }
        let pair = |n: usize| f32::from(self.held[n] || self.held[n + 1]);
        (pair(0) - pair(2), pair(4) - pair(6),
            input.modifiers.shift && !self.wait_for_shift_release)
    }
}

fn pressed(input: &egui::InputState, target: Key) -> bool {
    input.events.iter().any(|event| matches!(event,
        egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == target))
}

fn game_button(ui: &mut egui::Ui, id: &'static str, label: &str) -> egui::Response {
    let button = ui.button(label);
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("play-control", id)), button.rect));
    #[cfg(not(test))]
    let _ = id;
    button
}

#[path = "game_logic_monitor.rs"]
mod game_logic_monitor;

pub(super) struct PlayTest {
    show_logic: bool,
    class_seconds: f32,
    session: crate::gameplay::PlaySession,
    old_view_mode: crate::viewport::ViewMode,
    fov: f32,
    course: Option<Run>,
    success_actor: Option<usize>,
    camera_sway: bool,
    footsteps: Option<crate::audio::steps::StepPlayer>,
    paused: bool,
    captured: bool,
    keys: PlayKeys,
}

impl PlayTest {
    fn set_capture(&mut self, ctx: &egui::Context, value: bool) {
        if self.captured == value { return; }
        self.captured = value;
        // Windows and X11 support confinement; raw motion keeps arriving at
        // the clip edge. macOS requires a locked cursor instead. Keep the
        // right-drag control available without capture.
        let mode = if !value { egui::viewport::CursorGrab::None }
            else if cfg!(target_os = "macos") { egui::viewport::CursorGrab::Locked }
            else { egui::viewport::CursorGrab::Confined };
        ctx.send_viewport_cmd(ViewportCommand::CursorGrab(mode));
        ctx.send_viewport_cmd(ViewportCommand::CursorVisible(!value));
    }

    fn clear_inputs(&mut self, ctx: &egui::Context) {
        ctx.input(|i| self.keys.clear(i));
        self.session.clear_input();
        if let Some(audio) = &mut self.footsteps { audio.stop(); }
    }

    fn set_paused(&mut self, ctx: &egui::Context, value: bool) {
        self.paused = value;
        self.clear_inputs(ctx);
        self.set_capture(ctx, false);
    }

    fn restart(&mut self, ctx: &egui::Context) {
        self.session.reset();
        self.class_seconds = 0.;
        if let Some(run) = &mut self.course { run.restart(); }
        self.set_paused(ctx, false);
    }

    fn player_active(&self) -> bool {
        self.course.as_ref().is_none_or(|run| run.phase == Phase::Playing)
    }
}

impl Editor {
    #[cfg(test)]
    pub(super) fn graph_test_run(&self) -> &Run {
        self.play_test.as_ref().unwrap().course.as_ref().unwrap()
    }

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
        if course.as_ref().is_some_and(|c| c.logic.is_some()) && self.project.level != crate::project::Level::Main {
            self.status = (false, "Game Logic belongs to the Main level. Open Main to play it.".into());
            return;
        }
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
            if settings.play_mesh { return None; }
            let (bounds_min, bounds_max) = Viewport::local_bounds(self.meshes.get(actor.asset)?)?;
            Some(crate::physics::Body {
                transform: actor.transform(), bounds_min, bounds_max, settings,
            })
        });
        let mut session = crate::gameplay::PlaySession::new(view, collision, landscape);
        let meshes = self.project.actors.iter().filter_map(|actor| {
            if !actor.visible || actor.scene.is_some()
                || !actor.physics.is_some_and(|s| !s.enabled && s.play_mesh) { return None; }
            let asset = self.project.assets.get(actor.asset)?;
            if asset.builtin == Some(crate::project::Builtin::Landscape) { return None; }
            Some((actor.name.as_str(), &asset.mesh, actor.transform()))
        });
        if let Err(error) = session.add_static_meshes(meshes) {
            self.status = (false, format!("Play Test: {error:#}"));
            return;
        }
        let movement = course.as_ref().and_then(|c| c.movement);
        if let Some(pace) = movement { session.set_pace(pace.walk_mps, pace.sprint_mps); }
        let camera_sway = movement.is_some();
        session.set_camera_sway(camera_sway);
        let footsteps = course.as_ref().and_then(|c| c.footstep_gain)
            .filter(|gain| *gain > 0.).map(crate::audio::steps::StepPlayer::new);
        self.transport.pause();
        self.dialogue_preview.stop();
        self.play_test = Some(PlayTest { show_logic: false, class_seconds: 0., session, old_view_mode: self.gpu.active_view_mode(), fov: config.fov_deg, course: course.map(Run::new), success_actor, camera_sway, footsteps,
            paused: false, captured: false, keys: PlayKeys::default() });
        if !self.project.world.classes.is_empty() {
            self.prepare_asset_modes(false);
            self.posed_meshes.clear();
        }
        self.gpu.set_view_mode(crate::viewport::ViewMode::Lit);
    }

    pub(super) fn stop_play_test(&mut self, ctx: &egui::Context) {
        if let Some(mut play) = self.play_test.take() {
            play.set_capture(ctx, false);
            self.gpu.set_view_mode(play.old_view_mode);
        }
    }

    pub(super) fn draw_play_test(&mut self, ctx: &egui::Context) {
        self.draw_play_session(ctx, false);
    }

    pub(super) fn draw_play_session(&mut self, ctx: &egui::Context, standalone: bool) {
        if self.play_test.is_none() { return; }
        self.tick_environment_probe(ctx);
        let Some(mut play) = self.play_test.take() else { return; };
        let (focused, lost_focus, escape) = ctx.input(|i| (i.focused,
            i.events.iter().any(|event| matches!(event, egui::Event::WindowFocused(false))),
            pressed(i, Key::Escape)));
        let debug_graph = !standalone && play.course.as_ref().is_some_and(|r| r.course.logic.is_some());
        if debug_graph && focused && !lost_focus && ctx.input(|i| pressed(i,Key::F3)) {
            play.show_logic = !play.show_logic;
        }
        let mut skip_input = false;
        let mut stop = false;
        if !focused || lost_focus {
            if !play.paused { play.set_paused(ctx, true); }
            skip_input = true;
        } else if escape {
            play.set_paused(ctx, !play.paused);
            skip_input = true;
        }
        if !play.player_active() { play.set_capture(ctx, false); }
        if focused && !lost_focus && (play.paused || skip_input) {
            ctx.input(|i| play.keys.observe_while_paused(i));
        }

        egui::TopBottomPanel::top("play-test-toolbar").show(ctx, |ui| {
            ui.add_enabled_ui(!play.paused, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if !standalone { ui.strong("Play Test"); }
                    if debug_graph {
                        let monitor=ui.toggle_value(&mut play.show_logic,"Logic (F3)")
                            .on_hover_text("Watch flags, timers and the last 64 executed nodes");
                        #[cfg(test)]
                        ctx.data_mut(|d|d.insert_temp(egui::Id::new("play-logic-visible"),play.show_logic));
                        let _=monitor;
                    }
                    stop |= game_button(ui, "stop", if standalone { "Quit" } else { "Stop Play Test" }).clicked();
                    if game_button(ui, "pause", "Pause (Esc)").clicked() {
                        play.set_paused(ctx, true);
                        skip_input = true;
                    }
                    let retry = focused && !play.paused
                        && play.course.as_ref().is_some_and(|r| r.phase == Phase::Failed)
                        && play.keys.allowed(Key::R) && ctx.input(|i| pressed(i, Key::R));
                    if retry || ui.button("Restart").clicked() {
                        play.restart(ctx);
                        skip_input = true;
                    }
                    ui.label("WASD · Shift sprint · Space jump");
                    ui.small(if play.captured { "Mouse look · Esc releases" }
                        else { "Click viewport for mouse look · Right-drag also works" });
                    if ui.checkbox(&mut play.camera_sway, "Camera sway")
                        .on_hover_text("Disable step-driven camera motion without changing movement").changed() {
                        play.session.set_camera_sway(play.camera_sway);
                    }
                });
                if let Some(run) = &play.course {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&run.course.title);
                        if run.course.challenge.is_some() || run.course.logic.is_some() { ui.label("E: interact"); }
                        if let Some(graph) = &run.course.logic {
                            if graph.nodes.iter().any(|n| matches!(n.kind, crate::game_course::logic::Kind::Add { .. })) {
                                ui.label(format!("Score: {}", run.logic.score));
                            }
                        }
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
        });
        if stop {
            play.set_capture(ctx, false);
            if standalone { ctx.send_viewport_cmd(ViewportCommand::Close); }
            self.gpu.set_view_mode(play.old_view_mode);
            ctx.request_repaint();
            return;
        }

        if debug_graph {
            if let Some(run)=&mut play.course {
                run.logic.enable_trace();
                if play.show_logic { game_logic_monitor::show(ctx,run); }
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
            #[cfg(test)]
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(("play-control", "viewport")), rect));
            if focused && !play.paused && !skip_input {
                let just_captured = play.player_active() && !play.captured
                    && response.clicked_by(PointerButton::Primary);
                if just_captured { play.set_capture(ctx, true); }
                ctx.input(|i| {
                    let mods = i.modifiers;
                    let enabled = !mods.ctrl && !mods.command && !mods.alt;
                    let delta = if play.captured && !just_captured {
                        i.pointer.motion().unwrap_or(Vec2::ZERO)
                    } else if !play.captured && response.dragged_by(PointerButton::Secondary) {
                        i.pointer.motion().unwrap_or_else(|| i.pointer.delta())
                    } else { Vec2::ZERO };
                    if play.player_active() {
                        play.class_seconds += crate::gameplay::simulation_dt(i.stable_dt);
                        let (x, z, sprint) = play.keys.update(i, enabled);
                        let jump = enabled && play.keys.allowed(Key::Space) && pressed(i, Key::Space);
                        play.session.tick(i.stable_dt, x, z, glam::Vec2::new(delta.x, delta.y), jump, sprint);
                        let interact = enabled && play.keys.allowed(Key::E) && pressed(i, Key::E);
                        if let Some(run) = &mut play.course {
                            let running = sprint && play.session.ground_speed() > run.running_threshold();
                            run.update_play(play.session.feet(), interact, running, i.stable_dt,
                                |target| play.session.can_focus(target));
                        }
                        let contact = play.session.take_step_contact();
                        if let Some(audio) = &mut play.footsteps {
                            if play.course.as_ref().is_some_and(|run| run.phase != Phase::Playing) {
                                audio.stop();
                            } else if let Some(speed) = contact { audio.play(speed); }
                        }
                    } else if let Some(run) = &mut play.course {
                        // Observe releases so a previous gameplay hold can't
                        // bleed through a cut, but don't arm movement in a shot.
                        play.keys.observe_while_paused(i);
                        if let Some(audio) = &mut play.footsteps { audio.stop(); }
                        run.update_shot(i.stable_dt, pressed(i, Key::Enter));
                    }
                });
            }
            if !play.player_active() { play.set_capture(ctx, false); }
            if play.captured { ctx.set_cursor_icon(egui::CursorIcon::None); }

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
            self.gpu.realtime = !play.paused;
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
            if !self.project.world.classes.is_empty() {
                self.refresh_rigs(None,view.eye(),false,Some(play.class_seconds));
            }
            let offset = play.course.as_ref().map_or(Vec3::ZERO, Run::success_offset);
            let instances: Vec<_> = self.project.actors.iter().enumerate().filter_map(|(index, actor)| {
                if !actor.visible || actor.scene.is_some() { return None; }
                let transform = if Some(index) == play.success_actor {
                    glam::Mat4::from_translation(offset) * actor.transform()
                } else { actor.transform() };
                let mesh = if actor.world.class.is_some() {
                    self.posed_meshes.get(&index).map(|p| &p.mesh)
                        .or_else(||self.asset_modes.mesh_for(&self.project,None,index))
                } else { None };
                Some(Instance { mesh: mesh.or_else(||self.meshes.get(actor.asset))?, transform, selected: false })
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
                if run.course.challenge.is_some() || run.course.logic.is_some() {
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
                        if let Some(prompt) = run.interaction_prompt(play.session.feet(), |target| play.session.can_focus(target)) {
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
        if play.paused {
            egui::Modal::new(egui::Id::new("play-test-paused")).show(ctx, |ui| {
                ui.heading("Paused");
                ui.label("Press Esc or Resume. Click the viewport again to capture the mouse.");
                if game_button(ui, "resume", "Resume").clicked() { play.set_paused(ctx, false); }
                if game_button(ui, "restart-paused", "Restart").clicked() { play.restart(ctx); }
                stop |= game_button(ui, "stop-paused", if standalone { "Quit Game" } else { "Stop Play Test" }).clicked();
            });
        }
        if stop {
            play.set_capture(ctx, false);
            if standalone { ctx.send_viewport_cmd(ViewportCommand::Close); }
            self.gpu.set_view_mode(play.old_view_mode);
            ctx.request_repaint();
            return;
        }
        if !play.paused { ctx.request_repaint_after(std::time::Duration::from_millis(16)); }
        self.play_test = Some(play);
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a wgpu adapter; exercises toolbar and runtime input"]
fn play_test_capture_pause_and_focus_restore_authoring_safely() -> anyhow::Result<()> {
    use crate::game_course::{Challenge, Interaction};
    use egui::{Event, Modifiers};
    use std::cell::Cell;
    let state = super::tests::offscreen_gpu()?;
    eprintln!("Play Test control check adapter: {:?}", state.adapter.get_info());
    let folder = tempfile::tempdir()?;
    let project = Project::open(folder.path())?;
    let step = |z| Interaction {
        center: Vec3::new(0., 0., z), radius: 0.9,
        objective: "Test the relay".into(), prompt: "Use relay".into(),
    };
    let course = Course {
        logic: None,
        title: "Controls test".into(), objective: "Escape".into(), success: "Clear".into(),
        spawn_eye: Vec3::new(0., 1.6, 0.), spawn_look_at: Vec3::new(0., 1.6, -1.),
        goal: Vec3::new(0., 0., -20.), goal_radius: 0.7,
        challenge: Some(Challenge { seconds: 14., steps: vec![step(0.), step(-10.)],
            failed: "Time ran out".into(), exit_prompt: "Exit".into(), focus_height: None, noise: None, success_motion: None }),
        movement: None, footstep_gain: None, intro: vec![], outro: vec![],
    };
    std::fs::write(project.root.join(Course::FILE), serde_json::to_vec_pretty(&course)?)?;
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.chrome.performance.override_percent = Some(25);
    app.chrome.performance.shadow_tier = 0;
    app.camera = OrbitCamera { target: Vec3::new(4., 2., -1.), distance: 1., yaw: 0., pitch: 0., roll: 0. };
    app.transport.seek(12);
    app.gpu.set_view_mode(crate::viewport::ViewMode::Wireframe);
    let camera = app.camera;
    let dirty = app.dirty;
    let actor_count = app.project.actors.len();
    let ctx = egui::Context::default();
    theme(&ctx);
    let clock = Cell::new(0.);
    let draw = |app: &mut Editor, focused, modifiers, events| {
        let now = clock.get() + 1. / 60.;
        clock.set(now);
        ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 820.))),
            time: Some(now), focused, modifiers, events, ..Default::default()
        }, |ctx| app.draw(ctx))
    };
    let plain = |app: &mut Editor, events| draw(app, true, Modifiers::NONE, events);
    let click = |app: &mut Editor, id| {
        let pos: Rect = ctx.data(|d| d.get_temp(id)).expect("play control region");
        let pos = pos.center();
        let click_event = |pressed| vec![Event::PointerMoved(pos), Event::PointerButton {
            pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
        }];
        plain(app, click_event(true));
        plain(app, click_event(false))
    };
    let key = |key, pressed, repeat| Event::Key {
        key, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE,
    };
    let remaining = |app: &Editor| app.play_test.as_ref().unwrap().course.as_ref().unwrap().remaining().unwrap();
    let feet = |app: &Editor| app.play_test.as_ref().unwrap().session.feet();
    let planar_drift = |a: Vec3, b: Vec3| (a.x - b.x).hypot(a.z - b.z);
    let yaw = |app: &Editor| app.play_test.as_ref().unwrap().session.camera().yaw;
    let command = |output: &egui::FullOutput, wanted: fn(&ViewportCommand) -> bool|
        output.viewport_output.values().flat_map(|viewport| &viewport.commands).any(wanted);

    plain(&mut app, vec![]);
    plain(&mut app, vec![]);
    click(&mut app, egui::Id::new("test-workspace-play-test"));
    plain(&mut app, vec![key(Key::E, true, false)]);
    plain(&mut app, vec![key(Key::E, false, false)]);
    assert!(remaining(&app) > 13.8);
    let viewport = egui::Id::new(("play-control", "viewport"));
    let out = click(&mut app, viewport);
    assert!(app.play_test.as_ref().unwrap().captured);
    assert!(command(&out, |cmd| matches!(cmd, ViewportCommand::CursorGrab(
        egui::viewport::CursorGrab::Locked | egui::viewport::CursorGrab::Confined))));
    assert!(command(&out, |cmd| matches!(cmd, ViewportCommand::CursorVisible(false))));
    let before_look = yaw(&app);
    // Raw delta updates the view without a pointer-position event.
    plain(&mut app, vec![Event::MouseMoved(Vec2::new(55., 0.))]);
    assert!((yaw(&app) - before_look).abs() > 0.1);
    plain(&mut app, vec![key(Key::W, true, false)]);
    for _ in 0..5 { plain(&mut app, vec![]); }
    assert!(feet(&app).z < -0.04);
    let before_pause = feet(&app);
    let clock_before_pause = remaining(&app);
    let out = plain(&mut app, vec![key(Key::Escape, true, false)]);
    assert!(command(&out, |cmd| matches!(cmd, ViewportCommand::CursorGrab(egui::viewport::CursorGrab::None))));
    assert!(command(&out, |cmd| matches!(cmd, ViewportCommand::CursorVisible(true))));
    assert!(app.play_test.as_ref().unwrap().paused);
    for _ in 0..8 { plain(&mut app, vec![key(Key::W, true, true)]); }
    assert_eq!(feet(&app), before_pause);
    assert_eq!(remaining(&app), clock_before_pause);

    plain(&mut app, vec![key(Key::Escape, false, false)]);
    plain(&mut app, vec![key(Key::Escape, true, false)]);
    assert!(!app.play_test.as_ref().unwrap().paused);
    assert!(!app.play_test.as_ref().unwrap().captured);
    for _ in 0..4 { plain(&mut app, vec![key(Key::W, true, true)]); }
    assert!(planar_drift(feet(&app), before_pause) < 0.0001,
        "held or repeating W must not restart planar movement");
    assert!((feet(&app).y - before_pause.y).abs() < 0.01, "resuming must not cause a vertical jump");
    assert!(remaining(&app) < clock_before_pause);
    plain(&mut app, vec![key(Key::W, false, false)]);
    click(&mut app, viewport);
    assert!(app.play_test.as_ref().unwrap().captured);
    plain(&mut app, vec![key(Key::W, true, false)]);
    let before_blur = feet(&app);

    let out = draw(&mut app, false, Modifiers { shift: true, ..Modifiers::NONE },
        vec![Event::WindowFocused(false), key(Key::W, false, false)]);
    assert!(app.play_test.as_ref().unwrap().paused);
    assert!(command(&out, |cmd| matches!(cmd, ViewportCommand::CursorGrab(egui::viewport::CursorGrab::None))));
    plain(&mut app, vec![Event::WindowFocused(true)]);
    assert!(app.play_test.as_ref().unwrap().paused, "focus regain cannot silently resume");
    assert_eq!(feet(&app), before_blur);
    click(&mut app, egui::Id::new(("play-control", "resume")));
    for _ in 0..3 { plain(&mut app, vec![key(Key::W, true, true)]); }
    assert!(planar_drift(feet(&app), before_blur) < 0.0001,
        "synthetic release + OS repeat is still quarantined");
    plain(&mut app, vec![key(Key::W, false, false)]);
    plain(&mut app, vec![key(Key::W, true, false)]);
    for _ in 0..5 { plain(&mut app, vec![]); }
    assert!(feet(&app).distance(before_blur) > 0.02, "a clean release and press restores movement");
    assert!(!app.transport.playing);
    plain(&mut app, vec![key(Key::Escape, false, false)]);
    plain(&mut app, vec![key(Key::Escape, true, false)]);
    click(&mut app, egui::Id::new(("play-control", "stop-paused")));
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
        logic: None,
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

#[cfg(test)]
#[test]
#[ignore = "requires a wgpu adapter; walks saved courses through Play Test"]
fn play_test_walks_curbs_but_not_jump_barriers() -> anyhow::Result<()> {
    use crate::project::{Builtin, Starter};
    let state = super::tests::offscreen_gpu()?;
    eprintln!("Curb traversal adapter: {:?}", state.adapter.get_info());
    let dir = tempfile::tempdir()?;
    for outdoor in [false, true] {
        let mut project = if outdoor {
            Project::create_with_starter(dir.path(), "Trail", Starter::Outdoor)?
        } else {
            play_course_fixture::stage_relay_level(dir.path())?
        };
        let id = if outdoor {
            let stage = project.assets.iter().position(|a| a.builtin == Some(Builtin::Stage)).unwrap();
            project.place(stage)?
        } else {
            project.actors.iter().position(|a| a.name.contains("Jump interlock")).unwrap()
        };
        let floor = project.physics_landscape().map_or(0., |(_, ground, terrain)| {
            ground.height(terrain, 0., -1.).unwrap()
        });
        let (min, max) = project.assets[project.actors[id].asset].mesh.bounds().unwrap();
        for height in [0.15, 0.40] {
            let actor = &mut project.actors[id];
            actor.physics = Some(crate::physics::PhysicsSettings {
                collider: crate::physics::ColliderShape::Box, ..Default::default()
            });
            actor.scale = 1.;
            actor.scale_axes = Vec3::new(3., height, 2.) / (max - min);
            actor.position = Vec3::new(0., floor + height, -1.)
                - Vec3::new((min.x + max.x) * 0.5, max.y, max.z) * actor.scale_axes;
            project.save()?;
            let reopened = Project::open_existing(&project.root)?;
            let mut app = Editor::from_project(Viewport::new(&state), reopened)?;
            app.chrome.performance.override_percent = Some(25);
            app.chrome.performance.shadow_tier = 0;
            app.camera = OrbitCamera {
                target: Vec3::new(0., floor + 1.7, -1.), yaw: 0., pitch: 0., roll: 0., distance: 1.,
            };
            app.start_play_test();
            let ctx = egui::Context::default();
            theme(&ctx);
            for frame in 0..42 {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 450.))),
                    time: Some(frame as f64 / 60.), focused: true, ..Default::default()
                };
                if frame == 3 {
                    input.events.push(egui::Event::Key {
                        key: Key::W, physical_key: None, pressed: true, repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let _ = ctx.run(input, |ctx| app.draw(ctx));
            }
            let feet = app.play_test.as_ref().unwrap().session.feet();
            eprintln!("outdoor={outdoor} rise={height} floor={floor} feet={feet:?}");
            if height < 0.2 {
                assert!(feet.z < -1.2 && (feet.y - floor - height).abs() < 0.025);
            } else {
                assert!((-0.8..-0.6).contains(&feet.z));
            }
            app.stop_play_test(&ctx);
            assert_eq!(app.project.actors[id].position, project.actors[id].position);
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "native GPU + external CMS iSpy muon-barrel.glb; see game development guide"]
fn play_test_open_barrel_preserves_passage_and_blocks_side_walls() -> anyhow::Result<()> {
    use crate::physics::{ColliderShape, PhysicsSettings};
    let path = std::env::var_os("RUST3D_BARREL_GLB").expect("set RUST3D_BARREL_GLB");
    let state = super::tests::offscreen_gpu()?;
    let tmp = tempfile::tempdir()?;
    let mut project = Project::open(tmp.path())?;
    let asset = project.import(std::path::Path::new(&path))?;
    let index = project.place(asset)?;
    let ctx = egui::Context::default();
    for use_mesh in [false, true] {
        let actor = &mut project.actors[index];
        actor.scale = 1.;
        actor.scale_axes = Vec3::ONE;
        actor.position = Vec3::new(0., 0.85, -9.);
        actor.physics = Some(PhysicsSettings {
            collider: ColliderShape::Box, play_mesh: use_mesh, ..Default::default()
        });
        project.save()?;
        let mut app = Editor::from_project(Viewport::new(&state), Project::open_existing(&project.root)?)?;
        app.camera = OrbitCamera {
            target: Vec3::new(0., 1.6, -1.), yaw: 0., pitch: 0., roll: 0., distance: 1.,
        };
        app.start_play_test();
        let play = &mut app.play_test.as_mut().expect("Play Test failed").session;
        assert_eq!(play.can_focus(Vec3::new(0., 1.6, -18.)), use_mesh);
        for _ in 0..120 { play.tick(1./60., 0., 1., glam::Vec2::ZERO, false, false); }
        let mid = play.feet();
        eprintln!("mesh={use_mesh}, forward feet={mid:?}");
        if use_mesh {
            assert!(mid.z < -8. && mid.z > -10.);
            for _ in 0..180 { play.tick(1./60., 1., 0., glam::Vec2::ZERO, false, true); }
            let side = play.feet();
            eprintln!("side feet={side:?}");
            assert!((2.0..7.8).contains(&side.x));
            play.reset();
            for _ in 0..40 { play.tick(0.1, 0., 1., glam::Vec2::ZERO, false, false); }
            assert!(play.feet().z < -16.);
        } else {
            assert!((1.9..2.3).contains(&-mid.z));
        }
        app.stop_play_test(&ctx);
    }
    Ok(())
}
