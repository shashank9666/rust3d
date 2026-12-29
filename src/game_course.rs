//! Optional, project-owned objectives and playable camera sequences.
use anyhow::{ensure, Context, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

use crate::viewport::OrbitCamera;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shot {
    pub eye_from: Vec3,
    pub eye_to: Vec3,
    pub look_at: Vec3,
    pub seconds: f32,
}

impl Shot {
    fn valid(&self) -> bool {
        // Keep the fixed aim point outside the complete camera move segment.
        let path = self.eye_to - self.eye_from;
        let along = if path.length_squared() > 0. {
            ((self.look_at - self.eye_from).dot(path) / path.length_squared()).clamp(0., 1.)
        } else { 0. };
        (0.1..=15.).contains(&self.seconds)
            && [self.eye_from, self.eye_to, self.look_at].into_iter().all(valid_point)
            && (self.eye_from + path * along).distance(self.look_at) > 0.1
    }

    fn sample(&self, seconds: f32) -> OrbitCamera {
        let t = (seconds / self.seconds).clamp(0., 1.);
        let eye = self.eye_from.lerp(self.eye_to, t * t * (3. - 2. * t));
        look_at(eye, self.look_at)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Course {
    pub title: String,
    pub objective: String,
    pub success: String,
    pub spawn_eye: Vec3,
    pub spawn_look_at: Vec3,
    pub goal: Vec3,
    pub goal_radius: f32,
    #[serde(default)]
    pub intro: Vec<Shot>,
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

    pub(crate) fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join(Self::FILE);
        let metadata = match path.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("Inspect {}", path.display())),
        };
        const LIMIT: u64 = 32 * 1024;
        ensure!(metadata.is_file(), "Play course must be a regular project file");
        ensure!(metadata.len() <= LIMIT, "Play course exceeds 32 KB");
        let file = std::fs::File::open(&path).with_context(|| format!("Open {}", path.display()))?;
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= LIMIT as usize, "Play course exceeds 32 KB");
        let course: Self = serde_json::from_slice(&bytes).context("Invalid play-course.json")?;
        let text = |s: &str| !s.trim().is_empty() && s.chars().count() <= 96
            && !s.chars().any(char::is_control);
        ensure!(text(&course.title) && text(&course.objective) && text(&course.success)
            && [course.spawn_eye, course.spawn_look_at, course.goal].into_iter().all(valid_point)
            && course.spawn_eye.distance(course.spawn_look_at) > 0.1
            && (0.1..=30.).contains(&course.goal_radius)
            && [&course.intro, &course.outro].into_iter().all(|shots|
                shots.len() <= 8 && shots.iter().all(Shot::valid)),
            "Play course has invalid text, pose, goal, or camera shots");
        Ok(Some(course))
    }

    pub(crate) fn spawn(&self) -> OrbitCamera {
        look_at(self.spawn_eye, self.spawn_look_at)
    }
}

pub(crate) struct Run {
    pub course: Course,
    pub phase: Phase,
    time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase { Intro, Playing, Outro, Complete }

impl Run {
    pub(crate) fn new(course: Course) -> Self {
        let phase = if course.intro.is_empty() { Phase::Playing } else { Phase::Intro };
        Self { course, phase, time: 0. }
    }

    pub(crate) fn update_shot(&mut self, dt: f32, skip: bool) {
        let (shots, next) = match self.phase {
            Phase::Intro => (&self.course.intro, Phase::Playing),
            Phase::Outro => (&self.course.outro, Phase::Complete),
            _ => return,
        };
        self.time += if dt.is_finite() { dt.clamp(0., 0.1) } else { 0. };
        if skip || self.time >= shots.iter().map(|shot| shot.seconds).sum::<f32>() {
            self.phase = next;
        }
    }

    pub(crate) fn check_goal(&mut self, feet: Vec3) {
        if self.phase == Phase::Playing && feet.distance(self.course.goal) <= self.course.goal_radius {
            self.time = 0.;
            self.phase = if self.course.outro.is_empty() { Phase::Complete } else { Phase::Outro };
        }
    }

    pub(crate) fn shot_camera(&self) -> Option<OrbitCamera> {
        let shots = match self.phase {
            Phase::Intro => &self.course.intro,
            Phase::Outro | Phase::Complete => &self.course.outro,
            Phase::Playing => return None,
        };
        let mut time = self.time;
        for shot in shots {
            if time < shot.seconds { return Some(shot.sample(time)); }
            time -= shot.seconds;
        }
        shots.last().map(|shot| shot.sample(shot.seconds))
    }

    pub(crate) fn restart(&mut self) {
        self.phase = Phase::Playing;
        self.time = 0.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn course_timing_blocks_goal_before_play_and_cuts_without_blending() {
        let shot = Shot { eye_from: Vec3::new(5., 3., 4.), eye_to: Vec3::new(3., 2., 1.),
            look_at: Vec3::ZERO, seconds: 0.2 };
        let mut next = shot.clone();
        next.eye_from += Vec3::Z * 4.;
        let mut run = Run::new(Course {
            title: "Relay".into(), objective: "Reach relay".into(), success: "Online".into(),
            spawn_eye: Vec3::Y, spawn_look_at: Vec3::ZERO, goal: Vec3::ZERO, goal_radius: 1.,
            intro: vec![shot.clone(), next.clone()], outro: vec![shot],
        });
        let start = run.shot_camera().unwrap().eye();
        run.check_goal(Vec3::ZERO);
        assert_eq!(run.phase, Phase::Intro);
        run.update_shot(0.1, false);
        assert!(run.shot_camera().unwrap().eye().distance(start) > 0.1);
        run.update_shot(0.1, false);
        assert!(run.shot_camera().unwrap().eye().distance(next.eye_from) < 0.001);
        run.update_shot(0., true);
        assert_eq!(run.phase, Phase::Playing);
        run.check_goal(Vec3::ZERO);
        assert_eq!(run.phase, Phase::Outro);
        run.update_shot(0.1, false);
        run.update_shot(0.1, false);
        assert_eq!(run.phase, Phase::Complete);
        run.restart();
        assert_eq!(run.phase, Phase::Playing);
    }
}
