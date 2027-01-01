use super::{Editor, ERROR};
use crate::{
    project::{Actor, SceneActor},
    sequence::{Sequence, DEFAULT_LAST_FRAME, MAX_LAST_FRAME, RATES},
    viewport::{GpuMesh, Instance, OrbitCamera, ViewConfig, Viewport, EXPORT_SAMPLE_COUNTS},
};
use anyhow::{anyhow, ensure, Context, Result};
use eframe::egui;
use glam::Mat4;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

#[path = "movie_encoder.rs"]
mod encoder;
#[path = "movie_spatial_aa.rs"]
mod spatial_aa;
#[path = "movie_captions.rs"]
mod captions;
#[path = "movie_checkpoint.rs"]
mod checkpoint;
#[path = "movie_storage.rs"]
mod storage;
#[path = "movie_widget_overlay.rs"]
mod widget_overlay;
#[path = "movie_velocity_timing.rs"]
mod velocity_timing;
#[path = "movie_proof.rs"]
mod proof;
#[path = "movie_report.rs"]
mod report;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ShutterTiming {
    Open,
    #[default]
    Center,
    Close,
}

impl ShutterTiming {
    const ALL: [Self; 3] = [Self::Open, Self::Center, Self::Close];

    fn label(self) -> &'static str {
        match self {
            Self::Open => "Frame Open",
            Self::Center => "Frame Center",
            Self::Close => "Frame Close",
        }
    }

    fn is_center(&self) -> bool {
        *self == Self::Center
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum MotionBlurMode {
    #[default]
    Sampled,
    Velocity,
}

impl MotionBlurMode {
    fn is_sampled(&self) -> bool { *self == Self::Sampled }
    fn label(self) -> &'static str {
        match self {
            Self::Sampled => "Sampled shutter",
            Self::Velocity => "Fast motion vectors",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Shutter {
    #[serde(default, skip_serializing_if = "MotionBlurMode::is_sampled")]
    mode: MotionBlurMode,
    angle: f32,
    samples: u32,
    #[serde(default, skip_serializing_if = "ShutterTiming::is_center")]
    timing: ShutterTiming,
    #[serde(default, skip_serializing_if = "use_authored_shutter")]
    override_camera: bool,
}

fn use_authored_shutter(override_camera: &bool) -> bool { !*override_camera }

impl Default for Shutter {
    fn default() -> Self {
        Self {
            mode: MotionBlurMode::Sampled,
            angle: 180.,
            samples: 1,
            timing: ShutterTiming::Center,
            override_camera: false,
        }
    }
}

impl Shutter {
    fn vector_mode(self) -> bool {
        self.mode == MotionBlurMode::Velocity
    }

    fn for_camera(mut self, settings: Option<crate::project::CameraSettings>) -> Self {
        if !self.override_camera {
            if let Some(camera) = settings {
                self.angle = if camera.motion_blur {
                    camera.shutter_angle_deg.clamp(0., 360.)
                } else { 0. };
            }
        }
        // Choosing where the shutter angle comes from must not change edge AA.
        // At 0°, preserve_export_coverage jitters the same pose for every sample.
        self
    }

    fn vector_exposure(
        self, sequence: &Sequence, frame: u32, shot: Option<crate::sequence::ShotTime>,
    ) -> Option<(f32, f32, f32)> {
        if self.angle <= 0. || !self.angle.is_finite() { return None; }
        let (reference, first, last, speed) = if let Some(shot) = shot {
            // An edit boundary can also reuse the same camera and retime.
            // Never blur that first incoming frame against the prior span.
            if (shot.subframe - shot.begin).abs() < 1e-7 { return None; }
            (shot.subframe, shot.begin, shot.end, shot.speed)
        } else {
            if sequence.camera_cuts().contains_key(&frame) { return None; }
            let first = sequence.camera_cuts().range(..=frame).next_back().map_or(0, |(&f,_)| f);
            let last = sequence.camera_cuts().range(frame.saturating_add(1)..).next()
                .map_or(f64::from(sequence.last_frame()), |(&f,_)| f64::from(f) - 0.001);
            (f64::from(frame), f64::from(first), last, 1.)
        };
        let length = f64::from(self.angle) / 360. * speed;
        let (before, after) = match self.timing {
            ShutterTiming::Open => (0., length),
            ShutterTiming::Center => (length * 0.5, length * 0.5),
            ShutterTiming::Close => (length, 0.),
        };
        let window = velocity_timing::for_bounds(reference, first, last, before, after)?;
        let to_source = |t| shot.map_or(t, |item| item.source_sample(f64::from(t)));
        let (open, close) = (to_source(window.open), to_source(window.close));
        (close > open).then_some((open, close, open + (close - open) * 0.5))
    }

    fn times(self, sequence: &Sequence, frame: u32) -> ([f32; 16], usize) {
        self.times_in(sequence, frame, 0, sequence.last_frame())
    }

    /// The shutter angle is in edit time. Transform that interval into
    /// source time, then clip against the selected nested span and camera.
    fn edit_times(self, shot: crate::sequence::ShotTime) -> ([f32; 16], usize) {
        let mut times = [shot.source_sample(shot.subframe); 16];
        let n = (self.samples as usize).min(16);
        if self.angle == 0. || n == 1 {
            return (times, 1);
        }
        let exposure = f64::from(self.angle) / 360. * shot.speed;
        let (before, after) = match self.timing {
            ShutterTiming::Open => (0., exposure),
            ShutterTiming::Center => (exposure * 0.5, exposure * 0.5),
            ShutterTiming::Close => (exposure, 0.),
        };
        let open = (shot.subframe - before).max(shot.begin);
        let close = (shot.subframe + after).min(shot.end);
        if close <= open {
            return (times, 1);
        }
        for (i, t) in times[..n].iter_mut().enumerate() {
            *t = shot.source_sample(open + (close - open) * (i as f64 + 0.5) / n as f64);
        }
        (times, n)
    }

    fn times_in(self, sequence: &Sequence, frame: u32, first: u32, last: u32) -> ([f32; 16], usize) {
        let mut times = [frame as f32; 16];
        let n = (self.samples as usize).min(16);
        if self.angle == 0. || n == 1 {
            return (times, 1);
        }
        let start = sequence
            .camera_cuts()
            .range(..=frame)
            .next_back()
            .map_or(first, |(&f, _)| f.max(first));
        let end = sequence
            .camera_cuts()
            .range((frame + 1)..)
            .next()
            .map_or(last, |(&f, _)| f.min(last));
        // Choose the exposure window relative to the output frame, then trim it
        // against sequence and shot boundaries, not the requested export range.
        let exposure = self.angle / 360.;
        let (before, after) = match self.timing {
            ShutterTiming::Open => (0., exposure),
            ShutterTiming::Center => (exposure * 0.5, exposure * 0.5),
            ShutterTiming::Close => (exposure, 0.),
        };
        let open = (frame as f32 - before).max(start as f32);
        let close = (frame as f32 + after).min(end as f32);
        if close <= open {
            return (times, 1);
        }
        for (i, t) in times[..n].iter_mut().enumerate() {
            *t = open + (close - open) * (i as f32 + 0.5) / n as f32;
        }
        (times, n)
    }
}

#[cfg(test)]
#[test]
fn shutter_mode_round_trips_and_old_presets_stay_sampled() {
    let old: Shutter = serde_json::from_str(r#"{"angle":180,"samples":4}"#).unwrap();
    assert_eq!(old.mode, MotionBlurMode::Sampled);
    assert_eq!(old.samples, 4);
    assert!(!old.override_camera);
    assert!(serde_json::to_value(old).unwrap().get("mode").is_none());
    assert!(serde_json::to_value(old).unwrap().get("override_camera").is_none());
    let fast = Shutter { mode: MotionBlurMode::Velocity, override_camera: true, ..old };
    let saved = serde_json::to_string(&fast).unwrap();
    assert_eq!(serde_json::from_str::<Shutter>(&saved).unwrap(), fast);
}

#[cfg(test)]
#[test]
fn camera_shutter_cannot_cancel_edge_samples_or_promote_sampled_blur() {
    use crate::project::SceneActorKind;
    let SceneActor::CineCamera(camera) = SceneActorKind::CineCamera.settings() else { unreachable!() };
    let shutter = Shutter { samples: 8, angle: 90., ..Shutter::default() };
    assert!(!camera.motion_blur);
    assert_eq!(shutter.for_camera(None), shutter);
    let frozen = shutter.for_camera(Some(camera));
    assert_eq!(frozen.angle, 0.);
    assert_eq!(frozen.samples, 8);

    let authored = crate::project::CameraSettings { motion_blur: true, shutter_angle_deg: 240., ..camera };
    let single = Shutter { samples: 1, ..shutter }.for_camera(Some(authored));
    assert_eq!(single.angle, 240.);
    assert_eq!(single.samples, 1);
    let override_shot = Shutter { override_camera: true, ..shutter };
    assert_eq!(override_shot.for_camera(Some(authored)), override_shot);
}

// Do not repeat or extend the exposure at a cut, trim, or zero-degree
// shutter. Reuse the exact source pose with distinct subpixel samples instead.
fn preserve_export_coverage(
    (times, count): ([f32; 16], usize),
    requested: u32,
) -> ([f32; 16], usize) {
    if count == 1 && EXPORT_SAMPLE_COUNTS.contains(&requested) {
        ([times[0]; 16], (requested as usize).min(16))
    } else {
        (times, count)
    }
}

#[cfg(test)]
#[test]
fn export_keeps_spatial_samples_without_crossing_cut_or_trim() {
    assert_eq!(preserve_export_coverage(([8.; 16], 1), 4), ([8.; 16], 4));
    assert_eq!(preserve_export_coverage(([8.; 16], 1), 16), ([8.; 16], 16));
    assert_eq!(preserve_export_coverage(([8.; 16], 1), 1), ([8.; 16], 1));
    assert_eq!(preserve_export_coverage(([8.; 16], 1), 99), ([8.; 16], 1));
    let motion = ([7.75, 8.25, 8., 8., 8., 8., 8., 8., 8., 8., 8., 8., 8., 8., 8., 8.], 2);
    assert_eq!(preserve_export_coverage(motion, 2), motion);
}

const SIZES: [([u32; 2], &str); 4] = [
    ([1280, 720], "1280 × 720 (HD)"),
    ([1920, 1080], "1920 × 1080 (Full HD)"),
    ([720, 1280], "720 x 1280 (Vertical 9:16)"),
    ([1080, 1920], "1080 x 1920 (Vertical 9:16)"),
];

const CUSTOM_SIZE: usize = SIZES.len();
const MAX_OUTPUT_AXIS: u32 = 2048;

fn valid_output_size(size: [u32; 2]) -> bool {
    size.into_iter().all(|v| (2..=MAX_OUTPUT_AXIS).contains(&v) && v % 2 == 0)
}

fn check_export_msaa(requested: bool, supported: bool) -> Result<()> {
    ensure!(!requested || supported,
        "4× hardware MSAA is not supported on this graphics adapter. Turn it off or switch adapters.");
    Ok(())
}

const PRESET_FILE: &str = ".rust3d-movie-presets.json";
const MAX_PRESETS: usize = 16;
const MAX_PRESET_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RenderPreset {
    size: [u32; 2],
    shutter: Shutter,
    #[serde(default)]
    supersample: bool,
    #[serde(default)]
    hardware_msaa: bool,
    #[serde(default)]
    cinematic_shadows: bool,
    #[serde(default)]
    ambient_occlusion: bool,
    #[serde(default)]
    widget_overlay: bool,
}

impl RenderPreset {
    fn valid(self) -> bool {
        valid_output_size(self.size)
            && EXPORT_SAMPLE_COUNTS.contains(&self.shutter.samples)
            && (0. ..=360.).contains(&self.shutter.angle)
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
struct RenderPresets(BTreeMap<String, RenderPreset>);

fn valid_preset_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.trim() == name && !name.chars().any(char::is_control)
}

impl RenderPresets {
    fn load(root: &Path) -> Result<Self> {
        let file = match std::fs::File::open(root.join(PRESET_FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        ensure!(file.metadata()?.is_file(), "Preset storage is not a file");
        let mut bytes = Vec::new();
        file.take(MAX_PRESET_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_PRESET_BYTES, "Preset file is too large");
        let presets: Self = serde_json::from_slice(&bytes)?;
        ensure!(
            presets.0.len() <= MAX_PRESETS
                && presets.0.iter().all(|(name, preset)| valid_preset_name(name) && preset.valid()),
            "Invalid MP4 export presets"
        );
        Ok(presets)
    }

    fn store(root: &Path, name: &str, preset: RenderPreset, replace: bool) -> Result<Self> {
        ensure!(valid_preset_name(name), "Enter a preset name (1–64 bytes)");
        ensure!(preset.valid(), "Invalid resolution or motion blur settings");
        let mut presets = Self::load(root)?;
        if replace {
            ensure!(presets.0.contains_key(name), "Select an existing preset to update");
        } else {
            ensure!(!presets.0.contains_key(name), "Name already in use. Use Update Preset to replace it.");
            ensure!(presets.0.len() < MAX_PRESETS, "A project can have up to {MAX_PRESETS} presets");
        }
        presets.0.insert(name.to_owned(), preset);
        let mut staged = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer_pretty(staged.as_file_mut(), &presets)?;
        staged.write_all(b"\n")?;
        staged.as_file().sync_all()?;
        staged.persist(root.join(PRESET_FILE))?;
        Ok(presets)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExportFormat {
    #[default]
    Mp4,
    PngSequence,
    ExrSequence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExrBeauty {
    #[default]
    DisplayGraded,
    SceneLinear,
    SceneLinearAlpha,
}

impl ExrBeauty {
    fn label(self) -> &'static str {
        match self {
            Self::DisplayGraded => "Display-graded (legacy)",
            Self::SceneLinear => "Scene-linear HDR",
            Self::SceneLinearAlpha => "Scene-linear HDR + transparent background",
        }
    }
}

fn exr_beauty_picker(ui: &mut egui::Ui, id: &'static str, aov: &mut AovPasses) {
    ui.horizontal_wrapped(|ui| {
        export_field(ui, "EXR Beauty");
        ui.add_enabled_ui(aov.beauty, |ui| {
            egui::ComboBox::from_id_salt(id).selected_text(aov.beauty_mode.label()).show_ui(ui, |ui| {
                for mode in [ExrBeauty::DisplayGraded, ExrBeauty::SceneLinear, ExrBeauty::SceneLinearAlpha] {
                    ui.selectable_value(&mut aov.beauty_mode, mode, mode.label());
                }
            });
        });
    });
    if aov.beauty && aov.beauty_mode != ExrBeauty::DisplayGraded {
        ui.weak("Keeps HDR lighting and manual exposure. Bypasses display effects; use Sampled shutter.");
        if aov.beauty_mode == ExrBeauty::SceneLinearAlpha {
            ui.weak("Premultiplied RGBA; sky and fog omitted, environment lighting retained.");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct AovPasses {
    beauty: bool,
    beauty_mode: ExrBeauty,
    depth: bool,
    normals: bool,
    object_id: bool,
    motion_vectors: bool,
    half_float: bool,
}

impl Default for AovPasses {
    fn default() -> Self {
        Self {
            beauty: true,
            beauty_mode: ExrBeauty::DisplayGraded,
            depth: true,
            normals: true,
            object_id: false,
            motion_vectors: true,
            half_float: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum MrqJobStatus {
    #[default]
    Pending,
    Running,
    Completed,
    Failed,
    Canceled,
    Interrupted,
    Partial,
}

impl MrqJobStatus {
    fn from_failure(error: &anyhow::Error) -> Self {
        if error.is::<ExportCancelled>() { Self::Canceled }
        else if error.is::<PartialSequencePublication>() { Self::Partial }
        else { Self::Failed }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Running => "Running",
            Self::Completed => "Done",
            Self::Failed => "Failed",
            Self::Canceled => "Canceled",
            Self::Interrupted => "Interrupted",
            Self::Partial => "Partial output",
        }
    }
}

#[derive(Debug)]
struct ExportCancelled;
impl std::fmt::Display for ExportCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Export canceled")
    }
}
impl std::error::Error for ExportCancelled {}

#[derive(Debug)]
struct PartialSequencePublication(std::path::PathBuf);
impl std::fmt::Display for PartialSequencePublication {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Some frames could not be cleaned up in {}", self.0.display())
    }
}
impl std::error::Error for PartialSequencePublication {}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct MrqQueueItem {
    label: String,
    output: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    caption_srt: String,
    format: ExportFormat,
    size: [u32; 2],
    first: u32,
    last: u32,
    shutter: Shutter,
    supersample: bool,
    hardware_msaa: bool,
    cinematic_shadows: bool,
    ambient_occlusion: bool,
    widget_overlay: bool,
    shot_edit: bool,
    aov: AovPasses,
    status: MrqJobStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_report: Option<report::Report>,
}

impl Default for MrqQueueItem {
    fn default() -> Self {
        Self {
            label: "Shot_1".into(),
            output: "Shot_1.mp4".into(),
            caption_srt: String::new(),
            format: ExportFormat::Mp4,
            size: [1920, 1080],
            first: 0,
            last: DEFAULT_LAST_FRAME,
            shutter: Shutter::default(),
            supersample: false,
            hardware_msaa: false,
            cinematic_shadows: false,
            ambient_occlusion: false,
            widget_overlay: false,
            shot_edit: false,
            aov: AovPasses::default(),
            status: MrqJobStatus::Pending,
            error: None,
            last_report: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct MrqQueueFile {
    version: u32,
    jobs: Vec<MrqQueueItem>,
}

impl MrqQueueFile {
    fn load(path: &Path) -> Result<Self> {
        let data = std::fs::read(path)?;
        let mut queue: Self = serde_json::from_slice(&data)?;
        ensure!(queue.version <= 1, "Unsupported render queue version {}", queue.version);
        for job in &mut queue.jobs {
            if job.status == MrqJobStatus::Running {
                job.status = MrqJobStatus::Interrupted;
                job.error = Some("The previous render did not report completion. Check the destination before retrying.".into());
                if let Some(report) = &mut job.last_report { report.interrupt(); }
            }
        }
        Ok(queue)
    }

    fn save(&self, path: &Path) -> Result<()> {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(staged.as_file_mut(), self)?;
        staged.as_file_mut().write_all(b"
")?;
        staged.as_file().sync_all()?;
        staged.persist(path).context("Save queue without truncating the old file")?;
        Ok(())
    }

    fn retry(&mut self, index: usize, root: &Path, sequence: &Sequence) -> Result<()> {
        let job = self.jobs.get_mut(index).context("Missing queue job")?;
        ensure!(matches!(job.status, MrqJobStatus::Failed | MrqJobStatus::Canceled
            | MrqJobStatus::Interrupted | MrqJobStatus::Partial), "Only unsuccessful jobs can be retried");
        Options::from_mrq_item(root, job)?.preflight(sequence)?;
        job.status = MrqJobStatus::Pending;
        job.error = None;
        Ok(())
    }

    fn fail(&mut self, index: usize, error: &anyhow::Error) {
        if let Some(job) = self.jobs.get_mut(index) {
            job.status = MrqJobStatus::from_failure(error);
            job.error = Some(format!("{error:#}"));
        }
    }
}

pub(in crate::editor) struct MovieUi {
    open: bool,
    destination: String,
    caption_srt: String,
    frame_folder: String,
    exr_folder: String,
    format: ExportFormat,
    size: usize,
    custom_size: [u32; 2],
    first: u32,
    last: u32,
    shutter: Shutter,
    aov: AovPasses,
    error: Option<String>,
    job: Option<MovieJob>,
    proof_job: Option<proof::Job>,
    proof_image: Option<proof::Image>,
    proof_error: Option<String>,
    last_report: Option<report::Report>,
    queue: MrqQueueFile,
    active_queue_index: Option<usize>,
    queue_edit: Option<(usize, MrqQueueItem)>,
    queue_notice: Option<(bool, String)>,
    presets: RenderPresets,
    preset_name: String,
    supersample: bool,
    hardware_msaa: bool,
    cinematic_shadows: bool,
    ambient_occlusion: bool,
    widget_overlay: bool,
    preset_notice: Option<(bool, String)>,
    shot_edit: bool,
    source_range: Option<(u32, u32)>,
}

impl MovieUi {
    pub(in crate::editor) fn is_open(&self) -> bool {
        self.open
    }

    fn output_size(&self) -> [u32; 2] {
        SIZES.get(self.size).map_or(self.custom_size, |entry| entry.0)
    }

    fn options(&self, root: &Path) -> Result<Options> {
        let mut opts = Options::for_format(
            root,
            match self.format {
                ExportFormat::Mp4 => &self.destination,
                ExportFormat::PngSequence => &self.frame_folder,
                ExportFormat::ExrSequence => &self.exr_folder,
            },
            self.output_size(),
            self.first,
            self.last,
            self.format,
        )?;
        opts.shutter = self.shutter;
        opts.supersample = self.supersample;
        opts.hardware_msaa = self.hardware_msaa;
        opts.cinematic_shadows = self.cinematic_shadows;
        opts.ambient_occlusion = self.ambient_occlusion;
        opts.widget_overlay = self.widget_overlay;
        opts.shot_edit = self.shot_edit;
        opts.aov = self.aov;
        if self.format == ExportFormat::Mp4 {
            opts.caption_srt = captions::path(root, &self.caption_srt)?;
        }
        Ok(opts)
    }

    fn queue_item_from_current(&self) -> MrqQueueItem {
        let output = match self.format {
            ExportFormat::Mp4 => self.destination.clone(),
            ExportFormat::PngSequence => self.frame_folder.clone(),
            ExportFormat::ExrSequence => self.exr_folder.clone(),
        };
        let label = format!("Job #{} · {output}", self.queue.jobs.len() + 1);
        MrqQueueItem {
            label,
            output,
            caption_srt: if self.format == ExportFormat::Mp4 { self.caption_srt.trim().into() } else { String::new() },
            format: self.format,
            size: self.output_size(),
            first: self.first,
            last: self.last,
            shutter: self.shutter,
            supersample: self.supersample,
            hardware_msaa: self.hardware_msaa,
            cinematic_shadows: self.cinematic_shadows,
            ambient_occlusion: self.ambient_occlusion,
            widget_overlay: self.widget_overlay,
            shot_edit: self.shot_edit,
            aov: self.aov,
            status: MrqJobStatus::Pending,
            error: None,
            last_report: None,
        }
    }

    fn save_queue_edit(&mut self, root: &Path, sequence: &Sequence) -> Result<()> {
        let (index, draft) = self.queue_edit.as_ref().context("No queue job selected")?;
        let opts = Options::from_mrq_item(root, draft)?;
        ensure!(opts.last <= opts.end_in(sequence)?, "Frame range goes beyond the job's sequence");
        let job = self.queue.jobs.get_mut(*index).context("The queue job was removed")?;
        ensure!(job.status != MrqJobStatus::Running, "Cannot edit a running job");
        if job != draft {
            let mut updated = draft.clone();
            updated.status = MrqJobStatus::Pending;
            updated.error = None;
            *job = updated;
        }
        self.queue_edit = None;
        Ok(())
    }

    fn apply_preset(&mut self, preset: RenderPreset) {
        self.size = SIZES.iter().position(|(size, _)| *size == preset.size).unwrap_or(CUSTOM_SIZE);
        if self.size == CUSTOM_SIZE {
            self.custom_size = preset.size;
        }
        self.shutter = preset.shutter;
        self.supersample = preset.supersample;
        self.hardware_msaa = preset.hardware_msaa;
        self.cinematic_shadows = preset.cinematic_shadows;
        self.ambient_occlusion = preset.ambient_occlusion;
        self.widget_overlay = preset.widget_overlay;
    }

    fn save_preset(&mut self, root: &Path, replace: bool) {
        let name = self.preset_name.trim();
        let preset = RenderPreset {
            size: self.output_size(),
            shutter: self.shutter,
            supersample: self.supersample,
            hardware_msaa: self.hardware_msaa,
            cinematic_shadows: self.cinematic_shadows,
            ambient_occlusion: self.ambient_occlusion,
            widget_overlay: self.widget_overlay,
        };
        self.preset_notice = Some(match RenderPresets::store(root, name, preset, replace) {
            Ok(presets) => {
                self.presets = presets;
                (true, format!("Saved preset: {name}"))
            }
            Err(error) => (false, format!("Could not save preset: {error:#}")),
        });
    }
}

impl MovieUi {
    pub(in crate::editor) fn update_sequence_end(&mut self, previous_end: u32, end: u32) {
        if let Some((first, last)) = &mut self.source_range {
            *last = if *last == previous_end { end } else { (*last).min(end) };
            *first = (*first).min(*last);
            return;
        }
        self.last = if self.last == previous_end { end } else { self.last.min(end) };
        self.first = self.first.min(self.last);
    }
}

impl Default for MovieUi {
    fn default() -> Self {
        Self {
            open: false,
            destination: "Shot_1.mp4".into(),
            caption_srt: String::new(),
            frame_folder: "Shot_1_frames".into(),
            exr_folder: "Shot_1_exr".into(),
            format: ExportFormat::Mp4,
            size: 1,
            custom_size: [1920, 1080],
            first: 0,
            last: DEFAULT_LAST_FRAME,
            shutter: Shutter { mode: MotionBlurMode::Sampled, override_camera: false,
                angle: 180.,
                samples: 4,
                timing: ShutterTiming::Center,
            },
            aov: AovPasses::default(),
            error: None,
            job: None,
            proof_job: None,
            proof_image: None,
            proof_error: None,
            last_report: None,
            queue: MrqQueueFile { version: 1, jobs: Vec::new() },
            active_queue_index: None,
            queue_edit: None,
            queue_notice: None,
            presets: RenderPresets::default(),
            preset_name: String::new(),
            supersample: false,
            hardware_msaa: false,
            cinematic_shadows: false,
            ambient_occlusion: false,
            widget_overlay: false,
            preset_notice: None,
            shot_edit: false,
            source_range: None,
        }
    }
}

struct MovieJob {
    counts: Arc<Progress>,
    total: u32,
    started: Instant,
    report: report::Report,
    finished: mpsc::Receiver<Result<PathBuf>>,
}

impl Drop for MovieJob {
    fn drop(&mut self) {
        self.counts.cancel.store(true, Relaxed);
    }
}

#[derive(Default)]
struct Progress {
    #[cfg(test)]
    stop_after: AtomicU32,
    cancel: AtomicBool,
    written: AtomicU32,
    reused: AtomicU32,
    checkpoint_published: AtomicU32,
    finished_elapsed_plus_one_ms: AtomicU64,
    phase: AtomicU32,
    sample: AtomicU32,
    samples: AtomicU32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
enum ExportPhase {
    Preparing = 0,
    Encoder,
    Pipelines,
    Frames,
    Finalizing,
    Publishing,
}

impl ExportPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Preparing => "Preparation",
            Self::Encoder => "Encoder startup",
            Self::Pipelines => "GPU pipelines",
            Self::Frames => "Rendering frames",
            Self::Finalizing => "Finalizing",
            Self::Publishing => "Publishing output",
        }
    }
}

impl Progress {
    fn finish_clock(&self, elapsed: Duration) {
        let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX - 1);
        self.finished_elapsed_plus_one_ms.store(ms.saturating_add(1), Relaxed);
    }

    fn finished_elapsed(&self) -> Option<Duration> {
        self.finished_elapsed_plus_one_ms.load(Relaxed).checked_sub(1).map(Duration::from_millis)
    }

    fn current_phase(&self) -> ExportPhase {
        match self.phase.load(Relaxed) {
            n if n == ExportPhase::Encoder as u32 => ExportPhase::Encoder,
            n if n == ExportPhase::Pipelines as u32 => ExportPhase::Pipelines,
            n if n == ExportPhase::Frames as u32 => ExportPhase::Frames,
            n if n == ExportPhase::Finalizing as u32 => ExportPhase::Finalizing,
            n if n == ExportPhase::Publishing as u32 => ExportPhase::Publishing,
            _ => ExportPhase::Preparing,
        }
    }

    fn set_phase(&self, phase: ExportPhase) {
        self.phase.store(phase as u32, Relaxed);
    }

    fn caption(&self, total: u32, elapsed: Duration) -> String {
        let done = self.written.load(Relaxed);
        let phase = self.phase.load(Relaxed);
        let caption = if phase == ExportPhase::Publishing as u32 {
            "Publishing finished output".into()
        } else if self.cancel.load(Relaxed) {
            "Cancelling export".into()
        } else if phase == ExportPhase::Encoder as u32 {
            "Starting FFmpeg encoder".into()
        } else if phase == ExportPhase::Pipelines as u32 {
            "Preparing GPU render pipelines".into()
        } else if done == total || phase == ExportPhase::Finalizing as u32 {
            "Finalizing output".into()
        } else if phase == ExportPhase::Frames as u32 {
            let sample = self.sample.load(Relaxed);
            let samples = self.samples.load(Relaxed);
            if done == 0 && samples > 1 {
                format!("Rendering first frame · sample {sample}/{samples}")
            } else {
                format!("Rendering {done} / {total} frames")
            }
        } else {
            "Preparing export".into()
        };
        if elapsed.as_secs() >= 3 {
            format!("{caption} · {}s elapsed", elapsed.as_secs())
        } else {
            caption
        }
    }
}

#[derive(Clone, Debug)]
struct Options {
    path: PathBuf,
    format: ExportFormat,
    size: [u32; 2],
    first: u32,
    last: u32,
    shutter: Shutter,
    supersample: bool,
    hardware_msaa: bool,
    cinematic_shadows: bool,
    ambient_occlusion: bool,
    widget_overlay: bool,
    shot_edit: bool,
    aov: AovPasses,
    resume_key: Option<String>,
    caption_srt: Option<PathBuf>,
    composure: Option<super::super::cinematics_panels::ComposureStack>,
}

fn capture_size(size: [u32; 2], supersample: bool) -> [u32; 2] {
    if supersample {
        size.map(|n| (n * 5).div_ceil(8) * 2)
    } else {
        size
    }
}

impl Options {
    fn new(root: &Path, output: &str, size: [u32; 2], first: u32, last: u32) -> Result<Self> {
        Self::for_format(root, output, size, first, last, ExportFormat::Mp4)
    }

    fn for_format(root: &Path, output: &str, size: [u32; 2], first: u32, last: u32, format: ExportFormat) -> Result<Self> {
        let output = Path::new(output.trim());
        match format {
            ExportFormat::Mp4 => ensure!(
                output.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
                "Enter a filename ending in .mp4"
            ),
            ExportFormat::PngSequence | ExportFormat::ExrSequence => ensure!(
                output.file_name().is_some(),
                "Enter the path for a new folder"
            ),
        }
        ensure!(
            first <= last && last <= MAX_LAST_FRAME,
            "Enter a frame range between 0 and {MAX_LAST_FRAME}"
        );
        ensure!(
            valid_output_size(size),
            "Width and height must be even integers from 2 to {MAX_OUTPUT_AXIS}"
        );
        Ok(Self {
            path: root.join(output),
            format,
            size,
            first,
            last,
            shutter: Shutter::default(),
            supersample: false,
            hardware_msaa: false,
            cinematic_shadows: false,
            ambient_occlusion: false,
            widget_overlay: false,
            shot_edit: false,
            aov: AovPasses::default(),
            resume_key: None,
            caption_srt: None,
            composure: None,
        })
    }

    fn from_mrq_item(root: &Path, item: &MrqQueueItem) -> Result<Self> {
        let mut opts = Self::for_format(root, &item.output, item.size, item.first, item.last, item.format)?;
        opts.shutter = item.shutter;
        opts.supersample = item.supersample;
        opts.hardware_msaa = item.hardware_msaa;
        opts.cinematic_shadows = item.cinematic_shadows;
        opts.ambient_occlusion = item.ambient_occlusion;
        opts.widget_overlay = item.widget_overlay;
        opts.shot_edit = item.shot_edit;
        opts.aov = item.aov;
        ensure!(item.caption_srt.trim().is_empty() || opts.format == ExportFormat::Mp4,
            "Selectable SRT captions require MP4 export");
        opts.caption_srt = captions::path(root, &item.caption_srt)?;
        opts.composure = None;
        Ok(opts)
    }

    fn end_in(&self, sequence: &Sequence) -> Result<u32> {
        if self.shot_edit {
            sequence.shot_edit_end().context("Add a shot before exporting the edit")
        } else {
            Ok(sequence.last_frame())
        }
    }

    fn total(&self) -> u32 {
        self.last - self.first + 1
    }

    /// An EXR lower bound from the actual uncompressed channels and scanlines.
    /// PNG/MP4 compression depends on image content; only check a small staging reserve.
    fn minimum_storage_bytes(&self, frames: u32) -> u64 {
        const STAGING_RESERVE: u64 = 64 * 1024;
        if self.format != ExportFormat::ExrSequence {
            return STAGING_RESERVE;
        }
        let aov = self.aov;
        let compact_channels = 4 * u64::from(aov.beauty) + 3 * u64::from(aov.normals)
            + 2 * u64::from(aov.motion_vectors);
        let full_channels = 3 * u64::from(aov.object_id) + u64::from(aov.depth);
        let bytes_per_pixel = compact_channels * (if aov.half_float { 2 } else { 4 })
            + full_channels * 4;
        let [w, h] = self.size.map(u64::from);
        let scanline_overhead = h * 16; // offset table and scanline headers
        (w * h * bytes_per_pixel + scanline_overhead) * u64::from(frames) + STAGING_RESERVE
    }

    fn validate_display_lut(&self, issue: Option<&str>) -> Result<()> {
        // Data-only passes and linear EXR do not consume the display LUT.
        if self.format != ExportFormat::ExrSequence || (self.aov.beauty && !self.linear_beauty()) {
            if let Some(error) = issue {
                anyhow::bail!("{error}. Fix or clear Color LUT in Project Settings and apply again.");
            }
        }
        Ok(())
    }

    fn linear_beauty(&self) -> bool {
        self.format == ExportFormat::ExrSequence && self.aov.beauty
            && self.aov.beauty_mode != ExrBeauty::DisplayGraded
    }

    fn validate_picture(&self, sequence: &Sequence) -> Result<()> {
        ensure!(self.first <= self.last && self.last <= MAX_LAST_FRAME,
            "Enter a frame range between 0 and {MAX_LAST_FRAME}");
        ensure!(valid_output_size(self.size),
            "Width and height must be even integers from 2 to {MAX_OUTPUT_AXIS}");
        ensure!(RATES.contains(&sequence.fps), "Unsupported sequence frame rate");
        ensure!(EXPORT_SAMPLE_COUNTS.contains(&self.shutter.samples)
            && (0.0..=360.0).contains(&self.shutter.angle),
            "Invalid shutter angle or temporal sample count");
        let end = self.end_in(sequence)?;
        ensure!(self.last <= end, "Export range goes past the sequence end (frame {end}).");
        if self.format == ExportFormat::ExrSequence {
            ensure!(self.aov.beauty || self.aov.depth || self.aov.normals
                    || self.aov.object_id || self.aov.motion_vectors,
                "Enable at least one AOV channel for EXR export");
        }
        if self.linear_beauty() {
            ensure!(!self.shutter.vector_mode(), "Scene-linear EXR requires Sampled shutter, not Fast motion vectors.");
            ensure!(!self.widget_overlay && self.composure.is_none(),
                "Turn off the widget overlay and Composure for scene-linear EXR.");
        }
        Ok(())
    }

    fn preflight(&self, sequence: &Sequence) -> Result<RenderPreflight> {
        self.validate_picture(sequence)?;
        if self.resume_key.is_none() {
            storage::validate(&self.path)?;
        } else {
            ensure!(self.format != ExportFormat::Mp4, "Only PNG/EXR exports can resume");
        }
        Ok(RenderPreflight {
            first_camera: if self.shot_edit {
                sequence.shot_edit_map().at(self.first, sequence.camera_cuts())
                    .context("No shot covers the first output frame.")?.camera
            } else {
                sequence.cut_at(self.first)
            },
            frames: self.total(),
            duration_s: f64::from(self.total()) / f64::from(sequence.fps.max(1)),
            omits_dialogue: self.format != ExportFormat::Mp4 && sequence.audio_sections().any(|(_, clip)| clip.enabled()),
        })
    }
}

#[derive(Debug)]
struct RenderPreflight {
    first_camera: Option<usize>,
    frames: u32,
    duration_s: f64,
    omits_dialogue: bool,
}

// ACTIVE_RIGS is an interactive CPU budget, not a limit on the cast.
// Preserve actor indices, including holes for hidden and static actors.
fn movie_rigs(project: &crate::project::Project) -> Vec<Option<Arc<crate::rig::Rig>>> {
    let focus_subjects: std::collections::BTreeSet<_> = project.actors.iter().filter_map(|actor| {
        let Some(SceneActor::CineCamera(camera)) = actor.scene else { return None };
        let focus = camera.focus_tracking.filter(|focus| focus.enabled && camera.focus_on_face)?;
        focus.target
    }).collect();
    project.actors.iter().enumerate().map(|(index, actor)| {
        crate::editor::animated_rig(project, index, actor).cloned().or_else(|| {
            let socket_driver = project.sequence.socket_attachments.values().any(|link| link.owner == index);
            if actor.scene.is_some() || !(socket_driver || (actor.visible && focus_subjects.contains(&index))) {
                return None;
            }
            project.assets.get(actor.asset)?.mesh.rig.clone()
        })
    }).collect()
}

struct MovieScene {
    actors: Vec<Actor>,
    meshes: Vec<Option<GpuMesh>>,
    rigs: Vec<Option<Arc<crate::rig::Rig>>>,
    sequence: Sequence,
    blueprint: crate::blueprint::Blueprint,
    widget_blueprint: crate::widget_blueprint::WidgetBlueprint,
    camera: OrbitCamera,
    view: ViewConfig,
    exposure_ev: f32,
    display_grade: crate::viewport::DisplayGrade,
    outdoor: bool,
    unlit: bool,
    cinematic_shadows: bool,
    ambient_occlusion: bool,
    baked_shadow: Option<Arc<crate::light_bake::Shadow>>,
    room_lighting: Option<Arc<crate::room_light::ProbeSet>>,
    environment: Option<crate::environment_probe::Resolved>,
    // Each immutable export snapshot has its own single-worker simulation.
    dents: crate::editor::impact_meshes::MovieDents,
    physics: std::cell::RefCell<crate::physics::Playback>,
    physics_ground: Option<(crate::physics::GroundTransform, crate::landscape::Terrain)>,
    dialogue: Option<Vec<u8>>,
    captions: Option<String>,
}

#[cfg(test)]
pub(super) fn test_export_joint_position(
    app: &mut Editor, actor: usize, node: usize, frame: u32,
) -> Result<glam::Vec3> {
    let options = Options::new(&app.project.root, "preview-test.mp4", [320, 180], frame, frame)?;
    let scene = app.movie_snapshot(&options)?;
    let rig = scene.rigs[actor].as_ref().context("missing export rig")?;
    let world = scene.transforms_at(frame as f32)[actor];
    let sample = scene.rig_pose_at(actor, rig, frame as f32, world);
    Ok(world.transform_point3(rig.joint_position(sample, node).context("missing export joint")?))
}

#[cfg(test)]
pub(in crate::editor) fn test_capture_post_grade(
    app: &mut Editor, target: &mut Viewport, camera: usize, frame: u32,
) -> Result<crate::viewport::DisplayGrade> {
    let options = Options::new(&app.project.root, "post-volume-test.mp4", [128, 72], frame, frame)?;
    app.movie_snapshot(&options)?.render_at_camera(target, [128, 72], frame, frame as f32, Some(camera), None)?;
    Ok(target.display_grade)
}

impl MovieScene {
    fn transform(
        &self,
        index: usize,
        frame: f32,
        procedural: Option<&crate::blueprint::Adjustment>,
    ) -> Mat4 {
        let actor = &self.actors[index];
        actor.authored_transform(self.sequence.sample_subframe(index, frame), procedural)
    }

    fn scene_pose(
        &self, index: usize, rig: &crate::rig::Rig, subframe: f32, world: Mat4, eye: glam::Vec3,
    ) -> crate::rig::Sample {
        let actor = &self.actors[index];
        let mut sample = self.blueprint.pose_sample(
            index, actor, rig, subframe, self.sequence.fps, world, Some(eye),
        );
        let ground = self.physics_ground.as_ref().map(|(map, terrain)| (*map, terrain));
        rig.apply_landscape_foot_ik(actor, world, ground, &mut sample);
        sample
    }

    #[cfg(test)]
    fn rig_pose_at(
        &self,
        index: usize,
        rig: &crate::rig::Rig,
        subframe: f32,
        world: Mat4,
    ) -> crate::rig::Sample {
        let transforms = self.transforms_at(subframe);
        let (camera, config) = self.view_at_camera(
            self.sequence.cut_at(subframe.max(0.) as u32), subframe, &transforms,
        );
        let eye = camera.ray_for(1., glam::Vec2::ZERO, config).0;
        self.scene_pose(index, rig, subframe, world, eye)
    }

    #[cfg(test)]
    fn view_at(&self, frame: u32, subframe: f32, transforms: &[Mat4]) -> (OrbitCamera, ViewConfig) {
        self.view_at_camera(self.sequence.cut_at(frame), subframe, transforms)
    }

    fn view_at_camera(&self, index: Option<usize>, subframe: f32, transforms: &[Mat4]) -> (OrbitCamera, ViewConfig) {
        let Some(index) = index else {
            return (self.camera, self.view);
        };
        let Some(actor) = self.actors.get(index) else {
            return (self.camera, self.view);
        };
        let Some(SceneActor::Camera(settings) | SceneActor::CineCamera(settings)) =
            actor.scene_at(subframe)
        else {
            return (self.camera, self.view);
        };
        let Some(mut camera) = settings.orbit_view(index, transforms[index], |target| {
            transforms.get(target).copied()
        }) else {
            return (self.camera, self.view);
        };
        camera = settings.with_shake(
            camera,
            subframe,
            self.sequence.fps,
        );
        (
            camera,
            settings.view_config(self.view),
        )
    }

    fn render(
        &self,
        viewport: &mut Viewport,
        size: [u32; 2],
        frame: u32,
        subframe: f32,
        temporal: Option<(usize, usize)>,
    ) -> Result<()> {
        self.render_at_camera(viewport, size, frame, subframe, self.sequence.cut_at(frame), temporal)
    }

    fn render_at_camera(
        &self,
        viewport: &mut Viewport,
        size: [u32; 2],
        frame: u32,
        subframe: f32,
        camera_index: Option<usize>,
        temporal: Option<(usize, usize)>,
    ) -> Result<()> {
        self.render_at_camera_with_velocity(viewport, size, frame, subframe, camera_index, temporal, None)
    }

    fn transforms_at(&self, subframe: f32) -> Vec<Mat4> {
        let adjustments = self
            .blueprint
            .evaluate_subframe(subframe, self.sequence.fps);
        let subframe = self.sequence.dilated_frame(subframe);
        let time = subframe / self.sequence.fps.max(1) as f32;
        let physics = self.physics.borrow_mut().transforms(time, |x, z| {
            let (map, terrain) = self.physics_ground.as_ref()?;
            map.height(terrain, x, z)
        });
        let mut transforms: Vec<_> = (0..self.actors.len())
            .map(|index| {
                physics
                    .get(&index)
                    .copied()
                    .unwrap_or_else(|| self.transform(index, subframe, adjustments.get(&index)))
            })
            .collect();
        for (&target, link) in &self.sequence.socket_attachments {
            if self.actors.get(target).is_none_or(|actor| actor.physics.is_some()) { continue; }
            let Some(rig) = self.rigs.get(link.owner).and_then(Option::as_ref) else { continue; };
            if let Some(matrix) = crate::skeleton::live_transform(
                &self.sequence, &self.blueprint, link, &self.actors[link.owner], rig,
                transforms[link.owner], transforms[target], subframe,
            ) {
                transforms[target] = matrix;
            }
        }
        transforms
    }

    fn render_at_camera_with_velocity(
        &self,
        viewport: &mut Viewport,
        size: [u32; 2],
        frame: u32,
        subframe: f32,
        camera_index: Option<usize>,
        temporal: Option<(usize, usize)>,
        velocity_window: Option<(f32, f32)>,
    ) -> Result<()> {
        let transforms = self.transforms_at(subframe);
        let subframe = self.sequence.dilated_frame(subframe);
        let time = subframe / self.sequence.fps.max(1) as f32;
        let (camera, config) = self.view_at_camera(camera_index, subframe, &transforms);
        let shot = camera_index
            .and_then(|i| Some((i, self.actors.get(i)?.scene_at(subframe)?)));
        viewport.fov_deg = config.fov_deg;
        // Keep vertical FOV, but fill portrait output instead of insetting a wide filmback.
        viewport.sensor_aspect = if size[0] < size[1] {
            None
        } else {
            shot.and_then(|(_, scene)| scene.cine_lens())
                .and_then(crate::project::CineLens::gate_aspect)
        };
        viewport.projection = config.projection;
        viewport.near_clip = config.near_clip;
        viewport.far_clip = config.far_clip;
        viewport.show_grid = false;
        viewport.unlit = self.unlit;
        viewport.screen_ambient_occlusion = self.ambient_occlusion;
        viewport.set_environment(self.environment.as_ref());
        viewport.set_room_lighting(self.room_lighting.clone());
        viewport.outdoor = self.outdoor;
        viewport.exposure_ev = shot.and_then(|(_, scene)| match scene {
            SceneActor::Camera(settings) | SceneActor::CineCamera(settings) => settings.exposure_ev,
            _ => None,
        }).unwrap_or(self.exposure_ev);
        let camera_post = shot.and_then(|(_, scene)| match scene {
            SceneActor::Camera(settings) | SceneActor::CineCamera(settings) => Some(settings),
            _ => None,
        });
        viewport.display_grade = crate::project::resolve_post_grade(
            self.display_grade,
            camera_post,
            camera.ray_for(1., glam::Vec2::ZERO, config).0,
            self.actors.iter().zip(transforms.iter().copied()).filter(|(actor, _)| actor.visible && actor.spawn_visible(frame)),
        );
        viewport.finish_frame = frame;
        viewport.focus_blur = shot.and_then(|(i, scene)| {
            let SceneActor::CineCamera(settings) = scene else { return None; };
            // Resolve using animated actor transforms at the shutter sample time.
            settings.with_tracking_focus(i, camera, |target| {
                let world = *transforms.get(target)?;
                if !settings.focus_on_face { return Some(world); }
                Some(self.blueprint.portrait_focus_transform(
                    target, self.actors.get(target)?, self.rigs.get(target).and_then(Option::as_deref),
                    subframe, self.sequence.fps, world,
                ))
            }).focus_blur()
        });
        viewport.particle_time = time;
        viewport.cloud_time = time;
        viewport.set_timeline_scene_effects(
            self.actors.iter().zip(&transforms).enumerate()
                .filter(|(_, (actor, _))| actor.visible && actor.spawn_visible(frame))
                .map(|(index, (actor, &transform))| (index, actor, transform)),
            &self.sequence, &self.blueprint, true, None,
        );
        // The scene uniforms are rebuilt at every shutter sample. Apply only the
        // requested output tier, never the editor's temporary show flags.
        if self.cinematic_shadows {
            viewport.apply_shadow_tier(crate::viewport::CINEMATIC_SHADOW_TIER);
        }
        let mut posed = std::collections::HashMap::new();
        let camera_eye = camera.ray_for(1., glam::Vec2::ZERO, config).0;
        for (i, rig) in self.rigs.iter().enumerate() {
            let Some(rig) = rig else { continue };
            let mesh = self.meshes[i].as_ref().with_context(|| {
                format!("Missing render mesh for {} at frame {frame}", self.actors[i].name)
            })?;
            let mut sample = self.scene_pose(i, rig, subframe, transforms[i], camera_eye);
            if !config.projection.is_orthographic() {
                crate::skeleton::apply_bone_lod(&self.sequence.skeletons, rig, camera_eye, transforms[i], &mut sample);
            }
            let data = rig.skin_sample(sample).with_context(|| {
                format!("Cannot pose {} at frame {frame} ({subframe})", self.actors[i].name)
            })?;
            posed.insert(i, viewport.upload_variant(mesh, &data, "movie character pose"));
        }
        // Capture damage for this shutter time before velocity sampling seeks the solver.
        self.dents.apply(viewport, &self.physics.borrow(), &self.meshes, &mut posed);
        let instances: Vec<_> = self
            .meshes
            .iter()
            .zip(&transforms)
            .enumerate()
            .filter_map(|(i, (mesh, &transform))| {
                self.actors
                    .get(i)
                    .is_some_and(|a| a.spawn_visible(frame))
                    .then_some(mesh.as_ref())
                    .flatten()
                    .map(|mesh| Instance {
                        mesh: posed.get(&i).unwrap_or(mesh),
                        transform,
                        selected: false,
                    })
            })
            .collect();
        if let Some((open, close)) = velocity_window {
            let a = self.transforms_at(open);
            let b = self.transforms_at(close);
            let motion = crate::viewport::VelocityMotion {
                open: self.view_at_camera(camera_index, self.sequence.dilated_frame(open), &a),
                close: self.view_at_camera(camera_index, self.sequence.dilated_frame(close), &b),
                rigid: self.meshes.iter().enumerate().filter_map(|(i, m)| {
                    m.as_ref()?;
                    Some(self.rigs[i].is_none().then_some((a[i], b[i])))
                }).collect(),
                past_fraction: 0.5,
            };
            let moving = motion.open != motion.close
                || motion.rigid.iter().flatten().any(|(a, b)| a != b);
            if moving {
                viewport.render_movie_velocity(size, &camera, &instances, &motion);
            } else {
                viewport.render_movie_sample(size, &camera, &instances, None);
            }
        } else {
            viewport.render_movie_sample(size, &camera, &instances, temporal);
        }
        Ok(())
    }
}

impl Editor {
    pub(in crate::editor) fn open_movie_export(&mut self) {
        self.open_movie_options();
        if self.movie.job.is_none() {
            self.movie.shot_edit = false;
            if let Some((first, last)) = self.movie.source_range.take() {
                self.movie.first = first;
                self.movie.last = last;
            }
        }
    }

    pub(in crate::editor) fn open_shot_export(&mut self, first: u32, last: u32) {
        self.open_movie_options();
        if self.movie.job.is_none() {
            if !self.movie.shot_edit {
                self.movie.source_range = Some((self.movie.first, self.movie.last));
            }
            self.movie.shot_edit = true;
            self.movie.first = first;
            self.movie.last = last;
        }
    }

    fn open_movie_options(&mut self) {
        if !self.movie.open {
            match RenderPresets::load(&self.project.root) {
                Ok(presets) => {
                    self.movie.presets = presets;
                    self.movie.preset_notice = None;
                }
                Err(error) => {
                    self.movie.presets = RenderPresets::default();
                    self.movie.preset_notice = Some((false, format!("Could not read presets: {error:#}")));
                }
            }
        }
        self.movie.open = true;
    }

    pub(super) fn movie_button(&mut self, ui: &mut egui::Ui) {
        let title = if self.movie.job.is_some() {
            "Render Progress."
        } else {
            "Render Export…"
        };
        let button = ui
            .small_button(title)
            .on_hover_text("Render camera cuts to MP4 or a PNG frame sequence");
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-export-mp4"), button.rect));
        if button.clicked() {
            self.open_movie_export();
        }
    }

    pub(in crate::editor) fn movie_export_ui(&mut self, ctx: &egui::Context) {
        self.poll_movie_proof(ctx);
        if let Some(job) = &self.movie.job {
            let result = match job.finished.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err(anyhow!("Export worker stopped")))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let mut report = job.report.clone();
                report.finish(&result, &job.counts,
                    job.counts.finished_elapsed().unwrap_or_else(|| job.started.elapsed()));
                self.movie.job = None;
                let completed_idx = self.movie.active_queue_index.take();
                if let Some(item) = completed_idx.and_then(|idx| self.movie.queue.jobs.get_mut(idx)) {
                    item.last_report = Some(report.clone());
                }
                self.movie.last_report = Some(report);
                match result {
                    Ok(path) => {
                        if let Some(qi) = completed_idx {
                            if let Some(item) = self.movie.queue.jobs.get_mut(qi) {
                                item.status = MrqJobStatus::Completed;
                                item.error = None;
                            }
                        }
                        self.movie.error = None;
                        self.status = (true, format!("Wrote {}", path.display()));
                        if completed_idx.is_some() {
                            if let Some(next_idx) = self.movie.queue.jobs.iter().position(|j| j.status == MrqJobStatus::Pending) {
                                self.start_queue_job(next_idx, ctx);
                            } else {
                                let all_done = self.movie.queue.jobs.iter().all(|j| j.status == MrqJobStatus::Completed);
                                self.movie.queue_notice = Some((all_done, if all_done {
                                    "All MRQ batch jobs finished".into()
                                } else { "No pending jobs. Unsuccessful jobs remain in the queue.".into() }));
                            }
                        }
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        if let Some(qi) = completed_idx {
                            self.movie.queue.fail(qi, &error);
                            self.movie.queue_notice = Some((false, "Batch paused. Remaining jobs are still pending.".into()));
                        }
                        self.movie.error = Some(message.clone());
                        self.status = (false, message);
                    }
                };
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }

        if !self.movie.open || self.exit_prompt || self.project_prompt.is_some() {
            return;
        }

        let fps = self.project.sequence.fps;
        let locked = self.movie.job.is_some();
        let proof_busy = self.movie.proof_job.is_some();
        let mut request_proof = None;
        let mut start = false;
        let mut start_queue = false;
        let mut close = false;
        let mut preview_framing = false;
        #[cfg(target_os = "windows")]
        let mut browse = false;
        let screen = ctx.screen_rect();
        let res = egui::Modal::new(egui::Id::new("mp4_export"))
            .frame(egui::Frame::popup(&ctx.style()).inner_margin(egui::Margin::same(16)))
            .show(ctx, |ui| {
            ui.set_width((screen.width() - 42.).clamp(260., 560.));
            ui.spacing_mut().item_spacing = egui::vec2(9., 7.);
            ui.spacing_mut().interact_size.y = 27.;
            ui.heading(if self.movie.shot_edit { "Export Shot Edit" } else { "Movie Render Queue" });
            if locked {
                let current = self.movie.active_queue_index.and_then(|index| self.movie.queue.jobs.get(index));
                let (format, path, size, first, last, msaa) = if let Some(item) = current {
                    ui.strong(&item.label);
                    (item.format, item.output.as_str(), item.size, item.first, item.last, item.hardware_msaa)
                } else {
                    let path = match self.movie.format {
                        ExportFormat::Mp4 => &self.movie.destination,
                        ExportFormat::PngSequence => &self.movie.frame_folder,
                        ExportFormat::ExrSequence => &self.movie.exr_folder,
                    };
                    (self.movie.format, path.as_str(), self.movie.output_size(), self.movie.first,
                        self.movie.last, self.movie.hardware_msaa)
                };
                let kind = match format {
                    ExportFormat::Mp4 => "MP4",
                    ExportFormat::PngSequence => "PNG Sequence",
                    ExportFormat::ExrSequence => "EXR Multi-Pass",
                };
                ui.add(egui::Label::new(path).truncate()).on_hover_text(path);
                let info = format!("{kind}  ·  {}×{}  ·  {fps} fps  ·  Frames {first}–{last}  ·  {}",
                    size[0], size[1], if msaa { "4× MSAA" } else { "1× MSAA" });
                ui.weak(info);
            } else {
                ui.label(if self.movie.shot_edit {
                    "Animation and dialogue follow the assembled shot ranges."
                } else {
                    "Uses camera cuts when present, and the free viewport before the first cut."
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!proof_busy, egui::Button::new("Preview Export Frame"))
                        .on_hover_text("Render the playhead at full export settings, without writing files.").clicked()
                    {
                        request_proof = Some(self.movie.queue_item_from_current());
                    }
                    if proof_busy {
                        ui.spinner();
                        ui.weak("Rendering one frame…");
                        if ui.small_button("Cancel Preview").clicked() {
                            if let Some(job) = &self.movie.proof_job { job.cancel(); }
                        }
                    }
                });
                ui.add_space(5.);
                egui::ScrollArea::vertical().id_salt("export-settings-scroll")
                    .max_height((screen.height() - 215.).max(130.))
                    .show(ui, |ui| {
                if let Some(error) = &self.movie.proof_error { ui.colored_label(ERROR, error); }
                if let Some(image) = &self.movie.proof_image { image.show(ui); }
                if let Some(report) = &self.movie.last_report {
                    ui.collapsing("Last Render Report", |ui| report.show(ui));
                }
                ui.strong("Output");
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Format");
                    ui.selectable_value(&mut self.movie.format, ExportFormat::Mp4, "MP4");
                    let png = ui.selectable_value(&mut self.movie.format, ExportFormat::PngSequence, "PNG Sequence");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-export-png"), png.rect));
                    #[cfg(not(test))]
                    let _ = png;
                    ui.selectable_value(&mut self.movie.format, ExportFormat::ExrSequence, "EXR (AOV)");
                });
                match self.movie.format {
                    ExportFormat::Mp4 => ui.weak("H.264 with optional dialogue and selectable captions. FFmpeg must be available."),
                    ExportFormat::PngSequence => ui.weak("Lossless PNG frames in a new folder. No audio or FFmpeg required."),
                    ExportFormat::ExrSequence => ui.weak("OpenEXR frames with AOV channels and timecode. Choose the beauty color and background below."),
                };
                ui.horizontal_wrapped(|ui| {
                    let is_folder = self.movie.format != ExportFormat::Mp4;
                    export_field(ui, if is_folder { "Frames folder" } else { "Output file" });
                    let path = match self.movie.format {
                        ExportFormat::Mp4 => &mut self.movie.destination,
                        ExportFormat::PngSequence => &mut self.movie.frame_folder,
                        ExportFormat::ExrSequence => &mut self.movie.exr_folder,
                    };
                    ui.add(egui::TextEdit::singleline(path).desired_width((ui.available_width() - 90.).clamp(100., 285.)));
                    #[cfg(target_os = "windows")]
                    if !is_folder {
                        browse = ui.button("Browse.").clicked();
                    }
                });
                if self.movie.format == ExportFormat::Mp4 {
                    ui.horizontal_wrapped(|ui| {
                        export_field(ui, "SRT captions");
                        ui.add(egui::TextEdit::singleline(&mut self.movie.caption_srt)
                            .hint_text("Optional: Content/captions.srt").desired_width(285.));
                    });
                    if !self.movie.caption_srt.trim().is_empty() {
                        ui.weak("Use the selected timeline’s time from frame zero. Exports clip and rebase to the chosen range.");
                    }
                }
                if self.movie.format == ExportFormat::ExrSequence {
                    ui.horizontal_wrapped(|ui| {
                        export_field(ui, "EXR AOV Passes");
                        ui.checkbox(&mut self.movie.aov.beauty, "Beauty RGBA")
                            .on_hover_text("Choose display-graded color or scene-linear HDR below.");
                        ui.checkbox(&mut self.movie.aov.depth, "Depth (Z)");
                        ui.checkbox(&mut self.movie.aov.normals, "Normals (N)");
                        ui.checkbox(&mut self.movie.aov.object_id, "Object ID");
                        ui.checkbox(&mut self.movie.aov.motion_vectors, "Camera Motion Vectors")
                            .on_hover_text("Camera reprojection from the depth pass. Does not capture independent actor motion.");
                        ui.checkbox(&mut self.movie.aov.half_float, "16-bit Half");
                    });
                    exr_beauty_picker(ui, "direct-exr-beauty", &mut self.movie.aov);
                }
                ui.weak("Relative paths use the project folder.")
                    .on_hover_text(self.project.root.display().to_string());
                ui.add_space(3.);
                ui.separator();
                ui.strong("Quality");
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Preset");
                    let mut selection = None;
                    let picker = egui::ComboBox::from_id_salt("movie-quality-presets")
                        .selected_text("Load Preset")
                        .show_ui(ui, |ui| {
                            if self.movie.presets.0.is_empty() {
                                ui.weak("No saved presets");
                            }
                            for (name, &preset) in &self.movie.presets.0 {
                                let option = ui.button(name);
                                #[cfg(test)]
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-movie-load-preset-option"), option.rect));
                                if option.clicked() {
                                    selection = Some((name.clone(), preset));
                                    ui.close_menu();
                                }
                            }
                        });
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-movie-load-preset"), picker.response.rect));
                    #[cfg(not(test))]
                    let _ = picker;
                    if let Some((name, preset)) = selection {
                        self.movie.apply_preset(preset);
                        self.movie.preset_name = name;
                        self.movie.preset_notice = None;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Preset name");
                    ui.add(egui::TextEdit::singleline(&mut self.movie.preset_name)
                        .hint_text("New preset").desired_width(132.).char_limit(64));
                    let name = self.movie.preset_name.trim();
                    let existing = self.movie.presets.0.contains_key(name);
                    let save = ui.add_enabled(valid_preset_name(name) && !existing, egui::Button::new("Save New Preset"));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-movie-save-preset"), save.rect));
                    if save.clicked() {
                        self.movie.save_preset(&self.project.root, false);
                    }
                    if ui.add_enabled(existing, egui::Button::new("Update Preset")).clicked() {
                        self.movie.save_preset(&self.project.root, true);
                    }
                });
                if let Some((ok, message)) = &self.movie.preset_notice {
                    if *ok { ui.weak(message); } else { ui.colored_label(ERROR, message); }
                }
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Resolution");
                    egui::ComboBox::from_id_salt("movie-size")
                        .selected_text(SIZES.get(self.movie.size).map_or("Custom", |entry| entry.1))
                        .show_ui(ui, |ui| {
                            for (index, (_, name)) in SIZES.iter().enumerate() {
                                ui.selectable_value(&mut self.movie.size, index, *name);
                            }
                            if ui.selectable_label(self.movie.size == CUSTOM_SIZE, "Custom Width × Height").clicked()
                                && self.movie.size != CUSTOM_SIZE {
                                self.movie.custom_size = self.movie.output_size();
                                self.movie.size = CUSTOM_SIZE;
                            }
                        });
                    ui.label(format!("{fps} fps"));
                });
                if self.movie.size == CUSTOM_SIZE {
                    ui.horizontal_wrapped(|ui| {
                        export_field(ui, "Width × Height");
                        for (value, name) in self.movie.custom_size.iter_mut().zip(["Width", "Height"]) {
                            ui.add(egui::DragValue::new(value).speed(2).range(2..=MAX_OUTPUT_AXIS))
                                .on_hover_text(name);
                        }
                        ui.weak("Even pixels");
                    });
                }
                let [width, height] = self.movie.output_size();
                if width < height {
                    ui.weak("Vertical output fills the frame and keeps the camera's vertical field of view.");
                }
                let supersample = ui.checkbox(&mut self.movie.supersample, "125% Render Scale")
                    .on_hover_text("Render about 56% more pixels, then resolve edges in linear light for MP4 or PNG.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-export-supersample"), supersample.rect));
                #[cfg(not(test))]
                let _ = supersample;
                if self.movie.supersample {
                    let [w, h] = capture_size(self.movie.output_size(), true);
                    ui.weak(format!("Capture {w} × {h}; output resolution stays unchanged."));
                }
                let shadows = ui.checkbox(&mut self.movie.cinematic_shadows, "Cinematic Shadows")
                    .on_hover_text("Use higher-resolution live shadow maps (2048 x 2048 directional and 1024 x 1024 spotlight) and smoother soft spotlight filtering. Does not enable disabled lights or change baked shadows.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-export-cinematic-shadows"), shadows.rect));
                #[cfg(not(test))]
                let _ = shadows;
                ui.checkbox(&mut self.movie.ambient_occlusion, "Ambient Occlusion (Render)")
                    .on_hover_text("Darken small contacts in indirect lighting using camera depth. Uses the shot's AO Intensity and Radius. Independent of the viewport Show menu.");
                let widget_overlay = ui.checkbox(&mut self.movie.widget_overlay, "Render Widget Overlay")
                    .on_hover_text("Composite the authored Widget Blueprint after camera effects. Runs Preview Start once; interactive events are not played.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-export-widget-overlay"), widget_overlay.rect));
                #[cfg(not(test))]
                let _ = widget_overlay;
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Frame range");
                    let last_frame = if self.movie.shot_edit {
                        self.project.sequence.shot_edit_end().unwrap_or(0)
                    } else {
                        self.project.sequence.last_frame()
                    };
                    ui.add(egui::DragValue::new(&mut self.movie.first).range(0..=last_frame));
                    ui.label("to");
                    ui.add(egui::DragValue::new(&mut self.movie.last).range(0..=last_frame));
                    if ui.small_button("Full Sequence").clicked() { self.movie.first = 0; self.movie.last = last_frame; }
                    ui.weak("(inclusive)");
                });
                ui.add_space(3.);
                ui.separator();
                ui.strong("Anti-Aliasing & Motion Blur");
                let supported = self.gpu.hardware_msaa_supported();
                ui.add_enabled(supported || self.movie.hardware_msaa,
                    egui::Checkbox::new(&mut self.movie.hardware_msaa, "4× MSAA (Hardware)"))
                    .on_hover_text("Smooths geometry edges in the exported beauty image. Independent of viewport AA, render scale, and shutter samples.");
                if !supported {
                    ui.weak("4× hardware MSAA is unavailable on this adapter.");
                }
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Motion blur");
                    egui::ComboBox::from_id_salt("movie-motion-blur-mode")
                        .selected_text(self.movie.shutter.mode.label())
                        .show_ui(ui, |ui| {
                            for choice in [MotionBlurMode::Sampled, MotionBlurMode::Velocity] {
                                ui.selectable_value(&mut self.movie.shutter.mode, choice, choice.label());
                            }
                        });
                });
                let vector_mode = self.movie.shutter.vector_mode();
                let override_camera = ui.checkbox(&mut self.movie.shutter.override_camera, "Override Camera Shutter")
                    .on_hover_text("Use the queue shutter angle even for camera cuts. Otherwise each camera's Motion Blur and Shutter Angle control its own shot.");
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-export-override-shutter"), override_camera.rect));
                #[cfg(not(test))]
                let _ = override_camera;
                ui.horizontal_wrapped(|ui| {
                    export_field(ui, "Samples per frame");
                    if vector_mode {
                        ui.label("1 color render");
                    } else {
                        egui::ComboBox::from_id_salt("movie-temporal-samples")
                        .selected_text(if self.movie.shutter.samples == 1 {
                            "1 (no sampled blur)".into()
                        } else {
                            self.movie.shutter.samples.to_string()
                        })
                        .show_ui(ui, |ui| {
                            for samples in EXPORT_SAMPLE_COUNTS {
                                ui.selectable_value(
                                    &mut self.movie.shutter.samples,
                                    samples,
                                    if samples == 1 {
                                        "1 (no sampled blur)".into()
                                    } else {
                                        samples.to_string()
                                    },
                                );
                            }
                        });
                    }
                    ui.add_enabled(
                        vector_mode || self.movie.shutter.samples > 1,
                        egui::DragValue::new(&mut self.movie.shutter.angle)
                            .range(0.0..=360.0)
                            .prefix(if self.movie.shutter.override_camera { "Queue shutter " } else { "Free viewport shutter " })
                            .suffix("°")
                            .speed(1.),
                    );
                });
                let timing_in_use = self.movie.shutter.angle > 0.0 || !self.movie.shutter.override_camera;
                ui.add_enabled_ui((vector_mode || self.movie.shutter.samples > 1) && timing_in_use, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        export_field(ui, "Shutter timing");
                        egui::ComboBox::from_id_salt("movie-shutter-timing")
                            .selected_text(self.movie.shutter.timing.label())
                            .show_ui(ui, |ui| {
                                for timing in ShutterTiming::ALL {
                                    ui.selectable_value(&mut self.movie.shutter.timing, timing, timing.label());
                                }
                            })
                            .response
                            .on_hover_text("Sample after (Open), around (Center), or before (Close) each frame. Samples never cross a cut.");
                    });
                });
                if vector_mode {
                    ui.weak("Fast blur uses camera and rigid motion. Use Sampled shutter for skinned limbs, particles, and complex transparency.");
                } else {
                    ui.weak("Higher sample counts smooth edges. Zero shutter angle or a camera with blur off still uses these samples at the same moment.");
                }
                ui.add_space(3.);
                ui.separator();
                ui.collapsing("Batch Render Queue (MRQ)", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(valid_output_size(self.movie.output_size()), egui::Button::new("+ Add Current to Queue")).clicked() {
                            self.movie.queue.jobs.push(self.movie.queue_item_from_current());
                        }
                        if ui.button("Save Queue JSON").clicked() {
                            let qpath = self.project.root.join("render-queue.mrq.json");
                            self.movie.queue_notice = Some(match self.movie.queue.save(&qpath) {
                                Ok(()) => (true, format!("Saved {}", qpath.display())),
                                Err(e) => (false, format!("Save failed: {e:#}")),
                            });
                        }
                        if ui.button("Load Queue JSON").clicked() {
                            let qpath = self.project.root.join("render-queue.mrq.json");
                            self.movie.queue_notice = Some(match MrqQueueFile::load(&qpath) {
                                Ok(q) => {
                                    let n = q.jobs.len();
                                    self.movie.queue = q;
                                    self.movie.queue_edit = None;
                                    (true, format!("Loaded {n} MRQ job(s)"))
                                }
                                Err(e) => (false, format!("Load failed: {e:#}")),
                            });
                        }
                    });
                    if let Some((ok, msg)) = &self.movie.queue_notice {
                        if *ok { ui.weak(msg); } else { ui.colored_label(ERROR, msg); }
                    }
                    let mut remove_q = None;
                    let mut edit_q = None;
                    let mut retry_q = None;
                    let editing = self.movie.queue_edit.is_some();
                    for (qi, item) in self.movie.queue.jobs.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("[{}]", item.status.label()))
                                .on_hover_text(item.error.as_deref().unwrap_or(item.status.label()));
                            ui.label(&item.output).on_hover_text(&item.label);
                            ui.weak(format!("F{}–{} ({}×{})", item.first, item.last, item.size[0], item.size[1]));
                            let can_change = !editing && item.status != MrqJobStatus::Running;
                            if ui.add_enabled(!proof_busy && !editing, egui::Button::new("Proof Frame").small())
                                .on_hover_text("Render the playhead within this job’s range using its saved settings.").clicked()
                            {
                                request_proof = Some(item.clone());
                            }
                            if ui.add_enabled(can_change, egui::Button::new("Edit").small()).clicked() {
                                edit_q = Some((qi, item.clone()));
                            }
                            if can_change && matches!(item.status, MrqJobStatus::Failed | MrqJobStatus::Canceled
                                | MrqJobStatus::Interrupted | MrqJobStatus::Partial) {
                                if ui.small_button("Requeue").on_hover_text("Validate and make this job pending without overwriting any files.").clicked() {
                                    retry_q = Some(qi);
                                }
                            }
                            if ui.add_enabled(can_change, egui::Button::new("×").small()).clicked() {
                                remove_q = Some(qi);
                            }
                        });
                        if let Some(report) = &item.last_report {
                            ui.push_id(("movie-queue-report", qi), |ui| {
                                ui.collapsing("Last Attempt Report", |ui| report.show(ui));
                            });
                        }
                    }
                    if let Some(qi) = retry_q {
                        self.movie.queue_notice = Some(match self.movie.queue.retry(qi, &self.project.root, &self.project.sequence) {
                            Ok(()) => (true, "Job is pending again. Use Render Queue to start it.".into()),
                            Err(e) => (false, format!("Job not requeued: {e:#}")),
                        });
                    }
                    if let Some(qi) = remove_q {
                        self.movie.queue.jobs.remove(qi);
                    }
                    if let Some(edit) = edit_q {
                        self.movie.queue_edit = Some(edit);
                    }
                    let (mut save_edit, mut cancel_edit) = (false, false);
                    if let Some((index, draft)) = &mut self.movie.queue_edit {
                        ui.separator();
                        ui.strong(format!("Edit queue job {}", *index + 1));
                        ui.horizontal_wrapped(|ui| {
                            export_field(ui, "Destination");
                            ui.text_edit_singleline(&mut draft.output);
                        });
                        if draft.format == ExportFormat::Mp4 {
                            ui.horizontal_wrapped(|ui| {
                                export_field(ui, "SRT captions");
                                ui.add(egui::TextEdit::singleline(&mut draft.caption_srt)
                                    .hint_text("Optional project-relative .srt").desired_width(245.));
                            });
                        }
                        if draft.format == ExportFormat::ExrSequence {
                            exr_beauty_picker(ui, "queued-exr-beauty", &mut draft.aov);
                        }
                        ui.horizontal_wrapped(|ui| {
                            export_field(ui, "Width × Height");
                            for axis in &mut draft.size {
                                ui.add(egui::DragValue::new(axis).speed(2).range(2..=MAX_OUTPUT_AXIS));
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            export_field(ui, "Frame range");
                            ui.add(egui::DragValue::new(&mut draft.first).range(0..=MAX_LAST_FRAME));
                            ui.label("to");
                            ui.add(egui::DragValue::new(&mut draft.last).range(0..=MAX_LAST_FRAME));
                            ui.weak("(inclusive)");
                        });
                        ui.horizontal_wrapped(|ui| {
                            save_edit = ui.button("Apply Job Changes").clicked();
                            cancel_edit = ui.button("Cancel Job Edit").clicked();
                        });
                    }
                    if save_edit {
                        self.movie.queue_notice = Some(match self.movie.save_queue_edit(&self.project.root, &self.project.sequence) {
                            Ok(()) => (true, "Queue job updated".into()),
                            Err(error) => (false, format!("Queue job unchanged: {error:#}")),
                        });
                    } else if cancel_edit {
                        self.movie.queue_edit = None;
                    }
                    ui.weak("Headless CLI: rust3d --mrq render-queue.mrq.json [project_dir]")
                        .on_hover_text("Add --resume-frames for resumable PNG/EXR exports of the saved main level.");
                });
                });
            }
            ui.add_space(4.);
            ui.separator();
            if let Some(error) = &self.movie.error {
                ui.colored_label(ERROR, error);
            }
            if let Some(job) = &self.movie.job {
                let done = job.counts.written.load(Relaxed);
                let caption = job.counts.caption(job.total, job.started.elapsed());
                ui.label(caption);
                let fraction = done as f32 / job.total as f32;
                let bar = egui::ProgressBar::new(fraction).show_percentage().desired_width(ui.available_width());
                ui.add(bar);
                ui.horizontal(|ui| {
                    let publishing = job.counts.phase.load(Relaxed) == ExportPhase::Publishing as u32;
                    if ui.add_enabled(!publishing && !job.counts.cancel.load(Relaxed), egui::Button::new("Cancel Export"))
                        .on_disabled_hover_text("Cancellation was requested or the completed output is already being published.").clicked()
                    {
                        job.counts.cancel.store(true, Relaxed);
                    }
                    close = ui.button("Hide").clicked();
                });
            } else {
                let preflight = self.movie.options(&self.project.root)
                    .and_then(|opts| {
                        check_export_msaa(opts.hardware_msaa, self.gpu.hardware_msaa_supported())?;
                        opts.preflight(&self.project.sequence)
                    });
                ui.strong("Render Check");
                match &preflight {
                    Ok(check) => {
                        ui.weak(if self.movie.hardware_msaa { "Geometry AA: 4× hardware MSAA" } else { "Geometry AA: single sample (hardware MSAA off)" });
                        let tc_a = self.project.sequence.timecode.format_smpte(self.movie.first, fps);
                        let tc_b = self.project.sequence.timecode.format_smpte(self.movie.last, fps);
                        ui.weak(format!("{} frames  |  {:.2} s  |  TC {tc_a} → {tc_b}", check.frames, check.duration_s));
                        if let Some(camera) = check.first_camera.and_then(|id| self.project.actors.get(id)) {
                            let caption = format!("Opening camera: {}", camera.name);
                            ui.add(egui::Label::new(&caption).truncate()).on_hover_text(caption);
                        } else {
                            ui.label("First frame uses the free viewport. Add a camera cut if unintended.");
                        }
                        if check.omits_dialogue {
                            ui.label("Frame sequences (PNG/EXR) do not include sequence audio. Choose MP4 for sound.");
                        }
                    }
                    Err(error) => { ui.colored_label(ERROR, format!("{error:#}")); }
                }
                let has_pending_queue = self.movie.queue.jobs.iter().any(|j| j.status == MrqJobStatus::Pending);
                ui.horizontal(|ui| {
                    let submit = ui.add_enabled(preflight.is_ok() && !proof_busy, egui::Button::new("Start Export"));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("test-export-start"), submit.rect)
                    });
                    start = submit.clicked();
                    if has_pending_queue {
                        start_queue = ui.add_enabled(self.movie.queue_edit.is_none() && !proof_busy, egui::Button::new("Render Queue")).clicked();
                    }
                    let preview = ui.add_enabled(!self.movie.shot_edit, egui::Button::new("Preview Framing"))
                        .on_hover_text("Open the Animation Editor in portrait or landscape. Use a short frame export to verify exact custom framing.");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-export-preview-framing"), preview.rect));
                    preview_framing = preview.clicked();
                    close = ui.button("Close").clicked();
                });
            }
        });

        #[cfg(target_os = "windows")]
        if browse {
            if let Some(path) = rfd::FileDialog::new()
                .set_directory(&self.project.root)
                .set_file_name("Shot_1.mp4")
                .add_filter("MP4 video", &["mp4"])
                .save_file()
            {
                self.movie.destination = path.to_string_lossy().into_owned();
            }
        }

        if close || res.should_close() || preview_framing {
            self.movie.open = false;
        }
        if preview_framing {
            let [width, height] = self.movie.output_size();
            self.animation_workspace.portrait = width < height;
            self.open_animation_editor();
        }
        if let Some(item) = request_proof {
            self.movie.proof_image = None;
            self.movie.proof_error = self.start_movie_proof(item, ctx).err().map(|error| format!("{error:#}"));
        }
        if start {
            self.movie.active_queue_index = None;
            let result = self.movie.options(&self.project.root)
                .and_then(|opts| self.start_movie(opts, ctx));
            if let Err(error) = result {
                self.movie.error = Some(format!("{error:#}"));
            }
        }
        if start_queue {
            if let Some(idx) = self.movie.queue.jobs.iter().position(|j| j.status == MrqJobStatus::Pending) {
                self.start_queue_job(idx, ctx);
            }
        }
    }

    fn movie_snapshot(&mut self, opts: &Options) -> Result<MovieScene> {
        if let Some(issue) = &self.project_settings.load_error {
            anyhow::bail!("{issue}. Repair project-settings.re5.json and reopen the project before export.");
        }
        opts.validate_display_lut(self.project_settings.lut_error.as_deref())?;
        self.prepare_asset_modes(false);
        let physics = super::physics_inputs(&self.project, |_, a| self.meshes.get(a.asset));
        let has_grounding = self.project.actors.iter().any(|actor| actor.visible && actor.landscape_foot_ik);
        let physics_ground = (!physics.is_empty() || has_grounding)
            .then(|| self.project.physics_landscape()).flatten()
            .map(|(_, map, terrain)| (map, terrain.clone()));
        let rigs = movie_rigs(&self.project);
        let dialogue = if opts.format == ExportFormat::Mp4 {
            crate::audio::render_mix(&self.project.root, &self.project.sequence, opts.shot_edit, opts.first, opts.last)?
        } else {
            None
        };
        let captions = match &opts.caption_srt {
            Some(path) => captions::load(path, self.project.sequence.fps, opts.first, opts.last)?,
            None => None,
        };
        Ok(MovieScene {
            actors: self.project.actors.clone(),
            rigs,
            meshes: self
                .project
                .actors
                .iter()
                .enumerate()
                .map(|(i, actor)| {
                    if !actor.visible || actor.scene.is_some() {
                        return None;
                    }
                    self.asset_modes
                        .mesh_for(&self.project, None, i)
                        .or_else(|| self.meshes.get(actor.asset))
                        .cloned()
                })
                .collect(),
            sequence: self.project.sequence.clone(),
            blueprint: self.project.blueprint.clone(),
            widget_blueprint: if opts.widget_overlay { self.project.widget_blueprint.clone() } else { Default::default() },
            camera: self.camera,
            view: self.free_view_config(),
            exposure_ev: self.viewport_exposure_ev(),
            display_grade: self.display_grade(),
            outdoor: self.project.outdoor,
            unlit: self.gpu.unlit,
            cinematic_shadows: opts.cinematic_shadows,
            ambient_occlusion: opts.ambient_occlusion,
            baked_shadow: self.active_baked_shadow(),
            room_lighting: self.active_room_lighting(),
            environment: if self.project.sequence.environment.is_some() {
                Some(self.active_environment_probe().context(
                    "HDRI is not ready. Check Window → Environment Light Mixer → HDRI Lighting."
                )?)
            } else { None },
            dents: crate::editor::impact_meshes::MovieDents::new(&self.project, &physics),
            physics: crate::physics::Playback::new(physics).into(),
            physics_ground,
            dialogue,
            captions,
        })
    }

    pub(in crate::editor) fn render_shot_monitor(
        &mut self,
        monitor: &mut Option<Viewport>,
        size: [u32; 2],
        shot: crate::sequence::ShotTime,
    ) -> Result<egui::TextureId> {
        let mut options = Options::for_format(
            &self.project.root, "monitor", [2, 2], 0, 0, ExportFormat::PngSequence,
        )?;
        options.cinematic_shadows =
            self.chrome.performance.shadow_tier >= crate::viewport::CINEMATIC_SHADOW_TIER;
        options.ambient_occlusion = self.chrome.show.post.ambient_occlusion;
        let scene = self.movie_snapshot(&options)?;
        let preview = monitor.get_or_insert_with(|| Viewport::new(&self.gpu.render_state()));
        preview.sync_color_lut(&self.gpu);
        preview.set_baked_shadow(scene.baked_shadow.clone());
        scene.render_at_camera(preview, size, shot.source, shot.source_sample(shot.subframe), shot.camera, None)?;
        preview.texture_id().context("No Shot Edit display texture")
    }

    fn apply_movie_composure(&self, opts: &mut Options) {
        if opts.composure.is_none() && self.composure.stack.enabled_in_export {
            opts.composure = Some(self.composure.stack.clone());
        }
    }

    fn start_movie(&mut self, opts: Options, ctx: &egui::Context) -> Result<()> {
        self.start_labeled_movie(opts, "Direct export", ctx)
    }

    fn start_labeled_movie(&mut self, mut opts: Options, label: &str, ctx: &egui::Context) -> Result<()> {
        let started = Instant::now();
        self.apply_movie_composure(&mut opts);
        let state = self.gpu.render_state();
        let mut report = report::Report::from_options(label, &opts, self.project.sequence.fps, &state.adapter.get_info());
        let preparation = (|| {
            ensure!(self.movie.job.is_none(), "An export is already running");
            ensure!(self.movie.proof_job.is_none(), "Wait for the export frame preview or cancel it");
            check_export_msaa(opts.hardware_msaa, self.gpu.hardware_msaa_supported())?;
            report.preflight(&opts.preflight(&self.project.sequence)?);
            self.movie_snapshot(&opts)
        })();
        let scene = match preparation {
            Ok(scene) => scene,
            Err(error) => {
                report.reject(&error, started.elapsed());
                self.movie.last_report = Some(report);
                return Err(error);
            }
        };
        let seed = self.gpu.capture_pipeline_seed();
        let total = opts.total();
        let counts = Arc::new(Progress::default());
        let worker_counts = Arc::clone(&counts);
        let (tx, finished) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("re5-movie-export".into())
            .spawn(move || {
                let result = export_movie_inner(&scene, &state, &opts, &worker_counts, Some(&seed));
                worker_counts.finish_clock(started.elapsed());
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .context("start Sequencer export worker");
        if let Err(error) = worker {
            report.reject(&error, started.elapsed());
            self.movie.last_report = Some(report);
            return Err(error);
        }
        self.movie.error = None;
        self.movie.job = Some(MovieJob {
            counts,
            total,
            started,
            report,
            finished,
        });
        self.status = (true, "Rendering Sequencer output…".into());
        Ok(())
    }

    fn start_queue_job(&mut self, index: usize, ctx: &egui::Context) {
        let Some(item) = self.movie.queue.jobs.get(index).cloned() else {
            return;
        };
        let start = Instant::now();
        let res = match Options::from_mrq_item(&self.project.root, &item) {
            Ok(opts) => self.start_labeled_movie(opts, &item.label, ctx),
            Err(error) => {
                let mut report = report::Report::from_item(&self.project.root, &item, self.project.sequence.fps,
                    &self.gpu.render_state().adapter.get_info());
                report.reject(&error, start.elapsed());
                self.movie.last_report = Some(report);
                Err(error)
            }
        };
        match res {
            Ok(()) => {
                if let Some(job) = self.movie.queue.jobs.get_mut(index) {
                    job.status = MrqJobStatus::Running;
                    job.error = None;
                }
                self.movie.active_queue_index = Some(index);
            }
            Err(err) => {
                self.movie.queue.fail(index, &err);
                self.movie.queue.jobs[index].last_report = self.movie.last_report.clone();
                self.movie.error = Some(format!("{err:#}"));
            }
        }
    }
}

fn export_field(ui: &mut egui::Ui, label: &str) {
    ui.allocate_ui_with_layout(egui::vec2(112., 27.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.add(egui::Label::new(label).truncate());
    });
}

fn check_cancel(progress: &Progress) -> Result<()> {
    if progress.cancel.load(Relaxed) {
        Err(ExportCancelled.into())
    } else {
        Ok(())
    }
}

fn publish_frame_sequence(
    destination: &Path, frames: Vec<(u32, tempfile::TempPath)>, ext: &str, progress: &Progress,
) -> Result<PathBuf> {
    progress.set_phase(ExportPhase::Publishing);
    check_cancel(progress)?;
    std::fs::create_dir(destination).with_context(|| format!("Create new folder {}", destination.display()))?;
    let mut written = Vec::new();
    for (frame, file) in frames {
        let path = destination.join(format!("frame_{frame:04}.{ext}"));
        if let Err(error) = file.persist_noclobber(&path) {
            let partial = written.into_iter().fold(false, |failed, path| {
                match std::fs::remove_file(path) {
                    Ok(()) => failed,
                    Err(e) => failed || e.kind() != std::io::ErrorKind::NotFound,
                }
            });
            let _ = std::fs::remove_dir(destination);
            if partial {
                return Err(error).context(PartialSequencePublication(destination.to_owned()));
            }
            return Err(error).with_context(|| format!("Publish frame {}", path.display()));
        }
        written.push(path);
    }
    Ok(destination.to_owned())
}

fn render_frames(
    scene: &MovieScene,
    viewport: &mut Viewport,
    opts: &Options,
    progress: &Progress,
    size: [u32; 2],
    begin: u32,
    mut output: impl FnMut(&mut Viewport, &mut Option<wgpu::Buffer>, u32) -> Result<()>,
) -> Result<()> {
    progress.set_phase(ExportPhase::Frames);
    viewport.set_baked_shadow(scene.baked_shadow.clone());
    let mut staging = None;
    let edit = opts.shot_edit.then(|| scene.sequence.shot_edit_map());
    for frame in begin..=opts.last {
        check_cancel(progress)?;
        let shot = edit.as_ref().map(|map| {
            map.at(frame, scene.sequence.camera_cuts()).context("Missing shot at export frame")
        }).transpose()?;
        let camera_index = shot.map_or_else(|| scene.sequence.cut_at(frame), |record| record.camera);
        let reference = shot.map_or(frame as f32, |time| time.source_sample(time.subframe));
        let cam_settings = camera_index.and_then(|idx| scene.actors.get(idx))
            .and_then(|actor| actor.scene_at(scene.sequence.dilated_frame(reference)))
            .and_then(|scene| match scene {
                SceneActor::Camera(settings) | SceneActor::CineCamera(settings) => Some(settings),
                _ => None,
            });
        let shutter = opts.shutter.for_camera(cam_settings);
        if shutter.vector_mode() {
            if frame == begin {
                progress.samples.store(1, Relaxed);
                progress.sample.store(1, Relaxed);
            }
            let source = shot.map_or(frame, |record| record.source);
            let camera = shot.map_or_else(|| scene.sequence.cut_at(frame), |record| record.camera);
            let fallback = shot.map_or(frame as f32, |record| record.source_sample(record.subframe));
            let window = shutter.vector_exposure(&scene.sequence, frame, shot);
            let center = window.map_or(fallback, |(_, _, center)| center);
            scene.render_at_camera_with_velocity(
                viewport, size, source, center, camera, None,
                window.map(|(open, close, _)| (open, close)),
            )?;
            output(viewport, &mut staging, frame)?;
            record_frame(progress)?;
            continue;
        }
        let exposure = shot.map_or_else(|| shutter.times(&scene.sequence, frame), |time| shutter.edit_times(time));
        let (times, n) = preserve_export_coverage(exposure, shutter.samples);
        if frame == begin {
            progress.samples.store(n as u32, Relaxed);
        }
        for (i, &time) in times[..n].iter().enumerate() {
            check_cancel(progress)?;
            if frame == begin {
                progress.sample.store((i + 1) as u32, Relaxed);
            }
            let temporal = (n > 1).then_some((i, n));
            if let Some(shot) = shot {
                scene.render_at_camera(viewport, size, shot.source, time, shot.camera, temporal)?;
            } else {
                scene.render(viewport, size, frame, time, temporal)?;
            }
        }
        output(viewport, &mut staging, frame)?;
        record_frame(progress)?;
    }
    Ok(())
}

fn record_frame(progress: &Progress) -> Result<()> {
    let _finished = progress.written.fetch_add(1, Relaxed) + 1;
    #[cfg(test)]
    if progress.stop_after.load(Relaxed) == _finished {
        progress.cancel.store(true, Relaxed);
        check_cancel(progress)?;
    }
    Ok(())
}

enum FrameSink {
    Atomic { folder: tempfile::TempDir, frames: Vec<(u32, tempfile::TempPath)> },
    Resumable(checkpoint::Checkpoint),
}

impl FrameSink {
    fn new(opts: &Options, ext: &str, progress: &Progress) -> Result<Self> {
        if let Some(key) = &opts.resume_key {
            let journal = checkpoint::Checkpoint::open(&opts.path, key, opts.first, opts.last, ext)?;
            let verified = journal.next() - opts.first;
            progress.reused.store(verified, Relaxed);
            progress.written.store(verified, Relaxed);
            progress.checkpoint_published.store(verified, Relaxed);
            let remaining = (opts.last + 1) - journal.next();
            if remaining > 0 {
                storage::check_folder(journal.stage_dir(), opts.minimum_storage_bytes(remaining))?;
            }
            eprintln!("Rust3D MRQ: verified {} existing {ext} frame(s) in {}",
                journal.next() - opts.first, opts.path.display());
            Ok(Self::Resumable(journal))
        } else {
            let folder = tempfile::Builder::new().prefix(".rust3d-frames-")
                .tempdir_in(storage::parent(&opts.path))?;
            Ok(Self::Atomic { folder, frames: Vec::new() })
        }
    }

    fn first_unfinished(&self, opts: &Options, progress: &Progress) -> u32 {
        let begin = match self {
            Self::Atomic { .. } => opts.first,
            Self::Resumable(journal) => journal.next(),
        };
        progress.written.store(begin - opts.first, Relaxed);
        begin
    }

    fn stage(&self) -> Result<tempfile::NamedTempFile> {
        let dir = match self {
            Self::Atomic { folder, .. } => folder.path(),
            Self::Resumable(journal) => journal.stage_dir(),
        };
        Ok(tempfile::NamedTempFile::new_in(dir)?)
    }

    fn store(&mut self, frame: u32, file: tempfile::TempPath, progress: &Progress) -> Result<()> {
        match self {
            Self::Atomic { frames, .. } => {
                frames.push((frame, file));
                Ok(())
            }
            Self::Resumable(journal) => {
                journal.store(frame, file)?;
                progress.checkpoint_published.fetch_add(1, Relaxed);
                Ok(())
            }
        }
    }

    fn finish(self, opts: &Options, ext: &str, progress: &Progress) -> Result<PathBuf> {
        match self {
            Self::Atomic { folder: _keep_alive, frames } => publish_frame_sequence(&opts.path, frames, ext, progress),
            Self::Resumable(journal) => {
                ensure!(journal.next() == opts.last + 1, "Frame checkpoint is incomplete");
                Ok(opts.path.clone())
            }
        }
    }
}

#[cfg(test)]
fn render_png_sequence(
    scene: &MovieScene,
    viewport: &mut Viewport,
    opts: &Options,
    progress: &Progress,
    size: [u32; 2],
) -> Result<PathBuf> {
    let sink = FrameSink::new(opts, "png", progress)?;
    render_png_into(scene, viewport, opts, progress, size, sink)
}

/// Resolve display pixels exactly once, before any file codec or preview scaling.
struct DisplayReadback {
    pixels: Vec<u8>,
    widget_pixels: Vec<u8>,
    final_composite: Vec<u8>,
    spatial: Option<spatial_aa::Resolve>,
    overlay: Option<widget_overlay::Overlay>,
}

impl DisplayReadback {
    fn new(scene: &MovieScene, opts: &Options, size: [u32; 2]) -> Result<Self> {
        Ok(Self {
            pixels: Vec::new(),
            widget_pixels: Vec::new(),
            final_composite: Vec::new(),
            spatial: (size != opts.size).then(|| spatial_aa::Resolve::new(size, opts.size)).transpose()?,
            overlay: opts.widget_overlay.then(|| widget_overlay::Overlay::new(&scene.widget_blueprint, opts.size))
                .transpose()?.flatten(),
        })
    }

    fn read(&mut self, viewport: &mut Viewport, staging: &mut Option<wgpu::Buffer>,
        size: [u32; 2], opts: &Options, progress: &Progress,
    ) -> Result<&[u8]> {
        self.pixels.clear();
        viewport.read_rgba(size, staging, &mut self.pixels)?;
        check_cancel(progress)?;
        let image = if let Some(resolve) = &mut self.spatial {
            resolve.frame(&self.pixels)?
        } else {
            self.pixels.as_slice()
        };
        let image = if let Some(overlay) = &self.overlay {
            self.widget_pixels.clear();
            self.widget_pixels.extend_from_slice(image);
            overlay.composite(&mut self.widget_pixels)?;
            self.widget_pixels.as_slice()
        } else { image };
        if let Some(stack) = &opts.composure {
            self.final_composite = stack.composite_rgba(opts.size[0], opts.size[1], image);
            Ok(self.final_composite.as_slice())
        } else {
            Ok(image)
        }
    }
}

fn render_png_into(
    scene: &MovieScene,
    viewport: &mut Viewport,
    opts: &Options,
    progress: &Progress,
    size: [u32; 2],
    mut sink: FrameSink,
) -> Result<PathBuf> {
    use image::{ExtendedColorType, ImageEncoder};
    let begin = sink.first_unfinished(opts, progress);
    let mut display = DisplayReadback::new(scene, opts, size)?;
    render_frames(scene, viewport, opts, progress, size, begin, |viewport, staging, frame| {
        let [width, height] = opts.size;
        let image = display.read(viewport, staging, size, opts, progress)?;
        let mut file = sink.stage()?;
        image::codecs::png::PngEncoder::new(file.as_file_mut()).write_image(
            image,
            width, height, ExtendedColorType::Rgba8,
        )?;
        sink.store(frame, file.into_temp_path(), progress)
    })?;
    sink.finish(opts, "png", progress)
}

#[inline]
fn srgb_to_linear(c: u8) -> f32 {
    let s = c as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn resample_rgba_nearest(src: &[u8], src_size: [u32; 2], dst_size: [u32; 2]) -> Vec<u8> {
    if src_size == dst_size {
        return src.to_vec();
    }
    let [sw, sh] = src_size;
    let [dw, dh] = dst_size;
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    for y in 0..dh {
        let sy = ((y as u64 * sh as u64) / dh.max(1) as u64).min(sh.saturating_sub(1) as u64) as usize;
        for x in 0..dw {
            let sx = ((x as u64 * sw as u64) / dw.max(1) as u64).min(sw.saturating_sub(1) as u64) as usize;
            let si = (sy * sw as usize + sx) * 4;
            let di = (y as usize * dw as usize + x as usize) * 4;
            out[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    out
}

fn camera_basis_axes(cam: OrbitCamera, aspect: f32, cfg: ViewConfig) -> (glam::Vec3, glam::Vec3, glam::Vec3, glam::Vec3) {
    let (eye, fwd) = cam.ray_for(aspect, glam::Vec2::ZERO, cfg);
    let (_, rx) = cam.ray_for(aspect, glam::Vec2::X, cfg);
    let (_, uy) = cam.ray_for(aspect, glam::Vec2::Y, cfg);
    let sx = rx / rx.dot(fwd).abs().max(1e-6) - fwd;
    let sy = uy / uy.dot(fwd).abs().max(1e-6) - fwd;
    let x_axis = sx / sx.length_squared().max(1e-8);
    let y_axis = sy / sy.length_squared().max(1e-8);
    (eye, fwd, x_axis, y_axis)
}

fn render_exr_sequence(
    scene: &MovieScene,
    viewport: &mut Viewport,
    opts: &Options,
    progress: &Progress,
    size: [u32; 2],
    mut sink: FrameSink,
) -> Result<PathBuf> {
    let begin = sink.first_unfinished(opts, progress);
    let linear = opts.linear_beauty();
    viewport.linear_capture = linear;
    viewport.transparent_capture = linear && opts.aov.beauty_mode == ExrBeauty::SceneLinearAlpha;
    let mut linear_staging = None;
    let mut beauty_px = Vec::new();
    let mut pass_px = Vec::new();
    let mut display = (!linear && opts.aov.beauty)
        .then(|| DisplayReadback::new(scene, opts, size)).transpose()?;
    let edit = opts.shot_edit.then(|| scene.sequence.shot_edit_map());
    let [width, height] = opts.size;
    let pixel_count = (width as usize) * (height as usize);
    let ptype = if opts.aov.half_float {
        crate::exr::PixelType::Half
    } else {
        crate::exr::PixelType::Float
    };
    let aspect = width as f32 / height.max(1) as f32;

    render_frames(scene, viewport, opts, progress, size, begin, |viewport, staging, frame| {
        let mut beauty = std::array::from_fn(|_| Vec::new());
        if linear {
            beauty_px.clear();
            viewport.read_linear_rgba(size, &mut linear_staging, &mut beauty_px)?;
            beauty = spatial_aa::linear_exr_channels(size, opts.size, &beauty_px)?;
        } else if let Some(display) = &mut display {
            let image = display.read(viewport, staging, size, opts, progress)?;

            beauty = [Vec::with_capacity(pixel_count), Vec::with_capacity(pixel_count),
                Vec::with_capacity(pixel_count), Vec::with_capacity(pixel_count)];
            for pixel in image.chunks_exact(4) {
                for (channel, &encoded) in beauty[..3].iter_mut().zip(pixel) {
                    channel.push(srgb_to_linear(encoded));
                }
                beauty[3].push(pixel[3] as f32 / 255.0);
            }
        }
        let [ch_r, ch_g, ch_b, ch_a] = beauty;

        let shot = edit.as_ref().and_then(|map| map.at(frame, scene.sequence.camera_cuts()));
        let (source, sample_t, cam_idx) = shot.map_or(
            (frame, frame as f32, scene.sequence.cut_at(frame)),
            |s| (s.source, s.source_sample(s.subframe), s.camera),
        );

        let mut ch_z = Vec::new();
        if opts.aov.depth || opts.aov.motion_vectors {
            viewport.set_view_mode(crate::viewport::ViewMode::SceneDepth);
            pass_px.clear();
            scene.render_at_camera(viewport, size, source, sample_t, cam_idx, None)?;
            viewport.read_rgba(size, staging, &mut pass_px)?;
            let depth_rgba = resample_rgba_nearest(&pass_px, size, opts.size);
            ch_z.resize(pixel_count, 0.0);
            for i in 0..pixel_count {
                let val = srgb_to_linear(depth_rgba[i * 4]);
                ch_z[i] = (257.0_f32.powf((1.0 - val).clamp(0.0, 1.0)) - 1.0).max(0.0);
            }
        }

        let mut ch_mvx = Vec::new();
        let mut ch_mvy = Vec::new();
        if opts.aov.motion_vectors {
            ch_mvx.resize(pixel_count, 0.0);
            ch_mvy.resize(pixel_count, 0.0);
            let cur_tf = scene.transforms_at(sample_t);
            let (cur_cam, cur_cfg) = scene.view_at_camera(cam_idx, sample_t, &cur_tf);
            let prev_t = (sample_t - 1.0).max(0.0);
            let prev_cam_idx = if frame > opts.first {
                edit.as_ref()
                    .and_then(|map| map.at(frame.saturating_sub(1), scene.sequence.camera_cuts()).map(|s| (s.camera, s.source_sample(s.subframe))))
                    .unwrap_or_else(|| (scene.sequence.cut_at(frame.saturating_sub(1)), prev_t))
            } else {
                (cam_idx, sample_t)
            };
            let prev_tf = scene.transforms_at(prev_cam_idx.1);
            let (prev_cam, prev_cfg) = scene.view_at_camera(prev_cam_idx.0, prev_cam_idx.1, &prev_tf);
            let (_, cur_fwd) = cur_cam.ray_for(aspect, glam::Vec2::ZERO, cur_cfg);
            let (prev_eye, prev_fwd, prev_x, prev_y) = camera_basis_axes(prev_cam, aspect, prev_cfg);
            for y in 0..height {
                let ndc_y = 1.0 - 2.0 * ((y as f32 + 0.5) / height as f32);
                for x in 0..width {
                    let i = (y as usize) * (width as usize) + (x as usize);
                    let dist = ch_z[i].clamp(0.01, 255.0);
                    let ndc_x = 2.0 * ((x as f32 + 0.5) / width as f32) - 1.0;
                    let (orig, dir) = cur_cam.ray_for(aspect, glam::vec2(ndc_x, ndc_y), cur_cfg);
                    let t = dist / dir.dot(cur_fwd).abs().max(1e-5);
                    let world = orig + dir * t;
                    let rel = world - prev_eye;
                    let pz = rel.dot(prev_fwd);
                    if pz > 1e-4 {
                        let p_ndc_x = rel.dot(prev_x) / pz;
                        let p_ndc_y = rel.dot(prev_y) / pz;
                        let prev_px_x = (p_ndc_x * 0.5 + 0.5) * width as f32;
                        let prev_px_y = (0.5 - p_ndc_y * 0.5) * height as f32;
                        ch_mvx[i] = prev_px_x - (x as f32 + 0.5);
                        ch_mvy[i] = prev_px_y - (y as f32 + 0.5);
                    }
                }
            }
        }

        let mut ch_nx = Vec::new();
        let mut ch_ny = Vec::new();
        let mut ch_nz = Vec::new();
        if opts.aov.normals {
            viewport.set_view_mode(crate::viewport::ViewMode::WorldNormal);
            pass_px.clear();
            scene.render_at_camera(viewport, size, source, sample_t, cam_idx, None)?;
            viewport.read_rgba(size, staging, &mut pass_px)?;
            let norm_rgba = resample_rgba_nearest(&pass_px, size, opts.size);
            ch_nx.resize(pixel_count, 0.0);
            ch_ny.resize(pixel_count, 0.0);
            ch_nz.resize(pixel_count, 0.0);
            for i in 0..pixel_count {
                let b = i * 4;
                ch_nx[i] = srgb_to_linear(norm_rgba[b]) * 2.0 - 1.0;
                ch_ny[i] = srgb_to_linear(norm_rgba[b + 1]) * 2.0 - 1.0;
                ch_nz[i] = srgb_to_linear(norm_rgba[b + 2]) * 2.0 - 1.0;
            }
        }

        let mut ch_idr = Vec::new();
        let mut ch_idg = Vec::new();
        let mut ch_idb = Vec::new();
        if opts.aov.object_id {
            viewport.set_view_mode(crate::viewport::ViewMode::ActorColors);
            pass_px.clear();
            scene.render_at_camera(viewport, size, source, sample_t, cam_idx, None)?;
            viewport.read_rgba(size, staging, &mut pass_px)?;
            let id_rgba = resample_rgba_nearest(&pass_px, size, opts.size);
            ch_idr.resize(pixel_count, 0.0);
            ch_idg.resize(pixel_count, 0.0);
            ch_idb.resize(pixel_count, 0.0);
            for i in 0..pixel_count {
                let b = i * 4;
                ch_idr[i] = srgb_to_linear(id_rgba[b]);
                ch_idg[i] = srgb_to_linear(id_rgba[b + 1]);
                ch_idb[i] = srgb_to_linear(id_rgba[b + 2]);
            }
        }

        // Restore main shading mode for the next frame's beauty pass.
        viewport.set_view_mode(if scene.unlit {
            crate::viewport::ViewMode::Unlit
        } else {
            crate::viewport::ViewMode::Lit
        });

        let mut channels = Vec::new();
        if opts.aov.beauty {
            channels.push(crate::exr::ExrChannel { name: "R", pixel_type: ptype, data: &ch_r });
            channels.push(crate::exr::ExrChannel { name: "G", pixel_type: ptype, data: &ch_g });
            channels.push(crate::exr::ExrChannel { name: "B", pixel_type: ptype, data: &ch_b });
            channels.push(crate::exr::ExrChannel { name: "A", pixel_type: ptype, data: &ch_a });
        }
        if opts.aov.depth {
            channels.push(crate::exr::ExrChannel { name: "Z", pixel_type: crate::exr::PixelType::Float, data: &ch_z });
        }
        if opts.aov.normals {
            channels.push(crate::exr::ExrChannel { name: "N.X", pixel_type: ptype, data: &ch_nx });
            channels.push(crate::exr::ExrChannel { name: "N.Y", pixel_type: ptype, data: &ch_ny });
            channels.push(crate::exr::ExrChannel { name: "N.Z", pixel_type: ptype, data: &ch_nz });
        }
        if opts.aov.object_id {
            channels.push(crate::exr::ExrChannel { name: "ObjectID.R", pixel_type: ptype, data: &ch_idr });
            channels.push(crate::exr::ExrChannel { name: "ObjectID.G", pixel_type: ptype, data: &ch_idg });
            channels.push(crate::exr::ExrChannel { name: "ObjectID.B", pixel_type: ptype, data: &ch_idb });
        }
        if opts.aov.motion_vectors {
            channels.push(crate::exr::ExrChannel { name: "Motion.X", pixel_type: ptype, data: &ch_mvx });
            channels.push(crate::exr::ExrChannel { name: "Motion.Y", pixel_type: ptype, data: &ch_mvy });
        }
        ensure!(!channels.is_empty(), "Enable at least one AOV channel for EXR export");

        let temp_path = sink.stage()?.into_temp_path();
        crate::exr::write_exr(
            &temp_path,
            width,
            height,
            &channels,
            Some((
                (scene.sequence.timecode.start_frame_offset + i64::from(frame)).max(0) as u32,
                scene.sequence.fps,
                scene.sequence.timecode.drop_frame,
            )),
            linear,
        )?;
        sink.store(frame, temp_path, progress)
    })?;

    sink.finish(opts, "exr", progress)
}

#[cfg(test)]
fn export_movie(
    scene: &MovieScene,
    state: &egui_wgpu::RenderState,
    opts: &Options,
    progress: &Progress,
) -> Result<PathBuf> {
    export_movie_inner(scene, state, opts, progress, None)
}

fn validate_capture_scene(scene: &MovieScene, state: &egui_wgpu::RenderState) -> Result<()> {
    ensure!(
        crate::water::supported(state.adapter.get_info().backend)
            || !scene.actors.iter().any(|a| a.visible && matches!(a.scene,Some(crate::project::SceneActor::WaterLake(_)))),
        "The scene contains water, but this graphics backend cannot render it. On Windows, restart with DirectX 12."
    );
    Ok(())
}

fn new_movie_capture(
    state: &egui_wgpu::RenderState, seed: Option<&crate::viewport::CapturePipelineSeed>,
    opts: &Options, size: [u32; 2], progress: &Progress,
) -> Result<Viewport> {
    let max_axis = state.device.limits().max_texture_dimension_2d;
    ensure!(size.into_iter().all(|axis| axis <= max_axis),
        "Capture resolution exceeds this GPU's texture limit; lower the output dimensions or turn off 125% Render Scale.");
    progress.set_phase(ExportPhase::Pipelines);
    check_cancel(progress)?;
    let mut viewport = match seed {
        Some(seed) => Viewport::new_capture_with_seed(state, seed)
            .context("The render device changed. Start the export again.")?,
        None => Viewport::new_capture(state),
    };
    check_cancel(progress)?;
    ensure!(viewport.drawable_size(size) == size,
        "Capture resolution exceeds this GPU's texture limit; lower the output dimensions or turn off 125% Render Scale.");
    check_export_msaa(opts.hardware_msaa, viewport.hardware_msaa_supported())?;
    viewport.msaa4 = opts.hardware_msaa;
    Ok(viewport)
}

fn export_movie_inner(
    scene: &MovieScene,
    state: &egui_wgpu::RenderState,
    opts: &Options,
    progress: &Progress,
    seed: Option<&crate::viewport::CapturePipelineSeed>,
) -> Result<PathBuf> {
    progress.set_phase(ExportPhase::Preparing);
    check_cancel(progress)?;
    opts.preflight(&scene.sequence)?;
    if opts.resume_key.is_none() {
        storage::check(&opts.path, opts.minimum_storage_bytes(opts.total()))?;
    }
    validate_capture_scene(scene, state)?;
    if opts.linear_beauty() && opts.aov.beauty_mode == ExrBeauty::SceneLinearAlpha {
        ensure!(!scene.actors.iter().any(|a| a.visible && matches!(a.scene, Some(SceneActor::WaterLake(_)))),
            "Transparent EXR does not yet support Water Lake. Hide the lake or choose an opaque export.");
    }
    let render_size = capture_size(opts.size, opts.supersample);
    let capture_viewport = || new_movie_capture(state, seed, opts, render_size, progress);
    if opts.format == ExportFormat::PngSequence {
        let sink = FrameSink::new(opts, "png", progress)?;
        if sink.first_unfinished(opts, progress) > opts.last {
            return sink.finish(opts, "png", progress);
        }
        return render_png_into(scene, &mut capture_viewport()?, opts, progress, render_size, sink);
    }
    if opts.format == ExportFormat::ExrSequence {
        let sink = FrameSink::new(opts, "exr", progress)?;
        if sink.first_unfinished(opts, progress) > opts.last {
            return sink.finish(opts, "exr", progress);
        }
        return render_exr_sequence(scene, &mut capture_viewport()?, opts, progress, render_size, sink);
    }
    progress.set_phase(ExportPhase::Encoder);
    let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let [width, height] = opts.size;
    // Tag the converted frames, not just the muxer options: scale may leave
    // the encoder with unspecified RGB primaries and transfer metadata.
    let scale_filter = "scale=in_range=full:out_range=limited:out_color_matrix=bt709,format=yuv420p,setparams=range=limited:color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709";
    let mut display = DisplayReadback::new(scene, opts, render_size)?;
    let mut command = Command::new(ffmpeg);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-video_size",
        ])
        .arg(format!("{width}x{height}"))
        .arg("-framerate")
        .arg(scene.sequence.fps.to_string())
        .args(["-i", "pipe:0"]);
    let audio_file = scene
        .dialogue
        .as_ref()
        .map(|bytes| -> Result<_> {
            let mut file = tempfile::Builder::new().suffix(".wav").tempfile()?;
            file.write_all(bytes)?;
            file.flush()?;
            Ok(file.into_temp_path())
        })
        .transpose()?;
    let caption_file = scene.captions.as_ref().map(|srt| -> Result<_> {
        let mut file = tempfile::Builder::new().suffix(".srt").tempfile()?;
        file.write_all(srt.as_bytes())?;
        file.flush()?;
        Ok(file.into_temp_path())
    }).transpose()?;
    if let Some(file) = &audio_file {
        command.arg("-i").arg(file);
    }
    if let Some(file) = &caption_file {
        command.args(["-f", "srt", "-i"]).arg(file);
    }
    command.args(["-map", "0:v:0"]);
    if audio_file.is_some() {
        command.args(["-map", "1:a:0", "-c:a", "aac", "-b:a", "160k", "-ar", "48000"]);
    } else {
        command.arg("-an");
    }
    if caption_file.is_some() {
        let input = if audio_file.is_some() { "2:s:0" } else { "1:s:0" };
        command.args(["-map", input, "-c:s", "mov_text", "-disposition:s:0", "default"]);
    }
    command.args([
        "-filter_threads",
        "1",
        "-vf",
        scale_filter,
        "-c:v",
        "libx264",
        "-preset",
        "fast",
        "-crf",
        "18",
        "-threads",
        "4",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "iec61966-2-1",
        "-color_range",
        "tv",
        "-movflags",
        "+faststart+write_colr",
        "-f",
        "mp4",
    ]);
    encoder::encode_mp4(&mut command, &opts.path, progress, |mut input| {
        // Start FFmpeg before expensive shader compilation so a missing executable
        // is reported immediately rather than looking like a frozen first frame.
        let mut viewport = capture_viewport()?;
        render_frames(scene, &mut viewport, opts, progress, render_size, opts.first, |viewport, staging, _| {
            if display.spatial.is_none() && display.overlay.is_none() && opts.composure.is_none() {
                return viewport.read_rgba(render_size, staging, &mut input).context("send frame to FFmpeg");
            }
            let image = display.read(viewport, staging, render_size, opts, progress)?;
            input.write_all(image).context("send resolved frame to FFmpeg")
        })
    })
}

pub(crate) fn run_headless_mrq(queue_path: &Path, project_override: Option<&Path>, resume_frames: bool) -> Result<()> {
    let mut queue = MrqQueueFile::load(queue_path)
        .with_context(|| format!("Read MRQ queue file {}", queue_path.display()))?;
    let project_dir = project_override
        .map(PathBuf::from)
        .or_else(|| queue_path.parent().filter(|p| !p.as_os_str().is_empty()).map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let root = crate::project::Project::workspace_path(&project_dir).canonicalize()?;
    let eligible = |job: &MrqQueueItem| job.status == MrqJobStatus::Pending
        || resume_frames && job.format != ExportFormat::Mp4
            && matches!(job.status, MrqJobStatus::Interrupted | MrqJobStatus::Partial | MrqJobStatus::Failed)
            && checkpoint::exists(&root.join(job.output.trim()));
    let check_inputs = resume_frames && queue.jobs.iter().any(|job| eligible(job) && job.format != ExportFormat::Mp4);
    let saved = check_inputs.then(|| checkpoint::project_key(&root)).transpose()?;
    let binary = check_inputs.then(checkpoint::executable_key).transpose()?;
    let project = crate::project::Project::open_existing(&root)?;

    let state = crate::editor::headless_graphics("headless MRQ")?;
    let mut editor = Editor::from_project(Viewport::new_capture(&state), project)?;
    // Keep the selected project LUT and device programs, but start every
    // job with fresh render targets and history, as in the editor.
    let seed = editor.gpu.capture_pipeline_seed();
    let total_pending = queue.jobs.iter().filter(|j| eligible(j)).count();
    println!("Rust3D MRQ: running {total_pending} pending job(s) from {}", queue_path.display());
    let mut attempted = 0;
    for idx in 0..queue.jobs.len() {
        if !eligible(&queue.jobs[idx]) { continue; }
        attempted += 1;
        let started = Instant::now();
        let progress = Progress::default();
        let mut report = report::Report::from_item(&root, &queue.jobs[idx], editor.project.sequence.fps,
            &state.adapter.get_info());
        queue.jobs[idx].status = MrqJobStatus::Running;
        queue.jobs[idx].error = None;
        queue.jobs[idx].last_report = Some(report.clone());
        queue.save(queue_path)?;
        let item = &queue.jobs[idx];
        println!("[{attempted}/{total_pending}] Rendering {}...", item.label);
        let outcome = Options::from_mrq_item(&root, item).and_then(|mut opts| {
            if let (Some(saved), Some(binary)) = (&saved, &binary) {
                if opts.format != ExportFormat::Mp4 {
                    let parent = storage::parent(&opts.path).canonicalize()
                        .context("Resumable output parent must already exist")?;
                    opts.path = parent.join(opts.path.file_name().context("Missing output folder name")?);
                    ensure!(!opts.path.starts_with(root.join("Content"))
                        && !opts.path.starts_with(root.join("MeshTerrainDefinitions")),
                        "Resumable output must not be written inside a project input directory");
                    opts.resume_key = Some(checkpoint::key(serde_json::to_vec(&(
                        saved, binary,
                        format!("{:?}", state.adapter.get_info()),
                        format!("{:?}", state.device.limits()),
                        format!("{:?}", state.device.features()),
                        (opts.format, opts.size, opts.first, opts.last, opts.shutter, opts.supersample,
                            opts.hardware_msaa, opts.cinematic_shadows, opts.ambient_occlusion,
                            opts.widget_overlay, opts.shot_edit, opts.aov),
                    ))?));
                }
            }
            report.preflight(&opts.preflight(&editor.project.sequence)?);
            editor.prepare_headless_environment()?;
            let scene = editor.movie_snapshot(&opts)?;
            if opts.resume_key.is_some() {
                ensure!(saved.as_ref() == Some(&checkpoint::project_key(&root)?),
                    "Saved render inputs changed while opening the project. Restart the command after saving.");
            }
            export_movie_inner(&scene, &state, &opts, &progress, Some(&seed))
        });
        report.finish(&outcome, &progress, started.elapsed());
        println!("Rust3D MRQ report: {}", serde_json::to_string(&report)?);
        queue.jobs[idx].last_report = Some(report);
        match outcome {
            Ok(out_path) => {
                queue.jobs[idx].status = MrqJobStatus::Completed;
                queue.jobs[idx].error = None;
                queue.save(queue_path)?;
                println!("  Completed -> {}", out_path.display());
            }
            Err(err) => {
                queue.fail(idx, &err);
                eprintln!("  Failed: {err:#}");
                queue.save(queue_path)?;
                return Err(err);
            }
        }
    }
    queue.save(queue_path)?;
    Ok(())
}

#[cfg(test)]
#[path = "movie_timing_test.rs"]
mod movie_timing_test;
#[cfg(test)]
#[path = "movie_color_test.rs"]
mod movie_color_test;

#[cfg(test)]
#[path = "shot_movie_test.rs"]
mod shot_movie_test;

#[cfg(test)]
#[path = "movie_cut_test.rs"]
mod movie_cut_test;

#[cfg(test)]
#[path = "face_export_test.rs"]
mod face_export_test;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::{tests::offscreen_gpu, theme},
        project::{Project, SceneActorKind, Starter},
    };
    use glam::Vec3;

    #[test]
    #[ignore = "native viewport and export adapter"]
    fn orthographic_fbx_preview_and_movie_use_same_parallel_projection() -> Result<()> {
        use crate::editor::modes::Shape;
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(folder.path())?)?;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/animated-orthographic-zoom.fbx");
        let camera = app.import_fbx_camera_file(&fixture)?;
        app.author_mesh_at(Shape::Stairs, Vec3::splat(1.4), 8, false, None,
            Some(Vec3::new(1.4, 0.65, 0.8)));
        app.project.sequence.set_cut(0, camera, &app.project.actors)?;
        app.pilot_camera = Some(camera);
        app.seek_sequence(12);
        let (preview, config) = app.displayed_view();
        assert!(matches!(config.projection, crate::viewport::Projection::CameraOrthographic { .. }));
        assert!(Editor::camera_pose_from_view(preview, config).0.distance(preview.eye()) < 1e-5);
        assert_eq!(app.project.actors[camera].lens_keys.ortho_height.len(), 25);
        // Exercise the actual Sequencer menu to add a first key on another
        // orthographic camera, without altering the imported Zoom track.
        let edit_camera = app.project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        if let Some(SceneActor::CineCamera(settings)) = &mut app.project.actors[edit_camera].scene {
            settings.orthographic_height_m = Some(3.);
        }
        let ctx = egui::Context::default();
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(960., 1200.))),
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.lens_keys_menu(ui, edit_camera, 12));
            });
        };
        for _ in 0..3 { draw(&mut app, vec![]); }
        let button = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-ortho-height-key")))
            .context("Ortho Height key button")?.center();
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(button), egui::Event::PointerButton {
                pos: button, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(app.project.actors[edit_camera].lens_keys.ortho_height.get(&12), Some(&3.));
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert!(app.project.actors[edit_camera].lens_keys.ortho_height.is_empty());
        let size = [160, 90];
        let opts = Options::new(&app.project.root, "parallel-validation.mp4", size, 0, 24)?;
        let mut scene = app.movie_snapshot(&opts)?;
        let (movie, movie_config) = scene.view_at(12, 12., &scene.transforms_at(12.));
        assert_eq!(config.projection, movie_config.projection);
        let (_, between_config) = scene.view_at(12, 12.5, &scene.transforms_at(12.5));
        assert_ne!(between_config.projection, movie_config.projection);
        let aspect = 16. / 9.;
        assert!(movie.matrix_for(aspect, movie_config).abs_diff_eq(preview.matrix_for(aspect, config), 1e-5));
        let mut viewport = Viewport::new_capture(&gpu);
        let render = |scene: &MovieScene, viewport: &mut Viewport| -> Result<Vec<u8>> {
            scene.render(viewport, size, 12, 12., None)?;
            let mut pixels = Vec::new();
            viewport.read_rgba(size, &mut None, &mut pixels)?;
            Ok(pixels)
        };
        let orthographic = render(&scene, &mut viewport)?;
        let Some(SceneActor::CineCamera(settings)) = &mut scene.actors[camera].scene else {
            panic!("missing camera");
        };
        settings.orthographic_height_m = None;
        let perspective = render(&scene, &mut viewport)?;
        assert!(orthographic.chunks_exact(4).zip(perspective.chunks_exact(4))
            .filter(|(a, b)| a != b).count() > 200);
        Ok(())
    }

    #[test]
    #[ignore = "native viewport and export adapter"]
    fn imported_camera_bank_matches_piloted_view_and_movie_frames() -> Result<()> {
        use crate::editor::modes::Shape;
        let gpu = offscreen_gpu()?;
        let adapter = gpu.adapter.get_info();
        eprintln!("FBX roll on {} ({:?})", adapter.name, adapter.backend);
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(folder.path())?)?;
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/animated-perspective-camera.fbx");
        let camera = app.import_fbx_camera_file(&fixture)?;
        app.author_mesh_at(Shape::Stairs, Vec3::new(1.6, 1., 1.), 8, false, None,
            Some(Vec3::new(1.4, 0.65, 0.8)));
        app.project.sequence.set_cut(0, camera, &app.project.actors)?;
        app.pilot_camera = Some(camera);
        app.seek_sequence(12);
        let (preview, config) = app.displayed_view();
        assert!(preview.roll.abs() > 0.2);
        let aspect = 16. / 9.;
        let (eye, angles) = Editor::camera_pose_from_view(preview, config);
        let mut pilot = app.project.actors[camera].clone();
        pilot.position = eye;
        pilot.rotation = angles;
        let copied = crate::project::orbit_view_from_transform(pilot.transform()).unwrap();
        assert!(copied.matrix_for(aspect, config).abs_diff_eq(preview.matrix_for(aspect, config), 1e-5));
        let size = [160, 90];
        let opts = Options::new(&app.project.root, "roll-validation.mp4", size, 0, 24)?;
        let mut scene = app.movie_snapshot(&opts)?;
        let (movie, movie_config) = scene.view_at(12, 12., &scene.transforms_at(12.));
        assert!(movie.matrix_for(aspect, movie_config).abs_diff_eq(preview.matrix_for(aspect, config), 1e-5));
        let (half, _) = scene.view_at(12, 12.5, &scene.transforms_at(12.5));
        assert!((half.roll - movie.roll).abs() > 1e-4);
        let mut viewport = Viewport::new_capture(&gpu);
        let render = |scene: &MovieScene, viewport: &mut Viewport, frame, time| -> Result<Vec<u8>> {
            scene.render(viewport, size, frame, time, None)?;
            let mut pixels = Vec::new();
            viewport.read_rgba(size, &mut None, &mut pixels)?;
            Ok(pixels)
        };
        let rolled = render(&scene, &mut viewport, 12, 12.)?;
        let _ = render(&scene, &mut viewport, 23, 23.)?;
        assert_eq!(rolled, render(&scene, &mut viewport, 12, 12.)?);
        let level = OrbitCamera { roll: 0., ..movie };
        let (_, rotation) = Editor::camera_pose_from_view(level, movie_config);
        scene.sequence.tracks.get_mut(&camera).unwrap().get_mut(&12).unwrap().rotation = rotation;
        let level_frame = render(&scene, &mut viewport, 12, 12.)?;
        let changed = level_frame.chunks_exact(4).zip(rolled.chunks_exact(4))
            .filter(|(a, b)| a != b).count();
        assert!(changed > 200, "only {changed} pixels changed with roll removed");
        Ok(())
    }

    #[test]
    #[ignore = "native viewport and export adapter"]
    fn landscape_foot_ik_menu_matches_movie_snapshot() -> Result<()> {
        use crate::{landscape::{GridSpec, TerrainRecord}, rig::Rig};
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("landscape-ik.vrm");
        Rig::test_double_support_avatar(&path)?;
        let mut project = Project::create(folder.path(), "Grounded viewport and movie")?;
        let asset = project.import(&path)?;
        let id = project.place(asset)?;
        project.actors[id].position.y = -0.015;
        project.create_terrain_with_record(Some(TerrainRecord::flat().with_native_heightmap(
            GridSpec::new(2, 2, [4., 4.])?, vec![32768; 4], 100.,
        )?))?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(650., 420.))),
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.landscape_foot_ik_control(ui, id));
            });
        };
        for _ in 0..2 { draw(&mut app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-landscape-foot-ik")))
            .context("missing Landscape Foot Placement control")?.center();
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert!(app.project.actors[id].landscape_foot_ik);
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert!(!app.project.actors[id].landscape_foot_ik);
        app.run_command(&ctx, super::super::commands::Action::Redo);
        assert!(app.project.actors[id].landscape_foot_ik);
        let size = [160, 90];
        let opts = Options::for_format(folder.path(), "ground-ik", size, 0, 3, ExportFormat::PngSequence)?;
        let movie = app.movie_snapshot(&opts)?;
        app.refresh_rig_poses(None);
        let viewport = app.posed_meshes.get(&id).context("viewport did not pose character")?.sample;
        let rig = movie.rigs[id].as_ref().context("movie took no character rig")?;
        let evaluated = movie.rig_pose_at(id, rig, 0., movie.transforms_at(0.)[id]);
        assert!(viewport.foot_targets.into_iter().all(|target| target.is_some()));
        assert!(viewport.landscape_pelvis_offset.y < -0.01);
        assert_eq!(viewport.landscape_pelvis_offset, evaluated.landscape_pelvis_offset);
        assert_eq!(viewport.foot_targets, evaluated.foot_targets);
        assert_eq!(viewport.landscape_pelvis_offset,
            movie.rig_pose_at(id, rig, 0.375, movie.transforms_at(0.375)[id]).landscape_pelvis_offset);
        assert_eq!(viewport.foot_targets,
            movie.rig_pose_at(id, rig, 0.375, movie.transforms_at(0.375)[id]).foot_targets);
        let mut capture = Viewport::new_capture(&gpu);
        movie.render(&mut capture, size, 0, 0., None)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires a native adapter for viewport and movie socket parity"]
    fn live_socket_prop_matches_viewport_and_movie() -> Result<()> {
        let gpu = super::super::tests::offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Live grip")?;
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import");
        let source = project.import(&fixtures.join("two-joint-arm.glb"))?;
        let target = project.import(&fixtures.join("triangle.glb"))?;
        let owner = project.place(source)?;
        let prop = project.place(target)?;
        let hierarchy = project.assets[source].mesh.rig.as_ref().unwrap().hierarchy();
        let socket = crate::skeleton::Socket {
            name: "Grip".into(),
            joint: *hierarchy.joints.last().unwrap(),
            offset: Vec3::new(0.25, 0.04, 0.),
            ..Default::default()
        };
        project.sequence.skeletons.push(crate::skeleton::Skeleton {
            name: "Character".into(), hierarchy, hip_motion: false, sockets: vec![socket], joint_aliases: Default::default(), bone_lod: None,
        });
        project.actors[owner].playback = Some(crate::rig::Playback::new(0));
        crate::skeleton::attach_live(&mut project, prop, owner, 0, "Grip")?;
        project.save()?;
        let project = Project::open_existing(&project.root)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        let size = [320, 180];
        let opts = Options::for_format(folder.path(), "live-grip", size, 0, 20, ExportFormat::PngSequence)?;
        let scene = app.movie_snapshot(&opts)?;
        let mut capture = Viewport::new_capture(&gpu);
        for frame in [0, 8, 17] {
            app.transport.seek(frame);
            let editor_world = app.actor_visual_transform(prop, &app.project.actors[prop]);
            assert!(editor_world.abs_diff_eq(scene.transforms_at(frame as f32)[prop], 1e-5));
            scene.render(&mut capture, size, frame, frame as f32, None)?;
        }
        let a = scene.transforms_at(0.)[prop];
        let b = scene.transforms_at(8.5)[prop];
        assert!(a.w_axis.truncate().distance(b.w_axis.truncate()) > 0.01);
        assert!(!app.project.sequence.tracks.contains_key(&prop));
        Ok(())
    }

    #[test]
    #[ignore = "requires a native adapter for perspective bone LOD movie output"]
    fn distance_bone_lod_changes_far_movie_mesh_only() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Far deformation movie")?;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
        let asset = project.import(&path)?;
        let actor = project.place(asset)?;
        project.actors[actor].playback = Some(crate::rig::Playback::new(0));
        let hierarchy = project.assets[asset].mesh.rig.as_ref().unwrap().hierarchy();
        let lod = crate::skeleton::BoneLod { distance: 3., joints: vec![*hierarchy.joints.last().unwrap()] };
        project.sequence.skeletons.push(crate::skeleton::Skeleton {
            name: "Arm".into(), hierarchy, hip_motion: false, sockets: Default::default(),
            joint_aliases: Default::default(), bone_lod: Some(lod.clone()),
        });
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        let size = [384, 216];
        let opts = Options::for_format(folder.path(), "far-arm", size, 0, 20, ExportFormat::PngSequence)?;
        let mut scene = app.movie_snapshot(&opts)?;
        scene.view.projection = crate::viewport::Projection::Perspective;
        scene.camera.target = Vec3::Y * 0.7;
        let mut capture = Viewport::new_capture(&gpu);
        let rgba = |capture: &mut Viewport, scene: &MovieScene| -> Result<Vec<u8>> {
            scene.render(capture, size, 18, 18., None)?;
            let mut rgba = Vec::new();
            capture.read_rgba(size, &mut None, &mut rgba)?;
            Ok(rgba)
        };
        scene.camera.distance = 6.;
        let far_reduced = rgba(&mut capture, &scene)?;
        scene.sequence.skeletons[0].bone_lod = None;
        let far_full = rgba(&mut capture, &scene)?;
        assert_ne!(far_full, far_reduced, "far movie ignored the reduced deformation");
        scene.camera.distance = 2.;
        let near_full = rgba(&mut capture, &scene)?;
        scene.sequence.skeletons[0].bone_lod = Some(lod);
        let near_with_tier = rgba(&mut capture, &scene)?;
        assert_eq!(near_full, near_with_tier, "near movie deformation must not change");
        Ok(())
    }

    fn write_two_clip_fixture(source: &std::path::Path) -> Result<()> {
        let mut glb = gltf::binary::Glb::from_slice(include_bytes!(
            "../../fixtures/import/two-joint-arm.glb"
        ))?;
        let mut json: serde_json::Value = serde_json::from_slice(&glb.json)?;
        let mut second = json["animations"][0].clone();
        second["name"] = "Rest clip".into();
        second["samplers"][0]["output"] = 8.into();
        json["animations"].as_array_mut().unwrap().push(second);
        json["bufferViews"].as_array_mut().unwrap().push(serde_json::json!({
            "buffer": 0, "byteOffset": 500, "byteLength": 48
        }));
        json["accessors"].as_array_mut().unwrap().push(serde_json::json!({
            "bufferView": 8, "componentType": 5126, "count": 3, "type": "VEC4"
        }));
        json["buffers"][0]["byteLength"] = 548.into();
        let bytes = glb.bin.as_mut().unwrap().to_mut();
        bytes.truncate(500);
        for _ in 0..3 {
            for component in [0_f32, 0., 0., 1.] {
                bytes.extend(component.to_le_bytes());
            }
        }
        glb.json = serde_json::to_vec(&json)?.into();
        std::fs::write(source, glb.to_vec()?)?;
        Ok(())
    }

    #[test]
    #[ignore = "native Vulkan for state-machine authoring and movie parity"]
    fn timed_state_machine_adds_clip_in_ui_and_renders_after_reopen() -> Result<()> {
        use crate::blueprint::{NodeKind, state_machine::{Comparison, Guard, Transition}};
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let source = folder.path().join("state-clips.glb");
        write_two_clip_fixture(&source)?;
        let mut project = Project::create(folder.path(), "State Machine")?;
        let asset = project.import(&source)?;
        let actor = project.place(asset)?;
        let node = project.blueprint.add(NodeKind::StateMachine { actor: None }, [20., 60.])?;
        let mut machine = project.blueprint.state_machines[&node].clone();
        machine.push_state(0);
        machine.states[0].name = "Gesture".into();
        machine.push_state(1);
        project.blueprint.set_state_machine(node, Some(actor), machine, project.actors.len())?;

        let ctx = egui::Context::default();
        theme(&ctx);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        app.select_actor(actor);
        app.open_blueprints();
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360., 980.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        let click = |app: &mut Editor, id| {
            let reveal = egui::Id::new("test-blueprint-reveal-control");
            ctx.data_mut(|d| d.insert_temp(reveal, id));
            for _ in 0..12 { draw(app, vec![]); }
            ctx.data_mut(|d| d.remove::<egui::Id>(reveal));
            let pos = ctx.data(|d| d.get_temp::<egui::Rect>(id)).expect("missing authoring widget").center();
            for pressed in [true, false] {
                draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                }]);
            }
        };
        click(&mut app, egui::Id::new(("test-blueprint-node", node)));
        click(&mut app, egui::Id::new("test-blueprint-add-state"));
        let mut config = app.project.blueprint.state_machines[&node].clone();
        assert_eq!(config.states.len(), 3, "native inspector added a state");
        assert_eq!(config.states[2].clip, 0, "both available clips were already used");
        config.entry = 2;
        config.states[1].name = "Settle".into();
        config.states[1].repeat = false;
        config.states[2].transition = Some(Transition {
            to: 1, after: 0.25, fade: 0.5,
            guard: Some(Guard { comparison: Comparison::AtLeast, threshold: 0.5, input: 0 }),
            ..Transition::default()
        });
        app.project.blueprint.set_state_machine(node, Some(actor), config, app.project.actors.len())?;
        click(&mut app, egui::Id::new(("test-blueprint-add-condition", 0usize)));
        let config = &app.project.blueprint.state_machines[&node];
        assert_eq!(config.states[2].transition.unwrap().extra_guards[0].unwrap().input, 0,
            "native transition inspector added a condition");
        click(&mut app, egui::Id::new("test-blueprint-add-transition"));
        let mut config = app.project.blueprint.state_machines[&node].clone();
        assert_eq!(config.states[2].branches.len(), 1, "inspector appended a second transition");
        assert_eq!(config.states[2].branches[0].to, 0);
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert!(app.project.blueprint.state_machines[&node].states[2].branches.is_empty());
        app.run_command(&ctx, crate::editor::commands::Action::Redo);
        assert_eq!(app.project.blueprint.state_machines[&node].states[2].branches.len(), 1);
        config.states[2].branches[0].after = 1.25;
        app.project.blueprint.set_state_machine(node, Some(actor), config, app.project.actors.len())?;
        let fps = app.project.sequence.fps;
        let machine = &app.project.blueprint.state_machines[&node];
        assert_eq!(machine.at_frame(f64::from(fps), fps).unwrap().current.index, 2,
            "timer alone cannot exit a gated state");
        assert_eq!(machine.at_frame(f64::from(fps) * 1.25, fps).unwrap().current.index, 0,
            "the second transition is the timer fallback");
        app.transport.seek(fps * 3 / 4);
        click(&mut app, egui::Id::new(("test-blueprint-node", node)));
        click(&mut app, egui::Id::new("test-blueprint-parameter-panel"));
        click(&mut app, egui::Id::new("test-blueprint-add-input"));
        let mut config = app.project.blueprint.state_machines[&node].clone();
        let input = *config.inputs.keys().next().expect("UI created a named input");
        config.inputs.get_mut(&input).unwrap().name = "Speed".into();
        config.states[2].transition.as_mut().unwrap().guard.as_mut().unwrap().input = input;
        config.set_input_key(0, fps / 2, 1.)?;
        assert_eq!(config.at_frame(f64::from(fps / 2), fps).unwrap().current.index, 2);
        app.project.blueprint.set_state_machine(node, Some(actor), config, app.project.actors.len())?;
        click(&mut app, egui::Id::new("test-blueprint-parameter-key-one"));
        let config = app.project.blueprint.state_machines[&node].clone();
        assert_eq!(config.inputs[&input].keys.get(&(fps * 3 / 4)), Some(&1.), "UI keyed only the selected input");
        assert!(!config.parameters.contains_key(&(fps * 3 / 4)));
        let mut without_cue = config.clone();
        without_cue.parameters.clear();
        assert_eq!(without_cue.at_frame(f64::from(fps), fps).unwrap().current.index, 2,
            "Speed alone must not open an AND transition");
        assert_eq!(config.at_frame(f64::from(fps), fps).unwrap().current.index, 1);
        assert!(app.save());

        let project = Project::open_existing(&app.project.root)?;
        assert_eq!(project.blueprint.state_machines[&node], config);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        app.select_actor(actor);
        app.frame_selected();
        let fps = app.project.sequence.fps;
        let rig = app.project.assets[asset].mesh.rig.as_ref().unwrap().clone();
        let size = [320, 180];
        let opts = Options::for_format(folder.path(), "state-transition", size, 0, fps * 2, ExportFormat::PngSequence)?;
        let movie = app.movie_snapshot(&opts)?;
        let mut capture = Viewport::new_capture(&gpu);
        let mut poses = Vec::new();
        let mut frames = Vec::new();
        for frame in [fps * 3 / 2, fps, fps * 3 / 4, fps] {
            app.transport.seek(frame);
            app.refresh_rig_poses(Some(actor));
            let actual = app.posed_meshes[&actor].sample;
            let world = movie.transforms_at(frame as f32)[actor];
            assert_eq!(actual, movie.rig_pose_at(actor, &rig, frame as f32, world));
            poses.push(rig.skin_sample(actual).unwrap().iter().map(|v| v.position).collect::<Vec<_>>());
            let mut rgba = Vec::new();
            movie.render(&mut capture, size, frame, frame as f32, None)?;
            capture.read_rgba(size, &mut None, &mut rgba)?;
            frames.push(rgba);
        }
        assert_ne!(poses[0], poses[1], "mid-transition should differ from the destination");
        assert_ne!(poses[1], poses[2], "mid-transition should differ from the entry clip");
        assert_eq!(poses[1], poses[3], "seeking back to a transition is deterministic");
        assert_ne!(frames[0], frames[1]);
        assert_eq!(frames[1], frames[3]);
        Ok(())
    }

    #[test]
    #[ignore = "native GPU for Blueprint skeletal viewport and movie pose"]
    fn blueprint_clip_blend_matches_viewport_and_movie_after_reopen() -> Result<()> {
        use crate::{blueprint::{NodeKind, Wire}, rig::{Playback, Section}};
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let source = folder.path().join("two-clips.glb");
        write_two_clip_fixture(&source)?;
        let mut project = Project::create(folder.path(), "Blueprint clip test")?;
        let asset = project.import(&source)?;
        let actor = project.place(asset)?;
        assert!(!project.actors[actor].has_skeletal_animation());
        let graph = &mut project.blueprint;
        let weight = graph.add(NodeKind::Number { value: 0.5 }, [15., 50.])?;
        let sink = graph.add(NodeKind::ClipBlend { actor: None, clips: [0, 1] }, [250., 50.])?;
        graph.set_clip_blend(sink, Some(actor), [0, 1], project.actors.len())?;
        let wire = Wire { source: weight, target: sink, input: 0 };
        graph.connect(wire)?;
        project.save()?;
        let project = Project::open_existing(&project.root)?;
        assert_eq!(project.blueprint.preview(sink, 24, 24), Some(0.5));

        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        app.select_actor(actor);
        app.frame_selected();
        let rig = app.project.assets[asset].mesh.rig.as_ref().unwrap().clone();
        let fps = app.project.sequence.fps;
        let frame = fps;
        let size = [320, 180];
        let opts = Options::for_format(folder.path(), "clip-blend", size, frame, frame, ExportFormat::PngSequence)?;
        let mut capture = Viewport::new_capture(&gpu);
        let mut pixels = Vec::new();
        let mut vertices = Vec::new();
        for value in [-1., 0.5, 2.] {
            app.project.blueprint.nodes.get_mut(&weight).unwrap().kind = NodeKind::Number { value };
            app.transport.seek(frame);
            app.refresh_rig_poses(Some(actor));
            let preview = app.posed_meshes[&actor].sample;
            let sampled = rig.skin_sample(preview).unwrap();
            vertices.push(sampled.iter().map(|vertex| vertex.position).collect::<Vec<_>>());
            let movie = app.movie_snapshot(&opts)?;
            assert!(movie.rigs[actor].is_some());
            let world = movie.transforms_at(frame as f32)[actor];
            assert_eq!(preview, movie.rig_pose_at(actor, &rig, frame as f32, world));
            movie.render(&mut capture, size, frame, frame as f32, None)?;
            let mut rgba = Vec::new();
            capture.read_rgba(size, &mut None, &mut rgba)?;
            pixels.push(rgba);
        }
        assert_ne!(vertices[0], vertices[1]);
        assert_ne!(vertices[1], vertices[2]);
        assert_ne!(pixels[0], pixels[2], "actual movie output should show two different poses");
        assert!(!app.project.sequence.tracks.contains_key(&actor));
        assert!(app.project.actors[actor].animation_sections.is_empty());

        app.project.actors[actor].animation_sections.push(Section {
            playback: Playback::new(0),
            end: frame + 2,
        });
        app.refresh_rig_poses(Some(actor));
        let item = &app.project.actors[actor];
        let world = app.actor_visual_transform(actor, item);
        assert_eq!(app.posed_meshes[&actor].sample, item.evaluated_rig_sample(&rig, frame as f32, fps, || world));
        app.project.actors[actor].animation_sections.clear();
        assert!(app.project.blueprint.disconnect(sink, 0));
        app.refresh_rig_poses(Some(actor));
        assert!(!app.posed_meshes.contains_key(&actor), "an unwired blend is inactive");
        app.project.blueprint.connect(wire)?;
        Ok(())
    }

    #[test]
    #[ignore = "native GPU: compare dented preview and movie on both sides of a barrier"]
    fn impact_dents_match_movie_and_reset_after_reopen() -> Result<()> {
        use crate::{
            editor::add_menu::AddItem,
            physics::{ColliderShape, PhysicsSettings},
        };
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Impact dents: {:?}", gpu.adapter.get_info());
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(folder.path())?)?;
        assert!(app.execute_add_item(AddItem::Cube, Some(Vec3::new(0., 4., 0.))));
        let wall = app.selected_actor.unwrap();
        app.project.actors[wall].physics =
            Some(PhysicsSettings { collider: ColliderShape::Box, restitution: 0.5, ..Default::default() });
        assert!(app.execute_add_item(AddItem::Sphere, Some(Vec3::new(-2., 4., 0.))));
        let ball = app.selected_actor.unwrap();
        app.project.actors[ball].physics = Some(PhysicsSettings {
            enabled: true,
            gravity_scale: 0.,
            collider: ColliderShape::Sphere,
            restitution: 0.5,
            impact_dents: true,
            linear_velocity: Vec3::X * 8.,
            ..Default::default()
        });
        assert!(app.save());
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open_existing(folder.path())?)?;
        assert!(app.project.actors[ball].physics.unwrap().impact_dents);
        let asset = app.project.actors[ball].asset;
        let before = app.project.assets[asset].mesh.vertices.clone();
        let size = [384, 216];
        let frame = 12;
        let opts = Options::for_format(folder.path(), "dent", size, 0, frame, ExportFormat::PngSequence)?;
        let mut capture = Viewport::new_capture(&gpu);
        let render = |scene: &MovieScene, view: &mut Viewport, t: u32| -> Result<Vec<u8>> {
            scene.render(view, size, t, t as f32, None)?;
            let mut pixels = vec![];
            view.read_rgba(size, &mut None, &mut pixels)?;
            Ok(pixels)
        };
        for side in [1., -1.] {
            let actor = &mut app.project.actors[ball];
            actor.physics.as_mut().unwrap().linear_velocity.x = 8. * side;
            actor.position.x = -3. * side;
            app.transport.seek(frame);
            app.transport.play();
            app.refresh_physics();
            app.prepare_asset_modes(false);
            app.refresh_dents();
            let posed = app
                .physics_preview
                .dents
                .get(ball)
                .with_context(|| {
                    format!(
                        "no dent after impact: {:?}, {:?}, time {}",
                        app.physics_preview.playback.inputs(),
                        app.physics_preview.playback.damage(),
                        app.physics_preview.time
                    )
                })?
                .clone();
            app.refresh_dents();
            assert_eq!(app.physics_preview.dents.get(ball).unwrap().revision(), posed.revision());
            let world = app.physics_preview.transforms[&ball];
            app.camera.target = world.transform_point3(Vec3::Y);
            app.camera.yaw = 0.;
            app.camera.pitch = 0.12;
            app.camera.distance = 2.9;
            let mut scene = app.movie_snapshot(&opts)?;
            assert!(scene.transforms_at(frame as f32)[ball].abs_diff_eq(world, 1e-5));
            let dented = render(&scene, &mut capture, frame)?;
            let start = render(&scene, &mut capture, 0)?;
            assert_eq!(render(&scene, &mut capture, frame)?, dented);
            scene.dents = Default::default();
            assert_eq!(render(&scene, &mut capture, 0)?, start);
            let plain = render(&scene, &mut capture, frame)?;
            let changed = plain.chunks_exact(4).zip(dented.chunks_exact(4)).filter(|(a, b)| a != b).count();
            eprintln!("impact side {side}: {changed} changed pixels");
            assert!(changed > 40);
            scene.meshes[ball] = Some(posed);
            assert_eq!(
                render(&scene, &mut capture, frame)?,
                dented,
                "preview vertex buffer must match export"
            );
            app.transport.pause();
            app.refresh_dents();
            assert!(app.physics_preview.dents.get(ball).is_none());
        }
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&before),
            bytemuck::cast_slice::<_, u8>(&app.project.assets[asset].mesh.vertices)
        );
        Ok(())
    }

    #[test]
    #[ignore = "native GPU: RUST3D_DENT_MESH is an unskinned detailed GLB with its long axis on X or Z"]
    fn impact_dents_imported_vehicle_proof() -> Result<()> {
        use crate::{
            editor::add_menu::AddItem,
            physics::{ColliderShape, PhysicsSettings},
        };
        let path = std::env::var_os("RUST3D_DENT_MESH").context("set RUST3D_DENT_MESH")?;
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::open(folder.path())?;
        let asset = project.import(Path::new(&path))?;
        let index = project.place(asset)?;
        let (lo, hi) = project.assets[asset].mesh.bounds().context("mesh bounds")?;
        let size = hi - lo;
        let center = (hi + lo) * 0.5;
        let axis = if size.x >= size.z { -Vec3::X } else { Vec3::Z };
        let start = Vec3::Y * 5.;
        let actor = &mut project.actors[index];
        actor.scale = 1.;
        actor.position = start - center;
        actor.physics = Some(PhysicsSettings {
            collider: ColliderShape::Box,
            enabled: true,
            mass: 1450.,
            gravity_scale: 0.,
            restitution: 0.45,
            lock_rotation: true,
            linear_velocity: axis * 11.,
            impact_dents: true,
            ..Default::default()
        });
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let barrier = start + axis * (0.5 * size.max_element() + 1.6) - Vec3::Y * (size.y * 0.12);
        assert!(app.execute_add_item(AddItem::Sphere, Some(barrier)));
        let stop = app.selected_actor.unwrap();
        app.project.actors[stop].position = barrier - Vec3::Y;
        app.project.actors[stop].physics = Some(PhysicsSettings {
            collider: ColliderShape::Sphere,
            restitution: 0.45,
            ..Default::default()
        });
        let frame = 14;
        let dims = [640, 360];
        app.transport.seek(frame);
        app.transport.play();
        app.refresh_physics();
        app.prepare_asset_modes(false);
        app.refresh_dents();
        let preview = app
            .physics_preview
            .dents
            .get(index)
            .with_context(|| {
                format!(
                    "expected a visible dent: {:?}, {:?}",
                    app.physics_preview.playback.inputs(),
                    app.physics_preview.playback.damage()
                )
            })?
            .clone();
        let damage = &app.physics_preview.playback.damage().unwrap()[&index];
        let source = &app.project.assets[asset].mesh.vertices;
        let deformed = damage.vertices(source).context("deformed geometry")?;
        let changes: Vec<_> = source
            .iter()
            .zip(&deformed)
            .map(|(a, b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)))
            .filter(|&d| d > 0.0001)
            .collect();
        assert!(!changes.is_empty() && changes.len() < source.len());
        eprintln!(
            "moved {}/{} triangle vertices by >0.1 mm; peak {:.2} mm",
            changes.len(),
            source.len(),
            1000. * changes.into_iter().fold(0.0_f32, f32::max)
        );
        let world = app.physics_preview.transforms[&index];
        app.camera.target = world.transform_point3(center) + axis * (0.41 * size.max_element());
        app.camera.distance = size.y * 2.0;
        app.camera.pitch = 0.11;
        app.camera.yaw = if axis.z > 0. { -0.85 } else { -0.72 };
        let opts = Options::for_format(folder.path(), "panel", dims, 0, frame, ExportFormat::PngSequence)?;
        let mut scene = app.movie_snapshot(&opts)?;
        // Hide the fixed test fixture from the proof camera without changing simulation.
        scene.meshes[stop] = None;
        let mut view = Viewport::new_capture(&gpu);
        let mut render = |scene: &MovieScene| -> Result<Vec<u8>> {
            scene.render(&mut view, dims, frame, frame as f32, None)?;
            let mut pixels = vec![];
            view.read_rgba(dims, &mut None, &mut pixels)?;
            Ok(pixels)
        };
        let hit = render(&scene)?;
        scene.dents = Default::default();
        let off = render(&scene)?;
        let changed = hit.chunks_exact(4).zip(off.chunks_exact(4)).filter(|(a, b)| a != b).count();
        eprintln!("{changed} changed pixels");
        assert!(changed > 20);
        scene.meshes[index] = Some(preview);
        assert_eq!(render(&scene)?, hit);
        if let Some(dir) = std::env::var_os("RUST3D_DENT_OUTPUT") {
            for (name, bytes) in [("original.rgba", off), ("dented.rgba", hit)] {
                let mut f = std::fs::File::create_new(Path::new(&dir).join(name))?;
                f.write_all(&bytes)?;
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires adapter for native physics viewport and movie render"]
    fn rapier_collision_matches_viewport_and_movie_after_reopen() -> Result<()> {
        use crate::{editor::add_menu::AddItem, physics::{ColliderShape, PhysicsSettings}};
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let adapter = gpu.adapter.get_info();
        eprintln!("Physics preview and movie on {} ({:?})", adapter.name, adapter.backend);
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(folder.path())?)?;
        assert!(app.execute_add_item(AddItem::Cube, Some(Vec3::new(0., 4., 0.))));
        let cube = app.selected_actor.unwrap();
        app.project.actors[cube].physics = Some(PhysicsSettings {
            enabled: true, collider: ColliderShape::Box, gravity_scale: 0., ..Default::default()
        });
        assert!(app.execute_add_item(AddItem::Sphere, Some(Vec3::new(-2., 4.38, 0.))));
        let sphere = app.selected_actor.unwrap();
        app.project.actors[sphere].scale = 0.4;
        app.project.actors[sphere].physics = Some(PhysicsSettings {
            enabled: true, collider: ColliderShape::Sphere, gravity_scale: 0.,
            linear_velocity: Vec3::X * 5., ..Default::default()
        });
        assert!(app.save());
        let project = Project::open_existing(folder.path())?;
        assert_eq!(project.actors[sphere].physics.unwrap().collider, ColliderShape::Sphere);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.camera.target = Vec3::new(0., 4., 0.);
        app.camera.distance = 7.;
        let size = [320, 180];
        let options = Options::for_format(folder.path(), "impact", size, 0, 24, ExportFormat::PngSequence)?;
        let scene = app.movie_snapshot(&options)?;
        let mut capture = Viewport::new_capture(&gpu);
        let mut first = Vec::new();
        let mut last = Vec::new();
        scene.render(&mut capture, size, 0, 0., None)?;
        capture.read_rgba(size, &mut None, &mut first)?;

        app.transport.seek(24);
        app.transport.play();
        app.refresh_physics();
        let during_play = app.actor_visual_transform(cube, &app.project.actors[cube]);
        assert!((during_play.x_axis.truncate() - Vec3::X).length() > 0.03,
            "off-center collision should rotate the cube: {during_play:?}");
        assert!(during_play.abs_diff_eq(scene.transforms_at(24.)[cube], 0.00001));
        scene.render(&mut capture, size, 24, 24., None)?;
        capture.read_rgba(size, &mut None, &mut last)?;
        assert!(first.chunks_exact(4).zip(last.chunks_exact(4)).filter(|(a,b)| a != b).count() > 100);
        app.transport.pause();
        assert_eq!(
            app.actor_visual_transform(cube, &app.project.actors[cube]),
            app.project.actors[cube].transform()
        );
        assert!(during_play.abs_diff_eq(scene.transforms_at(24.)[cube], 0.00001));
        Ok(())
    }

    #[test]
    #[ignore = "requires adapter for native movie particle rendering"]
    fn timed_particle_burst_is_visible_in_movie_frames() -> Result<()> {
        use crate::{editor::add_menu::AddItem, particles::{Emitter, FloorCollision}};
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(folder.path())?)?;
        assert!(app.execute_add_item(AddItem::ParticleEmitter, Some(Vec3::new(0., 1., 0.))));
        let emitter = app.selected_actor.unwrap();
        app.project.actors[emitter].scene = Some(SceneActor::ParticleEmitter(Emitter {
            rate: 0., start_seconds: 0.5, burst_count: 48, size: 0.26,
            gravity: -18., floor_collision: Some(FloorCollision::default()),
            ..Default::default()
        }));
        app.camera.target = Vec3::Y;
        app.camera.distance = 5.;
        let size = [320, 180];
        let options = Options::for_format(folder.path(), "burst", size, 0, 60, ExportFormat::PngSequence)?;
        let on = app.movie_snapshot(&options)?;
        app.project.actors[emitter].visible = false;
        let off = app.movie_snapshot(&options)?;
        let mut camera = Viewport::new_capture(&gpu);
        let mut render = |scene: &MovieScene, frame| -> Result<Vec<u8>> {
            scene.render(&mut camera, size, frame, frame as f32, None)?;
            let mut pixels = Vec::new();
            camera.read_rgba(size, &mut None, &mut pixels)?;
            Ok(pixels)
        };
        assert_eq!(render(&on, 11)?, render(&off, 11)?, "nothing before burst");
        let visible = render(&on, 19)?;
        let empty = render(&off, 19)?;
        assert!(visible.chunks_exact(4).zip(empty.chunks_exact(4)).filter(|(a,b)| a != b).count() > 120);
        assert_eq!(render(&on, 60)?, render(&off, 60)?, "nothing after the last particle expires");
        Ok(())
    }

    #[test]
    fn zero_frame_export_reports_setup_and_first_shutter_sample_distinctly() {
        let progress = Progress::default();
        assert_eq!(progress.caption(51, Duration::ZERO), "Preparing export");
        progress.set_phase(ExportPhase::Encoder);
        assert_eq!(progress.caption(51, Duration::ZERO), "Starting FFmpeg encoder");
        progress.set_phase(ExportPhase::Pipelines);
        assert_eq!(progress.caption(51, Duration::from_secs(47)), "Preparing GPU render pipelines · 47s elapsed");
        progress.set_phase(ExportPhase::Frames);
        progress.samples.store(4, Relaxed);
        progress.sample.store(2, Relaxed);
        assert_eq!(progress.caption(51, Duration::ZERO), "Rendering first frame · sample 2/4");
        progress.written.store(1, Relaxed);
        assert_eq!(progress.caption(51, Duration::ZERO), "Rendering 1 / 51 frames");
        progress.set_phase(ExportPhase::Finalizing);
        assert_eq!(progress.caption(51, Duration::ZERO), "Finalizing output");
    }

    #[test]
    #[ignore = "Windows/workstation GPU and FFmpeg; exercises the Shot Edit editor and worker"]
    fn shot_edit_reorders_three_shots_and_renders_one_in_isolation() -> Result<()> {
        let gpu = offscreen_gpu()?;
        eprintln!("Shot edit adapter: {:?}", gpu.adapter.get_info());
        let dir = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(dir.path(), "Three shot edit", Starter::Outdoor)?;
        project.sequence.set_duration(12, &project.actors)?;
        let mut cameras = vec![];
        for (frame, yaw) in [(0, -25.), (4, 0.), (8, 30.)] {
            let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 18., 24.))?;
            project.actors[camera].rotation = Vec3::new(-18., yaw, 0.);
            project.sequence.set_cut(frame, camera, &project.actors)?;
            cameras.push(camera);
        }
        let mut pose = crate::sequence::Pose::capture(&project.actors[cameras[1]]);
        project.sequence.key(cameras[1], 4, pose)?;
        pose.position.x += 12.;
        project.sequence.key(cameras[1], 7, pose)?;
        let wav = dir.path().join("line.wav");
        std::fs::write(&wav, crate::audio::fixture_wave())?;
        project.sequence.dialogue = Some(crate::audio::Dialogue::import(&project.root, &wav, 5)?);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.toggle_sequencer();
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500., 950.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        let click = |app: &mut Editor, id| {
            draw(app, vec![]);
            draw(app, vec![]);
            let rect = ctx.data(|d| d.get_temp::<egui::Rect>(id)).unwrap();
            for pressed in [true, false] {
                draw(app, vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton { pos: rect.center(),
                        button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE },
                ]);
            }
        };
        click(&mut app, egui::Id::new("test-open-shot-edit"));
        for frame in [0, 4, 8] {
            app.transport.seek(frame);
            click(&mut app, egui::Id::new("test-add-source-cut"));
        }
        assert_eq!(app.project.sequence.shots().iter().map(|s| s.first).collect::<Vec<_>>(), [0, 4, 8]);
        click(&mut app, egui::Id::new(("test-shot-up", 2usize)));
        click(&mut app, egui::Id::new(("test-shot-up", 1usize)));
        assert_eq!(app.project.sequence.shots().iter().map(|s| s.first).collect::<Vec<_>>(), [8, 0, 4]);
        assert_eq!(app.transport.frame(), 8, "shot monitor must not seek the source timeline");
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert_eq!(app.project.sequence.shot_at(0).unwrap().source, 0);
        app.run_command(&ctx, crate::editor::commands::Action::Redo);
        assert_eq!(app.project.sequence.shot_at(0).unwrap().source, 8);
        assert!(app.save());

        let project = Project::open_existing(&app.project.root)?;
        assert_eq!(project.sequence.shot_at(8).unwrap().source, 4);
        assert_eq!(project.sequence.sample(cameras[1], 7), Some(pose));
        assert_eq!(project.sequence.dialogue.as_ref().unwrap().start, 5);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let root = app.project.root.clone();
        let run = |app: &mut Editor, name, first, last, format, assembled| -> Result<PathBuf> {
            let mut opts = Options::for_format(&root, name, [160, 90], first, last, format)?;
            opts.shot_edit = assembled;
            opts.shutter.samples = 4;
            app.start_movie(opts.clone(), &ctx)?;
            let job = app.movie.job.as_ref().context("missing export worker")?;
            let output = job.finished.recv_timeout(Duration::from_secs(180))??;
            assert_eq!(job.counts.written.load(Relaxed), last - first + 1);
            app.movie.job = None;
            Ok(output)
        };
        let full = run(&mut app, "FullFrames", 0, 11, ExportFormat::PngSequence, true)?;
        let solo = run(&mut app, "SoloFrames", 8, 11, ExportFormat::PngSequence, true)?;
        for frame in 8..12 {
            let name = format!("frame_{frame:04}.png");
            assert_eq!(std::fs::read(full.join(&name))?, std::fs::read(solo.join(&name))?);
        }
        assert_ne!(std::fs::read(full.join("frame_0008.png"))?, std::fs::read(full.join("frame_0011.png"))?);
        let mp4 = run(&mut app, "Assembly.mp4", 0, 11, ExportFormat::Mp4, true)?;
        let probe = Command::new("ffprobe").args(["-v", "error", "-count_frames", "-show_entries",
            "stream=codec_type,nb_read_frames:format=duration", "-of", "json"]).arg(&mp4).output()?;
        ensure!(probe.status.success(), "ffprobe could not decode the assembly");
        let info: serde_json::Value = serde_json::from_slice(&probe.stdout)?;
        assert_eq!(info["streams"][0]["nb_read_frames"], "12");
        assert_eq!(info["streams"][1]["codec_type"], "audio");
        assert_eq!(info["format"]["duration"], "0.500000");
        let pcm = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(mp4)
            .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1"]).output()?;
        ensure!(pcm.status.success(), "FFmpeg could not decode dialogue");
        let peak = |start, end| pcm.stdout[start..end].chunks_exact(2)
            .map(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs()).max().unwrap_or(0);
        assert!(peak(0, 24_000) < 100);
        assert!(peak(37_000, 43_000) > 3_000, "dialogue must move with its source shot");
        eprintln!("Reordered three shots, undid/redid the edit, verified isolated PNGs and decoded AAC timing.");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required; exports one minute at 160x90"]
    fn long_timeline_exports_one_minute_with_late_cut_and_dialogue() -> Result<()> {
        let gpu = offscreen_gpu()?;
        eprintln!("Long timeline adapter: {:?}", gpu.adapter.get_info());
        let dir = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(dir.path(), "Long timeline", Starter::Blank)?;
        let wide = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
        let close = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
        project.actors[close].rotation.y = 90.;
        let object = project.import(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/triangle.glb"))?;
        project.place(object)?;
        project.sequence.set_cut(0, wide, &project.actors)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.toggle_sequencer();
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500., 900.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        let click = |app: &mut Editor, widget: &str| {
            draw(app, vec![]);
            draw(app, vec![]);
            let rect = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(widget))).unwrap();
            for pressed in [true, false] {
                draw(app, vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(), button: egui::PointerButton::Primary,
                        pressed, modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        };
        click(&mut app, "test-seq-duration");
        click(&mut app, "test-seq-duration-minute");
        click(&mut app, "test-seq-duration-apply");
        assert_eq!(app.project.sequence.duration_frames(), 1440, "{}", app.status.1);
        assert_eq!(app.movie.last, 1439);
        app.run_sequence_shortcut(crate::editor::commands::Action::SeqEnd);
        assert_eq!(app.transport.frame(), 1439);

        app.transport.seek(720);
        click(&mut app, "test-time-view-menu");
        click(&mut app, "test-time-view-1s");
        draw(&mut app, vec![]);
        let range = ctx.data(|d| d.get_temp::<(u32, u32)>(egui::Id::new("test-time-view-range")));
        assert_eq!(range, Some((708, 24)));
        assert_eq!(app.transport.frame(), 720);

        app.project.sequence.set_cut(720, close, &app.project.actors)?;
        let mut end = crate::sequence::Pose::capture(&app.project.actors[close]);
        end.position.y = 1.0;
        app.project.sequence.key(close, 1439, end)?;
        app.project.actors[close].lens_keys.focus.insert(1439, 12.);
        let dialogue = dir.path().join("Cue.wav");
        std::fs::write(&dialogue, crate::audio::fixture_wave())?;
        app.project.sequence.dialogue = Some(crate::audio::Dialogue::import(&app.project.root, &dialogue, 720)?);
        assert!(app.project.sequence.set_duration(240, &app.project.actors).is_err());
        app.project.save()?;
        let project = Project::open_existing(&app.project.root)?;
        assert_eq!(project.sequence.last_frame(), 1439);
        assert_eq!(project.sequence.cut_at(719), Some(wide));
        assert_eq!(project.sequence.cut_at(720), Some(close));
        assert_eq!(project.sequence.sample(close, 1439), Some(end));
        assert_eq!(project.actors[close].lens_keys.focus[&1439], 12.);
        assert_eq!(project.sequence.dialogue.as_ref().unwrap().start, 720);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.run_sequence_shortcut(crate::editor::commands::Action::SeqEnd);
        assert_eq!(app.transport.frame(), 1439);
        assert_eq!(app.movie.last, 1439);
        let root = app.project.root.clone();
        let opts = Options::new(&root, "Minute.mp4", [160, 90], 0, app.movie.last)?;
        assert!(app.start_movie(Options::new(&root, "Invalid.mp4", [160, 90], 1439, 1440)?, &ctx).is_err());
        app.start_movie(opts.clone(), &ctx)?;
        let job = app.movie.job.as_ref().context("missing export worker")?;
        let done = job.finished.recv_timeout(Duration::from_secs(240))??;
        assert_eq!(done, opts.path);
        assert_eq!(job.counts.written.load(Relaxed), 1440);
        let info = Command::new("ffprobe").args([
            "-v", "error", "-count_frames", "-show_entries",
            "stream=codec_type,width,height,r_frame_rate,nb_read_frames,duration:format=duration",
            "-of", "json",
        ]).arg(&done).output()?;
        ensure!(info.status.success(), "ffprobe failed: {}", String::from_utf8_lossy(&info.stderr));
        let info: serde_json::Value = serde_json::from_slice(&info.stdout)?;
        let video = &info["streams"][0];
        assert_eq!(video["r_frame_rate"], "24/1");
        assert_eq!(video["nb_read_frames"], "1440");
        assert_eq!(info["format"]["duration"], "60.000000");
        assert_eq!(info["streams"][1]["codec_type"], "audio");

        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let peak = |seek: &str| -> Result<u16> {
            let out = Command::new(&ffmpeg).args(["-v", "error", "-ss", seek, "-i"])
                .arg(&done).args(["-t", "0.1", "-vn", "-ac", "1", "-f", "s16le", "pipe:1"]).output()?;
            ensure!(out.status.success(), "Could not decode late dialogue");
            Ok(out.stdout.chunks_exact(2).map(|s| i16::from_le_bytes([s[0],s[1]]).unsigned_abs()).max().unwrap_or(0))
        };
        assert!(peak("29.5")? < 100 && peak("30.0")? > 3000, "Audio did not land at the cut");
        eprintln!("One native timeline: 1440 decoded frames, 60 seconds, camera switch and AAC cue at 30 seconds.");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required"]
    fn png_sequence_writes_numbered_portrait_frames_and_never_overwrites() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(folder.path(), "PNG Test", Starter::Outdoor)?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 22., 35.))?;
        project.sequence.set_cut(4, camera, &project.actors)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = egui::Context::default();
        let mut opts = Options::for_format(folder.path(), "frames", [180, 320], 4, 6, ExportFormat::PngSequence)?;
        opts.supersample = true;
        opts.shutter.samples = 4;
        app.start_movie(opts.clone(), &ctx)?;
        let counts = Arc::clone(&app.movie.job.as_ref().context("missing export worker")?.counts);
        let deadline = std::time::Instant::now() + Duration::from_secs(180);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        // The default camera has blur off; its first frame is also a cut.
        // Both conditions prevent temporal smearing, not spatial edge AA.
        assert_eq!(counts.samples.load(Relaxed), 4);
        assert_eq!(counts.sample.load(Relaxed), 4);
        assert_eq!(std::fs::read_dir(&opts.path)?.count(), 3);
        let first = opts.path.join("frame_0004.png");
        for frame in 4..=6 {
            let im = image::open(opts.path.join(format!("frame_{frame:04}.png")))?.into_rgba8();
            assert_eq!(im.dimensions(), (180, 320));
            assert!(im.get_pixel(90, 5).0[..3].iter().any(|&c| c > 24));
        }
        let saved = std::fs::read(&first)?;
        assert!(app.start_movie(opts, &ctx).is_err());
        assert_eq!(std::fs::read(&first)?, saved);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter; exercises the on-disk movie export path"]
    fn rain_survives_reopen_and_renders_repeatable_png_frames() -> Result<()> {
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Rain export adapter: {:?}", gpu.adapter.get_info());
        let dir = tempfile::tempdir()?;
        let project = Project::create_with_starter(dir.path(), "Rain Export", Starter::Basic)?;
        let mut editor = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = egui::Context::default();
        editor.project.sequence.weather.mode = crate::weather::Mode::Manual;
        let render = |app: &mut Editor, name| -> Result<Vec<image::RgbaImage>> {
            let opts = Options::for_format(dir.path(), name, [320, 180], 20, 21, ExportFormat::PngSequence)?;
            app.start_movie(opts, &ctx)?;
            let job = app.movie.job.take().context("missing export worker")?;
            let output = job.finished.recv_timeout(Duration::from_secs(180))??;
            (20..=21).map(|i| Ok(image::open(output.join(format!("frame_{i:04}.png")))?.into_rgba8())).collect()
        };
        let dry = render(&mut editor, "dry")?;
        editor.project.sequence.weather.start.rain_intensity = 0.9;
        editor.project.sequence.weather.start.rain_drop_size = 1.5;
        assert!(editor.save());
        let saved = editor.project.root.clone();
        let rain = render(&mut editor, "rain")?;
        let mut reopened = Editor::from_project(Viewport::new(&gpu), Project::open_existing(&saved)?)?;
        let repeated = render(&mut reopened, "repeat")?;
        let diff = dry[0].pixels().zip(rain[0].pixels()).filter(|(a,b)| a != b).count();
        eprintln!("Rain changed {diff} pixels in the exported image.");
        assert!(diff > 20, "Rain should visibly reach exported frames");
        assert_ne!(rain[0], rain[1], "Rain should move across consecutive frames");
        assert!(rain == repeated, "Export from a reopened project must reproduce the same rain");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter; exercises the camera monitors and PNG worker"]
    fn cinematic_sun_shadows_match_monitors_and_reach_export() -> Result<()> {
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Cinematic shadow adapter: {:?}", gpu.adapter.get_info());
        let dir = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(dir.path(), "Shadow quality", Starter::Basic)?;
        let camera = project.sequence.cut_at(0).context("missing starter camera")?;
        for actor in &mut project.actors {
            if let Some(SceneActor::DirectionalLight(light)) = &mut actor.scene {
                light.live_shadows = Some(true);
                actor.rotation = Vec3::new(-45., -36., 0.);
            }
        }
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        assert!(app.place_add_item(super::super::add_menu::AddItem::Cube, Some(Vec3::new(0., 0., 2.))));
        app.select_actor(camera);
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360., 850.))),
                ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        app.chrome.performance.shadow_tier = crate::viewport::CINEMATIC_SHADOW_TIER;
        for _ in 0..3 { draw(&mut app); }
        assert_eq!(app.gpu.live_sun_map_edge(), 2048);
        assert_eq!(app.camera_inset.as_ref().context("missing camera inset")?.live_sun_map_edge(), 2048);
        app.open_animation_editor();
        for _ in 0..3 { draw(&mut app); }
        assert_eq!(app.animation_workspace.preview.as_ref().context("missing monitor")?.live_sun_map_edge(), 2048);
        app.chrome.performance.shadow_tier = 1;
        draw(&mut app);
        assert_eq!(app.animation_workspace.preview.as_ref().unwrap().live_sun_map_edge(), 1024);

        // Export deliberately uses the opposite of the preview in both runs.
        let render = |app: &mut Editor, name, cinematic| -> Result<image::RgbaImage> {
            let mut opts = Options::for_format(dir.path(), name, [480, 270], 0, 1, ExportFormat::PngSequence)?;
            assert!(!opts.cinematic_shadows);
            opts.cinematic_shadows = cinematic;
            opts.shutter.samples = 2;
            app.start_movie(opts, &ctx)?;
            let job = app.movie.job.take().context("missing export worker")?;
            let output = job.finished.recv_timeout(Duration::from_secs(300))??;
            Ok(image::open(output.join("frame_0001.png"))?.into_rgba8())
        };
        let high = render(&mut app, "cinematic", true)?;
        app.chrome.performance.shadow_tier = crate::viewport::CINEMATIC_SHADOW_TIER;
        draw(&mut app);
        let normal = render(&mut app, "normal", false)?;
        let changed = high.pixels().zip(normal.pixels()).filter(|(a, b)| a != b).count();
        eprintln!("Cinematic vs standard exported shadow: {changed} different pixels");
        assert!(changed > 10 && changed < 480 * 270 / 2, "shadow edge should change, not the whole frame");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter; checks PNG output and authored AO overrides"]
    fn render_queue_ao_grounds_contacts_independently_of_preview() -> Result<()> {
        use crate::mesh::{Mesh, Vertex};
        use crate::editor::add_menu::AddItem;
        let gpu = offscreen_gpu()?;
        let root = tempfile::tempdir()?;
        let project = Project::create(root.path(), "Render AO")?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        for actor in &mut app.project.actors { actor.visible = false; }
        let cuts: Vec<_> = app.project.sequence.camera_cuts().keys().copied().collect();
        for frame in cuts { app.project.sequence.remove_cut(frame); }
        let receiver = app.project.actors.len();
        assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
        let detail = app.project.actors.len();
        assert!(app.place_add_item(AddItem::Cube, Some(Vec3::new(0.04, 0., 0.12))));
        app.project.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
        let sun = app.project.actors.len();
        app.project.place_scene_actor(SceneActorKind::DirectionalLight, Vec3::ZERO)?;
        if let Some(SceneActor::DirectionalLight(light)) = &mut app.project.actors[sun].scene {
            light.intensity = 0.35;
            light.live_shadows = Some(true);
            light.shadow_source_size = Some(3.);
        }
        let panel = |r: f32| Mesh {
            vertices: [[-r,-r,0.],[r,-r,0.],[r,r,0.],[-r,-r,0.],[r,r,0.],[-r,r,0.]]
                .into_iter().map(|position| Vertex { position, normal: [0.,0.,1.], color: [0.7; 3] })
                .collect(),
            ..Default::default()
        };
        let ground = app.gpu.upload(&panel(1.5));
        let box_front = app.gpu.upload(&panel(0.12));
        let render = |app: &mut Editor, name: &str, ao: bool, shutter_samples, strength, radius| -> Result<image::RgbaImage> {
            app.chrome.show.post.ambient_occlusion = !ao;
            let item = MrqQueueItem {
                output: name.into(), format: ExportFormat::PngSequence,
                size: [128, 128], last: 0, ambient_occlusion: ao, cinematic_shadows: true,
                shutter: Shutter { samples: shutter_samples, angle: 180., ..Default::default() },
                ..Default::default()
            };
            let item: MrqQueueItem = serde_json::from_slice(&serde_json::to_vec(&item)?)?;
            let opts = Options::from_mrq_item(root.path(), &item)?;
            let mut scene = app.movie_snapshot(&opts)?;
            scene.camera = OrbitCamera { target: Vec3::ZERO, distance: 3., yaw: 0., pitch: 0., roll: 0. };
            scene.view = ViewConfig::default();
            scene.meshes[receiver] = Some(ground.clone());
            scene.meshes[detail] = Some(box_front.clone());
            scene.display_grade.ao_intensity = strength;
            scene.display_grade.ao_radius = radius;
            let out = export_movie(&scene, &gpu, &opts, &Progress::default())?;
            Ok(image::open(out.join("frame_0000.png"))?.into_rgba8())
        };
        for samples in [1, 2] {
            let baseline = render(&mut app, &format!("off-{samples}"), false, samples, 1., 0.42)?;
            let ao = render(&mut app, &format!("ao-{samples}"), true, samples, 1., 0.42)?;
            let zero = render(&mut app, &format!("zero-{samples}"), true, samples, 0., 0.42)?;
            let darker = baseline.pixels().zip(ao.pixels())
                .filter(|(a, b)| a[0] > b[0].saturating_add(2)).count();
            eprintln!("{samples} shutter sample(s): {darker} pixels measurably darkened by AO");
            assert!(darker > 10 && darker < 128 * 128 / 8);
            assert_eq!(baseline.get_pixel(6, 6), ao.get_pixel(6, 6));
            assert!(baseline == zero, "AO intensity zero must leave pixels unmodified");
            if samples == 1 {
                let tiny = render(&mut app, "tiny-radius", true, 1, 1., 0.01)?;
                assert_eq!(baseline, tiny, "a 1 cm radius must not capture the 12 cm separation");
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn widget_overlay_survives_png_and_mp4_output_resolve() -> Result<()> {
        use crate::widget_blueprint::{Op, WidgetKind, Wire};
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(folder.path(), "Overlay Test", Starter::Outdoor)?;
        let doc = &mut project.widget_blueprint;
        let id = doc.add_widget(WidgetKind::Panel).unwrap();
        doc.widgets[0].rect = [0.,0.,200.,120.];
        doc.widgets[0].color = [208,30,36];
        doc.widgets[0].text.clear();
        doc.widgets[0].visible = false;
        let start = doc.add_node(Op::OnStart).unwrap();
        let show = doc.add_node(Op::SetVisible { widget: Some(id), value: true }).unwrap();
        let text = doc.add_node(Op::SetText { widget: Some(id), text: "Scene 1".into() }).unwrap();
        doc.connect(Wire { from:start, port:0, to:show })?;
        doc.connect(Wire { from:show, port:0, to:text })?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = egui::Context::default();
        let output = |app: &mut Editor, format, name, enabled| -> Result<PathBuf> {
            let mut opts = Options::for_format(folder.path(), name, [320, 180], 0, 0, format)?;
            opts.supersample = true;
            opts.widget_overlay = enabled;
            opts.shutter.samples = 2;
            app.start_movie(opts, &ctx)?;
            let job = app.movie.job.take().context("export worker did not start")?;
            job.finished.recv_timeout(Duration::from_secs(90))?
        };
        let actual = output(&mut app, ExportFormat::PngSequence, "with-overlay", true)?;
        let baseline = output(&mut app, ExportFormat::PngSequence, "without-overlay", false)?;
        let read = |path: PathBuf| -> Result<image::RgbaImage> {
            Ok(image::open(path.join("frame_0000.png"))?.into_rgba8())
        };
        let actual = read(actual)?;
        let baseline = read(baseline)?;
        assert_eq!(actual.get_pixel(30,10).0, [208,30,36,255]);
        assert_ne!(actual.get_pixel(30,10), baseline.get_pixel(30,10));
        assert_eq!(actual.get_pixel(180,120), baseline.get_pixel(180,120));
        assert!((20..46).any(|y| (3..35).any(|x| {
            let p = actual.get_pixel(x,y).0;
            p[0] > 220 && p[1] > 180 && p[2] > 180
        })), "startup text glyphs are absent");
        assert!(!app.project.widget_blueprint.widgets[0].visible, "export changed authored state");
        let mp4 = output(&mut app, ExportFormat::Mp4, "overlay.mp4", true)?;
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg).args(["-v","error","-i"]).arg(mp4)
            .args(["-frames:v","1","-f","rawvideo","-pix_fmt","rgba","pipe:1"]).output()?;
        ensure!(decoded.status.success(), "Could not decode widget-overlay MP4: {}", String::from_utf8_lossy(&decoded.stderr));
        let pixel = &decoded.stdout[(10*320+30)*4..][..4];
        assert!(pixel[0] > 175 && pixel[1] < 70 && pixel[2] < 70, "encoded overlay missing: {pixel:?}");
        Ok(())
    }

    #[test]
    #[ignore = "requires native wgpu; verifies a cut-spanning PNG export"]
    fn retimed_bloom_reaches_png_export_only_after_the_cut() -> Result<()> {
        use crate::editor::add_menu::AddItem;
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Retime Export")?;
        let a = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0.3, 0., 3.))?;
        let b = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 3.))?;
        project.sequence.set_cut(0, a, &project.actors)?;
        project.sequence.set_cut(4, b, &project.actors)?;
        project.actors[b].lens_keys.post_bloom.extend([(3, 0.), (5, 6.)]);
        project.actors[b].lens_keys.post_bloom_threshold.insert(3, 0.05);
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
        let render = |app: &mut Editor, name: &str| -> Result<_> {
            let mut opts = Options::for_format(folder.path(), name, [128, 72], 3, 5, ExportFormat::PngSequence)?;
            opts.shutter.samples = 1;
            let mut scene = app.movie_snapshot(&opts)?;
            scene.unlit = true;
            scene.outdoor = false;
            let dest = export_movie(&scene, &gpu, &opts, &Progress::default())?;
            let images = (3..=5).map(|frame| {
                Ok(image::open(dest.join(format!("frame_{frame:04}.png")))?.into_rgba8())
            }).collect::<Result<Vec<_>>>()?;
            Ok(images)
        };
        let before = render(&mut app, "before")?;
        assert!(super::super::dope_sheet::retime_sequence_range(&mut app.project, 5, 5, 1, 1., 1)
            .map_err(anyhow::Error::msg)?);
        let after = render(&mut app, "after")?;
        assert_eq!(app.project.sequence.cut_at(3), Some(a));
        assert_eq!(app.project.sequence.cut_at(4), Some(b));
        assert_eq!(before[0], after[0], "retiming camera B must not affect the preceding cut");
        for i in [1, 2] {
            let changed = before[i].pixels().zip(after[i].pixels()).filter(|(a, b)| a != b).count();
            eprintln!("Frame {} after cut: {changed} different pixels", i + 3);
            assert!(changed > 10, "retimed bloom must change rendered pixels after the cut");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter supporting 4× MSAA"]
    fn movie_hardware_msaa_changes_exported_geometry_coverage() -> Result<()> {
        use crate::editor::add_menu::AddItem;
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(
            Viewport::new(&gpu), Project::create(folder.path(), "Export MSAA")?,
        )?;
        ensure!(app.gpu.hardware_msaa_supported(), "Test adapter lacks hardware MSAA");
        for actor in &mut app.project.actors { actor.visible = false; }
        let cuts: Vec<_> = app.project.sequence.camera_cuts().keys().copied().collect();
        for frame in cuts { app.project.sequence.remove_cut(frame); }
        let cube = app.project.actors.len();
        assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
        app.project.actors[cube].rotation = Vec3::new(11., 21., 23.);
        let render = |app: &mut Editor, aa: bool| -> Result<image::RgbaImage> {
            app.chrome.performance.msaa4 = !aa;
            let output = if aa { "msaa-on" } else { "msaa-off" };
            let mut opts = Options::for_format(folder.path(), output, [122, 82], 0, 0, ExportFormat::PngSequence)?;
            opts.shutter.samples = 1;
            opts.hardware_msaa = aa;
            let mut scene = app.movie_snapshot(&opts)?;
            scene.unlit = true;
            scene.outdoor = false;
            scene.camera = OrbitCamera { target: Vec3::ZERO, distance: 3., yaw: 0., pitch: 0., roll: 0. };
            let out = export_movie(&scene, &gpu, &opts, &Progress::default())?;
            Ok(image::open(out.join("frame_0000.png"))?.into_rgba8())
        };
        let off = render(&mut app, false)?;
        let on = render(&mut app, true)?;
        assert_eq!(on.dimensions(), (122, 82));
        let changed = off.pixels().zip(on.pixels()).filter(|(a, b)| a != b).count();
        eprintln!("Movie MSAA A/B: {changed} changed pixels");
        assert!(changed > 12 && changed < 122 * 82 / 3);
        Ok(())
    }

    #[test]
    fn queue_status_retry_preserves_existing_outputs_and_other_jobs() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let next = MrqQueueItem { output: "later".into(), format: ExportFormat::PngSequence, ..Default::default() };
        let mut queue = MrqQueueFile { version: 1, jobs: vec![
            MrqQueueItem { status: MrqJobStatus::Running, ..next.clone() },
            MrqQueueItem { output: "already done".into(), status: MrqJobStatus::Completed, ..next.clone() },
        ] };
        let path = root.join("queue.mrq.json");
        queue.save(&path)?;
        queue = MrqQueueFile::load(&path)?;
        assert_eq!(queue.jobs[0].status, MrqJobStatus::Interrupted);
        assert!(queue.retry(1, root, &Sequence::default()).is_err());
        queue.fail(0, &ExportCancelled.into());
        assert_eq!(queue.jobs[0].status, MrqJobStatus::Canceled);
        queue.fail(0, &anyhow!("encoder failed"));
        assert_eq!(queue.jobs[0].status, MrqJobStatus::Failed);
        queue.fail(0, &anyhow!("write failed").context(PartialSequencePublication(root.join("later"))));
        assert_eq!(queue.jobs[0].status, MrqJobStatus::Partial);
        std::fs::create_dir(root.join("later"))?;
        std::fs::write(root.join("later").join("frame_0000.png"), b"existing")?;
        assert!(queue.retry(0, root, &Sequence::default()).is_err());
        assert_eq!(std::fs::read(root.join("later").join("frame_0000.png"))?, b"existing");
        assert_eq!(queue.jobs[0].status, MrqJobStatus::Partial);
        queue.jobs[0].output = "fresh".into();
        queue.retry(0, root, &Sequence::default())?;
        assert_eq!(queue.jobs[0].status, MrqJobStatus::Pending);
        assert!(queue.jobs[0].error.is_none());
        assert_eq!(queue.jobs[1].status, MrqJobStatus::Completed);
        Ok(())
    }

    #[test]
    fn frame_publish_failure_or_cancel_leaves_no_partial_sequence() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let stage_frame = || -> Result<tempfile::TempPath> {
            let mut file = tempfile::NamedTempFile::new_in(temp.path())?;
            file.write_all(b"test frame")?;
            Ok(file.into_temp_path())
        };
        let destination = temp.path().join("output");
        let progress = Progress::default();
        progress.cancel.store(true, Relaxed);
        let err = publish_frame_sequence(&destination, vec![(0, stage_frame()?)], "png", &progress).unwrap_err();
        assert!(err.is::<ExportCancelled>());
        assert!(!destination.exists());
        progress.cancel.store(false, Relaxed);
        let frames = vec![(0, stage_frame()?), (0, stage_frame()?)];
        let err = publish_frame_sequence(&destination, frames, "png", &progress).unwrap_err();
        assert!(!err.is::<PartialSequencePublication>());
        assert!(!destination.exists());
        let frames = vec![(0, stage_frame()?), (1, stage_frame()?)];
        publish_frame_sequence(&destination, frames, "png", &progress)?;
        assert_eq!(std::fs::read_dir(&destination)?.count(), 2);
        Ok(())
    }

    #[test]
    #[ignore = "requires native wgpu; starts, cancels and retries the real queue worker"]
    fn movie_queue_cancels_without_publishing_then_retries_successfully() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(
            Viewport::new(&gpu), Project::create(folder.path(), "Queue Retry")?,
        )?;
        let root = app.project.root.clone();
        let job = MrqQueueItem {
            output: "frames".into(), format: ExportFormat::PngSequence,
            size: [128, 72], last: 2, shutter: Shutter { samples: 1, ..Default::default() },
            ..Default::default()
        };
        let completed = MrqQueueItem { label: "Prior".into(), status: MrqJobStatus::Completed, ..job.clone() };
        app.movie.queue.jobs.extend([job, completed.clone()]);
        let ctx = egui::Context::default();
        let pump = |app: &mut Editor| {
            let deadline = Instant::now() + Duration::from_secs(150);
            while app.movie.job.is_some() && Instant::now() < deadline {
                app.movie_export_ui(&ctx);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(app.movie.job.is_none(), "queue worker did not finish");
        };
        app.start_queue_job(0, &ctx);
        app.movie.job.as_ref().context("missing queued render worker")?.counts.cancel.store(true, Relaxed);
        pump(&mut app);
        assert_eq!(app.movie.queue.jobs[0].status, MrqJobStatus::Canceled);
        assert!(!root.join("frames").exists());
        app.movie.queue.retry(0, &root, &app.project.sequence)?;
        app.start_queue_job(0, &ctx);
        pump(&mut app);
        assert_eq!(app.movie.queue.jobs[0].status, MrqJobStatus::Completed);
        assert_eq!(app.movie.queue.jobs[1], completed);
        for i in 0..=2 {
            assert_eq!(image::open(root.join("frames").join(format!("frame_{i:04}.png")))?.into_rgba8().dimensions(), (128, 72));
        }
        Ok(())
    }

    #[test]
    #[ignore = "Vulkan; cancel, reopen and compare PNG/EXR frames against uninterrupted export"]
    fn resume_frame_sequences_match_uninterrupted_export() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let root = tempfile::tempdir()?;
        let mut project = Project::create(root.path(), "Recovery")?;
        let cam = project.place_scene_actor(SceneActorKind::CineCamera, glam::Vec3::new(0., 1., 3.))?;
        project.sequence.set_cut(3, cam, &project.actors)?;
        let dir = project.root.clone();
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.execute_add_item(crate::editor::add_menu::AddItem::Cube, Some(glam::Vec3::new(-0.35, 1., 0.)));
        let cube = app.project.actors.len() - 1;
        ensure!(cube != cam, "Could not add the moving test cube");
        let mut pose = crate::sequence::Pose::capture(&app.project.actors[cube]);
        app.project.sequence.key(cube, 3, pose)?;
        pose.position.x += 0.7;
        app.project.sequence.key(cube, 5, pose)?;
        app.project.save()?;
        for (format, ext) in [(ExportFormat::PngSequence, "png"), (ExportFormat::ExrSequence, "exr")] {
            let mut opts = Options::for_format(&dir, &format!("direct-{ext}"), [80, 48], 3, 5, format)?;
            opts.shutter.samples = 2;
            let scene = app.movie_snapshot(&opts)?;
            let direct = export_movie(&scene, &gpu, &opts, &Progress::default())?;
            if format == ExportFormat::PngSequence {
                assert_ne!(std::fs::read(direct.join("frame_0003.png"))?,
                    std::fs::read(direct.join("frame_0005.png"))?, "fixture must visibly move");
            }
            opts.path = dir.join(format!("resume-{ext}"));
            opts.resume_key = Some(checkpoint::project_key(&dir)?);
            let stopped = Progress::default();
            stopped.stop_after.store(1, Relaxed);
            assert!(export_movie(&scene, &gpu, &opts, &stopped).unwrap_err().is::<ExportCancelled>());
            let first = opts.path.join(format!("frame_0003.{ext}"));
            let saved = std::fs::read(&first)?;
            assert!(!opts.path.join(format!("frame_0004.{ext}")).exists());

            let mut reopened = Editor::from_project(Viewport::new(&gpu), Project::open_existing(&dir)?)?;
            let resumed_scene = reopened.movie_snapshot(&opts)?;
            let mut changed = opts.clone();
            changed.resume_key = Some("changed-inputs".into());
            let error = export_movie(&resumed_scene, &gpu, &changed, &Progress::default()).unwrap_err();
            assert!(error.to_string().contains("Cannot resume"));
            assert_eq!(std::fs::read(&first)?, saved);
            let path = export_movie(&resumed_scene, &gpu, &opts, &Progress::default())?;
            for frame in 3..=5 {
                let name = format!("frame_{frame:04}.{ext}");
                let resumed = std::fs::read(path.join(&name))?;
                let reference = std::fs::read(direct.join(&name))?;
                assert!(resumed == reference, "{ext} frame {frame} differs after resume");
            }
            assert_eq!(std::fs::read(&first)?, saved);
        }
        Ok(())
    }

    fn saved_look_queue(project: &Project) -> Result<PathBuf> {
        project.save()?;
        let path = project.root.join("look.mrq.json");
        let job = MrqQueueItem {
            format: ExportFormat::PngSequence, output: "take".into(), size: [96, 64],
            first: 0, last: 0, ..Default::default()
        };
        MrqQueueFile { version: 1, jobs: vec![job] }.save(&path)?;
        Ok(path)
    }

    #[test]
    #[ignore = "native wgpu; actual --mrq PNG readback with project color transform"]
    fn headless_saved_look_uses_cube() -> Result<()> {
        let root = tempfile::tempdir()?;
        let project = Project::create(root.path(), "Studio grade")?;
        super::super::project_settings::save_test_lut_settings(&project.root)?;
        std::fs::write(project.root.join("look.cube"), format!("LUT_3D_SIZE 2\n{}", "1 0 0\n".repeat(8)))?;
        let queue = saved_look_queue(&project)?;
        run_headless_mrq(&queue, None, false)?;
        let frame = image::open(project.root.join("take/frame_0000.png"))?.to_rgb8();
        let [r, g, b] = frame.get_pixel(48, 32).0;
        eprintln!("Headless cube: {r} {g} {b}");
        assert!(r > 240 && g < 10 && b < 10, "saved LUT was lost during capture");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu; saved environment without an editor update loop"]
    fn headless_saved_look_restores_hdri() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut project = Project::create(root.path(), "Outdoor HDRI")?;
        project.outdoor = true;
        let asset = "green.hdr";
        let content = project.root.join("Content");
        std::fs::create_dir_all(&content)?;
        image::codecs::hdr::HdrEncoder::new(std::fs::File::create(content.join(asset))?)
            .encode(&vec![image::Rgb([0.01, 4., 0.01]); 128 * 64], 128, 64)?;
        project.sequence.environment = Some(crate::environment_probe::Settings {
            asset: asset.into(), label: "Green".into(), strength: 1., yaw_degrees: 30., background: true,
        });
        let queue = saved_look_queue(&project)?;
        run_headless_mrq(&queue, None, true)?;
        let frame = image::open(project.root.join("take/frame_0000.png"))?.to_rgb8();
        let [r, g, b] = frame.get_pixel(48, 32).0;
        eprintln!("Headless HDRI: {r} {g} {b}");
        assert!(g > 150 && r < 100 && b < 100, "missing authored background");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu; no fallback output for broken saved looks"]
    fn headless_saved_look_rejects_missing_cube() -> Result<()> {
        let root = tempfile::tempdir()?;
        let project = Project::create(root.path(), "Missing grade")?;
        super::super::project_settings::save_test_lut_settings(&project.root)?;
        let path = saved_look_queue(&project)?;
        let error = run_headless_mrq(&path, None, false).unwrap_err();
        assert!(format!("{error:#}").contains("look.cube"));
        assert_eq!(MrqQueueFile::load(&path)?.jobs[0].status, MrqJobStatus::Failed);
        assert!(!project.root.join("take").exists());
        Ok(())
    }

    #[test]
    #[ignore = "Vulkan; executes the same saved queue entry point as --mrq --resume-frames"]
    fn headless_resume_reuses_checkpoint_and_refuses_edited_scene() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut project = Project::create(root.path(), "Saved Resume")?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, glam::Vec3::new(0., 1., 3.))?;
        project.sequence.set_cut(2, camera, &project.actors)?;
        project.save()?;
        let queue_path = project.root.join("render-queue.mrq.json");
        let mut queue = MrqQueueFile { version: 1, jobs: vec![MrqQueueItem {
            format: ExportFormat::PngSequence, output: "take".into(), size: [64, 48],
            first: 2, last: 3, ..Default::default()
        }] };
        queue.save(&queue_path)?;
        run_headless_mrq(&queue_path, None, true)?;
        let output = project.root.join("take");
        let first = output.join("frame_0002.png");
        let last = output.join("frame_0003.png");
        let expected = std::fs::read(&last)?;
        let first_timestamp = first.metadata()?.modified()?;
        std::fs::remove_file(&last)?;
        queue.jobs[0].status = MrqJobStatus::Running;
        queue.save(&queue_path)?;

        // Changing a saved camera changes the real production key, not just the test's key.
        let manifest = project.root.join(Project::MANIFEST);
        let original = std::fs::read(&manifest)?;
        project.actors[camera].position.x += 1.;
        project.save()?;
        let error = run_headless_mrq(&queue_path, None, true).unwrap_err();
        assert!(error.to_string().contains("Cannot resume"));
        assert!(!last.exists());
        assert_eq!(first.metadata()?.modified()?, first_timestamp);
        assert_eq!(MrqQueueFile::load(&queue_path)?.jobs[0].status, MrqJobStatus::Failed);

        std::fs::write(&manifest, original)?;
        run_headless_mrq(&queue_path, None, true)?;
        let resumed = MrqQueueFile::load(&queue_path)?;
        assert_eq!(resumed.jobs[0].status, MrqJobStatus::Completed);
        let report = resumed.jobs[0].last_report.as_ref().context("missing resume report")?;
        assert_eq!((report.resumed_frames, report.rendered_frames, report.published_frames),
            (Some(1), Some(1), Some(2)));
        assert_eq!(std::fs::read(&last)?, expected);
        assert_eq!(first.metadata()?.modified()?, first_timestamp);
        Ok(())
    }

    #[test]
    fn queue_reopen_preserves_overrides_and_legacy_defaults() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("render-queue.mrq.json");
        let job = MrqQueueItem {
            label: "Night Cut".into(), output: "exports/Night Frames".into(),
            format: ExportFormat::ExrSequence, size: [720, 960], first: 12, last: 16,
            shutter: Shutter { angle: 113., samples: 8, override_camera: true,
                timing: ShutterTiming::Close, mode: MotionBlurMode::Sampled },
            supersample: true, hardware_msaa: true, cinematic_shadows: true,
            ambient_occlusion: true, widget_overlay: true, shot_edit: true,
            aov: AovPasses { beauty: false, beauty_mode: ExrBeauty::SceneLinearAlpha, depth: true, normals: false, object_id: true,
                motion_vectors: true, half_float: false },
            ..Default::default()
        };
        let queue = MrqQueueFile { version: 1, jobs: vec![job.clone(), MrqQueueItem::default()] };
        queue.save(&path)?;
        let saved = std::fs::read(&path)?;
        let reopened = MrqQueueFile::load(&path)?;
        assert_eq!(reopened, queue);
        assert_eq!(std::fs::read(&path)?, saved);
        let opts = Options::from_mrq_item(folder.path(), &reopened.jobs[0])?;
        assert_eq!(opts.path, folder.path().join(&job.output));
        assert_eq!((opts.first, opts.last, opts.size, opts.format), (12, 16, [720, 960], ExportFormat::ExrSequence));
        assert_eq!(opts.shutter, job.shutter);
        assert_eq!(opts.aov, job.aov);
        assert!(opts.supersample && opts.hardware_msaa && opts.cinematic_shadows
            && opts.ambient_occlusion && opts.widget_overlay && opts.shot_edit);
        // 1 depth, 3 ID and 2 velocity FLOAT channels. Account for scanline data and offsets.
        assert_eq!(opts.minimum_storage_bytes(opts.total()), (720 * 960 * 24 + 960 * 16) * 5 + 65536);

        std::fs::write(&path, br#"{"jobs":[{"output":"legacy.mp4","first":2,"last":7}]}"#)?;
        let legacy = MrqQueueFile::load(&path)?;
        assert_eq!((legacy.jobs[0].first, legacy.jobs[0].last), (2, 7));
        assert!(!legacy.jobs[0].hardware_msaa);
        std::fs::write(&path, br#"{"version":2,"jobs":[]}"#)?;
        assert!(MrqQueueFile::load(&path).unwrap_err().to_string().contains("Unsupported render queue version 2"));
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu; executes the reloaded job through the editor queue worker"]
    fn reopened_render_queue_worker_keeps_original_range_and_dimensions() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let project = Project::create(folder.path(), "Queue Reload")?;
        let root = project.root.clone();
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let job = MrqQueueItem {
            output: "Reopened Take".into(), format: ExportFormat::PngSequence,
            size: [80, 126], first: 4, last: 6, hardware_msaa: true,
            supersample: true, ambient_occlusion: true, ..Default::default()
        };
        let path = root.join("render-queue.mrq.json");
        app.movie.queue.jobs.push(job.clone());
        app.movie.queue.save(&path)?;
        app.movie.queue.jobs.clear();
        app.movie.queue = MrqQueueFile::load(&path)?;
        assert_eq!(app.movie.queue.jobs, vec![job]);
        let ctx = egui::Context::default();
        app.start_queue_job(0, &ctx);
        let deadline = Instant::now() + Duration::from_secs(150);
        while app.movie.job.is_some() && Instant::now() < deadline {
            app.movie_export_ui(&ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(app.movie.queue.jobs[0].status, MrqJobStatus::Completed, "{:?}", app.movie.error);
        let report = app.movie.queue.jobs[0].last_report.as_ref().context("editor queue did not record its attempt")?;
        assert_eq!((report.requested_frames, report.rendered_frames, report.published_frames), (Some(3), Some(3), Some(3)));
        assert_eq!(report.status, MrqJobStatus::Completed);
        assert!(report.elapsed_ms.is_some() && !report.backend.is_empty() && !report.adapter.is_empty());
        app.movie.queue.save(&path)?;
        let reopened = MrqQueueFile::load(&path)?;
        assert_eq!(reopened.jobs[0].last_report.as_ref(), Some(report));
        let dest = root.join("Reopened Take");
        assert_eq!(std::fs::read_dir(&dest)?.count(), 3);
        for frame in 4..=6 {
            assert_eq!(image::image_dimensions(dest.join(format!("frame_{frame:04}.png")))?, (80, 126));
        }
        Ok(())
    }

    #[test]
    fn queue_edit_is_validated_in_place_and_keeps_job_settings() -> Result<()> {
        let root = tempfile::tempdir()?;
        let original = MrqQueueItem {
            label: "Hero Shot".into(),
            output: "original.mp4".into(),
            hardware_msaa: true,
            status: MrqJobStatus::Completed,
            ..Default::default()
        };
        let mut movie = MovieUi::default();
        movie.queue.jobs.extend([original.clone(), MrqQueueItem::default()]);
        let mut edit = original.clone();
        edit.size = [1025, 576];
        movie.queue_edit = Some((0, edit));
        assert!(movie.save_queue_edit(root.path(), &Sequence::default()).is_err());
        assert_eq!(movie.queue.jobs[0], original);
        let draft = &mut movie.queue_edit.as_mut().unwrap().1;
        draft.size = [1024, 576];
        draft.output = "new.mp4".into();
        draft.first = 15;
        draft.last = 30;
        movie.save_queue_edit(root.path(), &Sequence::default())?;
        let jobs = &movie.queue.jobs;
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[1], MrqQueueItem::default());
        let job = &jobs[0];
        assert_eq!((job.first, job.last, job.size), (15, 30, [1024, 576]));
        assert_eq!(job.output, "new.mp4");
        assert_eq!(job.label, "Hero Shot");
        assert_eq!(job.status, MrqJobStatus::Pending);
        assert!(job.hardware_msaa);
        assert!(movie.queue_edit.is_none());
        Ok(())
    }

    #[test]
    fn custom_export_dimensions_and_msaa_round_trip() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let mut movie = MovieUi::default();
        movie.size = CUSTOM_SIZE;
        movie.custom_size = [1024, 576];
        movie.hardware_msaa = true;
        movie.preset_name = "Custom review".into();
        movie.save_preset(root, false);
        let mut reopened = MovieUi::default();
        reopened.apply_preset(RenderPresets::load(root)?.0["Custom review"]);
        let direct = reopened.options(root)?;
        assert_eq!(direct.size, [1024, 576]);
        assert!(direct.hardware_msaa);
        let queued: MrqQueueItem = serde_json::from_str(&serde_json::to_string(&reopened.queue_item_from_current())?)?;
        let options = Options::from_mrq_item(root, &queued)?;
        assert_eq!(options.size, direct.size);
        assert_eq!(options.hardware_msaa, direct.hardware_msaa);
        assert!(check_export_msaa(true, false).is_err());
        assert!(check_export_msaa(false, false).is_ok());
        assert!(check_export_msaa(true, true).is_ok());
        let legacy: MrqQueueItem = serde_json::from_str("{}")?;
        assert!(!legacy.hardware_msaa);
        reopened.custom_size = [1025, 576];
        assert!(reopened.options(root).is_err());
        reopened.custom_size = [2050, 576];
        assert!(reopened.options(root).is_err());
        Ok(())
    }

    #[test]
    fn named_movie_presets_round_trip_and_do_not_change_shot_range_or_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut movie = MovieUi::default();
        movie.preset_name = "Review".into();
        movie.size = 0;
        movie.supersample = true;
        assert!(!movie.cinematic_shadows);
        assert!(!movie.ambient_occlusion);
        movie.cinematic_shadows = true;
        movie.ambient_occlusion = true;
        movie.widget_overlay = true;
        movie.shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: true, angle: 90., samples: 2, timing: ShutterTiming::Open };
        movie.save_preset(root, false);
        assert!(movie.preset_notice.as_ref().unwrap().0);
        movie.shutter.samples = 8;
        movie.save_preset(root, false);
        assert!(!movie.preset_notice.as_ref().unwrap().0, "no silent replacement");
        let initial = RenderPresets::load(root)?.0["Review"];
        assert_eq!(initial.shutter.samples, 2);
        movie.save_preset(root, true);
        let restored = RenderPresets::load(root)?.0["Review"];
        assert_eq!(restored.shutter.samples, 8);
        let mut reopened = MovieUi {
            destination: "Shot 7.mp4".into(),
            first: 12,
            last: 25,
            ..MovieUi::default()
        };
        reopened.apply_preset(restored);
        assert_eq!(reopened.size, 0);
        assert!(reopened.supersample);
        assert!(reopened.cinematic_shadows);
        assert!(reopened.ambient_occlusion);
        assert!(reopened.widget_overlay);
        let old: RenderPreset = serde_json::from_str(r#"{"size":[1920,1080],"shutter":{"angle":180,"samples":4}}"#)?;
        assert!(!old.supersample);
        assert!(!old.widget_overlay);
        reopened.apply_preset(old);
        assert!(!reopened.cinematic_shadows, "legacy presets must clear the override");
        assert!(!reopened.ambient_occlusion, "legacy presets default to AO off");
        assert!(!reopened.shutter.override_camera, "legacy presets use camera shutter settings");
        assert_eq!(old.shutter.timing, ShutterTiming::Center);
        assert_eq!(capture_size([1280, 720], true), [1600, 900]);
        assert_eq!(capture_size([1920, 1080], true), [2400, 1350]);
        assert_eq!(capture_size([1080, 1920], true), [1350, 2400]);
        movie.preset_name = "Reel".into();
        movie.size = 3;
        movie.save_preset(root, false);
        reopened.apply_preset(RenderPresets::load(root)?.0["Reel"]);
        assert_eq!(SIZES[reopened.size].0, [1080, 1920]);
        assert_eq!(reopened.shutter, Shutter { mode: MotionBlurMode::Sampled, override_camera: true, angle: 90., samples: 8, timing: ShutterTiming::Open });
        assert_eq!((reopened.first, reopened.last), (12, 25));
        assert_eq!(reopened.destination, "Shot 7.mp4");
        std::fs::write(root.join(PRESET_FILE), "corrupt")?;
        assert!(RenderPresets::store(root, "New", restored, false).is_err());
        assert_eq!(std::fs::read_to_string(root.join(PRESET_FILE))?, "corrupt");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter, FFmpeg and ffprobe required"]
    fn portrait_export_fills_the_frame_at_native_vertical_resolution() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(folder.path(), "Vertical", Starter::Outdoor)?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 22., 35.))?;
        let Some(SceneActor::CineCamera(settings)) = &mut project.actors[camera].scene else {
            unreachable!()
        };
        let lens = crate::project::CineLens::default();
        assert!(lens.gate_aspect().unwrap() > 1.);
        settings.lens = Some(lens);
        project.sequence.set_cut(0, camera, &project.actors)?;
        project.sequence.fps = 30;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut opts = Options::new(folder.path(), "vertical.mp4", [1080, 1920], 0, 1)?;
        opts.supersample = true;
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let probe = Command::new("ffprobe")
            .args(["-v","error","-select_streams","v:0","-show_entries","stream=width,height,r_frame_rate","-of","json"])
            .arg(&opts.path).output()?;
        assert!(probe.status.success());
        let values: serde_json::Value = serde_json::from_slice(&probe.stdout)?;
        let stream = &values["streams"][0];
        assert_eq!(stream["width"], 1080);
        assert_eq!(stream["height"], 1920);
        assert_eq!(stream["r_frame_rate"], "30/1");
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg)
            .args(["-v","error","-i"]).arg(&opts.path)
            .args(["-map","0:v:0","-frames:v","1","-vf","scale=18:32","-pix_fmt","rgb24","-threads","1","-f","rawvideo","-"])
            .output()?;
        assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
        assert_eq!(decoded.stdout.len(), 18 * 32 * 3);
        assert!(
            decoded.stdout[..18 * 3].iter().filter(|&&channel| channel > 24).count() > 18,
            "the top of the frame should contain sky, not a letterbox"
        );
        Ok(())
    }

    #[test]
    #[ignore = "opt-in fixed-shot diagnostic; requires project, baseline shader, and output directory"]
    fn compare_imported_character_contact_shadow_frames() -> Result<()> {
        use anyhow::Context;
        let project_dir = std::env::var_os("R3D_CONTACT_PROJECT").context("R3D_CONTACT_PROJECT")?;
        let output = PathBuf::from(std::env::var_os("R3D_CONTACT_OUTPUT").context("R3D_CONTACT_OUTPUT")?);
        let shader_path = std::env::var_os("R3D_CONTACT_BASELINE").context("R3D_CONTACT_BASELINE")?;
        let original_shader = std::fs::read_to_string(shader_path)?;
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Contact comparison adapter: {:?}", gpu.adapter.get_info());
        let project = Project::open(std::path::Path::new(&project_dir))?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.prepare_asset_modes(false);
        let physics = super::super::physics_inputs(&app.project, |_, a| app.meshes.get(a.asset));
        let meshes: Vec<_> = app.project.actors.iter().map(|a| {
            (a.visible && a.scene.is_none()).then(|| app.meshes.get(a.asset).cloned()).flatten()
        }).collect();
        let rigs = app.project.actors.iter().map(|a| {
            (a.visible && a.scene.is_none() && a.has_skeletal_animation())
                .then(|| app.project.assets[a.asset].mesh.rig.clone()).flatten()
        }).collect();
        let mut scene = MovieScene {
            actors: app.project.actors.clone(), meshes, rigs,
            sequence: app.project.sequence.clone(), blueprint: app.project.blueprint.clone(),
            widget_blueprint: Default::default(), camera: app.camera,
            view: app.free_view_config(), exposure_ev: app.viewport_exposure_ev(),
            display_grade: app.display_grade(), outdoor: app.project.outdoor, unlit: false,
            cinematic_shadows: false,
            ambient_occlusion: false,
            baked_shadow: app.active_baked_shadow(),
            room_lighting: app.active_room_lighting(),
            environment: None,
            dents: Default::default(), physics: crate::physics::Playback::new(physics).into(), physics_ground: None, dialogue: None, captions: None,
        };
        if let Ok(raw) = std::env::var("R3D_CONTACT_FOOT_ACTOR") {
            let index: usize = raw.parse()?;
            let actor = scene.actors.get(index).context("foot actor index")?;
            let position = |frame| scene.sequence.sample(index, frame).map_or(actor.position, |p| p.position);
            let centre = (position(252) + position(316)) * 0.5;
            let cuts: Vec<_> = scene.sequence.camera_cuts().keys().copied().collect();
            for frame in cuts { scene.sequence.remove_cut(frame); }
            scene.camera = OrbitCamera {
                target: centre + glam::Vec3::Y * 0.47,
                distance: 3.9, yaw: -0.22, pitch: 0.23,
                roll: 0.,
            };
            scene.view.fov_deg = 34.;
        }
        let mut sun_index = None;
        for (i, actor) in scene.actors.iter_mut().enumerate() {
            if let Some(SceneActor::DirectionalLight(light)) = &mut actor.scene {
                if light.atmosphere_sun {
                    sun_index = Some(i);
                    break;
                }
            }
        }
        let sun_index = sun_index.context("matching directional light")?;
        // Render identical authored camera, geometry, body pose, exposure and grade.
        // Turn on the same short contact length in both variants, not in the source project.
        std::fs::create_dir_all(&output)?;
        let render = |scene: &MovieScene, viewport: &mut Viewport, frame, suffix: &str| -> Result<Vec<u8>> {
            let size = [960, 540];
            scene.render(viewport, size, frame, frame as f32, None)?;
            let mut rgba = Vec::new();
            viewport.read_rgba(size, &mut None, &mut rgba)?;
            image::save_buffer(output.join(format!("{frame:04}-{suffix}.png")), &rgba, size[0], size[1], image::ColorType::Rgba8)?;
            Ok(rgba)
        };
        let mut old = Viewport::capture_with_shader(&gpu, &original_shader);
        let mut new = Viewport::new_capture(&gpu);
        for frame in [252, 272, 316] {
            let change_contact = |scene: &mut MovieScene, length| {
                if let Some(SceneActor::DirectionalLight(light)) = &mut scene.actors[sun_index].scene {
                    light.contact_shadow_length = length;
                }
            };
            change_contact(&mut scene, None);
            let before_off = render(&scene, &mut old, frame, "old-off")?;
            let after_off = render(&scene, &mut new, frame, "new-off")?;
            assert_eq!(before_off, after_off, "contact disabled must preserve the frame");
            change_contact(&mut scene, Some(0.24));
            let before = render(&scene, &mut old, frame, "old-on")?;
            let after = render(&scene, &mut new, frame, "new-on")?;
            let count = |a: &[u8], b: &[u8]| a.chunks_exact(4).zip(b.chunks_exact(4))
                .filter(|(p, q)| p.iter().zip(q.iter()).take(3).any(|(&a, &b)| a.abs_diff(b) >= 3)).count();
            eprintln!("Frame {frame}: old gain {} pixels; new gain {} pixels; solver difference {} pixels",
                count(&before_off, &before), count(&after_off, &after), count(&before, &after));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn camera_rail_reopens_and_matches_movie_camera_with_native_props() -> Result<()> {
        use super::super::{commands::Action, modes::Shape};
        use crate::sequence::{Interpolation, Pose};
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.actors[camera].rotation = Vec3::ZERO;
        let pose = |x, z| Pose { position: Vec3::new(x, 1., z), ..Pose::capture(&project.actors[camera]) };
        project.sequence.tracks.insert(camera, [(0, pose(-2., 5.)), (10, pose(0., 7.)), (20, pose(2., 5.))].into());
        project.sequence.set_cut(0, camera, &project.actors)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = egui::Context::default();
        app.select_actor(camera);
        assert!(app.convert_camera_track_to_rail(camera));
        assert_eq!(app.project.sequence.tracks[&camera][&0].interpolation, Interpolation::Spline);
        app.run_command(&ctx, Action::Undo);
        assert_eq!(app.project.sequence.tracks[&camera][&0].interpolation, Interpolation::Linear);
        app.run_command(&ctx, Action::Redo);
        assert_eq!(app.project.sequence.tracks[&camera][&0].interpolation, Interpolation::Spline);
        let legacy_midpoint = app.project.sequence.sample(camera, 5).unwrap().position;
        assert!(app.set_camera_rail_mode(camera, Interpolation::SplineConstantSpeed));
        let steady_midpoint = app.project.sequence.sample(camera, 5).unwrap().position;
        assert!(steady_midpoint.distance(legacy_midpoint) > 0.04);
        for (step, shape) in [Shape::Stairs, Shape::CameraBody, Shape::CameraDolly, Shape::CameraCrane].into_iter().enumerate() {
            let count = app.project.actors.len();
            app.author_mesh_at(shape, Vec3::splat(0.7), 8, false, None,
                Some(Vec3::new(step as f32 * 0.93 - 1.4, 0., 0.)));
            assert_eq!(app.project.actors.len(), count + 1, "{}", app.status.1);
        }
        assert!(app.save());
        let project = Project::open(&app.project.root)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        app.transport.seek(5);
        let (preview, _) = app.scene_camera_at(camera).context("camera preview")?;
        let scene = MovieScene {
            actors: app.project.actors.clone(),
            meshes: app.project.actors.iter().map(|a| a.scene.is_none().then(|| app.meshes[a.asset].clone())).collect(),
            rigs: vec![None; app.project.actors.len()],
            sequence: app.project.sequence.clone(), blueprint: Default::default(),
            widget_blueprint: Default::default(), camera: OrbitCamera::default(),
            view: ViewConfig::default(), exposure_ev: 0., display_grade: Default::default(),
            outdoor: false, unlit: true, cinematic_shadows: false, ambient_occlusion: false, baked_shadow: None, room_lighting: None, environment: None, dents: Default::default(), physics: Default::default(), physics_ground: None, dialogue: None, captions: None,
        };
        let camera_at = |time| {
            let matrices: Vec<_> = (0..scene.actors.len()).map(|i| scene.transform(i, time, None)).collect();
            scene.view_at(time as u32, time, &matrices).0
        };
        let eye = |camera: OrbitCamera| camera.ray_for(1., glam::Vec2::ZERO, Default::default()).0;
        assert_eq!(app.project.sequence.tracks[&camera][&0].interpolation, Interpolation::SplineConstantSpeed);
        assert!(eye(preview).abs_diff_eq(steady_midpoint, 1e-5));
        assert!(eye(preview).abs_diff_eq(eye(camera_at(5.)), 1e-5));
        assert!(eye(camera_at(5.5)).x > eye(preview).x);
        let mut viewport = Viewport::new_capture(&gpu);
        let mut staging = None;
        let mut render = |frame, t| -> Result<Vec<u8>> {
            scene.render(&mut viewport, [128, 80], frame, t, None)?;
            let mut pixels = Vec::new();
            viewport.read_rgba([128, 80], &mut staging, &mut pixels)?;
            Ok(pixels)
        };
        assert_ne!(render(5, 5.)?, render(10, 10.)?);
        Ok(())
    }

    #[test]
    #[ignore = "native GPU and R3D_PORTRAIT_VRM model fixture required"]
    fn portrait_focus_button_tracks_animated_avatar_in_preview_and_export() -> Result<()> {
        use crate::editor::add_menu::AddItem;
        use eframe::egui::{Pos2, Rect};
        let path = std::env::var_os("R3D_PORTRAIT_VRM").context("portrait VRM fixture")?;
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let adapter = gpu.adapter.get_info();
        eprintln!("Portrait DoF on {} ({:?})", adapter.name, adapter.backend);
        let folder = tempfile::tempdir()?;
        let mut project = Project::open(folder.path())?;
        let asset = project.import(std::path::Path::new(&path))?;
        let avatar = project.place(asset)?;
        project.actors[avatar].position = Vec3::ZERO;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 1.35, 3.2))?;
        project.actors[camera].rotation = Vec3::new(-5., 0., 0.);
        let standing = crate::sequence::Pose::capture(&project.actors[avatar]);
        project.sequence.tracks.insert(avatar, [(0, standing), (24, crate::sequence::Pose {
            position: Vec3::new(0., 0., 0.55), ..standing
        })].into());
        project.sequence.set_cut(0, camera, &project.actors)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        for x in [-1.35, -0.85, -0.35, 0.2, 0.75, 1.25] {
            assert!(app.execute_add_item(AddItem::Cube, Some(Vec3::new(x, 1.15, -2.4))));
            app.project.actors[app.selected_actor.unwrap()].scale = 0.28;
        }

        app.select_actor(avatar);
        let ctx = egui::Context::default();
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(740., 980.))),
                events, ..Default::default()
            }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| app.actor_details(ui)); });
        };
        draw(&mut app, vec![]);
        draw(&mut app, vec![]);
        let btn = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-focus-camera-on-character")))
            .context("portrait button")?.center();
        for pressed in [true,false] {
            draw(&mut app, vec![egui::Event::PointerMoved(btn), egui::Event::PointerButton {
                pos: btn, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
        let Some(SceneActor::CineCamera(lens)) = app.project.actors[camera].scene else { unreachable!() };
        assert!(lens.depth_of_field && lens.focus_on_face);
        assert_eq!(lens.focus_tracking.unwrap().target, Some(avatar));
        assert!(app.save());
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open_existing(folder.path())?)?;
        app.show_sequencer = true;
        let size = [480, 272];
        let opts = Options::for_format(folder.path(), "portrait", size, 0, 24, ExportFormat::PngSequence)?;
        let scene = app.movie_snapshot(&opts)?;
        let mut capture = Viewport::new_capture(&gpu);
        let mut focused = Vec::new();
        let mut focus_depths = Vec::new();
        for frame in [0, 12, 24] {
            app.transport.seek(frame);
            let (view, lens) = app.resolved_scene_camera_at(camera).context("preview focus")?;
            let pivot = app.actor_visual_transform(avatar, &app.project.actors[avatar]).w_axis.truncate();
            let (eye, forward) = view.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
            let pivot_depth = (pivot - eye).dot(forward);
            assert!((lens.focus_distance - pivot_depth).abs() > 0.03, "must not focus the avatar pivot");
            scene.render(&mut capture, size, frame, frame as f32, None)?;
            assert!((capture.focus_blur.context("export focus")?.focal_distance - lens.focus_distance).abs() < 1e-5);
            focus_depths.push(lens.focus_distance);
        }
        assert!((focus_depths[2] - focus_depths[0]).abs() > 0.35);
        capture.read_rgba(size, &mut None, &mut focused)?;
        if let Some(SceneActor::CineCamera(lens)) = &mut app.project.actors[camera].scene {
            lens.depth_of_field = false;
        }
        let mut sharp = Vec::new();
        app.movie_snapshot(&opts)?.render(&mut capture, size, 24, 24., None)?;
        capture.read_rgba(size, &mut None, &mut sharp)?;
        assert!(focused.chunks_exact(4).zip(sharp.chunks_exact(4)).filter(|(a,b)| a != b).count() > 100);
        if let Some(output) = std::env::var_os("R3D_PORTRAIT_PROOF") {
            let folder = std::path::Path::new(&output);
            image::save_buffer(folder.join("Portrait - DoF on.png"), &focused,
                size[0], size[1], image::ColorType::Rgba8)?;
            image::save_buffer(folder.join("Portrait - DoF off.png"), &sharp,
                size[0], size[1], image::ColorType::Rgba8)?;
        }
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required"]
    fn tracked_cine_focus_matches_preview_and_movie_subframes() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Z * 5.)?;
        let target = project.place_scene_actor(SceneActorKind::Empty, Vec3::X)?;
        // The camera must keep its authored aim, even for an off-axis target.
        project.actors[camera].rotation = Vec3::ZERO;
        let Some(SceneActor::CineCamera(lens)) = project.actors[camera].scene.as_mut() else {
            unreachable!()
        };
        lens.depth_of_field = true;
        lens.aperture = 1.2;
        lens.focus_tracking = Some(crate::project::LookAtTracking {
            enabled: true, target: Some(target), offset: Vec3::ZERO,
        });
        let a = crate::sequence::Pose::capture(&project.actors[target]);
        let b = crate::sequence::Pose { position: Vec3::X - Vec3::Z * 4., ..a };
        let c = crate::sequence::Pose { position: Vec3::X + Vec3::Z * 10., ..a };
        project.sequence.tracks.insert(target, [(0, a), (4, b), (8, c)].into());
        project.actors[camera].lens_keys.focus = [(0, 3.), (8, 7.)].into();
        project.sequence.set_cut(0, camera, &project.actors)?;
        project.save()?;
        let mut editor = Editor::from_project(Viewport::new(&gpu), Project::open(&project.root)?)?;
        editor.show_sequencer = true;
        editor.transport.seek(2);
        let (view, lens) = editor.resolved_scene_camera_at(camera).context("camera settings")?;
        let (_, forward) = view.ray_for(1., glam::Vec2::ZERO, Default::default());
        assert!(forward.abs_diff_eq(-Vec3::Z, 1e-5));
        assert_eq!(lens.focus_distance, 7.);
        let scene = MovieScene {
            actors: editor.project.actors.clone(),
            meshes: vec![None; editor.project.actors.len()],
            rigs: vec![None; editor.project.actors.len()],
            sequence: editor.project.sequence.clone(),
            blueprint: Default::default(),
            widget_blueprint: Default::default(),
            camera: OrbitCamera::default(),
            view: ViewConfig::default(),
            exposure_ev: 0., display_grade: Default::default(), outdoor: false,
            unlit: false, cinematic_shadows: false, ambient_occlusion: false, baked_shadow: None, room_lighting: None, environment: None, dents: Default::default(), physics: Default::default(), physics_ground: None, dialogue: None, captions: None,
        };
        let mut viewport = Viewport::new_capture(&gpu);
        scene.render(&mut viewport, [64, 64], 2, 2., None)?;
        let depth = viewport.focus_blur.unwrap();
        assert_eq!(depth.focal_distance, lens.focus_distance);
        assert_eq!(depth.normalized_radius, lens.focus_blur().unwrap().normalized_radius);
        scene.render(&mut viewport, [64, 64], 2, 2.5, None)?;
        assert_eq!(viewport.focus_blur.unwrap().focal_distance, 7.5);
        scene.render(&mut viewport, [64, 64], 8, 8., None)?;
        assert_eq!(viewport.focus_blur.unwrap().focal_distance, 7.);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required"]
    fn keyed_camera_lens_reopens_and_evaluates_at_movie_subframes() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Z * 5.)?;
        let actor = &mut project.actors[camera];
        let Some(SceneActor::CineCamera(lens)) = actor.scene.as_mut() else {
            unreachable!()
        };
        lens.depth_of_field = true;
        actor.lens_keys.focal = [(0, 20.), (10, 40.)].into();
        actor.lens_keys.focus = [(0, 2.), (5, 3.), (10, 8.)].into();
        actor.lens_keys.aperture = [(0, 2.), (10, 6.)].into();
        project.sequence.set_cut(0, camera, &project.actors)?;
        project.save()?;
        let saved = Project::open(&project.root)?;
        let mut editor = Editor::from_project(Viewport::new(&gpu), saved)?;
        editor.transport.seek(5);
        let (_, fov) = editor.scene_camera_at(camera).context("missing camera")?;
        let scene = MovieScene {
            actors: editor.project.actors.clone(),
            meshes: vec![None; editor.project.actors.len()],
            rigs: vec![None; editor.project.actors.len()],
            sequence: editor.project.sequence.clone(),
            blueprint: Default::default(),
            widget_blueprint: Default::default(),
            camera: OrbitCamera::default(),
            view: ViewConfig::default(),
            exposure_ev: 0.,
            display_grade: Default::default(),
            outdoor: false,
            unlit: false,
            cinematic_shadows: false,
            ambient_occlusion: false,
            baked_shadow: None, room_lighting: None, environment: None,
            dents: Default::default(), physics: Default::default(),
            physics_ground: None,
            dialogue: None, captions: None,
        };
        let mut viewport = Viewport::new_capture(&gpu);
        scene.render(&mut viewport, [64, 64], 5, 5.0, None)?;
        assert!((viewport.fov_deg - fov).abs() < 1e-5);
        assert_eq!(viewport.focus_blur.unwrap().focal_distance, 3.);
        scene.render(&mut viewport, [64, 64], 5, 5.5, None)?;
        assert!(viewport.fov_deg < fov);
        let blur = viewport.focus_blur.unwrap();
        assert!((blur.focal_distance - 3.5).abs() < 1e-5);
        let height = crate::project::CineLens::default().sensor_height_mm / 1000.;
        let expected_radius = 0.031_f32.powi(2) / (2. * 4.2 * (3.5 - 0.031) * height);
        assert!((blur.normalized_radius - expected_radius).abs() < 1e-6);
        Ok(())
    }

    fn nine_rig_project(root: &Path) -> Result<(Project, usize)> {
        let mut project = Project::open(root)?;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
        let asset = project.import(&source)?;
        let mut hero = 0;
        for n in 0..9 {
            hero = project.place(asset)?;
            let actor = &mut project.actors[hero];
            // Only the ninth arm is in frame. A frozen bind pose must fail the movie check.
            actor.position.x = (8 - n) as f32 * 10.;
            actor.playback = Some(crate::rig::Playback {
                speed: 4.,
                repeat: false,
                ..crate::rig::Playback::new(0)
            });
        }
        project.save()?;
        Ok((Project::open(&project.root)?, hero))
    }

    #[test]
    fn movie_rigs_keep_all_nine_actors_and_preserve_hidden_and_static_slots() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut project, hero) = nine_rig_project(dir.path())?;
        assert_eq!(movie_rigs(&project).iter().flatten().count(), 9);
        project.actors[hero - 2].visible = false;
        project.actors[hero - 1].playback = None;
        let rigs = movie_rigs(&project);
        assert_eq!(rigs.len(), project.actors.len());
        assert_eq!(rigs.iter().flatten().count(), 7);
        assert!(rigs[hero - 2].is_none() && rigs[hero - 1].is_none() && rigs[hero].is_some());
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn ninth_rig_gets_preview_priority_and_moves_in_decoded_movie() -> Result<()> {
        let gpu = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Nine-arm adapter: {:?}", gpu.adapter.get_info());
        let dir = tempfile::tempdir()?;
        let (project, hero) = nine_rig_project(dir.path())?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.selected_actor = Some(hero);
        assert_eq!(app.refresh_rig_poses(None), 9);
        assert_eq!(app.posed_meshes.len(), crate::rig::ACTIVE_RIGS);
        assert!(app.posed_meshes.contains_key(&hero));
        // The movie must not use the limited preview snapshot or depend on selection.
        app.selected_actor = None;
        assert_eq!(app.refresh_rig_poses(None), 9);
        assert!(!app.posed_meshes.contains_key(&hero));
        app.camera = OrbitCamera {
            target: Vec3::new(0., 0.8, 0.),
            distance: 3.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        app.gpu.unlit = true;
        let opts = Options::new(dir.path(), "ninth.mp4", [320, 180], 0, 6)?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let started = Instant::now();
        app.start_movie(opts.clone(), &ctx)?;
        while app.movie.job.is_some() && started.elapsed() < Duration::from_secs(120) {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.movie_export_ui(ctx));
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let elapsed = started.elapsed();
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&opts.path)
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .output()?;
        assert!(decoded.status.success(), "{}", String::from_utf8_lossy(&decoded.stderr));
        let stride = 320 * 180 * 3;
        assert_eq!(decoded.stdout.len(), 7 * stride);
        let changed = decoded.stdout[..stride].chunks_exact(3)
            .zip(decoded.stdout[6 * stride..].chunks_exact(3))
            .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 30))
            .count();
        eprintln!("9 two-joint arms, 7 frames at 320x180, export {elapsed:?}, {changed} changed pixels");
        assert!(changed > 100, "the only arm in frame must visibly deform");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn skeletal_clip_is_evaluated_by_mp4_export_worker() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let source =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
        let asset = project.import(&source)?;
        let actor = project.place(asset)?;
        project.actors[actor].animation_sections = vec![
            crate::rig::Section {
                playback: crate::rig::Playback {
                    speed: 4.,
                    ..crate::rig::Playback::new(0)
                },
                end: 5,
            },
            crate::rig::Section {
                playback: crate::rig::Playback {
                    start_frame: 2,
                    speed: 0.3,
                    ..crate::rig::Playback::new(0)
                },
                end: 8,
            },
        ];
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.camera = OrbitCamera {
            target: Vec3::new(0., 0.8, 0.),
            distance: 3.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let opts = Options::new(dir.path(), "skeletal.mp4", [320, 180], 0, 6)?;
        let ctx = egui::Context::default();
        theme(&ctx);
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&opts.path)
            .args(["-f", "framemd5", "-"])
            .output()?;
        assert!(decoded.status.success());
        let text = String::from_utf8(decoded.stdout)?;
        let mut hashes = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.rsplit(',').next().map(str::trim));
        let first = hashes.next().context("missing exported first frame")?;
        assert_ne!(
            hashes.last(),
            Some(first),
            "fixed camera and actor: movement must be skinning"
        );
        Ok(())
    }


    #[test]
    #[ignore = "set RUST3D_SIGNAL_DIR to render the original 1080p Signal at Dusk sequence"]
    fn write_signal_at_dusk_sequence() -> Result<()> {
        let Some(path) = std::env::var_os("RUST3D_SIGNAL_DIR").map(PathBuf::from) else { return Ok(()); };
        let sources = std::env::var_os("RUST3D_SIGNAL_ASSETS").map(PathBuf::from).context("Signal Assets folder")?;
        let gpu = if cfg!(windows) {
            let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: wgpu::Backends::DX12, ..Default::default() });
            let adapter = instance.enumerate_adapters(wgpu::Backends::DX12).into_iter()
                .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
                .max_by_key(|a| if a.get_info().device_type == wgpu::DeviceType::DiscreteGpu { 2 } else { 1 })
                .context("DirectX 12 graphics adapter")?;
            let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;
            let format = wgpu::TextureFormat::Rgba8Unorm;
            egui_wgpu::RenderState {
                adapter, available_adapters: vec![],
                renderer: Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(&device, format, None, 1, false))),
                device, queue, target_format: format,
            }
        } else { offscreen_gpu()? };
        ensure!(crate::water::supported(gpu.adapter.get_info().backend), "Water requires a supported graphics backend");
        println!("Signal at Dusk adapter: {:?}", gpu.adapter.get_info());
        std::fs::create_dir(&path).context("Choose an unused project directory for Signal at Dusk")?;
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/lake/scene.re5.json"), path.join(Project::MANIFEST))?;
        let mut scene = Project::open_existing(&path)?;
        let x = -1.8;
        let z = -52.;
        let ground = scene.terrain_local_height(x,z).context("Gate ground")?;
        let gate = scene.import(&sources.join("Signal Gate.glb"))?;
        let core = scene.import(&sources.join("Signal Core.glb"))?;
        let shale = scene.import(&sources.join("Shore Shale.glb"))?;
        let i = scene.place(gate)?;
        scene.actors[i].name = "The signal gate".into();
        scene.actors[i].position = Vec3::new(x,ground-0.17,z);
        let core = scene.place(core)?;
        scene.actors[core].name = "The rising signal".into();
        for (f,h,yaw) in [(0,1.4,6.),(72,1.65,25.),(124,3.35,99.),(160,4.86,155.),(239,4.86,203.)] {
            let a = &mut scene.actors[core];
            a.position = Vec3::new(x,ground+h,z+0.09);
            a.rotation.y = yaw;
            a.scale = 0.66;
            scene.sequence.key(core,f,crate::sequence::Pose::capture(a))?;
        }
        scene.actors[core].position = Vec3::new(x,ground+1.4,z+0.09);
        for (i,(x,z,k)) in [(-12.,-31.,1.5),(-15.7,-33.7,1.35),(-16.,-36.4,1.7),(-21.5,-42.3,1.8),(-10.4,-55.1,1.2),
            (-7.,-62.,1.9),(7.2,-53.,1.5),(13.8,-60.,1.65),(9.,-45.7,1.9),(15.5,-42.,1.15)]
            .into_iter().enumerate() {
            let y = scene.terrain_local_height(x,z).unwrap_or(0.);
            let rock = scene.place(shale)?;
            let a = &mut scene.actors[rock];
            a.name = format!("Shore shale {:02}",i+1);
            a.position = Vec3::new(x,y,z);
            a.scale = k;
            a.rotation.y = (i as f32)*58.;
        }
        let fill = scene.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
        if let Some(SceneActor::SkyLight(l)) = &mut scene.actors[fill].scene {
            l.intensity=0.67; l.color=[0.43,0.61,1.];
        }
        let amber = scene.place_scene_actor(SceneActorKind::PointLight,Vec3::new(x-5.,ground+5.8,z+4.8))?;
        scene.actors[amber].name="Amber key".into();
        if let Some(SceneActor::PointLight(l))= &mut scene.actors[amber].scene {
            l.intensity=7.2; l.range=20.; l.color=[1.,0.57,0.27];
        }
        let cyan = scene.place_scene_actor(SceneActorKind::PointLight,Vec3::new(x+1.0,ground+3.1,z+1.3))?;
        scene.actors[cyan].name="Signal spill".into();
        if let Some(SceneActor::PointLight(l))= &mut scene.actors[cyan].scene {
            l.intensity=3.4; l.range=12.; l.color=[0.17,0.84,1.];
        }
        let fog = scene.place_scene_actor(SceneActorKind::HeightFog,Vec3::ZERO)?;
        if let Some(SceneActor::HeightFog(f))= &mut scene.actors[fog].scene {
            f.density=0.004; f.falloff=0.16; f.color=[0.41,0.44,0.59];
        }
        for a in &mut scene.actors {
            match a.scene.as_mut() {
                Some(SceneActor::DirectionalLight(l)) => { a.rotation=Vec3::new(11.,161.,0.);
                    l.intensity=2.55; l.color=[1.,0.83,0.64]; }
                Some(SceneActor::VolumetricCloud(c)) => { c.coverage=0.49; c.opacity=0.72; c.wind_speed=5.; }
                Some(SceneActor::WaterLake(l)) => { a.position.y=1.65; l.clarity=1.8; l.width=52.; l.length=60.; }
                _=>{}
            }
        }
        let aim = scene.place_scene_actor(SceneActorKind::Empty,Vec3::new(x,ground+4.1,z))?;
        scene.actors[aim].name="Gate look target".into();
        let shots = [
            ("01 Arrival",0,71,[-24.,9.3,-15.5],[-18.,7.6,-20.5],36.),
            ("02 Signal Ignition",72,151,[-13.,5.5,-33.],[-5.5,5.25,-33.8],33.),
            ("03 Basin Reveal",152,239,[10.5,7.1,-29.],[17.8,12.8,-20.7],41.),
        ];
        for (name,first,last,origin,end,fov) in shots {
            let index = scene.place_scene_actor(SceneActorKind::CineCamera,Vec3::from_array(origin))?;
            let a=&mut scene.actors[index];
            a.name=name.into();
            if let Some(SceneActor::CineCamera(c))=&mut a.scene {
                c.lens=None; c.fov_deg=fov; c.focus_distance=23.;
                c.look_at=Some(crate::project::LookAtTracking {enabled:true,target:Some(aim),offset:Vec3::ZERO});
            }
            scene.sequence.key(index,first,crate::sequence::Pose::capture(a))?;
            a.position=Vec3::from_array(end);
            scene.sequence.key(index,last,crate::sequence::Pose::capture(a))?;
            a.position=Vec3::from_array(origin);
            scene.sequence.set_cut(first,index,&scene.actors)?;
        }
        scene.sequence.fps=24;
        scene.save()?;
        std::fs::write(path.join("project-settings.re5.json"),serde_json::to_vec_pretty(&serde_json::json!({
            "realtime":true,"temporal_aa":false,"occlusion":false,"screen_percent":100,"draw_distance":null,
            "fov":55.,"exposure":0.06,"filmic":true,"contrast":1.17,"saturation":1.13,"vignette":0.28,
            "film_grain":0.027,"bloom":0.38,"bloom_threshold":0.72
        }))?)?;
        let mut app=Editor::from_project(Viewport::new(&gpu),Project::open_existing(&path)?)?;
        ensure!(app.status.0 && app.display_grade().bloom > 0.0,"{}",app.status.1);
        let ctx=egui::Context::default();
        theme(&ctx);
        let mut render = |opts: Options| -> Result<()> {
            let file = opts.path.clone();
            app.start_movie(opts,&ctx)?;
            let deadline=std::time::Instant::now()+Duration::from_secs(780);
            while app.movie.job.is_some() && std::time::Instant::now()<deadline {
                let _=ctx.run(egui::RawInput::default(),|ctx|app.draw(ctx));
                std::thread::sleep(Duration::from_millis(75));
            }
            ensure!(app.movie.job.is_none() && app.status.0 && file.exists(),"{}",app.status.1);
            Ok(())
        };
        if std::env::var_os("RUST3D_SIGNAL_PREVIEW_ONLY").is_some() {
            for f in [30,110,190] {
                let mut opts=Options::for_format(&path,&format!("Preview {f}"),[1280,720],f,f,ExportFormat::PngSequence)?;
                opts.supersample=true;
                opts.shutter=Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 0., samples: 1, timing: ShutterTiming::Center };
                render(opts)?;
            }
            return Ok(());
        }
        for (label,ss) in [("AA Check Native",false),("AA Check Supersampled",true)] {
            let mut opts=Options::for_format(&path,label,[1920,1080],111,111,ExportFormat::PngSequence)?;
            opts.supersample=ss;
            opts.shutter=Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 0., samples: 1, timing: ShutterTiming::Center };
            render(opts)?;
        }
        let mut opts=Options::new(&path,"Signal at Dusk.mp4",[1920,1080],0,239)?;
        opts.supersample=true;
        opts.shutter=Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 0., samples: 1, timing: ShutterTiming::Center };
        assert_eq!(capture_size(opts.size,opts.supersample),[2400,1350]);
        render(opts)?;
        app.project.zip_saved(&path.join("Signal at Dusk Project.zip"))?;
        Ok(())
    }

    #[test]
    #[ignore = "set RUST3D_CINEMATIC_DIR for a DirectX 12 demo project and MP4"]
    fn write_ember_basin_cinematic_demo() -> Result<()> {
        let Some(path) = std::env::var_os("RUST3D_CINEMATIC_DIR").map(PathBuf::from) else { return Ok(()); };
        let gpu = offscreen_gpu()?;
        ensure!(crate::water::supported(gpu.adapter.get_info().backend), "Demo water needs DirectX 12 on Windows");
        println!("Ember Basin adapter: {:?}", gpu.adapter.get_info());
        std::fs::create_dir(&path).context("The sample project directory must not already exist")?;
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        std::fs::copy(repo.join("fixtures/lake/scene.re5.json"), path.join(Project::MANIFEST))?;
        let mut project = Project::open_existing(&path)?;
        let sculpture = project.import(&repo.join("fixtures/demo/Studio sculpture.obj"))?;
        let centerpiece = project.place(sculpture)?;
        project.actors[centerpiece].name = "Basalt monument".into();
        let ground = project.terrain_local_height(1.8, -48.).context("Monument ground")?;
        project.actors[centerpiece].position = Vec3::new(1.8, ground - 0.06, -48.);
        project.actors[centerpiece].material_tint = Some([0.36, 0.43, 0.55]);
        project.actors[centerpiece].scale = 2.45;
        project.actors[centerpiece].rotation.y = 25.;
        let far = project.place(sculpture)?;
        project.actors[far].name = "Distant marker".into();
        let far_ground = project.terrain_local_height(-8.2, -62.).context("Marker ground")?;
        project.actors[far].position = Vec3::new(-8.2, far_ground - 0.03, -62.);
        project.actors[far].material_tint = Some([0.48, 0.54, 0.58]);
        project.actors[far].scale = 1.2;
        project.actors[far].rotation.y = -40.;
        let fill = project.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
        if let Some(SceneActor::SkyLight(light)) = &mut project.actors[fill].scene {
            light.intensity = 0.43;
            light.color = [0.58, 0.73, 1.];
        }
        let rim = project.place_scene_actor(SceneActorKind::PointLight, Vec3::new(0.8, ground + 3.0, -50.8))?;
        project.actors[rim].name = "Amber rim".into();
        if let Some(SceneActor::PointLight(light)) = &mut project.actors[rim].scene {
            light.intensity = 3.8;
            light.range = 11.;
            light.color = [1., 0.51, 0.23];
        }
        let fog = project.place_scene_actor(SceneActorKind::HeightFog, Vec3::ZERO)?;
        if let Some(SceneActor::HeightFog(fog)) = &mut project.actors[fog].scene {
            fog.density = 0.006;
            fog.color = [0.76, 0.61, 0.48];
            fog.falloff = 0.20;
        }
        for actor in &mut project.actors {
            match actor.scene.as_mut() {
                Some(SceneActor::DirectionalLight(light)) => {
                    actor.rotation = Vec3::new(10., 171., 0.);
                    light.intensity = 2.65;
                    light.color = [1.0, 0.88, 0.72];
                }
                Some(SceneActor::WaterLake(lake)) => {
                    actor.position.y = 1.6;
                    lake.clarity = 2.0;
                }
                Some(SceneActor::VolumetricCloud(cloud)) => {
                    cloud.coverage = 0.63;
                    cloud.wind_speed = 5.;
                }
                _ => {}
            }
        }
        let aim = project.place_scene_actor(SceneActorKind::Empty, Vec3::new(1.8, ground + 2.1, -49.5))?;
        project.actors[aim].name = "Camera gaze".into();
        let cam = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(-17., 7.0, -28.))?;
        project.actors[cam].name = "Slow reveal".into();
        let end = 95;
        project.sequence.fps = 24;
        if let Some(SceneActor::CineCamera(camera)) = &mut project.actors[cam].scene {
            camera.fov_deg = 42.;
            camera.lens = None;
            camera.focus_distance = 24.;
            camera.look_at = Some(crate::project::LookAtTracking {
                enabled: true, target: Some(aim), offset: Vec3::ZERO,
            });
        }
        project.sequence.set_cut(0, cam, &project.actors)?;
        project.sequence.key(cam, 0, crate::sequence::Pose::capture(&project.actors[cam]))?;
        project.actors[cam].position = Vec3::new(-9.4, 6.15, -36.);
        project.sequence.key(cam, end, crate::sequence::Pose::capture(&project.actors[cam]))?;
        project.actors[cam].position = Vec3::new(-17., 7.0, -28.);
        project.save()?;
        std::fs::write(path.join("project-settings.re5.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "realtime":true, "temporal_aa":false, "occlusion":false, "screen_percent":100,
            "draw_distance":null, "fov":57., "exposure":0.12, "filmic":true,
            "contrast":1.19, "saturation":1.08, "vignette":0.37, "film_grain":0.075,
            "bloom":0.24, "bloom_threshold":0.82
        }))?)?;
        std::fs::write(path.join("READ ME.txt"), "EMBER BASIN / RUST3D\n\nOpen scene.re5.json with Rust3D on Windows using DirectX 12 for water. Open Sequencer and enable Camera Cuts lock, then play frames 0 through 95 at 24 fps. Project Settings > Rendering > Default Postprocessing contains the saved grade.\n")?;
        let reopened = Project::open_existing(&path)?;
        assert_eq!(reopened.sequence.cut_at(0), Some(cam));
        let mut app = Editor::from_project(Viewport::new(&gpu), reopened)?;
        ensure!(app.status.0 && app.display_grade().bloom > 0.0, "Saved grade failed to reload: {}", app.status.1);
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut opts = Options::new(&path, "Ember Basin.mp4", [1280, 720], 0, end)?;
        opts.shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 180., samples: 2, timing: ShutterTiming::Center };
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(240);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(36));
        }
        ensure!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        ensure!(std::fs::metadata(opts.path)?.len() > 10_000, "Cinematic export is empty");
        app.project.zip_saved(&path.join("Ember Basin Project.zip"))?;
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required; RUST3D_RETARGET_PROOF_DIR optionally writes a standalone local demo"]
    fn retargeted_hip_motion_reaches_decoded_mp4_after_reopen() -> Result<()> {
        use crate::rig::{Playback, Section};
        let gpu = offscreen_gpu()?;
        let temp = tempfile::tempdir()?;
        let requested = std::env::var_os("RUST3D_RETARGET_PROOF_DIR").map(PathBuf::from);
        let folder = if let Some(path) = &requested {
            std::fs::create_dir(path).context("Proof directory must not already exist")?;
            path.as_path()
        } else {
            temp.path()
        };
        let fixtures = folder.join("Fixtures");
        std::fs::create_dir(&fixtures)?;
        let (source, target) = crate::rig::test_retarget_pair_with_motion(&fixtures)?;
        let mut project = Project::open(folder)?;
        let source = project.import(&source)?;
        let target = project.import(&target)?;
        let actor = project.place(target)?;
        let stationary = project.install_retargeted_clip(target, source, 0, false)?;
        let hips = project.install_retargeted_clip(target, source, 0, true)?;
        let cut = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0.45, 1., 5.))?;
        project.sequence.set_cut(0, cut, &project.actors)?;
        let dims = [320_u32, 180_u32];
        let (first, last) = if requested.is_some() { (0, 47) } else { (22, 25) };
        let ctx = egui::Context::default();
        theme(&ctx);
        let progress = |app: &mut Editor, opts: Options| -> Result<()> {
            app.start_movie(opts, &ctx)?;
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            while app.movie.job.is_some() && std::time::Instant::now() < deadline {
                let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
                std::thread::sleep(Duration::from_millis(25));
            }
            ensure!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
            Ok(())
        };
        let mut images = Vec::new();
        for (clip, name) in [(stationary, "in-place.mp4"), (hips, "hip-motion.mp4")] {
            project.actors[actor].animation_sections = vec![Section {
                playback: Playback { repeat: false, ..Playback::new(clip) },
                end: 48,
            }];
            project.save()?;
            let reopened = Project::open(folder)?;
            assert_eq!(reopened.actors[actor].animation_sections[0].playback.clip, clip);
            let mut app = Editor::from_project(Viewport::new(&gpu), reopened)?;
            let mut opts = Options::new(folder, name, dims, first, last)?;
            opts.shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 180., samples: 2, timing: ShutterTiming::Center };
            progress(&mut app, opts.clone())?;
            let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
            let decoded = Command::new(ffmpeg).args(["-v", "error", "-i"]).arg(&opts.path)
                .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output()?;
            ensure!(decoded.status.success(), "FFmpeg could not decode the exported shot");
            let stride = (dims[0] * dims[1] * 3) as usize;
            assert_eq!(decoded.stdout.len(), stride * (last - first + 1) as usize);
            let frame = 24 - first;
            images.push(decoded.stdout[frame as usize * stride..(frame as usize + 1) * stride].to_vec());
        }
        // Compare the same frame, camera, target asset, and rotation animation.
        // The subject's bright silhouette must travel only in the opt-in export.
        let center = |pixels: &[u8]| -> Result<f32> {
            let (sum, count) = pixels.chunks_exact(3).enumerate()
                .filter(|(_, rgb)| rgb.iter().copied().max().unwrap_or(0) >= 90)
                .fold((0_u64, 0_u64), |(sum, count), (i, _)| {
                    (sum + (i % dims[0] as usize) as u64, count + 1)
                });
            ensure!(count > 30, "Retarget proof did not contain the visible subject");
            Ok(sum as f32 / count as f32)
        };
        let in_place = center(&images[0])?;
        let moving = center(&images[1])?;
        assert!(moving - in_place > 10., "expected rightward travel: {in_place:.1} -> {moving:.1}");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn facial_expression_keys_round_trip_and_render_without_body_animation() -> Result<()> {
        use crate::mouth::{Face, Shape};
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let source = dir.path().join("face.vrm");
        crate::mouth::test_avatar(&source)?;
        let asset = project.import(&source)?;
        let actor = project.place(asset)?;
        let mut draft = Editor::from_project(Viewport::new(&gpu), project)?;
        assert!(!draft.edit_face_key(actor, Face::Blink, 1, Some(1.)));
        assert!(!draft.edit_face_key(actor, Face::Happy, 1, Some(f32::NAN)));
        assert!(draft.edit_face_key(actor, Face::Happy, 0, Some(0.)));
        assert!(draft.edit_face_key(actor, Face::Happy, 2, Some(1.)));
        assert!(draft.edit_face_key(actor, Face::Happy, 4, Some(0.)));
        assert!(draft.edit_face_key(actor, Face::Happy, 4, None));
        assert!(draft.edit_face_key(actor, Face::Happy, 4, Some(0.)));
        assert!(draft.save());
        let saved = Project::open(&draft.project.root)?;
        assert_eq!(saved.actors[actor].face_keys, draft.project.actors[actor].face_keys);
        let rig = saved.assets[asset].mesh.rig.as_ref().unwrap();
        let item = &saved.actors[actor];
        assert!(item.playback.is_none() && item.mouth_keys.is_empty());
        assert!(rig.supports_mouth(Shape::A));
        assert_eq!(item.rig_sample(rig, 1., 24).face[Face::Happy.slot()], 0.5);
        let neutral = rig.skin_sample(item.rig_sample(rig, 0., 24)).unwrap();
        let half_weight = rig.skin_sample(item.rig_sample(rig, 1., 24)).unwrap();
        let full_weight = rig.skin_sample(item.rig_sample(rig, 2., 24)).unwrap();
        let distances: Vec<_> = [half_weight, full_weight].iter().map(|pose| {
            neutral.iter().zip(pose).map(|(a, b)| {
                Vec3::from_array(a.position).distance(Vec3::from_array(b.position))
            }).fold(0_f32, f32::max)
        }).collect();
        assert!(distances[0] > 0.01 && (distances[1] - distances[0] * 2.).abs() < 1e-4);

        let mut app = Editor::from_project(Viewport::new(&gpu), saved)?;
        app.camera = OrbitCamera { target: Vec3::new(0., 0.8, 0.), distance: 3., yaw: 0., pitch: 0., roll: 0., };
        app.transport.seek(1);
        app.refresh_rig_poses(Some(actor));
        assert_eq!(app.posed_meshes[&actor].sample.face[Face::Happy.slot()], 0.5);
        app.transport.seek(0);
        let opts = Options::new(dir.path(), "face.mp4", [320, 180], 0, 4)?;
        let ctx = egui::Context::default();
        theme(&ctx);
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg)
            .args(["-v", "error", "-i"]).arg(&opts.path)
            .args(["-map", "0:v:0", "-f", "framemd5", "-"]).output()?;
        assert!(decoded.status.success());
        let text = String::from_utf8(decoded.stdout)?;
        let frames: Vec<_> = text.lines().filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.rsplit(',').next().map(str::trim)).collect();
        assert_eq!(frames.len(), 5);
        assert_ne!(frames[0], frames[2], "the expression must visibly change the movie");
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn imported_dialogue_mouth_cues_render_to_mp4_without_a_body_clip() -> Result<()> {
        use crate::mouth::Shape;
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let source = dir.path().join("vowel.vrm");
        crate::mouth::test_avatar(&source)?;
        let asset = project.import(&source)?;
        let actor = project.place(asset)?;
        let wav = dir.path().join("speech.wav");
        std::fs::write(&wav, crate::audio::fixture_wave())?;
        project.sequence.dialogue = Some(crate::audio::Dialogue::import(&project.root, &wav, 2)?);
        let cue_file = dir.path().join("cues.json");
        std::fs::write(&cue_file, r#"{"cues":[{"start":0.04,"end":0.08,"shape":"A"}]}"#)?;
        let mut draft = Editor::from_project(Viewport::new(&gpu), project)?;
        assert_eq!(draft.import_mouth_cues(actor, &cue_file)?, 3);
        let expected = crate::mouth::Keys::from([(2, Shape::Rest), (3, Shape::A), (4, Shape::Rest)]);
        assert_eq!(draft.project.actors[actor].mouth_keys, expected);
        assert!(draft.import_mouth_cues(actor, &cue_file).is_err());
        assert!(draft.save());
        let saved = Project::open(&draft.project.root)?;
        assert_eq!(saved.actors[actor].mouth_keys, expected);
        let mut app = Editor::from_project(Viewport::new(&gpu), saved)?;
        app.camera = OrbitCamera {
            target: Vec3::new(0., 0.8, 0.),
            distance: 3.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        app.transport.seek(0);
        app.refresh_rig_poses(Some(actor));
        let first = app.posed_meshes[&actor].sample;
        app.transport.seek(3);
        app.refresh_rig_poses(Some(actor));
        assert_ne!(app.posed_meshes[&actor].sample, first);
        app.transport.seek(4);
        app.refresh_rig_poses(Some(actor));
        assert_eq!(app.posed_meshes[&actor].sample, first);
        let opts = Options::new(dir.path(), "mouth.mp4", [320, 180], 0, 5)?;
        let ctx = egui::Context::default();
        theme(&ctx);
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&opts.path)
            .args(["-map", "0:v:0", "-f", "framemd5", "-"])
            .output()?;
        assert!(decoded.status.success());
        let text = String::from_utf8(decoded.stdout)?;
        let frames: Vec<_> = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.rsplit(',').next().map(str::trim))
            .collect();
        assert_eq!(frames.len(), 6);
        assert_ne!(
            frames[0], frames[3],
            "the sampled vowel must visibly change the middle frame"
        );
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn planted_foot_survives_reopen_preview_and_native_export() -> Result<()> {
        use crate::pose_ik::{Foot, FootKey};
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let file = dir.path().join("leg.vrm");
        crate::rig::test_foot_avatar(&file)?;
        let asset = project.import(&file)?;
        let actor = project.place(asset)?;
        let start = crate::sequence::Pose::capture(&project.actors[actor]);
        let end = crate::sequence::Pose {
            position: Vec3::X * 0.45, rotation: Vec3::Y * 38., ..start
        };
        project.sequence.tracks.insert(actor, [(0, start), (5, end)].into());
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let anchor = Vec3::new(0.2, 1.14, 0.1);
        assert!(!app.edit_foot_plant(actor, Foot::Right, 0, Some(FootKey::Plant(anchor))));
        let tilt = glam::Quat::from_rotation_x(0.27) * glam::Quat::from_rotation_z(0.16);
        assert!(app.edit_foot_plant(actor, Foot::Left, 0,
            Some(FootKey::Oriented { position: anchor, rotation: tilt })));
        assert!(app.edit_foot_plant(actor, Foot::Left, 5, Some(FootKey::Release)));
        let ctx = egui::Context::default();
        theme(&ctx);
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert!(!app.project.actors[actor].foot_keys[&Foot::Left].contains_key(&5));
        app.run_command(&ctx, super::super::commands::Action::Redo);
        assert_eq!(app.project.actors[actor].foot_keys[&Foot::Left][&5], FootKey::Release);
        assert!(app.save());
        let project = Project::open(&app.project.root)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        app.camera = OrbitCamera { target: Vec3::Y * 0.8, distance: 3., yaw: 0., pitch: 0., roll: 0., };
        let movie = MovieScene {
            actors: app.project.actors.clone(),
            meshes: vec![],
            rigs: vec![],
            sequence: app.project.sequence.clone(),
            blueprint: app.project.blueprint.clone(),
            widget_blueprint: Default::default(),
            camera: app.camera,
            view: app.free_view_config(),
            exposure_ev: 0.,
            display_grade: Default::default(),
            outdoor: false,
            unlit: false,
            cinematic_shadows: false,
            ambient_occlusion: false,
            baked_shadow: None, room_lighting: None, environment: None,
            dents: Default::default(), physics: Default::default(),
            physics_ground: None,
            dialogue: None, captions: None,
        };
        let fps = app.project.sequence.fps;
        for frame in [0, 2, 4, 5] {
            app.transport.seek(frame);
            app.refresh_rig_poses(Some(actor));
            let sample = app.posed_meshes[&actor].sample;
            let item = &app.project.actors[actor];
            let world = app.actor_visual_transform(actor, item);
            let rig = app.project.assets[asset].mesh.rig.as_ref().unwrap().clone();
            let adjustments = movie.blueprint.evaluate_subframe(frame as f32, fps);
            let movie_world = movie.transform(actor, frame as f32, adjustments.get(&actor));
            assert_eq!(world, movie_world);
            assert_eq!(sample, movie.rig_pose_at(actor, &rig, frame as f32, movie_world));
            if frame > 0 {
                app.transport.seek(frame - 1);
                app.transport.play();
                // One frame plus a tiny epsilon to avoid rounding down at 24 fps.
                app.transport.tick(1.001 / fps as f32, fps);
                assert_eq!(app.transport.frame(), frame);
                app.refresh_rig_poses(Some(actor));
                assert_eq!(app.posed_meshes[&actor].sample, sample);
                app.transport.pause();
            }
            if frame == 5 {
                assert_eq!(sample.foot_targets, [None; 2]);
            } else {
                let ankle = world * rig.foot_transform(sample, Foot::Left).unwrap();
                assert!(ankle.w_axis.truncate().distance(anchor) < 1e-4);
                let turn = crate::rig::similarity_rotation(ankle).unwrap();
                assert!(turn.dot(tilt).abs() > 0.9999, "frame {frame} changed the planted world angle");
            }
        }
        let opts = Options::new(dir.path(), "plant.mp4", [320, 180], 0, 5)?;
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(240);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let result = Command::new(ffmpeg).args(["-v", "error", "-i"]).arg(&opts.path)
            .args(["-map", "0:v:0", "-f", "framemd5", "-"]).output()?;
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout)?.lines().filter(|l| !l.starts_with('#')).count(), 6);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter and FFmpeg required"]
    fn hand_keys_survive_reopen_and_reach_preview_and_movie() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let source = dir.path().join("hand.vrm");
        crate::rig::test_hand_avatar(&source)?;
        let asset = project.import(&source)?;
        let actor = project.place(asset)?;
        let start = Vec3::new(0., 1.5, 0.);
        let end = Vec3::new(0.8, 1.05, 0.);
        project.actors[actor].left_hand_keys = [(0, start), (5, end)].into();
        project.save()?;
        let saved = Project::open(&project.root)?;
        assert_eq!(
            saved.actors[actor].left_hand_keys,
            project.actors[actor].left_hand_keys
        );
        let mut app = Editor::from_project(Viewport::new(&gpu), saved)?;
        app.camera = OrbitCamera {
            target: Vec3::Y * 0.8,
            distance: 3.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        for (frame, target) in [(0, start), (5, end)] {
            app.transport.seek(frame);
            app.refresh_rig_poses(Some(actor));
            assert_eq!(app.posed_meshes[&actor].sample.left_hand, Some(target));
        }
        let ctx = egui::Context::default();
        theme(&ctx);
        let opts = Options::new(dir.path(), "hand.mp4", [320, 180], 0, 5)?;
        app.start_movie(opts.clone(), &ctx)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            let _ = ctx.run(egui::RawInput::default(), |ctx| app.draw(ctx));
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(app.movie.job.is_none() && app.status.0, "{}", app.status.1);
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let decoded = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&opts.path)
            .args(["-map", "0:v:0", "-f", "framemd5", "-"])
            .output()?;
        assert!(decoded.status.success());
        let text = String::from_utf8(decoded.stdout)?;
        let frames: Vec<_> = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.rsplit(',').next().map(str::trim))
            .collect();
        assert_eq!(frames.len(), 6);
        assert_ne!(
            frames[0], frames[5],
            "only hand IK changes the fixed-camera shot"
        );
        Ok(())
    }

    #[test]
    fn export_options_validate_range_output_type_and_dimensions() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        let opts = Options::new(root, "shot.MP4", [1920, 1080], 0, 2)?;
        assert_eq!(opts.path, root.join("shot.MP4"));
        assert_eq!(opts.total(), 3);
        assert!(Options::new(root, "shot.png", [1920, 1080], 0, 2).is_err());
        assert!(Options::new(root, "shot.mp4", [1920, 1080], 3, 2).is_err());
        assert!(Options::new(root, "shot.mp4", [1920, 1080], 0, MAX_LAST_FRAME + 1).is_err());
        assert!(Options::new(root, "shot.mp4", [1921, 1080], 0, 2).is_err());
        std::fs::write(&opts.path, "existing video")?;
        assert!(storage::validate(&opts.path).is_err());
        let progress = Progress::default();
        progress.cancel.store(true, Relaxed);
        assert!(check_cancel(&progress).is_err());
        assert_eq!(std::fs::read_to_string(&opts.path)?, "existing video");
        Ok(())
    }

    #[test]
    fn render_preflight_matches_opening_cut_and_blocks_bad_output() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut project = Project::open(tmp.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(8, camera, &project.actors)?;
        let mut opts = Options::new(tmp.path(), "check.mp4", [1920, 1080], 7, 9)?;

        let check = opts.preflight(&project.sequence)?;
        assert_eq!(check.first_camera, None);
        assert_eq!(check.frames, 3);
        assert!((check.duration_s - 3.0 / f64::from(project.sequence.fps)).abs() < 1e-8);
        assert!(!check.omits_dialogue);

        opts.first = 8;
        assert_eq!(opts.preflight(&project.sequence)?.first_camera, Some(camera));
        opts.shot_edit = true;
        assert!(opts.preflight(&project.sequence).err().unwrap().to_string()
            .contains("Add a shot"));
        opts.shot_edit = false;
        opts.last = project.sequence.last_frame() + 1;
        assert!(opts.preflight(&project.sequence).err().unwrap().to_string()
            .contains("past the sequence end"));

        opts.last = 9;
        let shutter = opts.shutter;
        opts.shutter.samples = 3;
        assert!(opts.preflight(&project.sequence).unwrap_err().to_string().contains("sample count"));
        opts.shutter = shutter;
        std::fs::write(&opts.path, "existing output")?;
        assert!(opts.preflight(&project.sequence).err().unwrap().to_string()
            .contains("already exists"));
        assert_eq!(std::fs::read_to_string(&opts.path)?, "existing output");
        opts.path = tmp.path().join("missing").join("output.mp4");
        assert!(opts.preflight(&project.sequence).err().unwrap().to_string()
            .contains("folder does not exist"));
        Ok(())
    }

    #[test]
    fn exr_render_check_rejects_all_passes_off_before_starting() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut opts = Options::for_format(root.path(), "frames", [64, 64], 0, 0, ExportFormat::ExrSequence)?;
        opts.aov = AovPasses {
            beauty: false, depth: false, normals: false, object_id: false,
            motion_vectors: false, half_float: true, ..Default::default()
        };
        let seq = Sequence::default();
        assert!(opts.preflight(&seq).err().unwrap().to_string().contains("Enable at least one AOV channel"));
        assert!(!opts.path.exists());
        opts.aov.depth = true;
        assert!(opts.preflight(&seq).is_ok());
        Ok(())
    }

    #[test]
    fn shutter_timing_moves_exposure_without_crossing_trim_or_cut() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut project = Project::open(tmp.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(8, camera, &project.actors)?;
        let seq = &project.sequence;
        for (timing, expected) in [
            (ShutterTiming::Open, [5.125, 5.375]),
            (ShutterTiming::Center, [4.875, 5.125]),
            (ShutterTiming::Close, [4.625, 4.875]),
        ] {
            let shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 180., samples: 2, timing };
            let (times, n) = shutter.times(seq, 5);
            assert_eq!(n, 2);
            assert_eq!(&times[..n], &expected);
            for (frame, first, last) in [(0, 0, 7), (7, 3, 7), (8, 3, 12), (12, 3, 12), (9, 9, 9)] {
                let (times, n) = shutter.times_in(seq, frame, first, last);
                let cut = seq.cut_at(frame);
                assert!(times[..n].iter().all(|t|
                    *t >= first as f32 && *t <= last as f32 &&
                    seq.cut_at(t.floor() as u32) == cut));
            }
        }
        let closing = Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 360., samples: 8, timing: ShutterTiming::Close };
        assert_eq!(closing.times(seq, 8), ([8.; 16], 1));
        let opening = Shutter { timing: ShutterTiming::Open, ..closing };
        assert_eq!(opening.times_in(seq, 7, 3, 7), ([7.; 16], 1));
        Ok(())
    }

    #[test]
    fn shutter_never_samples_the_adjacent_shot() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut project = Project::open(tmp.path())?;
        let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(3, camera, &project.actors)?;
        project.sequence.set_cut(4, camera, &project.actors)?;
        let shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: false,
            angle: 360.,
            samples: 8,
            timing: ShutterTiming::Center,
        };
        for (frame, lo, hi) in [
            (2, 1.5, 2.5),
            (3, 3., 3.5),
            (4, 4., 4.5),
            (DEFAULT_LAST_FRAME, 238.5, 239.),
        ] {
            let (times, n) = shutter.times(&project.sequence, frame);
            assert_eq!(n, 8);
            assert!(times[..n].iter().all(|t| *t > lo && *t < hi), "{times:?}");
            assert!(times[..n].iter().all(
                |t| project.sequence.cut_at(t.floor() as u32) == project.sequence.cut_at(frame)
            ));
        }
        assert_eq!(
            Shutter { mode: MotionBlurMode::Sampled, override_camera: false,
                angle: 0.,
                samples: 8,
                timing: ShutterTiming::Center,
            }
            .times(&project.sequence, 4)
            .1,
            1
        );
        assert_eq!(Shutter::default().times(&project.sequence, 4).1, 1);

        let actor = &mut project.actors[camera];
        actor.position.x = 2.;
        project
            .sequence
            .key(camera, 3, crate::sequence::Pose::capture(actor))?;
        actor.position.x = 6.;
        project
            .sequence
            .key(camera, 4, crate::sequence::Pose::capture(actor))?;
        project
            .sequence
            .sample_subframe(camera, 3.25)
            .unwrap()
            .apply(actor);
        assert_eq!(actor.position.x, 3.);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter, FFmpeg and ffprobe required; RE5_TEST_EXPORT_MP4 optionally saves the resulting clip"]
    fn sequencer_export_writes_camera_cut_mp4() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let folder = tempfile::tempdir()?;
        let mut project = Project::create_with_starter(folder.path(), "Movie", Starter::Outdoor)?;
        let wide =
            project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 22., 35.))?;
        let close =
            project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 22., 35.))?;
        project.actors[wide].rotation.x = -28.;
        project.actors[close].rotation.x = 50.;
        let aim = project.place_scene_actor(SceneActorKind::Empty, Vec3::new(0., 1., -10.))?;
        project
            .sequence
            .key(aim, 0, crate::sequence::Pose::capture(&project.actors[aim]))?;
        project.actors[aim].position.x = 10.;
        project
            .sequence
            .key(aim, 2, crate::sequence::Pose::capture(&project.actors[aim]))?;
        if let Some(SceneActor::CineCamera(settings)) = &mut project.actors[wide].scene {
            settings.look_at = Some(crate::project::LookAtTracking {
                enabled: true,
                target: Some(aim),
                offset: Vec3::Y,
            });
        }
        project.sequence.set_cut(0, wide, &project.actors)?;
        project.sequence.set_cut(3, close, &project.actors)?;
        let dialogue = folder.path().join("voice.wav");
        std::fs::write(&dialogue, crate::audio::fixture_wave())?;
        project.sequence.dialogue =
            Some(crate::audio::Dialogue::import(&project.root, &dialogue, 2)?);
        let graph = &mut project.blueprint;
        graph.wave(wide, project.actors.len())?;
        graph.nodes.values_mut().for_each(|node| {
            if matches!(node.kind, crate::blueprint::NodeKind::Number { .. }) {
                node.kind = crate::blueprint::NodeKind::Number { value: 24. };
            }
        });
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.toggle_sequencer();
        let aim_direction = |app: &Editor| {
            let (camera, _) = app.scene_camera_at(wide).unwrap();
            let (eye, ray) = camera.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
            let point = app
                .actor_visual_transform(aim, &app.project.actors[aim])
                .transform_point3(Vec3::Y);
            assert!(ray.abs_diff_eq((point - eye).normalize(), 1e-5));
            ray
        };
        app.transport.seek(0);
        let first = aim_direction(&app);
        app.transport.seek(2);
        assert!(!first.abs_diff_eq(aim_direction(&app), 0.01));
        app.transport.seek(9);
        let output = std::env::var_os("RE5_TEST_EXPORT_MP4")
            .map(PathBuf::from)
            .unwrap_or_else(|| folder.path().join("test.mp4"));
        app.movie.destination = output.to_string_lossy().into_owned();
        app.movie.last = 5;
        app.movie.size = 0;
        app.movie.shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: false,
            angle: 180.,
            samples: 4,
            timing: ShutterTiming::Open,
        };
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1360., 850.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
        };
        let click = |app: &mut Editor, widget| {
            draw(app, vec![]);
            draw(app, vec![]);
            let rect = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(widget)))
                .unwrap();
            let pos = rect.center();
            for pressed in [true, false] {
                draw(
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
            }
        };
        click(&mut app, "test-export-mp4");
        assert!(
            app.movie.open,
            "Sequencer export button must open the dialog"
        );
        click(&mut app, "test-export-cinematic-shadows");
        assert!(app.movie.cinematic_shadows);
        click(&mut app, "test-export-supersample");
        assert!(app.movie.supersample);
        app.movie.preset_name = "Review".into();
        click(&mut app, "test-movie-save-preset");
        assert!(app.movie.preset_notice.as_ref().is_some_and(|n| n.0));
        // Discard cached settings and verify the saved preset is restored by the picker.
        app.movie.open = false;
        app.movie.presets = RenderPresets::default();
        app.movie.size = 1;
        app.movie.supersample = false;
        app.movie.cinematic_shadows = false;
        app.movie.shutter = Shutter::default();
        click(&mut app, "test-export-mp4");
        click(&mut app, "test-movie-load-preset");
        click(&mut app, "test-movie-load-preset-option");
        assert_eq!(app.movie.size, 0);
        assert!(app.movie.supersample);
        assert!(app.movie.cinematic_shadows);
        assert_eq!(app.movie.shutter.samples, 4);
        assert_eq!((app.movie.first, app.movie.last), (0, 5));
        assert_eq!(Path::new(&app.movie.destination), output);
        click(&mut app, "test-export-start");
        assert!(
            app.movie.job.is_some(),
            "Start Export must spawn worker: {:?}",
            app.movie.error
        );
        assert!(
            !app.follow_camera_cuts,
            "export is independent of editor lock"
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        while app.movie.job.is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(40));
            draw(&mut app, vec![]);
        }
        assert!(app.movie.job.is_none(), "MP4 export timed out");
        assert!(app.status.0, "{}", app.status.1);
        assert_eq!(
            app.transport.frame(),
            9,
            "export must not move the user's playhead"
        );
        let media_info = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-count_frames",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name,width,height,r_frame_rate,nb_read_frames",
                "-of",
                "json",
            ])
            .arg(&output)
            .output()?;
        assert!(
            media_info.status.success(),
            "{}",
            String::from_utf8_lossy(&media_info.stderr)
        );
        let info: serde_json::Value = serde_json::from_slice(&media_info.stdout)?;
        let stream = &info["streams"][0];
        assert_eq!(stream["codec_name"], "h264");
        assert_eq!(stream["width"], 1280);
        assert_eq!(stream["height"], 720);
        assert_eq!(stream["r_frame_rate"], "24/1");
        assert_eq!(stream["nb_read_frames"], "6");
        let probe_audio = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=codec_name,sample_rate,duration",
                "-of",
                "json",
            ])
            .arg(&output)
            .output()?;
        assert!(probe_audio.status.success());
        let info: serde_json::Value = serde_json::from_slice(&probe_audio.stdout)?;
        assert_eq!(info["streams"][0]["codec_name"], "aac");
        assert_eq!(info["streams"][0]["sample_rate"], "48000");
        let duration: f32 = info["streams"][0]["duration"]
            .as_str()
            .context("No audio duration")?
            .parse()?;
        assert!((duration - 0.25).abs() < 0.025, "{duration}");
        let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
        let pcm = Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&output)
            .args(["-map", "0:a:0", "-f", "s16le", "-"])
            .output()?;
        assert!(pcm.status.success());
        let samples: Vec<_> = pcm
            .stdout
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs())
            .collect();
        assert!(samples.len() >= 11000);
        assert!(
            samples[..2400].iter().copied().max().unwrap() < 50,
            "early dialogue"
        );
        assert!(
            samples[4800..6000].iter().copied().max().unwrap() > 6000,
            "missing dialogue"
        );
        assert!(
            samples[10000..11000].iter().copied().max().unwrap() < 50,
            "dialogue tail too long"
        );
        let decoded = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&output)
            .args(["-map", "0:v:0", "-f", "framemd5", "-"])
            .output()?;
        assert!(
            decoded.status.success(),
            "{}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let hashes = String::from_utf8(decoded.stdout)?;
        let hashes: Vec<_> = hashes
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.rsplit(',').next().map(str::trim))
            .collect();
        assert_eq!(hashes.len(), 6);
        assert_ne!(
            hashes[0], hashes[2],
            "Tracked, Blueprint-driven camera should move within the first shot"
        );
        assert_ne!(hashes[2], hashes[3], "cut should change the rendered image");
        Ok(())
    }

    #[test]
    fn mrq_queue_and_16_sample_shutter_round_trip() -> Result<()> {
        assert!(EXPORT_SAMPLE_COUNTS.contains(&16));
        let shutter = Shutter { mode: MotionBlurMode::Sampled, override_camera: false, angle: 180., samples: 16, timing: ShutterTiming::Center };
        let mut seq = Sequence::default();
        let (times, n) = shutter.times_in(&seq, 5, 0, 10);
        assert_eq!(n, 16);
        assert!((times[0] - 4.765625).abs() < 1e-4);
        assert!((times[15] - 5.234375).abs() < 1e-4);

        let item = MrqQueueItem {
            label: "EXR Hero Pass".into(),
            output: "hero_exr".into(),
            format: ExportFormat::ExrSequence,
            size: [1920, 1080],
            first: 0,
            last: 12,
            shutter,
            aov: AovPasses { object_id: true, ..Default::default() },
            ambient_occlusion: true,
            ..Default::default()
        };
        let queue = MrqQueueFile { version: 1, jobs: vec![item] };
        let json = serde_json::to_string_pretty(&queue)?;
        let decoded: MrqQueueFile = serde_json::from_str(&json)?;
        assert_eq!(decoded, queue);
        seq.fps = 24;
        let folder = tempfile::tempdir()?;
        let opts = Options::from_mrq_item(folder.path(), &decoded.jobs[0])?;
        assert_eq!(opts.format, ExportFormat::ExrSequence);
        assert!(opts.ambient_occlusion);
        assert!(opts.aov.depth && opts.aov.normals && opts.aov.object_id && opts.aov.motion_vectors);
        Ok(())
    }

    #[test]
    #[ignore = "requires adapter for EXR AOV export"]
    fn exr_multipass_export_writes_beauty_depth_normals_id_and_motion() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let folder = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(folder.path())?)?;
        app.execute_add_item(crate::editor::add_menu::AddItem::Cube, Some(Vec3::new(0., 1., 0.)));
        let mut opts = Options::for_format(folder.path(), "aov_out", [64, 64], 0, 1, ExportFormat::ExrSequence)?;
        opts.aov = AovPasses { beauty: true, depth: true, normals: true, object_id: true, motion_vectors: true, half_float: true, ..Default::default() };
        let scene = app.movie_snapshot(&opts)?;
        let out_dir = export_movie(&scene, &gpu, &opts, &Progress::default())?;
        let exr0 = out_dir.join("frame_0000.exr");
        let exr1 = out_dir.join("frame_0001.exr");
        assert!(exr0.is_file() && exr1.is_file());
        let bytes = std::fs::read(&exr0)?;
        assert_eq!(&bytes[..4], &[0x76, 0x2f, 0x31, 0x01], "OpenEXR magic header expected");
        assert!(bytes.windows(8).any(|w| w == b"Motion.X"));
        assert!(bytes.windows(10).any(|w| w == b"ObjectID.R"));
        assert!(bytes.windows(8).any(|w| w == b"timeCode"));
        Ok(())
    }
}
