//! Reproducible native capture for a shared glTF scene and sampled camera path.
//! The asset and reference are deliberately external inputs, not embedded in the benchmark.
use super::*;
use crate::project::{LightSettings, SceneActor};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{fs, path::PathBuf, time::Instant};

#[derive(Deserialize)]
struct Frame {
    eye: Vec3,
    target: Vec3,
    up: Vec3,
    fov_y_deg: f32,
}

#[derive(Deserialize)]
struct Spot {
    position: Vec3,
    target: Vec3,
    color: [f32; 3],
    cone_deg: f32,
    #[serde(default)]
    spot_inner_cone_deg: Option<f32>,
    radius_m: f32,
    watts: f32,
    #[serde(default)]
    source_power: bool,
}

#[derive(Deserialize)]
struct RoomBake {
    centre: Vec3,
    half: Vec3,
    #[serde(default)]
    sky_strength: f32,
    #[serde(default)]
    spatial_diffuse: bool,
    geometry_aware: Option<bool>,
    #[serde(default)]
    prior_spatial: bool,
    #[serde(default)]
    disable_probe_visibility: bool,
    #[serde(default)]
    extended_bounces: bool,
    #[serde(default)]
    reflection_depth: bool,
    #[serde(default)]
    high_detail_reflections: bool,
}

#[derive(Deserialize)]
struct Match {
    width: u32,
    height: u32,
    fps: f32,
    near_clip: f32,
    far_clip: f32,
    frames: Vec<Frame>,
    light: Spot,
    world_strength: Option<f32>,
    room_bake: Option<RoomBake>,
    #[serde(default)]
    isolate_lighting: bool,
    #[serde(default)]
    compare_visibility: bool,
    #[serde(default)]
    compare_spot_filter: bool,
    #[serde(default)]
    compare_soft_blockers: bool,
    #[serde(default)]
    compare_extended_bounces: bool,
    #[serde(default)]
    compare_reflection_depth: bool,
    #[serde(default)]
    compare_screen_space: bool,
    #[serde(default)]
    compare_spot_bounce: bool,
    #[serde(default)]
    audit_spot_linear: bool,
    spot_bounce_reach: Option<f32>,
    expect_ssr: Option<bool>,
    #[serde(default)]
    compare_moving_taa: bool,
    #[serde(default)]
    compare_rigid_taa: bool,
    #[serde(default)]
    compare_deformed_taa: bool,
    #[serde(default)]
    compare_shadow_taa: bool,
    #[serde(default)]
    compare_reflection_taa: bool,
}

fn sample_camera(frame: &Frame) -> Result<OrbitCamera> {
    let delta = frame.eye - frame.target;
    let distance = delta.length();
    ensure!(frame.eye.is_finite() && frame.target.is_finite() && frame.up.is_finite()
        && distance > 0.001 && (5. ..=110.).contains(&frame.fov_y_deg), "Invalid camera path sample");
    let back = delta / distance;
    let yaw = back.x.atan2(back.z);
    let pitch = back.y.clamp(-1., 1.).asin();
    let (sy, cy) = yaw.sin_cos();
    let level_right = Vec3::new(cy, 0., -sy);
    let level_up = back.cross(level_right);
    let up = (frame.up - back * frame.up.dot(back)).try_normalize()
        .context("Camera up is parallel to the viewing axis")?;
    let roll = (-up.dot(level_right)).atan2(up.dot(level_up));
    Ok(OrbitCamera { target: frame.target, distance, yaw, pitch, roll })
}

#[test]
fn matched_camera_preserves_optical_origin_and_local_up() -> Result<()> {
    let frame = Frame { eye: Vec3::new(2., 1.5, -4.), target: Vec3::new(-1., 1., 2.),
        up: Vec3::new(0.4, 1., 0.1), fov_y_deg: 43. };
    let camera = sample_camera(&frame)?;
    let (right, up, back) = camera.perspective_axes();
    assert!(camera.eye().distance(frame.eye) < 0.0001);
    assert!(back.distance((frame.eye - frame.target).normalize()) < 0.0001);
    assert!(up.distance((frame.up - back * frame.up.dot(back)).normalize()) < 0.0001);
    assert!(right.cross(up).distance(back) < 0.0001);
    Ok(())
}

