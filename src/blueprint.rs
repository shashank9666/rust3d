//! A bounded, deterministic graph for authoring animation, not gameplay scripts.
use crate::project::Actor;
use anyhow::{ensure, Context, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub(crate) mod state_machine;
use state_machine::StateMachine;

pub type NodeId = u32;
pub const MAX_NODES: usize = 96;
pub const PLACE_LIMIT: [f32; 2] = [1136., 674.];

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Blueprint {
    pub nodes: BTreeMap<NodeId, Node>,
    pub wires: Vec<Wire>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) state_machines: BTreeMap<NodeId, StateMachine>,
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub position: [f32; 2],
    pub kind: NodeKind,
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeKind {
    Time,
    Number {
        value: f32,
    },
    Add,
    Multiply,
    Sine,
    LoopPhase {
        period: f32,
    },
    ActionProgress {
        start: f32,
        duration: f32,
    },
    Output {
        actor: Option<usize>,
        channel: Channel,
    },
    ClipBlend {
        actor: Option<usize>,
        clips: [usize; 2],
    },
    StateMachine { actor: Option<usize> },
}

impl NodeKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Time => "Sequence Time",
            Self::Number { .. } => "Number",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Sine => "Sine Wave",
            Self::LoopPhase { .. } => "Loop Phase",
            Self::ActionProgress { .. } => "Action Progress",
            Self::Output { .. } => "Actor Output",
            Self::ClipBlend { .. } => "1D Clip Blend",
            Self::StateMachine { .. } => "Animation State Machine",
        }
    }

    pub fn inputs(self) -> &'static [&'static str] {
        match self {
            Self::Time
            | Self::Number { .. }
            | Self::LoopPhase { .. }
            | Self::ActionProgress { .. }
            | Self::StateMachine { .. } => &[],
            Self::Add | Self::Multiply => &["A", "B"],
            Self::Sine => &["Cycles"],
            Self::Output { .. } => &["Value"],
            Self::ClipBlend { .. } => &["Weight"],
        }
    }

    pub fn output(self) -> Option<&'static str> {
        match self {
            Self::Time => Some("Seconds"),
            Self::Output { .. } | Self::ClipBlend { .. } | Self::StateMachine { .. } => None,
            _ => Some("Value"),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    MoveX,
    MoveY,
    MoveZ,
    RotateX,
    RotateY,
    RotateZ,
    Scale,
}

