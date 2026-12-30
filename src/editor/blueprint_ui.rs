//! Native Blueprint graph window. Wiring and evaluation live in the Blueprint model.
use super::{Editor, BG, BLUE, DIM, ERROR, LINE, PANEL, TEXT, TOOL};
use crate::blueprint::{Blueprint, Channel, Node, NodeId, NodeKind, Wire, PLACE_LIMIT};
use crate::blueprint::state_machine::{Comparison, DEFAULT_INPUT_NAME, Guard, MatchMode, NamedInput, MAX_FADE, MAX_NAMED_INPUTS, MAX_STATES, MAX_TIME, MIN_TIME, PARAMETER_LIMIT, Transition};
use eframe::egui::{
    self, epaint::CubicBezierShape, Align2, Color32 as Color, FontId, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2,
};

const NODE_W: f32 = 164.;
const NODE_H: f32 = 92.;
const BOARD: Vec2 = egui::vec2(1308., 780.);
const WIRE: Color = Color::from_rgb(92, 214, 165);
const NAVY: Color = Color::from_rgb(48, 77, 107);

#[derive(Default)]
pub(super) struct BlueprintUi {
    open: bool,
    selected: Option<NodeId>,
    wire_from: Option<NodeId>,
    drag_source: Option<NodeId>,
    message: Option<String>,
    merge_pointer_edit: bool,
    node_query: String,
    context_query: String,
    context_spawn: [f32; 2],
    focus_context_search: bool,
    machine_state: Option<(NodeId, usize)>,
    machine_input: Option<(NodeId, u8)>,
    machine_parameter: Option<(NodeId, u8, u32, f32)>,
}

impl BlueprintUi {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn reset_after_history(&mut self) {
        self.selected = None;
        self.wire_from = None;
        self.drag_source = None;
        self.message = None;
        self.machine_state = None;
        self.machine_parameter = None;
        self.machine_input = None;
        self.merge_pointer_edit = false;
    }
}

impl Editor {
    pub(super) fn open_blueprints(&mut self) {
        self.blueprint_ui.open = true;
    }

    pub(super) fn blueprint_window(&mut self, ctx: &egui::Context) {
        if !self.blueprint_ui.open || self.exit_prompt || self.project_prompt.is_some() {
            self.blueprint_ui.merge_pointer_edit = false;
            self.blueprint_ui.drag_source = None;
            return;
        }
        let before = self.project.blueprint.clone();
        let merge = self.blueprint_ui.merge_pointer_edit;
        let pointer_down = ctx.input(|i| i.pointer.primary_down());
        let mut open = self.blueprint_ui.open;
        let window = egui::Window::new("Scene Blueprints")
            .default_size([1020., 500.])
            .min_size([540., 290.])
            .default_pos([65., 86.])
            .open(&mut open);
        window.show(ctx, |ui| {
            let graph = &mut self.project.blueprint;
            let state = &mut self.blueprint_ui;
            let actor = self.selected_actor;
            let actors = &self.project.actors;
            let frame = self.transport.frame();
            let fps = self.project.sequence.fps;
            ui.horizontal_wrapped(|ui| {
                let palette = ui.menu_button("+ Node", |ui| {
                    if let Some(kind) = node_palette(ui, &mut state.node_query, false) {
                        let pos = spawn_position(graph);
                        self.dirty |= add_node(graph, state, kind, pos);
                    }
                });
                palette.response.on_hover_text("Create a signal, transform, or pose node");
                let wave = ui
                    .add_enabled(
                        graph.is_empty() && actor.is_some(),
                        egui::Button::new("Demo: Wave Selected Actor"),
                    )
                    .on_hover_text("Start an empty graph with a sine-wave Y offset for the selected actor");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-blueprint-wave"), wave.rect));
                if wave.clicked() {
                    if let Some(actor) = actor {
                        match graph.wave(actor, actors.len()) {
                            Ok(id) => {
                                state.selected = Some(id);
                                state.message = None;
                                self.dirty = true;
                            }
                            Err(err) => state.message = Some(err.to_string()),
                        }
                    }
                }
                let timed_move = ui
                    .add_enabled(
                        actor.is_some(),
                        egui::Button::new("Preset: Timed Move"),
                    )
                    .on_hover_text("Add editable nodes: move the selected actor on X over one second starting at the playhead");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-blueprint-timed-move"), timed_move.rect));
                if timed_move.clicked() {
                    if let Some(actor) = actor {
                        let start = frame as f32 / fps as f32;
                        match graph.timed_move(actor, actors.len(), start) {
                            Ok(id) => {
                                state.selected = Some(id);
                                state.message = None;
                                self.dirty = true;
                            }
                            Err(err) => state.message = Some(err.to_string()),
                        }
                    }
                }
                ui.separator();
                ui.monospace(format!("Frame {frame:04} · {:.2} s", frame as f32 / fps as f32));
            });
            ui.weak(if state.wire_from.is_some() {
                "Choose an input pin to connect. Click the highlighted output again to cancel."
            } else {
                "Drag a node by its title. Drag an output to an input, or click both pins. Right-click an input to disconnect."
            });
            if let Some(message) = &state.message {
                ui.colored_label(ERROR, message);
            }
            ui.separator();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(177.);
                    ui.set_min_height(255.);
                    egui::ScrollArea::vertical().id_salt("blueprint-node-inspector")
                        .max_height(ui.available_height().max(255.))
                        .show(ui, |ui| {
                            self.dirty |= inspector(ui, graph, state, actors, &self.project.assets, frame, fps);
                        });
                });
                ui.separator();
                ui.vertical(|ui| {
                    self.dirty |= board(ui, graph, state, actors);
                });
            });
        });
        self.blueprint_ui.open = open;
        let merge_next = if self.project.blueprint != before {
            let snapshot = self.history_snapshot_with_graph(&before);
            self.record_blueprint_edit(snapshot, merge)
        } else {
            merge
        };
        self.blueprint_ui.merge_pointer_edit = pointer_down && merge_next;
    }
}

