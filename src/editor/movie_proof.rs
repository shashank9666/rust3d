//! An on-demand preview from the movie renderer, not the interactive viewport.
use super::*;

pub(super) struct Job {
    progress: Arc<Progress>,
    finished: mpsc::Receiver<Result<(Caption, egui::ColorImage)>>,
}

impl Job {
    pub(super) fn cancel(&self) {
        self.progress.cancel.store(true, Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Caption {
    label: String,
    frame: u32,
    size: [u32; 2],
}

pub(super) struct Image {
    texture: egui::TextureHandle,
    caption: Caption,
}

impl Image {
    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let [w, h] = self.caption.size;
        let label = format!(
            "{} · frame {} · {w}×{h}. Snapshot; refresh after edits.",
            self.caption.label, self.caption.frame
        );
        ui.add(egui::Label::new(egui::RichText::new(&label).weak()).truncate())
            .on_hover_text(label);
        let native = self.texture.size_vec2();
        let scale = (ui.available_width() / native.x)
            .min(220. / native.y)
            .min(1.);
        ui.image((self.texture.id(), native * scale));
    }
}

impl Editor {
    pub(super) fn poll_movie_proof(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.movie.proof_job else {
            return;
        };
        let result = match job.finished.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow!("Export preview worker stopped")),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(150));
                return;
            }
        };
        self.movie.proof_job = None;
        match result {
            Ok((caption, image)) => {
                let texture =
                    ctx.load_texture("movie-export-proof", image, egui::TextureOptions::LINEAR);
                self.movie.proof_image = Some(Image { texture, caption });
            }
            Err(error) => self.movie.proof_error = Some(format!("{error:#}")),
        }
    }

    pub(super) fn start_movie_proof(
        &mut self,
        item: MrqQueueItem,
        ctx: &egui::Context,
    ) -> Result<()> {
        ensure!(
            self.movie.job.is_none() && self.movie.proof_job.is_none(),
            "A movie render is already running"
        );
        let (mut opts, label) = proof_options(&self.project.root, item)?;
        self.apply_movie_composure(&mut opts);
        opts.validate_picture(&self.project.sequence)?;
        check_export_msaa(opts.hardware_msaa, self.gpu.hardware_msaa_supported())?;
        let cursor = if opts.shot_edit {
            self.shot_edit.export_playhead().unwrap_or(opts.first)
        } else {
            self.transport.frame()
        };
        let frame = cursor.clamp(opts.first, opts.last);
        let caption = Caption {
            label,
            frame,
            size: opts.size,
        };
        // A picture proof neither mixes audio nor reads caption files.
        opts.format = ExportFormat::PngSequence;
        let scene = self.movie_snapshot(&opts)?;
        let state = self.gpu.render_state();
        let seed = self.gpu.capture_pipeline_seed();
        let progress = Arc::new(Progress::default());
        let cancel = Arc::clone(&progress);
        let (tx, finished) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("re5-movie-proof".into())
            .spawn(move || {
                let result = capture(&scene, &state, Some(&seed), &opts, frame, &cancel)
                    .and_then(|pixels| thumbnail(opts.size, pixels, &cancel))
                    .map(|image| (caption, image));
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .context("start export frame preview")?;
        self.movie.proof_job = Some(Job { progress, finished });
        Ok(())
    }
}

fn proof_options(root: &Path, mut item: MrqQueueItem) -> Result<(Options, String)> {
    ensure!(item.format != ExportFormat::ExrSequence
        || item.aov.beauty && item.aov.beauty_mode == ExrBeauty::DisplayGraded,
        "Frame preview needs display-graded Beauty. Scene-linear EXR and diagnostic passes must be inspected separately.");
    let label = if item.output.trim().is_empty() {
        "Export preview".to_owned()
    } else {
        format!("Export preview: {}", item.output)
    };
    // Proofs never use the destination or captions; allow preview even if that
    // filename already exists or has not been chosen.
    item.output = match item.format {
        ExportFormat::Mp4 => "preview.mp4",
        ExportFormat::PngSequence | ExportFormat::ExrSequence => "preview",
    }
    .into();
    item.caption_srt.clear();
    Ok((Options::from_mrq_item(root, &item)?, label))
}

pub(super) fn capture(
    scene: &MovieScene,
    state: &egui_wgpu::RenderState,
    seed: Option<&crate::viewport::CapturePipelineSeed>,
    opts: &Options,
    frame: u32,
    progress: &Progress,
) -> Result<Vec<u8>> {
    ensure!(
        (opts.first..=opts.last).contains(&frame),
        "Preview frame is outside the export range"
    );
    validate_capture_scene(scene, state)?;
    let size = capture_size(opts.size, opts.supersample);
    let mut viewport = new_movie_capture(state, seed, opts, size, progress)?;
    let mut display = DisplayReadback::new(scene, opts, size)?;
    let mut image = Vec::new();
    let one = Options {
        first: frame,
        last: frame,
        ..opts.clone()
    };
    // The shutter clips against the authored shots, not this one-frame span.
    render_frames(
        scene,
        &mut viewport,
        &one,
        progress,
        size,
        frame,
        |viewport, staging, _| {
            image.extend_from_slice(display.read(viewport, staging, size, opts, progress)?);
            Ok(())
        },
    )?;
    Ok(image)
}

fn thumbnail(size: [u32; 2], pixels: Vec<u8>, progress: &Progress) -> Result<egui::ColorImage> {
    check_cancel(progress)?;
    let [w, h] = size;
    let image =
        image::RgbaImage::from_raw(w, h, pixels).context("Invalid export proof pixel count")?;
    // Keep the native output samples, but bound the displayed texture size.
    let image = if w.max(h) > 960 {
        image::DynamicImage::ImageRgba8(image)
            .thumbnail(960, 960)
            .into_rgba8()
    } else {
        image
    };
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

#[cfg(test)]
#[test]
fn proof_thumbnail_keeps_the_export_aspect() -> Result<()> {
    let size = [1920, 1080];
    let pixels = vec![255; (size[0] * size[1] * 4) as usize];
    let result = thumbnail(size, pixels, &Progress::default())?;
    assert_eq!(result.size, [960, 540]);
    Ok(())
}

#[cfg(test)]
#[test]
fn proof_ignores_destination_and_captions_but_preserves_picture() -> Result<()> {
    let item = MrqQueueItem {
        output: String::new(),
        caption_srt: "missing.srt".into(),
        size: [144, 82],
        first: 9,
        last: 20,
        hardware_msaa: true,
        ambient_occlusion: true,
        supersample: true,
        shot_edit: true,
        shutter: Shutter {
            angle: 90.,
            samples: 8,
            ..Default::default()
        },
        ..Default::default()
    };
    let folder = tempfile::tempdir()?;
    let (opts, _) = proof_options(folder.path(), item.clone())?;
    assert_eq!((opts.size, opts.first, opts.last), ([144, 82], 9, 20));
    assert!(opts.hardware_msaa && opts.ambient_occlusion && opts.supersample && opts.shot_edit);
    assert_eq!(opts.shutter, item.shutter);
    assert!(opts.caption_srt.is_none());
    assert_eq!(std::fs::read_dir(folder.path())?.count(), 0);

    let linear = MrqQueueItem {
        format: ExportFormat::ExrSequence,
        aov: AovPasses {
            beauty_mode: ExrBeauty::SceneLinear,
            ..Default::default()
        },
        ..item
    };
    assert!(proof_options(folder.path(), linear).is_err());
    assert!(proof_options(
        folder.path(),
        MrqQueueItem {
            first: 1,
            last: 0,
            ..Default::default()
        }
    )
    .is_err());
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "native wgpu adapter; checks the proof worker against PNGs across a cut"]
fn export_frame_preview_matches_native_png_before_at_and_after_a_cut() -> Result<()> {
    use crate::{
        editor::{add_menu::AddItem, tests::offscreen_gpu},
        project::{PostProcessSettings, Project, SceneActorKind, ToneMapper},
        sequence::Pose,
    };
    use glam::Vec3;

    let gpu = offscreen_gpu()?;
    eprintln!("Render proof adapter: {:?}", gpu.adapter.get_info());
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let mut project = Project::create(root, "Export frame proof")?;
    for actor in &mut project.actors {
        actor.visible = false;
    }
    for frame in project
        .sequence
        .camera_cuts()
        .keys()
        .copied()
        .collect::<Vec<_>>()
    {
        project.sequence.remove_cut(frame);
    }
    let first = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
    let second =
        project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0.11, 0.06, 4.2))?;
    for (camera, ev, blur) in [(first, -0.8, true), (second, 1.1, false)] {
        project.actors[camera].rotation = Vec3::ZERO;
        let Some(SceneActor::CineCamera(settings)) = project.actors[camera].scene.as_mut() else {
            unreachable!()
        };
        settings.exposure_ev = Some(ev);
        settings.motion_blur = blur;
        settings.shutter_angle_deg = 270.;
        settings.post = Some(PostProcessSettings {
            tone_mapper: Some(ToneMapper::Aces),
            saturation: Some(if blur { 0.6 } else { 1.2 }),
            ao_intensity: Some(0.95),
            ao_radius: Some(0.4),
            ..Default::default()
        });
    }
    project.sequence.set_cut(0, first, &project.actors)?;
    project.sequence.set_cut(8, second, &project.actors)?;
    let volume = project.place_scene_actor(SceneActorKind::Volume, Vec3::ZERO)?;
    let Some(SceneActor::Volume(settings)) = project.actors[volume].scene.as_mut() else {
        unreachable!()
    };
    settings.unbound = true;
    settings.post = Some(PostProcessSettings {
        saturation: Some(0.),
        ..Default::default()
    });
    project.actors[volume].world.spawn_window = Some([9, 9]);
    project.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let actor = app.project.actors.len();
    assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
    let pose = Pose::capture(&app.project.actors[actor]);
    app.project.sequence.key(
        actor,
        6,
        Pose {
            position: Vec3::new(-0.63, 0., 0.),
            ..pose
        },
    )?;
    app.project.sequence.key(
        actor,
        10,
        Pose {
            position: Vec3::new(0.67, 0., 0.),
            ..pose
        },
    )?;
    assert!(app.place_add_item(AddItem::Cube, Some(Vec3::new(0.42, -0.15, -0.68))));
    // The interactive Show menu deliberately differs from the queued render.
    app.chrome.show.post.ambient_occlusion = false;
    app.movie.ambient_occlusion = false;
    let item = MrqQueueItem {
        output: "proof-frames".into(),
        format: ExportFormat::PngSequence,
        size: [96, 64],
        first: 7,
        last: 9,
        supersample: true,
        ambient_occlusion: true,
        shutter: Shutter {
            angle: 180.,
            samples: 4,
            ..Default::default()
        },
        ..Default::default()
    };
    let opts = Options::from_mrq_item(root, &item)?;
    let scene = app.movie_snapshot(&opts)?;
    let path = export_movie(&scene, &gpu, &opts, &Progress::default())?;
    let ctx = egui::Context::default();
    let mut prior = None;
    for frame in [7, 8, 9] {
        app.transport.seek(frame);
        app.start_movie_proof(item.clone(), &ctx)?;
        let worker = app.movie.proof_job.take().context("no preview worker")?;
        let (caption, preview) = worker.finished.recv_timeout(Duration::from_secs(180))??;
        assert_eq!(caption.frame, frame);
        assert_eq!(caption.size, opts.size);
        let png = image::open(path.join(format!("frame_{frame:04}.png")))?.to_rgba8();
        let bytes: Vec<_> = preview.pixels.iter().flat_map(|p| p.to_array()).collect();
        assert_eq!(png.as_raw().len(), bytes.len());
        let changed = png
            .as_raw()
            .iter()
            .zip(&bytes)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(changed, 0, "display bytes differ on frame {frame}");
        eprintln!("Frame {frame}: {} RGBA bytes matched", bytes.len());
        if let Some(previous) = prior.replace(bytes) {
            assert!(
                previous != *png.as_raw(),
                "the fixture must change across frames"
            );
        }
    }
    assert_eq!(
        std::fs::read_dir(&path)?.count(),
        3,
        "proof must not add files"
    );

    // Detect the authored blur, rather than passing merely because both paths
    // captured a frozen pose. A blur-disabled cut should have identical output
    // under an explicit zero shutter, including the four edge-AA samples.
    let mut zero = opts.clone();
    zero.shutter.angle = 0.;
    zero.shutter.override_camera = true;
    let seed = app.gpu.capture_pipeline_seed();
    for frame in [7, 8] {
        let still = capture(
            &scene,
            &gpu,
            Some(&seed),
            &zero,
            frame,
            &Progress::default(),
        )?;
        let rendered = image::open(path.join(format!("frame_{frame:04}.png")))?.into_rgba8();
        if frame == 7 {
            assert_ne!(
                rendered.into_raw(),
                still,
                "moving object must exercise sampled shutter"
            );
        } else {
            assert_eq!(
                rendered.into_raw(),
                still,
                "incoming camera must not inherit the outgoing shutter"
            );
        }
    }
    Ok(())
}
