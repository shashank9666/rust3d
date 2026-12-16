//! Typed body pose controls shared by the Timeline and Animation Editor.
use super::*;
use crate::rig::body_pose::{self, Channel};

impl Editor {
    pub(in crate::editor) fn edit_body_pose(&mut self, actor: usize, channel: Channel, frame: u32, key: Option<Vec3>) -> bool {
        if frame > self.project.sequence.last_frame()
            || key.is_some_and(|v| !channel.valid(v))
            || !self.project.actors.get(actor).and_then(|a| self.project.assets.get(a.asset))
                .and_then(|a| a.mesh.rig.as_ref()).is_some_and(|rig| rig.body_pose.supports(channel))
        {
            return false;
        }
        let before = self.history_snapshot();
        let tracks = &mut self.project.actors[actor].body_pose_keys;
        let changed = if let Some(key) = key {
            tracks.entry(channel).or_default().insert(frame, key) != Some(key)
        } else if let Some(keys) = tracks.get_mut(&channel) {
            let changed = keys.remove(&frame).is_some();
            if keys.is_empty() { tracks.remove(&channel); }
            changed
        } else { false };
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.status = (true, format!("{} at frame {frame:04}", channel.label()));
            self.record_edit("Edit Body Pose", before);
        }
        changed
    }

    pub(in crate::editor) fn body_control_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32, channel: Channel) {
        let item = &self.project.actors[actor];
        let supported = self.project.assets[item.asset].mesh.rig.as_ref()
            .is_some_and(|rig| rig.body_pose.supports(channel));
        ui.strong(channel.label());
        if !supported {
            ui.weak("This joint has no supported humanoid binding.");
            return;
        }
        let previous = body_pose::sample(&item.body_pose_keys, channel, frame as f32);
        let keyed = item.body_pose_keys.get(&channel).is_some_and(|keys| keys.contains_key(&frame));
        let draft_id = ui.id().with(("body-value", &self.project.root, actor, channel, frame, previous.to_array().map(f32::to_bits)));
        let mut value = ui.ctx().data(|d| d.get_temp::<Vec3>(draft_id)).unwrap_or(previous);
        ui.weak(match channel {
            Channel::Pelvis => "Additive bind-space offset in model units.",
            Channel::Head => "Additive local pitch, yaw and roll in degrees.",
        });
        let limit = channel.limit();
        let speed = if channel == Channel::Pelvis { 0.005 } else { 0.25 };
        ui.horizontal(|ui| {
            for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                let response = ui.add(egui::DragValue::new(&mut value[i])
                    .range(-limit..=limit).speed(speed).max_decimals(3).prefix(format!("{axis} ")));
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-body-value", channel, i)), response.rect));
                #[cfg(not(test))]
                let _ = response;
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(draft_id, value));
        ui.horizontal_wrapped(|ui| {
            let key = ui.button(if keyed { "Update Key" } else { "Set Key" });
            let reset = ui.button("Key Zero").on_hover_text("Keep the underlying clip pose at this frame.");
            let remove = ui.add_enabled(keyed, egui::Button::new("Delete Key"));
            #[cfg(test)]
            for (name, button) in [("key", &key), ("zero", &reset), ("delete", &remove)] {
                ui.ctx().data_mut(|d| d.insert_temp(
                    egui::Id::new(("test-body-button", channel, name)),
                    (button.id, button.rect.intersect(ui.clip_rect()), button.enabled()),
                ));
            }
            let edit = if key.clicked() { Some(Some(value)) }
                else if reset.clicked() { Some(Some(Vec3::ZERO)) }
                else if remove.clicked() { Some(None) }
                else { None };
            if let Some(edit) = edit {
                self.edit_body_pose(actor, channel, frame, edit);
                ui.ctx().data_mut(|d| d.remove::<Vec3>(draft_id));
                ui.close_menu();
            }
        });
    }
}
