use super::*;
#[path = "movie.rs"]
mod movie;
use crate::sequence::{Interpolation, Pose, MAX_DURATION_FRAMES, RATES};
pub(super) use movie::MovieUi;
#[cfg(test)]
pub(in crate::editor) use movie::test_capture_post_grade;
pub(crate) use movie::run_headless_mrq;

// Keep manual pans intact while paused. A jump or playback crossing an
// edge recentres the playhead without changing the zoom or authored frames.
fn timeline_window(saved: Option<(u32, u32)>, last: u32, follow: Option<u32>) -> (u32, u32) {
    let Some((start, span)) = saved else { return (0, last) };
    let span = span.clamp(1, last);
    let start = start.min(last - span);
    if let Some(frame) = follow.filter(|f| !(start..=start + span).contains(f)) {
        return (frame.saturating_sub(span / 2).min(last - span), span);
    }
    (start, span)
}

fn compact_track_label(actor: &str, lane: &str) -> String {
    format!("{} / {lane}", truncate(actor, 10))
}

fn track_matches(query: &str, labels: &[&str]) -> bool {
    query.split_whitespace().all(|term| {
        labels.iter().any(|label| label.to_lowercase().contains(term))
    })
}
/// The toolbar and keyboard must agree on what counts as an edit point.
#[derive(Default, Debug, PartialEq, Eq)]
struct EditNeighbors {
    previous: Option<u32>,
    next: Option<u32>,
}

impl EditNeighbors {
    fn include(&mut self, at: u32, frame: u32, last: u32) {
        if at > last {
            return;
        }
        if at < frame && self.previous.is_none_or(|old| at > old) {
            self.previous = Some(at);
        }
        if at > frame && self.next.is_none_or(|old| at < old) {
            self.next = Some(at);
        }
    }

    fn include_track<T>(
        &mut self, keys: &std::collections::BTreeMap<u32, T>, frame: u32, last: u32,
    ) {
        use std::ops::Bound::{Excluded, Unbounded};
        if let Some((&at, _)) = keys.range(..frame).next_back() {
            self.include(at, frame, last);
        }
        if let Some((&at, _)) = keys.range((Excluded(frame), Unbounded)).next() {
            self.include(at, frame, last);
        }
    }

    fn for_sequence(sequence: &crate::sequence::Sequence, actors: &[crate::project::Actor], frame: u32) -> Self {
        let last = sequence.last_frame();
        let frame = frame.min(last);
        let mut edits = Self::default();
        let mut timing = |at| edits.include(at, frame, last);
        for actor in actors {
            for section in &actor.animation_sections {
                timing(section.start());
                timing(section.end.min(last));
            }
        }
        for (_, clip) in sequence.audio_sections() {
            timing(clip.start);
            timing(clip.end_frame(sequence.fps).min(last));
        }

        edits.include_track(sequence.camera_cuts(), frame, last);
        edits.include_track(&sequence.events, frame, last);
        edits.include_track(&sequence.time_dilation, frame, last);
        for keys in sequence.tracks.values() {
            edits.include_track(keys, frame, last);
        }
        for keys in sequence.rail_tracks.values() {
            edits.include_track(keys, frame, last);
        }
        for actor in actors {
            edits.include_track(&actor.mouth_keys, frame, last);
            for keys in actor.face_keys.values().chain(actor.raw_morph_keys.values()) {
                edits.include_track(keys, frame, last);
            }
            for keys in actor.face_bone_keys.values() {
                edits.include_track(keys, frame, last);
            }
            for keys in actor.body_pose_keys.values() {
                edits.include_track(keys, frame, last);
            }
            for keys in [&actor.left_hand_keys, &actor.right_hand_keys, &actor.left_hand_pole_keys,
                &actor.right_hand_pole_keys].into_iter().chain(actor.foot_target_keys.values())
                    .chain(actor.foot_pole_keys.values())
            {
                edits.include_track(keys, frame, last);
            }
            for keys in [&actor.left_hand_ik_blend, &actor.right_hand_ik_blend]
                .into_iter().chain(actor.foot_ik_blend.values())
            {
                edits.include_track(keys, frame, last);
            }
            for keys in actor.foot_keys.values() {
                edits.include_track(keys, frame, last);
            }
            for (_, keys) in actor.lens_keys.tracks() {
                edits.include_track(keys, frame, last);
            }
        }
        edits
    }
}

#[path = "hand_follow.rs"]
mod hand_follow;
#[path = "face_controls.rs"]
mod face_controls;
#[path = "lip_sync.rs"]
pub(super) mod lip_sync;
#[path = "body_controls.rs"]
mod body_controls;
#[path = "skeletal_sections.rs"]
mod skeletal_sections;
#[path = "vrm_pose_panel.rs"]
mod vrm_pose_panel;
#[path = "transform_curves.rs"]
mod transform_curves;
#[path = "dope_sheet.rs"]
mod dope_sheet;
pub(super) use dope_sheet::DopeSheetUi;

#[test]
#[ignore = "native Face menu and viewport preview"]
fn smooth_face_menu_inserts_undoes_and_reopens_a_timed_blink() -> anyhow::Result<()> {
    use crate::mouth::Face;
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("blink.vrm");
    crate::mouth::test_blink_avatar(&path)?;
    let mut project = Project::open(dir.path())?;
    project.sequence.fps = 24;
    let asset = project.import(&path)?;
    let actor = project.place(asset)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.select_actor(actor);
    assert!(app.edit_face_key(actor, Face::Happy, 0, Some(0.)));
    assert!(app.edit_face_key(actor, Face::Happy, 8, Some(1.)));
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(720., 512.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.face_keys_menu(ui, actor, 2));
        });
    };
    let click = |app: &mut Editor, name: &str| {
        for _ in 0..2 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name))).expect(name).center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    click(&mut app, "face_smooth");
    assert!(app.project.actors[actor].smooth_face);
    click(&mut app, "face_insert_blink");
    assert_eq!(app.project.actors[actor].face_keys[&Face::Blink].len(), 3);
    app.run_command(&ctx, commands::Action::Undo);
    assert!(!app.project.actors[actor].face_keys.contains_key(&Face::Blink));
    app.run_command(&ctx, commands::Action::Undo);
    assert!(!app.project.actors[actor].smooth_face);
    app.run_command(&ctx, commands::Action::Redo);
    app.run_command(&ctx, commands::Action::Redo);
    app.transport.seek(4);
    app.refresh_rig_poses(Some(actor));
    let sample = app.posed_meshes[&actor].sample;
    assert_eq!(sample.face[Face::Blink.slot()], 0.5);
    assert!(app.save());
    let saved = Project::open_existing(dir.path())?;
    let item = &saved.actors[actor];
    let rig = saved.assets[asset].mesh.rig.as_ref().unwrap();
    assert_eq!(item.rig_sample(rig, 4., 24), sample);
    Ok(())
}

impl Editor {
    pub(super) fn convert_camera_track_to_rail(&mut self, index: usize) -> bool {
        self.set_camera_rail_mode(index, Interpolation::Spline)
    }

    pub(super) fn set_camera_rail_mode(&mut self, index: usize, mode: Interpolation) -> bool {
        debug_assert!(mode.is_spline());
        if !self.project.actors.get(index).is_some_and(|actor| actor.is_camera()) {
            return false;
        }
        let before = self.history_snapshot();
        let Some(keys) = self.project.sequence.tracks.get_mut(&index).filter(|keys| keys.len() >= 2) else {
            return false;
        };
        let mut changed = false;
        for key in keys.values_mut() {
            if key.interpolation != Interpolation::Hold && key.interpolation != mode {
                key.interpolation = mode;
                changed = true;
            }
        }
        if changed {
            self.pose_draft = None;
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Convert Camera Track to Rail", before);
        }
        changed
    }

    fn fit_camera_rail_speed(&mut self, index: usize) {
        if !self.project.actors.get(index).is_some_and(|actor| actor.is_camera()) {
            return;
        }
        let before = self.history_snapshot();
        if self.project.sequence.tracks.get_mut(&index).is_some_and(crate::sequence::retime_camera_rail) {
            self.pose_draft = None;
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Retime Camera Rail by Distance", before);
            self.status = (true, "Retimed camera rail. Cut and lens key times are unchanged.".into());
        }
    }

    pub(super) fn animated_pose(&self, index: usize) -> Option<Pose> {
        if !self.show_sequencer {
            return None;
        }
        let frame = self.transport.frame();
        if let Some((actor, at, pose)) = self.pose_draft {
            if actor == index && at == frame {
                return Some(pose);
            }
        }
        if self.project.sequence.time_dilation.is_empty() {
            self.project.sequence.sample(index, frame)
        } else {
            let eff = self.project.sequence.dilated_frame(frame as f32);
            self.project.sequence.sample_subframe(index, eff)
        }
    }

    pub(super) fn sequencer_camera_index(&self) -> Option<usize> {
        if !self.show_sequencer || !self.follow_camera_cuts {
            return None;
        }
        self.project.sequence.cut_at(self.transport.frame())
    }

    pub(super) fn active_camera_index(&self) -> Option<usize> {
        self.sequencer_camera_index().or(self.pilot_camera)
    }

    fn bind_camera_cut(&mut self, at: u32, camera: usize) {
        let before = self.history_snapshot();
        match self
            .project
            .sequence
            .set_cut(at, camera, &self.project.actors)
        {
            Ok(()) => {
                self.dirty = true;
                self.status = (true, format!("Camera cut set at frame {at:04}"));
                self.record_edit("Bind Camera Cut", before);
            }
            Err(error) => self.status = (false, error.to_string()),
        }
    }

    pub(super) fn create_sequence_camera(&mut self) {
        use super::add_menu::AddItem;
        let (_, view) = self.displayed_view();
        let before = self.history_snapshot();
        if self.place_add_item_with_history(AddItem::CineCameraActor, None, false) {
            let camera = self.selected_actor.expect("new camera is selected");
            if let Some(crate::project::SceneActor::CineCamera(settings)) =
                self.project.actors[camera].scene.as_mut()
            {
                settings.fov_deg = view.fov_deg;
            }
            let frame = self.transport.frame();
            if let Err(error) = self.project.sequence.set_cut(frame, camera, &self.project.actors) {
                self.status = (false, error.to_string());
                self.record_edit("Place Camera", before);
                return;
            }
            self.project.sequence.tracks.entry(camera).or_default();
            self.transport.pause();
            self.set_cut_lock(true);
            self.record_edit("Create Camera and Cut", before);
            self.status = (true, format!("Camera created and cut set at frame {frame:04}"));
        }
    }

    pub(super) fn key_camera_from_free_view(&mut self, index: usize) {
        use crate::project::SceneActor::{Camera, CineCamera};
        let actor = &self.project.actors[index];
        let Some(Camera(settings) | CineCamera(settings)) = actor.scene else {
            return;
        };
        if settings.look_at.is_some_and(|tracking| tracking.enabled)
            || self.project.blueprint.adjustment(index, self.transport.frame(), self.project.sequence.fps).is_some()
        {
            self.status = (false, "Disable camera tracking or procedural transforms before capturing the free view".into());
            return;
        }
        let config = self.free_view_config();
        if config.projection.is_orthographic() {
            self.status = (false, "Switch the free viewport to Perspective before capturing a camera pose".into());
            return;
        }
        let (eye, rotation) = Self::camera_pose_from_view(self.camera, config);
        let mut pose = self.animated_pose(index).unwrap_or_else(|| Pose::capture(actor));
        pose.position = eye;
        pose.rotation = rotation;
        self.write_transform_key(index, pose);
    }

