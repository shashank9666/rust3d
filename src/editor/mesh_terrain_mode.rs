//! Separate Mesh Terrain workflow. Bakes an ordinary scene asset and keeps its recipe.
use super::*;
use crate::mesh_terrain::{Modifier, Preset, TerrainDefinition};
use anyhow::{bail, Context, Result};
use std::io::{Read, Write};

#[derive(Clone, Default)]
struct Draft {
    definition: TerrainDefinition,
    recipe_path: String,
    status: String,
}

impl Editor {
    pub(super) fn mesh_terrain_panel(&mut self, ui: &mut egui::Ui) {
        let id = egui::Id::new(("mesh-terrain-draft", &self.project.root));
        let mut draft = ui
            .ctx()
            .data_mut(|d| d.get_temp::<Draft>(id))
            .unwrap_or_default();
        ui.strong("Mesh Partition Definition");
        ui.small("Create a rock arch or tunnel without changing the Landscape heightfield.");
        ui.horizontal(|ui| {
            ui.label("Base Mesh");
            egui::ComboBox::from_id_salt("mesh-terrain-preset")
                .selected_text(draft.definition.preset.label())
                .show_ui(ui, |ui| {
                    for preset in [Preset::NaturalArch, Preset::Tunnel] {
                        ui.selectable_value(&mut draft.definition.preset, preset, preset.label());
                    }
                });
        });
        for (label, value, range) in [
            ("Length", &mut draft.definition.length, 0.5..=256.),
            ("Opening Radius", &mut draft.definition.radius, 0.5..=128.),
            (
                "Wall Thickness",
                &mut draft.definition.wall_thickness,
                0.15..=128.,
            ),
        ] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(egui::DragValue::new(value).range(range).speed(0.1));
            });
        }
        ui.horizontal(|ui| {
            ui.label("Base Sections");
            ui.add(egui::DragValue::new(&mut draft.definition.sections).range(1..=32));
        });
        ui.separator();
        ui.strong("Modifiers");
        ui.small("Top to bottom. The base mesh is regenerated, never overwritten.");
        let mut action = None;
        let total = draft.definition.modifiers.len();
        for (index, modifier) in draft.definition.modifiers.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}  {}", index + 1, modifier.label()));
                    if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                        action = Some((index, Some(index - 1)));
                    }
                    if ui
                        .add_enabled(index + 1 < total, egui::Button::new("Down"))
                        .clicked()
                    {
                        action = Some((index, Some(index + 1)));
                    }
                    if ui.small_button("Remove").clicked() {
                        action = Some((index, None));
                    }
                });
                let (center, radius) = modifier.volume();
                ui.horizontal(|ui| {
                    ui.label("Center");
                    for (axis, i) in [("X ", 0), ("Y ", 2), ("Z ", 1)] {
                        ui.add(
                            egui::DragValue::new(&mut center[i])
                                .prefix(axis)
                                .range(-1000. ..=1000.)
                                .speed(0.1),
                        );
                    }
                });
                scalar(ui, "Radius", radius, 0.1..=1000.);
                match modifier {
                    Modifier::Elevate { amount, .. } => scalar(ui, "Amount", amount, -32. ..=32.),
                    Modifier::Noise {
                        amplitude, seed, ..
                    } => {
                        scalar(ui, "Amplitude", amplitude, 0. ..=8.);
                        ui.horizontal(|ui| {
                            ui.label("Seed");
                            ui.add(egui::DragValue::new(seed));
                        });
                    }
                    Modifier::Tint {
                        color, strength, ..
                    } => {
                        ui.horizontal(|ui| {
                            ui.label("Color");
                            ui.color_edit_button_rgb(color);
                        });
                        scalar(ui, "Strength", strength, 0. ..=1.);
                    }
                }
                ui.separator();
            });
        }
        if let Some((index, to)) = action {
            if let Some(to) = to {
                draft.definition.modifiers.swap(index, to);
            } else {
                draft.definition.modifiers.remove(index);
            }
        }
        ui.add_enabled_ui(total < TerrainDefinition::MAX_MODIFIERS, |ui| {
            ui.menu_button("+ Modifier", |ui| {
                for modifier in [
                    Modifier::Elevate {
                        center: [0.; 3],
                        radius: 12.,
                        amount: 1.5,
                    },
                    Modifier::Noise {
                        center: [0.; 3],
                        radius: 12.,
                        amplitude: 0.8,
                        seed: 7,
                    },
                    Modifier::Tint {
                        center: [0.; 3],
                        radius: 12.,
                        color: [0.38, 0.47, 0.27],
                        strength: 0.8,
                    },
                ] {
                    if ui.button(modifier.label()).clicked() {
                        draft.definition.modifiers.push(modifier);
                        ui.close_menu();
                    }
                }
            });
        });
        ui.separator();
        ui.label("Definition File");
        ui.horizontal(|ui| {
            let available = ui.available_width();
            ui.add(
                egui::TextEdit::singleline(&mut draft.recipe_path)
                    .desired_width((available - 90.).max(40.)),
            );
            #[cfg(target_os = "windows")]
            if ui.small_button("...").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Mesh Terrain Definition", &["json"])
                    .set_directory(self.project.root.join("MeshTerrainDefinitions"))
                    .pick_file()
                {
                    draft.recipe_path = path.to_string_lossy().into_owned();
                }
            }
            if ui.small_button("Load").clicked() {
                match load_definition(std::path::Path::new(draft.recipe_path.trim())) {
                    Ok(definition) => {
                        draft.definition = definition;
                        draft.status = "Definition loaded.".into();
                    }
                    Err(err) => draft.status = format!("{err:#}"),
                }
            }
        });
        let create = ui.add(egui::Button::new("Create Mesh Terrain").fill(BLUE));
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new("test-mesh-terrain-create"), create.rect)
        });
        if create.clicked() {
            match self.bake_mesh_terrain(&draft.definition) {
                Ok(path) => {
                    draft.recipe_path = path.to_string_lossy().into_owned();
                    draft.status = "Created mesh and saved its editable definition.".into();
                }
                Err(err) => draft.status = format!("{err:#}"),
            }
        }
        if !draft.status.is_empty() {
            ui.small(&draft.status);
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, draft));
    }

    fn bake_mesh_terrain(&mut self, definition: &TerrainDefinition) -> Result<PathBuf> {
        anyhow::ensure!(
            self.project.actors.len() < 1024,
            "Scene has reached its actor limit"
        );
        let label = definition.preset.label();
        let mesh = definition.build(label)?;
        let recipes = self.project.root.join("MeshTerrainDefinitions");
        std::fs::create_dir_all(&recipes)?;
        let recipes = recipes.canonicalize()?;
        anyhow::ensure!(
            recipes.parent() == Some(self.project.root.as_path()),
            "Invalid project Mesh Terrain definition directory"
        );
        let temp = tempfile::Builder::new()
            .prefix("mesh-terrain-")
            .tempdir_in(&recipes)?;
        let model = temp.path().join(format!("{label}.glb"));
        crate::model_export::write(&model, &mesh)?;
        let recipe = temp.path().join("definition.json");
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&recipe)?;
        serde_json::to_writer_pretty(&mut file, definition)?;
        file.flush()?;
        // Project import owns the render asset. The recipe survives project reopen
        // independently and can be loaded to author a new baked variant.
        if !self.import_file(model.clone(), false) {
            bail!("{}", self.status.1);
        }
        let saved = temp.keep().join("definition.json");
        // Keep only the recipe here; project import already copied the GLB.
        if let Err(err) = std::fs::remove_file(&model) {
            log_cleanup_warning(&err);
        }
        self.place_selected();
        self.frame_selected();
        self.status = (true, format!("{label} created"));
        Ok(saved)
    }
}