#[test]
#[ignore = "needs a shared Classroom GLB/JSON and native GPU; writes matched linear frames"]
fn native_classroom_motion_capture() -> Result<()> {
    let folder = |name| std::env::var_os(name).map(PathBuf::from)
        .with_context(|| format!("Set {name} for the matched camera benchmark"));
    let glb = folder("RUST3D_CLASSROOM_GLB")?;
    let path = folder("RUST3D_CLASSROOM_MATCH")?;
    let output = folder("RUST3D_CLASSROOM_OUT")?;
    let setup: Match = serde_json::from_slice(&fs::read(path)?)?;
    ensure!((64..=1920).contains(&setup.width) && (64..=1080).contains(&setup.height)
        && (1. ..=60.).contains(&setup.fps) && (0.001..=10.).contains(&setup.near_clip)
        && setup.far_clip > setup.near_clip && setup.far_clip <= 3000.
        && (2..=120).contains(&setup.frames.len()), "Invalid render settings");
    ensure!(setup.light.position.is_finite() && setup.light.target.is_finite()
        && setup.light.color.iter().all(|c| (0. ..=4.).contains(c))
        && (1. ..=89.).contains(&setup.light.cone_deg)
        && setup.light.spot_inner_cone_deg.is_none_or(|inner| (0. ..=setup.light.cone_deg).contains(&inner))
        && (0. ..=1.).contains(&setup.light.radius_m)
        && (0. ..=50000.).contains(&setup.light.watts), "Invalid spot settings");
    let frames = setup.frames.iter().map(sample_camera).collect::<Result<Vec<_>>>()?;
    fs::create_dir_all(&output)?;
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Classroom motion adapter: {:?}", state.adapter.get_info());
    let mut model = crate::import::load(&glb)?;
    let emission = std::env::var("RUST3D_EMISSION_AUDIT").ok();
    match emission.as_deref() {
        Some("source") => {
            for (&slot, &rgb) in &model.source_hdr {
                model.materials[slot].emissive = rgb;
            }
        }
        Some("off") => {
            for material in &mut model.materials { material.emissive = [0.; 3]; }
        }
        Some("default") | None => {}
        Some(_) => anyhow::bail!("Expected source, default or off"),
    }
    let bounds = model.bounds().context("Shared GLB must have rendered vertices")?;
    eprintln!("Shared Classroom mesh: {} triangles, {} materials, bounds {:?}",
        model.vertices.len() / 3, model.materials.len(), bounds);
    for warning in &model.warnings { eprintln!("GLB: {warning}"); }

    let mut viewport = if setup.compare_moving_taa || setup.compare_rigid_taa || setup.compare_deformed_taa || setup.compare_shadow_taa || setup.compare_reflection_taa {Viewport::new(&state)}else{Viewport::new_capture(&state)};
    viewport.show_grid = false;
    viewport.outdoor = false;
    viewport.screen_ambient_occlusion = false;
    viewport.msaa4 = true;
    viewport.temporal_aa = false;
    viewport.display_grade = DisplayGrade::default();
    viewport.near_clip = Some(setup.near_clip);
    viewport.far_clip = Some(setup.far_clip);
    let intensity = if setup.light.source_power {
        ensure!(setup.light.watts <= LightSettings::MAX_SOURCE_WATTS, "Source power exceeds editor limit");
        LightSettings::intensity_from_watts(setup.light.watts)
    } else {
        // Keep legacy relative-intensity captures reproducible.
        setup.light.watts / (4. * std::f32::consts::PI)
    };
    let light_settings = LightSettings {
        intensity,
        range: 30.,
        color: setup.light.color,
        cone_deg: setup.light.cone_deg,
        width: 1., height: 1., atmosphere_sun: false, live_shadows: Some(true),
        shadow_source_size: Some(setup.light.radius_m), contact_shadow_length: None,
        temperature_kelvin: None, spot_inner_cone_deg: setup.light.spot_inner_cone_deg, inverse_square_falloff: true,
    };
    let spot = SceneActor::SpotLight(light_settings);
    let forward = (setup.light.target - setup.light.position).try_normalize().context("Spot needs orientation")?;
    let pose = Mat4::from_rotation_translation(glam::Quat::from_rotation_arc(-Vec3::Z, forward),
        setup.light.position);
    let sky = SceneActor::SkyLight(LightSettings {
        intensity: setup.world_strength.unwrap_or(0.16).clamp(0., 2.),
        color: [1.; 3],
        spot_inner_cone_deg: None,
        ..light_settings
    });
    let filter_audit = std::env::var_os("RUST3D_ROOM_FILTER_AUDIT").is_some();
    let local_audit = std::env::var_os("RUST3D_LOCAL_BOUNCE_AUDIT").is_some();
    if filter_audit || local_audit || std::env::var_os("RUST3D_SKY_VISIBILITY").is_some() {
        use crate::room_light::{bake_spatial, local_comparison, sky_comparison, Bounds, Light, MeshInput};
        let room = setup.room_bake.as_ref().context("supply room bounds")?;
        ensure!(!room.spatial_diffuse, "use a single probe");
        let bounds = Bounds { centre: room.centre, half: room.half };
        let inputs = [MeshInput { mesh:&model, world:Mat4::IDENTITY, tint:Vec3::ONE }];
        let color = Vec3::splat(room.sky_strength);
        let mesh = viewport.upload(&model);
        let instances = [Instance {mesh:&mesh,transform:Mat4::IDENTITY,selected:false}];
        let size = [setup.width,setup.height];
        let mut staging = None;
        let mut lights = Vec::new();
        let variants: &[&str] = if local_audit || filter_audit {
            ensure!(room.sky_strength == 0., "isolate local transport with baked sky off");
            lights.push(Light::from_actor(spot, pose).context("need a bakeable spotlight")?);
            viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
            if filter_audit { &["nearest", "guided"] } else { &["fixed", "tiled", "guided", "reference"] }
        } else {
            ensure!(room.sky_strength > 0., "use a lit sky");
            viewport.set_scene_effects([(&sky,Mat4::IDENTITY)]);
            &["interleaved", "projected", "reference", "legacy"]
        };
        for &name in variants {
            let now = Instant::now();
            let probes = if name == "nearest" {
                // Only the CPU bake sees the old filtering behaviour. The
                // visible mesh and all its GPU samplers remain unchanged.
                let mut prior = model.clone();
                for m in &mut prior.materials {
                    for map in [&mut m.base_color_texture, &mut m.emissive_texture,
                                &mut m.metal_rough_texture].into_iter().flatten() {
                        map.mag_linear = false;
                    }
                }
                let old = [MeshInput { mesh:&prior, world:Mat4::IDENTITY, tint:Vec3::ONE }];
                bake_spatial(&[bounds],&old,&lights,&[],&[],&[],&[],&[])?
            } else if !local_audit && !filter_audit {
                // Keep local/emissive transport fixed in the historical sky audit.
                sky_comparison(bounds,&inputs,color,name)?
            } else if name == "guided" {
                bake_spatial(&[bounds],&inputs,&lights,&[],&[],&[],&[],&[])?
            } else {
                local_comparison(bounds,&inputs,&lights,name)?
            };
            eprintln!("{name} bake {:?}, DC {:?}", now.elapsed(), probes.probes[0].sh[0]);
            viewport.set_room_lighting(Some(std::sync::Arc::new(probes)));
            for (index, (frame,camera)) in setup.frames.iter().zip(&frames).enumerate() {
                viewport.fov_deg = frame.fov_y_deg;
                viewport.render(size,camera,&instances);
                viewport.read_linear_rgba(size,&mut staging,fs::File::create(
                    output.join(format!("{index:04}-{name}.rgba16f")))?)?;
            }
        }
        return Ok(());
    }
    if emission.is_some() {
        ensure!(setup.room_bake.is_none(), "Isolate direct emission without probes");
        let mesh = viewport.upload(&model);
        let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.linear_capture = true;
        viewport.transparent_capture = true;
        let mut staging = None;
        let size = [setup.width, setup.height];
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            viewport.render_movie_sample(size, camera, &instances, None);
            viewport.read_linear_rgba(size, &mut staging,
                fs::File::create(output.join(format!("{index:04}.rgba16f")))?)?;
        }
        eprintln!("Captured {emission:?}, {} HDR sources", model.source_hdr.len());
        return Ok(());
    }
    let mut legacy_transport = None;
    let probes = if let Some(room) = &setup.room_bake {
        use crate::room_light::{bake_spatial_comparison, Bounds, Light, MeshInput};
        let start = Instant::now();
        let (mut probes, audit) = bake_spatial_comparison(
            &[Bounds { centre: room.centre, half: room.half }],
            &[MeshInput { mesh: &model, world: Mat4::IDENTITY, tint: Vec3::ONE }],
            &[Light::from_actor(spot, pose).context("Expected a bakeable spotlight")?],
            &[Vec3::splat(room.sky_strength)],
            &[room.spatial_diffuse],
            room.geometry_aware.unwrap_or(true),
            room.prior_spatial, &[room.extended_bounces], &[room.reflection_depth], &[room.high_detail_reflections],
        )?;
        if room.disable_probe_visibility {
            for probe in &mut probes.probes { probe.visibility = None; }
        }
        eprintln!("Room bake took {:.2}s, diffuse DC {:?}, {audit:?}", start.elapsed().as_secs_f32(), probes.probes[0].sh[0]);
        // Cache parity is stronger than a few camera poses: this includes
        // hidden faces, spatial samples, visibility, depth and glossy mips.
        if std::env::var_os("RUST3D_AUDIT_ROOM_CACHE").is_some() {
            probes.save(&output.join("audit.re5cache"), 0)?;
        }
        if setup.compare_extended_bounces {
            ensure!(room.extended_bounces, "Extended bounce A/B needs extended room transport");
            let start = Instant::now();
            let (mut legacy, _) = bake_spatial_comparison(
                &[Bounds { centre: room.centre, half: room.half }],
                &[MeshInput { mesh: &model, world: Mat4::IDENTITY, tint: Vec3::ONE }],
                &[Light::from_actor(spot, pose).context("Expected a bakeable spotlight")?],
                &[Vec3::splat(room.sky_strength)], &[room.spatial_diffuse],
                room.geometry_aware.unwrap_or(true), room.prior_spatial, &[false], &[room.reflection_depth], &[room.high_detail_reflections],
            )?;
            if room.disable_probe_visibility {
                for probe in &mut legacy.probes { probe.visibility = None; }
            }
            eprintln!("Legacy transport bake took {:.2}s, diffuse DC {:?}", start.elapsed().as_secs_f32(), legacy.probes[0].sh[0]);
            legacy_transport = Some(std::sync::Arc::new(legacy));
        }
        Some(std::sync::Arc::new(probes))
    } else { None };
    let mesh = viewport.upload(&model);
    let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
    let size = [setup.width, setup.height];
    let mut staging = None;
    if std::env::var_os("RUST3D_GLASS_PATH_AUDIT").is_some() {
        // Share geometry and original texture uploads. Only change the scalar
        // optical path in the control; even rough panes retain their old filter.
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.display_grade.filmic = true;
        let mut thin = mesh.clone();
        let textured = thin.textured.as_mut().context("Missing material buffers")?;
        let mut groups = textured.materials.to_vec();
        let mut count = 0;
        for (slot, binding) in std::sync::Arc::make_mut(&mut textured.bindings).iter_mut().enumerate() {
            let mut factors = binding.params;
            if factors.volume[3] <= 0. || factors.clearcoat[2] <= 0. { continue; }
            eprintln!("Volume {}: {:?}", model.materials[slot].name, factors.volume);
            factors.volume = [0.; 4];
            binding.params = factors;
            groups[slot] = viewport.materials.material_group(&state.device, binding, factors);
            std::sync::Arc::make_mut(&mut textured.rough_glass)[slot] = factors.needs_frost();
            count += 1;
        }
        ensure!(count > 0, "Expected a scalar volume in the source GLB");
        textured.materials = groups.into();
        for (i, camera) in frames.iter().enumerate() {
            viewport.fov_deg = setup.frames[i].fov_y_deg;
            let mut reference = Vec::new();
            for (label, surface) in [("thin", &thin), ("glass", &mesh)] {
                let scene = [Instance { mesh: surface, transform: Mat4::IDENTITY, selected: false }];
                viewport.last_view = None;
                viewport.render(size, camera, &scene);
                let mut rgba = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut rgba)?;
                image::save_buffer(output.join(format!("{label}-{i}.png")), &rgba,
                    size[0], size[1], image::ColorType::Rgba8)?;
                if label == "thin" {
                    reference = rgba;
                    continue;
                }
                let changed = rgba.chunks_exact(4).zip(reference.chunks_exact(4))
                    .filter(|(a,b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 2)).count();
                eprintln!("Glass view {i}: {changed} RGB pixels over two code values");
                ensure!(changed > 0, "Glass did not change the visible image");
                viewport.render_movie_sample(size, camera, &scene, None);
                let mut movie = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut movie)?;
                ensure!(rgba == movie, "Preview/movie mismatch at {i}");
            }
        }
        return Ok(());
    }
    if std::env::var_os("RUST3D_SPOT_MESH_AUDIT").is_some() {
        ensure!(probes.is_none(), "Use an unbaked scene for dynamic spotlight visibility");
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.display_grade.spot_bounce_dense_sources = true;
        viewport.display_grade.filmic = true;
        // A mixed GLB still needs depth fallback for masked or transmissive
        // surfaces. Independently count eligible faces from the draw ranges.
        let expected: usize = model.primitives.iter().filter(|p| {
            let mat = &model.materials[p.material];
            !mat.uses_blending() && mat.alpha_cutoff.is_none()
        }).map(|p| p.count as usize / 3).sum();
        ensure!(expected > 0, "Use a scene with opaque triangles");
        let fully_opaque = expected * 3 == model.vertices.len();
        let mut depth = mesh.clone();
        depth.bounce_triangles = std::sync::Arc::from([]);
        let mut previous = Vec::new();
        for (name, geometry) in [("depth", &depth), ("atlas", &mesh)] {
            for (i, camera) in frames.iter().enumerate() {
                viewport.fov_deg = setup.frames[i].fov_y_deg;
                viewport.display_grade.spot_bounce = 0.5;
                viewport.last_grade = None;
                let draws = [Instance { mesh: geometry, transform: Mat4::IDENTITY, selected: false }];
                viewport.render(size, camera, &draws);
                let mut rgba = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut rgba)?;
                let spot_pass = &viewport.target.spot;
                let stats = spot_pass.bvh.stats();
                eprintln!("{name} {i}: trees, faces, bytes {stats:?}, builds {}, complete {}",
                    spot_pass.bvh.builds, spot_pass.complete_visibility);
                if name == "depth" {
                    ensure!(!spot_pass.complete_visibility && stats.1 == 0, "missing fallback");
                    previous.push(rgba);
                    continue;
                }
                ensure!(stats.0 == 1 && stats.1 == expected && stats.2 > 0,
                    "Expected {expected} opaque faces, got {stats:?}");
                ensure!(spot_pass.complete_visibility == fully_opaque,
                    "Mixed-material fallback did not match primitive coverage");
                ensure!(spot_pass.bvh.builds == 1, "Camera motion rebuilt static geometry");
                let changed = rgba.chunks_exact(4).zip(previous[i].chunks_exact(4))
                    .filter(|(a,b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 2)).count();
                eprintln!("View {i}: {changed} pixels changed by more than 2 codes vs depth fallback");
                viewport.render_movie_sample(size, camera, &draws, None);
                let mut movie = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut movie)?;
                ensure!(movie == rgba, "Spotlight view {i} differs in movie");
                image::save_buffer(output.join(format!("spot-{i}.png")), &rgba,
                    size[0], size[1], image::ColorType::Rgba8)?;
            }
        }
        viewport.display_grade.spot_bounce = 0.;
        viewport.render(size, &frames[0], &instances);
        ensure!(viewport.target.spot.bvh.stats().2 == 0, "Atlas stayed resident after disabling");
        return Ok(());
    }
    if std::env::var_os("RUST3D_DETAIL_AUDIT").is_some() {
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.display_grade.filmic = true;
        for (i, camera) in frames.iter().enumerate() {
            viewport.fov_deg = setup.frames[i].fov_y_deg;
            for (mode, amount) in [("off", 0.), ("on", 0.65)] {
                viewport.display_grade.sharpen = amount;
                viewport.render(size, camera, &instances);
                let mut preview = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut preview)?;
                viewport.render_movie_sample(size, camera, &instances, None);
                let mut movie = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut movie)?;
                ensure!(preview == movie, "preview/movie mismatch at {i} with Sharpen {mode}");
                fs::write(output.join(format!("{i:04}-{mode}.rgba8")), movie)?;
                for s in 0..4 { viewport.render_movie_sample(size, camera, &instances, Some((s,4))); }
                viewport.read_rgba(size, &mut staging,
                    fs::File::create(output.join(format!("{i:04}-{mode}-4x.rgba8")))?)?;
            }
        }
        return Ok(());
    }
    if std::env::var_os("RUST3D_METER_AUDIT").is_some() {
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.display_grade.filmic = true;
        viewport.display_grade.auto_exposure = 1.;
        let mut previous: [Vec<i16>; 2] = [vec![], vec![]];
        let mut spatial = [0f64; 2];
        let mut motion = [0f64; 2];
        for (i, camera) in frames.iter().enumerate() {
            viewport.fov_deg = setup.frames[i].fov_y_deg;
            let mut images = Vec::new();
            viewport.display_grade.exposure_min_ev = -2.;
            viewport.display_grade.exposure_max_ev = 2.;
            let mut raw = Vec::new();
            for mode in ["legacy", "meter", "movie", "reference"] {
                viewport.legacy_meter = mode == "legacy";
                viewport.last_grade = None;
                if mode == "reference" {
                    // Same log-luminance calibration, every visible pixel.
                    let mut sum = 0f64;
                    for p in raw.chunks_exact(8) {
                        let ch = |k: usize| crate::exr::f16_to_f32(u16::from_le_bytes([p[k],p[k+1]])).clamp(0.,64.) as f64;
                        sum += (1. + 100. * (0.2126*ch(0) + 0.7152*ch(2) + 0.0722*ch(4))).log2();
                    }
                    let luma = ((sum / f64::from(size[0]*size[1])).exp2() - 1.) / 100.;
                    let ev = (0.18/luma.max(0.0001)).log2().clamp(-2., 2.) as f32;
                    viewport.display_grade.exposure_min_ev = ev;
                    viewport.display_grade.exposure_max_ev = ev;
                }
                if mode == "movie" {
                    viewport.render_movie_sample(size, camera, &instances, None);
                } else {
                    viewport.render(size, camera, &instances);
                }
                let mut rgba = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut rgba)?;
                if mode == "movie" {
                    ensure!(rgba == images[1], "preview/movie mismatch at frame {i}");
                    continue;
                }
                if mode == "meter" {
                    ensure!(viewport.meter.is_some(), "GPU meter was not used");
                    viewport.read_linear_rgba(size, &mut None, &mut raw)?;
                }
                fs::write(output.join(format!("{mode}-{i:02}.rgba8")), &rgba)?;
                images.push(rgba);
            }
            for k in 0..2 {
                let error: Vec<i16> = images[k].iter().zip(&images[2])
                    .map(|(&x,&r)| i16::from(x) - i16::from(r)).collect();
                for e in &error { spatial[k] += f64::from(*e).powi(2); }
                for (e,p) in error.iter().zip(&previous[k]) { motion[k] += f64::from(*e - *p).powi(2); }
                previous[k] = error;
            }
        }
        let count = f64::from(size[0] * size[1] * 3);
        let rgb = spatial.map(|e| (e / (count * frames.len() as f64)).sqrt());
        let delta = motion.map(|e| (e / (count * (frames.len()-1) as f64)).sqrt());
        eprintln!("Auto EV legacy/meter: RGB RMS {rgb:?}, delta RMS {delta:?}");
        ensure!(rgb[1] <= rgb[0] && delta[1] <= delta[0], "metering error increased");
        return Ok(());
    }
    if std::env::var_os("RUST3D_SSR_AUDIT").is_some() {
        // Keep a stock frame for inspection. A temporary polish override
        // exposes reflections even on the all-rough Sponza conversion.
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.fov_deg = setup.frames[0].fov_y_deg;
        viewport.render(size, &frames[0], &instances);
        viewport.read_rgba(size, &mut staging, fs::File::create_new(output.join("stock.rgba8"))?)?;
        let mut polished = model;
        for m in &mut polished.materials {
            if !m.unlit && !m.alpha_blend {
                m.roughness = 0.14;
                m.metallic = 0.45;
                m.metal_rough_texture = None;
            }
        }
        let asset = viewport.upload(&polished);
        let scene = [Instance { mesh: &asset, transform: Mat4::IDENTITY, selected: false }];
        viewport.display_grade.ssr_max_roughness = 0.8;
        if let Some(kind) = std::env::var_os("RUST3D_SSR_SUPPORT") {
            // Capture the independent reflected contribution by subtracting
            // matched SSR-off frames, including on the jittered control.
            let mut changed = 0;
            for (i, camera) in frames.iter().enumerate() {
                viewport.fov_deg = setup.frames[i].fov_y_deg;
                let mut candidate = Vec::new();
                let mut previous = Vec::new();
                for (label, budget, strength, samples) in [
                    ("old", 3, 1., 1), ("new", 0, 1., 1), ("movie", 0, 1., 1),
                    ("off", 0, 0., 1), ("ref", 3, 1., 4), ("ref-off", 3, 0., 4),
                ] {
                    viewport.display_grade.ssr = strength;
                    viewport.set_ssr_audit(budget);
                    if samples > 1 {
                        for j in 0..samples {
                            viewport.render_movie_sample(size, camera, &scene, Some((j, samples)));
                        }
                    } else if label == "movie" {
                        viewport.render_movie_sample(size, camera, &scene, None);
                    } else {
                        viewport.render(size, camera, &scene);
                    }
                    let mut rgba = Vec::new();
                    viewport.read_rgba(size, &mut staging, &mut rgba)?;
                    if label == "movie" {
                        ensure!(rgba == candidate, "movie differs at frame {i}");
                        continue;
                    }
                    fs::write(output.join(format!("{label}-{i:02}.rgba8")), &rgba)?;
                    match label {
                        "old" => previous = rgba,
                        "new" => {
                            changed += previous.iter().zip(&rgba).filter(|(a,b)| a != b).count();
                            candidate = rgba;
                        }
                        "off" => ensure!(rgba != previous && rgba != candidate, "missing SSR at frame {i}"),
                        _ => {}
                    }
                }
            }
            if kind == "control" {
                ensure!(changed == 0, "control reflected channels changed: {changed}");
            } else {
                ensure!(changed > 0, "no reflected support changes");
            }
            eprintln!("SSR support: {changed} changed channels");
            return Ok(());
        }
        let mut spatial = [0f64; 2];
        let mut motion = [0f64; 2];
        let mut previous: [Vec<i16>; 2] = [vec![], vec![]];
        let mut changed = 0usize;
        for (i, camera) in frames.iter().enumerate() {
            viewport.fov_deg = setup.frames[i].fov_y_deg;
            let mut images = vec![];
            for (label, budget) in [("old", 1), ("new", 0), ("dense", 24), ("movie", 0)] {
                viewport.display_grade.ssr = 1.;
                viewport.set_ssr_audit(budget);
                if label == "movie" {
                    viewport.render_movie_sample(size, camera, &scene, None);
                } else {
                    viewport.render(size, camera, &scene);
                }
                let mut rgba = Vec::new();
                viewport.read_rgba(size, &mut staging, &mut rgba)?;
                if label == "movie" {
                    ensure!(rgba == images[1], "movie differs at frame {i}");
                } else {
                    fs::write(output.join(format!("{label}-{i:02}.rgba8")), &rgba)?;
                    images.push(rgba);
                }
            }
            changed += images[0].chunks_exact(4).zip(images[1].chunks_exact(4))
                .filter(|(a,b)| (0..3).any(|c| a[c].abs_diff(b[c]) >= 3)).count();
            for k in 0..2 {
                let error: Vec<i16> = images[k].iter().zip(&images[2])
                    .map(|(&x,&r)| i16::from(x) - i16::from(r)).collect();
                for e in &error { spatial[k] += f64::from(*e).powi(2); }
                for (e,p) in error.iter().zip(&previous[k]) { motion[k] += f64::from(*e - *p).powi(2); }
                previous[k] = error;
            }
        }
        let count = f64::from(size[0] * size[1] * 3);
        let rgb = spatial.map(|e| (e / (count * frames.len() as f64)).sqrt());
        let delta = motion.map(|e| (e / (count * (frames.len()-1) as f64)).sqrt());
        eprintln!("SSR march {changed} changed pixel-frames: RGB RMS {rgb:?}, delta RMS {delta:?}");
        ensure!(changed > 0, "no observable difference");
        ensure!(rgb[1] < rgb[0] && delta[1] < delta[0],
            "adaptive SSR must improve both static and motion RMS against dense sampling");
        return Ok(());
    }
    if std::env::var_os("RUST3D_SPOT_RELAY").is_some() {
        ensure!(setup.audit_spot_linear && probes.is_none(), "requires unbaked spotlight audit");
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        let reach=setup.spot_bounce_reach.unwrap_or(8.);
        ensure!((1. ..=32.).contains(&reach),"invalid spot reach");
        viewport.display_grade.spot_bounce_reach=reach;
        viewport.display_grade.spot_bounce=0.25;
        viewport.display_grade.spot_bounce_dense_sources=true;
        let mut linear = None;
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg=frame.fov_y_deg;
            for (label, second) in [("one",false),("two",true)] {
                viewport.display_grade.spot_bounce_second=second;
                if index==0 && std::env::var_os("RUST3D_SPOT_PLATE").is_some() {
                    for (suffix, mode) in [("lit",ViewMode::Lit),("bounce",ViewMode::SpotBounce)] {
                        viewport.set_view_mode(mode);
                        viewport.render([800,450],camera,&instances);
                        viewport.read_rgba([800,450],&mut staging,fs::File::create(output.join(format!("{label}-{suffix}.rgba8")))?)?;
                    }
                }
                viewport.set_view_mode(ViewMode::Lit);
                for i in 0..4 {
                    viewport.render_movie_sample(size,camera,&instances,Some((i,4)));
                }
                let accum=viewport.temporal_target.as_ref().context("missing shutter")?;
                viewport.read_capture(size,&accum.texture,8,&mut linear,
                    fs::File::create(output.join(format!("{index:04}-{label}.rgba16f")))?)?;
                viewport.read_rgba(size,&mut staging,fs::File::create(output.join(format!("{index:04}-{label}.rgba8")))?)?;
            }
            eprintln!("Matched relay pose {index}");
        }
        return Ok(());
    }
    if std::env::var_os("RUST3D_SPOT_SEQUENCE").is_some() {
        ensure!(probes.is_none() && setup.audit_spot_linear, "requires an unbaked spotlight audit");
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        let reach = setup.spot_bounce_reach.unwrap_or(8.);
        ensure!((1. ..=32.).contains(&reach), "invalid reflected-light distance");
        viewport.display_grade.spot_bounce_reach = reach;
        viewport.display_grade.spot_bounce = 0.25;
        viewport.display_grade.spot_bounce_dense_sources = true;
        viewport.fov_deg = setup.frames[0].fov_y_deg;
        // First save a matched full-size viewport pair for inspection.
        if std::env::var_os("RUST3D_SPOT_PLATE").is_some() {
            for (name, mode) in [("lit", ViewMode::Lit), ("bounce", ViewMode::SpotBounce)] {
                viewport.set_view_mode(mode);
                viewport.render([800,450], &frames[0], &instances);
                viewport.read_rgba([800,450], &mut staging, fs::File::create(output.join(format!("{name}.rgba8")))?)?;
                eprintln!("Saved plate {name}");
            }
        }
        viewport.set_view_mode(ViewMode::Lit);
        let mut linear = None;
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            for (name, full, fixed) in [("legacy",false,true), ("repair",false,false), ("reference",true,false)] {
                viewport.display_grade.spot_bounce_full_res = full;
                viewport.legacy_spot_reconstruction = fixed;
                for i in 0..4 {
                    viewport.render_movie_sample(size, camera, &instances, Some((i,4)));
                }
                let accum = viewport.temporal_target.as_ref().context("missing shutter")?;
                viewport.read_capture(size, &accum.texture, 8, &mut linear,
                    fs::File::create(output.join(format!("{index:04}-{name}.rgba16f")))?)?;
                viewport.read_rgba(size, &mut staging,
                    fs::File::create(output.join(format!("{index:04}-{name}.rgba8")))?)?;
            }
            eprintln!("Matched spotlight sequence frame {index}");
        }
        fs::write(output.join("sequence.json"), serde_json::to_vec(&serde_json::json!({
            "width": size[0], "height": size[1], "frames": frames.len(), "samples": 4, "spot_bounce_reach": reach
        }))?)?;
        return Ok(());
    }
    if setup.audit_spot_linear {
        ensure!(!setup.compare_spot_bounce && probes.is_none(), "use a separate unbaked linear audit");
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        let mut linear_staging = None;
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            for (name, strength, dense) in [("off", 0., false), ("standard", 0.25, false), ("dense", 0.25, true)] {
                viewport.display_grade.spot_bounce = strength;
                viewport.display_grade.spot_bounce_dense_sources = dense;
                let path = |suffix: &str| output.join(format!("{index:04}-{name}.{suffix}"));
                viewport.set_view_mode(ViewMode::SpotBounce);
                viewport.render(size, camera, &instances);
                viewport.read_rgba(size, &mut staging, fs::File::create(path("inspect.rgba8"))?)?;
                viewport.set_view_mode(ViewMode::Lit);
                for i in 0..4 {
                    viewport.render_movie_sample(size, camera, &instances, Some((i,4)));
                }
                // Read the actual shutter accumulator. Raw EXR intentionally
                // excludes these effects; toggling linear_capture would erase them.
                let accumulation = viewport.temporal_target.as_ref().context("missing shutter samples")?;
                viewport.read_capture(size, &accumulation.texture, 8, &mut linear_staging,
                    fs::File::create(path("pregrade.rgba16f"))?)?;
                viewport.read_rgba(size, &mut staging, fs::File::create(path("movie.rgba8"))?)?;
            }
            eprintln!("Captured linear spotlight audit pose {index}");
        }
        fs::write(output.join("spot-audit.json"), serde_json::to_vec(&serde_json::json!({
            "width": size[0], "height": size[1], "frames": frames.len(), "shutter_samples": 4,
            "power": setup.light.watts, "preview_gain": 32
        }))?)?;
        return Ok(());
    }
    let start = Instant::now();
    // Keep identical scene/camera/bake and disable one contribution at a time.
    // The zero cube keeps the room reflection active (and global fallback off).
    let mut variants = vec![("", spot, probes.clone())];
    if setup.compare_extended_bounces {
        variants.push(("legacy-transport", spot, Some(legacy_transport.context("Missing legacy room bake")?)));
    }
    if setup.compare_reflection_depth {
        use crate::room_light::{Probe, ProbeSet};
        let original = probes.as_ref().context("Reflection depth comparison requires a room bake")?;
        ensure!(original.probes.iter().all(|p| p.reflection_depth), "Capture depth before comparing");
        let previous = ProbeSet { probes: original.probes.iter().map(|p| Probe {
            bounds: p.bounds, sh: p.sh, spatial: p.spatial.clone(),
            sample_origins: p.sample_origins, visibility: p.visibility.clone(),
            reflection_depth: false, mips: p.mips.clone(),
        }).collect() };
        variants.push(("box-reflection", spot, Some(std::sync::Arc::new(previous))));
    }
    if setup.compare_visibility {
        use crate::room_light::{Probe, ProbeSet};
        let original = probes.as_ref().context("Visibility comparison requires a room bake")?;
        let previous = ProbeSet { probes: original.probes.iter().map(|p| Probe {
            bounds: p.bounds, sh: p.sh, spatial: p.spatial.clone(),
            sample_origins: p.sample_origins, visibility: None, reflection_depth: p.reflection_depth, mips: p.mips.clone(),
        }).collect() };
        variants.push(("no-probe-visibility", spot, Some(std::sync::Arc::new(previous))));
    }
    if setup.isolate_lighting {
        use crate::room_light::{Probe, ProbeSet};
        let original = probes.as_ref().context("Lighting isolation requires a room bake")?;
        let without = |diffuse: bool| std::sync::Arc::new(ProbeSet {
            probes: original.probes.iter().map(|p| Probe {
                bounds: p.bounds,
                sample_origins: p.sample_origins,
                visibility: p.visibility.clone(),
                reflection_depth: diffuse && p.reflection_depth,
                sh: if diffuse { [[0.; 4]; 9] } else { p.sh },
                spatial: p.spatial.as_ref().map(|s| {
                    if diffuse { Box::new([[[0.; 4]; 9]; 8]) } else { s.clone() }
                }),
                mips: p.mips.iter().map(|(edge, rgba)| {
                    (*edge, if diffuse { rgba.clone() } else { vec![0; rgba.len()] })
                }).collect(),
            }).collect(),
        });
        variants.extend([
            ("no-spotlight", SceneActor::SpotLight(LightSettings { intensity: 0., ..light_settings }), probes.clone()),
            ("no-baked-diffuse", spot, Some(without(true))),
            ("no-room-reflections", spot, Some(without(false))),
        ]);
    }
    let room_edges = std::env::var_os("RUST3D_ROOM_EDGE_AUDIT").is_some();
    if room_edges {
        ensure!(setup.isolate_lighting && probes.is_some() && viewport.hardware_msaa_supported(),
            "Room edge audit needs isolated room lighting and 4x MSAA");
        variants.retain(|(name, _, _)| matches!(*name, "" | "no-baked-diffuse"));
    }
    let edge_controls = room_edges.then(|| variants.clone());
    for (name, live_spot, bake) in variants {
        let folder = output.join(name);
        fs::create_dir_all(&folder)?;
        viewport.set_scene_effects([(&live_spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.set_room_lighting(bake);
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            viewport.render(size, camera, &instances);
            viewport.read_linear_rgba(size, &mut staging, fs::File::create(folder.join(format!("{index:04}.rgba16f")))?)?;
        }
        eprintln!("Captured {name:?} ({count} frames)", count=frames.len());
    }
    if setup.compare_screen_space {
        // SDR display captures; raw scene-linear plates intentionally exclude
        // display effects. Hold lighting, exposure, geometry and camera fixed.
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        for (index,(frame,camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            let mut captures = Vec::new();
            for (name,ssr,gi,samples) in [
                ("off",0.,0.,1), ("ssr",0.6,0.,1), ("ssr-movie",0.6,0.,4),
                ("gi",0.,0.25,1), ("gi-movie",0.,0.25,4),
                ("off-movie",0.,0.,4),
            ] {
                viewport.display_grade.ssr=ssr;
                viewport.display_grade.gi=gi;
                if samples==1 { viewport.render(size,camera,&instances); }
                else { for i in 0..samples { viewport.render_movie_sample(size,camera,&instances,Some((i,samples))); }}
                let mut rgba=Vec::new();
                viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("{index:04}-{name}.rgba8")), &rgba)?;
                captures.push(rgba);
            }
            let changed=|a:usize,b:usize| captures[a].chunks_exact(4).zip(captures[b].chunks_exact(4))
                .filter(|(x,y)| x[..3].iter().zip(&y[..3]).any(|(u,v)|u.abs_diff(*v)>2)).count();
            let counts=[changed(0,1),changed(5,2),changed(0,3),changed(5,4)];
            eprintln!("Screen-space frame {index}: changed SSR/SSR export/GI/GI export pixels {counts:?}");
            ensure!(counts[2..].iter().all(|&n|n>0),"SSGI missing from display or movie");
            if setup.expect_ssr.unwrap_or(true) {
                ensure!(counts[..2].iter().all(|&n|n>0),"SSR missing from display or movie");
            } else {
                ensure!(captures[0]==captures[1] && captures[5]==captures[2],"Rough-only scene should not receive SSR");
            }
        }
        viewport.display_grade=DisplayGrade::default();
    }
    if setup.compare_spot_bounce {
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        for (index,(frame,camera)) in setup.frames.iter().zip(&frames).enumerate(){
            viewport.fov_deg=frame.fov_y_deg;
            let mut captures=Vec::new();
            for (name,strength,samples,full) in [("off",0.,1,false),("full",0.25,1,true),("on",0.25,1,false),
                ("off-movie",0.,4,false),("full-movie",0.25,4,true),("on-movie",0.25,4,false),
                ("dense",0.25,1,false),("dense-movie",0.25,4,false)]{
                viewport.display_grade.spot_bounce_dense_sources=name.starts_with("dense");
                viewport.display_grade.spot_bounce=strength;viewport.display_grade.spot_bounce_full_res=full;
                // Warm each mode (including upload/compilation), synchronize via
                // readback, then force another submission for wall-clock timing.
                if samples==1{viewport.render(size,camera,&instances);}
                else{for i in 0..samples{viewport.render_movie_sample(size,camera,&instances,Some((i,samples)));}}
                viewport.read_rgba(size,&mut staging,&mut Vec::new())?;
                viewport.last_grade=None;
                let now=Instant::now();
                if samples==1{viewport.render(size,camera,&instances);}
                else{for i in 0..samples{viewport.render_movie_sample(size,camera,&instances,Some((i,samples)));}}
                let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                let stats=viewport.target.spot.bvh.stats();
                eprintln!("Spot bounce capture {index} {name}: render plus readback {:.2}ms; BVH unique meshes/triangles/resident bytes {stats:?}, builds {}",now.elapsed().as_secs_f64()*1000.,viewport.target.spot.bvh.builds);
                fs::write(output.join(format!("{index:04}-spot-bounce-{name}.rgba8")),&rgba)?;
                captures.push(rgba);
            }
            let changed=|a:usize,b:usize|captures[a].chunks_exact(4).zip(captures[b].chunks_exact(4))
                .filter(|(x,y)|x[..3].iter().zip(&y[..3]).any(|(u,v)|u.abs_diff(*v)>2)).count();
            let counts=[changed(0,1),changed(0,2),changed(3,4),changed(3,5),changed(0,6),changed(3,7)];
            eprintln!("Spot bounce imported changed pixels preview full/half, movie full/half, dense preview/movie {counts:?}");
            if probes.is_some(){ensure!(captures[0]==captures[1]&&captures[0]==captures[2]&&captures[3]==captures[4]&&captures[3]==captures[5]&&captures[0]==captures[6]&&captures[3]==captures[7],"room bake must not double count spotlight bounce");}
            else{ensure!(counts.iter().all(|&n|n>0),"experimental spotlight bounce absent in imported view");}
        }
        if probes.is_none() {
            let first=&setup.frames[0];let last=&setup.frames[1];
            ensure!((first.fov_y_deg-last.fov_y_deg).abs()<0.0001,"fixed FOV required for spot bounce movement test");
            viewport.fov_deg=first.fov_y_deg;
            for (name,strength,full) in [("off",0.,false),("full",0.25,true),("half",0.25,false),("dense",0.25,false)]{
                viewport.display_grade.spot_bounce_dense_sources=name=="dense";
                viewport.display_grade.spot_bounce=strength;viewport.display_grade.spot_bounce_full_res=full;
                for index in 0..12 {
                    let t=index as f32/11.;
                    let camera=sample_camera(&Frame{eye:first.eye.lerp(last.eye,t),target:first.target.lerp(last.target,t),
                        up:first.up.lerp(last.up,t),fov_y_deg:first.fov_y_deg})?;
                    viewport.render(size,&camera,&instances);
                    let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                    fs::write(output.join(format!("motion-{index:04}-spot-{name}.rgba8")),&rgba)?;
                }
            }
        }
        viewport.display_grade=DisplayGrade::default();
    }
    if setup.compare_moving_taa {
        ensure!(setup.frames.len()>=2,"moving TAA requires two camera poses");
        viewport.msaa4=false;
        viewport.temporal_aa=true;
        viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let first=&setup.frames[0];
        let last=&setup.frames[1];
        ensure!((first.fov_y_deg-last.fov_y_deg).abs()<0.0001,"fixed FOV needed");
        viewport.fov_deg=first.fov_y_deg;
        let mut metrics=[0u64;2];
        let mut reuse=[0usize;2];
        for (i,moving) in [false,true].into_iter().enumerate() {
            viewport.reprojected_taa=moving;
            let mut images=Vec::new();
            for frame in 0..16 {
                let t=frame as f32/15.;
                let cam=sample_camera(&Frame{eye:first.eye.lerp(last.eye,t),target:first.target.lerp(last.target,t),
                    up:first.up.lerp(last.up,t),fov_y_deg:first.fov_y_deg})?;
                viewport.render(size,&cam,&instances);
                reuse[i]+=usize::from(viewport.camera_history.as_ref().is_some_and(|h|h.reused));
                let mut rgba=Vec::new();
                viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("motion-{frame:04}-{}.rgba8",if moving{"reprojected"}else{"stationary"})),&rgba)?;
                images.push(rgba);
            }
            for j in 4..images.len()-1 {
                metrics[i]+=images[j-1].iter().zip(&images[j]).zip(&images[j+1]).enumerate().filter(|(k,_)|k%4!=3)
                    .map(|(_,((&a,&b),&c))|(i32::from(a)-2*i32::from(b)+i32::from(c)).unsigned_abs() as u64).sum::<u64>();
            }
        }
        eprintln!("Imported moving TAA old/new second differences {metrics:?}; history reuse {reuse:?}");
        ensure!(metrics[0]>0 && reuse[1]>=12,"Imported motion did not exercise camera history (opaque scenes only)");
        viewport.temporal_aa=false;
        viewport.reprojected_taa=false;
    }
    if setup.compare_rigid_taa || setup.compare_deformed_taa {
        ensure!(!(setup.compare_rigid_taa && setup.compare_deformed_taa),"Choose rigid or deformed card test");
        // Independent moving geometric test card in front of the unchanged
        // imported environment. No artistic or lighting settings are refitted.
        viewport.msaa4=false;viewport.temporal_aa=true;
        viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let cam=frames[0];viewport.fov_deg=setup.frames[0].fov_y_deg;
        let (right,up,back)=cam.perspective_axes();
        let mut card=crate::mesh::Mesh::default();
        for i in 0..120 {
            let x=-0.26+i as f32*0.52/120.;
            let w=x+0.52/120.;
            let color=if i%2==0{[0.85;3]}else{[0.05;3]};
            card.vertices.extend([[x,-0.18,0.],[w,-0.18,0.],[w,0.18,0.],[x,-0.18,0.],[w,0.18,0.],[x,0.18,0.]]
                .map(|position|Vertex{position,normal:[0.,0.,1.],color}));
        }
        let card_base=viewport.upload(&card);
        let mut card=if setup.compare_deformed_taa {
            let data=crate::rig::GpuSkinData{rest:card.vertices.clone(),
                influences:card.vertices.iter().map(|v|crate::rig::GpuInfluence{
                    joints:[0,1,0,0],weights:if v.position[1]>0.{[0.,1.,0.,0.]}else{[1.,0.,0.,0.]}
                }).collect(),joints:2,morph_ranges:vec![[0,0];card.vertices.len()],morph_entries:Vec::new(),morph_deltas:Vec::new()};
            viewport.gpu_skin_variant(&card_base,&data).context("benchmark GPU skin")?
        }else{card_base};
        let joint=|x:f32|crate::rig::GpuJoint{
            point:Mat4::from_translation(Vec3::X*x).to_cols_array(),normal:Mat4::IDENTITY.to_cols_array()};
        let basis=Mat4::from_cols(right.extend(0.),up.extend(0.),back.extend(0.),(cam.eye()-back*1.2).extend(1.));
        let mut metrics=[0u64;2];let mut central=[0u64;2];let mut reuse=[0usize;2];let mut deformed=[0usize;2];
        for (i,moving) in [false,true].into_iter().enumerate(){
            viewport.reprojected_taa=moving;
            viewport.set_camera_taa_context(Some(0),Some(100+i as u32),Some(100));
            let mut images=Vec::new();
            for frame in 0..16{
                let shift=(frame as f32-8.)*0.002;
                let transform=if setup.compare_deformed_taa {
                    ensure!(viewport.skin_variant(&mut card,&[joint(-shift),joint(shift)],&[0.;crate::mouth::TOTAL_MORPHS]),"card palette");
                    basis
                }else{basis*Mat4::from_translation(Vec3::X*shift)*Mat4::from_rotation_z(frame as f32*0.001)};
                let mut scene=instances.to_vec();
                scene.push(Instance{mesh:&card,transform,selected:false});
                viewport.render(size,&cam,&scene);
                reuse[i]+=usize::from(viewport.camera_history.as_ref().is_some_and(|h|h.reused));
                deformed[i]+=viewport.camera_history.as_ref().map_or(0,|h|h.deformed_rows);
                let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("{}-{frame:04}-{}.rgba8",if setup.compare_deformed_taa{"deformed"}else{"rigid"},if moving{"reprojected"}else{"stationary"})),&rgba)?;
                images.push(rgba);
            }
            for j in 4..images.len()-1{
                for (k,((&a,&b),&c)) in images[j-1].iter().zip(&images[j]).zip(&images[j+1]).enumerate(){
                    if k%4==3{continue;}
                    let d=(i32::from(a)-2*i32::from(b)+i32::from(c)).unsigned_abs() as u64;
                    metrics[i]+=d;
                    let x=(k/4)%size[0] as usize;let y=k/4/size[0] as usize;
                    if x>size[0] as usize*2/5 && x<size[0] as usize*3/5 && y>size[1] as usize*2/5 && y<size[1] as usize*3/5 {central[i]+=d;}
                }
            }
        }
        eprintln!("Imported {} TAA full RGB second differences {metrics:?}, center {central:?}; reused {reuse:?}; deformed rows {deformed:?}",if setup.compare_deformed_taa{"deformed"}else{"rigid"});
        ensure!(reuse[1]==15 && central[0]>0 && central[1]<central[0] && metrics[1]<metrics[0],
            "Imported scene temporal test must improve both card and full frame");
        ensure!(deformed[1]==if setup.compare_deformed_taa{15}else{0},"Expected previous deformed geometry path");
        viewport.temporal_aa=false;viewport.reprojected_taa=false;
    }
    if setup.compare_reflection_taa {
        // A polished witness and striped emissive source in the unmodified
        // imported architecture. The source is independently animated.
        viewport.msaa4=false;viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let cam=frames[0];viewport.fov_deg=setup.frames[0].fov_y_deg;
        let target=Vec3::new(0.,0.45,-0.7);let d=Vec3::new(0.25,3.,4.)-target;
        let local=OrbitCamera{target,distance:d.length(),yaw:d.x.atan2(d.z),pitch:(d.y/d.length()).asin(),roll:0.};
        let basis=|c:OrbitCamera|{let (r,u,b)=c.perspective_axes();Mat4::from_cols(r.extend(0.),u.extend(0.),b.extend(0.),c.eye().extend(1.))};
        let map=basis(cam)*Mat4::from_scale(Vec3::splat(0.14))*basis(local).inverse();
        let quad=|corners:[[f32;3];4],normal,color|crate::mesh::Mesh{vertices:[0,1,2,0,2,3].map(|i|Vertex{position:corners[i],normal,color}).to_vec(),..Default::default()};
        let mut plane=quad([[-5.,0.,-5.],[-5.,0.,5.],[5.,0.,5.],[5.,0.,-5.]],[0.,1.,0.],[0.;3]);
        plane.uvs=vec![TexCoords::default();6];
        plane.primitives=vec![crate::mesh::Primitive{first:0,count:6,material:0}];
        plane.materials=vec![crate::mesh::Material{name:"SSR motion witness".into(),base_color:[1.;4],metallic:0.,roughness:0.07,
            clearcoat:[0.;2], transmission: 0., transmission_texture: None, volume: Default::default(),base_color_texture:None,metal_rough_texture:None,normal_texture:None,normal_scale:1.,uv_tiling:[1.;2],
            alpha_cutoff:None,alpha_blend:false,emissive:[0.;3],emissive_texture:None,occlusion_strength:0.,occlusion_texture:None,unlit:false}];
        let receiver=viewport.upload(&plane);
        let mut stripes=crate::mesh::Mesh::default();
        for i in 0..40{
            let x=-1.6+i as f32*0.08;let w=x+0.08;
            let stripe=quad([[x,0.3,-2.],[w,0.3,-2.],[w,1.8,-2.],[x,1.8,-2.]],[0.,0.,1.],if i%2==0{[1.,0.,0.]}else{[0.;3]});
            let first=stripes.vertices.len() as u32;stripes.vertices.extend(stripe.vertices);
            stripes.primitives.push(crate::mesh::Primitive{first,count:6,material:i%2});
        }
        stripes.uvs=vec![TexCoords::default();stripes.vertices.len()];
        for i in 0..2{let mut m=plane.materials[0].clone();m.unlit=true;m.base_color=if i==0{[1.,0.,0.,1.]}else{[0.,0.,0.,1.]};stripes.materials.push(m);}
        let source=viewport.upload(&stripes);
        let aspect=size[0] as f32/size[1] as f32;let config=viewport.view_config();
        let mut mask=Vec::new();
        for y in 1..size[1]-1{for x in 1..size[0]-1{
            let ndc=glam::Vec2::new(2.*(x as f32+0.5)/size[0] as f32-1.,1.-2.*(y as f32+0.5)/size[1] as f32);
            let (o,d)=local.ray_for(aspect,ndc,config);let t=-o.y/d.y;let p=o+d*t;
            let r=Vec3::new(d.x,-d.y,d.z);let travel=(-2.-p.z)/r.z;let hit=p+r*travel;
            let proj=local.matrix_for(aspect,config).project_point3(hit);let direct_t=(-2.-o.z)/d.z;let direct=o+d*direct_t;
            if t>0. && travel>0. && hit.y>0.58 && hit.y<1.52 && hit.x.abs()<0.75 && proj.x.abs()<0.85 && proj.y.abs()<0.85 &&
                !(direct_t>0. && direct_t<t && direct.x.abs()<1.6 && direct.y>0.3 && direct.y<1.8){mask.push(((y*size[0]+x)*4) as usize);}
        }}
        let mut clips=Vec::new();
        for mode in 0..3{
            viewport.temporal_aa=mode!=0;viewport.reprojected_taa=mode!=0;viewport.taa_reflection_rejection=mode==2;
            viewport.display_grade.ssr=1.;viewport.display_grade.ssr_max_roughness=0.8;
            viewport.set_camera_taa_context(Some(0),Some(500+mode as u32),Some(0));
            let mut images=Vec::new();let mut reused=0;
            for f in 0..16{
                let mut scene=instances.to_vec();scene.push(Instance{mesh:&receiver,transform:map,selected:false});
                scene.push(Instance{mesh:&source,transform:map*Mat4::from_translation(Vec3::X*((f as f32-7.5)*0.012)),selected:false});
                viewport.render(size,&cam,&scene);reused+=usize::from(viewport.camera_history.as_ref().is_some_and(|h|h.reused));
                let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("reflection-motion-{f:04}-{mode}.rgba8")),&rgba)?;images.push(rgba);
            }
            ensure!(reused==if mode==0{0}else{15},"reflection TAA history reuse");clips.push(images);
        }
        let mut err=[0u64;2];let mut variation=[0u64;3];
        for &k in &mask{for f in 1..16{for i in 0..2{err[i]+=u64::from(clips[0][f][k].abs_diff(clips[i+1][f][k]));}}
            for f in 1..15{for i in 0..3{variation[i]+=(i32::from(clips[i][f-1][k])-2*i32::from(clips[i][f][k])+i32::from(clips[i][f+1][k])).unsigned_abs() as u64;}}}
        eprintln!("Imported reflection motion pixels {}, error {err:?}, temporal second diff {variation:?}",mask.len());
        ensure!(mask.len()>100 && err[0]>1000 && err[1]*100<err[0]*40 && variation[2]*100<variation[0]*110,"reflection witness failed to preserve motion fidelity");
        ensure!(clips[0][0]==clips[2][0],"first reflected frame changed");
        // Existing legacy and reactive beauty must be identical if the
        // effect is absent, even while source geometry moves. Also compare
        // the linear readback when the effect is on (no display change).
        for strength in [0.,1.]{
            let mut sets=Vec::new();
            for mode in 0..2{
                viewport.display_grade.ssr=strength;viewport.taa_reflection_rejection=mode==1;
                viewport.set_camera_taa_context(Some(0),Some(600+mode as u32),Some(0));
                let mut images=Vec::new();
                for f in 0..4{
                    let mut scene=instances.to_vec();scene.push(Instance{mesh:&receiver,transform:map,selected:false});
                    scene.push(Instance{mesh:&source,transform:map*Mat4::from_translation(Vec3::X*(f as f32*0.012)),selected:false});
                    viewport.render(size,&cam,&scene);
                    let mut rgba=Vec::new();if strength==0.{viewport.read_rgba(size,&mut staging,&mut rgba)?;}else{viewport.read_linear_rgba(size,&mut None,&mut rgba)?;}images.push(rgba);
                }
                sets.push(images);
            }
            ensure!(sets[0]==sets[1],"reactive SSR altered unaffected {}",if strength==0.{"display"}else{"raw HDR"});
        }
        viewport.temporal_aa=false;viewport.reprojected_taa=false;viewport.display_grade=DisplayGrade::default();
    }
    if setup.compare_shadow_taa {
        // Move a small geometric blocker in the existing spotlight beam.
        // Environment, lights, camera, exposure and materials are unchanged.
        viewport.msaa4=false;viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let cam=frames[0];viewport.fov_deg=setup.frames[0].fov_y_deg;
        let (right,_,_)=cam.perspective_axes();
        let distance=setup.light.position.distance(setup.light.target);
        let radius=(distance*0.05).clamp(0.16,0.85);
        let blocker=crate::mesh::Mesh{vertices:[[-radius,-radius,0.],[radius,-radius,0.],[radius,radius,0.],[-radius,-radius,0.],[radius,radius,0.],[-radius,radius,0.]]
            .map(|position|Vertex{position,normal:[0.,0.,1.],color:[0.12;3]}).to_vec(),..Default::default()};
        let blocker=viewport.upload(&blocker);
        let centre=setup.light.position.lerp(setup.light.target,0.57);
        let rotation=Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z,-forward));
        let mut clips=Vec::new();
        let mut bounds=[size[0] as i32,size[1] as i32,0,0];
        let projection=cam.matrix_for(size[0] as f32/size[1] as f32,viewport.view_config());
        for mode in 0..3 {
            viewport.temporal_aa=mode!=0;viewport.reprojected_taa=mode!=0;viewport.taa_shadow_rejection=mode==2;
            viewport.set_camera_taa_context(Some(0),Some(200+mode as u32),Some(0));
            let mut images=Vec::new();let mut reuse=0;
            for frame in 0..20 {
                let shift=(frame as f32-9.)*radius*0.13;
                let transform=Mat4::from_translation(centre+right*shift)*rotation;
                let mut scene=instances.to_vec();
                scene.push(Instance{mesh:&blocker,transform,selected:false});
                if mode==0{
                    for x in [-radius,radius]{for y in [-radius,radius]{
                        let p=projection*transform*Vec3::new(x,y,0.).extend(1.);
                        if p.w>0.001{
                            let xy=p.truncate()/p.w;
                            let px=((xy.x*0.5+0.5)*size[0] as f32).round() as i32;
                            let py=((0.5-xy.y*0.5)*size[1] as f32).round() as i32;
                            bounds[0]=bounds[0].min(px-3);bounds[1]=bounds[1].min(py-3);
                            bounds[2]=bounds[2].max(px+3);bounds[3]=bounds[3].max(py+3);
                        }
                    }}
                }
                viewport.render(size,&cam,&scene);
                if let Some(h)=&viewport.camera_history{
                    reuse+=usize::from(h.reused);ensure!(h.shadow_track.is_some()==(mode==2),"Expected shadow signature mode");
                }
                let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("shadow-motion-{frame:04}-{}.rgba8",["direct","legacy","reactive"][mode])),&rgba)?;
                images.push(rgba);
            }
            ensure!(reuse==if mode==0{0}else{19},"Moving cast-shadow history reuse");
            clips.push(images);
        }
        // Exclude the entire blocker silhouette envelope from all frames.
        // The remaining pixels are unchanged scene geometry and lighting.
        ensure!(clips[0][0]==clips[2][0],"Signature beauty did not match direct first frame");
        let mut errors=[0u64;2];let mut changed=0usize;
        for f in 1..20{for y in 0..size[1] as i32{for x in 0..size[0] as i32{
            if x>=bounds[0]&&x<=bounds[2]&&y>=bounds[1]&&y<=bounds[3]{continue;}
            let k=((y*size[0] as i32+x)*4) as usize;
            if clips[0][f][k].abs_diff(clips[0][f-1][k])>8{changed+=1;}
            for i in 0..2{for c in 0..3{errors[i]+=u64::from(clips[0][f][k+c].abs_diff(clips[i+1][f][k+c]));}}
        }}}
        eprintln!("Imported cast-shadow receiver error {errors:?}; changed {changed}; excluded blocker bounds {bounds:?}");
        ensure!(changed>100 && errors[0]>0 && errors[1]<errors[0],"Shadow history must improve unchanged receiver pixels");
        viewport.temporal_aa=false;viewport.reprojected_taa=false;viewport.taa_shadow_rejection=true;
    }
    if let Some(controls) = edge_controls {
        // Use the same baked data, light, camera, 4x coverage and texture
        // evaluation. Only vary interpolation of the room lookup position.
        // Sample frequency is a diagnostic reference, not a shipping mode.
        drop(mesh);
        drop(viewport);
        let shader = include_str!("shaders/viewport.wgsl");
        let field = "@interpolate(perspective, centroid) room_world:";
        ensure!(shader.matches(field).count() == 1, "Missing room coordinate");
        for mode in ["center", "sample"] {
            let source = shader.replace(field, &format!("@interpolate(perspective, {mode}) room_world:"));
            let mut view = Viewport::capture_with_shader(&state, &source);
            view.show_grid = false;
            view.outdoor = false;
            view.screen_ambient_occlusion = false;
            view.msaa4 = true;
            view.temporal_aa = false;
            view.display_grade = DisplayGrade::default();
            view.near_clip = Some(setup.near_clip);
            view.far_clip = Some(setup.far_clip);
            let gpu_mesh = view.upload(&model);
            let draws = [Instance { mesh: &gpu_mesh, transform: Mat4::IDENTITY, selected: false }];
            for (name, light, bake) in &controls {
                let folder = output.join(mode).join(name);
                fs::create_dir_all(&folder)?;
                view.set_scene_effects([(light, pose), (&sky, Mat4::IDENTITY)]);
                view.apply_editor_show_flags(false, false, false, 0, 5);
                view.set_room_lighting(bake.clone());
                for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
                    view.fov_deg = frame.fov_y_deg;
                    view.render(size, camera, &draws);
                    ensure!(view.multisampled_target.is_some(), "MSAA disabled");
                    view.read_linear_rgba(size, &mut staging,
                        fs::File::create(folder.join(format!("{index:04}.rgba16f")))?)?;
                }
                eprintln!("Room edge audit: {mode} {name}");
            }
        }
    } else if setup.compare_spot_filter || setup.compare_soft_blockers {
        ensure!(!(setup.compare_spot_filter && setup.compare_soft_blockers), "Choose one shadow A/B");
        ensure!(if setup.compare_soft_blockers { setup.light.radius_m > 0. } else { setup.light.radius_m == 0. },
            "Soft blocker A/B requires positive source radius; hard filter A/B requires zero");

        let shader = include_str!("shaders/viewport.wgsl");
        let (toggle, variant) = if setup.compare_soft_blockers {
            ("FRACTIONAL_PCSS_BLOCKERS", "legacy-soft-blockers")
        } else { ("FRACTIONAL_SPOT_PCF", "legacy-spot-filter") };
        let old = shader.replace(&format!("const {toggle}: bool = true;"),
            &format!("const {toggle}: bool = false;"));
        ensure!(old != shader, "Missing spotlight filter toggle");
        // Drop current GPU resources before loading the identical scene again
        // so large imported scenes stay within the same memory budget.
        drop(mesh);
        drop(viewport);
        let mut viewport = Viewport::capture_with_shader(&state, &old);
        viewport.show_grid = false;
        viewport.outdoor = false;
        viewport.screen_ambient_occlusion = false;
        viewport.msaa4 = true;
        viewport.temporal_aa = false;
        viewport.display_grade = DisplayGrade::default();
        viewport.near_clip = Some(setup.near_clip);
        viewport.far_clip = Some(setup.far_clip);
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.set_room_lighting(probes);
        let mesh = viewport.upload(&model);
        let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
        let folder = output.join(variant);
        fs::create_dir_all(&folder)?;
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            viewport.render(size, camera, &instances);
            viewport.read_linear_rgba(size, &mut staging, fs::File::create(folder.join(format!("{index:04}.rgba16f")))?)?;
        }
        eprintln!("Captured {variant} ({} frames)", frames.len());
    }
    let maps = model.materials.iter().filter(|m| m.base_color_texture.is_some()).count();
    let normals = model.materials.iter().filter(|m| m.normal_texture.is_some()).count();
    fs::write(output.join("render.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "frames": frames.len(), "fps": setup.fps, "width": setup.width, "height": setup.height,
        "triangles": model.vertices.len() / 3, "materials": model.materials.len(),
        "base_color_maps": maps, "normal_maps": normals, "adapter": state.adapter.get_info().name,
        "capture_elapsed_s": start.elapsed().as_secs_f64(), "shadow_tier": "Cinematic",
        "aa": "4x MSAA", "motion_blur": false, "direct_light": "spot inverse square",
        "rust3d_inner_cone_deg": setup.light.spot_inner_cone_deg,
        "rust3d_relative_power": intensity,
        "source_power": setup.light.source_power,
        "rust3d_constant_fill": setup.world_strength.unwrap_or(0.16),
        "isolated_lighting": setup.isolate_lighting,
        "compare_visibility": setup.compare_visibility,
        "compare_spot_filter": setup.compare_spot_filter,
        "compare_soft_blockers": setup.compare_soft_blockers,
        "compare_extended_bounces": setup.compare_extended_bounces,
        "compare_reflection_depth": setup.compare_reflection_depth,
        "compare_screen_space": setup.compare_screen_space,
        "compare_spot_bounce": setup.compare_spot_bounce,
        "compare_moving_taa": setup.compare_moving_taa,
        "compare_rigid_taa": setup.compare_rigid_taa,
        "compare_deformed_taa": setup.compare_deformed_taa,
        "compare_shadow_taa": setup.compare_shadow_taa,
        "compare_reflection_taa": setup.compare_reflection_taa,
        "probe_visibility_disabled": setup.room_bake.as_ref().is_some_and(|r| r.disable_probe_visibility),
        "rust3d_spatial_diffuse": setup.room_bake.as_ref().is_some_and(|r| r.spatial_diffuse),
        "rust3d_baked_room_sky_strength": setup.room_bake.as_ref().map(|r| r.sky_strength),
        "notes": if setup.light.source_power {
            "Equivalent source power: W/(4pi²) in pi-scaled shader units, before cone masking and finite range."
        } else {
            "Legacy relative intensity W/(4pi), not photometric calibration."
        }
    }))?)?;
    Ok(())
}

