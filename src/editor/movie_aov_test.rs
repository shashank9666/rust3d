use super::*;
use crate::{
    editor::{add_menu::AddItem, tests::offscreen_gpu},
    project::{Project, SceneActorKind},
    sequence::Pose,
};
use glam::Vec3;

// The writer emits uncompressed, increasing-Y scanlines. Decode the actual
// sorted planar FLOAT data, not just channel names.
fn read_passes<const N: usize>(file: &Path, [w, h]: [u32; 2]) -> Result<Vec<[f32; N]>> {
    let data = std::fs::read(file)?;
    let w = w as usize;
    let mut cursor = data.len() - (8 + w * 4 * N) * h as usize;
    let mut pixels = Vec::new();
    for row in 0..h {
        let get = |offset: usize| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
        assert_eq!(get(cursor), row);
        assert_eq!(get(cursor + 4) as usize, w * 4 * N);
        cursor += 8;
        for x in 0..w {
            pixels.push(std::array::from_fn(|i| {
                f32::from_bits(get(cursor + 4 * (x + i * w)))
            }));
        }
        cursor += 4 * N * w;
    }
    Ok(pixels)
}

#[test]
#[ignore = "requires a native render adapter"]
fn exr_camera_motion_resets_at_cuts_and_matches_orthographic_pan() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let mut project = Project::create(folder.path(), "Motion pass")?;
    for (at, x) in [(0, -0.3), (2, 0.)] {
        let i = project.place_scene_actor(SceneActorKind::Camera, Vec3::new(x, 0., 3.))?;
        if at == 2 {
            let Some(SceneActor::Camera(settings)) = &mut project.actors[i].scene else {
                unreachable!()
            };
            settings.orthographic_height_m = Some(4.);
        }
        project.sequence.set_cut(at, i, &project.actors)?;
        let mut pose = Pose::capture(&project.actors[i]);
        project.sequence.key(i, at, pose)?;
        pose.position.x += 0.125;
        project.sequence.key(i, at + 1, pose)?;
    }
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
    for (name, size, unlit) in [("wide", [96, 64], false), ("portrait", [64, 96], true)] {
        let mut opts =
            Options::for_format(folder.path(), name, size, 0, 3, ExportFormat::ExrSequence)?;
        opts.aov = AovPasses {
            beauty: false,
            normals: false,
            half_float: false,
            ..Default::default()
        };
        opts.shutter.samples = 1;
        opts.supersample = unlit;
        let mut scene = app.movie_snapshot(&opts)?;
        scene.unlit = unlit;
        let out = export_movie(&scene, &gpu, &opts, &Progress::default())?;
        let frames = (0..4)
            .map(|n| read_passes::<3>(&out.join(format!("frame_{n:04}.exr")), size))
            .collect::<Result<Vec<_>>>()?;
        // The placement tool grounds the cube at y=0. Sample above its base.
        let center = ((size[1] * 3 / 8) * size[0] + size[0] / 2) as usize;
        let peaks: Vec<_> = frames
            .iter()
            .map(|f| {
                f.iter()
                    .map(|p| p[0].abs().max(p[1].abs()))
                    .fold(0.0f32, f32::max)
            })
            .collect();
        eprintln!(
            "{name}: peaks {peaks:?}, centers {:?}",
            frames.iter().map(|f| f[center]).collect::<Vec<_>>()
        );
        assert_eq!(peaks[2], 0., "camera cut must not create motion");
        assert_eq!(peaks[0], 0.);
        let perspective = size[1] as f32 * 0.125 / (4. * 22.5_f32.to_radians().tan());
        assert!((frames[1][center][0] - perspective).abs() < 0.001);
        let expected = size[1] as f32 * 0.125 / 4.;
        for p in &frames[3] {
            if p[2] == 0. {
                assert_eq!(*p, [0.; 3]);
            } else {
                assert!(
                    (p[0] - expected).abs() < 0.001 && p[1].abs() < 0.001,
                    "{p:?}"
                );
            }
        }
        for frame in &frames {
            assert!((frame[center][2] - 2.).abs() < 0.0001);
        }
        assert_eq!(frames[3][0], [0.; 3]);
    }
    Ok(())
}

#[test]
fn exr_history_resets_for_repeated_shots_retime_and_trim() {
    use crate::sequence::{Shot, ShotEditMap};
    let seq = Sequence::default();
    let mut shot = Shot::source("Repeated", 10, 13);
    shot.speed = 50;
    let map = ShotEditMap::from_shots(&[shot.clone(), shot]);
    let prev = |frame| aov::previous_sample(&seq, Some(&map), 0, frame);
    assert_eq!(prev(0), None);
    assert_eq!(prev(2), Some(10.5));
    assert_eq!(prev(8), None);
    assert_eq!(prev(9), Some(10.));
    assert_eq!(aov::previous_sample(&seq, Some(&map), 9, 9), None);
    // A resumed sequence is not a new shot.
    assert_eq!(aov::previous_sample(&seq, Some(&map), 9, 10), Some(10.5));
}