fn node_palette(ui: &mut egui::Ui, query: &mut String, focus: bool) -> Option<NodeKind> {
    ui.set_min_width(195.);
    let search = ui.add(egui::TextEdit::singleline(query)
        .hint_text("Search nodes")
        .desired_width(190.));
    if focus {
        search.request_focus();
    }
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-blueprint-palette-search"), search.rect));
    let query = query.trim().to_ascii_lowercase();
    let mut found = false;
    for kind in [
        NodeKind::Time,
        NodeKind::Number { value: 1. },
        NodeKind::Add,
        NodeKind::Multiply,
        NodeKind::Sine,
        NodeKind::LoopPhase { period: 2. },
        NodeKind::ActionProgress { start: 1., duration: 2. },
        NodeKind::Output { actor: None, channel: Channel::MoveY },
        NodeKind::ClipBlend { actor: None, clips: [0, 1] },
        NodeKind::StateMachine { actor: None },
    ] {
        if kind.name().to_ascii_lowercase().contains(&query) {
            found = true;
            let response = ui.button(kind.name());
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-blueprint-create", kind.name())), response.rect));
            if response.clicked() {
                ui.close_menu();
                return Some(kind);
            }
        }
    }
    if !found {
        ui.weak("No matching nodes");
    }
    None
}

fn add_node(graph: &mut Blueprint, state: &mut BlueprintUi, kind: NodeKind, pos: [f32; 2]) -> bool {
    match graph.add(kind, pos) {
        Ok(id) => {
            state.selected = Some(id);
            state.message = None;
            true
        }
        Err(err) => {
            state.message = Some(err.to_string());
            false
        }
    }
}

fn spawn_position(graph: &Blueprint) -> [f32; 2] {
    for row in 0..6 {
        for column in 0..7 {
            let pt = [18. + column as f32 * 180., 20. + row as f32 * 108.];
            if graph.nodes.values().all(|node| {
                (node.position[0] - pt[0]).abs() >= NODE_W
                    || (node.position[1] - pt[1]).abs() >= NODE_H
            }) {
                return pt;
            }
        }
    }
    let spread = (graph.nodes.len() % 17) as f32 * 7.;
    [16. + spread, 20. + spread]
}

fn inspector(
    ui: &mut egui::Ui,
    graph: &mut Blueprint,
    state: &mut BlueprintUi,
    actors: &[crate::project::Actor],
    assets: &[crate::project::Asset],
    frame: u32,
    fps: u32,
) -> bool {
    ui.label(egui::RichText::new("Node Details").strong());
    ui.add_space(5.);
    let Some(id) = state.selected else {
        ui.weak("Select a node.");
        return false;
    };
    let Some(node) = graph.nodes.get(&id).copied() else {
        state.selected = None;
        return false;
    };
    ui.label(node.kind.name());
    let mut changed = false;
    match node.kind {
        NodeKind::Number { mut value } => {
            ui.label("Value");
            if ui
                .add(
                    egui::DragValue::new(&mut value)
                        .speed(0.05)
                        .range(-100_000. ..=100_000.),
                )
                .changed()
            {
                graph.nodes.get_mut(&id).unwrap().kind = NodeKind::Number { value };
                changed = true;
            }
        }
        NodeKind::Output {
            mut actor,
            mut channel,
        } => {
            ui.label("Scene Actor");
            egui::ComboBox::from_id_salt("blueprint_actor")
                .width(156.)
                .selected_text(actor_name(actors, actor))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut actor, None, "Unbound");
                    for (index, item) in actors.iter().enumerate() {
                        ui.selectable_value(&mut actor, Some(index), &item.name);
                    }
                });
            ui.label("Target property");
            egui::ComboBox::from_id_salt("blueprint_channel")
                .width(156.)
                .selected_text(channel.label())
                .show_ui(ui, |ui| {
                    for candidate in Channel::ALL {
                        ui.selectable_value(&mut channel, candidate, candidate.label());
                    }
                });
            if node.kind != (NodeKind::Output { actor, channel }) {
                match graph.set_output(id, actor, channel, actors.len()) {
                    Ok(()) => {
                        changed = true;
                        state.message = None;
                    }
                    Err(err) => state.message = Some(err.to_string()),
                }
            }
            ui.weak("Position and rotation add after Sequencer keys; scale multiplies the keyed or base scale.");
            if !graph.wires.iter().any(|wire| wire.target == id) {
                ui.weak("No value connected.");
            }
        }
        NodeKind::ClipBlend { mut actor, mut clips } => {
            let clips_for = |index: usize| {
                let item = actors.get(index).filter(|item| item.scene.is_none())?;
                let rig = assets.get(item.asset)?.mesh.rig.as_ref()?;
                (rig.clips.len() >= 2).then_some(rig.clips.as_slice())
            };
            ui.label("Rig actor");
            let original_actor = actor;
            egui::ComboBox::from_id_salt(("clip-blend-actor", id)).width(156.)
                .selected_text(actor_name(actors, actor))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut actor, None, "Unbound");
                    for (index, item) in actors.iter().enumerate() {
                        if clips_for(index).is_some() {
                            ui.selectable_value(&mut actor, Some(index), &item.name);
                        }
                    }
                });
            if actor != original_actor { clips = [0, 1]; }
            if let Some(list) = actor.and_then(clips_for) {
                for (slot, label) in [(0, "Clip at 0"), (1, "Clip at 1")] {
                    ui.label(label);
                    egui::ComboBox::from_id_salt(("clip-blend-end", id, slot)).width(156.)
                        .selected_text(list.get(clips[slot]).map_or("Missing clip", |clip| &clip.name))
                        .show_ui(ui, |ui| {
                            for (i, clip) in list.iter().enumerate() {
                                ui.selectable_value(&mut clips[slot], i, format!("{}: {}", i + 1, clip.name));
                            }
                        });
                }
            } else {
                ui.weak("Choose a rig actor with at least two clips.");
            }
            if node.kind != (NodeKind::ClipBlend { actor, clips }) {
                match graph.set_clip_blend(id, actor, clips, actors.len()) {
                    Ok(()) => { changed = true; state.message = None; }
                    Err(err) => state.message = Some(err.to_string()),
                }
            }
            if actor.and_then(|i| actors.get(i)).is_some_and(|a| !a.animation_sections.is_empty()) {
                ui.weak("Inactive: this actor has Sequencer clip sections.");
            }
            if !graph.wires.iter().any(|wire| wire.target == id) {
                ui.weak("Connect a 0–1 signal to Weight.");
            }
            ui.weak("Loops both in-place clips on the sequence clock.");
        }
        NodeKind::StateMachine { actor } => {
            changed |= machine_inspector(ui, graph, state, actors, assets, id, actor, frame, fps);
        }
        NodeKind::LoopPhase { mut period } => {
            ui.weak("Repeats a 0-to-1 cycle using Sequencer time.");
            if ui
                .add(
                    egui::DragValue::new(&mut period)
                        .range(0.01..=3600.)
                        .speed(0.05)
                        .prefix("Period ")
                        .suffix(" s"),
                )
                .changed()
            {
                graph.nodes.get_mut(&id).unwrap().kind = NodeKind::LoopPhase { period };
                changed = true;
            }
        }
        NodeKind::ActionProgress {
            mut start,
            mut duration,
        } => {
            ui.weak("Eases from 0 to 1 during the action and holds its final value.");
            let a = ui
                .add(
                    egui::DragValue::new(&mut start)
                        .range(0. ..=3600.)
                        .speed(0.05)
                        .prefix("Start ")
                        .suffix(" s"),
                )
                .changed();
            let b = ui
                .add(
                    egui::DragValue::new(&mut duration)
                        .range(0.01..=3600.)
                        .speed(0.05)
                        .prefix("Duration ")
                        .suffix(" s"),
                )
                .changed();
            if a || b {
                graph.nodes.get_mut(&id).unwrap().kind =
                    NodeKind::ActionProgress { start, duration };
                changed = true;
            }
        }
        NodeKind::Time => {
            ui.weak("Time in seconds follows the Sequencer playhead.");
        }
        NodeKind::Add => {
            ui.weak("Output = A + B.");
        }
        NodeKind::Multiply => {
            ui.weak("Output = A × B.");
        }
        NodeKind::Sine => {
            ui.weak("Input is cycles, not radians. Output ranges from −1 to 1.");
        }
    }
    if let Some(signal) = graph.preview(id, frame, fps) {
        ui.add_space(5.);
        ui.monospace(format!("Signal: {signal:.3}"));
    }
    ui.add_space(9.);
    if ui.small_button("Delete Node").clicked() {
        graph.delete(id);
        state.selected = None;
        if state.wire_from == Some(id) {
            state.wire_from = None;
        }
        state.message = None;
        changed = true;
    }
    changed
}

