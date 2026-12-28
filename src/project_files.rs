//! Named level snapshots share the project's owned Content directory.
use super::*;

const LEVELS: &str = "Levels";
const SUFFIX: &str = ".level.re5.json";
const RECENT: &str = "recent-levels.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Level {
    Main,
    Named(String),
}

impl Level {
    pub(crate) fn named(text: &str) -> Result<Self> {
        let name = text.trim();
        let upper = name.to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "MAIN" | "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|p| upper.strip_prefix(p).is_some_and(|n| {
                n.len() == 1 && matches!(n.as_bytes()[0], b'0'..=b'9')
            }));
        ensure!(
            !reserved && !name.is_empty() && name.len() <= 80
                && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')),
            "Use 1 to 80 letters, numbers, spaces, hyphens or underscores; Main is reserved."
        );
        Ok(Self::Named(name.into()))
    }

    pub(crate) fn from_manifest_path(path: &Path) -> Self {
        let s = path.to_string_lossy();
        if let Some(stem) = path.file_name().and_then(|n| n.to_str()) {
            let base = stem
                .strip_suffix(".autosave.level.re5.json")
                .or_else(|| stem.strip_suffix(SUFFIX));
            if let Some(name) = base {
                if s.starts_with(LEVELS) {
                    if let Ok(level) = Self::named(name) {
                        return level;
                    }
                }
            }
        }
        Self::Main
    }

    pub(crate) fn label(&self) -> &str {
        match self { Self::Main => "Main", Self::Named(name) => name }
    }

    pub(super) fn manifest(&self, recovery: bool) -> PathBuf {
        match self {
            Self::Main => PathBuf::from(if recovery { Project::RECOVERY } else { Project::MANIFEST }),
            Self::Named(name) => Path::new(LEVELS).join(format!("{name}{}{SUFFIX}", if recovery { ".autosave" } else { "" })),
        }
    }

    fn valid(&self) -> bool {
        match self { Self::Main => true, Self::Named(n) => Self::named(n).is_ok_and(|l| l == *self) }
    }
}

impl Project {
    pub(crate) fn level_name(&self) -> &str { self.level.label() }

    pub(crate) fn level_bake_path(&self) -> PathBuf {
        self.level_cache_path(crate::light_bake::CACHE_NAME)
    }

    pub(crate) fn level_cache_path(&self, suffix: &str) -> PathBuf {
        match &self.level {
            Level::Main => self.root.join(suffix),
            Level::Named(name) => self.root.join(LEVELS).join(format!("{name}.{suffix}")),
        }
    }

