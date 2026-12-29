use super::{commands::Action, *};
use crate::{launcher::{ContentRelinkPrompt, RelinkChoice}, project::{Level, MissingContentAsset}};
use std::{fs, path::Path};
use anyhow::{Context as _, Result};

#[path = "fbx_camera.rs"]
mod fbx_camera;

#[derive(Clone, Debug)]
enum Destination { Level(Level, bool), Blank(Level), Project(PathBuf, bool) }

#[derive(Clone, Debug)]
enum Prompt { New, Open, Asset, Copy, SelectSave, Export, ExportUsd, Zip, Switch(Destination), Recover(Destination), Relink(Destination, ContentRelinkPrompt) }

#[derive(Default)]
pub(super) struct FileUi {
    query: String,
    value: String,
    prompt: Option<Prompt>,
    fbx_camera: Option<fbx_camera::PendingCameraImport>,
    error: Option<String>,
    save_checked: bool,
    levels: Vec<Level>,
    recent_levels: Vec<Level>,
    recent_projects: Vec<PathBuf>,
    recent_assets: Vec<String>,
}

impl FileUi {
    pub(super) fn modal_open(&self) -> bool { self.prompt.is_some() || self.fbx_camera.is_some() }
}

impl Editor {
    fn file_refresh(&mut self) {
        self.file_ui.levels = self.project.levels().unwrap_or_default();
        self.file_ui.recent_levels = self.project.recent_levels();
        self.file_ui.recent_projects = crate::launcher::recent_project_paths();
        self.file_ui.recent_assets = read_recent_assets(&self.project.root);
    }

    pub(super) fn note_file_asset(&mut self, index: usize) {
        let Some(asset) = self.project.assets.get(index) else { return; };
        let key = asset.file.clone();
        if self.file_ui.recent_assets.is_empty() {
            self.file_ui.recent_assets = read_recent_assets(&self.project.root);
        }
        if self.file_ui.recent_assets.first() == Some(&key) { return; }
        self.file_ui.recent_assets.retain(|old| old != &key);
        self.file_ui.recent_assets.insert(0, key);
        self.file_ui.recent_assets.truncate(12);
        if let Err(e) = write_recent_assets(&self.project.root, &self.file_ui.recent_assets) {
            self.status = (false, format!("Could not save recent assets: {e:#}"));
        }
    }

    fn open_file_asset(&mut self, index: usize) {
        self.selected_asset = Some(index);
        self.open_mesh_editor(index);
    }

    pub(super) fn file_command(&mut self, action: Action) {
        let prompt = match action {
            Action::LevelNew => Prompt::New,
            Action::LevelOpen => Prompt::Open,
            Action::AssetOpen => Prompt::Asset,
            Action::SaveAs => Prompt::Copy,
            Action::ChooseSave => Prompt::SelectSave,
            Action::ExportAll => Prompt::Export,
            Action::ExportUsd => Prompt::ExportUsd,
            Action::ZipProject => Prompt::Zip,
            Action::ProjectDirectory => {
                if let Err(e) = open_directory(&self.project.root) {
                    self.status = (false, format!("Could not open project directory: {e:#}"));
                }
                return;
            }
            _ => return,
        };
        self.file_refresh();
        self.file_ui.error = None;
        self.file_ui.value = match prompt {
            Prompt::Zip => format!("{}.zip", self.project.name()),
            Prompt::Export => "Exported Models".into(),
            Prompt::ExportUsd => "Scene.usda".into(),
            _ => String::new(),
        };
        self.file_ui.save_checked = self.dirty;
        self.file_ui.prompt = Some(prompt);
    }

