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
pub(crate) const MAX_KEYS: usize = 16_384;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LensKeys {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focal: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ortho_height: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub focus: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aperture: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exposure: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shake_amplitude: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shake_rotation: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shake_frequency: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_contrast: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_saturation: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_vignette: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_film_grain: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_bloom: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_bloom_threshold: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_lens_flare: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_lens_flare_threshold: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_chromatic_aberration: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_temperature: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_tint: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_gamma: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_sharpen: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub post_lens_distortion: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crane_mast: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crane_boom_length: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crane_boom_yaw: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crane_boom_pitch: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crane_head_yaw: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub crane_head_pitch: BTreeMap<u32, f32>,
}
impl LensKeys {
    pub(crate) fn is_empty(&self) -> bool {
        self.focal.is_empty()
            && self.ortho_height.is_empty()
            && self.focus.is_empty()
            && self.aperture.is_empty()
            && self.exposure.is_empty()
            && self.shake_amplitude.is_empty()
            && self.shake_rotation.is_empty()
            && self.shake_frequency.is_empty()
            && self.post_contrast.is_empty()
            && self.post_saturation.is_empty()
            && self.post_vignette.is_empty()
            && self.post_film_grain.is_empty()
            && self.post_bloom.is_empty()
            && self.post_bloom_threshold.is_empty()
            && self.post_lens_flare.is_empty()
            && self.post_lens_flare_threshold.is_empty()
            && self.post_chromatic_aberration.is_empty()
            && self.post_temperature.is_empty()
            && self.post_tint.is_empty()
            && self.post_gamma.is_empty()
            && self.post_sharpen.is_empty()
            && self.post_lens_distortion.is_empty()
            && self.crane_mast.is_empty()
            && self.crane_boom_length.is_empty()
            && self.crane_boom_yaw.is_empty()
            && self.crane_boom_pitch.is_empty()
            && self.crane_head_yaw.is_empty()
            && self.crane_head_pitch.is_empty()
    }
    /// Every keyed track, for frame-limit checks and timeline rows.
    pub(crate) fn tracks(&self) -> [(&'static str, &BTreeMap<u32, f32>); 28] {
        [
            ("Focal Length", &self.focal),
            ("Ortho Height", &self.ortho_height),
            ("Focus Distance", &self.focus),
            ("Aperture", &self.aperture),
            ("Exposure", &self.exposure),
            ("Shake Amplitude", &self.shake_amplitude),
            ("Shake Rotation", &self.shake_rotation),
            ("Shake Frequency", &self.shake_frequency),
            ("Contrast", &self.post_contrast),
            ("Saturation", &self.post_saturation),
            ("Vignette", &self.post_vignette),
            ("Film Grain", &self.post_film_grain),
            ("Bloom", &self.post_bloom),
            ("Bloom Threshold", &self.post_bloom_threshold),
            ("Lens Flare", &self.post_lens_flare),
            ("Flare Threshold", &self.post_lens_flare_threshold),
            ("Chromatic Aberration", &self.post_chromatic_aberration),
            ("Temperature", &self.post_temperature),
            ("Tint", &self.post_tint),
            ("Gamma", &self.post_gamma),
            ("Sharpen", &self.post_sharpen),
            ("Lens Distortion", &self.post_lens_distortion),
            ("Crane Mast", &self.crane_mast),
            ("Crane Boom Length", &self.crane_boom_length),
            ("Crane Boom Yaw", &self.crane_boom_yaw),
            ("Crane Boom Pitch", &self.crane_boom_pitch),
            ("Crane Head Yaw", &self.crane_head_yaw),
            ("Crane Head Pitch", &self.crane_head_pitch),
        ]
    }
    /// Visit every lens lane, including post effects. The exhaustive pattern
    /// makes new lanes an explicit decision for authoring tools.
    pub(crate) fn try_each_track_mut<E>(
        &mut self,
        mut visit: impl FnMut(&'static str, &mut BTreeMap<u32, f32>) -> Result<(), E>,
    ) -> Result<(), E> {
        let Self {
            focal,
            ortho_height,
            focus,
            aperture,
            exposure,
            shake_amplitude,
            shake_rotation,
            shake_frequency,
            post_contrast,
            post_saturation,
            post_vignette,
            post_film_grain,
            post_bloom,
            post_bloom_threshold,
            post_lens_flare,
            post_lens_flare_threshold,
            post_chromatic_aberration,
            post_temperature,
            post_tint,
            post_gamma,
            post_sharpen,
            post_lens_distortion,
            crane_mast,
            crane_boom_length,
            crane_boom_yaw,
            crane_boom_pitch,
            crane_head_yaw,
            crane_head_pitch,
        } = self;
        visit("Focal Length", focal)?;
        visit("Ortho Height", ortho_height)?;
        visit("Focus Distance", focus)?;
        visit("Aperture", aperture)?;
        visit("Exposure", exposure)?;
        visit("Shake Amplitude", shake_amplitude)?;
        visit("Shake Rotation", shake_rotation)?;
        visit("Shake Frequency", shake_frequency)?;
        visit("Contrast", post_contrast)?;
        visit("Saturation", post_saturation)?;
        visit("Vignette", post_vignette)?;
        visit("Film Grain", post_film_grain)?;
        visit("Bloom", post_bloom)?;
        visit("Bloom Threshold", post_bloom_threshold)?;
        visit("Lens Flare", post_lens_flare)?;
        visit("Flare Threshold", post_lens_flare_threshold)?;
        visit("Chromatic Aberration", post_chromatic_aberration)?;
        visit("Temperature", post_temperature)?;
        visit("Tint", post_tint)?;
        visit("Gamma", post_gamma)?;
        visit("Sharpen", post_sharpen)?;
        visit("Lens Distortion", post_lens_distortion)?;
        visit("Crane Mast", crane_mast)?;
        visit("Crane Boom Length", crane_boom_length)?;
        visit("Crane Boom Yaw", crane_boom_yaw)?;
        visit("Crane Boom Pitch", crane_boom_pitch)?;
        visit("Crane Head Yaw", crane_head_yaw)?;
        visit("Crane Head Pitch", crane_head_pitch)?;
        Ok(())
    }
    pub(crate) fn valid(&self) -> bool {
        [
            (&self.focal, 1. ..=2000.),
            (&self.ortho_height, 0.01..=100_000.),
            (&self.focus, 0.01..=10_000.),
            (&self.aperture, 0.7..=64.),
            (&self.exposure, crate::project::CAMERA_EXPOSURE_RANGE),
            (&self.shake_amplitude, 0. ..=2.),
            (&self.shake_rotation, 0. ..=30.),
            (&self.shake_frequency, 0.01..=20.),
            (&self.post_contrast, 0.25..=4.),
            (&self.post_saturation, 0. ..=4.),
            (&self.post_vignette, 0. ..=2.),
            (&self.post_film_grain, 0. ..=2.),
            (&self.post_bloom, 0. ..=8.),
            (&self.post_bloom_threshold, 0.01..=64.),
            (&self.post_lens_flare, 0. ..=4.),
            (&self.post_lens_flare_threshold, 0.01..=64.),
            (&self.post_chromatic_aberration, 0. ..=1.),
            (&self.post_temperature, -1. ..=1.),
            (&self.post_tint, -1. ..=1.),
            (&self.post_gamma, 0.1..=4.),
            (&self.post_sharpen, 0. ..=1.),
            (&self.post_lens_distortion, -1. ..=1.),
            (&self.crane_mast, 0. ..=100.),
            (&self.crane_boom_length, 0.05..=100.),
            (&self.crane_boom_yaw, -360. ..=360.),
            (&self.crane_boom_pitch, -85. ..=85.),
            (&self.crane_head_yaw, -180. ..=180.),
            (&self.crane_head_pitch, -85. ..=85.),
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
        if settings.orthographic_height_m.is_some() {
            if let Some(height) = Self::sample(&self.ortho_height, frame) {
                settings.orthographic_height_m = Some(height);
            }
        }
        if let Some(focus) = Self::sample(&self.focus, frame) {
            settings.focus_distance = focus;
        }
        if let Some(aperture) = Self::sample(&self.aperture, frame) {
            settings.aperture = aperture;
        }
        if let Some(ev) = Self::sample(&self.exposure, frame) {
            settings.exposure_ev = Some(ev);
        }
        let has_post = [
            &self.post_contrast,
            &self.post_saturation,
            &self.post_vignette,
            &self.post_film_grain,
            &self.post_bloom,
            &self.post_bloom_threshold,
            &self.post_lens_flare,
            &self.post_lens_flare_threshold,
            &self.post_chromatic_aberration,
            &self.post_temperature,
            &self.post_tint,
            &self.post_gamma,
            &self.post_sharpen,
            &self.post_lens_distortion,
        ]
        .iter()
        .any(|keys| !keys.is_empty());
        if has_post {
            let mut post = settings.post.unwrap_or_default();
            macro_rules! keyed {
                ($keys:expr, $field:ident) => {
                    if let Some(value) = Self::sample(&$keys, frame) {
                        post.$field = Some(value);
                    }
                };
            }
            keyed!(self.post_contrast, contrast);
            keyed!(self.post_saturation, saturation);
            keyed!(self.post_vignette, vignette);
            keyed!(self.post_film_grain, film_grain);
            keyed!(self.post_bloom, bloom);
            keyed!(self.post_bloom_threshold, bloom_threshold);
            keyed!(self.post_lens_flare, lens_flare);
            keyed!(self.post_lens_flare_threshold, lens_flare_threshold);
            keyed!(self.post_chromatic_aberration, chromatic_aberration);
            keyed!(self.post_temperature, temperature);
            keyed!(self.post_tint, tint);
            keyed!(self.post_gamma, gamma);
            keyed!(self.post_sharpen, sharpen);
            keyed!(self.post_lens_distortion, lens_distortion);
            settings.post = Some(post);
        }
        let has_shake = !self.shake_amplitude.is_empty()
            || !self.shake_rotation.is_empty()
            || !self.shake_frequency.is_empty();
        if has_shake {
            // A camera without a static shake block starts neutral so keying
            // only rotation does not silently introduce default eye sway.
            let mut shake = settings.shake.unwrap_or(crate::project::CameraShake {
                amplitude_m: 0.,
                rotation_deg: 0.,
                ..Default::default()
            });
            if let Some(value) = Self::sample(&self.shake_amplitude, frame) {
                shake.amplitude_m = value;
            }
            if let Some(value) = Self::sample(&self.shake_rotation, frame) {
                shake.rotation_deg = value;
            }
            if let Some(value) = Self::sample(&self.shake_frequency, frame) {
                shake.frequency_hz = value;
            }
            settings.shake = Some(shake);
        }
        let has_crane = !self.crane_mast.is_empty()
            || !self.crane_boom_length.is_empty()
            || !self.crane_boom_yaw.is_empty()
            || !self.crane_boom_pitch.is_empty()
            || !self.crane_head_yaw.is_empty()
            || !self.crane_head_pitch.is_empty();
        if has_crane {
            let mut crane = settings.crane.unwrap_or_default();
            if let Some(value) = Self::sample(&self.crane_mast, frame) {
                crane.mast_height_m = value;
            }
            if let Some(value) = Self::sample(&self.crane_boom_length, frame) {
                crane.boom_length_m = value;
            }
            if let Some(value) = Self::sample(&self.crane_boom_yaw, frame) {
                crane.boom_yaw_deg = value;
            }
            if let Some(value) = Self::sample(&self.crane_boom_pitch, frame) {
                crane.boom_pitch_deg = value;
            }
            if let Some(value) = Self::sample(&self.crane_head_yaw, frame) {
                crane.head_yaw_deg = value;
            }
            if let Some(value) = Self::sample(&self.crane_head_pitch, frame) {
                crane.head_pitch_deg = value;
            }
            settings.crane = Some(crane);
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
    Bezier,
    Spline,
    SplineConstantSpeed,
    SmoothMotion,
}

impl Interpolation {
    fn is_linear(&self) -> bool {
        *self == Self::Linear
    }

    pub(crate) fn is_spline(self) -> bool {
        matches!(self, Self::Spline | Self::SplineConstantSpeed | Self::SmoothMotion)
    }

    fn weight(self, t: f32) -> f32 {
        match self {
            Self::Linear | Self::Spline | Self::SplineConstantSpeed | Self::SmoothMotion => t,
            Self::Hold => 0.,
            Self::EaseInOut | Self::Bezier => t * t * (3. - 2. * t),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TangentMode {
    #[default]
    Auto,
    User,
    Break,
    Flat,
    Linear,
    Constant,
}

impl TangentMode {
    pub(crate) const ALL: [Self; 6] = [
        Self::Auto,
        Self::User,
        Self::Break,
        Self::Flat,
        Self::Linear,
        Self::Constant,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::User => "User (Aligned)",
            Self::Break => "Break (Free)",
            Self::Flat => "Flat",
            Self::Linear => "Linear",
            Self::Constant => "Constant (Step)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyTangent {
    pub mode: TangentMode,
    pub in_slope: f32,
    pub in_weight: f32,
    pub out_slope: f32,
    pub out_weight: f32,
}

impl Default for KeyTangent {
    fn default() -> Self {
        Self {
            mode: TangentMode::Auto,
            in_slope: 0.,
            in_weight: 1. / 3.,
            out_slope: 0.,
            out_weight: 1. / 3.,
        }
    }
}

impl KeyTangent {
    pub(crate) fn valid(self) -> bool {
        self.in_slope.is_finite()
            && self.out_slope.is_finite()
            && self.in_weight.is_finite()
            && self.out_weight.is_finite()
            && (0.01..=0.98).contains(&self.in_weight)
            && (0.01..=0.98).contains(&self.out_weight)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InfinityMode {
    #[default]
    Constant,
    Linear,
    Cycle,
    CycleWithOffset,
    Oscillate,
}

impl InfinityMode {
    pub(crate) const ALL: [Self; 5] = [
        Self::Constant,
        Self::Linear,
        Self::Cycle,
        Self::CycleWithOffset,
        Self::Oscillate,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Constant => "Constant",
            Self::Linear => "Linear",
            Self::Cycle => "Cycle",
            Self::CycleWithOffset => "Cycle with Offset",
            Self::Oscillate => "Oscillate",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceEventAction {
    #[default]
    LogMessage,
    ShowActor,
    HideActor,
    ToggleVisibility,
    ConsoleCommand,
    TriggerBlueprint,
}

impl SequenceEventAction {
    pub(crate) const ALL: [Self; 6] = [
        Self::LogMessage,
        Self::ShowActor,
        Self::HideActor,
        Self::ToggleVisibility,
        Self::ConsoleCommand,
        Self::TriggerBlueprint,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::LogMessage => "Log Message",
            Self::ShowActor => "Show Actor",
            Self::HideActor => "Hide Actor",
            Self::ToggleVisibility => "Toggle Visibility",
            Self::ConsoleCommand => "Console Command",
            Self::TriggerBlueprint => "Trigger Blueprint",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceEvent {
    pub name: String,
    #[serde(default)]
    pub action: SequenceEventAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arg: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GenlockSource {
    #[default]
    Internal,
    AudioClock,
    ExternalSync,
}

impl GenlockSource {
    pub(crate) const ALL: [Self; 3] = [Self::Internal, Self::AudioClock, Self::ExternalSync];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Internal => "Internal Quartz",
            Self::AudioClock => "Audio Master Clock",
            Self::ExternalSync => "External Genlock Pulse",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TimecodeConfig {
    pub start_frame_offset: i64,
    pub drop_frame: bool,
    pub genlock_source: GenlockSource,
    pub genlock_hz: f32,
}

impl Default for TimecodeConfig {
    fn default() -> Self {
        Self {
            start_frame_offset: 0,
            drop_frame: false,
            genlock_source: GenlockSource::Internal,
            genlock_hz: 24.,
        }
    }
}

impl TimecodeConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid(self) -> bool {
        self.genlock_hz.is_finite() && (12. ..=240.).contains(&self.genlock_hz)
    }

    pub fn format_smpte(self, frame: u32, fps: u32) -> String {
        let rate = i64::from(fps.max(1));
        let total = (i64::from(frame) + self.start_frame_offset).max(0);
        let frames_per_min = rate * 60;
        let frames_per_hour = frames_per_min * 60;
        let h = (total / frames_per_hour) % 24;
        let rem = total % frames_per_hour;
        let m = rem / frames_per_min;
        let rem = rem % frames_per_min;
        let s = rem / rate;
        let f = rem % rate;
        let sep = if self.drop_frame { ';' } else { ':' };
        format!("{h:02}:{m:02}:{s:02}{sep}{f:02}")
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
    pub(crate) fn channel(self, ch: usize) -> f32 {
        match ch {
            0 => self.position.x,
            1 => self.position.y,
            2 => self.position.z,
            3 => self.rotation.x,
            4 => self.rotation.y,
            5 => self.rotation.z,
            _ => self.scale,
        }
    }

    pub(crate) fn set_channel(&mut self, ch: usize, value: f32) {
        match ch {
            0 => self.position.x = value,
            1 => self.position.y = value,
            2 => self.position.z = value,
            3 => self.rotation.x = value,
            4 => self.rotation.y = value,
            5 => self.rotation.z = value,
            _ => self.scale = value,
        }
    }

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

    /// Weighted cubic Bezier spline in frame time matching Blender/Maya/UE5 weighted handles.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_weighted_bezier(
        dt: f32,
        t: f32,
        v0: f32,
        out_slope: f32,
        out_w: f32,
        v1: f32,
        in_slope: f32,
        in_w: f32,
    ) -> f32 {
        let w0 = out_w.clamp(0.01, 0.98);
        let w1 = in_w.clamp(0.01, 0.98);
        let p0 = v0;
        let p1 = v0 + out_slope * dt * w0;
        let p2 = v1 - in_slope * dt * w1;
        let p3 = v1;
        // Solve normalized cubic x(u) = 3(1-u)^2 u w0 + 3(1-u)u^2(1-w1) + u^3 = t via Newton-Raphson.
        let mut u = t.clamp(0., 1.);
        for _ in 0..5 {
            let om = 1. - u;
            let x = 3. * om * om * u * w0 + 3. * om * u * u * (1. - w1) + u * u * u;
            let dx = 3. * om * om * w0
                + 6. * om * u * (1. - w1 - w0)
                + 3. * u * u * w1;
            if dx.abs() < 1e-6 {
                break;
            }
            u = (u - (x - t) / dx).clamp(0., 1.);
        }
        let om = 1. - u;
        om * om * om * p0 + 3. * om * om * u * p1 + 3. * om * u * u * p2 + u * u * u * p3
    }
}

/// Shape-preserving cubic Hermite in frame time.
fn track_curve(previous: Option<(u32, Pose)>, (lo, a): (u32, Pose),
               (hi, b): (u32, Pose), next: Option<(u32, Pose)>,
               value: impl Fn(Pose) -> Vec3, stop_ends: bool) -> impl Fn(f32) -> Vec3 {
    let h = (hi - lo) as f32;
    let (start, end) = (value(a), value(b));
    let slope = (end - start) / h;
    let outer = if stop_ends { Vec3::ZERO } else { slope };
    let slope_at = |left: Vec3, left_dt: f32, right: Vec3, right_dt: f32| {
        let w1 = 2. * right_dt + left_dt;
        let w2 = right_dt + 2. * left_dt;
        Vec3::from_array(std::array::from_fn(|axis| {
            let (a, b) = (left[axis], right[axis]);
            if a * b > 0. { (w1 + w2) / (w1 / a + w2 / b) } else { 0. }
        }))
    };
    let left = previous.map_or(outer, |(f, p)| match p.interpolation {
        Interpolation::Hold | Interpolation::EaseInOut => Vec3::ZERO,
        _ => {
            let dt = (lo - f) as f32;
            slope_at((start - value(p)) / dt, dt, slope, h)
        }
    });
    let right = next.map_or(outer, |(f, p)| match b.interpolation {
        Interpolation::Hold | Interpolation::EaseInOut => Vec3::ZERO,
        _ => {
            let dt = (f - hi) as f32;
            slope_at(slope, h, (value(p) - end) / dt, dt)
        }
    });
    move |t: f32| {
        let t2 = t * t;
        let t3 = t2 * t;
        let p = start + (end - start) * (3. * t2 - 2. * t3)
            + left * (h * (t3 - 2. * t2 + t))
            + right * (h * (t3 - t2));
        p.clamp(start.min(end), start.max(end))
    }
}

fn rail_curve(previous: Option<(u32, Pose)>, a: (u32, Pose), b: (u32, Pose),
              next: Option<(u32, Pose)>) -> impl Fn(f32) -> Vec3 {
    track_curve(previous, a, b, next, |pose| pose.position, false)
}

fn rail_position(previous: Option<(u32, Pose)>, a: (u32, Pose), b: (u32, Pose),
                 next: Option<(u32, Pose)>, t: f32) -> Vec3 {
    let point = rail_curve(previous, a, b, next);
    if a.1.interpolation == Interpolation::SplineConstantSpeed {
        point(rail_distance_parameter(t, a.1.position, &point))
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
    let cumulative = rail_arc_lengths(start, point);
    let length = cumulative[RAIL_ARC_STEPS];
    if !length.is_finite() || length <= f32::EPSILON {
        return t;
    }
    let distance = t * length;
    let upper = cumulative.partition_point(|s| *s <= distance).min(RAIL_ARC_STEPS);
    let lower = upper.saturating_sub(1);
    let along = cumulative[upper] - cumulative[lower];
    let offset = if along > 0. { (distance - cumulative[lower]) / along } else { 0. };
    (lower as f32 + offset) / RAIL_ARC_STEPS as f32
}

const RAIL_ARC_STEPS: usize = 32;

fn rail_arc_lengths(start: Vec3, point: impl Fn(f32) -> Vec3) -> [f32; RAIL_ARC_STEPS + 1] {
    let mut cumulative = [0.; RAIL_ARC_STEPS + 1];
    let mut previous = start;
    for i in 1..=RAIL_ARC_STEPS {
        let p = point(i as f32 / RAIL_ARC_STEPS as f32);
        cumulative[i] = cumulative[i - 1] + p.distance(previous);
        previous = p;
    }
    cumulative
}

/// Fit integer Transform key times to distance within each moving rail run.
/// Authored stationary/hold spans and run endpoints separate independent moves.
pub(crate) fn retime_camera_rail(keys: &mut BTreeMap<u32, Pose>) -> bool {
    let mut knots: Vec<_> = keys.iter().map(|(&f, &pose)| (f, pose)).collect();
    let count = knots.len().saturating_sub(1);
    let moves: Vec<_> = knots.windows(2).map(|p|
        p[0].1.interpolation != Interpolation::Hold && p[0].1.position != p[1].1.position
    ).collect();
    for i in 0..count {
        if moves[i] {
            knots[i].1.interpolation = Interpolation::SplineConstantSpeed;
        }
    }
    let mut start = 0;
    while start < count {
        if !moves[start] {
            start += 1;
            continue;
        }
        let end = start + 1 + moves[(start + 1)..].iter().take_while(|&&m| m).count();
        let (first, last) = (knots[start].0, knots[end].0);
        // Tangents depend on frame spacing. Re-measure after retiming so
        // curved, differently spaced knots approach the same average speed.
        if end > start + 1 {
            for _ in 0..6 {
                let mut distances = Vec::with_capacity(end - start + 1);
                distances.push(0.);
                for i in start..end {
                    let point = rail_curve(i.checked_sub(1).map(|p| knots[p]), knots[i], knots[i + 1], knots.get(i + 2).copied());
                    distances.push(distances[i - start] + rail_arc_lengths(knots[i].1.position, point)[RAIL_ARC_STEPS]);
                }
                let total = distances[end - start];
                if !total.is_finite() || total <= f32::EPSILON {
                    break;
                }
                let mut changed = false;
                let mut previous = first;
                for i in (start + 1)..end {
                    let desired = first + ((last - first) as f32 * distances[i - start] / total).round() as u32;
                    // Frame quantization must not remove, overlap or reorder keys.
                    let frame = desired.clamp(previous + 1, last - (end - i) as u32);
                    changed |= frame != knots[i].0;
                    knots[i].0 = frame;
                    previous = frame;
                }
                if !changed {
                    break;
                }
            }
        }
        start = end;
    }
    if knots.iter().copied().eq(keys.iter().map(|(&f, &pose)| (f, pose))) {
        return false;
    }
    *keys = knots.into_iter().collect();
    true
}

#[path = "shot_sequence.rs"]
mod shot_sequence;
pub(crate) use shot_sequence::{Shot, ShotEditMap, ShotTake, ShotTime, MAX_SPEED, MAX_TAKES, MIN_SPEED};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) skeletons: Vec<crate::skeleton::Skeleton>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) socket_attachments: BTreeMap<usize, crate::skeleton::LiveSocket>,
    pub fps: u32,
    #[serde(default = "default_duration", skip_serializing_if = "is_default_duration")]
    duration_frames: u32,
    pub tracks: BTreeMap<usize, BTreeMap<u32, Pose>>,
    /// Normalized 0-1 progress along an actor's transform track, measured by
    /// arc length. Non-empty entries replace time-based placement.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rail_tracks: BTreeMap<usize, BTreeMap<u32, f32>>,
    /// Each section runs from its first frame until the next cut or sequence end.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    camera_cuts: BTreeMap<u32, usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<crate::audio::Dialogue>,
    /// Additional independent audio lanes; the primary dialogue remains the mouth-cue anchor.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) audio_layers: Vec<crate::audio::Dialogue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shots: Vec<Shot>,
    #[serde(default, skip_serializing_if = "crate::weather::Settings::is_default")]
    pub(crate) weather: crate::weather::Settings,
    #[serde(default, skip_serializing_if = "crate::season::Season::is_off")]
    pub(crate) season: crate::season::Season,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) environment: Option<crate::environment_probe::Settings>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub curve_tangents: BTreeMap<usize, BTreeMap<u32, [KeyTangent; 7]>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub track_infinity: BTreeMap<usize, [InfinityMode; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub time_dilation: BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<u32, Vec<SequenceEvent>>,
    #[serde(default, skip_serializing_if = "TimecodeConfig::is_default")]
    pub timecode: TimecodeConfig,
}

impl Default for Sequence {
    fn default() -> Self {
        Self {
            fps: 24,
            skeletons: Vec::new(),
            socket_attachments: BTreeMap::new(),
            duration_frames: DEFAULT_DURATION_FRAMES,
            tracks: BTreeMap::new(),
            rail_tracks: BTreeMap::new(),
            camera_cuts: BTreeMap::new(),
            dialogue: None,
            audio_layers: Vec::new(),
            shots: Vec::new(),
            weather: Default::default(),
            season: Default::default(),
            environment: None,
            curve_tangents: BTreeMap::new(),
            track_infinity: BTreeMap::new(),
            time_dilation: BTreeMap::new(),
            events: BTreeMap::new(),
            timecode: TimecodeConfig::default(),
        }
    }
}

impl Sequence {
    /// Index 0 is reserved for the cue-anchored dialogue, even when absent.
    pub(crate) fn audio_sections(&self) -> impl Iterator<Item = (usize, &crate::audio::Dialogue)> + Clone {
        self.dialogue.iter().map(|clip| (0, clip)).chain(
            self.audio_layers.iter().enumerate().map(|(i, clip)| (i + 1, clip)),
        )
    }

    pub(crate) fn audio_section_mut(&mut self, lane: usize) -> Option<&mut crate::audio::Dialogue> {
        if lane == 0 { self.dialogue.as_mut() } else { self.audio_layers.get_mut(lane - 1) }
    }

    pub(crate) fn shots(&self) -> &[Shot] {
        &self.shots
    }

    #[cfg(test)]
    pub(crate) fn shot_at(&self, master: u32) -> Option<ShotTime> {
        self.shot_edit_map().at(master, self.camera_cuts())
    }

    pub(crate) fn shot_edit_map(&self) -> ShotEditMap {
        ShotEditMap::from_shots(&self.shots)
    }

    pub(crate) fn shot_edit_end(&self) -> Option<u32> {
        Shot::edit_len(&self.shots).checked_sub(1)
    }

    pub(crate) fn set_shots(&mut self, shots: Vec<Shot>) -> Result<()> {
        Shot::validate_tree(&shots, self.last_frame())?;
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
                && self.rail_tracks.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                && self.audio_sections().all(|(_, clip)| clip.start <= last)
                && actors.iter().all(|a| {
                    a.playback.is_none_or(|p| p.start_frame <= last)
                        && a.animation_sections.iter().all(|s| s.end <= self.duration_frames)
                        && a.face_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.body_pose_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.face_bone_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.mouth_keys.last_key_value().is_none_or(|(&f, _)| f <= last)
                        && a.foot_keys.values().all(|keys| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                        && a.left_hand_keys.last_key_value().is_none_or(|(&f, _)| f <= last)
                        && a.lens_keys.tracks()
                            .into_iter().all(|(_, keys)| keys.last_key_value().is_none_or(|(&f, _)| f <= last))
                }),
            "Move or remove keys, cuts or clip starts/sections past the new end (frame {last}) first"
        );
        Ok(())
    }

    pub fn validate(&self, actors: &[Actor]) -> Result<()> {
        crate::skeleton::validate(&self.skeletons)?;
        crate::skeleton::validate_live(self, actors)?;
        if let Some(probe) = &self.environment { probe.validate()?; }
        self.validate_duration(actors)?;
        anyhow::ensure!(self.weather.valid(), "Invalid weather settings");
        Shot::validate_tree(&self.shots, self.last_frame())?;
        anyhow::ensure!(Shot::valid_cameras(&self.shots, actors), "A take refers to a missing camera");
        anyhow::ensure!(self.audio_layers.len() <= crate::audio::MAX_AUDIO_LAYERS,
            "Too many audio layers (maximum {})", crate::audio::MAX_AUDIO_LAYERS);
        for (_, clip) in self.audio_sections() {
            clip.validate()?;
        }
        if !RATES.contains(&self.fps)
            || !self.timecode.valid()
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
            || self.rail_tracks.iter().any(|(&actor, keys)| {
                actor >= actors.len()
                    || keys.iter().any(|(&f, &progress)| {
                        f > self.last_frame()
                            || !progress.is_finite()
                            || !(0. ..=1.).contains(&progress)
                    })
            })
            || self.curve_tangents.iter().any(|(&actor, keys)| {
                actor >= actors.len()
                    || keys.iter().any(|(&f, chs)| {
                        f > self.last_frame() || !chs.iter().all(|k| k.valid())
                    })
            })
            || self.time_dilation.iter().any(|(&f, &rate)| {
                f > self.last_frame() || !rate.is_finite() || !(0.05..=8.0).contains(&rate)
            })
            || self.events.iter().any(|(&f, list)| {
                f > self.last_frame()
                    || list.iter().any(|ev| {
                        ev.name.trim().is_empty()
                            || ev.actor.is_some_and(|a| a >= actors.len())
                    })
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

    pub(crate) fn smooth_actor_motion(&mut self, actor: usize) -> bool {
        let Some(keys) = self.tracks.get_mut(&actor).filter(|k| k.len() >= 2) else { return false; };
        let mut changed = false;
        for key in keys.values_mut() {
            if !matches!(key.interpolation, Interpolation::Hold | Interpolation::SmoothMotion) {
                key.interpolation = Interpolation::SmoothMotion;
                changed = true;
            }
        }
        changed
    }

    pub fn time_dilation_at(&self, frame: f32) -> f32 {
        if self.time_dilation.is_empty() {
            return 1.;
        }
        Self::scalar_at(&self.time_dilation, frame)
            .unwrap_or(1.)
            .clamp(0.05, 8.)
    }

    pub fn dilated_frame(&self, display_frame: f32) -> f32 {
        if self.time_dilation.is_empty() || !display_frame.is_finite() || display_frame <= 0. {
            return display_frame.max(0.);
        }
        let target = display_frame.min(MAX_LAST_FRAME as f32);
        let steps = ((target * 4.).ceil() as usize).clamp(1, 16_384);
        let h = target / steps as f32;
        let mut acc = 0.0_f32;
        let mut prev_r = self.time_dilation_at(0.);
        for s in 1..=steps {
            let t = s as f32 * h;
            let cur_r = self.time_dilation_at(t);
            acc += 0.5 * (prev_r + cur_r) * h;
            prev_r = cur_r;
        }
        acc.clamp(0., self.last_frame() as f32)
    }

    pub fn auto_slope(keys: &BTreeMap<u32, Pose>, at: u32, ch: usize) -> f32 {
        let Some(&cur) = keys.get(&at) else {
            return 0.;
        };
        let v = cur.channel(ch);
        let prev = keys.range(..at).next_back().map(|(&f, p)| (f, p.channel(ch)));
        let next = keys
            .range((std::ops::Bound::Excluded(at), std::ops::Bound::Unbounded))
            .next()
            .map(|(&f, p)| (f, p.channel(ch)));
        match (prev, next) {
            (Some((pf, pv)), Some((nf, nv))) if nf > pf => (nv - pv) / (nf - pf) as f32,
            (None, Some((nf, nv))) if nf > at => (nv - v) / (nf - at) as f32,
            (Some((pf, pv)), None) if at > pf => (v - pv) / (at - pf) as f32,
            _ => 0.,
        }
    }

    fn resolve_bezier_segment(
        &self,
        actor: usize,
        keys: &BTreeMap<u32, Pose>,
        lo: u32,
        a: Pose,
        hi: u32,
        b: Pose,
        t: f32,
    ) -> Pose {
        let mut pose = a.lerp(b, t);
        let dt = (hi - lo) as f32;
        let tan_a = self.curve_tangents.get(&actor).and_then(|m| m.get(&lo));
        let tan_b = self.curve_tangents.get(&actor).and_then(|m| m.get(&hi));
        for ch in 0..7 {
            let v0 = a.channel(ch);
            let v1 = b.channel(ch);
            let ka = tan_a.map_or_else(KeyTangent::default, |arr| arr[ch]);
            let kb = tan_b.map_or_else(KeyTangent::default, |arr| arr[ch]);
            if ka.mode == TangentMode::Constant {
                pose.set_channel(ch, v0);
                continue;
            }
            let out_slope = match ka.mode {
                TangentMode::Auto => Self::auto_slope(keys, lo, ch),
                TangentMode::Flat => 0.,
                TangentMode::Linear => (v1 - v0) / dt,
                TangentMode::User | TangentMode::Break => ka.out_slope,
                TangentMode::Constant => 0.,
            };
            let in_slope = match kb.mode {
                TangentMode::Auto => Self::auto_slope(keys, hi, ch),
                TangentMode::Flat => 0.,
                TangentMode::Linear => (v1 - v0) / dt,
                TangentMode::User | TangentMode::Break => kb.in_slope,
                TangentMode::Constant => 0.,
            };
            let val = Pose::eval_weighted_bezier(
                dt,
                t,
                v0,
                out_slope,
                ka.out_weight,
                v1,
                in_slope,
                kb.in_weight,
            );
            pose.set_channel(ch, val);
        }
        pose
    }

    pub fn sample(&self, actor: usize, frame: u32) -> Option<Pose> {
        self.sample_subframe(actor, frame as f32)
    }

    fn eval_track_in_range(&self, actor: usize, keys: &BTreeMap<u32, Pose>, frame: f32) -> Option<Pose> {
        match (
            keys.range(..=frame.floor() as u32).next_back(),
            keys.range(frame.ceil() as u32..).next(),
        ) {
            (Some((&lo, &a)), Some((&hi, &b))) if hi > lo => {
                let t = (frame - lo as f32) / (hi - lo) as f32;
                let mut pose = a.lerp(b, a.interpolation.weight(t));
                if a.interpolation == Interpolation::Bezier {
                    pose = self.resolve_bezier_segment(actor, keys, lo, a, hi, b, t);
                } else if a.interpolation.is_spline() {
                    let previous = keys.range(..lo).next_back().map(|(&f, &p)| (f, p));
                    let next = keys.range((std::ops::Bound::Excluded(hi), std::ops::Bound::Unbounded))
                        .next().map(|(&f, &p)| (f, p));
                    if a.interpolation == Interpolation::SmoothMotion {
                        pose.position = track_curve(previous, (lo, a), (hi, b), next, |k| k.position, true)(t);
                        pose.rotation = track_curve(previous, (lo, a), (hi, b), next, |k| k.rotation, true)(t);
                    } else {
                        pose.position = rail_position(previous, (lo, a), (hi, b), next, t);
                    }
                }
                Some(pose)
            }
            (Some((_, &pose)), _) | (_, Some((_, &pose))) => Some(pose),
            _ => None,
        }
    }

    pub(crate) fn sample_subframe(&self, actor: usize, frame: f32) -> Option<Pose> {
        if !frame.is_finite() {
            return None;
        }
        let frame = frame.clamp(0., self.last_frame() as f32);
        let keys = self.tracks.get(&actor)?;
        let (&first_f, &first_pose) = keys.first_key_value()?;
        let (&last_f, &last_pose) = keys.last_key_value()?;
        let [pre_inf, post_inf] = self.track_infinity.get(&actor).copied().unwrap_or_default();

        let pose = if frame < first_f as f32 && last_f > first_f && pre_inf != InfinityMode::Constant {
            let span = (last_f - first_f) as f32;
            let delta_f = first_f as f32 - frame;
            let cycles = (delta_f / span).ceil();
            match pre_inf {
                InfinityMode::Linear => {
                    let next = keys.iter().nth(1)?;
                    let slope_dt = (*next.0 - first_f) as f32;
                    let mut p = first_pose;
                    for ch in 0..7 {
                        let s = (next.1.channel(ch) - first_pose.channel(ch)) / slope_dt;
                        p.set_channel(ch, first_pose.channel(ch) - s * delta_f);
                    }
                    Some(p)
                }
                InfinityMode::Cycle => {
                    let wrapped = first_f as f32 + (span - (delta_f % span)).rem_euclid(span);
                    self.eval_track_in_range(actor, keys, wrapped)
                }
                InfinityMode::CycleWithOffset => {
                    let wrapped = first_f as f32 + (span - (delta_f % span)).rem_euclid(span);
                    let mut p = self.eval_track_in_range(actor, keys, wrapped)?;
                    for ch in 0..6 {
                        let d = last_pose.channel(ch) - first_pose.channel(ch);
                        p.set_channel(ch, p.channel(ch) - d * cycles);
                    }
                    Some(p)
                }
                InfinityMode::Oscillate => {
                    let rem = delta_f.rem_euclid(span * 2.);
                    let local = if rem <= span { first_f as f32 + rem } else { last_f as f32 - (rem - span) };
                    self.eval_track_in_range(actor, keys, local)
                }
                InfinityMode::Constant => Some(first_pose),
            }
        } else if frame > last_f as f32 && last_f > first_f && post_inf != InfinityMode::Constant {
            let span = (last_f - first_f) as f32;
            let delta_f = frame - last_f as f32;
            let cycles = (delta_f / span).floor() + 1.;
            match post_inf {
                InfinityMode::Linear => {
                    let prev = keys.iter().rev().nth(1)?;
                    let slope_dt = (last_f - *prev.0) as f32;
                    let mut p = last_pose;
                    for ch in 0..7 {
                        let s = (last_pose.channel(ch) - prev.1.channel(ch)) / slope_dt;
                        p.set_channel(ch, last_pose.channel(ch) + s * delta_f);
                    }
                    Some(p)
                }
                InfinityMode::Cycle => {
                    let wrapped = first_f as f32 + delta_f.rem_euclid(span);
                    self.eval_track_in_range(actor, keys, wrapped)
                }
                InfinityMode::CycleWithOffset => {
                    let wrapped = first_f as f32 + delta_f.rem_euclid(span);
                    let mut p = self.eval_track_in_range(actor, keys, wrapped)?;
                    for ch in 0..6 {
                        let d = last_pose.channel(ch) - first_pose.channel(ch);
                        p.set_channel(ch, p.channel(ch) + d * cycles);
                    }
                    Some(p)
                }
                InfinityMode::Oscillate => {
                    let rem = delta_f.rem_euclid(span * 2.);
                    let local = if rem <= span { last_f as f32 - rem } else { first_f as f32 + (rem - span) };
                    self.eval_track_in_range(actor, keys, local)
                }
                InfinityMode::Constant => Some(last_pose),
            }
        } else {
            self.eval_track_in_range(actor, keys, frame)
        }?;
        Some(self.rail_pose(actor, frame, pose))
    }

    /// A keyed 0-1 progress replaces time-based placement along the actor's
    /// transform track: 0 is the first key, 1 the last, measured by arc
    /// length so equal progress means equal travelled distance.
    fn rail_pose(&self, actor: usize, frame: f32, fallback: Pose) -> Pose {
        let Some(progress) = self
            .rail_tracks
            .get(&actor)
            .and_then(|rail| Self::scalar_at(rail, frame))
        else {
            return fallback;
        };
        let Some(keys) = self.tracks.get(&actor).filter(|keys| keys.len() >= 2) else {
            return fallback;
        };
        let keys: Vec<(u32, Pose)> = keys.iter().map(|(&f, &p)| (f, p)).collect();
        let lengths: Vec<f32> = keys
            .windows(2)
            .map(|pair| pair[0].1.position.distance(pair[1].1.position))
            .collect();
        let total: f32 = lengths.iter().sum();
        if !(total > 1e-5) {
            return fallback;
        }
        let mut remaining = progress.clamp(0., 1.) * total;
        for (i, length) in lengths.iter().enumerate() {
            if remaining <= *length || i + 1 == lengths.len() {
                let t = if *length > 1e-6 { (remaining / length).clamp(0., 1.) } else { 0. };
                return keys[i].1.lerp(keys[i + 1].1, t);
            }
            remaining -= length;
        }
        fallback
    }

    fn scalar_at(keys: &BTreeMap<u32, f32>, frame: f32) -> Option<f32> {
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

    /// Set or remove one rail-progress key. The value must be in 0..=1.
    pub fn key_rail(&mut self, actor: usize, frame: u32, progress: Option<f32>) -> bool {
        if frame > self.last_frame() {
            return false;
        }
        let rail = self.rail_tracks.entry(actor).or_default();
        let changed = if let Some(progress) = progress {
            let progress = progress.clamp(0., 1.);
            rail.insert(frame, progress) != Some(progress)
        } else {
            rail.remove(&frame).is_some()
        };
        if rail.is_empty() {
            self.rail_tracks.remove(&actor);
        }
        changed
    }

    pub fn rail_at(&self, actor: usize, frame: f32) -> Option<f32> {
        self.rail_tracks
            .get(&actor)
            .and_then(|rail| Self::scalar_at(rail, frame))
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
        Shot::actor_removed(&mut self.shots, removed);
        self.socket_attachments = std::mem::take(&mut self.socket_attachments).into_iter()
            .filter_map(|(target, mut link)| {
                if target == removed || link.owner == removed { return None; }
                link.owner -= usize::from(link.owner > removed);
                Some((target - usize::from(target > removed), link))
            }).collect();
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
        self.rail_tracks = std::mem::take(&mut self.rail_tracks)
            .into_iter()
            .filter_map(|(index, keys)| match index.cmp(&removed) {
                std::cmp::Ordering::Less => Some((index, keys)),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some((index - 1, keys)),
            })
            .collect();
        self.curve_tangents = std::mem::take(&mut self.curve_tangents)
            .into_iter()
            .filter_map(|(index, keys)| match index.cmp(&removed) {
                std::cmp::Ordering::Less => Some((index, keys)),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some((index - 1, keys)),
            })
            .collect();
        self.track_infinity = std::mem::take(&mut self.track_infinity)
            .into_iter()
            .filter_map(|(index, inf)| match index.cmp(&removed) {
                std::cmp::Ordering::Less => Some((index, inf)),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some((index - 1, inf)),
            })
            .collect();
        for list in self.events.values_mut() {
            for ev in list.iter_mut() {
                ev.actor = ev
                    .actor
                    .and_then(|a| (a != removed).then(|| a - usize::from(a > removed)));
            }
        }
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

    pub(crate) fn playback_rate(&self) -> i8 {
        if self.shuttle == 0 { 1 } else { self.shuttle }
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
    fn rail_progress_track_follows_arc_length_and_validates() -> Result<()> {
        let start = Pose {
            position: Vec3::ZERO,
            rotation: Vec3::ZERO,
            scale: 1.,
            scale_axes: Vec3::ONE,
            interpolation: Interpolation::Linear,
        };
        let mid = Pose { position: Vec3::new(0., 0., 1.), ..start };
        let end = Pose { position: Vec3::new(0., 0., 5.), ..start };
        let mut seq = Sequence::default();
        seq.tracks.insert(0, [(0, start), (10, mid), (20, end)].into());
        let at = |seq: &Sequence, frame| seq.sample_subframe(0, frame).unwrap().position;
        // Without rail keys time drives placement.
        assert_eq!(at(&seq, 5.), Vec3::new(0., 0., 0.5));
        // Half the 5 m arc length lands 2.5 m in, inside the longer segment.
        seq.rail_tracks.insert(0, [(0, 0.), (20, 1.)].into());
        assert_eq!(at(&seq, 0.), Vec3::ZERO);
        assert_eq!(at(&seq, 10.), Vec3::new(0., 0., 2.5));
        assert_eq!(at(&seq, 20.), Vec3::new(0., 0., 5.));
        assert_eq!(seq.rail_at(0, 5.), Some(0.25));
        let dir = tempfile::tempdir()?;
        let mut project = crate::project::Project::open(dir.path())?;
        project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
        project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
        let actors = project.actors;
        seq.validate(&actors)?;
        let reopened: Sequence = serde_json::from_slice(&serde_json::to_vec(&seq)?)?;
        assert_eq!(at(&reopened, 17.5), at(&seq, 17.5));

        seq.rail_tracks.get_mut(&0).unwrap().insert(3, 1.5);
        assert!(seq.validate(&actors).is_err());
        seq.rail_tracks.get_mut(&0).unwrap().insert(3, 0.5);
        seq.rail_tracks.insert(7, [(0, 0.5)].into());
        assert!(seq.validate(&actors).is_err());
        seq.rail_tracks.remove(&7);

        assert!(seq.key_rail(0, 12, Some(2.)));
        assert_eq!(seq.rail_tracks[&0][&12], 1.);
        assert!(seq.key_rail(0, 12, None));
        assert!(seq.key_rail(0, 3, None));
        assert!(seq.key_rail(0, 0, None) && seq.key_rail(0, 20, None));
        assert!(seq.rail_tracks.is_empty(), "empty tracks are dropped");

        seq.rail_tracks.insert(1, [(0, 1.)].into());
        seq.actor_removed(0);
        assert_eq!(seq.rail_tracks[&0], [(0, 1.)].into());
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
    fn distance_retime_keeps_endpoints_holds_stationary_spans_and_pose_values() {
        let pose = |x, rotation, interpolation| Pose {
            position: Vec3::X * x,
            rotation: Vec3::Y * rotation,
            scale: 1.,
            scale_axes: Vec3::ONE,
            interpolation,
        };
        let mut keys: BTreeMap<u32, Pose> = [
            (0, pose(0., 0., Interpolation::Linear)),
            (24, pose(1., 20., Interpolation::Linear)),
            (32, pose(5., 30., Interpolation::Hold)),
            (50, pose(6., 45., Interpolation::Linear)),
            (55, pose(6., 65., Interpolation::Linear)),
            (75, pose(8., 90., Interpolation::Linear)),
        ].into();
        let old: BTreeMap<_, _> = keys.clone();
        assert!(retime_camera_rail(&mut keys));
        assert_eq!(keys.keys().copied().collect::<Vec<_>>(), [0, 6, 32, 50, 55, 75]);
        assert_eq!(keys[&6].rotation, old[&24].rotation);
        assert_eq!(keys[&6].position, old[&24].position);
        assert_eq!(keys[&32], old[&32]);
        assert_eq!(keys[&50], old[&50]);
        assert!(!retime_camera_rail(&mut keys));
    }

    #[test]
    fn old_cameras_inherit_exposure_and_new_keys_validate_and_round_trip() -> Result<()> {
        use crate::project::{SceneActor, SceneActorKind};
        let SceneActor::CineCamera(camera) = SceneActorKind::CineCamera.settings() else { unreachable!() };
        let legacy = serde_json::to_value(camera)?;
        assert!(legacy.get("exposure_ev").is_none());
        let legacy = serde_json::from_value::<crate::project::CameraSettings>(legacy)?;
        let mut keys: LensKeys = serde_json::from_str(r#"{"focus":{"1":4}}"#)?;
        assert_eq!(keys.evaluate(legacy, 1.).exposure_ev, None);
        keys.exposure = [(0, -1.), (8, 3.)].into();
        let saved = serde_json::from_str::<LensKeys>(&serde_json::to_string(&keys)?)?;
        assert_eq!(saved.evaluate(legacy, 3.5).exposure_ev, Some(0.75));
        assert!(saved.valid());
        assert!(!SceneActor::CineCamera(crate::project::CameraSettings {
            exposure_ev: Some(f32::NAN), ..legacy
        }).valid());
        keys.exposure.insert(5, 8.01);
        assert!(!keys.valid());
        Ok(())
    }

    #[test]
    fn keyed_shake_and_post_tracks_layer_over_camera_values_and_round_trip() -> Result<()> {
        use crate::project::{CameraSettings, CameraShake, PostProcessSettings, SceneActor, SceneActorKind};
        let SceneActor::CineCamera(camera) = SceneActorKind::CineCamera.settings() else { unreachable!() };
        let empty: LensKeys = serde_json::from_str("{}")?;
        assert_eq!(empty.evaluate(camera, 4.), camera);
        let mut keys = LensKeys::default();
        keys.post_contrast = [(0, 1.0), (10, 2.0)].into();
        keys.post_bloom = [(0, 0.5), (10, 2.5)].into();
        keys.post_vignette = [(0, 0.1), (10, 0.9)].into();
        keys.shake_amplitude = [(0, 0.02), (10, 0.12)].into();
        keys.shake_rotation = [(0, 0.5), (10, 2.5)].into();
        keys.crane_boom_length = [(0, 2.), (10, 6.)].into();
        keys.crane_boom_yaw = [(0, 0.), (10, 90.)].into();
        keys.crane_head_pitch = [(0, -10.), (10, 10.)].into();
        let static_camera = CameraSettings {
            post: Some(PostProcessSettings {
                contrast: Some(1.2),
                saturation: Some(0.8),
                bloom: Some(0.3),
                ..Default::default()
            }),
            shake: Some(CameraShake { amplitude_m: 0.1, rotation_deg: 1., frequency_hz: 2., seed: 7 }),
            crane: Some(crate::project::CameraCrane {
                mast_height_m: 5.,
                boom_pitch_deg: 10.,
                ..Default::default()
            }),
            ..camera
        };
        let at5 = keys.evaluate(static_camera, 5.);
        let post = at5.post.unwrap();
        assert_eq!(post.contrast, Some(1.5), "keyed track overrides static contrast");
        assert_eq!(post.bloom, Some(1.5), "keyed bloom overrides static bloom");
        assert!((post.vignette.unwrap() - 0.5).abs() < 1e-5, "unset static field is supplied by its track");
        assert_eq!(post.saturation, Some(0.8), "unkeyed static field is preserved");
        let shake = at5.shake.unwrap();
        assert!((shake.amplitude_m - 0.07).abs() < 1e-6);
        assert!((shake.rotation_deg - 1.5).abs() < 1e-6);
        assert_eq!((shake.frequency_hz, shake.seed), (2., 7), "unkeyed shake fields and seed survive");
        let crane = at5.crane.unwrap();
        assert_eq!(crane.mast_height_m, 5., "unkeyed static crane mast is preserved");
        assert_eq!(crane.boom_pitch_deg, 10., "unkeyed static crane pitch is preserved");
        assert!((crane.boom_length_m - 4.).abs() < 1e-5);
        assert!((crane.boom_yaw_deg - 45.).abs() < 1e-5);
        assert!(crane.head_pitch_deg.abs() < 1e-5, "keyed crane interpolation crosses zero");
        assert_eq!(keys.evaluate(static_camera, 50.).post.unwrap().contrast, Some(2.0));
        // Without a static shake block, only keyed channels move; frequency uses its default.
        let neutral = keys.evaluate(camera, 10.).shake.unwrap();
        assert_eq!((neutral.amplitude_m, neutral.rotation_deg, neutral.frequency_hz), (0.12, 2.5, 1.2));
        let neutral_crane = keys.evaluate(camera, 10.).crane.unwrap();
        assert_eq!((neutral_crane.mast_height_m, neutral_crane.boom_pitch_deg), (2., 20.), "unkeyed crane fields use crane defaults");
        let mut rotation_only = LensKeys::default();
        rotation_only.shake_rotation = [(0, 2.)].into();
        let minimal = rotation_only.evaluate(camera, 0.).shake.unwrap();
        assert_eq!((minimal.amplitude_m, minimal.rotation_deg), (0., 2.));
        // A keyed bloom enables the filter budget when the project bloom is off.
        let grade = at5.apply_post(crate::viewport::DisplayGrade { bloom_taps: 0, ..Default::default() });
        assert_eq!((grade.bloom, grade.bloom_taps), (1.5, 16));
        let saved: LensKeys = serde_json::from_slice(&serde_json::to_vec(&keys)?)?;
        assert_eq!(saved, keys);
        assert!(saved.valid());
        let mut bad = keys.clone();
        bad.shake_rotation.insert(3, 31.);
        assert!(!bad.valid());
        bad.shake_rotation.remove(&3);
        bad.post_bloom_threshold.insert(3, 0.);
        assert!(!bad.valid());
        bad.post_bloom_threshold.remove(&3);
        bad.crane_boom_pitch.insert(3, 86.);
        assert!(!bad.valid());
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
    let a = Shot::source("A", 4, 7);
    let b = Shot::source("B", 80, 84);
    let c = Shot::source("C", 110, 110);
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
