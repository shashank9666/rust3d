//! Deterministic, seekable timed and parameter-gated clip states. No playback-side mutable history.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Bound::{Excluded, Unbounded}};

pub(crate) const MAX_STATES: usize = 12;
pub(crate) const MIN_TIME: f32 = 0.02;
pub(crate) const MAX_TIME: f32 = 3600.;
pub(crate) const MAX_FADE: f32 = 60.;
pub(crate) const MAX_PARAMETER_KEYS: usize = 256;
pub(crate) const MAX_NAMED_INPUTS: u8 = 7;
pub(crate) const DEFAULT_INPUT_NAME: &str = "Default";

fn default_input(id: &u8) -> bool { *id == 0 }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NamedInput {
    pub name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<u32, f32>,
}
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
    #[serde(default, skip_serializing_if = "default_input")]
    pub input: u8,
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
    // Input 0 preserves the legacy track and guards on older scenes.
    pub parameters: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<u8, NamedInput>,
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

pub(crate) const MAX_EXTRA_GUARDS: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MatchMode {
    #[default]
    All,
    Any,
}

impl MatchMode {
    fn is_all(&self) -> bool { *self == Self::All }

    pub(crate) fn label(self) -> &'static str {
        match self { Self::All => "All conditions (AND)", Self::Any => "Any condition (OR)" }
    }
}

