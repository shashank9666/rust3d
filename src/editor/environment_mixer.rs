//! Author environment actors in one place, without duplicating scene settings.
use super::*;
use crate::project::{SceneActorKind, OUTDOOR_ACTORS};

#[derive(Default)]
pub(super) struct EnvironmentMixer {
    pub(super) open: bool,
    selected: Option<SceneActorKind>,
}

impl Editor {
    pub(super) fn environment_mixer_window(&mut self, ctx: &egui::Context) {
        if !self.environment_mixer.open { return; }
        let mut open = true;
        egui::Window::new("Environment Light Mixer")
            .open(&mut open).default_width(442.).default_height(390.)
            .default_pos([32., 146.]).resizable(true).show(ctx, |ui| {
            ui.weak("Edit scene actors directly. Missing lights can be created without resetting existing settings.");
            let setup = ui.add_enabled(OUTDOOR_ACTORS.into_iter()
                .any(|(kind, _)| self.project.outdoor_role(kind).is_none()),
                egui::Button::new("Add Missing Environment Actors"));
            #[cfg(test)]
            record(ui, "test-env-add-missing", &setup);
            if setup.clicked() { self.mixer_create(None); }
            ui.separator();
            self.season_controls(ui);
            self.weather_controls(ui);
            self.environment_probe_controls(ui);
            ui.separator();
            for (kind, label) in OUTDOOR_ACTORS {
                let active = self.project.outdoor_role(kind);
                let mut select = false;
                let mut add = false;
                let mut visibility = None;
                ui.push_id(label, |ui| ui.horizontal(|ui| {
                    let title = if kind == SceneActorKind::DirectionalLight { "Atmosphere Sun Light" } else { kind.label() };
                    let item = ui.selectable_label(self.environment_mixer.selected == Some(kind), title);
                    #[cfg(test)]
                    record(ui, match kind {
                        SceneActorKind::HeightFog => "test-env-select-fog",
                        SceneActorKind::DirectionalLight => "test-env-select-sun",
                        _ => label,
                    }, &item);
                    if item.clicked() { select = true; }
                    if let Some(index) = active {
                        let actor = &self.project.actors[index];
                        let mut show = actor.visible;
                        let visible = ui.checkbox(&mut show, "Visible");
                        #[cfg(test)]
                        if kind == SceneActorKind::HeightFog { record(ui, "test-env-fog-visible", &visible); }
                        if visible.changed() { visibility = Some((index, show)); }
                        if ui.small_button("Locate").on_hover_text(&actor.name).clicked() {
                            self.select_actor(index);
                            self.reveal_outliner = Some(index);
                        }
                    } else {
                        add = ui.small_button("Create").clicked();
                    }
                }));
                if select { self.environment_mixer.selected = Some(kind); }
                if add { self.mixer_create(Some(kind)); }
                if let Some((index, visible)) = visibility {
                    let before = self.history_snapshot();
                    self.project.actors[index].visible = visible;
                    self.dirty = true;
                    self.record_edit("Set Environment Visibility", before);
                    ctx.request_repaint();
                }
            }
            if let Some(kind) = self.environment_mixer.selected {
                if let Some(index) = self.project.outdoor_role(kind) {
                    egui::ScrollArea::vertical().max_height(290.).show(ui, |ui| {
                        let actor = &self.project.actors[index];
                        let mut scene = actor.scene.expect("outdoor role is a scene actor");
                        let mut rotation = actor.rotation;
                        let mut position = actor.position;
                        let mut changed = false;
                        ui.push_id(index, |ui| {
                            if kind == SceneActorKind::DirectionalLight {
                                ui.horizontal(|ui| {
                                    changed |= ui.add(egui::DragValue::new(&mut rotation.x)
                                        .prefix("Pitch ").suffix("°").speed(0.25).range(-180. ..=180.)).changed();
                                    changed |= ui.add(egui::DragValue::new(&mut rotation.y)
                                        .prefix("Yaw ").suffix("°").speed(0.25).range(-360. ..=360.)).changed();
                                });
                            } else if kind == SceneActorKind::HeightFog {
                                let height = ui.add(egui::DragValue::new(&mut position.y)
                                    .prefix("Fog Height ").suffix(" m").speed(0.1).range(-1000. ..=1000.));
                                #[cfg(test)]
                                record(ui, "test-env-fog-height", &height);
                                changed |= height.changed();
                            }
                            changed |= self.scene_actor_properties(ui, index, &mut scene);
                        });
                        if changed {
                            let before = self.history_snapshot();
                            let actor = &mut self.project.actors[index];
                            actor.scene = Some(scene);
                            actor.rotation = rotation;
                            actor.position = position;
                            self.dirty = true;
                            self.record_edit("Edit Environment Actor", before);
                            ctx.request_repaint();
                        }
                    });
                }
            }
        });
        self.environment_mixer.open = open;
    }

