//! A self-contained OpenUSD interchange snapshot of the current source timeline.
//! Geometry and camera schemas: https://openusd.org/release/user_guides/schemas/usdGeom/overview.html
//! Camera units and orientation: https://openusd.org/release/api/class_usd_geom_camera.html
use crate::{
    mesh::Mesh,
    project::{Project, SceneActor},
};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::{
    collections::HashMap,
    io::{self, BufWriter, Write},
    path::Path,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UsdExportReport {
    pub(crate) mesh_actors: usize,
    pub(crate) cameras: usize,
    pub(crate) empty_actors: usize,
    pub(crate) animated_actors: usize,
    pub(crate) rest_pose_actors: usize,
    pub(crate) skipped_actors: usize,
}

/// Write one .usda layer; no dependency files, changes to the source, or overwrite.
pub(crate) fn export_scene(project: &Project, output: &Path) -> Result<UsdExportReport> {
    ensure!(
        output
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("usda")),
        "USD scene export needs a .usda filename"
    );
    ensure!(
        std::fs::symlink_metadata(output).is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
        "The USD output path already exists or is inaccessible"
    );
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).context("Create a temporary USD export")?;
    let report = {
        let mut writer = BufWriter::new(temp.as_file_mut());
        let report = write_stage(project, &mut writer).context("Write the USD scene")?;
        writer.flush()?;
        report
    };
    temp.as_file().sync_all()?;
    temp.persist_noclobber(output)
        .context("Publish the USD scene without overwriting")?;
    Ok(report)
}

fn identifier(index: usize, label: &str) -> String {
    // Prefixing with the scene actor index prevents collisions after sanitizing,
    // and yields a valid identifier even for leading numbers or non-ASCII names.
    let slug: String = label
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let slug = slug.trim_matches('_');
    format!(
        "Actor_{index:04}_{}",
        if slug.is_empty() { "Item" } else { slug }
    )
}

fn quoted(label: &str) -> String {
    let mut text = String::with_capacity(label.len() + 2);
    text.push('"');
    for c in label.chars() {
        match c {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            c if c.is_control() => text.push('\u{fffd}'),
            c => text.push(c),
        }
    }
    text.push('"');
    text
}

