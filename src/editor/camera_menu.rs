//! Viewport camera menus. The free view is retained while piloting a scene camera.
use super::*;
use crate::{
    editor::add_menu::AddItem,
    project::SceneActor,
    viewport::{Projection, ViewConfig, ViewportBookmark},
};

const MIN_SPEED: f32 = 0.01;
const MAX_SPEED: f32 = 32.;
const CLIP_MIN: f32 = 0.001;
const CLIP_MAX: f32 = 10_000_000.;
const CLIP_GAP: f32 = 0.001;

pub(super) struct CameraMenu {
    config: ViewConfig,
    flight_fov_offset: f32,
    speed: f32,
    distance_based: bool,
    speed_preferences: bool,
    speed_scroll_percent: f32,
    distance_reference: f32,
    cinematic: bool,
    exposure_ev: f32,
    display_grade: crate::viewport::DisplayGrade,
    search: String,
}
impl Default for CameraMenu {
    fn default() -> Self {
        Self {
            config: ViewConfig::default(),
            flight_fov_offset: 0.,
            speed: 1.,
            distance_based: false,
            speed_preferences: false,
            speed_scroll_percent: 18.,
            distance_reference: 6.5,
            cinematic: false,
            exposure_ev: 0.,
            display_grade: Default::default(),
            search: String::new(),
        }
    }
}

const VIEWS: [(Projection, &str, egui::Key, egui::Modifiers, &str); 7] = [
    (
        Projection::Perspective,
        "Perspective",
        egui::Key::G,
        egui::Modifiers::ALT,
        "Alt+G",
    ),
    (
        Projection::Top,
        "Top",
        egui::Key::J,
        egui::Modifiers::ALT,
        "Alt+J",
    ),
    (
        Projection::Bottom,
        "Bottom",
        egui::Key::J,
        egui::Modifiers::ALT.plus(egui::Modifiers::SHIFT),
        "Alt+Shift+J",
    ),
    (
        Projection::Left,
        "Left",
        egui::Key::K,
        egui::Modifiers::ALT,
        "Alt+K",
    ),
    (
        Projection::Right,
        "Right",
        egui::Key::K,
        egui::Modifiers::ALT.plus(egui::Modifiers::SHIFT),
        "Alt+Shift+K",
    ),
    (
        Projection::Front,
        "Front",
        egui::Key::H,
        egui::Modifiers::ALT,
        "Alt+H",
    ),
    (
        Projection::Back,
        "Back",
        egui::Key::H,
        egui::Modifiers::ALT.plus(egui::Modifiers::SHIFT),
        "Alt+Shift+H",
    ),
];
const DIGITS: [egui::Key; 10] = [
    egui::Key::Num0,
    egui::Key::Num1,
    egui::Key::Num2,
    egui::Key::Num3,
    egui::Key::Num4,
    egui::Key::Num5,
    egui::Key::Num6,
    egui::Key::Num7,
    egui::Key::Num8,
    egui::Key::Num9,
];

impl Editor {
    pub(super) fn free_view_config(&self) -> ViewConfig {
        let mut config = self.camera_menu.config;
        config.fov_deg += self.camera_menu.flight_fov_offset;
        config
    }

    pub(super) fn clear_flight_fov(&mut self) {
        self.camera_menu.flight_fov_offset = 0.;
    }

    pub(super) fn adjust_flight_fov(&mut self, degrees: f32) {
        let base = self.camera_menu.config.fov_deg;
        self.camera_menu.flight_fov_offset =
            (base + self.camera_menu.flight_fov_offset + degrees).clamp(5., 170.) - base;
    }

    pub(super) fn cinematic_viewport(&self) -> bool {
        self.camera_menu.cinematic
    }
    pub(super) fn viewport_exposure_ev(&self) -> f32 {
        self.camera_menu.exposure_ev
    }

