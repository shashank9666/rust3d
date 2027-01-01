use super::*;
use crate::{
    mesh::{Mesh, Primitive, TexCoords, Vertex},
    project::{LightSettings, SceneActor},
    viewport::{Instance, OrbitCamera, Viewport},
};
use glam::Mat4;
use std::sync::Arc;
const SIZE: [u32; 2] = [640, 360];
const CENTRES: [Vec3; 2] = [Vec3::new(-2.15, 1.5, 0.), Vec3::new(2.15, 1.5, 0.)];

fn quad(centre: Vec3, u: Vec3, v: Vec3, color: Vec3) -> impl Iterator<Item = Vertex> {
    let normal = u.cross(v).normalize();
    [-u - v, u - v, u + v, -u - v, u + v, -u + v]
        .into_iter()
        .map(move |p| Vertex {
            position: (centre + p).to_array(),
            normal: normal.to_array(),
            color: color.to_array(),
        })
}

fn shell() -> (Mesh, [Bounds; 2]) {
    let mut shell = Mesh::default();
    let neutral = Vec3::splat(0.20);
    for c in CENTRES {
        for (normal, u, v, d) in [
            (Vec3::Y, Vec3::X * 2., -Vec3::Z * 2., 1.5),
            (-Vec3::Y, Vec3::X * 2., Vec3::Z * 2., 1.5),
            (Vec3::X, Vec3::Y * 1.5, Vec3::Z * 2., 2.),
            (-Vec3::X, Vec3::Y * 1.5, -Vec3::Z * 2., 2.),
            (Vec3::Z, Vec3::Y * 1.5, -Vec3::X * 2., 2.),
            (-Vec3::Z, Vec3::Y * 1.5, Vec3::X * 2., 2.),
        ] {
            shell.vertices.extend(quad(c - normal * d, u, v, neutral));
        }
    }
    shell.vertices.extend(quad(
        Vec3::new(CENTRES[0].x + 0.50, 1.48, -1.985),
        Vec3::X * 0.40,
        Vec3::Y * 0.78,
        Vec3::new(0.93, 0.01, 0.015),
    ));
    (
        shell,
        CENTRES.map(|centre| Bounds {
            centre,
            half: Vec3::new(2., 1.5, 2.),
        }),
    )
}

fn key() -> (LightSettings, Mat4) {
    (
        LightSettings {
            intensity: 9.,
            color: [1.; 3],
            range: 12.,
            cone_deg: 55.,
            width: 1.,
            height: 1.,
            atmosphere_sun: false,
            live_shadows: Some(false),
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        },
        Mat4::from_translation(Vec3::new(CENTRES[0].x + 0.46, 1.6, -1.35)),
    )
}

fn bake_fixture(shell: &Mesh, bounds: &[Bounds; 2]) -> Result<ProbeSet> {
    let (l, m) = key();
    let light = Light::from_actor(SceneActor::PointLight(l), m).unwrap();
    let set = bake(
        bounds,
        &[MeshInput {
            mesh: shell,
            world: Mat4::IDENTITY,
            tint: Vec3::ONE,
        }],
        &[light],
    )?;
    let [a, b] = set.probes.as_slice() else {
        unreachable!()
    };
    assert!(
        a.sh[0][0] > 0.2 && a.sh[0][0] > a.sh[0][1] * 1.05,
        "lit room lost color bleed {:?}",
        a.sh[0]
    );
    assert!(
        b.sh.iter().flatten().all(|&f| f == 0.),
        "direct rays leaked across a solid partition: {:?}",
        b.sh[0]
    );
    assert!(b
        .mips
        .iter()
        .flat_map(|(_, texels)| texels.chunks_exact(4))
        .all(|rgba| rgba[..3] == [0, 0, 0]));
    Ok(set)
}

#[test]
fn static_aabb_bake_occludes_an_in_range_light_across_the_partition() -> Result<()> {
    let (mesh, bounds) = shell();
    bake_fixture(&mesh, &bounds)?;
    Ok(())
}

fn one_bounce(shell: &Mesh, bounds: &[Bounds; 2]) -> Result<ProbeSet> {
    let (l, m) = key();
    let light = Light::from_actor(SceneActor::PointLight(l), m).unwrap();
    trace::bake_without_secondary_rays(
        bounds,
        &[MeshInput {
            mesh: shell,
            world: Mat4::IDENTITY,
            tint: Vec3::ONE,
        }],
        &[light],
    )
}

#[test]
fn secondary_bounce_adds_colored_energy_without_crossing_the_partition() -> Result<()> {
    let (mesh, bounds) = shell();
    let baseline = one_bounce(&mesh, &bounds)?;
    let baked = bake_fixture(&mesh, &bounds)?;
    let before = baseline.probes[0].sh[0];
    let after = baked.probes[0].sh[0];
    let red = after[0] - before[0];
    let green = after[1] - before[1];
    assert!(
        red > 0.02 && green > 0. && red > green * 1.05,
        "secondary bounce lost red color bleeding: before {before:?}, after {after:?}"
    );
    assert_eq!(baseline.probes[1].sh, baked.probes[1].sh);
    assert_eq!(baseline.probes[1].mips, baked.probes[1].mips);
    eprintln!("Probe DC before {before:?}, after {after:?}");
    Ok(())
}

fn pad(centre: Vec3, metal: f32, roughness: f32) -> Result<Mesh> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
    let mut m = crate::import::load(&path)?.materials.remove(0);
    m.base_color = [0.74, 0.74, 0.74, 1.];
    m.metallic = metal;
    m.roughness = roughness;
    m.clearcoat = [0., 0.];
    m.base_color_texture = None;
    m.metal_rough_texture = None;
    m.normal_texture = None;
    m.emissive = [0.; 3];
    m.emissive_texture = None;
    m.occlusion_texture = None;
    m.alpha_blend = false;
    m.alpha_cutoff = None;
    m.unlit = false;
    Ok(Mesh {
        vertices: quad(centre, Vec3::X * 0.58, -Vec3::Z * 0.58, Vec3::ONE).collect(),
        uvs: vec![TexCoords::default(); 6],
        materials: vec![m],
        primitives: vec![Primitive {
            first: 0,
            count: 6,
            material: 0,
        }],
        ..Default::default()
    })
}

fn camera(c: Vec3) -> OrbitCamera {
    let target = Vec3::new(c.x + 0.44, 0.06, 0.22);
    let eye = Vec3::new(c.x + 0.46, 1.57, 1.82);
    let delta = eye - target;
    OrbitCamera {
        target,
        distance: delta.length(),
        yaw: delta.x.atan2(delta.z),
        pitch: (delta.y / delta.length()).asin(),
        roll: 0.,
    }
}

fn region(rgba: &[u8], clip: Mat4, centre: Vec3) -> [f32; 4] {
    let mut mean = [0.; 3];
    let mut chroma = [f32::INFINITY, f32::NEG_INFINITY];
    let [w, h] = SIZE;
    for x in -9..=9 {
        for z in -9..=9 {
            let p = clip.project_point3(centre + Vec3::new(x as f32 * 0.045, 0., z as f32 * 0.045));
            let x = ((p.x * 0.5 + 0.5) * w as f32) as usize;
            let y = ((0.5 - p.y * 0.5) * h as f32) as usize;
            assert!(x < w as usize && y < h as usize);
            let pixel = &rgba[(y * w as usize + x) * 4..][..3];
            for i in 0..3 {
                mean[i] += f32::from(pixel[i]);
            }
            let signal = f32::from(pixel[0]) - f32::from(pixel[1]);
            chroma[0] = chroma[0].min(signal);
            chroma[1] = chroma[1].max(signal);
        }
    }
    [
        mean[0] / 361.,
        mean[1] / 361.,
        mean[2] / 361.,
        chroma[1] - chroma[0],
    ]
}

