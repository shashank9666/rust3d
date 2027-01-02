mod add_menu;
mod animation_workspace;
mod asset_editors;
mod asset_modes;
mod impact_meshes;
mod class_ui;
mod asset_tools;
mod autosave;
mod baked_lighting;
mod room_lighting;
mod blueprint_ui;
mod camera_menu;
mod cinematics_panels;
pub(crate) mod commands;
mod details_panel;
mod environment_mixer;
mod environment_probe_ui;
mod gizmo;
mod motion_tools;
mod measure;
mod socket_tools;
mod file_menu;
mod game_course_ui;
mod landscape_weights;
mod large_worlds;
mod media_plate;
mod menu_catalog;
mod mesh_terrain_mode;
mod modes;
mod model_components;
mod placement;
mod play_test;
mod play_game;
pub(crate) use play_game::StandaloneGame;
mod project_settings;
pub(crate) use project_settings::project_player_fov;
mod property_matrix;
mod sequencer;
mod shot_edit;
mod set_dressing;
mod terrain_mode;
mod workspace;
mod window_menu;
mod widget_ui;
mod world_panels;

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

fn animated_rig<'a>(
    project: &'a Project, index: usize,
    actor: &crate::project::Actor,
) -> Option<&'a std::sync::Arc<crate::rig::Rig>> {
    if !actor.visible || actor.scene.is_some()
        || !(actor.has_skeletal_animation() || project.blueprint.poses_actor(index))
    {
        return None;
    }
    project.assets.get(actor.asset)?.mesh.rig.as_ref()
}

struct PosedMesh {
    original: u64,
    rig: std::sync::Arc<crate::rig::Rig>,
    sample: crate::rig::Sample,
    mesh: GpuMesh,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ContentKind {
    #[default]
    All,
    Meshes,
    Materials,
    Textures,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ContentPath {
    #[default]
    Root,
    Landscape,
    Model(usize, ContentKind),
}

impl ContentKind {
    fn folder(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Meshes => "StaticMeshes",
            Self::Materials => "Materials",
            Self::Textures => "Textures",
        }
    }
}

fn model_folders(project: &Project) -> Vec<(usize, String)> {
    let mut names = std::collections::HashSet::from(["landscapes".to_owned()]);
    project
        .assets
        .iter()
        .enumerate()
        .filter_map(|(i, asset)| {
            if asset.builtin.is_some() {
                return None;
            }
            let base = std::path::Path::new(&asset.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(&asset.name);
            let mut name = base.to_owned();
            for suffix in 2.. {
                if names.insert(name.to_lowercase()) {
                    break;
                }
                name = format!("{base}_{suffix}");
            }
            Some((i, name))
        })
        .collect()
}

fn model_subfolders(asset: &crate::project::Asset) -> impl Iterator<Item = ContentKind> {
    [
        (!asset.mesh.materials.is_empty(), ContentKind::Materials),
        (true, ContentKind::Meshes),
        (
            asset
                .mesh
                .materials
                .iter()
                .any(|m| m.textures().next().is_some()),
            ContentKind::Textures,
        ),
    ]
    .into_iter()
    .filter_map(|(present, kind)| present.then_some(kind))
}

fn content_folder_tile(ui: &mut egui::Ui, title: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(115., 85.), Sense::click());
    let painter = ui.painter_at(rect);
    paint_glyph(
        &painter,
        Rect::from_center_size(rect.center_top() + egui::vec2(0., 30.), Vec2::splat(50.)),
        Icon::Folder,
        C::from_rgb(203, 164, 98),
    );
    painter.text(
        rect.center_top() + egui::vec2(0., 68.),
        egui::Align2::CENTER_CENTER,
        truncate(title, 16),
        egui::FontId::proportional(12.),
        TEXT,
    );
    response.on_hover_text(title)
}

#[derive(Default)]
struct PhysicsPreview {
    dents: impact_meshes::Cache,
    time: f32,
    playback: crate::physics::Playback,
    ground_key: Option<(crate::physics::GroundTransform, u64)>,
    transforms: std::collections::BTreeMap<usize, glam::Mat4>,
}

fn physics_inputs<'a>(
    project: &Project,
    mesh_for: impl Fn(usize, &crate::project::Actor) -> Option<&'a GpuMesh>,
) -> Vec<(usize, crate::physics::Body)> {
    let actors = &project.actors;
    if !actors
        .iter()
        .any(|a| a.visible && a.physics.is_some_and(|s| s.enabled))
    {
        return Vec::new();
    }
    actors
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let mut settings = a.physics.filter(|_| a.visible && a.scene.is_none())?;
            if settings.impact_dents {
                settings.impact_dents = project.assets.get(a.asset).is_some_and(|asset| {
                    asset.builtin != Some(crate::project::Builtin::Landscape) && impact_meshes::eligible(&asset.mesh)
                });
            }
            let (bounds_min, bounds_max) = Viewport::local_bounds(mesh_for(i, a)?)?;
            Some((
                i,
                crate::physics::Body {
                    transform: crate::physics::initial_transform(
                        a, project.sequence.tracks.get(&i).and_then(|keys| keys.get(&0)),
                    ),
                    bounds_min,
                    bounds_max,
                    settings,
                },
            ))
        })
        .collect()
}

pub(crate) use room_lighting::run_headless_room_bake;
pub(crate) use sequencer::run_headless_mrq;

fn headless_graphics(purpose: &str) -> anyhow::Result<egui_wgpu::RenderState> {
    use anyhow::Context as _;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    })).with_context(|| format!("Request GPU adapter for {purpose}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;
    let target_format = wgpu::TextureFormat::Rgba8Unorm;
    Ok(egui_wgpu::RenderState {
        adapter,
        available_adapters: vec![],
        renderer: std::sync::Arc::new(eframe::egui::mutex::RwLock::new(
            egui_wgpu::Renderer::new(&device, target_format, None, 1, false),
        )),
        device,
        queue,
        target_format,
    })
}

struct ModelExportDialog {
    asset: usize,
    output: String,
    error: Option<String>,
}

pub struct Editor {
    project: Project,
    gpu: Viewport,
    meshes: Vec<GpuMesh>,
    camera: OrbitCamera,
    camera_inset: Option<Viewport>,
    posed_meshes: std::collections::HashMap<usize, PosedMesh>,
    show_actor_icons: bool,
    show_actor_guides: bool,
    free_cloud_time: f32,
    weather_epoch: Option<f64>,
    weather_live_seconds: Option<f32>,
    physics_preview: PhysicsPreview,
    model_export: Option<ModelExportDialog>,
    selected_asset: Option<usize>,
    selected_actor: Option<usize>,
    assets_search: String,
    content_kind: ContentKind,
    content_path: ContentPath,
    texture_thumbnails: std::collections::HashMap<usize, egui::TextureHandle>,
    actors_search: String,
    import_path: String,
    import_into_level: bool,
    settings: EditorSettings,
    command_ui: commands::CommandUi,
    file_ui: file_menu::FileUi,
    window_ui: window_menu::WindowUi,
    environment_mixer: environment_mixer::EnvironmentMixer,
    environment_probe_ui: environment_probe_ui::EnvironmentProbeUi,
    property_matrix: property_matrix::PropertyMatrixUi,
    asset_tools: asset_tools::AssetToolsUi,
    light_mixer: world_panels::LightMixerUi,
    hlod_outliner: world_panels::HlodOutlinerUi,
    console_vars: world_panels::ConsoleVarsUi,
    device_log: world_panels::DeviceLogUi,
    large_worlds: large_worlds::LargeWorldsUi,
    preferences: Option<EditorSettings>,
    preferences_error: Option<String>,
    project_settings: project_settings::ProjectSettingsUi,
    show_import: bool,
    show_content: bool,
    drawer_open: bool,
    drawer_view: (String, ContentKind, ContentPath),
    reveal_outliner: Option<usize>,
    chrome: workspace::Workspace,
    modes: modes::Modes,
    add_menu: add_menu::AddMenu,
    stock_shape_assets: std::collections::HashMap<add_menu::AddItem, usize>,
    media_plate_request: Option<media_plate::Request>,
    pilot_camera: Option<usize>,
    focus_pick_camera: Option<usize>,
    camera_menu: camera_menu::CameraMenu,
    asset_modes: asset_modes::AssetModes,
    asset_editors: asset_editors::AssetEditors,
    class_panel: Option<class_ui::Panel>,
    terrain_mode: terrain_mode::TerrainMode,
    set_dressing: set_dressing::SetDressing,
    gizmo: gizmo::Gizmo,
    show_sequencer: bool,
    selected_animation_section: Option<(usize, crate::rig::Section)>,
    selected_animation_group: Option<(usize, Vec<crate::rig::Section>)>,
    game_view: bool,
    play_test: Option<play_test::PlayTest>,
    mission_setup: Option<game_course_ui::MissionSetup>,
    show_transform_curves: bool,
    dope_sheet: sequencer::DopeSheetUi,
    motion_tools: motion_tools::Tools,
    measurement: measure::Measurement,
    animation_workspace: animation_workspace::AnimationWorkspace,
    shot_edit: shot_edit::ShotEditUi,
    movie: sequencer::MovieUi,
    takes: cinematics_panels::TakeRecorderUi,
    shake_previewer: cinematics_panels::CameraShakePreviewerUi,
    composure: cinematics_panels::ComposureUi,
    blueprint_ui: blueprint_ui::BlueprintUi,
    widget_ui: widget_ui::WidgetUi,
    follow_camera_cuts: bool,
    // Editor-only clock, independent of playhead, project data and render export.
    paused_blink_enabled: bool,
    paused_blink_since: Option<(usize, u32, f64)>,
    paused_blink_sample: Option<(usize, f32)>,
    transport: Transport,
    dialogue_preview: crate::audio::preview::Preview,
    lip_sync: sequencer::lip_sync::LipSync,
    track_search: String,
    focus_track_search: bool,
    pose_draft: Option<(usize, u32, Pose)>,
    auto_key: bool,
    pending_details_key: bool,
    dirty: bool,
    autosave: autosave::Autosave,
    baked_lighting: Option<baked_lighting::BakedLighting>,
    room_lighting: room_lighting::RoomLighting,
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
    visual.faint_bg_color = C::from_rgb(26, 28, 32);
    visual.override_text_color = Some(TEXT);
    visual.selection.bg_fill = BLUE;
    visual.selection.stroke = Stroke::new(1_f32, C::WHITE);
    visual.window_corner_radius = egui::CornerRadius::same(6);
    visual.menu_corner_radius = egui::CornerRadius::same(6);
    visual.window_stroke = Stroke::new(1_f32, LINE);
    visual.widgets.noninteractive.corner_radius = egui::CornerRadius::same(4);
    visual.widgets.inactive.bg_fill = TOOL;
    visual.widgets.inactive.weak_bg_fill = TOOL;
    visual.widgets.inactive.corner_radius = egui::CornerRadius::same(4);
    visual.widgets.hovered.bg_fill = C::from_rgb(56, 60, 68);
    visual.widgets.hovered.weak_bg_fill = visual.widgets.hovered.bg_fill;
    visual.widgets.hovered.corner_radius = egui::CornerRadius::same(4);
    visual.widgets.active.bg_fill = C::from_rgb(0, 92, 174);
    visual.widgets.active.weak_bg_fill = visual.widgets.active.bg_fill;
    visual.widgets.active.corner_radius = egui::CornerRadius::same(4);
    visual.widgets.open.bg_fill = C::from_rgb(48, 52, 60);
    visual.widgets.open.weak_bg_fill = visual.widgets.open.bg_fill;
    visual.widgets.open.corner_radius = egui::CornerRadius::same(4);
    ctx.set_visuals(visual);
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(8., 4.);
        style.spacing.item_spacing = egui::vec2(7., 5.);
        style.spacing.interact_size = egui::vec2(36., 22.);
        style.spacing.icon_width = 16.;
        style.spacing.icon_width_inner = 9.;
        style.spacing.icon_spacing = 8.;
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.indent = 18.;
        style.spacing.scroll.bar_width = 10.;
        style.interaction.resize_grab_radius_side = 7.;
        style.interaction.resize_grab_radius_corner = 11.;
    });
}

fn surface(fill: C, margin: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .inner_margin(margin)
        .stroke(Stroke::new(1_f32, LINE))
}

#[derive(Clone, Copy)]
enum Icon {
    Reset,
    Eye,
    Hidden,
    Camera,
    Light,
    Sun,
    Bulb,
    Spotlight,
    AreaLight,
    SkyLight,
    Cloud,
    Fog,
    Atmosphere,
    Volume,
    Particle,
    CineCamera,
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
    Performance,
    Add,
    Play,
    Pause,
    Stop,
    Drawer,
    Snap,
    GridSnap,
    AngleSnap,
    ScaleSnap,
    CameraSpeed,
}

fn scene_icon(kind: crate::project::SceneActorKind) -> Icon {
    use crate::project::SceneActorKind as K;
    match kind {
        K::Camera => Icon::Camera,
        K::CineCamera => Icon::CineCamera,
        K::DirectionalLight => Icon::Sun,
        K::PointLight => Icon::Bulb,
        K::SpotLight => Icon::Spotlight,
        K::RectLight => Icon::AreaLight,
        K::SkyLight => Icon::SkyLight,
        K::HeightFog => Icon::Fog,
        K::SkyAtmosphere => Icon::Atmosphere,
        K::VolumetricCloud => Icon::Cloud,
        K::WaterLake => Icon::Volume,
        K::Volume => Icon::Volume,
        K::ParticleEmitter => Icon::Particle,
        K::LevelSequence => Icon::Slate,
        K::Empty => Icon::Scene,
    }
}

fn glyph(ui: &mut egui::Ui, icon: Icon, size: f32, color: C) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_glyph(ui.painter(), rect, icon, color);
}

fn aligned_icon_rect(rect: Rect, pixels_per_point: f32) -> Rect {
    let size = rect.size() * pixels_per_point;
    let size = egui::vec2(size.x.round().max(1.), size.y.round().max(1.));
    let center = rect.center().to_vec2() * pixels_per_point;
    let origin = center - size * 0.5;
    let min = egui::pos2(origin.x.round(), origin.y.round());
    Rect::from_min_size(min / pixels_per_point, size / pixels_per_point)
}

