//! Main editor chrome. Controls operate on real scene / sequence state; no PIE or plugin placeholders.
use super::*;

const STRIP: C = C::from_rgb(21, 21, 21);
const TAB: C = C::from_rgb(37, 37, 37);
const COLUMN: C = C::from_rgb(46, 46, 46);
const ACCENT: C = C::from_rgb(38, 175, 233);

#[derive(Default)]
pub(super) struct Workspace {
    pub(super) world: bool,
    collapsed: bool,
    outliner_fraction: Option<f32>,
    pub(super) log_open: bool,
    last: Option<(bool, String)>,
    pub(super) log: std::collections::VecDeque<(bool, String)>,
}

fn strip(ui: &mut egui::Ui, color: C, height: f32, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(color)
        .inner_margin(egui::Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::left_to_right(egui::Align::Center),
                f,
            );
        });
}

fn icon_action(ui: &mut egui::Ui, icon: Icon, text: &str, enabled: bool) -> egui::Response {
    let r = ui
        .add_enabled(
            enabled,
            egui::Button::new("")
                .min_size(egui::vec2(28., 25.))
                .frame(false),
        )
        .on_hover_text(text);
    paint_glyph(
        ui.painter(),
        Rect::from_center_size(r.rect.center(), Vec2::splat(17.)),
        icon,
        if enabled { TEXT } else { DIM },
    );
    r
}

// Do not depend on fonts containing icon code points on Windows.
fn pict_menu<R>(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    color: C,
    f: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    illustrated_menu(ui, label, |p, rect| paint_glyph(p, rect, icon, color), f)
}

fn illustrated_menu<R>(
    ui: &mut egui::Ui,
    label: &str,
    paint_icon: impl FnOnce(&egui::Painter, Rect),
    f: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let r = ui.menu_button(format!("     {label}    "), f);
    let rect = r.response.rect;
    paint_icon(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.left() + 9., rect.center().y),
            Vec2::splat(12.),
        ),
    );
    triangle(
        ui,
        egui::pos2(rect.right() - 6., rect.center().y),
        false,
        DIM,
    );
    r
}
fn triangle(ui: &egui::Ui, center: Pos2, closed: bool, color: C) {
    let points = if closed {
        [(-2., -3.5), (2., 0.), (-2., 3.5)]
    } else {
        [(-3.5, -2.), (3.5, -2.), (0., 2.)]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        points
            .into_iter()
            .map(|(x, y)| center + egui::vec2(x, y))
            .collect(),
        color,
        Stroke::NONE,
    ));
}
fn tab(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(if selected { TEXT } else { DIM }))
            .corner_radius(3.)
            .fill(if selected { TAB } else { STRIP })
            .min_size(egui::vec2(82., 22.)),
    )
}

