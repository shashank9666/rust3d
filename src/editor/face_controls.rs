use super::*;
use crate::rig::face_bones::Channel;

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
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else {
            return;
        };
        let available = |c| rig.face_bones.range(c);
        if !Channel::ALL.into_iter().any(|c| available(c).is_some()) {
            ui.weak("No mapped, skinned eye pair or jaw under the head.");
            return;
        }
        ui.strong(format!("Eyes and jaw at {frame:04}"));
        ui.small("Degrees added to the clip. Positive gaze: character's right / up.");
        let mut edit = None;
        egui::Grid::new(("face-bone-controls", actor))
            .num_columns(5)
            .spacing(egui::vec2(8., 4.))
            .show(ui, |ui| {
                for channel in Channel::ALL {
                    let Some(range) = available(channel) else {
                        continue;
                    };
                    let keys = item.face_bone_keys.get(&channel);
                    let keyed = keys.is_some_and(|k| k.contains_key(&frame));
                    let mut v =
                        keys.map_or(0., |k| crate::mouth::face_value(k, frame as f32, true));
                    ui.label(channel.label());
                    let input = ui
                        .add(
                            egui::DragValue::new(&mut v)
                                .range(range)
                                .speed(0.1)
                                .max_decimals(2)
                                .suffix("°"),
                        )
                        .on_hover_text(
                            "Drag or type an angle to key this frame. Eases between keys.",
                        );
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
