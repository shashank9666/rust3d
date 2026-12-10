mod add_menu;
mod animation_workspace;
mod asset_editors;
mod asset_modes;
mod autosave;
mod baked_lighting;
mod blueprint_ui;
mod camera_menu;
mod gizmo;
mod media_plate;
mod modes;
mod placement;
mod sequencer;
mod set_dressing;
mod terrain_mode;
mod workspace;
use crate::sequence::{Pose, Transport};
use crate::{launcher::Page, settings::EditorSettings};
use crate::{
    project::Project,
    viewport::{GpuMesh, Instance, OrbitCamera, Projection, ViewConfig, Viewport},
};
use eframe::egui::{self, Color32 as C, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use glam::Vec3;
#[cfg(test)]
pub(crate) mod tests;
use std::path::PathBuf;

const BG: C = C::from_rgb(18, 18, 18);
const PANEL: C = C::from_rgb(30, 30, 30);
const TOOL: C = C::from_rgb(38, 38, 38);
const LINE: C = C::from_rgb(56, 56, 56);
const TEXT: C = C::from_rgb(223, 223, 223);
const DIM: C = C::from_rgb(151, 151, 151);
const BLUE: C = C::from_rgb(0, 114, 210);
const ERROR: C = C::from_rgb(240, 122, 122);

#[derive(Clone, Copy)]
struct MeshDrag(usize);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ContentKind {
    #[default]
    All,
    Meshes,
    Materials,
    Textures,
}

pub struct Editor {
    project: Project,
    gpu: Viewport,
    meshes: Vec<GpuMesh>,
    camera: OrbitCamera,
    selected_asset: Option<usize>,
    selected_actor: Option<usize>,
    assets_search: String,
    content_kind: ContentKind,
    texture_thumbnails: std::collections::HashMap<usize, egui::TextureHandle>,
    actors_search: String,
    import_path: String,
    import_into_level: bool,
    settings: EditorSettings,
    preferences: Option<EditorSettings>,
    preferences_error: Option<String>,
    show_import: bool,
    show_content: bool,
    drawer_open: bool,
    chrome: workspace::Workspace,
    modes: modes::Modes,
    add_menu: add_menu::AddMenu,
    stock_shape_assets: std::collections::HashMap<add_menu::AddItem, usize>,
    media_plate_request: Option<media_plate::Request>,
    pilot_camera: Option<usize>,
    camera_menu: camera_menu::CameraMenu,
    asset_modes: asset_modes::AssetModes,
    asset_editors: asset_editors::AssetEditors,
    terrain_mode: terrain_mode::TerrainMode,
    set_dressing: set_dressing::SetDressing,
    gizmo: gizmo::Gizmo,
    show_sequencer: bool,
    animation_workspace: animation_workspace::AnimationWorkspace,
    movie: sequencer::MovieUi,
    blueprint_ui: blueprint_ui::BlueprintUi,
    follow_camera_cuts: bool,
    transport: Transport,
    track_search: String,
    pose_draft: Option<(usize, u32, Pose)>,
    dirty: bool,
    autosave: autosave::Autosave,
    baked_lighting: Option<baked_lighting::BakedLighting>,
    exit_prompt: bool,
    project_prompt: Option<Page>,
    project_request: Option<Page>,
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
    Eye,
    Hidden,
    Camera,
    Light,
    Rotate,
    Scale,
    Move,
    Slate,
    Cursor,
    Search,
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
        Icon::Eye | Icon::Hidden => {
            path(&[
                (0.06, 0.5),
                (0.24, 0.32),
                (0.5, 0.24),
                (0.77, 0.32),
                (0.94, 0.5),
                (0.77, 0.68),
                (0.5, 0.76),
                (0.24, 0.68),
                (0.06, 0.5),
            ]);
            p.circle_filled(pt(0.5, 0.5), rect.width() * 0.14, color);
            if matches!(icon, Icon::Hidden) {
                path(&[(0.1, 0.1), (0.9, 0.9)]);
            }
        }
        Icon::Search => {
            p.circle_stroke(pt(0.41, 0.41), rect.width() * 0.27, pen);
            path(&[(0.61, 0.61), (0.88, 0.88)]);
        }
        Icon::Camera => {
            p.rect_filled(
                Rect::from_min_max(pt(0.04, 0.26), pt(0.62, 0.74)),
                1.,
                color,
            );
            p.add(egui::Shape::convex_polygon(
                vec![pt(0.59, 0.48), pt(0.94, 0.25), pt(0.94, 0.77)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Light => {
            p.circle_stroke(rect.center(), rect.width() * 0.34, pen);
            p.circle_filled(pt(0.42, 0.42), rect.width() * 0.16, color);
        }
        Icon::Rotate => {
            path(&[
                (0.75, 0.27),
                (0.59, 0.16),
                (0.35, 0.16),
                (0.18, 0.32),
                (0.14, 0.55),
                (0.24, 0.74),
                (0.46, 0.84),
                (0.68, 0.79),
                (0.82, 0.62),
            ]);
            path(&[(0.77, 0.12), (0.77, 0.33), (0.54, 0.32)]);
        }
        Icon::Scale => {
            path(&[
                (0.14, 0.53),
                (0.14, 0.84),
                (0.49, 0.84),
                (0.49, 0.53),
                (0.14, 0.53),
            ]);
            path(&[(0.4, 0.14), (0.84, 0.14), (0.84, 0.59)]);
            path(&[(0.43, 0.55), (0.8, 0.18)]);
        }
        Icon::Move => {
            path(&[(0.08, 0.5), (0.92, 0.5)]);
            path(&[(0.5, 0.08), (0.5, 0.92)]);
            path(&[(0.32, 0.25), (0.5, 0.08), (0.68, 0.25)]);
            path(&[(0.75, 0.33), (0.92, 0.5), (0.75, 0.67)]);
        }
        Icon::Slate => {
            p.rect_filled(Rect::from_min_max(pt(0.1, 0.43), pt(0.88, 0.86)), 1., color);
            path(&[
                (0.09, 0.34),
                (0.84, 0.13),
                (0.88, 0.28),
                (0.13, 0.48),
                (0.09, 0.34),
            ]);
            for x in [0.28, 0.52, 0.73] {
                path(&[
                    (x, 0.34 - (x - 0.1) * 0.26),
                    (x - 0.07, 0.47 - (x - 0.1) * 0.26),
                ]);
            }
        }
        Icon::Cursor => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    pt(0.21, 0.08),
                    pt(0.83, 0.52),
                    pt(0.57, 0.53),
                    pt(0.45, 0.85),
                ],
                color,
                Stroke::NONE,
            ));
        }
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
    pub(crate) fn from_project(mut gpu: Viewport, project: Project) -> anyhow::Result<Self> {
        gpu.outdoor = project.outdoor;
        let camera = if project.outdoor {
            OrbitCamera::outdoor()
        } else {
            OrbitCamera::default()
        };
        let meshes = project
            .assets
            .iter()
            .map(|asset| match asset.builtin {
                Some(crate::project::Builtin::Landscape) => {
                    gpu.upload_landscape(&asset.mesh, false)
                }
                Some(crate::project::Builtin::Stage) => gpu.upload_landscape(&asset.mesh, true),
                None | Some(crate::project::Builtin::SceneProxy) => gpu.upload(&asset.mesh),
            })
            .collect();
        let mut settings_error = None;
        let settings = EditorSettings::load(&project.root.join("editor-preferences.json"))
            .unwrap_or_else(|err| {
                settings_error = Some(format!("Editor preferences: {err:#}"));
                EditorSettings::default()
            });
        let status = if project.outdoor {
            "Landscape ready"
        } else {
            "Ready · Import a mesh to begin"
        };
        let mut editor = Self {
            project,
            gpu,
            meshes,
            camera,
            selected_asset: None,
            selected_actor: None,
            assets_search: String::new(),
            content_kind: ContentKind::default(),
            texture_thumbnails: Default::default(),
            actors_search: String::new(),
            import_path: String::new(),
            import_into_level: false,
            settings,
            preferences: None,
            preferences_error: None,
            show_import: false,
            show_content: false,
            drawer_open: false,
            chrome: Default::default(),
            modes: Default::default(),
            add_menu: Default::default(),
            stock_shape_assets: Default::default(),
            media_plate_request: None,
            pilot_camera: None,
            camera_menu: Default::default(),
            asset_modes: Default::default(),
            asset_editors: Default::default(),
            terrain_mode: Default::default(),
            set_dressing: Default::default(),
            gizmo: Default::default(),
            show_sequencer: false,
            animation_workspace: Default::default(),
            movie: sequencer::MovieUi::default(),
            blueprint_ui: Default::default(),
            follow_camera_cuts: false,
            transport: Transport::default(),
            track_search: String::new(),
            pose_draft: None,
            dirty: false,
            autosave: Default::default(),
            baked_lighting: None,
            exit_prompt: false,
            project_prompt: None,
            project_request: None,
            status: (true, status.to_owned()),
        };
        editor.restore_baked_lighting();
        if let Some(error) = settings_error {
            editor.status = (false, error);
        }
        if !editor.project.outdoor && !editor.project.actors.is_empty() {
            editor.selected_actor = Some(0);
            editor.frame_selected();
        }
        Ok(editor)
    }

    fn import_file(&mut self, path: PathBuf, reveal_browser: bool) -> bool {
        match self.project.import(&path) {
            Ok(index) => {
                let asset = &self.project.assets[index];
                self.meshes.push(self.gpu.upload(&asset.mesh));
                self.status = (
                    true,
                    format!("Imported {} · select Add to Scene to place it", asset.name),
                );
                if !asset.mesh.warnings.is_empty() {
                    self.status = (
                        false,
                        format!(
                            "Imported {}: {}",
                            asset.name,
                            asset.mesh.warnings.join("; ")
                        ),
                    );
                } else if !asset.mesh.materials.is_empty() {
                    self.status.1 = format!(
                        "Imported {} · {} material(s)",
                        asset.name,
                        asset.mesh.materials.len()
                    );
                }
                self.selected_asset = Some(index);
                self.assets_search.clear();
                self.content_kind = ContentKind::All;
                if reveal_browser {
                    self.drawer_open = !self.show_content;
                }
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
        self.place_asset(asset, None);
    }

    fn place_asset(&mut self, asset: usize, point: Option<Vec3>) {
        match self.project.place(asset) {
            Ok(index) => {
                if let Some(point) = point {
                    let bottom = self.project.assets[asset]
                        .mesh
                        .vertices
                        .iter()
                        .map(|v| v.position[1])
                        .fold(f32::INFINITY, f32::min);
                    self.project.actors[index].position = point - Vec3::Y * bottom;
                }
                self.selected_asset = Some(asset);
                self.selected_actor = Some(index);
                self.add_menu.record_placed_asset(asset);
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
            let (center, radius) = self.project.assets[actor.asset].mesh.center_radius();
            let transform = self.actor_visual_transform(index, actor);
            self.camera.frame(
                transform.transform_point3(center),
                radius * transform.x_axis.truncate().length(),
            );
        } else {
            self.camera = if self.project.outdoor {
                OrbitCamera::outdoor()
            } else {
                OrbitCamera::default()
            };
        }
    }

    fn save(&mut self) -> bool {
        match self.project.save() {
            Ok(()) => {
                self.dirty = false;
                self.status = (true, "Project saved".to_owned());
                self.finish_autosave(true);
                true
            }
            Err(err) => {
                self.status = (false, format!("Save failed: {err:#}"));
                false
            }
        }
    }

    fn editor_menus(&mut self, ui: &mut egui::Ui) {
        {
            ui.menu_button("File", |ui| {
                ui.set_min_width(218.);
                menu_section(ui, "PROJECT");
                if ui.button("New Project…").clicked() {
                    self.leave_for(Page::New);
                    ui.close_menu();
                }
                if ui.button("Open Project…").clicked() {
                    self.leave_for(Page::Recent);
                    ui.close_menu();
                }
                ui.separator();
                menu_section(ui, "SAVE");
                if ui
                    .add(egui::Button::new("Save Project").shortcut_text("Ctrl+S"))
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
                    if ui.button("Animation Blueprint…").clicked() {
                        self.open_blueprints();
                        ui.close_menu();
                    }
                    if ui.button("Animation Editor…").clicked() {
                        self.open_animation_editor();
                        ui.close_menu();
                    }
                    if ui.button("Movie Render Queue…").clicked() {
                        self.open_movie_export();
                        ui.close_menu();
                    }
                    if ui
                        .selectable_label(self.show_sequencer, "Sequencer")
                        .clicked()
                    {
                        self.toggle_sequencer();
                        ui.close_menu();
                    }
                });
                self.asset_editor_menu(ui);
                ui.menu_button("Content Browser", |ui| {
                    if ui
                        .selectable_label(self.show_content, "Content Browser 1")
                        .clicked()
                    {
                        self.show_content = !self.show_content;
                        self.drawer_open = false;
                        ui.close_menu();
                    }
                });
            });
            self.additional_menus(ui);
        }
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
        let placed = if let Some(scene) = actor.scene {
            self.project.place_scene_actor(scene.kind(), actor.position)
        } else {
            self.project.place(actor.asset)
        };
        match placed {
            Ok(index) => {
                let dup = &mut self.project.actors[index];
                dup.position = actor.position;
                dup.rotation = actor.rotation;
                dup.scale = actor.scale;
                dup.visible = actor.visible;
                dup.mobility = actor.mobility;
                dup.material_tint = actor.material_tint;
                dup.scene = actor.scene;
                self.selected_actor = Some(index);
                self.selected_asset = actor.scene.is_none().then_some(actor.asset);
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
                self.import_paths(paths, into_level, None);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.show_import = true;
        }
    }

    fn import_paths(&mut self, paths: Vec<PathBuf>, into_level: bool, at: Option<Vec3>) {
        let mut errors = vec![];
        let mut succeeded = 0;
        for path in paths {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if self.import_file(path, !into_level) {
                succeeded += 1;
                if into_level {
                    if !self.status.0 {
                        errors.push(self.status.1.clone());
                    }
                    let point = at.map(|p| p + Vec3::X * ((succeeded - 1) as f32));
                    if let Some(asset) = self.selected_asset {
                        self.place_asset(asset, point);
                    }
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

    fn actor_details(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.selected_actor else {
            ui.add_space(26.);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new("Select an object to view details.")
                        .italics()
                        .color(DIM)
                        .size(12.),
                );
            });
            return;
        };
        let mut actor = self.project.actors[index].clone();
        let animated = self.animated_pose(index);
        if let Some(pose) = self.gizmo_pose(index).or(animated) {
            pose.apply(&mut actor);
        }
        let initial_pose = Pose::capture(&actor);
        let mut changed = false;
        let mut delete = false;
        let mut scene_changed = false;
        egui::ScrollArea::vertical()
            .id_salt("object_details")
            .show(ui, |ui| {
                ui.label(RichText::new(&actor.name).strong().size(16.));
                if actor.scene.is_none() {
                    ui.add(egui::Label::new(&self.project.assets[actor.asset].name).truncate());
                    if ui
                        .add_enabled(
                            self.project.assets[actor.asset].builtin.is_none(),
                            egui::Button::new("Open Static Mesh Editor…"),
                        )
                        .clicked()
                    {
                        self.open_mesh_editor(actor.asset);
                    }
                }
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
                if matches!(actor.scene, None | Some(crate::project::SceneActor::DirectionalLight(_))) {
                    use crate::project::Mobility;
                    ui.horizontal_wrapped(|ui| {
                        ui.small("Mobility");
                        ui.selectable_value(&mut actor.mobility, Mobility::Static, "Static")
                            .on_hover_text("Include in directional shadow baking when visible and unanimated.");
                        let movable = ui.selectable_value(&mut actor.mobility, Mobility::Movable, "Movable")
                            .on_hover_text("Exclude from directional shadow baking. Meshes can still receive baked shadows.");
                        #[cfg(test)]
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(egui::Id::new("test-mobility-movable"), movable.rect)
                        });
                        #[cfg(not(test))]
                        let _ = movable;
                    });
                }
                if let Some(scene) = actor.scene.as_mut() {
                    scene_changed = self.scene_actor_properties(ui, index, scene);
                }
                ui.separator();
                delete = ui.button("Remove from Scene").clicked();
            });
        if delete {
            self.remove_selected();
            return;
        }
        if actor.mobility != self.project.actors[index].mobility {
            self.project.actors[index].mobility = actor.mobility;
            self.dirty = true;
        }
        if scene_changed && actor.scene.is_some_and(|s| s.valid()) {
            self.project.actors[index].scene = actor.scene;
            self.dirty = true;
        }
        if changed {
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
    }

    fn remove_selected(&mut self) {
        if let Some(i) = self.selected_actor.take() {
            let removed = self.project.actors.remove(i);
            self.pilot_camera = self.pilot_camera.and_then(|p| {
                if p == i {
                    None
                } else {
                    Some(p - usize::from(p > i))
                }
            });
            self.project.sequence.actor_removed(i);
            self.project.blueprint.actor_removed(i);
            self.pose_draft = None;
            self.dirty = true;
            self.status = (true, format!("Removed {} from the scene", removed.name));
        }
    }

    fn toggle_drawer(&mut self) {
        if self.show_content {
            self.show_content = false;
            self.drawer_open = false;
        } else {
            self.drawer_open = !self.drawer_open;
        }
    }

    fn content(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("content_browser")
            .resizable(true)
            .default_height(221.)
            .height_range(155. ..=340.)
            .frame(surface(PANEL, 5))
            .show(ctx, |ui| self.content_ui(ui, false));
    }

    fn drawer_rect(ctx: &egui::Context, edge: f32) -> Rect {
        let screen = ctx.screen_rect();
        let height = (screen.height() * 0.33).clamp(168., 315.);
        let width = (screen.width() - 18.).max(500.);
        Rect::from_min_size(
            egui::pos2(screen.left() + 9., edge - height),
            Vec2::new(width, height),
        )
    }

    fn content_drawer(&mut self, ctx: &egui::Context, edge: f32) {
        let bounds = Self::drawer_rect(ctx, edge);
        let (width, height) = (bounds.width(), bounds.height());
        let area = egui::Area::new(egui::Id::new("content_drawer_overlay"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(bounds.min)
            .default_size(egui::vec2(width, height))
            .movable(false)
            .show(ctx, |ui| {
                surface(PANEL, 6).show(ui, |ui| {
                    ui.set_min_size(egui::vec2(width - 14., height - 14.));
                    ui.set_max_size(egui::vec2(width - 14., height - 14.));
                    self.content_ui(ui, true);
                });
            });
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| p.y < edge && !area.response.rect.contains(p))
        });
        if outside {
            self.drawer_open = false;
            ctx.request_repaint();
        }
    }

    fn content_ui(&mut self, ui: &mut egui::Ui, drawer: bool) {
        let full = ui.available_size();
        let left = (full.x * 0.155).clamp(112., 185.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left, full.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    surface(TOOL, 5).show(ui, |ui| {
                        ui.set_min_size(egui::vec2(left - 12., (full.y - 12.).max(25.)));
                        ui.set_max_width(left - 12.);
                        ui.label(
                            RichText::new(if drawer {
                                "Content Drawer"
                            } else {
                                "Content Browser"
                            })
                            .strong(),
                        );
                        ui.separator();
                        ui.add(egui::Label::new(self.project.name()).truncate());
                        ui.horizontal(|ui| {
                            glyph(ui, Icon::Folder, 14., C::from_rgb(200, 169, 110));
                            ui.label("All");
                        });
                        ui.indent("content_root_label", |ui| {
                            ui.horizontal(|ui| {
                                glyph(ui, Icon::Folder, 14., C::from_rgb(200, 169, 110));
                                ui.label("Content");
                            });
                        });
                    });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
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
                    if tool(ui, Icon::Save, "Save All", true).clicked() {
                        self.save();
                    }
                    ui.separator();
                    ui.label("All  ›  Content");
                    if drawer {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let dock = tool(ui, Icon::Scene, "Dock in Layout", true);
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new("test-dock-content"), dock.rect)
                            });
                            if dock.clicked() {
                                self.drawer_open = false;
                                self.show_content = true;
                                ui.ctx().request_repaint();
                            }
                        });
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.assets_search)
                        .hint_text("Search Assets")
                        .desired_width((ui.available_width() * 0.68).clamp(130., 780.)),
                );
                ui.horizontal(|ui| {
                    for (kind, label) in [
                        (ContentKind::All, "All"),
                        (ContentKind::Meshes, "Meshes"),
                        (ContentKind::Materials, "Materials"),
                        (ContentKind::Textures, "Textures"),
                    ] {
                        ui.selectable_value(&mut self.content_kind, kind, label);
                    }
                });
                ui.separator();
                self.asset_grid(ui);
            });
        });
    }

    fn asset_grid(&mut self, ui: &mut egui::Ui) {
        if self
            .project
            .assets
            .iter()
            .all(|a| a.builtin == Some(crate::project::Builtin::SceneProxy))
        {
            ui.vertical_centered(|ui| {
                ui.add_space(19.);
                ui.label(RichText::new("Drop a model here, or choose Import").size(16.));
                ui.small("GLB · FBX · VRM · OBJ static meshes");
            });
            return;
        }
        let filter = self.assets_search.trim().to_lowercase();
        let mut inspect_mesh = None;
        let mut inspect_material = None;
        let mut any = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, asset) in self.project.assets.iter().enumerate() {
                    if asset.builtin == Some(crate::project::Builtin::SceneProxy) {
                        continue;
                    }
                    let owner_matches = asset.name.to_lowercase().contains(&filter);
                    if matches!(self.content_kind, ContentKind::All | ContentKind::Materials) {
                        for (slot, material) in asset.mesh.materials.iter().enumerate() {
                            if !owner_matches && !material.name.to_lowercase().contains(&filter) {
                                continue;
                            }
                            any = true;
                            let c = material.base_color;
                            let color: C = egui::Rgba::from_rgb(c[0], c[1], c[2]).into();
                            let material_hit=content_resource(
                                ui,
                                &material.name,
                                "Material",
                                C::from_rgb(111, 193, 84),
                                None,
                                color,
                            )
                            .interact(Sense::click())
                            .on_hover_text(format!(
                                "{} · {}\nDouble-click to open Material Editor\nMetallic: {:.2} · Roughness: {:.2}\n{} texture map(s)",
                                asset.name,
                                material.name,
                                material.metallic,
                                material.roughness,
                                material.textures().count()
                            ));
                            if material_hit.double_clicked() { inspect_material=Some((i,slot)); }
                        }
                    }
                    if matches!(self.content_kind, ContentKind::All | ContentKind::Textures) {
                        let mut seen = std::collections::HashSet::new();
                        for map in asset.mesh.materials.iter().flat_map(|mat| mat.textures()) {
                            let image = &map.image;
                            let key = std::sync::Arc::as_ptr(image) as usize;
                            if !seen.insert(key)
                                || (!owner_matches && !image.name.to_lowercase().contains(&filter))
                            {
                                continue;
                            }
                            any = true;
                            let thumbnail =
                                self.texture_thumbnails.entry(key).or_insert_with(|| {
                                    let width = image.width as usize;
                                    let height = image.height as usize;
                                    let scale = (72. / width.max(height).max(1) as f32).min(1.);
                                    let w = ((width as f32 * scale).round() as usize).max(1);
                                    let h = ((height as f32 * scale).round() as usize).max(1);
                                    let mut rgba = Vec::with_capacity(w * h * 4);
                                    for y in 0..h {
                                        for x in 0..w {
                                            let index =
                                                (y * height / h * width + x * width / w) * 4;
                                            rgba.extend_from_slice(&image.rgba[index..index + 4]);
                                        }
                                    }
                                    ui.ctx().load_texture(
                                        &image.name,
                                        egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba),
                                        egui::TextureOptions::LINEAR,
                                    )
                                });
                            content_resource(
                                ui,
                                &image.name,
                                "Texture",
                                C::from_rgb(204, 87, 81),
                                Some(thumbnail),
                                C::BLACK,
                            )
                            .on_hover_text(format!(
                                "{} · {}\n{} × {} pixels",
                                asset.name, image.name, image.width, image.height
                            ));
                        }
                    }
                    if !matches!(self.content_kind, ContentKind::All | ContentKind::Meshes)
                        || !owner_matches
                    {
                        continue;
                    }
                    any = true;
                    let (r, res) =
                        ui.allocate_exact_size(Vec2::new(115., 85.), Sense::click_and_drag());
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
                    res.dnd_set_drag_payload(MeshDrag(i));
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new(("test-asset-tile", i)), r));
                    let res = res.on_hover_text(format!(
                        "{}\nDrag into the viewport to place, or double-click to open Static Mesh Editor",
                        asset.name
                    ));
                    if res.clicked() || res.double_clicked() {
                        self.selected_asset = Some(i);
                    }
                    if res.double_clicked() { inspect_mesh=Some(i); }
                }
            });
            if !any {
                ui.label(RichText::new("No matching assets").color(DIM));
            }
        });
        if let Some(i) = inspect_mesh {
            self.open_mesh_editor(i);
        }
        if let Some((i, slot)) = inspect_material {
            self.open_material_editor(i, slot);
        }
    }

    #[cfg(test)]
    fn viewport_ray(camera: OrbitCamera, rect: Rect, position: Pos2) -> (Vec3, Vec3) {
        Self::viewport_ray_view(camera, 45., rect, position)
    }

    #[cfg(test)]
    fn viewport_ray_view(
        camera: OrbitCamera,
        fov_deg: f32,
        rect: Rect,
        position: Pos2,
    ) -> (Vec3, Vec3) {
        Self::screen_ray(
            camera,
            ViewConfig {
                fov_deg,
                ..Default::default()
            },
            rect,
            position,
        )
    }

    fn screen_ray(
        camera: OrbitCamera,
        config: ViewConfig,
        rect: Rect,
        position: Pos2,
    ) -> (Vec3, Vec3) {
        let offset = position - rect.center();
        let ndc = glam::Vec2::new(
            2. * offset.x / rect.width().max(1.),
            -2. * offset.y / rect.height().max(1.),
        );
        camera.ray_for(rect.width().max(1.) / rect.height().max(1.), ndc, config)
    }

    fn displayed_view(&self) -> (OrbitCamera, ViewConfig) {
        let config = self.free_view_config();
        if let Some((camera, fov_deg)) = self.active_scene_camera() {
            (
                camera,
                ViewConfig {
                    projection: Projection::Perspective,
                    fov_deg,
                    ..config
                },
            )
        } else {
            (self.camera, config)
        }
    }

    fn world_ray(&self, rect: Rect, position: Pos2) -> (Vec3, Vec3) {
        let (camera, config) = self.displayed_view();
        Self::screen_ray(camera, config, rect, position)
    }

    fn navigate_viewport(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        response: &egui::Response,
        brush: bool,
    ) {
        use egui::{Key, PointerButton as Button};
        let config = self.free_view_config();
        let speed = self.camera_speed_multiplier(self.camera);
        let delta = response.drag_delta();
        let captured = response.is_pointer_button_down_on();
        let (primary, secondary, scroll, flight, dt) = ctx.input(|i| {
            let axis = |positive, negative| {
                f32::from(i.key_down(positive)) - f32::from(i.key_down(negative))
            };
            (
                i.pointer.primary_down(),
                i.pointer.secondary_down(),
                i.raw_scroll_delta.y,
                Vec3::new(
                    axis(Key::D, Key::A),
                    axis(Key::E, Key::Q),
                    axis(Key::W, Key::S),
                ),
                i.stable_dt.clamp(0., 0.05),
            )
        });
        if scroll.abs() > 0. && captured && (secondary || primary && !brush) {
            self.change_camera_speed_by_scroll(scroll);
        } else if response.hovered() && scroll.abs() > 0. {
            self.camera.zoom(scroll * speed);
        }
        if !brush && response.dragged_by(Button::Primary) {
            if config.projection == Projection::Perspective {
                self.camera.orbit(delta * speed);
            } else {
                self.camera.pan_for(delta * speed, rect.height(), config);
            }
        }
        if response.dragged_by(Button::Secondary) || response.dragged_by(Button::Middle) {
            self.camera.pan_for(delta * speed, rect.height(), config);
        }
        if captured && secondary && flight != Vec3::ZERO {
            if config.projection == Projection::Perspective {
                let (_, forward) = Self::screen_ray(self.camera, config, rect, rect.center());
                let right = forward.cross(Vec3::Y).normalize_or_zero();
                let motion = right * flight.x + Vec3::Y * flight.y + forward * flight.z;
                self.camera.target += motion.normalize_or_zero() * (6. * speed * dt);
            } else {
                self.camera.pan_for(
                    Vec2::new(-flight.x, flight.z) * (180. * speed * dt),
                    rect.height(),
                    config,
                );
            }
            ctx.request_repaint();
        }
    }

    fn drop_position(&self, rect: Rect, position: Pos2) -> Vec3 {
        let (camera, config) = self.displayed_view();
        let (eye, ray) = Self::screen_ray(camera, config, rect, position);
        let mut nearest = f32::INFINITY;
        for actor in self.project.actors.iter().filter(|a| a.visible) {
            let asset = &self.project.assets[actor.asset];
            if asset.builtin.is_none() {
                continue;
            }
            let transform = actor.transform();
            let inverse = transform.inverse();
            let origin = inverse.transform_point3(eye);
            let dir = inverse.transform_vector3(ray);
            for tri in asset.mesh.vertices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|v| Vec3::from_array(v.position));
                let e1 = b - a;
                let e2 = c - a;
                let p = dir.cross(e2);
                let det = e1.dot(p);
                if det.abs() < 1e-7 {
                    continue;
                }
                let t = origin - a;
                let u = t.dot(p) / det;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let q = t.cross(e1);
                let v = dir.dot(q) / det;
                if v < 0. || u + v > 1. {
                    continue;
                }
                let distance = e2.dot(q) / det;
                if distance > 0. && distance < nearest {
                    nearest = distance;
                }
            }
        }
        if nearest.is_finite() {
            return eye + nearest * ray;
        }
        if ray.y.abs() > 0.001 {
            let distance = -eye.y / ray.y;
            if distance > 0.
                && (config.projection.is_orthographic() || distance < camera.distance * 8.)
            {
                return eye + distance * ray;
            }
        }
        let (_, view_forward) = Self::screen_ray(camera, config, rect, rect.center());
        let along = view_forward.dot(ray);
        if along > 0.001 {
            let t = view_forward.dot(camera.target - eye) / along;
            if t.is_finite() && t > 0. {
                return eye + t * ray;
            }
        }
        camera.target
    }

    fn viewport(&mut self, ctx: &egui::Context, drawer_rect: Option<Rect>) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show(ctx, |ui| {
                self.viewport_tools(ui);
                let size = ui.available_size();
                let (rect, res) = ui.allocate_exact_size(size, Sense::click_and_drag());
                #[cfg(test)]
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("test-viewport-rect"), rect));
                let mut drop_highlight = false;
                if !self.exit_prompt
                    && self.project_prompt.is_none()
                    && self.preferences.is_none()
                    && !self.show_import
                    && self.media_plate_request.is_none()
                {
                    let (paths, pointer, hovering_files) = ctx.input(|i| {
                        (
                            i.raw
                                .dropped_files
                                .iter()
                                .filter_map(|f| f.path.clone())
                                .collect::<Vec<_>>(),
                            i.pointer.hover_pos(),
                            !i.raw.hovered_files.is_empty(),
                        )
                    });
                    let over = pointer.is_none_or(|p| {
                        rect.contains(p) && !drawer_rect.is_some_and(|drawer| drawer.contains(p))
                    });
                    drop_highlight = over
                        && (hovering_files
                            || res.dnd_hover_payload::<MeshDrag>().is_some()
                            || res.dnd_hover_payload::<add_menu::PlaceDrag>().is_some());
                    if over {
                        let at = |editor: &Self| {
                            editor.drop_position(rect, pointer.unwrap_or(rect.center()))
                        };
                        if res.dnd_hover_payload::<MeshDrag>().is_some() {
                            if let Some(asset) = res.dnd_release_payload::<MeshDrag>() {
                                self.place_asset(asset.0, Some(at(self)));
                                self.drawer_open = false;
                            }
                        } else if let Some(item) = res.dnd_release_payload::<add_menu::PlaceDrag>()
                        {
                            self.execute_add_item(item.0, Some(at(self)));
                        }
                        if !paths.is_empty() {
                            self.import_paths(paths, true, Some(at(self)));
                        }
                    } else if !paths.is_empty() {
                        self.import_paths(paths, false, None);
                    }
                }
                let piloting = self.active_scene_camera().is_some();
                let terrain_tool = !piloting && self.uses_terrain_brush();
                let foliage_tool = !piloting && self.modes.active == modes::EditorMode::Foliage;
                let paint_tool = terrain_tool || foliage_tool;
                let cinematic = self.cinematic_viewport() && !paint_tool;
                let modal_blocks_view = self.show_import
                    || self.media_plate_request.is_some()
                    || self.preferences.is_some()
                    || self.exit_prompt
                    || self.project_prompt.is_some();
                if !paint_tool && !piloting && !cinematic {
                    self.update_gizmo(ui, rect, &res, drawer_rect);
                }
                let pointer = ctx
                    .input(|i| i.pointer.hover_pos())
                    .filter(|p| rect.contains(*p) && !drawer_rect.is_some_and(|r| r.contains(*p)));
                let terrain_pointer = if terrain_tool && !modal_blocks_view && !drop_highlight {
                    pointer
                } else {
                    None
                };
                let brush_point = self.update_terrain_brush(ctx, rect, &res, terrain_pointer);
                if foliage_tool
                    && !modal_blocks_view
                    && !drop_highlight
                    && res.clicked_by(egui::PointerButton::Primary)
                {
                    if let Some(p) = pointer {
                        self.foliage_click(rect, p);
                    }
                }
                if !self.gizmo_active() && !piloting {
                    if !modal_blocks_view && !drop_highlight {
                        self.navigate_viewport(ctx, rect, &res, paint_tool);
                    }
                    if !paint_tool
                        && res.clicked_by(egui::PointerButton::Primary)
                        && !drop_highlight
                        && !self.show_import
                        && self.preferences.is_none()
                        && !self.exit_prompt
                        && self.project_prompt.is_none()
                    {
                        if let Some(p) = res
                            .interact_pointer_pos()
                            .filter(|p| !drawer_rect.is_some_and(|r| r.contains(*p)))
                        {
                            if cinematic || !self.select_scene_marker(rect, p) {
                                self.pick_actor(rect, p);
                            }
                        }
                    }
                }
                let scale = ctx.pixels_per_point();
                let px = [
                    (rect.width() * scale).round().max(1.) as u32,
                    (rect.height() * scale).round().max(1.) as u32,
                ];
                self.prepare_asset_modes(self.modes.active == modes::EditorMode::Fracture);
                let (view_camera, config) = self.displayed_view();
                let effects: Vec<_> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.visible)
                    .filter_map(|(i, a)| {
                        a.scene
                            .as_ref()
                            .map(|scene| (scene, self.actor_visual_transform(i, a)))
                    })
                    .collect();
                self.gpu.set_scene_effects(effects);
                let shadow = self.active_baked_shadow();
                self.gpu.set_baked_shadow(shadow);
                self.gpu.fov_deg = config.fov_deg;
                self.gpu.projection = config.projection;
                self.gpu.near_clip = config.near_clip;
                self.gpu.far_clip = config.far_clip;
                self.gpu.exposure_ev = self.viewport_exposure_ev();
                self.gpu.show_grid = !piloting
                    && !cinematic
                    && self.settings.show_grid.unwrap_or(
                        !self.project.outdoor || config.projection != Projection::Perspective,
                    );
                self.gpu.grid_step = self.settings.translation_step;
                let meshes = &self.meshes;
                let variants = &self.asset_modes;
                let instances: Vec<_> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.visible && a.scene.is_none())
                    .map(|(i, a)| {
                        let transform = self.actor_visual_transform(i, a);
                        Instance {
                            mesh: variants
                                .mesh_for(&self.project, self.selected_actor, i)
                                .unwrap_or(&meshes[a.asset]),
                            transform,
                            selected: !piloting && !cinematic && self.selected_actor == Some(i),
                        }
                    })
                    .collect();
                let image = self.gpu.draw(px, &view_camera, &instances);
                let painter = ui.painter();
                painter.image(
                    image,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    C::WHITE,
                );
                if instances.is_empty() && !self.project.outdoor && !cinematic {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Import a model and add it to the scene",
                        egui::FontId::proportional(16.),
                        DIM,
                    );
                }
                if drop_highlight {
                    painter.rect_stroke(rect, 0., Stroke::new(2_f32, BLUE), StrokeKind::Inside);
                }
                if !cinematic && !piloting {
                    let origin = rect.left_bottom() + egui::vec2(33., -34.);
                    let axes_projection = view_camera
                        .matrix_for(rect.width().max(1.) / rect.height().max(1.), config);
                    let horizontal = axes_projection.row(0).truncate().normalize_or_zero();
                    let vertical = axes_projection.row(1).truncate().normalize_or_zero();
                    for (axis, c, label) in [
                        (Vec3::X, C::LIGHT_RED, "X"),
                        (Vec3::Y, C::LIGHT_GREEN, "Y"),
                        (Vec3::Z, C::LIGHT_BLUE, "Z"),
                    ] {
                        let projected = egui::vec2(horizontal.dot(axis), -vertical.dot(axis));
                        if projected.length_sq() < 0.025 {
                            continue;
                        }
                        let end = origin + projected * 21.;
                        painter.line_segment([origin, end], Stroke::new(1.65_f32, c));
                        painter.text(
                            end + projected.normalized() * 5.,
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::monospace(10.),
                            c,
                        );
                    }
                    self.paint_scene_markers(ui, rect);
                    if !paint_tool {
                        self.paint_gizmo(ui, rect);
                    }
                }
                if piloting {
                    let name = &self.project.actors[self.active_camera_index().unwrap()].name;
                    let label = if self.sequencer_camera_index().is_some() {
                        format!("Camera Cuts  ·  {name}  ·  Esc to unlock")
                    } else {
                        format!("Piloting {name}  ·  Esc to exit")
                    };
                    painter.text(
                        rect.left_top() + Vec2::new(10., 8.),
                        egui::Align2::LEFT_TOP,
                        label,
                        egui::FontId::proportional(14.),
                        C::from_rgb(255, 174, 66),
                    );
                }
                if let Some((actor, hit)) = brush_point {
                    self.paint_terrain_cursor(ui, rect, actor, hit);
                }
            });
    }

    pub(crate) fn draw(&mut self, ctx: &egui::Context) {
        self.release_animation_preview();
        if self.dirty && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.exit_prompt = true;
        }
        // Floating preview controls must not delete or move actors in the level behind them.
        let over_dedicated_editor = ctx
            .input(|i| i.pointer.hover_pos())
            .and_then(|p| ctx.layer_id_at(p))
            .is_some_and(|layer| {
                [
                    egui::Id::new("dedicated_asset_editor"),
                    egui::Id::new("animation_workspace"),
                ]
                .contains(&layer.id)
            });
        if !self.exit_prompt && self.project_prompt.is_none() && !self.movie.is_open() {
            if !ctx.wants_keyboard_input()
                && !over_dedicated_editor
                && !self.blueprint_ui.is_open()
                && !self.show_import
                && self.preferences.is_none()
            {
                if !self.gizmo_active() {
                    self.mode_shortcuts(ctx);
                }
                if (self.follow_camera_cuts || self.pilot_camera.is_some())
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    if self.follow_camera_cuts {
                        self.follow_camera_cuts = false;
                    } else {
                        self.pilot_camera = None;
                    }
                }
                self.camera_menu_shortcuts(ctx);
                self.terrain_shortcuts(ctx);
                if !ctx.input(|i| i.pointer.secondary_down()) {
                    self.transform_shortcuts(ctx);
                }
                if !self.gizmo_active() && ctx.input(|i| i.key_pressed(egui::Key::F)) {
                    self.frame_selected();
                }
                if !self.gizmo_active() && ctx.input(|i| i.key_pressed(egui::Key::Delete)) {
                    self.remove_selected();
                }
                if !self.gizmo_active()
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D))
                {
                    self.duplicate_selected();
                }
                if !self.gizmo_active()
                    && ctx.input_mut(|i| {
                        i.consume_key(
                            egui::Modifiers::COMMAND.plus(egui::Modifiers::ALT),
                            egui::Key::E,
                        )
                    })
                {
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
        if self.preferences.is_none()
            && !self.show_import
            && !self.exit_prompt
            && self.project_prompt.is_none()
        {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Space)) {
                self.toggle_drawer();
            }
            if self.drawer_open
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.drawer_open = false;
            }
        }
        self.toolbar(ctx);
        let status = self.status_bar(ctx);
        self.sidebars(ctx);
        self.draw_modes(ctx);
        self.draw_place_actors(ctx);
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
        self.viewport(
            ctx,
            self.drawer_open
                .then(|| Self::drawer_rect(ctx, status.top())),
        );
        if self.drawer_open {
            self.content_drawer(ctx, status.top());
        }
        if self.show_import {
            self.import_dialog(ctx);
        }
        if !self.exit_prompt && self.project_prompt.is_none() {
            self.show_camera_preferences(ctx);
            self.media_plate_prompt(ctx);
        }
        if self.preferences.is_some() && !self.exit_prompt {
            self.preferences_dialog(ctx);
        }
        if self.exit_prompt {
            self.close_dialog(ctx);
        } else if let Some(page) = self.project_prompt {
            self.project_dialog(ctx, page);
        }
        self.draw_asset_editors(ctx);
        self.movie_export_ui(ctx);
        self.blueprint_window(ctx);
        self.tick_autosave(ctx, std::time::Instant::now());
    }

    fn leave_for(&mut self, page: Page) {
        if self.dirty {
            self.project_prompt = Some(page);
            self.transport.playing = false;
        } else {
            self.project_request = Some(page);
        }
    }

    pub(crate) fn project_request(&mut self) -> Option<Page> {
        self.project_request.take()
    }

    fn project_dialog(&mut self, ctx: &egui::Context, page: Page) {
        let res = egui::Modal::new(egui::Id::new("switch_project")).show(ctx, |ui| {
            ui.heading("Save changes before leaving this project?");
            if !self.status.0 {
                ui.colored_label(ERROR, &self.status.1);
            }
            ui.horizontal(|ui| {
                let save = ui.button("Save and Continue").clicked() && self.save();
                let discard = ui.button("Discard and Continue").clicked();
                if discard {
                    self.finish_autosave(false);
                }
                if save || discard {
                    self.project_request = Some(page);
                    self.project_prompt = None;
                }
                if ui.button("Keep Editing").clicked() {
                    self.project_prompt = None;
                }
            });
        });
        if res.should_close() {
            self.project_prompt = None;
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
                    if self.import_file(path, !self.import_into_level) {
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
                    self.finish_autosave(false);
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

fn content_resource(
    ui: &mut egui::Ui,
    name: &str,
    kind: &str,
    accent: C,
    thumbnail: Option<&egui::TextureHandle>,
    swatch: C,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(Vec2::new(115., 85.), Sense::hover());
    let p = ui.painter_at(r);
    p.rect(r, 3., BG, Stroke::new(1_f32, LINE), StrokeKind::Inside);
    let preview = Rect::from_center_size(r.center_top() + egui::vec2(0., 24.), Vec2::new(91., 42.));
    if let Some(texture) = thumbnail {
        let size = texture.size_vec2();
        let fit = (preview.width() / size.x).min(preview.height() / size.y);
        p.image(
            texture.id(),
            Rect::from_center_size(preview.center(), size * fit),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
            C::WHITE,
        );
    } else {
        p.circle_filled(preview.center(), 17., swatch);
        p.circle_stroke(preview.center(), 17., Stroke::new(1_f32, DIM));
    }
    p.hline(r.x_range(), r.top() + 47., Stroke::new(1_f32, accent));
    p.text(
        r.center_top() + egui::vec2(0., 59.),
        egui::Align2::CENTER_CENTER,
        truncate(name, 16),
        egui::FontId::proportional(12.),
        TEXT,
    );
    p.text(
        r.center_top() + egui::vec2(0., 74.),
        egui::Align2::CENTER_CENTER,
        kind,
        egui::FontId::proportional(11.),
        DIM,
    );
    response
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
