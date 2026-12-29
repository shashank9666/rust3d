//! Editable, compact first-person service tunnel used by the Last Shift playtest.
//! Architectural shell is authored here; its maps and the dressed props are external scans.
use crate::physics::{ColliderShape, PhysicsSettings};
use crate::project::{Project, SceneActor, SceneActorKind, Starter};
use anyhow::{ensure, Context, Result};
use glam::{Quat, Vec3};
use serde_json::{json, Value};
use std::{fs, path::Path};

const CONCRETE: usize = 0;
const FLOOR: usize = 1;
const IRON: usize = 2;
const PAINT: usize = 3;
const COOL: usize = 4;
const AMBER: usize = 5;
const RED: usize = 6;
const TUBE: usize = 7;
const METAL: usize = 8;
const EXIT_STEEL: usize = 9;

#[derive(Default)]
struct Shell([Vec<[f32; 8]>; 10]);

impl Shell {
    fn cube(&mut self, material: usize, center: [f32; 3], size: [f32; 3]) {
        let center = Vec3::from_array(center);
        let half = Vec3::from_array(size) * 0.5;
        let axes = [
            (Vec3::X, Vec3::Y, Vec3::Z), (-Vec3::X, Vec3::Y, -Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X), (-Vec3::Y, Vec3::Z, -Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y), (-Vec3::Z, Vec3::X, -Vec3::Y),
        ];
        for (n, u, v) in axes {
            for i in [0, 1, 2, 0, 2, 3] {
                let s = if i == 1 || i == 2 { 1.0 } else { -1.0 };
                let t = if i == 2 || i == 3 { 1.0 } else { -1.0 };
                let p = center + (n + u * s + v * t) * half;
                self.0[material].push([p.x, p.y, p.z, n.x, n.y, n.z, p.dot(u) * 0.333, -p.dot(v) * 0.333]);
            }
        }
    }

