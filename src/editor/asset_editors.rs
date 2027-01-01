//! Isolated static mesh and material-slot editors.
use super::*;
use crate::mesh::{MaterialAlpha, Material, MaterialParams, Mesh, Primitive, TexCoords, Vertex};
use glam::Mat4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Target {
    Mesh(usize),
    Material(usize, usize),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PreviewMode {
    #[default]
    Mesh,
    Uv,
}

struct Draft {
    applied: MaterialParams,
    value: MaterialParams,
}

#[derive(Default)]
pub(super) struct AssetEditors {
    target: Option<Target>,
    preview: Option<Viewport>,
    camera: OrbitCamera,
    mode: PreviewMode,
    uv_channel: usize,
    isolate: Option<usize>,
    preview_on_slot: bool,
    generated: Option<GpuMesh>,
    invalidate_generated: bool,
    draft: Option<Draft>,
    confirm_close: bool,
    grid: bool,
    unlit: bool,
}

impl AssetEditors {
    fn new_target(&mut self, target: Target, project: &Project) {
        if self.target == Some(target) {
            return;
        }
        self.target = Some(target);
        self.confirm_close = false;
        self.camera = OrbitCamera::default();
        self.mode = PreviewMode::Mesh;
        self.isolate = None;
        self.preview_on_slot = false;
        self.unlit = false;
        self.grid = matches!(target, Target::Mesh(_));
        self.generated = None;
        self.invalidate_generated = true;
        self.draft = None;
        match target {
            Target::Mesh(i) => {
                if let Some(asset) = project.assets.get(i) {
                    let (center, radius) = asset.mesh.center_radius();
                    self.camera.frame(center, radius);
                }
            }
            Target::Material(i, slot) => {
                if let Some(mat) = project
                    .assets
                    .get(i)
                    .and_then(|a| a.mesh.materials.get(slot))
                {
                    let value = MaterialParams::from_material(mat);
                    self.draft = Some(Draft {
                        applied: value,
                        value,
                    });
                }
                self.camera.frame(Vec3::ZERO, 1.25);
            }
        }
    }

    pub(super) fn editing_asset(&self, index: usize) -> bool {
        matches!(self.target, Some(Target::Mesh(i) | Target::Material(i, _)) if index == i)
    }

    pub(super) fn removed_asset(&mut self, index: usize) {
        if self.editing_asset(index) {
            *self = Self::default();
        } else if let Some(Target::Mesh(i) | Target::Material(i, _)) = &mut self.target {
            if *i > index {
                *i -= 1;
            }
        }
    }

    pub(super) fn dirty_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.value != d.applied)
    }

    pub(super) fn request_close(&mut self, discard: bool) {
        self.confirm_close = self.dirty_draft() && !discard;
        if !self.confirm_close {
            self.target = None;
            self.generated = None;
            self.draft = None;
        }
    }

    fn reset_frame(&mut self, project: &Project) {
        let (center, radius) = match self.target {
            Some(Target::Mesh(i)) => project.assets[i].mesh.center_radius(),
            Some(Target::Material(i, slot)) if self.preview_on_slot => isolate_mesh(&project.assets[i].mesh, slot)
                .map_or((Vec3::ZERO, 1.25), |mesh| mesh.center_radius()),
            _ => (Vec3::ZERO, 1.25),
        };
        self.camera.frame(center, radius);
    }
}

impl Editor {
    pub(super) fn open_mesh_editor(&mut self, index: usize) {
        if self
            .project
            .assets
            .get(index)
            .is_some_and(|asset| asset.builtin.is_none() && !asset.animation_only())
        {
            self.note_file_asset(index);
            self.open_asset_target(Target::Mesh(index));
        }
    }

    pub(super) fn open_material_editor(&mut self, index: usize, slot: usize) {
        if self
            .project
            .assets
            .get(index)
            .is_some_and(|asset| asset.builtin.is_none() && slot < asset.mesh.materials.len())
        {
            self.open_asset_target(Target::Material(index, slot));
        }
    }

    fn open_asset_target(&mut self, target: Target) {
        if self.asset_editors.target != Some(target)
            && self.asset_editors.dirty_draft()
        {
            self.status = (
                false,
                "Apply or reset this material draft before opening another asset.".to_owned(),
            );
            return;
        }
        self.drawer_open = false;
        self.asset_editors.new_target(target, &self.project);
    }

