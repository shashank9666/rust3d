//! Native image regression, not a comparison of shadow matrices. The sensor
//! moves every frame. Reproject the *same points on the slope* into each
//! capture so perspective and material variation do not masquerade as crawl.
use super::*;
use crate::project::{LightSettings, SceneActor};

const SIZE: [u32; 2] = [960, 540];
const FRAMES: usize = 48;
const STEP: f32 = 0.005; // metres along the sloped receiver
const RAIL_CENTRE: f32 = 1.20 * 0.80; // height * horizontal / vertical sun direction

fn unit_box() -> Mesh {
    let mut mesh = Mesh::default();
    for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
        for side in [-1., 1.] {
            let n = u.cross(v) * side;
            let a = u * side;
            for p in [-a - v, a - v, a + v, -a - v, a + v, -a + v] {
                mesh.vertices.push(Vertex {
                    position: ((n + p) * 0.5).to_array(),
                    normal: n.to_array(),
                    color: [0.23, 0.32, 0.42],
                });
            }
        }
    }
    mesh
}

fn camera(frame: usize) -> OrbitCamera {
    let t = frame as f32 / (FRAMES - 1) as f32;
    OrbitCamera {
        target: Vec3::new(0.10 + 0.30 * t, 0.30, 0.40),
        distance: 12.3 + t, // Cross the 16 -> 18 m sun map fit boundary.
        yaw: -0.22 + 0.44 * t,
        pitch: 0.91,
        roll: 0.,
    }
}

// Green display codes at the box, thin crossbar and unobstructed ground.
// Nine sections per profile average subpixel triangle-edge coverage; sample
// the green channel bilinearly at pixel centres, not the nearest pixel.
fn profiles(rgba: &[u8], to_clip: Mat4) -> [Vec<f32>; 3] {
    let [w, h] = SIZE;
    let green = |x: usize, y: usize| rgba[4 * (y * w as usize + x) + 1] as f32;
    let sample = |x: f32, z: f32| {
        let p = to_clip.project_point3(Vec3::new(x, 0., z));
        let x = (0.5 + p.x * 0.5) * w as f32 - 0.5;
        let y = (0.5 - p.y * 0.5) * h as f32 - 0.5;
        assert!(
            x >= 0. && y >= 0. && x < (w - 1) as f32 && y < (h - 1) as f32,
            "shadow probe outside frame: {x}, {y}"
        );
        let (i, j) = (x as usize, y as usize);
        let row = |j| green(i, j) * (1. - x.fract()) + green(i + 1, j) * x.fract();
        row(j) * (1. - y.fract()) + row(j + 1) * y.fract()
    };
    [-1.1, 0.55, -0.25].map(|x| {
        (0..=360)
            .map(|i| {
                (-4..=4)
                    .map(|offset| sample(x + offset as f32 * 0.024, i as f32 * STEP))
                    .sum::<f32>()
                    / 9.
            })
            .collect()
    })
}

