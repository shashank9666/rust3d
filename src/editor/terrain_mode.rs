//! Landscape editing controls and viewport brush interaction.
use super::*;
use crate::landscape::{
    heightmap, Brush, BrushSettings, BrushShape, Falloff, GridSpec, MirrorAxis,
    TerrainRecord, MAX_EDITABLE_SIDE, WIDTH,
};
use glam::{Mat4, Quat};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    Manage,
    #[default]
    Sculpt,
    Paint,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Sculpt {
    #[default]
    Raise,
    Erase,
    Smooth,
    Flatten,
    Ramp,
    Erosion,
    Hydro,
    Noise,
    Visibility,
    Mirror,
    Copy,
    Select,
}

impl Sculpt {
    const GRID: [[Self; 4]; 3] = [
        [Self::Raise, Self::Erase, Self::Smooth, Self::Flatten],
        [Self::Ramp, Self::Erosion, Self::Hydro, Self::Noise],
        [Self::Visibility, Self::Mirror, Self::Copy, Self::Select],
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Raise => "Sculpt",
            Self::Erase => "Erase",
            Self::Smooth => "Smooth",
            Self::Flatten => "Flatten",
            Self::Ramp => "Ramp",
            Self::Erosion => "Erosion",
            Self::Hydro => "Hydro",
            Self::Noise => "Noise",
            Self::Visibility => "Visibility",
            Self::Mirror => "Mirror",
            Self::Copy => "Copy",
            Self::Select => "Select",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Raise => "Raise the landscape; hold Shift to lower it.",
            Self::Erase => "Blend sculpted heights and painted tint back to the base terrain.",
            Self::Smooth => "Blend nearby heights to soften sharp edges.",
            Self::Flatten => "Match the terrain height at the start of this stroke.",
            Self::Ramp => "Click two points to apply a sloped ramp.",
            Self::Erosion => "Apply local thermal-style slope erosion. No water simulation.",
            Self::Hydro => "Approximate hydraulic erosion: local downhill drainage carries and deposits sediment.",
            Self::Noise => "Apply repeatable height noise with the selected seed.",
            Self::Visibility => "Open terrain holes. Hold Shift or choose Restore to fill them.",
            Self::Mirror => "Brush-copy height and tint from the reflected side of the plane.",
            Self::Copy => {
                "Click to sample a source. Then paint a translated copy; Alt picks a new source."
            }
            Self::Select => "Select the landscape and report the clicked local coordinate.",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum HeightmapAction {
    #[default]
    Create,
    Import,
    Export,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ManageTool {
    #[default]
    Transfer,
    Select,
    Add,
    Delete,
    Resize,
    Mesh,
}

// Section layout computes creation dimensions only. Runtime draw components
// still use the existing whole-component mesh, not subsection LOD.
#[derive(Clone, Copy)]
struct ComponentLayout {
    section_quads: u16,
    sections_per_axis: u16,
    count: [usize; 2],
}

impl Default for ComponentLayout {
    fn default() -> Self {
        Self { section_quads: 63, sections_per_axis: 2, count: [2; 2] }
    }
}

impl ComponentLayout {
    fn dimensions(self) -> Option<(u16, [usize; 2])> {
        if ![7, 15, 31, 63, 127].contains(&self.section_quads)
            || ![1, 2].contains(&self.sections_per_axis)
            || self.count.contains(&0)
        { return None; }
        let component = self.section_quads * self.sections_per_axis;
        let n = usize::from(component);
        let [x, z] = self.count;
        let x = n.checked_mul(x)?.checked_add(1)?;
        let z = n.checked_mul(z)?.checked_add(1)?;
        (x <= MAX_EDITABLE_SIDE && z <= MAX_EDITABLE_SIDE).then_some((component, [x, z]))
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Section Size");
            egui::ComboBox::from_id_salt("section-quad-size")
                .selected_text(format!("{} quads", self.section_quads))
                .show_ui(ui, |ui| {
                    for quads in [7, 15, 31, 63, 127] {
                        ui.selectable_value(&mut self.section_quads, quads, format!("{quads} quads"));
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Sections per Component");
            ui.selectable_value(&mut self.sections_per_axis, 1, "1 × 1");
            ui.selectable_value(&mut self.sections_per_axis, 2, "2 × 2");
        });
        ui.horizontal(|ui| {
            ui.label("Number of Components");
            for (label, value) in ["X ", "Z "].into_iter().zip(&mut self.count) {
                ui.add(egui::DragValue::new(value).prefix(label).range(1..=32));
            }
        });
    }
}

pub(super) struct TerrainMode {
    page: Page,
    tool: Sculpt,
    brush: BrushSettings,
    ramp_start: Option<Vec3>,
    copy_source: Option<Vec3>,
    mirror_axis: MirrorAxis,
    mirror_plane: f32,
    noise_seed: u32,
    restore_holes: bool,
    tint: C,
    last_stamp: Option<(f64, Vec3)>,
    stroke_recorded: bool,
    flatten_height: Option<f32>,
    undo: std::collections::VecDeque<TerrainRecord>,
    redo: Vec<TerrainRecord>,
    confirm_reset: bool,
    heightmap_action: HeightmapAction,
    heightmap_tiled: bool,
    manage_tool: ManageTool,
    selected_component: Option<[usize; 2]>,
    create_component_size: u16,
    create_layout: ComponentLayout,
    create_grid_dimensions: [usize; 2],
    sample_spacing_m: [f32; 2],
    heightmap_input: String,
    heightmap_output: String,
    heightmap_flip: bool,
    heightmap_resample: bool,
    heightmap_scale: f32,
    heightmap_dimensions: Option<[u32; 2]>,
    heightmap_message: String,
    placement_position: Vec3,
    placement_rotation: Vec3,
    placement_scale: f32,
}

impl Default for TerrainMode {
    fn default() -> Self {
        Self {
            page: Page::Sculpt,
            tool: Sculpt::Raise,
            brush: BrushSettings {
                radius: 9.,
                strength: 0.30,
                ..Default::default()
            },
            ramp_start: None,
            copy_source: None,
            mirror_axis: MirrorAxis::X,
            mirror_plane: 0.,
            noise_seed: 7,
            restore_holes: false,
            tint: C::from_rgb(123, 138, 97),
            last_stamp: None,
            stroke_recorded: false,
            flatten_height: None,
            undo: Default::default(),
            redo: Default::default(),
            confirm_reset: false,
            heightmap_action: HeightmapAction::Create,
            heightmap_tiled: false,
            manage_tool: ManageTool::Transfer,
            selected_component: None,
            create_component_size: crate::landscape::COMPONENT_QUADS as u16,
            create_layout: Default::default(),
            create_grid_dimensions: [WIDTH; 2],
            sample_spacing_m: GridSpec::default().spacing(),
            heightmap_input: String::new(),
            heightmap_output: String::new(),
            heightmap_flip: false,
            heightmap_resample: false,
            heightmap_scale: 100.,
            heightmap_dimensions: None,
            heightmap_message: String::new(),
            placement_position: Vec3::ZERO,
            placement_rotation: Vec3::ZERO,
            placement_scale: 1.,
        }
    }
}

impl TerrainMode {
    fn placement_matrix(&self) -> Mat4 {
        let [x, y, z] = self.placement_rotation.to_array().map(f32::to_radians);
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.placement_scale),
            Quat::from_euler(glam::EulerRot::XYZ, x, y, z),
            self.placement_position,
        )
    }
}

impl Editor {
    pub(super) fn uses_terrain_brush(&self) -> bool {
        self.modes.active == modes::EditorMode::Landscape && self.terrain_mode.page != Page::Manage
    }

    pub(super) fn terrain_shortcuts(&mut self, ctx: &egui::Context) {
        if self.modes.active != modes::EditorMode::Landscape || self.terrain_mode.stroke_recorded {
            return;
        }
        if !self.uses_terrain_brush() {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::OpenBracket)) {
            self.terrain_mode.brush.radius = (self.terrain_mode.brush.radius / 1.25).max(1.);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::CloseBracket)) {
            self.terrain_mode.brush.radius = (self.terrain_mode.brush.radius * 1.25).min(40.);
        }
    }

    fn load_heightmap(&self) -> anyhow::Result<heightmap::Heightmap> {
        let path = std::path::Path::new(self.terrain_mode.heightmap_input.trim());
        if self.terrain_mode.heightmap_tiled {
            heightmap::Heightmap::load_tiled(path)
        } else {
            heightmap::Heightmap::load(path)
        }
    }

