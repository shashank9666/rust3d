//! Import a self-contained perspective FBX camera into normal scene and Sequencer tracks.
use super::*;
use crate::{project::{CineLens, SceneActor, SceneActorKind}, sequence::{Interpolation, Pose}};
use anyhow::{ensure, Context, Result};
use glam::{EulerRot, Mat3, Quat};
use std::{fs::File, io::Read, path::Path};

const MAX_FILE: usize = 16 * 1024 * 1024;
const TRACK_FRAMES: usize = 1801;
const MEMORY: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct Frame {
    pose: Pose,
    tan_y: f32,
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
    ensure!(cam.projection_mode == ufbx::ProjectionMode::Perspective,
        "Only perspective FBX cameras are supported");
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
    let tan_y = cam.field_of_view_tan.y as f32;
    let aspect = (cam.field_of_view_tan.x / cam.field_of_view_tan.y) as f32;
    let focal_mm = cam.focal_length_mm as f32;
    let near = cam.near_plane as f32;
    let far = cam.far_plane as f32;
    ensure!((5. ..=170.).contains(&(2. * tan_y.atan()).to_degrees())
        && aspect.is_finite() && aspect > 0.
        && (1. ..=2000.).contains(&focal_mm)
        && (0.001..=10.).contains(&near) && (0.1..=1_000_000.).contains(&far) && far > near,
        "FBX camera lens or clipping planes are out of range");
    Ok(Frame {
        pose: Pose { position: pos, rotation: rot, scale: 1., scale_axes: Vec3::ONE, interpolation: Interpolation::Linear },
        tan_y, aspect, focal_mm, near, far,
    })
}

fn read_camera(path: &Path, fps: u32) -> Result<CameraTake> {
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
    let mut cameras = scene.nodes.iter().filter(|node| node.camera.is_some());
    let camera = cameras.next().context("FBX contains no perspective camera node")?;
    ensure!(cameras.next().is_none(), "Export one FBX camera at a time");
    let node_id = camera.element.typed_id;
    let name: String = camera.element.name.chars().filter(|c| !c.is_control()).take(96).collect();
    let name = if name.trim().is_empty() { "FBX Camera".into() } else { name.trim().into() };

    ensure!(scene.anim_stacks.len() <= 1, "Export the camera with only one FBX animation take");
    let frames: Vec<Frame> = if let Some(take) = scene.anim_stacks.get(0) {
        let duration = take.time_end - take.time_begin;
        let segments = (duration * f64::from(fps)).round();
        ensure!(take.time_begin.is_finite() && duration >= 0. && (0. ..TRACK_FRAMES as f64).contains(&segments),
            "FBX camera take exceeds the import frame limit");
        let steps = segments as usize;
        let mut frames = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let time = take.time_begin + duration * i as f64 / steps.max(1) as f64;
            let evaluated = ufbx::evaluate_scene(&scene, &take.anim, time, ufbx::EvaluateOpts {
                temp_allocator: allocation(), result_allocator: allocation(), ..Default::default()
            }).map_err(|err| anyhow::anyhow!("Cannot evaluate FBX camera: {err:?}"))?;
            let node = evaluated.nodes.iter().find(|node| node.element.typed_id == node_id)
                .context("Evaluated FBX camera node is missing")?;
            let mut frame = camera_frame(node)?;
            if let Some(last) = frames.last().map(|prev: &Frame| prev.pose.rotation) {
                for axis in 0..3 {
                    frame.pose.rotation[axis] += 360. * ((last[axis] - frame.pose.rotation[axis]) / 360.).round();
                }
            }
            frames.push(frame);
        }
        frames
    } else {
        vec![camera_frame(camera)?]
    };

    let first = frames[0];
    ensure!(frames.iter().all(|frame| (frame.aspect - first.aspect).abs() < 1e-4),
        "Animated FBX film gate aspect is not supported");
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
    let animated = frames.len() > 1;
    Ok(CameraTake { name, lens, frames, animated })
}