impl Editor {
    pub(super) fn additional_menus(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Tools", |ui| {
            if ui.button("Editor Preferences…").clicked() {
                self.open_preferences();
                ui.close_menu();
            }
            if ui.button("Output Log").clicked() {
                self.chrome.log_open = true;
                ui.close_menu();
            }
        });
        self.build_lighting_menu(ui);
        ui.add_enabled(false, egui::Button::new("Platforms").frame(false))
            .on_disabled_hover_text("Platform packaging is not supported.");
        ui.menu_button("Select", |ui| {
            if ui
                .add_enabled(
                    self.selected_actor.is_some(),
                    egui::Button::new("Deselect Actor"),
                )
                .clicked()
            {
                self.selected_actor = None;
                self.pose_draft = None;
                ui.close_menu();
            }
            if ui
                .add_enabled(
                    !self.project.actors.is_empty(),
                    egui::Button::new("Next Actor"),
                )
                .clicked()
            {
                self.select_actor(
                    self.selected_actor
                        .map_or(0, |i| (i + 1) % self.project.actors.len()),
                );
                ui.close_menu();
            }
        });
        ui.menu_button("Actor", |ui| {
            ui.add_enabled_ui(self.selected_actor.is_some(), |ui| {
                if ui.button("Frame Selected     F").clicked() {
                    self.frame_selected();
                    ui.close_menu();
                }
                if ui.button("Duplicate").clicked() {
                    self.duplicate_selected();
                    ui.close_menu();
                }
                if ui.button("Delete").clicked() {
                    self.remove_selected();
                    ui.close_menu();
                }
            });
        });
        ui.menu_button("Help", |ui| {
            ui.strong("Viewport Controls");
            ui.label("Left drag: orbit");
            ui.label("Right or middle drag: pan");
            ui.label("Wheel: zoom");
            ui.label("Q / W / E / R: Select / Move / Rotate / Scale");
            ui.label("F: frame selected actor");
            ui.separator();
            ui.label(concat!("Rust Engine 5  ", env!("CARGO_PKG_VERSION")));
        });
    }

    pub(super) fn select_actor(&mut self, i: usize) {
        if self.selected_actor != Some(i) {
            self.pose_draft = None;
        }
        self.selected_actor = Some(i);
        self.selected_asset = self.project.actors[i]
            .scene
            .is_none()
            .then_some(self.project.actors[i].asset);
        self.chrome.world = false;
    }

    pub(super) fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("toolbar")
            .frame(egui::Frame::new().fill(STRIP))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                strip(ui, STRIP, 22., |ui| {
                    glyph(ui, Icon::Mesh, 20., TEXT);
                    egui::menu::bar(ui, |ui| {
                        self.editor_menus(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(self.project.name()).color(DIM))
                                    .truncate(),
                            );
                        });
                    });
                });
                strip(ui, STRIP, 24., |ui| {
                    ui.add_space(16.);
                    if icon_action(ui, Icon::Folder, "Project Browser", true).clicked() {
                        self.leave_for(Page::Recent);
                    }
                    egui::Frame::new()
                        .fill(TAB)
                        .corner_radius(3.)
                        .inner_margin(egui::Margin::symmetric(9, 2))
                        .show(ui, |ui| {
                            glyph(ui, Icon::Scene, 14., C::from_rgb(230, 171, 77));
                            ui.label(RichText::new(truncate(&self.project.name(), 25)).size(13.));
                            ui.add_space(14.);
                        });
                });
                strip(ui, TOOL, 37., |ui| {
                    if icon_action(ui, Icon::Save, "Save Project (Ctrl+S)", true).clicked() {
                        self.save();
                    }
                    if icon_action(ui, Icon::Folder, "Browse project assets", true).clicked() {
                        self.toggle_drawer();
                    }
                    ui.separator();
                    let mode = self.modes.active;
                    let r = illustrated_menu(
                        ui,
                        &format!("{} Mode", mode.name()),
                        |p, r| mode.paint_icon(p, r, TEXT),
                        |ui| self.mode_menu_contents(ui),
                    )
                    .response
                    .on_hover_text("Change editor mode (Shift+1–9)");
                    record(ui, "test-mode-menu", &r);
                    ui.separator();
                    let open_before = self.add_menu.popup_open_last;
                    let r = pict_menu(ui, Icon::Add, "", C::LIGHT_GREEN, |ui| {
                        self.add_menu_popup(ui, !open_before);
                    });
                    self.add_menu.popup_open_last = r.inner.is_some();
                    let r = r.response.on_hover_text("Add Content or Place Actors");
                    record(ui, "test-workspace-add", &r);
                    if icon_action(ui, Icon::Slate, "Toggle Sequencer", true).clicked() {
                        self.toggle_sequencer();
                    }
                    ui.separator();
                    let play = ui
                        .button(
                            RichText::new(if self.transport.playing { "Ⅱ" } else { "▶" })
                                .color(C::from_rgb(138, 195, 78)),
                        )
                        .on_hover_text("Play / pause animation");
                    record(ui, "test-workspace-play", &play);
                    if play.clicked() {
                        self.show_sequencer = true;
                        if !self.transport.playing
                            && self.transport.frame() >= crate::sequence::LAST_FRAME
                        {
                            self.transport.seek(0);
                        }
                        self.transport.playing = !self.transport.playing;
                        self.pose_draft = None;
                    }
                    if ui
                        .small_button("■")
                        .on_hover_text("Stop animation and return to frame 0")
                        .clicked()
                    {
                        self.transport.seek(0);
                        self.pose_draft = None;
                    }
                    ui.separator();
                    if icon_action(
                        ui,
                        Icon::Focus,
                        "Frame Selected (F)",
                        self.selected_actor.is_some(),
                    )
                    .clicked()
                    {
                        self.frame_selected();
                    }
                });
            });
    }

    pub(super) fn viewport_tools(&mut self, ui: &mut egui::Ui) {
        let before = self.settings.clone();
        strip(ui, STRIP, 30., |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (mode, icon, name, key) in gizmo::Mode::TOOLS {
                let active = self.gizmo.mode == mode;
                let r = ui
                    .add(
                        egui::Button::new("")
                            .min_size(egui::vec2(24., 24.))
                            .corner_radius(3.)
                            .fill(if active { TAB } else { C::TRANSPARENT }),
                    )
                    .on_hover_text(format!("{name} ({})", key.name()));
                paint_glyph(
                    ui.painter(),
                    Rect::from_center_size(r.rect.center(), Vec2::splat(15.)),
                    icon,
                    if active { ACCENT } else { TEXT },
                );
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("test-gizmo-mode", key.name())), r.rect)
                });
                if r.clicked() {
                    self.gizmo.mode = mode;
                }
            }
            if ui.available_width() > 360. {
                ui.separator();
                snap_menu(
                    ui,
                    Icon::Move,
                    "Translation",
                    &mut self.settings.translation_snap,
                    &mut self.settings.translation_step,
                    &[1., 5., 10., 50., 100.],
                    "",
                );
                snap_menu(
                    ui,
                    Icon::Rotate,
                    "Rotation",
                    &mut self.settings.rotation_snap,
                    &mut self.settings.rotation_step,
                    &[1., 5., 10., 15., 45., 90.],
                    "°",
                );
                snap_menu(
                    ui,
                    Icon::Scale,
                    "Scale",
                    &mut self.settings.scale_snap,
                    &mut self.settings.scale_step,
                    &[0.1, 0.25, 0.5, 1., 2.],
                    "",
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let _show = pict_menu(ui, Icon::Eye, "Show", TEXT, |ui| {
                    let mut grid = self.settings.show_grid.unwrap_or(!self.project.outdoor);
                    let control = ui.checkbox(&mut grid, "Grid");
                    #[cfg(test)]
                    record(ui, "test-viewport-show-grid", &control);
                    if control.changed() {
                        self.settings.show_grid = Some(grid);
                        ui.close_menu();
                    }
                });
                #[cfg(test)]
                record(ui, "test-viewport-show", &_show.response);
                pict_menu(
                    ui,
                    Icon::Light,
                    if self.gpu.unlit { "Unlit" } else { "Lit" },
                    TEXT,
                    |ui| {
                        for (unlit, label) in [(false, "Lit"), (true, "Unlit")] {
                            if ui
                                .selectable_label(self.gpu.unlit == unlit, label)
                                .clicked()
                            {
                                self.gpu.unlit = unlit;
                                ui.close_menu();
                            }
                        }
                    },
                );
                let r = pict_menu(ui, Icon::Move, &self.camera_speed_label(), TEXT, |ui| {
                    self.camera_speed_popup(ui)
                })
                .response
                .on_hover_text("Camera Speed");
                record(ui, "test-camera-speed-menu", &r);
                let r = pict_menu(ui, Icon::Camera, self.camera_view_label(), TEXT, |ui| {
                    self.camera_view_popup(ui)
                })
                .response
                .on_hover_text("Camera and projection controls");
                record(ui, "test-camera-view-menu", &r);
            });
        });
        self.show_camera_preferences(ui.ctx());
        if self.settings != before {
            if let Err(err) = self
                .settings
                .save(&self.project.root.join("editor-preferences.json"))
            {
                self.settings = before;
                self.status = (false, format!("Viewport settings not saved: {err:#}"));
            }
        }
    }

    pub(super) fn sidebars(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("scene_inspector")
            .default_width((ctx.screen_rect().width() * 0.275).clamp(235., 560.))
            .width_range(210. ..=600.)
            .frame(egui::Frame::new().fill(TAB).inner_margin(egui::Margin {
                left: 3,
                right: 2,
                top: 2,
                bottom: 0,
            }))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                let region_height = ui.available_height();
                strip(ui, STRIP, 25., |ui| {
                    glyph(ui, Icon::Scene, 14., DIM);
                    ui.label("Outliner");
                });
                strip(ui, TAB, 31., |ui| {
                    glyph(ui, Icon::Search, 15., DIM);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.actors_search)
                            .hint_text("Search…")
                            .desired_width(ui.available_width() - 4.)
                            .margin(egui::vec2(7., 2.)),
                    );
                });
                let label_col = (ui.available_width() * 0.67).max(110.);
                strip(ui, COLUMN, 23., |ui| {
                    ui.set_min_height(20.);
                    ui.add_space(2.);
                    glyph(ui, Icon::Eye, 14., DIM);
                    ui.separator();
                    ui.label("Item Label");
                    ui.add_space((label_col - 94.).max(0.));
                    ui.label("Type");
                });
                let filter = self.actors_search.trim().to_lowercase();
                let split = self
                    .chrome
                    .outliner_fraction
                    .unwrap_or(if self.project.outdoor { 0.66 } else { 0.43 });
                let height =
                    (region_height * split - 105.).clamp(55., (region_height - 169.).max(55.));
                egui::Frame::new().fill(C::from_gray(26)).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("outliner_rows")
                        .max_height(height)
                        .min_scrolled_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let r = ui.horizontal(|ui| {
                                let fold = ui.add(
                                    egui::Button::new("")
                                        .min_size(egui::vec2(16., 17.))
                                        .frame(false),
                                );
                                triangle(ui, fold.rect.center(), self.chrome.collapsed, DIM);
                                if fold.clicked() {
                                    self.chrome.collapsed = !self.chrome.collapsed;
                                }
                                glyph(ui, Icon::Scene, 13., DIM);
                                let txt = format!("{} (Editor)", self.project.name());
                                ui.add_sized(
                                    [label_col - 58., 19.],
                                    egui::Label::new(txt).halign(egui::Align::LEFT).truncate(),
                                );
                                ui.label(RichText::new("World").color(DIM));
                            });
                            r.response.on_hover_text("Current scene");
                            if !self.chrome.collapsed || !filter.is_empty() {
                                let mut select = None;
                                for (i, a) in self.project.actors.iter_mut().enumerate() {
                                    if !a.name.to_lowercase().contains(&filter) {
                                        continue;
                                    }
                                    let fill = if self.selected_actor == Some(i) {
                                        C::from_rgb(27, 72, 112)
                                    } else if i % 2 == 0 {
                                        C::from_gray(30)
                                    } else {
                                        C::from_gray(24)
                                    };
                                    egui::Frame::new().fill(fill).show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let eye = ui
                                                .add(
                                                    egui::Button::new("")
                                                        .min_size(egui::vec2(16., 17.))
                                                        .frame(false),
                                                )
                                                .on_hover_text("Toggle actor visibility");
                                            paint_glyph(
                                                ui.painter(),
                                                Rect::from_center_size(
                                                    eye.rect.center(),
                                                    Vec2::splat(13.),
                                                ),
                                                if a.visible { Icon::Eye } else { Icon::Hidden },
                                                DIM,
                                            );
                                            if eye.clicked() {
                                                a.visible = !a.visible;
                                                self.dirty = true;
                                            }
                                            let row_icon = match a.scene.map(|s| s.kind()) {
                                                Some(crate::project::SceneActorKind::Camera | crate::project::SceneActorKind::CineCamera) => Icon::Camera,
                                                Some(crate::project::SceneActorKind::DirectionalLight | crate::project::SceneActorKind::PointLight
                                                    | crate::project::SceneActorKind::SpotLight | crate::project::SceneActorKind::RectLight | crate::project::SceneActorKind::SkyLight) => Icon::Light,
                                                Some(crate::project::SceneActorKind::LevelSequence) => Icon::Slate,
                                                Some(_) => Icon::Scene,
                                                None => Icon::Mesh,
                                            };
                                            glyph(ui, row_icon, 13., DIM);
                                            let r = ui.add_sized(
                                                [label_col - 55., 19.],
                                                egui::Label::new(&a.name)
                                                    .halign(egui::Align::LEFT)
                                                    .truncate()
                                                    .sense(Sense::click()),
                                            );
                                            if r.clicked() {
                                                select = Some(i);
                                            }
                                            r.on_hover_text(&a.name);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(
                                                        if let Some(scene) = a.scene {
                                                            scene.kind().label()
                                                        } else if self.project.assets[a.asset].builtin
                                                            == Some(
                                                                crate::project::Builtin::Landscape,
                                                            )
                                                        {
                                                            "Landscape"
                                                        } else {
                                                            "Static Mesh"
                                                        },
                                                    )
                                                    .color(DIM),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    });
                                }
                                if let Some(i) = select {
                                    self.select_actor(i);
                                }
                            }
                        });
                });
                let n = self.project.actors.len();
                strip(ui, COLUMN, 25., |ui| {
                    ui.label(format!(
                        "{n} actor{} ({n} loaded)",
                        if n == 1 { "" } else { "s" }
                    ));
                });
                let (divider, drag) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.), Sense::drag());
                let drag = drag.on_hover_cursor(egui::CursorIcon::ResizeVertical);
                ui.painter()
                    .rect_filled(divider, 0., if drag.hovered() { BLUE } else { BG });
                if drag.dragged() && region_height > 0. {
                    self.chrome.outliner_fraction =
                        Some((split + drag.drag_delta().y / region_height).clamp(0.30, 0.78));
                    ui.ctx().request_repaint();
                }
                #[cfg(test)]
                record(ui, "test-outliner-divider", &drag);
                strip(ui, STRIP, 25., |ui| {
                    if tab(ui, "Details", !self.chrome.world).clicked() {
                        self.chrome.world = false;
                    }
                    let r = tab(ui, "World Settings", self.chrome.world);
                    record(ui, "test-workspace-world", &r);
                    if r.clicked() {
                        self.chrome.world = true;
                    }
                });
                egui::Frame::new().inner_margin(6).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.;
                    if self.chrome.world {
                        ui.strong("Animation");
                        ui.separator();
                        ui.label("Sequence display rate");
                        egui::ComboBox::from_id_salt("world_fps")
                            .selected_text(format!("{} fps", self.project.sequence.fps))
                            .show_ui(ui, |ui| {
                                for rate in crate::sequence::RATES {
                                    self.dirty |= ui
                                        .selectable_value(
                                            &mut self.project.sequence.fps,
                                            rate,
                                            format!("{rate} fps"),
                                        )
                                        .changed();
                                }
                            });
                        ui.separator();
                        ui.label(format!("{} imported assets", self.project.assets.len()));
                        if ui.button("Viewport Preferences…").clicked() {
                            self.open_preferences();
                        }
                    } else {
                        self.actor_details(ui);
                    }
                });
            });
    }

    pub(super) fn status_bar(&mut self, ctx: &egui::Context) -> Rect {
        if self.chrome.last.as_ref() != Some(&self.status) {
            self.chrome.last = Some(self.status.clone());
            self.chrome.log.push_back(self.status.clone());
            if self.chrome.log.len() > 100 {
                self.chrome.log.pop_front();
            }
        }
        let r = egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(TOOL))
            .show(ctx, |ui| {
                strip(ui, TOOL, 29., |ui| {
                    let drawer =
                        tool(ui, Icon::Folder, "Content Drawer", true).on_hover_text("Ctrl+Space");
                    record(ui, "test-toggle-drawer", &drawer);
                    if drawer.clicked() {
                        self.toggle_drawer();
                    }
                    ui.separator();
                    let r = ui.selectable_label(self.chrome.log_open, "Output Log");
                    record(ui, "test-workspace-log", &r);
                    if r.clicked() {
                        self.chrome.log_open = !self.chrome.log_open;
                    }
                    ui.separator();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        glyph(ui, Icon::Save, 14., DIM);
                        ui.label(if self.dirty { "Unsaved" } else { "All Saved" });
                        ui.separator();
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.status.1).color(if self.status.0 {
                                    DIM
                                } else {
                                    ERROR
                                }),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&self.status.1);
                    });
                });
            });
        if self.chrome.log_open {
            egui::TopBottomPanel::bottom("workspace_log")
                .resizable(true)
                .default_height(110.)
                .show(ctx, |ui| {
                    ui.strong("Output Log");
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for (ok, msg) in &self.chrome.log {
                                ui.label(RichText::new(msg).monospace().color(if *ok {
                                    TEXT
                                } else {
                                    ERROR
                                }));
                            }
                        });
                });
        }
        r.response.rect
    }
}

fn snap_menu(
    ui: &mut egui::Ui,
    symbol: Icon,
    name: &str,
    enabled: &mut bool,
    step: &mut f32,
    steps: &[f32],
    suffix: &str,
) {
    let color = if *enabled { ACCENT } else { DIM };
    pict_menu(ui, symbol, &format!("{step}{suffix}"), color, |ui| {
        ui.checkbox(enabled, format!("{name} snapping"));
        ui.separator();
        for &v in steps {
            if ui
                .selectable_value(step, v, format!("{v}{suffix}"))
                .clicked()
            {
                ui.close_menu();
            }
        }
    })
    .response
    .on_hover_text(format!("{name} snap"));
}

fn record(_ui: &egui::Ui, _name: &'static str, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_name), _r.rect));
}
