//! Import perspective and fixed-scale orthographic FBX cameras into normal scene and Sequencer tracks.
use super::*;
use crate::{project::{CineLens, SceneActor, SceneActorKind}, sequence::{Interpolation, Pose}};
use anyhow::{ensure, Context, Result};
use glam::{EulerRot, Mat3, Quat};
use std::{fs::File, io::Read, path::Path};

const MAX_FILE: usize = 16 * 1024 * 1024;
const TRACK_FRAMES: usize = 1801;
const MAX_CAMERAS: usize = 8;
const MEMORY: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct Frame {
    pose: Pose,
    tan_y: f32,
    ortho_height_m: Option<f32>,
    aspect: f32,
    focal_mm: f32,
    near: f32,
    far: f32,
}

struct CameraTake {
    name: String,
    lens: CineLens,
    frames: Vec<Frame>,
    animated: bool,
}

fn axis(axis: ufbx::CoordinateAxis) -> Result<Vec3> {
    use ufbx::CoordinateAxis::*;
    Ok(match axis {
        PositiveX => Vec3::X, NegativeX => -Vec3::X,
        PositiveY => Vec3::Y, NegativeY => -Vec3::Y,
        PositiveZ => Vec3::Z, NegativeZ => -Vec3::Z,
        Unknown => anyhow::bail!("FBX camera projection axes are unknown"),
    })
}

fn v3(v: ufbx::Vec3) -> Vec3 { Vec3::new(v.x as f32, v.y as f32, v.z as f32) }

fn camera_frame(node: &ufbx::Node) -> Result<Frame> {
    let cam = node.camera.as_deref().context("Missing FBX camera")?;
    let axes = cam.projection_axes;
    let world = &node.node_to_world;
    let direction = |value| -> Result<Vec3> {
        let v = axis(value)?;
        v3(ufbx::transform_direction(world, ufbx::Vec3 {
            x: f64::from(v.x), y: f64::from(v.y), z: f64::from(v.z),
        })).try_normalize().context("Invalid FBX camera basis")
    };
    let backward = direction(axes.front)?;
    let nominal_right = direction(axes.right)?;
    let nominal_up = direction(axes.up)?;
    let right = nominal_right.reject_from_normalized(backward).try_normalize().context("Invalid FBX camera right axis")?;
    let up = backward.cross(right);
    ensure!(right.dot(nominal_right) > 0.9999 && up.dot(nominal_up) > 0.9999,
        "FBX camera inherits a sheared or reflected transform; bake a clean camera before export");
    let orientation = Quat::from_mat3(&Mat3::from_cols(right, up, backward)).normalize();
    let (x, y, z) = orientation.to_euler(EulerRot::XYZ);
    let pos = Vec3::new(world.m03 as f32, world.m13 as f32, world.m23 as f32);
    let rot = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
    ensure!(pos.is_finite() && pos.abs().max_element() <= 100_000. && rot.is_finite(), "FBX camera transform is out of range");
    let (tan_y, aspect, focal_mm, ortho_height_m) = match cam.projection_mode {
        ufbx::ProjectionMode::Perspective => (
            cam.field_of_view_tan.y as f32,
            (cam.field_of_view_tan.x / cam.field_of_view_tan.y) as f32,
            cam.focal_length_mm as f32,
            None,
        ),
        ufbx::ProjectionMode::Orthographic => (
            // A neutral perspective fallback if the editor toggles projection.
            (45_f32.to_radians() * 0.5).tan(),
            (cam.orthographic_size.x / cam.orthographic_size.y) as f32,
            35.,
            Some(cam.orthographic_size.y as f32),
        ),
    };
    let near = cam.near_plane as f32;
    let far = cam.far_plane as f32;
    ensure!((5. ..=170.).contains(&(2. * tan_y.atan()).to_degrees())
        && aspect.is_finite() && aspect > 0.
        && ortho_height_m.is_none_or(|height| (0.01..=100_000.).contains(&height))
        && (1. ..=2000.).contains(&focal_mm)
        && (0.001..=10.).contains(&near) && (0.1..=1_000_000.).contains(&far) && far > near,
        "FBX camera lens or clipping planes are out of range");
    Ok(Frame {
        pose: Pose { position: pos, rotation: rot, scale: 1., scale_axes: Vec3::ONE, interpolation: Interpolation::Linear },
        tan_y, ortho_height_m, aspect, focal_mm, near, far,
    })
}