/// Exercise the positive-radius limit on both projections without any
/// external asset or baked lighting. Work in metres, including clip planes.
#[test]
#[ignore = "native GPU: millimetre contact AO, flat surfaces and zero radius"]
fn macro_ambient_contacts() -> Result<()> {
    use crate::project::SceneActorKind;
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.temporal_aa = false;
    v.msaa4 = false;
    v.near_clip = Some(0.001);
    v.far_clip = Some(1.);
    let sky = SceneActorKind::SkyLight.settings();
    v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
    let panel = |r: f32| {
        v.upload(&Mesh {
            vertices: [
                [-r, -r, 0.],
                [r, -r, 0.],
                [r, r, 0.],
                [-r, -r, 0.],
                [r, r, 0.],
                [-r, r, 0.],
            ]
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [0.7; 3],
            })
            .to_vec(),
            ..Default::default()
        })
    };
    let floor = panel(0.05);
    let small = panel(0.003);
    let camera = OrbitCamera {
        target: Vec3::ZERO,
        distance: 0.075,
        yaw: 0.,
        pitch: 0.,
        roll: 0.,
    };
    for projection in [
        Projection::Perspective,
        Projection::CameraOrthographic { height_m: 0.062 },
    ] {
        v.projection = projection;
        let capture =
            |v: &mut Viewport, z: Option<f32>, radius: f32, movie: bool| -> Result<Vec<u8>> {
                let mut actors = vec![Instance {
                    mesh: &floor,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }];
                if let Some(z) = z {
                    actors.push(Instance {
                        mesh: &small,
                        transform: Mat4::from_translation(Vec3::Z * z),
                        selected: false,
                    });
                }
                v.screen_ambient_occlusion = radius >= 0.;
                v.display_grade.ao_radius = radius.max(0.);
                if movie {
                    v.render_movie_sample([128, 128], &camera, &actors, None);
                } else {
                    v.render([128, 128], &camera, &actors);
                }
                assert_eq!(v.post_preview_snapshot().unwrap().2, radius > 0.);
                let mut bytes = Vec::new();
                v.read_rgba([128, 128], &mut None, &mut bytes)?;
                Ok(bytes)
            };
        for z in [None, Some(0.015)] {
            assert!(capture(&mut v, z, -1., false)? == capture(&mut v, z, 0.01, false)?);
        }
        let near = Some(0.003);
        let off = capture(&mut v, near, -1., false)?;
        assert!(off == capture(&mut v, near, 0., false)?);
        let lit = capture(&mut v, near, 0.01, false)?;
        assert!(lit == capture(&mut v, near, 0.01, true)?);
        let changed = off
            .chunks_exact(4)
            .zip(lit.chunks_exact(4))
            .filter(|(a, b)| a[0] > b[0].saturating_add(2))
            .count();
        eprintln!("{projection:?} 3 mm gap / 10 mm AO: {changed} pixels");
        assert!((10..2048).contains(&changed));
    }
    Ok(())
}