fn paint_glyph(p: &egui::Painter, rect: Rect, icon: Icon, color: C) {
    let rect = aligned_icon_rect(rect, p.ctx().pixels_per_point());
    let pt = |x: f32, y: f32| rect.min + egui::vec2(x * rect.width(), y * rect.height());
    let pen = Stroke::new((rect.width() * 0.075).clamp(1.15, 2.0), color);
    let path = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| pt(x, y)).collect(),
            pen,
        ));
    };
    let curve = |points: [(f32, f32); 4]| {
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(
            points.map(|(x,y)| pt(x,y)), false, C::TRANSPARENT, pen,
        ));
    };
    match icon {
        Icon::Reset => {
            curve([(0.25, 0.35), (0.48, 0.02), (0.89, 0.22), (0.86, 0.56)]);
            curve([(0.86, 0.56), (0.83, 0.86), (0.51, 0.92), (0.35, 0.75)]);
            path(&[(0.20, 0.14), (0.19, 0.41), (0.46, 0.39)]);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![pt(0.25, 0.15), pt(0.84, 0.5), pt(0.25, 0.85)],
                color, Stroke::NONE,
            ));
        }
        Icon::Pause => {
            for x in [0.28, 0.57] {
                p.rect_filled(Rect::from_min_max(pt(x, 0.18), pt(x + 0.15, 0.82)), 0.7, color);
            }
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_min_max(pt(0.22, 0.22), pt(0.78, 0.78)), 1., color);
        }
        Icon::Drawer => {
            path(&[(0.13, 0.2), (0.87, 0.2), (0.87, 0.78), (0.13, 0.78), (0.13, 0.2)]);
            path(&[(0.13, 0.48), (0.87, 0.48)]);
            path(&[(0.42, 0.61), (0.58, 0.61)]);
        }
        Icon::Snap => {
            path(&[(0.19, 0.25), (0.19, 0.61), (0.32, 0.76), (0.5, 0.81),
                (0.68, 0.76), (0.81, 0.61), (0.81, 0.25)]);
            path(&[(0.34, 0.25), (0.34, 0.57), (0.41, 0.64), (0.59, 0.64),
                (0.66, 0.57), (0.66, 0.25)]);
            path(&[(0.19, 0.42), (0.34, 0.42)]);
            path(&[(0.66, 0.42), (0.81, 0.42)]);
        }
        Icon::GridSnap => {
            for x in [0.21, 0.5, 0.79] {
                path(&[(x, 0.21), (x, 0.79)]);
                path(&[(0.21, x), (0.79, x)]);
            }
            p.circle_filled(pt(0.5, 0.5), rect.width() * 0.115, color);
        }
        Icon::AngleSnap => {
            path(&[(0.23, 0.23), (0.23, 0.76), (0.84, 0.76)]);
            path(&[(0.23, 0.37), (0.44, 0.41), (0.58, 0.55), (0.62, 0.76)]);
        }
        Icon::ScaleSnap => {
            path(&[(0.18, 0.47), (0.18, 0.82), (0.53, 0.82), (0.53, 0.47), (0.18, 0.47)]);
            path(&[(0.53, 0.47), (0.83, 0.17)]);
            path(&[(0.57, 0.17), (0.83, 0.17), (0.83, 0.43)]);
        }
        Icon::CameraSpeed => {
            path(&[(0.15, 0.73), (0.2, 0.4), (0.36, 0.24), (0.64, 0.24),
                (0.8, 0.4), (0.85, 0.73)]);
            path(&[(0.5, 0.69), (0.7, 0.42)]);
            p.circle_filled(pt(0.5, 0.69), rect.width() * 0.08, color);
        }
        Icon::Performance => {
            p.circle_stroke(pt(0.5, 0.59), rect.width() * 0.37, pen);
            path(&[(0.5, 0.59), (0.79, 0.27)]);
            p.circle_filled(pt(0.5, 0.59), rect.width() * 0.09, color);
        }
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
        Icon::Light | Icon::Sun => {
            p.circle_stroke(rect.center(), rect.width() * 0.22, pen);
            if matches!(icon, Icon::Sun) {
                for step in 0..8 {
                    let a = step as f32 * std::f32::consts::TAU / 8.;
                    path(&[
                        (0.5 + 0.31 * a.cos(), 0.5 + 0.31 * a.sin()),
                        (0.5 + 0.46 * a.cos(), 0.5 + 0.46 * a.sin()),
                    ]);
                }
            } else {
                p.circle_filled(rect.center(), rect.width() * 0.13, color);
            }
        }
        Icon::Bulb => {
            path(&[
                (0.39, 0.67),
                (0.35, 0.57),
                (0.23, 0.43),
                (0.20, 0.29),
                (0.30, 0.15),
                (0.51, 0.10),
                (0.70, 0.16),
                (0.80, 0.30),
                (0.76, 0.45),
                (0.64, 0.57),
                (0.61, 0.67),
                (0.39, 0.67),
            ]);
            path(&[(0.40, 0.77), (0.60, 0.77)]);
            path(&[(0.45, 0.88), (0.55, 0.88)]);
        }
        Icon::Spotlight => {
            path(&[
                (0.10, 0.27),
                (0.29, 0.09),
                (0.64, 0.39),
                (0.43, 0.60),
                (0.10, 0.27),
            ]);
            path(&[
                (0.63, 0.39),
                (0.92, 0.37),
                (0.85, 0.88),
                (0.39, 0.88),
                (0.43, 0.61),
            ]);
        }
        Icon::AreaLight => {
            p.rect_stroke(
                Rect::from_min_max(pt(0.20, 0.27), pt(0.80, 0.72)),
                1,
                pen,
                StrokeKind::Inside,
            );
            for x in [0.26, 0.50, 0.74] {
                path(&[(x, 0.10), (x, 0.18)]);
                path(&[(x, 0.80), (x, 0.91)]);
            }
            path(&[(0.04, 0.50), (0.12, 0.50)]);
            path(&[(0.88, 0.50), (0.96, 0.50)]);
        }
        Icon::SkyLight | Icon::Atmosphere => {
            path(&[
                (0.06, 0.66),
                (0.15, 0.44),
                (0.31, 0.27),
                (0.50, 0.21),
                (0.69, 0.27),
                (0.85, 0.44),
                (0.94, 0.66),
            ]);
            path(&[(0.08, 0.68), (0.92, 0.68)]);
            if matches!(icon, Icon::SkyLight) {
                for x in [0.28, 0.50, 0.72] {
                    path(&[(x, 0.75), (x, 0.93)]);
                }
            } else {
                path(&[(0.12, 0.80), (0.88, 0.80)]);
                path(&[(0.24, 0.91), (0.76, 0.91)]);
            }
        }
        Icon::Cloud | Icon::Fog => {
            curve([(0.19, 0.65), (0.02, 0.65), (0.08, 0.36), (0.30, 0.38)]);
            curve([(0.30, 0.38), (0.36, 0.11), (0.66, 0.12), (0.73, 0.38)]);
            curve([(0.73, 0.38), (0.95, 0.35), (1.00, 0.65), (0.82, 0.65)]);
            path(&[(0.82, 0.65), (0.19, 0.65)]);
            if matches!(icon, Icon::Fog) {
                path(&[(0.08, 0.76), (0.86, 0.76)]);
                path(&[(0.22, 0.89), (0.95, 0.89)]);
            }
        }
        Icon::Volume => {
            path(&[
                (0.25, 0.32),
                (0.52, 0.13),
                (0.89, 0.13),
                (0.89, 0.61),
                (0.64, 0.83),
                (0.18, 0.83),
                (0.18, 0.33),
                (0.64, 0.33),
                (0.89, 0.13),
            ]);
            path(&[(0.64, 0.33), (0.64, 0.83)]);
        }
        Icon::Particle => {
            for (x, y, r) in [
                (0.28, 0.27, 0.13),
                (0.67, 0.20, 0.08),
                (0.64, 0.62, 0.18),
                (0.22, 0.79, 0.07),
            ] {
                p.circle_filled(pt(x, y), rect.width() * r, color);
            }
        }
        Icon::CineCamera => {
            p.circle_stroke(pt(0.28, 0.29), rect.width() * 0.14, pen);
            p.circle_stroke(pt(0.57, 0.23), rect.width() * 0.17, pen);
            p.rect_filled(
                Rect::from_min_max(pt(0.13, 0.45), pt(0.67, 0.82)),
                1.,
                color,
            );
            path(&[(0.67, 0.58), (0.92, 0.44), (0.92, 0.86), (0.67, 0.72)]);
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
        let opening = Self::opening_camera(&project);
        let camera = opening.unwrap_or_default();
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
        let last_frame = project.sequence.last_frame();
        let mut movie = sequencer::MovieUi::default();
        movie.update_sequence_end(crate::sequence::DEFAULT_LAST_FRAME, last_frame);
        let mut editor = Self {
            project,
            gpu,
            meshes,
            camera,
            selected_asset: None,
            selected_actor: None,
            assets_search: String::new(),
            content_kind: ContentKind::default(),
            content_path: ContentPath::Root,
            texture_thumbnails: Default::default(),
            actors_search: String::new(),
            import_path: String::new(),
            import_into_level: false,
            settings,
            command_ui: Default::default(),
            file_ui: Default::default(),
            window_ui: Default::default(),
            environment_mixer: Default::default(),
            environment_probe_ui: Default::default(),
            property_matrix: Default::default(),
            asset_tools: Default::default(),
            light_mixer: Default::default(),
            hlod_outliner: Default::default(),
            console_vars: Default::default(),
            device_log: Default::default(),
            large_worlds: Default::default(),
            preferences: None,
            preferences_error: None,
            project_settings: Default::default(),
            show_import: false,
            show_content: false,
            drawer_open: false,
            drawer_view: Default::default(),
            reveal_outliner: None,
            chrome: Default::default(),
            camera_inset: None,
            posed_meshes: Default::default(),
            show_actor_icons: true,
            show_actor_guides: true,
            free_cloud_time: 0.,
            weather_epoch: None,
            weather_live_seconds: None,
            physics_preview: Default::default(),
            model_export: None,
            modes: Default::default(),
            add_menu: Default::default(),
            stock_shape_assets: Default::default(),
            media_plate_request: None,
            pilot_camera: None,
            focus_pick_camera: None,
            camera_menu: Default::default(),
            asset_modes: Default::default(),
            asset_editors: Default::default(),
            class_panel: None,
            terrain_mode: Default::default(),
            set_dressing: Default::default(),
            gizmo: Default::default(),
            show_sequencer: false,
            selected_animation_section: None,
            selected_animation_group: None,
            game_view: false,
            play_test: None,
            mission_setup: None,
            show_transform_curves: false,
            dope_sheet: Default::default(),
            motion_tools: Default::default(),
            measurement: Default::default(),
            animation_workspace: Default::default(),
            shot_edit: Default::default(),
            movie,
            takes: Default::default(),
            shake_previewer: Default::default(),
            composure: Default::default(),
            blueprint_ui: Default::default(),
            widget_ui: Default::default(),
            follow_camera_cuts: false,
            paused_blink_enabled: true,
            paused_blink_since: None,
            paused_blink_sample: None,
            transport: Transport::with_last_frame(last_frame),
            dialogue_preview: Default::default(),
            lip_sync: Default::default(),
            track_search: String::new(),
            focus_track_search: false,
            pose_draft: None,
            auto_key: false,
            pending_details_key: false,
            dirty: false,
            autosave: Default::default(),
            baked_lighting: None,
            room_lighting: Default::default(),
            exit_prompt: false,
            project_prompt: None,
            project_request: None,
            status: (true, status.to_owned()),
        };
        if let Some(layout) = editor.settings.active_workspace {
            editor.apply_layout_preset(layout);
        }
        editor.restore_baked_lighting();
        editor.restore_room_lighting();
        if let Some(error) = settings_error {
            editor.status = (false, error);
        }
        if let Err(error) = editor.load_project_settings() {
            // Opening for repair is still possible. Exports must not
            // silently bake fallback defaults into a completed job.
            let issue = format!("{error:#}");
            editor.project_settings.load_error = Some(issue.clone());
            editor.status = (false, issue);
        }
        if opening.is_none() {
            if let Some(i) = editor.project.actors.iter().position(|a| a.visible && a.scene.is_none()) {
                editor.selected_actor = Some(i);
                editor.frame_selected();
            }
        }
        Ok(editor)
    }

    fn import_file(&mut self, path: PathBuf, reveal_browser: bool) -> bool {
        match self.project.import(&path) {
            Ok(index) => {
                let asset = &self.project.assets[index];
                self.meshes.push(self.gpu.upload(&asset.mesh));
                self.track_imported_source(index, &path);
                let asset = &self.project.assets[index];
                self.status = (
                    true,
                    format!("Imported {} · select Add to Scene to place it", asset.name),
                );
                if asset.animation_only() {
                    self.status = (true, format!(
                        "Imported {} as motion. Select a humanoid, then Sequencer > Animation + > Project Motion Library. {}",
                        asset.name, asset.mesh.warnings.join(" "),
                    ).trim_end().to_owned());
                } else if !asset.mesh.warnings.is_empty() {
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
                self.content_path = ContentPath::Model(
                    index,
                    if reveal_browser {
                        ContentKind::All
                    } else {
                        ContentKind::Meshes
                    },
                );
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
        let before = self.history_snapshot();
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
                self.select_actor(index);
                self.add_menu.record_placed_asset(asset);
                self.record_edit("Place Actor", before);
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

    /// Frame actual authored ground, never the sky/lighting actor or a
    /// hardcoded point tied to one terrain template.
    fn opening_camera(project: &Project) -> Option<OrbitCamera> {
        use crate::project::Builtin;
        let authored = project.actors.iter().filter(|a| a.visible && a.scene.is_none() &&
            project.assets[a.asset].builtin.is_none() && !project.assets[a.asset].animation_only());
        let subject = authored.clone().find(|a| project.assets[a.asset].mesh.rig.is_some())
            .or_else(|| authored.clone().next());
        let subject_center = subject.map(|a| {
            let (center, _) = project.assets[a.asset].mesh.center_radius();
            a.transform().transform_point3(center)
        });
        let ground = [Builtin::Landscape, Builtin::Stage].into_iter().find_map(|kind| {
            project.actors.iter().find(|a| a.visible && a.scene.is_none() &&
                project.assets[a.asset].builtin == Some(kind)).map(|a| (a, kind))
        });
        if let Some((ground, kind)) = ground {
            let (lo, hi) = project.assets[ground.asset].mesh.bounds()?;
            let transform = ground.transform();
            let local_center = lo.lerp(hi, 0.5);
            let xz = subject_center.map(|p| transform.inverse().transform_point3(p))
                .filter(|p| p.is_finite() && p.x >= lo.x && p.x <= hi.x && p.z >= lo.z && p.z <= hi.z)
                .unwrap_or(local_center);
            let y = if kind == Builtin::Landscape {
                project.terrain_local_height(xz.x, xz.z).unwrap_or(local_center.y)
            } else {
                hi.y
            };
            let scale = ground.effective_scale();
            let footprint = ((hi.x - lo.x) * scale.x).hypot((hi.z - lo.z) * scale.z);
            let distance = if kind == Builtin::Landscape { (footprint * 0.20).clamp(12., 38.) }
                else { (footprint * 0.30).clamp(7., 18.) };
            return Some(OrbitCamera {
                target: transform.transform_point3(Vec3::new(xz.x, y, xz.z)) + Vec3::Y * 0.8,
                distance, yaw: 0.54, pitch: 0.32,
                roll: 0.,
            });
        }
        if project.outdoor {
            let mut camera = OrbitCamera::default();
            if let (Some(actor), Some(center)) = (subject, subject_center) {
                let (_, radius) = project.assets[actor.asset].mesh.center_radius();
                camera.frame(center, radius * actor.effective_scale().max_element());
            }
            return Some(camera);
        }
        None
    }

    fn frame_selected(&mut self) {
        if let Some((actor, [x, z])) = self.selected_landscape_proxy() {
            if let Some(record) = self.project.terrain_record() {
                let [lo, hi] = record.component_bounds(x, z);
                let p = record.component_center(x, z);
                let y = self.project.terrain_local_height(p.x, p.y).unwrap_or(0.);
                let instance = &self.project.actors[actor];
                self.camera.frame(
                    instance
                        .transform()
                        .transform_point3(Vec3::new(p.x, y, p.y)),
                    lo.distance(hi) * 0.5 * instance.effective_scale().max_element(),
                );
                return;
            }
        }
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
            self.camera = Self::opening_camera(&self.project).unwrap_or_default();
        }
    }

    fn save(&mut self) -> bool {
        match self.save_with_draft(Project::save) {
            Ok(()) => {
                self.dirty = false;
                self.status = (true, if self.project.level == crate::project::Level::Main {
                    String::from("Project saved")
                } else {
                    format!("Saved level {}", self.project.level_name())
                });
                self.finish_autosave(true);
                if let Err(e) = self.project.remember_level(false) {
                    self.status = (false, format!("Level saved; recent list not saved: {e:#}"));
                }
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
            self.file_edit_menus(ui);
            self.render_window_menu(ui);
            self.additional_menus(ui);
        }
    }

    fn open_preferences(&mut self) {
        self.preferences = Some(self.settings.clone());
        self.preferences_error = None;
    }

    fn duplicate_selected(&mut self) {
        if self.selected_landscape_proxy().is_some() {
            self.status = (false, "Select the parent Landscape to duplicate it.".into());
            return;
        }
        let Some(actor) = self
            .selected_actor
            .and_then(|index| self.project.actors.get(index))
            .cloned()
        else {
            return;
        };
        if self.project.assets[actor.asset].builtin == Some(crate::project::Builtin::Landscape) {
            return;
        }
        let before = self.history_snapshot();
        if self.insert_actor_copy(actor) {
            self.record_edit("Duplicate Actor", before);
        }
    }

    fn insert_actor_copy(&mut self, actor: crate::project::Actor) -> bool {
        if actor.physics.is_some()
            && self
                .project
                .actors
                .iter()
                .filter(|a| a.physics.is_some())
                .count()
                >= Project::MAX_PHYSICS_BODIES
        {
            self.status = (false, "Physics body limit reached".into());
            return false;
        }
        if actor.world.class.as_ref().is_some_and(|b| {
            self.project.world.classes.get(&b.class).is_none_or(|d| {
                self.project.assets.get(actor.asset).is_none_or(|a| a.file != d.file)
            })
        }) {
            self.status = (false, "The copied class or mesh no longer exists. Copy the actor again.".into());
            return false;
        }
        let placed = if let Some(scene) = actor.scene {
            self.project.place_scene_actor(scene.kind(), actor.position)
        } else {
            self.project.place(actor.asset)
        };
        match placed {
            Ok(index) => {
                let name = self.project.actors[index].name.clone();
                let asset = self.project.actors[index].asset;
                let source = actor.name.clone();
                let mut dup = actor;
                dup.name = name;
                dup.asset = asset;
                dup.world.uid = self.project.actors[index].world.uid;
                dup.outliner_order = None;
                if dup
                    .outliner_folder
                    .is_some_and(|id| !self.project.outliner_folders.iter().any(|f| f.id == id))
                {
                    dup.outliner_folder = None;
                }
                self.project.actors[index] = dup;
                self.select_actor(index);
                self.actors_search.clear();
                self.dirty = true;
                self.status = (true, format!("Copied {source} into the scene"));
                true
            }
            Err(err) => {
                self.status = (false, format!("{err:#}"));
                false
            }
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
                .add_filter("Models and animation", crate::import::EXTENSIONS)
                .add_filter("glTF", &["glb", "gltf"])
                .add_filter("FBX", &["fbx"])
                .add_filter("VRM", &["vrm"])
                .add_filter("Motion capture", &["vrma", "bvh"])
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

    fn refresh_rig_poses(&mut self, selected: Option<usize>) -> usize {
        let (camera, config) = self.displayed_view();
        self.refresh_rig_poses_at_eye(selected, camera.ray_for(1., glam::Vec2::ZERO, config).0, !config.projection.is_orthographic())
    }

    fn refresh_rig_poses_at_eye(&mut self, selected: Option<usize>, camera_eye: Vec3, allow_skeletal_lod: bool) -> usize {
        self.refresh_rigs(selected, camera_eye, allow_skeletal_lod, None)
    }

    // Game classes use the same GPU/CPU skin caches, never the parked
    // Sequencer frame, pose drafts, or animation graph.
    fn refresh_rigs(&mut self, selected: Option<usize>, camera_eye: Vec3, allow_skeletal_lod: bool, game_seconds: Option<f32>) -> usize {
        let frame = self.transport.frame();
        let fps = self.project.sequence.fps;
        let mut active = [usize::MAX; crate::rig::ACTIVE_RIGS];
        // Keep the character being edited live in both previews. The asset-mode
        // mesh selection is independent (the animation workspace passes None).
        let priority = self.selected_actor.filter(|_|game_seconds.is_none());
        let entries = priority
            .into_iter()
            .chain((0..self.project.actors.len()).filter(|&i| Some(i) != priority))
            .filter_map(|i| {
                let actor = self.project.actors.get(i)?;
                if game_seconds.is_some() && (actor.world.class.is_none() || actor.playback.is_none() || !actor.visible) {
                    return None;
                }
                let rig = animated_rig(&self.project, i, actor).or_else(|| {
                    if self.fk_draft(i, frame).is_none() && !self.has_ik_draft(i, frame) { return None; }
                    self.project.assets.get(actor.asset)?.mesh.rig.as_ref()
                })?;
                let base = self
                    .asset_modes
                    .mesh_for(&self.project, selected, i)
                    .or_else(|| self.meshes.get(actor.asset))?;
                Some((i, rig, base))
            });
        let mut total = 0;
        let mut jobs = Vec::new();
        for (slot, (i, rig, base)) in entries.enumerate() {
            total += 1;
            if slot >= active.len() {
                continue;
            }
            let actor = &self.project.actors[i];
            let (world, mut sample) = if let Some(seconds) = game_seconds {
                (actor.transform(), rig.sample(actor.playback, &[], seconds * fps as f32, fps))
            } else {
                let world = self.widget_ui.actor_transform(i, self.actor_visual_transform(i, actor));
                let mut sample = self.project.character_pose_sample(i, actor, rig, frame as f32, fps, world, Some(camera_eye));
                if let Some((owner, weight)) = self.paused_blink_sample.filter(|(owner, _)| *owner == i) {
                    debug_assert_eq!(i, owner);
                    actor.apply_face_animation(&mut sample, rig, frame as f32, fps, Some(weight));
                }
                self.apply_ik_draft(i, frame, world, &mut sample);
                if let Some((channel, value)) = self.fk_draft(i, frame) {
                    sample.body_offsets[channel as usize] = value;
                }
                (world, sample)
            };
            if allow_skeletal_lod {
                crate::skeleton::apply_bone_lod(&self.project.sequence.skeletons, rig, camera_eye, world, &mut sample);
            }
            active[slot] = i;
            let key = self.gpu.rig_mesh_key(base);
            if self.posed_meshes.get(&i).is_some_and(|old| {
                old.original == key && std::sync::Arc::ptr_eq(&old.rig, rig) && old.sample == sample
            }) {
                continue;
            }
            jobs.push((i, rig.clone(), sample, key));
        }
        // Pose the live rigs: on the GPU when the sample's morphs are inert,
        // otherwise on the CPU (spread over the cores, uploads serial).
        let mut cpu = Vec::new();
        for (i, rig, sample, key) in jobs {
            let matching = self.posed_meshes.get(&i).is_some_and(|old| {
                old.original == key && std::sync::Arc::ptr_eq(&old.rig, &rig)
            });
            if let Some(palette) = rig.gpu_skin_palette(sample) {
                let weights = rig.morph_weights(sample);
                if matching {
                    let old = self.posed_meshes.get_mut(&i).expect("checked above");
                    if self.gpu.skin_variant(&mut old.mesh, &palette, &weights) {
                        old.sample = sample;
                        continue;
                    }
                } else if let Some(data) = rig.gpu_skin_data() {
                    let base = self
                        .asset_modes
                        .mesh_for(&self.project, selected, i)
                        .or_else(|| self.meshes.get(self.project.actors[i].asset));
                    if let Some(base) = base {
                        if let Some(mut mesh) = self.gpu.gpu_skin_variant(base, &data) {
                            if self.gpu.skin_variant(&mut mesh, &palette, &weights) {
                                self.posed_meshes
                                    .insert(i, PosedMesh { original: key, rig, sample, mesh });
                                continue;
                            }
                        }
                    }
                }
            }
            cpu.push((i, rig, sample, key));
        }
        let posed: Vec<(usize, std::sync::Arc<crate::rig::Rig>, crate::rig::Sample, u64, Option<Vec<crate::mesh::Vertex>>)> =
            std::thread::scope(|scope| {
                let handles: Vec<_> = cpu
                    .into_iter()
                    .map(|(i, rig, sample, key)| {
                        scope.spawn(move || {
                            let vertices = rig.skin_sample(sample);
                            (i, rig, sample, key, vertices)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle
                            .join()
                            .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
                    })
                    .collect()
            });
        for (i, rig, sample, key, vertices) in posed {
            let Some(vertices) = vertices else {
                self.posed_meshes.remove(&i);
                continue;
            };
            if let Some(old) = self.posed_meshes.get_mut(&i) {
                if old.original == key && self.gpu.update_variant(&mut old.mesh, &vertices) {
                    old.rig = rig;
                    old.sample = sample;
                    continue;
                }
            }
            let Some(base) = self
                .asset_modes
                .mesh_for(&self.project, selected, i)
                .or_else(|| self.meshes.get(self.project.actors[i].asset))
            else {
                continue;
            };
            self.posed_meshes.insert(
                i,
                PosedMesh {
                    original: key,
                    rig,
                    sample,
                    mesh: self.gpu.upload_variant(base, &vertices, "posed character"),
                },
            );
        }
        self.posed_meshes.retain(|i, _| active.contains(i));
        total
    }

    fn actor_details(&mut self, ui: &mut egui::Ui) {
        let pinned = self.details_locked_actor();
        if pinned.is_none() {
            if self.hlod_details(ui) {
                return;
            }
            if let Some((actor, cell)) = self.selected_landscape_proxy() {
                self.landscape_proxy_details(ui, actor, cell);
                return;
            }
        }
        let Some(index) = pinned.or(self.selected_actor) else {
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
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-details-actor"), index));
        let is_selected = self.selected_actor == Some(index)
            && self.selected_landscape_proxy().is_none();
        let mut actor = self.project.actors[index].clone();
        let animated = self.animated_pose(index);
        if let Some(pose) = self.gizmo_pose(index).or(animated) {
            pose.apply(&mut actor);
        }
        let (detail_page, detail_filter) = self.detail_chrome(ui, index);
        let initial_pose = Pose::capture(&actor);
        let mut changed = false;
        let mut delete = false;
        let mut scene_changed = false;
        let mut portrait_focus = false;
        let mut toggle_pilot = false;
        let mut key_pinned = false;
        let mut reset_pivot = false;
        let mut bake_pivot = false;
        egui::ScrollArea::vertical()
            .id_salt("object_details")
            .show(ui, |ui| {
                use details_panel::DetailPage;
                let fav_only = details_panel::favorites_only(ui.ctx(), &self.project.root);
                let fav_transform = details_panel::has_any_favorite(
                    ui.ctx(),
                    &self.project.root,
                    &[
                        "Mobility",
                        "Location",
                        "Rotation (degrees)",
                        "Scale (local axes)",
                    ],
                );
                let transform_query = detail_filter.is_empty()
                    || details_panel::matches(
                        &detail_filter,
                        "transform location position rotation scale mobility",
                    );
                if !matches!(detail_page, DetailPage::General | DetailPage::All)
                    || !transform_query
                    || (fav_only && !fav_transform)
                {
                    let view = if detail_page == details_panel::DetailPage::General {
                        details_panel::DetailPage::All
                    } else {
                        detail_page
                    };
                    self.show_detail_category(ui, &mut actor, view, &detail_filter);
                    return;
                }
                if matches!(actor.scene, None | Some(crate::project::SceneActor::DirectionalLight(_))) {
                    use crate::project::Mobility;
                    ui.horizontal_wrapped(|ui| {
                        details_panel::active_detail_star(ui, "Mobility");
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
                let is_camera = matches!(
                    actor.scene,
                    Some(crate::project::SceneActor::Camera(_) | crate::project::SceneActor::CineCamera(_))
                );
                let active_pilot = self.pilot_camera == Some(index);
                if actor.scene.is_none() {
                    ui.add(egui::Label::new(&self.project.assets[actor.asset].name).truncate());
                    if self.project.assets[actor.asset].builtin.is_none() {
                        let caption = actor.world.class.as_ref().map_or_else(|| "Create / link class".to_owned(), |b|format!("Class: {}",b.class));
                        if ui.button(caption).clicked() {
                            self.select_actor(index);
                            self.open_class_panel(Some(actor.asset),0);
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.project.assets[actor.asset].builtin.is_none(),
                                egui::Button::new("Open Static Mesh Editor…"),
                            )
                            .clicked()
                        {
                            self.open_mesh_editor(actor.asset);
                        }
                        if ui
                            .add_enabled(
                                actor.visible || active_pilot,
                                egui::Button::new(if active_pilot { "Stop Piloting" } else { "Pilot Actor" }),
                            )
                            .on_hover_text("Look through this actor and steer it with RMB + WASD.")
                            .clicked()
                        {
                            toggle_pilot = true;
                        }
                    });
                } else if !is_camera {
                    if ui
                        .add_enabled(
                            actor.visible || active_pilot,
                            egui::Button::new(if active_pilot { "Stop Piloting" } else { "Pilot Actor" }),
                        )
                        .on_hover_text("Look through this actor and steer it with RMB + WASD.")
                        .clicked()
                    {
                        toggle_pilot = true;
                    }
                }
                ui.separator();
                ui.label(RichText::new("Transform").strong());
                if self.auto_key_active() {
                    ui.small("Auto Key on · transform edits are keyed at the playhead");
                } else if animated.is_some() && !is_selected {
                    key_pinned = ui.button("Key Inspected Transform")
                        .on_hover_text("Key the actor in this panel, not the viewport selection.")
                        .clicked();
                } else if animated.is_some() {
                    ui.small("Sequence preview · press I or Key Transform to keep edits");
                }

                if matches!(actor.scene, Some(crate::project::SceneActor::DirectionalLight(light)) if light.atmosphere_sun) {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Daylight").clicked() {
                            actor.rotation = Vec3::new(25., 147., 0.);
                            changed = true;
                        }
                        if ui.small_button("Sunset").clicked() {
                            actor.rotation = Vec3::new(4., 150., 0.);
                            changed = true;
                        }
                    });
                }
                changed |= reset_vector_header(ui, "Location", &mut actor.position, Vec3::ZERO);
                changed |= gizmo_xyz(
                    ui,
                    &mut actor.position,
                    -100_000. ..=100_000.,
                    0.05,
                    self.settings
                        .translation_snap
                        .then_some(self.settings.translation_step),
                );
                let default_rotation = match actor.scene {
                    Some(crate::project::SceneActor::DirectionalLight(light))
                        if self.project.outdoor && light.atmosphere_sun => Vec3::new(29., 145., 0.),
                    Some(scene) => scene.kind().default_rotation(),
                    None => Vec3::ZERO,
                };
                changed |= reset_vector_header(ui, "Rotation (degrees)", &mut actor.rotation, default_rotation);
                changed |= gizmo_xyz(
                    ui,
                    &mut actor.rotation,
                    -360_000. ..=360_000.,
                    0.25,
                    self.settings
                        .rotation_snap
                        .then_some(self.settings.rotation_step),
                );
                changed |= reset_vector_header(ui, "Scale (local axes)", &mut actor.scale_axes, Vec3::ONE);
                let mut scale = actor.effective_scale();
                if gizmo_xyz(ui, &mut scale, 0.001..=1000., 0.01,
                    self.settings.scale_snap.then_some(self.settings.scale_step)) {
                    actor.set_effective_scale(scale);
                    changed = true;
                }
                ui.horizontal(|ui| {
                    ui.small("Uniform multiplier");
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
                    changed |= placement::reset_value(ui, "Uniform multiplier", &mut actor.scale, 1.);
                });
                ui.add_enabled_ui(is_selected, |ui| ui.horizontal_wrapped(|ui| {
                    ui.small("Pivot");
                    let edit = ui
                        .selectable_label(self.gizmo.edit_pivot, "Edit Pivot")
                        .on_hover_text("Move the gizmo pivot without moving the actor, or Alt+Middle-Click a mesh surface.");
                    if edit.clicked() {
                        self.gizmo.edit_pivot = !self.gizmo.edit_pivot;
                    }
                    let has_temp = self.gizmo.temp_pivot.is_some_and(|(owner, off)| owner == index && off.length_squared() > 1e-8);
                    if ui.add_enabled(has_temp, egui::Button::new("Reset Pivot")).clicked() {
                        reset_pivot = true;
                    }
                    if ui
                        .add_enabled(self.can_bake_temp_pivot(index), egui::Button::new("Bake Pivot"))
                        .on_hover_text("Bake the temporary pivot into a new static mesh copy.")
                        .clicked()
                    {
                        bake_pivot = true;
                    }
                }));
                if detail_page != DetailPage::All && actor.scene.is_none() && self.project.assets[actor.asset].builtin.is_none() {
                    self.physics_controls(ui, &mut actor);
                }
                if let Some(rig) = self.project.assets[actor.asset].mesh.rig.as_ref() {
                    ui.separator();
                    ui.strong("Skeletal Animation");
                    if rig.has_portrait_anchor() {
                        let action = ui.add_enabled(self.portrait_camera_candidate().is_some(),
                            egui::Button::new("Focus Camera on Character"))
                            .on_hover_text("Enable portrait depth of field and track the eyes/head using the active or only Cine Camera.");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-focus-camera-on-character"), action.rect));
                        portrait_focus = action.clicked();
                    }
                    let spring_links = rig.spring_link_count();
                    if spring_links != 0 {
                        ui.checkbox(&mut actor.spring_bones, "Enable Spring Bones")
                            .on_hover_text(format!("{spring_links} VRM 1.0 spring links. Timeline-driven hair and accessories; collider shapes are not simulated."));
                    }
                    if !actor.animation_sections.is_empty() {
                        ui.small("Sequencer sections override the single-clip preview below.");
                    }
                    ui.small(format!("{} joint slots · {} embedded clips", rig.joint_count(), rig.clips.len()));
                    let label = actor.playback.and_then(|p| rig.clips.get(p.clip)).map_or("Bind Pose", |c| c.name.as_str());
                    egui::ComboBox::from_id_salt(("rig-clip", index)).selected_text(label).show_ui(ui, |ui| {
                        ui.selectable_value(&mut actor.playback, None, "Bind Pose");
                        for (i, clip) in rig.clips.iter().enumerate() {
                            let target = Some(actor.playback.map_or_else(|| crate::rig::Playback::new(i), |playback| {
                                if playback.clip == i { playback } else {
                                    crate::rig::Playback { start_frame: playback.start_frame, speed: playback.speed,
                                        repeat: playback.repeat, ..crate::rig::Playback::new(i) }
                                }
                            }));
                            ui.selectable_value(&mut actor.playback, target, format!("{} ({:.2}s)", clip.name, clip.duration));
                        }
                    });
                    if let Some(playback) = &mut actor.playback {
                        ui.checkbox(&mut playback.repeat, "Loop clip");
                        ui.add(egui::DragValue::new(&mut playback.speed).range(0.05..=4.).speed(0.02).prefix("Speed ").suffix("×"));
                        ui.add(egui::DragValue::new(&mut playback.start_frame).range(0..=self.project.sequence.last_frame()).prefix("Start frame "));
                        if ui.button("Start at Playhead").clicked() { playback.start_frame = self.transport.frame(); }
                    } else if rig.clips.is_empty() {
                        ui.weak("No embedded clip. In Sequencer, use Animation + to retarget an imported humanoid clip.");
                    }
                }
                if let Some(scene) = actor.scene.as_mut() {
                    scene_changed = self.scene_actor_properties(ui, index, scene);
                }
                ui.separator();
                delete = ui
                    .add_enabled(is_selected, egui::Button::new("Remove from Scene"))
                    .on_disabled_hover_text("Select this actor in the scene before removing it.")
                    .clicked();
                if detail_page == DetailPage::All {
                    self.show_detail_category(ui,&mut actor,detail_page,&detail_filter);
                }
            });
        if delete {
            self.remove_selected();
            return;
        }
        let auto_key = self.auto_key_active();
        let old = &self.project.actors[index];
        let actor_edit = (changed && !auto_key && animated.is_none() && Pose::capture(&actor) != initial_pose)
            || scene_changed
            || actor.visible != old.visible
            || actor.mobility != old.mobility
            || actor.physics != old.physics
            || actor.playback != old.playback
            || actor.spring_bones != old.spring_bones
            || actor.world != old.world;
        let before = actor_edit.then(|| self.history_snapshot()).flatten();
        if actor.visible != self.project.actors[index].visible {
            self.project.actors[index].visible = actor.visible;
            self.dirty = true;
        }
        if actor.mobility != self.project.actors[index].mobility {
            self.project.actors[index].mobility = actor.mobility;
            self.dirty = true;
        }
        if actor.world != self.project.actors[index].world {
            self.project.actors[index].world = actor.world.clone();
            self.dirty = true;
        }
        if actor.physics != self.project.actors[index].physics
            && actor.physics.is_none_or(|b| b.valid())
        {
            self.project.actors[index].physics = actor.physics;
            if actor.physics.is_some_and(|s| s.enabled) {
                self.project.actors[index].mobility = crate::project::Mobility::Movable;
            }
            self.dirty = true;
        }
        if actor.spring_bones != self.project.actors[index].spring_bones {
            self.project.actors[index].spring_bones = actor.spring_bones;
            self.dirty = true;
        }
        if actor.playback != self.project.actors[index].playback {
            self.project.actors[index].playback = actor.playback;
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
                if animated.is_some() || auto_key {
                    self.pose_draft = Some((index, self.transport.frame(), pose));
                    self.pending_details_key = auto_key;
                } else {
                    pose.apply(&mut self.project.actors[index]);
                    self.dirty = true;
                }
            }
        }
        if actor_edit {
            self.record_edit("Edit Actor Details", before);
        }
        if key_pinned {
            self.write_transform_key(index, Pose::capture(&actor));
        }
        if portrait_focus {
            self.focus_camera_on_character(index);
        }
        if toggle_pilot {
            self.follow_camera_cuts = false;
            self.pilot_camera = if self.pilot_camera == Some(index) {
                None
            } else {
                Some(index)
            };
        }
        if reset_pivot {
            self.reset_temp_pivot();
        }
        if bake_pivot {
            self.bake_temp_pivot(index);
        }
    }

    fn physics_controls(&self, ui: &mut egui::Ui, actor: &mut crate::project::Actor) {
        egui::CollapsingHeader::new("Physics").show(ui, |ui| {
            let room = actor.physics.is_some() || self.project.actors.iter().filter(|a| a.physics.is_some()).count() < Project::MAX_PHYSICS_BODIES;
            let mut mode = actor.physics.map_or(0, |b| if b.enabled { 2 } else { 1 });
            let before = mode;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut mode, 0, "Off");
                ui.add_enabled_ui(room, |ui| {
                    ui.selectable_value(&mut mode, 1, "Static Collider");
                    ui.selectable_value(&mut mode, 2, "Simulate");
                });
            });
            if mode != before {
                let mut settings = actor.physics.unwrap_or_default();
                settings.enabled = mode == 2;
                actor.physics = (mode != 0).then_some(settings);
            }
            if !room { ui.weak("Physics body limit reached."); }
            if let Some(body) = &mut actor.physics {
                use crate::physics::ColliderShape;
                let defaults = crate::physics::PhysicsSettings::default();
                let label = |shape| match shape {
                    ColliderShape::LegacyBox => "Legacy Box (translation only)",
                    ColliderShape::Box => "Box",
                    ColliderShape::Sphere => "Sphere",
                    ColliderShape::Capsule => "Capsule",
                };
                if !body.enabled {
                    let available = self.project.assets.get(actor.asset).is_some_and(|a|
                        a.builtin != Some(crate::project::Builtin::Landscape)
                        && crate::gameplay::can_walk_mesh(&a.mesh));
                    ui.add_enabled(available || body.play_mesh, egui::Checkbox::new(
                        &mut body.play_mesh, "Use mesh in Play Test",
                    )).on_hover_text("Walk through actual openings. Static triangles only; transparency is not a hole. Cinematic physics still uses the collider below.");
                    if body.play_mesh {
                        ui.weak("Player uses triangles. Collider below is for cinematic physics.");
                    } else if !available {
                        ui.weak("Needs a static, unskinned mesh up to 250,000 triangles.");
                    }
                }
                let prior = body.collider;
                egui::ComboBox::from_label("Collider")
                    .selected_text(label(body.collider))
                    .show_ui(ui, |ui| {
                        for shape in [ColliderShape::LegacyBox, ColliderShape::Box, ColliderShape::Sphere, ColliderShape::Capsule] {
                            ui.selectable_value(&mut body.collider, shape, label(shape));
                        }
                    });
                if body.collider != prior {
                    body.lock_rotation = body.collider == ColliderShape::Capsule;
                }
                if body.collider != ColliderShape::LegacyBox {
                    ui.add(egui::Slider::new(&mut body.friction, 0.0..=1.).text("Friction"));
                    if body.enabled {
                        ui.checkbox(&mut body.lock_rotation, "Lock Rotation");
                        let allowed = self.project.assets.get(actor.asset).is_some_and(|asset| {
                            asset.builtin != Some(crate::project::Builtin::Landscape) && impact_meshes::eligible(&asset.mesh)
                        });
                        ui.add_enabled(allowed, egui::Checkbox::new(&mut body.impact_dents, "Impact dents"))
                            .on_hover_text("Visual only. Hard hits from other physics colliders deform nearby vertices in Play and movie renders. Does not reshape the collider or affect the fallback floor.");
                        if !allowed {
                            ui.weak("Dents need a non-landscape, unskinned mesh up to 240,000 triangle vertices.");
                        } else if body.impact_dents {
                            ui.weak("Use a detailed mesh. Dents move existing vertices only; pause restores the authored shape.");
                        }
                    }
                    ui.weak("A non-legacy collider enables Rapier for scene bodies. Legacy boxes keep their rotation locked.");
                }
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut body.restitution, 0.0..=1.).text("Bounciness"));
                    placement::reset_value(ui, "Bounciness", &mut body.restitution, defaults.restitution);
                });
                if body.enabled {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut body.mass).range(0.01..=100_000.).prefix("Mass ").speed(0.1));
                        placement::reset_value(ui, "Mass", &mut body.mass, defaults.mass);
                    });
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut body.gravity_scale, 0.0..=8.).text("Gravity Scale"));
                        placement::reset_value(ui, "Gravity Scale", &mut body.gravity_scale, defaults.gravity_scale);
                    });
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut body.floor_height).range(-100_000.0..=100_000.).prefix("Floor Y ").speed(0.1));
                        placement::reset_value(ui, "Floor Y", &mut body.floor_height, defaults.floor_height);
                    });
                    reset_vector_header(ui, "Initial velocity (units/sec)", &mut body.linear_velocity, defaults.linear_velocity);
                    xyz(ui, &mut body.linear_velocity, -250.0..=250., 0.1, None);
                    ui.weak("Play previews physics from the frame 0 transform key (or actor pose). Pause or scrub to edit authored placement. Later transform keys do not drive simulation.");
                    ui.weak("Contacts upright, visible Landscape at its actual height. Floor Y is used only where there is no Landscape surface. Collider size is fitted to mesh bounds.");
                }
            }
        });
    }

    fn refresh_physics(&mut self) {
        // Keep solver checkpoints for replay, but never sample or display
        // physics while authoring at a paused or scrubbed frame.
        if !self.transport.playing {
            return;
        }
        let inputs = physics_inputs(&self.project, |_, a| self.meshes.get(a.asset));
        let time = self.transport.frame() as f32 / self.project.sequence.fps.max(1) as f32;
        let ground = (!inputs.is_empty()).then(|| self.project.physics_landscape()).flatten();
        let ground_key = ground.map(|(index, map, _)| {
            let revision = self.meshes.get(self.project.actors[index].asset).map_or(0, GpuMesh::revision);
            (map, revision)
        });
        let preview = &mut self.physics_preview;
        if preview.playback.inputs() != inputs || preview.ground_key != ground_key {
            preview.playback = crate::physics::Playback::new(inputs);
            preview.ground_key = ground_key;
        } else if preview.time == time {
            return;
        }
        preview.transforms = preview.playback.transforms(time, |x, z| {
            let (_, map, terrain) = ground?;
            map.height(terrain, x, z)
        });
        preview.time = time;
    }

    fn open_model_export(&mut self, asset: usize) {
        let Some(a) = self.project.assets.get(asset) else {
            return;
        };
        if a.mesh.vertices.is_empty() {
            return;
        }
        let stem = std::path::Path::new(&a.name)
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Model");
        self.model_export = Some(ModelExportDialog {
            asset,
            output: format!("{stem}-export.glb"),
            error: None,
        });
    }

    fn model_export_ui(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.model_export.take() else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        let res = egui::Modal::new(egui::Id::new("export_model")).show(ctx, |ui| {
            ui.heading("Export Model");
            ui.label("GLB keeps embedded materials. OBJ writes geometry, normals and UVs.");
            ui.small("Asset-local coordinates. Does not include animation or the scene.");
            ui.add(egui::TextEdit::singleline(&mut dialog.output).desired_width(380.));
            ui.small(format!("Relative to {}", self.project.root.display()));
            if let Some(error) = &dialog.error {
                ui.colored_label(ERROR, error);
            }
            ui.horizontal(|ui| {
                save = ui.button("Export").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if cancel || res.should_close() {
            return;
        }
        if save {
            let path = self.project.root.join(dialog.output.trim());
            match self
                .project
                .assets
                .get(dialog.asset)
                .ok_or_else(|| anyhow::anyhow!("The mesh is no longer available"))
                .and_then(|a| crate::model_export::write(&path, &a.mesh))
            {
                Ok(()) => {
                    self.status = (true, format!("Exported model to {}", path.display()));
                    return;
                }
                Err(error) => dialog.error = Some(format!("{error:#}")),
            }
        }
        self.model_export = Some(dialog);
    }

    fn remove_selected(&mut self) {
        self.remove_selected_as("Delete Actor");
    }

    fn remove_selected_as(&mut self, title: &'static str) {
        if self.selected_landscape_proxy().is_some() {
            self.status = (
                false,
                "Use Landscape > Manage > Delete to remove a terrain block.".into(),
            );
            return;
        }
        let before = self.history_snapshot();
        self.chrome.clear_group_selection();
        if let Some(i) = self.selected_actor.take() {
            let removed = self.project.actors.remove(i);
            self.remap_details_lock_after_removal(i);
            self.focus_pick_camera = None;
            self.pilot_camera = self.pilot_camera.and_then(|p| {
                if p == i {
                    None
                } else {
                    Some(p - usize::from(p > i))
                }
            });
            self.project.sequence.actor_removed(i);
            self.project.blueprint.actor_removed(i);
            self.project.widget_blueprint.actor_removed(i);
            self.widget_ui.reset_after_history();
            for actor in &mut self.project.actors {
                actor.remap_look_at_after_removal(i);
            }
            self.pose_draft = None;
            self.dirty = true;
            self.status = (true, format!("Removed {} from the scene", removed.name));
            self.record_edit(title, before);
        }
    }

    fn toggle_drawer(&mut self) {
        self.drawer_open = !self.drawer_open;
    }

    fn content(&mut self, ctx: &egui::Context) {
        let dock = self.settings.browser_dock;
        if dock == 4 || dock == 5 {
            use workspace::DockPanel;
            let slot = if dock == 4 { DockPanel::BrowserLeft } else { DockPanel::BrowserRight };
            let panel = if dock == 4 { egui::SidePanel::left(slot.key()) }
                else { egui::SidePanel::right(slot.key()) };
            let max_width = (ctx.available_rect().width() * 0.48).clamp(260., 620.);
            let width = self.dock_size(slot, 405., 260., max_width);
            let response = panel.resizable(false).exact_width(width)
                .frame(surface(PANEL, 5))
                .show(ctx, |ui| self.docked_content_ui(&mut workspace::dock_body(ui), true)).response;
            self.dock_grip(slot, &response, 260., max_width);
        } else {
            use workspace::DockPanel;
            let slot = if dock == 1 { DockPanel::BrowserTop } else { DockPanel::BrowserBottom };
            let panel = if dock == 1 { egui::TopBottomPanel::top(slot.key()) }
                else { egui::TopBottomPanel::bottom(slot.key()) };
            let max_height = (ctx.available_rect().height() * 0.45).clamp(155., 480.);
            let height = self.dock_size(slot, 221., 155., max_height);
            let response = panel.resizable(false).exact_height(height)
                .frame(surface(PANEL, 5))
                .show(ctx, |ui| self.docked_content_ui(&mut workspace::dock_body(ui), false)).response;
            self.dock_grip(slot, &response, 155., max_height);
        }
    }

    fn docked_content_ui(&mut self, ui: &mut egui::Ui, narrow: bool) {
        let grab = ui.horizontal(|ui| {
            let width = (ui.available_width() - 36.).max(40.);
            let grab = ui.add_sized([width, 25.], egui::Label::new(RichText::new("Content Browser").strong())
                .halign(egui::Align::LEFT).sense(Sense::click_and_drag()))
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag this header to float. Drop near any screen edge to dock.");
            if ui.small_button("×").on_hover_text("Close Content Browser").clicked() {
                self.show_content = false;
            }
            grab
        }).inner;
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new("test-browser-dock-grab"), grab.rect);
            d.insert_temp(egui::Id::new("test-browser-dock-area"), ui.max_rect());
        });
        if grab.drag_started() {
            self.chrome.browser_float = Some(
                grab.interact_pointer_pos().unwrap_or(grab.rect.min) - egui::vec2(60., 9.),
            );
            self.chrome.browser_dragging = true;
            self.set_browser_dock(3);
        }
        self.content_ui(ui, false, narrow);
    }

    fn browser_dock_target(screen: Rect, point: Pos2) -> Option<(u8, Rect)> {
        if !screen.contains(point) {
            return None;
        }
        let top = screen.top();
        let bottom = screen.bottom();
        let left = screen.left();
        let right = screen.right();
        let side = (screen.width() * 0.28).clamp(230., 405.).min(screen.width() * 0.5);
        let zone = |x, y, w, h| Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
        if point.y < top + 88. {
            Some((1, zone(left + 4., top + 72., (screen.width() - 8.).max(1.), 8.)))
        } else if point.y > bottom - 60. {
            Some((0, zone(left + 4., bottom - 42., (screen.width() - 8.).max(1.), 8.)))
        } else if point.x < left + 64. {
            Some((4, zone(left + 4., top + 92., side, (screen.height() - 155.).max(1.))))
        } else if point.x > right - 64. {
            Some((5, zone(right - side - 4., top + 92., side, (screen.height() - 155.).max(1.))))
        } else {
            None
        }
    }

    fn set_browser_dock(&mut self, dock: u8) {
        self.settings.browser_dock = dock;
        self.persist_layout_settings();
    }

    fn floating_content_browser(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let width = (screen.width() * 0.56)
            .clamp(390., 880.)
            .min(screen.width());
        let height = (screen.height() * 0.47)
            .clamp(220., 480.)
            .min(screen.height());
        let mut pos = self
            .chrome
            .browser_float
            .unwrap_or(screen.center() - egui::vec2(width, height) * 0.5);
        if self.chrome.browser_dragging {
            let (down, at, delta) = ctx.input(|i| {
                (
                    i.pointer.primary_down(),
                    i.pointer.interact_pos(),
                    i.pointer.delta(),
                )
            });
            if down {
                pos += delta;
            } else {
                self.chrome.browser_dragging = false;
                if let Some((dock, _)) = at.and_then(|at| Self::browser_dock_target(screen, at)) {
                    self.set_browser_dock(dock);
                    ctx.request_repaint();
                    return;
                }
            }
        }
        pos.x = pos
            .x
            .clamp(screen.left(), (screen.right() - width).max(screen.left()));
        pos.y = pos
            .y
            .clamp(screen.top(), (screen.bottom() - height).max(screen.top()));
        self.chrome.browser_float = Some(pos);
        egui::Area::new(egui::Id::new("floating-content-browser"))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .movable(false)
            .show(ctx, |ui| {
                surface(PANEL, 6).show(ui, |ui| {
                    ui.set_min_size(egui::vec2((width - 12.).max(1.), (height - 12.).max(1.)));
                    ui.set_max_size(ui.min_size());
                    ui.horizontal(|ui| {
                        let grab = ui
                            .add(
                                egui::Label::new(RichText::new("Content Browser").strong())
                                    .sense(Sense::drag()),
                            )
                            .on_hover_cursor(egui::CursorIcon::Grab);
                        self.chrome.browser_dragging |= grab.drag_started();
                        if ui.small_button("Dock Top").clicked() {
                            self.set_browser_dock(1);
                        }
                        if ui.small_button("Dock Bottom").clicked() {
                            self.set_browser_dock(0);
                        }
                        if ui.small_button("Dock Left").clicked() {
                            self.set_browser_dock(4);
                        }
                        if ui.small_button("Dock Right").clicked() {
                            self.set_browser_dock(5);
                        }
                    });
                    ui.separator();
                    self.content_ui(ui, false, false);
                });
            });
        if self.chrome.browser_dragging {
            if let Some(at) = ctx.input(|i| i.pointer.interact_pos()) {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("dock-preview"),
                ));
                if let Some((_, preview)) = Self::browser_dock_target(screen, at) {
                    painter.rect_filled(preview, 3., C::from_rgba_unmultiplied(0, 112, 220, 99));
                    painter.rect_stroke(preview, 3., Stroke::new(1_f32, C::from_rgb(0, 135, 255)), egui::StrokeKind::Inside);
                }
            }
        }
    }

    fn drawer_rect(ctx: &egui::Context, edge: f32) -> Rect {
        let screen = ctx.screen_rect();
        let height = (screen.height() * 0.33).clamp(168., 315.);
        let width = (screen.width() - 18.).max(1.);
        Rect::from_min_size(
            egui::pos2(screen.left() + 9., edge - height),
            Vec2::new(width, height),
        )
    }

    fn content_drawer(&mut self, ctx: &egui::Context, edge: f32) {
        let bounds = Self::drawer_rect(ctx, edge);
        let (width, height) = (bounds.width(), bounds.height());
        // A docked browser keeps its folder and filters while the drawer browses elsewhere.
        let separate = self.show_content;
        if separate {
            self.swap_drawer_view();
        }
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
                    self.content_ui(ui, true, false);
                });
            });
        if separate {
            self.swap_drawer_view();
        }
        // The toggle handles release; dismissing on its press would reopen the drawer.
        let toolbar_toggle = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("toolbar-drawer-hit")));
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| p.y < edge && !area.response.rect.contains(p) && !toolbar_toggle.is_some_and(|r| r.contains(p)))
        });
        if outside {
            self.drawer_open = false;
            ctx.request_repaint();
        }
    }

    fn swap_drawer_view(&mut self) {
        std::mem::swap(&mut self.assets_search, &mut self.drawer_view.0);
        std::mem::swap(&mut self.content_kind, &mut self.drawer_view.1);
        std::mem::swap(&mut self.content_path, &mut self.drawer_view.2);
    }

    fn navigate_content(&mut self, path: ContentPath) {
        self.content_path = path;
        self.content_kind = ContentKind::All;
        self.assets_search.clear();
    }

    fn content_ui(&mut self, ui: &mut egui::Ui, drawer: bool, narrow: bool) {
        let folders = model_folders(&self.project);
        let has_landscape = self
            .project
            .assets
            .iter()
            .any(|a| a.builtin == Some(crate::project::Builtin::Landscape));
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
                        let blueprints = ui.small_button("Scene Blueprints")
                            .on_hover_text("Open this level's animation graph");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-content-blueprints"), blueprints.rect));
                        if blueprints.clicked() {
                            self.open_blueprints();
                            if drawer { self.drawer_open = false; }
                        }
                        let widget = ui.small_button("Widget Blueprints")
                            .on_hover_text("Design an interactive canvas and connect widget events");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-content-widgets"), widget.rect));
                        if widget.clicked() {
                            self.widget_ui.open = true;
                            if drawer { self.drawer_open = false; }
                        }
                        ui.separator();
                        ui.add(egui::Label::new(self.project.name()).truncate());
                        ui.horizontal(|ui| {
                            glyph(ui, Icon::Folder, 14., C::from_rgb(200, 169, 110));
                            ui.label("All");
                        });

                        egui::ScrollArea::vertical().id_salt("content_folder_tree")
                            .max_height((full.y - 75.).max(40.)).show(ui, |ui| {
                            if ui.selectable_label(self.content_path == ContentPath::Root, "Content").clicked() {
                                self.navigate_content(ContentPath::Root);
                            }
                            ui.indent("content_folders", |ui| {
                                if has_landscape && ui.selectable_label(self.content_path == ContentPath::Landscape, "Landscapes").clicked() {
                                    self.navigate_content(ContentPath::Landscape);
                                }
                                for (index, name) in &folders {
                                    let index = *index;
                                    let selected = matches!(self.content_path, ContentPath::Model(i, _) if i == index);
                                    if ui.selectable_label(selected, truncate(name, 18)).on_hover_text(name).clicked() {
                                        self.navigate_content(ContentPath::Model(index, ContentKind::All));
                                    }
                                    if selected {
                                        let kinds = model_subfolders(&self.project.assets[index]).collect::<Vec<_>>();
                                        ui.indent(("content_kind", index), |ui| {
                                            for kind in kinds {
                                                let path = ContentPath::Model(index, kind);
                                                if ui.selectable_label(self.content_path == path, kind.folder()).clicked() {
                                                    self.navigate_content(path);
                                                }
                                            }
                                        });
                                    }
                                }
                            });
                            self.content_browser_collections_sidebar(ui);
                        });
                    });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                if narrow {
                    ui.set_max_width((full.x - left - 13.).max(110.));
                }
                ui.horizontal_wrapped(|ui| {
                    if tool(ui, Icon::Import, "Import", true).clicked() {
                        self.open_import(false);
                    }
                    let placeable = self.selected_asset.and_then(|i| self.project.assets.get(i))
                        .is_some_and(|asset| !asset.animation_only());
                    let add = tool(ui, Icon::Add, "Add to Scene", placeable);
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("test-add-to-scene"), add.rect));
                    if add.clicked() {
                        self.place_selected();
                    }
                    if tool(ui, Icon::Save, "Save All", true).clicked() {
                        self.save();
                    }
                    ui.menu_button("Tools", |ui| {
                        if ui.button("Reference Viewer...").clicked() {
                            self.open_asset_tools(asset_tools::AssetToolTab::ReferenceViewer, self.selected_asset);
                            ui.close_menu();
                        }
                        if ui.button("Size Map...").clicked() {
                            self.open_asset_tools(asset_tools::AssetToolTab::SizeMap, self.selected_asset);
                            ui.close_menu();
                        }
                        if ui.button("Audit & Redirectors...").clicked() {
                            self.open_asset_tools(asset_tools::AssetToolTab::AuditRedirectors, self.selected_asset);
                            ui.close_menu();
                        }
                        if ui.button("Collections & Smart Filters...").clicked() {
                            self.open_asset_tools(asset_tools::AssetToolTab::Collections, self.selected_asset);
                            ui.close_menu();
                        }
                        if ui.button("Auto-Reimport Watcher...").clicked() {
                            self.open_asset_tools(asset_tools::AssetToolTab::WatchReimport, self.selected_asset);
                            ui.close_menu();
                        }
                    });
                    ui.separator();

                    ui.weak("All >");
                    if ui.small_button("Content").clicked() { self.navigate_content(ContentPath::Root); }
                    match self.content_path {
                        ContentPath::Root => {},
                        ContentPath::Landscape => { ui.label("> Landscapes"); },
                        ContentPath::Model(index, kind) => {
                            if let Some((_, name)) = folders.iter().find(|(i, _)| *i == index) {
                                if ui.small_button(format!("> {}", truncate(name, 23))).on_hover_text(name).clicked() {
                                    self.navigate_content(ContentPath::Model(index, ContentKind::All));
                                }
                                if kind != ContentKind::All { ui.label(format!("> {}", kind.folder())); }
                            }
                        }
                    }
                    if !narrow { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !drawer {
                            let close = ui.small_button("×").on_hover_text("Close Content Browser");
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new("test-close-browser"), close.rect)
                            });
                            if close.clicked() {
                                self.show_content = false;
                                ui.ctx().request_repaint();
                            }
                        } else if !self.show_content {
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
                        }
                    }); }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.assets_search)
                        .hint_text("Search Assets")
                        .desired_width((ui.available_width() * 0.68).clamp(130., 780.)),
                );
                ui.horizontal_wrapped(|ui| {
                    for (kind, label) in [
                        (ContentKind::All, "All"),
                        (ContentKind::Meshes, "Meshes"),
                        (ContentKind::Materials, "Materials"),
                        (ContentKind::Textures, "Textures"),
                    ] {

                        if ui.selectable_label(self.content_kind == kind, label).clicked() {
                            if let ContentPath::Model(index, _) = self.content_path {
                                self.content_path = ContentPath::Model(index, kind);
                            }
                            self.content_kind = kind;
                        }
                    }
                });
                ui.separator();
                self.asset_grid(ui, &folders, has_landscape);
            });
        });
    }

    fn asset_grid(&mut self, ui: &mut egui::Ui, folders: &[(usize, String)], has_landscape: bool) {
        if self
            .project
            .assets
            .iter()
            .all(|a| a.builtin == Some(crate::project::Builtin::SceneProxy))
        {
            ui.vertical_centered(|ui| {
                ui.add_space(19.);
                ui.label(RichText::new("Drop a model here, or choose Import").size(16.));
                ui.small("Rigged glTF / GLB / VRM, BVH / VRMA motion, or static FBX / OBJ");
            });
            return;
        }
        let filter = self.assets_search.trim().to_lowercase();

        let path = self.content_path;
        let kind = match path {
            ContentPath::Model(_, kind) if kind != ContentKind::All => kind,
            _ => self.content_kind,
        };
        let mut open_folder = None;
        let mut inspect_mesh = None;
        let mut inspect_material = None;
        let mut any = false;
        egui::ScrollArea::vertical().show(ui, |ui| {

            ui.horizontal_wrapped(|ui| {
                if filter.is_empty() && kind == ContentKind::All {
                    let mut folder_tile = |path: ContentPath, title: &str| {
                        any = true;
                        let response = content_folder_tile(ui, title);
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-content-folder", title)), response.rect));
                        if response.clicked() { open_folder = Some(path); }
                    };
                    match path {
                        ContentPath::Model(index, ContentKind::All) => {
                            for group in model_subfolders(&self.project.assets[index]) {
                                folder_tile(ContentPath::Model(index, group), group.folder());
                            }
                            return;
                        }
                        ContentPath::Root => {
                            if has_landscape { folder_tile(ContentPath::Landscape, "Landscapes"); }
                            for (index, title) in folders {
                                folder_tile(ContentPath::Model(*index, ContentKind::All), title);
                            }
                        }
                        _ => {}
                    }
                }
                for i in 0..self.project.assets.len() {
                    let asset = &self.project.assets[i];
                    use crate::project::Builtin;
                    if !match path {
                        ContentPath::Model(index, _) => index == i,
                        ContentPath::Landscape => asset.builtin == Some(Builtin::Landscape),
                        ContentPath::Root if filter.is_empty() && kind == ContentKind::All => asset.builtin == Some(Builtin::Stage),
                        ContentPath::Root => asset.builtin != Some(Builtin::SceneProxy),
                    } || !self.asset_matches_browser_filters(i)
                    {
                        continue;
                    }
                    let owner_matches = asset.name.to_lowercase().contains(&filter);
                    if matches!(kind, ContentKind::All | ContentKind::Materials) {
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
                    if matches!(kind, ContentKind::All | ContentKind::Textures) {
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
                    if !matches!(kind, ContentKind::All | ContentKind::Meshes)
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
                        if asset.animation_only() { if asset.file.ends_with(".bvh") { "BVH Motion" } else { "VRM Animation" }.to_owned() } else { format!("{} triangles", asset.mesh.vertices.len() / 3) },
                        egui::FontId::proportional(11.),
                        DIM,
                    );
                    if !asset.animation_only() && asset.builtin != Some(crate::project::Builtin::Landscape) { res.dnd_set_drag_payload(MeshDrag(i)); }
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new(("test-asset-tile", i)), r));

                    let landscape = asset.builtin == Some(crate::project::Builtin::Landscape);
                    let is_builtin = asset.builtin.is_some();
                    let is_anim_only = asset.animation_only();
                    let asset_title = asset.name.clone();
                    let tip = if is_anim_only {
                        "Animation source only. Apply to a humanoid via the Sequencer Animation track."
                    } else if landscape {
                        "Select the scene landscape. Use Landscape mode to edit its surface."
                    } else if is_builtin {
                        "Drag into the viewport to place."
                    } else {
                        "Drag into the viewport to place, or double-click to open Static Mesh Editor."
                    };
                    let res = res.on_hover_text(format!("{asset_title}\n{tip}"));
                    res.context_menu(|ui| self.content_browser_asset_context_menu(ui, i));
                    if res.clicked() || res.double_clicked() {
                        if landscape {
                            self.selected_asset = None;
                            self.selected_actor = self.project.terrain_actor();
                        } else { self.selected_asset = Some(i); }
                    }
                    if res.double_clicked() && !is_builtin && !is_anim_only { inspect_mesh=Some(i); }
                }
            });
            if !any {
                ui.label(RichText::new("No matching assets").color(DIM));
            }
        });
        if let Some(path) = open_folder {
            self.navigate_content(path);
        }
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
        let (camera, config, _) = self.displayed_camera();
        (camera, config)
    }

    fn displayed_camera(&self) -> (OrbitCamera, ViewConfig, Option<crate::project::CameraSettings>) {
        let config = self.free_view_config();
        if let Some((camera, settings)) = self.active_camera_index()
            .and_then(|index| self.active_pilot_view(index)) {
            let view = settings.map_or_else(
                || ViewConfig { projection: Projection::Perspective, ..config },
                |s| s.view_config(config),
            );
            (camera, view, settings)
        } else {
            (self.camera, config, None)
        }
    }

    fn world_ray(&self, rect: Rect, position: Pos2) -> (Vec3, Vec3) {
        let (camera, config) = self.displayed_view();
        Self::screen_ray(camera, config, rect, position)
    }

    fn aim_atmosphere_sun(&mut self, ctx: &egui::Context) -> Option<&'static str> {
        use crate::project::SceneActor;
        let motion = ctx.input(|i| {
            (i.focused
                && i.modifiers.ctrl
                && !i.modifiers.shift
                && !i.modifiers.alt
                && i.key_down(egui::Key::L))
            .then(|| i.pointer.motion().unwrap_or_else(|| i.pointer.delta()))
        })?;
        if ctx.wants_keyboard_input() {
            return None;
        }
        let Some((index, actor)) = self.project.actors.iter_mut().enumerate().find(|(_, actor)| {
            actor.visible
                && matches!(actor.scene, Some(SceneActor::DirectionalLight(light)) if light.atmosphere_sun)
        }) else {
            return Some("Add a visible Directional Light with Atmosphere Sun Light enabled");
        };
        if self
            .project
            .sequence
            .tracks
            .get(&index)
            .is_some_and(|keys| !keys.is_empty())
        {
            return Some("Sun has Transform keys. Edit its rotation in Sequencer.");
        }
        if motion != egui::Vec2::ZERO && motion.is_finite() {
            let ray = actor.transform().transform_vector3(Vec3::Z).normalize();
            let azimuth = ray.x.atan2(ray.z) + motion.x.clamp(-200., 200.) * 0.006;
            let elevation = (ray.y.clamp(-1., 1.).asin() - motion.y.clamp(-200., 200.) * 0.006)
                .clamp(-89.9_f32.to_radians(), 89.9_f32.to_radians());
            let orientation =
                glam::Quat::from_rotation_y(azimuth) * glam::Quat::from_rotation_x(-elevation);
            let (x, y, z) = orientation.to_euler(glam::EulerRot::XYZ);
            actor.rotation = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
            self.dirty = true;
            ctx.request_repaint();
        }
        Some("Aim Sun  |  Move mouse to change azimuth and elevation")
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
        let captured = response.is_pointer_button_down_on();
        let (primary, secondary, just_pressed, alt, scroll, motion, flight, zoom, dt) =
            ctx.input(|i| {
                let axis = |positive: &[Key], negative: &[Key]| {
                    let held = |keys: &[Key]| keys.iter().any(|&key| i.key_down(key));
                    f32::from(held(positive)) - f32::from(held(negative))
                };
                let keys = i.focused && !i.modifiers.ctrl && !i.modifiers.command;
                (
                    i.focused && i.pointer.primary_down(),
                    i.focused && i.pointer.secondary_down(),
                    i.pointer.button_pressed(Button::Secondary),
                    i.modifiers.alt,
                    i.raw_scroll_delta.y,
                    i.pointer.motion().unwrap_or_else(|| i.pointer.delta()),
                    if keys {
                        [
                            axis(&[Key::D, Key::ArrowRight], &[Key::A, Key::ArrowLeft]),
                            axis(&[Key::E, Key::PageUp], &[Key::Q, Key::PageDown]),
                            axis(&[Key::W, Key::ArrowUp], &[Key::S, Key::ArrowDown]),
                            axis(&[Key::R], &[Key::F]),
                        ]
                    } else {
                        [0.; 4]
                    },
                    if keys { axis(&[Key::Z], &[Key::C]) } else { 0. },
                    i.stable_dt.clamp(0., 0.05),
                )
            });
        let perspective = !config.projection.is_orthographic();
        let fly = captured && secondary && !alt && perspective && !ctx.wants_keyboard_input();
        if !fly {
            self.clear_flight_fov();
        }
        if scroll != 0. && captured && !alt && (secondary || primary && !brush) {
            self.change_camera_speed_by_scroll(scroll);
        }
        let speed = self.camera_speed_multiplier(self.camera);
        let delta = response.drag_delta();
        if scroll != 0.
            && response.hovered()
            && !(captured && !alt && (secondary || primary && !brush))
        {
            if perspective && !alt {
                self.camera.fly([0., 0., 1., 0.], scroll * speed * 0.025);
            } else {
                self.camera.zoom(scroll * speed);
            }
        }
        if response.dragged_by(Button::Middle) || (fly && primary && !brush) {
            self.camera.pan_for(delta * speed, rect.height(), config);
        } else if fly {
            if !just_pressed {
                self.camera.look(motion * 0.5);
            }
        } else if response.dragged_by(Button::Secondary) && secondary {
            if perspective && alt {
                self.camera.zoom((delta.x - delta.y) * 2. * speed);
            } else if !perspective {
                self.camera.pan_for(delta * speed, rect.height(), config);
            }
        } else if !brush && primary && response.dragged_by(Button::Primary) {
            if perspective && alt {
                self.camera.orbit(delta);
            } else if perspective {
                self.camera.look(egui::vec2(delta.x * 0.5, 0.));
                self.camera.ground_dolly(-delta.y * 0.06 * speed);
            }
        }
        if fly && (flight != [0.; 4] || zoom != 0.) {
            self.camera.fly(flight, 6. * speed * dt);
            self.adjust_flight_fov(zoom * dt * 60.);
            ctx.request_repaint();
        }
    }

    fn navigate_pilot(
        &mut self,
        ctx: &egui::Context,
        _rect: Rect,
        response: &egui::Response,
        actor_index: usize,
    ) {
        use egui::{Key, PointerButton as Button};
        let Some(actor) = self.project.actors.get(actor_index) else {
            return;
        };
        if matches!(
            actor.scene,
            Some(crate::project::SceneActor::Camera(c) | crate::project::SceneActor::CineCamera(c))
            if c.crane.is_some() || c.look_at.is_some_and(|t| t.enabled)
        ) {
            return;
        }
        let Some((mut view, settings)) = self.active_pilot_view(actor_index) else {
            return;
        };
        let config = settings.map_or_else(
            || ViewConfig { projection: Projection::Perspective, ..self.free_view_config() },
            |s| s.view_config(self.free_view_config()),
        );
        let captured = response.is_pointer_button_down_on();
        let (secondary, just_pressed, alt, scroll, motion, flight, dt) = ctx.input(|i| {
            let axis = |positive: &[Key], negative: &[Key]| {
                let held = |keys: &[Key]| keys.iter().any(|&key| i.key_down(key));
                f32::from(held(positive)) - f32::from(held(negative))
            };
            let keys = i.focused && !i.modifiers.ctrl && !i.modifiers.command;
            (
                i.focused && i.pointer.secondary_down(),
                i.pointer.button_pressed(Button::Secondary),
                i.modifiers.alt,
                i.raw_scroll_delta.y,
                i.pointer.motion().unwrap_or_else(|| i.pointer.delta()),
                if keys {
                    [
                        axis(&[Key::D, Key::ArrowRight], &[Key::A, Key::ArrowLeft]),
                        axis(&[Key::E, Key::PageUp], &[Key::Q, Key::PageDown]),
                        axis(&[Key::W, Key::ArrowUp], &[Key::S, Key::ArrowDown]),
                        axis(&[Key::R], &[Key::F]),
                    ]
                } else {
                    [0.; 4]
                },
                i.stable_dt.clamp(0., 0.05),
            )
        });
        let fly = captured && secondary && !alt && !ctx.wants_keyboard_input();
        if scroll != 0. && captured && secondary && !alt {
            self.change_camera_speed_by_scroll(scroll);
        }
        let merge_id = egui::Id::new("pilot-fly-merge");
        if !fly {
            ctx.data_mut(|d| d.remove::<bool>(merge_id));
            return;
        }
        let speed = self.camera_speed_multiplier(view);
        let original = view;
        if !just_pressed && motion != Vec2::ZERO {
            view.look(motion * 0.5);
        }
        if flight != [0.; 4] {
            view.fly(flight, 6. * speed * dt);
        }
        if view == original {
            return;
        }
        let (pos, rot) = Self::camera_pose_from_view(view, config);
        let before = self.history_snapshot();
        if let Some(a) = self.project.actors.get_mut(actor_index) {
            a.position = pos;
            a.rotation = rot;
        }
        self.transport.playing = false;
        self.dirty = true;
        let merge = ctx.data(|d| d.get_temp::<bool>(merge_id) == Some(true));
        let recorded = self.record_pilot_edit(before, merge);
        ctx.data_mut(|d| d.insert_temp(merge_id, recorded));
        ctx.request_repaint();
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
                if !self.chrome.immersive && !self.game_view && !self.window_ui.hide_viewport_toolbar { self.viewport_tools(ui); }
                let size = ui.available_size();
                let (area, res) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let cells = workspace::viewport_cells(
                    area,
                    if self.chrome.immersive || self.game_view {
                        0
                    } else {
                        self.settings.viewport_layout
                    },
                );
                let rect = cells[0];
                let res = if cells.len() == 1 {
                    res
                } else {
                    ui.interact(
                        rect,
                        egui::Id::new("main-split-view"),
                        Sense::click_and_drag(),
                    )
                };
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
                let clean_view = self.game_view || self.chrome.immersive;
                let terrain_tool = !clean_view && !piloting && self.uses_terrain_brush();
                let foliage_tool = !clean_view && !piloting && self.modes.active == modes::EditorMode::Foliage;
                let paint_tool = terrain_tool || foliage_tool;
                let cinematic = clean_view || (self.cinematic_viewport() && !paint_tool);
                let modal_blocks_view = self.model_export.is_some()
                    || self.show_import
                    || self.mission_setup.is_some() || self.class_panel.is_some()
                    || self.media_plate_request.is_some()
                    || self.preferences.is_some()
                    || self.exit_prompt
                    || self.project_prompt.is_some();
                let sun_aim = if !paint_tool
                    && !piloting
                    && !cinematic
                    && !modal_blocks_view
                    && !drop_highlight
                    && !self.gizmo_active()
                    && res.contains_pointer()
                    && !ctx.input(|i| {
                        i.pointer.any_down()
                            || i.pointer
                                .hover_pos()
                                .is_some_and(|p| drawer_rect.is_some_and(|r| r.contains(p)))
                    }) {
                    self.aim_atmosphere_sun(ctx)
                } else {
                    None
                };
                if let Some(hint) = sun_aim {
                    // Draw after the viewport image via a fixed tooltip-layer painter.
                    ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new("sun-aim-indicator"),
                    ))
                    .text(
                        rect.left_top() + egui::vec2(12., 12.),
                        egui::Align2::LEFT_TOP,
                        hint,
                        egui::FontId::proportional(13.),
                        egui::Color32::from_rgb(255, 221, 125),
                    );
                }
                if !paint_tool && !piloting && !cinematic && sun_aim.is_none() && !self.component_pick_active() {
                    self.update_gizmo(ui, rect, &res, drawer_rect);
                    if !modal_blocks_view && !drop_highlight && res.clicked_by(egui::PointerButton::Middle) {
                        if let Some(point) = res.interact_pointer_pos().filter(|p| !drawer_rect.is_some_and(|r|r.contains(*p))) {
                            if ctx.input(|i| i.modifiers.alt) {
                                self.set_temp_pivot_at(rect, point);
                            } else {
                                self.measure_at(rect, point, ctx.input(|i|i.modifiers.shift));
                            }
                        }
                    }
                }
                let pointer = ctx
                    .input(|i| i.pointer.hover_pos())
                    .filter(|p| rect.contains(*p) && !drawer_rect.is_some_and(|r| r.contains(*p)));
                if self.focus_pick_camera.is_some()
                    && self.focus_pick_camera != self.active_camera_index()
                {
                    self.focus_pick_camera = None;
                }
                if let Some(camera) = self
                    .focus_pick_camera
                    .filter(|_| !modal_blocks_view && !drop_highlight)
                {
                    if res.contains_pointer() && pointer.is_some() {
                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                    }
                    if res.clicked_by(egui::PointerButton::Primary) {
                        if let Some(at) = pointer {
                            self.pick_cine_focus(camera, rect, at);
                        }
                    }
                }
                let terrain_pointer = if terrain_tool && !modal_blocks_view && !drop_highlight {
                    pointer
                } else {
                    None
                };
                let brush_point = self.update_terrain_brush(ctx, rect, &res, terrain_pointer);
                let component_handled = !modal_blocks_view
                    && !drop_highlight
                    && !piloting
                    && res.clicked_by(egui::PointerButton::Primary)
                    && pointer.is_some_and(|p| self.terrain_component_click(rect, p));
                if foliage_tool
                    && !modal_blocks_view
                    && !drop_highlight
                    && res.clicked_by(egui::PointerButton::Primary)
                {
                    if let Some(p) = pointer {
                        self.foliage_click(rect, p);
                    }
                }
                if !self.gizmo_active() && !piloting && sun_aim.is_none() {
                    if !modal_blocks_view && !drop_highlight {
                        self.navigate_viewport(ctx, rect, &res, paint_tool);
                    }
                    if !paint_tool
                        && !component_handled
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
                            if !(!cinematic && self.pick_modeling_component(rect, p))
                                && (cinematic || !self.select_scene_marker(rect, p))
                            {
                                self.pick_actor(rect, p);
                            }
                        }
                    }
                } else if piloting
                    && self.sequencer_camera_index().is_none()
                    && !self.gizmo_active()
                    && !modal_blocks_view
                    && !drop_highlight
                {
                    if let Some(pilot) = self.pilot_camera {
                        self.navigate_pilot(ctx, rect, &res, pilot);
                    }
                }
                if self.gizmo_active() || piloting || modal_blocks_view || drop_highlight {
                    self.clear_flight_fov();
                }
                let scale = ctx.pixels_per_point();
                let px = [
                    (rect.width() * scale).round().max(1.) as u32,
                    (rect.height() * scale).round().max(1.) as u32,
                ];
                self.chrome.performance.display_px = px;
                let performance = self.chrome.performance;
                self.gpu.material_quality = performance.material as u8;
                self.gpu.realtime = performance.realtime;
                self.gpu.temporal_aa = performance.temporal_aa;
                self.gpu.reprojected_taa=performance.reprojected_taa;
                self.gpu.msaa4 = performance.msaa4;
                self.gpu.occlusion_enabled = performance.occlusion_enabled;
                self.gpu.set_gpu_instancing(performance.gpu_instancing);
                self.gpu.set_gpu_indirect(performance.gpu_indirect);
                self.gpu.draw_distance = performance.draw_distance;
                if performance.realtime {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                        1. / f64::from(performance.preset.fps()),
                    ));
                }
                let px = performance.scaled(px);
                self.refresh_modeling_preview();
                self.prepare_asset_modes(self.modes.active == modes::EditorMode::Fracture);
                self.refresh_dents();
                let context_camera=self.active_camera_index();
                let context_frame=self.show_sequencer.then_some(self.transport.frame());
                let context_cut=if self.follow_camera_cuts {
                    self.project.sequence.camera_cuts().range(..=self.transport.frame()).next_back().map(|(&frame,_)|frame)
                }else{None};
                self.gpu.set_camera_taa_context(context_camera,context_cut,context_frame);
                let (mut view_camera, config, camera_settings) = self.displayed_camera();
                self.apply_live_shake_preview(ctx, &mut view_camera);
                let fallback_ev = self.viewport_exposure_ev();
                let animated_count = self.refresh_rig_poses(self.selected_actor);
                let effects: Vec<_> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(i, a)| {
                        self.widget_ui.actor_visible(*i, a.visible)
                            && (self.chrome.show.particles
                                || !matches!(
                                    a.scene,
                                    Some(crate::project::SceneActor::ParticleEmitter(_))
                                ))
                    })
                    .filter(|(_, actor)| actor.scene.is_some_and(|scene| {
                        !matches!(scene, crate::project::SceneActor::Volume(_))
                            || actor.spawn_visible(self.transport.frame())
                    }))
                    .map(|(i, a)| (i, a, self.widget_ui.actor_transform(i, self.actor_visual_transform(i, a))))
                    .collect();
                self.gpu.particle_time =
                    self.transport.frame() as f32 / self.project.sequence.fps.max(1) as f32;
                if performance.realtime && !self.show_sequencer && !piloting {
                    self.free_cloud_time += ctx.input(|i| i.stable_dt).clamp(0., 0.1);
                }
                self.gpu.cloud_time = if self.show_sequencer || piloting {
                    self.gpu.particle_time
                } else {
                    self.free_cloud_time
                };
                self.gpu.set_timeline_scene_effects(
                    effects.iter().copied(), &self.project.sequence, &self.project.blueprint, self.show_sequencer, self.weather_live_seconds,
                );
                if !self.chrome.show.particles { self.gpu.hide_precipitation(); }
                self.gpu.apply_editor_show_flags(
                    self.chrome.show.atmosphere,
                    self.chrome.show.cloud,
                    self.chrome.show.fog,
                    performance.fx_tier,
                    performance.shadow_tier,
                );
                let shadow = self.active_baked_shadow().filter(|_| performance.shadow_tier != 1);
                self.gpu.set_baked_shadow(shadow.clone());
                let room = self.active_room_lighting();
                self.gpu.set_room_lighting(room.clone());
                let environment = self.active_environment_probe();
                self.gpu.set_environment(environment.as_ref());
                let cine_settings = self.active_camera_index()
                    .filter(|&i| matches!(self.project.actors[i].scene, Some(crate::project::SceneActor::CineCamera(_))))
                    .and(camera_settings);
                self.gpu.sensor_aspect = cine_settings.and_then(|settings| settings.lens)
                    .and_then(crate::project::CineLens::gate_aspect);
                let inset = self
                    .selected_actor
                    .filter(|_| {
                        !piloting
                            && !cinematic
                            && !paint_tool
                            && !self.drawer_open
                            && !modal_blocks_view
                            && rect.width() > 380.
                            && rect.height() > 260.
                    })
                    .and_then(|index| {
                        let actor = self.project.actors.get(index)?;
                        if !matches!(actor.scene, Some(crate::project::SceneActor::CineCamera(_))) {
                            return None;
                        }
                        let (view, settings) = self.resolved_scene_camera_at(index)?;
                        Some((actor.name.clone(), (view, settings.fov_deg), settings))
                    });
                self.gpu.fov_deg = config.fov_deg;
                self.gpu.projection = config.projection;
                self.gpu.near_clip = config.near_clip;
                self.gpu.far_clip = config.far_clip;
                self.gpu.exposure_ev = camera_settings.and_then(|c| c.exposure_ev).unwrap_or(fallback_ev);
                let post_show = self.chrome.show.post;
                self.gpu.screen_ambient_occlusion = post_show.ambient_occlusion;
                let bloom_taps = performance.bloom_taps();
                let preview_dof = post_show.depth_of_field;
                self.gpu.display_grade = if bloom_taps > 0 {
                    let grade = crate::project::resolve_post_grade(
                        crate::viewport::DisplayGrade { bloom_taps, ..self.display_grade() },
                        camera_settings,
                        view_camera.ray_for(1., glam::Vec2::ZERO, config).0,
                        effects.iter().map(|&(_, actor, world)| (actor, world)),
                    );
                    post_show.apply(grade)
                } else {
                    crate::viewport::DisplayGrade { bypass_custom_lut: true, ..Default::default() }
                };
                self.gpu.display_grade.edge_aa = performance.edge_aa;
                self.gpu.display_grade.fxaa = performance.fxaa;
                self.gpu.finish_frame = self.transport.frame();
                self.gpu.focus_blur = cine_settings.filter(|_| preview_dof)
                    .and_then(crate::project::CameraSettings::focus_blur);
                self.gpu.show_grid = !piloting
                    && !cinematic
                    && self.settings.show_grid.unwrap_or(
                        !self.project.outdoor || config.projection != Projection::Perspective,
                    );
                self.gpu.grid_step = self.settings.translation_step;
                let meshes = &self.meshes;
                let variants = &self.asset_modes;
                let posed = &self.posed_meshes;
                let dents = &self.physics_preview.dents;
                let mode_tools = &self.modes;
                let hidden_pilot = (piloting && self.sequencer_camera_index().is_none())
                    .then_some(self.pilot_camera)
                    .flatten();
                let cam_eye = view_camera.eye();
                let instances: Vec<_> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(i, a)| {
                        let asset = &self.project.assets[a.asset];
                        Some(*i) != hidden_pilot
                            && self.widget_ui.actor_visible(*i, a.visible)
                            && self.actor_world_visible(*i, cam_eye)
                            && a.scene.is_none()
                            && if asset.builtin == Some(crate::project::Builtin::Landscape) {
                                self.chrome.show.landscape
                            } else if asset.mesh.rig.is_some() {
                                self.chrome.show.skeletal
                            } else {
                                self.chrome.show.static_meshes
                            }
                    })
                    .map(|(i, a)| {
                        let mut transform = self.widget_ui.actor_transform(i, self.actor_visual_transform(i, a));
                        let preview = mode_tools.preview_mesh_for(i);
                        if let Some((_, delta)) = preview {
                            transform = glam::Mat4::from_translation(delta) * transform;
                        }
                        Instance {
                            mesh: preview.map(|(mesh, _)| mesh)
                                .or_else(|| posed.get(&i).map(|posed| &posed.mesh))
                                .or_else(|| dents.get(i).filter(|_| self.gizmo_pose(i).is_none()))
                                .or_else(|| {
                                    variants.mesh_for(&self.project, self.selected_actor, i)
                                })
                                .unwrap_or(&meshes[a.asset]),
                            transform,
                            selected: !self.window_ui.hide_viewport_ui && !piloting
                                && !cinematic
                                && self.selected_actor == Some(i)
                                && self.selected_landscape_proxy().is_none(),
                        }
                    })
                    .collect();
                let image = self.gpu.draw(px, &view_camera, &instances);
                if self.gpu.needs_aa_samples() || self.gpu.needs_occlusion_poll() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                }
                let painter = ui.painter();
                painter.image(
                    image,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    C::WHITE,
                );
                if !self.window_ui.hide_viewport_ui && !self.window_ui.hide_viewport_toolbar && !cinematic {
                    painter.line_segment([rect.left_top() + Vec2::new(0., 0.5),
                        rect.right_top() + Vec2::new(0., 0.5)], Stroke::new(1_f32, BLUE));
                }
                if !self.window_ui.hide_viewport_ui && !cinematic && !piloting && self.chrome.show.stats {
                    let dt = ctx.input(|i| i.stable_dt).max(0.001);
                    let fps = 1. / dt;
                    let frame_ms = dt * 1000.0;
                    let [rw, rh] = self.gpu.drawable_extent();
                    let [dw, dh] = performance.display_px;
                    let work = self.gpu.work;
                    let label = if work.reused { "Cached frame" } else { "New frame" };
                    let bloom = if work.bloom_taps == 0 { "off".into() } else {
                        format!("{} glow band(s)", if work.bloom_taps < 8 { 1 } else if work.bloom_taps < 24 { 2 } else { 3 })
                    };
                    let tex = self.gpu.texture_memory();
                    let mib = |bytes| bytes as f64 / (1024. * 1024.);
                    let info = format!(
                        "FPS: {fps:.1} | Frame: {frame_ms:.2} ms | {label}\nRender {rw}x{rh} / Display {dw}x{dh}\nDraw calls: {} ({} indirect) | Triangles: {}{} | Bloom: {bloom}\nMaterial textures (estimate, not VRAM): {:.2} MiB | {} maps\nBase {:.2} + mips {:.2} MiB | Peak {:.2} | Uploaded {:.2} MiB",
                        work.mesh_draws, work.indirect_draws, if work.indirect_draws > 0 { "<= " } else { "" }, work.triangles, mib(tex.live.bytes()), tex.live.textures,
                        mib(tex.live.base_bytes), mib(tex.live.mip_bytes), mib(tex.peak_bytes), mib(tex.uploaded_bytes)
                    );
                    let pos = rect.min + egui::vec2(8., 8.);
                    let galley = painter.layout_no_wrap(info, egui::FontId::monospace(12.), C::WHITE);
                    painter.rect_filled(Rect::from_min_size(pos, galley.size()).expand(4.), 3., C::from_black_alpha(192));
                    painter.galley(pos, galley, C::WHITE);
                }
                if !self.window_ui.hide_viewport_ui && !cinematic && !piloting {
                    self.paint_scene_markers(ui, rect);
                    self.paint_new_landscape_preview(ui, rect);
                    self.paint_selected_landscape_component(ui, rect);
                    if self.chrome.show.landscape {
                        self.paint_landscape_proxy_outline(ui, rect);
                    }
                }
                if !clean_view && !self.window_ui.hide_viewport_ui && self.chrome.show.skeletal
                    && animated_count > self.posed_meshes.len()
                {
                    let live = self.posed_meshes.len();
                    let message = format!(
                        "Preview: {live}/{animated_count} rigs animated. Select a rig to preview it. Export evaluates all."
                    );
                    let overlay = painter.with_clip_rect(rect);
                    let color = C::from_rgb(255, 211, 132);
                    let text = overlay.layout(message, egui::FontId::proportional(13.), color,
                        (rect.width() - 24.).max(1.));
                    let pos = rect.center_bottom() - egui::vec2(text.size().x * 0.5, text.size().y + 12.);
                    overlay.rect_filled(Rect::from_min_size(pos, text.size()).expand(5.), 3., C::from_black_alpha(212));
                    overlay.galley(pos, text, color);
                }
                self.chrome.aux_views.truncate(cells.len() - 1);
                let mut promote = None;
                for (i, pane) in cells.iter().copied().skip(1).enumerate() {
                    if pane.width() < 25. || pane.height() < 25. {
                        continue;
                    }
                    let (projection, label) = [
                        (Projection::Top, "Top"),
                        (Projection::Front, "Front"),
                        (Projection::Right, "Right"),
                    ][i];
                    if self.chrome.aux_views.len() <= i {
                        self.chrome
                            .aux_views
                            .resize_with(i + 1, || Viewport::new(&self.gpu.render_state()));
                    }
                    let response =
                        ui.interact(pane, egui::Id::new(("aux-view", i)), Sense::click());
                    if response.double_clicked() {
                        promote = Some(projection);
                    }
                    let zoom = &mut self.chrome.aux_zoom[i];
                    if *zoom <= 0. {
                        *zoom = 1.;
                    }
                    if response.hovered() {
                        let scroll = ctx.input(|input| input.raw_scroll_delta.y);
                        *zoom = (*zoom * (-scroll * 0.003).exp()).clamp(0.05, 20.);
                    }
                    let view = &mut self.chrome.aux_views[i];
                    view.outdoor = self.project.outdoor;
                    view.projection = projection;
                    view.show_grid = self.settings.show_grid.unwrap_or(true);
                    view.realtime = false;
                    view.unlit = true;
                    let mut camera = self.camera;
                    camera.distance = (camera.distance * *zoom).clamp(0.25, 5000.);
                    let image = view.draw(
                        [
                            (pane.width() * scale * 0.75).round() as u32,
                            (pane.height() * scale * 0.75).round() as u32,
                        ],
                        &camera,
                        &instances,
                    );
                    painter.image(
                        image,
                        pane,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                        C::WHITE,
                    );
                    painter.rect_stroke(pane, 0., Stroke::new(1_f32, LINE), StrokeKind::Inside);
                    let caption =
                        Rect::from_min_size(pane.min + egui::vec2(6., 5.), egui::vec2(53., 18.));
                    painter.rect_filled(caption, 2., PANEL);
                    painter.text(
                        caption.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(12.),
                        TEXT,
                    );
                    response
                        .on_hover_text("Scroll to zoom. Double-click to edit in this projection.");
                }
                if let Some((name, (camera, fov), lens_settings)) = inset.filter(|_| !clean_view) {
                    let inset_view = lens_settings.view_config(config);
                    let mut inset_grade = if bloom_taps > 0 {
                        let grade = crate::project::resolve_post_grade(
                            crate::viewport::DisplayGrade { bloom_taps, ..self.display_grade() },
                            Some(lens_settings),
                            camera.ray_for(1., glam::Vec2::ZERO, inset_view).0,
                            effects.iter().map(|&(_, actor, world)| (actor, world)),
                        );
                        post_show.apply(grade)
                    } else {
                        crate::viewport::DisplayGrade { bypass_custom_lut: true, ..Default::default() }
                    };
                    inset_grade.edge_aa = performance.edge_aa;
                    inset_grade.fxaa = performance.fxaa;
                    let preview = self
                        .camera_inset
                        .get_or_insert_with(|| Viewport::new(&self.gpu.render_state()));
                    let lens = lens_settings.lens.unwrap_or_default();
                    preview.outdoor = self.project.outdoor;
                    preview.fov_deg = fov;
                    preview.projection = inset_view.projection;
                    preview.near_clip = inset_view.near_clip;
                    preview.far_clip = inset_view.far_clip;
                    preview.exposure_ev = lens_settings.exposure_ev.unwrap_or(fallback_ev);
                    preview.sync_color_lut(&self.gpu);
                    preview.display_grade = inset_grade;
                    preview.screen_ambient_occlusion = post_show.ambient_occlusion;
                    preview.finish_frame = self.gpu.finish_frame;
                    preview.temporal_aa = performance.temporal_aa;
                    preview.reprojected_taa=false;
                    preview.msaa4 = performance.msaa4;
                    preview.focus_blur = preview_dof.then(|| lens_settings.focus_blur()).flatten();
                    preview.sensor_aspect = lens_settings
                        .lens
                        .and_then(crate::project::CineLens::gate_aspect);
                    preview.show_grid = false;
                    preview.particle_time = self.gpu.particle_time;
                    preview.cloud_time = preview.particle_time;
                    preview.set_timeline_scene_effects(
                        effects.iter().copied(), &self.project.sequence, &self.project.blueprint, self.show_sequencer, self.weather_live_seconds,
                    );
                    if !self.chrome.show.particles { preview.hide_precipitation(); }
                    preview.apply_shadow_tier(performance.shadow_tier);
                    preview.set_baked_shadow(shadow);
                    preview.set_room_lighting(room);
                    preview.set_environment(environment.as_ref());
                    let clean: Vec<_> = instances
                        .iter()
                        .map(|i| Instance {
                            mesh: i.mesh,
                            transform: i.transform,
                            selected: false,
                        })
                        .collect();
                    let width = (rect.width() * 0.28).clamp(180., 330.);
                    let height = (width / lens.aspect()).min(rect.height() * 0.38);
                    let bottom = rect.right_bottom() - Vec2::splat(12.);
                    let frame_rect =
                        Rect::from_min_max(bottom - Vec2::new(width, height + 41.), bottom);
                    let picture = Rect::from_min_max(
                        frame_rect.min + Vec2::new(1., 21.),
                        frame_rect.max - Vec2::new(1., 21.),
                    );
                    let scale = ctx.pixels_per_point().min(2.);
                    let image = preview.draw(
                        [
                            (picture.width() * scale).round().max(1.) as u32,
                            (picture.height() * scale).round().max(1.) as u32,
                        ],
                        &camera,
                        &clean,
                    );
                    painter.rect_filled(frame_rect, 2., PANEL);
                    painter.rect_stroke(
                        frame_rect,
                        2.,
                        Stroke::new(1_f32, LINE),
                        StrokeKind::Inside,
                    );
                    painter.image(
                        image,
                        picture,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                        C::WHITE,
                    );
                    painter.text(
                        frame_rect.center_top() + Vec2::new(0., 10.),
                        egui::Align2::CENTER_CENTER,
                        name,
                        egui::FontId::proportional(12.),
                        TEXT,
                    );
                    painter.text(
                        frame_rect.center_bottom() - Vec2::new(0., 10.),
                        egui::Align2::CENTER_CENTER,
                        format!(
                            "{:.1} mm   f/{:.1}   {:.2}:1{}",
                            lens.focal_length(fov),
                            lens_settings.aperture,
                            lens.aspect(),
                            preview.focus_blur.map_or_else(String::new, |focus|
                                format!("   DoF {:.1} px ∞", focus.normalized_radius * picture.height() * scale))
                        ),
                        egui::FontId::proportional(11.),
                        DIM,
                    );
                }
                if instances.is_empty() && !self.project.outdoor && !cinematic {
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Import a model and add it to the scene",
                        egui::FontId::proportional(16.),
                        DIM,
                    );
                }
                if let Some(projection) = promote {
                    self.set_projection(projection);
                }
                if drop_highlight {
                    painter.rect_stroke(rect, 0., Stroke::new(2_f32, BLUE), StrokeKind::Inside);
                }
                if !self.window_ui.hide_viewport_ui && !cinematic && !piloting {
                    let origin = rect.left_bottom() + egui::vec2(33., -34.);
                    let axes_projection = view_camera
                        .matrix_for(rect.width().max(1.) / rect.height().max(1.), config);
                    let horizontal = axes_projection.row(0).truncate().normalize_or_zero();
                    let vertical = axes_projection.row(1).truncate().normalize_or_zero();
                    for (axis, c, label) in [
                        (Vec3::X, C::LIGHT_RED, "X"),
                        (Vec3::Y, C::LIGHT_BLUE, "Z"),
                        (Vec3::Z, C::LIGHT_GREEN, "Y"),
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
                    if !paint_tool {
                        if self.component_pick_active() {
                            self.paint_modeling_component(ui, rect);
                        } else {
                            self.motion_overlay(ui, rect);
                            self.paint_socket(ui, rect);
                            self.paint_measurement(ui, rect);
                            self.paint_gizmo(ui, rect);
                            self.paint_ik_gizmo(ui, rect);
                            self.paint_fk_gizmo(ui, rect);
                        }
                    }
                }
                if piloting && !clean_view && !self.window_ui.hide_viewport_ui
                    && !modal_blocks_view && self.focus_pick_camera.is_none()
                {
                    self.camera_exit_overlay(ui, rect);
                }
                if let Some((actor, hit)) = brush_point {
                    self.paint_terrain_cursor(ui, rect, actor, hit);
                }
                if !modal_blocks_view && !self.drawer_open && !cinematic && !piloting
                    && !self.window_ui.hide_viewport_ui && !self.chrome.immersive
                {
                    self.modeling_preview_footer(ui, rect);
                }
            });
    }

    pub(crate) fn draw(&mut self, ctx: &egui::Context) {
        if self.class_panel.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = (false, "Apply or cancel class edits before exiting.".into());
        } else if self.mission_setup.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.notify_mission_close();
        } else if self.has_unsaved_changes() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.exit_prompt = true;
        }
        if self.play_test.is_some() {
            if !self.exit_prompt {
                self.draw_play_test(ctx);
                return;
            }
            self.stop_play_test(ctx);
        }
        self.release_animation_preview();
        self.tick_weather(ctx);
        self.tick_environment_probe(ctx);
        let drawer_shortcuts = self.preferences.is_none()
            && !self.project_settings.open
            && !self.blueprint_ui.is_open()
            && !self.widget_ui.open
            && !self.movie.is_open()
            && !self.show_import
            && !self.exit_prompt
            && self.project_prompt.is_none()
            && self.model_export.is_none()
            && self.media_plate_request.is_none()
            && self.mission_setup.is_none() && self.class_panel.is_none()
            && !self.file_ui.modal_open();
        if drawer_shortcuts
            && self.drawer_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.drawer_open = false;
        }
        // Floating preview controls must not delete or move actors in the level behind them.
        let over_dedicated_editor = self.model_export.is_some()
            || ctx
                .input(|i| i.pointer.hover_pos())
                .and_then(|p| ctx.layer_id_at(p))
                .is_some_and(|layer| {
                    [
                        egui::Id::new("dedicated_asset_editor"),
                        egui::Id::new("animation_workspace"),
                    ]
                    .contains(&layer.id)
                });
        if drawer_shortcuts && !over_dedicated_editor {
            self.viewport_insert_key_shortcut(ctx);
        }
        if !self.exit_prompt && self.project_prompt.is_none() && !self.movie.is_open()
            && !self.file_ui.modal_open() && self.mission_setup.is_none() && self.class_panel.is_none()
        {
            if self.project_settings.open
                && !ctx.wants_keyboard_input()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.project_settings.open = false;
            }
            if !ctx.wants_keyboard_input()
                && !over_dedicated_editor
                && !self.project_settings.open
                && !self.blueprint_ui.is_open()
                && !self.widget_ui.open
                && !self.show_import
                && self.preferences.is_none()
            {
                if !self.gizmo_active() {
                    self.mode_shortcuts(ctx);
                    self.modeling_preview_shortcuts(ctx);
                }
                if self.focus_pick_camera.is_some()
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    self.focus_pick_camera = None;
                    self.status = (true, "Focus picker cancelled".into());
                }
                if (self.follow_camera_cuts || self.pilot_camera.is_some()
                    || self.game_view || self.chrome.immersive)
                    && !self.gizmo_active() && !self.command_ui.shortcuts_open
                    && !ctx.memory(|m| m.any_popup_open())
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    if self.follow_camera_cuts || self.pilot_camera.is_some() {
                        self.return_to_free_view();
                    } else {
                        // Clean views hide the toolbar. Always provide a path back.
                        self.game_view = false;
                        self.chrome.immersive = false;
                    }
                }
                self.camera_menu_shortcuts(ctx);
                self.view_mode_shortcuts(ctx);
                self.terrain_shortcuts(ctx);
                if !ctx.input(|i| i.pointer.secondary_down()) {
                    self.transform_shortcuts(ctx);
                }
                if !self.gizmo_active() && drawer_shortcuts {
                    self.command_shortcuts(ctx);
                }
            } else if (self.blueprint_ui.is_open() || self.widget_ui.open)
                && !ctx.wants_keyboard_input()
                && !ctx.input(|i| i.pointer.primary_down())
                && !over_dedicated_editor
                && !self.project_settings.open
                && !self.show_import
                && self.preferences.is_none()
            {
                self.command_shortcuts(ctx);
            }
        }
        let status = if self.chrome.immersive {
            ctx.screen_rect()
        } else {
            self.toolbar(ctx);
            self.status_bar(ctx)
        };
        if self.play_test.is_some() && !self.exit_prompt {
            self.draw_play_test(ctx);
            return;
        }
        if !self.chrome.immersive && !self.chrome.hide_sidebar
            && (!self.window_ui.hide_outliner || !self.window_ui.hide_details) {
            self.sidebars(ctx);
        }
        if self.pending_details_key && !ctx.input(|i| i.pointer.primary_down()) {
            self.pending_details_key = false;
            if let Some((actor, frame, pose)) = self.pose_draft {
                if self.auto_key_active()
                    && (self.selected_actor == Some(actor)
                        || self.details_locked_actor() == Some(actor))
                    && self.transport.frame() == frame
                {
                    self.write_transform_key(actor, pose);
                }
            }
        }
        if !self.chrome.immersive {
            self.draw_modes(ctx);
            self.draw_place_actors(ctx);
            if self.show_content && self.settings.browser_dock != 3 {
                self.content(ctx);
            }
        }
        if self.show_sequencer && !self.chrome.immersive {
            if self.transport.playing
                && !self.exit_prompt
                && !self.show_import
                && self.preferences.is_none()
            {
                let time_scale = if self.console_vars.time_scale > 0. {
                    self.console_vars.time_scale
                } else {
                    1.
                };
                self.transport
                    .tick(ctx.input(|i| i.stable_dt) * time_scale, self.project.sequence.fps);
                self.tick_sequence_events();
                self.tick_take_recorder();
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                    1. / f64::from(self.project.sequence.fps),
                ));
            }
            self.sequencer(ctx);
            self.shot_edit_window(ctx);
        }
        self.tick_paused_blink(ctx);
        self.sync_dialogue_preview();
        self.poll_lip_sync(ctx);
        self.refresh_physics();
        self.viewport(
            ctx,
            self.drawer_open
                .then(|| Self::drawer_rect(ctx, status.top())),
        );
        if self.drawer_open && !self.chrome.immersive {
            self.content_drawer(ctx, status.top());
        }
        if self.show_content && !self.chrome.immersive && self.settings.browser_dock == 3 {
            self.floating_content_browser(ctx);
        }
        if self.show_import {
            self.import_dialog(ctx);
        }
        if !self.exit_prompt && self.project_prompt.is_none() {
            self.show_camera_preferences(ctx);
            self.media_plate_prompt(ctx);
            self.environment_mixer_window(ctx);
        }
        if self.preferences.is_some() && !self.exit_prompt {
            self.preferences_dialog(ctx);
        }
        if self.preferences.is_none()
            && !self.exit_prompt
            && self.project_prompt.is_none()
            && !self.show_import
        {
            self.project_settings_window(ctx);
        }
        if self.exit_prompt {
            self.close_dialog(ctx);
        } else if let Some(page) = self.project_prompt {
            self.project_dialog(ctx, page);
        }
        self.draw_asset_editors(ctx);
        self.post_effects_window(ctx);
        self.property_matrix_window(ctx);
        self.poll_asset_watcher();
        self.asset_tools_window(ctx);
        self.draw_phase2_world_panels(ctx);
        self.draw_large_world_windows(ctx);
        self.draw_cinematics_windows(ctx);
        self.vrm_pose_panel(ctx);
        self.movie_export_ui(ctx);
        self.model_export_ui(ctx);
        self.blueprint_window(ctx);
        self.widget_blueprint_window(ctx);
        self.command_windows(ctx);
        if !self.exit_prompt && self.project_prompt.is_none() {
            self.file_window(ctx);
            self.draw_workspace_windows(ctx);
            if !self.file_ui.modal_open() { self.draw_mission_setup(ctx); }
        }
        self.class_window(ctx);
        self.tick_autosave(ctx, std::time::Instant::now());
    }

    fn leave_for(&mut self, page: Page) {
        if self.has_unsaved_changes() {
            self.project_prompt = Some(page);
            self.transport.playing = false;
        } else {
            self.project_request = Some(page);
        }
    }

    pub(crate) fn finish_project_switch(&mut self, recovery_source: Option<(&std::path::Path, &crate::project::Level)>) {
        self.dialogue_preview.stop();
        let preserve = recovery_source.is_some_and(|(root, level)| self.project.root == root && &self.project.level == level);
        if !preserve { self.finish_autosave(false); }
    }

    pub(crate) fn project_request(&mut self) -> Option<Page> {
        self.project_request.take()
    }

    fn material_save_notice(&self, ui: &mut egui::Ui) {
        if self.asset_editors.dirty_draft() {
            ui.label("Saving includes the unapplied material draft.");
        }
    }

    fn project_dialog(&mut self, ctx: &egui::Context, page: Page) {
        let res = egui::Modal::new(egui::Id::new("switch_project")).show(ctx, |ui| {
            ui.heading("Save changes before leaving this project?");
            self.material_save_notice(ui);
            if !self.status.0 {
                ui.colored_label(ERROR, &self.status.1);
            }
            ui.horizontal(|ui| {
                let save = ui.button("Save and Continue").clicked() && self.save();
                let discard = ui.button("Discard and Continue").clicked();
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
            ui.label("Enter a local path or drop a glTF, GLB, FBX, VRM, VRMA, BVH, or OBJ into the editor.");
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
            self.material_save_notice(ui);
            if !self.status.0 {
                ui.colored_label(ERROR, &self.status.1);
            }
            ui.horizontal(|ui| {
                if ui.button("Save and Close").clicked() && self.save() {
                    close = true;
                }
                if ui.button("Discard").clicked() {
                    self.finish_autosave(false);
                    self.asset_editors.request_close(true);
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

fn reset_vector_header(ui: &mut egui::Ui, label: &str, value: &mut Vec3, default: Vec3) -> bool {
    ui.horizontal(|ui| {
        details_panel::active_detail_star(ui, label);
        ui.small(label);
        placement::reset_value(ui, label, value, default)
    }).inner
}

fn gizmo_xyz(
    ui: &mut egui::Ui,
    value: &mut Vec3,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
    step: Option<f32>,
) -> bool {
    let mut display = Vec3::new(value.x, value.z, value.y);
    if xyz(ui, &mut display, range, speed, step) {
        *value = Vec3::new(display.x, display.z, display.y);
        true
    } else {
        false
    }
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
