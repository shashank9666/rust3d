use super::*;
use crate::settings::{valid_layout_name, LayoutPreset, MAX_LAYOUT_PRESETS};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, io::{Read, Write}, path::Path};

#[derive(Default)]
pub(super) struct WindowUi {
    pub(super) hide_outliner: bool,
    pub(super) hide_details: bool,
    pub(super) hide_viewport_toolbar: bool,
    pub(super) hide_viewport_ui: bool,
    query: String,
    name: String,
    transfer: Option<Transfer>,
    path: String,
    error: Option<String>,
    sequence_validator: bool,
    message_log: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer { Import, Export }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutFile {
    version: u32,
    name: String,
    layout: LayoutPreset,
}

fn layout_file(path: &Path) -> Result<LayoutFile> {
    let file = fs::File::open(path).context("Open Rust3D layout")?;
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.len() <= 16_384, "Choose a Rust3D layout file under 16 KiB");
    let mut data = Vec::new();
    file.take(16_385).read_to_end(&mut data)?;
    ensure!(data.len() <= 16_384, "Layout exceeds 16 KiB");
    let layout: LayoutFile = serde_json::from_slice(&data).context("Read Rust3D layout JSON")?;
    ensure!(layout.version == 1 && valid_layout_name(&layout.name) && layout.layout.valid(), "Unsupported or invalid Rust3D layout");
    Ok(layout)
}

fn export_layout(path: &Path, layout: &LayoutFile) -> Result<()> {
    ensure!(valid_layout_name(&layout.name) && layout.layout.valid(), "Invalid layout");
    let parent = path.parent().context("Layout destination")?;
    let mut out = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(out.as_file_mut(), layout)?;
    out.write_all(b"\n")?;
    out.as_file().sync_all()?;
    out.persist_noclobber(path).context("Save new layout export without overwriting")?;
    Ok(())
}

fn default_layout(classic: bool) -> LayoutPreset {
    LayoutPreset {
        viewport_layout: if classic { 7 } else { 0 },
        browser_dock: 0,
        browser_visible: classic,
        sidebar_visible: true,
        outliner_fraction: None,
        panel_sizes: Default::default(),
        hide_outliner: false,
        hide_details: false,
        hide_viewport_toolbar: false,
        hide_viewport_ui: false,
        world_settings_visible: false,
        sequencer_visible: false,
        output_log_visible: false,
        place_actors_visible: false,
    }
}

fn button(ui: &mut egui::Ui, label: &str, checked: bool, id: &'static str) -> bool {
    let r = ui.selectable_label(checked, label);
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(id), r.rect));
    #[cfg(not(test))]
    let _ = id;
    if r.clicked() {
        ui.close_menu();
        true
    } else {
        false
    }
}

fn unavailable(ui: &mut egui::Ui, label: &str) {
    ui.add_enabled(false, egui::Button::new(label))
        .on_disabled_hover_text("Not implemented in Rust3D");
}