#[test]
#[ignore = "requires a native adapter; validates CPU room bake and GPU diffuse/specular response"]
fn two_room_native_bounce_and_rough_reflection() -> Result<()> {
    let gpu =
        crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Room lighting adapter: {:?}", gpu.adapter.get_info());
    let (shell, bounds) = shell();
    let set = Arc::new(bake_fixture(&shell, &bounds)?);
    let one_bounce = Arc::new(one_bounce(&shell, &bounds)?);
    let root = std::env::var_os("RUST3D_ROOM_LIGHT_QA").map(std::path::PathBuf::from);
    if let Some(path) = &root {
        std::fs::create_dir(path)?;
    }
    let mut view = Viewport::new_capture(&gpu);
    view.show_grid = false;
    view.near_clip = Some(0.05);
    view.far_clip = Some(25.);
    view.fov_deg = 50.;
    // Isolate indirect illumination in the render; the CPU bake used a real
    // source whose range reaches both rooms but is blocked by the partition.
    let (key, pose) = key();
    let runtime_key = SceneActor::PointLight(LightSettings {
        intensity: 0.,
        ..key
    });
    view.set_scene_effects([(&runtime_key, pose)]);
    view.apply_editor_show_flags(false, false, false, 0, 1);
    let shell = view.upload(&shell);
    let centres = CENTRES.map(|p| Vec3::new(p.x + 0.44, 0.018, 0.22));
    let mat = [
        view.upload(&pad(centres[0], 0., 0.7)?),
        view.upload(&pad(centres[1], 0., 0.7)?),
    ];
    let smooth = view.upload(&pad(centres[0], 1., 0.07)?);
    let rough = view.upload(&pad(centres[0], 1., 0.78)?);
    let instance = |mesh| Instance {
        mesh,
        transform: Mat4::IDENTITY,
        selected: false,
    };
    let mut staging = None;
    let mut capture =
        |view: &mut Viewport, tag: &str, room: usize, object| -> Result<([f32; 4], usize)> {
            let cam = camera(CENTRES[room]);
            view.render(SIZE, &cam, &[instance(&shell), instance(object)]);
            let mut rgba = Vec::new();
            view.read_rgba(SIZE, &mut staging, &mut rgba)?;
            if let Some(path) = &root {
                image::save_buffer(
                    path.join(format!("{tag}.png")),
                    &rgba,
                    SIZE[0],
                    SIZE[1],
                    image::ColorType::Rgba8,
                )?;
            }
            let nonblack = rgba
                .chunks_exact(4)
                .filter(|px| px[..3].iter().any(|&v| v > 1))
                .count();
            Ok((
                region(
                    &rgba,
                    cam.matrix_for(SIZE[0] as f32 / SIZE[1] as f32, view.view_config()),
                    centres[room],
                ),
                nonblack,
            ))
        };
    let (off, _) = capture(&mut view, "01 matte no room bake", 0, &mat[0])?;
    let (closed_off, clear_pixels) = capture(&mut view, "04 closed no room bake", 1, &mat[1])?;
    view.set_room_lighting(Some(one_bounce));
    let (before, _) = capture(&mut view, "01b matte one bounce", 0, &mat[0])?;
    view.set_room_lighting(Some(set.clone()));
    let (lit, _) = capture(&mut view, "02 matte color bounce", 0, &mat[0])?;
    eprintln!("Matte pad: one bounce {before:?}, two bounces {lit:?}");
    assert!(
        lit[0] > before[0] + 1. && lit[1] > before[1],
        "second bounce did not add measurable energy to the matte pad"
    );
    let (closed, boundary_pixels) = capture(&mut view, "05 closed room bake", 1, &mat[1])?;
    let (mirror, _) = capture(&mut view, "03a smooth local reflection", 0, &smooth)?;
    let (blurred, _) = capture(&mut view, "03b rough local reflection", 0, &rough)?;
    eprintln!("Room RGB mean + red-green range: unbaked {off:?}, bounce {lit:?}, closed unbaked {closed_off:?}, closed baked {closed:?}, smooth {mirror:?}, rough {blurred:?}");
    assert!(
        lit[0] > off[0] + 10. && lit[0] > lit[1] + 5.,
        "no colored diffuse bounce"
    );
    assert!(
        closed[..3].iter().all(|&v| v <= 1.),
        "closed room must not sample the lit probe"
    );
    assert!(
        mirror[0] > mirror[1] + 5. && blurred[0] > blurred[1] + 1. && blurred[3] < mirror[3] * 0.8,
        "room-colored reflection did not broaden with roughness"
    );
    // The camera is fully inside the closed box. All six walls are exactly
    // coincident with its probe bounds, including walls seen at steep angles.
    // Before allowing a small numerical tolerance, 8,055 of these pixels were
    // incorrectly colored by the global ambient even though the pad passed.
    assert_eq!(clear_pixels, (SIZE[0] * SIZE[1]) as usize);
    eprintln!("Exact-boundary closed room: {boundary_pixels} unexpected lit pixels");
    assert_eq!(
        boundary_pixels, 0,
        "world interpolation leaked fallback across room faces"
    );

    // Isolate the tolerance: an orthographic card crosses the closed room's
    // min-X face. Just outside by 0.25 mm is intentionally covered, but 2 mm
    // outside must still show the original global ambient.
    let plane = Vec3::new(bounds[1].min().x, 1.5, 0.);
    let card = view.upload(&Mesh {
        vertices: quad(plane, Vec3::X * 0.12, Vec3::Y * 0.07, Vec3::splat(0.20)).collect(),
        ..Default::default()
    });
    view.projection = crate::viewport::Projection::Front;
    let cam = OrbitCamera {
        target: plane,
        distance: 0.12,
        yaw: 0.,
        pitch: 0.,
        roll: 0.,
    };
    view.render(SIZE, &cam, &[instance(&card)]);
    let mut rgba = Vec::new();
    view.read_rgba(SIZE, &mut staging, &mut rgba)?;
    let clip = cam.matrix_for(SIZE[0] as f32 / SIZE[1] as f32, view.view_config());
    let check = |offset: f32| {
        let p = clip.project_point3(plane + Vec3::X * offset);
        let x = ((p.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
        let y = ((0.5 - p.y * 0.5) * SIZE[1] as f32) as usize;
        rgba[(y * SIZE[0] as usize + x) * 4 + 1]
    };
    let exterior = check(-0.002);
    let margin = check(-0.00025);
    let interior = check(0.002);
    eprintln!("Probe-edge tolerance green codes (2 mm out, 0.25 mm out, 2 mm in): {exterior}/{margin}/{interior}");
    assert!(
        exterior > 10 && margin <= 1 && interior <= 1,
        "probe tolerance did not retain the local/exterior split"
    );
    if view.hardware_msaa_supported() {
        // The card ends exactly at the room boundary. Centre the camera
        // just outside it, so the middle pixel covers the card but its
        // centre would see the exterior. A black backing isolates the edge.
        let size = [97, 65];
        let mut eye = OrbitCamera { target: plane, distance: 1.8, ..cam };
        let clip = eye.matrix_for(size[0] as f32 / size[1] as f32, view.view_config());
        let pitch = 2. / (size[0] as f32 *
            (clip.project_point3(plane + Vec3::X).x - clip.project_point3(plane).x).abs());
        eye.target.x -= pitch * 0.2;
        assert!(plane.x - eye.target.x > 0.0005);
        let panels = view.upload(&Mesh {
            vertices: quad(plane - Vec3::Z * 0.1, Vec3::X, Vec3::Y, Vec3::ZERO)
                .chain(quad(plane + Vec3::X * 0.5, Vec3::X * 0.5, Vec3::Y, Vec3::splat(0.5)))
                .collect(),
            ..Default::default()
        });
        let mut read = |msaa, lighting| -> Result<f32> {
            view.msaa4 = msaa;
            view.set_room_lighting(lighting);
            view.render(size, &eye, &[instance(&panels)]);
            let mut bytes = Vec::new();
            view.read_linear_rgba(size, &mut None, &mut bytes)?;
            let at = (size[0] * size[1] / 2) as usize * 8;
            Ok(crate::exr::f16_to_f32(u16::from_le_bytes([bytes[at], bytes[at + 1]])))
        };
        let outside = read(false, None)?;
        let partial = read(true, None)?;
        let inside = read(true, Some(set.clone()))?;
        eprintln!("Room boundary 1x backing / 4x open / 4x sealed: {outside}/{partial}/{inside}");
        assert!(outside < 0.001 && partial > 0.002, "missing partial-coverage witness");
        assert!(inside < 0.001, "MSAA read exterior lighting outside the card");
    }
    eprintln!("Room-only cube payload {} bytes; two resident probes, one filtered cube lookup per surface lobe.",
        set.probes.len()*BYTES_PER_CUBE);
    Ok(())
}

/// The right room's roof deliberately lies beyond the configured probe bounds.
fn skylight_shell() -> (Mesh, [Bounds; 2]) {
    let (mut mesh, mut bounds) = shell();
    mesh.vertices.drain(6..12); // remove only the left roof
    bounds[1].half.y -= 0.14;
    // Ceiling is outside the right capture volume, but still blocks sky.
    (mesh, bounds)
}

#[test]
fn room_skylight_bounces_through_opening_but_respects_external_blockers() -> Result<()> {
    let (mut shell, bounds) = skylight_shell();
    let sky = Vec3::new(0.60, 1.1, 2.0);
    let bake = |mesh: &Mesh, colors: &[Vec3]| {
        bake_with_sky(&bounds, &[MeshInput { mesh, world: Mat4::IDENTITY, tint: Vec3::ONE }],
            &[], colors)
    };
    let is_dark = |probe: &Probe| {
        probe.sh.iter().flatten().all(|&v| v == 0.) &&
            probe.mips.iter().flat_map(|(_, texels)| texels.chunks_exact(4))
                .all(|rgba| rgba[..3] == [0, 0, 0])
    };
    let disabled = bake(&shell, &[Vec3::ZERO, sky])?;
    assert!(disabled.probes.iter().all(is_dark));
    let enabled = bake(&shell, &[sky, sky])?;
    assert!(is_dark(&enabled.probes[1]), "a roof just outside the bounds must block skylight");
    let open = &enabled.probes[0];
    assert!(open.sh[0][2] > 0.3 && open.sh[0][2] > 2. * open.sh[0][0], "open sky DC {:?}", open.sh[0]);
    // WebGPU cube layer -Y: these primary rays hit the floor, not the sky.
    // Positive RGB at the center proves reflected sky, not just a visible aperture.
    let floor = (3 * EDGE * EDGE + EDGE / 2 * EDGE + EDGE / 2) as usize * 4;
    let rgb = &open.mips[0].1[floor..floor + 3];
    eprintln!("Baked floor RGB16F bit patterns: {rgb:?}");
    assert!(rgb[2] > rgb[0] && rgb[0] > 0);
    // Cap the window from OUTSIDE the room, not by changing the probe.
    shell.vertices.extend(quad(
        CENTRES[0] + Vec3::Y * 1.5, Vec3::X * 2., Vec3::Z * 2., Vec3::splat(0.2),
    ));
    let mut sealed_bounds = bounds;
    sealed_bounds[0].half.y -= 0.14;
    let sealed = bake_with_sky(&sealed_bounds, &[MeshInput {
        mesh: &shell, world: Mat4::IDENTITY, tint: Vec3::ONE,
    }], &[], &[sky, sky])?;
    assert!(sealed.probes.iter().all(is_dark));
    Ok(())
}

fn spatial_fixture() -> Result<(ProbeSet, ProbeSet)> {
    let (shell, bounds) = shell();
    let inputs = [MeshInput { mesh: &shell, world: Mat4::IDENTITY, tint: Vec3::ONE }];
    let (mut light, _) = key();
    light.intensity = 14.;
    light.range = 3.6;
    let pose = Mat4::from_translation(CENTRES[0] + Vec3::new(-1.3, -0.1, -1.1));
    let local = Light::from_actor(SceneActor::PointLight(light), pose).unwrap();
    let legacy = bake(&bounds, &inputs, &[local])?;
    let local = Light::from_actor(SceneActor::PointLight(light), pose).unwrap();
    let spatial = bake_configured(&bounds, &inputs, &[local], &[], &[true, true],
        &[], &[], &[], &[true, false])?;
    assert!(spatial.probes[0].visibility.is_some());
    assert!(spatial.probes[1].visibility.is_none());
    assert!(spatial.probes[1].sample_origins.is_some());
    Ok((legacy, spatial))
}

#[test]
fn spatial_room_bake_varies_diffuse_without_changing_reflection_cubes() -> Result<()> {
    let (legacy, mut spatial) = spatial_fixture()?;
    let spatial_coeffs = spatial.probes[0].spatial.as_ref().unwrap();
    let avg_x = |side: usize| (side..8).step_by(2).map(|i| spatial_coeffs[i][0][0]).sum::<f32>() / 4.;
    eprintln!("Spatial diffuse DC near/far: {:.5} / {:.5}", avg_x(0), avg_x(1));
    assert!(avg_x(0) > 1.2 * avg_x(1) && avg_x(0) > 0.02);
    for (before, after) in legacy.probes.iter().zip(&spatial.probes) {
        assert_eq!(before.sh, after.sh);
        assert_eq!(before.mips, after.mips);
    }
    assert!(spatial.probes[1].spatial.as_ref().unwrap().iter()
        .flatten().flatten().all(|v| *v == 0.));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("spatial.re5cache");
    spatial.save(&path, 5)?;
    let bytes = std::fs::read(&path)?;
    assert_eq!(&bytes[..8], FINE_MAGIC);
    let opened = ProbeSet::load(&path, 5)?.unwrap();
    assert!(ProbeSet::load(&path, 6).is_err());
    for (a, b) in spatial.probes.iter().zip(&opened.probes) {
        assert_eq!(a.spatial, b.spatial);
        assert_eq!(a.sample_origins, b.sample_origins);
        assert_eq!(a.visibility, b.visibility);
        assert_eq!(a.mips, b.mips);
    }
    spatial.probes[1].visibility = spatial.probes[0].visibility.clone();
    // Mixed sizes round-trip without resampling old masks or shifting
    // the second probe's header. All-legacy sets still emit V4.
    for i in 0..2 {
        spatial.probes[i].visibility = Some(vec![[0x12345678; 4]; VIS_BYTES / 16].into_boxed_slice());
        spatial.save(&path, 5)?;
        let magic = if i == 0 { FINE_MAGIC } else { VISIBILITY_MAGIC };
        assert_eq!(&std::fs::read(&path)?[..8], magic);
        let restored = ProbeSet::load(&path, 5)?.unwrap();
        for (a, b) in spatial.probes.iter().zip(&restored.probes) {
            assert_eq!(a.visibility, b.visibility);
            assert_eq!(a.mips, b.mips);
        }
    }
    spatial.probes[1].visibility = Some(vec![[0; 4]; 33].into_boxed_slice());
    assert!(spatial.save(&path, 5).is_err());
    assert!(ProbeSet::load(&path, 5).is_ok());

    // Prior cache version still loads and keeps the exact same origins/SH.
    for p in &mut spatial.probes { p.visibility = None; }
    spatial.save(&path, 5)?;
    assert_eq!(&std::fs::read(&path)?[..8], b"R3DRL003");
    let prior = ProbeSet::load(&path, 5)?.unwrap();
    for (a, b) in spatial.probes.iter().zip(&prior.probes) {
        assert_eq!(a.spatial, b.spatial);
        assert_eq!(a.sample_origins, b.sample_origins);
        assert!(b.visibility.is_none());
    }
    Ok(())
}

#[test]
#[ignore = "requires native wgpu to compare the same receiver with one and eight samples"]
fn native_spatial_room_bounce_varies_smoothly_and_stays_local() -> Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let (mut legacy, mut spatial) = spatial_fixture()?;
    // Remove specular from this measurement only: production keeps the same
    // reflection cubemap in both modes.
    for probe in legacy.probes.iter_mut().chain(&mut spatial.probes) {
        for (_, texels) in &mut probe.mips {
            texels.fill(0);
        }
    }
    let mut view = Viewport::new_capture(&gpu);
    view.show_grid = false;
    let (key, pose) = key();
    let disabled = SceneActor::PointLight(LightSettings { intensity: 0., ..key });
    view.set_scene_effects([(&disabled, pose)]);
    let floor = view.upload(&Mesh {
        vertices: quad(Vec3::new(CENTRES[0].x, 0.02, 0.), Vec3::X * 1.9,
            -Vec3::Z, Vec3::splat(0.65)).collect(),
        ..Default::default()
    });
    let camera = OrbitCamera {
        target: Vec3::new(CENTRES[0].x, 0.02, 0.), distance: 5.8,
        yaw: 0., pitch: 0.78, roll: 0.,
    };
    let samples = [-1.0, 0.0, 1.0].map(|x| Vec3::new(CENTRES[0].x + x, 0.02, 0.));
    let mut staging = None;
    let mut capture = |set, label| -> Result<[f32; 3]> {
        view.set_room_lighting(Some(Arc::new(set)));
        view.render(SIZE, &camera, &[Instance { mesh: &floor, transform: Mat4::IDENTITY, selected: false }]);
        let mut rgba = Vec::new();
        view.read_rgba(SIZE, &mut staging, &mut rgba)?;
        if let Some(dir) = std::env::var_os("RUST3D_SPATIAL_PROOF") {
            image::save_buffer(Path::new(&dir).join(label), &rgba, SIZE[0], SIZE[1], image::ColorType::Rgba8)?;
        }
        let clip = camera.matrix_for(SIZE[0] as f32 / SIZE[1] as f32, view.view_config());
        Ok(samples.map(|p| region(&rgba, clip, p)[0]))
    };
    let before = capture(legacy, "legacy.png")?;
    let after = capture(spatial, "spatial.png")?;
    eprintln!("Software adapter {:?}: red receiver samples near/mid/far, one {before:?}, eight {after:?}", gpu.adapter.get_info());
    assert!((before[0] - before[2]).abs() < 2., "single room sample should be uniform");
    assert!(after[0] > after[1] && after[1] > after[2] && after[0] > after[2] + 10.);
    Ok(())
}

#[test]
#[ignore = "requires native wgpu to verify spatial visibility weighting across a divider"]
fn native_probe_visibility_rejects_a_blocked_bright_sample() -> Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let bounds = Bounds { centre: Vec3::ZERO, half: Vec3::new(2., 1.5, 2.) };
    let raw = cube::Cube::capture(EDGE, |_| Vec3::ZERO);
    let origins = std::array::from_fn(|i| [
        if i & 1 == 0 { -1. } else { 1. },
        if i & 2 == 0 { -0.75 } else { 0.75 },
        if i & 4 == 0 { -1. } else { 1. }, 1.,
    ]);
    // Constant bright/dark SH values isolate the interpolation itself.
    // CPU mask production is separately checked by the opaque divider test.
    let grid: Box<VisibilityGrid> = (0..FINE_BYTES/16).map(|i| std::array::from_fn(|j| {
        let n = 16*i + 4*j;
        (0..4).fold(0u32, |word, k| {
            word | (if (n+k)%VIS_EDGE < VIS_EDGE/2 { 0x55 } else { 0xaa }) << (8*k)
        })
    })).collect();
    let coefficients = Box::new(std::array::from_fn(|i| {
        let mut sh = [[0.; 4]; 9];
        sh[0] = [if i & 1 == 0 { 4. } else { 0.1 }; 4];
        sh
    }));
    let make = |visibility: Option<Box<VisibilityGrid>>| Arc::new(ProbeSet { probes: vec![Probe {
        bounds, sh: raw.diffuse(), spatial: Some(coefficients.clone()), sample_origins: Some(origins),
        visibility, reflection_depth: false, mips: raw.mips(),
    }] });
    let mut view = Viewport::new_capture(&gpu);
    view.show_grid = false;
    let (key, pose) = key();
    let disabled = SceneActor::PointLight(LightSettings { intensity: 0., ..key });
    view.set_scene_effects([(&disabled, pose)]);
    let floor = view.upload(&Mesh {
        vertices: quad(Vec3::new(0., -1., 0.), Vec3::X * 1.9,
            -Vec3::Z, Vec3::splat(0.65)).collect(),
        ..Default::default()
    });
    let camera = OrbitCamera { target: Vec3::new(0., -1., 0.), distance: 5.8,
        yaw: 0., pitch: 0.78, roll: 0. };
    let mut staging = None;
    let mut capture = |set| -> Result<[f32; 2]> {
        view.set_room_lighting(Some(set));
        view.render(SIZE, &camera, &[Instance { mesh: &floor, transform: Mat4::IDENTITY, selected: false }]);
        let mut rgba = Vec::new();
        view.read_rgba(SIZE, &mut staging, &mut rgba)?;
        let clip = camera.matrix_for(SIZE[0] as f32 / SIZE[1] as f32, view.view_config());
        Ok([-0.5, 0.5].map(|x| {
            // Narrow region so the sample excludes the shared cell transition.
            let p = clip.project_point3(Vec3::new(x, -1., 0.));
            let px = ((p.x * 0.5 + 0.5) * SIZE[0] as f32) as usize;
            let py = ((0.5 - p.y * 0.5) * SIZE[1] as f32) as usize;
            f32::from(rgba[(py * SIZE[0] as usize + px) * 4])
        }))
    };
    let before = capture(make(None))?;
    let after = capture(make(Some(grid.clone())))?;
    eprintln!("Blocked sample proof, lit/dark red code: {before:?} -> {after:?}");
    assert!(after[0] >= before[0] && after[1] + 10. < before[1]);

    // On the divider itself trilinear interpolation straddles the wall.
    // Check both faces and boundaries slightly off the grid midpoint
    // against a mask with line of sight only on the camera-facing side.
    let size = [96, 64];
    let mut linear = None;
    let mut worst = 0.0f32;
    for sign in [-1.0f32, 1.] {
        let expected = if sign < 0. { 0x55555555 } else { 0xaaaaaaaa };
        let side = make(Some(Box::new([[expected; 4]; FINE_BYTES / 16])));
        let split = make(Some(grid.clone()));
        let wall = view.upload(&Mesh {
            vertices: quad(Vec3::ZERO, Vec3::Y, Vec3::Z * sign, Vec3::splat(0.65)).collect(),
            ..Default::default()
        });
        // Also sample the centre of fine cell (12,4,8) in this
        // non-cubic room: it lies beyond the old divider checks.
        let aperture = Vec3::new(1.125, 0.1875, 0.125);
        for target in [-0.1 * Vec3::X, Vec3::ZERO, 0.1 * Vec3::X, aperture, -1.5 * Vec3::X * sign] {
            let x = target.x;
            let camera = OrbitCamera {
                target,
                distance: 2.,
                yaw: sign * std::f32::consts::FRAC_PI_2,
                pitch: 0.,
                roll: 0.,
            };
            let mut sample_at = |lighting, size: [u32; 2]| -> Result<f32> {
                view.set_room_lighting(Some(lighting));
                view.render(
                    size,
                    &camera,
                    &[Instance {
                        mesh: &wall,
                        transform: Mat4::from_translation(target),
                        selected: false,
                    }],
                );
                let mut rgba = Vec::new();
                view.read_linear_rgba(size, &mut linear, &mut rgba)?;
                let at = (size[1] / 2 * size[0] + size[0] / 2) as usize * 8;
                Ok(crate::exr::f16_to_f32(u16::from_le_bytes([
                    rgba[at],
                    rgba[at + 1],
                ])))
            };
            if x * sign == -1.5 {
                // All local probes are occluded. Only one *opposite* probe
                // is open. Compare both orientations, so simply dimming
                // the result cannot pass. Constant masks isolate fallback.
                let one = if sign > 0. { 0x02020202 } else { 0x01010101 };
                let masks = |words, bits| make(Some(vec![[bits; 4]; words].into_boxed_slice()));
                let size = [97, 65];
                let clear = sample_at(side.clone(), size)?;
                let legacy = sample_at(masks(VIS_BYTES / 16, one), size)?;
                let fine = sample_at(masks(FINE_BYTES / 16, one), size)?;
                let unknown = sample_at(masks(FINE_BYTES / 16, 0), size)?;
                let previous = sample_at(masks(VIS_BYTES / 16, 0), size)?;
                eprintln!("Single clear remote probe {sign}: legacy {legacy}, fine {fine}, reference {clear}, unknown {unknown}");
                assert!((legacy - clear).abs() > 0.1 && (fine - clear).abs() < 0.001);
                assert!((unknown - previous).abs() < 0.001);
                continue;
            }
            if sign > 0. && x == 0. {
                // All contributions come from the front. The bright probe
                // is visible in one or three of the four YZ neighbours.
                // Odd dimensions put the centre pixel exactly on the split.
                let front = |edge: usize, majority: bool| {
                    let mut masks = vec![[0u32; 4]; edge * edge * VIS_HEIGHT / 16].into_boxed_slice();
                    for cell in 0..edge * edge * VIS_HEIGHT {
                        let quadrant = (cell / edge) % VIS_HEIGHT >= VIS_HEIGHT / 2
                            && cell / (edge * VIS_HEIGHT) >= edge / 2;
                        let bits = if quadrant != majority { 0xaa } else { 0xa8 };
                        masks[cell / 16][cell / 4 % 4] |= bits << (8 * (cell % 4));
                    }
                    let mut set = make(Some(masks));
                    Arc::get_mut(&mut set).unwrap().probes[0].spatial.as_mut().unwrap()[1][0] = [4.; 4];
                    set
                };
                for majority in [false, true] {
                    let old = sample_at(front(LEGACY_EDGE, majority), [97, 65])?;
                    let new = sample_at(front(VIS_EDGE, majority), [97, 65])?;
                    eprintln!("Front majority {majority}, linear red {old} -> {new}");
                    assert!(if majority { new > old + 0.001 } else { new + 0.001 < old });
                }
            }
            let mut sample = |lighting| sample_at(lighting, size);
            let reference = sample(side.clone())?;
            if target == aperture {
                if sign < 0. {
                    // Isolate addressing from the CPU line-of-sight test.
                    // Only this one fine voxel can see the bright side.
                    let old = vec![[0xaaaaaaaa; 4]; VIS_BYTES / 16].into_boxed_slice();
                    let dark = sample(make(Some(old)))?;
                    let mut fine = vec![[0xaaaaaaaa; 4]; FINE_BYTES / 16].into_boxed_slice();
                    let k = 12 + VIS_EDGE * (4 + VIS_HEIGHT * 8);
                    fine[k / 16][k / 4 % 4] ^= 255 << (8 * (k % 4));
                    let lit = sample(make(Some(fine.clone())))?;
                    fine[k / 16][k / 4 % 4] ^= 255 << (8 * (k % 4));
                    let closed = sample(make(Some(fine)))?;
                    eprintln!("Aperture cell, legacy / fine / sealed: {dark} / {lit} / {closed}");
                    assert!(dark < 0.05 && lit > 0.5 && closed == dark);
                }
                continue;
            }
            let actual = sample(split.clone())?;
            eprintln!("Divider normal {sign}, x={x}: linear red {actual} vs {reference}");
            assert!(if sign < 0. {
                reference > 0.5
            } else {
                reference < 0.05
            });
            assert!(actual.is_finite());
            worst = worst.max((actual - reference).abs());
            if sign > 0. && x == 0. {
                // A small opaque receiver between captures may not cover
                // any grid sample. Compare the exact same all-open masks.
                let unanimous = |words| make(Some(vec![[u32::MAX; 4]; words].into_boxed_slice()));
                let prior = sample(unanimous(VIS_BYTES / 16))? - reference;
                let fine = sample(unanimous(FINE_BYTES / 16))? - reference;
                eprintln!("Unresolved divider excess red, legacy / fine: {prior} / {fine}");
                assert!(prior > 0.01 && fine >= 0. && fine < prior * 0.15);
                // A coarse cell above the dark side can see the bright
                // probes over the wall. The receiver itself cannot.
                let mut partial = grid.clone();
                for (i, word) in partial.iter_mut().flatten().enumerate() {
                    if (i * 4 / VIS_EDGE) % VIS_HEIGHT >= VIS_HEIGHT / 2 {
                        *word = u32::MAX;
                    }
                }
                let leaked = sample(make(Some(partial)))? - reference;
                eprintln!("Mixed visibility, excess linear red: {leaked}");
                assert!(leaked.abs() < 0.002);
            }
        }
    }
    assert!(worst < 0.001, "opposite-side light leaked by {worst}");
    Ok(())
}

