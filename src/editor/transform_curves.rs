use super::*;
use crate::sequence::{InfinityMode, Interpolation, KeyTangent, TangentMode};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Channel {
    Move(usize),
    Rotate(usize),
    Scale,
}

impl Channel {
    const ALL: [Self; 7] = [
        Self::Move(0),
        Self::Move(1),
        Self::Move(2),
        Self::Rotate(0),
        Self::Rotate(1),
        Self::Rotate(2),
        Self::Scale,
    ];

    fn idx(self) -> usize {
        match self {
            Self::Move(i) => i,
            Self::Rotate(i) => 3 + i,
            Self::Scale => 6,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Move(i) => ["Location X", "Location Y", "Location Z"][i],
            Self::Rotate(i) => ["Rotation X", "Rotation Y", "Rotation Z"][i],
            Self::Scale => "Uniform Scale",
        }
    }

    fn short(self) -> &'static str {
        match self {
            Self::Move(i) => ["X", "Y", "Z"][i],
            Self::Rotate(i) => ["RX", "RY", "RZ"][i],
            Self::Scale => "S",
        }
    }

    fn value(self, pose: crate::sequence::Pose) -> f32 {
        match self {
            Self::Move(i) => pose.position[i],
            Self::Rotate(i) => pose.rotation[i],
            Self::Scale => pose.scale,
        }
    }

    fn set(self, pose: &mut crate::sequence::Pose, value: f32) {
        match self {
            Self::Move(i) => pose.position[i] = value,
            Self::Rotate(i) => pose.rotation[i] = value,
            Self::Scale => pose.scale = value,
        }
    }

    fn range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            Self::Move(_) => -100_000. ..=100_000.,
            Self::Rotate(_) => -360_000. ..=360_000.,
            Self::Scale => 0.001..=1000.,
        }
    }

    fn color(self) -> C {
        match self {
            Self::Move(0) | Self::Rotate(0) => C::from_rgb(239, 103, 105),
            Self::Move(1) | Self::Rotate(1) => C::from_rgb(117, 201, 109),
            Self::Move(_) | Self::Rotate(_) => C::from_rgb(103, 164, 246),
            Self::Scale => C::from_rgb(225, 177, 93),
        }
    }
}

#[derive(Clone, Default)]
struct CurveUiState {
    extra_channels: BTreeSet<Channel>,
    show_time_dilation: bool,
    dragging: Option<DragTarget>,
}

#[derive(Clone, Copy)]
enum DragTarget {
    Key(u32, Channel),
    HandleIn(u32, Channel),
    HandleOut(u32, Channel),
}

fn limits(values: impl Iterator<Item = f32>) -> (f32, f32) {
    let (lo, hi) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    if !lo.is_finite() {
        return (-1., 1.);
    }
    let pad = ((hi - lo) * 0.14).max(if lo == hi { 0.5 } else { 0.00001 });
    (lo - pad, hi + pad)
}