fn write_stage(project: &Project, w: &mut impl Write) -> Result<UsdExportReport> {
    let fps = project.sequence.fps;
    let last = project.sequence.last_frame();
    writeln!(w, "#usda 1.0")?;
    writeln!(w, "\n(")?;
    writeln!(w, "    defaultPrim = \"World\"")?;
    writeln!(w, "    upAxis = \"Y\"")?;
    writeln!(w, "    metersPerUnit = 1")?;
    writeln!(w, "    framesPerSecond = {fps}")?;
    writeln!(w, "    timeCodesPerSecond = {fps}")?;
    writeln!(w, "    startTimeCode = 0")?;
    writeln!(w, "    endTimeCode = {last}")?;
    writeln!(w, ")")?;
    writeln!(
        w,
        "\n# Rust3D source timeline; transforms are evaluated at integer frames."
    )?;
    writeln!(
        w,
        "# Mesh display colors are previews. PBR materials, textures, rigs, morphs, lights,"
    )?;
    writeln!(
        w,
        "# simulation, weather, compositing/effects, dialogue and assembled edits are not exported."
    )?;
    writeln!(w, "def Xform \"World\"\n{{")?;

    let cuts: Vec<_> = project
        .sequence
        .camera_cuts()
        .iter()
        .filter_map(|(&frame, &i)| {
            let actor = project.actors.get(i).filter(|actor| actor.is_camera())?;
            Some((frame, format!("/World/{}", identifier(i, &actor.name))))
        })
        .collect();
    if !cuts.is_empty() {
        array(
            w,
            "    ",
            "custom int[] rust3d:sourceCameraCutFrames",
            cuts.iter().map(|(f, _)| *f),
            |w, f| write!(w, "{f}"),
            None,
        )?;
        array(
            w,
            "    ",
            "custom string[] rust3d:sourceCameraCutPaths",
            cuts.iter().map(|(_, p)| p),
            |w, p| write!(w, "{}", quoted(p)),
            None,
        )?;
    }

    let mut report = UsdExportReport::default();
    for (i, actor) in project.actors.iter().enumerate() {
        let camera = match actor.scene {
            Some(SceneActor::Camera(camera) | SceneActor::CineCamera(camera)) => Some(camera),
            _ => None,
        };
        let mesh = if actor.scene.is_none() {
            project
                .assets
                .get(actor.asset)
                .map(|asset| &asset.mesh)
                .filter(|mesh| !mesh.vertices.is_empty())
        } else {
            None
        };
        let empty = matches!(actor.scene, Some(SceneActor::Empty));
        if camera.is_none() && mesh.is_none() && !empty {
            report.skipped_actors += 1;
            continue;
        }
        let id = identifier(i, &actor.name);
        let usd_type = if camera.is_some() { "Camera" } else { "Xform" };
        writeln!(
            w,
            "    def {usd_type} \"{id}\" (\n        displayName = {}\n    )\n    {{",
            quoted(&actor.name)
        )?;
        if !actor.visible {
            writeln!(w, "        token visibility = \"invisible\"")?;
        }

        let own_keys = project
            .sequence
            .tracks
            .get(&i)
            .filter(|keys| !keys.is_empty());
        if let Some(keys) = own_keys {
            array(
                w,
                "        ",
                "custom int[] rust3d:sourceTransformKeyFrames",
                keys.keys().copied(),
                |w, f| write!(w, "{f}"),
                None,
            )?;
        }
        if let Some(settings) = camera {
            let dependent_moves = [settings.look_at, settings.focus_tracking]
                .into_iter()
                .flatten()
                .filter(|t| t.enabled)
                .filter_map(|t| t.target.filter(|&target| target != i))
                .any(|target| {
                    project
                        .sequence
                        .tracks
                        .get(&target)
                        .is_some_and(|keys| !keys.is_empty())
                });
            let animated = own_keys.is_some() || dependent_moves || !actor.lens_keys.is_empty();
            let frames = if animated { 0..=last } else { 0..=0 };
            let mut cameras = Vec::new();
            for frame in frames {
                cameras.push(camera_at(project, i, frame)?);
            }
            let mut poses: Vec<_> = cameras.iter().map(|camera| camera.transform).collect();
            continuous_quaternions(&mut poses);
            write_xform(w, &poses, animated)?;
            write_camera(w, &cameras, animated)?;
            report.cameras += 1;
            report.animated_actors += usize::from(animated);
        } else {
            let animated = own_keys.is_some();
            let frames = if animated { 0..=last } else { 0..=0 };
            let mut poses = frames
                .map(|f| Transform::new(world_transform(project, i, f)))
                .collect::<Result<Vec<_>>>()?;
            continuous_quaternions(&mut poses);
            write_xform(w, &poses, animated)?;
            report.animated_actors += usize::from(animated);
            if let Some(mesh) = mesh {
                if mesh.rig.is_some() {
                    writeln!(w, "        custom bool rust3d:restPoseOnly = true")?;
                    report.rest_pose_actors += 1;
                }
                write_mesh(w, mesh, actor.material_tint.unwrap_or([1.; 3]))
                    .with_context(|| format!("Export mesh for {}", actor.name))?;
                report.mesh_actors += 1;
            } else {
                report.empty_actors += 1;
            }
        }
        writeln!(w, "    }}")?;
    }
    writeln!(w, "}}")?;
    Ok(report)
}

fn world_transform(project: &Project, i: usize, frame: u32) -> Mat4 {
    project.actors[i].authored_transform(project.sequence.sample(i, frame), None)
}

#[derive(Clone, Copy)]
struct Transform {
    translation: Vec3,
    orientation: Quat,
    scale: Vec3,
}

impl Transform {
    fn new(world: Mat4) -> Result<Self> {
        ensure!(world.is_finite(), "Actor has a nonfinite transform");
        let (scale, orientation, translation) = world.to_scale_rotation_translation();
        ensure!(
            scale.is_finite() && scale.min_element() > 0. && orientation.is_finite(),
            "Actor has an invalid transform"
        );
        Ok(Self {
            translation,
            orientation,
            scale,
        })
    }
}

fn continuous_quaternions(poses: &mut [Transform]) {
    let mut previous = poses[0].orientation;
    for pose in &mut poses[1..] {
        if previous.dot(pose.orientation) < 0. {
            pose.orientation = -pose.orientation;
        }
        previous = pose.orientation;
    }
}

