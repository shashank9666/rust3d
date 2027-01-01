//! Packaged games reuse Play Test simulation and rendering without the editor UI.
use super::{Editor, Viewport};
use crate::project::{Level, Project};
use anyhow::{ensure, Context as _, Result};
use std::path::Path;

pub(crate) struct StandaloneGame {
    editor: Editor,
}

impl StandaloneGame {
    #[cfg(all(test, windows))]
    pub(super) fn test_editor(&mut self) -> &mut Editor { &mut self.editor }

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
            ensure!(!self.has_unsaved_changes(), "Save the project before exporting a game");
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
fn standalone_pause_quit_closes_instead_of_opening_editor() -> Result<()> {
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
    game.editor.chrome.performance.override_percent = Some(25);
    game.editor.chrome.performance.shadow_tier = 0;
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
    let closed = |output: &egui::FullOutput| output.viewport_output.values().any(|out|
        out.commands.iter().any(|cmd| matches!(cmd, egui::ViewportCommand::Close)));
    assert!(!closed(&result), "Escape pauses, it must not close the game");
    assert!(game.editor.play_test.is_some());
    for _ in 0..2 {
        let _ = ctx.run(input(Vec::new()), |ctx| game.editor.draw_play_session(ctx, true));
    }
    let position = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("play-control", "stop-paused")))).unwrap().center();
    let click = |pressed| vec![Event::PointerMoved(position), Event::PointerButton {
        pos: position, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
    }];
    let _ = ctx.run(input(click(true)), |ctx| game.editor.draw_play_session(ctx, true));
    let result = ctx.run(input(click(false)), |ctx| game.editor.draw_play_session(ctx, true));
    assert!(closed(&result));
    assert!(game.editor.play_test.is_none());
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "native GPU; same saved course and handoff in the standalone player"]
fn standalone_intro_blends_and_allows_skip() -> Result<()> {
    use crate::game_course::Phase;
    use eframe::egui::{self, Event, Key, Modifiers, Pos2, Rect, Vec2};
    let root = tempfile::tempdir()?;
    Project::open(root.path())?.save()?;
    std::fs::write(root.path().join("play-course.json"), br#"{
        "title":"Handoff","objective":"Find exit","success":"Escaped",
        "spawn_eye":[0,1.6,3],"spawn_look_at":[0,1.6,0],
        "goal":[0,0,-8],"goal_radius":0.5,
        "intro":[{"eye_from":[3,1.6,3],"eye_to":[3,1.6,3],"look_at":[3,1.6,0],"seconds":0.1}],
        "intro_blend_seconds":0.4
    }"#)?;
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let mut game = StandaloneGame::open(&gpu, root.path())?;
    game.editor.chrome.performance.override_percent = Some(25);
    game.editor.chrome.performance.shadow_tier = 0;
    let ctx = egui::Context::default();
    super::theme(&ctx);
    let draw = |game: &mut StandaloneGame, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 400.))),
            predicted_dt: 0.05, events, ..Default::default()
        }, |ctx| game.editor.draw_play_session(ctx, true));
    };
    let mut saw_blend = false;
    for _ in 0..40 {
        draw(&mut game, vec![]);
        let run = game.editor.graph_test_run();
        let x = run.view_camera(run.course.spawn()).eye().x;
        if (0.2..2.8).contains(&x) {
            assert_eq!(run.phase, Phase::Intro);
            saw_blend = true;
            break;
        }
    }
    assert!(saw_blend);
    draw(&mut game, vec![Event::Key {
        key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
    }]);
    let run = game.editor.graph_test_run();
    assert_eq!(run.phase, Phase::Playing);
    assert_eq!(run.view_camera(run.course.spawn()), run.course.spawn());
    Ok(())
}