    fn camera_cut_picker(&self, ui: &mut egui::Ui) -> Option<usize> {
        let mut chosen = None;
        let mut cameras = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_camera())
            .peekable();
        if cameras.peek().is_none() {
            ui.weak("Create a camera first");
        }
        egui::ScrollArea::vertical()
            .max_height(240.)
            .show(ui, |ui| {
                for (index, actor) in cameras {
                    ui.push_id(index, |ui| {
                        if ui.button(&actor.name).clicked() {
                            chosen = Some(index);
                            ui.close_menu();
                        }
                    });
                }
            });
        chosen
    }

    fn camera_cut_row(&mut self, ui: &mut egui::Ui, time: Rect, x: impl Fn(u32) -> f32) -> bool {
        let last_frame = self.project.sequence.last_frame();
        let frame = self.transport.frame();
        let search = self.track_search.trim().to_lowercase();
        let cuts = self.project.sequence.camera_cuts();
        if !track_matches(&search, &["Camera Cuts"])
            && !cuts.values().any(|&i| track_matches(&search, &["Camera Cuts", &self.project.actors[i].name]))
        {
            return false;
        }
        let (row, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), Sense::hover());
        let left = Rect::from_min_max(row.min, Pos2::new(time.left(), row.bottom()));
        let right = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
        ui.painter().rect_filled(left, 0., TOOL);
        ui.painter().rect_filled(right, 0., BG);

        let mut toggle_lock = false;
        let mut bind = None;
        let mut seek = None;
        let mut retime = None;
        let mut remove = None;
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(left.shrink2(egui::vec2(4., 2.))),
            |ui| {
                ui.horizontal(|ui| {
                    let locked = ui
                        .selectable_label(self.follow_camera_cuts, if self.follow_camera_cuts { "Unlock" } else { "Lock" })
                        .on_hover_text(if self.follow_camera_cuts {
                            "Return to Free View (Esc). Camera cuts stay in the sequence."
                        } else {
                            "Follow Camera Cuts in this viewport and stop piloting."
                        });
                    toggle_lock = locked.clicked();
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("test-seq-cut-lock"), locked.rect)
                    });
                    ui.label("Camera Cuts");
                    ui.menu_button("+", |ui| {
                        bind = self.camera_cut_picker(ui).map(|i| (frame, i));
                    })
                    .response
                    .on_hover_text("Bind camera at the playhead");
                });
            },
        );
        if cuts.is_empty() {
            ui.painter().with_clip_rect(right).text(
                right.left_center() + egui::vec2(6., 0.),
                egui::Align2::LEFT_CENTER,
                "Bind a camera at the playhead to start a shot",
                egui::FontId::proportional(11.),
                DIM,
            );
        }
        let mut sections = cuts.iter().peekable();
        while let Some((&start, &camera)) = sections.next() {
            let end = sections.peek().map_or(last_frame + 1, |(&f, _)| f);
            let left_x = x(start);
            let right_x = x(end).min(right.right());
            let clip = Rect::from_min_max(
                Pos2::new(left_x, row.top() + 3.),
                Pos2::new(right_x.max(left_x + 1.) - 1., row.bottom() - 3.),
            )
            .intersect(right);
            let name = &self.project.actors[camera].name;
            let hit = ui
                .interact(clip, ui.id().with(("shot", start)), Sense::click())
                .on_hover_text(format!(
                    "{name} · frames {start:04}–{:04}\nRight-click for cut options",
                    end - 1
                ));
            if hit.clicked() {
                seek = Some(start);
            }
            hit.context_menu(|ui| {
                if ui
                    .add_enabled(
                        start != frame && !cuts.contains_key(&frame),
                        egui::Button::new(format!("Move start to frame {frame:04}")),
                    )
                    .clicked()
                {
                    retime = Some(start);
                    ui.close_menu();
                }
                ui.menu_button("Replace Camera", |ui| {
                    bind = self.camera_cut_picker(ui).map(|i| (start, i));
                });
                if ui.button("Remove Cut").clicked() {
                    remove = Some(start);
                    ui.close_menu();
                }
            });
            ui.painter().rect_filled(
                clip,
                2.,
                if (start..end).contains(&frame) {
                    C::from_rgb(48, 86, 114)
                } else {
                    C::from_rgb(65, 68, 73)
                },
            );
            ui.painter()
                .with_clip_rect(clip.intersect(ui.clip_rect()))
                .text(
                    clip.left_center() + egui::vec2(5., 0.),
                    egui::Align2::LEFT_CENTER,
                    name,
                    egui::FontId::proportional(11.),
                    TEXT,
                );
        }
        let playhead = x(frame);
        ui.painter().with_clip_rect(right).line_segment(
            [
                Pos2::new(playhead, row.top()),
                Pos2::new(playhead, row.bottom()),
            ],
            Stroke::new(1_f32, C::from_rgb(214, 59, 53)),
        );
        if toggle_lock {
            self.set_cut_lock(!self.follow_camera_cuts);
        }
        if let Some(at) = seek {
            self.seek_sequence(at);
        }
        if let Some((at, camera)) = bind {
            self.bind_camera_cut(at, camera);
        }
        if retime.is_some() || remove.is_some() {
            let before = self.history_snapshot();
            let changed = if let Some(at) = retime {
                self.project.sequence.move_cut(at, frame)
            } else {
                remove.is_some_and(|at| self.project.sequence.remove_cut(at))
            };
            if changed {
                self.transport.pause();
                self.dirty = true;
                self.record_edit("Edit Camera Cut", before);
            }
        }
        true
    }

    pub(super) fn seek_sequence(&mut self, frame: u32) {
        self.pose_draft = None;
        self.transport.seek(frame);
    }

    pub(super) fn toggle_sequencer(&mut self) {
        self.show_sequencer = !self.show_sequencer;
        if !self.show_sequencer {
            self.selected_animation_section = None;
            self.selected_animation_group = None;
            self.animation_workspace.detached = false;
            self.show_transform_curves = false;
        }
        self.follow_camera_cuts = false;
        self.transport.playing = false;
        self.pose_draft = None;
    }

    pub(super) fn auto_key_active(&self) -> bool {
        self.show_sequencer && self.auto_key
    }

    pub(super) fn set_transform_key(&mut self, actor: usize) {
        self.transport.playing = false;
        let pose = self
            .animated_pose(actor)
            .unwrap_or_else(|| Pose::capture(&self.project.actors[actor]));
        self.write_transform_key(actor, pose);
    }

    pub(super) fn write_transform_key(&mut self, actor: usize, pose: Pose) {
        let frame = self.transport.frame();
        let before = self.history_snapshot();
        match self.project.sequence.key(actor, frame, pose) {
            Ok(()) => {
                self.transport.pause();
                self.pose_draft = None;
                self.dirty = true;
                self.record_edit("Set Transform Key", before);
                self.status = (true, format!("Transform key set at frame {frame:04}"));
            }
            Err(err) => self.status = (false, err.to_string()),
        }
    }

    fn retime_transform_key(&mut self, actor: usize, at: u32, destination: Option<u32>) {
        let before = self.history_snapshot();
        let last = self.project.sequence.last_frame();
        let Some(keys) = self.project.sequence.tracks.get_mut(&actor) else { return };
        if destination.is_some_and(|to| to > last || keys.contains_key(&to)) {
            return;
        }
        let Some(pose) = keys.remove(&at) else { return };
        if let Some(to) = destination {
            keys.insert(to, pose);
        }
        self.transport.pause();
        self.pose_draft = None;
        self.dirty = true;
        self.record_edit("Retime Transform Key", before);
    }

    pub(super) fn sequencer(&mut self, ctx: &egui::Context) {
        if self.animation_workspace.detached {
            self.animation_editor(ctx);
            return;
        }
        let slot = super::workspace::DockPanel::Sequencer;
        let available = ctx.available_rect().height();
        let max = (available * 0.59).clamp(152., 540.);
        let height = self.dock_size(slot, 240., 152., max);
        let response = egui::TopBottomPanel::bottom(slot.key())
            .resizable(false)
            .exact_height(height)
            .frame(surface(PANEL, 5))
            .show(ctx, |ui| self.sequencer_body(&mut super::workspace::dock_body(ui))).response;
        self.dock_grip(slot, &response, 152., max);
        self.transform_curve_window(ctx);
        self.dope_sheet_window(ctx);
    }

    fn import_mouth_cues(&mut self, actor: usize, path: &std::path::Path) -> anyhow::Result<usize> {
        let item = &self.project.actors[actor];
        let dialogue = self.project.sequence.dialogue.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Add the dialogue WAV first"))?;
        let rig = self.project.assets[item.asset].mesh.rig.as_ref()
            .filter(|rig| rig.supports_mouth(crate::mouth::Shape::Rest))
            .ok_or_else(|| anyhow::anyhow!("Select a VRM actor with mouth presets"))?;
        let keys = crate::mouth::read_cue_keys(path, dialogue, self.project.sequence.fps,
            self.project.sequence.last_frame(),
            &item.mouth_keys, |shape| rig.supports_mouth(shape))?;
        let count = keys.len();
        let before = self.history_snapshot();
        self.project.actors[actor].mouth_keys.extend(keys);
        self.transport.playing = false;
        self.dirty = true;
        self.record_edit(super::commands::MOUTH_CUE_IMPORT, before);
        Ok(count)
    }

    fn run_mouth_cue_import(&mut self, actor: usize, path: &std::path::Path) {
        self.status = match self.import_mouth_cues(actor, path) {
            Ok(count) => (true, format!("Imported {count} editable mouth keys at dialogue timing")),
            Err(error) => (false, format!("Could not import mouth cues: {error:#}")),
        };
    }

    pub(super) fn edit_face_key(&mut self, actor: usize, face: crate::mouth::Face, frame: u32, value: Option<f32>) -> bool {
        if frame > self.project.sequence.last_frame()
            || value.is_some_and(|v| !(0.0..=1.0).contains(&v))
            || !self.project.actors.get(actor).and_then(|a| self.project.assets.get(a.asset)).and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| r.supports_face(face))
        {
            return false;
        }
        let before = self.history_snapshot();
        let keys = &mut self.project.actors[actor].face_keys;
        let changed = if let Some(v) = value {
            keys.entry(face).or_default().insert(frame, v) != Some(v)
        } else if let Some(track) = keys.get_mut(&face) {
            let removed = track.remove(&frame).is_some();
            if track.is_empty() { keys.remove(&face); }
            removed
        } else { false };
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Edit Face Key", before);
        }
        changed
    }

    fn copy_expression_tracks(&mut self, actor: usize, source: usize) {
        let target = &self.project.actors[actor];
        let Some(rig) = self.project.assets[target.asset].mesh.rig.as_ref() else { return; };
        let (tracks, unsupported, occupied) = crate::mouth::transfer_face_keys(
            &self.project.actors[source].face_keys, &target.face_keys, |face| rig.supports_face(face),
        );
        let count = tracks.len();
        if count != 0 {
            let before = self.history_snapshot();
            self.project.actors[actor].face_keys.extend(tracks);
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Copy Expression Tracks", before);
        }
        self.status = (count != 0, format!(
            "Copied {count} expression tracks; {unsupported} unsupported and {occupied} already present"
        ));
    }

    fn face_keys_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32) {
        use crate::mouth::{Face, face_value};
        self.face_bone_menu(ui, actor, frame);
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else {
            ui.weak("Select a rigged actor with face joints or expression morphs.");
            return;
        };
        ui.strong(format!("Facial Expressions at {frame:04}"));
        if !Face::ALL.into_iter().any(|face| rig.supports_face(face)) {
            ui.weak("This actor has no supported expression morphs.");
            return;
        }
        let mut smooth = item.smooth_face;
        let toggle = ui.checkbox(&mut smooth, "Smooth expressions")
            .on_hover_text("Ease face keys without overshoot and respect VRM 1.0 blink overrides. Key values stay editable.");
        #[cfg(test)]
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("face_smooth"), toggle.rect));
        let mut blink = None;
        if rig.supports_face(Face::Blink) {
            let seq = &self.project.sequence;
            let keys = crate::mouth::blink_keys(&item.face_keys, frame, seq.fps, seq.last_frame());
            let button = ui.add_enabled(keys.is_some(), egui::Button::new("Insert Blink"))
                .on_hover_text("Close quickly, then reopen more slowly. Adds three editable keys at the playhead.")
                .on_disabled_hover_text("Needs room for an open, unkeyed blink interval before the end of the sequence.");
            #[cfg(test)]
            ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("face_insert_blink"), button.rect));
            if button.clicked() { blink = keys; }
        }
        ui.separator();
        let mut edit = None;
        for face in Face::ALL.into_iter().filter(|&face| rig.supports_face(face)) {
            let keys = item.face_keys.get(&face);
            let keyed = keys.is_some_and(|k| k.contains_key(&frame));
            let mut weight = keys.map_or(0., |keys| face_value(keys, frame as f32, smooth));
            ui.push_id(face.slot(), |ui| {
                ui.horizontal(|ui| {
                    ui.label(face.label());
                    let input = ui.add(egui::DragValue::new(&mut weight).range(0.0..=1.0).speed(0.02).max_decimals(3));
                    let key = ui.button(if keyed { "Keyed" } else { "Add Key" });
                    if ui.add_enabled(keyed, egui::Button::new("Delete")).clicked() {
                        edit = Some((face, None));
                    } else if key.clicked() || input.changed() {
                        edit = Some((face, Some(weight)));
                    }
                });
            });
        }
        let mut source = None;
        ui.separator();
        ui.menu_button("Copy Expression Tracks From...", |ui| {
            ui.weak("Keeps frame timing and existing target channels.");
            let mut available = false;
            for (index, other) in self.project.actors.iter().enumerate() {
                if index != actor && !other.face_keys.is_empty() {
                    available = true;
                    ui.push_id(index, |ui| {
                        if ui.button(&other.name).clicked() {
                            source = Some(index);
                            ui.close_menu();
                        }
                    });
                }
            }
            if !available { ui.weak("No other actor has expression keys."); }
        });
        if toggle.changed() {
            let before = self.history_snapshot();
            self.project.actors[actor].smooth_face = smooth;
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Smooth Expressions", before);
        }
        if let Some(keys) = blink {
            let before = self.history_snapshot();
            self.project.actors[actor].face_keys.entry(Face::Blink).or_default().extend(keys);
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Insert Blink", before);
        }
        if let Some((face, weight)) = edit { self.edit_face_key(actor, face, frame, weight); }
        if let Some(source) = source { self.copy_expression_tracks(actor, source); }
    }

    fn mouth_keys_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32) {
        use crate::mouth::Shape;
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else {
            ui.weak("Select a VRM actor with vowel presets");
            return;
        };
        if !rig.supports_mouth(Shape::Rest) {
            ui.weak("This actor has no supported VRM mouth shapes");
            return;
        }
        ui.strong(format!("Mouth key · {frame:04}"));
        for shape in std::iter::once(Shape::Rest).chain(Shape::VOWELS) {
            let supported = rig.supports_mouth(shape);
            let keyed = item.mouth_keys.get(&frame) == Some(&shape);
            if ui
                .add_enabled(supported, egui::Button::new(shape.label()).selected(keyed))
                .clicked()
            {
                self.project.actors[actor].mouth_keys.insert(frame, shape);
                self.transport.playing = false;
                self.dirty = true;
                ui.close_menu();
                return;
            }
        }
        if ui
            .add_enabled(
                item.mouth_keys.contains_key(&frame),
                egui::Button::new("Delete key"),
            )
            .clicked()
        {
            self.project.actors[actor].mouth_keys.remove(&frame);
            self.dirty = true;
            ui.close_menu();
            return;
        }
        ui.separator();
        self.lip_sync_controls(ui, actor);
        if self.project.sequence.dialogue.is_none() {
            ui.weak("Add a primary dialogue WAV to import manually timed mouth cues.");
            return;
        }
        #[cfg(target_os = "windows")]
        if ui.button("Import Dialogue Mouth Cues...").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Choose timed mouth-cue JSON")
                .add_filter("Cue JSON", &["json"])
                .pick_file()
            {
                self.run_mouth_cue_import(actor, &path);
                ui.close_menu();
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let id = ui.id().with("mouth-cue-path");
            let mut path = ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            ui.text_edit_singleline(&mut path).on_hover_text("Local cue JSON path");
            ui.ctx().data_mut(|d| d.insert_temp(id, path.clone()));
            if ui.add_enabled(!path.trim().is_empty(), egui::Button::new("Import Dialogue Mouth Cues")).clicked() {
                self.run_mouth_cue_import(actor, std::path::Path::new(path.trim()));
                ui.close_menu();
            }
        }
    }

    pub(super) fn lens_keys_menu(&mut self, ui: &mut egui::Ui, index: usize, frame: u32) {
        use crate::project::SceneActor;
        let before = self.history_snapshot();
        let fallback_ev = self.viewport_exposure_ev();
        let actor = &mut self.project.actors[index];
        let Some(SceneActor::CineCamera(settings)) = actor.scene_at(frame as f32) else {
            ui.weak("Select a Cine Camera.");
            return;
        };
        let lens = settings.lens.unwrap_or_default();
        let focal = lens
            .focal_length(settings.fov_deg)
            .clamp(lens.min_focal_mm, lens.max_focal_mm);
        let keys = &mut actor.lens_keys;
        let shake = settings.shake.unwrap_or_default();
        let post = settings.post.unwrap_or_default();
        let crane = settings.crane.unwrap_or_default();
        ui.strong(format!("Lens, Shake, Post and Crane Keys at {frame:04}"));
        ui.weak(
            "Drag a value or add a key. For a manual rack focus, enable Depth of Field and turn off focus tracking. Keyed channels override the camera's static values while present.",
        );
        let mut changed = false;
        for (label, initial, limits, keys) in [
            (
                "Focal Length (mm)",
                focal,
                lens.min_focal_mm..=lens.max_focal_mm,
                &mut keys.focal,
            ),
            (
                "Ortho Height (m)",
                settings.orthographic_height_m.unwrap_or(5.),
                0.01..=100_000.,
                &mut keys.ortho_height,
            ),
            (
                "Focus Distance (m)",
                settings.focus_distance,
                0.01..=10_000.,
                &mut keys.focus,
            ),
            (
                "Aperture (f-stop)",
                settings.aperture,
                0.7..=64.,
                &mut keys.aperture,
            ),
            (
                "Exposure (EV)",
                settings.exposure_ev.unwrap_or(fallback_ev),
                crate::project::CAMERA_EXPOSURE_RANGE,
                &mut keys.exposure,
            ),
            (
                "Shake Amplitude (m)",
                shake.amplitude_m,
                0. ..=2.,
                &mut keys.shake_amplitude,
            ),
            (
                "Shake Rotation (deg)",
                shake.rotation_deg,
                0. ..=30.,
                &mut keys.shake_rotation,
            ),
            (
                "Shake Frequency (Hz)",
                shake.frequency_hz,
                0.01..=20.,
                &mut keys.shake_frequency,
            ),
            (
                "Post Contrast",
                post.contrast.unwrap_or(1.),
                0.25..=4.,
                &mut keys.post_contrast,
            ),
            (
                "Post Saturation",
                post.saturation.unwrap_or(1.),
                0. ..=4.,
                &mut keys.post_saturation,
            ),
            (
                "Post Vignette",
                post.vignette.unwrap_or(0.5),
                0. ..=2.,
                &mut keys.post_vignette,
            ),
            (
                "Post Film Grain",
                post.film_grain.unwrap_or(0.5),
                0. ..=2.,
                &mut keys.post_film_grain,
            ),
            (
                "Post Bloom Intensity",
                post.bloom.unwrap_or(1.),
                0. ..=8.,
                &mut keys.post_bloom,
            ),
            (
                "Post Bloom Threshold",
                post.bloom_threshold.unwrap_or(1.),
                0.01..=64.,
                &mut keys.post_bloom_threshold,
            ),
            (
                "Post Lens Flare",
                post.lens_flare.unwrap_or(0.5),
                0. ..=4.,
                &mut keys.post_lens_flare,
            ),
            (
                "Post Flare Threshold",
                post.lens_flare_threshold.unwrap_or(2.),
                0.01..=64.,
                &mut keys.post_lens_flare_threshold,
            ),
            (
                "Post Chromatic Aberration",
                post.chromatic_aberration.unwrap_or(0.),
                0. ..=1.,
                &mut keys.post_chromatic_aberration,
            ),
            (
                "Post Temperature",
                post.temperature.unwrap_or(0.),
                -1. ..=1.,
                &mut keys.post_temperature,
            ),
            (
                "Post Tint",
                post.tint.unwrap_or(0.),
                -1. ..=1.,
                &mut keys.post_tint,
            ),
            (
                "Post Gamma",
                post.gamma.unwrap_or(1.),
                0.1..=4.,
                &mut keys.post_gamma,
            ),
            (
                "Post Sharpen",
                post.sharpen.unwrap_or(0.),
                0. ..=1.,
                &mut keys.post_sharpen,
            ),
            (
                "Post Lens Distortion",
                post.lens_distortion.unwrap_or(0.),
                -1. ..=1.,
                &mut keys.post_lens_distortion,
            ),
            (
                "Crane Mast (m)",
                crane.mast_height_m,
                0. ..=100.,
                &mut keys.crane_mast,
            ),
            (
                "Crane Boom Length (m)",
                crane.boom_length_m,
                0.05..=100.,
                &mut keys.crane_boom_length,
            ),
            (
                "Crane Boom Yaw (deg)",
                crane.boom_yaw_deg,
                -360. ..=360.,
                &mut keys.crane_boom_yaw,
            ),
            (
                "Crane Boom Pitch (deg)",
                crane.boom_pitch_deg,
                -85. ..=85.,
                &mut keys.crane_boom_pitch,
            ),
            (
                "Crane Head Yaw (deg)",
                crane.head_yaw_deg,
                -180. ..=180.,
                &mut keys.crane_head_yaw,
            ),
            (
                "Crane Head Pitch (deg)",
                crane.head_pitch_deg,
                -85. ..=85.,
                &mut keys.crane_head_pitch,
            ),
        ] {
            if label == "Ortho Height (m)" && settings.orthographic_height_m.is_none() && keys.is_empty() {
                continue;
            }
            let mut value = keys.get(&frame).copied().unwrap_or(initial);
            ui.push_id(label, |ui| {
                ui.horizontal(|ui| {
                    ui.label(label);
                    let edited = ui
                        .add(
                            egui::DragValue::new(&mut value)
                                .speed(0.05)
                                .range(limits.clone())
                                .max_decimals(3),
                        )
                        .changed();
                    let keyed = keys.contains_key(&frame);
                    let add = ui.button(if keyed { "Update Key" } else { "Add Key" });
                    #[cfg(test)]
                    if let Some(id) = match label {
                        "Exposure (EV)" => Some("test-exposure-key"),
                        "Ortho Height (m)" => Some("test-ortho-height-key"),
                        _ => None,
                    } {
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(id), add.rect));
                    }
                    if ui.add_enabled(keyed, egui::Button::new("Delete")).clicked() {
                        keys.remove(&frame);
                        changed = true;
                    } else if (edited || add.clicked()) && limits.contains(&value) {
                        changed |= keys.insert(frame, value) != Some(value);
                    }
                });
            });
        }
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Edit Lens Key", before);
        }
    }

    pub(super) fn freeze_actor_pose(&mut self, index: usize, frame: u32) -> anyhow::Result<usize> {
        use anyhow::Context;
        let actor = self
            .project
            .actors
            .get(index)
            .context("Select a rigged actor")?;
        let source = &self.project.assets[actor.asset].mesh;
        let rig = source.rig.as_ref().context("Selected mesh has no skin")?;
        let fps = self.project.sequence.fps;
        let sample = actor.evaluated_rig_sample(rig, frame as f32, fps, || {
            let procedural = self.project.blueprint.adjustment(index, frame, fps);
            actor.authored_transform(self.project.sequence.sample(index, frame), procedural.as_ref())
        });
        let vertices = rig
            .skin_sample(sample)
            .context("Could not evaluate the current pose")?;
        let name: String = actor
            .name
            .chars()
            .take(40)
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = format!("Pose-{frame:04}-{name}");
        let mesh = crate::mesh::Mesh {
            name: name.clone(),
            vertices,
            uvs: source.uvs.clone(),
            primitives: source.primitives.clone(),
            materials: source.materials.clone(),
            ..Default::default()
        };
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(format!("{name}.glb"));
        crate::model_export::write(&path, &mesh)?;
        anyhow::ensure!(self.import_file(path, true), "{}", self.status.1);
        self.transport.playing = false;
        self.selected_asset.context("Static pose was not selected")
    }

    pub(super) fn hand_target_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32, right: bool) {
        let item = &self.project.actors[actor];
        let supported = self.project.assets[item.asset].mesh.rig.as_ref().is_some_and(|r| if right { r.supports_right_hand() } else { r.supports_left_hand() });
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref().filter(|_| supported) else {
            ui.weak(if right { "Select a rig with a supported right arm chain." } else { "Select a rig with a supported left arm chain." });
            return;
        };
        let mut body = item.rig_sample(rig, frame as f32, self.project.sequence.fps);
        if right { body.right_hand = None; } else { body.left_hand = None; }
        let original = if right { rig.right_hand_position(body) } else { rig.left_hand_position(body) };
        let (keys, pole_keys, blend_keys_map) = if right {
            (item.right_hand_keys.clone(), item.right_hand_pole_keys.clone(), item.right_hand_ik_blend.clone())
        } else {
            (item.left_hand_keys.clone(), item.left_hand_pole_keys.clone(), item.left_hand_ik_blend.clone())
        };
        let current = crate::pose_ik::sample_hand(&keys, frame as f32);
        let Some(current) = current.or(original) else {
            ui.weak("The wrist position is invalid at this frame.");
            return;
        };
        let draft_id = ui.id().with(("body-hand", right, &self.project.root, actor, frame, current.to_array().map(f32::to_bits)));
        let mut target = ui.ctx().data(|d| d.get_temp::<Vec3>(draft_id)).unwrap_or(current);
        let keyed = keys.contains_key(&frame);
        let has_keys = !keys.is_empty();
        ui.strong(format!("{} Hand IK / {frame:04}", if right { "Right" } else { "Left" }));
        ui.weak("Model-space wrist position. IK/FK blend: 0 = FK, 1 = IK.");
        ui.horizontal(|ui| {
            for i in 0..3 {
                ui.add(egui::DragValue::new(&mut target[i]).speed(0.003)
                    .range(-100_000.0..=100_000.0).max_decimals(4).prefix(format!("{} ", ["X", "Y", "Z"][i])));
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(draft_id, target));
        let mut edit = None;
        let mut clear = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(if keyed { "Update Key" } else { "Set Key" }).clicked() {
                edit = Some(Some(target));
            }
            if ui.add_enabled(original.is_some(), egui::Button::new("Key Original Wrist"))
                .on_hover_text("Use the wrist from the underlying body pose at this frame.").clicked() {
                edit = Some(original);
            }
            if ui.add_enabled(keyed, egui::Button::new("Delete Key")).clicked() {
                edit = Some(None);
            }
            if ui.add_enabled(has_keys, egui::Button::new("Clear Hand Track"))
                .on_hover_text("Remove all hand IK keys and keep all original skeletal clip motion. Undo restores the track.").clicked() {
                clear = true;
            }
        });
        if clear || edit.is_some() {
            if self.edit_hand_target(actor, frame, edit.flatten(), clear, right) {
                ui.ctx().data_mut(|d| d.remove::<Vec3>(draft_id));
            }
        }

        // IK/FK blend + pole target (v1)
        // IK/FK blend + pole target
        let mut blend = blend_keys_map.get(&frame).copied().or_else(|| blend_keys_map.range(..=frame).next_back().map(|(_,v)|*v)).unwrap_or(1.0);
        ui.horizontal(|ui| {
            ui.label("IK/FK Blend");
            if ui.add(egui::DragValue::new(&mut blend).range(0.0..=1.0).speed(0.01)).changed() {
                let before = self.history_snapshot();
                let map = if right { &mut self.project.actors[actor].right_hand_ik_blend } else { &mut self.project.actors[actor].left_hand_ik_blend };
                map.insert(frame, blend.clamp(0.0,1.0));
                self.record_edit(if right { "Edit Right Hand IK" } else { "Edit Left Hand IK" }, before);
            }
            if ui.small_button("Delete Blend Key").clicked() {
                let before = self.history_snapshot();
                let map = if right { &mut self.project.actors[actor].right_hand_ik_blend } else { &mut self.project.actors[actor].left_hand_ik_blend };
                if map.remove(&frame).is_some() { self.record_edit(if right { "Edit Right Hand IK" } else { "Edit Left Hand IK" }, before); }
            }
        });
        let pole_cur = crate::pose_ik::sample_hand(&pole_keys, frame as f32)
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        let pole_id = ui.id().with(("body-hand-pole", right, &self.project.root, actor, frame, pole_cur.to_array().map(f32::to_bits)));
        let mut pole = ui.ctx().data(|d| d.get_temp::<Vec3>(pole_id)).unwrap_or(pole_cur);
        ui.label("Pole Target (model-space)");
        ui.horizontal(|ui| {
            for i in 0..3 {
                ui.add(egui::DragValue::new(&mut pole[i]).speed(0.003).range(-100_000.0..=100_000.0).max_decimals(4).prefix(format!("{} ", ["X", "Y", "Z"][i])));
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(pole_id, pole));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Set Pole Key").clicked() {
                self.edit_hand_pole(actor, frame, Some(pole), right);
            }
            if ui.button("Delete Pole Key").clicked() {
                self.edit_hand_pole(actor, frame, None, right);
            }
            if ui.button("Clear Pole Track").clicked() {
                let before = self.history_snapshot();
                let map = if right { &mut self.project.actors[actor].right_hand_pole_keys } else { &mut self.project.actors[actor].left_hand_pole_keys };
                if !map.is_empty() { map.clear(); self.record_edit(if right { "Edit Right Hand IK" } else { "Edit Left Hand IK" }, before); }
            }
        });
        self.hand_follow_menu(ui, actor, frame, right);
    }

    pub(super) fn edit_hand_pole(&mut self, index: usize, frame: u32, pole: Option<Vec3>, right: bool) -> bool {
        if frame > self.project.sequence.last_frame() || pole.is_some_and(|v| !crate::pose_ik::valid_target(v)) || !self.project.actors.get(index).and_then(|a| self.project.assets.get(a.asset)).and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| if right { r.supports_right_hand() } else { r.supports_left_hand() }) { return false; }
        let before = self.history_snapshot();
        let map = if right { &mut self.project.actors[index].right_hand_pole_keys } else { &mut self.project.actors[index].left_hand_pole_keys };
        let changed = if let Some(p) = pole { map.insert(frame, p) != Some(p) } else { map.remove(&frame).is_some() };
        if changed { self.transport.pause(); self.dirty = true; self.record_edit(if right { "Edit Right Hand IK" } else { "Edit Left Hand IK" }, before); }
        changed
    }
    pub(super) fn edit_hand_target(&mut self, index: usize, frame: u32, target: Option<Vec3>, clear: bool, right: bool) -> bool {
        if frame > self.project.sequence.last_frame()
            || target.is_some_and(|v| !crate::pose_ik::valid_target(v))
            || !self.project.actors.get(index).and_then(|a| self.project.assets.get(a.asset))
                .and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| if right { r.supports_right_hand() } else { r.supports_left_hand() })
        { return false; }
        let before = self.history_snapshot();
        let changed = if clear {
            let actor = &mut self.project.actors[index];
            let (keys, pole, blend) = if right {
                (&mut actor.right_hand_keys, &mut actor.right_hand_pole_keys, &mut actor.right_hand_ik_blend)
            } else {
                (&mut actor.left_hand_keys, &mut actor.left_hand_pole_keys, &mut actor.left_hand_ik_blend)
            };
            let mut changed = !keys.is_empty();
            keys.clear();
            if !pole.is_empty() { pole.clear(); changed = true; }
            if !blend.is_empty() { blend.clear(); changed = true; }
            changed
        } else if let Some(target) = target {
            let keys = if right { &mut self.project.actors[index].right_hand_keys } else { &mut self.project.actors[index].left_hand_keys };
            keys.insert(frame, target) != Some(target)
        } else {
            let keys = if right { &mut self.project.actors[index].right_hand_keys } else { &mut self.project.actors[index].left_hand_keys };
            keys.remove(&frame).is_some()
        };
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.record_edit(if right { "Edit Right Hand IK" } else { "Edit Left Hand IK" }, before);
        }
        changed
    }

    pub(super) fn edit_foot_ik_target(&mut self, index: usize, foot: crate::pose_ik::Foot, frame: u32, target: Option<Vec3>, clear: bool, pole: bool) -> bool {
        if frame > self.project.sequence.last_frame() || target.is_some_and(|v| !crate::pose_ik::valid_target(v)) || !self.project.actors.get(index).and_then(|a| self.project.assets.get(a.asset)).and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| r.supports_foot(foot)) { return false; }
        let before = self.history_snapshot();
        let actor = &mut self.project.actors[index];
        let changed = if clear {
            // Clear the whole foot IK setup so the underlying clip plays.
            let target = actor.foot_target_keys.remove(&foot).is_some();
            let pole = actor.foot_pole_keys.remove(&foot).is_some();
            let blend = actor.foot_ik_blend.remove(&foot).is_some();
            target || pole || blend
        } else {
            let map = if pole { &mut actor.foot_pole_keys } else { &mut actor.foot_target_keys };
            let keys = map.entry(foot).or_default();
            let changed = if let Some(t) = target { keys.insert(frame, t) != Some(t) }
                else { keys.remove(&frame).is_some() };
            if keys.is_empty() { map.remove(&foot); }
            changed
        };
        if changed { self.transport.pause(); self.dirty = true; self.record_edit(if pole { "Edit Foot IK Pole" } else { "Edit Foot IK Target" }, before); }
        changed
    }

    pub(super) fn foot_target_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32, foot: crate::pose_ik::Foot) {
        let item = &self.project.actors[actor];
        let supported = self.project.assets[item.asset].mesh.rig.as_ref().is_some_and(|r| r.supports_foot(foot));
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref().filter(|_| supported) else {
            ui.weak("Select a rig with a supported leg chain.");
            return;
        };
        let mut body = item.rig_sample(rig, frame as f32, self.project.sequence.fps);
        body.foot_targets[foot.slot()] = None;
        let world = self.widget_ui.actor_transform(actor, self.actor_visual_transform(actor,item));
        let original = rig.foot_transform(body, foot).map(|m| world.transform_point3(m.w_axis.truncate()));
        let target_keys = item.foot_target_keys.get(&foot).cloned().unwrap_or_default();
        let pole_keys = item.foot_pole_keys.get(&foot).cloned().unwrap_or_default();
        let blend_keys = item.foot_ik_blend.get(&foot).cloned().unwrap_or_default();
        let current = crate::pose_ik::sample_hand(&target_keys, frame as f32);
        let Some(current) = current.or(original) else {
            ui.weak("The ankle position is invalid at this frame.");
            return;
        };
        let draft_id = ui.id().with(("body-foot", foot.slot(), &self.project.root, actor, frame, current.to_array().map(f32::to_bits)));
        let mut target = ui.ctx().data(|d| d.get_temp::<Vec3>(draft_id)).unwrap_or(current);
        let keyed = target_keys.contains_key(&frame);
        let has_keys = !target_keys.is_empty() || !pole_keys.is_empty() || !blend_keys.is_empty();
        ui.strong(format!("{} Foot IK / {frame:04}", foot.label()));
        ui.weak("World-space ankle position. IK/FK blend: 0 = FK, 1 = IK.");
        ui.horizontal(|ui| {
            for i in 0..3 {
                ui.add(egui::DragValue::new(&mut target[i]).speed(0.003)
                    .range(-100_000.0..=100_000.0).max_decimals(4).prefix(format!("{} ", ["X", "Y", "Z"][i])));
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(draft_id, target));
        let mut edit = None;
        let mut clear = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(if keyed { "Update Key" } else { "Set Key" }).clicked() {
                edit = Some(Some(target));
            }
            if ui.add_enabled(original.is_some(), egui::Button::new("Key Original Ankle"))
                .on_hover_text("Use the ankle from the underlying body pose at this frame.").clicked() {
                edit = Some(original);
            }
            if ui.add_enabled(keyed, egui::Button::new("Delete Key")).clicked() {
                edit = Some(None);
            }
            if ui.add_enabled(has_keys, egui::Button::new("Clear Foot Tracks"))
                .on_hover_text("Remove this foot's IK target, pole and blend keys. Undo restores them.").clicked() {
                clear = true;
            }
        });
        if clear || edit.is_some() {
            if self.edit_foot_ik_target(actor, foot, frame, edit.flatten(), clear, false) {
                ui.ctx().data_mut(|d| d.remove::<Vec3>(draft_id));
            }
        }
        let mut blend = blend_keys.get(&frame).copied()
            .or_else(|| blend_keys.range(..=frame).next_back().map(|(_, v)| *v)).unwrap_or(1.0);
        ui.horizontal(|ui| {
            ui.label("IK/FK Blend");
            if ui.add(egui::DragValue::new(&mut blend).range(0.0..=1.0).speed(0.01)).changed() {
                self.edit_foot_ik_blend(actor, foot, frame, Some(blend));
            }
            if ui.small_button("Delete Blend Key").clicked() {
                self.edit_foot_ik_blend(actor, foot, frame, None);
            }
        });
        let pole_cur = crate::pose_ik::sample_hand(&pole_keys, frame as f32).unwrap_or_else(|| world.transform_point3(Vec3::new(0.0, 0.0, 1.0)));
        let pole_id = ui.id().with(("body-foot-pole", foot.slot(), &self.project.root, actor, frame, pole_cur.to_array().map(f32::to_bits)));
        let mut pole = ui.ctx().data(|d| d.get_temp::<Vec3>(pole_id)).unwrap_or(pole_cur);
        ui.label("Pole Target (world-space)");
        ui.horizontal(|ui| {
            for i in 0..3 {
                ui.add(egui::DragValue::new(&mut pole[i]).speed(0.003).range(-100_000.0..=100_000.0).max_decimals(4).prefix(format!("{} ", ["X", "Y", "Z"][i])));
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(pole_id, pole));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Set Pole Key").clicked() {
                self.edit_foot_ik_target(actor, foot, frame, Some(pole), false, true);
            }
            if ui.button("Delete Pole Key").clicked() {
                self.edit_foot_ik_target(actor, foot, frame, None, false, true);
            }
        });
    }

    pub(super) fn edit_foot_ik_blend(&mut self, index: usize, foot: crate::pose_ik::Foot, frame: u32, blend: Option<f32>) -> bool {
        if frame > self.project.sequence.last_frame() || blend.is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v)) || !self.project.actors.get(index).and_then(|a| self.project.assets.get(a.asset)).and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| r.supports_foot(foot)) { return false; }
        let before = self.history_snapshot();
        let keys = self.project.actors[index].foot_ik_blend.entry(foot).or_default();
        let changed = if let Some(v) = blend { keys.insert(frame, v.clamp(0.0,1.0)) != Some(v.clamp(0.0,1.0)) } else { keys.remove(&frame).is_some() };
        if keys.is_empty() { self.project.actors[index].foot_ik_blend.remove(&foot); }
        if changed { self.transport.pause(); self.dirty = true; self.record_edit("Edit Foot IK Blend", before); }
        changed
    }

    pub(super) fn edit_foot_plant(&mut self, index: usize, foot: crate::pose_ik::Foot, frame: u32, key: Option<crate::pose_ik::FootKey>) -> bool {
        if frame > self.project.sequence.last_frame()
            || key.is_some_and(|key| !key.valid())
            || !self.project.actors.get(index).and_then(|a| self.project.assets.get(a.asset))
                .and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| r.supports_foot(foot))
        { return false; }
        let before = self.history_snapshot();
        let keys = &mut self.project.actors[index].foot_keys;
        let changed = if let Some(key) = key {
            keys.entry(foot).or_default().insert(frame, key) != Some(key)
        } else if let Some(track) = keys.get_mut(&foot) {
            let removed = track.remove(&frame).is_some();
            if track.is_empty() { keys.remove(&foot); }
            removed
        } else { false };
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Edit Foot Plant", before);
        }
        changed
    }

    fn foot_transition_end(sections: &[crate::rig::Section], frame: u32) -> Option<u32> {
        sections.windows(2).find_map(|pair| {
            let [outgoing, incoming] = [pair[0], pair[1]];
            let end = outgoing.end.min(incoming.end);
            (incoming.start() <= frame && outgoing.start() <= frame && frame < end).then_some(end)
        })
    }

    pub(super) fn hold_foot_through_clip_blend(
        &mut self, actor: usize, foot: crate::pose_ik::Foot, release_frames: u32,
    ) -> anyhow::Result<u32> {
        use crate::pose_ik::{FootKey, foot_contact};
        use anyhow::{Context, ensure};
        let frame = self.transport.frame();
        let item = self.project.actors.get(actor).context("Select a character")?;
        let release = Self::foot_transition_end(&item.animation_sections, frame)
            .context("Place the playhead within two overlapping body clips")?;
        let fade_end = release.checked_add(release_frames).context("Release frame overflow")?;
        ensure!((1..=FootKey::MAX_BLEND_FRAMES).contains(&release_frames)
            && fade_end <= self.project.sequence.last_frame(), "There is not enough room for this release fade");
        ensure!(!item.physics.is_some_and(|physics| physics.enabled), "Disable actor simulation before planting");
        ensure!(item.foot_target_keys.get(&foot).is_none_or(|track| track.is_empty())
            && item.foot_ik_blend.get(&foot).is_none_or(|track| track.is_empty()),
            "This foot already has manual IK targets or blend keys; leave those edits in control");
        ensure!(foot_contact(&item.foot_keys, foot, frame as f32).is_none()
            && item.foot_keys.get(&foot).is_none_or(|track| {
                track.range(frame..=fade_end).next().is_none()
            }), "There is already a foot contact or key in this range; nothing was replaced");
        let rig = self.project.assets.get(item.asset).and_then(|asset| asset.mesh.rig.as_ref())
            .filter(|rig| rig.supports_foot(foot)).context("This rig has no mapped leg for the chosen foot")?;
        let world = self.widget_ui.actor_transform(actor, self.actor_visual_transform(actor, item));
        let sample = self.project.character_pose_sample(actor, item, rig, frame as f32, self.project.sequence.fps, world, None);
        let pose = world * rig.foot_transform(sample, foot).context("Could not evaluate this foot")?;
        let position = pose.w_axis.truncate();
        let plant = crate::rig::similarity_rotation(pose).map_or(FootKey::Plant(position),
            |rotation| FootKey::Oriented { position, rotation });
        ensure!(plant.valid(), "Invalid foot pose");
        let before = self.history_snapshot();
        let track = self.project.actors[actor].foot_keys.entry(foot).or_default();
        track.insert(frame, plant);
        track.insert(release, FootKey::blended_release(release_frames));
        self.transport.pause();
        self.dirty = true;
        self.record_edit("Hold Foot Through Clip Blend", before);
        Ok(release)
    }

    fn landscape_foot_ik_control(&mut self, ui: &mut egui::Ui, index: usize) {
        let actor = &self.project.actors[index];
        let capable = self.project.assets[actor.asset].mesh.rig.as_ref()
            .is_some_and(|rig| rig.supports_landscape_foot_ik());
        let mut enabled = actor.landscape_foot_ik;
        let checkbox = ui.add_enabled(capable || enabled, egui::Checkbox::new(&mut enabled, "Landscape Foot Placement"))
            .on_hover_text("Follow the visible upright Landscape near the sole. A foot with manual IK or plant keys stays fully authored.");
        #[cfg(test)]
        ui.data_mut(|data| data.insert_temp(egui::Id::new("test-landscape-foot-ik"), checkbox.rect));
        if checkbox.changed() {
            let before = self.history_snapshot();
            self.project.actors[index].landscape_foot_ik = enabled;
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Landscape Foot Placement", before);
        }
        if enabled && self.project.physics_landscape().is_none() {
            ui.weak("Requires a visible, upright Landscape.");
        }
    }

    pub(super) fn foot_plants_menu(&mut self, ui: &mut egui::Ui, index: usize, frame: u32, only: Option<crate::pose_ik::Foot>) {
        use crate::pose_ik::{Foot, FootKey, foot_contact};
        let actor = &self.project.actors[index];
        let Some(rig) = self.project.assets[actor.asset].mesh.rig.as_ref() else { return; };
        let world = self.widget_ui.actor_transform(index, self.actor_visual_transform(index, actor));
        let mut edit = None;
        let mut hold = None;
        let overlap_end = Self::foot_transition_end(&actor.animation_sections, frame);
        let mut missing_surface = false;
        let mut missing_toe = false;
        let mut missing_heel = false;
        for foot in Foot::ALL.into_iter().filter(|&f| rig.supports_foot(f) && only.is_none_or(|wanted| f == wanted)) {
            ui.push_id(foot.slot(), |ui| {
                ui.strong(foot.label());
                let contact = foot_contact(&actor.foot_keys, foot, frame as f32);
                ui.weak(match contact {
                    Some(c) if c.weight < 1. => "Blending back to animation",
                    Some(c) if c.rotation.is_some() => "Holding position and angle in world space",
                    Some(_) => "Holding position in world space",
                    None => "Following body animation",
                });
                let track = actor.foot_keys.get(&foot);
                let current_key = track.and_then(|keys| keys.get(&frame)).copied();
                let has_plant_before = track.and_then(|keys| keys.range(..frame).next_back())
                    .is_some_and(|(_, key)| key.is_plant());
                let can_release = has_plant_before && current_key.is_none_or(|key| !key.is_plant());
                let draft_id = ui.id().with(("foot-release-frames", index));
                let default_frames = current_key.and_then(FootKey::blend_frames)
                    .unwrap_or(FootKey::DEFAULT_BLEND_FRAMES);
                let mut frames = ui.ctx().data(|d| d.get_temp::<(u32, Option<FootKey>, u32)>(draft_id))
                    .and_then(|(at, saved, value)| (at == frame && saved == current_key).then_some(value))
                    .unwrap_or(default_frames);
                ui.horizontal(|ui| {
                    if ui.button("Plant Current Foot").on_hover_text("Hold the current foot position and angle through body motion.").clicked() {
                        let sample = self.project.character_pose_sample(index, actor, rig, frame as f32, self.project.sequence.fps, world, None);
                        if let Some(pose) = rig.foot_transform(sample, foot) {
                            let pose = world * pose;
                            let position = pose.w_axis.truncate();
                            let key = crate::rig::similarity_rotation(pose).map_or(FootKey::Plant(position),
                                |rotation| FootKey::Oriented { position, rotation });
                            edit = Some((foot, Some(key)));
                        }
                    }
                    if ui.add_enabled(current_key.is_some(), egui::Button::new("Delete Key")).clicked() {
                        edit = Some((foot, None));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(can_release, egui::DragValue::new(&mut frames)
                        .range(1..=FootKey::MAX_BLEND_FRAMES).suffix(" frames"))
                        .on_hover_text("Release blend duration in timeline frames.");
                    let label = if current_key.is_some_and(|key| !key.is_plant()) { "Update Release" } else { "Release" };
                    if ui.add_enabled(can_release, egui::Button::new(label))
                        .on_hover_text("Ease from the planted position back to the underlying animation.").clicked()
                    {
                        edit = Some((foot, Some(FootKey::blended_release(frames))));
                    }
                });
                ui.ctx().data_mut(|d| d.insert_temp(draft_id, (frame, current_key, frames)));
                let prior_plant = track
                    .and_then(|keys| keys.range(..frame).next_back())
                    .and_then(|(&at, key)| key.settled_ground(frame - at));
                let roll_settings = match current_key {
                    None => Some((30., 4)),
                    Some(FootKey::ToeRoll { degrees, frames, .. }) => Some((degrees, frames)),
                    _ => None,
                };
                let can_hold_roll = actor.foot_target_keys.get(&foot).is_none_or(|keys| keys.is_empty())
                    && actor.foot_ik_blend.get(&foot).is_none_or(|keys| keys.is_empty())
                    && !actor.physics.is_some_and(|physics| physics.enabled);
                let landscape_plant = || {
                    let sample = self.project.character_pose_sample(index, actor, rig, frame as f32, self.project.sequence.fps, world, None);
                    let pose = world * rig.foot_transform(sample, foot)?;
                    let scale = world.y_axis.truncate().length();
                    let (point, normal) = self.project.landscape_foot_patch(pose.w_axis.truncate(), scale)?;
                    rig.surface_foot_plant(foot, pose, scale, point, normal)
                };
                let next = track.and_then(|keys| keys.range((std::ops::Bound::Excluded(frame), std::ops::Bound::Unbounded)).next())
                    .map_or(self.project.sequence.last_frame(), |(&at, _)| at);
                let heel_defaults = match current_key {
                    None | Some(FootKey::Grounded { .. }) if rig.supports_heel_strike(foot) => Some((18., 4)),
                    Some(FootKey::HeelStrike { degrees, frames, .. }) => Some((degrees, frames)),
                    _ => None,
                };
                if let Some(defaults) = heel_defaults {
                    let id = ui.id().with(("heel-strike", index));
                    let (mut degrees, mut duration) = ui.ctx().data(|d| {
                        d.get_temp::<(u32, Option<FootKey>, f32, u32)>(id)
                    }).and_then(|(at, key, deg, dur)| {
                        (at == frame && key == current_key).then_some((deg, dur))
                    }).unwrap_or(defaults);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::DragValue::new(&mut degrees).range(1. ..=FootKey::MAX_HEEL_STRIKE_DEGREES)
                            .prefix("Heel ").suffix(" deg")).on_hover_text("Lift the forefoot about the back of the sole at touchdown.");
                        ui.add(egui::DragValue::new(&mut duration).range(1..=FootKey::MAX_HEEL_STRIKE_FRAMES)
                            .suffix(" frames")).on_hover_text("Ease the toes down to a flat stance over these timeline frames.");
                        let enabled = can_hold_roll && frame.saturating_add(duration) <= next
                            && (current_key.is_some() || self.project.terrain_actor().is_some());
                        let label = if matches!(current_key, Some(FootKey::HeelStrike { .. })) {
                            "Update Heel Strike"
                        } else { "Key Heel Strike" };
                        let button = ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(
                            "Pin the heel and lower the forefoot. Needs a grounded plant here or a nearby Landscape; turn off manual foot IK and simulation.",
                        );
                        #[cfg(test)]
                        ui.data_mut(|data| data.insert_temp(egui::Id::new(("test-key-heel-strike", foot.slot())), button.rect));
                        if button.clicked() {
                            let key = match current_key {
                                Some(FootKey::HeelStrike { position, rotation, toe_local, pivot_offset, axis, .. }) =>
                                    Some(FootKey::HeelStrike { position, rotation, toe_local, pivot_offset, axis, degrees, frames: duration }),
                                _ => current_key.or_else(landscape_plant).and_then(|plant| {
                                    rig.heel_strike_plant(foot, plant, world, degrees, duration)
                                }),
                            };
                            if let Some(key) = key.filter(|key| key.valid()) {
                                edit = Some((foot, Some(key)));
                            } else {
                                missing_heel = true;
                            }
                        }
                    });
                    ui.ctx().data_mut(|d| d.insert_temp(id, (frame, current_key, degrees, duration)));
                }
                if let (Some(plant), Some(defaults)) = (prior_plant, roll_settings) {
                    let roll_id = ui.id().with(("toe-roll", index));
                    let (mut degrees, mut duration) = ui.ctx().data(|d| {
                        d.get_temp::<(u32, Option<FootKey>, f32, u32)>(roll_id)
                    }).and_then(|(at, key, deg, dur)| {
                        (at == frame && key == current_key).then_some((deg, dur))
                    }).unwrap_or(defaults);
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::DragValue::new(&mut degrees).range(1. ..=FootKey::MAX_TOE_ROLL_DEGREES)
                            .suffix(" deg")).on_hover_text("Heel lift angle about the mapped toe joint.");
                        ui.add(egui::DragValue::new(&mut duration).range(1..=FootKey::MAX_TOE_ROLL_FRAMES)
                            .suffix(" frames")).on_hover_text("Ease the ankle up while holding the toe. Release separately.");
                        let enabled = can_hold_roll && frame.saturating_add(duration) <= next;
                        let label = if current_key.is_some() { "Update Toe Roll" } else { "Key Toe Roll" };
                        let button = ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(
                            "Toe-off from the previous grounded plant. Leave room before the next contact key and disable manual foot IK or simulation.",
                        );
                        #[cfg(test)]
                        ui.data_mut(|data| data.insert_temp(egui::Id::new(("test-key-toe-roll", foot.slot())), button.rect));
                        if button.clicked() {
                            let sample = actor.rig_sample(rig, frame as f32, self.project.sequence.fps);
                            let key = rig.foot_transform(sample, foot).and_then(|pose| {
                                rig.toe_roll_plant(foot, plant, world * pose, degrees, duration)
                            });
                            if let Some(key) = key {
                                edit = Some((foot, Some(key)));
                            } else {
                                missing_toe = true;
                            }
                        }
                    });
                    ui.ctx().data_mut(|d| d.insert_temp(roll_id, (frame, current_key, degrees, duration)));
                }
                if let Some(end) = overlap_end {
                    let button = ui.button("Hold Through Clip Blend")
                        .on_hover_text(format!("Plant this support foot here; begin a four-frame release at frame {end}. Existing keys are kept."));
                    #[cfg(test)]
                    ui.data_mut(|data| data.insert_temp(egui::Id::new(("test-hold-through-blend", foot.slot())), button.rect));
                    if button.clicked() { hold = Some(foot); }
                }
                if ui.add_enabled(self.project.terrain_actor().is_some(), egui::Button::new("Plant on Landscape"))
                    .on_hover_text("Align the sole to a nearby floor or slope. Needs mapped ankle and toe bones.").clicked()
                {
                    if let Some(key) = landscape_plant() {
                        edit = Some((foot, Some(key)));
                    } else {
                        missing_surface = true;
                    }
                }
            });
        }
        if let Some((foot, key)) = edit { self.edit_foot_plant(index, foot, frame, key); }
        if let Some(foot) = hold {
            self.status = match self.hold_foot_through_clip_blend(index, foot, FootKey::DEFAULT_BLEND_FRAMES) {
                Ok(end) => (true, format!("{} held through frame {end}; four-frame release", foot.label())),
                Err(error) => (false, error.to_string()),
            };
        }
        if missing_surface {
            self.status = (false, "Need a visible Landscape within reach and a rig with a mapped ankle and toe.".into());
        }
        if missing_heel {
            self.status = (false, "Heel Strike needs a nearby grounded contact, a calibrated heel, and positive uniform actor scale.".into());
        }
        if missing_toe {
            self.status = (false, "Toe Roll needs a mapped toe and an ankle with positive uniform scale.".into());
        }
    }

    fn dialogue_menu(&mut self, ui: &mut egui::Ui, frame: u32) {
        ui.strong("Sequence Audio");
        self.audio_import_control(ui, frame, false);
        self.audio_import_control(ui, frame, true);
        let lanes: Vec<_> = self.project.sequence.audio_sections().map(|(lane, clip)| {
            (lane, format!("{}: {}", if lane == 0 { "Dialogue".into() } else { format!("Audio {lane}") }, clip.label))
        }).collect();
        for (lane, name) in lanes {
            ui.push_id(lane, |ui| {
                ui.collapsing(name, |ui| self.audio_clip_controls(ui, frame, lane));
            });
        }
        ui.separator();
        let audible = ui.checkbox(&mut self.dialogue_preview.enabled, "Preview Dialogue Audio");
        let scrub = ui.checkbox(&mut self.dialogue_preview.scrub, "Audible Scrubbing");
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new("test-dialogue-preview"), audible.rect);
            d.insert_temp(egui::Id::new("test-dialogue-scrub"), scrub.rect);
        });
        #[cfg(not(test))]
        let _ = (audible, scrub);
        ui.weak("Windows: normal-speed playback and 80 ms seek previews. Shuttle is silent.");
        ui.weak("Preview switches do not change export. Lane mute and gain apply to both.");
        if let Some(error) = &self.dialogue_preview.error { ui.colored_label(ERROR, error); }
    }

    fn audio_import_control(&mut self, ui: &mut egui::Ui, frame: u32, extra: bool) {
        let label = if extra { "Add audio layer" } else { "Add or replace WAV" };
        let available = !extra || self.project.sequence.audio_layers.len() < crate::audio::MAX_AUDIO_LAYERS;
        #[cfg(target_os = "windows")]
        if ui.add_enabled(available, egui::Button::new(format!("{label}..."))).clicked() {
            self.transport.pause();
            self.dialogue_preview.stop();
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Choose a PCM WAV")
                .add_filter("16-bit PCM WAV", &["wav"])
                .pick_file()
            {
                self.import_audio_lane(&path, frame, extra);
                ui.close_menu();
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let id = ui.id().with(("audio-path", extra));
            let mut path = ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut path).hint_text("Local WAV path"));
            ui.ctx().data_mut(|d| d.insert_temp(id, path.clone()));
            if ui.add_enabled(available && !path.trim().is_empty(), egui::Button::new(label)).clicked() {
                self.import_audio_lane(std::path::Path::new(path.trim()), frame, extra);
                ui.close_menu();
            }
        }
    }

    fn audio_clip_controls(&mut self, ui: &mut egui::Ui, frame: u32, lane: usize) {
        use crate::audio::Dialogue;
        let Some(current) = self.project.sequence.audio_sections().find_map(|(index, clip)| {
            (index == lane).then(|| clip.clone())
        }) else { return; };
        let draft_id = ui.id().with(("audio-draft", lane));
        let mut draft = ui.ctx().data(|d| d.get_temp::<(Dialogue, Dialogue)>(draft_id))
            .filter(|(baseline, _)| *baseline == current)
            .map_or_else(|| current.clone(), |(_, draft)| draft);
        ui.strong(&current.label);
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut draft.start)
                .range(0..=self.project.sequence.last_frame()).prefix("Start frame "));
            if ui.button("Use playhead").clicked() { draft.start = frame; }
        });
        ui.add(egui::Slider::new(&mut draft.gain, 0..=200).text("Gain").suffix("%"));
        let mute = ui.checkbox(&mut draft.muted, "Mute in preview and export");
        let fps = self.project.sequence.fps;
        let inside = (draft.start + 1..draft.end_frame(fps)).contains(&frame);
        ui.horizontal_wrapped(|ui| {
            let leading = ui.add_enabled(inside, egui::Button::new("Trim start to playhead"));
            if leading.clicked() { draft.trim_at(frame, fps, true); }
            let trailing = ui.add_enabled(inside, egui::Button::new("Trim end to playhead"));
            if trailing.clicked() { draft.trim_at(frame, fps, false); }
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new(("test-audio-trim-start", lane)), leading.rect);
                d.insert_temp(egui::Id::new(("test-audio-trim-end", lane)), trailing.rect);
            });
        });
        let rate = f64::from(draft.rate);
        let max = f64::from(draft.samples) / rate;
        let samples_control = |ui: &mut egui::Ui, value: &mut u32, title: &str| {
            let mut seconds = f64::from(*value) / rate;
            if ui.add(egui::DragValue::new(&mut seconds).range(0. ..=max)
                .speed(0.01).min_decimals(3).max_decimals(3).suffix(" s").prefix(title)).changed() {
                *value = (seconds * rate).round() as u32;
            }
        };
        ui.horizontal_wrapped(|ui| {
            samples_control(ui, &mut draft.edits.trim_in, "Source trim in ");
            samples_control(ui, &mut draft.edits.trim_tail, "Trim from end ");
        });
        ui.horizontal_wrapped(|ui| {
            samples_control(ui, &mut draft.edits.fade_in, "Fade in ");
            samples_control(ui, &mut draft.edits.fade_out, "Fade out ");
        });
        if draft.edits != Default::default() && ui.small_button("Reset trims and fades").clicked() {
            draft.edits = Default::default();
        }
        let valid = draft.validate().is_ok();
        if valid {
            ui.weak(format!("{:.3} s audible; ends before frame {}", draft.duration(), draft.end_frame(fps)));
        } else {
            ui.colored_label(ERROR, "Keep some audio and fit both fades inside the trimmed section.");
        }
        let apply = ui.add_enabled(valid && draft != current, egui::Button::new("Apply audio settings"));
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new(("test-audio-mute", lane)), mute.rect);
            d.insert_temp(egui::Id::new(("test-audio-apply", lane)), apply.rect);
        });
        #[cfg(not(test))]
        let _ = mute;
        if apply.clicked() {
            let before = self.history_snapshot();
            *self.project.sequence.audio_section_mut(lane).expect("audio lane still exists") = draft;
            self.dirty = true;
            self.record_edit("Edit audio lane", before);
            ui.ctx().data_mut(|d| d.remove::<(Dialogue, Dialogue)>(draft_id));
        } else {
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, (current, draft)));
        }
        if ui.button("Remove audio lane").clicked() {
            let before = self.history_snapshot();
            if lane == 0 { self.project.sequence.dialogue = None; }
            else { self.project.sequence.audio_layers.remove(lane - 1); }
            self.dirty = true;
            self.record_edit("Remove audio lane", before);
            ui.ctx().data_mut(|d| d.remove::<(Dialogue, Dialogue)>(draft_id));
            ui.close_menu();
        }
    }

    #[cfg(test)]
    fn import_dialogue(&mut self, path: &std::path::Path, frame: u32) {
        self.import_audio_lane(path, frame, false);
    }

    fn import_audio_lane(&mut self, path: &std::path::Path, frame: u32, extra: bool) {
        if frame > self.project.sequence.last_frame()
            || (extra && self.project.sequence.audio_layers.len() >= crate::audio::MAX_AUDIO_LAYERS) {
            self.status = (false, "Audio lane limit reached or playhead outside the sequence".into());
            return;
        }
        match crate::audio::Dialogue::import(&self.project.root, path, frame) {
            Ok(clip) => {
                let before = self.history_snapshot();
                self.status = (true, format!("Added audio at frame {frame:04}"));
                if extra { self.project.sequence.audio_layers.push(clip); }
                else { self.project.sequence.dialogue = Some(clip); }
                self.dirty = true;
                self.record_edit("Add audio lane", before);
            }
            Err(error) => self.status = (false, format!("Could not add audio: {error:#}")),
        }
    }

    pub(super) fn run_sequence_shortcut(&mut self, action: super::commands::Action) {
        use super::commands::Action::*;
        let frame = self.transport.frame();
        let last_frame = self.project.sequence.last_frame();
        match action {
            SeqToggle if self.transport.playing => self.transport.pause(),
            SeqToggle | SeqPlay => { self.pose_draft = None; self.transport.play(); }
            SeqPause => self.transport.pause(),
            SeqStart => self.seek_sequence(0),
            SeqEnd => self.seek_sequence(last_frame),
            SeqPrev => self.seek_sequence(frame.saturating_sub(1)),
            SeqNext => self.seek_sequence(frame + 1),
            SeqJumpBack => self.seek_sequence(frame.saturating_sub(10)),
            SeqJumpForward => self.seek_sequence(frame + 10),
            SeqShuttleBack | SeqShuttleForward => {
                self.pose_draft = None;
                self.transport.shuttle(if action == SeqShuttleBack { -1 } else { 1 });
            }
            SeqPrevEdit | SeqNextEdit => {
                let edits = EditNeighbors::for_sequence(&self.project.sequence, &self.project.actors, frame);
                if let Some(at) = if action == SeqNextEdit { edits.next } else { edits.previous } {
                    self.seek_sequence(at);
                }
            }
            SeqSplit | SeqTrimLeft | SeqTrimRight => self.edit_selected_animation_section(action),
            SeqSearch => self.focus_track_search = true,
            SeqKey | SeqInsertKey | SeqEnterKey => {
                if let Some(actor) = self.selected_actor { self.set_transform_key(actor); }
            }
            _ => {}
        }
    }

    pub(super) fn sync_sequence_end(&mut self, previous_end: u32) {
        let end = self.project.sequence.last_frame();
        self.transport.set_last_frame(end);
        self.movie.update_sequence_end(previous_end, end);
        self.pose_draft = None;
    }

    fn change_sequence_duration(&mut self, frames: u32) -> anyhow::Result<()> {
        let previous_end = self.project.sequence.last_frame();
        if frames == self.project.sequence.duration_frames() { return Ok(()); }
        let before = self.history_snapshot();
        self.project.sequence.set_duration(frames, &self.project.actors)?;
        self.sync_sequence_end(previous_end);
        self.dirty = true;
        self.record_edit("Sequence Duration", before);
        Ok(())
    }

    fn sequence_duration_menu(&mut self, ui: &mut egui::Ui) {
        let current = self.project.sequence.duration_frames();
        let menu = ui.menu_button("Duration", |ui| {
            let id = ui.id().with("duration-frames");
            let (_, mut frames) = ui.ctx().data(|d|
                d.get_temp::<(u32, u32)>(id))
                .filter(|(old, _)| *old == current).unwrap_or((current, current));
            let field = ui.add(egui::DragValue::new(&mut frames)
                .range(2..=MAX_DURATION_FRAMES).suffix(" frames"));
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-duration-field"), field.rect));
            #[cfg(not(test))]
            let _ = field;
            let minute = ui.small_button("1 minute");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-duration-minute"), minute.rect));
            if minute.clicked() { frames = self.project.sequence.fps * 60; }
            ui.ctx().data_mut(|d| d.insert_temp(id, (current, frames)));
            ui.weak(format!("{:.2} seconds at {} fps", f64::from(frames) / f64::from(self.project.sequence.fps), self.project.sequence.fps));
            let apply = ui.add_enabled(frames != current, egui::Button::new("Apply Duration"));
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-duration-apply"), apply.rect));
            if apply.clicked() {
                self.status = match self.change_sequence_duration(frames) {
                    Ok(()) => { ui.close_menu(); (true, format!("Sequence duration: {frames} frames.")) }
                    Err(error) => { ui.colored_label(ERROR, error.to_string()); (false, error.to_string()) }
                };
            }
            if !self.status.0 && self.status.1.starts_with("Move or remove keys") {
                ui.colored_label(ERROR, &self.status.1);
            }
        }).response;
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-duration"), menu.rect));
        menu.on_hover_text("Set the total number of frames in this sequence");
    }

    fn timeline_view_menu(&self, ui: &mut egui::Ui, range: &mut (u32, u32), follow: &mut bool) {
        let last = self.project.sequence.last_frame();
        let playhead = self.transport.frame();
        let fps = self.project.sequence.fps;
        let menu = ui.menu_button("Time View", |ui| {
            if ui.button("Fit Sequence").clicked() {
                *range = (0, last);
                ui.close_menu();
            }
            for seconds in [1, 5, 10] {
                let button = ui.button(format!("Zoom to {seconds} s at Playhead"));
                #[cfg(test)]
                if seconds == 1 {
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-time-view-1s"), button.rect));
                }
                if button.clicked() {
                    let span = (seconds * fps).min(last);
                    *range = (playhead.saturating_sub(span / 2).min(last - span), span);
                    ui.close_menu();
                }
            }
            ui.checkbox(follow, "Follow Playhead")
                .on_hover_text("Pan a zoomed timeline when playback or a jump moves outside the visible range.");
            ui.add_enabled(range.1 < last, egui::DragValue::new(&mut range.0)
                .range(0..=last - range.1).prefix("First visible frame "));
        }).response;
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-time-view-menu"), menu.rect));
        menu.on_hover_text("Fit, zoom or pan the timeline without changing your shot");
    }

    pub(super) fn sequencer_body(&mut self, ui: &mut egui::Ui) {
        self.sequencer_command_shortcuts(ui);
        // Keep transport attached to the bottom edge even when the command row
        // wraps or the track list is taller than a resized dock.
        let body = ui.available_rect_before_wrap();
        let transport_height = ui.spacing().interact_size.y.max(22.) + 8.;
        let transport_rect = Rect::from_min_max(
            Pos2::new(body.left(), (body.bottom() - transport_height).max(body.top())),
            body.right_bottom(),
        );
        let fps = self.project.sequence.fps;
        let frame = self.transport.frame();
        let selected = self.selected_actor;
        let timeline_id = ui.id().with("timeline-visible-range");
        let last_frame = self.project.sequence.last_frame();
        let (saved, previous_frame, mut follow) = ui.ctx().data(|d| {
            d.get_temp::<(Option<(u32, u32)>, u32, bool)>(timeline_id)
        }).unwrap_or((None, frame, true));
        let mut range = timeline_window(saved, last_frame,
            (follow && frame != previous_frame).then_some(frame));
        let bound = selected.is_some_and(|i| self.project.sequence.tracks.contains_key(&i));
        ui.horizontal(|ui| {
            glyph(ui, Icon::Scene, 14., DIM);
            if self.animation_workspace.detached {
                ui.label(RichText::new("Sequencer").strong());
            } else {
                let title = ui.add(egui::Label::new(RichText::new("Sequencer").strong())
                    .sense(Sense::click_and_drag()))
                    .on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text("Drag out of the timeline or double-click to open the floating Animation Editor.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-drag-title"), title.rect));
                if title.double_clicked() || (title.drag_stopped() && ui.ctx().pointer_interact_pos()
                    .is_some_and(|p| p.distance(title.rect.center()) > 38.)) {
                    self.open_animation_editor();
                    ui.ctx().request_repaint();
                }
            }
            ui.separator();
            ui.label("Shot_1");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Hide")
                    .on_hover_text("Hide Sequencer")
                    .clicked()
                {
                    self.toggle_sequencer();
                }
                let fps_menu = ui.menu_button(format!("{fps} fps"), |ui| {
                    for rate in RATES {
                        let option = ui.selectable_label(fps == rate, format!("{rate} fps"));
                        #[cfg(test)]
                        if rate == 60 {
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-rate-60"), option.rect));
                        }
                        if option.clicked() {
                            if rate != fps {
                                let before = self.history_snapshot();
                                self.project.sequence.fps = rate;
                                self.dirty = true;
                                self.record_edit("Sequence Frame Rate", before);
                            }
                            ui.close_menu();
                        }
                    }
                }).response;
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-rate-menu"), fps_menu.rect));
                fps_menu.on_hover_text("Change playback rate while keeping key and cut frame numbers fixed.");
                self.movie_button(ui);
                self.shot_edit_button(ui);
                self.sequence_duration_menu(ui);
                self.timeline_view_menu(ui, &mut range, &mut follow);
                if !self.animation_workspace.detached {
                    let undock = ui
                        .small_button("Undock")
                        .on_hover_text("Open the dedicated Animation Editor");
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-undock"), undock.rect));
                    if undock.clicked() {
                        self.open_animation_editor();
                    }
                }
            });
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let add = tool(ui, Icon::Add, "Add", selected.is_some() && !bound)
                .on_hover_text("Add the selected actor as a transform track");
            if add.clicked() {
                if let Some(actor) = selected {
                    self.project.sequence.tracks.entry(actor).or_default();
                    self.dirty = true;
                }
            }
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-add"), add.rect));
            let search_input = ui.add(
                egui::TextEdit::singleline(&mut self.track_search)
                    .hint_text("Search Tracks")
                    .desired_width(126.),
            );
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-search-id"), search_input.id));
            if std::mem::take(&mut self.focus_track_search) {
                search_input.request_focus();
            }
            if !self.track_search.is_empty() && ui.small_button("Clear").on_hover_text("Clear track search").clicked() {
                self.track_search.clear();
            }
            let key = ui
                .add_enabled(selected.is_some(), egui::Button::new("◇  Key Transform"))
                .on_hover_text(format!("Set a transform key at the playhead ({})",
                    self.shortcut_display(super::commands::Action::SeqInsertKey)));
            if key.clicked() {
                if let Some(actor) = selected {
                    self.set_transform_key(actor);
                }
            }
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-key"), key.rect));
            let auto = ui.selectable_label(self.auto_key, "Auto Key")
                .on_hover_text("Key transform changes from the viewport gizmo and Details at the playhead. Starts a track when needed.");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-auto-key"), auto.rect));
            if auto.clicked() {
                self.auto_key = !self.auto_key;
                self.status = (true, if self.auto_key { "Auto Key on" } else { "Auto Key off" }.into());
            }
            let camera = tool(ui, Icon::Camera, "Camera", true).on_hover_text(
                "Create a Cine Camera from the viewport and set a cut at the playhead",
            );
            if camera.clicked() {
                self.create_sequence_camera();
            }
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-camera"), camera.rect));
            ui.menu_button("Lens", |ui| {
                if let Some(index) = selected {
                    self.lens_keys_menu(ui, index, frame);
                } else {
                    ui.weak("Select a Cine Camera.");
                }
            });
            ui.menu_button("Audio", |ui| self.dialogue_menu(ui, frame));
            self.pose_panel_button(ui);
            ui.menu_button("Pose", |ui| {
                if let Some(actor) = selected {
                    let rigged = self.project.assets[self.project.actors[actor].asset].mesh.rig.is_some();
                    let freeze = ui.add_enabled(rigged, egui::Button::new("Freeze Pose as Static Mesh"))
                        .on_hover_text("Create a separate GLB asset in the Content Drawer at this frame. The actor is not changed.");
                    if freeze.clicked() {
                        self.status = match self.freeze_actor_pose(actor, frame) {
                            Ok(_) => (true, format!("Static pose at frame {frame:04} added to Content")),
                            Err(err) => (false, format!("Could not freeze pose: {err:#}")),
                        };
                        ui.close_menu();
                        return;
                    }
                    ui.separator();
                    for channel in crate::rig::body_pose::Channel::ALL {
                        ui.menu_button(channel.label(), |ui| self.body_control_menu(ui, actor, frame, channel));
                    }
                    ui.menu_button("Left Hand IK", |ui| self.hand_target_menu(ui, actor, frame, false));
                    ui.menu_button("Right Hand IK", |ui| self.hand_target_menu(ui, actor, frame, true));
                    ui.menu_button("Foot IK", |ui| {
                        for foot in crate::pose_ik::Foot::ALL {
                            ui.push_id(foot.slot(), |ui| {
                                self.foot_target_menu(ui, actor, frame, foot);
                            });
                        }
                    });
                    self.landscape_foot_ik_control(ui, actor);
                    self.foot_plants_menu(ui, actor, frame, None);
                } else {
                    ui.weak("Select a rigged actor.");
                }
            });
            ui.menu_button("Face", |ui| {
                if let Some(actor) = selected {
                    self.face_keys_menu(ui, actor, frame);
                } else {
                    ui.weak("Select a rigged GLB or VRM character.");
                }
            });
            ui.menu_button("Eye", |ui| {
                if let Some(actor) = selected {
                    self.eye_motion_menu(ui, actor, frame);
                } else {
                    ui.weak("Select a rigged GLB or VRM character.");
                }
            });
            ui.menu_button("Mouth", |ui| {
                if let Some(actor) = selected {
                    self.mouth_keys_menu(ui, actor, frame);
                } else {
                    ui.weak("Select a VRM actor");
                }
            });
            ui.menu_button("Blend Shapes", |ui| {
                if let Some(actor) = selected {
                    self.blend_shapes_menu(ui, actor, frame);
                } else {
                    ui.weak("Select an actor.");
                }
            });
            ui.menu_button("Pose Library", |ui| {
                if let Some(actor) = selected {
                    self.pose_library_menu(ui, actor);
                } else {
                    ui.weak("Select an actor.");
                }
            });
            let curves = ui.selectable_label(self.show_transform_curves, "Curves");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-animation-curves"), curves.rect));
            if curves.clicked() {
                self.show_transform_curves = !self.show_transform_curves;
            }
            self.timeline_dope_toolbar_controls(ui, frame, selected);
            ui.menu_button("Track", |ui| {
                if let Some(actor) = selected {
                    let has_keys = self.project.sequence.tracks.get(&actor).is_some_and(|keys| keys.len() >= 2);
                    if has_keys {
                        ui.separator();
                        let mut progress = self.project.sequence.rail_at(actor, frame as f32).unwrap_or(0.);
                        ui.horizontal(|ui| {
                            ui.label("Rail Progress (0-1)");
                            ui.add(egui::DragValue::new(&mut progress).range(0.0..=1.0).speed(0.01))
                                .on_hover_text("Replace time-based placement with distance along the Transform track.");
                        });
                        let keyed = self.project.sequence.rail_tracks.get(&actor).is_some_and(|keys| keys.contains_key(&frame));
                        let has_rail = self.project.sequence.rail_tracks.get(&actor).is_some_and(|keys| !keys.is_empty());
                        ui.horizontal(|ui| {
                            if ui.button(if keyed { "Update Progress Key" } else { "Set Progress Key" }).clicked() {
                                if self.project.sequence.key_rail(actor, frame, Some(progress)) { self.dirty = true; }
                                ui.close_menu();
                            }
                            if ui.add_enabled(keyed, egui::Button::new("Delete Progress Key")).clicked() {
                                if self.project.sequence.key_rail(actor, frame, None) { self.dirty = true; }
                                ui.close_menu();
                            }
                            if ui.add_enabled(has_rail, egui::Button::new("Clear Rail Track")).clicked() {
                                self.project.sequence.rail_tracks.remove(&actor);
                                self.dirty = true;
                                ui.close_menu();
                            }
                        });
                        ui.separator();
                    }
                    if self.project.actors[actor].is_camera() {
                        let rail = ui.add_enabled(has_keys, egui::Button::new("Convert Camera Track to Spline Rail"))
                            .on_hover_text("Use keyed camera positions as rail knots. Keep Hold segments and existing lens keys.");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-convert-camera-rail"), rail.rect));
                        if rail.clicked() {
                            self.convert_camera_track_to_rail(actor);
                            ui.close_menu();
                        }
                        let steady = ui.add_enabled(has_keys, egui::Button::new("Use Constant-Speed Camera Rail"))
                            .on_hover_text("Travel by distance within each segment without moving keyframes. Different segment lengths and durations can still give different speeds.");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-constant-speed-camera-rail"), steady.rect));
                        if steady.clicked() {
                            self.set_camera_rail_mode(actor, Interpolation::SplineConstantSpeed);
                            ui.close_menu();
                        }
                        let can_retime = self.project.sequence.tracks.get(&actor).is_some_and(|keys| keys.len() >= 3);
                        let fit = ui.add_enabled(can_retime, egui::Button::new("Retime Camera Rail by Distance"))
                            .on_hover_text("Move intermediate Transform keys for a steadier move across knots. Keeps each moving run's endpoints, holds, cuts, and lens key times.");
                        if fit.clicked() {
                            self.fit_camera_rail_speed(actor);
                            ui.close_menu();
                        }
                    }
                    if let Some(keys) = self.project.sequence.tracks.get_mut(&actor) {
                        if ui
                            .add_enabled(
                                keys.contains_key(&frame),
                                egui::Button::new("Delete key at playhead"),
                            )
                            .clicked()
                        {
                            keys.remove(&frame);
                            self.pose_draft = None;
                            self.dirty = true;
                            ui.close_menu();
                        }
                        if ui.button("Remove track").clicked() {
                            self.project.sequence.tracks.remove(&actor);
                            self.pose_draft = None;
                            self.dirty = true;
                            ui.close_menu();
                        }
                    } else {
                        ui.weak("Select a bound actor");
                    }
                    self.timeline_spawnable_and_crane_menu(ui, actor, frame);
                } else {
                    ui.weak("Select a bound actor");
                }
            });
        });

        // Duration can change in the toolbar above. A fitted timeline should
        // stay fitted when it grows, not become an accidental partial zoom.
        let zoomed = (range != (0, last_frame)).then_some(range);
        let last_frame = self.project.sequence.last_frame();
        range = timeline_window(zoomed, last_frame, None);
        let saved = (range != (0, last_frame)).then_some(range);
        ui.ctx().data_mut(|d| d.insert_temp(timeline_id, (saved, frame, follow)));
        let track_width = (ui.available_width() * 0.26).clamp(130., 218.);
        let (ruler, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), Sense::hover());
        let time = Rect::from_min_max(ruler.min + egui::vec2(track_width, 0.), ruler.max);
        ui.painter().rect_filled(ruler, 0., BG);
        ui.painter().text(
            ruler.left_center() + egui::vec2(6., 0.),
            egui::Align2::LEFT_CENTER,
            format!("{frame:04}  /  {last_frame:04}"),
            egui::FontId::monospace(12.),
            TEXT,
        );
        let (start, span) = range;
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-time-view-range"), range));
        let width = (time.width() - 10.).max(1.);
        let x = |f: u32| time.left() + 5. + (f as f32 - start as f32) / span as f32 * width;
        let to_frame = |p: Pos2| {
            (((p.x - time.left() - 5.) / width * span as f32).round() + start as f32)
                .clamp(start as f32, (start + span) as f32) as u32
        };
        let ruler_hit = ui.interact(time, ui.id().with("ruler"), Sense::click_and_drag());
        if ruler_hit.is_pointer_button_down_on() || ruler_hit.clicked() {
            if let Some(p) = ruler_hit.interact_pointer_pos() {
                self.seek_sequence(to_frame(p));
            }
        }
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-ruler"), time));
        let target_labels = (time.width() / 46.).max(1.) as u32;
        let raw_step = span.div_ceil(target_labels);
        let step = if raw_step < fps { raw_step.max(1) } else { raw_step.div_ceil(fps) * fps };
        for f in (start.div_ceil(step) * step..=start + span).step_by(step as usize) {
            let p = Pos2::new(x(f), time.top());
            ui.painter().line_segment(
                [p + egui::vec2(0., 18.), p + egui::vec2(0., 24.)],
                Stroke::new(1_f32, DIM),
            );
            ui.painter().text(
                p + egui::vec2(3., 3.),
                egui::Align2::LEFT_TOP,
                format!("{f:04}"),
                egui::FontId::monospace(10.),
                DIM,
            );
        }
        let mut pick = None;
        let mut scrub = None;
        let mut timing_edit = None;
        let mut key_edit = None;
        let mut curve_channel = None;
        let color = C::from_rgb(214, 59, 53);
        let playhead = x(self.transport.frame());
        ui.painter().with_clip_rect(time).line_segment(
            [Pos2::new(x(0), time.top()), Pos2::new(x(0), time.bottom())],
            Stroke::new(2_f32, C::from_rgb(65, 172, 89)),
        );
        ui.painter().with_clip_rect(time).line_segment(
            [
                Pos2::new(x(last_frame), time.top()),
                Pos2::new(x(last_frame), time.bottom()),
            ],
            Stroke::new(2_f32, color),
        );
        ui.painter().with_clip_rect(time).line_segment(
            [
                Pos2::new(playhead, time.top()),
                Pos2::new(playhead, time.bottom()),
            ],
            Stroke::new(2_f32, color),
        );
        let search = self.track_search.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("sequencer_tracks")
            .max_height((transport_rect.top() - ui.cursor().top() - ui.spacing().item_spacing.y).max(0.))
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut shown = self.camera_cut_row(ui, time, x);
                self.timeline_extra_lanes(ui, time, &x, playhead, color, &mut scrub);
                shown |= !self.project.sequence.time_dilation.is_empty()
                    || !self.project.sequence.events.is_empty();
                let audio_lanes: Vec<_> = self.project.sequence.audio_sections()
                    .map(|(lane, clip)| (lane, clip.clone())).collect();
                for (lane, clip) in audio_lanes {
                    let name = if lane == 0 { "Dialogue Audio".into() } else { format!("Audio {lane}") };
                    if !track_matches(&search, &[&name, &clip.label]) { continue; }
                    shown = true;
                    let (row, _) = ui
                        .allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::hover());
                    ui.painter().rect_filled(row, 0., BG);
                    ui.painter().text(
                        row.left_center() + egui::vec2(6., 0.),
                        egui::Align2::LEFT_CENTER,
                        &name,
                        egui::FontId::proportional(12.),
                        TEXT,
                    );
                    let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                    let section = Rect::from_min_max(
                        Pos2::new(x(clip.start) - 3., row.top() + 3.),
                        Pos2::new(
                            x(clip.end_frame(fps).min(last_frame)) + 3.,
                            row.bottom() - 3.,
                        ),
                    ).intersect(strip);
                    ui.painter()
                        .rect_filled(section, 2., if clip.enabled() { C::from_rgb(46, 103, 84) } else { DIM });
                    ui.painter()
                        .with_clip_rect(section.intersect(ui.clip_rect()))
                        .text(
                            section.left_center() + egui::vec2(4., 0.),
                            egui::Align2::LEFT_CENTER,
                            &clip.label,
                            egui::FontId::proportional(11.),
                            TEXT,
                        );
                    let hit = ui
                        .interact(section, ui.id().with(("audio-section", lane)), Sense::click())
                        .on_hover_text(format!(
                            "{} · starts at frame {:04}",
                            clip.label, clip.start
                        ));
                    if hit.clicked() {
                        scrub = Some(clip.start);
                    }
                    let p = x(self.transport.frame());
                    ui.painter().with_clip_rect(strip).line_segment(
                        [Pos2::new(p, row.top()), Pos2::new(p, row.bottom())],
                        Stroke::new(1_f32, color),
                    );
                    hit.context_menu(|ui| self.audio_clip_controls(ui, frame, lane));
                }
                for (actor, item) in self.project.actors.iter().enumerate() {
                    if (selected == Some(actor) || !item.mouth_keys.is_empty())
                        && self.project.assets[item.asset]
                        .mesh
                        .rig
                        .as_ref()
                        .is_some_and(|r| r.supports_mouth(crate::mouth::Shape::Rest))
                        && track_matches(&search, &[&item.name, "Mouth Shapes"])
                    {
                        shown = true;
                        let (row, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 22.),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(row, 0., BG);
                        ui.painter().text(
                            row.left_center() + egui::vec2(6., 0.),
                            egui::Align2::LEFT_CENTER,
                            compact_track_label(&item.name, "Mouth Shapes"),
                            egui::FontId::proportional(12.),
                            TEXT,
                        );
                        let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                        let p = x(frame);
                        ui.painter().with_clip_rect(strip).line_segment(
                            [Pos2::new(p, row.top()), Pos2::new(p, row.bottom())],
                            Stroke::new(1_f32, color),
                        );
                        for (&at, shape) in &item.mouth_keys {
                            let center = Pos2::new(x(at), row.center().y);
                            ui.painter().with_clip_rect(strip).text(
                                center,
                                egui::Align2::CENTER_CENTER,
                                if *shape == crate::mouth::Shape::Rest {
                                    "·"
                                } else {
                                    shape.label()
                                },
                                egui::FontId::monospace(12.),
                                if at == frame {
                                    C::WHITE
                                } else {
                                    C::from_rgb(110, 197, 175)
                                },
                            );
                        }
                        let hit =
                            ui.interact(strip, ui.id().with(("mouth-row", actor)), Sense::click());
                        if hit.clicked() {
                            if let Some(pos) = hit.interact_pointer_pos() {
                                scrub = Some(
                                    item.mouth_keys
                                        .keys()
                                        .copied()
                                        .filter(|&f| (x(f) - pos.x).abs() <= 6.)
                                        .min_by(|a, b| {
                                            (x(*a) - pos.x).abs().total_cmp(&(x(*b) - pos.x).abs())
                                        })
                                        .unwrap_or_else(|| to_frame(pos)),
                                );
                            }
                        }
                    }
                }
                for (actor, item) in self.project.actors.iter().enumerate() {
                    // Keep independent skeletal channels visible even on a rig without morphs.
                    for channel in std::iter::once(None).chain(item.face_bone_keys.keys().copied().map(Some)) {
                        if channel.is_none() && item.face_keys.is_empty() { continue; }
                        let label = channel.map_or("Facial Expressions", |c| c.label());
                        if !track_matches(&search, &[&item.name, label]) { continue; }
                        shown = true;
                        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::hover());
                        ui.painter().rect_filled(row, 0., BG);
                        ui.painter().text(
                            row.left_center() + egui::vec2(6., 0.), egui::Align2::LEFT_CENTER,
                            compact_track_label(&item.name, label),
                            egui::FontId::proportional(12.), TEXT,
                        );
                        let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                        let painter = ui.painter().with_clip_rect(strip);
                        let p = x(frame);
                        painter.line_segment([Pos2::new(p, row.top()), Pos2::new(p, row.bottom())], Stroke::new(1_f32, color));
                        let frames = item.face_keys.values().filter(|_| channel.is_none())
                            .chain(channel.and_then(|c| item.face_bone_keys.get(&c)))
                            .flat_map(|keys| keys.keys().copied())
                            .filter(|&at| (strip.left() - 6. ..= strip.right() + 6.).contains(&x(at)));
                        for at in frames.clone() {
                            painter.circle_filled(Pos2::new(x(at), row.center().y), 3., if at == frame { C::WHITE } else { C::from_rgb(223, 153, 221) });
                        }
                        let hit = ui.interact(strip, ui.id().with(("face-row", actor, channel)), Sense::click());
                        if let Some(pos) = hit.interact_pointer_pos().filter(|_| hit.clicked()) {
                            scrub = Some(frames.filter(|&at| (x(at) - pos.x).abs() <= 6.)
                                .min_by(|a, b| (x(*a) - pos.x).abs().total_cmp(&(x(*b) - pos.x).abs()))
                                .unwrap_or_else(|| to_frame(pos)));
                        }
                    }
                    for (&foot, keys) in &item.foot_keys {
                        if !track_matches(&search, &[&item.name, foot.label()]) { continue; }
                        shown = true;
                        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::hover());
                        ui.painter().rect_filled(row, 0., BG);
                        ui.painter().text(
                            row.left_center() + egui::vec2(6., 0.), egui::Align2::LEFT_CENTER,
                            compact_track_label(&item.name, foot.label()),
                            egui::FontId::proportional(12.), TEXT,
                        );
                        let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                        let painter = ui.painter().with_clip_rect(strip);
                        let p = x(frame);
                        painter.line_segment([Pos2::new(p, row.top()), Pos2::new(p, row.bottom())], Stroke::new(1_f32, color));
                        for (&at, key) in keys {
                            let center = Pos2::new(x(at), row.center().y);
                            if key.is_plant() {
                                painter.circle_filled(center, 3., C::from_rgb(124, 205, 241));
                            } else {
                                painter.circle_stroke(center, 3., Stroke::new(1_f32, C::from_rgb(124, 205, 241)));
                            }
                        }
                        let hit = ui.interact(strip, ui.id().with(("foot-row", actor, foot.slot())), Sense::click());
                        if let Some(pos) = hit.interact_pointer_pos().filter(|_| hit.clicked()) {
                            scrub = Some(keys.keys().copied().filter(|&at| (x(at) - pos.x).abs() <= 6.)
                                .min_by(|a, b| (x(*a) - pos.x).abs().total_cmp(&(x(*b) - pos.x).abs()))
                                .unwrap_or_else(|| to_frame(pos)));
                        }
                    }
                    for (&channel, keys) in &item.body_pose_keys {
                        if !track_matches(&search, &[&item.name, "Pose", channel.label()]) { continue; }
                        shown = true;
                        let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), Sense::hover());
                        ui.painter().rect_filled(row, 0., BG);
                        ui.painter().text(row.left_center() + egui::vec2(6., 0.), egui::Align2::LEFT_CENTER,
                            compact_track_label(&item.name, channel.label()), egui::FontId::proportional(12.), TEXT);
                        let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                        let painter = ui.painter().with_clip_rect(strip);
                        painter.line_segment(
                            [Pos2::new(x(frame), row.top()), Pos2::new(x(frame), row.bottom())],
                            Stroke::new(1_f32, color));
                        for &at in keys.keys().filter(|&&at| (strip.left()..=strip.right()).contains(&x(at))) {
                            painter.circle_filled(Pos2::new(x(at), row.center().y), 4.,
                                if at == frame { C::WHITE } else { C::from_rgb(110, 197, 175) });
                        }
                        let hit = ui.interact(strip, ui.id().with(("body-row", actor, channel)), Sense::click());
                        if let Some(pos) = hit.interact_pointer_pos().filter(|_| hit.clicked()) {
                            scrub = Some(keys.keys().copied().filter(|&at| (x(at) - pos.x).abs() <= 6.)
                                .min_by(|&a, &b| (x(a)-pos.x).abs().total_cmp(&(x(b)-pos.x).abs()))
                                .unwrap_or_else(|| to_frame(pos)));
                        }
                    }
                    if !item.left_hand_keys.is_empty() && track_matches(&search, &[&item.name, "Left Hand IK"])
                    {
                        shown = true;
                        let (row, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 22.),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(row, 0., BG);
                        ui.painter().text(
                            row.left_center() + egui::vec2(6., 0.),
                            egui::Align2::LEFT_CENTER,
                            compact_track_label(&item.name, "Left Hand IK"),
                            egui::FontId::proportional(12.),
                            TEXT,
                        );
                        let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                        ui.painter().with_clip_rect(strip).line_segment(
                            [
                                Pos2::new(x(frame), row.top()),
                                Pos2::new(x(frame), row.bottom()),
                            ],
                            Stroke::new(1_f32, color),
                        );
                        let hit =
                            ui.interact(strip, ui.id().with(("hand-row", actor)), Sense::click());
                        for &at in item.left_hand_keys.keys() {
                            if x(at) >= strip.left() && x(at) <= strip.right() {
                                ui.painter().circle_filled(
                                    Pos2::new(x(at), row.center().y),
                                    4.,
                                    if at == frame {
                                        C::WHITE
                                    } else {
                                        C::from_rgb(110, 197, 175)
                                    },
                                );
                            }
                        }
                        if let Some(pos) = hit.interact_pointer_pos().filter(|_| hit.clicked()) {
                            scrub = Some(
                                item.left_hand_keys
                                    .keys()
                                    .copied()
                                    .filter(|&f| (x(f) - pos.x).abs() <= 6.)
                                    .min_by(|&a, &b| {
                                        (x(a) - pos.x).abs().total_cmp(&(x(b) - pos.x).abs())
                                    })
                                    .unwrap_or_else(|| to_frame(pos)),
                            );
                        }
                    }
                }
                for (index, item) in self.project.actors.iter().enumerate() {
                    if !item.lens_keys.is_empty() {
                        for (label, keys) in item.lens_keys.tracks() {
                            if keys.is_empty() || !track_matches(&search, &[&item.name, "Lens", label]) {
                                continue;
                            }
                            shown = true;
                            let (row, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 22.),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(row, 0., BG);
                            ui.painter().text(
                                row.left_center() + egui::vec2(6., 0.),
                                egui::Align2::LEFT_CENTER,
                                compact_track_label(&item.name, label),
                                egui::FontId::proportional(12.),
                                TEXT,
                            );
                            let strip =
                                Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                            let hit = ui.interact(
                                strip,
                                ui.id().with(("lens-row", index, label)),
                                Sense::click(),
                            );
                            let play = x(frame);
                            ui.painter().with_clip_rect(strip).line_segment(
                                [Pos2::new(play, row.top()), Pos2::new(play, row.bottom())],
                                Stroke::new(1_f32, color),
                            );
                            for &at in keys.keys() {
                                if (strip.left()..=strip.right()).contains(&x(at)) {
                                    ui.painter().circle_filled(
                                        Pos2::new(x(at), row.center().y),
                                        4.,
                                        if at == frame {
                                            C::WHITE
                                        } else {
                                            C::from_rgb(232, 185, 116)
                                        },
                                    );
                                }
                            }
                            if let Some(pos) = hit.interact_pointer_pos().filter(|_| hit.clicked())
                            {
                                scrub = Some(
                                    keys.keys()
                                        .copied()
                                        .filter(|&f| (x(f) - pos.x).abs() <= 6.)
                                        .min_by(|&a, &b| {
                                            (x(a) - pos.x).abs().total_cmp(&(x(b) - pos.x).abs())
                                        })
                                        .unwrap_or_else(|| to_frame(pos)),
                                );
                            }
                        }
                    }
                }
                let skeletal: Vec<_> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(i, actor)| {
                        (selected == Some(*i) || !actor.animation_sections.is_empty())
                            && self.project.assets[actor.asset].mesh.rig.as_ref().is_some_and(|rig| {
                                (!rig.clips.is_empty() || rig.retarget_destination())
                                    && (track_matches(&search, &[&actor.name, "Animation"])
                                        || actor.animation_sections.iter().any(|section|
                                            rig.clips.get(section.playback.clip).is_some_and(|clip|
                                                track_matches(&search, &[&actor.name, "Animation", &clip.name]))))
                            })
                    })
                    .map(|(i, _)| i)
                    .collect();
                if search.is_empty() && self.project.sequence.tracks.is_empty() && skeletal.is_empty() {
                    ui.weak("Select an actor and click Add to animate its transform.");
                }
                for actor in skeletal {
                    shown = true;
                    ui.push_id(("skeletal", actor), |ui| {
                        self.skeletal_row(ui, time, x, actor)
                    });
                }
                for (&actor, keys) in &self.project.sequence.tracks {
                    let name = &self.project.actors[actor].name;
                    if !track_matches(&search, &[name, "Transform", "Location", "Rotation", "Scale"]) {
                        continue;
                    }
                    shown = true;
                    ui.push_id(actor, |ui| {
                        let (row, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 22.),
                            Sense::hover(),
                        );
                        let left =
                            Rect::from_min_max(row.min, Pos2::new(time.left(), row.bottom()));
                        let right = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
                        let active = selected == Some(actor);
                        ui.painter().rect_filled(
                            left,
                            0.,
                            if active {
                                C::from_rgb(18, 66, 111)
                            } else {
                                TOOL
                            },
                        );
                        let arrow = Rect::from_min_size(left.min, egui::vec2(20., row.height()));
                        let expansion = ui.id().with("transform-expand");
                        let mut expanded = ui
                            .ctx()
                            .data(|d| d.get_temp::<bool>(expansion))
                            .unwrap_or(false);
                        let toggle = ui
                            .interact(arrow, expansion, Sense::click())
                            .on_hover_text("Expand or collapse transform channels");
                        if toggle.clicked() {
                            expanded = !expanded;
                            ui.ctx().data_mut(|d| d.insert_temp(expansion, expanded));
                            pick = Some(actor);
                        }
                        #[cfg(test)]
                        if active {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new("test-transform-expand"), arrow)
                            });
                        }
                        let p = arrow.center();
                        let points = if expanded {
                            [
                                p + egui::vec2(-4., -2.),
                                p + egui::vec2(4., -2.),
                                p + egui::vec2(0., 3.),
                            ]
                        } else {
                            [
                                p + egui::vec2(-2., -4.),
                                p + egui::vec2(-2., 4.),
                                p + egui::vec2(3., 0.),
                            ]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(
                            points.to_vec(),
                            TEXT,
                            Stroke::NONE,
                        ));
                        let label =
                            Rect::from_min_max(Pos2::new(arrow.right(), left.top()), left.max);
                        ui.painter().with_clip_rect(label.shrink(2.)).text(
                            label.left_center() + egui::vec2(2., 0.),
                            egui::Align2::LEFT_CENTER,
                            format!("{}  ·  Transform", truncate(name, 22)),
                            egui::FontId::proportional(12.),
                            TEXT,
                        );
                        if ui
                            .interact(label, ui.id().with("binding"), Sense::click())
                            .clicked()
                        {
                            pick = Some(actor);
                        }
                        ui.painter().rect_filled(right, 0., BG);
                        if let (Some((&first, _)), Some((&last, _))) =
                            (keys.first_key_value(), keys.last_key_value())
                        {
                            let clip = Rect::from_min_max(
                                Pos2::new(x(first) - 4., row.top() + 3.),
                                Pos2::new(x(last) + 4., row.bottom() - 3.),
                            );
                            ui.painter().with_clip_rect(right).rect_filled(clip, 2., C::from_rgb(54, 58, 64));
                        }
                        ui.painter().with_clip_rect(right).line_segment(
                            [
                                Pos2::new(playhead, row.top()),
                                Pos2::new(playhead, row.bottom()),
                            ],
                            Stroke::new(1_f32, color),
                        );
                        for (&f, key) in keys {
                            let center = Pos2::new(x(f), row.center().y);
                            let points = [
                                egui::vec2(0., -4.),
                                egui::vec2(4., 0.),
                                egui::vec2(0., 4.),
                                egui::vec2(-4., 0.),
                            ];
                            ui.painter().with_clip_rect(right).add(egui::Shape::convex_polygon(
                                points.into_iter().map(|v| center + v).collect(),
                                if active && self.transport.frame() == f {
                                    C::WHITE
                                } else {
                                    match key.interpolation {
                                        Interpolation::Linear => DIM,
                                        Interpolation::Hold => C::from_rgb(223, 173, 79),
                                        Interpolation::EaseInOut | Interpolation::SmoothMotion => C::from_rgb(92, 186, 235),
                                        Interpolation::Bezier => C::from_rgb(245, 200, 80),
                                        Interpolation::Spline | Interpolation::SplineConstantSpeed => C::from_rgb(194, 150, 248),
                                    }
                                },
                                Stroke::NONE,
                            ));
                        }
                        let hit = ui.interact(right, ui.id().with("keys"), Sense::click());
                        let nearest = |p: Pos2| {
                            keys.keys()
                                .copied()
                                .filter(|&f| (x(f) - p.x).abs() <= 6.)
                                .min_by(|&a, &b| (x(a) - p.x).abs().total_cmp(&(x(b) - p.x).abs()))
                        };
                        if hit.clicked() {
                            if let Some(p) = hit.interact_pointer_pos() {
                                pick = Some(actor);
                                scrub = Some(nearest(p).unwrap_or_else(|| to_frame(p)));
                            }
                        }
                        let target_id = hit.id.with("interpolation-target");
                        if hit.secondary_clicked() {
                            let target = hit.interact_pointer_pos().and_then(nearest);
                            ui.ctx().data_mut(|d| d.insert_temp(target_id, target));
                        }
                        #[cfg(test)]
                        if active && keys.contains_key(&0) {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::new("test-transform-key-zero"),
                                    Pos2::new(x(0), row.center().y),
                                )
                            });
                        }
                        let target = ui
                            .ctx()
                            .data(|d| d.get_temp::<Option<u32>>(target_id))
                            .flatten();
                        if let Some((at, key)) =
                            target.and_then(|at| keys.get(&at).map(|key| (at, key)))
                        {
                            hit.context_menu(|ui| {
                                if ui.add_enabled(
                                    at != frame && !keys.contains_key(&frame),
                                    egui::Button::new(format!("Move key to frame {frame:04}")),
                                ).clicked() {
                                    key_edit = Some((actor, at, Some(frame)));
                                    ui.close_menu();
                                }
                                if ui.button("Delete Transform Key").clicked() {
                                    key_edit = Some((actor, at, None));
                                    ui.close_menu();
                                }
                                ui.separator();
                                ui.strong(format!("Outgoing interpolation · {at:04}"));
                                for (mode, label) in [
                                    (Interpolation::Linear, "Linear"),
                                    (Interpolation::Hold, "Hold"),
                                    (Interpolation::EaseInOut, "Ease In/Out"),
                                    (Interpolation::Bezier, "Bezier (Tangents)"),
                                    (Interpolation::SmoothMotion, "Smooth Motion"),
                                    (Interpolation::Spline, "Spline Position"),
                                    (Interpolation::SplineConstantSpeed, "Spline Position (Constant Speed)"),
                                ] {
                                    if mode.is_spline() && !self.project.actors[actor].is_camera() { continue; }
                                    let item =
                                        ui.selectable_label(key.interpolation == mode, label);
                                    #[cfg(test)]
                                    if mode == Interpolation::Hold {
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                egui::Id::new("test-transform-hold"),
                                                item.rect,
                                            )
                                        });
                                    }
                                    if item.clicked() {
                                        timing_edit = Some((actor, at, mode));
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                        if expanded {
                            for (channel, (label, accent)) in [
                                ("Location X", C::from_rgb(222, 98, 93)),
                                ("Location Y", C::from_rgb(112, 193, 111)),
                                ("Location Z", C::from_rgb(104, 161, 234)),
                                ("Rotation X", C::from_rgb(222, 98, 93)),
                                ("Rotation Y", C::from_rgb(112, 193, 111)),
                                ("Rotation Z", C::from_rgb(104, 161, 234)),
                                ("Uniform Scale", DIM),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let (row, _) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 18.),
                                    Sense::hover(),
                                );
                                let split = time.left();
                                let left =
                                    Rect::from_min_max(row.min, Pos2::new(split, row.bottom()));
                                let right =
                                    Rect::from_min_max(Pos2::new(split, row.top()), row.max);
                                ui.painter().rect_filled(left, 0., TOOL);
                                ui.painter().rect_filled(right, 0., BG);
                                ui.painter().text(
                                    left.left_center() + egui::vec2(26., 0.),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::proportional(11.),
                                    accent,
                                );
                                ui.painter().with_clip_rect(right).line_segment(
                                    [
                                        Pos2::new(playhead, row.top()),
                                        Pos2::new(playhead, row.bottom()),
                                    ],
                                    Stroke::new(1_f32, color),
                                );
                                for &at in keys.keys() {
                                    ui.painter().with_clip_rect(right).circle_filled(
                                        Pos2::new(x(at), row.center().y),
                                        2.5,
                                        if active && at == frame {
                                            C::WHITE
                                        } else {
                                            accent
                                        },
                                    );
                                }
                                let hit = ui
                                    .interact(
                                        left,
                                        ui.id().with(("curve-binding", channel)),
                                        Sense::click(),
                                    )
                                    .on_hover_text("Open this channel in the Curve Editor");
                                #[cfg(test)]
                                if active && channel == 0 {
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::new("test-curve-location-x"),
                                            hit.rect,
                                        )
                                    });
                                }
                                if hit.clicked() {
                                    pick = Some(actor);
                                    curve_channel = Some(channel);
                                }
                                let timeline = ui.interact(
                                    right,
                                    ui.id().with(("curve-time", channel)),
                                    Sense::click(),
                                );
                                if timeline.clicked() {
                                    if let Some(p) = timeline.interact_pointer_pos() {
                                        pick = Some(actor);
                                        scrub = Some(nearest(p).unwrap_or_else(|| to_frame(p)));
                                    }
                                }
                            }
                        }
                    });
                }
                if !shown && !search.is_empty() {
                    ui.weak("No tracks match your search.");
                }
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-track-search-matched"), shown));
            });
        if let Some(channel) = curve_channel {
            self.open_transform_curve(ui.ctx(), channel);
        }
        if let Some((actor, at, mode)) = timing_edit {
            let before = self.history_snapshot();
            if self.project.sequence.set_interpolation(actor, at, mode) {
                self.pose_draft = None;
                self.dirty = true;
                self.record_edit("Change Key Interpolation", before);
            }
        }
        if let Some((actor, at, destination)) = key_edit {
            self.retime_transform_key(actor, at, destination);
        }
        if let Some(actor) = pick {
            if self.selected_actor != Some(actor) {
                self.pose_draft = None;
            }
            self.selected_actor = Some(actor);
            self.selected_asset = Some(self.project.actors[actor].asset);
        }
        if let Some(frame) = scrub {
            self.seek_sequence(frame);
        }

        let mut footer = ui.new_child(egui::UiBuilder::new()
            .id_salt("sequencer-transport")
            .max_rect(transport_rect));
        footer.set_clip_rect(ui.clip_rect().intersect(transport_rect));
        footer.separator();
        footer.horizontal(|ui| {
            let frame = self.transport.frame();
            let edits = EditNeighbors::for_sequence(&self.project.sequence, &self.project.actors, frame);
            if transport_button(ui, "Go to start", true, -1., Marker::Bar).clicked() {
                self.seek_sequence(0);
            }
            let previous = transport_button(ui, "Previous key or section edge", edits.previous.is_some(), -1., Marker::Key);
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-prev-edit"), previous.rect));
            if previous.clicked() {
                if let Some(at) = edits.previous {
                    self.seek_sequence(at);
                }
            }
            if transport_button(ui, "Previous frame", true, -1., Marker::Step).clicked() {
                self.seek_sequence(frame.saturating_sub(1));
            }
            let playing = self.transport.playing;
            let symbol = if playing { Marker::Pause } else { Marker::None };
            let action = if playing { "Pause" } else { "Play" };
            let play = transport_button(ui, action, true, 1., symbol);
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-play"), play.rect));
            if play.clicked() {
                self.run_sequence_shortcut(super::commands::Action::SeqToggle);
            }
            if transport_button(ui, "Next frame", true, 1., Marker::Step).clicked() {
                self.seek_sequence(frame + 1);
            }
            let next = transport_button(ui, "Next key or section edge", edits.next.is_some(), 1., Marker::Key);
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-seq-next-edit"), next.rect));
            if next.clicked() {
                if let Some(at) = edits.next {
                    self.seek_sequence(at);
                }
            }
            if transport_button(ui, "Go to end", true, 1., Marker::Bar).clicked() {
                self.seek_sequence(last_frame);
            }
            if ui
                .selectable_label(self.transport.looping, "Loop")
                .clicked()
            {
                self.transport.looping = !self.transport.looping;
            }
            let mut frame = self.transport.frame();
            if ui
                .add(
                    egui::DragValue::new(&mut frame)
                        .range(0..=last_frame)
                        .prefix("Frame "),
                )
                .changed()
            {
                self.seek_sequence(frame);
            }
            ui.separator();
            ui.monospace(
                self.project
                    .sequence
                    .timecode
                    .format_smpte(self.transport.frame(), fps),
            );
        });
    }
}

