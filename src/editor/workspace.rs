//! Main editor chrome. Controls operate on real scene / sequence state; no PIE or plugin placeholders.
use super::*;

const STRIP: C = C::from_rgb(21, 21, 21);
const TAB: C = C::from_rgb(37, 37, 37);
const COLUMN: C = C::from_rgb(46, 46, 46);
const ACCENT: C = C::from_rgb(38, 175, 233);
const OUTLINER_ROW: f32 = 21.;
const OUTLINER_HEADER: f32 = 24.;
const OUTLINER_SEARCH: f32 = 30.;
const OUTLINER_COLUMNS: f32 = 23.;
const OUTLINER_COUNT: f32 = 24.;
const OUTLINER_CHROME: f32 = OUTLINER_HEADER + OUTLINER_SEARCH + OUTLINER_COLUMNS + OUTLINER_COUNT;

fn parse_view_mode(input: &str) -> Option<crate::viewport::ViewMode> {
    use crate::viewport::ViewMode as V;
    let mut tokens = input.split_whitespace();
    if !tokens.next()?.eq_ignore_ascii_case("viewmode") {
        return None;
    }
    let mode = tokens.next()?.to_ascii_lowercase();
    if tokens.next().is_some() {
        return None;
    }
    Some(match mode.as_str() {
        "lit" => V::Lit,
        "unlit" => V::Unlit,
        "wireframe" => V::Wireframe,
        "lit_detaillighting" | "detaillighting" => V::DetailLighting,
        "lightingonly" => V::LightingOnly,
        "reflectionoverride" | "reflections" => V::Reflections,
        "lightcomplexity" => V::LightComplexity,
        "basecolor" => V::BaseColor,
        "roughness" => V::Roughness,
        "metallic" => V::Metallic,
        "specular" => V::Specular,
        "worldnormal" => V::WorldNormal,
        "ambientocclusion" => V::AmbientOcclusion,
        "scenedepth" => V::SceneDepth,
        "opacity" => V::Opacity,
        "shadingmodel" => V::ShadingModel,
        "landscapenormal" => V::LandscapeNormal,
        "actorcolors" => V::ActorColors,
        "spotbounce" => V::SpotBounce,
        _ => return None,
    })
}

#[test]
fn viewmode_console_only_accepts_native_modes() {
    use crate::viewport::ViewMode as V;
    assert_eq!(parse_view_mode("  viewmode WIREframe "), Some(V::Wireframe));
    assert_eq!(
        parse_view_mode("viewmode lit_detaillighting"),
        Some(V::DetailLighting)
    );
    assert_eq!(parse_view_mode("viewmode spotbounce"), Some(V::SpotBounce));
    assert!(parse_view_mode("viewmode lit extra").is_none());
    assert!(parse_view_mode("viewmode collisionpawn").is_none());
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewQuality {
    Low,
    Medium,
    High,
    Epic,
    Cinematic,
}

impl PreviewQuality {
    const ALL: [Self; 5] = [
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Epic,
        Self::Cinematic,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Epic => "Epic",
            Self::Cinematic => "Cinematic",
        }
    }
    fn percent(self) -> u16 {
        match self {
            Self::Low => 50,
            Self::Medium => 67,
            Self::High => 85,
            Self::Epic => 100,
            Self::Cinematic => 125,
        }
    }
    pub(super) fn fps(self) -> u32 {
        match self {
            Self::Low => 24,
            Self::Medium => 30,
            _ => 60,
        }
    }
    fn material(self) -> MaterialQuality {
        match self {
            Self::Low => MaterialQuality::Low,
            Self::Medium => MaterialQuality::Medium,
            Self::High => MaterialQuality::High,
            _ => MaterialQuality::Epic,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum MaterialQuality {
    Epic = 0,
    High = 1,
    Medium = 2,
    Low = 3,
}

impl MaterialQuality {
    const OPTIONS: [(Self, &'static str); 4] = [
        (Self::Low, "Low"),
        (Self::Medium, "Medium"),
        (Self::High, "High"),
        (Self::Epic, "Epic"),
    ];
}

#[derive(Clone, Copy)]
pub(super) struct Performance {
    pub(super) realtime: bool,
    pub(super) temporal_aa: bool,
    pub(super) reprojected_taa: bool,
    pub(super) edge_aa: bool,
    pub(super) fxaa: bool,
    pub(super) msaa4: bool,
    pub(super) occlusion_enabled: bool,
    pub(super) gpu_instancing: bool,
    pub(super) gpu_indirect: bool,
    pub(super) draw_distance: Option<f32>,
    pub(super) preset: PreviewQuality,
    pub(super) material: MaterialQuality,
    pub(super) override_percent: Option<u16>,
    pub(super) display_px: [u32; 2],
    pub(super) fx_tier: u8,
    pub(super) shadow_tier: u8,
    pub(super) post_quality: PreviewQuality,
    monitor: bool,
}

impl Default for Performance {
    fn default() -> Self {
        Self {
            realtime: true,
            temporal_aa: false,
            reprojected_taa: false,
            edge_aa: false,
            fxaa: false,
            msaa4: false,
            occlusion_enabled: false,
            gpu_instancing: false,
            gpu_indirect: false,
            draw_distance: None,
            preset: PreviewQuality::Epic,
            material: MaterialQuality::Epic,
            override_percent: None,
            display_px: [1; 2],
            fx_tier: 0,
            shadow_tier: 0,
            post_quality: PreviewQuality::Epic,
            monitor: false,
        }
    }
}

pub(super) fn spatial_aa_picker(ui: &mut egui::Ui, edge: &mut bool, fxaa: &mut bool) {
    let old = if *fxaa { 2 } else if *edge { 1 } else { 0 };
    let mut mode = old;
    let names = ["Off", "Edge (fast)", "FXAA-style"];
    egui::ComboBox::from_id_salt("native-spatial-aa")
        .selected_text(names[old])
        .show_ui(ui, |ui| {
            for (i, label) in names.into_iter().enumerate() {
                ui.selectable_value(&mut mode, i, label);
            }
        });
    if mode != old {
        *edge = mode == 1;
        *fxaa = mode == 2;
    }
}

impl Performance {
    pub(super) fn draw_msaa_toggle(&mut self, ui: &mut egui::Ui, supported: bool) {
        if ui.add_enabled(supported, egui::Checkbox::new(&mut self.msaa4, "4× MSAA (hardware)"))
            .on_disabled_hover_text("This graphics adapter does not expose the required multisample formats.")
            .changed() && self.msaa4 {
            self.edge_aa = false;
            self.fxaa = false;
            self.temporal_aa = false;
            self.reprojected_taa=false;
        }
    }

    pub(super) fn bloom_taps(self) -> u8 {
        match self.post_quality {
            PreviewQuality::Low => 0,
            PreviewQuality::Medium => 4,
            PreviewQuality::High => 8,
            PreviewQuality::Epic => 16,
            PreviewQuality::Cinematic => 24,
        }
    }

    pub(super) fn scaled(self, px: [u32; 2]) -> [u32; 2] {
        let percent = f64::from(self.percent()) / 100.;
        px.map(|axis| ((f64::from(axis) * percent).round() as u32).max(1))
    }
    fn percent(self) -> u16 {
        self.override_percent.unwrap_or(self.preset.percent())
    }
    fn set_aa_tier(&mut self, tier: u8) {
        self.msaa4 = false;
        self.temporal_aa = tier >= 4;
        self.reprojected_taa=false;
        self.edge_aa = matches!(tier, 2 | 4);
        self.fxaa = matches!(tier, 3 | 5);
    }

    fn aa_tier(self) -> Option<u8> {
        if self.msaa4 { return None; }
        match (self.temporal_aa, self.edge_aa, self.fxaa) {
            (false, false, false) => Some(1),
            (false, true, false) => Some(2),
            (false, false, true) => Some(3),
            (true, true, false) => Some(4),
            (true, false, true) => Some(5),
            _ => None, // Individually selected controls can be custom.
        }
    }

    fn apply_preset(&mut self, preset: PreviewQuality) {
        self.preset = preset;
        self.material = preset.material();
        self.draw_distance = preset_distance(preset);
        self.set_aa_tier(1 + preset as u8);
        self.fx_tier = 1 + preset as u8;
        self.shadow_tier = 1 + preset as u8;
        self.post_quality = preset;
        self.override_percent = None;
    }
}

#[derive(Default)]
pub(super) struct Workspace {
    pub(super) performance: Performance,
    pub(super) retarget_hip_motion: bool,
    pub(super) immersive: bool,
    pub(super) hide_sidebar: bool,
    pub(super) aux_views: Vec<Viewport>,
    pub(super) aux_zoom: [f32; 3],
    pub(super) browser_float: Option<Pos2>,
    pub(super) browser_dragging: bool,
    pub(super) gizmo_hidden: bool,
    pub(super) gizmo_scale: Option<f32>,
    transform_query: String,
    pub(super) show: ShowFlags,
    show_query: String,
    scalability_anchor: Option<Rect>,
    scalability_rect: Option<Rect>,
    view_command: String,
    pub(super) world: bool,
    collapsed: bool,
    lighting_collapsed: bool,
    hlod_open: bool,
    hlod_layer_open: bool,
    pub(super) hlod_selected: Option<[i32; 2]>,
    hlod_page: u8,
    folder_closed: std::collections::BTreeSet<u32>,
    folder_selected: Option<u32>,
    folder_rename: Option<(u32, String)>,
    actor_rename: Option<(usize, String)>,
    pub(super) group_selection: std::collections::BTreeSet<usize>,
    outliner_only_selected: bool,
    outliner_hide_empty: bool,
    outliner_type: u8,
    outliner_menu_query: String,
    landscape_expanded: std::collections::BTreeSet<usize>,
    landscape_proxy: Option<(usize, [usize; 2])>,
    outliner_fraction: Option<f32>,
    panel_sizes: [Option<f32>; 6],
    #[cfg(test)]
    layout_name: String,
    pub(super) log_open: bool,
    log_floating: bool,
    outliner_floating: bool,
    details_floating: bool,
    details_lock: Option<usize>,
    last: Option<(bool, String)>,
    pub(super) log: std::collections::VecDeque<(bool, String)>,
}

#[derive(Clone, Copy)]
pub(super) enum DockPanel {
    Inspector,
    Sequencer,
    BrowserLeft,
    BrowserRight,
    BrowserTop,
    BrowserBottom,
}

impl DockPanel {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Inspector => "scene_inspector",
            Self::Sequencer => "sequencer",
            Self::BrowserLeft => "content_browser_left",
            Self::BrowserRight => "content_browser_right",
            Self::BrowserTop => "content_browser_top",
            Self::BrowserBottom => "content_browser",
        }
    }

    fn across(self) -> bool {
        matches!(self, Self::Inspector | Self::BrowserLeft | Self::BrowserRight)
    }

    fn grip(self, r: Rect) -> Pos2 {
        match self {
            Self::Inspector | Self::BrowserRight => r.left_center(),
            Self::BrowserLeft => r.right_center(),
            Self::Sequencer | Self::BrowserBottom => r.center_top(),
            Self::BrowserTop => r.center_bottom(),
        }
    }
}

/// A dock reserves exactly its viewport space. Long rows may scroll or clip,
/// but cannot grow the native panel behind the user's resize grip.
pub(super) fn dock_body(ui: &mut egui::Ui) -> egui::Ui {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_space(rect.size());
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("dock-body").max_rect(rect));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child
}

impl Editor {
    pub(super) fn dock_size(&self, panel: DockPanel, default: f32, min: f32, max: f32) -> f32 {
        self.chrome.panel_sizes[panel as usize].unwrap_or(default).clamp(min, max)
    }

    pub(super) fn dock_grip(&mut self, panel: DockPanel, response: &egui::Response, min: f32, max: f32) {
        let ctx = &response.ctx;
        let center = panel.grip(response.rect);
        let across = panel.across();
        let extent = if across { Vec2::new(14., 48.) } else { Vec2::new(48., 14.) };
        let resize = egui::Area::new(egui::Id::new(("dock-resize", panel.key())))
            .fixed_pos(center - extent * 0.5)
            .constrain(false)
            .movable(false)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (rect, handle) = ui.allocate_exact_size(extent, Sense::click_and_drag());
                let active = handle.hovered() || handle.dragged();
                let color = if active { ACCENT } else { DIM };
                let dir = if across { Vec2::Y } else { Vec2::X };
                for n in -1..=1 {
                    ui.painter().circle_filled(rect.center() + dir * (n as f32 * 5.), 1.5, color);
                }
                if active {
                    let edge = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::new(("dock-edge-line", panel.key())),
                    ));
                    let stroke = Stroke::new(2.0_f32, ACCENT);
                    let r = response.rect;
                    match panel {
                        DockPanel::Inspector | DockPanel::BrowserRight => { edge.vline(r.left(), r.y_range(), stroke); }
                        DockPanel::BrowserLeft => { edge.vline(r.right(), r.y_range(), stroke); }
                        DockPanel::Sequencer | DockPanel::BrowserBottom => { edge.hline(r.x_range(), r.top(), stroke); }
                        DockPanel::BrowserTop => { edge.hline(r.x_range(), r.bottom(), stroke); }
                    }
                }
                handle.on_hover_cursor(if across { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical })
                    .on_hover_text("Drag to resize. Double-click for the default size.")
            }).inner;
        #[cfg(test)]
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(("test-dock-grip", panel.key())), resize.rect.center()));
        let size = &mut self.chrome.panel_sizes[panel as usize];
        let gesture = resize.id.with("drag-origin");
        if resize.double_clicked() {
            *size = None;
            self.persist_layout_settings();
            ctx.request_repaint();
        } else if resize.dragged() || resize.drag_stopped() {
            if let (Some(pointer), Some(origin)) =
                (resize.interact_pointer_pos(), ctx.input(|i| i.pointer.press_origin())) {
                let rendered = if across { response.rect.width() } else { response.rect.height() };
                let start = ctx.data_mut(|d| {
                    if resize.drag_started() { d.insert_temp(gesture, rendered); }
                    *d.get_temp_mut_or_insert_with(gesture, || rendered)
                });
                let delta = match panel {
                    DockPanel::Inspector | DockPanel::BrowserRight => origin.x - pointer.x,
                    DockPanel::BrowserLeft => pointer.x - origin.x,
                    DockPanel::Sequencer | DockPanel::BrowserBottom => origin.y - pointer.y,
                    DockPanel::BrowserTop => pointer.y - origin.y,
                };
                *size = Some((start + delta).clamp(min, max));
                ctx.request_repaint();
            }
            if resize.drag_stopped() {
                ctx.data_mut(|d| d.remove::<f32>(gesture));
                self.persist_layout_settings();
            }
        }
    }
}

fn strip(ui: &mut egui::Ui, color: C, height: f32, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(color)
        .inner_margin(egui::Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::left_to_right(egui::Align::Center),
                f,
            );
        });
}

fn icon_action(ui: &mut egui::Ui, icon: Icon, text: &str, enabled: bool) -> egui::Response {
    shell_icon(ui, icon, text, enabled, None, TEXT, 28.)
}

pub(super) fn detail_reset_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    shell_icon(ui, Icon::Reset, text, enabled, None, TEXT, 22.)
}

fn shell_icon(
    ui: &mut egui::Ui,
    icon: Icon,
    text: &str,
    enabled: bool,
    active: Option<bool>,
    color: C,
    width: f32,
) -> egui::Response {
    let response = ui.add_enabled(enabled,
        egui::Button::new("").min_size(egui::vec2(width, 24.)).frame(false));
    response.widget_info(|| match active {
        Some(value) => egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, value, text),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text),
    });
    let selected = active == Some(true);
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), enabled && response.hovered(), 0.09);
    if enabled && (hover > 0. || selected || response.is_pointer_button_down_on()) {
        let fill = if response.is_pointer_button_down_on() { C::from_rgb(43, 68, 87) }
            else if selected { C::from_rgb(39, 55, 69) }
            else { C::from_gray(48).gamma_multiply(hover) };
        ui.painter().rect_filled(response.rect, 4., fill);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, 4., Stroke::new(1_f32, ACCENT), egui::StrokeKind::Inside);
    }
    paint_glyph(ui.painter(), Rect::from_center_size(response.rect.center(), Vec2::splat(16.)),
        icon, if !enabled { DIM } else if selected { ACCENT } else { color });
    if !enabled {
        response.on_disabled_hover_text(text)
    } else {
        response.on_hover_text(text)
    }
}

// Do not depend on fonts containing icon code points on Windows.
fn pict_menu<R>(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    color: C,
    f: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    illustrated_menu(ui, label, |p, rect| paint_glyph(p, rect, icon, color), f)
}

fn illustrated_menu<R>(
    ui: &mut egui::Ui,
    label: &str,
    paint_icon: impl FnOnce(&egui::Painter, Rect),
    f: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let r = ui.menu_button(format!("     {label}    "), f);
    let rect = r.response.rect;
    paint_icon(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.left() + 9., rect.center().y),
            Vec2::splat(12.),
        ),
    );
    triangle(
        ui,
        egui::pos2(rect.right() - 6., rect.center().y),
        false,
        DIM,
    );
    r
}
fn triangle(ui: &egui::Ui, center: Pos2, closed: bool, color: C) {
    let points = if closed {
        [(-2., -3.5), (2., 0.), (-2., 3.5)]
    } else {
        [(-3.5, -2.), (3.5, -2.), (0., 2.)]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        points
            .into_iter()
            .map(|(x, y)| center + egui::vec2(x, y))
            .collect(),
        color,
        Stroke::NONE,
    ));
}
fn tab(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(if selected { TEXT } else { DIM }))
            .corner_radius(3.)
            .fill(if selected { TAB } else { STRIP })
            .min_size(egui::vec2(82., 22.)),
    )
}

// One physical column anchor for world, folder, actor, and terrain rows.
fn outliner_label_width(ui: &egui::Ui, type_x: f32) -> f32 {
    (type_x - ui.cursor().min.x - ui.spacing().item_spacing.x).max(14.)
}

fn outliner_name(ui: &mut egui::Ui, type_x: f32, label: egui::Label) -> egui::Response {
    let width = outliner_label_width(ui, type_x);
    ui.allocate_ui_with_layout(Vec2::new(width, 18.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        ui.add(label.halign(egui::Align::LEFT).truncate())
    }).inner
}

fn align_outliner_type(ui: &mut egui::Ui, type_x: f32) {
    ui.add_space((type_x - ui.cursor().min.x).max(0.));
}

fn matches_actor_search(actor: &crate::project::Actor, filter: &str) -> bool {
    actor.name.to_lowercase().contains(filter)
        || actor.scene.is_some_and(|scene| {
            scene.kind().label().to_lowercase().contains(filter)
                || (scene.environment_member() && "lighting".contains(filter))
        })
}

