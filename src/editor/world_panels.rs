//! Phase 2 Level & Engine Inspection Panels:
//! Light Mixer, Hierarchical LOD Outliner, Console Variables, and Device Output Log.

use super::*;
use crate::project::{Actor, LightSettings, SceneActor, SceneActorKind};
use crate::viewport::ViewMode;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct LightMixerUi {
    pub(super) open: bool,
    solo: Option<usize>,
    saved_visibility: BTreeMap<usize, bool>,
}

#[derive(Default)]
pub(super) struct HlodOutlinerUi {
    pub(super) open: bool,
    target_ratio: f32,
    last_build_summary: Option<String>,
}

#[derive(Default)]
pub(super) struct ConsoleVarsUi {
    pub(super) open: bool,
    pub(super) time_scale: f32,
    pub(super) max_fps: u32,
    filter: String,
    command: String,
    history: Vec<(bool, String)>,
}

#[derive(Default)]
pub(super) struct DeviceLogUi {
    pub(super) open: bool,
    ffmpeg_status: Option<String>,
}

fn light_settings_mut(actor: &mut Actor) -> Option<&mut LightSettings> {
    match &mut actor.scene {
        Some(
            SceneActor::DirectionalLight(l)
            | SceneActor::PointLight(l)
            | SceneActor::SpotLight(l)
            | SceneActor::RectLight(l)
            | SceneActor::SkyLight(l),
        ) => Some(l),
        _ => None,
    }
}

fn is_light_actor(actor: &Actor) -> bool {
    matches!(
        actor.scene,
        Some(
            SceneActor::DirectionalLight(_)
                | SceneActor::PointLight(_)
                | SceneActor::SpotLight(_)
                | SceneActor::RectLight(_)
                | SceneActor::SkyLight(_)
        )
    )
}

fn mixer_shadow_control(ui: &mut egui::Ui, kind: SceneActorKind, value: &mut Option<bool>) -> bool {
    if !matches!(kind, SceneActorKind::DirectionalLight | SceneActorKind::SpotLight) {
        ui.weak("N/A").on_hover_text("Live shadow maps support directional and spot lights only.");
        return false;
    }
    let before = *value;
    ui.horizontal(|ui| {
        for (mode, label) in [(None, "Auto"), (Some(true), "On"), (Some(false), "Off")] {
            let response = ui.selectable_value(value, mode, label);
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("mixer-shadow", kind.label(), label)), response.rect));
            response.on_hover_text(
                "Auto follows the atmosphere sun. On requests a live map; Off opts out. One directional and one spot map are available. The sun has priority, then scene order. Baked shadows are separate.",
            );
        }
    });
    before != *value
}

impl Editor {
    pub(super) fn draw_phase2_world_panels(&mut self, ctx: &egui::Context) {
        self.light_mixer_window(ctx);
        self.hlod_outliner_window(ctx);
        self.console_variables_window(ctx);
        self.device_log_window(ctx);
    }

