//! Supervise the encoder independently of the render worker. In particular, an
//! OS pipe write is blocking: a frame-boundary cancellation check alone cannot
//! stop an encoder that has stopped reading stdin.
use super::{check_cancel, ExportPhase, Progress};
use anyhow::{anyhow, bail, Context, Result};
use std::{
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::{atomic::Ordering::Relaxed, mpsc},
    thread,
    time::Duration,
};

struct Encoder(Child);

impl Encoder {
    fn supervise(
        mut self,
        progress: &Progress,
        abort: mpsc::Receiver<()>,
    ) -> io::Result<ExitStatus> {
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(status);
            }
            // Wake on a render error, producer unwind, or a UI cancellation.
            // Keep polling through the final flush after stdin closes.
            if progress.cancel.load(Relaxed)
                || !matches!(
                    abort.recv_timeout(Duration::from_millis(25)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                )
            {
                // The encoder may have exited between try_wait and kill.
                let _ = self.0.kill();
                return self.0.wait();
            }
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // Includes supervisor thread creation failure and early I/O errors.
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn encode_mp4(
    command: &mut Command,
    path: &Path,
    progress: &Progress,
    render: impl FnOnce(ChildStdin) -> Result<()>,
) -> Result<PathBuf> {
    check_cancel(progress)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temporary = tempfile::Builder::new()
        .prefix(".re5-export-")
        .suffix(".mp4")
        .tempfile_in(parent)?
        .into_temp_path();
    let mut log = tempfile::tempfile()?;
    let mut encoder = Encoder(
        command
            .arg(&temporary)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log.try_clone()?))
            .spawn()
            .context("Could not start FFmpeg. Install a build with libx264 and add it to PATH, or set RE5_FFMPEG to the executable")?,
    );
    let input = encoder.0.stdin.take().context("FFmpeg input unavailable")?;
    let (rendering, status) = thread::scope(|scope| -> Result<_> {
        let (abort, aborted) = mpsc::channel();
        let monitor = thread::Builder::new()
            .name("movie-encoder".into())
            .spawn_scoped(scope, move || encoder.supervise(progress, aborted))
            .context("Start FFmpeg supervisor")?;
        // The render closure owns stdin, so returning sends EOF before the join.
        let rendering = render(input);
        progress.set_phase(ExportPhase::Finalizing);
        if rendering.is_err() {
            let _ = abort.send(());
        }
        let status = monitor
            .join()
            .map_err(|_| anyhow!("FFmpeg supervisor stopped"))?
            .context("Wait for FFmpeg")?;
        drop(abort);
        Ok((rendering, status))
    })?;

    // A canceled pipe write reports BrokenPipe. Prefer the user-facing reason
    // and never publish a partial file even if FFmpeg exited successfully.
    check_cancel(progress)?;
    if !status.success() || rendering.is_err() {
        let _ = log.seek(SeekFrom::Start(0));
        let mut details = Vec::new();
        let _ = log.take(8192).read_to_end(&mut details);
        let details = String::from_utf8_lossy(&details);
        if !details.trim().is_empty() {
            bail!("FFmpeg could not encode the MP4: {}", details.trim());
        }
        rendering?;
        bail!("FFmpeg encoding failed ({status})");
    }
    progress.set_phase(ExportPhase::Publishing);
    check_cancel(progress)?;
    temporary
        .persist_noclobber(path)
        .with_context(|| format!("Save {}", path.display()))?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write, time::Instant};

    // Spawn the test binary itself rather than relying on a shell, changing
    // process-wide RE5_FFMPEG, or requiring FFmpeg on unit-test machines.
    fn fixture(mode: &str) -> Result<Command> {
        let mut cmd = Command::new(std::env::current_exe()?);
        let (_, module) = module_path!().split_once("::").unwrap();
        cmd.args(["--ignored", "--exact"])
            .arg(format!("{module}::encoder_child"))
            .env("RUST3D_TEST_ENCODER", mode);
        Ok(cmd)
    }

    #[test]
    #[ignore = "child process for the encoder cancellation test"]
    fn encoder_child() -> Result<()> {
        let Some(mode) = std::env::var_os("RUST3D_TEST_ENCODER") else {
            return Ok(());
        };
        let output = PathBuf::from(std::env::args_os().next_back().unwrap());
        assert!(output
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".re5-export-"));
        if mode == "stall" {
            fs::write(output, b"partial")?;
            // Never read stdin, but self-terminate on a regression.
            thread::sleep(Duration::from_secs(12));
        } else {
            let mut data = Vec::new();
            io::stdin().read_to_end(&mut data)?;
            fs::write(output, data)?;
        }
        Ok(())
    }

    #[test]
    fn blocked_encoder_cancels_cleans_up_and_allows_retry() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let output = dir.path().join("take.mp4");
        let progress = Progress::default();
        let mut canceled_at = None;
        let err = encode_mp4(&mut fixture("stall")?, &output, &progress, |mut input| {
            // Wait until the nonreader actually opened the temporary output.
            let deadline = Instant::now() + Duration::from_secs(8);
            let partial = fs::read_dir(dir.path())?.next().unwrap()?.path();
            while fs::metadata(&partial)?.len() == 0 {
                assert!(Instant::now() < deadline, "encoder fixture did not start");
                thread::sleep(Duration::from_millis(10));
            }
            let frame = vec![0u8; 1920 * 1080 * 4];
            thread::scope(|scope| {
                let request = scope.spawn(|| {
                    thread::sleep(Duration::from_millis(120));
                    progress.cancel.store(true, Relaxed);
                    Instant::now()
                });
                let result = input.write_all(&frame);
                assert!(progress.cancel.load(Relaxed), "pipe was not blocked");
                canceled_at = Some(request.join().unwrap());
                result
            })?;
            Ok(())
        })
        .unwrap_err();
        let latency = canceled_at.unwrap().elapsed();
        eprintln!("Cancel to encoder shutdown and cleanup: {latency:?}");
        assert!(
            latency < Duration::from_secs(3),
            "stalled until child exited"
        );
        assert!(err.to_string().contains("Export canceled"), "{err:#}");
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);

        // Retry the very same path, then simulate a late destination conflict.
        let encode = |bytes: &[u8]| {
            encode_mp4(
                &mut fixture("echo")?,
                &output,
                &Progress::default(),
                |mut input| {
                    input.write_all(bytes)?;
                    Ok(())
                },
            )
        };
        assert_eq!(encode(b"finished")?, output);
        assert!(encode(b"do not replace").is_err());
        assert_eq!(fs::read(&output)?, b"finished");
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
