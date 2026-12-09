use super::*;
use crate::sequence::{Pose, LAST_FRAME, RATES};

impl Editor {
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
        self.project.sequence.sample(index, frame)
    }

    fn seek_sequence(&mut self, frame: u32) {
        self.pose_draft = None;
        self.transport.seek(frame);
    }

    pub(super) fn toggle_sequencer(&mut self) {
        self.show_sequencer = !self.show_sequencer;
        self.transport.playing = false;
        self.pose_draft = None;
    }

    fn set_transform_key(&mut self, actor: usize) {
        self.transport.playing = false;
        let frame = self.transport.frame();
        let pose = self
            .animated_pose(actor)
            .unwrap_or_else(|| Pose::capture(&self.project.actors[actor]));
        match self.project.sequence.key(actor, frame, pose) {
            Ok(()) => {
                self.pose_draft = None;
                self.dirty = true;
                self.status = (true, format!("Transform key set at frame {frame:04}"));
            }
            Err(err) => self.status = (false, err.to_string()),
        }
    }

    pub(super) fn sequencer(&mut self, ctx: &egui::Context) {
        let fps = self.project.sequence.fps;
        let frame = self.transport.frame();
        let selected = self.selected_actor;
        let bound = selected.is_some_and(|i| self.project.sequence.tracks.contains_key(&i));
        egui::TopBottomPanel::bottom("sequencer")
            .resizable(true)
            .height_range(152. ..=300.)
            .default_height(205.)
            .frame(surface(PANEL, 4))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    glyph(ui, Icon::Scene, 14., DIM);
                    ui.label(RichText::new("Sequencer").strong());
                    ui.separator();
                    ui.label("Shot_1");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text("Close Sequencer")
                            .clicked()
                        {
                            self.toggle_sequencer();
                        }
                        ui.menu_button(format!("{fps} fps"), |ui| {
                            for rate in RATES {
                                if ui
                                    .selectable_label(fps == rate, format!("{rate} fps"))
                                    .clicked()
                                {
                                    self.project.sequence.fps = rate;
                                    self.dirty |= rate != fps;
                                    ui.close_menu();
                                }
                            }
                        })
                        .response
                        .on_hover_text("Display rate");
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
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
                    ui.add(
                        egui::TextEdit::singleline(&mut self.track_search)
                            .hint_text("Search Tracks")
                            .desired_width(126.),
                    );
                    let key = ui
                        .add_enabled(bound, egui::Button::new("◇  Key Transform"))
                        .on_hover_text(
                            "Set or replace the selected actor's transform key at the playhead",
                        );
                    if key.clicked() {
                        if let Some(actor) = selected {
                            self.set_transform_key(actor);
                        }
                    }
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("test-seq-key"), key.rect));
                    ui.menu_button("Track", |ui| {
                        if let Some(actor) = selected {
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
                        } else {
                            ui.weak("Select a bound actor");
                        }
                    });
                });

                let track_width = (ui.available_width() * 0.26).clamp(130., 218.);
                let (ruler, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.), Sense::hover());
                let time = Rect::from_min_max(ruler.min + egui::vec2(track_width, 0.), ruler.max);
                ui.painter().rect_filled(ruler, 0., BG);
                ui.painter().text(
                    ruler.left_center() + egui::vec2(6., 0.),
                    egui::Align2::LEFT_CENTER,
                    format!("{frame:04}  /  {LAST_FRAME:04}"),
                    egui::FontId::monospace(12.),
                    TEXT,
                );
                let x = |f: u32| {
                    time.left() + 5. + f as f32 / LAST_FRAME as f32 * (time.width() - 10.).max(1.)
                };
                let to_frame = |p: Pos2| {
                    ((p.x - x(0)) / (x(LAST_FRAME) - x(0)) * LAST_FRAME as f32)
                        .round()
                        .clamp(0., LAST_FRAME as f32) as u32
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
                let step = if time.width() < 500. && fps < 30 {
                    fps * 2
                } else {
                    fps
                };
                for f in (0..=LAST_FRAME).step_by(step as usize) {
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
                let color = C::from_rgb(214, 59, 53);
                let playhead = x(self.transport.frame());
                ui.painter().line_segment(
                    [Pos2::new(x(0), time.top()), Pos2::new(x(0), time.bottom())],
                    Stroke::new(2_f32, C::from_rgb(65, 172, 89)),
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(x(LAST_FRAME), time.top()),
                        Pos2::new(x(LAST_FRAME), time.bottom()),
                    ],
                    Stroke::new(2_f32, color),
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(playhead, time.top()),
                        Pos2::new(playhead, time.bottom()),
                    ],
                    Stroke::new(2_f32, color),
                );
                let search = self.track_search.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("sequencer_tracks")
                    .max_height((ui.available_height() - 32.).max(22.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.project.sequence.tracks.is_empty() {
                            ui.weak("Select an actor and click Add to animate its transform.");
                        }
                        for (&actor, keys) in &self.project.sequence.tracks {
                            let name = &self.project.actors[actor].name;
                            if !name.to_lowercase().contains(&search) {
                                continue;
                            }
                            ui.push_id(actor, |ui| {
                                let (row, _) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 22.),
                                    Sense::hover(),
                                );
                                let left = Rect::from_min_max(
                                    row.min,
                                    Pos2::new(time.left(), row.bottom()),
                                );
                                let right =
                                    Rect::from_min_max(Pos2::new(time.left(), row.top()), row.max);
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
                                ui.painter().with_clip_rect(left.shrink(2.)).text(
                                    left.left_center() + egui::vec2(6., 0.),
                                    egui::Align2::LEFT_CENTER,
                                    format!("{}  ·  Transform", truncate(name, 22)),
                                    egui::FontId::proportional(12.),
                                    TEXT,
                                );
                                if ui
                                    .interact(left, ui.id().with("binding"), Sense::click())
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
                                    ui.painter().rect_filled(clip, 2., C::from_rgb(54, 58, 64));
                                }
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(playhead, row.top()),
                                        Pos2::new(playhead, row.bottom()),
                                    ],
                                    Stroke::new(1_f32, color),
                                );
                                for &f in keys.keys() {
                                    let center = Pos2::new(x(f), row.center().y);
                                    let points = [
                                        egui::vec2(0., -4.),
                                        egui::vec2(4., 0.),
                                        egui::vec2(0., 4.),
                                        egui::vec2(-4., 0.),
                                    ];
                                    ui.painter().add(egui::Shape::convex_polygon(
                                        points.into_iter().map(|v| center + v).collect(),
                                        if active && self.transport.frame() == f {
                                            C::WHITE
                                        } else {
                                            DIM
                                        },
                                        Stroke::NONE,
                                    ));
                                }
                                let hit = ui.interact(right, ui.id().with("keys"), Sense::click());
                                if hit.clicked() {
                                    if let Some(p) = hit.interact_pointer_pos() {
                                        pick = Some(actor);
                                        scrub = Some(
                                            keys.keys()
                                                .copied()
                                                .filter(|&f| (x(f) - p.x).abs() <= 6.)
                                                .min_by(|&a, &b| {
                                                    (x(a) - p.x)
                                                        .abs()
                                                        .total_cmp(&(x(b) - p.x).abs())
                                                })
                                                .unwrap_or_else(|| to_frame(p)),
                                        );
                                    }
                                }
                            });
                        }
                    });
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

                ui.separator();
                ui.horizontal(|ui| {
                    let frame = self.transport.frame();
                    let keys = selected.and_then(|i| self.project.sequence.tracks.get(&i));
                    let prev = keys.and_then(|k| k.range(..frame).next_back().map(|(&f, _)| f));
                    let next = keys
                        .and_then(|k| k.range(frame.saturating_add(1)..).next().map(|(&f, _)| f));
                    if transport_button(ui, "Go to start", true, -1., Marker::Bar).clicked() {
                        self.seek_sequence(0);
                    }
                    if transport_button(ui, "Previous key", prev.is_some(), -1., Marker::Key)
                        .clicked()
                    {
                        if let Some(f) = prev {
                            self.seek_sequence(f);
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
                        if !playing {
                            if frame == LAST_FRAME {
                                self.seek_sequence(0);
                            }
                            self.pose_draft = None;
                        }
                        self.transport.playing = !playing;
                    }
                    if transport_button(ui, "Next frame", true, 1., Marker::Step).clicked() {
                        self.seek_sequence(frame + 1);
                    }
                    if transport_button(ui, "Next key", next.is_some(), 1., Marker::Key).clicked() {
                        if let Some(f) = next {
                            self.seek_sequence(f);
                        }
                    }
                    if transport_button(ui, "Go to end", true, 1., Marker::Bar).clicked() {
                        self.seek_sequence(LAST_FRAME);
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
                                .range(0..=LAST_FRAME)
                                .prefix("Frame "),
                        )
                        .changed()
                    {
                        self.seek_sequence(frame);
                    }
                });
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