impl Editor {
    pub(super) fn additional_menus(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Tools", |ui| {
            if ui.button("Editor Preferences…").clicked() {
                self.open_preferences();
                ui.close_menu();
            }
            if ui.button("Output Log").clicked() {
                self.chrome.log_open = true;
                ui.close_menu();
            }
        });
        self.build_lighting_menu(ui);
        ui.add_enabled(false, egui::Button::new("Platforms").frame(false))
            .on_disabled_hover_text("Platform packaging is not supported.");
        ui.menu_button("Select", |ui| {
            if ui
                .add_enabled(
                    self.selected_actor.is_some(),
                    egui::Button::new("Deselect Actor"),
                )
                .clicked()
            {
                self.selected_actor = None;
                self.pose_draft = None;
                ui.close_menu();
            }
            if ui
                .add_enabled(
                    !self.project.actors.is_empty(),
                    egui::Button::new("Next Actor"),
                )
                .clicked()
            {
                self.select_actor(
                    self.selected_actor
                        .map_or(0, |i| (i + 1) % self.project.actors.len()),
                );
                ui.close_menu();
            }
        });
        self.actor_menu(ui);
        ui.menu_button("Help", |ui| {
            ui.strong("Viewport Controls");
            ui.label("Left drag: orbit");
            ui.label("Right or middle drag: pan");
            ui.label("Wheel: zoom");
            ui.label("Q / W / E / R: Select / Move / Rotate / Scale");
            ui.label("F: frame selected actor");
            ui.separator();
            ui.label(concat!("Rust3D  ", env!("CARGO_PKG_VERSION")));
        });
    }

    pub(super) fn update_auto_rig_gizmos(&mut self) {
        let rigged = self.selected_actor.and_then(|i| self.project.actors.get(i))
            .and_then(|a| self.project.assets.get(a.asset))
            .is_some_and(|a| a.mesh.rig.as_ref().is_some_and(|r| {
                crate::rig::body_pose::Channel::ALL.into_iter().any(|channel| r.body_pose.supports(channel))
            }));
        self.gizmo.fk_enabled = self.gizmo.fk_user_choice
            .unwrap_or(rigged && self.modes.active == super::modes::EditorMode::Animation);
    }

    pub(super) fn clear_scene_selection(&mut self) {
        self.selected_actor = None;
        self.update_auto_rig_gizmos();
        self.selected_asset = None;
        self.selected_animation_section = None;
        self.pose_draft = None;
        self.reveal_outliner = None;
        self.chrome.landscape_proxy = None;
        self.chrome.hlod_selected = None;
        self.chrome.folder_selected = None;
        self.chrome.folder_rename = None;
        self.chrome.clear_group_selection();
    }

    pub(super) fn select_actor(&mut self, i: usize) {
        if self.selected_actor != Some(i) {
            self.pose_draft = None;
            self.selected_animation_section = None;
            self.selected_animation_group = None;
        }
        self.selected_actor = Some(i);
        self.update_auto_rig_gizmos();
        self.chrome.landscape_proxy = None;
        self.chrome.hlod_selected = None;
        self.chrome.folder_selected = None;
        self.chrome.group_selection.clear();
        self.selected_asset = self.project.actors[i]
            .scene
            .is_none()
            .then_some(self.project.actors[i].asset);
        self.chrome.world = false;
    }

    pub(super) fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .frame(egui::Frame::new().fill(STRIP))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                strip(ui, STRIP, 24., |ui| {
                    glyph(ui, Icon::Mesh, 20., TEXT);
                    egui::menu::bar(ui, |ui| {
                        self.editor_menus(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(self.project.name()).color(DIM))
                                    .truncate(),
                            );
                        });
                    });
                });
                strip(ui, STRIP, 27., |ui| {
                    ui.add_space(12.);
                    if icon_action(ui, Icon::Folder, "Project Browser", true).clicked() {
                        self.leave_for(Page::Recent);
                    }
                    egui::Frame::new()
                        .fill(TAB)
                        .corner_radius(3.)
                        .inner_margin(egui::Margin::symmetric(9, 2))
                        .show(ui, |ui| {
                            glyph(ui, Icon::Scene, 14., C::from_rgb(230, 171, 77));
                            ui.label(RichText::new(truncate(self.project.level_name(), 25)).size(13.));
                            ui.add_space(14.);
                        });
                });
                strip(ui, TOOL, 40., |ui| {
                    let shortcut = self.shortcut_display(super::commands::Action::Save);
                    if icon_action(ui, Icon::Save, &format!("Save Project ({shortcut})"), true)
                        .clicked()
                    {
                        self.save();
                    }
                    let drawer = shell_icon(ui, Icon::Drawer, "Content Drawer", true,
                        Some(self.drawer_open), TEXT, 28.);
                    record(ui, "test-toolbar-drawer", &drawer);
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("toolbar-drawer-hit"), drawer.rect));
                    if drawer.clicked() {
                        self.toggle_drawer();
                    }
                    ui.separator();
                    let mode = self.modes.active;
                    let r = illustrated_menu(
                        ui,
                        &format!("{} Mode", mode.name()),
                        |p, r| mode.paint_icon(p, r, TEXT),
                        |ui| self.mode_menu_contents(ui),
                    )
                    .response
                    .on_hover_text("Change editor mode (Shift+1–9)");
                    record(ui, "test-mode-menu", &r);
                    ui.separator();
                    let open_before = self.add_menu.popup_open_last;
                    let r = pict_menu(ui, Icon::Add, "", C::LIGHT_GREEN, |ui| {
                        self.add_menu_popup(ui, !open_before);
                    });
                    self.add_menu.popup_open_last = r.inner.is_some();
                    let r = r.response.on_hover_text("Add Content or Place Actors");
                    record(ui, "test-workspace-add", &r);
                    let sequencer = shell_icon(ui, Icon::Slate, "Toggle Sequencer", true,
                        Some(self.show_sequencer), TEXT, 28.);
                    record(ui, "test-toolbar-sequencer", &sequencer);
                    if sequencer.clicked() {
                        self.toggle_sequencer();
                    }
                    let fx = ui.button("Post Effects")
                        .on_hover_text("See active viewport effects and edit shot post settings");
                    record(ui, "test-toolbar-post-effects", &fx);
                    if fx.clicked() {
                        self.open_post_effects(ctx);
                    }
                    if ui.available_width() < 855. {
                        ui.menu_button("Character", |ui| self.character_toolbar(ui, true));
                    } else {
                        self.character_toolbar(ui, false);
                    }
                    ui.separator();
                    let playing = self.transport.playing;
                    let play = shell_icon(ui, if playing { Icon::Pause } else { Icon::Play },
                        if playing { "Pause animation" } else { "Play animation" },
                        true, Some(playing), C::from_rgb(138, 195, 78), 28.);
                    record(ui, "test-workspace-play", &play);
                    if play.clicked() {
                        self.show_sequencer = true;
                        if !self.transport.playing
                            && self.transport.frame() >= self.project.sequence.last_frame()
                        {
                            self.transport.seek(0);
                        }
                        if self.transport.playing {
                            self.transport.pause();
                        } else {
                            self.transport.play();
                        }
                        self.pose_draft = None;
                    }
                    let stop = shell_icon(ui, Icon::Stop, "Stop animation and return to frame 0",
                        self.transport.playing || self.transport.frame() > 0, None, TEXT, 28.);
                    record(ui, "test-workspace-stop", &stop);
                    if stop.clicked() {
                        self.transport.seek(0);
                        self.pose_draft = None;
                    }
                    if ui.available_width() > 212. {
                        let logic = ui.add_enabled(self.project.level == crate::project::Level::Main, egui::Button::new("Game Logic"))
                            .on_hover_text("Build events, branches and objectives without scripting")
                            .on_disabled_hover_text("Open Main to edit gameplay logic.");
                        record(ui, "toolbar-game-logic", &logic);
                        if logic.clicked() { self.open_game_logic(); }
                    }
                    let play_test = ui.button("Play Test").on_hover_text("Walk the current level without changing actors or Sequencer keys");
                    record(ui, "test-workspace-play-test", &play_test);
                    if play_test.clicked() {
                        self.start_play_test();
                        ctx.request_repaint();
                    }
                    ui.separator();
                    if icon_action(
                        ui,
                        Icon::Focus,
                        &format!("Frame Selected ({})", self.shortcut_display(super::commands::Action::Frame)),
                        self.selected_actor.is_some(),
                    )
                    .clicked()
                    {
                        self.frame_selection_in_free_view();
                    }
                });
            });
    }

    fn character_toolbar(&mut self, ui: &mut egui::Ui, in_menu: bool) {
        let classes = ui.button("Classes").on_hover_text("Shared materials and animation cycles");
        record(ui,"toolbar-classes",&classes);
        if classes.clicked() {
            self.open_class_panel(None,0);
            if in_menu {ui.close_menu();}
        }
        let rig = ui.button("Rig & Face").on_hover_text("Open bones, IK and facial expression controls");
        record(ui, "test-toolbar-rig-face", &rig);
        if rig.clicked() {
            self.open_character_rig(ui.ctx());
            if in_menu { ui.close_menu(); }
        }
        let mut show_joints = self.gizmo.fk_enabled;
        if ui.toggle_value(&mut show_joints, "Rig Gizmos")
            .on_hover_text("Show joint markers and rotation rings, in addition to IK targets. Shift-click a joint where it overlaps an IK handle.").changed() {
            self.gizmo.fk_user_choice = Some(show_joints);
            self.update_auto_rig_gizmos();
        }
        if in_menu && self.gizmo.fk_user_choice.is_some() && ui.button("Auto-show Rig Gizmos").clicked() {
            self.gizmo.fk_user_choice = None;
            self.update_auto_rig_gizmos();
        }
        if self.gizmo.fk_enabled {
            if let Some(index) = self.selected_actor.filter(|&i| self.project.actors.get(i)
                .and_then(|a| self.project.assets.get(a.asset))
                .is_some_and(|a| a.mesh.rig.as_ref().is_some_and(|r|
                    crate::pose_ik::Foot::ALL.into_iter().any(|f| r.supports_foot(f))))) {
                ui.menu_button("Foot Pins", |ui| {
                    ui.weak("Pin either foot before moving or rotating the pelvis.");
                    self.foot_plants_menu(ui, index, self.transport.frame(), None);
                });
            }
            let mut show_ik = !self.gizmo.ik_hidden;
            if ui.toggle_value(&mut show_ik, "IK Handles").on_hover_text("Show hand and foot targets and elbow/knee poles alongside the bones").changed() {
                self.gizmo.ik_hidden = !show_ik;
            }
        }
        if ui.button("Face").on_hover_text("Open expression sliders, blend shapes and eye behavior").clicked() {
            self.open_character_face(ui.ctx());
            if in_menu { ui.close_menu(); }
        }
        if ui.button("Hands").on_hover_text("Open left/right hand presets and individual finger curls").clicked() {
            self.open_character_hands(ui.ctx());
            if in_menu { ui.close_menu(); }
        }
    }

    pub(super) fn view_mode_shortcuts(&mut self, ctx: &egui::Context) {
        use crate::viewport::ViewMode as V;
        for (key, mode) in [
            (egui::Key::Num2, V::Wireframe),
            (egui::Key::Num3, V::Unlit),
            (egui::Key::Num4, V::Lit),
            (egui::Key::Num5, V::DetailLighting),
            (egui::Key::Num6, V::LightingOnly),
            (egui::Key::Num7, V::LightComplexity),
        ] {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, key)) {
                self.gpu.set_view_mode(mode);
                break;
            }
        }
    }

    fn view_mode_row(
        &mut self,
        ui: &mut egui::Ui,
        mode: crate::viewport::ViewMode,
        shortcut: &str,
    ) {
        let response = ui.add(
            egui::Button::new(mode.label())
                .selected(self.gpu.active_view_mode() == mode)
                .shortcut_text(shortcut),
        );
        if response.clicked() {
            self.gpu.set_view_mode(mode);
            ui.close_menu();
        }
        if shortcut == "Alt+2" {
            record(ui, "test-view-mode-wireframe", &response);
        }
        if mode == crate::viewport::ViewMode::Reflections {
            response.on_hover_text(
                "Analytic sky reflection only. No reflection captures or scene reflections.",
            );
        } else if mode == crate::viewport::ViewMode::LightComplexity {
            response.on_hover_text("Counts native direct lights reaching each surface, independent of shadows; not a GPU profiler.");
        } else if mode == crate::viewport::ViewMode::SpotBounce {
            response.on_hover_text("Only the experimental spotlight bounce, amplified 32× before grading. Black when disabled, baked, or no eligible spotlight. Does not affect movies.");
        } else if mode == crate::viewport::ViewMode::SceneDepth {
            response.on_hover_text(
                "Logarithmic view-space depth. Near is white; 256 metres and beyond are black.",
            );
        }
    }

    fn view_modes_menu(&mut self, ui: &mut egui::Ui) {
        use crate::viewport::ViewMode as V;
        ui.set_min_width(219.);
        menu_section(ui, "VIEW MODE");
        for (mode, key) in [
            (V::Lit, "Alt+4"),
            (V::Unlit, "Alt+3"),
            (V::Wireframe, "Alt+2"),
            (V::DetailLighting, "Alt+5"),
            (V::LightingOnly, "Alt+6"),
            (V::Reflections, ""),
        ] {
            self.view_mode_row(ui, mode, key);
        }
        ui.separator();
        ui.menu_button("Optimization Viewmodes", |ui| {
            self.view_mode_row(ui, V::LightComplexity, "Alt+7");
            for label in [
                "Shader Complexity",
                "Shader Complexity & Quads",
                "Lightmap Density",
                "Stationary Light Overlap",
                "LOD Coloration",
                "HLOD Coloration",
            ] {
                ui.add_enabled(false, egui::Button::new(label))
                    .on_disabled_hover_text("Not implemented in the native renderer.");
            }
        });
        ui.menu_button("Buffer Visualization", |ui| {
            for mode in [
                V::BaseColor,
                V::Roughness,
                V::Metallic,
                V::Specular,
                V::WorldNormal,
                V::AmbientOcclusion,
                V::SpotBounce,
                V::SceneDepth,
                V::Opacity,
                V::ShadingModel,
            ] {
                self.view_mode_row(ui, mode, "");
            }
            ui.add_enabled(false, egui::Button::new("Subsurface Color"));
        });
        ui.menu_button("Landscape Visualization", |ui| {
            self.view_mode_row(ui, V::LandscapeNormal, "");
            ui.add_enabled(false, egui::Button::new("LOD"));
            ui.add_enabled(false, egui::Button::new("Layer Density"));
        });
        ui.menu_button("Actor Coloration", |ui| {
            self.view_mode_row(ui, V::ActorColors, "");
        });
        for label in [
            "Brush Wireframe",
            "Player Collision",
            "Visibility Collision",
            "Nanite Visualization",
            "Lumen Visualization",
        ] {
            ui.add_enabled(false, egui::Button::new(label))
                .on_disabled_hover_text("Not supported by Rust3D.");
        }
        ui.separator();
        let cmd = ui.add(
            egui::TextEdit::singleline(&mut self.chrome.view_command)
                .hint_text("viewmode <name>")
                .desired_width(196.),
        );
        if (cmd.has_focus() || cmd.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let input = std::mem::take(&mut self.chrome.view_command);
            if let Some(mode) = parse_view_mode(&input) {
                self.gpu.set_view_mode(mode);
                ui.close_menu();
            } else {
                self.status = (
                    false,
                    "Unknown view mode. Choose a supported mode in the dropdown.".into(),
                );
            }
        }
    }

    fn performance_menu(&mut self, ui: &mut egui::Ui) {
        let initial_fov = self.free_view_config().fov_deg;
        let mut fov = initial_fov;
        let settings = &mut self.chrome.performance;
        let panel_anchor = &mut self.chrome.scalability_anchor;
        let panel_rect = &mut self.chrome.scalability_rect;
        let mut parent_rect = None;
        let mut toggled = false;
        let popup = pict_menu(ui, Icon::Performance, "", TEXT, |ui| {
            ui.set_min_width(224.);
            let realtime = ui.checkbox(&mut settings.realtime, "Realtime Viewport");
            record(ui, "test-realtime-viewport", &realtime);
            crate::presentation::menu(ui);
            ui.label(
                RichText::new("PERFORMANCE & SCALABILITY")
                    .small()
                    .strong()
                    .color(DIM),
            );
            ui.menu_button("Preview Platform", |ui| {
                ui.label("• Native Desktop (wgpu)");
                ui.separator();
                ui.add_enabled(false, egui::Button::new("Mobile and console targets"));
                ui.label(
                    RichText::new("Platform emulation is not available.")
                        .small()
                        .color(DIM),
                );
            });
            ui.separator();
            let row = ui.selectable_label(panel_anchor.is_some(), "‹  Viewport Scalability");
            record(ui, "test-scalability-menu", &row);
            if row.clicked() {
                toggled = true;
                *panel_anchor = if panel_anchor.is_some() { None } else { Some(row.rect) };
            } else if panel_anchor.is_some() {
                *panel_anchor = Some(row.rect);
            }
            ui.menu_button("Visibility & Anti-Aliasing", |ui| {
                ui.checkbox(&mut settings.temporal_aa, "Temporal AA (stationary)");
                ui.weak("Accumulates four jittered samples while the view is still.");
                ui.add_enabled(settings.temporal_aa && !settings.msaa4,
                    egui::Checkbox::new(&mut settings.reprojected_taa,"Camera + animated-object TAA (experimental)"))
                    .on_hover_text("Reprojects camera, rigid and skinned/morphed geometry. Hide the grid. Blended surfaces and unsupported deformation reject history per pixel.");
                settings.draw_msaa_toggle(ui, true);
                ui.add_enabled_ui(!settings.msaa4, |ui| {
                    spatial_aa_picker(ui, &mut settings.edge_aa, &mut settings.fxaa);
                });
                ui.weak("MSAA smooths geometry edges in motion on supported GPUs. First use can take a moment.");
                ui.add_enabled(
                    !settings.temporal_aa,
                    egui::Checkbox::new(
                        &mut settings.occlusion_enabled,
                        "Occlusion Culling (stationary)",
                    ),
                )
                .on_disabled_hover_text("Turn off Temporal AA to view non-jittered occlusion.");
                ui.weak("Skips fully hidden meshes when the editor view and scene are unchanged.");
                ui.checkbox(&mut settings.gpu_instancing, "GPU Instancing (static meshes)")
                    .on_hover_text("Batch repeated opaque or cutout meshes with shared materials in Lit and Unlit viewport views.");
                ui.add_enabled(settings.gpu_instancing,
                    egui::Checkbox::new(&mut settings.gpu_indirect, "GPU Culling + Indirect Draws"))
                    .on_hover_text("Experimental: frustum and distance tests for 32+ copies. Uses CPU batches with a stationary occlusion grid, reprojected TAA or unsupported hardware. See the performance overlay for active indirect draws.")
                    .on_disabled_hover_text("Enable GPU Instancing first.");
                let mut limited = settings.draw_distance.is_some();
                if ui.checkbox(&mut limited, "Limit Draw Distance").changed() {
                    settings.draw_distance = limited.then_some(150.);
                }
                if let Some(limit) = settings.draw_distance.as_mut() {
                    ui.add(
                        egui::DragValue::new(limit)
                            .range(1.0..=100_000.)
                            .prefix("Distance ")
                            .speed(1.),
                    );
                }
                ui.separator();
                ui.add(
                    egui::Slider::new(&mut fov, 5.0..=170.0)
                        .text("Free View FOV")
                        .suffix("°"),
                );
                ui.weak("Perspective FOV is vertical. Cine Cameras use their own lenses.");
            });
            ui.menu_button("Material Quality Level", |ui| {
                for (tier, label) in MaterialQuality::OPTIONS {
                    ui.selectable_value(&mut settings.material, tier, label);
                }
            });
            ui.menu_button("Screen Percentage", |ui| {
                let native = settings.display_px;
                let [w, h] = self.gpu.drawable_size(settings.scaled(native));
                ui.label(format!("Render: {w} × {h}"));
                ui.label(format!("Viewport: {} × {}", native[0], native[1]));
                let mut enabled = settings.override_percent.is_some();
                if ui
                    .checkbox(&mut enabled, "Override Screen Percentage")
                    .changed()
                {
                    settings.override_percent = enabled.then(|| settings.preset.percent());
                }
                let mut percent = settings.percent();
                if ui
                    .add_enabled(
                        enabled,
                        egui::Slider::new(&mut percent, 25..=150).suffix("%"),
                    )
                    .changed()
                {
                    settings.override_percent = Some(percent);
                }
                ui.label(
                    RichText::new("Preview only. Export resolution is unchanged.")
                        .small()
                        .color(DIM),
                );
            });
            parent_rect = Some(ui.min_rect().expand(7.));
        })
        .response
        .on_hover_text("Performance and scalability tools for this viewport");
        record(ui, "test-performance-menu", &popup);
        let ctx = ui.ctx();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)
            || (!toggled && i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|pos|
                !panel_rect.is_some_and(|r| r.contains(pos))
                    && !parent_rect.is_some_and(|r| r.contains(pos)))))
        {
            *panel_anchor = None;
        }
        if let Some(anchor) = *panel_anchor {
            let screen = ctx.screen_rect();
            let (pivot, position) = scalability_position(screen, anchor, parent_rect);
            let shown = egui::Area::new(egui::Id::new("viewport-scalability-flyout"))
                .order(egui::Order::Foreground)
                .fixed_pos(position)
                .pivot(pivot)
                .show(ctx, |ui| {
                    egui::Frame::menu(ui.style()).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height((screen.bottom() - position.y - 18.).max(80.))
                            .show(ui, |ui| {
                                scalability_panel(ui, settings, &mut self.chrome.show.post.ambient_occlusion);
                            });
                    });
                });
            *panel_rect = Some(shown.response.rect);
            record(ui, "test-scalability-panel", &shown.response);
        } else {
            *panel_rect = None;
        }
        if !settings.realtime
            && ui
                .small_button(RichText::new("!").color(C::YELLOW))
                .on_hover_text("Realtime is off. Click to restore it.")
                .clicked()
        {
            settings.realtime = true;
        }
        if fov != initial_fov {
            self.set_free_view_fov(fov);
        }
    }

    pub(super) fn viewport_tools(&mut self, ui: &mut egui::Ui) {
        let before = self.settings.clone();
        strip(ui, STRIP, 30., |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            self.transform_tools_menu(ui);
            for (mode, icon, name, key) in gizmo::Mode::TOOLS {
                let active = self.gizmo.mode == mode;
                let r = shell_icon(ui, icon, &format!("{name} ({})", key.name()),
                    true, Some(active), TEXT, 24.);
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("test-gizmo-mode", key.name())), r.rect)
                });
                if r.clicked() {
                    self.gizmo.mode = mode;
                }
            }
            if ui.available_width() > 360. {
                ui.separator();
                self.snapping_tools_menu(ui);
                let compact_snap = ui.available_width() < 650.;
                let before_cm = (self.settings.translation_step * 10_000.).round() / 100.;
                let mut cm = before_cm;
                snap_menu(
                    ui,
                    Icon::GridSnap,
                    "Translation",
                    compact_snap,
                    &mut self.settings.translation_snap,
                    &mut cm,
                    &[1., 5., 10., 25., 50., 100., 500., 1000.],
                    " cm",
                );
                if before_cm != cm {
                    self.settings.translation_step = cm / 100.;
                }
                rotation_increment_menu(
                    ui,
                    compact_snap,
                    &mut self.settings.rotation_snap,
                    &mut self.settings.rotation_step,
                );
                snap_menu(
                    ui,
                    Icon::ScaleSnap,
                    "Scale",
                    compact_snap,
                    &mut self.settings.scale_snap,
                    &mut self.settings.scale_step,
                    &[0.1, 0.25, 0.5, 1., 2.],
                    "",
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.viewport_sizing_menu(ui);
                self.performance_menu(ui);
                let _show = pict_menu(ui, Icon::Eye, "Show", TEXT, |ui| {
                    self.viewport_show_menu(ui);
                });
                #[cfg(test)]
                record(ui, "test-viewport-show", &_show.response);
                let view_mode = pict_menu(
                    ui,
                    Icon::Light,
                    self.gpu.active_view_mode().label(),
                    TEXT,
                    |ui| self.view_modes_menu(ui),
                );
                record(ui, "test-view-modes-menu", &view_mode.response);
                let r = pict_menu(ui, Icon::CameraSpeed, &self.camera_speed_label(), TEXT, |ui| {
                    self.camera_speed_popup(ui)
                })
                .response
                .on_hover_text("Camera Speed");
                record(ui, "test-camera-speed-menu", &r);
                let r = pict_menu(ui, Icon::Camera, self.camera_view_label(), TEXT, |ui| {
                    self.camera_view_popup(ui)
                })
                .response
                .on_hover_text("Camera and projection controls");
                record(ui, "test-camera-view-menu", &r);
            });
        });
        self.show_camera_preferences(ui.ctx());
        if self.settings != before {
            if let Err(err) = self
                .settings
                .save(&self.project.root.join("editor-preferences.json"))
            {
                self.settings = before;
                self.status = (false, format!("Viewport settings not saved: {err:#}"));
            }
        }
    }

    pub(super) fn selected_landscape_proxy(&self) -> Option<(usize, [usize; 2])> {
        if !self.settings.show_landscape_streaming_proxies {
            return None;
        }
        let (actor, [x, z]) = self.chrome.landscape_proxy?;
        if self.selected_actor != Some(actor)
            || !self
                .project
                .actors
                .get(actor)
                .and_then(|a| self.project.assets.get(a.asset))
                .is_some_and(|a| a.builtin == Some(crate::project::Builtin::Landscape))
        {
            return None;
        }
        let record = self.project.terrain_record()?;
        let [columns, rows] = record.component_counts();
        (x < columns
            && z < rows
            && record.component_enabled(x, z))
        .then_some((actor, [x, z]))
    }

    pub(super) fn paint_landscape_proxy_outline(&self, ui: &egui::Ui, rect: Rect) {
        let Some((actor, [x, z])) = self.selected_landscape_proxy() else {
            return;
        };
        if !self.project.actors[actor].visible {
            return;
        }
        let Some(record) = self.project.terrain_record() else {
            return;
        };
        let [lo, hi] = record.component_bounds(x, z);
        let transform = self.project.actors[actor].transform();
        let matrix = self
            .camera
            .matrix_for(rect.width() / rect.height(), self.free_view_config())
            * transform;
        let project = |at: glam::Vec2| {
            let center = (lo + hi) * 0.5;
            let inner = at.lerp(center, 0.0001);
            let y = self.project.terrain_local_height(inner.x, inner.y)?;
            let clip = matrix * glam::Vec4::new(at.x, y + 0.027, at.y, 1.);
            if clip.w <= 0.002 || clip.z < 0. {
                return None;
            }
            let v = (clip.truncate() / clip.w).clamp(Vec3::splat(-12.), Vec3::splat(12.));
            Some(rect.center() + egui::vec2(v.x * rect.width(), -v.y * rect.height()) * 0.5)
        };
        let painter = ui.painter_at(rect);
        let points = [
            lo,
            glam::Vec2::new(hi.x, lo.y),
            hi,
            glam::Vec2::new(lo.x, hi.y),
            lo,
        ];
        for pair in points.windows(2) {
            let mut last = None;
            for i in 0..=record.component_quads() {
                let at = pair[0].lerp(pair[1], f32::from(i) / f32::from(record.component_quads()));
                let next = project(at);
                if let (Some(a), Some(b)) = (last, next) {
                    painter.line_segment([a, b], Stroke::new(1.6_f32, C::from_rgb(255, 180, 28)));
                }
                last = next;
            }
        }
    }

    pub(super) fn landscape_proxy_label([x, z]: [usize; 2]) -> String {
        format!("LandscapeStreamingProxy_{x}_{z}_0")
    }

    pub(super) fn landscape_proxy_details(
        &self,
        ui: &mut egui::Ui,
        actor: usize,
        [x, z]: [usize; 2],
    ) {
        let title = Self::landscape_proxy_label([x, z]);
        ui.horizontal(|ui| {
            glyph(ui, Icon::Mesh, 14., DIM);
            ui.label(RichText::new(&title).strong().size(14.));
        });
        strip(ui, C::from_rgb(42, 66, 90), 23., |ui| {
            glyph(ui, Icon::Mesh, 13., TEXT);
            ui.label(format!("{title} (Instance)"));
        });
        ui.add_space(4.);
        let Some(record) = self.project.terrain_record() else {
            return;
        };
        let [lo, hi] = record.component_bounds(x, z);
        egui::CollapsingHeader::new("Landscape Component")
            .default_open(true)
            .show(ui, |ui| {
                egui::Grid::new("landscape-proxy-details")
                    .num_columns(2)
                    .striped(true)
                    .show(ui, |ui| {
                        for (k, v) in [
                            ("Parent Landscape", self.project.actors[actor].name.clone()),
                            ("Component Index", format!("{x}, {z}")),
                            (
                                "Component Size",
                                format!("{} quads (nominal)", record.component_quads()),
                            ),
                            (
                                "Local Bounds",
                                format!("({:.1}, {:.1}) to ({:.1}, {:.1})", lo.x, lo.y, hi.x, hi.y),
                            ),
                        ] {
                            ui.label(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
            });
    }

    // Reveal only on an explicit viewport pick; regular Outliner browsing keeps its filter.
    pub(super) fn select_actor_in_viewport(&mut self, i: usize) {
        self.select_actor(i);
        self.reveal_outliner = Some(i);
    }

    pub(super) fn sidebars(&mut self, ctx: &egui::Context) {
        let reveal = self
            .reveal_outliner
            .take()
            .filter(|&i| self.selected_actor == Some(i));
        if let Some(actor) = reveal.and_then(|i| self.project.actors.get(i)) {
            self.chrome.collapsed = false;
            let mut parent = outliner_parent(actor);
            while parent > 0 {
                self.chrome.folder_closed.remove(&parent);
                if parent == 1 {
                    self.chrome.lighting_collapsed = false;
                    break;
                }
                parent = self
                    .project
                    .outliner_folders
                    .iter()
                    .find(|f| f.id == parent)
                    .map_or(0, |f| f.parent);
            }
            if !matches_actor_search(actor, &self.actors_search.trim().to_lowercase()) {
                self.actors_search.clear();
            }
        }
        let dock_outliner = !self.window_ui.hide_outliner && !self.chrome.outliner_floating;
        let dock_details = !self.window_ui.hide_details && !self.chrome.details_floating;
        if !self.window_ui.hide_outliner && self.chrome.outliner_floating {
            let mut open = true;
            egui::Window::new("Outliner")
                .id(egui::Id::new("floating-outliner"))
                .default_size([320., 420.])
                .min_size([220., 180.])
                .resizable(true)
                .collapsible(false)
                .open(&mut open)
                .frame(surface(TAB, 4))
                .show(ctx, |ui| self.outliner_body(ui, None, reveal));
            if !open {
                self.window_ui.hide_outliner = true;
                self.persist_layout_settings();
            }
        }
        if !self.window_ui.hide_details && self.chrome.details_floating {
            let mut open = true;
            egui::Window::new(if self.chrome.world { "World Settings" } else { "Details" })
                .id(egui::Id::new("floating-details"))
                .default_size([360., 500.])
                .min_size([240., 220.])
                .resizable(true)
                .collapsible(false)
                .open(&mut open)
                .frame(surface(TAB, 4))
                .show(ctx, |ui| self.details_body(ui));
            if !open {
                self.window_ui.hide_details = true;
                self.persist_layout_settings();
            }
        }
        if !dock_outliner && !dock_details {
            return;
        }
        let panel = DockPanel::Inspector;
        let max_width = (ctx.screen_rect().width() * 0.50).clamp(235., 720.);
        let default_width = (ctx.screen_rect().width() * 0.265).clamp(235., 560.);
        let width = self.dock_size(panel, default_width, 205., max_width);
        let response = egui::SidePanel::right(panel.key())
            .exact_width(width)
            .resizable(false)
            .frame(egui::Frame::new().fill(TAB).inner_margin(egui::Margin {
                left: 4,
                right: 4,
                top: 2,
                bottom: 0,
            }))
            .show(ctx, |ui| {
                let mut body = dock_body(ui);
                let ui = &mut body;
                let region_height = ui.available_height();
                let split = self.chrome.outliner_fraction.unwrap_or(0.38);
                if dock_outliner {
                    let list_height = if !dock_details {
                        (region_height - OUTLINER_CHROME).max(55.)
                    } else {
                        (region_height * split - OUTLINER_CHROME).clamp(55., (region_height - 158.).max(55.))
                    };
                    self.outliner_body(ui, Some(list_height), reveal);
                }
                if dock_outliner && dock_details {
                let (divider, drag) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 10.), Sense::click_and_drag());
                let drag = drag.on_hover_cursor(egui::CursorIcon::ResizeVertical)
                    .on_hover_text("Drag to resize Outliner and Details. Double-click to reset.");
                ui.painter()
                    .rect_filled(divider, 0., if drag.hovered() || drag.dragged() { COLUMN } else { BG });
                ui.painter().hline(divider.center().x - 12. ..=divider.center().x + 12.,
                    divider.center().y, Stroke::new(1_f32, if drag.hovered() || drag.dragged() { ACCENT } else { DIM }));
                if drag.double_clicked() {
                    self.chrome.outliner_fraction = None;
                    self.persist_layout_settings();
                    ui.ctx().request_repaint();
                } else if drag.dragged() && region_height > 0. {
                    if let (Some(pointer), Some(origin)) =
                        (drag.interact_pointer_pos(), ui.input(|i| i.pointer.press_origin())) {
                        let (anchor, initial) = ui.ctx().data_mut(|d| {
                            if drag.drag_started() { d.insert_temp(drag.id, (origin.y, split)); }
                            *d.get_temp_mut_or_insert_with(drag.id, || (origin.y, split))
                        });
                        self.chrome.outliner_fraction =
                            Some((initial + (pointer.y - anchor) / region_height).clamp(0.30, 0.78));
                    }
                    ui.ctx().request_repaint();
                } else if drag.drag_stopped() {
                    ui.ctx().data_mut(|d| d.remove::<(f32, f32)>(drag.id));
                    self.persist_layout_settings();
                }
                #[cfg(test)]
                record(ui, "test-outliner-divider", &drag);
                }
                if dock_details {
                    self.details_body(ui);
                }
            }).response;
        self.dock_grip(panel, &response, 205., max_width);
    }

    fn outliner_body(&mut self, ui: &mut egui::Ui, list_height: Option<f32>, reveal: Option<usize>) {
        let ctx = ui.ctx().clone();
        ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let type_x = ui.max_rect().left() + (ui.available_width() * 0.735).max(120.);
                ui.spacing_mut().interact_size.y = OUTLINER_ROW;
                strip(ui, STRIP, OUTLINER_HEADER, |ui| {
                    glyph(ui, Icon::Scene, 13., TEXT);
                    let title = ui.label(RichText::new("Outliner").strong());
                    ui.painter().line_segment([
                        title.rect.left_bottom() + egui::vec2(-20., 2.),
                        title.rect.right_bottom() + egui::vec2(7., 2.),
                    ], Stroke::new(1_f32, BLUE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.chrome.outliner_floating { "Dock" } else { "Undock" };
                        if ui.small_button(label).clicked() {
                            self.chrome.outliner_floating = !self.chrome.outliner_floating;
                        }
                    });
                });

                strip(ui, TAB, OUTLINER_SEARCH, |ui| {
                    if self.project.needs_outdoor_lighting() {
                        if ui.small_button("+ Lighting").on_hover_text("Add the missing outdoor lighting actors without replacing existing actors.").clicked() {
                            self.mixer_create(None);
                        }
                    }
                    self.outliner_filters(ui);
                    glyph(ui, Icon::Search, 15., DIM);
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.actors_search)
                            .hint_text("Search...")
                            .desired_width((ui.available_width() - 65.).max(20.))
                            .margin(egui::vec2(7., 3.)),
                    );
                    record(ui, "test-workspace-outliner-search", &search);
                    if ui.small_button("+").on_hover_text("Create Folder").clicked() {
                        self.add_outliner_folder(0, false);
                    }
                    self.outliner_options(ui);
                });
                strip(ui, COLUMN, OUTLINER_COLUMNS, |ui| {
                    glyph(ui, Icon::Eye, 13., DIM);
                    ui.separator();
                    ui.add_space(15.);
                    ui.label("Item Label");
                    align_outliner_type(ui, type_x);
                    let kind = ui.label("Type");
                    record(ui, "test-outliner-type-header", &kind);
                });
                let filter = self.actors_search.trim().to_lowercase();
                let height = list_height.unwrap_or_else(|| (ui.available_height() - OUTLINER_COUNT - 4.).max(100.));
                egui::Frame::new().fill(C::from_gray(26)).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("outliner_rows")
                        .max_height(height)
                        .min_scrolled_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let rows_top = ui.cursor().top();
                            let r = ui.horizontal(|ui| {
                                let fold = ui.add(
                                    egui::Button::new("")
                                        .min_size(egui::vec2(16., 17.))
                                        .frame(false),
                                );
                                record(ui, "test-outliner-world-fold", &fold);
                                triangle(ui, fold.rect.center(), self.chrome.collapsed, DIM);
                                if fold.clicked() {
                                    self.chrome.collapsed = !self.chrome.collapsed;
                                }
                                glyph(ui, Icon::Scene, 13., DIM);
                                let txt = format!("{} (Editor)", self.project.level_name());
                                let world = outliner_name(ui, type_x, egui::Label::new(txt));
                                record(ui, "test-outliner-world-label", &world);
                                align_outliner_type(ui, type_x);
                                ui.add(egui::Label::new(RichText::new("World").color(DIM)).truncate());
                            });
                            r.response.on_hover_text("Current scene");
                            if !self.chrome.collapsed || !filter.is_empty() {

                                if matches!(self.chrome.outliner_type, 0 | 1) && !self.chrome.outliner_only_selected { self.hlod_rows(ui, type_x, &filter); }
                                let mut select = None;
                                let mut select_proxy = None;
                                let proxy_cells: Vec<_> = if self.settings.show_landscape_streaming_proxies {
                                    self.project.terrain_record().map_or_else(Vec::new, |record| {
                                        let [columns, rows] = record.component_counts();
                                        (0..columns).flat_map(|x| (0..rows).map(move |z|[x,z]))
                                            .filter(|[x,z]|record.component_enabled(*x,*z)).collect()
                                    })
                                } else { Vec::new() };
                                let selected_proxy = self.selected_landscape_proxy();
                                let proxy_matches = |cell| filter.is_empty() ||
                                    Self::landscape_proxy_label(cell).to_lowercase().contains(&filter);
                                let matches_filter = |a: &crate::project::Actor| matches_actor_search(a, &filter);
                                let rows = self.outliner_rows(&filter);
                                let mut action = None;
                                for (node, depth) in rows {
                                    let i = match node {
                                        OutlinerNode::Folder(id) => {
                                            self.outliner_folder_row(ui, id, depth, type_x, &filter, &mut action);
                                            continue;
                                        }
                                        OutlinerNode::Actor(index) => index,
                                    };
                                    if !self.outliner_actor_visible(i) { continue; }
                                    let a = &mut self.project.actors[i];
                                    let terrain = self.project.assets[a.asset].builtin == Some(crate::project::Builtin::Landscape);
                                    let parent_matches = matches_filter(a);
                                    let child_matches = terrain && !filter.is_empty() &&
                                        proxy_cells.iter().copied().any(proxy_matches);
                                    if !parent_matches && !child_matches {
                                        continue;
                                    }
                                    let fill = if (self.selected_actor == Some(i) && selected_proxy.is_none()) || self.chrome.group_selection.contains(&i) {
                                        C::from_rgb(0, 93, 184)
                                    } else if i % 2 == 0 {
                                        C::from_gray(30)
                                    } else {
                                        C::from_gray(24)
                                    };
                                    let row = egui::Frame::new().fill(fill).show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let eye = ui
                                                .add(
                                                    egui::Button::new("")
                                                        .min_size(egui::vec2(16., 17.))
                                                        .frame(false),
                                                )
                                                .on_hover_text("Toggle actor visibility");
                                            paint_glyph(
                                                ui.painter(),
                                                Rect::from_center_size(
                                                    eye.rect.center(),
                                                    Vec2::splat(13.),
                                                ),
                                                if a.visible { Icon::Eye } else { Icon::Hidden },
                                                DIM,
                                            );
                                            if eye.clicked() {
                                                a.visible = !a.visible;
                                                self.dirty = true;
                                            }

                                            let branch = terrain && !proxy_cells.is_empty();
                                            // Leaf rows reserve the disclosure slot so folder children
                                            // read one level deeper even when they have no arrow.
                                            ui.add_space(depth as f32 * 14. + if branch { 0. } else { 14. });
                                            if branch {
                                                let fold = ui.add(egui::Button::new("").min_size(egui::vec2(16.,17.)).frame(false))
                                                    .on_hover_text("Show Landscape mesh blocks");
                                                #[cfg(test)]
                                                ctx.data_mut(|d|d.insert_temp(egui::Id::new(("test-outliner-landscape-fold",i)),fold.rect));
                                                triangle(ui,fold.rect.center(),!self.chrome.landscape_expanded.contains(&i),DIM);
                                                if fold.clicked() && !self.chrome.landscape_expanded.remove(&i) {
                                                    self.chrome.landscape_expanded.insert(i);
                                                }
                                            }
                                            let row_icon = a.scene.map_or(Icon::Mesh, |s| scene_icon(s.kind()));
                                            glyph(ui, row_icon, 13., DIM);

                                            let r = outliner_name(ui, type_x,
                                                egui::Label::new(&a.name).sense(Sense::click()));
                                            if r.clicked() {
                                                select = Some(i);
                                            }
                                            #[cfg(test)]
                                            ui.ctx().data_mut(|d| {
                                                d.insert_temp(egui::Id::new(("test-outliner-actor", i)), r.rect)
                                            });
                                            r.clone().on_hover_text(&a.name);
                                            r.context_menu(|ui| {
                                                let q = menu_catalog::search(ui, "outliner-actor-search");
                                                let matches = |section, label| menu_catalog::matches(&q, section, label);
                                                if matches("View", "Frame Selected") {
                                                    let frame = ui.button("Frame Selected");
                                                    record(ui, "test-outliner-frame-selection", &frame);
                                                    if frame.clicked() {
                                                        action = Some(OutlinerAction::Frame(i));
                                                        ui.close_menu();
                                                    }
                                                }
                                                if a.is_camera() && matches("View", "Pilot Camera") && ui.button("Pilot Camera").clicked() {
                                                    action = Some(OutlinerAction::Pilot(i));
                                                    ui.close_menu();
                                                }
                                                if matches("Edit", "Property Matrix") {
                                                    let matrix = ui.button("Property Matrix...");
                                                    record(ui, "test-outliner-property-matrix", &matrix);
                                                    if matrix.clicked() {
                                                        action = Some(OutlinerAction::PropertyMatrix(i));
                                                        ui.close_menu();
                                                    }
                                                }
                                                if matches("Visibility", "Show Actor") || matches("Visibility", "Hide Actor") {
                                                    ui.menu_button("Visibility", |ui| {
                                                        for (label, visible) in [("Show Actor", true), ("Hide Actor", false)] {
                                                            let row = ui.add_enabled(a.visible != visible, egui::Button::new(label));
                                                            record(ui, if visible { "test-outliner-show-actor" } else { "test-outliner-hide-actor" }, &row);
                                                            if row.clicked() {
                                                                action = Some(OutlinerAction::Visibility(i, visible));
                                                                ui.close_menu();
                                                            }
                                                        }
                                                    });
                                                }
                                                if matches("Transform", "Reset Location") || matches("Transform", "Reset Rotation") || matches("Transform", "Reset Scale") {
                                                    ui.menu_button("Transform", |ui| {
                                                        for (label, axis) in [("Reset Location", 0), ("Reset Rotation", 1), ("Reset Scale", 2)] {
                                                            if ui.button(label).clicked() {
                                                                action = Some(OutlinerAction::ResetTransform(i, axis));
                                                                ui.close_menu();
                                                            }
                                                        }
                                                    });
                                                }
                                                if matches("Edit", "Rename") && ui.button("Rename…").clicked() {
                                                    action = Some(OutlinerAction::RenameActor(i));
                                                    ui.close_menu();
                                                }
                                                if matches("Hierarchy", "Group in New Folder") && ui.button("Group in New Folder").clicked() {
                                                    action = Some(OutlinerAction::Group(i));
                                                    ui.close_menu();
                                                }
                                                if matches("Hierarchy", "Ungroup") && ui.button("Ungroup").clicked() {
                                                    action = Some(OutlinerAction::MoveActor(i,0));
                                                    ui.close_menu();
                                                }
                                                if matches("Hierarchy", "Move To") { ui.menu_button("Move To", |ui| {
                                                    if ui.button("World Root").clicked() {
                                                        action = Some(OutlinerAction::MoveActor(i, 0));
                                                        ui.close_menu();
                                                    }
                                                    for folder in &self.project.outliner_folders {
                                                        if ui.button(&folder.name).clicked() {
                                                            action = Some(OutlinerAction::MoveActor(i,folder.id));
                                                            ui.close_menu();
                                                        }
                                                    }
                                                }); }
                                                for (label, delta) in [("Move Up",-1),("Move Down",1)] {
                                                    if matches("Hierarchy", label) && ui.button(label).clicked() {
                                                        action = Some(OutlinerAction::Reorder(OutlinerNode::Actor(i),delta));
                                                        ui.close_menu();
                                                    }
                                                }
                                            });
                                            align_outliner_type(ui, type_x);
                                            let kind = ui.add_sized(
                                                [ui.available_width().max(0.), OUTLINER_ROW],
                                                egui::Label::new(
                                                    RichText::new(
                                                        if let Some(scene) = a.scene {
                                                            scene.kind().label()
                                                        } else if self.project.assets[a.asset].builtin
                                                            == Some(
                                                                crate::project::Builtin::Landscape,
                                                            )
                                                        {
                                                            "Landscape"
                                                        } else if self.project.assets[a.asset].mesh.rig.is_some() {
                                                            "Skeletal Mesh"
                                                        } else {
                                                            "Static Mesh"
                                                        },
                                                    )
                                                    .color(DIM),
                                                )
                                                .halign(egui::Align::LEFT)
                                                .truncate()
                                                .sense(Sense::click()),
                                            );
                                            #[cfg(test)]
                                            ui.ctx().data_mut(|d| {
                                                d.insert_temp(egui::Id::new(("test-outliner-type", i)), kind.rect)
                                            });
                                            if kind.clicked() { select = Some(i); }
                                        });
                                    });
                                    if reveal == Some(i) {
                                        row.response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if terrain && (self.chrome.landscape_expanded.contains(&i) || child_matches) {
                                        for (order,cell) in proxy_cells.iter().copied().enumerate() {
                                            if !proxy_matches(cell) && !parent_matches { continue; }
                                            let title = Self::landscape_proxy_label(cell);
                                            let fill = if selected_proxy == Some((i,cell)) {
                                                C::from_rgb(56,84,111)
                                            } else if order%2==0 { C::from_gray(26) } else { C::from_gray(22) };
                                            strip(ui,fill,OUTLINER_ROW,|ui|{
                                                ui.add_space(38.);
                                                glyph(ui,Icon::Mesh,12.,DIM);
                                                let label=outliner_name(ui, type_x, egui::Label::new(&title).sense(Sense::click()));
                                                #[cfg(test)]
                                                ctx.data_mut(|d|d.insert_temp(egui::Id::new(("test-outliner-proxy",i,cell)),label.rect));
                                                align_outliner_type(ui, type_x);
                                                let kind=ui.add(egui::Label::new(RichText::new("LandscapeStreamingProxy").color(DIM)).truncate().sense(Sense::click()));
                                                if label.clicked() || kind.clicked() { select_proxy=Some((i,cell)); }
                                                label.on_hover_text(&title);
                                            });
                                        }
                                    }
                                }
                                if let Some((i,cell)) = select_proxy {
                                    self.select_actor(i);
                                    self.chrome.landscape_proxy=Some((i,cell));
                                } else if let Some(i) = select {
                                    let ctrl = ctx.input(|input| input.modifiers.command);
                                    let mut marked = if ctrl { self.chrome.group_selection.clone() } else { Default::default() };
                                    if ctrl {
                                        if marked.is_empty() {
                                            if let Some(previous) = self.selected_actor { marked.insert(previous); }
                                        }
                                        if !marked.remove(&i) { marked.insert(i); }
                                    }
                                    self.select_actor(i);
                                    self.chrome.group_selection = marked;
                                }
                                if let Some(action) = action { self.apply_outliner(action); }
                            }
                            // Put the hit area below the rows, not behind them, so
                            // row controls, disclosure arrows and context clicks win.
                            let blank = height - (ui.cursor().top() - rows_top);
                            if blank > 0. {
                                let (_, hit) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), blank), Sense::click());
                                #[cfg(test)]
                                record(ui, "test-outliner-blank", &hit);
                                if hit.clicked_by(egui::PointerButton::Primary) {
                                    self.clear_scene_selection();
                                }
                            }
                        });
                });
                self.outliner_rename_ui(ui);
                let n = self.project.actors.len();
                strip(ui, COLUMN, OUTLINER_COUNT, |ui| {
                    let total = format!("{n} actor{}", if n == 1 { "" } else { "s" });
                    let detail = if self.selected_actor.is_some() || self.chrome.hlod_selected.is_some() {
                        "1 selected".to_owned()
                    } else {
                        format!("{n} loaded")
                    };
                    ui.label(format!("{total} ({detail})"));
                });
        });
    }

    pub(super) fn details_locked_actor(&self) -> Option<usize> {
        self.chrome.details_lock.filter(|&i| i < self.project.actors.len())
    }

    pub(super) fn clear_details_lock(&mut self) {
        self.chrome.details_lock = None;
    }

    pub(super) fn remap_details_lock_after_removal(&mut self, index: usize) {
        self.chrome.details_lock = self.chrome.details_lock.and_then(|pinned| {
            if pinned == index {
                None
            } else {
                Some(pinned - usize::from(pinned > index))
            }
        });
    }

    fn details_body(&mut self, ui: &mut egui::Ui) {
                strip(ui, STRIP, 25., |ui| {
                    if tab(ui, "Details", !self.chrome.world).clicked() {
                        self.chrome.world = false;
                    }
                    let r = tab(ui, "World Settings", self.chrome.world);
                    record(ui, "test-workspace-world", &r);
                    if r.clicked() {
                        self.chrome.world = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.chrome.details_floating { "Dock" } else { "Undock" };
                        if ui.small_button(label).clicked() {
                            self.chrome.details_floating = !self.chrome.details_floating;
                        }
                        if !self.chrome.world {
                            let current = self.details_locked_actor();
                            let selectable = self.selected_actor.filter(|_| {
                                self.selected_landscape_proxy().is_none()
                            });
                            let button = ui.add_enabled(
                                current.is_some() || selectable.is_some(),
                                egui::Button::new(if current.is_some() { "Unlock" } else { "Lock" })
                                    .selected(current.is_some()),
                            ).on_hover_text("Keep inspecting this actor while selecting others.");
                            record(ui, "test-details-lock", &button);
                            if button.clicked() {
                                self.chrome.details_lock = if current.is_some() { None } else { selectable };
                            }
                        }
                    });
                });
                egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
                    if self.chrome.world {
                        self.world_settings_details(ui);
                    } else {
                        self.actor_details(ui);
                    }
                });
    }

    pub(super) fn workspace_error_messages(&self) -> Vec<String> {
        self.chrome.log.iter().filter(|(ok, _)| !ok).map(|(_, message)| message.clone()).collect()
    }

    pub(super) fn status_bar(&mut self, ctx: &egui::Context) -> Rect {
        if self.chrome.last.as_ref() != Some(&self.status) {
            self.chrome.last = Some(self.status.clone());
            self.chrome.log.push_back(self.status.clone());
            if self.chrome.log.len() > 100 {
                self.chrome.log.pop_front();
            }
        }
        let r = egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(TOOL))
            .show(ctx, |ui| {
                strip(ui, TOOL, 29., |ui| {
                    let drawer = tool(ui, Icon::Drawer, "Content Drawer", true)
                        .on_hover_text(self.shortcut_display(super::commands::Action::Drawer));
                    record(ui, "test-toggle-drawer", &drawer);
                    if drawer.clicked() {
                        self.toggle_drawer();
                    }
                    ui.separator();
                    let r = ui.selectable_label(self.chrome.log_open, "Output Log");
                    record(ui, "test-workspace-log", &r);
                    if r.clicked() {
                        self.chrome.log_open = !self.chrome.log_open;
                    }
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        glyph(ui, Icon::Save, 14., DIM);
                        ui.label(if self.has_unsaved_changes() { "Unsaved" } else { "All Saved" });
                        ui.separator();
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.status.1).color(if self.status.0 {
                                    DIM
                                } else {
                                    ERROR
                                }),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&self.status.1);
                    });
                });
            });
        if self.chrome.log_open {
            let draw_log = |ui: &mut egui::Ui, floating: &mut bool| {
                ui.horizontal(|ui| {
                    ui.strong("Output Log");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(if *floating { "Dock" } else { "Undock" }).clicked() {
                            *floating = !*floating;
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for (ok, msg) in &self.chrome.log {
                            ui.label(RichText::new(msg).monospace().color(if *ok {
                                TEXT
                            } else {
                                ERROR
                            }));
                        }
                    });
            };
            if self.chrome.log_floating {
                let mut open = self.chrome.log_open;
                let mut floating = self.chrome.log_floating;
                egui::Window::new("Output Log")
                    .id(egui::Id::new("floating-output-log"))
                    .default_size([560., 220.])
                    .min_size([260., 120.])
                    .resizable(true)
                    .collapsible(false)
                    .open(&mut open)
                    .frame(surface(PANEL, 6))
                    .show(ctx, |ui| draw_log(ui, &mut floating));
                self.chrome.log_open = open;
                self.chrome.log_floating = floating;
            } else {
                egui::TopBottomPanel::bottom("workspace_log")
                    .resizable(true)
                    .default_height(110.)
                    .show(ctx, |ui| draw_log(ui, &mut self.chrome.log_floating));
            }
        }
        r.response.rect
    }
}