#[test]
fn extended_diffuse_matches_emissive_cavity_series_and_sealed_room() -> Result<()> {
    // Two sealed rooms with the same diffuse albedo. Only the left room's
    // walls emit. The exact finite-depth radiance is a geometric series;
    // the right room must remain black even as paths become longer.
    let (mut mesh, bounds) = shell();
    mesh.vertices.truncate(72); // remove the separate red patch
    for v in &mut mesh.vertices { v.color = [1.; 3]; }
    let mut material = pad(Vec3::ZERO, 0., 1.)?.materials.remove(0);
    let albedo = [0.50, 0.40, 0.25];
    let emission = [0.10, 0.15, 0.20];
    material.base_color = [albedo[0], albedo[1], albedo[2], 1.];
    material.emissive = emission;
    let mut dark = material.clone();
    dark.emissive = [0.; 3];
    mesh.materials = vec![material, dark];
    mesh.primitives = vec![
        Primitive { first: 0, count: 36, material: 0 },
        Primitive { first: 36, count: 36, material: 1 },
    ];
    mesh.uvs = vec![TexCoords::default(); 72];
    let inputs = [MeshInput { mesh: &mesh, world: Mat4::IDENTITY, tint: Vec3::ONE }];
    let legacy = bake_spatial(&bounds, &inputs, &[], &[], &[], &[], &[], &[])?;
    let disabled = bake_spatial(&bounds, &inputs, &[], &[], &[], &[false, false], &[], &[])?;
    let extended = bake_spatial(&bounds, &inputs, &[], &[], &[], &[true, true], &[], &[])?;
    for i in 0..2 {
        assert_eq!(legacy.probes[i].sh, disabled.probes[i].sh);
        assert_eq!(legacy.probes[i].mips, disabled.probes[i].mips);
    }
    let sqrt_sphere = (4. * std::f32::consts::PI).sqrt();
    for (depth, set) in [(2, &legacy), (4, &extended)] {
        let mut measured = [0.; 3];
        for channel in 0..3 {
            let expected = emission[channel] * (0..depth).map(|b| albedo[channel].powi(b)).sum::<f32>();
            measured[channel] = set.probes[0].sh[0][channel] / sqrt_sphere;
            assert!((measured[channel]-expected).abs() < 0.002,
                "depth {depth}, channel {channel}: measured {}, expected {expected}", measured[channel]);
        }
        eprintln!("Emissive cavity {depth} surface radiance {measured:?}");
        assert!(set.probes[1].sh.iter().flatten().all(|&v| v == 0.));
        assert!(set.probes[1].mips.iter().flat_map(|(_,v)| v.chunks_exact(4)).all(|rgba| rgba[..3] == [0,0,0]));
    }
    assert!(bake_spatial(&bounds, &inputs, &[], &[], &[], &[true], &[], &[]).is_err());
    Ok(())
}

