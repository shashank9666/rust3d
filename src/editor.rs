mod sequencer;
use crate::sequence::{Pose, Transport};
use crate::settings::EditorSettings;
use crate::{
    project::Project,
    viewport::{GpuMesh, Instance, OrbitCamera, Viewport},
};
use eframe::egui::{self, Color32 as C, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use glam::Vec3;
#[cfg(test)]
mod tests;
use std::path::PathBuf;

const BG: C = C::from_rgb(18, 18, 18);
const PANEL: C = C::from_rgb(30, 30, 30);
const TOOL: C = C::from_rgb(38, 38, 38);
const LINE: C = C::from_rgb(56, 56, 56);
const TEXT: C = C::from_rgb(223, 223, 223);
const DIM: C = C::from_rgb(151, 151, 151);
const BLUE: C = C::from_rgb(0, 114, 210);
const ERROR: C = C::from_rgb(240, 122, 122);

pub struct Editor {
    project: Project,
    gpu: Viewport,
    meshes: Vec<GpuMesh>,
    camera: OrbitCamera,
    selected_asset: Option<usize>,
    selected_actor: Option<usize>,
    assets_search: String,
    actors_search: String,
    import_path: String,
    import_into_level: bool,
    settings: EditorSettings,
    preferences: Option<EditorSettings>,
    preferences_error: Option<String>,
    show_import: bool,
    show_content: bool,
    show_sequencer: bool,
    transport: Transport,
    track_search: String,
    pose_draft: Option<(usize, u32, Pose)>,
    dirty: bool,
    exit_prompt: bool,
    status: (bool, String),
}

pub(crate) fn theme(ctx: &egui::Context) {
    let mut visual = egui::Visuals::dark();
    visual.window_fill = PANEL;
    visual.panel_fill = PANEL;
    visual.extreme_bg_color = BG;
    visual.faint_bg_color = C::from_rgb(25, 25, 25);
    visual.override_text_color = Some(TEXT);
    visual.selection.bg_fill = BLUE;
    visual.selection.stroke = Stroke::new(1_f32, C::WHITE);
    visual.widgets.inactive.bg_fill = TOOL;
    visual.widgets.inactive.weak_bg_fill = TOOL;
    visual.widgets.hovered.bg_fill = C::from_rgb(53, 53, 53);
    visual.widgets.hovered.weak_bg_fill = visual.widgets.hovered.bg_fill;
    visual.widgets.active.bg_fill = C::from_rgb(0, 83, 157);
    visual.widgets.active.weak_bg_fill = visual.widgets.active.bg_fill;
    ctx.set_visuals(visual);
}

fn surface(fill: C, margin: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .inner_margin(margin)
        .stroke(Stroke::new(1_f32, LINE))
}

#[derive(Clone, Copy)]
enum Icon {
    Mesh,
    Folder,
    Import,
    Save,
    Scene,
    Focus,
    Add,
}

fn glyph(ui: &mut egui::Ui, icon: Icon, size: f32, color: C) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_glyph(ui.painter(), rect, icon, color);
}

