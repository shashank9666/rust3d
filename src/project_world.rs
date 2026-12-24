//! Large-world & collaboration data structures for Project and Actor:
//! Data Layers (#73), World Partition (#72), Level Instances (#74),
//! One File Per Actor (#75), Prefabs (#76), Variant Manager, and Spawnables (#49).

use anyhow::{bail, Context, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ActorWorldMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layer_ids: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spatially_loaded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_instance_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefab_instance_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefab_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spawn_window: Option<[u32; 2]>,
}

impl ActorWorldMeta {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SceneLayer {
    pub id: u32,
    pub name: String,
    pub color: [u8; 3],
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_true")]
    pub loaded: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WorldPartitionConfig {
    pub enabled: bool,
    pub cell_size: f32,
    pub loading_range: f32,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub pinned_cells: BTreeSet<[i32; 2]>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub unloaded_cells: BTreeSet<[i32; 2]>,
}

impl Default for WorldPartitionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cell_size: 64.,
            loading_range: 192.,
            pinned_cells: BTreeSet::new(),
            unloaded_cells: BTreeSet::new(),
        }
    }
}

impl WorldPartitionConfig {
    pub fn valid(&self) -> bool {
        self.cell_size.is_finite()
            && (8. ..=2048.).contains(&self.cell_size)
            && self.loading_range.is_finite()
            && (16. ..=10_000.).contains(&self.loading_range)
    }

    pub fn cell_of(&self, position: Vec3) -> [i32; 2] {
        let size = self.cell_size.max(8.);
        [
            (position.x / size).floor() as i32,
            (position.z / size).floor() as i32,
        ]
    }

    pub fn cell_loaded(&self, position: Vec3, camera_pos: Vec3) -> bool {
        if !self.enabled {
            return true;
        }
        let cell = self.cell_of(position);
        if self.unloaded_cells.contains(&cell) {
            return false;
        }
        if self.pinned_cells.contains(&cell) {
            return true;
        }
        let half = self.cell_size.max(8.) * 0.5;
        let center = glam::Vec2::new(
            (cell[0] as f32 + 0.5) * self.cell_size.max(8.),
            (cell[1] as f32 + 0.5) * self.cell_size.max(8.),
        );
        let cam = glam::Vec2::new(camera_pos.x, camera_pos.z);
        center.distance(cam) <= self.loading_range + half * 1.42
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LevelInstanceEntry {
    pub id: u32,
    pub level_name: String,
    pub packed: bool,
    pub origin: Vec3,
    pub rotation: Vec3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PrefabMember {
    pub name: String,
    pub asset_file: String,
    pub builtin_file: Option<String>,
    pub offset: Vec3,
    pub rotation: Vec3,
    pub scale: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_tint: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<crate::project::SceneActor>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PrefabDef {
    pub name: String,
    pub members: Vec<PrefabMember>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VariantActorCapture {
    pub actor_index: usize,
    pub visible: bool,
    pub position: Vec3,
    pub rotation: Vec3,
    pub scale: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_tint: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_intensity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_color: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VariantOption {
    pub name: String,
    pub captures: Vec<VariantActorCapture>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VariantSet {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    pub options: Vec<VariantOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WorldMetadata {
    #[serde(skip_serializing_if = "is_false")]
    pub ofpa_enabled: bool,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub next_actor_uid: u64,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub next_id: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<SceneLayer>,
    #[serde(skip_serializing_if = "WorldPartitionConfig::is_default_cfg")]
    pub partition: WorldPartitionConfig,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub level_instances: Vec<LevelInstanceEntry>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub prefabs: BTreeMap<String, PrefabDef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variant_sets: Vec<VariantSet>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

impl WorldPartitionConfig {
    fn is_default_cfg(&self) -> bool {
        *self == Self::default()
    }
}

impl WorldMetadata {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn alloc_id(&mut self) -> u32 {
        self.next_id = self.next_id.saturating_add(1).max(1);
        self.next_id
    }

    pub fn alloc_uid(&mut self) -> u64 {
        self.next_actor_uid = self.next_actor_uid.saturating_add(1).max(1);
        self.next_actor_uid
    }

    pub fn layers_allow(&self, layer_ids: &[u32]) -> bool {
        if layer_ids.is_empty() {
            return true;
        }
        for &id in layer_ids {
            if let Some(layer) = self.layers.iter().find(|l| l.id == id) {
                if !layer.visible || !layer.loaded {
                    return false;
                }
            }
        }
        true
    }
}

pub(crate) fn level_slug(level: &crate::project::Level) -> String {
    let raw = level.label();
    let slug: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if slug.is_empty() {
        "Main".to_owned()
    } else {
        slug
    }
}

pub(crate) fn external_actors_dir(root: &Path, level: &crate::project::Level) -> PathBuf {
    root.join("Content")
        .join("__ExternalActors__")
        .join(level_slug(level))
}

#[derive(Serialize, Deserialize)]
struct OfpaActorRecord {
    version: u32,
    order: usize,
    actor: crate::project::Actor,
}

pub(crate) fn save_external_actors(
    root: &Path,
    level: &crate::project::Level,
    actors: &mut [crate::project::Actor],
    world: &mut WorldMetadata,
) -> Result<usize> {
    let dir = external_actors_dir(root, level);
    fs::create_dir_all(&dir)?;
    let mut keep_files = BTreeSet::new();
    let mut used_uids = BTreeSet::new();
    for (order, actor) in actors.iter_mut().enumerate() {
        let uid = match actor.world.uid {
            Some(u) if u > 0 && used_uids.insert(u) => u,
            _ => {
                let mut fresh = world.alloc_uid();
                while !used_uids.insert(fresh) {
                    fresh = world.alloc_uid();
                }
                actor.world.uid = Some(fresh);
                fresh
            }
        };
        let filename = format!("{uid:08x}.actor.json");
        let path = dir.join(&filename);
        let record = OfpaActorRecord {
            version: 1,
            order,
            actor: actor.clone(),
        };
        let data = serde_json::to_vec_pretty(&record)?;
        let mut unchanged = false;
        if let Ok(existing) = fs::read(&path) {
            if existing == data {
                unchanged = true;
            }
        }
        if !unchanged {
            let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
            tmp.write_all(&data)?;
            tmp.as_file().sync_all()?;
            tmp.persist(&path)?;
        }
        keep_files.insert(filename);
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            if fname.ends_with(".actor.json") && !keep_files.contains(&fname) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(keep_files.len())
}

pub(crate) fn load_external_actors(
    root: &Path,
    level: &crate::project::Level,
) -> Result<Vec<crate::project::Actor>> {
    let dir = external_actors_dir(root, level);
    if !dir.is_dir() {
        bail!("Missing OFPA external actors directory {}", dir.display());
    }
    let mut loaded: Vec<(usize, crate::project::Actor)> = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json")
            || !entry
                .file_name()
                .to_string_lossy()
                .ends_with(".actor.json")
        {
            continue;
        }
        let file = fs::File::open(&path).with_context(|| format!("open {}", path.display()))?;
        let mut bytes = Vec::new();
        file.take(1024 * 1024).read_to_end(&mut bytes)?;
        let rec: OfpaActorRecord =
            serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
        loaded.push((rec.order, rec.actor));
    }
    loaded.sort_by_key(|(order, _)| *order);
    Ok(loaded.into_iter().map(|(_, a)| a).collect())
}
