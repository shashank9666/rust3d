//! Non-destructive static-mesh authoring previews.

use super::{egui, Editor, GpuMesh};
use crate::mesh::{Mesh, Vertex};
use glam::Vec3;
use std::collections::{HashMap, HashSet};

const WHITE: [u8; 3] = [255; 3];
const FRACTURE_LIMIT: usize = 240_000;
type PaintKey = (usize, [u8; 3]);

#[derive(Default)]
pub(super) struct AssetModes {
    paint_selection: Option<(usize, usize, [u8; 3])>,
    paint_draft: [u8; 3],
    painted: HashMap<PaintKey, GpuMesh>,
    class_meshes: HashMap<usize, (u64, crate::actor_classes::Look, GpuMesh)>,
    fracture_subject: Option<(usize, usize, String)>,
    fracture_draft: f32,
    fracture_amount: f32,
    fracture_sections: usize,
    fracture_gpu: Option<GpuMesh>,
    fracture_tint: [u8; 3],
    fracture_active: bool,
}

impl Editor {
    pub(super) fn mesh_paint_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Mesh Paint");
        ui.weak("Tint a static mesh instance. Source geometry, textures, and other instances are unchanged.");
        let Some(actor_index) = self.selected_actor else {
            ui.label("Select an imported mesh actor in the Outliner.");
            return;
        };
        let Some(actor) = self.project.actors.get_mut(actor_index) else {
            return;
        };
        if self.project.assets[actor.asset].builtin.is_some() {
            ui.label("This mode does not paint the landscape or staging platform.");
            return;
        }
        let previous = tint_bytes(actor.material_tint);
        let key = (actor_index, actor.asset, previous);
        let state = &mut self.asset_modes;
        if state.paint_selection != Some(key) {
            state.paint_selection = Some(key);
            state.paint_draft = previous;
        }
        ui.separator();
        ui.label(&actor.name);
        ui.horizontal(|ui| {
            ui.label("Material tint");
            ui.color_edit_button_srgb(&mut state.paint_draft);
            let [r, g, b] = state.paint_draft;
            ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
        });
        let mut color = None;
        ui.horizontal(|ui| {
            let apply = ui.add_enabled(
                state.paint_draft != previous,
                egui::Button::new("Apply tint"),
            );
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(egui::Id::new("test-apply-mesh-tint"), apply.rect)
            });
            if apply.clicked() {
                color = Some(state.paint_draft);
            }
            if ui
                .add_enabled(previous != WHITE, egui::Button::new("Clear tint"))
                .clicked()
            {
                color = Some(WHITE);
            }
        });
        if let Some(color) = color {
            actor.material_tint = (color != WHITE).then(|| color.map(|v| f32::from(v) / 255.));
            state.paint_selection = None;
            self.dirty = true;
            self.status = (true, format!("Updated material tint for {}", actor.name));
        }
        ui.weak("This is an instance-level color multiply, not a vertex brush. Save Project to keep the tint.");
    }

    pub(super) fn fracture_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Fracture");
        ui.weak("Preview existing mesh triangles as detached spatial sections.");
        let Some((idx, actor)) = self
            .selected_actor
            .and_then(|i| self.project.actors.get(i).map(|actor| (i, actor)))
        else {
            ui.label("Select an imported mesh actor in the Outliner.");
            return;
        };
        let asset = &self.project.assets[actor.asset];
        if asset.builtin.is_some() {
            ui.label("This preview is only for imported static meshes.");
            return;
        }
        if asset.mesh.vertices.len() > FRACTURE_LIMIT {
            ui.label("This preview is limited to 80,000 triangles. Try a lower-poly mesh.");
            return;
        }
        let state = &mut self.asset_modes;
        let change_subject =
            !state
                .fracture_subject
                .as_ref()
                .is_some_and(|(actor_index, asset, name)| {
                    *actor_index == idx && *asset == actor.asset && *name == actor.name
                });
        if change_subject {
            state.fracture_subject = Some((idx, actor.asset, actor.name.clone()));
            state.fracture_draft = 0.38;
            state.clear_fracture();
        }
        ui.separator();
        ui.label(&actor.name);
        ui.add(egui::Slider::new(&mut state.fracture_draft, 0.0..=2.).text("Explode amount"));
        ui.horizontal(|ui| {
            let preview = ui.add_enabled(
                state.fracture_draft > 0.,
                egui::Button::new("Preview explosion"),
            );
            #[cfg(test)]
            ui.ctx().data_mut(|data| {
                data.insert_temp(egui::Id::new("test-preview-mesh-fracture"), preview.rect)
            });
            if preview.clicked() {
                state.fracture_amount = state.fracture_draft;
                state.fracture_gpu = None;
                state.fracture_sections = 0;
                ui.ctx().request_repaint();
            }
            if ui
                .add_enabled(state.fracture_amount > 0., egui::Button::new("Reset"))
                .clicked()
            {
                state.clear_fracture();
            }
        });
        if state.fracture_amount > 0. {
            ui.label(format!("{} occupied sections", state.fracture_sections));
            if state.fracture_gpu.is_none() {
                ui.weak("If the preview stays unchanged, there are not enough sections.");
            }
        }
        ui.weak("Preview only. This does not cut triangles, save a fracture asset, or simulate physics.");
    }

    pub(super) fn prepare_asset_modes(&mut self, fracture_active: bool) {
        let state = &mut self.asset_modes;
        state.fracture_active = fracture_active;
        // Share variants between actors with identical paint. Remove unused
        // variants when paint is cleared or an actor is deleted.
        let mut used = HashSet::new();
        for actor in &self.project.actors {
            if !actor.visible || self.project.assets[actor.asset].builtin.is_some() {
                continue;
            }
            let paint = tint_bytes(actor.material_tint);
            if paint == WHITE {
                continue;
            }
            let key = (actor.asset, paint);
            used.insert(key);
            state.painted.entry(key).or_insert_with(|| {
                let asset = &self.project.assets[actor.asset];
                let mut vertices = asset.mesh.vertices.clone();
                multiply_tint(&mut vertices, paint);
                self.gpu
                    .upload_variant(&self.meshes[actor.asset], &vertices, &asset.name)
            });
        }
        state.painted.retain(|key, _| used.contains(key));

        let project = &self.project;
        state.class_meshes.retain(|&i, _| project.actors.get(i)
            .is_some_and(|a| a.visible && a.world.class.is_some()));
        for (i,actor) in project.actors.iter().enumerate() {
            let Some(binding) = actor.world.class.as_ref().filter(|_| actor.visible) else {continue;};
            let Some(class) = project.world.classes.get(&binding.class) else {continue;};
            if class.materials.is_empty() && binding.materials.is_empty() {
                state.class_meshes.remove(&i);
                continue;
            }
            let key = (actor.asset, tint_bytes(actor.material_tint));
            let base = state.painted.get(&key).unwrap_or(&self.meshes[actor.asset]);
            if state.class_meshes.get(&i).is_some_and(|(rev,look,_)| {
                *rev == base.revision()
                && look.len() == class.materials.len() + binding.materials.keys().filter(|k|!class.materials.contains_key(k)).count()
                && look.iter().all(|(&slot,factors)| project.class_surface(actor,slot) == Some(factors))
            }) { continue; }
            let mut look = class.materials.clone();
            look.extend(binding.materials.clone());
            let variant = self.gpu.class_variant(base, &look);
            state.class_meshes.insert(i,(base.revision(),look,variant));
        }

        if !fracture_active || state.fracture_amount <= 0. {
            return;
        }
        let Some((idx, asset_index, name)) = &state.fracture_subject else {
            return;
        };
        let Some(actor) = self.project.actors.get(*idx) else {
            return;
        };
        if self.selected_actor != Some(*idx) || *asset_index != actor.asset || *name != actor.name {
            return;
        }
        let tint = tint_bytes(actor.material_tint);
        if state.fracture_gpu.is_some() && state.fracture_tint == tint {
            return;
        }
        // A preview which could not split is only recalculated when requested.
        if state.fracture_sections == 1 && state.fracture_tint == tint {
            return;
        }
        let asset = &self.project.assets[actor.asset];
        let (mut vertices, sections) = explode(&asset.mesh, state.fracture_amount);
        state.fracture_sections = sections.max(1);
        state.fracture_tint = tint;
        if sections > 1 {
            multiply_tint(&mut vertices, tint);
            state.fracture_gpu = Some(self.gpu.upload_variant(
                &self.meshes[actor.asset],
                &vertices,
                &asset.name,
            ));
        }
    }
}

