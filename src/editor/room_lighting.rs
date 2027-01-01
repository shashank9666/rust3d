use super::*;
use crate::{
    light_bake::Fingerprint,
    project::{Mobility, SceneActor},
    room_light::{self, Bounds, Light, MeshInput, ProbeSet},
};
use anyhow::{ensure, Context, Result};
use std::{
    path::PathBuf,
    sync::{
        mpsc::{Receiver, TryRecvError},
        Arc,
    },
};

#[derive(Default)]
pub(super) struct RoomLighting {
    ready: Option<(u64, Arc<ProbeSet>)>,
    job: Option<Receiver<JobResult>>,
}

struct JobResult {
    live_key: u64,
    cache_key: u64,
    path: PathBuf,
    probes: Result<ProbeSet>,
}

struct Inputs<'a> {
    bounds: Vec<Bounds>,
    room_sky: Vec<Vec3>,
    spatial_rooms: Vec<bool>,
    visibility_rooms: Vec<bool>,
    extended_rooms: Vec<bool>,
    depth_rooms: Vec<bool>,
    hires_rooms: Vec<bool>,
    meshes: Vec<(usize, MeshInput<'a>, usize)>,
    lights: Vec<Light>,
    live_key: u64,
}

impl Inputs<'_> {
    fn cache_key(&self, root: &std::path::Path, assets: &[crate::project::Asset]) -> u64 {
        let mut key = Fingerprint::new();
        key.integer(self.live_key);
        let mut checked = std::collections::BTreeSet::new();
        for (index, _, _) in &self.meshes {
            if !checked.insert(*index) {
                continue;
            }
            let file = &assets[*index].file;
            // The content files are owned by the project. Static material
            // textures are fingerprinted with the copied asset's mtime & size
            // only at save/restore, never on the viewport hot path.
            if !file.is_empty() {
                if let Ok(m) = std::fs::metadata(root.join("Content").join(file)) {
                    key.integer(m.len());
                    if let Ok(d) = m.modified().and_then(|t| {
                        t.duration_since(std::time::UNIX_EPOCH)
                            .map_err(std::io::Error::other)
                    }) {
                        key.integer(d.as_secs());
                        key.integer(d.subsec_nanos() as u64);
                    }
                }
            }
        }
        key.finish()
    }
}

/// Bake only the existing saved level's room cache. Viewport and MRQ use the
/// same cache validation, including the copied assets' metadata.
pub(crate) fn run_headless_room_bake(project_path: &std::path::Path) -> Result<()> {
    let root = crate::project::Project::workspace_path(project_path).canonicalize()?;
    let project = crate::project::Project::open_existing(&root)?;
    let state = super::headless_graphics("headless room bake")?;
    let editor = Editor::from_project(Viewport::new_capture(&state), project)?;
    let inputs = editor.room_lighting_inputs()?.context("Enable Room Lighting on a Bounds Volume first")?;
    let cache_key = inputs.cache_key(&editor.project.root, &editor.project.assets);
    let adjusted = inputs.meshes.iter().map(|(_,m,i)| {
        editor.class_bake_mesh(*i,m.mesh)
    }).collect::<Vec<_>>();
    let geometry = inputs.meshes.iter().zip(&adjusted).map(|((_, m,_),overrides)| MeshInput {
        mesh: overrides.as_ref().unwrap_or(m.mesh), world:m.world, tint:m.tint,
    }).collect::<Vec<_>>();
    let start = std::time::Instant::now();
    let probes = room_light::bake_configured(
        &inputs.bounds, &geometry, &inputs.lights, &inputs.room_sky, &inputs.spatial_rooms,
        &inputs.extended_rooms, &inputs.depth_rooms, &inputs.hires_rooms, &inputs.visibility_rooms,
    )?;
    let path = editor.project.level_cache_path("room-lighting.re5cache");
    probes.save(&path, cache_key)?;
    let adapter = state.adapter.get_info();
    println!("Baked {} room probe(s) in {:.2}s using editor adapter {} ({:?}) -> {}",
        probes.probes.len(), start.elapsed().as_secs_f64(), adapter.name, adapter.backend, path.display());
    Ok(())
}

