//! Interactive PCM output. Uses the same source/edit range renderer as export.
//! Windows waveOut owns only this preview stream; system volume is never touched.
use super::*;
use std::time::Instant;

pub(crate) struct Preview {
    pub enabled: bool,
    pub scrub: bool,
    pub error: Option<String>,
    key: Option<Key>,
    cache: AudioCache,
    last_frame: Option<f64>,
    was_playing: bool,
    started: Option<(f64, Instant)>,
    output: Option<Output>,
}
struct Key { root: std::path::PathBuf, fps: u32, last: u32, clips: Vec<Dialogue>,
    shots: Option<Vec<crate::sequence::Shot>> }
impl Default for Preview {
    fn default() -> Self {
        Self { enabled: cfg!(target_os = "windows"), scrub: true, error: None,
            key: None, cache: AudioCache::new(), last_frame: None, was_playing: false, started: None, output: None }
    }
}
impl Preview {
    pub fn stop(&mut self) {
        self.output = None;
        self.started = None;
        self.last_frame = None;
        self.was_playing = false;
    }
    /// `assembled` uses the supplied sequence's edit, including nested/time-scaled takes.
    pub fn update(&mut self, root: &Path, sequence: &crate::sequence::Sequence,
        assembled: Option<&[crate::sequence::Shot]>, frame: f64, playing: bool, active: bool, now: Instant) {
        if !active || !self.enabled || !frame.is_finite() {
            self.stop(); return;
        }
        let active = sequence.audio_sections().map(|(_, clip)| clip).filter(|clip| clip.enabled());
        let Some(first_start) = active.clone().map(|clip| clip.start).min() else {
            self.stop(); self.error = None; return;
        };
        let changed = self.key.as_ref().is_none_or(|key| key.root != root || key.fps != sequence.fps
            || key.last != sequence.last_frame() || !key.clips.iter().eq(active.clone())
            || key.shots.as_deref() != assembled);
        if changed {
            self.stop(); self.error = None;
            if self.key.as_ref().is_some_and(|key| key.root != root) {
                self.cache.clear();
            }
            self.cache.retain(|id, _| sequence.audio_sections().any(|(_, clip)| &clip.id == id));
            self.key = Some(Key { root: root.to_owned(), fps: sequence.fps, last: sequence.last_frame(),
                clips: active.cloned().collect(), shots: assembled.map(<[_]>::to_vec) });
        }
        let seek = self.last_frame.is_some_and(|f| (frame - f).abs() > 0.001);
        let drift = self.started.is_some_and(|(origin, at)|
            now.duration_since(at).as_secs_f64() > 0.15 &&
            ((frame - origin) / sequence.fps as f64 - now.duration_since(at).as_secs_f64()).abs() > 0.12);
        let start = if playing { !self.was_playing || drift || self.last_frame.is_some_and(|last| frame < last) }
            else { !self.was_playing && seek && self.scrub };
        if !playing && self.was_playing { self.output = None; self.started = None; }
        self.last_frame = Some(frame);
        self.was_playing = playing;
        if !start { return; }
        self.output = None;
        self.started = None;
        if assembled.is_none() && playing && frame < first_start as f64 {
            // Do not allocate a potentially long silent preroll. Arm at the audio section.
            self.was_playing = false;
            return;
        }
        let result = packet(root, sequence, assembled, frame, !playing, &mut self.cache)
            .and_then(|pcm| pcm.map(Output::open).transpose());
        match result {
            Ok(output) => { self.output = output; self.error = None;
                if playing && self.output.is_some() { self.started = Some((frame, now)); }
            }
            Err(error) => { self.error = Some(format!("Audio preview: {error:#}")); }
        }
    }
    #[cfg(test)]
    pub fn output_is_open(&self) -> bool { self.output.is_some() }
}

#[cfg(windows)]
pub(super) struct OneShot { _output: Output }