fn machine_inspector(
    ui: &mut egui::Ui, graph: &mut Blueprint, edit: &mut BlueprintUi,
    actors: &[crate::project::Actor], assets: &[crate::project::Asset],
    id: NodeId, binding: Option<usize>, frame: u32, fps: u32,
) -> bool {
    let Some(original) = graph.state_machines.get(&id).cloned() else { return false };
    let mut machine = original.clone();
    let mut actor = binding;
    let clips_for = |i: usize| {
        let actor = actors.get(i).filter(|a| a.scene.is_none())?;
        let rig = assets.get(actor.asset)?.mesh.rig.as_ref()?;
        (!rig.clips.is_empty()).then_some(rig.clips.as_slice())
    };
    ui.label("Rig actor");
    egui::ComboBox::from_id_salt(("machine-actor", id)).width(156.)
        .selected_text(actor_name(actors, actor)).show_ui(ui, |ui| {
            ui.selectable_value(&mut actor, None, "Unbound");
            for (index, a) in actors.iter().enumerate() {
                if clips_for(index).is_some() { ui.selectable_value(&mut actor, Some(index), &a.name); }
            }
        });
    let clips = actor.and_then(clips_for);
    if actor != binding && actor.is_some() && machine.states.is_empty() {
        machine.push_state(0);
    }
    if actor.and_then(|i| actors.get(i)).is_some_and(|a| !a.animation_sections.is_empty()) {
        ui.weak("Inactive while this actor has Sequencer clip sections.");
    }
    if clips.is_some_and(|list| machine.states.iter().any(|s| s.clip >= list.len())) {
        ui.weak("Inactive: choose valid clips for every state.");
    }
    if let Some(pose) = machine.at_frame(f64::from(frame), fps) {
        let active = &machine.states[pose.current.index].name;
        let timing = match pose.blend_from {
            Some((source, weight)) => format!("{} → {active} ({:.0}%)", machine.states[source.index].name, 100. * weight),
            None => format!("Active: {active}"),
        };
        ui.label(timing);
    }
    ui.add_space(4.);
    let parameter = egui::CollapsingHeader::new("Transition Inputs")
        .id_salt(("state-parameter", id))
        .show(ui, |ui| {
            let mut input = edit.machine_input.filter(|&(node, slot)| node == id && machine.input_keys(slot).is_some())
                .map_or(0, |(_, slot)| slot);
            egui::ComboBox::from_id_salt(("machine-input", id)).width(156.)
                .selected_text(machine.inputs.get(&input).map_or(DEFAULT_INPUT_NAME, |track| &track.name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut input, 0, DEFAULT_INPUT_NAME);
                    for (&slot, track) in &machine.inputs {
                        ui.selectable_value(&mut input, slot, &track.name);
                    }
                });
            let add = ui.add_enabled(machine.inputs.len() < usize::from(MAX_NAMED_INPUTS),
                egui::Button::new("Add input"));
            #[cfg(test)]
            register_blueprint_control(ui, egui::Id::new("test-blueprint-add-input"), &add);
            if add.clicked() {
                if let Some(slot) = machine.add_input() { input = slot; }
            }
            if let Some(track) = machine.inputs.get(&input) {
                let name_id = egui::Id::new(("machine-input-name", id, input));
                let mut name = ui.memory(|m| m.has_focus(name_id))
                    .then(|| ui.ctx().data(|d| d.get_temp::<String>(name_id))).flatten()
                    .unwrap_or_else(|| track.name.clone());
                let response = ui.add(egui::TextEdit::singleline(&mut name).id(name_id)
                    .desired_width(156.).hint_text("Input name").char_limit(32));
                if response.changed() {
                    let trimmed = name.trim();
                    if machine.valid_input_name(input, trimmed) {
                        machine.inputs.get_mut(&input).unwrap().name = trimmed.to_owned();
                    } else {
                        ui.weak("Use a distinct, non-empty name.");
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(name_id, name));
                }
                if ui.add_enabled(!machine.input_in_use(input), egui::Button::new("Remove input and keys"))
                    .on_disabled_hover_text("Reassign any transitions using this input first.").clicked()
                {
                    machine.inputs.remove(&input);
                    input = 0;
                }
            }
            edit.machine_input = Some((id, input));
            let tracked = machine.input_value(input, frame);
            ui.monospace(format!("Frame {frame:04}  Value {tracked:.3}"));
            let mut value = edit.machine_parameter.filter(|&(node, slot, at, _)| node == id && at == frame && slot == input)
                .map_or(tracked, |(_, _, _, value)| value);
            ui.add(egui::DragValue::new(&mut value).speed(0.05)
                .range(-PARAMETER_LIMIT..=PARAMETER_LIMIT).prefix("Value "));
            let mut key = None;
            let set = ui.button("Key value at playhead");
            if set.clicked() { key = Some(value); }
            ui.horizontal(|ui| {
                if ui.small_button("Key 0").clicked() { key = Some(0.); }
                let one = ui.small_button("Key 1");
                #[cfg(test)]
                register_blueprint_control(ui, egui::Id::new("test-blueprint-parameter-key-one"), &one);
                if one.clicked() { key = Some(1.); }
            });
            if let Some(key) = key {
                match machine.set_input_key(input, frame, key) {
                    Ok(()) => { value = key; edit.message = None; }
                    Err(error) => { edit.message = Some(error.to_string()); }
                }
            }
            if ui.add_enabled(machine.input_keys(input).is_some_and(|keys| keys.contains_key(&frame)),
                egui::Button::new("Remove key here")).clicked()
            {
                if let Some(keys) = machine.input_keys_mut(input) { keys.remove(&frame); }
                value = machine.input_value(input, frame);
            }
            edit.machine_parameter = Some((id, input, frame, value));
            ui.weak(format!("{} keys; holds between keys.", machine.input_keys(input).map_or(0, |keys| keys.len())));
        });
    #[cfg(test)]
    register_blueprint_control(ui, egui::Id::new("test-blueprint-parameter-panel"), &parameter.header_response);
    #[cfg(not(test))]
    let _ = parameter;
    let add = ui.add_enabled(clips.is_some() && machine.states.len() < MAX_STATES, egui::Button::new("Add state"));
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-blueprint-add-state"), add.rect));
    if add.clicked() {
        if let Some(list) = clips {
            let clip = (0..list.len()).find(|&i| !machine.states.iter().any(|s| s.clip == i)).unwrap_or(0);
            edit.machine_state = machine.push_state(clip).map(|slot| (id, slot));
        }
    }
    if !machine.states.is_empty() {
        let labels = machine.states.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        ui.label("Entry state");
        choose_machine_state(ui, (id, "entry"), &labels, &mut machine.entry);
        let mut slot = edit.machine_state.filter(|&(node, slot)| node == id && slot < labels.len())
            .map_or(machine.entry, |(_, slot)| slot);
        ui.label("Edit state");
        choose_machine_state(ui, (id, "selected"), &labels, &mut slot);
        edit.machine_state = Some((id, slot));
        let input_labels = &machine.inputs;
        let state = &mut machine.states[slot];
        let name_id = egui::Id::new(("machine-state-name", id, slot));
        let mut input = ui.memory(|m| m.has_focus(name_id))
            .then(|| ui.ctx().data(|d| d.get_temp::<String>(name_id))).flatten()
            .unwrap_or_else(|| state.name.clone());
        let name = ui.add(egui::TextEdit::singleline(&mut input).id(name_id)
            .hint_text("State name").desired_width(156.).char_limit(48));
        if name.changed() {
            let trimmed = input.trim();
            if !trimmed.is_empty() && !labels.iter().enumerate().any(|(i, label)| i != slot && label.to_lowercase() == trimmed.to_lowercase()) {
                state.name = trimmed.to_owned();
            }
            ui.ctx().data_mut(|d| d.insert_temp(name_id, input));
        }
        ui.label("Animation clip");
        if let Some(clips) = clips {
            egui::ComboBox::from_id_salt(("machine-clip", id)).width(156.)
                .selected_text(clips.get(state.clip).map_or("Missing clip", |clip| &clip.name))
                .show_ui(ui, |ui| {
                    for (i, clip) in clips.iter().enumerate() {
                        ui.selectable_value(&mut state.clip, i, format!("{}: {}", i + 1, clip.name));
                    }
                });
        } else {
            ui.weak("Bind a clip-ready actor.");
        }
        ui.checkbox(&mut state.repeat, "Repeat clip");
        ui.label("Transitions").on_hover_text("The earliest eligible transition wins. If two become eligible together, the top row wins.");
        let original_edges = state.transitions().collect::<Vec<_>>();
        let mut edges = original_edges.clone();
        let free = (0..labels.len()).find(|&to| to != slot && !edges.iter().any(|e| e.to == to));
        let add_edge = ui.add_enabled(free.is_some(), egui::Button::new("Add transition"));
        #[cfg(test)]
        register_blueprint_control(ui, egui::Id::new("test-blueprint-add-transition"), &add_edge);
        if add_edge.clicked() {
            if let Some(to) = free {
                edges.push(Transition { to, after: 1., fade: 0.2, guard: None, ..Transition::default() });
            }
        }
        if edges.is_empty() {
            ui.weak("Stay in this state until a transition is added.");
        }
        let mut remove = None;
        let mut reorder = None;
        for row in 0..edges.len() {
            let current = edges[row].to;
            let options = (0..labels.len()).filter(|&to| to != slot &&
                (to == current || !edges.iter().any(|edge| edge.to == to))).collect::<Vec<_>>();
            let count = edges.len();
            let edge = &mut edges[row];
            egui::CollapsingHeader::new(format!("{}. {}", row + 1, labels[edge.to]))
                .id_salt(("state-edge", id, slot, row))
                .default_open(row == 0)
                .show(ui, |ui| {
                    let open = edge.extra_guards.iter().position(Option::is_none);
                    let add_condition = ui.add_enabled(edge.guard.is_some() && open.is_some(), egui::Button::new("Add condition"))
                        .on_disabled_hover_text("Choose a condition first; four conditions maximum.");
                    #[cfg(test)]
                    register_blueprint_control(ui, egui::Id::new(("test-blueprint-add-condition", row)), &add_condition);
                    if add_condition.clicked() {
                        if let Some(index) = open {
                            edge.extra_guards[index] = Some(Guard { comparison: Comparison::AtLeast, threshold: 0.5, input: 0 });
                        }
                    }
                    egui::ComboBox::from_id_salt(("machine-next", id, slot, row)).width(156.)
                        .selected_text(&labels[edge.to])
                        .show_ui(ui, |ui| {
                            for to in options { ui.selectable_value(&mut edge.to, to, &labels[to]); }
                        });
                    ui.add(egui::DragValue::new(&mut edge.after).range(MIN_TIME..=MAX_TIME).speed(0.04)
                        .prefix("After ").suffix(" s")).on_hover_text("Minimum time in this state");
                    ui.add(egui::DragValue::new(&mut edge.fade).range(0. ..=MAX_FADE).speed(0.03)
                        .prefix("Fade ").suffix(" s"));
                    let mut compare = edge.guard.map(|guard| guard.comparison);
                    egui::ComboBox::from_id_salt(("state-guard", id, slot, row)).width(156.)
                        .selected_text(compare.map_or("Timer only", Comparison::label))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut compare, None, "Timer only");
                            for comparison in [Comparison::AtLeast, Comparison::Below] {
                                ui.selectable_value(&mut compare, Some(comparison), comparison.label());
                            }
                        });
                    edge.guard = compare.map(|comparison| Guard {
                        comparison, threshold: edge.guard.map_or(0.5, |old| old.threshold),
                        input: edge.guard.map_or(0, |old| old.input),
                    });
                    if let Some(guard) = &mut edge.guard {
                        guard_controls(ui, (id, slot, row, 0), input_labels, guard);
                        if edge.extra_guards.iter().any(Option::is_some) {
                            egui::ComboBox::from_id_salt(("match-mode", id, slot, row)).width(156.)
                                .selected_text(edge.match_mode.label())
                                .show_ui(ui, |ui| {
                                    for mode in [MatchMode::All, MatchMode::Any] {
                                        ui.selectable_value(&mut edge.match_mode, mode, mode.label());
                                    }
                                });
                        }
                        let mut remove_condition = None;
                        for (index, item) in edge.extra_guards.iter_mut().enumerate() {
                            let Some(rule) = item else { continue; };
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!("Condition {}", index + 2));
                                if ui.small_button("Remove").clicked() { remove_condition = Some(index); }
                            });
                            let key = (id, slot, row, index + 1);
                            egui::ComboBox::from_id_salt(("extra-comparison", key)).width(156.)
                                .selected_text(rule.comparison.label()).show_ui(ui, |ui| {
                                    for comparison in [Comparison::AtLeast, Comparison::Below] {
                                        ui.selectable_value(&mut rule.comparison, comparison, comparison.label());
                                    }
                                });
                            guard_controls(ui, key, input_labels, rule);
                        }
                        if let Some(index) = remove_condition {
                            edge.extra_guards[index..].rotate_left(1);
                            *edge.extra_guards.last_mut().unwrap() = None;
                        }
                    } else {
                        edge.extra_guards.fill(None);
                    }
                    if edge.extra_guards.iter().all(Option::is_none) { edge.match_mode = MatchMode::All; }
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(row > 0, egui::Button::new("Up")).clicked() {
                            reorder = Some((row, row - 1));
                        }
                        if ui.add_enabled(row + 1 < count, egui::Button::new("Down")).clicked() {
                            reorder = Some((row, row + 1));
                        }
                        if ui.small_button("Remove transition").clicked() { remove = Some(row); }
                    });
                });
        }
        if let Some(row) = remove { edges.remove(row); }
        else if let Some((a, b)) = reorder { edges.swap(a, b); }
        if edges != original_edges { state.replace_transitions(edges); }
        if ui.small_button("Remove state").clicked() {
            machine.remove_state(slot);
            edit.machine_state = None;
        }
    }
    if binding == actor && machine == original { return false; }
    match graph.set_state_machine(id, actor, machine, actors.len()) {
        Ok(()) => { edit.message = None; true }
        Err(error) => { edit.message = Some(error.to_string()); false }
    }
}