    pub(super) fn mixer_create(&mut self, role: Option<SceneActorKind>) {
        let before = self.history_snapshot();
        let count = self.project.actors.len();
        let result = if let Some(kind) = role {
            self.project.add_outdoor_role(kind).map(|_| ())
        } else {
            self.project.add_outdoor_lighting()
        };
        if let Err(error) = result {
            self.status = (false, format!("{error:#}"));
            return;
        }
        if self.project.actors.len() > count {
            for asset in &self.project.assets[self.meshes.len()..] {
                self.meshes.push(self.gpu.upload(&asset.mesh));
            }
            self.environment_mixer.selected = role.or(Some(SceneActorKind::DirectionalLight));
            self.record_edit("Create Environment Actors", before);
            self.dirty = true;
            self.status = (true, "Missing environment actors added without resetting the scene".into());
        }
    }
}

#[cfg(test)]
fn record(ui: &egui::Ui, label: &str, item: &egui::Response) {
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(label), item.rect));
}

use crate::weather::{Conditions, Mode as WeatherMode};

impl Editor {
    pub(super) fn tick_weather(&mut self, ctx: &egui::Context) {
        let weather = self.project.sequence.weather;
        let preview_manual = weather.mode == WeatherMode::Manual
            && !self.show_sequencer
            && (weather.start.rain_intensity > 0. || weather.start.lightning > 0.);
        self.weather_live_seconds = if weather.mode == WeatherMode::Live || preview_manual {
            let now = ctx.input(|i| i.time);
            let origin = self.weather_epoch.get_or_insert(now);
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
            Some((now - *origin).max(0.) as f32)
        } else {
            self.weather_epoch = None;
            None
        };
    }

    fn season_controls(&mut self, ui: &mut egui::Ui) {
        use crate::season::Season;
        let current = self.project.sequence.season;
        let mut selected = current;
        ui.push_id("season-controls", |ui| {
            ui.horizontal(|ui| {
                ui.label("Season");
                let picker = egui::ComboBox::from_id_salt("season-preset")
                    .selected_text(current.label())
                    .show_ui(ui, |ui| {
                        for preset in Season::ALL {
                            let item = ui.selectable_value(&mut selected, preset, preset.label());
                            #[cfg(test)]
                            record(ui, &format!("test-season-{}", preset.label()), &item);
                            #[cfg(not(test))]
                            let _ = item;
                        }
                    });
                #[cfg(test)]
                record(ui, "test-season-picker", &picker.response);
                #[cfg(not(test))]
                let _ = picker;
            });
            ui.weak(selected.description()).on_hover_text(
                "Season changes the look of Landscape and compatible foliage, not Weather, lights, or geometry.",
            );
        });
        if selected != current {
            let before = self.history_snapshot();
            self.project.sequence.season = selected;
            self.dirty = true;
            self.record_edit("Change Season", before);
            ui.ctx().request_repaint();
        }
    }

