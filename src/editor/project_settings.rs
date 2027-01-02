//! Project-wide rendering defaults and the native Project Settings workspace.
use super::*;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

const FILE: &str = "project-settings.re5.json";
const LIMIT: u64 = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Defaults {
    realtime: bool,
    temporal_aa: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    reprojected_taa: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    msaa4: bool,
    #[serde(default)]
    edge_aa: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    fxaa: bool,
    occlusion: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    gpu_instancing: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    gpu_indirect: bool,
    screen_percent: Option<u16>,
    draw_distance: Option<f32>,
    fov: f32,
    exposure: f32,
    filmic: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    aces_sdr: bool,
    contrast: f32,
    saturation: f32,
    #[serde(default, skip_serializing_if = "zero")]
    sharpen: f32,
    #[serde(default, skip_serializing_if = "zero")]
    temperature: f32,
    #[serde(default, skip_serializing_if = "zero")]
    tint: f32,
    #[serde(default = "unit", skip_serializing_if = "is_unit")]
    gamma: f32,
    #[serde(default, skip_serializing_if = "zero")]
    chromatic_aberration: f32,
    #[serde(default, skip_serializing_if = "zero")]
    chromatic_aberration_start: f32,
    #[serde(default, skip_serializing_if = "zero")]
    lens_distortion: f32,
    #[serde(default)]
    vignette: f32,
    #[serde(default)]
    film_grain: f32,
    #[serde(default)]
    bloom: f32,
    #[serde(default = "default_bloom_threshold")]
    bloom_threshold: f32,
    #[serde(default)]
    lens_flare: f32,
    #[serde(default = "default_lens_flare_threshold")]
    lens_flare_threshold: f32,
    #[serde(default)]
    auto_exposure: f32,
    #[serde(default = "default_exposure_min_ev")]
    exposure_min_ev: f32,
    #[serde(default = "default_exposure_max_ev")]
    exposure_max_ev: f32,
    #[serde(default)]
    ssr: f32,
    #[serde(default = "default_ssr_max_roughness")]
    ssr_max_roughness: f32,
    #[serde(default, skip_serializing_if = "zero")]
    gi: f32,
    #[serde(default = "default_gi_radius", skip_serializing_if = "is_default_gi_radius")]
    gi_radius: f32,
    #[serde(default, skip_serializing_if = "zero")]
    spot_bounce: f32,
    #[serde(default = "default_spot_reach", skip_serializing_if = "is_default_spot_reach")]
    spot_bounce_reach: f32,
    #[serde(default, skip_serializing_if = "disabled")]
    spot_bounce_full_res: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    spot_bounce_dense_sources: bool,
    #[serde(default, skip_serializing_if = "disabled")]
    spot_bounce_second: bool,
    #[serde(default)]
    lens_dirt: f32,
    #[serde(default)]
    outline: f32,
    /// Optional .cube LUT, relative to the project root, replacing ACES.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color_lut: Option<std::path::PathBuf>,
}

fn disabled(value: &bool) -> bool { !*value }

fn default_bloom_threshold() -> f32 { 1. }
fn default_lens_flare_threshold() -> f32 { 2. }

fn default_exposure_min_ev() -> f32 { -2. }

fn default_exposure_max_ev() -> f32 { 2. }

fn default_ssr_max_roughness() -> f32 { 0.6 }
fn unit() -> f32 { 1. }
fn is_unit(v: &f32) -> bool { *v == 1. }
fn zero(v:&f32)->bool {*v==0.}
fn default_spot_reach()->f32 { 8. }
fn is_default_spot_reach(v:&f32)->bool { *v == default_spot_reach() }
fn default_gi_radius()->f32 {12.}
fn is_default_gi_radius(v:&f32)->bool {*v==default_gi_radius()}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            realtime: true,
            temporal_aa: false,
            reprojected_taa:false,
            msaa4: false,
            edge_aa: false,
            fxaa: false,
            occlusion: false,
            gpu_instancing: false,
            gpu_indirect: false,
            screen_percent: None,
            draw_distance: None,
            fov: ViewConfig::default().fov_deg,
            exposure: 0.,
            filmic: false,
            aces_sdr: false,
            contrast: 1.,
            saturation: 1.,
            sharpen: 0.,
            temperature: 0.,
            tint: 0.,
            gamma: 1.,
            chromatic_aberration: 0.,
            chromatic_aberration_start: 0.,
            lens_distortion: 0.,
            vignette: 0.,
            film_grain: 0.,
            bloom: 0.,
            bloom_threshold: default_bloom_threshold(),
            lens_flare: 0.,
            lens_flare_threshold: default_lens_flare_threshold(),
            auto_exposure: 0.,
            exposure_min_ev: -2.,
            exposure_max_ev: 2.,
            ssr: 0.,
            ssr_max_roughness: 0.6,
            gi:0.,gi_radius:default_gi_radius(),spot_bounce:0.,spot_bounce_full_res:false,
            spot_bounce_dense_sources:false,
            spot_bounce_second:false,
            spot_bounce_reach:default_spot_reach(),
            lens_dirt: 0.,
            outline: 0.,
            color_lut: None,
        }
    }
}