/// Compare the AO-only signal in two poses of a GLB to a geometrically
/// identical miniature. Scaling camera and clip planes with the world
/// preserves sampling density and avoids confusing zoom with radius.
#[test]
#[ignore = "native GPU and external GLB + match JSON; see environment-lighting"]
fn native_ambient_scale_capture() -> Result<()> {
    lighting_scale_capture(false)
}

#[test]
#[ignore = "native GPU and external GLB + match JSON; see environment-lighting"]
fn native_contact_scale_capture() -> Result<()> {
    lighting_scale_capture(true)
}

fn lighting_scale_capture(contact: bool) -> Result<()> {
    let (label, shrink, baseline_var) = if contact {
        ("Contact", 25., "RUST3D_CONTACT_BASELINE_SHADER")
    } else {
        ("AO", 42., "RUST3D_AO_BASELINE_SHADER")
    };
    let path = std::env::var_os("RUST3D_CLASSROOM_MATCH").context("set RUST3D_CLASSROOM_MATCH")?;
    let setup: Match = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(setup.frames.len() >= 2, "two poses required");
    let glb = std::env::var_os("RUST3D_CLASSROOM_GLB").context("set RUST3D_CLASSROOM_GLB")?;
    let model = crate::import::load(&PathBuf::from(glb))?;
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("{label} scale adapter: {:?}", state.adapter.get_info());
    let sky = crate::project::SceneActorKind::SkyLight.settings();
    let mut view = Viewport::new_capture(&state);
    let mut baseline = std::env::var_os(baseline_var)
        .map(fs::read_to_string)
        .transpose()?
        .map(|s| Viewport::capture_with_shader(&state, &s));
    let size = [320, 180];
    let capture = |v: &mut Viewport| -> Result<Vec<Vec<u8>>> {
        v.temporal_aa = false;
        v.show_grid = false;
        v.msaa4 = true;
        v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
        let mesh = v.upload(&model);
        let mut result = vec![];
        for frame in &setup.frames[..2] {
            for factor in [1., 1. / shrink] {
                v.fov_deg = frame.fov_y_deg;
                v.near_clip = Some(setup.near_clip * factor);
                v.far_clip = Some(setup.far_clip * factor);
                v.display_grade.ao_radius = 0.42 * factor;
                let mut camera = sample_camera(frame)?;
                camera.target *= factor;
                camera.distance *= factor;
                let instances = [Instance {
                    mesh: &mesh,
                    transform: Mat4::from_scale(Vec3::splat(factor)),
                    selected: false,
                }];
                for enabled in [false, true] {
                    v.screen_ambient_occlusion = !contact && enabled;
                    if contact {
                        let SceneActor::DirectionalLight(mut settings) =
                            crate::project::SceneActorKind::DirectionalLight.settings()
                        else { unreachable!() };
                        settings.live_shadows = Some(false);
                        settings.contact_shadow_length = enabled.then_some(0.25 * factor);
                        settings.intensity = 1.5;
                        let key = SceneActor::DirectionalLight(settings);
                        let toward = Vec3::new(-0.6, 0.8, 0.35).normalize();
                        let pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, toward));
                        v.set_scene_effects([(&sky, Mat4::IDENTITY), (&key, pose)]);
                    }
                    v.render(size, &camera, &instances);
                    let mut pixels = vec![];
                    v.read_rgba(size, &mut None, &mut pixels)?;
                    result.push(pixels);
                }
            }
        }
        Ok(result)
    };
    let prior = baseline.as_mut().map(&capture).transpose()?;
    let frames = capture(&mut view)?;
    for (pose, group) in frames.chunks_exact(4).enumerate() {
        let signal = |off: &[u8], on: &[u8]| -> Vec<u8> {
            off.iter()
                .zip(on)
                .map(|(a, b)| a.saturating_sub(*b))
                .collect()
        };
        let sum = |a: &[u8]| a.iter().map(|x| u64::from(*x)).sum::<u64>();
        let full = signal(&group[0], &group[1]);
        let small = signal(&group[2], &group[3]);
        let error = full
            .iter()
            .zip(&small)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum::<u64>();
        eprintln!(
            "{label} pose {pose}: full {} miniature {} absolute difference {error}",
            sum(&full),
            sum(&small)
        );
        if let Some(old) = &prior {
            let previous = &old[4 * pose..4 * pose + 4];
            ensure!(previous[..3] == group[..3], "off or reference-radius {label} changed");
            eprintln!(
                "prior miniature {}",
                sum(&signal(&previous[2], &previous[3]))
            );
        }
        ensure!(
            sum(&full) > 1000 && error * 10 < sum(&full),
            "expected measurable scale-stable shading"
        );
    }
    Ok(())
}

