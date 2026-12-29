//! Original, asset-local greybox for gameplay QA. This creates a real saved
//! Rust3D project and uses the ordinary GLB import and placement paths.
use crate::physics::{ColliderShape, PhysicsSettings};
use crate::project::{Project, SceneActor, SceneActorKind, Starter};
use anyhow::{ensure, Result};
use glam::Vec3;
use serde_json::{json, Value};
use std::{fs, path::Path};

const DARK: usize = 0;
const STEEL: usize = 1;
const RIB: usize = 2;
const TEAL: usize = 3;
const AMBER: usize = 4;
const CERAMIC: usize = 5;
const FINISHES: [(&str, [f32; 3], [f32; 3], f32, f32); 6] = [
    ("Charcoal decking", [0.059, 0.093, 0.115], [0.0; 3], 0.29, 0.67),
    ("Blue-grey anodized steel", [0.132, 0.233, 0.29], [0.0; 3], 0.58, 0.37),
    ("Titanium ribs", [0.30, 0.38, 0.43], [0.0; 3], 0.47, 0.41),
    ("Relay ion cyan", [0.09, 0.80, 0.98], [0.04, 0.82, 0.97], 0.10, 0.28),
    ("Signal amber", [0.95, 0.37, 0.07], [0.63, 0.22, 0.02], 0.11, 0.41),
    ("Off-white ceramic", [0.57, 0.67, 0.69], [0.0; 3], 0.10, 0.79),
];

type Vertex = (Vec3, Vec3);
#[derive(Default)]
struct BuiltGeometry([Vec<Vertex>; FINISHES.len()]);

impl BuiltGeometry {
    fn cuboid(&mut self, material: usize, pos: [f32; 3], dims: [f32; 3], yaw: f32) {
        let h = Vec3::from_array(dims) * 0.5;
        let c = Vec3::from_array(pos);
        let rotation = glam::Quat::from_rotation_y(yaw);
        let faces = [
            (Vec3::X, Vec3::Y, Vec3::Z),
            (-Vec3::X, Vec3::Y, -Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (-Vec3::Y, Vec3::Z, -Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (-Vec3::Z, Vec3::X, -Vec3::Y),
        ];
        for (normal, u, v) in faces {
            let corners = [-u - v, u - v, u + v, -u + v];
            for i in [0, 1, 2, 0, 2, 3] {
                self.0[material].push((c + rotation * ((normal + corners[i]) * h), rotation * normal));
            }
        }
    }

    fn write_glb(self, path: &Path) -> Result<()> {
        let mut data = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();
        let mut primitives = Vec::new();
        for (material, vertices) in self.0.into_iter().enumerate() {
            if vertices.is_empty() { continue; }
            let mut attrs = serde_json::Map::new();
            for (attribute, positions) in [("POSITION", true), ("NORMAL", false)] {
                let start = data.len();
                let mut min = Vec3::splat(f32::INFINITY);
                let mut max = Vec3::splat(f32::NEG_INFINITY);
                for &(pos, normal) in &vertices {
                    let value = if positions { pos } else { normal };
                    min = min.min(value);
                    max = max.max(value);
                    for n in value.to_array() { data.extend_from_slice(&n.to_le_bytes()); }
                }
                let view = views.len();
                views.push(json!({
                    "buffer": 0, "byteOffset": start, "byteLength": data.len() - start, "target": 34962
                }));
                let mut accessor = json!({
                    "bufferView": view, "componentType": 5126, "count": vertices.len(), "type": "VEC3"
                });
                if positions {
                    accessor["min"] = json!(min.to_array());
                    accessor["max"] = json!(max.to_array());
                }
                attrs.insert(attribute.into(), json!(accessors.len()));
                accessors.push(accessor);
            }
            primitives.push(json!({ "attributes": attrs, "material": material }));
        }
        let materials: Vec<Value> = FINISHES.iter().map(|(name, color, glow, metallic, roughness)| json!({
            "name": name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [color[0], color[1], color[2], 1.0],
                "metallicFactor": metallic, "roughnessFactor": roughness
            },
            "emissiveFactor": glow
        })).collect();
        let mut manifest = serde_json::to_vec(&json!({
            "asset": {"version":"2.0", "generator":"Rust3D Relay QA"},
            "scene":0, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
            "meshes":[{"primitives":primitives}], "materials":materials,
            "buffers":[{"byteLength":data.len()}], "bufferViews":views, "accessors":accessors
        }))?;
        while manifest.len() % 4 != 0 { manifest.push(b' '); }
        let mut glb = Vec::with_capacity(28 + data.len() + manifest.len());
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&((28 + manifest.len() + data.len()) as u32).to_le_bytes());
        glb.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&manifest);
        glb.extend_from_slice(&(data.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&data);
        fs::write(path, glb)?;
        Ok(())
    }
}

