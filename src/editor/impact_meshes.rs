//! Damage is a per-actor render variant, never a mutation of the shared asset.
use super::{asset_modes, Editor, GpuMesh, Project, Viewport};
use crate::{
    mesh::{Mesh, Vertex},
    physics::{
        dents::{Damage, MAX_VERTICES},
        Body, ColliderShape, Playback,
    },
};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

pub(super) fn eligible(mesh: &Mesh) -> bool {
    mesh.rig.is_none() && !mesh.reference_grid && (3..=MAX_VERTICES).contains(&mesh.vertices.len())
}

#[derive(Default)]
pub(super) struct Cache(BTreeMap<usize, (u64, Damage, Option<GpuMesh>)>);

impl Cache {
    pub(super) fn get(&self, i: usize) -> Option<&GpuMesh> {
        self.0.get(&i)?.2.as_ref()
    }

    fn sync<'a>(
        &mut self,
        gpu: &Viewport,
        playback: &Playback,
        source: impl Fn(usize) -> Option<(&'a GpuMesh, &'a [Vertex], Option<[f32; 3]>)>,
    ) {
        let Some(changes) = playback.damage() else {
            self.0.clear();
            return;
        };
        self.0.retain(|i, _| changes.contains_key(i));
        for (&i, damage) in changes {
            let Some((base, original, tint)) = source(i) else {
                self.0.remove(&i);
                continue;
            };
            if self
                .0
                .get(&i)
                .is_some_and(|(key, old, _)| *key == base.revision() && old == damage)
            {
                continue;
            }
            let mesh = damage.vertices(original).map(|mut vertices| {
                asset_modes::multiply_tint(&mut vertices, asset_modes::tint_bytes(tint));
                gpu.upload_variant(base, &vertices, "impact dents")
            });
            self.0.insert(i, (base.revision(), damage.clone(), mesh));
        }
    }
}

impl Editor {
    pub(super) fn refresh_dents(&mut self) {
        if !self.transport.playing {
            self.physics_preview.dents.0.clear();
            return;
        }
        self.physics_preview
            .dents
            .sync(&self.gpu, &self.physics_preview.playback, |i| {
                let actor = self.project.actors.get(i)?;
                let asset = self.project.assets.get(actor.asset)?;
                if !eligible(&asset.mesh)
                    || !actor.physics.is_some_and(|b| b.enabled && b.impact_dents)
                {
                    return None;
                }
                let base = self
                    .asset_modes
                    .mesh_for(&self.project, None, i)
                    .or_else(|| self.meshes.get(actor.asset))?;
                Some((
                    base,
                    &asset.mesh.vertices,
                    actor.material_tint.filter(|_| asset.builtin.is_none()),
                ))
            });
    }
}

#[derive(Default)]
pub(super) struct MovieDents {
    sources: BTreeMap<usize, (Arc<[Vertex]>, Option<[f32; 3]>)>,
    cache: RefCell<Cache>,
}

impl MovieDents {
    pub(super) fn new(project: &Project, inputs: &[(usize, Body)]) -> Self {
        let mut originals = BTreeMap::<usize, Arc<[Vertex]>>::new();
        let mut out = Self::default();
        for &(i, body) in inputs {
            if !body.settings.enabled
                || !body.settings.impact_dents
                || body.settings.collider == ColliderShape::LegacyBox
            {
                continue;
            }
            let actor = &project.actors[i];
            let asset = &project.assets[actor.asset];
            if !eligible(&asset.mesh) {
                continue;
            }
            let vertices = originals
                .entry(actor.asset)
                .or_insert_with(|| Arc::from(asset.mesh.vertices.as_slice()));
            out.sources.insert(
                i,
                (
                    vertices.clone(),
                    actor.material_tint.filter(|_| asset.builtin.is_none()),
                ),
            );
        }
        out
    }

    pub(super) fn apply(
        &self,
        gpu: &Viewport,
        playback: &Playback,
        meshes: &[Option<GpuMesh>],
        posed: &mut std::collections::HashMap<usize, GpuMesh>,
    ) {
        if self.sources.is_empty() {
            return;
        }
        let mut cache = self.cache.borrow_mut();
        cache.sync(gpu, playback, |i| {
            let (original, tint) = self.sources.get(&i)?;
            Some((meshes.get(i)?.as_ref()?, original.as_ref(), *tint))
        });
        for &i in cache.0.keys() {
            if let Some(mesh) = cache.get(i) {
                posed.entry(i).or_insert_with(|| mesh.clone());
            }
        }
    }
}
