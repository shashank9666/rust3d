//! Place Actors commands, inspector controls and camera pilot.
use super::{add_menu::AddItem, modes::Shape, *};
use crate::project::{Actor, SceneActor, SceneActorKind};
use glam::{Mat4, Quat};

impl Editor {
    pub(super) fn add_item_available(&self, item: AddItem) -> bool {
        use AddItem::*;
        if item == WaterLake {
            return self.gpu.supports_lakes();
        }
        !matches!(
            item,
            PlayerStart
                | BoxTrigger
                | SphereTrigger
                | CameraShakeSourceActor
                | CameraRigCrane
                | CameraRigRail
                | CineCameraRigRail
                | LocalFogVolume
                | BlockingVolume
        )
    }

    pub(super) fn place_add_item(&mut self, item: AddItem, at: Option<Vec3>) -> bool {
        self.place_add_item_with_history(item, at, true)
    }

    pub(super) fn place_add_item_with_history(&mut self, item: AddItem, at: Option<Vec3>, history: bool) -> bool {
        use AddItem::*;
        if !self.add_item_available(item) {
            return false;
        }
        match item {
            ImportContent => {
                self.open_import(false);
                return false;
            }
            ContentBrowser => {
                if !self.show_content {
                    self.drawer_open = true;
                }
                return false;
            }
            MediaPlate => return self.place_media_plate(at),
            Fab | PlaceActorsPanel => return false, // handled by the menu
            _ => {}
        }
        let shape = match item {
            Cube | BoxBrush => Some(Shape::Box),
            Sphere | SphereBrush => Some(Shape::Sphere),
            Cylinder | CylinderBrush => Some(Shape::Cylinder),
            Cone | ConeBrush => Some(Shape::Cone),
            Plane | PlaneBrush => Some(Shape::Plane),
            _ => None,
        };
        if let Some(shape) = shape {
            let is_brush = matches!(
                item,
                BoxBrush | SphereBrush | CylinderBrush | ConeBrush | PlaneBrush
            );
            let count = self.project.actors.len();
            if let Some(&asset) = self.stock_shape_assets.get(&item) {
                let view = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.));
                let position = at.unwrap_or_else(|| self.drop_position(view, view.center()));
                self.place_asset(asset, Some(position));
            } else {
                let size = if is_brush { 4. } else { 2. };
                self.author_mesh_at(shape, Vec3::splat(size), 24, is_brush, None, at);
                if let Some(actor) = self.project.actors.get(count) {
                    self.stock_shape_assets.insert(item, actor.asset);
                }
            }
            return self.project.actors.len() > count;
        }
        let kind = match item {
            EmptyActor => SceneActorKind::Empty,
            DirectionalLight => SceneActorKind::DirectionalLight,
            PointLight => SceneActorKind::PointLight,
            SpotLight => SceneActorKind::SpotLight,
            RectLight => SceneActorKind::RectLight,
            SkyLight => SceneActorKind::SkyLight,
            CameraActor => SceneActorKind::Camera,
            CineCameraActor => SceneActorKind::CineCamera,
            LevelSequenceActor => SceneActorKind::LevelSequence,
            ExponentialHeightFog => SceneActorKind::HeightFog,
            SkyAtmosphere => SceneActorKind::SkyAtmosphere,
            VolumetricCloud => SceneActorKind::VolumetricCloud,
            WaterLake => SceneActorKind::WaterLake,
            BoundsVolume | PostProcessVolume => SceneActorKind::Volume,
            ParticleEmitter => SceneActorKind::ParticleEmitter,
            _ => return false,
        };
        let camera_kind = matches!(kind, SceneActorKind::Camera | SceneActorKind::CineCamera);
        let view = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.));
        let (camera, config) = self.displayed_view();
        let (eye, rotation) = Self::camera_pose_from_view(camera, config);
        let surface = || self.drop_position(view, view.center());
        let position = match (kind, at) {
            (SceneActorKind::Camera | SceneActorKind::CineCamera, None) => eye,
            (_, Some(p)) => p,
            _ => surface(),
        } + match kind {
            SceneActorKind::PointLight | SceneActorKind::SpotLight | SceneActorKind::RectLight => {
                Vec3::Y * 3.
            }
            SceneActorKind::WaterLake => Vec3::Y * 0.4,
            SceneActorKind::Camera | SceneActorKind::CineCamera if at.is_some() => Vec3::Y * 1.6,
            _ => Vec3::ZERO,
        };
        let before = history.then(|| self.history_snapshot()).flatten();
        match self.project.place_scene_actor(kind, position) {
            Ok(index) => {
                if item == PostProcessVolume {
                    let mut name = "Post Process Volume".to_owned();
                    let mut suffix = 2;
                    while self.project.actors.iter().enumerate().any(|(i, a)| i != index && a.name == name) {
                        name = format!("Post Process Volume {suffix}");
                        suffix += 1;
                    }
                    let actor = &mut self.project.actors[index];
                    actor.name = name;
                    if let Some(SceneActor::Volume(volume)) = &mut actor.scene {
                        volume.unbound = true;
                        volume.post = Some(Default::default());
                    }
                } else {
                    let actor = &mut self.project.actors[index];
                    if camera_kind {
                        actor.rotation = rotation;
                    } else if matches!(kind, SceneActorKind::SpotLight | SceneActorKind::RectLight) {
                        actor.rotation = Vec3::new(-65., 0., 0.);
                    } else if kind == SceneActorKind::DirectionalLight {
                        actor.rotation = Vec3::new(-42., 32., 0.);
                    }
                }
                let asset = self.project.actors[index].asset;
                if asset == self.meshes.len() {
                    self.meshes
                        .push(self.gpu.upload(&self.project.assets[asset].mesh));
                }
                self.select_actor(index);
                self.selected_asset = None;
                self.actors_search.clear();
                self.dirty = true;
                if kind == SceneActorKind::LevelSequence && !self.show_sequencer {
                    self.toggle_sequencer();
                }
                self.status = (true, format!("Added {}", self.project.actors[index].name));
                if history {
                    self.record_edit("Place Actor", before);
                }
                true
            }
            Err(err) => {
                self.status = (false, format!("{err:#}"));
                false
            }
        }
    }

    pub(super) fn camera_pose_from_view(camera: OrbitCamera, config: ViewConfig) -> (Vec3, Vec3) {
        let view = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.));
        let (eye, forward) = Self::screen_ray(camera, config, view, view.center());
        let eye = if config.projection.is_orthographic()
            && !matches!(config.projection, Projection::CameraOrthographic { .. }) {
            camera.target - forward * camera.distance
        } else {
            eye
        };
        let up = camera.matrix_for(1., config).row(1).truncate().normalize_or_zero();
        let rotation = Mat4::look_to_rh(Vec3::ZERO, forward, up).inverse();
        let (x, y, z) = Quat::from_mat4(&rotation).to_euler(glam::EulerRot::XYZ);
        (eye, Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees()))
    }

    pub(super) fn actor_visual_transform(&self, index: usize, actor: &Actor) -> Mat4 {
        let world = self.actor_unattached_transform(index, actor);
        let seq = &self.project.sequence;
        if let Some(link) = seq.socket_attachments.get(&index).filter(|_| actor.physics.is_none()) {
            if let Some(owner) = self.project.actors.get(link.owner) {
                if let Some(rig) = self.project.assets[owner.asset].mesh.rig.as_ref() {
                    let owner_world = self.actor_unattached_transform(link.owner, owner);
                    let frame = self.transport.frame() as f32;
                    if let Some(attached) =
                        crate::skeleton::live_transform(seq, &self.project.blueprint, link, owner, rig, owner_world, world, frame)
                    {
                        return attached;
                    }
                }
            }
        }
        world
    }

    fn actor_unattached_transform(&self, index: usize, actor: &Actor) -> Mat4 {
        if self.transport.playing && self.gizmo_pose(index).is_none() {
            if let Some(matrix) = self.physics_preview.transforms.get(&index) {
                return *matrix;
            }
        }
        let pose = self.gizmo_pose(index).or_else(|| self.animated_pose(index));
        let procedural = self.project.blueprint.adjustment(
            index,
            self.transport.frame(),
            self.project.sequence.fps,
        );
        actor.authored_transform(pose, procedural.as_ref())
    }

    pub(super) fn active_scene_camera(&self) -> Option<(OrbitCamera, f32)> {
        let index = self.active_camera_index()?;
        let (view, settings) = self.active_pilot_view(index)?;
        Some((view, settings.map_or_else(|| self.free_view_config().fov_deg, |s| s.fov_deg)))
    }

    pub(super) fn active_pilot_view(
        &self,
        index: usize,
    ) -> Option<(OrbitCamera, Option<crate::project::CameraSettings>)> {
        if let Some((view, settings)) = self.resolved_scene_camera_at(index) {
            return Some((view, Some(settings)));
        }
        let actor = self.project.actors.get(index)?;
        if !actor.visible {
            return None;
        }
        let transform = self.actor_visual_transform(index, actor);
        crate::project::orbit_view_from_transform(transform).map(|view| (view, None))
    }

    pub(super) fn scene_camera_at(&self, index: usize) -> Option<(OrbitCamera, f32)> {
        let (view, settings) = self.resolved_scene_camera_at(index)?;
        Some((view, settings.fov_deg))
    }

    pub(super) fn resolved_scene_camera_at(
        &self,
        index: usize,
    ) -> Option<(OrbitCamera, crate::project::CameraSettings)> {
        let actor = self.project.actors.get(index)?;
        let (SceneActor::Camera(settings) | SceneActor::CineCamera(settings)) =
            actor.scene_at(self.transport.frame as f32)?
        else {
            return None;
        };
        let transform = self.actor_visual_transform(index, actor);
        let target_world = |target| {
            let actor = self.project.actors.get(target)?;
            Some(self.actor_visual_transform(target, actor))
        };
        let view = settings.orbit_view(index, transform, target_world)?;
        let view = settings.with_shake(
            view,
            self.transport.frame as f32,
            self.project.sequence.fps,
        );
        Some((view, settings.with_tracking_focus(index, view, |target| {
            self.focus_target_at(target, settings.focus_on_face)
        })))
    }

    fn focus_target_at(&self, index: usize, face: bool) -> Option<Mat4> {
        let actor = self.project.actors.get(index)?;
        let world = self.actor_visual_transform(index, actor);
        if !face || !actor.visible { return Some(world); }
        Some(self.project.blueprint.portrait_focus_transform(
            index, actor, self.project.assets.get(actor.asset)?.mesh.rig.as_deref(),
            self.transport.frame() as f32, self.project.sequence.fps, world,
        ))
    }

    pub(super) fn open_post_effects(&self, ctx: &egui::Context) {
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("camera-post-effects-open"), true);
            data.remove::<usize>(egui::Id::new("camera-post-effects-camera"));
        });
    }

    fn main_post_overview(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Viewport Render Status & Show Flags")
            .default_open(false)
            .show(ui, |ui| {
                ui.small("Active in the last rendered frame. The camera inset and final export are separate.");
                if let Some((grade, dof, ao, msaa, taa)) = self.gpu.post_preview_snapshot() {
                    let aa = if msaa { "4× MSAA" } else if grade.fxaa { "FXAA-style" }
                        else if grade.edge_aa { "Edge AA" } else { "Off" };
                    ui.label(format!("Anti-aliasing: {aa}{}", if taa { " + stationary temporal AA" } else { "" }));
                    let defaults = crate::viewport::DisplayGrade::default();
                    let transform = if self.gpu.preview_uses_custom_lut() {
                        "Project .cube LUT"
                    } else if grade.aces_sdr && !grade.neutral_lut {
                        "ACES 1.3 SDR"
                    } else if grade.filmic || grade.aces_sdr {
                        "Filmic"
                    } else {
                        "None"
                    };
                    ui.label(format!("Display transform: {transform}"));
                    ui.horizontal_wrapped(|ui| {
                        for (name, on) in [
                            ("Depth of Field", dof), ("Ambient Occlusion", ao),
                            ("Bloom", grade.bloom > 0.), ("Vignette", grade.vignette > 0.),
                            ("Film Grain", grade.film_grain > 0.), ("Outline", grade.outline > 0.),
                            ("Lens Dirt", grade.lens_dirt > 0. && grade.bloom > 0.),
                            ("Chromatic Aberration", grade.chromatic_aberration > 0.),
                            ("Pixelation", grade.pixelation > 1.), ("Sharpen", grade.sharpen > 0.),
                            ("Lens Distortion", grade.lens_distortion.abs() > 0.001),
                            ("Lens Flare", grade.lens_flare > 0.), ("Reflections (SSR)", grade.ssr > 0.),
                            ("Screen-space GI", grade.gi > 0.), ("Spotlight Bounce (configured)",grade.spot_bounce>0.), ("Auto Exposure", grade.auto_exposure > 0.),
                            ("White Balance", grade.temperature != 0. || grade.tint != 0.),
                            ("Color Grading", grade.contrast != defaults.contrast || grade.saturation != defaults.saturation
                                || grade.gamma != 1. || grade.wheel_gamma != 1. || grade.gain != defaults.gain
                                || grade.lift != defaults.lift || grade.shadows != defaults.shadows
                                || grade.midtones != defaults.midtones || grade.highlights != defaults.highlights),
                            ("Film Curve", grade.film_toe != 0. || grade.film_shoulder != 0.
                                || grade.film_black_clip != 0. || grade.film_white_clip != 1.),
                        ] {
                            let color = if on { egui::Color32::from_rgb(128, 213, 166) } else { ui.visuals().weak_text_color() };
                            ui.colored_label(color, format!("{name}: {}", if on { "On" } else { "Off" }));
                        }
                    });
                } else {
                    ui.weak("No viewport frame yet.");
                }
                self.chrome.performance.draw_msaa_toggle(ui, self.gpu.hardware_msaa_supported());
                ui.separator();
                ui.strong("Viewport Visibility Toggles");
                self.chrome.show.post.preview_panel(ui, self.chrome.performance.bloom_taps() == 0);
            });
    }

    fn post_target_candidate(&self) -> Option<usize> {
        let is_post_target = |index: usize| {
            matches!(
                self.project.actors.get(index).and_then(|actor: &Actor| actor.scene),
                Some(SceneActor::Volume(_) | SceneActor::CineCamera(_) | SceneActor::Camera(_))
            )
        };
        if let Some(selected) = self.selected_actor.filter(|&i| is_post_target(i)) {
            return Some(selected);
        }
        if let Some(volume) = (0..self.project.actors.len()).find(|&i| {
            matches!(self.project.actors[i].scene, Some(SceneActor::Volume(v)) if v.post.is_some())
        }) {
            return Some(volume);
        }
        if let Some(cine) = self.portrait_camera_candidate() {
            return Some(cine);
        }
        (0..self.project.actors.len()).find(|&i| is_post_target(i))
    }

    pub(super) fn post_effects_window(&mut self, ctx: &egui::Context) {
        let open_id = egui::Id::new("camera-post-effects-open");
        let camera_id = egui::Id::new("camera-post-effects-camera");
        let mut open = ctx.data(|data| data.get_temp::<bool>(open_id)).unwrap_or(false);
        if !open { return; }
        let mut index = ctx.data(|data| data.get_temp::<usize>(camera_id)).filter(|&i| {
            matches!(
                self.project.actors.get(i).and_then(|actor| actor.scene),
                Some(SceneActor::Volume(_) | SceneActor::CineCamera(_) | SceneActor::Camera(_))
            )
        }).or_else(|| self.post_target_candidate());
        let mut close_for_settings = false;
        egui::Window::new("Post Effects")
            .id(egui::Id::new("camera-post-effects-window"))
            .open(&mut open)
            .default_width(430.)
            .default_height(580.)
            .vscroll(true)
            .show(ctx, |ui| {
                self.main_post_overview(ui);
                if self.chrome.performance.bloom_taps() == 0 {
                    ui.weak("Post-processing grade is hidden by Low viewport scalability. Export settings are unchanged.");
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("+ Add Post Process Volume").on_hover_text("Create an Unbound Post Process Volume that applies across the whole level.").clicked() {
                        if self.place_add_item(AddItem::PostProcessVolume, None) {
                            index = self.selected_actor;
                        }
                    }
                    if ui.button("Project Defaults...").on_hover_text("Open Edit > Project Settings > Rendering > Default Postprocessing.").clicked() {
                        close_for_settings = true;
                    }
                });
                ui.add_space(2.);
                egui::ComboBox::from_label("Target")
                    .selected_text(index.and_then(|i| self.project.actors.get(i))
                        .map_or("Select a volume or camera", |actor| actor.name.as_str()))
                    .show_ui(ui, |ui| {
                        for (i, actor) in self.project.actors.iter().enumerate() {
                            let kind_tag = match actor.scene {
                                Some(SceneActor::Volume(_)) => "Volume",
                                Some(SceneActor::CineCamera(_)) => "Cine Camera",
                                Some(SceneActor::Camera(_)) => "Camera",
                                _ => continue,
                            };
                            ui.selectable_value(&mut index, Some(i), format!("{} [{kind_tag}]", actor.name));
                        }
                    });
                let Some(i) = index else {
                    ui.weak("Add a Post Process Volume or place a camera to edit overrides.");
                    return;
                };
                if matches!(self.project.actors[i].scene, Some(SceneActor::Camera(_) | SceneActor::CineCamera(_)))
                    && self.active_camera_index() != Some(i)
                {
                    ui.weak("Not the main view. Pilot this camera to preview its overrides.");
                }
                match self.project.actors[i].scene {
                    Some(SceneActor::CineCamera(mut lens)) => {
                        let original = lens;
                        if self.active_camera_index() != Some(i) && ui.button("Pilot Camera").clicked() {
                            self.follow_camera_cuts = false;
                            self.pilot_camera = Some(i);
                        }
                        ui.separator();
                        egui::CollapsingHeader::new("Depth of Field")
                            .default_open(lens.depth_of_field)
                            .show(ui, |ui| {
                                checkbox(ui, "Enable Depth of Field", &mut lens.depth_of_field, false);
                                if lens.depth_of_field {
                                    number(ui, "Aperture (f-stop)", &mut lens.aperture, 0.7..=32., 0.1, 2.8);
                                    number(ui, "Blur Amount", &mut lens.focus_blur_scale, 1. ..=24., 0.1, 1.);
                                    number(ui, "Manual Focus Distance (m)", &mut lens.focus_distance, 0.01..=10_000., 0.1, 10.);
                                    if let Some(track) = lens.focus_tracking.filter(|target| target.enabled) {
                                        let subject = track.target.and_then(|i| self.project.actors.get(i))
                                            .map_or("no target", |actor| actor.name.as_str());
                                        ui.weak(format!("Tracking {subject}. Set the target in the camera’s Focus Settings."));
                                    } else {
                                        ui.weak("For eye focus, select the VRM and click Focus Camera on Character in Details.");
                                    }
                                }
                            });
                        ui.separator();
                        post_process_editor(ui, &mut lens.post);
                        let edited = SceneActor::CineCamera(lens);
                        if lens != original && edited.valid() {
                            let before = self.history_snapshot();
                            self.project.actors[i].scene = Some(edited);
                            self.dirty = true;
                            self.record_edit("Edit Camera Post Effects", before);
                        }
                    }
                    Some(SceneActor::Camera(mut cam)) => {
                        let original = cam;
                        if self.active_camera_index() != Some(i) && ui.button("Pilot Camera").clicked() {
                            self.follow_camera_cuts = false;
                            self.pilot_camera = Some(i);
                        }
                        ui.separator();
                        post_process_editor(ui, &mut cam.post);
                        let edited = SceneActor::Camera(cam);
                        if cam != original && edited.valid() {
                            let before = self.history_snapshot();
                            self.project.actors[i].scene = Some(edited);
                            self.dirty = true;
                            self.record_edit("Edit Camera Post Effects", before);
                        }
                    }
                    Some(SceneActor::Volume(mut volume)) => {
                        let original = volume;
                        let actor = &self.project.actors[i];
                        let (view, config, _) = self.displayed_camera();
                        let eye = view.ray_for(1., glam::Vec2::ZERO, config).0;
                        let transform = self.widget_ui.actor_transform(i, self.actor_visual_transform(i, actor));
                        if !self.widget_ui.actor_visible(i, actor.visible) {
                            ui.weak("Hidden in the viewport. Show the volume in the Outliner to preview its grade.");
                        } else {
                            let influence = volume.influence_at(eye, transform);
                            if influence <= 0. {
                                ui.weak("No influence here. Check Blend Weight, bounds or Infinite Extent.");
                            } else {
                                ui.small(format!("Volume influence here: {:.0}%  ·  Priority {}", influence * 100., volume.priority))
                                    .on_hover_text("Applies after the camera. Later, higher-priority volumes can override it. Switches apply above 50% influence.");
                            }
                        }
                        egui::CollapsingHeader::new("Post Process Volume Settings")
                            .default_open(true)
                            .show(ui, |ui| {
                                checkbox(ui, "Infinite Extent (Unbound)", &mut volume.unbound, false);
                                number(ui, "Priority", &mut volume.priority, -100. ..=100., 0.5, 0.);
                                number(ui, "Blend Weight", &mut volume.blend_weight, 0. ..=1., 0.01, 1.);
                                number(ui, "Blend Radius (m)", &mut volume.blend_radius, 0. ..=100., 0.05, 0.);
                            });
                        ui.separator();
                        post_process_editor(ui, &mut volume.post);
                        let edited = SceneActor::Volume(volume);
                        if volume != original && edited.valid() {
                            let before = self.history_snapshot();
                            self.project.actors[i].scene = Some(edited);
                            self.dirty = true;
                            self.record_edit("Edit Post Process Volume", before);
                        }
                    }
                    _ => {}
                }
            });
        if close_for_settings {
            open = false;
            self.open_color_grading_settings();
        }
        ctx.data_mut(|data| {
            data.insert_temp(open_id, open);
            if let Some(index) = index { data.insert_temp(camera_id, index); }
        });
    }

    pub(super) fn portrait_camera_candidate(&self) -> Option<usize> {
        let is_cine = |index| matches!(self.project.actors.get(index).and_then(|actor: &Actor| actor.scene),
            Some(SceneActor::CineCamera(_)));
        if let Some(active) = self.active_camera_index().filter(|&i| is_cine(i))
            .or_else(|| self.project.sequence.cut_at(self.transport.frame()).filter(|&i| is_cine(i))) {
            return Some(active);
        }
        let mut cameras = (0..self.project.actors.len()).filter(|&i| is_cine(i));
        let only = cameras.next()?;
        cameras.next().is_none().then_some(only)
    }

    pub(super) fn focus_camera_on_character(&mut self, character: usize) -> bool {
        let Some(target) = self.project.actors.get(character) else { return false };
        if !self.project.assets[target.asset].mesh.rig.as_ref().is_some_and(|r| r.has_portrait_anchor()) {
            return false;
        }
        let name = target.name.clone();
        let Some(camera) = self.portrait_camera_candidate() else { return false };
        let before = self.history_snapshot();
        let Some(SceneActor::CineCamera(lens)) = &mut self.project.actors[camera].scene else { return false };
        lens.focus_tracking = Some(crate::project::LookAtTracking {
            enabled: true, target: Some(character), offset: Vec3::ZERO,
        });
        lens.focus_on_face = true;
        lens.depth_of_field = true;
        lens.aperture = lens.aperture.min(2.8);
        lens.focus_blur_scale = lens.focus_blur_scale.max(4.);
        if self.active_camera_index() != Some(camera) {
            self.follow_camera_cuts = false;
            self.pilot_camera = Some(camera);
        }
        self.dirty = true;
        self.status = (true, format!("Portrait focus on {name}. Adjust blur in Cine Camera Focus Settings."));
        self.record_edit("Focus Camera on Character", before);
        true
    }

    pub(super) fn pick_cine_focus(&mut self, camera_index: usize, viewport: Rect, cursor: Pos2) {
        let Some(distance) = self.focus_depth_at(camera_index, viewport, cursor) else {
            self.status = (
                false,
                "Click a visible opaque surface inside the camera frame, or press Esc".into(),
            );
            return;
        };
        if let Some(SceneActor::CineCamera(settings)) =
            self.project.actors[camera_index].scene.as_mut()
        {
            let distance = distance.clamp(0.01, 10_000.);
            settings.depth_of_field = true;
            if let Some(track) = &mut settings.focus_tracking {
                track.enabled = false;
            }
            let keys = &mut self.project.actors[camera_index].lens_keys.focus;
            self.status = if keys.is_empty() {
                if let Some(SceneActor::CineCamera(settings)) =
                    self.project.actors[camera_index].scene.as_mut()
                {
                    settings.focus_distance = distance;
                }
                (true, format!("Manual focus set to {distance:.2} m"))
            } else {
                keys.insert(self.transport.frame(), distance);
                (
                    true,
                    format!(
                        "Focus key added at frame {:04}: {distance:.2} m",
                        self.transport.frame()
                    ),
                )
            };
            self.focus_pick_camera = None;
            self.dirty = true;
        }
    }

    fn focus_depth_at(&self, index: usize, viewport: Rect, cursor: Pos2) -> Option<f32> {
        let Some(SceneActor::CineCamera(settings)) = self.project.actors.get(index)?.scene else {
            return None;
        };
        let (camera, evaluated) = self.resolved_scene_camera_at(index)?;
        let config = evaluated.view_config(self.free_view_config());
        let gate = settings
            .lens
            .and_then(crate::project::CineLens::gate_aspect)
            .map_or(viewport, |a| {
                let h = viewport.height().min(viewport.width() / a);
                Rect::from_center_size(viewport.center(), Vec2::new(h * a, h))
            });
        if !gate.contains(cursor) {
            return None;
        }
        let (eye, ray) = Self::screen_ray(camera, config, gate, cursor);
        let (_, forward) = Self::screen_ray(camera, config, gate, gate.center());
        let projection = camera.matrix_for(gate.aspect_ratio(), config);
        let mut nearest = f32::INFINITY;
        for (i, actor) in self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible && a.scene.is_none())
        {
            let mesh = &self.project.assets[actor.asset].mesh;
            let world = self.widget_ui.actor_transform(i, self.actor_visual_transform(i, actor));
            let posed = mesh
                .rig
                .as_ref()
                .filter(|_| actor.has_skeletal_animation() || self.project.blueprint.poses_actor(i))
                .and_then(|rig| {
                    let frame = self.transport.frame() as f32;
                    let sample = self.project.character_pose_sample(
                        i, actor, rig, frame, self.project.sequence.fps, world, Some(eye),
                    );
                    rig.skin_sample(sample)
                });
            let vertices = posed.as_deref().unwrap_or(&mesh.vertices);
            let inv = world.inverse();
            let origin = inv.transform_point3(eye);
            let direction = inv.transform_vector3(ray);
            let mut scan = |span: &[crate::mesh::Vertex]| {
                for tri in span.chunks_exact(3) {
                    let points = [tri[0], tri[1], tri[2]].map(|v| Vec3::from_array(v.position));
                    if let Some(t) = super::gizmo::triangle_hit(origin, direction, points)
                        .filter(|&t| t < nearest)
                    {
                        let clip = projection * (eye + t * ray).extend(1.);
                        if clip.w > 0. && (0. ..=clip.w).contains(&clip.z) {
                            nearest = t;
                        }
                    }
                }
            };
            if mesh.primitives.is_empty() {
                scan(vertices);
            } else {
                for p in &mesh.primitives {
                    if mesh
                        .materials
                        .get(p.material)
                        .is_some_and(|m| m.uses_blending())
                    {
                        continue;
                    }
                    if let Some(span) =
                        vertices.get(p.first as usize..p.first.saturating_add(p.count) as usize)
                    {
                        scan(span);
                    }
                }
            }
        }
        nearest.is_finite().then(|| nearest * ray.dot(forward))
    }

    fn marker_projection(
        rect: Rect,
        camera: OrbitCamera,
        config: ViewConfig,
        world: Vec3,
    ) -> Option<(Pos2, f32)> {
        let clip = camera.matrix_for(rect.width().max(1.) / rect.height().max(1.), config)
            * world.extend(1.);
        if clip.w <= 1e-4 {
            return None;
        }
        let p = clip.truncate() / clip.w;
        if !(0. ..1.).contains(&p.z) {
            return None;
        }
        Some((
            rect.center() + Vec2::new(p.x * rect.width(), -p.y * rect.height()) * 0.5,
            p.z,
        ))
    }

    pub(super) fn select_scene_marker(&mut self, rect: Rect, at: Pos2) -> bool {
        if !self.show_actor_icons {
            return false;
        }
        let picked = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.scene.is_some() && a.visible)
            .filter_map(|(i, a)| {
                let world = self.actor_visual_transform(i, a).w_axis.truncate();
                let (screen, depth) =
                    Self::marker_projection(rect, self.camera, self.free_view_config(), world)?;
                let delta = screen.distance_sq(at);
                (delta < 12. * 12.).then_some((i, delta, depth))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)));
        if let Some((i, _, _)) = picked {
            self.select_actor_in_viewport(i);
            self.selected_asset = None;
            true
        } else {
            false
        }
    }

    fn paint_camera_rail(&self, painter: &egui::Painter, rect: Rect, view: Mat4, actor: usize) {
        let sequence = &self.project.sequence;
        let Some(keys) = sequence.tracks.get(&actor) else { return; };
        let color = C::from_rgb(194, 150, 248);
        for ((&start, from), (&end, to)) in keys.iter().zip(keys.iter().skip(1))
            .filter(|((_, pose), _)| pose.interpolation.is_spline()).take(128)
        {
            let mut a = from.position;
            for i in 1..=12 {
                let time = start as f32 + (end - start) as f32 * (i as f32 / 12.);
                let b = sequence.sample_subframe(actor, time).map_or(to.position, |p| p.position);
                if let Some([a, b]) = clipped_guide_line(rect, view, a, b) {
                    painter.line_segment([a, b], Stroke::new(1.5_f32, color));
                }
                a = b;
            }
            for key in [from, to] {
                if let Some((pos, _)) = Self::marker_projection(rect, self.camera, self.free_view_config(), key.position) {
                    if rect.contains(pos) { painter.circle_filled(pos, 3., color); }
                }
            }
        }
    }

    pub(super) fn paint_scene_markers(&self, ui: &egui::Ui, rect: Rect) {
        if self.active_scene_camera().is_some()
            || (!self.show_actor_icons && !self.show_actor_guides)
        {
            return;
        }
        let painter = ui.painter_at(rect);
        let config = self.free_view_config();
        let view = self
            .camera
            .matrix_for(rect.width().max(1.) / rect.height().max(1.), config);
        for (i, actor) in self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible)
        {
            let Some(scene) = &actor.scene else { continue };
            if actor.is_camera() && !self.chrome.show.cameras {
                continue;
            }
            let matrix = self.actor_visual_transform(i, actor);
            let selected = self.selected_actor == Some(i);
            let color = if selected {
                C::from_rgb(255, 176, 63)
            } else {
                TEXT
            };
            if self.show_actor_guides && selected {
                let camera = if actor.is_camera() {
                    self.scene_camera_at(i)
                } else {
                    None
                };
                if actor.is_camera() {
                    self.paint_camera_rail(&painter, rect, view, i);
                }
                for (a, b) in guide_segments(*scene, matrix, camera) {
                    if let Some([p, q]) = clipped_guide_line(rect, view, a, b) {
                        painter.line_segment(
                            [p, q],
                            Stroke::new(1.25_f32, color.gamma_multiply(0.76)),
                        );
                    }
                }
            }
            if !self.show_actor_icons {
                continue;
            }
            let Some((p, _)) =
                Self::marker_projection(rect, self.camera, config, matrix.w_axis.truncate())
            else {
                continue;
            };
            if !rect.expand(14.).contains(p) {
                continue;
            }
            painter.circle_filled(p, 10., C::from_black_alpha(140));
            paint_glyph(
                &painter,
                Rect::from_center_size(p, Vec2::splat(14.)),
                scene_icon(scene.kind()),
                color,
            );
            if selected {
                painter.text(
                    p + Vec2::new(0., 14.),
                    egui::Align2::CENTER_TOP,
                    &actor.name,
                    egui::FontId::proportional(11.),
                    color,
                );
            }
        }
    }

    fn default_scene_details(&self, index: usize, kind: SceneActorKind) -> SceneActor {
        let mut defaults = kind.settings();
        if self.project.outdoor && self.project.outdoor_role(kind) == Some(index) {
            match &mut defaults {
                SceneActor::DirectionalLight(light) => {
                    light.atmosphere_sun = true;
                    light.intensity = 2.15;
                }
                SceneActor::SkyLight(light) => {
                    light.intensity = 0.33;
                    light.color = [0.64, 0.75, 0.96];
                }
                SceneActor::HeightFog(fog) => {
                    fog.density = 0.0015;
                    fog.falloff = 0.065;
                    fog.color = [0.52, 0.63, 0.73];
                }
                SceneActor::VolumetricCloud(cloud) => {
                    cloud.coverage = 0.49;
                    cloud.altitude = 125.;
                    cloud.thickness = 48.;
                }
                _ => {}
            }
        }
        defaults
    }

    pub(super) fn scene_actor_properties(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        scene: &mut SceneActor,
    ) -> bool {
        ui.separator();
        ui.strong(scene.kind().label());
        let mut changed = false;
        let kind = scene.kind();
        match (scene, self.default_scene_details(index, kind)) {
            (SceneActor::Camera(camera), SceneActor::Camera(defaults)) | (SceneActor::CineCamera(camera), SceneActor::CineCamera(defaults)) => {
                if kind == SceneActorKind::CineCamera {
                    let mut lens = camera.lens.unwrap_or_default();
                    let old = lens;
                    let default_lens = defaults.lens.unwrap_or_default();
                    let mut focal = old.focal_length(camera.fov_deg);
                    let old_focal = focal;
                    ui.strong("Current Camera Settings");
                    egui::CollapsingHeader::new("Filmback")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.menu_button("Filmback Preset", |ui| {
                                for (label, width, height) in [
                                    ("16:9 Digital Film / Video", 23.76, 13.365),
                                    ("Super 16mm", 12.52, 7.41),
                                    ("Super 35mm", 24.89, 18.66),
                                    ("Academy 35mm", 22.0, 16.0),
                                    ("35mm Full Frame", 36.0, 24.0),
                                    ("35mm Anamorphic", 20.96, 17.485),
                                    ("65mm (ALEXA 65)", 54.12, 25.59),
                                    ("65mm / IMAX (5-perf)", 54.12, 25.58),
                                    ("IMAX 70mm (15-perf)", 70.41, 52.63),
                                    ("70mm Film", 70.0, 51.0),
                                ] {
                                    if ui.button(label).clicked() {
                                        lens.sensor_width_mm = width;
                                        lens.sensor_height_mm = height;
                                        ui.close_menu();
                                    }
                                }
                            });
                            number(
                                ui,
                                "Sensor Width (mm)",
                                &mut lens.sensor_width_mm,
                                1. ..=100.,
                                0.05, default_lens.sensor_width_mm,
                            );
                            number(
                                ui,
                                "Sensor Height (mm)",
                                &mut lens.sensor_height_mm,
                                1. ..=100.,
                                0.05, default_lens.sensor_height_mm,
                            );
                            ui.small(format!("Sensor Aspect Ratio: {:.3}", lens.aspect()));
                        });
                    egui::CollapsingHeader::new("Lens Settings")
                        .default_open(true)
                        .show(ui, |ui| {
                            number(
                                ui,
                                "Min Focal Length (mm)",
                                &mut lens.min_focal_mm,
                                1. ..=lens.max_focal_mm,
                                0.25, default_lens.min_focal_mm,
                            );
                            number(
                                ui,
                                "Max Focal Length (mm)",
                                &mut lens.max_focal_mm,
                                lens.min_focal_mm..=2000.,
                                0.25, default_lens.max_focal_mm,
                            );
                            number(ui, "Squeeze Factor", &mut lens.squeeze, 1. ..=3., 0.025, default_lens.squeeze);
                        });
                    number(
                        ui,
                        "Current Focal Length (mm)",
                        &mut focal,
                        lens.min_focal_mm..=lens.max_focal_mm,
                        0.25, default_lens.focal_length(defaults.fov_deg),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Lens Preset");
                        for preset in [18.0_f32, 24.0, 35.0, 50.0, 65.0, 85.0, 100.0, 135.0] {
                            if ui.small_button(format!("{preset:.0}mm")).clicked() {
                                focal = preset.clamp(lens.min_focal_mm, lens.max_focal_mm);
                            }
                        }
                    });
                    let enabled_gate = camera.lens.is_some_and(|l| !l.unconstrained);
                    let mut gate = enabled_gate;
                    if checkbox(ui, "Constrain Aspect Ratio", &mut gate, !default_lens.unconstrained) {
                        lens.unconstrained = !gate;
                        camera.lens = Some(lens);
                        changed = true;
                    }
                    if lens != old || focal != old_focal {
                        camera.fov_deg = lens.vertical_fov(focal);
                        camera.lens = Some(lens);
                        changed = true;
                    }
                    let hfov = (2.0 * ((camera.fov_deg.to_radians() * 0.5).tan() * lens.aspect())).atan().to_degrees();
                    ui.small(format!("Vertical FOV: {:.2} deg | Horizontal FOV: {:.2} deg | Sensor Aspect: {:.3}", camera.fov_deg, hfov, lens.aspect()));
                } else {
                    changed |= number(ui, "Field of View", &mut camera.fov_deg, 5. ..=170., 0.3, defaults.fov_deg);
                }
                changed |= number(
                    ui,
                    "Current Aperture (f-stop)",
                    &mut camera.aperture,
                    0.7..=64.,
                    0.1, defaults.aperture,
                );
                if kind == SceneActorKind::CineCamera {
                    let mut orthographic = camera.orthographic_height_m.is_some();
                    if checkbox(ui, "Orthographic Projection", &mut orthographic, false) {
                        camera.orthographic_height_m = orthographic.then_some(5.);
                        changed = true;
                    }
                    if let Some(height) = &mut camera.orthographic_height_m {
                        changed |= number(ui, "Ortho Height (m)", height, 0.01..=100_000., 0.05, 5.);
                        ui.weak("Parallel projection. Focal length and optical depth of field do not affect this view.");
                    }
                    let mut custom_near = camera.near_clip_m.is_some();
                    if checkbox(ui, "Override Near Clip", &mut custom_near, false) {
                        camera.near_clip_m = custom_near.then_some(0.10);
                        changed = true;
                    }
                    if let Some(near) = &mut camera.near_clip_m {
                        changed |= number(ui, "Near Clip (m)", near, 0.001..=10., 0.005, 0.10);
                        ui.weak("Higher values separate distant surfaces more precisely, but clip objects near the camera.");
                    }
                    let mut custom_far = camera.far_clip_m.is_some();
                    if checkbox(ui, "Override Far Clip", &mut custom_far, false) {
                        camera.far_clip_m = custom_far.then_some(10000.0);
                        changed = true;
                    }
                    if let Some(far) = &mut camera.far_clip_m {
                        changed |= number(ui, "Far Clip (m)", far, 0.1..=1_000_000., 1.0, 10000.0);
                        ui.weak("Lower values can improve depth precision; keep it beyond the shot's furthest visible surface.");
                    }
                }
                egui::CollapsingHeader::new("Exposure")
                    .show(ui, |ui| {
                        let mut override_ev = camera.exposure_ev.is_some();
                        if checkbox(ui, "Override Viewport Exposure", &mut override_ev, false) {
                            camera.exposure_ev = override_ev.then(|| self.viewport_exposure_ev());
                            changed = true;
                        }
                        if let Some(ev) = &mut camera.exposure_ev {
                            changed |= number(ui, "Exposure (EV)", ev, crate::project::CAMERA_EXPOSURE_RANGE, 0.05, 0.);
                        }
                        if !self.project.actors[index].lens_keys.exposure.is_empty() {
                            ui.weak("Sequencer exposure keys take priority over this setting.");
                        } else {
                            ui.weak("Used in preview and export. Positive EV brightens the shot.");
                        }
                    });
                egui::CollapsingHeader::new("Post Process Overrides")
                    .default_open(false)
                    .show(ui, |ui| {
                        changed |= post_process_editor(ui, &mut camera.post);
                    });
                egui::CollapsingHeader::new("Camera Shake")
                    .default_open(false)
                    .show(ui, |ui| {
                        let mut enabled = camera.shake.is_some();
                        if ui
                            .checkbox(&mut enabled, "Enable Procedural Camera Shake")
                            .changed()
                        {
                            camera.shake = enabled.then(Default::default);
                            changed = true;
                        }
                        if let Some(shake) = camera.shake.as_mut() {
                            changed |= number(ui, "Sway Amplitude (m)", &mut shake.amplitude_m, 0. ..=2., 0.002, 0.03);
                            changed |= number(ui, "Rotation Sway (deg)", &mut shake.rotation_deg, 0. ..=30., 0.05, 0.5);
                            changed |= number(ui, "Frequency (Hz)", &mut shake.frequency_hz, 0.01..=20., 0.05, 1.2);
                            ui.horizontal(|ui| {
                                ui.label("Seed");
                                changed |= ui.add(egui::DragValue::new(&mut shake.seed).speed(1.)).changed();
                            });
                            ui.small("Deterministic and frame-rate independent; preview and export evaluate the same shake.");
                        } else {
                            ui.weak("Holds the authored position, spline rail and aim without handheld sway.");
                        }
                    });
                egui::CollapsingHeader::new("Camera Crane Rig")
                    .default_open(false)
                    .show(ui, |ui| {
                        let mut enabled = camera.crane.is_some();
                        if ui
                            .checkbox(&mut enabled, "Enable Camera Crane Rig")
                            .on_hover_text(
                                "Treat the camera actor's placed Transform as the crane base. The boom offsets the camera eye and the head pans/tilts over the authored aim or Look At target.",
                            )
                            .changed()
                        {
                            camera.crane = enabled.then(Default::default);
                            changed = true;
                        }
                        if let Some(crane) = camera.crane.as_mut() {
                            changed |= number(ui, "Mast Height (m)", &mut crane.mast_height_m, 0. ..=100., 0.05, 2.);
                            changed |= number(ui, "Boom Length (m)", &mut crane.boom_length_m, 0.05..=100., 0.05, 4.);
                            changed |= number(ui, "Boom Yaw (deg)", &mut crane.boom_yaw_deg, -360. ..=360., 0.5, 0.);
                            changed |= number(ui, "Boom Pitch (deg)", &mut crane.boom_pitch_deg, -85. ..=85., 0.5, 20.);
                            changed |= number(ui, "Head Pan (deg)", &mut crane.head_yaw_deg, -180. ..=180., 0.5, 0.);
                            changed |= number(ui, "Head Tilt (deg)", &mut crane.head_pitch_deg, -85. ..=85., 0.5, 0.);
                            ui.small("Boom is relative to the actor's placed Transform; Keyed tracks in Sequencer > Lens Keys animate it per frame. Look At still aims from the boom tip.");
                            if ui.button("Remove Crane Rig").clicked() {
                                camera.crane = None;
                                changed = true;
                            }
                        } else {
                            ui.weak("The actor Transform is the camera eye, as before.");
                        }
                    });
                egui::CollapsingHeader::new("Focus Settings")
                    .default_open(true)
                    .show(ui, |ui| {
                        if kind == SceneActorKind::CineCamera {
                            changed |= checkbox(ui, "Enable Depth of Field", &mut camera.depth_of_field, defaults.depth_of_field);
                            changed |= checkbox(ui, "Motion Blur (movie)", &mut camera.motion_blur, defaults.motion_blur);
                            ui.horizontal(|ui| {
                                ui.label("Shutter Angle (deg)");
                                let mut v = camera.shutter_angle_deg;
                                if ui.add(egui::DragValue::new(&mut v).range(0.0..=360.0).speed(1.0)).changed() { camera.shutter_angle_deg = v; changed = true; }
                                if ui.small_button("Reset").clicked() { camera.shutter_angle_deg = defaults.shutter_angle_deg; changed = true; }
                            });
                            let mut focus = camera.focus_tracking.unwrap_or_default();
                            checkbox(ui, "Track Focus Target", &mut focus.enabled, false);
                            if focus.enabled {
                                let label = focus.target.and_then(|i| self.project.actors.get(i))
                                    .map_or_else(|| "None".to_owned(), |actor| actor.name.clone());
                                ui.horizontal(|ui| {
                                    ui.label("Focus Target");
                                    egui::ComboBox::from_id_salt(("focus_target", index))
                                        .selected_text(label)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut focus.target, None, "None");
                                            for (i, actor) in self.project.actors.iter().enumerate().filter(|(i, _)| *i != index) {
                                                ui.selectable_value(&mut focus.target, Some(i), format!("{} ({})", actor.name, i + 1));
                                            }
                                        });
                                    reset_value(ui, "Focus Target", &mut focus.target, None);
                                });
                                changed |= checkbox(ui, "Focus on Eyes / Head", &mut camera.focus_on_face, false);
                                if camera.focus_on_face {
                                    ui.weak("Tracks the animated eye midpoint, falls back to head or actor pivot.");
                                }
                                ui.small("Focus Offset (target-local, metres)");
                                number(ui, "Focus X", &mut focus.offset.x, -10_000. ..=10_000., 0.05, 0.);
                                number(ui, "Focus Y", &mut focus.offset.z, -10_000. ..=10_000., 0.05, 0.);
                                number(ui, "Focus Z", &mut focus.offset.y, -10_000. ..=10_000., 0.05, 0.);
                                let resolved = self.scene_camera_at(index).and_then(|(view, _)| {
                                    crate::project::CameraSettings { focus_tracking: Some(focus), ..*camera }
                                        .tracking_focus_distance(index, view, |target| {
                                            self.focus_target_at(target, camera.focus_on_face)
                                        })
                                });
                                if let Some(metres) = resolved {
                                    ui.weak(format!("Tracked focus: {metres:.2} m. Manual focus is the fallback if the target is missing or behind the camera."));
                                } else {
                                    ui.weak("No valid target in front of the camera. Using manual focus.");
                                }
                            }
                            if focus != camera.focus_tracking.unwrap_or_default() {
                                camera.focus_tracking = (focus != Default::default()).then_some(focus);
                                changed = true;
                            }
                            if ui.button("Pick Focus in Viewport").on_hover_text(
                                "Pilot this camera and pick a manual focus distance. A successful pick turns off tracking. Esc cancels."
                            ).clicked() {
                                self.transport.playing = false;
                                self.follow_camera_cuts = false;
                                self.pilot_camera = Some(index);
                                self.focus_pick_camera = Some(index);
                                self.status = (true, "Pick focus: click your subject in the camera view, or press Esc".into());
                            }
                        }
                        changed |= number(
                            ui,
                            "Manual Focus Distance (m)",
                            &mut camera.focus_distance,
                            0.01..=10000.,
                            0.5, defaults.focus_distance,
                        );
                        if kind == SceneActorKind::CineCamera && camera.depth_of_field {
                            changed |= number(ui, "Blur Amount", &mut camera.focus_blur_scale,
                                1. ..=24., 0.1, defaults.focus_blur_scale);
                            let evaluated = self.resolved_scene_camera_at(index).map(|(_, settings)| settings).unwrap_or(*camera);
                            if let Some(focus) = evaluated.focus_blur() {
                                ui.weak(format!("Infinity blur radius at 1080p: {:.2} px. 1Ã— is optical.", focus.normalized_radius * 1080.));
                            }
                        }
                    });
                if kind == SceneActorKind::CineCamera {
                    let mut tracking = camera.look_at.unwrap_or_default();
                    egui::CollapsingHeader::new("Look-at Tracking Settings")
                        .default_open(true)
                        .show(ui, |ui| {
                            checkbox(ui, "Enable Look-at Tracking", &mut tracking.enabled, false);
                            let label = tracking.target
                                .and_then(|i| self.project.actors.get(i))
                                .map_or_else(|| "None".into(), |actor| actor.name.clone());
                            ui.horizontal(|ui| {
                                ui.label("Actor to Track");
                                egui::ComboBox::from_id_salt(("look_at_actor", index))
                                    .selected_text(label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut tracking.target, None, "None");
                                        for (i, actor) in self.project.actors.iter().enumerate() {
                                            if i != index {
                                                ui.selectable_value(
                                                    &mut tracking.target,
                                                    Some(i),
                                                    format!("{} ({})", actor.name, i + 1),
                                                );
                                            }
                                        }
                                    });
                                reset_value(ui, "Actor to Track", &mut tracking.target, None);
                            });
                            ui.small("Relative Offset (target-local, metres)");
                            // Keep the same display axes as Transform Details.
                            number(ui, "X", &mut tracking.offset.x, -10_000. ..=10_000., 0.05, 0.);
                            number(ui, "Y", &mut tracking.offset.z, -10_000. ..=10_000., 0.05, 0.);
                            number(ui, "Z", &mut tracking.offset.y, -10_000. ..=10_000., 0.05, 0.);
                            if tracking.enabled && tracking.target.and_then(|i| self.project.actors.get(i)).is_none() {
                                ui.small("Choose an actor. Until then, the camera uses its authored rotation.");
                            }
                        });
                    if tracking != camera.look_at.unwrap_or_default() {
                        camera.look_at = Some(tracking);
                        changed = true;
                    }
                }
                let active = self.pilot_camera == Some(index);
                if ui
                    .button(if active {
                        "Stop Piloting"
                    } else {
                        "Pilot Camera"
                    })
                    .clicked()
                {
                    self.follow_camera_cuts = false;
                    self.pilot_camera = if active { None } else { Some(index) };
                }
            }
            (SceneActor::LevelSequence, _) => {
                if ui.button("Open Sequencer").clicked() && !self.show_sequencer {
                    self.toggle_sequencer();
                }
            }
            (SceneActor::DirectionalLight(light), SceneActor::DirectionalLight(defaults)) | (SceneActor::SkyLight(light), SceneActor::SkyLight(defaults)) => {
                if kind == SceneActorKind::DirectionalLight {
                    changed |= checkbox(ui, "Atmosphere Sun Light", &mut light.atmosphere_sun, defaults.atmosphere_sun);
                    changed |= live_shadow_control(ui, &mut light.live_shadows);
                    changed |= shadow_optics_control(ui, light, kind == SceneActorKind::DirectionalLight);
                }
                changed |= number(ui, "Intensity", &mut light.intensity, 0. ..=1000., 0.05, defaults.intensity);
                changed |= color(ui, "Light Color", &mut light.color, defaults.color);
                if kind == SceneActorKind::DirectionalLight {
                    changed |= light_temperature_control(ui, light);
                }
            }
            (SceneActor::PointLight(light), SceneActor::PointLight(defaults))
            | (SceneActor::SpotLight(light), SceneActor::SpotLight(defaults))
            | (SceneActor::RectLight(light), SceneActor::RectLight(defaults)) => {
                changed |= number(ui, "Intensity", &mut light.intensity, 0. ..=1000., 0.05, defaults.intensity);
                changed |= color(ui, "Light Color", &mut light.color, defaults.color);
                changed |= light_temperature_control(ui, light);
                changed |= number(
                    ui,
                    "Attenuation Radius",
                    &mut light.range,
                    0.05..=10_000.,
                    0.25, defaults.range,
                );
                if matches!(kind, SceneActorKind::PointLight | SceneActorKind::SpotLight) {
                    ui.horizontal_wrapped(|ui| {
                        let label = "Inverse Square Falloff";
                        let response = ui.checkbox(&mut light.inverse_square_falloff, label)
                            .on_hover_text("Double the distance for roughly one quarter of the light. Intensity is relative at 1 m; light fades to zero at the Attenuation Radius.");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-light-inverse-square"), response.rect));
                        changed |= response.changed();
                        changed |= reset_value(ui, label, &mut light.inverse_square_falloff, defaults.inverse_square_falloff);
                    });
                    if light.inverse_square_falloff {
                        ui.horizontal_wrapped(|ui| {
                            let mut watts = light.source_watts();
                            ui.label("Source Power").on_hover_text(
                                "Equivalent radiant watts, not electrical watts. Before color and spot masking. Edits the same Intensity used by direct lighting and room bakes.",
                            );
                            let control = ui.add(egui::DragValue::new(&mut watts)
                                .speed(0.5).range(0. ..=crate::project::LightSettings::MAX_SOURCE_WATTS)
                                .suffix(" W"));
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-source-watts"), control.rect));
                            if control.changed() && watts.is_finite() {
                                light.intensity = crate::project::LightSettings::intensity_from_watts(watts);
                                changed = true;
                            }
                        });
                    }
                }
                if kind == SceneActorKind::SpotLight {
                    if number(ui, "Outer Cone Angle", &mut light.cone_deg, 1. ..=89., 0.2, defaults.cone_deg) {
                        light.clamp_spot_inner_cone();
                        changed = true;
                    }
                    let mut custom_cone = light.spot_inner_cone_deg.is_some();
                    let response = ui.checkbox(&mut custom_cone, "Custom Cone Falloff")
                        .on_hover_text("Off preserves the legacy beam. On lets you feather the cone independently of shadow softness.");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-custom-spot-cone"), response.rect));
                    if response.changed() {
                        light.spot_inner_cone_deg = custom_cone.then(|| light.legacy_spot_inner_cone_deg());
                        changed = true;
                    }
                    let legacy_angle = light.legacy_spot_inner_cone_deg();
                    if let Some(angle) = &mut light.spot_inner_cone_deg {
                        changed |= number(ui, "Inner Cone Angle", angle, 0. ..=light.cone_deg, 0.2, legacy_angle);
                        ui.weak("Full brightness inside the inner cone. Lower it for a wider fade; equal angles give a hard edge.");
                    }
                    changed |= live_shadow_control(ui, &mut light.live_shadows);
                    changed |= shadow_optics_control(ui, light, kind == SceneActorKind::DirectionalLight);
                }
                if kind == SceneActorKind::RectLight {
                    changed |= number(ui, "Source Width", &mut light.width, 0.01..=10_000., 0.1, defaults.width);
                    changed |= number(ui, "Source Height", &mut light.height, 0.01..=10_000., 0.1, defaults.height);
                }
            }
            (SceneActor::HeightFog(fog), SceneActor::HeightFog(defaults)) => {
                changed |= number(ui, "Fog Density", &mut fog.density, 0. ..=2., 0.005, defaults.density);
                changed |= number(ui, "Height Falloff", &mut fog.falloff, 0. ..=4., 0.01, defaults.falloff);
                changed |= color(ui, "Fog Color", &mut fog.color, defaults.color);
                if ui.collapsing("Volumetric Sun", |ui| {
                    let edited = number(ui, "Sun Scattering", &mut fog.sun_scattering, 0. ..=4., 0.05, defaults.sun_scattering);
                    ui.weak("Needs fog density and a Directional Light with Live Shadows. Uses the nearest 20 m of fog. Point and Rect Lights do not cast volumetric shadows.");
                    edited
                }).body_returned == Some(true) {
                    changed = true;
                }
                if ui.collapsing("Volumetric Spotlight", |ui| {
                    let edited = number(ui, "Scattering", &mut fog.spotlight_scattering, 0. ..=4., 0.05, defaults.spotlight_scattering);
                    ui.weak("Uses one spotlight. Turn on Live Shadows on that light to block fog behind objects. Zero keeps the original height fog.");
                    edited
                }).body_returned == Some(true) {
                    changed = true;
                }
            }
            (SceneActor::SkyAtmosphere(sky), SceneActor::SkyAtmosphere(defaults)) => {
                changed |= number(ui, "Strength", &mut sky.strength, 0. ..=4., 0.03, defaults.strength);
                changed |= color(ui, "Sky Color", &mut sky.color, defaults.color);
                changed |= number(ui, "Aerial Haze", &mut sky.aerial_haze, 0. ..=4., 0.02, defaults.aerial_haze);
                changed |= number(ui, "Haze Start Distance (m)", &mut sky.aerial_start_m, 0. ..=10_000., 0.25, defaults.aerial_start_m);
                ui.weak("Set Aerial Haze to 0 to keep the sky and remove haze from distant objects. Height Fog is separate.");
            }
            (SceneActor::WaterLake(lake), SceneActor::WaterLake(defaults)) => {
                ui.strong("Water Surface");
                if !self.gpu.supports_lakes() {
                    ui.colored_label(ERROR,"Water rendering is disabled on this backend. On Windows, restart Rust3D with DirectX 12.");
                }
                changed |= number(ui, "Width", &mut lake.width, 0.5..=4000., 0.2, defaults.width);
                changed |= number(ui, "Length", &mut lake.length, 0.5..=4000., 0.2, defaults.length);
                changed |= number(ui, "Ripple Strength", &mut lake.ripple, 0. ..=1., 0.01, defaults.ripple);
                changed |= number(ui, "Wave Speed", &mut lake.speed, 0. ..=6., 0.05, defaults.speed);
                changed |= number(ui, "Depth / Clarity", &mut lake.clarity, 0.1..=30., 0.05, defaults.clarity);
                changed |= color(ui, "Shallow Color", &mut lake.shallow, defaults.shallow);
                changed |= color(ui, "Deep Color", &mut lake.deep, defaults.deep);
                ui.small("Move vertically to set water level. Yaw rotates the lake; it stays horizontal.");
            }
            (SceneActor::VolumetricCloud(cloud), SceneActor::VolumetricCloud(defaults)) => {
                changed |= number(ui, "Coverage", &mut cloud.coverage, 0. ..=1., 0.01, defaults.coverage);
                changed |= number(ui, "Opacity", &mut cloud.opacity, 0. ..=1., 0.01, defaults.opacity);
                changed |= number(
                    ui,
                    "Layer Bottom Altitude (m)",
                    &mut cloud.altitude,
                    5. ..=5000.,
                    1., defaults.altitude,
                );
                changed |= number(
                    ui,
                    "Layer Height (m)",
                    &mut cloud.thickness,
                    crate::project::CloudSettings::THICKNESS_METRES,
                    1., defaults.thickness,
                );
                changed |= number(
                    ui,
                    "Wind Speed (m/s)",
                    &mut cloud.wind_speed,
                    0. ..=150.,
                    0.25, defaults.wind_speed,
                );
                changed |= number(
                    ui,
                    "Wind Heading",
                    &mut cloud.wind_heading_deg,
                    -360. ..=360.,
                    1., defaults.wind_heading_deg,
                );
                ui.small("Native ray-marched cloud layer. Animate with Realtime Viewport or Sequencer time.");
            }
            (SceneActor::Volume(volume), SceneActor::Volume(defaults)) => {
                changed |= super::reset_vector_header(ui, "Bounds Size", &mut volume.size, defaults.size);
                changed |= xyz(ui, &mut volume.size, 0.05..=1000., 0.1, None);
                changed |= ui.checkbox(&mut volume.room_lighting, "Room Lighting").changed();
                if volume.room_lighting {
                    let sky_control = ui.checkbox(&mut volume.room_sky, "Bake Skylight Through Openings")
                        .on_hover_text("Uses visible Static Sky Lights. Solid geometry blocks the sky; rebuild room lighting after changes.");
                    changed |= sky_control.changed();
                    let reflection_control = ui.checkbox(&mut volume.room_reflection_depth, "Depth-Corrected Reflections (Experimental)")
                        .on_hover_text("Records static radiance and hit distances for improved glossy parallax, including off-screen objects. Rebuild room lighting.");
                    changed |= reflection_control.changed();
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-room-reflection-depth"), reflection_control.rect));
                    if volume.room_reflection_depth {
                        let high = ui.checkbox(&mut volume.room_reflection_high_detail, "High Detail Reflection Capture (64px)")
                            .on_hover_text("Sharper reflection shape with stricter depth fallback; longer bake. Leave disabled for the established 32px mode.");
                        changed |= high.changed();
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-room-reflection-high-detail"), high.rect));
                    }
                    let extended_control = ui.checkbox(&mut volume.room_extended_bounces, "Extended Diffuse Bounces (Experimental)")
                        .on_hover_text("Allows up to four surface reflections instead of two. Longer CPU bake; no added GPU passes. Rebuild room lighting.");
                    changed |= extended_control.changed();
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-room-extended-bounces"), extended_control.rect));
                    let spatial_control = ui.checkbox(&mut volume.room_spatial_diffuse, "Spatial Diffuse Bounce")
                        .on_hover_text("Bakes eight diffuse samples within this room. Reflections still use one capture. Rebuild after changing this option.");
                    changed |= spatial_control.changed();
                    if volume.room_spatial_diffuse {
                        let visibility = ui.checkbox(&mut volume.room_probe_visibility, "Probe Visibility (Experimental)")
                            .on_hover_text("Bakes a coarse static line-of-sight grid to reduce indirect light bleeding. Best in compact rooms; rebuild after changing.");
                        changed |= visibility.changed();
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-room-probe-visibility"), visibility.rect));
                    }
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-room-spatial-diffuse"), spatial_control.rect));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-bake-room-sky"), sky_control.rect));
                }
                ui.small(if volume.room_lighting {
                    "Fit to one room, leave rotation at zero, and separate rooms inside shared walls. Use Build > Bake Room Lighting."
                } else { "Editor bounds only. Does not affect physics or rendering." });
                ui.separator();
                changed |= checkbox(ui, "Unbound (Affects Whole Level)", &mut volume.unbound, defaults.unbound);
                changed |= number(ui, "Priority", &mut volume.priority, -100. ..=100., 0.5, defaults.priority);
                changed |= number(ui, "Blend Weight", &mut volume.blend_weight, 0. ..=1., 0.01, defaults.blend_weight);
                changed |= number(ui, "Blend Radius (m)", &mut volume.blend_radius, 0. ..=100., 0.05, defaults.blend_radius);
                ui.small("Volumes affect the active camera eye; higher priority resolves last.");
                egui::CollapsingHeader::new("Post Process Overrides")
                    .default_open(volume.post.is_some())
                    .show(ui, |ui| changed |= post_process_editor(ui, &mut volume.post));
            }
            (SceneActor::ParticleEmitter(emitter), SceneActor::ParticleEmitter(defaults)) => {
                ui.strong("Emission");
                ui.horizontal(|ui| {
                    ui.label("Burst Count");
                    changed |= ui.add(egui::DragValue::new(&mut emitter.burst_count)
                        .range(0..=crate::particles::MAX_PARTICLES as u16)).changed();
                    changed |= reset_value(ui, "Burst Count", &mut emitter.burst_count, defaults.burst_count);
                });
                changed |= number(ui, "Start (sec)", &mut emitter.start_seconds, 0.0..=86_400., 0.01, defaults.start_seconds);
                if emitter.burst_count == 0 {
                    changed |= number(ui, "Rate / sec", &mut emitter.rate, 0.0..=96., 1., defaults.rate);
                    changed |= number(ui, "Duration (sec)", &mut emitter.duration_seconds, 0.0..=86_400., 0.01, defaults.duration_seconds);
                    ui.small("Duration 0 emits continuously. Set Burst Count above 0 to fire once at Start.");
                } else {
                    ui.small("All particles fire once at Start and expire after their Lifetime.");
                }
                changed |= number(ui, "Lifetime (sec)", &mut emitter.lifetime, 0.05..=8., 0.05, defaults.lifetime);
                changed |= number(ui, "Speed", &mut emitter.speed, 0.0..=50., 0.1, defaults.speed);
                changed |= number(
                    ui,
                    "Spread (degrees)",
                    &mut emitter.spread_deg,
                    0.0..=90.,
                    1., defaults.spread_deg,
                );
                changed |= number(ui, "Size", &mut emitter.size, 0.01..=5., 0.02, defaults.size);
                changed |= number(ui, "Gravity", &mut emitter.gravity, -30.0..=30., 0.1, defaults.gravity);
                let mut collide = emitter.floor_collision.is_some();
                if ui.checkbox(&mut collide, "Collide with Floor Plane").changed() {
                    emitter.floor_collision = collide.then(crate::particles::FloorCollision::default);
                    changed = true;
                }
                if let Some(floor) = &mut emitter.floor_collision {
                    let defaults = crate::particles::FloorCollision::default();
                    changed |= number(ui, "Floor Y", &mut floor.height, -100_000.0..=100_000., 0.1, defaults.height);
                    changed |= number(ui, "Floor Bounce", &mut floor.restitution, 0.0..=1., 0.01, defaults.restitution);
                    ui.small("World-space plane only. It does not follow the Landscape or collide with meshes.");
                }
                changed |= color(ui, "Color", &mut emitter.color, defaults.color);
                ui.horizontal(|ui| {
                    ui.label("Seed");
                    changed |= ui.add(egui::DragValue::new(&mut emitter.seed)).changed();
                    changed |= reset_value(ui, "Seed", &mut emitter.seed, defaults.seed);
                });
                ui.small("Scrub or play Sequencer to preview the effect.");
            }
            _ => {}
        }
        changed
    }
}

