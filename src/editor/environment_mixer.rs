//! Author environment actors in one place, without duplicating scene settings.
use super::*;
use crate::project::{SceneActorKind, OUTDOOR_ACTORS};

#[derive(Default)]
pub(super) struct EnvironmentMixer {
    pub(super) open: bool,
    selected: Option<SceneActorKind>,
}

impl Editor {
    pub(super) fn environment_mixer_window(&mut self, ctx: &egui::Context) {
        if !self.environment_mixer.open { return; }
        let mut open = true;
        egui::Window::new("Environment Light Mixer")
            .open(&mut open).default_width(442.).default_height(390.)
            .default_pos([32., 146.]).resizable(true).show(ctx, |ui| {
            ui.weak("Edit scene actors directly. Missing lights can be created without resetting existing settings.");
            let setup = ui.add_enabled(OUTDOOR_ACTORS.into_iter()
                .any(|(kind, _)| self.project.outdoor_role(kind).is_none()),
                egui::Button::new("Add Missing Environment Actors"));
            #[cfg(test)]
            record(ui, "test-env-add-missing", &setup);
            if setup.clicked() { self.mixer_create(None); }
            ui.separator();
            for (kind, label) in OUTDOOR_ACTORS {
                let active = self.project.outdoor_role(kind);
                let mut select = false;
                let mut add = false;
                let mut visibility = None;
                ui.push_id(label, |ui| ui.horizontal(|ui| {
                    let title = if kind == SceneActorKind::DirectionalLight { "Atmosphere Sun Light" } else { kind.label() };
                    let item = ui.selectable_label(self.environment_mixer.selected == Some(kind), title);
                    #[cfg(test)]
                    record(ui, match kind {
                        SceneActorKind::HeightFog => "test-env-select-fog",
                        SceneActorKind::DirectionalLight => "test-env-select-sun",
                        _ => label,
                    }, &item);
                    if item.clicked() { select = true; }
                    if let Some(index) = active {
                        let actor = &self.project.actors[index];
                        let mut show = actor.visible;
                        let visible = ui.checkbox(&mut show, "Visible");
                        #[cfg(test)]
                        if kind == SceneActorKind::HeightFog { record(ui, "test-env-fog-visible", &visible); }
                        if visible.changed() { visibility = Some((index, show)); }
                        if ui.small_button("Locate").on_hover_text(&actor.name).clicked() {
                            self.select_actor(index);
                            self.reveal_outliner = Some(index);
                        }
                    } else {
                        add = ui.small_button("Create").clicked();
                    }
                }));
                if select { self.environment_mixer.selected = Some(kind); }
                if add { self.mixer_create(Some(kind)); }
                if let Some((index, visible)) = visibility {
                    let before = self.history_snapshot();
                    self.project.actors[index].visible = visible;
                    self.dirty = true;
                    self.record_edit("Set Environment Visibility", before);
                    ctx.request_repaint();
                }
            }
            if let Some(kind) = self.environment_mixer.selected {
                if let Some(index) = self.project.outdoor_role(kind) {
                    egui::ScrollArea::vertical().max_height(290.).show(ui, |ui| {
                        let actor = &self.project.actors[index];
                        let mut scene = actor.scene.expect("outdoor role is a scene actor");
                        let mut rotation = actor.rotation;
                        let mut position = actor.position;
                        let mut changed = false;
                        ui.push_id(index, |ui| {
                            if kind == SceneActorKind::DirectionalLight {
                                ui.horizontal(|ui| {
                                    changed |= ui.add(egui::DragValue::new(&mut rotation.x)
                                        .prefix("Pitch ").suffix("°").speed(0.25).range(-180. ..=180.)).changed();
                                    changed |= ui.add(egui::DragValue::new(&mut rotation.y)
                                        .prefix("Yaw ").suffix("°").speed(0.25).range(-360. ..=360.)).changed();
                                });
                            } else if kind == SceneActorKind::HeightFog {
                                let height = ui.add(egui::DragValue::new(&mut position.y)
                                    .prefix("Fog Height ").suffix(" m").speed(0.1).range(-1000. ..=1000.));
                                #[cfg(test)]
                                record(ui, "test-env-fog-height", &height);
                                changed |= height.changed();
                            }
                            changed |= self.scene_actor_properties(ui, index, &mut scene);
                        });
                        if changed {
                            let before = self.history_snapshot();
                            let actor = &mut self.project.actors[index];
                            actor.scene = Some(scene);
                            actor.rotation = rotation;
                            actor.position = position;
                            self.dirty = true;
                            self.record_edit("Edit Environment Actor", before);
                            ctx.request_repaint();
                        }
                    });
                }
            }
        });
        self.environment_mixer.open = open;
    }

    pub(super) fn mixer_create(&mut self, role: Option<SceneActorKind>) {
        let before = self.history_snapshot();
        let count = self.project.actors.len();
        let result = if let Some(kind) = role {
            self.project.add_outdoor_role(kind).map(|_| ())
        } else {
            self.project.add_outdoor_lighting()
        };
        if let Err(error) = result {
            self.status = (false, format!("{error:#}"));
            return;
        }
        if self.project.actors.len() > count {
            for asset in &self.project.assets[self.meshes.len()..] {
                self.meshes.push(self.gpu.upload(&asset.mesh));
            }
            self.environment_mixer.selected = role.or(Some(SceneActorKind::DirectionalLight));
            self.record_edit("Create Environment Actors", before);
            self.dirty = true;
            self.status = (true, "Missing environment actors added without resetting the scene".into());
        }
    }
}

#[cfg(test)]
fn record(ui: &egui::Ui, label: &str, item: &egui::Response) {
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(label), item.rect));
}