impl Defaults {
    fn display_grade(&self) -> crate::viewport::DisplayGrade {
        crate::viewport::DisplayGrade {
            filmic: self.filmic,
            aces_sdr: self.aces_sdr,
            contrast: self.contrast,
            saturation: self.saturation,
            sharpen: self.sharpen,
            temperature: self.temperature,
            tint: self.tint,
            gamma: self.gamma,
            chromatic_aberration: self.chromatic_aberration,
            chromatic_aberration_start: self.chromatic_aberration_start,
            lens_distortion: self.lens_distortion,
            vignette: self.vignette,
            film_grain: self.film_grain,
            bloom: self.bloom,
            bloom_threshold: self.bloom_threshold,
            lens_flare: self.lens_flare,
            lens_flare_threshold: self.lens_flare_threshold,
            auto_exposure: self.auto_exposure,
            exposure_min_ev: self.exposure_min_ev,
            exposure_max_ev: self.exposure_max_ev,
            ssr: self.ssr,
            ssr_max_roughness: self.ssr_max_roughness,
            gi:self.gi,gi_radius:self.gi_radius,spot_bounce:self.spot_bounce,spot_bounce_full_res:self.spot_bounce_full_res,
            spot_bounce_dense_sources:self.spot_bounce_dense_sources,
            spot_bounce_second:self.spot_bounce_second,
            spot_bounce_reach:self.spot_bounce_reach,
            lens_dirt: self.lens_dirt,
            outline: self.outline,
            ..Default::default()
        }
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            !(self.msaa4 && (self.temporal_aa || self.edge_aa || self.fxaa)),
            "Hardware MSAA cannot be combined with the other viewport AA modes"
        );
        ensure!(!self.reprojected_taa || self.temporal_aa,"Moving camera TAA requires temporal AA");
        ensure!(
            !(self.temporal_aa && self.occlusion),
            "Stationary AA and occlusion cannot run together"
        );
        ensure!(
            self.screen_percent.is_none_or(|v| (25..=200).contains(&v)),
            "Invalid screen percentage"
        );
        ensure!(
            self.draw_distance
                .is_none_or(|v| (1. ..=100_000.).contains(&v)),
            "Invalid draw distance"
        );
        ensure!((5. ..=170.).contains(&self.fov), "Invalid field of view");
        ensure!(
            (-8. ..=8.).contains(&self.exposure)
                && (0.6..=1.6).contains(&self.contrast)
                && (0. ..=1.5).contains(&self.saturation)
                && (0. ..=1.).contains(&self.sharpen)
                && (-1. ..=1.).contains(&self.temperature)
                && (-1. ..=1.).contains(&self.tint)
                && (0.1..=4.).contains(&self.gamma)
                && (0. ..=1.).contains(&self.chromatic_aberration)
                && (0. ..=1.).contains(&self.chromatic_aberration_start)
                && (-1. ..=1.).contains(&self.lens_distortion)
                && (0. ..=1.).contains(&self.vignette)
                && (0. ..=1.).contains(&self.film_grain)
                && (0. ..=2.).contains(&self.bloom)
                && (0. ..=16.).contains(&self.bloom_threshold)
                && (0. ..=1.).contains(&self.lens_flare)
                && (0. ..=16.).contains(&self.lens_flare_threshold),
            "Invalid exposure or color grade"
        );
        ensure!(
            (0. ..=1.).contains(&self.auto_exposure)
                && (-8. ..=8.).contains(&self.exposure_min_ev)
                && (-8. ..=8.).contains(&self.exposure_max_ev)
                && (0. ..=1.).contains(&self.ssr)
                && (0. ..=1.).contains(&self.ssr_max_roughness)
                && (0. ..=1.).contains(&self.gi)
                && (1. ..=64.).contains(&self.gi_radius)
                && (1. ..=32.).contains(&self.spot_bounce_reach)
                && (0. ..=1.).contains(&self.spot_bounce)
                && (0. ..=2.).contains(&self.lens_dirt)
                && (0. ..=1.).contains(&self.outline)
                && self.exposure_min_ev <= self.exposure_max_ev,
            "Invalid post-processing values or inverted auto-exposure EV range"
        );
        ensure!(
            self.color_lut.as_ref().is_none_or(|path| {
                path.is_relative()
                    && !path.has_root()
                    && !path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
            }),
            "Color LUT path must stay inside the project"
        );
        Ok(())
    }

    fn read(file: File) -> Result<Self> {
        ensure!(
            file.metadata()?.is_file(),
            "Settings must be a regular file"
        );
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= LIMIT, "Settings file exceeds 32 KiB");
        let values: Self =
            serde_json::from_slice(&bytes).context("Invalid Rust3D settings JSON")?;
        values.validate()?;
        Ok(values)
    }

    fn write(&self, path: &Path, replace: bool) -> Result<()> {
        self.validate()?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let existing = if replace {
            match path.symlink_metadata() {
                Ok(meta) => {
                    ensure!(meta.is_file(), "Refusing to replace a non-regular settings file");
                    Some(Self::read(File::open(path)?)
                        .context("Refusing to overwrite unreadable project settings; export to a new file")?)
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => return Err(err).context("Check the existing project settings"),
            }
        } else { None };
        let mut stage = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(stage.as_file_mut(), &self)?;
        stage.write_all(b"\n")?;
        stage.as_file().sync_all()?;
        if let Some(existing) = existing {
            ensure!(path.symlink_metadata()?.is_file()
                && Self::read(File::open(path)?).context("Project settings changed during Save")? == existing,
                "Project settings changed during Save");
            stage.persist(path)?;
        } else {
            stage
                .persist_noclobber(path)
                .context("Export did not overwrite the existing file")?;
        }
        Ok(())
    }

    fn merge(&mut self, other: Self, page: PageKind) {
        match page {
            PageKind::General => self.realtime = other.realtime,
            PageKind::Rendering => {
                let (realtime, draw_distance) = (self.realtime, self.draw_distance);
                *self = Self {
                    realtime,
                    draw_distance,
                    ..other
                };
            }
            PageKind::Streaming => self.draw_distance = other.draw_distance,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PageKind {
    General,
    #[default]
    Rendering,
    Streaming,
}
impl PageKind {
    fn label(self) -> &'static str {
        match self {
            Self::General => "General Settings",
            Self::Rendering => "Rendering",
            Self::Streaming => "Streaming",
        }
    }
}
const PAGES: [PageKind; 3] = [PageKind::General, PageKind::Rendering, PageKind::Streaming];

#[derive(Default)]
pub(super) struct ProjectSettingsUi {
    /// Persist a failed look independently of transient editor status messages.
    pub(super) lut_error: Option<String>,
    pub(super) load_error: Option<String>,
    saved: Defaults,
    draft: Defaults,
    /// Project root, for resolving the Color LUT file picker.
    root: std::path::PathBuf,
    pub(super) open: bool,
    page: PageKind,
    pub(super) search: String,
    filter: &'static str,
    show_keys: bool,
    msaa4_supported: bool,
    message: String,
}
fn read_defaults(root: &Path) -> Result<Option<Defaults>> {
    match File::open(root.join(FILE)) {
        Ok(file) => Defaults::read(file).context("Project Settings").map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("Open Project Settings"),
    }
}

pub(crate) fn project_player_fov(root: &Path) -> Result<f32> {
    Ok(read_defaults(root)?.unwrap_or_default().fov)
}

impl Editor {
    pub(super) fn load_project_settings(&mut self) -> Result<()> {
        if let Some(values) = read_defaults(&self.project.root)? {
            self.project_settings.saved = values.clone();
            self.apply_project_defaults(values);
        }
        Ok(())
    }

    fn apply_project_defaults(&mut self, values: Defaults) {
        self.project_settings.load_error = None;
        let performance = &mut self.chrome.performance;
        performance.realtime = values.realtime;
        performance.temporal_aa = values.temporal_aa;
        performance.reprojected_taa=values.reprojected_taa;
        performance.msaa4 = values.msaa4 && self.gpu.hardware_msaa_supported();
        performance.edge_aa = values.edge_aa;
        performance.fxaa = values.fxaa;
        performance.occlusion_enabled = values.occlusion;
        performance.gpu_instancing = values.gpu_instancing;
        performance.gpu_indirect = values.gpu_indirect;
        performance.override_percent = values.screen_percent;
        performance.draw_distance = values.draw_distance;
        self.set_free_view_fov(values.fov);
        self.set_project_display(values.exposure, values.display_grade());
        let (lut, error) = match &values.color_lut {
            Some(path) => {
                let path = self.project.root.join(path);
                let read = std::fs::metadata(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|meta| {
                        ensure!(meta.len() <= 16 * 1024 * 1024, "LUT exceeds 16 MiB");
                        std::fs::read_to_string(&path).map_err(anyhow::Error::from)
                    })
                    .and_then(|text| crate::lut_cube::parse_cube(&text));
                match read {
                    Ok(lut) => (Some(lut), None),
                    Err(e) => (None, Some(format!("Color LUT {}: {e:#}", path.display()))),
                }
            }
            None => (None, None),
        };
        self.gpu.set_color_lut(lut.as_ref());
        self.project_settings.lut_error = error.clone();
        if let Some(error) = error {
            self.status = (false, error);
        }
    }

    pub(super) fn open_project_settings(&mut self) {
        let settings = &mut self.project_settings;
        settings.msaa4_supported = self.gpu.hardware_msaa_supported();
        if !settings.open {
            settings.open = true;
            settings.draft = settings.saved.clone();
            settings.root = self.project.root.clone();
            settings.filter = "All";
            settings.search.clear();
            settings.message.clear();
        }
    }

    pub(super) fn open_color_grading_settings(&mut self) {
        self.open_project_settings();
        self.project_settings.page = PageKind::Rendering;
        self.project_settings.filter = "Default Postprocessing";
        self.project_settings.search.clear();
    }

    pub(super) fn project_settings_window(&mut self, ctx: &egui::Context) {
        if !self.project_settings.open {
            return;
        }
        let screen = ctx.screen_rect();
        let state = &mut self.project_settings;
        let mut open = true;
        let mut action = None;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Project Settings")
            .id(egui::Id::new("re5_project_settings"))
            .open(&mut open)
            .title_bar(true)
            .collapsible(false)
            .order(egui::Order::Foreground)
            .default_size(egui::vec2((screen.width() * 0.70).clamp(540., 1320.), (screen.height() * 0.68).max(330.)))
            .default_pos(screen.min + egui::vec2(screen.width() * 0.18, screen.height() * 0.15))
            .min_size(egui::vec2(screen.width().min(530.) - 12., screen.height().min(340.) - 16.))
            .constrain_to(screen.shrink(5.))
            .frame(surface(TOOL, 4))
            .show(ctx, |ui| {
                let h = (ui.available_height() - 38.).max(200.);
                let w = ui.available_width();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    let nav = (w * 0.205).clamp(114., 255.);
                    ui.allocate_ui_with_layout(egui::vec2(nav + 10., h), egui::Layout::top_down(egui::Align::Min), |ui| {
                        egui::Frame::new().fill(BG).inner_margin(5).show(ui, |ui| {
                        ui.set_min_width(nav);
                        ui.set_max_width(nav);
                        egui::ScrollArea::vertical().id_salt("ps-navigation").max_height(h - 10.).auto_shrink([false; 2]).show(ui, |ui| {
                            ui.small(RichText::new("ENGINE").color(DIM).strong());
                            for page in PAGES {
                                let button = egui::Button::new(RichText::new(page.label()).size(14.))
                                    .truncate().min_size(egui::vec2(ui.available_width(), 27.))
                                    .fill(if page == state.page { BLUE } else { C::TRANSPARENT });
                                if ui.add(button).clicked() {
                                    state.page = page;
                                    state.filter = "All";
                                    state.search.clear();
                                }
                            }
                            ui.add_space(12.);
                            ui.separator();
                            ui.small("Project defaults");
                            ui.small("Apply saves changes to this project.");
                            if state.draft != state.saved {
                                ui.colored_label(egui::Color32::from_rgb(239, 181, 85), "Unapplied changes");
                            }
                        });
                        });
                    });
                    ui.allocate_ui_with_layout(egui::vec2((w - nav - 23.).max(240.), h), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.horizontal(|ui| {
                            ui.toggle_value(&mut state.show_keys, "Keys").on_hover_text("Show a Copy button beside each setting for its native key.");
                            let wide = ui.available_width() > 490.;
                            let controls = if wide { 228. } else { 132. };
                            let search = ui.add(egui::TextEdit::singleline(&mut state.search)
                                .hint_text(format!("Search {}...", state.page.label()))
                                .desired_width((ui.available_width() - controls - 32.).max(65.)));
                            if search.changed() { state.filter = "All"; }
                            if !state.search.is_empty() && ui.small_button("×").on_hover_text("Clear search").clicked() {
                                state.search.clear();
                            }
                            ui.menu_button("⚙", |ui| {
                                if ui.button("Reset this page").clicked() {
                                    state.draft.merge(Defaults::default(), state.page);
                                    ui.close_menu();
                                }
                                if ui.button("Reset all").clicked() {
                                    state.draft = Defaults::default();
                                    ui.close_menu();
                                }
                            });
                            if ui.button(if wide { "Import All..." } else { "Import" }).on_hover_text("Import all project defaults").clicked() {
                                action = Some((true, None));
                            }
                            if ui.button(if wide { "Export All..." } else { "Export" }).on_hover_text("Export all project defaults").clicked() {
                                action = Some((false, None));
                            }
                        });
                        if state.page == PageKind::Rendering {
                            ui.horizontal_wrapped(|ui| {
                                for (name, group) in [
                                    ("All", "All"), ("Viewport", "Default Viewport"),
                                    ("Postprocessing", "Default Postprocessing"),
                                ] {
                                    let r = ui.selectable_label(state.filter == group, name);
                                    if group == "Default Postprocessing" { record(ui, "ps-post-tab", &r); }
                                    if r.clicked() {
                                        state.filter = group;
                                        state.search.clear();
                                    }
                                }
                            });
                        }
                        egui::Frame::new().fill(BG).inner_margin(6).show(ui, |ui| {
                            egui::ScrollArea::vertical().id_salt(("ps-page", state.page.label(), state.filter, !state.search.is_empty())).auto_shrink([false; 2])
                                .max_height((h - 66.).max(120.)).show(ui, |ui| {
                                ui.heading(RichText::new(state.page.label()).size(22.));
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(if state.page == PageKind::Rendering { "Native desktop  ·  Linear HDR" } else { "Project settings" }).color(DIM));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.button("Export...").clicked() { action = Some((false, Some(state.page))); }
                                        if ui.button("Import...").clicked() { action = Some((true, Some(state.page))); }
                                    });
                                });
                                ui.add_space(8.);
                                ui.label(RichText::new(format!("Project defaults are saved in {FILE}.")).color(TEXT));
                                ui.add_space(7.);
                                ui.spacing_mut().item_spacing.y = 6.;
                                draw_page(ui, state);
                            });
                        });
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let b = ui.add_enabled(state.draft != state.saved, egui::Button::new("Apply").fill(BLUE));
                    record(ui, "ps-test-apply", &b);
                    apply = b.clicked();
                    cancel = ui.button("Close").clicked();
                    if !state.message.is_empty() { ui.label(&state.message); }
                });
            });
        if let Some((import, page)) = action {
            #[cfg(windows)]
            let path = {
                let dialog = rfd::FileDialog::new()
                    .add_filter("Rust3D Project Settings", &["json"])
                    .set_directory(&self.project.root)
                    .set_file_name("rust3d-settings.json");
                if import { dialog.pick_file() } else { dialog.save_file() }
            };
            #[cfg(not(windows))]
            let path = Some(self.project.root.join("rust3d-settings.json"));
            if let Some(path) = path {
                let result = if import {
                    File::open(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(Defaults::read)
                        .map(|values| {
                            if let Some(page) = page {
                                state.draft.merge(values, page);
                            } else {
                                state.draft = values;
                            }
                        })
                } else {
                    // Section exports use the same validated schema; non-page values use defaults.
                    let mut values = state.draft.clone();
                    if let Some(page) = page {
                        values = Defaults::default();
                        values.merge(state.draft.clone(), page);
                    }
                    values.write(&path, false)
                };
                state.message = match result {
                    Ok(()) if import => "Imported into draft. Apply to save.".into(),
                    Ok(()) => "Settings exported.".into(),
                    Err(e) => format!("{e:#}"),
                };
            }
        }
        if apply {
            let values = state.draft.clone();
            match values.clone().write(&self.project.root.join(FILE), true) {
                Ok(()) => {
                    state.saved = values.clone();
                    state.message = "Project settings saved.".into();
                    self.apply_project_defaults(values);
                    if let Some(error) = &self.project_settings.lut_error {
                        self.project_settings.message = format!("Settings saved. {error}. Fix or clear the LUT and apply again.");
                    }
                }
                Err(e) => state.message = format!("{e:#}"),
            }
        }
        if !open || cancel {
            self.project_settings.open = false;
        }
    }
}

