//! Phase 3 Sequencer Authoring Extensions:
//! - Multi-Track Dope Sheet & Keyframe Retiming (#46)
//! - Time Dilation Track (#46)
//! - Full IK Camera Crane Solver (#47)
//! - Sequencer Events & Shot-Scoped Spawnables (#49)
//! - SMPTE Timecode & Genlock Settings (#58)

use super::*;
use crate::project::{CameraCrane, SceneActor};
use crate::sequence::{GenlockSource, Pose, SequenceEvent, SequenceEventAction};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(in crate::editor) struct DopeSheetUi {
    pub(in crate::editor) open: bool,
    pub(in crate::editor) sel_start: u32,
    pub(in crate::editor) sel_end: u32,
    pub(in crate::editor) shift_frames: i32,
    pub(in crate::editor) scale_factor: f32,
    pub(in crate::editor) snap_step: u32,
    pub(in crate::editor) time_dilation_val: f32,
    pub(in crate::editor) event_name: String,
    pub(in crate::editor) event_action: SequenceEventAction,
    pub(in crate::editor) event_target_actor: Option<usize>,
    pub(in crate::editor) event_arg: String,
    pub(in crate::editor) crane_ik_target: Option<usize>,
    pub(in crate::editor) crane_ik_standoff: f32,
    pub(in crate::editor) crane_ik_telescope: bool,
    pub(in crate::editor) last_event_frame: Option<u32>,
}

impl Default for DopeSheetUi {
    fn default() -> Self {
        Self {
            open: false,
            sel_start: 0,
            sel_end: 120,
            shift_frames: 0,
            scale_factor: 1.,
            snap_step: 1,
            time_dilation_val: 1.,
            event_name: "Cue".into(),
            event_action: SequenceEventAction::LogMessage,
            event_target_actor: None,
            event_arg: String::new(),
            crane_ik_target: None,
            crane_ik_standoff: 2.5,
            crane_ik_telescope: true,
            last_event_frame: None,
        }
    }
}

fn retime_lane<V>(
    keys: &mut BTreeMap<u32, V>,
    range: std::ops::RangeInclusive<u32>,
    map_frame: impl Fn(u32) -> u32,
    apply: bool,
) -> Result<bool, u32> {
    let mut moved = Vec::new();
    let mut occupied = std::collections::BTreeSet::new();
    for (&old, _) in keys.range(range.clone()) {
        let new = map_frame(old);
        if (!range.contains(&new) && keys.contains_key(&new)) || !occupied.insert(new) {
            return Err(new);
        }
        if old != new {
            moved.push((old, new));
        }
    }
    let changed = !moved.is_empty();
    if apply {
        // Vacate every moving key before inserting any of them; shifts may
        // legitimately land on a key that is itself moving out of the way.
        let values: Vec<_> = moved
            .into_iter()
            .map(|(old, new)| (new, keys.remove(&old).expect("planned source key")))
            .collect();
        keys.extend(values);
    }
    Ok(changed)
}