impl AssetModes {
    pub(super) fn invalidate_asset(&mut self, asset: usize) {
        self.painted.retain(|&(i, _), _| i != asset);
        self.class_meshes.clear();
        if self
            .fracture_subject
            .as_ref()
            .is_some_and(|(_, i, _)| *i == asset)
        {
            self.fracture_gpu = None;
        }
    }

    pub(super) fn mesh_for(
        &self,
        project: &crate::project::Project,
        selected: Option<usize>,
        index: usize,
    ) -> Option<&GpuMesh> {
        let actor = project.actors.get(index)?;
        if self.fracture_active
            && selected == Some(index)
            && self
                .fracture_subject
                .as_ref()
                .is_some_and(|(i, a, n)| *i == index && *a == actor.asset && *n == actor.name)
        {
            if let Some(mesh) = self.fracture_gpu.as_ref() {
                return Some(mesh);
            }
        }
        if let Some((_,_,mesh)) = self.class_meshes.get(&index) {
            return Some(mesh);
        }
        self.painted
            .get(&(actor.asset, tint_bytes(actor.material_tint)))
    }

    fn clear_fracture(&mut self) {
        self.fracture_amount = 0.;
        self.fracture_sections = 0;
        self.fracture_gpu = None;
    }
}

pub(super) fn tint_bytes(color: Option<[f32; 3]>) -> [u8; 3] {
    color
        .map(|v| v.map(|v| (v.clamp(0., 1.) * 255.).round() as u8))
        .unwrap_or(WHITE)
}

