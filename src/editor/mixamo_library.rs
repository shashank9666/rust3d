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

fn root() -> Option<PathBuf> {
    std::env::var_os("RUST3D_MIXAMO_LIBRARY").filter(|s| !s.is_empty()).map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
                .map(|home| PathBuf::from(home).join("Downloads").join("Mixamo").join("Rust3D Library"))
        })
}

pub(super) fn checked_motion_path(path: &Path) -> anyhow::Result<std::fs::Metadata> {
    anyhow::ensure!(path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("glb")), "Expected a prepared Mixamo GLB");
    let metadata = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(metadata.is_file() && !metadata.file_type().is_symlink()
        && metadata.len() <= MAX_MOTION_BYTES, "Expected a regular Mixamo motion under 16 MiB");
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
    let id = egui::Id::new("rust3d-local-mixamo-shelf");
    let Some(folder) = root() else {
        ui.weak("Set RUST3D_MIXAMO_LIBRARY to a folder of prepared Mixamo motions.");
        return None;
    };
    let mut cached = ui.ctx().data(|d| d.get_temp::<(PathBuf, std::sync::Arc<Vec<Entry>>)>(id));
    let mut query = ui.ctx().data(|d| d.get_temp::<String>(id.with("query"))).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut query).hint_text("Find walk, talk, sit…").desired_width(220.));
        if ui.button("Refresh").clicked() { cached = None; }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id.with("query"), query.clone()));
    let entries = if let Some((_, entries)) = cached.filter(|(path, _)| path == &folder) {
        entries
    } else {
        let entries = std::sync::Arc::new(scan(&folder));
        ui.ctx().data_mut(|d| d.insert_temp(id, (folder.clone(), entries.clone())));
        entries
    };
    if entries.is_empty() {
        ui.weak("No prepared Mixamo motions found.");
        ui.label(folder.display().to_string());
        return None;
    }
    let query = query.to_lowercase();
    let mut selected = None;
    let mut matches = 0;
    egui::ScrollArea::vertical().max_height(330.).show(ui, |ui| {
        for entry in entries.iter().filter(|e| query.split_whitespace().all(|term| e.terms.contains(term))) {
            matches += 1;
            if ui.button(&entry.label).clicked() {
                selected = Some(entry.path.clone());
                ui.close_menu();
            }
        }
        if matches == 0 { ui.weak("No matching motions."); }
    });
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
