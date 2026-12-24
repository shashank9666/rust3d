use super::*;
use crate::project::{Actor, Mobility, SceneActor};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum MatrixScope {
    #[default]
    Selection,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum MatrixKind {
    #[default]
    All,
    Meshes,
    Lights,
    Cameras,
    Volumes,
}

impl MatrixKind {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Meshes,
        Self::Lights,
        Self::Cameras,
        Self::Volumes,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::All => "All Types",
            Self::Meshes => "Meshes",
            Self::Lights => "Lights",
            Self::Cameras => "Cameras",
            Self::Volumes => "Volumes",
        }
    }

    fn matches(self, actor: &Actor) -> bool {
        match self {
            Self::All => true,
            Self::Meshes => actor.scene.is_none(),
            Self::Lights => matches!(
                actor.scene,
                Some(
                    SceneActor::DirectionalLight(_)
                        | SceneActor::PointLight(_)
                        | SceneActor::SpotLight(_)
                        | SceneActor::RectLight(_)
                        | SceneActor::SkyLight(_)
                )
            ),
            Self::Cameras => {
                matches!(
                    actor.scene,
                    Some(SceneActor::Camera(_) | SceneActor::CineCamera(_))
                )
            }
            Self::Volumes => matches!(
                actor.scene,
                Some(SceneActor::Volume(_) | SceneActor::HeightFog(_))
            ),
        }
    }
}

struct BatchValues {
    visible: bool,
    mobility: Mobility,
    pos_offset: Vec3,
    pos_abs: Vec3,
    rot_abs: Vec3,
    scale: f32,
    tint: [f32; 3],
    light_intensity: f32,
    light_color: [f32; 3],
    light_range: f32,
    camera_fov: f32,
    volume_unbound: bool,
    volume_priority: f32,
}

impl Default for BatchValues {
    fn default() -> Self {
        Self {
            visible: true,
            mobility: Mobility::Static,
            pos_offset: Vec3::ZERO,
            pos_abs: Vec3::ZERO,
            rot_abs: Vec3::ZERO,
            scale: 1.,
            tint: [1., 1., 1.],
            light_intensity: 1.,
            light_color: [1., 1., 1.],
            light_range: 10.,
            camera_fov: 45.,
            volume_unbound: true,
            volume_priority: 0.,
        }
    }
}

#[derive(Default)]
pub(super) struct PropertyMatrixUi {
    pub(super) open: bool,
    scope: MatrixScope,
    kind: MatrixKind,
    filter: String,
    checked: BTreeSet<usize>,
    last_selection: BTreeSet<usize>,
    active_drag: Option<egui::Id>,
    batch: BatchValues,
}

fn to_display(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.z, v.y)
}

fn from_display(d: Vec3) -> Vec3 {
    Vec3::new(d.x, d.z, d.y)
}

fn is_light(scene: Option<SceneActor>) -> bool {
    matches!(
        scene,
        Some(
            SceneActor::DirectionalLight(_)
                | SceneActor::PointLight(_)
                | SceneActor::SpotLight(_)
                | SceneActor::RectLight(_)
                | SceneActor::SkyLight(_)
        )
    )
}

fn edit_light(actor: &mut Actor, f: impl FnOnce(&mut crate::project::LightSettings)) -> bool {
    match &mut actor.scene {
        Some(
            SceneActor::DirectionalLight(l)
            | SceneActor::PointLight(l)
            | SceneActor::SpotLight(l)
            | SceneActor::RectLight(l)
            | SceneActor::SkyLight(l),
        ) => {
            f(l);
            true
        }
        _ => false,
    }
}

fn edit_camera(actor: &mut Actor, f: impl FnOnce(&mut crate::project::CameraSettings)) -> bool {
    match &mut actor.scene {
        Some(SceneActor::Camera(c) | SceneActor::CineCamera(c)) => {
            f(c);
            true
        }
        _ => false,
    }
}

