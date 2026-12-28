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
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const BG: C = C::from_rgb(15, 15, 15);
const PANEL: C = C::from_rgb(25, 25, 25);
const TILE: C = C::from_rgb(36, 36, 36);
const BLUE: C = C::from_rgb(0, 103, 192);
const MUTED: C = C::from_rgb(157, 157, 157);
const MAX_RECENT: usize = 12;
pub(crate) const SPLASH_SIZE: [f32; 2] = [720., 382.];
const BOOT_SPLASH_MIN: Duration = Duration::from_millis(680);
const LOADER_TICK: Duration = Duration::from_millis(33);

fn boot_display_percent(elapsed: Duration) -> u8 {
    let t = (elapsed.as_secs_f32() / BOOT_SPLASH_MIN.as_secs_f32()).clamp(0., 1.);
    (94. * (1. - (1. - t).powi(2))) as u8
}

// Approximate progress within the current real stage. Never jump past the
// next milestone or claim completion before the loading thread reports ready.
fn project_display_percent(stage: u8, elapsed: Duration) -> u8 {
    let limit = match stage {
        0..=9 => 9,
        10..=70 => 72,
        71..=89 => 89,
        _ => 99,
    };
    let floor = stage.min(limit);
    let eased = 1. - (-elapsed.as_secs_f32() / 4.).exp();
    floor + (f32::from(limit - floor) * eased) as u8
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Recent,
    New,
}

#[derive(Clone)]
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
            Self::Recover(root) => Project::recover_as_new_level(&root, &crate::project::Level::Main),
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

#[derive(Clone, Debug)]
pub(crate) struct ContentRelinkPrompt {
    pub(crate) missing: crate::project::MissingContentAsset,
    pub(crate) donor: String,
    pub(crate) error: Option<String>,
}
pub(crate) enum RelinkChoice { Waiting, Cancel, Restore(PathBuf) }
impl ContentRelinkPrompt {
    pub(crate) fn new(missing: crate::project::MissingContentAsset) -> Self {
        Self { missing, donor: String::new(), error: None }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context) -> RelinkChoice {
        let mut choice = RelinkChoice::Waiting;
        let modal = egui::Modal::new(egui::Id::new("relink-project-content")).show(ctx, |ui| {
            ui.set_width(440.);
            ui.heading("Restore missing project assets");
            ui.label(format!("Missing Content/{}", self.missing.file));
            ui.label("Choose the original Content folder for this project. Rust3D checks the level with the missing files before copying them back. Existing files and the saved level are not replaced.");
            if let Some(error) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED, error); }
            let field = ui.add(egui::TextEdit::singleline(&mut self.donor)
                .desired_width(415.).hint_text("Path to moved Content folder"));
            #[cfg(test)] ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-relink-folder"), field.rect));
            #[cfg(not(test))] let _ = field;
            ui.horizontal(|ui| {
                #[cfg(windows)]
                if ui.button("Browse…").clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_title("Locate original Content folder").pick_folder() {
                        self.donor = path.display().to_string();
                    }
                }
                let restore = ui.add_enabled(!self.donor.trim().is_empty(), egui::Button::new("Restore and Open"));
                #[cfg(test)] ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-relink-restore"), restore.rect));
                if restore.clicked() { choice = RelinkChoice::Restore(input_path(&self.donor)); }
                if ui.button("Cancel").clicked() { choice = RelinkChoice::Cancel; }
            });
        });
        if modal.should_close() { RelinkChoice::Cancel } else { choice }
    }
}

#[derive(Default)]
struct Recents {
    file: Option<PathBuf>,
    entries: Vec<PathBuf>,
}

pub(crate) fn recent_project_paths() -> Vec<PathBuf> {
    Recents::load(profile_path()).entries
}