fn clipped_guide_line(rect: Rect, matrix: Mat4, a: Vec3, b: Vec3) -> Option<[Pos2; 2]> {
    let mut a = matrix * a.extend(1.);
    let mut b = matrix * b.extend(1.);
    // Clip in homogeneous space, including segments that enter the screen from behind the camera.
    for plane in [
        glam::Vec4::X + glam::Vec4::W,
        glam::Vec4::W - glam::Vec4::X,
        glam::Vec4::Y + glam::Vec4::W,
        glam::Vec4::W - glam::Vec4::Y,
        glam::Vec4::Z,
        glam::Vec4::W - glam::Vec4::Z,
    ] {
        let (da, db) = (a.dot(plane), b.dot(plane));
        if da < 0. && db < 0. {
            return None;
        }
        if da < 0. {
            a = a.lerp(b, da / (da - db));
        } else if db < 0. {
            b = a.lerp(b, da / (da - db));
        }
    }
    let pos = |p: glam::Vec4| {
        let v = p.truncate() / p.w;
        rect.center() + egui::vec2(v.x * rect.width(), -v.y * rect.height()) * 0.5
    };
    (a.is_finite() && b.is_finite() && a.w > 0.00001 && b.w > 0.00001).then(|| [pos(a), pos(b)])
}