impl Editor {
    pub(in crate::editor) fn open_transform_curve(&mut self, ctx: &egui::Context, channel: usize) {
        if let Some(&channel) = Channel::ALL.get(channel) {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("curve-channel"), channel));
        }
        self.show_transform_curves = true;
    }

    pub(in crate::editor) fn transform_curve_window(&mut self, ctx: &egui::Context) {
        if !self.show_transform_curves {
            return;
        }
        let mut open = true;
        egui::Window::new("Transform Curve Editor")
            .id(egui::Id::new("transform-curve-window"))
            .open(&mut open)
            .default_size(egui::vec2(640., 340.))
            .min_width(340.)
            .vscroll(true)
            .show(ctx, |ui| self.curve_contents(ui, 440.));
        self.show_transform_curves = open;
    }

    pub(in crate::editor) fn curve_contents(&mut self, ui: &mut egui::Ui, max_height: f32) {
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("test-animation-curve-contents"),
                ui.min_rect(),
            )
        });
        let Some(actor) = self.selected_actor else {
            ui.weak("Select an actor with transform keys in Sequencer.");
            return;
        };
        ui.strong(&self.project.actors[actor].name);
        self.socket_controls(ui, actor);
        self.motion_controls(ui, actor);
        let Some(keys) = self
            .project
            .sequence
            .tracks
            .get(&actor)
            .filter(|k| !k.is_empty())
            .cloned()
        else {
            ui.weak("Add a Transform key to edit its curve.");
            return;
        };
        let id = egui::Id::new("curve-channel");
        let state_id = egui::Id::new(("curve-ui-state", actor));
        let mut channel = ui
            .ctx()
            .data(|d| d.get_temp::<Channel>(id))
            .unwrap_or(Channel::Move(0));
        let mut ui_state = ui
            .ctx()
            .data(|d| d.get_temp::<CurveUiState>(state_id))
            .unwrap_or_default();

        let mut frame = self.transport.frame();
        let mut seek = None;
        let mut value_edit = None;
        let mut mode_edit = None;

        // Multi-channel simultaneous view toggles + Time Dilation overlay
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4., 3.);
            ui.small("Channels:");
            for ch in Channel::ALL {
                let is_primary = ch == channel;
                let shown = is_primary || ui_state.extra_channels.contains(&ch);
                let btn = egui::Button::new(
                    RichText::new(ch.short()).color(if shown { C::WHITE } else { ch.color() }),
                )
                .fill(if is_primary {
                    BLUE
                } else if shown {
                    C::from_gray(55)
                } else {
                    TOOL
                });
                if ui
                    .add(btn)
                    .on_hover_text(format!("{} (Click: focus, Shift+Click: toggle overlay)", ch.label()))
                    .clicked()
                {
                    if ui.input(|i| i.modifiers.shift) {
                        if !ui_state.extra_channels.remove(&ch) && !is_primary {
                            ui_state.extra_channels.insert(ch);
                        }
                    } else {
                        channel = ch;
                    }
                }
            }
            if ui.small_button("Pos XYZ").clicked() {
                channel = Channel::Move(0);
                ui_state.extra_channels.extend([Channel::Move(1), Channel::Move(2)]);
            }
            if ui.small_button("Rot XYZ").clicked() {
                channel = Channel::Rotate(0);
                ui_state.extra_channels.extend([Channel::Rotate(1), Channel::Rotate(2)]);
            }
            if ui.small_button("Single").clicked() {
                ui_state.extra_channels.clear();
            }
            ui.checkbox(&mut ui_state.show_time_dilation, "Time Dilation");
        });

        let [mut pre_inf, mut post_inf] = self
            .project
            .sequence
            .track_infinity
            .get(&actor)
            .copied()
            .unwrap_or_default();
        let pre_orig = pre_inf;
        let post_orig = post_inf;

        ui.horizontal_wrapped(|ui| {
            let closest = keys
                .keys()
                .copied()
                .min_by_key(|k| k.abs_diff(frame))
                .unwrap_or(frame);
            egui::ComboBox::from_id_salt("key-frame")
                .selected_text(if keys.contains_key(&frame) {
                    format!("Key {frame:04}")
                } else {
                    "Choose key".to_owned()
                })
                .show_ui(ui, |ui| {
                    for &at in keys.keys() {
                        if ui
                            .selectable_label(at == frame, format!("Frame {at:04}"))
                            .clicked()
                        {
                            seek = Some(at);
                            frame = at;
                        }
                    }
                });
            if let Some(key) = keys.get(&frame) {
                let mut value = channel.value(*key);
                if ui
                    .add(
                        egui::DragValue::new(&mut value)
                            .range(channel.range())
                            .speed(0.01),
                    )
                    .changed()
                {
                    value_edit = Some((frame, value));
                }
                let mut mode = key.interpolation;
                use crate::sequence::Interpolation::*;
                let label = |m| match m {
                    Linear => "Linear",
                    Hold => "Hold",
                    EaseInOut => "Ease In/Out",
                    Bezier => "Bezier (Tangents)",
                    Spline => "Spline Position",
                    SplineConstantSpeed => "Spline Position (Constant Speed)",
                    SmoothMotion => "Smooth Motion",
                };
                egui::ComboBox::from_id_salt("key-interpolation")
                    .selected_text(label(mode))
                    .show_ui(ui, |ui| {
                        for option in [
                            Linear,
                            Hold,
                            EaseInOut,
                            Bezier,
                            Spline,
                            SplineConstantSpeed,
                            SmoothMotion,
                        ] {
                            if option.is_spline() && !self.project.actors[actor].is_camera() {
                                continue;
                            }
                            ui.selectable_value(&mut mode, option, label(option));
                        }
                    })
                    .response
                    .on_hover_text("Interpolation from this key to the next");
                if mode != key.interpolation {
                    mode_edit = Some((frame, mode));
                }

                // Tangent preset picker for active key + channel
                let current_tan = self
                    .project
                    .sequence
                    .curve_tangents
                    .get(&actor)
                    .and_then(|m| m.get(&frame))
                    .map_or_else(KeyTangent::default, |a| a[channel.idx()]);
                let mut tmode = current_tan.mode;
                egui::ComboBox::from_id_salt("key-tangent-mode")
                    .selected_text(format!("Tangent: {}", tmode.label()))
                    .show_ui(ui, |ui| {
                        for tm in TangentMode::ALL {
                            ui.selectable_value(&mut tmode, tm, tm.label());
                        }
                    });
                if tmode != current_tan.mode {
                    let before = self.history_snapshot();
                    let entry = self
                        .project
                        .sequence
                        .curve_tangents
                        .entry(actor)
                        .or_default()
                        .entry(frame)
                        .or_insert_with(|| [KeyTangent::default(); 7]);
                    entry[channel.idx()].mode = tmode;
                    if tmode == TangentMode::Flat {
                        entry[channel.idx()].in_slope = 0.;
                        entry[channel.idx()].out_slope = 0.;
                    } else if tmode == TangentMode::Auto {
                        let s = crate::sequence::Sequence::auto_slope(&keys, frame, channel.idx());
                        entry[channel.idx()].in_slope = s;
                        entry[channel.idx()].out_slope = s;
                    }
                    if let Some(k) = self
                        .project
                        .sequence
                        .tracks
                        .get_mut(&actor)
                        .and_then(|m| m.get_mut(&frame))
                    {
                        k.interpolation = Bezier;
                    }
                    self.dirty = true;
                    self.record_edit("Change Curve Tangent Mode", before);
                }
            } else if ui.button("Nearest Key").clicked() {
                seek = Some(closest);
            }

            ui.separator();
            egui::ComboBox::from_id_salt("curve-pre-inf")
                .selected_text(format!("Pre: {}", pre_inf.label()))
                .show_ui(ui, |ui| {
                    for m in InfinityMode::ALL {
                        ui.selectable_value(&mut pre_inf, m, m.label());
                    }
                });
            egui::ComboBox::from_id_salt("curve-post-inf")
                .selected_text(format!("Post: {}", post_inf.label()))
                .show_ui(ui, |ui| {
                    for m in InfinityMode::ALL {
                        ui.selectable_value(&mut post_inf, m, m.label());
                    }
                });
        });

        if pre_inf != pre_orig || post_inf != post_orig {
            let before = self.history_snapshot();
            if pre_inf == InfinityMode::Constant && post_inf == InfinityMode::Constant {
                self.project.sequence.track_infinity.remove(&actor);
            } else {
                self.project
                    .sequence
                    .track_infinity
                    .insert(actor, [pre_inf, post_inf]);
            }
            self.dirty = true;
            self.record_edit("Change Curve Extrapolation", before);
        }

        ui.ctx().data_mut(|d| d.insert_temp(id, channel));

        let mut visible_channels = vec![channel];
        for &c in &ui_state.extra_channels {
            if c != channel {
                visible_channels.push(c);
            }
        }

        let graph_size = egui::vec2(
            ui.available_width().max(180.),
            ui.available_height().clamp(120., max_height),
        );
        let (area, response) = ui.allocate_exact_size(graph_size, egui::Sense::click_and_drag());
        let graph = Rect::from_min_max(
            area.min + egui::vec2(62., 8.),
            area.max - egui::vec2(10., 24.),
        );
        let last_frame = self.project.sequence.last_frame();
        let edge_poses = [
            self.project.sequence.sample_subframe(actor, 0.),
            self.project.sequence.sample_subframe(actor, last_frame as f32),
        ];
        let (lo, hi) = limits(visible_channels.iter().flat_map(|&ch| {
            keys.values()
                .map(move |pose| ch.value(*pose))
                .chain(edge_poses.into_iter().flatten().map(move |p| ch.value(p)))
        }));
        let point = |f: f32, v: f32| {
            egui::pos2(
                egui::lerp(graph.x_range(), f / last_frame as f32),
                egui::lerp(graph.y_range(), (hi - v) / (hi - lo)),
            )
        };
        let from_point = |p: Pos2| -> (f32, f32) {
            let fx = ((p.x - graph.left()) / graph.width().max(1.)).clamp(0., 1.) * last_frame as f32;
            let vy = hi - ((p.y - graph.top()) / graph.height().max(1.)) * (hi - lo);
            (fx, vy)
        };

        let painter = ui.painter();
        painter.rect_filled(area, 3., C::from_rgb(27, 29, 33));
        for i in 0..=4 {
            let f = last_frame as f32 * i as f32 / 4.;
            let x = point(f, lo).x;
            let v = hi - (hi - lo) * i as f32 / 4.;
            let y = point(0., v).y;
            let grid = Stroke::new(1_f32, C::from_gray(55));
            painter.line_segment(
                [egui::pos2(x, graph.top()), egui::pos2(x, graph.bottom())],
                grid,
            );
            painter.line_segment(
                [egui::pos2(graph.left(), y), egui::pos2(graph.right(), y)],
                grid,
            );
            let font = egui::FontId::monospace(10.);
            painter.text(
                egui::pos2(graph.left() - 5., y),
                egui::Align2::RIGHT_CENTER,
                format!("{v:.3}"),
                font.clone(),
                DIM,
            );
            painter.text(
                egui::pos2(x, graph.bottom() + 5.),
                egui::Align2::CENTER_TOP,
                format!("{f:.0}"),
                font,
                DIM,
            );
        }

        let subdivisions = (graph.width().ceil() as u32).clamp(2, last_frame * 2);
        let mut samples: Vec<_> = (0..=subdivisions)
            .map(|i| i as f32 * last_frame as f32 / subdivisions as f32)
            .chain(keys.keys().map(|&f| f as f32))
            .collect();
        samples.sort_unstable_by(f32::total_cmp);
        samples.dedup();

        let first_k = keys.keys().copied().min().unwrap_or(0) as f32;
        let last_k = keys.keys().copied().max().unwrap_or(last_frame) as f32;

        for &ch in &visible_channels {
            let color = ch.color();
            let primary = ch == channel;
            let mut vertices = Vec::with_capacity(samples.len());
            for &t in &samples {
                if t.fract() == 0. && keys.contains_key(&(t as u32)) {
                    if let Some((_, prior)) = keys.range(..t as u32).next_back() {
                        if prior.interpolation == Interpolation::Hold {
                            vertices.push(point(t, ch.value(*prior)));
                        }
                    }
                }
                if let Some(pose) = self.project.sequence.sample_subframe(actor, t) {
                    vertices.push(point(t, ch.value(pose)));
                }
            }
            let stroke = Stroke::new(if primary { 2_f32 } else { 1.4_f32 }, color);
            painter.add(egui::Shape::line(vertices, stroke));

            // Render faint dashed ticks along extrapolated regions when infinity != Constant
            if pre_inf != InfinityMode::Constant || post_inf != InfinityMode::Constant {
                for &t in samples.iter().filter(|&&f| f < first_k || f > last_k) {
                    if let Some(pose) = self.project.sequence.sample_subframe(actor, t) {
                        painter.circle_filled(point(t, ch.value(pose)), 1.5, C::from_gray(170));
                    }
                }
            }
        }

        // Optional Time Dilation curve overlay (normalized to current graph Y band 0..4x)
        if ui_state.show_time_dilation {
            let td_pts: Vec<_> = (0..=64)
                .map(|s| {
                    let f = s as f32 * last_frame as f32 / 64.;
                    let speed = self.project.sequence.time_dilation_at(f);
                    let y = egui::lerp(graph.y_range(), 1. - (speed / 4.).clamp(0., 1.));
                    egui::pos2(point(f, lo).x, y)
                })
                .collect();
            painter.add(egui::Shape::line(
                td_pts,
                Stroke::new(1.5_f32, C::from_rgb(245, 200, 75)),
            ));
        }

        let play_x = point(frame as f32, lo).x;
        painter.line_segment(
            [
                egui::pos2(play_x, graph.top()),
                egui::pos2(play_x, graph.bottom()),
            ],
            Stroke::new(1_f32, C::from_rgb(214, 59, 53)),
        );

        let markers: Vec<_> = keys
            .iter()
            .map(|(&at, &key)| (at, point(at as f32, channel.value(key))))
            .collect();
        for &(at, center) in &markers {
            painter.circle_filled(
                center,
                if at == frame { 4.8 } else { 3.6 },
                if at == frame {
                    C::WHITE
                } else {
                    channel.color()
                },
            );
        }

        // Draw & collect Bezier tangent handles for the key at playhead (if any)
        let mut handle_in_pos = None;
        let mut handle_out_pos = None;
        if let Some(&key) = keys.get(&frame) {
            if key.interpolation == Interpolation::Bezier || true {
                let tan = self
                    .project
                    .sequence
                    .curve_tangents
                    .get(&actor)
                    .and_then(|m| m.get(&frame))
                    .map_or_else(KeyTangent::default, |a| a[channel.idx()]);
                let v = channel.value(key);
                let prev_f = keys.range(..frame).next_back().map_or(0, |(&f, _)| f);
                let next_f = keys
                    .range((std::ops::Bound::Excluded(frame), std::ops::Bound::Unbounded))
                    .next()
                    .map_or(last_frame, |(&f, _)| f);
                let auto_s = crate::sequence::Sequence::auto_slope(&keys, frame, channel.idx());
                let (in_s, out_s) = match tan.mode {
                    TangentMode::Auto => (auto_s, auto_s),
                    TangentMode::Flat => (0., 0.),
                    TangentMode::User | TangentMode::Break => (tan.in_slope, tan.out_slope),
                    TangentMode::Linear | TangentMode::Constant => (auto_s, auto_s),
                };
                let center = point(frame as f32, v);
                if frame > prev_f {
                    let df = (frame - prev_f) as f32 * tan.in_weight;
                    let hp = point(frame as f32 - df, v - in_s * df);
                    painter.line_segment([center, hp], Stroke::new(1_f32, C::from_rgb(245, 200, 80)));
                    painter.circle_filled(hp, 4., C::from_rgb(245, 200, 80));
                    handle_in_pos = Some((hp, (frame - prev_f) as f32, v));
                }
                if next_f > frame {
                    let df = (next_f - frame) as f32 * tan.out_weight;
                    let hp = point(frame as f32 + df, v + out_s * df);
                    painter.line_segment([center, hp], Stroke::new(1_f32, C::from_rgb(245, 200, 80)));
                    painter.circle_filled(hp, 4., C::from_rgb(245, 200, 80));
                    handle_out_pos = Some((hp, (next_f - frame) as f32, v));
                }
            }
        }

        // Pointer drag start / drag update / release for keyframes and tangent handles
        if response.drag_started() {
            if let Some(p) = response.interact_pointer_pos() {
                if let Some((hp, _, _)) = handle_in_pos.filter(|(hp, _, _)| p.distance(*hp) <= 9.) {
                    let _ = hp;
                    ui_state.dragging = Some(DragTarget::HandleIn(frame, channel));
                } else if let Some((hp, _, _)) = handle_out_pos.filter(|(hp, _, _)| p.distance(*hp) <= 9.) {
                    let _ = hp;
                    ui_state.dragging = Some(DragTarget::HandleOut(frame, channel));
                } else if let Some(&(at, _)) = markers
                    .iter()
                    .filter(|(_, center)| p.distance(*center) <= 9.)
                    .min_by(|(_, a), (_, b)| p.distance(*a).total_cmp(&p.distance(*b)))
                {
                    ui_state.dragging = Some(DragTarget::Key(at, channel));
                    seek = Some(at);
                }
            }
        }
        if response.dragged() {
            if let (Some(drag), Some(p)) = (ui_state.dragging, response.interact_pointer_pos()) {
                let (fx, vy) = from_point(p);
                match drag {
                    DragTarget::Key(at, ch) => {
                        let clamped = vy.clamp(*ch.range().start(), *ch.range().end());
                        if clamped.is_finite() {
                            value_edit = Some((at, clamped));
                        }
                    }
                    DragTarget::HandleIn(at, ch) => {
                        if let Some((_, span, v)) = handle_in_pos {
                            let dx = (at as f32 - fx).clamp(0.05 * span, 0.95 * span);
                            let weight = (dx / span).clamp(0.02, 0.95);
                            let slope = (v - vy) / dx;
                            let entry = self
                                .project
                                .sequence
                                .curve_tangents
                                .entry(actor)
                                .or_default()
                                .entry(at)
                                .or_insert_with(|| [KeyTangent::default(); 7]);
                            let t = &mut entry[ch.idx()];
                            t.in_slope = slope;
                            t.in_weight = weight;
                            if t.mode != TangentMode::Break {
                                t.mode = TangentMode::User;
                                t.out_slope = slope;
                            }
                            if let Some(k) = self
                                .project
                                .sequence
                                .tracks
                                .get_mut(&actor)
                                .and_then(|m| m.get_mut(&at))
                            {
                                k.interpolation = Interpolation::Bezier;
                            }
                            self.dirty = true;
                        }
                    }
                    DragTarget::HandleOut(at, ch) => {
                        if let Some((_, span, v)) = handle_out_pos {
                            let dx = (fx - at as f32).clamp(0.05 * span, 0.95 * span);
                            let weight = (dx / span).clamp(0.02, 0.95);
                            let slope = (vy - v) / dx;
                            let entry = self
                                .project
                                .sequence
                                .curve_tangents
                                .entry(actor)
                                .or_default()
                                .entry(at)
                                .or_insert_with(|| [KeyTangent::default(); 7]);
                            let t = &mut entry[ch.idx()];
                            t.out_slope = slope;
                            t.out_weight = weight;
                            if t.mode != TangentMode::Break {
                                t.mode = TangentMode::User;
                                t.in_slope = slope;
                            }
                            if let Some(k) = self
                                .project
                                .sequence
                                .tracks
                                .get_mut(&actor)
                                .and_then(|m| m.get_mut(&at))
                            {
                                k.interpolation = Interpolation::Bezier;
                            }
                            self.dirty = true;
                        }
                    }
                }
            }
        } else if response.drag_stopped() {
            ui_state.dragging = None;
        } else if let Some(clicked) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        {
            let key = markers
                .iter()
                .filter(|(_, center)| clicked.distance(*center) <= 8.)
                .min_by(|(_, a), (_, b)| clicked.distance(*a).total_cmp(&clicked.distance(*b)))
                .map(|&(at, _)| at);
            let scrub = ((clicked.x - graph.left()) / graph.width() * last_frame as f32)
                .round()
                .clamp(0., last_frame as f32) as u32;
            seek = Some(key.unwrap_or(scrub));
        }

        ui.ctx().data_mut(|d| d.insert_temp(state_id, ui_state));

        if let Some(at) = seek {
            self.seek_sequence(at);
        }
        if let Some((at, value)) = value_edit.filter(|(_, value)| value.is_finite()) {
            let before = self.history_snapshot();
            if let Some(key) = self
                .project
                .sequence
                .tracks
                .get_mut(&actor)
                .and_then(|keys| keys.get_mut(&at))
            {
                channel.set(key, value);
                self.pose_draft = None;
                self.dirty = true;
                self.record_edit("Edit Curve Key", before);
            }
        }
        if let Some((at, mode)) = mode_edit {
            let before = self.history_snapshot();
            if self.project.sequence.set_interpolation(actor, at, mode) {
                self.dirty = true;
                self.record_edit("Change Key Interpolation", before);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequence::Pose;
    use std::collections::BTreeMap;

    #[test]
    fn curve_channel_edit_preserves_other_channels() {
        let mut key = Pose::capture(
            &crate::project::Project::create(tempfile::tempdir().unwrap().path(), "Curve Channel")
                .and_then(|mut project| {
                    let i = project
                        .place_scene_actor(crate::project::SceneActorKind::Empty, glam::Vec3::ZERO)?;
                    Ok(project.actors[i].clone())
                })
                .unwrap(),
        );
        let by = Channel::Move(1);
        by.set(&mut key, 12.5);
        assert_eq!(by.value(key), 12.5);
        assert_eq!(Channel::Move(0).value(key), 0.);
        assert_eq!(Channel::Scale.value(key), 1.);
        assert_eq!(limits([12.5].into_iter()), (12., 13.));
    }

    #[test]
    fn bezier_tangents_and_infinity_modes_evaluate_accurately() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Curve Infinity")?;
        let actor = project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
        let base = Pose::capture(&project.actors[actor]);

        project.sequence.key(
            actor,
            10,
            Pose {
                position: Vec3::new(0., 0., 0.),
                interpolation: Interpolation::Bezier,
                ..base
            },
        )?;
        project.sequence.key(
            actor,
            30,
            Pose {
                position: Vec3::new(10., 0., 0.),
                interpolation: Interpolation::Bezier,
                ..base
            },
        )?;
        let mut flat = [KeyTangent::default(); 7];
        flat[0].mode = TangentMode::Flat;
        project
            .sequence
            .curve_tangents
            .insert(actor, BTreeMap::from([(10, flat), (30, flat)]));

        // Flat Bezier at midpoint gives exact symmetrical ease (5.0).
        let mid = project.sequence.sample_subframe(actor, 20.).unwrap();
        assert!((mid.position.x - 5.0).abs() < 1e-4);

        // CycleWithOffset repeats after frame 30 with +10 cumulative offset.
        project
            .sequence
            .track_infinity
            .insert(actor, [InfinityMode::Linear, InfinityMode::CycleWithOffset]);
        let post = project.sequence.sample_subframe(actor, 50.).unwrap();
        assert!((post.position.x - 20.0).abs() < 1e-2);

        // Oscillate mirrors cleanly back from 10 toward 0 at frame 40.
        project
            .sequence
            .track_infinity
            .insert(actor, [InfinityMode::Constant, InfinityMode::Oscillate]);
        let osc = project.sequence.sample_subframe(actor, 40.).unwrap();
        assert!((osc.position.x - 5.0).abs() < 1e-2);

        // Time dilation 0.5x across frames reduces integrated source time by half.
        project.sequence.time_dilation.insert(0, 0.5);
        assert!((project.sequence.dilated_frame(40.) - 20.).abs() < 1e-3);
        Ok(())
    }
}