    pub(super) fn set_free_view_fov(&mut self, fov: f32) {
        self.camera_menu.config.fov_deg = fov.clamp(5., 170.);
        self.camera_menu.flight_fov_offset = 0.;
    }

    pub(super) fn set_project_display(
        &mut self,
        exposure_ev: f32,
        grade: crate::viewport::DisplayGrade,
    ) {
        self.camera_menu.exposure_ev = exposure_ev;
        self.camera_menu.display_grade = grade;
    }

    pub(super) fn display_grade(&self) -> crate::viewport::DisplayGrade {
        self.camera_menu.display_grade
    }

    pub(super) fn camera_speed_multiplier(&self, camera: OrbitCamera) -> f32 {
        let scale = if self.camera_menu.distance_based {
            (camera.distance / self.camera_menu.distance_reference)
                .sqrt()
                .clamp(0.125, 8.)
        } else {
            1.
        };
        (self.camera_menu.speed * scale).clamp(MIN_SPEED, MAX_SPEED)
    }

    pub(super) fn change_camera_speed_by_scroll(&mut self, scroll: f32) {
        if scroll.is_finite() {
            self.camera_menu.speed = (self.camera_menu.speed
                * (1. + self.camera_menu.speed_scroll_percent * 0.01)
                    .powf((scroll / 40.).clamp(-8., 8.)))
            .clamp(MIN_SPEED, MAX_SPEED);
        }
    }