impl Editor {
    pub(super) fn render_window_menu(&mut self, ui: &mut egui::Ui) {
        let menu = ui.menu_button("Window", |ui| {
            ui.set_min_width(322.);
            ui.add(egui::TextEdit::singleline(&mut self.window_ui.query)
                .hint_text("Start typing to search").desired_width(312.));
            let q = self.window_ui.query.trim().to_lowercase();
            let m = |labels: &[&str]| labels.iter().any(|n| n.to_lowercase().contains(&q));
            egui::ScrollArea::vertical().id_salt("window-scroll").max_height(620.).show(ui, |ui| {
                let level_matches = m(&["Level Editor", "Cinematics", "Sequencer", "Animation Editor", "Animation Blueprint",
                    "Sequence Validator", "Movie Render Queue", "Content Browser", "Content Drawer", "Details",
                    "Property Matrix",
                    "Media", "Outliner", "Viewports", "World Partition", "Color Grading", "Post Effects", "Layers", "Levels",
                    "Place Actors", "World Settings", "Asset Editors", "Asset Tools", "Hierarchical LOD Outliner", "Light Mixer", "Environment Light Mixer",
                    "Console Variables", "Variant Manager", "Camera Shake Previewer", "Take Recorder", "Takes Browser", "Composure",
                    "Media Plate", "Import Still Image"]);
                if level_matches { menu_section(ui, "LEVEL EDITOR"); }
                if m(&["Level Editor", "Cinematics", "Sequencer", "Animation Editor", "Animation Blueprint", "Sequence Validator", "Movie Render Queue", "Camera Shake Previewer", "Take Recorder", "Takes Browser", "Composure"]) {
                    ui.menu_button("Cinematics", |ui| {
                        if button(ui, "Camera Shake Previewer", self.shake_previewer.open, "window-camera-shake") {
                            self.shake_previewer.open = !self.shake_previewer.open;
                        }
                        if button(ui, "Movie Render Queue", self.movie.is_open(), "window-movie") { self.open_movie_export(); }
                        if button(ui, "Sequence Validator", self.window_ui.sequence_validator, "window-validator") { self.window_ui.sequence_validator = true; }
                        if button(ui, "Sequencer", self.show_sequencer, "window-sequencer") { self.toggle_sequencer(); }
                        if button(ui, "Animation Editor", false, "window-animation") { self.open_animation_editor(); }
                        if button(ui, "Animation Blueprint", self.blueprint_ui.is_open(), "window-blueprint") { self.open_blueprints(); }
                        if button(ui, "Take Recorder", self.takes.recorder_open, "window-take-recorder") {
                            self.takes.recorder_open = !self.takes.recorder_open;
                        }
                        if button(ui, "Takes Browser", self.takes.browser_open, "window-takes-browser") {
                            self.takes.browser_open = !self.takes.browser_open;
                        }
                        if button(ui, "Composure (Virtual Prod)", self.composure.open, "window-composure") {
                            self.composure.open = !self.composure.open;
                        }
                    });
                }
                if m(&["Level Editor", "Content Browser", "Content Drawer"]) {
                    ui.menu_button("Content Browser", |ui| {
                        if button(ui, "Content Browser 1", self.show_content, "window-browser") {
                            self.show_content = !self.show_content;
                            self.drawer_open = false;
                            self.persist_layout_settings();
                        }
                        if button(ui, "Content Drawer", self.drawer_open, "window-drawer") { self.toggle_drawer(); }
                        ui.separator();
                        for (name, dock) in [("Dock Bottom",0),("Dock Top",2),("Dock Left",4),("Dock Right",5),("Float Window",3)] {
                            if button(ui, name, self.show_content && self.settings.browser_dock == dock, name) {
                                self.show_content = true;
                                self.drawer_open = false;
                                self.set_browser_dock(dock);
                            }
                        }
                    });
                }
                if m(&["Level Editor", "Details"]) {
                    ui.menu_button("Details", |ui| {
                        if button(ui, "Details 1", !self.chrome.hide_sidebar && !self.window_ui.hide_details && !self.chrome.world, "window-details") {
                            if self.chrome.world || self.chrome.hide_sidebar || self.window_ui.hide_details {
                                self.chrome.hide_sidebar = false;
                                self.window_ui.hide_details = false;
                                self.chrome.world = false;
                            } else { self.window_ui.hide_details = true; }
                            self.persist_layout_settings();
                        }
                    });
                }
                if m(&["Level Editor", "Details", "Property Matrix"])
                    && button(ui, "Property Matrix", self.property_matrix.open, "window-property-matrix")
                {
                    self.open_property_matrix(None);
                }
                if m(&["Level Editor", "Media", "Media Plate", "Import Still Image"]) {
                    ui.menu_button("Media", |ui| {
                        if button(ui, "Import Still Image Plate...", false, "window-media") { self.place_media_plate(None); }
                    });
                }
                if m(&["Level Editor", "Outliner"]) {
                    ui.menu_button("Outliner", |ui| {
                        if button(ui, "Outliner 1", !self.chrome.hide_sidebar && !self.window_ui.hide_outliner, "window-outliner") {
                            self.window_ui.hide_outliner = !self.chrome.hide_sidebar && !self.window_ui.hide_outliner;
                            self.chrome.hide_sidebar = false;
                            self.persist_layout_settings();
                        }
                    });
                }
                if m(&["Level Editor", "Viewports"]) {
                    ui.menu_button("Viewports", |ui| {
                        for (name, mode) in [("Single Viewport",0),("Two Side by Side",1),("Two Stacked",2),
                            ("Three Panes",3),("Four Panes",7)] {
                            if button(ui, name, self.settings.viewport_layout == mode, name) {
                                self.settings.viewport_layout = mode;
                                self.chrome.aux_zoom = [1.;3];
                                self.persist_layout_settings();
                            }
                        }
                        if button(ui, "Immersive View", self.chrome.immersive, "window-immersive") {
                            self.chrome.immersive = !self.chrome.immersive;
                        }
                    });
                }
                if m(&["Level Editor", "World Partition"])
                    && button(ui, "World Partition", self.large_worlds.partition_open, "window-world-partition")
                {
                    self.large_worlds.partition_open = !self.large_worlds.partition_open;
                }
                if m(&["Level Editor", "Post Effects"]) {
                    if button(ui, "Post Effects", false, "window-post-effects") {
                        self.open_post_effects(ui.ctx());
                    }
                }
                if m(&["Level Editor", "Color Grading"]) {
                    if button(ui, "Color Grading", false, "window-color") { self.open_color_grading_settings(); }
                }
                if m(&["Level Editor", "Console Variables"])
                    && button(ui, "Console Variables", self.console_vars.open, "window-cvars")
                {
                    self.console_vars.open = !self.console_vars.open;
                }
                if m(&["Level Editor", "Environment Light Mixer"])
                    && button(ui, "Environment Light Mixer", self.environment_mixer.open, "window-environment-mixer") {
                    self.environment_mixer.open = !self.environment_mixer.open;
                }
                if m(&["Level Editor", "Asset Tools"])
                    && button(ui, "Asset Tools (Refs / Size / Audit)", self.asset_tools.open, "window-asset-tools")
                {
                    self.open_asset_tools(super::asset_tools::AssetToolTab::ReferenceViewer, self.selected_asset);
                }
                if m(&["Level Editor", "Hierarchical LOD Outliner"])
                    && button(ui, "Hierarchical LOD Outliner", self.hlod_outliner.open, "window-hlod")
                {
                    self.hlod_outliner.open = !self.hlod_outliner.open;
                }
                if m(&["Level Editor", "Layers"])
                    && button(ui, "Layers", self.large_worlds.layers_open, "window-layers")
                {
                    self.large_worlds.layers_open = !self.large_worlds.layers_open;
                }
                if m(&["Level Editor", "Levels"]) {
                    if button(ui, "Levels", false, "window-levels") { self.file_command(commands::Action::LevelOpen); }
                }
                if m(&["Level Editor", "Light Mixer"])
                    && button(ui, "Light Mixer", self.light_mixer.open, "window-light-mixer")
                {
                    self.light_mixer.open = !self.light_mixer.open;
                }
                if m(&["Level Editor", "Place Actors"]) {
                    if button(ui, "Place Actors", self.add_menu.panel_open, "window-place") { self.add_menu.panel_open = !self.add_menu.panel_open; }
                }
                if m(&["Level Editor", "Variant Manager"])
                    && button(ui, "Variant Manager", self.large_worlds.variant_open, "window-variant-manager")
                {
                    self.large_worlds.variant_open = !self.large_worlds.variant_open;
                }
                if m(&["Level Editor", "World Settings"]) {
                    if button(ui, "World Settings", !self.chrome.hide_sidebar && !self.window_ui.hide_details && self.chrome.world, "window-world") { self.show_world_window(); }
                }
                if m(&["Level Editor", "Asset Editors"]) { self.asset_editor_menu(ui); }
                if m(&["Log", "Output Log", "Message Log", "Device Output Log"]) {
                    menu_section(ui, "LOG");
                    if m(&["Log", "Device Output Log"])
                        && button(ui, "Device Output Log", self.device_log.open, "window-device-log")
                    {
                        self.device_log.open = !self.device_log.open;
                    }
                    if m(&["Log", "Message Log"]) && button(ui, "Message Log", self.window_ui.message_log, "window-messages") {
                        self.window_ui.message_log = !self.window_ui.message_log;
                    }
                    if m(&["Log", "Output Log"]) && button(ui, "Output Log", self.chrome.log_open, "window-log") {
                        self.chrome.log_open = !self.chrome.log_open;
                    }
                }
                if m(&["Get Content", "Fab"]) {
                    menu_section(ui, "GET CONTENT");
                    unavailable(ui, "Fab");
                }
                if m(&["Layout", "Load Layout", "Save Layout", "Remove Layout", "Import Layout", "Export Layout"]) {
                    menu_section(ui, "LAYOUT");
                    self.window_layouts(ui);
                }
                if m(&["Show Viewport Toolbar", "Show Viewport UI", "Enable Fullscreen"]) {
                    ui.separator();
                    if m(&["Show Viewport Toolbar"]) {
                        let k = self.shortcut_display(commands::Action::ViewportToolbar);
                        let label = format!("Show Viewport Toolbar    {k}");
                        if button(ui, &label, !self.window_ui.hide_viewport_toolbar, "window-viewport-toolbar") {
                            self.toggle_viewport_toolbar();
                        }
                    }
                    if m(&["Show Viewport UI"]) && button(ui, "Show Viewport UI", !self.window_ui.hide_viewport_ui, "window-viewport-ui") {
                        self.window_ui.hide_viewport_ui = !self.window_ui.hide_viewport_ui;
                        self.persist_layout_settings();
                    }
                    if m(&["Enable Fullscreen"]) {
                        let k = self.shortcut_display(commands::Action::NativeFullscreen);
                        let label = format!("Enable Fullscreen    {k}");
                        let checked = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
                        if button(ui, &label, checked, "window-fullscreen") { self.toggle_native_fullscreen(ui.ctx()); }
                    }
                }
            });
        });
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("window-menu"), menu.response.rect));
        #[cfg(not(test))]
        let _ = menu;
    }

    pub(super) fn toggle_viewport_toolbar(&mut self) {
        self.window_ui.hide_viewport_toolbar = !self.window_ui.hide_viewport_toolbar;
        self.persist_layout_settings();
    }

    pub(super) fn toggle_native_fullscreen(&self, ctx: &egui::Context) {
        let active = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!active));
    }

    fn show_world_window(&mut self) {
        self.chrome.world = true;
        self.chrome.hide_sidebar = false;
        self.window_ui.hide_details = false;
        self.persist_layout_settings();
    }

    fn window_layouts(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Load Layout", |ui| {
            menu_section(ui, "DEFAULT LAYOUTS");
            if button(ui, "Default Editor Layout", false, "window-layout-default") {
                self.recall_layout_preset(default_layout(false));
                self.set_projection(Projection::Perspective);
            }
            if button(ui, "Classic Four-View Layout", false, "window-layout-classic") {
                self.recall_layout_preset(default_layout(true));
                self.set_projection(Projection::Perspective);
            }
            menu_section(ui, "USER LAYOUTS");
            if self.settings.layouts.is_empty() { ui.weak("No saved layouts"); }
            let saved = self.settings.layouts.clone();
            for (name, preset) in saved {
                if button(ui, &name, false, "window-recall-layout") {
                    self.recall_layout_preset(preset);
                    break;
                }
            }
            ui.separator();
            if button(ui, "Import Layout...", false, "window-layout-import") { self.layout_transfer(Transfer::Import); }
        });
        ui.menu_button("Save Layout", |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.window_ui.name).char_limit(64)
                .hint_text("Layout name").desired_width(190.));
            let name = self.window_ui.name.trim().to_owned();
            let exists = self.settings.layouts.contains_key(&name);
            if ui.add_enabled(valid_layout_name(&name), egui::Button::new(if exists { "Update Named Layout" } else { "Save Current Layout" })).clicked() {
                match self.save_layout_preset(&name, exists) {
                    Ok(()) => { self.status = (true, format!("Saved layout {name}")); ui.close_menu(); }
                    Err(e) => self.status = (false, format!("Could not save layout: {e:#}")),
                }
            }
            if button(ui, "Export Current Layout...", false, "window-layout-export") { self.layout_transfer(Transfer::Export); }
        });
        ui.menu_button("Remove Layout", |ui| {
            if self.settings.layouts.is_empty() { ui.weak("No saved layouts"); }
            let names: Vec<_> = self.settings.layouts.keys().cloned().collect();
            for name in names {
                if button(ui, &name, false, "window-remove-layout") {
                    self.status = match self.remove_named_layout(&name) {
                        Ok(()) => (true, format!("Removed layout {name}")),
                        Err(e) => (false, format!("Could not remove layout: {e:#}")),
                    };
                }
            }
        });
    }

    fn remove_named_layout(&mut self, name: &str) -> Result<()> {
        let mut settings = self.settings.clone();
        ensure!(settings.layouts.remove(name).is_some(), "Layout does not exist");
        settings.save(&self.project.root.join("editor-preferences.json"))?;
        self.settings = settings;
        Ok(())
    }

    fn layout_transfer(&mut self, transfer: Transfer) {
        self.window_ui.error = None;
        self.window_ui.path = if transfer == Transfer::Export { "Rust3D.layout.json".into() } else { String::new() };
        self.window_ui.transfer = Some(transfer);
    }

    fn transfer_layout(&mut self, transfer: Transfer) -> Result<()> {
        let raw = self.window_ui.path.trim().trim_matches('"');
        ensure!(!raw.is_empty(), "Enter a layout file path");
        let path = self.project.root.join(raw);
        match transfer {
            Transfer::Import => {
                let bundle = layout_file(&path)?;
                let mut settings = self.settings.clone();
                ensure!(!settings.layouts.contains_key(&bundle.name), "A saved layout with this name already exists");
                ensure!(settings.layouts.len() < MAX_LAYOUT_PRESETS, "There are already {MAX_LAYOUT_PRESETS} layouts");
                settings.layouts.insert(bundle.name.clone(), bundle.layout);
                settings.save(&self.project.root.join("editor-preferences.json"))?;
                self.settings = settings;
                self.recall_layout_preset(bundle.layout);
                self.status = (true, format!("Imported layout {}", bundle.name));
            }
            Transfer::Export => {
                let display = self.window_ui.name.trim();
                let name = if valid_layout_name(display) { display } else { "Rust3D Workspace" };
                export_layout(&path, &LayoutFile { version: 1, name: name.into(), layout: self.current_layout_preset() })?;
                self.status = (true, format!("Exported layout to {}", path.display()));
            }
        }
        Ok(())
    }

    pub(super) fn draw_workspace_windows(&mut self, ctx: &egui::Context) {
        if let Some(transfer) = self.window_ui.transfer {
            let import = transfer == Transfer::Import;
            let res = egui::Modal::new(egui::Id::new("layout-transfer")).show(ctx, |ui| {
                ui.heading(if import { "Import Rust3D Layout" } else { "Export Rust3D Layout" });
                ui.label("Relative paths are inside the active project.");
                ui.add(egui::TextEdit::singleline(&mut self.window_ui.path).hint_text("Layout file").desired_width(350.));
                if let Some(err) = &self.window_ui.error { ui.colored_label(ERROR, err); }
                #[cfg(windows)]
                if ui.button("Browse...").clicked() {
                    let dialog = rfd::FileDialog::new().add_filter("Rust3D layout JSON", &["json"]);
                    let path = if import { dialog.pick_file() } else { dialog.set_file_name("Rust3D.layout.json").save_file() };
                    if let Some(path) = path { self.window_ui.path = path.display().to_string(); }
                }
                ui.horizontal(|ui| (ui.button(if import { "Import" } else { "Export" }).clicked(), ui.button("Cancel").clicked())).inner
            });
            if res.inner.1 || res.should_close() {
                self.window_ui.transfer = None;
            } else if res.inner.0 {
                match self.transfer_layout(transfer) {
                    Ok(()) => self.window_ui.transfer = None,
                    Err(e) => self.window_ui.error = Some(format!("{e:#}")),
                }
            }
        }
        if self.window_ui.sequence_validator {
            let result = self.project.sequence.validate(&self.project.actors)
                .and_then(|_| self.project.blueprint.validate(self.project.actors.len()));
            egui::Window::new("Sequence Validator").open(&mut self.window_ui.sequence_validator).show(ctx, |ui| {
                ui.label("Checks timeline and scene graph references for the current level.");
                match &result {
                    Ok(()) => { ui.colored_label(C::LIGHT_GREEN, "No invalid references found"); }
                    Err(e) => { ui.colored_label(ERROR, format!("{e:#}")); }
                }
            });
        }
        if self.window_ui.message_log {
            let errors = self.workspace_error_messages();
            egui::Window::new("Message Log").default_width(425.).open(&mut self.window_ui.message_log).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                    if errors.is_empty() { ui.weak("No errors in this session."); }
                    for e in errors { ui.colored_label(ERROR, e); }
                });
            });
        }
    }
}

