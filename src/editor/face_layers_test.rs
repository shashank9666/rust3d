//! Two-rig expression transfer, layer composition and movie sampling.
//!
//! RUST3D_FACE_PROJECT: a flat-Content 24 fps project with two animated
//! characters framed left/right. Both have A at 195 and I at 196. The VRM 1
//! actor has a Happy curve with overrideBlink=blend and a blink peaking at
//! 195. The VRM 0 partner has the same mouth cues but no expression tracks.
//! Only a temporary copy is edited. Set RUST3D_FACE_OUTPUT to retain the PNGs.
use super::*;
use crate::{
    mouth::{
        face_value,
        Face::{Blink, Happy},
        Shape,
    },
    rig::{Rig, Sample},
};
use std::fs;

// Subtract one layer at a time *after* evaluating overrideBlink. This tests
// actual simultaneous deformation, not just nonzero controls in the editor.
fn check_deformation(rig: &Rig, sample: Sample) -> Result<()> {
    let vertices = rig.skin_sample(sample).context("missing composed pose")?;
    let mut no_body = Sample::default();
    no_body.mouth = sample.mouth;
    no_body.face = sample.face;
    no_body.foot_targets = sample.foot_targets;
    no_body.face_angles = sample.face_angles;
    no_body.left_hand = sample.left_hand;
    let mut no_smile = sample;
    no_smile.face[Happy.slot()] = 0.;
    let mut no_blink = sample;
    no_blink.face[Blink.slot()] = 0.;
    let mut no_voice = sample;
    no_voice.mouth.fill(0.);
    for (name, without) in [
        ("body", no_body),
        ("smile", no_smile),
        ("blink", no_blink),
        ("mouth", no_voice),
    ] {
        let other = rig.skin_sample(without).context("missing ablation pose")?;
        assert_eq!(vertices.len(), other.len());
        let moved = vertices
            .iter()
            .zip(other)
            .filter(|(a, b)| Vec3::from(a.position).distance(Vec3::from(b.position)) > 1e-5)
            .count();
        eprintln!("  {name}: {moved} vertices");
        ensure!(moved > 10, "{name} has no meaningful deformation");
    }
    Ok(())
}

