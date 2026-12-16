//! Non-destructive seasonal material looks. A season does not author weather
//! conditions or reinterpret the time of a saved sequence.
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Season {
    #[default]
    Off,
    Spring,
    Summer,
    Autumn,
    Winter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SeasonAppearance {
    /// Multipliers in linear scene color, not in display sRGB.
    pub foliage_tint: Vec3,
    pub ground_tint: Vec3,
    /// Maximum surface coverage. The renderer masks by material, slope and breakup.
    pub snow_coverage: f32,
}

impl Default for SeasonAppearance {
    fn default() -> Self {
        Season::Off.appearance()
    }
}

impl Season {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Spring,
        Self::Summer,
        Self::Autumn,
        Self::Winter,
    ];

    pub fn is_off(&self) -> bool {
        *self == Self::Off
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Spring => "Spring",
            Self::Summer => "Summer",
            Self::Autumn => "Autumn",
            Self::Winter => "Winter",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Off => "Keep the original ground and foliage materials.",
            Self::Spring => "Fresh greens and brighter ground.",
            Self::Summer => "Deep greens and warmer, drier-looking ground.",
            Self::Autumn => "Amber foliage and warm earth.",
            Self::Winter => "Cool surfaces and snow cover.",
        }
    }

    pub const fn appearance(self) -> SeasonAppearance {
        let (foliage_tint, ground_tint, snow_coverage) = match self {
            Self::Off => (Vec3::ONE, Vec3::ONE, 0.0),
            Self::Spring => (
                Vec3::new(0.98, 1.23, 0.92),
                Vec3::new(1.04, 1.13, 1.02),
                0.0,
            ),
            Self::Summer => (
                Vec3::new(0.84, 0.96, 0.67),
                Vec3::new(1.08, 0.98, 0.79),
                0.0,
            ),
            Self::Autumn => (
                Vec3::new(2.60, 0.49, 0.28),
                Vec3::new(1.20, 0.85, 0.64),
                0.0,
            ),
            Self::Winter => (
                Vec3::new(0.79, 0.90, 1.18),
                Vec3::new(0.89, 0.97, 1.11),
                0.80,
            ),
        };
        SeasonAppearance {
            foliage_tint,
            ground_tint,
            snow_coverage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        project::Project,
        sequence::Sequence,
        weather::{Conditions, Mode},
    };
    use anyhow::Result;

    #[test]
    fn season_presets_are_distinct_and_legacy_scenes_are_neutral() -> Result<()> {
        let legacy: Sequence = serde_json::from_str(r#"{"fps":24,"tracks":{}}"#)?;
        assert_eq!(legacy.season, Season::Off);
        assert_eq!(legacy.season.appearance(), SeasonAppearance::default());
        assert!(!serde_json::to_value(legacy)?
            .as_object()
            .unwrap()
            .contains_key("season"));
        let mut styles = Vec::new();
        for preset in Season::ALL {
            let settings = preset.appearance();
            assert!(!styles.contains(&settings));
            assert!(settings.foliage_tint.is_finite() && settings.ground_tint.is_finite());
            assert!(settings.foliage_tint.min_element() > 0.);
            assert!(settings.ground_tint.min_element() > 0.);
            assert!((0. ..=1.).contains(&settings.snow_coverage));
            assert_eq!(settings.snow_coverage > 0., preset == Season::Winter);
            styles.push(settings);
        }
        Ok(())
    }

    #[test]
    fn project_reopens_every_season_without_changing_dynamic_weather() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Season persistence")?;
        project.sequence.weather.mode = Mode::Timeline;
        project.sequence.weather.start = Conditions::PRESETS[5].1;
        let weather = project.sequence.weather;
        let storm_samples = [0., 12.5, 61.25].map(|t| weather.sample(t, None));
        for preset in Season::ALL {
            project.sequence.season = preset;
            project.save()?;
            let reopened = Project::open_existing(&project.root)?;
            assert_eq!(reopened.sequence.season, preset);
            assert_eq!(reopened.sequence.weather, weather);
            let samples = [0., 12.5, 61.25].map(|t| reopened.sequence.weather.sample(t, None));
            assert_eq!(samples, storm_samples);
        }
        Ok(())
    }
}
