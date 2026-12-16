//! Regression for cross-shot contamination and off-by-one errors in the movie worker.
//! RUST3D_CUT_PROJECT can point at a disposable copy of a 24 fps project.
use super::*;
use crate::{
    editor::{tests::offscreen_gpu_preferred, theme},
    project::{Project, SceneActorKind, Starter},
};
use glam::Vec3;

const SIZE: [u32; 2] = [1280, 720];

fn project_for_cut(root: &Path) -> Result<Project> {
    if let Some(folder) = std::env::var_os("RUST3D_CUT_PROJECT") {
        return Project::open_existing(Path::new(&folder));
    }
    let mut project = Project::create_with_starter(root, "Cut", Starter::Outdoor)?;
    project.sequence.fps = 24;
    for (at, pitch) in [(0, -26.), (20, 40.)] {
        let camera =
            project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 22., 35.))?;
        project.actors[camera].rotation.x = pitch;
        project.sequence.set_cut(at, camera, &project.actors)?;
        let mut key = crate::sequence::Pose::capture(&project.actors[camera]);
        project.sequence.key(camera, at, key)?;
        key.position.x += 2.;
        project.sequence.key(camera, at + 12, key)?;
    }
    project.save()?;
    Ok(project)
}

// Read the editor's actual locked viewport texture, not a second MovieScene.
// Disable preview-only quality adjustments for single-sample comparisons.
fn preview(app: &mut Editor, ctx: &egui::Context, frame: u32, taa: bool) -> Result<Vec<u8>> {
    app.show_sequencer = true;
    app.follow_camera_cuts = true;
    app.seek_sequence(frame);
    app.chrome.immersive = true;
    app.window_ui.hide_viewport_toolbar = true;
    app.chrome.performance = Default::default();
    app.chrome.performance.override_percent = Some(100);
    app.chrome.performance.shadow_tier = crate::viewport::CINEMATIC_SHADOW_TIER;
    app.chrome.performance.temporal_aa = taa;
    let window = egui::vec2(SIZE[0] as f32, SIZE[1] as f32);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, window)),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.draw(ctx));
    ensure!(
        app.gpu.drawable_extent() == SIZE,
        "Unexpected preview size: {:?}",
        app.gpu.drawable_extent()
    );
    ensure!(
        app.gpu.finish_frame == frame && app.active_camera_index().is_some(),
        "Unlocked or stale preview"
    );
    let mut pixels = Vec::new();
    app.gpu.read_rgba(SIZE, &mut None, &mut pixels)?;
    Ok(pixels)
}

fn render(app: &mut Editor, ctx: &egui::Context, opts: Options) -> Result<PathBuf> {
    let (first, last, n) = (opts.first, opts.last, opts.shutter.samples);
    let started = Instant::now();
    app.start_movie(opts, ctx)?;
    let job = app.movie.job.take().context("Missing export worker")?;
    let mut first_time = None;
    let path = loop {
        match job.finished.recv_timeout(Duration::from_millis(50)) {
            Ok(done) => break done?,
            Err(mpsc::RecvTimeoutError::Timeout)
                if started.elapsed() < Duration::from_secs(300) =>
            {
                if first_time.is_none() && job.counts.written.load(Relaxed) > 0 {
                    first_time = Some(started.elapsed());
                }
            }
            Err(e) => return Err(e.into()),
        }
    };
    ensure!(
        job.counts.written.load(Relaxed) == last - first + 1,
        "Wrong frame count"
    );
    eprintln!(
        "{first}..={last} ({n} samples), first frame by {:.2?}, total {:.2?}",
        first_time.unwrap_or(started.elapsed()),
        started.elapsed()
    );
    Ok(path)
}

fn pixels(folder: &Path, frame: u32) -> Result<Vec<u8>> {
    let image = image::open(folder.join(format!("frame_{frame:04}.png")))?.into_rgba8();
    ensure!(
        image.dimensions() == (SIZE[0], SIZE[1]),
        "Wrong PNG resolution"
    );
    Ok(image.into_raw())
}

fn check(a: &[u8], b: &[u8], frame: u32, mode: &str) -> Result<()> {
    ensure!(a.len() == b.len() && !a.is_empty(), "Missing pixels");
    let mismatches = a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count();
    ensure!(
        mismatches == 0,
        "{mode} at frame {frame}: {mismatches} pixels differ"
    );
    Ok(())
}

