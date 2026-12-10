use crate::{
    editor,
    project::{Project, Starter},
    viewport::Viewport,
};
use anyhow::{Context as _, Result};
use eframe::egui::{self, Align, Color32 as C, RichText};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

const BG: C = C::from_rgb(15, 15, 15);
const PANEL: C = C::from_rgb(25, 25, 25);
const TILE: C = C::from_rgb(36, 36, 36);
const BLUE: C = C::from_rgb(0, 103, 192);
const MUTED: C = C::from_rgb(157, 157, 157);
const MAX_RECENT: usize = 12;
const MIN_SPLASH_TIME: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Recent,
    New,
}

enum Request {
    Open(PathBuf),
    Create(PathBuf, String, Starter),
    Direct(PathBuf),
    Recover(PathBuf),
}

impl Request {
    fn recovery_root(&self) -> Option<&Path> {
        match self {
            Self::Open(path) | Self::Direct(path) => Some(Project::workspace_path(path)),
            _ => None,
        }
    }

    fn load(self) -> Result<Project> {
        match self {
            Self::Open(path) => Project::open_existing(&path),
            Self::Recover(root) => Project::open_recovery(&root),
            Self::Create(parent, name, starter) => {
                Project::create_with_starter(&parent, &name, starter)
            }
            Self::Direct(path) => {
                // Preserve the previous explicit workspace-directory CLI contract.
                if path.file_name().is_some_and(|n| n == Project::MANIFEST) {
                    Project::open_existing(&path)
                } else {
                    Project::open(&path)
                }
            }
        }
    }
}

#[derive(Default)]
struct Recents {
    file: Option<PathBuf>,
    entries: Vec<PathBuf>,
}

impl Recents {
    fn load(file: Option<PathBuf>) -> Self {
        let entries = file
            .as_deref()
            .and_then(|p| {
                let mut data = Vec::new();
                File::open(p)
                    .ok()?
                    .take(65537)
                    .read_to_end(&mut data)
                    .ok()?;
                if data.len() > 65536 {
                    return None;
                }
                let mut entries: Vec<PathBuf> = serde_json::from_slice(&data).ok()?;
                entries.truncate(MAX_RECENT);
                Some(entries)
            })
            .unwrap_or_default();
        Self { file, entries }
    }

    fn record(&mut self, root: &Path) -> Result<()> {
        self.entries.retain(|p| p != root);
        self.entries.insert(0, root.to_path_buf());
        self.entries.truncate(MAX_RECENT);
        let Some(file) = self.file.as_deref() else {
            return Ok(());
        };
        let parent = file.parent().context("recent-projects settings location")?;
        fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(tmp.as_file_mut(), &self.entries)?;
        tmp.write_all(b"\n")?;
        tmp.persist(file)?;
        Ok(())
    }
}

fn profile_path() -> Option<PathBuf> {
    let home =
        || std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let config = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|p| p.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|p| p.join(".config")))
    }?;
    // Keep the existing user-data directory so the rename retains Recent Projects.
    Some(config.join("rust-engine-5").join("recent-projects.json"))
}