#[derive(Clone, Copy)]
enum Marker {
    None,
    Bar,
    Step,
    Key,
    Pause,
}

fn transport_button(
    ui: &mut egui::Ui,
    action: &str,
    enabled: bool,
    direction: f32,
    symbol: Marker,
) -> egui::Response {
    let r = ui
        .add_enabled(
            enabled,
            egui::Button::new("").min_size(egui::vec2(24., 18.)),
        )
        .on_hover_text(action);
    let p = ui.painter();
    let center = r.rect.center();
    let point = |x: f32, y: f32| center + egui::vec2(x * direction, y);
    let color = if enabled {
        TEXT
    } else {
        DIM.gamma_multiply(0.55)
    };
    let line = |x: f32, h: f32, width: f32| {
        p.line_segment([point(x, -h), point(x, h)], Stroke::new(width, color))
    };
    if matches!(symbol, Marker::Pause) {
        line(-2., 4., 2_f32);
        line(2., 4., 2_f32);
    } else {
        let tip = if matches!(symbol, Marker::None) {
            5.
        } else {
            2.
        };
        p.add(egui::Shape::convex_polygon(
            vec![point(-4., -4.), point(tip, 0.), point(-4., 4.)],
            color,
            Stroke::NONE,
        ));
        match symbol {
            Marker::Bar => {
                line(5., 5., 1.5_f32);
            }
            Marker::Step => {
                line(4., 3., 1_f32);
            }
            Marker::Key => {
                p.add(egui::Shape::convex_polygon(
                    vec![point(5., -3.), point(8., 0.), point(5., 3.), point(2., 0.)],
                    color,
                    Stroke::NONE,
                ));
            }
            _ => {}
        }
    }
    r
}