    pub(super) fn level_directory(&self, create: bool) -> Result<PathBuf> {
        let path = self.root.join(LEVELS);
        if create {
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).context("create Levels directory"),
            }
        }
        let m = path.symlink_metadata()?;
        ensure!(m.is_dir() && !m.file_type().is_symlink() && path.canonicalize()? == path,
            "Levels must be a real directory inside this project");
        Ok(path)
    }

    pub(crate) fn levels(&self) -> Result<Vec<Level>> {
        let mut levels = Vec::from([Level::Main]);
        match self.level_directory(false) {
            Ok(dir) => for file in fs::read_dir(dir)? {
                let file = file?;
                if file.file_type()?.is_file() {
                    let name = file.file_name();
                    if let Some(level) = name.to_str().and_then(|n| n.strip_suffix(SUFFIX)).and_then(|n| Level::named(n).ok()) {
                        if level.manifest(false).file_name() == Some(name.as_os_str()) {
                            levels.push(level);
                        }
                    }
                }
            },
            Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) => {},
            Err(e) => return Err(e),
        }
        levels[1..].sort_by_key(|n| n.label().to_lowercase());
        Ok(levels)
    }

    pub(crate) fn open_level(&self, level: &Level, recovery: bool) -> Result<Self> {
        ensure!(level.valid(), "Invalid level name");
        if *level != Level::Main { self.level_directory(false)?; }
        let path = level.manifest(recovery);
        ensure!(self.root.join(&path).symlink_metadata()?.is_file(), "Choose a regular level file");
        let mut opened = Self::open_manifest(&self.root, &path, false)?;
        opened.level = level.clone();
        Ok(opened)
    }

    pub(crate) fn level_has_recovery(&self, level: &Level) -> bool {
        if !level.valid() || (*level != Level::Main && self.level_directory(false).is_err()) {
            return false;
        }
        let Ok(saved) = self.root.join(level.manifest(false)).symlink_metadata() else { return false; };
        let Ok(copy) = self.root.join(level.manifest(true)).symlink_metadata() else { return false; };
        saved.is_file() && copy.is_file() && copy.len() <= Self::MAX_MANIFEST
            && matches!((copy.modified(), saved.modified()), (Ok(a), Ok(b)) if a >= b)
    }

    /// Restore a saved autosave to an independent named level. Assets stay in
    /// the shared project Content; all level-local edits save to the new file.
    pub(crate) fn recover_as_new_level(root: &Path, source: &Level) -> Result<Self> {
        ensure!(source.valid(), "Invalid recovery level");
        let root = root.canonicalize()?;
        let path = source.manifest(true);
        if *source != Level::Main {
            let levels = root.join(LEVELS);
            ensure!(levels.symlink_metadata()?.is_dir() && levels.canonicalize()? == levels,
                "Levels must be a real directory inside this project");
        }
        ensure!(root.join(&path).symlink_metadata()?.is_file(), "Recovery must be a regular file");
        let mut recovered = Self::open_manifest(&root, &path, false)?;
        // Leave room for the suffix at a valid UTF-8 boundary.
        let label = source.label();
        let end = (0..=label.len().min(60)).rev().find(|&i| label.is_char_boundary(i)).unwrap_or(0);
        let label = label[..end].trim_end();
        let levels = recovered.levels()?;
        let next = (1..=999).filter_map(|n| {
            let name = if n == 1 { format!("{label} Recovered") } else { format!("{label} Recovered {n}") };
            Level::named(&name).ok()
        }).find(|next| !levels.iter().any(|old| old.label().to_lowercase() == next.label().to_lowercase()))
            .context("No available name for a recovered level")?;
        recovered.write_new_level(&next, false)?;
        recovered.level = next;
        Ok(recovered)
    }

    pub(crate) fn write_new_level(&self, level: &Level, blank: bool) -> Result<()> {
        ensure!(matches!(level, Level::Named(_)) && level.valid(), "Choose a new level name");
        ensure!(!self.levels()?.iter().any(|l| l.label().to_lowercase() == level.label().to_lowercase()),
            "A level with that name already exists");
        let path = level.manifest(false);
        if blank {
            let mut empty = Self::empty_level(self.root.clone());
            let mut map = std::collections::BTreeMap::new();
            for (old, a) in self.assets.iter().enumerate().filter(|(_, a)| a.builtin.is_none()) {
                let id = empty.assets.len();
                empty.assets.push(a.clone());
                map.insert(old, id);
                if let Some(params) = self.material_overrides.get(&old) {
                    empty.material_overrides.insert(id, params.clone());
                }
            }
            for r in &self.retargeted {
                if let (Some(&source), Some(&target)) = (map.get(&r.source), map.get(&r.target)) {
                    empty.retargeted.push(RetargetRecipe { source, target, ..*r });
                }
            }
            empty.write_manifest(&path, false, true)?;
        } else {
            self.write_manifest(&path, false, true)?;
        }
        Ok(())
    }

    fn empty_level(root: PathBuf) -> Self {
        Self { root, level: Level::Main, retargeted: vec![], assets: vec![], material_overrides: Default::default(),
            actors: vec![], outliner_folders: vec![], sequence: Sequence::default(), blueprint: Blueprint::default(), widget_blueprint: Default::default(), viewport_bookmarks: Default::default(),
            pose_library: Default::default(),
            outdoor: false, terrain: None, world: Default::default() }
    }

    pub(crate) fn recent_levels(&self) -> Vec<Level> {
        let Ok(file) = fs::File::open(self.root.join(RECENT)) else { return vec![]; };
        let mut levels: Vec<Level> = serde_json::from_reader(file.take(8192)).unwrap_or_default();
        let existing = self.levels().unwrap_or_default();
        levels.retain(|l| existing.contains(l));
        levels.truncate(12);
        levels
    }

    pub(crate) fn remember_level(&self, clear: bool) -> Result<()> {
        let mut levels = if clear { vec![] } else { self.recent_levels() };
        if !clear {
            levels.retain(|l| l != &self.level);
            levels.insert(0, self.level.clone());
            levels.truncate(12);
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(tmp.as_file_mut(), &levels)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.root.join(RECENT))?;
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn levels_are_independent_and_never_overwrite_an_existing_level() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut main = Project::create(dir.path(), "Film")?;
    main.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    main.save()?;
    let shot = Level::named("Shot 02")?;
    main.write_new_level(&shot, false)?;
    let mut other = main.open_level(&shot, false)?;
    assert_eq!(other.actors.len(), 1);
    other.place_scene_actor(SceneActorKind::PointLight, Vec3::ONE)?;
    other.save_recovery()?;
    assert!(main.level_has_recovery(&shot));
    assert!(!main.level_has_recovery(&Level::Main));
    assert_eq!(main.open_level(&shot, true)?.actors.len(), 2);
    other.save()?;
    other.clear_recovery()?;
    assert_eq!(Project::open_existing(&main.root)?.actors.len(), 1);
    assert_eq!(main.open_level(&shot, false)?.actors.len(), 2);
    assert!(main.write_new_level(&Level::named("shot 02")?, true).is_err());
    assert!(Level::named("../outside").is_err());
    assert!(Level::named("CON").is_err());
    other.remember_level(false)?;
    assert_eq!(main.recent_levels(), [shot]);
    main.remember_level(true)?;
    assert!(main.recent_levels().is_empty());
    Ok(())
}