    fn add_materials(concrete_start: Option<usize>, metal_start: Option<usize>) -> Vec<Value> {
        [
            ("Poly Haven · Dirty Concrete walls", [0.76, 0.79, 0.77], [0.; 3], 0.0, 0.93),
            ("Poly Haven · Dirty Concrete stained deck", [0.42, 0.46, 0.43], [0.; 3], 0.0, 0.88),
            ("Oxidized galvanized steel", [0.085, 0.11, 0.115], [0.; 3], 0.77, 0.65),
            ("Faded safety ochre", [0.65, 0.30, 0.038], [0.; 3], 0.20, 0.74),
            ("Status · cool white", [0.42, 0.82, 0.86], [0.16, 0.72, 0.78], 0.0, 0.31),
            ("Status · amber", [0.97, 0.44, 0.09], [0.88, 0.25, 0.02], 0.0, 0.43),
            ("Status · emergency red", [0.88, 0.15, 0.10], [0.80, 0.045, 0.025], 0.0, 0.43),
            ("Fluorescent diffuser", [0.75, 0.87, 0.88], [0.71, 0.82, 0.87], 0.0, 0.46),
            ("Dusty enamel enclosure", [0.22, 0.28, 0.23], [0.; 3], 0.52, 0.62),
            ("Poly Haven · Rusty Metal Sheet", [0.60, 0.63, 0.59], [0.; 3], 1.0, 0.88),
        ].into_iter().enumerate().map(|(i, (name, color, emission, metal, rough))| {
            let mut m = json!({"name":name, "pbrMetallicRoughness":{
                "baseColorFactor":[color[0], color[1], color[2], 1.],
                "metallicFactor":metal, "roughnessFactor":rough}, "emissiveFactor":emission});
            let base = match i {
                CONCRETE | FLOOR => concrete_start,
                EXIT_STEEL => metal_start,
                _ => None,
            };
            if let Some(base) = base {
                m["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index":base});
                m["pbrMetallicRoughness"]["metallicRoughnessTexture"] = json!({"index":base+2});
                m["pbrMetallicRoughness"]["metallicFactor"] = json!(1.);
                m["normalTexture"] = json!({"index":base+1,"scale":0.76});
                m["occlusionTexture"] = json!({"index":base+2,"strength":0.8});
            }
            m
        }).collect()
    }

    fn write(self, out: &Path, assets: &Path) -> Result<()> {
        let mut data = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();
        let mut primitives = Vec::new();
        for (material, vertices) in self.0.into_iter().enumerate() {
            if vertices.is_empty() { continue; }
            let mut attrs = serde_json::Map::new();
            for (attribute, offset, count) in [("POSITION", 0, 3), ("NORMAL", 3, 3), ("TEXCOORD_0", 6, 2)] {
                let start = data.len();
                let mut min = Vec3::splat(f32::INFINITY);
                let mut max = Vec3::splat(f32::NEG_INFINITY);
                for vertex in &vertices {
                    if offset == 0 {
                        let p = Vec3::new(vertex[0], vertex[1], vertex[2]);
                        min = min.min(p);
                        max = max.max(p);
                    }
                    for f in &vertex[offset..offset+count] { data.extend_from_slice(&f.to_le_bytes()); }
                }
                let view = views.len();
                views.push(json!({"buffer":0,"byteOffset":start,"byteLength":data.len()-start,"target":34962}));
                let mut a = json!({"bufferView":view,"componentType":5126,"count":vertices.len(),
                    "type": if count==3 {"VEC3"} else {"VEC2"}});
                if offset == 0 {
                    a["min"] = json!(min.to_array());
                    a["max"] = json!(max.to_array());
                }
                attrs.insert(attribute.into(), json!(accessors.len()));
                accessors.push(a);
            }
            primitives.push(json!({"attributes":attrs, "material":material}));
        }
        let mut images = Vec::new();
        // Embed each credited image set only in the meshes that use it.
        let has_concrete = primitives.iter().any(|p| p["material"] == CONCRETE || p["material"] == FLOOR);
        let has_exit_steel = primitives.iter().any(|p| p["material"] == EXIT_STEEL);
        let mut concrete_start = None;
        let mut metal_start = None;
        for (used, prefix, index) in [
            (has_concrete,"dirty_concrete",&mut concrete_start),
            (has_exit_steel,"rusty_metal_sheet",&mut metal_start),
        ] {
            if !used { continue; }
            *index = Some(images.len());
            for suffix in ["diff","nor_gl","arm"] {
                let name = format!("{prefix}_{suffix}_1k.jpg");
                let path = assets.join(&name);
                let bytes = fs::read(&path).with_context(|| format!("Read licensed texture {}", path.display()))?;
                let start = data.len();
                data.extend_from_slice(&bytes);
                views.push(json!({"buffer":0,"byteOffset":start,"byteLength":bytes.len()}));
                images.push(json!({"name":name,"bufferView":views.len()-1,"mimeType":"image/jpeg"}));
                while data.len()%4 != 0 { data.push(0); }
            }
        }
        let materials = Self::add_materials(concrete_start, metal_start);
        let mut header = serde_json::to_vec(&json!({
            "asset":{"version":"2.0","generator":"Rust3D Last Shift QA stage"},
            "scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":primitives}],"materials":materials,
            "images":images,"textures":(0..images.len()).map(|n| json!({"source":n})).collect::<Vec<_>>(),
            "buffers":[{"byteLength":data.len()}],"bufferViews":views,"accessors":accessors
        }))?;
        while header.len()%4 != 0 { header.push(b' '); }
        let mut glb = Vec::with_capacity(28+header.len()+data.len());
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&((28+header.len()+data.len()) as u32).to_le_bytes());
        glb.extend_from_slice(&(header.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&header);
        glb.extend_from_slice(&(data.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&data);
        fs::write(out, glb)?;
        Ok(())
    }
}