fn place(project: &mut Project, scratch: &Path, name: &str, geometry: BuiltGeometry, collider: bool) -> Result<()> {
    let path = scratch.join(format!("{name}.glb"));
    geometry.write_glb(&path)?;
    let asset = project.import(&path)?;
    ensure!(!project.assets[asset].mesh.vertices.is_empty(), "Relay mesh {name} imported empty");
    let index = project.place(asset)?;
    if collider {
        project.actors[index].physics = Some(PhysicsSettings { collider: ColliderShape::Box, ..Default::default() });
    }
    Ok(())
}

/// Creates a saved `RELAY - Cold Signal` child in the caller-owned parent.
pub(super) fn stage_relay_level(root: &Path) -> Result<Project> {
    let mut project = Project::create_with_starter(root, "RELAY - Cold Signal", Starter::Blank)?;
    let source = tempfile::tempdir()?;
    let mut deck = BuiltGeometry::default();
    deck.cuboid(DARK, [0., -0.23, -3.1], [14., 0.46, 18.8], 0.);
    for n in 0..9 {
        let z = 5.0 - n as f32 * 2.08;
        deck.cuboid(STEEL, [0., -0.02, z], [3.1, 0.06, 1.98], 0.);
        for x in [-2.0, 2.0] {
            deck.cuboid(RIB, [x, 0.006, z], [0.12, 0.024, 2.01], 0.);
            deck.cuboid(TEAL, [x, 0.026, z + 0.33], [0.056, 0.012, 0.73], 0.);
        }
    }
    for z in [4.05, 4.30, 4.55, -9.5, -9.75] {
        deck.cuboid(AMBER, [0., 0.025, z], [3.10, 0.01, 0.08], 0.);
    }
    place(&mut project, source.path(), "01 Transit deck", deck, false)?;

    for side in [-1.0_f32, 1.0] {
        let mut walls = BuiltGeometry::default();
        let x = side * 4.8;
        walls.cuboid(DARK, [x, 0.32, -5.3], [1.2, 0.65, 14.3], 0.);
        for z in [-10.95, -8.5, -6.05, -3.60, -1.15, 1.30] {
            walls.cuboid(STEEL, [x, 1.03, z], [1.13, 2.06, 2.33], 0.);
            walls.cuboid(RIB, [x, 1.09, z + 1.16], [1.32, 2.15, 0.16], 0.);
            walls.cuboid(TEAL, [x - 0.59 * side, 1.65, z], [0.04, 0.032, 1.75], 0.);
            for tick in [-0.60, -0.30, 0.0, 0.30, 0.60] {
                walls.cuboid(DARK, [x - 0.584 * side, 0.76, z + tick], [0.036, 0.28, 0.12], 0.);
            }
        }
        place(&mut project, source.path(), if side < 0. { "02 Port machinery" } else { "03 Starboard machinery" }, walls, true)?;
    }

    let mut hurdle = BuiltGeometry::default();
    hurdle.cuboid(STEEL, [0., 0.17, -1.50], [3.4, 0.34, 0.30], 0.);
    hurdle.cuboid(AMBER, [0., 0.37, -1.50], [3.4, 0.06, 0.30], 0.);
    for x in [-1.25, -0.75, -0.25, 0.25, 0.75, 1.25] {
        hurdle.cuboid(CERAMIC, [x, 0.21, -1.349], [0.20, 0.11, 0.002], 0.);
    }
    place(&mut project, source.path(), "05 Jump interlock", hurdle, true)?;

    let mut gate = BuiltGeometry::default();
    gate.cuboid(DARK, [0., 1.8, -12.22], [10.8, 3.6, 0.44], 0.);
    gate.cuboid(STEEL, [0., 1.7, -11.95], [3.62, 3.4, 0.16], 0.);
    for side in [-1.0_f32, 1.] {
        gate.cuboid(CERAMIC, [side * 1.91, 1.44, -8.50], [0.42, 2.88, 0.60], 0.);
        gate.cuboid(TEAL, [side * 1.91, 1.36, -8.17], [0.115, 2.03, 0.05], 0.);
        gate.cuboid(AMBER, [side * 3.70, 2.08, -11.98], [0.28, 0.065, 0.065], 0.);
    }
    gate.cuboid(RIB, [0., 2.94, -8.50], [4.23, 0.30, 0.65], 0.);
    gate.cuboid(TEAL, [0., 2.94, -8.159], [3.2, 0.063, 0.045], 0.);
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.;
        gate.cuboid(TEAL, [a.cos() * 1.08, 0.039, -8. + a.sin() * 1.08], [0.45, 0.019, 0.11], -a - std::f32::consts::FRAC_PI_2);
    }
    // The gate itself is visual only. Its access corridor stays clear even on the world AABB solver.
    place(&mut project, source.path(), "04 Relay checkpoint", gate, false)?;

    let index = project.place_scene_actor(SceneActorKind::DirectionalLight, Vec3::new(0., 6., 3.))?;
    project.actors[index].name = "Cold overhead key".into();
    project.actors[index].rotation = Vec3::new(-61., -35., 0.);
    if let Some(SceneActor::DirectionalLight(light)) = &mut project.actors[index].scene {
        light.color = [0.66, 0.81, 0.95];
        light.intensity = 1.65;
        light.live_shadows = Some(true);
        light.shadow_source_size = Some(3.0);
    }
    for (name, pos, color, intensity, range) in [
        ("Cyan rim at checkpoint", [0., 2.6, -8.0], [0.17, 0.82, 1.0], 3.6, 7.0),
        ("Amber maintenance bounce", [-3.1, 1.4, -4.0], [1., 0.36, 0.1], 1.5, 5.7),
        ("Cool transit fill", [2.6, 3.2, 1.8], [0.37, 0.61, 1.0], 1.8, 8.0),
    ] {
        let index = project.place_scene_actor(SceneActorKind::PointLight, Vec3::from_array(pos))?;
        project.actors[index].name = name.into();
        if let Some(SceneActor::PointLight(light)) = &mut project.actors[index].scene {
            light.color = color;
            light.intensity = intensity;
            light.range = range;
        }
    }
    project.save()?;
    Project::open_existing(&project.root)
}

#[test]
fn relay_level_round_trips_real_geometry_and_lighting() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let project = stage_relay_level(dir.path())?;
    assert_eq!(project.actors.iter().filter(|a| a.physics.is_some()).count(), 3);
    assert_eq!(project.actors.iter().filter(|a| matches!(a.scene, Some(SceneActor::PointLight(_)))).count(), 3);
    assert!(project.assets.iter().map(|a| a.mesh.vertices.len()).sum::<usize>() < 9_000);
    assert!(project.assets.iter().any(|a| a.mesh.materials.iter().any(|m| m.emissive[1] > 0.75)));
    assert!(project.root.join(Project::MANIFEST).is_file());
    Ok(())
}
