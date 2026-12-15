//! A non-destructive master edit made from bounded ranges of the source sequence.
use super::*;
use crate::sequence::Shot;

#[derive(Default)]
pub(super) struct ShotEditUi {
    open: bool,
    selected: Option<usize>,
    cursor: f64,
    playing: bool,
    draft: Option<(usize, Shot)>,
    preview: Option<Viewport>,
    physics: PhysicsPreview,
}

impl ShotEditUi {
    fn advance(&mut self, elapsed: f32, fps: u32, end: u32) {
        if self.playing {
            // The final frame occupies [end, end + 1). Clamping to its start
            // every repaint would prevent playback from ever reaching the end.
            self.cursor += f64::from(elapsed.clamp(0., 0.1)) * f64::from(fps);
            if self.cursor >= f64::from(end + 1) {
                self.playing = false;
            }
        }
        if !self.playing {
            self.cursor = self.cursor.clamp(0., f64::from(end));
        }
    }
}

enum Edit {
    Add(Shot),
    Change(usize, Shot),
    Move(usize, usize),
    Remove(usize),
}

impl Editor {
    pub(super) fn shot_edit_button(&mut self, ui: &mut egui::Ui) {
        let button = ui.small_button("Shot Edit");
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-open-shot-edit"), button.rect));
        if button.on_hover_text("Assemble source shots without rewriting their keys").clicked() {
            self.transport.pause();
            self.shot_edit.open = true;
        }
    }

