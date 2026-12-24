//! Phase 3 Cinematics Panels:
//! - Take Recorder & Takes Browser (#44)
//! - Camera Shake Previewer (#48 / Window > Cinematics)
//! - Composure Virtual Production / Chroma Keying (#59)

use super::*;
use crate::project::{CameraShake, SceneActor};
use crate::sequence::Pose;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

// =============================================================================
// #44 Take Recorder & Takes Browser
// =============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct TakeArchive {
    pub version: u32,
    pub slate: String,
    pub take_number: u32,
    pub fps: u32,
    pub start_frame: u32,
    pub end_frame: u32,
    pub timecode: String,
    pub actor_name: String,
    #[serde(default)]
    pub rating: u8,
    #[serde(default)]
    pub notes: String,
    pub keys: BTreeMap<u32, Pose>,
}

#[derive(Default)]
pub(super) struct TakeRecorderUi {
    pub(super) recorder_open: bool,
    pub(super) browser_open: bool,
    pub(super) slate: String,
    pub(super) next_take: u32,
    pub(super) recording: bool,
    pub(super) record_pilot_or_selected: bool,
    pub(super) buffer: BTreeMap<u32, Pose>,
    pub(super) recorded_actor: Option<usize>,
    pub(super) takes_cache: Vec<(PathBuf, TakeArchive)>,
    takes_root: Option<PathBuf>,
    selected_take: usize,
}

fn takes_dir(root: &Path) -> PathBuf {
    root.join("Content").join("Takes")
}

fn load_takes_from_disk(root: &Path) -> Vec<(PathBuf, TakeArchive)> {
    let dir = takes_dir(root);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".take.json")) {
            continue;
        }
        let Ok(file) = fs::File::open(&p) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file.take(4 * 1024 * 1024).read_to_end(&mut bytes).is_ok() {
            if let Ok(take) = serde_json::from_slice::<TakeArchive>(&bytes) {
                out.push((p, take));
            }
        }
    }
    out.sort_by(|a, b| a.1.slate.cmp(&b.1.slate).then(a.1.take_number.cmp(&b.1.take_number)));
    out
}

fn save_take_archive(root: &Path, archive: &TakeArchive) -> Result<PathBuf> {
    let dir = takes_dir(root);
    fs::create_dir_all(&dir)?;
    let safe_slate: String = archive
        .slate
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' })
        .collect();
    let name = format!("{}_T{:03}.take.json", if safe_slate.is_empty() { "Take" } else { &safe_slate }, archive.take_number);
    let path = dir.join(name);
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), archive)?;
    tmp.write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    tmp.persist(&path)?;
    Ok(path)
}

// =============================================================================
// #48 Camera Shake Previewer
// =============================================================================

#[derive(Default)]
pub(super) struct CameraShakePreviewerUi {
    pub(super) open: bool,
    pub(super) live_preview: bool,
    pub(super) draft: CameraShake,
    pub(super) target_camera: Option<usize>,
    initialized: bool,
}

// =============================================================================
// #59 Composure Virtual Production & Chroma Keying
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum CompBlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
}

