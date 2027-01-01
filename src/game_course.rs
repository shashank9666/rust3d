//! Optional, project-owned objectives and playable camera sequences.
use anyhow::{ensure, Context, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{io::{Read, Write}, path::Path};

use crate::viewport::OrbitCamera;

#[path = "game_logic.rs"]
pub(crate) mod logic;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shot {
    pub eye_from: Vec3,
    pub eye_to: Vec3,
    pub look_at: Vec3,
    pub seconds: f32,
    /// Vertical degrees, start and end. Old shots use the player's lens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fov_deg: Option<[f32; 2]>,
}

/// Ease optical magnification (focal length for a fixed sensor), not degrees.
/// Keep exact endpoints for holds, cuts and the first frame under player control.
fn lens_at([start, end]: [f32; 2], weight: f32) -> f32 {
    if start == end || weight <= 0. { return start; }
    if weight >= 1. { return end; }
    let scale = |deg: f32| (deg.to_radians() * 0.5).tan().recip();
    let zoom = scale(start) * (1. - weight) + scale(end) * weight;
    (2. * zoom.recip().atan()).to_degrees().clamp(5., 170.)
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Shot {
    pub(crate) fn valid(&self) -> bool {
        // Keep the fixed aim point outside the complete camera move segment.
        let path = self.eye_to - self.eye_from;
        let along = if path.length_squared() > 0. {
            ((self.look_at - self.eye_from).dot(path) / path.length_squared()).clamp(0., 1.)
        } else { 0. };
        (0.1..=15.).contains(&self.seconds)
            && self.fov_deg.is_none_or(|pair| pair.iter().all(|v| (5. ..=170.).contains(v)))
            && [self.eye_from, self.eye_to, self.look_at].into_iter().all(valid_point)
            && (self.eye_from + path * along).distance(self.look_at) > 0.1
    }

    /// Match image scale at the aim plane. For a straight dolly the
    /// interpolated focal scale and subject distance share the same easing.
    pub(crate) fn matching_end_fov(&self) -> Option<f32> {
        let [start, _] = self.fov_deg?;
        if !self.valid() { return None; }
        let from = self.eye_from.distance(self.look_at);
        let to = self.eye_to.distance(self.look_at);
        if (from - to).abs() < 1e-5 { return None; }
        let half_angle = (0.5 * start.to_radians()).tan() * from / to;
        let end = (2. * half_angle.atan()).to_degrees();
        (5. ..=170.).contains(&end).then_some(end)
    }

    fn sample(&self, seconds: f32, player_fov: f32) -> (OrbitCamera, f32) {
        let w = ease(seconds / self.seconds);
        let eye = self.eye_from.lerp(self.eye_to, w);
        let fov = self.fov_deg.map_or(player_fov, |pair| lens_at(pair, w));
        (look_at(eye, self.look_at), fov)
    }
}

/// Optional ordered interactables. The countdown starts after step zero;
/// the goal is deliberately a separate final interaction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Challenge {
    pub seconds: f32,
    pub steps: Vec<Interaction>,
    pub exit_prompt: String,
    /// Optional eye-level aim point above each foot-position zone, in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_height: Option<f32>,
    pub failed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_motion: Option<SuccessMotion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<Noise>,
}

/// An authored mesh translated in world space during the success shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SuccessMotion {
    pub actor: String,
    pub offset: Vec3,
    pub seconds: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Noise {
    /// Seconds of sustained running that trigger the listener.
    pub exposure_seconds: f32,
    /// Fraction of the exposure meter recovered per quiet second.
    pub recovery_per_second: f32,
    pub failure: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Interaction {
    pub center: Vec3,
    pub radius: f32,
    pub objective: String,
    pub prompt: String,
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= 96 && !text.chars().any(char::is_control)
}

impl Challenge {
    fn valid(&self) -> bool {
        (2. ..=900.).contains(&self.seconds)
            && (2..=16).contains(&self.steps.len())
            && self.focus_height.is_none_or(|h| (0.1..=3.).contains(&h))
            && valid_text(&self.exit_prompt) && valid_text(&self.failed)
            && self.success_motion.as_ref().is_none_or(|motion| valid_text(&motion.actor)
                && motion.offset.is_finite() && motion.offset.length() <= 20.
                && (0.1..=15.).contains(&motion.seconds))
            && self.noise.as_ref().is_none_or(|n| (0.3..=20.).contains(&n.exposure_seconds)
                && (0.05..=4.).contains(&n.recovery_per_second) && valid_text(&n.failure))
            && self.steps.iter().all(|step| valid_point(step.center)
                && (0.2..=3.).contains(&step.radius)
                && valid_text(&step.objective) && valid_text(&step.prompt))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Movement {
    pub walk_mps: f32,
    pub sprint_mps: f32,
}

impl Movement {
    fn valid(self) -> bool { crate::gameplay::valid_pace(self.walk_mps, self.sprint_mps) }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Course {
    pub title: String,
    pub objective: String,
    pub success: String,
    pub spawn_eye: Vec3,
    pub spawn_look_at: Vec3,
    pub goal: Vec3,
    pub goal_radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<Challenge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logic: Option<logic::Graph>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement: Option<Movement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footstep_gain: Option<f32>,
    #[serde(default)]
    pub intro: Vec<Shot>,
    /// Additional time after the last intro shot. Absent preserves legacy cuts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_blend_seconds: Option<f32>,
    /// Optional world-space quadratic control point for the handoff only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_blend_control: Option<Vec3>,
    #[serde(default)]
    pub outro: Vec<Shot>,
}

fn valid_point(point: Vec3) -> bool {
    point.is_finite() && point.abs().max_element() <= 100_000.
}

fn look_at(eye: Vec3, target: Vec3) -> OrbitCamera {
    let delta = eye - target;
    let back = delta.normalize();
    OrbitCamera { target, distance: delta.length(), yaw: back.x.atan2(back.z),
        pitch: back.y.clamp(-1., 1.).asin(), roll: 0. }
}

impl Course {
    pub(crate) const FILE: &'static str = "play-course.json";
    const MAX_BYTES: u64 = 32 * 1024;

    pub(crate) fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join(Self::FILE);
        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("Inspect {}", path.display())),
        };
        ensure!(metadata.is_file(), "Play course must be a regular project file");
        ensure!(metadata.len() <= Self::MAX_BYTES, "Play course exceeds 32 KB");
        let file = std::fs::File::open(&path).with_context(|| format!("Open {}", path.display()))?;
        let mut bytes = Vec::new();
        file.take(Self::MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= Self::MAX_BYTES as usize, "Play course exceeds 32 KB");
        let course: Self = serde_json::from_slice(&bytes).context("Invalid play-course.json")?;
        course.validate()?;
        Ok(Some(course))
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(valid_text(&self.title) && valid_text(&self.objective) && valid_text(&self.success),
            "Mission title, exit objective and success text need 1–96 printable characters");
        ensure!([self.spawn_eye, self.spawn_look_at].into_iter().all(valid_point)
            && self.spawn_eye.distance(self.spawn_look_at) > 0.1,
            "Spawn and aim must be valid points at least 10 cm apart");
        ensure!(valid_point(self.goal) && (0.1..=30.).contains(&self.goal_radius),
            "Exit center or radius is invalid; choose a radius between 0.1 and 30 m");
        ensure!([&self.intro, &self.outro].into_iter().all(|shots|
            shots.len() <= 8 && shots.iter().all(Shot::valid)), "Play course has invalid camera shots");
        ensure!(self.intro_blend_seconds.is_none_or(|s| !self.intro.is_empty() && (0.1..=5.).contains(&s)),
            "Blending to the player needs an intro shot and a duration of 0.1–5 seconds");
        ensure!(self.intro_blend_control.is_none_or(|p| self.intro_blend_seconds.is_some() && valid_point(p)),
            "A curved camera path needs a valid control point and an enabled intro blend");
        ensure!(self.challenge.as_ref().is_none_or(|c| c.valid() && self.goal_radius <= 3.),
            "Timed missions need valid text, 2–16 steps, a valid countdown, and an exit radius of at most 3 m");
        if let Some(graph) = &self.logic {
            ensure!(self.challenge.is_none(), "Choose either Game Logic or timed ordered interactions");
            graph.validate()?;
        }
        ensure!(self.movement.is_none_or(Movement::valid), "Play course has an invalid walk or sprint pace");
        ensure!(self.footstep_gain.is_none_or(|gain| (0. ..=1.).contains(&gain)),
            "Play course footstep gain must be between 0 and 1");
        Ok(())
    }

    /// Save only a validated Main course, with the editor's original snapshot
    /// as the guard against blindly overwriting a newer independent edit.
    pub(crate) fn save_if_current(&self, root: &Path, expected: Option<&Self>) -> Result<()> {
        self.validate()?;
        let manifest = root.join(crate::project::Project::MANIFEST);
        ensure!(manifest.symlink_metadata().is_ok_and(|m| m.is_file()),
            "Save the Main project before saving its mission");
        let mut bytes = serde_json::to_vec_pretty(self).context("Encode mission")?;
        bytes.push(b'\n');
        ensure!(bytes.len() <= Self::MAX_BYTES as usize, "Play course exceeds 32 KB");
        let mut staged = tempfile::NamedTempFile::new_in(root).context("Stage the new mission")?;
        staged.write_all(&bytes).context("Write staged mission")?;
        staged.as_file().sync_all().context("Flush staged mission")?;
        let current = Self::load(root).context("Cannot save over an unreadable mission")?;
        ensure!(current.as_ref() == expected,
            "This mission changed since it was opened. Cancel and reopen before saving");
        let dest = root.join(Self::FILE);
        if expected.is_some() {
            staged.persist(&dest).context("Replace the saved mission")?;
        } else {
            staged.persist_noclobber(&dest).context("Publish the new mission without overwriting")?;
        }
        Ok(())
    }

    pub(crate) fn spawn(&self) -> OrbitCamera {
        look_at(self.spawn_eye, self.spawn_look_at)
    }
}

pub(crate) struct Run {
    pub course: Course,
    pub phase: Phase,
    pub logic: logic::State,
    pub(crate) blend_blocked: bool,
    // Accumulate at full precision so frame-aligned handoffs do not slip a tick.
    time: f64,
    completed_steps: usize,
    time_left: Option<f32>,
    noise_level: f32,
    heard: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase { Intro, Playing, Outro, Complete, Failed }

// The renderer follows the exact chords checked at load time. Evaluating
// an unswept curve between those points could clip an inside corner.
const HANDOFF_SEGMENTS: usize = 32;

fn handoff_point(from: Vec3, control: Vec3, to: Vec3, index: usize) -> Vec3 {
    let t = index as f32 / HANDOFF_SEGMENTS as f32;
    from.lerp(control, t).lerp(control.lerp(to, t), t)
}

fn handoff_eye(from: Vec3, control: Option<Vec3>, to: Vec3, t: f32) -> Vec3 {
    let Some(control) = control else { return from.lerp(to, t); };
    let step = t * HANDOFF_SEGMENTS as f32;
    let i = (step as usize).min(HANDOFF_SEGMENTS - 1);
    handoff_point(from, control, to, i).lerp(
        handoff_point(from, control, to, i + 1), step - i as f32)
}

impl Run {
    pub(crate) fn for_player(course: Course, player: &crate::gameplay::PlaySession) -> Self {
        let mut run = Self::new(course);
        if run.course.intro_blend_seconds.is_some() {
            if let Some(last) = run.course.intro.last() {
                let from = look_at(last.eye_to, last.look_at).eye();
                let to = player.camera().eye();
                run.blend_blocked = match run.course.intro_blend_control {
                    None => !player.camera_segment_clear(from, to),
                    Some(control) => (0..HANDOFF_SEGMENTS).any(|i| {
                        !player.camera_segment_clear(
                            handoff_point(from, control, to, i),
                            handoff_point(from, control, to, i + 1))
                    }),
                };
            }
        }
        run
    }

    pub(crate) fn new(course: Course) -> Self {
        let phase = if course.intro.is_empty() { Phase::Playing } else { Phase::Intro };
        Self { course, phase, blend_blocked: false, logic: Default::default(), time: 0., completed_steps: 0, time_left: None, noise_level: 0., heard: false }
    }

    pub(crate) fn update_shot(&mut self, dt: f32, skip: bool) {
        let (shots, next) = match self.phase {
            Phase::Intro => (&self.course.intro, Phase::Playing),
            Phase::Outro => (&self.course.outro, Phase::Complete),
            _ => return,
        };
        self.time += f64::from(crate::gameplay::simulation_dt(dt));
        let blend = if self.phase == Phase::Intro { self.course.intro_blend_seconds.unwrap_or(0.) } else { 0. };
        let duration = shots.iter().map(|shot| f64::from(shot.seconds)).sum::<f64>() + f64::from(blend);
        if skip || self.time + 1e-6 >= duration {
            self.time = duration;
            self.phase = next;
        }
    }

    fn finish(&mut self) {
        self.time = 0.;
        self.phase = if self.course.outro.is_empty() { Phase::Complete } else { Phase::Outro };
    }

    pub(crate) fn objective(&self) -> &str {
        if let Some(text) = &self.logic.objective { return text; }
        self.course.challenge.as_ref()
            .and_then(|c| c.steps.get(self.completed_steps)).map_or(&self.course.objective, |s| &s.objective)
    }

    pub(crate) fn running_threshold(&self) -> f32 {
        self.course.movement.map_or(4.9, |pace|
            pace.walk_mps + ((pace.sprint_mps - pace.walk_mps) * 0.15).max(0.05))
    }

    pub(crate) fn remaining(&self) -> Option<f32> {
        self.time_left
    }

    /// The prompt and activation use the same range and visibility predicate.
    /// Legacy courses do not request a focus ray.
    pub(crate) fn interaction_prompt(&self, feet: Vec3, can_focus: impl FnOnce(Vec3) -> bool) -> Option<&str> {
        if self.phase != Phase::Playing { return None; }
        if let Some(graph) = &self.course.logic {
            return self.logic.interaction(graph, feet).map(|(_, prompt)| prompt);
        }
        let challenge = self.course.challenge.as_ref()?;
        let (center, radius, prompt) = if let Some(step) = challenge.steps.get(self.completed_steps) {
            (step.center, step.radius, step.prompt.as_str())
        } else {
            (self.course.goal, self.course.goal_radius, challenge.exit_prompt.as_str())
        };
        if !(feet.distance(center) <= radius) { return None; }
        if let Some(height) = challenge.focus_height {
            if !can_focus(center + Vec3::Y * height) { return None; }
        }
        Some(prompt)
    }

    pub(crate) fn noise_level(&self) -> Option<f32> {
        (self.time_left.is_some() && self.course.challenge.as_ref()?.noise.is_some())
            .then_some(self.noise_level)
    }

    pub(crate) fn success_offset(&self) -> Vec3 {
        let Some(motion) = self.course.challenge.as_ref().and_then(|c| c.success_motion.as_ref())
            else { return Vec3::ZERO; };
        let t = match self.phase {
            Phase::Outro => (self.time as f32 / motion.seconds).clamp(0., 1.),
            Phase::Complete => 1.,
            _ => 0.,
        };
        motion.offset * (t * t * (3. - 2. * t))
    }

    pub(crate) fn failure_text(&self) -> Option<&str> {
        if let Some(text) = &self.logic.failure { return Some(text); }
        let challenge = self.course.challenge.as_ref()?;
        if self.heard { challenge.noise.as_ref().map(|n| n.failure.as_str()) }
        else { Some(&challenge.failed) }
    }

    pub(crate) fn update_play(&mut self, feet: Vec3, interact: bool, running: bool, dt: f32, can_focus: impl FnOnce(Vec3) -> bool) {
        if self.phase != Phase::Playing { return; }
        if let Some(graph) = &self.course.logic {
            match self.logic.tick(graph, feet, interact, crate::gameplay::simulation_dt(dt)) {
                logic::Outcome::Playing => (),
                logic::Outcome::Won => self.finish(),
                logic::Outcome::Lost => self.phase = Phase::Failed,
            }
            return;
        }
        let Some(challenge) = &self.course.challenge else {
            if feet.distance(self.course.goal) <= self.course.goal_radius { self.finish(); }
            return;
        };
        let dt = crate::gameplay::simulation_dt(dt);
        if let Some(left) = &mut self.time_left {
            // Count focused simulation time, not wall-clock time across a
            // suspended window or renderer stall.
            *left = (*left - dt).max(0.);
            if *left == 0. { self.phase = Phase::Failed; return; }
            if let Some(noise) = &challenge.noise {
                let rate = if running { 1. / noise.exposure_seconds } else { -noise.recovery_per_second };
                self.noise_level = (self.noise_level + dt * rate).clamp(0., 1.);
                if self.noise_level == 1. { self.heard = true; self.phase = Phase::Failed; return; }
            }
        }
        if interact && self.interaction_prompt(feet, can_focus).is_some() {
            if self.completed_steps < challenge.steps.len() {
                self.completed_steps += 1;
                self.time_left.get_or_insert(challenge.seconds);
            } else { self.finish(); }
        }
    }

    #[cfg(test)]
    pub(crate) fn view_camera(&self, player: OrbitCamera) -> OrbitCamera {
        self.view_frame(player, 45.).0
    }

    /// Only the view interpolates. The capsule stays at its resolved spawn;
    /// the controller may have lifted the feet or clamped the authored pitch.
    pub(crate) fn view_frame(&self, player: OrbitCamera, player_fov: f32) -> (OrbitCamera, f32) {
        if let (Phase::Intro, Some(seconds)) = (self.phase, self.course.intro_blend_seconds) {
            let start = self.course.intro.iter().map(|s| f64::from(s.seconds)).sum::<f64>();
            if self.time >= start {
                let Some(last) = self.course.intro.last() else { return (player, player_fov); };
                let (from, from_fov) = last.sample(last.seconds, player_fov);
                // Hold the last safe endpoint until the scheduled cut;
                // never move the player or unlock input early to hide a wall.
                if self.blend_blocked { return (from, from_fov); }
                let w = ease((self.time - start) as f32 / seconds);
                let yaw_delta = player.yaw - from.yaw;
                let mut camera = OrbitCamera {
                    yaw: from.yaw + yaw_delta.sin().atan2(yaw_delta.cos()) * w,
                    pitch: from.pitch + (player.pitch - from.pitch) * w,
                    roll: 0., distance: 1., target: Vec3::ZERO,
                };
                camera.target = handoff_eye(from.eye(), self.course.intro_blend_control, player.eye(), w) - camera.eye();
                return (camera, lens_at([from_fov, player_fov], w));
            }
        }
        let shots = match self.phase {
            Phase::Intro => &self.course.intro,
            Phase::Outro | Phase::Complete => &self.course.outro,
            Phase::Playing | Phase::Failed => return (player, player_fov),
        };
        if self.phase != Phase::Complete {
            let mut time = self.time;
            for shot in shots {
                // Match the completion tolerance so a decimal boundary
                // cannot hold the previous shot for one extra tick.
                if time + 1e-6 < f64::from(shot.seconds) {
                    return shot.sample(time.max(0.) as f32, player_fov);
                }
                time -= f64::from(shot.seconds);
            }
        }
        shots.last().map_or((player, player_fov), |s| s.sample(s.seconds, player_fov))
    }

    pub(crate) fn restart(&mut self) {
        self.phase = Phase::Playing;
        self.time = 0.;
        self.completed_steps = 0;
        self.logic = Default::default();
        self.time_left = None;
        self.noise_level = 0.;
        self.heard = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn challenge_course() -> Course {
        let step = |z| Interaction {
            center: Vec3::new(0., 0., z), radius: 0.8,
            objective: format!("Find panel {z}"), prompt: "Use panel".into(),
        };
        Course {
            logic: None,
            title: "Night Shift".into(), objective: "Open exit".into(), success: "Escaped".into(),
            spawn_eye: Vec3::new(0., 1.6, 3.), spawn_look_at: Vec3::new(0., 1.6, 0.),
            goal: Vec3::new(0., 0., -10.), goal_radius: 0.8, movement: None, footstep_gain: None, intro_blend_seconds: None, intro_blend_control: None, intro: vec![], outro: vec![],
            challenge: Some(Challenge {
                seconds: 3., steps: vec![step(1.), step(-5.)], focus_height: None, exit_prompt: "Open door".into(),
                failed: "Out of time".into(),
                success_motion: Some(SuccessMotion { actor: "Door".into(), offset: Vec3::Y * 2., seconds: 0.5 }),
                noise: Some(Noise {
                    exposure_seconds: 0.5, recovery_per_second: 0.5, failure: "It heard you".into(),
                }),
            }),
        }
    }

    #[test]
    fn focused_interactions_share_visibility_with_activation_and_preserve_legacy_courses() {
        use crate::{gameplay::PlaySession, physics::{Body, PhysicsSettings}};
        use glam::Mat4;
        let mut course = challenge_course();
        let legacy = serde_json::to_value(&course).unwrap();
        assert!(legacy["challenge"].get("focus_height").is_none());
        assert_eq!(serde_json::from_value::<Course>(legacy).unwrap(), course);
        course.spawn_eye = Vec3::Y * 1.6;
        course.spawn_look_at = Vec3::new(0., 1.6, -1.);
        let challenge = course.challenge.as_mut().unwrap();
        challenge.focus_height = Some(1.6);
        challenge.steps[0].center = Vec3::NEG_Z;
        challenge.steps[0].radius = 1.5;
        // Nearby but out-of-order step must not distract from the active marker.
        challenge.steps[1].center = Vec3::new(1., 0., 0.);
        challenge.steps[1].radius = 1.5;
        assert!(course.validate().is_ok());
        assert_eq!(serde_json::from_value::<Course>(serde_json::to_value(&course).unwrap()).unwrap(), course);
        let wall = Body {
            transform: Mat4::from_translation(Vec3::new(0., 1., -0.65)),
            bounds_min: Vec3::new(-0.25, -1., -0.06),
            bounds_max: Vec3::new(0.25, 1., 0.06),
            settings: PhysicsSettings::default(),
        };
        let blocked = PlaySession::new(course.spawn(), [wall], None);
        let mut run = Run::new(course.clone());
        assert!(run.interaction_prompt(blocked.feet(), |p| blocked.can_focus(p)).is_none());
        run.update_play(blocked.feet(), true, false, 0.01, |p| blocked.can_focus(p));
        assert_eq!(run.completed_steps, 0);
        assert_eq!(run.remaining(), None);
        let mut clear = PlaySession::new(course.spawn(), [], None);
        assert!(run.interaction_prompt(clear.feet(), |p| clear.can_focus(p)).is_some());
        assert!(!clear.can_focus(Vec3::new(0., 1.6, 1.)));
        clear.tick(0., 0., 0., glam::Vec2::new(700., 0.), false, false);
        assert!(run.interaction_prompt(clear.feet(), |p| clear.can_focus(p)).is_none());
        run.update_play(clear.feet(), true, false, 0.01, |p| clear.can_focus(p));
        assert_eq!(run.completed_steps, 0);
        clear.reset();
        run.update_play(clear.feet(), true, false, 0.01, |p| clear.can_focus(p));
        assert_eq!(run.completed_steps, 1);
        assert!(run.interaction_prompt(clear.feet(), |p| clear.can_focus(p)).is_none());
        // A disabled focus rule must never query visibility.
        course.challenge.as_mut().unwrap().focus_height = None;
        let legacy = Run::new(course);
        assert!(legacy.interaction_prompt(blocked.feet(), |_| panic!("legacy focus query")).is_some());
    }

    #[test]
    fn ordered_interactions_and_a_distinct_exit_are_required() {
        let mut run = Run::new(challenge_course());
        let first = Vec3::Z;
        let next = Vec3::Z * -5.;
        let exit = run.course.goal;
        run.update_play(exit, true, false, 0.01, |_| true);
        run.update_play(next, true, false, 0.01, |_| true);
        run.update_play(first, false, false, 0.01, |_| true);
        assert_eq!(run.remaining(), None);
        assert!(run.interaction_prompt(first, |_| true).is_some());
        assert!(run.interaction_prompt(next, |_| true).is_none());
        run.update_play(first, true, false, 0.01, |_| true);
        assert_eq!(run.remaining(), Some(3.));
        run.update_play(exit, true, false, 0.01, |_| true);
        assert_eq!(run.phase, Phase::Playing);
        run.update_play(next, true, false, 0.01, |_| true);
        run.update_play(exit, false, false, 0.01, |_| true);
        assert_eq!(run.phase, Phase::Playing);
        run.update_play(exit, true, false, 0.01, |_| true);
        assert_eq!(run.phase, Phase::Complete);
        assert_eq!(run.success_offset(), Vec3::Y * 2.);
        run.restart();
        assert_eq!(run.success_offset(), Vec3::ZERO);
    }

    #[test]
    fn running_exposure_and_timeout_fail_separately_and_retry_clears_state() {
        let mut run = Run::new(challenge_course());
        run.update_play(Vec3::Z, true, false, 0., |_| true);
        for _ in 0..3 { run.update_play(Vec3::ZERO, false, true, 0.1, |_| true); }
        let loud = run.noise_level().unwrap();
        run.update_play(Vec3::ZERO, false, false, 0.1, |_| true);
        assert!(run.noise_level().unwrap() < loud);
        for _ in 0..5 { run.update_play(Vec3::ZERO, false, true, 0.1, |_| true); }
        assert_eq!(run.phase, Phase::Failed);
        assert_eq!(run.failure_text(), Some("It heard you"));
        assert!(run.interaction_prompt(Vec3::Z, |_| true).is_none());
        run.restart();
        assert_eq!(run.remaining(), None);
        assert_eq!(run.noise_level(), None);
        run.update_play(Vec3::Z, true, false, 0., |_| true);
        for _ in 0..31 { run.update_play(Vec3::ZERO, false, false, 0.1, |_| true); }
        assert_eq!(run.phase, Phase::Failed);
        assert_eq!(run.failure_text(), Some("Out of time"));
    }

    #[test]
    fn challenge_config_rejects_bad_parameters_and_keeps_legacy_projects_compatible() -> Result<()> {
        let project = tempfile::tempdir()?;
        let path = project.path().join(Course::FILE);
        let mut course = challenge_course();
        std::fs::write(&path, serde_json::to_vec(&course)?)?;
        assert!(Course::load(project.path())?.unwrap().challenge.is_some());
        course.challenge.as_mut().unwrap().noise.as_mut().unwrap().exposure_seconds = 0.;
        std::fs::write(&path, serde_json::to_vec(&course)?)?;
        assert!(Course::load(project.path()).is_err());
        course.challenge = None;
        course.movement = Some(Movement { walk_mps: 1.65, sprint_mps: 4. });
        std::fs::write(&path, serde_json::to_vec(&course)?)?;
        let loaded = Course::load(project.path())?.unwrap();
        assert!(loaded.challenge.is_none());
        assert!((loaded.movement.unwrap().walk_mps - 1.65).abs() < 0.0001);
        course.movement.as_mut().unwrap().sprint_mps = 0.9;
        std::fs::write(&path, serde_json::to_vec(&course)?)?;
        assert!(Course::load(project.path()).is_err());
        course.movement = None;
        course.footstep_gain = Some(1.1);
        std::fs::write(&path, serde_json::to_vec(&course)?)?;
        assert!(Course::load(project.path()).is_err());
        course.footstep_gain = None;
        std::fs::write(path, serde_json::to_vec(&course)?)?;
        assert!(Course::load(project.path())?.unwrap().movement.is_none());
        Ok(())
    }

    #[test]
    fn editor_mission_round_trips_without_touching_main_or_hidden_settings() -> Result<()> {
        let root = tempfile::tempdir()?;
        let project = crate::project::Project::create(root.path(), "Mission Edit")?;
        project.save()?;
        let manifest = project.root.join(crate::project::Project::MANIFEST);
        let original_main = std::fs::read(&manifest)?;
        let mut draft = challenge_course();
        draft.movement = Some(Movement { walk_mps: 1.65, sprint_mps: 4. });
        draft.footstep_gain = Some(0.7);
        let shot = Shot { fov_deg: None, eye_from: Vec3::new(2., 3., 4.), eye_to: Vec3::new(1., 2., 3.),
            look_at: Vec3::ZERO, seconds: 1. };
        draft.intro.push(shot.clone());
        draft.outro.push(shot);
        draft.save_if_current(&project.root, None)?;
        let original = Course::load(&project.root)?.unwrap();
        assert_eq!(original, draft);
        draft.title = "Edited title".into();
        draft.challenge.as_mut().unwrap().steps.swap(0, 1);
        draft.save_if_current(&project.root, Some(&original))?;
        assert_eq!(Course::load(&project.root)?, Some(draft));
        assert_eq!(std::fs::read(manifest)?, original_main);
        Ok(())
    }

    #[test]
    fn editor_save_rejects_invalid_stale_and_unreadable_destination() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let project = crate::project::Project::create(dir.path(), "Mission Guard")?;
        project.save()?;
        let path = project.root.join(Course::FILE);
        let mut draft = challenge_course();
        draft.title.clear();
        assert!(draft.save_if_current(&project.root, None).is_err());
        assert!(!path.exists());
        draft.title = "First".into();
        draft.save_if_current(&project.root, None)?;
        let first = draft.clone();
        let original_bytes = std::fs::read(&path)?;
        // A no-existing-file draft cannot replace a separately created course.
        assert!(draft.save_if_current(&project.root, None).is_err());
        let mut invalid = draft.clone();
        invalid.spawn_look_at = invalid.spawn_eye;
        assert!(invalid.save_if_current(&project.root, Some(&first)).is_err());
        assert_eq!(std::fs::read(&path)?, original_bytes);
        draft.title = "Second".into();
        draft.save_if_current(&project.root, Some(&first))?;
        let concurrent = std::fs::read(&path)?;
        assert!(first.save_if_current(&project.root, Some(&first)).is_err());
        assert_eq!(std::fs::read(&path)?, concurrent);
        std::fs::write(&path, b"not valid JSON")?;
        assert!(draft.save_if_current(&project.root, Some(&draft)).is_err());
        assert_eq!(std::fs::read(&path)?, b"not valid JSON");
        Ok(())
    }

    #[test]
    fn dolly_zoom_matches_aim_plane_scale_throughout_a_straight_move() {
        let mut shot = Shot { eye_from: Vec3::Z * 8., eye_to: Vec3::Z * 3.,
            look_at: Vec3::ZERO, seconds: 1., fov_deg: Some([42.; 2]) };
        let end = shot.matching_end_fov().unwrap();
        assert!(end > 42.);
        shot.fov_deg = Some([42., end]);
        let point = Vec3::Y * 0.5;
        let projected = |t| {
            let (camera, fov) = shot.sample(t, 45.);
            camera.matrix_with_fov(16. / 9., fov).project_point3(point).y
        };
        let start = projected(0.);
        for i in 1..=60 {
            assert!((projected(i as f32 / 60.) - start).abs() < 1e-5);
        }
        shot.eye_to = shot.eye_from;
        assert!(shot.matching_end_fov().is_none());
        shot.eye_to = Vec3::Z * 0.15;
        assert!(shot.matching_end_fov().is_none(), "would require a lens wider than 170 degrees");
    }

    #[test]
    fn lens_follows_shot_cuts_holds_outro_and_resets_on_restart() -> Result<()> {
        let mut course = challenge_course();
        let legacy: Shot = serde_json::from_str(r#"{"eye_from":[0,1,4],"eye_to":[0,1,2],
            "look_at":[0,1,0],"seconds":0.3}"#)?;
        assert!(serde_json::to_value(&legacy)?.get("fov_deg").is_none());
        let player = course.spawn();
        let zoom = Shot { fov_deg: Some([90., 30.]), ..legacy.clone() };
        course.intro = vec![legacy, zoom.clone()];
        course.outro = vec![zoom];
        for bad in [4.9, 170.1, f32::NAN, f32::INFINITY] {
            course.intro[1].fov_deg = Some([bad, 30.]);
            assert!(course.validate().is_err());
            course.intro[1].fov_deg = Some([90., bad]);
            assert!(course.validate().is_err());
        }
        course.intro[1].fov_deg = Some([90., 30.]);
        course.validate()?;
        let mut run = Run::new(course);
        assert_eq!(run.view_frame(player, 57.).1, 57.);
        run.time = 0.3;
        assert_eq!(run.view_frame(player, 57.).1, 90.);
        let mut last = 90.;
        for i in 1..=18 {
            run.time = 0.3 + f64::from(i) / 60.;
            let (camera, fov) = run.view_frame(player, 57.);
            let zoom = (fov.to_radians() * 0.5).tan().recip();
            let travel = (4. - camera.eye().z) * 0.5;
            assert!((zoom - (1. + travel * (1. + 3_f32.sqrt()))).abs() < 1e-5);
            assert!(fov < last && fov >= 30.);
            last = fov;
        }
        run.update_shot(0., false);
        assert_eq!(run.view_frame(player, 57.), (player, 57.));
        run.finish();
        assert_eq!(run.view_frame(player, 57.).1, 90.);
        run.update_shot(0., true);
        assert_eq!(run.view_frame(player, 57.).1, 30.);
        run.restart();
        assert_eq!(run.view_frame(player, 57.), (player, 57.));
        Ok(())
    }

    #[test]
    fn intro_handoff_uses_resolved_eye_shortest_yaw_and_explicit_skip() -> Result<()> {
        let mut course = challenge_course();
        assert!(!serde_json::to_value(&course)?.as_object().unwrap().contains_key("intro_blend_seconds"));
        course.intro_blend_seconds = Some(0.4);
        assert!(course.validate().is_err());
        let eye = Vec3::new(4., 3., -4.);
        let aim = eye + Vec3::new(-0.02, 0., 1.);
        course.intro.push(Shot { fov_deg: None, eye_from: eye + Vec3::X, eye_to: eye, look_at: aim, seconds: 0.2 });
        course.spawn_eye = Vec3::new(0., 0.2, -4.);
        course.spawn_look_at = course.spawn_eye + Vec3::new(0.02, 0., 1.);
        for bad in [-1., 0., 0.09, 5.1, f32::NAN] {
            course.intro_blend_seconds = Some(bad);
            assert!(course.validate().is_err());
        }
        course.intro_blend_seconds = Some(0.4);
        course.validate()?;
        let player = crate::gameplay::PlaySession::new(course.spawn(), [], None).camera();
        assert!(player.eye().y > 1.);
        let mut run = Run::new(course.clone());
        for _ in 0..2 { run.update_shot(0.1, false); }
        assert!(run.view_camera(player).eye().distance(eye) < 1e-5);
        for _ in 0..2 { run.update_shot(0.1, false); }
        assert_eq!(run.phase, Phase::Intro);
        let mid = run.view_camera(player);
        assert!(mid.eye().distance(eye.lerp(player.eye(), 0.5)) < 1e-5);
        assert!(mid.yaw.cos() < -0.999, "do not rotate the long way at the yaw seam");
        run.update_shot(0., true);
        assert_eq!(run.phase, Phase::Playing);
        assert_eq!(run.view_camera(player), player);
        for hz in [10, 30, 60, 120] {
            let mut run = Run::new(course.clone());
            for _ in 0..hz {
                run.update_shot(1. / hz as f32, false);
                if run.phase == Phase::Playing { break; }
            }
            assert_eq!(run.phase, Phase::Playing);
            assert_eq!(run.view_camera(player), player);
        }
        let mut run = Run::new(course);
        run.course.outro = run.course.intro.clone();
        run.finish();
        run.update_shot(0., true);
        assert_eq!(run.phase, Phase::Complete);
        assert!(run.view_camera(player).eye().distance(eye) < 1e-5);
        Ok(())
    }

    #[test]
    fn course_timing_blocks_goal_before_play_and_cuts_without_blending() {
        let shot = Shot { fov_deg: None, eye_from: Vec3::new(5., 3., 4.), eye_to: Vec3::new(3., 2., 1.),
            look_at: Vec3::ZERO, seconds: 0.2 };
        let mut next = shot.clone();
        next.eye_from += Vec3::Z * 4.;
        let mut run = Run::new(Course {
            logic: None,
            title: "Relay".into(), objective: "Reach relay".into(), success: "Online".into(),
            spawn_eye: Vec3::Y, spawn_look_at: Vec3::ZERO, goal: Vec3::ZERO, goal_radius: 1., challenge: None, movement: None, footstep_gain: None,
            intro_blend_seconds: None, intro_blend_control: None, intro: vec![shot.clone(), next.clone()], outro: vec![shot],
        });
        let start = run.view_camera(run.course.spawn()).eye();
        run.update_play(Vec3::ZERO, false, false, 0., |_| true);
        assert_eq!(run.phase, Phase::Intro);
        run.update_shot(0.1, false);
        assert!(run.view_camera(run.course.spawn()).eye().distance(start) > 0.1);
        run.update_shot(0.1, false);
        assert!(run.view_camera(run.course.spawn()).eye().distance(next.eye_from) < 0.001);
        run.update_shot(0., true);
        assert_eq!(run.phase, Phase::Playing);
        run.update_play(Vec3::ZERO, false, false, 0., |_| true);
        assert_eq!(run.phase, Phase::Outro);
        run.update_shot(0.1, false);
        run.update_shot(0.1, false);
        assert_eq!(run.phase, Phase::Complete);
        run.restart();
        assert_eq!(run.phase, Phase::Playing);
    }
}
