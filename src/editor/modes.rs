//! UE-style editing modes and lightweight parametric modeling/brush tools.
use super::*;
use std::io::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum EditorMode {
    #[default]
    Selection,
    Landscape,
    Foliage,
    MeshPaint,
    Modeling,
    Fracture,
    BrushEditing,
    Animation,
    Pcg,
}

impl EditorMode {
    const ALL: [Self; 9] = [
        Self::Selection,
        Self::Landscape,
        Self::Foliage,
        Self::MeshPaint,
        Self::Modeling,
        Self::Fracture,
        Self::BrushEditing,
        Self::Animation,
        Self::Pcg,
    ];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Selection => "Selection",
            Self::Landscape => "Landscape",
            Self::Foliage => "Foliage",
            Self::MeshPaint => "Mesh Paint",
            Self::Modeling => "Modeling",
            Self::Fracture => "Fracture",
            Self::BrushEditing => "Brush Editing",
            Self::Animation => "Animation",
            Self::Pcg => "PCG",
        }
    }

    pub(super) fn paint_icon(self, p: &egui::Painter, rect: Rect, color: C) {
        let point = |x: f32, y: f32| rect.min + egui::vec2(x * rect.width(), y * rect.height());
        let stroke = Stroke::new((rect.width() / 11.).max(1.1), color);
        let path = |vertices: &[(f32, f32)]| {
            p.add(egui::Shape::line(
                vertices.iter().map(|&(x, y)| point(x, y)).collect(),
                stroke,
            ));
        };
        match self {
            Self::Selection => paint_glyph(p, rect, Icon::Cursor, color),
            Self::Modeling => paint_glyph(p, rect, Icon::Mesh, color),
            Self::Landscape => {
                path(&[
                    (0.06, 0.78),
                    (0.34, 0.29),
                    (0.50, 0.49),
                    (0.70, 0.16),
                    (0.94, 0.78),
                    (0.06, 0.78),
                ]);
                path(&[(0.60, 0.31), (0.70, 0.41), (0.79, 0.34)]);
            }
            Self::Foliage => {
                path(&[(0.22, 0.92), (0.51, 0.57), (0.70, 0.27)]);
                path(&[
                    (0.51, 0.57),
                    (0.34, 0.51),
                    (0.28, 0.28),
                    (0.49, 0.36),
                    (0.51, 0.57),
                ]);
                path(&[
                    (0.51, 0.57),
                    (0.54, 0.27),
                    (0.80, 0.12),
                    (0.79, 0.38),
                    (0.66, 0.57),
                    (0.51, 0.57),
                ]);
            }
            Self::MeshPaint => {
                path(&[
                    (0.39, 0.61),
                    (0.83, 0.14),
                    (0.92, 0.23),
                    (0.52, 0.74),
                    (0.39, 0.61),
                ]);
                path(&[
                    (0.39, 0.61),
                    (0.22, 0.64),
                    (0.16, 0.82),
                    (0.08, 0.90),
                    (0.35, 0.88),
                    (0.52, 0.74),
                ]);
            }
            Self::Fracture => {
                paint_glyph(p, rect, Icon::Mesh, color);
                path(&[(0.59, 0.12), (0.38, 0.40), (0.62, 0.56), (0.45, 0.85)]);
            }
            Self::BrushEditing => {
                path(&[
                    (0.06, 0.43),
                    (0.39, 0.58),
                    (0.39, 0.92),
                    (0.06, 0.76),
                    (0.06, 0.43),
                    (0.38, 0.25),
                    (0.70, 0.42),
                    (0.39, 0.58),
                ]);
                path(&[(0.39, 0.92), (0.70, 0.75), (0.70, 0.62)]);
                path(&[
                    (0.54, 0.61),
                    (0.82, 0.13),
                    (0.92, 0.20),
                    (0.64, 0.66),
                    (0.54, 0.61),
                ]);
            }
            Self::Animation => {
                p.circle_stroke(point(0.53, 0.20), rect.width() * 0.12, stroke);
                path(&[(0.19, 0.43), (0.49, 0.40), (0.75, 0.33), (0.86, 0.16)]);
                path(&[(0.49, 0.40), (0.51, 0.65), (0.29, 0.89)]);
                path(&[(0.51, 0.65), (0.73, 0.73), (0.84, 0.89)]);
            }
            Self::Pcg => {
                path(&[(0.26, 0.50), (0.67, 0.23)]);
                path(&[(0.26, 0.50), (0.67, 0.77)]);
                for (x, y) in [(0.20, 0.50), (0.74, 0.21), (0.74, 0.79)] {
                    p.rect_filled(
                        Rect::from_center_size(point(x, y), rect.size() * 0.24),
                        1.,
                        color,
                    );
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Modes {
    pub(super) active: EditorMode,
    model: ModelForm,
    modeling_category: ModelingCategory,
    model_tool: Option<crate::modeling::Tool>,
    preview: Option<ModelingPreview>,
    pub(super) components: super::model_components::ModelComponents,
    brush: BrushForm,
    animation_opened_sequencer: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Shape {
    #[default]
    Box,
    Plane,
    Cylinder,
    Cone,
    Sphere,
    Ramp,
    Prism,
    Stairs,
    CameraBody,
    CameraDolly,
    CameraCrane,
}

impl Shape {
    const MODEL: [Self; 11] = [
        Self::Box,
        Self::Plane,
        Self::Cylinder,
        Self::Cone,
        Self::Sphere,
        Self::Ramp,
        Self::Prism,
        Self::Stairs,
        Self::CameraBody,
        Self::CameraDolly,
        Self::CameraCrane,
    ];
    const BRUSH: [Self; 3] = [Self::Box, Self::Ramp, Self::Prism];

    fn label(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Plane => "Plane",
            Self::Cylinder => "Cylinder",
            Self::Cone => "Cone",
            Self::Sphere => "Sphere",
            Self::Ramp => "Ramp",
            Self::Prism => "Triangular Prism",
            Self::Stairs => "Straight Stairs",
            Self::CameraBody => "Film Camera Prop",
            Self::CameraDolly => "Camera Dolly Prop",
            Self::CameraCrane => "Camera Crane Prop",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ModelingCategory {
    Faves,
    #[default]
    Create,
    XForm,
    Model,
    Mesh,
    Uvs,
}

impl ModelingCategory {
    const ALL: [Self; 6] = [
        Self::Faves,
        Self::Create,
        Self::XForm,
        Self::Model,
        Self::Mesh,
        Self::Uvs,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Faves => "Faves",
            Self::Create => "Create",
            Self::XForm => "XForm",
            Self::Model => "Model",
            Self::Mesh => "Mesh",
            Self::Uvs => "UVs",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Faves => Icon::Focus,
            Self::Create => Icon::Add,
            Self::XForm => Icon::Move,
            Self::Model | Self::Mesh => Icon::Mesh,
            Self::Uvs => Icon::Scale,
        }
    }
    fn tools(self) -> &'static [crate::modeling::Tool] {
        use crate::modeling::Tool::*;
        match self {
            Self::Faves => &[CenterPivot, MirrorX, Subdivide, SmoothNormals, PlanarUvY],
            Self::Create => &[],
            Self::XForm => &[CenterPivot, GroundPivot, RotateX, RotateY, RotateZ],
            Self::Model => &[
                MirrorX, MirrorY, MirrorZ, FlipFaces, PlaneCutX, PlaneCutY, PlaneCutZ,
            ],
            Self::Mesh => &[Subdivide, FlatNormals, SmoothNormals, RemoveDegenerates],
            Self::Uvs => &[PlanarUvX, PlanarUvY, PlanarUvZ],
        }
    }
}

fn modeling_category_button(ui: &mut egui::Ui, category: ModelingCategory, selected: bool) -> egui::Response {
    const PAD: f32 = 7.;
    const ICON: f32 = 12.;
    const GAP: f32 = 6.;
    let label = ui.painter().layout_no_wrap(
        category.label().to_owned(),
        egui::FontId::proportional(12.),
        TEXT,
    );
    let width = (PAD * 2. + ICON + GAP + label.size().x).max(65.);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(
        egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, category.label(),
    ));
    let visuals = ui.style().interact(&response);
    ui.painter().rect_filled(rect, 3., if selected { BLUE } else if response.hovered() { visuals.bg_fill } else { TOOL });
    if response.has_focus() {
        ui.painter().rect_stroke(rect, 3., visuals.fg_stroke, egui::StrokeKind::Inside);
    }
    let icon_rect = Rect::from_center_size(
        rect.left_center() + egui::vec2(PAD + ICON * 0.5, 0.),
        Vec2::splat(ICON),
    );
    paint_glyph(ui.painter(), icon_rect, category.icon(), TEXT);
    let text_rect = Rect::from_min_size(
        rect.left_center() + egui::vec2(PAD + ICON + GAP, -label.size().y * 0.5),
        label.size(),
    );
    ui.painter().galley(text_rect.min, label, TEXT);
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new(("test-model-category-layout", category.label())), (rect, icon_rect, text_rect));
    });
    mode_test_rect(ui, ("test-model-category", category.label()), &response);
    response
}

impl Modes {
    pub(super) fn has_modeling_preview(&self) -> bool { self.preview.is_some() }

    pub(super) fn preview_mesh_for(&self, index: usize) -> Option<(&crate::viewport::GpuMesh, Vec3)> {
        self.preview.as_ref()
            .filter(|preview| preview.actor == index)
            .map(|preview| (&preview.gpu, preview.delta))
    }
}

struct ModelingPreview {
    actor: usize,
    asset: usize,
    revision: u64,
    actor_state: Vec<u8>,
    tool: crate::modeling::Tool,
    cut: Option<CutAdjustment>,
    extrusion: Option<ExtrudeAdjustment>,
    mesh: crate::mesh::Mesh,
    gpu: crate::viewport::GpuMesh,
    delta: Vec3,
}

struct CutAdjustment {
    position: f32,
    range: [f32; 2],
    error: Option<String>,
}

struct ExtrudeAdjustment {
    seed: usize,
    distance: f32,
    region: crate::modeling::FaceRegionStats,
    error: Option<String>,
}

struct ModelForm {
    shape: Shape,
    size: Vec3,
    sides: u32,
    steps: u32,
}

impl Default for ModelForm {
    fn default() -> Self {
        Self {
            shape: Shape::Box,
            size: Vec3::splat(2.),
            sides: 24,
            steps: 8,
        }
    }
}

struct BrushForm {
    shape: Shape,
    size: Vec3,
}

impl Default for BrushForm {
    fn default() -> Self {
        Self {
            shape: Shape::Box,
            size: Vec3::new(4., 2., 3.),
        }
    }
}

impl Editor {
    fn set_mode(&mut self, mode: EditorMode) {
        if self.modes.active == mode || self.gizmo_active() {
            return;
        }
        if self.modes.active == EditorMode::Animation
            && self.modes.animation_opened_sequencer
            && self.show_sequencer
        {
            self.toggle_sequencer();
        }
        self.cancel_modeling_preview();
        self.modes.active = mode;
        self.gizmo.fk_user_choice = None;
        self.update_auto_rig_gizmos();
        self.modes.animation_opened_sequencer =
            mode == EditorMode::Animation && !self.show_sequencer;
        if self.modes.animation_opened_sequencer {
            self.toggle_sequencer();
        }
    }

    pub(super) fn mode_shortcuts(&mut self, ctx: &egui::Context) {
        if self.gizmo_active() {
            return;
        }
        use egui::Key::*;
        let switches = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
        let selected = ctx.input_mut(|input| {
            let mut selected = None;
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } = event
                {
                    if modifiers.matches_exact(egui::Modifiers::SHIFT) {
                        if let Some(i) = switches.iter().position(|wanted| wanted == key) {
                            selected = Some(EditorMode::ALL[i]);
                            return false;
                        }
                    }
                }
                true
            });
            selected
        });
        if let Some(mode) = selected {
            self.set_mode(mode);
        }
    }

    pub(super) fn mode_menu_contents(&mut self, ui: &mut egui::Ui) {
        ui.set_width(234.);
        ui.spacing_mut().item_spacing.y = 4.;
        for (i, mode) in EditorMode::ALL.into_iter().enumerate() {
            let selected = self.modes.active == mode;
            let (rect, r) = ui.allocate_exact_size(Vec2::new(234., 26.), Sense::click());
            let color = if selected || r.hovered() {
                TEXT
            } else {
                C::from_gray(197)
            };
            let keyboard = format!("Shift+{}", i + 1);
            r.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    true,
                    selected,
                    format!("{} ({keyboard})", mode.name()),
                )
            });
            if selected || r.hovered() {
                ui.painter()
                    .rect_filled(rect, 2., if selected { BLUE } else { TOOL });
            }
            mode.paint_icon(
                ui.painter(),
                Rect::from_center_size(
                    Pos2::new(rect.left() + 13., rect.center().y),
                    Vec2::splat(15.),
                ),
                color,
            );
            ui.painter().text(
                rect.left_center() + egui::vec2(29., 0.),
                egui::Align2::LEFT_CENTER,
                mode.name(),
                egui::FontId::proportional(13.),
                color,
            );
            ui.painter().text(
                rect.right_center() - egui::vec2(7., 0.),
                egui::Align2::RIGHT_CENTER,
                &keyboard,
                egui::FontId::proportional(12.),
                if selected { TEXT } else { DIM },
            );
            mode_test_rect(ui, ("test-mode-row", mode.name()), &r);
            if r.clicked() {
                self.set_mode(mode);
                ui.close_menu();
            }
        }
    }

    pub(super) fn draw_modes(&mut self, ctx: &egui::Context) {
        let mode = self.modes.active;
        if mode == EditorMode::Selection {
            return;
        }
        egui::SidePanel::left("editor_mode_tools")
            .default_width(216.)
            .width_range(184. ..=340.)
            .frame(surface(PANEL, 5))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(15.), Sense::hover());
                    mode.paint_icon(ui.painter(), rect, TEXT);
                    ui.label(RichText::new(mode.name()).strong().size(14.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text("Return to Selection (Shift+1)")
                            .clicked()
                        {
                            self.set_mode(EditorMode::Selection);
                        }
                    });
                });
                ui.separator();
                if mode == EditorMode::Animation {
                    self.animation_panel(ui);
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(mode.name())
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match mode {
                            EditorMode::Selection => {}
                            EditorMode::Landscape => self.terrain_panel(ui),
                            EditorMode::Foliage => self.foliage_panel(ui),
                            EditorMode::MeshPaint => self.mesh_paint_panel(ui),
                            EditorMode::Modeling => self.modeling_panel(ui),
                            EditorMode::Fracture => self.fracture_panel(ui),
                            EditorMode::BrushEditing => self.brush_panel(ui),
                            EditorMode::Animation => {}
                            EditorMode::Pcg => self.pcg_panel(ui),
                        }
                    });
            });
    }

    fn modeling_panel(&mut self, ui: &mut egui::Ui) {
        self.modeling_components_ui(ui);
        if ui.available_width() < 250. {
            // On a narrow dock, put categories above tools so descriptions
            // and actions get the full width rather than a squeezed column.
            ui.horizontal_wrapped(|ui| self.modeling_categories(ui));
            ui.add_space(5.);
            ui.separator();
            ui.add_space(3.);
            self.modeling_category_panel(ui);
        } else {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(76.);
                    self.modeling_categories(ui);
                });
                ui.separator();
                ui.vertical(|ui| self.modeling_category_panel(ui));
            });
        }
    }

    fn modeling_categories(&mut self, ui: &mut egui::Ui) {
        for category in ModelingCategory::ALL {
            let selected = self.modes.modeling_category == category;
            let button = modeling_category_button(ui, category, selected);
            if button.clicked() && !selected {
                self.cancel_modeling_preview();
                self.modes.modeling_category = category;
                self.modes.model_tool = None;
            }
        }
    }

    fn modeling_category_panel(&mut self, ui: &mut egui::Ui) {
        self.refresh_modeling_preview();
        if let Some(preview) = &self.modes.preview {
            ui.strong(preview.tool.label());
            if let Some(cut) = &preview.cut {
                let mut position = cut.position;
                let [lo, hi] = cut.range;
                let speed = ((f64::from(hi) - f64::from(lo)) / 160.).max(0.000001);
                ui.label("Local plane position");
                let field = ui.add(
                    egui::DragValue::new(&mut position)
                        .range(lo..=hi)
                        .speed(speed)
                        .max_decimals(6)
                        .suffix(" m"),
                ).on_hover_text("Drag to move the cut plane or click to type a position");
                mode_test_rect(ui, "test-model-cut-position", &field);
                if field.changed() {
                    self.set_modeling_cut_position(position);
                }
                if let Some(error) = self.modes.preview.as_ref()
                    .and_then(|preview| preview.cut.as_ref())
                    .and_then(|cut| cut.error.as_ref())
                {
                    ui.colored_label(ERROR, error);
                    ui.weak("Showing the last valid preview. Move the plane to accept.");
                }
            }
            if let Some(extrusion) = self.modes.preview.as_ref()
                .and_then(|preview| preview.extrusion.as_ref())
            {
                let mut distance = extrusion.distance;
                let region = extrusion.region;
                ui.label(format!("{} connected faces · {} boundary edges",
                    region.triangles, region.boundary_edges));
                if region.closed_sheet { ui.weak("The isolated sheet will become a capped solid."); }
                ui.label("Distance along face normal");
                let size = ui.add(
                    egui::DragValue::new(&mut distance)
                        .range(-10_000.0..=10_000.0)
                        .speed(0.01)
                        .max_decimals(6)
                        .suffix(" m"),
                ).on_hover_text("Drag or enter a local distance. A negative value pushes an attached face inward.");
                mode_test_rect(ui, "test-model-extrude-distance", &size);
                if size.changed() { self.set_modeling_extrude_distance(distance); }
                if let Some(error) = self.modes.preview.as_ref()
                    .and_then(|preview| preview.extrusion.as_ref())
                    .and_then(|extrusion| extrusion.error.as_ref())
                {
                    ui.colored_label(ERROR, error);
                    ui.weak("Showing the last valid preview. Adjust the distance to accept.");
                }
            }
            if let Some(preview) = &self.modes.preview {
                ui.label(format!("{} triangles in preview", preview.mesh.vertices.len() / 3));
            }
            ui.weak("Accept creates a mesh copy. Cancel leaves the project unchanged.");
            self.modeling_preview_actions(ui, false);
            return;
        }
        if self.modes.modeling_category != ModelingCategory::Create {
            let source = self.selected_actor.and_then(|i| {
                let actor = self.project.actors.get(i)?;
                let asset = self.project.assets.get(actor.asset)?;
                (actor.scene.is_none()
                    && asset.builtin.is_none()
                    && !asset.mesh.vertices.is_empty())
                .then_some((i, asset.mesh.vertices.len() / 3))
            });
            let Some((index, triangles)) = source else {
                ui.colored_label(
                    ERROR,
                    "Select an editable mesh actor. Built-in scene assets can’t be edited here.",
                );
                return;
            };
            ui.label(format!("{triangles} triangles"));
            ui.add_space(3.);
            for &tool in self.modes.modeling_category.tools() {
                let selected = self.modes.model_tool == Some(tool);
                let response = ui.add_sized(
                    [ui.available_width(), 24.],
                    egui::Button::new(tool.label()).selected(selected),
                );
                mode_test_rect(ui, ("test-model-tool", tool.label()), &response);
                if response.clicked() {
                    self.modes.model_tool = Some(tool);
                }
            }
            if let Some(tool) = self.modes.model_tool {
                ui.add_space(6.);
                if matches!(
                    tool,
                    crate::modeling::Tool::PlaneCutX
                        | crate::modeling::Tool::PlaneCutY
                        | crate::modeling::Tool::PlaneCutZ
                ) {
                    ui.weak("Keeps geometry on the positive side of a movable local plane; the cut surface stays open.");
                }
                let preview = ui.button("Preview");
                mode_test_rect(ui, "test-model-preview", &preview);
                if preview.clicked() {
                    self.begin_modeling_preview(index, tool);
                }
                ui.weak("Writes a new mesh and switches this actor to it. The source and other actors stay unchanged.");
            }
            return;
        }
        ui.strong("Create primitives");
        let form = &mut self.modes.model;
        shape_buttons(ui, &mut form.shape, &Shape::MODEL);
        dimensions(ui, &mut form.size, form.shape == Shape::Plane);
        if matches!(form.shape, Shape::Cylinder | Shape::Cone | Shape::Sphere) {
            ui.horizontal(|ui| {
                ui.label("Segments");
                ui.add(egui::DragValue::new(&mut form.sides).range(8..=64));
            });
        } else if form.shape == Shape::Stairs {
            ui.horizontal(|ui| {
                ui.label("Steps");
                ui.add(egui::DragValue::new(&mut form.steps).range(2..=32));
            });
        }
        ui.separator();
        let r = ui.button("Create and Place").on_hover_text(
            "Create a mesh asset in project Content and place it at the center of the view.",
        );
        mode_test_rect(ui, "test-mode-create", &r);
        if r.clicked() {
            self.author_mesh(
                self.modes.model.shape,
                self.modes.model.size,
                if self.modes.model.shape == Shape::Stairs { self.modes.model.steps } else { self.modes.model.sides },
                false,
                None,
            );
        }
        ui.add_space(6.);
        ui.weak("Creates a mesh asset and places an editable actor.");
    }

    pub(super) fn begin_modeling_preview(&mut self, index: usize, tool: crate::modeling::Tool) {
        self.begin_modeling_operation(index, tool, None);
    }

    pub(super) fn begin_modeling_face_extrude(&mut self, index: usize, seed: usize) {
        self.begin_modeling_operation(index, crate::modeling::Tool::ExtrudeFaceRegion, Some(seed));
    }

    fn begin_modeling_operation(&mut self, index: usize, tool: crate::modeling::Tool, face_seed: Option<usize>) {
        self.modes.preview = None;
        let result = (|| -> anyhow::Result<ModelingPreview> {
            use anyhow::Context;
            anyhow::ensure!(self.modes.active == EditorMode::Modeling
                && self.selected_actor == Some(index), "Select a mesh in Modeling mode");
            let actor = self
                .project
                .actors
                .get(index)
                .context("Select a mesh actor")?;
            let asset = self
                .project
                .assets
                .get(actor.asset)
                .context("Mesh asset not found")?;
            anyhow::ensure!(
                actor.scene.is_none() && asset.builtin.is_none(),
                "Built-in meshes cannot be modified"
            );
            anyhow::ensure!(asset.mesh.rig.is_none(), "Modeling preview supports static meshes only");
            let cut = crate::modeling::cut_position_range(&asset.mesh, tool).map(|range| {
                let [lo, hi] = range;
                let midpoint = lo * 0.5 + hi * 0.5;
                let position = if lo <= 0. && 0. < hi { 0. } else { midpoint };
                CutAdjustment { position, range, error: None }
            });
            let (derived, extrusion) = if let Some(seed) = face_seed {
                let distance = 0.25;
                let (mesh, region) = crate::modeling::extrude_face_region(&asset.mesh, seed, distance)?;
                (mesh, Some(ExtrudeAdjustment { seed, distance, region, error: None }))
            } else if let Some(cut) = &cut {
                (crate::modeling::apply_with_cut_offset(&asset.mesh, tool, cut.position)?, None)
            } else {
                (crate::modeling::apply(&asset.mesh, tool)?, None)
            };
            let delta = if matches!(
                tool,
                crate::modeling::Tool::CenterPivot | crate::modeling::Tool::GroundPivot
            ) && !self.project.sequence.tracks.contains_key(&index)
                && !self.project.blueprint.affects_actor(index)
            {
                actor.transform().transform_vector3(
                    Vec3::from_array(asset.mesh.vertices[0].position)
                        - Vec3::from_array(derived.vertices[0].position),
                )
            } else {
                Vec3::ZERO
            };
            anyhow::ensure!(
                (actor.position + delta).abs().max_element() <= 100_000.,
                "New pivot is outside scene bounds"
            );
            let gpu = self.gpu.upload(&derived);
            Ok(ModelingPreview {
                actor: index,
                asset: actor.asset,
                revision: self.meshes[actor.asset].revision(),
                actor_state: serde_json::to_vec(actor)?,
                tool,
                cut,
                extrusion,
                mesh: derived,
                gpu,
                delta,
            })
        })();
        match result {
            Ok(preview) => {
                self.status = (true, format!("Previewing {}. Accept or Cancel.", tool.label()));
                self.modes.preview = Some(preview);
            }
            Err(e) => self.status = (false, format!("Modeling preview failed: {e:#}")),
        }
    }

    fn set_modeling_cut_position(&mut self, position: f32) {
        self.refresh_modeling_preview();
        let Some(preview) = &mut self.modes.preview else { return; };
        let Some(cut) = &mut preview.cut else { return; };
        if !position.is_finite() || cut.position == position { return; }
        cut.position = position;
        let source = &self.project.assets[preview.asset].mesh;
        match crate::modeling::apply_with_cut_offset(source, preview.tool, position) {
            Ok(mesh) => {
                preview.gpu = self.gpu.upload(&mesh);
                preview.mesh = mesh;
                cut.error = None;
            }
            Err(error) => cut.error = Some(error.to_string()),
        }
    }

    pub(super) fn set_modeling_extrude_distance(&mut self, distance: f32) {
        self.refresh_modeling_preview();
        let Some(preview) = &mut self.modes.preview else { return; };
        let Some(extrusion) = &mut preview.extrusion else { return; };
        if extrusion.distance == distance { return; }
        extrusion.distance = distance;
        let source = &self.project.assets[preview.asset].mesh;
        match crate::modeling::extrude_face_region(source, extrusion.seed, distance) {
            Ok((mesh, region)) => {
                preview.gpu = self.gpu.upload(&mesh);
                preview.mesh = mesh;
                extrusion.region = region;
                extrusion.error = None;
            }
            Err(error) => extrusion.error = Some(error.to_string()),
        }
    }

    fn modeling_preview_can_accept(&self) -> bool {
        self.modes.preview.as_ref().is_some_and(|preview|
            preview.cut.as_ref().is_none_or(|cut| cut.error.is_none())
                && preview.extrusion.as_ref().is_none_or(|extrusion| extrusion.error.is_none()))
    }

    pub(super) fn refresh_modeling_preview(&mut self) {
        let stale = self.modes.preview.as_ref().is_some_and(|preview| {
            self.modes.active != EditorMode::Modeling
                || self.selected_actor != Some(preview.actor)
                || self.project.actors.get(preview.actor).is_none_or(|actor| {
                    actor.asset != preview.asset
                        || serde_json::to_vec(actor).ok().as_ref() != Some(&preview.actor_state)
                })
                || self.meshes.get(preview.asset).is_none_or(|mesh| mesh.revision() != preview.revision)
        });
        if stale { self.cancel_modeling_preview(); }
    }

    pub(super) fn cancel_modeling_preview(&mut self) {
        if self.modes.preview.take().is_some() {
            self.status = (true, "Modeling preview cancelled".into());
        }
    }

    pub(super) fn accept_modeling_preview(&mut self) {
        self.refresh_modeling_preview();
        if !self.modeling_preview_can_accept() { return; }
        let Some(preview) = self.modes.preview.take() else { return; };
        let index = preview.actor;
        let tool = preview.tool;
        let before = self.history_snapshot();
        let result = (|| -> anyhow::Result<()> {
            use anyhow::Context;
            let asset = &self.project.assets[preview.asset];
            let directory = tempfile::tempdir()?;
            let stem = std::path::Path::new(&asset.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Mesh");
            let stem: String = stem
                .chars()
                .take(64)
                .map(|c| {
                    if c.is_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let path = directory
                .path()
                .join(format!("{} - {}.glb", stem, tool.label()));
            crate::model_export::write(&path, &preview.mesh)?;
            if !self.import_file(path, false) {
                anyhow::bail!("{}", self.status.1);
            }
            let new_asset = self
                .selected_asset
                .context("Derived mesh was not selected")?;
            let actor = &mut self.project.actors[index];
            actor.asset = new_asset;
            actor.playback = None;
            actor.animation_sections.clear();
            actor.mouth_keys.clear();
            actor.face_keys.clear();
            actor.face_bone_keys.clear();
            actor.eye_motion = None;
            actor.body_pose_keys.clear();
            actor.smooth_face = false;
            actor.left_hand_keys.clear();
            actor.foot_keys.clear();
            actor.position += preview.delta;
            self.selected_actor = Some(index);
            self.record_edit("Modeling Tool", before);
            self.dirty = true;
            Ok(())
        })();
        self.status = match result {
            Ok(()) => (true, format!("{}: applied to a new mesh copy", tool.label())),
            Err(e) => {
                self.modes.preview = Some(preview);
                (false, format!("Unable to apply modeling tool: {e:#}"))
            }
        };
    }

    fn modeling_preview_actions(&mut self, ui: &mut egui::Ui, canvas: bool) {
        ui.horizontal(|ui| {
            let accept = ui.add_enabled(self.modeling_preview_can_accept(), egui::Button::new("Accept").fill(BLUE))
                .on_hover_text("Create an edited copy (Enter)");
            let cancel = ui.button("Cancel").on_hover_text("Discard the preview (Esc)");
            mode_test_rect(ui, ("test-model-accept", canvas), &accept);
            mode_test_rect(ui, ("test-model-cancel", canvas), &cancel);
            if accept.clicked() { self.accept_modeling_preview(); }
            if cancel.clicked() { self.cancel_modeling_preview(); }
        });
    }

    pub(super) fn modeling_preview_footer(&mut self, ui: &egui::Ui, rect: Rect) {
        let Some(tool) = self.modes.preview.as_ref().map(|p| p.tool) else { return; };
        egui::Area::new(egui::Id::new("modeling-preview-footer"))
            .order(egui::Order::Middle)
            .movable(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(rect.center_bottom() - egui::vec2(0., 12.))
            .show(ui.ctx(), |ui| {
                surface(PANEL, 6).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(tool.label());
                        self.modeling_preview_actions(ui, true);
                    });
                });
            });
    }

    pub(super) fn modeling_preview_shortcuts(&mut self, ctx: &egui::Context) {
        self.refresh_modeling_preview();
        if self.modes.preview.is_none() { return; }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.cancel_modeling_preview();
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            self.accept_modeling_preview();
        }
    }

    fn brush_panel(&mut self, ui: &mut egui::Ui) {
        ui.strong("Brush geometry");
        let brush = self.selected_actor.and_then(|i| {
            let asset = &self.project.assets[self.project.actors[i].asset];
            let name = asset.name.strip_prefix("Brush - ")?.strip_suffix(".obj")?;
            let shape = Shape::BRUSH.into_iter().find(|s| s.label() == name)?;
            Some((i, shape))
        });
        let form = &mut self.modes.brush;
        shape_buttons(ui, &mut form.shape, &Shape::BRUSH);
        dimensions(ui, &mut form.size, false);
        ui.separator();
        let r = ui.button("Add Brush");
        mode_test_rect(ui, "test-mode-brush-add", &r);
        let create = r.clicked();
        let load = ui
            .add_enabled(
                brush.is_some(),
                egui::Button::new("Load Selected Brush Dimensions"),
            )
            .clicked();
        let r=ui.add_enabled(brush.is_some(),egui::Button::new("Rebuild Selected Brush"))
            .on_hover_text("Replace only this actor's mesh with a new asset. Transform and animation remain unchanged.");
        mode_test_rect(ui, "test-mode-brush-rebuild", &r);
        let rebuild = r.clicked();
        let (shape_to_author, size_to_author) = (form.shape, form.size);
        if create {
            self.author_mesh(shape_to_author, size_to_author, 16, true, None);
        } else if let Some((i, shape)) = brush {
            if rebuild {
                self.author_mesh(shape_to_author, size_to_author, 16, true, Some(i));
            } else if load {
                let vertices = &self.project.assets[self.project.actors[i].asset]
                    .mesh
                    .vertices;
                let (lo, hi) = vertices.iter().fold(
                    (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                    |(l, h), v| {
                        let p = Vec3::from_array(v.position);
                        (l.min(p), h.max(p))
                    },
                );
                form.shape = shape;
                form.size = hi - lo;
            }
        }
        ui.add_space(6.);
        ui.small("Brushes are parametric meshes for blocking out shots, not additive/subtractive BSP or CSG.");
    }

    fn animation_panel(&mut self, ui: &mut egui::Ui) {
        ui.strong("Animation Workspace");
        if ui
            .selectable_label(self.show_sequencer, "Sequencer")
            .clicked()
        {
            self.toggle_sequencer();
            // Choosing a dock state explicitly overrides the mode's temporary ownership.
            self.modes.animation_opened_sequencer = false;
        }
        ui.label(format!(
            "{} fps · {} tracks",
            self.project.sequence.fps,
            self.project.sequence.tracks.len()
        ));
        ui.separator();
        self.character_controls(ui, true);
    }

    fn author_mesh(
        &mut self,
        shape: Shape,
        size: Vec3,
        sides: u32,
        is_brush: bool,
        replace: Option<usize>,
    ) {
        self.author_mesh_at(shape, size, sides, is_brush, replace, None);
    }

    pub(super) fn author_mesh_at(
        &mut self,
        shape: Shape,
        size: Vec3,
        sides: u32,
        is_brush: bool,
        replace: Option<usize>,
        point: Option<Vec3>,
    ) {
        let result = (|| -> anyhow::Result<()> {
            anyhow::ensure!(
                replace.is_some() || self.project.actors.len() < 1024,
                "Scene has no room for another actor"
            );
            anyhow::ensure!(
                size.is_finite() && size.min_element() >= 0.05 && size.max_element() <= 1000.,
                "Dimensions must be between 0.05 and 1000 units"
            );
            let temp = tempfile::tempdir()?;
            let path = temp.path().join(format!(
                "{}{}.obj",
                if is_brush { "Brush - " } else { "" },
                shape.label()
            ));
            let geometry = primitive(shape, size, sides);
            geometry.write_obj(std::fs::File::create(&path)?)?;
            // Import copies to project Content synchronously while the source still exists.
            if self.import_file(path, false) {
                Ok(())
            } else {
                anyhow::bail!("{}", self.status.1);
            }
        })();
        if let Err(err) = result {
            self.status = (false, format!("Mesh creation failed: {err:#}"));
            return;
        }
        let Some(asset) = self.selected_asset else {
            return;
        };
        if let Some(index) = replace {
            self.project.actors[index].asset = asset;
            self.project.actors[index].playback = None;
            self.project.actors[index].animation_sections.clear();
            self.project.actors[index].mouth_keys.clear();
            self.project.actors[index].face_keys.clear();
            self.project.actors[index].face_bone_keys.clear();
            self.project.actors[index].eye_motion = None;
            self.project.actors[index].body_pose_keys.clear();
            self.project.actors[index].smooth_face = false;
            self.project.actors[index].left_hand_keys.clear();
            self.project.actors[index].foot_keys.clear();
            self.status = (true, format!("Rebuilt {}", self.project.actors[index].name));
        } else {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.));
            let point = point.unwrap_or_else(|| self.drop_position(rect, rect.center()));
            self.place_asset(asset, Some(point));
        }
    }
}

