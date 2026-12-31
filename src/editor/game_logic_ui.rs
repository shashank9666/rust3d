//! Visual mission logic. Editing a draft never mutates the running game.
use super::*;
use crate::game_course::logic::{Graph, Kind, Node, EXTENT, LIMIT};
use egui::{pos2, vec2, Align2, FontId};

const EVENT: C = C::from_rgb(251, 147, 105);
const CHECK: C = C::from_rgb(230, 185, 80);
const ACTION: C = C::from_rgb(103, 182, 255);
const GOOD: C = C::from_rgb(87, 215, 164);
const MUTED: C = C::from_rgb(167, 182, 201);
const NODE: Vec2 = Vec2::new(186., 96.);

#[derive(Default)]
pub(super) struct GraphUi {
    pub(super) open: bool,
    selected: Option<usize>,
    link: Option<(usize, usize)>,
    drag: Option<Hit>,
    origin: Vec2,
    scale: f32,
    fit: bool,
    filter: String,
    error: Option<String>,
    undo: Vec<Option<Graph>>,
    redo: Vec<Option<Graph>>,
    merging: bool,
}

#[derive(Copy, Clone)]
enum Hit {
    Input(usize),
    Output(usize, usize),
    Body(usize),
    Space,
}

fn tint(k: &Kind) -> C {
    if k.event() {
        EVENT
    } else if k.outputs() == 2 {
        CHECK
    } else if matches!(k, Kind::Win) {
        GOOD
    } else if matches!(k, Kind::Fail { .. }) {
        C::from_rgb(255, 112, 125)
    } else {
        ACTION
    }
}

