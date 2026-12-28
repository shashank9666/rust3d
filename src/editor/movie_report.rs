//! Report the result of an attempted export separately from the requested job.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Report {
    pub(super) label: String,
    pub(super) status: MrqJobStatus,
    format: ExportFormat,
    size: [u32; 2],
    first: u32,
    last: u32,
    fps: u32,
    pub(super) requested_frames: Option<u32>,
    requested_output: String,
    pub(super) output: Option<String>,
    pub(super) elapsed_ms: Option<u64>,
    pub(super) last_stage: Option<ExportPhase>,
    /// Frames rendered to staging or sent to the encoder by this attempt.
    pub(super) rendered_frames: Option<u32>,
    pub(super) resumed_frames: Option<u32>,
    /// Frames published or verified by this attempt, including a resumed prefix.
    /// Unknown after a crash or if an atomic publication could not be rolled back.
    pub(super) published_frames: Option<u32>,
    pub(super) backend: String,
    pub(super) adapter: String,
    device_type: String,
    pub(super) warnings: Vec<String>,
    pub(super) error: Option<String>,
}

impl Report {
    pub(super) fn from_item(
        root: &Path,
        item: &MrqQueueItem,
        fps: u32,
        adapter: &wgpu::AdapterInfo,
    ) -> Self {
        Self::new(
            &item.label,
            item.format,
            item.size,
            item.first,
            item.last,
            fps,
            &root.join(item.output.trim()),
            adapter,
        )
    }

    pub(super) fn from_options(
        label: &str,
        opts: &Options,
        fps: u32,
        adapter: &wgpu::AdapterInfo,
    ) -> Self {
        Self::new(
            label,
            opts.format,
            opts.size,
            opts.first,
            opts.last,
            fps,
            &opts.path,
            adapter,
        )
    }

    fn new(
        label: &str,
        format: ExportFormat,
        size: [u32; 2],
        first: u32,
        last: u32,
        fps: u32,
        output: &Path,
        adapter: &wgpu::AdapterInfo,
    ) -> Self {
        let mut warnings = Vec::new();
        if adapter.device_type == wgpu::DeviceType::Cpu {
            warnings.push("The selected adapter is software rendering on the CPU.".into());
        }
        Self {
            label: label.to_owned(),
            status: MrqJobStatus::Running,
            format,
            size,
            first,
            last,
            fps,
            requested_frames: last.checked_sub(first).and_then(|span| span.checked_add(1)),
            requested_output: output.to_string_lossy().into_owned(),
            output: None,
            elapsed_ms: None,
            last_stage: None,
            rendered_frames: None,
            resumed_frames: None,
            published_frames: None,
            backend: format!("{:?}", adapter.backend),
            adapter: adapter.name.clone(),
            device_type: format!("{:?}", adapter.device_type),
            warnings,
            error: None,
        }
    }

    pub(super) fn preflight(&mut self, check: &RenderPreflight) {
        if check.first_camera.is_none() {
            self.warnings
                .push("The first frame uses the free viewport, not an authored camera cut.".into());
        }
        if check.omits_dialogue {
            self.warnings
                .push("This image sequence does not include timeline audio.".into());
        }
    }

    pub(super) fn finish(
        &mut self,
        result: &Result<PathBuf>,
        progress: &Progress,
        elapsed: Duration,
    ) {
        self.elapsed_ms = Some(elapsed.as_millis().try_into().unwrap_or(u64::MAX));
        self.last_stage = Some(progress.current_phase());
        let prefix = progress.reused.load(Relaxed);
        self.rendered_frames = Some(progress.written.load(Relaxed).saturating_sub(prefix));
        self.resumed_frames = Some(prefix);
        match result {
            Ok(path) => {
                self.status = MrqJobStatus::Completed;
                self.output = Some(path.to_string_lossy().into_owned());
                self.published_frames = self.requested_frames;
            }
            Err(error) => {
                self.reject(error, elapsed);
                if error.is::<PartialSequencePublication>() {
                    self.published_frames = None;
                    self.warnings.push("Some frames may remain after failed publication; inspect the output folder.".into());
                } else {
                    let kept = progress.checkpoint_published.load(Relaxed);
                    self.published_frames = Some(kept);
                    if kept > 0 {
                        self.warnings
                            .push("Verified checkpoint frames remain available for resume.".into());
                    }
                }
            }
        }
    }

    pub(super) fn reject(&mut self, error: &anyhow::Error, elapsed: Duration) {
        self.status = MrqJobStatus::from_failure(error);
        self.error = Some(format!("{error:#}"));
        self.elapsed_ms = Some(elapsed.as_millis().try_into().unwrap_or(u64::MAX));
        self.last_stage.get_or_insert(ExportPhase::Preparing);
        self.rendered_frames.get_or_insert(0);
        self.resumed_frames.get_or_insert(0);
        self.published_frames = Some(0);
    }