fn paint_glyph(p: &egui::Painter, rect: Rect, icon: Icon, color: C) {
    let pt = |x: f32, y: f32| rect.min + egui::vec2(x * rect.width(), y * rect.height());
    let pen = Stroke::new((rect.width() * 0.075).clamp(1.15, 2.0), color);
    let path = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| pt(x, y)).collect(),
            pen,
        ));
    };
    match icon {
        Icon::Mesh => {
            path(&[
                (0.5, 0.08),
                (0.88, 0.29),
                (0.88, 0.71),
                (0.5, 0.92),
                (0.12, 0.71),
                (0.12, 0.29),
                (0.5, 0.08),
            ]);
            path(&[(0.12, 0.29), (0.5, 0.5), (0.88, 0.29)]);
            path(&[(0.5, 0.5), (0.5, 0.92)]);
        }
        Icon::Folder => path(&[
            (0.09, 0.27),
            (0.35, 0.27),
            (0.44, 0.37),
            (0.9, 0.37),
            (0.9, 0.79),
            (0.09, 0.79),
            (0.09, 0.27),
        ]),
        Icon::Import => {
            path(&[(0.2, 0.56), (0.2, 0.81), (0.8, 0.81), (0.8, 0.56)]);
            path(&[(0.5, 0.14), (0.5, 0.63)]);
            path(&[(0.32, 0.45), (0.5, 0.63), (0.68, 0.45)]);
        }
        Icon::Save => {
            path(&[
                (0.18, 0.15),
                (0.69, 0.15),
                (0.84, 0.31),
                (0.84, 0.85),
                (0.18, 0.85),
                (0.18, 0.15),
            ]);
            path(&[(0.35, 0.15), (0.35, 0.4), (0.65, 0.4), (0.65, 0.15)]);
            path(&[(0.34, 0.85), (0.34, 0.59), (0.68, 0.59), (0.68, 0.85)]);
        }
        Icon::Scene => {
            path(&[(0.13, 0.28), (0.13, 0.77), (0.34, 0.77)]);
            path(&[(0.13, 0.51), (0.34, 0.51)]);
            for y in [0.25, 0.51, 0.77] {
                path(&[(0.36, y), (0.82, y)]);
            }
        }
        Icon::Focus => {
            for (x, y, dx, dy) in [
                (0.13, 0.13, 0.25, 0.25),
                (0.87, 0.13, -0.25, 0.25),
                (0.13, 0.87, 0.25, -0.25),
                (0.87, 0.87, -0.25, -0.25),
            ] {
                path(&[(x + dx, y), (x, y), (x, y + dy)]);
            }
        }
        Icon::Add => {
            path(&[(0.19, 0.5), (0.81, 0.5)]);
            path(&[(0.5, 0.19), (0.5, 0.81)]);
        }
    }
}

fn tool(ui: &mut egui::Ui, icon: Icon, label: &str, enabled: bool) -> egui::Response {
    let width = 35. + label.chars().count() as f32 * 7.;
    let (id, rect) = ui.allocate_space(Vec2::new(width, 29.));
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter();
    let bg = if response.is_pointer_button_down_on() {
        BLUE
    } else if response.hovered() && enabled {
        C::from_rgb(58, 58, 58)
    } else {
        TOOL
    };
    p.rect(rect, 3., bg, Stroke::new(1_f32, LINE), StrokeKind::Inside);
    let color = if enabled { TEXT } else { DIM };
    paint_glyph(
        p,
        Rect::from_center_size(
            Pos2::new(rect.left() + 15., rect.center().y),
            Vec2::splat(17.),
        ),
        icon,
        color,
    );
    p.text(
        Pos2::new(rect.left() + 28., rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.),
        color,
    );
    response
}

