//! A separate authoring window for the same sequence, with a clean camera preview.
use super::*;

#[derive(Default)]
pub(super) struct AnimationWorkspace {
    pub(super) detached: bool,
    pub(super) portrait: bool,
    pub(super) preview: Option<Viewport>,
    pub(super) joint: Option<(usize, usize)>,
    focus_joint: bool,
    pub(super) pose_controls: bool,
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
            .default_size([900.0, 660.0])
            .default_pos([66., 94.])
            .max_size(size - Vec2::new(22., 45.))
            .min_size([500., 320.])
            .constrain_to(ctx.screen_rect())
            .vscroll(true)
            .drag_to_scroll(false)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let button = ui.button("Dock Timeline");
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-dock"), button.rect));
                    if button.clicked() {
                        self.animation_workspace.detached = false;
                    }
                    if ui.button("Actor Classes").clicked() { self.open_class_panel(None,0); }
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
                    let can_focus = self.animation_workspace.joint
                        .is_some_and(|(actor, _)| self.selected_actor == Some(actor));
                    let focus = ui.add_enabled(can_focus, egui::Button::new("Focus Joint")
                        .selected(self.animation_workspace.focus_joint))
                        .on_hover_text("Follow the selected joint. Click again to return to Shot View.");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(
                        egui::Id::new("test-skeleton-focus"),
                        (focus.id, focus.rect.intersect(ui.clip_rect()), focus.enabled()),
                    ));
                    if focus.clicked() {
                        self.animation_workspace.focus_joint = !self.animation_workspace.focus_joint;
                    }
                    let curves = ui.toggle_value(&mut self.show_transform_curves, "Curves");
                    let play = ui.button(if self.transport.playing { "Pause" } else { "Play" });
                    if play.clicked() {
                        self.run_sequence_shortcut(super::commands::Action::SeqToggle);
                    }
                    #[cfg(test)]
                    for (label, button) in [("test-workspace-curves", &curves), ("test-workspace-play", &play)] {
                        ui.ctx().data_mut(|d| d.insert_temp(
                            egui::Id::new(label),
                            (button.id, button.rect.intersect(ui.clip_rect()), button.enabled()),
                        ));
                    }
                    #[cfg(not(test))]
                    let _ = curves;
                    if self.animation_workspace.focus_joint {
                        ui.weak("Joint inspection");
                    } else {
                        ui.weak("Shot preview follows Camera Cuts");
                    }
                });
                ui.separator();
                let selected_rig = self.selected_actor.and_then(|i| {
                    let item = self.project.actors.get(i)?;
                    self.project.assets.get(item.asset)?.mesh.rig.as_ref().map(|rig| (i, rig.clone()))
                });
                if let Some((actor, rig)) = selected_rig {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(Vec2::new(250., 166.),
                            egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_max_width(250.);
                                self.skeleton_browser(ui, actor, &rig);
                                if self.animation_workspace.pose_controls {
                                    ui.separator();
                                    self.skeleton_controls(ui);
                                }
                            });
                        ui.separator();
                        let width = ui.available_width();
                        ui.allocate_ui_with_layout(Vec2::new(width, 160.),
                            egui::Layout::top_down(egui::Align::Min), |ui| self.animation_upper_pane(ui));
                    });
                } else {
                    self.animation_workspace.joint = None;
                    self.animation_workspace.focus_joint = false;
                    self.animation_upper_pane(ui);
                }
                ui.separator();
                self.animation_transform(ui);
                ui.separator();
                ui.allocate_ui_with_layout(
                    // Passing the scroll area's remaining height into the
                    // timeline creates positive feedback as controls expand.
                    // Keep a bounded timeline panel and scroll short windows.
                    Vec2::new(ui.available_width(), 224.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.sequencer_body(ui),
                );
            });
        if !open && self.show_sequencer {
            // Closing the floating workspace restores the docked timeline and current pose.
            self.animation_workspace.detached = false;
        }
    }

    fn animation_upper_pane(&mut self, ui: &mut egui::Ui) {
        if !self.show_transform_curves {
            self.animation_preview(ui);
        } else if ui.available_width() >= 610. {
            ui.horizontal_top(|ui| {
                let width = ui.available_width() * 0.55;
                ui.allocate_ui_with_layout(Vec2::new(width, 160.), egui::Layout::top_down(egui::Align::Min),
                    |ui| { ui.set_max_width(width); self.animation_preview(ui); });
                ui.separator();
                self.curve_contents(ui, 145.);
            });
        } else {
            ui.strong("Transform Curves");
            self.curve_contents(ui, 145.);
        }
    }

    fn skeleton_browser(&mut self, ui: &mut egui::Ui, actor: usize, rig: &crate::rig::Rig) {
        ui.strong("Skeleton");
        if self.animation_workspace.joint.is_some_and(|(selected, _)| selected != actor) {
            self.animation_workspace.joint = None;
            self.animation_workspace.focus_joint = false;
            self.animation_workspace.pose_controls = false;
        }
        let joint = self.animation_workspace.joint
            .and_then(|(_, node)| rig.body_pose.skeleton.iter().find(|joint| joint.node == node));
        ui.horizontal(|ui| {
            let role = joint.and_then(|joint| joint.role.as_deref());
            let supported = match role {
                Some("hips") => rig.body_pose.supports(crate::rig::body_pose::Channel::Pelvis),
                Some("head") => rig.body_pose.supports(crate::rig::body_pose::Channel::Head),
                Some("leftHand") => rig.supports_left_hand() || rig.body_pose.supports(crate::rig::body_pose::Channel::LeftHand),
                Some("rightHand") => rig.supports_right_hand() || rig.body_pose.supports(crate::rig::body_pose::Channel::RightHand),
                Some("leftFoot") => rig.supports_foot(crate::pose_ik::Foot::Left),
                Some("rightFoot") => rig.supports_foot(crate::pose_ik::Foot::Right),
                Some(role) => crate::rig::body_pose::Channel::from_role(role).is_some_and(|channel| rig.body_pose.supports(channel)),
                None => false,
            };
            let controls = ui.add_enabled(supported,
                egui::Button::new("Controls").selected(self.animation_workspace.pose_controls && supported));
            if controls.clicked() { self.animation_workspace.pose_controls = !self.animation_workspace.pose_controls; }
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-skeleton-controls"), controls.rect));
        });
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt(("skeleton", actor)).max_height(124.)
            .auto_shrink([false, true]).show_rows(ui, ui.spacing().interact_size.y,
                rig.body_pose.skeleton.len(), |ui, range| {
                for bone in &rig.body_pose.skeleton[range] {
                    ui.horizontal(|ui| {
                        ui.add_space((bone.depth.min(10) * 8) as f32);
                        let label = truncate(&bone.label, 24);
                        let selected = self.animation_workspace.joint == Some((actor, bone.node));
                        let response = ui.selectable_label(selected, label)
                            .on_hover_text(bone.role.as_deref().unwrap_or(&bone.label));
                        if response.clicked() { clicked = Some(bone.node); }
                        #[cfg(test)]
                        if let Some(role) = &bone.role {
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-skeleton-joint", role)), response.rect));
                        }
                    });
                }
            });
        if let Some(node) = clicked { self.animation_workspace.joint = Some((actor, node)); }
    }

    fn skeleton_controls(&mut self, ui: &mut egui::Ui) {
        use crate::{pose_ik::Foot, rig::body_pose::Channel};
        let Some((actor, node)) = self.animation_workspace.joint.filter(|(actor, _)| self.selected_actor == Some(*actor)) else { return; };
        let Some(role) = self.project.assets[self.project.actors[actor].asset].mesh.rig.as_ref()
            .and_then(|rig| rig.body_pose.skeleton.iter().find(|joint| joint.node == node)?.role.as_deref())
        else { return; };
        let frame = self.transport.frame();
        let target = match role {
            "hips" => Some(Channel::Pelvis),
            _ => Channel::from_role(role),
        };
        let hand = match role { "leftHand" => Some(false), "rightHand" => Some(true), _ => None };
        let foot = match role { "leftFoot" => Some(Foot::Left), "rightFoot" => Some(Foot::Right), _ => None };
        ui.push_id(("skeleton-pose-panel", actor, node), |ui| {
            if let Some(right) = hand { self.hand_target_menu(ui, actor, frame, right); }
            if let Some(foot) = foot {
                self.foot_plants_menu(ui, actor, frame, Some(foot));
                self.foot_target_menu(ui, actor, frame, foot);
            }
            if let Some(channel) = target { self.body_control_menu(ui, actor, frame, channel); }
        });
    }

    fn skeleton_camera(&self) -> Option<OrbitCamera> {
        let (actor, node) = self.animation_workspace.joint.filter(|_| self.animation_workspace.focus_joint)?;
        if self.selected_actor != Some(actor) { return None; }
        let item = self.project.actors.get(actor)?;
        let rig = self.project.assets.get(item.asset)?.mesh.rig.as_ref()?;
        let world = self.widget_ui.actor_transform(actor, self.actor_visual_transform(actor, item));
        let sample = self.project.character_pose_sample(actor, item, rig, self.transport.frame() as f32, self.project.sequence.fps, world, None);
        let target = world.transform_point3(rig.joint_position(sample, node)?);
        if !target.is_finite() { return None; }
        let mut camera = self.camera;
        camera.target = target;
        camera.distance = (world.x_axis.truncate().length() * 2.1).clamp(0.35, 100.);
        Some(camera)
    }

    fn animation_preview_camera(&self) -> (OrbitCamera, ViewConfig, Option<usize>) {
        let free = self.free_view_config();
        if let Some(camera) = self.skeleton_camera() { return (camera, free, None); }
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
        let label = shot.map_or(if self.animation_workspace.focus_joint && camera != self.camera { "Joint Preview" } else { "Free View" }, |index| {
            self.project.actors[index].name.as_str()
        });
        ui.weak(format!("{label} / Frame {:04}", self.transport.frame()));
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
        let room = self.active_room_lighting();
        let camera_settings = shot.and_then(|i| self.resolved_scene_camera_at(i).map(|(_, settings)| settings));
        let exposure = camera_settings.and_then(|settings| settings.exposure_ev).unwrap_or_else(|| self.viewport_exposure_ev());
        let performance = self.chrome.performance;
        let post_show = self.chrome.show.post;
        // Evaluate actor data once before borrowing the preview renderer.
        let transforms: Vec<_> = self
            .project
            .actors
            .iter()
            .enumerate()
            .map(|(i, actor)| self.actor_visual_transform(i, actor))
            .collect();
        let eye = camera.ray_for(1., glam::Vec2::ZERO, config).0;
        let bloom_taps = performance.bloom_taps();
        let mut grade = if bloom_taps > 0 {
            let grade = crate::project::resolve_post_grade(
                crate::viewport::DisplayGrade { bloom_taps, ..self.display_grade() }, camera_settings, eye,
                self.project.actors.iter().zip(transforms.iter().copied()).filter(|(actor, _)| actor.visible),
            );
            post_show.apply(grade)
        } else {
            crate::viewport::DisplayGrade { bypass_custom_lut: true, ..Default::default() }
        };
        grade.edge_aa = performance.edge_aa;
        grade.fxaa = performance.fxaa;
        self.prepare_asset_modes(false);
        self.refresh_rig_poses_at_eye(None, camera.ray_for(1., glam::Vec2::ZERO, config).0, false);
        let cine_settings = shot
            .filter(|&i| matches!(self.project.actors[i].scene, Some(crate::project::SceneActor::CineCamera(_))))
            .and(camera_settings);
        let focus_blur = cine_settings.filter(|_| self.chrome.show.post.depth_of_field)
            .and_then(crate::project::CameraSettings::focus_blur);
        let environment = self.active_environment_probe();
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
            cine_settings.and_then(|settings| settings.lens)
                .and_then(crate::project::CineLens::gate_aspect)
        };
        preview.near_clip = config.near_clip;
        preview.far_clip = config.far_clip;
        preview.exposure_ev = exposure;
        preview.sync_color_lut(&self.gpu);
        preview.display_grade = grade;
        preview.screen_ambient_occlusion = post_show.ambient_occlusion;
        preview.finish_frame = self.transport.frame();
        preview.temporal_aa = performance.temporal_aa;
                    preview.reprojected_taa=false;
        preview.msaa4 = performance.msaa4;
        preview.focus_blur = focus_blur;
        preview.particle_time = self.transport.frame() as f32 / project.sequence.fps.max(1) as f32;
        preview.cloud_time = preview.particle_time;
        preview.set_environment(environment.as_ref());
        preview.set_timeline_scene_effects(effects, &project.sequence, &project.blueprint, self.show_sequencer, self.weather_live_seconds);
        if !self.chrome.show.particles { preview.hide_precipitation(); }
        preview.apply_shadow_tier(performance.shadow_tier);
        preview.set_baked_shadow(shadow.filter(|_| performance.shadow_tier != 1));
        preview.set_room_lighting(room);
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

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn animation_workspace_authors_skeleton_pose_tracks_and_keeps_source_clips() -> Result<()> {
        use crate::{editor::commands::Action, pose_ik::{Foot, FootKey}, rig::{body_pose::Channel, Playback, Section}};
        let gpu = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Animation workspace adapter: {:?}", gpu.adapter.get_info());
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let body = dir.path().join("body.vrm");
        let hand = dir.path().join("hand.vrm");
        let foot = dir.path().join("foot.vrm");
        crate::rig::face_bones::test_avatar(&body)?;
        crate::rig::test_hand_avatar(&hand)?;
        crate::rig::test_foot_avatar(&foot)?;
        let mut actors = Vec::new();
        for file in [body, hand, foot] {
            let asset = project.import(&file)?;
            let actor = project.place(asset)?;
            project.actors[actor].animation_sections = vec![Section { playback: Playback::new(0), end: 24 }];
            project.actors[actor].position.x = actors.len() as f32 * 4.;
            actors.push(actor);
        }
        let [body, hand, foot] = actors.try_into().unwrap();
        let pose = Pose::capture(&project.actors[body]);
        project.sequence.key(body, 0, pose)?;
        project.sequence.key(body, 24, Pose { position: pose.position + Vec3::X * 0.15, ..pose })?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let clips: Vec<_> = actors_sections(&app.project, [body, hand, foot]);
        app.select_actor(body);
        app.open_animation_editor();
        app.transport.seek(3);
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
                    predicted_dt: 1. / 24.,
                    events,
                    ..Default::default()
                },
                |ctx| app.animation_editor(ctx),
            );
        };
        let gesture = |app: &mut Editor, id, name: &str, drag: f32| {
            for _ in 0..2 { draw(app, vec![]); }
            let pos = ctx.data(|d| d.get_temp::<Rect>(id)).unwrap_or_else(|| panic!(
                "missing control {name} ({id:?}); actor={:?} joint={:?} frame={} detached={} controls={}",
                app.selected_actor, app.animation_workspace.joint, app.transport.frame(),
                app.animation_workspace.detached, app.animation_workspace.pose_controls,
            )).center();
            let pointer = |point, pressed| egui::Event::PointerButton {
                pos: point, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            };
            draw(app, vec![egui::Event::PointerMoved(pos), pointer(pos, true)]);
            let end = pos + egui::vec2(drag, 0.);
            if drag != 0. {
                draw(app, vec![egui::Event::PointerMoved(pos.lerp(end, 0.5))]);
                draw(app, vec![egui::Event::PointerMoved(end)]);
            }
            draw(app, vec![pointer(end, false)]);
            draw(app, vec![]);
        };
        let click = |app: &mut Editor, id, name| gesture(app, id, name, 0.);
        let controls = egui::Id::new("test-skeleton-controls");
        let button = |channel, action| egui::Id::new(("test-body-button", channel, action));
        let activate = |app: &mut Editor, info: egui::Id, label: &str| {
            draw(app, vec![egui::Event::PointerGone]);
            let (id, visible, enabled) = ctx.data(|d| d.get_temp::<(egui::Id, Rect, bool)>(info))
                .unwrap_or_else(|| panic!("missing {label} command"));
            assert!(enabled && visible.width() >= 24. && visible.height() >= 10.,
                "{label} must be enabled and visible: {visible:?}");
            ctx.memory_mut(|mem| mem.request_focus(id));
            let enter = |pressed| egui::Event::Key {
                key: egui::Key::Enter, physical_key: None, pressed, repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            draw(app, vec![enter(true)]);
            draw(app, vec![enter(false)]);
        };
        let joint = |role| egui::Id::new(("test-skeleton-joint", role));

        let rig = app.project.assets[app.project.actors[body].asset].mesh.rig.as_ref().unwrap();
        assert!(rig.body_pose.supports(Channel::Pelvis));
        assert!(rig.body_pose.supports(Channel::Head));
        assert!(rig.body_pose.skeleton.iter().any(|bone| bone.role.as_deref() == Some("hips")));
        assert!(rig.body_pose.skeleton.iter().any(|bone| bone.role.as_deref() == Some("head")));

        click(&mut app, joint("hips"), "hips joint");
        assert_eq!(app.selected_actor, Some(body), "hips click lost the rig actor");
        assert!(app.animation_workspace.detached, "hips click closed the workspace");
        assert_eq!(app.animation_workspace.joint, Some((body, 1)), "hips click did not select the expected joint");
        click(&mut app, controls, "show skeleton controls");
        assert!(app.animation_workspace.pose_controls);
        gesture(&mut app, egui::Id::new(("test-body-value", Channel::Pelvis, 1_usize)), "pelvis Y", 48.);
        activate(&mut app, button(Channel::Pelvis, "key"), "set pelvis key");
        let shift = app.project.actors[body].body_pose_keys[&Channel::Pelvis][&3];
        assert!(shift.y > 0.05, "pelvis control did not key: {shift:?}");
        click(&mut app, joint("head"), "head joint");
        assert_eq!(app.animation_workspace.joint, Some((body, 2)));
        gesture(&mut app, egui::Id::new(("test-body-value", Channel::Head, 2_usize)), "head roll", 90.);
        activate(&mut app, button(Channel::Head, "key"), "set head key");
        let rotation = app.project.actors[body].body_pose_keys[&Channel::Head][&3];
        assert!(rotation.z > 5., "head control did not key: {rotation:?}");
        assert_eq!(app.animation_workspace.joint, Some((body, 2)),
            "head edit changed the selected workspace joint");
        assert_eq!(app.selected_actor, Some(body), "head edit changed the selected actor");
        app.camera.target = Vec3::new(9., 3., -5.);
        let original_camera = app.camera;
        let edited = &app.project.actors[body];
        let rig = app.project.assets[edited.asset].mesh.rig.as_ref().unwrap();
        let world = app.widget_ui.actor_transform(body, app.actor_visual_transform(body, edited));
        let pose = edited.evaluated_rig_sample(rig, 3., app.project.sequence.fps, || world);
        let expected_joint = world.transform_point3(rig.joint_position(pose, 2).unwrap());
        assert!(expected_joint.distance(original_camera.target) > 1.);
        activate(&mut app, egui::Id::new("test-skeleton-focus"), "focus joint");
        assert!(app.animation_workspace.focus_joint,
            "Focus Joint did not toggle on: selected actor {:?}; joint {:?}; detached {}",
            app.selected_actor, app.animation_workspace.joint, app.animation_workspace.detached);
        let (camera, _, shot) = app.animation_preview_camera();
        assert!(shot.is_none());
        assert!(camera.target.distance(expected_joint) < 1e-5,
            "workspace camera targets {:?}, expected head joint {expected_joint:?}", camera.target);
        assert_eq!(app.camera, original_camera, "joint framing must not edit main viewport or shot cameras");

        app.run_command(&ctx, Action::Undo);
        assert!(!app.project.actors[body].body_pose_keys.contains_key(&Channel::Head));
        app.run_command(&ctx, Action::Redo);
        assert_eq!(app.project.actors[body].body_pose_keys[&Channel::Head][&3], rotation);
        activate(&mut app, egui::Id::new("test-workspace-curves"), "inline curves");
        assert!(app.show_transform_curves);
        assert!(ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-animation-curve-contents"))).is_some());
        activate(&mut app, egui::Id::new("test-workspace-play"), "play");
        assert!(app.transport.playing, "workspace transport is unavailable");
        app.transport.pause();
        app.transport.seek(12);
        activate(&mut app, button(Channel::Head, "zero"), "key zero head");
        assert_eq!(app.project.actors[body].body_pose_keys[&Channel::Head][&12], Vec3::ZERO);
        assert!(app.edit_body_pose(body, Channel::Pelvis, 12, Some(Vec3::ZERO)));
        assert!(!app.edit_body_pose(body, Channel::Pelvis, 12, Some(Vec3::splat(f32::NAN))));
        assert!(!app.edit_body_pose(hand, Channel::Pelvis, 12, Some(Vec3::ZERO)));

        let wrist = Vec3::new(0.65, 1.1, 0.15);
        assert!(app.edit_hand_target(hand, 3, Some(wrist), false, false));
        assert!(app.edit_hand_target(hand, 8, None, true, false));
        assert!(app.project.actors[hand].left_hand_keys.is_empty());
        app.run_command(&ctx, Action::Undo);
        assert_eq!(app.project.actors[hand].left_hand_keys[&3], wrist);
        let ankle = Vec3::new(8.22, 1.19, 0.14);
        assert!(app.edit_foot_plant(foot, Foot::Left, 3, Some(FootKey::Plant(ankle))));
        assert!(app.edit_foot_plant(foot, Foot::Left, 8, Some(FootKey::Release)));

        assert_eq!(actors_sections(&app.project, [body, hand, foot]), clips);
        assert!(app.save());
        let reopened = Project::open_existing(dir.path())?;
        assert_eq!(actors_sections(&reopened, [body, hand, foot]), clips);
        assert_eq!(reopened.actors[body].body_pose_keys, app.project.actors[body].body_pose_keys);
        let item = &reopened.actors[body];
        let rig = reopened.assets[item.asset].mesh.rig.as_ref().unwrap();
        let mesh = |sample| rig.skin_sample(sample).unwrap().into_iter().map(|vertex| vertex.position).collect::<Vec<_>>();
        for at in [2., 3., 6., 12., 18.] {
            let sample = item.rig_sample(rig, at, reopened.sequence.fps);
            let clean = rig.sample(item.playback, &item.animation_sections, at, reopened.sequence.fps);
            assert_eq!(sample, app.project.actors[body].rig_sample(rig, at, app.project.sequence.fps));
            if (3. ..12.).contains(&at) {
                assert_ne!(mesh(sample), mesh(clean));
            } else {
                assert_eq!(mesh(sample), mesh(clean), "keyed resets must return to source clip at frame {at}");
            }
        }
        Ok(())
    }

    fn actors_sections(project: &Project, indices: [usize; 3]) -> Vec<Vec<crate::rig::Section>> {
        indices.into_iter().map(|actor| project.actors[actor].animation_sections.clone()).collect()
    }
}
