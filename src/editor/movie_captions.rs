//! Portable, UTF-8 SubRip input for an optional selectable MP4 text track.
//! Times refer to the selected output timeline before applying export in/out.
use anyhow::{ensure, Context, Result};
use std::{io::Read, path::{Component, Path, PathBuf}};

const LIMIT: usize = 1024 * 1024;

pub(super) fn path(root: &Path, input: &str) -> Result<Option<PathBuf>> {
    let input = input.trim();
    if input.is_empty() { return Ok(None); }
    let relative = Path::new(input);
    ensure!(relative.extension().is_some_and(|e| e.eq_ignore_ascii_case("srt"))
        && relative.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
        "Enter a project-relative .srt caption path");
    let file = root.join(relative).canonicalize().context("Open caption SRT")?;
    ensure!(file.starts_with(root.canonicalize()?) && file.is_file(),
        "The caption SRT must be a file inside the project");
    Ok(Some(file))
}

pub(super) fn load(path: &Path, fps: u32, first: u32, last: u32) -> Result<Option<String>> {
    let mut text = String::new();
    std::fs::File::open(path)?.take((LIMIT + 1) as u64).read_to_string(&mut text)
        .context("Read UTF-8 caption SRT")?;
    ensure!(text.len() <= LIMIT, "Caption SRT exceeds 1 MiB");
    trim(&text, fps, first, last)
}

fn trim(input: &str, fps: u32, first: u32, last: u32) -> Result<Option<String>> {
    ensure!(crate::sequence::RATES.contains(&fps) && first <= last, "Invalid caption range");
    let input = input.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let fps = u64::from(fps);
    let range_in = u64::from(first) * 1000;
    let range_out = (u64::from(last) + 1) * 1000;
    let mut output = String::new();
    let mut cue_count = 0;
    let mut last_end = 0;
    let mut lines = input.lines().peekable();
    let mut seen = 0;
    while let Some(index) = lines.next() {
        if index.trim().is_empty() { continue; }
        seen += 1;
        ensure!(index.trim().parse::<u32>().is_ok(), "Caption cue {seen} needs a numeric index");
        let (start, end) = lines.next().and_then(|line| line.split_once("-->"))
            .with_context(|| format!("Caption cue {seen} needs a start and end timestamp"))?;
        let start = timestamp(start.trim()).with_context(|| format!("Invalid start for caption cue {seen}"))?;
        let end = timestamp(end.trim()).with_context(|| format!("Invalid end for caption cue {seen}"))?;
        ensure!(start >= last_end && start < end,
            "Caption cue {seen} must be ordered, non-overlapping, and have a positive duration");
        last_end = end;
        let mut body = Vec::new();
        while let Some(&line) = lines.peek() {
            if line.trim().is_empty() { break; }
            ensure!(!line.chars().any(|c| c.is_control() && c != '\t'), "Invalid text in caption cue {seen}");
            body.push(lines.next().unwrap());
        }
        ensure!(!body.is_empty(), "Caption cue {seen} has no text");
        let inside_start = (start * fps).max(range_in);
        let inside_end = (end * fps).min(range_out);
        if inside_start >= inside_end { continue; }
        // Quantize inwards to SRT milliseconds, never extending the container.
        let start_ms = (inside_start - range_in).div_ceil(fps);
        let end_ms = (inside_end - range_in) / fps;
        if start_ms >= end_ms { continue; }
        cue_count += 1;
        use std::fmt::Write;
        writeln!(output, "{cue_count}\n{} --> {}\n{}\n",
            format_timestamp(start_ms), format_timestamp(end_ms), body.join("\n"))?;
    }
    ensure!(seen > 0, "Caption SRT has no cues");
    Ok((cue_count > 0).then_some(output))
}

fn timestamp(value: &str) -> Result<u64> {
    let (clock, millis) = value.split_once(',').context("Expected HH:MM:SS,mmm")?;
    let parts: Vec<&str> = clock.split(':').collect();
    ensure!(parts.len() == 3 && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()))
        && millis.len() == 3 && millis.bytes().all(|b| b.is_ascii_digit()), "Expected HH:MM:SS,mmm");
    let hours: u64 = parts[0].parse()?;
    let mins: u64 = parts[1].parse()?;
    let secs: u64 = parts[2].parse()?;
    ensure!(mins < 60 && secs < 60, "Invalid caption clock time");
    Ok(((hours * 60 + mins) * 60 + secs) * 1000 + millis.parse::<u64>()?)
}

fn format_timestamp(ms: u64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_and_rebases_to_inclusive_output_at_all_supported_rates() -> Result<()> {
        for fps in crate::sequence::RATES {
            let text = "\u{feff}1\r\n00:00:00,050 --> 00:00:00,300\r\nNot just English: తెలుగు\r\nsecond line\r\n\r\n2\r\n00:00:00,300 --> 00:00:02,000\r\nTail\r\n";
            let first = 5;
            let last = 25;
            let result = trim(text, fps, first, last)?.unwrap();
            assert!(result.starts_with("1\n00:00:00,000 --> "));
            assert!(result.contains("తెలుగు\nsecond line"));
            let last_time = ((last + 1 - first) * 1000) / fps;
            assert!(result.contains(&format!(" --> {}\nTail", format_timestamp(last_time.into()))));
        }
        assert!(trim("1\n00:00:04,000 --> 00:00:05,000\nOutside", 60, 2, 4)?.is_none());
        assert!(trim("1\n00:00:00,020 --> 00:00:01,000\nA\n\n2\n00:00:00,075 --> 00:00:01,050\nB", 24, 3, 8).is_err());
        assert!(trim("1\n00:00:60,020 --> 00:00:01,000\nInvalid", 24, 3, 8).is_err());
        Ok(())
    }

    #[test]
    fn accepts_only_owned_subrip_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("in.srt"), "data")?;
        assert!(path(dir.path(), "in.srt")?.is_some());
        assert!(path(dir.path(), " ")?.is_none());
        assert!(path(dir.path(), "../out.srt").is_err());
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir()?;
            let out = outside.path().join("out.srt");
            std::fs::write(&out, "data")?;
            std::os::unix::fs::symlink(out, dir.path().join("outside.srt"))?;
            assert!(path(dir.path(), "outside.srt").is_err());
        }
        Ok(())
    }
}