#[cfg(test)]
fn register_blueprint_control(ui: &egui::Ui, id: egui::Id, response: &egui::Response) {
    let reveal = ui.ctx().data_mut(|d| {
        d.insert_temp(id, response.rect);
        let request = egui::Id::new("test-blueprint-reveal-control");
        if d.get_temp::<egui::Id>(request) == Some(id) {
            d.remove::<egui::Id>(request);
            true
        } else {
            false
        }
    });
    if reveal { response.scroll_to_me(Some(egui::Align::Center)); }
}

fn guard_controls(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash,
    inputs: &std::collections::BTreeMap<u8, NamedInput>,
    guard: &mut Guard,
) {
    ui.label("Transition input");
    egui::ComboBox::from_id_salt(("guard-input", key)).width(156.)
        .selected_text(inputs.get(&guard.input).map_or(DEFAULT_INPUT_NAME, |item| &item.name))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut guard.input, 0, DEFAULT_INPUT_NAME);
            for (&input, track) in inputs {
                ui.selectable_value(&mut guard.input, input, &track.name);
            }
        });
    ui.add(egui::DragValue::new(&mut guard.threshold).speed(0.05)
        .range(-PARAMETER_LIMIT..=PARAMETER_LIMIT).prefix("Threshold "));
}