    pub(super) fn render_file_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(350.);
        let now = ui.ctx().cumulative_pass_nr();
        if ui.ctx().data_mut(|d| {
            let id = egui::Id::new("file-menu-open-frame");
            let old = d.get_temp::<u64>(id);
            d.insert_temp(id, now);
            old.is_none_or(|n| n + 1 < now)
        }) {
            self.file_refresh();
        }
        ui.add(egui::TextEdit::singleline(&mut self.file_ui.query)
            .hint_text("Start typing to search").desired_width(340.));
        let q = self.file_ui.query.trim().to_lowercase();
        let contains = |title: &str| title.to_lowercase().contains(&q);
        let m = |section: &str, label: &str| contains(section) || contains(label);
        if ["New Level", "Open Level", "Recent Levels", "Open Asset", "Recent Assets"].iter().any(|n| m("Open", n)) {
            menu_section(ui, "OPEN");
            for a in [Action::LevelNew, Action::LevelOpen] {
                if m("Open", a.label()) { self.menu_action(ui, a); }
            }
            if m("Open", "Recent Levels") {
                ui.menu_button("Recent Levels", |ui| {
                    let levels = self.file_ui.recent_levels.clone();
                    if levels.is_empty() { ui.weak("No recent levels"); }
                    for l in levels {
                        if ui.button(l.label()).clicked() {
                            self.ask_switch(Destination::Level(l, false));
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.add_enabled(!self.file_ui.recent_levels.is_empty(), egui::Button::new("Clear Recent Levels")).clicked() {
                        match self.project.remember_level(true) {
                            Ok(()) => self.file_ui.recent_levels.clear(),
                            Err(e) => self.status = (false, format!("Could not clear recent levels: {e:#}")),
                        }
                        ui.close_menu();
                    }
                });
            }
            if q.is_empty() { ui.separator(); }
            if m("Open", Action::AssetOpen.label()) { self.menu_action(ui, Action::AssetOpen); }
            if m("Open", "Recent Assets") {
                ui.menu_button("Recent Assets", |ui| {
                    let assets: Vec<_> = self.file_ui.recent_assets.iter().filter_map(|key| {
                        self.project.assets.iter().position(|a| a.builtin.is_none() && a.file == *key)
                    }).collect();
                    if assets.is_empty() { ui.weak("No recent assets in this level"); }
                    for index in assets {
                        if ui.button(&self.project.assets[index].name).clicked() {
                            self.open_file_asset(index);
                            ui.close_menu();
                        }
                    }
                });
            }
        }
        for (section, actions) in [
            ("SAVE", &[Action::Save, Action::SaveAs, Action::SaveAll, Action::ChooseSave][..]),
            ("IMPORT/EXPORT", &[Action::Import, Action::ExportAll, Action::ExportModel, Action::ExportUsd]),
            ("PROJECT", &[Action::New, Action::Open, Action::ZipProject, Action::ProjectDirectory]),
        ] {
            let camera = section == "IMPORT/EXPORT" && m(section, "Import FBX Camera");
            let export_game = section == "IMPORT/EXPORT" && m(section, "Export Windows Game");
            if camera || export_game || actions.iter().any(|a| m(section, a.label())) || section == "PROJECT" && m(section, "Recent Projects") {
                menu_section(ui, section);
                for &a in actions { if m(section, a.label()) { self.menu_action(ui, a); } }
                if export_game {
                    let button = ui.add_enabled(cfg!(windows), egui::Button::new("Export Windows Game…"));
                    let button = button.on_disabled_hover_text("Open this project in the Windows build to export a Windows game.");
                    if button.clicked() {
                        ui.close_menu();
                        self.choose_windows_game_export();
                    }
                }
                if camera {
                    let button = ui.button("Import FBX Camera");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-import-fbx-camera"), button.rect));
                    if button.clicked() {
                        ui.close_menu();
                        let choose = || rfd::FileDialog::new().add_filter("FBX camera", &["fbx"]).pick_file();
                        #[cfg(test)]
                        let path = ui.ctx().data(|d| d.get_temp::<PathBuf>(egui::Id::new("test-fbx-camera-path")))
                            .or_else(choose);
                        #[cfg(not(test))]
                        let path = choose();
                        if let Some(path) = path {
                            if let Err(err) = self.begin_fbx_camera_import(&path) {
                                self.status = (false, format!("FBX camera import failed: {err:#}"));
                            }
                        }
                    }
                }
                if section == "PROJECT" && m(section, "Recent Projects") {
                    ui.menu_button("Recent Projects", |ui| {
                        let saved = self.file_ui.recent_projects.clone();
                        if saved.is_empty() { ui.weak("No recent projects"); }
                        for path in saved {
                            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
                            if ui.add_enabled(path.join(Project::MANIFEST).is_file(), egui::Button::new(name))
                                .on_hover_text(path.display().to_string()).clicked()
                            {
                                self.ask_switch(Destination::Project(path, false));
                                ui.close_menu();
                            }
                        }
                    });
                }
            }
        }
        if m("PLAY", "Mission Setup") {
            menu_section(ui, "PLAY");
            let button = ui.add_enabled(self.project.level == Level::Main, egui::Button::new("Mission Setup…"))
                .on_disabled_hover_text("Open Main to set up a mission for this project.");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("file-mission-setup"), button.rect));
            if button.clicked() {
                ui.close_menu();
                self.open_mission_setup();
            }
        }
        if contains("Exit") {
            menu_section(ui, "EXIT");
            if ui.button("Exit").clicked() {
                ui.close_menu();
                if self.dirty { self.exit_prompt = true; self.transport.playing = false; }
                else { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); }
            }
        }
    }

    fn ask_switch(&mut self, target: Destination) {
        if matches!(&target, Destination::Level(l, _) if l == &self.project.level) { self.file_ui.prompt = None; return; }
        self.file_ui.error = None;
        self.transport.playing = false;
        self.file_ui.prompt = Some(Prompt::Switch(target));
    }

    fn after_save_prompt(&mut self, target: Destination) -> Result<()> {
        let offered = match &target {
            Destination::Level(level, false) => self.project.level_has_recovery(level),
            Destination::Project(path, false) => Project::recovery_available(Project::workspace_path(path)),
            _ => false,
        };
        if offered {
            self.file_ui.error = None;
            self.file_ui.prompt = Some(Prompt::Recover(target));
            Ok(())
        } else {
            self.switch_or_relink(target)
        }
    }

    fn switch_or_relink(&mut self, target: Destination) -> Result<()> {
        match self.switch_file(target.clone()) {
            Err(error) if error.is::<MissingContentAsset>() => {
                let missing = error.downcast::<MissingContentAsset>()?;
                self.file_ui.prompt = Some(Prompt::Relink(target, ContentRelinkPrompt::new(missing)));
                Ok(())
            }
            result => result,
        }
    }

    fn switch_file(&mut self, target: Destination) -> Result<()> {
        let recovery_source = match &target {
            Destination::Level(level, true) => Some(level.clone()),
            Destination::Project(_, true) => Some(Level::Main),
            _ => None,
        };
        let (project, recovered, different_root) = match target {
            Destination::Level(level, true) => (
                Project::recover_as_new_level(&self.project.root, &level)?, true, false),
            Destination::Level(level, false) => (self.project.open_level(&level, false)?, false, false),
            Destination::Project(root, recovery) => (
                if recovery { Project::recover_as_new_level(Project::workspace_path(&root), &Level::Main)? } else { Project::open_existing(&root)? },
                recovery, true),
            Destination::Blank(level) => {
                self.project.write_new_level(&level, true)?;
                (self.project.open_level(&level, false)?, false, false)
            }
        };
        let name = project.level_name().to_owned();
        let editor = Editor::from_project(Viewport::new(&self.gpu.render_state()), project)?;
        let recent = if different_root { crate::launcher::remember_open_project(&editor.project.root) } else { Ok(()) }
            .and_then(|_| editor.project.remember_level(false));
        let mut old = std::mem::replace(self, editor);
        old.finish_project_switch(recovery_source.as_ref().map(|level| (self.project.root.as_path(), level)));
        if recovered { self.note_recovered_copy(); }
        else { self.status = (true, format!("Opened level {name}")); }
        if let Err(e) = recent { self.status = (false, format!("Opened {name}; recent list not saved: {e:#}")); }
        Ok(())
    }

    pub(super) fn file_window(&mut self, ctx: &egui::Context) {
        if let Some(pending) = self.file_ui.fbx_camera.take() {
            self.fbx_camera_take_window(ctx, pending);
            return;
        }
        let Some(prompt) = self.file_ui.prompt.take() else { return; };
        let prompt = match prompt {
            Prompt::Relink(target, mut repair) => {
                match repair.show(ctx) {
                    RelinkChoice::Waiting => self.file_ui.prompt = Some(Prompt::Relink(target, repair)),
                    RelinkChoice::Cancel => {},
                    RelinkChoice::Restore(donor) => {
                        let outcome = repair.missing.restore_from(&donor)
                            .and_then(|_| self.switch_or_relink(target.clone()));
                        if let Err(error) = outcome {
                            repair.error = Some(format!("{error:#}"));
                            self.file_ui.prompt = Some(Prompt::Relink(target, repair));
                        }
                    }
                }
                return;
            }
            other => other,
        };
        if let Prompt::Switch(target) = &prompt {
            if !self.dirty {
                if let Err(e) = self.after_save_prompt(target.clone()) {
                    self.status = (false, format!("Open failed: {e:#}"));
                }
                return;
            }
        }
        let mut chosen = None;
        let mut asset = None;
        let mut go = false;
        let mut alternate = false;
        let res = egui::Modal::new(egui::Id::new("file-workspace-dialog")).show(ctx, |ui| {
            ui.set_min_width(375.);
            ui.heading(match prompt {
                Prompt::New => "New Level", Prompt::Open => "Open Level",
                Prompt::Asset => "Open Asset", Prompt::Copy => "Save Current Level As",
                Prompt::SelectSave => "Choose Files to Save", Prompt::Export => "Export All",
                Prompt::ExportUsd => "Export Scene to USD",
                Prompt::Zip => "Zip Project", Prompt::Switch(_) => "Save changes to the current level?",
                Prompt::Recover(_) => "Recover the destination's autosave?",
                Prompt::Relink(_, _) => unreachable!("handled before the File dialog"),
            });
            if let Some(error) = &self.file_ui.error { ui.colored_label(ERROR, error); }
            match &prompt {
                Prompt::New | Prompt::Copy | Prompt::Export | Prompt::ExportUsd | Prompt::Zip => {
                    ui.label(match prompt {
                        Prompt::New => "Create an empty level in this project.",
                        Prompt::Copy => "Save a separate copy, then work in that level.",
                        Prompt::Export => "Export each placed mesh as a separate GLB in a new folder. Animation is not included.",
                        Prompt::ExportUsd => "Write an editable .usda scene in the project folder. Includes meshes, cameras and actor transform animation. No skeletal motion, audio or render effects.",
                        _ => "Archive the saved project and Content. Unsaved level edits are not included.",
                    });
                    ui.add(egui::TextEdit::singleline(&mut self.file_ui.value).hint_text("Name").desired_width(365.));
                    let confirm = ui.button(match prompt { Prompt::New => "Create", Prompt::Copy => "Save As", Prompt::Export | Prompt::ExportUsd => "Export", _ => "Create ZIP" });
                    #[cfg(test)] ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("file-confirm"), confirm.rect));
                    go = confirm.clicked();
                }
                Prompt::Open => {
                    ui.text_edit_singleline(&mut self.file_ui.value);
                    let q = self.file_ui.value.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(250.).show(ui, |ui| {
                        for l in &self.file_ui.levels {
                            if l.label().to_lowercase().contains(&q)
                                && ui.add_enabled(l != &self.project.level, egui::Button::new(l.label())).clicked() { chosen = Some(l.clone()); }
                        }
                    });
                }
                Prompt::Asset => {
                    ui.add(egui::TextEdit::singleline(&mut self.file_ui.value).hint_text("Filter mesh assets"));
                    let q = self.file_ui.value.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(250.).show(ui, |ui| {
                        let mut any = false;
                        for (i, a) in self.project.assets.iter().enumerate() {
                            if a.builtin.is_none() && a.name.to_lowercase().contains(&q) {
                                any = true;
                                if ui.button(&a.name).clicked() { asset = Some(i); }
                            }
                        }
                        if !any { ui.weak("No matching mesh assets"); }
                    });
                }
                Prompt::SelectSave => {
                    if self.dirty {
                        ui.checkbox(&mut self.file_ui.save_checked, self.project.level_name());
                    } else { ui.weak("No unsaved level files."); }
                    ui.small("Only the active level can have unsaved changes. Imported asset files are written on import.");
                    go = ui.add_enabled(self.dirty && self.file_ui.save_checked, egui::Button::new("Save Selected")).clicked();
                }
                Prompt::Switch(_) => {
                    ui.label("If opening fails, your current level stays open.");
                    ui.horizontal(|ui| {
                        go = ui.button("Save and Continue").clicked();
                        alternate = ui.button("Continue Without Saving").clicked();
                    });
                }
                Prompt::Relink(_, _) => unreachable!("handled before the File dialog"),
                Prompt::Recover(_) => {
                    ui.label("Open the autosave as a separate level. The original level and its Content are not copied or replaced.");
                    ui.horizontal(|ui| {
                        go = ui.button("Recover as New Level").clicked();
                        alternate = ui.button("Open Last Save").clicked();
                    });
                }
            }
            ui.button(if matches!(prompt, Prompt::Switch(_)) { "Keep Editing" } else { "Cancel" }).clicked()
        });
        if res.inner || res.should_close() { return; }
        if let Some(l) = chosen { self.ask_switch(Destination::Level(l, false)); return; }
        if let Some(i) = asset { self.open_file_asset(i); return; }
        if !go && !alternate { self.file_ui.prompt = Some(prompt); return; }
        let result = match &prompt {
            Prompt::New => Level::named(&self.file_ui.value).map(|l| self.ask_switch(Destination::Blank(l))),
            Prompt::Copy => self.file_save_as(),
            Prompt::SelectSave => if self.save() { Ok(()) } else { Err(anyhow::anyhow!("{}", self.status.1)) },
            Prompt::Export => self.export_level_models(),
            Prompt::ExportUsd => self.export_level_usd(),
            Prompt::Zip => self.zip_saved_project(),
            Prompt::Switch(target) => {
                if go && !self.save() { Err(anyhow::anyhow!("{}", self.status.1)) }
                else { self.after_save_prompt(target.clone()) }
            }
            Prompt::Recover(target) => {
                let target = match target.clone() {
                    Destination::Level(l, _) => Destination::Level(l, go),
                    Destination::Project(p, _) => Destination::Project(p, go),
                    Destination::Blank(l) => Destination::Blank(l),
                };
                self.switch_or_relink(target)
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.file_ui.error = Some(format!("{e:#}"));
            self.file_ui.prompt = Some(prompt);
        }
    }

    fn file_save_as(&mut self) -> Result<()> {
        let next = Level::named(&self.file_ui.value)?;
        self.project.write_new_level(&next, false)?;
        self.finish_autosave(false);
        self.project.level = next;
        self.dirty = false;
        self.status = (true, format!("Saved and opened level {}", self.project.level_name()));
        self.project.remember_level(false)?;
        Ok(())
    }
}