fn visible(query: &str, label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    query.is_empty() || label.contains(query)
        || (query == "aa" && label.contains("anti-aliasing"))
        || (query == "reflections" && label.contains("ssr"))
}

fn section(ui: &mut egui::Ui, name: &str, expanded: bool) -> bool {
    let id = ui.make_persistent_id(("settings-section", name));
    let mut open = expanded || ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.), if expanded { Sense::hover() } else { Sense::click() });
    let fill = if r.hovered() {
        C::from_gray(56)
    } else {
        C::from_gray(46)
    };
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    ui.painter().rect_filled(rect, 0., fill);
    let point = rect.left_center() + egui::vec2(9., 0.);
    let [a, b, c] = if open {
        [
            egui::vec2(-4., -2.),
            egui::vec2(4., -2.),
            egui::vec2(0., 3.),
        ]
    } else {
        [
            egui::vec2(-2., -4.),
            egui::vec2(-2., 4.),
            egui::vec2(3., 0.),
        ]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![point + a, point + b, point + c],
        DIM,
        Stroke::NONE,
    ));
    ui.painter().text(
        rect.left_center() + egui::vec2(22., 0.),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(12.),
        TEXT,
    );
    open
}

fn row(ui: &mut egui::Ui, label: &str, key: &str, keys: bool, widget: impl FnOnce(&mut egui::Ui)) {
    let outer_width = ui.available_width();
    egui::Frame::new()
        .fill(C::from_rgb(37, 37, 37))
        .stroke(Stroke::new(1_f32, C::from_rgb(28, 28, 28)))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            let width = (outer_width - 16.).max(180.);
            ui.set_width(width);
            ui.set_min_height(23.);
            ui.horizontal(|ui| {
                let name_width = width * 0.42;
                ui.allocate_ui_with_layout(
                    egui::vec2(name_width, 23.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(name_width);
                        ui.add_space(9.);
                        ui.add(egui::Label::new(RichText::new(label).size(12.)).truncate())
                            .on_hover_text(label);
                    },
                );
                ui.separator();
                let value_width = (ui.available_width() - if keys { 54. } else { 4. }).max(55.);
                ui.allocate_ui_with_layout(
                    egui::vec2(value_width, 23.),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(value_width);
                        ui.add_space(4.);
                        // Make unchecked controls visible against the dark row.
                        let widgets = &mut ui.visuals_mut().widgets;
                        widgets.inactive.bg_fill = C::from_gray(22);
                        widgets.inactive.weak_bg_fill = C::from_gray(22);
                        widgets.inactive.bg_stroke = Stroke::new(1., C::from_gray(98));
                        widget(ui);
                    },
                );
                if keys && !key.is_empty() && ui.small_button("Copy").on_hover_text(key).clicked() {
                    ui.ctx().copy_text(key.to_owned());
                }
            });
        });
}