fn summary(kind: &Kind) -> String {
    use Kind::*;
    let s = match kind {
        Begin => "When play begins".into(),
        Timer { seconds } => format!("After {seconds:.1} s"),
        Enter { radius, once, .. } => {
            format!("{radius:.1} m / {}", if *once { "once" } else { "repeat" })
        }
        Interact { prompt, .. } => prompt.clone(),
        Set { flag, value } => format!("{flag} = {value}"),
        Branch { flag } => format!("{flag}?"),
        Add { points } => format!("{points:+} points"),
        AtLeast { points } => format!("Score >= {points}?"),
        Objective { text } | Fail { text } => text.clone(),
        Win => "Complete mission".into(),
    };
    if s.chars().count() > 21 {
        format!("{}...", s.chars().take(18).collect::<String>())
    } else {
        s
    }
}
fn socket(rect: Rect, port: Option<usize>, branch: bool) -> Pos2 {
    let y = if branch && port == Some(0) { 0.54 } else { 0.8 };
    pos2(
        if port.is_some() {
            rect.right()
        } else {
            rect.left()
        },
        rect.top() + rect.height() * y,
    )
}
fn cable(p: &egui::Painter, a: Pos2, b: Pos2, color: C) {
    let d = vec2(((b.x - a.x).abs() * 0.42 + 16.).min(135.), 0.);
    p.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [a, a + d, b - d, b],
        false,
        C::TRANSPARENT,
        Stroke::new(2_f32, color),
    ));
}
fn line(ui: &mut egui::Ui, label: &str, s: &mut String, len: usize) {
    let caption = ui.label(label);
    ui.add(
        egui::TextEdit::singleline(s)
            .desired_width(ui.available_width())
            .char_limit(len),
    )
    .labelled_by(caption.id);
}
fn inspect(ui: &mut egui::Ui, kind: &mut Kind, spawn: Vec3, goal: Vec3, selected: Option<Vec3>) {
    use Kind::*;
    if let Interact { prompt, .. } = kind {
        line(ui, "Prompt", prompt, 96);
    }
    match kind {
        Interact {
            center,
            radius,
            once,
            ..
        }
        | Enter {
            center,
            radius,
            once,
        } => {
            ui.checkbox(once, "Only once per run");
            ui.separator();
            ui.label("Zone centre (m)");
            ui.horizontal_wrapped(|ui| {
                for (name, v) in [
                    ("X", &mut center.x),
                    ("Y", &mut center.y),
                    ("Z", &mut center.z),
                ] {
                    ui.add(
                        egui::DragValue::new(v)
                            .speed(0.05)
                            .prefix(format!("{name} "))
                            .range(-100000. ..=100000.),
                    );
                }
            });
            ui.add(
                egui::DragValue::new(radius)
                    .speed(0.05)
                    .range(0.1..=30.)
                    .prefix("Radius  ")
                    .suffix(" m"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button("Spawn").clicked() {
                    *center = spawn;
                }
                if ui.button("Goal").clicked() {
                    *center = goal;
                }
                if ui
                    .add_enabled(selected.is_some(), egui::Button::new("Selection"))
                    .on_hover_text("Copy the selected saved actor's position. Not a live binding.")
                    .clicked()
                {
                    if let Some(p) = selected {
                        *center = p;
                    }
                }
            });
            ui.small("Distance from player feet. No line-of-sight check.");
        }
        Timer { seconds } => {
            ui.add(
                egui::DragValue::new(seconds)
                    .speed(0.1)
                    .range(0.1..=3600.)
                    .suffix(" seconds"),
            );
            ui.small("Once after gameplay starts. Pause freezes this clock.");
        }
        Set { flag, .. } | Branch { flag } => {
            line(ui, "Flag name", flag, 32);
            ui.small("Case-sensitive. Starts false.");
        }
        Add { points } | AtLeast { points } => {
            ui.add(
                egui::DragValue::new(points)
                    .range(-999999..=999999)
                    .suffix(" points"),
            );
            ui.small("Score starts at zero each run.");
        }
        Objective { text } => line(ui, "HUD objective", text, 96),
        Fail { text } => line(ui, "Failure message", text, 96),
        Win => {
            ui.label("Starts the outro, then shows the mission success message.");
        }
        Begin => {
            ui.label("Fires once after the intro and again on restart.");
        }
    }
    if let Set { value, .. } = kind {
        ui.checkbox(value, "Set to true");
    }
}
impl GraphUi {
    fn reset_selection(&mut self) {
        self.selected = None;
        self.link = None;
        self.drag = None;
        self.error = None;
        self.fit = true;
    }
    fn history(&mut self, graph: &mut Option<Graph>, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(old) = from.pop() {
            to.push(std::mem::replace(graph, old));
            self.reset_selection();
        }
        self.merging = false;
    }
    fn connect(&mut self, g: &mut Graph, i: usize) {
        if let Some((source, port)) = self.link.take() {
            match g.wire(source, port, i) {
                Ok(()) => {
                    self.error = None;
                    self.selected = Some(i);
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        } else {
            self.selected = Some(i);
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui, g: &mut Graph, height: f32) {
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(area);
        p.rect_filled(area, 6., C::from_rgb(18, 22, 30));
        if self.fit || self.scale <= 0. {
            let mut bounds = Rect::NOTHING;
            for n in &g.nodes {
                bounds = bounds.union(Rect::from_min_size(pos2(n.pos[0], n.pos[1]), NODE));
            }
            if g.nodes.is_empty() {
                bounds = Rect::from_min_size(Pos2::ZERO, NODE);
            }
            self.scale = ((area.width() - 48.) / bounds.width())
                .min((height - 48.) / bounds.height())
                .clamp(0.3, 1.25);
            self.origin = area.size() * 0.5 - bounds.center().to_vec2() * self.scale;
            self.fit = false;
        }
        let pointer = ui
            .input(|i| i.pointer.interact_pos())
            .unwrap_or(area.center());
        if response.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta.y);
            if wheel != 0. {
                self.zoom(pointer - area.min, (wheel * 0.004).exp());
            }
        }
        let spacing = 32. * self.scale;
        let mut x = area.left() + self.origin.x.rem_euclid(spacing);
        while x < area.right() {
            let mut y = area.top() + self.origin.y.rem_euclid(spacing);
            while y < area.bottom() {
                p.circle_filled(pos2(x, y), 1., C::from_rgb(53, 61, 74));
                y += spacing;
            }
            x += spacing;
        }
        let rects: Vec<_> = g
            .nodes
            .iter()
            .map(|n| {
                Rect::from_min_size(
                    area.min + self.origin + Vec2::from(n.pos) * self.scale,
                    NODE * self.scale,
                )
            })
            .collect();
        let hit = |pt: Pos2| {
            for (i, &r) in rects.iter().enumerate().rev() {
                let kind = &g.nodes[i].kind;
                if !kind.event() && socket(r, None, false).distance(pt) < 11. {
                    return Hit::Input(i);
                }
                for o in 0..kind.outputs() {
                    if socket(r, Some(o), kind.outputs() == 2).distance(pt)
                        < (11_f32.min(r.height() * 0.12))
                    {
                        return Hit::Output(i, o);
                    }
                }
                if r.contains(pt) {
                    return Hit::Body(i);
                }
            }
            Hit::Space
        };
        let hover = hit(pointer);
        if response.hovered() {
            ui.ctx().set_cursor_icon(match hover {
                Hit::Input(_) | Hit::Output(..) => egui::CursorIcon::PointingHand,
                _ => egui::CursorIcon::Grab,
            });
        }
        if response.drag_started() {
            let start = hit(ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer));
            self.drag = Some(start);
            match start {
                Hit::Output(i, o) => {
                    self.link = Some((i, o));
                    self.selected = Some(i);
                }
                Hit::Body(i) => {
                    self.link = None;
                    self.selected = Some(i);
                }
                _ => {}
            }
        }
        if response.dragged() {
            let delta = response.drag_delta();
            match self.drag {
                Some(Hit::Space) => self.origin += delta,
                Some(Hit::Body(i)) => {
                    for k in 0..2 {
                        g.nodes[i].pos[k] =
                            (g.nodes[i].pos[k] + delta[k] / self.scale).clamp(-EXTENT, EXTENT);
                    }
                }
                _ => {}
            }
            ui.ctx().request_repaint();
        }
        if response.drag_stopped() && matches!(self.drag.take(), Some(Hit::Output(..))) {
            if area.contains(pointer) {
                if let Hit::Input(i) | Hit::Body(i) = hover {
                    self.connect(g, i);
                } else {
                    self.link = None;
                }
            } else {
                self.link = None;
            }
        }
        if response.clicked() {
            self.error = None;
            match hover {
                Hit::Output(i, o) => {
                    self.selected = Some(i);
                    self.link = if self.link == Some((i, o)) {
                        None
                    } else {
                        Some((i, o))
                    };
                }
                Hit::Input(i) | Hit::Body(i) => self.connect(g, i),
                Hit::Space => {
                    self.selected = None;
                    self.link = None;
                }
            }
        }
        if response.secondary_clicked() {
            self.link = None;
            if let Hit::Output(i, o) = hover {
                g.nodes[i].next[o] = None;
            }
        }
        let wire_color = |k: &Kind, port: usize| {
            if k.outputs() == 2 {
                if port == 0 {
                    GOOD
                } else {
                    EVENT
                }
            } else {
                ACTION
            }
        };
        for (i, n) in g.nodes.iter().enumerate() {
            for (o, target) in n.next.iter().enumerate() {
                let start = socket(rects[i], Some(o), n.kind.outputs() == 2);
                if let Some(j) = target {
                    cable(
                        &p,
                        start,
                        socket(rects[*j], None, false),
                        wire_color(&n.kind, o),
                    );
                }
                if self.link == Some((i, o)) {
                    cable(&p, start, pointer, C::WHITE);
                }
            }
        }
        for (i, n) in g.nodes.iter().enumerate() {
            let r = rects[i];
            let k = &n.kind;
            let z = self.scale;
            let accent = tint(k);
            let active = self.selected == Some(i);
            let border = if active {
                accent
            } else {
                C::from_rgb(66, 79, 94)
            };
            p.rect_filled(r, 7., C::from_rgb(33, 40, 53));
            p.rect_filled(
                Rect::from_min_max(r.min, r.right_top() + vec2(0., 30. * z)),
                6.,
                accent.gamma_multiply(0.22),
            );
            p.rect_stroke(
                r,
                7.,
                Stroke::new(if active { 2_f32 } else { 1_f32 }, border),
                StrokeKind::Inside,
            );
            p.text(
                r.min + vec2(12., 15.) * z,
                Align2::LEFT_CENTER,
                k.title(),
                FontId::proportional(15. * z),
                accent,
            );
            p.text(
                r.right_top() + vec2(-10., 15.) * z,
                Align2::RIGHT_CENTER,
                format!("#{}", i + 1),
                FontId::monospace(11. * z),
                MUTED,
            );
            let body = p.with_clip_rect(r.intersect(area).shrink(3.));
            body.text(
                r.min + vec2(12., 49.) * z,
                Align2::LEFT_CENTER,
                summary(k),
                FontId::proportional(12. * z),
                C::WHITE,
            );
            let pin = |at, color| {
                p.circle_filled(at, 6. * z, C::from_rgb(18, 22, 30));
                p.circle_stroke(at, 5.5 * z, Stroke::new(2_f32, color));
            };
            if !k.event() {
                pin(
                    socket(r, None, false),
                    if self.link.is_some() { C::WHITE } else { MUTED },
                );
            }
            for port in 0..k.outputs() {
                let branch = k.outputs() == 2;
                let at = socket(r, Some(port), branch);
                let col = wire_color(k, port);
                pin(at, col);
                if n.next[port].is_some() {
                    p.circle_filled(at, 3. * z, col);
                }
                let label = if !branch {
                    "Next"
                } else if port == 0 {
                    "True"
                } else {
                    "False"
                };
                p.text(
                    at - vec2(12. * z, 0.),
                    Align2::RIGHT_CENTER,
                    label,
                    FontId::proportional(12. * z),
                    col,
                );
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new(("logic-out", i, port)), at));
            }
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("logic-node", i)), r));
        }
    }
    fn zoom(&mut self, at: Vec2, factor: f32) {
        let old = self.scale.max(0.3);
        self.scale = (old * factor).clamp(0.3, 2.);
        self.origin = at + (self.origin - at) * (self.scale / old);
    }
    fn palette(&mut self, ui: &mut egui::Ui, g: &mut Graph, point: Vec3) -> Option<Kind> {
        use Kind::*;
        let mut add = None;
        ui.add_enabled_ui(g.nodes.len() < LIMIT, |ui| {
            let menu = ui.menu_button("+  Add node", |ui| {
                ui.set_min_width(185.);
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .desired_width(175.)
                        .hint_text("Search nodes"),
                );
                let kinds = [
                    Begin,
                    Interact {
                        center: point,
                        radius: 1.2,
                        prompt: "Use".into(),
                        once: false,
                    },
                    Enter {
                        center: point,
                        radius: 1.,
                        once: true,
                    },
                    Timer { seconds: 10. },
                    Branch {
                        flag: "HasKey".into(),
                    },
                    AtLeast { points: 10 },
                    Set {
                        flag: "HasKey".into(),
                        value: true,
                    },
                    Add { points: 10 },
                    Objective {
                        text: "Find the exit".into(),
                    },
                    Win,
                    Fail {
                        text: "Try again".into(),
                    },
                ];
                egui::ScrollArea::vertical()
                    .max_height(350.)
                    .show(ui, |ui| {
                        for (i, k) in kinds.into_iter().enumerate() {
                            if self.filter.is_empty() {
                                match i {
                                    0 => {
                                        ui.small("EVENTS");
                                    }
                                    4 => {
                                        ui.small("CONDITIONS");
                                    }
                                    6 => {
                                        ui.small("ACTIONS");
                                    }
                                    _ => {}
                                }
                            }
                            if !k
                                .title()
                                .to_lowercase()
                                .contains(&self.filter.to_lowercase())
                            {
                                continue;
                            }
                            let occupied = self
                                .link
                                .is_some_and(|(src, port)| g.nodes[src].next[port].is_some());
                            let allowed = (self.link.is_none() || !k.event())
                                && (!occupied || k.outputs() == 1);
                            let item = ui
                                .add_enabled(
                                    allowed,
                                    egui::Button::new(RichText::new(k.title()).color(tint(&k))),
                                )
                                .on_disabled_hover_text(
                                    "Cancel the open wire to add this node separately.",
                                );
                            if matches!(k, Add { .. }) {
                                note_test_control(ui, "game-add-score", &item);
                            }
                            if item.clicked() {
                                add = Some(k);
                                self.filter.clear();
                                ui.close_menu();
                            }
                        }
                    });
            });
            note_test_control(ui, "game-add", &menu.response);
        });
        add
    }
    fn inspector(
        &mut self,
        ui: &mut egui::Ui,
        g: &mut Graph,
        spawn: Vec3,
        goal: Vec3,
        selection: Option<Vec3>,
    ) {
        ui.strong("Inspector");
        ui.separator();
        let Some(id) = self.selected.filter(|&i| i < g.nodes.len()) else {
            ui.label("Select a node to edit its settings.");
            ui.add_space(6.);
            ui.colored_label(EVENT, "Events");
            ui.small("Start an action on play, time, entry or E.");
            ui.colored_label(CHECK, "Conditions");
            ui.small("Route execution to True or False.");
            ui.colored_label(ACTION, "Actions");
            ui.small("Set flags, change score or objectives, win or fail.");
            return;
        };
        ui.push_id(id, |ui| {
            ui.colored_label(
                tint(&g.nodes[id].kind),
                format!("#{}  {}", id + 1, g.nodes[id].kind.title()),
            );
            inspect(ui, &mut g.nodes[id].kind, spawn, goal, selection);
            for o in 0..g.nodes[id].kind.outputs() {
                ui.separator();
                ui.label(if g.nodes[id].kind.outputs() == 1 {
                    "Next"
                } else if o == 0 {
                    "True"
                } else {
                    "False"
                });
                let old = g.nodes[id].next[o];
                let mut new = old;
                let label = |j: usize| format!("#{}  {}", j + 1, g.nodes[j].kind.title());
                egui::ComboBox::from_id_salt(("logic-target", o))
                    .width(ui.available_width() - 8.)
                    .selected_text(old.map_or_else(|| "Not connected".into(), label))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut new, None, "Not connected");
                        for (j, n) in g.nodes.iter().enumerate() {
                            if j != id && !n.kind.event() {
                                ui.selectable_value(&mut new, Some(j), label(j));
                            }
                        }
                    });
                if new != old {
                    self.link = None;
                    self.error = if let Some(j) = new {
                        g.wire(id, o, j).err().map(|e| e.to_string())
                    } else {
                        g.nodes[id].next[o] = None;
                        None
                    };
                }
            }
            ui.separator();
            if mission_button(ui, "delete-node", "Delete node", true).clicked() {
                g.remove(id);
                self.selected = None;
                self.link = None;
                self.error = None;
            }
        });
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        draft: &mut Course,
        selection: Option<Vec3>,
        height: f32,
    ) {
        if draft.challenge.is_some() {
            ui.label("Timed interactions already control this mission. Turn them off in Mission before creating a graph.");
            return;
        }
        let keys = !ui.ctx().wants_keyboard_input() && !ui.memory(|m| m.any_popup_open());
        let mut undo = keys
            && ui.input(|i| {
                i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z)
            });
        let mut redo = keys
            && ui.input(|i| {
                i.modifiers.command
                    && (i.key_pressed(egui::Key::Y)
                        || i.modifiers.shift && i.key_pressed(egui::Key::Z))
            });
        let mut add = None;
        let spawn = draft.spawn_eye - Vec3::Y * 1.6;
        let goal = draft.goal;
        let width = ui.available_width();
        let sidebar = (width * 0.25).clamp(180., 258.);
        let mid = vec2((width - sidebar) * 0.5, height * 0.5);
        let mut disable = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(g) = draft.logic.as_mut() {
                add = self.palette(ui, g, selection.unwrap_or(goal));
                ui.separator();
            }
            undo |= mission_button(ui, "graph-undo", "Undo", !self.undo.is_empty()).clicked();
            redo |= mission_button(ui, "graph-redo", "Redo", !self.redo.is_empty()).clicked();
            if let Some(g) = draft.logic.as_ref() {
                ui.separator();
                if ui.button("-").clicked() {
                    self.zoom(mid, 0.85);
                }
                ui.monospace(format!("{:.0}%", self.scale * 100.));
                if ui.button("+").clicked() {
                    self.zoom(mid, 1.18);
                }
                if ui.button("Fit").clicked() {
                    self.fit = true;
                }
                ui.separator();
                ui.small(format!("{} / {LIMIT} nodes", g.nodes.len()));
                disable = ui
                    .button("Remove graph")
                    .on_hover_text("Switch to the simple goal. Undo before saving to restore.")
                    .clicked();
            }
        });
        if undo || redo {
            self.history(&mut draft.logic, redo);
        }
        let before = draft.logic.clone();
        if disable {
            draft.logic = None;
            self.reset_selection();
        }
        if draft.logic.is_none() {
            ui.add_space(22.);
            ui.heading("What should happen when the player acts?");
            ui.label("Choose a starting point. Game Logic replaces automatic goal completion for this mission.");
            ui.add_space(10.);
            ui.horizontal_wrapped(|ui| {
                if mission_button(ui, "key-exit", "Key & exit", true).clicked() {
                    draft.logic = Some(Graph::starter(draft));
                    self.reset_selection();
                }
                if mission_button(ui, "empty-graph", "Start empty", true).clicked() {
                    draft.logic = Some(Graph::default());
                    self.reset_selection();
                }
            });
            ui.add_space(8.);
            ui.small("Key & exit: press E at spawn, then E at the goal. Visit the exit first to test the locked branch.");
            ui.add_space(22.);
        } else if let Some(graph) = draft.logic.as_mut() {
            if let Some(kind) = add {
                let mut pos = (mid - self.origin) / self.scale.max(0.3) - NODE * 0.5;
                if let Some(i) = self.selected {
                    pos = Vec2::from(graph.nodes[i].pos) + vec2(230., 0.);
                }
                for _ in 0..LIMIT {
                    if !graph.nodes.iter().any(|n| {
                        let d = (Vec2::from(n.pos) - pos).abs();
                        d.x < 200. && d.y < 112.
                    }) {
                        break;
                    }
                    pos.y += 125.;
                }
                // Splice an action into an existing wire without losing the old destination.
                let downstream = self
                    .link
                    .and_then(|(from, port)| graph.nodes[from].next[port]);
                if let Some(j) = downstream {
                    let destination = Vec2::from(graph.nodes[j].pos);
                    let candidate = destination + vec2(230., 0.);
                    if graph.nodes[j].next == [None, None]
                        && candidate.x <= EXTENT
                        && graph.nodes.iter().all(|n| {
                            let d = (Vec2::from(n.pos) - candidate).abs();
                            d.x >= 200. || d.y >= 112.
                        })
                    {
                        graph.nodes[j].pos = candidate.into();
                        pos = destination;
                    }
                }
                let i = graph.nodes.len();
                graph.nodes.push(Node {
                    pos: pos.clamp(Vec2::splat(-EXTENT), Vec2::splat(EXTENT)).into(),
                    kind,
                    next: [downstream, None],
                });
                if !graph.nodes[i].kind.event() {
                    self.connect(graph, i);
                }
                self.selected = Some(i);
                self.link = None;
                self.fit = true;
            }
            if keys && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.link = None;
                self.error = None;
            }
            if keys && self.drag.is_none() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                if let Some(i) = self.selected.take() {
                    graph.remove(i);
                    self.link = None;
                }
            }
            ui.horizontal_top(|ui| {
                let w = (ui.available_width() - sidebar - ui.spacing().item_spacing.x).max(120.);
                ui.allocate_ui_with_layout(
                    vec2(w, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.canvas(ui, graph, height);
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(sidebar, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(sidebar);
                        egui::ScrollArea::vertical()
                            .id_salt("node-properties")
                            .max_height(height)
                            .show(ui, |ui| self.inspector(ui, graph, spawn, goal, selection));
                    },
                );
            });
            if let Some(e) = &self.error {
                ui.colored_label(ERROR, e);
            } else if self.link.is_some() {
                ui.colored_label(
                    ACTION,
                    "Choose a destination or use + Add node to insert an action. Esc cancels.",
                );
            } else if let Err(e) = graph.validate() {
                ui.colored_label(CHECK, e.to_string());
            } else {
                ui.colored_label(GOOD,"Links valid   /   Drag a pin to connect. Right-click an output to unlink. Drag empty space to pan.");
            }
        }
        let held = ui.input(|i| i.pointer.primary_down()) || ui.ctx().wants_keyboard_input();
        if draft.logic != before {
            if !self.merging {
                if self.undo.len() >= 64 {
                    self.undo.remove(0);
                }
                self.undo.push(before);
            }
            self.redo.clear();
            self.merging = held;
            ui.ctx().request_repaint();
        }
        if !held {
            self.merging = false;
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "native wgpu graph editing, gameplay and standalone controls"]
fn game_graph_ui_wires_and_runs_key_exit() -> anyhow::Result<()> {
    use crate::game_course::Phase;
    use egui::{Event, Id, Key, Modifiers, PointerButton};
    let temp = tempfile::tempdir()?;
    let project = Project::create(temp.path(), "Game Logic")?;
    project.save()?;
    let gpu = crate::editor::tests::offscreen_gpu()?;
    eprintln!("Game Logic adapter: {:?}", gpu.adapter.get_info());
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.chrome.performance.override_percent = Some(25);
    app.chrome.performance.shadow_tier = 0;
    let ctx = egui::Context::default();
    theme(&ctx);
    ctx.style_mut(|s| s.animation_time = 0.);
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let clock = std::cell::Cell::new(0.);
    let frame = |app: &mut Editor, events| {
        clock.set(clock.get() + 1. / 30.);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1360., 840.))),
                focused: true,
                time: Some(clock.get()),
                predicted_dt: 1. / 30.,
                events,
                ..Default::default()
            },
            |c| app.draw(c),
        );
        textures.borrow_mut().append(out.textures_delta);
        out.shapes
    };
    let settle = |app: &mut Editor| {
        for _ in 0..3 {
            frame(app, vec![]);
        }
    };
    let point = |id| {
        ctx.data(|d| d.get_temp::<Rect>(id))
            .expect("game logic control")
            .center()
    };
    let pointer = |pos, button, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    let click = |app: &mut Editor, p, button| {
        for pressed in [true, false] {
            frame(app, pointer(p, button, pressed));
        }
        settle(app);
    };
    let action = |app: &mut Editor, label: &'static str| {
        click(
            app,
            point(Id::new(("mission-setup", label))),
            PointerButton::Primary,
        )
    };
    let node = |i: usize| point(Id::new(("logic-node", i)));
    let output = |i: usize, port: usize| {
        ctx.data(|d| d.get_temp::<Pos2>(Id::new(("logic-out", i, port))))
            .unwrap()
    };
    let drag = |app: &mut Editor, from: Pos2, to: Pos2| {
        frame(app, pointer(from, PointerButton::Primary, true));
        frame(app, vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        frame(app, vec![Event::PointerMoved(to)]);
        frame(app, pointer(to, PointerButton::Primary, false));
        settle(app);
    };
    settle(&mut app);
    click(
        &mut app,
        point(Id::new("toolbar-game-logic")),
        PointerButton::Primary,
    );
    action(&mut app, "key-exit");
    let graph = |app: &Editor| {
        app.mission_setup
            .as_ref()
            .unwrap()
            .draft
            .logic
            .clone()
            .unwrap()
    };
    assert_eq!(graph(&app).nodes.len(), 9);
    let before = graph(&app);
    drag(&mut app, node(1), node(1) + vec2(42., 0.));
    assert_ne!(graph(&app).nodes[1].pos, before.nodes[1].pos);
    action(&mut app, "graph-undo");
    assert_eq!(graph(&app), before);
    action(&mut app, "graph-redo");
    assert_ne!(graph(&app), before);
    click(&mut app, output(6, 0), PointerButton::Secondary);
    assert_eq!(graph(&app).nodes[6].next[0], None);
    drag(&mut app, output(6, 0), node(7));
    assert_eq!(graph(&app).nodes[6].next[0], Some(7));
    // Click the live Set Flag output and insert an action from the palette.
    click(&mut app, output(3, 0), PointerButton::Primary);
    action(&mut app, "game-add");
    action(&mut app, "game-add-score");
    assert_eq!(graph(&app).nodes[3].next[0], Some(9));
    assert_eq!(graph(&app).nodes[9].next[0], Some(4));
    action(&mut app, "graph-undo");
    assert_eq!(graph(&app).nodes[3].next[0], Some(4));
    action(&mut app, "graph-redo");
    click(&mut app, node(6), PointerButton::Primary);
    let expected = graph(&app);
    if let Some(path) = std::env::var_os("RUST3D_GAME_GRAPH_CAPTURE") {
        let shapes = frame(&mut app, vec![Event::PointerMoved(pos2(5., 5.))]);
        crate::editor::tests::snapshot(&gpu, &ctx, shapes, textures.take(), [1360, 840], path)?;
    }
    action(&mut app, "save-and-play");
    assert!(app.play_test.is_some(), "{}", app.status.1);
    let root = app.project.root.clone();
    assert_eq!(
        Course::load(&root)?.unwrap().logic.as_ref(),
        Some(&expected)
    );
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let play = |app: &mut Editor| {
        frame(app, vec![key(Key::E, true)]);
        frame(app, vec![key(Key::E, false)]);
        assert!(app.graph_test_run().objective().starts_with("Key found"));
        assert_eq!(app.graph_test_run().logic.score, 10);
        frame(app, vec![key(Key::W, true)]);
        for _ in 0..26 {
            frame(app, vec![]);
        }
        frame(app, vec![key(Key::W, false)]);
        frame(app, vec![key(Key::E, true)]);
        assert_eq!(app.graph_test_run().phase, Phase::Complete);
    };
    frame(&mut app, vec![key(Key::F3, true)]);
    frame(&mut app, vec![key(Key::F3, false)]);
    assert_eq!(
        ctx.data(|d| d.get_temp::<bool>(Id::new("play-logic-visible"))),
        Some(true)
    );
    play(&mut app);
    settle(&mut app);
    let state = &app.graph_test_run().logic;
    assert!(state.flag("HasKey"));
    let trace = state.trace().expect("editor trace");
    assert_eq!(trace.back().unwrap().id, 7);
    assert!(trace
        .iter()
        .any(|row| row.id == 6 && row.branch == Some(true)));
    assert!(trace.iter().any(|row| row.id == 9 && row.score == 10));
    if let Some(path) = std::env::var_os("RUST3D_LOGIC_TRACE_CAPTURE") {
        let shapes = frame(&mut app, vec![]);
        crate::editor::tests::snapshot(&gpu, &ctx, shapes, textures.take(), [1360, 840], path)?;
    }
    app.stop_play_test(&ctx);
    app.open_game_logic();
    assert_eq!(graph(&app), expected);
    #[cfg(windows)]
    if let Some(exe) = std::env::var_os("RUST3D_GAME_TEST_EXE") {
        let out = tempfile::tempdir()?;
        let launcher = crate::play_package::export_windows_game(
            &root,
            std::path::Path::new(&exe),
            &out.path().join("Game"),
        )?;
        let data = crate::play_package::bundled_project_for(&launcher).unwrap();
        assert_eq!(
            Course::load(&data)?.unwrap().logic.as_ref(),
            Some(&expected)
        );
        let mut game = crate::editor::StandaloneGame::open(&gpu, &data)?;
        let ctx = egui::Context::default();
        let mut step = |events| {
            clock.set(clock.get() + 1. / 30.);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 400.))),
                    focused: true,
                    time: Some(clock.get()),
                    predicted_dt: 1. / 30.,
                    events,
                    ..Default::default()
                },
                |c| game.test_editor().draw_play_session(c, true),
            );
        };
        step(vec![]);
        step(vec![key(Key::E, true)]);
        step(vec![key(Key::E, false), key(Key::W, true)]);
        for _ in 0..26 {
            step(vec![]);
        }
        step(vec![key(Key::W, false)]);
        step(vec![key(Key::E, true)]);
        assert_eq!(game.test_editor().graph_test_run().phase, Phase::Complete);
        assert_eq!(game.test_editor().graph_test_run().logic.score, 10);
        assert!(game.test_editor().graph_test_run().logic.trace().is_none());
        eprintln!(
            "Completed packaged graph via standalone input; launcher {} bytes",
            std::fs::metadata(&launcher)?.len()
        );
    }
    Ok(())
}
