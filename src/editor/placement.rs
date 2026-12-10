//! Place Actors commands, inspector controls and camera pilot.
use super::{add_menu::AddItem, modes::Shape, *};
use crate::project::{Actor, SceneActor, SceneActorKind};
use glam::{Mat4, Quat};

impl Editor {
    pub(super) fn add_item_available(&self, item: AddItem) -> bool {
        use AddItem::*;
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
                | VolumetricCloud
                | PostProcessVolume
                | BlockingVolume
        )
    }

    pub(super) fn place_add_item(&mut self, item: AddItem, at: Option<Vec3>) -> bool {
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
            BoundsVolume => SceneActorKind::Volume,
            ParticleEmitter => SceneActorKind::ParticleEmitter,
            _ => return false,
        };
        let camera_kind = matches!(kind, SceneActorKind::Camera | SceneActorKind::CineCamera);
        let view = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.));
        let (camera, config) = self.displayed_view();
        let (eye, view_direction) = Self::screen_ray(camera, config, view, view.center());
        let eye = if config.projection.is_orthographic() {
            camera.target - view_direction * camera.distance
        } else {
            eye
        };
        let surface = || self.drop_position(view, view.center());
        let position = match (kind, at) {
            (SceneActorKind::Camera | SceneActorKind::CineCamera, None) => eye,
            (_, Some(p)) => p,
            _ => surface(),
        } + match kind {
            SceneActorKind::PointLight | SceneActorKind::SpotLight | SceneActorKind::RectLight => {
                Vec3::Y * 3.
            }
            SceneActorKind::Camera | SceneActorKind::CineCamera if at.is_some() => Vec3::Y * 1.6,
            _ => Vec3::ZERO,
        };
        match self.project.place_scene_actor(kind, position) {
            Ok(index) => {
                let actor = &mut self.project.actors[index];
                if camera_kind {
                    let up = camera
                        .matrix_for(1., config)
                        .row(1)
                        .truncate()
                        .normalize_or_zero();
                    let rotation = Mat4::look_to_rh(Vec3::ZERO, view_direction, up).inverse();
                    let (x, y, z) = Quat::from_mat4(&rotation).to_euler(glam::EulerRot::XYZ);
                    actor.rotation = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
                } else if matches!(kind, SceneActorKind::SpotLight | SceneActorKind::RectLight) {
                    actor.rotation = Vec3::new(-65., 0., 0.);
                } else if kind == SceneActorKind::DirectionalLight {
                    actor.rotation = Vec3::new(-42., 32., 0.);
                }
                let asset = actor.asset;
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
                true
            }
            Err(err) => {
                self.status = (false, format!("{err:#}"));
                false
            }
        }
    }

    pub(super) fn actor_visual_transform(&self, index: usize, actor: &Actor) -> Mat4 {
        if self.gizmo_pose(index).is_none() {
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
        if pose.is_some() || procedural.is_some() {
            let mut displayed = actor.clone();
            if let Some(pose) = pose {
                pose.apply(&mut displayed);
            }
            if let Some(adjustment) = procedural {
                adjustment.apply(&mut displayed);
            }
            displayed.transform()
        } else {
            actor.transform()
        }
    }

    pub(super) fn active_scene_camera(&self) -> Option<(OrbitCamera, f32)> {
        self.scene_camera_at(self.active_camera_index()?)
    }

    pub(super) fn scene_camera_at(&self, index: usize) -> Option<(OrbitCamera, f32)> {
        let actor = self.project.actors.get(index)?;
        let (SceneActor::Camera(settings) | SceneActor::CineCamera(settings)) =
            actor.scene.as_ref()?
        else {
            return None;
        };
        let transform = self.actor_visual_transform(index, actor);
        let eye = transform.w_axis.truncate();
        let forward = transform.transform_vector3(-Vec3::Z).normalize_or_zero();
        if forward == Vec3::ZERO {
            return None;
        }
        let back = -forward;
        let yaw = if back.x.hypot(back.z) < 0.0001 {
            let right = transform.transform_vector3(Vec3::X);
            (-right.z).atan2(right.x)
        } else {
            back.x.atan2(back.z)
        };
        let pitch = back.y.clamp(-0.99999, 0.99999).asin();
        let (s, c) = pitch.sin_cos();
        let back = Vec3::new(yaw.sin() * c, s, yaw.cos() * c);
        Some((
            OrbitCamera {
                target: eye - back * 8.,
                distance: 8.,
                yaw,
                pitch,
            },
            settings.fov_deg,
        ))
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
            self.select_actor(i);
            self.selected_asset = None;
            true
        } else {
            false
        }
    }

    pub(super) fn paint_scene_markers(&self, ui: &egui::Ui, rect: Rect) {
        if self.active_scene_camera().is_some() {
            return;
        }
        let painter = ui.painter_at(rect);
        for (i, actor) in self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible)
        {
            let Some(scene) = &actor.scene else {
                continue;
            };
            let matrix = self.actor_visual_transform(i, actor);
            let Some((p, _)) = Self::marker_projection(
                rect,
                self.camera,
                self.free_view_config(),
                matrix.w_axis.truncate(),
            ) else {
                continue;
            };
            if !rect.expand(14.).contains(p) {
                continue;
            }
            let selected = self.selected_actor == Some(i);
            let color = if selected {
                C::from_rgb(255, 167, 58)
            } else {
                TEXT
            };
            let icon = match scene {
                SceneActor::Camera(_) | SceneActor::CineCamera(_) => Icon::Camera,
                SceneActor::DirectionalLight(_)
                | SceneActor::PointLight(_)
                | SceneActor::SpotLight(_)
                | SceneActor::RectLight(_)
                | SceneActor::SkyLight(_) => Icon::Light,
                SceneActor::LevelSequence => Icon::Slate,
                SceneActor::Volume(_) => Icon::Mesh,
                _ => Icon::Scene,
            };
            painter.circle_filled(p, 10., C::from_black_alpha(170));
            paint_glyph(
                &painter,
                Rect::from_center_size(p, Vec2::splat(14.)),
                icon,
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
            if let SceneActor::Volume(bounds) = scene {
                for axis in 0..3 {
                    for corner in 0..8 {
                        if corner & (1 << axis) != 0 {
                            continue;
                        }
                        let project = |n| {
                            let mut local = bounds.size * -0.5;
                            for j in 0..3 {
                                if n & (1 << j) != 0 {
                                    local[j] = -local[j];
                                }
                            }
                            Self::marker_projection(
                                rect,
                                self.camera,
                                self.free_view_config(),
                                matrix.transform_point3(local),
                            )
                            .map(|p| p.0)
                        };
                        if let (Some(a), Some(b)) = (project(corner), project(corner | (1 << axis)))
                        {
                            painter.line_segment(
                                [a, b],
                                Stroke::new(
                                    1_f32,
                                    color.gamma_multiply(if selected { 1. } else { 0.48 }),
                                ),
                            );
                        }
                    }
                }
            }
        }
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
        match scene {
            SceneActor::Camera(camera) | SceneActor::CineCamera(camera) => {
                if kind == SceneActorKind::CineCamera {
                    let mut lens = camera.lens.unwrap_or_default();
                    let old = lens;
                    let mut focal = old.focal_length(camera.fov_deg);
                    let old_focal = focal;
                    ui.strong("Current Camera Settings");
                    egui::CollapsingHeader::new("Filmback")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.menu_button("Filmback Preset", |ui| {
                                for (label, width, height) in [
                                    ("16:9 Digital Film", 23.76, 13.365),
                                    ("Super 35", 24.89, 18.66),
                                    ("35mm Full Frame", 36., 24.),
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
                                0.05,
                            );
                            number(
                                ui,
                                "Sensor Height (mm)",
                                &mut lens.sensor_height_mm,
                                1. ..=100.,
                                0.05,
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
                                0.25,
                            );
                            number(
                                ui,
                                "Max Focal Length (mm)",
                                &mut lens.max_focal_mm,
                                lens.min_focal_mm..=2000.,
                                0.25,
                            );
                            number(ui, "Squeeze Factor", &mut lens.squeeze, 1. ..=3., 0.025);
                        });
                    number(
                        ui,
                        "Current Focal Length (mm)",
                        &mut focal,
                        lens.min_focal_mm..=lens.max_focal_mm,
                        0.25,
                    );
                    let enabled_gate = camera.lens.is_some_and(|l| !l.unconstrained);
                    let mut gate = enabled_gate;
                    if ui.checkbox(&mut gate, "Constrain Aspect Ratio").changed() {
                        lens.unconstrained = !gate;
                        camera.lens = Some(lens);
                        changed = true;
                    }
                    if lens != old || focal != old_focal {
                        camera.fov_deg = lens.vertical_fov(focal);
                        camera.lens = Some(lens);
                        changed = true;
                    }
                    ui.small(format!("Vertical Field of View: {:.2}°", camera.fov_deg));
                } else {
                    changed |= number(ui, "Field of View", &mut camera.fov_deg, 5. ..=170., 0.3);
                }
                changed |= number(
                    ui,
                    "Current Aperture (f-stop)",
                    &mut camera.aperture,
                    0.7..=64.,
                    0.1,
                );
                egui::CollapsingHeader::new("Focus Settings")
                    .default_open(true)
                    .show(ui, |ui| {
                        if kind == SceneActorKind::CineCamera {
                            changed |= ui
                                .checkbox(&mut camera.depth_of_field, "Enable Depth of Field")
                                .changed();
                        }
                        changed |= number(
                            ui,
                            "Manual Focus Distance",
                            &mut camera.focus_distance,
                            0.01..=10000.,
                            0.5,
                        );
                    });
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
            SceneActor::LevelSequence => {
                if ui.button("Open Sequencer").clicked() && !self.show_sequencer {
                    self.toggle_sequencer();
                }
            }
            SceneActor::DirectionalLight(light) | SceneActor::SkyLight(light) => {
                if kind == SceneActorKind::DirectionalLight {
                    changed |= ui
                        .checkbox(&mut light.atmosphere_sun, "Atmosphere Sun Light")
                        .on_hover_text(
                            "Rotation drives the sky, cloud lighting and aerial perspective.",
                        )
                        .changed();
                }
                changed |= number(ui, "Intensity", &mut light.intensity, 0. ..=64., 0.05);
                changed |= color(ui, "Light Color", &mut light.color);
            }
            SceneActor::PointLight(light)
            | SceneActor::SpotLight(light)
            | SceneActor::RectLight(light) => {
                changed |= number(ui, "Intensity", &mut light.intensity, 0. ..=64., 0.05);
                changed |= color(ui, "Light Color", &mut light.color);
                changed |= number(
                    ui,
                    "Attenuation Radius",
                    &mut light.range,
                    0.1..=1000.,
                    0.25,
                );
                if kind == SceneActorKind::SpotLight {
                    changed |= number(ui, "Outer Cone Angle", &mut light.cone_deg, 1. ..=89., 0.2);
                }
                if kind == SceneActorKind::RectLight {
                    changed |= number(ui, "Source Width", &mut light.width, 0.05..=100., 0.1);
                    changed |= number(ui, "Source Height", &mut light.height, 0.05..=100., 0.1);
                }
            }
            SceneActor::HeightFog(fog) => {
                changed |= number(ui, "Fog Density", &mut fog.density, 0. ..=2., 0.005);
                changed |= number(ui, "Height Falloff", &mut fog.falloff, 0. ..=4., 0.01);
                changed |= color(ui, "Fog Color", &mut fog.color);
            }
            SceneActor::SkyAtmosphere(sky) => {
                changed |= number(ui, "Strength", &mut sky.strength, 0. ..=4., 0.03);
                changed |= color(ui, "Sky Color", &mut sky.color);
            }
            SceneActor::VolumetricCloud(cloud) => {
                changed |= number(ui, "Coverage", &mut cloud.coverage, 0. ..=1., 0.01);
                changed |= number(ui, "Opacity", &mut cloud.opacity, 0. ..=1., 0.01);
                ui.small("Procedural cloud layer; no volumetric shadow maps.");
            }
            SceneActor::Volume(volume) => {
                ui.small("Editor bounds only. Does not affect physics or rendering.");
                changed |= xyz(ui, &mut volume.size, 0.05..=1000., 0.1, None);
            }
            SceneActor::ParticleEmitter(emitter) => {
                ui.strong("Emission");
                changed |= number(ui, "Rate / sec", &mut emitter.rate, 0.0..=96., 1.);
                changed |= number(ui, "Lifetime (sec)", &mut emitter.lifetime, 0.05..=8., 0.05);
                changed |= number(ui, "Speed", &mut emitter.speed, 0.0..=50., 0.1);
                changed |= number(
                    ui,
                    "Spread (degrees)",
                    &mut emitter.spread_deg,
                    0.0..=90.,
                    1.,
                );
                changed |= number(ui, "Size", &mut emitter.size, 0.01..=5., 0.02);
                changed |= number(ui, "Gravity", &mut emitter.gravity, -30.0..=30., 0.1);
                ui.horizontal(|ui| {
                    ui.label("Color");
                    changed |= ui.color_edit_button_rgb(&mut emitter.color).changed();
                    ui.label("Seed");
                    changed |= ui.add(egui::DragValue::new(&mut emitter.seed)).changed();
                });
                ui.small("Scrub or play Sequencer to preview the effect.");
            }
            SceneActor::Empty => {}
        }
        changed
    }
}

fn number(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(v).range(range).speed(speed))
            .changed()
    })
    .inner
}

fn color(ui: &mut egui::Ui, label: &str, value: &mut [f32; 3]) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.color_edit_button_rgb(value).changed()
    })
    .inner
}