    // ------------------------------------------------------------------
    // Light Mixer
    // ------------------------------------------------------------------
    pub(super) fn light_mixer_window(&mut self, ctx: &egui::Context) {
        if !self.light_mixer.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Light Mixer")
            .open(&mut open)
            .resizable(true)
            .default_size([960., 380.])
            .min_width(480.)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
                    ui.weak("Quick Add:");
                    for (kind, label) in [
                        (SceneActorKind::DirectionalLight, "+ Directional"),
                        (SceneActorKind::PointLight, "+ Point"),
                        (SceneActorKind::SpotLight, "+ Spot"),
                        (SceneActorKind::RectLight, "+ Rect"),
                        (SceneActorKind::SkyLight, "+ Sky Light"),
                    ] {
                        if ui.small_button(label).clicked() {
                            let before = self.history_snapshot();
                            let pos = self.camera.target + Vec3::Y * 2.5;
                            match self.project.place_scene_actor(kind, pos) {
                                Ok(idx) => {
                                    self.dirty = true;
                                    self.select_actor(idx);
                                    self.record_edit("Add Light in Light Mixer", before);
                                }
                                Err(e) => self.status = (false, format!("{e:#}")),
                            }
                        }
                    }
                    if self.light_mixer.solo.is_some() {
                        ui.separator();
                        if ui.small_button("Clear Solo").clicked() {
                            self.toggle_light_solo(None);
                        }
                    }
                });
                ui.separator();

                let light_indices: Vec<usize> = self
                    .project
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| is_light_actor(a))
                    .map(|(i, _)| i)
                    .collect();
                if light_indices.is_empty() {
                    ui.weak("No light actors in the current level.");
                    return;
                }

                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("light-mixer-grid")
                        .striped(true)
                        .spacing([10., 5.])
                        .show(ui, |ui| {
                            for h in [
                                "Vis",
                                "Solo",
                                "Light",
                                "Type",
                                "Live Shadows",
                                "Intensity",
                                "Color",
                                "Temp (K)",
                                "Range / Shape",
                            ] {
                                ui.strong(h);
                            }
                            ui.end_row();

                            for i in light_indices {
                                let orig = self.project.actors[i].clone();
                                let mut cand = orig.clone();
                                let kind = cand.scene.expect("light").kind();
                                let mut edited = false;

                                if ui.checkbox(&mut cand.visible, "").changed() {
                                    edited = true;
                                }
                                let soloed = self.light_mixer.solo == Some(i);
                                if ui.selectable_label(soloed, "S").on_hover_text("Solo this light").clicked() {
                                    self.toggle_light_solo(if soloed { None } else { Some(i) });
                                }
                                if ui
                                    .selectable_label(self.selected_actor == Some(i), truncate(&cand.name, 18))
                                    .clicked()
                                {
                                    self.select_actor(i);
                                    self.reveal_outliner = Some(i);
                                }
                                ui.label(RichText::new(kind.label()).color(DIM));

                                if let Some(l) = light_settings_mut(&mut cand) {
                                    edited |= mixer_shadow_control(ui, kind, &mut l.live_shadows);
                                    edited |= ui
                                        .add_sized(
                                            [64., 20.],
                                            egui::DragValue::new(&mut l.intensity)
                                                .range(0. ..=1000.)
                                                .speed(0.05),
                                        )
                                        .changed();
                                    edited |= ui.color_edit_button_rgb(&mut l.color).changed();
                                    ui.horizontal(|ui| {
                                        if kind == SceneActorKind::SkyLight {
                                            ui.weak("N/A").on_hover_text("Sky lights use the light color directly.");
                                            return;
                                        }
                                        let mut has_temp = l.temperature_kelvin.is_some();
                                        if ui.checkbox(&mut has_temp, "").changed() {
                                            l.temperature_kelvin = has_temp.then_some(6500.);
                                            edited = true;
                                        }
                                        if let Some(k) = &mut l.temperature_kelvin {
                                            edited |= ui
                                                .add_sized(
                                                    [58., 20.],
                                                    egui::DragValue::new(k)
                                                        .range(1500. ..=20_000.)
                                                        .speed(25.),
                                                )
                                                .changed();
                                        }
                                    });
                                    ui.horizontal(|ui| match kind {
                                        SceneActorKind::PointLight | SceneActorKind::SpotLight => {
                                            edited |= ui
                                                .add_sized(
                                                    [56., 20.],
                                                    egui::DragValue::new(&mut l.range)
                                                        .prefix("R ")
                                                        .range(0.05..=10_000.)
                                                        .speed(0.25),
                                                )
                                                .changed();
                                            if kind == SceneActorKind::SpotLight {
                                                if ui
                                                    .add_sized(
                                                        [52., 20.],
                                                        egui::DragValue::new(&mut l.cone_deg)
                                                            .prefix("∠ ")
                                                            .range(1. ..=89.)
                                                            .speed(0.5),
                                                    )
                                                    .changed()
                                                {
                                                    l.clamp_spot_inner_cone();
                                                    edited = true;
                                                }
                                            }
                                            edited |= ui
                                                .checkbox(&mut l.inverse_square_falloff, "1/d²")
                                                .changed();
                                        }
                                        SceneActorKind::RectLight => {
                                            edited |= ui
                                                .add_sized(
                                                    [56., 20.],
                                                    egui::DragValue::new(&mut l.range)
                                                        .prefix("R ")
                                                        .range(0.05..=10_000.)
                                                        .speed(0.25),
                                                )
                                                .on_hover_text("Attenuation radius (m)")
                                                .changed();
                                            edited |= ui
                                                .add_sized(
                                                    [50., 20.],
                                                    egui::DragValue::new(&mut l.width)
                                                        .prefix("W ")
                                                        .range(0.01..=10_000.)
                                                        .speed(0.1),
                                                )
                                                .changed();
                                            edited |= ui
                                                .add_sized(
                                                    [50., 20.],
                                                    egui::DragValue::new(&mut l.height)
                                                        .prefix("H ")
                                                        .range(0.01..=10_000.)
                                                        .speed(0.1),
                                                )
                                                .changed();
                                        }
                                        SceneActorKind::DirectionalLight => {
                                            edited |= ui
                                                .checkbox(&mut l.atmosphere_sun, "Atm Sun")
                                                .changed();
                                        }
                                        _ => {
                                            ui.weak("—");
                                        }
                                    });
                                }
                                ui.end_row();

                                if edited && cand.scene.is_none_or(SceneActor::valid) {
                                    let before = self.history_snapshot();
                                    self.project.actors[i] = cand;
                                    self.dirty = true;
                                    self.record_edit("Edit Light Mixer", before);
                                }
                            }
                        });
                });
            });
        self.light_mixer.open = open;
    }

    fn toggle_light_solo(&mut self, solo_target: Option<usize>) {
        let before = self.history_snapshot();
        match solo_target {
            Some(target) => {
                if self.light_mixer.solo.is_none() {
                    self.light_mixer.saved_visibility.clear();
                    for (i, actor) in self.project.actors.iter().enumerate() {
                        if is_light_actor(actor) {
                            self.light_mixer.saved_visibility.insert(i, actor.visible);
                        }
                    }
                }
                for (i, actor) in self.project.actors.iter_mut().enumerate() {
                    if is_light_actor(actor) {
                        actor.visible = i == target;
                    }
                }
                self.light_mixer.solo = Some(target);
            }
            None => {
                for (i, was_visible) in std::mem::take(&mut self.light_mixer.saved_visibility) {
                    if let Some(actor) = self.project.actors.get_mut(i).filter(|a| is_light_actor(a)) {
                        actor.visible = was_visible;
                    }
                }
                self.light_mixer.solo = None;
            }
        }
        self.dirty = true;
        self.record_edit("Toggle Light Solo", before);
    }

    // ------------------------------------------------------------------
    // Hierarchical LOD Outliner
    // ------------------------------------------------------------------
    pub(super) fn hlod_outliner_window(&mut self, ctx: &egui::Context) {
        if !self.hlod_outliner.open {
            return;
        }
        if self.hlod_outliner.target_ratio == 0. {
            self.hlod_outliner.target_ratio = 0.25;
        }
        let mut open = true;
        egui::Window::new("Hierarchical LOD Outliner")
            .open(&mut open)
            .resizable(true)
            .default_size([560., 400.])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.small("HLOD Target Triangle Ratio:");
                    ui.add(egui::Slider::new(&mut self.hlod_outliner.target_ratio, 0.05..=0.9));
                    if ui.button("Build Cluster Metrics").clicked() {
                        let summary = self.build_hlod_cluster_summary();
                        self.hlod_outliner.last_build_summary = Some(summary.clone());
                        self.status = (true, summary);
                    }
                    let hlod_view = self.gpu.view_mode == ViewMode::ActorColors;
                    if ui.selectable_label(hlod_view, "Actor / Cluster View").clicked() {
                        self.gpu.view_mode = if hlod_view {
                            ViewMode::Lit
                        } else {
                            ViewMode::ActorColors
                        };
                    }
                });
                if let Some(summary) = &self.hlod_outliner.last_build_summary {
                    ui.weak(summary);
                }
                ui.separator();

                let cells = self.hlod_cluster_breakdown();
                if cells.is_empty() {
                    ui.weak("No spatially clustered mesh/landscape blocks in this scene.");
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("hlod-cluster-grid")
                        .striped(true)
                        .spacing([12., 5.])
                        .show(ui, |ui| {
                            for h in ["Cluster Cell", "Actors", "Source Tris", "HLOD Proxy Est.", "Action"] {
                                ui.strong(h);
                            }
                            ui.end_row();
                            for (cell, actors, tris) in cells {
                                let proxy_tris =
                                    ((tris as f32) * self.hlod_outliner.target_ratio).round() as usize;
                                let label = super::workspace::GridCell(cell).label();
                                let selected = self.chrome.hlod_selected == Some(cell);
                                if ui.selectable_label(selected, label).clicked() {
                                    self.chrome.hlod_selected = Some(cell);
                                    let center = super::workspace::GridCell(cell).center();
                                    self.camera.frame(center, 38.);
                                }
                                ui.label(actors.to_string());
                                ui.label(tris.to_string());
                                ui.label(proxy_tris.to_string());
                                if ui.small_button("Select Actors").clicked() {
                                    self.select_hlod_cell_actors(cell);
                                }
                                ui.end_row();
                            }
                        });
                });
            });
        self.hlod_outliner.open = open;
    }

    fn hlod_cluster_breakdown(&self) -> Vec<([i32; 2], usize, usize)> {
        let mut map: BTreeMap<[i32; 2], (usize, usize)> = BTreeMap::new();
        for (cell, count) in self.hlod_cells() {
            let e = map.entry(cell).or_default();
            e.0 += count;
            e.1 += count * 512;
        }
        for actor in &self.project.actors {
            if actor.scene.is_some() {
                continue;
            }
            let asset = &self.project.assets[actor.asset];
            if asset.builtin == Some(crate::project::Builtin::Landscape) {
                continue;
            }
            let cell = super::workspace::GridCell::at(actor.position).0;
            let e = map.entry(cell).or_default();
            e.0 += 1;
            e.1 += asset.mesh.vertices.len() / 3;
        }
        map.into_iter()
            .map(|(cell, (count, tris))| (cell, count, tris))
            .collect()
    }

    fn select_hlod_cell_actors(&mut self, cell: [i32; 2]) {
        let indices: Vec<usize> = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.scene.is_none() && super::workspace::GridCell::at(a.position).0 == cell)
            .map(|(i, _)| i)
            .collect();
        if let Some(&first) = indices.first() {
            self.select_actor(first);
            self.chrome.group_selection.extend(indices);
        }
    }

    fn build_hlod_cluster_summary(&self) -> String {
        let clusters = self.hlod_cluster_breakdown();
        let total_tris: usize = clusters.iter().map(|(_, _, t)| *t).sum();
        let est = ((total_tris as f32) * self.hlod_outliner.target_ratio).round() as usize;
        format!(
            "Analyzed {} HLOD cell(s): {} source tris -> ~{} proxy tris (ratio {:.0}%)",
            clusters.len(),
            total_tris,
            est,
            self.hlod_outliner.target_ratio * 100.
        )
    }

    // ------------------------------------------------------------------
    // Console Variables (CVars)
    // ------------------------------------------------------------------
    pub(super) fn console_variables_window(&mut self, ctx: &egui::Context) {
        if self.console_vars.time_scale == 0. {
            self.console_vars.time_scale = 1.;
            self.console_vars.max_fps = 120;
        }
        if !self.console_vars.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Console Variables")
            .open(&mut open)
            .resizable(true)
            .default_size([560., 400.])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Cmd:");
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.console_vars.command)
                            .hint_text("e.g. r.Wireframe 1, r.ExposureEV 0.5, t.TimeScale 0.5, help")
                            .desired_width((ui.available_width() - 80.).max(140.)),
                    );
                    let enter =
                        edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Execute").clicked() || enter {
                        let cmd = std::mem::take(&mut self.console_vars.command);
                        let res = self.execute_console_var(&cmd);
                        self.console_vars.history.push(res);
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.console_vars.filter)
                            .hint_text("Filter CVars...")
                            .desired_width(220.),
                    );
                    if ui.small_button("Reset Defaults").clicked() {
                        self.reset_console_vars();
                    }
                });
                ui.separator();

                let filter = self.console_vars.filter.trim().to_lowercase();
                egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                    egui::Grid::new("cvars-grid")
                        .striped(true)
                        .spacing([12., 4.])
                        .show(ui, |ui| {
                            for h in ["Variable", "Value", "Description"] {
                                ui.strong(h);
                            }
                            ui.end_row();

                            let show = |name: &str| {
                                filter.is_empty() || name.to_lowercase().contains(&filter)
                            };
                            if show("r.Wireframe") {
                                ui.monospace("r.Wireframe");
                                let mut wf = self.gpu.view_mode == ViewMode::Wireframe;
                                if ui.checkbox(&mut wf, "").changed() {
                                    self.gpu.view_mode = if wf { ViewMode::Wireframe } else { ViewMode::Lit };
                                }
                                ui.weak("Toggle wireframe rasterization");
                                ui.end_row();
                            }
                            if show("r.Unlit") {
                                ui.monospace("r.Unlit");
                                ui.checkbox(&mut self.gpu.unlit, "");
                                ui.weak("Bypass lighting calculations");
                                ui.end_row();
                            }
                            if show("r.ShowGrid") {
                                ui.monospace("r.ShowGrid");
                                let mut grid = self.settings.show_grid.unwrap_or(true);
                                if ui.checkbox(&mut grid, "").changed() {
                                    self.settings.show_grid = Some(grid);
                                    self.persist_layout_settings();
                                }
                                ui.weak("Draw editor floor reference grid");
                                ui.end_row();
                            }
                            if show("r.ShowIcons") {
                                ui.monospace("r.ShowIcons");
                                ui.checkbox(&mut self.show_actor_icons, "");
                                ui.weak("Draw billboard icons for lights & cameras");
                                ui.end_row();
                            }
                            if show("r.ExposureEV") {
                                ui.monospace("r.ExposureEV");
                                ui.add(egui::DragValue::new(&mut self.gpu.exposure_ev).range(-8. ..=8.).speed(0.05));
                                ui.weak("Manual viewport EV compensation");
                                ui.end_row();
                            }
                            if show("r.Realtime") {
                                ui.monospace("r.Realtime");
                                ui.checkbox(&mut self.gpu.realtime, "");
                                ui.weak("Continuous frame redraws");
                                ui.end_row();
                            }
                            if show("t.TimeScale") {
                                ui.monospace("t.TimeScale");
                                ui.add(egui::DragValue::new(&mut self.console_vars.time_scale).range(0.05..=8.).speed(0.05));
                                ui.weak("Global playback speed multiplier (slomo)");
                                ui.end_row();
                            }
                            if show("a.AutoBlink") {
                                ui.monospace("a.AutoBlink");
                                ui.checkbox(&mut self.paused_blink_enabled, "");
                                ui.weak("Enable live procedural blinking while paused");
                                ui.end_row();
                            }
                        });
                });
                if !self.console_vars.history.is_empty() {
                    ui.separator();
                    ui.small("Console History");
                    for (ok, msg) in self.console_vars.history.iter().rev().take(6) {
                        ui.label(
                            RichText::new(msg)
                                .monospace()
                                .color(if *ok { TEXT } else { ERROR }),
                        );
                    }
                }
            });
        self.console_vars.open = open;
    }

    pub(super) fn execute_console_var(&mut self, raw: &str) -> (bool, String) {
        if self.console_vars.time_scale == 0. {
            self.console_vars.time_scale = 1.;
        }
        let mut parts = raw.split_whitespace();
        let Some(cmd) = parts.next() else {
            return (false, "Enter a console variable command (or type help)".into());
        };
        let arg = parts.next();
        match cmd.to_ascii_lowercase().as_str() {
            "help" => (
                true,
                "CVars: r.Wireframe <0|1>, r.Unlit <0|1>, r.ShowGrid <0|1>, r.ShowIcons <0|1>, r.ExposureEV <f32>, r.Realtime <0|1>, t.TimeScale <f32>, a.AutoBlink <0|1>".into(),
            ),
            "r.wireframe" => {
                if let Some(v) = arg.and_then(|s| s.parse::<u8>().ok()) {
                    self.gpu.view_mode = if v != 0 { ViewMode::Wireframe } else { ViewMode::Lit };
                    (true, format!("r.Wireframe = {}", u8::from(v != 0)))
                } else {
                    (true, format!("r.Wireframe is {}", u8::from(self.gpu.view_mode == ViewMode::Wireframe)))
                }
            }
            "r.unlit" => {
                if let Some(v) = arg.and_then(|s| s.parse::<u8>().ok()) {
                    self.gpu.unlit = v != 0;
                    (true, format!("r.Unlit = {}", u8::from(self.gpu.unlit)))
                } else {
                    (true, format!("r.Unlit is {}", u8::from(self.gpu.unlit)))
                }
            }
            "r.showgrid" => {
                if let Some(v) = arg.and_then(|s| s.parse::<u8>().ok()) {
                    self.settings.show_grid = Some(v != 0);
                    self.persist_layout_settings();
                    (true, format!("r.ShowGrid = {}", u8::from(v != 0)))
                } else {
                    (true, format!("r.ShowGrid is {:?}", self.settings.show_grid))
                }
            }
            "r.showicons" => {
                if let Some(v) = arg.and_then(|s| s.parse::<u8>().ok()) {
                    self.show_actor_icons = v != 0;
                    (true, format!("r.ShowIcons = {}", u8::from(self.show_actor_icons)))
                } else {
                    (true, format!("r.ShowIcons is {}", u8::from(self.show_actor_icons)))
                }
            }
            "r.exposureev" => {
                if let Some(v) = arg.and_then(|s| s.parse::<f32>().ok()).filter(|v| (-8. ..=8.).contains(v)) {
                    self.gpu.exposure_ev = v;
                    (true, format!("r.ExposureEV = {v:.2}"))
                } else {
                    (true, format!("r.ExposureEV is {:.2}", self.gpu.exposure_ev))
                }
            }
            "r.realtime" => {
                if let Some(v) = arg.and_then(|s| s.parse::<u8>().ok()) {
                    self.gpu.realtime = v != 0;
                    (true, format!("r.Realtime = {}", u8::from(self.gpu.realtime)))
                } else {
                    (true, format!("r.Realtime is {}", u8::from(self.gpu.realtime)))
                }
            }
            "t.timescale" | "slomo" => {
                if let Some(v) = arg.and_then(|s| s.parse::<f32>().ok()).filter(|v| (0.05..=8.).contains(v)) {
                    self.console_vars.time_scale = v;
                    (true, format!("t.TimeScale = {v:.2}"))
                } else {
                    (true, format!("t.TimeScale is {:.2}", self.console_vars.time_scale))
                }
            }
            "a.autoblink" => {
                if let Some(v) = arg.and_then(|s| s.parse::<u8>().ok()) {
                    self.paused_blink_enabled = v != 0;
                    (true, format!("a.AutoBlink = {}", u8::from(self.paused_blink_enabled)))
                } else {
                    (true, format!("a.AutoBlink is {}", u8::from(self.paused_blink_enabled)))
                }
            }
            _ => (false, format!("Unknown CVar '{cmd}' (type help)")),
        }
    }

    fn reset_console_vars(&mut self) {
        self.gpu.unlit = false;
        self.gpu.view_mode = ViewMode::Lit;
        self.gpu.exposure_ev = 0.;
        self.gpu.realtime = true;
        self.settings.show_grid = None;
        self.show_actor_icons = true;
        self.console_vars.time_scale = 1.;
        self.paused_blink_enabled = true;
        self.persist_layout_settings();
        self.status = (true, "Reset console variables to engine defaults".into());
    }

    // ------------------------------------------------------------------
    // Device Output Log
    // ------------------------------------------------------------------
    pub(super) fn device_log_window(&mut self, ctx: &egui::Context) {
        if !self.device_log.open {
            return;
        }
        if self.device_log.ffmpeg_status.is_none() {
            let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
            let ok = std::process::Command::new(&ffmpeg)
                .arg("-version")
                .output()
                .ok()
                .and_then(|o| o.status.success().then(|| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .next()
                        .unwrap_or("Available")
                        .to_owned()
                }));
            self.device_log.ffmpeg_status =
                Some(ok.unwrap_or_else(|| "Not found on PATH".to_owned()));
        }
        let info = self.gpu.device_info();
        let tex = self.gpu.texture_memory();
        let total_tris: usize = self
            .project
            .actors
            .iter()
            .filter(|a| a.visible && a.scene.is_none())
            .map(|a| self.project.assets[a.asset].mesh.vertices.len() / 3)
            .sum();

        let mut open = true;
        egui::Window::new("Device Output Log")
            .open(&mut open)
            .resizable(true)
            .default_size([560., 360.])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("GPU & System Capabilities");
                    if ui.small_button("Copy Telemetry").clicked() {
                        let report = format!(
                            "GPU: {} ({}, {})\nBackend: {}\nDriver: {} {}\nMaxTex2D: {}\nMSAA4x: {} | Water: {}\nTexMem: {} bytes | Scene Tris: {} | Actors: {}\nFFmpeg: {}",
                            info.name, info.device_type, info.vendor_id,
                            info.backend, info.driver, info.driver_info,
                            info.max_texture_2d, info.msaa4, info.lakes,
                            tex.live.bytes(), total_tris, self.project.actors.len(),
                            self.device_log.ffmpeg_status.as_deref().unwrap_or("Unknown"),
                        );
                        ctx.copy_text(report);
                        self.status = (true, "Copied device telemetry to clipboard".into());
                    }
                });
                ui.separator();
                egui::Grid::new("device-telemetry-grid")
                    .striped(true)
                    .spacing([16., 5.])
                    .show(ui, |ui| {
                        let mut row = |k: &str, v: String| {
                            ui.strong(k);
                            ui.monospace(v);
                            ui.end_row();
                        };
                        row("Graphics Adapter", info.name);
                        row("Backend API", info.backend);
                        row("Device Type / PCI", format!("{} ({:#x}:{:#x})", info.device_type, info.vendor_id, info.device_id));
                        row("Driver", format!("{} {}", info.driver, info.driver_info));
                        row("Max 2D Texture", format!("{} px", info.max_texture_2d));
                        row("4x MSAA / Water Lake", format!("{} / {}", info.msaa4, info.lakes));
                        row("GPU Texture Memory", format!("{} B (peak {} B)", tex.live.bytes(), tex.peak_bytes));
                        row("Scene Visible Triangles", total_tris.to_string());
                        row("Actors / Assets", format!("{} / {}", self.project.actors.len(), self.project.assets.len()));
                        row("Audio Preview (OS)", std::env::consts::OS.to_owned());
                        row("FFmpeg Encoder", self.device_log.ffmpeg_status.clone().unwrap_or_default());
                    });
            });
        self.device_log.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_cell_clustering_computes_consistent_labels() {
        let c = super::super::workspace::GridCell::at(Vec3::new(70., 0., -10.));
        assert_eq!(c.0, [1, -1]);
        assert!(c.label().contains("OpenWorld_MainGrid_L0_X1_Y-1_Z0"));
    }

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn console_vars_and_hlod_summary_behave_deterministically() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Panel Test")?;
        let terrain = project.create_terrain()?;
        assert!(project.actors[terrain].visible);
        let state = super::super::tests::offscreen_gpu()?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;

        assert!(app.execute_console_var("r.Wireframe 1").0);
        assert_eq!(app.gpu.view_mode, ViewMode::Wireframe);
        assert!(app.execute_console_var("t.TimeScale 0.25").0);
        assert_eq!(app.console_vars.time_scale, 0.25);
        assert!(!app.execute_console_var("r.DoesNotExist 1").0);

        let summary = app.build_hlod_cluster_summary();
        assert!(summary.contains("HLOD cell"));
        assert!(!app.gpu.device_info().backend.is_empty());
        Ok(())
    }
}

