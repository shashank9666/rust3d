//! Reusable widget appearance and geometry, independent of a project's event graph.
use crate::widget_blueprint::{Widget, WidgetBlueprint, WidgetKind, MAX_WIDGETS};
use anyhow::{ensure, Context, Result};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_PRESETS: usize = 32;
const MAX_NAME: usize = 64;
const MAX_LAYOUT_BYTES: u64 = 64 * 1024;
const MAX_LIBRARY_BYTES: u64 = MAX_LAYOUT_BYTES * MAX_PRESETS as u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutWidget {
    kind: WidgetKind,
    text: String,
    rect: [f32; 4],
    color: [u8; 3],
    visible: bool,
    checked: bool,
}

impl From<&Widget> for LayoutWidget {
    fn from(w: &Widget) -> Self {
        Self {
            kind: w.kind,
            text: w.text.clone(),
            rect: w.rect,
            color: w.color,
            visible: w.visible,
            checked: w.checked,
        }
    }
}

impl LayoutWidget {
    fn into_widget(&self, id: u32) -> Widget {
        Widget {
            id,
            kind: self.kind,
            text: self.text.clone(),
            rect: self.rect,
            color: self.color,
            visible: self.visible,
            checked: self.checked,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    version: u32,
    name: String,
    widgets: Vec<LayoutWidget>,
}

impl Layout {
    fn capture(name: &str, doc: &WidgetBlueprint, selected: Option<u32>) -> Result<Self> {
        let layout = Self {
            version: 1,
            name: name.trim().to_owned(),
            widgets: doc
                .widgets
                .iter()
                .filter(|w| selected.is_none_or(|id| w.id == id))
                .map(LayoutWidget::from)
                .collect(),
        };
        layout.validate()?;
        Ok(layout)
    }

    fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "Unsupported widget layout version");
        ensure!(
            !self.name.is_empty()
                && self.name.chars().count() <= MAX_NAME
                && self.name.trim() == self.name
                && !self.name.chars().any(char::is_control),
            "Enter a layout name of 1 to {MAX_NAME} characters"
        );
        ensure!(
            (1..=MAX_WIDGETS).contains(&self.widgets.len()),
            "Layout needs 1 to {MAX_WIDGETS} widgets"
        );
        let mut scratch = WidgetBlueprint::default();
        scratch.widgets = self
            .widgets
            .iter()
            .zip(1..)
            .map(|(w, id)| w.into_widget(id))
            .collect();
        scratch.validate().context("Invalid widget layout")
    }

    fn insert(&self, doc: &mut WidgetBlueprint) -> Result<u32> {
        self.validate()?;
        ensure!(
            doc.widgets.len() + self.widgets.len() <= MAX_WIDGETS,
            "Not enough room to insert {} widgets (limit {MAX_WIDGETS})",
            self.widgets.len()
        );
        let mut draft = doc.clone();
        let mut first_id = None;
        for widget in &self.widgets {
            let id = draft
                .add_widget(widget.kind)
                .context("No free widget slot")?;
            *draft
                .widgets
                .last_mut()
                .context("Inserted widget missing")? = widget.into_widget(id);
            first_id.get_or_insert(id);
        }
        draft.validate()?;
        let id = first_id.context("Empty widget layout")?;
        *doc = draft;
        Ok(id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Library {
    version: u32,
    layouts: Vec<Layout>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            layouts: Vec::new(),
        }
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Library {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1 && self.layouts.len() <= MAX_PRESETS,
            "Invalid widget library version or size"
        );
        for (i, layout) in self.layouts.iter().enumerate() {
            layout.validate()?;
            ensure!(
                !self.layouts[..i]
                    .iter()
                    .any(|other| same_name(&other.name, &layout.name)),
                "Duplicate layout name"
            );
        }
        Ok(())
    }

    fn add(&mut self, layout: Layout) -> Result<String> {
        layout.validate()?;
        ensure!(
            self.layouts.len() < MAX_PRESETS,
            "Widget library limit is {MAX_PRESETS} layouts"
        );
        ensure!(
            !self
                .layouts
                .iter()
                .any(|existing| same_name(&existing.name, &layout.name)),
            "A layout with that name already exists"
        );
        let name = layout.name.clone();
        self.layouts.push(layout);
        self.layouts
            .sort_by_cached_key(|layout| layout.name.to_lowercase());
        Ok(name)
    }
}

fn library_path() -> Result<PathBuf> {
    let path =
        crate::launcher::profile_path().context("User configuration directory is unavailable")?;
    Ok(path.with_file_name("widget-layouts.json"))
}

fn read_json<T: serde::de::DeserializeOwned>(file: File, limit: u64) -> Result<T> {
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "Choose a regular JSON file under {} KiB",
        limit / 1024
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "JSON file too large");
    serde_json::from_slice(&bytes).context("Read widget layout JSON")
}