impl Editor {
    // Resolve slot factors only during real bakes. Ordinary cache lookups
    // below hash these factors without copying vertex or texture buffers.
    fn class_bake_mesh(&self, index:usize, original:&crate::mesh::Mesh) -> Option<crate::mesh::Mesh> {
        let actor = self.project.actors.get(index)?;
        let link = actor.world.class.as_ref()?;
        if link.materials.is_empty() && self.project.world.classes.get(&link.class)?.materials.is_empty() {
            return None;
        }
        let mut mesh = original.clone();
        for (slot,m) in mesh.materials.iter_mut().enumerate() {
            if let Some(factors)=self.project.class_surface(actor,slot){ factors.apply(m); }
        }
        Some(mesh)
    }

    fn room_lighting_inputs(&self) -> Result<Option<Inputs<'_>>> {
        let animated = |i| {
            self.project.blueprint.affects_actor(i)
                || self
                    .project
                    .sequence
                    .tracks
                    .get(&i)
                    .is_some_and(|keys| !keys.is_empty())
        };
        let mut bounds = Vec::new();
        let mut use_sky = Vec::new();
        let mut spatial_rooms = Vec::new();
        let mut visibility_rooms = Vec::new();
        let mut extended_rooms = Vec::new();
        let mut depth_rooms = Vec::new();
        let mut hires_rooms = Vec::new();
        for (i, a) in self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible)
        {
            if let Some(SceneActor::Volume(volume)) = a.scene {
                if !volume.room_lighting {
                    continue;
                }
                ensure!(
                    a.mobility == Mobility::Static
                        && !animated(i)
                        && a.rotation.abs().max_element() < 1e-4,
                    "Room volume must be Static, unanimated, with zero rotation: {}",
                    a.name
                );
                use_sky.push(volume.room_sky);
                spatial_rooms.push(volume.room_spatial_diffuse);
                visibility_rooms.push(volume.room_spatial_diffuse && volume.room_probe_visibility);
                extended_rooms.push(volume.room_extended_bounces);
                depth_rooms.push(volume.room_reflection_depth);
                hires_rooms.push(volume.room_reflection_depth && volume.room_reflection_high_detail);
                bounds.push(Bounds {
                    centre: a.position,
                    half: volume.size * a.effective_scale() * 0.5,
                });
            }
        }
        if bounds.is_empty() {
            return Ok(None);
        }
        room_light::validate_bounds(bounds.iter())?;
        let mut hash = Fingerprint::new();
        // Refresh derived caches made with the fixed local-bounce disk.
        hash.integer(0x4c4f_4341_4c42_3032);
        hash.integer(bounds.len() as u64);
        for b in &bounds {
            for x in b.centre.to_array().into_iter().chain(b.half.to_array()) {
                hash.float(x);
            }
        }
        let mut light_slots = 0;
        let mut meshes = Vec::new();
        let mut lights = Vec::new();
        let mut sky = Vec3::ZERO;
        for (i, a) in self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible)
        {
            let world = a.transform();
            if let Some(scene) = a.scene {
                if let SceneActor::SkyLight(light) = scene {
                    if a.mobility == Mobility::Static && !animated(i) {
                        sky = (sky + Vec3::from_array(light.color) * light.intensity)
                            .clamp(Vec3::ZERO, Vec3::splat(64.));
                    }
                }
                if matches!(
                    scene,
                    SceneActor::DirectionalLight(_)
                        | SceneActor::PointLight(_)
                        | SceneActor::SpotLight(_)
                        | SceneActor::RectLight(_)
                ) {
                    if light_slots < 8 && a.mobility == Mobility::Static && !animated(i) {
                        if let Some(l) = Light::from_actor(scene, world) {
                            l.signature(&mut hash);
                            lights.push(l);
                        }
                    }
                    light_slots += 1;
                }
                continue;
            }
            if a.mobility != Mobility::Static
                || animated(i)
                || a.has_skeletal_animation()
                || a.physics.is_some_and(|p| p.enabled)
            {
                continue;
            }
            let Some(asset) = self.project.assets.get(a.asset) else {
                continue;
            };
            let Some(gpu) = self.meshes.get(a.asset) else {
                continue;
            };
            if asset.mesh.vertices.is_empty() {
                continue;
            }
            let tint = Vec3::from_array(a.material_tint.unwrap_or([1.; 3]));
            let input = MeshInput {
                mesh: &asset.mesh,
                world,
                tint,
            };
            hash.integer(0xfeedfeed);
            hash.integer(a.asset as u64);
            hash.integer(Viewport::shadow_geometry_key(gpu));
            for x in world.to_cols_array().into_iter().chain(tint.to_array()) {
                hash.float(x);
            }
            for (slot,base) in asset.mesh.materials.iter().enumerate() {
                let mut edited;
                let m = if let Some(factors) = self.project.class_surface(a,slot) {
                    edited = base.clone();
                    factors.apply(&mut edited);
                    &edited
                } else { base };
                for f in m
                    .base_color
                    .into_iter()
                    .chain(m.emissive)
                    .chain(m.uv_tiling)
                    .chain([m.metallic, m.alpha_cutoff.unwrap_or(-1.)])
                {
                    hash.float(f);
                }
                hash.integer(u64::from(m.uses_blending()) | u64::from(m.unlit) << 1);
                if !m.uses_blending() && Vec3::from_array(m.emissive).max_element() > 1. {
                    // Primary diffuse samples now include emitter-area sampling.
                    hash.integer(0x454d_4954_4d49_5332);
                    if m.emissive_texture.as_ref().is_some_and(|map| map.image.width.max(map.image.height) > 1) {
                        hash.integer(0x454d_4954_4d41_534b);
                    }
                }
                // Level-zero filtering changes the derived cache only for
                // relevant linear samplers. Retain all-nearest cache keys.
                if !m.uses_blending() {
                    let filters = [
                        m.base_color_texture.as_ref(),
                        m.emissive_texture.as_ref(),
                        m.metal_rough_texture.as_ref().filter(|_| !m.unlit && m.metallic != 0.),
                    ];
                    for (slot, map) in filters.into_iter().enumerate() {
                        if map.is_some_and(|map| map.mag_linear && map.image.width.max(map.image.height) > 1) {
                            hash.integer(0x4649_4c54_4552_3100 + slot as u64);
                        }
                    }
                }
                // Only invalidate older scalar-only bakes that can use the map.
                if !m.uses_blending() && !m.unlit && m.metallic != 0. && m.metal_rough_texture.is_some() {
                    hash.integer(0x4d52_5f42_4c55_4531);
                }
            }
            meshes.push((a.asset, input, i));
        }
        let room_sky = use_sky.iter().map(|&enabled| if enabled { sky } else { Vec3::ZERO })
            .collect::<Vec<_>>();
        // Legacy caches remain valid when no room opts in. Hidden or dynamic
        // sky lights don't affect the signature or a baked probe.
        if use_sky.contains(&true) {
            // A nonzero skylight bake now interleaves the projected sky samples.
            // Do not invalidate projects without incoming sky energy.
            hash.integer(if room_sky.iter().any(|&v| v != Vec3::ZERO) {
                0x534b_595f_524f_4f33
            } else { 0x534b_595f_524f_4f4d });
            for &sky in &room_sky {
                for channel in sky.to_array() {
                    hash.float(channel);
                }
            }
        }
        if spatial_rooms.contains(&true) {
            // Bump only the spatial cache key when changing probe placement.
            hash.integer(0x5350_4154_4941_4c49);
            for &enabled in &spatial_rooms {
                hash.integer(u64::from(enabled));
            }
        }
        if visibility_rooms.contains(&true) {
            hash.integer(0x5649_5349_4249_4c31);
            for &enabled in &visibility_rooms { hash.integer(u64::from(enabled)); }
        }
        if extended_rooms.contains(&true) {
            hash.integer(0x45585442_4f554e31);
            for &enabled in &extended_rooms { hash.integer(u64::from(enabled)); }
        }
        if depth_rooms.contains(&true) {
            hash.integer(0x5245464c_44455031); // existing 32px depth mode
            for &enabled in &depth_rooms { hash.integer(u64::from(enabled)); }
        }
        if hires_rooms.contains(&true) {
            hash.integer(0x5245464c_48523131);
            for &enabled in &hires_rooms { hash.integer(u64::from(enabled)); }
        }
        Ok(Some(Inputs {
            bounds,
            room_sky,
            spatial_rooms,
            visibility_rooms,
            extended_rooms,
            depth_rooms,
            hires_rooms,
            meshes,
            lights,
            live_key: hash.finish(),
        }))
    }

    pub(super) fn active_room_lighting(&self) -> Option<Arc<ProbeSet>> {
        let (key, probes) = self.room_lighting.ready.as_ref()?;
        let inputs = self.room_lighting_inputs().ok()??;
        (*key == inputs.live_key).then(|| Arc::clone(probes))
    }

    pub(super) fn restore_room_lighting(&mut self) {
        let p = self.project.level_cache_path("room-lighting.re5cache");
        if !p.exists() {
            return;
        }
        let result = (|| {
            let inputs = self
                .room_lighting_inputs()?
                .context("No active room volumes")?;
            let cache_key = inputs.cache_key(&self.project.root, &self.project.assets);
            Ok::<_, anyhow::Error>(
                ProbeSet::load(&p, cache_key)?.map(|set| (inputs.live_key, Arc::new(set))),
            )
        })();
        match result {
            Ok(ready) => self.room_lighting.ready = ready,
            Err(e) => {
                self.status = (
                    false,
                    format!("Room cache inactive: {e:#}. Rebuild room lighting."),
                )
            }
        }
    }

    fn start_room_lighting(&mut self, ctx: egui::Context) -> Result<()> {
        ensure!(
            self.room_lighting.job.is_none(),
            "Room bake already running"
        );
        let inputs = self
            .room_lighting_inputs()?
            .context("Enable Room Lighting on a Bounds Volume first")?;
        let work = inputs
            .meshes
            .iter()
            .map(|(_, input,i)| (self.class_bake_mesh(*i,input.mesh).unwrap_or_else(||input.mesh.clone()), input.world, input.tint))
            .collect::<Vec<_>>();
        let live_key = inputs.live_key;
        let cache_key = inputs.cache_key(&self.project.root, &self.project.assets);
        let path = self.project.level_cache_path("room-lighting.re5cache");
        let bounds = inputs.bounds;
        let room_sky = inputs.room_sky;
        let spatial_rooms = inputs.spatial_rooms;
        let visibility_rooms = inputs.visibility_rooms;
        let extended_rooms = inputs.extended_rooms;
        let depth_rooms = inputs.depth_rooms;
        let hires_rooms = inputs.hires_rooms;
        let lights = inputs.lights;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("room lighting bake".into())
            .spawn(move || {
                let geometry = work
                    .iter()
                    .map(|(mesh, world, tint)| MeshInput {
                        mesh,
                        world: *world,
                        tint: *tint,
                    })
                    .collect::<Vec<_>>();
                let probes = room_light::bake_configured(
                    &bounds, &geometry, &lights, &room_sky, &spatial_rooms,
                    &extended_rooms, &depth_rooms, &hires_rooms, &visibility_rooms,
                );
                let _ = tx.send(JobResult {
                    live_key,
                    cache_key,
                    path,
                    probes,
                });
                ctx.request_repaint();
            })?;
        self.room_lighting.job = Some(rx);
        self.status = (true, "Baking room lighting in the background…".into());
        Ok(())
    }

    pub(super) fn poll_room_lighting(&mut self) {
        let Some(rx) = &self.room_lighting.job else {
            return;
        };
        let completed = match rx.try_recv() {
            Ok(item) => Ok(item),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Room lighting worker stopped")),
        };
        self.room_lighting.job = None;
        let result = (|| {
            let job = completed?;
            let probes = job.probes?;
            let Some(inputs) = self.room_lighting_inputs()? else {
                anyhow::bail!("Room volumes changed during bake");
            };
            let live_key = inputs.live_key;
            ensure!(
                live_key == job.live_key
                    && job.path == self.project.level_cache_path("room-lighting.re5cache")
                    && inputs.cache_key(&self.project.root, &self.project.assets) == job.cache_key,
                "Scene changed during bake; rebuild after your edits"
            );
            probes.save(&job.path, job.cache_key)?;
            self.status = (true, format!("Baked {} room probe(s)", probes.probes.len()));
            self.room_lighting.ready = Some((live_key, Arc::new(probes)));
            Ok::<_, anyhow::Error>(())
        })();
        if let Err(e) = result {
            self.status = (false, format!("Room lighting bake failed: {e:#}"));
        }
    }

    pub(super) fn room_lighting_menu(&mut self, ui: &mut egui::Ui, q: &str) {
        use super::menu_catalog::matches;
        let category = "REFLECTIONS";
        let build = matches(q, category, "Bake Room Lighting");
        let clear = matches(q, category, "Clear Room Lighting");
        if !(build || clear) {
            return;
        }
        menu_section(ui, category);
        let cache = self.project.level_cache_path("room-lighting.re5cache");
        let busy = self.room_lighting.job.is_some();
        if build && ui.add_enabled(!busy,egui::Button::new("Bake Room Lighting")).on_hover_text(
            "Bakes soft local reflections and diffuse bounce from static lights/opaque meshes into each enabled Bounds Volume."
        ).clicked(){
            if let Err(e)=self.start_room_lighting(ui.ctx().clone()) {self.status=(false,format!("{e:#}"));}
            ui.close_menu();
        }
        if clear
            && ui
                .add_enabled(
                    cache.exists() && !busy,
                    egui::Button::new("Clear Room Lighting"),
                )
                .clicked()
        {
            match std::fs::remove_file(cache) {
                Ok(()) => {
                    self.room_lighting.ready = None;
                    self.status = (true, "Cleared baked room lighting".into());
                }
                Err(e) => self.status = (false, format!("Room cache could not be cleared: {e}")),
            }
            ui.close_menu();
        }
        if busy {
            ui.small("Baking in the background…");
        } else if self.room_lighting.ready.is_some() {
            ui.weak(if self.active_room_lighting().is_some() {
                "Active in viewport and movie export"
            } else {
                "Scene changed; rebake to refresh room lighting"
            });
        } else {
            ui.weak("Set Room Lighting on a Bounds Volume in each room.");
        }
    }
}

