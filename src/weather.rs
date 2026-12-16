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
}

impl Conditions {
    pub const PRESETS: [(&'static str, Self); 4] = [
        ("Clear", Self { cloud_cover: 0., fog_density: 0., sunlight: 1. }),
        ("Partly cloudy", Self { cloud_cover: 0.55, fog_density: 0.001, sunlight: 0.92 }),
        ("Overcast", Self { cloud_cover: 0.9, fog_density: 0.006, sunlight: 0.45 }),
        ("Foggy", Self { cloud_cover: 0.68, fog_density: 0.035, sunlight: 0.62 }),
    ];

    fn valid(self) -> bool {
        (0. ..=1.).contains(&self.cloud_cover)
            && (0. ..=0.15).contains(&self.fog_density)
            && (0. ..=1.).contains(&self.sunlight)
    }

    fn blend(self, target: Self, t: f32) -> Self {
        let mix = |a, b| a + (b - a) * t;
        Self {
            cloud_cover: mix(self.cloud_cover, target.cloud_cover),
            fog_density: mix(self.fog_density, target.fog_density),
            sunlight: mix(self.sunlight, target.sunlight),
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
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    pub conditions: Conditions,
    pub wind_xz: [f32; 2],
    pub dynamic_time: Option<f32>,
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
        let (y, x) = self.wind_heading.to_radians().sin_cos();
        Some(Sample {
            conditions,
            wind_xz: [self.wind_speed * x, self.wind_speed * y],
            dynamic_time: dynamic.then_some(time),
        })
    }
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
    fn saved_weather_defaults_off_and_round_trips() -> anyhow::Result<()> {
        let mut sequence: crate::sequence::Sequence =
            serde_json::from_str(r#"{"fps":24,"tracks":{}}"#)?;
        assert_eq!(sequence.weather, Settings::default());
        assert!(serde_json::to_value(&sequence)?.get("weather").is_none());
        sequence.weather.mode = Mode::Timeline;
        sequence.weather.wind_heading = 180.;
        sequence.weather.transition_seconds = 12.;
        sequence.validate(&[])?;
        let loaded: crate::sequence::Sequence = serde_json::from_slice(&serde_json::to_vec(&sequence)?)?;
        assert_eq!(loaded.weather, sequence.weather);
        sequence.weather.start.fog_density = f32::NAN;
        assert!(sequence.validate(&[]).is_err());
        Ok(())
    }
}