fn read_layout(path: &Path) -> Result<Layout> {
    let layout: Layout = read_json(
        File::open(path).context("Open widget layout")?,
        MAX_LAYOUT_BYTES,
    )?;
    layout.validate()?;
    Ok(layout)
}

fn load_library(path: &Path) -> Result<Library> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Library::default()),
        Err(error) => return Err(error).context("Open local widget library"),
    };
    let library: Library = read_json(file, MAX_LIBRARY_BYTES)?;
    library.validate()?;
    Ok(library)
}

fn write_json(path: &Path, contents: &impl Serialize, limit: u64, replace: bool) -> Result<()> {
    let parent = path
        .parent()
        .context("Widget layout has no destination directory")?;
    let mut bytes = serde_json::to_vec_pretty(contents)?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() as u64 <= limit,
        "Serialized widget layout file is too large"
    );
    if replace {
        fs::create_dir_all(parent)?;
    }
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    if replace {
        staged.persist(path).context("Save local widget library")?;
    } else {
        staged
            .persist_noclobber(path)
            .context("Export to a new file; existing files are never overwritten")?;
    }
    Ok(())
}

fn update_library<T>(
    path: &Path,
    edit: impl FnOnce(&mut Library) -> Result<T>,
) -> Result<(Library, T)> {
    let mut library = load_library(path)?;
    let result = edit(&mut library)?;
    library.validate()?;
    write_json(path, &library, MAX_LIBRARY_BYTES, true)?;
    Ok((library, result))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Import,
    Export,
}

#[derive(Default)]
pub(super) struct TemplatesUi {
    loaded: bool,
    library: Library,
    selected: Option<String>,
    name: String,
    transfer: Option<Transfer>,
    path: String,
    remove_pending: bool,
    message: Option<(bool, String)>,
}

impl TemplatesUi {
    fn result(&mut self, result: Result<String>) {
        self.message = Some(match result {
            Ok(message) => (true, message),
            Err(error) => (false, format!("{error:#}")),
        });
    }

    fn add(&mut self, layout: Layout) -> Result<String> {
        let (library, name) = update_library(&library_path()?, |library| library.add(layout))?;
        self.library = library;
        self.selected = Some(name.clone());
        Ok(format!("Saved {name}"))
    }

    fn refresh(&mut self) -> Result<String> {
        self.library = load_library(&library_path()?)?;
        if self.layout().is_none() {
            self.selected = self.library.layouts.first().map(|l| l.name.clone());
        }
        Ok("Widget library loaded".into())
    }

    fn layout(&self) -> Option<&Layout> {
        let name = self.selected.as_deref()?;
        self.library.layouts.iter().find(|l| l.name == name)
    }

    fn remove(&mut self) -> Result<String> {
        let name = self.selected.as_deref().context("No layout selected")?;
        let (library, ()) = update_library(&library_path()?, |library| {
            let index = library
                .layouts
                .iter()
                .position(|l| l.name == name)
                .context("Layout no longer exists")?;
            library.layouts.remove(index);
            Ok(())
        })?;
        let message = format!("Removed {name} from library");
        self.library = library;
        self.selected = self
            .library
            .layouts
            .first()
            .map(|layout| layout.name.clone());
        Ok(message)
    }