    pub(super) fn asset_editor_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Asset Editors", |ui| {
            let selected = self.selected_asset.or_else(|| {
                self.selected_actor
                    .and_then(|i| self.project.actors.get(i).map(|a| a.asset))
            });
            let valid = selected.filter(|&i| {
                self.project
                    .assets
                    .get(i)
                    .is_some_and(|asset| asset.builtin.is_none())
            });
            let has_material =
                valid.is_some_and(|i| !self.project.assets[i].mesh.materials.is_empty());
            if ui
                .add_enabled(valid.is_some(), egui::Button::new("Static Mesh Editor…"))
                .clicked()
            {
                self.open_mesh_editor(valid.unwrap());
                ui.close_menu();
            }
            if ui
                .add_enabled(has_material, egui::Button::new("Material Editor…"))
                .clicked()
            {
                self.open_material_editor(valid.unwrap(), 0);
                ui.close_menu();
            }
            if valid.is_none() {
                ui.small("Select an imported mesh asset first.");
            }
        });
    }

    pub(super) fn has_unsaved_changes(&self) -> bool {
        self.dirty || self.asset_editors.dirty_draft()
    }

    fn refresh_material_mesh(&mut self, index: usize) {
        self.meshes[index] = self.gpu.upload(&self.project.assets[index].mesh);
        self.asset_modes.invalidate_asset(index);
        self.posed_meshes.clear();
    }

    // Called only for explicit saves. Recovery snapshots stay preview-free.
    pub(super) fn save_with_draft(
        &mut self,
        persist: impl FnOnce(&Project) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        if !self.asset_editors.dirty_draft() {
            return persist(&self.project);
        }
        let Some(Target::Material(index, slot)) = self.asset_editors.target else {
            anyhow::bail!("Cannot save a material draft without its asset");
        };
        let draft = self.asset_editors.draft.as_mut().unwrap();
        self.project.edit_material_then(index, slot, draft.value, persist)?;
        draft.applied = draft.value;
        self.asset_editors.confirm_close = false;
        self.refresh_material_mesh(index);
        Ok(())
    }

    fn apply_material_draft(
        &mut self,
        state: &mut AssetEditors,
        index: usize,
        slot: usize,
    ) -> bool {
        let Some(draft) = state.draft.as_mut() else {
            return false;
        };
        match self.project.edit_material(index, slot, draft.value) {
            Ok(()) => {
                self.refresh_material_mesh(index);
                draft.applied = draft.value;
                self.dirty = true;
                self.status = (
                    true,
                    format!(
                        "Applied material to {}. Save the project to keep it.",
                        self.project.assets[index].name
                    ),
                );
                true
            }
            Err(err) => {
                self.status = (false, format!("Unable to apply material: {err:#}"));
                false
            }
        }
    }

    pub(super) fn draw_asset_editors(&mut self, ctx: &egui::Context) {
        let mut state = std::mem::take(&mut self.asset_editors);
        let Some(target) = state.target else {
            self.asset_editors = state;
            return;
        };
        let (index, slot) = match target {
            Target::Mesh(i) => (i, None),
            Target::Material(i, s) => (i, Some(s)),
        };
        let Some(asset) = self.project.assets.get(index) else {
            self.asset_editors = AssetEditors::default();
            return;
        };
        let Some(title) = slot.map_or_else(
            || Some(format!("Static Mesh Editor  ·  {}", asset.name)),
            |slot| {
                asset
                    .mesh
                    .materials
                    .get(slot)
                    .map(|material| format!("Material Editor  ·  {}", material.name))
            },
        ) else {
            self.asset_editors = AssetEditors::default();
            return;
        };

        if state.preview.is_none() {
            state.preview = Some(Viewport::new(&self.gpu.render_state()));
        }
        let mut open = true;
        let mut apply = false;
        let mut save = false;
        let mut place = false;
        let mut browse = false;
        let mut next = None;
        let mut discard = false;
        let mut apply_and_close = false;
        let mut open_class = false;
        let material_dirty = state.dirty_draft();
        let screen = ctx.screen_rect().size();
        let preferred = egui::vec2(
            (screen.x - 68.).clamp(520., 1060.),
            (screen.y - 122.).clamp(340., 635.),
        );
        egui::Window::new(title)
            .id(egui::Id::new("dedicated_asset_editor"))
            .default_pos(Pos2::new((screen.x - preferred.x) * 0.5, 82.))
            .default_size(preferred)
            .min_size(egui::vec2(492., 330.))
            .max_size(egui::vec2(
                (screen.x - 12.).max(492.),
                (screen.y - 48.).max(330.),
            ))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if state.confirm_close {
                        ui.strong("Unapplied material changes");
                        let r = ui.button("Apply and Close")
                            .on_hover_text("Update scene instances. Save the project separately.");
                        test_rect(ui, "test-material-apply-close", &r);
                        apply_and_close = r.clicked();
                        let r = ui.button("Discard Draft");
                        test_rect(ui, "test-material-discard", &r);
                        discard = r.clicked();
                        let r = ui.button("Keep Editing");
                        test_rect(ui, "test-material-keep", &r);
                        if r.clicked() {
                            state.confirm_close = false;
                        }
                        return;
                    }
                    let r = tool(ui, Icon::Save, "Save", true);
                    test_rect(ui, "test-asset-editor-save", &r);
                    save = r.clicked();
                    if material_dirty {
                        ui.strong("Unsaved draft").on_hover_text(
                            "Saving the level includes this draft. Reset Draft to leave it out.",
                        );
                    }
                    browse = tool(ui, Icon::Folder, "Browse", true)
                        .on_hover_text("Show this asset in Content Browser")
                        .clicked();
                    if slot.is_some() {
                        let r = ui.add_enabled(material_dirty, egui::Button::new("Apply"));
                        test_rect(ui, "test-material-apply", &r);
                        apply = r.clicked();
                        if ui
                            .add_enabled(material_dirty, egui::Button::new("Reset Draft"))
                            .clicked()
                        {
                            if let Some(d) = state.draft.as_mut() {
                                d.value = d.applied;
                                state.invalidate_generated = true;
                            }
                        }
                        open_class = ui.add_enabled(!material_dirty, egui::Button::new("Actor Classes"))
                            .on_disabled_hover_text("Apply or reset the material draft first.").clicked();
                        if ui.button("Open Static Mesh").clicked() {
                            next = Some(Target::Mesh(index));
                        }
                    } else {
                        place = ui.button("Add to Scene").clicked();
                    }
                });
                ui.separator();
                let total_width = ui.available_width();
                let preview_width = (total_width * 0.62).min((total_width - 195.).max(260.));
                let total_height = ui.available_height().clamp(250., 605.);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(preview_width, total_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(preview_width);
                            ui.horizontal(|ui| {
                                ui.weak(if state.mode == PreviewMode::Uv {
                                    "UV Preview"
                                } else {
                                    "Perspective"
                                });
                                ui.separator();
                                if let Some(slot) = slot {
                                    let has_slot = asset.mesh.primitives.iter().any(|p| p.material == slot);
                                    let r = ui.add_enabled(has_slot, egui::Checkbox::new(
                                        &mut state.preview_on_slot, "On Asset Slot"
                                    )).on_hover_text("Preview the draft on the imported surface with its actual UVs");
                                    test_rect(ui, "test-material-preview-slot", &r);
                                    if r.changed() {
                                        state.invalidate_generated = true;
                                        state.reset_frame(&self.project);
                                    }
                                }
                                ui.checkbox(&mut state.unlit, "Unlit");
                                ui.checkbox(&mut state.grid, "Grid");
                                if ui.button("Frame").clicked() {
                                    state.reset_frame(&self.project);
                                }
                            });
                            ui.separator();
                            let size = egui::vec2(preview_width, (total_height - 52.).max(170.));
                            if state.mode == PreviewMode::Uv && slot.is_none() {
                                uv_preview(ui, &asset.mesh, state.uv_channel, size);
                            } else {
                                state.refresh_preview(&asset.mesh, target);
                                let used = state.generated.as_ref().unwrap_or(&self.meshes[index]);
                                let preview = state.preview.as_mut().unwrap();
                                preview.show_grid = state.grid;
                                preview.unlit = state.unlit;
                                let r = draw_isolated_preview(
                                    ui,
                                    preview,
                                    &mut state.camera,
                                    &[Instance {
                                        mesh: used,
                                        transform: Mat4::IDENTITY,
                                        selected: false,
                                    }],
                                    size,
                                );
                                test_rect(ui, "test-asset-editor-viewport", &r);
                            }
                            ui.small("LMB orbit  ·  RMB pan  ·  Wheel zoom");
                        },
                    );
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_min_width(178.);
                        egui::ScrollArea::vertical()
                            .id_salt("asset-editor-inspector")
                            .auto_shrink([false; 2])
                            .max_height(total_height)
                            .show(ui, |ui| {
                                if let Some(slot) = slot {
                                    material_inspector(ui, &asset.mesh.materials[slot],
                                        asset.mesh.source_hdr.get(&slot).copied(), &mut state);
                                } else {
                                    mesh_inspector(ui, index, asset, &mut state, &mut next);
                                }
                            });
                    });
                });
            });
        if apply || apply_and_close {
            if let Some(slot) = slot {
                self.apply_material_draft(&mut state, index, slot);
            }
        }
        if place {
            self.place_asset(index, None);
        }
        if browse {
            self.selected_asset = Some(index);
            self.assets_search.clear();
            self.content_kind = if slot.is_some() {
                ContentKind::Materials
            } else {
                ContentKind::Meshes
            };
            self.content_path = ContentPath::Model(index, self.content_kind);
            self.drawer_open = !self.show_content;
        }
        if let Some(target) = next {
            if state.draft.as_ref().is_some_and(|d| d.value != d.applied) {
                self.status = (
                    false,
                    "Apply or reset this material draft before opening another asset.".to_owned(),
                );
            } else {
                state.new_target(target, &self.project);
            }
        }
        if !open || discard || apply_and_close {
            // Failed Apply leaves the draft dirty: never dismiss it on error.
            state.request_close(discard);
        }
        self.asset_editors = state;
        if open_class {self.open_class_panel(Some(index),slot.unwrap_or(0));}
        if save {
            self.save();
        }
    }
}

