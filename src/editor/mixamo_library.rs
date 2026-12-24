//! Local motion shelf. Selected motions are copied into project Content so
//! a saved scene never depends on the availability of this computer's shelf.
use eframe::egui;
use std::path::{Path, PathBuf};

const MAX_ENTRIES: usize = 512;
pub(super) const MAX_MOTION_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Entry {
    path: PathBuf,
    label: String,
    terms: String,
}

fn folders() -> Vec<(PathBuf, &'static str)> {
    let downloads = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
        .map(|home| PathBuf::from(home).join("Downloads"));
    let env = |name| std::env::var_os(name).filter(|s| !s.is_empty()).map(PathBuf::from);
    let user = env("RUST3D_MOTION_LIBRARY").or_else(|| downloads.as_ref().map(|d| d.join("Rust3D Motion Library")));
    let legacy = env("RUST3D_MIXAMO_LIBRARY").or_else(|| downloads.as_ref()
        .map(|d| d.join("Mixamo").join("Rust3D Library")));
    let mut roots = Vec::new();
    if let Some(p) = user { roots.push((p, "Library")); }
    if let Some(p) = legacy.filter(|p| !roots.iter().any(|(other, _)| p == other)) {
        roots.push((p, "Mixamo"));
    }
    roots
}

pub(super) fn checked_motion_path(path: &Path) -> anyhow::Result<std::fs::Metadata> {
    anyhow::ensure!(path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| ["glb", "bvh", "vrma"].iter().any(|format| ext.eq_ignore_ascii_case(format))),
        "Expected a BVH, VRMA, or animated humanoid GLB");
    let metadata = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(metadata.is_file() && !metadata.file_type().is_symlink()
        && metadata.len() <= MAX_MOTION_BYTES, "Expected a regular motion file under 16 MiB");
    Ok(metadata)
}

fn scan(root: &Path) -> Vec<Entry> {
    fn visit(root: &Path, dir: &Path, depth: usize, budget: &mut usize, entries: &mut Vec<Entry>) {
        let Ok(children) = std::fs::read_dir(dir) else { return };
        for child in children.flatten() {
            if entries.len() >= MAX_ENTRIES || *budget == 0 { return; }
            *budget -= 1;
            let path = child.path();
            let Ok(kind) = child.file_type() else { continue };
            if kind.is_symlink() { continue; }
            if kind.is_dir() && depth < 4 {
                visit(root, &path, depth + 1, budget, entries);
            } else if kind.is_file() && checked_motion_path(&path).is_ok() {
                let relative = path.strip_prefix(root).unwrap_or(&path).with_extension("");
                let label = relative.components().map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>().join(" / ");
                entries.push(Entry { terms: label.to_lowercase(), label, path });
            }
        }
    }
    let mut entries = Vec::new();
    let mut budget = 4096;
    visit(root, root, 0, &mut budget, &mut entries);
    entries.sort_by(|a,b| a.terms.cmp(&b.terms).then_with(|| a.path.cmp(&b.path)));
    entries
}

pub(super) fn menu(ui: &mut egui::Ui) -> Option<PathBuf> {
    browse(ui, true, true)
}

/// Shared by the sequencer popup and the docked Animation workspace.
pub(super) fn browse(ui: &mut egui::Ui, can_add: bool, popup: bool) -> Option<PathBuf> {
    let id = egui::Id::new("rust3d-local-motion-shelf");
    let query_id = if popup { id.with("query") } else { ui.id().with("query") };
    let folders = folders();
    let mut cached = ui.ctx().data(|d| d.get_temp::<(Vec<(PathBuf, &'static str)>, std::sync::Arc<Vec<Entry>>)>(id));
    let mut query = ui.ctx().data(|d| d.get_temp::<String>(query_id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::TextEdit::singleline(&mut query).hint_text("Find a motion or pack").desired_width(145.));
        if ui.button("Refresh").clicked() { cached = None; }
    });
    ui.ctx().data_mut(|d| d.insert_temp(query_id, query.clone()));
    let entries = if let Some((_, entries)) = cached.filter(|(roots, _)| roots == &folders) {
        entries
    } else {
        let mut merged = Vec::new();
        for (folder, group) in &folders {
            for mut entry in scan(folder).into_iter().take(MAX_ENTRIES - merged.len()) {
                let ext = entry.path.extension().unwrap_or_default().to_string_lossy().to_uppercase();
                entry.label = format!("{group} / {}  [{ext}]", entry.label);
                entry.terms = format!("{} {} {}", group.to_lowercase(), entry.terms, ext.to_lowercase());
                merged.push(entry);
            }
        }
        let entries = std::sync::Arc::new(merged);
        ui.ctx().data_mut(|d| d.insert_temp(id, (folders.clone(), entries.clone())));
        entries
    };
    if entries.is_empty() {
        ui.weak("Put .bvh, .vrma, or animated .glb files in a motion folder and Refresh.");
        for (folder, _) in &folders { ui.label(folder.display().to_string()); }
        return None;
    }
    let query = query.to_lowercase();
    let mut selected = None;
    let mut matches = 0;
    let mut results = |ui: &mut egui::Ui| {
        for entry in entries.iter().filter(|e| query.split_whitespace().all(|term| e.terms.contains(term))) {
            matches += 1;
            let row = ui.add_enabled(can_add, egui::Button::new(&entry.label).wrap())
                .on_hover_text("Add at the playhead, or open the pack’s takes.");
            #[cfg(test)]
            if !popup {
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-animation-motion-file", &entry.path)), row.rect));
            }
            if row.clicked() {
                selected = Some(entry.path.clone());
                if popup { ui.close_menu(); }
            }
        }
        if matches == 0 { ui.weak("No matching motions."); }
    };
    if popup { egui::ScrollArea::vertical().max_height(330.).show(ui, results); }
    else { results(ui); }
    selected
}

#[test]
fn local_mixamo_shelf_scans_categories_without_fbx() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let dialogue = temp.path().join("Dialogue");
    let moves = temp.path().join("Locomotion").join("Pack A");
    std::fs::create_dir_all(&dialogue)?;
    std::fs::create_dir_all(&moves)?;
    for file in [dialogue.join("Talking.glb"), moves.join("Walk.glb"), moves.join("Raw.fbx")] {
        std::fs::write(file, b"test")?;
    }
    let found = scan(temp.path());
    assert_eq!(found.iter().map(|entry| entry.label.as_str()).collect::<Vec<_>>(),
        ["Dialogue / Talking", "Locomotion / Pack A / Walk"]);
    Ok(())
}
