//! Staged gameplay camera tracks. This tab edits the same Course as Play Test.
use super::*;
use crate::game_course::Shot;

pub(super) fn draw(ui: &mut egui::Ui, setup: &mut MissionSetup) {
    let draft = &mut setup.draft;
    let before = (
        draft.intro.clone(),
        draft.outro.clone(),
        draft.intro_blend_seconds,
        draft.intro_blend_control,
    );
    ui.small("Use the perspective view from when you opened Mission Setup, or edit coordinates in metres. Each shot eases toward its end while facing a fixed point.");
    let spawn = (draft.spawn_eye, draft.spawn_look_at);
    track(ui, true, &mut draft.intro, setup.viewport, spawn);
    if draft.intro.is_empty() {
        draft.intro_blend_seconds = None;
    } else {
        ui.horizontal_wrapped(|ui| {
            let mut on = draft.intro_blend_seconds.is_some();
            let response = ui.checkbox(&mut on, "Blend to player");
            note_test_control(ui, "blend-intro", &response);
            if response.changed() {
                draft.intro_blend_seconds = on.then_some(0.75);
            }
            if let Some(seconds) = &mut draft.intro_blend_seconds {
                ui.add(
                    egui::DragValue::new(seconds)
                        .speed(0.025)
                        .range(0.1..=5.)
                        .suffix(" s"),
                );
            }
        });
        if draft.intro_blend_seconds.is_some() {
            let mut curve = draft.intro_blend_control.is_some();
            let response = ui.checkbox(&mut curve, "Curve path to player");
            note_test_control(ui, "curve-intro", &response);
            if response.changed() {
                draft.intro_blend_control =
                    curve.then(|| draft.intro.last().unwrap().eye_to.lerp(spawn.0, 0.5) + Vec3::Y);
            }
            if let Some(point) = &mut draft.intro_blend_control {
                xyz_field(ui, "Curve control", point);
                ui.small("The camera bends toward this point. It need not pass through it.");
            }
            ui.small(
                "Adds time after the last shot. Blocked paths cut instead. Enter skips to control.",
            );
        }
    }
    if draft.intro_blend_seconds.is_none() {
        draft.intro_blend_control = None;
    }
    ui.separator();
    track(ui, false, &mut draft.outro, setup.viewport, spawn);
    if before.0 != draft.intro
        || before.1 != draft.outro
        || before.2 != draft.intro_blend_seconds
        || before.3 != draft.intro_blend_control
    {
        setup.error = None;
    }
}

fn track(
    ui: &mut egui::Ui,
    intro: bool,
    shots: &mut Vec<Shot>,
    view: Option<(Vec3, Vec3)>,
    spawn: (Vec3, Vec3),
) {
    let name = if intro { "Intro" } else { "Outro" };
    ui.push_id(name, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(name);
            let total: f32 = shots.iter().map(|shot| shot.seconds).sum();
            ui.label(format!("{}/8 shots · {total:.2} s", shots.len()));
            let id = if intro { "add-intro" } else { "add-outro" };
            if mission_button(ui, id, "+ From view", view.is_some() && shots.len() < 8)
                .on_disabled_hover_text("Use a perspective view and fewer than eight shots.")
                .clicked()
            {
                let (eye, look_at) = view.unwrap();
                shots.push(Shot {
                    eye_from: eye,
                    eye_to: eye,
                    look_at,
                    seconds: 2.,
                });
            }
            if ui
                .add_enabled(shots.len() < 8, egui::Button::new("+ From spawn"))
                .clicked()
            {
                shots.push(Shot {
                    eye_from: spawn.0,
                    eye_to: spawn.0,
                    look_at: spawn.1,
                    seconds: 2.,
                });
            }
        });
        let count = shots.len();
        let mut change = None;
        for (index, shot) in shots.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Shot {}", index + 1));
                    ui.add(
                        egui::DragValue::new(&mut shot.seconds)
                            .range(0.1..=15.)
                            .speed(0.05)
                            .suffix(" s"),
                    );
                    if ui.add_enabled(index > 0, egui::Button::new("Up")).clicked() {
                        change = Some((index, Some(index - 1)));
                    }
                    if ui
                        .add_enabled(index + 1 < count, egui::Button::new("Down"))
                        .clicked()
                    {
                        change = Some((index, Some(index + 1)));
                    }
                    if ui.button("Remove").clicked() {
                        change = Some((index, None));
                    }
                    if let Some((eye, aim)) = view {
                        if ui
                            .button("End at view")
                            .on_hover_text("Use the captured eye and aim for this shot.")
                            .clicked()
                        {
                            shot.eye_to = eye;
                            shot.look_at = aim;
                        }
                    }
                });
                xyz_field(ui, "From", &mut shot.eye_from);
                xyz_field(ui, "To", &mut shot.eye_to);
                xyz_field(ui, "Look at", &mut shot.look_at);
                if !shot.valid() {
                    ui.colored_label(
                        ERROR,
                        "Keep the aim point more than 10 cm from the whole camera path.",
                    );
                }
            });
        }
        if let Some((i, j)) = change {
            if let Some(j) = j {
                shots.swap(i, j);
            } else {
                shots.remove(i);
            }
        }
    });
}

#[cfg(test)]
#[test]
#[ignore = "native GPU; RUST3D_CUTSCENE_PANEL saves the real editor panel"]
fn cutscene_panel_native_capture() -> Result<()> {
    let gpu = crate::editor::tests::offscreen_gpu()?;
    let tmp = tempfile::tempdir()?;
    let project = Project::create(tmp.path(), "Camera handoff")?;
    project.save()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.chrome.performance.override_percent = Some(25);
    app.chrome.performance.shadow_tier = 0;
    app.open_mission_setup();
    let setup = app.mission_setup.as_mut().unwrap();
    setup.show_shots = true;
    setup.draft = starting_course(None);
    setup.draft.intro = vec![Shot {
        eye_from: Vec3::new(4., 3., 7.),
        eye_to: Vec3::new(1., 1.8, 4.),
        look_at: Vec3::new(0., 1.6, -3.),
        seconds: 2.5,
    }];
    setup.draft.intro_blend_seconds = Some(0.75);
    setup.draft.intro_blend_control = Some(Vec3::new(0.5, 2.7, 3.5));
    setup.draft.outro = vec![Shot {
        eye_from: Vec3::new(0., 1.6, 1.),
        eye_to: Vec3::new(-3., 3., 5.),
        look_at: Vec3::new(0., 1.6, -1.),
        seconds: 2.,
    }];
    setup.draft.validate()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let size = [768, 824];
    let mut textures = egui::TexturesDelta::default();
    let mut shapes = vec![];
    for _ in 0..5 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(size[0] as f32, size[1] as f32),
                )),
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
        textures.append(output.textures_delta);
        shapes = output.shapes;
    }
    for id in ["add-intro", "add-outro", "blend-intro", "save-and-play"] {
        let bounds = ctx
            .data(|data| data.get_temp::<Rect>(egui::Id::new(("mission-setup", id))))
            .unwrap();
        assert!(ctx.screen_rect().contains_rect(bounds));
    }
    if let Some(path) = std::env::var_os("RUST3D_CUTSCENE_PANEL") {
        crate::editor::tests::snapshot(&gpu, &ctx, shapes, textures, size, path)?;
    }
    Ok(())
}
