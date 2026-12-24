//! Deterministic, seekable timed and parameter-gated clip states. No playback-side mutable history.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Bound::{Excluded, Unbounded}};

pub(crate) const MAX_STATES: usize = 12;
pub(crate) const MIN_TIME: f32 = 0.02;
pub(crate) const MAX_TIME: f32 = 3600.;
pub(crate) const MAX_FADE: f32 = 60.;
pub(crate) const MAX_PARAMETER_KEYS: usize = 256;
pub(crate) const PARAMETER_LIMIT: f32 = 1000.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Comparison { AtLeast, Below }

impl Comparison {
    pub(crate) fn label(self) -> &'static str {
        match self { Self::AtLeast => "Parameter at least", Self::Below => "Parameter below" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Guard {
    pub comparison: Comparison,
    pub threshold: f32,
}

impl Guard {
    fn passes(self, value: f32) -> bool {
        match self.comparison { Comparison::AtLeast => value >= self.threshold, Comparison::Below => value < self.threshold }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StateMachine {
    pub entry: usize,
    pub states: Vec<State>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<u32, f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    pub name: String,
    pub clip: usize,
    pub repeat: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    // Keep the legacy single-edge field as the first priority on disk.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<Transition>,
}

impl State {
    pub(crate) fn transitions(&self) -> impl Iterator<Item = Transition> + '_ {
        self.transition.into_iter().chain(self.branches.iter().copied())
    }

    pub(crate) fn replace_transitions(&mut self, edges: impl IntoIterator<Item = Transition>) {
        let mut edges = edges.into_iter();
        self.transition = edges.next();
        self.branches = edges.collect();
    }

    fn first_exit(&self, mut time: impl FnMut(Transition) -> Option<f64>) -> Option<(Transition, f64)> {
        let mut best = None;
        for edge in self.transitions() {
            if let Some(at) = time(edge) {
                // Equal-time branches respect their explicit list order.
                if best.is_none_or(|(_, prior)| at < prior) {
                    best = Some((edge, at));
                }
            }
        }
        best
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transition {
    pub to: usize,
    pub after: f32,
    pub fade: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Guard>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StateTime {
    pub index: usize,
    pub seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PoseAt {
    pub current: StateTime,
    pub blend_from: Option<(StateTime, f32)>,
}

impl StateMachine {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(self.states.len() <= MAX_STATES, "Too many clip states");
        ensure!(
            if self.states.is_empty() { self.entry == 0 } else { self.entry < self.states.len() },
            "Invalid entry state"
        );
        ensure!(self.parameters.len() <= MAX_PARAMETER_KEYS && self.parameters.iter().all(|(&frame, &value)| {
            frame <= crate::sequence::MAX_LAST_FRAME && (-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&value)
        }), "Invalid state parameter keys");
        let mut names = std::collections::HashSet::new();
        for (index, state) in self.states.iter().enumerate() {
            ensure!(!state.name.is_empty() && state.name.trim() == state.name
                && state.name.chars().count() <= 48 && !state.name.chars().any(char::is_control),
                "State names must contain 1 to 48 visible characters");
            ensure!(names.insert(state.name.to_lowercase()), "State names must be unique");
            ensure!(state.branches.len() < MAX_STATES, "Too many transitions from one state");
            let mut destinations = [false; MAX_STATES];
            for edge in state.transitions() {
                ensure!(edge.to < self.states.len() && edge.to != index, "Invalid transition destination");
                ensure!(!std::mem::replace(&mut destinations[edge.to], true),
                    "Only one transition to each destination is supported");
                ensure!((MIN_TIME..=MAX_TIME).contains(&edge.after), "Invalid transition time");
                ensure!((0. ..=MAX_FADE).contains(&edge.fade), "Invalid fade duration");
                ensure!(edge.guard.is_none_or(|guard| (-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&guard.threshold)),
                    "Invalid transition threshold");
            }
        }
        Ok(())
    }

    pub(crate) fn parameter(&self, frame: u32) -> f32 {
        self.parameters.range(..=frame).next_back().map_or(0., |(_, &value)| value)
    }

    pub(crate) fn set_parameter(&mut self, frame: u32, value: f32) -> Result<()> {
        ensure!(frame <= crate::sequence::MAX_LAST_FRAME && (-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&value),
            "Invalid state parameter value or frame");
        ensure!(self.parameters.contains_key(&frame) || self.parameters.len() < MAX_PARAMETER_KEYS,
            "The state parameter track is full");
        self.parameters.insert(frame, value);
        Ok(())
    }

    pub(crate) fn push_state(&mut self, clip: usize) -> Option<usize> {
        if self.states.len() >= MAX_STATES { return None; }
        let name = (1..=MAX_STATES + 1).map(|i| format!("State {i}")).find(|name| {
            !self.states.iter().any(|state| state.name.eq_ignore_ascii_case(name))
        })?;
        let slot = self.states.len();
        self.states.push(State { name, clip, repeat: true, transition: None, branches: Vec::new() });
        Some(slot)
    }

    pub(crate) fn remove_state(&mut self, slot: usize) {
        if slot >= self.states.len() { return; }
        self.states.remove(slot);
        self.entry = if self.entry == slot { 0 } else { self.entry - usize::from(self.entry > slot) };
        for state in &mut self.states {
            let edges = state.transitions().filter(|edge| edge.to != slot).map(|edge| Transition {
                to: edge.to - usize::from(edge.to > slot), ..edge
            }).collect::<Vec<_>>();
            state.replace_transitions(edges);
        }
    }

    /// Evaluate from the saved timeline; a guard reads a held parameter value. If
    /// it is false at eligibility, the next key that satisfies it is the first exit.
    /// No hidden playback state or per-frame replay is used.
    pub(crate) fn at_frame(&self, frame: f64, fps: u32) -> Option<PoseAt> {
        let fps = f64::from(fps.max(1));
        if self.states.iter().all(|s| s.transitions().all(|t| t.guard.is_none())) {
            return self.at(frame / fps);
        }
        if !frame.is_finite() || frame < 0. || self.states.len() > MAX_STATES { return None; }
        let edge_time = |edge: Transition, entry: f64| -> Option<f64> {
            let time = entry + f64::from(edge.after) * fps;
            let exact = time.round();
            let time = if (exact - time).abs() < 1e-6 { exact } else { time };
            let Some(guard) = edge.guard else { return Some(time); };
            let key = time.floor() as u32;
            if guard.passes(self.parameter(key)) { return Some(time); }
            self.parameters.range((Excluded(key), Unbounded))
                .find(|(_, &value)| guard.passes(value)).map(|(&next, _)| f64::from(next))
        };
        let mut index = self.entry;
        let mut entry: f64 = 0.;
        let mut previous: Option<(usize, f64, f32)> = None;
        let mut visited = [None; MAX_STATES];
        let mut skipped = None;
        // Within any held-parameter interval, repeated state topology has a
        // fixed period. Skip entire cycles but never skip across a parameter key.
        let limit = (MAX_STATES * 3 + 1) * (self.parameters.len() + 1);
        for _ in 0..limit {
            let state = self.states.get(index)?;
            let key = entry.floor() as u32;
            let segment = self.parameters.range(..=key).next_back().map(|(&frame, _)| frame);
            if skipped != Some(segment) {
                if let Some((old_segment, old_entry)) = visited[index] {
                    if old_segment == segment {
                        let period: f64 = entry - old_entry;
                        if !(period > 0.) { return None; }
                        let boundary = self.parameters.range((Excluded(key), Unbounded)).next()
                            .map_or(f64::INFINITY, |(&key, _)| f64::from(key));
                        let cycles = ((frame.min(boundary) - entry) / period).floor();
                        let candidate = entry + cycles * period;
                        // An exact key instant belongs to the new parameter value.
                        entry = if candidate <= frame && candidate < boundary - 1e-9 { candidate }
                            else { entry + (cycles - 1.).max(0.) * period };
                        skipped = Some(segment);
                    }
                }
                visited[index] = Some((segment, entry));
            }
            let exit = state.first_exit(|edge| edge_time(edge, entry));
            if let Some((edge, time)) = exit.filter(|(_, time)| *time <= frame) {
                previous = Some((index, time - entry, edge.fade));
                index = edge.to;
                entry = time;
            } else {
                let local = frame - entry;
                let current = StateTime { index, seconds: (local / fps) as f32 };
                let blend_from = previous.and_then(|(slot, residence, fade)| {
                    let fade = f64::from(fade) * fps;
                    let duration = exit.map_or(fade, |(_, end)| fade.min(end - entry));
                    if local >= duration { return None; }
                    let t = (local / duration) as f32;
                    Some((StateTime { index: slot, seconds: ((residence + local) / fps) as f32 },
                        t * t * (3. - 2. * t)))
                });
                return Some(PoseAt { current, blend_from });
            }
        }
        None
    }

    /// A timed edge enters the next state at its start. During its fade the source
    /// keeps advancing while the destination plays from time zero. The fade is
    /// clamped to the destination's residence to prevent three active states.
    pub(crate) fn at(&self, seconds: f64) -> Option<PoseAt> {
        if !seconds.is_finite() || seconds < 0. || self.states.len() > MAX_STATES { return None; }
        let mut left = seconds;
        let mut visits = [None; MAX_STATES];
        let mut skipped = false;
        let mut slot = self.entry;
        let mut previous: Option<(usize, Transition)> = None;
        for _ in 0..MAX_STATES * 3 + 1 {
            let state = self.states.get(slot)?;
            if !skipped {
                if let Some(old) = visits[slot] {
                    let period = old - left;
                    if !(period > 0.) { return None; }
                    left = left.rem_euclid(period);
                    skipped = true;
                } else {
                    visits[slot] = Some(left);
                }
            }
            let step = state.first_exit(|edge| (MIN_TIME..=MAX_TIME).contains(&edge.after)
                .then_some(f64::from(edge.after))).map(|(edge, _)| edge);
            if let Some(edge) = step.filter(|edge| left >= f64::from(edge.after)) {
                left -= f64::from(edge.after);
                previous = Some((slot, edge));
                slot = edge.to;
            } else {
                let current = StateTime { index: slot, seconds: left as f32 };
                let blend_from = previous.and_then(|(index, edge)| {
                    let duration = f64::from(step.map_or(edge.fade, |next| edge.fade.min(next.after)));
                    if left >= duration { return None; }
                    let t = (left / duration) as f32;
                    Some((StateTime { index, seconds: edge.after + current.seconds }, t * t * (3. - 2. * t)))
                });
                return Some(PoseAt { current, blend_from });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_choose_earliest_frame_and_use_priority_only_for_ties() -> Result<()> {
        let mut machine = StateMachine::default();
        for clip in 0..3 { machine.push_state(clip); }
        let guarded = Transition {
            to: 1, after: 0.25, fade: 0.5,
            guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 1. }),
        };
        let fallback = Transition { to: 2, after: 0.75, fade: 0., guard: None };
        machine.states[0].replace_transitions([guarded, fallback]);
        machine.validate()?;
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 2);

        machine.set_parameter(18, 1.)?;
        assert_eq!(machine.at_frame(17.999, 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 1);
        let during = machine.at_frame(21.5, 24).unwrap();
        assert!(during.blend_from.is_some());
        assert_eq!(machine.at_frame(40., 24).unwrap().current.index, 1);
        assert_eq!(machine.at_frame(21.5, 24), Some(during));
        machine.states[0].replace_transitions([fallback, guarded]);
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 2);

        machine.set_parameter(16, 1.)?;
        assert_eq!(machine.at_frame(16., 24).unwrap().current.index, 1,
            "an earlier lower-priority exit still wins");
        let restored: StateMachine = serde_json::from_slice(&serde_json::to_vec(&machine)?)?;
        assert_eq!(restored, machine);
        machine.remove_state(2);
        assert_eq!(machine.states[0].transitions().collect::<Vec<_>>(), vec![guarded]);
        machine.states[0].branches.push(guarded);
        assert!(machine.validate().is_err(), "duplicate destination");
        Ok(())
    }

    #[test]
    fn timer_only_branches_choose_the_shortest_delay() -> Result<()> {
        let mut machine = StateMachine::default();
        for clip in 0..3 { machine.push_state(clip); }
        let late = Transition { to: 1, after: 2., fade: 0., guard: None };
        let early = Transition { to: 2, after: 0.5, fade: 0., guard: None };
        machine.states[0].replace_transitions([late, early]);
        machine.validate()?;
        assert_eq!(machine.at(0.499).unwrap().current.index, 0);
        assert_eq!(machine.at(0.5).unwrap().current.index, 2);
        Ok(())
    }

    #[test]
    fn keyed_conditions_wait_for_hold_keys_and_preserve_subframe_fades() -> Result<()> {
        let mut machine = StateMachine::default();
        machine.push_state(0);
        machine.push_state(1);
        let above = Some(Guard { comparison: Comparison::AtLeast, threshold: 0.5 });
        let below = Some(Guard { comparison: Comparison::Below, threshold: 0.5 });
        machine.states[0].transition = Some(Transition { to: 1, after: 0.5, fade: 0.5, guard: above });
        machine.states[1].transition = Some(Transition { to: 0, after: 0.25, fade: 0., guard: below });
        machine.set_parameter(36, 1.)?;
        machine.set_parameter(60, 0.)?;
        machine.validate()?;
        assert_eq!(machine.at_frame(35.999, 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(36., 24).unwrap(), PoseAt {
            current: StateTime { index: 1, seconds: 0. },
            blend_from: Some((StateTime { index: 0, seconds: 1.5 }, 0.)),
        });
        let during = machine.at_frame(42.5, 24).unwrap();
        let alpha = during.blend_from.unwrap().1;
        assert!(alpha > 0.5 && alpha < 0.6);
        assert_eq!(machine.at_frame(60., 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(42.5, 24), Some(during), "reverse seeks must not mutate state");
        assert_eq!(machine.parameter(59), 1.);
        assert_eq!(machine.parameter(60), 0.);
        assert!(machine.set_parameter(1, f32::NAN).is_err());

        let old: StateMachine = serde_json::from_str(r#"{"entry":0,"states":[{"name":"Idle","clip":0,"repeat":true,"transition":{"to":1,"after":2.0,"fade":1.0}},{"name":"Run","clip":1,"repeat":true}]}"#)?;
        old.validate()?;
        assert!(old.parameters.is_empty() && old.states[0].transition.unwrap().guard.is_none());
        assert_eq!(old.at_frame(48., 24), old.at(2.));
        Ok(())
    }

    #[test]
    fn a_long_cycle_cannot_skip_over_a_parameter_key() -> Result<()> {
        let mut machine = StateMachine::default();
        machine.push_state(0);
        machine.push_state(1);
        machine.states[0].transition = Some(Transition {
            to: 1, after: 1., fade: 0., guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 0. }),
        });
        machine.states[1].transition = Some(Transition { to: 0, after: 1., fade: 0., guard: None });
        machine.set_parameter(7224, -1.)?;
        machine.set_parameter(8001, 1.)?;
        assert_eq!(machine.at_frame(7223.5, 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(7224., 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(8000., 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(8001., 24).unwrap().current, StateTime { index: 1, seconds: 0. });
        assert_eq!(machine.at_frame(8049., 24).unwrap().current, StateTime { index: 1, seconds: 0. });
        assert_eq!(machine.at_frame(24., 24).unwrap().current.index, 1);
        Ok(())
    }

    #[test]
    fn transitions_keep_both_local_clocks_and_cycle_out_of_order() -> Result<()> {
        let mut m = StateMachine::default();
        for clip in 0..3 { assert_eq!(m.push_state(clip), Some(clip)); }
        m.states[0].transition = Some(Transition { to: 1, after: 2., fade: 1., guard: None });
        m.states[1].transition = Some(Transition { to: 2, after: 0.5, fade: 0., guard: None });
        m.states[2].transition = Some(Transition { to: 1, after: 0.5, fade: 0., guard: None });
        m.validate()?;
        assert_eq!(m.at(2.), Some(PoseAt {
            current: StateTime { index: 1, seconds: 0. },
            blend_from: Some((StateTime { index: 0, seconds: 2. }, 0.)),
        }));
        assert_eq!(m.at(2.25), Some(PoseAt {
            current: StateTime { index: 1, seconds: 0.25 },
            blend_from: Some((StateTime { index: 0, seconds: 2.25 }, 0.5)),
        }));
        assert_eq!(m.at(65000.25), Some(PoseAt {
            current: StateTime { index: 1, seconds: 0.25 }, blend_from: None,
        }));
        assert_eq!(m.at(0.).unwrap().current.index, 0);
        assert_eq!(m.at(2.5).unwrap().current.index, 2);
        assert_eq!(m.at(3.).unwrap().current.index, 1);

        m.entry = 2;
        m.remove_state(0);
        assert_eq!(m.entry, 1);
        assert_eq!(m.states[1].transition.unwrap().to, 0);
        m.remove_state(0);
        assert_eq!(m.entry, 0);
        assert!(m.states[0].transition.is_none());
        assert_eq!(m.at(43.).unwrap().current.seconds, 43.);
        m.states[0].transition = Some(Transition { to: 0, after: 0., fade: 0., guard: None });
        assert!(m.validate().is_err());
        Ok(())
    }
}