// Compare the normal mip budget with a full pyramid from the same HDR samples.
// A bright shot at high quality also must not contaminate a darker cut.
#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_bloom_dirt_history() -> Result<()> {
    let root =
        PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("set RUST3D_LENS_SCENES")?);
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Bloom dirt: {:?}", state.adapter.get_info());
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.temporal_aa = false;
    v.msaa4 = true;
    v.screen_ambient_occlusion = false;
    let sky = crate::project::SceneActorKind::SkyLight.settings();
    v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
    let mut failed = 0;
    for (name, path) in [
        ("sponza", "sponza-direct"),
        ("playset", "spot-bounce-playset"),
    ] {
        let setup: Match = serde_json::from_slice(&fs::read(format!(
            "tools/environment-lighting/{path}.json"
        ))?)?;
        let model = crate::import::load(&root.join(format!("{name}.glb")))?;
        let mesh = v.upload(&model);
        let draw = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        v.near_clip = Some(setup.near_clip);
        v.far_clip = Some(setup.far_clip);
        v.fov_deg = setup.frames[0].fov_y_deg;
        let cameras = [
            sample_camera(&setup.frames[0])?,
            sample_camera(&setup.frames[1])?,
        ];
        let diff = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(l, r)| l[..3] != r[..3])
                .count()
        };
        for (height, taps, movie) in [
            (144, 4, false),
            (144, 8, true),
            (144, 16, false),
            (192, 24, true),
        ] {
            let size = [320, height];
            let mut capture = |quality: u8, dirt: f32, full: bool, dark: bool| -> Result<Vec<u8>> {
                v.exposure_ev = if dark { -12. } else { 2. };
                v.display_grade = DisplayGrade {
                    bloom: if quality == 0 { 0. } else { 0.8 },
                    bloom_threshold: if dark { 16. } else { 0.08 },
                    bloom_taps: quality,
                    lens_dirt: dirt,
                    ..Default::default()
                };
                v.bloom_filter.force_full_pyramid = full;
                v.last_grade = None;
                if movie {
                    for (i, camera) in cameras.iter().enumerate() {
                        v.render_movie_sample(size, camera, &draw, Some((i, 2)));
                    }
                } else {
                    v.render(size, &cameras[usize::from(dark)], &draw);
                }
                let mut bytes = vec![];
                v.read_rgba(size, &mut None, &mut bytes)?;
                Ok(bytes)
            };
            // Release prior levels before the first capture of each pair.
            capture(0, 0., false, false)?;
            let cold = capture(taps, 2., false, false)?;
            let reference = capture(taps, 2., true, false)?;
            let clean = capture(taps, 0., false, false)?;
            // Reset again: only real quality settings may prime this test.
            capture(0, 0., false, false)?;
            capture(24, 0., false, false)?;
            let cut = capture(taps, 2., false, true)?;
            let black = capture(taps, 0., true, true)?;
            let active = diff(&reference, &clean);
            let missing = diff(&cold, &reference);
            let stale = diff(&cut, &black);
            eprintln!("{name} height={height} taps={taps} movie={movie} active={active} mismatched={missing} stale={stale}");
            failed += usize::from(active < 100 || missing != 0 || stale != 0);
        }
    }
    ensure!(failed == 0, "{failed} bloom dirt cases failed");
    Ok(())
}

