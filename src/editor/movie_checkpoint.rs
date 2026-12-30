//! Opt-in headless frame recovery. The destination is never adopted unless it
//! contains a matching checkpoint created by this feature.
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{fs::{self, File}, io::{self, Read, Write}, path::{Component, Path, PathBuf}};

const DIR: &str = ".rust3d-resume";
const VERSION: u32 = 1;

pub(super) fn exists(dest: &Path) -> bool {
    dest.join(DIR).join("job.json").is_file()
}

fn file_key(file: &Path) -> Result<String> {
    ensure!(file.symlink_metadata()?.is_file(), "Not a regular file: {}", file.display());
    hash_reader(File::open(file)?)
}

fn hash_reader(mut file: impl Read) -> Result<String> {
    let mut state = Sha256::new();
    let mut buf = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        state.update(&buf[..n]);
    }
    Ok(format!("{:x}", state.finalize()))
}

pub(super) fn key(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}

pub(super) fn executable_key() -> Result<String> {
    file_key(&std::env::current_exe()?.canonicalize()?)
}

pub(super) fn project_key(root: &Path) -> Result<String> {
    let mut files = Vec::new();
    // All saved render inputs: the main level, owned assets and external actors,
    // settings, baked light caches, terrain definitions, and the referenced LUT.
    for name in [
        crate::project::Project::MANIFEST,
        "project-settings.re5.json",
        "editor-preferences.json",
        crate::light_bake::CACHE_NAME,
        "room-lighting.re5cache",
        "Content",
        "MeshTerrainDefinitions",
    ] {
        collect(root, &root.join(name), 0, &mut files)?;
    }
    // Match the paths read during headless editor construction. No queue or
    // output state enters the fingerprint.
    let settings = root.join("project-settings.re5.json");
    if settings.is_file() {
        let value: serde_json::Value = serde_json::from_reader(File::open(settings)?.take(4 * 1024 * 1024))
            .context("Read project settings for frame recovery")?;
        if let Some(lut) = value.get("color_lut").and_then(|v| v.as_str()) {
            let path = Path::new(lut);
            ensure!(path.components().all(|p| matches!(p, Component::Normal(_) | Component::CurDir)),
                "Resumable rendering requires a project-relative LUT");
            let path = root.join(path);
            if path.exists() {
                ensure!(path.canonicalize()?.starts_with(root), "LUT escapes the saved project");
            }
            collect(root, &path, 0, &mut files)?;
        }
    }
    files.sort();
    files.dedup();
    let mut inputs = Vec::with_capacity(files.len());
    for file in files {
        let name = file.strip_prefix(root)?.to_str().context("Non-Unicode render input path")?;
        inputs.push((name.to_owned(), file_key(&file).with_context(|| format!("Check render input {name}"))?));
    }
    Ok(key(serde_json::to_vec(&inputs)?))
}

fn collect(root: &Path, path: &Path, depth: u8, out: &mut Vec<PathBuf>) -> Result<()> {
    ensure!(depth < 24 && out.len() < 8192, "Saved inputs exceed frame recovery limits");
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound && depth == 0 => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("Inspect input {}", path.display())),
    };
    ensure!(path.canonicalize()?.starts_with(root) && !meta.file_type().is_symlink(),
        "Frame recovery does not follow linked inputs: {}", path.display());
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            collect(root, &entry?.path(), depth + 1, out)?;
        }
    } else if meta.is_file() {
        out.push(path.to_owned());
    } else {
        bail!("Unsupported render input: {}", path.display());
    }
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u32,
    key: String,
    first: u32,
    last: u32,
    ext: String,
}

// A close alone does not always release flock: a concurrent fork or a
// duplicate descriptor can keep the same open-file description alive.
// Explicitly unlock on every exit, including failed metadata validation;
// never construct this guard unless the exclusive lock was acquired.
struct CheckpointLock(File);

impl CheckpointLock {
    fn acquire(marker: &Path) -> Result<Self> {
        let file = File::options().read(true).write(true).open(marker)?;
        file.try_lock().context("Another process is using the frame checkpoint")?;
        Ok(Self(file))
    }
}

impl Drop for CheckpointLock {
    fn drop(&mut self) {
        // Closing the file remains the fallback if an OS-level unlock fails.
        let _ = self.0.unlock();
    }
}

pub(super) struct Checkpoint {
    dest: PathBuf,
    records: PathBuf,
    header: Header,
    next: u32,
    // Held for the entire render. Concurrent workers cannot resume this folder.
    _guard: CheckpointLock,
}