fn shape_buttons(ui: &mut egui::Ui, shape: &mut Shape, options: &[Shape]) {
    ui.horizontal_wrapped(|ui| {
        for &s in options {
            ui.selectable_value(shape, s, s.label());
        }
    });
    ui.separator();
}

fn dimensions(ui: &mut egui::Ui, size: &mut Vec3, plane: bool) {
    egui::Grid::new("mode-size-fields")
        .num_columns(2)
        .show(ui, |ui| {
            for i in [0, 2, 1] {
                if i == 1 && plane {
                    continue;
                }
                ui.label(["Width X", "Height Y", "Depth Z"][i]);
                ui.add(
                    egui::DragValue::new(&mut size[i])
                        .range(0.05..=1000.)
                        .speed(0.04)
                        .max_decimals(3),
                );
                ui.end_row();
            }
        });
}

fn mode_test_rect(_ui: &egui::Ui, _id: impl std::hash::Hash, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_id), _r.rect));
}

#[derive(Default)]
struct Geometry {
    v: Vec<Vec3>,
    f: Vec<[usize; 3]>,
}

impl Geometry {
    fn push_face(&mut self, ids: &[usize], inside: Option<Vec3>) {
        for i in 1..ids.len() - 1 {
            let mut tri = [ids[0], ids[i], ids[i + 1]];
            let [a, b, c] = tri.map(|j| self.v[j]);
            if inside.is_some_and(|p| (b - a).cross(c - a).dot(a - p) < 0.) {
                tri.swap(1, 2);
            }
            self.f.push(tri);
        }
    }