#[test]
#[ignore = "native GPU: geometric off-screen reflection witness for horizontal and vertical mirrors"]
fn depth_corrected_room_probe_recovers_offscreen_reflection() -> Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Off-screen reflection adapter: {:?}", gpu.adapter.get_info());
    let c=Vec3::new(0.,1.5,0.);
    let bounds=Bounds{centre:c,half:Vec3::new(3.,1.5,4.)};
    let mut shell=Mesh::default();
    for (normal,u,v,d) in [
        (Vec3::Y,Vec3::X*3.,-Vec3::Z*4.,1.5),
        (-Vec3::Y,Vec3::X*3.,Vec3::Z*4.,1.5),
        (Vec3::X,Vec3::Y*1.5,Vec3::Z*4.,3.),
        (-Vec3::X,Vec3::Y*1.5,-Vec3::Z*4.,3.),
        (Vec3::Z,Vec3::Y*1.5,-Vec3::X*3.,4.),
        (-Vec3::Z,Vec3::Y*1.5,Vec3::X*3.,4.),
    ] { shell.vertices.extend(quad(c-normal*d,u,v,Vec3::ZERO)); }
    let source=Vec3::new(0.9,0.95,-1.36);
    let mut card=pad(Vec3::ZERO,0.,1.)?;
    card.vertices=quad(source,Vec3::X*0.38,Vec3::Y*0.38,Vec3::ONE).collect();
    card.materials[0].base_color=[0.,0.,0.,1.];
    card.materials[0].emissive=[2.,0.015,0.015];
    card.materials[0].unlit=true;
    let mirror=pad(Vec3::new(0.9,0.018,0.),1.,0.07)?;
    let rough=pad(Vec3::new(0.9,0.018,0.),1.,0.75)?;
    let mut view=Viewport::new_capture(&gpu);
    view.show_grid=false;
    view.outdoor=false;
    view.fov_deg=18.;
    view.near_clip=Some(0.05);
    view.far_clip=Some(20.);
    view.msaa4=true;
    view.temporal_aa=false;
    let [shell_gpu,card_gpu,mirror_gpu,rough_gpu]=[&shell,&card,&mirror,&rough].map(|m|view.upload(m));
    let size=[240,135];
    let mut staging=None;
    let half=|x:u16| {
        let e=(x>>10)&31; let m=(x&1023) as f32 / 1024.;
        if e==0 { m*2f32.powi(-14) } else { (1.+m)*2f32.powi(e as i32-15) }
    };
    let center=|rgba:&[u8]| -> Vec3 {
        let mut sum=Vec3::ZERO;
        for row in size[1]/2-2..=size[1]/2+2 {
            for col in size[0]/2-2..=size[0]/2+2 {
                let index=((row*size[0]+col)*8) as usize;
                sum+=Vec3::from_array(std::array::from_fn(|i| half(u16::from_le_bytes(
                    rgba[index+2*i..index+2*i+2].try_into().unwrap()))));
            }
        }
        sum/25.
    };
    let output = std::env::var_os("RUST3D_DEPTH_REFLECTION_QA").map(std::path::PathBuf::from);
    if let Some(path) = &output { std::fs::create_dir(path)?; }
    let mut max_old=0_f32;
    let mut min_new=f32::INFINITY;
    let mut count=0;
    let mut low_counts=[0usize;2]; // intersection and union
    let mut high_counts=[0usize;2];
    let mut low_mismatch=0usize;
    let mut high_mismatch=0usize;
    for layout in 0..2 {
        let world=if layout==0 { Mat4::IDENTITY } else { Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2) };
        let b=Bounds { centre:world.transform_point3(bounds.centre),
            half:if layout==0 { bounds.half } else { Vec3::new(bounds.half.y,bounds.half.x,bounds.half.z) } };
        let inputs=[MeshInput{mesh:&shell,world,tint:Vec3::ONE},MeshInput{mesh:&card,world,tint:Vec3::ONE}];
        let mut corrected=bake_spatial(&[b],&inputs,&[],&[],&[],&[],&[true],&[true])?;
        assert!(corrected.probes[0].reflection_depth);
        assert_eq!(corrected.probes[0].edge(),HIGH_EDGE);
        let low=Arc::new(trace::bake_reflection_resolution(&[b],&inputs,EDGE)?);
        assert_eq!(low.probes[0].edge(),EDGE);
        assert_eq!(corrected.probes[0].sh,low.probes[0].sh,"high-res reflection must not change centre diffuse coefficients");
        // Mixed 32/64 textures must retain the old probe's base level.
        let copy = |p: &Probe, bounds| Probe {
            bounds, sh:p.sh, spatial:p.spatial.clone(), sample_origins:p.sample_origins,
            visibility:p.visibility.clone(), reflection_depth:p.reflection_depth,
            mips:p.mips.clone(),
        };
        let mixed=Arc::new(ProbeSet{probes:vec![
            copy(&low.probes[0],b),
            copy(&corrected.probes[0],Bounds{centre:b.centre+Vec3::X*25.,half:Vec3::ONE}),
        ]});
        let dir=tempfile::tempdir()?;
        let cache=dir.path().join("reflection.re5cache");
        corrected.save(&cache,53)?;
        let restored=ProbeSet::load(&cache,53)?.unwrap();
        assert!(restored.probes[0].reflection_depth);
        assert_eq!(corrected.probes[0].mips,restored.probes[0].mips);
        let enhanced=Arc::new(restored);
        // Disable only the depth query, not the baked color, energy or geometry.
        corrected.probes[0].reflection_depth=false;
        let legacy=Arc::new(corrected);
        let capture=|view:&mut Viewport, cam:&OrbitCamera, mat:&crate::viewport::GpuMesh,
                       staging:&mut Option<wgpu::Buffer>| -> Result<Vec<u8>> {
            let actors=[&shell_gpu,&card_gpu,mat].map(|mesh|Instance {mesh,transform:world,selected:false});
            view.render(size,cam,&actors);
            let mut rgba=Vec::new();
            view.read_linear_rgba(size,staging,&mut rgba)?;
            Ok(rgba)
        };
        for x in [0.65,0.9,1.15] {
            let eye=Vec3::new(x,1.4,2.);
            let virtual_eye=Vec3::new(eye.x,2.*0.018-eye.y,eye.z);
            // Analytic planar reflection point: join source to reflected eye.
            let t=(0.018-virtual_eye.y)/(source.y-virtual_eye.y);
            let target=virtual_eye.lerp(source,t);
            let target=world.transform_point3(target);
            let delta=world.transform_point3(eye)-target;
            let cam=OrbitCamera{target,distance:delta.length(),yaw:delta.x.atan2(delta.z),
                pitch:(delta.y/delta.length()).asin(),roll:0.};
            view.set_room_lighting(Some(legacy.clone()));
            let a=capture(&mut view,&cam,&mirror_gpu,&mut staging)?;
            let clip=cam.matrix_for(size[0] as f32/size[1] as f32,view.view_config());
            // Verify every direct source vertex is outside the same half of
            // the camera frustum; red on the mirror cannot be direct visibility.
            let projected=card.vertices.iter().map(|v|clip.project_point3(world.transform_point3(Vec3::from_array(v.position)))).collect::<Vec<_>>();
            assert!([0,1].iter().any(|&axis|projected.iter().all(|p|p[axis]>1.) || projected.iter().all(|p|p[axis] < -1.)),
                "source must be entirely offscreen: {projected:?}");
            view.set_room_lighting(Some(low.clone()));
            let low_pixels=capture(&mut view,&cam,&mirror_gpu,&mut staging)?;
            if x==0.9 {
                view.set_room_lighting(Some(mixed.clone()));
                let mixed_pixels=capture(&mut view,&cam,&mirror_gpu,&mut staging)?;
                let max_diff = low_pixels.chunks_exact(2).zip(mixed_pixels.chunks_exact(2))
                    .map(|(a,b)|(half(u16::from_le_bytes(a.try_into().unwrap()))-half(u16::from_le_bytes(b.try_into().unwrap()))).abs())
                    .fold(0_f32,f32::max);
                eprintln!("Mixed 32/64 probe max linear change {max_diff}");
                assert!(max_diff<0.002,"legacy 32px depth/radiance lookup shifted in mixed texture");
            }
            view.set_room_lighting(Some(enhanced.clone()));
            let b=capture(&mut view,&cam,&mirror_gpu,&mut staging)?;
            // Intersect each camera ray with the analytically known planar
            // mirror and the rectangular emitter. Compare coverage at a
            // fixed linear threshold; no reference fitted to either bake.
            let unproject=clip.inverse();
            let to_local=world.inverse();
            let mut truth=Vec::with_capacity((size[0]*size[1]) as usize);
            for row in 0..size[1] { for col in 0..size[0] {
                let ndc=Vec3::new(2.*(col as f32+0.5)/size[0] as f32-1.,
                    1.-2.*(row as f32+0.5)/size[1] as f32,0.5);
                let direction=(to_local.transform_point3(unproject.project_point3(ndc))-eye).normalize();
                let t=(0.018-eye.y)/direction.y;
                let hit=eye+t*direction;
                let reflected=Vec3::new(direction.x,-direction.y,direction.z);
                let travel=(source.z-hit.z)/reflected.z;
                let q=hit+reflected*travel;
                truth.push(t>0. && travel>0. && (hit.x-0.9).abs()<0.58 && hit.z.abs()<0.58
                    && (q.x-source.x).abs()<0.38 && (q.y-source.y).abs()<0.38);
            }}
            let stats=|data:&[u8]| {
                let mut out=[0usize;3];
                for (rgba,&expected) in data.chunks_exact(8).zip(&truth) {
                    let observed=half(u16::from_le_bytes([rgba[0],rgba[1]]))>0.5;
                    out[0]+=usize::from(observed && expected);
                    out[1]+=usize::from(observed || expected);
                    out[2]+=usize::from(observed != expected);
                }
                out
            };
            let low_stats=stats(&low_pixels); let high_stats=stats(&b);
            for i in 0..2 { low_counts[i]+=low_stats[i]; high_counts[i]+=high_stats[i]; }
            low_mismatch+=low_stats[2]; high_mismatch+=high_stats[2];
            eprintln!("Analytic silhouette layout {layout}, camera {x}: 32px mismatch {}, 64px mismatch {}; IoU {:.4} -> {:.4}",
                low_stats[2],high_stats[2],low_stats[0] as f32/low_stats[1] as f32,high_stats[0] as f32/high_stats[1] as f32);
            if let Some(path) = &output {
                std::fs::write(path.join(format!("layout-{layout}-camera-{count}-box.rgba16f")), &a)?;
                std::fs::write(path.join(format!("layout-{layout}-camera-{count}-depth.rgba16f")), &b)?;
                std::fs::write(path.join(format!("layout-{layout}-camera-{count}-depth32.rgba16f")), &low_pixels)?;
                std::fs::write(path.join(format!("layout-{layout}-camera-{count}-truth.mask")), truth.iter().map(|&v|u8::from(v)).collect::<Vec<_>>())?;
            }
            let a=center(&a); let b=center(&b);
            eprintln!("Offscreen layout {layout}, camera {x}: box {a:?}, depth {b:?}");
            max_old=max_old.max(a.x);
            min_new=min_new.min(b.x);
            assert!(b.x>0.5 && b.x>a.x+0.3 && b.x>5.*b.y.max(b.z),
                "the analytic reflected marker did not recover");
            count+=1;
            if x == 0.9 {
                let offset=((size[1]/2*size[0]+size[0]/2)*4) as usize;
                let rgba = |v: &Viewport| -> Result<[u8;3]> {
                    let mut bytes=Vec::new();
                    v.read_rgba(size,&mut None,&mut bytes)?;
                    Ok(bytes[offset..offset+3].try_into().unwrap())
                };
                let off = rgba(&view)?;
                view.display_grade.ssr=1.;
                capture(&mut view,&cam,&mirror_gpu,&mut staging)?;
                let on = rgba(&view)?;
                eprintln!("Offscreen fallback layout {layout}: SSR off {off:?}, on {on:?}");
                assert!(on[0]>50 && on[0]>on[1].saturating_add(20),
                    "the offscreen probe fallback must remain visible with SSR active");
                view.display_grade.ssr=0.;
            }
            view.set_room_lighting(Some(legacy.clone()));
            let a=capture(&mut view,&cam,&rough_gpu,&mut staging)?;
            view.set_room_lighting(Some(enhanced.clone()));
            let b=capture(&mut view,&cam,&rough_gpu,&mut staging)?;
            // The comparison includes shell and source, whose own roughness
            // is unrelated. Compare the verified rough mirror centre only.
            assert_eq!(center(&a),center(&b),"rough mirror must retain ordinary box projection");
        }
    }
    eprintln!("{count} offscreen reflection witnesses, maximum box red {max_old:.4}, minimum depth red {min_new:.4}");
    eprintln!("Aggregate analytic silhouette: 32px mismatch {low_mismatch}, 64px {high_mismatch}; IoU {:.4} -> {:.4}",
        low_counts[0] as f32/low_counts[1] as f32, high_counts[0] as f32/high_counts[1] as f32);
    assert!(high_mismatch < low_mismatch, "higher-resolution capture must improve analytic silhouette coverage");
    Ok(())
}