    fn weather_controls(&mut self, ui: &mut egui::Ui) {
        let old = self.project.sequence.weather;
        let mut settings = old;
        let mut gesture = None;
        let row = egui::CollapsingHeader::new("Weather").show(ui, |ui| {
            let options = egui::ComboBox::from_id_salt("weather-mode")
                .selected_text(settings.mode.label())
                .show_ui(ui, |ui| {
                    for mode in WeatherMode::ALL {
                        let option = ui.selectable_value(&mut settings.mode, mode, mode.label());
                        #[cfg(test)]
                        if mode == WeatherMode::Manual {
                            record(ui, "test-weather-manual", &option);
                        }
                        #[cfg(not(test))]
                        let _ = option;
                    }
                });
            #[cfg(test)]
            record(ui, "test-weather-mode", &options.response);
            #[cfg(not(test))]
            let _ = options;
            if settings.mode == WeatherMode::Off {
                ui.weak("Cloud, fog and sunlight follow their scene actors.");
                return;
            }
            let available = [SceneActorKind::VolumetricCloud, SceneActorKind::HeightFog, SceneActorKind::DirectionalLight]
                .into_iter().all(|kind| self.project.outdoor_role(kind).is_some_and(|i| self.project.actors[i].visible));
            if !available {
                ui.weak("Weather needs visible Clouds, Height Fog and an Atmosphere Sun Light. Use Add Missing Environment Actors above.");
            }
            if settings.mode == WeatherMode::Live {
                ui.weak("Preview uses elapsed time. Exports use the timeline for repeatable results.");
                if ui.small_button("Restart live cycle").clicked() {
                    self.weather_epoch = None;
                }
            } else if settings.mode == WeatherMode::Timeline {
                ui.weak("Play or scrub Sequencer to move through the transition.");
            }
            conditions_controls(ui, if settings.mode.dynamic() { "Start" } else { "Manual settings" }, &mut settings.start, &mut gesture);
            if settings.mode.dynamic() {
                conditions_controls(ui, "Target", &mut settings.target, &mut gesture);
                weather_drag(ui, "Transition time", &mut settings.transition_seconds, 1. ..=3600., " s", 0.5, &mut gesture);
                ui.checkbox(&mut settings.loop_transition, "Loop back to start");
            }
            ui.separator();
            ui.strong("Ground Contact");
            weather_drag(ui, "Ground height", &mut settings.ground_height_m, -100_000. ..=100_000., " m", 0.05, &mut gesture);
            let splash = ui.checkbox(&mut settings.ground_splashes, "Rain impacts on this plane")
                .on_hover_text("A flat outdoor receiver plane. Does not collide with roofs or uneven terrain.");
            #[cfg(test)]
            record(ui, "test-weather-splashes", &splash);
            #[cfg(not(test))]
            let _ = splash;
            weather_drag(ui, "Wind speed", &mut settings.wind_speed, 0. ..=80., " m/s", 0.1, &mut gesture);
            weather_drag(ui, "Wind heading", &mut settings.wind_heading, 0. ..=360., "°", 1., &mut gesture);
        });
        #[cfg(test)]
        record(ui, "test-weather-header", &row.header_response);
        #[cfg(not(test))]
        let _ = row;
        if settings != old && settings.valid() {
            let before = self.history_snapshot();
            if settings.mode != old.mode {
                self.weather_epoch = None;
            }
            self.project.sequence.weather = settings;
            self.dirty = true;
            let merge = gesture.is_some_and(|key| ui.ctx().data(|d| d.get_temp::<bool>(key).unwrap_or(false)));
            let recorded = self.record_weather_edit(before, merge);
            if let Some(key) = gesture {
                ui.ctx().data_mut(|d| d.insert_temp(key, recorded));
            }
            ui.ctx().request_repaint();
        }
    }
}

fn conditions_controls(ui: &mut egui::Ui, label: &str, c: &mut Conditions, gesture: &mut Option<egui::Id>) {
    ui.push_id(label, |ui| {
        ui.strong(label);
        ui.horizontal_wrapped(|ui| {
            for (name, preset) in Conditions::PRESETS {
                let button = ui.small_button(name);
                #[cfg(test)]
                if label == "Manual settings" && name == "Thunderstorm" {
                    record(ui, "test-weather-thunderstorm", &button);
                }
                if button.clicked() { *c = preset; }
            }
        });
        weather_drag(ui, "Cloud coverage", &mut c.cloud_cover, 0. ..=1., "", 0.01, gesture);
        weather_drag(ui, "Fog density", &mut c.fog_density, 0. ..=0.15, "", 0.0005, gesture);
        weather_drag(ui, "Rain intensity", &mut c.rain_intensity, 0. ..=1., "", 0.01, gesture);
        weather_drag(ui, "Ground wetness", &mut c.wetness, 0. ..=1., "", 0.01, gesture);
        weather_drag(ui, "Raindrop size", &mut c.rain_drop_size, 0.5..=2., "x", 0.01, gesture);
        weather_drag(ui, "Lightning strength", &mut c.lightning, 0. ..=1., "", 0.01, gesture);
        weather_drag(ui, "Sunlight multiplier", &mut c.sunlight, 0. ..=1., "×", 0.01, gesture);
    });
}

