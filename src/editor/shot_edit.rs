//! A non-destructive master edit over a project's animation and camera tracks.
use super::*;
use crate::sequence::{Shot, ShotEditMap, ShotTake, MAX_SPEED, MAX_TAKES, MIN_SPEED};
use anyhow::Context;

#[derive(Default)]
pub(super) struct ShotEditUi {
    open: bool,
    path: Vec<usize>,
    selected: Option<usize>,
    cursor: f64,
    playing: bool,
    draft: Option<ShotDraft>,
    preview: Option<Viewport>,
}

struct ShotDraft {
    index: usize,
    original: Shot,
    updated: Shot,
}

impl ShotEditUi {
    pub(super) fn export_playhead(&self) -> Option<u32> {
        // The assembled export runs in root edit time, not inside a nested shot.
        (self.open && self.path.is_empty()).then(|| self.cursor.floor() as u32)
    }

    pub(super) fn audio_context<'a>(&self, sequence: &'a crate::sequence::Sequence)
        -> Option<(f64, bool, &'a [Shot])> {
        self.open.then(|| (self.cursor, self.playing,
            children_at(sequence.shots(), &self.path).unwrap_or_default()))
    }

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

    fn select(&mut self, index: Option<usize>, start: u32) {
        self.selected = index;
        self.cursor = f64::from(start);
        self.playing = false;
        self.draft = None;
    }
}

enum Edit {
    Add(Shot),
    Change(usize, Shot),
    Move(usize, usize),
    Remove(usize),
    Group {
        first: usize,
        last: usize,
        name: String,
    },
    Ungroup(usize),
}

fn children_at<'a>(mut list: &'a [Shot], path: &[usize]) -> Option<&'a [Shot]> {
    for &index in path {
        list = &list.get(index)?.children;
        if list.is_empty() {
            return None;
        }
    }
    Some(list)
}

fn ranges(list: &[Shot]) -> impl Iterator<Item = (u32, &Shot)> {
    list.iter().scan(0, |start, shot| {
        let result = (*start, shot);
        *start += shot.len();
        Some(result)
    })
}

fn mutate_at(list: &mut Vec<Shot>, path: &[usize], edit: Edit) -> anyhow::Result<Option<usize>> {
    if let Some((&index, rest)) = path.split_first() {
        let shot = list
            .get_mut(index)
            .context("Nested edit no longer exists")?;
        anyhow::ensure!(!shot.children.is_empty(), "Nested edit no longer exists");
        let full = shot.first == 0 && shot.last + 1 == Shot::edit_len(&shot.children);
        let selected = mutate_at(&mut shot.children, rest, edit)?;
        let len = Shot::edit_len(&shot.children);
        anyhow::ensure!(
            len > 0,
            "Remove the whole nested edit from its parent instead"
        );
        if full {
            shot.last = len - 1;
        }
        return Ok(selected);
    }
    match edit {
        Edit::Add(shot) => {
            list.push(shot);
            Ok(Some(list.len() - 1))
        }
        Edit::Change(index, shot) => {
            *list.get_mut(index).context("Shot no longer exists")? = shot;
            Ok(Some(index))
        }
        Edit::Move(from, to) => {
            anyhow::ensure!(
                from < list.len() && to < list.len(),
                "Shot no longer exists"
            );
            list.swap(from, to);
            Ok(Some(to))
        }
        Edit::Remove(index) => {
            anyhow::ensure!(index < list.len(), "Shot no longer exists");
            list.remove(index);
            Ok(None)
        }
        Edit::Group { first, last, name } => {
            anyhow::ensure!(
                first < last && last < list.len(),
                "Select at least two adjacent shots"
            );
            let group = Shot::group(name, list[first..=last].to_vec())?;
            list.splice(first..=last, [group]);
            Ok(Some(first))
        }
        Edit::Ungroup(index) => {
            let shot = list.get(index).context("Nested edit no longer exists")?;
            anyhow::ensure!(
                can_ungroup(shot),
                "Reset the group trim and speed before ungrouping"
            );
            let shot = list.remove(index);
            list.splice(index..index, shot.children);
            Ok(Some(index))
        }
    }
}

