//! Load/cook HDRI data on a worker; the scene keeps only portable file settings.
use super::*;
use crate::environment_probe::{self as probe, Data, Resolved, Settings};
use std::{path::PathBuf, sync::{Arc, mpsc}};

type Prepared = anyhow::Result<(Settings, Arc<Data>)>;

struct Job {
    // An import changes the scene only after validation and cooking. A restore
    // must never overwrite settings edited while its worker was running.
    import: bool,
    asset: Option<String>,
    finished: mpsc::Receiver<Prepared>,
}

#[derive(Default)]
pub(super) struct EnvironmentProbeUi {
    scope: Option<(PathBuf, String)>,
    job: Option<Job>,
    loaded: Option<(String, Arc<Data>)>,
    failed_asset: Option<String>,
    issue: Option<String>,
}

impl EnvironmentProbeUi {
    fn request(
        &mut self, import: bool, asset: Option<String>, cx: &egui::Context,
        make: impl FnOnce() -> Prepared + Send + 'static,
    ) {
        let (tx, finished) = mpsc::channel();
        let cx = cx.clone();
        self.failed_asset = None;
        self.issue = None;
        if let Err(error) = std::thread::Builder::new().name("hdr-environment".into()).spawn(move || {
            let _ = tx.send(make());
            cx.request_repaint();
        }) {
            self.issue = Some(format!("Couldn't start HDRI preparation: {error}"));
            if !import { self.failed_asset = asset; }
            return;
        }
        self.job = Some(Job { import,asset,finished });
    }
}

impl Editor {
    pub(super) fn active_environment_probe(&self) -> Option<Resolved> {
        let settings = self.project.sequence.environment.as_ref()?;
        let (asset, data) = self.environment_probe_ui.loaded.as_ref()?;
        // A portable asset name alone can't identify different projects.
        let (root, level) = self.environment_probe_ui.scope.as_ref()?;
        if asset != &settings.asset || root != &self.project.root || level != self.project.level_name() {
            return None;
        }
        Some(Resolved { settings:settings.clone(),data:Arc::clone(data) })
    }

    /// Queue workers have no egui update loop to drive the asynchronous
    /// import path. Resolve the saved project asset once, on the MRQ thread.
    pub(super) fn prepare_headless_environment(&mut self) -> anyhow::Result<()> {
        use anyhow::Context;
        let Some(settings) = self.project.sequence.environment.as_ref() else { return Ok(()); };
        if self.active_environment_probe().is_some() { return Ok(()); }
        let data = settings.resolve(&self.project.root)
            .and_then(|path| Data::load(&path))
            .with_context(|| format!("Load saved HDRI {} for movie export", settings.asset))?;
        self.environment_probe_ui = EnvironmentProbeUi {
            scope: Some((self.project.root.clone(), self.project.level_name().to_owned())),
            loaded: Some((settings.asset.clone(), data)),
            ..Default::default()
        };
        Ok(())
    }

    pub(super) fn tick_environment_probe(&mut self, cx:&egui::Context) {
        let ui = &mut self.environment_probe_ui;
        if !ui.scope.as_ref().is_some_and(|(root,level)| root == &self.project.root && level == self.project.level_name()) {
            *ui = EnvironmentProbeUi { scope:Some((self.project.root.clone(),self.project.level_name().to_owned())),..Default::default() };
        }
        let current = self.project.sequence.environment.as_ref().map(|s| s.asset.as_str());
        if ui.job.as_ref().is_some_and(|job| !job.import && job.asset.as_deref() != current) {
            ui.job = None; // the previous output would be stale
        }
        let completion = ui.job.as_ref().and_then(|job| match job.finished.try_recv() {
            Ok(prepared) => Some(prepared),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("HDRI preparation worker stopped"))),
            Err(mpsc::TryRecvError::Empty) => None,
        });
        if let Some(prepared) = completion {
            let job = ui.job.take().unwrap();
            match prepared {
                Ok((settings,data)) => {
                    ui.loaded = Some((settings.asset.clone(),data));
                    ui.issue = None;
                    ui.failed_asset = None;
                    if job.import {
                        let before = self.history_snapshot();
                        self.project.sequence.environment = Some(settings);
                        self.dirty = true;
                        self.record_edit("Import HDRI",before);
                    }
                }
                Err(error) => {
                    let message = format!("HDRI: {error:#}");
                    ui.issue = Some(message.clone());
                    if !job.import { ui.failed_asset = job.asset; }
                    self.status = (false,message);
                }
            }
        }
        let ui = &mut self.environment_probe_ui;
        let Some(settings) = self.project.sequence.environment.as_ref() else { return; };
        if ui.job.is_some() || ui.loaded.as_ref().is_some_and(|(name,_)| name==&settings.asset)
            || ui.failed_asset.as_ref() == Some(&settings.asset) {
            return;
        }
        let root = self.project.root.clone();
        let settings = settings.clone();
        ui.request(false,Some(settings.asset.clone()),cx,move || {
            let data = Data::load(&settings.resolve(&root)?)?;
            Ok((settings,data))
        });
    }

    pub(super) fn environment_probe_controls(&mut self, ui:&mut egui::Ui) {
        egui::CollapsingHeader::new("HDRI Lighting").show(ui, |ui| {
            let busy = self.environment_probe_ui.job.is_some();
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy,egui::Button::new("Import HDRI…"))
                    .on_hover_text("Copy a linear 2:1 Radiance .hdr into this project").clicked() {
                    if let Some(source) = rfd::FileDialog::new().add_filter("Radiance HDR", &["hdr"]).pick_file() {
                        let root = self.project.root.clone();
                        self.environment_probe_ui.request(true,None,ui.ctx(),move || probe::import(&root,&source));
                    }
                }
                if ui.add_enabled(!busy && self.project.sequence.environment.is_some(),egui::Button::new("Remove")).clicked() {
                    let before = self.history_snapshot();
                    self.project.sequence.environment = None;
                    self.environment_probe_ui.issue = None;
                    self.dirty = true;
                    self.record_edit("Remove HDRI",before);
                }
            });
            if let Some(loaded) = self.project.sequence.environment.clone() {
                let mut edited = loaded.clone();
                ui.add(egui::Label::new(&loaded.label).truncate()).on_hover_text(&loaded.label);
                let strength = ui.horizontal(|ui| {
                    ui.label("Intensity");
                    ui.add(egui::DragValue::new(&mut edited.strength).speed(0.02).range(0. ..=64.).suffix("×"))
                }).inner;
                let rotation = ui.horizontal(|ui| {
                    ui.label("Yaw");
                    ui.add(egui::DragValue::new(&mut edited.yaw_degrees).speed(0.3).range(-360. ..=360.).suffix("°"))
                }).inner;
                ui.checkbox(&mut edited.background,"Show HDRI background");
                if loaded != edited {
                    let before = self.history_snapshot();
                    self.project.sequence.environment = Some(edited);
                    self.dirty = true;
                    let merge = [strength,rotation].into_iter().any(|r| r.changed() && r.dragged() && !r.drag_started());
                    self.record_probe_edit(before,merge);
                }
            }
            if self.environment_probe_ui.job.is_some() {
                ui.horizontal(|ui| { ui.spinner(); ui.label("Preparing lighting and reflections"); });
            }
            if let Some(issue) = &self.environment_probe_ui.issue { ui.weak(issue); }
            ui.weak("Replaces the analytic sky fill; scene lights and fog stay independent.");
        });
    }
}