fn guide_segments(
    scene: SceneActor,
    matrix: Mat4,
    camera: Option<(OrbitCamera, f32)>,
) -> Vec<(Vec3, Vec3)> {
    let mut lines = Vec::new();
    let origin = matrix.w_axis.truncate();
    let right = matrix.transform_vector3(Vec3::X).normalize_or_zero();
    let up = matrix.transform_vector3(Vec3::Y).normalize_or_zero();
    let forward = matrix.transform_vector3(-Vec3::Z).normalize_or_zero();
    let ring = |lines: &mut Vec<_>, center: Vec3, a: Vec3, b: Vec3| {
        let at = |i: usize| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
            center + a * c + b * s
        };
        lines.extend((0..32).map(|i| (at(i), at(i + 1))));
    };
    let arrow = |lines: &mut Vec<_>, length: f32| {
        let tip = origin + forward * length;
        lines.push((origin, tip));
        for side in [right, -right, up, -up] {
            lines.push((tip, tip - forward * length * 0.22 + side * length * 0.13));
        }
    };
    let corners = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
    match scene {
        SceneActor::DirectionalLight(_) => arrow(&mut lines, 5.),
        SceneActor::PointLight(light) => {
            for (a, b) in [(right, up), (right, forward), (up, forward)] {
                ring(&mut lines, origin, a * light.range, b * light.range);
            }
        }
        SceneActor::SpotLight(light) => {
            let angle = light.cone_deg.to_radians();
            let inner = (angle.cos() + (1. - angle.cos()) * 0.24).acos();
            for angle in [angle, inner] {
                let center = origin + forward * angle.cos() * light.range;
                let r = angle.sin() * light.range;
                ring(&mut lines, center, right * r, up * r);
                lines.extend([right, -right, up, -up].map(|axis| (origin, center + axis * r)));
            }
        }
        SceneActor::RectLight(light) => {
            let face = corners.map(|(x, y)| {
                matrix.transform_point3(Vec3::new(
                    x * light.width * 0.5,
                    y * light.height * 0.5,
                    0.,
                ))
            });
            for i in 0..4 {
                lines.push((face[i], face[(i + 1) % 4]));
            }
            arrow(&mut lines, (light.range * 0.25).clamp(0.5, 12.));
        }
        SceneActor::Camera(_) | SceneActor::CineCamera(_) => {
            if let Some((camera, fov_deg)) = camera {
                let aspect = scene
                    .cine_lens()
                    .and_then(crate::project::CineLens::gate_aspect)
                    .unwrap_or(16. / 9.);
                let config = ViewConfig {
                    fov_deg,
                    ..Default::default()
                };
                let (eye, aimed) = camera.ray_for(aspect, glam::Vec2::ZERO, config);
                let plane = |depth: f32| {
                    corners.map(|(x, y)| {
                        let (_, ray) = camera.ray_for(aspect, glam::Vec2::new(x, y), config);
                        eye + ray * (depth / ray.dot(aimed).max(1e-3))
                    })
                };
                let near = plane(0.25);
                let far = plane(5.);
                for i in 0..4 {
                    lines.push((near[i], near[(i + 1) % 4]));
                    lines.push((far[i], far[(i + 1) % 4]));
                    lines.push((near[i], far[i]));
                }
            }
        }
        SceneActor::Volume(bounds) => {
            let corner = |key| {
                matrix.transform_point3(Vec3::new(
                    if key & 1 == 0 {
                        -bounds.size.x * 0.5
                    } else {
                        bounds.size.x * 0.5
                    },
                    if key & 2 == 0 {
                        -bounds.size.y * 0.5
                    } else {
                        bounds.size.y * 0.5
                    },
                    if key & 4 == 0 {
                        -bounds.size.z * 0.5
                    } else {
                        bounds.size.z * 0.5
                    },
                ))
            };
            for a in 0..8 {
                for axis in [1, 2, 4] {
                    if a & axis == 0 {
                        lines.push((corner(a), corner(a | axis)));
                    }
                }
            }
        }
        _ => {}
    }
    lines
}