fn can_ungroup(shot: &Shot) -> bool {
    !shot.children.is_empty()
        && shot.first == 0
        && shot.last + 1 == Shot::edit_len(&shot.children)
        && shot.speed == 100
}

impl Editor {
    pub(super) fn shot_edit_button(&mut self, ui: &mut egui::Ui) {
        let button = ui.small_button("Shot Edit");
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-open-shot-edit"), button.rect));
        if button
            .on_hover_text("Assemble shots and takes without rewriting their keys")
            .clicked()
        {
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
        let source = self.project.sequence.shots();
        // Undo/removal may have changed or removed the edit that was open.
        while children_at(source, &self.shot_edit.path).is_none() {
            self.shot_edit.path.pop();
            self.shot_edit.select(None, 0);
        }
        let local = children_at(source, &self.shot_edit.path).unwrap_or_default();
        let end = Shot::edit_len(local).saturating_sub(1);
        if local.is_empty() {
            self.shot_edit.select(None, 0);
        }
        self.shot_edit
            .advance(ctx.input(|i| i.stable_dt), self.project.sequence.fps, end);
        if self.shot_edit.playing {
            ctx.request_repaint();
        }
        let mut edit = None;
        let mut enter = None;
        let mut leave = false;
        let mut seek = None;
        let mut export = None;
        let mut monitor = None;
        egui::Window::new("Shot Edit").open(&mut open).default_width(750.)
            .default_pos([35., 100.]).resizable(true).show(ctx, |ui| {
            let frame = self.transport.frame();
            let source_last = self.project.sequence.last_frame();
            let at_root = self.shot_edit.path.is_empty();
            ui.horizontal(|ui| {
                if !at_root && ui.button("Back to parent").clicked() {
                    leave = true;
                }
                let mut breadcrumb = "Master Edit".to_string();
                let mut level = source;
                for &i in &self.shot_edit.path {
                    let shot = &level[i];
                    breadcrumb.push_str(" / ");
                    breadcrumb.push_str(&shot.name);
                    level = &shot.children;
                }
                ui.strong(breadcrumb);
            });
            ui.weak("Arrange source ranges here. Animation, lens keys and dialogue stay on the source timeline.");
            ui.horizontal_wrapped(|ui| {
                let cut = self.project.sequence.camera_cuts().range(..=frame).next_back();
                let add = ui.add_enabled(cut.is_some(), egui::Button::new("Add Current Camera Cut"));
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-add-source-cut"), add.rect));
                if add.clicked() {
                    if let Some((&first, &camera)) = cut {
                        let last = self.project.sequence.camera_cuts().range((first + 1)..)
                            .next().map_or(source_last, |(&next, _)| next - 1);
                        let name: String = self.project.actors[camera].name.chars().take(64).collect();
                        edit = Some(Edit::Add(Shot::source(name, first, last)));
                    }
                }
                ui.menu_button("Add Source Range", |ui| {
                    let id = ui.id().with("shot-range");
                    let mut range = ui.ctx().data(|d| d.get_temp::<Shot>(id))
                        .unwrap_or_else(|| Shot::source(
                            format!("Shot {}", local.len() + 1),
                            frame, (frame + self.project.sequence.fps - 1).min(source_last),
                        ));
                    Self::shot_fields(ui, &mut range, source_last);
                    ui.ctx().data_mut(|d| d.insert_temp(id, range.clone()));
                    if ui.add_enabled(range.first <= range.last && !range.name.trim().is_empty(),
                        egui::Button::new("Add Shot")).clicked() {
                        edit = Some(Edit::Add(range));
                        ui.ctx().data_mut(|d| d.remove::<Shot>(id));
                        ui.close_menu();
                    }
                });
                if local.len() >= 2 { ui.menu_button("Group Range", |ui| {
                    let id = ui.id().with("group-range");
                    let (mut first, mut last, mut name) = ui.ctx().data(|d| d.get_temp::<(usize, usize, String)>(id))
                        .unwrap_or_else(|| (1, local.len(), "Nested Edit".into()));
                    first = first.clamp(1, local.len());
                    last = last.clamp(1, local.len());
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut first).range(1..=local.len()).prefix("First shot "));
                        ui.add(egui::DragValue::new(&mut last).range(1..=local.len()).prefix("Last shot "));
                    });
                    ui.add(egui::TextEdit::singleline(&mut name).char_limit(64));
                    if ui.add_enabled(first < last && !name.trim().is_empty(), egui::Button::new("Create Nested Edit")).clicked() {
                        edit = Some(Edit::Group { first: first - 1, last: last - 1, name });
                        ui.ctx().data_mut(|d| d.remove::<(usize, usize, String)>(id));
                        ui.close_menu();
                    } else {
                        ui.ctx().data_mut(|d| d.insert_temp(id, (first, last, name)));
                    }
                }); }
                if ui.add_enabled(at_root && !local.is_empty(), egui::Button::new("Export Full Edit"))
                    .on_hover_text("Export the assembled master edit, including all nested edits and selected takes").clicked()
                {
                    export = Some((0, end));
                }
            });
            ui.add_space(4.);
            egui::ScrollArea::vertical().max_height(184.).show(ui, |ui| {
                for (index, (start, shot)) in ranges(local).enumerate() {
                    ui.push_id(index, |ui| ui.horizontal_wrapped(|ui| {
                        let last = start + shot.len() - 1;
                        let kind = if !shot.children.is_empty() { "Nested" } else if let Some(take) = shot.selected_take() {
                            take.name.as_str()
                        } else { "Original" };
                        let item = ui.selectable_label(self.shot_edit.selected == Some(index),
                            format!("{:02}  {}  |  Edit {:04}–{:04}  |  {}  {}%",
                                index + 1, super::truncate(&shot.name, 22), start, last, super::truncate(kind, 12), shot.speed));
                        if item.clicked() {
                            self.shot_edit.select(Some(index), start);
                        }
                        let earlier = ui.add_enabled(index > 0, egui::Button::new("Up"));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-shot-up", index)), earlier.rect));
                        if earlier.clicked() {
                            edit = Some(Edit::Move(index, index - 1));
                        }
                        if ui.add_enabled(index + 1 < local.len(), egui::Button::new("Down")).clicked() {
                            edit = Some(Edit::Move(index, index + 1));
                        }
                        if !shot.children.is_empty() && ui.button("Open Nested").clicked() {
                            enter = Some(index);
                        }
                        ui.menu_button("Shot", |ui| {
                            ui.set_min_width(240.);
                            let mut draft = self.shot_edit.draft.as_ref()
                                .filter(|d| d.index == index && &d.original == shot)
                                .map_or_else(|| shot.clone(), |d| d.updated.clone());
                            Self::shot_fields(ui, &mut draft, source_last);
                            if draft.children.is_empty() {
                                Self::shot_take_fields(ui, &mut draft, &self.project.actors, frame, source_last);
                            }
                            self.shot_edit.draft = Some(ShotDraft {
                                index, original: shot.clone(), updated: draft.clone(),
                            });
                            if ui.add_enabled(draft != *shot && draft.first <= draft.last && !draft.name.trim().is_empty(),
                                egui::Button::new("Apply Trim / Speed / Take")).clicked() {
                                edit = Some(Edit::Change(index, draft));
                                ui.close_menu();
                            }
                            if ui.button("Go to Source").clicked() {
                                seek = ShotEditMap::from_shots(std::slice::from_ref(shot))
                                    .at(0, self.project.sequence.camera_cuts()).map(|t| t.source);
                                ui.close_menu();
                            }
                            if at_root && ui.button("Export This Shot").clicked() {
                                export = Some((start, last));
                                ui.close_menu();
                            }
                            if !shot.children.is_empty() && ui.add_enabled(can_ungroup(shot), egui::Button::new("Ungroup"))
                                .on_hover_text("Ungroup only if the full child edit is used at 100% speed").clicked() {
                                edit = Some(Edit::Ungroup(index));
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
            if local.is_empty() {
                ui.weak("Add a camera cut or a source range to start the edit.");
                return;
            }
            ui.separator();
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
            let master = self.shot_edit.cursor as u32;
            let cuts = self.project.sequence.camera_cuts();
            if let Some(shot) = ShotEditMap::from_shots(local).at(master, cuts) {
                let name = shot.camera.and_then(|i| self.project.actors.get(i)).map_or("Free View", |actor| actor.name.as_str());
                ui.weak(format!("{name}  |  Edit {master:04}  →  Source {:.2}", shot.subframe));
                let width = ui.available_width();
                let height = (width * 9. / 16.).clamp(64., 260.);
                let (panel, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
                let rect = egui::Rect::from_center_size(panel.center(), egui::vec2(height * 16. / 9., height));
                // Render after leaving the borrowed edit tree. The source
                // transport, key drafts and rig preview are left untouched.
                monitor = Some((rect.intersect(panel), shot, ui.painter().clone()));
            }
        });
        self.shot_edit.open = open;
        if !open {
            self.shot_edit.playing = false;
            self.shot_edit.preview = None;
        }
        if let Some(edit) = edit {
            self.apply_shot_edit(edit);
        } else if let Some(index) = enter {
            self.shot_edit.path.push(index);
            self.shot_edit.select(None, 0);
        } else if leave {
            self.shot_edit.path.pop();
            self.shot_edit.select(None, 0);
        }
        if let Some(frame) = seek {
            self.seek_sequence(frame);
        }
        if let Some((first, last)) = export {
            self.shot_edit.playing = false;
            self.open_shot_export(first, last);
        }
        if open {
            if let Some((rect, shot, painter)) = monitor {
                let scale = ctx.pixels_per_point();
                let size = [
                    (rect.width() * scale).round().max(2.) as u32,
                    (rect.height() * scale).round().max(2.) as u32,
                ];
                let mut preview = self.shot_edit.preview.take();
                let result = self.render_shot_monitor(&mut preview, size, shot);
                self.shot_edit.preview = preview;
                match result {
                    Ok(texture) => {
                        painter.image(
                            texture,
                            rect,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            egui::Color32::WHITE,
                        );
                    }
                    Err(error) => {
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            error.to_string(),
                            egui::FontId::proportional(12.),
                            super::ERROR,
                        );
                    }
                }
            }
        }
    }

    fn shot_fields(ui: &mut egui::Ui, shot: &mut Shot, source_end: u32) {
        let (kind, end) = if shot.children.is_empty() {
            ("Source", source_end)
        } else {
            ("Nested", Shot::edit_len(&shot.children).saturating_sub(1))
        };
        ui.add(egui::TextEdit::singleline(&mut shot.name).char_limit(64));
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::DragValue::new(&mut shot.first)
                    .range(0..=end)
                    .prefix(format!("{kind} in ")),
            );
            ui.add(
                egui::DragValue::new(&mut shot.last)
                    .range(0..=end)
                    .prefix(format!("{kind} out ")),
            );
            ui.add(
                egui::DragValue::new(&mut shot.speed)
                    .range(MIN_SPEED..=MAX_SPEED)
                    .prefix("Speed ")
                    .suffix("%"),
            )
            .on_hover_text("100% keeps source timing. Slower shots are longer.");
        });
    }

    fn shot_take_fields(
        ui: &mut egui::Ui,
        shot: &mut Shot,
        actors: &[crate::project::Actor],
        playhead: u32,
        end: u32,
    ) {
        ui.separator();
        ui.strong("Take");
        egui::ComboBox::from_id_salt("shot-take")
            .selected_text(shot.selected_take().map_or("Original", |t| t.name.as_str()))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut shot.active_take, 0, "Original");
                for (i, t) in shot.takes.iter().enumerate() {
                    ui.selectable_value(&mut shot.active_take, i + 1, &t.name);
                }
            });
        let last_in = end.saturating_sub(shot.last.saturating_sub(shot.first));
        if ui
            .add_enabled(
                shot.takes.len() < MAX_TAKES && shot.first <= shot.last && playhead <= last_in,
                egui::Button::new("Add Alternate From Source Playhead"),
            )
            .on_hover_text("Reuse this placement's trim and timing with a different source range")
            .clicked()
        {
            let mut number = shot.takes.len() + 2;
            while shot
                .takes
                .iter()
                .any(|t| t.name == format!("Take {number}"))
            {
                number += 1;
            }
            shot.takes.push(ShotTake {
                name: format!("Take {number}"),
                offset: playhead as i32 - shot.first as i32,
                camera: None,
            });
            shot.active_take = shot.takes.len();
        }
        let Some(index) = shot.active_take.checked_sub(1) else {
            return;
        };
        let Some(take) = shot.takes.get_mut(index) else {
            return;
        };
        ui.add(egui::TextEdit::singleline(&mut take.name).char_limit(64));
        let mut first = i64::from(shot.first) + i64::from(take.offset);
        if ui
            .add(
                egui::DragValue::new(&mut first)
                    .range(0..=i64::from(last_in))
                    .prefix("Take in "),
            )
            .changed()
        {
            take.offset = first as i32 - shot.first as i32;
        }
        egui::ComboBox::from_id_salt("take-camera")
            .selected_text(
                take.camera
                    .and_then(|i| actors.get(i))
                    .map_or("Source camera cuts", |actor| actor.name.as_str()),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut take.camera, None, "Source camera cuts");
                for (i, actor) in actors.iter().enumerate().filter(|(_, a)| a.is_camera()) {
                    ui.selectable_value(&mut take.camera, Some(i), &actor.name);
                }
            });
        if ui.button("Remove Alternate").clicked() {
            shot.takes.remove(index);
            shot.active_take = 0;
        }
    }

    fn apply_shot_edit(&mut self, edit: Edit) {
        let before = self.history_snapshot();
        let mut shots = self.project.sequence.shots().to_vec();
        let result = mutate_at(&mut shots, &self.shot_edit.path, edit).and_then(|selected| {
            self.project.sequence.set_shots(shots)?;
            Ok(selected)
        });
        match result {
            Ok(selected) => {
                let start = selected
                    .and_then(|index| {
                        ranges(children_at(
                            self.project.sequence.shots(),
                            &self.shot_edit.path,
                        )?)
                        .nth(index)
                        .map(|(start, _)| start)
                    })
                    .unwrap_or(0);
                self.shot_edit.select(selected, start);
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
            let mut edit = ShotEditUi {
                playing: true,
                ..Default::default()
            };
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
        sequence
            .set_shots(vec![
                Shot::source("Later", 40, 41),
                Shot::source("Earlier", 8, 9),
            ])
            .unwrap();
        let end = sequence.shot_edit_end().unwrap();
        for hz in [60, 120] {
            let mut edit = ShotEditUi {
                playing: true,
                ..Default::default()
            };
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

    #[test]
    fn editing_inside_groups_keeps_full_parent_duration_and_explicit_trims() -> anyhow::Result<()> {
        use super::{mutate_at, Edit};
        let mut seq = Sequence::default();
        let a = Shot::source("Wide", 10, 13);
        let b = Shot::source("Close", 20, 23);
        let mut shots = vec![a.clone(), b.clone(), Shot::source("End", 40, 41)];
        mutate_at(
            &mut shots,
            &[],
            Edit::Group {
                first: 0,
                last: 1,
                name: "Nested".into(),
            },
        )?;
        assert_eq!(shots[0].last, 7);
        let mut slow = a.clone();
        slow.speed = 50;
        mutate_at(&mut shots, &[0], Edit::Change(0, slow))?;
        assert_eq!(shots[0].last, 11);
        shots[0].first = 2;
        shots[0].last = 6;
        mutate_at(&mut shots, &[0], Edit::Move(0, 1))?;
        seq.set_shots(shots.clone())?;
        assert_eq!(seq.shot_edit_end(), Some(6));
        assert_eq!(seq.shot_at(0).unwrap().source, 22);
        assert_eq!(seq.shot_at(2).unwrap().source, 10);
        assert!(mutate_at(&mut shots, &[], Edit::Ungroup(0)).is_err());
        shots[0].first = 0;
        shots[0].last = 11;
        mutate_at(&mut shots, &[], Edit::Ungroup(0))?;
        assert_eq!(shots[0], b);
        assert_eq!(shots[1].first, a.first);
        assert_eq!(shots[1].speed, 50);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter for Editor undo/reopen"]
    fn nested_take_trim_and_camera_cut_undo_redo_without_changing_source_keys() -> anyhow::Result<()>
    {
        use super::{Edit, Editor, ShotTake};
        use crate::{
            editor::{commands::Action, tests::offscreen_gpu_preferred},
            project::{Project, SceneActorKind},
            sequence::Pose,
            viewport::Viewport,
        };
        use glam::Vec3;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let first = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Y)?;
        let last = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Z)?;
        project.sequence.set_cut(0, first, &project.actors)?;
        project.sequence.set_cut(22, last, &project.actors)?;
        project
            .sequence
            .key(first, 20, Pose::capture(&project.actors[first]))?;
        project.actors[first].position.x = 3.;
        project
            .sequence
            .key(first, 24, Pose::capture(&project.actors[first]))?;
        let keys = serde_json::to_vec(&project.sequence.tracks)?;
        let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = eframe::egui::Context::default();
        let a = Shot::source("Lead", 1, 4);
        let b = Shot::source("Second", 8, 13);
        app.apply_shot_edit(Edit::Add(a.clone()));
        app.apply_shot_edit(Edit::Add(b));
        app.apply_shot_edit(Edit::Group {
            first: 0,
            last: 1,
            name: "Nested".into(),
        });
        app.shot_edit.path.push(0);
        let mut take = a.clone();
        take.takes.push(ShotTake {
            name: "Wide second try".into(),
            offset: 19,
            camera: Some(last),
        });
        take.active_take = 1;
        take.first = 2;
        take.speed = 50;
        app.apply_shot_edit(Edit::Change(0, take.clone()));
        assert_eq!(app.project.sequence.shot_at(1).unwrap().subframe, 21.5);
        assert_eq!(app.project.sequence.shot_at(1).unwrap().camera, Some(last));
        app.run_command(&ctx, Action::Undo);
        assert_eq!(app.project.sequence.shots()[0].children[0], a);
        app.run_command(&ctx, Action::Redo);
        assert_eq!(app.project.sequence.shots()[0].children[0], take);

        let before = app.history_snapshot();
        assert!(app.project.sequence.move_cut(22, 26));
        app.record_edit("Move Camera Cut", before);
        let cut_at = |app: &Editor| app.project.sequence.cut_at(23);
        assert_eq!(cut_at(&app), Some(first));
        app.run_command(&ctx, Action::Undo);
        assert_eq!(cut_at(&app), Some(last));
        app.run_command(&ctx, Action::Redo);
        assert_eq!(cut_at(&app), Some(first));

        app.shot_edit.path.clear();
        app.apply_shot_edit(Edit::Change(0, {
            let mut nested = app.project.sequence.shots()[0].clone();
            nested.first += 1;
            nested
        }));
        assert!(app.save());
        let reopened = Project::open_existing(&app.project.root)?;
        assert_eq!(reopened.sequence.shots(), app.project.sequence.shots());
        assert_eq!(reopened.sequence.shot_at(0).unwrap().subframe, 21.5);
        assert_eq!(reopened.sequence.shot_at(0).unwrap().camera, Some(last));
        assert_eq!(reopened.sequence.camera_cuts().get(&26), Some(&last));
        assert_eq!(serde_json::to_vec(&reopened.sequence.tracks)?, keys);
        Ok(())
    }
}
