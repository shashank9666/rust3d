use super::*;
use crate::rig::{Playback, Section};

#[path = "mixamo_library.rs"]
mod mixamo_library;
#[path = "retarget_preview.rs"]
mod retarget_preview;

fn slide_section(mut section: Section, delta: i32, last_frame: u32) -> Section {
    let len = section.end - section.start();
    section.playback.start_frame =
        (section.start() as i32).saturating_add(delta).clamp(0, (last_frame + 1).saturating_sub(len) as i32) as u32;
    section.end = section.start() + len;
    section
}

// A numeric drag can emit several edits; mark it only after the first one commits.
fn section_drag(response: &egui::Response) -> Option<(egui::Id, bool)> {
    let id = response.id.with("section-history");
    if response.drag_started() || !response.dragged() {
        response.ctx.data_mut(|d| d.remove::<bool>(id));
    }
    (response.dragged() && response.changed())
        .then(|| (id, response.ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false))))
}

fn edited_sections(
    rig: &crate::rig::Rig,
    sections: &[Section],
    index: usize,
    frame: u32,
    action: crate::editor::commands::Action,
) -> Option<(Vec<Section>, Section)> {
    use crate::editor::commands::Action::*;
    let [left, right] = sections.get(index)?.split_at(frame)?;
    let mut updated = sections.to_vec();
    let selected = match action {
        SeqSplit => { updated.splice(index..=index, [left, right]); right }
        SeqTrimLeft => { updated[index] = right; right }
        SeqTrimRight => { updated[index] = left; left }
        _ => return None,
    };
    rig.valid_sections(&updated).then_some((updated, selected))
}

/// Length of the smoothstep overlap. Only the outgoing end changes, so both
/// clip starts, source trims, playback rates and already-keyed actor poses stay put.
fn transition_range(sections: &[Section], incoming: usize) -> Option<std::ops::RangeInclusive<u32>> {
    let current = *sections.get(incoming)?;
    let prior = incoming.checked_sub(1)?;
    let lower = prior.checked_sub(1).map_or(current.start(), |i| sections[i].end.saturating_add(1).max(current.start()));
    let upper = sections.get(incoming + 1).map_or(current.end - 1, |next| (current.end - 1).min(next.start()));
    (lower <= upper).then(|| (lower - current.start())..=(upper - current.start()))
}

fn set_transition(
    rig: &crate::rig::Rig, sections: &[Section], incoming: usize, frames: u32,
) -> Option<Vec<Section>> {
    if !transition_range(sections, incoming)?.contains(&frames) {
        return None;
    }
    let mut result = sections.to_vec();
    result[incoming - 1].end = result[incoming].start() + frames;
    rig.valid_sections(&result).then_some(result)
}

impl Editor {
    fn select_clips(&mut self, actor: usize, clips: Vec<Section>) {
        self.selected_animation_section = clips.last().copied().map(|s| (actor, s));
        self.selected_animation_group = (clips.len() > 1).then_some((actor, clips));
    }

    fn selected_clips(&self, actor: usize) -> Vec<Section> {
        if self.selected_actor != Some(actor) { return Vec::new(); }
        let sections = &self.project.actors[actor].animation_sections;
        if let Some((_, group)) = self.selected_animation_group.as_ref().filter(|(a, _)| *a == actor) {
            return group.iter().copied().filter(|s| sections.contains(s)).collect();
        }
        self.selected_animation_section
            .filter(|(a, s)| *a == actor && sections.contains(s))
            .map(|(_, s)| vec![s]).unwrap_or_default()
    }

    fn select_clip_row(&mut self, actor: usize, section: Section, extend: bool) {
        let mut clips = if extend { self.selected_clips(actor) } else { Vec::new() };
        if let Some(i) = clips.iter().position(|s| *s == section) { clips.remove(i); }
        else { clips.push(section); }
        self.select_clips(actor, clips);
    }

    fn edit_clip_group(&mut self, actor: usize, shift: Option<i32>) -> bool {
        let selected = self.selected_clips(actor);
        if selected.len() < 2 { return false; }
        let mut destination = Vec::new();
        let mut sections = Vec::new();
        for &section in &self.project.actors[actor].animation_sections {
            if !selected.contains(&section) {
                sections.push(section);
            } else if let Some(delta) = shift {
                let start = i64::from(section.start()) + i64::from(delta);
                let end = i64::from(section.end) + i64::from(delta);
                if start < 0 || end > i64::from(self.project.sequence.duration_frames()) {
                    self.status = (false, "No clips moved: the selection would cross a timeline boundary.".into());
                    return false;
                }
                let mut moved = section;
                moved.playback.start_frame = start as u32;
                moved.end = end as u32;
                sections.push(moved);
                destination.push(moved);
            }
        }
        sections.sort_by_key(|s| s.start());
        let label = if shift.is_some() { "Moved selected clips" } else { "Deleted selected clips" };
        self.apply_skeletal_sections(actor, sections, label, false, Some(destination))
    }

    pub(super) fn edit_selected_animation_section(&mut self, action: crate::editor::commands::Action) {
        let result = (|| {
            let (actor, section) = self.selected_animation_section?;
            if self.selected_actor != Some(actor) {
                return None;
            }
            let item = self.project.actors.get(actor)?;
            let sections = &item.animation_sections;
            if self.selected_clips(actor).len() > 1 { return None; }
            let index = sections.iter().position(|clip| *clip == section)?;
            let rig = self.project.assets.get(item.asset)?.mesh.rig.as_ref()?;
            let (updated, selected) = edited_sections(rig, sections, index, self.transport.frame(), action)?;
            Some((actor, updated, selected))
        })();
        if let Some((actor, updated, selected)) = result {
            let label = if action == crate::editor::commands::Action::SeqSplit {
                "Split animation at playhead"
            } else {
                "Trimmed animation at playhead"
            };
            self.apply_skeletal_sections(actor, updated, label, false, Some(vec![selected]));
        } else {
            self.status = (false, "Select an animation section and place the playhead inside it, away from any blend boundary.".into());
        }
    }

    fn add_library_motion(&mut self, actor: usize, path: &std::path::Path, hips: bool) -> anyhow::Result<Option<usize>> {
        use anyhow::{Context, ensure};
        let target = self.project.actors.get(actor).context("Choose a humanoid actor")?.asset;
        ensure!(self.project.assets[target].mesh.rig.as_ref().is_some_and(|rig| rig.retarget_destination()),
            "Choose a humanoid VRM or GLB actor");
        let meta = mixamo_library::checked_motion_path(path)?;
        let name = path.file_name().context("Missing motion filename")?;
        let content = self.project.root.join("Content");
        let mut existing = None;
        let mut bytes = None;
        for (i, asset) in self.project.assets.iter().enumerate().filter(|(_, a)| std::ffi::OsStr::new(&a.name) == name) {
            if i == target || asset.builtin.is_some() {
                continue;
            }
            let local = content.join(&asset.file);
            if std::fs::metadata(&local).is_ok_and(|m| m.is_file() && m.len() == meta.len()) {
                if bytes.is_none() { bytes = Some(std::fs::read(path)?); }
                if std::fs::read(local).is_ok_and(|copy| Some(&copy) == bytes.as_ref()) {
                    existing = Some(i);
                    break;
                }
            }
        }
        let source = if let Some(i) = existing { i } else {
            let check = crate::import::load(path)?;
            ensure!(check.rig.as_ref().is_some_and(|rig| !rig.retarget_sources().is_empty()),
                "No compatible humanoid takes in this motion file");
            let i = self.project.import(path)?;
            self.meshes.push(self.gpu.upload(&self.project.assets[i].mesh));
            self.dirty = true;
            i
        };
        let takes = self.project.assets[source].mesh.rig.as_ref().map_or(0, |r| r.retarget_sources().len());
        ensure!(takes > 0, "No compatible humanoid takes in this motion file");
        if takes > 1 {
            self.status = (true, format!("Imported {takes} takes from {}. Choose one in Project Motion Library.", name.to_string_lossy()));
            return Ok(Some(source));
        }
        let index = self.project.install_retargeted_clip(target, source, 0, hips)?;
        self.dirty = true;
        self.posed_meshes.retain(|i, _| self.project.actors.get(*i).is_some_and(|a| a.asset != target));
        let installed = &self.project.assets[target].mesh.rig.as_ref().unwrap().clips[index];
        let frame = self.transport.frame();
        let fps = self.project.sequence.fps;
        let length = (installed.duration * fps as f32).ceil().max(1.) as u32;
        // Mixamo seated-pose exports are typically just two identical samples.
        // Hold them for a second so the initial section is easy to edit.
        let length = if length <= 1 { fps } else { length };
        let section = Section {
            playback: Playback { start_frame: frame, repeat: false, ..Playback::new(index) },
            end: frame.saturating_add(length).min(self.project.sequence.duration_frames()),
        };
        ensure!(self.set_skeletal_section(actor, None, Some(section), false),
            "Motion loaded, but the playhead conflicts with existing clips. Open Sequence Clips to trim or delete the old strip, or move the playhead and add the loaded clip.");
        self.status = (true, format!("Added {} at frame {frame}", name.to_string_lossy()));
        Ok(None)
    }

