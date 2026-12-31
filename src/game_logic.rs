//! Bounded gameplay event graph. Data lives in the course; state lives only in a Run.
use super::{valid_point, valid_text, Course};
use anyhow::{ensure, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const LIMIT: usize = 64;
pub const EXTENT: f32 = 10000.;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub pos: [f32; 2],
    pub kind: Kind,
    pub next: [Option<usize>; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Kind {
    Begin,
    Interact {
        center: Vec3,
        radius: f32,
        prompt: String,
        once: bool,
    },
    Enter {
        center: Vec3,
        radius: f32,
        once: bool,
    },
    Timer {
        seconds: f32,
    },
    Set {
        flag: String,
        value: bool,
    },
    Branch {
        flag: String,
    },
    Add {
        points: i32,
    },
    AtLeast {
        points: i32,
    },
    Objective {
        text: String,
    },
    Win,
    Fail {
        text: String,
    },
}

impl Kind {
    pub fn event(&self) -> bool {
        matches!(
            self,
            Self::Begin | Self::Interact { .. } | Self::Enter { .. } | Self::Timer { .. }
        )
    }
    pub fn outputs(&self) -> usize {
        match self {
            Self::Win | Self::Fail { .. } => 0,
            Self::Branch { .. } | Self::AtLeast { .. } => 2,
            _ => 1,
        }
    }
    pub fn title(&self) -> &'static str {
        match self {
            Self::Begin => "Begin Play",
            Self::Interact { .. } => "Interact (E)",
            Self::Enter { .. } => "Enter Zone",
            Self::Timer { .. } => "After Time",
            Self::Set { .. } => "Set Flag",
            Self::Branch { .. } => "Check Flag",
            Self::Add { .. } => "Add Score",
            Self::AtLeast { .. } => "Check Score",
            Self::Objective { .. } => "Set Objective",
            Self::Win => "Win",
            Self::Fail { .. } => "Fail",
        }
    }
}

impl Graph {
    pub fn starter(course: &Course) -> Self {
        use Kind::*;
        let mut g = Self::default();
        let start = course.spawn_eye - Vec3::Y * 1.6;
        let key = "HasKey".to_owned();
        let mut add = |x, y, kind, a, b| {
            g.nodes.push(Node {
                pos: [x, y],
                kind,
                next: [a, b],
            })
        };
        add(0., 0., Begin, Some(1), None);
        add(
            230.,
            0.,
            Objective {
                text: "Pick up the key".into(),
            },
            None,
            None,
        );
        add(
            0.,
            140.,
            Interact {
                center: start,
                radius: 1.2,
                prompt: "Pick up key".into(),
                once: true,
            },
            Some(3),
            None,
        );
        add(
            230.,
            140.,
            Set {
                flag: key.clone(),
                value: true,
            },
            Some(4),
            None,
        );
        add(
            460.,
            140.,
            Objective {
                text: "Key found. Use exit.".into(),
            },
            None,
            None,
        );
        add(
            0.,
            315.,
            Interact {
                center: course.goal,
                radius: course.goal_radius,
                prompt: "Use exit".into(),
                once: false,
            },
            Some(6),
            None,
        );
        add(230., 315., Branch { flag: key }, Some(7), Some(8));
        add(460., 270., Win, None, None);
        add(
            460.,
            410.,
            Objective {
                text: "Locked. Find the key.".into(),
            },
            None,
            None,
        );
        g
    }
    pub fn remove(&mut self, id: usize) {
        self.nodes.remove(id);
        for node in &mut self.nodes {
            for out in &mut node.next {
                *out = out.and_then(|n| {
                    if n == id {
                        None
                    } else {
                        Some(n - usize::from(n > id))
                    }
                });
            }
        }
    }
    pub fn wire(&mut self, from: usize, port: usize, to: usize) -> Result<()> {
        ensure!(
            self.nodes
                .get(from)
                .is_some_and(|n| port < n.kind.outputs()),
            "Select an output"
        );
        ensure!(
            self.nodes.get(to).is_some_and(|n| !n.kind.event()),
            "Events have no inputs"
        );
        let old = self.nodes[from].next[port].replace(to);
        if self.order().is_err() {
            self.nodes[from].next[port] = old;
            anyhow::bail!("Loop blocked. Use another event to repeat an action.");
        }
        Ok(())
    }
    // Topological order validates all edges, including disconnected subgraphs.
    fn order(&self) -> Result<Vec<usize>> {
        let mut degree = vec![0usize; self.nodes.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            for (port, out) in n.next.iter().enumerate() {
                if let Some(target) = out {
                    ensure!(
                        port < n.kind.outputs()
                            && self.nodes.get(*target).is_some_and(|n| !n.kind.event()),
                        "Invalid link from node #{}",
                        i + 1
                    );
                    degree[*target] += 1;
                }
            }
        }
        let mut list: Vec<_> = degree
            .iter()
            .enumerate()
            .filter_map(|(i, &d)| (d == 0).then_some(i))
            .collect();
        let mut cursor = 0;
        while cursor < list.len() {
            for &j in self.nodes[list[cursor]].next.iter().flatten() {
                degree[j] -= 1;
                if degree[j] == 0 {
                    list.push(j);
                }
            }
            cursor += 1;
        }
        ensure!(
            list.len() == self.nodes.len(),
            "Game logic cannot contain cycles"
        );
        Ok(list)
    }
    pub fn validate(&self) -> Result<()> {
        use Kind::*;
        ensure!(
            (1..=LIMIT).contains(&self.nodes.len()),
            "Build a graph with 1 to {LIMIT} nodes"
        );
        let order = self.order()?;
        let mut reachable = vec![false; self.nodes.len()];
        let mut win = false;
        for i in order {
            let n = &self.nodes[i];
            let id = i + 1;
            ensure!(
                n.pos.iter().all(|x| x.abs() <= EXTENT),
                "Position invalid at #{id}"
            );
            ensure!(
                n.kind.event() || reachable[i],
                "Connect an input to #{} {}",
                id,
                n.kind.title()
            );
            if n.kind.event() || n.kind.outputs() == 2 {
                for p in 0..n.kind.outputs() {
                    ensure!(
                        n.next[p].is_some(),
                        "Connect #{} {}: {} output",
                        id,
                        n.kind.title(),
                        if n.kind.event() {
                            "event"
                        } else if p == 0 {
                            "true"
                        } else {
                            "false"
                        }
                    );
                }
            }
            for &j in n.next.iter().flatten() {
                reachable[j] = true;
            }
            match &n.kind {
                Enter { center, radius, .. } | Interact { center, radius, .. } => {
                    ensure!(
                        valid_point(*center) && (0.1..=30.).contains(radius),
                        "Check zone #{id}"
                    );
                    if let Interact { prompt, .. } = &n.kind {
                        ensure!(valid_text(prompt), "Enter a prompt for #{id}");
                    }
                }
                Set { flag, .. } | Branch { flag } => {
                    ensure!(
                        valid_text(flag) && flag.trim() == flag && flag.chars().count() <= 32,
                        "Flag #{id} needs a name (1-32 characters, no outer spaces)"
                    );
                    if matches!(n.kind, Branch { .. }) {
                        ensure!(
                            self.nodes
                                .iter()
                                .any(|v| matches!(&v.kind,Set{flag:name,..} if name==flag)),
                            "No Set Flag writes '{flag}' for #{id}"
                        );
                    }
                }
                Add { points } | AtLeast { points } => ensure!(
                    (-999999..=999999).contains(points),
                    "Score out of range at #{id}"
                ),
                Timer { seconds } => ensure!(
                    (0.1..=3600.).contains(seconds),
                    "Timer #{id} must be 0.1-3600 s"
                ),
                Fail { text } | Objective { text } => {
                    ensure!(valid_text(text), "Enter text for #{id}")
                }
                Win => win = true,
                Begin => {}
            }
        }
        ensure!(win, "Add a reachable Win node");
        Ok(())
    }
}

// A short, opt-in trace. Record IDs and scalar results rather than allocating
// node labels on each trigger. The immutable course owns all display text.
const TRACE_LIMIT: usize = 64;
#[derive(Clone, Copy, Debug)]
pub struct TraceEntry {
    pub id: usize,
    pub at: f32,
    pub branch: Option<bool>,
    pub score: i32,
}

#[derive(Default)]
pub struct State {
    trace: Option<std::collections::VecDeque<TraceEntry>>,
    flags: BTreeSet<String>,
    pub score: i32,
    pub objective: Option<String>,
    pub failure: Option<String>,
    elapsed: f32,
    started: bool,
    inside: u64,
    spent: u64,
}

pub enum Outcome {
    Playing,
    Won,
    Lost,
}

impl State {
    pub fn enable_trace(&mut self) {
        self.trace
            .get_or_insert_with(|| std::collections::VecDeque::with_capacity(TRACE_LIMIT));
    }

    pub fn trace(&self) -> Option<&std::collections::VecDeque<TraceEntry>> {
        self.trace.as_ref()
    }

    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    fn record(&mut self, id: usize, branch: Option<bool>) {
        let Some(log) = &mut self.trace else {
            return;
        };
        if log.len() == TRACE_LIMIT {
            log.pop_front();
        }
        log.push_back(TraceEntry {
            id,
            at: self.elapsed,
            branch,
            score: self.score,
        });
    }

    // Same nearest-zone choice for the HUD and execution. Ties use node order.
    pub fn interaction<'a>(&self, g: &'a Graph, feet: Vec3) -> Option<(usize, &'a str)> {
        g.nodes
            .iter()
            .take(LIMIT)
            .enumerate()
            .filter_map(|(i, n)| {
                let Kind::Interact {
                    center,
                    radius,
                    prompt,
                    ..
                } = &n.kind
                else {
                    return None;
                };
                let d = feet.distance_squared(*center);
                (self.spent & (1u64 << i) == 0 && d <= radius * radius).then_some((
                    i,
                    prompt.as_str(),
                    d,
                ))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(i, p, _)| (i, p))
    }
    pub fn tick(&mut self, g: &Graph, feet: Vec3, press: bool, dt: f32) -> Outcome {
        use Kind::*;
        let use_id = if press {
            self.interaction(g, feet).map(|x| x.0)
        } else {
            None
        };
        let first = !self.started;
        self.started = true;
        let before = self.elapsed;
        self.elapsed += dt;
        for (id, event) in g.nodes.iter().take(LIMIT).enumerate() {
            let bit = 1u64 << id;
            if self.spent & bit != 0 {
                continue;
            }
            let once = match &event.kind {
                Begin if first => true,
                Timer { seconds } if before < *seconds && self.elapsed >= *seconds => true,
                Interact { once, .. } if use_id == Some(id) => *once,
                Enter {
                    center,
                    radius,
                    once,
                } => {
                    if feet.distance_squared(*center) > radius * radius {
                        self.inside &= !bit;
                        continue;
                    }
                    if self.inside & bit != 0 {
                        continue;
                    }
                    self.inside |= bit;
                    *once
                }
                _ => continue,
            };
            if once {
                self.spent |= bit;
            }
            self.record(id, None);
            let mut next = event.next[0];
            // At most LIMIT events x LIMIT operations even for malformed in-memory graphs.
            for _ in 0..LIMIT {
                let Some(index) = next else {
                    break;
                };
                let Some(node) = g.nodes.get(index) else {
                    break;
                };
                let mut port = 0;
                match &node.kind {
                    Set { flag, value } => {
                        if *value {
                            self.flags.insert(flag.clone());
                        } else {
                            self.flags.remove(flag);
                        }
                    }
                    Branch { flag } => port = usize::from(!self.flags.contains(flag)),
                    Add { points } => self.score = self.score.saturating_add(*points),
                    AtLeast { points } => port = usize::from(self.score < *points),
                    Objective { text } => self.objective = Some(text.clone()),
                    Win => {
                        self.record(index, None);
                        return Outcome::Won;
                    }
                    Fail { text } => {
                        self.failure = Some(text.clone());
                        self.record(index, None);
                        return Outcome::Lost;
                    }
                    _ => break,
                }
                self.record(index, (node.kind.outputs() == 2).then_some(port == 0));
                next = node.next[port];
            }
        }
        Outcome::Playing
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Phase, Run};
    use super::*;
    fn course() -> Course {
        serde_json::from_str(r#"{"title":"Room","objective":"Find the exit","success":"Done","spawn_eye":[0,1.6,0],"spawn_look_at":[0,1.6,-2],"goal":[0,0,-4],"goal_radius":1}"#).unwrap()
    }
    #[test]
    fn game_graph_key_branch_retry_and_legacy_course() -> Result<()> {
        let mut c = course();
        assert!(!serde_json::to_string(&c)?.contains("logic"));
        let exit = c.goal;
        let mut plain = Run::new(c.clone());
        plain.update_play(exit, false, false, 0.1, |_| true);
        assert_eq!(plain.phase, Phase::Complete);
        c.logic = Some(Graph::starter(&c));
        c.validate()?;
        let mut r = Run::new(c);
        let press = |r: &mut Run, p| r.update_play(p, true, false, 0.01, |_| true);
        press(&mut r, exit);
        assert!(r.objective().starts_with("Locked"));
        press(&mut r, Vec3::ZERO);
        assert!(r.interaction_prompt(Vec3::ZERO, |_| true).is_none());
        assert!(r.objective().starts_with("Key found"));
        press(&mut r, exit);
        assert_eq!(r.phase, Phase::Complete);
        r.restart();
        press(&mut r, exit);
        assert_eq!(r.phase, Phase::Playing);
        assert!(r.objective().starts_with("Locked"));
        Ok(())
    }
    #[test]
    fn game_graph_trace_is_bounded_and_never_persists() -> Result<()> {
        let mut c = course();
        c.logic = Some(Graph::starter(&c));
        let exit = c.goal;
        let mut r = Run::new(c);
        let press = |run: &mut Run, p| run.update_play(p, true, false, 0.05, |_| true);
        press(&mut r, exit);
        assert!(r.logic.trace().is_none());
        r.logic.enable_trace();
        for _ in 0..100 {
            press(&mut r, exit);
        }
        let log = r.logic.trace().unwrap();
        assert_eq!(log.len(), TRACE_LIMIT);
        assert_eq!(log[TRACE_LIMIT - 2].branch, Some(false));
        assert!(!r.logic.flag("HasKey"));
        press(&mut r, Vec3::ZERO);
        let key_time = r.logic.trace().unwrap().back().unwrap().at;
        press(&mut r, Vec3::ZERO);
        assert_eq!(r.logic.trace().unwrap().back().unwrap().at, key_time);
        assert!(r.logic.flag("HasKey"));
        press(&mut r, exit);
        let log = r.logic.trace().unwrap();
        assert_eq!(log[TRACE_LIMIT - 2].branch, Some(true));
        assert_eq!(log.back().unwrap().id, 7);
        r.restart();
        assert!(r.logic.trace().is_none() && !r.logic.flag("HasKey"));
        assert_eq!(r.logic.elapsed(), 0.);
        Ok(())
    }
    #[test]
    fn game_graph_checks_wires_before_replacing_and_rejects_invalid_nodes() {
        let mut g = Graph::starter(&course());
        let saved = g.clone();
        assert!(g.wire(3, 0, 3).is_err());
        assert!(g.wire(3, 0, 0).is_err());
        assert!(g.wire(0, 1, 4).is_err());
        assert_eq!(g, saved);
        for bad in [None, Some(600), Some(6)] {
            let mut broken = g.clone();
            broken.nodes[6].next[1] = bad;
            assert!(broken.validate().is_err());
        }
        g.remove(0);
        g.remove(0);
        assert!(g.validate().is_ok());
        assert_eq!(g.nodes[0].next[0], Some(1));
        g.nodes[1].pos[0] = f32::NAN;
        assert!(g.validate().is_err());
    }
    #[test]
    fn game_graph_entries_timers_score_and_failure_are_bounded() -> Result<()> {
        use Kind::*;
        let mut c = course();
        c.logic = Some(Graph {
            nodes: vec![
                Node {
                    pos: [0.; 2],
                    kind: Enter {
                        center: Vec3::ZERO,
                        radius: 1.,
                        once: false,
                    },
                    next: [Some(1), None],
                },
                Node {
                    pos: [0.; 2],
                    kind: Add { points: 10 },
                    next: [None, None],
                },
                Node {
                    pos: [0.; 2],
                    kind: Timer { seconds: 0.4 },
                    next: [Some(3), None],
                },
                Node {
                    pos: [0.; 2],
                    kind: AtLeast { points: 20 },
                    next: [Some(4), Some(5)],
                },
                Node {
                    pos: [0.; 2],
                    kind: Win,
                    next: [None, None],
                },
                Node {
                    pos: [0.; 2],
                    kind: Fail {
                        text: "Too late".into(),
                    },
                    next: [None, None],
                },
            ],
        });
        c.validate()?;
        let mut r = Run::new(c);
        let tick = |r: &mut Run, p| r.update_play(p, false, false, 1., |_| true);
        for _ in 0..4 {
            tick(&mut r, Vec3::ZERO);
        }
        assert_eq!(r.phase, Phase::Failed);
        assert_eq!(r.failure_text(), Some("Too late"));
        assert_eq!(r.logic.score, 10);
        r.restart();
        assert_eq!(r.logic.score, 0);
        for p in [Vec3::ZERO, Vec3::Z * 2., Vec3::ZERO, Vec3::ZERO] {
            tick(&mut r, p);
        }
        assert_eq!(r.phase, Phase::Complete);
        Ok(())
    }
}
