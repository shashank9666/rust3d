//! A bounded, portable PCM dialogue section.
pub(crate) mod preview;
use crate::sequence::{MAX_LAST_FRAME, RATES};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dialogue {
    id: String,
    pub label: String,
    pub start: u32,
    pub(crate) samples: u32,
    pub(crate) rate: u32,
}

impl Dialogue {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.start <= MAX_LAST_FRAME
                && (8000..=96000).contains(&self.rate)
                && self.samples > 0
                && self.samples <= (MAX_BYTES / 2) as u32
                && !self.label.is_empty()
                && self.label.len() <= 240
                && !self.label.chars().any(char::is_control)
                && (1..=48).contains(&self.id.len())
                && self
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
            "Invalid dialogue section"
        );
        Ok(())
    }

    pub fn import(root: &Path, source: &Path, start: u32) -> Result<Self> {
        ensure!(start <= MAX_LAST_FRAME, "Dialogue starts outside the sequence");
        let bytes = read_bounded(source)?;
        let audio = Wave::parse(&bytes)?;
        let folder = root.join("Content").join("Audio");
        std::fs::create_dir_all(&folder)?;
        let mut file = tempfile::Builder::new()
            .prefix("dialogue-")
            .suffix(".wav")
            .tempfile_in(folder)?;
        let id = file
            .path()
            .file_stem()
            .and_then(|v| v.to_str())
            .context("Invalid generated audio ID")?
            .to_owned();
        let label: String = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        let clip = Self {
            id,
            label: if label.is_empty() {
                "Dialogue.wav".into()
            } else {
                label
            },
            start,
            samples: audio.sample_count(),
            rate: audio.rate,
        };
        clip.validate()?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.keep()?;
        Ok(clip)
    }

    pub fn end_frame(&self, fps: u32) -> u32 {
        self.start
            + (u64::from(self.samples) * u64::from(fps)).div_ceil(u64::from(self.rate)) as u32
    }

    pub(crate) fn render_shot_edit(
        &self,
        root: &Path,
        sequence: &crate::sequence::Sequence,
        first: u32,
        last: u32,
    ) -> Result<Option<Vec<u8>>> {
        self.validate()?;
        let fps = sequence.fps;
        ensure!(RATES.contains(&fps) && first <= last
            && sequence.shot_edit_end().is_some_and(|end| last <= end),
            "Invalid Shot Edit dialogue range");
        let bytes = read_bounded(&root.join("Content").join("Audio").join(format!("{}.wav", self.id)))
            .context("Dialogue WAV is missing or cannot be opened")?;
        self.render_shot_edit_data(&bytes, sequence, first, last)
    }

    pub(super) fn render_shot_edit_data(&self, bytes: &[u8], sequence: &crate::sequence::Sequence,
        first: u32, last: u32) -> Result<Option<Vec<u8>>> {
        let fps = sequence.fps;
        let audio = Wave::parse(bytes)?;
        ensure!(audio.sample_count() == self.samples && audio.rate == self.rate,
            "Dialogue WAV changed since import; add it again");
        let at = |frame: u32| (u64::from(frame) * u64::from(audio.rate) / u64::from(fps)) as usize;
        let align = usize::from(audio.channels) * 2;
        let output_len = (at(last + 1) - at(first)) * align;
        ensure!(output_len <= 128 * 1024 * 1024,
            "Dialogue export exceeds 128 MiB of PCM; export a shorter range");
        let clip_start = at(self.start);
        let clip_end = clip_start + self.samples as usize;
        let mut pcm = None;
        let map = sequence.shot_edit_map();
        let samples_per_frame = f64::from(audio.rate) / f64::from(fps);
        let begin = at(first);
        let end = at(last + 1);
        for span in map.spans() {
            if span.speed == 0. {
                continue; // fractional padding from rounding up a retimed clip
            }
            let position = |frame: f64| frame * samples_per_frame;
            // Keep spans half-open so an output sample can belong to only one
            // take. Whole-frame 1x cuts retain the legacy exact PCM copy.
            if span.speed == 1. && span.start.fract() == 0. && span.end.fract() == 0.
                && span.source_at(span.start).fract() == 0.
            {
                let master_in = at(span.start as u32).max(begin);
                let master_out = at(span.end as u32).min(end);
                if master_in >= master_out { continue; }
                let origin = at(span.source_at(span.start) as u32);
                let source_in = origin + master_in - at(span.start as u32);
                let source_out = (source_in + master_out - master_in)
                    .min(at(span.source_at(span.end) as u32));
                let lo = source_in.max(clip_start);
                let hi = source_out.min(clip_end);
                if hi <= lo { continue; }
                let dest = master_in - begin + lo - source_in;
                let pcm = pcm.get_or_insert_with(|| vec![0; output_len]);
                pcm[dest * align..(dest + hi - lo) * align]
                    .copy_from_slice(&audio.pcm[(lo - clip_start) * align..(hi - clip_start) * align]);
                continue;
            }
            // Fractional source positions use linear PCM resampling (pitch
            // follows the speed). Never borrow samples outside this take.
            let sample_at = |t: f64| (position(t) - 1e-7).ceil() as usize;
            let first_sample = sample_at(span.start).max(begin);
            let last_sample = sample_at(span.end).min(end);
            let source_first = sample_at(span.source_at(span.start)).max(clip_start);
            let source_end = sample_at(span.source_at(span.end)).min(clip_end);
            if source_first >= source_end { continue; }
            for dst in first_sample..last_sample {
                let t = position(span.source_at(dst as f64 / samples_per_frame));
                if t < clip_start as f64 || t >= clip_end as f64 { continue; }
                let a = (t as usize).clamp(source_first, source_end - 1);
                let b = (a + 1).min(source_end - 1);
                let fraction = (t - a as f64).clamp(0., 1.);
                let pcm = pcm.get_or_insert_with(|| vec![0; output_len]);
                for channel in 0..usize::from(audio.channels) {
                    let read = |s: usize| {
                        let i = (s - clip_start) * align + channel * 2;
                        f64::from(i16::from_le_bytes([audio.pcm[i], audio.pcm[i + 1]]))
                    };
                    let v = (read(a) + fraction * (read(b) - read(a))).round() as i16;
                    let i = (dst - begin) * align + channel * 2;
                    pcm[i..i + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        Ok(pcm.map(|pcm| encode(audio.rate, audio.channels, &pcm)))
    }

    pub fn render_range(
        &self,
        root: &Path,
        fps: u32,
        first: u32,
        last: u32,
    ) -> Result<Option<Vec<u8>>> {
        self.validate()?;
        ensure!(
            RATES.contains(&fps) && first <= last && last <= MAX_LAST_FRAME,
            "Invalid dialogue export range"
        );
        if last < self.start || first >= self.end_frame(fps) {
            return Ok(None);
        }
        let bytes = read_bounded(
            &root
                .join("Content")
                .join("Audio")
                .join(format!("{}.wav", self.id)),
        )
        .context("Dialogue WAV is missing or cannot be opened")?;
        self.render_range_data(&bytes, fps, first, last)
    }

    pub(super) fn render_range_data(&self, bytes: &[u8], fps: u32,
        first: u32, last: u32) -> Result<Option<Vec<u8>>> {
        let audio = Wave::parse(bytes)?;
        ensure!(
            audio.sample_count() == self.samples && audio.rate == self.rate,
            "Dialogue WAV changed since import; add it again"
        );
        let at = |frame: u32| (u64::from(frame) * u64::from(audio.rate) / u64::from(fps)) as usize;
        let align = usize::from(audio.channels) * 2;
        let (begin, end, start) = (at(first), at(last + 1), at(self.start));
        let lo = begin.max(start);
        let hi = end.min(start + self.samples as usize);
        if hi <= lo {
            return Ok(None);
        }
        let length = (end - begin) * align;
        ensure!(length <= 128 * 1024 * 1024, "Dialogue export exceeds 128 MiB of PCM; export a shorter range or use lower-rate audio.");
        let mut pcm = vec![0; length];
        pcm[(lo - begin) * align..(hi - begin) * align]
            .copy_from_slice(&audio.pcm[(lo - start) * align..(hi - start) * align]);
        Ok(Some(encode(audio.rate, audio.channels, &pcm)))
    }
}

fn read_bounded(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Select a WAV file");
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_BYTES,
        "Dialogue WAV must be 16 MiB or smaller"
    );
    Ok(bytes)
}

struct Wave<'a> {
    rate: u32,
    channels: u16,
    pcm: &'a [u8],
}

impl<'a> Wave<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self> {
        let u16_at = |v: &[u8]| u16::from_le_bytes(v[..2].try_into().unwrap());
        let u32_at = |v: &[u8]| u32::from_le_bytes(v[..4].try_into().unwrap());
        ensure!(
            bytes.len() >= 12
                && &bytes[..4] == b"RIFF"
                && &bytes[8..12] == b"WAVE"
                && u32_at(&bytes[4..]) as usize == bytes.len() - 8,
            "Expected a RIFF WAV file"
        );
        let mut cursor = 12;
        let mut format = None;
        let mut pcm = None;
        while cursor < bytes.len() {
            let header = bytes
                .get(cursor..cursor + 8)
                .context("Truncated WAV chunk header")?;
            let size = u32_at(&header[4..]) as usize;
            cursor += 8;
            let end = cursor.checked_add(size).context("Invalid WAV chunk size")?;
            let data = bytes.get(cursor..end).context("Truncated WAV chunk")?;
            match &header[..4] {
                b"fmt " => {
                    ensure!(
                        format.is_none() && data.len() >= 16,
                        "Invalid WAV format chunk"
                    );
                    let channels = u16_at(&data[2..]);
                    let rate = u32_at(&data[4..]);
                    ensure!(
                        u16_at(data) == 1
                            && u16_at(&data[14..]) == 16
                            && matches!(channels, 1 | 2)
                            && (8000..=96000).contains(&rate),
                        "Use a 16-bit PCM WAV, mono or stereo, at 8–96 kHz"
                    );
                    ensure!(
                        u16_at(&data[12..]) == channels * 2
                            && u32_at(&data[8..]) == rate * u32::from(channels) * 2,
                        "Invalid WAV sample layout"
                    );
                    format = Some((rate, channels));
                }
                b"data" => {
                    ensure!(pcm.is_none(), "Duplicate WAV data chunk");
                    pcm = Some(data);
                }
                _ => {}
            }
            cursor = end.checked_add(size & 1).context("Invalid WAV padding")?;
            ensure!(cursor <= bytes.len(), "Truncated WAV padding");
        }
        let (rate, channels) = format.context("No WAV format chunk")?;
        let pcm = pcm.context("No WAV audio data")?;
        if pcm.is_empty() || pcm.len() % (usize::from(channels) * 2) != 0 {
            bail!("Dialogue WAV has no complete samples");
        }
        Ok(Self {
            rate,
            channels,
            pcm,
        })
    }

    fn sample_count(&self) -> u32 {
        (self.pcm.len() / (usize::from(self.channels) * 2)) as u32
    }
}