fn draw_page(ui: &mut egui::Ui, state: &mut ProjectSettingsUi) {
    let query = state.search.trim().to_ascii_lowercase();
    let query = match query.as_str() {
        "fxaa" | "edge aa" => "spatial edge aa",
        "taa" | "msaa" | "msaa4" | "reprojected_taa" | "temporal aa" => "anti-aliasing method",
        "ssr" => "reflections",
        "ssgi" => "screen space gi",
        "dirt" => "lens dirt",
        other => other,
    };
    let filter = state.filter;
    let keys = state.show_keys;
    #[cfg(windows)]
    let root = state.root.clone();
    let mut last_section = None;
    let msaa4_supported = state.msaa4_supported;
    let v = &mut state.draft;

    // Build the header on the first matching row. A separate group index
    // had drifted out of sync and quietly hid matches like Spatial Edge AA.
    macro_rules! field {
        ($ui:expr, $group:literal, $name:literal, $key:literal, $body:expr) => {
            if (filter.is_empty() || filter == "All" || filter == $group)
                && (visible(query, $group) || visible(query, $name) || $key.contains(query))
            {
                let open = match last_section {
                    Some(($group, open)) => open,
                    _ => {
                        let open = section($ui, $group, !query.is_empty() || filter == $group);
                        last_section = Some(($group, open));
                        open
                    }
                };
                if open { row($ui, $name, $key, keys, $body); }
            }
        };
    }
    match state.page {
        PageKind::General => {
            field!(ui, "Viewport", "Realtime Viewport", "realtime", |ui| {
                ui.checkbox(&mut v.realtime, "");
            });
        }
        PageKind::Streaming => {
            field!(
                ui,
                "Visibility",
                "Draw Distance Limit",
                "draw_distance",
                |ui| {
                    let mut enabled = v.draw_distance.is_some();
                    if ui.checkbox(&mut enabled, "Override").changed() {
                        v.draw_distance = enabled.then_some(150.);
                    }
                    if let Some(distance) = &mut v.draw_distance {
                        ui.add(
                            egui::DragValue::new(distance)
                                .range(1. ..=100_000.)
                                .speed(1.)
                                .suffix(" m"),
                        );
                    }
                }
            );
            if matches!(last_section, Some((_, true))) {
                ui.small("Viewport only. Does not change movie export or stream assets.");
            }
        }
        PageKind::Rendering => {
            field!(
                ui,
                "Default Viewport",
                "Anti-Aliasing Method",
                "temporal_aa",
                |ui: &mut egui::Ui| {
                    let old = if v.msaa4 {2}else if v.temporal_aa && v.reprojected_taa{3}else{u8::from(v.temporal_aa)};
                    let mut aa = old;
                    egui::ComboBox::from_id_salt("ps-aa")
                        .selected_text(match aa {
                            2 if !msaa4_supported => "4× Hardware MSAA (unavailable)",
                            2 => "4× Hardware MSAA",
                            1 => "Temporal AA (stationary)",
                            3 => "Temporal AA (camera + animated objects, experimental)",
                            _ => "None",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut aa, 0, "None");
                            ui.selectable_value(&mut aa, 1, "Temporal AA (stationary)");
                            ui.selectable_value(&mut aa, 3, "Temporal AA (camera + animated objects, experimental)");
                            ui.add_enabled_ui(msaa4_supported, |ui| {
                                ui.selectable_value(&mut aa, 2, "4× Hardware MSAA");
                            });
                        });
                    if aa != old {
                        v.temporal_aa = aa == 1 || aa == 3;
                        v.reprojected_taa=aa==3;
                        v.msaa4 = aa == 2;
                        if v.temporal_aa {
                            v.occlusion = false;
                        }
                        if v.msaa4 {
                            v.edge_aa = false;
                            v.fxaa = false;
                        }
                    }
                }
            );
            field!(
                ui,
                "Default Viewport",
                "Spatial Edge AA",
                "edge_aa",
                |ui: &mut egui::Ui| {
                    ui.add_enabled_ui(!v.msaa4, |ui| {
                        super::workspace::spatial_aa_picker(ui, &mut v.edge_aa, &mut v.fxaa);
                    }).response.on_disabled_hover_text("Switch off hardware MSAA before using a spatial filter.");
                }
            );
            field!(
                ui,
                "Default Viewport",
                "Occlusion Culling",
                "occlusion",
                |ui: &mut egui::Ui| {
                    ui.add_enabled(
                        !v.temporal_aa,
                        egui::Checkbox::new(&mut v.occlusion, "Stationary"),
                    );
                }
            );
            field!(
                ui,
                "Default Viewport",
                "GPU Instancing (static meshes)",
                "gpu_instancing",
                |ui: &mut egui::Ui| {
                    ui.checkbox(&mut v.gpu_instancing, "Batch compatible meshes")
                        .on_hover_text("Viewport only. Actors remain individually editable.");
                }
            );
            field!(
                ui,
                "Default Viewport",
                "GPU Culling + Indirect Draws",
                "gpu_indirect",
                |ui: &mut egui::Ui| {
                    ui.add_enabled(v.gpu_instancing, egui::Checkbox::new(&mut v.gpu_indirect, "Experimental"))
                        .on_hover_text("GPU frustum and distance culling for repeated static meshes.")
                        .on_disabled_hover_text("Enable GPU Instancing first.");
                }
            );
            field!(
                ui,
                "Default Viewport",
                "Screen Percentage",
                "screen_percent",
                |ui: &mut egui::Ui| {
                    let mut enabled = v.screen_percent.is_some();
                    if ui.checkbox(&mut enabled, "Override").changed() {
                        v.screen_percent = enabled.then_some(100);
                    }
                    if let Some(percent) = &mut v.screen_percent {
                        ui.add(egui::DragValue::new(percent).range(25..=200).suffix("%"));
                    }
                }
            );
            field!(
                ui,
                "Default Viewport",
                "Field of View",
                "fov",
                |ui: &mut egui::Ui| {
                    ui.add(
                        egui::DragValue::new(&mut v.fov)
                            .range(5. ..=170.)
                            .speed(0.5)
                            .suffix("°"),
                    );
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "Filmic Tonemapping",
                "filmic",
                |ui: &mut egui::Ui| {
                    let r = ui.add_enabled(!v.aces_sdr, egui::Checkbox::without_text(&mut v.filmic))
                        .on_disabled_hover_text("Turn off ACES to use the legacy Filmic curve.");
                    record(ui, "ps-test-filmic", &r);
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "ACES 1.3 SDR (sRGB)",
                "aces_sdr",
                |ui: &mut egui::Ui| {
                    ui.checkbox(&mut v.aces_sdr, "")
                        .on_hover_text("Use the OCIO ACES SDR display transform instead of legacy Filmic.");
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "Exposure Compensation",
                "exposure",
                |ui: &mut egui::Ui| {
                    ui.add(
                        egui::DragValue::new(&mut v.exposure)
                            .range(-8. ..=8.)
                            .speed(0.05)
                            .suffix(" EV"),
                    );
                }
            );
            field!(
                ui, "Default Postprocessing", "Auto Exposure Strength", "auto_exposure",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.auto_exposure).range(0. ..=1.).speed(0.01));
                }
            );
            field!(
                ui, "Default Postprocessing", "Auto Exposure Min EV", "exposure_min_ev",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.exposure_min_ev).range(-8. ..=v.exposure_max_ev).speed(0.01));
                }
            );
            field!(
                ui, "Default Postprocessing", "Auto Exposure Max EV", "exposure_max_ev",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.exposure_max_ev).range(v.exposure_min_ev..=8.).speed(0.01));
                }
            );
            field!(
                ui, "Default Postprocessing", "Screen Space Reflections", "ssr",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.ssr).range(0. ..=1.).speed(0.01));
                }
            );
            field!(
                ui, "Default Postprocessing", "SSR Max Roughness", "ssr_max_roughness",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.ssr_max_roughness).range(0. ..=1.).speed(0.01));
                }
            );
            field!(ui, "Default Postprocessing", "Screen Space GI", "gi",
                |ui:&mut egui::Ui|{ui.add(egui::DragValue::new(&mut v.gi).range(0. ..=1.).speed(0.01));});
            field!(ui, "Default Postprocessing", "GI Radius (px)", "gi_radius",
                |ui:&mut egui::Ui|{ui.add(egui::DragValue::new(&mut v.gi_radius).range(1. ..=64.).speed(0.5));});
            field!(ui, "Default Postprocessing", "Spotlight Bounce (Experimental)", "spot_bounce",
                |ui:&mut egui::Ui|{ui.add(egui::DragValue::new(&mut v.spot_bounce).range(0. ..=1.).speed(0.01))
                    .on_hover_text("One shadow-casting spotlight. No baked room lighting. Approximate diffuse transport with limited occlusion.");});
            field!(ui, "Default Postprocessing", "Spotlight Bounce Reach (m)", "spot_bounce_reach",
                |ui:&mut egui::Ui|{ui.add(egui::DragValue::new(&mut v.spot_bounce_reach).range(1. ..=32.).speed(0.1))
                    .on_hover_text("Maximum reflected-light distance, limited by the spotlight range. Longer paths can cost more. Does not change direct light.");});
            field!(ui, "Default Postprocessing", "Second Spotlight Bounce", "spot_bounce_second",
                |ui:&mut egui::Ui|{ui.checkbox(&mut v.spot_bounce_second,"")
                    .on_hover_text("Relay diffuse light between spotlight-visible surfaces before it reaches the receiver. Requires Spotlight Bounce and no room bake.");});
            field!(ui, "Default Postprocessing", "Spotlight Bounce Dense Sources", "spot_bounce_dense_sources",
                |ui:&mut egui::Ui|{ui.checkbox(&mut v.spot_bounce_dense_sources,"")
                    .on_hover_text("Samples 64 instead of 16 light patches. Costs more GPU time. For cinematic SDR export use 4, 8 or 16 samples.");});
            field!(ui, "Default Postprocessing", "Spotlight Bounce Full Resolution", "spot_bounce_full_res",
                |ui:&mut egui::Ui|{ui.checkbox(&mut v.spot_bounce_full_res,"")
                    .on_hover_text("Off: half-resolution trace with geometry-aware reconstruction. On: full-resolution reference quality.");});
            field!(
                ui, "Default Postprocessing", "Lens Dirt (uses bloom)", "lens_dirt",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.lens_dirt).range(0. ..=2.).speed(0.01));
                }
            );
            field!(
                ui, "Default Postprocessing", "Outline Intensity", "outline",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.outline).range(0. ..=1.).speed(0.01));
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "Contrast",
                "contrast",
                |ui: &mut egui::Ui| {
                    ui.add(
                        egui::DragValue::new(&mut v.contrast)
                            .range(0.6..=1.6)
                            .speed(0.01),
                    );
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "Saturation",
                "saturation",
                |ui: &mut egui::Ui| {
                    ui.add(
                        egui::DragValue::new(&mut v.saturation)
                            .range(0. ..=1.5)
                            .speed(0.01),
                    );
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "Vignette",
                "vignette",
                |ui: &mut egui::Ui| {
                    ui.add(
                        egui::DragValue::new(&mut v.vignette)
                            .range(0. ..=1.)
                            .speed(0.01),
                    );
                }
            );
            field!(
                ui,
                "Default Postprocessing",
                "Film Grain",
                "film_grain",
                |ui: &mut egui::Ui| {
                    ui.add(
                        egui::DragValue::new(&mut v.film_grain)
                            .range(0. ..=1.)
                            .speed(0.01),
                    );
                }
            );
            field!(ui, "Default Postprocessing", "Sharpen", "sharpen",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.sharpen).range(0. ..=1.).speed(0.01))
                        .on_hover_text("Enhance local luminance detail without increasing saturation. Zero is off.");
                }
            );
            field!(ui, "Default Postprocessing", "White Balance Temperature", "temperature",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.temperature).range(-1. ..=1.).speed(0.01))
                        .on_hover_text("Positive warms the picture; negative cools it.");
                }
            );
            field!(ui, "Default Postprocessing", "White Balance Tint", "tint",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.tint).range(-1. ..=1.).speed(0.01))
                        .on_hover_text("Adjust the green to magenta balance.");
                }
            );
            field!(ui, "Default Postprocessing", "Display Gamma", "gamma",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.gamma).range(0.1..=4.).speed(0.01))
                        .on_hover_text("One is neutral. Applied after the tone curve.");
                }
            );
            field!(ui, "Default Postprocessing", "Chromatic Aberration", "chromatic_aberration",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.chromatic_aberration).range(0. ..=1.).speed(0.01))
                        .on_hover_text("Separate the red and blue channels near the lens edges.");
                }
            );
            field!(ui, "Default Postprocessing", "Chromatic Aberration Start", "chromatic_aberration_start",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.chromatic_aberration_start).range(0. ..=1.).speed(0.01))
                        .on_hover_text("Radial start of the effect. Set Chromatic Aberration above zero.");
                }
            );
            field!(ui, "Default Postprocessing", "Lens Distortion", "lens_distortion",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.lens_distortion).range(-1. ..=1.).speed(0.01))
                        .on_hover_text("Barrel or pincushion distortion around the picture centre.");
                }
            );
            field!(ui, "Default Postprocessing", "Bloom Intensity", "bloom",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.bloom).range(0. ..=2.).speed(0.01));
                }
            );
            field!(ui, "Default Postprocessing", "Bloom Threshold", "bloom_threshold",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.bloom_threshold).range(0. ..=16.).speed(0.05))
                        .on_hover_text("Minimum scene brightness for bloom, after exposure and before tonemapping.");
                }
            );
            field!(ui, "Default Postprocessing", "Lens Flare Intensity", "lens_flare",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.lens_flare).range(0. ..=1.).speed(0.01))
                        .on_hover_text("Screen-space lens ghosts from bright highlights. Zero turns the effect off.");
                }
            );
            field!(ui, "Default Postprocessing", "Lens Flare Threshold", "lens_flare_threshold",
                |ui: &mut egui::Ui| {
                    ui.add(egui::DragValue::new(&mut v.lens_flare_threshold).range(0. ..=16.).speed(0.05))
                        .on_hover_text("Minimum exposed HDR luminance for lens ghosts.");
                }
            );
            field!(ui, "Default Postprocessing", "Color LUT (.cube)", "color_lut",
                |ui: &mut egui::Ui| {
                    ui.horizontal(|ui| {
                        let shown = v.color_lut.as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "None (ACES 1.3 SDR)".into());
                        ui.label(RichText::new(shown).color(DIM));
                        #[cfg(windows)]
                        if ui.small_button("Browse...").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Cube LUT", &["cube"])
                                .set_directory(&root)
                                .pick_file()
                            {
                                v.color_lut = Some(path.strip_prefix(&root)
                                    .map(std::path::Path::to_path_buf)
                                    .unwrap_or(path));
                            }
                        }
                        if v.color_lut.is_some() && ui.small_button("Clear").clicked() {
                            v.color_lut = None;
                        }
                    });
                    ui.small("A .cube LUT replaces the ACES display LUT and grades the sRGB-encoded image. Paths are relative to the project.");
                }
            );
        }
    }
    if last_section.is_none() {
        ui.small("No matching settings on this page.");
        if ui.small_button("Show all settings on this page").clicked() {
            state.filter = "All";
            state.search.clear();
        }
    }
}