fn initial_location() -> String {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .map(|home| {
            let documents = home.join("Documents");
            if documents.is_dir() {
                documents
            } else {
                home
            }
        })
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

struct Browser {
    page: Page,
    show_all: bool,
    dialog_offset: egui::Vec2,
    template: Starter,
    project_name: String,
    location: String,
    open_path: String,
    selected: Option<PathBuf>,
    error: Option<String>,
}
impl Default for Browser {
    fn default() -> Self {
        Self {
            page: Page::Recent,
            show_all: false,
            dialog_offset: egui::Vec2::ZERO,
            template: Starter::Outdoor,
            project_name: String::new(),
            location: initial_location(),
            open_path: String::new(),
            selected: None,
            error: None,
        }
    }
}

impl Browser {
    fn show(&mut self, ctx: &egui::Context, recents: &Recents) -> Option<Request> {
        let mut request = None;
        egui::TopBottomPanel::top("project_manager_header")
            .frame(egui::Frame::new().fill(BG).inner_margin(7))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Rust3D").color(MUTED).size(13.));
                });
            });
        egui::SidePanel::left("project_manager_nav")
            .exact_width((ctx.screen_rect().width() * 0.222).clamp(166., 292.))
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(15))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.);
                    mark(ui, 67., C::WHITE);
                    ui.label(RichText::new("Rust3D").size(19.).strong());
                });
                ui.add_space(24.);
                let new = ui.add_sized(
                    [ui.available_width(), 27.],
                    egui::Button::new(RichText::new("+  New Project").color(BG))
                        .fill(C::from_rgb(35, 187, 239))
                        .stroke(egui::Stroke::NONE),
                );
                if new.clicked() {
                    self.page = Page::New;
                    self.error = None;
                }
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("manager-new"), new.rect));
                if ui
                    .add_sized(
                        [ui.available_width(), 27.],
                        egui::Button::new("My Projects"),
                    )
                    .clicked()
                {
                    self.page = Page::Recent;
                    self.show_all = true;
                    self.error = None;
                }
                ui.add_space(9.);
                if ui.selectable_label(!self.show_all, "Home").clicked() {
                    self.show_all = false;
                    self.error = None;
                }
                ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
                    ui.label(
                        RichText::new(concat!("VERSION ", env!("CARGO_PKG_VERSION")))
                            .size(11.)
                            .color(MUTED),
                    );
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(24))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(790.);
                    ui.add_space(22.);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if self.show_all {
                                "My Projects"
                            } else {
                                "Recent Projects"
                            })
                            .strong()
                            .size(22.),
                        );
                        if !self.show_all {
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("See all projects").clicked() {
                                    self.show_all = true;
                                }
                            });
                        }
                    });
                    ui.add_space(20.);
                    egui::Frame::new()
                        .fill(C::from_rgb(27, 27, 32))
                        .stroke(egui::Stroke::new(1_f32, C::from_rgb(59, 59, 64)))
                        .corner_radius(11)
                        .inner_margin(17)
                        .show(ui, |ui| {
                            ui.set_min_height(143.);
                            ui.set_min_width(ui.available_width());
                            if recents.entries.is_empty() {
                                ui.label(RichText::new("No recent projects").color(MUTED));
                                ui.label("Create a project or open one from disk.");
                            }
                            let visible_count = if self.show_all { MAX_RECENT } else { 4 };
                            egui::ScrollArea::vertical()
                                .max_height(270.)
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for path in recents.entries.iter().take(visible_count) {
                                            let selected = self.selected.as_ref() == Some(path);
                                            let name = path
                                                .file_name()
                                                .unwrap_or(path.as_os_str())
                                                .to_string_lossy();
                                            let (r, tile) = ui.allocate_exact_size(
                                                egui::vec2(104., 136.),
                                                egui::Sense::click(),
                                            );
                                            let p = ui.painter_at(r);
                                            p.rect_filled(
                                                r,
                                                3.,
                                                if selected { BLUE } else { TILE },
                                            );
                                            let art = egui::Rect::from_min_size(
                                                r.min + egui::vec2(2., 2.),
                                                egui::vec2(r.width() - 4., 94.),
                                            );
                                            preview_art(&p, art);
                                            p.text(
                                                r.left_bottom() + egui::vec2(5., -22.),
                                                egui::Align2::LEFT_CENTER,
                                                shorten(&name, 13),
                                                egui::FontId::proportional(13.),
                                                C::WHITE,
                                            );
                                            let tile =
                                                tile.on_hover_text(path.display().to_string());
                                            if tile.clicked() {
                                                self.selected = Some(path.clone());
                                                self.open_path = path.display().to_string();
                                            }
                                            if tile.double_clicked() {
                                                request = Some(Request::Open(path.clone()));
                                            }
                                        }
                                    });
                                });
                        });
                    ui.add_space(14.);
                    ui.horizontal(|ui| {
                        ui.label("Project location");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.open_path)
                                    .desired_width((ui.available_width() - 160.).max(70.))
                                    .hint_text("Project folder or scene.re5.json"),
                            )
                            .changed()
                        {
                            self.selected = None;
                        }
                        #[cfg(windows)]
                        if ui.button("Browse…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .set_title("Open Rust3D Project")
                                .add_filter("Rust3D project", &["json"])
                                .pick_file()
                            {
                                self.open_path = p.display().to_string();
                                self.selected = None;
                            }
                        }
                        let action = ui.add_enabled(
                            self.selected.is_some() || !self.open_path.trim().is_empty(),
                            egui::Button::new("Open")
                                .fill(BLUE)
                                .min_size(egui::vec2(60., 23.)),
                        );
                        #[cfg(test)]
                        if self.page == Page::Recent {
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new("manager-submit"), action.rect)
                            });
                        }
                        if action.clicked() {
                            request = if self.open_path.trim().is_empty() {
                                self.selected.clone().map(Request::Open)
                            } else {
                                Some(Request::Open(input_path(&self.open_path)))
                            };
                        }
                    });
                    if self.page == Page::Recent {
                        self.error_ui(ui);
                    }
                });
            });
        if self.page == Page::New {
            request = self.new_dialog(ctx).or(request);
        }
        request
    }

    fn error_ui(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(C::from_rgb(241, 132, 125), error);
        }
    }

    fn new_dialog(&mut self, ctx: &egui::Context) -> Option<Request> {
        let screen = ctx.screen_rect();
        // Leave room for dragging and for the footer, including at Windows DPI scaling.
        let width = (screen.width() - 112.).clamp(640., 1110.);
        let body = (screen.height() - 225.).clamp(170., 465.);
        let estimate = egui::vec2(width + 24., body + 124.);
        let centered = screen.center() - estimate * 0.5;
        let min = screen.min + egui::vec2(8., 8.);
        let max = (screen.max - estimate - egui::vec2(8., 8.)).max(min);
        let pos = (centered + self.dialog_offset).clamp(min, max);
        self.dialog_offset = pos - centered;
        let mut go = None;
        let mut close = false;
        let dialog_id = egui::Id::new("new_project_dialog");
        let res = egui::Modal::new(dialog_id)
            .area(
                egui::Area::new(dialog_id)
                    .kind(egui::UiKind::Modal)
                    .sense(egui::Sense::hover())
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos)
                    .movable(false)
                    .fade_in(false),
            )
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1_f32, C::from_gray(59)))
                    .inner_margin(10),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    mark(ui, 17., MUTED);
                    let (bar, drag) = ui.allocate_exact_size(
                        egui::vec2((width - 53.).max(100.), 22.),
                        egui::Sense::drag(),
                    );
                    let drag = drag.on_hover_cursor(egui::CursorIcon::Grab);
                    if drag.dragged() {
                        self.dialog_offset += drag.drag_delta();
                        ui.ctx().request_repaint();
                    }
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("new-project-title"), bar));
                    ui.painter().text(
                        bar.center(),
                        egui::Align2::CENTER_CENTER,
                        "New Project",
                        egui::FontId::proportional(14.),
                        C::WHITE,
                    );
                    close |= ui
                        .small_button("×")
                        .on_hover_text("Close New Project")
                        .clicked();
                });
                ui.separator();
                ui.horizontal_top(|ui| {
                    let span = (width - 22.).max(500.);
                    dialog_column(ui, span * 0.265, body, C::from_gray(21), |ui| {
                        egui::Frame::new()
                            .fill(BG)
                            .stroke(egui::Stroke::new(1_f32, BLUE))
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("STARTER PROJECT").size(16.).strong());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(Align::Center),
                                        |ui| mark(ui, 37., MUTED),
                                    );
                                });
                            });
                    });
                    dialog_column(ui, span * 0.365, body, C::from_gray(32), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (template, label) in
                                [(Starter::Outdoor, "Landscape"), (Starter::Blank, "Blank")]
                            {
                                let (tile, hit) = ui.allocate_exact_size(
                                    egui::vec2(96., 131.),
                                    egui::Sense::click(),
                                );
                                let p = ui.painter_at(tile);
                                p.rect_filled(
                                    tile,
                                    3.,
                                    if self.template == template {
                                        BLUE
                                    } else {
                                        TILE
                                    },
                                );
                                let art = egui::Rect::from_min_size(
                                    tile.min + egui::vec2(1., 1.),
                                    egui::vec2(tile.width() - 2., 86.),
                                );
                                template_art(&p, art, template);
                                p.text(
                                    tile.left_bottom() + egui::vec2(8., -28.),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::proportional(13.),
                                    C::WHITE,
                                );
                                #[cfg(test)]
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::new(if template == Starter::Blank {
                                            "template-blank"
                                        } else {
                                            "template-outdoor"
                                        }),
                                        tile,
                                    )
                                });
                                if hit.clicked() {
                                    self.template = template;
                                }
                            }
                        });
                    });
                    dialog_column(ui, span * 0.37, body, C::from_gray(32), |ui| {
                        let available = ui.available_width().max(80.);
                        let (art, _) = ui.allocate_exact_size(
                            egui::vec2(available, (available * 0.51).min(body * 0.55)),
                            egui::Sense::hover(),
                        );
                        template_art(&ui.painter_at(art), art, self.template);
                        ui.add_space(6.);
                        let (title, description) = match self.template {
                            Starter::Outdoor => (
                                "Landscape",
                                "An elevated outdoor view of rolling terrain under a daylight sky.",
                            ),
                            Starter::Blank => (
                                "Blank",
                                "A clean animation project with no assets or tracks.",
                            ),
                        };
                        ui.label(RichText::new(title).size(18.).strong());
                        ui.label(description);
                        ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
                            ui.label(RichText::new("Native Rust  ·  Desktop").color(MUTED));
                            ui.separator();
                            ui.label("Project Defaults");
                        });
                    });
                });
                ui.separator();
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    ui.label("Project Location");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.location).desired_width(width * 0.36),
                    );
                    #[cfg(windows)]
                    if ui.button("Browse…").clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .set_title("Choose Project Location")
                            .pick_folder()
                        {
                            self.location = p.display().to_string();
                        }
                    }
                    ui.add_space(10.);
                    ui.label("Project Name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.project_name)
                            .desired_width((ui.available_width() - 5.).max(68.))
                            .hint_text("Enter a project name"),
                    );
                });
                self.error_ui(ui);
                ui.add_space(15.);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    close |= ui.button("Cancel").clicked();
                    let create = ui.add_enabled(
                        !self.project_name.trim().is_empty() && !self.location.trim().is_empty(),
                        egui::Button::new("Create")
                            .fill(BLUE)
                            .min_size(egui::vec2(62., 23.)),
                    );
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("manager-submit"), create.rect));
                    if create.clicked() {
                        go = Some(Request::Create(
                            input_path(&self.location),
                            self.project_name.trim().to_owned(),
                            self.template,
                        ));
                    }
                });
            });
        if close || res.should_close() {
            self.page = Page::Recent;
            self.error = None;
        }
        go
    }
}