#[test]
#[ignore = "requires a native wgpu adapter and clicks Light Mixer controls"]
fn light_mixer_live_shadows_round_trip() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    app.light_mixer.open = true;
    use SceneActorKind::*;
    let spot = app.project.place_scene_actor(SpotLight, Vec3::ZERO)?;
    for kind in [PointLight, RectLight, SkyLight, DirectionalLight] {
        app.project.place_scene_actor(kind, Vec3::ZERO)?;
    }
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400., 720.))),
                events,
                ..Default::default()
            },
            |ctx| app.light_mixer_window(ctx),
        );
    };
    for _ in 0..4 {
        draw(&mut app, vec![]);
    }
    let button = |kind: SceneActorKind, label: &str| {
        ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("mixer-shadow", kind.label(), label))))
    };
    for kind in [PointLight, RectLight, SkyLight] {
        assert!(button(kind, "On").is_none());
    }
    assert!(button(DirectionalLight, "Auto").is_some());
    let mode = |p: &Project| match p.actors[spot].scene {
        Some(SceneActor::SpotLight(l)) => l.live_shadows,
        _ => panic!("expected spotlight"),
    };
    for (label, expected) in [("On", Some(true)), ("Off", Some(false)), ("Auto", None)] {
        let pos = button(SpotLight, label).unwrap().center();
        for pressed in [true, false] {
            draw(&mut app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(mode(&app.project), expected);
    }
    app.run_command(&ctx, commands::Action::Undo);
    assert_eq!(mode(&app.project), Some(false));
    assert!(app.save());
    assert_eq!(mode(&Project::open_existing(&app.project.root)?), Some(false));
    Ok(())
}