    pub(super) fn camera_menu_shortcuts(&mut self, ctx: &egui::Context) {
        if self.gizmo_active() {
            return;
        }
        let action = ctx.input_mut(|input| {
            let mut action = None;
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } = event
                else {
                    return true;
                };
                if let Some(&(projection, _, _, _, _)) =
                    VIEWS.iter().find(|(_, _, trigger, mods, _)| {
                        *trigger == *key && modifiers.matches_exact(*mods)
                    })
                {
                    action = Some(CameraAction::Projection(projection));
                    return false;
                }
                if let Some(i) = DIGITS.iter().position(|d| d == key) {
                    if modifiers.matches_exact(egui::Modifiers::COMMAND) {
                        action = Some(CameraAction::Set(i));
                        return false;
                    }
                    if modifiers.matches_exact(egui::Modifiers::NONE) {
                        action = Some(CameraAction::Jump(i));
                        return false;
                    }
                }
                true
            });
            action
        });
        match action {
            Some(CameraAction::Projection(view)) => self.set_projection(view),
            Some(CameraAction::Set(index)) => self.set_bookmark(index),
            Some(CameraAction::Jump(index)) => self.jump_bookmark(index),
            None => {}
        }
    }

    // Cuts and a writable pilot must never own the viewport at once. In
    // particular, a cut gap or unlock must not silently resume piloting.
    pub(super) fn set_cut_lock(&mut self, locked: bool) {
        self.pilot_camera = None;
        self.follow_camera_cuts = locked;
        self.clear_flight_fov();
    }

    pub(super) fn return_to_free_view(&mut self) {
        self.set_cut_lock(false);
    }

    pub(super) fn frame_selection_in_free_view(&mut self) {
        if self.selected_actor.is_some() || self.selected_landscape_proxy().is_some() {
            self.return_to_free_view();
            self.frame_selected();
        }
    }

    pub(super) fn camera_exit_overlay(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(index) = self.active_camera_index() else { return };
        let Some(actor) = self.project.actors.get(index) else { return };
        let area = rect.shrink(8.);
        if area.width() < 82. || area.height() < 26. { return; }
        let mode = if self.follow_camera_cuts { "Camera Cuts" } else { "Piloting" };
        let label = if area.width() < 200. {
            "Free View".to_owned()
        } else {
            format!("Free View  ·  Esc    |    {mode}: {}", actor.name)
        };
        let target = Rect::from_min_size(area.min, egui::vec2(area.width().min(380.), 26.));
        let button = egui::Button::new(egui::RichText::new(label).color(C::from_rgb(255, 194, 93)))
            .fill(C::from_black_alpha(205))
            .truncate();
        let exit = ui.put(target, button).on_hover_text(
            "Return to the saved editor view without moving actors or changing camera cuts.",
        );
        test_rect(ui, "test-camera-free-view", &exit);
        if exit.clicked() {
            self.return_to_free_view();
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn set_projection(&mut self, projection: Projection) {
        self.return_to_free_view();
        self.camera_menu.config.projection = projection;
    }

    fn set_bookmark(&mut self, index: usize) {
        let mut config = self.free_view_config();
        let camera = if let Some((camera, settings)) = self.active_camera_index()
            .and_then(|actor| self.resolved_scene_camera_at(actor)) {
            config = settings.view_config(config);
            camera
        } else {
            self.camera
        };
        let mark = ViewportBookmark { camera, config };
        if !mark.valid() {
            self.status = (false, "Cannot bookmark an invalid viewport pose.".into());
            return;
        }
        if self.project.viewport_bookmarks.insert(index as u8, mark) != Some(mark) {
            self.dirty = true;
        }
        self.status = (true, format!("Set viewport bookmark {index}. Save the level to keep it."));
    }

    fn jump_bookmark(&mut self, index: usize) {
        if let Some(&bookmark) = self.project.viewport_bookmarks.get(&(index as u8)) {
            self.follow_camera_cuts = false;
            self.pilot_camera = None;
            self.camera = bookmark.camera;
            self.camera_menu.config = bookmark.config;
            self.clear_flight_fov();
            self.status = (true, format!("Jumped to viewport bookmark {index}"));
        }
    }

    pub(super) fn camera_view_label(&self) -> &'static str {
        if self.sequencer_camera_index().is_some() {
            return "Camera Cuts";
        }
        if let Some(index) = self.pilot_camera {
            let is_camera = matches!(
                self.project.actors.get(index).and_then(|a| a.scene),
                Some(SceneActor::Camera(_) | SceneActor::CineCamera(_))
            );
            return if is_camera { "Pilot Camera" } else { "Pilot Actor" };
        }
        VIEWS
            .iter()
            .find(|(v, _, _, _, _)| *v == self.camera_menu.config.projection)
            .map(|(_, label, _, _, _)| *label)
            .unwrap_or("Perspective")
    }

    pub(super) fn camera_speed_label(&self) -> String {
        let value = self.camera_menu.speed;
        if value >= 1. {
            format!("{value:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        } else {
            format!("{value:.3}").trim_end_matches('0').to_owned()
        }
    }

    pub(super) fn camera_speed_popup(&mut self, ui: &mut egui::Ui) {
        ui.set_width(258.);
        menu_section(ui, "CAMERA SPEED");
        ui.horizontal(|ui| {
            for (label, speed) in [("Fine", 0.25), ("Normal", 1.), ("Fast", 4.)] {
                if ui.selectable_label(self.camera_menu.speed == speed, label).clicked() {
                    self.camera_menu.speed = speed;
                }
            }
        });
        let r = ui
            .add(
                egui::Slider::new(&mut self.camera_menu.speed, MIN_SPEED..=MAX_SPEED)
                    .logarithmic(true)
                    .max_decimals(3)
                    .text("Speed"),
            )
            .on_hover_text(
                "Multiplier for viewport camera navigation. Hold LMB or RMB and scroll to adjust.",
            );
        test_rect(ui, "test-camera-speed-slider", &r);
        let r = ui
            .checkbox(
                &mut self.camera_menu.distance_based,
                "Distance Based Camera Speed",
            )
            .on_hover_text("Slow down when close to the camera's focus and speed up farther away.");
        test_rect(ui, "test-camera-distance", &r);
        if ui.button("Reset Speed").clicked() {
            self.camera_menu.speed = 1.;
        }
        ui.separator();
        let r = ui.button("Show Camera Speed Preferences…");
        test_rect(ui, "test-camera-speed-prefs", &r);
        if r.clicked() {
            self.camera_menu.speed_preferences = true;
            ui.close_menu();
        }
    }

    pub(super) fn show_camera_preferences(&mut self, ctx: &egui::Context) {
        let mut open = self.camera_menu.speed_preferences;
        if !open {
            return;
        }
        egui::Window::new("Camera Speed Preferences")
            .id(egui::Id::new("camera_speed_pref_window"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx,|ui|{
                ui.set_width(292.);
                egui::Grid::new("camera_speed_preferences_controls").show(ui, |ui| {
                    ui.label("Wheel speed change");
                    ui.add(egui::DragValue::new(&mut self.camera_menu.speed_scroll_percent).range(2. ..=100.).suffix("%"))
                        .on_hover_text("How much the camera speed changes as you scroll while holding a mouse button.");
                    ui.end_row();
                    ui.label("Reference distance");
                    ui.add(egui::DragValue::new(&mut self.camera_menu.distance_reference).range(0.1 ..=10000.).speed(0.1))
                        .on_hover_text("At this distance, distance-based scaling does not change the chosen speed.");
                    ui.end_row();
                });
                ui.small("Changes apply immediately to this editor session.");
                if ui.button("Reset Defaults").clicked(){
                    self.camera_menu.speed_scroll_percent=18.;
                    self.camera_menu.distance_reference=6.5;
                }
            });
        self.camera_menu.speed_preferences = open;
    }

    pub(super) fn camera_view_popup(&mut self, ui: &mut egui::Ui) {
        ui.set_width(263.);
        ui.spacing_mut().item_spacing.y = 4.;
        ui.spacing_mut().interact_size.y = 22.;
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.camera_menu.search)
                .id_salt("viewport-camera-menu-search")
                .hint_text("Search")
                .desired_width(ui.available_width())
                .margin(egui::Margin::symmetric(23, 3)),
        );
        glyph_in_search(ui, &r);
        test_rect(ui, "test-camera-search", &r);
        ui.add_space(3.);
        let words = self.camera_menu.search.to_lowercase();
        let words: Vec<_> = words.split_whitespace().collect();
        let visible = |tags: &str| words.iter().all(|term| tags.to_lowercase().contains(term));
        let menu_height =
            (ui.ctx().screen_rect().bottom() - ui.cursor().top() - 16.).clamp(250., 680.);
        egui::ScrollArea::vertical()
            .id_salt("viewport-camera-menu-rows")
            .min_scrolled_height(menu_height)
            .max_height(menu_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let config = self.free_view_config();
                if visible("Perspective View Projection") {
                    menu_section(ui, "PERSPECTIVE");
                    self.projection_button(ui, VIEWS[0]);
                }
                if VIEWS[1..].iter().any(|(_, label, _, _, shortcut)| {
                    visible(&format!("Orthographic {label} {shortcut}"))
                }) {
                    menu_section(ui, "ORTHOGRAPHIC");
                    for view in &VIEWS[1..] {
                        if visible(&format!("Orthographic {} {}", view.1, view.4)) {
                            self.projection_button(ui, *view);
                        }
                    }
                }
                if visible("Movement Pilot Camera")
                    || visible("Camera Movement speed distance frame reset")
                {
                    ui.separator();
                    menu_section(ui, "MOVEMENT");
                    if visible("Movement Pilot Camera") {
                        ui.menu_button("Pilot", |ui| self.pilot_popup(ui));
                    }
                    if visible("Camera Movement speed distance frame reset") {
                        ui.menu_button("Camera Movement", |ui| {
                            if ui
                                .add_enabled(
                                    self.selected_actor.is_some(),
                                    egui::Button::new("Frame Selected")
                                        .shortcut_text(self.shortcut_display(super::commands::Action::Frame)),
                                )
                                .clicked()
                            {
                                self.frame_selection_in_free_view();
                                ui.close_menu();
                            }
                            if ui.button("Reset View").clicked() {
                                self.return_to_free_view();
                                self.camera = if self.project.outdoor {
                                    OrbitCamera::outdoor()
                                } else {
                                    OrbitCamera::default()
                                };
                                self.camera_menu.config = ViewConfig::default();
                                ui.close_menu();
                            }
                            ui.separator();
                            self.camera_speed_popup(ui);
                        });
                    }
                }
                let fov = visible("View FOV Field of View");
                let near = visible("View Near View Plane Clip Distance");
                let far = visible("View Far View Plane Clip Distance");
                let exposure = visible("View Exposure EV100 Fixed Lighting Vignette Film Grain Bloom Lens Flare");
                if fov || near || far || exposure {
                    ui.separator();
                    menu_section(ui, "VIEW");
                    if fov {
                        self.fov_control(ui);
                    }
                    if near {
                        let max = config
                            .far_clip
                            .map_or(CLIP_MAX - clip_gap(CLIP_MAX), |far| {
                                (far - clip_gap(far)).max(CLIP_MIN)
                            });
                        clip_plane(
                            ui,
                            "Near View Plane",
                            &mut self.camera_menu.config.near_clip,
                            CLIP_MIN,
                            max,
                            0.1,
                        );
                    }
                    if far {
                        let near = self.camera_menu.config.near_clip.unwrap_or(CLIP_MIN);
                        let min = near + clip_gap(near);
                        clip_plane(
                            ui,
                            "Far View Plane",
                            &mut self.camera_menu.config.far_clip,
                            min,
                            CLIP_MAX,
                            1000.,
                        );
                    }
                    if exposure {
                        ui.menu_button("Exposure", |ui| {
                            ui.set_width(207.);
                            ui.label("Fixed viewport exposure");
                            ui.add(
                                egui::Slider::new(&mut self.camera_menu.exposure_ev, -8.0..=8.0)
                                    .text("EV"),
                            );
                            ui.small("Export uses this exposure unless its camera overrides it. The same grade applies to preview and export.");
                            let grade = &mut self.camera_menu.display_grade;
                            ui.checkbox(&mut grade.aces_sdr, "ACES 1.3 SDR (sRGB)");
                            ui.add_enabled(!grade.aces_sdr, egui::Checkbox::new(&mut grade.filmic, "Filmic Tonemapping"))
                                .on_disabled_hover_text("Turn off ACES to use the legacy Filmic curve.");
                            ui.add(
                                egui::Slider::new(&mut grade.contrast, 0.6..=1.6).text("Contrast"),
                            );
                            ui.add(
                                egui::Slider::new(&mut grade.saturation, 0.0..=1.5)
                                    .text("Saturation"),
                            );
                            ui.add(
                                egui::Slider::new(&mut grade.vignette, 0. ..=1.).text("Vignette"),
                            );
                            ui.add(
                                egui::Slider::new(&mut grade.film_grain, 0. ..=1.)
                                    .text("Film Grain"),
                            );
                            ui.add(egui::Slider::new(&mut grade.bloom, 0. ..=2.).text("Bloom Intensity"));
                            ui.add_enabled(grade.bloom > 0.,
                                egui::Slider::new(&mut grade.bloom_threshold, 0. ..=16.).text("Bloom Threshold"));
                            ui.add(egui::Slider::new(&mut grade.lens_flare, 0. ..=1.).text("Lens Flare Intensity"));
                            ui.add_enabled(grade.lens_flare > 0.,
                                egui::Slider::new(&mut grade.lens_flare_threshold, 0. ..=16.).text("Lens Flare Threshold"));
                            if ui.button("Reset").clicked() {
                                self.camera_menu.exposure_ev = 0.;
                                self.camera_menu.display_grade = Default::default();
                            }
                        });
                    }
                }
                if visible("Viewport Type Default Cinematic") {
                    ui.separator();
                    menu_section(ui, "VIEWPORT TYPE");
                    for (cinematic, label) in [(false, "Default"), (true, "Cinematic")] {
                        let r = ui.selectable_label(self.camera_menu.cinematic == cinematic, label);
                        test_rect(ui, ("test-camera-type", label), &r);
                        if r.clicked() {
                            self.camera_menu.cinematic = cinematic;
                            self.camera_menu.search.clear();
                            ui.close_menu();
                        }
                    }
                }
                if visible("Create Camera Actor Cine Camera Actor") {
                    ui.separator();
                    ui.menu_button("Create Camera", |ui| {
                        for item in [AddItem::CameraActor, AddItem::CineCameraActor] {
                            let r = ui.button(item.label());
                            test_rect(ui, ("test-create-camera", item.label()), &r);
                            if r.clicked() && self.execute_add_item(item, None) {
                                self.camera_menu.search.clear();
                                ui.close_menu();
                            }
                        }
                    });
                }
                if visible("Bookmarks Save Set Jump Clear") {
                    ui.menu_button("Bookmarks", |ui| self.bookmark_popup(ui));
                }
            });
    }

    fn projection_button(
        &mut self,
        ui: &mut egui::Ui,
        view: (Projection, &str, egui::Key, egui::Modifiers, &str),
    ) {
        let (projection, label, _, _, shortcut) = view;
        let selected = self.active_camera_index().is_none()
            && self.free_view_config().projection == projection;
        let r = ui.add(
            egui::Button::new(label)
                .shortcut_text(shortcut)
                .selected(selected),
        );
        test_rect(ui, ("test-projection", label), &r);
        if r.clicked() {
            self.set_projection(projection);
            self.camera_menu.search.clear();
            ui.close_menu();
        }
    }

    fn pilot_popup(&mut self, ui: &mut egui::Ui) {
        ui.set_width(245.);
        if self.pilot_camera.is_some() && ui.button("Stop Piloting").clicked() {
            self.return_to_free_view();
            self.camera_menu.search.clear();
            ui.close_menu();
            return;
        }
        let mut cameras = Vec::new();
        let mut lights = Vec::new();
        let mut others = Vec::new();
        for (index, a) in self.project.actors.iter().enumerate() {
            if !a.visible {
                continue;
            }
            match a.scene {
                Some(SceneActor::Camera(_) | SceneActor::CineCamera(_)) => cameras.push((index, a.name.clone())),
                Some(
                    SceneActor::DirectionalLight(_)
                    | SceneActor::PointLight(_)
                    | SceneActor::SpotLight(_)
                    | SceneActor::RectLight(_),
                ) => lights.push((index, a.name.clone())),
                _ => others.push((index, a.name.clone())),
            }
        }
        if cameras.is_empty() && lights.is_empty() && others.is_empty() {
            ui.small("Add a visible actor first.");
        }
        egui::ScrollArea::vertical()
            .max_height(260.)
            .show(ui, |ui| {
                for (heading, entries) in [("Cameras", cameras), ("Lights", lights), ("Actors", others)] {
                    if entries.is_empty() {
                        continue;
                    }
                    ui.weak(heading);
                    for (index, label) in entries {
                        if ui
                            .selectable_label(self.pilot_camera == Some(index), label)
                            .clicked()
                        {
                            self.follow_camera_cuts = false;
                            self.pilot_camera = Some(index);
                            self.camera_menu.search.clear();
                            ui.close_menu();
                        }
                    }
                }
            });
    }

    fn fov_control(&mut self, ui: &mut egui::Ui) {
        let is_pilot = self
            .active_camera_index()
            .and_then(|index| self.project.actors.get_mut(index))
            .and_then(|a| match a.scene.as_mut() {
                Some(SceneActor::Camera(settings) | SceneActor::CineCamera(settings)) => {
                    Some(&mut settings.fov_deg)
                }
                _ => None,
            });
        let pilot = is_pilot.is_some();
        let is_perspective = pilot || self.camera_menu.config.projection == Projection::Perspective;
        let value = is_pilot.unwrap_or(&mut self.camera_menu.config.fov_deg);
        ui.horizontal(|ui| {
            ui.label("FOV");
            let r = ui
                .add_enabled(
                    is_perspective,
                    egui::DragValue::new(value)
                        .range(5.0..=170.0)
                        .suffix("°")
                        .speed(0.5),
                )
                .on_disabled_hover_text(
                    "Orthographic views use distance to set their width, not field of view.",
                );
            if r.changed() && pilot {
                self.dirty = true;
            }
        });
    }

    fn bookmark_popup(&mut self, ui: &mut egui::Ui) {
        ui.set_width(193.);
        ui.menu_button("Jump to Bookmark", |ui| {
            for i in 0..10 {
                if ui
                    .add_enabled(
                        self.project.viewport_bookmarks.contains_key(&(i as u8)),
                        egui::Button::new(format!("Bookmark {i}")).shortcut_text(format!("{i}")),
                    )
                    .clicked()
                {
                    self.jump_bookmark(i);
                    self.camera_menu.search.clear();
                    ui.close_menu();
                }
            }
        });
        ui.menu_button("Set Bookmark", |ui| {
            for i in 0..10 {
                let label = if self.project.viewport_bookmarks.contains_key(&(i as u8)) {
                    format!("Overwrite Bookmark {i}")
                } else {
                    format!("Bookmark {i}")
                };
                if ui
                    .add(egui::Button::new(label).shortcut_text(format!("Ctrl+{i}")))
                    .clicked()
                {
                    self.set_bookmark(i);
                    self.camera_menu.search.clear();
                    ui.close_menu();
                }
            }
        });
        ui.menu_button("Clear Bookmark", |ui| {
            for i in 0..10 {
                if ui
                    .add_enabled(
                        self.project.viewport_bookmarks.contains_key(&(i as u8)),
                        egui::Button::new(format!("Bookmark {i}")),
                    )
                    .clicked()
                {
                    self.dirty |= self.project.viewport_bookmarks.remove(&(i as u8)).is_some();
                }
            }
        });
        ui.small("Save the level to keep its bookmarks. Ctrl+digit sets; digit jumps.");
    }
}