#[test]
fn color_lut_paths_stay_relative_to_the_project() {
    let mut values = Defaults { color_lut: Some("luts/film.cube".into()), ..Defaults::default() };
    assert!(values.validate().is_ok());
    for path in ["../outside.cube", "/outside.cube"] {
        values.color_lut = Some(path.into());
        assert!(values.validate().is_err(), "{path} must be rejected");
    }
}

#[test]
fn finish_defaults_round_trip_and_reset_without_changing_other_pages() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(FILE);
    let mut values = Defaults {
        sharpen: 0.52, gamma: 1.2, tint: -0.35, temperature: 0.8,
        chromatic_aberration: 0.2, chromatic_aberration_start: 0.7, lens_distortion: -0.1,
        ..Defaults::default()
    };
    values.write(&path, false)?;
    let saved = Defaults::read(File::open(&path)?)?;
    assert_eq!(saved, values);
    let mut grade = saved.display_grade();
    assert_eq!((grade.sharpen, grade.temperature, grade.tint, grade.gamma), (0.52, 0.8, -0.35, 1.2));
    assert_eq!((grade.chromatic_aberration, grade.chromatic_aberration_start, grade.lens_distortion), (0.2, 0.7, -0.1));
    let post = crate::project::PostProcessSettings { sharpen: Some(0.), ..Default::default() };
    grade = post.apply(grade);
    assert_eq!(grade.sharpen, 0.);
    assert_eq!(grade.gamma, 1.2);
    values.sharpen = 1.1;
    assert!(values.write(&path, true).is_err());
    assert_eq!(Defaults::read(File::open(&path)?)?, saved);
    let legacy = serde_json::to_value(Defaults::default())?;
    assert!(legacy.get("sharpen").is_none() && legacy.get("gamma").is_none());
    let reset = serde_json::from_value::<Defaults>(legacy)?;
    values.merge(reset, PageKind::Rendering);
    assert_eq!((values.sharpen, values.gamma, values.tint), (0., 1., 0.));
    Ok(())
}