impl Checkpoint {
    pub(super) fn open(dest: &Path, key: &str, first: u32, last: u32, ext: &str) -> Result<Self> {
        let header = Header { version: VERSION, key: key.into(), first, last, ext: ext.into() };
        let records = dest.join(DIR);
        let marker = records.join("job.json");
        match fs::create_dir(dest) {
            Ok(()) => {
                fs::create_dir(&records)?;
                let mut temp = tempfile::NamedTempFile::new_in(&records)?;
                serde_json::to_writer(&mut temp, &header)?;
                temp.as_file().sync_all()?;
                temp.persist_noclobber(&marker).context("Publish frame checkpoint")?;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {},
            Err(e) => return Err(e).with_context(|| format!("Create resumable destination {}", dest.display())),
        }
        ensure!(dest.symlink_metadata()?.is_dir() && records.symlink_metadata().is_ok_and(|m| m.is_dir())
            && marker.symlink_metadata().is_ok_and(|m| m.is_file()),
            "Destination {} already exists without a Rust3D checkpoint; choose a new folder", dest.display());
        let dest_real = dest.canonicalize()?;
        ensure!(records.canonicalize()? == dest_real.join(DIR)
            && marker.canonicalize()? == dest_real.join(DIR).join("job.json"),
            "Cannot resume through redirected checkpoint metadata");
        let mut guard = CheckpointLock::acquire(&marker)?;
        let found: Header = serde_json::from_reader((&mut guard.0).take(4096))
            .context("Read supported frame checkpoint")?;
        ensure!(found == header,
            "Cannot resume {}: saved scene, render settings, or renderer changed. Choose a new output folder.",
            dest.display());
        let mut checkpoint = Self { dest: dest.to_owned(), records, header, next: first, _guard: guard };
        let mut frame_count = 0_u32;
        for entry in fs::read_dir(dest)? {
            let entry = entry?;
            if entry.file_name() == DIR { continue; }
            let name = entry.file_name();
            let n = name.to_str().and_then(|n| n.strip_prefix("frame_"))
                .and_then(|n| n.strip_suffix(&format!(".{ext}"))).and_then(|n| n.parse::<u32>().ok());
            ensure!(n.is_some_and(|n| (first..=last).contains(&n) && entry.path() == checkpoint.frame(n)),
                "Unexpected output {}; choose a new folder", entry.path().display());
            frame_count += 1;
        }
        while checkpoint.next < first + frame_count {
            let n = checkpoint.next;
            let expected = read_receipt(&checkpoint.receipt(n))?;
            ensure!(file_key(&checkpoint.frame(n)).is_ok_and(|s| s == expected),
                "Frame {n} is missing, incomplete, or changed; choose a new output folder");
            checkpoint.next += 1;
        }
        Ok(checkpoint)
    }

    pub(super) fn next(&self) -> u32 { self.next }

    pub(super) fn stage_dir(&self) -> &Path { &self.records }

    fn frame(&self, frame: u32) -> PathBuf { self.dest.join(format!("frame_{frame:04}.{}", self.header.ext)) }
    fn receipt(&self, frame: u32) -> PathBuf { self.records.join(format!("{frame:04}.sha256")) }

    pub(super) fn store(&mut self, frame: u32, data: tempfile::TempPath) -> Result<()> {
        ensure!(frame == self.next && frame <= self.header.last, "Out-of-order checkpoint frame {frame}");
        File::options().write(true).open(&data)?.sync_all()?;
        let digest = file_key(&data)?;
        // First write the receipt, then publish the complete frame; an interruption
        // between these operations has no frame and can safely rerender this index.
        let mut receipt = tempfile::NamedTempFile::new_in(&self.records)?;
        receipt.write_all(digest.as_bytes())?;
        receipt.as_file().sync_all()?;
        receipt.persist(self.receipt(frame)).context("Save frame receipt")?;
        data.persist_noclobber(self.frame(frame)).context("Publish checkpoint frame without overwrite")?;
        self.next += 1;
        Ok(())
    }
}

fn read_receipt(path: &Path) -> Result<String> {
    ensure!(path.symlink_metadata()?.is_file(), "Invalid checkpoint receipt {}", path.display());
    let mut value = String::new();
    File::open(path)?.take(65).read_to_string(&mut value)?;
    ensure!(value.len() == 64, "Invalid checkpoint receipt {}", path.display());
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(job: &Checkpoint, bytes: &[u8]) -> Result<tempfile::TempPath> {
        let mut tmp = tempfile::NamedTempFile::new_in(job.stage_dir())?;
        tmp.write_all(bytes)?;
        Ok(tmp.into_temp_path())
    }

    #[test]
    fn checkpoint_recovers_prefix_and_rejects_conflicts_and_tampering() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let output = dir.path().join("take");
        let mut job = Checkpoint::open(&output, "original-input", 12, 15, "png")?;
        let first = stage(&job, b"complete first image")?;
        job.store(12, first)?;
        let err = Checkpoint::open(&output, "original-input", 12, 15, "png").err().unwrap();
        assert!(err.to_string().contains("Another process"));
        // This receipt was published just before a crash that prevented its frame
        // from appearing. The receipt alone must not advance the resume index.
        fs::write(job.receipt(13), b"uncommitted receipt")?;
        drop(job);
        for (key, first, last, ext) in [
            ("new-input", 12, 15, "png"), ("original-input", 11, 15, "png"),
            ("original-input", 12, 16, "png"), ("original-input", 12, 15, "exr"),
        ] {
            let err = Checkpoint::open(&output, key, first, last, ext).err().unwrap();
            assert!(err.to_string().contains("Cannot resume"));
        }
        let mut resumed = Checkpoint::open(&output, "original-input", 12, 15, "png")?;
        assert_eq!(resumed.next(), 13);
        let second = stage(&resumed, b"complete second image")?;
        resumed.store(13, second)?;
        assert_eq!(fs::read(resumed.frame(12))?, b"complete first image");
        let first = resumed.frame(12);
        fs::write(&first, b"defaced first image!")?;
        drop(resumed);
        assert!(Checkpoint::open(&output, "original-input", 12, 15, "png").err().unwrap()
            .to_string().contains("changed"));
        assert_eq!(fs::read(&first)?, b"defaced first image!");
        fs::remove_file(&first)?;
        assert!(Checkpoint::open(&output, "original-input", 12, 15, "png").is_err());
        Ok(())
    }

