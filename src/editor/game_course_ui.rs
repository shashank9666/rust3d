//! A staged form for the saved Main level's optional Play Course.
use super::*;
use crate::{
    game_course::{Challenge, Course, Interaction},
    project::Level,
};
use anyhow::{ensure, Result};

#[path = "game_logic_ui.rs"]
mod game_logic_ui;

#[path = "game_cutscenes_ui.rs"]
mod game_cutscenes_ui;

pub(super) struct MissionSetup {
    graph: game_logic_ui::GraphUi,
    show_shots: bool,
    confirm_cancel: bool,
    root: std::path::PathBuf,
    original: Option<Course>,
    draft: Course,
    inactive_challenge: Option<Challenge>,
    viewport: Option<(Vec3, Vec3)>,
    viewport_fov: f32,
    selected: Option<(String, Vec3)>,
    error: Option<String>,
}

fn interaction(center: Vec3, number: usize) -> Interaction {
    Interaction { center, radius: 1., objective: format!("Reach marker {number}"),
        prompt: format!("Interact with marker {number}") }
}

fn initial_challenge(course: &Course) -> Challenge {
    let start = course.spawn_eye - Vec3::Y * 1.6;
    Challenge {
        seconds: 30.,
        steps: [0.25, 0.65].into_iter().enumerate()
            .map(|(i, t)| interaction(start.lerp(course.goal, t), i + 1)).collect(),
        exit_prompt: "Use the exit".into(),
        focus_height: None,
        failed: "Time is up. Try again.".into(),
        success_motion: None,
        noise: None,
    }
}

fn starting_course(view: Option<(Vec3, Vec3)>) -> Course {
    let (eye, aim) = view.unwrap_or((Vec3::new(0., 1.6, 3.), Vec3::new(0., 1.6, 0.)));
    let flat = Vec3::new(aim.x - eye.x, 0., aim.z - eye.z);
    let forward = flat.try_normalize().unwrap_or(Vec3::NEG_Z);
    let goal = (eye - 1.6 * Vec3::Y + forward * 4.).clamp(Vec3::splat(-100_000.), Vec3::splat(100_000.));
    Course {
        logic: None,
        title: "New Mission".into(),
        objective: "Reach the goal".into(),
        success: "Mission complete".into(),
        spawn_eye: eye,
        spawn_look_at: aim,
        goal,
        goal_radius: 1.,
        challenge: None,
        movement: None,
        footstep_gain: None,
        intro_blend_seconds: None, intro_blend_control: None, intro: Vec::new(),
        outro: Vec::new(),
    }
}

