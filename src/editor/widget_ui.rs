#[path = "widget_templates.rs"]
mod widget_templates;

use super::{commands::Action, egui, Editor};
use crate::widget_blueprint::{
    Command, Event, Op, Runtime, Widget, WidgetBlueprint, WidgetKind, Wire, CANVAS, GRAPH, MAX_TEXT,
};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

const BG: Color32 = Color32::from_rgb(24, 28, 35);
const ACCENT: Color32 = Color32::from_rgb(94, 182, 255);
const WINDOW: &str = "widget-blueprint-studio";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Designer,
    Graph,
    Preview,
}

#[derive(Default)]
pub(super) struct WidgetUi {
    pub(super) open: bool,
    tab: Tab,
    widget: Option<u32>,
    node: Option<u32>,
    output: Option<(u32, u8)>,
    runtime: Option<Runtime>,
    message: Option<String>,
    merge: bool,
    templates: widget_templates::TemplatesUi,
}
impl WidgetUi {
    fn active_runtime(&self) -> Option<&Runtime> {
        if self.open && self.tab == Tab::Preview {
            self.runtime.as_ref()
        } else {
            None
        }
    }

    pub(super) fn actor_visible(&self, index: usize, authored: bool) -> bool {
        self.active_runtime()
            .map_or(authored, |rt| rt.actor_visible(index, authored))
    }

    pub(super) fn actor_transform(&self, index: usize, authored: glam::Mat4) -> glam::Mat4 {
        self.active_runtime()
            .map_or(authored, |rt| rt.actor_transform(index, authored))
    }

    pub(super) fn reset_after_history(&mut self) {
        self.runtime = None;
        self.output = None;
        self.merge = false;
    }
}

impl Editor {
    pub(super) fn widget_blueprint_window(&mut self, ctx: &egui::Context) {
        if !self.widget_ui.open || self.exit_prompt || self.project_prompt.is_some() {
            return;
        }
        let mut state = std::mem::take(&mut self.widget_ui);
        let old = self.project.widget_blueprint.clone();
        let mut open = true;
        let mut commands = Vec::new();
        let mut save = false;
        let screen = ctx.screen_rect();
        egui::Window::new("Widget Blueprint Studio")
            .id(egui::Id::new(WINDOW))
            .open(&mut open)
            .default_pos(screen.min + Vec2::new(52., 76.))
            .default_size(Vec2::new(
                (screen.width() - 104.).clamp(560., 1100.),
                (screen.height() - 144.).clamp(380., 690.),
            ))
            .min_size(Vec2::new(510., 330.))
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut state.tab, Tab::Designer, "Designer");
                    let graph = ui.selectable_value(&mut state.tab, Tab::Graph, "Event Graph");
                    hook(&graph, "widget-tab-graph");
                    let preview =
                        ui.selectable_value(&mut state.tab, Tab::Preview, "Interactive Preview");
                    hook(&preview, "widget-tab-preview");
                    ui.separator();
                    let save_button = ui.button("Save Project");
                    hook(&save_button, "widget-save");
                    save = save_button.clicked();
                });
                if let Some(message) = &state.message {
                    ui.colored_label(Color32::LIGHT_RED, message);
                }
                ui.separator();
                if !matches!(state.tab, Tab::Preview) {
                    if state.runtime.take().is_some() {
                        ctx.request_repaint();
                    }
                }
                let doc = &mut self.project.widget_blueprint;
                match state.tab {
                    Tab::Designer => designer(ui, doc, &mut state),
                    Tab::Graph => graph_editor(ui, doc, &mut state, &self.project.actors),
                    Tab::Preview => {
                        if state.runtime.is_none() {
                            let mut rt = Runtime::new(doc);
                            commands.extend(rt.fire(doc, Event::Start));
                            ctx.request_repaint();
                            state.runtime = Some(rt);
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Restart Preview").clicked() {
                                let mut rt = Runtime::new(doc);
                                commands.extend(rt.fire(doc, Event::Start));
                                ctx.request_repaint();
                                state.runtime = Some(rt);
                            }
                            ui.weak(format!("Sequence frame {}", self.transport.frame()));
                        });
                        ui.weak(
                            "Click the live controls. Runtime values do not change saved defaults.",
                        );
                        let rt = state.runtime.as_mut().unwrap();
                        for event in preview_canvas(ui, &mut rt.widgets) {
                            commands.extend(rt.fire(doc, event));
                            ctx.request_repaint();
                        }
                    }
                }
            });
        if self.project.widget_blueprint != old {
            match self.project.widget_blueprint.validate().and_then(|()| {
                self.project
                    .widget_blueprint
                    .validate_actors(self.project.actors.len())
            }) {
                Ok(()) => {
                    self.dirty = true;
                    let before = self.history_snapshot_with_widgets(&old);
                    state.merge = self.record_widget_edit(before, state.merge);
                    state.runtime = None;
                }
                Err(error) => {
                    self.project.widget_blueprint = old;
                    state.message = Some(error.to_string());
                    state.merge = false;
                }
            }
        } else if !ctx.input(|i| i.pointer.primary_down()) && !ctx.wants_keyboard_input() {
            state.merge = false;
        }
        for command in commands {
            match command {
                Command::Play => {
                    self.show_sequencer = true;
                    self.run_sequence_shortcut(Action::SeqPlay);
                }
                Command::Pause => self.run_sequence_shortcut(Action::SeqPause),
                Command::Seek(frame) => self.seek_sequence(frame),
            }
            ctx.request_repaint();
        }
        if save {
            self.save();
        }
        state.open = open;
        if !open {
            ctx.request_repaint();
            state.reset_after_history();
        }
        self.widget_ui = state;
    }
}