pub(super) fn multiply_tint(vertices: &mut [Vertex], color: [u8; 3]) {
    if color == WHITE {
        return;
    }
    let linear = color.map(|v| {
        let s = f32::from(v) / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    for vertex in vertices {
        for (v, tint) in vertex.color.iter_mut().zip(linear) {
            *v *= tint;
        }
    }
}

fn explode(mesh: &Mesh, amount: f32) -> (Vec<Vertex>, usize) {
    if mesh.vertices.len() > FRACTURE_LIMIT || mesh.vertices.len() < 6 {
        return (Vec::new(), 0);
    }
    let (center, radius) = mesh.center_radius();
    let bucket = |triangle: &[Vertex]| {
        let centroid = triangle
            .iter()
            .map(|v| Vec3::from(v.position))
            .sum::<Vec3>()
            / 3.;
        let axis = centroid.cmpge(center);
        let index = usize::from(axis.x) | (usize::from(axis.y) << 1) | (usize::from(axis.z) << 2);
        (index, centroid)
    };
    let mut sums = [Vec3::ZERO; 8];
    let mut counts = [0u32; 8];
    for triangle in mesh.vertices.chunks_exact(3) {
        let (index, centroid) = bucket(triangle);
        sums[index] += centroid;
        counts[index] += 1;
    }
    let sections = counts.iter().filter(|&&n| n > 0).count();
    if sections < 2 {
        return (Vec::new(), sections);
    }
    let offsets: [Vec3; 8] = std::array::from_fn(|index| {
        if counts[index] == 0 {
            return Vec3::ZERO;
        }
        let delta = sums[index] / counts[index] as f32 - center;
        let sign = |bit| if index & bit != 0 { 1. } else { -1. };
        let outward = delta
            .try_normalize()
            .unwrap_or_else(|| Vec3::new(sign(1), sign(2), sign(4)).normalize());
        outward * (radius * amount * 0.6)
    });
    let vertices = mesh
        .vertices
        .chunks_exact(3)
        .flat_map(|triangle| {
            let offset = offsets[bucket(triangle).0];
            triangle.iter().copied().map(move |mut vertex| {
                vertex.position = (Vec3::from(vertex.position) + offset).to_array();
                vertex
            })
        })
        .collect();
    (vertices, sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Mesh {
        crate::import::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/import/material-panels.glb"),
        )
        .unwrap()
    }

    #[test]
    #[ignore = "requires an offscreen wgpu adapter"]
    fn asset_modes_panel_previews_and_saves_instance_tint() -> anyhow::Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = crate::project::Project::open(dir.path())?;
        let asset = project.import(&fixture_path())?;
        let first = project.place(asset)?;
        let second = project.place(asset)?;
        let mut editor = Editor::from_project(crate::viewport::Viewport::new(&state), project)?;
        editor.selected_actor = Some(first);
        let ctx = egui::Context::default();
        let frame = |app: &mut Editor, fracture: bool, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(750., 550.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if fracture {
                            app.fracture_panel(ui);
                        } else {
                            app.mesh_paint_panel(ui);
                        }
                    });
                },
            );
        };
        let click = |app: &mut Editor, fracture, marker: &str| {
            let pos = ctx
                .data(|data| data.get_temp::<egui::Rect>(egui::Id::new(marker)))
                .unwrap()
                .center();
            for pressed in [true, false] {
                frame(
                    app,
                    fracture,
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

        frame(&mut editor, false, vec![]);
        editor.asset_modes.paint_draft = [128, 64, 255];
        frame(&mut editor, false, vec![]);
        click(&mut editor, false, "test-apply-mesh-tint");
        editor.prepare_asset_modes(false);
        assert!(editor.dirty);
        assert!(editor
            .asset_modes
            .mesh_for(&editor.project, Some(first), first)
            .is_some());
        assert!(editor
            .asset_modes
            .mesh_for(&editor.project, Some(first), second)
            .is_none());
        editor.project.save()?;
        let reopened = crate::project::Project::open(dir.path())?;
        assert_eq!(
            tint_bytes(reopened.actors[first].material_tint),
            [128, 64, 255]
        );
        assert!(reopened.actors[second].material_tint.is_none());

        frame(&mut editor, true, vec![]);
        frame(&mut editor, true, vec![]);
        click(&mut editor, true, "test-preview-mesh-fracture");
        editor.prepare_asset_modes(true);
        assert!(editor.asset_modes.fracture_sections > 1);
        assert!(editor.asset_modes.fracture_gpu.is_some());
        editor.prepare_asset_modes(false);
        let painted = &editor.asset_modes.painted[&(asset, [128, 64, 255])];
        assert!(std::ptr::eq(
            editor
                .asset_modes
                .mesh_for(&editor.project, Some(first), first)
                .unwrap(),
            painted
        ));
        Ok(())
    }

    fn fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb")
    }

    #[test]
    fn asset_modes_tint_is_linear_and_does_not_change_source_mesh() {
        let source = fixture();
        let mut variant = source.vertices.clone();
        multiply_tint(&mut variant, [128, 0, 255]);
        assert!((variant[0].color[0] - 0.21586).abs() < 0.0001);
        assert_eq!(variant[0].color[1..], [0., 1.]);
        assert_eq!(variant[0].position, source.vertices[0].position);
        assert_eq!(source.vertices[0].color, [1.; 3]);
    }

    #[test]
    fn asset_modes_explode_keeps_triangles_and_moves_sections_radially() {
        let source = fixture();
        let (preview, count) = explode(&source, 1.);
        assert!(count > 1);
        assert_eq!(source.vertices.len(), preview.len());
        for (old, moved) in source.vertices.chunks_exact(3).zip(preview.chunks_exact(3)) {
            let first_delta = Vec3::from(moved[0].position) - Vec3::from(old[0].position);
            assert!(first_delta.length() > 0.01);
            for (old, moved) in old.iter().zip(moved) {
                let delta = Vec3::from(moved.position) - Vec3::from(old.position);
                assert!(
                    first_delta.distance(delta) < 1e-5,
                    "triangle must stay rigid"
                );
                assert_eq!(moved.normal, old.normal);
                assert_eq!(moved.color, old.color);
            }
        }
    }
}