impl Project {
    pub(crate) fn zip_saved(&self, output: &Path) -> Result<()> {
        use std::io::{BufWriter, Seek};
        #[derive(Debug)]
        struct Entry { name: String, crc: u32, size: u32, offset: u32 }
        fn u16le(w: &mut impl Write, n: u16) -> std::io::Result<()> { w.write_all(&n.to_le_bytes()) }
        fn u32le(w: &mut impl Write, n: u32) -> std::io::Result<()> { w.write_all(&n.to_le_bytes()) }
        fn content_files(root: &Path, path: &Path, out: &mut Vec<PathBuf>, depth: u32) -> Result<()> {
            ensure!(depth < 20 && out.len() < 4096, "Project Content is too large to archive");
            ensure!(path.canonicalize()?.starts_with(root), "Content path leaves the project");
            for e in fs::read_dir(path)? {
                let e = e?;
                let name = e.file_name();
                if name.to_string_lossy().starts_with('.') { continue; }
                let kind = e.file_type()?;
                if kind.is_symlink() { continue; }
                if kind.is_dir() && e.path() != root.join("Content").join("__ExternalActors__") {
                    content_files(root, &e.path(), out, depth + 1)?;
                }
                else if kind.is_file() { out.push(e.path()); }
                ensure!(out.len() < 4096, "Too many files to archive");
            }
            Ok(())
        }
        ensure!(!output.exists(), "Archive already exists");
        let mut files = Vec::new();
        let mut manifests = std::collections::BTreeMap::new();
        let mut manifest_bytes = 0usize;
        for level in self.levels()? {
            let path = self.root.join(level.manifest(false));
            ensure!(path.symlink_metadata()?.is_file(), "Archive input must be a regular level");
            let mut bytes = Vec::new();
            fs::File::open(&path)?.take(Self::MAX_MANIFEST + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= Self::MAX_MANIFEST, "Archive level exceeds the manifest size limit");
            manifest_bytes += bytes.len();
            ensure!(manifest_bytes <= 128 * 1024 * 1024, "Combined level data exceeds the archive manifest limit");
            let manifest: Manifest = serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
            if manifest.external_actors && manifest.actors.is_empty() {
                let snapshot = manifest.external_actor_snapshot.as_ref();
                load_external_actors(&self.root, &level, snapshot)?;
                for actor in fs::read_dir(actor_snapshot_dir(&self.root, &level, snapshot)?)? {
                    let actor = actor?;
                    if actor.file_type()?.is_file() && actor.file_name().to_string_lossy().ends_with(".actor.json") {
                        files.push(actor.path());
                        ensure!(files.len() < 4096, "Too many files to archive");
                    }
                }
            }
            // Pin exactly the manifest whose external generation we selected.
            files.push(path.clone());
            manifests.insert(path, bytes);
        }
        for n in ["editor-preferences.json", "project-settings.re5.json"] {
            let p = self.root.join(n);
            if p.symlink_metadata().is_ok_and(|m| m.is_file()) { files.push(p); }
        }
        content_files(&self.root, &self.root.join("Content"), &mut files, 0)?;
        let definitions = self.root.join("MeshTerrainDefinitions");
        if definitions.symlink_metadata().is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
            content_files(&self.root, &definitions, &mut files, 0)?;
        }
        files.sort();
        files.dedup();
        let dest = output.parent().context("Archive output directory")?;
        let mut temp = tempfile::NamedTempFile::new_in(dest)?;
        {
            let mut w = BufWriter::new(temp.as_file_mut());
            let mut entries = Vec::new();
            for p in files {
                let leaf = p.strip_prefix(&self.root)?;
                let name = leaf.iter().map(|x| x.to_str().context("Archive names must be UTF-8"))
                    .collect::<Result<Vec<_>>>()?.join("/");
                ensure!(name.len() <= 1024 && !name.contains('\\') && !name.contains(':'), "Unsafe archive path");
                let bytes = if let Some(saved) = manifests.remove(&p) {
                    saved
                } else {
                    let meta = p.symlink_metadata()?;
                    ensure!(meta.is_file() && meta.len() <= 128 * 1024 * 1024, "Archive input is not a regular file or exceeds 128 MiB");
                    let mut bytes = Vec::new();
                    fs::File::open(&p)?.take(128 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
                    ensure!(bytes.len() as u64 == meta.len(), "Project file changed while creating the archive");
                    bytes
                };
                let size = u32::try_from(bytes.len())?;
                let offset = u32::try_from(w.stream_position()?)?;
                ensure!(u64::from(offset) + u64::from(size) < (2u64 << 30), "Archive exceeds 2 GiB");
                let crc = crc32fast::hash(&bytes);
                u32le(&mut w, 0x04034b50)?;
                for n in [20, 0x0800, 0, 0, 33] { u16le(&mut w, n)?; }
                for n in [crc, size, size] { u32le(&mut w, n)?; }
                for n in [name.len() as u16, 0] { u16le(&mut w, n)?; }
                w.write_all(name.as_bytes())?;
                w.write_all(&bytes)?;
                entries.push(Entry { name, crc, size, offset });
            }
            let start = u32::try_from(w.stream_position()?)?;
            for e in &entries {
                u32le(&mut w, 0x02014b50)?;
                for n in [20, 20, 0x0800, 0, 0, 33] { u16le(&mut w, n)?; }
                for n in [e.crc, e.size, e.size] { u32le(&mut w, n)?; }
                for n in [e.name.len() as u16, 0, 0, 0, 0] { u16le(&mut w, n)?; }
                for n in [0, e.offset] { u32le(&mut w, n)?; }
                w.write_all(e.name.as_bytes())?;
            }
            let size = u32::try_from(w.stream_position()?)? - start;
            let count = u16::try_from(entries.len())?;
            u32le(&mut w, 0x06054b50)?;
            for n in [0, 0, count, count] { u16le(&mut w, n)?; }
            for n in [size, start] { u32le(&mut w, n)?; }
            u16le(&mut w, 0)?;
            w.flush()?;
        }
        temp.as_file().sync_all()?;
        temp.persist_noclobber(output)?;
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn project_zip_has_numbered_levels_and_excludes_recovery_or_exports() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let main = Project::create(dir.path(), "Film")?;
    let named = Level::named("New Shot")?;
    main.write_new_level(&named, true)?;
    main.save_recovery()?;
    main.open_level(&named, false)?.save_recovery()?;
    fs::write(main.root.join("private.txt"), b"excluded")?;
    fs::write(main.root.join("Content").join("mesh.obj"), b"# sample")?;
    let zip = main.root.join("archive.zip");
    main.zip_saved(&zip)?;
    let data = fs::read(&zip)?;
    assert!(data.starts_with(b"PK\x03\x04"));
    assert_eq!(&data[data.len()-22..data.len()-18], b"PK\x05\x06");
    for name in ["scene.re5.json", "Levels/New Shot.level.re5.json", "Content/mesh.obj"] {
        assert!(data.windows(name.len()).any(|w| w == name.as_bytes()));
    }
    for name in ["autosave", "private.txt", "archive.zip"] {
        assert!(!data.windows(name.len()).any(|w| w == name.as_bytes()));
    }
    assert!(main.zip_saved(&zip).is_err());
    assert_eq!(data, fs::read(&zip)?);
    Ok(())
}


#[test]
fn recover_copy_keeps_main_named_level_and_source_autosave_intact() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Film")?;
    let named = Level::named("Act One")?;
    project.write_new_level(&named, true)?;
    for level in [Level::Main, named] {
        let mut edited = project.open_level(&level, false)?;
        edited.place_scene_actor(SceneActorKind::Empty, Vec3::Z)?;
        edited.actors[0].name = "From Crash".into();
        edited.save_recovery()?;
        let original = project.root.join(level.manifest(false));
        let autosave = project.root.join(level.manifest(true));
        let manual_bytes = fs::read(&original)?;
        let autosave_bytes = fs::read(&autosave)?;
        let mut copy = Project::recover_as_new_level(&project.root, &level)?;
        assert_ne!(copy.level, level);
        assert_eq!(copy.actors[0].name, "From Crash");
        copy.actors[0].name = "After Recovery".into();
        copy.save()?;
        assert_eq!(project.open_level(&copy.level, false)?.actors[0].name, "After Recovery");
        let second = Project::recover_as_new_level(&project.root, &level)?;
        assert_ne!(second.level, copy.level);
        assert_eq!(second.actors[0].name, "From Crash");
        assert_eq!(fs::read(original)?, manual_bytes);
        assert_eq!(fs::read(autosave)?, autosave_bytes);
    }
    Ok(())
}


#[test]
fn invalid_autosave_cannot_replace_or_create_a_level() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Unreadable")?;
    let original = project.root.join(Project::MANIFEST);
    let source = project.root.join(Project::RECOVERY);
    let expected = fs::read(&original)?;
    fs::write(&source, b"{ unreadable recovery")?;
    assert!(Project::recover_as_new_level(&project.root, &Level::Main).is_err());
    assert_eq!(fs::read(original)?, expected);
    assert_eq!(fs::read(source)?, b"{ unreadable recovery");
    assert_eq!(project.levels()?, [Level::Main]);
    Ok(())
}


#[test]
fn project_zip_omits_superseded_actor_generations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Actor Archive")?;
    project.world.ofpa_enabled = true;
    project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
    project.actors[0].name = "Removed historical actor name".into();
    project.save()?;
    project.actors[0].name = "Current actor name".into();
    project.save()?;
    let archive = project.root.join("current.zip");
    project.zip_saved(&archive)?;
    let bytes = fs::read(&archive)?;
    assert!(bytes.windows(b"Current actor name".len()).any(|b| b == b"Current actor name"));
    assert!(!bytes.windows(b"Removed historical actor name".len()).any(|b| b == b"Removed historical actor name"));
    Ok(())
}
