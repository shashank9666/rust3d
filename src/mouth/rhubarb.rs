//! Optional offline speech recognition. Runs only the explicitly configured Rhubarb CLI.
use super::{Keys, Shape};
use crate::{audio::Dialogue, sequence::RATES};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_CLIP_SECONDS: f64 = 120.;
const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_JSON: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Recognizer {
    #[default]
    English,
    Phonetic,
}
impl Recognizer {
    fn argument(self) -> &'static str {
        match self { Self::English => "pocketSphinx", Self::Phonetic => "phonetic" }
    }
}

pub(crate) fn timeline_span(clip: &Dialogue, fps: u32, last: u32) -> Result<std::ops::RangeInclusive<u32>> {
    clip.validate()?;
    ensure!(RATES.contains(&fps), "Invalid lip-sync frame rate");
    let seconds = f64::from(clip.samples) / f64::from(clip.rate);
    ensure!(seconds <= MAX_CLIP_SECONDS, "Automatic lip sync is limited to {MAX_CLIP_SECONDS:.0} seconds per WAV");
    let end = clip.end_frame(fps);
    ensure!(end <= last, "Extend the sequence through frame {end} for the closing Rest key");
    Ok(clip.start..=end)
}

pub(crate) fn program_path(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Choose an absolute path to an official Rhubarb executable");
    let file = path.file_name().and_then(|v| v.to_str()).unwrap_or_default();
    let expected = if cfg!(windows) { "rhubarb.exe" } else { "rhubarb" };
    ensure!(file.eq_ignore_ascii_case(expected), "Choose the official {expected} executable");
    let resolved = fs::canonicalize(path).context("Rhubarb could not be found")?;
    ensure!(resolved.is_file(), "Rhubarb executable is not a file");
    Ok(resolved)
}

#[derive(Deserialize)]
struct Timings {
    metadata: Metadata,
    #[serde(rename = "mouthCues")]
    mouth_cues: Vec<Cue>,
}
#[derive(Deserialize)]
struct Metadata { duration: f64 }
#[derive(Deserialize)]
struct Cue { start: f64, end: f64, value: RhubarbShape }
#[derive(Clone, Copy, Deserialize)]
enum RhubarbShape { A, B, C, D, E, F, G, H, X }

impl RhubarbShape {
    fn vrm(self) -> Shape {
        match self {
            // A/X are closed/rest. G (F/V) has no equivalent VRM vowel;
            // use a closing gesture rather than an unrelated open vowel.
            Self::A | Self::G | Self::X => Shape::Rest,
            Self::B => Shape::I,
            Self::C | Self::H => Shape::E,
            Self::D => Shape::A,
            Self::E => Shape::O,
            Self::F => Shape::U,
        }
    }
}

fn decode(bytes: &[u8], clip: &Dialogue, fps: u32, last: u32) -> Result<Keys> {
    let span = timeline_span(clip, fps, last)?;
    let timings: Timings = serde_json::from_slice(bytes).context("Invalid Rhubarb JSON")?;
    let duration = f64::from(clip.samples) / f64::from(clip.rate);
    let declared = timings.metadata.duration;
    ensure!(declared.is_finite() && (duration - declared).abs() <= 0.011,
        "Rhubarb analysis duration does not match the imported WAV");
    ensure!((1..=8192).contains(&timings.mouth_cues.len()), "Missing or excessive Rhubarb timing cues");

    let mut previous_end = 0.;
    for cue in &timings.mouth_cues {
        ensure!(cue.start.is_finite() && cue.end.is_finite() && cue.start >= previous_end - 1e-7
            && cue.end > cue.start && cue.end <= duration + 0.011,
            "Rhubarb produced out-of-range or overlapping timing cues");
        previous_end = cue.end;
    }

    let mut keys = Keys::new();
    let mut cues = timings.mouth_cues.iter().peekable();
    let mut shape = Shape::Rest;
    let start = *span.start();
    let end = *span.end();
    for frame in span {
        let time = (f64::from(frame - start) + 0.5) / f64::from(fps);
        if frame != end {
            while cues.peek().is_some_and(|cue| cue.end <= time) { cues.next(); }
        }
        let next = if frame == end || time >= duration { Shape::Rest } else {
            cues.peek().filter(|cue| time >= cue.start && time < cue.end)
                .map_or(Shape::Rest, |cue| cue.value.vrm())
        };
        if next != shape {
            if frame > start { keys.insert(frame - 1, shape); }
            keys.insert(frame, next);
            shape = next;
        }
    }
    ensure!(keys.values().any(|shape| *shape != Shape::Rest),
        "No supported speech poses detected in the WAV");
    keys.entry(start).or_insert(Shape::Rest);
    keys.insert(end, Shape::Rest);
    Ok(keys)
}