    fn component_panel(&mut self, ui: &mut egui::Ui, actor: usize) {
        let tool = self.terrain_mode.manage_tool;
        let record = self.project.terrain_record().expect("Landscape record");
        let [columns, rows] = record.component_counts();
        ui.strong("Landscape Components");
        ui.label(format!(
            "{} x {} components | {} quads per component",
            columns,
            rows,
            record.component_quads()
        ));
        if tool == ManageTool::Resize {
            let mut quads = record.component_quads();
            egui::ComboBox::from_id_salt("landscape-component-size")
                .selected_text(format!("{quads} quads"))
                .show_ui(ui, |ui| {
                    for n in TerrainRecord::COMPONENT_PRESETS {
                        ui.selectable_value(&mut quads, n, format!("{n} quads"));
                    }
                });
            if quads != record.component_quads() {
                self.edit_component_record(actor, |record| {
                    record.set_component_quads(quads).map(|()| true)
                });
                self.terrain_mode.selected_component = None;
            }
            ui.small("Retiles the terrain without resampling heights or weights.");
            return;
        }
        ui.small(match tool {
            ManageTool::Add => "Click an empty tile to restore its retained terrain.",
            ManageTool::Delete => "Click a tile to remove it. Undo or Add brings it back.",
            _ => "Click a component in the map or the viewport to select it.",
        });
        let selected = self.terrain_mode.selected_component;
        let w = ((ui.available_width() - 2. * columns as f32) / columns as f32).clamp(9., 38.);
        let mut clicked = None;
        egui::ScrollArea::both().id_salt("terrain-component-grid").max_height(270.).show(ui, |ui| {
        for z in 0..rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(2., 2.);
                for x in 0..columns {
                    let enabled = record.component_enabled(x, z);
                    let color = if selected == Some([x, z]) {
                        BLUE
                    } else if enabled {
                        C::from_rgb(58, 100, 67)
                    } else {
                        C::from_rgb(37, 37, 37)
                    };
                    let response = ui
                        .add_sized([w, w], egui::Button::new("").fill(color))
                        .on_hover_text(format!(
                            "Component {x}, {z} {}",
                            if enabled { "" } else { "(removed)" }
                        ));
                    if response.clicked() {
                        clicked = Some([x, z]);
                    }
                }
            });
        }
        });
        if let Some(cell) = clicked {
            self.component_action(actor, cell);
        }
        if let Some([x, z]) = self.terrain_mode.selected_component {
            ui.label(format!("Selected: {x}, {z}"));
        }
        self.history_buttons(ui);
        if !self.terrain_mode.heightmap_message.is_empty() {
            ui.colored_label(C::LIGHT_RED, &self.terrain_mode.heightmap_message);
        }
    }

    fn edit_component_record(
        &mut self,
        actor: usize,
        edit: impl FnOnce(&mut TerrainRecord) -> anyhow::Result<bool>,
    ) {
        let Some(before) = self.project.terrain_edits() else {
            return;
        };
        let mut after = before.clone();
        match edit(&mut after).and_then(|changed| {
            if changed {
                self.project.restore_terrain(after)?;
            }
            Ok(changed)
        }) {
            Ok(true) => {
                self.record_terrain_change(Some(before));
                self.refresh_terrain(actor);
                self.terrain_mode.heightmap_message.clear();
                self.status = (true, "Landscape components updated".into());
            }
            Ok(false) => {}
            Err(error) => self.terrain_mode.heightmap_message = format!("{error:#}"),
        }
    }

    fn component_action(&mut self, actor: usize, cell @ [x, z]: [usize; 2]) {
        self.terrain_mode.selected_component = Some(cell);
        match self.terrain_mode.manage_tool {
            ManageTool::Add => {
                self.edit_component_record(actor, |r| r.set_component_enabled(x, z, true))
            }
            ManageTool::Delete => {
                self.edit_component_record(actor, |r| r.set_component_enabled(x, z, false))
            }
            _ => {}
        }
    }

    pub(super) fn terrain_component_click(&mut self, rect: Rect, at: Pos2) -> bool {
        if self.modes.active != modes::EditorMode::Landscape
            || self.terrain_mode.page != Page::Manage
            || !matches!(
                self.terrain_mode.manage_tool,
                ManageTool::Select | ManageTool::Delete | ManageTool::Add
            )
        {
            return false;
        }
        let Some(actor) = self.project.terrain_actor() else {
            return false;
        };
        let ndc = egui::vec2(
            2. * (at.x - rect.left()) / rect.width() - 1.,
            1. - 2. * (at.y - rect.top()) / rect.height(),
        );
        let (ro, rd) = self.camera.ray_for(
            rect.aspect_ratio(),
            glam::Vec2::new(ndc.x, ndc.y),
            self.free_view_config(),
        );
        let cell = self
            .project
            .terrain_hit_through_holes(actor, ro, rd)
            .and_then(|local| self.project.terrain_record()?.component_at(local));
        // A deleted component cannot produce a mesh hit. In Add, also pick the
        // projected base plane for empty slots; the component map is exact at any view.
        let cell = cell.or_else(|| {
            if self.terrain_mode.manage_tool != ManageTool::Add {
                return None;
            }
            let inv = self.project.actors[actor].transform().inverse();
            let o = inv.transform_point3(ro);
            let d = inv.transform_vector3(rd);
            if d.y.abs() < 1e-6 {
                return None;
            }
            let t = -o.y / d.y;
            if t < 0. {
                return None;
            }
            self.project.terrain_record()?.component_at(o + d * t)
        });
        if let Some(cell) = cell {
            self.component_action(actor, cell);
        }
        true
    }

    fn landscape_manage(&mut self, ui: &mut egui::Ui, actor: Option<usize>) {
        let mut action = self.terrain_mode.heightmap_action;
        if actor.is_some() && action == HeightmapAction::Create {
            action = HeightmapAction::Import;
        }
        if actor.is_none() && action == HeightmapAction::Export {
            action = HeightmapAction::Create;
        }
        if let Some(actor) = actor {
            ui.horizontal(|ui| {
                ui.strong("Landscape Editor");
                ui.label(&self.project.actors[actor].name);
            });
            ui.horizontal(|ui| {
                if ui.button("Focus").clicked() {
                    self.select_actor(actor);
                    self.frame_selected();
                }
                if ui.button("Save").clicked() {
                    self.save();
                }
                if ui.button("Reset Edits").clicked() {
                    self.terrain_mode.confirm_reset = true;
                }
            });
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (label, tool, enabled) in [
                (
                    if actor.is_some() { "Import" } else { "New" },
                    ManageTool::Transfer,
                    true,
                ),
                ("Select", ManageTool::Select, actor.is_some()),
                ("Add", ManageTool::Add, actor.is_some()),
                ("Delete", ManageTool::Delete, actor.is_some()),
                ("Resize", ManageTool::Resize, actor.is_some()),
                ("Mesh Terrain", ManageTool::Mesh, true),
            ] {
                let selected = self.terrain_mode.manage_tool == tool;
                let button = egui::Button::new(label)
                    .min_size(egui::vec2(0., 25.))
                    .fill(if selected { BLUE } else { TOOL });
                if ui.add_enabled(enabled, button).clicked() {
                    self.terrain_mode.manage_tool = tool;
                    self.terrain_mode.heightmap_message.clear();
                }
            }
        });
        if self.terrain_mode.manage_tool == ManageTool::Mesh {
            self.mesh_terrain_panel(ui);
            return;
        }
        if let Some(actor) = actor {
            if self.terrain_mode.manage_tool != ManageTool::Transfer {
                self.component_panel(ui, actor);
                return;
            }
        } else {
            self.terrain_mode.manage_tool = ManageTool::Transfer;
        }
        let caption = if actor.is_some() {
            "Import / Export"
        } else {
            "New Landscape"
        };
        egui::Frame::new()
            .fill(TOOL)
            .inner_margin(egui::Margin::same(5))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(caption);
            });
        ui.horizontal(|ui| {
            if actor.is_none() {
                ui.selectable_value(&mut action, HeightmapAction::Create, "Create New");
                ui.selectable_value(&mut action, HeightmapAction::Import, "Import from File");
            } else {
                ui.radio_value(&mut action, HeightmapAction::Import, "Import");
                ui.radio_value(&mut action, HeightmapAction::Export, "Export");
            }
        });
        if self.terrain_mode.heightmap_action != action {
            self.terrain_mode.heightmap_action = action;
            self.terrain_mode.heightmap_message.clear();
            if action == HeightmapAction::Import {
                self.terrain_mode.sample_spacing_m = self.project.terrain_record()
                    .map_or(GridSpec::default(), TerrainRecord::grid).spacing();
            }
            if action == HeightmapAction::Export {
                self.terrain_mode.heightmap_scale = self
                    .project
                    .terrain_edits()
                    .map_or(100., |record| record.heightmap_scale());
            }
        }
        if let Some(actor) = actor {
            if let Some(mut record) = self.project.terrain_edits() {
                let change = ui.checkbox(&mut record.reference_grid, "Neutral Grid Material")
                    .on_hover_text("Preview the terrain with an anti-aliased neutral grid; sculpting and collision are unchanged.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-land-reference-grid"), change.rect));
                if change.changed() {
                    let before = self.project.terrain_edits();
                    match self.project.restore_terrain(record) {
                        Ok(()) => {
                            self.record_terrain_change(before);
                            self.refresh_terrain(actor);
                            self.status = (true, "Landscape material updated".into());
                        }
                        Err(error) => self.status = (false, error.to_string()),
                    }
                }
            }
        }
        if self.terrain_mode.confirm_reset {
            ui.label("Reset Base Surface sculpt and paint? Named sculpt layers and the heightmap are retained.");
            ui.horizontal(|ui| {
                if ui.button("Reset").clicked() {
                    self.terrain_mode.confirm_reset = false;
                    if let Some(actor) = actor {
                        let before = self.project.terrain_edits();
                        match self.project.reset_terrain() {
                            Ok(()) => {
                                self.record_terrain_change(before);
                                self.refresh_terrain(actor);
                                self.status = (true, "Landscape edits reset".into());
                            }
                            Err(err) => self.status = (false, format!("{err:#}")),
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.terrain_mode.confirm_reset = false;
                }
            });
        }

        if action != HeightmapAction::Create {
            let exporting = action == HeightmapAction::Export;
            ui.checkbox(&mut self.terrain_mode.heightmap_flip, "Flip Y Axis");
            ui.label("Heightmap File");
            let path = if exporting {
                &mut self.terrain_mode.heightmap_output
            } else {
                &mut self.terrain_mode.heightmap_input
            };
            let changed = ui
                .horizontal(|ui| {
                    let width = (ui.available_width() - 39.).max(40.);
                    let changed = ui
                        .add(egui::TextEdit::singleline(path).desired_width(width))
                        .changed();
                    #[cfg(target_os = "windows")]
                    if ui.button("...").on_hover_text("Browse").clicked() {
                        let dialog = rfd::FileDialog::new();
                        let chosen = if exporting {
                            dialog
                                .add_filter("16-bit Heightmap", &["png", "r16"])
                                .set_file_name("heightmap.png")
                                .save_file()
                        } else {
                            dialog
                                .add_filter("Heightmap", &["png", "r8", "r16", "raw"])
                                .pick_file()
                        };
                        if let Some(chosen) = chosen {
                            *path = chosen.to_string_lossy().into_owned();
                            return true;
                        }
                    }
                    changed
                })
                .inner;
            if changed {
                self.terrain_mode.heightmap_message.clear();
                self.terrain_mode.heightmap_dimensions = None;
            }
            if !exporting {
                if ui
                    .checkbox(&mut self.terrain_mode.heightmap_tiled, "Tiled heightmap")
                    .changed()
                {
                    self.terrain_mode.heightmap_dimensions = None;
                    self.terrain_mode.heightmap_message.clear();
                }
                ui.horizontal(|ui| {
                    ui.label("Import Type");
                    egui::ComboBox::from_id_salt("terrain-import-type")
                        .selected_text(if self.terrain_mode.heightmap_resample {
                            "Resample to Fit"
                        } else {
                            "Original"
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.terrain_mode.heightmap_resample,
                                false,
                                "Original",
                            );
                            ui.selectable_value(
                                &mut self.terrain_mode.heightmap_resample,
                                true,
                                "Resample to Fit",
                            );
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Import Resolution");
                    let size = self
                        .terrain_mode
                        .heightmap_dimensions
                        .map(|[w, h]| format!("{w} x {h}"))
                        .unwrap_or_else(|| "--".into());
                    ui.monospace(size);
                    if ui.small_button("Validate").clicked() {
                        match self.load_heightmap() {
                            Ok(source) => {
                                self.terrain_mode.heightmap_dimensions =
                                    Some([source.width, source.height]);
                                self.terrain_mode.heightmap_message.clear();
                            }
                            Err(err) => self.terrain_mode.heightmap_message = format!("{err:#}"),
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Heightmap Z Scale");
                ui.add(
                    egui::DragValue::new(&mut self.terrain_mode.heightmap_scale).range(1. ..=1000.),
                );
            });
            ui.small(if exporting {
                "Exports the combined local heights as 16-bit PNG or R16."
            } else {
                "Original keeps source samples. Resample to Fit uses the current grid. Export before changing resolution if the terrain has edits."
            });
        }
        if actor.is_none() {
            for (label, v, speed, limit) in [
                (
                    "Location",
                    &mut self.terrain_mode.placement_position,
                    0.2,
                    10000.,
                ),
                (
                    "Rotation",
                    &mut self.terrain_mode.placement_rotation,
                    0.5,
                    360.,
                ),
            ] {
                ui.horizontal(|ui| {
                    ui.label(label);
                    for (axis, index) in [("X", 0), ("Y", 2), ("Z", 1)] {
                        ui.add(
                            egui::DragValue::new(&mut v[index])
                                .prefix(axis)
                                .speed(speed)
                                .range(-limit..=limit),
                        );
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Uniform Scale");
                ui.add(
                    egui::DragValue::new(&mut self.terrain_mode.placement_scale)
                        .speed(0.02)
                        .range(0.01..=100.),
                );
            });
        }
        if actor.is_none() {
            ui.horizontal(|ui| {
                ui.label("Component Size");
                let quads = &mut self.terrain_mode.create_component_size;
                egui::ComboBox::from_id_salt("landscape-new-component-size")
                    .selected_text(format!("{quads} quads"))
                    .show_ui(ui, |ui| {
                        for size in TerrainRecord::COMPONENT_PRESETS {
                            ui.selectable_value(quads, size, format!("{size} quads"));
                        }
                    });
            });
        }
        if actor.is_none() && (action == HeightmapAction::Create || self.terrain_mode.heightmap_resample && action == HeightmapAction::Import) {
            let menu = ui.menu_button("Size from Sections", |ui| {
                self.terrain_mode.create_layout.controls(ui);
                let calculated = self.terrain_mode.create_layout.dimensions();
                if let Some((quads, [x, z])) = calculated {
                    ui.weak(format!("{x} × {z} samples · {quads} quads per component"));
                } else {
                    ui.colored_label(ERROR, format!("The layout exceeds {MAX_EDITABLE_SIDE} samples on an axis."));
                }
                let apply = ui.add_enabled(calculated.is_some(), egui::Button::new("Use Layout"));
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-land-use-component-layout"), apply.rect));
                if apply.clicked() {
                    if let Some((quads, dimensions)) = calculated {
                        self.terrain_mode.create_component_size = quads;
                        self.terrain_mode.create_grid_dimensions = dimensions;
                        ui.close_menu();
                    }
                }
            }).response;
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-land-component-layout"), menu.rect));
            menu.on_hover_text("Calculate an exact grid from sections and whole components");
            ui.horizontal(|ui| {
                ui.label("Grid Samples");
                for (label, n) in ["X ", "Z "].into_iter().zip(&mut self.terrain_mode.create_grid_dimensions) {
                    ui.add(egui::DragValue::new(n).prefix(label).range(2..=MAX_EDITABLE_SIDE));
                }
            });
        }
        if action != HeightmapAction::Export {
            ui.horizontal(|ui| {
                ui.label("Sample Spacing");
                for (label, m) in ["X ", "Z "].into_iter().zip(&mut self.terrain_mode.sample_spacing_m) {
                    ui.add(egui::DragValue::new(m).prefix(label).suffix(" m").speed(0.05).range(0.1..=64.));
                }
            });
        }
        let existing = self.project.terrain_record();
        let source_size = self.terrain_mode.heightmap_dimensions.map(|[x, z]| [x as usize, z as usize]);
        let [width, depth] = if action == HeightmapAction::Import && !self.terrain_mode.heightmap_resample {
            source_size.unwrap_or_else(|| existing.map_or(self.terrain_mode.create_grid_dimensions, |r| r.grid().dimensions()))
        } else {
            existing.map_or(self.terrain_mode.create_grid_dimensions, |r| r.grid().dimensions())
        };
        let size = existing.map_or(self.terrain_mode.create_component_size, TerrainRecord::component_quads) as usize;
        let columns = (width - 1).div_ceil(size);
        let rows = (depth - 1).div_ceil(size);
        ui.label(format!("Overall Resolution: {width} × {depth}"));
        ui.label(format!("Components: {columns} × {rows} ({})", columns * rows));
        let spacing = if action == HeightmapAction::Export {
            existing.map(|r| r.grid().spacing()).unwrap_or(self.terrain_mode.sample_spacing_m)
        } else { self.terrain_mode.sample_spacing_m };
        let scale = actor.map(|i| self.project.actors[i].effective_scale())
            .unwrap_or(Vec3::splat(self.terrain_mode.placement_scale));
        ui.weak(format!("Surface size: {:.1} × {:.1} m",
            (width - 1) as f32 * spacing[0] * scale.x,
            (depth - 1) as f32 * spacing[1] * scale.z));

        if width > MAX_EDITABLE_SIDE || depth > MAX_EDITABLE_SIDE {
            ui.weak("Source exceeds the editable limit. Choose Resample to Fit to import it.");
        }
        let label = match action {
            HeightmapAction::Create => "Create",
            HeightmapAction::Import => "Import",
            HeightmapAction::Export => "Export",
        };
        if !self.terrain_mode.heightmap_message.is_empty() {
            ui.colored_label(C::LIGHT_RED, &self.terrain_mode.heightmap_message);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let button = egui::Button::new(label).fill(C::from_rgb(0, 105, 197));
            let response = ui.add(button);
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    egui::Id::new(("test-landscape-manage", label)),
                    response.rect,
                )
            });
            if response.clicked() {
                if let Err(err) = self.apply_landscape_manage(action, actor) {
                    self.terrain_mode.heightmap_message = format!("{err:#}");
                } else {
                    self.terrain_mode.heightmap_message.clear();
                }
            }
        });
        if actor.is_some() {
            self.history_buttons(ui);
        }
    }

    fn apply_landscape_manage(
        &mut self,
        action: HeightmapAction,
        actor: Option<usize>,
    ) -> anyhow::Result<()> {
        let scale = self.terrain_mode.heightmap_scale;
        let flip = self.terrain_mode.heightmap_flip;
        if action == HeightmapAction::Export {
            let path = std::path::Path::new(self.terrain_mode.heightmap_output.trim());
            let pixels = self.project.landscape_heightmap_pixels(scale, flip)?;
            let grid = self.project.terrain_record().expect("height pixels require a record").grid();
            heightmap::export_dimensions(path, grid.dimensions(), &pixels)?;
            self.status = (true, "Landscape heightmap exported".into());
            return Ok(());
        }
        let creating = actor.is_none();
        let before = self.project.terrain_edits();
        let actor = if action == HeightmapAction::Import {
            let source = self.load_heightmap()?;
            self.terrain_mode.heightmap_dimensions = Some([source.width, source.height]);
            let resample = self.terrain_mode.heightmap_resample;
            let [width, depth] = if resample {
                before.as_ref().map_or(self.terrain_mode.create_grid_dimensions, |r| r.grid().dimensions())
            } else {
                [source.width as usize, source.height as usize]
            };
            let grid = GridSpec::new(width, depth, self.terrain_mode.sample_spacing_m)?;
            let pixels = source.onto_dimensions(grid.dimensions(), flip, resample)?;
            let mut record = before.clone().unwrap_or_else(TerrainRecord::flat)
                .with_native_heightmap(grid, pixels, scale)?;
            if creating {
                record.set_component_quads(self.terrain_mode.create_component_size)?;
            }
            if let Some(actor) = actor {
                self.project.restore_terrain(record)?;
                self.record_terrain_change(before);
                actor
            } else {
                self.project.create_terrain_with_record(Some(record))?
            }
        } else {
            let [width, depth] = self.terrain_mode.create_grid_dimensions;
            let grid = GridSpec::new(width, depth, self.terrain_mode.sample_spacing_m)?;
            let mut record = TerrainRecord::flat().with_grid(grid)?;
            record.set_component_quads(self.terrain_mode.create_component_size)?;
            self.project.create_terrain_with_record(Some(record))?
        };
        if creating {
            let instance = &mut self.project.actors[actor];
            instance.position = self.terrain_mode.placement_position;
            instance.rotation = self.terrain_mode.placement_rotation;
            instance.scale = self.terrain_mode.placement_scale;
        }
        self.refresh_terrain(actor);
        self.terrain_mode.page = Page::Sculpt;
        self.terrain_mode.ramp_start = None;
        self.terrain_mode.copy_source = None;
        self.terrain_mode.last_stamp = None;
        self.terrain_mode.flatten_height = None;
        self.terrain_mode.selected_component = None;
        self.select_actor(actor);
        if creating {
            self.frame_selected();
        }
        self.status = (
            true,
            if action == HeightmapAction::Create {
                "Landscape created"
            } else {
                "Landscape heightmap imported"
            }
            .into(),
        );
        Ok(())
    }

    fn sculpt_layers_panel(&mut self, ui: &mut egui::Ui, actor: usize) {
        let Some(before) = self.project.terrain_edits() else { return; };
        let mut record = before.clone();
        let mut change: Option<anyhow::Result<()>> = None;
        egui::CollapsingHeader::new("Sculpt Edit Layers").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                let id = ui.id().with("new-sculpt-layer");
                let mut name = ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                ui.add(egui::TextEdit::singleline(&mut name).char_limit(40)
                    .hint_text("Layer name").desired_width(130.));
                let add = ui.add_enabled(record.sculpt_layers().len() < crate::landscape::MAX_SCULPT_LAYERS,
                    egui::Button::new("Add Layer"));
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-sculpt-layer-add"), add.rect));
                if add.clicked() {
                    let generated = (1..=crate::landscape::MAX_SCULPT_LAYERS + 1)
                        .map(|n| format!("Sculpt Layer {n}"))
                        .find(|candidate| !record.sculpt_layers().iter().any(|layer|
                            layer.name.eq_ignore_ascii_case(candidate)))
                        .unwrap_or_else(|| "New Sculpt Layer".into());
                    let result = record.add_sculpt_layer(if name.trim().is_empty() { &generated } else { &name });
                    if result.is_ok() { name.clear(); }
                    change = Some(result);
                }
                ui.ctx().data_mut(|d| d.insert_temp(id, name));
            });
            let base = ui.selectable_label(record.active_sculpt_layer().is_none(), "Base Surface");
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-sculpt-layer-base"), base.rect));
            if base.clicked() && record.active_sculpt_layer().is_some() {
                change = Some(record.select_sculpt_layer(None));
            }
            egui::ScrollArea::vertical().id_salt("sculpt-layer-list").max_height(133.).show(ui, |ui| {
                for index in 0..record.sculpt_layers().len() {
                    let layer = &record.sculpt_layers()[index];
                    let (mut visible, mut weight) = (layer.visible, layer.weight_percent);
                    let mut rename = None;
                    let mut select = false;
                    ui.push_id(index, |ui| ui.horizontal(|ui| {
                        let toggle = ui.checkbox(&mut visible, "");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-sculpt-layer-visible", index)), toggle.rect));
                        toggle.on_hover_text("Show this sculpt layer");
                        let item = ui.selectable_label(record.active_sculpt_layer() == Some(index), &layer.name);
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-sculpt-layer-select", index)), item.rect));
                        select = item.clicked();
                        ui.menu_button(format!("{}%", layer.weight_percent), |ui| {
                            ui.weak(format!("{} edited samples", layer.sample_count()));
                            for percent in [0, 25, 50, 75, 100] {
                                if ui.selectable_value(&mut weight, percent, format!("{percent}%")).clicked() {
                                    ui.close_menu();
                                }
                            }
                            ui.separator();
                            let id = ui.id().with("sculpt-rename");
                            let mut draft = ui.ctx().data(|d| d.get_temp::<String>(id))
                                .unwrap_or_else(|| layer.name.clone());
                            ui.add(egui::TextEdit::singleline(&mut draft).char_limit(40));
                            ui.ctx().data_mut(|d| d.insert_temp(id, draft.clone()));
                            if ui.button("Rename").clicked() {
                                rename = Some(draft);
                                ui.close_menu();
                            }
                        });
                    }));
                    if visible != layer.visible || weight != layer.weight_percent || rename.is_some() {
                        let name = rename.unwrap_or_else(|| layer.name.clone());
                        change = Some(record.modify_sculpt_layer(index, &name, visible, weight));
                    } else if select && record.active_sculpt_layer() != Some(index) {
                        change = Some(record.select_sculpt_layer(Some(index)));
                    }
                }
            });
            if let Some(index) = record.active_sculpt_layer() {
                let layer = &record.sculpt_layers()[index];
                if !layer.visible || layer.weight_percent != 100 {
                    ui.weak("Unhide the layer and set its weight to 100% to sculpt it.");
                }
                ui.weak("Color, material weights and holes are edited separately.");
            }
        });
        if let Some(change) = change {
            match change.and_then(|()| self.project.restore_terrain(record)) {
                Ok(()) => {
                    self.record_terrain_change(Some(before));
                    self.refresh_terrain(actor);
                    self.terrain_mode.ramp_start = None;
                    self.terrain_mode.flatten_height = None;
                    self.terrain_mode.copy_source = None;
                    self.status = (true, "Sculpt layers updated".into());
                }
                Err(error) => self.status = (false, error.to_string()),
            }
        }
    }

    pub(super) fn terrain_panel(&mut self, ui: &mut egui::Ui) {
        if self.project.terrain_actor().is_none() {
            self.terrain_mode.page = Page::Manage;
        }
        ui.horizontal(|ui| {
            for (page, label) in [
                (Page::Manage, "Manage"),
                (Page::Sculpt, "Sculpt"),
                (Page::Paint, "Paint"),
            ] {
                let tab = ui.selectable_value(&mut self.terrain_mode.page, page, label);
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("test-terrain-tab", label)), tab.rect)
                });
                if tab.changed() {
                    self.terrain_mode.ramp_start = None;
                }
            }
        });
        ui.separator();
        let terrain = self.project.terrain_actor();
        if self.terrain_mode.page == Page::Manage || terrain.is_none() {
            self.landscape_manage(ui, terrain);
            return;
        }

        if self.terrain_mode.page == Page::Sculpt {
            if let Some(actor) = terrain { self.sculpt_layers_panel(ui, actor); }
            ui.separator();
            ui.strong("Sculpt Tools");
            let panel_width = ui.available_width();
            let width = ((panel_width - 9.) / 4.).clamp(40., 68.);
            for row in Sculpt::GRID {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    for tool in row {
                        let response = tool_button(ui, tool, self.terrain_mode.tool == tool, width);
                        #[cfg(test)]
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                egui::Id::new(("test-terrain-tool", tool.label())),
                                response.rect,
                            )
                        });
                        if response.clicked() {
                            self.terrain_mode.tool = tool;
                            self.terrain_mode.ramp_start = None;
                            self.terrain_mode.last_stamp = None;
                            self.terrain_mode.flatten_height = None;
                        }
                    }
                });
                ui.add_space(2.);
            }
            ui.small(self.terrain_mode.tool.hint());
            match self.terrain_mode.tool {
                Sculpt::Ramp => {
                    if self.terrain_mode.ramp_start.is_some() {
                        ui.label("Start captured; click the ramp end.");
                        if ui.small_button("Reset ramp start").clicked() {
                            self.terrain_mode.ramp_start = None;
                        }
                    } else {
                        ui.label("Click a ramp start on the landscape.");
                    }
                }
                Sculpt::Noise => {
                    ui.horizontal(|ui| {
                        ui.label("Noise Seed");
                        ui.add(egui::DragValue::new(&mut self.terrain_mode.noise_seed));
                    });
                }
                Sculpt::Visibility => {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.terrain_mode.restore_holes, false, "Cut");
                        ui.selectable_value(&mut self.terrain_mode.restore_holes, true, "Restore");
                    });
                }
                Sculpt::Mirror => {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                matches!(self.terrain_mode.mirror_axis, MirrorAxis::X),
                                "X",
                            )
                            .clicked()
                        {
                            self.terrain_mode.mirror_axis = MirrorAxis::X;
                        }
                        if ui
                            .selectable_label(
                                matches!(self.terrain_mode.mirror_axis, MirrorAxis::Z),
                                "Z",
                            )
                            .clicked()
                        {
                            self.terrain_mode.mirror_axis = MirrorAxis::Z;
                        }
                        ui.add(
                            egui::DragValue::new(&mut self.terrain_mode.mirror_plane)
                                .prefix("Plane ")
                                .speed(0.2)
                                .range(-250. ..=250.),
                        );
                    });
                }
                Sculpt::Copy => {
                    if let Some(p) = self.terrain_mode.copy_source {
                        ui.horizontal(|ui| {
                            ui.label(format!("Source: {:.1}, {:.1}", p.x, p.z));
                            if ui.small_button("Clear").clicked() {
                                self.terrain_mode.copy_source = None;
                            }
                        });
                    } else {
                        ui.label("Click on the terrain to set the source.");
                    }
                }
                _ => {}
            }
        } else {
            let [width, depth] = self.project.terrain_record().expect("Landscape selected").grid().dimensions();
            self.landscape_weight_layers(ui, terrain.unwrap(), width, depth);
            ui.strong("Surface Tint");
            ui.small("Paint a blended surface tint onto the landscape.");
            ui.horizontal(|ui| {
                ui.label("Surface Tint");
                ui.color_edit_button_srgba(&mut self.terrain_mode.tint);
            });
            ui.horizontal_wrapped(|ui| {
                for (color, name) in [
                    (C::from_rgb(150, 166, 108), "Grass"),
                    (C::from_rgb(219, 193, 150), "Sand"),
                    (C::from_rgb(161, 161, 169), "Stone"),
                ] {
                    if ui.small_button(name).clicked() {
                        self.terrain_mode.tint = color;
                    }
                }
            });
        }
        ui.separator();
        let sculpt = self.terrain_mode.page == Page::Sculpt;
        let shape = &mut self.terrain_mode.brush.shape;
        ui.horizontal(|ui| {
            ui.label("Brush Type");
            let name = match shape {
                BrushShape::Circle => "Circle",
                BrushShape::Square => "Square",
                BrushShape::Diamond => "Diamond",
            };
            egui::ComboBox::from_id_salt("terrain-brush-shape")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (variant, label) in [
                        (BrushShape::Circle, "Circle"),
                        (BrushShape::Square, "Square"),
                        (BrushShape::Diamond, "Diamond"),
                    ] {
                        if ui.selectable_label(*shape == variant, label).clicked() {
                            *shape = variant;
                        }
                    }
                });
        });
        let curve = &mut self.terrain_mode.brush.curve;
        ui.horizontal(|ui| {
            ui.label("Falloff Type");
            let name = match curve {
                Falloff::Smooth => "Smooth",
                Falloff::Linear => "Linear",
                Falloff::Spherical => "Spherical",
                Falloff::Tip => "Tip",
            };
            egui::ComboBox::from_id_salt("terrain-falloff-curve")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (variant, label) in [
                        (Falloff::Smooth, "Smooth"),
                        (Falloff::Linear, "Linear"),
                        (Falloff::Spherical, "Spherical"),
                        (Falloff::Tip, "Tip"),
                    ] {
                        if ui.selectable_label(*curve == variant, label).clicked() {
                            *curve = variant;
                        }
                    }
                });
        });
        ui.separator();
        ui.strong("Tool Settings");
        ui.add(
            egui::Slider::new(&mut self.terrain_mode.brush.strength, 0. ..=1.)
                .text("Tool Strength"),
        );
        if sculpt {
            ui.add_enabled(
                self.terrain_mode.tool == Sculpt::Raise,
                egui::Checkbox::new(&mut self.terrain_mode.brush.clay, "Use Clay Brush"),
            )
            .on_hover_text("Available for Sculpt. Targets a smooth, capped mound.");
        }
        ui.separator();
        ui.strong("Brush Settings");
        ui.add(
            egui::Slider::new(&mut self.terrain_mode.brush.radius, 1. ..=40.).text("Brush Size"),
        );
        ui.add(
            egui::Slider::new(&mut self.terrain_mode.brush.falloff, 0. ..=1.).text("Brush Falloff"),
        );
        ui.small("Resize with [ and ]. Right-drag to pan.");
        ui.separator();
        ui.collapsing("Layers", |ui| {
            ui.label("Base terrain · read-only");
            ui.label(if sculpt { "Height edits · active" } else { "Tint edits · active" });
            ui.weak("Edits are saved with the landscape. Stacking and blending additional landscape layers is not available.");
        });
        self.history_buttons(ui);
    }

    fn history_buttons(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.terrain_mode.undo.is_empty(),
                    egui::Button::new("Undo"),
                )
                .on_hover_text("Undo terrain stroke (Ctrl+Z)")
                .clicked()
            {
                self.terrain_history(false);
            }
            if ui
                .add_enabled(
                    !self.terrain_mode.redo.is_empty(),
                    egui::Button::new("Redo"),
                )
                .on_hover_text("Redo terrain stroke (Ctrl+Y)")
                .clicked()
            {
                self.terrain_history(true);
            }
        });
    }

    pub(super) fn record_terrain_change(&mut self, snapshot: Option<TerrainRecord>) {
        if let Some(snapshot) = snapshot {
            self.terrain_mode.undo.push_back(snapshot);
            if self.terrain_mode.undo.len() > 24 {
                self.terrain_mode.undo.pop_front();
            }
            self.terrain_mode.redo.clear();
        }
    }

    pub(super) fn terrain_history_available(&self, redo: bool) -> bool {
        !self.terrain_mode.stroke_recorded
            && if redo {
                !self.terrain_mode.redo.is_empty()
            } else {
                !self.terrain_mode.undo.is_empty()
            }
    }

    pub(super) fn terrain_history(&mut self, redo: bool) {
        let Some(actor) = self.project.terrain_actor() else {
            return;
        };
        let Some(current) = self.project.terrain_edits() else {
            return;
        };
        let snapshot = if redo {
            self.terrain_mode.redo.pop()
        } else {
            self.terrain_mode.undo.pop_back()
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        match self.project.restore_terrain(snapshot) {
            Ok(()) => {
                if redo {
                    self.terrain_mode.undo.push_back(current);
                } else {
                    self.terrain_mode.redo.push(current);
                }
                self.refresh_terrain(actor);
                self.status = (
                    true,
                    if redo {
                        "Terrain change redone"
                    } else {
                        "Terrain change undone"
                    }
                    .into(),
                );
            }
            Err(err) => self.status = (false, format!("{err:#}")),
        }
    }

    pub(super) fn refresh_terrain(&mut self, actor: usize) {
        let asset = self.project.actors[actor].asset;
        let updated = self
            .gpu
            .upload_landscape(&self.project.assets[asset].mesh, false);
        if let Some(slot) = self.meshes.get_mut(asset) {
            *slot = updated;
        } else {
            debug_assert_eq!(asset, self.meshes.len());
            self.meshes.push(updated);
        }
        self.gpu.outdoor = self.project.outdoor;
        self.dirty = true;
    }

    pub(super) fn update_terrain_brush(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        response: &egui::Response,
        pointer: Option<Pos2>,
    ) -> Option<(usize, Vec3)> {
        let (down, now, invert, released, alt) = ctx.input(|i| {
            (
                i.pointer.primary_down(),
                i.time,
                i.modifiers.shift,
                i.pointer.primary_released(),
                i.modifiers.alt,
            )
        });
        if !down || released {
            self.terrain_mode.last_stamp = None;
            self.terrain_mode.stroke_recorded = false;
            self.terrain_mode.flatten_height = None;
        } else if pointer.is_none() {
            self.terrain_mode.last_stamp = None;
        }
        let pointer = pointer?;
        let actor = self.project.terrain_actor()?;
        let (eye, ray) = self.world_ray(rect, pointer);
        let hit = if self.terrain_mode.tool == Sculpt::Visibility
            && self.terrain_mode.page == Page::Sculpt
        {
            self.project.terrain_hit_through_holes(actor, eye, ray)?
        } else {
            self.project.terrain_hit(actor, eye, ray)?
        };
        let tool = self.terrain_mode.tool;
        let on_sculpt = self.terrain_mode.page == Page::Sculpt;
        let clicked = response.clicked_by(egui::PointerButton::Primary);
        if on_sculpt && tool == Sculpt::Ramp {
            if clicked {
                if let Some(start) = self.terrain_mode.ramp_start.take() {
                    self.terrain_stamps(actor, &[hit], Brush::Ramp { start, end: hit });
                } else {
                    self.terrain_mode.ramp_start = Some(hit);
                    self.status = (true, "Ramp start set; click the end".into());
                }
            }
        } else if on_sculpt && tool == Sculpt::Select {
            if clicked {
                self.select_actor(actor);
                self.status = (
                    true,
                    format!(
                        "Selected landscape · local {:.1}, {:.1}, {:.1}",
                        hit.x, hit.y, hit.z
                    ),
                );
            }
        } else if on_sculpt
            && tool == Sculpt::Copy
            && (alt || self.terrain_mode.copy_source.is_none())
        {
            if clicked {
                self.terrain_mode.copy_source = Some(hit);
                self.status = (
                    true,
                    "Copy source sampled; drag over the destination".into(),
                );
            }
        } else if down && response.is_pointer_button_down_on() {
            let layer = if on_sculpt {
                None
            } else {
                self.landscape_weight_target(ctx).and_then(|name| {
                    self.project
                        .terrain_weight_layers()?
                        .layers()
                        .iter()
                        .position(|layer| layer.name == name)
                })
            };
            let state = &mut self.terrain_mode;
            let dwell = state.last_stamp.is_none_or(|(t, p)| {
                now - t >= 1. / 16.
                    || (now - t >= 1. / 32.
                        && p.distance_squared(hit) >= (state.brush.radius * 0.32).powi(2))
            });
            if dwell {
                let brush = if !on_sculpt {
                    if let Some(layer) = layer {
                        Some(Brush::LayerWeight {
                            layer,
                            subtract: invert,
                        })
                    } else {
                        let rgba = egui::Rgba::from(state.tint);
                        Some(Brush::Paint([rgba.r(), rgba.g(), rgba.b()]))
                    }
                } else {
                    match tool {
                        Sculpt::Raise if invert => Some(Brush::Lower),
                        Sculpt::Raise => Some(Brush::Raise),
                        Sculpt::Erase => Some(Brush::Erase),
                        Sculpt::Smooth => Some(Brush::Smooth),
                        Sculpt::Flatten => Some(Brush::Flatten),
                        Sculpt::Erosion => Some(Brush::Erosion),
                        Sculpt::Hydro => Some(Brush::Hydro),
                        Sculpt::Noise => Some(Brush::Noise {
                            seed: state.noise_seed,
                        }),
                        Sculpt::Visibility => Some(Brush::Visibility {
                            hidden: !(invert || state.restore_holes),
                        }),
                        Sculpt::Mirror => Some(Brush::Mirror {
                            axis: state.mirror_axis,
                            plane: state.mirror_plane,
                        }),
                        Sculpt::Copy => state.copy_source.map(|source| Brush::Copy { source }),
                        _ => None,
                    }
                };
                let previous_hit = state.last_stamp.replace((now, hit)).map(|(_, point)| point);
                let radius = state.brush.radius;
                let mut brush_hit = hit;
                if matches!(brush, Some(Brush::Flatten)) {
                    brush_hit.y = *state.flatten_height.get_or_insert(hit.y);
                }
                if let Some(brush) = brush {
                    let mut points = [brush_hit; 8];
                    let mut count = 1;
                    if let Some(previous) = previous_hit {
                        let distance =
                            glam::Vec2::new(previous.x - hit.x, previous.z - hit.z).length();
                        if distance <= radius * 3. {
                            let spacing = (radius * 0.24).max(0.5);
                            count = ((distance / spacing).ceil() as usize).clamp(1, points.len());
                            for (i, point) in points[..count].iter_mut().enumerate() {
                                *point = previous.lerp(brush_hit, (i + 1) as f32 / count as f32);
                                if matches!(brush, Brush::Flatten) {
                                    point.y = brush_hit.y;
                                }
                            }
                        }
                    }
                    self.terrain_stamps(actor, &points[..count], brush);
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(62));
        }
        Some((actor, hit))
    }

    fn terrain_stamps(&mut self, actor: usize, hits: &[Vec3], brush: Brush) {
        let settings = self.terrain_mode.brush;
        let snapshot = if self.terrain_mode.stroke_recorded {
            None
        } else {
            self.project.terrain_edits()
        };
        match self
            .project
            .brush_terrain_path(actor, hits, settings, brush)
        {
            Ok(true) => {
                self.record_terrain_change(snapshot);
                self.terrain_mode.stroke_recorded = true;
                self.refresh_terrain(actor);
                if matches!(brush, Brush::Erosion | Brush::Hydro) {
                    self.status = (true, "Terrain erosion applied".into());
                }
            }
            Ok(false)
                if !self.terrain_mode.stroke_recorded
                    && matches!(brush, Brush::Erosion | Brush::Hydro) =>
            {
                self.status = (
                    true,
                    "No downhill change here. Sculpt a hill or brush across a slope.".into(),
                );
            }
            Ok(false) => {}
            Err(err) => self.status = (false, format!("{err:#}")),
        }
    }

    pub(super) fn paint_selected_landscape_component(&self, ui: &egui::Ui, rect: Rect) {
        if self.modes.active != modes::EditorMode::Landscape
            || self.terrain_mode.page != Page::Manage
            || !matches!(
                self.terrain_mode.manage_tool,
                ManageTool::Select | ManageTool::Delete | ManageTool::Add
            )
        {
            return;
        }
        let (Some([x, z]), Some(actor), Some(record)) = (
            self.terrain_mode.selected_component,
            self.project.terrain_actor(),
            self.project.terrain_record(),
        ) else {
            return;
        };
        let [columns, rows] = record.component_counts();
        if x >= columns || z >= rows {
            return;
        }
        let p = record.component_center(x, z);
        let y = self.project.terrain_local_height(p.x, p.y).unwrap_or(0.);
        let matrix = self
            .camera
            .matrix_for(rect.width() / rect.height(), self.free_view_config())
            * self.project.actors[actor].transform();
        let clip = matrix * Vec3::new(p.x, y, p.y).extend(1.);
        if clip.w <= 0.001 {
            return;
        }
        let ndc = clip.truncate() / clip.w;
        let point = rect.center() + egui::vec2(ndc.x * rect.width(), -ndc.y * rect.height()) * 0.5;
        if rect.contains(point) {
            let painter = ui.painter_at(rect);
            painter.circle_stroke(point, 6., Stroke::new(2_f32, C::LIGHT_GREEN));
            painter.text(
                point + egui::vec2(10., 0.),
                egui::Align2::LEFT_CENTER,
                format!("Component {x}, {z}"),
                egui::FontId::proportional(12.),
                C::WHITE,
            );
        }
    }

    pub(super) fn paint_new_landscape_preview(&self, ui: &egui::Ui, rect: Rect) {
        if self.modes.active != modes::EditorMode::Landscape
            || self.terrain_mode.page != Page::Manage
            || self.terrain_mode.manage_tool != ManageTool::Transfer
            || self.project.terrain_actor().is_some()
        {
            return;
        }
        let [width, depth] = if self.terrain_mode.heightmap_action == HeightmapAction::Import && !self.terrain_mode.heightmap_resample {
            self.terrain_mode.heightmap_dimensions.map(|[w, d]| [w as usize, d as usize]).unwrap_or(self.terrain_mode.create_grid_dimensions)
        } else { self.terrain_mode.create_grid_dimensions };
        let Ok(grid) = GridSpec::new(width, depth, self.terrain_mode.sample_spacing_m) else { return; };
        let quads = self.terrain_mode.create_component_size as usize;
        let matrix = self.camera.matrix_for(
            rect.width().max(1.) / rect.height().max(1.),
            self.free_view_config(),
        ) * self.terrain_mode.placement_matrix();
        let project = |p: Vec3| -> Option<Pos2> {
            let clip = matrix * p.extend(1.);
            if clip.w <= 0.001 || clip.z < 0. {
                return None;
            }
            let v = (clip.truncate() / clip.w).clamp(Vec3::splat(-8.), Vec3::splat(8.));
            Some(rect.center() + egui::vec2(v.x * rect.width(), -v.y * rect.height()) * 0.5)
        };
        let painter = ui.painter_at(rect);
        let colors = [C::from_rgba_unmultiplied(73, 186, 70, 86), C::from_rgb(109, 235, 82)];
        let to_world = |p: glam::Vec2| Vec3::new(p.x, 0., p.y);
        for axis in 0..2 {
            let side = [width, depth][axis];
            let lines = (0..side).step_by((side / 40).max(4))
                .chain((0..side).step_by(quads))
                .chain(std::iter::once(side - 1))
                .collect::<std::collections::BTreeSet<_>>();
            for i in lines {
                let major = i % quads == 0 || i == side - 1;
                let stroke = Stroke::new(if major { 1.6_f32 } else { 0.65_f32 }, colors[usize::from(major)]);
                let (a, b) = if axis == 0 { (grid.point(i, 0), grid.point(i, depth - 1)) }
                    else { (grid.point(0, i), grid.point(width - 1, i)) };
                // Split the line to retain a visible portion near the camera clip plane.
                for j in 0..16 {
                    if let (Some(a), Some(b)) = (
                        project(to_world(a.lerp(b, j as f32 / 16.))),
                        project(to_world(a.lerp(b, (j + 1) as f32 / 16.))),
                    ) { painter.line_segment([a, b], stroke); }
                }
            }
        }
        if let Some(center) = project(Vec3::ZERO) {
            painter.circle_stroke(center, 4., Stroke::new(1.5_f32, C::WHITE));
        }
    }

    pub(super) fn paint_terrain_cursor(&self, ui: &egui::Ui, rect: Rect, actor: usize, hit: Vec3) {
        let matrix = self.camera.matrix_for(
            rect.width().max(1.) / rect.height().max(1.),
            self.free_view_config(),
        ) * self.project.actors[actor].transform();
        let project = |local: Vec3| {
            let clip = matrix * local.extend(1.);
            (clip.w > 0.0001).then(|| {
                let ndc = clip.truncate() / clip.w;
                rect.center() + egui::vec2(ndc.x * rect.width(), -ndc.y * rect.height()) * 0.5
            })
        };
        let painter = ui.painter_at(rect);
        let base = 1. - self.terrain_mode.brush.falloff.clamp(0., 1.);
        for (fraction, width, opacity) in [(1.0_f32, 1.6_f32, 220), (base, 1.0, 145)] {
            if opacity != 220 && !(0.04..=0.96).contains(&fraction) {
                continue;
            }
            let r = fraction * self.terrain_mode.brush.radius;
            let mut previous = None;
            for i in 0..=48 {
                let t = i as f32 / 48. * std::f32::consts::TAU;
                let (dx, dz) = t.sin_cos();
                let shape = match self.terrain_mode.brush.shape {
                    BrushShape::Circle => 1.,
                    BrushShape::Square => 1. / dx.abs().max(dz.abs()),
                    BrushShape::Diamond => 1. / (dx.abs() + dz.abs()),
                };
                let x = hit.x + dx * r * shape;
                let z = hit.z + dz * r * shape;
                let screen = self
                    .project
                    .terrain_local_height(x, z)
                    .and_then(|y| project(Vec3::new(x, y + 0.08, z)));
                if let (Some(from), Some(to)) = (previous, screen) {
                    painter
                        .line_segment([from, to], Stroke::new(width, C::from_white_alpha(opacity)));
                }
                previous = screen;
            }
        }
        let guide = if self.terrain_mode.page == Page::Sculpt {
            match self.terrain_mode.tool {
                Sculpt::Ramp => self.terrain_mode.ramp_start,
                Sculpt::Copy => self.terrain_mode.copy_source,
                _ => None,
            }
        } else {
            None
        };
        if let Some((a, b)) = guide.and_then(project).zip(project(hit)) {
            let accent = C::from_rgb(85, 174, 244);
            painter.line_segment([a, b], Stroke::new(1.4_f32, accent));
            painter.circle_filled(a, 4., accent);
        }
        if let Some(center) = project(hit) {
            painter.circle_filled(center, 2., C::WHITE);
        }
    }
}

fn tool_button(ui: &mut egui::Ui, tool: Sculpt, selected: bool, width: f32) -> egui::Response {
    let response = ui
        .add(
            egui::Button::new("")
                .fill(if selected { BLUE } else { TOOL })
                .min_size(egui::vec2(width, 45.)),
        )
        .on_hover_text(tool.hint());
    let rect = response.rect;
    let ink = if selected { C::WHITE } else { TEXT };
    let paint = ui.painter();
    let origin = rect.center_top() + egui::vec2(0., 16.);
    let line = |points: &[[f32; 2]]| {
        paint.add(egui::Shape::line(
            points
                .iter()
                .map(|[x, y]| origin + egui::vec2(*x, *y))
                .collect(),
            Stroke::new(1.5_f32, ink),
        ))
    };
    match tool {
        Sculpt::Raise => {
            line(&[[-11., 6.], [-4., 4.], [2., -8.], [8., 5.], [12., 6.]]);
            line(&[[2., -8.], [2., 3.]]);
        }
        Sculpt::Erase => {
            line(&[[-9., 2.], [1., -8.], [8., -2.], [-2., 8.], [-9., 2.]]);
            line(&[[-5., -2.], [2., 4.], [12., 4.]]);
        }
        Sculpt::Smooth => {
            line(&[
                [-11., 4.],
                [-7., 2.],
                [-2., -4.],
                [3., -7.],
                [7., -6.],
                [11., -2.],
            ]);
            line(&[[-10., 8.], [10., 8.]]);
        }
        Sculpt::Flatten => {
            line(&[[-11., 5.], [-5., -2.], [5., -2.], [11., 5.]]);
            line(&[[-5., -6.], [5., -6.]]);
        }
        Sculpt::Ramp => {
            line(&[[-10., 6.], [10., -5.], [10., 6.], [-10., 6.]]);
        }
        Sculpt::Erosion => {
            line(&[[-10., 7.], [-4., -7.], [11., 7.]]);
            line(&[[1., 0.], [5., 5.], [8., 3.]]);
        }
        Sculpt::Hydro => {
            line(&[
                [0., -8.],
                [-6., 0.],
                [-7., 4.],
                [-2., 8.],
                [3., 8.],
                [7., 4.],
                [6., 0.],
                [0., -8.],
            ]);
        }
        Sculpt::Noise => {
            line(&[
                [-11., 5.],
                [-8., -4.],
                [-3., 5.],
                [0., -7.],
                [4., 4.],
                [7., -2.],
                [11., 6.],
            ]);
        }
        Sculpt::Visibility => {
            line(&[
                [-11., 0.],
                [-4., -6.],
                [4., -6.],
                [11., 0.],
                [4., 6.],
                [-4., 6.],
                [-11., 0.],
            ]);
            paint.circle_filled(origin, 2.3, ink);
        }
        Sculpt::Mirror => {
            line(&[[0., -8.], [0., 8.]]);
            line(&[[-4., -5.], [-10., 5.], [-4., 5.]]);
            line(&[[4., -5.], [10., 5.], [4., 5.]]);
        }
        Sculpt::Copy => {
            line(&[[-8., 3.], [-8., -7.], [4., -7.], [4., -3.]]);
            line(&[[-3., 7.], [-3., -3.], [9., -3.], [9., 7.], [-3., 7.]]);
        }
        Sculpt::Select => {
            line(&[
                [-6., -8.],
                [-6., 7.],
                [-1., 2.],
                [3., 7.],
                [6., 5.],
                [2., 0.],
                [8., 0.],
                [-6., -8.],
            ]);
        }
    }
    paint.text(
        rect.center_bottom() - egui::vec2(0., 3.),
        egui::Align2::CENTER_BOTTOM,
        tool.label(),
        egui::FontId::proportional(9.5),
        ink,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_layout_has_shared_boundaries_and_rejects_overflow() {
        let layout = ComponentLayout::default();
        assert_eq!(layout.dimensions(), Some((126, [253, 253])));
        assert_eq!(ComponentLayout { count: [2, 1], sections_per_axis: 1, ..layout }.dimensions(),
                   Some((63, [127, 64])));
        assert_eq!(ComponentLayout { count: [32, 2], ..layout }.dimensions(), None);
        assert_eq!(ComponentLayout { count: [0, 2], ..layout }.dimensions(), None);
    }

    #[test]
    #[ignore = "requires native wgpu; clicks a sculpt layer and strokes the real viewport"]
    fn sculpt_layers_ui_hide_undo_and_reopen() -> anyhow::Result<()> {
        let gpu = super::super::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Sculpt Layers")?;
        let record = TerrainRecord::flat().with_grid(GridSpec::new(65, 65, [1.; 2])?)?;
        let actor = project.create_terrain_with_record(Some(record))?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.modes.active = modes::EditorMode::Landscape;
        app.select_actor(actor);
        app.camera = OrbitCamera { target: Vec3::ZERO, distance: 14., yaw: 0., pitch: 0.55, roll: 0., };
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let refresh = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1550., 920.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        let click = |app: &mut Editor, id| {
            for _ in 0..2 { refresh(app, vec![]); }
            let pos = ctx.data(|d| d.get_temp::<Rect>(id)).unwrap().center();
            for pressed in [true, false] {
                refresh(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                }]);
            }
        };
        let baseline = app.project.landscape_heightmap_pixels(100., false)?;
        click(&mut app, egui::Id::new("test-sculpt-layer-add"));
        assert_eq!(app.project.terrain_record().unwrap().active_sculpt_layer(), Some(0));
        click(&mut app, egui::Id::new("test-viewport-rect"));
        let sculpted = app.project.landscape_heightmap_pixels(100., false)?;
        assert_ne!(sculpted, baseline, "viewport stroke did not edit the active layer");
        assert!(app.project.terrain_record().unwrap().sculpt_layers()[0].sample_count() > 0);
        click(&mut app, egui::Id::new(("test-sculpt-layer-visible", 0usize)));
        assert_eq!(app.project.landscape_heightmap_pixels(100., false)?, baseline);
        app.terrain_history(false);
        assert_eq!(app.project.landscape_heightmap_pixels(100., false)?, sculpted);
        app.terrain_history(true);
        assert_eq!(app.project.landscape_heightmap_pixels(100., false)?, baseline);
        assert!(app.save());
        let mut reopened = Project::open_existing(&app.project.root)?;
        assert_eq!(reopened.landscape_heightmap_pixels(100., false)?, baseline);
        let mut record = reopened.terrain_edits().unwrap();
        let layer = &record.sculpt_layers()[0];
        assert!(!layer.visible && layer.sample_count() > 0);
        let name = layer.name.clone();
        record.modify_sculpt_layer(0, &name, true, 100)?;
        reopened.restore_terrain(record)?;
        assert_eq!(reopened.landscape_heightmap_pixels(100., false)?, sculpted);
        Ok(())
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; tests the new Manage sizing controls"]
    fn landscape_manage_creates_whole_components_from_sections() -> anyhow::Result<()> {
        let gpu = super::super::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let project = Project::create(dir.path(), "Section Layout")?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.modes.active = modes::EditorMode::Landscape;
        app.terrain_mode.sample_spacing_m = [1.; 2];
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1550., 900.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        let click = |app: &mut Editor, id| {
            for _ in 0..2 { draw(app, vec![]); }
            let pos = ctx.data(|d| d.get_temp::<Rect>(id)).unwrap().center();
            for pressed in [true, false] {
                draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
        };
        click(&mut app, egui::Id::new("test-land-component-layout"));
        click(&mut app, egui::Id::new("test-land-use-component-layout"));
        assert_eq!(app.terrain_mode.create_grid_dimensions, [253; 2]);
        click(&mut app, egui::Id::new(("test-landscape-manage", "Create")));
        let terrain = app.project.terrain_record().expect("created terrain");
        assert_eq!(terrain.component_counts(), [2; 2]);
        assert_eq!(terrain.component_quads(), 126);
        assert_eq!(terrain.grid().spacing(), [1.; 2]);
        assert!(app.save());
        let saved = Project::open_existing(&app.project.root)?;
        assert_eq!(saved.terrain_record().unwrap().grid().dimensions(), [253; 2]);
        Ok(())
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; exercises the Landscape Manage panel"]
    fn landscape_manage_import_undo_export_and_reopen() -> anyhow::Result<()> {
        landscape_manage_workflow(WIDTH)
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; verifies full resolution and editing across a component junction"]
    fn native_grid_import_sculpt_undo_export_and_reopen() -> anyhow::Result<()> {
        landscape_manage_workflow(253)
    }

    fn landscape_manage_workflow(side: usize) -> anyhow::Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let dir = tempfile::tempdir()?;
        let project = Project::create(dir.path(), "Heightmap Studio")?;
        let root = project.root.clone();
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        app.modes.active = modes::EditorMode::Landscape;
        let src = dir.path().join("hill.r16");
        let out = dir.path().join("combined.png");
        let original = (0..side * side).map(|i| 33200 + (i % 562) as u16).collect::<Vec<_>>();
        heightmap::export(&src, side, &original)?;
        if side == 253 {
            app.terrain_mode.create_component_size = 126;
            app.terrain_mode.sample_spacing_m = [1.0; 2];
        }
        app.terrain_mode.heightmap_input = src.to_string_lossy().into_owned();
        app.terrain_mode.heightmap_output = out.to_string_lossy().into_owned();
        app.terrain_mode.heightmap_action = HeightmapAction::Import;
        app.terrain_mode.placement_position = Vec3::new(4., 2., -3.);
        app.terrain_mode.placement_scale = 1.5;

        let frame = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1550., 880.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
        };
        let fire = |app: &mut Editor, label| {
            for _ in 0..2 {
                frame(app, vec![]);
            }
            let pos = ctx
                .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-landscape-manage", label))))
                .expect("visible manage action")
                .center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        fire(&mut app, "Import");
        let actor = app.project.terrain_actor().expect("created from heightmap");
        assert_eq!(app.project.actors[actor].position, Vec3::new(4., 2., -3.));
        assert_eq!(
            app.project.actors[actor].transform(),
            app.terrain_mode.placement_matrix()
        );
        assert_eq!(
            app.project.landscape_heightmap_pixels(100., false)?,
            original
        );
        assert_eq!(app.selected_actor, Some(actor));

        let g = app.project.terrain_record().unwrap().grid();
        assert_eq!(g.dimensions(), [side; 2]);
        if side == 253 {
            assert_eq!(g.spacing(), [1.; 2]);
            assert_eq!(app.project.terrain_record().unwrap().component_counts(), [2; 2]);
            assert_eq!(app.project.terrain_record().unwrap().component_bounds(0, 0)[0], glam::Vec2::splat(-126.));
        }

        let replacement = vec![36007; side * side];
        let next = dir.path().join("ridge.r16");
        heightmap::export(&next, side, &replacement)?;
        app.terrain_mode.page = Page::Manage;
        app.terrain_mode.heightmap_input = next.to_string_lossy().into_owned();
        fire(&mut app, "Import");
        assert_eq!(
            app.project.landscape_heightmap_pixels(100., false)?,
            replacement
        );
        app.terrain_history(false);
        assert_eq!(
            app.project.landscape_heightmap_pixels(100., false)?,
            original
        );
        app.terrain_history(true);
        assert_eq!(
            app.project.landscape_heightmap_pixels(100., false)?,
            replacement
        );

        app.terrain_mode.page = Page::Manage;
        app.terrain_mode.heightmap_action = HeightmapAction::Export;
        fire(&mut app, "Export");
        let exported = heightmap::Heightmap::load(&out)?;
        assert_eq!([exported.width, exported.height], [side as u32; 2]);
        assert_eq!(exported.samples, replacement);
        let mut last = replacement.clone();
        if side == 253 {
            // Aim through the junction of the four 126-quad components.
            app.terrain_mode.page = Page::Sculpt;
            let y = app.project.terrain_local_height(0., 0.).unwrap();
            let point = app.project.actors[actor].transform().transform_point3(Vec3::new(0., y, 0.));
            app.camera = OrbitCamera { target: point, distance: 28., yaw: 0., pitch: 0.8, roll: 0., };
            frame(&mut app, vec![]);
            frame(&mut app, vec![]);
            let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect"))).unwrap().center();
            for pressed in [true, false] {
                frame(&mut app, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE },
                ]);
            }
            last = app.project.landscape_heightmap_pixels(100., false)?;
            for (x, z) in [(125, 125), (127, 125), (125, 127), (127, 127)] {
                assert!(last[z * side + x] > replacement[z * side + x], "stroke did not cross component junction at {x},{z}");
            }
            app.terrain_history(false);
            assert_eq!(app.project.landscape_heightmap_pixels(100., false)?, replacement);
            app.terrain_history(true);
            assert_eq!(app.project.landscape_heightmap_pixels(100., false)?, last);
        }
        app.project.save()?;
        let reopened = Project::open(&root)?;
        assert_eq!(reopened.terrain_record().unwrap().grid().dimensions(), [side; 2]);
        assert_eq!(reopened.landscape_heightmap_pixels(100., false)?, last);
        Ok(())
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; uses actual sculpt tool buttons and viewport clicks"]
    fn landscape_brush_grid_selects_tools_and_restores_hole() -> anyhow::Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Landscape Brush Studio")?;
        let actor = project.create_terrain()?;
        let asset = project.actors[actor].asset;
        let baseline = project.assets[asset].mesh.vertices.len();
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        app.modes.active = modes::EditorMode::Landscape;
        app.camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 28.,
            yaw: 0.0,
            pitch: 0.8,
            roll: 0.,
        };
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let frame = |app: &mut Editor, events, modifiers| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1550., 880.))),
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(output.textures_delta);
            output.shapes
        };
        let click = |app: &mut Editor, pos, modifiers| {
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers,
                        },
                    ],
                    modifiers,
                );
            }
        };
        let read = |id| ctx.data(|data| data.get_temp::<Rect>(id)).unwrap().center();
        let tool_pos = |label| read(egui::Id::new(("test-terrain-tool", label)));
        let none = egui::Modifiers::NONE;
        frame(&mut app, vec![], none);
        frame(&mut app, vec![], none);
        let center = read(egui::Id::new("test-viewport-rect"));
        if let Some(capture) = std::env::var_os("RE5_SCULPT_CAPTURE") {
            let shapes = frame(&mut app, vec![egui::Event::PointerMoved(center)], none);
            super::super::tests::snapshot(
                &state,
                &ctx,
                shapes,
                textures.borrow().clone(),
                [1550, 880],
                capture,
            )?;
        }
        let terrain_mesh = |app: &Editor| app.project.assets[asset].mesh.vertices.len();

        click(&mut app, tool_pos("Noise"), none);
        assert!(app.terrain_mode.tool == Sculpt::Noise);
        click(&mut app, center, none);
        assert_eq!(app.terrain_mode.undo.len(), 1);
        assert!(app.project.assets[asset]
            .mesh
            .vertices
            .iter()
            .any(|v| v.position[1].abs() > 0.01));

        click(&mut app, tool_pos("Visibility"), none);
        assert!(app.terrain_mode.tool == Sculpt::Visibility);
        click(&mut app, center, none);
        let cut = terrain_mesh(&app);
        assert!(cut < baseline, "visibility should remove real triangles");
        assert_eq!(app.terrain_mode.undo.len(), 2);
        click(&mut app, center, egui::Modifiers::SHIFT);
        assert_eq!(terrain_mesh(&app), baseline);
        assert_eq!(app.terrain_mode.undo.len(), 3);
        app.terrain_history(false);
        assert_eq!(terrain_mesh(&app), cut);

        click(&mut app, tool_pos("Select"), none);
        click(&mut app, center + egui::vec2(250., 20.), none);
        assert_eq!(app.selected_actor, Some(actor));
        assert!(app.status.1.contains("Selected landscape"));
        Ok(())
    }
}