fn viewport_spawn(view: OrbitCamera, config: ViewConfig) -> Option<(Vec3, Vec3)> {
    if config.projection != Projection::Perspective { return None; }
    let eye = view.eye();
    // Preserve the direction seen through the viewport, not its orbit distance.
    let aim = eye + (view.target - eye).try_normalize()? * 3.;
    [eye, aim].into_iter().all(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
        .then_some((eye, aim))
}

fn saved_selected_actor(project: &Project, selected: Option<&crate::project::Actor>) -> Option<(String, Vec3)> {
    let name = &selected?.name;
    let mut same = project.actors.iter().filter(|actor| &actor.name == name);
    let actor = same.next()?;
    same.next().is_none().then(|| (actor.name.clone(), actor.position))
}

impl Editor {
    pub(super) fn open_mission_setup(&mut self) {
        if self.mission_setup.is_some() { return; }
        let result = (|| -> Result<MissionSetup> {
            ensure!(self.project.level == Level::Main, "Open the saved Main level to set up a mission");
            let root = self.project.root.clone();
            ensure!(root.join(Project::MANIFEST).symlink_metadata().is_ok_and(|m| m.is_file()),
                "Save the Main level before opening Mission Setup");
            let original = Course::load(&root)?;
            let (camera, config) = self.displayed_view();
            let viewport = viewport_spawn(camera, config);
            let selected = if self.has_unsaved_changes() { None } else {
                let selection = self.selected_actor.and_then(|index| self.project.actors.get(index));
                saved_selected_actor(&self.project, selection)
            };
            let draft = original.clone().unwrap_or_else(|| starting_course(viewport));
            Ok(MissionSetup { root, original, draft, graph: Default::default(), show_shots: false, confirm_cancel: false, inactive_challenge: None,
                viewport, viewport_fov: config.fov_deg.clamp(5., 170.), selected, error: None })
        })();
        match result {
            Ok(setup) => {
                self.transport.pause();
                self.mission_setup = Some(setup);
            }
            Err(error) => self.status = (false, format!("Mission Setup: {error:#}")),
        }
    }

    pub(super) fn notify_mission_close(&mut self) {
        if let Some(setup) = &mut self.mission_setup {
            setup.error = Some("Save or cancel your game draft before exiting.".into());
        }
    }

    pub(super) fn open_game_logic(&mut self) {
        self.open_mission_setup();
        if let Some(setup) = &mut self.mission_setup {
            setup.show_shots = false;
            setup.graph.open = true;
            // A new game starts at walk height, not the elevated orbit camera.
            if setup.original.is_none() {
                setup.draft = starting_course(None);
            }
        }
    }

    pub(super) fn draw_mission_setup(&mut self, ctx: &egui::Context) {
        let Some(mut setup) = self.mission_setup.take() else { return; };
        if self.project.level != Level::Main || self.project.root != setup.root { return; }
        let mut action = None;
        let allow_play = !self.has_unsaved_changes();
        egui::Modal::new(egui::Id::new("mission-setup-modal")).show(ctx, |ui| {
            let max_width = if setup.graph.open { 1240. } else { 580. };
            ui.set_width((ctx.screen_rect().width() - 52.).clamp(300., max_width));
            ui.horizontal_wrapped(|ui| {
                ui.heading("Game");
                ui.separator();
                if ui.selectable_label(!setup.graph.open && !setup.show_shots, "Mission").clicked() {
                    setup.graph.open = false;
                    setup.show_shots = false;
                }
                let shots = ui.selectable_label(setup.show_shots, "Cutscenes");
                note_test_control(ui, "cutscenes-tab", &shots);
                if shots.clicked() { setup.graph.open = false; setup.show_shots = true; }
                let tab = ui.selectable_label(setup.graph.open, "Game Logic");
                note_test_control(ui, "logic-tab", &tab);
                if tab.clicked() { setup.graph.open = true; setup.show_shots = false; }
                ui.separator();
                ui.small("Main  /  play-course.json");
            });
            if let Some(error) = &setup.error {
                ui.colored_label(ERROR, error);
            }
            ui.separator();
            if setup.graph.open {
                let height = (ctx.screen_rect().height() - 232.).clamp(135., 680.);
                let previous = setup.error.as_ref().map(|_| setup.draft.logic.clone());
                setup.graph.show(ui, &mut setup.draft, setup.selected.as_ref().map(|p|p.1), height);
                if previous.is_some_and(|old| old != setup.draft.logic) { setup.error = None; }
            } else {
                egui::ScrollArea::vertical()
                    .id_salt(("mission-fields", setup.show_shots))
                    .max_height((ctx.screen_rect().height() - 196.).clamp(140., 570.))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if setup.show_shots { game_cutscenes_ui::draw(ui, &mut setup); }
                        else { mission_fields(ui, &mut setup); }
                    });
            }
            ui.separator();
            if setup.confirm_cancel {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Discard unsaved game changes?");
                    if ui.button("Discard changes").clicked() { action = Some(FormAction::Cancel); }
                    if ui.button("Keep editing").clicked() { setup.confirm_cancel = false; }
                });
                return;
            }
            ui.horizontal_wrapped(|ui| {
                if mission_button(ui, "cancel", "Cancel", true).clicked() {
                    let original = setup.original.as_ref();
                    let shots_changed = original.map_or(
                        !setup.draft.intro.is_empty() || !setup.draft.outro.is_empty(),
                        |c| c.intro != setup.draft.intro || c.outro != setup.draft.outro
                            || c.intro_blend_seconds != setup.draft.intro_blend_seconds
                            || c.intro_blend_control != setup.draft.intro_blend_control);
                    if shots_changed || setup.draft.logic.as_ref() != original.and_then(|c| c.logic.as_ref()) {
                        setup.confirm_cancel = true;
                    } else {
                        action = Some(FormAction::Cancel);
                    }
                }
                if mission_button(ui, "save", "Save", true).clicked() {
                    action = Some(FormAction::Save);
                }
                if mission_button(ui, "save-and-play", "Save & Play", allow_play)
                    .on_disabled_hover_text("Save Main before starting a mission from this form.").clicked()
                {
                    action = Some(FormAction::SaveAndPlay);
                }
            });
        });
        match action {
            Some(FormAction::Cancel) => (),
            Some(FormAction::Save | FormAction::SaveAndPlay) => {
                let play = action == Some(FormAction::SaveAndPlay);
                let result = (|| -> Result<()> {
                    if let Some(motion) = setup.draft.challenge.as_ref().and_then(|c| c.success_motion.as_ref()) {
                        ensure!(!self.has_unsaved_changes(), "Save Main before editing a mission with success motion");
                        ensure!(self.project.actors.iter().filter(|actor|
                            actor.visible && actor.scene.is_none() && actor.name == motion.actor
                        ).count() == 1, "Success motion needs one visible mesh named {}", motion.actor);
                    }
                    setup.draft.save_if_current(&setup.root, setup.original.as_ref())
                })();
                match result {
                    Ok(()) => {
                        self.status = (true, "Mission saved for Main".into());
                        if play { self.start_play_test(); }
                    }
                    Err(error) => {
                        setup.error = Some(format!("{error:#}"));
                        self.mission_setup = Some(setup);
                    }
                }
            }
            None => self.mission_setup = Some(setup),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormAction { Cancel, Save, SaveAndPlay }

fn mission_button(ui: &mut egui::Ui, id: &'static str, label: &str, enabled: bool) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    note_test_control(ui, id, &response);
    response
}

fn note_test_control(_ui: &egui::Ui, _id: &'static str, _response: &egui::Response) {
    #[cfg(test)]
    _ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("mission-setup", _id)), _response.rect));
}

