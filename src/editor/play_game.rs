//! Packaged games reuse Play Test simulation and rendering without the editor UI.
use super::{Editor, Viewport};
use crate::project::{Level, Project};
use anyhow::{ensure, Context as _, Result};
use std::path::Path;

pub(crate) struct StandaloneGame {
    editor: Editor,
}

impl StandaloneGame {
    pub(crate) fn open(gpu: &egui_wgpu::RenderState, root: &Path) -> Result<Self> {
        ensure!(crate::game_course::Course::load(Project::workspace_path(root))?.is_some(),
            "This project has no play-course.json");
        let project = Project::open_existing(root)?;
        let mut editor = Editor::from_project(Viewport::new(gpu), project)?;
        editor.start_play_test();
        ensure!(editor.play_test.is_some(), "{}", editor.status.1);
        Ok(Self { editor })
    }
}

impl eframe::App for StandaloneGame {
    fn update(&mut self, context: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        self.editor.draw_play_session(context, true);
    }
}

impl Editor {
    pub(super) fn choose_windows_game_export(&mut self) {
        let verify = || -> Result<()> {
            ensure!(cfg!(windows), "Export Windows Game requires a Windows Rust3D build");
            ensure!(!self.dirty, "Save the project before exporting a game");
            ensure!(matches!(self.project.level, Level::Main),
                "Switch to the saved Main level before exporting a game");
            ensure!(crate::game_course::Course::load(&self.project.root)?.is_some(),
                "The Main level needs a play-course.json. See documentation/play-test.md.");
            Ok(())
        };
        if let Err(error) = verify() {
            self.status = (false, format!("Game export: {error:#}"));
            return;
        }
        let Some(parent) = rfd::FileDialog::new()
            .set_title("Choose where to create the Windows game folder")
            .pick_folder() else { return; };
        let result = (|| {
            let exe = std::env::current_exe().context("Find this Windows build of Rust3D")?;
            let destination = parent.join(format!("{} - Windows Game", self.project.name()));
            crate::play_package::export_windows_game(&self.project.root, &exe, &destination)
        })();
        self.status = match result {
            Ok(launcher) => (true, format!("Windows game exported: {}", launcher.display())),
            Err(error) => (false, format!("Game export: {error:#}")),
        };
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires native wgpu; validates the editor-free player entry"]
fn standalone_game_renders_and_escape_closes_instead_of_opening_editor() -> Result<()> {
    use eframe::egui::{self, Event, Key, Modifiers, Pos2, Rect, Vec2};
    let root = tempfile::tempdir()?;
    let project = Project::open(root.path())?;
    project.save()?;
    std::fs::write(root.path().join("play-course.json"), br#"{
        "title":"Standalone check","objective":"Find exit","success":"Escaped",
        "spawn_eye":[0,1.6,3],"spawn_look_at":[0,1.6,0],
        "goal":[0,0,-8],"goal_radius":0.5
    }"#)?;
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let mut game = StandaloneGame::open(&gpu, root.path())?;
    let ctx = egui::Context::default();
    super::theme(&ctx);
    let input = |events| egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 400.))),
        events, ..Default::default()
    };
    let result = ctx.run(input(Vec::new()), |ctx| game.editor.draw_play_session(ctx, true));
    assert!(!result.shapes.is_empty(), "The launcher should draw the standalone viewport and HUD");
    assert!(game.editor.play_test.is_some());
    let escape = Event::Key {
        key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
    };
    let result = ctx.run(input(vec![escape]), |ctx| game.editor.draw_play_session(ctx, true));
    assert!(result.viewport_output.values().any(|out|
        out.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::Close))));
    assert!(game.editor.play_test.is_none());
    Ok(())
}