fn ceiling_emitter(half: f32, offset: f32) -> Result<Mesh> {
    let mut card = pad(Vec3::ZERO, 0., 1.)?;
    card.vertices = quad(
        Vec3::new(offset, 1., offset),
        Vec3::X * half,
        Vec3::Z * half,
        Vec3::ONE,
    )
    .collect();
    card.materials[0].base_color = [0., 0., 0., 1.];
    card.materials[0].emissive = [1024., 256., 32.];
    Ok(card)
}

fn primary_input(mesh: &Mesh) -> MeshInput<'_> {
    MeshInput {
        mesh,
        world: Mat4::IDENTITY,
        tint: Vec3::ONE,
    }
}

// Exact DC coefficient: the solid angle of a rectangle times the constant SH basis.
fn rectangle_dc(origin: Vec3, offset: f32, half: f32) -> f32 {
    let y = 1. - origin.y;
    let at = |a: f32, b: f32| {
        let x = offset - origin.x + a;
        let z = offset - origin.z + b;
        (x * z / (y * (x * x + y * y + z * z).sqrt())).atan()
    };
    1024. * 0.2820948 * (at(half, half) + at(-half, -half) - at(half, -half) - at(-half, half))
}

#[test]
fn primary_mesh_emission_is_stable_between_probe_rays() -> Result<()> {
    let bounds = Bounds {
        centre: Vec3::ZERO,
        half: Vec3::splat(1.6),
    };
    let mut worst = 0f32;
    for (half, offset) in [
        (0.01, 0.),
        (0.01, 1. / 32.),
        (0.01, 0.6),
        (0.1, 0.),
        (1., 0.),
    ] {
        let card = ceiling_emitter(half, offset)?;
        let input = [primary_input(&card)];
        let fixed = bake(&[bounds], &input, &[])?;
        // No other geometry: the older centre-sampled gather is an exact
        // control for the raw reflection mips and the former diffuse projection.
        let old = trace::bake_without_secondary_rays(&[bounds], &input, &[])?;
        assert!(old.probes[0].mips == fixed.probes[0].mips);
        let rgb = fixed.probes[0].sh[0];
        let exact = rectangle_dc(Vec3::ZERO, offset, half);
        let err = (rgb[0] / exact - 1.).abs();
        eprintln!(
            "primary half={half} offset={offset}: old={} new={} analytic={exact} relative={err}",
            old.probes[0].sh[0][0], rgb[0]
        );
        assert!((rgb[0] * 0.25 - rgb[1]).abs() < 0.0001);
        worst = worst.max(err);
    }
    assert!(worst < 0.025, "worst relative DC error: {worst}");
    let card = ceiling_emitter(0.01, 0.)?;
    let set = bake_spatial(
        &[bounds],
        &[primary_input(&card)],
        &[],
        &[],
        &[true],
        &[],
        &[true],
        &[true],
    )?;
    let probe = &set.probes[0];
    for (origin, sh) in probe
        .sample_origins
        .unwrap()
        .iter()
        .zip(probe.spatial.as_ref().unwrap().iter())
    {
        let exact = rectangle_dc(Vec3::new(origin[0], origin[1], origin[2]), 0., 0.01);
        assert!(
            (sh[0][0] / exact - 1.).abs() < 0.02,
            "spatial {origin:?}: {} vs {exact}",
            sh[0][0]
        );
    }
    assert_eq!(
        probe.sh,
        bake(&[bounds], &[primary_input(&card)], &[])?.probes[0].sh
    );
    let barrier = Mesh {
        vertices: quad(Vec3::Y * 0.5, Vec3::X, Vec3::Z, Vec3::ZERO).collect(),
        ..Default::default()
    };
    let dark = bake(
        &[bounds],
        &[primary_input(&card), primary_input(&barrier)],
        &[],
    )?;
    assert!(dark.probes[0].sh.iter().flatten().all(|&x| x == 0.));

    // Two independent colors and different source powers must not borrow
    // one another's energy, even when the larger source is alpha-clipped.
    let mut red = ceiling_emitter(0.01, 0.)?;
    red.materials[0].emissive = [1024., 0., 0.];
    let mut green = ceiling_emitter(0.02, 0.25)?;
    green.materials[0].emissive = [0., 512., 0.];
    for clipped in [false, true] {
        if clipped {
            green.materials[0].alpha_cutoff = Some(0.5);
            green.materials[0].base_color[3] = 0.;
        }
        let mixed = bake(&[bounds], &[primary_input(&red), primary_input(&green)], &[])?;
        let [r, g, b, _] = mixed.probes[0].sh[0];
        assert!((r / rectangle_dc(Vec3::ZERO, 0., 0.01) - 1.).abs() < 0.02);
        if clipped {
            assert_eq!(g, 0.);
        } else {
            assert!((g * 2. / rectangle_dc(Vec3::ZERO, 0.25, 0.02) - 1.).abs() < 0.02);
        }
        assert_eq!(b, 0.);
    }
    Ok(())
}