fn attribute<W: Write, T>(
    w: &mut W,
    head: &str,
    values: &[T],
    animated: bool,
    mut write_value: impl FnMut(&mut W, &T) -> io::Result<()>,
) -> io::Result<()> {
    write!(w, "        {head} = ")?;
    write_value(w, &values[0])?;
    writeln!(w)?;
    if animated {
        writeln!(w, "        {head}.timeSamples = {{")?;
        for (frame, value) in values.iter().enumerate() {
            write!(w, "            {frame}: ")?;
            write_value(w, value)?;
            writeln!(w, ",")?;
        }
        writeln!(w, "        }}")?;
    }
    Ok(())
}

fn write_xform(w: &mut impl Write, poses: &[Transform], animated: bool) -> Result<()> {
    attribute(w, "double3 xformOp:translate", poses, animated, |w, t| {
        triplet(w, t.translation.to_array())
    })?;
    attribute(w, "quatf xformOp:orient", poses, animated, |w, t| {
        let [x, y, z, s] = t.orientation.to_array();
        write!(w, "({s}, {x}, {y}, {z})")
    })?;
    attribute(w, "float3 xformOp:scale", poses, animated, |w, t| {
        triplet(w, t.scale.to_array())
    })?;
    writeln!(
        w,
        "        uniform token[] xformOpOrder = [\"xformOp:translate\", \"xformOp:orient\", \"xformOp:scale\"]"
    )?;
    Ok(())
}

#[derive(Clone, Copy)]
struct Camera {
    transform: Transform,
    focal: f32,
    aperture: [f32; 2],
    focus: f32,
    f_stop: f32,
    clip: [f32; 2],
}

fn camera_at(project: &Project, i: usize, frame: u32) -> Result<Camera> {
    let Some(SceneActor::Camera(settings) | SceneActor::CineCamera(settings)) =
        project.actors[i].scene_at(frame as f32)
    else {
        anyhow::bail!("USD camera lost its camera settings");
    };
    let world = world_transform(project, i, frame);
    let target = |index| {
        project
            .actors
            .get(index)
            .map(|_| world_transform(project, index, frame))
    };
    // Same framing, focus and fallback behaviour as the Movie renderer.
    let view = settings
        .orbit_view(i, world, target)
        .context("Invalid USD camera view")?;
    let settings = settings.with_tracking_focus(i, view, |index| {
        let world = target(index)?;
        if !settings.focus_on_face { return Some(world); }
        let actor = project.actors.get(index)?;
        Some(actor.portrait_focus_transform(
            project.assets.get(actor.asset)?.mesh.rig.as_deref(), frame as f32, project.sequence.fps, world,
        ))
    });
    let (eye, forward) = view.ray_for(1., Vec2::ZERO, Default::default());
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward).normalize();
    let transform = Transform::new(Mat4::from_cols(
        right.extend(0.),
        up.extend(0.),
        (-forward).extend(0.),
        eye.extend(1.),
    ))?;

    // OpenUSD stores the focal length and filmback in tenths of a scene
    // unit; 100 mm equals one such unit in this metre-authored stage.
    let lens = settings.lens.unwrap_or_default();
    let horizontal_mm = lens
        .gate_aspect()
        .map_or(lens.sensor_height_mm * (16. / 9.), |a| {
            lens.sensor_height_mm * a
        });
    let f_stop = if settings.depth_of_field {
        settings.aperture
    } else {
        0.
    };
    let near = settings
        .near_clip_m
        .unwrap_or((view.distance / 2500.).max(0.0001));
    let far = (view.distance * 50.)
        .max(100.)
        .max(near + (near * 0.000001).max(0.001));
    Ok(Camera {
        transform,
        focal: lens.focal_length(settings.fov_deg) / 100.,
        aperture: [horizontal_mm / 100., lens.sensor_height_mm / 100.],
        focus: settings.focus_distance,
        f_stop,
        clip: [near, far],
    })
}