fn choose_machine_state(ui: &mut egui::Ui, id: impl std::hash::Hash, labels: &[String], selected: &mut usize) {
    egui::ComboBox::from_id_salt(id).width(156.)
        .selected_text(labels[*selected].as_str()).show_ui(ui, |ui| {
            for (i, name) in labels.iter().enumerate() {
                ui.selectable_value(selected, i, name);
            }
        });
}

fn actor_name(actors: &[crate::project::Actor], index: Option<usize>) -> &str {
    index
        .and_then(|i| actors.get(i))
        .map(|actor| actor.name.as_str())
        .unwrap_or("Unbound")
}

fn card(board: Rect, node: &Node) -> Rect {
    Rect::from_min_size(
        board.min + Vec2::from(node.position),
        egui::vec2(NODE_W, NODE_H),
    )
}

fn input_pin(rect: Rect, index: u8) -> Pos2 {
    egui::pos2(rect.left() + 10., rect.top() + 38. + index as f32 * 19.)
}

fn output_pin(rect: Rect) -> Pos2 {
    egui::pos2(rect.right() - 10., rect.top() + 38.)
}

fn cable(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color) {
    let handle = (from.x - to.x).abs().mul_add(0.45, 18.).min(130.);
    painter.add(CubicBezierShape::from_points_stroke(
        [
            from,
            from + egui::vec2(handle, 0.),
            to - egui::vec2(handle, 0.),
            to,
        ],
        false,
        Color::TRANSPARENT,
        Stroke::new(2_f32, color),
    ));
}