fn text_field(ui: &mut egui::Ui, caption: &str, value: &mut String) {
    ui.horizontal(|ui| {
        let label = ui.label(caption);
        ui.add(egui::TextEdit::singleline(value).char_limit(96).desired_width(ui.available_width()))
            .labelled_by(label.id);
    });
}

fn xyz_field(ui: &mut egui::Ui, caption: &str, point: &mut Vec3) {
    ui.horizontal_wrapped(|ui| {
        ui.label(caption);
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let label = ui.label(axis);
            ui.add(egui::DragValue::new(&mut point[i]).speed(0.05).range(-100_000. ..=100_000.))
                .labelled_by(label.id);
        }
    });
}

fn actor_button(ui: &mut egui::Ui, test_id: &'static str, selected: Option<&(String, Vec3)>, point: &mut Vec3) {
    let response = mission_button(ui, test_id, "Use selected actor position", selected.is_some())
        .on_disabled_hover_text("Save Main and select an actor with a unique name before opening Mission Setup.");
    if let Some((name, position)) = selected {
        if response.on_hover_text(format!("Use {name}'s position from saved Main")).clicked() {
            *point = *position;
        }
        ui.small(format!("Saved actor: {name}"));
    }
}

fn mission_fields(ui: &mut egui::Ui, setup: &mut MissionSetup) {
    let draft = &mut setup.draft;
    ui.strong("Mission");
    text_field(ui, "Title", &mut draft.title);
    text_field(ui, "Objective", &mut draft.objective);
    text_field(ui, "Success message", &mut draft.success);
    ui.separator();
    ui.strong("Player Spawn");
    if mission_button(ui, "capture-viewport", "Use viewport position & aim", setup.viewport.is_some())
        .on_disabled_hover_text("Set up a perspective view before opening Mission Setup.").clicked()
    {
        if let Some((eye, aim)) = setup.viewport {
            draft.spawn_eye = eye;
            draft.spawn_look_at = aim;
        }
    }
    xyz_field(ui, "Eye (m)", &mut draft.spawn_eye);
    xyz_field(ui, "Look at (m)", &mut draft.spawn_look_at);
    ui.small("Aim the viewport before opening this dialog, or enter world coordinates here.");
    ui.separator();
    ui.strong("Goal");
    xyz_field(ui, "Center (m)", &mut draft.goal);
    actor_button(ui, "use-goal-actor", setup.selected.as_ref(), &mut draft.goal);
    let max_radius = if draft.challenge.is_some() { 3. } else { 30. };
    ui.horizontal(|ui| {
        let label = ui.label("Radius (m)");
        ui.add(egui::DragValue::new(&mut draft.goal_radius).speed(0.05).range(0.1..=max_radius))
            .labelled_by(label.id);
    });

    ui.separator();
    if draft.logic.is_some() {
        ui.colored_label(C::LIGHT_BLUE, "Game Logic controls completion. Goal is a placement reference only.");
        ui.small("Zone positions are copies. Edit them in Game Logic after moving spawn or goal.");
        return;
    }
    let mut timed = draft.challenge.is_some();
    let timed_response = ui.checkbox(&mut timed, "Timed ordered interactions");
    note_test_control(ui, "timed", &timed_response);
    if timed_response.changed() {
        if timed {
            let challenge = setup.inactive_challenge.take().unwrap_or_else(|| initial_challenge(draft));
            draft.challenge = Some(challenge);
            draft.goal_radius = draft.goal_radius.min(3.);
        } else {
            setup.inactive_challenge = draft.challenge.take();
        }
    }
    let Some(challenge) = &mut draft.challenge else {
        if setup.inactive_challenge.is_some() {
            ui.weak("Saving with timed interactions off removes its steps, noise and success motion. Turn it on to restore the draft.");
        } else {
            ui.weak("A simple mission completes on reaching the goal.");
        }
        return;
    };
    ui.small("Steps run in order. The countdown starts when the first step is completed. The goal is the final interaction.");
    ui.horizontal(|ui| {
        let label = ui.label("Countdown (s)");
        ui.add(egui::DragValue::new(&mut challenge.seconds).speed(0.2).range(2. ..=900.))
            .labelled_by(label.id);
    });
    let mut focused = challenge.focus_height.is_some();
    let toggle = ui.checkbox(&mut focused, "Require clear view and aim");
    note_test_control(ui, "interaction-focus", &toggle);
    if toggle.changed() { challenge.focus_height = focused.then_some(1.6); }
    if let Some(height) = &mut challenge.focus_height {
        ui.horizontal(|ui| {
            ui.label("Aim height above zone (m)");
            ui.add(egui::DragValue::new(height).speed(0.05).range(0.1..=3.));
        });
        ui.small("Look toward the active marker. Static colliders block interaction; place the aim point in open space.");
    }
    text_field(ui, "Exit prompt", &mut challenge.exit_prompt);
    text_field(ui, "Failure message", &mut challenge.failed);
    if challenge.noise.is_some() || challenge.success_motion.is_some() {
        ui.small("Existing noise and success motion are retained.");
    }

    let count = challenge.steps.len();
    let mut edit = None;
    for (i, step) in challenge.steps.iter_mut().enumerate() {
        ui.push_id(("mission-step", i), |ui| {
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Step {}", i + 1));
                    if ui.add_enabled(i > 0, egui::Button::new("Move up")).clicked() {
                        edit = Some((i, Some(i - 1)));
                    }
                    if ui.add_enabled(i + 1 < count, egui::Button::new("Move down")).clicked() {
                        edit = Some((i, Some(i + 1)));
                    }
                    if ui.button("Delete").clicked() { edit = Some((i, None)); }
                });
                text_field(ui, "Objective", &mut step.objective);
                text_field(ui, "Prompt", &mut step.prompt);
                xyz_field(ui, "Center (m)", &mut step.center);
                actor_button(ui, "use-step-actor", setup.selected.as_ref(), &mut step.center);
                ui.horizontal(|ui| {
                    let label = ui.label("Radius (m)");
                    ui.add(egui::DragValue::new(&mut step.radius).speed(0.05).range(0.2..=3.))
                        .labelled_by(label.id);
                });
            });
        });
    }
    if let Some((i, to)) = edit {
        if let Some(to) = to { challenge.steps.swap(i, to); } else { challenge.steps.remove(i); }
    }
    if ui.add_enabled(challenge.steps.len() < 16, egui::Button::new("Add step")).clicked() {
        let count = challenge.steps.len();
        challenge.steps.push(interaction(draft.goal, count + 1));
    }
    if !(2..=16).contains(&challenge.steps.len()) {
        ui.colored_label(ERROR, "A timed mission needs 2 to 16 ordered steps.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "native GPU test of Mission Setup save and Play Test entry"]
    fn mission_setup_saves_reopens_and_enters_play_test() -> Result<()> {
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let tmp = tempfile::tempdir()?;
        let mut project = Project::create(tmp.path(), "Mission Setup QA")?;
        let actor = project.place_scene_actor(crate::project::SceneActorKind::PointLight, Vec3::new(1., 0., -3.))?;
        project.save()?;
        let root = project.root.clone();
        let main_before = std::fs::read(root.join(Project::MANIFEST))?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.chrome.performance.override_percent = Some(25);
        app.chrome.performance.shadow_tier = 0;
        app.selected_actor = Some(actor);
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1380., 1000.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        let click = |app: &mut Editor, id: egui::Id| {
            let pos = ctx.data(|d| d.get_temp::<Rect>(id)).expect("Mission Setup control").center();
            for pressed in [true, false] {
                draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                }]);
            }
            for _ in 0..2 { draw(app, vec![]); }
        };
        let open = |app: &mut Editor| {
            for _ in 0..3 { draw(app, vec![]); }
            click(app, egui::Id::new("file-command-menu"));
            click(app, egui::Id::new("file-mission-setup"));
            assert!(app.mission_setup.is_some());
        };
        let action = |app: &mut Editor, id| {
            // An error or an expanded challenge can move the modal buttons.
            for _ in 0..2 { draw(app, vec![]); }
            click(app, egui::Id::new(("mission-setup", id)));
        };

        open(&mut app);
        action(&mut app, "cancel");
        assert!(!root.join(Course::FILE).exists());
        open(&mut app);
        {
            let setup = app.mission_setup.as_mut().unwrap();
            assert_eq!(setup.selected.as_ref().unwrap().1, Vec3::new(1., 0., -3.));
            setup.draft.title.clear();
        }
        action(&mut app, "save");
        assert!(app.mission_setup.as_ref().unwrap().error.is_some());
        assert!(!root.join(Course::FILE).exists());
        let view = app.mission_setup.as_ref().unwrap().viewport.unwrap();
        {
            let draft = &mut app.mission_setup.as_mut().unwrap().draft;
            draft.title = "Real save click".into();
            draft.spawn_eye = view.0 + 8. * Vec3::X;
            draft.spawn_look_at = view.1 + 8. * Vec3::X;
        }
        action(&mut app, "capture-viewport");
        assert_eq!(app.mission_setup.as_ref().unwrap().draft.spawn_eye, view.0);
        assert_eq!(app.mission_setup.as_ref().unwrap().draft.spawn_look_at, view.1);
        action(&mut app, "use-goal-actor");
        assert_eq!(app.mission_setup.as_ref().unwrap().draft.goal, Vec3::new(1., 0., -3.));
        action(&mut app, "timed");
        action(&mut app, "interaction-focus");
        assert_eq!(app.mission_setup.as_ref().unwrap().draft.challenge.as_ref().unwrap().steps.len(), 2);
        {
            let setup = app.mission_setup.as_mut().unwrap();
            setup.draft.goal_radius = 1.25;
            setup.draft.footstep_gain = Some(0.6);
            setup.draft.movement = Some(crate::game_course::Movement { walk_mps: 1.65, sprint_mps: 4. });
            setup.draft.challenge.as_mut().unwrap().noise = Some(crate::game_course::Noise {
                exposure_seconds: 2., recovery_per_second: 0.5, failure: "Heard you".into(),
            });
        }
        action(&mut app, "cutscenes-tab");
        action(&mut app, "add-intro");
        let setup = app.mission_setup.as_ref().unwrap();
        let captured = setup.viewport_fov;
        assert_eq!(setup.draft.intro[0].fov_deg, Some([captured; 2]));
        action(&mut app, "lens-intro");
        assert_eq!(app.mission_setup.as_ref().unwrap().draft.intro[0].fov_deg, None);
        action(&mut app, "lens-intro");
        let shot = &mut app.mission_setup.as_mut().unwrap().draft.intro[0];
        shot.fov_deg = Some([28.; 2]);
        shot.eye_to = view.0.lerp(view.1, 0.5);
        let end = shot.matching_end_fov().unwrap();
        action(&mut app, "match-lens");
        assert_eq!(app.mission_setup.as_ref().unwrap().draft.intro[0].fov_deg, Some([28., end]));
        action(&mut app, "blend-intro");
        action(&mut app, "curve-intro");
        action(&mut app, "add-outro");
        action(&mut app, "save");
        assert!(app.mission_setup.is_none());
        assert!(app.play_test.is_none());
        let saved = Course::load(&root)?.unwrap();
        assert_eq!(saved.title, "Real save click");
        assert_eq!(saved.intro[0].eye_from, view.0);
        assert_eq!(saved.intro[0].fov_deg, Some([28., end]));
        assert_eq!(saved.outro[0].fov_deg, Some([captured; 2]));
        assert_eq!(saved.outro[0].look_at, view.1);
        assert_eq!(saved.intro_blend_seconds, Some(0.75));
        assert!(saved.intro_blend_control.is_some());
        assert_eq!(saved.goal, Vec3::new(1., 0., -3.));
        assert_eq!(saved.goal_radius, 1.25);
        assert_eq!(saved.challenge.as_ref().unwrap().focus_height, Some(1.6));

        open(&mut app);
        app.mission_setup.as_mut().unwrap().draft.success = "Reopened and edited".into();
        action(&mut app, "save-and-play");
        assert!(app.mission_setup.is_none());
        assert!(app.play_test.is_some());
        let reopened = Course::load(&root)?.unwrap();
        assert_eq!(reopened.success, "Reopened and edited");
        assert_eq!(reopened.intro, saved.intro);
        assert!((27.99..=32.).contains(&app.gpu.fov_deg), "intro FOV {}", app.gpu.fov_deg);
        assert_eq!(reopened.intro_blend_control, saved.intro_blend_control);
        assert_eq!(reopened.outro, saved.outro);
        assert_eq!(reopened.intro_blend_seconds, saved.intro_blend_seconds);
        assert_eq!(reopened.footstep_gain, Some(0.6));
        assert_eq!(reopened.movement.unwrap().walk_mps, 1.65);
        assert_eq!(reopened.challenge.as_ref().unwrap().focus_height, Some(1.6));
        assert_eq!(reopened.challenge.unwrap().noise.unwrap().failure, "Heard you");
        assert_eq!(std::fs::read(root.join(Project::MANIFEST))?, main_before);
        Ok(())
    }
}