#[test]
fn selected_actor_guides_follow_editable_dimensions() {
    let make = |kind: SceneActorKind| {
        let dir = tempfile::tempdir().unwrap();
        let mut project = crate::project::Project::open(dir.path()).unwrap();
        let i = project.place_scene_actor(kind, Vec3::ZERO).unwrap();
        project.actors[i].scene.unwrap()
    };
    let SceneActor::PointLight(light) = make(SceneActorKind::PointLight) else {
        unreachable!()
    };
    let point = guide_segments(SceneActor::PointLight(light), Mat4::IDENTITY, None);
    assert_eq!(point.len(), 96);
    assert!(point
        .iter()
        .all(|(a, b)| (a.length() - light.range).abs() < 0.001
            && (b.length() - light.range).abs() < 0.001));
    let volume = guide_segments(
        make(SceneActorKind::Volume),
        Mat4::from_translation(Vec3::X * 8.),
        None,
    );
    assert_eq!(volume.len(), 12);
    assert!(volume.iter().all(|(a, b)| a.x >= 5. && b.x >= 5.));
    let cam = OrbitCamera::default();
    assert_eq!(
        guide_segments(
            make(SceneActorKind::CineCamera),
            Mat4::IDENTITY,
            Some((cam, 45.))
        )
        .len(),
        12
    );
}