fn snap_menu(
    ui: &mut egui::Ui,
    symbol: Icon,
    name: &'static str,
    compact: bool,
    enabled: &mut bool,
    step: &mut f32,
    steps: &[f32],
    suffix: &str,
) {
    snap_toggle(ui, symbol, name, enabled);
    snap_step_menu(ui, &format!("{step}{suffix}"), name, compact, |ui| {
        ui.checkbox(enabled, format!("{name} snapping"));
        ui.separator();
        for &v in steps {
            let option = ui.selectable_value(step, v, format!("{v}{suffix}"));
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-snap-value", name, v.to_bits())), option.rect));
            if option.clicked() {
                ui.close_menu();
            }
        }
    });
}

fn snap_toggle(ui: &mut egui::Ui, icon: Icon, name: &'static str, enabled: &mut bool) {
    let label = format!("{name} snapping: {} (click to toggle)", if *enabled { "On" } else { "Off" });
    let r = shell_icon(ui, icon, &label, true, Some(*enabled), DIM, 22.);
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-snap-toggle", name)), r.rect));
    if r.clicked() { *enabled = !*enabled; }
}

fn snap_step_menu(
    ui: &mut egui::Ui,
    value: &str,
    name: &'static str,
    compact: bool,
    menu: impl FnOnce(&mut egui::Ui),
) {
    let r = ui.menu_button(if compact { "    ".into() } else { format!("{value}    ") }, menu)
        .response.on_hover_text(format!("{name} snap increment: {value}"));
    triangle(ui, egui::pos2(r.rect.right() - 7., r.rect.center().y), false, DIM);
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-snap-step", name)), r.rect));
}