fn read_cameras(path: &Path, fps: u32) -> Result<Vec<CameraTake>> {
    ensure!(path.extension().and_then(|v| v.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("fbx")),
        "Choose an FBX camera file");
    let file = File::open(path).context("Open FBX camera file")?;
    ensure!(file.metadata()?.is_file(), "Choose a regular FBX file");
    let mut bytes = Vec::new();
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_FILE, "FBX camera file exceeds 16 MiB; export just the camera");
    let allocation = || ufbx::AllocatorOpts { memory_limit: MEMORY, ..Default::default() };
    let scene = ufbx::load_memory(&bytes, ufbx::LoadOpts {
        file_format: ufbx::FileFormat::Fbx,
        ignore_geometry: true, ignore_embedded: true, load_external_files: false,
        index_error_handling: ufbx::IndexErrorHandling::AbortLoading,
        node_depth_limit: 48,
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_camera_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.,
        space_conversion: ufbx::SpaceConversion::ModifyGeometry,
        temp_allocator: allocation(), result_allocator: allocation(),
        ..Default::default()
    }).map_err(|err| anyhow::anyhow!("Cannot load FBX camera: {err:?}"))?;
    ensure!(scene.nodes.len() <= 256 && scene.anim_curves.len() <= 8192 && scene.anim_layers.len() <= 16,
        "FBX exceeds the camera importer scene budget; export just the camera");
    let cameras: Vec<_> = scene.nodes.iter().filter(|node| node.camera.is_some()).collect();
    ensure!(!cameras.is_empty(), "FBX contains no camera nodes");
    ensure!(cameras.len() <= MAX_CAMERAS, "Import up to {MAX_CAMERAS} FBX cameras at a time");
    let name = |camera: &ufbx::Node| {
        let name: String = camera.element.name.chars().filter(|c| !c.is_control()).take(96).collect();
        if name.trim().is_empty() { "FBX Camera".into() } else { name.trim().to_owned() }
    };
    let mut sampled: Vec<_> = cameras.iter()
        .map(|camera| (camera.element.typed_id, name(camera), Vec::new())).collect();
    ensure!(scene.anim_stacks.len() <= 1, "Export the FBX with only one shared animation take");
    if let Some(take) = scene.anim_stacks.get(0) {
        let duration = take.time_end - take.time_begin;
        let segments = (duration * f64::from(fps)).round();
        ensure!(take.time_begin.is_finite() && duration >= 0. && (0. ..TRACK_FRAMES as f64).contains(&segments),
            "FBX camera take exceeds the import frame limit");
        let steps = segments as usize;
        for i in 0..=steps {
            let time = take.time_begin + duration * i as f64 / steps.max(1) as f64;
            let evaluated = ufbx::evaluate_scene(&scene, &take.anim, time, ufbx::EvaluateOpts {
                temp_allocator: allocation(), result_allocator: allocation(), ..Default::default()
            }).map_err(|err| anyhow::anyhow!("Cannot evaluate FBX camera: {err:?}"))?;
            for (id, name, frames) in &mut sampled {
                let node = evaluated.nodes.iter().find(|node| node.element.typed_id == *id)
                    .with_context(|| format!("Evaluated FBX camera {name} is missing"))?;
                let mut frame = camera_frame(node).with_context(|| format!("FBX camera {name}"))?;
                if let Some(last) = frames.last().map(|prev: &Frame| prev.pose.rotation) {
                    for axis in 0..3 {
                        frame.pose.rotation[axis] += 360. * ((last[axis] - frame.pose.rotation[axis]) / 360.).round();
                    }
                }
                frames.push(frame);
            }
        }
    } else {
        for (camera, (_, name, frames)) in cameras.into_iter().zip(&mut sampled) {
            frames.push(camera_frame(camera).with_context(|| format!("FBX camera {name}"))?);
        }
    }
    sampled.into_iter().map(|(_, name, frames)| {
        camera_take(name.clone(), frames).with_context(|| format!("FBX camera {name}"))
    }).collect()
}