impl Editor {
    pub(super) fn sync_dialogue_preview(&mut self) {
        let active = self.show_sequencer && !self.chrome.immersive && !self.exit_prompt
            && self.project_prompt.is_none() && self.project_request.is_none()
            && !self.show_import && self.preferences.is_none();
        let (frame, playing, shots) = if let Some((frame, playing, shots)) =
            self.shot_edit.audio_context(&self.project.sequence) {
            (frame, playing, Some(shots))
        } else { (self.transport.frame, self.transport.playing, None) };
        let active = active && (shots.is_some() || self.transport.playback_rate() == 1);
        let previous = self.dialogue_preview.error.clone();
        self.dialogue_preview.update(&self.project.root, &self.project.sequence, shots,
            frame, playing, active, std::time::Instant::now());
        if self.dialogue_preview.error != previous {
            if let Some(error) = &self.dialogue_preview.error { self.status = (false, error.clone()); }
        }
    }
}

impl Editor {
    /// Capture the selected actor's body pose layers at the playhead frame.
    pub(super) fn capture_pose_library(&mut self, actor: usize, name: &str) -> bool {
        let frame = self.transport.frame();
        let fps = self.project.sequence.fps;
        let Some(item) = self.project.actors.get(actor) else { return false };
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else { return false };
        let world = self.widget_ui.actor_transform(actor, self.actor_visual_transform(actor, item));
        let sample = item.evaluated_rig_sample(rig, frame as f32, fps, || world);
        let mut preset = crate::pose_library::PosePreset::capture(rig, &sample, item, frame);
        preset.name = if name.trim().is_empty() {
            format!("Pose {actor} @{frame:04}")
        } else { name.trim().to_owned() };
        let before = self.history_snapshot();
        if !self.project.pose_library.upsert(preset) {
            self.status = (false, "Could not capture pose: library is full or pose data is invalid.".into());
            return false;
        }
        self.transport.playing = false;
        self.dirty = true;
        self.record_edit("Capture Pose", before);
        self.status = (true, format!("Captured pose at frame {frame:04}"));
        true
    }