enum CameraAction {
    Projection(Projection),
    Set(usize),
    Jump(usize),
}

fn clip_gap(distance: f32) -> f32 {
    CLIP_GAP.max(distance * f32::EPSILON * 2.)
}

fn clip_plane(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<f32>,
    lo: f32,
    hi: f32,
    default: f32,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut manual = value.is_some();
        if ui
            .checkbox(&mut manual, "")
            .on_hover_text("Set a custom clip distance instead of Auto")
            .changed()
        {
            *value = manual.then_some(default.clamp(lo, hi));
        }
        if let Some(n) = value {
            ui.add(
                egui::DragValue::new(n)
                    .range(lo..=hi)
                    .speed(0.1)
                    .max_decimals(4),
            );
        } else {
            ui.label(RichText::new("Auto").color(DIM));
        }
    });
}

fn glyph_in_search(ui: &egui::Ui, r: &egui::Response) {
    paint_glyph(
        ui.painter(),
        Rect::from_center_size(
            Pos2::new(r.rect.left() - 12., r.rect.center().y),
            Vec2::splat(12.),
        ),
        Icon::Search,
        DIM,
    );
}

fn test_rect(_ui: &egui::Ui, _id: impl std::hash::Hash, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_id), _r.rect));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{offscreen_gpu, snapshot};

    #[test]
    #[ignore = "native wgpu adapter required; RE5_CAMERA_CAPTURE and RE5_SPEED_CAPTURE are optional PNGs"]
    fn camera_menus_shortcuts_and_pilot_keep_projection_consistent() -> anyhow::Result<()> {
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.);
        let dir = tempfile::tempdir()?;
        let project = Project::create_with_starter(
            dir.path(),
            "Camera Studio",
            crate::project::Starter::Outdoor,
        )?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        let size = [1450, 850];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let frame = |app: &mut Editor, events| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(out.textures_delta);
            out.shapes
        };
        let widget = |id| {
            ctx.data(|d| d.get_temp::<Rect>(id))
                .expect("widget must be drawn")
        };
        let click = |app: &mut Editor, id| {
            let p = widget(id).center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(p),
                        egui::Event::PointerButton {
                            pos: p,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let key = |app: &mut Editor, key, modifiers| {
            frame(
                app,
                vec![
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    },
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers,
                    },
                ],
            );
        };
        let ready = |app: &mut Editor| {
            for _ in 0..3 {
                frame(app, vec![]);
            }
        };
        ready(&mut app);
        click(&mut app, egui::Id::new("test-camera-view-menu"));
        ready(&mut app);
        if let Some(path) = std::env::var_os("RE5_CAMERA_CAPTURE") {
            let shapes = frame(&mut app, vec![]);
            snapshot(&state, &ctx, shapes, textures.borrow().clone(), size, path)?;
        }
        click(&mut app, egui::Id::new("test-camera-search"));
        frame(&mut app, vec![egui::Event::Text("bottom".into())]);
        assert_eq!(app.camera_menu.search, "bottom");
        ready(&mut app);
        click(&mut app, egui::Id::new(("test-projection", "Bottom")));
        assert_eq!(app.free_view_config().projection, Projection::Bottom);
        assert_eq!(app.gpu.projection, Projection::Bottom);
        for (expected, _, k, modifiers, _) in VIEWS {
            ready(&mut app);
            key(&mut app, k, modifiers);
            assert_eq!(app.free_view_config().projection, expected);
            assert_eq!(app.gpu.projection, expected);
        }
        let config = app.free_view_config();
        let original = app.camera;
        key(&mut app, egui::Key::Num2, egui::Modifiers::COMMAND);
        app.set_projection(Projection::Perspective);
        app.camera.distance = 22.;
        app.adjust_flight_fov(5.);
        key(&mut app, egui::Key::Num2, egui::Modifiers::NONE);
        assert_eq!(app.free_view_config(), config);
        assert_eq!(app.camera, original);

        assert!(app.execute_add_item(AddItem::CineCameraActor, None));
        app.pilot_camera = app.selected_actor;
        ready(&mut app);
        assert_eq!(app.gpu.projection, Projection::Perspective);
        assert_eq!(app.free_view_config(), config);
        assert_ne!(app.gpu.fov_deg, app.free_view_config().fov_deg);
        app.pilot_camera = None;
        ready(&mut app);
        assert_eq!(app.gpu.projection, config.projection);

        app.set_projection(Projection::Perspective);
        ready(&mut app);
        click(&mut app, egui::Id::new("test-camera-speed-menu"));
        ready(&mut app);
        if let Some(path) = std::env::var_os("RE5_SPEED_CAPTURE") {
            let shapes = frame(&mut app, vec![]);
            snapshot(&state, &ctx, shapes, textures.borrow().clone(), size, path)?;
        }
        click(&mut app, egui::Id::new("test-camera-distance"));
        assert!(app.camera_menu.distance_based);
        let before = app.camera_speed_multiplier(app.camera);
        app.change_camera_speed_by_scroll(40.);
        assert!(app.camera_speed_multiplier(app.camera) > before);
        click(&mut app, egui::Id::new("test-camera-speed-prefs"));
        assert!(app.camera_menu.speed_preferences);
        app.camera_menu.speed_preferences = false;
        key(&mut app, egui::Key::Escape, egui::Modifiers::NONE);
        ready(&mut app);
        click(&mut app, egui::Id::new("test-camera-view-menu"));
        ready(&mut app);
        click(&mut app, egui::Id::new(("test-camera-type", "Cinematic")));
        assert!(app.cinematic_viewport());
        Ok(())
    }
}