#[test]
#[ignore = "requires native wgpu; set RUST3D_SHADOW_MOTION_DIR to a fresh folder for all frames"]
fn moving_slope_box_and_rail_shadows() -> anyhow::Result<()> {
    let gpu = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Moving shadow adapter: {:?}", gpu.adapter.get_info());
    let root = std::env::var_os("RUST3D_SHADOW_MOTION_DIR").map(std::path::PathBuf::from);
    if let Some(path) = &root {
        std::fs::create_dir(path)?;
    }
    let mut view = Viewport::new_capture(&gpu);
    view.fov_deg = 16.;
    view.show_grid = false;
    view.near_clip = Some(0.1);
    view.far_clip = Some(80.);
    let slope = Mat4::from_rotation_z(0.20);
    let ground = view.upload_landscape(
        &Mesh {
            vertices: [
                [-20., -20.],
                [-20., 20.],
                [20., 20.],
                [-20., -20.],
                [20., 20.],
                [20., -20.],
            ]
            .map(|[x, z]| Vertex {
                position: [x, 0., z],
                normal: [0., 1., 0.],
                color: [0.52; 3],
            })
            .into(),
            ..Default::default()
        },
        false,
    );
    let cube = view.upload(&unit_box());
    let block = |centre: [f32; 3], dimensions: [f32; 3]| Instance {
        mesh: &cube,
        selected: false,
        transform: slope
            * Mat4::from_translation(centre.into())
            * Mat4::from_scale(dimensions.into()),
    };
    let instances = [
        Instance {
            mesh: &ground,
            selected: false,
            transform: slope,
        },
        block([-1.1, 0.70, 0.], [1.2, 1.4, 1.]),
        block([1.1, 1.20, 0.], [2.26, 0.060, 0.060]),
        block([0., 0.585, 0.], [0.060, 1.17, 0.060]),
        block([1.1, 0.585, 0.], [0.060, 1.17, 0.060]),
        block([2.2, 0.585, 0.], [0.060, 1.17, 0.060]),
    ];
    let sun = SceneActor::DirectionalLight(LightSettings {
        color: [1.; 3],
        intensity: 1.40,
        range: 25.,
        cone_deg: 45.,
        width: 1.,
        height: 1.,
        atmosphere_sun: false,
        live_shadows: Some(true),
        shadow_source_size: Some(3.0),
        contact_shadow_length: Some(0.30),
        temperature_kelvin: None,
        spot_inner_cone_deg: None,
        inverse_square_falloff: false,
    });
    let light = slope
        * Mat4::from_quat(glam::Quat::from_rotation_arc(
            Vec3::Z,
            Vec3::new(0., 1., -0.80).normalize(),
        ));
    let mut lit = Vec::new();
    let mut staging = None;
    let mut rgba = Vec::new();
    let mut report = String::from(
        "frame,radius_m,box_umbra,contact_ratio,rail_peak,rail_centre_mm,clear_error\n",
    );
    let mut centres = Vec::new();
    let mut min_umbra = f32::INFINITY;
    let mut min_contact = f32::INFINITY;
    let mut min_rail = f32::INFINITY;
    let mut max_acne = 0_f32;
    // Separate contiguous sweeps preserve normal shadow cache behaviour.
    for tier in [1, 5] {
        view.set_scene_effects([(&sun, light)]);
        view.apply_editor_show_flags(false, false, false, 0, tier);
        for frame in 0..FRAMES {
            let cam = camera(frame);
            view.render(SIZE, &cam, &instances);
            rgba.clear();
            view.read_rgba(SIZE, &mut staging, &mut rgba)?;
            let matrix = cam.matrix_for(SIZE[0] as f32 / SIZE[1] as f32, view.view_config());
            let current = profiles(&rgba, matrix * slope);
            if tier == 1 {
                lit.push(current);
                continue;
            }
            assert_eq!(view.live_sun_map_edge(), 2048);
            if let Some(path) = &root {
                image::save_buffer(
                    path.join(format!("shadow-{frame:03}.png")),
                    &rgba,
                    SIZE[0],
                    SIZE[1],
                    image::ColorType::Rgba8,
                )?;
            }
            let delta = |line: usize, i: usize| lit[frame][line][i] - current[line][i];
            let umbra = delta(0, 200); // 1.00 m, inside the box shadow
            let contact = delta(0, 104) / umbra.max(1.); // 20 mm from its base
            let acne = (0..=360).map(|i| delta(2, i)).fold(0., f32::max);
            let mut weight = 0.;
            let mut moment = 0.;
            let mut peak = 0_f32;
            for i in 140..=240 {
                let darkening = delta(1, i).max(0.);
                peak = peak.max(darkening);
                weight += darkening;
                moment += darkening * STEP * i as f32;
            }
            let centre = moment / weight.max(1.);
            centres.push(centre);
            min_umbra = min_umbra.min(umbra);
            min_contact = min_contact.min(contact);
            min_rail = min_rail.min(peak);
            max_acne = max_acne.max(acne);
            report.push_str(&format!(
                "{frame},{},{umbra:.2},{contact:.3},{peak:.2},{:.2},{acne:.2}\n",
                live_sun_radius(cam.distance),
                centre * 1000.
            ));
        }
    }
    if let Some(path) = &root {
        std::fs::write(path.join("profiles.csv"), report)?;
    }
    let drift = centres
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0., f32::max);
    let error = centres
        .iter()
        .map(|z| (z - RAIL_CENTRE).abs())
        .fold(0., f32::max);
    eprintln!(
        "{FRAMES} frames, 960x540: min box {min_umbra:.1}, contact {min_contact:.3}, \
        min rail {min_rail:.1}, max clear loss {max_acne:.1} codes, adjacent drift {:.2} mm, \
        max rail offset {:.2} mm",
        drift * 1000.,
        error * 1000.
    );
    // Catch missing maps, detached contacts, acne and a jump larger than one
    // world shadow texel (including the fit transition). Geometric offset is
    // reported separately from motion so a constant bias cannot hide as drift.
    assert!(
        min_umbra > 32. && min_rail > 20.,
        "lost a box or railing shadow"
    );
    assert!(min_contact >= 0.5, "detached shadow at the box base");
    assert!(max_acne <= 4., "shadow acne on the unobstructed slope");
    assert!(
        drift <= 36. / 2048.,
        "railing shadow moved more than one map texel"
    );
    assert!(
        error <= 36. / 2048.,
        "stationary receiver offset displaced the railing shadow by more than a map texel"
    );
    Ok(())
}

