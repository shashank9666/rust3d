//! Creates a saved outdoor Play Test fixture using the native Landscape and
//! genuine, externally provided props. No replacement prop meshes are generated.
use crate::landscape::{GridSpec, TerrainRecord};
use crate::physics::{ColliderShape, PhysicsSettings};
use crate::project::{Project, SceneActor, SceneActorKind, Starter};
use anyhow::{ensure, Context, Result};
use glam::{Quat, Vec3};
use std::path::{Path, PathBuf};

fn landscape() -> Result<TerrainRecord> {
    // One-metre samples cover the route plus enough distant relief to avoid a
    // blank horizon. Keep the prescribed route at y=0 for reproducible contacts.
    const SIDE: usize = 129;
    const HEIGHT_SCALE: f32 = 12.8; // 1 mm per encoded sample.
    let grid = GridSpec::new(SIDE, SIDE, [1.0; 2])?;
    let mut heights = Vec::with_capacity(SIDE * SIDE);
    let mut meadow = Vec::with_capacity(SIDE * SIDE);
    let mut earth = Vec::with_capacity(SIDE * SIDE);
    for iz in 0..SIDE {
        for ix in 0..SIDE {
            let p = grid.point(ix, iz);
            let hills = [
                (-21., -27., 11., 18., 4.1),
                (20., -31., 10., 18., 6.6),
                (-5., -46., 22., 12., 6.4),
                (22., 5., 15., 15., 3.0),
                (-27., 7., 14., 17., 3.6),
            ];
            let elevation = hills
                .into_iter()
                .map(|(x, z, rx, rz, peak)| {
                    let d = ((p.x - x) / rx).powi(2) + ((p.y - z) / rz).powi(2);
                    peak * (-d).exp()
                })
                .sum::<f32>();
            let t = (((p.x.abs() - 4.).max(-p.y - 12.)) / 11.).clamp(0., 1.);
            let blend = t * t * (3. - 2. * t);
            heights.push((32768. + 1000. * blend * elevation).round() as u16);
            // Two editable land-paint layers form a narrow walking trail;
            // only native Landscape colors, not an invented PBR material.
            let center = 0.35 * (p.y * 0.18).sin();
            let edge = (1.95 - (p.x - center).abs()).clamp(0., 1.);
            let mottling = (p.x * 0.67 + p.y * 0.27).sin() * (p.y * 0.54).cos();
            earth.push((edge * (224. + 22. * mottling)).round() as u8);
            meadow.push(((1. - edge) * (232. + 20. * mottling)).round() as u8);
        }
    }
    let mut record = TerrainRecord::flat().with_native_heightmap(grid, heights, HEIGHT_SCALE)?;
    record.weights.set_layer("Dry meadow", [112, 126, 65], meadow, SIDE, SIDE)?;
    record.weights.set_layer("Compacted trail", [154, 130, 100], earth, SIDE, SIDE)?;
    Ok(record)
}

fn place_prop(
    project: &mut Project,
    terrain: usize,
    asset: usize,
    name: &str,
    target: [f32; 2],
    width: f32,
    yaw: f32,
    collider: bool,
) -> Result<usize> {
    let (low, high) = project.assets[asset].mesh.bounds().context("Outdoor GLB has no mesh")?;
    let extent = high - low;
    ensure!(extent.is_finite() && extent.cmpgt(Vec3::splat(0.001)).all(), "Outdoor GLB has degenerate bounds");
    let scale = width / extent.x;
    let ground = project
        .terrain_world_hit(terrain, Vec3::new(target[0], 30., target[1]), -Vec3::Y)
        .context("Outdoor prop placement is outside the Landscape")?;
    let anchor = Vec3::new((low.x + high.x) * 0.5, low.y, (low.z + high.z) * 0.5);
    let offset = Quat::from_rotation_y(yaw.to_radians()) * (anchor * scale);
    let i = project.place(asset)?;
    let actor = &mut project.actors[i];
    actor.name = name.to_owned();
    actor.position = ground - offset - Vec3::Y * 0.012;
    actor.rotation = Vec3::new(0., yaw, 0.);
    actor.set_effective_scale(Vec3::splat(scale));
    if collider {
        actor.physics = Some(PhysicsSettings { collider: ColliderShape::Box, ..Default::default() });
        let min = actor.transform().transform_point3(low);
        let max = actor.transform().transform_point3(high);
        ensure!(min.x >= 1.09 && max.x <= 2.91 && min.y < 0.0 && max.y > 0.1,
            "Outdoor control-test obstacle bounds changed: {min:?}…{max:?}");
    }
    Ok(i)
}