fn write_camera(w: &mut impl Write, samples: &[Camera], animated: bool) -> Result<()> {
    writeln!(w, "        uniform token projection = \"perspective\"")?;
    for (name, value) in [
        (
            "float focalLength",
            (|c: &Camera| c.focal) as fn(&Camera) -> f32,
        ),
        ("float horizontalAperture", |c| c.aperture[0]),
        ("float verticalAperture", |c| c.aperture[1]),
        ("float focusDistance", |c| c.focus),
        ("float fStop", |c| c.f_stop),
    ] {
        let changes = animated && samples.iter().any(|c| value(c) != value(&samples[0]));
        attribute(w, name, samples, changes, |w, c| write!(w, "{}", value(c)))?;
    }
    let changes = animated && samples.iter().any(|c| c.clip != samples[0].clip);
    attribute(w, "float2 clippingRange", samples, changes, |w, c| {
        write!(w, "({}, {})", c.clip[0], c.clip[1])
    })?;
    Ok(())
}

fn triplet(w: &mut impl Write, [x, y, z]: [f32; 3]) -> io::Result<()> {
    write!(w, "({x}, {y}, {z})")
}

fn array<W: Write, T>(
    w: &mut W,
    indent: &str,
    head: &str,
    values: impl IntoIterator<Item = T>,
    mut write_value: impl FnMut(&mut W, T) -> io::Result<()>,
    interpolation: Option<&str>,
) -> io::Result<()> {
    writeln!(w, "{indent}{head} = [")?;
    let mut i = 0;
    for value in values {
        if i % 8 == 0 {
            write!(w, "{indent}    ")?;
        }
        write_value(w, value)?;
        write!(w, ",")?;
        i += 1;
        if i % 8 == 0 {
            writeln!(w)?;
        } else {
            write!(w, " ")?;
        }
    }
    if i % 8 != 0 {
        writeln!(w)?;
    }
    write!(w, "{indent}]")?;
    if let Some(interpolation) = interpolation {
        writeln!(
            w,
            " (\n{indent}    interpolation = \"{interpolation}\"\n{indent})"
        )?;
    } else {
        writeln!(w)?;
    }
    Ok(())
}