    pub(super) fn interrupt(&mut self) {
        self.status = MrqJobStatus::Interrupted;
        self.error = Some("The previous attempt did not report completion. The saved report cannot verify output counts.".into());
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        ui.strong(format!("{} · {}", self.label, self.status.label()));
        let path = self.output.as_ref().unwrap_or(&self.requested_output);
        ui.add(egui::Label::new(path).truncate())
            .on_hover_text(path);
        let [w, h] = self.size;
        ui.weak(format!(
            "{:?} · {w}×{h} · {} fps · frames {}–{}",
            self.format, self.fps, self.first, self.last
        ));
        ui.weak(format!(
            "{} · {} ({})",
            self.backend, self.adapter, self.device_type
        ));
        if let Some(ms) = self.elapsed_ms {
            ui.weak(format!(
                "{:.2} s elapsed · last stage: {}",
                ms as f64 / 1000.,
                self.last_stage.unwrap_or(ExportPhase::Preparing).label()
            ));
        }
        ui.weak(format!(
            "Requested {} · rendered {} · reused {} · published/verified {}",
            count(self.requested_frames),
            count(self.rendered_frames),
            count(self.resumed_frames),
            count(self.published_frames),
        ));
        for warning in &self.warnings {
            ui.label(warning);
        }
        if let Some(error) = &self.error {
            ui.colored_label(ERROR, error);
        }
        if ui
            .small_button("Copy Report JSON")
            .on_hover_text("Includes the output path and any reported errors.")
            .clicked()
        {
            if let Ok(json) = serde_json::to_string_pretty(self) {
                ui.ctx().copy_text(json);
            }
        }
    }
}