pub(crate) fn remember_open_project(root: &Path) -> Result<()> {
    Recents::load(profile_path()).record(root)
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

pub(crate) fn profile_path() -> Option<PathBuf> {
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

const STARTUP_LOG_LIMIT: u64 = 256 * 1024;

struct StartupLog {
    file: Mutex<File>,
}

impl StartupLog {
    fn open(path: &Path) -> Result<Self> {
        let parent = path.parent().context("startup log directory")?;
        fs::create_dir_all(parent)?;
        let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
        if file.metadata()?.len() >= STARTUP_LOG_LIMIT - 2048 {
            let mut old = tempfile::NamedTempFile::new_in(parent)?;
            std::io::copy(&mut File::open(path)?.take(STARTUP_LOG_LIMIT), old.as_file_mut())?;
            old.persist(path.with_file_name("startup.previous.log"))?;
            drop(file);
            File::create(path)?;
            file = fs::OpenOptions::new().append(true).open(path)?;
        }
        Ok(Self { file: Mutex::new(file) })
    }

    fn write(&self, level: &str, label: &str, since: Instant) {
        let Ok(mut file) = self.file.lock() else { return };
        let label: String = label.chars().take(480).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let elapsed = since.elapsed().as_secs_f64() * 1000.;
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let line = format!("{timestamp} {level} +{elapsed:.1} ms {label}\n");
        if file.metadata().is_ok_and(|m| m.len() + line.len() as u64 <= STARTUP_LOG_LIMIT) {
            let _ = file.write_all(line.as_bytes());
        }
    }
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
    project_filter: String,
    sort_projects_by_name: bool,
    dialog_offset: egui::Vec2,
    template: Starter,
    project_name: String,
    location: String,
    open_path: String,
    selected: Option<PathBuf>,
    error: Option<String>,
    relink: Option<(Request, ContentRelinkPrompt)>,
}
impl Default for Browser {
    fn default() -> Self {
        Self {
            page: Page::Recent,
            show_all: false,
            project_filter: String::new(),
            sort_projects_by_name: false,
            dialog_offset: egui::Vec2::ZERO,
            template: Starter::Blank,
            project_name: String::new(),
            location: initial_location(),
            open_path: String::new(),
            selected: None,
            error: None,
            relink: None,
        }
    }
}

impl Browser {
    fn filtered_projects<'a>(&self, recents: &'a Recents) -> Vec<&'a PathBuf> {
        let query = self.project_filter.trim().to_lowercase();
        let name = |p: &Path| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().to_lowercase();
        let mut files: Vec<_> = recents.entries.iter()
            .filter(|path| path.to_string_lossy().to_lowercase().contains(&query)).collect();
        if self.sort_projects_by_name {
            files.sort_by_cached_key(|path| name(path));
        }
        if !self.show_all && query.is_empty() {
            files.truncate(4);
        }
        files
    }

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
                    ui.add_space(12.);
                    ui.horizontal(|ui| {
                        let filter = ui.add(egui::TextEdit::singleline(&mut self.project_filter)
                            .hint_text("Filter Projects...").desired_width((ui.available_width() - 154.).max(120.)));
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-manager-filter"), filter.rect));
                        #[cfg(not(test))]
                        let _ = filter;
                        egui::ComboBox::from_id_salt("project-sort")
                            .selected_text(if self.sort_projects_by_name { "Name" } else { "Recent" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.sort_projects_by_name, false, "Recent");
                                ui.selectable_value(&mut self.sort_projects_by_name, true, "Name");
                            });
                        if !self.project_filter.is_empty() && ui.small_button("Clear").clicked() {
                            self.project_filter.clear();
                        }
                    });
                    ui.add_space(8.);
                    egui::Frame::new()
                        .fill(C::from_rgb(27, 27, 32))
                        .stroke(egui::Stroke::new(1_f32, C::from_rgb(59, 59, 64)))
                        .corner_radius(11)
                        .inner_margin(17)
                        .show(ui, |ui| {
                            let gallery_height = (ui.available_height() - 125.).max(140.);
                            ui.set_min_height(gallery_height);
                            ui.set_min_width(ui.available_width());
                            let files = self.filtered_projects(recents);
                            if recents.entries.is_empty() {
                                ui.label(RichText::new("No recent projects").color(MUTED));
                                ui.label("Create a project or open one from disk.");
                            } else if files.is_empty() {
                                ui.weak("No projects match your filter.");
                            }
                            egui::ScrollArea::vertical()
                                .max_height(gallery_height)
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        for path in files {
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
                                            let exists = path.join(Project::MANIFEST).is_file();
                                            p.text(r.left_bottom() + egui::vec2(5., -8.), egui::Align2::LEFT_CENTER,
                                                if exists { "Rust3D Project" } else { "File missing" },
                                                egui::FontId::proportional(9.), if exists { C::from_gray(195) } else { C::LIGHT_RED });
                                            let tile = tile.on_hover_text(path.display().to_string());
                                            if tile.clicked() {
                                                self.selected = Some(path.clone());
                                                self.open_path = path.display().to_string();
                                            }
                                            if tile.double_clicked() && exists {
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
                            self.selected.as_ref().map_or(!self.open_path.trim().is_empty(),
                                |root| root.join(Project::MANIFEST).is_file()),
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
                                [(Starter::Blank, "Blank"), (Starter::Basic, "Basic"), (Starter::Outdoor, "Landscape")]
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
                                        egui::Id::new(match template {
                                            Starter::Blank => "template-blank",
                                            Starter::Basic => "template-basic",
                                            Starter::Outdoor => "template-outdoor",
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
                                "Rolling terrain and a daylight Lighting folder, with no props placed over the landscape.",
                            ),
                            Starter::Blank => (
                                "Blank",
                                "A clean animation project with no assets or tracks.",
                            ),
                            Starter::Basic => (
                                "Basic",
                                "A studio floor, two lights, a Cine Camera and a camera cut. Ready to frame a shot.",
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
        p.rect_filled(rect, 0., C::from_rgb(26, 29, 39));
        return;
    }
    if template == Starter::Basic {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplashPhase {
    Starting,
    Compiling,
    ReadingProject,
    UploadingScene,
    WaitingForGpu,
}

impl SplashPhase {
    fn heading(self) -> &'static str {
        match self {
            Self::Starting => "STARTING EDITOR",
            _ => "OPENING PROJECT",
        }
    }

    fn steps(self) -> [&'static str; 3] {
        match self {
            Self::Starting => ["Graphics device", "Window", "Project browser"],
            _ => ["Project files", "Scene assets", "GPU sync"],
        }
    }

    fn active(self) -> usize {
        match self {
            Self::Starting | Self::ReadingProject => 0,
            Self::Compiling | Self::UploadingScene => 1,
            Self::WaitingForGpu => 2,
        }
    }

    fn status(self) -> &'static str {
        match self {
            Self::Starting => "Preparing the project browser",
            Self::Compiling => "Building viewport pipelines",
            Self::ReadingProject => "Reading the scene and importing assets",
            Self::UploadingScene => "Preparing the editor and uploading meshes",
            Self::WaitingForGpu => "Waiting for the scene's GPU uploads",
        }
    }
}

fn splash_texture(ctx: &egui::Context, key: &'static str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(key);
    if let Some(texture) = ctx.data(|d| d.get_temp(id)) {
        return Some(texture);
    }
    let art = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?.into_rgba8();
    let texture = ctx.load_texture(key, egui::ColorImage::from_rgba_unmultiplied(
        [art.width() as usize, art.height() as usize], art.as_raw()), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

fn splash_art(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    splash_texture(ctx, "Rust3D loading card", include_bytes!("assets/startup-splash.jpg"))
}

fn splash_backdrop(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    splash_texture(ctx, "Rust3D loading backdrop", include_bytes!("assets/startup-backdrop.jpg"))
}

/// Center-cover the window without distorting the art or letterboxing it.
fn splash_cover_uv(image: egui::Vec2, viewport: egui::Vec2) -> egui::Rect {
    let src = image.x / image.y.max(1.);
    let dst = viewport.x.max(1.) / viewport.y.max(1.);
    let span = if src > dst { egui::vec2(dst / src, 1.) } else { egui::vec2(1., src / dst) };
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), span)
}

fn splash(ctx: &egui::Context, phase: SplashPhase, percent: u8, started: Instant) {
    use egui::{vec2, Align2, FontId, Rect, Stroke};
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG))
        .show(ctx, |ui| {
            let available = ui.max_rect();
            if let Some(backdrop) = splash_backdrop(ctx) {
                let paint = ui.painter().with_clip_rect(available);
                paint.image(backdrop.id(), available, splash_cover_uv(backdrop.size_vec2(), available.size()), C::WHITE);
                // The artwork is pre-softened; darken it slightly without blurring any UI.
                paint.rect_filled(available, 0., C::from_black_alpha(30));
            }
            let scale = (available.width() / SPLASH_SIZE[0]).min(available.height() / SPLASH_SIZE[1]).min(1.);
            let card = Rect::from_center_size(available.center(), vec2(SPLASH_SIZE[0], SPLASH_SIZE[1]) * scale);
            let at = |x, y| card.min + vec2(x, y) * scale;
            let hero = Rect::from_min_max(card.min, at(720., 300.));
            let footer = Rect::from_min_max(hero.left_bottom(), card.max);
            let p = ui.painter().with_clip_rect(card);
            p.rect_filled(hero, 0., C::from_rgb(26, 25, 35));
            if let Some(art) = splash_art(ctx) {
                p.image(art.id(), hero, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)), C::WHITE);
            }
            let amber = C::from_rgb(250, 141, 82);
            let muted = C::from_rgb(153, 162, 180);
            let font = |px| FontId::proportional(px * scale);
            p.rect_filled(footer, 0., C::from_rgb(12, 15, 21));
            p.line_segment([at(0., 300.), at(720., 300.)], Stroke::new(1_f32, C::from_rgb(55, 47, 49)));
            p.rect_stroke(card, 0., Stroke::new(1_f32, TILE), egui::StrokeKind::Inside);
            p.text(at(20., 310.), Align2::LEFT_TOP, "Rust3D", font(25.), C::WHITE);
            p.text(at(20., 346.), Align2::LEFT_TOP, concat!("EDITOR  /  v", env!("CARGO_PKG_VERSION")), font(10.), muted);
            p.text(at(218., 311.), Align2::LEFT_TOP, phase.heading(), font(10.), amber);
            p.text(at(218., 327.), Align2::LEFT_TOP,
                if percent == 100 { "Ready" } else { phase.status() }, font(15.), C::WHITE);
            let progress = if percent == 100 { "100%".into() } else { format!("~{percent}%") };
            p.text(at(696., 323.), Align2::RIGHT_TOP, progress, font(19.), amber);
            let bar = Rect::from_min_max(at(218., 351.), at(696., 355.));
            p.rect_filled(bar, 2. * scale, C::from_rgb(58, 64, 77));
            let width = bar.width() * f32::from(percent) / 100.;
            if width > 0. {
                let filled = Rect::from_min_size(bar.min, vec2(width, bar.height()));
                p.rect_filled(filled, 2. * scale, if percent == 100 {
                    C::from_rgb(115, 169, 147)
                } else { amber });
            }
            let active = if phase == SplashPhase::Starting {
                usize::from(percent >= 24) + usize::from(percent >= 58)
            } else { phase.active() };
            for (i, name) in phase.steps().into_iter().enumerate() {
                let x = 218. + i as f32 * 159.;
                p.text(at(x, 361.), Align2::LEFT_TOP, name, font(10.),
                    if i == active && percent < 100 { C::WHITE } else { muted });
            }
            if started.elapsed() >= Duration::from_secs(5) && percent < 100 {
                p.text(at(692., 361.), Align2::RIGHT_TOP,
                    format!("{}s elapsed", started.elapsed().as_secs()), font(10.), muted);
            }
            #[cfg(test)]
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("test-splash-card"), card);
                d.insert_temp(egui::Id::new("test-splash-phase"), phase);
                d.insert_temp(egui::Id::new("test-splash-percent"), percent);
            });
        });
}
struct Load {
    result: mpsc::Receiver<Result<(editor::Editor, PathBuf, bool)>>,
    stage: Arc<AtomicU8>,
    started: Instant,
    request: Request,
    repair: Option<ContentRelinkPrompt>,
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
    startup_ready: bool,
    splash_visible_since: Instant,
    load_profile: bool,
    first_browser: bool,
    draw_editor: bool,
    leave: Option<Page>,
    switching_project: bool,
    launch_time: Instant,
    timing: bool,
    startup_log: Option<Arc<StartupLog>>,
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
            startup_ready: false,
            splash_visible_since: Instant::now(),
            load_profile: true,
            first_browser: true,
            draw_editor: true,
            leave: None,
            switching_project: false,
            launch_time,
            timing,
            startup_log: profile_path().and_then(|p| StartupLog::open(&p.with_file_name("startup.log")).ok()).map(Arc::new),
        };
        app.log(&format!("Rust3D {} started; renderer backend {:?}", env!("CARGO_PKG_VERSION"), app.gpu.adapter.get_info().backend), launch_time);
        Ok(app)
    }

    fn log(&self, label: &str, since: Instant) {
        if let Some(log) = &self.startup_log {
            log.write("INFO", label, since);
        }
        if self.timing {
            eprintln!(
                "[startup] {label}: {:.1} ms",
                since.elapsed().as_secs_f64() * 1000.
            );
        }
    }

    fn startup_error(&mut self, message: String) {
        if let Some(log) = &self.startup_log {
            log.write("ERROR", &message, self.launch_time);
        }
        self.browser.error = Some(message);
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
        self.start_load_with_repair(request, None, ctx);
    }

    fn start_load_with_repair(
        &mut self, request: Request, repair: Option<(ContentRelinkPrompt, PathBuf)>, ctx: &egui::Context,
    ) {
        self.browser.error = None;
        let retry = request.clone();
        let repair_prompt = repair.as_ref().map(|(prompt, _)| prompt.clone());
        let recovering = matches!(request, Request::Recover(_));
        let (tx, rx) = mpsc::channel();
        let repaint = ctx.clone();
        let started = Instant::now();
        let renderer = self.gpu.clone();
        let stage = Arc::new(AtomicU8::new(0));
        let job_stage = stage.clone();
        let timing = self.timing;
        let startup_log = self.startup_log.clone();
        match std::thread::Builder::new()
            .name("project-loader".into())
            .spawn(move || {
                let result = (|| {
                    if let Some(log) = &startup_log { log.write("INFO", "Reading project and importing assets", started); }
                    if let Some((prompt, donor)) = repair {
                        prompt.missing.restore_from(&donor)?;
                    }
                    let project = request.load()?;
                    if timing {
                        eprintln!(
                            "[startup] Project read and import: {:.1} ms",
                            started.elapsed().as_secs_f64() * 1000.
                        );
                    }
                    let root = project.root.clone();
                    job_stage.store(10, Ordering::Relaxed);
                    repaint.request_repaint();
                    if let Some(log) = &startup_log { log.write("INFO", "Building viewport pipelines", started); }
                    let mut viewport = Viewport::new_with_progress(&renderer, |percent| {
                        job_stage.store(10 + (u16::from(percent) * 60 / 90) as u8, Ordering::Relaxed);
                        repaint.request_repaint();
                    });
                    job_stage.store(73, Ordering::Relaxed);
                    if let Some(log) = &startup_log { log.write("INFO", "Preparing scene and uploading assets", started); }
                    repaint.request_repaint();
                    viewport.outdoor = true;
                    viewport.render([192, 108], &crate::viewport::OrbitCamera::outdoor(), &[]);
                    viewport.outdoor = false;
                    let mut editor = editor::Editor::from_project(viewport, project)?;
                    if recovering {
                        editor.note_recovered_copy();
                    }
                    job_stage.store(90, Ordering::Relaxed);
                    if let Some(log) = &startup_log { log.write("INFO", "Waiting for GPU uploads", started); }
                    repaint.request_repaint();
                    let submitted = renderer.queue.submit([]);
                    let _ = renderer
                        .device
                        .poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
                    Ok((editor, root, recovering))
                })();
                let _ = tx.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.load = Some(Load {
                    result: rx,
                    stage,
                    started,
                    request: retry,
                    repair: repair_prompt,
                });
                ctx.request_repaint();
            }
            Err(err) => self.startup_error(format!("Could not start project load: {err}")),
        }
    }

    fn show_recovery_prompt(&mut self, ctx: &egui::Context) {
        let Some(request) = self.recovery_prompt.take() else { return; };
        let Some(root) = request.recovery_root().map(Path::to_path_buf) else {
            self.start_load(request, ctx);
            return;
        };
        let saved_available = root.join(Project::MANIFEST).is_file();
        let mut choose = None;
        let modal = egui::Modal::new(egui::Id::new("project-recovery")).show(ctx, |ui| {
            ui.heading("Project autosave found");
            ui.label("Recover into a new level so future saves cannot overwrite the original.");
            ui.label("The recovered level uses the existing project Content.");
            let recover = ui.button("Recover as New Level");
            let open_saved = ui.add_enabled(saved_available, egui::Button::new("Open Last Save"));
            #[cfg(test)] ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("test-recover-copy"), recover.rect);
                d.insert_temp(egui::Id::new("test-recover-open-saved"), open_saved.rect);
            });
            if recover.clicked() { choose = Some(true); }
            if open_saved.clicked() { choose = Some(false); }
            ui.button("Cancel").clicked()
        });
        match choose {
            Some(true) => self.start_load(Request::Recover(root), ctx),
            Some(false) => self.start_load(request, ctx),
            None if modal.inner || modal.should_close() => {}
            None => self.recovery_prompt = Some(request),
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        if self.starting {
            self.splash_visible_since = Instant::now();
            self.log("Splash UI frame", self.launch_time);
            splash(ctx, SplashPhase::Starting, 0, self.splash_visible_since);
            self.starting = false;
            ctx.request_repaint();
            return;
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
        if let Some((request, mut prompt)) = self.browser.relink.take() {
            match prompt.show(ctx) {
                RelinkChoice::Waiting => self.browser.relink = Some((request, prompt)),
                RelinkChoice::Cancel => {}
                RelinkChoice::Restore(path) => self.start_load_with_repair(request, Some((prompt, path)), ctx),
            }
            return;
        }
        if let Some(load) = &self.load {
            let stage = load.stage.load(Ordering::Relaxed);
            let phase = match stage {
                0..=9 => SplashPhase::ReadingProject,
                10..=70 => SplashPhase::Compiling,
                71..=89 => SplashPhase::UploadingScene,
                _ => SplashPhase::WaitingForGpu,
            };
            let started = load.started;
            if !self.startup_ready && self.splash_visible_since.elapsed() < BOOT_SPLASH_MIN {
                splash(ctx, phase, project_display_percent(stage, started.elapsed()), started);
                ctx.request_repaint_after(LOADER_TICK);
                return;
            }
            match load.result.try_recv() {
                Ok(result) => {
                    let finished = self.load.take().expect("active load");
                    match result {
                        Ok((editor, root, recovering)) => {
                            if let Err(err) = self.recents.record(&root) {
                                eprintln!("Could not save recent projects: {err:#}");
                            }
                            if let Some(previous) = self.editor.as_mut() {
                                previous.finish_project_switch(recovering.then_some(
                                    (root.as_path(), &crate::project::Level::Main)
                                ));
                            }
                            self.editor = Some(editor);
                            self.switching_project = false;
                            self.draw_editor = true;
                            self.log("Project ready", started);
                            splash(ctx, phase, 100, started);
                            ctx.request_repaint();
                            return;
                        }
                        Err(error) => {
                            let prompt = error.downcast_ref::<crate::project::MissingContentAsset>()
                                .map(|missing| ContentRelinkPrompt::new(missing.clone()))
                                .or_else(|| finished.repair.map(|mut prompt| {
                                    prompt.error = Some(format!("{error:#}"));
                                    prompt
                                }));
                            if let Some(prompt) = prompt {
                                self.browser.relink = Some((finished.request, prompt));
                                ctx.request_repaint();
                                return;
                            }
                            self.startup_error(format!("{error:#}"));
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.load = None;
                    self.startup_error("Project loader stopped unexpectedly".to_owned());
                }
                Err(mpsc::TryRecvError::Empty) => {
                    splash(ctx, phase, project_display_percent(stage, started.elapsed()), started);
                    ctx.request_repaint_after(LOADER_TICK);
                    return;
                }
            }
            // A failure falls through to the browser with its error visible
            // in the same frame, instead of presenting an empty splash frame.
        }
        if !self.startup_ready {
            let elapsed = self.splash_visible_since.elapsed();
            if elapsed < BOOT_SPLASH_MIN && self.browser.error.is_none() && self.editor.is_none() {
                splash(ctx, SplashPhase::Starting, boot_display_percent(elapsed), self.splash_visible_since);
                ctx.request_repaint_after(LOADER_TICK);
                return;
            }
            self.startup_ready = true;
            use egui::ViewportCommand::{Decorations, InnerSize, Maximized, MinInnerSize, Resizable};
            ctx.send_viewport_cmd(MinInnerSize(egui::vec2(800., 570.)));
            ctx.send_viewport_cmd(InnerSize(egui::vec2(1136., 680.)));
            ctx.send_viewport_cmd(Decorations(true));
            ctx.send_viewport_cmd(Resizable(true));
            ctx.send_viewport_cmd(Maximized(true));
            if self.editor.is_none() && self.browser.error.is_none() {
                splash(ctx, SplashPhase::Starting, 100, self.splash_visible_since);
                ctx.request_repaint();
                return;
            }
        }
        // Drop the old texture only after the frame that drew it has been submitted.
        if let Some(page) = self.leave.take() {
            self.switching_project = true;
            self.browser.page = page;
            self.browser.error = None;
        }
        if !self.switching_project && self.editor.is_some() {
            self.editor.as_mut().unwrap().draw(ctx);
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
            if self.switching_project {
                if ctx.input(|i| i.viewport().close_requested()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.switching_project = false;
                    ctx.request_repaint();
                    return;
                }
                let back = egui::TopBottomPanel::bottom("project_manager_back").show(ctx, |ui| {
                    let back = ui.button("Back to Editor");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("manager-back"), back.rect));
                    back.clicked()
                }).inner;
                if back {
                    self.switching_project = false;
                    ctx.request_repaint();
                    return;
                }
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
    fn startup_log_records_local_events_and_rotates_at_the_limit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("startup.log");
        let log = StartupLog::open(&path)?;
        log.write("ERROR", "Renderer stage\nfailed", Instant::now());
        let first = fs::read_to_string(&path)?;
        assert!(first.contains("ERROR") && first.contains("Renderer stage failed"));
        drop(log);
        fs::write(&path, vec![b'x'; STARTUP_LOG_LIMIT as usize])?;
        let log = StartupLog::open(&path)?;
        log.write("INFO", "Project ready", Instant::now());
        assert_eq!(fs::metadata(dir.path().join("startup.previous.log"))?.len(), STARTUP_LOG_LIMIT);
        assert!(fs::read_to_string(&path)?.contains("Project ready"));
        Ok(())
    }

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
    fn project_manager_filters_sorts_and_creates_basic_without_changing_blank() -> Result<()> {
        let root = tempfile::tempdir()?;
        let blank = Project::create_with_starter(root.path(), "Zebra", Starter::Blank)?;
        let basic = Project::create_with_starter(root.path(), "Alpha", Starter::Basic)?;
        assert!(blank.actors.is_empty());
        assert!(blank.sequence.camera_cuts().is_empty());
        let reopened = Project::open_existing(&basic.root)?;
        assert_eq!(reopened.actors.len(), 4);
        let camera = reopened.sequence.cut_at(0).unwrap();
        assert!(reopened.actors[camera].is_camera());
        assert!(reopened.terrain_record().is_none());
        let mut recents = Recents::default();
        recents.record(&basic.root)?;
        recents.record(&blank.root)?;
        let mut browser = Browser::default();
        assert_eq!(browser.filtered_projects(&recents), [&blank.root, &basic.root]);
        browser.sort_projects_by_name = true;
        assert_eq!(browser.filtered_projects(&recents), [&basic.root, &blank.root]);
        browser.project_filter = "ZEb".into();
        assert_eq!(browser.filtered_projects(&recents), [&blank.root]);
        browser.project_filter = "no match".into();
        assert!(browser.filtered_projects(&recents).is_empty());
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
        assert_eq!(browser.template, Starter::Blank);
        let basic = widget("template-basic").center();
        frame(&mut browser, vec![egui::Event::PointerMoved(basic), button(basic, true)]);
        frame(&mut browser, vec![button(basic, false)]);
        assert_eq!(browser.template, Starter::Basic);
        let blank = widget("template-blank").center();
        frame(
            &mut browser,
            vec![egui::Event::PointerMoved(blank), button(blank, true)],
        );
        frame(&mut browser, vec![button(blank, false)]);
        assert_eq!(browser.template, Starter::Blank);
    }

    #[test]
    fn splash_estimates_advance_without_reaching_ready_before_success() {
        let early = boot_display_percent(Duration::from_millis(100));
        let late = boot_display_percent(Duration::from_millis(500));
        assert!(0 < early && early < late && late < 100);
        for stage in [0, 10, 68, 73, 90] {
            let a = project_display_percent(stage, Duration::from_millis(100));
            let b = project_display_percent(stage, Duration::from_secs(2));
            let c = project_display_percent(stage, Duration::from_secs(60));
            assert!(stage <= a && a <= b && b <= c && c < 100);
        }
        for stage in 0..98 {
            assert!(project_display_percent(stage, Duration::from_secs(60))
                <= project_display_percent(stage + 1, Duration::from_secs(60)));
        }
    }

    #[test]
    fn splash_backdrop_crops_wide_and_tall_windows_without_stretching() {
        let image = egui::vec2(1600., 900.);
        let wide = splash_cover_uv(image, egui::vec2(2400., 900.));
        let tall = splash_cover_uv(image, egui::vec2(720., 900.));
        for crop in [wide, tall] {
            assert_eq!(crop.center(), egui::pos2(0.5, 0.5));
            assert!(crop.min.x >= 0. && crop.min.y >= 0. && crop.max.x <= 1. && crop.max.y <= 1.);
        }
        assert!((wide.width() * image.x / (wide.height() * image.y) - 2400. / 900.).abs() < 1e-5);
        assert!((tall.width() * image.x / (tall.height() * image.y) - 720. / 900.).abs() < 1e-5);
    }

    #[test]
    #[ignore = "native wgpu; opens a project through the actual relink dialog"]
    fn launcher_restores_missing_content_and_opens_the_original_level() -> Result<()> {
        let ctx = egui::Context::default();
        editor::theme(&ctx);
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "Relink UI")?;
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
        let index = project.import(&source)?;
        project.place(index)?;
        project.save()?;
        let root = project.root.clone();
        let integrity = fs::read(root.join(Project::MANIFEST))?;
        let donor = temp.path().join("Archived Content");
        fs::rename(root.join("Content"), &donor)?;
        let mut app = Launcher {
            gpu: crate::editor::tests::offscreen_gpu()?, editor: None,
            browser: Browser::default(), recents: Recents::load(Some(temp.path().join("recents.json"))),
            load: None, recovery_prompt: None, direct: None, starting: false, startup_ready: true,
            splash_visible_since: Instant::now(), load_profile: false, first_browser: false,
            draw_editor: false, leave: None, switching_project: false, launch_time: Instant::now(),
            timing: false, startup_log: None,
        };
        let draw = |app: &mut Launcher, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960., 640.))),
                events, ..Default::default()
            }, |ctx| app.frame(ctx));
        };
        let pump = |app: &mut Launcher| {
            let deadline = Instant::now() + Duration::from_secs(150);
            while app.load.is_some() && Instant::now() < deadline {
                draw(app, vec![]);
                std::thread::sleep(Duration::from_millis(8));
            }
            assert!(app.load.is_none(), "project loader did not finish");
        };
        app.open(Request::Open(root.clone()), &ctx);
        pump(&mut app);
        assert!(app.editor.is_none());
        let (_, prompt) = app.browser.relink.as_mut().context("no repair action for missing Content")?;
        prompt.donor = donor.display().to_string();
        draw(&mut app, vec![]);
        draw(&mut app, vec![]);
        let point = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-relink-restore")))
            .context("missing Restore and Open action")?.center();
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(point), egui::Event::PointerButton {
                pos: point, button: egui::PointerButton::Primary, pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert!(app.load.is_some(), "restore action did not start");
        pump(&mut app);
        assert!(app.editor.is_some() && app.browser.relink.is_none(), "{:?}", app.browser.error);
        assert_eq!(fs::read(root.join(Project::MANIFEST))?, integrity);
        let name = &project.assets[index].file;
        assert_eq!(fs::read(root.join("Content").join(name))?, fs::read(donor.join(name))?);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu; exercises project recovery from dialog through reopen"]
    fn recovery_dialog_opens_new_level_and_preserves_original_save() -> Result<()> {
        let ctx = egui::Context::default();
        editor::theme(&ctx);
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "Recovery")?;
        let root = project.root.clone();
        let saved = fs::read(root.join(Project::MANIFEST))?;
        project.place_scene_actor(crate::project::SceneActorKind::Empty, glam::Vec3::ZERO)?;
        assert!(project.save_recovery()?);
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let mut app = Launcher {
            gpu, editor: None, browser: Browser::default(),
            recents: Recents::load(Some(temp.path().join("recents.json"))),
            load: None, recovery_prompt: None, direct: None, starting: false, startup_ready: true,
            splash_visible_since: Instant::now(), load_profile: false, first_browser: false,
            draw_editor: false, leave: None, switching_project: false,
            launch_time: Instant::now(), timing: false, startup_log: None,
        };
        app.open(Request::Open(root.clone()), &ctx);
        assert!(app.recovery_prompt.is_some() && app.load.is_none());
        let draw = |app: &mut Launcher, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960., 640.))),
                events, ..Default::default()
            }, |ctx| app.frame(ctx));
        };
        draw(&mut app, vec![]);
        draw(&mut app, vec![]);
        let point = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-recover-copy")))
            .context("missing recovery option")?.center();
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(point), egui::Event::PointerButton {
                pos: point, button: egui::PointerButton::Primary, pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert!(app.recovery_prompt.is_none() && app.load.is_some());
        let deadline = Instant::now() + Duration::from_secs(120);
        while app.load.is_some() && Instant::now() < deadline {
            draw(&mut app, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.load.is_none() && app.editor.is_some(), "{:?}", app.browser.error);
        let original = Project::open_existing(&root)?;
        let copy = original.open_level(&crate::project::Level::named("Main Recovered")?, false)?;
        assert_eq!(copy.actors.len(), 1);
        assert!(original.actors.is_empty());
        assert_eq!(fs::read(root.join(Project::MANIFEST))?, saved);
        assert_eq!(Project::open_recovery(&root)?.actors.len(), 1);
        Ok(())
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
            startup_ready: false,
            splash_visible_since: Instant::now(),
            load_profile: false,
            first_browser: true,
            draw_editor: true,
            leave: None,
            switching_project: false,
            launch_time: Instant::now(),
            timing: true,
            startup_log: Some(Arc::new(StartupLog::open(&temp.path().join("startup.log"))?)),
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
        assert_eq!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent"))), Some(0));
        assert!(app.editor.is_none() && app.load.is_none() && !app.starting);
        let card = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("test-splash-card"))).unwrap();
        assert_eq!(card.center(), egui::pos2(width as f32 / 2., height as f32 / 2.));
        assert!(splash_art(&ctx).is_some());
        let backdrop = splash_backdrop(&ctx).expect("embedded loading artwork");
        assert!(backdrop.size()[0] > backdrop.size()[1]);
        assert_eq!(splash_backdrop(&ctx).unwrap().id(), backdrop.id());
        assert_eq!(ctx.data(|d| d.get_temp::<SplashPhase>(egui::Id::new("test-splash-phase"))), Some(SplashPhase::Starting));
        if let Some(path) = std::env::var_os("RUST3D_SPLASH_CAPTURE") {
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
        app.splash_visible_since = Instant::now() - Duration::from_millis(260);
        let progressing = frame(&mut app, vec![]);
        assert!(!app.startup_ready && app.first_browser);
        assert!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent")))
            .is_some_and(|p| p > 0 && p < 100));
        if let Some(path) = std::env::var_os("RUST3D_PROGRESS_CAPTURE") {
            snapshot(&state, &ctx, progressing, textures.borrow().clone(), [width, height], path)?;
        }
        app.splash_visible_since = Instant::now() - BOOT_SPLASH_MIN;
        frame(&mut app, vec![]);
        assert!(app.startup_ready && app.first_browser);
        assert_eq!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent"))), Some(100));
        frame(&mut app, vec![]);
        assert!(!app.first_browser, "project browser must not wait for viewport pipelines");
        click(&mut frame, &mut app, "manager-new");
        assert!(app.browser.page == Page::New);
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, "template-outdoor");
        assert_eq!(app.browser.template, Starter::Outdoor);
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
            let deadline = Instant::now() + std::time::Duration::from_secs(120);
            while app.load.is_some() && Instant::now() < deadline {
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
        assert!(created.outdoor && created.actors.len() == 6);
        assert_eq!(app.recents.entries, [root.clone()]);
        app.leave = Some(Page::Recent);
        app.browser.open_path = root.join(Project::MANIFEST).display().to_string();
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(app.editor.is_some() && app.switching_project);
        click(&mut frame, &mut app, "manager-back");
        assert!(app.editor.is_some() && !app.switching_project);
        app.leave = Some(Page::Recent);
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, "manager-submit");
        pump(&mut frame, &mut app);
        assert!(app.editor.is_some() && !app.switching_project, "{:?}", app.browser.error);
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
        click(&mut frame, &mut app, "test-recover-copy");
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

        let restored = Project::open_existing(&root)?.open_level(
            &crate::project::Level::named("Main Recovered")?, false)?;
        assert_eq!(restored.actors[0].name, "Recovered Landscape");

        // Direct opening shares the compact splash; the project browser must
        // never appear in between, and only the worker can finish the loader.
        app.editor = None;
        app.startup_ready = false;
        app.starting = true;
        app.first_browser = true;
        app.direct = Some(root.clone());
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(app.recovery_prompt.is_some());
        click(&mut frame, &mut app, "test-recover-open-saved");
        frame(&mut app, vec![]);
        assert!(app.load.is_some() && app.editor.is_none());
        assert!(!app.startup_ready && app.first_browser);
        assert!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent")))
            .is_some_and(|p| p < 100));
        app.splash_visible_since = Instant::now() - BOOT_SPLASH_MIN;
        pump(&mut frame, &mut app);
        assert!(app.editor.is_some(), "{:?}", app.browser.error);
        assert!(app.first_browser);
        assert_eq!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent"))), Some(100));
        frame(&mut app, vec![]);
        assert!(app.startup_ready && app.first_browser && !app.draw_editor);

        // A broken direct-open goes straight to the browser with a useful
        // error, never reports Ready, and doesn't prevent a subsequent open.
        let broken = temp.path().join("Broken");
        fs::create_dir(&broken)?;
        let bad_manifest = broken.join(Project::MANIFEST);
        fs::write(&bad_manifest, b"{not valid json")?;
        app.editor = None;
        app.startup_ready = false;
        app.starting = true;
        app.first_browser = true;
        app.direct = Some(bad_manifest);
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(app.load.is_some());
        assert!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent")))
            .is_some_and(|p| p < 100));
        app.splash_visible_since = Instant::now() - BOOT_SPLASH_MIN;
        pump(&mut frame, &mut app);
        assert!(app.startup_ready && !app.first_browser && app.editor.is_none());
        assert!(app.browser.error.as_deref().is_some_and(|error|
            error.to_ascii_lowercase().contains("scene manifest")), "{:?}", app.browser.error);
        assert!(ctx.data(|d| d.get_temp::<u8>(egui::Id::new("test-splash-percent")))
            .is_some_and(|p| p < 100));
        assert_eq!(app.recents.entries, [root.clone()]);
        app.open(Request::Open(root), &ctx);
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, "test-recover-open-saved");
        pump(&mut frame, &mut app);
        assert!(app.editor.is_some() && app.browser.error.is_none(), "{:?}", app.browser.error);
        Ok(())
    }
}