impl AssetEditors {
    fn refresh_preview(&mut self, mesh: &Mesh, target: Target) {
        if !self.invalidate_generated {
            return;
        }
        self.invalidate_generated = false;
        self.generated = match target {
            Target::Material(_, slot) => {
                let mut mat = mesh.materials[slot].clone();
                if let Some(draft) = &self.draft {
                    draft.value.apply(&mut mat);
                }
                let preview = if self.preview_on_slot {
                    if let Some(mut subset) = isolate_mesh(mesh, slot) {
                        subset.materials[0] = mat;
                        subset
                    } else {
                        material_sphere(mat)
                    }
                } else {
                    material_sphere(mat)
                };
                Some(self.preview.as_ref().unwrap().upload(&preview))
            }
            Target::Mesh(_) => self
                .isolate
                .and_then(|slot| isolate_mesh(mesh, slot))
                .map(|subset| self.preview.as_ref().unwrap().upload(&subset)),
        };
    }
}

/// An interactive GPU preview whose camera and render target are independent of the editor viewport.
pub(super) fn draw_isolated_preview(
    ui: &mut egui::Ui,
    viewport: &mut Viewport,
    camera: &mut OrbitCamera,
    instances: &[Instance<'_>],
    size: Vec2,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::drag());
    if r.dragged_by(egui::PointerButton::Primary) {
        camera.orbit(r.drag_delta());
    }
    if r.dragged_by(egui::PointerButton::Secondary) || r.dragged_by(egui::PointerButton::Middle) {
        camera.pan(r.drag_delta(), rect.height());
    }
    if r.hovered() {
        camera.zoom(ui.input(|i| i.raw_scroll_delta.y));
    }
    let points = ui.ctx().pixels_per_point();
    let size = [
        (rect.width() * points).round().max(1.) as u32,
        (rect.height() * points).round().max(1.) as u32,
    ];
    let tex = viewport.draw(size, camera, instances);
    ui.painter().image(
        tex,
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
        C::WHITE,
    );
    r
}