fn camera_take(name: String, mut frames: Vec<Frame>) -> Result<CameraTake> {
    let first = frames[0];
    ensure!(frames.iter().all(|frame| (frame.aspect - first.aspect).abs() < 1e-4),
        "Animated FBX film gate aspect is not supported");
    ensure!(frames.iter().all(|f| f.ortho_height_m.is_some() == first.ortho_height_m.is_some()),
        "Animated switching between perspective and orthographic FBX projection is not supported");
    // Derive the effective film gate from the resolved projection, not the
    // unfit film dimensions. This preserves the rendered FOV and aspect.
    let height = 2. * first.focal_mm * first.tan_y;
    let width = height * first.aspect;
    ensure!((1. ..=100.).contains(&width) && (1. ..=100.).contains(&height),
        "FBX effective film gate is out of range");
    let lens = CineLens {
        sensor_width_mm: width, sensor_height_mm: height,
        min_focal_mm: 1., max_focal_mm: 2000., ..Default::default()
    };
    ensure!(frames.iter().all(|frame| (1. ..=2000.).contains(&(height / (2. * frame.tan_y)))),
        "FBX zoom keys are out of range");
    // Variable clipping is not representable as a normal Rust3D lens track.
    ensure!(frames.iter().all(|frame| (frame.near - first.near).abs() < 1e-5
        && (frame.far - first.far).abs() < 1e-3), "Animated FBX clipping planes are not supported");
    let moved = frames.iter().any(|frame| {
        frame.pose.position.distance(first.pose.position) > 1e-6
            || frame.pose.rotation.distance(first.pose.rotation) > 1e-4
    });
    let zoom = frames.iter().any(|frame| (frame.tan_y - first.tan_y).abs() > 1e-6);
    let ortho_zoom = first.ortho_height_m.is_some_and(|height| {
        frames.iter().any(|frame| (frame.ortho_height_m.unwrap() - height).abs() > height * 1e-6)
    });
    if !moved && !zoom && !ortho_zoom {
        frames.truncate(1);
    }
    let animated = moved;
    Ok(CameraTake { name, lens, frames, animated })
}

fn install_cameras(project: &mut Project, takes: Vec<CameraTake>, start: u32) -> Result<std::ops::Range<usize>> {
    let first_actor = project.actors.len();
    let first_asset = project.assets.len();
    ensure!(first_actor + takes.len() <= 1024, "The scene supports up to 1024 objects");
    let mut sequence = project.sequence.clone();
    let result = (|| -> Result<()> {
        for take in takes {
            let first = take.frames[0];
            let next = project.actors.len();
            let end = start.checked_add(take.frames.len() as u32 - 1).context("FBX camera time overflow")?;
            ensure!(end <= sequence.last_frame(), "Extend the sequence or choose an earlier playhead for the FBX take");
            if take.animated {
                for (offset, frame) in take.frames.iter().enumerate() {
                    sequence.key(next, start + offset as u32, frame.pose)?;
                }
            }
            let index = project.place_scene_actor(SceneActorKind::CineCamera, first.pose.position)?;
            apply_camera(project, index, take, start);
        }
        sequence.validate(&project.actors)?;
        Ok(())
    })();
    if let Err(error) = result {
        project.actors.truncate(first_actor);
        project.assets.truncate(first_asset);
        return Err(error);
    }
    project.sequence = sequence;
    Ok(first_actor..project.actors.len())
}

fn apply_camera(project: &mut Project, index: usize, take: CameraTake, start: u32) {
    let first = take.frames[0];
    let focal = |frame: Frame| take.lens.sensor_height_mm / (2. * frame.tan_y);
    let zoom = take.frames.iter().any(|frame| (frame.tan_y - first.tan_y).abs() > 1e-6);
    let mut name = take.name.clone();
    let mut suffix = 2;
    while project.actors[..index].iter().any(|actor| actor.name == name) {
        name = format!("{} {suffix}", take.name);
        suffix += 1;
    }

    let actor = &mut project.actors[index];
    first.pose.apply(actor);
    actor.name = name;
    let Some(SceneActor::CineCamera(settings)) = actor.scene.as_mut() else { unreachable!() };
    settings.lens = Some(take.lens);
    settings.fov_deg = (first.tan_y.atan() * 2.).to_degrees();
    settings.orthographic_height_m = first.ortho_height_m;
    settings.near_clip_m = Some(first.near);
    settings.far_clip_m = Some(first.far);
    if let Some(height) = first.ortho_height_m {
        if take.frames.iter().any(|frame| (frame.ortho_height_m.unwrap() - height).abs() > height * 1e-6) {
            actor.lens_keys.ortho_height = take.frames.iter().enumerate()
                .map(|(offset, frame)| (start + offset as u32, frame.ortho_height_m.unwrap())).collect();
        }
    } else if zoom {
        actor.lens_keys.focal = take.frames.iter().enumerate()
            .map(|(offset, frame)| (start + offset as u32, focal(*frame))).collect();
    }
}