pub(super) fn reset_value<T: PartialEq + Copy + std::fmt::Debug>(
    ui: &mut egui::Ui, label: &str, value: &mut T, default: T,
) -> bool {
    ui.push_id(("reset-detail", label), |ui| {
        let enabled = *value != default;
        let help = format!("Reset {label} to default: {default:?}");
        let reset = super::workspace::detail_reset_button(ui, &help, enabled);
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new(("test-details-reset", label)), reset.rect)
        });
        if reset.clicked() { *value = default; return true; }
        false
    }).inner
}

fn optional_number(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<f32>,
    default: f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
) -> bool {
    let mut changed = false;
    let mut enabled = value.is_some();
    ui.horizontal_wrapped(|ui| {
        if ui.checkbox(&mut enabled, label).changed() {
            *value = enabled.then_some(default);
            changed = true;
        }
        if let Some(v) = value.as_mut() {
            changed |= ui
                .add(egui::DragValue::new(v).range(range.clone()).clamp_existing_to_range(false).speed(speed))
                .changed()
                | reset_value(ui, label, v, default);
        }
    });
    changed
}

fn optional_bool(ui: &mut egui::Ui, label: &str, value: &mut Option<bool>) -> bool {
    let previous = *value;
    ui.push_id(label, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            for (state, text) in [(None, "Inherit"), (Some(true), "On"), (Some(false), "Off")] {
                let response = ui.selectable_value(value, state, text);
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("post-choice", label, text)), response.rect));
                response.on_hover_text(match state {
                    None => "Use the underlying grade without an override.",
                    Some(true) => "Force this setting on.",
                    Some(false) => "Force this setting off.",
                });
            }
        });
    });
    previous != *value
}