#[test]
#[ignore = "native high-performance adapter; optionally set RUST3D_CUT_PROJECT to a test copy"]
fn movie_cut_reopens_without_bleed_and_matches_locked_preview() -> Result<()> {
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let info = gpu.adapter.get_info();
    eprintln!("Adapter: {} {:?}", info.name, info.backend);
    let dir = tempfile::tempdir()?;
    let project = project_for_cut(dir.path())?;
    let root = project.root.clone();
    let seq = &project.sequence;
    ensure!(seq.fps == 24, "Expected a 24 fps timeline");
    let cut = seq
        .camera_cuts()
        .keys()
        .copied()
        .find(|&frame| {
            frame >= 4
                && frame + 3 <= seq.last_frame()
                && seq.cut_at(frame - 4).is_some()
                && seq.cut_at(frame - 1) != seq.cut_at(frame)
        })
        .context("Expected a camera change between two shots")?;
    let (first, last) = (cut - 4, cut + 3);
    let ctx = egui::Context::default();
    theme(&ctx);
    let mut opts = Options::for_format(
        dir.path(),
        "movie",
        SIZE,
        first,
        last,
        ExportFormat::PngSequence,
    )?;
    opts.cinematic_shadows = true;
    opts.shutter.samples = 4;
    let (multi, unused_viewport) = {
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let movie = render(&mut app, &ctx, opts.clone())?;
        (movie, app.gpu)
    };
    // The first pass used the actual export worker and its separate headless
    // target. Reopen the scene and reuse only the idle editor pipelines for
    // the next captures. This target hasn't rendered a single pixel yet.
    let mut app = Editor::from_project(unused_viewport, Project::open_existing(&root)?)?;
    app.gpu.temporal_aa = false;
    let mut capture = |name: &str, first, last, samples| -> Result<PathBuf> {
        let mut opts = opts.clone();
        opts.path = dir.path().join(name);
        opts.first = first;
        opts.last = last;
        opts.shutter.samples = samples;
        let snapshot = app.movie_snapshot(&opts)?;
        let out = render_png_sequence(&snapshot, &mut app.gpu, &opts, &Progress::default(), SIZE)?;
        ensure!(
            std::fs::read_dir(&out)?.count() == opts.total() as usize,
            "Unexpected PNG count"
        );
        Ok(out)
    };
    let cold = capture("cold", cut, cut, 4)?;
    check(
        &pixels(&multi, cut)?,
        &pixels(&cold, cut)?,
        cut,
        "movie history",
    )?;
    let repeated = capture("reopened", first, last, 4)?;
    ensure!(
        std::fs::read_dir(&multi)?.count() == opts.total() as usize,
        "Wrong movie frame count"
    );
    for frame in first..=last {
        let original = pixels(&multi, frame)?;
        check(&original, &pixels(&repeated, frame)?, frame, "reopen")?;
        eprintln!(
            "Frame {frame} RGBA CRC32 {:08x} (identical repeat)",
            crc32fast::hash(&original)
        );
    }

    let single = capture("single", first, last, 1)?;
    let before = pixels(&single, cut - 1)?;
    let after = pixels(&single, cut)?;
    let changed = before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .filter(|(x, y)| x[..3].iter().zip(*y).any(|(&a, &b)| a.abs_diff(b) > 8))
        .count();
    ensure!(
        changed > before.len() / 400,
        "Cameras are too similar to test cut bleed"
    );
    eprintln!("Cut {cut} at 24 fps: {changed} pixels changed by >8");
    for frame in [first, cut - 1, cut, last] {
        check(
            &preview(&mut app, &ctx, frame, false)?,
            &pixels(&single, frame)?,
            frame,
            "preview/export",
        )?;
    }
    // TAA goes through a half-float intermediate; compare its first sample
    // with and without the preceding shot using the same resolve path.
    let reference = preview(&mut app, &ctx, cut, true)?;
    ensure!(app.gpu.needs_aa_samples(), "Expected first TAA sample");
    for _ in 0..4 {
        preview(&mut app, &ctx, cut - 1, true)?;
    }
    ensure!(
        !app.gpu.needs_aa_samples(),
        "TAA didn't accumulate the outgoing shot"
    );
    let crossing = preview(&mut app, &ctx, cut, true)?;
    ensure!(app.gpu.needs_aa_samples(), "TAA didn't restart at the cut");
    check(&crossing, &reference, cut, "viewport history")?;
    let max_diff = crossing
        .iter()
        .zip(&after)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    eprintln!("TAA cold/warm identical, direct-to-TAA max channel difference: {max_diff}");
    Ok(())
}

#[path = "cine_camera_test.rs"]
mod cine_camera_test;
