use super::Editor;
use eframe::egui;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Autosave {
    next: Option<Instant>,
    owns_copy: bool,
}

impl Editor {
    pub(crate) fn resume_recovery(&mut self) {
        self.dirty = true;
        self.autosave.owns_copy = true;
        self.status = (
            true,
            "Recovered autosave. Save Project to keep these changes.".into(),
        );
    }

    pub(super) fn tick_autosave(&mut self, ctx: &egui::Context, now: Instant) {
        if !self.dirty {
            self.autosave.next = None;
            return;
        }
        let next = self.autosave.next.get_or_insert(now + INTERVAL);
        if now >= *next {
            if self.gizmo_active() || self.exit_prompt || self.project_prompt.is_some() {
                ctx.request_repaint_after(Duration::from_secs(1));
                return;
            }
            *self.autosave.next.as_mut().unwrap() = now + INTERVAL;
            match self.project.save_recovery() {
                Ok(true) => {
                    self.autosave.owns_copy = true;
                    self.status = (true, "Autosaved recovery copy".into());
                }
                Ok(false) => {}
                Err(error) => self.status = (false, format!("Autosave failed: {error:#}")),
            }
        }
        ctx.request_repaint_after(self.autosave.next.unwrap().saturating_duration_since(now));
    }

    pub(super) fn finish_autosave(&mut self, manual_save: bool) {
        self.autosave.next = None;
        if manual_save || self.autosave.owns_copy {
            if let Err(error) = self.project.clear_recovery() {
                self.status = (
                    false,
                    format!("Could not clear the autosave copy: {error:#}"),
                );
            } else {
                self.autosave.owns_copy = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::tests::offscreen_gpu,
        project::{Project, SceneActorKind},
        viewport::Viewport,
    };
    use glam::Vec3;

    #[test]
    #[ignore = "native wgpu adapter required"]
    fn autosave_cadence_preserves_manual_save_and_clears_on_save_or_discard() -> anyhow::Result<()>
    {
        let gpu = offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("Autosave");
        let project = Project::create(dir.path(), "Autosave")?;
        let ctx = egui::Context::default();
        let now = Instant::now();
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;

        // A clean scene stays clean; timing starts with the first unsaved edit.
        app.tick_autosave(&ctx, now);
        app.tick_autosave(&ctx, now + INTERVAL);
        assert!(!Project::recovery_available(&root));
        app.project
            .place_scene_actor(SceneActorKind::Camera, Vec3::ZERO)?;
        app.dirty = true;
        app.tick_autosave(&ctx, now + INTERVAL);
        app.tick_autosave(&ctx, now + INTERVAL * 2 - Duration::from_secs(1));
        assert!(!Project::recovery_available(&root));
        app.tick_autosave(&ctx, now + INTERVAL * 2);
        assert!(Project::recovery_available(&root));
        assert!(app.dirty, "autosave is not a manual save");
        assert_eq!(Project::open_existing(&root)?.actors.len(), 0);
        assert_eq!(Project::open_recovery(&root)?.actors.len(), 1);

        app.project
            .place_scene_actor(SceneActorKind::Empty, Vec3::X)?;
        app.tick_autosave(&ctx, now + INTERVAL * 3);
        assert_eq!(Project::open_recovery(&root)?.actors.len(), 2);
        app.finish_autosave(false);
        assert!(!Project::recovery_available(&root));
        assert_eq!(Project::open_existing(&root)?.actors.len(), 0);

        app.tick_autosave(&ctx, now + INTERVAL * 4);
        app.tick_autosave(&ctx, now + INTERVAL * 5);
        assert!(Project::recovery_available(&root));
        assert!(app.save());
        assert!(!Project::recovery_available(&root));
        assert_eq!(Project::open_existing(&root)?.actors.len(), 2);
        Ok(())
    }
}