fn record(_ui: &egui::Ui, _name: &'static str, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_name), _r.rect));
}

const HLOD_CELL_SIZE: f32 = 64.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GridCell(pub(super) [i32; 2]);

impl GridCell {
    pub(super) fn at(position: Vec3) -> Self {
        Self([
            (position.x / HLOD_CELL_SIZE).floor() as i32,
            (position.z / HLOD_CELL_SIZE).floor() as i32,
        ])
    }

    pub(super) fn center(self) -> Vec3 {
        let [x, z] = self.0;
        Vec3::new(
            (x as f32 + 0.5) * HLOD_CELL_SIZE,
            0.,
            (z as f32 + 0.5) * HLOD_CELL_SIZE,
        )
    }

    pub(super) fn label(self) -> String {
        let [x, y] = self.0;
        format!("HLOD0_Instancing/OpenWorld_MainGrid_L0_X{x}_Y{y}_Z0")
    }
}

impl Editor {
    pub(super) fn hlod_cells(&self) -> std::collections::BTreeMap<[i32; 2], usize> {
        let mut cells = std::collections::BTreeMap::new();
        let Some((actor, record)) = self
            .project
            .terrain_actor()
            .zip(self.project.terrain_record())
        else {
            return cells;
        };
        let pose = self.project.actors[actor].transform();
        let [columns, rows] = record.component_counts();
        for x in 0..columns {
            for z in 0..rows {
                if record.component_enabled(x, z) {
                    let center = record.component_center(x, z);
                    let y = self
                        .project
                        .terrain_local_height(center.x, center.y)
                        .unwrap_or(0.);
                    let cell =
                        GridCell::at(pose.transform_point3(Vec3::new(center.x, y, center.y)));
                    *cells.entry(cell.0).or_default() += 1;
                }
            }
        }
        cells
    }