impl Editor {
    pub(in crate::editor) fn import_fbx_camera_file(&mut self, path: &Path) -> Result<usize> {
        let takes = read_cameras(path, self.project.sequence.fps)?;
        let before = self.history_snapshot();
        let imported = install_cameras(&mut self.project, takes, self.transport.frame())?;
        let index = imported.start;
        while self.meshes.len() < self.project.assets.len() {
            self.meshes.push(self.gpu.upload(&self.project.assets[self.meshes.len()].mesh));
        }
        self.transport.pause();
        self.show_sequencer = true;
        self.select_actor(index);
        self.selected_asset = None;
        self.actors_search.clear();
        self.dirty = true;
        self.record_edit("Import FBX Camera", before);
        let status = if imported.len() == 1 {
            format!("Imported FBX camera {}", self.project.actors[index].name)
        } else {
            format!("Imported {} FBX cameras. Existing cuts unchanged.", imported.len())
        };
        self.status = (true, status);
        Ok(index)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/animated-perspective-camera.fbx")
    }

    fn expected(index: usize) -> (Vec3, Vec3, f32) {
        // Independent values printed by the Blender generator from its evaluated
        // parented camera before export, converted from Blender Z-up to Y-up.
        match index {
            0 => (Vec3::new(2.371423, 1.5, 3.491830), Vec3::new(-0.348231, -0.214641, -0.912504), 35.),
            1 => (Vec3::new(2.683981, 1.7, 3.020335), Vec3::new(-0.486549, -0.253919, -0.835940), 45.),
            _ => (Vec3::new(3.328966, 2., 2.175354), Vec3::new(-0.616569, -0.300963, -0.727506), 62.),
        }
    }

    fn expected_right(index: usize) -> Vec3 {
        // Blender's world right axis: parent Z rotation times the camera's
        // XYZ Euler rotation applied to X, converted to Rust3D Y-up.
        let (y, z): (f32, f32) = [(0.2, 0.32), (0.32, 0.44), (0.45, 0.55)][index];
        Vec3::new(y.cos() * z.cos(), -y.sin(), -y.cos() * z.sin())
    }