fn dialog_column(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    fill: C,
    body: impl FnOnce(&mut egui::Ui),
) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(Align::Min),
        |ui| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(7)
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(width - 14., height - 14.));
                    ui.set_max_width(width - 14.);
                    body(ui);
                });
        },
    );
}

fn shorten(name: &str, limit: usize) -> String {
    let mut chars = name.chars();
    let mut label: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        label.push('…');
    }
    label
}

fn template_art(p: &egui::Painter, rect: egui::Rect, template: Starter) {
    if template == Starter::Blank {
        return preview_art(p, rect);
    }
    let p = p.with_clip_rect(rect);
    let point = |x: f32, y: f32| rect.min + egui::vec2(rect.width() * x, rect.height() * y);
    p.rect_filled(rect, 0., C::from_rgb(108, 151, 181));
    for (x, y, rx, ry) in [
        (0.24, 0.18, 0.20, 0.09),
        (0.64, 0.12, 0.28, 0.10),
        (0.82, 0.32, 0.16, 0.07),
    ] {
        p.add(egui::Shape::ellipse_filled(
            point(x, y),
            egui::vec2(rect.width() * rx, rect.height() * ry),
            C::from_rgb(201, 207, 203),
        ));
    }
    let far = [
        (0., 0.54),
        (0.12, 0.47),
        (0.25, 0.50),
        (0.37, 0.44),
        (0.54, 0.40),
        (0.67, 0.54),
        (0.82, 0.43),
        (1., 0.42),
        (1., 1.),
        (0., 1.),
    ];
    // A triangle fan across the bottom keeps the alternating ridge silhouette valid.
    for segment in far[..8].windows(2) {
        let (x0, y0) = segment[0];
        let (x1, y1) = segment[1];
        p.add(egui::Shape::convex_polygon(
            vec![point(x0, y0), point(x1, y1), point(x1, 1.), point(x0, 1.)],
            C::from_rgb(166, 151, 125),
            egui::Stroke::NONE,
        ));
    }
    p.add(egui::Shape::convex_polygon(
        vec![
            point(0.22, 0.84),
            point(0.61, 0.67),
            point(1., 0.75),
            point(1., 1.),
            point(0., 1.),
        ],
        C::from_rgb(201, 185, 153),
        egui::Stroke::NONE,
    ));
}