    fn hlod_rows(&mut self, ui: &mut egui::Ui, type_x: f32, filter: &str) {
        let cells = self.hlod_cells();
        if cells.is_empty() {
            return;
        }
        let searching = !filter.is_empty();
        let children = cells
            .keys()
            .copied()
            .filter(|&cell| {
                !searching
                    || "worldpartitionhlod".contains(filter)
                    || GridCell(cell).label().to_lowercase().contains(filter)
            })
            .collect::<Vec<_>>();
        if children.is_empty() {
            return;
        }
        for (depth, title, open) in [
            (9., "HLOD", &mut self.chrome.hlod_open),
            (24., "HLOD0_Instancing", &mut self.chrome.hlod_layer_open),
        ] {
            strip(ui, C::from_gray(28), 18., |ui| {
                ui.add_space(depth);
                let toggle = ui.add(
                    egui::Button::new("")
                        .min_size(egui::vec2(16., 17.))
                        .frame(false),
                );
                triangle(ui, toggle.rect.center(), !*open && !searching, DIM);
                glyph(ui, Icon::Folder, 13., C::from_rgb(202, 167, 106));
                let label = outliner_name(ui, type_x, egui::Label::new(title).sense(Sense::click()));
                align_outliner_type(ui, type_x);
                ui.add(egui::Label::new(RichText::new("Folder").color(DIM)).truncate());
                if toggle.clicked() || label.clicked() {
                    *open = !*open;
                }
            });
            if !*open && !searching {
                return;
            }
        }
        for (index, cell) in children.into_iter().enumerate() {
            let title = GridCell(cell).label();
            let fill = if self.chrome.hlod_selected == Some(cell) {
                C::from_rgb(0, 102, 204)
            } else {
                C::from_gray(if index % 2 == 0 { 26 } else { 22 })
            };
            strip(ui, fill, 21., |ui| {
                ui.add_space(51.);
                glyph(ui, Icon::Mesh, 12., DIM);
                let label = outliner_name(ui, type_x, egui::Label::new(&title).sense(Sense::click()));
                align_outliner_type(ui, type_x);
                let kind = ui.add(
                    egui::Label::new(RichText::new("WorldPartitionHLOD").color(DIM))
                        .truncate()
                        .sense(Sense::click()),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("test-hlod-row", cell)), label.rect)
                });
                if label.clicked() || kind.clicked() {
                    self.selected_actor = None;
                    self.selected_asset = None;
                    self.pose_draft = None;
                    self.chrome.landscape_proxy = None;
                    self.chrome.hlod_selected = Some(cell);
                    self.chrome.folder_selected = None;
                    self.chrome.group_selection.clear();
                    self.chrome.world = false;
                }
                label.on_hover_text(title);
            });
        }
    }

    pub(super) fn hlod_details(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(cell) = self.chrome.hlod_selected else {
            return false;
        };
        let Some(count) = self.hlod_cells().get(&cell).copied() else {
            self.chrome.hlod_selected = None;
            return false;
        };
        let cell = GridCell(cell);
        ui.horizontal(|ui| {
            glyph(ui, Icon::Mesh, 13., DIM);
            ui.add(egui::Label::new(RichText::new(cell.label()).strong()).truncate());
        });
        ui.horizontal(|ui| {
            for (i, name) in ["General", "Streaming", "All"].into_iter().enumerate() {
                ui.selectable_value(&mut self.chrome.hlod_page, i as u8, name);
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("hlod-details")
            .show(ui, |ui| {
                if self.chrome.hlod_page != 1 {
                    let c = cell.center();
                    egui::CollapsingHeader::new("Grid Cell")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.label(format!(
                                "Grid coordinates: X {}   Y {}   Z 0",
                                cell.0[0], cell.0[1]
                            ));
                            ui.label(format!("World center: X {:.1}   Z {:.1}", c.x, c.z));
                            ui.label(format!(
                                "World bounds: X {:.1} to {:.1}, Z {:.1} to {:.1}",
                                c.x - HLOD_CELL_SIZE / 2.,
                                c.x + HLOD_CELL_SIZE / 2.,
                                c.z - HLOD_CELL_SIZE / 2.,
                                c.z + HLOD_CELL_SIZE / 2.
                            ));
                            ui.label(format!("Cell size: {HLOD_CELL_SIZE:.0} world units"));
                            ui.label(format!("Landscape components assigned by center: {count}"));
                        });
                }
                if self.chrome.hlod_page != 0 {
                    ui.strong("Tools");
                    ui.add_enabled(false, egui::Button::new("Build HLOD"));
                }
                ui.small("Editor grid only. No generated HLOD meshes or runtime streaming.");
            });
        true
    }
}

#[test]
fn hlod_grid_uses_signed_world_coordinates() {
    assert_eq!(
        GridCell::at(Vec3::new(-0.01, 20., -64.01)),
        GridCell([-1, -2])
    );
    assert_eq!(
        GridCell::at(Vec3::new(64., 0., 0.)).label(),
        "HLOD0_Instancing/OpenWorld_MainGrid_L0_X1_Y0_Z0"
    );
    assert_eq!(GridCell([-1, 0]).center(), Vec3::new(-32., 0., 32.));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutlinerNode {
    Folder(u32),
    Actor(usize),
}

enum OutlinerAction {
    Add(u32),
    RenameFolder(u32),
    RenameActor(usize),
    Group(usize),
    Frame(usize),
    Pilot(usize),
    PropertyMatrix(usize),
    Visibility(usize, bool),
    ResetTransform(usize, u8),
    MoveActor(usize, u32),
    Reorder(OutlinerNode, i32),
    Ungroup(u32),
}

fn outliner_parent(actor: &crate::project::Actor) -> u32 {
    actor.outliner_folder.unwrap_or_else(|| {
        u32::from(
            actor
                .scene
                .is_some_and(crate::project::SceneActor::environment_member),
        )
    })
}

impl Workspace {
    pub(super) fn clear_group_selection(&mut self) {
        self.group_selection.clear();
        self.actor_rename = None;
    }
}

impl Editor {
    fn outliner_children(project: &Project, parent: u32) -> Vec<OutlinerNode> {
        let mut rows = Vec::new();
        for f in project
            .outliner_folders
            .iter()
            .filter(|f| f.parent == parent)
        {
            rows.push((f.order, OutlinerNode::Folder(f.id)));
        }
        for (i, a) in project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| outliner_parent(a) == parent)
        {
            rows.push((
                a.outliner_order.unwrap_or(1000 + i as i32),
                OutlinerNode::Actor(i),
            ));
        }
        rows.sort_by_key(|&(order, _)| order);
        // Lighting is built in, even for empty or older levels. The normal
        // Hide Empty Folders filter can still hide it when it has no children.
        (parent == 0)
            .then_some(OutlinerNode::Folder(1))
            .into_iter()
            .chain(rows.into_iter().map(|(_, n)| n))
            .collect()
    }

    fn outliner_rows(&self, filter: &str) -> Vec<(OutlinerNode, usize)> {
        let mut children = std::collections::BTreeMap::<u32, Vec<(i32, OutlinerNode)>>::new();
        for folder in &self.project.outliner_folders {
            children.entry(folder.parent).or_default().push((folder.order, OutlinerNode::Folder(folder.id)));
        }
        for (i, actor) in self.project.actors.iter().enumerate() {
            children.entry(outliner_parent(actor)).or_default()
                .push((actor.outliner_order.unwrap_or(1000 + i as i32), OutlinerNode::Actor(i)));
        }
        for siblings in children.values_mut() { siblings.sort_by_key(|&(order, _)| order); }
        // The built-in Lighting folder always precedes authored root entries.
        children.entry(0).or_default().insert(0, (i32::MIN, OutlinerNode::Folder(1)));
        let names: std::collections::BTreeMap<_, _> = self.project.outliner_folders.iter()
            .map(|folder| (folder.id, folder.name.as_str())).collect();
        fn visit(
            editor: &Editor,
            parent: u32,
            depth: usize,
            filter: &str,
            names: &std::collections::BTreeMap<u32, &str>,
            children: &std::collections::BTreeMap<u32, Vec<(i32, OutlinerNode)>>,
            rows: &mut Vec<(OutlinerNode, usize)>,
        ) -> (bool, bool) {
            let mut has_selected = false;
            let mut matches_search = false;
            for &(_, node) in children.get(&parent).map_or(&[][..], Vec::as_slice) {
                match node {
                    OutlinerNode::Actor(i) => {
                        let shown = !editor.chrome.outliner_only_selected || editor.outliner_actor_visible(i);
                        if shown {
                            rows.push((node, depth));
                            has_selected = true;
                            matches_search |= !filter.is_empty() && matches_actor_search(&editor.project.actors[i], filter);
                        }
                    }
                    OutlinerNode::Folder(id) => {
                        if editor.chrome.outliner_hide_empty && !children.contains_key(&id) { continue; }
                        let start = rows.len();
                        rows.push((node, depth));
                        let open = !filter.is_empty() || editor.chrome.outliner_only_selected
                            || (id == 1 && !editor.chrome.lighting_collapsed)
                            || (id != 1 && !editor.chrome.folder_closed.contains(&id));
                        let (selected, nested_match) = if open {
                            visit(editor, id, depth + 1, filter, names, children, rows)
                        } else { (false, false) };
                        let own_match = !filter.is_empty() && (if id == 1 { "Lighting" } else {
                            names.get(&id).copied().unwrap_or_default()
                        }).to_lowercase().contains(filter);
                        let matched = own_match || nested_match;
                        if editor.chrome.outliner_only_selected && !selected {
                            rows.truncate(start);
                        } else if !filter.is_empty() && !matched {
                            // Preserve actor rows: terrain proxy names are filtered in the painter.
                            rows.remove(start);
                        }
                        has_selected |= selected;
                        matches_search |= matched && (!editor.chrome.outliner_only_selected || selected);
                    }
                }
            }
            (has_selected, matches_search)
        }
        let mut rows = Vec::new();
        visit(self, 0, 0, filter, &names, &children, &mut rows);
        rows
    }

    fn add_outliner_folder(&mut self, parent: u32, rename: bool) -> Option<u32> {
        if self.project.outliner_folders.len() >= 128 {
            return None;
        }
        let mut id = 2;
        while self.project.outliner_folders.iter().any(|f| f.id == id) {
            id += 1;
        }
        let name = (1..).map(|i| format!("NewFolder{i}")).find(|name| {
            !self
                .project
                .outliner_folders
                .iter()
                .any(|f| f.parent == parent && &f.name == name)
        })?;
        self.project
            .outliner_folders
            .push(crate::project::OutlinerFolder {
                id,
                parent,
                name: name.clone(),
                order: 0,
            });
        self.chrome.folder_closed.remove(&id);
        self.chrome.folder_closed.remove(&parent);
        if parent == 1 {
            self.chrome.lighting_collapsed = false;
        }
        self.select_outliner_folder(id);
        if rename {
            self.chrome.folder_rename = Some((id, name));
        }
        self.dirty = true;
        Some(id)
    }

    fn select_outliner_folder(&mut self, id: u32) {
        self.selected_actor = None;
        self.selected_asset = None;
        self.pose_draft = None;
        self.chrome.group_selection.clear();
        self.chrome.hlod_selected = None;
        self.chrome.landscape_proxy = None;
        self.chrome.folder_selected = Some(id);
    }

    fn outliner_folder_row(
        &mut self,
        ui: &mut egui::Ui,
        id: u32,
        depth: usize,
        type_x: f32,
        filter: &str,
        action: &mut Option<OutlinerAction>,
    ) {
        let name = if id == 1 {
            "Lighting".to_owned()
        } else {
            let Some(f) = self.project.outliner_folders.iter().find(|f| f.id == id) else {
                return;
            };
            f.name.clone()
        };
        let closed = if id == 1 {
            self.chrome.lighting_collapsed
        } else {
            self.chrome.folder_closed.contains(&id)
        };
        let fill = if self.chrome.folder_selected == Some(id) {
            C::from_rgb(0, 102, 204)
        } else {
            C::from_gray(28)
        };
        strip(ui, fill, OUTLINER_ROW, |ui| {
            let offset = 9. + depth as f32 * 14.;
            ui.add_space(offset);
            let arrow = ui.add(
                egui::Button::new("")
                    .min_size(egui::vec2(16., 17.))
                    .frame(false),
            );
            triangle(ui, arrow.rect.center(), closed && filter.is_empty() && !self.chrome.outliner_only_selected, DIM);
            glyph(ui, Icon::Folder, 13., C::from_rgb(202, 167, 106));
            let label = outliner_name(ui, type_x, egui::Label::new(&name).sense(Sense::click()));
            align_outliner_type(ui, type_x);
            ui.add(egui::Label::new(RichText::new("Folder").color(DIM)).truncate());
            if label.clicked() {
                self.select_outliner_folder(id);
            }
            if arrow.clicked() || label.double_clicked() || (id == 1 && label.clicked()) {
                if id == 1 {
                    self.chrome.lighting_collapsed = !closed;
                } else if closed {
                    self.chrome.folder_closed.remove(&id);
                } else {
                    self.chrome.folder_closed.insert(id);
                }
            }
            if id == 1 {
                record(ui, "test-outliner-lighting", &label);
            }
            label.context_menu(|ui| {
                if ui.button("Create Sub Folder").clicked() {
                    *action = Some(OutlinerAction::Add(id));
                    ui.close_menu();
                }
                if id > 1 {
                    ui.menu_button("Edit", |ui| {
                        if ui.button("Rename…").clicked() {
                            *action = Some(OutlinerAction::RenameFolder(id));
                            ui.close_menu();
                        }
                    });
                    if ui
                        .button("Ungroup Folder")
                        .on_hover_text("Remove only the folder; keep all contents.")
                        .clicked()
                    {
                        *action = Some(OutlinerAction::Ungroup(id));
                        ui.close_menu();
                    }
                    for (label, delta) in [("Move Up", -1), ("Move Down", 1)] {
                        if ui.button(label).clicked() {
                            *action =
                                Some(OutlinerAction::Reorder(OutlinerNode::Folder(id), delta));
                            ui.close_menu();
                        }
                    }
                }
            });
        });
    }

    fn apply_outliner(&mut self, action: OutlinerAction) {
        match action {
            OutlinerAction::Add(id) => {
                self.add_outliner_folder(id, true);
            }
            OutlinerAction::RenameFolder(id) => {
                if let Some(f) = self.project.outliner_folders.iter().find(|f| f.id == id) {
                    self.chrome.folder_rename = Some((id, f.name.clone()));
                }
            }
            OutlinerAction::RenameActor(i) => {
                self.chrome.actor_rename = Some((i, self.project.actors[i].name.clone()));
            }
            OutlinerAction::Frame(i) => {
                self.select_actor(i);
                self.frame_selection_in_free_view();
            }
            OutlinerAction::Pilot(i) => {
                if self.project.actors.get(i).is_some_and(crate::project::Actor::is_camera) {
                    self.select_actor(i);
                    self.follow_camera_cuts = false;
                    self.pilot_camera = Some(i);
                }
            }
            OutlinerAction::PropertyMatrix(i) => {
                self.open_property_matrix(Some(i));
            }
            OutlinerAction::Visibility(i, visible) => {
                let before = self.history_snapshot();
                self.select_actor(i);
                if self.project.actors[i].visible != visible {
                    self.project.actors[i].visible = visible;
                    self.dirty = true;
                    self.record_edit("Change Actor Visibility", before);
                }
            }
            OutlinerAction::ResetTransform(i, part) => {
                let before = self.history_snapshot();
                self.select_actor(i);
                let actor = &mut self.project.actors[i];
                let original = crate::sequence::Pose::capture(actor);
                match part {
                    0 => actor.position = Vec3::ZERO,
                    1 => actor.rotation = Vec3::ZERO,
                    _ => {
                        actor.scale = 1.;
                        actor.scale_axes = Vec3::ONE;
                    }
                }
                if crate::sequence::Pose::capture(actor) != original {
                    self.dirty = true;
                    self.record_edit("Reset Actor Transform", before);
                }
            }
            OutlinerAction::Group(i) => {
                let mut marked = self.chrome.group_selection.clone();
                if !marked.contains(&i) {
                    marked.clear();
                    marked.insert(i);
                }
                let parent = outliner_parent(&self.project.actors[i]);
                if let Some(id) = self.add_outliner_folder(parent, true) {
                    for index in marked {
                        self.project.actors[index].outliner_folder = Some(id);
                    }
                }
            }
            OutlinerAction::MoveActor(i, id) => {
                let marked = if self.chrome.group_selection.contains(&i) {
                    self.chrome.group_selection.clone()
                } else {
                    std::collections::BTreeSet::from([i])
                };
                for index in marked {
                    self.project.actors[index].outliner_folder = Some(id);
                }
                self.chrome.folder_closed.remove(&id);
                self.dirty = true;
            }
            OutlinerAction::Ungroup(id) => {
                if let Some(i) = self
                    .project
                    .outliner_folders
                    .iter()
                    .position(|f| f.id == id)
                {
                    let parent = self.project.outliner_folders.remove(i).parent;
                    for child in &mut self.project.outliner_folders {
                        if child.parent == id {
                            child.parent = parent;
                        }
                    }
                    for a in &mut self.project.actors {
                        if a.outliner_folder == Some(id) {
                            a.outliner_folder = Some(parent);
                        }
                    }
                    self.chrome.folder_closed.remove(&id);
                    self.chrome.folder_selected = None;
                    self.dirty = true;
                }
            }
            OutlinerAction::Reorder(node, delta) => {
                let parent = match node {
                    OutlinerNode::Folder(id) => self
                        .project
                        .outliner_folders
                        .iter()
                        .find(|f| f.id == id)
                        .map_or(0, |f| f.parent),
                    OutlinerNode::Actor(i) => outliner_parent(&self.project.actors[i]),
                };
                let mut children = Self::outliner_children(&self.project, parent);
                children.retain(|node| *node != OutlinerNode::Folder(1));
                let Some(from) = children.iter().position(|item| *item == node) else {
                    return;
                };
                let to = from as i32 + delta;
                if to < 0 || to as usize >= children.len() {
                    return;
                }
                children.swap(from, to as usize);
                for (rank, child) in children.into_iter().enumerate() {
                    match child {
                        OutlinerNode::Folder(id) => {
                            if let Some(f) = self
                                .project
                                .outliner_folders
                                .iter_mut()
                                .find(|f| f.id == id)
                            {
                                f.order = rank as i32;
                            }
                        }
                        OutlinerNode::Actor(i) => {
                            self.project.actors[i].outliner_order = Some(rank as i32)
                        }
                    }
                }
                self.dirty = true;
            }
        }
    }

    fn outliner_rename_ui(&mut self, ui: &mut egui::Ui) {
        for folder in [true, false] {
            let candidate = if folder {
                self.chrome.folder_rename.as_mut().map(|(_, text)| text)
            } else {
                self.chrome.actor_rename.as_mut().map(|(_, text)| text)
            };
            let Some(text) = candidate else {
                continue;
            };
            let mut save = false;
            let mut cancel = false;
            egui::Window::new(if folder {
                "Rename Folder"
            } else {
                "Rename Actor"
            })
            .id(egui::Id::new(("outliner-rename", folder)))
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let edit = ui.add(egui::TextEdit::singleline(text).char_limit(120));
                save = (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui.button("Rename").clicked();
                cancel = ui.button("Cancel").clicked();
            });
            let name = text.trim().to_owned();
            if !(cancel
                || (save
                    && !name.is_empty()
                    && name.len() <= 120
                    && !name.chars().any(char::is_control)))
            {
                continue;
            }
            if folder {
                if let Some((id, _)) = self.chrome.folder_rename.take() {
                    if !cancel {
                        if let Some(f) = self
                            .project
                            .outliner_folders
                            .iter_mut()
                            .find(|f| f.id == id)
                        {
                            f.name = name;
                            self.dirty = true;
                        }
                    }
                }
            } else if let Some((i, _)) = self.chrome.actor_rename.take() {
                if !cancel
                    && !self
                        .project
                        .actors
                        .iter()
                        .enumerate()
                        .any(|(idx, a)| idx != i && a.name == name)
                {
                    if let Some(a) = self.project.actors.get_mut(i) {
                        a.name = name;
                        self.dirty = true;
                    }
                }
            }
        }
    }

    fn outliner_actor_visible(&self, i: usize) -> bool {
        if self.chrome.outliner_only_selected
            && self.selected_actor != Some(i)
            && !self.chrome.group_selection.contains(&i)
        {
            return false;
        }
        let actor = &self.project.actors[i];
        let mesh = actor.scene.is_none();
        let rig = mesh && self.project.assets[actor.asset].mesh.rig.is_some();
        match self.chrome.outliner_type {
            0 => true,
            1 => false,
            2 => mesh && !rig,
            3 => rig,
            4 => actor
                .scene
                .is_some_and(crate::project::SceneActor::environment_member),
            5 => actor.is_camera(),
            6 => matches!(
                actor.scene,
                Some(crate::project::SceneActor::ParticleEmitter(_))
            ),
            _ => false,
        }
    }

    fn outliner_filters(&mut self, ui: &mut egui::Ui) {
        pict_menu(ui, Icon::Scene, "", TEXT, |ui| {
            ui.set_min_width(200.);
            ui.add(
                egui::TextEdit::singleline(&mut self.chrome.outliner_menu_query)
                    .hint_text("Start typing to search"),
            );
            if ui.button("Reset Filters").clicked() {
                self.chrome.outliner_type = 0;
                self.chrome.outliner_menu_query.clear();
            }
            ui.weak("COMMON FILTERS");
            let query = self.chrome.outliner_menu_query.to_lowercase();
            for (n, label) in [
                (3, "Skeletal Mesh Actor"),
                (2, "Static Mesh Actor"),
                (1, "World Partition HLOD"),
                (4, "Environment"),
                (5, "Cinematic"),
                (6, "FX"),
            ] {
                if label.to_lowercase().contains(&query) {
                    let mut set = self.chrome.outliner_type == n;
                    if ui.checkbox(&mut set, label).changed() {
                        self.chrome.outliner_type = if set { n } else { 0 };
                    }
                }
            }
            if query.is_empty() {
                ui.weak("TYPE FILTERS");
                for label in [
                    "Blueprint",
                    "Level Instance",
                    "Post Process Volume",
                    "Audio",
                    "Basic",
                    "Geometry",
                    "Lights",
                    "Media Plate",
                    "Visual",
                    "Volumes",
                    "World",
                ] {
                    ui.add_enabled(false, egui::Checkbox::new(&mut false, label));
                }
            }
        });
    }

    fn outliner_options(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("⚙", |ui| {
            ui.weak("HIERARCHY");
            if ui.button("Expand All").clicked() {
                self.chrome.collapsed = false;
                self.chrome.lighting_collapsed = false;
                self.chrome.hlod_open = true;
                self.chrome.hlod_layer_open = true;
                self.chrome.folder_closed.clear();
                self.chrome
                    .landscape_expanded
                    .extend(self.project.terrain_actor());
            }
            if ui.button("Collapse All").clicked() {
                self.chrome.lighting_collapsed = true;
                self.chrome.hlod_open = false;
                self.chrome.hlod_layer_open = false;
                self.chrome.folder_closed =
                    self.project.outliner_folders.iter().map(|f| f.id).collect();
                self.chrome.landscape_expanded.clear();
            }
            ui.weak("SHOW");
            ui.checkbox(&mut self.chrome.outliner_only_selected, "Only Selected");
            ui.checkbox(&mut self.chrome.outliner_hide_empty, "Hide Empty Folders");
        });
    }
}