pub(in crate::editor) fn retime_sequence_range(
    project: &mut Project,
    start: u32,
    end: u32,
    shift: i32,
    scale: f32,
    snap_step: u32,
) -> Result<bool, String> {
    let last = project.sequence.last_frame();
    if start > end || end > last || !scale.is_finite() || scale <= 0. {
        return Err("Invalid retime range or scale".into());
    }
    let step = u64::from(snap_step.max(1));
    let mapper = |f: u32| -> u32 {
        let shifted = (f64::from(start) + f64::from(f - start) * f64::from(scale)
            + f64::from(shift)).round().clamp(0., f64::from(u32::MAX)) as u64;
        let snapped = ((shifted + step / 2) / step) * step;
        snapped.min(u64::from(last)) as u32
    };

    let mut changed = false;
    // A read-only preflight across all affected lanes must succeed before
    // any lane is mutated. Collisions are lane-local, not actor- or shot-wide.
    for apply in [false, true] {
        macro_rules! lane {
            ($keys:expr, $name:expr) => {
                changed |= retime_lane($keys, start..=end, mapper, apply)
                    .map_err(|frame| format!("Retime cancelled: {} has two keys at frame {frame}", $name))?;
            };
        }
        for (&actor, keys) in &mut project.sequence.tracks {
            lane!(keys, format!("Transform (actor #{actor})"));
        }
        for (&actor, keys) in &mut project.sequence.curve_tangents {
            lane!(keys, format!("Curve Tangents (actor #{actor})"));
        }
        for (&actor, keys) in &mut project.sequence.rail_tracks {
            lane!(keys, format!("Rail (actor #{actor})"));
        }
        lane!(&mut project.sequence.time_dilation, "Time Dilation");
        lane!(&mut project.sequence.events, "Events");
        for actor in &mut project.actors {
            lane!(&mut actor.mouth_keys, format!("{} · Mouth", actor.name));
            for (channel, track) in &mut actor.face_keys {
                lane!(track, format!("{} · Expression {channel:?}", actor.name));
            }
            for (channel, track) in &mut actor.body_pose_keys {
                lane!(track, format!("{} · Body Pose {channel:?}", actor.name));
            }
            for (channel, track) in &mut actor.face_bone_keys {
                lane!(track, format!("{} · Face Bone {channel:?}", actor.name));
            }
            actor.lens_keys.try_each_track_mut(|name, keys| {
                lane!(keys, format!("{} · {name}", actor.name));
                Ok::<_, String>(())
            })?;
        }
        if !changed {
            break;
        }
    }
    Ok(changed)
}

impl Editor {
    pub(in crate::editor) fn tick_sequence_events(&mut self) {
        if !self.show_sequencer || !self.transport.playing {
            self.dope_sheet.last_event_frame = None;
            return;
        }
        let current = self.transport.frame();
        if self.dope_sheet.last_event_frame == Some(current) {
            return;
        }
        let prev = self.dope_sheet.last_event_frame.unwrap_or(current);
        self.dope_sheet.last_event_frame = Some(current);

        let range = if current >= prev {
            (prev..=current).collect::<Vec<_>>()
        } else {
            vec![current]
        };
        let mut actions = Vec::new();
        for f in range {
            if let Some(list) = self.project.sequence.events.get(&f) {
                for ev in list {
                    actions.push((f, ev.clone()));
                }
            }
        }
        for (f, ev) in actions {
            match ev.action {
                SequenceEventAction::LogMessage => {
                    self.status = (
                        true,
                        format!("[Event @{f:04}] {}: {}", ev.name, ev.arg),
                    );
                }
                SequenceEventAction::ShowActor => {
                    if let Some(a) = ev.actor.and_then(|i| self.project.actors.get_mut(i)) {
                        a.visible = true;
                    }
                }
                SequenceEventAction::HideActor => {
                    if let Some(a) = ev.actor.and_then(|i| self.project.actors.get_mut(i)) {
                        a.visible = false;
                    }
                }
                SequenceEventAction::ToggleVisibility => {
                    if let Some(a) = ev.actor.and_then(|i| self.project.actors.get_mut(i)) {
                        a.visible = !a.visible;
                    }
                }
                SequenceEventAction::ConsoleCommand => {
                    let res = self.execute_console_var(&ev.arg);
                    self.status = (res.0, format!("[Event @{f:04}] {}", res.1));
                }
                SequenceEventAction::TriggerBlueprint => {
                    self.status = (
                        true,
                        format!("[Event @{f:04}] Blueprint trigger '{}'", ev.name),
                    );
                }
            }
        }
    }