/// A radial warp must remap completed scene samples, not just the central RGB tap.
/// Keep the oracle independent of shader code, including pixel centres and gate bars.
#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_lens_registration_in_motion() -> Result<()> {
    let root =
        PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("set RUST3D_LENS_SCENES")?);
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Lens registration: {:?}", state.adapter.get_info());
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.temporal_aa = false;
    v.msaa4 = true;
    v.screen_ambient_occlusion = false;
    let size = [240, 144];
    let sky = crate::project::SceneActorKind::SkyLight.settings();
    v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
    let mut worst = 0;
    for (name, path, aspect, focus) in [
        ("sponza", "sponza-direct", 1.5, 7.0),
        ("playset", "spot-bounce-playset", 2.0, 2.3),
    ] {
        let setup: Match = serde_json::from_slice(&fs::read(format!(
            "tools/environment-lighting/{path}.json"
        ))?)?;
        let model = crate::import::load(&root.join(format!("{name}.glb")))?;
        let mesh = v.upload(&model);
        let draw = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        v.near_clip = Some(setup.near_clip);
        v.far_clip = Some(setup.far_clip);
        v.sensor_aspect = Some(aspect);
        let [ox, oy, w, h] = film_gate(size, v.sensor_aspect).map(|x| x as f64);
        let mut cameras = vec![];
        for frame in &setup.frames[..2] {
            cameras.push(sample_camera(frame)?);
        }
        v.fov_deg = setup.frames[0].fov_y_deg;
        let mut capture = |mode: usize, distortion: f32, effects: bool| -> Result<Vec<u8>> {
            v.focus_blur = effects.then_some(FocusBlur {
                focal_distance: focus,
                normalized_radius: 0.10,
            });
            v.display_grade = DisplayGrade {
                lens_distortion: distortion,
                bloom: 0.28,
                bloom_threshold: 0.08,
                gi: 0.35,
                ssr: 0.5,
                fxaa: true,
                outline: 0.25,
                ..DisplayGrade::default()
            };
            if mode == 2 {
                for (i, camera) in cameras.iter().enumerate() {
                    v.render_movie_sample(size, camera, &draw, Some((i, 2)));
                }
            } else {
                v.render(size, &cameras[mode], &draw);
            }
            let mut rgb = vec![];
            v.read_rgba(size, &mut None, &mut rgb)?;
            Ok(rgb)
        };
        for mode in 0..=2 {
            let base = capture(mode, 0., true)?;
            let sharp = capture(mode, 0., false)?;
            let active = base
                .chunks_exact(4)
                .zip(sharp.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            ensure!(active > 100, "{name}: no measurable focus signal");
            for k in [0.00025_f32, -0.12, 0.12] {
                let warped = capture(mode, k, true)?;
                let mut changed = 0;
                let mut peak = 0;
                let mut bars = 0;
                for (i, rgba) in warped.chunks_exact(4).enumerate() {
                    let x = (i % size[0] as usize) as f64 + 0.5 - ox;
                    let y = (i / size[0] as usize) as f64 + 0.5 - oy;
                    let inside = x >= 0. && y >= 0. && x < w && y < h;
                    let mut j = i;
                    if inside {
                        let dx = x - w * 0.5;
                        let dy = y - h * 0.5;
                        let r2 = 4. * ((dx / w).powi(2) + (dy / h).powi(2));
                        let sx = x + dx * r2 * f64::from(k);
                        let sy = y + dy * r2 * f64::from(k);
                        // Ignore nearest-texel ties subject to CPU/GPU rounding.
                        if (sx - sx.round()).abs() < 0.0001 || (sy - sy.round()).abs() < 0.0001 {
                            continue;
                        }
                        let col = ox + sx.floor().clamp(0., w - 1.);
                        let row = oy + sy.floor().clamp(0., h - 1.);
                        j = row as usize * size[0] as usize + col as usize;
                    }
                    let err = rgba[..3]
                        .iter()
                        .zip(&base[4 * j..])
                        .map(|(a, b)| a.abs_diff(*b))
                        .max()
                        .unwrap();
                    peak = peak.max(err);
                    if err > 1 {
                        changed += 1;
                    }
                    if !inside && err > 0 {
                        bars += 1;
                    }
                }
                eprintln!("{name} mode={mode} k={k} focus={active} mismatched={changed} peak={peak} bars={bars}");
                worst = worst.max(changed).max(bars);
            }
        }
    }
    ensure!(worst == 0, "wrong source texels or modified bars: {worst}");
    Ok(())
}

