mod editor;
mod import;
mod mesh;
mod project;
mod viewport;

fn main() -> eframe::Result {
    let root = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "workspace".into());
    eframe::run_native(
        "Rust Engine 5",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: eframe::egui::ViewportBuilder::default()
                .with_inner_size([1360., 850.])
                .with_min_inner_size([800., 570.]),
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(editor::Editor::new(cc, root)?))),
    )
}

mod sequence;
mod settings;