fn preview_art(p: &egui::Painter, rect: egui::Rect) {
    use egui::{vec2, Shape, Stroke};
    let p = p.with_clip_rect(rect);
    p.rect_filled(rect, 0., C::from_rgb(46, 65, 83));
    let focus = rect.min + vec2(rect.width() * 0.61, rect.height() * 0.47);
    let points = vec![focus, rect.left_bottom(), rect.right_bottom()];
    p.add(Shape::convex_polygon(
        points,
        C::from_rgb(28, 38, 49),
        Stroke::NONE,
    ));
    let pen = Stroke::new(1_f32, C::from_rgb(81, 106, 128));
    for i in 0..12 {
        let t = i as f32 / 11.;
        p.line_segment(
            [focus, rect.left_bottom() + vec2(rect.width() * t, 0.)],
            pen,
        );
        let y = t * t;
        p.line_segment(
            [
                focus.lerp(rect.left_bottom(), y),
                focus.lerp(rect.right_bottom(), y),
            ],
            pen,
        );
    }
}
fn input_path(s: &str) -> PathBuf {
    PathBuf::from(s.trim().trim_matches('"'))
}

fn mark(ui: &mut egui::Ui, size: f32, color: C) {
    use egui::{vec2, Shape, Stroke};
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let at = |x: f32, y: f32| rect.min + vec2(x * size, y * size);
    let pts = [
        (0.5, 0.07),
        (0.9, 0.28),
        (0.9, 0.72),
        (0.5, 0.94),
        (0.1, 0.72),
        (0.1, 0.28),
    ];
    let pen = Stroke::new((size / 22.).max(1.25), color);
    let p = ui.painter();
    p.add(Shape::closed_line(
        pts.into_iter().map(|(x, y)| at(x, y)).collect(),
        pen,
    ));
    p.add(Shape::line(
        vec![at(0.1, 0.28), at(0.5, 0.5), at(0.9, 0.28)],
        pen,
    ));
    p.line_segment([at(0.5, 0.5), at(0.5, 0.94)], pen);
}