fn hook(response: &egui::Response, id: &str) {
    #[cfg(test)]
    response
        .ctx
        .data_mut(|d| d.insert_temp(egui::Id::new(id), response.rect));
    #[cfg(not(test))]
    let _ = (response, id);
}
fn capped_text(ui: &mut egui::Ui, text: &mut String) {
    ui.add(
        egui::TextEdit::singleline(text)
            .char_limit(MAX_TEXT)
            .desired_width(160.),
    );
}
fn canvas_area(ui: &mut egui::Ui) -> (Rect, f32) {
    let factor = (ui.available_width() / CANVAS[0])
        .min(ui.available_height().max(180.) / CANVAS[1])
        .min(1.5);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(CANVAS[0], CANVAS[1]) * factor, Sense::hover());
    ui.painter().rect_filled(rect, 5., BG);
    (rect, factor)
}
fn scaled_rect(canvas: Rect, scale: f32, w: &Widget) -> Rect {
    Rect::from_min_size(
        canvas.min + Vec2::new(w.rect[0], w.rect[1]) * scale,
        Vec2::new(w.rect[2], w.rect[3]) * scale,
    )
}
fn widget_art(ui: &egui::Ui, rect: Rect, widget: &Widget, scale: f32, ghost: bool) {
    let [r, g, b] = widget.color;
    let color = Color32::from_rgb(r, g, b).gamma_multiply(if ghost { 0.4 } else { 1. });
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if matches!(widget.kind, WidgetKind::Panel | WidgetKind::Button) {
        painter.rect_filled(rect, 4., color);
    }
    if widget.kind != WidgetKind::Panel || !widget.text.is_empty() {
        let text = if widget.kind == WidgetKind::Checkbox {
            format!(
                "{}  {}",
                if widget.checked { "[x]" } else { "[ ]" },
                widget.text
            )
        } else {
            widget.text.clone()
        };
        painter.text(
            rect.left_center() + Vec2::new(7., 0.),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional((14. * scale).clamp(10., 24.)),
            Color32::WHITE,
        );
    }
}
fn constrain(w: &mut Widget) {
    w.rect[2] = w.rect[2].clamp(24., CANVAS[0]);
    w.rect[3] = w.rect[3].clamp(20., CANVAS[1]);
    w.rect[0] = w.rect[0].clamp(0., CANVAS[0] - w.rect[2]);
    w.rect[1] = w.rect[1].clamp(0., CANVAS[1] - w.rect[3]);
}
fn designer(ui: &mut egui::Ui, doc: &mut WidgetBlueprint, state: &mut WidgetUi) {
    ui.horizontal_wrapped(|ui| {
        for kind in WidgetKind::ALL {
            let button = ui.button(format!("+ {}", kind.label()));
            if kind == WidgetKind::Button {
                hook(&button, "widget-add-button");
            }
            if kind == WidgetKind::Label {
                hook(&button, "widget-add-label");
            }
            if button.clicked() {
                if let Some(id) = doc.add_widget(kind) {
                    state.widget = Some(id);
                } else {
                    state.message = Some("Widget limit reached.".into());
                }
            }
        }
    });
    widget_templates::draw(ui, doc, &mut state.templates, &mut state.widget);
    ui.weak("Drag widgets on the canvas. Use the inspector for exact size and position.");
    ui.columns(3, |cols| {
        cols[0].strong("Hierarchy");
        let mut reorder = None;
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("widget_hierarchy")
            .max_height(115.)
            .show(&mut cols[0], |ui| {
                for w in doc.widgets.iter().rev() {
                    if ui
                        .selectable_label(
                            state.widget == Some(w.id),
                            format!("{}  {}", w.kind.label(), w.text),
                        )
                        .clicked()
                    {
                        state.widget = Some(w.id);
                    }
                }
            });
        if let Some(id) = state.widget {
            cols[0].horizontal_wrapped(|ui| {
                if ui.small_button("Bring forward").clicked() {
                    reorder = Some((id, true));
                }
                if ui.small_button("Send back").clicked() {
                    reorder = Some((id, false));
                }
                if ui.small_button("Delete").clicked() {
                    remove = Some(id);
                }
            });
        }
        if let Some((id, up)) = reorder {
            if let Some(i) = doc.widgets.iter().position(|w| w.id == id) {
                let j = if up {
                    i.saturating_add(1).min(doc.widgets.len() - 1)
                } else {
                    i.saturating_sub(1)
                };
                doc.widgets.swap(i, j);
            }
        }
        if let Some(id) = remove {
            doc.remove_widget(id);
            state.widget = None;
        }
        cols[1].strong("Widget");
        if let Some(w) = doc.widgets.iter_mut().find(|w| Some(w.id) == state.widget) {
            capped_text(&mut cols[1], &mut w.text);
            cols[1].checkbox(&mut w.visible, "Visible by default");
            if w.kind == WidgetKind::Checkbox {
                cols[1].checkbox(&mut w.checked, "Checked by default");
            }
            if matches!(w.kind, WidgetKind::Panel | WidgetKind::Button) {
                cols[1].color_edit_button_srgb(&mut w.color);
            }
            cols[2].strong("Layout");
            for (i, name) in ["X", "Y", "Width", "Height"].into_iter().enumerate() {
                cols[2].horizontal(|ui| {
                    ui.label(name);
                    ui.add(
                        egui::DragValue::new(&mut w.rect[i])
                            .speed(1.)
                            .fixed_decimals(0),
                    );
                });
            }
            constrain(w);
        } else {
            cols[1].weak("Select a widget.");
        }
    });
    ui.add_space(8.);
    let (canvas, scale) = canvas_area(ui);
    if scale <= 0. {
        return;
    }
    let clip = ui.clip_rect().intersect(canvas);
    ui.scope(|ui| {
        ui.set_clip_rect(clip);
        for w in &doc.widgets {
            let r = scaled_rect(canvas, scale, w);
            widget_art(ui, r, w, scale, !w.visible);
            if state.widget == Some(w.id) {
                ui.painter().rect_stroke(
                    r,
                    3.,
                    Stroke::new(1.5_f32, ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
        }
        for w in &mut doc.widgets {
            let response = ui.interact(
                scaled_rect(canvas, scale, w),
                ui.id().with(("widget-design", w.id)),
                Sense::click_and_drag(),
            );
            if response.clicked() || response.drag_started() {
                state.widget = Some(w.id);
            }
            if response.dragged() {
                let d = response.drag_delta() / scale;
                w.rect[0] += d.x;
                w.rect[1] += d.y;
                constrain(w);
            }
        }
    });
}

fn preview_canvas(ui: &mut egui::Ui, widgets: &mut [Widget]) -> Vec<Event> {
    let (canvas, scale) = canvas_area(ui);
    let mut events = Vec::new();
    if scale <= 0. {
        return events;
    }
    ui.scope(|ui| {
        ui.set_clip_rect(canvas.intersect(ui.clip_rect()));
        for w in widgets.iter_mut().filter(|w| w.visible) {
            let rect = scaled_rect(canvas, scale, w);
            if matches!(w.kind, WidgetKind::Button | WidgetKind::Checkbox) {
                let response =
                    ui.interact(rect, ui.id().with(("widget-preview", w.id)), Sense::click());
                hook(&response, &format!("widget-live-{}", w.id));
                response.widget_info(|| {
                    if w.kind == WidgetKind::Checkbox {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Checkbox,
                            true,
                            w.checked,
                            &w.text,
                        )
                    } else {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &w.text)
                    }
                });
                if response.clicked() {
                    if w.kind == WidgetKind::Checkbox {
                        w.checked = !w.checked;
                        events.push(Event::Change(w.id));
                    } else {
                        events.push(Event::Click(w.id));
                    }
                }
                widget_art(ui, rect, w, scale, false);
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_stroke(
                        rect,
                        4.,
                        Stroke::new(1_f32, ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
            } else {
                widget_art(ui, rect, w, scale, false);
                if w.kind == WidgetKind::Panel {
                    // A visible panel above a control should intercept pointer clicks.
                    ui.interact(rect, ui.id().with(("widget-panel", w.id)), Sense::click());
                }
            }
        }
    });
    events
}

fn pick<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    key: &str,
    value: &mut Option<T>,
    items: &[(T, String)],
) {
    let name = items
        .iter()
        .find(|(id, _)| Some(*id) == *value)
        .map_or("Unbound", |(_, name)| name);
    egui::ComboBox::from_id_salt(key)
        .selected_text(name)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "Unbound");
            for (id, name) in items {
                ui.selectable_value(value, Some(*id), name);
            }
        });
}
fn graph_editor(
    ui: &mut egui::Ui,
    doc: &mut WidgetBlueprint,
    state: &mut WidgetUi,
    actors: &[crate::project::Actor],
) {
    let button = doc
        .widgets
        .iter()
        .find(|w| w.kind == WidgetKind::Button)
        .map(|w| w.id);
    let checkbox = doc
        .widgets
        .iter()
        .find(|w| w.kind == WidgetKind::Checkbox)
        .map(|w| w.id);
    let label = doc
        .widgets
        .iter()
        .find(|w| w.kind == WidgetKind::Label)
        .map(|w| w.id);
    let variable = doc.variables.first().map(|v| v.id);
    ui.horizontal_wrapped(|ui| {
        ui.menu_button("+ Node", |ui| {
            for op in [
                Op::OnStart,
                Op::OnClick { widget: None },
                Op::OnChange { widget: None },
                Op::SetText {
                    widget: label,
                    text: "Action fired".into(),
                },
                Op::SetVisible {
                    widget: label,
                    value: false,
                },
                Op::SetBool {
                    variable,
                    value: true,
                },
                Op::Branch { variable },
                Op::ReadCheckbox {
                    widget: checkbox,
                    variable,
                },
                Op::Function {
                    name: "New Function".into(),
                },
                Op::Call { function: None },
                Op::Return,
                Op::SetActorVisible {
                    actor: None,
                    value: true,
                },
                Op::SetActorOffset {
                    actor: None,
                    metres: [0.; 3],
                },
                Op::SetActorYaw {
                    actor: None,
                    degrees: 0.,
                },
                Op::ResetActor { actor: None },
                Op::Play,
                Op::Pause,
                Op::Seek { frame: 0 },
            ] {
                if ui.button(op.label()).clicked() {
                    if let Some(id) = doc.add_node(op) {
                        state.node = Some(id);
                        state.message = None;
                    } else {
                        state.message = Some("Event already exists or node limit reached.".into());
                    }
                    ui.close_menu();
                }
            }
        });
        let quick = ui.add_enabled(
            button.is_some()
                && label.is_some()
                && !doc
                    .nodes
                    .iter()
                    .any(|n| n.op.event() == button.map(Event::Click)),
            egui::Button::new("Example: Button changes label"),
        );
        hook(&quick, "widget-example");
        if quick.clicked() {
            let mut draft = doc.clone();
            if let (Some(a), Some(b)) = (
                draft.add_node(Op::OnClick { widget: button }),
                draft.add_node(Op::SetText {
                    widget: label,
                    text: "Button clicked!".into(),
                }),
            ) {
                if draft
                    .connect(Wire {
                        from: a,
                        port: 0,
                        to: b,
                    })
                    .is_ok()
                {
                    *doc = draft;
                    state.node = Some(a);
                }
            }
        }
        if ui.small_button("+ Boolean").clicked() {
            doc.add_variable();
        }
        if ui.small_button("Cancel Wire").clicked() {
            state.output = None;
        }
    });
    ui.weak(if state.output.is_some() { "Click an In pin to connect the selected output." }
        else { "Click an output, then an In pin. Right-click a connected output to disconnect. Drag node headers to arrange." });
    egui::CollapsingHeader::new("Variables").show(ui, |ui| {
        let mut remove = None;
        for var in &mut doc.variables {
            ui.push_id(var.id, |ui| {
                ui.horizontal(|ui| {
                    capped_text(ui, &mut var.name);
                    ui.checkbox(&mut var.initial, "Default");
                    if ui.small_button("Delete").clicked() {
                        remove = Some(var.id);
                    }
                })
            });
        }
        if let Some(id) = remove {
            doc.remove_variable(id);
        }
    });
    if let Some(id) = state.node {
        let mut remove = false;
        let functions: Vec<_> = doc
            .nodes
            .iter()
            .filter_map(|n| match &n.op {
                Op::Function { name } => Some((n.id, format!("{name} #{}", n.id))),
                _ => None,
            })
            .collect();
        if let Some(node) = doc.nodes.iter_mut().find(|n| n.id == id) {
            let widgets = |kind: Option<WidgetKind>| -> Vec<_> {
                doc.widgets
                    .iter()
                    .filter(|w| kind.is_none_or(|k| k == w.kind))
                    .map(|w| (w.id, format!("{} #{} · {}", w.kind.label(), w.id, w.text)))
                    .collect()
            };
            let variables: Vec<_> = doc
                .variables
                .iter()
                .map(|v| (v.id, format!("{} #{}", v.name, v.id)))
                .collect();
            let actor_options = || -> Vec<_> {
                actors
                    .iter()
                    .enumerate()
                    .filter(|(_, actor)| {
                        !matches!(
                            actor.scene,
                            Some(
                                crate::project::SceneActor::CineCamera(_)
                                    | crate::project::SceneActor::Camera(_)
                            )
                        )
                    })
                    .map(|(i, actor)| (i, format!("{} #{}", actor.name, i + 1)))
                    .collect()
            };
            ui.push_id(id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(node.op.label());
                    match &mut node.op {
                        Op::OnClick { widget } => {
                            pick(ui, "widget", widget, &widgets(Some(WidgetKind::Button)))
                        }
                        Op::OnChange { widget } => {
                            pick(ui, "widget", widget, &widgets(Some(WidgetKind::Checkbox)))
                        }
                        Op::SetText { widget, text } => {
                            pick(ui, "widget", widget, &widgets(None));
                            capped_text(ui, text);
                        }
                        Op::SetVisible { widget, value } => {
                            pick(ui, "widget", widget, &widgets(None));
                            ui.checkbox(value, "Visible");
                        }
                        Op::SetBool { variable, value } => {
                            pick(ui, "var", variable, &variables);
                            ui.checkbox(value, "Value");
                        }
                        Op::Branch { variable } => pick(ui, "var", variable, &variables),
                        Op::ReadCheckbox { widget, variable } => {
                            pick(ui, "widget", widget, &widgets(Some(WidgetKind::Checkbox)));
                            pick(ui, "var", variable, &variables);
                        }
                        Op::Function { name } => capped_text(ui, name),
                        Op::Call { function } => pick(ui, "function", function, &functions),
                        Op::SetActorVisible { actor, value } => {
                            pick(ui, "actor", actor, &actor_options());
                            ui.checkbox(value, "Visible");
                        }
                        Op::SetActorOffset { actor, metres } => {
                            pick(ui, "actor", actor, &actor_options());
                            for (v, label) in metres.iter_mut().zip(["X", "Y", "Z"]) {
                                ui.label(label);
                                ui.add(egui::DragValue::new(v).speed(0.1).range(-10000. ..=10000.));
                            }
                        }
                        Op::SetActorYaw { actor, degrees } => {
                            pick(ui, "actor", actor, &actor_options());
                            ui.add(
                                egui::DragValue::new(degrees)
                                    .range(-360. ..=360.)
                                    .suffix("°"),
                            );
                        }
                        Op::ResetActor { actor } => pick(ui, "actor", actor, &actor_options()),
                        Op::Seek { frame } => {
                            ui.add(
                                egui::DragValue::new(frame)
                                    .range(0..=crate::sequence::MAX_DURATION_FRAMES - 1),
                            );
                        }
                        _ => {}
                    }
                    remove = ui.small_button("Delete Node").clicked();
                })
            });
        }
        if remove {
            doc.remove_node(id);
            state.node = None;
            state.output = None;
        }
    }
    egui::ScrollArea::both()
        .id_salt("widget_graph_canvas")
        .max_height(520.)
        .show(ui, |ui| {
            let (board, _) = ui.allocate_exact_size(Vec2::new(GRAPH[0], GRAPH[1]), Sense::hover());
            ui.painter().rect_filled(board, 4., BG);
            let pos = |p: [f32; 2]| board.min + Vec2::new(p[0], p[1]);
            let outlet = |p: Pos2, port: u8| p + Vec2::new(169., 33. + f32::from(port) * 16.);
            let inlet = |p: Pos2| p + Vec2::new(2., 33.);
            for wire in &doc.wires {
                if let Some((a, b)) = doc
                    .nodes
                    .iter()
                    .find(|n| n.id == wire.from)
                    .zip(doc.nodes.iter().find(|n| n.id == wire.to))
                {
                    let start = outlet(pos(a.pos), wire.port);
                    let end = inlet(pos(b.pos));
                    let dx = ((end.x - start.x).abs() * 0.5).max(32.);
                    ui.painter()
                        .add(egui::epaint::CubicBezierShape::from_points_stroke(
                            [
                                start,
                                start + Vec2::new(dx, 0.),
                                end - Vec2::new(dx, 0.),
                                end,
                            ],
                            false,
                            Color32::TRANSPARENT,
                            Stroke::new(2_f32, ACCENT),
                        ));
                }
            }
            let mut connect = None;
            let mut disconnect = None;
            for node in &mut doc.nodes {
                let xy = pos(node.pos);
                let r = Rect::from_min_size(xy, Vec2::new(172., 64.));
                ui.painter()
                    .rect_filled(r, 4., Color32::from_rgb(42, 51, 64));
                let header = Rect::from_min_size(xy, Vec2::new(172., 24.));
                ui.painter().rect_filled(
                    header,
                    4.,
                    if state.node == Some(node.id) {
                        Color32::from_rgb(38, 89, 139)
                    } else if node.op.is_event() {
                        Color32::from_rgb(117, 60, 57)
                    } else {
                        Color32::from_rgb(55, 68, 85)
                    },
                );
                ui.painter().text(
                    header.left_center() + Vec2::new(7., 0.),
                    egui::Align2::LEFT_CENTER,
                    node.op.label(),
                    egui::FontId::proportional(13.),
                    Color32::WHITE,
                );
                let head = ui.interact(
                    header,
                    ui.id().with(("node", node.id)),
                    Sense::click_and_drag(),
                );
                if head.clicked() || head.drag_started() {
                    state.node = Some(node.id);
                }
                if head.dragged() {
                    let delta = head.drag_delta();
                    node.pos[0] = (node.pos[0] + delta.x).clamp(0., GRAPH[0] - 172.);
                    node.pos[1] = (node.pos[1] + delta.y).clamp(0., GRAPH[1] - 64.);
                }
                if node.op.has_input() {
                    let p = inlet(xy);
                    let response = ui.interact(
                        Rect::from_center_size(p + Vec2::new(13., 0.), Vec2::new(33., 16.)),
                        ui.id().with(("in", node.id)),
                        Sense::click(),
                    );
                    hook(&response, &format!("widget-pin-in-{}", node.id));
                    ui.painter().circle_filled(p, 4., ACCENT);
                    ui.painter().text(
                        p + Vec2::new(7., 0.),
                        egui::Align2::LEFT_CENTER,
                        "In",
                        egui::FontId::proportional(11.),
                        Color32::WHITE,
                    );
                    if response.clicked() {
                        state.node = Some(node.id);
                        if let Some((from, port)) = state.output {
                            connect = Some(Wire {
                                from,
                                port,
                                to: node.id,
                            });
                        }
                    }
                }
                for (port, label) in node.op.outputs().iter().enumerate() {
                    let port = port as u8;
                    let p = outlet(xy, port);
                    let response = ui.interact(
                        Rect::from_center_size(p - Vec2::new(17., 0.), Vec2::new(42., 16.)),
                        ui.id().with(("out", node.id, port)),
                        Sense::click(),
                    );
                    hook(&response, &format!("widget-pin-out-{}-{port}", node.id));
                    ui.painter().circle_filled(
                        p,
                        4.,
                        if state.output == Some((node.id, port)) {
                            Color32::YELLOW
                        } else {
                            ACCENT
                        },
                    );
                    ui.painter().text(
                        p - Vec2::new(7., 0.),
                        egui::Align2::RIGHT_CENTER,
                        label,
                        egui::FontId::proportional(11.),
                        Color32::WHITE,
                    );
                    if response.clicked() {
                        state.output = Some((node.id, port));
                        state.node = Some(node.id);
                    }
                    if response.secondary_clicked() {
                        disconnect = Some((node.id, port));
                    }
                }
            }
            if let Some((id, port)) = disconnect {
                doc.wires.retain(|w| (w.from, w.port) != (id, port));
                state.output = None;
            }
            if let Some(wire) = connect {
                match doc.connect(wire) {
                    Ok(()) => {
                        state.output = None;
                        state.message = None;
                    }
                    Err(error) => state.message = Some(error.to_string()),
                }
            }
        });
}