fn place_shell(project: &mut Project, scratch: &Path, assets: &Path, name: &str, shape: Shell, collider: bool) -> Result<usize> {
    let path = scratch.join(format!("{name}.glb"));
    shape.write(&path, assets)?;
    let asset = project.import(&path).with_context(|| format!("Import tunnel mesh {name}"))?;
    let id = project.place(asset)?;
    if collider {
        project.actors[id].physics = Some(PhysicsSettings { collider: ColliderShape::Box, ..Default::default() });
    }
    Ok(id)
}

fn place_prop(project: &mut Project, asset: usize, label: &str, place: [f32; 3], height: f32, yaw: f32) -> Result<()> {
    let (lo, hi) = project.assets[asset].mesh.bounds().context("Missing bounds on imported prop")?;
    ensure!(hi.y-lo.y > 0.001 && lo.is_finite() && hi.is_finite(), "Invalid prop bounds for {label}");
    let centered_base = Vec3::new((lo.x+hi.x)*0.5, lo.y, (lo.z+hi.z)*0.5);
    let s = height / (hi.y-lo.y);
    let id = project.place(asset)?;
    let actor = &mut project.actors[id];
    actor.name = label.into();
    actor.position = Vec3::from_array(place) - Quat::from_rotation_y(yaw.to_radians()) * (centered_base * s);
    actor.rotation.y = yaw;
    actor.set_effective_scale(Vec3::splat(s));
    actor.physics = Some(PhysicsSettings { collider: ColliderShape::Box, ..Default::default() });
    Ok(())
}

fn spot(project: &mut Project, name: &str, pos: [f32; 3], rotation: [f32; 3],
        color: [f32; 3], strength: f32, range: f32, cone: f32) -> Result<()> {
    let id = project.place_scene_actor(SceneActorKind::SpotLight, Vec3::from_array(pos))?;
    let actor = &mut project.actors[id];
    actor.name = name.into();
    actor.rotation = Vec3::from_array(rotation);
    if let Some(SceneActor::SpotLight(light)) = actor.scene.as_mut() {
        light.color = color;
        light.intensity = strength;
        light.range = range;
        light.cone_deg = cone;
        light.live_shadows = Some(true);
        light.shadow_source_size = Some(0.065);
    }
    Ok(())
}