    /// Apply a pose preset to the actor at the playhead frame.
    pub(super) fn apply_pose_library(&mut self, index: usize, preset: &crate::pose_library::PosePreset) -> bool {
        let frame = self.transport.frame();
        let Some(item) = self.project.actors.get(index) else { return false };
        let Some(rig) = self.project.assets[item.asset].mesh.rig.as_ref() else { return false };
        let world = self.widget_ui.actor_transform(index, self.actor_visual_transform(index, item));
        let before = self.history_snapshot();
        let ok = crate::pose_library::apply(
            &mut self.project.actors[index],
            rig,
            frame,
            world,
            preset,
        );
        if !ok {
            return false;
        }
        self.transport.playing = false;
        self.dirty = true;
        self.record_edit("Apply Pose", before);
        true
    }

    /// Delete a pose preset.
    pub(super) fn delete_pose_library(&mut self, index: usize) -> bool {
        let before = self.history_snapshot();
        if index >= self.project.pose_library.poses.len() {
            return false;
        }
        self.project.pose_library.remove(index);
        self.transport.playing = false;
        self.dirty = true;
        self.record_edit("Delete Pose", before);
        true
    }

    /// Toggle the favorite star of a pose preset.
    pub(super) fn toggle_pose_favorite(&mut self, index: usize) {
        let before = self.history_snapshot();
        let library = &mut self.project.pose_library;
        library.toggle_favorite(index);
        self.transport.playing = false;
        self.dirty = true;
        self.record_edit("Toggle Favorite", before);
    }