impl CompBlendMode {
    const ALL: [Self; 4] = [Self::Normal, Self::Add, Self::Multiply, Self::Screen];
    fn label(self) -> &'static str {
        match self {
            Self::Normal => "Over (Normal)",
            Self::Add => "Additive",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChromaKeySettings {
    pub enabled: bool,
    pub key_color: [f32; 3],
    pub similarity: f32,
    pub smoothness: f32,
    pub spill_suppression: f32,
}

impl Default for ChromaKeySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            key_color: [0.05, 0.85, 0.15],
            similarity: 0.34,
            smoothness: 0.12,
            spill_suppression: 0.5,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum CompLayerSource {
    CgScene,
    MediaPlate {
        path: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    SolidColor([f32; 3]),
}

#[derive(Clone, Debug)]
pub(crate) struct CompLayer {
    pub name: String,
    pub enabled: bool,
    pub opacity: f32,
    pub blend: CompBlendMode,
    pub chroma: ChromaKeySettings,
    pub source: CompLayerSource,
}

impl CompLayer {
    fn eval_pixel(&self, u: f32, v: f32) -> [f32; 4] {
        let mut rgba = match &self.source {
            CompLayerSource::CgScene => [0., 0., 0., 0.],
            CompLayerSource::SolidColor([r, g, b]) => [*r, *g, *b, 1.],
            CompLayerSource::MediaPlate { width, height, rgba, .. } => {
                if *width == 0 || *height == 0 || rgba.len() < (*width as usize * *height as usize * 4) {
                    [0., 0., 0., 0.]
                } else {
                    let px = ((u * (*width as f32 - 1.)).round() as usize).min(*width as usize - 1);
                    let py = ((v * (*height as f32 - 1.)).round() as usize).min(*height as usize - 1);
                    let i = (py * (*width as usize) + px) * 4;
                    [
                        rgba[i] as f32 / 255.,
                        rgba[i + 1] as f32 / 255.,
                        rgba[i + 2] as f32 / 255.,
                        rgba[i + 3] as f32 / 255.,
                    ]
                }
            }
        };
        if self.chroma.enabled && !matches!(self.source, CompLayerSource::CgScene) {
            let [r, g, b, a] = rgba;
            let [kr, kg, kb] = self.chroma.key_color;
            // Chroma distance in YUV-like CbCr plane for accurate green/blue screen pulling.
            let cb_px = -0.169 * r - 0.331 * g + 0.5 * b;
            let cr_px = 0.5 * r - 0.419 * g - 0.081 * b;
            let cb_k = -0.169 * kr - 0.331 * kg + 0.5 * kb;
            let cr_k = 0.5 * kr - 0.419 * kg - 0.081 * kb;
            let dist = ((cb_px - cb_k).powi(2) + (cr_px - cr_k).powi(2)).sqrt();
            let lo = self.chroma.similarity;
            let hi = (self.chroma.similarity + self.chroma.smoothness.max(0.001)).max(lo + 0.001);
            let matte = ((dist - lo) / (hi - lo)).clamp(0., 1.);
            let spill = self.chroma.spill_suppression.clamp(0., 1.);
            if kg >= kr && kg >= kb {
                let max_rb = r.max(b);
                if g > max_rb {
                    rgba[1] = g - (g - max_rb) * spill;
                }
            } else if kb > kr && kb > kg {
                let max_rg = r.max(g);
                if b > max_rg {
                    rgba[2] = b - (b - max_rg) * spill;
                }
            }
            rgba[3] = a * matte;
        }
        rgba[3] *= self.opacity.clamp(0., 1.);
        rgba
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ComposureStack {
    pub enabled_in_export: bool,
    pub layers: Vec<CompLayer>,
}

impl ComposureStack {
    pub fn ensure_default(&mut self) {
        if self.layers.is_empty() {
            self.layers.push(CompLayer {
                name: "CG Scene Layer".into(),
                enabled: true,
                opacity: 1.,
                blend: CompBlendMode::Normal,
                chroma: ChromaKeySettings { enabled: false, ..Default::default() },
                source: CompLayerSource::CgScene,
            });
        }
    }

    pub fn composite_rgba(&self, width: u32, height: u32, cg_rgba: &[u8]) -> Vec<u8> {
        let len = (width as usize) * (height as usize) * 4;
        if self.layers.is_empty() || cg_rgba.len() != len {
            return cg_rgba.to_vec();
        }
        let mut out = vec![0u8; len];
        let w_f = (width.max(1) - 1).max(1) as f32;
        let h_f = (height.max(1) - 1).max(1) as f32;
        for y in 0..height as usize {
            let v = y as f32 / h_f;
            for x in 0..width as usize {
                let u = x as f32 / w_f;
                let idx = (y * width as usize + x) * 4;
                let mut acc = [0.0_f32; 4];
                for layer in &self.layers {
                    if !layer.enabled {
                        continue;
                    }
                    let src = match &layer.source {
                        CompLayerSource::CgScene => {
                            let mut px = [
                                cg_rgba[idx] as f32 / 255.,
                                cg_rgba[idx + 1] as f32 / 255.,
                                cg_rgba[idx + 2] as f32 / 255.,
                                cg_rgba[idx + 3] as f32 / 255.,
                            ];
                            if layer.chroma.enabled {
                                // Allow chroma keying CG backdrop when compositing CG onto plates.
                                let dummy = CompLayer {
                                    source: CompLayerSource::SolidColor([px[0], px[1], px[2]]),
                                    ..layer.clone()
                                };
                                let keyed = dummy.eval_pixel(u, v);
                                px[0] = keyed[0];
                                px[1] = keyed[1];
                                px[2] = keyed[2];
                                px[3] *= keyed[3];
                            } else {
                                px[3] *= layer.opacity.clamp(0., 1.);
                            }
                            px
                        }
                        _ => layer.eval_pixel(u, v),
                    };
                    let a = src[3].clamp(0., 1.);
                    for c in 0..3 {
                        acc[c] = match layer.blend {
                            CompBlendMode::Normal => src[c] * a + acc[c] * (1. - a),
                            CompBlendMode::Add => (acc[c] + src[c] * a).clamp(0., 1.),
                            CompBlendMode::Multiply => {
                                (acc[c] * (1. - a + src[c] * a)).clamp(0., 1.)
                            }
                            CompBlendMode::Screen => {
                                (1. - (1. - acc[c]) * (1. - src[c] * a)).clamp(0., 1.)
                            }
                        };
                    }
                    acc[3] = (a + acc[3] * (1. - a)).clamp(0., 1.);
                }
                for c in 0..4 {
                    out[idx + c] = (acc[c].clamp(0., 1.) * 255.).round() as u8;
                }
            }
        }
        out
    }
}

#[derive(Default)]
pub(super) struct ComposureUi {
    pub(super) open: bool,
    pub(super) stack: ComposureStack,
    plate_path: String,
    preview_tex: Option<egui::TextureHandle>,
    preview_status: Option<String>,
}

impl Editor {
    fn refresh_takes_cache(&mut self) {
        if self.takes.takes_root.as_ref() != Some(&self.project.root) {
            self.takes.takes_cache = load_takes_from_disk(&self.project.root);
            self.takes.takes_root = Some(self.project.root.clone());
            if self.takes.slate.is_empty() {
                self.takes.slate = "Shot_01".into();
                self.takes.next_take = self
                    .takes
                    .takes_cache
                    .iter()
                    .map(|(_, t)| t.take_number + 1)
                    .max()
                    .unwrap_or(1);
            }
        }
    }

    pub(super) fn tick_take_recorder(&mut self) {
        if !self.takes.recording {
            return;
        }
        let target = self
            .takes
            .recorded_actor
            .or(self.selected_actor)
            .or_else(|| self.active_camera_index());
        let Some(actor_idx) = target.filter(|&i| i < self.project.actors.len()) else {
            return;
        };
        let frame = self.transport.frame();
        let pose = if self.takes.record_pilot_or_selected && self.pilot_camera.is_none() {
            let (pos, rot) = Self::camera_pose_from_view(self.camera, self.free_view_config());
            Pose {
                position: pos,
                rotation: rot,
                ..Pose::capture(&self.project.actors[actor_idx])
            }
        } else {
            Pose::capture(&self.project.actors[actor_idx])
        };
        self.takes.buffer.insert(frame, pose);
    }

    pub(super) fn finish_take_recording(&mut self) -> Result<()> {
        self.takes.recording = false;
        self.transport.playing = false;
        let actor = self
            .takes
            .recorded_actor
            .or(self.selected_actor)
            .or_else(|| self.active_camera_index())
            .ok_or_else(|| anyhow::anyhow!("No target actor for take"))?;
        anyhow::ensure!(!self.takes.buffer.is_empty(), "No frames recorded in take buffer");
        let keys = std::mem::take(&mut self.takes.buffer);
        let first = *keys.keys().next().unwrap_or(&0);
        let last = *keys.keys().next_back().unwrap_or(&first);
        let before = self.history_snapshot();
        for (&f, &pose) in &keys {
            self.project.sequence.key(actor, f, pose)?;
        }
        self.dirty = true;
        self.record_edit("Record Sequencer Take", before);
        let archive = TakeArchive {
            version: 1,
            slate: self.takes.slate.trim().to_owned(),
            take_number: self.takes.next_take.max(1),
            fps: self.project.sequence.fps,
            start_frame: first,
            end_frame: last,
            timecode: self
                .project
                .sequence
                .timecode
                .format_smpte(first, self.project.sequence.fps),
            actor_name: self.project.actors[actor].name.clone(),
            rating: 3,
            notes: String::new(),
            keys,
        };
        save_take_archive(&self.project.root, &archive)?;
        self.takes.next_take = archive.take_number + 1;
        self.takes.takes_cache = load_takes_from_disk(&self.project.root);
        self.status = (
            true,
            format!(
                "Recorded Take {}_T{:03} ({} keys) into {}",
                archive.slate,
                archive.take_number,
                archive.keys.len(),
                archive.actor_name
            ),
        );
        Ok(())
    }

    pub(super) fn draw_cinematics_windows(&mut self, ctx: &egui::Context) {
        self.refresh_takes_cache();
        self.take_recorder_window(ctx);
        self.takes_browser_window(ctx);
        self.camera_shake_previewer_window(ctx);
        self.composure_window(ctx);
    }

    fn take_recorder_window(&mut self, ctx: &egui::Context) {
        if !self.takes.recorder_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Take Recorder")
            .open(&mut open)
            .resizable(true)
            .default_size([420., 300.])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Slate:");
                    ui.add(egui::TextEdit::singleline(&mut self.takes.slate).desired_width(140.));
                    ui.label("Take #");
                    let mut tn = self.takes.next_take.max(1);
                    if ui.add(egui::DragValue::new(&mut tn).range(1..=999)).changed() {
                        self.takes.next_take = tn;
                    }
                });
                let target_idx = self
                    .takes
                    .recorded_actor
                    .or(self.selected_actor)
                    .or_else(|| self.active_camera_index());
                let target_name = target_idx
                    .and_then(|i| self.project.actors.get(i))
                    .map_or("None (select actor/camera)", |a| a.name.as_str());
                ui.horizontal(|ui| {
                    ui.label("Target:");
                    egui::ComboBox::from_id_salt("take-target")
                        .selected_text(target_name)
                        .show_ui(ui, |ui| {
                            for (i, a) in self.project.actors.iter().enumerate() {
                                ui.selectable_value(&mut self.takes.recorded_actor, Some(i), &a.name);
                            }
                        });
                });
                ui.checkbox(
                    &mut self.takes.record_pilot_or_selected,
                    "Record Free Viewport Flythrough (captures camera pose into target)",
                );
                ui.separator();
                ui.horizontal(|ui| {
                    if !self.takes.recording {
                        if ui
                            .add_enabled(
                                target_idx.is_some(),
                                egui::Button::new("Record Live Take").fill(C::from_rgb(184, 52, 52)),
                            )
                            .clicked()
                        {
                            self.takes.buffer.clear();
                            self.takes.recording = true;
                            self.show_sequencer = true;
                            self.transport.playing = true;
                        }
                    } else if ui
                        .add(egui::Button::new("Stop & Commit Take").fill(BLUE))
                        .clicked()
                    {
                        if let Err(e) = self.finish_take_recording() {
                            self.status = (false, format!("{e:#}"));
                        }
                    }
                    if ui.button("Open Takes Browser").clicked() {
                        self.takes.browser_open = true;
                    }
                });
                if self.takes.recording {
                    ui.strong(format!(
                        "REC · Frame {:04} · {} ({} captured keys)",
                        self.transport.frame(),
                        self.project
                            .sequence
                            .timecode
                            .format_smpte(self.transport.frame(), self.project.sequence.fps),
                        self.takes.buffer.len()
                    ));
                } else {
                    ui.weak("Press Record Live Take while moving the actor gizmo or piloting the camera to record frames into Sequencer + Content/Takes/.");
                }
            });
        self.takes.recorder_open = open;
    }

    fn takes_browser_window(&mut self, ctx: &egui::Context) {
        if !self.takes.browser_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Takes Browser")
            .open(&mut open)
            .resizable(true)
            .default_size([560., 360.])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("Refresh").clicked() {
                        self.takes.takes_cache = load_takes_from_disk(&self.project.root);
                    }
                    ui.weak(format!("{} take(s) in Content/Takes", self.takes.takes_cache.len()));
                });
                ui.separator();
                if self.takes.takes_cache.is_empty() {
                    ui.weak("No recorded takes yet. Use Take Recorder to capture a take.");
                    return;
                }
                let mut apply_take = None;
                let mut delete_take = None;
                let mut save_meta = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (idx, (path, take)) in self.takes.takes_cache.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    self.takes.selected_take == idx,
                                    format!("{}_T{:03}", take.slate, take.take_number),
                                )
                                .clicked()
                            {
                                self.takes.selected_take = idx;
                            }
                            ui.weak(format!(
                                "TC {} · F{:04}-{:04} ({} keys) · {}",
                                take.timecode,
                                take.start_frame,
                                take.end_frame,
                                take.keys.len(),
                                take.actor_name
                            ));
                            let mut stars = take.rating;
                            if ui.add(egui::DragValue::new(&mut stars).range(0..=5).prefix("★")).changed() {
                                take.rating = stars;
                                save_meta = Some((path.clone(), take.clone()));
                            }
                            if ui
                                .add_enabled(self.selected_actor.is_some(), egui::Button::new("Load to Selected").small())
                                .clicked()
                            {
                                apply_take = Some(take.keys.clone());
                            }
                            if ui.small_button("×").clicked() {
                                delete_take = Some(path.clone());
                            }
                        });
                    }
                });
                if let Some((path, archive)) = save_meta {
                    let _ = fs::write(&path, serde_json::to_vec_pretty(&archive).unwrap_or_default());
                }
                if let Some(keys) = apply_take {
                    if let Some(actor) = self.selected_actor {
                        let before = self.history_snapshot();
                        for (f, pose) in keys {
                            let _ = self.project.sequence.key(actor, f, pose);
                        }
                        self.dirty = true;
                        self.record_edit("Apply Take to Actor", before);
                        self.status = (true, "Applied recorded take onto selected actor".into());
                    }
                }
                if let Some(p) = delete_take {
                    let _ = fs::remove_file(p);
                    self.takes.takes_cache = load_takes_from_disk(&self.project.root);
                }
            });
        self.takes.browser_open = open;
    }

    fn camera_shake_previewer_window(&mut self, ctx: &egui::Context) {
        if !self.shake_previewer.initialized {
            self.shake_previewer.draft = CameraShake::default();
            self.shake_previewer.initialized = true;
        }
        if !self.shake_previewer.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Camera Shake Previewer")
            .open(&mut open)
            .resizable(true)
            .default_size([440., 360.])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.small("Presets:");
                    for (label, amp, rot, freq) in [
                        ("Subtle Handheld", 0.025, 0.4, 1.1),
                        ("Action Run", 0.08, 1.8, 3.2),
                        ("Earthquake", 0.22, 3.5, 8.5),
                        ("Impact Pulse", 0.35, 6.0, 12.0),
                    ] {
                        if ui.small_button(label).clicked() {
                            self.shake_previewer.draft.amplitude_m = amp;
                            self.shake_previewer.draft.rotation_deg = rot;
                            self.shake_previewer.draft.frequency_hz = freq;
                        }
                    }
                });
                ui.separator();
                ui.checkbox(
                    &mut self.shake_previewer.live_preview,
                    "Preview Shake Live in Viewport",
                );
                let s = &mut self.shake_previewer.draft;
                ui.add(egui::Slider::new(&mut s.amplitude_m, 0. ..=2.).text("Amplitude (m)"));
                ui.add(egui::Slider::new(&mut s.rotation_deg, 0. ..=30.).text("Rotation (deg)"));
                ui.add(egui::Slider::new(&mut s.frequency_hz, 0.01..=20.).text("Frequency (Hz)"));
                ui.horizontal(|ui| {
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(&mut s.seed));
                });

                // Live Waveform Oscilloscope Preview
                let size = egui::vec2(ui.available_width().max(200.), 90.);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let p = ui.painter_at(rect);
                p.rect_filled(rect, 3., C::from_rgb(20, 22, 26));
                let now_t = ctx.input(|i| i.time) as f32;
                let pts: Vec<_> = (0..=80)
                    .map(|step| {
                        let u = step as f32 / 80.;
                        let mut dummy = crate::viewport::OrbitCamera::default();
                        let t = now_t + u * 2.0;
                        self.shake_previewer.draft.apply(&mut dummy, t);
                        let dx = (dummy.yaw - crate::viewport::OrbitCamera::default().yaw) * 18.;
                        let x = egui::lerp(rect.x_range(), u);
                        let y = rect.center().y - (dx * rect.height() * 0.4).clamp(-rect.height() * 0.45, rect.height() * 0.45);
                        egui::pos2(x, y)
                    })
                    .collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, C::from_rgb(92, 186, 235))));
                if self.shake_previewer.live_preview {
                    ctx.request_repaint();
                }

                ui.separator();
                let cam_idx = self
                    .shake_previewer
                    .target_camera
                    .filter(|&i| self.project.actors.get(i).is_some_and(crate::project::Actor::is_camera))
                    .or_else(|| self.active_camera_index())
                    .or_else(|| self.selected_actor.filter(|&i| self.project.actors[i].is_camera()));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(cam_idx.is_some(), egui::Button::new("Apply & Key Shake at Playhead"))
                        .clicked()
                    {
                        if let Some(ci) = cam_idx {
                            let before = self.history_snapshot();
                            let frame = self.transport.frame();
                            let draft = self.shake_previewer.draft;
                            match &mut self.project.actors[ci].scene {
                                Some(SceneActor::Camera(c) | SceneActor::CineCamera(c)) => {
                                    c.shake = Some(draft);
                                }
                                _ => {}
                            }
                            let lk = &mut self.project.actors[ci].lens_keys;
                            lk.shake_amplitude.insert(frame, draft.amplitude_m);
                            lk.shake_rotation.insert(frame, draft.rotation_deg);
                            lk.shake_frequency.insert(frame, draft.frequency_hz);
                            self.dirty = true;
                            self.record_edit("Apply Camera Shake", before);
                            self.status = (true, format!("Applied Camera Shake to {} @{frame:04}", self.project.actors[ci].name));
                        }
                    }
                });
            });
        self.shake_previewer.open = open;
    }

    pub(super) fn apply_live_shake_preview(&self, ctx: &egui::Context, camera: &mut crate::viewport::OrbitCamera) {
        if self.shake_previewer.open && self.shake_previewer.live_preview {
            self.shake_previewer
                .draft
                .apply(camera, ctx.input(|i| i.time) as f32);
        }
    }

    fn composure_window(&mut self, ctx: &egui::Context) {
        if !self.composure.open {
            return;
        }
        self.composure.stack.ensure_default();
        let mut open = true;
        egui::Window::new("Composure (Virtual Production & Chroma Keyer)")
            .open(&mut open)
            .resizable(true)
            .default_size([560., 460.])
            .show(ctx, |ui| {
                ui.checkbox(
                    &mut self.composure.stack.enabled_in_export,
                    "Composite Composure Stack on Movie/PNG/EXR Export",
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.composure.plate_path)
                            .hint_text("Plate image path (PNG/JPG)...")
                            .desired_width(220.),
                    );
                    if ui.button("+ Add Media Plate").clicked() {
                        let p = PathBuf::from(self.composure.plate_path.trim());
                        let full = if p.is_absolute() { p } else { self.project.root.join(p) };
                        match image::open(&full) {
                            Ok(img) => {
                                let rgba = img.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                let name = full
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("Plate")
                                    .to_owned();
                                self.composure.stack.layers.insert(
                                    0,
                                    CompLayer {
                                        name,
                                        enabled: true,
                                        opacity: 1.,
                                        blend: CompBlendMode::Normal,
                                        chroma: ChromaKeySettings::default(),
                                        source: CompLayerSource::MediaPlate {
                                            path: self.composure.plate_path.clone(),
                                            width: w,
                                            height: h,
                                            rgba: rgba.into_raw(),
                                        },
                                    },
                                );
                                self.composure.preview_status = Some("Added media plate layer".into());
                            }
                            Err(e) => {
                                self.composure.preview_status = Some(format!("Plate load failed: {e}"));
                            }
                        }
                    }
                    if ui.button("+ Solid Backdrop").clicked() {
                        self.composure.stack.layers.insert(
                            0,
                            CompLayer {
                                name: "Solid Backdrop".into(),
                                enabled: true,
                                opacity: 1.,
                                blend: CompBlendMode::Normal,
                                chroma: ChromaKeySettings { enabled: false, ..Default::default() },
                                source: CompLayerSource::SolidColor([0.08, 0.14, 0.24]),
                            },
                        );
                    }
                    if ui.button("Refresh Live Preview").clicked() {
                        self.refresh_composure_preview(ctx);
                    }
                });
                if let Some(msg) = &self.composure.preview_status {
                    ui.weak(msg);
                }
                ui.separator();

                if let Some(tex) = &self.composure.preview_tex {
                    let w = ui.available_width().clamp(160., 380.);
                    ui.image(egui::load::SizedTexture::new(tex.id(), egui::vec2(w, w * 9. / 16.)));
                    ui.separator();
                }

                let mut move_up = None;
                let mut remove = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (idx, layer) in self.composure.stack.layers.iter_mut().enumerate() {
                        egui::Frame::new().fill(TOOL).inner_margin(6).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut layer.enabled, "");
                                ui.strong(&layer.name);
                                ui.add(egui::Slider::new(&mut layer.opacity, 0. ..=1.).text("Alpha"));
                                egui::ComboBox::from_id_salt(("comp-blend", idx))
                                    .selected_text(layer.blend.label())
                                    .show_ui(ui, |ui| {
                                        for m in CompBlendMode::ALL {
                                            ui.selectable_value(&mut layer.blend, m, m.label());
                                        }
                                    });
                                if idx > 0 && ui.small_button("↑").clicked() {
                                    move_up = Some(idx);
                                }
                                if !matches!(layer.source, CompLayerSource::CgScene) && ui.small_button("×").clicked() {
                                    remove = Some(idx);
                                }
                            });
                            if let CompLayerSource::SolidColor(col) = &mut layer.source {
                                ui.color_edit_button_rgb(col);
                            }
                            if let CompLayerSource::MediaPlate { path, width, height, .. } = &layer.source {
                                ui.weak(format!("{path} ({width}×{height})"));
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut layer.chroma.enabled, "Chroma Key");
                                if layer.chroma.enabled {
                                    ui.color_edit_button_rgb(&mut layer.chroma.key_color);
                                    ui.add(egui::DragValue::new(&mut layer.chroma.similarity).range(0.01..=1.).speed(0.01).prefix("Sim "));
                                    ui.add(egui::DragValue::new(&mut layer.chroma.smoothness).range(0.001..=0.5).speed(0.005).prefix("Soft "));
                                    ui.add(egui::DragValue::new(&mut layer.chroma.spill_suppression).range(0. ..=1.).speed(0.02).prefix("Spill "));
                                }
                            });
                        });
                    }
                });
                if let Some(i) = move_up {
                    self.composure.stack.layers.swap(i, i - 1);
                }
                if let Some(i) = remove {
                    self.composure.stack.layers.remove(i);
                }
            });
        self.composure.open = open;
    }

    fn refresh_composure_preview(&mut self, ctx: &egui::Context) {
        let size = [320, 180];
        let mut cap = crate::viewport::Viewport::new_capture(&self.gpu.render_state());
        let (camera, config, _) = self.displayed_camera();
        cap.fov_deg = config.fov_deg;
        cap.projection = config.projection;
        cap.show_grid = false;
        let instances: Vec<_> = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(i, a)| a.visible && a.scene.is_none() && self.actor_world_visible(*i, camera.eye()))
            .filter_map(|(_, a)| {
                self.meshes.get(a.asset).map(|mesh| Instance {
                    mesh,
                    transform: a.transform(),
                    selected: false,
                })
            })
            .collect();
        cap.render(size, &camera, &instances);
        let mut raw = Vec::new();
        let mut staging = None;
        if cap.read_rgba(size, &mut staging, &mut raw).is_ok() {
            let composited = self.composure.stack.composite_rgba(size[0], size[1], &raw);
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [size[0] as usize, size[1] as usize],
                &composited,
            );
            self.composure.preview_tex = Some(ctx.load_texture(
                "composure-preview",
                img,
                egui::TextureOptions::LINEAR,
            ));
            self.composure.preview_status = Some("Updated 320x180 Composure preview".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composure_chroma_key_punches_green_backdrop_and_saves_take() -> Result<()> {
        let mut stack = ComposureStack::default();
        stack.layers.push(CompLayer {
            name: "BG".into(),
            enabled: true,
            opacity: 1.,
            blend: CompBlendMode::Normal,
            chroma: ChromaKeySettings { enabled: false, ..Default::default() },
            source: CompLayerSource::SolidColor([0.0, 0.0, 1.0]),
        });
        stack.layers.push(CompLayer {
            name: "Green FG".into(),
            enabled: true,
            opacity: 1.,
            blend: CompBlendMode::Normal,
            chroma: ChromaKeySettings {
                enabled: true,
                key_color: [0.0, 1.0, 0.0],
                similarity: 0.25,
                smoothness: 0.05,
                spill_suppression: 1.0,
            },
            source: CompLayerSource::MediaPlate {
                path: "plate.png".into(),
                width: 2,
                height: 1,
                // Pixel 0: pure green (keyed out -> shows blue BG), Pixel 1: pure red (stays red)
                rgba: vec![0, 255, 0, 255, 255, 0, 0, 255],
            },
        });
        let out = stack.composite_rgba(2, 1, &[0; 8]);
        assert!(out[2] > 200 && out[1] < 20, "Green screen pixel should reveal blue background: {:?}", &out[0..4]);
        assert!(out[4] > 200 && out[6] < 20, "Foreground red pixel should stay opaque red: {:?}", &out[4..8]);

        let dir = tempfile::tempdir()?;
        let take = TakeArchive {
            version: 1,
            slate: "Shot A".into(),
            take_number: 2,
            fps: 24,
            start_frame: 0,
            end_frame: 10,
            timecode: "00:00:00:00".into(),
            actor_name: "Hero".into(),
            rating: 5,
            notes: "Hero pass".into(),
            keys: BTreeMap::new(),
        };
        save_take_archive(dir.path(), &take)?;
        let loaded = load_takes_from_disk(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].1.rating, 5);
        Ok(())
    }
}
