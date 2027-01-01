//! Per-device presentation preference. eframe creates the window surface
//! before a project is selected. This is not a movie or workspace setting.
use anyhow::{Context, Result};
use eframe::egui;
use std::{fs, io::Write, path::Path, sync::OnceLock};

fn path() -> Option<std::path::PathBuf> {
    crate::launcher::profile_path().map(|p| p.with_file_name("vsync.json"))
}

fn read(file: &Path) -> bool {
    // A missing or broken setting never prevents opening the editor or player.
    use std::io::Read;
    let mut data = Vec::new();
    fs::File::open(file).ok()
        .and_then(|f| f.take(65).read_to_end(&mut data).ok())
        .filter(|&n| n <= 64)
        .and_then(|_| serde_json::from_slice::<bool>(&data).ok())
        .unwrap_or(true)
}

fn save(file: &Path, value: bool) -> Result<()> {
    let parent = file.parent().context("No settings directory")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(tmp, "{value}")?;
    tmp.persist(file)?;
    Ok(())
}

fn mode(enabled: bool) -> wgpu::PresentMode {
    if enabled { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync }
}

fn at_launch() -> bool {
    static LAUNCH: OnceLock<bool> = OnceLock::new();
    *LAUNCH.get_or_init(|| path().as_deref().is_none_or(read))
}

pub(crate) fn present_mode() -> wgpu::PresentMode {
    mode(at_launch())
}

pub(crate) fn menu(ui: &mut egui::Ui) {
    let Some(file) = path() else {
        ui.add_enabled(false, egui::Label::new("VSync: On (no profile directory)"));
        return;
    };
    draw_switch(ui, &file, at_launch());
}

fn draw_switch(ui: &mut egui::Ui, file: &Path, running: bool) -> egui::Response {
    let id = egui::Id::new("rust3d-device-vsync");
    let mut saved = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(running);
    let mut requested = saved;
    let response = ui.checkbox(&mut requested, "VSync (next launch)")
        .on_hover_text("For the editor and standalone games on this device. Off may tear or fall back to synchronized presentation. Movie FPS is unchanged.");
    if response.changed() {
        match save(file, requested) {
            Ok(()) => {
                saved = requested;
                ui.ctx().data_mut(|d| {
                    d.insert_temp(id, saved);
                    d.remove::<String>(id.with("error"));
                });
            }
            Err(e) => ui.ctx().data_mut(|d| d.insert_temp(id.with("error"), format!("Cannot save VSync: {e}"))),
        }
    }
    if saved != running {
        ui.small("Restart Rust3D to apply VSync.");
    }
    if let Some(error) = ui.ctx().data(|d| d.get_temp::<String>(id.with("error"))) {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    response
}

#[test]
fn vsync_defaults_to_safe_presentation_and_round_trips() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("vsync.json");
    assert_eq!(mode(read(&file)), wgpu::PresentMode::AutoVsync);
    save(&file, false)?;
    assert_eq!(mode(read(&file)), wgpu::PresentMode::AutoNoVsync);
    save(&file, true)?;
    assert!(read(&file));
    fs::write(&file, "false garbage")?;
    assert!(read(&file));
    Ok(())
}

#[test]
fn vsync_checkbox_saves_for_next_launch_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("vsync.json");
    let ctx = egui::Context::default();
    let frame = |events| {
        let mut center = egui::Pos2::ZERO;
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                center = draw_switch(ui, &file, true).rect.center();
            });
        });
        center
    };
    let pos = frame(vec![]);
    assert!(!file.exists());
    for expected in [false, true] {
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(read(&file), expected);
    }
    Ok(())
}