    #[test]
    fn native_fbx_camera_matches_blender_world_pose_and_reopens() -> Result<()> {
        let takes = read_cameras(&fixture(), 24)?;
        assert_eq!(takes.len(), 1);
        let take = &takes[0];
        assert_eq!(take.name, "Panel Camera");
        assert_eq!(take.frames.len(), 25);
        assert!(take.animated);
        assert!((take.lens.aspect() - 16. / 9.).abs() < 0.001, "aspect {}", take.lens.aspect());
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "FBX Camera")?;
        let previous = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(0, previous, &project.actors)?;
        let end = project.sequence.last_frame();
        assert!(install_cameras(&mut project, read_cameras(&fixture(), 24)?, end).is_err());
        assert_eq!(project.actors.len(), 1);
        assert!(project.sequence.tracks.is_empty());
        let actor = install_cameras(&mut project, takes, 8)?.start;
        project.save()?;
        let loaded = Project::open_existing(&project.root)?;
        assert_eq!(loaded.sequence.cut_at(22), Some(previous));
        assert_eq!(loaded.actors[actor].name, "Panel Camera");
        assert_eq!(loaded.sequence.tracks[&actor].len(), 25);
        assert_eq!(loaded.actors[actor].lens_keys.focal.len(), 25);
        for (i, frame) in [8, 20, 32].into_iter().enumerate() {
            let mut item = loaded.actors[actor].clone();
            loaded.sequence.sample(actor, frame).unwrap().apply(&mut item);
            let (eye, d, mm) = expected(i);
            let Some(SceneActor::CineCamera(settings)) = item.scene_at(frame as f32) else { panic!("missing camera") };
            let view = settings.orbit_view(actor, item.transform(), |_| None).unwrap();
            let (moved, direction) = view.ray_for(16./9., glam::Vec2::ZERO, settings.view_config(Default::default()));
            assert!(moved.distance(eye) < 0.002, "frame {frame}: camera origin {moved:?} != {eye:?}");
            assert!(direction.distance(d) < 0.002, "frame {frame}: camera forward {direction:?} != {d:?}");
            let screen_right = view.matrix_for(16./9., settings.view_config(Default::default())).row(0).truncate().normalize();
            assert!(screen_right.distance(expected_right(i)) < 0.002, "frame {frame}: lost camera roll");
            let lens = settings.lens.unwrap();
            assert!((lens.focal_length(settings.fov_deg) - mm).abs() < 0.01,
                "frame {frame}: imported focal {}", lens.focal_length(settings.fov_deg));
            assert!((settings.near_clip_m.unwrap() - 0.15).abs() < 0.0001);
            assert!((settings.far_clip_m.unwrap() - 245.).abs() < 0.01);
        }
        Ok(())
    }

    #[test]
    fn orthographic_fbx_camera_preserves_blender_gate_and_parallel_projection() -> Result<()> {
        let source = fixture().with_file_name("animated-orthographic-camera.fbx");
        let takes = read_cameras(&source, 24)?;
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].frames.len(), 25);
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Ortho camera")?;
        let actor = install_cameras(&mut project, takes, 8)?.start;
        project.save()?;
        let loaded = Project::open_existing(&project.root)?;
        let mut item = loaded.actors[actor].clone();
        assert!(item.lens_keys.focal.is_empty());
        loaded.sequence.sample(actor, 20).unwrap().apply(&mut item);
        let Some(SceneActor::CineCamera(settings)) = item.scene_at(20.) else { panic!("missing camera") };
        let width = 6.4;
        let aspect = 16. / 9.;
        assert!((settings.orthographic_height_m.unwrap() - width / aspect).abs() < 1e-5,
            "ortho height: {:?}", settings.orthographic_height_m);
        assert!((settings.lens.unwrap().aspect() - aspect).abs() < 1e-5);
        let view = settings.orbit_view(actor, item.transform(), |_| None).unwrap();
        let config = settings.view_config(Default::default());
        let (eye, forward) = view.ray_for(aspect, glam::Vec2::ZERO, config);
        let (right_edge, right_ray) = view.ray_for(aspect, glam::Vec2::X, config);
        let (expected_eye, expected_direction, _) = expected(1);
        assert!(eye.distance(expected_eye) < 0.002);
        assert!(forward.distance(expected_direction) < 0.002);
        assert_eq!(right_ray, forward);
        assert!((right_edge - eye).distance(expected_right(1) * (width * 0.5)) < 0.002);
        let offset = (right_edge - eye) * 0.4;
        let matrix = view.matrix_for(aspect, config);
        for depth in [0.5, 50.] {
            let ndc = matrix.project_point3(eye + forward * depth + offset);
            assert!((ndc.x - 0.4).abs() < 1e-5 && ndc.y.abs() < 1e-5);
        }
        Ok(())
    }

    #[test]
    fn fbx_ortho_zoom_becomes_editable_height_keys_and_reopens() -> Result<()> {
        let source = fixture().with_file_name("animated-orthographic-zoom.fbx");
        let takes = read_cameras(&source, 24)?;
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Orthographic zoom")?;
        let actor = install_cameras(&mut project, takes, 8)?.start;
        project.save()?;
        let mut loaded = Project::open_existing(&project.root)?;
        let item = &mut loaded.actors[actor];
        assert!(item.lens_keys.focal.is_empty());
        assert_eq!(item.lens_keys.ortho_height.len(), 25);
        let aspect = 16. / 9.;
        for (frame, width) in [(8, 6.4), (20, 4.4), (32, 1.)] {
            let Some(SceneActor::CineCamera(settings)) = item.scene_at(frame as f32) else {
                panic!("missing camera");
            };
            let actual = settings.orthographic_height_m.unwrap() * aspect;
            assert!((actual - width).abs() < 0.002, "frame {frame}: width {actual} != {width}");
        }
        item.lens_keys.ortho_height = [(8, 7.), (20, 4.)].into();
        let Some(SceneActor::CineCamera(settings)) = item.scene_at(14.5) else { panic!("missing camera") };
        assert!((settings.orthographic_height_m.unwrap() - 5.375).abs() < 1e-5);
        let Some(SceneActor::CineCamera(base)) = &mut item.scene else { panic!("missing camera") };
        base.orthographic_height_m = None;
        let Some(SceneActor::CineCamera(perspective)) = item.scene_at(14.5) else { panic!("missing camera") };
        assert!(perspective.orthographic_height_m.is_none());
        assert_eq!(item.lens_keys.ortho_height.len(), 2);
        Ok(())
    }

    fn multi_fixture() -> PathBuf {
        fixture().with_file_name("multi-perspective-cameras.fbx")
    }

    #[test]
    fn native_fbx_camera_batch_rolls_back_all_actors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Camera Batch")?;
        let mut takes = read_cameras(&multi_fixture(), 24)?;
        assert_eq!(takes.len(), 3);
        assert!(takes.iter().any(|take| take.name == "Static Camera" && take.frames.len() == 1));
        // Fail placement after the first cameras have already been appended.
        takes.last_mut().unwrap().frames[0].pose.position.x = f32::NAN;
        assert!(install_cameras(&mut project, takes, 8).is_err());
        assert!(project.actors.is_empty());
        assert!(project.assets.is_empty());
        assert!(project.sequence.tracks.is_empty());
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required"]
    fn native_fbx_camera_file_menu_imports_entire_batch_with_one_undo() -> Result<()> {
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
        let existing = app.project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        app.project.sequence.set_cut(0, existing, &app.project.actors)?;
        app.seek_sequence(15);
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("test-fbx-camera-path"), multi_fixture()));
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200., 900.))),
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.render_file_menu(ui));
            });
        };
        for _ in 0..3 { draw(&mut app, vec![]); }
        let point = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-import-fbx-camera")))
            .context("File menu camera button missing")?.center();
        let prior = app.project.actors.len();
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(point), egui::Event::PointerButton {
                pos: point, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(app.project.actors.len(), prior + 3, "{}", app.status.1);
        assert_eq!(app.selected_actor, Some(prior));
        assert!(app.status.1.contains("Imported 3 FBX cameras"));
        assert_eq!(app.project.sequence.cut_at(27), Some(existing));
        assert_eq!(app.transport.frame(), 15);
        assert!(app.show_sequencer);
        let find = |p: &Project, name| p.actors.iter().position(|a| a.name == name).unwrap();
        let panel = find(&app.project, "Panel Camera");
        let close = find(&app.project, "Close Camera");
        let still = find(&app.project, "Static Camera");
        assert_eq!(app.project.sequence.tracks[&panel].keys().next(), Some(&15));
        assert_eq!(app.project.sequence.tracks[&close].keys().next(), Some(&15));
        assert!(!app.project.sequence.tracks.contains_key(&still));
        assert!(app.project.actors[still].lens_keys.focal.is_empty());
        app.seek_sequence(27);
        for (actor, eye, focal) in [
            (panel, expected(1).0, 45.),
            (close, Vec3::new(-2., 1.8, 4.), 70.),
            (still, Vec3::new(0., 3., 7.), 28.),
        ] {
            let (view, settings) = app.resolved_scene_camera_at(actor).context("No imported camera preview")?;
            assert!(view.eye().distance(eye) < 0.002, "{:?} != {eye:?}", view.eye());
            assert!((settings.lens.unwrap().focal_length(settings.fov_deg) - focal).abs() < 0.01);
        }
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert_eq!(app.project.actors.len(), prior);
        assert!(!app.project.sequence.tracks.contains_key(&panel));
        assert!(!app.project.sequence.tracks.contains_key(&close));
        assert_eq!(app.project.sequence.cut_at(27), Some(existing));
        app.run_command(&ctx, crate::editor::commands::Action::Redo);
        assert_eq!(app.project.actors.len(), prior + 3);
        assert!(app.save());
        let reopened = Project::open_existing(&app.project.root)?;
        assert_eq!(reopened.sequence.tracks[&panel].len(), 25);
        assert_eq!(reopened.actors[close].lens_keys.focal.len(), 25);
        assert_eq!(reopened.sequence.cut_at(27), Some(existing));
        Ok(())
    }
}
