//! Content Browser extensions & Asset Management tools (#79-82):
//! Reference Viewer, Size Map, Asset Audit/Redirectors/Migrate, Collections & Smart Filters,
//! and background Source Watcher / Auto-Reimport.

use super::*;
use crate::project::Builtin;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

const STORE_FILE: &str = ".asset-tools.json";
const MAX_STORE_BYTES: u64 = 512 * 1024;
const WATCH_POLL_SECONDS: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum AssetToolTab {
    #[default]
    ReferenceViewer,
    SizeMap,
    AuditRedirectors,
    Collections,
    WatchReimport,
}

impl AssetToolTab {
    const ALL: [(Self, &'static str); 5] = [
        (Self::ReferenceViewer, "Reference Viewer"),
        (Self::SizeMap, "Size Map"),
        (Self::AuditRedirectors, "Audit & Redirectors"),
        (Self::Collections, "Collections & Filters"),
        (Self::WatchReimport, "Auto-Reimport"),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AssetRedirector {
    pub old_name: String,
    pub old_file: String,
    pub target_file: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AssetCollection {
    pub name: String,
    pub color: [u8; 3],
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub files: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SmartFilter {
    pub name: String,
    pub query: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct AssetToolsStore {
    pub version: u32,
    pub auto_reimport: bool,
    pub sources: BTreeMap<String, String>,
    pub redirectors: Vec<AssetRedirector>,
    pub collections: Vec<AssetCollection>,
    pub smart_filters: Vec<SmartFilter>,
    pub folder_colors: BTreeMap<String, [u8; 3]>,
}

impl AssetToolsStore {
    fn path(root: &Path) -> PathBuf {
        root.join("Content").join(STORE_FILE)
    }

    pub(super) fn load(root: &Path) -> Self {
        let path = Self::path(root);
        let Ok(file) = fs::File::open(&path) else {
            return Self::default_with_presets();
        };
        if !file.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_STORE_BYTES) {
            return Self::default_with_presets();
        }
        let mut bytes = Vec::new();
        if file.take(MAX_STORE_BYTES + 1).read_to_end(&mut bytes).is_err() {
            return Self::default_with_presets();
        }
        let mut parsed: Self = serde_json::from_slice(&bytes).unwrap_or_else(|_| Self::default_with_presets());
        if parsed.version == 0 {
            parsed.version = 1;
        }
        parsed
    }

    fn default_with_presets() -> Self {
        Self {
            version: 1,
            auto_reimport: true,
            sources: BTreeMap::new(),
            redirectors: Vec::new(),
            collections: Vec::new(),
            smart_filters: vec![
                SmartFilter { name: "Unused Assets".into(), query: "unused".into() },
                SmartFilter { name: "Rigged Characters".into(), query: "rigged".into() },
                SmartFilter { name: "Textured Models".into(), query: "has:textures".into() },
            ],
            folder_colors: BTreeMap::new(),
        }
    }

    pub(super) fn save(&self, root: &Path) -> Result<()> {
        let content = root.join("Content");
        fs::create_dir_all(&content)?;
        let mut copy = self.clone();
        copy.version = 1;
        let mut temp = tempfile::NamedTempFile::new_in(&content)?;
        serde_json::to_writer_pretty(temp.as_file_mut(), &copy)?;
        temp.write_all(b"\n")?;
        temp.as_file().sync_all()?;
        temp.persist(Self::path(root)).context("save asset tools store")?;
        Ok(())
    }
}

pub(super) struct AssetSizeEntry {
    pub index: usize,
    pub name: String,
    pub vertex_bytes: usize,
    pub texture_bytes: usize,
    pub rig_bytes: usize,
    pub disk_bytes: u64,
    pub triangles: usize,
    pub texture_count: usize,
}

impl AssetSizeEntry {
    pub(super) fn memory_bytes(&self) -> usize {
        self.vertex_bytes + self.texture_bytes + self.rig_bytes
    }
}

pub(super) struct AssetDependencies {
    pub materials: Vec<String>,
    pub textures: Vec<(String, u32, u32)>,
    pub retarget_sources: Vec<usize>,
    pub retarget_targets: Vec<usize>,
    pub placing_actors: Vec<usize>,
    pub level_uses: Vec<String>,
    pub sequence_actors: Vec<usize>,
}

pub(super) struct AssetAuditReport {
    pub unused_assets: Vec<usize>,
    pub missing_files: Vec<usize>,
    pub oversized_textures: Vec<(usize, String, u32, u32)>,
    pub duplicate_names: Vec<(String, Vec<usize>)>,
}

#[derive(Default)]
pub(super) struct AssetToolsUi {
    pub(super) open: bool,
    pub(super) tab: AssetToolTab,
    loaded_root: Option<PathBuf>,
    pub(super) store: AssetToolsStore,
    pub(super) focus_asset: Option<usize>,
    pub(super) active_collection: Option<String>,
    pub(super) active_smart_query: Option<String>,
    depth: usize,
    rename_draft: String,
    migrate_dest: String,
    collection_draft: String,
    collection_color: [u8; 3],
    smart_name: String,
    smart_query: String,
    folder_color_pick: [u8; 3],
    source_input: String,
    last_watch_poll: Option<Instant>,
    watch_mtimes: BTreeMap<String, SystemTime>,
    pub(super) reimported_count: usize,
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.;
    const MB: f64 = 1024. * 1024.;
    if bytes as f64 >= MB {
        format!("{:.2} MiB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.1} KiB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn compute_size_map(project: &Project) -> Vec<AssetSizeEntry> {
    project
        .assets
        .iter()
        .enumerate()
        .filter(|(_, a)| a.builtin != Some(Builtin::SceneProxy))
        .map(|(index, asset)| {
            let vertex_bytes = asset.mesh.vertices.len()
                * std::mem::size_of::<crate::mesh::Vertex>()
                + asset.mesh.uvs.len() * std::mem::size_of::<crate::mesh::TexCoords>();
            let mut seen = HashSet::new();
            let mut texture_bytes = 0usize;
            let mut texture_count = 0usize;
            for map in asset.mesh.materials.iter().flat_map(|m| m.textures()) {
                let ptr = std::sync::Arc::as_ptr(&map.image) as usize;
                if seen.insert(ptr) {
                    texture_bytes += map.image.rgba.len();
                    texture_count += 1;
                }
            }
            let rig_bytes = asset.mesh.rig.as_ref().map_or(0, |rig| {
                rig.source.len() * std::mem::size_of::<crate::mesh::Vertex>()
                    + rig.clips.len() * 4096
            });
            let disk_bytes = if asset.builtin.is_some() {
                0
            } else {
                fs::metadata(project.root.join("Content").join(&asset.file))
                    .map(|m| m.len())
                    .unwrap_or(0)
            };
            AssetSizeEntry {
                index,
                name: asset.name.clone(),
                vertex_bytes,
                texture_bytes,
                rig_bytes,
                disk_bytes,
                triangles: asset.mesh.vertices.len() / 3,
                texture_count,
            }
        })
        .collect()
}

pub(super) fn build_asset_dependencies(project: &Project, index: usize) -> Option<AssetDependencies> {
    let asset = project.assets.get(index)?;
    let materials = asset.mesh.materials.iter().map(|m| m.name.clone()).collect();
    let mut seen = HashSet::new();
    let mut textures = Vec::new();
    for map in asset.mesh.materials.iter().flat_map(|m| m.textures()) {
        let ptr = std::sync::Arc::as_ptr(&map.image) as usize;
        if seen.insert(ptr) {
            textures.push((map.image.name.clone(), map.image.width, map.image.height));
        }
    }
    let retarget_sources = project
        .retargeted()
        .iter()
        .filter(|r| r.target == index)
        .map(|r| r.source)
        .collect();
    let retarget_targets = project
        .retargeted()
        .iter()
        .filter(|r| r.source == index)
        .map(|r| r.target)
        .collect();
    let placing_actors: Vec<usize> = project
        .actors
        .iter()
        .enumerate()
        .filter(|(_, a)| a.asset == index)
        .map(|(i, _)| i)
        .collect();
    let sequence_actors = placing_actors
        .iter()
        .copied()
        .filter(|i| project.sequence.tracks.contains_key(i))
        .collect();

    let mut level_uses = Vec::new();
    if let Ok(levels) = project.levels() {
        for level in levels {
            if level.label() == project.level_name() {
                if !placing_actors.is_empty() {
                    level_uses.push(format!("{} ({} actor(s))", level.label(), placing_actors.len()));
                }
            } else if let Ok(other) = project.open_level(&level, false) {
                let matching_asset = other.assets.iter().position(|a| {
                    a.file == asset.file && a.builtin == asset.builtin
                });
                if let Some(other_idx) = matching_asset {
                    let count = other.actors.iter().filter(|a| a.asset == other_idx).count();
                    if count > 0 {
                        level_uses.push(format!("{} ({count} actor(s))", level.label()));
                    }
                }
            }
        }
    }

    Some(AssetDependencies {
        materials,
        textures,
        retarget_sources,
        retarget_targets,
        placing_actors,
        level_uses,
        sequence_actors,
    })
}

pub(super) fn audit_project_assets(project: &Project) -> AssetAuditReport {
    let mut unused_assets = Vec::new();
    let mut missing_files = Vec::new();
    let mut oversized_textures = Vec::new();
    let mut names: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    for (i, asset) in project.assets.iter().enumerate() {
        if asset.builtin == Some(Builtin::SceneProxy) {
            continue;
        }
        if asset.builtin.is_none() {
            names.entry(asset.name.to_lowercase()).or_default().push(i);
            let used_by_actor = project.actors.iter().any(|a| a.asset == i);
            let used_by_retarget = project
                .retargeted()
                .iter()
                .any(|r| r.source == i || r.target == i);
            let used_by_class = project.world.classes.values().any(|d| d.file == asset.file);
            if !used_by_actor && !used_by_retarget && !used_by_class {
                unused_assets.push(i);
            }
            if !project.root.join("Content").join(&asset.file).is_file() {
                missing_files.push(i);
            }
        }
        let mut seen = HashSet::new();
        for map in asset.mesh.materials.iter().flat_map(|m| m.textures()) {
            let ptr = std::sync::Arc::as_ptr(&map.image) as usize;
            if seen.insert(ptr) && map.image.width.max(map.image.height) >= 2048 {
                oversized_textures.push((
                    i,
                    map.image.name.clone(),
                    map.image.width,
                    map.image.height,
                ));
            }
        }
    }
    let duplicate_names = names
        .into_iter()
        .filter(|(_, indices)| indices.len() > 1)
        .collect();
    AssetAuditReport {
        unused_assets,
        missing_files,
        oversized_textures,
        duplicate_names,
    }
}

pub(super) fn smart_filter_matches(
    project: &Project,
    asset_index: usize,
    query: &str,
) -> bool {
    let Some(asset) = project.assets.get(asset_index) else {
        return false;
    };
    query
        .split_whitespace()
        .all(|term| match term.to_ascii_lowercase().as_str() {
            "unused" => {
                asset.builtin.is_none()
                    && project.actors.iter().all(|a| a.asset != asset_index)
                    && project
                        .retargeted()
                        .iter()
                        .all(|r| r.source != asset_index && r.target != asset_index)
            }
            "rigged" => asset.mesh.rig.is_some(),
            "static" => asset.builtin.is_none() && asset.mesh.rig.is_none(),
            "has:textures" => asset
                .mesh
                .materials
                .iter()
                .any(|m| m.textures().next().is_some()),
            "highpoly" => asset.mesh.vertices.len() / 3 >= 25_000,
            other => {
                asset.name.to_lowercase().contains(other)
                    || asset.file.to_lowercase().contains(other)
                    || asset
                        .mesh
                        .materials
                        .iter()
                        .any(|m| m.name.to_lowercase().contains(other))
            }
        })
}

impl Editor {
    fn ensure_asset_tools_loaded(&mut self) {
        if self.asset_tools.loaded_root.as_ref() != Some(&self.project.root) {
            let store = AssetToolsStore::load(&self.project.root);
            self.asset_tools.store = store;
            self.asset_tools.loaded_root = Some(self.project.root.clone());
            self.asset_tools.watch_mtimes.clear();
            self.asset_tools.last_watch_poll = None;
            if self.asset_tools.collection_color == [0, 0, 0] {
                self.asset_tools.collection_color = [66, 150, 250];
                self.asset_tools.folder_color_pick = [200, 169, 110];
            }
        }
    }

    pub(super) fn save_asset_tools_store(&self) {
        let _ = self.asset_tools.store.save(&self.project.root);
    }

    pub(super) fn track_imported_source(&mut self, asset_index: usize, source: &Path) {
        self.ensure_asset_tools_loaded();
        let Some(asset) = self.project.assets.get(asset_index) else {
            return;
        };
        if asset.builtin.is_some() {
            return;
        }
        let abs = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
        if let Ok(meta) = fs::metadata(&abs) {
            if let Ok(mtime) = meta.modified() {
                self.asset_tools.watch_mtimes.insert(asset.file.clone(), mtime);
            }
        }
        self.asset_tools
            .store
            .sources
            .insert(asset.file.clone(), abs.to_string_lossy().into_owned());
        self.save_asset_tools_store();
    }

    pub(super) fn open_asset_tools(&mut self, tab: AssetToolTab, asset: Option<usize>) {
        self.ensure_asset_tools_loaded();
        self.asset_tools.open = true;
        self.asset_tools.tab = tab;
        if let Some(i) = asset.or(self.selected_asset) {
            self.asset_tools.focus_asset = Some(i);
            if let Some(a) = self.project.assets.get(i) {
                self.asset_tools.rename_draft = a.name.clone();
                self.asset_tools.source_input = self
                    .asset_tools
                    .store
                    .sources
                    .get(&a.file)
                    .cloned()
                    .unwrap_or_default();
            }
        }
    }

    pub(super) fn reimport_asset_and_refresh_gpu(
        &mut self,
        index: usize,
        source_override: Option<&Path>,
    ) -> Result<()> {
        let editing = self.asset_editors.editing_asset(index);
        anyhow::ensure!(!editing || !self.asset_editors.dirty_draft(),
            "Save or reset the material draft before reimporting this asset.");
        self.project.reimport_asset(index, source_override)?;
        // Even a clean preview may now refer to a different slot.
        if editing {
            self.asset_editors = Default::default();
        }
        self.asset_modes.invalidate_asset(index);
        self.texture_thumbnails.clear();
        let gpu = self.gpu.upload(&self.project.assets[index].mesh);
        if index < self.meshes.len() {
            self.meshes[index] = gpu;
        }
        self.posed_meshes.clear();
        self.dirty = true;
        if let Some(src) = source_override {
            self.track_imported_source(index, src);
        } else if let Some(asset) = self.project.assets.get(index) {
            let p = self.project.root.join("Content").join(&asset.file);
            if let Ok(mtime) = fs::metadata(p).and_then(|m| m.modified()) {
                self.asset_tools
                    .watch_mtimes
                    .insert(asset.file.clone(), mtime);
            }
        }
        Ok(())
    }

    pub(super) fn remove_unused_asset_from_editor(&mut self, index: usize) -> Result<()> {
        let old_name = self
            .project
            .assets
            .get(index)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        anyhow::ensure!(!self.asset_editors.editing_asset(index) || !self.asset_editors.dirty_draft(),
            "Save or reset the material draft before removing this asset.");
        self.project.remove_unused_asset(index)?;
        self.asset_editors.removed_asset(index);
        self.asset_modes = Default::default();
        self.texture_thumbnails.clear();
        if let Some(focus) = self.asset_tools.focus_asset {
            self.asset_tools.focus_asset = match focus.cmp(&index) {
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(focus - 1),
                std::cmp::Ordering::Less => Some(focus),
            };
        }
        if index < self.meshes.len() {
            self.meshes.remove(index);
        }
        self.posed_meshes.clear();
        if self.selected_asset == Some(index) {
            self.selected_asset = None;
        } else if let Some(sel) = &mut self.selected_asset {
            if *sel > index {
                *sel -= 1;
            }
        }
        if let ContentPath::Model(ref mut folder, _) = self.content_path {
            if *folder == index {
                self.content_path = ContentPath::Root;
            } else if *folder > index {
                *folder -= 1;
            }
        }
        self.dirty = true;
        self.status = (true, format!("Removed unused asset {old_name}"));
        Ok(())
    }

    pub(super) fn poll_asset_watcher(&mut self) {
        self.ensure_asset_tools_loaded();
        if !self.asset_tools.store.auto_reimport {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.asset_tools.last_watch_poll {
            if now.duration_since(last).as_secs_f32() < WATCH_POLL_SECONDS {
                return;
            }
        }
        self.asset_tools.last_watch_poll = Some(now);
        let candidates: Vec<(usize, String, PathBuf, bool)> = self
            .project
            .assets
            .iter()
            .enumerate()
            .filter(|(_, a)| a.builtin.is_none() && !a.file.is_empty())
            .filter_map(|(i, a)| {
                if let Some(ext_path) = self.asset_tools.store.sources.get(&a.file) {
                    let p = PathBuf::from(ext_path);
                    if p.is_file() {
                        return Some((i, a.file.clone(), p, true));
                    }
                }
                let internal = self.project.root.join("Content").join(&a.file);
                internal.is_file().then(|| (i, a.file.clone(), internal, false))
            })
            .collect();

        for (index, key, path, external) in candidates {
            let Ok(mtime) = fs::metadata(&path).and_then(|m| m.modified()) else {
                continue;
            };
            match self.asset_tools.watch_mtimes.get(&key).copied() {
                None => {
                    self.asset_tools.watch_mtimes.insert(key, mtime);
                }
                Some(prev) if mtime > prev => {
                    // Leave the old timestamp pending until editing is resolved.
                    if self.asset_editors.editing_asset(index) && self.asset_editors.dirty_draft() {
                        continue;
                    }
                    let src_override = external.then_some(path.as_path());
                    match self.reimport_asset_and_refresh_gpu(index, src_override) {
                        Ok(()) => {
                            self.asset_tools.watch_mtimes.insert(key, mtime);
                            self.asset_tools.reimported_count += 1;
                            let msg = format!(
                                "Auto-reimported {} from {}",
                                self.project.assets[index].name,
                                path.display()
                            );
                            self.status = (true, msg);
                        }
                        Err(err) => {
                            self.asset_tools.watch_mtimes.insert(key, mtime);
                            self.status = (false, format!("Auto-reimport failed: {err:#}"));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn rename_asset_with_redirector(&mut self, index: usize, new_name: &str) -> Result<()> {
        self.ensure_asset_tools_loaded();
        let Some(asset) = self.project.assets.get(index) else {
            anyhow::bail!("Select an asset first");
        };
        let old_name = asset.name.clone();
        let file = asset.file.clone();
        self.project.rename_asset(index, new_name)?;
        if old_name != self.project.assets[index].name {
            self.asset_tools.store.redirectors.push(AssetRedirector {
                old_name,
                old_file: file.clone(),
                target_file: file,
            });
            self.save_asset_tools_store();
            self.dirty = true;
        }
        Ok(())
    }

    pub(super) fn fix_up_redirectors(&mut self) -> usize {
        self.ensure_asset_tools_loaded();
        let active_files: HashSet<&str> =
            self.project.assets.iter().map(|a| a.file.as_str()).collect();
        let before = self.asset_tools.store.redirectors.len();
        self.asset_tools
            .store
            .redirectors
            .retain(|r| !active_files.contains(r.target_file.as_str()));
        let cleared = before.saturating_sub(self.asset_tools.store.redirectors.len());
        self.save_asset_tools_store();
        self.status = (
            true,
            if cleared > 0 {
                format!("Fixed up and cleared {cleared} resolved redirector(s)")
            } else {
                "All asset redirectors are clean or pointing to missing files".into()
            },
        );
        cleared
    }

    pub(super) fn asset_matches_browser_filters(&self, index: usize) -> bool {
        if let Some(col_name) = &self.asset_tools.active_collection {
            let Some(asset) = self.project.assets.get(index) else {
                return false;
            };
            if let Some(col) = self
                .asset_tools
                .store
                .collections
                .iter()
                .find(|c| &c.name == col_name)
            {
                if !col.files.contains(&asset.file) {
                    return false;
                }
            }
        }
        if let Some(smart) = &self.asset_tools.active_smart_query {
            if !smart_filter_matches(&self.project, index, smart) {
                return false;
            }
        }
        true
    }

    pub(super) fn content_browser_collections_sidebar(&mut self, ui: &mut egui::Ui) {
        self.ensure_asset_tools_loaded();
        ui.separator();
        ui.horizontal(|ui| {
            ui.small("Collections");
            if ui.small_button("+").on_hover_text("Manage Collections & Filters").clicked() {
                self.open_asset_tools(AssetToolTab::Collections, self.selected_asset);
            }
        });
        if ui
            .selectable_label(
                self.asset_tools.active_collection.is_none()
                    && self.asset_tools.active_smart_query.is_none(),
                "All Items",
            )
            .clicked()
        {
            self.asset_tools.active_collection = None;
            self.asset_tools.active_smart_query = None;
        }
        let cols: Vec<_> = self
            .asset_tools
            .store
            .collections
            .iter()
            .map(|c| (c.name.clone(), c.color, c.files.len()))
            .collect();
        for (name, [r, g, b], count) in cols {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8., 8.), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4., C::from_rgb(r, g, b));
                let active = self.asset_tools.active_collection.as_ref() == Some(&name);
                if ui
                    .selectable_label(active, format!("{} ({count})", truncate(&name, 12)))
                    .clicked()
                {
                    self.asset_tools.active_collection = if active { None } else { Some(name) };
                }
            });
        }
        ui.small("Smart Filters");
        let smarts = self.asset_tools.store.smart_filters.clone();
        for filter in smarts {
            let active = self.asset_tools.active_smart_query.as_ref() == Some(&filter.query);
            if ui
                .selectable_label(active, truncate(&filter.name, 16))
                .on_hover_text(&filter.query)
                .clicked()
            {
                self.asset_tools.active_smart_query =
                    if active { None } else { Some(filter.query) };
            }
        }
    }

    pub(super) fn content_browser_asset_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        asset_index: usize,
    ) {
        self.ensure_asset_tools_loaded();
        let asset_file = self.project.assets[asset_index].file.clone();
        let builtin = self.project.assets[asset_index].builtin.is_some();
        if ui.button("Reference Viewer...").clicked() {
            self.open_asset_tools(AssetToolTab::ReferenceViewer, Some(asset_index));
            ui.close_menu();
        }
        if ui.button("Size Map...").clicked() {
            self.open_asset_tools(AssetToolTab::SizeMap, Some(asset_index));
            ui.close_menu();
        }
        if !builtin {
            if ui.button("Reimport Asset").clicked() {
                match self.reimport_asset_and_refresh_gpu(asset_index, None) {
                    Ok(()) => self.status = (true, "Reimported asset".into()),
                    Err(e) => self.status = (false, format!("{e:#}")),
                }
                ui.close_menu();
            }
            if ui.button("Rename / Audit / Migrate...").clicked() {
                self.open_asset_tools(AssetToolTab::AuditRedirectors, Some(asset_index));
                ui.close_menu();
            }
        }
        ui.menu_button("Collections", |ui| {
            let mut changed = false;
            for col in &mut self.asset_tools.store.collections {
                let mut member = col.files.contains(&asset_file);
                if ui.checkbox(&mut member, &col.name).changed() {
                    if member {
                        col.files.insert(asset_file.clone());
                    } else {
                        col.files.remove(&asset_file);
                    }
                    changed = true;
                }
            }
            if self.asset_tools.store.collections.is_empty() {
                ui.weak("No collections yet.");
            }
            if ui.button("Manage Collections...").clicked() {
                self.open_asset_tools(AssetToolTab::Collections, Some(asset_index));
                ui.close_menu();
            }
            if changed {
                self.save_asset_tools_store();
            }
        });
    }

    pub(super) fn asset_tools_window(&mut self, ctx: &egui::Context) {
        self.ensure_asset_tools_loaded();
        if !self.asset_tools.open {
            return;
        }
        let mut open = self.asset_tools.open;
        egui::Window::new("Asset Management & Content Tools")
            .open(&mut open)
            .resizable(true)
            .default_size([780., 510.])
            .min_width(480.)
            .min_height(320.)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
                    for (tab, label) in AssetToolTab::ALL {
                        let active = self.asset_tools.tab == tab;
                        if ui
                            .add(egui::Button::new(label).fill(if active { BLUE } else { TOOL }))
                            .clicked()
                        {
                            self.asset_tools.tab = tab;
                        }
                    }
                });
                ui.separator();
                match self.asset_tools.tab {
                    AssetToolTab::ReferenceViewer => self.draw_reference_viewer(ui),
                    AssetToolTab::SizeMap => self.draw_size_map(ui),
                    AssetToolTab::AuditRedirectors => self.draw_audit_and_redirectors(ui),
                    AssetToolTab::Collections => self.draw_collections_panel(ui),
                    AssetToolTab::WatchReimport => self.draw_watch_reimport(ui),
                }
            });
        self.asset_tools.open = open;
    }

    fn pick_focus_asset(&mut self, ui: &mut egui::Ui) {
        let current = self
            .asset_tools
            .focus_asset
            .filter(|&i| i < self.project.assets.len())
            .or_else(|| {
                self.project
                    .assets
                    .iter()
                    .position(|a| a.builtin != Some(Builtin::SceneProxy))
            });
        self.asset_tools.focus_asset = current;
        let label = current
            .and_then(|i| self.project.assets.get(i))
            .map_or("None", |a| a.name.as_str());
        ui.horizontal(|ui| {
            ui.label("Target Asset:");
            egui::ComboBox::from_id_salt("asset-tools-focus")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (i, a) in self.project.assets.iter().enumerate() {
                        if a.builtin == Some(Builtin::SceneProxy) {
                            continue;
                        }
                        if ui
                            .selectable_value(&mut self.asset_tools.focus_asset, Some(i), &a.name)
                            .changed()
                        {
                            self.asset_tools.rename_draft = a.name.clone();
                            self.asset_tools.source_input = self
                                .asset_tools
                                .store
                                .sources
                                .get(&a.file)
                                .cloned()
                                .unwrap_or_default();
                        }
                    }
                });
        });
    }

    fn draw_reference_viewer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.pick_focus_asset(ui);
            ui.separator();
            ui.small("Depth");
            let mut d = self.asset_tools.depth.max(1);
            if ui.add(egui::DragValue::new(&mut d).range(1..=3)).changed() {
                self.asset_tools.depth = d;
            }
        });
        let Some(index) = self.asset_tools.focus_asset else {
            ui.weak("Import or add an asset to inspect dependencies.");
            return;
        };
        let Some(deps) = build_asset_dependencies(&self.project, index) else {
            return;
        };
        let center_name = self.project.assets[index].name.clone();

        // Interactive node graph canvas
        let size = egui::vec2(ui.available_width().max(320.), 220.);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., C::from_rgb(24, 26, 30));