impl Editor {
    pub fn new(cc: &eframe::CreationContext<'_>, root: PathBuf) -> anyhow::Result<Self> {
        theme(&cc.egui_ctx);
        let state = cc
            .wgpu_render_state
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("the native GPU renderer could not be initialized"))?;
        Self::from_project(Viewport::new(state), Project::open(&root)?)
    }

    pub(crate) fn from_project(gpu: Viewport, project: Project) -> anyhow::Result<Self> {
        let meshes = project
            .assets
            .iter()
            .map(|asset| gpu.upload(&asset.mesh))
            .collect();
        let mut settings_error = None;
        let settings = EditorSettings::load(&project.root.join("editor-preferences.json"))
            .unwrap_or_else(|err| {
                settings_error = Some(format!("Editor preferences: {err:#}"));
                EditorSettings::default()
            });
        let mut editor = Self {
            project,
            gpu,
            meshes,
            camera: OrbitCamera::default(),
            selected_asset: None,
            selected_actor: None,
            assets_search: String::new(),
            actors_search: String::new(),
            import_path: String::new(),
            import_into_level: false,
            settings,
            preferences: None,
            preferences_error: None,
            show_import: false,
            show_content: true,
            show_sequencer: false,
            transport: Transport::default(),
            track_search: String::new(),
            pose_draft: None,
            dirty: false,
            exit_prompt: false,
            status: (true, "Ready · Import a mesh to begin".to_owned()),
        };
        if let Some(error) = settings_error {
            editor.status = (false, error);
        }
        if !editor.project.actors.is_empty() {
            editor.selected_actor = Some(0);
            editor.frame_selected();
        }
        Ok(editor)
    }

    fn import_file(&mut self, path: PathBuf) -> bool {
        match self.project.import(&path) {
            Ok(index) => {
                let asset = &self.project.assets[index];
                self.meshes.push(self.gpu.upload(&asset.mesh));
                self.status = (
                    true,
                    format!("Imported {} · select Add to Scene to place it", asset.name),
                );
                self.selected_asset = Some(index);
                self.assets_search.clear();
                self.show_content = true;
                self.dirty = true;
                true
            }
            Err(error) => {
                self.status = (false, format!("{error:#}"));
                false
            }
        }
    }

    fn place_selected(&mut self) {
        let Some(asset) = self.selected_asset else {
            return;
        };
        match self.project.place(asset) {
            Ok(index) => {
                self.selected_actor = Some(index);
                self.actors_search.clear();
                self.dirty = true;
                self.status = (
                    true,
                    format!("Added {} to the scene", self.project.actors[index].name),
                );
                if index == 0 {
                    self.frame_selected();
                }
            }
            Err(err) => self.status = (false, format!("{err:#}")),
        }
    }

    fn frame_selected(&mut self) {
        if let Some((index, actor)) = self
            .selected_actor
            .and_then(|i| self.project.actors.get(i).map(|a| (i, a)))
        {
            let mut actor = actor.clone();
            if let Some(pose) = self.animated_pose(index) {
                pose.apply(&mut actor);
            }
            let (center, radius) = self.project.assets[actor.asset].mesh.center_radius();
            self.camera.frame(
                actor.transform().transform_point3(center),
                radius * actor.scale,
            );
        } else {
            self.camera = OrbitCamera::default();
        }
    }

    fn save(&mut self) -> bool {
        match self.project.save() {
            Ok(()) => {
                self.dirty = false;
                self.status = (true, "Scene saved".to_owned());
                true
            }
            Err(err) => {
                self.status = (false, format!("Save failed: {err:#}"));
                false
            }
        }
    }

    fn editor_menus(&mut self, ui: &mut egui::Ui) {
        egui::menu::bar(ui, |ui| {
            ui.menu_button("File", |ui| {
                ui.set_min_width(218.);
                menu_section(ui, "SAVE");
                if ui
                    .add(egui::Button::new("Save Current Level").shortcut_text("Ctrl+S"))
                    .clicked()
                {
                    self.save();
                    ui.close_menu();
                }
                ui.separator();
                menu_section(ui, "IMPORT");
                if ui.button("Import Into Level…").clicked() {
                    ui.close_menu();
                    self.open_import(true);
                }
                ui.separator();
                if ui.button("Exit").clicked() {
                    ui.close_menu();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                ui.set_min_width(218.);
                menu_section(ui, "EDIT");
                if ui
                    .add_enabled(
                        self.selected_actor.is_some(),
                        egui::Button::new("Duplicate").shortcut_text("Ctrl+D"),
                    )
                    .clicked()
                {
                    self.duplicate_selected();
                    ui.close_menu();
                }
                if ui
                    .add_enabled(
                        self.selected_actor.is_some(),
                        egui::Button::new("Delete").shortcut_text("Del"),
                    )
                    .clicked()
                {
                    self.remove_selected();
                    ui.close_menu();
                }
                ui.separator();
                menu_section(ui, "CONFIGURATION");
                if ui
                    .add(egui::Button::new("Editor Preferences…").shortcut_text("Ctrl+Alt+E"))
                    .clicked()
                {
                    self.open_preferences();
                    ui.close_menu();
                }
            });
            ui.menu_button("Window", |ui| {
                menu_section(ui, "LEVEL EDITOR");
                ui.menu_button("Cinematics", |ui| {
                    if ui
                        .selectable_label(self.show_sequencer, "Sequencer")
                        .clicked()
                    {
                        self.toggle_sequencer();
                        ui.close_menu();
                    }
                });
                ui.checkbox(&mut self.show_content, "Content Browser");
            });
        });
    }

    fn open_preferences(&mut self) {
        self.preferences = Some(self.settings.clone());
        self.preferences_error = None;
    }

    fn duplicate_selected(&mut self) {
        let Some(actor) = self
            .selected_actor
            .and_then(|index| self.project.actors.get(index))
            .cloned()
        else {
            return;
        };
        match self.project.place(actor.asset) {
            Ok(index) => {
                let dup = &mut self.project.actors[index];
                dup.position = actor.position;
                dup.rotation = actor.rotation;
                dup.scale = actor.scale;
                dup.visible = actor.visible;
                self.selected_actor = Some(index);
                self.selected_asset = Some(actor.asset);
                self.actors_search.clear();
                self.dirty = true;
                self.status = (true, format!("Duplicated {}", actor.name));
            }
            Err(err) => self.status = (false, format!("{err:#}")),
        }
    }

    fn open_import(&mut self, into_level: bool) {
        self.import_into_level = into_level;
        #[cfg(target_os = "windows")]
        {
            let title = if into_level {
                "Import Into Level"
            } else {
                "Import"
            };
            if let Some(paths) = rfd::FileDialog::new()
                .set_title(title)
                .add_filter("Supported 3D meshes", crate::import::EXTENSIONS)
                .add_filter("GLB", &["glb"])
                .add_filter("FBX", &["fbx"])
                .add_filter("VRM", &["vrm"])
                .add_filter("OBJ", &["obj"])
                .pick_files()
            {
                self.import_paths(paths, into_level);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.show_import = true;
        }
    }

    fn import_paths(&mut self, paths: Vec<PathBuf>, into_level: bool) {
        let mut errors = vec![];
        let mut succeeded = 0;
        for path in paths {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if self.import_file(path) {
                succeeded += 1;
                if into_level {
                    self.place_selected();
                    if !self.status.0 {
                        errors.push(format!("{name}: {}", self.status.1));
                    }
                }
            } else {
                errors.push(format!("{name}: {}", self.status.1));
            }
        }
        if !errors.is_empty() {
            self.status = (
                false,
                format!("Imported {succeeded} file(s). {}", errors.join("; ")),
            );
        }
    }

    fn preferences_dialog(&mut self, ctx: &egui::Context) {
        let mut apply = false;
        let mut cancel = false;
        let Some(draft) = &mut self.preferences else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::new("editor_preferences")).show(ctx, |ui| {
            ui.set_min_width(390.);
            ui.heading("Editor Preferences");
            ui.small("Level Editor  /  Viewports  /  Grid Snapping");
            ui.separator();
            draft.show(ui);
            if let Some(error) = &self.preferences_error {
                ui.colored_label(ERROR, error);
            }
            ui.separator();
            ui.horizontal(|ui| {
                let button = ui.add(egui::Button::new("Apply").fill(BLUE));
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("test-preferences-apply"), button.rect)
                });
                apply = button.clicked();
                cancel = ui.button("Cancel").clicked();
                if ui.button("Reset Defaults").clicked() {
                    *draft = EditorSettings::default();
                }
            });
        });
        if apply {
            match draft.save(&self.project.root.join("editor-preferences.json")) {
                Ok(()) => {
                    self.settings = draft.clone();
                    self.preferences = None;
                    self.preferences_error = None;
                    self.status = (true, "Editor preferences saved".into());
                }
                Err(err) => self.preferences_error = Some(format!("{err:#}")),
            }
        } else if cancel || modal.should_close() {
            self.preferences = None;
            self.preferences_error = None;
        }
    }

    fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .frame(surface(TOOL, 6))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    glyph(ui, Icon::Mesh, 22., C::from_rgb(102, 173, 239));
                    ui.label(RichText::new("Rust Engine 5").strong().size(18.));
                    ui.separator();
                    self.editor_menus(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new("EDITOR  •  0.3").color(DIM).size(11.));
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if tool(ui, Icon::Save, "Save All", true)
                        .on_hover_text("Ctrl+S")
                        .clicked()
                    {
                        self.save();
                    }
                    if tool(ui, Icon::Import, "Import", true).clicked() {
                        self.open_import(false);
                    }
                    if tool(
                        ui,
                        Icon::Focus,
                        "Frame Selected",
                        self.selected_actor.is_some(),
                    )
                    .on_hover_text("F")
                    .clicked()
                    {
                        self.frame_selected();
                    }
                    if tool(ui, Icon::Scene, "Sequencer", true).clicked() {
                        self.toggle_sequencer();
                    }
                    ui.separator();
                    ui.label(
                        RichText::new(if self.dirty {
                            "Untitled Scene *"
                        } else {
                            "Untitled Scene"
                        })
                        .color(DIM),
                    );
                });
            });
    }

    fn sidebars(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("scene_inspector")
            .default_width(300.)
            .width_range(232. ..=480.)
            .frame(surface(PANEL, 8))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    glyph(ui, Icon::Scene, 15., DIM);
                    ui.label(RichText::new("Outliner").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.small(format!("{} objects", self.project.actors.len()));
                    });
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.actors_search)
                        .hint_text("Search scene")
                        .desired_width(ui.available_width()),
                );
                let filter = self.actors_search.trim().to_lowercase();
                let list_height = (ui.available_height() * 0.38).clamp(65., 200.);
                egui::ScrollArea::vertical()
                    .id_salt("outliner_rows")
                    .max_height(list_height)
                    .min_scrolled_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.project.actors.is_empty() {
                            ui.label(RichText::new("No objects placed").color(DIM));
                        }
                        for (i, actor) in self.project.actors.iter_mut().enumerate() {
                            if !actor.name.to_lowercase().contains(&filter) {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                self.dirty |= ui
                                    .checkbox(&mut actor.visible, "")
                                    .on_hover_text("Viewport visibility")
                                    .changed();
                                glyph(ui, Icon::Mesh, 13., DIM);
                                let row = ui
                                    .selectable_label(self.selected_actor == Some(i), &actor.name);
                                if row.clicked() {
                                    if self.selected_actor != Some(i) {
                                        self.pose_draft = None;
                                    }
                                    self.selected_actor = Some(i);
                                    self.selected_asset = Some(actor.asset);
                                }
                            });
                        }
                    });
                ui.separator();
                ui.label(RichText::new("Details").strong());
                let Some(index) = self.selected_actor else {
                    ui.label(RichText::new("Select an object in the Outliner.").color(DIM));
                    return;
                };
                let mut actor = self.project.actors[index].clone();
                let animated = self.animated_pose(index);
                if let Some(pose) = animated {
                    pose.apply(&mut actor);
                }
                let initial_pose = Pose::capture(&actor);
                let mut changed = false;
                let mut delete = false;
                egui::ScrollArea::vertical()
                    .id_salt("object_details")
                    .show(ui, |ui| {
                        ui.label(RichText::new(&actor.name).strong().size(16.));
                        ui.add(egui::Label::new(&self.project.assets[actor.asset].name).truncate());
                        ui.separator();
                        ui.label(RichText::new("Transform").strong());
                        if animated.is_some() {
                            ui.small("Sequence preview · Key Transform to save edits");
                        }
                        ui.small("Location");
                        changed |= xyz(
                            ui,
                            &mut actor.position,
                            -100_000. ..=100_000.,
                            0.05,
                            self.settings
                                .translation_snap
                                .then_some(self.settings.translation_step),
                        );
                        ui.small("Rotation (degrees)");
                        changed |= xyz(
                            ui,
                            &mut actor.rotation,
                            -360_000. ..=360_000.,
                            0.25,
                            self.settings
                                .rotation_snap
                                .then_some(self.settings.rotation_step),
                        );
                        ui.horizontal(|ui| {
                            ui.small("Uniform scale");
                            let response = ui.add(
                                egui::DragValue::new(&mut actor.scale)
                                    .range(0.001..=1000.)
                                    .speed(
                                        self.settings
                                            .scale_snap
                                            .then_some(self.settings.scale_step)
                                            .map_or(0.01, |v| f64::from(v) / 3.),
                                    ),
                            );
                            if response.changed() {
                                actor.scale = snapped(
                                    actor.scale,
                                    self.settings.scale_snap.then_some(self.settings.scale_step),
                                    0.001..=1000.,
                                );
                                changed = true;
                            }
                        });
                        ui.separator();
                        delete = ui.button("Remove from Scene").clicked();
                    });
                if delete {
                    self.remove_selected();
                } else if changed {
                    let pose = Pose::capture(&actor);
                    if pose != initial_pose {
                        self.transport.playing = false;
                        if animated.is_some() {
                            self.pose_draft = Some((index, self.transport.frame(), pose));
                        } else {
                            pose.apply(&mut self.project.actors[index]);
                            self.dirty = true;
                        }
                    }
                }
            });
    }

    fn remove_selected(&mut self) {
        if let Some(i) = self.selected_actor.take() {
            let removed = self.project.actors.remove(i);
            self.project.sequence.actor_removed(i);
            self.pose_draft = None;
            self.dirty = true;
            self.status = (true, format!("Removed {} from the scene", removed.name));
        }
    }

    fn content(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("content_browser")
            .resizable(true)
            .default_height(194.)
            .height_range(150. ..=330.)
            .frame(surface(PANEL, 8))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    glyph(ui, Icon::Folder, 18., C::from_rgb(200, 169, 110));
                    ui.label(RichText::new("Content Browser").strong());
                    ui.separator();
                    if tool(ui, Icon::Import, "Import", true).clicked() {
                        self.open_import(false);
                    }
                    let add = tool(ui, Icon::Add, "Add to Scene", self.selected_asset.is_some());
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("test-add-to-scene"), add.rect));
                    if add.clicked() {
                        self.place_selected();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.assets_search)
                            .hint_text("Search assets")
                            .desired_width(160.),
                    );
                });
                ui.separator();
                if self.project.assets.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(19.);
                        ui.label(RichText::new("Drop a model here, or choose Import").size(16.));
                        ui.small("GLB · FBX · VRM · OBJ static meshes");
                    });
                    return;
                }
                let filter = self.assets_search.trim().to_lowercase();
                let mut place = false;
                let mut any = false;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, asset) in self.project.assets.iter().enumerate() {
                            if !asset.name.to_lowercase().contains(&filter) {
                                continue;
                            }
                            any = true;
                            let (r, res) =
                                ui.allocate_exact_size(Vec2::new(115., 85.), Sense::click());
                            let selected = self.selected_asset == Some(i);
                            let p = ui.painter_at(r);
                            p.rect(
                                r,
                                3.,
                                if selected {
                                    C::from_rgb(18, 56, 90)
                                } else {
                                    BG
                                },
                                Stroke::new(1_f32, if selected { BLUE } else { LINE }),
                                StrokeKind::Inside,
                            );
                            paint_glyph(
                                &p,
                                Rect::from_center_size(
                                    r.center_top() + egui::vec2(0., 25.),
                                    Vec2::splat(32.),
                                ),
                                Icon::Mesh,
                                if selected {
                                    C::from_rgb(105, 193, 255)
                                } else {
                                    DIM
                                },
                            );
                            p.text(
                                Pos2::new(r.center().x, r.top() + 54.),
                                egui::Align2::CENTER_CENTER,
                                truncate(&asset.name, 16),
                                egui::FontId::proportional(12.),
                                TEXT,
                            );
                            p.text(
                                Pos2::new(r.center().x, r.top() + 72.),
                                egui::Align2::CENTER_CENTER,
                                format!("{} triangles", asset.mesh.vertices.len() / 3),
                                egui::FontId::proportional(11.),
                                DIM,
                            );
                            let res = res.on_hover_text(format!(
                                "{}\nDouble-click to add to the scene",
                                asset.name
                            ));
                            if res.clicked() || res.double_clicked() {
                                self.selected_asset = Some(i);
                            }
                            place |= res.double_clicked();
                        }
                    });
                    if !any {
                        ui.label(RichText::new("No matching assets").color(DIM));
                    }
                });
                if place {
                    self.place_selected();
                }
            });
    }

    fn viewport(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(surface(BG, 3))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Perspective").strong());
                    ui.separator();
                    ui.menu_button(if self.gpu.unlit { "Unlit" } else { "Lit" }, |ui| {
                        if ui.selectable_label(!self.gpu.unlit, "Lit").clicked() {
                            self.gpu.unlit = false;
                            ui.close_menu();
                        }
                        if ui.selectable_label(self.gpu.unlit, "Unlit").clicked() {
                            self.gpu.unlit = true;
                            ui.close_menu();
                        }
                    });
                    ui.separator();
                    ui.small("LMB Orbit  •  RMB Pan  •  Scroll Zoom");
                });
                let size = ui.available_size();
                let (rect, res) = ui.allocate_exact_size(size, Sense::drag());
                if res.dragged_by(egui::PointerButton::Primary) {
                    self.camera.orbit(res.drag_delta());
                }
                if res.dragged_by(egui::PointerButton::Secondary)
                    || res.dragged_by(egui::PointerButton::Middle)
                {
                    self.camera.pan(res.drag_delta(), rect.height());
                }
                if res.hovered() {
                    self.camera.zoom(ctx.input(|i| i.raw_scroll_delta.y));
                }
                let scale = ctx.pixels_per_point();
                let px = [
                    (rect.width() * scale).round().max(1.) as u32,
                    (rect.height() * scale).round().max(1.) as u32,
                ];
                let meshes = &self.meshes;
                let instances: Vec<_> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.visible)
                    .map(|(i, a)| {
                        let transform = if let Some(pose) = self.animated_pose(i) {
                            let mut displayed = a.clone();
                            pose.apply(&mut displayed);
                            displayed.transform()
                        } else {
                            a.transform()
                        };
                        Instance {
                            mesh: &meshes[a.asset],
                            transform,
                            selected: self.selected_actor == Some(i),
                        }
                    })
                    .collect();
                let image = self.gpu.draw(px, &self.camera, &instances);
                let painter = ui.painter();
                painter.image(
                    image,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    C::WHITE,
                );
                if instances.is_empty() {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Import a model and add it to the scene",
                        egui::FontId::proportional(16.),
                        DIM,
                    );
                }
                let origin = rect.left_bottom() + egui::vec2(24., -25.);
                for (dx, dy, c, label) in [
                    (19., 0., C::LIGHT_RED, "X"),
                    (0., -18., C::LIGHT_GREEN, "Y"),
                    (-11., 9., C::LIGHT_BLUE, "Z"),
                ] {
                    let end = origin + egui::vec2(dx, dy);
                    painter.line_segment([origin, end], Stroke::new(1.75_f32, c));
                    painter.text(
                        end,
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::monospace(10.),
                        c,
                    );
                }
            });
    }

    fn draw(&mut self, ctx: &egui::Context) {
        if self.dirty && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.exit_prompt = true;
        }
        if !self.exit_prompt {
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| file.path.clone())
                    .collect::<Vec<_>>()
            });
            if !dropped.is_empty() && self.preferences.is_none() {
                self.import_paths(dropped, false);
            }
            if !ctx.wants_keyboard_input() && !self.show_import && self.preferences.is_none() {
                if ctx.input(|i| i.key_pressed(egui::Key::F)) {
                    self.frame_selected();
                }
                if ctx.input(|i| i.key_pressed(egui::Key::Delete)) {
                    self.remove_selected();
                }
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
                    self.duplicate_selected();
                }
                if ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND.plus(egui::Modifiers::ALT),
                        egui::Key::E,
                    )
                }) {
                    self.open_preferences();
                }
            }
            if self.preferences.is_none()
                && !self.show_import
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
            {
                self.save();
            }
        }
        self.toolbar(ctx);
        egui::TopBottomPanel::bottom("status")
            .frame(surface(TOOL, 5))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if tool(ui, Icon::Folder, "Content Browser", true).clicked() {
                        self.show_content = !self.show_content;
                    }
                    ui.separator();
                    ui.add(
                        egui::Label::new(RichText::new(&self.status.1).color(if self.status.0 {
                            DIM
                        } else {
                            ERROR
                        }))
                        .truncate(),
                    )
                    .on_hover_text(&self.status.1);
                });
            });
        self.sidebars(ctx);
        if self.show_content {
            self.content(ctx);
        }
        if self.show_sequencer {
            if self.transport.playing
                && !self.exit_prompt
                && !self.show_import
                && self.preferences.is_none()
            {
                self.transport
                    .tick(ctx.input(|i| i.stable_dt), self.project.sequence.fps);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    1. / f64::from(self.project.sequence.fps),
                ));
            }
            self.sequencer(ctx);
        }
        self.viewport(ctx);
        if self.show_import {
            self.import_dialog(ctx);
        }
        if self.preferences.is_some() && !self.exit_prompt {
            self.preferences_dialog(ctx);
        }
        if self.exit_prompt {
            self.close_dialog(ctx);
        }
    }

    fn import_dialog(&mut self, ctx: &egui::Context) {
        let res = egui::Modal::new(egui::Id::new("import_mesh")).show(ctx, |ui| {
            ui.set_min_width(340.);
            ui.heading(if self.import_into_level {
                "Import Into Level"
            } else {
                "Import Mesh"
            });
            ui.label("Enter a local path or drop a GLB, FBX, VRM, or OBJ into the editor.");
            ui.add(
                egui::TextEdit::singleline(&mut self.import_path)
                    .hint_text("Path to a model")
                    .desired_width(ui.available_width()),
            );
            if !self.status.0 {
                ui.colored_label(ERROR, &self.status.1);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.import_path.trim().is_empty(),
                        egui::Button::new("Import").fill(BLUE),
                    )
                    .clicked()
                {
                    let path = PathBuf::from(self.import_path.trim().trim_matches('"'));
                    if self.import_file(path) {
                        if self.import_into_level {
                            self.place_selected();
                        }
                        self.import_path.clear();
                        self.show_import = false;
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.show_import = false;
                }
            });
        });
        if res.should_close() {
            self.show_import = false;
        }
    }

    fn close_dialog(&mut self, ctx: &egui::Context) {
        let mut close = false;
        let res = egui::Modal::new(egui::Id::new("confirm_close")).show(ctx, |ui| {
            ui.heading("Save changes to the scene?");
            if !self.status.0 {
                ui.colored_label(ERROR, &self.status.1);
            }
            ui.horizontal(|ui| {
                if ui.button("Save and Close").clicked() && self.save() {
                    close = true;
                }
                if ui.button("Discard").clicked() {
                    self.dirty = false;
                    close = true;
                }
                if ui.button("Keep Editing").clicked() {
                    self.exit_prompt = false;
                }
            });
        });
        if res.should_close() {
            self.exit_prompt = false;
        }
        if close {
            self.exit_prompt = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    let mut chars = s.chars();
    let mut out = chars.by_ref().take(n).collect::<String>();
    if chars.next().is_some() {
        out.push('…')
    }
    out
}

fn menu_section(ui: &mut egui::Ui, name: &str) {
    ui.label(RichText::new(name).color(DIM).size(10.).strong());
}

fn snapped(value: f32, step: Option<f32>, range: std::ops::RangeInclusive<f32>) -> f32 {
    step.map_or(value, |step| (value / step).round() * step)
        .clamp(*range.start(), *range.end())
}

fn xyz(
    ui: &mut egui::Ui,
    values: &mut Vec3,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
    step: Option<f32>,
) -> bool {
    ui.horizontal(|ui| {
        let mut changed = false;
        for (label, i) in [("X ", 0), ("Y ", 1), ("Z ", 2)] {
            let width = ((ui.available_width() - 6.) / (3 - i) as f32).max(55.);
            let response = ui.add_sized(
                [width, 20.],
                egui::DragValue::new(&mut values[i])
                    .prefix(label)
                    .range(range.clone())
                    .speed(step.map_or(speed, |v| f64::from(v) / 3.)),
            );
            if response.changed() {
                values[i] = snapped(values[i], step, range.clone());
                changed = true;
            }
        }
        changed
    })
    .inner
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
    }
}