    pub(super) fn animation_motion_library(&mut self, ui: &mut egui::Ui) {
        let tab = ui.id().with("motion-source");
        let mut pack = ui.ctx().data(|d| d.get_temp::<usize>(tab));
        let project = ui.id().with("project-motion-tab");
        let mut in_project = ui.ctx().data(|d| d.get_temp::<bool>(project)).unwrap_or(false);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut in_project, false, "Installed Packs");
            if ui.selectable_value(&mut in_project, true, "Project Takes").clicked() {
                pack = None;
            }
        });

        let destination = self.selected_actor.and_then(|actor| {
            let target = self.project.actors.get(actor)?.asset;
            let rig = self.project.assets.get(target)?.mesh.rig.as_ref()?;
            rig.retarget_destination().then_some((actor, target, rig.hierarchy()))
        });
        let morph_target = self.selected_actor.and_then(|actor| {
            let target = self.project.actors.get(actor)?.asset;
            let rig = self.project.assets.get(target)?.mesh.rig.as_ref()?;
            rig.named_morph_destination().then_some((actor, target, rig.clone()))
        });
        let mut hips = self.chrome.retarget_hip_motion;
        if let Some((_, _, hierarchy)) = &destination {
            let shared = self.project.sequence.skeletons.iter().find(|p| &p.hierarchy == hierarchy);
            if let Some(profile) = shared { hips = profile.hip_motion; }
            let response = ui.add_enabled(shared.is_none(), egui::Checkbox::new(&mut hips, "Include Hip Motion"))
                .on_hover_text("Transfer relative hip translation. Off transfers rotations only.");
            if response.changed() { self.chrome.retarget_hip_motion = hips; }
        } else if !in_project || morph_target.is_none() {
            ui.weak("Select a humanoid VRM or GLB to add body motion.");
        }

        if in_project {
            if let Some((_, target, _)) = &destination {
                retarget_preview::show(ui, &self.project, *target, hips);
            }
            if let Some(i) = pack {
                if let Some(asset) = self.project.assets.get(i) {
                    ui.strong(&asset.name);
                    if ui.small_button("Show all project takes").clicked() { pack = None; }
                } else { pack = None; }
            }
            let morph_id = ui.id().with("animation-named-morphs");
            let mut named_morphs = morph_target.is_some()
                && ui.ctx().data(|d| d.get_temp::<bool>(morph_id)).unwrap_or(destination.is_none());
            if ui.add_enabled(morph_target.is_some(),
                egui::Checkbox::new(&mut named_morphs, "Include Named Blend Shapes"))
                .on_hover_text("Transfer animated weights with exact, unique authored names on both meshes.")
                .changed()
            {
                ui.ctx().data_mut(|d| d.insert_temp(morph_id, named_morphs));
            }
            let search_id = ui.id().with("animation-motion-search");
            let mut search = ui.ctx().data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut search).hint_text("Find a take"));
            ui.ctx().data_mut(|d| d.insert_temp(search_id, search.clone()));
            let search = search.to_lowercase();
            let mut selected = None;
            let mut found = false;
            for (source, asset) in self.project.assets.iter().enumerate() {
                if pack.is_some_and(|i| i != source) ||
                    destination.as_ref().is_some_and(|(_, target, _)| *target == source) ||
                    morph_target.as_ref().is_some_and(|(_, target, _)| *target == source) { continue; }
                let Some(rig) = asset.mesh.rig.as_ref() else { continue; };
                let can_body = !rig.retarget_sources().is_empty()
                    && (asset.file.ends_with(".glb") || asset.file.ends_with(".fbx") || asset.animation_only());
                for (clip, info) in rig.embedded_clips().iter().enumerate() {
                    let morph_actor = morph_target.as_ref().filter(|(_, _, target)| {
                        named_morphs && target.matches_named_morphs(rig, info)
                    }).map(|(actor, _, _)| *actor);
                    if !can_body && morph_actor.is_none() { continue; }
                    let body_actor = destination.as_ref().filter(|_| can_body).map(|(actor, _, _)| *actor);
                    let actor = body_actor.or(morph_actor);
                    let title = format!("{} / {} ({:.1}s)", asset.name, info.name, info.duration);
                    let text = title.to_lowercase();
                    if !search.split_whitespace().all(|word| text.contains(word)) { continue; }
                    found = true;
                    let row = ui.add_enabled(actor.is_some(), egui::Button::new(title).wrap())
                        .on_hover_text("Add this take at the playhead");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-animation-project-take", source, clip)), row.rect));
                    if row.clicked() {
                        if let Some(actor) = actor {
                            selected = Some((actor, source, clip, body_actor.is_some() && hips, morph_actor.is_some()));
                        }
                    }
                }
            }
            if !found { ui.weak("No matching takes. Browse Installed Packs or import a motion file."); }
            if let Some((actor, source, clip, hips, named_morphs)) = selected {
                let result = self.retarget_section(actor, source, clip, hips, named_morphs);
                self.status = match result {
                    Ok(section) if self.set_skeletal_section(actor, None, Some(section), false) =>
                        (true, format!("Added motion at frame {}", section.start())),
                    Ok(_) => (false, "Motion loaded. Open Sequence Clips to trim or delete the conflicting strip, or choose a free frame.".into()),
                    Err(err) => (false, format!("Retargeting failed: {err:#}")),
                };
            }
        } else if let Some(path) = mixamo_library::browse(ui, destination.is_some(), false) {
            if let Some((actor, _, _)) = destination {
                match self.add_library_motion(actor, &path, hips) {
                    Ok(Some(source)) => {
                        pack = Some(source);
                        in_project = true;
                        ui.ctx().data_mut(|d| d.remove::<String>(ui.id().with("animation-motion-search")));
                        ui.ctx().request_repaint();
                    }
                    Ok(None) => {}
                    Err(err) => self.status = (false, format!("Motion library: {err:#}")),
                }
            }
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(tab, pack);
            d.insert_temp(project, in_project);
        });
    }

    /// Body clips are separate from camera cuts and expression keys.
    pub(super) fn animation_sequence_clips(&mut self, ui: &mut egui::Ui) {
        use crate::editor::commands::Action;
        let Some(actor) = self.selected_actor else { ui.weak("Select a rigged character."); return; };
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.clone() else {
            ui.weak("Select a rigged VRM or GLB character.");
            return;
        };
        let sections = item.animation_sections.clone();
        let last = self.project.sequence.last_frame();
        let mut frame = self.transport.frame().min(last);
        ui.strong(&item.name);
        ui.weak("Edit body clips here. Shift-click rows to select several clips.");
        if ui.add(egui::Slider::new(&mut frame, 0..=last).text("Playhead")).changed() {
            self.transport.pause();
            self.seek_sequence(frame);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(if self.transport.playing { "Pause" } else { "Play" }).clicked() {
                self.run_sequence_shortcut(Action::SeqToggle);
            }
            if ui.button("Start").clicked() {
                self.transport.pause();
                self.seek_sequence(0);
            }
        });
        let mut add = None;
        ui.menu_button("Add loaded clip at playhead", |ui| {
            if rig.clips.is_empty() { ui.weak("First load a take from Motion Library."); }
            for (clip, info) in rig.clips.iter().enumerate() {
                if ui.button(&info.name).clicked() {
                    let len = (info.duration * self.project.sequence.fps as f32).ceil().max(1.) as u32;
                    add = Some(Section {
                        playback: Playback { start_frame: frame, repeat: false, ..Playback::new(clip) },
                        end: frame.saturating_add(len).min(last + 1),
                    });
                    ui.close_menu();
                }
            }
        });
        if let Some(section) = add {
            self.set_skeletal_section(actor, None, Some(section), false);
            return;
        }
        if sections.is_empty() {
            ui.weak("No body clips on this actor yet.");
            return;
        }
        if let [only] = sections.as_slice() {
            if only.playback.root_yaw_reference.is_some() {
                ui.weak("Root travel and heading are baked. Retime the Transform keys and clip together.");
            } else if !only.playback.repeat && !only.playback.hips_in_place
                && rig.has_hip_yaw(only.playback.clip)
            {
                let button = ui.button("Bake Root Travel and Heading").on_hover_text(
                    "Move mapped hip position and yaw to editable Transform keys, without applying them in the skin twice. Requires an empty Transform track.",
                );
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(
                    egui::Id::new("test-bake-root-heading"), button.rect,
                ));
                if button.clicked() {
                    let before = self.history_snapshot();
                    match self.project.bake_root_heading(actor) {
                        Ok((section, turn)) => {
                            self.selected_animation_section = Some((actor, section));
                            self.transport.pause();
                            self.dirty = true;
                            self.record_edit("Bake Root Travel and Heading", before);
                            self.status = (true, format!("Baked travel and {turn:.1}° net heading change"));
                        }
                        Err(err) => self.status = (false, err.to_string()),
                    }
                    return;
                }
            }
        }
        if ui.button("Recover Source Travel")
            .on_hover_text("Use the original horizontal travel from already-added library clips, including moving loops. Adds editable keys without replacing an existing Transform track.").clicked()
        {
            let before = self.history_snapshot();
            match self.project.recover_source_travel(actor) {
                Ok((clips, metres)) => {
                    self.transport.pause();
                    self.dirty = true;
                    self.record_edit("Recover Source Travel", before);
                    self.status = (true, format!("Recovered {metres:.2} m of editable travel from {clips} clips"));
                }
                Err(err) => self.status = (false, format!("Source travel not added: {err}")),
            }
            return;
        }
        let mut selected_clips = self.selected_clips(actor);
        let default_selection = sections.iter().rposition(|s| s.start() <= frame && frame < s.end).or(Some(0));
        for (i, section) in sections.iter().enumerate() {
            let info = &rig.clips[section.playback.clip];
            let row = ui.selectable_label(selected_clips.contains(section)
                || (selected_clips.is_empty() && default_selection == Some(i)),
                format!("{}   {}-{}", info.name, section.start(), section.end - 1));
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-sequence-clip-row", i)), row.rect));
            if row.clicked() {
                let extend = ui.input(|i| i.modifiers.shift);
                if extend && selected_clips.is_empty() {
                    if let Some(default) = default_selection.filter(|&default| default != i) {
                        self.select_clips(actor, vec![sections[default]]);
                    }
                }
                self.select_clip_row(actor, *section, extend);
                selected_clips = self.selected_clips(actor);
            }
        }
        if selected_clips.len() > 1 {
            ui.separator();
            ui.strong(format!("{} selected clips", selected_clips.len()));
            let shift_id = ui.id().with(("clip-group-shift", actor));
            let mut shift: i32 = ui.ctx().data(|d| d.get_temp(shift_id).unwrap_or(1));
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::DragValue::new(&mut shift).range(-(last as i32)..=last as i32).prefix("Frames "));
                let move_group = ui.add_enabled(shift != 0, egui::Button::new("Move Selected"));
                let delete_group = ui.button("Delete Selected");
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("test-clip-group-move"), move_group.rect);
                    d.insert_temp(egui::Id::new("test-clip-group-delete"), delete_group.rect);
                });
                if move_group.clicked() { self.edit_clip_group(actor, Some(shift)); }
                if delete_group.clicked() { self.edit_clip_group(actor, None); }
            });
            ui.ctx().data_mut(|d| d.insert_temp(shift_id, shift));
            return;
        }
        let selected = selected_clips.last().and_then(|s| sections.iter().position(|c| c == s))
            .or(default_selection);
        let Some(i) = selected else { return; };
        let section = sections[i];
        if selected_clips.is_empty() {
            self.select_clips(actor, vec![section]);
        }
        ui.separator();
        ui.strong("Selected clip");
        if ui.button("Go to clip start").clicked() {
            self.transport.pause();
            self.seek_sequence(section.start());
        }
        ui.horizontal_wrapped(|ui| {
            let travel = ui.button("Walk Forward")
                .on_hover_text("Create a new straight Transform path for this in-place walk. Uses the avatar’s facing and measured foot speed.");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-walk-forward"), travel.rect));
            if travel.clicked() { self.create_walk_forward(actor, i); }
            if ui.button("Fit Walk to Path")
                .on_hover_text("Match an in-place walk to the actor’s existing straight, level Transform keys.").clicked()
            {
                let world = |t| self.project.actors[actor].authored_transform(self.project.sequence.sample_subframe(actor, t), None);
                match rig.fit_walk(section, self.project.sequence.fps, world) {
                    Ok(fit) => {
                        let mut changed = section;
                        changed.playback.walk = Some(fit);
                        if self.set_skeletal_section(actor, Some(i), Some(changed), false) {
                            self.selected_animation_section = Some((actor, changed));
                        }
                    }
                    Err(err) => self.status = (false, format!("Walk not fitted: {err}")),
                }
            }
        });
        if self.project.actors[actor].animation_sections.get(i) != Some(&section) { return; }
        let mut edited = section;
        let mut start = section.start();
        let mut last_frame = section.end - 1;
        let start_change = ui.add(egui::DragValue::new(&mut start).range(0..=last_frame).prefix("Start "));
        let end_change = ui.add(egui::DragValue::new(&mut last_frame).range(start..=last).prefix("Last "));
        let rate = ui.add(egui::DragValue::new(&mut edited.playback.speed).range(0.05..=4.).speed(0.02).prefix("Speed "));
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-clip-panel-speed"), rate.rect));
        let repeat = ui.checkbox(&mut edited.playback.repeat, "Loop clip");
        let gesture = [&start_change,&end_change,&rate].into_iter().find_map(section_drag);
        if start_change.changed() || end_change.changed() || rate.changed() || repeat.changed() {
            edited.playback.phase_frames = if start >= section.start() {
                edited.playback.phase_frames.saturating_add(start - section.start())
            } else {
                edited.playback.phase_frames.saturating_sub(section.start() - start)
            };
            edited.playback.start_frame = start;
            edited.end = last_frame + 1;
            if self.set_skeletal_section(actor, Some(i), Some(edited), gesture.is_some_and(|(_, merge)| merge)) {
                if let Some((id,_)) = gesture { ui.ctx().data_mut(|d| d.insert_temp(id, true)); }
                self.selected_animation_section = Some((actor, edited));
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                ("Split", Action::SeqSplit), ("Trim left", Action::SeqTrimLeft), ("Trim right", Action::SeqTrimRight)
            ] {
                let possible = edited_sections(&rig, &sections, i, frame, action).is_some();
                let button = ui.add_enabled(possible, egui::Button::new(label)).on_hover_text("Edit at the playhead");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-sequence-clip-edit", label)), button.rect));
                if button.clicked() {
                    self.selected_animation_section = Some((actor, section));
                    self.edit_selected_animation_section(action);
                }
            }
            let delete = ui.button("Delete clip").on_hover_text("Remove this strip, not its source. Ctrl+Z to undo.");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-sequence-clip-edit", "Delete clip")), delete.rect));
            if delete.clicked() {
                self.set_skeletal_section(actor, Some(i), None, false);
            }
        });
    }

    fn create_walk_forward(&mut self, actor: usize, section: usize) {
        let before = self.history_snapshot();
        match self.project.add_straight_walk_travel(actor, section) {
            Ok(metres) => {
                let clip = self.project.actors[actor].animation_sections[section];
                self.selected_animation_section = Some((actor, clip));
                self.transport.pause();
                self.dirty = true;
                self.record_edit("Walk Forward", before);
                self.status = (true, format!("Added {metres:.2} m of editable Transform travel"));
            }
            Err(err) => self.status = (false, format!("Walk travel not added: {err}")),
        }
    }

    fn retarget_section(&mut self, actor: usize, source: usize, clip: usize, hips: bool, named_morphs: bool) -> anyhow::Result<Section> {
        let target = self.project.actors[actor].asset;
        let index = self.project.install_retargeted_clip_with_named_morphs(target, source, clip, hips, named_morphs)?;
        self.dirty = true;
        self.posed_meshes.retain(|i, _| self.project.actors.get(*i).is_some_and(|a| a.asset != target));
        let installed = self.project.assets[target].mesh.rig.as_ref().unwrap();
        let frame = self.transport.frame();
        let length = (installed.clips[index].duration * self.project.sequence.fps as f32).ceil().max(1.) as u32;
        Ok(Section {
            playback: Playback { start_frame: frame, repeat: false, ..Playback::new(index) },
            end: frame.saturating_add(length).min(self.project.sequence.duration_frames()),
        })
    }

    fn set_skeletal_section(&mut self, actor: usize, edit: Option<usize>, value: Option<Section>, merge: bool) -> bool {
        let item = &self.project.actors[actor];
        let mut sections = item.animation_sections.clone();
        if let Some(index) = edit {
            if index >= sections.len() {
                self.status = (false, "Clip not changed: the edited section no longer exists.".into());
                return false;
            }
            sections.remove(index);
        }
        if let Some(section) = value {
            sections.push(section);
        }
        sections.sort_by_key(|s| s.start());
        let selected = (edit.is_none() || edit.is_some_and(|i| {
            self.selected_animation_section == Some((actor, item.animation_sections[i]))
        })).then(|| value.into_iter().collect());
        self.apply_skeletal_sections(actor, sections, "Updated skeletal animation track", merge, selected)
    }

    fn apply_skeletal_sections(
        &mut self, actor: usize, sections: Vec<Section>, status: &str, merge: bool,
        selected: Option<Vec<Section>>,
    ) -> bool {
        let item = &self.project.actors[actor];
        if sections == item.animation_sections { return false; }
        let valid = self.project.assets[item.asset].mesh.rig.as_ref().is_some_and(|rig| rig.valid_sections(&sections))
            && sections.iter().all(|s| s.end <= self.project.sequence.duration_frames());
        if !valid {
            self.status = (false, "Clips not changed: use distinct starts, increasing ends and at most two overlapping clips.".into());
            return false;
        }
        let Some(before) = self.history_snapshot() else {
            self.status = (false, "Clip edit not applied: this scene exceeds the undo history limit.".into());
            return false;
        };
        let prior_selection = self.selected_animation_section;
        let prior_group = self.selected_animation_group.clone();
        let selected = selected.unwrap_or_else(|| self.selected_clips(actor));
        let selected = selected.into_iter().filter(|s| sections.contains(s)).collect();
        let prior = std::mem::replace(&mut self.project.actors[actor].animation_sections, sections);
        self.select_clips(actor, selected);
        let Some(after) = self.history_snapshot() else {
            self.project.actors[actor].animation_sections = prior;
            self.selected_animation_section = prior_selection;
            self.selected_animation_group = prior_group;
            self.status = (false, "Clip edit not applied: the revised scene exceeds the undo history limit.".into());
            return false;
        };
        self.transport.pause();
        self.dirty = true;
        self.status = (true, status.into());
        self.record_animation_section_edit(before, after, merge)
    }

    pub(super) fn skeletal_row(
        &mut self,
        ui: &mut egui::Ui,
        time: Rect,
        x: impl Fn(u32) -> f32,
        actor: usize,
    ) {
        let item = &self.project.actors[actor];
        let rig = self.project.assets[item.asset]
            .mesh
            .rig
            .as_ref()
            .unwrap()
            .clone();
        let sections = item.animation_sections.clone();
        let frame = self.transport.frame();
        let last_frame = self.project.sequence.last_frame();
        let rate = self.project.sequence.fps;
        let (row, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.), Sense::hover());
        let left = Rect::from_min_max(row.min, Pos2::new(time.left(), row.bottom()));
        let right = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
        ui.painter().rect_filled(
            left,
            0.,
            if self.selected_actor == Some(actor) {
                C::from_rgb(18, 66, 111)
            } else {
                TOOL
            },
        );
        ui.painter().rect_filled(right, 0., BG);

        let mut add = None;
        let mut retarget = None;
        let mut mixamo = None;
        let mut smooth_motion = false;
        let picker = ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left.shrink2(egui::vec2(3., 2.)))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| {
                ui.menu_button("+", |ui| {
                    if self.project.sequence.tracks.get(&actor).is_some_and(|k| k.len() > 1) {
                        let smooth = ui.button("Smooth Actor Motion").on_hover_text(
                            "Smooth position and rotation between existing transform keys. Keeps Hold keys and animation clip timing.",
                        );
                        if smooth.clicked() {
                            smooth_motion = true;
                            ui.close_menu();
                        }
                        ui.separator();
                    }
                    ui.strong("Add Animation at Playhead");
                    for (clip, info) in rig.clips.iter().enumerate() {
                        let entry = ui.button(&info.name);
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(egui::Id::new(("test-clip-picker", clip)), entry.rect)
                        });
                        if entry.clicked() {
                            let mut playback = Playback::new(clip);
                            playback.start_frame = frame;
                            let length = (info.duration * rate as f32).ceil().max(1.) as u32;
                            add = Some(Section {
                                playback,
                                end: frame.saturating_add(length).min(last_frame + 1),
                            });
                            ui.close_menu();
                        }
                    }
                    if rig.retarget_destination() || rig.named_morph_destination() {
                        ui.separator();
                        if rig.retarget_destination() {
                            ui.menu_button("Local Motion Library", |ui| {
                                let hierarchy = rig.hierarchy();
                                let shared = self.project.sequence.skeletons.iter().find(|s| s.hierarchy == hierarchy);
                                let mut hips = shared.map_or(self.chrome.retarget_hip_motion, |s| s.hip_motion);
                                ui.add_enabled(shared.is_none(), egui::Checkbox::new(&mut hips, "Include Hip Motion"));
                                if shared.is_none() { self.chrome.retarget_hip_motion = hips; }
                                if let Some(path) = mixamo_library::menu(ui) {
                                    mixamo = Some((path, hips));
                                    ui.close_menu();
                                }
                            });
                        }
                        let submenu = ui.menu_button("Project Motion Library", |ui| {
                            let hierarchy = rig.hierarchy();
                            let shared = self.project.sequence.skeletons.iter().find(|s| s.hierarchy == hierarchy);
                            let mut include_hips = shared.map_or(self.chrome.retarget_hip_motion, |s| s.hip_motion);
                            let body_destination = rig.retarget_destination();
                            if !body_destination { include_hips = false; }
                            let hip_motion = ui.add_enabled(body_destination && shared.is_none(), egui::Checkbox::new(&mut include_hips, "Include Hip Motion"))
                                .on_hover_text("Also transfer mapped hips translation. Actor transforms and scale stay unchanged.");
                            if let Some(profile) = shared {
                                ui.weak(format!("Set by {} in the Transform Curve Editor", profile.name));
                            } else if body_destination {
                                self.chrome.retarget_hip_motion = include_hips;
                            }
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| d.insert_temp(
                                egui::Id::new("test-retarget-hip-motion"), hip_motion.rect));
                            #[cfg(not(test))]
                            let _ = hip_motion;
                            ui.weak("Hip motion off: body rotations only (in place).");
                            let morph_id = ui.id().with("retarget-named-morphs");
                            let mut named_morphs = rig.named_morph_destination()
                                && ui.ctx().data(|d| d.get_temp::<bool>(morph_id)).unwrap_or(!body_destination);
                            let morph_toggle = ui.add_enabled(rig.named_morph_destination(),
                                egui::Checkbox::new(&mut named_morphs, "Include Named Blend Shapes"))
                                .on_hover_text("Transfer animated weights with exact, unique authored names on both meshes.");
                            if morph_toggle.changed() {
                                ui.ctx().data_mut(|d| d.insert_temp(morph_id, named_morphs));
                            }
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| d.insert_temp(
                                egui::Id::new("test-retarget-named-morphs"), morph_toggle.rect));
                            let search_id = ui.id().with("project-motion-search");
                            let mut search = ui.ctx().data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
                            ui.add(egui::TextEdit::singleline(&mut search).hint_text("Find motion or source").desired_width(210.));
                            ui.ctx().data_mut(|d| d.insert_temp(search_id, search.clone()));
                            let search = search.to_lowercase();
                            let mut found = false;
                            egui::ScrollArea::vertical().max_height(330.).show(ui, |ui| {
                            for (source, asset) in self.project.assets.iter().enumerate() {
                                if source == item.asset { continue; }
                                let Some(source_rig) = asset.mesh.rig.as_ref() else { continue; };
                                let can_body = body_destination && !source_rig.retarget_sources().is_empty()
                                    && (asset.file.ends_with(".glb") || asset.file.ends_with(".fbx") || asset.animation_only());
                                for (clip, info) in source_rig.embedded_clips().iter().enumerate() {
                                    let can_morph = named_morphs && rig.matches_named_morphs(source_rig, info);
                                    if !can_body && !can_morph { continue; }
                                    let title = format!("{} / {}  ({:.1}s)", asset.name, info.name, info.duration);
                                    let terms = title.to_lowercase();
                                    if !search.split_whitespace().all(|word| terms.contains(word)) { continue; }
                                    found = true;
                                    let row = ui.button(title);
                                    #[cfg(test)]
                                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-retarget-source", source, clip)), row.rect));
                                    if row.clicked() {
                                        retarget = Some((source, clip, can_body && include_hips, can_morph));
                                        ui.close_menu();
                                    }
                                }
                            }
                            });
                            if !found {
                                ui.weak(if search.trim().is_empty() { "Import a BVH, VRMA, or animated humanoid GLB first." }
                                    else { "No motions match this search." });
                            }
                        });
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(
                            egui::Id::new("test-retarget-menu"), submenu.response.rect));
                        #[cfg(not(test))]
                        let _ = submenu;
                    }
                })
                .response
                .on_hover_text("Add a skeletal animation at the playhead")
            },
        );
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-clip-add"), picker.inner.rect));
        let label =
            Rect::from_min_max(left.min, Pos2::new(picker.inner.rect.left(), left.bottom()));
        ui.painter()
            .with_clip_rect(label.intersect(ui.clip_rect()))
            .text(
                label.left_center() + egui::vec2(7., 0.),
                egui::Align2::LEFT_CENTER,
                format!("{}  /  Animation", truncate(&item.name, 16)),
                egui::FontId::proportional(11.),
                TEXT,
            );
        if ui
            .interact(label, ui.id().with("animation-binding"), Sense::click())
            .clicked()
        {
            self.select_actor(actor);
        }
        let end_x = |end| x(end).min(right.right());
        let px_per_frame = ((x(last_frame) - x(0)) / last_frame as f32).max(0.001);
        let mut edit = None;
        let mut edit_drag = None;
        let mut seek = None;
        let mut split = None;
        let mut transition = None;
        let mut bake_hips = None;
        let mut select = None;
        for (i, section) in sections.iter().copied().enumerate() {
            let clip = &rig.clips[section.playback.clip];
            let top = row.top() + 2. + (i % 2) as f32 * 18.;
            let rect = |s: Section| {
                Rect::from_min_max(
                    Pos2::new(x(s.start()), top),
                    Pos2::new(end_x(s.end).max(x(s.start()) + 1.), top + 17.),
                )
                .intersect(right)
            };
            let id = ui.id().with(("animation-section", i));
            let hit = ui
                .interact(rect(section), id, Sense::click_and_drag())
                .on_hover_text(format!(
                    "{}  [{} – {})\nDrag to move. Right-click to trim or change playback.",
                    clip.name,
                    section.start(),
                    section.end
                ));
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("test-clip-body", i)), hit.rect));
            if hit.clicked() {
                seek = Some(section.start());
                select = Some(section);
            }
            if hit.secondary_clicked() || hit.drag_started_by(egui::PointerButton::Primary) {
                select = Some(section);
            }
            if hit.drag_started_by(egui::PointerButton::Primary) {
                if let Some(origin) = ui.input(|input| input.pointer.press_origin()) {
                    ui.ctx().data_mut(|d| d.insert_temp(id, origin.x));
                    self.transport.playing = false;
                }
            }
            let mut drawn = section;
            if hit.dragged_by(egui::PointerButton::Primary)
                || hit.drag_stopped_by(egui::PointerButton::Primary)
            {
                let origin = ui.ctx().data(|d| d.get_temp::<f32>(id));
                if let (Some(origin), Some(pointer)) =
                    (origin, ui.input(|i| i.pointer.interact_pos()))
                {
                    drawn = slide_section(
                        section,
                        ((pointer.x - origin) / px_per_frame).round() as i32,
                        last_frame,
                    );
                    if hit.drag_stopped_by(egui::PointerButton::Primary) && drawn != section {
                        edit = Some((i, Some(drawn)));
                    }
                }
                if hit.drag_stopped() {
                    ui.ctx().data_mut(|d| d.remove::<f32>(id));
                }
            }
            hit.context_menu(|ui| {
                ui.strong(&clip.name);
                let mut change = section;
                let candidate = edited_sections(&rig, &sections, i, frame, crate::editor::commands::Action::SeqSplit);
                let cut = ui
                    .add_enabled(candidate.is_some(), egui::Button::new("Split at Playhead"))
                    .on_disabled_hover_text("Place the playhead inside this section, away from a blend. Tracks support up to 64 sections.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-clip-split"), cut.rect));
                if cut.clicked() {
                    split = candidate;
                    ui.close_menu();
                }
                let start = ui.add(
                    egui::DragValue::new(&mut change.playback.start_frame)
                        .range(0..=last_frame)
                        .prefix("Start "),
                );
                let end = ui.add(
                    egui::DragValue::new(&mut change.end)
                        .range(1..=last_frame + 1)
                        .prefix("End (exclusive) "),
                );
                let speed = ui.add(
                    egui::DragValue::new(&mut change.playback.speed)
                        .range(0.05..=4.)
                        .speed(0.02)
                        .prefix("Speed ")
                        .suffix("×"),
                );
                let mut drag = [start, end, speed].iter().find_map(section_drag);
                ui.checkbox(&mut change.playback.repeat, "Loop inside section");
                if crate::pose_ik::Foot::ALL.into_iter().all(|foot| rig.supports_foot(foot)) {
                    if ui.button("Fit Walk to Path")
                        .on_hover_text("Match an in-place walk to a straight, level transform track. Refit after editing the path or timing.")
                        .clicked()
                    {
                        let world = |t| self.project.actors[actor].authored_transform(self.project.sequence.sample_subframe(actor, t), None);
                        match rig.fit_walk(change, rate, world) {
                            Ok(fit) => {
                                change.playback.walk = Some(fit);
                                ui.close_menu();
                            }
                            Err(error) => self.status = (false, format!("Walk not fitted: {error}")),
                        }
                    }
                    if let Some(fit) = change.playback.walk {
                        ui.weak(format!("Stride {:.2}× · Cadence {:.2}×", fit.stride, fit.cadence));
                        if ui.button("Clear Walk Fit").clicked() {
                            change.playback.walk = None;
                            ui.close_menu();
                        }
                    }
                }
                if section.playback.root_yaw_reference.is_some() || section.playback.hips_in_place {
                    ui.weak("Root motion is on the Transform track. Retime both tracks together.");
                } else if rig.has_hip_translation(section.playback.clip)
                    && ui.button("Bake Hip Motion to Transform").on_hover_text(
                        "Convert a single non-looping section to an in-place pose plus editable actor travel. Requires an empty Transform track.",
                    ).clicked()
                {
                    bake_hips = Some(i);
                    ui.close_menu();
                }
                if let Some(range) = transition_range(&sections, i) {
                    ui.separator();
                    ui.strong("Transition from Previous");
                    let mut frames = sections[i - 1].end.saturating_sub(section.start());
                    let duration = ui.add(egui::DragValue::new(&mut frames).range(range.clone()).clamp_existing_to_range(false).suffix(" frames"));
                    let gesture = section_drag(&duration);
                    if duration.changed() {
                        if let Some(updated) = set_transition(&rig, &sections, i, frames) {
                            transition = Some((updated, gesture));
                        }
                    }
                    ui.horizontal(|ui| {
                        for (label, value) in [("Cut", 0), ("6 frames", 6), ("12 frames", 12)] {
                            let choice = ui.add_enabled(range.contains(&value), egui::Button::new(label));
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-clip-transition", value)), choice.rect));
                            if choice.clicked() {
                                if let Some(updated) = set_transition(&rig, &sections, i, value) {
                                    transition = Some((updated, None));
                                    ui.close_menu();
                                }
                            }
                        }
                    });
                    ui.weak("Moves only the previous clip’s end. Source timing stays unchanged.");
                }
                let duration = clip.duration;
                if duration >= 2. * crate::rig::MIN_SOURCE_WINDOW {
                    let current_out = change.playback.source_out.unwrap_or(duration);
                    let gap = 1.25 * crate::rig::MIN_SOURCE_WINDOW;
                    ui.separator();
                    ui.strong("Source Trim");
                    ui.weak("Changes the sampled motion, not the section's timeline position.");
                    let trim_in = ui.add(egui::DragValue::new(&mut change.playback.source_in)
                        .range(0. ..=(current_out - gap).max(0.))
                        .speed(0.01).fixed_decimals(3).prefix("Source In ").suffix(" s"));
                    let mut end = change.playback.source_out.unwrap_or(duration);
                    let trim_out = ui.add(egui::DragValue::new(&mut end)
                        .range((change.playback.source_in + gap).min(duration)..=duration)
                        .speed(0.01).fixed_decimals(3).prefix("Source Out ").suffix(" s"));
                    if trim_out.changed() {
                        change.playback.source_out = (end < duration).then_some(end);
                    }
                    drag = drag.or([trim_in, trim_out].iter().find_map(section_drag));
                    if let Some(source) = (frame < section.end)
                        .then(|| rig.source_time(section.playback, frame, rate)).flatten() {
                        let set_in = ui.add_enabled(source < current_out - gap,
                            egui::Button::new("Set Source In from Playhead"));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-clip-source-in"), set_in.rect));
                        if set_in.clicked() {
                            change.playback.source_in = source;
                            ui.close_menu();
                        }
                        let set_out = ui.add_enabled(source > change.playback.source_in + gap,
                            egui::Button::new("Set Source Out from Playhead"));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-clip-source-out"), set_out.rect));
                        if set_out.clicked() {
                            change.playback.source_out = (source < duration).then_some(source);
                            ui.close_menu();
                        }
                    }
                    if ui.button("Use Full Source Clip").clicked() {
                        change.playback.source_in = 0.;
                        change.playback.source_out = None;
                    }
                }
                if frame > section.start() && ui.button("Set end to playhead").clicked() {
                    change.end = frame;
                    ui.close_menu();
                }
                if change != section {
                    edit = Some((i, Some(change)));
                    edit_drag = drag;
                }
                if ui.button("Remove Section").clicked() {
                    edit = Some((i, None));
                    ui.close_menu();
                }
            });
            let display = rect(drawn);
            let fill = if self.selected_actor == Some(actor)
                && (self.selected_animation_section == Some((actor, section))
                    || self.selected_animation_group.as_ref()
                        .is_some_and(|(a, clips)| *a == actor && clips.contains(&section)))
            {
                C::from_rgb(32, 107, 174)
            } else if frame >= section.start() && frame < section.end {
                C::from_rgb(43, 117, 150)
            } else {
                C::from_rgb(46, 84, 106)
            };
            ui.painter().rect_filled(display, 2., fill);
            ui.painter()
                .with_clip_rect(display.intersect(ui.clip_rect()))
                .text(
                    display.left_center() + egui::vec2(4., 0.),
                    egui::Align2::LEFT_CENTER,
                    &clip.name,
                    egui::FontId::proportional(10.),
                    TEXT,
                );
        }
        for pair in sections.windows(2) {
            if pair[1].start() < pair[0].end {
                let l = x(pair[1].start());
                let r = end_x(pair[0].end);
                ui.painter().with_clip_rect(right).line_segment(
                    [
                        Pos2::new(l, row.bottom() - 2.),
                        Pos2::new(r, row.bottom() - 2.),
                    ],
                    Stroke::new(2_f32, C::from_rgb(224, 176, 82)),
                );
            }
        }
        ui.painter().with_clip_rect(right).line_segment(
            [
                Pos2::new(x(frame), row.top()),
                Pos2::new(x(frame), row.bottom()),
            ],
            Stroke::new(1_f32, C::from_rgb(214, 59, 53)),
        );
        drop(rig);
        if let Some(section) = select {
            self.select_actor(actor);
            self.select_clips(actor, vec![section]);
        }
        if let Some((path, hips)) = mixamo {
            if let Err(err) = self.add_library_motion(actor, &path, hips) {
                self.status = (false, format!("Motion library: {err:#}"));
            }
        }
        if let Some((source, clip, hip_motion, named_morphs)) = retarget {
            match self.retarget_section(actor, source, clip, hip_motion, named_morphs) {
                Ok(section) => add = Some(section),
                Err(err) => self.status = (false, format!("Retargeting failed: {err:#}")),
            }
        }
        if let Some(section) = add {
            self.set_skeletal_section(actor, None, Some(section), false);
        }
        if smooth_motion {
            let before = self.history_snapshot();
            if self.project.sequence.smooth_actor_motion(actor) {
                self.transport.pause();
                self.dirty = true;
                self.record_edit("Smooth Actor Motion", before);
                self.status = (true, "Smoothed actor position and rotation; clip timing unchanged".into());
            }
        }
        if let Some(i) = bake_hips {
            let before = self.history_snapshot();
            match self.project.bake_hip_motion(actor, i) {
                Ok(section) => {
                    self.selected_animation_section = Some((actor, section));
                    self.transport.pause();
                    self.dirty = true;
                    self.status = (true, "Baked hip motion to Transform keys".into());
                    self.record_edit("Bake Hip Motion", before);
                }
                Err(err) => self.status = (false, err.to_string()),
            }
        } else if let Some((updated, selected)) = split {
            self.apply_skeletal_sections(actor, updated, "Split animation at playhead", false, Some(vec![selected]));
        } else if let Some((updated, gesture)) = transition {
            if self.apply_skeletal_sections(actor, updated, "Updated clip transition", gesture.is_some_and(|(_, merge)| merge), None) {
                if let Some((id, _)) = gesture {
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            }
        } else if let Some((i, section)) = edit {
            if self.set_skeletal_section(actor, Some(i), section, edit_drag.is_some_and(|(_, merge)| merge)) {
                if let Some((id, _)) = edit_drag {
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            }
        }
        if let Some(at) = seek {
            self.select_actor(actor);
            self.seek_sequence(at);
        }
    }
}

