use crate::project::Actor;
use anyhow::{bail, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DEFAULT_DURATION_FRAMES: u32 = 240;
pub const MAX_DURATION_FRAMES: u32 = 36_000;
pub const MAX_LAST_FRAME: u32 = MAX_DURATION_FRAMES - 1;
pub const DEFAULT_LAST_FRAME: u32 = DEFAULT_DURATION_FRAMES - 1;

fn default_duration() -> u32 { DEFAULT_DURATION_FRAMES }
fn is_default_duration(value: &u32) -> bool { *value == DEFAULT_DURATION_FRAMES }
pub const RATES: [u32; 4] = [24, 25, 30, 60];
// An imported minute at 24 fps can need one key per frame on time-critical
// tracks such as rotating wheels. Keep the manifest's size/load checks.
const MAX_KEYS: usize = 16_384;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LensKeys {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focal: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focus: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aperture: BTreeMap<u32, f32>,
}
impl LensKeys {
    pub(crate) fn is_empty(&self) -> bool {
        self.focal.is_empty() && self.focus.is_empty() && self.aperture.is_empty()
    }
    pub(crate) fn valid(&self) -> bool {
        [
            (&self.focal, 1. ..=2000.),
            (&self.focus, 0.01..=10_000.),
            (&self.aperture, 0.7..=64.),
        ]
        .into_iter()
        .all(|(keys, bounds)| {
            keys.iter()
                .all(|(&frame, value)| frame <= MAX_LAST_FRAME && bounds.contains(value))
        })
    }
    fn sample(keys: &BTreeMap<u32, f32>, frame: f32) -> Option<f32> {
        if !frame.is_finite() {
            return None;
        }
        let t = frame.clamp(0., MAX_LAST_FRAME as f32);
        match (
            keys.range(..=t.floor() as u32).next_back(),
            keys.range(t.ceil() as u32..).next(),
        ) {
            (Some((&a, &v)), Some((&b, &w))) if a < b => {
                Some(v + (w - v) * (t - a as f32) / (b - a) as f32)
            }
            (Some((_, &v)), _) | (_, Some((_, &v))) => Some(v),
            _ => None,
        }
    }
    pub(crate) fn evaluate(
        &self,
        mut settings: crate::project::CameraSettings,
        frame: f32,
    ) -> crate::project::CameraSettings {
        if let Some(focal) = Self::sample(&self.focal, frame) {
            let lens = settings.lens.unwrap_or_default();
            settings.fov_deg = lens.vertical_fov(focal);
            settings.lens = Some(lens);
        }
        if let Some(focus) = Self::sample(&self.focus, frame) {
            settings.focus_distance = focus;
        }
        if let Some(aperture) = Self::sample(&self.aperture, frame) {
            settings.aperture = aperture;
        }
        settings
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    #[default]
    Linear,
    Hold,
    EaseInOut,
    Spline,
    SplineConstantSpeed,
}

impl Interpolation {
    fn is_linear(&self) -> bool {
        *self == Self::Linear
    }

    pub(crate) fn is_spline(self) -> bool {
        matches!(self, Self::Spline | Self::SplineConstantSpeed)
    }

    fn weight(self, t: f32) -> f32 {
        match self {
            Self::Linear | Self::Spline | Self::SplineConstantSpeed => t,
            Self::Hold => 0.,
            Self::EaseInOut => t * t * (3. - 2. * t),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub(crate) position: Vec3,
    pub(crate) rotation: Vec3,
    pub(crate) scale: f32,
    #[serde(default = "crate::project::unit_scale_axes", skip_serializing_if = "crate::project::is_unit_scale_axes")]
    pub(crate) scale_axes: Vec3,
    /// Timing for the segment from this key to the next one.
    #[serde(default, skip_serializing_if = "Interpolation::is_linear")]
    pub interpolation: Interpolation,
}

impl Pose {
    pub fn capture(actor: &Actor) -> Self {
        Self {
            position: actor.position,
            rotation: actor.rotation,
            scale: actor.scale,
            scale_axes: actor.scale_axes,
            interpolation: Interpolation::Linear,
        }
    }

    pub fn apply(self, actor: &mut Actor) {
        actor.position = self.position;
        actor.rotation = self.rotation;
        actor.scale = self.scale;
        actor.scale_axes = self.scale_axes;
    }

    fn lerp(self, other: Self, t: f32) -> Self {
        let scale = self.scale + (other.scale - self.scale) * t;
        let axes = if self.scale_axes == other.scale_axes {
            self.scale_axes
        } else {
            let a = crate::project::effective_scale(self.scale, self.scale_axes);
            let b = crate::project::effective_scale(other.scale, other.scale_axes);
            a.lerp(b, t) / scale
        };
        Self {
            position: self.position.lerp(other.position, t),
            rotation: self.rotation.lerp(other.rotation, t),
            scale,
            scale_axes: axes,
            interpolation: Interpolation::Linear,
        }
    }

    fn valid(self) -> bool {
        self.position.is_finite()
            && self.position.abs().max_element() <= 100_000.
            && self.rotation.is_finite()
            && self.rotation.abs().max_element() <= 360_000.
            && (0.001..=1000.).contains(&self.scale)
            && crate::project::valid_scale_axes(self.scale_axes)
    }
}

/// Shape-preserving cubic Hermite in frame time. Rotation and scale remain
/// independently interpolated by the normal transform track.
fn rail_position(previous: Option<(u32, Pose)>, (lo, a): (u32, Pose),
                 (hi, b): (u32, Pose), next: Option<(u32, Pose)>, t: f32) -> Vec3 {
    let h = (hi - lo) as f32;
    let slope = (b.position - a.position) / h;
    let slope_at = |left: Vec3, left_dt: f32, right: Vec3, right_dt: f32| {
        let w1 = 2. * right_dt + left_dt;
        let w2 = right_dt + 2. * left_dt;
        Vec3::from_array(std::array::from_fn(|axis| {
            let (a, b) = (left[axis], right[axis]);
            if a * b > 0. { (w1 + w2) / (w1 / a + w2 / b) } else { 0. }
        }))
    };
    let left = previous.map_or(slope, |(f, p)| match p.interpolation {
        Interpolation::Hold | Interpolation::EaseInOut => Vec3::ZERO,
        Interpolation::Spline | Interpolation::SplineConstantSpeed | Interpolation::Linear => {
            let dt = (lo - f) as f32;
            slope_at((a.position - p.position) / dt, dt, slope, h)
        }
    });
    let right = next.map_or(slope, |(f, p)| match b.interpolation {
        Interpolation::Hold | Interpolation::EaseInOut => Vec3::ZERO,
        Interpolation::Spline | Interpolation::SplineConstantSpeed | Interpolation::Linear => {
            let dt = (f - hi) as f32;
            slope_at(slope, h, (p.position - b.position) / dt, dt)
        }
    });
    let point = |t: f32| {
        let t2 = t * t;
        let t3 = t2 * t;
        let p = a.position * (1. + 2. * t3 - 3. * t2)
            + left * (h * (t3 - 2. * t2 + t))
            + b.position * (3. * t2 - 2. * t3)
            + right * (h * (t3 - t2));
        p.clamp(a.position.min(b.position), a.position.max(b.position))
    };
    if a.interpolation == Interpolation::SplineConstantSpeed {
        point(rail_distance_parameter(t, a.position, point))
    } else {
        point(t)
    }
}

/// Invert a bounded arc-length table for this segment. Every knot is still
/// reached on its keyed frame; rotation, scale and lenses keep their own time.
fn rail_distance_parameter(t: f32, start: Vec3, point: impl Fn(f32) -> Vec3) -> f32 {
    if t <= 0. || t >= 1. {
        return t;
    }
    const STEPS: usize = 32;
    let mut cumulative = [0.; STEPS + 1];
    let mut previous = start;
    for i in 1..=STEPS {
        let p = point(i as f32 / STEPS as f32);
        cumulative[i] = cumulative[i - 1] + p.distance(previous);
        previous = p;
    }
    let length = cumulative[STEPS];
    if !length.is_finite() || length <= f32::EPSILON {
        return t;
    }
    let distance = t * length;
    let upper = cumulative.partition_point(|s| *s <= distance).min(STEPS);
    let lower = upper.saturating_sub(1);
    let along = cumulative[upper] - cumulative[lower];
    let offset = if along > 0. { (distance - cumulative[lower]) / along } else { 0. };
    (lower as f32 + offset) / STEPS as f32
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shot {
    pub name: String,
    pub first: u32,
    pub last: u32,
}

impl Shot {
    fn valid(&self, source_end: u32) -> bool {
        self.first <= self.last && self.last <= source_end &&
        !self.name.trim().is_empty() && self.name.chars().count() <= 64 &&
        !self.name.chars().any(char::is_control)
    }

    pub fn len(&self) -> u32 {
        self.last.saturating_sub(self.first).saturating_add(1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShotTime {
    pub first: u32,
    pub last: u32,
    pub source: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub fps: u32,
    #[serde(default = "default_duration", skip_serializing_if = "is_default_duration")]
    duration_frames: u32,
    pub tracks: BTreeMap<usize, BTreeMap<u32, Pose>>,
    /// Each section runs from its first frame until the next cut or sequence end.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    camera_cuts: BTreeMap<u32, usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<crate::audio::Dialogue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shots: Vec<Shot>,
    #[serde(default, skip_serializing_if = "crate::weather::Settings::is_default")]
    pub(crate) weather: crate::weather::Settings,
}

impl Default for Sequence {
    fn default() -> Self {
        Self {
            fps: 24,
            duration_frames: DEFAULT_DURATION_FRAMES,
            tracks: BTreeMap::new(),
            camera_cuts: BTreeMap::new(),
            dialogue: None,
            shots: Vec::new(),
            weather: Default::default(),
        }
    }
}

impl Sequence {
    pub(crate) fn shots(&self) -> &[Shot] {
        &self.shots
    }

    pub(crate) fn shot_ranges(&self) -> impl Iterator<Item = (u32, &Shot)> {
        self.shots.iter().scan(0, |start, shot| {
            let publish_frame = *start;
            *start += shot.len();
            Some((publish_frame, shot))
        })
    }

    pub(crate) fn shot_at(&self, master: u32) -> Option<ShotTime> {
        self.shot_ranges().find_map(|(start, shot)| {
            (start..start + shot.len()).contains(&master).then(|| ShotTime {
                first: shot.first,
                last: shot.last,
                source: shot.first + (master - start),
            })
        })
    }

    pub(crate) fn shot_edit_end(&self) -> Option<u32> {
        self.shots.iter().map(Shot::len).sum::<u32>().checked_sub(1)
    }

    fn check_shots(shots: &[Shot], source_end: u32) -> Result<()> {
        anyhow::ensure!(shots.len() <= 256, "Shot Edit supports up to 256 shots");
        anyhow::ensure!(shots.iter().all(|shot| shot.valid(source_end)), "A shot has an invalid name or source range");
        anyhow::ensure!(shots.iter().map(Shot::len).sum::<u32>() <= MAX_DURATION_FRAMES,
            "The assembled edit exceeds {MAX_DURATION_FRAMES} frames");
        Ok(())
    }

    pub(crate) fn set_shots(&mut self, shots: Vec<Shot>) -> Result<()> {
        Self::check_shots(&shots, self.last_frame())?;
        self.shots = shots;
        Ok(())
    }

    pub fn duration_frames(&self) -> u32 { self.duration_frames }

    pub fn last_frame(&self) -> u32 { self.duration_frames.saturating_sub(1) }

    pub(crate) fn set_duration(&mut self, frames: u32, actors: &[Actor]) -> Result<()> {
        let old = self.duration_frames;
        self.duration_frames = frames;
        if let Err(error) = self.validate(actors) {
            self.duration_frames = old;
            return Err(error);
        }
        Ok(())
    }

    fn validate_duration(&self, actors: &[Actor]) -> Result<()> {
        anyhow::ensure!(
            (2..=MAX_DURATION_FRAMES).contains(&self.duration_frames),
            "Duration must be between 2 and {MAX_DURATION_FRAMES} frames"
        );
        let last = self.last_frame();
        anyhow::ensure!(
            self.camera_cuts.last_key_value().is_none_or(|(&f, _)| f <= last)
                && self.tracks.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                && self.dialogue.as_ref().is_none_or(|d| d.start <= last)
                && actors.iter().all(|a| {
                    a.playback.is_none_or(|p| p.start_frame <= last)
                        && a.animation_sections.iter().all(|s| s.end <= self.duration_frames)
                        && a.face_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.face_bone_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.mouth_keys.last_key_value().is_none_or(|(&f, _)| f <= last)
                        && a.foot_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.left_hand_keys.last_key_value().is_none_or(|(&f, _)| f <= last)
                        && [&a.lens_keys.focal, &a.lens_keys.focus, &a.lens_keys.aperture]
                            .into_iter().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                }),
            "Move or remove keys, cuts or clip starts/sections past the new end (frame {last}) first"
        );
        Ok(())
    }

    pub fn validate(&self, actors: &[Actor]) -> Result<()> {
        self.validate_duration(actors)?;
        anyhow::ensure!(self.weather.valid(), "Invalid weather settings");
        Self::check_shots(&self.shots, self.last_frame())?;
        if let Some(dialogue) = &self.dialogue {
            dialogue.validate()?;
        }
        if !RATES.contains(&self.fps)
            || self.camera_cuts.iter().any(|(&frame, &camera)| {
                frame > self.last_frame() || !actors.get(camera).is_some_and(Actor::is_camera)
            })
            || self.tracks.values().map(BTreeMap::len).sum::<usize>() > MAX_KEYS
            || self.tracks.iter().any(|(&actor, keys)| {
                actor >= actors.len()
                    || keys
                        .iter()
                        .any(|(&f, pose)| f > self.last_frame() || !pose.valid())
            })
        {
            bail!("invalid animation sequence");
        }
        Ok(())
    }

    pub fn key(&mut self, actor: usize, frame: u32, pose: Pose) -> Result<()> {
        let replacing = self
            .tracks
            .get(&actor)
            .is_some_and(|keys| keys.contains_key(&frame));
        if !replacing && self.tracks.values().map(BTreeMap::len).sum::<usize>() >= MAX_KEYS {
            bail!("This sequence supports up to {MAX_KEYS} keys");
        }
        if frame > self.last_frame() || !pose.valid() {
            bail!("Invalid keyframe");
        }
        let keys = self.tracks.entry(actor).or_default();
        let mut pose = pose;
        pose.interpolation = keys
            .get(&frame)
            .map_or_else(
                || match keys.range(..frame).next_back().or_else(|| keys.first_key_value()) {
                    Some((_, key)) if key.interpolation.is_spline() => key.interpolation,
                    _ => Interpolation::Linear,
                },
                |old| old.interpolation,
            );
        keys.insert(frame, pose);
        Ok(())
    }

    pub fn set_interpolation(&mut self, actor: usize, frame: u32, mode: Interpolation) -> bool {
        let Some(key) = self
            .tracks
            .get_mut(&actor)
            .and_then(|keys| keys.get_mut(&frame))
        else {
            return false;
        };
        if key.interpolation == mode {
            return false;
        }
        key.interpolation = mode;
        true
    }

    pub fn sample(&self, actor: usize, frame: u32) -> Option<Pose> {
        self.sample_subframe(actor, frame as f32)
    }

    pub(crate) fn sample_subframe(&self, actor: usize, frame: f32) -> Option<Pose> {
        if !frame.is_finite() {
            return None;
        }
        let frame = frame.clamp(0., self.last_frame() as f32);
        let keys = self.tracks.get(&actor)?;
        match (
            keys.range(..=frame.floor() as u32).next_back(),
            keys.range(frame.ceil() as u32..).next(),
        ) {
            (Some((&lo, &a)), Some((&hi, &b))) if hi > lo => {
                let t = (frame - lo as f32) / (hi - lo) as f32;
                let mut pose = a.lerp(b, a.interpolation.weight(t));
                if a.interpolation.is_spline() {
                    let previous = keys.range(..lo).next_back().map(|(&f, &p)| (f, p));
                    let next = keys.range((std::ops::Bound::Excluded(hi), std::ops::Bound::Unbounded))
                        .next().map(|(&f, &p)| (f, p));
                    pose.position = rail_position(previous, (lo, a), (hi, b), next, t);
                }
                Some(pose)
            }
            (Some((_, &pose)), _) | (_, Some((_, &pose))) => Some(pose),
            _ => None,
        }
    }

    pub fn camera_cuts(&self) -> &BTreeMap<u32, usize> {
        &self.camera_cuts
    }

    pub fn cut_at(&self, frame: u32) -> Option<usize> {
        self.camera_cuts
            .range(..=frame)
            .next_back()
            .map(|(_, &actor)| actor)
    }

    pub fn set_cut(&mut self, frame: u32, camera: usize, actors: &[Actor]) -> Result<()> {
        if frame > self.last_frame() || !actors.get(camera).is_some_and(Actor::is_camera) {
            bail!("Choose a camera and a frame within the sequence");
        }
        self.camera_cuts.insert(frame, camera);
        Ok(())
    }

    pub fn move_cut(&mut self, from: u32, to: u32) -> bool {
        if from == to || to > self.last_frame() || self.camera_cuts.contains_key(&to) {
            return false;
        }
        let Some(camera) = self.camera_cuts.remove(&from) else {
            return false;
        };
        self.camera_cuts.insert(to, camera);
        true
    }

    pub fn remove_cut(&mut self, frame: u32) -> bool {
        self.camera_cuts.remove(&frame).is_some()
    }

    pub fn actor_removed(&mut self, removed: usize) {
        self.camera_cuts.retain(|_, camera| {
            if *camera == removed {
                return false;
            }
            *camera -= usize::from(*camera > removed);
            true
        });
        self.tracks = std::mem::take(&mut self.tracks)
            .into_iter()
            .filter_map(|(index, keys)| match index.cmp(&removed) {
                std::cmp::Ordering::Less => Some((index, keys)),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some((index - 1, keys)),
            })
            .collect();
    }
}

pub struct Transport {
    last_frame: u32,
    pub frame: f64,
    pub playing: bool,
    pub looping: bool,
    /// Zero means normal playback (or paused).
    shuttle: i8,
}

impl Default for Transport {
    fn default() -> Self { Self::with_last_frame(DEFAULT_LAST_FRAME) }
}

impl Transport {
    pub(crate) fn with_last_frame(last_frame: u32) -> Self {
        Self { frame: 0., playing: false, looping: false, shuttle: 0, last_frame }
    }

    pub(crate) fn set_last_frame(&mut self, last_frame: u32) {
        self.last_frame = last_frame;
        self.seek(self.frame());
    }

    pub fn frame(&self) -> u32 {
        self.frame.floor() as u32
    }

    pub fn seek(&mut self, frame: u32) {
        self.frame = frame.min(self.last_frame) as f64;
        self.pause();
    }

    pub(crate) fn play(&mut self) {
        if self.frame() == self.last_frame {
            self.seek(0);
        }
        self.shuttle = 0;
        self.playing = true;
    }

    pub(crate) fn pause(&mut self) {
        self.playing = false;
        self.shuttle = 0;
    }

    pub(crate) fn shuttle(&mut self, direction: i8) {
        let rate = if !self.playing { 0 } else if self.shuttle == 0 { 1 } else { self.shuttle };
        let next = (rate + direction).clamp(-4, 4);
        if next == 0 {
            self.pause();
            return;
        }
        if next > 0 && self.frame() == self.last_frame {
            self.seek(0);
        } else if next < 0 && self.frame == 0. {
            self.seek(self.last_frame);
        }
        self.shuttle = next;
        self.playing = true;
    }

    pub fn tick(&mut self, seconds: f32, fps: u32) {
        if !self.playing {
            return;
        }
        let rate = if self.shuttle == 0 { 1 } else { self.shuttle };
        self.frame += seconds.clamp(0., 0.25) as f64 * fps as f64 * f64::from(rate);
        let end = f64::from(self.last_frame + 1);
        if !(0. ..end).contains(&self.frame) {
            if self.looping {
                self.frame = self.frame.rem_euclid(end);
            } else {
                self.seek(if rate < 0 { 0 } else { self.last_frame });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_duration_is_bounded_reversible_and_legacy_compatible() -> Result<()> {
        let mut legacy: Sequence = serde_json::from_str(r#"{"fps":24,"tracks":{}}"#)?;
        assert_eq!(legacy.last_frame(), 239);
        assert!(!serde_json::to_string(&legacy)?.contains("duration_frames"));
        for invalid in [0, 1, MAX_DURATION_FRAMES + 1, u32::MAX] {
            assert!(legacy.set_duration(invalid, &[]).is_err());
            assert_eq!(legacy.duration_frames(), 240);
        }
        legacy.set_duration(1440, &[])?;
        let roundtrip: Sequence = serde_json::from_slice(&serde_json::to_vec(&legacy)?)?;
        assert_eq!(roundtrip.duration_frames(), 1440);
        let mut transport = Transport::with_last_frame(roundtrip.last_frame());
        transport.seek(1438);
        transport.play();
        transport.tick(0.125, 24);
        assert_eq!(transport.frame(), 1439);
        assert!(!transport.playing);
        transport.looping = true;
        transport.seek(1438);
        transport.play();
        transport.tick(0.125, 24);
        assert_eq!(transport.frame(), 1);
        transport.seek(u32::MAX);
        assert_eq!(transport.frame(), 1439);
        transport.set_last_frame(DEFAULT_LAST_FRAME);
        assert_eq!(transport.frame(), 239);
        Ok(())
    }

    use super::*;

    #[test]
    fn samples_updates_and_remaps_tracks() -> Result<()> {
        let mut sequence = Sequence::default();
        let start = Pose {
            position: Vec3::ZERO,
            rotation: Vec3::ZERO,
            scale: 1.,
            scale_axes: Vec3::ONE,
            interpolation: Interpolation::Linear,
        };
        let end = Pose {
            position: Vec3::X * 4.,
            rotation: Vec3::Y * 90.,
            scale: 3.,
            scale_axes: Vec3::ONE,
            interpolation: Interpolation::Linear,
        };
        sequence.key(0, 12, start)?;
        sequence.key(2, 12, start)?;
        sequence.key(2, 36, end)?;
        assert_eq!(sequence.sample(2, 0), Some(start));
        assert_eq!(sequence.sample(2, 24), Some(start.lerp(end, 0.5)));
        assert_eq!(sequence.sample(2, 100), Some(end));
        sequence.actor_removed(0);
        assert!(sequence.sample(0, 12).is_none());
        assert_eq!(sequence.sample(1, 36), Some(end));
        assert!(sequence.validate(&[]).is_err());
        sequence.key(1, 36, start)?;
        assert_eq!(sequence.sample(1, 36), Some(start));
        Ok(())
    }

    #[test]
    fn spline_rail_passes_through_keys_and_smooths_a_corner() -> Result<()> {
        let point = |x, z| Pose { position: Vec3::new(x, 0., z), rotation: Vec3::ZERO,
            scale: 1., scale_axes: Vec3::ONE, interpolation: Interpolation::Spline };
        let mut seq = Sequence::default();
        seq.tracks.insert(0, [(0, point(-2., 0.)), (10, point(0., 2.)), (20, point(2., 0.))].into());
        let sample = |seq: &Sequence, frame| seq.sample_subframe(0, frame).unwrap().position;
        assert_eq!(sample(&seq, 10.), point(0., 2.).position);
        assert!(sample(&seq, 5.).abs_diff_eq(Vec3::new(-1., 0., 1.25), 1e-6));
        let a = sample(&seq, 9.99);
        let b = sample(&seq, 10.);
        let c = sample(&seq, 10.01);
        assert!((a + c - 2. * b).length() < 1e-4);
        assert_eq!(sample(&seq, 0.), point(-2., 0.).position);
        assert_eq!(sample(&seq, 100.), point(2., 0.).position);
        let reopened: Sequence = serde_json::from_str(&serde_json::to_string(&seq)?)?;
        assert_eq!(sample(&reopened, 12.5), sample(&seq, 12.5));
        assert!(seq.set_interpolation(0, 10, Interpolation::Hold));
        assert_eq!(sample(&seq, 18.), point(0., 2.).position);
        Ok(())
    }

    #[test]
    fn constant_speed_rail_keeps_knots_and_evenly_spaces_subframes() -> Result<()> {
        let pose = |x, z, yaw| Pose {
            position: Vec3::new(x, 1., z),
            rotation: Vec3::new(0., yaw, 0.),
            scale: 1.,
            scale_axes: Vec3::ONE,
            interpolation: Interpolation::Spline,
        };
        let mut seq = Sequence::default();
        seq.tracks.insert(0, [(0, pose(-2., 5., 0.)), (10, pose(0., 7., 60.)), (20, pose(2., 5., 90.))].into());
        let sample = |s: &Sequence, f| s.sample_subframe(0, f).unwrap();
        let spread = |s: &Sequence| {
            let distances = (0..20).map(|i| sample(s, i as f32 * 0.5).position
                .distance(sample(s, (i + 1) as f32 * 0.5).position));
            let (lo, hi) = distances.fold((f32::MAX, 0_f32), |(lo, hi), d| (lo.min(d), hi.max(d)));
            hi / lo - 1.
        };
        let legacy = spread(&seq);
        assert!(seq.set_interpolation(0, 0, Interpolation::SplineConstantSpeed));
        let steady = spread(&seq);
        assert!(steady < 0.03 && steady * 5. < legacy, "legacy={legacy}, steady={steady}");
        assert_eq!(sample(&seq, 0.).position, pose(-2., 5., 0.).position);
        assert_eq!(sample(&seq, 10.).position, pose(0., 7., 60.).position);
        assert_eq!(sample(&seq, 2.5).rotation.y, 15.);
        let reopened: Sequence = serde_json::from_slice(&serde_json::to_vec(&seq)?)?;
        assert_eq!(sample(&reopened, 7.75), sample(&seq, 7.75));
        seq.key(0, 5, sample(&seq, 5.))?;
        assert_eq!(seq.tracks[&0][&5].interpolation, Interpolation::SplineConstantSpeed);
        assert_eq!(rail_distance_parameter(0.3, Vec3::ZERO, |_| Vec3::ZERO), 0.3);
        Ok(())
    }

    #[test]
    fn transform_interpolation_round_trips_and_samples_between_frames() -> Result<()> {
        let mut seq: Sequence = serde_json::from_str(
            r#"{"fps":24,"tracks":{"0":{"0":{"position":[0,0,0],"rotation":[0,0,0],"scale":1},"8":{"position":[8,0,0],"rotation":[0,80,0],"scale":9}}}}"#,
        )?;
        assert_eq!(seq.sample_subframe(0, 2.5).unwrap().position.x, 2.5);
        assert!(seq.set_interpolation(0, 0, Interpolation::Hold));
        assert_eq!(seq.sample_subframe(0, 7.99).unwrap().position.x, 0.);
        assert_eq!(seq.sample(0, 8).unwrap().position.x, 8.);
        let pose = seq.sample_subframe(0, 2.5).unwrap();
        seq.key(0, 0, pose)?;
        assert_eq!(seq.tracks[&0][&0].interpolation, Interpolation::Hold);
        assert!(seq.set_interpolation(0, 0, Interpolation::EaseInOut));
        assert!(!seq.set_interpolation(0, 1, Interpolation::Hold));
        let loaded: Sequence = serde_json::from_slice(&serde_json::to_vec(&seq)?)?;
        let early = loaded.sample_subframe(0, 1.).unwrap();
        assert_eq!(early.position.x, 0.34375);
        assert_eq!(early.rotation.y, 3.4375);
        assert_eq!(early.scale, 1.34375);
        assert_eq!(loaded.sample(0, 8).unwrap().position.x, 8.);
        Ok(())
    }

    #[test]
    fn camera_cuts_validate_retime_and_remap_without_changing_other_bindings() -> Result<()> {
        use crate::project::{Project, SceneActorKind};
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let prop = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let wide = project.place_scene_actor(SceneActorKind::Camera, Vec3::ZERO)?;
        let close = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        let mut sequence: Sequence = serde_json::from_str(r#"{"fps":24,"tracks":{}}"#)?;
        assert!(sequence.camera_cuts().is_empty(), "legacy manifest");
        assert!(sequence.set_cut(0, prop, &project.actors).is_err());
        assert!(sequence.set_cut(0, close + 1, &project.actors).is_err());
        assert!(sequence
            .set_cut(DEFAULT_LAST_FRAME + 1, close, &project.actors)
            .is_err());
        sequence.set_cut(12, wide, &project.actors)?;
        sequence.set_cut(72, close, &project.actors)?;
        assert_eq!(sequence.cut_at(11), None);
        assert_eq!(sequence.cut_at(12), Some(wide));
        assert_eq!(sequence.cut_at(71), Some(wide));
        assert_eq!(sequence.cut_at(72), Some(close));
        assert!(!sequence.move_cut(72, 12));
        assert!(sequence.move_cut(72, 80));
        assert_eq!(sequence.cut_at(79), Some(wide));
        assert_eq!(sequence.cut_at(80), Some(close));
        sequence.set_cut(80, wide, &project.actors)?;
        assert_eq!(sequence.cut_at(80), Some(wide));
        assert!(sequence.remove_cut(80));
        sequence.set_cut(80, close, &project.actors)?;

        sequence.actor_removed(prop);
        project.actors.remove(prop);
        assert_eq!(sequence.cut_at(DEFAULT_LAST_FRAME), Some(close - 1));
        sequence.actor_removed(wide - 1);
        project.actors.remove(wide - 1);
        assert_eq!(sequence.cut_at(79), None);
        assert_eq!(sequence.cut_at(80), Some(0));
        sequence.validate(&project.actors)?;

        let bad: Sequence =
            serde_json::from_str(r#"{"fps":24,"tracks":{},"camera_cuts":{"240":0}}"#)?;
        assert!(bad.validate(&project.actors).is_err());
        let bad: Sequence =
            serde_json::from_str(r#"{"fps":24,"tracks":{},"camera_cuts":{"0":4}}"#)?;
        assert!(bad.validate(&project.actors).is_err());
        Ok(())
    }

    #[test]
    fn stop_loop_and_step_on_whole_frames() {
        let mut t = Transport {
            frame: DEFAULT_LAST_FRAME.into(),
            playing: true,
            looping: false,
            ..Transport::default()
        };
        t.tick(0.125, 24);
        assert_eq!(t.frame(), DEFAULT_LAST_FRAME);
        assert!(!t.playing);
        t.looping = true;
        t.playing = true;
        t.tick(0.125, 24);
        assert_eq!(t.frame(), 2);
        assert!(t.playing);
        t.seek(24);
        assert_eq!(t.frame(), 24);
        assert!(!t.playing);
        t.shuttle(-1);
        t.tick(0.125, 24);
        assert_eq!(t.frame(), 21);
        t.shuttle(-1);
        t.tick(0.125, 24);
        assert_eq!(t.frame(), 15);
        t.shuttle(1);
        t.shuttle(1);
        assert!(!t.playing);
        t.play();
        t.tick(0.125, 24);
        assert_eq!(t.frame(), 18);
    }
}

#[cfg(test)]
#[test]
fn shot_edit_keeps_source_times_when_reordered() -> anyhow::Result<()> {
    let mut seq = Sequence::default();
    let a = Shot { name: "A".into(), first: 4, last: 7 };
    let b = Shot { name: "B".into(), first: 80, last: 84 };
    let c = Shot { name: "C".into(), first: 110, last: 110 };
    seq.set_shots(vec![a.clone(), b.clone(), c.clone()])?;
    assert_eq!(seq.shot_edit_end(), Some(9));
    assert_eq!(seq.shot_at(3).unwrap().source, 7);
    assert_eq!(seq.shot_at(4).unwrap().source, 80);
    seq.set_shots(vec![c.clone(), a, b])?;
    assert_eq!(seq.shot_at(0).unwrap().source, 110);
    assert_eq!(seq.shot_at(1).unwrap().source, 4);
    assert_eq!(seq.shot_at(5).unwrap().source, 80);
    assert_eq!(seq.shot_at(10), None);
    assert!(seq.set_duration(100, &[]).is_err());
    assert!(seq.set_shots(vec![Shot { last: u32::MAX, ..c }]).is_err());
    let legacy = serde_json::to_string(&Sequence::default())?;
    assert!(!legacy.contains("shots"));
    let reopened: Sequence = serde_json::from_str(&serde_json::to_string(&seq)?)?;
    reopened.validate(&[])?;
    assert_eq!(reopened.shots(), seq.shots());
    Ok(())
}

#[test]
fn dense_minute_transform_tracks_survive_project_save_and_keep_cut_boundaries() -> Result<()> {
    use crate::project::{Project, SceneActorKind};
    let folder = tempfile::tempdir()?;
    let mut project = Project::open(folder.path())?;
    let subjects: Vec<_> = (0..3).map(|_| project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO))
        .collect::<Result<_>>()?;
    let wide = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Y * 4.)?;
    let close = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Y * 2.)?;
    project.sequence.set_duration(1440, &project.actors)?;
    for &subject in &subjects {
        for frame in 0..1440 {
            let mut pose = Pose::capture(&project.actors[subject]);
            pose.position.x = frame as f32 / 24.;
            pose.rotation.x = frame as f32 * 95.;
            project.sequence.key(subject, frame, pose)?;
        }
    }
    project.sequence.set_cut(0, wide, &project.actors)?;
    project.sequence.set_cut(720, close, &project.actors)?;
    project.save()?;
    let reopened = Project::open(folder.path())?;
    assert_eq!(reopened.sequence.cut_at(719), Some(wide));
    assert_eq!(reopened.sequence.cut_at(720), Some(close));
    for subject in subjects {
        let sample = reopened.sequence.sample_subframe(subject, 719.5).unwrap();
        assert!((sample.position.x - 719.5 / 24.).abs() < 1e-4);
        assert_eq!(sample.rotation.x, 719.5 * 95.);
        assert!(reopened.sequence.sample(subject, 1439).is_some());
    }
    Ok(())
}