    /// Set or clear a raw blend shape key for one slot at `frame`.
    pub(super) fn edit_raw_morph_key(&mut self, actor: usize, slot: usize, frame: u32, value: Option<f32>) -> bool {
        if frame > self.project.sequence.last_frame()
            || value.is_some_and(|v| !(0.0..=1.0).contains(&v))
            || !self.project.actors.get(actor).and_then(|a| self.project.assets.get(a.asset))
                .and_then(|a| a.mesh.rig.as_ref()).is_some_and(|r| r.supports_raw_morph(slot))
        {
            return false;
        }
        let before = self.history_snapshot();
        let keys = &mut self.project.actors[actor].raw_morph_keys;
        let changed = if let Some(v) = value {
            let track = keys.entry(slot).or_default();
            track.insert(frame, v) != Some(v)
        } else if let Some(track) = keys.get_mut(&slot) {
            let removed = track.remove(&frame).is_some();
            if track.is_empty() { keys.remove(&slot); }
            removed
        } else { false };
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Edit Raw Blend Shape", before);
        }
        changed
    }

    /// Remove every expression, mouth and raw blend shape key at `frame`.
    pub(super) fn reset_expression_keys(&mut self, actor: usize, frame: u32) -> bool {
        if frame > self.project.sequence.last_frame() {
            return false;
        }
        let before = self.history_snapshot();
        let item = &mut self.project.actors[actor];
        let mut changed = false;
        if item.mouth_keys.remove(&frame).is_some() { changed = true; }
        let faces: Vec<_> = item.face_keys.keys().copied().collect();
        for face in faces {
            if let Some(keys) = item.face_keys.get_mut(&face) {
                if keys.remove(&frame).is_some() {
                    changed = true;
                    if keys.is_empty() { item.face_keys.remove(&face); }
                }
            }
        }
        let slots: Vec<usize> = item.raw_morph_keys.keys().copied().collect();
        for slot in slots {
            if let Some(keys) = item.raw_morph_keys.get_mut(&slot) {
                if keys.remove(&frame).is_some() {
                    changed = true;
                    if keys.is_empty() { item.raw_morph_keys.remove(&slot); }
                }
            }
        }
        let channels: Vec<_> = item.face_bone_keys.keys().copied().collect();
        for channel in channels {
            if let Some(keys) = item.face_bone_keys.get_mut(&channel) {
                if keys.remove(&frame).is_some() {
                    changed = true;
                    if keys.is_empty() { item.face_bone_keys.remove(&channel); }
                }
            }
        }
        if changed {
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Reset Expression at Playhead", before);
        }
        changed
    }

    /// Capture and browse named project-local poses.
    pub(super) fn pose_library_menu(&mut self, ui: &mut egui::Ui, actor: usize) {
        let id = ui.id().with("pose-library-state");
        let (mut name, mut filter, mut favorites): (String, String, bool) = ui.ctx().data(|data| data.get_temp(id)).unwrap_or_default();
        ui.label("Pose Library");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut name).hint_text("New pose name")
                .char_limit(crate::pose_library::MAX_POSE_NAME).desired_width(148.));
            if ui.button("Save Pose").on_hover_text("Save the selected avatar's editable pose at the playhead. Reuse a name to replace that pose.").clicked()
                && self.capture_pose_library(actor, &name) {
                name.clear();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Find a pose").desired_width(132.));
            ui.checkbox(&mut favorites, "Favorites");
        });
        ui.ctx().data_mut(|data| data.insert_temp(id, (name, filter.clone(), favorites)));
        ui.separator();
        let filter = filter.trim().to_lowercase();
        let presets = self.project.pose_library.poses.clone();
        if presets.is_empty() {
            ui.weak("No poses yet.");
            return;
        }
        let mut shown = false;
        egui::ScrollArea::vertical().id_salt("pose-library-rows").max_height(230.).show(ui, |ui| {
            for (index, preset) in presets.iter().enumerate() {
                if (favorites && !preset.favorite) || !preset.name.to_lowercase().contains(&filter) { continue; }
                shown = true;
                ui.push_id(("pose-library", index), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let star = if preset.favorite { "★" } else { "☆" };
                        if ui.button(star).on_hover_text("Toggle favorite").clicked() {
                            self.toggle_pose_favorite(index);
                        }
                        ui.label(&preset.name);
                        if ui.button("Apply").clicked() {
                            let applied = self.apply_pose_library(actor, preset);
                            self.status = (applied, if applied {
                                format!("Applied pose: {}", preset.name)
                            } else {
                                "The pose could not be applied to this rig.".into()
                            });
                        }
                        if ui.small_button("Delete").clicked() {
                            self.delete_pose_library(index);
                        }
                    });
                });
            }
        });
        if !shown { ui.weak("No matching poses."); }
    }

    /// Raw blend shape list with drag values plus a playhead reset.
    pub(super) fn blend_shapes_menu(&mut self, ui: &mut egui::Ui, actor: usize, frame: u32) {
        let Some(rig) = self.project.actors.get(actor)
            .and_then(|a| self.project.assets.get(a.asset))
            .and_then(|a| a.mesh.rig.as_ref()) else {
            ui.weak("Select a rigged actor.");
            return;
        };
        let names = rig.raw_names.clone();
        if names.is_empty() {
            ui.weak("No raw blend shapes imported.");
            return;
        }
        let values: Vec<f32> = (0..names.len())
            .map(|slot| match self.project.actors[actor].raw_morph_keys.get(&slot) {
                Some(keys) => crate::mouth::sample_raw(keys, frame as f32),
                None => 0.,
            })
            .collect();
        for (slot, name) in names.into_iter().enumerate() {
            let value = values[slot];
            ui.push_id(("raw-blendshape", slot), |ui| {
                ui.horizontal(|ui| {
                    ui.label(name);
                    let mut value = value;
                    let input = ui.add(
                        egui::DragValue::new(&mut value)
                            .range(0.0..=1.0)
                            .speed(0.02)
                            .max_decimals(3),
                    );
                    if input.changed() {
                        let _ = self.edit_raw_morph_key(actor, slot, frame, Some(value));
                    }
                });
            });
        }
        if ui.button("Reset at playhead").on_hover_text("Clear mouth, expression and raw blend shape keys at this frame.").clicked() {
            self.reset_expression_keys(actor, frame);
        }
    }
}

