//! Landscape editing controls and viewport brush interaction.
use super::*;
use crate::landscape::{Brush, BrushSettings, BrushShape, Falloff, MirrorAxis, TerrainRecord};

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
        }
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
        let command = egui::Modifiers::COMMAND;
        if ctx.input_mut(|i| {
            i.consume_key(command.plus(egui::Modifiers::SHIFT), egui::Key::Z)
                || i.consume_key(command, egui::Key::Y)
        }) {
            self.terrain_history(true);
        } else if ctx.input_mut(|i| i.consume_key(command, egui::Key::Z)) {
            self.terrain_history(false);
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

    pub(super) fn terrain_panel(&mut self, ui: &mut egui::Ui) {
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
            ui.strong("Landscape");
            if let Some(actor) = terrain {
                ui.label(&self.project.actors[actor].name);
                if ui.button("Focus Landscape").clicked() {
                    self.select_actor(actor);
                    self.frame_selected();
                }
                if ui.button("Save Landscape").clicked() {
                    self.save();
                }
                if self.terrain_mode.confirm_reset {
                    ui.label("Discard sculpt and paint edits for this landscape?");
                    ui.horizontal(|ui| {
                        if ui.button("Reset").clicked() {
                            self.terrain_mode.confirm_reset = false;
                            let before = self.project.terrain_edits();
                            match self.project.reset_terrain() {
                                Ok(()) => {
                                    self.record_terrain_change(before);
                                    self.refresh_terrain(actor);
                                    self.status = (true, "Landscape reset".into());
                                }
                                Err(err) => self.status = (false, format!("{err:#}")),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            self.terrain_mode.confirm_reset = false;
                        }
                    });
                } else if ui.button("Reset Landscape…").clicked() {
                    self.terrain_mode.confirm_reset = true;
                }
                self.history_buttons(ui);
            } else {
                ui.label("This level has no Landscape.");
                if ui.button("Create Landscape").clicked() {
                    match self.project.create_terrain() {
                        Ok(actor) => {
                            self.refresh_terrain(actor);
                            self.terrain_mode.page = Page::Sculpt;
                            self.camera = OrbitCamera::outdoor();
                            self.selected_actor = None;
                            self.status = (true, "Landscape created".into());
                        }
                        Err(err) => self.status = (false, format!("{err:#}")),
                    }
                }
            }
            return;
        }

        if self.terrain_mode.page == Page::Sculpt {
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
            ui.strong("Target Layer");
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

    fn record_terrain_change(&mut self, snapshot: Option<TerrainRecord>) {
        if let Some(snapshot) = snapshot {
            self.terrain_mode.undo.push_back(snapshot);
            if self.terrain_mode.undo.len() > 24 {
                self.terrain_mode.undo.pop_front();
            }
            self.terrain_mode.redo.clear();
        }
    }

    fn terrain_history(&mut self, redo: bool) {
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

    fn refresh_terrain(&mut self, actor: usize) {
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
            let state = &mut self.terrain_mode;
            let dwell = state.last_stamp.is_none_or(|(t, p)| {
                now - t >= 1. / 16.
                    || (now - t >= 1. / 32.
                        && p.distance_squared(hit) >= (state.brush.radius * 0.32).powi(2))
            });
            if dwell {
                let brush = if !on_sculpt {
                    let rgba = egui::Rgba::from(state.tint);
                    Some(Brush::Paint([rgba.r(), rgba.g(), rgba.b()]))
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
