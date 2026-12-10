//! Landscape Paint target-layer panel; files contain weights, not elevations.
use super::*;
use crate::landscape::weightmap;
use std::path::Path;

#[derive(Clone)]
struct Draft {
    active: Option<String>,
    name: String,
    color: [u8; 3],
    source: String,
    destination: String,
    flip_y: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            active: None,
            name: "Grass".into(),
            color: [77, 123, 56],
            source: String::new(),
            destination: String::new(),
            flip_y: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Add,
    Apply,
    Remove,
    Import,
    Export,
}

impl Editor {
    fn landscape_weight_state_id(&self) -> egui::Id {
        egui::Id::new(("landscape-weightmaps", &self.project.root))
    }

    pub(super) fn landscape_weight_target(&self, ctx: &egui::Context) -> Option<String> {
        let id = self.landscape_weight_state_id();
        let selected = ctx.data(|data| data.get_temp::<Draft>(id))?.active?;
        self.project
            .terrain_weight_layers()?
            .layers()
            .iter()
            .any(|layer| layer.name == selected)
            .then_some(selected)
    }

    pub(super) fn landscape_weight_layers(
        &mut self,
        ui: &mut egui::Ui,
        actor: usize,
        width: usize,
        height: usize,
    ) {
        let id = self.landscape_weight_state_id();
        let mut draft = ui
            .ctx()
            .data(|data| data.get_temp::<Draft>(id))
            .unwrap_or_default();
        let Some(layers) = self.project.terrain_weight_layers() else {
            return;
        };
        let layers = layers.layers();
        if draft
            .active
            .as_ref()
            .is_some_and(|name| !layers.iter().any(|layer| &layer.name == name))
        {
            draft.active = None;
        }

        ui.separator();
        egui::CollapsingHeader::new("Target Layers")
            .default_open(true)
            .show(ui, |ui| {
                ui.small(format!(
                    "{} layers | {} x {} samples",
                    layers.len(),
                    width,
                    height
                ));
                if ui
                    .selectable_label(draft.active.is_none(), "Surface Tint")
                    .clicked()
                {
                    draft.active = None;
                }
                for layer in layers {
                    ui.horizontal(|ui| {
                        let (swatch, _) =
                            ui.allocate_exact_size(egui::vec2(13., 13.), egui::Sense::hover());
                        ui.painter().rect_filled(
                            swatch,
                            2.,
                            C::from_rgb(layer.color[0], layer.color[1], layer.color[2]),
                        );
                        if ui
                            .selectable_label(
                                draft.active.as_deref() == Some(layer.name.as_str()),
                                &layer.name,
                            )
                            .clicked()
                        {
                            draft.active = Some(layer.name.clone());
                            draft.name = layer.name.clone();
                            draft.color = layer.color;
                        }
                    });
                }
                ui.small("Select a named layer to paint its weight. Shift erases weight.");
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let width = (ui.available_width() - 31.).max(50.);
                    ui.add(egui::TextEdit::singleline(&mut draft.name).desired_width(width));
                    ui.color_edit_button_srgb(&mut draft.color);
                });
            });

        let selected = draft.active.is_some();
        let mut action = None;
        ui.horizontal(|ui| {
            if ui
                .small_button("+ Add")
                .on_hover_text("Create an empty material target layer")
                .clicked()
            {
                action = Some(Action::Add);
            }
            if ui
                .add_enabled(selected, egui::Button::new("Apply"))
                .on_hover_text("Update the selected layer's name and color")
                .clicked()
            {
                action = Some(Action::Apply);
            }
            if ui
                .add_enabled(selected, egui::Button::new("Remove"))
                .on_hover_text("Remove the selected layer; this can be undone")
                .clicked()
            {
                action = Some(Action::Remove);
            }
        });
        egui::CollapsingHeader::new("Weightmap File")
            .default_open(false)
            .show(ui, |ui| {
                ui.checkbox(&mut draft.flip_y, "Flip Y Axis");
                ui.label("Import File");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.source)
                            .hint_text("Gray PNG or R8/RAW")
                            .desired_width((ui.available_width() - 40.).max(45.)),
                    );
                    #[cfg(target_os = "windows")]
                    if ui
                        .small_button("...")
                        .on_hover_text("Browse for a weightmap")
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Weightmap", &["png", "r8", "raw"])
                            .pick_file()
                        {
                            draft.source = path.to_string_lossy().into_owned();
                        }
                    }
                });
                if ui
                    .add_enabled(!draft.source.trim().is_empty(), egui::Button::new("Import"))
                    .clicked()
                {
                    action = Some(Action::Import);
                }
                ui.label("Export File");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.destination)
                            .hint_text("Output PNG or R8/RAW")
                            .desired_width((ui.available_width() - 40.).max(45.)),
                    );
                    #[cfg(target_os = "windows")]
                    if ui
                        .small_button("...")
                        .on_hover_text("Choose an export path")
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Weightmap", &["png", "r8", "raw"])
                            .set_file_name("weightmap.png")
                            .save_file()
                        {
                            draft.destination = path.to_string_lossy().into_owned();
                        }
                    }
                });
                if ui
                    .add_enabled(
                        selected && !draft.destination.trim().is_empty(),
                        egui::Button::new("Export"),
                    )
                    .clicked()
                {
                    action = Some(Action::Export);
                }
                ui.small(
                    "Import uses the Name and Color above. The file must match the landscape grid.",
                );
            });
        if let Some(action) = action {
            match self.apply_landscape_weight_action(actor, width, height, &mut draft, action) {
                Ok(message) => self.status = (true, message.into()),
                Err(err) => self.status = (false, format!("{err:#}")),
            }
        }
        ui.ctx().data_mut(|data| data.insert_temp(id, draft));
    }

    fn apply_landscape_weight_action(
        &mut self,
        actor: usize,
        width: usize,
        height: usize,
        draft: &mut Draft,
        action: Action,
    ) -> anyhow::Result<&'static str> {
        use anyhow::{anyhow, ensure, Context};
        if action == Action::Export {
            let name = draft
                .active
                .as_deref()
                .context("Select a target layer first")?;
            let layer = self
                .project
                .terrain_weight_layers()
                .and_then(|layers| layers.layers().iter().find(|layer| layer.name == name))
                .context("Select a target layer first")?;
            weightmap::export(
                Path::new(draft.destination.trim()),
                width,
                height,
                &layer.samples,
                draft.flip_y,
            )?;
            return Ok("Landscape weightmap exported");
        }

        let before = self
            .project
            .terrain_edits()
            .context("Create a landscape first")?;
        let mut record = before.clone();
        let mut next = draft.active.clone();
        let message = match action {
            Action::Add => {
                let name = draft.name.trim();
                ensure!(
                    !record
                        .weights
                        .layers()
                        .iter()
                        .any(|layer| layer.name.eq_ignore_ascii_case(name)),
                    "A target layer with this name already exists"
                );
                let count = width
                    .checked_mul(height)
                    .ok_or_else(|| anyhow!("Invalid landscape dimensions"))?;
                record
                    .weights
                    .set_layer(name, draft.color, vec![0; count], width, height)?;
                next = Some(name.to_owned());
                "Landscape target layer added"
            }
            Action::Apply => {
                let active = draft
                    .active
                    .as_deref()
                    .context("Select a target layer first")?;
                let name = draft.name.trim();
                record.weights.rename_layer(active, name, draft.color)?;
                next = Some(name.to_owned());
                "Landscape target layer updated"
            }
            Action::Remove => {
                let active = draft
                    .active
                    .as_deref()
                    .context("Select a target layer first")?;
                ensure!(record.weights.remove(active), "Select a target layer first");
                next = None;
                "Landscape target layer removed"
            }
            Action::Import => {
                let name = draft.name.trim();
                let samples =
                    weightmap::load(Path::new(draft.source.trim()), width, height, draft.flip_y)?;
                record
                    .weights
                    .set_layer(name, draft.color, samples, width, height)?;
                next = Some(name.to_owned());
                "Landscape weightmap imported"
            }
            Action::Export => unreachable!(),
        };
        self.project.restore_terrain(record)?;
        self.record_terrain_change(Some(before));
        self.refresh_terrain(actor);
        draft.active = next;
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::landscape::{Brush, BrushSettings, WIDTH};

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn editor_weightmap_import_paint_export_and_reopen() -> anyhow::Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Weightmap studio")?;
        let root = project.root.clone();
        let actor = project.create_terrain()?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        let size = WIDTH * WIDTH;
        let center = size / 2;
        let input = dir.path().join("grass.png");
        let output = dir.path().join("painted.r8");
        let mut initial = vec![0; size];
        initial[center] = 83;
        weightmap::export(&input, WIDTH, WIDTH, &initial, false)?;

        let mut draft = Draft {
            source: input.to_string_lossy().into_owned(),
            destination: output.to_string_lossy().into_owned(),
            ..Default::default()
        };
        app.apply_landscape_weight_action(actor, WIDTH, WIDTH, &mut draft, Action::Import)?;
        assert_eq!(draft.active.as_deref(), Some("Grass"));
        let ctx = egui::Context::default();
        ctx.data_mut(|data| data.insert_temp(app.landscape_weight_state_id(), draft.clone()));
        assert_eq!(app.landscape_weight_target(&ctx).as_deref(), Some("Grass"));

        let heights = app.project.landscape_heightmap_pixels(100., false)?;
        assert!(app.project.brush_terrain_with(
            actor,
            Vec3::ZERO,
            BrushSettings::default(),
            Brush::LayerWeight {
                layer: 0,
                subtract: false
            },
        )?);
        assert_eq!(
            app.project.landscape_heightmap_pixels(100., false)?,
            heights
        );
        let painted = app.project.terrain_weight_layers().unwrap().layers()[0]
            .samples
            .clone();
        assert!(painted[center] > initial[center]);
        app.apply_landscape_weight_action(actor, WIDTH, WIDTH, &mut draft, Action::Export)?;
        assert_eq!(weightmap::load(&output, WIDTH, WIDTH, false)?, painted);
        assert_eq!(weightmap::load(&input, WIDTH, WIDTH, false)?, initial);
        app.project.save()?;
        std::fs::remove_file(&input)?;
        let reopened = Project::open(&root)?;
        assert_eq!(
            reopened.terrain_weight_layers().unwrap().layers()[0].samples,
            painted
        );
        Ok(())
    }
}