fn splash(ctx: &egui::Context, status: &str) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG))
        .show(ctx, |ui| {
            use egui::{vec2, Align2, FontId, Rect, Stroke};
            let card = Rect::from_center_size(ui.max_rect().center(), vec2(520., 290.));
            let hero = Rect::from_min_size(card.min, vec2(card.width(), card.height() - 66.));
            let p = ui.painter().with_clip_rect(hero);
            p.rect_filled(hero, 0., C::from_rgb(12, 26, 47));
            for i in 0..22 {
                let x = i as f32 * 30.;
                p.line_segment(
                    [
                        hero.left_bottom() + vec2(x - 150., 0.),
                        hero.left_top() + vec2(x + 100., 0.),
                    ],
                    Stroke::new(1_f32, C::from_rgb(28, 58, 105)),
                );
            }
            p.text(
                hero.left_bottom() + vec2(24., -23.),
                Align2::LEFT_BOTTOM,
                "Rust3D",
                FontId::proportional(39.),
                C::WHITE,
            );
            let footer = Rect::from_min_max(hero.left_bottom(), card.max);
            let p = ui.painter();
            p.rect_filled(footer, 0., PANEL);
            p.rect_filled(
                Rect::from_min_size(footer.min, vec2(footer.width(), 2.)),
                0.,
                BLUE,
            );
            p.rect_stroke(card, 0., Stroke::new(1_f32, TILE), egui::StrokeKind::Inside);
            p.text(
                footer.min + vec2(17., 20.),
                Align2::LEFT_CENTER,
                concat!("Rust3D  •  ", env!("CARGO_PKG_VERSION")),
                FontId::proportional(15.),
                C::WHITE,
            );
            let origin = footer.min + vec2(22., 44.);
            let time = ctx.input(|input| input.time);
            let start = (time * 5.).rem_euclid(std::f64::consts::TAU) as f32;
            let arc = (0..14)
                .map(|i| {
                    let angle = start + i as f32 * 0.32;
                    origin + vec2(angle.cos(), angle.sin()) * 5.
                })
                .collect();
            p.add(egui::Shape::line(arc, Stroke::new(1.5_f32, MUTED)));
            p.text(
                footer.min + vec2(36., 44.),
                Align2::LEFT_CENTER,
                status,
                FontId::proportional(13.),
                MUTED,
            );
        });
}

struct Load {
    result: mpsc::Receiver<(Result<Project>, std::time::Duration)>,
    started: Instant,
    recovering: bool,
}

struct Warmup {
    shown_at: Instant,
    result: Option<mpsc::Receiver<Viewport>>,
}

pub struct Launcher {
    gpu: egui_wgpu::RenderState,
    editor: Option<editor::Editor>,
    browser: Browser,
    recents: Recents,
    load: Option<Load>,
    recovery_prompt: Option<Request>,
    direct: Option<PathBuf>,
    starting: bool,
    warmup: Option<Warmup>,
    prepared_viewport: Option<Viewport>,
    load_profile: bool,
    first_browser: bool,
    draw_editor: bool,
    leave: Option<Page>,
    launch_time: Instant,
    timing: bool,
}