fn count(value: Option<u32>) -> String {
    value.map_or_else(|| "unknown".into(), |n| n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu() -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "Test software adapter".into(),
            vendor: 0,
            device: 0,
            device_type: wgpu::DeviceType::Cpu,
            driver: String::new(),
            driver_info: String::new(),
            backend: wgpu::Backend::Vulkan,
        }
    }

    #[test]
    fn worker_elapsed_is_frozen_before_the_editor_receives_it() {
        let progress = Progress::default();
        assert!(progress.finished_elapsed().is_none());
        progress.finish_clock(Duration::ZERO);
        assert_eq!(progress.finished_elapsed(), Some(Duration::ZERO));
        progress.finish_clock(Duration::from_millis(324));
        assert_eq!(
            progress.finished_elapsed(),
            Some(Duration::from_millis(324))
        );
    }

    #[test]
    fn accounting_distinguishes_staging_checkpoints_and_publication() -> Result<()> {
        let root = tempfile::tempdir()?;
        let item = MrqQueueItem {
            output: "frames".into(),
            format: ExportFormat::PngSequence,
            size: [96, 64],
            first: 4,
            last: 6,
            ..Default::default()
        };
        let mut report = Report::from_item(root.path(), &item, 24, &cpu());
        assert_eq!(report.requested_frames, Some(3));
        assert_eq!(report.backend, "Vulkan");
        assert_eq!(report.adapter, "Test software adapter");
        assert!(report
            .warnings
            .iter()
            .any(|warning| warning.contains("CPU")));
        let progress = Progress::default();
        progress.set_phase(ExportPhase::Frames);
        progress.written.store(2, Relaxed);
        report.finish(
            &Err(anyhow!(ExportCancelled)),
            &progress,
            Duration::from_millis(650),
        );
        assert_eq!(report.status, MrqJobStatus::Canceled);
        assert_eq!(report.elapsed_ms, Some(650));
        assert_eq!(report.rendered_frames, Some(2));
        assert_eq!(report.published_frames, Some(0));
        assert!(report.output.is_none());

        let mut resumed = Report::from_item(root.path(), &item, 24, &cpu());
        progress.reused.store(1, Relaxed);
        progress.checkpoint_published.store(2, Relaxed);
        resumed.finish(
            &Err(anyhow!("write failed")),
            &progress,
            Duration::from_millis(800),
        );
        assert_eq!(
            (
                resumed.rendered_frames,
                resumed.resumed_frames,
                resumed.published_frames
            ),
            (Some(1), Some(1), Some(2))
        );
        assert_eq!(resumed.error.as_deref(), Some("write failed"));
        assert_eq!(resumed.last_stage, Some(ExportPhase::Frames));

        let mut incomplete = Report::from_item(root.path(), &item, 24, &cpu());
        incomplete.finish(
            &Err(anyhow!(PartialSequencePublication(root.path().into()))),
            &progress,
            Duration::from_secs(1),
        );
        assert_eq!(incomplete.status, MrqJobStatus::Partial);
        assert_eq!(incomplete.published_frames, None);

        let path = root.path().join("frames");
        let mut completed = Report::from_item(root.path(), &item, 24, &cpu());
        progress.written.store(3, Relaxed);
        completed.finish(&Ok(path.clone()), &progress, Duration::from_millis(820));
        assert_eq!(completed.status, MrqJobStatus::Completed);
        assert_eq!(completed.rendered_frames, Some(2));
        assert_eq!(completed.published_frames, Some(3));
        assert_eq!(completed.output.as_deref(), path.to_str());
        assert_eq!(
            serde_json::from_str::<Report>(&serde_json::to_string(&completed)?)?,
            completed
        );
        Ok(())
    }

    #[test]
    fn queue_reload_preserves_last_attempt_and_marks_interrupted_unknown() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("queue.json");
        std::fs::write(&path, br#"{"version":1,"jobs":[{"output":"take"}]}"#)?;
        let mut q = MrqQueueFile::load(&path)?;
        assert!(q.jobs[0].last_report.is_none());
        let mut report = Report::from_item(root.path(), &q.jobs[0], 24, &cpu());
        report.preflight(&RenderPreflight {
            first_camera: None,
            frames: 1,
            duration_s: 1. / 24.,
            omits_dialogue: true,
        });
        assert!(report.warnings.iter().any(|w| w.contains("camera cut")));
        assert!(report.warnings.iter().any(|w| w.contains("timeline audio")));
        q.jobs[0].status = MrqJobStatus::Running;
        q.jobs[0].last_report = Some(report);
        q.save(&path)?;
        let mut q = MrqQueueFile::load(&path)?;
        assert_eq!(q.jobs[0].status, MrqJobStatus::Interrupted);
        let report = q.jobs[0]
            .last_report
            .clone()
            .context("missing saved report")?;
        assert_eq!(report.status, MrqJobStatus::Interrupted);
        assert_eq!(report.published_frames, None);
        assert!(report.error.is_some());
        q.jobs[0].output = "retry.mp4".into();
        q.retry(0, root.path(), &Sequence::default())?;
        assert_eq!(q.jobs[0].status, MrqJobStatus::Pending);
        assert_eq!(q.jobs[0].last_report.as_ref(), Some(&report));
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu; verifies real headless reports and a rejected destination"]
    fn headless_mrq_reports_success_and_failed_preflight_without_touching_output() -> Result<()> {
        use crate::project::Project;
        let root = tempfile::tempdir()?;
        let project = Project::create(root.path(), "Job report")?;
        project.save()?;
        let dir = &project.root;
        let original = dir.join("occupied");
        std::fs::create_dir(&original)?;
        std::fs::write(original.join("keep.txt"), b"existing output")?;
        let queue_path = dir.join("reports.mrq.json");
        let item = MrqQueueItem {
            label: "Working PNG".into(),
            output: "frames".into(),
            format: ExportFormat::PngSequence,
            size: [96, 64],
            first: 7,
            last: 8,
            ..Default::default()
        };
        let blocked = MrqQueueItem {
            label: "Blocked PNG".into(),
            output: "occupied".into(),
            ..item.clone()
        };
        let later = MrqQueueItem {
            label: "Not attempted".into(),
            output: "later".into(),
            ..item.clone()
        };
        MrqQueueFile {
            version: 1,
            jobs: vec![item, blocked, later.clone()],
        }
        .save(&queue_path)?;
        assert!(run_headless_mrq(&queue_path, Some(dir), false).is_err());
        let q = MrqQueueFile::load(&queue_path)?;
        let complete = q.jobs[0]
            .last_report
            .as_ref()
            .context("missing success report")?;
        assert_eq!(
            (
                complete.status,
                complete.requested_frames,
                complete.rendered_frames,
                complete.published_frames
            ),
            (MrqJobStatus::Completed, Some(2), Some(2), Some(2))
        );
        assert!(
            complete.elapsed_ms.is_some()
                && !complete.adapter.is_empty()
                && !complete.backend.is_empty()
        );
        let output = Path::new(
            complete
                .output
                .as_deref()
                .context("missing published path")?,
        );
        assert_eq!(std::fs::read_dir(output)?.count(), 2);
        assert_eq!(
            image::image_dimensions(output.join("frame_0007.png"))?,
            (96, 64)
        );
        assert!(output.join("frame_0008.png").is_file());
        let failed = q.jobs[1]
            .last_report
            .as_ref()
            .context("missing failure report")?;
        assert_eq!(failed.status, MrqJobStatus::Failed);
        assert_eq!(failed.last_stage, Some(ExportPhase::Preparing));
        assert_eq!(
            (failed.rendered_frames, failed.published_frames),
            (Some(0), Some(0))
        );
        assert!(failed.error.as_ref().is_some_and(|e| e.contains("exists")));
        assert!(failed.requested_output.ends_with("occupied"));
        assert_eq!(
            std::fs::read(original.join("keep.txt"))?,
            b"existing output"
        );
        assert_eq!(q.jobs[2], later);
        Ok(())
    }
}