    #[test]
    fn checkpoint_unlocks_even_with_a_duplicated_file_descriptor() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let output = dir.path().join("take");
        let mut job = Checkpoint::open(&output, "original-input", 0, 3, "png")?;
        let first = stage(&job, b"completed frame")?;
        job.store(0, first)?;
        // On Unix, dup/fork retains the same open-file description. This
        // deterministic witness reproduces the close-only lock lifetime bug
        // without relying on a concurrent process or a timing coincidence.
        let inherited = job._guard.0.try_clone()?;
        let err = Checkpoint::open(&output, "original-input", 0, 3, "png").err().unwrap();
        assert!(err.to_string().contains("Another process"));
        drop(job);
        // The extra handle is still open, but the logical owner exited.
        let resumed = Checkpoint::open(&output, "original-input", 0, 3, "png")?;
        assert_eq!(resumed.next(), 1);
        assert_eq!(fs::read(resumed.frame(0))?, b"completed frame");
        // Dropping an old descriptor must not release the new owner's lock.
        drop(inherited);
        let err = Checkpoint::open(&output, "original-input", 0, 3, "png").err().unwrap();
        assert!(err.to_string().contains("Another process"));
        drop(resumed);
        assert_eq!(Checkpoint::open(&output, "original-input", 0, 3, "png")?.next(), 1);
        Ok(())
    }

    #[test]
    fn fingerprints_include_saved_assets_settings_lut_and_caches_but_not_queue_output() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::create_dir(root.join("Content"))?;
        fs::create_dir(root.join("MeshTerrainDefinitions"))?;
        fs::write(root.join("project-settings.re5.json"), r#"{"color_lut":"Look.cube"}"#)?;
        let baseline = project_key(&root)?;
        let out = root.join("frames");
        fs::create_dir(&out)?;
        fs::write(out.join("frame_0000.png"), b"output")?;
        fs::write(root.join("render-queue.mrq.json"), b"queue status")?;
        assert_eq!(project_key(&root)?, baseline);

        let mut previous = baseline;
        for name in [
            "scene.re5.json", "Content/Actor.vrm", "MeshTerrainDefinitions/Recipe.json",
            "editor-preferences.json", "Look.cube", "room-lighting.re5cache",
            crate::light_bake::CACHE_NAME,
        ] {
            fs::write(root.join(name), b"test data")?;
            let digest = project_key(&root)?;
            assert_ne!(digest, previous, "fingerprint missed {name}");
            previous = digest;
        }
        fs::write(root.join("Content/Actor.vrm"), b"diff data")?;
        assert_ne!(project_key(&root)?, previous);
        Ok(())
    }
}
