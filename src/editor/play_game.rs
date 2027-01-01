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
        "intro":[{"eye_from":[3,1.6,3],"eye_to":[3,1.6,3],"look_at":[3,1.6,0],"seconds":0.1,"fov_deg":[64,25]}],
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
            let fov = game.editor.gpu.fov_deg;
            let scale = |deg: f32| (deg.to_radians() * 0.5).tan().recip();
            let expected = scale(45.) + (scale(25.) - scale(45.)) * x / 3.;
            assert!((scale(fov) - expected).abs() < 1e-4, "unexpected lens at {x}: {fov}");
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
    assert_eq!(game.editor.gpu.fov_deg, 45.);
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "native GPU; RUST3D_LENS_SCENES points to sponza.glb and playset.glb"]
fn standalone_lens_frames_change_and_recover_on_cut() -> Result<()> {
    use eframe::egui::{self, Pos2, Rect, Vec2};
    use serde_json::json;
    let scenes = std::path::PathBuf::from(std::env::var_os("RUST3D_LENS_SCENES").context("Missing GLBs")?);
    let gpu = crate::editor::tests::offscreen_gpu()?;
    eprintln!("Shot lens adapter: {:?}", gpu.adapter.get_info());
    for (name, eye, target, tight) in [
        ("sponza", [-6.8, 5.8, 0.4], [2., 4.2, 0.], 23.),
        ("playset", [-0.006, 1.12, 2.2], [0., 0.032, 0.], 15.),
    ] {
        let tmp = tempfile::tempdir()?;
        let mut project = Project::create(tmp.path(), "Lens test")?;
        let asset = project.import(&scenes.join(format!("{name}.glb")))?;
        project.place(asset)?;
        project.save()?;
        let root = project.root.clone();
        drop(project);
        let wide = json!({"eye_from":eye,"eye_to":eye,"look_at":target,"seconds":0.25});
        let mut close = wide.clone();
        close["fov_deg"] = json!([tight,tight]);
        let course = json!({
            "title":"Lens", "objective":"Exit", "success":"Done",
            "spawn_eye":[0,1.6,30],"spawn_look_at":[0,1.6,0],
            "goal":[0,0,20],"goal_radius":0.5, "intro":[wide,close,wide]
        });
        std::fs::write(root.join("play-course.json"), serde_json::to_vec(&course)?)?;
        let mut game = StandaloneGame::open(&gpu, &root)?;
        game.editor.chrome.performance.override_percent = Some(100);
        game.editor.chrome.performance.shadow_tier = 0;
        game.editor.chrome.performance.msaa4 = true;
        let ctx = egui::Context::default();
        super::theme(&ctx);
        let mut shots = Vec::new();
        for frame in 0..14 {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 432.))),
                time: Some(f64::from(frame) * 0.05), predicted_dt: 0.05, ..Default::default()
            }, |ctx| game.editor.draw_play_session(ctx, true));
            if !matches!(frame, 2 | 7 | 12) { continue; }
            let view = &mut game.editor.gpu;
            assert_eq!(view.fov_deg, if frame == 7 { tight as f32 } else { 45. });
            let size = view.drawable_extent();
            let mut rgba = Vec::new();
            view.read_rgba(size, &mut None, &mut rgba)?;
            if let Some(out) = std::env::var_os("RUST3D_LENS_OUT") {
                let file = Path::new(&out).join(format!("{name}-{frame}.png"));
                image::save_buffer(file, &rgba, size[0], size[1], image::ColorType::Rgba8)?;
            }
            shots.push((size, rgba));
        }
        assert!(shots[0] == shots[2], "Did not restore inherited framing in {name}");
        assert_eq!(shots[0].0, shots[1].0);
        let pixels = shots[0].1.chunks_exact(4).zip(shots[1].1.chunks_exact(4))
            .filter(|(a,b)| a[..3] != b[..3]).count();
        eprintln!("{name} {:?}: {pixels} pixels changed; restored frame identical", shots[0].0);
        assert!(pixels > shots[0].1.len() / 400, "{name}: lens had no visible effect");
    }
    Ok(())
}