#[test]
fn exr_depth_bits_survive_half_float_capture_beyond_preview_limit() {
    for z in [0.00015f32, 2.5031, 255., 303.125, 90000.5, 9000000.] {
        let bits = z.to_bits();
        let packed = Vec3::new(
            (bits & 2047) as f32,
            ((bits >> 11) & 2047) as f32,
            (bits >> 22) as f32,
        );
        let captured = packed.map(|n| crate::exr::f16_to_f32(crate::exr::f32_to_f16(n)));
        assert_eq!(aov::unpack_z(captured), z);
    }
}

#[test]
#[ignore = "native movie velocity capture"]
fn hidden_spawnable_does_not_disable_fast_shutter_on_visible_actor() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let mut project = Project::create(folder.path(), "Spawn and velocity")?;
    let camera = project.place_scene_actor(SceneActorKind::Camera, Vec3::new(0., 0., 3.))?;
    project.sequence.set_cut(0, camera, &project.actors)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let hidden = app.project.actors.len();
    assert!(app.place_add_item(AddItem::Cube, Some(Vec3::new(0., 0., 1.))));
    app.project.actors[hidden].world.spawn_window = Some([10, 15]);
    let mover = app.project.actors.len();
    assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
    let mut pose = Pose::capture(&app.project.actors[mover]);
    pose.position.x = -0.45;
    app.project.sequence.key(mover, 0, pose)?;
    pose.position.x = 0.45;
    app.project.sequence.key(mover, 2, pose)?;
    let mut opts = Options::for_format(
        folder.path(),
        "motion",
        [128, 80],
        0,
        1,
        ExportFormat::PngSequence,
    )?;
    opts.shutter = Shutter {
        mode: MotionBlurMode::Velocity,
        angle: 360.,
        samples: 1,
        override_camera: true,
        ..Default::default()
    };
    let mut scene = app.movie_snapshot(&opts)?;
    let mut capture = Viewport::new_capture(&gpu);
    let mut read = |scene: &MovieScene, opts: &Options| -> Result<Vec<u8>> {
        let mut pixels = Vec::new();
        render_frames(
            scene,
            &mut capture,
            opts,
            &Progress::default(),
            opts.size,
            1,
            |view, staging, _| view.read_rgba(opts.size, staging, &mut pixels),
        )?;
        Ok(pixels)
    };
    let with_hidden = read(&scene, &opts)?;
    assert!(scene.meshes[hidden].take().is_some());
    let reference = read(&scene, &opts)?;
    opts.shutter.angle = 0.;
    let sharp = read(&scene, &opts)?;
    let diff = |f: &[u8]| {
        reference
            .iter()
            .zip(f)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count()
    };
    eprintln!(
        "velocity vs sharp: {}, hidden vs absent: {}",
        diff(&sharp),
        diff(&with_hidden)
    );
    assert!(diff(&sharp) > 30, "control motion must be visible");
    assert_eq!(diff(&with_hidden), 0);
    Ok(())
}

#[test]
#[ignore = "native EXR data pass readback"]
fn exr_unlit_diagnostics_preserve_distant_depth_normals_and_ids() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let mut project = Project::create(folder.path(), "Long lens")?;
    let camera =
        project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 1., 301.25))?;
    let Some(SceneActor::CineCamera(settings)) = &mut project.actors[camera].scene else {
        unreachable!()
    };
    settings.orthographic_height_m = Some(4.);
    settings.far_clip_m = Some(1000.);
    project.sequence.set_cut(0, camera, &project.actors)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    assert!(app.place_add_item(AddItem::Cube, Some(Vec3::ZERO)));
    let size = [96, 64];
    let mut opts =
        Options::for_format(folder.path(), "long", size, 0, 0, ExportFormat::ExrSequence)?;
    opts.aov = AovPasses {
        beauty: false,
        object_id: true,
        motion_vectors: false,
        half_float: false,
        ..Default::default()
    };
    opts.shutter.samples = 1;
    let mut scene = app.movie_snapshot(&opts)?;
    scene.unlit = true;
    let out = export_movie(&scene, &gpu, &opts, &Progress::default())?;
    let pixels = read_passes::<7>(&out.join("frame_0000.exr"), size)?;
    assert_eq!(pixels[0], [0.; 7]);
    let center = pixels[32 * 96 + 48];
    eprintln!("distant unlit N.X/Y/Z, ObjectID.B/G/R, Z: {center:?}");
    assert!((center[6] - 300.25).abs() < 0.001);
    assert!(center[2] > 0.999 && center[0].abs() < 0.001 && center[1].abs() < 0.001);
    assert!(center[3..6].iter().all(|&v| v > 0. && v < 1.));
    Ok(())
}