#[test]
#[ignore = "requires native wgpu; compares a moving camera crossing a soft sun penumbra"]
fn cinematic_soft_sun_filter_smooths_camera_motion() -> anyhow::Result<()> {
    const SIZE: [u32; 2] = [256, 144];
    const FRAMES: usize = 33;
    let gpu = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Moving soft sun adapter: {:?}", gpu.adapter.get_info());
    let shader = include_str!("shaders/viewport.wgsl");
    let old_shader = shader.replace(
        "const FRACTIONAL_SOFT_SUN_PCF: bool = true;",
        "const FRACTIONAL_SOFT_SUN_PCF: bool = false;",
    );
    assert_ne!(shader, old_shader);
    let mut before = Viewport::capture_with_shader(&gpu, &old_shader);
    let mut after = Viewport::new_capture(&gpu);

    let sun = SceneActor::DirectionalLight(LightSettings {
        color: [1.; 3],
        intensity: 1.4,
        range: 25.,
        cone_deg: 45.,
        width: 1.,
        height: 1.,
        atmosphere_sun: false,
        live_shadows: Some(true),
        shadow_source_size: Some(5.8),
        contact_shadow_length: None,
        temperature_kelvin: None,
        spot_inner_cone_deg: None,
        inverse_square_falloff: false,
    });
    let direction = Vec3::new(0.25, 0.67, 0.70).normalize();
    let pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, direction));
    let cube = after.upload(&unit_box());
    let instances = [
        Instance {
            mesh: &cube,
            selected: false,
            transform: Mat4::from_translation(Vec3::new(0., 0., -0.025))
                * Mat4::from_scale(Vec3::new(6., 6., 0.05)),
        },
        Instance {
            mesh: &cube,
            selected: false,
            transform: Mat4::from_translation(direction * 1.05)
                * Mat4::from_scale(Vec3::new(0.90, 0.70, 0.06)),
        },
    ];
    let capture = |view: &mut Viewport, tier: u8, count: usize| -> anyhow::Result<Vec<u8>> {
        view.show_grid = false;
        view.fov_deg = 20.;
        view.near_clip = Some(0.1);
        view.far_clip = Some(80.);
        view.set_scene_effects([(&sun, pose)]);
        view.apply_editor_show_flags(false, false, false, 0, tier);
        let mut staging = None;
        let mut rgba = Vec::new();
        let mut series = Vec::with_capacity(count);
        for frame in 0..count {
            let t = frame as f32 / (FRAMES - 1) as f32;
            let camera = OrbitCamera {
                target: Vec3::new(0.32 + 0.26 * t, 0., 0.),
                distance: 4.,
                yaw: 0.,
                pitch: 0.,
                roll: 0.,
            };
            view.render(SIZE, &camera, &instances);
            rgba.clear();
            view.read_rgba(SIZE, &mut staging, &mut rgba)?;
            let i = ((SIZE[1] / 2) * SIZE[0] + SIZE[0] / 2) as usize * 4;
            series.push(rgba[i + 1]);
        }
        Ok(series)
    };

    assert_eq!(capture(&mut before, 4, FRAMES)?, capture(&mut after, 4, FRAMES)?,
        "standard live sun shadow quality must not change");
    let old = capture(&mut before, 5, FRAMES)?;
    let new = capture(&mut after, 5, FRAMES)?;
    assert_eq!(before.live_sun_map_edge(), after.live_sun_map_edge());
    assert_eq!(after.live_sun_map_edge(), 2048);
    assert_eq!(old.first(), new.first(), "dark interior must survive");
    assert_eq!(old.last(), new.last(), "unshadowed exterior must survive");
    assert!(new[FRAMES - 1] > new[0] + 30, "camera must cross a genuine cast shadow");
    let distinct = |codes: &[u8]| codes.iter().copied()
        .collect::<std::collections::BTreeSet<_>>().len();
    let largest_step = |codes: &[u8]| codes.windows(2)
        .map(|w| w[0].abs_diff(w[1])).max().unwrap_or(0);
    eprintln!("Soft sun edge scan: old {old:?}; cinematic {new:?}");
    eprintln!(
        "Soft sun moving sample, nonzero source: {} to {} distinct codes, largest step {} to {}",
        distinct(&old), distinct(&new), largest_step(&old), largest_step(&new),
    );
    assert!(distinct(&new) > distinct(&old), "fractional edge must yield more intermediate levels");
    assert!(largest_step(&new) < largest_step(&old), "fractional edge must reduce peak adjacent change");
    Ok(())
}