        let center_box = Rect::from_center_size(rect.center(), egui::vec2(160., 46.));
        let left_x = rect.left() + 86.;
        let right_x = rect.right() - 86.;

        let mut upstream: Vec<(String, String, Option<usize>)> = deps
            .materials
            .iter()
            .take(4)
            .map(|m| (format!("Mat: {}", truncate(m, 14)), m.clone(), None))
            .collect();
        for (tex, w, h) in deps.textures.iter().take(3) {
            upstream.push((
                format!("Tex: {} ({w}x{h})", truncate(tex, 10)),
                tex.clone(),
                None,
            ));
        }
        for &src in &deps.retarget_sources {
            upstream.push((
                format!("RigSrc: {}", truncate(&self.project.assets[src].name, 12)),
                self.project.assets[src].name.clone(),
                Some(src),
            ));
        }

        let mut downstream: Vec<(String, Option<usize>)> = deps
            .placing_actors
            .iter()
            .take(5)
            .map(|&a| (format!("Actor: {}", truncate(&self.project.actors[a].name, 14)), Some(a)))
            .collect();
        for lvl in &deps.level_uses {
            downstream.push((format!("Level: {}", truncate(lvl, 16)), None));
        }
        for &tgt in &deps.retarget_targets {
            downstream.push((
                format!("RetargetTo: {}", truncate(&self.project.assets[tgt].name, 12)),
                None,
            ));
        }