const UV_ROLES: [&str; 6] = [
    "Base Color", "Metallic / Roughness", "Normal", "Emissive", "Ambient Occlusion", "Transmission",
];

fn preview_uv(u: TexCoords, channel: usize) -> [f32; 2] {
    match channel {
        1 => u.metal_rough,
        2 => u.normal,
        3 => u.emissive,
        4 => u.occlusion,
        5 => u.transmission,
        _ => u.base,
    }
}

fn mesh_inspector(
    ui: &mut egui::Ui,
    index: usize,
    asset: &crate::project::Asset,
    state: &mut AssetEditors,
    next: &mut Option<Target>,
) {
    ui.strong("Details");
    ui.separator();
    ui.label(&asset.name);
    ui.small(format!("Source: {}", asset.file));
    let mesh = &asset.mesh;
    ui.separator();
    ui.strong("Mesh Statistics");
    ui.label(format!("Triangles: {}", mesh.vertices.len() / 3));
    ui.label(format!("Triangle vertices: {}", mesh.vertices.len()));
    let (min, max) = mesh.vertices.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(min, max), v| {
            let p = Vec3::from_array(v.position);
            (min.min(p), max.max(p))
        },
    );
    let [x, y, z] = (max - min).to_array();
    ui.label(format!("Bounds: {x:.2} × {y:.2} × {z:.2}"));
    if !mesh.warnings.is_empty() {
        ui.collapsing("Import Notes", |ui| {
            for warning in &mesh.warnings {
                ui.small(warning);
            }
        });
    }
    ui.separator();
    ui.strong("UV");
    let has_uv = !mesh.uvs.is_empty();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.mode, PreviewMode::Mesh, "Mesh");
        ui.add_enabled_ui(has_uv, |ui| {
            let r = ui.selectable_value(&mut state.mode, PreviewMode::Uv, "UV Layout");
            test_rect(ui, "test-asset-editor-uv", &r);
        });
    });
    if state.mode == PreviewMode::Uv {
        egui::ComboBox::from_id_salt("uv-preview-channel")
            .selected_text(UV_ROLES[state.uv_channel])
            .show_ui(ui, |ui| {
                for (i, label) in UV_ROLES
                    .into_iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut state.uv_channel, i, label);
                }
            });
        ui.small("Shows the coordinates imported for each map role.");
    }
    ui.separator();
    ui.strong("Material Slots");
    if mesh.materials.is_empty() {
        ui.small("This model has no imported material slots.");
    }
    let previous = state.isolate;
    for (slot, mat) in mesh.materials.iter().enumerate() {
        ui.push_id(slot, |ui| {
            let r = ui.button(RichText::new(&mat.name).color(C::from_rgb(157, 205, 255)));
            test_rect(ui, ("test-asset-editor-material-slot", slot), &r);
            if r.clicked() {
                *next = Some(Target::Material(index, slot));
            }
            if ui
                .selectable_label(state.isolate == Some(slot), "Isolate in preview")
                .clicked()
            {
                state.isolate = if state.isolate == Some(slot) {
                    None
                } else {
                    Some(slot)
                };
            }
        });
    }
    if state.isolate != previous {
        state.invalidate_generated = true;
        state.mode = PreviewMode::Mesh;
    }
}