fn weather_drag(
    ui: &mut egui::Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>,
    suffix: &str, speed: f64, gesture: &mut Option<egui::Id>,
) {
    ui.push_id(label, |ui| ui.horizontal(|ui| {
        ui.label(label);
        let r = ui.add(egui::DragValue::new(value).range(range).suffix(suffix).speed(speed).max_decimals(4));
        let id = r.id.with("weather-edit-gesture");
        if r.drag_started() || !r.dragged() {
            ui.ctx().data_mut(|d| d.remove::<bool>(id));
        }
        if r.changed() && r.dragged() { *gesture = Some(id); }
    }));
}

#[cfg(test)]
#[test]
#[ignore = "requires a wgpu adapter for an actual editor window workflow"]
fn weather_mixer_changes_manual_conditions_and_reopens_without_overwriting_actors() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Weather")?;
    project.add_outdoor_lighting()?;
    let fog = project.outdoor_role(SceneActorKind::HeightFog).unwrap();
    let authored = project.actors[fog].scene;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    app.environment_mixer.open = true;
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440., 900.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, id| {
        for _ in 0..5 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).expect(id).center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    click(&mut app, "test-weather-header");
    click(&mut app, "test-weather-mode");
    click(&mut app, "test-weather-manual");
    click(&mut app, "test-weather-thunderstorm");
    let expected = app.project.sequence.weather;
    assert_eq!(expected.mode, WeatherMode::Manual);
    assert_eq!(expected.start, Conditions::PRESETS[5].1);
    assert_eq!(app.project.actors[fog].scene, authored);
    app.run_command(&ctx, commands::Action::Undo);
    assert_ne!(app.project.sequence.weather.start, expected.start);
    app.run_command(&ctx, commands::Action::Redo);
    assert_eq!(app.project.sequence.weather, expected);
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.sequence.weather, expected);
    assert_eq!(reopened.actors[fog].scene, authored);
    click(&mut app, "test-weather-splashes");
    assert!(app.project.sequence.weather.ground_splashes);
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert!(reopened.sequence.weather.ground_splashes);
    assert_eq!(reopened.sequence.weather.start.wetness, expected.start.wetness);
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires a wgpu adapter for the Environment Light Mixer workflow"]
fn season_mixer_preset_is_editable_undoable_and_saved() -> anyhow::Result<()> {
    use crate::season::Season;
    let gpu = super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Season controls")?;
    project.sequence.weather.mode = WeatherMode::Timeline;
    project.sequence.weather.start = Conditions::PRESETS[5].1;
    let weather = project.sequence.weather;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    app.environment_mixer.open = true;
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440., 900.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let click = |app: &mut Editor, id| {
        for _ in 0..4 {
            draw(app, vec![]);
        }
        let pos = ctx
            .data(|data| data.get_temp::<Rect>(egui::Id::new(id)))
            .expect(id)
            .center();
        for pressed in [true, false] {
            draw(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    };
    click(&mut app, "test-season-picker");
    click(&mut app, "test-season-Autumn");
    assert_eq!(app.project.sequence.season, Season::Autumn);
    assert_eq!(app.project.sequence.weather, weather);
    app.run_command(&ctx, commands::Action::Undo);
    assert_eq!(app.project.sequence.season, Season::Off);
    app.run_command(&ctx, commands::Action::Redo);
    assert_eq!(app.project.sequence.season, Season::Autumn);
    click(&mut app, "test-season-picker");
    click(&mut app, "test-season-Winter");
    assert_eq!(app.project.sequence.season, Season::Winter);
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.sequence.season, Season::Winter);
    assert_eq!(reopened.sequence.weather, weather);
    Ok(())
}