        let draw_column = |items: &[(String, bool)], x: f32, inbound: bool| {
            let count = items.len().max(1);
            for (idx, (label, _)) in items.iter().enumerate() {
                let t = (idx as f32 + 0.5) / count as f32;
                let y = egui::lerp(rect.top() + 18. ..=rect.bottom() - 18., t);
                let node = Rect::from_center_size(egui::pos2(x, y), egui::vec2(150., 26.));
                p.rect(
                    node,
                    3.,
                    C::from_gray(38),
                    Stroke::new(1_f32, if inbound { C::from_rgb(100, 180, 110) } else { BLUE }),
                    StrokeKind::Inside,
                );
                let (from, to) = if inbound {
                    (node.right_center(), center_box.left_center())
                } else {
                    (center_box.right_center(), node.left_center())
                };
                p.line_segment([from, to], Stroke::new(1.5_f32, C::from_gray(115)));
                p.text(
                    node.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(11.),
                    TEXT,
                );
            }
        };

        let left_items: Vec<_> = upstream.iter().map(|(l, _, _)| (l.clone(), true)).collect();
        let right_items: Vec<_> = downstream.iter().map(|(l, _)| (l.clone(), false)).collect();
        draw_column(&left_items, left_x, true);
        draw_column(&right_items, right_x, false);

