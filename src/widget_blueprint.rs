//! Bounded, project-local visual scripting for interactive widgets.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const CANVAS: [f32; 2] = [640., 360.];
pub(crate) const GRAPH: [f32; 2] = [1000., 640.];
pub(crate) const MAX_WIDGETS: usize = 48;
pub(crate) const MAX_NODES: usize = 96;
pub(crate) const MAX_VARIABLES: usize = 24;
pub(crate) const MAX_TEXT: usize = 160;
const MAX_EVENT_STEPS: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WidgetBlueprint {
    pub widgets: Vec<Widget>,
    pub nodes: Vec<Node>,
    pub wires: Vec<Wire>,
    pub variables: Vec<Variable>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WidgetKind {
    Panel,
    Label,
    Button,
    Checkbox,
}

impl WidgetKind {
    pub const ALL: [Self; 4] = [Self::Panel, Self::Label, Self::Button, Self::Checkbox];
    pub fn label(self) -> &'static str {
        match self {
            Self::Panel => "Panel",
            Self::Label => "Label",
            Self::Button => "Button",
            Self::Checkbox => "Checkbox",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Widget {
    pub id: u32,
    pub kind: WidgetKind,
    pub text: String,
    pub rect: [f32; 4],
    pub color: [u8; 3],
    pub visible: bool,
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Variable {
    pub id: u32,
    pub name: String,
    pub initial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Event {
    Start,
    Click(u32),
    Change(u32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Op {
    OnStart,
    OnClick {
        widget: Option<u32>,
    },
    OnChange {
        widget: Option<u32>,
    },
    SetText {
        widget: Option<u32>,
        text: String,
    },
    SetVisible {
        widget: Option<u32>,
        value: bool,
    },
    SetBool {
        variable: Option<u32>,
        value: bool,
    },
    Branch {
        variable: Option<u32>,
    },
    ReadCheckbox {
        widget: Option<u32>,
        variable: Option<u32>,
    },
    Function {
        name: String,
    },
    Call {
        function: Option<u32>,
    },
    Return,
    SetActorVisible {
        actor: Option<usize>,
        value: bool,
    },
    SetActorOffset {
        actor: Option<usize>,
        metres: [f32; 3],
    },
    SetActorYaw {
        actor: Option<usize>,
        degrees: f32,
    },
    ResetActor {
        actor: Option<usize>,
    },
    Play,
    Pause,
    Seek {
        frame: u32,
    },
}

impl Op {
    pub fn label(&self) -> &'static str {
        match self {
            Self::OnStart => "On Preview Start",
            Self::OnClick { .. } => "On Click",
            Self::OnChange { .. } => "On Change",
            Self::SetText { .. } => "Set Text",
            Self::SetVisible { .. } => "Set Visibility",
            Self::SetBool { .. } => "Set Boolean",
            Self::Branch { .. } => "Branch",
            Self::ReadCheckbox { .. } => "Read Checkbox",
            Self::Function { .. } => "Function Entry",
            Self::Call { .. } => "Call Function",
            Self::Return => "Return",
            Self::SetActorVisible { .. } => "Set Actor Visibility",
            Self::SetActorOffset { .. } => "Set Actor Offset",
            Self::SetActorYaw { .. } => "Set Actor Yaw Offset",
            Self::ResetActor { .. } => "Reset Actor Overrides",
            Self::Play => "Play Sequence",
            Self::Pause => "Pause Sequence",
            Self::Seek { .. } => "Seek to Frame",
        }
    }
    pub fn is_event(&self) -> bool {
        matches!(
            self,
            Self::OnStart | Self::OnClick { .. } | Self::OnChange { .. }
        )
    }
    pub fn has_input(&self) -> bool {
        !self.is_event() && !matches!(self, Self::Function { .. })
    }

    fn actor_binding(&self) -> Option<usize> {
        match self {
            Self::SetActorVisible { actor, .. }
            | Self::SetActorOffset { actor, .. }
            | Self::SetActorYaw { actor, .. }
            | Self::ResetActor { actor } => *actor,
            _ => None,
        }
    }

    pub fn event(&self) -> Option<Event> {
        match *self {
            Self::OnStart => Some(Event::Start),
            Self::OnClick { widget } => widget.map(Event::Click),
            Self::OnChange { widget } => widget.map(Event::Change),
            _ => None,
        }
    }
    pub fn outputs(&self) -> &'static [&'static str] {
        if matches!(self, Self::Return) {
            &[]
        } else if matches!(self, Self::Branch { .. }) {
            &["True", "False"]
        } else {
            &["Next"]
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Node {
    pub id: u32,
    pub pos: [f32; 2],
    pub op: Op,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wire {
    pub from: u32,
    pub port: u8,
    pub to: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Play,
    Pause,
    Seek(u32),
}

#[derive(Clone, Copy, Debug, Default)]
struct ActorOverride {
    visible: Option<bool>,
    metres: [f32; 3],
    degrees: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Runtime {
    pub widgets: Vec<Widget>,
    pub variables: BTreeMap<u32, bool>,
    actors: BTreeMap<usize, ActorOverride>,
}

fn next_id(ids: impl Iterator<Item = u32>) -> Option<u32> {
    let used: BTreeSet<_> = ids.collect();
    (1..=u32::MAX).find(|id| !used.contains(id))
}

impl WidgetBlueprint {
    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty()
            && self.nodes.is_empty()
            && self.variables.is_empty()
            && self.wires.is_empty()
    }
    pub fn add_widget(&mut self, kind: WidgetKind) -> Option<u32> {
        if self.widgets.len() >= MAX_WIDGETS {
            return None;
        }
        let id = next_id(self.widgets.iter().map(|w| w.id))?;
        let p = 16. + (self.widgets.len() % 9) as f32 * 22.;
        self.widgets.push(Widget {
            id,
            kind,
            text: kind.label().into(),
            rect: [
                p,
                p,
                if kind == WidgetKind::Panel {
                    240.
                } else {
                    145.
                },
                if kind == WidgetKind::Panel { 120. } else { 36. },
            ],
            color: if kind == WidgetKind::Panel {
                [37, 46, 62]
            } else {
                [55, 105, 172]
            },
            visible: true,
            checked: false,
        });
        Some(id)
    }
    pub fn add_variable(&mut self) -> Option<u32> {
        if self.variables.len() >= MAX_VARIABLES {
            return None;
        }
        let id = next_id(self.variables.iter().map(|v| v.id))?;
        self.variables.push(Variable {
            id,
            name: format!("Boolean {id}"),
            initial: false,
        });
        Some(id)
    }
    pub fn add_node(&mut self, op: Op) -> Option<u32> {
        if self.nodes.len() >= MAX_NODES
            || self
                .nodes
                .iter()
                .any(|n| op.event().is_some() && n.op.event() == op.event())
        {
            return None;
        }
        let id = next_id(self.nodes.iter().map(|n| n.id))?;
        let i = self.nodes.len();
        self.nodes.push(Node {
            id,
            pos: [
                18. + (i % 5) as f32 * 192.,
                18. + ((i / 5) % 7) as f32 * 75.,
            ],
            op,
        });
        Some(id)
    }
    pub fn remove_widget(&mut self, id: u32) {
        self.widgets.retain(|w| w.id != id);
        for node in &mut self.nodes {
            match &mut node.op {
                Op::OnClick { widget }
                | Op::OnChange { widget }
                | Op::SetText { widget, .. }
                | Op::SetVisible { widget, .. }
                | Op::ReadCheckbox { widget, .. }
                    if *widget == Some(id) =>
                {
                    *widget = None
                }
                _ => {}
            }
        }
    }
    pub fn remove_variable(&mut self, id: u32) {
        self.variables.retain(|v| v.id != id);
        for node in &mut self.nodes {
            match &mut node.op {
                Op::SetBool { variable, .. }
                | Op::Branch { variable }
                | Op::ReadCheckbox { variable, .. }
                    if *variable == Some(id) =>
                {
                    *variable = None
                }
                _ => {}
            }
        }
    }
    pub fn remove_node(&mut self, id: u32) {
        self.nodes.retain(|n| n.id != id);
        self.wires.retain(|w| w.from != id && w.to != id);
        for node in &mut self.nodes {
            if let Op::Call { function } = &mut node.op {
                if *function == Some(id) {
                    *function = None;
                }
            }
        }
    }
    pub fn actor_removed(&mut self, removed: usize) {
        for node in &mut self.nodes {
            match &mut node.op {
                Op::SetActorVisible { actor, .. }
                | Op::SetActorOffset { actor, .. }
                | Op::SetActorYaw { actor, .. }
                | Op::ResetActor { actor } => {
                    *actor = actor.and_then(|i| {
                        if i == removed {
                            None
                        } else {
                            Some(i - usize::from(i > removed))
                        }
                    });
                }
                _ => {}
            }
        }
    }
    pub fn validate_actors(&self, count: usize) -> Result<()> {
        ensure!(
            self.nodes
                .iter()
                .all(|n| n.op.actor_binding().is_none_or(|i| i < count)),
            "Widget Blueprint has an invalid actor target"
        );
        Ok(())
    }
    pub fn connect(&mut self, wire: Wire) -> Result<()> {
        let mut next = self.clone();
        next.wires
            .retain(|w| (w.from, w.port) != (wire.from, wire.port));
        next.wires.push(wire);
        next.validate()?;
        self.wires = next.wires;
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.widgets.len() <= MAX_WIDGETS
                && self.nodes.len() <= MAX_NODES
                && self.variables.len() <= MAX_VARIABLES
                && self.wires.len() <= MAX_NODES * 2,
            "Widget Blueprint exceeds its size limits"
        );
        let mut widgets = BTreeMap::new();
        for w in &self.widgets {
            ensure!(
                w.id != 0 && widgets.insert(w.id, w.kind).is_none(),
                "Duplicate widget ID"
            );
            let [x, y, width, height] = w.rect;
            ensure!(
                w.text.chars().count() <= MAX_TEXT
                    && x >= 0.
                    && y >= 0.
                    && width >= 24.
                    && height >= 20.
                    && x + width <= CANVAS[0] + 0.01
                    && y + height <= CANVAS[1] + 0.01,
                "Invalid widget bounds or text"
            );
        }
        let mut variables = BTreeSet::new();
        for var in &self.variables {
            ensure!(
                var.id != 0 && variables.insert(var.id) && var.name.chars().count() <= MAX_TEXT,
                "Invalid Boolean variable"
            );
        }
        let mut nodes = BTreeMap::new();
        let functions: BTreeSet<_> = self
            .nodes
            .iter()
            .filter_map(|n| matches!(n.op, Op::Function { .. }).then_some(n.id))
            .collect();
        let mut events = Vec::new();
        for n in &self.nodes {
            ensure!(
                n.id != 0 && nodes.insert(n.id, &n.op).is_none(),
                "Duplicate graph node ID"
            );
            ensure!(
                n.pos[0] >= 0.
                    && n.pos[0] <= GRAPH[0] - 172.
                    && n.pos[1] >= 0.
                    && n.pos[1] <= GRAPH[1] - 64.,
                "Invalid graph node position"
            );
            let widget = |id: Option<u32>, kind: Option<WidgetKind>| {
                id.is_none_or(|id| {
                    widgets
                        .get(&id)
                        .is_some_and(|k| kind.is_none_or(|want| want == *k))
                })
            };
            let var = |id: Option<u32>| id.is_none_or(|id| variables.contains(&id));
            let valid = match &n.op {
                Op::OnClick { widget: id } => widget(*id, Some(WidgetKind::Button)),
                Op::OnChange { widget: id } => widget(*id, Some(WidgetKind::Checkbox)),
                Op::SetText { widget: id, text } => {
                    widget(*id, None) && text.chars().count() <= MAX_TEXT
                }
                Op::SetVisible { widget: id, .. } => widget(*id, None),
                Op::SetBool { variable, .. } | Op::Branch { variable } => var(*variable),
                Op::ReadCheckbox {
                    widget: id,
                    variable,
                } => widget(*id, Some(WidgetKind::Checkbox)) && var(*variable),
                Op::Seek { frame } => *frame < crate::sequence::MAX_DURATION_FRAMES,
                Op::Function { name } => name.chars().count() <= MAX_TEXT,
                Op::Call { function } => function.is_none_or(|id| functions.contains(&id)),
                Op::SetActorOffset { metres, .. } => {
                    metres.iter().all(|v| (-10000. ..=10000.).contains(v))
                }
                Op::SetActorYaw { degrees, .. } => (-360. ..=360.).contains(degrees),
                _ => true,
            };
            ensure!(valid, "Invalid node parameter or binding");
            if let Some(event) = n.op.event() {
                ensure!(!events.contains(&event), "Only one entry node per event");
                events.push(event);
            }
        }
        let mut outputs = BTreeSet::new();
        let mut indegree: BTreeMap<_, usize> = nodes.keys().map(|id| (*id, 0)).collect();
        for wire in &self.wires {
            ensure!(
                nodes
                    .get(&wire.from)
                    .is_some_and(|op| usize::from(wire.port) < op.outputs().len())
                    && nodes.get(&wire.to).is_some_and(|op| op.has_input())
                    && outputs.insert((wire.from, wire.port)),
                "Invalid graph connection"
            );
            *indegree.get_mut(&wire.to).unwrap() += 1;
        }
        // Calls add an implicit edge to a function entry. Include it in cycle
        // detection even though the editor shows it as a binding, not a wire.
        let mut edges: Vec<_> = self.wires.iter().map(|w| (w.from, w.to)).collect();
        for (id, op) in &nodes {
            if let Op::Call {
                function: Some(target),
            } = op
            {
                edges.push((*id, *target));
                *indegree.get_mut(target).unwrap() += 1;
            }
        }
        let mut queue: Vec<_> = indegree
            .iter()
            .filter_map(|(id, n)| (*n == 0).then_some(*id))
            .collect();
        let mut order = Vec::new();
        while let Some(id) = queue.pop() {
            order.push(id);
            for to in edges
                .iter()
                .filter_map(|(from, to)| (*from == id).then_some(to))
            {
                let degree = indegree.get_mut(to).unwrap();
                *degree -= 1;
                if *degree == 0 {
                    queue.push(*to);
                }
            }
        }
        ensure!(
            order.len() == nodes.len(),
            "Wires or function calls form a cycle"
        );
        let mut cost = BTreeMap::new();
        for id in order.into_iter().rev() {
            let next = self
                .wires
                .iter()
                .filter(|w| w.from == id)
                .map(|w| cost[&w.to])
                .max()
                .unwrap_or(0);
            let nested = match nodes[&id] {
                Op::Call {
                    function: Some(target),
                } => cost[target],
                _ => 0,
            };
            let steps = 1 + next + nested;
            ensure!(
                steps <= MAX_EVENT_STEPS,
                "Function calls exceed the event execution budget"
            );
            cost.insert(id, steps);
        }
        Ok(())
    }
}

impl Runtime {
    pub fn new(doc: &WidgetBlueprint) -> Self {
        Self {
            widgets: doc.widgets.clone(),
            variables: doc.variables.iter().map(|v| (v.id, v.initial)).collect(),
            actors: BTreeMap::new(),
        }
    }
    pub fn actor_visible(&self, index: usize, authored: bool) -> bool {
        self.actors
            .get(&index)
            .and_then(|a| a.visible)
            .unwrap_or(authored)
    }
    pub fn actor_transform(&self, index: usize, authored: glam::Mat4) -> glam::Mat4 {
        self.actors.get(&index).map_or(authored, |a| {
            glam::Mat4::from_translation(glam::Vec3::from_array(a.metres))
                * authored
                * glam::Mat4::from_rotation_y(a.degrees.to_radians())
        })
    }
    pub fn fire(&mut self, doc: &WidgetBlueprint, event: Event) -> Vec<Command> {
        let mut at = doc.nodes.iter().find(|n| n.op.event() == Some(event));
        let mut commands = Vec::new();
        let mut continuations = Vec::new();
        let outgoing = |id, port| {
            doc.wires
                .iter()
                .find(|w| w.from == id && w.port == port)
                .and_then(|w| doc.nodes.iter().find(|n| n.id == w.to))
        };
        for _ in 0..MAX_EVENT_STEPS {
            while at.is_none() {
                let Some(return_to) = continuations.pop() else {
                    return commands;
                };
                at = return_to;
            }
            let node = at.unwrap();
            let mut port = 0;
            match &node.op {
                Op::SetText {
                    widget: Some(id),
                    text,
                } => {
                    if let Some(w) = self.widgets.iter_mut().find(|w| w.id == *id) {
                        w.text.clone_from(text);
                    }
                }
                Op::SetVisible {
                    widget: Some(id),
                    value,
                } => {
                    if let Some(w) = self.widgets.iter_mut().find(|w| w.id == *id) {
                        w.visible = *value;
                    }
                }
                Op::SetBool {
                    variable: Some(id),
                    value,
                } => {
                    if let Some(v) = self.variables.get_mut(id) {
                        *v = *value;
                    }
                }
                Op::ReadCheckbox {
                    widget: Some(id),
                    variable: Some(var),
                } => {
                    if let Some((w, v)) = self
                        .widgets
                        .iter()
                        .find(|w| w.id == *id)
                        .zip(self.variables.get_mut(var))
                    {
                        *v = w.checked;
                    }
                }
                Op::Branch { variable } => {
                    port = if variable
                        .and_then(|id| self.variables.get(&id).copied())
                        .unwrap_or(false)
                    {
                        0
                    } else {
                        1
                    }
                }
                Op::Call { function: Some(id) } => {
                    if let Some(entry) = doc
                        .nodes
                        .iter()
                        .find(|n| n.id == *id && matches!(n.op, Op::Function { .. }))
                    {
                        continuations.push(outgoing(node.id, 0));
                        at = Some(entry);
                        continue;
                    }
                }
                Op::SetActorVisible {
                    actor: Some(index),
                    value,
                } => self.actors.entry(*index).or_default().visible = Some(*value),
                Op::SetActorOffset {
                    actor: Some(index),
                    metres,
                } => self.actors.entry(*index).or_default().metres = *metres,
                Op::SetActorYaw {
                    actor: Some(index),
                    degrees,
                } => self.actors.entry(*index).or_default().degrees = *degrees,
                Op::ResetActor { actor: Some(index) } => {
                    self.actors.remove(index);
                }
                Op::Play => commands.push(Command::Play),
                Op::Pause => commands.push(Command::Pause),
                Op::Seek { frame } => commands.push(Command::Seek(*frame)),
                _ => {}
            }
            at = outgoing(node.id, port);
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_graph_runs_branches_and_rejects_cycles() -> Result<()> {
        let mut doc = WidgetBlueprint::default();
        let widget = doc.add_widget(WidgetKind::Checkbox).unwrap();
        let label = doc.add_widget(WidgetKind::Label).unwrap();
        let variable = doc.add_variable().unwrap();
        let event = doc
            .add_node(Op::OnChange {
                widget: Some(widget),
            })
            .unwrap();
        let read = doc
            .add_node(Op::ReadCheckbox {
                widget: Some(widget),
                variable: Some(variable),
            })
            .unwrap();
        let branch = doc
            .add_node(Op::Branch {
                variable: Some(variable),
            })
            .unwrap();
        let text = doc
            .add_node(Op::SetText {
                widget: Some(label),
                text: "Enabled".into(),
            })
            .unwrap();
        let seek = doc.add_node(Op::Seek { frame: 48 }).unwrap();
        let pause = doc.add_node(Op::Pause).unwrap();
        for (from, port, to) in [
            (event, 0, read),
            (read, 0, branch),
            (branch, 0, text),
            (text, 0, seek),
            (branch, 1, pause),
        ] {
            doc.connect(Wire { from, port, to })?;
        }
        let good = doc.clone();
        assert!(doc
            .connect(Wire {
                from: seek,
                port: 0,
                to: read
            })
            .is_err());
        assert_eq!(doc, good);
        let mut rt = Runtime::new(&doc);
        assert_eq!(rt.fire(&doc, Event::Change(widget)), [Command::Pause]);
        rt.widgets[0].checked = true;
        assert_eq!(rt.fire(&doc, Event::Change(widget)), [Command::Seek(48)]);
        assert_eq!(rt.widgets[1].text, "Enabled");
        assert_eq!(doc.widgets[1].text, "Label");
        doc.remove_widget(widget);
        doc.remove_variable(variable);
        doc.remove_node(text);
        doc.validate()?;
        Ok(())
    }
}