fn optional_color(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<[f32; 3]>,
    default: [f32; 3],
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    let mut changed = false;
    let mut enabled = value.is_some();
    if ui.checkbox(&mut enabled, label).changed() {
        *value = enabled.then_some(default);
        changed = true;
    }
    if let Some(v) = value.as_mut() {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(18.);
            for (axis, component) in ["R", "G", "B"].into_iter().zip(v.iter_mut()) {
                changed |= ui
                    .add(
                        egui::DragValue::new(component)
                            .range(range.clone())
                            .speed(0.005)
                            .prefix(format!("{axis} ")),
                    )
                    .changed();
            }
            changed |= reset_value(ui, label, v, default);
        });
    }
    changed
}

/// Author the per-actor post-process override list shared by cameras and
/// post-process volumes.
fn post_process_editor(
    ui: &mut egui::Ui,
    post: &mut Option<crate::project::PostProcessSettings>,
) -> bool {
    let mut changed = false;
    let mut enabled = post.is_some_and(|p| !p.bypass);
    let master = ui.checkbox(&mut enabled, "Override Post Processing")
        .on_hover_text("Uncheck to bypass this layer without losing the settings. Clear deletes them.");
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("post-master-test"), master.rect));
    if master.changed() {
        post.get_or_insert_with(Default::default).bypass = !enabled;
        changed = true;
    }
    if let Some(settings) = post.as_mut() {
        if settings.bypass {
            ui.weak("Overrides bypassed. Re-enable to restore your settings.");
        } else {
            changed |= post_process_fields(ui, settings);
            ui.small("Unchecked values inherit the underlying grade. Raw scene-linear output skips display effects.");
        }
        ui.add_space(4.);
        if ui.button("Clear Post Overrides").clicked() {
            *post = None;
            changed = true;
        }
    } else {
        ui.weak("No overrides on this layer.");
    }
    changed
}