    pub(in crate::editor) fn timeline_dope_toolbar_controls(
        &mut self,
        ui: &mut egui::Ui,
        frame: u32,
        selected: Option<usize>,
    ) {
        let dope = ui.selectable_label(self.dope_sheet.open, "Dope Sheet");
        if dope.clicked() {
            self.dope_sheet.open = !self.dope_sheet.open;
        }
        ui.menu_button("Events & Dilate", |ui| {
            ui.strong(format!("Time Dilation at {frame:04}"));
            let cur = self.project.sequence.time_dilation_at(frame as f32);
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.dope_sheet.time_dilation_val)
                        .range(0.05..=8.0)
                        .speed(0.05)
                        .prefix("Speed ")
                        .suffix("x"),
                );
                if ui.button("Key Speed").clicked() {
                    let before = self.history_snapshot();
                    self.project
                        .sequence
                        .time_dilation
                        .insert(frame, self.dope_sheet.time_dilation_val.clamp(0.05, 8.0));
                    self.dirty = true;
                    self.record_edit("Key Time Dilation", before);
                }
                if ui
                    .add_enabled(
                        self.project.sequence.time_dilation.contains_key(&frame),
                        egui::Button::new("Remove"),
                    )
                    .clicked()
                {
                    let before = self.history_snapshot();
                    self.project.sequence.time_dilation.remove(&frame);
                    self.dirty = true;
                    self.record_edit("Remove Time Dilation Key", before);
                }
            });
            ui.weak(format!("Current evaluated speed: {cur:.2}x (Dilated frame {:.1})", self.project.sequence.dilated_frame(frame as f32)));
            ui.separator();

            ui.strong(format!("Sequencer Event at {frame:04}"));
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.dope_sheet.event_name)
                        .desired_width(120.),
                );
            });
            egui::ComboBox::from_id_salt("seq-event-action")
                .selected_text(self.dope_sheet.event_action.label())
                .show_ui(ui, |ui| {
                    for act in SequenceEventAction::ALL {
                        ui.selectable_value(&mut self.dope_sheet.event_action, act, act.label());
                    }
                });
            ui.horizontal(|ui| {
                ui.label("Arg / Cmd");
                ui.add(
                    egui::TextEdit::singleline(&mut self.dope_sheet.event_arg)
                        .desired_width(160.),
                );
            });
            if ui.button("+ Add Event Key").clicked() {
                let name = self.dope_sheet.event_name.trim().to_owned();
                if !name.is_empty() {
                    let before = self.history_snapshot();
                    self.project
                        .sequence
                        .events
                        .entry(frame)
                        .or_default()
                        .push(SequenceEvent {
                            name,
                            action: self.dope_sheet.event_action,
                            actor: self.dope_sheet.event_target_actor.or(selected),
                            arg: self.dope_sheet.event_arg.clone(),
                        });
                    self.dirty = true;
                    self.record_edit("Add Sequencer Event", before);
                }
            }
            if let Some(list) = self.project.sequence.events.get(&frame) {
                ui.weak(format!("{} event(s) on this frame", list.len()));
                if ui.small_button("Clear Events at Frame").clicked() {
                    let before = self.history_snapshot();
                    self.project.sequence.events.remove(&frame);
                    self.dirty = true;
                    self.record_edit("Remove Sequencer Events", before);
                }
            }

            ui.separator();
            ui.strong("SMPTE Timecode & Genlock");
            ui.checkbox(&mut self.project.sequence.timecode.drop_frame, "Drop Frame (NTSC ;)");
            ui.horizontal(|ui| {
                ui.label("Start Offset");
                if ui
                    .add(egui::DragValue::new(
                        &mut self.project.sequence.timecode.start_frame_offset,
                    ))
                    .changed()
                {
                    self.dirty = true;
                }
            });
            let mut gen = self.project.sequence.timecode.genlock_source;
            egui::ComboBox::from_id_salt("seq-genlock-src")
                .selected_text(gen.label())
                .show_ui(ui, |ui| {
                    for g in GenlockSource::ALL {
                        ui.selectable_value(&mut gen, g, g.label());
                    }
                });
            if gen != self.project.sequence.timecode.genlock_source {
                self.project.sequence.timecode.genlock_source = gen;
                self.dirty = true;
            }
        });
    }

    pub(in crate::editor) fn timeline_spawnable_and_crane_menu(
        &mut self,
        ui: &mut egui::Ui,
        actor: usize,
        frame: u32,
    ) {
        ui.separator();
        ui.strong("Shot Scope (Spawnable #49)");
        let is_spawnable = self.project.actors[actor].world.spawn_window.is_some();
        if is_spawnable {
            let [mut s, mut e] = self.project.actors[actor]
                .world
                .spawn_window
                .unwrap_or([0, self.project.sequence.last_frame()]);
            let last = self.project.sequence.last_frame();
            ui.horizontal(|ui| {
                ui.small("Active Frames");
                let cs = ui.add(egui::DragValue::new(&mut s).range(0..=last)).changed();
                let ce = ui.add(egui::DragValue::new(&mut e).range(s..=last)).changed();
                if cs || ce {
                    let before = self.history_snapshot();
                    self.project.actors[actor].world.spawn_window = Some([s.min(e), e.max(s)]);
                    self.dirty = true;
                    self.record_edit("Edit Spawnable Range", before);
                }
            });
            if ui.button("Convert back to Possessable").clicked() {
                let before = self.history_snapshot();
                self.project.actors[actor].world.spawn_window = None;
                self.dirty = true;
                self.record_edit("Convert to Possessable", before);
                ui.close_menu();
            }
        } else if ui.button("Convert to Shot Spawnable").clicked() {
            let before = self.history_snapshot();
            let last = self.project.sequence.last_frame();
            let end = (frame + 60).min(last);
            self.project.actors[actor].world.spawn_window = Some([frame, end]);
            self.dirty = true;
            self.record_edit("Convert to Spawnable", before);
            ui.close_menu();
        }

        if let Some(SceneActor::CineCamera(_)) = self.project.actors[actor].scene {
            ui.separator();
            ui.strong("Camera Rig Crane IK (#47)");
            let target_label = self
                .dope_sheet
                .crane_ik_target
                .and_then(|i| self.project.actors.get(i))
                .map_or("Viewport Look Target", |a| a.name.as_str());
            egui::ComboBox::from_id_salt("crane-ik-target")
                .selected_text(target_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.dope_sheet.crane_ik_target, None, "Viewport Look Target");
                    for (idx, a) in self.project.actors.iter().enumerate() {
                        if idx != actor {
                            ui.selectable_value(&mut self.dope_sheet.crane_ik_target, Some(idx), &a.name);
                        }
                    }
                });
            ui.horizontal(|ui| {
                ui.small("Standoff");
                ui.add(egui::DragValue::new(&mut self.dope_sheet.crane_ik_standoff).range(0.2..=50.).speed(0.1));
                ui.checkbox(&mut self.dope_sheet.crane_ik_telescope, "Telescope Boom");
            });
            if ui.button("Solve & Key Crane IK at Playhead").clicked() {
                self.solve_crane_ik_at_frame(actor, frame);
                ui.close_menu();
            }
        }
    }

    pub(in crate::editor) fn solve_crane_ik_at_frame(&mut self, camera_idx: usize, frame: u32) {
        let Some(SceneActor::CineCamera(mut cam)) = self.project.actors[camera_idx].scene else {
            return;
        };
        let base_world = self.actor_visual_transform(camera_idx, &self.project.actors[camera_idx]);
        let (head_target, look_target) = if let Some(target_idx) = self.dope_sheet.crane_ik_target {
            if let Some(t_actor) = self.project.actors.get(target_idx) {
                let tw = self.actor_visual_transform(target_idx, t_actor).w_axis.truncate();
                let to_base = (base_world.w_axis.truncate() - tw).normalize_or_zero();
                let offset = if to_base.length_squared() > 0.1 {
                    to_base * self.dope_sheet.crane_ik_standoff
                } else {
                    Vec3::Z * self.dope_sheet.crane_ik_standoff
                };
                (tw + offset + Vec3::Y * 0.6, Some(tw + Vec3::Y * 0.6))
            } else {
                (self.camera.eye(), Some(self.camera.target))
            }
        } else {
            (self.camera.eye(), Some(self.camera.target))
        };
        let base_crane = cam.crane.unwrap_or_else(CameraCrane::default);
        let solved = base_crane.solve_ik(
            base_world,
            head_target,
            look_target,
            self.dope_sheet.crane_ik_telescope,
        );
        let before = self.history_snapshot();
        cam.crane = Some(solved);
        self.project.actors[camera_idx].scene = Some(SceneActor::CineCamera(cam));
        let keys = &mut self.project.actors[camera_idx].lens_keys;
        keys.crane_mast.insert(frame, solved.mast_height_m);
        keys.crane_boom_length.insert(frame, solved.boom_length_m);
        keys.crane_boom_yaw.insert(frame, solved.boom_yaw_deg);
        keys.crane_boom_pitch.insert(frame, solved.boom_pitch_deg);
        keys.crane_head_yaw.insert(frame, solved.head_yaw_deg);
        keys.crane_head_pitch.insert(frame, solved.head_pitch_deg);
        self.dirty = true;
        self.record_edit("Solve Camera Crane IK", before);
        self.status = (
            true,
            format!(
                "Solved Crane IK @{frame:04}: boom {:.2}m, yaw {:.1}°, pitch {:.1}°",
                solved.boom_length_m, solved.boom_yaw_deg, solved.boom_pitch_deg
            ),
        );
    }

    pub(in crate::editor) fn timeline_extra_lanes(
        &mut self,
        ui: &mut egui::Ui,
        time: Rect,
        x: &impl Fn(u32) -> f32,
        playhead: f32,
        color: C,
        scrub: &mut Option<u32>,
    ) {
        if !self.project.sequence.time_dilation.is_empty() {
            let (row, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
            let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
            ui.painter().rect_filled(row, 0., BG);
            ui.painter().text(
                row.left_center() + egui::vec2(6., 0.),
                egui::Align2::LEFT_CENTER,
                "Time Dilation",
                egui::FontId::proportional(11.),
                C::from_rgb(245, 200, 80),
            );
            ui.painter().with_clip_rect(strip).line_segment(
                [Pos2::new(playhead, row.top()), Pos2::new(playhead, row.bottom())],
                Stroke::new(1_f32, color),
            );
            for (&at, &spd) in &self.project.sequence.time_dilation {
                let cx = x(at);
                ui.painter().with_clip_rect(strip).circle_filled(
                    Pos2::new(cx, row.center().y),
                    3.5,
                    C::from_rgb(245, 200, 80),
                );
                ui.painter().with_clip_rect(strip).text(
                    Pos2::new(cx + 5., row.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{spd:.2}x"),
                    egui::FontId::monospace(9.5),
                    DIM,
                );
            }
            if let Some(p) = ui
                .interact(strip, ui.id().with("time-dilation-strip"), Sense::click())
                .interact_pointer_pos()
                .filter(|_| true)
            {
                let _ = (p, scrub);
            }
        }
        if !self.project.sequence.events.is_empty() {
            let (row, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
            let strip = Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
            ui.painter().rect_filled(row, 0., TOOL);
            ui.painter().text(
                row.left_center() + egui::vec2(6., 0.),
                egui::Align2::LEFT_CENTER,
                "Events",
                egui::FontId::proportional(11.),
                C::from_rgb(102, 212, 168),
            );
            ui.painter().with_clip_rect(strip).line_segment(
                [Pos2::new(playhead, row.top()), Pos2::new(playhead, row.bottom())],
                Stroke::new(1_f32, color),
            );
            for (&at, list) in &self.project.sequence.events {
                let cx = x(at);
                let label = list.first().map_or("Event", |e| e.name.as_str());
                ui.painter().with_clip_rect(strip).circle_filled(
                    Pos2::new(cx, row.center().y),
                    3.5,
                    C::from_rgb(102, 212, 168),
                );
                ui.painter().with_clip_rect(strip).text(
                    Pos2::new(cx + 5., row.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(10.),
                    TEXT,
                );
            }
        }
    }

    pub(in crate::editor) fn dope_sheet_window(&mut self, ctx: &egui::Context) {
        if !self.dope_sheet.open {
            return;
        }
        let last = self.project.sequence.last_frame();
        let mut open = true;
        egui::Window::new("Dope Sheet & Global Keyframe Retiming")
            .open(&mut open)
            .resizable(true)
            .default_size([720., 400.])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Range:");
                    ui.add(egui::DragValue::new(&mut self.dope_sheet.sel_start).range(0..=last));
                    ui.label("to");
                    ui.add(
                        egui::DragValue::new(&mut self.dope_sheet.sel_end)
                            .range(self.dope_sheet.sel_start..=last),
                    );
                    if ui.small_button("Full").clicked() {
                        self.dope_sheet.sel_start = 0;
                        self.dope_sheet.sel_end = last;
                    }
                    ui.separator();
                    ui.label("Shift");
                    ui.add(
                        egui::DragValue::new(&mut self.dope_sheet.shift_frames)
                            .range(-(last as i32)..=(last as i32)),
                    );
                    ui.label("Scale");
                    ui.add(
                        egui::DragValue::new(&mut self.dope_sheet.scale_factor)
                            .range(0.1..=10.)
                            .speed(0.05),
                    );
                    ui.label("Snap");
                    ui.add(egui::DragValue::new(&mut self.dope_sheet.snap_step).range(1..=60));
                    let apply = ui.button("Retime Supported Keys");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-dope-retime"), apply.rect));
                    if apply.clicked() {
                        let before = self.history_snapshot();
                        match retime_sequence_range(
                            &mut self.project,
                            self.dope_sheet.sel_start,
                            self.dope_sheet.sel_end,
                            self.dope_sheet.shift_frames,
                            self.dope_sheet.scale_factor,
                            self.dope_sheet.snap_step,
                        ) {
                            Ok(true) => {
                                self.dirty = true;
                                self.record_edit("Dope Sheet Retime Keys", before);
                                self.status = (true, "Retimed supported keys in range".into());
                            }
                            Ok(false) => self.status = (true, "No keys changed".into()),
                            Err(error) => self.status = (false, error),
                        }
                    }
                });
                ui.separator();

                ui.label("Moves transform, tangent, rail, time dilation, event, mouth, expression, body pose, face bone, lens, and post keys. Does not move clips, cuts, shots, audio, raw morphs, or IK.");
                let mut track_rows: Vec<(String, Vec<u32>, C)> = Vec::new();
                for (i, actor) in self.project.actors.iter().enumerate() {
                    if let Some(keys) = self.project.sequence.tracks.get(&i).filter(|k| !k.is_empty()) {
                        track_rows.push((
                            format!("{} · Transform", actor.name),
                            keys.keys().copied().collect(),
                            C::from_rgb(103, 164, 246),
                        ));
                    }
                    if let Some(keys) = self.project.sequence.rail_tracks.get(&i).filter(|k| !k.is_empty()) {
                        track_rows.push((
                            format!("{} · Rail", actor.name),
                            keys.keys().copied().collect(),
                            C::from_rgb(194, 150, 248),
                        ));
                    }
                    for (sub_label, keys) in actor.lens_keys.tracks() {
                        if !keys.is_empty() {
                            track_rows.push((
                                format!("{} · {sub_label}", actor.name),
                                keys.keys().copied().collect(),
                                C::from_rgb(230, 155, 80),
                            ));
                        }
                    }
                    if !actor.mouth_keys.is_empty() {
                        track_rows.push((
                            format!("{} · Mouth", actor.name),
                            actor.mouth_keys.keys().copied().collect(),
                            C::from_rgb(112, 193, 111),
                        ));
                    }
                }
                if !self.project.sequence.time_dilation.is_empty() {
                    track_rows.push((
                        "Time Dilation".into(),
                        self.project.sequence.time_dilation.keys().copied().collect(),
                        C::from_rgb(245, 200, 80),
                    ));
                }
                if !self.project.sequence.events.is_empty() {
                    track_rows.push((
                        "Events".into(),
                        self.project.sequence.events.keys().copied().collect(),
                        C::from_rgb(102, 212, 168),
                    ));
                }

                if track_rows.is_empty() {
                    ui.weak("No keyframes authored in the sequence yet.");
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (title, frames, col) in track_rows {
                        let (row, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 20.),
                            Sense::hover(),
                        );
                        let p = ui.painter();
                        p.rect_filled(row, 0., BG);
                        let split = (row.left() + 170.).min(row.right() - 80.);
                        p.text(
                            egui::pos2(row.left() + 6., row.center().y),
                            egui::Align2::LEFT_CENTER,
                            truncate(&title, 22),
                            egui::FontId::proportional(11.),
                            TEXT,
                        );
                        let strip = Rect::from_min_max(
                            egui::pos2(split, row.top()),
                            row.max,
                        );
                        let s_x = egui::lerp(
                            strip.x_range(),
                            self.dope_sheet.sel_start as f32 / last.max(1) as f32,
                        );
                        let e_x = egui::lerp(
                            strip.x_range(),
                            self.dope_sheet.sel_end as f32 / last.max(1) as f32,
                        );
                        p.rect_filled(
                            Rect::from_min_max(
                                egui::pos2(s_x, strip.top()),
                                egui::pos2(e_x, strip.bottom()),
                            ),
                            0.,
                            C::from_rgba_unmultiplied(66, 150, 250, 32),
                        );
                        for f in frames {
                            let kx = egui::lerp(
                                strip.x_range(),
                                f as f32 / last.max(1) as f32,
                            );
                            p.circle_filled(egui::pos2(kx, row.center().y), 3.2, col);
                        }
                    }
                });
            });
        self.dope_sheet.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::SceneActorKind;

    #[test]
    fn dope_sheet_retime_moves_transform_and_nontransform_keys_uniformly() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Dope Sheet")?;
        let cam = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        let pose = Pose::capture(&project.actors[cam]);
        project.sequence.key(cam, 10, pose)?;
        project.sequence.key(cam, 30, pose)?;
        project.actors[cam].lens_keys.focal.insert(20, 50.);
        project.actors[cam].lens_keys.ortho_height.insert(20, 4.);
        project.actors[cam].lens_keys.post_bloom.insert(20, 0.75);
        project.sequence.time_dilation.insert(10, 0.5);
        project.sequence.events.insert(
            20,
            vec![SequenceEvent {
                name: "Flash".into(),
                action: SequenceEventAction::LogMessage,
                actor: None,
                arg: "Hi".into(),
            }],
        );

        assert!(retime_sequence_range(&mut project, 10, 30, 10, 2.0, 1).map_err(anyhow::Error::msg)?);
        assert!(project.sequence.tracks[&cam].contains_key(&20));
        assert!(project.sequence.tracks[&cam].contains_key(&60));
        assert_eq!(project.actors[cam].lens_keys.focal.get(&40), Some(&50.));
        assert_eq!(project.actors[cam].lens_keys.ortho_height.get(&40), Some(&4.));
        assert_eq!(project.actors[cam].lens_keys.post_bloom.get(&40), Some(&0.75));
        assert_eq!(project.sequence.time_dilation.get(&20), Some(&0.5));
        assert!(project.sequence.events.contains_key(&40));
        Ok(())
    }

    #[test]
    fn dope_sheet_retime_rejects_late_collision_without_mutating_any_lane() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Retime Collision")?;
        let cam = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        let pose = Pose::capture(&project.actors[cam]);
        project.sequence.key(cam, 10, pose)?;
        project.actors[cam].lens_keys.post_bloom.extend([(10, 0.25), (20, 0.75)]);
        let error = retime_sequence_range(&mut project, 10, 10, 10, 1., 1).unwrap_err();
        assert!(error.contains("Bloom") && error.contains("frame 20"), "{error}");
        assert_eq!(project.sequence.tracks[&cam].keys().copied().collect::<Vec<_>>(), [10]);
        assert_eq!(project.actors[cam].lens_keys.post_bloom, BTreeMap::from([(10, 0.25), (20, 0.75)]));
        Ok(())
    }

    #[test]
    fn dope_sheet_retime_rejects_snap_and_clamp_collisions() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Snap Collision")?;
        project.sequence.time_dilation.extend([(10, 0.5), (11, 1.)]);
        for (shift, scale, snap) in [(0, 1., 10), (0, 0.1, 1), (-20, 1., 1), (999, 1., 1)] {
            assert!(retime_sequence_range(&mut project, 10, 11, shift, scale, snap).is_err());
            assert_eq!(project.sequence.time_dilation, BTreeMap::from([(10, 0.5), (11, 1.)]));
        }
        assert!(!retime_sequence_range(&mut project, 10, 11, 0, 1., 1).unwrap());
        assert!(retime_sequence_range(&mut project, 10, 11, 1, 1., 1).unwrap());
        assert_eq!(project.sequence.time_dilation, BTreeMap::from([(11, 0.5), (12, 1.)]));
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter to exercise the Dope Sheet UI"]
    fn dope_sheet_collision_is_visible_and_success_is_undoable() -> anyhow::Result<()> {
        let gpu = super::super::tests::offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Dope Sheet UI")?;
        let cam = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        let pose = Pose::capture(&project.actors[cam]);
        project.sequence.key(cam, 10, pose)?;
        project.actors[cam].lens_keys.post_bloom.extend([(10, 0.25), (20, 0.75)]);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.dirty = false;
        app.dope_sheet = DopeSheetUi {
            open: true, sel_start: 10, sel_end: 10, shift_frames: 10,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100., 700.))),
                events, ..Default::default()
            }, |ctx| app.dope_sheet_window(ctx));
        };
        let click = |app: &mut Editor| {
            draw(app, vec![]);
            draw(app, vec![]);
            let point = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-dope-retime")))
                .expect("retime button").center();
            for pressed in [true, false] {
                draw(app, vec![egui::Event::PointerMoved(point), egui::Event::PointerButton {
                    pos: point, button: egui::PointerButton::Primary, pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        };
        click(&mut app);
        assert!(!app.status.0 && app.status.1.contains("frame 20"), "{:?}", app.status);
        assert!(!app.dirty);
        assert!(app.project.sequence.tracks[&cam].contains_key(&10));
        app.dope_sheet.shift_frames = 2;
        click(&mut app);
        assert!(app.dirty && app.status.0, "{:?}", app.status);
        assert!(app.project.sequence.tracks[&cam].contains_key(&12));
        assert_eq!(app.project.actors[cam].lens_keys.post_bloom.get(&12), Some(&0.25));
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert_eq!(app.project.actors[cam].lens_keys.post_bloom.get(&10), Some(&0.25));
        assert!(app.project.sequence.tracks[&cam].contains_key(&10));
        app.run_command(&ctx, super::super::commands::Action::Redo);
        assert!(app.project.sequence.tracks[&cam].contains_key(&12));
        assert!(app.save());
        let reopened = Project::open_existing(&app.project.root)?;
        assert_eq!(reopened.actors[cam].lens_keys.post_bloom.get(&12), Some(&0.25));
        assert_eq!(reopened.actors[cam].lens_keys.post_bloom.get(&20), Some(&0.75));
        Ok(())
    }

    #[test]
    fn camera_crane_ik_reaches_target_within_boom_limits() {
        let crane = CameraCrane::default();
        let target_head = Vec3::new(3.0, 5.0, 4.0);
        let solved = crane.solve_ik(glam::Mat4::IDENTITY, target_head, Some(Vec3::ZERO), true);
        assert!(solved.valid());
        assert!(solved.boom_length_m > 3.5);
    }

    #[test]
    fn timecode_formats_standard_and_drop_frame_smpte() {
        let tc = crate::sequence::TimecodeConfig::default();
        assert_eq!(tc.format_smpte(0, 24), "00:00:00:00");
        assert_eq!(tc.format_smpte(25, 24), "00:00:01:01");
        let df = crate::sequence::TimecodeConfig {
            drop_frame: true,
            ..tc
        };
        assert_eq!(df.format_smpte(65, 30), "00:00:02;05");
    }
}