fn preset_distance(p: PreviewQuality) -> Option<f32> {
    [Some(110.), Some(240.), Some(480.), Some(1200.), None][p as usize]
}

#[derive(Clone, Copy)]
pub(super) struct ShowFlags {
    pub(super) atmosphere: bool,
    pub(super) cloud: bool,
    pub(super) fog: bool,
    pub(super) landscape: bool,
    pub(super) static_meshes: bool,
    pub(super) skeletal: bool,
    pub(super) cameras: bool,
    pub(super) particles: bool,
    pub(super) stats: bool,
    pub(super) post: PostShowFlags,
}

#[derive(Clone, Copy)]
pub(super) struct PostShowFlags {
    pub(super) ambient_occlusion: bool,
    pub(super) gi: bool,
    pub(super) ssr: bool,
    pub(super) spot_bounce: bool,
    pub(super) auto_exposure: bool,
    pub(super) color_grading: bool,
    pub(super) tonemapper: bool,
    pub(super) bloom: bool,
    pub(super) lens_dirt: bool,
    pub(super) lens_flare: bool,
    pub(super) depth_of_field: bool,
    pub(super) chromatic_aberration: bool,
    pub(super) lens_distortion: bool,
    pub(super) vignette: bool,
    pub(super) film_grain: bool,
    pub(super) sharpen: bool,
    pub(super) outline: bool,
    pub(super) pixelation: bool,
}

impl Default for PostShowFlags {
    fn default() -> Self {
        Self {
            ambient_occlusion: false,
            gi: true,
            ssr: true,
            spot_bounce: true,
            auto_exposure: true,
            color_grading: true,
            tonemapper: true,
            bloom: true,
            lens_dirt: true,
            lens_flare: true,
            depth_of_field: true,
            chromatic_aberration: true,
            lens_distortion: true,
            vignette: true,
            film_grain: true,
            sharpen: true,
            outline: true,
            pixelation: true,
        }
    }
}

impl PostShowFlags {
    // Both panels edit these same flags, never the camera or project settings.
    fn rows(&mut self) -> [(&'static str, &'static str, &'static str, &mut bool); 18] {
        [
            ("Lighting", "Ambient Occlusion (Experimental)", "test-viewport-show-ssao", &mut self.ambient_occlusion),
            ("Lighting", "Screen-space GI", "test-viewport-show-gi", &mut self.gi),
            ("Lighting", "Reflections (SSR)", "test-viewport-show-ssr", &mut self.ssr),
            ("Lighting", "Spotlight Bounce", "test-viewport-show-spot-bounce", &mut self.spot_bounce),
            ("Color", "Auto Exposure", "test-viewport-show-exposure", &mut self.auto_exposure),
            ("Color", "Color Grading + LUT", "test-viewport-show-color-grading", &mut self.color_grading),
            ("Color", "Tonemapper", "test-viewport-show-tonemapper", &mut self.tonemapper),
            ("Lens", "Bloom", "test-viewport-show-bloom", &mut self.bloom),
            ("Lens", "Lens Dirt (needs Bloom)", "test-viewport-show-dirt", &mut self.lens_dirt),
            ("Lens", "Lens Flare", "test-viewport-show-flare", &mut self.lens_flare),
            ("Lens", "Depth of Field", "test-viewport-show-dof", &mut self.depth_of_field),
            ("Lens", "Chromatic Aberration", "test-viewport-show-aberration", &mut self.chromatic_aberration),
            ("Lens", "Lens Distortion", "test-viewport-show-distortion", &mut self.lens_distortion),
            ("Lens", "Vignette", "test-viewport-show-vignette", &mut self.vignette),
            ("Finish", "Film Grain", "test-viewport-show-grain", &mut self.film_grain),
            ("Finish", "Sharpen", "test-viewport-show-sharpen", &mut self.sharpen),
            ("Finish", "Outline", "test-viewport-show-outline", &mut self.outline),
            ("Finish", "Pixelation", "test-viewport-show-pixelation", &mut self.pixelation),
        ]
    }

    pub(super) fn preview_panel(&mut self, ui: &mut egui::Ui, low: bool) {
        ui.small("Checked effects follow the scene. These switches never change the export.");
        if low {
            ui.weak("Low scalability bypasses the grade. DOF and AO are independent.");
        }
        let reset = ui.small_button("Reset preview switches");
        record(ui, "test-post-reset-preview", &reset);
        if reset.clicked() {
            *self = Self::default();
        }
        let mut rows = self.rows().into_iter().peekable();
        while let Some(&(group, _, _, _)) = rows.peek() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(group);
                while rows.peek().is_some_and(|row| row.0 == group) {
                    let (_, name, id, flag) = rows.next().unwrap();
                    let response = ui.checkbox(flag, name);
                    record(ui, id, &response);
                }
            });
        }
    }

    pub(super) fn apply(self, mut grade: crate::viewport::DisplayGrade) -> crate::viewport::DisplayGrade {
        let default = crate::viewport::DisplayGrade::default();
        if !self.gi { grade.gi = default.gi; }
        if !self.ssr { grade.ssr = default.ssr; }
        if !self.spot_bounce { grade.spot_bounce = default.spot_bounce; }
        if !self.auto_exposure { grade.auto_exposure = default.auto_exposure; }
        if !self.color_grading {
            grade.temperature = default.temperature;
            grade.tint = default.tint;
            grade.contrast = default.contrast;
            grade.saturation = default.saturation;
            grade.gamma = default.gamma;
            grade.lift = default.lift;
            grade.wheel_gamma = default.wheel_gamma;
            grade.gain = default.gain;
            grade.shadows = default.shadows;
            grade.midtones = default.midtones;
            grade.highlights = default.highlights;
            // neutral_lut would also turn off the ACES lookup.
            grade.bypass_custom_lut = true;
        }
        if !self.tonemapper {
            grade.filmic = default.filmic;
            grade.aces_sdr = default.aces_sdr;
            grade.film_toe = default.film_toe;
            grade.film_shoulder = default.film_shoulder;
            grade.film_black_clip = default.film_black_clip;
            grade.film_white_clip = default.film_white_clip;
        }
        if !self.bloom { grade.bloom = default.bloom; }
        if !self.lens_dirt { grade.lens_dirt = default.lens_dirt; }
        if !self.lens_flare { grade.lens_flare = default.lens_flare; }
        if !self.chromatic_aberration { grade.chromatic_aberration = default.chromatic_aberration; }
        if !self.lens_distortion { grade.lens_distortion = default.lens_distortion; }
        if !self.vignette { grade.vignette = default.vignette; }
        if !self.film_grain { grade.film_grain = default.film_grain; }
        if !self.sharpen { grade.sharpen = default.sharpen; }
        if !self.outline { grade.outline = default.outline; }
        if !self.pixelation { grade.pixelation = default.pixelation; }
        grade
    }
}

#[test]
fn post_preview_color_and_film_are_independent() {
    use crate::viewport::DisplayGrade;
    let color = DisplayGrade {
        contrast: 0.8, saturation: 1.2, gamma: 1.1, temperature: 0.3, tint: -0.1,
        lift: [0.2; 3], gain: [1.1; 3], wheel_gamma: 0.7, shadows: [1.2; 3],
        midtones: [0.8; 3], highlights: [0.6; 3], ..Default::default()
    };
    let authored = DisplayGrade {
        aces_sdr: true, filmic: true, film_black_clip: 0.1, film_white_clip: 0.8,
        film_toe: 0.25, film_shoulder: 0.4, ..color
    };
    let mut flags = PostShowFlags::default();
    assert_eq!(flags.apply(authored), authored);
    flags.tonemapper = false;
    assert_eq!(flags.apply(authored), color);
    flags.color_grading = false;
    assert_eq!(flags.apply(authored), DisplayGrade {
        bypass_custom_lut: true, ..Default::default()
    });
    flags.tonemapper = true;
    assert_eq!(flags.apply(authored), DisplayGrade {
        aces_sdr: true, filmic: true, film_black_clip: 0.1, film_white_clip: 0.8,
        film_toe: 0.25, film_shoulder: 0.4, bypass_custom_lut: true, ..Default::default()
    });
}

#[test]
fn post_preview_switches_are_clickable_and_reset_without_changing_the_shot() {
    use crate::viewport::DisplayGrade;
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(330., 780.));
    let frame = |flags: &mut PostShowFlags, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(screen), events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| flags.preview_panel(ui, false));
        });
    };
    let click = |flags: &mut PostShowFlags, id: &'static str| {
        let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id))).unwrap().center();
        assert!(screen.contains(pos), "{id} is off screen");
        for pressed in [true, false] {
            frame(flags, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    let shot = DisplayGrade {
        gi: 0.25, ssr: 0.4, spot_bounce: 0.2, auto_exposure: 0.7, bloom: 0.9,
        lens_dirt: 0.5, lens_flare: 0.1, chromatic_aberration: 0.2, lens_distortion: -0.1,
        vignette: 0.1, film_grain: 0.1, sharpen: 0.7, outline: 0.2, pixelation: 4.,
        edge_aa: true, gi_radius: 21., ..Default::default()
    };
    let mut flags = PostShowFlags::default();
    for _ in 0..3 { frame(&mut flags, vec![]); }
    let ids = flags.rows().map(|(_, _, id, _)| id);
    for id in ids { click(&mut flags, id); }
    assert!(flags.ambient_occlusion && !flags.depth_of_field);
    assert_eq!(flags.apply(shot), DisplayGrade {
        bypass_custom_lut: true, edge_aa: true, gi_radius: 21., ..Default::default()
    });
    click(&mut flags, "test-post-reset-preview");
    assert!(!flags.ambient_occlusion && flags.depth_of_field && flags.tonemapper);
    assert_eq!(flags.apply(shot), shot);
}

impl Default for ShowFlags {
    fn default() -> Self {
        Self {
            atmosphere: true,
            cloud: true,
            fog: true,
            landscape: true,
            static_meshes: true,
            skeletal: true,
            cameras: true,
            particles: true,
            stats: false,
            post: PostShowFlags::default(),
        }
    }
}

const SCALABILITY_WIDTH: f32 = 465.;

// Keep the flyout on the viewport side of the menu. On a narrow window
// use the space below the parent instead of overlapping its choices.
fn scalability_position(screen: Rect, anchor: Rect, parent: Option<Rect>) -> (egui::Align2, Pos2) {
    let left_edge = anchor.left() - 12.;
    if left_edge - screen.left() >= SCALABILITY_WIDTH + 20. {
        let y = anchor.top().min((screen.bottom() - 410.).max(screen.top()));
        (egui::Align2::RIGHT_TOP, egui::pos2(left_edge, y))
    } else {
        let bottom = parent.map_or(anchor.top() + 270., |r| r.bottom().max(anchor.top() + 210.));
        let y = bottom.min((screen.bottom() - 105.).max(screen.top()));
        (egui::Align2::LEFT_TOP, egui::pos2(screen.left() + 4., y))
    }
}

fn scalability_panel(ui: &mut egui::Ui, settings: &mut Performance, ao: &mut bool) {
    ui.set_min_width(SCALABILITY_WIDTH.min((ui.ctx().screen_rect().width() - 24.).max(220.)));
    ui.heading("Scalability Groups");
    ui.horizontal_wrapped(|ui| {
        if ui.button("Default").clicked() {
            let display_px = settings.display_px;
            *settings = Performance {
                display_px,
                ..Default::default()
            };
        }
        for preset in PreviewQuality::ALL {
            if ui
                .selectable_label(settings.preset == preset, preset.label())
                .clicked()
            {
                settings.apply_preset(preset);
            }
        }
        if ui
            .button("Auto")
            .on_hover_text("Choose a render budget from the viewport pixel size.")
            .clicked()
        {
            let [w, h] = settings.display_px.map(u64::from);
            settings.apply_preset(if w * h >= 2_000_000 {
                PreviewQuality::Low
            } else if w * h >= 1_000_000 {
                PreviewQuality::Medium
            } else {
                PreviewQuality::High
            });
        }
    });
    egui::Grid::new("scalability-groups")
        .num_columns(6)
        .striped(true)
        .show(ui, |ui| {
            for (row, label) in [
                "View Distance",
                "Anti-Aliasing",
                "Post Processing",
                "Shadows",
                "Global Illumination",
                "Reflections",
                "Textures",
                "Effects",
                "Foliage",
                "Shading",
                "Landscape",
            ]
            .into_iter()
            .enumerate()
            {
                ui.strong(label);
                for p in PreviewQuality::ALL {
                    let tier = p as u8 + 1;
                    let active = match row {
                        0 => settings.draw_distance == preset_distance(p),
                        1 => settings.aa_tier() == Some(tier),
                        2 => settings.post_quality == p,
                        3 => {
                            if settings.shadow_tier == 0 {
                                tier == 4
                            } else {
                                settings.shadow_tier == tier
                            }
                        }
                        7 => settings.fx_tier == tier || (settings.fx_tier == 0 && tier == 4),
                        9 => settings.material == p.material() && tier < 5,
                        _ => false,
                    };
                    let enabled = match row {
                        0 | 2 | 3 | 7 => true,
                        1 => true,
                        9 => tier < 5,
                        _ => false,
                    };
                    let title = if row == 0 {
                        ["Near", "Medium", "Far", "Epic", "Cinematic"][p as usize]
                    } else {
                        p.label()
                    };
                    let button = ui.add_enabled(enabled, egui::Button::new(title).selected(active));
                    if !enabled {
                        button.clone().on_disabled_hover_text(match row {
                            4 => "Global illumination quality tiers are not implemented. Ambient occlusion below is separate.",
                            5 => "The viewport has sky reflections but no scalable scene-reflection pass.",
                            6 => "Imported mipmaps are used, but this menu cannot set texture residency or a streaming budget.",
                            8 => "Foliage renders at authored density; there is no viewport density scaler.",
                            10 => "Landscape quality tiers require terrain LOD controls.",
                            _ => "Epic is the highest implemented shading tier.",
                        });
                    }
                    if row == 1 {
                        button.clone().on_hover_text([
                            "Off", "Fast spatial edge AA", "FXAA-style spatial AA",
                            "Fast spatial AA + stationary temporal AA",
                            "FXAA-style spatial AA + stationary temporal AA",
                        ][p as usize]);
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(egui::Id::new(("test-scalability-aa", tier)), button.rect)
                        });
                    }
                    if row == 3 {
                        button.clone().on_hover_text(match tier {
                            1 => "Disable viewport shadows",
                            2 => "Single-sample live shadow",
                            3 => "Five-tap live shadow",
                            4 => "Nine-tap live shadow",
                            _ => "2048x2048 live directional depth map with weighted filtering",
                        });
                    }
                    if row == 7 && tier == 5 {
                        button.clone().on_hover_text("Higher cloud sampling with sun-side self-shadowing");
                    }
                    if row == 2 {
                        let variant = Performance { post_quality: p, ..*settings };
                        button.clone().on_hover_text(if variant.bloom_taps() == 0 {
                            "Disable viewport post effects, without changing MP4.".to_owned()
                        } else {
                            match variant.bloom_taps() {
                                4 => "Compact bloom halo.",
                                8 => "Two bloom scales with a moderate halo.",
                                16 => "Two bloom scales with a wider halo.",
                                _ => "Three bloom scales for the widest halo.",
                            }.to_owned() + " MP4 stays unchanged."
                        });
                    }
                    if button.clicked() {
                        match row {
                            0 => settings.draw_distance = preset_distance(p),
                            1 => settings.set_aa_tier(tier),
                            2 => settings.post_quality = p,
                            3 => settings.shadow_tier = tier,
                            7 => settings.fx_tier = tier,
                            9 => settings.material = p.material(),
                            _ => {}
                        }
                    }
                }
                ui.end_row();
            }
        });
    ui.checkbox(ao, "Ambient Occlusion (Experimental)");
    ui.checkbox(&mut settings.monitor, "Monitor Editor Performance");
    if settings.monitor {
        let ms = 1000. * ui.input(|i| i.stable_dt);
        ui.weak(format!("UI frame interval: {ms:.1} ms (not GPU timing)"));
    }
    ui.separator();
    ui.heading("Viewport 3D Resolution");
    let mut percent = settings.percent();
    if ui
        .add(
            egui::Slider::new(&mut percent, 25..=150)
                .text("Screen Percentage")
                .suffix("%"),
        )
        .changed()
    {
        settings.override_percent = Some(percent);
    }
    ui.horizontal_wrapped(|ui| {
        for (name, value) in [
            ("Default", None),
            ("Performance", Some(50)),
            ("Balanced", Some(67)),
            ("Quality", Some(85)),
            ("Native", Some(100)),
        ] {
            if ui.button(name).clicked() {
                settings.override_percent = value;
            }
        }
    });
    ui.weak("Viewport preview only. Disabled tiers do not change the renderer.");
}

