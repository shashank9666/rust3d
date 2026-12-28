//! Storage checks shared by interactive and command-line renders.
use anyhow::{ensure, Context, Result};
use std::{io::{self, Write}, path::Path};

pub(super) fn parent(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

pub(super) fn validate(path: &Path) -> Result<()> {
    let parent = parent(path);
    ensure!(parent.is_dir(), "Output folder does not exist: {}", parent.display());
    // exists() follows symlinks, and wrongly reports a dangling link as free.
    match path.symlink_metadata() {
        Ok(_) => anyhow::bail!("The output already exists: {}", path.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("Inspect output {}", path.display())),
    }
}

pub(super) fn check(path: &Path, minimum: u64) -> Result<()> {
    check_with(path, minimum, available)
}

fn check_with(path: &Path, minimum: u64, available: impl FnOnce(&Path) -> io::Result<Option<u64>>) -> Result<()> {
    validate(path)?;
    check_folder_with(parent(path), minimum, available)
}

pub(super) fn check_folder(parent: &Path, minimum: u64) -> Result<()> {
    check_folder_with(parent, minimum, available)
}

fn check_folder_with(parent: &Path, minimum: u64, available: impl FnOnce(&Path) -> io::Result<Option<u64>>) -> Result<()> {
    // Check actual creation, data write and cleanup, not just permission bits.
    // The final filename is never touched, and the publisher still uses no-clobber.
    let mut probe = tempfile::Builder::new().prefix(".rust3d-render-check-").tempfile_in(parent)
        .with_context(|| format!("Cannot create a render file in {}", parent.display()))?;
    probe.write_all(&[0; 4096]).and_then(|()| probe.as_file().sync_all())
        .with_context(|| format!("Cannot write render data in {}", parent.display()))?;
    probe.close().with_context(|| format!("Cannot remove the render check file in {}", parent.display()))?;
    if let Some(bytes) = available(parent)
        .with_context(|| format!("Cannot check free space in {}", parent.display()))? {
        ensure!(bytes >= minimum,
            "Not enough space in {}: need at least {minimum} bytes, {bytes} available",
            parent.display());
    }
    Ok(())
}

#[cfg(unix)]
fn available(path: &Path) -> io::Result<Option<u64>> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL-terminated, and stats points to writable storage for statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful statvfs initialized the struct.
    let stats = unsafe { stats.assume_init() };
    let bytes = u128::from(stats.f_bavail) * u128::from(stats.f_frsize);
    Ok(Some(bytes.min(u128::from(u64::MAX)) as u64))
}

#[cfg(windows)]
fn available(path: &Path) -> io::Result<Option<u64>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    // Canonicalization handles drive roots, long paths, UNC and mount points.
    let path: Vec<u16> = path.canonicalize()?.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // SAFETY: path is NUL-terminated; the only requested result points to a live u64.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut bytes, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(bytes))
}

#[cfg(not(any(unix, windows)))]
fn available(_: &Path) -> io::Result<Option<u64>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_disk_is_reported_and_leaves_no_output_or_probe() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("frames");
        let error = check_with(&target, 100_000, |_| Ok(Some(99_999))).unwrap_err();
        assert!(error.to_string().contains("99999 available"));
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        check_with(&target, 100_000, |_| Ok(Some(100_000)))?;
        check(&target, 1)?;
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn dangling_output_link_and_unwritable_parent_are_rejected() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("not-created");
        let target = dir.path().join("shot.mp4");
        std::os::unix::fs::symlink(&missing, &target)?;
        assert!(validate(&target).unwrap_err().to_string().contains("already exists"));
        assert!(!missing.exists());
        #[cfg(target_os = "linux")]
        assert!(check(Path::new("/proc/rust3d-render-not-created"), 1)
            .unwrap_err().to_string().contains("Cannot create a render file"));
        Ok(())
    }
}