fn xyz_cells(
    ui: &mut egui::Ui,
    id_base: (&str, usize),
    vec_internal: &mut Vec3,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
) -> Option<(egui::Id, bool)> {
    let mut display = to_display(*vec_internal);
    let mut edited = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        for (axis, idx) in [("X ", 0), ("Y ", 1), ("Z ", 2)] {
            let cell_id = ui.make_persistent_id((id_base.0, id_base.1, idx));
            let r = ui.add_sized(
                [56., 20.],
                egui::DragValue::new(&mut display[idx])
                    .prefix(axis)
                    .range(range.clone())
                    .speed(speed),
            );
            if r.changed() {
                *vec_internal = from_display(display);
                edited = Some((cell_id, r.dragged()));
            }
        }
    });
    edited
}

impl Editor {
    fn current_target_selection(&self) -> BTreeSet<usize> {
        let mut set = self.chrome.group_selection.clone();
        if let Some(selected) = self.selected_actor {
            if selected < self.project.actors.len() {
                set.insert(selected);
            }
        }
        set.retain(|&i| i < self.project.actors.len());
        set
    }

    pub(super) fn open_property_matrix(&mut self, seed: Option<usize>) {
        self.property_matrix.open = true;
        if let Some(i) = seed.filter(|&idx| idx < self.project.actors.len()) {
            if !self.chrome.group_selection.contains(&i) {
                self.select_actor(i);
            }
        }
        let sel = self.current_target_selection();
        if sel.is_empty() {
            self.property_matrix.scope = MatrixScope::All;
            self.property_matrix.checked = (0..self.project.actors.len()).collect();
        } else {
            self.property_matrix.scope = MatrixScope::Selection;
            self.property_matrix.checked = sel.clone();
        }
        self.property_matrix.last_selection = sel;
        if let Some(&first) = self.property_matrix.checked.iter().next() {
            if let Some(actor) = self.project.actors.get(first) {
                self.property_matrix.batch.visible = actor.visible;
                self.property_matrix.batch.mobility = actor.mobility;
                self.property_matrix.batch.pos_abs = to_display(actor.position);
                self.property_matrix.batch.rot_abs = to_display(actor.rotation);
                self.property_matrix.batch.scale = actor.scale;
                if let Some(tint) = actor.material_tint {
                    self.property_matrix.batch.tint = tint;
                }
            }
        }
    }