#[test]
#[ignore = "native Vulkan: baked emitter visible and outside the image"]
fn offscreen_emission_survives_camera_tilt() -> Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    eprintln!("Emitter adapter {:?}", gpu.adapter.get_info());
    let mut v = Viewport::new_capture(&gpu);
    v.show_grid = false;
    v.temporal_aa = false;
    v.msaa4 = false;
    v.fov_deg = 35.;
    let (settings, pose) = key();
    let disabled = SceneActor::PointLight(LightSettings {
        intensity: 0.,
        ..settings
    });
    v.set_scene_effects([(&disabled, pose)]);
    let floor = v.upload(&Mesh {
        vertices: quad(Vec3::ZERO, Vec3::X, -Vec3::Z, Vec3::splat(0.75)).collect(),
        ..Default::default()
    });
    let bounds = Bounds {
        centre: Vec3::ZERO,
        half: Vec3::splat(1.6),
    };
    let size = [160, 120];
    for (outdoor, offset, strip) in [
        (false, 0., None),
        (true, 1. / 32., None),
        (false, 0., Some((14, 64, false))),
        (true, 0., Some((96, 128, true))),
    ] {
        v.outdoor = outdoor;
        let card = if let Some((column, width, linear)) = strip {
            let mut panel = strip_emitter(column, width, linear)?;
            panel.materials[0].emissive = [48., 12., 1.5];
            panel
        } else {
            ceiling_emitter(0.01, offset)?
        };
        let light = v.upload(&card);
        let actors = [&floor, &light].map(|mesh| Instance {
            mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        });
        let input = [primary_input(&card)];
        let set = Arc::new(bake(&[bounds], &input, &[])?);
        let old = Arc::new(trace::bake_without_secondary_rays(&[bounds], &input, &[])?);
        let mut red = Vec::new();
        for i in 0..5 {
            let target = Vec3::Y * (0.5 - i as f32 * 0.125);
            let delta = Vec3::new(0., 0.75, 2.) - target;
            let camera = OrbitCamera {
                target,
                distance: delta.length(),
                pitch: (delta.y / delta.length()).asin(),
                yaw: 0.,
                roll: 0.,
            };
            let clip = camera.matrix_for(4. / 3., v.view_config());
            let source = clip.project_point3(Vec3::new(offset, 1., offset));
            if i == 0 {
                assert!(source.y.abs() < 0.95);
            }
            if i == 4 {
                assert!(source.y > 1.05);
            }
            let point = clip.project_point3(Vec3::ZERO);
            assert!(point.y.abs() < 0.95);
            let row = ((0.5 - point.y * 0.5) * 120.) as usize;
            if i == 4 {
                for (label, probes) in [("unbaked", None), ("old grid", Some(old.clone()))] {
                    v.set_room_lighting(probes);
                    v.render(size, &camera, &actors);
                    let mut control = vec![];
                    v.read_rgba(size, &mut None, &mut control)?;
                    eprintln!("outdoor={outdoor} {label} offscreen red={}", control[(row*160 + 80)*4]);
                }
            }
            v.set_room_lighting(Some(set.clone()));
            v.render(size, &camera, &actors);
            let mut pixels = vec![];
            v.read_rgba(size, &mut None, &mut pixels)?;
            red.push(pixels[(row * 160 + 80) * 4]);
            v.render(size, &camera, &[]); // Prevent reusing the preview as the movie sample.
            v.render_movie_sample(size, &camera, &actors, None);
            let mut movie = vec![];
            v.read_rgba(size, &mut None, &mut movie)?;
            assert!(pixels == movie);
        }
        eprintln!("outdoor={outdoor} strip={strip:?} fixed floor point red: {red:?}");
        assert!(
            *red.iter().min().unwrap() > 50
                && red.iter().max().unwrap() - red.iter().min().unwrap() <= 1
        );
    }
    Ok(())
}

