use super::*;

#[test]
fn failed_lut_only_blocks_display_outputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let issue = Some("Missing look.cube");
    let mut opts = Options::for_format(dir.path(), "take", [64, 64], 0, 0, ExportFormat::PngSequence)?;
    for format in [ExportFormat::PngSequence, ExportFormat::Mp4, ExportFormat::ExrSequence] {
        opts.format = format;
        opts.validate_display_lut(None)?;
        assert!(opts.validate_display_lut(issue).unwrap_err().to_string().contains("look.cube"));
    }
    for mode in [ExrBeauty::SceneLinear, ExrBeauty::SceneLinearAlpha] {
        opts.aov.beauty_mode = mode;
        opts.validate_display_lut(issue)?;
    }
    opts.aov.beauty_mode = ExrBeauty::DisplayGraded;
    opts.aov.beauty = false;
    opts.aov.depth = true;
    opts.validate_display_lut(issue)?;
    Ok(())
}

#[test]
fn legacy_exr_jobs_keep_display_grade_and_linear_jobs_reject_conflicting_settings() -> Result<()> {
    let passes: AovPasses = serde_json::from_str(r#"{"beauty":true,"depth":false}"#)?;
    assert_eq!(passes.beauty_mode, ExrBeauty::DisplayGraded);
    let dir = tempfile::tempdir()?;
    let mut opts =
        Options::for_format(dir.path(), "exr", [64, 64], 0, 0, ExportFormat::ExrSequence)?;
    opts.aov.beauty_mode = ExrBeauty::SceneLinearAlpha;
    let seq = Sequence::default();
    opts.preflight(&seq)?;
    opts.shutter.mode = MotionBlurMode::Velocity;
    assert!(opts
        .preflight(&seq)
        .unwrap_err()
        .to_string()
        .contains("Sampled shutter"));
    opts.shutter.mode = MotionBlurMode::Sampled;
    opts.widget_overlay = true;
    assert!(opts
        .preflight(&seq)
        .unwrap_err()
        .to_string()
        .contains("widget overlay"));
    assert!(!opts.path.exists());
    Ok(())
}

#[test]
fn linear_resolve_keeps_hdr_and_associated_alpha() -> Result<()> {
    let src: Vec<_> = [4., 2., 0.5, 1., 0., 0., 0., 0.]
        .into_iter()
        .flat_map(|x| crate::exr::f32_to_f16(x).to_le_bytes())
        .collect();
    let [r, g, b, a] = spatial_aa::linear_exr_channels([2, 1], [1, 1], &src)?;
    assert_eq!([r[0], g[0], b[0], a[0]], [2., 1., 0.25, 0.5]);
    assert_eq!(crate::exr::f16_to_f32(1), 1. / 16_777_216.);
    assert_eq!(
        crate::exr::f16_to_f32(0x8000).to_bits(),
        (-0.0f32).to_bits()
    );
    Ok(())
}

#[test]
#[ignore = "Needs native Vulkan readback and FFmpeg/ffprobe to validate the exported files"]
fn exr_hdr_and_associated_alpha_and_sdr_mp4_match_contract() -> Result<()> {
    use crate::{
        editor::tests::offscreen_gpu,
        mesh::{MaterialAlpha, MaterialParams},
        project::{Project, SceneActorKind},
    };
    use glam::Vec3;
    let gpu = offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let mut project = Project::create(folder.path(), "Color plates")?;
    // Nonempty sky makes it possible to distinguish a transparent frame from
    // a merely black raster. Use a constant unlit HDR emitter as a numeric reference.
    project.outdoor = true;
    let cam = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
    project.sequence.set_cut(0, cam, &project.actors)?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/triangle.glb");
    let asset = project.import(&fixture)?;
    let mut mat = MaterialParams::from_material(&project.assets[asset].mesh.materials[0]);
    mat.base_rgb = [0.; 3];
    mat.emissive = Some([4., 2., 0.5]);
    mat.unlit = true;
    mat.alpha = Some(MaterialAlpha::Masked(0.5));
    project.edit_material(asset, 0, mat)?;
    let actor = project.place(asset)?;
    project.actors[actor].position = Vec3::new(-2.5, -0.5, 0.);
    let root = project.root.clone();
    let mut editor = Editor::from_project(Viewport::new(&gpu), project)?;
    let [width, height] = [64u32, 48u32];
    let mut item = MrqQueueItem {
        output: "linear_alpha".into(),
        size: [width, height],
        first: 0,
        last: 1,
        format: ExportFormat::ExrSequence,
        supersample: true,
        hardware_msaa: true,
        shutter: Shutter {
            samples: 4,
            angle: 0.,
            override_camera: true,
            ..Default::default()
        },
        aov: AovPasses {
            beauty_mode: ExrBeauty::SceneLinearAlpha,
            object_id: true,
            half_float: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let queue_path = root.join("render-queue.mrq.json");
    MrqQueueFile {
        version: 1,
        jobs: vec![item.clone()],
    }
    .save(&queue_path)?;
    let saved = MrqQueueFile::load(&queue_path)?;
    assert_eq!(saved.jobs[0], item);
    let opts = Options::from_mrq_item(&root, &saved.jobs[0])?;
    let mut scene = editor.movie_snapshot(&opts)?;
    scene.exposure_ev = 0.;
    scene.display_grade.aces_sdr = true;
    scene.display_grade.bloom = 0.6;
    let rendered = export_movie(&scene, &gpu, &opts, &Progress::default())?;
    let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let decode_exr = |p: &Path| decode_exr(p, [width, height]);
    for frame in 0..=1 {
        let path = rendered.join(format!("frame_{frame:04}.exr"));
        let bytes = std::fs::read(&path)?;
        assert!(bytes.windows(14).any(|w| w == b"chromaticities"));
        assert!(bytes.windows(10).any(|w| w == b"ObjectID.R"));
        let plate = decode_exr(&path)?;
        assert!(
            plate.iter().any(|p| *p == [0.; 4]),
            "Sky did not clear to zero alpha"
        );
        let peak = plate.iter().map(|p| p[0]).fold(0f32, f32::max);
        assert!(
            (peak - 4.).abs() < 0.01,
            "HDR peak clipped or changed: {peak}"
        );
        assert!(plate
            .iter()
            .any(|p| (p[3] - 1.).abs() < 0.001 && p[0] > 3.99));
        let edge = plate
            .iter()
            .find(|p| p[3] > 0.1 && p[3] < 0.9)
            .context("Missing coverage edge")?;
        assert!(
            (edge[0] - 4. * edge[3]).abs() < 0.02,
            "Edge is not premultiplied: {edge:?}"
        );
        eprintln!("EXR frame {frame}: peak {peak:.4}, associated edge {edge:?}");
    }

    item.first = 0;
    item.last = 0;
    item.supersample = false;
    item.hardware_msaa = false;
    item.shutter.samples = 1;
    item.aov = AovPasses {
        beauty_mode: ExrBeauty::SceneLinear,
        depth: false,
        normals: false,
        motion_vectors: false,
        ..Default::default()
    };
    item.output = "linear_opaque".into();
    let opts = Options::from_mrq_item(&root, &item)?;
    let opaque = export_movie(&scene, &gpu, &opts, &Progress::default())?;
    let opaque = decode_exr(&opaque.join("frame_0000.exr"))?;
    assert!(opaque.iter().all(|p| (p[3] - 1.).abs() < 0.001));
    assert!(opaque.iter().any(|p| (p[0] - 4.).abs() < 0.01));
    assert!(
        opaque[(width * (height / 3) + 4) as usize][..3]
            .iter()
            .any(|&v| v > 0.01),
        "Sky should remain in opaque capture"
    );

    item.aov.beauty_mode = ExrBeauty::DisplayGraded;
    item.output = "legacy".into();
    let opts = Options::from_mrq_item(&root, &item)?;
    let legacy = export_movie(&scene, &gpu, &opts, &Progress::default())?;
    let legacy = decode_exr(&legacy.join("frame_0000.exr"))?;
    assert!(legacy.iter().all(|p| p[0] <= 1.));

    item.format = ExportFormat::PngSequence;
    item.output = "sdr_png".into();
    let png = export_movie(
        &scene,
        &gpu,
        &Options::from_mrq_item(&root, &item)?,
        &Progress::default(),
    )?;
    let png = image::open(png.join("frame_0000.png"))?.into_rgb8();
    item.format = ExportFormat::Mp4;
    item.output = "sdr.mp4".into();
    let mp4 = export_movie(
        &scene,
        &gpu,
        &Options::from_mrq_item(&root, &item)?,
        &Progress::default(),
    )?;
    let ffprobe = std::env::var_os("RE5_FFPROBE").unwrap_or_else(|| "ffprobe".into());
    let label = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_streams",
            "-of",
            "json",
        ])
        .arg(&mp4)
        .output()?;
    ensure!(label.status.success(), "Could not inspect MP4 color tags");
    let label: serde_json::Value = serde_json::from_slice(&label.stdout)?;
    let tags = &label["streams"][0];
    for (field, expected) in [
        ("color_space", "bt709"),
        ("color_primaries", "bt709"),
        ("color_transfer", "iec61966-2-1"),
        ("color_range", "tv"),
        ("pix_fmt", "yuv420p"),
    ] {
        assert_eq!(tags[field], expected, "Incorrect SDR tag: {field}");
    }
    assert!(std::fs::read(&mp4)?.windows(8).any(|w| w == b"colrnclx"));
    let rgb = Command::new(&ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(&mp4)
        .args([
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()?;
    assert!(rgb.status.success());
    assert_eq!(rgb.stdout.len(), png.as_raw().len());
    let mae = rgb
        .stdout
        .iter()
        .zip(png.as_raw())
        .map(|(&a, &b)| f32::from(a.abs_diff(b)))
        .sum::<f32>()
        / rgb.stdout.len() as f32;
    assert!(
        mae < 5.,
        "SDR decode mean error {mae} exceeds 5 byte levels"
    );
    eprintln!(
        "SDR MP4: limited-range BT.709 + sRGB, decoded mean RGB error {mae:.3}/255 against PNG"
    );
    Ok(())
}

fn decode_exr(p: &Path, [width, height]: [u32; 2]) -> Result<Vec<[f32; 4]>> {
    let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let raw = Command::new(&ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(p)
        .args([
            "-frames:v",
            "1",
            "-pix_fmt",
            "gbrapf32le",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-",
        ])
        .output()?;
    ensure!(
        raw.status.success(),
        "{}",
        String::from_utf8_lossy(&raw.stderr)
    );
    let plane = (width * height) as usize;
    ensure!(raw.stdout.len() == plane * 16, "Invalid EXR decode length");
    let v: Vec<_> = raw
        .stdout
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
        .collect();
    Ok((0..plane)
        .map(|i| [v[plane * 2 + i], v[i], v[plane + i], v[plane * 3 + i]])
        .collect())
}

#[test]
#[ignore = "Headless Vulkan, FFmpeg; saved project with interleaved display and scene-linear jobs"]
fn mixed_queue_keeps_linear_radiance_separate_from_project_grade() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let mut project = crate::project::Project::create(folder.path(), "Mixed queue")?;
    let root = &project.root;
    let sky = "sky.hdr";
    std::fs::create_dir_all(root.join("Content"))?;
    image::codecs::hdr::HdrEncoder::new(std::fs::File::create(root.join("Content").join(sky))?)
        .encode(&vec![image::Rgb([0.125, 4., 0.25]); 128 * 64], 128, 64)?;
    project.outdoor = true;
    project.sequence.environment = Some(crate::environment_probe::Settings {
        asset: sky.into(), label: "HDR test".into(), strength: 1., yaw_degrees: 0., background: true,
    });
    project.save()?;
    // A constant colored display transform makes accidental omission or
    // application to the linear EXR unambiguous even with 4:2:0 encoding.
    crate::editor::project_settings::save_test_lut_settings(root)?;
    std::fs::write(root.join("look.cube"), format!("LUT_3D_SIZE 2\n{}", "0.75 0.25 0.5\n".repeat(8)))?;
    let size = [96, 64];
    let job = |output: &str, format, beauty_mode| MrqQueueItem {
        output: output.into(), label: output.into(), size, format, first: 0, last: 1,
        aov: AovPasses {
            beauty_mode, depth: false, normals: false, motion_vectors: false, ..Default::default()
        },
        ..Default::default()
    };
    let path = root.join("mixed.mrq.json");
    let display = ExrBeauty::DisplayGraded;
    MrqQueueFile {
        version: 1,
        jobs: vec![
            job("png", ExportFormat::PngSequence, display),
            job("linear", ExportFormat::ExrSequence, ExrBeauty::SceneLinear),
            job("graded.mp4", ExportFormat::Mp4, display),
            job("graded", ExportFormat::ExrSequence, display),
        ],
    }.save(&path)?;
    run_headless_mrq(&path, None, false)?;
    let queue = MrqQueueFile::load(&path)?;
    assert!(queue.jobs.iter().all(|j| j.status == MrqJobStatus::Completed));
    let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let raw = Command::new(ffmpeg).args(["-v", "error", "-i"]).arg(root.join("graded.mp4"))
        .args(["-pix_fmt", "rgb24", "-threads", "1", "-f", "rawvideo", "-"])
        .output()?;
    ensure!(raw.status.success(), "{}", String::from_utf8_lossy(&raw.stderr));
    let pixels = (size[0] * size[1]) as usize;
    assert_eq!(raw.stdout.len(), 2 * pixels * 3);
    for (n, rgb) in raw.stdout.chunks_exact(3 * pixels).enumerate() {
        let name = format!("frame_{n:04}");
        let png = image::open(root.join(format!("png/{name}.png")))?.to_rgb8();
        let graded = decode_exr(&root.join(format!("graded/{name}.exr")), size)?;
        let linear = decode_exr(&root.join(format!("linear/{name}.exr")), size)?;
        let center = pixels / 2 + size[0] as usize / 2;
        let display_rgb = &png.as_raw()[center * 3..center * 3 + 3];
        let encoded = &rgb[center * 3..center * 3 + 3];
        eprintln!("Mixed {n}: PNG {display_rgb:?}, MP4 {encoded:?}, display EXR {:?}, scene EXR {:?}",
            graded[center], linear[center]);
        for c in 0..3 {
            assert!(display_rgb[c].abs_diff([191, 64, 128][c]) <= 1);
            assert!(encoded[c].abs_diff(display_rgb[c]) <= 5);
            assert!((graded[center][c] - srgb_to_linear(display_rgb[c])).abs() < 0.002);
        }
        assert!(linear[center][1] > 1. && linear[center][1] > 10. * linear[center][0]);
        assert_eq!(linear[center][3], 1.);
    }
    Ok(())
}

#[test]
#[ignore = "Headless Vulkan; a malformed settings file must not silently reset the look"]
fn broken_saved_settings_stop_queue_before_output() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let project = crate::project::Project::create(folder.path(), "Corrupt settings")?;
    project.save()?;
    let root = &project.root;
    std::fs::write(root.join("project-settings.re5.json"), "{")?;
    let path = root.join("broken.mrq.json");
    MrqQueueFile {
        version: 1,
        jobs: vec![MrqQueueItem {
            output: "take".into(), size: [64, 48], first: 0, last: 0,
            format: ExportFormat::PngSequence, ..Default::default()
        }],
    }.save(&path)?;
    let error = run_headless_mrq(&path, None, false).unwrap_err();
    assert!(format!("{error:#}").contains("Project Settings"));
    assert_eq!(MrqQueueFile::load(&path)?.jobs[0].status, MrqJobStatus::Failed);
    assert!(!root.join("take").exists());
    Ok(())
}