#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_small_defocus_ramp() -> Result<()> {
    check_defocus_ramp(false)
}

#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_large_defocus_ramp() -> Result<()> {
    check_defocus_ramp(true)
}

fn check_defocus_ramp(large: bool) -> Result<()> {
    let root =
        PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("set RUST3D_LENS_SCENES")?);
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Defocus ramp: {:?}", state.adapter.get_info());
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.temporal_aa = false;
    v.msaa4 = true;
    v.screen_ambient_occlusion = false;
    let size = [192, 108];
    let sky = crate::project::SceneActorKind::SkyLight.settings();
    v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
    let mut worst = 0_f64;
    for (name, path, focus) in [
        ("sponza", "sponza-direct", 0.60),
        ("playset", "spot-bounce-playset", 0.25),
    ] {
        let setup: Match = serde_json::from_slice(&fs::read(format!(
            "tools/environment-lighting/{path}.json"
        ))?)?;
        let model = crate::import::load(&root.join(format!("{name}.glb")))?;
        let mesh = v.upload(&model);
        let draw = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        v.near_clip = Some(setup.near_clip);
        v.far_clip = Some(setup.far_clip);
        let a = sample_camera(&setup.frames[0])?;
        let b = sample_camera(&setup.frames[1])?;
        v.fov_deg = setup.frames[0].fov_y_deg;
        for mode in ["edge", "fxaa", "shutter"] {
            if large && mode == "edge" {
                continue;
            }
            v.display_grade = DisplayGrade {
                edge_aa: mode == "edge",
                fxaa: mode == "fxaa",
                sharpen: if mode == "shutter" { 0. } else { 0.4 },
                ..DisplayGrade::default()
            };
            let mut capture = |radius: f32| -> Result<Vec<u8>> {
                v.focus_blur = (radius > 0.).then_some(FocusBlur {
                    focal_distance: focus,
                    normalized_radius: radius / size[1] as f32,
                });
                if mode == "shutter" {
                    // Repeat the same camera motion inside every exposure:
                    // only the lens setting should change between outputs.
                    v.render_movie_sample(size, &a, &draw, Some((0, 2)));
                    v.render_movie_sample(size, &b, &draw, Some((1, 2)));
                } else {
                    v.render(size, &a, &draw);
                }
                let mut rgb = vec![];
                v.read_rgba(size, &mut None, &mut rgb)?;
                Ok(rgb)
            };
            let delta = |x: &[u8], y: &[u8]| -> u64 {
                x.chunks_exact(4)
                    .zip(y.chunks_exact(4))
                    .flat_map(|(p, q)| (0..3).map(move |c| u64::from(p[c].abs_diff(q[c]))))
                    .sum()
            };
            let sharp = capture(0.)?;
            if large {
                // Probe three independent stretches of the lens sweep. A
                // smooth change can be large; count changes in *slope*,
                // not changes in brightness, to detect popping.
                let mut spikes = 0;
                let mut span = 0;
                for start in [1.5, 5.5, 11.5] {
                    let first = capture(start)?;
                    let mut prev = first.clone();
                    let mut mid = capture(start + 0.125)?;
                    for step in 2..=8 {
                        let next = capture(start + step as f32 * 0.125)?;
                        for i in (0..next.len()).step_by(4) {
                            if (i..i + 3).any(|j| {
                                (i16::from(prev[j]) + i16::from(next[j]) - 2 * i16::from(mid[j]))
                                    .abs()
                                    > 4
                            }) {
                                spikes += 1;
                            }
                        }
                        prev = mid;
                        mid = next;
                    }
                    span += delta(&first, &mid);
                }
                let full = capture(32.)?;
                let strength = delta(&sharp, &full);
                ensure!(
                    span > 5000 && strength > 5000,
                    "{name}/{mode}: no blur response"
                );
                let fraction = spikes as f64 / f64::from(21 * size[0] * size[1]);
                eprintln!("{name}/{mode}: spikes={spikes} fraction={fraction:.5} span={span} strength={strength}");
                worst = worst.max(fraction);
                continue;
            }
            let mut prev = capture(0.50)?;
            ensure!(prev == sharp, "{name}/{mode}: subthreshold image changed");
            let mut peak = 0;
            for step in 1..=20 {
                let next = capture(0.50 + step as f32 * 0.05)?;
                peak = peak.max(delta(&next, &prev));
                prev = next;
            }
            let total = delta(&prev, &sharp);
            ensure!(total > 5000, "{name}/{mode}: insufficient blur signal");
            let ratio = peak as f64 / total as f64;
            eprintln!("{name}/{mode}: peak={peak} endpoint={total} fraction={ratio:.4}");
            worst = worst.max(ratio);
        }
    }
    if large {
        ensure!(worst < 0.005, "large-defocus popping: {worst}");
    } else {
        ensure!(worst < 0.15, "abrupt small-defocus step: {worst}");
    }
    Ok(())
}

#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_chromatic_film_gate() -> Result<()> {
    // Independent CPU bilinear reference from the linear HDR source, not
    // from the already clipped, gamma-encoded output.
    let root =
        PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("set RUST3D_LENS_SCENES")?);
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Chromatic aberration: {:?}", state.adapter.get_info());
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.temporal_aa = false;
    v.msaa4 = true;
    v.screen_ambient_occlusion = false;
    let size = [241, 145];
    let sky = crate::project::SceneActorKind::SkyLight.settings();
    v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
    let mut failures = 0;
    for (name, path, aspect) in [
        ("sponza", "sponza-direct", 1.5),
        ("playset", "spot-bounce-playset", 2.0),
    ] {
        let setup: Match = serde_json::from_slice(&fs::read(format!(
            "tools/environment-lighting/{path}.json"
        ))?)?;
        let model = crate::import::load(&root.join(format!("{name}.glb")))?;
        let mesh = v.upload(&model);
        let draw = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        v.near_clip = Some(setup.near_clip);
        v.far_clip = Some(setup.far_clip);
        v.sensor_aspect = Some(aspect);
        let [ox, oy, w, h] = film_gate(size, v.sensor_aspect).map(f64::from);
        let cameras = [
            sample_camera(&setup.frames[0])?,
            sample_camera(&setup.frames[1])?,
        ];
        v.fov_deg = setup.frames[0].fov_y_deg;
        for mode in 0..=2 {
            let mut raw = vec![];
            let mut sharp = vec![];
            for strength in [0., 0.10, 0.60] {
                v.display_grade = DisplayGrade {
                    chromatic_aberration: strength,
                    chromatic_aberration_start: 0.45,
                    ..Default::default()
                };
                for i in 0..if mode == 2 { 2 } else { 1 } {
                    if mode == 2 {
                        v.render_movie_sample(size, &cameras[i], &draw, Some((i, 2)));
                    } else {
                        v.render(size, &cameras[mode], &draw);
                    }
                    if strength == 0. {
                        let mut bytes = vec![];
                        v.read_linear_rgba(size, &mut None, &mut bytes)?;
                        raw.push(
                            bytes
                                .chunks_exact(2)
                                .map(|p| {
                                    f64::from(crate::exr::f16_to_f32(u16::from_le_bytes([
                                        p[0], p[1],
                                    ])))
                                })
                                .collect::<Vec<_>>(),
                        );
                    }
                }
                let mut out = vec![];
                v.read_rgba(size, &mut None, &mut out)?;
                if strength == 0. {
                    sharp = out;
                    continue;
                }
                let mut changed = 0;
                let mut errors = 0;
                let mut protected = 0;
                for (i, p) in out.chunks_exact(4).enumerate() {
                    let base = &sharp[i * 4..][..4];
                    let x = (i % size[0] as usize) as f64;
                    let y = (i / size[0] as usize) as f64;
                    let dx = 2. * (x + 0.5 - ox) / w - 1.;
                    let dy = 2. * (y + 0.5 - oy) / h - 1.;
                    let t = ((dx.hypot(dy) - 0.45) / 0.55).clamp(0., 1.);
                    if dx.abs() >= 1. || dy.abs() >= 1. || t == 0. {
                        protected += usize::from(p != base);
                        continue;
                    }
                    changed += usize::from(p != base);
                    protected += usize::from(p[1] != base[1] || p[3] != base[3]);
                    for (c, sign) in [(0, 1.), (2, -1.)] {
                        let shift = sign * 4. * f64::from(strength) * t * t * (3. - 2. * t);
                        let u = (x + dx * shift).clamp(ox, ox + w - 1.);
                        let v = (y + dy * shift).clamp(oy, oy + h - 1.);
                        let tap = |i: f64, j: f64| {
                            let k = (j as usize * size[0] as usize + i as usize) * 4 + c;
                            raw.iter().map(|frame| frame[k]).sum::<f64>() / raw.len() as f64
                        };
                        let row =
                            |j| tap(u.floor(), j) * (1. - u.fract()) + tap(u.ceil(), j) * u.fract();
                        let a = (row(v.floor()) * (1. - v.fract()) + row(v.ceil()) * v.fract())
                            .clamp(0., 1.);
                        let srgb = if a <= 0.0031308 {
                            12.92 * a
                        } else {
                            1.055 * a.powf(1. / 2.4) - 0.055
                        };
                        errors += usize::from(p[c].abs_diff((255. * srgb).round() as u8) > 2);
                    }
                }
                eprintln!("{name} mode={mode} strength={strength} changed={changed} errors={errors} protected={protected}");
                failures += usize::from(changed < 100 || protected != 0 || errors > 10);
            }
        }
    }
    ensure!(
        failures == 0,
        "{failures} chromatic aberration cases failed"
    );
    Ok(())
}