#[test]
#[ignore = "native GPU and R3D_MIXAMO_TEST_VRM required"]
fn mixamo_shelf_applies_real_walk_and_reopens_without_the_shelf() -> anyhow::Result<()> {
    use anyhow::Context;
    let vrm = PathBuf::from(std::env::var_os("R3D_MIXAMO_TEST_VRM").context("VRM fixture")?);
    let path = PathBuf::from(std::env::var_os("R3D_MIXAMO_TEST_WALK").context("Mixamo walk fixture")?);
    let folder = tempfile::tempdir()?;
    // Give the fixture its own local shelf so the test can remove the source
    // after saving without changing the user's real library.
    let shelf = tempfile::tempdir()?;
    let motion = shelf.path().join("Walking.glb");
    std::fs::copy(path, &motion)?;
    let gpu = super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let mut project = Project::open(folder.path())?;
    let target = project.import(&vrm)?;
    let actor = project.place(target)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.add_library_motion(actor, &motion, false)?;
    let sections = &app.project.actors[actor].animation_sections;
    let end = sections[0].end;
    assert!(end >= 12, "real walk should span several timeline frames");
    let rig = app.project.assets[target].mesh.rig.as_ref().context("imported VRM rig")?;
    assert_eq!(rig.clips[sections[0].playback.clip].name, "Mixamo: Walking");
    let before = rig.skin_sample(rig.sample(None, sections, 0., 24)).context("first pose")?;
    let after = rig.skin_sample(rig.sample(None, sections, (end / 3) as f32, 24)).context("later pose")?;
    let moving = before.iter().zip(&after).filter(|(a,b)| {
        glam::Vec3::from(a.position).distance(glam::Vec3::from(b.position)) > 0.006
    }).count();
    assert!(moving > 150, "walk must move the avatar mesh, got {moving} vertices");
    app.transport.seek(end + 3);
    app.add_library_motion(actor, &motion, false)?;
    assert_eq!(app.project.assets.len(), 2, "the same source should be reused");
    assert!(app.save());
    shelf.close()?;
    let reopened = Project::open_existing(folder.path())?;
    let again = &reopened.actors[actor].animation_sections;
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].playback.clip, again[1].playback.clip);
    let rig = reopened.assets[target].mesh.rig.as_ref().unwrap();
    let reopened_vertices = rig.skin_sample(rig.sample(None, again, (end / 3) as f32, 24)).unwrap();
    assert!(after.iter().zip(reopened_vertices).all(|(a,b)| {
        glam::Vec3::from(a.position).distance(glam::Vec3::from(b.position)) < 0.00001
    }));
    Ok(())
}