pub(crate) fn analyze(
    program: &Path, root: &Path, clip: &Dialogue, fps: u32, last: u32,
    recognizer: Recognizer, cancelled: &AtomicBool,
) -> Result<Keys> {
    timeline_span(clip, fps, last)?;
    let program = program_path(program)?;
    let scratch = tempfile::tempdir().context("Cannot create local lip-sync scratch folder")?;
    let input = scratch.path().join("speech.wav");
    let json = scratch.path().join("cues.json");
    let logs = scratch.path().join("rhubarb.log");
    fs::write(&input, clip.read_source(root)?)?;
    ensure!(!cancelled.load(Ordering::Relaxed), "Lip sync cancelled");
    let mut command = Command::new(&program);
    command
        .current_dir(program.parent().context("Invalid Rhubarb installation")?)
        .args(["--quiet", "--threads", "2", "--recognizer", recognizer.argument(), "--exportFormat", "json", "--output"])
        .arg(&json).arg(&input)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(File::create(&logs)?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().context("Cannot run the official Rhubarb executable")?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if cancelled.load(Ordering::Relaxed) || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Lip sync cancelled or timed out");
        }
        if let Some(status) = child.try_wait().inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })? {
            if !status.success() {
                let mut details = String::new();
                let _ = File::open(&logs).and_then(|file| file.take(8192).read_to_string(&mut details));
                let details: String = details.lines().find(|line| !line.trim().is_empty())
                    .unwrap_or_default().chars().take(200).collect();
                anyhow::bail!("Rhubarb failed ({status}). {details}");
            }
            break;
        }
        if [&json, &logs].iter().any(|p| fs::metadata(p).is_ok_and(|m| m.len() > MAX_JSON)) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Rhubarb output exceeds the analysis limit");
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let mut bytes = Vec::new();
    File::open(&json).context("Rhubarb did not write timing data")?
        .take(MAX_JSON + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_JSON, "Rhubarb cue output exceeds 1 MiB");
    decode(&bytes, clip, fps, last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rhubarb_cues_preserve_silence_and_close_without_generating_phonemes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("existing-test.wav");
        fs::write(&wav, crate::audio::fixture_wave())?;
        let clip = Dialogue::import(dir.path(), &wav, 20)?;
        let bytes = br#"{"metadata":{"duration":0.1},"mouthCues":[
                {"start":0.00,"end":0.02,"value":"A"},
                {"start":0.02,"end":0.055,"value":"D"},
                {"start":0.055,"end":0.075,"value":"F"},
                {"start":0.075,"end":0.10,"value":"X"}
            ]}"#;
        let keys = decode(bytes, &clip, 60, 26)?;
        assert_eq!(keys[&20], Shape::Rest);
        assert_eq!(keys[&21], Shape::A);
        assert_eq!(keys[&23], Shape::U);
        assert_eq!(keys[&26], Shape::Rest);
        assert!(decode(bytes, &clip, 60, 25).is_err());
        let bad = br#"{"metadata":{"duration":0.1},"mouthCues":[
            {"start":0.01,"end":0.05,"value":"D"},
            {"start":0.04,"end":0.10,"value":"C"}]}"#;
        assert!(decode(bad, &clip, 60, 26).is_err());
        let silent = br#"{"metadata":{"duration":0.1},"mouthCues":[{"start":0.0,"end":0.1,"value":"X"}]}"#;
        assert!(decode(silent, &clip, 60, 26).is_err());
        assert!(program_path(Path::new("rhubarb")).is_err());
        Ok(())
    }
}