fn board(
    ui: &mut egui::Ui,
    graph: &mut Blueprint,
    state: &mut BlueprintUi,
    actors: &[crate::project::Actor],
) -> bool {
    let mut changed = false;
    egui::ScrollArea::both()
        .id_salt("blueprint_board_scroll")
        .drag_to_scroll(false)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(BOARD, Sense::click());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 0., BG);
            let visible = rect.intersect(painter.clip_rect());
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-blueprint-canvas"), (rect, visible)));
            for i in 1..(BOARD.x as i32 / 24) {
                let x = rect.left() + (i * 24) as f32;
                if (visible.left()..=visible.right()).contains(&x) {
                    painter.vline(x, visible.y_range(), Stroke::new(0.5_f32, TOOL));
                }
            }
            for i in 1..(BOARD.y as i32 / 24) {
                let y = rect.top() + (i * 24) as f32;
                if (visible.top()..=visible.bottom()).contains(&y) {
                    painter.hline(visible.x_range(), y, Stroke::new(0.5_f32, TOOL));
                }
            }
            if graph.is_empty() {
                painter.text(
                    rect.min + egui::vec2(19., 19.),
                    Align2::LEFT_TOP,
                    "Right-click to create a node, or start with the wave demo.",
                    FontId::proportional(13.),
                    DIM,
                );
            }
            for wire in &graph.wires {
                let (Some(from), Some(to)) =
                    (graph.nodes.get(&wire.source), graph.nodes.get(&wire.target))
                else {
                    continue;
                };
                cable(
                    &painter,
                    output_pin(card(rect, from)),
                    input_pin(card(rect, to), wire.input),
                    WIRE,
                );
            }
            let wire_source = state.drag_source.or(state.wire_from);
            if let Some(source) = wire_source.and_then(|node| graph.nodes.get(&node)) {
                if let Some(position) = ui
                    .input(|i| i.pointer.hover_pos())
                    .filter(|p| visible.contains(*p))
                {
                    cable(
                        &painter,
                        output_pin(card(rect, source)),
                        position,
                        WIRE.linear_multiply(0.65),
                    );
                }
            }
            let mut wire_event = None;
            let mut disconnect = None;
            let (drag_pos, drag_down, drag_released) = ui.input(|i| (
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.pointer.button_released(egui::PointerButton::Primary),
            ));
            let drag_pos = drag_pos.filter(|p| visible.contains(*p)
                && ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
            let mut drag_target = None;
            if response.clicked() {
                state.selected = None;
            }
            // Draw the selected node last so it remains interactive above overlapping cards.
            let mut keys: Vec<_> = graph.nodes.keys().copied().collect();
            keys.sort_by_key(|id| state.selected == Some(*id));
            for id in keys {
                let node = graph.nodes.get_mut(&id).unwrap();
                let rect = card(rect, node);
                if !rect.intersects(visible) {
                    continue;
                }
                let header =
                    Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + 24.));
                let caption = ui.interact(
                    header,
                    ui.id().with(("blueprint_header", id)),
                    Sense::click_and_drag(),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("test-blueprint-node", id)), caption.rect)
                });
                if caption.clicked() || caption.drag_started() {
                    state.selected = Some(id);
                }
                if caption.dragged() {
                    let delta = caption.drag_delta();
                    let new = [
                        (node.position[0] + delta.x).clamp(0., PLACE_LIMIT[0]),
                        (node.position[1] + delta.y).clamp(0., PLACE_LIMIT[1]),
                    ];
                    if new != node.position {
                        node.position = new;
                        changed = true;
                    }
                }
                painter.rect_filled(rect, 5., PANEL);
                let selected = state.selected == Some(id);
                painter.rect_stroke(
                    rect,
                    5.,
                    Stroke::new(
                        if selected { 2_f32 } else { 1_f32 },
                        if selected { BLUE } else { LINE },
                    ),
                    StrokeKind::Inside,
                );
                painter.rect_filled(
                    header.shrink(1.),
                    4.,
                    match node.kind {
                        NodeKind::Time | NodeKind::Number { .. } => NAVY,
                        NodeKind::Output { .. } | NodeKind::ClipBlend { .. }
                        | NodeKind::StateMachine { .. } => Color::from_rgb(81, 61, 108),
                        _ => Color::from_rgb(48, 87, 71),
                    },
                );
                painter.text(
                    header.left_center() + egui::vec2(10., 0.),
                    Align2::LEFT_CENTER,
                    node.kind.name(),
                    FontId::proportional(13.),
                    TEXT,
                );
                for (index, text) in node.kind.inputs().iter().enumerate() {
                    let at = input_pin(rect, index as u8);
                    let pin = ui
                        .interact(
                            Rect::from_center_size(at, egui::vec2(18., 17.)),
                            ui.id().with(("blueprint_input", id, index)),
                            Sense::click(),
                        )
                        .on_hover_text(
                            "Click to connect selected output · Right-click to disconnect",
                        );
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new(("test-blueprint-input", id, index as u8)),
                            pin.rect,
                        )
                    });
                    let over_drop = state.drag_source.is_some()
                        && drag_pos.is_some_and(|p| pin.rect.contains(p));
                    if over_drop {
                        drag_target = Some((id, index as u8));
                    }
                    let connected = graph
                        .wires
                        .iter()
                        .any(|w| w.target == id && w.input == index as u8);
                    painter.circle_filled(
                        at,
                        if over_drop || pin.hovered() { 5. } else { 3.8 },
                        if over_drop || connected || pin.hovered() {
                            WIRE
                        } else {
                            DIM
                        },
                    );
                    painter.text(
                        at + egui::vec2(8., 0.),
                        Align2::LEFT_CENTER,
                        text,
                        FontId::proportional(11.),
                        TEXT,
                    );
                    if pin.clicked() {
                        state.selected = Some(id);
                        if let Some(source) = state.wire_from {
                            wire_event = Some(Wire {
                                source,
                                target: id,
                                input: index as u8,
                            });
                        }
                    }
                    if pin.secondary_clicked() {
                        disconnect = Some((id, index as u8));
                    }
                }
                if let Some(label) = node.kind.output() {
                    let at = output_pin(rect);
                    let pin = ui
                        .interact(
                            Rect::from_center_size(at, egui::vec2(18., 18.)),
                            ui.id().with(("blueprint_output", id)),
                            Sense::click_and_drag(),
                        )
                        .on_hover_text("Drag to an input, or click then choose an input");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new(("test-blueprint-output", id)), pin.rect)
                    });
                    painter.circle_filled(
                        at,
                        if pin.hovered() || wire_source == Some(id) {
                            5.5
                        } else {
                            3.8
                        },
                        WIRE,
                    );
                    painter.text(
                        at - egui::vec2(8., 0.),
                        Align2::RIGHT_CENTER,
                        label,
                        FontId::proportional(11.),
                        TEXT,
                    );
                    if pin.drag_started_by(egui::PointerButton::Primary) {
                        state.drag_source = Some(id);
                        state.wire_from = None;
                        state.selected = Some(id);
                        state.message = None;
                    }
                    if pin.clicked() {
                        state.wire_from = (state.wire_from != Some(id)).then_some(id);
                        state.selected = Some(id);
                        state.message = None;
                    }
                }
                let footer = match node.kind {
                    NodeKind::Number { value } => Some(format!("{value:.3}")),
                    NodeKind::Output { actor, .. } | NodeKind::ClipBlend { actor, .. }
                    | NodeKind::StateMachine { actor } => Some(actor_name(actors, actor).to_owned()),
                    _ => None,
                };
                if let Some(footer) = footer {
                    painter.with_clip_rect(rect.shrink(4.)).text(
                        rect.left_bottom() + egui::vec2(10., -13.),
                        Align2::LEFT_CENTER,
                        footer,
                        FontId::monospace(11.),
                        DIM,
                    );
                }
            }
            if !drag_down {
                if let Some(source) = state.drag_source.take() {
                    if let Some((target, input)) = drag_target.filter(|_| drag_released) {
                        state.selected = Some(target);
                        wire_event = Some(Wire { source, target, input });
                    }
                }
            }
            if let Some(wire) = wire_event {
                match graph.connect(wire) {
                    Ok(()) => {
                        state.wire_from = None;
                        state.message = None;
                        changed = true;
                    }
                    Err(err) => state.message = Some(err.to_string()),
                }
            }
            if let Some((target, input)) = disconnect {
                changed |= graph.disconnect(target, input);
            }
            if response.secondary_clicked() {
                if let Some(at) = response.interact_pointer_pos() {
                    let local = at - rect.min;
                    state.context_spawn = [
                        local.x.clamp(0., PLACE_LIMIT[0]),
                        local.y.clamp(0., PLACE_LIMIT[1]),
                    ];
                    state.context_query.clear();
                    state.focus_context_search = true;
                }
            }
            response.context_menu(|ui| {
                let focus = std::mem::take(&mut state.focus_context_search);
                if let Some(kind) = node_palette(ui, &mut state.context_query, focus) {
                    let pos = state.context_spawn;
                    changed |= add_node(graph, state, kind, pos);
                }
            });
        });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::{
            tests::{offscreen_gpu, snapshot},
            theme,
        },
        project::{Project, SceneActorKind},
        viewport::Viewport,
    };
    use anyhow::Result;

    #[test]
    #[ignore = "wgpu adapter required; RE5_BLUEPRINT_CAPTURE optionally writes a screenshot"]
    fn blueprint_window_wire_edit_animates_viewport_and_saves() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Blueprint Demo")?;
        let actor = project.place_scene_actor(SceneActorKind::PointLight, glam::Vec3::ZERO)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.toggle_sequencer();
        app.select_actor(actor);
        app.open_blueprints();
        let size = [1360, 870];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let draw = |app: &mut Editor, events| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(out.textures_delta);
            out.shapes
        };
        let click = |app: &mut Editor, id, button| {
            for _ in 0..2 {
                draw(app, vec![]);
            }
            let pos = ctx.data(|d| d.get_temp::<Rect>(id)).unwrap().center();
            for pressed in [true, false] {
                draw(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            draw(app, vec![]);
        };

        click(
            &mut app,
            egui::Id::new("test-blueprint-wave"),
            egui::PointerButton::Primary,
        );
        assert_eq!(app.project.blueprint.nodes.len(), 5);
        let final_wire = *app.project.blueprint.wires.last().unwrap();
        let output = egui::Id::new(("test-blueprint-output", final_wire.source));
        let target = egui::Id::new(("test-blueprint-input", final_wire.target, 0_u8));
        app.transport.seek(6);
        let current_y = |app: &Editor| {
            app.actor_visual_transform(actor, &app.project.actors[actor])
                .w_axis
                .y
        };
        assert!((current_y(&app) - 1.5).abs() < 1e-4);
        click(&mut app, target, egui::PointerButton::Secondary);
        assert_eq!(current_y(&app), 0.);
        assert!(!app.project.blueprint.affects_actor(actor));
        click(&mut app, output, egui::PointerButton::Primary);
        assert_eq!(app.blueprint_ui.wire_from, Some(final_wire.source));
        click(&mut app, target, egui::PointerButton::Primary);
        assert!((current_y(&app) - 1.5).abs() < 1e-4);
        assert_eq!(
            app.project.actors[actor].position.y, 0.,
            "authoring position is not baked"
        );
        click(&mut app, target, egui::PointerButton::Secondary);
        let drag_wire = |app: &mut Editor, dest: Pos2| {
            let from = ctx.data(|d| d.get_temp::<Rect>(output)).unwrap().center();
            let button = egui::PointerButton::Primary;
            let press = |pos, pressed| vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE },
            ];
            draw(app, press(from, true));
            draw(app, vec![egui::Event::PointerMoved(from + (dest - from) * 0.5)]);
            assert_eq!(app.blueprint_ui.drag_source, Some(final_wire.source));
            draw(app, vec![egui::Event::PointerMoved(dest)]);
            draw(app, press(dest, false));
            assert!(app.blueprint_ui.drag_source.is_none());
        };
        let hit = ctx.data(|d| d.get_temp::<Rect>(target)).unwrap().center();
        drag_wire(&mut app, hit + egui::vec2(-25., 38.));
        assert_eq!(current_y(&app), 0., "a missed drop does not add a wire");
        let hit = ctx.data(|d| d.get_temp::<Rect>(target)).unwrap().center();
        drag_wire(&mut app, hit);
        assert!((current_y(&app) - 1.5).abs() < 1e-4, "dragged connection drives the actor");

        let id = final_wire.source;
        let before = app.project.blueprint.nodes[&id].position;
        let header = egui::Id::new(("test-blueprint-node", id));
        let origin = ctx.data(|d| d.get_temp::<Rect>(header)).unwrap().center();
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(origin),
                egui::Event::PointerButton {
                    pos: origin,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let moved = origin + egui::vec2(48., 24.);
        for offset in [
            egui::vec2(16., 8.), Vec2::ZERO,
            egui::vec2(32., 16.), egui::vec2(48., 24.),
        ] {
            draw(&mut app, vec![egui::Event::PointerMoved(origin + offset)]);
        }
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: moved,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_ne!(
            app.project.blueprint.nodes[&id].position, before,
            "node is draggable"
        );
        let shortcut = |app: &mut Editor, key| {
            for pressed in [true, false] {
                draw(app, vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }]);
            }
        };
        let after_drag = app.project.blueprint.nodes[&id].position;
        shortcut(&mut app, egui::Key::Z);
        assert_eq!(app.project.blueprint.nodes[&id].position, before);
        shortcut(&mut app, egui::Key::Y);
        assert_eq!(app.project.blueprint.nodes[&id].position, after_drag);
        assert!(app.save());
        let reopened = Project::open(&app.project.root)?;
        assert_eq!(reopened.blueprint, app.project.blueprint);
        if let Some(file) = std::env::var_os("RE5_BLUEPRINT_CAPTURE") {
            let shapes = draw(&mut app, vec![egui::Event::PointerGone]);
            let texture_delta = std::mem::take(&mut *textures.borrow_mut());
            snapshot(&gpu, &ctx, shapes, texture_delta, size, file)?;
        }
        let wave_graph = app.project.blueprint.clone();
        app.transport.seek(48);
        click(
            &mut app,
            egui::Id::new("test-blueprint-timed-move"),
            egui::PointerButton::Primary,
        );
        assert_eq!(app.project.blueprint.nodes.len(), 9);
        assert!(app.project.blueprint.wires.starts_with(&wave_graph.wires));
        app.transport.seek(60);
        let transform = app.actor_visual_transform(actor, &app.project.actors[actor]);
        assert!((transform.w_axis.x - 1.5).abs() < 1e-4);
        assert_eq!(app.project.actors[actor].position.x, 0.);
        let animated = app.project.blueprint.clone();
        app.follow_camera_cuts = true;
        shortcut(&mut app, egui::Key::Z);
        assert_eq!(app.project.blueprint, wave_graph);
        assert_eq!(app.transport.frame(), 60);
        assert!(app.follow_camera_cuts);
        shortcut(&mut app, egui::Key::Y);
        assert_eq!(app.project.blueprint, animated);
        assert!(app.follow_camera_cuts);
        assert!(app.save());
        assert_eq!(Project::open(&app.project.root)?.blueprint, app.project.blueprint);

        for _ in 0..3 { draw(&mut app, vec![]); }
        let canvas: (Rect, Rect) = ctx.data(|d| d.get_temp(egui::Id::new("test-blueprint-canvas"))).unwrap();
        let at = canvas.0.min + egui::vec2(75., 290.);
        assert!(canvas.1.contains(at), "test click is inside the canvas");
        for pressed in [true, false] {
            draw(&mut app, vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at, button: egui::PointerButton::Secondary, pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let click_canvas: (Rect, Rect) =
            ctx.data(|d| d.get_temp(egui::Id::new("test-blueprint-canvas"))).unwrap();
        let click_local = at - click_canvas.0.min;
        draw(&mut app, vec![egui::Event::Text("number".into())]);
        assert_eq!(app.blueprint_ui.context_query, "number");
        click(
            &mut app,
            egui::Id::new(("test-blueprint-create", "Number")),
            egui::PointerButton::Primary,
        );
        assert_eq!(app.project.blueprint.nodes.len(), 10);
        let new = app.project.blueprint.nodes[&app.blueprint_ui.selected.unwrap()];
        assert_eq!(new.kind, NodeKind::Number { value: 1. });
        assert_eq!(new.position, [click_local.x, click_local.y]);
        shortcut(&mut app, egui::Key::Z);
        assert_eq!(app.project.blueprint, animated);
        Ok(())
    }
}