impl Channel {
    pub const ALL: [Self; 7] = [
        Self::MoveX,
        Self::MoveY,
        Self::MoveZ,
        Self::RotateX,
        Self::RotateY,
        Self::RotateZ,
        Self::Scale,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MoveX => "Position X offset",
            Self::MoveY => "Position Y offset",
            Self::MoveZ => "Position Z offset",
            Self::RotateX => "Rotation X offset (°)",
            Self::RotateY => "Rotation Y offset (°)",
            Self::RotateZ => "Rotation Z offset (°)",
            Self::Scale => "Scale multiplier",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Wire {
    pub source: NodeId,
    pub target: NodeId,
    pub input: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Adjustment {
    move_by: Vec3,
    rotate_by: Vec3,
    scale_by: f32,
}

impl Default for Adjustment {
    fn default() -> Self {
        Self {
            move_by: Vec3::ZERO,
            rotate_by: Vec3::ZERO,
            scale_by: 1.,
        }
    }
}

impl Adjustment {
    pub fn apply(self, actor: &mut Actor) {
        actor.position += self.move_by;
        actor.rotation += self.rotate_by;
        actor.scale = (actor.scale * self.scale_by).clamp(0.001, 1000.);
    }

    fn set(&mut self, channel: Channel, value: f32) {
        match channel {
            Channel::MoveX => self.move_by.x = value,
            Channel::MoveY => self.move_by.y = value,
            Channel::MoveZ => self.move_by.z = value,
            Channel::RotateX => self.rotate_by.x = value,
            Channel::RotateY => self.rotate_by.y = value,
            Channel::RotateZ => self.rotate_by.z = value,
            Channel::Scale => self.scale_by = value.clamp(0.001, 1000.),
        }
    }
}

impl Blueprint {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn add(&mut self, kind: NodeKind, position: [f32; 2]) -> Result<NodeId> {
        ensure!(
            self.nodes.len() < MAX_NODES,
            "This graph can contain at most {MAX_NODES} nodes"
        );
        let id = (1..=MAX_NODES as NodeId)
            .find(|id| !self.nodes.contains_key(id))
            .context("No free node ID")?;
        self.nodes.insert(id, Node { position, kind });
        if matches!(kind, NodeKind::StateMachine { .. }) {
            self.state_machines.insert(id, StateMachine::default());
        }
        Ok(id)
    }

    pub fn delete(&mut self, id: NodeId) {
        self.nodes.remove(&id);
        self.state_machines.remove(&id);
        self.wires
            .retain(|wire| wire.source != id && wire.target != id);
    }

    pub fn disconnect(&mut self, target: NodeId, input: u8) -> bool {
        let before = self.wires.len();
        self.wires
            .retain(|wire| wire.target != target || wire.input != input);
        self.wires.len() != before
    }

    fn check_wire(&self, wire: Wire) -> Result<()> {
        let source = self
            .nodes
            .get(&wire.source)
            .context("Missing source node")?;
        let target = self
            .nodes
            .get(&wire.target)
            .context("Missing destination node")?;
        ensure!(
            source.kind.output().is_some(),
            "The source node has no output"
        );
        ensure!(
            (wire.input as usize) < target.kind.inputs().len(),
            "The destination input does not exist"
        );
        Ok(())
    }

    pub fn connect(&mut self, wire: Wire) -> Result<()> {
        self.check_wire(wire)?;
        ensure!(
            !self.reaches(wire.target, wire.source, &mut HashSet::new()),
            "This wire would create a feedback loop"
        );
        self.disconnect(wire.target, wire.input);
        self.wires.push(wire);
        Ok(())
    }

    fn reaches(&self, from: NodeId, to: NodeId, seen: &mut HashSet<NodeId>) -> bool {
        from == to
            || (seen.insert(from)
                && self
                    .wires
                    .iter()
                    .filter(|wire| wire.source == from)
                    .any(|wire| self.reaches(wire.target, to, seen)))
    }

    pub fn set_output(
        &mut self,
        id: NodeId,
        actor: Option<usize>,
        channel: Channel,
        actor_count: usize,
    ) -> Result<()> {
        ensure!(
            actor.is_none_or(|n| n < actor_count),
            "Choose a valid actor"
        );
        ensure!(
            actor.is_none()
                || !self.nodes.iter().any(|(&other, node)| {
                    other != id && node.kind == NodeKind::Output { actor, channel }
                }),
            "This property already has an Actor Output"
        );
        let node = self.nodes.get_mut(&id).context("Missing output node")?;
        ensure!(
            matches!(node.kind, NodeKind::Output { .. }),
            "Choose an Actor Output node"
        );
        node.kind = NodeKind::Output { actor, channel };
        Ok(())
    }

    pub fn set_clip_blend(
        &mut self, id: NodeId, actor: Option<usize>, clips: [usize; 2], actor_count: usize,
    ) -> Result<()> {
        self.check_pose_target(id, actor, actor_count)?;
        let node = self.nodes.get_mut(&id).context("Missing blend node")?;
        ensure!(matches!(node.kind, NodeKind::ClipBlend { .. }), "Choose a 1D Clip Blend node");
        node.kind = NodeKind::ClipBlend { actor, clips };
        Ok(())
    }

    fn check_pose_target(&self, id: NodeId, actor: Option<usize>, actors: usize) -> Result<()> {
        ensure!(actor.is_none_or(|i| i < actors), "Choose a valid rig actor");
        ensure!(actor.is_none() || !self.nodes.iter().any(|(&other, node)| {
            other != id && matches!(node.kind,
                NodeKind::ClipBlend { actor: target, .. } | NodeKind::StateMachine { actor: target }
                if target == actor)
        }), "This actor already has a pose output");
        Ok(())
    }

    pub(crate) fn set_state_machine(
        &mut self, id: NodeId, actor: Option<usize>, machine: StateMachine, actors: usize,
    ) -> Result<()> {
        self.check_pose_target(id, actor, actors)?;
        machine.validate()?;
        let node = self.nodes.get_mut(&id).context("Missing state machine node")?;
        ensure!(matches!(node.kind, NodeKind::StateMachine { .. }), "Choose a state machine node");
        node.kind = NodeKind::StateMachine { actor };
        self.state_machines.insert(id, machine);
        Ok(())
    }

    pub fn actor_removed(&mut self, index: usize) {
        for node in self.nodes.values_mut() {
            if let NodeKind::Output {
                actor: Some(target),
                channel,
            } = node.kind
            {
                let actor = if target == index {
                    None
                } else {
                    Some(target - usize::from(target > index))
                };
                node.kind = NodeKind::Output { actor, channel };
            }
            if let NodeKind::ClipBlend { actor: Some(target), clips } = node.kind {
                let actor = (target != index).then(|| target - usize::from(target > index));
                node.kind = NodeKind::ClipBlend { actor, clips };
            }
            if let NodeKind::StateMachine { actor: Some(target) } = node.kind {
                let actor = (target != index).then(|| target - usize::from(target > index));
                node.kind = NodeKind::StateMachine { actor };
            }
        }
    }

    pub fn validate(&self, actors: usize) -> Result<()> {
        ensure!(
            self.nodes.len() <= MAX_NODES && self.wires.len() <= MAX_NODES * 2
                && self.state_machines.len() <= MAX_NODES,
            "Blueprint is too large"
        );
        let mut sinks = HashSet::new();
        let mut clip_sinks = HashSet::new();
        for (&id, node) in &self.nodes {
            ensure!(
                (1..=MAX_NODES as NodeId).contains(&id),
                "Invalid blueprint node ID"
            );
            ensure!(
                node.position
                    .iter()
                    .zip(PLACE_LIMIT)
                    .all(|(&v, limit)| (0. ..=limit).contains(&v)),
                "Invalid blueprint node position"
            );
            match node.kind {
                NodeKind::LoopPhase { period } => {
                    ensure!((0.01..=3600.).contains(&period), "Invalid loop period")
                }
                NodeKind::ActionProgress { start, duration } => ensure!(
                    (0. ..=3600.).contains(&start) && (0.01..=3600.).contains(&duration),
                    "Invalid action time"
                ),
                NodeKind::Number { value } => ensure!(
                    (-100_000. ..=100_000.).contains(&value),
                    "Invalid blueprint number"
                ),
                NodeKind::Output {
                    actor: Some(actor),
                    channel,
                } => {
                    ensure!(
                        actor < actors,
                        "Blueprint output references a missing actor"
                    );
                    ensure!(
                        sinks.insert((actor, channel)),
                        "Duplicate blueprint output for actor property"
                    );
                }
                NodeKind::ClipBlend { actor: Some(actor), .. } => {
                    ensure!(actor < actors, "Clip blend references a missing actor");
                    ensure!(clip_sinks.insert(actor), "Duplicate pose output for this actor");
                }
                NodeKind::StateMachine { actor } => {
                    if let Some(actor) = actor {
                        ensure!(actor < actors, "State machine references a missing actor");
                        ensure!(clip_sinks.insert(actor), "Duplicate pose output for this actor");
                    }
                    self.state_machines.get(&id).context("Missing state machine settings")?.validate()?;
                }
                _ => (),
            }
        }
        ensure!(self.state_machines.keys().all(|id| self.nodes.get(id).is_some_and(|n| {
            matches!(n.kind, NodeKind::StateMachine { .. })
        })), "State machine settings reference a missing node");
        let mut slots = HashSet::new();
        for wire in &self.wires {
            self.check_wire(*wire)?;
            ensure!(
                slots.insert((wire.target, wire.input)),
                "Blueprint input has multiple wires"
            );
            ensure!(
                !self.reaches(wire.target, wire.source, &mut HashSet::new()),
                "Blueprint contains a feedback loop"
            );
        }
        Ok(())
    }

    pub fn affects_actor(&self, index: usize) -> bool {
        self.wires.iter().any(|wire| {
            self.nodes.get(&wire.target).is_some_and(|node| {
                matches!(node.kind, NodeKind::Output { actor: Some(actor), .. } if actor == index)
            })
        })
    }

    pub fn preview(&self, id: NodeId, frame: u32, fps: u32) -> Option<f32> {
        let node = self.nodes.get(&id)?;
        let inputs: BTreeMap<_, _> = self
            .wires
            .iter()
            .map(|wire| ((wire.target, wire.input), wire.source))
            .collect();
        let source = if node.kind.output().is_none() {
            *inputs.get(&(id, 0))?
        } else {
            id
        };
        let value = self.signal(
            source,
            &inputs,
            &mut BTreeMap::new(),
            frame as f32 / fps.max(1) as f32,
            0,
        );
        Some(if matches!(node.kind, NodeKind::ClipBlend { .. }) { value.clamp(0., 1.) } else { value })
    }

    fn clip_blend_input(&self, index: usize) -> Option<(NodeId, [usize; 2])> {
        let (&id, node) = self.nodes.iter().find(|(_, node)| {
            matches!(node.kind, NodeKind::ClipBlend { actor: Some(target), .. } if target == index)
        })?;
        let NodeKind::ClipBlend { clips, .. } = node.kind else { unreachable!() };
        let wire = self.wires.iter().find(|wire| wire.target == id && wire.input == 0)?;
        Some((wire.source, clips))
    }

    fn machine_for(&self, index: usize) -> Option<&StateMachine> {
        let (&id, _) = self.nodes.iter().find(|(_, node)| {
            matches!(node.kind, NodeKind::StateMachine { actor: Some(actor) } if actor == index)
        })?;
        self.state_machines.get(&id).filter(|m| !m.states.is_empty())
    }

    pub(crate) fn poses_actor(&self, index: usize) -> bool {
        self.clip_blend_input(index).is_some() || self.machine_for(index).is_some()
    }

    /// Sample the pose graph first, then apply normal authored face/body/IK layers.
    /// No seek or run history is required, so viewport and shutter samples can share this.
    pub(crate) fn pose_sample(
        &self, index: usize, actor: &Actor, rig: &crate::rig::Rig, frame: f32, fps: u32,
        world: glam::Mat4, eye: Option<Vec3>,
    ) -> crate::rig::Sample {
        let blend = actor.animation_sections.is_empty().then(|| self.clip_blend_input(index))
            .flatten().filter(|(_, clips)| clips.iter().all(|&clip| clip < rig.clips.len()));
        let machine = actor.animation_sections.is_empty().then(|| self.machine_for(index))
            .flatten().filter(|machine| machine.states.iter().all(|s| s.clip < rig.clips.len()));
        let mut sample = if let Some(machine) = machine {
            actor.rig_sample_from(rig, frame, fps, |at| {
                machine.at(f64::from(at) / f64::from(fps.max(1))).and_then(|pose| {
                    let playback = |sample: state_machine::StateTime| {
                        let state = machine.states.get(sample.index)?;
                        Some((state.clip, state.repeat, sample.seconds))
                    };
                    let current = playback(pose.current)?;
                    let from = pose.blend_from.and_then(|(time, weight)| Some((playback(time)?, weight)));
                    rig.sample_timed_state(current, from)
                }).unwrap_or_else(|| rig.sample(actor.playback, &[], at, fps))
            })
        } else if let Some((source, clips)) = blend {
            let inputs = self.wires.iter().map(|wire| ((wire.target, wire.input), wire.source)).collect();
            actor.rig_sample_from(rig, frame, fps, |at| {
                let weight = self.signal(source, &inputs, &mut BTreeMap::new(), at / fps.max(1) as f32, 0);
                rig.sample_clip_blend(clips, weight, at, fps)
                    .unwrap_or_else(|| rig.sample(actor.playback, &[], at, fps))
            })
        } else {
            actor.rig_sample(rig, frame, fps)
        };
        actor.apply_foot_plants(&mut sample, frame, || world);
        if let Some(eye) = eye { actor.apply_camera_gaze(rig, &mut sample, world, eye); }
        sample
    }

    pub(crate) fn portrait_focus_transform(
        &self, index: usize, actor: &Actor, rig: Option<&crate::rig::Rig>,
        frame: f32, fps: u32, world: glam::Mat4,
    ) -> glam::Mat4 {
        let Some(rig) = rig.filter(|rig| actor.visible && rig.has_portrait_anchor()) else { return world };
        let sample = self.pose_sample(index, actor, rig, frame, fps, world, None);
        let Some(point) = rig.portrait_anchor(sample).map(|p| world.transform_point3(p))
            .filter(|p| p.is_finite()) else { return world };
        glam::Mat4 { w_axis: point.extend(1.), ..world }
    }

    fn evaluate_with(
        &self,
        frame: f32,
        fps: u32,
        only: Option<usize>,
    ) -> BTreeMap<usize, Adjustment> {
        let mut out: BTreeMap<usize, Adjustment> = BTreeMap::new();
        let driven: Vec<_> = self
            .nodes
            .iter()
            .filter_map(|(&id, node)| match node.kind {
                NodeKind::Output {
                    actor: Some(actor),
                    channel,
                } if only.is_none_or(|only| only == actor) => Some((id, actor, channel)),
                _ => None,
            })
            .collect();
        if driven.is_empty() {
            return out;
        }
        let inputs: BTreeMap<_, _> = self
            .wires
            .iter()
            .map(|wire| ((wire.target, wire.input), wire.source))
            .collect();
        let mut cache = BTreeMap::new();
        let t = frame / fps.max(1) as f32;
        for (id, actor, channel) in driven {
            if let Some(&input) = inputs.get(&(id, 0)) {
                let value = self.signal(input, &inputs, &mut cache, t, 0);
                out.entry(actor).or_default().set(channel, value);
            }
        }
        out
    }

    pub fn evaluate(&self, frame: u32, fps: u32) -> BTreeMap<usize, Adjustment> {
        self.evaluate_subframe(frame as f32, fps)
    }

    pub(crate) fn evaluate_subframe(&self, frame: f32, fps: u32) -> BTreeMap<usize, Adjustment> {
        self.evaluate_with(frame, fps, None)
    }

    pub fn adjustment(&self, actor: usize, frame: u32, fps: u32) -> Option<Adjustment> {
        self.adjustment_subframe(actor, frame as f32, fps)
    }

    pub(crate) fn adjustment_subframe(&self, actor: usize, frame: f32, fps: u32) -> Option<Adjustment> {
        self.affects_actor(actor)
            .then(|| self.evaluate_with(frame, fps, Some(actor)).remove(&actor))
            .flatten()
    }

    fn signal(
        &self,
        id: NodeId,
        inputs: &BTreeMap<(NodeId, u8), NodeId>,
        cache: &mut BTreeMap<NodeId, f32>,
        seconds: f32,
        depth: usize,
    ) -> f32 {
        if let Some(&value) = cache.get(&id) {
            return value;
        }
        if depth >= MAX_NODES {
            return 0.;
        }
        let Some(node) = self.nodes.get(&id) else {
            return 0.;
        };
        let mut input = |slot| {
            inputs.get(&(id, slot)).map_or(0., |&from| {
                self.signal(from, inputs, cache, seconds, depth + 1)
            })
        };
        let value = match node.kind {
            NodeKind::Time => seconds,
            NodeKind::Number { value } => value,
            NodeKind::Add => input(0) + input(1),
            NodeKind::Multiply => input(0) * input(1),
            NodeKind::Sine => (input(0).fract() * std::f32::consts::TAU).sin(),
            NodeKind::LoopPhase { period } => seconds.rem_euclid(period) / period,
            NodeKind::ActionProgress { start, duration } => {
                let t = ((seconds - start) / duration).clamp(0., 1.);
                t * t * (3. - 2. * t)
            }
            NodeKind::Output { .. } | NodeKind::ClipBlend { .. } | NodeKind::StateMachine { .. } => 0.,
        }
        .clamp(-100_000., 100_000.);
        cache.insert(id, value);
        value
    }

    /// Append an editable move without covering existing nodes or replacing an output.
    pub fn timed_move(&mut self, actor: usize, actor_count: usize, start: f32) -> Result<NodeId> {
        let offsets = [[0., 0.], [0., 125.], [205., 0.], [410., 0.]];
        let mut positions = None;
        'rows: for row in 0..6 {
            for column in 0..5 {
                let origin = [30. + column as f32 * 165., 35. + row as f32 * 100.];
                let candidate = offsets.map(|[x, y]| [origin[0] + x, origin[1] + y]);
                if candidate.iter().all(|&[x, y]| {
                    x <= PLACE_LIMIT[0] && y <= PLACE_LIMIT[1] && self.nodes.values().all(|node| {
                        (node.position[0] - x).abs() >= 170. || (node.position[1] - y).abs() >= 96.
                    })
                }) {
                    positions = Some(candidate);
                    break 'rows;
                }
            }
        }
        let [progress_at, distance_at, multiply_at, output_at] =
            positions.context("No room to lay out a Timed Move; move existing nodes first")?;
        let mut draft = self.clone();
        let progress = draft.add(NodeKind::ActionProgress { start, duration: 1. }, progress_at)?;
        let distance = draft.add(NodeKind::Number { value: 3. }, distance_at)?;
        let multiply = draft.add(NodeKind::Multiply, multiply_at)?;
        let output = draft.add(NodeKind::Output { actor: None, channel: Channel::MoveX }, output_at)?;
        draft.set_output(output, Some(actor), Channel::MoveX, actor_count)?;
        for (source, target, input) in [
            (progress, multiply, 0),
            (distance, multiply, 1),
            (multiply, output, 0),
        ] {
            draft.connect(Wire { source, target, input })?;
        }
        draft.validate(actor_count)?;
        *self = draft;
        Ok(output)
    }

    pub fn wave(&mut self, actor: usize, actor_count: usize) -> Result<NodeId> {
        let mut draft = self.clone();
        let time = draft.add(NodeKind::Time, [30., 50.])?;
        let sine = draft.add(NodeKind::Sine, [235., 50.])?;
        let amp = draft.add(NodeKind::Number { value: 1.5 }, [235., 175.])?;
        let mul = draft.add(NodeKind::Multiply, [440., 50.])?;
        let sink = draft.add(
            NodeKind::Output {
                actor: None,
                channel: Channel::MoveY,
            },
            [645., 50.],
        )?;
        draft.set_output(sink, Some(actor), Channel::MoveY, actor_count)?;
        for (source, target, input) in [
            (time, sine, 0),
            (sine, mul, 0),
            (amp, mul, 1),
            (mul, sink, 0),
        ] {
            draft.connect(Wire {
                source,
                target,
                input,
            })?;
        }
        *self = draft;
        Ok(sink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Project, SceneActorKind};

    #[test]
    fn timed_move_preset_starts_at_the_playhead_and_survives_reopen() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let actor = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        assert!(project.blueprint.timed_move(actor, 1, f32::NAN).is_err());
        assert!(project.blueprint.is_empty());
        project.blueprint.timed_move(actor, 1, 2.)?;
        let graph = project.blueprint.clone();
        assert!(project.blueprint.timed_move(actor, 1, 3.).is_err());
        assert_eq!(project.blueprint, graph);
        let other = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        project.blueprint.timed_move(other, 2, 4.)?;
        for (&id, original) in &graph.nodes {
            assert_eq!(project.blueprint.nodes[&id], *original);
        }
        assert!(project.blueprint.wires.starts_with(&graph.wires));
        assert_eq!(project.blueprint.nodes.len(), 8);
        for (&id, node) in &project.blueprint.nodes {
            if !graph.nodes.contains_key(&id) {
                assert!(graph.nodes.values().all(|old|
                    (old.position[0] - node.position[0]).abs() >= 170.
                    || (old.position[1] - node.position[1]).abs() >= 96.
                ));
            }
        }
        project.save()?;
        let reopened = Project::open(dir.path())?;
        let mut later = reopened.actors[other].clone();
        reopened.blueprint.adjustment(other, 108, 24).unwrap().apply(&mut later);
        assert_eq!(later.position.x, 1.5);
        for (frame, expected) in [(96, 3.), (60, 1.5), (0, 0.), (48, 0.), (54, 0.46875), (72, 3.)] {
            let mut moved = reopened.actors[actor].clone();
            reopened.blueprint.adjustment(actor, frame, 24).unwrap().apply(&mut moved);
            assert!((moved.position.x - expected).abs() < 1e-5);
            assert_eq!((moved.position.y, moved.position.z), (0., 0.));
        }
        Ok(())
    }

    #[test]
    fn wave_is_deterministic_and_remaps_targets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let actor = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let sink = project.blueprint.wave(actor, project.actors.len())?;
        let before = project.blueprint.clone();
        assert!(project.blueprint.wave(actor, project.actors.len()).is_err());
        assert_eq!(project.blueprint, before, "template must be atomic");
        let mut result = project.actors[actor].clone();
        project
            .blueprint
            .adjustment(actor, 6, 24)
            .unwrap()
            .apply(&mut result);
        assert!((result.position.y - 1.5).abs() < 1e-5);
        let mut result = project.actors[actor].clone();
        project.blueprint.evaluate(18, 24)[&actor].apply(&mut result);
        assert!((result.position.y + 1.5).abs() < 1e-5);
        project.blueprint.validate(project.actors.len())?;
        project.save()?;
        assert_eq!(Project::open(dir.path())?.blueprint, project.blueprint);
        project.blueprint.actor_removed(0);
        assert!(project.blueprint.adjustment(0, 6, 24).is_some());
        project.blueprint.actor_removed(0);
        assert_eq!(
            project.blueprint.nodes[&sink].kind,
            NodeKind::Output {
                actor: None,
                channel: Channel::MoveY
            }
        );
        assert!(project.blueprint.evaluate(6, 24).is_empty());
        Ok(())
    }

    #[test]
    fn clip_blend_requires_one_wired_sink_and_remaps_on_actor_removal() -> Result<()> {
        let mut graph = Blueprint::default();
        let start = graph.add(NodeKind::Number { value: 2. }, [0., 0.])?;
        let blend = graph.add(NodeKind::ClipBlend { actor: None, clips: [0, 1] }, [180., 0.])?;
        let other = graph.add(NodeKind::ClipBlend { actor: None, clips: [0, 1] }, [180., 120.])?;
        graph.set_clip_blend(blend, Some(2), [0, 1], 3)?;
        assert!(graph.set_clip_blend(other, Some(2), [0, 1], 3).is_err());
        assert!(graph.set_clip_blend(other, Some(3), [0, 1], 3).is_err());
        assert!(!graph.poses_actor(2));
        graph.connect(Wire { source: start, target: blend, input: 0 })?;
        assert!(graph.poses_actor(2));
        assert_eq!(graph.preview(blend, 5, 24), Some(1.));
        assert!(graph.evaluate(5, 24).is_empty(), "pose blend is not a transform edit");
        graph.actor_removed(0);
        assert!(graph.poses_actor(1));
        assert!(!graph.poses_actor(2));
        graph.actor_removed(1);
        assert!(!graph.poses_actor(1));
        assert_eq!(graph.nodes[&blend].kind, NodeKind::ClipBlend { actor: None, clips: [0, 1] });
        graph.validate(1)?;
        Ok(())
    }

    #[test]
    fn wires_replace_single_inputs_but_reject_cycles() -> Result<()> {
        let mut graph = Blueprint::default();
        let a = graph.add(NodeKind::Add, [0., 0.])?;
        let b = graph.add(NodeKind::Add, [180., 0.])?;
        let c = graph.add(NodeKind::Number { value: 1. }, [0., 90.])?;
        let link = |source, target, input| Wire {
            source,
            target,
            input,
        };
        graph.connect(link(a, b, 0))?;
        assert!(graph.connect(link(b, a, 1)).is_err());
        assert_eq!(graph.wires, vec![link(a, b, 0)]);
        graph.connect(link(c, b, 0))?;
        assert_eq!(graph.wires, vec![link(c, b, 0)]);
        graph.delete(c);
        assert!(graph.wires.is_empty());
        graph.validate(0)?;
        Ok(())
    }
}

#[test]
fn loop_and_action_follow_absolute_sequence_time() -> Result<()> {
    let mut graph = Blueprint::default();
    let cycle = graph.add(NodeKind::LoopPhase { period: 2. }, [0., 0.])?;
    let action = graph.add(
        NodeKind::ActionProgress {
            start: 1.,
            duration: 2.,
        },
        [0., 0.],
    )?;
    let payload = serde_json::to_vec(&graph)?;
    let graph: Blueprint = serde_json::from_slice(&payload)?;
    graph.validate(0)?;
    assert_eq!(graph.preview(cycle, 60, 24), Some(0.25));
    assert_eq!(graph.preview(cycle, 48, 24), Some(0.));
    assert_eq!(graph.preview(cycle, 12, 24), Some(0.25));
    assert_eq!(graph.preview(action, 96, 24), Some(1.));
    assert_eq!(graph.preview(action, 0, 24), Some(0.));
    assert_eq!(graph.preview(action, 48, 24), Some(0.5));
    Ok(())
}
