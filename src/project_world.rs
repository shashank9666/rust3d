//! Large-world & collaboration data structures for Project and Actor:
//! Data Layers (#73), World Partition (#72), Level Instances (#74),
//! One File Per Actor (#75), Prefabs (#76), Variant Manager, and Spawnables (#49).

use anyhow::{Context, Result};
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
    pub class: Option<crate::actor_classes::Binding>,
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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub classes: BTreeMap<String,crate::actor_classes::Definition>,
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

const ACTOR_LIMIT: u64 = 1024 * 1024;
const SNAPSHOT_PREFIX: &str = "snapshot-";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExternalActorSnapshot {
    directory: String,
    count: usize,
}

pub(crate) struct StagedExternalActors {
    dir: tempfile::TempDir,
    pub snapshot: ExternalActorSnapshot,
}

impl StagedExternalActors {
    pub(crate) fn published(self) {
        // The manifest now owns this generation. Previous generations may
        // still be referenced by backups and are never deleted during save.
        let _ = self.dir.keep();
    }
}

fn checked_actor_dir(dir: &Path) -> Result<()> {
    let m = dir.symlink_metadata()?;
    anyhow::ensure!(
        m.is_dir() && dir.canonicalize()? == dir,
        "External actors must use a regular project directory: {}", dir.display()
    );
    Ok(())
}

pub(crate) fn stage_external_actors(
    root: &Path,
    level: &crate::project::Level,
    actors: &mut [crate::project::Actor],
    world: &mut WorldMetadata,
) -> Result<StagedExternalActors> {
    let parent = external_actors_dir(root, level);
    let container = parent.parent().context("external actors container")?;
    for path in [container, parent.as_path()] {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).context("create external actor directory"),
        }
        checked_actor_dir(path)?;
    }
    let dir = tempfile::Builder::new().prefix(SNAPSHOT_PREFIX).tempdir_in(&parent)?;
    let directory = dir.path().file_name().and_then(|s| s.to_str())
        .context("external actor snapshot name")?.to_owned();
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
        let data = serde_json::to_vec_pretty(&OfpaActorRecord { version: 1, order, actor: actor.clone() })?;
        anyhow::ensure!(data.len() as u64 <= ACTOR_LIMIT, "External actor {} exceeds 1 MiB", actor.name);
        let mut file = fs::OpenOptions::new().write(true).create_new(true)
            .open(dir.path().join(format!("{uid:08x}.actor.json")))?;
        file.write_all(&data)?;
        file.sync_all()?;
    }
    #[cfg(unix)]
    for path in [dir.path(), parent.as_path(), container, &root.join("Content")] {
        fs::File::open(path)?.sync_all()?;
    }
    Ok(StagedExternalActors { dir, snapshot: ExternalActorSnapshot { directory, count: actors.len() } })
}

pub(crate) fn actor_snapshot_dir(
    root: &Path,
    level: &crate::project::Level,
    snapshot: Option<&ExternalActorSnapshot>,
) -> Result<PathBuf> {
    let parent = external_actors_dir(root, level);
    checked_actor_dir(&parent)?;
    if let Some(snapshot) = snapshot {
        anyhow::ensure!(snapshot.count <= 1024 && snapshot.directory.len() <= 64
            && snapshot.directory.strip_prefix(SNAPSHOT_PREFIX).is_some_and(|id| {
                !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric())
            }), "Invalid external actor snapshot reference");
        let dir = parent.join(&snapshot.directory);
        checked_actor_dir(&dir)?;
        Ok(dir)
    } else {
        // Older projects reference their fixed directory.
        Ok(parent)
    }
}


pub(crate) fn load_external_actors(
    root: &Path,
    level: &crate::project::Level,
    snapshot: Option<&ExternalActorSnapshot>,
) -> Result<Vec<crate::project::Actor>> {
    let dir = actor_snapshot_dir(root, level, snapshot)?;
    let mut loaded = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().ends_with(".actor.json") { continue; }
        let path = entry.path();
        let meta = entry.file_type()?;
        anyhow::ensure!(meta.is_file() && loaded.len() < 1024, "Invalid external actor file: {}", path.display());
        let mut bytes = Vec::new();
        fs::File::open(&path)?.take(ACTOR_LIMIT + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() as u64 <= ACTOR_LIMIT, "External actor exceeds 1 MiB: {}", path.display());
        let rec: OfpaActorRecord =
            serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
        anyhow::ensure!(rec.version == 1, "Unsupported external actor version: {}", path.display());
        loaded.push((rec.order, rec.actor));
    }
    loaded.sort_by_key(|(order, _)| *order);
    if let Some(snapshot) = snapshot {
        anyhow::ensure!(loaded.len() == snapshot.count
            && loaded.iter().enumerate().all(|(i, (order, _))| i == *order),
            "External actor snapshot is incomplete or has duplicate order entries");
    }
    Ok(loaded.into_iter().map(|(_, a)| a).collect())
}