        p.rect(
            center_box,
            4.,
            C::from_rgb(20, 62, 102),
            Stroke::new(1.5_f32, BLUE),
            StrokeKind::Inside,
        );
        p.text(
            center_box.center(),
            egui::Align2::CENTER_CENTER,
            truncate(&center_name, 18),
            egui::FontId::proportional(12.),
            TEXT,
        );

        ui.add_space(6.);
        egui::ScrollArea::vertical().max_height(180.).show(ui, |ui| {
            ui.columns(2, |cols| {
                cols[0].strong("Dependencies (Used by this asset)");
                if deps.materials.is_empty() && deps.textures.is_empty() && deps.retarget_sources.is_empty() {
                    cols[0].weak("No external dependencies.");
                }
                for m in &deps.materials {
                    cols[0].label(format!("• Material: {m}"));
                }
                for (t, w, h) in &deps.textures {
                    cols[0].label(format!("• Texture: {t} ({w}×{h})"));
                }
                for &src in &deps.retarget_sources {
                    if cols[0]
                        .button(format!("Inspect Retarget Source: {}", self.project.assets[src].name))
                        .clicked()
                    {
                        self.asset_tools.focus_asset = Some(src);
                    }
                }
                if let Some(src) = self
                    .asset_tools
                    .store
                    .sources
                    .get(&self.project.assets[index].file)
                {
                    cols[0].weak(format!("Source: {src}"));
                }

                cols[1].strong("Referencers (Scene & Levels)");
                if deps.placing_actors.is_empty() && deps.level_uses.is_empty() {
                    cols[1].weak("Not placed in any level (candidate for cleanup).");
                }
                for &a in &deps.placing_actors {
                    let seq = if deps.sequence_actors.contains(&a) {
                        " [Sequencer]"
                    } else {
                        ""
                    };
                    if cols[1]
                        .button(format!("Select Actor: {}{seq}", self.project.actors[a].name))
                        .clicked()
                    {
                        self.select_actor(a);
                        self.reveal_outliner = Some(a);
                    }
                }
                for lvl in &deps.level_uses {
                    cols[1].label(format!("• Level: {lvl}"));
                }
            });
        });
    }

    fn draw_size_map(&mut self, ui: &mut egui::Ui) {
        let mut entries = compute_size_map(&self.project);
        entries.sort_by(|a, b| b.memory_bytes().cmp(&a.memory_bytes()));
        let total_mem: usize = entries.iter().map(AssetSizeEntry::memory_bytes).sum();
        let total_disk: u64 = entries.iter().map(|e| e.disk_bytes).sum();

        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Total In-Memory: {}", format_bytes(total_mem as u64)));
            ui.separator();
            ui.strong(format!("Content Disk Footprint: {}", format_bytes(total_disk)));
            ui.separator();
            let tm = self.gpu.texture_memory();
            ui.weak(format!("GPU Active Textures: {}", format_bytes(tm.live.bytes())));
        });

        // Proportional Treemap bar
        let bar_size = egui::vec2(ui.available_width().max(260.), 68.);
        let (bar_rect, _) = ui.allocate_exact_size(bar_size, egui::Sense::hover());
        let p = ui.painter_at(bar_rect);
        p.rect_filled(bar_rect, 3., C::from_gray(24));
        if total_mem > 0 {
            let mut x = bar_rect.left();
            let colors = [
                C::from_rgb(56, 128, 214),
                C::from_rgb(77, 168, 108),
                C::from_rgb(209, 146, 61),
                C::from_rgb(184, 84, 132),
                C::from_rgb(138, 114, 210),
            ];
            for (rank, entry) in entries.iter().take(12).enumerate() {
                let frac = entry.memory_bytes() as f32 / total_mem as f32;
                let w = (bar_rect.width() * frac).max(3.);
                let tile = Rect::from_min_max(
                    egui::pos2(x, bar_rect.top() + 2.),
                    egui::pos2((x + w - 2.).min(bar_rect.right()), bar_rect.bottom() - 2.),
                );
                if tile.width() >= 2. {
                    p.rect_filled(tile, 2., colors[rank % colors.len()]);
                    if tile.width() >= 54. {
                        p.text(
                            tile.center(),
                            egui::Align2::CENTER_CENTER,
                            truncate(&entry.name, 12),
                            egui::FontId::proportional(11.),
                            C::WHITE,
                        );
                    }
                }
                x += w;
                if x >= bar_rect.right() {
                    break;
                }
            }
        }
        ui.separator();
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("size-map-table")
                .striped(true)
                .spacing([14., 5.])
                .show(ui, |ui| {
                    for h in ["Asset", "Triangles", "Textures", "Geometry", "Textures RAM", "Total RAM", "Disk"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for entry in &entries {
                        if ui.selectable_label(self.selected_asset == Some(entry.index), &entry.name).clicked() {
                            self.selected_asset = Some(entry.index);
                            self.asset_tools.focus_asset = Some(entry.index);
                        }
                        ui.label(entry.triangles.to_string());
                        ui.label(entry.texture_count.to_string());
                        ui.label(format_bytes(entry.vertex_bytes as u64));
                        ui.label(format_bytes(entry.texture_bytes as u64));
                        ui.strong(format_bytes(entry.memory_bytes() as u64));
                        ui.label(if entry.disk_bytes > 0 { format_bytes(entry.disk_bytes) } else { "Built-in".into() });
                        ui.end_row();
                    }
                });
        });
    }

    fn draw_audit_and_redirectors(&mut self, ui: &mut egui::Ui) {
        let report = audit_project_assets(&self.project);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Unused: {}", report.unused_assets.len()));
            ui.separator();
            ui.strong(format!("Missing Files: {}", report.missing_files.len()));
            ui.separator();
            ui.strong(format!("2K+ Textures: {}", report.oversized_textures.len()));
            ui.separator();
            ui.strong(format!("Redirectors: {}", self.asset_tools.store.redirectors.len()));
            if ui.button("Fix Up Redirectors").clicked() {
                self.fix_up_redirectors();
            }
        });
        ui.separator();
        ui.strong("Rename / Migrate Selected Asset");
        self.pick_focus_asset(ui);
        if let Some(index) = self.asset_tools.focus_asset.filter(|&i| i < self.project.assets.len()) {
            let builtin = self.project.assets[index].builtin.is_some();
            ui.horizontal(|ui| {
                ui.label("Rename:");
                ui.add(egui::TextEdit::singleline(&mut self.asset_tools.rename_draft).desired_width(180.));
                if ui
                    .add_enabled(!builtin, egui::Button::new("Apply Rename (+Redirector)"))
                    .clicked()
                {
                    let draft = self.asset_tools.rename_draft.clone();
                    match self.rename_asset_with_redirector(index, &draft) {
                        Ok(()) => self.status = (true, format!("Renamed asset to {draft} with redirector")),
                        Err(e) => self.status = (false, format!("{e:#}")),
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Migrate to Project:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.asset_tools.migrate_dest)
                        .hint_text("Path to destination Rust3D project directory")
                        .desired_width(290.),
                );
                if ui
                    .add_enabled(!builtin, egui::Button::new("Migrate Asset"))
                    .clicked()
                {
                    let dest = PathBuf::from(self.asset_tools.migrate_dest.trim());
                    match self.project.migrate_asset_to_project(index, &dest) {
                        Ok(new_idx) => {
                            self.status = (true, format!("Migrated asset as slot #{new_idx} in {}", dest.display()));
                        }
                        Err(e) => self.status = (false, format!("Migrate failed: {e:#}")),
                    }
                }
            });
        }
        ui.separator();
        let mut remove = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong("Unused in this level");
            if report.unused_assets.is_empty() {
                ui.weak("No unused imported assets found.");
            } else {
                for &idx in &report.unused_assets {
                    if idx >= self.project.assets.len() {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.label(format!("• {} ({})", self.project.assets[idx].name, self.project.assets[idx].file));
                        if ui.small_button("Remove from Level")
                            .on_hover_text("Keep the Content file for other levels and recovery.")
                            .clicked()
                        {
                            remove = Some(idx);
                        }
                    });
                }
            }
            if !report.oversized_textures.is_empty() {
                ui.add_space(6.);
                ui.strong("High-Resolution Textures (>= 2048px)");
                for (i, tex, w, h) in &report.oversized_textures {
                    ui.label(format!("• {} -> {tex} ({w}×{h})", self.project.assets[*i].name));
                }
            }
            if !report.duplicate_names.is_empty() {
                ui.add_space(6.);
                ui.strong("Duplicate Display Names");
                for (name, indices) in &report.duplicate_names {
                    ui.label(format!("• \"{name}\" ({} assets)", indices.len()));
                }
            }
            if !self.asset_tools.store.redirectors.is_empty() {
                ui.add_space(6.);
                ui.strong("Tracked Asset Redirectors");
                for r in &self.asset_tools.store.redirectors {
                    ui.weak(format!("• {} ({}) -> {}", r.old_name, r.old_file, r.target_file));
                }
            }
        });
        // Finish drawing all rows before invalidating the report's indices.
        if let Some(index) = remove {
            if let Err(e) = self.remove_unused_asset_from_editor(index) {
                self.status = (false, format!("{e:#}"));
            }
        }
    }

    fn draw_collections_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("New Collection:");
            ui.add(egui::TextEdit::singleline(&mut self.asset_tools.collection_draft).desired_width(140.));
            ui.color_edit_button_srgb(&mut self.asset_tools.collection_color);
            if ui.button("Create Collection").clicked() {
                let name = self.asset_tools.collection_draft.trim().to_owned();
                if !name.is_empty()
                    && !self.asset_tools.store.collections.iter().any(|c| c.name == name)
                {
                    let color = self.asset_tools.collection_color;
                    self.asset_tools.store.collections.push(AssetCollection {
                        name,
                        color,
                        shared: true,
                        files: BTreeSet::new(),
                    });
                    self.asset_tools.collection_draft.clear();
                    self.save_asset_tools_store();
                }
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Save Smart Filter:");
            ui.add(
                egui::TextEdit::singleline(&mut self.asset_tools.smart_name)
                    .hint_text("Name")
                    .desired_width(110.),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.asset_tools.smart_query)
                    .hint_text("Query (e.g. rigged, unused, has:textures, highpoly)")
                    .desired_width(240.),
            );
            if ui.button("Save Filter").clicked() {
                let n = self.asset_tools.smart_name.trim().to_owned();
                let q = self.asset_tools.smart_query.trim().to_owned();
                if !n.is_empty() && !q.is_empty() {
                    self.asset_tools
                        .store
                        .smart_filters
                        .push(SmartFilter { name: n, query: q });
                    self.asset_tools.smart_name.clear();
                    self.asset_tools.smart_query.clear();
                    self.save_asset_tools_store();
                }
            }
        });
        ui.separator();
        let selected_file = self
            .asset_tools
            .focus_asset
            .or(self.selected_asset)
            .and_then(|i| self.project.assets.get(i))
            .map(|a| (a.name.clone(), a.file.clone()));
        if let Some((name, _)) = &selected_file {
            ui.weak(format!("Active Asset: {name} (click checkboxes to add/remove)"));
        }
        let mut save = false;
        let mut remove_idx = None;
        for (i, col) in self.asset_tools.store.collections.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.color_edit_button_srgb(&mut col.color);
                ui.strong(&col.name);
                ui.weak(format!("({} assets)", col.files.len()));
                if let Some((_, file)) = &selected_file {
                    let mut member = col.files.contains(file);
                    if ui.checkbox(&mut member, "Contains Selected").changed() {
                        if member {
                            col.files.insert(file.clone());
                        } else {
                            col.files.remove(file);
                        }
                        save = true;
                    }
                }
                if ui.small_button("Delete").clicked() {
                    remove_idx = Some(i);
                }
            });
        }
        if let Some(i) = remove_idx {
            self.asset_tools.store.collections.remove(i);
            save = true;
        }
        if save {
            self.save_asset_tools_store();
        }
    }

    fn draw_watch_reimport(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(
                &mut self.asset_tools.store.auto_reimport,
                "Auto-Reimport Modified Source Files (polls external & Content/ paths)",
            )
            .changed()
        {
            self.save_asset_tools_store();
        }
        ui.weak(format!(
            "Auto-reimported this session: {}",
            self.asset_tools.reimported_count
        ));
        ui.separator();
        self.pick_focus_asset(ui);
        if let Some(index) = self.asset_tools.focus_asset.filter(|&i| i < self.project.assets.len()) {
            let asset = &self.project.assets[index];
            if asset.builtin.is_none() {
                ui.horizontal(|ui| {
                    ui.label("External Source Path:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.asset_tools.source_input)
                            .hint_text("Optional original .glb/.vrm/.fbx/.obj file on disk")
                            .desired_width(300.),
                    );
                    if ui.button("Link & Reimport").clicked() {
                        let p = PathBuf::from(self.asset_tools.source_input.trim());
                        match self.reimport_asset_and_refresh_gpu(index, Some(&p)) {
                            Ok(()) => {
                                self.status = (true, format!("Reimported and linked {}", p.display()));
                            }
                            Err(e) => self.status = (false, format!("{e:#}")),
                        }
                    }
                });
            }
        }
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let rows: Vec<_> = self
                .project
                .assets
                .iter()
                .enumerate()
                .filter(|(_, a)| a.builtin.is_none())
                .map(|(i, a)| (i, a.name.clone(), a.file.clone()))
                .collect();
            for (i, name, file) in rows {
                ui.horizontal(|ui| {
                    ui.label(truncate(&name, 22));
                    let source = self
                        .asset_tools
                        .store
                        .sources
                        .get(&file)
                        .cloned()
                        .unwrap_or_else(|| format!("Content/{file}"));
                    ui.weak(truncate(&source, 46));
                    if ui.small_button("Reimport Now").clicked() {
                        let ext = self.asset_tools.store.sources.get(&file).map(PathBuf::from);
                        match self.reimport_asset_and_refresh_gpu(i, ext.as_deref()) {
                            Ok(()) => self.status = (true, format!("Reimported {name}")),
                            Err(e) => self.status = (false, format!("{e:#}")),
                        }
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::SceneActorKind;

    #[test]
    fn removing_a_level_asset_keeps_shared_content_and_recovery() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Shared Content")?;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let i = project.import(&source)?;
        let level = crate::project::Level::named("Second")?;
        project.write_new_level(&level, false)?;
        project.save()?;
        let file = project.root.join("Content").join(&project.assets[i].file);
        let bytes = fs::read(&file)?;
        project.place(i)?;
        project.save_recovery()?;
        let mut main = Project::open_existing(&project.root)?;
        main.remove_unused_asset(i)?;
        assert_eq!(fs::read(file)?, bytes);
        assert_eq!(Project::open_existing(&project.root)?.assets.len(), 1);
        main.save()?;
        assert!(Project::open_existing(&project.root)?.assets.is_empty());
        assert_eq!(main.open_level(&level, false)?.assets.len(), 1);
        assert_eq!(main.open_level(&crate::project::Level::Main, true)?.actors.len(), 1);
        Ok(())
    }

    #[test]
    fn reference_viewer_size_map_audit_and_smart_filters_work() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Asset Tools Test")?;
        let glb = dir.path().join("prop.glb");
        fs::write(&glb, crate::import::transformed_material_fixture())?;
        let imported = project.import(&glb)?;
        let actor = project.place(imported)?;

        let deps = build_asset_dependencies(&project, imported).unwrap();
        assert_eq!(deps.placing_actors, vec![actor]);
        assert!(!deps.textures.is_empty());

        let sizes = compute_size_map(&project);
        let entry = sizes.iter().find(|e| e.index == imported).unwrap();
        assert!(entry.vertex_bytes > 0);
        assert!(entry.disk_bytes > 0);
        assert!(smart_filter_matches(&project, imported, "has:textures"));
        assert!(!smart_filter_matches(&project, imported, "unused"));

        let orphan = project.import(&glb)?;
        assert!(smart_filter_matches(&project, orphan, "unused"));
        let audit = audit_project_assets(&project);
        assert!(audit.unused_assets.contains(&orphan));
        assert!(!audit.unused_assets.contains(&imported));

        project.remove_unused_asset(orphan)?;
        assert!(!audit_project_assets(&project).unused_assets.contains(&orphan));

        // Migration to another project preserves asset and overrides safely.
        let dest_dir = tempfile::tempdir()?;
        let dest = Project::create(dest_dir.path(), "Dest Project")?;
        let new_slot = project.migrate_asset_to_project(imported, &dest.root)?;
        let reopened = Project::open_existing(&dest.root)?;
        assert!(reopened.assets.get(new_slot).is_some());
        let _ = project.place_scene_actor(SceneActorKind::PointLight, Vec3::ZERO)?;
        Ok(())
    }

    #[test]
    fn asset_tools_store_round_trips_and_reimport_preserves_actors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Reimport Test")?;
        let glb = dir.path().join("model.glb");
        fs::write(&glb, crate::import::transformed_material_fixture())?;
        let asset_idx = project.import(&glb)?;
        let actor = project.place(asset_idx)?;

        let mut store = AssetToolsStore::load(dir.path());
        store.sources.insert(
            project.assets[asset_idx].file.clone(),
            glb.to_string_lossy().into_owned(),
        );
        store.collections.push(AssetCollection {
            name: "Hero Props".into(),
            color: [255, 180, 64],
            shared: true,
            files: BTreeSet::from([project.assets[asset_idx].file.clone()]),
        });
        store.save(dir.path())?;

        let loaded = AssetToolsStore::load(dir.path());
        assert_eq!(loaded.collections.len(), 1);
        assert_eq!(loaded.collections[0].name, "Hero Props");

        project.rename_asset(asset_idx, "Hero Model")?;
        project.reimport_asset(asset_idx, Some(&glb))?;
        assert_eq!(project.actors[actor].asset, asset_idx);
        Ok(())
    }
}