// The same two triangles model the entire sign. Only a narrow vertical
// strip of its emissive map is lit, not the entire material.
fn strip_emitter(column: usize, width: usize, linear: bool) -> Result<Mesh> {
    use crate::mesh::{ImportedImage, TextureMap, Wrap};
    let mut card = ceiling_emitter(0.5, 0.)?;
    let mut rgba = vec![0; width * 4];
    rgba[column * 4..column * 4 + 4].fill(255);
    card.materials[0].emissive_texture = Some(TextureMap {
        image: Arc::new(ImportedImage {
            name: "strip".into(),
            width: width as u32,
            height: 1,
            rgba,
        }),
        tex_coord: 1,
        uv_transform: glam::Affine2::IDENTITY,
        wrap_u: Wrap::Clamp,
        wrap_v: Wrap::Clamp,
        mag_linear: linear,
        min_linear: linear,
        mip_linear: None,
    });
    for (uv, v) in card.uvs.iter_mut().zip(&card.vertices) {
        uv.emissive = [v.position[0] + 0.5, v.position[2] + 0.5];
    }
    Ok(card)
}

#[test]
fn textured_emitter_recovers_narrow_strips() -> Result<()> {
    let bounds = Bounds {
        centre: Vec3::ZERO,
        half: Vec3::splat(1.6),
    };
    let mut worst = 0f32;
    for (width, column, linear) in [
        (64, 0, false),
        (64, 14, false),
        (64, 32, false),
        (64, 41, false),
        (128, 63, false),
        (64, 21, true),
        (128, 96, true),
    ] {
        let card = strip_emitter(column, width, linear)?;
        let probe = bake(&[bounds], &[primary_input(&card)], &[])?;
        let x0 = column as f32 / width as f32 - 0.5;
        let x1 = x0 + 1. / width as f32;
        // Solid angle of the strip at the origin. For interior bilinear
        // texels use the mean over shifted rectangles (tent footprint).
        let angle = |x: f32| 2. * (0.5 * x / (1.25 + x * x).sqrt()).atan();
        let exact = (0..64)
            .map(|i| {
                let shift = if linear {
                    ((i as f32 + 0.5) / 64. - 0.5) / width as f32
                } else {
                    0.
                };
                angle(x1 + shift) - angle(x0 + shift)
            })
            .sum::<f32>()
            / 64.
            * 1024.
            * 0.2820948;
        let got = probe.probes[0].sh[0][0];
        let error = (got / exact - 1.).abs();
        eprintln!("strip width={width} col={column} linear={linear} red={got:.5} analytic={exact:.5} relative={error:.5}");
        worst = worst.max(error);
    }
    assert!(worst < 0.04, "worst strip DC error {worst}");
    Ok(())
}