    fn write_obj(&self, mut file: impl Write) -> std::io::Result<()> {
        writeln!(file, "# Rust3D parametric primitive")?;
        for v in &self.v {
            writeln!(file, "v {:.8} {:.8} {:.8}", v.x, v.y, v.z)?;
        }
        for [a, b, c] in &self.f {
            writeln!(file, "f {} {} {}", a + 1, b + 1, c + 1)?;
        }
        Ok(())
    }
}

fn primitive(shape: Shape, size: Vec3, sides: u32) -> Geometry {
    let mut g = Geometry::default();
    let x = size.x * 0.5;
    let y = size.y;
    let z = size.z * 0.5;
    let steps = sides.clamp(2, 32) as usize;
    let sides = sides.clamp(8, 64) as usize;
    let inside = Some(Vec3::Y * y * 0.5);
    match shape {
        Shape::Box | Shape::Ramp | Shape::Prism | Shape::Plane => {
            g.v.extend([
                Vec3::new(-x, 0., -z),
                Vec3::new(-x, 0., z),
                Vec3::new(x, 0., z),
                Vec3::new(x, 0., -z),
            ]);
            let faces: &[&[usize]] = match shape {
                Shape::Box => {
                    g.v.extend((0..4).map(|i| g.v[i] + Vec3::Y * y).collect::<Vec<_>>());
                    &[
                        &[0, 1, 2, 3],
                        &[4, 5, 6, 7],
                        &[0, 1, 5, 4],
                        &[1, 2, 6, 5],
                        &[2, 3, 7, 6],
                        &[3, 0, 4, 7],
                    ]
                }
                Shape::Ramp => {
                    g.v.extend([Vec3::new(-x, y, z), Vec3::new(x, y, z)]);
                    &[
                        &[0, 1, 2, 3],
                        &[0, 1, 4],
                        &[1, 2, 5, 4],
                        &[2, 3, 5],
                        &[3, 0, 4, 5],
                    ]
                }
                Shape::Prism => {
                    g.v.extend([Vec3::new(0., y, -z), Vec3::new(0., y, z)]);
                    &[
                        &[0, 1, 2, 3],
                        &[0, 1, 5, 4],
                        &[2, 3, 4, 5],
                        &[0, 3, 4],
                        &[1, 2, 5],
                    ]
                }
                _ => &[&[0, 1, 2, 3]], // +Y winding, usable from above
            };
            for face in faces {
                g.push_face(
                    face,
                    match shape {
                        Shape::Ramp | Shape::Prism => Some(Vec3::Y * y * 0.25),
                        Shape::Plane => None,
                        _ => inside,
                    },
                );
            }
        }
        Shape::Cone | Shape::Cylinder => {
            let cone = shape == Shape::Cone;
            for j in 0..sides {
                let (s, c) = (std::f32::consts::TAU * j as f32 / sides as f32).sin_cos();
                g.v.push(Vec3::new(x * c, 0., z * s));
            }
            if cone {
                g.v.push(Vec3::Y * y);
            } else {
                g.v.extend((0..sides).map(|i| g.v[i] + Vec3::Y * y).collect::<Vec<_>>());
            }
            for j in 0..sides {
                let next = (j + 1) % sides;
                if cone {
                    g.push_face(&[j, next, sides], inside);
                } else {
                    g.push_face(&[j, next, next + sides, j + sides], inside);
                }
            }
            // Center fan avoids degeneracy of a long skinny fan from the perimeter.
            let base = g.v.len();
            g.v.push(Vec3::ZERO);
            let cap = g.v.len();
            if !cone {
                g.v.push(Vec3::Y * y);
            }
            for j in 0..sides {
                let next = (j + 1) % sides;
                g.push_face(&[base, j, next], inside);
                if !cone {
                    g.push_face(&[cap, j + sides, next + sides], inside);
                }
            }
        }
        Shape::Stairs => {
            // Extrude a single stepped profile: no stacked-box interior faces.
            // The tall end's bottom corner sees every part of the monotone
            // profile, so the two caps can use a shared-vertex fan.
            let mut profile = vec![(0., z), (0., -z)];
            for i in 0..steps {
                let h = y * (i + 1) as f32 / steps as f32;
                let a = -z + 2. * z * i as f32 / steps as f32;
                let b = -z + 2. * z * (i + 1) as f32 / steps as f32;
                profile.extend([(h, a), (h, b)]);
            }
            let n = profile.len();
            for side in [-x, x] {
                g.v.extend(profile.iter().map(|&(height, run)| Vec3::new(side, height, run)));
            }
            g.push_face(&(0..n).collect::<Vec<_>>(), Some(Vec3::ZERO));
            g.push_face(&(n..2*n).collect::<Vec<_>>(), Some(Vec3::ZERO));
            for i in 0..n {
                let j = (i + 1) % n;
                let inward = if i == 0 { Vec3::Y } else if j == 0 { -Vec3::Z }
                    else if profile[i].0 == profile[j].0 { -Vec3::Y } else { Vec3::Z };
                let inner = (g.v[i] + g.v[j]) * 0.5 + inward;
                g.push_face(&[i, j, j + n, i + n], Some(inner));
            }
        }
        Shape::CameraBody | Shape::CameraDolly | Shape::CameraCrane => {
            // Original low-detail equipment for blocking, independent of the camera rig.
            let mut part = |part_shape, dimensions: [f32; 3], offset: [f32; 3], pitch: f32, roll: f32| {
                let part = primitive(part_shape, Vec3::from_array(dimensions), 16);
                let r = glam::Quat::from_rotation_z(roll) * glam::Quat::from_rotation_x(pitch);
                let start = g.v.len();
                let pivot = Vec3::Y * dimensions[1] * 0.5;
                let centre = Vec3::from_array(offset);
                g.v.extend(part.v.into_iter().map(|v| (r * (v - pivot) + centre) * size));
                g.f.extend(part.f.into_iter().map(|face| face.map(|i| i + start)));
            };
            let turn = std::f32::consts::FRAC_PI_2;
            match shape {
                Shape::CameraBody => {
                    part(Shape::Box, [0.62, 0.64, 0.58], [0., 0.42, -0.12], 0., 0.);
                    part(Shape::Cylinder, [0.47, 0.32, 0.47], [0., 0.44, 0.29], turn, 0.);
                    part(Shape::Cylinder, [0.55, 0.07, 0.55], [0., 0.44, 0.46], turn, 0.);
                    part(Shape::Box, [0.44, 0.10, 0.22], [0., 0.85, -0.10], 0., 0.);
                    part(Shape::Box, [0.26, 0.20, 0.13], [-0.33, 0.61, -0.29], 0., 0.);
                }
                Shape::CameraDolly => {
                    part(Shape::Box, [0.82, 0.14, 0.85], [0., 0.27, 0.], 0., 0.);
                    part(Shape::Cylinder, [0.13, 0.37, 0.13], [0., 0.50, 0.], 0., 0.);
                    part(Shape::Box, [0.34, 0.08, 0.30], [0., 0.72, 0.], 0., 0.);
                    for x in [-0.44, 0.44] { for z in [-0.29, 0.29] {
                        part(Shape::Cylinder, [0.24, 0.12, 0.24], [x, 0.125, z], 0., turn);
                    }}
                }
                _ => {
                    part(Shape::Box, [0.80, 0.12, 0.62], [0., 0.06, -0.13], 0., 0.);
                    part(Shape::Cylinder, [0.20, 0.45, 0.20], [0., 0.33, -0.13], 0., 0.);
                    part(Shape::Box, [0.12, 0.10, 0.94], [0., 0.64, 0.03], -0.34, 0.);
                    part(Shape::Box, [0.29, 0.15, 0.20], [0., 0.50, -0.37], 0., 0.);
                    part(Shape::Box, [0.20, 0.06, 0.15], [0., 0.81, 0.43], 0., 0.);
                }
            }
        }
        Shape::Sphere => {
            let stacks = sides / 2;
            for k in 1..stacks {
                let (a, b) = (std::f32::consts::PI * k as f32 / stacks as f32).sin_cos();
                for j in 0..sides {
                    let (s, c) = (std::f32::consts::TAU * j as f32 / sides as f32).sin_cos();
                    g.v.push(Vec3::new(x * a * c, y * 0.5 * (1. - b), z * a * s));
                }
            }
            for k in 0..stacks - 2 {
                for j in 0..sides {
                    let a = k * sides + j;
                    let b = k * sides + (j + 1) % sides;
                    g.push_face(&[a, b, b + sides, a + sides], inside);
                }
            }
            let lower = g.v.len();
            g.v.extend([Vec3::ZERO, Vec3::Y * y]);
            let last = lower - sides;
            for j in 0..sides {
                let n = (j + 1) % sides;
                g.push_face(&[lower, j, n], inside);
                g.push_face(&[lower + 1, last + j, last + n], inside);
            }
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{offscreen_gpu, snapshot};

    #[test]
    fn primitives_have_nondegenerate_faces_and_solid_brushes_are_closed() {
        let dim = Vec3::new(3., 2., 4.);
        for shape in [
            Shape::Box,
            Shape::Plane,
            Shape::Cylinder,
            Shape::Cone,
            Shape::Sphere,
            Shape::Ramp,
            Shape::Prism,
        ] {
            let mesh = primitive(shape, dim, 24);
            let mut edges = std::collections::HashMap::<(usize, usize), i32>::new();
            for [i, j, k] in mesh.f {
                let [a, b, c] = [i, j, k].map(|q| mesh.v[q]);
                let normal = (b - a).cross(c - a);
                assert!(normal.length_squared() > 1e-12, "degenerate {shape:?}");
                if shape == Shape::Plane {
                    assert!(normal.y > 0.);
                } else {
                    let center = Vec3::Y
                        * dim.y
                        * if matches!(shape, Shape::Ramp | Shape::Prism) {
                            0.25
                        } else {
                            0.5
                        };
                    assert!(
                        normal.dot(a - center) > 0.,
                        "face orientation for {shape:?}"
                    );
                }
                for (a, b) in [(i, j), (j, k), (k, i)] {
                    *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                }
            }
            if shape != Shape::Plane {
                assert!(
                    edges.values().all(|&orientation| orientation == 0),
                    "{shape:?} has open/inconsistent edges"
                );
            }
        }
    }

    #[test]
    fn stair_and_cinema_props_have_closed_nondegenerate_geometry() {
        let size = Vec3::new(3., 2., 4.);
        for shape in [Shape::Stairs, Shape::CameraBody, Shape::CameraDolly, Shape::CameraCrane] {
            let geometry = primitive(shape, size, 8);
            let mut edges = std::collections::BTreeMap::<(usize, usize), (u32, i32)>::new();
            for [a, b, c] in geometry.f {
                let [p, q, r] = [a, b, c].map(|i| geometry.v[i]);
                assert!((q - p).cross(r - p).length_squared() > 1e-12, "degenerate {shape:?}");
                for (i, j) in [(a, b), (b, c), (c, a)] {
                    let pair = edges.entry((i.min(j), i.max(j))).or_default();
                    pair.0 += 1;
                    pair.1 += if i < j { 1 } else { -1 };
                }
            }
            assert!(!edges.is_empty() && edges.values().all(|&pair| pair == (2, 0)), "open mesh {shape:?}");
        }
        let stairs = primitive(Shape::Stairs, size, 8);
        let levels: std::collections::BTreeSet<_> = stairs.v.iter().map(|v| (v.y * 4.) as u32).collect();
        assert_eq!(levels, (0..=8).collect());
    }

    #[test]
    fn modeling_category_icon_has_space_from_its_label_at_windows_scales() {
        for scale in [1., 1.25, 1.5, 2.] {
            let ctx = egui::Context::default();
            theme(&ctx);
            ctx.set_pixels_per_point(scale);
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(184., 440.))),
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for category in ModelingCategory::ALL {
                            modeling_category_button(ui, category, false);
                            let (button, icon, text): (Rect, Rect, Rect) = ctx.data(|d|
                                d.get_temp(egui::Id::new(("test-model-category-layout", category.label())))
                            ).unwrap();
                            assert!(button.contains_rect(icon) && button.contains_rect(text));
                            assert!((text.left() - icon.right()) * scale >= 6.);
                            assert!(button.right() <= ui.max_rect().right());
                        }
                    });
                });
            });
        }
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; drives Modeling preview and scene history through the editor"]
    fn modeling_preview_cancel_accept_undo_redo_and_reopen() -> anyhow::Result<()> {
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.);
        let dir = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&state), Project::create(dir.path(), "Modeling Preview")?)?;
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        assert!(app.import_file(fixture, false), "{}", app.status.1);
        app.place_selected();
        app.place_selected();
        let actor = app.selected_actor.unwrap();
        let original = app.project.actors[actor].asset;
        let source_file = app.project.root.join("Content").join(&app.project.assets[original].file);
        let source_bytes = std::fs::read(&source_file)?;
        let count = app.project.assets[original].mesh.vertices.len();
        let slots = app.project.assets[original].mesh.materials.len();
        assert!(slots > 1, "expected a multi-material fixture");
        app.set_mode(EditorMode::Modeling);
        app.modes.modeling_category = ModelingCategory::Mesh;
        app.frame_selected();
        assert!(app.save());
        let file_count = || std::fs::read_dir(source_file.parent().unwrap()).unwrap().count();
        let files_before = file_count();
        let frame = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280., 820.))),
                    events, ..Default::default() },
                |ctx| app.draw(ctx),
            );
        };
        let click = |app: &mut Editor, id| {
            let pos = ctx.data(|d| d.get_temp::<Rect>(id)).expect("missing tool control").center();
            for pressed in [true, false] {
                frame(app, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE },
                ]);
            }
        };
        let key = |app: &mut Editor, key, modifiers| {
            frame(app, vec![
                egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers },
                egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers },
            ]);
        };
        let begin = |app: &mut Editor| {
            click(app, egui::Id::new("test-model-preview"));
            for _ in 0..2 { frame(app, vec![]); }
        };
        for _ in 0..3 { frame(&mut app, vec![]); }
        click(&mut app, egui::Id::new(("test-model-category", "Model")));
        assert_eq!(app.modes.modeling_category, ModelingCategory::Model);
        click(&mut app, egui::Id::new(("test-model-category", "Mesh")));
        assert_eq!(app.modes.modeling_category, ModelingCategory::Mesh);
        click(&mut app, egui::Id::new(("test-model-tool", "Subdivide")));
        begin(&mut app);
        assert_eq!(app.modes.preview.as_ref().unwrap().mesh.vertices.len(), count * 4);
        assert!(app.modes.preview_mesh_for(actor).is_some());
        assert!(app.modes.preview_mesh_for(0).is_none());
        assert_eq!(app.project.actors[actor].asset, original);
        assert!(!app.dirty);
        assert_eq!(file_count(), files_before);
        click(&mut app, egui::Id::new(("test-model-cancel", true)));
        assert!(app.modes.preview.is_none());
        assert!(!app.dirty);
        assert_eq!(file_count(), files_before);

        frame(&mut app, vec![]);
        begin(&mut app);
        click(&mut app, egui::Id::new(("test-model-accept", true)));
        assert!(app.status.0, "{}", app.status.1);
        assert!(app.modes.preview.is_none());
        let edited = app.project.actors[actor].asset;
        assert_ne!(edited, original);
        assert_eq!(app.project.actors[0].asset, original);
        let result = &app.project.assets[edited].mesh;
        assert_eq!(result.vertices.len(), count * 4);
        assert_eq!(result.uvs.len(), count * 4);
        assert_eq!(result.materials.len(), slots);
        assert_eq!(std::fs::read(&source_file)?, source_bytes);
        key(&mut app, egui::Key::Z, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
        assert_eq!(app.project.actors[actor].asset, original);
        key(&mut app, egui::Key::Y, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
        assert_eq!(app.project.actors[actor].asset, edited);
        assert!(app.save());
        let project = Project::open(&app.project.root)?;
        let result = &project.assets[project.actors[actor].asset].mesh;
        assert_eq!(result.vertices.len(), count * 4);
        assert_eq!(result.materials.len(), slots);

        click(&mut app, egui::Id::new(("test-model-category", "Model")));
        click(&mut app, egui::Id::new(("test-model-tool", "Plane Cut +X")));
        begin(&mut app);
        let axis_min = |mesh: &crate::mesh::Mesh| mesh.vertices.iter()
            .map(|v| v.position[0]).fold(f32::INFINITY, f32::min);
        let start = axis_min(&app.modes.preview.as_ref().unwrap().mesh);
        let [lo, hi] = app.modes.preview.as_ref().unwrap().cut.as_ref().unwrap().range;
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-model-cut-position")))
            .expect("visible position control").center();
        let event = |pos, pressed| egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        };
        let drag = pos + egui::vec2(20., 0.);
        frame(&mut app, vec![egui::Event::PointerMoved(pos), event(pos, true)]);
        frame(&mut app, vec![egui::Event::PointerMoved(drag)]);
        frame(&mut app, vec![egui::Event::PointerMoved(drag), event(drag, false)]);
        let adjusted = axis_min(&app.modes.preview.as_ref().unwrap().mesh);
        assert!(adjusted > start, "dragging the displayed field should move the actual cut");
        assert!(!app.dirty);
        assert_eq!(app.project.actors[actor].asset, edited);
        key(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(app.modes.preview.is_none());

        frame(&mut app, vec![]);
        begin(&mut app);
        let cut_at = lo + (hi - lo) * 0.68;
        app.set_modeling_cut_position(cut_at);
        assert!(app.modeling_preview_can_accept(), "{}", app.status.1);
        assert!((axis_min(&app.modes.preview.as_ref().unwrap().mesh) - cut_at).abs() < 1e-5);
        click(&mut app, egui::Id::new(("test-model-accept", true)));
        assert!(app.status.0, "{}", app.status.1);
        let cut_asset = app.project.actors[actor].asset;
        assert_ne!(cut_asset, edited);
        assert_eq!(app.project.actors[0].asset, original);
        key(&mut app, egui::Key::Z, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
        assert_eq!(app.project.actors[actor].asset, edited);
        key(&mut app, egui::Key::Y, egui::Modifiers::CTRL | egui::Modifiers::COMMAND);
        assert_eq!(app.project.actors[actor].asset, cut_asset);
        assert!(app.save());
        let project = Project::open(&app.project.root)?;
        assert!((axis_min(&project.assets[project.actors[actor].asset].mesh) - cut_at).abs() < 1e-5);
        assert_eq!(std::fs::read(&source_file)?, source_bytes);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required; RE5_MODES_CAPTURE optionally writes a PNG"]
    fn workspace_modes_use_dropdown_shortcuts_and_persist_authored_geometry() -> anyhow::Result<()>
    {
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.);
        let dir = tempfile::tempdir()?;
        let mut app = Editor::from_project(
            Viewport::new(&state),
            Project::create(dir.path(), "Mode Studio")?,
        )?;
        let size = [1200, 740];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let frame = |app: &mut Editor, events| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(out.textures_delta);
            out.shapes
        };
        let click = |app: &mut Editor, id: egui::Id| {
            let p = ctx.data(|x| x.get_temp::<Rect>(id)).unwrap().center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(p),
                        egui::Event::PointerButton {
                            pos: p,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let shift = |app: &mut Editor, key| {
            frame(
                app,
                vec![
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::SHIFT,
                    },
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::SHIFT,
                    },
                ],
            );
        };
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        click(&mut app, egui::Id::new("test-mode-menu"));
        let shapes = frame(&mut app, vec![]);
        if let Some(p) = std::env::var_os("RE5_MODES_CAPTURE") {
            snapshot(&state, &ctx, shapes, textures.borrow().clone(), size, p)?;
        }
        for mode in EditorMode::ALL {
            assert!(
                ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-mode-row", mode.name()))))
                    .is_some(),
                "{mode:?} missing from popup"
            );
        }
        click(&mut app, egui::Id::new(("test-mode-row", "Modeling")));
        assert_eq!(app.modes.active, EditorMode::Modeling);
        frame(&mut app, vec![]);
        click(&mut app, egui::Id::new("test-mode-create"));
        assert_eq!(app.project.actors.len(), 1, "{}", app.status.1);
        assert_eq!(app.project.assets[0].mesh.vertices.len(), 36);
        shift(&mut app, egui::Key::Num7);
        assert_eq!(app.modes.active, EditorMode::BrushEditing);
        app.modes.brush.shape = Shape::Ramp;
        frame(&mut app, vec![]);
        click(&mut app, egui::Id::new("test-mode-brush-add"));
        assert_eq!(app.project.actors.len(), 2, "{}", app.status.1);
        let index = app.selected_actor.unwrap();
        let pose = Pose::capture(&app.project.actors[index]);
        app.project.sequence.key(index, 0, pose)?;
        let old_asset = app.project.actors[index].asset;
        app.modes.brush.shape = Shape::Prism;
        app.modes.brush.size.y = 4.;
        frame(&mut app, vec![]);
        click(&mut app, egui::Id::new("test-mode-brush-rebuild"));
        assert_ne!(app.project.actors[index].asset, old_asset);
        assert_eq!(app.project.actors.len(), 2);
        assert_eq!(Pose::capture(&app.project.actors[index]), pose);
        assert_eq!(app.project.sequence.sample(index, 0), Some(pose));

        shift(&mut app, egui::Key::Num8);
        assert_eq!(app.modes.active, EditorMode::Animation);
        assert!(app.show_sequencer);
        shift(&mut app, egui::Key::Num1);
        assert_eq!(app.modes.active, EditorMode::Selection);
        assert!(!app.show_sequencer);
        assert!(app.save());
        let saved = Project::open(&app.project.root)?;
        let mesh = &saved.assets[saved.actors[index].asset].mesh;
        assert_eq!(
            mesh.vertices
                .iter()
                .map(|v| v.position[1])
                .fold(0_f32, f32::max),
            4.
        );
        assert_eq!(saved.sequence.sample(index, 0), Some(pose));
        Ok(())
    }
}