fn no_extra_guards(guards: &[Option<Guard>; MAX_EXTRA_GUARDS]) -> bool {
    guards.iter().all(Option::is_none)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transition {
    pub to: usize,
    pub after: f32,
    pub fade: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Guard>,
    #[serde(default, skip_serializing_if = "no_extra_guards")]
    pub extra_guards: [Option<Guard>; MAX_EXTRA_GUARDS],
    #[serde(default, skip_serializing_if = "MatchMode::is_all")]
    pub match_mode: MatchMode,
}

impl Transition {
    fn guards(self) -> impl Iterator<Item = Guard> {
        self.guard.into_iter().chain(self.extra_guards.into_iter().flatten())
    }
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
        let valid_keys = |keys: &BTreeMap<u32, f32>| {
            keys.len() <= MAX_PARAMETER_KEYS && keys.iter().all(|(&frame, &value)| {
                frame <= crate::sequence::MAX_LAST_FRAME && (-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&value)
            })
        };
        ensure!(valid_keys(&self.parameters), "Invalid default input keys");
        ensure!(self.inputs.len() <= usize::from(MAX_NAMED_INPUTS), "Too many named inputs");
        for (&input, track) in &self.inputs {
            ensure!((1..=MAX_NAMED_INPUTS).contains(&input) && self.valid_input_name(input, &track.name),
                "Invalid or duplicate animation input name");
            ensure!(valid_keys(&track.keys), "Invalid named input keys");
        }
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
                ensure!(edge.guard.is_some() || no_extra_guards(&edge.extra_guards),
                    "A transition with added conditions needs a first condition");
                ensure!(edge.guards().all(|guard| self.input_keys(guard.input).is_some()
                    && (-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&guard.threshold)),
                    "Invalid transition input or threshold");
            }
        }
        Ok(())
    }

    pub(crate) fn input_keys(&self, input: u8) -> Option<&BTreeMap<u32, f32>> {
        if input == 0 { Some(&self.parameters) } else { self.inputs.get(&input).map(|item| &item.keys) }
    }

    pub(crate) fn input_keys_mut(&mut self, input: u8) -> Option<&mut BTreeMap<u32, f32>> {
        if input == 0 { Some(&mut self.parameters) } else { self.inputs.get_mut(&input).map(|item| &mut item.keys) }
    }

    pub(crate) fn input_value(&self, input: u8, frame: u32) -> f32 {
        self.input_keys(input).and_then(|keys| keys.range(..=frame).next_back()).map_or(0., |(_, &value)| value)
    }

    pub(crate) fn set_input_key(&mut self, input: u8, frame: u32, value: f32) -> Result<()> {
        ensure!(frame <= crate::sequence::MAX_LAST_FRAME && (-PARAMETER_LIMIT..=PARAMETER_LIMIT).contains(&value),
            "Invalid input value or frame");
        let Some(keys) = self.input_keys_mut(input) else { anyhow::bail!("Input no longer exists"); };
        ensure!(keys.contains_key(&frame) || keys.len() < MAX_PARAMETER_KEYS, "This input track is full");
        keys.insert(frame, value);
        Ok(())
    }

    pub(crate) fn valid_input_name(&self, input: u8, name: &str) -> bool {
        let folded = name.to_lowercase();
        !name.is_empty() && name.trim() == name && name.chars().count() <= 32
            && !name.chars().any(char::is_control) && folded != DEFAULT_INPUT_NAME.to_lowercase()
            && !self.inputs.iter().any(|(&id, track)| id != input && track.name.to_lowercase() == folded)
    }

    pub(crate) fn add_input(&mut self) -> Option<u8> {
        let slot = (1..=MAX_NAMED_INPUTS).find(|id| !self.inputs.contains_key(id))?;
        let name = (1..=MAX_NAMED_INPUTS).map(|number| format!("Input {number}"))
            .find(|name| self.valid_input_name(slot, name))?;
        self.inputs.insert(slot, NamedInput { name, keys: BTreeMap::new() });
        Some(slot)
    }

    pub(crate) fn input_in_use(&self, input: u8) -> bool {
        self.states.iter().flat_map(State::transitions)
            .any(|edge| edge.guards().any(|guard| guard.input == input))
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

    /// First instant at or after the minimum time when the whole rule is true.
    /// A held value changes only at a key, so examine the union of key times.
    fn eligible_at(&self, edge: Transition, time: f64) -> Option<f64> {
        let Some(first) = edge.guard else { return Some(time); };
        let mut key = time.floor() as u32;
        if no_extra_guards(&edge.extra_guards) {
            let keys = self.input_keys(first.input)?;
            if first.passes(self.input_value(first.input, key)) { return Some(time); }
            return keys.range((Excluded(key), Unbounded))
                .find(|(_, &value)| first.passes(value)).map(|(&at, _)| f64::from(at));
        }
        let matches = |key| match edge.match_mode {
            MatchMode::All => edge.guards().all(|rule| rule.passes(self.input_value(rule.input, key))),
            MatchMode::Any => edge.guards().any(|rule| rule.passes(self.input_value(rule.input, key))),
        };
        if matches(key) { return Some(time); }
        loop {
            key = edge.guards().filter_map(|rule| {
                self.input_keys(rule.input)?.range((Excluded(key), Unbounded))
                    .next().map(|(&at, _)| at)
            }).min()?;
            // At shared key times every track has already changed. Evaluate the
            // complete rule once, not each condition as its key is encountered.
            if matches(key) { return Some(f64::from(key)); }
        }
    }

    /// Evaluate from saved timeline inputs, without hidden playback state or per-frame replay.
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
            self.eligible_at(edge, time)
        };
        let mut index = self.entry;
        let mut entry: f64 = 0.;
        let mut previous: Option<(usize, f64, f32)> = None;
        let mut visited = [None; MAX_STATES];
        let mut skipped = None;
        // Within any held-parameter interval, repeated state topology has a
        // fixed period. Skip entire cycles but never skip across a parameter key.
        // Guard selection can change at a key on any referenced track. Use
        // the union of their key times for cycle boundaries without allocating.
        let tracks: [Option<&BTreeMap<u32, f32>>; MAX_NAMED_INPUTS as usize + 1] =
            std::array::from_fn(|slot| self.input_keys(slot as u8).filter(|_| self.input_in_use(slot as u8)));
        let limit = (MAX_STATES * 3 + 1) * (tracks.iter().flatten().map(|keys| keys.len()).sum::<usize>() + 1);
        for _ in 0..limit {
            let state = self.states.get(index)?;
            let key = entry.floor() as u32;
            let segment = tracks.iter().flatten()
                .filter_map(|keys| keys.range(..=key).next_back().map(|(&at, _)| at)).max();
            if skipped != Some(segment) {
                if let Some((old_segment, old_entry)) = visited[index] {
                    if old_segment == segment {
                        let period: f64 = entry - old_entry;
                        if !(period > 0.) { return None; }
                        let boundary = tracks.iter().flatten()
                            .filter_map(|keys| keys.range((Excluded(key), Unbounded)).next().map(|(&at, _)| at))
                            .min().map_or(f64::INFINITY, f64::from);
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
            guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 1., input: 0 }),
            ..Transition::default()
        };
        let fallback = Transition { to: 2, after: 0.75, fade: 0., guard: None, ..Transition::default() };
        machine.states[0].replace_transitions([guarded, fallback]);
        machine.validate()?;
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 2);

        machine.set_input_key(0, 18, 1.)?;
        assert_eq!(machine.at_frame(17.999, 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 1);
        let during = machine.at_frame(21.5, 24).unwrap();
        assert!(during.blend_from.is_some());
        assert_eq!(machine.at_frame(40., 24).unwrap().current.index, 1);
        assert_eq!(machine.at_frame(21.5, 24), Some(during));
        machine.states[0].replace_transitions([fallback, guarded]);
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 2);

        machine.set_input_key(0, 16, 1.)?;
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
    fn named_inputs_are_independent_stable_and_backward_compatible() -> Result<()> {
        let mut m: StateMachine = serde_json::from_str(r#"{
            "entry":0,"parameters":{"24":1.0},"states":[
                {"name":"Idle","clip":0,"repeat":true,"transition":{"to":1,"after":0.25,"fade":0.2,
                    "guard":{"comparison":"at_least","threshold":0.5}}},
                {"name":"Walk","clip":1,"repeat":true},{"name":"Gesture","clip":2,"repeat":false}
            ]
        }"#)?;
        assert!(m.inputs.is_empty());
        m.validate()?;
        assert_eq!(m.at_frame(24., 24).unwrap().current.index, 1);
        let speed = m.add_input().unwrap();
        let cue = m.add_input().unwrap();
        m.inputs.get_mut(&speed).unwrap().name = "Speed".into();
        m.inputs.get_mut(&cue).unwrap().name = "Gesture cue".into();
        assert!(!m.valid_input_name(cue, "sPeEd"));
        assert!(!m.valid_input_name(cue, DEFAULT_INPUT_NAME));
        assert!(!m.valid_input_name(cue, "Bad\nname"));
        assert!(!m.valid_input_name(cue, " Speed"));
        m.states[0].transition.as_mut().unwrap().guard.as_mut().unwrap().input = speed;
        m.states[0].branches.push(Transition { to: 2, after: 0.25, fade: 0.2,
            guard: Some(Guard { input: cue, comparison: Comparison::AtLeast, threshold: 0.5 }),
            ..Transition::default()
        });
        m.set_input_key(speed, 48, 3.)?;
        m.set_input_key(cue, 36, 1.)?;
        assert_eq!(m.at_frame(24., 24).unwrap().current.index, 0);
        assert_eq!(m.at_frame(35.999, 24).unwrap().current.index, 0);
        assert_eq!(m.at_frame(36., 24).unwrap().current.index, 2);
        m.input_keys_mut(cue).unwrap().remove(&36);
        assert_eq!(m.at_frame(47.999, 24).unwrap().current.index, 0);
        assert_eq!(m.at_frame(48., 24).unwrap().current.index, 1);
        let during = m.at_frame(49.5, 24);
        m.inputs.get_mut(&speed).unwrap().name = "Travel speed".into();
        m.validate()?;
        let reopened: StateMachine = serde_json::from_slice(&serde_json::to_vec(&m)?)?;
        assert_eq!(reopened.at_frame(49.5, 24), during);
        assert_eq!(reopened.input_value(speed, 48), 3.);
        assert_eq!(reopened.input_value(cue, 48), 0.);
        assert!(m.input_in_use(cue));
        m.inputs.remove(&cue);
        assert!(m.validate().is_err(), "dangling transition input must be rejected");
        Ok(())
    }

    #[test]
    fn combined_conditions_use_held_values_at_the_same_instant() -> Result<()> {
        let mut machine = StateMachine::default();
        for clip in 0..3 { machine.push_state(clip); }
        let cue = machine.add_input().unwrap();
        let guarded = Transition {
            to: 1, after: 0.25, fade: 0.25,
            guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 2., input: 0 }),
            extra_guards: [Some(Guard { comparison: Comparison::AtLeast, threshold: 1., input: cue }), None, None],
            ..Transition::default()
        };
        let fallback = Transition { to: 2, after: 1., ..Transition::default() };
        machine.states[0].replace_transitions([guarded, fallback]);
        machine.set_input_key(0, 5, 2.)?; // Speed passes before the minimum time.
        machine.set_input_key(0, 12, 0.)?;
        machine.set_input_key(cue, 12, 1.)?; // Cue rises as speed falls: no overlap.
        machine.set_input_key(0, 18, 3.)?;
        machine.validate()?;
        assert_eq!(machine.at_frame(6., 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(12., 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(17.999, 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(18., 24).unwrap().current.index, 1);
        let fade = machine.at_frame(20.5, 24).unwrap();
        assert!(fade.blend_from.is_some());
        assert_eq!(machine.at_frame(25., 24).unwrap().current.index, 1);
        assert_eq!(machine.at_frame(20.5, 24), Some(fade));
        assert!(machine.input_in_use(cue), "protect tracks referenced only by secondary rules");

        let mut reopened: StateMachine = serde_json::from_slice(&serde_json::to_vec(&machine)?)?;
        reopened.validate()?;
        assert_eq!(reopened, machine);
        reopened.parameters.remove(&18);
        assert_eq!(reopened.at_frame(24., 24).unwrap().current.index, 2);
        reopened.states[0].transition.as_mut().unwrap().match_mode = MatchMode::Any;
        assert_eq!(reopened.at_frame(5.999, 24).unwrap().current.index, 0);
        assert_eq!(reopened.at_frame(6., 24).unwrap().current.index, 1);
        reopened.parameters.clear();
        assert_eq!(reopened.at_frame(11.999, 24).unwrap().current.index, 0);
        assert_eq!(reopened.at_frame(12., 24).unwrap().current.index, 1);
        reopened.inputs.remove(&cue);
        assert!(reopened.validate().is_err(), "secondary guard references must be validated");
        Ok(())
    }

    #[test]
    fn combined_rules_keep_cycle_seek_from_skipping_secondary_input_keys() -> Result<()> {
        let mut machine = StateMachine::default();
        machine.push_state(0);
        machine.push_state(1);
        let cue = machine.add_input().unwrap();
        machine.states[0].transition = Some(Transition {
            to: 1, after: 1., fade: 0.,
            guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 0., input: 0 }),
            extra_guards: [Some(Guard { comparison: Comparison::AtLeast, threshold: 0., input: cue }), None, None],
            ..Transition::default()
        });
        machine.states[1].transition = Some(Transition { to: 0, after: 1., ..Transition::default() });
        machine.set_input_key(cue, 7224, -1.)?;
        machine.set_input_key(cue, 8001, 1.)?;
        machine.validate()?;
        assert_eq!(machine.at_frame(8000., 24).unwrap().current.index, 0);
        assert_eq!(machine.at_frame(8001., 24).unwrap().current.seconds, 0.);
        assert_eq!(machine.at_frame(8001., 24).unwrap().current.index, 1);
        assert_eq!(machine.at_frame(24., 24).unwrap().current.index, 1);
        Ok(())
    }

    #[test]
    fn timer_only_branches_choose_the_shortest_delay() -> Result<()> {
        let mut machine = StateMachine::default();
        for clip in 0..3 { machine.push_state(clip); }
        let late = Transition { to: 1, after: 2., fade: 0., guard: None, ..Transition::default() };
        let early = Transition { to: 2, after: 0.5, fade: 0., guard: None, ..Transition::default() };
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
        let above = Some(Guard { comparison: Comparison::AtLeast, threshold: 0.5, input: 0 });
        let below = Some(Guard { comparison: Comparison::Below, threshold: 0.5, input: 0 });
        machine.states[0].transition = Some(Transition { to: 1, after: 0.5, fade: 0.5, guard: above, ..Transition::default() });
        machine.states[1].transition = Some(Transition { to: 0, after: 0.25, fade: 0., guard: below, ..Transition::default() });
        machine.set_input_key(0, 36, 1.)?;
        machine.set_input_key(0, 60, 0.)?;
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
        assert_eq!(machine.input_value(0, 59), 1.);
        assert_eq!(machine.input_value(0, 60), 0.);
        assert!(machine.set_input_key(0, 1, f32::NAN).is_err());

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
            to: 1, after: 1., fade: 0., guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 0., input: 0 }),
            ..Transition::default()
        });
        machine.states[1].transition = Some(Transition { to: 0, after: 1., fade: 0., guard: None, ..Transition::default() });
        let input = machine.add_input().unwrap();
        machine.states[0].transition.as_mut().unwrap().guard.as_mut().unwrap().input = input;
        machine.set_input_key(input, 7224, -1.)?;
        machine.set_input_key(input, 8001, 1.)?;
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
        m.states[0].transition = Some(Transition { to: 1, after: 2., fade: 1., guard: None, ..Transition::default() });
        m.states[1].transition = Some(Transition { to: 2, after: 0.5, fade: 0., guard: None, ..Transition::default() });
        m.states[2].transition = Some(Transition { to: 1, after: 0.5, fade: 0., guard: None, ..Transition::default() });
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
        m.states[0].transition = Some(Transition { to: 0, after: 0., fade: 0., guard: None, ..Transition::default() });
        assert!(m.validate().is_err());
        Ok(())
    }
}