fn material_inspector(ui: &mut egui::Ui, material: &Material, source: Option<[f32; 3]>, state: &mut AssetEditors) {
    ui.strong("Material Details");
    ui.separator();
    ui.label(&material.name);
    if let Some(draft) = state.draft.as_mut() {
        let before = draft.value;
        ui.horizontal(|ui| {
            ui.label("Base Color");
            ui.color_edit_button_rgb(&mut draft.value.base_rgb);
        });
        ui.add(egui::Slider::new(&mut draft.value.metallic, 0. ..=1.).text("Metallic"));
        ui.add(egui::Slider::new(&mut draft.value.roughness, 0. ..=1.).text("Roughness"));
        ui.add_enabled(
            material.normal_texture.is_some(),
            egui::Slider::new(&mut draft.value.normal_scale, -16. ..=16.).text("Normal Strength"),
        );
        ui.add_enabled_ui(material.textures().next().is_some(), |ui| {
            ui.horizontal(|ui| {
                ui.label("UV Tiling");
                for (axis, value) in ["U", "V"].into_iter().zip(&mut draft.value.uv_tiling) {
                    ui.add(
                        egui::DragValue::new(value)
                            .range(0.01..=64.)
                            .speed(0.05)
                            .max_decimals(3)
                            .prefix(format!("{axis}: ")),
                    )
                    .on_hover_text(
                        "Scales all texture maps together; the imported wrap mode is preserved.",
                    );
                }
            });
        });
        let advanced = ui.collapsing("Advanced PBR", |ui| {
            let label = |mode| match mode {
                MaterialAlpha::Opaque => "Opaque",
                MaterialAlpha::Masked(_) => "Masked",
                MaterialAlpha::Translucent => "Translucent",
            };
            if let Some(mode) = &mut draft.value.alpha {
                egui::ComboBox::from_id_salt("material-alpha")
                    .selected_text(label(*mode))
                    .show_ui(ui, |ui| {
                        for candidate in [MaterialAlpha::Opaque, MaterialAlpha::Masked(0.5), MaterialAlpha::Translucent] {
                            if ui.selectable_label(label(*mode) == label(candidate), label(candidate)).clicked()
                                && label(*mode) != label(candidate) {
                                *mode = candidate;
                            }
                        }
                    });
                if let MaterialAlpha::Masked(cutoff) = mode {
                    ui.add(egui::Slider::new(cutoff, 0. ..=1.).text("Alpha Cutoff"));
                }
            }
            if let Some(emissive) = &mut draft.value.emissive {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Emissive RGB (linear)");
                    for component in emissive.iter_mut() {
                        let speed = (*component as f64 * 0.005).max(0.01);
                        ui.add(egui::DragValue::new(component)
                            .range(0. ..=crate::mesh::MAX_MATERIAL_EMISSION).speed(speed));
                    }
                    if let Some(rgb) = source {
                        let peak = rgb.into_iter().fold(0_f32, f32::max);
                        let restore = ui.add_enabled(*emissive != rgb,
                            egui::Button::new(format!("Use Source HDR ({peak:.1})")))
                            .on_hover_text("Restore GLB emission up to 2048, preserving hue. Apply and rebake static room lighting to update bounce.");
                        test_rect(ui, "test-source-hdr", &restore);
                        if restore.clicked() { *emissive = rgb; }
                    }
                });
            }
            if let Some(strength) = &mut draft.value.occlusion_strength {
                ui.add_enabled(material.occlusion_texture.is_some(),
                    egui::Slider::new(strength, 0. ..=1.).text("Baked AO Strength"))
                    .on_disabled_hover_text("Requires an imported ambient occlusion texture.");
            }
            if let Some(t) = &mut draft.value.transmission {
                ui.add(egui::Slider::new(t, 0. ..=1.).text("Thin Transmission"))
                    .on_hover_text("Base color tints light passing through the surface. The red transmission channel scales this amount independently of alpha coverage. Raise Roughness to soften the opaque background in High or Epic Lit view.");
            }
            if let Some(depth) = &mut draft.value.glass_thickness {
                let enabled = draft.value.transmission.unwrap_or(0.) > 0. && !draft.value.unlit;
                let r = ui.add_enabled(enabled,
                    egui::Slider::new(depth, 0. ..=10.).logarithmic(true)
                        .smallest_positive(0.001).text("Glass Thickness").suffix(" m")
                        .clamping(egui::SliderClamping::Edits))
                    .on_disabled_hover_text("Enable transmission on a lit material first.")
                    .on_hover_text("Zero keeps a thin pane. Positive values bend the opaque background in High or Epic Lit view (fixed IOR 1.5).");
                test_rect(ui, "test-glass-thickness", &r);
            }
            if let Some([factor, roughness]) = &mut draft.value.clearcoat {
                ui.add(egui::Slider::new(factor, 0. ..=1.).text("Clearcoat"));
                ui.add(egui::Slider::new(roughness, 0. ..=1.).text("Clearcoat Roughness"));
            }
        });
        test_rect(ui, "test-advanced-pbr", &advanced.header_response);
        let r = ui.checkbox(&mut draft.value.unlit, "Unlit Shading");
        test_rect(ui, "test-material-unlit", &r);
        if before != draft.value {
            state.invalidate_generated = true;
        }
    }
    ui.separator();
    ui.strong("Textures");
    for (label, map) in [
        ("Base Color", &material.base_color_texture),
        ("Metallic / Roughness", &material.metal_rough_texture),
        ("Normal", &material.normal_texture),
        ("Emissive", &material.emissive_texture),
        ("Ambient Occlusion", &material.occlusion_texture),
        ("Transmission (red)", &material.transmission_texture),
    ] {
        if let Some(map) = map {
            ui.small(format!(
                "{label}: {} ({} × {}, UV {})",
                map.image.name, map.image.width, map.image.height, map.tex_coord
            ));
        } else {
            ui.small(format!("{label}: None"));
        }
    }
    ui.separator();
    ui.small("Apply updates instances of the imported asset. Save to keep the changes. The source model and texture maps are not overwritten.");
}