fn write_mesh(w: &mut impl Write, mesh: &Mesh, tint: [f32; 3]) -> Result<()> {
    ensure!(
        mesh.vertices.len() >= 3
            && mesh.vertices.len() % 3 == 0
            && mesh.vertices.len() <= i32::MAX as usize,
        "Mesh does not have valid USD triangle topology"
    );
    // Import has already expanded triangle corners. Recover exact position
    // sharing, but keep normals and UV/color seams on the exported corners.
    let mut point_map = HashMap::<[u32; 3], usize>::new();
    let mut points = Vec::new();
    let mut indices = Vec::with_capacity(mesh.vertices.len());
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.vertices {
        let position = Vec3::from_array(v.position);
        ensure!(position.is_finite(), "Mesh contains a nonfinite position");
        let key = v.position.map(|x| if x == 0. { 0 } else { x.to_bits() });
        let index = *point_map.entry(key).or_insert_with(|| {
            let index = points.len();
            points.push(v.position);
            low = low.min(position);
            high = high.max(position);
            index
        });
        indices.push(index);
    }
    drop(point_map);

    let indent = "            ";
    writeln!(w, "        def Mesh \"Geometry\"\n        {{")?;
    writeln!(w, "{indent}uniform token subdivisionScheme = \"none\"")?;
    writeln!(w, "{indent}uniform token orientation = \"rightHanded\"")?;
    writeln!(w, "{indent}uniform bool doubleSided = true")?;
    array(
        w,
        indent,
        "point3f[] points",
        points,
        |w, p| triplet(w, p),
        None,
    )?;
    array(
        w,
        indent,
        "int[] faceVertexCounts",
        std::iter::repeat_n(3, mesh.vertices.len() / 3),
        |w, c| write!(w, "{c}"),
        None,
    )?;
    array(
        w,
        indent,
        "int[] faceVertexIndices",
        indices,
        |w, i| write!(w, "{i}"),
        None,
    )?;
    array(
        w,
        indent,
        "float3[] extent",
        [low.to_array(), high.to_array()],
        |w, p| triplet(w, p),
        None,
    )?;
    array(
        w,
        indent,
        "normal3f[] normals",
        mesh.vertices.iter().map(|v| {
            Vec3::from_array(v.normal)
                .try_normalize()
                .unwrap_or(Vec3::Y)
                .to_array()
        }),
        |w, p| triplet(w, p),
        Some("faceVarying"),
    )?;
    if mesh.uvs.len() == mesh.vertices.len() {
        ensure!(
            mesh.uvs
                .iter()
                .all(|uv| uv.base.iter().all(|v| v.is_finite())),
            "Mesh contains nonfinite UVs"
        );
        array(
            w,
            indent,
            "texCoord2f[] primvars:st",
            mesh.uvs.iter().map(|uv| uv.base),
            |w, [u, v]| write!(w, "({u}, {})", 1. - v),
            Some("faceVarying"),
        )?;
    }
    let mut primitives = mesh.primitives.iter().peekable();
    array(
        w,
        indent,
        "color3f[] primvars:displayColor",
        mesh.vertices.iter().enumerate().map(|(i, v)| {
            while primitives
                .peek()
                .is_some_and(|p| i >= (p.first as usize).saturating_add(p.count as usize))
            {
                primitives.next();
            }
            let mat_color = primitives
                .peek()
                .filter(|p| i >= p.first as usize)
                .and_then(|p| mesh.materials.get(p.material))
                .map_or([1.; 3], |m| {
                    [m.base_color[0], m.base_color[1], m.base_color[2]]
                });
            std::array::from_fn(|axis| {
                let c = v.color[axis] * mat_color[axis] * tint[axis];
                if c.is_finite() { c.clamp(0., 1.) } else { 1. }
            })
        }),
        |w, p| triplet(w, p),
        Some("faceVarying"),
    )?;
    writeln!(w, "        }}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mesh::{TexCoords, Vertex},
        project::{Asset, CineLens, LookAtTracking, SceneActorKind},
        sequence::{Interpolation, Pose},
    };
    use std::path::PathBuf;

    fn fixture(root: &Path) -> Result<Project> {
        let mut project = Project::create(root, "USD test scene")?;
        let asset = project.assets.len();
        let positions = [
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
        ];
        let mesh = Mesh {
            vertices: positions
                .into_iter()
                .map(|position| Vertex {
                    position,
                    normal: [0., 0., 1.],
                    color: [0.25, 0.5, 0.75],
                })
                .collect(),
            uvs: vec![
                TexCoords {
                    base: [0.25, 0.125],
                    ..Default::default()
                };
                6
            ],
            ..Default::default()
        };
        project.assets.push(Asset {
            name: "Test quad".to_owned(),
            file: "quad.glb".to_owned(),
            mesh,
            builtin: None,
        });

        let primary = project.place(asset)?;
        project.actors[primary].name = "7. Intro \"動画\"".to_owned();
        project.actors[primary].position = Vec3::new(2., 3., 4.);
        project.actors[primary].rotation = Vec3::new(25., -37., 12.);
        project.actors[primary].scale = 2.;
        project.actors[primary].scale_axes = Vec3::new(1., 0.5, 1.5);
        let hidden = project.place(asset)?;
        project.actors[hidden].name = project.actors[primary].name.clone();
        project.actors[hidden].visible = false;
        project.actors[hidden].position = Vec3::new(-2., 1., 0.);

        let target = project.place_scene_actor(SceneActorKind::Empty, Vec3::new(1., 1., 2.))?;
        project.actors[target].name = "Focus Target".to_owned();
        let camera =
            project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(3., 2., 8.))?;
        project.actors[camera].name = "Reaction Camera".to_owned();
        let Some(SceneActor::CineCamera(settings)) = project.actors[camera].scene.as_mut() else {
            unreachable!()
        };
        settings.lens = Some(CineLens {
            sensor_width_mm: 32.,
            sensor_height_mm: 18.,
            ..Default::default()
        });
        settings.fov_deg = 35.;
        settings.near_clip_m = Some(0.15);
        settings.aperture = 2.8;
        settings.depth_of_field = true;
        let tracking = LookAtTracking {
            enabled: true,
            target: Some(target),
            offset: Vec3::ZERO,
        };
        settings.look_at = Some(tracking);
        settings.focus_tracking = Some(tracking);

        project.place_scene_actor(SceneActorKind::DirectionalLight, Vec3::ZERO)?;
        project.sequence.set_duration(5, &project.actors)?;
        project.sequence.set_cut(0, camera, &project.actors)?;
        let first = Pose::capture(&project.actors[primary]);
        project.sequence.key(primary, 0, first)?;
        project.sequence.key(
            primary,
            4,
            Pose {
                position: first.position + Vec3::X * 8.,
                ..first
            },
        )?;
        assert!(
            project
                .sequence
                .set_interpolation(primary, 0, Interpolation::EaseInOut)
        );
        let target_first = Pose::capture(&project.actors[target]);
        project.sequence.key(target, 0, target_first)?;
        project.sequence.key(
            target,
            4,
            Pose {
                position: target_first.position + Vec3::Y,
                ..target_first
            },
        )?;
        Ok(project)
    }

    #[test]
    fn usda_exports_editable_triangles_actor_keys_and_tracked_optics() -> Result<()> {
        let d = tempfile::tempdir()?;
        let project = fixture(d.path())?;
        let path = d.path().join("Scene.USDA");
        let report = export_scene(&project, &path)?;
        assert_eq!(
            report,
            UsdExportReport {
                mesh_actors: 2,
                cameras: 1,
                empty_actors: 1,
                animated_actors: 3,
                rest_pose_actors: 0,
                skipped_actors: 1,
            }
        );
        let text = std::fs::read_to_string(&path)?;
        assert!(text.starts_with("#usda 1.0\n"));
        assert!(text.contains("upAxis = \"Y\"") && text.contains("metersPerUnit = 1"));
        assert!(text.contains("framesPerSecond = 24") && text.contains("endTimeCode = 4"));
        assert!(text.contains("Actor_0000_7__Intro") && text.contains("Actor_0001_7__Intro"));
        assert!(text.contains("displayName = \"7. Intro \\\"動画\\\"\""));
        assert!(text.contains("token visibility = \"invisible\""));
        assert!(text.contains("0, 1, 2, 0, 2, 3,"));
        assert!(text.contains("(0.25, 0.875)"));
        assert!(
            text.contains("normal3f[] normals") && text.contains("interpolation = \"faceVarying\"")
        );
        assert!(text.contains("custom int[] rust3d:sourceTransformKeyFrames"));
        assert!(text.contains("double3 xformOp:translate.timeSamples"));
        // Ease-in/out is 15.625% one quarter of the way through the clip.
        assert!(text.contains("1: (3.25, 3, 4),"));
        assert!(text.contains("def Camera \"Actor_0003_Reaction_Camera\""));
        assert!(text.contains("float horizontalAperture = 0.32"));
        assert!(text.contains("float fStop = 2.8"));
        assert!(text.contains("float2 clippingRange = (0.15, 400)"));
        assert!(text.contains("float focusDistance.timeSamples"));
        assert!(text.contains("\"/World/Actor_0003_Reaction_Camera\""));
        assert_eq!(identifier(8, "日本語"), "Actor_0008_Item");
        assert!(export_scene(&project, &path).is_err());
        assert_eq!(std::fs::read_to_string(&path)?, text);
        assert!(export_scene(&project, &d.path().join("Scene.usdc")).is_err());
        Ok(())
    }

    #[test]
    fn malformed_usda_export_does_not_publish_partial_file() -> Result<()> {
        let d = tempfile::tempdir()?;
        let mut project = fixture(d.path())?;
        let index = project.actors[0].asset;
        project.assets[index].mesh.vertices.pop();
        let path = d.path().join("incomplete.usda");
        assert!(export_scene(&project, &path).is_err());
        assert!(!path.exists());
        let residue = std::fs::read_dir(d.path())?.count();
        assert_eq!(residue, 1, "only the test project should remain");
        Ok(())
    }

    #[test]
    #[ignore = "set RUST3D_USD_TEST_DEST to a fresh .usda path for independent DCC validation"]
    fn write_external_fixture() -> Result<()> {
        let path = std::env::var_os("RUST3D_USD_TEST_DEST")
            .map(PathBuf::from)
            .context("Set RUST3D_USD_TEST_DEST")?;
        let d = tempfile::tempdir()?;
        let report = export_scene(&fixture(d.path())?, &path)?;
        eprintln!("Exported external USD fixture: {report:?}");
        Ok(())
    }
}
