//! A separate authoring window for the same sequence, with a clean camera preview.
use super::*;

#[derive(Default)]
pub(super) struct AnimationWorkspace {
    pub(super) detached: bool,
    pub(super) portrait: bool,
    pub(super) preview: Option<Viewport>,
}

impl Editor {
    pub(super) fn open_animation_editor(&mut self) {
        if !self.show_sequencer {
            self.toggle_sequencer();
        }
        self.animation_workspace.detached = true;
    }

    pub(super) fn release_animation_preview(&mut self) {
        if !self.animation_workspace.detached {
            self.animation_workspace.preview = None;
        }
    }

    pub(super) fn animation_editor(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let size = ctx.screen_rect().size();
        egui::Window::new("Animation Editor")
            .id(egui::Id::new("animation_workspace"))
            .open(&mut open)
            .default_size([900.0, 540.0])
            .default_pos([66., 94.])
            .max_size(size - Vec2::new(22., 45.))
            .min_size([530., 350.])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let button = ui.button("Dock Timeline");
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-dock"), button.rect));
                    if button.clicked() {
                        self.animation_workspace.detached = false;
                    }
                    if ui.button("Blueprint Graph…").clicked() {
                        self.open_blueprints();
                    }
                    if ui.button("Save Project").clicked() {
                        self.save();
                    }
                    ui.separator();
                    let portrait = ui.toggle_value(&mut self.animation_workspace.portrait, "9:16 Preview")
                        .on_hover_text("Preview native vertical framing without changing the main viewport or export settings.");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-animation-portrait"), portrait.rect));
                    #[cfg(not(test))]
                    let _ = portrait;
                    ui.weak("Shot preview follows Camera Cuts");
                });
                ui.separator();
                self.animation_preview(ui);
                ui.separator();
                self.animation_transform(ui);
                ui.separator();
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), ui.available_height().max(208.)),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.sequencer_body(ui),
                );
            });
        if !open && self.show_sequencer {
            // Closing the floating workspace restores the docked timeline and current pose.
            self.animation_workspace.detached = false;
        }
    }

    fn animation_preview_camera(&self) -> (OrbitCamera, ViewConfig, Option<usize>) {
        let free = self.free_view_config();
        let frame = self.transport.frame();
        if let Some(actor) = self.project.sequence.cut_at(frame) {
            if let Some((camera, settings)) = self.resolved_scene_camera_at(actor) {
                return (camera, settings.view_config(free), Some(actor));
            }
        }
        (self.camera, free, None)
    }

    pub(super) fn animation_preview(&mut self, ui: &mut egui::Ui) {
        let (camera, config, shot) = self.animation_preview_camera();
        let label = shot.map_or("Free View", |index| {
            self.project.actors[index].name.as_str()
        });
        ui.weak(format!("{label}   •   Frame {:04}", self.transport.frame()));
        let portrait = self.animation_workspace.portrait;
        let aspect = if portrait { 9. / 16. } else { 16. / 9. };
        let width = ui.available_width();
        let height = (width / aspect)
            .min(260.)
            .min((ui.available_height() - 220.).max(84.));
        let (panel, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let rect = Rect::from_center_size(panel.center(), Vec2::new(height * aspect, height));
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-animation-preview-frame"), rect));
        ui.painter().rect_filled(panel, 0., BG);
        let shadow = self.active_baked_shadow();
        let exposure = self.viewport_exposure_ev();
        let mut grade = self.display_grade();
        let performance = self.chrome.performance;
        grade.edge_aa = performance.edge_aa;
        grade.fxaa = performance.fxaa;
        // Evaluate actor data once before borrowing the preview renderer.
        let transforms: Vec<_> = self
            .project
            .actors
            .iter()
            .enumerate()
            .map(|(i, actor)| self.actor_visual_transform(i, actor))
            .collect();
        self.refresh_rig_poses(None);
        let focus_blur = shot.filter(|_| self.chrome.show.post.depth_of_field).and_then(|i| {
            if !matches!(self.project.actors[i].scene, Some(crate::project::SceneActor::CineCamera(_))) {
                return None;
            }
            self.resolved_scene_camera_at(i)?.1.focus_blur()
        });
        let project = &self.project;
        let meshes = &self.meshes;
        let modes = &self.asset_modes;
        let effects = project
            .actors
            .iter()
            .zip(&transforms)
            .enumerate()
            .filter(|(_, (actor, _))| actor.visible)
            .map(|(index, (actor, &transform))| (index, actor, transform));
        let instances: Vec<_> = project
            .actors
            .iter()
            .zip(&transforms)
            .enumerate()
            .filter(|(_, (actor, _))| actor.visible && actor.scene.is_none())
            .map(|(i, (actor, &transform))| Instance {
                mesh: self
                    .posed_meshes
                    .get(&i)
                    .map(|posed| &posed.mesh)
                    .or_else(|| modes.mesh_for(project, None, i))
                    .unwrap_or(&meshes[actor.asset]),
                transform,
                selected: false,
            })
            .collect();
        let preview = self
            .animation_workspace
            .preview
            .get_or_insert_with(|| Viewport::new(&self.gpu.render_state()));
        preview.outdoor = self.project.outdoor;
        preview.unlit = self.gpu.unlit;
        preview.show_grid = false;
        preview.projection = config.projection;
        preview.fov_deg = config.fov_deg;
        preview.sensor_aspect = if portrait {
            // Match native vertical export: preserve vertical FOV and use the output aspect.
            None
        } else {
            shot.and_then(|i| project.actors[i].scene.as_ref()?.cine_lens())
                .and_then(crate::project::CineLens::gate_aspect)
        };
        preview.near_clip = config.near_clip;
        preview.far_clip = config.far_clip;
        preview.exposure_ev = exposure;
        preview.display_grade = grade;
        preview.finish_frame = self.transport.frame();
        preview.temporal_aa = performance.temporal_aa;
        preview.focus_blur = focus_blur;
        preview.particle_time = self.transport.frame() as f32 / project.sequence.fps.max(1) as f32;
        preview.cloud_time = preview.particle_time;
        preview.set_timeline_scene_effects(effects, &project.sequence, &project.blueprint, self.show_sequencer, self.weather_live_seconds);
        if !self.chrome.show.particles { preview.hide_precipitation(); }
        preview.apply_shadow_tier(performance.shadow_tier);
        preview.set_baked_shadow(shadow.filter(|_| performance.shadow_tier != 1));
        let dpr = ui.ctx().pixels_per_point();
        let size = [
            (rect.width() * dpr).max(1.) as u32,
            (rect.height() * dpr).max(1.) as u32,
        ];
        let image = preview.draw(size, &camera, &instances);
        ui.painter().image(
            image,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            C::WHITE,
        );
    }

    fn animation_transform(&mut self, ui: &mut egui::Ui) {
        let mut select = None;
        let mut selected = self.selected_actor;
        ui.horizontal(|ui| {
            ui.label("Actor");
            egui::ComboBox::from_id_salt("animation-workbench-actor")
                .selected_text(
                    selected.map_or("Select actor", |i| self.project.actors[i].name.as_str()),
                )
                .show_ui(ui, |ui| {
                    for (i, actor) in self.project.actors.iter().enumerate() {
                        if ui
                            .selectable_label(selected == Some(i), &actor.name)
                            .clicked()
                        {
                            select = Some(i);
                        }
                    }
                });
            if let Some(actor) = select {
                self.select_actor(actor);
                selected = Some(actor);
            }
            if ui.button("New Camera + Cut").on_hover_text("Create a Cine Camera from the main viewport and start a cut here.").clicked() {
                self.create_sequence_camera();
                selected = self.selected_actor;
            }
            if let Some(index) = selected {
                let key = ui.button("Set Transform Key");
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("test-animation-key"), key.rect));
                if key.clicked() {
                    self.set_transform_key(index);
                }
                if self.project.actors[index].is_camera() {
                    let button = ui.button("Key from Free View")
                        .on_hover_text("Key this camera's position and rotation from the unpiloted viewport, without changing its lens.");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-shot-key-view"), button.rect));
                    if button.clicked() {
                        self.key_camera_from_free_view(index);
                    }
                    if matches!(self.project.actors[index].scene, Some(crate::project::SceneActor::CineCamera(_))) {
                        ui.menu_button("Lens Keys", |ui| self.lens_keys_menu(ui, index, self.transport.frame()));
                    }
                }
                if ui
                    .add_enabled(
                        self.pose_draft.is_some(),
                        egui::Button::new("Reset Preview"),
                    )
                    .clicked()
                {
                    self.pose_draft = None;
                }
            }
        });
        if let Some(index) = selected {
            let mut actor = self.project.actors[index].clone();
            if let Some(pose) = self.animated_pose(index) {
                pose.apply(&mut actor);
            }
            let original = Pose::capture(&actor);
            ui.horizontal_wrapped(|ui| {
                ui.label("Location");
                for i in 0..3 {
                    ui.add(
                        egui::DragValue::new(&mut actor.position[i])
                            .range(-100000. ..=100000.)
                            .speed(0.1),
                    );
                }
                ui.separator();
                ui.label("Rotation");
                for i in 0..3 {
                    ui.add(
                        egui::DragValue::new(&mut actor.rotation[i])
                            .range(-360000. ..=360000.)
                            .speed(0.4)
                            .suffix("°"),
                    );
                }
                ui.separator();
                ui.label("Scale");
                let mut scale = actor.effective_scale();
                if super::gizmo_xyz(ui, &mut scale, 0.001..=1000., 0.01, None) {
                    actor.set_effective_scale(scale);
                }
            });
            let edited = Pose::capture(&actor);
            if original != edited {
                self.transport.playing = false;
                self.pose_draft = Some((index, self.transport.frame(), edited));
                ui.ctx().request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::tests::{offscreen_gpu, snapshot},
        project::{SceneActor, SceneActorKind, Starter},
    };
    use anyhow::{Context as _, Result};

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn animation_editor_undocks_previews_cut_and_keys_without_a_second_timeline() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let dir = tempfile::tempdir()?;
        let mut project =
            Project::create_with_starter(dir.path(), "Animation Studio", Starter::Outdoor)?;
        let terrain = project.terrain_actor().context("terrain missing")?;
        let actor =
            project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 12., 24.))?;
        project.actors[actor].rotation.x = -15.;
        if let Some(SceneActor::CineCamera(settings)) = project.actors[actor].scene.as_mut() {
            settings.fov_deg = 62.;
            settings.lens = Some(crate::project::CineLens::default());
        }
        project.sequence.set_cut(12, actor, &project.actors)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.select_actor(terrain);
        app.toggle_sequencer();
        app.transport.seek(24);
        let size = [1360, 850];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let draw = |app: &mut Editor, events| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(output.textures_delta);
            output.shapes
        };
        let click = |app: &mut Editor, name| {
            draw(app, vec![]);
            draw(app, vec![]);
            let rect = ctx
                .data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
                .unwrap();
            let pos = rect.center();
            for pressed in [true, false] {
                draw(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            draw(app, vec![]);
        };
        click(&mut app, "test-seq-undock");
        assert!(app.animation_workspace.detached);
        assert!(
            !app.follow_camera_cuts,
            "preview must not lock the main viewport"
        );
        assert_eq!(app.animation_preview_camera().2, Some(actor));
        assert_eq!(
            app.animation_workspace.preview.as_ref().unwrap().fov_deg,
            62.
        );
        let frame = || ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-animation-preview-frame"))).unwrap();
        assert!((frame().aspect_ratio() - 16. / 9.).abs() < 0.001);
        let main_gate = app.gpu.sensor_aspect;
        click(&mut app, "test-animation-portrait");
        assert!(app.animation_workspace.portrait);
        assert!((frame().aspect_ratio() - 9. / 16.).abs() < 0.001);
        let preview = app.animation_workspace.preview.as_ref().unwrap();
        assert_eq!(preview.fov_deg, 62.);
        assert!(preview.sensor_aspect.is_none());
        assert_eq!(app.gpu.sensor_aspect, main_gate);
        assert!(!app.follow_camera_cuts);
        assert_eq!(app.transport.frame(), 24);
        click(&mut app, "test-animation-portrait");
        assert!((frame().aspect_ratio() - 16. / 9.).abs() < 0.001);
        assert!(app.animation_workspace.preview.as_ref().unwrap().sensor_aspect.is_some());
        let mut pose = app.project.actors[terrain].clone();
        pose.position.x += 3.;
        app.pose_draft = Some((terrain, 24, Pose::capture(&pose)));
        click(&mut app, "test-animation-key");
        assert_eq!(
            app.project.sequence.sample(terrain, 24),
            Some(Pose::capture(&pose))
        );
        assert!(app.pose_draft.is_none());
        app.select_actor(actor);
        app.camera.target.x += 8.;
        let free = app.camera;
        let (eye, aim) = free.ray_for(1., glam::Vec2::ZERO, app.free_view_config());
        click(&mut app, "test-shot-key-view");
        let key = app.project.sequence.sample(actor, 24).unwrap();
        assert!((key.position - eye).length() < 0.001);
        let (captured, fov) = app.scene_camera_at(actor).unwrap();
        let (_, actual_aim) = captured.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
        assert!((aim - actual_aim).length() < 0.001);
        assert_eq!(fov, 62., "capturing framing must not change lens settings");
        assert_eq!(app.camera, free, "capturing the free view must not move it");
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert_eq!(app.project.sequence.sample(actor, 24), None);
        app.run_command(&ctx, super::super::commands::Action::Redo);
        assert_eq!(app.project.sequence.sample(actor, 24), Some(key));
        if let Some(path) = std::env::var_os("RE5_ANIMATION_EDITOR_CAPTURE") {
            let shapes = draw(&mut app, vec![egui::Event::PointerGone]);
            snapshot(&gpu, &ctx, shapes, textures.borrow().clone(), size, path)?;
        }
        click(&mut app, "test-seq-dock");
        assert!(!app.animation_workspace.detached && app.show_sequencer);
        assert!(app.animation_workspace.preview.is_none());
        assert_eq!(app.transport.frame(), 24);
        assert!(app.save());
        assert_eq!(
            Project::open(&app.project.root)?
                .sequence
                .sample(terrain, 24),
            Some(Pose::capture(&pose))
        );
        assert_eq!(Project::open(&app.project.root)?.sequence.sample(actor, 24), Some(key));
        Ok(())
    }
}