#[test]
fn portable_workspace_layout_round_trips_and_rejects_invalid_or_existing_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("layout.json");
    let mut state = default_layout(true);
    state.hide_details = true;
    state.hide_viewport_ui = true;
    let layout = LayoutFile { version: 1, name: "Studio".into(), layout: state };
    export_layout(&path, &layout)?;
    assert_eq!(layout_file(&path)?.layout, state);
    assert!(export_layout(&path, &layout).is_err());
    let broken = tmp.path().join("bad.json");
    let mut impossible = state;
    impossible.viewport_layout = 51;
    fs::write(&broken, serde_json::to_vec(&LayoutFile { version: 1, name: "Studio".into(), layout: impossible })?)?;
    assert!(layout_file(&broken).is_err());
    let old: LayoutPreset = serde_json::from_str(r#"{"viewport_layout":0,"browser_dock":0,"browser_visible":false,"sidebar_visible":true,"outliner_fraction":null}"#)?;
    assert!(!old.hide_details && !old.hide_viewport_ui);
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "native wgpu verifies searchable Window controls and persisted panels"]
fn window_menu_opens_panels_and_persists_layout_after_reopen() -> Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let tmp = tempfile::tempdir()?;
    let project = Project::create(tmp.path(), "Workspace Test")?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1380., 850.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, id| {
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).expect(id).center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        for _ in 0..3 { draw(app, vec![]); }
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    app.window_ui.query = "world settings".into();
    click(&mut app, "window-menu");
    click(&mut app, "window-world");
    assert!(app.chrome.world && !app.window_ui.hide_details);
    app.window_ui.query = "show viewport toolbar".into();
    click(&mut app, "window-menu");
    click(&mut app, "window-viewport-toolbar");
    assert!(app.window_ui.hide_viewport_toolbar);
    app.window_ui.name = "Review".into();
    app.window_ui.path = "review.layout.json".into();
    app.transfer_layout(Transfer::Export)?;
    app.recall_layout_preset(default_layout(false));
    assert!(!app.window_ui.hide_viewport_toolbar);
    app.transfer_layout(Transfer::Import)?;
    assert!(app.window_ui.hide_viewport_toolbar && app.chrome.world);
    assert!(app.settings.layouts.contains_key("Review"));
    let root = app.project.root.clone();
    let mut reopened = Editor::from_project(Viewport::new(&gpu), Project::open_existing(&root)?)?;
    assert!(reopened.window_ui.hide_viewport_toolbar && reopened.chrome.world);
    reopened.remove_named_layout("Review")?;
    assert!(!reopened.settings.layouts.contains_key("Review"));
    assert!(root.join("review.layout.json").is_file());
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "native wgpu verifies actual Window menu and environment actor editing"]
fn environment_mixer_creates_missing_roles_and_preserves_authored_fog() -> Result<()> {
    use crate::project::{SceneActor, SceneActorKind, OUTDOOR_ACTORS};
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Lighting Setup")?;
    let local = project.place_scene_actor(SceneActorKind::DirectionalLight, Vec3::ZERO)?;
    let fog = project.place_scene_actor(SceneActorKind::HeightFog, Vec3::new(0., 9., 0.))?;
    let Some(SceneActor::HeightFog(settings)) = &mut project.actors[fog].scene else { unreachable!() };
    settings.density = 0.042;
    let original = project.actors[fog].scene;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1380., 850.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, id| {
        for _ in 0..2 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).expect(id).center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    app.window_ui.query = "environment light mixer".into();
    click(&mut app, "window-menu");
    click(&mut app, "window-environment-mixer");
    assert!(app.environment_mixer.open);
    click(&mut app, "test-env-add-missing");
    assert_eq!(app.project.actors.len(), 6);
    assert!(OUTDOOR_ACTORS.into_iter().all(|(kind, _)| app.project.outdoor_role(kind).is_some()));
    assert_ne!(app.project.outdoor_role(SceneActorKind::DirectionalLight), Some(local));
    assert_eq!(app.project.actors[fog].scene, original);
    assert_eq!(app.project.actors[fog].position.y, 9.);
    click(&mut app, "test-env-select-fog");
    draw(&mut app, vec![]);
    assert!(ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-env-fog-height"))).is_some());
    click(&mut app, "test-env-fog-visible");
    assert!(!app.project.actors[fog].visible);
    app.run_command(&ctx, commands::Action::Undo);
    assert!(app.project.actors[fog].visible);
    app.run_command(&ctx, commands::Action::Redo);
    assert!(!app.project.actors[fog].visible);
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.actors[fog].scene, original);
    assert!(!reopened.actors[fog].visible);
    assert_eq!(reopened.actors.len(), 6);
    Ok(())
}