#[test]
#[ignore = "native wgpu and RUST3D_FACE_PROJECT two-rig facial performance fixture"]
fn expression_layers_survive_transfer_playback_and_movie() -> Result<()> {
    let fixture =
        PathBuf::from(std::env::var_os("RUST3D_FACE_PROJECT").context("Set RUST3D_FACE_PROJECT")?);
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::copy(
        fixture.join(Project::MANIFEST),
        root.join(Project::MANIFEST),
    )?;
    fs::create_dir(root.join("Content"))?;
    for entry in fs::read_dir(fixture.join("Content"))? {
        let file = entry?;
        if file.file_type()?.is_file() {
            fs::copy(file.path(), root.join("Content").join(file.file_name()))?;
        }
    }
    let project = Project::open_existing(root)?;
    let source = project
        .actors
        .iter()
        .position(|a| a.face_keys.contains_key(&Happy))
        .context("No Happy track")?;
    let target = project
        .actors
        .iter()
        .position(|a| a.face_keys.is_empty() && !a.mouth_keys.is_empty())
        .context("No target")?;
    let tracks = project.actors[source].face_keys.clone();
    let cues = project.actors[target].mouth_keys.clone();
    assert_eq!(cues[&195], Shape::A);
    assert_eq!(cues[&196], Shape::I);
    assert_eq!(tracks[&Blink][&195], 1.);
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Expression layers: {:?}", gpu.adapter.get_info());
    let ctx = egui::Context::default();
    theme(&ctx);
    {
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.select_actor(target);
        app.copy_expression_tracks(target, source);
        assert_eq!(app.project.actors[target].face_keys, tracks);
        app.run_command(&ctx, Action::Undo);
        assert!(app.project.actors[target].face_keys.is_empty());
        app.run_command(&ctx, Action::Redo);
        app.project.save()?;
    }
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open_existing(root)?)?;
    app.show_sequencer = true;
    // Frame both characters so each occupies a different screen half for the pixel-diff check.
    let spread = 0.85;
    app.project.actors[source].position[0] = -spread;
    app.project.actors[target].position[0] = spread;
    // Ensure both faces point toward the camera (yaw=0 looks along -Z).
    app.project.actors[source].rotation[1] = 0.0;
    app.project.actors[target].rotation[1] = 180.0;
    let mid = (glam::Vec3::from(app.project.actors[source].position)
        + glam::Vec3::from(app.project.actors[target].position))
        * 0.5;
    app.camera.target = glam::Vec3::new(mid.x, mid.y + 0.9, mid.z);
    app.camera.yaw = 0.0;
    app.camera.pitch = 0.08;
    app.camera.distance = 4.2;
    let movie = pose_snapshot(&app);
    let fps = movie.sequence.fps;
    assert_eq!(fps, 24);
    for i in [source, target] {
        assert_eq!(movie.actors[i].face_keys, tracks);
        assert_eq!(movie.actors[i].mouth_keys, cues);
    }
    for frame in [195, 193, 194, 196, 197, 198, 199] {
        app.transport.seek(frame);
        app.refresh_rig_poses(None);
        let pair = [source, target].map(|i| app.posed_meshes[&i].sample);
        app.transport.seek(frame - 1);
        app.transport.play();
        app.transport.tick(1.001 / fps as f32, fps);
        assert_eq!(app.transport.frame(), frame);
        app.refresh_rig_poses(None);
        app.transport.pause();
        let t = frame as f32;
        let smile = face_value(&tracks[&Happy], t, true);
        let blink = face_value(&tracks[&Blink], t, true);
        for (i, sample) in [source, target].into_iter().zip(pair) {
            let rig = movie.rigs[i].as_deref().context("missing movie rig")?;
            let world = movie.transform(i, t, None);
            assert_eq!(sample, app.posed_meshes[&i].sample);
            assert_eq!(sample, movie.rig_pose_at(i, rig, t, world));
            assert_eq!(sample.face[Happy.slot()], smile);
            let lid = if i == source {
                blink * (1. - smile)
            } else {
                blink
            };
            assert_eq!(sample.face[Blink.slot()], lid);
            if frame == 195 {
                assert!((0.1..0.9).contains(&smile));
                assert_eq!(sample.mouth, [1., 0., 0., 0., 0.]);
                let mid = movie.rig_pose_at(i, rig, t + 0.5, movie.transform(i, t + 0.5, None));
                assert_eq!(mid.mouth, [0.5, 0.5, 0., 0., 0.]);
                eprintln!("{}: smile={smile}, blink={lid}, A=1", movie.actors[i].name);
                check_deformation(rig, sample)?;
            }
        }
    }

    let path = std::env::var("RUST3D_FACE_OUTPUT").unwrap_or_else(|_| "pair".into());
    let opts = Options::for_format(root, &path, [960, 540], 193, 199, ExportFormat::PngSequence)?;
    app.start_movie(opts, &ctx)?;
    let job = app.movie.job.take().context("Missing movie worker")?;
    let frames = job.finished.recv_timeout(Duration::from_secs(240))??;
    let mut changed = [0usize; 2];
    let mut previous: Option<image::RgbImage> = None;
    for f in 193..=199 {
        let frame = image::open(frames.join(format!("frame_{f:04}.png")))?.into_rgb8();
        assert_eq!(frame.dimensions(), (960, 540));
        if let Some(prior) = previous {
            for (x, y, p) in frame.enumerate_pixels() {
                let q = prior.get_pixel(x, y);
                if (0..3).any(|c| p[c].abs_diff(q[c]) > 16) {
                    changed[(x / 480) as usize] += 1;
                }
            }
        }
        previous = Some(frame);
    }
    eprintln!("7 decoded PNGs, changed pixels per side: {changed:?}");
    assert!(changed.into_iter().all(|n| n > 100));
    Ok(())
}