impl Editor {
    fn viewport_show_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(216.);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.chrome.show_query)
                .hint_text("Start typing to search"),
        );
        record(ui, "test-viewport-show-search", &search);
        let defaults = ui.button("Use Defaults");
        record(ui, "test-viewport-show-defaults", &defaults);
        if defaults.clicked() {
            self.chrome.show = Default::default();
            self.chrome.performance.temporal_aa = false;
            self.chrome.performance.reprojected_taa=false;
            self.chrome.performance.edge_aa = false;
            self.chrome.performance.fxaa = false;
            self.settings.show_grid = None;
            self.show_actor_icons = true;
            self.show_actor_guides = true;
            self.chrome.show_query.clear();
        }
        let query = self.chrome.show_query.trim().to_lowercase();
        let matches = |name: &str| name.to_lowercase().contains(&query);
        egui::ScrollArea::vertical()
            .id_salt("viewport-show-scroll")
            .max_height(500.)
            .show(ui, |ui| {
                if matches("Viewport Stats") {
                    ui.checkbox(&mut self.chrome.show.stats, "Viewport Stats");
                }
                ui.weak("COMMON SHOW FLAGS");
                let flags = &mut self.chrome.show;
                let mut grid = self.settings.show_grid.unwrap_or(!self.project.outdoor);
                let mut grid_changed = false;
                for (name, value) in [
                    (
                        "Anti-aliasing",
                        Some(&mut self.chrome.performance.temporal_aa),
                    ),
                    ("Atmosphere", Some(&mut flags.atmosphere)),
                    ("BSP", None),
                    ("Cameras", Some(&mut flags.cameras)),
                    ("Cloud", Some(&mut flags.cloud)),
                    ("Collision", None),
                    ("Decals", None),
                    ("Fog", Some(&mut flags.fog)),
                    ("Grid", Some(&mut grid)),
                    ("Hair", None),
                    ("Landscape", Some(&mut flags.landscape)),
                    ("Media Planes", None),
                    ("Navigation", None),
                    ("Particle Sprites", Some(&mut flags.particles)),
                    ("Skeletal Meshes", Some(&mut flags.skeletal)),
                    ("Static Meshes", Some(&mut flags.static_meshes)),
                    ("Translucency", None),
                    ("Widget Components", None),
                ] {
                    if !matches(name) {
                        continue;
                    }
                    if let Some(value) = value {
                        let r = ui.checkbox(value, name);
                        if name == "Grid" {
                            record(ui, "test-viewport-show-grid", &r);
                            if r.changed() {
                                grid_changed = true;
                                ui.close_menu();
                            }
                        }
                    } else {
                        ui.add_enabled(false, egui::Checkbox::new(&mut false, name));
                    }
                }
                if grid_changed {
                    self.settings.show_grid = Some(grid);
                }
                ui.weak("ALL SHOW FLAGS");
                let post = &mut self.chrome.show.post;
                let rows = post.rows();
                let whole_group = matches("Post Processing");
                let visible = |group: &str, name: &str| whole_group || matches(group) || matches(name);
                if rows.iter().any(|(group, name, _, _)| visible(group, name)) {
                    let menu = ui.menu_button("Post Processing", |ui| {
                        ui.set_width(254.);
                        ui.small("Preview only • Export unchanged");
                        if self.chrome.performance.bloom_taps() == 0 {
                            ui.weak("Low bypasses the grade, not DOF or AO.");
                        }
                        egui::ScrollArea::vertical().id_salt("post-show-scroll")
                            .max_height((ui.ctx().screen_rect().height() * 0.55).min(520.))
                            .show(ui, |ui| {
                                let mut last = "";
                                for (group, name, test_id, enabled) in rows {
                                    if !visible(group, name) { continue; }
                                    if last != group {
                                        ui.weak(group);
                                        last = group;
                                    }
                                    let row = ui.checkbox(enabled, name)
                                        .on_hover_text("Preview the effect if configured in the scene. Export is unchanged.");
                                    record(ui, test_id, &row);
                                }
                            });
                    });
                    record(ui, "test-viewport-show-post", &menu.response);
                }
                if matches("Foliage") {
                    ui.add_enabled(false, egui::Button::new("Foliage"));
                }
                if matches("Sprites") || matches("Actor Icons") || matches("Selected Actor Guides")
                {
                    ui.menu_button("Sprites", |ui| {
                        ui.checkbox(&mut self.show_actor_icons, "Actor Icons");
                        ui.checkbox(&mut self.show_actor_guides, "Selected Actor Guides");
                    });
                }
                if matches("Volumes") {
                    ui.add_enabled(false, egui::Button::new("Volumes"));
                }
            });
    }
}

#[test]
fn lighting_is_a_default_outliner_folder_even_in_an_empty_level() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    assert!(project.actors.is_empty());
    assert!(project.outliner_folders.is_empty());
    assert!(matches!(
        Editor::outliner_children(&project, 0).as_slice(),
        [OutlinerNode::Folder(1)]
    ));
    assert!(Editor::outliner_children(&project, 1).is_empty());

    let sun = project.place_scene_actor(
        crate::project::SceneActorKind::DirectionalLight, glam::Vec3::ZERO,
    )?;
    assert!(matches!(
        Editor::outliner_children(&project, 1).as_slice(),
        [OutlinerNode::Actor(i)] if *i == sun
    ));

    project.actors[sun].outliner_folder = Some(0);
    project.save()?;
    let reopened = Project::open(dir.path())?;
    assert!(matches!(
        Editor::outliner_children(&reopened, 0).as_slice(),
        [OutlinerNode::Folder(1), OutlinerNode::Actor(i)] if *i == sun
    ));
    assert!(Editor::outliner_children(&reopened, 1).is_empty());
    Ok(())
}

#[test]
fn outliner_folders_round_trip_without_reindexing_actors() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Folder persistence")?;
    let index = project.create_terrain()?;
    let pose = project.actors[index].transform();
    project
        .outliner_folders
        .push(crate::project::OutlinerFolder {
            id: 2,
            parent: 0,
            name: "Shots".into(),
            order: 4,
        });
    project
        .outliner_folders
        .push(crate::project::OutlinerFolder {
            id: 3,
            parent: 2,
            name: "Foreground".into(),
            order: 0,
        });
    project.actors[index].outliner_folder = Some(3);
    project.actors[index].outliner_order = Some(7);
    project.save()?;
    let restored = Project::open(&project.root)?;
    assert_eq!(restored.terrain_actor(), Some(index));
    assert_eq!(restored.actors[index].transform(), pose);
    assert_eq!(outliner_parent(&restored.actors[index]), 3);
    assert_eq!(restored.actors[index].outliner_order, Some(7));
    assert_eq!(restored.outliner_folders[1].parent, 2);
    assert_eq!(restored.outliner_folders[1].name, "Foreground");
    Ok(())
}

pub(super) fn viewport_cells(area: Rect, layout: u8) -> Vec<Rect> {
    let specs: &[[f32; 4]] = match layout {
        1 => &[[0., 0., 0.5, 1.], [0.5, 0., 1., 1.]],
        2 => &[[0., 0., 1., 0.5], [0., 0.5, 1., 1.]],
        3 => &[[0., 0., 0.64, 1.], [0.64, 0., 1., 0.5], [0.64, 0.5, 1., 1.]],
        4 => &[[0.36, 0., 1., 1.], [0., 0., 0.36, 0.5], [0., 0.5, 0.36, 1.]],
        5 => &[[0., 0., 1., 0.64], [0., 0.64, 0.5, 1.], [0.5, 0.64, 1., 1.]],
        6 => &[[0., 0.36, 1., 1.], [0., 0., 0.5, 0.36], [0.5, 0., 1., 0.36]],
        7 => &[
            [0., 0., 0.5, 0.5],
            [0.5, 0., 1., 0.5],
            [0., 0.5, 0.5, 1.],
            [0.5, 0.5, 1., 1.],
        ],
        8 => &[
            [0., 0., 0.64, 1.],
            [0.64, 0., 1., 1. / 3.],
            [0.64, 1. / 3., 1., 2. / 3.],
            [0.64, 2. / 3., 1., 1.],
        ],
        9 => &[
            [0.36, 0., 1., 1.],
            [0., 0., 0.36, 1. / 3.],
            [0., 1. / 3., 0.36, 2. / 3.],
            [0., 2. / 3., 0.36, 1.],
        ],
        10 => &[
            [0., 0., 1., 0.64],
            [0., 0.64, 1. / 3., 1.],
            [1. / 3., 0.64, 2. / 3., 1.],
            [2. / 3., 0.64, 1., 1.],
        ],
        11 => &[
            [0., 0.36, 1., 1.],
            [0., 0., 1. / 3., 0.36],
            [1. / 3., 0., 2. / 3., 0.36],
            [2. / 3., 0., 1., 0.36],
        ],
        _ => return vec![area],
    };
    let pos = |x, y| area.min + egui::vec2(x * area.width(), y * area.height());
    specs
        .iter()
        .map(|&[x, y, r, b]| Rect::from_min_max(pos(x, y), pos(r, b)).shrink(1.5))
        .collect()
}

impl Editor {
    pub(super) fn persist_layout_settings(&mut self) {
        self.settings.active_workspace = Some(self.current_layout_preset());
        if let Err(err) = self
            .settings
            .save(&self.project.root.join("editor-preferences.json"))
        {
            self.status = (false, format!("Layout not saved: {err:#}"));
        }
    }

    fn viewport_sizing_menu(&mut self, ui: &mut egui::Ui) {
        pict_menu(ui, Icon::Scene, "", TEXT, |ui| {
            ui.set_min_width(247.);
            let names = [
                "Single",
                "Side by Side",
                "Stacked",
                "Large Left",
                "Large Right",
                "Large Top",
                "Large Bottom",
                "Quadrants",
                "Large Left + Three",
                "Large Right + Three",
                "Large Top + Three",
                "Large Bottom + Three",
            ];
            for (label, range) in [
                ("ONE PANE", 0..1),
                ("TWO PANES", 1..3),
                ("THREE PANES", 3..7),
                ("FOUR PANES", 7..12),
            ] {
                ui.weak(label);
                ui.horizontal(|ui| {
                    for i in range {
                        let (space, response) =
                            ui.allocate_exact_size(egui::vec2(40., 30.), Sense::click());
                        ui.painter().rect_filled(
                            space,
                            4.,
                            if self.settings.viewport_layout == i {
                                C::from_rgb(0, 103, 207)
                            } else {
                                C::from_gray(45)
                            },
                        );
                        for r in viewport_cells(space.shrink(6.), i) {
                            ui.painter().rect_stroke(
                                r,
                                1.,
                                Stroke::new(1_f32, TEXT),
                                StrokeKind::Inside,
                            );
                        }
                        if response.on_hover_text(names[i as usize]).clicked() {
                            self.settings.viewport_layout = i;
                            self.chrome.immersive = false;
                            self.chrome.aux_zoom = [1.; 3];
                            ui.close_menu();
                        }
                    }
                });
                ui.add_space(6.);
            }
            ui.separator();
            let game_key = self.shortcut_display(super::commands::Action::GameView);
            ui.checkbox(&mut self.game_view, format!("Game View   {game_key}"));
            let shortcut = self.shortcut_display(super::commands::Action::Immersive);
            ui.checkbox(
                &mut self.chrome.immersive,
                format!("Immersive View   {shortcut}"),
            );
            if ui.button("Restore All Viewports").clicked() {
                self.settings.viewport_layout = 0;
                self.chrome.immersive = false;
                self.chrome.aux_zoom = [1.; 3];
                self.set_projection(Projection::Perspective);
                ui.close_menu();
            }
        })
        .response
        .on_hover_text("Viewport-sizing settings");
    }

    pub(super) fn save_layout_preset(&mut self, name: &str, replace: bool) -> anyhow::Result<()> {
        use crate::settings::{valid_layout_name, LayoutPreset, MAX_LAYOUT_PRESETS};
        anyhow::ensure!(valid_layout_name(name), "Enter a layout name");
        let mut draft = self.settings.clone();
        anyhow::ensure!(
            draft.layouts.contains_key(name) == replace,
            "Use Update to replace a saved layout"
        );
        anyhow::ensure!(replace || draft.layouts.len() < MAX_LAYOUT_PRESETS, "Up to {MAX_LAYOUT_PRESETS} layouts per project");
        let preset: LayoutPreset = self.current_layout_preset();
        draft.layouts.insert(name.to_owned(), preset);
        draft.save(&self.project.root.join("editor-preferences.json"))?;
        self.settings = draft;
        Ok(())
    }

    pub(super) fn current_layout_preset(&self) -> crate::settings::LayoutPreset {
        crate::settings::LayoutPreset {
            viewport_layout: self.settings.viewport_layout,
            browser_dock: self.settings.browser_dock,
            browser_visible: self.show_content,
            sidebar_visible: !self.chrome.hide_sidebar,
            outliner_fraction: self.chrome.outliner_fraction,
            panel_sizes: self.chrome.panel_sizes,
            hide_outliner: self.window_ui.hide_outliner,
            hide_details: self.window_ui.hide_details,
            hide_viewport_toolbar: self.window_ui.hide_viewport_toolbar,
            hide_viewport_ui: self.window_ui.hide_viewport_ui,
            world_settings_visible: self.chrome.world,
            sequencer_visible: self.show_sequencer,
            output_log_visible: self.chrome.log_open,
            place_actors_visible: self.add_menu.panel_open,
        }
    }

    pub(super) fn recall_layout_preset(&mut self, preset: crate::settings::LayoutPreset) {
        self.apply_layout_preset(preset);
        self.persist_layout_settings();
    }

    pub(super) fn apply_layout_preset(&mut self, preset: crate::settings::LayoutPreset) {
        self.settings.viewport_layout = preset.viewport_layout;
        self.settings.browser_dock = preset.browser_dock;
        self.show_content = preset.browser_visible;
        self.drawer_open = false;
        self.chrome.hide_sidebar = !preset.sidebar_visible;
        self.chrome.outliner_fraction = preset.outliner_fraction;
        self.chrome.panel_sizes = preset.panel_sizes;
        self.animation_workspace.detached = false;
        self.window_ui.hide_outliner = preset.hide_outliner;
        self.window_ui.hide_details = preset.hide_details;
        self.window_ui.hide_viewport_toolbar = preset.hide_viewport_toolbar;
        self.window_ui.hide_viewport_ui = preset.hide_viewport_ui;
        self.chrome.world = preset.world_settings_visible;
        self.show_sequencer = preset.sequencer_visible;
        self.chrome.log_open = preset.output_log_visible;
        self.add_menu.panel_open = preset.place_actors_visible;
        self.chrome.browser_float = None;
        self.chrome.browser_dragging = false;
        self.chrome.immersive = false;
    }

    #[cfg(test)]
    pub(super) fn layout_window_menu(&mut self, ui: &mut egui::Ui) {
        let menu = ui.menu_button("Layout", |ui| {
            ui.strong("Saved Workspaces");
            let mut load = None;
            for (name, &preset) in &self.settings.layouts {
                let response = ui.button(name);
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-layout-recall", name)), response.rect));
                if response.clicked() {
                    load = Some((name.clone(), preset));
                }
            }
            if let Some((name, preset)) = load {
                self.status = (true, format!("Loaded layout: {name}"));
                self.recall_layout_preset(preset);
                ui.close_menu();
            }
            if self.settings.layouts.is_empty() {
                ui.weak("No saved workspaces");
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.chrome.layout_name)
                    .hint_text("Layout name").desired_width(115.).char_limit(64));
                let name = self.chrome.layout_name.trim().to_owned();
                let existing = self.settings.layouts.contains_key(&name);
                let save = ui.add_enabled(crate::settings::valid_layout_name(&name),
                    egui::Button::new(if existing { "Update" } else { "Save Current" }));
                #[cfg(test)]
                record(ui, "test-layout-save", &save);
                if save.clicked() {
                    self.status = match self.save_layout_preset(&name, existing) {
                        Ok(()) => (true, format!("Saved layout: {name}")),
                        Err(err) => (false, format!("Layout not saved: {err:#}")),
                    };
                    if self.status.0 {
                        self.chrome.layout_name.clear();
                        ui.close_menu();
                    }
                }
            });
            ui.separator();
            let mut sidebar = !self.chrome.hide_sidebar;
            if ui.checkbox(&mut sidebar, "Outliner and Details").changed() {
                self.chrome.hide_sidebar = !sidebar;
            }
            for (label, dock) in [("Dock Content Browser Left", 4), ("Dock Content Browser Right", 5)] {
                if ui.button(label).clicked() {
                    self.show_content = true;
                    self.drawer_open = false;
                    self.set_browser_dock(dock);
                    ui.close_menu();
                }
            }
            if ui.button("Float Content Browser").clicked() {
                self.show_content = true;
                self.drawer_open = false;
                self.set_browser_dock(3);
                ui.close_menu();
            }
            let reset = ui.button("Reset to Default Layout");
            #[cfg(test)]
            record(ui, "test-layout-reset", &reset);
            if reset.clicked() {
                self.chrome.outliner_fraction = None;
                self.chrome.panel_sizes = Default::default();
                self.chrome.hide_sidebar = false;
                self.chrome.immersive = false;
                self.chrome.aux_zoom = [1.; 3];
                self.chrome.browser_float = None;
                self.chrome.browser_dragging = false;
                self.show_content = false;
                self.drawer_open = false;
                self.settings.viewport_layout = 0;
                self.settings.browser_dock = 0;
                self.set_projection(Projection::Perspective);
                self.persist_layout_settings();
                ui.close_menu();
            }
        });
        #[cfg(test)]
        record(ui, "test-layout-menu", &menu.response);
        #[cfg(not(test))]
        let _ = menu;
    }
}


