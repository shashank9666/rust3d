use super::*;
use crate::rig::face_bones::{Channel, EyeMotion};

impl Editor {
    pub(super) fn edit_face_bone(
        &mut self,
        actor: usize,
        channel: Channel,
        frame: u32,
        value: Option<f32>,
        merge_drag: bool,
    ) -> bool {
        let Some(item) = self.project.actors.get(actor) else {
            return false;
        };
        let Some(range) = self.project.assets[item.asset]
            .mesh
            .rig
            .as_ref()
            .and_then(|r| r.face_bones.range(channel))
        else {
            return false;
        };
        let old = item
            .face_bone_keys
            .get(&channel)
            .and_then(|k| k.get(&frame))
            .copied();
        if value == old
            || frame > self.project.sequence.last_frame()
            || value.is_some_and(|v| !range.contains(&v))
        {
            return false;
        }
        let before = self.history_snapshot();
        let tracks = &mut self.project.actors[actor].face_bone_keys;
        if let Some(v) = value {
            tracks.entry(channel).or_default().insert(frame, v);
        } else if let Some(track) = tracks.get_mut(&channel) {
            track.remove(&frame);
            if track.is_empty() {
                tracks.remove(&channel);
            }
        }
        self.transport.pause();
        self.dirty = true;
        self.record_face_bone_edit(before, merge_drag)
    }

    pub(super) fn face_bone_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32) {
        self.face_bone_controls(ui, actor, frame, &Channel::ALL, false);
    }

    pub(super) fn eye_motion_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32) {
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else {
            ui.weak("Select a rigged GLB or VRM character.");
            return;
        };
        let blink = EyeMotion::supports_blink(rig);
        let camera = rig.face_bones.supports_camera_gaze();
        let mut settings = item.eye_motion.unwrap_or_default();
        let original = settings;
        let mut dragged = None;
        let mut slider = |ui: &mut egui::Ui, value: &mut f32, range, label| {
            let r = ui.add(egui::Slider::new(value, range).text(label));
            if r.drag_started() || !r.dragged() {
                ui.ctx().data_mut(|d| d.remove::<bool>(r.id));
            }
            if r.changed() && r.dragged() { dragged = Some(r.id); }
        };
        ui.strong("Eye Motion");
        let camera_check = ui.add_enabled(camera, egui::Checkbox::new(&mut settings.camera, "Look at Camera"));
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-eye-camera"), camera_check.rect));
        #[cfg(not(test))]
        let _ = camera_check;
        ui.add_enabled_ui(settings.camera && camera, |ui| {
            slider(ui, &mut settings.strength, 0. ..=1., "Camera Strength");
        });
        if !camera { ui.weak("Camera gaze requires a supported bone-driven eye pair."); }
        let blink_check = ui.add_enabled(blink, egui::Checkbox::new(&mut settings.blink, "Auto Blink"));
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-eye-auto-blink"), blink_check.rect));
        #[cfg(not(test))]
        let _ = blink_check;
        ui.add_enabled_ui(settings.blink && blink, |ui| {
            let min_interval = (settings.close + settings.hold + settings.open).max(0.2);
            slider(ui, &mut settings.interval, min_interval..=30., "Interval (s)");
            slider(ui, &mut settings.close, 0.01..=(settings.interval - settings.hold - settings.open).clamp(0.01, 0.8), "Close (s)");
            slider(ui, &mut settings.hold, 0. ..=(settings.interval - settings.close - settings.open).clamp(0., 0.8), "Hold (s)");
            slider(ui, &mut settings.open, 0.01..=(settings.interval - settings.close - settings.hold).clamp(0.01, 0.8), "Open (s)");
        });
        if !blink { ui.weak("Auto blink requires a combined blink or two eyelid morphs."); }
        ui.small("Auto blink follows timeline time; first blink starts after one interval.");
        if settings != original && settings.valid() {
            let before = self.history_snapshot();
            self.project.actors[actor].eye_motion = (settings != EyeMotion::default()).then_some(settings);
            self.dirty = true;
            let merge = dragged.is_some_and(|id| ui.ctx().data(|d| d.get_temp::<bool>(id) == Some(true)));
            let recorded = self.record_eye_settings_edit(before, merge);
            if let Some(id) = dragged { ui.ctx().data_mut(|d| d.insert_temp(id, recorded)); }
        }
        ui.separator();
        self.face_bone_controls(ui, actor, frame, &[Channel::EyeYaw, Channel::EyePitch], true);
    }

    fn face_bone_controls(
        &mut self, ui: &mut egui::Ui, actor: usize, frame: u32, channels: &[Channel], sliders: bool,
    ) {
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else {
            return;
        };
        let available = |c| rig.face_bones.range(c);
        if !channels.iter().copied().any(|c| available(c).is_some()) {
            ui.weak("No mapped, skinned eye pair or jaw under the head.");
            return;
        }
        ui.strong(format!("{} at {frame:04}", if sliders { "Manual gaze keys" } else { "Eyes and jaw" }));
        ui.small("Degrees added to the clip. Positive gaze: character's right / up.");
        let mut edit = None;
        egui::Grid::new(("face-bone-controls", actor))
            .num_columns(5)
            .spacing(egui::vec2(8., 4.))
            .show(ui, |ui| {
                for &channel in channels {
                    let Some(range) = available(channel) else {
                        continue;
                    };
                    let keys = item.face_bone_keys.get(&channel);
                    let keyed = keys.is_some_and(|k| k.contains_key(&frame));
                    let mut v =
                        keys.map_or(0., |k| crate::mouth::face_value(k, frame as f32, true));
                    ui.label(channel.label());
                    let input = if sliders {
                        ui.add(egui::Slider::new(&mut v, range).max_decimals(2))
                    } else { ui.add(
                            egui::DragValue::new(&mut v)
                                .range(range)
                                .speed(0.1)
                                .max_decimals(2)
                                .suffix("°"),
                        )
                    }.on_hover_text("Drag or type an angle to key this frame. Eases between keys.");
                    let key = ui.button(if keyed { "Keyed" } else { "Add Key" });
                    let reset = ui
                        .add_enabled(v != 0., egui::Button::new("Zero"))
                        .on_hover_text("Key zero offset here. Retain the motion in the clip.");
                    let delete = ui.add_enabled(keyed, egui::Button::new("Delete"));
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        for (name, response) in [
                            ("key", &key),
                            ("zero", &reset),
                            ("delete", &delete),
                            ("input", &input),
                        ] {
                            data.insert_temp(
                                egui::Id::new(("face-bone", channel, name)),
                                response.rect,
                            );
                        }
                    });
                    let gesture = input.id.with((frame, channel));
                    if input.drag_started() || !input.dragged() {
                        ui.ctx().data_mut(|d| d.remove::<bool>(gesture));
                    }
                    if delete.clicked() {
                        edit = Some((channel, None, None));
                    } else if reset.clicked() {
                        edit = Some((channel, Some(0.), None));
                    } else if key.clicked() || input.changed() {
                        edit = Some((channel, Some(v), input.dragged().then_some(gesture)));
                    }
                    ui.end_row();
                }
            });
        if let Some((channel, value, gesture)) = edit {
            let merge =
                gesture.is_some_and(|id| ui.ctx().data(|d| d.get_temp::<bool>(id) == Some(true)));
            let recorded = self.edit_face_bone(actor, channel, frame, value, merge);
            if let Some(id) = gesture {
                ui.ctx().data_mut(|d| d.insert_temp(id, recorded));
            }
        }
        ui.separator();
    }
}
