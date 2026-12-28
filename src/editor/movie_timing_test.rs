use super::*;

#[test]
#[ignore = "Software Vulkan and FFmpeg/ffprobe; checks decoded output at all supported rates"]
fn exports_keep_video_caption_and_dialogue_sync_at_all_four_rates() -> Result<()> {
    use crate::{editor::tests::offscreen_gpu, project::{Project, SceneActorKind}};
    use glam::Vec3;
    const FIRST: u32 = 7;
    const CUT: u32 = 11;
    const LAST: u32 = 18;
    const SIZE: [u32; 2] = [64, 48];

    let gpu = offscreen_gpu()?;
    let folder = tempfile::tempdir()?;
    let ffmpeg = std::env::var_os("RE5_FFMPEG").unwrap_or_else(|| "ffmpeg".into());
    let ffprobe = std::env::var_os("RE5_FFPROBE").unwrap_or_else(|| "ffprobe".into());
    let stamp = |ms| format!("00:00:00,{ms:03}");
    for fps in RATES {
        let mut project = Project::create(folder.path(), &format!("Sync-{fps}"))?;
        project.sequence.fps = fps;
        let a = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
        let b = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
        project.actors[b].rotation.y = 90.;
        project.sequence.set_cut(0, a, &project.actors)?;
        project.sequence.set_cut(CUT, b, &project.actors)?;
        let triangle = project.import(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/triangle.glb"))?;
        project.place(triangle)?;
        let wav = folder.path().join("tone.wav");
        std::fs::write(&wav, crate::audio::fixture_wave())?;
        project.sequence.dialogue = Some(crate::audio::Dialogue::import(&project.root, &wav, CUT)?);
        // The second cue starts at the first SRT millisecond on or after the authored cut.
        let cut_ms = (CUT * 1000).div_ceil(fps);
        let root = project.root.clone();
        std::fs::write(root.join("captions.srt"), format!(
            "1\n00:00:00,000 --> {}\nBefore the cut\n\n2\n{} --> 00:00:02,000\nAfter the cut: తెలుగు\n",
            stamp(cut_ms), stamp(cut_ms),
        ))?;
        let mut editor = Editor::from_project(Viewport::new(&gpu), project)?;
        let item = MrqQueueItem {
            caption_srt: "captions.srt".into(),
            output: "timing.mp4".into(), size: SIZE, first: FIRST, last: LAST, ..Default::default()
        };
        let qpath = root.join("render-queue.mrq.json");
        MrqQueueFile { version: 1, jobs: vec![item.clone()] }.save(&qpath)?;
        let reloaded = MrqQueueFile::load(&qpath)?;
        assert_eq!(reloaded.jobs[0], item);
        let opts = Options::from_mrq_item(&root, &reloaded.jobs[0])?;
        let snapshot = editor.movie_snapshot(&opts)?;
        let mixed = snapshot.dialogue.as_ref().context("Fixture must include dialogue")?;
        let samples_per_frame = 48000 / fps;
        let cue = (CUT - FIRST) * samples_per_frame;
        let total_samples = opts.total() * samples_per_frame;
        // The fixture is mono PCM16 at 48 kHz, with a 44-byte WAV header.
        assert_eq!(mixed.len(), 44 + (total_samples * 2) as usize);
        assert!(mixed[44..44 + (cue * 2) as usize].iter().all(|&n| n == 0));
        assert!(mixed[44 + (cue * 2) as usize..].iter().any(|&n| n != 0));
        let mp4 = export_movie(&snapshot, &gpu, &opts, &Progress::default())?;

        let probe = Command::new(&ffprobe).args(["-v","error","-select_streams","v:0","-show_frames",
            "-show_entries","frame=pts_time,duration_time","-of","json"]).arg(&mp4).output()?;
        ensure!(probe.status.success(), "Could not inspect frames");
        let probe: serde_json::Value = serde_json::from_slice(&probe.stdout)?;
        let frames = probe["frames"].as_array().context("Missing video frames")?;
        assert_eq!(frames.len(), opts.total() as usize);
        for (i, frame) in frames.iter().enumerate() {
            let actual: f64 = frame["pts_time"].as_str().context("Missing frame PTS")?.parse()?;
            let duration: f64 = frame["duration_time"].as_str().context("Missing frame duration")?.parse()?;
            assert!((actual - i as f64 / f64::from(fps)).abs() < 0.000002, "{fps} fps frame {i} PTS {actual}");
            assert!((duration - 1. / f64::from(fps)).abs() < 0.000002, "{fps} fps frame {i} duration {duration}");
        }

        let video = Command::new(&ffmpeg).args(["-v","error","-i"]).arg(&mp4)
            .args(["-map","0:v:0","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output()?;
        ensure!(video.status.success(), "Could not decode video");
        let pixels = (SIZE[0] * SIZE[1] * 3) as usize;
        let boundary = (CUT - FIRST) as usize;
        let difference = video.stdout[(boundary - 1) * pixels..boundary * pixels].iter()
            .zip(&video.stdout[boundary * pixels..(boundary + 1) * pixels])
            .map(|(&a, &b)| u32::from(a.abs_diff(b))).sum::<u32>();
        assert!(difference > 1000, "Camera cut was not visible at the authored frame");

        let decoded = Command::new(&ffmpeg).args(["-v","error","-i"]).arg(&mp4)
            .args(["-map","0:a:0","-ac","1","-ar","48000","-f","s16le","pipe:1"]).output()?;
        ensure!(decoded.status.success(), "Could not decode AAC dialogue");
        let onset = decoded.stdout.chunks_exact(2)
            .position(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 4000)
            .context("AAC signal is missing")?;
        assert!(onset.abs_diff(cue as usize) <= 240, "{fps} fps AAC onset {onset}, expected {cue}");

        let rendered = Command::new(&ffmpeg).args(["-v","error","-i"]).arg(&mp4)
            .args(["-map","0:s:0","-f","srt","pipe:1"]).output()?;
        ensure!(rendered.status.success(), "Could not decode the selectable subtitle track");
        let subs = String::from_utf8(rendered.stdout)?;
        let times: Vec<_> = subs.lines().filter(|line| line.contains("-->")).collect();
        assert_eq!(times.len(), 2, "{subs}");
        assert!(times[0].starts_with("00:00:00,000 --> "));
        let cue_rebased_ms = (cut_ms * fps - FIRST * 1000).div_ceil(fps);
        assert!(times[1].starts_with(&format!("{} --> ", stamp(cue_rebased_ms))), "{fps} fps: {subs}");
        assert!(times[1].ends_with(&stamp((opts.total() * 1000) / fps)), "{fps} fps: {subs}");
        assert!(subs.contains("After the cut: తెలుగు"));

        let png = Options::for_format(&root, "png", SIZE, FIRST, LAST, ExportFormat::PngSequence)?;
        let path = export_movie(&snapshot, &gpu, &png, &Progress::default())?;
        assert_eq!(std::fs::read_dir(&path)?.count(), opts.total() as usize);
        for frame in FIRST..=LAST {
            assert_eq!(image::image_dimensions(path.join(format!("frame_{frame:04}.png")))?, (SIZE[0], SIZE[1]));
        }
        let exr = Options::for_format(&root, "exr", SIZE, FIRST, LAST, ExportFormat::ExrSequence)?;
        let path = export_movie(&snapshot, &gpu, &exr, &Progress::default())?;
        assert_eq!(std::fs::read_dir(&path)?.count(), opts.total() as usize);
        for frame in FIRST..=LAST {
            let bytes = std::fs::read(path.join(format!("frame_{frame:04}.exr")))?;
            assert!(bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]));
        }
        eprintln!("{} fps: {} frames, exact PTS, AAC onset offset {} samples, 2 timed captions", fps,
            opts.total(), onset as i32 - cue as i32);
    }
    Ok(())
}
