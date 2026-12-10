mod audio;
mod blueprint;
mod editor;
mod import;
mod landscape;
mod launcher;
mod light_bake;
mod mesh;
mod model_export;
mod modeling;
mod mouth;
mod particles;
mod physics;
mod pose_ik;
mod project;
mod rig;
mod sequence;
mod settings;
mod viewport;

fn main() -> eframe::Result {
    let launch_time = std::time::Instant::now();
    let mut path = None;
    let mut timing = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--startup-timing" {
            timing = true;
        } else if arg == "--help" || arg == "-h" {
            println!("Usage: rust-engine-5 [--startup-timing] [PROJECT_DIRECTORY_OR_SCENE_FILE]");
            return Ok(());
        } else if path.is_none() {
            path = Some(std::path::PathBuf::from(arg));
        } else {
            eprintln!("Expected at most one project path. Use --help for usage.");
            std::process::exit(2);
        }
    }
    eframe::run_native(
        "Rust Engine 5",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            viewport: eframe::egui::ViewportBuilder::default()
                .with_inner_size([1136., 680.])
                .with_position([32., 32.])
                .with_min_inner_size([800., 570.]),
            ..Default::default()
        },
        Box::new(move |cc| {
            Ok(Box::new(launcher::Launcher::new(
                cc,
                path,
                launch_time,
                timing,
            )?))
        }),
    )
}