#[test]
#[ignore = "native wgpu adapter required"]
fn workspace_panel_drags_persist_and_keep_the_viewport_usable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let state = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Workspace Resize")?;
    let root = project.root.clone();
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.show_sequencer = true;
    app.drawer_open = false;
    let ctx = egui::Context::default();
    theme(&ctx);
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let draw = |app: &mut Editor, events| {
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1470., 900.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
        textures.borrow_mut().append(output.textures_delta);
        output.shapes
    };
    let settle = |app: &mut Editor| {
        for _ in 0..3 { draw(app, vec![]); }
    };
    let grip = |slot: DockPanel| ctx.data(|d| d.get_temp::<Pos2>(egui::Id::new(("test-dock-grip", slot.key()))))
        .context("dock resize grip");
    let rect = |id: &'static str| ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).context(id);
    let button = |pos, pressed| vec![egui::Event::PointerMoved(pos),
        egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }];
    let drag = |app: &mut Editor, start: Pos2, delta: Vec2| {
        draw(app, vec![egui::Event::PointerMoved(start)]);
        draw(app, button(start, true));
        for fraction in [0.35, 0.67, 1.] {
            draw(app, vec![egui::Event::PointerMoved(start + delta * fraction)]);
        }
        draw(app, vec![]);
        draw(app, button(start + delta, false));
        settle(app);
    };
    settle(&mut app);
    let initial = rect("test-viewport-rect")?;
    let inspector = grip(DockPanel::Inspector)?;
    drag(&mut app, inspector, Vec2::new(-94., 0.));
    let after_width = grip(DockPanel::Inspector)?;
    assert!((after_width.x - inspector.x + 94.).abs() < 5., "{inspector:?} -> {after_width:?}");
    let sequencer = grip(DockPanel::Sequencer)?;
    drag(&mut app, sequencer, Vec2::new(0., -103.));
    let after_height = grip(DockPanel::Sequencer)?;
    assert!((after_height.y - sequencer.y + 103.).abs() < 5., "{sequencer:?} -> {after_height:?}");
    let outliner = rect("test-outliner-divider")?.center();
    drag(&mut app, outliner, Vec2::new(0., 61.));
    assert!((rect("test-outliner-divider")?.center().y - outliner.y - 61.).abs() < 5.);
    let resized = rect("test-viewport-rect")?;
    assert!(resized.width() < initial.width() && resized.height() < initial.height());
    assert!(resized.width() > 820. && resized.height() > 420.);
    assert!(app.chrome.panel_sizes[DockPanel::Inspector as usize].is_some(), "Inspector size not saved");
    assert!(app.chrome.panel_sizes[DockPanel::Sequencer as usize].is_some(), "Sequencer size not saved");

    let title = rect("test-seq-drag-title")?.center();
    drag(&mut app, title, Vec2::new(30., -72.));
    assert!(app.animation_workspace.detached, "Dragging the title floats the timeline");
    let dock = rect("test-seq-dock")?.center();
    draw(&mut app, button(dock, true));
    draw(&mut app, button(dock, false));
    settle(&mut app);
    assert!(!app.animation_workspace.detached && app.show_sequencer);
    assert!(grip(DockPanel::Sequencer)?.distance(after_height) < 3.);

    let saved = app.current_layout_preset();
    app.save_layout_preset("Wide editing", false)?;
    let mut reopened = Editor::from_project(Viewport::new(&state), Project::open(&root)?)?;
    assert_eq!(reopened.current_layout_preset().panel_sizes, saved.panel_sizes);
    assert_eq!(reopened.settings.layouts["Wide editing"].panel_sizes, saved.panel_sizes);
    let outliner = rect("test-outliner-divider")?.center();
    settle(&mut reopened);
    assert!(grip(DockPanel::Inspector)?.distance(after_width) < 3.);
    assert!(grip(DockPanel::Sequencer)?.distance(after_height) < 3.);
    assert!(rect("test-outliner-divider")?.center().distance(outliner) < 3.);
    assert!(!reopened.dirty, "Workspace edits must not dirty the scene");
    if let Some(file) = std::env::var_os("R3D_WORKSPACE_UI_CAPTURE") {
        let shapes = draw(&mut reopened, vec![]);
        super::tests::snapshot(&state, &ctx, shapes, textures.take(), [1470, 900], file)?;
    }
    let mut default_sizes = saved;
    default_sizes.panel_sizes = Default::default();
    default_sizes.outliner_fraction = None;
    reopened.recall_layout_preset(default_sizes);
    settle(&mut reopened);
    assert!(grip(DockPanel::Inspector)?.x > after_width.x + 70.);
    assert!(grip(DockPanel::Sequencer)?.y > after_height.y + 70.);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn named_workspace_can_be_saved_reset_and_recalled_after_reopen() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Layout Studio")?;
    let root = project.root.clone();
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200., 780.))),
            events,
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.layout_window_menu(ui));
        });
    };
    let click = |app: &mut Editor, id| {
        for _ in 0..3 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(id)).unwrap().center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    app.settings.viewport_layout = 7;
    app.settings.browser_dock = 4;
    app.show_content = true;
    app.chrome.hide_sidebar = true;
    app.chrome.outliner_fraction = Some(0.64);
    app.chrome.layout_name = "Animation".into();
    let menu = egui::Id::new("test-layout-menu");
    click(&mut app, menu);
    click(&mut app, egui::Id::new("test-layout-save"));
    assert!(app.settings.layouts.contains_key("Animation"), "{}", app.status.1);
    click(&mut app, menu);
    click(&mut app, egui::Id::new("test-layout-reset"));
    assert_eq!(app.settings.viewport_layout, 0);
    assert!(!app.show_content && app.settings.layouts.contains_key("Animation"));
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(&root)?)?;
    click(&mut app, menu);
    click(&mut app, egui::Id::new(("test-layout-recall", "Animation")));
    assert_eq!(app.settings.viewport_layout, 7);
    assert_eq!(app.settings.browser_dock, 4);
    assert!(app.show_content);
    assert!(app.chrome.hide_sidebar);
    assert_eq!(app.chrome.outliner_fraction, Some(0.64));
    assert!(!app.dirty);
    Ok(())
}

#[test]
fn split_layouts_are_bounded_nonoverlapping_and_ordered() {
    let area = Rect::from_min_size(Pos2::new(10., 20.), egui::vec2(1024., 768.));
    for (layout, count) in [1, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4].into_iter().enumerate() {
        let regions = viewport_cells(area, layout as u8);
        assert_eq!(regions.len(), count);
        for (i, r) in regions.iter().copied().enumerate() {
            assert!(area.contains_rect(r) && r.width() > 0. && r.height() > 0.);
            assert!(!regions[..i].iter().any(|old| old.intersects(r)));
        }
    }
}

fn rotation_increment_menu(ui: &mut egui::Ui, compact: bool, enabled: &mut bool, step: &mut f32) {
    snap_toggle(ui, Icon::AngleSnap, "Rotation", enabled);
    snap_step_menu(ui, &format!("{step}\u{00b0}"), "Rotation", compact, |ui| {
            ui.checkbox(enabled, "Rotation snapping");
            ui.separator();
            ui.columns(2, |columns| {
                for (col, title, items) in [
                    (
                        0,
                        "ROTATION INCREMENT",
                        &[5., 10., 15., 30., 45., 60., 90., 120.][..],
                    ),
                    (1, "DIVISIONS OF 360°", &[2.8125, 5.625, 11.25, 22.5][..]),
                ] {
                    columns[col].set_min_width(135.);
                    columns[col].weak(title);
                    for &value in items {
                        if columns[col]
                            .radio_value(step, value, format!("{value}°"))
                            .clicked()
                        {
                            columns[col].close_menu();
                        }
                    }
                }
            });
    });
}

impl Editor {
    fn transform_tools_menu(&mut self, ui: &mut egui::Ui) {
        pict_menu(ui, Icon::Cursor, "", TEXT, |ui| {
            ui.set_min_width(260.);
            ui.add(
                egui::TextEdit::singleline(&mut self.chrome.transform_query)
                    .hint_text("Start typing to search"),
            );
            let query = self.chrome.transform_query.to_lowercase();
            let show = |s: &str| s.to_lowercase().contains(&query);
            ui.weak("TRANSFORM TOOLS");
            for ((mode, _, _, key), title) in gizmo::Mode::TOOLS.into_iter().zip([
                "Select Mode",
                "Translate Mode",
                "Rotate Mode",
                "Scale Mode",
            ]) {
                if show(title)
                    && ui
                        .radio_value(
                            &mut self.gizmo.mode,
                            mode,
                            format!("{title}    {}", key.name()),
                        )
                        .clicked()
                {
                    ui.close_menu();
                }
            }
            if show("Coordinate System") {
                ui.menu_button("Coordinate System", |ui| {
                    ui.label("● World");
                    ui.add_enabled(false, egui::Button::new("Local"));
                });
            }
            ui.weak("GIZMO");
            if show("Show Transform Gizmo") {
                let mut visible = !self.chrome.gizmo_hidden;
                if ui.checkbox(&mut visible, "Show Transform Gizmo").changed() {
                    self.chrome.gizmo_hidden = !visible;
                }
            }
            if show("Gizmo Scale") {
                ui.horizontal(|ui| {
                    ui.label("Gizmo Scale");
                    let mut scale = self.chrome.gizmo_scale.unwrap_or(1.);
                    if ui
                        .add(
                            egui::DragValue::new(&mut scale)
                                .range(0.5..=2.5)
                                .speed(0.05),
                        )
                        .changed()
                    {
                        self.chrome.gizmo_scale = Some(scale);
                    }
                });
            }
            for label in [
                "Preserve Non-Uniform Scale",
                "Enable Arcball Rotation",
                "Enable Screenspace Rotation",
            ] {
                if show(label) {
                    ui.add_enabled(false, egui::Checkbox::new(&mut false, label));
                }
            }
            ui.weak("SELECTION");
            for label in [
                "Allow Translucent Selection",
                "Allow Group Selection",
                "Marquee Selection",
                "Box Select Occluded Objects",
                "Show Subcomponents",
                "Preselection Highlight",
            ] {
                if show(label) {
                    ui.add_enabled(false, egui::Checkbox::new(&mut false, label));
                }
            }
        })
        .response
        .on_hover_text("Viewport transform tools");
    }

    fn snapping_tools_menu(&mut self, ui: &mut egui::Ui) {
        pict_menu(ui, Icon::Snap, "", TEXT, |ui| {
            ui.weak("SNAPPING");
            ui.checkbox(&mut self.gizmo.surface_snap, "Surface")
                .on_hover_text("Snap dragged actors onto mesh surfaces (or press End to drop onto the surface below).");
            ui.add_enabled_ui(self.gizmo.surface_snap, |ui| {
                ui.checkbox(&mut self.gizmo.surface_align_normal, "Align to Surface Normal");
            });
            ui.checkbox(&mut self.settings.translation_snap, "Location");
            ui.checkbox(&mut self.settings.rotation_snap, "Rotation");
            ui.checkbox(&mut self.settings.scale_snap, "Scale");
            ui.checkbox(&mut self.gizmo.vertex_snap, "Vertex")
                .on_hover_text("Snap to nearby vertices while moving (or hold V while dragging).");
            for label in ["Actor", "Socket", "Planar"] {
                ui.add_enabled(false, egui::Checkbox::new(&mut false, label));
            }
        })
        .response
        .on_hover_text("Viewport snapping settings");
    }
}

#[test]
#[ignore = "native wgpu adapter required"]
fn empty_outliner_and_viewport_clear_selection_without_editing() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Deselect Test")?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let a = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
    let b = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::X)?;
    let folder = app.add_outliner_folder(0, false).unwrap();
    app.select_actor(a);
    app.chrome.group_selection.extend([a, b]);
    assert!(app.save());
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400., 900.))),
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let rect = |id| ctx.data(|d| d.get_temp::<Rect>(id)).unwrap();
    let click = |app: &mut Editor, pos| {
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    let blank = || rect(egui::Id::new("test-outliner-blank")).center();
    click(&mut app, blank());
    assert!(app.selected_actor.is_none() && app.selected_asset.is_none());
    assert!(app.chrome.group_selection.is_empty());
    assert_eq!(app.project.actors.len(), 2);
    assert!(!app.dirty);
    // Row clicks still select, and the blank region can also clear folder selection.
    click(&mut app, rect(egui::Id::new(("test-outliner-actor", b))).center());
    assert_eq!(app.selected_actor, Some(b));
    app.select_outliner_folder(folder);
    click(&mut app, blank());
    assert!(app.chrome.folder_selected.is_none());
    app.select_actor(a);
    app.chrome.group_selection.extend([a, b]);
    let viewport = rect(egui::Id::new("test-viewport-rect"));
    click(&mut app, viewport.left_top() + Vec2::new(30., 45.));
    assert!(app.selected_actor.is_none());
    assert!(app.chrome.group_selection.is_empty() && !app.dirty);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn outliner_context_actions_target_the_row_not_the_previously_selected_actor() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Context Menu")?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let first = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::new(20., 0., 0.))?;
    let second = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::new(-8., 0., 10.))?;
    app.select_actor(first);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let rect = |id| ctx.data(|d| d.get_temp::<Rect>(id)).unwrap();
    let click = |app: &mut Editor, pos, button| {
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button, modifiers: egui::Modifiers::NONE,
            }]);
        }
        for _ in 0..3 { draw(app, vec![]); }
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    app.pilot_camera = Some(first);
    draw(&mut app, vec![]);
    click(&mut app, rect(egui::Id::new(("test-outliner-actor", second))).center(), egui::PointerButton::Secondary);
    let frame = rect(egui::Id::new("test-outliner-frame-selection"));
    click(&mut app, frame.center(), egui::PointerButton::Primary);
    assert_eq!(app.selected_actor, Some(second));
    assert!(app.active_camera_index().is_none());
    app.apply_outliner(OutlinerAction::Visibility(second, false));
    assert!(app.project.actors[first].visible && !app.project.actors[second].visible);
    app.project.actors[second].scale_axes = Vec3::new(2., 3., 4.);
    app.apply_outliner(OutlinerAction::ResetTransform(second, 2));
    assert_eq!(app.project.actors[second].effective_scale(), Vec3::ONE);
    assert_eq!(app.project.actors[second].position, Vec3::new(-8., 0., 10.));
    Ok(())
}

#[test]
fn scalability_prefers_left_and_native_aa_tiers_are_distinct() {
    let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1360., 800.));
    let row = Rect::from_min_size(egui::pos2(950., 160.), egui::vec2(225., 20.));
    let parent = row.expand(8.);
    let (pivot, position) = scalability_position(screen, row, Some(parent));
    assert_eq!(pivot, egui::Align2::RIGHT_TOP);
    assert!(position.x < parent.left());
    let narrow_row = row.translate(egui::vec2(-650., 0.));
    assert_eq!(scalability_position(screen, narrow_row, None).0, egui::Align2::LEFT_TOP);
    let mut settings = Performance::default();
    for preset in PreviewQuality::ALL {
        settings.apply_preset(preset);
        assert_eq!(settings.aa_tier(), Some(1 + preset as u8));
    }
    settings.set_aa_tier(2);
    assert!(settings.edge_aa && !settings.fxaa && !settings.temporal_aa);
    settings.set_aa_tier(3);
    assert!(settings.fxaa && !settings.edge_aa && !settings.temporal_aa);
}

#[test]
fn shadow_presets_select_native_shadow_filter_tiers() {
    let mut performance = Performance::default();
    for preset in PreviewQuality::ALL {
        performance.apply_preset(preset);
        assert_eq!(performance.shadow_tier, 1 + preset as u8);
    }
}

#[test]
#[ignore = "native wgpu adapter required"]
fn only_selected_outliner_reveals_the_selected_actor_ancestors() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::open(dir.path())?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let parent = app.add_outliner_folder(0, false).unwrap();
    let child = app.add_outliner_folder(parent, false).unwrap();
    let unrelated = app.add_outliner_folder(0, false).unwrap();
    let actor = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
    let other = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
    app.project.actors[actor].outliner_folder = Some(child);
    app.project.actors[other].outliner_folder = Some(unrelated);
    app.select_actor(actor);
    app.chrome.folder_closed.extend([parent, child]);
    app.chrome.outliner_only_selected = true;
    let rows = app.outliner_rows("");
    assert_eq!(rows.len(), 3);
    assert!(matches!(rows[0], (OutlinerNode::Folder(id), 0) if id == parent));
    assert!(matches!(rows[1], (OutlinerNode::Folder(id), 1) if id == child));
    assert!(matches!(rows[2], (OutlinerNode::Actor(id), 2) if id == actor));
    app.chrome.outliner_only_selected = false;
    let named = app.project.actors[actor].name.clone();
    app.project.actors[actor].name = "Hero character".to_owned();
    let filtered = app.outliner_rows("hero");
    assert!(filtered.contains(&(OutlinerNode::Folder(parent), 0)));
    assert!(filtered.contains(&(OutlinerNode::Folder(child), 1)));
    assert!(filtered.contains(&(OutlinerNode::Actor(actor), 2)));
    assert!(!filtered.contains(&(OutlinerNode::Folder(unrelated), 0)));
    app.project.actors[actor].name = named;
    let unfiltered = app.outliner_rows("");
    assert!(unfiltered.iter().any(|row| matches!(row, (OutlinerNode::Folder(id), 0) if *id == unrelated)));
    assert!(!unfiltered.iter().any(|row| matches!(row, (OutlinerNode::Actor(id), _) if *id == actor)));
    Ok(())
}


#[test]
#[ignore = "native wgpu adapter required; optional RUST3D_SHELL_PREVIEW writes a screenshot"]
fn shell_toolbar_buttons_and_split_snap_controls_work() -> anyhow::Result<()> {
    use egui::{Event, Modifiers, PointerButton};
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create_with_starter(dir.path(), "Editor Shell", crate::project::Starter::Outdoor)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let size = [1600u32, 900u32];
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let draw = |app: &mut Editor, events| {
        let out = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
        textures.borrow_mut().append(out.textures_delta);
        out.shapes
    };
    let click = |app: &mut Editor, id: egui::Id| {
        draw(app, vec![]);
        draw(app, vec![]);
        let rect: Rect = ctx.data(|d| d.get_temp(id)).unwrap_or_else(|| panic!("Missing widget {id:?}"));
        let pos = rect.center();
        for pressed in [true, false] {
            draw(app, vec![Event::PointerMoved(pos), Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            }]);
        }
    };
    draw(&mut app, vec![]);

    click(&mut app, egui::Id::new("test-toolbar-drawer"));
    assert!(app.drawer_open);
    click(&mut app, egui::Id::new("test-toolbar-drawer"));
    assert!(!app.drawer_open);

    click(&mut app, egui::Id::new("test-toolbar-sequencer"));
    assert!(app.show_sequencer);
    click(&mut app, egui::Id::new("test-workspace-play"));
    assert!(app.transport.playing);
    click(&mut app, egui::Id::new("test-workspace-play"));
    assert!(!app.transport.playing);
    app.transport.seek(30);
    click(&mut app, egui::Id::new("test-workspace-stop"));
    assert_eq!(app.transport.frame(), 0);
    click(&mut app, egui::Id::new("test-toolbar-sequencer"));
    assert!(!app.show_sequencer);

    for name in ["Translation", "Rotation", "Scale"] {
        let state = |app: &Editor| match name {
            "Translation" => app.settings.translation_snap,
            "Rotation" => app.settings.rotation_snap,
            _ => app.settings.scale_snap,
        };
        let before = state(&app);
        click(&mut app, egui::Id::new(("test-snap-toggle", name)));
        assert_eq!(state(&app), !before, "{name} toggle");
        if !state(&app) {
            click(&mut app, egui::Id::new(("test-snap-toggle", name)));
        }
    }
    let before = app.settings.translation_snap;
    click(&mut app, egui::Id::new(("test-snap-step", "Translation")));
    assert_eq!(app.settings.translation_snap, before, "Step menu does not toggle snapping");
    click(&mut app, egui::Id::new(("test-snap-value", "Translation", 25.0f32.to_bits())));
    assert_eq!(app.settings.translation_step, 0.25);
    assert_eq!(app.settings.translation_snap, before);

    let saved = crate::settings::EditorSettings::load(&app.project.root.join("editor-preferences.json"))?;
    assert_eq!(saved.translation_step, 0.25);
    assert!(saved.translation_snap && saved.rotation_snap && saved.scale_snap);

    if let Some(path) = std::env::var_os("RUST3D_SHELL_PREVIEW") {
        let shapes = draw(&mut app, vec![Event::PointerGone]);
        super::tests::snapshot(&gpu, &ctx, shapes, textures.into_inner(), size, path)?;
    }
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn details_lock_follows_the_pinned_actor_not_the_outliner_selection() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Details Lock")?;
    use crate::project::SceneActorKind;
    let a = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
    let b = project.place_scene_actor(SceneActorKind::DirectionalLight, Vec3::X)?;
    project.actors[b].mobility = crate::project::Mobility::Static;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.select_actor(b);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400., 900.))),
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, id| {
        let pos = ctx.data(|d| d.get_temp::<Rect>(id)).unwrap().center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    let inspected = || ctx.data(|d| d.get_temp::<usize>(egui::Id::new("test-details-actor")));
    let lock = egui::Id::new("test-details-lock");
    for _ in 0..3 { draw(&mut app, vec![]); }
    click(&mut app, lock);
    assert_eq!(app.details_locked_actor(), Some(b));
    click(&mut app, egui::Id::new(("test-outliner-actor", a)));
    assert_eq!(app.selected_actor, Some(a));
    assert_eq!(inspected(), Some(b));
    let original_a = app.project.actors[a].mobility;
    click(&mut app, egui::Id::new("test-mobility-movable"));
    assert_eq!(app.project.actors[a].mobility, original_a);
    assert_eq!(app.project.actors[b].mobility, crate::project::Mobility::Movable);
    click(&mut app, lock);
    assert_eq!(inspected(), Some(a));
    app.select_actor(b);
    draw(&mut app, vec![]);
    click(&mut app, lock);
    app.select_actor(a);
    app.remove_selected();
    draw(&mut app, vec![]);
    assert_eq!(app.details_locked_actor(), Some(0));
    assert_eq!(inspected(), Some(0));
    app.select_actor(0);
    app.remove_selected();
    assert_eq!(app.details_locked_actor(), None);
    Ok(())
}
