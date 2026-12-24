use super::*;
use crate::{audio::Dialogue, mouth::{Keys, Shape, rhubarb}};
use anyhow::{ensure, Context, Result};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Default)]
pub(in crate::editor) struct LipSync {
    program: Option<PathBuf>,
    lane: usize,
    recognizer: rhubarb::Recognizer,
    job: Option<Job>,
}

struct Job {
    root: PathBuf,
    actor: usize,
    actor_signature: Vec<u8>,
    lane: usize,
    clip: Dialogue,
    fps: u32,
    last: u32,
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Keys>>,
}
impl Drop for Job {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Relaxed); }
}

impl Editor {
    pub(in crate::editor) fn lip_sync_controls(&mut self, ui: &mut egui::Ui, actor: usize) {
        let panel = ui.collapsing("Automatic Lip Sync (Rhubarb)", |ui| {
            if self.lip_sync.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Analyzing WAV locally...");
                    if ui.small_button("Cancel").clicked() {
                        if let Some(job) = &self.lip_sync.job {
                            // Keep the job until the worker has reaped its child.
                            job.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                });
                return;
            }
            let lanes = self.project.sequence.audio_sections()
                .map(|(lane, clip)| (lane, clip.label.clone())).collect::<Vec<_>>();
            if lanes.is_empty() {
                ui.weak("Import a speech WAV in Sequencer Audio first.");
                return;
            }
            if !lanes.iter().any(|(lane, _)| *lane == self.lip_sync.lane) {
                self.lip_sync.lane = lanes[0].0;
            }
            let label = lanes.iter().find(|(lane, _)| *lane == self.lip_sync.lane).unwrap().1.as_str();
            egui::ComboBox::from_id_salt(("lip-sync-audio", actor))
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (lane, name) in &lanes {
                        ui.selectable_value(&mut self.lip_sync.lane, *lane, format!("{lane}: {name}"));
                    }
                });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.lip_sync.recognizer, rhubarb::Recognizer::English, "English words");
                ui.selectable_value(&mut self.lip_sync.recognizer, rhubarb::Recognizer::Phonetic, "Phonetic");
            });
            ui.weak("English words uses PocketSphinx. Phonetic is experimental for other languages.");

            #[cfg(target_os = "windows")]
            if ui.button("Locate Rhubarb executable...").clicked() {
                if let Some(program) = rfd::FileDialog::new().add_filter("Rhubarb executable", &["exe"]).pick_file() {
                    match rhubarb::program_path(&program) {
                        Ok(_) => self.lip_sync.program = Some(program),
                        Err(error) => self.status = (false, format!("Lip sync: {error:#}")),
                    }
                }
            }
            let program = self.lip_sync.program.clone().or_else(|| std::env::var_os("RUST3D_RHUBARB").map(PathBuf::from));
            if program.is_none() {
                ui.hyperlink_to("Get the official Rhubarb release", "https://github.com/DanielSWolf/rhubarb-lip-sync/releases");
                ui.weak("Install Rhubarb separately. Set RUST3D_RHUBARB to its absolute path before launching Rust3D.");
            }
            let generate = ui.add_enabled(program.is_some(), egui::Button::new("Generate editable mouth keys"));
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-lip-sync-generate"), generate.rect));
            if generate.clicked() {
                let program = program.expect("generation requires an explicit executable");
                self.status = match self.start_lip_sync(actor, self.lip_sync.lane, program, self.lip_sync.recognizer) {
                    Ok(()) => (true, "Analyzing speech locally with Rhubarb...".into()),
                    Err(error) => (false, format!("Lip sync: {error:#}")),
                };
            }
        });
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-lip-sync-panel"), panel.header_response.rect));
        #[cfg(not(test))]
        let _ = panel;
    }

    fn start_lip_sync(&mut self, actor: usize, lane: usize, program: PathBuf, recognizer: rhubarb::Recognizer) -> Result<()> {
        ensure!(self.lip_sync.job.is_none(), "Lip sync analysis is already running");
        let item = self.project.actors.get(actor).context("Select an actor for lip sync")?;
        ensure!(self.project.assets.get(item.asset).and_then(|asset| asset.mesh.rig.as_ref())
            .is_some_and(|rig| rig.supports_mouth(Shape::Rest)), "Select a rig with VRM mouth presets");
        let clip = self.project.sequence.audio_sections().find(|(index, _)| *index == lane)
            .context("Import a speech WAV first")?.1.clone();
        let fps = self.project.sequence.fps;
        let last = self.project.sequence.last_frame();
        let span = rhubarb::timeline_span(&clip, fps, last)?;
        ensure!(item.mouth_keys.range(span).next().is_none(),
            "Clear existing mouth keys in the WAV range first; lip sync never replaces them");
        let actor_signature = serde_json::to_vec(item).context("Cannot snapshot the lip-sync target")?;
        let root = self.project.root.clone();
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_token = cancel.clone();
        let worker_root = root.clone();
        let worker_clip = clip.clone();
        std::thread::Builder::new().name("rhubarb-lip-sync".into()).spawn(move || {
            let result = rhubarb::analyze(&program, &worker_root, &worker_clip, fps, last, recognizer, &worker_token);
            let _ = tx.send(result);
        })?;
        self.lip_sync.job = Some(Job { root, actor, actor_signature, clip, lane, fps, last, cancel, result });
        Ok(())
    }

    pub(in crate::editor) fn poll_lip_sync(&mut self, ctx: &egui::Context) {
        let Some(job) = self.lip_sync.job.as_ref() else { return; };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(75));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("Rhubarb worker stopped")),
        };
        let job = self.lip_sync.job.take().unwrap();
        ctx.request_repaint();
        if job.cancel.load(Ordering::Relaxed) {
            self.status = (true, "Lip sync cancelled; mouth keys were not changed".into());
            return;
        }
        self.status = match result.and_then(|keys| self.apply_recognized_mouth_keys(&job, keys)) {
            Ok(count) => (true, format!("Rhubarb added {count} editable mouth keys. Review the dialogue timing.")),
            Err(error) => (false, format!("Lip sync: {error:#}")),
        };
    }

    fn apply_recognized_mouth_keys(&mut self, job: &Job, keys: Keys) -> Result<usize> {
        let sequence = &self.project.sequence;
        ensure!(self.project.root == job.root && sequence.fps == job.fps && sequence.last_frame() == job.last
            && sequence.audio_sections().any(|(lane, clip)| lane == job.lane && *clip == job.clip),
            "Project or audio timing changed; analyze again");
        let item = self.project.actors.get(job.actor).context("Lip-sync target was removed")?;
        ensure!(serde_json::to_vec(item)? == job.actor_signature, "Target actor changed; analyze again");
        let rig = self.project.assets.get(item.asset).and_then(|asset| asset.mesh.rig.as_ref())
            .context("Mouth rig is no longer available")?;
        let span = rhubarb::timeline_span(&job.clip, job.fps, job.last)?;
        ensure!(item.mouth_keys.range(span.clone()).next().is_none()
            && keys.keys().all(|frame| span.contains(frame)), "Existing keys or a changed timing range prevent import");
        for &shape in keys.values() {
            ensure!(rig.supports_mouth(shape), "This avatar has no {} mouth preset; no keys added", shape.label());
        }
        let count = keys.len();
        let before = self.history_snapshot();
        self.project.actors[job.actor].mouth_keys.extend(keys);
        self.transport.pause();
        self.dirty = true;
        self.record_edit("Generate mouth keys with Rhubarb", before);
        Ok(count)
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires native wgpu, an installed Rhubarb executable, and an existing speech WAV"]
fn rhubarb_native_mouth_menu_keys_undo_and_reopen() -> Result<()> {
    use crate::project::Project;
    let program = PathBuf::from(std::env::var_os("RUST3D_RHUBARB").context("Set RUST3D_RHUBARB")?);
    let wav = PathBuf::from(std::env::var_os("RUST3D_RHUBARB_TEST_WAV").context("Set RUST3D_RHUBARB_TEST_WAV")?);
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let avatar = dir.path().join("vowels.vrm");
    crate::mouth::test_avatar(&avatar)?;
    let bytes = std::fs::read(&avatar)?;
    let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
    let mut metadata: serde_json::Value = serde_json::from_slice(&glb.json)?;
    for (name, weight) in [("ih", 0.8), ("ou", 0.6), ("ee", 0.4), ("oh", 0.2)] {
        metadata["extensions"]["VRMC_vrm"]["expressions"]["preset"][name] = serde_json::json!({
            "morphTargetBinds": [{ "node": 0, "index": 0, "weight": weight }]
        });
    }
    glb.json = serde_json::to_vec(&metadata)?.into();
    std::fs::write(&avatar, glb.to_vec()?)?;
    let mut project = Project::open(dir.path())?;
    let asset = project.import(&avatar)?;
    let actor = project.place(asset)?;
    let clip = Dialogue::import(&project.root, &wav, 19)?;
    let end = clip.end_frame(project.sequence.fps);
    project.sequence.set_duration(end + 25, &project.actors)?;
    project.sequence.audio_layers.push(clip);
    project.actors[actor].mouth_keys.insert(5, Shape::Rest);
    project.actors[actor].mouth_keys.insert(end + 20, Shape::Rest);
    let original = project.actors[actor].mouth_keys.clone();
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.lip_sync.program = Some(program.clone());
    let ctx = egui::Context::default();
    theme(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(820., 600.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.mouth_keys_menu(ui, actor, 0));
            app.poll_lip_sync(ctx);
        });
    };
    let click = |app: &mut Editor, name: &str| {
        for _ in 0..2 { draw(app, vec![]); }
        let position = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name))).unwrap().center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(position), egui::Event::PointerButton {
                pos: position, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    click(&mut app, "test-lip-sync-panel");
    click(&mut app, "test-lip-sync-generate");
    assert!(app.lip_sync.job.is_some(), "{}", app.status.1);
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    while app.lip_sync.job.is_some() && std::time::Instant::now() < deadline {
        draw(&mut app, vec![]);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(app.lip_sync.job.is_none() && app.status.0, "{}", app.status.1);
    let keyed = app.project.actors[actor].mouth_keys.clone();
    assert!(keyed.len() > original.len() + 3);
    assert_eq!(keyed[&end], Shape::Rest);
    for (frame, shape) in &original { assert_eq!(&keyed[frame], shape); }
    let vowels: Vec<_> = Shape::VOWELS.into_iter().filter(|shape| keyed.values().any(|k| k == shape)).collect();
    assert!(vowels.len() > 1);
    ensure!(app.start_lip_sync(actor, 1, program, rhubarb::Recognizer::English).is_err(),
        "must refuse second generation over existing keys");
    app.run_command(&ctx, crate::editor::commands::Action::Undo);
    assert_eq!(app.project.actors[actor].mouth_keys, original);
    app.run_command(&ctx, crate::editor::commands::Action::Redo);
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.actors[actor].mouth_keys, keyed);
    Ok(())
}