#[test]
#[ignore = "native graphics adapter for the foot plant menu"]
fn heel_strike_authored_from_landscape_then_undone_and_reopened() -> anyhow::Result<()> {
    use crate::{pose_ik::{Foot, FootKey}, rig::Rig};
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("shoe.vrm");
    Rig::test_groundable_avatar(&path)?;
    let mut project = Project::create(dir.path(), "Heel strike menu")?;
    let asset = project.import(&path)?;
    let id = project.place(asset)?;
    project.actors[id].position.y = -1.365;
    project.create_terrain_with_record(Some(crate::landscape::TerrainRecord::flat()))?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let foot = Foot::Left;
    app.seek_sequence(6);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 600.))),
            events, ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| {
            app.foot_plants_menu(ui, id, 6, Some(foot));
        }); });
    };
    for _ in 0..2 { draw(&mut app, vec![]); }
    let control = egui::Id::new(("test-key-heel-strike", foot.slot()));
    let pos = ctx.data(|d| d.get_temp::<Rect>(control)).unwrap().center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }]);
    }
    let key = app.project.actors[id].foot_keys.get(&foot).and_then(|keys| keys.get(&6)).copied();
    assert!(matches!(key, Some(FootKey::HeelStrike { degrees, frames: 4, .. }) if degrees == 18.), "{:?}", app.status);
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(app.project.actors[id].foot_keys.is_empty());
    app.run_command(&ctx, super::commands::Action::Redo);
    app.project.save()?;
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(Some(reopened.actors[id].foot_keys[&foot][&6]), key);
    Ok(())
}