impl Launcher {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        direct: Option<PathBuf>,
        launch_time: Instant,
        timing: bool,
    ) -> Result<Self> {
        let gpu = cc
            .wgpu_render_state
            .clone()
            .context("native wgpu renderer unavailable")?;
        editor::theme(&cc.egui_ctx);
        let app = Self {
            gpu,
            editor: None,
            browser: Browser::default(),
            recents: Recents::default(),
            load: None,
            recovery_prompt: None,
            direct,
            starting: true,
            warmup: None,
            prepared_viewport: None,
            load_profile: true,
            first_browser: true,
            draw_editor: true,
            leave: None,
            launch_time,
            timing,
        };
        app.log("Window/GPU initialized", launch_time);
        Ok(app)
    }

    fn log(&self, label: &str, since: Instant) {
        if self.timing {
            eprintln!(
                "[startup] {label}: {:.1} ms",
                since.elapsed().as_secs_f64() * 1000.
            );
        }
    }

    fn open(&mut self, request: Request, ctx: &egui::Context) {
        if request
            .recovery_root()
            .is_some_and(Project::recovery_available)
        {
            self.recovery_prompt = Some(request);
            ctx.request_repaint();
        } else {
            self.start_load(request, ctx);
        }
    }

    fn start_load(&mut self, request: Request, ctx: &egui::Context) {
        self.browser.error = None;
        let recovering = matches!(request, Request::Recover(_));
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        let started = Instant::now();
        match std::thread::Builder::new()
            .name("project-loader".into())
            .spawn(move || {
                let read = Instant::now();
                let result = request.load();
                let _ = tx.send((result, read.elapsed()));
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.load = Some(Load {
                    result: rx,
                    started,
                    recovering,
                });
                ctx.request_repaint();
            }
            Err(err) => self.browser.error = Some(format!("Could not start project load: {err}")),
        }
    }

    fn show_recovery_prompt(&mut self, ctx: &egui::Context) {
        let Some(root) = self
            .recovery_prompt
            .as_ref()
            .and_then(Request::recovery_root)
        else {
            return;
        };
        let root = root.to_path_buf();
        let mut decision = None;
        egui::CentralPanel::default().show(ctx, |_| {});
        let modal = egui::Modal::new(egui::Id::new("autosave_recovery")).show(ctx, |ui| {
            ui.set_width(370.);
            ui.heading("Recover unsaved changes?");
            ui.label(format!(
                "An autosave was found for {}.",
                root.file_name()
                    .unwrap_or(root.as_os_str())
                    .to_string_lossy()
            ));
            ui.label("You can recover it without replacing your last manual save.");
            ui.add_space(8.);
            ui.horizontal(|ui| {
                let recover = ui.add(egui::Button::new("Recover Autosave").fill(BLUE));
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("test-recover"), recover.rect));
                if recover.clicked() {
                    decision = Some(true);
                }
                if ui
                    .add_enabled(
                        root.join(Project::MANIFEST).is_file(),
                        egui::Button::new("Open Last Save"),
                    )
                    .clicked()
                {
                    decision = Some(false);
                }
            });
            ui.button("Cancel").clicked()
        });
        if let Some(recover) = decision {
            if let Some(original) = self.recovery_prompt.take() {
                self.start_load(
                    if recover {
                        Request::Recover(root)
                    } else {
                        original
                    },
                    ctx,
                );
            }
        } else if modal.inner || modal.should_close() {
            self.recovery_prompt = None;
            ctx.request_repaint();
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        if self.starting {
            self.log("Splash UI frame", self.launch_time);
            splash(ctx, "Preparing renderer...");
            self.starting = false;
            self.warmup = Some(Warmup {
                shown_at: Instant::now(),
                result: None,
            });
            ctx.request_repaint_after(Duration::from_millis(32));
            return;
        }
        if let Some(mut warmup) = self.warmup.take() {
            let elapsed = warmup.shown_at.elapsed();
            let first_frame = Duration::from_millis(32);
            if elapsed < first_frame {
                self.warmup = Some(warmup);
                splash(ctx, "Preparing renderer...");
                ctx.request_repaint_after(first_frame - elapsed);
                return;
            }
            if warmup.result.is_none() && self.prepared_viewport.is_none() {
                let (tx, rx) = mpsc::channel();
                let gpu = self.gpu.clone();
                let repaint = ctx.clone();
                match std::thread::Builder::new()
                    .name("viewport-warmup".into())
                    .spawn(move || {
                        let viewport = Viewport::new(&gpu);
                        let _ = tx.send(viewport);
                        repaint.request_repaint();
                    }) {
                    Ok(_) => warmup.result = Some(rx),
                    Err(err) => {
                        self.browser.error = Some(format!("Renderer warmup could not start: {err}"))
                    }
                }
            }
            if let Some(rx) = &warmup.result {
                match rx.try_recv() {
                    Ok(viewport) => {
                        self.prepared_viewport = Some(viewport);
                        warmup.result = None;
                        self.log("Viewport shaders and pipelines ready", warmup.shown_at);
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        self.warmup = Some(warmup);
                        splash(ctx, "Compiling viewport shaders...");
                        ctx.request_repaint_after(Duration::from_millis(32));
                        return;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.browser.error = Some("Renderer warmup stopped unexpectedly".into());
                    }
                }
            }
            if self.prepared_viewport.is_some() && elapsed < MIN_SPLASH_TIME {
                self.warmup = Some(warmup);
                splash(ctx, "Viewport shaders ready");
                ctx.request_repaint_after(MIN_SPLASH_TIME - elapsed);
                return;
            }
        }
        if self.load_profile {
            self.recents = Recents::load(profile_path());
            self.load_profile = false;
        }
        if let Some(path) = self.direct.take() {
            self.open(Request::Direct(path), ctx);
        }
        if self.recovery_prompt.is_some() {
            self.show_recovery_prompt(ctx);
            return;
        }
        if let Some(load) = &self.load {
            splash(ctx, "Loading project…");
            let started = load.started;
            let recovering = load.recovering;
            match load.result.try_recv() {
                Ok((result, io)) => {
                    if self.timing {
                        eprintln!(
                            "[startup] Project read and import: {:.1} ms",
                            io.as_secs_f64() * 1000.
                        );
                    }
                    self.load = None;
                    match result.and_then(|project| {
                        let viewport_start = Instant::now();
                        let root = project.root.clone();
                        let viewport = self
                            .prepared_viewport
                            .take()
                            .unwrap_or_else(|| Viewport::new(&self.gpu));
                        let mut editor = editor::Editor::from_project(viewport, project)?;
                        if recovering {
                            editor.resume_recovery();
                        }
                        self.log("Viewport creation and mesh upload", viewport_start);
                        if let Err(err) = self.recents.record(&root) {
                            eprintln!("Could not save recent projects: {err:#}");
                        }
                        Ok(editor)
                    }) {
                        Ok(editor) => {
                            self.editor = Some(editor);
                            self.draw_editor = true;
                            self.log("Project ready", started);
                        }
                        Err(error) => self.browser.error = Some(format!("{error:#}")),
                    }
                    ctx.request_repaint();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.load = None;
                    self.browser.error = Some("Project loader stopped unexpectedly".to_owned());
                    ctx.request_repaint();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80))
                }
            }
            return;
        }
        // Drop the old texture only after the frame that drew it has been submitted.
        if let Some(page) = self.leave.take() {
            self.editor = None;
            self.browser.page = page;
            self.browser.error = None;
        }
        if let Some(editor) = &mut self.editor {
            editor.draw(ctx);
            if self.draw_editor {
                self.draw_editor = false;
                self.log("First editor UI frame", self.launch_time);
            }
            if let Some(page) = self
                .editor
                .as_mut()
                .and_then(editor::Editor::project_request)
            {
                self.leave = Some(page);
                ctx.request_repaint();
            }
        } else {
            if self.first_browser {
                self.first_browser = false;
                self.log("Project Browser UI frame", self.launch_time);
            }
            if let Some(request) = self.browser.show(ctx, &self.recents) {
                self.open(request, ctx);
            }
        }
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_reopen_and_store_recents_without_overwriting() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let project = Project::create(tmp.path(), "First Film")?;
        assert_eq!(project.name(), "First Film");
        assert!(project.root.join(Project::MANIFEST).is_file());
        assert!(project.root.join("Content").is_dir());
        assert!(Project::create(tmp.path(), "First Film").is_err());
        for invalid in [
            ".",
            "..",
            "NUL",
            "bad/name",
            "bad\\name",
            "COM1.txt",
            "bad.",
        ] {
            assert!(Project::create(tmp.path(), invalid).is_err(), "{invalid}");
        }
        assert!(Project::open_existing(&tmp.path().join("mistyped")).is_err());
        assert!(!tmp.path().join("mistyped").exists());
        let same = Project::open_existing(&project.root.join(Project::MANIFEST))?;
        assert_eq!(same.root, project.root);
        let file = tmp.path().join("settings").join("recents.json");
        let mut recents = Recents::load(Some(file.clone()));
        recents.record(&same.root)?;
        recents.record(&same.root)?;
        assert_eq!(Recents::load(Some(file)).entries, [same.root]);
        Ok(())
    }

    #[test]
    fn new_project_title_drags_and_create_stays_in_the_small_window() {
        let ctx = egui::Context::default();
        editor::theme(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 570.));
        let mut browser = Browser {
            page: Page::New,
            project_name: "Test project".to_owned(),
            ..Default::default()
        };
        let recents = Recents::default();
        let frame = |browser: &mut Browser, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _ = browser.show(ctx, &recents);
                },
            );
        };
        let widget = |id| {
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id)))
                .unwrap()
        };
        frame(&mut browser, vec![]);
        frame(&mut browser, vec![]);
        let title = widget("new-project-title");
        let start = title.center();
        let next = start + egui::vec2(20., 16.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut browser,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        frame(&mut browser, vec![egui::Event::PointerMoved(next)]);
        frame(&mut browser, vec![button(next, false)]);
        frame(&mut browser, vec![]);
        assert!(widget("new-project-title").min.distance(title.min) > 5.);
        let create = widget("manager-submit");
        assert!(screen.contains(create.min) && screen.contains(create.max));
        assert_eq!(browser.template, Starter::Outdoor);
        let blank = widget("template-blank").center();
        frame(
            &mut browser,
            vec![egui::Event::PointerMoved(blank), button(blank, true)],
        );
        frame(&mut browser, vec![button(blank, false)]);
        assert_eq!(browser.template, Starter::Blank);
    }

    #[test]
    #[ignore = "native wgpu adapter required; optionally capture splash and browser PNGs"]
    fn splash_create_save_and_reopen_through_browser() -> Result<()> {
        use crate::editor::tests::{offscreen_gpu, snapshot};
        let ctx = egui::Context::default();
        editor::theme(&ctx);
        let temp = tempfile::tempdir()?;
        let state = offscreen_gpu()?;
        let mut app = Launcher {
            gpu: state.clone(),
            editor: None,
            browser: Browser::default(),
            recents: Recents::load(Some(temp.path().join("recents.json"))),
            load: None,
            recovery_prompt: None,
            direct: None,
            starting: true,
            warmup: None,
            prepared_viewport: None,
            load_profile: false,
            first_browser: true,
            draw_editor: true,
            leave: None,
            launch_time: Instant::now(),
            timing: true,
        };
        let width = 1160;
        let height = 680;
        let raw = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width as f32, height as f32),
            )),
            ..Default::default()
        };
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let mut frame = |app: &mut Launcher, events| {
            let mut input = raw();
            input.events = events;
            let output = ctx.run(input, |ctx| app.frame(ctx));
            textures.borrow_mut().append(output.textures_delta);
            output.shapes
        };
        let click = |frame: &mut dyn FnMut(
            &mut Launcher,
            Vec<egui::Event>,
        ) -> Vec<egui::epaint::ClippedShape>,
                     app: &mut Launcher,
                     id| {
            let point = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id)))
                .unwrap()
                .center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };

        let first = frame(&mut app, vec![]);
        assert!(app.editor.is_none() && app.load.is_none() && !app.starting);
        if let Some(path) = std::env::var_os("RE5_SPLASH_CAPTURE") {
            // First frame must actually paint the art, not show a blank window.
            snapshot(
                &state,
                &ctx,
                first,
                textures.borrow().clone(),
                [width, height],
                path,
            )?;
        }
        frame(&mut app, vec![]);
        assert!(app.first_browser && app.warmup.is_some());
        let deadline = Instant::now() + Duration::from_secs(20);
        while app.first_browser && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            frame(&mut app, vec![]);
        }
        assert!(!app.first_browser && app.prepared_viewport.is_some());
        click(&mut frame, &mut app, "manager-new");
        assert!(app.browser.page == Page::New);
        app.browser.project_name = "My First Film".to_owned();
        app.browser.location = temp.path().display().to_string();
        let form = frame(&mut app, vec![]);
        if let Some(path) = std::env::var_os("RE5_BROWSER_CAPTURE") {
            snapshot(
                &state,
                &ctx,
                form,
                textures.borrow().clone(),
                [width, height],
                path,
            )?;
        }
        click(&mut frame, &mut app, "manager-submit");
        let pump = |frame: &mut dyn FnMut(
            &mut Launcher,
            Vec<egui::Event>,
        ) -> Vec<egui::epaint::ClippedShape>,
                    app: &mut Launcher| {
            let deadline = Instant::now() + std::time::Duration::from_secs(3);
            while app.editor.is_none() && app.load.is_some() && Instant::now() < deadline {
                frame(app, vec![]);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        pump(&mut frame, &mut app);
        assert!(app.editor.is_some(), "{:?}", app.browser.error);
        frame(&mut app, vec![]);
        let root = temp.path().join("My First Film").canonicalize()?;
        assert!(root.join(Project::MANIFEST).is_file());
        let created = Project::open_existing(&root)?;
        assert!(created.outdoor && created.actors.len() == 7);
        assert_eq!(app.recents.entries, [root.clone()]);
        app.leave = Some(Page::Recent);
        app.browser.open_path = root.join(Project::MANIFEST).display().to_string();
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(app.editor.is_none());
        click(&mut frame, &mut app, "manager-submit");
        pump(&mut frame, &mut app);
        assert!(app.editor.is_some(), "{:?}", app.browser.error);
        assert_eq!(app.recents.entries, [root.clone()]);
        let mut recovery = Project::open_existing(&root)?;
        recovery.actors[0].name = "Recovered Landscape".into();
        assert!(recovery.save_recovery()?);
        assert!(
            !recovery.save_recovery()?,
            "unchanged recovery file should not rewrite"
        );
        app.leave = Some(Page::Recent);
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, "manager-submit");
        assert!(app.recovery_prompt.is_some());
        assert!(app.load.is_none());
        frame(&mut app, vec![]);
        let recovery_ui = frame(&mut app, vec![]);
        if let Some(path) = std::env::var_os("RE5_AUTOSAVE_CAPTURE") {
            snapshot(
                &state,
                &ctx,
                recovery_ui,
                textures.borrow().clone(),
                [width, height],
                path,
            )?;
        }
        click(&mut frame, &mut app, "test-recover");
        pump(&mut frame, &mut app);
        assert!(app.editor.is_some(), "{:?}", app.browser.error);
        assert!(app.recovery_prompt.is_none());
        assert_ne!(
            Project::open_existing(&root)?.actors[0].name,
            "Recovered Landscape"
        );
        assert_eq!(
            Project::open_recovery(&root)?.actors[0].name,
            "Recovered Landscape"
        );
        Ok(())
    }
}