/// Compare the local directional volume with identical surface shadows and
/// either no volume occlusion or a denser march of the same shadow map.
#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_shadowed_sun_fog() -> Result<()> {
    use crate::project::{FogSettings, SceneActorKind};
    let root =
        PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("set RUST3D_LENS_SCENES")?);
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Sun fog: {:?}", state.adapter.get_info());
    let source = include_str!("shaders/viewport.wgsl");
    // Disable refinement in the oracle so the two marches never share
    // the edge correction under test. Allow a literal old shader as well.
    let unrefined = source.replace(
        "SUN_FOG_EDGE_LIMIT: u32 = 4u",
        "SUN_FOG_EDGE_LIMIT: u32 = 0u",
    );
    let baseline = std::env::var_os("RUST3D_SUN_BASELINE_SHADER")
        .map(fs::read_to_string)
        .transpose()?;
    let coarse = baseline
        .as_deref()
        .filter(|s| s.contains("SUN_FOG_STEPS"))
        .unwrap_or(&unrefined);
    let dense = coarse.replace("SUN_FOG_STEPS: u32 = 24u", "SUN_FOG_STEPS: u32 = 192u");
    ensure!(source != unrefined && coarse != dense);
    let open = source.replace(
        "let visibility = fog_filtered_visibility(live_shadow_map, p);",
        "let visibility = 1.;",
    );
    ensure!(source != dense && source != open);
    let mut preview = Viewport::new(&state);
    let mut movie = Viewport::new_capture(&state);
    let mut reference = Viewport::capture_with_shader(&state, &dense);
    let mut clear = Viewport::capture_with_shader(&state, &open);
    let mut old = Viewport::capture_with_shader(&state, coarse);
    let mut legacy = baseline
        .as_deref()
        .filter(|s| !s.contains("SUN_FOG_STEPS"))
        .map(|s| Viewport::capture_with_shader(&state, s));
    let [w, h] = [384, 216];
    for (name, path, density, ortho_height) in [
        ("sponza", "sponza-direct", 0.08, 7.0),
        ("playset", "spot-bounce-playset", 0.35, 1.2),
    ] {
        let setup: Match = serde_json::from_slice(&fs::read(format!(
            "tools/environment-lighting/{path}.json"
        ))?)?;
        let model = crate::import::load(&root.join(format!("{name}.glb")))?;
        let mesh = movie.upload(&model);
        let draw = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        let toward = Vec3::new(0.55, 1., -0.35).normalize();
        let pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, toward));
        let sky = SceneActorKind::SkyLight.settings();
        const FRAMES: usize = 7;
        ensure!(setup.frames.len() >= 2);
        let [first, last] = [&setup.frames[0], &setup.frames[1]];
        let mut previous = [Vec::<i16>::new(), Vec::new()];
        let mut spatial = [0u64; 2];
        let mut temporal = [0u64; 2];
        let mut spikes = [0u64; 2];
        for i in 0..=FRAMES {
            // The last view is an orthographic cut, not a motion sample.
            let ortho = i == FRAMES;
            let t = if ortho {
                0.
            } else {
                i as f32 / (FRAMES - 1) as f32
            };
            let frame = Frame {
                eye: first.eye.lerp(last.eye, t),
                target: first.target.lerp(last.target, t),
                up: first.up,
                fov_y_deg: first.fov_y_deg,
            };
            let camera = sample_camera(&frame)?;
            let capture = |v: &mut Viewport,
                           gain: f32,
                           live: bool,
                           export: bool|
             -> Result<Vec<u8>> {
                v.near_clip = Some(setup.near_clip);
                v.far_clip = Some(setup.far_clip);
                v.fov_deg = frame.fov_y_deg;
                if ortho {
                    v.projection = Projection::CameraOrthographic {
                        height_m: ortho_height,
                    };
                } else {
                    v.projection = Projection::Perspective;
                }
                v.show_grid = false;
                v.msaa4 = true;
                v.temporal_aa = false;
                v.screen_ambient_occlusion = false;
                let SceneActor::DirectionalLight(mut settings) =
                    SceneActorKind::DirectionalLight.settings()
                else {
                    unreachable!()
                };
                settings.live_shadows = Some(live);
                settings.atmosphere_sun = false;
                settings.intensity = 3.;
                settings.color = [1., 0.75, 0.48];
                let sun = SceneActor::DirectionalLight(settings);
                let fog = SceneActor::HeightFog(FogSettings {
                    density,
                    falloff: 0.16,
                    color: [0.055, 0.065, 0.095],
                    sun_scattering: gain,
                    spotlight_scattering: 0.,
                });
                v.set_scene_effects([(&sun, pose), (&fog, Mat4::IDENTITY), (&sky, Mat4::IDENTITY)]);
                if export {
                    v.render_movie_sample([w, h], &camera, &draw, None);
                } else {
                    v.render([w, h], &camera, &draw);
                }
                let mut pixels = vec![];
                v.read_rgba([w, h], &mut None, &mut pixels)?;
                Ok(pixels)
            };
            let base = capture(&mut movie, 0., true, true)?;
            ensure!(
                base == capture(&mut old, 0., true, true)?,
                "zero gain changed"
            );
            if let Some(old) = &mut legacy {
                ensure!(
                    base == capture(old, 0., true, true)?,
                    "legacy fog changed: {name}/{i}"
                );
            }
            let lit = capture(&mut movie, 1.5, true, true)?;
            ensure!(
                lit == capture(&mut preview, 1.5, true, false)?,
                "preview mismatch: {name}/{i}"
            );
            let dense = capture(&mut reference, 1.5, true, true)?;
            let before = capture(&mut old, 1.5, true, true)?;
            if !ortho {
                // Compare signed frame differences to the dense path: a
                // stationary or blurred output must not win for changing less.
                for (k, image) in [&before, &lit].into_iter().enumerate() {
                    let residual: Vec<_> = image
                        .chunks_exact(4)
                        .zip(dense.chunks_exact(4))
                        .flat_map(|(a, b)| (0..3).map(move |c| i16::from(a[c]) - i16::from(b[c])))
                        .collect();
                    for (&a, &b) in residual.iter().zip(&previous[k]) {
                        let delta = a.abs_diff(b);
                        temporal[k] += u64::from(delta);
                        spikes[k] += u64::from(delta >= 4);
                    }
                    spatial[k] += residual
                        .iter()
                        .map(|x| u64::from(x.unsigned_abs()))
                        .sum::<u64>();
                    previous[k] = residual;
                }
            }
            let open = capture(&mut clear, 1.5, true, true)?;
            let error = |a: &[u8], b: &[u8]| -> f64 {
                a.iter()
                    .zip(b)
                    .map(|(x, y)| u64::from(x.abs_diff(*y)))
                    .sum::<u64>() as f64
                    / f64::from(w * h * 3)
            };
            let added = error(&lit, &base);
            let blocked = error(&open, &lit);
            let mae = error(&dense, &lit);
            eprintln!("{name}/{i} mean RGB codes: added {added:.4}, blocked {blocked:.4}, 192-step MAE {mae:.4}");
            if let Some(dir) = std::env::var_os("RUST3D_SUN_PROOF") {
                for (label, rgba) in [
                    ("off", &base),
                    ("on", &lit),
                    ("prior", &before),
                    ("open", &open),
                    ("dense", &dense),
                ] {
                    image::save_buffer(
                        PathBuf::from(&dir).join(format!("{name}-{i}-{label}.png")),
                        rgba,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    )?;
                }
            }
            ensure!(
                added > 0.5 && blocked > 0.01 && mae < 1.0,
                "missing or inaccurate sun fog"
            );
            if i == 0 {
                ensure!(
                    capture(&mut movie, 0., false, true)? == capture(&mut movie, 1.5, false, true)?,
                    "residual shaft without live map"
                );
            }
        }
        eprintln!("{name} unrefined → refined: absolute RGB error {spatial:?}, temporal error {temporal:?}, changes ≥4 levels off {spikes:?}");
        ensure!(
            spatial[1] < spatial[0] && temporal[1] < temporal[0] && spikes[1] < spikes[0],
            "sun edge correction did not improve {name}"
        );
    }
    Ok(())
}

// Independent linear-light oracle: threshold the entire image first, then
// reconstruct each ghost from that image. Do not average shutter inputs before
// the nonlinear brightness knee or include the film bars in the footprint.
fn flare_reference(
    bytes: &[u8],
    stride: usize,
    [ox, oy, w, h]: [f64; 4],
    grade: DisplayGrade,
) -> Vec<glam::DVec3> {
    use glam::{dvec2, dvec3, DVec3};
    let threshold = f64::from(grade.lens_flare_threshold);
    let smooth = |v: f64| {
        let t = v.clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let mut image = Vec::new();
    let mut bright = Vec::new();
    for p in bytes.chunks_exact(8) {
        let get =
            |i: usize| f64::from(crate::exr::f16_to_f32(u16::from_le_bytes([p[i], p[i + 1]])));
        let c = dvec3(get(0), get(2), get(4)).max(DVec3::ZERO);
        image.push(c);
        let l = c.dot(dvec3(0.2126, 0.7152, 0.0722));
        let excess = (l - threshold).max(0.);
        bright.push(
            c * (excess.min(8.) / l.max(1e-5)) * smooth(excess / (threshold * 0.4).max(0.15)),
        );
    }
    let tap = |x: f64, y: f64| {
        if x >= ox && x < ox + w && y >= oy && y < oy + h {
            bright[y as usize * stride + x as usize]
        } else {
            DVec3::ZERO
        }
    };
    let center = dvec2(ox + (w - 1.) * 0.5, oy + (h - 1.) * 0.5);
    for (axis, width, tint, weight) in [
        (-0.75_f64, 0.007, dvec3(0.58, 0.84, 1.), 0.055),
        (-0.38, 0.015, dvec3(1., 0.52, 0.28), 0.035),
        (0.54, 0.011, dvec3(0.45, 1., 0.71), 0.018),
    ] {
        let d = (h * width).round_ties_even().clamp(1., 20.);
        let filter = |x, y| {
            tap(x, y) * 0.36
                + (tap(x - d, y) + tap(x + d, y) + tap(x, y - d) + tap(x, y + d)) * 0.16
        };
        for (i, color) in image.iter_mut().enumerate() {
            let offset = (dvec2((i % stride) as f64, (i / stride) as f64) - center) / axis;
            let edge = (offset.abs() / dvec2(w, h)).max_element();
            if edge >= 0.5 {
                continue;
            }
            let q = center + offset;
            let row = |y| filter(q.x.floor(), y).lerp(filter(q.x.ceil(), y), q.x - q.x.floor());
            let rgb = row(q.y.floor()).lerp(row(q.y.ceil()), q.y - q.y.floor());
            *color +=
                rgb * tint * weight * smooth((0.5 - edge) / 0.08) * f64::from(grade.lens_flare);
        }
    }
    image
}

#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to pinned sponza.glb and playset.glb"]
fn native_flare_in_motion() -> Result<()> {
    let root =
        PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("set RUST3D_LENS_SCENES")?);
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Flare: {:?}", state.adapter.get_info());
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.exposure_ev = 3.;
    v.temporal_aa = false;
    v.msaa4 = true;
    v.screen_ambient_occlusion = false;
    let size = [241, 145];
    let sky = crate::project::SceneActorKind::SkyLight.settings();
    v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
    let mut failed = 0;
    for (name, path, aspect) in [
        ("sponza", "sponza-direct", 1.5),
        ("playset", "spot-bounce-playset", 2.),
    ] {
        let setup: Match = serde_json::from_slice(&fs::read(format!(
            "tools/environment-lighting/{path}.json"
        ))?)?;
        let model = crate::import::load(&root.join(format!("{name}.glb")))?;
        let mesh = v.upload(&model);
        let draw = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        v.near_clip = Some(setup.near_clip);
        v.far_clip = Some(setup.far_clip);
        v.sensor_aspect = Some(aspect);
        let gate = film_gate(size, v.sensor_aspect).map(f64::from);
        let [ox, oy, w, h] = gate;
        let cameras = [
            sample_camera(&setup.frames[0])?,
            sample_camera(&setup.frames[1])?,
        ];
        v.fov_deg = setup.frames[0].fov_y_deg;
        if std::env::var_os("RUST3D_PROFILE_FLARE").is_some() {
            profile_flare(&mut v, &cameras[0], &draw, name);
        }
        let mut previous = Vec::<i16>::new();
        for mode in 0..=2 {
            let mut expected = vec![glam::DVec3::ZERO; (size[0] * size[1]) as usize];
            let mut off = vec![];
            for strength in [0., 1.] {
                v.display_grade = DisplayGrade {
                    lens_flare: strength,
                    lens_flare_threshold: 0.5,
                    ..Default::default()
                };
                let count = if mode == 2 { 2 } else { 1 };
                for i in 0..count {
                    if mode == 2 {
                        v.render_movie_sample(size, &cameras[i], &draw, Some((i, 2)));
                    } else {
                        v.render(size, &cameras[mode], &draw);
                    }
                    if strength > 0. {
                        let mut raw = vec![];
                        v.read_linear_rgba(size, &mut None, &mut raw)?;
                        for (p, c) in expected.iter_mut().zip(flare_reference(
                            &raw,
                            size[0] as usize,
                            gate,
                            v.display_grade,
                        )) {
                            *p += c / count as f64;
                        }
                    }
                }
                let mut out = vec![];
                v.read_rgba(size, &mut None, &mut out)?;
                if strength == 0. {
                    off = out;
                    continue;
                }
                let (mut changed, mut bars, mut errors, mut peak, mut temporal) = (0, 0, 0, 0, 0);
                for (i, p) in out.chunks_exact(4).enumerate() {
                    let x = (i % size[0] as usize) as f64;
                    let y = (i / size[0] as usize) as f64;
                    if p != &off[i * 4..i * 4 + 4] {
                        changed += 1;
                        bars += usize::from(x < ox || y < oy || x >= ox + w || y >= oy + h);
                    }
                    for c in 0..3 {
                        let a = expected[i][c].clamp(0., 1.);
                        let srgb = if a <= 0.0031308 {
                            12.92 * a
                        } else {
                            1.055 * a.powf(1. / 2.4) - 0.055
                        };
                        let diff = i16::from(p[c]) - (255. * srgb).round() as i16;
                        errors += usize::from(diff.abs() > 2);
                        peak = peak.max(diff.abs());
                        if mode == 0 {
                            previous.push(diff);
                        }
                        if mode == 1 {
                            temporal += usize::from((diff - previous[i * 3 + c]).abs() > 2);
                        }
                    }
                }
                eprintln!("{name} mode={mode} changed={changed} bars={bars} errors={errors} peak={peak} delta_errors={temporal}");
                failed += usize::from(changed < 100 || bars != 0 || errors > 10 || temporal > 10);
            }
        }
    }
    ensure!(failed == 0, "{failed} flare cases failed");
    Ok(())
}

// Optional, not an FPS assertion. Replay the same real display pass in batches
// with a GPU fence on each side, excluding geometry, compilation and readback.
fn profile_flare(v: &mut Viewport, camera: &OrbitCamera, draw: &[Instance<'_>], name: &str) {
    const SIZE: [u32; 2] = [1920, 1080];
    const BATCH: usize = 8;
    let mut times = [Vec::new(), Vec::new()];
    for round in 0..11 {
        for mode in [round % 2, 1 - round % 2] {
            v.display_grade = DisplayGrade {
                lens_flare: mode as f32,
                lens_flare_threshold: 0.5,
                ..Default::default()
            };
            v.render(SIZE, camera, draw);
            let device = &v.state.device;
            let mut encoder = device.create_command_encoder(&Default::default());
            let bloom = v.bloom_filter.encode(
                device,
                &mut encoder,
                SIZE,
                &v.target.hdr_view,
                &v.grade_buffer,
                SIZE[1] as f32,
                0,
            );
            for _ in 0..BATCH {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("profile SDR lens pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &v.target.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&v.grade_pipeline);
                pass.set_bind_group(0, &v.target.grade_group, &[]);
                pass.set_bind_group(1, &v.aces_lut_group, &[]);
                pass.set_bind_group(2, bloom, &[]);
                pass.draw(0..3, 0..1);
            }
            let commands = encoder.finish();
            let _ = device.poll(wgpu::Maintain::Wait);
            let start = Instant::now();
            v.state.queue.submit([commands]);
            let _ = device.poll(wgpu::Maintain::Wait);
            let ms = start.elapsed().as_secs_f64() * 1000. / BATCH as f64;
            if round >= 2 {
                times[mode].push(ms);
            }
        }
    }
    for (mode, mut ms) in times.into_iter().enumerate() {
        ms.sort_by(f64::total_cmp);
        eprintln!("{name} flare={mode} 1080p display pass, ms incl. submit/wait: median {:.3}, sorted {ms:.3?}",ms[ms.len()/2]);
    }
}