#[test]
fn post_project_defaults_round_trip_and_allow_camera_overrides() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(FILE);
    let mut values = Defaults {
        auto_exposure: 0.65, exposure_min_ev: -1.5, exposure_max_ev: 3.,
        ssr: 0.5, ssr_max_roughness: 0.4, lens_dirt: 0.75, outline: 0.25,
        gi:0.4,gi_radius:24.,spot_bounce:0.35,spot_bounce_full_res:true,
        spot_bounce_dense_sources:true,
        spot_bounce_second:true,
        spot_bounce_reach:24.,
        ..Defaults::default()
    };
    values.write(&path, false)?;
    let saved = Defaults::read(File::open(&path)?)?;
    let grade = saved.display_grade();
    assert_eq!((grade.auto_exposure, grade.exposure_min_ev, grade.exposure_max_ev), (0.65, -1.5, 3.));
    assert_eq!((grade.ssr, grade.ssr_max_roughness, grade.lens_dirt, grade.outline), (0.5, 0.4, 0.75, 0.25));
    assert_eq!((grade.gi,grade.gi_radius,grade.spot_bounce),(0.4,24.,0.35));assert!(grade.spot_bounce_full_res);
    assert!(grade.spot_bounce_dense_sources);
    assert!(grade.spot_bounce_second);
    assert_eq!(grade.spot_bounce_reach,24.);
    let legacy=serde_json::to_value(Defaults::default())?;
    assert!(legacy.get("spot_bounce").is_none() && legacy.get("gi").is_none() && legacy.get("spot_bounce_full_res").is_none());
    assert!(legacy.get("spot_bounce_dense_sources").is_none());
    assert!(legacy.get("spot_bounce_second").is_none());
    assert!(legacy.get("spot_bounce_reach").is_none());
    assert_eq!(serde_json::from_value::<Defaults>(legacy.clone())?.display_grade().spot_bounce_reach,8.);
    values.spot_bounce_reach = 33.;
    assert!(values.validate().is_err());
    values.spot_bounce_reach = 24.;
    assert_eq!(serde_json::from_value::<Defaults>(legacy)?.display_grade().spot_bounce,0.);
    let camera = crate::project::PostProcessSettings { ssr: Some(0.),spot_bounce:Some(0.),spot_bounce_dense_sources:Some(false),spot_bounce_second:Some(false), ..Default::default() };
    let overridden = camera.apply(grade);
    assert!(!overridden.spot_bounce_dense_sources && overridden.spot_bounce_full_res);
    assert!(!overridden.spot_bounce_second && overridden.spot_bounce_full_res);
    assert_eq!((overridden.ssr, overridden.lens_dirt), (0., 0.75));
    assert_eq!(overridden.spot_bounce,0.);
    values.exposure_min_ev = 4.;
    assert!(values.write(&path, true).is_err());
    assert_eq!(Defaults::read(File::open(path)?)?, saved);
    Ok(())
}

