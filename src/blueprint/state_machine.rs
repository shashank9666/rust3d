//! Deterministic, seekable timed clip states. No playback-side mutable history.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_STATES: usize = 12;
pub(crate) const MIN_TIME: f32 = 0.02;
pub(crate) const MAX_TIME: f32 = 3600.;
pub(crate) const MAX_FADE: f32 = 60.;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StateMachine {
    pub entry: usize,
    pub states: Vec<State>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    pub name: String,
    pub clip: usize,
    pub repeat: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transition {
    pub to: usize,
    pub after: f32,
    pub fade: f32,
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
        let mut names = std::collections::HashSet::new();
        for (index, state) in self.states.iter().enumerate() {
            ensure!(!state.name.is_empty() && state.name.trim() == state.name
                && state.name.chars().count() <= 48 && !state.name.chars().any(char::is_control),
                "State names must contain 1 to 48 visible characters");
            ensure!(names.insert(state.name.to_lowercase()), "State names must be unique");
            if let Some(edge) = state.transition {
                ensure!(edge.to < self.states.len() && edge.to != index, "Invalid transition destination");
                ensure!((MIN_TIME..=MAX_TIME).contains(&edge.after), "Invalid transition time");
                ensure!((0. ..=MAX_FADE).contains(&edge.fade), "Invalid fade duration");
            }
        }
        Ok(())
    }

    pub(crate) fn push_state(&mut self, clip: usize) -> Option<usize> {
        if self.states.len() >= MAX_STATES { return None; }
        let name = (1..=MAX_STATES + 1).map(|i| format!("State {i}")).find(|name| {
            !self.states.iter().any(|state| state.name.eq_ignore_ascii_case(name))
        })?;
        let slot = self.states.len();
        self.states.push(State { name, clip, repeat: true, transition: None });
        Some(slot)
    }

    pub(crate) fn remove_state(&mut self, slot: usize) {
        if slot >= self.states.len() { return; }
        self.states.remove(slot);
        self.entry = if self.entry == slot { 0 } else { self.entry - usize::from(self.entry > slot) };
        for state in &mut self.states {
            state.transition = state.transition.filter(|edge| edge.to != slot).map(|edge| Transition {
                to: edge.to - usize::from(edge.to > slot), ..edge
            });
        }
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
            let step = state.transition.filter(|edge| (MIN_TIME..=MAX_TIME).contains(&edge.after));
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
    fn transitions_keep_both_local_clocks_and_cycle_out_of_order() -> Result<()> {
        let mut m = StateMachine::default();
        for clip in 0..3 { assert_eq!(m.push_state(clip), Some(clip)); }
        m.states[0].transition = Some(Transition { to: 1, after: 2., fade: 1. });
        m.states[1].transition = Some(Transition { to: 2, after: 0.5, fade: 0. });
        m.states[2].transition = Some(Transition { to: 1, after: 0.5, fade: 0. });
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
        m.states[0].transition = Some(Transition { to: 0, after: 0., fade: 0. });
        assert!(m.validate().is_err());
        Ok(())
    }
}