    fn actor_type_label(&self, actor: &Actor) -> &'static str {
        actor.scene.map_or_else(
            || {
                if self.project.assets[actor.asset].mesh.rig.is_some() {
                    "Skeletal Mesh"
                } else {
                    "Static Mesh"
                }
            },
            |s| s.kind().label(),
        )
    }

    fn matrix_rows(&self) -> Vec<usize> {
        let selection = self.current_target_selection();
        let filter = self.property_matrix.filter.trim().to_lowercase();
        let indices: Vec<usize> = match self.property_matrix.scope {
            MatrixScope::Selection => selection.into_iter().collect(),
            MatrixScope::All => (0..self.project.actors.len()).collect(),
        };
        indices
            .into_iter()
            .filter(|&i| {
                let actor = &self.project.actors[i];
                self.property_matrix.kind.matches(actor)
                    && (filter.is_empty()
                        || super::details_panel::matches(&filter, &actor.name)
                        || super::details_panel::matches(&filter, self.actor_type_label(actor)))
            })
            .collect()
    }

    fn apply_bulk_mutation(&mut self, targets: &[usize], mut mutate: impl FnMut(&mut Actor)) {
        if targets.is_empty() {
            return;
        }
        let before = self.history_snapshot();
        let mut changed = 0usize;
        for &i in targets {
            let Some(orig) = self.project.actors.get(i) else {
                continue;
            };
            let mut candidate = orig.clone();
            mutate(&mut candidate);
            let valid_scene = candidate.scene.is_none_or(SceneActor::valid);
            let valid_mobility = candidate.mobility == Mobility::Movable
                || candidate.physics.is_none_or(|p| !p.enabled);
            let valid_pose = candidate.position.is_finite()
                && candidate.rotation.is_finite()
                && candidate.scale.is_finite()
                && candidate.scale >= 0.001;
            if valid_scene && valid_mobility && valid_pose && Self::actor_differs(orig, &candidate)
            {
                self.project.actors[i] = candidate;
                changed += 1;
            }
        }
        if changed > 0 {
            self.dirty = true;
            self.record_bulk_edit(before, false);
            self.status = (true, format!("Bulk edited {changed} actor(s)"));
        }
    }

    fn actor_differs(a: &Actor, b: &Actor) -> bool {
        a.name != b.name
            || a.visible != b.visible
            || a.mobility != b.mobility
            || a.position != b.position
            || a.rotation != b.rotation
            || a.scale != b.scale
            || a.material_tint != b.material_tint
            || a.scene != b.scene
    }

    fn commit_row_edit(
        &mut self,
        index: usize,
        candidate: Actor,
        cell_id: Option<egui::Id>,
        dragged: bool,
    ) {
        let Some(orig) = self.project.actors.get(index) else {
            return;
        };
        let trimmed = candidate.name.trim();
        let valid_name = !trimmed.is_empty() && trimmed.len() <= 128;
        let valid_scene = candidate.scene.is_none_or(SceneActor::valid);
        let valid_mobility =
            candidate.mobility == Mobility::Movable || candidate.physics.is_none_or(|p| !p.enabled);
        let valid_pose = candidate.position.is_finite()
            && candidate.rotation.is_finite()
            && candidate.scale.is_finite()
            && candidate.scale >= 0.001;
        if !(valid_name && valid_scene && valid_mobility && valid_pose) {
            return;
        }
        if !Self::actor_differs(orig, &candidate) {
            return;
        }
        let merge = cell_id.is_some() && self.property_matrix.active_drag == cell_id;
        let before = self.history_snapshot();
        self.project.actors[index] = candidate;
        self.dirty = true;
        self.record_bulk_edit(before, merge);
        self.property_matrix.active_drag = if dragged { cell_id } else { None };
    }

    pub(super) fn property_matrix_window(&mut self, ctx: &egui::Context) {
        if !self.property_matrix.open {
            return;
        }
        if ctx.input(|i| !i.pointer.any_down()) {
            self.property_matrix.active_drag = None;
        }
        let actor_count = self.project.actors.len();
        self.property_matrix.checked.retain(|&i| i < actor_count);
        let selection = self.current_target_selection();
        if self.property_matrix.scope == MatrixScope::Selection
            && selection != self.property_matrix.last_selection
        {
            self.property_matrix.checked = selection.clone();
            self.property_matrix.last_selection = selection.clone();
        }

        let mut open = self.property_matrix.open;
        egui::Window::new("Property Matrix")
            .open(&mut open)
            .resizable(true)
            .default_size([980., 520.])
            .min_width(540.)
            .min_height(300.)
            .show(ctx, |ui| {
                self.property_matrix_contents(ui, &selection);
            });
        self.property_matrix.open = open;
    }

    fn property_matrix_contents(&mut self, ui: &mut egui::Ui, selection: &BTreeSet<usize>) {
        // Toolbar: Scope, Kind filter, Search, Row check helpers
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
            let sel_label = format!("Selected ({})", selection.len());
            let all_label = format!("All Actors ({})", self.project.actors.len());
            if ui
                .selectable_label(self.property_matrix.scope == MatrixScope::Selection, sel_label)
                .clicked()
            {
                self.property_matrix.scope = MatrixScope::Selection;
                self.property_matrix.checked = selection.clone();
                self.property_matrix.last_selection = selection.clone();
            }
            if ui
                .selectable_label(self.property_matrix.scope == MatrixScope::All, all_label)
                .clicked()
            {
                self.property_matrix.scope = MatrixScope::All;
            }
            ui.separator();
            egui::ComboBox::from_id_salt("matrix-kind-filter")
                .selected_text(self.property_matrix.kind.label())
                .show_ui(ui, |ui| {
                    for kind in MatrixKind::ALL {
                        ui.selectable_value(&mut self.property_matrix.kind, kind, kind.label());
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.property_matrix.filter)
                    .hint_text("Filter name or type...")
                    .desired_width(180.),
            );
            if !self.property_matrix.filter.is_empty() && ui.small_button("×").clicked() {
                self.property_matrix.filter.clear();
            }
        });

        let rows = self.matrix_rows();
        let target_rows: Vec<usize> = rows
            .iter()
            .copied()
            .filter(|i| self.property_matrix.checked.contains(i))
            .collect();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
            ui.small(format!(
                "Showing {} actor(s) · {} checked for batch edit",
                rows.len(),
                target_rows.len()
            ));
            if ui.small_button("Check Visible").clicked() {
                self.property_matrix.checked.extend(rows.iter().copied());
            }
            if ui.small_button("Uncheck Visible").clicked() {
                for i in &rows {
                    self.property_matrix.checked.remove(i);
                }
            }
            let can_select = !target_rows.is_empty();
            if ui
                .add_enabled(can_select, egui::Button::new("Select Checked in Level").small())
                .clicked()
            {
                if let Some(&first) = target_rows.first() {
                    self.select_actor(first);
                    self.chrome.group_selection.extend(target_rows.iter().copied());
                    self.property_matrix.last_selection = self.current_target_selection();
                }
            }
        });

        if rows.is_empty() {
            ui.separator();
            ui.add_space(12.);
            if self.property_matrix.scope == MatrixScope::Selection && selection.is_empty() {
                ui.weak("No actors selected in the level.");
                if ui.button("Show All Scene Actors").clicked() {
                    self.property_matrix.scope = MatrixScope::All;
                    self.property_matrix.checked = (0..self.project.actors.len()).collect();
                }
            } else {
                ui.weak("No actors match the current filter.");
            }
            return;
        }

        self.batch_edit_bar(ui, &target_rows);
        ui.separator();
        self.property_matrix_grid(ui, &rows);
    }

    fn batch_edit_bar(&mut self, ui: &mut egui::Ui, targets: &[usize]) {
        let has_targets = !targets.is_empty();
        let any_mesh = targets
            .iter()
            .any(|&i| self.project.actors[i].scene.is_none());
        let any_light = targets
            .iter()
            .any(|&i| is_light(self.project.actors[i].scene));
        let any_camera = targets.iter().any(|&i| {
            matches!(
                self.project.actors[i].scene,
                Some(SceneActor::Camera(_) | SceneActor::CineCamera(_))
            )
        });
        let any_volume = targets
            .iter()
            .any(|&i| matches!(self.project.actors[i].scene, Some(SceneActor::Volume(_))));

        egui::CollapsingHeader::new(format!("Batch Edit Checked ({})", targets.len()))
            .id_salt("property-matrix-batch")
            .default_open(true)
            .show(ui, |ui| {
                ui.add_enabled_ui(has_targets, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
                        ui.checkbox(&mut self.property_matrix.batch.visible, "Visible");
                        let vis_btn = ui.small_button("Apply");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("test-matrix-batch-visible"),
                                vis_btn.rect,
                            )
                        });
                        if vis_btn.clicked() {
                            let val = self.property_matrix.batch.visible;
                            self.apply_bulk_mutation(targets, |a| a.visible = val);
                        }

                        ui.separator();
                        ui.small("Mobility");
                        egui::ComboBox::from_id_salt("matrix-batch-mobility")
                            .selected_text(match self.property_matrix.batch.mobility {
                                Mobility::Static => "Static",
                                Mobility::Movable => "Movable",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.property_matrix.batch.mobility,
                                    Mobility::Static,
                                    "Static",
                                );
                                ui.selectable_value(
                                    &mut self.property_matrix.batch.mobility,
                                    Mobility::Movable,
                                    "Movable",
                                );
                            });
                        if ui.small_button("Apply").clicked() {
                            let mob = self.property_matrix.batch.mobility;
                            self.apply_bulk_mutation(targets, |a| a.mobility = mob);
                        }

                        ui.separator();
                        ui.small("Scale");
                        ui.add(
                            egui::DragValue::new(&mut self.property_matrix.batch.scale)
                                .range(0.01..=1000.)
                                .speed(0.05),
                        );
                        let scale_btn = ui.small_button("Set");
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("test-matrix-batch-scale"),
                                scale_btn.rect,
                            )
                        });
                        if scale_btn.clicked() {
                            let s = self.property_matrix.batch.scale;
                            self.apply_bulk_mutation(targets, |a| a.scale = s);
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
                        ui.small("Offset");
                        for (axis, idx) in [("X ", 0), ("Y ", 1), ("Z ", 2)] {
                            ui.add_sized(
                                [54., 20.],
                                egui::DragValue::new(&mut self.property_matrix.batch.pos_offset[idx])
                                    .prefix(axis)
                                    .range(-10_000. ..=10_000.)
                                    .speed(0.1),
                            );
                        }
                        if ui.small_button("Offset Pos").clicked() {
                            let delta = from_display(self.property_matrix.batch.pos_offset);
                            self.apply_bulk_mutation(targets, |a| a.position += delta);
                        }

                        ui.separator();
                        ui.small("Pos");
                        for (axis, idx) in [("X ", 0), ("Y ", 1), ("Z ", 2)] {
                            ui.add_sized(
                                [54., 20.],
                                egui::DragValue::new(&mut self.property_matrix.batch.pos_abs[idx])
                                    .prefix(axis)
                                    .range(-10_000. ..=10_000.)
                                    .speed(0.1),
                            );
                        }
                        if ui.small_button("Set Pos").clicked() {
                            let pos = from_display(self.property_matrix.batch.pos_abs);
                            self.apply_bulk_mutation(targets, |a| a.position = pos);
                        }

                        ui.separator();
                        ui.small("Rot");
                        for (axis, idx) in [("X ", 0), ("Y ", 1), ("Z ", 2)] {
                            ui.add_sized(
                                [52., 20.],
                                egui::DragValue::new(&mut self.property_matrix.batch.rot_abs[idx])
                                    .prefix(axis)
                                    .range(-360. ..=360.)
                                    .speed(0.5),
                            );
                        }
                        if ui.small_button("Set Rot").clicked() {
                            let rot = from_display(self.property_matrix.batch.rot_abs);
                            self.apply_bulk_mutation(targets, |a| a.rotation = rot);
                        }
                    });

                    if any_mesh || any_light || any_camera || any_volume {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
                            if any_mesh {
                                ui.small("Tint");
                                ui.color_edit_button_rgb(&mut self.property_matrix.batch.tint);
                                if ui.small_button("Apply Tint").clicked() {
                                    let tint = self.property_matrix.batch.tint;
                                    self.apply_bulk_mutation(targets, |a| {
                                        if a.scene.is_none() {
                                            a.material_tint = Some(tint);
                                        }
                                    });
                                }
                                if ui.small_button("Clear Tint").clicked() {
                                    self.apply_bulk_mutation(targets, |a| {
                                        if a.scene.is_none() {
                                            a.material_tint = None;
                                        }
                                    });
                                }
                            }
                            if any_light {
                                ui.separator();
                                ui.small("Intensity");
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.property_matrix.batch.light_intensity,
                                    )
                                    .range(0. ..=1000.)
                                    .speed(0.1),
                                );
                                if ui.small_button("Set").clicked() {
                                    let v = self.property_matrix.batch.light_intensity;
                                    self.apply_bulk_mutation(targets, |a| {
                                        edit_light(a, |l| l.intensity = v);
                                    });
                                }
                                ui.color_edit_button_rgb(
                                    &mut self.property_matrix.batch.light_color,
                                );
                                if ui.small_button("Set Color").clicked() {
                                    let c = self.property_matrix.batch.light_color;
                                    self.apply_bulk_mutation(targets, |a| {
                                        edit_light(a, |l| l.color = c);
                                    });
                                }
                                ui.small("Range");
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.property_matrix.batch.light_range,
                                    )
                                    .range(0.05..=10_000.)
                                    .speed(0.25),
                                );
                                if ui.small_button("Set").clicked() {
                                    let r = self.property_matrix.batch.light_range;
                                    self.apply_bulk_mutation(targets, |a| {
                                        edit_light(a, |l| l.range = r);
                                    });
                                }
                            }
                            if any_camera {
                                ui.separator();
                                ui.small("FOV");
                                ui.add(
                                    egui::DragValue::new(&mut self.property_matrix.batch.camera_fov)
                                        .range(5. ..=170.)
                                        .speed(0.5),
                                );
                                if ui.small_button("Set FOV").clicked() {
                                    let fov = self.property_matrix.batch.camera_fov;
                                    self.apply_bulk_mutation(targets, |a| {
                                        edit_camera(a, |c| c.fov_deg = fov);
                                    });
                                }
                            }
                            if any_volume {
                                ui.separator();
                                ui.checkbox(
                                    &mut self.property_matrix.batch.volume_unbound,
                                    "Unbound",
                                );
                                if ui.small_button("Apply").clicked() {
                                    let unbound = self.property_matrix.batch.volume_unbound;
                                    self.apply_bulk_mutation(targets, |a| {
                                        if let Some(SceneActor::Volume(v)) = &mut a.scene {
                                            v.unbound = unbound;
                                        }
                                    });
                                }
                                ui.small("Priority");
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.property_matrix.batch.volume_priority,
                                    )
                                    .range(-1000. ..=1000.)
                                    .speed(0.5),
                                );
                                if ui.small_button("Set").clicked() {
                                    let priority = self.property_matrix.batch.volume_priority;
                                    self.apply_bulk_mutation(targets, |a| {
                                        if let Some(SceneActor::Volume(v)) = &mut a.scene {
                                            v.priority = priority;
                                        }
                                    });
                                }
                            }
                        });
                    }
                });
            });
    }

    fn property_matrix_grid(&mut self, ui: &mut egui::Ui, rows: &[usize]) {
        egui::ScrollArea::both()
            .id_salt("property-matrix-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("property-matrix-grid")
                    .striped(true)
                    .spacing([10., 5.])
                    .show(ui, |ui| {
                        for heading in [
                            "✓",
                            "Actor Name",
                            "Type",
                            "Visible",
                            "Mobility",
                            "Location (X, Y, Z)",
                            "Rotation (X, Y, Z)",
                            "Scale",
                            "Tint",
                            "Component",
                        ] {
                            ui.strong(heading);
                        }
                        ui.end_row();

                        for &i in rows {
                            let orig = self.project.actors[i].clone();
                            let type_label = self.actor_type_label(&orig);
                            let mut candidate = orig.clone();
                            let mut cell_edit: Option<(Option<egui::Id>, bool)> = None;

                            let mut checked = self.property_matrix.checked.contains(&i);
                            let chk = ui.checkbox(&mut checked, "");
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::new(("test-matrix-row-check", i)),
                                    chk.rect,
                                )
                            });
                            if chk.changed() {
                                if checked {
                                    self.property_matrix.checked.insert(i);
                                } else {
                                    self.property_matrix.checked.remove(&i);
                                }
                            }

                            ui.horizontal(|ui| {
                                let name_id = ui.make_persistent_id(("matrix-name", i));
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut candidate.name)
                                            .desired_width(135.),
                                    )
                                    .changed()
                                {
                                    cell_edit = Some((Some(name_id), true));
                                }
                                let active = self.selected_actor == Some(i);
                                if ui
                                    .selectable_label(active, "Sel")
                                    .on_hover_text("Select this actor in Viewport")
                                    .clicked()
                                {
                                    self.select_actor(i);
                                }
                            });

                            ui.label(RichText::new(type_label).color(DIM));

                            if ui.checkbox(&mut candidate.visible, "").changed() {
                                cell_edit = Some((None, false));
                            }

                            let sim_locked = candidate.physics.is_some_and(|p| p.enabled);
                            ui.add_enabled_ui(!sim_locked, |ui| {
                                egui::ComboBox::from_id_salt(("matrix-mob", i))
                                    .width(74.)
                                    .selected_text(match candidate.mobility {
                                        Mobility::Static => "Static",
                                        Mobility::Movable => "Movable",
                                    })
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_value(
                                                &mut candidate.mobility,
                                                Mobility::Static,
                                                "Static",
                                            )
                                            .changed()
                                        {
                                            cell_edit = Some((None, false));
                                        }
                                        if ui
                                            .selectable_value(
                                                &mut candidate.mobility,
                                                Mobility::Movable,
                                                "Movable",
                                            )
                                            .changed()
                                        {
                                            cell_edit = Some((None, false));
                                        }
                                    });
                            })
                            .response
                            .on_disabled_hover_text("Simulating physics actors stay Movable");

                            if let Some((cid, dragged)) = xyz_cells(
                                ui,
                                ("matrix-pos", i),
                                &mut candidate.position,
                                -10_000. ..=10_000.,
                                0.05,
                            ) {
                                cell_edit = Some((Some(cid), dragged));
                            }

                            if let Some((cid, dragged)) = xyz_cells(
                                ui,
                                ("matrix-rot", i),
                                &mut candidate.rotation,
                                -360. ..=360.,
                                0.5,
                            ) {
                                cell_edit = Some((Some(cid), dragged));
                            }

                            let scale_id = ui.make_persistent_id(("matrix-scale", i));
                            let sr = ui.add_sized(
                                [56., 20.],
                                egui::DragValue::new(&mut candidate.scale)
                                    .range(0.01..=1000.)
                                    .speed(0.02),
                            );
                            if sr.changed() {
                                cell_edit = Some((Some(scale_id), sr.dragged()));
                            }

                            if candidate.scene.is_none() {
                                ui.horizontal(|ui| {
                                    let mut tint = candidate.material_tint.unwrap_or([1., 1., 1.]);
                                    if ui.color_edit_button_rgb(&mut tint).changed() {
                                        candidate.material_tint = Some(tint);
                                        cell_edit = Some((None, false));
                                    }
                                    if candidate.material_tint.is_some()
                                        && ui
                                            .small_button("×")
                                            .on_hover_text("Clear Material Tint")
                                            .clicked()
                                    {
                                        candidate.material_tint = None;
                                        cell_edit = Some((None, false));
                                    }
                                });
                            } else {
                                ui.weak("—");
                            }

                            ui.horizontal(|ui| match &mut candidate.scene {
                                Some(
                                    SceneActor::DirectionalLight(l)
                                    | SceneActor::PointLight(l)
                                    | SceneActor::SpotLight(l)
                                    | SceneActor::RectLight(l)
                                    | SceneActor::SkyLight(l),
                                ) => {
                                    let int_id = ui.make_persistent_id(("matrix-lint", i));
                                    let r = ui.add_sized(
                                        [54., 20.],
                                        egui::DragValue::new(&mut l.intensity)
                                            .prefix("I ")
                                            .range(0. ..=1000.)
                                            .speed(0.05),
                                    );
                                    if r.changed() {
                                        cell_edit = Some((Some(int_id), r.dragged()));
                                    }
                                    if ui.color_edit_button_rgb(&mut l.color).changed() {
                                        cell_edit = Some((None, false));
                                    }
                                    if matches!(
                                        orig.scene,
                                        Some(SceneActor::PointLight(_) | SceneActor::SpotLight(_))
                                    ) {
                                        let rng_id = ui.make_persistent_id(("matrix-lrng", i));
                                        let rr = ui.add_sized(
                                            [54., 20.],
                                            egui::DragValue::new(&mut l.range)
                                                .prefix("R ")
                                                .range(0.05..=10_000.)
                                                .speed(0.25),
                                        );
                                        if rr.changed() {
                                            cell_edit = Some((Some(rng_id), rr.dragged()));
                                        }
                                    }
                                }
                                Some(SceneActor::Camera(c) | SceneActor::CineCamera(c)) => {
                                    let fov_id = ui.make_persistent_id(("matrix-fov", i));
                                    let fr = ui.add_sized(
                                        [58., 20.],
                                        egui::DragValue::new(&mut c.fov_deg)
                                            .prefix("FOV ")
                                            .range(5. ..=170.)
                                            .speed(0.5),
                                    );
                                    if fr.changed() {
                                        cell_edit = Some((Some(fov_id), fr.dragged()));
                                    }
                                    let ap_id = ui.make_persistent_id(("matrix-ap", i));
                                    let ar = ui.add_sized(
                                        [54., 20.],
                                        egui::DragValue::new(&mut c.aperture)
                                            .prefix("f/")
                                            .range(0.7..=64.)
                                            .speed(0.1),
                                    );
                                    if ar.changed() {
                                        cell_edit = Some((Some(ap_id), ar.dragged()));
                                    }
                                }
                                Some(SceneActor::Volume(v)) => {
                                    if ui.checkbox(&mut v.unbound, "Unbound").changed() {
                                        cell_edit = Some((None, false));
                                    }
                                    let pr_id = ui.make_persistent_id(("matrix-prio", i));
                                    let pr = ui.add_sized(
                                        [54., 20.],
                                        egui::DragValue::new(&mut v.priority)
                                            .prefix("P ")
                                            .range(-1000. ..=1000.)
                                            .speed(0.5),
                                    );
                                    if pr.changed() {
                                        cell_edit = Some((Some(pr_id), pr.dragged()));
                                    }
                                }
                                _ => {
                                    ui.weak("—");
                                }
                            });

                            ui.end_row();
                            if let Some((cid, dragged)) = cell_edit {
                                self.commit_row_edit(i, candidate, cid, dragged);
                            }
                        }
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::SceneActorKind;

    #[test]
    fn property_matrix_coordinate_mapping_and_kind_filters() -> anyhow::Result<()> {
        let internal = Vec3::new(1.5, 4.0, -2.0);
        let disp = to_display(internal);
        assert_eq!(disp, Vec3::new(1.5, -2.0, 4.0));
        assert_eq!(from_display(disp), internal);

        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Matrix Filter")?;
        let terrain = project.create_terrain()?;
        let point = project.place_scene_actor(SceneActorKind::PointLight, Vec3::ZERO)?;
        let cam = project.place_scene_actor(SceneActorKind::Camera, Vec3::X)?;
        let vol = project.place_scene_actor(SceneActorKind::Volume, Vec3::Z)?;

        assert!(MatrixKind::Meshes.matches(&project.actors[terrain]));
        assert!(!MatrixKind::Meshes.matches(&project.actors[point]));
        assert!(MatrixKind::Lights.matches(&project.actors[point]));
        assert!(MatrixKind::Cameras.matches(&project.actors[cam]));
        assert!(MatrixKind::Volumes.matches(&project.actors[vol]));

        let defaults = BatchValues::default();
        assert_eq!(defaults.scale, 1.);
        assert_eq!(defaults.camera_fov, 45.);
        assert_eq!(defaults.light_intensity, 1.);
        assert!(defaults.visible);
        Ok(())
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; exercises Property Matrix clicks and undo"]
    fn property_matrix_bulk_edits_checked_actors_with_single_undo_step() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Matrix Test")?;
        let terrain = project.create_terrain()?;
        let light_a =
            project.place_scene_actor(SceneActorKind::PointLight, Vec3::new(0., 2., 0.))?;
        let light_b =
            project.place_scene_actor(SceneActorKind::SpotLight, Vec3::new(3., 2., 0.))?;
        let state = super::super::tests::offscreen_gpu()?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;

        app.select_actor(light_a);
        app.chrome.group_selection.extend([light_a, light_b]);
        app.open_property_matrix(None);
        assert!(app.property_matrix.open);
        assert_eq!(
            app.property_matrix.checked,
            BTreeSet::from([light_a, light_b])
        );

        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let frame = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400., 900.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
        };
        let click = |app: &mut Editor, id| {
            let p = ctx
                .data(|d| d.get_temp::<Rect>(id))
                .expect("Property Matrix control is rendered")
                .center();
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
            frame(app, vec![]);
        };

        app.property_matrix.batch.visible = false;
        app.property_matrix.batch.scale = 2.5;
        for _ in 0..2 {
            frame(&mut app, vec![]);
        }
        click(&mut app, egui::Id::new("test-matrix-batch-visible"));
        assert!(!app.project.actors[light_a].visible);
        assert!(!app.project.actors[light_b].visible);
        assert!(app.project.actors[terrain].visible);

        click(&mut app, egui::Id::new("test-matrix-batch-scale"));
        assert_eq!(app.project.actors[light_a].scale, 2.5);
        assert_eq!(app.project.actors[light_b].scale, 2.5);

        app.apply_bulk_mutation(&[light_a, light_b], |a| {
            edit_light(a, |l| l.intensity = 7.5);
        });
        assert!(matches!(
            app.project.actors[light_a].scene,
            Some(SceneActor::PointLight(l)) if l.intensity == 7.5
        ));
        assert!(matches!(
            app.project.actors[light_b].scene,
            Some(SceneActor::SpotLight(l)) if l.intensity == 7.5
        ));

        // Undo reverts the intensity edit cleanly, then scale, then visibility.
        app.scene_history(false);
        assert!(matches!(
            app.project.actors[light_a].scene,
            Some(SceneActor::PointLight(l)) if l.intensity != 7.5
        ));
        app.scene_history(false);
        assert_eq!(app.project.actors[light_a].scale, 1.);
        app.scene_history(false);
        assert!(app.project.actors[light_a].visible);
        assert!(app.project.actors[light_b].visible);
        Ok(())
    }
}
