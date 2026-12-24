//! Per-workspace preferences for the viewport and transform snapping.
//! Layout reference: Unreal Editor, Edit > Editor Preferences > Viewports > Snap.

use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

use anyhow::{bail, ensure, Context, Result};
use eframe::egui;
use serde::{Deserialize, Serialize};

const MAX_SETTINGS_BYTES: u64 = 64 * 1024;
const TRANSLATION_RANGE: std::ops::RangeInclusive<f32> = 0.001..=100_000.0;
const ROTATION_RANGE: std::ops::RangeInclusive<f32> = 0.1..=360.0;
const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.001..=100.0;

pub(crate) const MAX_LAYOUT_PRESETS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayoutPreset {
    pub viewport_layout: u8,
    pub browser_dock: u8,
    pub browser_visible: bool,
    pub sidebar_visible: bool,
    pub outliner_fraction: Option<f32>,
    /// Logical-point sizes of the Inspector, Sequencer, and the four Browser docks.
    #[serde(default)]
    pub panel_sizes: [Option<f32>; 6],
    #[serde(default)]
    pub hide_outliner: bool,
    #[serde(default)]
    pub hide_details: bool,
    #[serde(default)]
    pub hide_viewport_toolbar: bool,
    #[serde(default)]
    pub hide_viewport_ui: bool,
    #[serde(default)]
    pub world_settings_visible: bool,
    #[serde(default)]
    pub sequencer_visible: bool,
    #[serde(default)]
    pub output_log_visible: bool,
    #[serde(default)]
    pub place_actors_visible: bool,
}

pub(crate) fn valid_layout_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name == name.trim()
        && !name.chars().any(char::is_control)
}

impl LayoutPreset {
    pub(crate) fn valid(self) -> bool {
        self.viewport_layout < 12 && self.browser_dock < 6
            && self.outliner_fraction.is_none_or(|f| (0.30..=0.78).contains(&f))
            && self.panel_sizes.into_iter().flatten().all(|n| (120. ..=2048.).contains(&n))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub show_grid: Option<bool>,
    pub(crate) shortcuts: std::collections::BTreeMap<
        crate::editor::commands::Action,
        crate::editor::commands::Binding,
    >,
    pub viewport_layout: u8,
    pub browser_dock: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) active_workspace: Option<LayoutPreset>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) layouts: std::collections::BTreeMap<String, LayoutPreset>,
    pub show_landscape_streaming_proxies: bool,
    pub translation_snap: bool,
    pub rotation_snap: bool,
    pub scale_snap: bool,
    pub translation_step: f32,
    pub rotation_step: f32,
    pub scale_step: f32,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            show_grid: None,
            shortcuts: Default::default(),
            viewport_layout: 0,
            browser_dock: 0,
            active_workspace: None,
            layouts: Default::default(),
            show_landscape_streaming_proxies: true,
            translation_snap: true,
            rotation_snap: true,
            scale_snap: true,
            translation_step: 0.1,
            rotation_step: 10.0,
            scale_step: 1.0,
        }
    }
}