#[test]
fn moving_camera_taa_preference_round_trips_and_is_opt_in() -> Result<()> {
    let legacy=serde_json::to_value(Defaults::default())?;
    assert!(legacy.get("reprojected_taa").is_none());
    let mut saved:Defaults=serde_json::from_value(legacy)?;
    assert!(!saved.reprojected_taa);
    saved.reprojected_taa=true;
    assert!(saved.validate().is_err());
    saved.temporal_aa=true;
    let dir=tempfile::tempdir()?;
    let path=dir.path().join(FILE);
    saved.write(&path,false)?;
    assert_eq!(Defaults::read(File::open(path)?)?,saved);
    Ok(())
}

#[test]
fn viewport_msaa_default_round_trips_and_rejects_conflicting_aa() -> Result<()> {
    let mut values = Defaults { msaa4: true, ..Defaults::default() };
    let folder = tempfile::tempdir()?;
    let path = folder.path().join(FILE);
    values.write(&path, false)?;
    assert!(Defaults::read(File::open(path)?)?.msaa4);
    let old: Defaults = serde_json::from_value(serde_json::to_value(Defaults::default())?)?;
    assert!(!old.msaa4);
    values.temporal_aa = true;
    assert!(values.validate().is_err());
    values.temporal_aa = false;
    values.fxaa = true;
    assert!(values.validate().is_err());
    Ok(())
}