fn read_recent_assets(root: &Path) -> Vec<String> {
    use std::io::Read;
    fs::File::open(root.join("recent-assets.json")).ok()
        .and_then(|f| serde_json::from_reader::<_, Vec<String>>(f.take(8192)).ok())
        .unwrap_or_default().into_iter().take(12).collect()
}

fn write_recent_assets(root: &Path, keys: &[String]) -> Result<()> {
    let mut out = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(out.as_file_mut(), keys)?;
    out.persist(root.join("recent-assets.json"))?;
    Ok(())
}

fn open_directory(path: &Path) -> Result<()> {
    let program = if cfg!(windows) { "explorer.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(program).arg(path).spawn().context("start file manager")?;
    Ok(())
}

impl Editor {
    fn export_level_usd(&mut self) -> Result<()> {
        let destination = self.project.root.join(usd_output_name(&self.file_ui.value)?);
        let report = crate::usd_export::export_scene(&self.project, &destination)?;
        self.status = (true, format!(
            "Exported {} meshes, {} cameras and {} animated actors to {} ({} unsupported actors skipped).",
            report.mesh_actors, report.cameras, report.animated_actors,
            destination.display(), report.skipped_actors,
        ));
        Ok(())
    }

    fn export_level_models(&mut self) -> Result<()> {
        let destination = self.project.root.join(output_name(&self.file_ui.value)?);
        anyhow::ensure!(!destination.exists(), "The export folder already exists");
        let staging = tempfile::Builder::new().prefix(".mesh-export-").tempdir_in(&self.project.root)?;
        let mut count = 0;
        for (index, a) in self.project.actors.iter().enumerate() {
            if a.scene.is_some() { continue; }
            let Some(asset) = self.project.assets.get(a.asset) else { continue; };
            if asset.mesh.vertices.is_empty() { continue; }
            let mut mesh = asset.mesh.clone();
            let matrix = a.transform();
            let normals = matrix.inverse().transpose();
            for v in &mut mesh.vertices {
                v.position = matrix.transform_point3(Vec3::from_array(v.position)).to_array();
                v.normal = normals.transform_vector3(Vec3::from_array(v.normal)).normalize_or_zero().to_array();
            }
            let stem: String = a.name.chars().take(48)
                .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect();
            crate::model_export::write(&staging.path().join(format!("{:04}-{stem}.glb", index+1)), &mesh)?;
            count += 1;
        }
        anyhow::ensure!(count > 0, "No placed mesh geometry to export");
        anyhow::ensure!(!destination.exists(), "The export folder already exists");
        fs::rename(staging.path(), &destination).context("publish model export folder")?;
        self.status = (true, format!("Exported {count} meshes to {}", destination.display()));
        Ok(())
    }

    fn zip_saved_project(&mut self) -> Result<()> {
        let name = output_name(&self.file_ui.value)?;
        anyhow::ensure!(name.to_ascii_lowercase().ends_with(".zip"), "The archive name must end in .zip");
        let path = self.project.root.join(name);
        self.project.zip_saved(&path)?;
        self.status = (true, format!("Archived saved project to {}", path.display()));
        Ok(())
    }
}

fn usd_output_name(name: &str) -> Result<String> {
    let stem = output_name(name)?;
    match Path::new(stem).extension().and_then(|ext| ext.to_str()) {
        None => Ok(format!("{stem}.usda")),
        Some(ext) if ext.eq_ignore_ascii_case("usda") => Ok(stem.to_owned()),
        _ => anyhow::bail!("Use .usda for an editable USD scene"),
    }
}

#[test]
fn usd_export_dialog_requires_a_safe_usda_filename() -> Result<()> {
    assert_eq!(usd_output_name("Scène 1")?, "Scène 1.usda");
    assert_eq!(usd_output_name("Scene.USDA")?, "Scene.USDA");
    for unsafe_name in ["", "../scene", "C:/scene.usda", "NUL.usda", "scene.usd", "scene.usdz"] {
        assert!(usd_output_name(unsafe_name).is_err(), "{unsafe_name}");
    }
    Ok(())
}

fn output_name(name: &str) -> Result<&str> {
    let n = name.trim();
    let base = n.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    anyhow::ensure!(!n.is_empty() && n.len() <= 96 && !n.ends_with('.') && !n.starts_with('.')
        && !n.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '|' | '"' | '?' | '*'))
        && !matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"),
        "Use a simple file or folder name without a path");
    Ok(n)
}

