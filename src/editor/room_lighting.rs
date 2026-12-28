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
    meshes: Vec<(usize, MeshInput<'a>)>,
    lights: Vec<Light>,
    live_key: u64,
}

impl Inputs<'_> {
    fn cache_key(&self, root: &std::path::Path, assets: &[crate::project::Asset]) -> u64 {
        let mut key = Fingerprint::new();
        key.integer(self.live_key);
        let mut checked = std::collections::BTreeSet::new();
        for (index, _) in &self.meshes {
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
    let geometry = inputs.meshes.into_iter().map(|(_, mesh)| mesh).collect::<Vec<_>>();
    let start = std::time::Instant::now();
    let probes = room_light::bake(&inputs.bounds, &geometry, &inputs.lights)?;
    let path = editor.project.level_cache_path("room-lighting.re5cache");
    probes.save(&path, cache_key)?;
    let adapter = state.adapter.get_info();
    println!("Baked {} room probe(s) in {:.2}s using editor adapter {} ({:?}) -> {}",
        probes.probes.len(), start.elapsed().as_secs_f64(), adapter.name, adapter.backend, path.display());
    Ok(())
}

impl Editor {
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
        hash.integer(bounds.len() as u64);
        for b in &bounds {
            for x in b.centre.to_array().into_iter().chain(b.half.to_array()) {
                hash.float(x);
            }
        }
        let mut light_slots = 0;
        let mut meshes = Vec::new();
        let mut lights = Vec::new();
        for (i, a) in self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible)
        {
            let world = a.transform();
            if let Some(scene) = a.scene {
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
            for m in &asset.mesh.materials {
                for f in m
                    .base_color
                    .into_iter()
                    .chain(m.emissive)
                    .chain(m.uv_tiling)
                    .chain([m.metallic, m.alpha_cutoff.unwrap_or(-1.)])
                {
                    hash.float(f);
                }
                hash.integer(u64::from(m.alpha_blend) | u64::from(m.unlit) << 1);
            }
            meshes.push((a.asset, input));
        }
        Ok(Some(Inputs {
            bounds,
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
            .map(|(_, input)| (input.mesh.clone(), input.world, input.tint))
            .collect::<Vec<_>>();
        let live_key = inputs.live_key;
        let cache_key = inputs.cache_key(&self.project.root, &self.project.assets);
        let path = self.project.level_cache_path("room-lighting.re5cache");
        let bounds = inputs.bounds;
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
                let probes = room_light::bake(&bounds, &geometry, &lights);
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