impl EditorSettings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            crate::editor::commands::valid_bindings(&self.shortcuts),
            "invalid or conflicting editor shortcuts"
        );
        step("Translation", self.translation_step, TRANSLATION_RANGE)?;
        step("Rotation", self.rotation_step, ROTATION_RANGE)?;
        step("Scale", self.scale_step, SCALE_RANGE)?;
        ensure!(
            self.viewport_layout < 12 && self.browser_dock < 6,
            "invalid editor layout setting"
        );
        ensure!(
            self.active_workspace.is_none_or(LayoutPreset::valid)
                && self.layouts.len() <= MAX_LAYOUT_PRESETS
                && self.layouts.iter().all(|(name, preset)| valid_layout_name(name) && preset.valid()),
            "invalid named layout preset"
        );
        Ok(())
    }

    /// Return defaults for a new workspace, but report invalid existing settings.
    pub fn load(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("open {path:?}")),
        };
        ensure!(
            file.metadata()?.is_file(),
            "preferences must be a regular file"
        );
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("read {path:?}"))?;
        ensure!(
            bytes.len() as u64 <= MAX_SETTINGS_BYTES,
            "preferences file is too large"
        );
        let result: Self = serde_json::from_slice(&bytes)
            .with_context(|| format!("read preferences JSON from {path:?}"))?;
        result
            .validate()
            .with_context(|| format!("validate {path:?}"))?;
        Ok(result)
    }

    /// Publish a complete replacement only after it has been serialized and synchronized.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut staged = tempfile::NamedTempFile::new_in(parent)
            .with_context(|| format!("stage preferences under {parent:?}"))?;
        serde_json::to_writer_pretty(staged.as_file_mut(), self)?;
        staged.write_all(b"\n")?;
        staged.as_file().sync_all()?;
        staged
            .persist(path)
            .with_context(|| format!("save {path:?}"))?;
        Ok(())
    }

    /// Draw the preference form. Commit or discard this draft in the caller.
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        ui.horizontal(|ui| {
            ui.strong("Viewports");
            ui.label("›");
            ui.label("Snap");
        });
        ui.separator();
        ui.small("Set independent increments for moving, rotating, and scaling actors.");
        let mut changed = false;
        if ui.small_button("Reset Translation Grid to 10 cm").clicked() {
            self.translation_step = 0.1;
            self.translation_snap = true;
            changed = true;
        }
        egui::Grid::new("editor-transform-snap-settings")
            .num_columns(2)
            .spacing([16.0, 9.0])
            .striped(true)
            .show(ui, |ui| {
                for (enabled, label, value, range, unit) in [
                    (
                        &mut self.translation_snap,
                        "Enable Grid Snapping",
                        &mut self.translation_step,
                        TRANSLATION_RANGE,
                        " units",
                    ),
                    (
                        &mut self.rotation_snap,
                        "Enable Rotation Snapping",
                        &mut self.rotation_step,
                        ROTATION_RANGE,
                        "°",
                    ),
                    (
                        &mut self.scale_snap,
                        "Enable Scale Snapping",
                        &mut self.scale_step,
                        SCALE_RANGE,
                        "",
                    ),
                ] {
                    changed |= ui.checkbox(enabled, label).changed();
                    changed |= ui
                        .add(
                            egui::DragValue::new(value)
                                .range(range)
                                .speed(0.1)
                                .suffix(unit),
                        )
                        .changed();
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
        ui.strong("Outliner");
        changed |= ui
            .checkbox(
                &mut self.show_landscape_streaming_proxies,
                "Show Landscape Streaming Proxies",
            )
            .on_hover_text("Show the existing terrain mesh blocks as children of Landscape.")
            .changed();
        ui.add_space(8.0);
        if ui.button("Restore Defaults").clicked() {
            let defaults = Self::default();
            changed |= *self != defaults;
            *self = defaults;
        }
        changed
    }
}

fn step(label: &str, value: f32, range: std::ops::RangeInclusive<f32>) -> Result<()> {
    if !value.is_finite() || !range.contains(&value) {
        bail!(
            "{label} snap increment must be between {} and {}",
            range.start(),
            range.end()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_settings_round_trip_and_replace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let defaults = EditorSettings::default();
        assert_eq!(EditorSettings::load(&path).unwrap(), defaults);
        defaults.save(&path).unwrap();
        let expected = EditorSettings {
            translation_step: 0.25,
            show_grid: Some(false),
            rotation_snap: false,
            browser_dock: 5,
            ..defaults
        };
        expected.save(&path).unwrap();
        assert_eq!(EditorSettings::load(&path).unwrap(), expected);
    }

    #[test]
    fn editor_settings_invalid_replacement_preserves_saved_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let defaults = EditorSettings::default();
        defaults.save(&path).unwrap();
        let invalid = EditorSettings {
            scale_step: f32::NAN,
            ..defaults.clone()
        };
        assert!(invalid.save(&path).is_err());
        assert_eq!(EditorSettings::load(&path).unwrap(), defaults);
        std::fs::write(&path, br#"{"rotation_step":0}"#).unwrap();
        assert!(EditorSettings::load(&path).is_err());
    }
}