#[cfg(windows)]
pub(super) fn play_mono(rate: u32, bytes: Vec<u8>) -> Result<OneShot> {
    let output = Output::open(Pcm { rate, channels: 1, bytes })?;
    Ok(OneShot { _output: output })
}

struct Pcm { rate: u32, channels: u16, bytes: Vec<u8> }
fn packet(root: &Path, sequence: &crate::sequence::Sequence, assembled: Option<&[crate::sequence::Shot]>,
    frame: f64, grain: bool, cache: &mut AudioCache) -> Result<Option<Pcm>> {
    if !sequence.audio_sections().any(|(_, clip)| clip.enabled()) { return Ok(None); }
    ensure!(RATES.contains(&sequence.fps), "Invalid audio preview frame rate");
    let mut local;
    let sequence = if let Some(shots) = assembled {
        local = sequence.clone();
        local.set_shots(shots.to_vec())?;
        &local
    } else { sequence };
    let fps = sequence.fps;
    let first = frame.floor().max(0.) as u32;
    let end = if assembled.is_some() { sequence.shot_edit_end().unwrap_or(0) }
        else { sequence.last_frame().min(sequence.audio_sections().filter(|(_, clip)| clip.enabled())
            .map(|(_, clip)| clip.end_frame(fps).saturating_sub(1)).max().unwrap_or(0)) };
    if first > end { return Ok(None); }
    let last = if grain { (first + (fps as f64 * 0.08).ceil() as u32).min(end) } else { end };
    let Some(bytes) = render_mix_cached(root, sequence, assembled.is_some(), first, last, cache)? else {
        return Ok(None);
    };
    let wave = Wave::parse(&bytes)?;
    let align = wave.channels as usize * 2;
    let skip = ((frame.fract().max(0.) * wave.rate as f64 / fps as f64).floor() as usize * align).min(wave.pcm.len());
    let mut pcm = wave.pcm[skip..].to_vec();
    if grain {
        pcm.truncate(((wave.rate as f64 * 0.08).round() as usize * align).min(pcm.len()));
        let count = pcm.len() / align;
        let ramp = ((wave.rate as usize * 4) / 1000).max(1).min(count / 2);
        for sample in 0..count {
            let gain = ((sample.min(count - 1 - sample) as f64) / ramp.max(1) as f64).min(1.);
            if gain >= 1. { continue; }
            for channel in 0..wave.channels as usize {
                let i = sample * align + channel * 2;
                let v = (i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f64 * gain).round() as i16;
                pcm[i..i+2].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    Ok((!pcm.is_empty()).then_some(Pcm { rate: wave.rate, channels: wave.channels, bytes: pcm }))
}

#[cfg(target_os = "windows")]
use native::Output;
#[cfg(not(target_os = "windows"))]
struct Output;
#[cfg(not(target_os = "windows"))]
impl Output { fn open(_: Pcm) -> Result<Self> { bail!("Native audio preview currently requires Windows") } }

#[cfg(target_os = "windows")]
mod native {
    use super::*;
    use std::{ffi::c_void, mem::{size_of, ManuallyDrop}, ptr};
    #[repr(C, packed(2))]
    struct Format { tag: u16, channels: u16, rate: u32, byte_rate: u32, align: u16, bits: u16, extra: u16 }
    #[repr(C)]
    struct Header { data: *mut u8, length: u32, recorded: u32, user: usize,
        flags: u32, loops: u32, next: *mut Header, reserved: usize }
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(handle: *mut *mut c_void, device: u32, format: *const Format,
            callback: usize, instance: usize, flags: u32) -> u32;
        fn waveOutPrepareHeader(handle: *mut c_void, header: *mut Header, size: u32) -> u32;
        fn waveOutWrite(handle: *mut c_void, header: *mut Header, size: u32) -> u32;
        fn waveOutReset(handle: *mut c_void) -> u32;
        fn waveOutUnprepareHeader(handle: *mut c_void, header: *mut Header, size: u32) -> u32;
        fn waveOutClose(handle: *mut c_void) -> u32;
    }
    pub(super) struct Output { handle: *mut c_void, header: ManuallyDrop<Box<Header>>, _pcm: ManuallyDrop<Vec<u8>>, prepared: bool }
    // waveOut handles have no thread affinity; no callbacks access Rust data.
    // Moving ownership preserves the heap-backed header/PCM addresses. Not Sync.
    unsafe impl Send for Output {}
    impl Output {
        pub(super) fn open(mut pcm: Pcm) -> Result<Self> {
            let format = Format { tag: 1, channels: pcm.channels, rate: pcm.rate,
                byte_rate: pcm.rate * pcm.channels as u32 * 2, align: pcm.channels * 2, bits: 16, extra: 0 };
            let mut handle = ptr::null_mut();
            // No callback crosses Rust lifetimes. Both the boxed header and PCM allocation
            // remain stable until Reset returns all queued buffers in Drop.
            let result = unsafe { waveOutOpen(&mut handle, u32::MAX, &format, 0, 0, 0) };
            ensure!(result == 0, "Cannot open the default audio output (Windows error {result})");
            let header = Box::new(Header { data: pcm.bytes.as_mut_ptr(), length: pcm.bytes.len() as u32,
                recorded: 0, user: 0, flags: 0, loops: 0, next: ptr::null_mut(), reserved: 0 });
            let mut out = Self { handle, header: ManuallyDrop::new(header), _pcm: ManuallyDrop::new(pcm.bytes), prepared: false };
            let result = unsafe { waveOutPrepareHeader(handle, &mut **out.header, size_of::<Header>() as u32) };
            ensure!(result == 0, "Cannot prepare audio output (Windows error {result})");
            out.prepared = true;
            let result = unsafe { waveOutWrite(handle, &mut **out.header, size_of::<Header>() as u32) };
            ensure!(result == 0, "Cannot play audio (Windows error {result})");
            Ok(out)
        }
    }
    impl Drop for Output {
        fn drop(&mut self) {
            unsafe {
                // A failed driver reset/unprepare may leave live pointers registered.
                // Leak the two allocations rather than create a use-after-free.
                if self.prepared {
                    if waveOutReset(self.handle) != 0 { return; }
                    if waveOutUnprepareHeader(self.handle, &mut **self.header, size_of::<Header>() as u32) != 0 { return; }
                }
                waveOutClose(self.handle);
                ManuallyDrop::drop(&mut self.header);
                ManuallyDrop::drop(&mut self._pcm);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn long_wave() -> Vec<u8> {
        let bytes = super::super::fixture_wave();
        let wav = Wave::parse(&bytes).unwrap();
        encode(wav.rate, wav.channels, &wav.pcm.repeat(20))
    }
    #[test]
    fn preview_pcm_matches_export_and_grains_are_short_and_faded() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("test.wav");
        std::fs::write(&wav, long_wave())?;
        let mut seq = crate::sequence::Sequence::default();
        seq.dialogue = Some(Dialogue::import(dir.path(), &wav, 3)?);
        let clip = seq.dialogue.as_ref().unwrap().clone();
        let pcm = packet(dir.path(), &seq, None, 4., false, &mut AudioCache::new())?.unwrap();
        let export = clip.render_range(dir.path(), seq.fps, 4, clip.end_frame(seq.fps)-1)?.unwrap();
        assert_eq!(pcm.bytes, Wave::parse(&export)?.pcm);
        let grain = packet(dir.path(), &seq, None, 4., true, &mut AudioCache::new())?.unwrap();
        assert_eq!(grain.bytes.len(), (grain.rate as usize * 8 / 100) * grain.channels as usize * 2);
        assert_eq!(&grain.bytes[..2], &[0,0]);
        assert_eq!(&grain.bytes[grain.bytes.len()-2..], &[0,0]);
        seq.set_shots(vec![crate::sequence::Shot::source("clip", 3, 14)])?;
        let assembled = packet(dir.path(), &seq, Some(seq.shots()), 0., false, &mut AudioCache::new())?.unwrap();
        let export = clip.clone().render_shot_edit(dir.path(), &seq, 0, seq.shot_edit_end().unwrap())?.unwrap();
        assert_eq!(assembled.bytes, Wave::parse(&export)?.pcm);
        Ok(())
    }
    #[test]
    fn layered_preview_reads_the_same_mix_as_movie_export() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("existing-test.wav");
        let source = super::super::fixture_wave();
        std::fs::write(&wav, &source)?;
        let mut seq = crate::sequence::Sequence::default();
        let dialogue = Dialogue::import(dir.path(), &wav, 1)?;
        let mut extra = Dialogue::import(dir.path(), &wav, 2)?;
        extra.gain = 50;
        extra.edits = ClipEdits { trim_in: 200, trim_tail: 200, fade_in: 1200, fade_out: 1200 };
        seq.dialogue = Some(dialogue);
        seq.audio_layers.push(extra);
        let mut cache = AudioCache::new();
        let first = packet(dir.path(), &seq, None, 2., false, &mut cache)?.unwrap();
        let export = render_mix(dir.path(), &seq, false, 2, 4)?.unwrap();
        assert_eq!(first.bytes, Wave::parse(&export)?.pcm);
        assert_eq!(cache.len(), 2);
        seq.set_shots(vec![crate::sequence::Shot::source("Voice", 1, 4)])?;
        let assembled = packet(dir.path(), &seq, Some(seq.shots()), 0., false, &mut cache)?.unwrap();
        let export = render_mix(dir.path(), &seq, true, 0, 3)?.unwrap();
        assert_eq!(assembled.bytes, Wave::parse(&export)?.pcm);
        Ok(())
    }

    #[test]
    fn cached_preview_keeps_stereo_channels_and_fractional_seek_alignment() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stereo.wav");
        let pcm: Vec<u8> = (0..48000).flat_map(|i| {
            let value = (i % 12000) as i16;
            [value.to_le_bytes(), (-value).to_le_bytes()].concat()
        }).collect();
        let wave = encode(48000, 2, &pcm);
        std::fs::write(&path, &wave)?;
        let mut seq = crate::sequence::Sequence::default();
        seq.dialogue = Some(Dialogue::import(dir.path(), &path, 0)?);
        let clip = seq.dialogue.as_ref().unwrap();
        std::fs::remove_file(dir.path().join("Content").join("Audio").join(format!("{}.wav", clip.id)))?;
        let mut cache = AudioCache::from([(clip.id.clone(), wave)]);
        let actual = packet(dir.path(), &seq, None, 1.5, false, &mut cache)?.unwrap();
        assert_eq!(actual.channels, 2);
        assert_eq!(actual.bytes, pcm[3000 * 4..]);
        assert!(packet(dir.path(), &seq, None, 25., true, &mut cache)?.is_none());
        Ok(())
    }
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "plays an audible one-second tone on the default Windows audio device"]
    fn native_preview_device_stops_and_restarts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("test.wav");
        std::fs::write(&wav, long_wave())?;
        let mut seq = crate::sequence::Sequence::default();
        seq.dialogue = Some(Dialogue::import(dir.path(), &wav, 0)?);
        let mut preview = Preview::default();
        preview.update(dir.path(), &seq, None, 0., true, true, Instant::now());
        assert!(preview.error.is_none(), "{:?}", preview.error);
        assert!(preview.output_is_open());
        std::thread::sleep(std::time::Duration::from_millis(500));
        preview.update(dir.path(), &seq, None, 12., false, true, Instant::now());
        assert!(!preview.output_is_open());
        preview.update(dir.path(), &seq, None, 3., false, true, Instant::now());
        assert!(preview.output_is_open());
        std::thread::sleep(std::time::Duration::from_millis(100));
        preview.stop();
        assert!(!preview.output_is_open());
        Ok(())
    }
}