pub(super) fn stage_outdoor(root: &Path, assets: &[PathBuf]) -> Result<Project> {
    ensure!(!assets.is_empty(), "Supply at least one credited outdoor GLB");
    let mut project = Project::create_with_starter(root, "Rust3D - Sunlit Trail", Starter::Blank)?;
    let terrain = project.create_terrain_with_record(Some(landscape()?))?;
    project.actors[terrain].name = "Sunlit Trail — editable Landscape".into();
    project.add_outdoor_lighting()?;
    for actor in &mut project.actors {
        match actor.scene.as_mut() {
            Some(SceneActor::DirectionalLight(sun)) if sun.atmosphere_sun => {
                actor.rotation = Vec3::new(36., 135., 0.);
                sun.intensity = 2.2;
                sun.color = [1., 0.93, 0.82];
                sun.live_shadows = Some(true);
                sun.shadow_source_size = Some(1.15);
                sun.contact_shadow_length = Some(0.18);
            }
            Some(SceneActor::SkyLight(sky)) => {
                sky.intensity = 0.35;
                sky.color = [0.70, 0.82, 1.0];
            }
            Some(SceneActor::HeightFog(fog)) => {
                fog.density = 0.0015;
                fog.falloff = 0.075;
            }
            Some(SceneActor::VolumetricCloud(cloud)) => {
                cloud.coverage = 0.38;
                cloud.altitude = 105.;
                cloud.thickness = 34.;
            }
            _ => {}
        }
    }

    let mut imported = Vec::with_capacity(assets.len());
    for path in assets {
        ensure!(path.extension().is_some_and(|s| s.eq_ignore_ascii_case("glb")), "Outdoor asset must be a GLB: {}", path.display());
        let asset = project.import(path).with_context(|| format!("Import outdoor asset {}", path.display()))?;
        let title = path.file_stem().context("Outdoor asset must have a filename")?.to_string_lossy();
        imported.push((asset, title.replace('_', " ")));
    }
    let priority = |name: &str| {
        if name.contains("boulder") { 0 } else if name.contains("bench") { 1 } else { 2 }
    };
    imported.sort_by_key(|(_, title)| priority(title.as_str()));
    let (primary, title) = &imported[0];
    place_prop(&mut project, terrain, *primary, &format!("{title} — static collider"), [2.0, -1.5], 1.8, 0., true)?;

    // Pass alternating foreground details, then approach two natural landmarks.
    // Setback increases as objects get bigger, keeping the first-person path open.
    let framing = [
        ([-2.75, 0.68], 1.28, 20.),
        ([3.9, -4.5], 1.24, -37.),
        ([-3.4, -7.2], 1.6, 68.),
        ([2.8, -10.8], 1.36, -25.),
        ([-3.4, -12.4], 2.1, 18.),
        ([5.25, -15.3], 1.8, 94.),
        ([-5.9, -17.8], 2.2, -41.),
    ];
    for (n, (target, width, yaw)) in framing.into_iter().enumerate() {
        let (asset, title) = &imported[(n + 1) % imported.len()];
        let label = format!("{title} — trail detail {}", n + 1);
        place_prop(&mut project, terrain, *asset, &label, target, width, yaw, false)?;
    }
    if imported.len() > framing.len() + 1 {
        for (n, (asset, title)) in imported.iter().enumerate().skip(framing.len() + 1) {
            let side = if n % 2 == 0 { -1. } else { 1. };
            let z = -15. - (n % 12) as f32 * 2.;
            place_prop(&mut project, terrain, *asset, title, [side * 7.0, z], 1.55, 26. * side, false)?;
        }
    }

    let i = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 1.6, 4.))?;
    project.actors[i].name = "Trail walk-in camera".into();
    project.actors[i].rotation.x = -5.;
    project.sequence.set_cut(0, i, &project.actors)?;
    project.save()?;
    let reopened = Project::open_existing(&project.root)?;
    let reopened_terrain = reopened.terrain_actor().context("Outdoor Landscape did not survive reopening")?;
    for z in -10..=4 {
        let ground = reopened.terrain_world_hit(reopened_terrain, Vec3::new(0., 5., z as f32), -Vec3::Y)
            .context("Outdoor Landscape lost support on the player route")?;
        ensure!(ground.y.abs() < 0.001, "Unexpected step on authored walk line at z={z}: {}", ground.y);
    }
    ensure!(reopened.actors.iter().filter(|a| a.physics.is_some()).count() == 1,
        "Outdoor static obstacle did not round-trip");
    Ok(reopened)
}
