use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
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

    fn label(self) -> &'static str {
        match self {
            Self::Move(i) => ["Location X", "Location Y", "Location Z"][i],
            Self::Rotate(i) => ["Rotation X", "Rotation Y", "Rotation Z"][i],
            Self::Scale => "Uniform Scale",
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

fn limits(values: impl Iterator<Item = f32>) -> (f32, f32) {
    let (lo, hi) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    if !lo.is_finite() {
        return (-1., 1.);
    }
    let pad = ((hi - lo) * 0.1).max(if lo == hi { 0.5 } else { 0.00001 });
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
            .default_size(egui::vec2(540., 265.))
            .min_width(300.)
            .vscroll(true)
            .show(ctx, |ui| self.curve_contents(ui, 430.));
        self.show_transform_curves = open;
    }

    pub(in crate::editor) fn curve_contents(&mut self, ui: &mut egui::Ui, max_height: f32) {
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-animation-curve-contents"), ui.min_rect()));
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
        else {
            ui.weak("Add a Transform key to edit its curve.");
            return;
        };
        let id = egui::Id::new("curve-channel");
        let mut channel = ui
            .ctx()
            .data(|d| d.get_temp::<Channel>(id))
            .unwrap_or(Channel::Move(0));
        let mut frame = self.transport.frame();
        let mut seek = None;
        let mut value_edit = None;
        let mut mode_edit = None;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("channel")
                .selected_text(channel.label())
                .show_ui(ui, |ui| {
                    for ch in Channel::ALL {
                        ui.selectable_value(&mut channel, ch, ch.label());
                    }
                });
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
                    SmoothMotion => "Smooth Motion",
                    Spline => "Spline Position",
                    SplineConstantSpeed => "Spline Position (Constant Speed)",
                };
                egui::ComboBox::from_id_salt("key-interpolation")
                    .selected_text(label(mode))
                    .show_ui(ui, |ui| {
                        for option in [Linear, Hold, EaseInOut, Spline, SplineConstantSpeed, SmoothMotion] {
                            if matches!(option, Spline | SplineConstantSpeed) && !self.project.actors[actor].is_camera() { continue; }
                            ui.selectable_value(&mut mode, option, label(option));
                        }
                    })
                    .response
                    .on_hover_text("Interpolation from this key to the next");
                if mode != key.interpolation {
                    mode_edit = Some((frame, mode));
                }
            } else if ui.button("Nearest Key").clicked() {
                seek = Some(closest);
            }
        });
        ui.ctx().data_mut(|d| d.insert_temp(id, channel));
        let graph_size = egui::vec2(
            ui.available_width().max(180.),
            ui.available_height().clamp(120., max_height),
        );
        let (area, response) = ui.allocate_exact_size(graph_size, egui::Sense::click());
        let graph = Rect::from_min_max(
            area.min + egui::vec2(62., 8.),
            area.max - egui::vec2(10., 24.),
        );
        let last_frame = self.project.sequence.last_frame();
        let (lo, hi) = limits(keys.values().copied().map(|pose| channel.value(pose)));
        let point = |f: f32, v: f32| {
            egui::pos2(
                egui::lerp(graph.x_range(), f / last_frame as f32),
                egui::lerp(graph.y_range(), (hi - v) / (hi - lo)),
            )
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
        let color = channel.color();
        let subdivisions = (graph.width().ceil() as u32).clamp(2, last_frame * 2);
        let mut samples: Vec<_> = (0..=subdivisions)
            .map(|i| i as f32 * last_frame as f32 / subdivisions as f32)
            .chain(keys.keys().map(|&f| f as f32)).collect();
        samples.sort_unstable_by(f32::total_cmp);
        samples.dedup();
        let mut vertices = Vec::with_capacity(samples.len());
        // Retain authored keys and vertical Hold steps even at low zoom.
        for t in samples {
            if t.fract() == 0. && keys.contains_key(&(t as u32)) {
                if let Some((_, prior)) = keys.range(..t as u32).next_back() {
                    if prior.interpolation == crate::sequence::Interpolation::Hold {
                        vertices.push(point(t, channel.value(*prior)));
                    }
                }
            }
            if let Some(pose) = self.project.sequence.sample_subframe(actor, t) {
                vertices.push(point(t, channel.value(pose)));
            }
        }
        painter.add(egui::Shape::line(vertices, Stroke::new(2_f32, color)));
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
                if at == frame { 4.5 } else { 3.5 },
                if at == frame { C::WHITE } else { color },
            );
        }
        if let Some(clicked) = response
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
        if let Some(at) = seek {
            self.seek_sequence(at);
        }
        if let Some((at, value)) = value_edit.filter(|(_, value)| value.is_finite()) {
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
            }
        }
        if let Some((at, mode)) = mode_edit {
            self.dirty |= self.project.sequence.set_interpolation(actor, at, mode);
        }
    }
}

#[test]
fn curve_channel_edit_preserves_other_channels() {
    let mut key = crate::sequence::Pose::capture(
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
