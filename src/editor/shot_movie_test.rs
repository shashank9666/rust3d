//! Pixel evidence that a nested retime and alternate camera reach export.
use super::*;
use crate::{
    editor::tests::offscreen_gpu_preferred,
    project::{Project, SceneActorKind, Starter},
    sequence::{Shot, ShotEditMap, ShotTake},
};
use glam::Vec3;

#[test]
fn retimed_shutter_clips_at_a_source_cut_inside_a_nested_shot() -> Result<()> {
    let mut child = Shot::source("Once", 10, 14);
    child.speed = 50;
    let mut group = Shot::group("Nested", vec![child])?;
    group.first = 2;
    let map = ShotEditMap::from_shots(&[group]);
    let cuts = [(0, 0), (12, 1)].into();
    let shutter = Shutter { mode: super::MotionBlurMode::Sampled, override_camera: false,
        angle: 360.,
        samples: 8,
        timing: ShutterTiming::Center,
    };
    let (before, n) = shutter.edit_times(map.at(1, &cuts).unwrap());
    assert_eq!(n, 8);
    assert!(before[..n].iter().all(|&time| (11.25..12.).contains(&time)));
    let (after, n) = shutter.edit_times(map.at(2, &cuts).unwrap());
    assert_eq!(n, 8);
    assert!(after[..n].iter().all(|&time| (12. ..12.25).contains(&time)));
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter for the nested Shot Edit PNG renderer"]
fn nested_shot_edit_renders_fractional_take_and_cut_frames_exactly() -> Result<()> {
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let info = gpu.adapter.get_info();
    eprintln!("Nested Shot Edit adapter: {} {:?}", info.name, info.backend);
    let dir = tempfile::tempdir()?;
    let mut project = Project::create_with_starter(dir.path(), "Nested Render", Starter::Outdoor)?;
    let source = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 22., 35.))?;
    let alternate =
        project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 12., 10.))?;
    project.actors[source].rotation.x = 55.;
    project.actors[alternate].rotation.x = -28.;
    let mut key = crate::sequence::Pose::capture(&project.actors[alternate]);
    project.sequence.key(alternate, 60, key)?;
    key.position.x += 5.;
    key.rotation.y += 21.;
    project.sequence.key(alternate, 62, key)?;
    project.sequence.set_cut(0, source, &project.actors)?;
    let mut slow = Shot::source("Performance", 1, 3);
    slow.active_take = 1;
    slow.speed = 50;
    slow.takes.push(ShotTake {
        name: "Alternate".into(),
        offset: 59,
        camera: Some(alternate),
    });
    let mut nested = Shot::group("Nested", vec![Shot::source("Skip", 0, 0), slow])?;
    nested.first = 1;
    project
        .sequence
        .set_shots(vec![nested, Shot::source("Cut", 10, 10)])?;
    project.save()?;
    let root = project.root.clone();
    let mut app =
        Editor::from_project(Viewport::new_capture(&gpu), Project::open_existing(&root)?)?;
    let size = [160, 90];
    let mut opts =
        Options::for_format(dir.path(), "nested", size, 0, 6, ExportFormat::PngSequence)?;
    opts.shot_edit = true;
    let scene = app.movie_snapshot(&opts)?;
    let path = render_png_sequence(&scene, &mut app.gpu, &opts, &Progress::default(), size)?;
    assert_eq!(std::fs::read_dir(&path)?.count(), 7);

    let mut staging = None;
    let mut previous = None;
    for (frame, time) in [60.0f32, 60.5, 61.0, 61.5, 62.0, 62.0, 10.0]
        .into_iter()
        .enumerate()
    {
        let camera = if frame == 6 { source } else { alternate };
        scene.render_at_camera(&mut app.gpu, size, time as u32, time, Some(camera), None)?;
        let mut expected = Vec::new();
        app.gpu.read_rgba(size, &mut staging, &mut expected)?;
        let actual = image::open(path.join(format!("frame_{frame:04}.png")))?
            .into_rgba8()
            .into_raw();
        assert!(
            actual == expected,
            "Nested output diverged at edit frame {frame}"
        );
        if let Some(prev) = previous {
            if frame == 5 {
                assert!(
                    actual == prev,
                    "Last source frame of the slow take should hold"
                );
            } else {
                assert!(
                    actual != prev,
                    "No motion or camera cut at edit frame {frame}"
                );
            }
        }
        previous = Some(actual);
    }
    Ok(())
}