fn log_cleanup_warning(err: &std::io::Error) {
    eprintln!("Mesh Terrain: could not remove the redundant source GLB: {err}");
}

fn scalar(ui: &mut egui::Ui, text: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.label(text);
        ui.add(egui::DragValue::new(value).range(range).speed(0.05));
    });
}

fn load_definition(path: &std::path::Path) -> Result<TerrainDefinition> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .context("Could not open Mesh Terrain definition")?
        .take(65537)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= 65536, "Mesh Terrain definition is too large");
    let definition: TerrainDefinition =
        serde_json::from_slice(&bytes).context("Invalid Mesh Terrain definition")?;
    definition.validate()?;
    Ok(definition)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires native GPU adapter"]
    fn bake_mesh_and_reopen_definition() -> Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let project = Project::create(folder.path(), "Mesh Terrain Studio")?;
        let root = project.root.clone();
        let mut editor = Editor::from_project(Viewport::new(&state), project)?;
        let draft = TerrainDefinition {
            preset: Preset::Tunnel,
            modifiers: vec![Modifier::Tint {
                center: [0.; 3],
                radius: 100.,
                color: [0.8, 0.1, 0.2],
                strength: 1.,
            }],
            ..Default::default()
        };
        let recipe = editor.bake_mesh_terrain(&draft)?;
        assert_eq!(load_definition(&recipe)?, draft);
        assert_eq!(editor.project.actors.len(), 1);
        editor.project.save()?;
        let reopened = Project::open(&root)?;
        assert_eq!(reopened.actors.len(), 1);
        let mesh = &reopened.assets[reopened.actors[0].asset].mesh;
        assert!(mesh.vertices.iter().any(|v| v.color[0] > 0.55));
        assert_eq!(load_definition(&recipe)?, draft);
        Ok(())
    }
}