#[cfg(test)]
#[test]
#[ignore = "native GPU tests File menu actions and editor transitions"]
fn file_menu_saves_a_copy_and_failed_switch_keeps_edits() -> Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let tmp = tempfile::tempdir()?;
    let project = Project::create(tmp.path(), "File Workflow")?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1380., 850.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, id: egui::Id| {
        let pos = ctx.data(|d| d.get_temp::<Rect>(id)).expect("File menu control").center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        for _ in 0..2 { draw(app, vec![]); }
    };
    app.project.place_scene_actor(crate::project::SceneActorKind::PointLight, Vec3::ONE)?;
    app.dirty = true;
    for _ in 0..3 { draw(&mut app, vec![]); }
    click(&mut app, egui::Id::new("file-command-menu"));
    click(&mut app, egui::Id::new(("command-menu", Action::SaveAs as u8)));
    assert!(matches!(app.file_ui.prompt, Some(Prompt::Copy)));
    app.file_ui.value = "Take 2".into();
    draw(&mut app, vec![]);
    click(&mut app, egui::Id::new("file-confirm"));
    assert_eq!(app.project.level_name(), "Take 2");
    assert!(!app.dirty);
    assert_eq!(Project::open_existing(&app.project.root)?.actors.len(), 0);
    assert_eq!(app.project.open_level(&Level::named("Take 2")?, false)?.actors.len(), 1);
    app.project.place_scene_actor(crate::project::SceneActorKind::CineCamera, Vec3::ZERO)?;
    app.dirty = true;
    assert!(app.switch_file(Destination::Level(Level::named("Missing")?, false)).is_err());
    assert!(app.dirty);
    assert_eq!(app.project.actors.len(), 2);
    draw(&mut app, vec![]);
    click(&mut app, egui::Id::new("file-command-menu"));
    click(&mut app, egui::Id::new(("command-menu", Action::ExportUsd as u8)));
    assert!(matches!(app.file_ui.prompt, Some(Prompt::ExportUsd)));
    let export = app.project.root.join("Scene.usda");
    click(&mut app, egui::Id::new("file-confirm"));
    let stage = fs::read_to_string(&export)?;
    assert!(stage.starts_with("#usda 1.0") && stage.contains("def Camera"));
    assert_eq!(app.project.open_level(&Level::named("Take 2")?, false)?.actors.len(), 1);
    assert!(app.dirty, "export does not save or alter the current level");
    app.ask_switch(Destination::Level(Level::Main, false));
    draw(&mut app, vec![]);
    assert!(matches!(app.file_ui.prompt, Some(Prompt::Switch(_))));
    assert_eq!(app.project.level_name(), "Take 2");
    assert_eq!(app.project.actors.len(), 2);
    Ok(())
}