#[test]
#[ignore = "requires native wgpu; compares a moving camera across two overlapping soft shadows"]
fn cinematic_fractional_blockers_smooth_mixed_depth_penumbra() -> anyhow::Result<()> {
    const SIZE: [u32; 2] = [256, 144];
    const FRAMES: usize = 121;
    let gpu = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Moving soft sun adapter: {:?}", gpu.adapter.get_info());
    let shader = include_str!("shaders/viewport.wgsl");
    let old_shader = shader.replace(
        "const FRACTIONAL_PCSS_BLOCKERS: bool = true;",
        "const FRACTIONAL_PCSS_BLOCKERS: bool = false;",
    );
    assert_ne!(shader, old_shader);
    let mut before = Viewport::capture_with_shader(&gpu, &old_shader);
    let mut after = Viewport::new_capture(&gpu);

    let sun = SceneActor::DirectionalLight(LightSettings {
        color: [1.; 3],
        intensity: 1.4,
        range: 25.,
        cone_deg: 45.,
        width: 1.,
        height: 1.,
        atmosphere_sun: false,
        live_shadows: Some(true),
        shadow_source_size: Some(5.8),
        contact_shadow_length: None,
        temperature_kelvin: None,
        spot_inner_cone_deg: None,
        inverse_square_falloff: false,
    });
    let direction = Vec3::new(0.25, 0.67, 0.70).normalize();
    let pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, direction));
    let cube = after.upload(&unit_box());
    let instances = [
        Instance {
            mesh: &cube,
            selected: false,
            transform: Mat4::from_translation(Vec3::new(0., 0., -0.025))
                * Mat4::from_scale(Vec3::new(6., 6., 0.05)),
        },
        Instance {
            mesh: &cube,
            selected: false,
            transform: Mat4::from_translation(direction * 1.05)
                * Mat4::from_scale(Vec3::new(0.90, 0.70, 0.06)),
        },
        Instance {
            mesh: &cube,
            selected: false,
            transform: Mat4::from_translation(direction * 2.1 + Vec3::X * 0.50)
                * Mat4::from_scale(Vec3::new(0.48, 0.70, 0.06)),
        },
    ];
    let capture = |view: &mut Viewport, tier: u8, count: usize| -> anyhow::Result<Vec<u8>> {
        view.show_grid = false;
        view.fov_deg = 20.;
        view.near_clip = Some(0.1);
        view.far_clip = Some(80.);
        view.set_scene_effects([(&sun, pose)]);
        view.apply_editor_show_flags(false, false, false, 0, tier);
        let mut staging = None;
        let mut rgba = Vec::new();
        let mut series = Vec::with_capacity(count);
        for frame in 0..count {
            let t = frame as f32 / (FRAMES - 1) as f32;
            let camera = OrbitCamera {
                target: Vec3::new(-0.25 + 1.30 * t, 0., 0.),
                distance: 4.,
                yaw: 0.,
                pitch: 0.,
                roll: 0.,
            };
            view.render(SIZE, &camera, &instances);
            rgba.clear();
            view.read_rgba(SIZE, &mut staging, &mut rgba)?;
            let i = ((SIZE[1] / 2) * SIZE[0] + SIZE[0] / 2) as usize * 4;
            series.push(rgba[i + 1]);
        }
        Ok(series)
    };

    let low_old = capture(&mut before, 4, FRAMES)?;
    let low_new = capture(&mut after, 4, FRAMES)?;
    assert_eq!(low_old, low_new, "lower shadow tiers must be unchanged");
    // Warm both variants above, and measure complete synchronized captures.
    let start = std::time::Instant::now();
    let old = capture(&mut before, 5, FRAMES)?;
    let old_elapsed = start.elapsed();
    let start = std::time::Instant::now();
    let new = capture(&mut after, 5, FRAMES)?;
    let new_elapsed = start.elapsed();
    let max_step = |codes: &[u8]| codes.windows(2)
        .map(|w| w[0].abs_diff(w[1])).max().unwrap_or(0);
    let roughness = |codes: &[u8]| codes.windows(3)
        .map(|w| (i32::from(w[0]) - 2*i32::from(w[1]) + i32::from(w[2])).unsigned_abs())
        .sum::<u32>();
    eprintln!("Mixed depth scan old {old:?} new {new:?}");
    eprintln!("Mixed blocker A/B: max step {} -> {}; second difference sum {} -> {}; synchronized capture {:.2}s -> {:.2}s",
        max_step(&old), max_step(&new), roughness(&old), roughness(&new),
        old_elapsed.as_secs_f32(), new_elapsed.as_secs_f32());
    assert_eq!(old.first(), new.first(), "full shadow remains");
    assert_eq!(old.last(), new.last(), "lit exterior remains");
    assert!(new[FRAMES-1] > new[0] + 30, "cross a cast shadow");
    assert!(max_step(&new) <= max_step(&old), "peak jump regressed");
    assert!(roughness(&new) < roughness(&old), "mixed-depth changes must be smoother");
    Ok(())
}