fn material_sphere(material: Material) -> Mesh {
    const SEGMENTS: usize = 40;
    const RINGS: usize = 20;
    let sample = |ring: usize, segment: usize| {
        let u = segment as f32 / SEGMENTS as f32;
        let v = ring as f32 / RINGS as f32;
        let (sin_y, cos_y) = (v * std::f32::consts::PI).sin_cos();
        let (sin_x, cos_x) = (u * std::f32::consts::TAU).sin_cos();
        let point = [sin_y * cos_x, cos_y, sin_y * sin_x];
        let uv = [u, v];
        (
            Vertex {
                position: point,
                normal: point,
                color: [1.; 3],
            },
            TexCoords {
                base: uv,
                metal_rough: uv,
                normal: uv,
                emissive: uv,
                occlusion: uv,
                transmission: uv,
            },
        )
    };
    let mut mesh = Mesh {
        name: "Material Preview Sphere".to_owned(),
        materials: vec![material],
        ..Default::default()
    };
    for ring in 0..RINGS {
        for segment in 0..SEGMENTS {
            let a = sample(ring, segment);
            let b = sample(ring, segment + 1);
            let c = sample(ring + 1, segment);
            let d = sample(ring + 1, segment + 1);
            for tri in [[a, b, c], [b, d, c]] {
                let [a, b, c] = tri.map(|(v, _)| Vec3::from_array(v.position));
                if (b - a).cross(c - a).length_squared() < 1e-10 {
                    continue;
                }
                for (v, uv) in tri {
                    mesh.vertices.push(v);
                    mesh.uvs.push(uv);
                }
            }
        }
    }
    mesh.primitives.push(Primitive {
        first: 0,
        count: mesh.vertices.len() as u32,
        material: 0,
    });
    mesh
}

fn isolate_mesh(mesh: &Mesh, slot: usize) -> Option<Mesh> {
    let mat = mesh.materials.get(slot)?.clone();
    let mut subset = Mesh {
        name: mesh.name.clone(),
        materials: vec![mat],
        ..Default::default()
    };
    for section in mesh.primitives.iter().filter(|p| p.material == slot) {
        let start = section.first as usize;
        let end = start.checked_add(section.count as usize)?;
        subset
            .vertices
            .extend_from_slice(mesh.vertices.get(start..end)?);
        subset.uvs.extend_from_slice(mesh.uvs.get(start..end)?);
    }
    if subset.vertices.is_empty() {
        return None;
    }
    subset.primitives.push(Primitive {
        first: 0,
        count: subset.vertices.len() as u32,
        material: 0,
    });
    Some(subset)
}

fn uv_preview(ui: &mut egui::Ui, mesh: &Mesh, channel: usize, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 0., BG);
    let map = Rect::from_center_size(
        rect.center(),
        Vec2::splat(rect.width().min(rect.height()) * 0.88),
    );
    let point =
        |u: f32, v: f32| Pos2::new(map.left() + u * map.width(), map.top() + v * map.height());
    for i in 0..=8 {
        let a = i as f32 / 8.;
        p.line_segment([point(0., a), point(1., a)], Stroke::new(1_f32, LINE));
        p.line_segment([point(a, 0.), point(a, 1.)], Stroke::new(1_f32, LINE));
    }
    let count = mesh.uvs.len() / 3;
    let step = count.div_ceil(4000).max(1);
    for uv in mesh.uvs.chunks_exact(3).step_by(step) {
        let positions = [uv[0], uv[1], uv[2]].map(|u| {
            let [x, y] = preview_uv(u, channel);
            point(x, y)
        });
        p.add(egui::Shape::closed_line(
            positions.to_vec(),
            Stroke::new(0.75_f32, C::from_rgb(64, 179, 238)),
        ));
    }
    p.text(
        rect.left_bottom() + egui::vec2(7., -7.),
        egui::Align2::LEFT_BOTTOM,
        if step > 1 {
            "Sampled UVs · 0–1 tile"
        } else {
            "UVs · 0–1 tile"
        },
        egui::FontId::proportional(12.),
        DIM,
    );
}