fn post_process_fields(
    ui: &mut egui::Ui,
    post: &mut crate::project::PostProcessSettings,
) -> bool {
    let mut changed = false;
    let search_id = ui.id().with("post-process-search");
    let mut query = ui.ctx().data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut query)
                .hint_text("Search post settings (e.g. bloom, exposure, ssr, ao, lut)...")
                .desired_width((ui.available_width() - 32.).max(120.)),
        );
        if !query.is_empty() && ui.small_button("×").on_hover_text("Clear search").clicked() {
            query.clear();
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(search_id, query.clone()));
    let query = query.trim().to_ascii_lowercase();
    let q = match query.as_str() {
        "ssao" | "ambient occlusion" => "ao",
        "ssgi" | "screen space gi" => "gi",
        "screen space reflections" | "screen-space reflections" => "ssr",
        "aces" | "filmic" | "tonemapping" => "tone mapper",
        "white balance" => "temperature",
        "wide bloom" => "convolution bloom",
        other => other,
    };
    let searching = !q.is_empty();
    let has = |label: &str| label.to_ascii_lowercase().contains(q);
    let matches = |labels: &[&str]| labels.iter().any(|l| has(l));
    let mut found = false;

    let lens_labels = [
        "Lens", "Bloom Intensity", "Bloom Threshold", "Convolution Bloom",
        "Auto Exposure", "Auto Exposure Min EV", "Auto Exposure Max EV",
        "Chromatic Aberration", "Chromatic Aberration Start",
        "Lens Flare Intensity", "Lens Flare Threshold", "Lens Dirt (uses bloom)",
        "Vignette", "Lens Distortion", "Sharpen",
    ];
    if matches(&lens_labels) {
        found = true;
        let show = |label: &str| has("Lens") || has(label);
        let matches = |labels: &[&str]| labels.iter().any(|l| show(l));
        let mut header = egui::CollapsingHeader::new("Lens").default_open(true);
        if searching { header = header.open(Some(true)); }
        header.show(ui, |ui| {
            if matches(&["Bloom", "Bloom Intensity", "Bloom Threshold", "Convolution Bloom"]) {
                ui.weak("Bloom");
                if show("Bloom Intensity") { changed |= optional_number(ui, "Bloom Intensity", &mut post.bloom, 1., 0. ..=8., 0.01); }
                if show("Bloom Threshold") { changed |= optional_number(ui, "Bloom Threshold", &mut post.bloom_threshold, 1., 0.01..=64., 0.05); }
                if show("Convolution Bloom") {
                    changed |= optional_bool(ui, "Convolution Bloom", &mut post.convolution_bloom);
                    ui.small("On adds a wider glow band. Set Bloom Intensity above zero to see it.");
                }
            }
            if matches(&["Exposure", "Auto Exposure", "Auto Exposure Min EV", "Auto Exposure Max EV"]) {
                ui.weak("Exposure");
                if show("Auto Exposure") { changed |= optional_number(ui, "Auto Exposure", &mut post.auto_exposure, 0.5, 0. ..=1., 0.01); }
                let max_ev = post.exposure_max_ev.unwrap_or(8.);
                if show("Auto Exposure Min EV") { changed |= optional_number(ui, "Auto Exposure Min EV", &mut post.exposure_min_ev, (-2.0_f32).min(max_ev), -8. ..=max_ev, 0.1); }
                let min_ev = post.exposure_min_ev.unwrap_or(-8.);
                if show("Auto Exposure Max EV") { changed |= optional_number(ui, "Auto Exposure Max EV", &mut post.exposure_max_ev, 2.0_f32.max(min_ev), min_ev..=8., 0.1); }
            }
            if matches(&["Chromatic Aberration", "Chromatic Aberration Start"]) {
                ui.weak("Chromatic Aberration");
                if show("Chromatic Aberration") { changed |= optional_number(ui, "Chromatic Aberration", &mut post.chromatic_aberration, 0.15, 0. ..=1., 0.01); }
                if show("Chromatic Aberration Start") { changed |= optional_number(ui, "Chromatic Aberration Start", &mut post.chromatic_aberration_start, 0., 0. ..=1., 0.01); }
            }
            if matches(&["Lens Flares", "Lens Flare Intensity", "Lens Flare Threshold", "Lens Dirt (uses bloom)"]) {
                ui.weak("Lens Flares & Dirt");
                if show("Lens Flare Intensity") { changed |= optional_number(ui, "Lens Flare Intensity", &mut post.lens_flare, 0.5, 0. ..=4., 0.01); }
                if show("Lens Flare Threshold") { changed |= optional_number(ui, "Lens Flare Threshold", &mut post.lens_flare_threshold, 2., 0.01..=64., 0.05); }
                if show("Lens Dirt (uses bloom)") { changed |= optional_number(ui, "Lens Dirt (uses bloom)", &mut post.lens_dirt, 0.45, 0. ..=2., 0.01); }
            }
            if matches(&["Image Effects", "Vignette", "Lens Distortion", "Sharpen"]) {
                ui.weak("Image Effects");
                if show("Vignette") { changed |= optional_number(ui, "Vignette", &mut post.vignette, 0.5, 0. ..=2., 0.01); }
                if show("Lens Distortion") { changed |= optional_number(ui, "Lens Distortion", &mut post.lens_distortion, 0., -1. ..=1., 0.01); }
                if show("Sharpen") {
                    changed |= optional_number(ui, "Sharpen", &mut post.sharpen, 0.25, 0. ..=1., 0.01);
                    ui.small("Enhances local detail. Off at zero or with block pixelation.");
                }
            }
        });
    }

    let grading_labels = [
        "Color Grading", "Temperature", "Tint", "Contrast", "Saturation", "Gamma",
        "Color Lift", "Color Gain", "Color Wheel Gamma",
        "Shadows Gain", "Midtones Gain", "Highlights Gain", "Tone Mapper", "Neutral LUT",
    ];
    if matches(&grading_labels) {
        found = true;
        let show = |label: &str| has("Color Grading") || has(label);
        let matches = |labels: &[&str]| labels.iter().any(|l| show(l));
        let mut header = egui::CollapsingHeader::new("Color Grading").default_open(true);
        if searching { header = header.open(Some(true)); }
        header.show(ui, |ui| {
            if matches(&["Temperature", "Tint"]) {
                ui.weak("Temperature");
                if show("Temperature") { changed |= optional_number(ui, "Temperature", &mut post.temperature, 0., -1. ..=1., 0.01); }
                if show("Tint") { changed |= optional_number(ui, "Tint", &mut post.tint, 0., -1. ..=1., 0.01); }
            }
            if matches(&["Global", "Contrast", "Saturation", "Gamma", "Color Lift", "Color Gain", "Color Wheel Gamma"]) {
                ui.weak("Global");
                if show("Contrast") { changed |= optional_number(ui, "Contrast", &mut post.contrast, 1., 0.25..=4., 0.01); }
                if show("Saturation") { changed |= optional_number(ui, "Saturation", &mut post.saturation, 1., 0. ..=4., 0.01); }
                if show("Gamma") { changed |= optional_number(ui, "Gamma", &mut post.gamma, 1., 0.1..=4., 0.01); }
                if show("Color Lift") { changed |= optional_color(ui, "Color Lift", &mut post.color_lift, [0.; 3], -1. ..=1.); }
                if show("Color Gain") { changed |= optional_color(ui, "Color Gain", &mut post.color_gain, [1.; 3], 0. ..=2.); }
                if show("Color Wheel Gamma") { changed |= optional_number(ui, "Color Wheel Gamma", &mut post.color_wheel_gamma, 1., 0.1..=4., 0.01); }
            }
            if matches(&["Shadows Gain", "Midtones Gain", "Highlights Gain"]) {
                ui.weak("Shadows / Midtones / Highlights");
                if show("Shadows Gain") { changed |= optional_color(ui, "Shadows Gain", &mut post.shadows_gain, [1.; 3], 0. ..=4.); }
                if show("Midtones Gain") { changed |= optional_color(ui, "Midtones Gain", &mut post.midtones_gain, [1.; 3], 0. ..=4.); }
                if show("Highlights Gain") { changed |= optional_color(ui, "Highlights Gain", &mut post.highlights_gain, [1.; 3], 0. ..=4.); }
            }
            if matches(&["Misc", "Tone Mapper", "Neutral LUT"]) {
                ui.weak("Misc");
                if show("Tone Mapper") {
                    ui.horizontal(|ui| {
                        use crate::project::ToneMapper;
                        ui.label("Tone Mapper");
                        let text = match post.tone_mapper {
                            None => "Inherit",
                            Some(ToneMapper::Filmic) => "Filmic",
                            Some(ToneMapper::Aces) => "ACES 1.3 SDR",
                            Some(ToneMapper::Neutral) => "Neutral",
                        };
                        egui::ComboBox::from_id_salt(ui.id().with("post-tone-mapper"))
                            .selected_text(text)
                            .show_ui(ui, |ui| {
                                changed |= ui.selectable_value(&mut post.tone_mapper, None, "Inherit").clicked();
                                for (mapper, label) in [
                                    (ToneMapper::Filmic, "Filmic"),
                                    (ToneMapper::Aces, "ACES 1.3 SDR"),
                                    (ToneMapper::Neutral, "Neutral"),
                                ] {
                                    changed |= ui
                                        .selectable_value(&mut post.tone_mapper, Some(mapper), label)
                                        .clicked();
                                }
                            });
                    });
                }
                if show("Neutral LUT") {
                    changed |= optional_bool(ui, "Neutral LUT", &mut post.neutral_lut);
                    ui.small("On bypasses the project LUT and ACES transform. Choose Off to use ACES.");
                }
            }
        });
    }

    let film_labels = ["Film", "Film Toe", "Film Shoulder", "Black Clip", "White Clip"];
    if matches(&film_labels) {
        found = true;
        let show = |label: &str| has("Film") || has(label);
        let mut header = egui::CollapsingHeader::new("Film").default_open(false);
        if searching { header = header.open(Some(true)); }
        header.show(ui, |ui| {
            if show("Film Toe") { changed |= optional_number(ui, "Film Toe", &mut post.film_toe, 0., -1. ..=4., 0.01); }
            if show("Film Shoulder") { changed |= optional_number(ui, "Film Shoulder", &mut post.film_shoulder, 0., -1. ..=4., 0.01); }
            let black_limit = (post.film_white_clip.unwrap_or(4.) - 0.001).clamp(0., 1.);
            if show("Black Clip") { changed |= optional_number(ui, "Black Clip", &mut post.film_black_clip, 0., 0. ..=black_limit, 0.005); }
            let white_min = post.film_black_clip.unwrap_or(0.) + 0.001;
            if show("White Clip") { changed |= optional_number(ui, "White Clip", &mut post.film_white_clip, 1.0_f32.max(white_min), white_min..=4., 0.01); }
        });
    }

    let gi_ssr_labels = [
        "Global Illumination & Reflections", "Screen-Space GI", "GI Radius (px)", "Spotlight Bounce (Experimental)", "Spotlight Bounce Full Resolution",
        "Spotlight Bounce Reach (m)", "Spotlight Bounce Dense Sources", "Second Spotlight Bounce", "SSR", "SSR Max Roughness",
    ];
    if matches(&gi_ssr_labels) {
        found = true;
        let show = |label: &str| has("Global Illumination & Reflections") || has(label);
        let mut header = egui::CollapsingHeader::new("Global Illumination & Reflections").default_open(false);
        if searching { header = header.open(Some(true)); }
        header.show(ui, |ui| {
            if show("Screen-Space GI") { changed |= optional_number(ui, "Screen-Space GI", &mut post.gi, 0.35, 0. ..=1., 0.01); }
            if show("GI Radius (px)") { changed |= optional_number(ui, "GI Radius (px)", &mut post.gi_radius, 12., 1. ..=64., 0.5); }
            if show("Spotlight Bounce (Experimental)") {
                changed |= optional_number(ui, "Spotlight Bounce (Experimental)", &mut post.spot_bounce, 0.25, 0. ..=1., 0.01);
                ui.weak("One shadow-casting spotlight, diffuse bounce from light-visible surfaces. Not full GI; use with no baked room lighting.");
            }
            if show("Spotlight Bounce Reach (m)") {
                changed |= optional_number(ui, "Spotlight Bounce Reach (m)", &mut post.spot_bounce_reach, 8., 1. ..=32., 0.1);
            }
            if show("Spotlight Bounce Full Resolution") { changed |= optional_bool(ui, "Spotlight Bounce Full Resolution", &mut post.spot_bounce_full_res); }
            if show("Spotlight Bounce Dense Sources") { changed |= optional_bool(ui, "Spotlight Bounce Dense Sources", &mut post.spot_bounce_dense_sources); }
            if show("Second Spotlight Bounce") { changed |= optional_bool(ui, "Second Spotlight Bounce", &mut post.spot_bounce_second); }
            if show("Second Spotlight Bounce") || show("Spotlight Bounce Dense Sources")
                || show("Spotlight Bounce Reach (m)") || show("Spotlight Bounce Full Resolution") {
                ui.small("Bounce options require nonzero Spotlight Bounce, a shadow-casting spotlight and no room bake.");
            }
            if show("SSR") { changed |= optional_number(ui, "SSR", &mut post.ssr, 0.5, 0. ..=1., 0.01); }
            if show("SSR Max Roughness") { changed |= optional_number(ui, "SSR Max Roughness", &mut post.ssr_max_roughness, 0.6, 0. ..=1., 0.01); }
        });
    }

    let ao_labels = ["Ambient Occlusion", "AO Intensity", "AO Radius"];
    if matches(&ao_labels) {
        found = true;
        let show = |label: &str| has("Ambient Occlusion") || has(label);
        let mut header = egui::CollapsingHeader::new("Ambient Occlusion").default_open(false);
        if searching { header = header.open(Some(true)); }
        header.show(ui, |ui| {
            ui.weak("Enable Ambient Occlusion under Viewport Show or in Render Export to see these settings.");
            if show("AO Intensity") { changed |= optional_number(ui, "AO Intensity", &mut post.ao_intensity, 0.65, 0. ..=4., 0.01); }
            if show("AO Radius") { changed |= optional_number(ui, "AO Radius", &mut post.ao_radius, 0.42, 0. ..=10., 0.01); }
        });
    }

    let fx_labels = ["Rendering Features & Stylization", "Film Grain", "Outline Intensity", "Pixelation (px at 1080p)"];
    if matches(&fx_labels) {
        found = true;
        let show = |label: &str| has("Rendering Features & Stylization") || has(label);
        let mut header = egui::CollapsingHeader::new("Rendering Features & Stylization").default_open(false);
        if searching { header = header.open(Some(true)); }
        header.show(ui, |ui| {
            if show("Film Grain") { changed |= optional_number(ui, "Film Grain", &mut post.film_grain, 0.5, 0. ..=2., 0.01); }
            if show("Outline Intensity") { changed |= optional_number(ui, "Outline Intensity", &mut post.outline, 0.65, 0. ..=1., 0.01); }
            if show("Pixelation (px at 1080p)") { changed |= optional_number(ui, "Pixelation (px at 1080p)", &mut post.pixelation, 16., 0. ..=128., 1.); }
        });
    }

    if !found {
        ui.weak("No matching post settings. Clear the search or try another name.");
    }
    changed
}

