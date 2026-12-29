//! Dedicated editor entry point for the disposable game preview.
use super::*;

pub(super) struct PlayTest {
    session: crate::gameplay::PlaySession,
    old_view_mode: crate::viewport::ViewMode,
    fov: f32,
}

impl Editor {
    pub(super) fn start_play_test(&mut self) {
        if self.play_test.is_some() { return; }
        let (view, config) = self.displayed_view();
        let collision = self.project.actors.iter().filter_map(|actor| {
            let settings = actor.physics.filter(|s| !s.enabled && actor.visible && actor.scene.is_none())?;
            let (bounds_min, bounds_max) = Viewport::local_bounds(self.meshes.get(actor.asset)?)?;
            Some(crate::physics::Body {
                transform: actor.transform(), bounds_min, bounds_max, settings,
            })
        });
        let session = crate::gameplay::PlaySession::new(view, collision);
        self.transport.pause();
        self.dialogue_preview.stop();
        self.play_test = Some(PlayTest { session, old_view_mode: self.gpu.active_view_mode(), fov: config.fov_deg });
        self.gpu.set_view_mode(crate::viewport::ViewMode::Lit);
    }

    pub(super) fn stop_play_test(&mut self) {
        if let Some(play) = self.play_test.take() {
            self.gpu.set_view_mode(play.old_view_mode);
        }
    }

    pub(super) fn draw_play_test(&mut self, ctx: &egui::Context) {
        use egui::{Key, PointerButton};
        let Some(mut play) = self.play_test.take() else { return; };
        let mut stop = ctx.input(|i| i.key_pressed(Key::Escape));
        egui::TopBottomPanel::top("play-test-toolbar").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Play Test");
                stop |= ui.button("Stop (Esc)").clicked();
                if ui.button("Respawn").clicked() { play.session.reset(); }
                ui.label("WASD / arrows: walk · Right-drag: look · Space: jump");
            });
        });
        if stop {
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
                    play.session.tick(i.stable_dt, x, z, glam::Vec2::new(delta.x, delta.y), jump);
                });
            } else {
                play.session.clear_input();
            }

            let view = play.session.camera();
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
            let instances: Vec<_> = self.project.actors.iter().filter_map(|actor| {
                if !actor.visible || actor.scene.is_some() { return None; }
                Some(Instance { mesh: self.meshes.get(actor.asset)?, transform: actor.transform(), selected: false })
            }).collect();
            let scale = ctx.pixels_per_point();
            let px = performance.scaled([
                (rect.width() * scale).round().max(1.) as u32,
                (rect.height() * scale).round().max(1.) as u32,
            ]);
            let image = self.gpu.draw(px, &view, &instances);
            ui.painter().image(image, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)), C::WHITE);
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