fn test_rect(_ui: &egui::Ui, _id: impl std::hash::Hash, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_id), _r.rect));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{offscreen_gpu, snapshot};

    #[test]
    fn source_hdr_is_opt_in_survives_save_and_exports_at_full_strength() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "HDR source")?;
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mesh = crate::import::load(&path)?;
        let rgb = [1500., 750., 375.];
        mesh.materials[0].emissive = rgb;
        mesh.materials[0].transmission = 0.8;
        let source = temp.path().join("fixture.glb");
        crate::model_export::write(&source, &mesh)?;
        let asset = project.import(&source)?;
        let mesh = &project.assets[asset].mesh;
        let material = &mesh.materials[0];
        assert_eq!(material.emissive, [64., 32., 16.]);
        assert_eq!(mesh.source_hdr.get(&0), Some(&rgb));
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut state = AssetEditors::default();
        state.new_target(Target::Material(asset, 0), &project);
        let frame = |state: &mut AssetEditors, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(720., 900.))),
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    material_inspector(ui, material, mesh.source_hdr.get(&0).copied(), state);
                });
            });
        };
        for name in ["test-advanced-pbr", "test-source-hdr", "test-glass-thickness"] {
            frame(&mut state, vec![]);
            frame(&mut state, vec![]);
            let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name))).expect(name);
            let pos = if name == "test-glass-thickness" {
                Pos2::new(rect.left() + 45., rect.center().y)
            } else { rect.center() };
            for pressed in [true, false] {
                frame(&mut state, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                }]);
            }
        }
        frame(&mut state, vec![]);
        let value = state.draft.as_ref().unwrap().value;
        assert_eq!(value.emissive, Some(rgb));
        assert!(value.glass_thickness.is_some_and(|v| v > 0.));
        assert_eq!(material.emissive, [64., 32., 16.]);
        let mut invalid = value;
        invalid.emissive = Some([2049., 0., 0.]);
        assert!(!invalid.valid());
        project.edit_material(asset, 0, value)?;
        project.save()?;
        let reopened = Project::open_existing(&project.root)?;
        let mesh = &reopened.assets[asset].mesh;
        assert_eq!(mesh.materials[0].emissive, rgb);
        let exported = temp.path().join("exported.glb");
        crate::model_export::write(&exported, mesh)?;
        let parsed = gltf::Gltf::from_slice(&std::fs::read(&exported)?)?;
        let slot = parsed.materials().next().unwrap();
        assert_eq!(slot.emissive_strength(), Some(1500.));
        let reloaded = crate::import::load(&exported)?;
        assert_eq!(Some(reloaded.materials[0].volume.thickness), value.glass_thickness);
        assert_eq!(slot.emissive_factor(), [1., 0.5, 0.25]);
        Ok(())
    }

    #[test]
    fn preview_uses_each_imported_material_uv_role() {
        let coordinates = TexCoords {
            base: [0., 0.],
            metal_rough: [1., 0.],
            normal: [2., 0.],
            emissive: [3., 0.],
            occlusion: [4., 0.],
            transmission: [5., 0.],
        };
        for (i, role) in UV_ROLES.iter().enumerate() {
            assert_eq!(preview_uv(coordinates, i), [i as f32, 0.], "{role}");
        }
    }

    #[test]
    fn failed_material_save_restores_factors_and_prior_override() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Rollback")?;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let i = project.import(&source)?;
        for roughness in [0.15, 0.87] {
            let original = MaterialParams::from_material(&project.assets[i].mesh.materials[0]);
            let mut next = original;
            next.roughness = roughness;
            next.unlit = !original.unlit;
            next.alpha = Some(MaterialAlpha::Masked(roughness));
            let result = project.edit_material_then(i, 0, next, |staged| {
                assert_eq!(MaterialParams::from_material(&staged.assets[i].mesh.materials[0]), next);
                anyhow::bail!("simulated save failure")
            });
            assert!(result.is_err());
            assert_eq!(MaterialParams::from_material(&project.assets[i].mesh.materials[0]), original);
            project.save()?;
            let reopened = Project::open_existing(&project.root)?;
            assert_eq!(MaterialParams::from_material(&reopened.assets[i].mesh.materials[0]), original);
            project.edit_material(i, 0, next)?;
        }
        Ok(())
    }

    #[test]
    fn advanced_material_edits_preserve_source_and_older_overrides() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Material settings")?;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let asset = project.import(&source)?;
        let imported = &project.assets[asset].mesh.materials[0];
        let mut draft = MaterialParams::from_material(imported);
        let original = draft;
        let legacy: MaterialParams = serde_json::from_str(
            r#"{"base_rgb":[1,1,1],"metallic":0,"roughness":0.5,"normal_scale":1,"unlit":false}"#,
        )?;
        assert!(legacy.alpha.is_none() && legacy.emissive.is_none() && legacy.clearcoat.is_none());
        let mut old = imported.clone();
        legacy.apply(&mut old);
        assert_eq!(MaterialAlpha::from_material(&old), original.alpha.unwrap());
        assert_eq!(old.emissive, original.emissive.unwrap());
        draft.alpha = Some(MaterialAlpha::Masked(0.27));
        draft.emissive = Some([1.5, 0.5, 0.25]);
        draft.occlusion_strength = Some(0.45);
        draft.clearcoat = Some([0.6, 0.25]);
        assert!(legacy.transmission.is_none() && legacy.glass_thickness.is_none());
        draft.glass_thickness = Some(-1.);
        assert!(!draft.valid());
        draft.glass_thickness = Some(f32::INFINITY);
        assert!(!draft.valid());
        draft.glass_thickness = Some(0.015);
        draft.transmission = Some(f32::NAN);
        assert!(!draft.valid());
        draft.transmission = Some(0.73);
        let project_source = project.root.join("Content").join(&project.assets[asset].file);
        let original_bytes = std::fs::read(&project_source)?;
        project.edit_material(asset, 0, draft)?;
        let mut ordinary = draft;
        ordinary.roughness = 0.3;
        project.edit_material(asset, 0, ordinary)?;
        project.save()?;
        let reopened = Project::open_existing(&project.root)?;
        assert_eq!(MaterialParams::from_material(&reopened.assets[asset].mesh.materials[0]), ordinary);
        assert_eq!(std::fs::read(project_source)?, original_bytes);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required; RE5_MESH_EDITOR_CAPTURE and RE5_MATERIAL_EDITOR_CAPTURE optionally save PNGs"]
    fn dedicated_editors_preview_and_keep_material_changes() -> anyhow::Result<()> {
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.);
        let dir = tempfile::tempdir()?;
        let project = Project::create(dir.path(), "Asset Studio")?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        assert!(app.import_file(path, false), "{}", app.status.1);
        app.place_selected();
        app.show_content = true;
        let original = app.project.assets[0].mesh.materials[0].clone();
        let source = app
            .project
            .root
            .join("Content")
            .join(&app.project.assets[0].file);
        let source_bytes = std::fs::read(&source)?;
        let size = [1280, 820];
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
        let widget = |id| {
            ctx.data(|d| d.get_temp::<Rect>(id))
                .expect("expected editor control")
        };
        let pointer = |app: &mut Editor, pos, pressed| {
            frame(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        };
        let click = |app: &mut Editor, id| {
            let p = widget(id).center();
            pointer(app, p, true);
            pointer(app, p, false);
        };
        let ready = |app: &mut Editor| {
            for _ in 0..4 {
                frame(app, vec![]);
            }
        };
        ready(&mut app);
        let tile = egui::Id::new(("test-asset-tile", 0_usize));
        click(&mut app, tile);
        click(&mut app, tile);
        ready(&mut app);
        assert_eq!(app.asset_editors.target, Some(Target::Mesh(0)));
        if let Some(path) = std::env::var_os("RE5_MESH_EDITOR_CAPTURE") {
            snapshot(
                &state,
                &ctx,
                frame(&mut app, vec![]),
                textures.borrow().clone(),
                size,
                path,
            )?;
        }
        let preview = widget(egui::Id::new("test-asset-editor-viewport"));
        assert!(preview.width() > 300. && preview.height() > 220.);
        let camera = app.camera;
        let preview_camera = app.asset_editors.camera;
        let start = preview.center();
        let end = start + egui::vec2(44., 9.);
        pointer(&mut app, start, true);
        frame(&mut app, vec![egui::Event::PointerMoved(end)]);
        pointer(&mut app, end, false);
        assert_ne!(app.asset_editors.camera, preview_camera);
        assert_eq!(app.camera, camera);
        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(preview.center()),
                egui::Event::Key {
                    key: egui::Key::Delete,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(
            app.project.actors.len(),
            1,
            "asset editor shortcuts must not touch the scene"
        );
        click(&mut app, egui::Id::new("test-asset-editor-uv"));
        assert_eq!(app.asset_editors.mode, PreviewMode::Uv);
        click(
            &mut app,
            egui::Id::new(("test-asset-editor-material-slot", 0_usize)),
        );
        ready(&mut app);
        assert_eq!(app.asset_editors.target, Some(Target::Material(0, 0)));
        assert!(
            app.asset_editors.generated.is_some(),
            "GPU sphere did not prepare"
        );
        if let Some(path) = std::env::var_os("RE5_MATERIAL_EDITOR_CAPTURE") {
            snapshot(
                &state,
                &ctx,
                frame(&mut app, vec![]),
                textures.borrow().clone(),
                size,
                path,
            )?;
        }
        let sphere = app.asset_editors.generated.as_ref().unwrap().revision();
        click(&mut app, egui::Id::new("test-material-preview-slot"));
        ready(&mut app);
        assert!(app.asset_editors.preview_on_slot);
        assert_ne!(app.asset_editors.generated.as_ref().unwrap().revision(), sphere);
        assert_eq!(app.project.assets[0].mesh.materials[0].unlit, original.unlit);
        click(&mut app, egui::Id::new("test-material-unlit"));
        ready(&mut app);
        let close_window = |app: &mut Editor| {
            let window = ctx.memory(|m| m.area_rect(egui::Id::new("dedicated_asset_editor"))).unwrap();
            let close = window.right_top() + egui::vec2(-17., 17.);
            pointer(app, close, true);
            pointer(app, close, false);
            ready(app);
            assert!(app.asset_editors.confirm_close);
        };
        close_window(&mut app);
        click(&mut app, egui::Id::new("test-material-keep"));
        ready(&mut app);
        assert!(app.asset_editors.dirty_draft());
        assert!(!app.asset_editors.confirm_close);
        close_window(&mut app);
        click(&mut app, egui::Id::new("test-material-discard"));
        assert!(app.asset_editors.target.is_none());
        assert_eq!(app.project.assets[0].mesh.materials[0].unlit, original.unlit);
        app.open_material_editor(0, 0);
        ready(&mut app);
        click(&mut app, egui::Id::new("test-material-unlit"));
        let draft = &mut app.asset_editors.draft.as_mut().unwrap().value;
        draft.uv_tiling = [3., 2.];
        draft.alpha = Some(MaterialAlpha::Masked(0.31));
        draft.emissive = Some([0.4, 0.1, 0.2]);
        draft.clearcoat = Some([0.7, 0.3]);
        ready(&mut app);
        assert_eq!(app.project.assets[0].mesh.materials[0].uv_tiling, [1., 1.]);
        assert_eq!(
            app.project.assets[0].mesh.materials[0].unlit, original.unlit,
            "draft must not alter the scene"
        );
        click(&mut app, egui::Id::new("test-material-apply"));
        assert_ne!(
            app.project.assets[0].mesh.materials[0].unlit,
            original.unlit
        );
        assert!(app.dirty);
        ready(&mut app);
        click(&mut app, egui::Id::new("test-asset-editor-save"));
        assert!(!app.dirty, "{}", app.status.1);
        let reopen = Project::open(&app.project.root)?;
        assert_ne!(reopen.assets[0].mesh.materials[0].unlit, original.unlit);
        let edited = &reopen.assets[0].mesh.materials[0];
        assert_eq!(edited.uv_tiling, [3., 2.]);
        assert_eq!(edited.alpha_cutoff, Some(0.31));
        assert_eq!(edited.emissive, [0.4, 0.1, 0.2]);
        assert_eq!(edited.clearcoat, [0.7, 0.3]);
        assert_eq!(std::fs::read(&source)?, source_bytes);
        assert_eq!(reopen.actors.len(), 1);
        click(&mut app, egui::Id::new("test-material-unlit"));
        ready(&mut app);
        close_window(&mut app);
        click(&mut app, egui::Id::new("test-material-apply-close"));
        assert!(app.asset_editors.target.is_none());
        assert!(app.dirty);
        assert_eq!(app.project.assets[0].mesh.materials[0].unlit, original.unlit);
        Ok(())
    }
}