fn checkbox(ui: &mut egui::Ui, label: &str, value: &mut bool, default: bool) -> bool {
    ui.horizontal(|ui| {
        ui.checkbox(value, label).changed() | reset_value(ui, label, value, default)
    }).inner
}

fn number(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
    default: f32,
) -> bool {
    // Related min/max controls constrain a reset just as they constrain a drag.
    let default = default.clamp(*range.start(), *range.end());
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(v).range(range).speed(speed)).changed()
            | reset_value(ui, label, v, default)
    })
    .inner
}

fn color(ui: &mut egui::Ui, label: &str, value: &mut [f32; 3], default: [f32; 3]) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        // The picker converts through its display color space. Don't round an
        // authored color just because an unrelated field was edited this frame.
        let mut draft = *value;
        let changed = ui.color_edit_button_rgb(&mut draft).changed();
        if changed { *value = draft; }
        changed | reset_value(ui, label, value, default)
    })
    .inner
}

// Keep Auto distinct from explicit On/Off so existing scenes retain their look.
fn live_shadow_control(ui: &mut egui::Ui, value: &mut Option<bool>) -> bool {
    let previous = *value;
    ui.horizontal(|ui| {
        ui.label("Live Shadows").on_hover_text(
            "One directional light and one spot light can use live maps. The atmosphere sun has priority for the directional map; otherwise the first eligible light in scene order wins. Baked shadows are separate.",
        );
        let control = egui::ComboBox::from_id_salt("light_live_shadows")
            .selected_text(match *value {
                None => "Auto",
                Some(true) => "On",
                Some(false) => "Off",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(value, None, "Auto");
                let on = ui.selectable_value(value, Some(true), "On");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-light-shadows-on"), on.rect));
                #[cfg(not(test))]
                let _ = on;
                ui.selectable_value(value, Some(false), "Off");
            });
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-light-shadows-menu"), control.response.rect));
        #[cfg(not(test))]
        let _ = control;
        reset_value(ui, "Live Shadows", value, None);
    });
    previous != *value
}

fn light_temperature_control(ui: &mut egui::Ui, light: &mut crate::project::LightSettings) -> bool {
    let before = light.temperature_kelvin;
    let mut enabled = before.is_some();
    if checkbox(ui, "Use Temperature", &mut enabled, false) {
        light.temperature_kelvin = enabled.then_some(6500.);
    }
    if let Some(k) = &mut light.temperature_kelvin {
        number(ui, "Temperature (K)", k, 1500. ..=20_000., 25., 6500.);
    }
    before != light.temperature_kelvin
}

fn shadow_optics_control(ui: &mut egui::Ui, light: &mut crate::project::LightSettings, directional: bool) -> bool {
    let mut source = light.shadow_source_size.unwrap_or(0.);
    let mut length = light.contact_shadow_length.unwrap_or(0.);
    let (label, max, speed) = if directional {
        ("Shadow Source Angle (deg)", 12., 0.1)
    } else {
        ("Shadow Source Radius (m)", 1., 0.01)
    };
    let source_changed = number(ui, label, &mut source, 0. ..=max, speed, 0.);
    let length_changed = number(ui, "Contact Shadow Length (m)", &mut length, 0. ..=1., 0.01, 0.);
    if source_changed { light.shadow_source_size = (source > 0.).then_some(source); }
    if length_changed { light.contact_shadow_length = (length > 0.).then_some(length); }
    source_changed || length_changed
}

#[test]
fn post_panel_bypass_and_search_preserve_the_authored_layer() {
    use crate::project::PostProcessSettings;
    let ctx = egui::Context::default();
    let master = egui::Id::new("post-master-test");
    let mut post = Some(PostProcessSettings { bloom: Some(1.5), ..Default::default() });
    let frame = |post: &mut Option<PostProcessSettings>, events, query: &str| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 780.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let search = ui.id().with("post-process-search");
                ui.ctx().data_mut(|d| d.insert_temp(search, query.to_owned()));
                post_process_editor(ui, post);
            });
        });
    };
    let click = |post: &mut Option<PostProcessSettings>, id, query: &str| {
        for _ in 0..4 { frame(post, vec![], query); }
        let rect = ctx.data(|d| d.get_temp::<egui::Rect>(id)).expect("control missing");
        let pos = rect.center();
        assert!(pos.x < 420. && pos.y < 780., "inaccessible control: {pos:?}");
        for pressed in [true, false] {
            frame(post, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button:egui::PointerButton::Primary, modifiers:egui::Modifiers::NONE,
            }], query);
        }
    };
    for (text, want) in [("On",Some(true)), ("Off",Some(false)), ("Inherit",None)] {
        click(&mut post, egui::Id::new(("post-choice", "Convolution Bloom", text)), "wide bloom");
        assert_eq!(post.unwrap().convolution_bloom, want);
    }
    click(&mut post, master, "lens");
    assert!(post.unwrap().bypass);
    click(&mut post, master, "lens");
    assert!(!post.unwrap().bypass);
    assert_eq!(post.unwrap().bloom, Some(1.5));
    click(&mut post, egui::Id::new(("post-choice", "Spotlight Bounce Dense Sources", "On")), "reflections");
    assert_eq!(post.unwrap().spot_bounce_dense_sources, Some(true));
}