/// Creates Last Shift as a new child project and verifies the native save/open path.
pub(super) fn stage_horror_level(root: &Path, assets: &Path) -> Result<Project> {
    let mut project = Project::create_with_starter(root, "Last Shift", Starter::Blank)?;
    let scratch = tempfile::tempdir()?;
    let temp = scratch.path();
    let mut structural = Shell::default();
    structural.cube(FLOOR, [0., -0.19, -3.9], [5.72, 0.38, 19.4]);
    structural.cube(CONCRETE, [0., 3.34, -3.9], [5.72, 0.33, 19.4]);
    place_shell(&mut project,temp,assets,"01 Stained deck and slabs",structural,false)?;
    for side in [-1.0_f32,1.0] {
        let mut wall = Shell::default();
        wall.cube(CONCRETE, [side*2.66, 1.61, -3.9], [0.40, 3.22, 19.4]);
        place_shell(&mut project,temp,assets,if side < 0. {"02 Port poured concrete wall"} else {"03 Starboard poured concrete wall"},wall,true)?;
    }
    for (z, name) in [(5.58,"04 Entry bulkhead"),(-13.48,"05 End bulkhead")] {
        let mut wall = Shell::default();
        wall.cube(CONCRETE,[0.,1.6,z],[4.95,3.22,0.28]);
        place_shell(&mut project,temp,assets,name,wall,true)?;
    }

    let mut trims = Shell::default();
    for side in [-1.0_f32,1.0] {
        trims.cube(IRON,[side*2.40,0.12,-4.0],[0.14,0.24,18.9]);
        for (h, x, w) in [(2.90,2.39,0.11),(2.73,2.40,0.07),(2.61,2.40,0.05)] {
            trims.cube(METAL,[side*x,h,-3.9],[w,w,18.9]);
        }
        for z in [4.4,0.4,-3.6,-7.6,-11.6] {
            trims.cube(CONCRETE,[side*2.31,1.60,z],[0.32,3.12,0.35]);
            trims.cube(IRON,[side*2.14,0.37,z],[0.10,0.71,0.37]);
            for y in [0.18,0.32,0.46,0.60] {
                trims.cube(PAINT,[side*2.086,y,z],[0.011,0.046,0.34]);
            }
            trims.cube(IRON,[side*2.33,2.75,z-0.22],[0.20,0.51,0.04]);
        }
    }
    for z in [4.4,0.4,-3.6,-7.6,-11.6] {
        trims.cube(CONCRETE,[0.,3.01,z],[4.64,0.35,0.34]);
    }
    for z in [4.2,0.21,-4.18,-8.52,-11.84] {
        trims.cube(IRON,[0.,0.005,z],[1.35,0.01,0.17]);
        for x in [-0.58,-0.45,-0.32,-0.19,-0.06,0.07,0.20,0.33,0.46,0.59] {
            trims.cube(METAL,[x,0.012,z],[0.018,0.011,0.15]);
        }
    }
    place_shell(&mut project,temp,assets,"06 Framing, conduit and drain covers",trims,false)?;

    let mut fixtures = Shell::default();
    for (x, z, mat) in [(-0.55,2.43,TUBE),(0.18,-1.23,TUBE),(-0.61,-5.99,TUBE),(0.36,-9.55,AMBER)] {
        fixtures.cube(IRON,[x,3.10,z],[1.14,0.17,0.28]);
        fixtures.cube(mat,[x,3.001,z],[0.95,0.034,0.14]);
        for post in [-0.49,0.49] {
            fixtures.cube(METAL,[x+post,2.98,z],[0.04,0.085,0.24]);
        }
    }
    place_shell(&mut project,temp,assets,"07 Hung service lighting",fixtures,false)?;

    for (side, z, label, signal) in [
        (1.0_f32,1.4,"08 RESET · wall isolator",AMBER),
        (-1.0_f32,-5.5,"09 BREAKER · remote panel",RED),
    ] {
        let mut shape = Shell::default();
        shape.cube(IRON,[side*2.30,1.29,z],[0.25,0.79,0.72]);
        shape.cube(METAL,[side*2.14,1.29,z],[0.12,0.69,0.62]);
        shape.cube(IRON,[side*2.071,1.42,z],[0.027,0.18,0.37]);
        for row in [-0.12,0.,0.12] {
            shape.cube(if row==0. {signal} else {COOL},[side*2.049,1.43,z+row],[0.020,0.045,0.048]);
        }
        shape.cube(PAINT,[side*2.046,1.13,z+0.15],[0.030,0.10,0.17]);
        shape.cube(IRON,[side*2.001,1.17,z+0.15],[0.061,0.045,0.045]);
        shape.cube(IRON,[side*2.29,2.19,z],[0.06,1.18,0.08]);
        place_shell(&mut project,temp,assets,label,shape,false)?;
    }

    let mut exit = Shell::default();
    for x in [-1.37,1.37] {
        exit.cube(METAL,[x,1.28,-12.36],[0.23,2.57,0.28]);
        exit.cube(AMBER,[x,1.48,-12.211],[0.067,0.58,0.018]);
    }
    exit.cube(IRON,[0.,2.54,-12.36],[2.92,0.22,0.31]);
    exit.cube(RED,[0.,2.53,-12.188],[0.43,0.078,0.033]);
    place_shell(&mut project,temp,assets,"10 Extraction bulkhead frame",exit,false)?;
    let mut leaf = Shell::default();
    leaf.cube(EXIT_STEEL,[0.,1.18,-12.57],[2.49,2.37,0.12]);
    leaf.cube(IRON,[0.,1.17,-12.497],[0.045,2.29,0.023]);
    for x in [-0.21,0.21] {
        leaf.cube(IRON,[x,1.20,-12.45],[0.06,0.29,0.072]);
    }
    place_shell(&mut project,temp,assets,"Exit shutter",leaf,true)?;

    let crate_path = assets.join("old_military_crate_closed.glb");
    let crate_asset = project.import(&crate_path).with_context(|| format!("Import {}", crate_path.display()))?;
    let barrel_path = assets.join("barrel_03.glb");
    let barrel = project.import(&barrel_path).with_context(|| format!("Import {}", barrel_path.display()))?;
    for (asset, label, where_, tall, yaw) in [
        (crate_asset,"Scan · entry stores",[-1.55,0.,2.63],0.26,-12.),
        (barrel,"Scan · drainage drum",[-1.88,0.,-1.49],0.79,14.),
        (crate_asset,"Scan · station storage A",[1.56,0.,-4.28],0.28,6.),
        (crate_asset,"Scan · station storage B",[1.58,0.28,-4.30],0.24,-5.),
        (barrel,"Scan · decommissioned drum",[1.83,0.,-7.27],0.80,117.),
        (crate_asset,"Scan · exit tools",[-1.55,0.,-11.47],0.28,-19.),
    ] {
        place_prop(&mut project,asset,label,where_,tall,yaw)?;
    }

    for (name, pos, rot, color, power, range, cone) in [
        ("Entrance fluorescent pool",[-0.54,2.93,2.42],[-72.,12.,0.],[0.74,0.86,0.90],13.0,5.3,66.),
        ("Service cross-light",[0.18,2.94,-1.23],[-62.,-13.,0.],[0.79,0.86,0.72],9.0,4.9,60.),
        ("Breaker fluorescent pool",[-0.61,2.93,-5.99],[-65.,22.,0.],[0.62,0.83,0.91],9.7,5.2,64.),
        ("Exit emergency pool",[0.36,2.96,-9.55],[-61.,-12.,0.],[1.00,0.52,0.20],12.4,6.2,63.),
    ] {
        spot(&mut project,name,pos,rot,color,power,range,cone)?;
    }
    for (name,pos,col,power,range) in [
        ("Reset panel bounce",[1.66,1.52,1.4],[1.0,0.61,0.20],2.3,2.7),
        ("Breaker status bounce",[-1.67,1.52,-5.5],[0.94,0.18,0.09],1.7,2.5),
        ("Exit door lamp",[0.0,2.32,-12.01],[1.0,0.22,0.11],2.4,2.9),
        ("Spill behind exit",[0.0,1.6,-13.07],[0.36,0.63,0.82],2.2,0.75),
        ("Dark-safe eye-height ambient",[0.1,1.85,3.25],[0.54,0.68,0.77],1.7,5.2),
    ] {
        let id = project.place_scene_actor(SceneActorKind::PointLight, Vec3::from_array(pos))?;
        project.actors[id].name = name.into();
        if let Some(SceneActor::PointLight(l)) = &mut project.actors[id].scene {
            l.color=col; l.intensity=power; l.range=range;
        }
    }
    let id = project.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
    project.actors[id].name = "Enclosed ambient baseline".into();
    if let Some(SceneActor::SkyLight(l)) = &mut project.actors[id].scene {
        l.color = [0.59,0.69,0.75];
        l.intensity = 0.16;
    }
    let id = project.place_scene_actor(SceneActorKind::HeightFog, Vec3::ZERO)?;
    project.actors[id].name = "Service dust · local-lit haze".into();
    if let Some(SceneActor::HeightFog(f)) = &mut project.actors[id].scene {
        f.color = [0.145,0.182,0.205];
        f.density = 0.010;
        f.falloff = 0.14;
        f.spotlight_scattering = 0.48;
    }

    project.save()?;
    let reopened = Project::open_existing(&project.root)?;
    ensure!(reopened.actors.iter().filter(|a| a.physics.is_some()).count()==11,
        "Last Shift wall collision did not survive project reopening");
    ensure!(reopened.assets.iter().any(|a| a.mesh.materials.iter().any(|m| m.normal_texture.is_some())),
        "Last Shift has no loaded normal maps");
    Ok(reopened)
}