#[test]
fn transition_range_keeps_order_and_prevents_triple_blends() {
    let section = |start, end| Section {
        playback: Playback { start_frame: start, ..Playback::new(0) }, end,
    };
    let tracks = [section(0, 14), section(10, 23), section(19, 30), section(25, 41)];
    assert_eq!(transition_range(&tracks, 0), None);
    assert_eq!(transition_range(&tracks, 1), Some(0..=9));
    assert_eq!(transition_range(&tracks, 2), Some(0..=6));
    let lanes = [section(0, 10), section(5, 17), section(10, 23)];
    assert_eq!(transition_range(&lanes, 2), Some(1..=12));
}

#[test]
#[ignore = "native wgpu; drives the Sequence Clips panel and editor history"]
fn clip_panel_speed_gesture_and_group_edits_each_undo_in_one_step() -> anyhow::Result<()> {
    use crate::editor::commands::Action;
    let state = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Clip History")?;
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    assert!(app.import_file(source, false));
    app.place_selected();
    let actor = app.selected_actor.unwrap();
    let clip = |start_frame, end| Section {
        playback: Playback { start_frame, repeat: false, ..Playback::new(0) }, end,
    };
    let original = vec![clip(0, 20), clip(30, 50), clip(60, 80)];
    app.project.actors[actor].animation_sections = original.clone();
    app.select_clips(actor, vec![original[0]]);
    let ctx = egui::Context::default();
    let draw = |app: &mut Editor, modifiers, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 700.))),
            events, modifiers, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.animation_sequence_clips(ui));
        });
    };
    let rect = |id| ctx.data(|d| d.get_temp::<Rect>(id)).expect("clip panel widget");
    let click = |app: &mut Editor, id, modifiers| {
        let pos = rect(id).center();
        for pressed in [true, false] {
            draw(app, modifiers, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers,
            }]);
        }
        draw(app, egui::Modifiers::NONE, vec![]);
    };
    for _ in 0..2 { draw(&mut app, egui::Modifiers::NONE, vec![]); }
    let pos = rect(egui::Id::new("test-clip-panel-speed")).center();
    let none = egui::Modifiers::NONE;
    draw(&mut app, none, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed: true, modifiers: none,
    }]);
    for x in [12., 22., 32.] {
        draw(&mut app, none, vec![egui::Event::PointerMoved(pos + egui::vec2(x, 0.))]);
    }
    draw(&mut app, none, vec![egui::Event::PointerButton {
        pos: pos + egui::vec2(32., 0.), button: egui::PointerButton::Primary,
        pressed: false, modifiers: none,
    }]);
    let faster = app.project.actors[actor].animation_sections.clone();
    assert!(faster[0].playback.speed > 1.);
    app.run_command(&ctx, Action::Undo);
    assert_eq!(app.project.actors[actor].animation_sections, original, "one undo restores the whole drag");
    app.run_command(&ctx, Action::Redo);
    assert_eq!(app.project.actors[actor].animation_sections, faster);
    draw(&mut app, none, vec![]);
    click(&mut app, egui::Id::new(("test-sequence-clip-row", 2_usize)), egui::Modifiers::SHIFT);
    assert_eq!(app.selected_clips(actor), vec![faster[0], faster[2]]);
    click(&mut app, egui::Id::new("test-clip-group-move"), none);
    let moved = app.project.actors[actor].animation_sections.clone();
    assert_eq!(moved.iter().map(|s| s.start()).collect::<Vec<_>>(), [1, 30, 61]);
    assert_eq!(moved[1], faster[1]);
    app.run_command(&ctx, Action::Undo);
    assert_eq!(app.project.actors[actor].animation_sections, faster);
    assert_eq!(app.selected_clips(actor), vec![faster[0], faster[2]]);
    app.run_command(&ctx, Action::Redo);
    assert_eq!(app.selected_clips(actor), vec![moved[0], moved[2]]);
    draw(&mut app, none, vec![]);
    assert!(!app.edit_clip_group(actor, Some(-2)));
    assert_eq!(app.project.actors[actor].animation_sections, moved);
    click(&mut app, egui::Id::new("test-clip-group-delete"), none);
    assert_eq!(app.project.actors[actor].animation_sections, [moved[1]]);
    app.run_command(&ctx, Action::Undo);
    assert_eq!(app.project.actors[actor].animation_sections, moved);
    assert_eq!(app.selected_clips(actor), vec![moved[0], moved[2]]);
    app.run_command(&ctx, Action::Redo);
    assert_eq!(app.project.actors[actor].animation_sections, [moved[1]]);
    assert!(app.save());
    assert_eq!(Project::open_existing(&app.project.root)?.actors[actor].animation_sections, [moved[1]]);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn sequencer_adds_and_drags_skeletal_sections() -> anyhow::Result<()> {
    let state = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    assert!(app.import_file(source, false));
    app.place_selected();
    let index = app.selected_actor.unwrap();
    app.toggle_sequencer();
    let camera = app.project.place_scene_actor(crate::project::SceneActorKind::CineCamera, Vec3::ZERO)?;
    app.project.sequence.set_cut(0, camera, &app.project.actors)?;
    app.follow_camera_cuts = true;
    let ctx = egui::Context::default();
    crate::editor::theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let widget = |id| {
        ctx.data(|d| d.get_temp::<Rect>(id))
            .expect("visible timeline control")
    };
    let pointer = |pos, pressed| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let click = |app: &mut Editor, pos| {
        draw(app, pointer(pos, true));
        draw(app, pointer(pos, false));
        draw(app, vec![]);
    };
    let add = |app: &mut Editor| {
        click(app, widget(egui::Id::new("test-clip-add")).center());
        click(
            app,
            widget(egui::Id::new(("test-clip-picker", 0_usize))).center(),
        );
    };
    for _ in 0..3 {
        draw(&mut app, vec![]);
    }
    add(&mut app);
    let end = app.project.actors[index].animation_sections[0].end;
    assert!(end >= 8);
    let start = end / 2;
    let ruler = widget(egui::Id::new("test-seq-ruler"));
    let step = (ruler.width() - 10.) / crate::sequence::DEFAULT_LAST_FRAME as f32;
    click(
        &mut app,
        Pos2::new(ruler.left() + 5. + start as f32 * step, ruler.center().y),
    );
    assert_eq!(app.transport.frame(), start);
    add(&mut app);
    assert_eq!(app.project.actors[index].animation_sections.len(), 2);
    assert_eq!(
        app.project.actors[index].animation_sections[1].start(),
        start
    );
    let clip = widget(egui::Id::new(("test-clip-body", 1_usize))).center();
    let delta = 7;
    let destination = clip + egui::vec2(step * delta as f32, 0.);
    draw(&mut app, pointer(clip, true));
    draw(&mut app, vec![egui::Event::PointerMoved(destination)]);
    draw(&mut app, pointer(destination, false));
    assert_eq!(
        app.project.actors[index].animation_sections[1].start(),
        start + delta,
        "drag to a new frame"
    );
    let base = app.project.actors[index].animation_sections[1];
    let trim = |app: &mut Editor, at, action| {
        app.seek_sequence(at);
        draw(app, vec![]);
        let pos = widget(egui::Id::new(("test-clip-body", 1_usize))).center();
        for pressed in [true, false] {
            draw(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Secondary, modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        draw(app, vec![]);
        click(app, widget(egui::Id::new(action)).center());
    };
    trim(&mut app, base.start() + 6, "test-clip-source-in");
    let shifted = app.project.actors[index].animation_sections[1];
    assert_eq!(shifted.playback.source_in, 0.25);
    assert_eq!((shifted.start(), shifted.end), (base.start(), base.end));
    trim(&mut app, base.start() + 12, "test-clip-source-out");
    let trimmed = app.project.actors[index].animation_sections[1];
    assert_eq!(trimmed.playback.source_out, Some(0.75));
    assert_eq!((trimmed.start(), trimmed.end), (base.start(), base.end));
    let cut = (app.project.actors[index].animation_sections[0].end + 1).max(trimmed.start() + 6);
    assert!(cut < trimmed.end);
    trim(&mut app, cut, "test-clip-split");
    let sections = &app.project.actors[index].animation_sections;
    let [left, right] = trimmed.split_at(cut).unwrap();
    assert_eq!(&sections[1..], &[left, right]);
    assert_eq!(app.transport.frame(), cut);
    let shortcut = |app: &mut Editor, key| {
        draw(app, [true, false].into_iter().map(|pressed| egui::Event::Key {
            key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::COMMAND,
        }).collect());
    };
    shortcut(&mut app, egui::Key::Z);
    assert_eq!(app.project.actors[index].animation_sections[1], trimmed);
    shortcut(&mut app, egui::Key::Z);
    assert_eq!(app.project.actors[index].animation_sections[1], shifted);
    shortcut(&mut app, egui::Key::Z);
    assert_eq!(app.project.actors[index].animation_sections[1], base);
    shortcut(&mut app, egui::Key::Z);
    assert_eq!(app.project.actors[index].animation_sections[1].start(), start);
    for _ in 0..4 {
        shortcut(&mut app, egui::Key::Y);
    }
    assert_eq!(&app.project.actors[index].animation_sections[1..], &[left, right]);
    assert_eq!(app.transport.frame(), cut);
    assert_eq!(app.selected_actor, Some(index));
    assert!(app.follow_camera_cuts);
    click(&mut app, widget(egui::Id::new(("test-clip-body", 2_usize))).center());
    let split_frame = cut + 2;
    let ruler_pos = |at| Pos2::new(ruler.left() + 5. + at as f32 * step, ruler.center().y);
    click(&mut app, ruler_pos(split_frame));
    shortcut(&mut app, egui::Key::Slash);
    let [split_left, mut split_right] = right.split_at(split_frame).unwrap();
    assert_eq!(&app.project.actors[index].animation_sections[2..], &[split_left, split_right]);
    click(&mut app, ruler_pos(split_frame + 1));
    shortcut(&mut app, egui::Key::Comma);
    split_right = split_right.split_at(split_frame + 1).unwrap()[1];
    assert_eq!(app.project.actors[index].animation_sections[3], split_right);
    click(&mut app, ruler_pos(split_frame + 3));
    shortcut(&mut app, egui::Key::Period);
    split_right.end = split_frame + 3;
    assert_eq!(app.project.actors[index].animation_sections[3], split_right);
    shortcut(&mut app, egui::Key::Z);
    assert_eq!(app.project.actors[index].animation_sections[3].end, right.end);
    shortcut(&mut app, egui::Key::Y);
    assert_eq!(app.project.actors[index].animation_sections[3], split_right);
    let previous = app.project.actors[index].animation_sections.clone();
    app.seek_sequence(previous[1].start());
    draw(&mut app, vec![]);
    let section = widget(egui::Id::new(("test-clip-body", 1_usize))).center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(section), egui::Event::PointerButton {
            pos: section, pressed, button: egui::PointerButton::Secondary,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    draw(&mut app, vec![]);
    let transition = widget(egui::Id::new(("test-clip-transition", 6_u32))).center();
    click(&mut app, transition);
    let updated = app.project.actors[index].animation_sections.clone();
    assert_eq!(updated[0].end, previous[1].start() + 6);
    assert_eq!(&updated[1..], &previous[1..]);
    shortcut(&mut app, egui::Key::Z);
    assert_eq!(app.project.actors[index].animation_sections, previous);
    shortcut(&mut app, egui::Key::Y);
    assert_eq!(app.project.actors[index].animation_sections, updated);
    assert!(app.save());
    assert_eq!(
        Project::open(dir.path())?.actors[index].animation_sections,
        app.project.actors[index].animation_sections
    );
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn native_fbx_take_drives_the_sequencer_viewport_pose() -> anyhow::Result<()> {
    verify_native_fbx_sequencer_take("skinned-animated-panel.fbx", false)
}

#[test]
#[ignore = "native wgpu adapter required"]
fn native_fbx_morph_only_take_animates_the_sequencer_viewport_pose() -> anyhow::Result<()> {
    verify_native_fbx_sequencer_take("morph-animated-panel.fbx", true)
}

#[cfg(test)]
fn verify_native_fbx_sequencer_take(fixture: &str, morph: bool) -> anyhow::Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import").join(fixture);
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    assert!(app.import_file(path, false));
    app.place_selected();
    let actor = app.selected_actor.unwrap();
    app.toggle_sequencer();
    app.seek_sequence(14);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let widget = |id| ctx.data(|d| d.get_temp::<Rect>(id)).expect("visible native FBX clip control").center();
    let click = |app: &mut Editor, pos| {
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    click(&mut app, widget(egui::Id::new("test-clip-add")));
    click(&mut app, widget(egui::Id::new(("test-clip-picker", 0_usize))));
    assert_eq!(app.project.actors[actor].animation_sections[0].start(), 14);
    app.seek_sequence(14);
    draw(&mut app, vec![]);
    let first = app.posed_meshes[&actor].sample;
    app.seek_sequence(26);
    draw(&mut app, vec![]);
    let later = app.posed_meshes[&actor].sample;
    if morph { assert!(later.raw[0] - first.raw[0] > 0.3 && later.raw[1] - first.raw[1] > 0.3); }
    let rig = app.project.assets[app.project.actors[actor].asset].mesh.rig.as_ref().unwrap();
    let a = rig.skin_sample(first).unwrap();
    let b = rig.skin_sample(later).unwrap();
    assert!(a.iter().zip(b).any(|(a, b)| Vec3::from(a.position).distance(Vec3::from(b.position)) > 0.1));
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn sequencer_retargets_named_blend_shapes_to_different_slots() -> anyhow::Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let source_path = dir.path().join("speaking.glb");
    let target_path = dir.path().join("receiver.glb");
    crate::mouth::test_named_morphs(&source_path, &["Cheek custom L", "Brow custom 02"])?;
    crate::mouth::test_named_morphs(&target_path, &["Brow custom 02", "Cheek custom L"])?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    assert!(app.import_file(source_path, false));
    assert!(app.import_file(target_path, false));
    app.place_selected();
    let actor = app.selected_actor.unwrap();
    app.toggle_sequencer();
    app.seek_sequence(14);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let widget = |id| ctx.data(|d| d.get_temp::<Rect>(id)).expect("visible named morph control").center();
    let click = |app: &mut Editor, pos| {
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    click(&mut app, widget(egui::Id::new("test-clip-add")));
    let submenu = widget(egui::Id::new("test-retarget-menu"));
    for _ in 0..3 { draw(&mut app, vec![egui::Event::PointerMoved(submenu)]); }
    let _toggle = widget(egui::Id::new("test-retarget-named-morphs"));
    click(&mut app, widget(egui::Id::new(("test-retarget-source", 0_usize, 0_usize))));
    let sections = &app.project.actors[actor].animation_sections;
    assert_eq!(sections.len(), 1, "{}", app.status.1);
    assert_eq!(sections[0].start(), 14);
    let asset = app.project.actors[actor].asset;
    let at = |project: &Project, frame: f32| {
        let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
        project.actors[actor].rig_sample(rig, frame, project.sequence.fps)
    };
    let middle = 14. + app.project.sequence.fps as f32 * 0.5;
    assert_eq!(&at(&app.project, middle).raw[..2], &[0.2, 0.5]);
    app.project.actors[actor].raw_morph_keys.insert(1, [(middle as u32, 0.)].into());
    assert!(app.save());
    let reopened = Project::open(dir.path())?;
    assert!(reopened.retargeted()[0].named_morphs);
    assert_eq!(&at(&reopened, middle).raw[..2], &[0.2, 0.]);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn sequencer_retargets_clip_from_imported_humanoid_glb() -> anyhow::Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let (glb, vrm) = crate::rig::test_retarget_pair_with_motion(dir.path())?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    assert!(app.import_file(glb, false));
    assert!(app.import_file(vrm, false));
    app.place_selected();
    let actor = app.selected_actor.unwrap();
    app.toggle_sequencer();
    app.seek_sequence(14);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let widget = |id| ctx.data(|d| d.get_temp::<Rect>(id)).expect("visible retarget control").center();
    let click = |app: &mut Editor, pos| {
        for pressed in [true, false] {
            draw(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        draw(app, vec![]);
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    click(&mut app, widget(egui::Id::new("test-clip-add")));
    let submenu = widget(egui::Id::new("test-retarget-menu"));
    for _ in 0..3 { draw(&mut app, vec![egui::Event::PointerMoved(submenu)]); }
    click(&mut app, widget(egui::Id::new(("test-retarget-source", 0_usize, 0_usize))));
    let sections = &app.project.actors[actor].animation_sections;
    assert_eq!(sections.len(), 1, "{}", app.status.1);
    assert_eq!(sections[0].start(), 14);
    assert!(!sections[0].playback.repeat);
    let index = sections[0].playback.clip;
    app.seek_sequence(72);
    draw(&mut app, vec![]);
    click(&mut app, widget(egui::Id::new("test-clip-add")));
    let submenu = widget(egui::Id::new("test-retarget-menu"));
    for _ in 0..3 { draw(&mut app, vec![egui::Event::PointerMoved(submenu)]); }
    click(&mut app, widget(egui::Id::new("test-retarget-hip-motion")));
    assert!(app.chrome.retarget_hip_motion);
    click(&mut app, widget(egui::Id::new(("test-retarget-source", 0_usize, 0_usize))));
    assert_eq!(app.project.actors[actor].animation_sections.len(), 2, "{}", app.status.1);
    let moved = app.project.actors[actor].animation_sections[1];
    assert_eq!(moved.start(), 72);
    assert_ne!(moved.playback.clip, index);
    assert!(app.save());
    let project = Project::open(dir.path())?;
    assert_eq!(project.actors[actor].animation_sections[0].playback.clip, index);
    let rig = project.assets[1].mesh.rig.as_ref().unwrap();
    assert_eq!(rig.clips[index].name, "Retargeted: Arm Test");
    assert_eq!(rig.clips[moved.playback.clip].name, "Retargeted: Arm Test (Hip Motion)");
    Ok(())
}

#[test]
#[ignore = "native GPU and R3D_BVH_TEST_VRM required; optional R3D_BVH_TEST_WALK"]
fn motion_library_imports_bvh_and_reuses_it_after_shelf_removal() -> anyhow::Result<()> {
    use anyhow::Context;
    let vrm = PathBuf::from(std::env::var_os("R3D_BVH_TEST_VRM").context("VRM fixture")?);
    let gpu = super::tests::offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let shelf = tempfile::tempdir()?;
    let external = std::env::var_os("R3D_BVH_TEST_WALK");
    let motion = shelf.path().join("Library Motion.bvh");
    if let Some(file) = &external { std::fs::copy(file, &motion)?; }
    else { std::fs::write(&motion, crate::rig::bvh::TEST_MOTION)?; }
    let mut project = Project::open(folder.path())?;
    let asset = project.import(&vrm)?;
    let a = project.place(asset)?;
    let b = project.place(asset)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.add_library_motion(a, &motion, false)?;
    app.add_library_motion(b, &motion, false)?;
    assert_eq!(app.project.assets.len(), 2);
    let section = app.project.actors[a].animation_sections[0];
    assert_eq!(app.project.actors[b].animation_sections, [section]);
    assert!(app.save());
    shelf.close()?;
    let reopened = Project::open_existing(folder.path())?;
    let rig = reopened.assets[asset].mesh.rig.as_ref().context("avatar rig")?;
    assert_eq!(rig.clips[section.playback.clip].name, "BVH: Library Motion");
    let at = |f| rig.skin_sample(reopened.actors[a].rig_sample(rig, f, reopened.sequence.fps)).unwrap();
    let first = at(0.);
    let last = (section.end - 1) as f32;
    let changed = (1..=6).map(|i| at(last * i as f32 / 6.)).any(|pose|
        first.iter().zip(pose).filter(|(a,b)| glam::Vec3::from(a.position).distance(glam::Vec3::from(b.position)) > 0.001).count() > 20);
    assert!(changed, "Retargeted motion should visibly deform the VRM");
    Ok(())
}


#[test]
#[ignore = "native adapter for the Animation clip panel"]
fn bake_root_heading_from_clips_preserves_the_sampled_world_pose() -> anyhow::Result<()> {
    use anyhow::Context as _;
    use crate::project::Project;
    use glam::{Quat, Vec3};
    use serde_json::json;
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let (source, _) = crate::rig::test_retarget_pair_with_motion(dir.path())?;
    let bytes = std::fs::read(&source)?;
    let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
    let mut meta: serde_json::Value = serde_json::from_slice(&glb.json)?;
    let data = glb.bin.as_mut().unwrap().to_mut();
    let offset = data.len();
    for degrees in [10_f32, 150., 290.] {
        for n in Quat::from_rotation_y(degrees.to_radians()).to_array() {
            data.extend(n.to_le_bytes());
        }
    }
    meta["buffers"][0]["byteLength"] = json!(data.len());
    let views = meta["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":48}));
    let accessors = meta["accessors"].as_array_mut().unwrap();
    let accessor = accessors.len();
    accessors.push(json!({"bufferView":view,"componentType":5126,"count":3,"type":"VEC4"}));
    let take = &mut meta["animations"][0];
    let samplers = take["samplers"].as_array_mut().unwrap();
    let sampler = samplers.len();
    samplers.push(json!({"input":6,"output":accessor,"interpolation":"LINEAR"}));
    take["channels"].as_array_mut().unwrap().push(
        json!({"sampler":sampler,"target":{"node":1,"path":"rotation"}}));
    glb.json = serde_json::to_vec(&meta)?.into();
    std::fs::write(&source, glb.to_vec()?)?;

    let mut project = Project::create(dir.path(), "Root yaw round trip")?;
    let asset = project.import(&source)?;
    let actor = project.place(asset)?;
    let original = Section { playback: Playback {
        start_frame: 4, source_in: 0.12, source_out: Some(1.9), phase_frames: 1, speed: 1.9,
        repeat: false, ..Playback::new(0)
    }, end: 29 };
    project.actors[actor].animation_sections.push(original);
    project.actors[actor].rotation.y = 170.;
    project.actors[actor].position = Vec3::new(1., 0.2, -0.6);
    project.actors[actor].scale = 1.25;
    let samples = |project: &Project, frame: f32| -> Vec<Vec3> {
        let item = &project.actors[actor];
        let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
        let world = item.authored_transform(project.sequence.sample_subframe(actor, frame), None);
        let sample = item.evaluated_rig_sample(rig, frame, project.sequence.fps, || world);
        rig.skin_sample(sample).unwrap().iter().map(|v| {
            world.transform_point3(Vec3::from_array(v.position))
        }).collect()
    };
    let frames = [4., 5., 8., 12., 16., 20., 24., 28.];
    let expected = frames.map(|frame| samples(&project, frame));
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.selected_actor = Some(actor);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(950., 650.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.animation_sequence_clips(ui));
        });
    };
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-bake-root-heading")))
        .context("missing Bake Root Travel and Heading in Animation Clips")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert!(app.status.0, "{}", app.status.1);
    let verify = |project: &Project| {
        let baked = project.actors[actor].animation_sections[0].playback;
        assert!(baked.root_yaw_reference.is_some());
        assert!(project.sequence.tracks[&actor][&28].rotation.y > 370., "expected a turn through the yaw wrap; final rotation {:?}", project.sequence.tracks[&actor][&28].rotation);
        for (frame, expected) in frames.into_iter().zip(&expected) {
            let got = samples(project, frame);
            assert_eq!(got.len(), expected.len());
            let error = got.iter().zip(expected).map(|(g, e)| g.distance(*e))
                .fold(0_f32, f32::max);
            assert!(error < 0.001, "world skin drift at frame {frame}: {error}");
        }
    };
    verify(&app.project);
    assert!(app.project.bake_root_heading(actor).is_err(), "do not overwrite the Transform track");
    app.run_command(&ctx, crate::editor::commands::Action::Undo);
    assert_eq!(app.project.actors[actor].animation_sections, [original]);
    assert!(app.project.sequence.tracks.get(&actor).is_none_or(|keys| keys.is_empty()));
    app.run_command(&ctx, crate::editor::commands::Action::Redo);
    assert!(app.save());
    verify(&Project::open_existing(&app.project.root)?);
    Ok(())
}
