//! Phase 2 Large World, Collaboration & Variant Tools:
//! - Layers (#73)
//! - World Partition (#72) & One File Per Actor / Git Source Control (#75)
//! - Level Instances & Prefabs (#74, #76)
//! - Variant Manager (Window > Variant Manager)

use super::*;
use crate::project::{
    external_actors_dir, Builtin, Level, LevelInstanceEntry, PrefabDef, PrefabMember, SceneActor,
    SceneLayer, VariantActorCapture, VariantOption, VariantSet,
};
use anyhow::{ensure, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PartitionTab {
    #[default]
    StreamingGrid,
    InstancesPrefabs,
    OfpaSourceControl,
}

#[derive(Default)]
pub(super) struct LargeWorldsUi {
    pub(super) layers_open: bool,
    pub(super) partition_open: bool,
    pub(super) variant_open: bool,
    partition_tab: PartitionTab,
    new_layer_name: String,
    new_layer_color: [u8; 3],
    selected_layer: Option<u32>,
    instance_level_name: String,
    prefab_name_draft: String,
    variant_set_draft: String,
    variant_opt_draft: String,
    selected_variant_set: usize,
    git_commit_msg: String,
    git_status_lines: Vec<String>,
    git_diff_summary: String,
    git_last_checked_root: Option<std::path::PathBuf>,
}

fn selected_actor_set(editor: &Editor) -> BTreeSet<usize> {
    let mut set = editor.chrome.group_selection.clone();
    if let Some(sel) = editor.selected_actor {
        if sel < editor.project.actors.len() {
            set.insert(sel);
        }
    }
    set.retain(|&i| i < editor.project.actors.len());
    set
}

fn color_swatch_u8(ui: &mut egui::Ui, rgb: &mut [u8; 3]) -> bool {
    let mut c = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let changed = ui.color_edit_button_srgba(&mut c).changed();
    if changed {
        *rgb = [c.r(), c.g(), c.b()];
    }
    changed
}

impl Editor {
    /// Returns true if an actor passes Data Layers, World Partition spatial streaming,
    /// and Sequencer Spawnable visibility checks for viewport rendering.
    pub(super) fn actor_world_visible(&self, index: usize, camera_pos: Vec3) -> bool {
        let Some(actor) = self.project.actors.get(index) else {
            return false;
        };
        if !self.project.world.layers_allow(&actor.world.layer_ids) {
            return false;
        }
        if let Some([start, end]) = actor.world.spawn_window {
            let frame = self.transport.frame();
            if self.show_sequencer && (frame < start || frame > end) {
                return false;
            }
        }
        if self.project.world.partition.enabled && actor.world.spatially_loaded.unwrap_or(true) {
            let skip_streaming = actor.scene.is_some_and(|s| {
                s.environment_member() || matches!(s, SceneActor::Camera(_) | SceneActor::CineCamera(_) | SceneActor::Volume(_))
            }) || self.project.assets.get(actor.asset).is_some_and(|a| a.builtin == Some(Builtin::Landscape));
            if !skip_streaming && !self.project.world.partition.cell_loaded(actor.position, camera_pos) {
                return false;
            }
        }
        true
    }

    pub(super) fn draw_large_world_windows(&mut self, ctx: &egui::Context) {
        self.layers_window(ctx);
        self.world_partition_window(ctx);
        self.variant_manager_window(ctx);
    }

    // =========================================================================
    // Layers Window (#73)
    // =========================================================================
    pub(super) fn layers_window(&mut self, ctx: &egui::Context) {
        if !self.large_worlds.layers_open {
            return;
        }
        if self.large_worlds.new_layer_color == [0, 0, 0] {
            self.large_worlds.new_layer_color = [74, 158, 255];
        }
        let mut open = true;
        egui::Window::new("Data Layers")
            .open(&mut open)
            .resizable(true)
            .default_size([460., 360.])
            .show(ctx, |ui| {
                let selection = selected_actor_set(self);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.large_worlds.new_layer_name)
                            .hint_text("New Data Layer name...")
                            .desired_width(180.),
                    );
                    color_swatch_u8(ui, &mut self.large_worlds.new_layer_color);
                    if ui.button("Create Layer").clicked() {
                        let name = self.large_worlds.new_layer_name.trim().to_owned();
                        if !name.is_empty()
                            && !self.project.world.layers.iter().any(|l| l.name == name)
                        {
                            let id = self.project.world.alloc_id();
                            let color = self.large_worlds.new_layer_color;
                            self.project.world.layers.push(SceneLayer {
                                id,
                                name,
                                color,
                                visible: true,
                                loaded: true,
                            });
                            self.large_worlds.selected_layer = Some(id);
                            self.large_worlds.new_layer_name.clear();
                            self.dirty = true;
                        }
                    }
                });
                ui.weak(format!("Selected actors in level: {}", selection.len()));
                ui.separator();

                if self.project.world.layers.is_empty() {
                    ui.weak("No Data Layers created yet. Add a layer above to toggle actor groups cleanly.");
                    return;
                }

                let mut assign_to: Option<u32> = None;
                let mut unassign_from: Option<u32> = None;
                let mut select_layer: Option<u32> = None;
                let mut delete_layer: Option<u32> = None;
                let mut mutated = false;

                let counts: BTreeMap<u32, usize> = {
                    let mut map = BTreeMap::new();
                    for a in &self.project.actors {
                        for &lid in &a.world.layer_ids {
                            *map.entry(lid).or_default() += 1;
                        }
                    }
                    map
                };

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for layer in &mut self.project.world.layers {
                        ui.horizontal(|ui| {
                            mutated |= ui.checkbox(&mut layer.visible, "").on_hover_text("Visible").changed();
                            mutated |= ui.checkbox(&mut layer.loaded, "Load").on_hover_text("Loaded in Editor").changed();
                            mutated |= color_swatch_u8(ui, &mut layer.color);
                            let selected = self.large_worlds.selected_layer == Some(layer.id);
                            let count = counts.get(&layer.id).copied().unwrap_or(0);
                            if ui.selectable_label(selected, format!("{} ({count})", layer.name)).clicked() {
                                self.large_worlds.selected_layer = Some(layer.id);
                            }
                            if ui
                                .add_enabled(!selection.is_empty(), egui::Button::new("+Assign").small())
                                .clicked()
                            {
                                assign_to = Some(layer.id);
                            }
                            if ui
                                .add_enabled(!selection.is_empty(), egui::Button::new("-Remove").small())
                                .clicked()
                            {
                                unassign_from = Some(layer.id);
                            }
                            if ui.add_enabled(count > 0, egui::Button::new("Select").small()).clicked() {
                                select_layer = Some(layer.id);
                            }
                            if ui.small_button("×").on_hover_text("Delete Data Layer").clicked() {
                                delete_layer = Some(layer.id);
                            }
                        });
                    }
                });

                if let Some(lid) = assign_to {
                    let before = self.history_snapshot();
                    for &i in &selection {
                        let list = &mut self.project.actors[i].world.layer_ids;
                        if !list.contains(&lid) {
                            list.push(lid);
                        }
                    }
                    self.dirty = true;
                    self.record_edit("Assign Actors to Data Layer", before);
                }
                if let Some(lid) = unassign_from {
                    let before = self.history_snapshot();
                    for i in selection {
                        self.project.actors[i].world.layer_ids.retain(|&id| id != lid);
                    }
                    self.dirty = true;
                    self.record_edit("Remove Actors from Data Layer", before);
                }
                if let Some(lid) = select_layer {
                    let actors: Vec<usize> = self
                        .project
                        .actors
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| a.world.layer_ids.contains(&lid))
                        .map(|(i, _)| i)
                        .collect();
                    if let Some(&first) = actors.first() {
                        self.select_actor(first);
                        self.chrome.group_selection.extend(actors);
                    }
                }
                if let Some(lid) = delete_layer {
                    self.project.world.layers.retain(|l| l.id != lid);
                    for actor in &mut self.project.actors {
                        actor.world.layer_ids.retain(|&id| id != lid);
                    }
                    mutated = true;
                }
                if mutated {
                    self.dirty = true;
                }
            });
        self.large_worlds.layers_open = open;
    }

    // =========================================================================
    // World Partition, Level Instances / Prefabs, OFPA & Git (#72, #74, #75, #76)
    // =========================================================================
    pub(super) fn world_partition_window(&mut self, ctx: &egui::Context) {
        if !self.large_worlds.partition_open {
            return;
        }
        let mut open = true;
        egui::Window::new("World Partition, Collaboration & Prefabs")
            .open(&mut open)
            .resizable(true)
            .default_size([700., 490.])
            .min_width(480.)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
                    for (tab, label) in [
                        (PartitionTab::StreamingGrid, "World Partition Grid"),
                        (PartitionTab::InstancesPrefabs, "Level Instances & Prefabs"),
                        (PartitionTab::OfpaSourceControl, "OFPA & Git Source Control"),
                    ] {
                        let active = self.large_worlds.partition_tab == tab;
                        if ui
                            .add(egui::Button::new(label).fill(if active { BLUE } else { TOOL }))
                            .clicked()
                        {
                            self.large_worlds.partition_tab = tab;
                        }
                    }
                });
                ui.separator();
                match self.large_worlds.partition_tab {
                    PartitionTab::StreamingGrid => self.draw_world_partition_tab(ui),
                    PartitionTab::InstancesPrefabs => self.draw_instances_prefabs_tab(ui),
                    PartitionTab::OfpaSourceControl => self.draw_ofpa_git_tab(ui),
                }
            });
        self.large_worlds.partition_open = open;
    }

    fn draw_world_partition_tab(&mut self, ui: &mut egui::Ui) {
        let mut cfg = self.project.world.partition.clone();
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            changed |= ui
                .checkbox(&mut cfg.enabled, "Enable Spatial Cell Streaming")
                .on_hover_text("Automatically stream out distant mesh actors outside Loading Range.")
                .changed();
            ui.small("Cell Size (m)");
            changed |= ui
                .add(egui::DragValue::new(&mut cfg.cell_size).range(16. ..=512.).speed(1.))
                .changed();
            ui.small("Loading Range (m)");
            changed |= ui
                .add(egui::DragValue::new(&mut cfg.loading_range).range(24. ..=2000.).speed(2.))
                .changed();
            if ui.small_button("Reset Pins/Unloads").clicked() {
                cfg.pinned_cells.clear();
                cfg.unloaded_cells.clear();
                changed = true;
            }
        });
        if changed && cfg.valid() {
            self.project.world.partition = cfg;
            self.dirty = true;
        }

        let cfg = &self.project.world.partition;
        let cam_pos = self.displayed_camera().0.eye();
        let mut cells: BTreeMap<[i32; 2], Vec<usize>> = BTreeMap::new();
        for (i, a) in self.project.actors.iter().enumerate() {
            if a.scene.is_none() {
                cells.entry(cfg.cell_of(a.position)).or_default().push(i);
            }
        }
        let cam_cell = cfg.cell_of(cam_pos);
        ui.weak(format!(
            "Active Camera Cell: [{}, {}] · Total Spatial Cells: {}",
            cam_cell[0], cam_cell[1], cells.len()
        ));

        // 2D Spatial Minimap Grid
        let map_size = egui::vec2(ui.available_width().max(260.), 210.);
        let (rect, resp) = ui.allocate_exact_size(map_size, egui::Sense::click());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., C::from_rgb(20, 23, 27));
        let span = 6i32;
        let cell_px = (rect.height() / (span * 2 + 1) as f32).min(rect.width() / (span * 2 + 1) as f32);
        let grid_origin = rect.center();

        let mut clicked_cell = None;
        for gx in (cam_cell[0] - span)..=(cam_cell[0] + span) {
            for gz in (cam_cell[1] - span)..=(cam_cell[1] + span) {
                let cell = [gx, gz];
                let dx = (gx - cam_cell[0]) as f32;
                let dz = (gz - cam_cell[1]) as f32;
                let cell_rect = Rect::from_center_size(
                    grid_origin + egui::vec2(dx * cell_px, dz * cell_px),
                    egui::vec2(cell_px - 2., cell_px - 2.),
                );
                let count = cells.get(&cell).map_or(0, Vec::len);
                let center_world = Vec3::new(
                    (gx as f32 + 0.5) * cfg.cell_size,
                    0.,
                    (gz as f32 + 0.5) * cfg.cell_size,
                );
                let loaded = cfg.cell_loaded(center_world, cam_pos);
                let pinned = cfg.pinned_cells.contains(&cell);
                let unloaded = cfg.unloaded_cells.contains(&cell);
                let fill = if unloaded {
                    C::from_rgb(78, 34, 34)
                } else if pinned {
                    C::from_rgb(35, 92, 168)
                } else if loaded && count > 0 {
                    C::from_rgb(44, 118, 66)
                } else if count > 0 {
                    C::from_gray(55)
                } else {
                    C::from_gray(28)
                };
                p.rect_filled(cell_rect, 2., fill);
                if count > 0 {
                    p.text(
                        cell_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        count.to_string(),
                        egui::FontId::monospace(10.),
                        C::WHITE,
                    );
                }
                if resp.clicked() && resp.interact_pointer_pos().is_some_and(|pos| cell_rect.contains(pos)) {
                    clicked_cell = Some(cell);
                }
            }
        }
        let radius_px = (cfg.loading_range / cfg.cell_size.max(8.)) * cell_px;
        p.circle_stroke(grid_origin, radius_px, Stroke::new(1_f32, C::from_rgb(90, 175, 255)));

        if let Some(cell) = clicked_cell {
            if self.project.world.partition.pinned_cells.contains(&cell) {
                self.project.world.partition.pinned_cells.remove(&cell);
                self.project.world.partition.unloaded_cells.insert(cell);
            } else if self.project.world.partition.unloaded_cells.contains(&cell) {
                self.project.world.partition.unloaded_cells.remove(&cell);
            } else {
                self.project.world.partition.pinned_cells.insert(cell);
            }
            self.dirty = true;
        }

        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut toggle_pin = None;
            let mut toggle_unload = None;
            let mut focus_cell = None;
            for (cell, actors) in &cells {
                let pinned = self.project.world.partition.pinned_cells.contains(cell);
                let unloaded = self.project.world.partition.unloaded_cells.contains(cell);
                let center_world = Vec3::new(
                    (cell[0] as f32 + 0.5) * self.project.world.partition.cell_size,
                    0.,
                    (cell[1] as f32 + 0.5) * self.project.world.partition.cell_size,
                );
                let loaded = self.project.world.partition.cell_loaded(center_world, cam_pos);
                ui.horizontal(|ui| {
                    ui.monospace(format!("[{:3},{:3}]", cell[0], cell[1]));
                    ui.label(format!("{} actor(s)", actors.len()));
                    ui.weak(if unloaded {
                        "Unloaded"
                    } else if pinned {
                        "Pinned"
                    } else if loaded {
                        "Loaded"
                    } else {
                        "Streamed Out"
                    });
                    if ui.small_button(if pinned { "Unpin" } else { "Pin" }).clicked() {
                        toggle_pin = Some(*cell);
                    }
                    if ui.small_button(if unloaded { "Load" } else { "Unload" }).clicked() {
                        toggle_unload = Some(*cell);
                    }
                    if ui.small_button("Frame").clicked() {
                        focus_cell = Some(center_world);
                    }
                });
            }
            if let Some(c) = toggle_pin {
                if !self.project.world.partition.pinned_cells.remove(&c) {
                    self.project.world.partition.unloaded_cells.remove(&c);
                    self.project.world.partition.pinned_cells.insert(c);
                }
                self.dirty = true;
            }
            if let Some(c) = toggle_unload {
                if !self.project.world.partition.unloaded_cells.remove(&c) {
                    self.project.world.partition.pinned_cells.remove(&c);
                    self.project.world.partition.unloaded_cells.insert(c);
                }
                self.dirty = true;
            }
            if let Some(target) = focus_cell {
                self.camera.frame(target, self.project.world.partition.cell_size * 0.6);
            }
        });
    }

    // -------------------------------------------------------------------------
    // Level Instances & Prefabs (#74, #76)
    // -------------------------------------------------------------------------
    pub(super) fn pack_selection_as_level_instance(&mut self, level_name: &str) -> Result<u32> {
        let sel = selected_actor_set(self);
        ensure!(!sel.is_empty(), "Select at least one actor to pack");
        let level = Level::named(level_name)?;
        ensure!(
            self.project.level_name().to_lowercase() != level.label().to_lowercase(),
            "Choose a level name different from the current open level"
        );
        self.project.write_new_level(&level, false)?;
        let before = self.history_snapshot();
        let inst_id = self.project.world.alloc_id();
        let origin = sel
            .iter()
            .filter_map(|&i| self.project.actors.get(i).map(|a| a.position))
            .fold(Vec3::ZERO, |acc, p| acc + p)
            / sel.len() as f32;
        for i in sel {
            self.project.actors[i].world.level_instance_id = Some(inst_id);
        }
        self.project.world.level_instances.push(LevelInstanceEntry {
            id: inst_id,
            level_name: level.label().to_owned(),
            packed: true,
            origin,
            rotation: Vec3::ZERO,
        });
        self.dirty = true;
        self.record_edit("Pack Level Instance", before);
        Ok(inst_id)
    }

    pub(super) fn insert_level_as_instance(&mut self, level_name: &str) -> Result<usize> {
        let level = Level::named(level_name)?;
        let src = self.project.open_level(&level, false)?;
        let before = self.history_snapshot();
        let inst_id = self.project.world.alloc_id();
        let base_pos = self.camera.target;
        let mut count = 0usize;
        for src_actor in &src.actors {
            let src_asset = &src.assets[src_actor.asset];
            let local_asset = self.project.assets.iter().position(|a| {
                a.file == src_asset.file && a.builtin == src_asset.builtin
            });
            let Some(asset_idx) = local_asset else {
                continue;
            };
            let new_idx = if let Some(scene) = src_actor.scene {
                self.project.place_scene_actor(scene.kind(), src_actor.position + base_pos)?
            } else {
                let idx = self.project.place(asset_idx)?;
                self.project.actors[idx].position = src_actor.position + base_pos;
                idx
            };
            self.project.actors[new_idx].rotation = src_actor.rotation;
            self.project.actors[new_idx].scale = src_actor.scale;
            self.project.actors[new_idx].material_tint = src_actor.material_tint;
            self.project.actors[new_idx].world.level_instance_id = Some(inst_id);
            count += 1;
        }
        if count > 0 {
            self.project.world.level_instances.push(LevelInstanceEntry {
                id: inst_id,
                level_name: level.label().to_owned(),
                packed: false,
                origin: base_pos,
                rotation: Vec3::ZERO,
            });
            self.dirty = true;
            self.record_edit("Insert Level Instance", before);
        }
        Ok(count)
    }

    pub(super) fn create_prefab_from_selection(&mut self, name: &str) -> Result<()> {
        let trimmed = name.trim();
        ensure!(!trimmed.is_empty(), "Enter a Prefab name");
        let sel = selected_actor_set(self);
        ensure!(!sel.is_empty(), "Select one or more actors for the Prefab");
        let origin = self.project.actors[*sel.iter().next().unwrap()].position;
        let members: Vec<PrefabMember> = sel
            .iter()
            .map(|&i| {
                let a = &self.project.actors[i];
                let asset = &self.project.assets[a.asset];
                PrefabMember {
                    name: a.name.clone(),
                    asset_file: asset.file.clone(),
                    builtin_file: asset.builtin.map(|_| asset.file.clone()),
                    offset: a.position - origin,
                    rotation: a.rotation,
                    scale: a.scale,
                    material_tint: a.material_tint,
                    scene: a.scene,
                }
            })
            .collect();
        let pid = self.project.world.alloc_id();
        for &i in &sel {
            self.project.actors[i].world.prefab_name = Some(trimmed.to_owned());
            self.project.actors[i].world.prefab_instance_id = Some(pid);
        }
        self.project.world.prefabs.insert(
            trimmed.to_owned(),
            PrefabDef {
                name: trimmed.to_owned(),
                members,
            },
        );
        self.dirty = true;
        Ok(())
    }

    pub(super) fn spawn_prefab_instance(&mut self, name: &str, origin: Vec3) -> Result<usize> {
        let Some(def) = self.project.world.prefabs.get(name).cloned() else {
            anyhow::bail!("Prefab '{name}' not found");
        };
        let before = self.history_snapshot();
        let pid = self.project.world.alloc_id();
        let mut spawned = 0usize;
        for m in &def.members {
            let asset_idx = self.project.assets.iter().position(|a| a.file == m.asset_file);
            let idx = if let Some(scene) = m.scene {
                let i = self.project.place_scene_actor(scene.kind(), origin + m.offset)?;
                self.project.actors[i].scene = Some(scene);
                i
            } else if let Some(ai) = asset_idx {
                self.project.place(ai)?
            } else {
                continue;
            };
            self.project.actors[idx].name = m.name.clone();
            self.project.actors[idx].position = origin + m.offset;
            self.project.actors[idx].rotation = m.rotation;
            self.project.actors[idx].scale = m.scale;
            self.project.actors[idx].material_tint = m.material_tint;
            self.project.actors[idx].world.prefab_name = Some(name.to_owned());
            self.project.actors[idx].world.prefab_instance_id = Some(pid);
            spawned += 1;
        }
        if spawned > 0 {
            self.dirty = true;
            self.record_edit("Spawn Prefab Instance", before);
        }
        Ok(spawned)
    }

    fn draw_instances_prefabs_tab(&mut self, ui: &mut egui::Ui) {
        let sel = selected_actor_set(self);
        ui.strong("Level Instances & Packed Level Actors (#74)");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.large_worlds.instance_level_name)
                    .hint_text("Level name (e.g. Suburb Block)")
                    .desired_width(210.),
            );
            if ui
                .add_enabled(!sel.is_empty(), egui::Button::new("Pack Selection as Level Instance"))
                .clicked()
            {
                let name = self.large_worlds.instance_level_name.clone();
                match self.pack_selection_as_level_instance(&name) {
                    Ok(id) => self.status = (true, format!("Packed Level Instance #{id} ({name})")),
                    Err(e) => self.status = (false, format!("{e:#}")),
                }
            }
            if ui.button("Insert Named Level Instance").clicked() {
                let name = self.large_worlds.instance_level_name.clone();
                match self.insert_level_as_instance(&name) {
                    Ok(n) => self.status = (true, format!("Inserted {n} actors from level {name}")),
                    Err(e) => self.status = (false, format!("{e:#}")),
                }
            }
        });
        let mut break_id = None;
        for inst in &self.project.world.level_instances {
            let count = self
                .project
                .actors
                .iter()
                .filter(|a| a.world.level_instance_id == Some(inst.id))
                .count();
            ui.horizontal(|ui| {
                ui.label(format!(
                    "• #{} {} ({}, {} actor(s))",
                    inst.id,
                    inst.level_name,
                    if inst.packed { "Packed" } else { "Linked" },
                    count
                ));
                if ui.small_button("Break / Unpack").clicked() {
                    break_id = Some(inst.id);
                }
            });
        }
        if let Some(id) = break_id {
            let before = self.history_snapshot();
            self.project.world.level_instances.retain(|e| e.id != id);
            for actor in &mut self.project.actors {
                if actor.world.level_instance_id == Some(id) {
                    actor.world.level_instance_id = None;
                }
            }
            self.dirty = true;
            self.record_edit("Break Level Instance", before);
        }

        ui.separator();
        ui.strong("Actor Prefabs & Override Propagation (#76)");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.large_worlds.prefab_name_draft)
                    .hint_text("Prefab name (e.g. StreetLamp)")
                    .desired_width(210.),
            );
            if ui
                .add_enabled(!sel.is_empty(), egui::Button::new("Create Prefab from Selection"))
                .clicked()
            {
                let name = self.large_worlds.prefab_name_draft.clone();
                match self.create_prefab_from_selection(&name) {
                    Ok(()) => self.status = (true, format!("Saved Prefab '{name}'")),
                    Err(e) => self.status = (false, format!("{e:#}")),
                }
            }
        });
        let prefab_names: Vec<String> = self.project.world.prefabs.keys().cloned().collect();
        for name in prefab_names {
            let member_count = self.project.world.prefabs[&name].members.len();
            ui.horizontal(|ui| {
                ui.strong(&name);
                ui.weak(format!("{member_count} member(s)"));
                if ui.small_button("Spawn at View Target").clicked() {
                    let target = self.camera.target;
                    match self.spawn_prefab_instance(&name, target) {
                        Ok(n) => self.status = (true, format!("Spawned {n} actors for {name}")),
                        Err(e) => self.status = (false, format!("{e:#}")),
                    }
                }
                if ui
                    .add_enabled(!sel.is_empty(), egui::Button::new("Propagate Selection"))
                    .clicked()
                {
                    if let Err(e) = self.create_prefab_from_selection(&name) {
                        self.status = (false, format!("{e:#}"));
                    } else {
                        self.status = (true, format!("Propagated selection overrides to Prefab '{name}'"));
                    }
                }
            });
        }
    }

    // -------------------------------------------------------------------------
    // OFPA & Git Source Control (#75)
    // -------------------------------------------------------------------------
    pub(super) fn set_ofpa_enabled(&mut self, enabled: bool) -> Result<usize> {
        let previous_world = self.project.world.clone();
        let previous_uids: Vec<_> = self.project.actors.iter().map(|actor| actor.world.uid).collect();
        self.project.world.ofpa_enabled = enabled;
        if enabled {
            for actor in &mut self.project.actors {
                if actor.world.uid.is_none() {
                    actor.world.uid = Some(self.project.world.alloc_uid());
                }
            }
        }
        if let Err(error) = self.project.save() {
            self.project.world = previous_world;
            for (actor, uid) in self.project.actors.iter_mut().zip(previous_uids) {
                actor.world.uid = uid;
            }
            return Err(error);
        }
        let count = if enabled {
            self.project.actors.len()
        } else {
            0
        };
        self.dirty = false;
        self.status = (
            true,
            if enabled {
                format!("OFPA enabled: saved {count} external actor file(s)")
            } else {
                "OFPA disabled: actors packed into main level manifest".into()
            },
        );
        Ok(count)
    }

    fn refresh_git_status(&mut self) {
        self.large_worlds.git_last_checked_root = Some(self.project.root.clone());
        let out = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(&self.project.root)
            .output();
        self.large_worlds.git_status_lines = match out {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.to_owned())
                .collect(),
            Ok(o) => vec![format!(
                "Not a Git repository ({})",
                String::from_utf8_lossy(&o.stderr).trim()
            )],
            Err(e) => vec![format!("Git unavailable: {e}")],
        };
        let diff = Command::new("git")
            .args(["diff", "--stat"])
            .current_dir(&self.project.root)
            .output();
        self.large_worlds.git_diff_summary = match diff {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
            _ => String::new(),
        };
    }

    fn draw_ofpa_git_tab(&mut self, ui: &mut egui::Ui) {
        if self.large_worlds.git_last_checked_root.as_ref() != Some(&self.project.root) {
            self.refresh_git_status();
        }
        let mut ofpa = self.project.world.ofpa_enabled;
        if ui
            .checkbox(
                &mut ofpa,
                "Use One File Per Actor (OFPA) — Content/__ExternalActors__",
            )
            .changed()
        {
            if let Err(e) = self.set_ofpa_enabled(ofpa) {
                self.status = (false, format!("OFPA switch failed: {e:#}"));
            }
            self.refresh_git_status();
        }
        let ext_dir = external_actors_dir(&self.project.root, &self.project.level);
        ui.weak(format!("External Actors folder: {}", ext_dir.display()));
        ui.separator();

        ui.horizontal_wrapped(|ui| {
            ui.strong("Git Source Control");
            if ui.small_button("Refresh Status").clicked() {
                self.refresh_git_status();
            }
            if !self.project.root.join(".git").exists() && ui.small_button("Initialize Git Repo").clicked() {
                let res = Command::new("git")
                    .args(["init"])
                    .current_dir(&self.project.root)
                    .output();
                match res {
                    Ok(o) if o.status.success() => {
                        self.status = (true, "Initialized Git repository in project folder".into());
                        self.refresh_git_status();
                    }
                    Ok(o) => self.status = (false, String::from_utf8_lossy(&o.stderr).into_owned()),
                    Err(e) => self.status = (false, format!("{e}")),
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.large_worlds.git_commit_msg)
                    .hint_text("Commit message...")
                    .desired_width(260.),
            );
            let msg_ok = !self.large_worlds.git_commit_msg.trim().is_empty();
            if ui
                .add_enabled(msg_ok && self.project.root.join(".git").exists(), egui::Button::new("Stage All & Commit"))
                .clicked()
            {
                let add = Command::new("git")
                    .args(["add", "-A"])
                    .current_dir(&self.project.root)
                    .status();
                if add.is_ok_and(|s| s.success()) {
                    let msg = self.large_worlds.git_commit_msg.trim().to_owned();
                    let commit = Command::new("git")
                        .args(["commit", "-m", &msg])
                        .current_dir(&self.project.root)
                        .output();
                    match commit {
                        Ok(o) if o.status.success() => {
                            self.large_worlds.git_commit_msg.clear();
                            self.status = (true, "Committed changes to Git".into());
                            self.refresh_git_status();
                        }
                        Ok(o) => self.status = (false, String::from_utf8_lossy(&o.stderr).into_owned()),
                        Err(e) => self.status = (false, format!("{e}")),
                    }
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.large_worlds.git_status_lines.is_empty() {
                ui.weak("Working tree clean (no modified actors, assets, or levels).");
            } else {
                for line in &self.large_worlds.git_status_lines {
                    ui.monospace(line);
                }
            }
            if !self.large_worlds.git_diff_summary.trim().is_empty() {
                ui.add_space(6.);
                ui.strong("Diff Summary");
                ui.monospace(&self.large_worlds.git_diff_summary);
            }
        });
    }

    // =========================================================================
    // Variant Manager (Window > Variant Manager)
    // =========================================================================
    pub(super) fn variant_manager_window(&mut self, ctx: &egui::Context) {
        if !self.large_worlds.variant_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Variant Manager")
            .open(&mut open)
            .resizable(true)
            .default_size([560., 400.])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.large_worlds.variant_set_draft)
                            .hint_text("New Variant Set (e.g. LightingMood)")
                            .desired_width(200.),
                    );
                    if ui.button("Add Variant Set").clicked() {
                        let name = self.large_worlds.variant_set_draft.trim().to_owned();
                        if !name.is_empty()
                            && !self.project.world.variant_sets.iter().any(|s| s.name == name)
                        {
                            self.project.world.variant_sets.push(VariantSet {
                                name,
                                active: None,
                                options: Vec::new(),
                            });
                            self.large_worlds.selected_variant_set =
                                self.project.world.variant_sets.len() - 1;
                            self.large_worlds.variant_set_draft.clear();
                            self.dirty = true;
                        }
                    }
                });
                ui.separator();
                if self.project.world.variant_sets.is_empty() {
                    ui.weak("Create a Variant Set to capture & switch visibility, transforms, tints, and light presets.");
                    return;
                }
                let set_idx = self
                    .large_worlds
                    .selected_variant_set
                    .min(self.project.world.variant_sets.len() - 1);
                ui.horizontal_wrapped(|ui| {
                    for (idx, set) in self.project.world.variant_sets.iter().enumerate() {
                        if ui.selectable_label(idx == set_idx, &set.name).clicked() {
                            self.large_worlds.selected_variant_set = idx;
                        }
                    }
                });
                ui.separator();
                let sel = selected_actor_set(self);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.large_worlds.variant_opt_draft)
                            .hint_text("Variant Name (e.g. Dusk)")
                            .desired_width(180.),
                    );
                    if ui
                        .add_enabled(!sel.is_empty(), egui::Button::new("Capture Selected State"))
                        .clicked()
                    {
                        let name = self.large_worlds.variant_opt_draft.trim().to_owned();
                        if !name.is_empty() {
                            let captures = sel
                                .iter()
                                .map(|&i| {
                                    let a = &self.project.actors[i];
                                    let (light_intensity, light_color) = match a.scene {
                                        Some(
                                            SceneActor::DirectionalLight(l)
                                            | SceneActor::PointLight(l)
                                            | SceneActor::SpotLight(l)
                                            | SceneActor::RectLight(l)
                                            | SceneActor::SkyLight(l),
                                        ) => (Some(l.intensity), Some(l.color)),
                                        _ => (None, None),
                                    };
                                    VariantActorCapture {
                                        actor_index: i,
                                        visible: a.visible,
                                        position: a.position,
                                        rotation: a.rotation,
                                        scale: a.scale,
                                        material_tint: a.material_tint,
                                        light_intensity,
                                        light_color,
                                    }
                                })
                                .collect();
                            let set = &mut self.project.world.variant_sets[set_idx];
                            set.options.retain(|o| o.name != name);
                            set.options.push(VariantOption {
                                name: name.clone(),
                                captures,
                            });
                            set.active = Some(name);
                            self.large_worlds.variant_opt_draft.clear();
                            self.dirty = true;
                        }
                    }
                });
                ui.separator();
                let mut activate: Option<usize> = None;
                let mut remove_opt: Option<usize> = None;
                let active_name = self.project.world.variant_sets[set_idx].active.clone();
                for (oi, opt) in self.project.world.variant_sets[set_idx].options.iter().enumerate() {
                    let is_active = active_name.as_ref() == Some(&opt.name);
                    ui.horizontal(|ui| {
                        ui.strong(&opt.name);
                        ui.weak(format!("({} actor(s))", opt.captures.len()));
                        if ui
                            .add(egui::Button::new(if is_active { "Active" } else { "Activate" }).fill(
                                if is_active { BLUE } else { TOOL },
                            ))
                            .clicked()
                        {
                            activate = Some(oi);
                        }
                        if ui.small_button("Delete").clicked() {
                            remove_opt = Some(oi);
                        }
                    });
                }
                if let Some(oi) = activate {
                    self.activate_variant(set_idx, oi);
                }
                if let Some(oi) = remove_opt {
                    self.project.world.variant_sets[set_idx].options.remove(oi);
                    self.dirty = true;
                }
            });
        self.large_worlds.variant_open = open;
    }

    pub(super) fn activate_variant(&mut self, set_idx: usize, option_idx: usize) {
        let Some(opt) = self
            .project
            .world
            .variant_sets
            .get(set_idx)
            .and_then(|s| s.options.get(option_idx))
            .cloned()
        else {
            return;
        };
        let before = self.history_snapshot();
        for cap in &opt.captures {
            let Some(actor) = self.project.actors.get_mut(cap.actor_index) else {
                continue;
            };
            actor.visible = cap.visible;
            actor.position = cap.position;
            actor.rotation = cap.rotation;
            actor.scale = cap.scale;
            actor.material_tint = cap.material_tint;
            if let Some(
                SceneActor::DirectionalLight(l)
                | SceneActor::PointLight(l)
                | SceneActor::SpotLight(l)
                | SceneActor::RectLight(l)
                | SceneActor::SkyLight(l),
            ) = &mut actor.scene
            {
                if let Some(v) = cap.light_intensity {
                    l.intensity = v;
                }
                if let Some(c) = cap.light_color {
                    l.color = c;
                }
            }
        }
        self.project.world.variant_sets[set_idx].active = Some(opt.name.clone());
        self.dirty = true;
        self.record_edit("Switch Variant", before);
        self.status = (true, format!("Activated variant '{}'", opt.name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::SceneActorKind;

    #[test]
    fn world_partition_ofpa_and_layers_round_trip_cleanly() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Large World")?;
        let p_a = project.place_scene_actor(SceneActorKind::PointLight, Vec3::ZERO)?;
        let p_b = project.place_scene_actor(SceneActorKind::Empty, Vec3::new(300., 0., 0.))?;

        let lid = project.world.alloc_id();
        project.world.layers.push(SceneLayer {
            id: lid,
            name: "Gameplay".into(),
            color: [120, 200, 80],
            visible: false,
            loaded: true,
        });
        project.actors[p_a].world.layer_ids.push(lid);
        assert!(!project.world.layers_allow(&project.actors[p_a].world.layer_ids));
        assert!(project.world.layers_allow(&project.actors[p_b].world.layer_ids));

        project.world.partition.enabled = true;
        project.world.partition.cell_size = 64.;
        project.world.partition.loading_range = 100.;
        assert!(project.world.partition.cell_loaded(Vec3::ZERO, Vec3::ZERO));
        assert!(!project.world.partition.cell_loaded(Vec3::new(300., 0., 0.), Vec3::ZERO));

        // Enable OFPA and verify external .actor.json files persist & reload accurately.
        project.world.ofpa_enabled = true;
        project.save()?;
        let ext = external_actors_dir(&project.root, &Level::Main);
        let generations: Vec<_> = std::fs::read_dir(&ext)?.collect::<std::io::Result<_>>()?;
        assert_eq!(generations.len(), 1);
        let count = std::fs::read_dir(generations[0].path())?
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".actor.json"))
            .count();
        assert_eq!(count, 2);

        let reopened = Project::open_existing(&project.root)?;
        assert_eq!(reopened.actors.len(), 2);
        assert_eq!(reopened.world.layers.len(), 1);
        assert!(reopened.world.partition.enabled);
        assert_eq!(reopened.actors[p_a].world.layer_ids, vec![lid]);
        Ok(())
    }
}