#[test]
#[ignore = "requires the native editor's Details UI and a wgpu adapter"]
fn room_bake_options_reopen_and_invalidate_cache_when_edited() -> Result<()> {
    use crate::project::SceneActorKind;
    let state = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let room = app.project.place_scene_actor(SceneActorKind::Volume, Vec3::ZERO)?;
    let sky = app.project.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
    app.project.actors[sky].mobility = Mobility::Static;
    let Some(SceneActor::Volume(volume)) = &mut app.project.actors[room].scene else { unreachable!() };
    volume.room_lighting = true;
    let legacy_json = serde_json::to_value(*volume)?;
    assert!(legacy_json.get("room_sky").is_none() && legacy_json.get("room_spatial_diffuse").is_none() && legacy_json.get("room_extended_bounces").is_none() && legacy_json.get("room_reflection_depth").is_none() && legacy_json.get("room_reflection_high_detail").is_none());
    app.selected_actor = Some(room);
    let ctx = egui::Context::default();
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 900.))),
            events,
            ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| app.actor_details(ui)); });
    };
    let config = |app: &Editor| -> Result<(Vec<Vec3>, u64)> {
        let inputs = app.room_lighting_inputs()?.context("Expected one room volume")?;
        Ok((inputs.room_sky, inputs.live_key))
    };
    let (legacy, original) = config(&app)?;
    assert_eq!(legacy, [Vec3::ZERO]);
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-bake-room-sky")))
        .context("Sky bake Details control must be visible")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE },
        ]);
    }
    let (values, enabled) = config(&app)?;
    assert!(values[0].min_element() > 0.);
    assert_ne!(enabled, original);
    let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-room-spatial-diffuse")))
        .context("Spatial room Details control must be visible")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE },
        ]);
    }
    let spatial = config(&app)?.1;
    assert_ne!(spatial, enabled);
    assert_eq!(app.room_lighting_inputs()?.unwrap().spatial_rooms, [true]);
    draw(&mut app, vec![]);
    let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-room-probe-visibility")))
        .context("Probe visibility Details control must be visible")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
    }
    assert_eq!(app.room_lighting_inputs()?.unwrap().visibility_rooms, [true]);
    assert_ne!(config(&app)?.1, spatial);
    let before_extended = config(&app)?.1;
    draw(&mut app, vec![]);
    let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-room-extended-bounces")))
        .context("Extended bounce Details control must be visible")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
    }
    assert_eq!(app.room_lighting_inputs()?.unwrap().extended_rooms, [true]);
    assert_ne!(config(&app)?.1, before_extended);
    let before_depth = config(&app)?.1;
    draw(&mut app, vec![]);
    let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-room-reflection-depth")))
        .context("Depth reflection Details control must be visible")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
    }
    assert_eq!(app.room_lighting_inputs()?.unwrap().depth_rooms, [true]);
    assert_ne!(config(&app)?.1, before_depth);
    let before_hires = config(&app)?.1;
    assert_eq!(app.room_lighting_inputs()?.unwrap().hires_rooms, [false]);
    draw(&mut app, vec![]);
    let pos = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-room-reflection-high-detail")))
        .context("High detail reflection control must be visible")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }]);
    }
    assert_eq!(app.room_lighting_inputs()?.unwrap().hires_rooms, [true]);
    assert_ne!(config(&app)?.1, before_hires);
    // Switching back to 32px restores the exact previous cache identity.
    let Some(SceneActor::Volume(v)) = &mut app.project.actors[room].scene else { unreachable!() };
    v.room_reflection_high_detail = false;
    assert_eq!(config(&app)?.1, before_hires);
    let Some(SceneActor::Volume(v)) = &mut app.project.actors[room].scene else { unreachable!() };
    v.room_reflection_high_detail = true;
    assert!(app.save());
    let loaded = Project::open_existing(&app.project.root)?;
    assert!(matches!(loaded.actors[room].scene, Some(SceneActor::Volume(v)) if v.room_lighting && v.room_sky && v.room_spatial_diffuse && v.room_probe_visibility && v.room_extended_bounces && v.room_reflection_depth && v.room_reflection_high_detail));
    app.project.actors[sky].visible = false;
    assert_eq!(config(&app)?.0, [Vec3::ZERO]);
    assert_ne!(config(&app)?.1, spatial);
    app.project.actors[sky].visible = true;
    app.project.actors[sky].mobility = Mobility::Movable;
    assert_eq!(config(&app)?.0, [Vec3::ZERO]);
    Ok(())
}