fn encode(rate: u32, channels: u16, pcm: &[u8]) -> Vec<u8> {
    let mut wave = Vec::with_capacity(44 + pcm.len());
    wave.extend(b"RIFF");
    wave.extend((36 + pcm.len() as u32).to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16u32.to_le_bytes());
    wave.extend(1u16.to_le_bytes());
    wave.extend(channels.to_le_bytes());
    wave.extend(rate.to_le_bytes());
    wave.extend((rate * u32::from(channels) * 2).to_le_bytes());
    wave.extend((2 * channels).to_le_bytes());
    wave.extend(16u16.to_le_bytes());
    wave.extend(b"data");
    wave.extend((pcm.len() as u32).to_le_bytes());
    wave.extend(pcm);
    wave
}

#[cfg(test)]
pub(crate) fn fixture_wave() -> Vec<u8> {
    let pcm: Vec<u8> = (0..4800)
        .flat_map(|i| {
            let x = (i as f32 * 440. * std::f32::consts::TAU / 48000.).sin();
            ((x * 12000.) as i16).to_le_bytes()
        })
        .collect();
    encode(48000, 1, &pcm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_retimed_dialogue_is_sample_aligned_with_its_take() -> Result<()> {
        use crate::sequence::{Sequence, Shot, ShotTake};
        let dir = tempfile::tempdir()?;
        let wave = dir.path().join("ramp.wav");
        let ramp: Vec<u8> = (0i16..12000).flat_map(i16::to_le_bytes).collect();
        std::fs::write(&wave, encode(48000, 1, &ramp))?;
        let clip = Dialogue::import(dir.path(), &wave, 12)?;
        let mut a = Shot::source("A", 0, 1);
        a.speed = 50;
        a.takes.push(ShotTake { name: "Actual take".into(), offset: 13, camera: None });
        a.active_take = 1;
        let nested = Shot::group("Child", vec![a, Shot::source("Cut", 16, 16)])?;
        let mut sequence = Sequence::default();
        sequence.set_shots(vec![nested])?;
        let pcm = clip.render_shot_edit(dir.path(), &sequence, 0, 4)?.unwrap();
        let isolated = clip.render_shot_edit(dir.path(), &sequence, 3, 4)?.unwrap();
        let audio = Wave::parse(&pcm)?;
        let solo = Wave::parse(&isolated)?;
        let at = |index: usize| { let i = index * 2; i16::from_le_bytes([audio.pcm[i], audio.pcm[i+1]]) };
        assert_eq!(audio.sample_count(), 10000);
        assert_eq!(at(0), 2000);
        assert_eq!(at(2000), 3000);
        assert_eq!(at(6000), 5000);
        assert_eq!(at(7999), 5999);
        assert_eq!(at(8000), 8000);
        assert_eq!(solo.pcm, &audio.pcm[12000..]);
        Ok(())
    }

    #[test]
    fn reordered_dialogue_and_isolated_shot_keep_pcm_relative_to_picture() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wave = dir.path().join("dialogue.wav");
        let data = fixture_wave();
        std::fs::write(&wave, &data)?;
        let mut seq = crate::sequence::Sequence::default();
        let clip = Dialogue::import(dir.path(), &wave, 13)?;
        let shot = |name: &str, first, last| crate::sequence::Shot::source(name, first, last);
        seq.set_shots(vec![shot("C", 22, 24), shot("B", 12, 15), shot("A", 4, 5)])?;
        let full = clip.render_shot_edit(dir.path(), &seq, 0, 8)?.unwrap();
        let solo = clip.render_shot_edit(dir.path(), &seq, 3, 6)?.unwrap();
        let pcm = Wave::parse(&full)?.pcm;
        let original = Wave::parse(&data)?.pcm;
        let isolated = Wave::parse(&solo)?.pcm;
        assert_eq!(pcm.len(), 9 * 4000);
        assert!(pcm[..4 * 4000].iter().all(|&v| v == 0));
        assert_eq!(&pcm[4 * 4000..4 * 4000 + original.len()], original);
        assert_eq!(&pcm[3 * 4000..7 * 4000], isolated);
        assert!(clip.render_shot_edit(dir.path(), &seq, 0, 2)?.is_none());
        Ok(())
    }

    #[test]
    fn copies_valid_audio_and_aligns_partial_range_in_samples() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let src = tmp.path().join("voice.wav");
        let bytes = fixture_wave();
        std::fs::write(&src, &bytes)?;
        let mut project = crate::project::Project::open(tmp.path())?;
        project.sequence.dialogue = Some(Dialogue::import(tmp.path(), &src, 3)?);
        project.save()?;
        std::fs::remove_file(&src)?;
        let reopened = crate::project::Project::open(tmp.path())?;
        let clip = reopened.sequence.dialogue.unwrap();
        assert!(clip.render_range(tmp.path(), 24, 0, 2)?.is_none());
        let original = Wave::parse(&bytes)?;
        let part = clip.render_range(tmp.path(), 24, 2, 5)?.unwrap();
        let part = Wave::parse(&part)?;
        assert_eq!(part.sample_count(), 8000);
        assert!(part.pcm[..4000].iter().all(|v| *v == 0));
        assert_eq!(&part.pcm[4000..13600], original.pcm);
        assert!(part.pcm[13600..].iter().all(|v| *v == 0));
        let mid = clip.render_range(tmp.path(), 24, 4, 4)?.unwrap();
        assert_eq!(Wave::parse(&mid)?.pcm, &original.pcm[4000..8000]);
        assert!(Wave::parse(&bytes[..bytes.len() - 1]).is_err());
        let mut unsafe_clip = clip;
        unsafe_clip.id = "../outside".into();
        assert!(unsafe_clip.validate().is_err());
        Ok(())
    }
}
