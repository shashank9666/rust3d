use super::*;
use crate::{
    light_bake,
    project::{Mobility, SceneActor},
};
use anyhow::{ensure, Context as _, Result};
use glam::Mat4;
use std::sync::Arc;

#[derive(PartialEq)]
struct Caster {
    actor: usize,
    geometry_key: u64,
    transform: Mat4,
}

#[derive(PartialEq)]
struct Inputs {
    light_slot: usize,
    light_name: String,
    direction: Vec3,
    casters: Vec<Caster>,
}

impl Inputs {
    fn scene_key(&self) -> u64 {
        let mut hash = light_bake::Fingerprint::new();
        hash.integer(self.light_slot as u64);
        for value in self.direction.to_array() {
            hash.float(value);
        }
        hash.integer(self.casters.len() as u64);
        for caster in &self.casters {
            hash.integer(caster.geometry_key);
            for value in caster.transform.to_cols_array() {
                hash.float(value);
            }
        }
        hash.finish()
    }
}

pub(super) struct BakedLighting {
    inputs: Inputs,
    atlas: Arc<light_bake::Shadow>,
}

impl Editor {
    fn shadow_inputs(&self) -> Option<Inputs> {
        let animated = |index: usize| {
            self.project.blueprint.affects_actor(index)
                || self
                    .project
                    .sequence
                    .tracks
                    .get(&index)
                    .is_some_and(|keys| !keys.is_empty())
        };
        let (light_slot, (_, light)) = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, actor)| {
                actor.visible
                    && matches!(
                        actor.scene,
                        Some(
                            SceneActor::DirectionalLight(_)
                                | SceneActor::PointLight(_)
                                | SceneActor::SpotLight(_)
                                | SceneActor::RectLight(_)
                        )
                    )
            })
            .take(8)
            .enumerate()
            .find(|(_, (index, actor))| {
                actor.mobility == Mobility::Static
                    && !animated(*index)
                    && matches!(actor.scene, Some(SceneActor::DirectionalLight(_)))
            })?;
        let casters = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter_map(|(index, actor)| {
                if !actor.visible
                    || actor.mobility != Mobility::Static
                    || actor.scene.is_some()
                    || actor.physics.is_some_and(|s| s.enabled)
                    || actor.has_skeletal_animation()
                    || animated(index)
                {
                    return None;
                }
                let mesh = &self.project.assets.get(actor.asset)?.mesh;
                if mesh.vertices.is_empty()
                    || mesh
                        .materials
                        .iter()
                        .any(|m| m.unlit || m.alpha_cutoff.is_some())
                {
                    return None;
                }
                let gpu = self.meshes.get(actor.asset)?;
                Some(Caster {
                    actor: index,
                    geometry_key: Viewport::shadow_geometry_key(gpu),
                    transform: actor.transform(),
                })
            })
            .collect();
        Some(Inputs {
            light_slot,
            light_name: light.name.clone(),
            direction: light
                .transform()
                .transform_vector3(-Vec3::Z)
                .normalize_or_zero(),
            casters,
        })
    }

    pub(super) fn active_baked_shadow(&self) -> Option<Arc<light_bake::Shadow>> {
        let lighting = self.baked_lighting.as_ref()?;
        (self.shadow_inputs().as_ref() == Some(&lighting.inputs))
            .then(|| Arc::clone(&lighting.atlas))
    }

    fn bake_lighting(&self) -> Result<BakedLighting> {
        let inputs = self.shadow_inputs().context(
            "Add a visible, unanimated Static Directional Light (within the first eight direct lights)",
        )?;
        let mut triangles = Vec::new();
        for caster in &inputs.casters {
            let actor = &self.project.actors[caster.actor];
            let vertices = &self.project.assets[actor.asset].mesh.vertices;
            ensure!(
                triangles.len() + vertices.len() / 3 <= light_bake::MAX_TRIANGLES,
                "Scene exceeds the bake's triangle limit; hide distant or dense meshes"
            );
            triangles.extend(vertices.chunks_exact(3).map(|v| {
                std::array::from_fn(|i| {
                    caster
                        .transform
                        .transform_point3(Vec3::from_array(v[i].position))
                })
            }));
        }
        // No static casters (for example, every mesh was keyed or made Movable):
        // keep a valid all-lit atlas so the cache and previews stay consistent.
        let atlas = if triangles.is_empty() {
            light_bake::Shadow {
                matrix: Mat4::IDENTITY,
                depth: vec![1.0; (light_bake::SIZE * light_bake::SIZE) as usize],
                light_slot: inputs.light_slot,
            }
        } else {
            light_bake::bake(&triangles, inputs.direction, inputs.light_slot)?
        };
        Ok(BakedLighting {
            inputs,
            atlas: Arc::new(atlas),
        })
    }

    pub(super) fn restore_baked_lighting(&mut self) {
        let path = self.project.level_bake_path();
        let Some(inputs) = self.shadow_inputs() else {
            if path.exists() {
                self.status = (false, "Baked shadows inactive: add a visible, unanimated Static Directional Light, then rebuild".into());
            }
            return;
        };
        match light_bake::Shadow::load_cache(&path, inputs.scene_key(), inputs.light_slot) {
            Ok(Some(atlas)) => {
                self.status = (
                    true,
                    format!("Restored baked shadows for {}", inputs.light_name),
                );
                self.baked_lighting = Some(BakedLighting {
                    inputs,
                    atlas: Arc::new(atlas),
                });
            }
            Ok(None) => {}
            Err(error) => {
                self.status = (
                    false,
                    format!("Baked shadows skipped: {error:#}. Use Build to rebake."),
                )
            }
        }
    }

    fn bake_and_store(&mut self) -> Result<()> {
        let baked = self.bake_lighting()?;
        baked.atlas.save_cache(
            &self.project.level_bake_path(),
            baked.inputs.scene_key(),
        )?;
        self.status = (
            true,
            format!("Saved baked shadows for {}", baked.inputs.light_name),
        );
        self.baked_lighting = Some(baked);
        Ok(())
    }

    fn clear_baked_lighting(&mut self) -> Result<()> {
        match std::fs::remove_file(self.project.level_bake_path()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        self.baked_lighting = None;
        self.status = (true, "Cleared baked shadows".into());
        Ok(())
    }

    pub(super) fn build_lighting_menu(&mut self, ui: &mut egui::Ui) {
        self.poll_room_lighting();
        let menu = ui.menu_button("Build", |ui| {
            use super::menu_catalog::{matches, reference, search};
            let q = search(ui, "build-search");
            egui::ScrollArea::vertical().max_height(440.).show(ui, |ui| {
                let lighting = "LIGHTING";
                let bake_visible = matches(&q, lighting, "Bake Directional Shadows");
                let clear_visible = matches(&q, lighting, "Clear Baked Shadows");
                if bake_visible || clear_visible {
                    menu_section(ui, lighting);
                    if bake_visible {
                        let bake = ui.button("Bake Directional Shadows").on_hover_text(
                            "Precompute shadows from visible, opaque, unanimated Static meshes for one Static Directional Light."
                        );
                        #[cfg(test)]
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(egui::Id::new("test-bake-lighting"), bake.rect));
                        if bake.clicked() {
                            if let Err(error) = self.bake_and_store() {
                                self.status = (false, format!("Lighting bake failed: {error:#}"));
                            }
                            ui.close_menu();
                        }
                    }
                    if clear_visible {
                        if ui
                            .add_enabled(
                                self.baked_lighting.is_some()
                                    || self.project.level_bake_path().exists(),
                                egui::Button::new("Clear Baked Shadows"),
                            )
                            .clicked()
                        {
                            if let Err(error) = self.clear_baked_lighting() {
                                self.status = (false, format!("Could not clear baked shadows: {error:#}"));
                            }
                            ui.close_menu();
                        }
                    }
                    if self.baked_lighting.is_some()
                        || self.project.level_bake_path().exists()
                    {
                        if self.active_baked_shadow().is_some() {
                            ui.weak("Bake active for viewport and MP4");
                        } else {
                            ui.weak("Scene changed. Rebuild to update shadows.");
                        }
                    }
                    ui.weak("Saved with the project (direct shadows only)");
                }
                let geometry = "GEOMETRY";
                if matches(&q, geometry, "Validate Scene Geometry") {
                    menu_section(ui, geometry);
                    if ui.button("Validate Scene Geometry")
                        .on_hover_text("Check visible meshes without changing the scene.")
                        .clicked()
                    {
                        self.status = match super::menu_catalog::validate_geometry(&self.project) {
                            Ok((meshes, triangles)) => (true, format!(
                                "Geometry valid: {meshes} mesh instances, {triangles} triangles"
                            )),
                            Err(error) => (false, format!("Geometry check failed: {error}")),
                        };
                        ui.close_menu();
                    }
                }
                reference(ui, &q, "LEVEL", &["Build All Levels"]);
                self.room_lighting_menu(ui, &q);
                reference(ui, &q, "VISIBILITY", &["Precompute Static Visibility"]);
                reference(ui, &q, "WORLD PARTITION", &["Build HLODs", "Build World Partition Editor Minimap"]);
                reference(ui, &q, "TEXTURE STREAMING", &["Build Texture Streaming"]);
            });
        });
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-build-menu"), menu.response.rect));
        #[cfg(not(test))]
        let _ = menu;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::tests::offscreen_gpu, project::Starter};

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn saved_bake_restores_after_reopen_and_rejects_changed_geometry() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let project = Project::create_with_starter(dir.path(), "Cached", Starter::Outdoor)?;
        let terrain = project.terrain_actor().context("missing terrain")?;
        assert!(project
            .actors
            .iter()
            .any(|a| matches!(a.scene, Some(SceneActor::DirectionalLight(_)))));
        project.save()?;
        let root = project.root.clone();
        let path = root.join(light_bake::CACHE_NAME);
        let mut first = Editor::from_project(Viewport::new(&gpu), project)?;
        first.bake_and_store()?;
        // A second bake must replace the existing sidecar on Windows as well.
        first.bake_and_store()?;
        let original = first.active_baked_shadow().context("missing first bake")?;
        drop(first);

        let reopen = || -> Result<Editor> {
            Editor::from_project(Viewport::new(&gpu), Project::open(&root)?)
        };
        let mut app = reopen()?;
        let restored = app.active_baked_shadow().context("missing restored bake")?;
        assert_eq!(restored.matrix, original.matrix);
        assert_eq!(restored.depth, original.depth);
        assert_eq!(restored.light_slot, original.light_slot);

        // Geometry only: same source path, instance transform and vertex count.
        let asset = app.project.actors[terrain].asset;
        let mut edited = app.project.assets[asset].mesh.clone();
        edited.vertices[0].position[1] += 1.;
        app.meshes[asset] = app.gpu.upload_landscape(&edited, false);
        assert!(app.active_baked_shadow().is_none());

        // Stale cache must not get reactivated when the changed scene is reopened.
        app.project.actors[terrain].position.x += 2.;
        app.project.save()?;
        let stale = reopen()?;
        assert!(stale.active_baked_shadow().is_none());
        assert!(
            stale.status.1.contains("Scene changed"),
            "{}",
            stale.status.1
        );

        let mut bytes = std::fs::read(&path)?;
        bytes[128] ^= 1;
        std::fs::write(&path, bytes)?;
        let mut damaged = reopen()?;
        assert!(damaged.active_baked_shadow().is_none());
        assert!(damaged.status.1.contains("Damaged"), "{}", damaged.status.1);
        damaged.clear_baked_lighting()?;
        assert!(!path.exists());
        assert!(reopen()?.active_baked_shadow().is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn build_menu_bakes_and_disables_stale_or_keyed_casters() -> Result<()> {
        let gpu = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let dir = tempfile::tempdir()?;
        let project = Project::create_with_starter(dir.path(), "Light Study", Starter::Outdoor)?;
        let terrain = project.terrain_actor().context("missing terrain")?;
        let light = project
            .actors
            .iter()
            .position(|a| matches!(a.scene, Some(SceneActor::DirectionalLight(_))))
            .context("missing starter sunlight")?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 800.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
        };
        let click = |app: &mut Editor, widget| {
            draw(app, vec![]);
            draw(app, vec![]);
            let rect = ctx
                .data(|d| d.get_temp::<Rect>(egui::Id::new(widget)))
                .unwrap();
            let pos = rect.center();
            for pressed in [true, false] {
                draw(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut app, "test-build-menu");
        click(&mut app, "test-bake-lighting");
        assert!(app.active_baked_shadow().is_some(), "{}", app.status.1);
        assert!(
            !app.dirty,
            "the generated cache does not change the scene manifest"
        );

        app.selected_actor = Some(terrain);
        click(&mut app, "test-mobility-movable");
        assert_eq!(app.project.actors[terrain].mobility, Mobility::Movable);
        assert!(app.dirty);
        assert!(app.active_baked_shadow().is_none());
        app.project.save()?;
        let root = app.project.root.clone();
        let reopened = Editor::from_project(Viewport::new(&gpu), Project::open(&root)?)?;
        assert_eq!(reopened.project.actors[terrain].mobility, Mobility::Movable);
        assert!(reopened.active_baked_shadow().is_none());
        drop(reopened);
        app.project.actors[terrain].mobility = Mobility::Static;
        app.project.actors[light].mobility = Mobility::Movable;
        assert!(app.active_baked_shadow().is_none());
        assert!(app.bake_lighting().is_err());
        app.project.actors[light].mobility = Mobility::Static;
        assert!(app.active_baked_shadow().is_some());

        // Camera movement, another light's color, and changes to the active light intensity
        // do not change directional occlusion. Caster transforms and keyed membership do.
        app.camera.yaw += 0.4;
        if let Some(SceneActor::DirectionalLight(settings)) =
            app.project.actors[light].scene.as_mut()
        {
            settings.intensity *= 2.;
        }
        assert!(app.active_baked_shadow().is_some());
        app.project.actors[terrain].position.x += 1.;
        assert!(app.active_baked_shadow().is_none());
        app.baked_lighting = Some(app.bake_lighting()?);
        assert!(app.active_baked_shadow().is_some());
        let pose = Pose::capture(&app.project.actors[terrain]);
        app.project.sequence.key(terrain, 0, pose)?;
        assert!(app.active_baked_shadow().is_none());
        app.baked_lighting = Some(app.bake_lighting()?);
        assert!(!app
            .baked_lighting
            .as_ref()
            .unwrap()
            .inputs
            .casters
            .iter()
            .any(|c| c.actor == terrain));
        app.project.actors[light].rotation.x += 5.;
        assert!(app.active_baked_shadow().is_none());
        Ok(())
    }
}
