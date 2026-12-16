//! Scene-wide, non-destructive weather. The same sampler drives preview and export.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Mode {
    #[default]
    Off,
    Manual,
    Timeline,
    Live,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Off, Self::Manual, Self::Timeline, Self::Live];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Use scene actors",
            Self::Manual => "Manual",
            Self::Timeline => "Dynamic (timeline)",
            Self::Live => "Dynamic (real time)",
        }
    }

    pub fn dynamic(self) -> bool {
        matches!(self, Self::Timeline | Self::Live)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Conditions {
    pub cloud_cover: f32,
    pub fog_density: f32,
    pub sunlight: f32,
    #[serde(default)]
    pub rain_intensity: f32,
    #[serde(default = "normal_drop_size")]
    pub rain_drop_size: f32,
    #[serde(default)]
    pub lightning: f32,
    #[serde(default)]
    pub wetness: f32,
}

fn normal_drop_size() -> f32 { 1. }

impl Conditions {
    const fn dry(cloud_cover: f32, fog_density: f32, sunlight: f32) -> Self {
        Self { cloud_cover, fog_density, sunlight, rain_intensity: 0., rain_drop_size: 1., lightning: 0., wetness: 0. }
    }

    pub const PRESETS: [(&'static str, Self); 6] = [
        ("Clear", Self::dry(0., 0., 1.)),
        ("Partly cloudy", Self::dry(0.55, 0.001, 0.92)),
        ("Overcast", Self::dry(0.9, 0.006, 0.45)),
        ("Foggy", Self::dry(0.68, 0.035, 0.62)),
        ("Rain", Self { rain_intensity: 0.55, wetness: 0.48, ..Self::dry(0.92, 0.009, 0.35) }),
        ("Thunderstorm", Self {
            rain_intensity: 0.9, rain_drop_size: 1.25, lightning: 0.8, wetness: 0.82,
            ..Self::dry(0.98, 0.014, 0.2)
        }),
    ];

    fn valid(self) -> bool {
        (0. ..=1.).contains(&self.cloud_cover)
            && (0. ..=0.15).contains(&self.fog_density)
            && (0. ..=1.).contains(&self.sunlight)
            && (0. ..=1.).contains(&self.rain_intensity)
            && (0.5..=2.).contains(&self.rain_drop_size)
            && (0. ..=1.).contains(&self.lightning)
            && (0. ..=1.).contains(&self.wetness)
    }

    fn blend(self, target: Self, t: f32) -> Self {
        let mix = |a, b| a + (b - a) * t;
        Self {
            cloud_cover: mix(self.cloud_cover, target.cloud_cover),
            fog_density: mix(self.fog_density, target.fog_density),
            sunlight: mix(self.sunlight, target.sunlight),
            rain_intensity: mix(self.rain_intensity, target.rain_intensity),
            rain_drop_size: mix(self.rain_drop_size, target.rain_drop_size),
            lightning: mix(self.lightning, target.lightning),
            wetness: mix(self.wetness, target.wetness),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub mode: Mode,
    pub start: Conditions,
    pub target: Conditions,
    pub transition_seconds: f32,
    pub loop_transition: bool,
    pub wind_speed: f32,
    pub wind_heading: f32,
    pub ground_height_m: f32,
    pub ground_splashes: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            start: Conditions::PRESETS[1].1,
            target: Conditions::PRESETS[2].1,
            transition_seconds: 30.,
            loop_transition: true,
            wind_speed: 9.,
            wind_heading: 32.,
            ground_height_m: 0.,
            ground_splashes: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    pub conditions: Conditions,
    pub wind_xz: [f32; 2],
    pub dynamic_time: Option<f32>,
    pub precipitation_time: f32,
    pub flash: f32,
    pub ground_height_m: f32,
    pub splash_height: Option<f32>,
}

impl Settings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid(self) -> bool {
        self.start.valid() && self.target.valid()
            && (1. ..=3600.).contains(&self.transition_seconds)
            && (0. ..=80.).contains(&self.wind_speed)
            && (0. ..=360.).contains(&self.wind_heading)
            && (-100_000. ..=100_000.).contains(&self.ground_height_m)
    }

    /// No wall-clock state is needed to sample a saved timeline or export.
    pub fn sample(self, timeline_seconds: f32, live_seconds: Option<f32>) -> Option<Sample> {
        if self.mode == Mode::Off || !self.valid() {
            return None;
        }
        let time = if self.mode == Mode::Live {
            live_seconds.unwrap_or(timeline_seconds)
        } else {
            timeline_seconds
        };
        let time = if time.is_finite() { time.max(0.) } else { 0. };
        let dynamic = self.mode.dynamic();
        let conditions = if dynamic {
            let ratio = time / self.transition_seconds;
            let phase = if self.loop_transition {
                1. - (ratio.rem_euclid(2.) - 1.).abs()
            } else {
                ratio.min(1.)
            };
            if phase <= 0. {
                self.start
            } else if phase >= 1. {
                self.target
            } else {
                self.start.blend(self.target, phase * phase * (3. - 2. * phase))
            }
        } else {
            self.start
        };
        let preview_time = live_seconds
            .filter(|seconds| seconds.is_finite())
            .map(|seconds| seconds.max(0.));
        let precipitation_time = if conditions.rain_intensity > 0. || conditions.lightning > 0. {
            if self.mode == Mode::Manual { preview_time.unwrap_or(time) } else { time }
        } else { 0. };
        let (y, x) = self.wind_heading.to_radians().sin_cos();
        Some(Sample {
            conditions,
            wind_xz: [self.wind_speed * x, self.wind_speed * y],
            dynamic_time: dynamic.then_some(time),
            precipitation_time,
            flash: lightning_flash(precipitation_time, conditions.lightning),
            ground_height_m: self.ground_height_m,
            splash_height: self.ground_splashes.then_some(self.ground_height_m),
        })
    }
}

/// A two-pulse distant lightning flash. Evaluate by absolute sample time, not
/// by playback history, so scrubbing and offline shutter samples agree.
fn lightning_flash(seconds: f32, strength: f32) -> f32 {
    if strength <= 0. { return 0.; }
    let cycle_seconds = 6.;
    let cycle = (seconds / cycle_seconds) as u32;
    let hash = cycle.wrapping_mul(0x9e3779b9).rotate_left(13);
    let offset = 2.2 + (hash >> 24) as f32 * (2.1 / 255.);
    let age = seconds.rem_euclid(cycle_seconds) - offset;
    let pulse = |start: f32, peak: f32, end: f32| {
        let attack = ((age - start) / (peak - start)).clamp(0., 1.);
        let decay = ((end - age) / (end - peak)).clamp(0., 1.);
        attack * decay * decay
    };
    strength * (pulse(0., 0.035, 0.24) + 0.55 * pulse(0.24, 0.275, 0.55))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_ignores_clocks_and_live_export_is_deterministic() {
        let mut s = Settings::default();
        assert_eq!(s.sample(10., Some(4.)), None);
        s.mode = Mode::Manual;
        assert_eq!(s.sample(0., None), s.sample(251., Some(19.)));
        s.mode = Mode::Timeline;
        assert_eq!(s.sample(15., Some(29.)), s.sample(15., None));
        assert_eq!(s.sample(0., None).unwrap().conditions, s.start);
        assert!((s.sample(30., None).unwrap().conditions.sunlight - s.target.sunlight).abs() < 1e-6);
        assert_eq!(s.sample(60., None).unwrap().conditions, s.start);
        s.mode = Mode::Live;
        assert_ne!(s.sample(0., Some(30.)), s.sample(0., None));
        assert_eq!(s.sample(15., None), s.sample(15., Some(15.)));
        s.loop_transition = false;
        assert_eq!(s.sample(30., None).unwrap().conditions, s.sample(240., None).unwrap().conditions);
        s.wind_speed = -1.;
        assert_eq!(s.sample(15., None), None);
    }

    #[test]
    fn precipitation_is_editable_backwards_compatible_and_seekable() -> anyhow::Result<()> {
        let old: Conditions = serde_json::from_str(
            r#"{"cloud_cover":0.55,"fog_density":0.001,"sunlight":0.92}"#,
        )?;
        assert_eq!(old, Conditions::PRESETS[1].1);
        let mut settings = Settings {
            mode: Mode::Manual,
            start: Conditions::PRESETS[5].1,
            ..Settings::default()
        };
        let lit = settings.sample(2.235, None).unwrap();
        assert!(lit.flash > 0.7 && lit.flash <= 1.);
        assert_eq!(settings.sample(1., None).unwrap().flash, 0.);
        assert_eq!(settings.sample(99., Some(2.235)), Some(lit));
        assert_eq!(settings.sample(2.235, None), Some(lit));
        assert_eq!(settings.sample(0., Some(f32::INFINITY)).unwrap().precipitation_time, 0.);
        settings.mode = Mode::Timeline;
        settings.target = Conditions::PRESETS[0].1;
        let half = settings.sample(15., Some(200.)).unwrap();
        assert_eq!(half.conditions.rain_intensity, settings.start.rain_intensity * 0.5);
        assert_eq!(half.precipitation_time, 15.);
        assert!((half.conditions.wetness - 0.41).abs() < 1e-6);
        assert_eq!(half.splash_height, None);
        assert_eq!(settings.sample(15., None), Some(half));
        settings.start.rain_drop_size = f32::NAN;
        assert!(settings.sample(0., None).is_none());
        Ok(())
    }

    #[test]
    fn saved_weather_defaults_off_and_round_trips() -> anyhow::Result<()> {
        let mut sequence: crate::sequence::Sequence =
            serde_json::from_str(r#"{"fps":24,"tracks":{}}"#)?;
        assert_eq!(sequence.weather, Settings::default());
        assert!(serde_json::to_value(&sequence)?.get("weather").is_none());
        sequence.weather.mode = Mode::Timeline;
        sequence.weather.wind_heading = 180.;
        sequence.weather.ground_height_m = 0.212;
        sequence.weather.ground_splashes = true;
        sequence.weather.start.wetness = 0.6;
        let contact = sequence.weather.sample(0., None).unwrap();
        assert_eq!(contact.splash_height, Some(0.212));
        assert_eq!(contact.conditions.wetness, 0.6);
        sequence.weather.transition_seconds = 12.;
        sequence.validate(&[])?;
        let loaded: crate::sequence::Sequence = serde_json::from_slice(&serde_json::to_vec(&sequence)?)?;
        assert_eq!(loaded.weather, sequence.weather);
        sequence.weather.start.fog_density = f32::NAN;
        assert!(sequence.validate(&[]).is_err());
        Ok(())
    }
}