    fn transfer(&mut self, transfer: Transfer) -> Result<String> {
        let path = Path::new(self.path.trim());
        ensure!(
            path.is_absolute(),
            "Enter an absolute path to a widget layout JSON file"
        );
        match transfer {
            Transfer::Import => self.add(read_layout(path)?),
            Transfer::Export => {
                let layout = self.layout().context("Select a layout to export")?;
                write_json(path, layout, MAX_LAYOUT_BYTES, false)?;
                Ok(format!("Exported {}", layout.name))
            }
        }
    }
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    doc: &mut WidgetBlueprint,
    state: &mut TemplatesUi,
    widget: &mut Option<u32>,
) {
    egui::CollapsingHeader::new("Reusable Widgets and Layouts").show(ui, |ui| {
        if !state.loaded {
            state.loaded = true;
            if let Err(error) = state.refresh() {
                state.result(Err(error));
            }
        }
        ui.small("Saved on this computer, across projects. Layouts copy appearance and positions, not event graphs.");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut state.name).hint_text("New layout name").char_limit(MAX_NAME).desired_width(150.));
            let valid_name = !state.name.trim().is_empty();
            let selected = widget.filter(|id| doc.widgets.iter().any(|w| w.id == *id));
            let save_selected = ui.add_enabled(valid_name && selected.is_some(), egui::Button::new("Save Selected")).clicked();
            let save_canvas = ui.add_enabled(valid_name && !doc.widgets.is_empty(), egui::Button::new("Save Canvas")).clicked();
            if save_selected || save_canvas {
                let save = Layout::capture(&state.name, doc, if save_selected { selected } else { None })
                    .and_then(|layout| state.add(layout));
                if save.is_ok() { state.name.clear(); }
                state.result(save);
            }
        });
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("reusable-widget-layouts")
                .selected_text(state.selected.as_deref().unwrap_or("Select a saved layout"))
                .show_ui(ui, |ui| {
                    for layout in &state.library.layouts {
                        if ui.selectable_label(state.selected.as_deref() == Some(&layout.name), format!("{} ({})", layout.name, layout.widgets.len())).clicked() {
                            state.selected = Some(layout.name.clone());
                            state.remove_pending = false;
                        }
                    }
                });
            let has_layout = state.layout().is_some();
            if ui.add_enabled(has_layout, egui::Button::new("Insert Copy"))
                .on_hover_text("Append with fresh IDs at their saved positions. Move the copy if it overlaps.").clicked()
            {
                let result = state.layout().context("Select a layout").and_then(|layout| {
                    *widget = Some(layout.insert(doc)?);
                    Ok(format!("Inserted {}", layout.name))
                });
                state.result(result);
            }
            if ui.button("Import JSON…").clicked() {
                state.transfer = Some(Transfer::Import);
                state.path.clear();
            }
            if ui.add_enabled(has_layout, egui::Button::new("Export JSON…")).clicked() {
                state.transfer = Some(Transfer::Export);
                state.path.clear();
            }
            if ui.add_enabled(has_layout, egui::Button::new("Remove…"))
                .on_hover_text("Remove from the local library only").clicked()
            {
                state.remove_pending = true;
            }
            if ui.small_button("Reload").clicked() {
                let result = state.refresh();
                state.result(result);
            }
        });
        if state.remove_pending {
            ui.horizontal_wrapped(|ui| {
                let name = state.selected.as_deref().unwrap_or("layout");
                ui.label(format!("Remove {name} from the library? Existing copies stay in their scenes."));
                if ui.button("Remove from Library").clicked() {
                    let result = state.remove();
                    state.result(result);
                    state.remove_pending = false;
                }
                if ui.button("Cancel Removal").clicked() { state.remove_pending = false; }
            });
        }
        if let Some(transfer) = state.transfer {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.path).hint_text("Absolute path to widget layout JSON").desired_width(260.));
                #[cfg(windows)]
                if ui.small_button("Browse…").clicked() {
                    let dialog = rfd::FileDialog::new().add_filter("Rust3D widget layout", &["json"]);
                    let path = if transfer == Transfer::Import { dialog.pick_file() } else { dialog.set_file_name("Rust3D.widget-layout.json").save_file() };
                    if let Some(path) = path { state.path = path.display().to_string(); }
                }
                if ui.button(if transfer == Transfer::Import { "Add to Library" } else { "Save JSON" }).clicked() {
                    let result = state.transfer(transfer);
                    if result.is_ok() { state.transfer = None; }
                    state.result(result);
                }
                if ui.button("Cancel Transfer").clicked() { state.transfer = None; }
            });
        }
        if let Some((ok, message)) = &state.message {
            ui.colored_label(if *ok { egui::Color32::LIGHT_GREEN } else { egui::Color32::LIGHT_RED }, message);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget_blueprint::Op;

    #[test]
    fn widget_layout_reuse_copies_appearance_without_relations() -> Result<()> {
        let mut doc = WidgetBlueprint::default();
        let panel = doc.add_widget(WidgetKind::Panel).unwrap();
        let button = doc.add_widget(WidgetKind::Button).unwrap();
        doc.widgets[0].rect = [45., 60., 220., 45.];
        doc.widgets[1].text = "Replay motion".into();
        doc.widgets[1].color = [50, 170, 208];
        doc.widgets[1].visible = false;
        doc.add_node(Op::OnClick {
            widget: Some(button),
        });
        let selected = Layout::capture("Selected button", &doc, Some(button))?;
        let preset = Layout::capture("Intro controls", &doc, None)?;
        assert_eq!(selected.widgets.len(), 1);
        let before = doc.clone();
        let id = preset.insert(&mut doc)?;
        assert_ne!(id, panel);
        assert_ne!(id, button);
        assert_eq!(doc.nodes, before.nodes);
        assert_eq!(doc.wires, before.wires);
        assert_eq!(&doc.widgets[..2], &before.widgets);
        assert_eq!(LayoutWidget::from(&doc.widgets[2]), preset.widgets[0]);
        assert_eq!(LayoutWidget::from(&doc.widgets[3]), preset.widgets[1]);
        assert_ne!(doc.widgets[2].id, doc.widgets[3].id);
        let mut other = WidgetBlueprint::default();
        assert_eq!(selected.insert(&mut other)?, 1);
        assert_eq!(other.widgets[0].text, "Replay motion");
        assert!(other.nodes.is_empty());
        while doc.add_widget(WidgetKind::Label).is_some() {}
        let full = doc.clone();
        assert!(preset.insert(&mut doc).is_err());
        assert_eq!(doc, full);
        Ok(())
    }

    #[test]
    fn widget_layout_reuse_persists_and_rejects_invalid_imports() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let local_path = temp.path().join("profile").join("widgets.json");
        let share_path = temp.path().join("intro.widget-layout.json");
        let mut doc = WidgetBlueprint::default();
        doc.add_widget(WidgetKind::Checkbox).unwrap();
        doc.widgets[0].checked = true;
        let layout = Layout::capture("Intro", &doc, None)?;
        let stamped = update_library(&local_path, |lib| lib.add(layout.clone()))?;
        assert_eq!(load_library(&local_path)?, stamped.0);
        let dup = Layout::capture("intro", &doc, None)?;
        assert!(update_library(&local_path, |lib| lib.add(dup)).is_err());
        assert_eq!(load_library(&local_path)?, stamped.0);
        write_json(&share_path, &layout, MAX_LAYOUT_BYTES, false)?;
        assert_eq!(read_layout(&share_path)?, layout);
        assert!(write_json(&share_path, &layout, MAX_LAYOUT_BYTES, false).is_err());
        let broken = temp.path().join("broken.json");
        let mut other = layout.clone();
        other.widgets[0].rect = [-1., 1., 5., 6.];
        write_json(&broken, &other, MAX_LAYOUT_BYTES, false)?;
        assert!(read_layout(&broken).is_err());
        let huge = temp.path().join("oversized.json");
        fs::write(&huge, vec![0; MAX_LAYOUT_BYTES as usize + 1])?;
        assert!(read_layout(&huge).is_err());
        Ok(())
    }
}