#[test]
fn legacy_project_settings_default_new_fields_and_corrupt_settings_are_not_replaced() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join(FILE);
    let mut legacy = serde_json::to_value(Defaults::default())?;
    for key in ["msaa4", "auto_exposure", "exposure_min_ev", "exposure_max_ev", "ssr",
                "ssr_max_roughness", "lens_dirt", "outline", "edge_aa", "fxaa", "bloom"] {
        legacy.as_object_mut().unwrap().remove(key);
    }
    let legacy = serde_json::to_vec(&legacy)?;
    std::fs::write(&path, &legacy)?;
    assert_eq!(Defaults::read(File::open(&path)?)?, Defaults::default());
    assert_eq!(std::fs::read(&path)?, legacy);
    std::fs::write(&path, b"{unreadable")?;
    assert!(Defaults::default().write(&path, true).is_err());
    assert_eq!(std::fs::read(&path)?, b"{unreadable");
    Ok(())
}

#[test]
fn settings_file_validation_and_section_merge_do_not_clobber_other_defaults() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(FILE);
    let values = Defaults {
        filmic: true,
        aces_sdr: true,
        vignette: 0.5,
        film_grain: 0.2,
        bloom: 0.65,
        bloom_threshold: 1.6,
        lens_flare: 0.35,
        lens_flare_threshold: 3.1,
        draw_distance: Some(250.),
        ..Defaults::default()
    };
    values.write(&path, false)?;
    assert_eq!(Defaults::read(File::open(&path)?)?, values.clone());
    assert!(Defaults::default().write(&path, false).is_err());
    let mut state = Defaults {
        draw_distance: Some(99.),
        realtime: false,
        ..Defaults::default()
    };
    state.merge(values.clone(), PageKind::Rendering);
    assert!(state.filmic && state.aces_sdr);
    assert_eq!((state.vignette, state.film_grain), (0.5, 0.2));
    assert_eq!((state.bloom, state.bloom_threshold), (0.65, 1.6));
    assert_eq!((state.lens_flare, state.lens_flare_threshold), (0.35, 3.1));
    let mut legacy = serde_json::to_value(&values)?;
    legacy.as_object_mut().unwrap().remove("aces_sdr");
    legacy.as_object_mut().unwrap().remove("vignette");
    legacy.as_object_mut().unwrap().remove("film_grain");
    legacy.as_object_mut().unwrap().remove("bloom");
    legacy.as_object_mut().unwrap().remove("bloom_threshold");
    legacy.as_object_mut().unwrap().remove("lens_flare");
    legacy.as_object_mut().unwrap().remove("lens_flare_threshold");
    let legacy: Defaults = serde_json::from_value(legacy)?;
    assert!(legacy.filmic && !legacy.aces_sdr);
    assert_eq!((legacy.vignette, legacy.film_grain), (0., 0.));
    assert_eq!((legacy.bloom, legacy.bloom_threshold), (0., 1.));
    assert_eq!((legacy.lens_flare, legacy.lens_flare_threshold), (0., 2.));
    assert_eq!(state.draw_distance, Some(99.));
    assert!(!state.realtime);
    state.temporal_aa = true;
    state.occlusion = true;
    assert!(state.write(&path, true).is_err());
    assert_eq!(Defaults::read(File::open(&path)?)?, values);
    Ok(())
}

fn record(_ui: &egui::Ui, _id: &'static str, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_id), _r.rect));
}

#[cfg(test)]
#[test]
fn gpu_instancing_viewport_preference_is_opt_in_and_round_trips() -> Result<()> {
    let mut legacy = serde_json::to_value(Defaults::default())?;
    assert!(legacy.get("gpu_instancing").is_none());
    assert!(!serde_json::from_value::<Defaults>(legacy.clone())?.gpu_instancing);
    assert!(legacy.get("gpu_indirect").is_none());
    assert!(!serde_json::from_value::<Defaults>(legacy.clone())?.gpu_indirect);
    legacy["gpu_instancing"] = true.into();
    legacy["gpu_indirect"] = true.into();
    let saved: Defaults = serde_json::from_value(legacy)?;
    assert!(saved.gpu_instancing && saved.gpu_indirect);
    assert_eq!(serde_json::from_slice::<Defaults>(&serde_json::to_vec(&saved)?)?, saved);
    Ok(())
}

#[cfg(test)]
pub(super) fn save_test_lut_settings(root: &Path) -> Result<()> {
    Defaults { color_lut: Some("look.cube".into()), ..Defaults::default() }
        .write(&root.join(FILE), false)
}