#[test]
#[ignore = "requires native wgpu for the audio lane editor"]
fn audio_lane_editor_mute_undo_and_save_reopen() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("layer.wav");
    std::fs::write(&wav, crate::audio::fixture_wave())?;
    let mut app = Editor::from_project(Viewport::new(&gpu), crate::project::Project::open(dir.path())?)?;
    app.import_audio_lane(&wav, 3, true);
    assert!(app.project.sequence.dialogue.is_none());
    assert_eq!(app.project.sequence.audio_layers[0].start, 3);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.audio_clip_controls(ui, 7, 1));
        });
    };
    let click = |app: &mut Editor, target: &str| {
        for _ in 0..2 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new((target, 1usize)))).unwrap().center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    click(&mut app, "test-audio-mute");
    assert!(!app.project.sequence.audio_layers[0].muted, "edits stay in the draft until Apply");
    click(&mut app, "test-audio-apply");
    assert!(app.project.sequence.audio_layers[0].muted);
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(!app.project.sequence.audio_layers[0].muted);
    app.run_command(&ctx, super::commands::Action::Redo);
    assert!(app.save());
    let reopened = crate::project::Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.sequence.audio_layers, app.project.sequence.audio_layers);
    assert!(reopened.sequence.audio_layers[0].muted);
    assert!(crate::audio::render_mix(&reopened.root, &reopened.sequence, false, 0, 5)?.is_none());
    Ok(())
}

#[cfg(all(test, target_os = "windows"))]
#[test]
#[ignore = "requires native wgpu and opens the default Windows audio device"]
fn dialogue_audio_ui_play_pause_seek_hide_and_switch() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("dialogue.wav");
    std::fs::write(&wav, crate::audio::fixture_wave())?;
    let mut app = Editor::from_project(Viewport::new(&gpu), crate::project::Project::open(dir.path())?)?;
    app.show_sequencer = true;
    app.import_dialogue(&wav, 0);
    let ctx = egui::Context::default();
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.,600.))), events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.dialogue_menu(ui, 0));
        });
    };
    draw(&mut app, vec![]);
    let click = |app: &mut Editor, id: &str| {
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).unwrap().center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
        }
    };
    app.run_sequence_shortcut(super::commands::Action::SeqPlay);
    app.sync_dialogue_preview();
    assert!(app.dialogue_preview.error.is_none(), "{:?}", app.dialogue_preview.error);
    assert!(app.dialogue_preview.output_is_open());
    click(&mut app, "test-dialogue-preview");
    app.sync_dialogue_preview();
    assert!(!app.dialogue_preview.output_is_open());
    click(&mut app, "test-dialogue-preview");
    app.sync_dialogue_preview();
    assert!(app.dialogue_preview.output_is_open());
    app.run_sequence_shortcut(super::commands::Action::SeqPause);
    app.sync_dialogue_preview();
    assert!(!app.dialogue_preview.output_is_open());
    app.seek_sequence(1); app.sync_dialogue_preview();
    assert!(app.dialogue_preview.output_is_open());
    app.toggle_sequencer(); app.sync_dialogue_preview();
    assert!(!app.dialogue_preview.output_is_open());
    app.toggle_sequencer();
    app.run_sequence_shortcut(super::commands::Action::SeqPlay); app.sync_dialogue_preview();
    assert!(app.dialogue_preview.output_is_open());
    app.finish_project_switch(None);
    assert!(!app.dialogue_preview.output_is_open());
    Ok(())
}

#[test]
#[ignore = "native graphics adapter for the foot plant menu"]
fn toe_roll_authored_from_the_foot_plant_menu_and_undone() -> anyhow::Result<()> {
    use crate::{pose_ik::{Foot, FootKey}, rig::Rig};
    use glam::Quat;
    let state = super::tests::offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("foot.vrm");
    Rig::test_toed_avatar(&path)?;
    let mut project = Project::create(dir.path(), "Toe roll menu")?;
    let asset = project.import(&path)?;
    let id = project.place(asset)?;
    let foot = Foot::Left;
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.show_sequencer = true;
    app.seek_sequence(6);
    let plant = FootKey::Grounded {
        position: Vec3::new(0.24, 1.18, 0.15), rotation: Quat::IDENTITY, toe_local: Quat::IDENTITY,
    };
    assert!(app.edit_foot_plant(id, foot, 0, Some(plant)));
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 600.))),
            events, ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| {
            app.foot_plants_menu(ui, id, 6, Some(foot));
        }); });
    };
    for _ in 0..2 { draw(&mut app, vec![]); }
    let control = egui::Id::new(("test-key-toe-roll", foot.slot()));
    let pos = ctx.data(|d| d.get_temp::<Rect>(control)).unwrap().center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }]);
    }
    let keys = &app.project.actors[id].foot_keys[&foot];
    assert_eq!(keys[&0], plant);
    assert!(matches!(keys[&6], FootKey::ToeRoll { degrees, frames: 4, .. } if degrees == 30.));
    app.run_command(&ctx, super::commands::Action::Undo);
    assert_eq!(app.project.actors[id].foot_keys[&foot].len(), 1);
    assert_eq!(app.project.actors[id].foot_keys[&foot][&0], plant);
    Ok(())
}

#[test]
#[ignore = "requires native wgpu for the audio lane editor"]
fn audio_trim_playhead_controls_undo_and_reload() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("test-signal.wav");
    let original = crate::audio::fixture_wave();
    std::fs::write(&wav, &original)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), crate::project::Project::open(dir.path())?)?;
    app.import_audio_lane(&wav, 3, true);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, frame, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(880., 650.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.audio_clip_controls(ui, frame, 1));
        });
    };
    let click = |app: &mut Editor, frame, target: &str| {
        for _ in 0..2 { draw(app, frame, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new((target, 1usize)))).unwrap().center();
        for pressed in [true, false] {
            draw(app, frame, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    let old = app.project.sequence.audio_layers[0].clone();
    click(&mut app, 4, "test-audio-trim-start");
    click(&mut app, 5, "test-audio-trim-end");
    assert_eq!(app.project.sequence.audio_layers[0], old, "draft does not change timeline yet");
    click(&mut app, 5, "test-audio-apply");
    let saved = app.project.sequence.audio_layers[0].clone();
    assert_eq!((saved.start, saved.end_frame(24)), (4, 5));
    assert_eq!((saved.edits.trim_in, saved.edits.trim_tail), (2000, 800));
    assert_eq!(std::fs::read(saved.media_path(&app.project.root))?, original);
    app.run_command(&ctx, super::commands::Action::Undo);
    assert_eq!(app.project.sequence.audio_layers[0], old);
    app.run_command(&ctx, super::commands::Action::Redo);
    assert!(app.save());
    let reopened = crate::project::Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.sequence.audio_layers, [saved]);
    Ok(())
}

#[cfg(test)]
mod edit_navigation_tests {
    use super::*;

    #[test]
    fn timeline_window_respects_manual_pans_and_reveals_jumps() {
        let zoom = Some((100, 24));
        assert_eq!(timeline_window(None, 1439, Some(700)), (0, 1439));
        assert_eq!(timeline_window(zoom, 239, None), (100, 24));
        assert_eq!(timeline_window(zoom, 239, Some(124)), (100, 24));
        assert_eq!(timeline_window(zoom, 239, Some(125)), (113, 24));
        assert_eq!(timeline_window(zoom, 239, Some(239)), (215, 24));
        assert_eq!(timeline_window(zoom, 239, Some(0)), (0, 24));
        assert_eq!(timeline_window(zoom, 1, None), (0, 1));
    }

    #[test]
    fn edit_neighbors_include_face_right_hand_and_rail_without_transform_tracks() -> anyhow::Result<()> {
        use crate::project::SceneActorKind;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let actor = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(4, actor, &project.actors)?;
        project.actors[actor].raw_morph_keys.entry(0).or_default().insert(12, 0.5);
        project.actors[actor].right_hand_keys.insert(20, Vec3::X);
        project.sequence.rail_tracks.entry(actor).or_default().insert(28, 0.5);
        project.sequence.time_dilation.insert(36, 0.5);
        let audio_path = dir.path().join("Navigation.wav");
        std::fs::write(&audio_path, crate::audio::fixture_wave())?;
        let audio = crate::audio::Dialogue::import(&project.root, &audio_path, 42)?;
        let audio_end = audio.end_frame(project.sequence.fps);
        project.sequence.dialogue = Some(audio);
        let edits = |at| EditNeighbors::for_sequence(&project.sequence, &project.actors, at);
        assert_eq!(edits(0), EditNeighbors { previous: None, next: Some(4) });
        assert_eq!(edits(12), EditNeighbors { previous: Some(4), next: Some(20) });
        assert_eq!(edits(20), EditNeighbors { previous: Some(12), next: Some(28) });
        assert_eq!(edits(28), EditNeighbors { previous: Some(20), next: Some(36) });
        assert_eq!(edits(36), EditNeighbors { previous: Some(28), next: Some(42) });
        assert_eq!(edits(42), EditNeighbors { previous: Some(36), next: Some(audio_end) });
        assert_eq!(edits(audio_end), EditNeighbors { previous: Some(42), next: None });
        assert!(project.sequence.tracks.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn sequencer_footer_steps_between_camera_cuts_without_a_selected_actor() -> anyhow::Result<()> {
        use super::super::tests::offscreen_gpu;
        use crate::project::SceneActorKind;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(12, camera, &project.actors)?;
        project.sequence.set_cut(28, camera, &project.actors)?;
        let gpu = offscreen_gpu()?;
        eprintln!("Sequencer navigation adapter: {:?}", gpu.adapter.get_info());
        let mut editor = Editor::from_project(Viewport::new(&gpu), project)?;
        editor.selected_actor = None;
        let ctx = egui::Context::default();
        let draw = |editor: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200., 360.))),
                events,
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| editor.sequencer_body(ui));
            });
        };
        let click = |editor: &mut Editor, name| {
            let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name))).unwrap().center();
            for pressed in [true, false] {
                draw(editor, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
            draw(editor, vec![]);
        };
        draw(&mut editor, vec![]);
        draw(&mut editor, vec![]);
        click(&mut editor, "test-seq-next-edit");
        assert_eq!(editor.transport.frame(), 12);
        draw(&mut editor, vec![
            egui::Event::PointerMoved(Pos2::new(500., 160.)),
            egui::Event::Key {
                key: egui::Key::Period,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert_eq!(editor.transport.frame(), 28);
        draw(&mut editor, vec![]);
        click(&mut editor, "test-seq-prev-edit");
        assert_eq!(editor.transport.frame(), 12);
        assert!(editor.project.sequence.tracks.is_empty());
        assert!(editor.selected_actor.is_none());

        click(&mut editor, "test-time-view-menu");
        click(&mut editor, "test-time-view-1s");
        click(&mut editor, "test-seq-next-edit");
        assert_eq!(editor.transport.frame(), 28);
        let range = ctx.data(|d| d.get_temp::<(u32, u32)>(egui::Id::new("test-time-view-range")));
        assert_eq!(range, Some((16, 24)));
        click(&mut editor, "test-seq-rate-menu");
        click(&mut editor, "test-seq-rate-60");
        assert_eq!(editor.project.sequence.fps, 60);
        assert_eq!(editor.project.sequence.cut_at(28), Some(camera));
        editor.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert_eq!(editor.project.sequence.fps, 24);
        editor.run_command(&ctx, crate::editor::commands::Action::Redo);
        assert_eq!(editor.project.sequence.fps, 60);
        assert!(editor.save());
        assert_eq!(Project::open_existing(dir.path())?.sequence.fps, 60);
        Ok(())
    }
}