    pub(super) fn shot_edit_window(&mut self, ctx: &egui::Context) {
        if !self.shot_edit.open || self.project_prompt.is_some() || self.exit_prompt {
            self.shot_edit.preview = None;
            return;
        }
        let mut open = true;
        let end = self.project.sequence.shot_edit_end().unwrap_or(0);
        self.shot_edit.advance(ctx.input(|i| i.stable_dt), self.project.sequence.fps, end);
        if self.shot_edit.playing {
            ctx.request_repaint();
        }
        let mut edit = None;
        let mut seek_source = None;
        let mut export = None;
        egui::Window::new("Shot Edit").open(&mut open).default_width(730.)
            .default_pos([35., 100.]).resizable(true).show(ctx, |ui| {
            let frame = self.transport.frame();
            let source_last = self.project.sequence.last_frame();
            ui.weak("Arrange source ranges here. Edit animation, lens keys and dialogue on the source timeline.");
            ui.horizontal_wrapped(|ui| {
                let cut = self.project.sequence.camera_cuts().range(..=frame).next_back();
                let add = ui.add_enabled(cut.is_some(), egui::Button::new("Add Current Camera Cut"));
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-add-source-cut"), add.rect));
                if add.clicked() {
                    if let Some((&first, &camera)) = cut {
                        let last = self.project.sequence.camera_cuts().range((first + 1)..)
                            .next().map_or(source_last, |(&next, _)| next - 1);
                        edit = Some(Edit::Add(Shot { first, last,
                            name: self.project.actors[camera].name.chars().take(64).collect() }));
                    }
                }
                ui.menu_button("Add Source Range", |ui| {
                    let id = ui.id().with("shot-range");
                    let mut range = ui.ctx().data(|d| d.get_temp::<Shot>(id))
                        .unwrap_or_else(|| Shot {
                            first: frame, last: (frame + self.project.sequence.fps - 1).min(source_last),
                            name: format!("Shot {}", self.project.sequence.shots().len() + 1),
                        });
                    Self::shot_fields(ui, &mut range, source_last);
                    ui.ctx().data_mut(|d| d.insert_temp(id, range.clone()));
                    if ui.add_enabled(range.first <= range.last && !range.name.trim().is_empty(),
                        egui::Button::new("Add Shot")).clicked() {
                        edit = Some(Edit::Add(range));
                        ui.ctx().data_mut(|d| d.remove::<Shot>(id));
                        ui.close_menu();
                    }
                });
                if ui.add_enabled(self.project.sequence.shot_edit_end().is_some(),
                    egui::Button::new("Export Full Edit")).clicked() {
                    export = Some((0, end));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().max_height(170.).show(ui, |ui| {
                let count = self.project.sequence.shots().len();
                for (index, (start, shot)) in self.project.sequence.shot_ranges().enumerate() {
                    ui.push_id(index, |ui| ui.horizontal(|ui| {
                        let last = start + shot.len() - 1;
                        let item = ui.selectable_label(self.shot_edit.selected == Some(index),
                            format!("{:02}  {}  |  Edit {:04}-{:04}  |  Source {:04}-{:04}",
                            index + 1, super::truncate(&shot.name, 22), start, last, shot.first, shot.last));
                        if item.clicked() {
                            self.shot_edit.selected = Some(index);
                            self.shot_edit.cursor = start.into();
                            self.shot_edit.playing = false;
                        }
                        let earlier = ui.add_enabled(index > 0, egui::Button::new("Up"));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-shot-up", index)), earlier.rect));
                        if earlier.clicked() {
                            edit = Some(Edit::Move(index, index - 1));
                        }
                        if ui.add_enabled(index + 1 < count, egui::Button::new("Down")).clicked() {
                            edit = Some(Edit::Move(index, index + 1));
                        }
                        ui.menu_button("Shot", |ui| {
                            let mut draft = self.shot_edit.draft.as_ref()
                                .filter(|(i, _)| *i == index)
                                .map_or_else(|| shot.clone(), |(_, draft)| draft.clone());
                            Self::shot_fields(ui, &mut draft, source_last);
                            self.shot_edit.draft = Some((index, draft.clone()));
                            if ui.add_enabled(draft.first <= draft.last && !draft.name.trim().is_empty(),
                                egui::Button::new("Apply Trim / Rename")).clicked() {
                                edit = Some(Edit::Change(index, draft));
                                ui.close_menu();
                            }
                            if ui.button("Go to Source").clicked() {
                                seek_source = Some(shot.first);
                                ui.close_menu();
                            }
                            if ui.button("Export This Shot").clicked() {
                                export = Some((start, last));
                                ui.close_menu();
                            }
                            if ui.button("Remove From Edit").clicked() {
                                edit = Some(Edit::Remove(index));
                                ui.close_menu();
                            }
                        });
                    }));
                }
            });
            if self.project.sequence.shot_edit_end().is_none() {
                ui.weak("Add camera cuts or enter a source range to start the edit.");
                return;
            }
            ui.horizontal(|ui| {
                if ui.button(if self.shot_edit.playing { "Pause" } else { "Play Edit" }).clicked() {
                    if !self.shot_edit.playing && self.shot_edit.cursor >= f64::from(end) {
                        self.shot_edit.cursor = 0.;
                    }
                    self.shot_edit.playing = !self.shot_edit.playing;
                    if self.shot_edit.playing {
                        ctx.request_repaint();
                    }
                }
                let mut cursor = self.shot_edit.cursor.floor().min(end as f64) as u32;
                if ui.add(egui::Slider::new(&mut cursor, 0..=end).text("Edit frame")).changed() {
                    self.shot_edit.cursor = cursor.into();
                    self.shot_edit.playing = false;
                }
            });
            if let Some(shot) = self.project.sequence.shot_at(self.shot_edit.cursor as u32) {
                // This monitor only evaluates the source. Never seek its transport, edit
                // tracks, or consume a transform draft from the source workspace.
                let master_draft = self.pose_draft.take();
                let old = std::mem::replace(&mut self.transport.frame, shot.source.into());
                if ui.available_width() > 0. {
                    std::mem::swap(&mut self.animation_workspace.preview, &mut self.shot_edit.preview);
                    std::mem::swap(&mut self.physics_preview, &mut self.shot_edit.physics);
                    self.refresh_physics();
                    self.animation_preview(ui);
                    std::mem::swap(&mut self.physics_preview, &mut self.shot_edit.physics);
                    std::mem::swap(&mut self.animation_workspace.preview, &mut self.shot_edit.preview);
                }
                self.transport.frame = old;
                self.pose_draft = master_draft;
            }
        });
        self.shot_edit.open = open;
        if !open {
            self.shot_edit.playing = false;
            self.shot_edit.preview = None;
        }
        if let Some(edit) = edit {
            self.apply_shot_edit(edit);
        }
        if let Some(frame) = seek_source {
            self.transport.seek(frame);
            self.pose_draft = None;
        }
        if let Some((first, last)) = export {
            self.shot_edit.playing = false;
            self.open_shot_export(first, last);
        }
    }

    fn shot_fields(ui: &mut egui::Ui, shot: &mut Shot, end: u32) {
        ui.add(egui::TextEdit::singleline(&mut shot.name).char_limit(64));
        ui.add(egui::DragValue::new(&mut shot.first).range(0..=end).prefix("Source in "));
        ui.add(egui::DragValue::new(&mut shot.last).range(0..=end).prefix("Source out "));
    }

    fn apply_shot_edit(&mut self, edit: Edit) {
        let before = self.history_snapshot();
        let mut shots = self.project.sequence.shots().to_vec();
        let selected = match edit {
            Edit::Add(shot) => { shots.push(shot); Some(shots.len() - 1) }
            Edit::Change(index, shot) => { shots[index] = shot; Some(index) }
            Edit::Move(from, to) => { shots.swap(from, to); Some(to) }
            Edit::Remove(index) => { shots.remove(index); None }
        };
        match self.project.sequence.set_shots(shots) {
            Ok(()) => {
                self.shot_edit.selected = selected;
                self.shot_edit.draft = None;
                self.shot_edit.playing = false;
                self.shot_edit.cursor = selected.and_then(|index| self.project.sequence.shot_ranges()
                    .nth(index).map(|(start, _)| f64::from(start))).unwrap_or(0.);
                self.record_edit("Edit Shots", before);
                self.dirty = true;
                self.status = (true, "Shot edit updated; source tracks unchanged".into());
            }
            Err(error) => self.status = (false, error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Shot, ShotEditUi};
    use crate::sequence::Sequence;

    #[test]
    fn shot_edit_plays_one_frame_at_high_refresh_then_stops() {
        for hz in [60, 120] {
            let mut edit = ShotEditUi { playing: true, ..Default::default() };
            let ticks = (hz + 23) / 24;
            for tick in 1..=ticks {
                edit.advance(1. / hz as f32, 24, 0);
                assert_eq!(edit.playing, tick < ticks);
                assert_eq!(edit.cursor.floor(), 0.);
            }
            assert_eq!(edit.cursor, 0.);
        }
    }

    #[test]
    fn shot_edit_stops_on_the_last_source_frame_after_reordering() {
        let mut sequence = Sequence::default();
        sequence.set_shots(vec![
            Shot { name: "Later".into(), first: 40, last: 41 },
            Shot { name: "Earlier".into(), first: 8, last: 9 },
        ]).unwrap();
        let end = sequence.shot_edit_end().unwrap();
        for hz in [60, 120] {
            let mut edit = ShotEditUi { playing: true, ..Default::default() };
            let mut seen = vec![];
            for _ in 0..hz {
                let source = sequence.shot_at(edit.cursor as u32).unwrap().source;
                if seen.last() != Some(&source) {
                    seen.push(source);
                }
                if !edit.playing {
                    break;
                }
                edit.advance(1. / hz as f32, 24, end);
            }
            assert!(!edit.playing);
            assert_eq!(seen, [40, 41, 8, 9]);
            assert_eq!(edit.cursor, f64::from(end));
            edit.advance(0.1, 24, end);
            assert_eq!(sequence.shot_at(edit.cursor as u32).unwrap().source, 9);
        }
    }
}