fn install_camera(project: &mut Project, take: CameraTake, start: u32) -> Result<usize> {
    let first = take.frames[0];
    let next = project.actors.len();
    let mut sequence = project.sequence.clone();
    let end = start.checked_add(take.frames.len() as u32 - 1).context("FBX camera time overflow")?;
    ensure!(end <= sequence.last_frame(), "Extend the sequence or choose an earlier playhead for the FBX take");
    let focal = |frame: Frame| take.lens.sensor_height_mm / (2. * frame.tan_y);
    let zoom = take.frames.iter().any(|frame| (frame.tan_y - first.tan_y).abs() > 1e-6);
    if take.animated {
        for (offset, frame) in take.frames.iter().enumerate() {
            sequence.key(next, start + offset as u32, frame.pose)?;
        }
    }
    let assets = project.assets.len();
    let index = project.place_scene_actor(SceneActorKind::CineCamera, first.pose.position)?;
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
    settings.near_clip_m = Some(first.near);
    settings.far_clip_m = Some(first.far);
    if zoom {
        actor.lens_keys.focal = take.frames.iter().enumerate()
            .map(|(offset, frame)| (start + offset as u32, focal(*frame))).collect();
    }
    if let Err(error) = sequence.validate(&project.actors) {
        project.actors.truncate(next);
        project.assets.truncate(assets);
        return Err(error);
    }
    project.sequence = sequence;
    Ok(index)
}

impl Editor {
    pub(in crate::editor) fn import_fbx_camera_file(&mut self, path: &Path) -> Result<usize> {
        let take = read_camera(path, self.project.sequence.fps)?;
        let before = self.history_snapshot();
        let index = install_camera(&mut self.project, take, self.transport.frame())?;
        let asset = self.project.actors[index].asset;
        if asset == self.meshes.len() {
            self.meshes.push(self.gpu.upload(&self.project.assets[asset].mesh));
        }
        self.transport.pause();
        self.show_sequencer = true;
        self.select_actor(index);
        self.selected_asset = None;
        self.actors_search.clear();
        self.dirty = true;
        self.record_edit("Import FBX Camera", before);
        self.status = (true, format!("Imported FBX camera {}", self.project.actors[index].name));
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
        let take = read_camera(&fixture(), 24)?;
        assert_eq!(take.name, "Panel Camera");
        assert_eq!(take.frames.len(), 25);
        assert!(take.animated);
        assert!((take.lens.aspect() - 16. / 9.).abs() < 0.001, "aspect {}", take.lens.aspect());
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "FBX Camera")?;
        let previous = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.sequence.set_cut(0, previous, &project.actors)?;
        let end = project.sequence.last_frame();
        assert!(install_camera(&mut project, read_camera(&fixture(), 24)?, end).is_err());
        assert_eq!(project.actors.len(), 1);
        assert!(project.sequence.tracks.is_empty());
        let actor = install_camera(&mut project, take, 8)?;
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
    #[ignore = "native wgpu adapter required"]
    fn native_fbx_camera_file_menu_creates_one_undoable_sequencer_take() -> Result<()> {
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
        app.seek_sequence(15);
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("test-fbx-camera-path"), fixture()));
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
        assert_eq!(app.project.actors.len(), prior + 1, "{}", app.status.1);
        assert_eq!(app.selected_actor, Some(prior));
        assert!(app.status.1.contains("Imported FBX camera Panel Camera"));
        assert_eq!(app.transport.frame(), 15);
        assert!(app.show_sequencer);
        assert_eq!(app.project.sequence.tracks[&prior].keys().next(), Some(&15));
        app.seek_sequence(27);
        let (view, settings) = app.resolved_scene_camera_at(prior).context("No imported camera preview")?;
        let (p, fov) = (view.ray_for(1., glam::Vec2::ZERO, settings.view_config(Default::default())).0, settings.fov_deg);
        let (eye, _, _) = expected(1);
        assert!(p.distance(eye) < 0.002);
        assert!((settings.lens.unwrap().focal_length(fov) - 45.).abs() < 0.01);
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert_eq!(app.project.actors.len(), prior);
        assert!(!app.project.sequence.tracks.contains_key(&prior));
        app.run_command(&ctx, crate::editor::commands::Action::Redo);
        assert_eq!(app.project.actors.len(), prior + 1);
        assert_eq!(app.project.sequence.tracks[&prior].len(), 25);
        assert!(app.save());
        let reopened = Project::open_existing(&app.project.root)?;
        assert_eq!(reopened.sequence.tracks[&prior].len(), 25);
        Ok(())
    }
}
