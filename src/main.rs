mod alpha_mips;
mod audio;
mod blueprint;
mod widget_blueprint;
mod clip_retarget;
mod editor;
mod engine_integrations;
mod environment_probe;
mod exr;
mod gltf_package;
mod import;
mod landscape;
mod launcher;
mod light_bake;
mod lut_cube;
mod material_mips;
mod texture_telemetry;
mod mesh;
mod mesh_terrain;
mod model_export;
mod usd_export;
mod modeling;
mod mouth;
mod particles;
mod physics;
mod gameplay;
mod game_course;
mod pose_ik;
mod pose_library;
mod project;
mod rig;
mod room_light;
mod season;
mod sequence;
mod skeleton;
mod settings;
mod viewport;
mod water;
mod weather;

fn main() -> eframe::Result {
    let launch_time = std::time::Instant::now();
    let mut path = None;
    let mut mrq_queue = None;
    let mut resume_frames = false;
    let mut bake_room = false;
    let mut timing = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--startup-timing" {
            timing = true;
        } else if arg == "--resume-frames" {
            resume_frames = true;
        } else if arg == "--bake-room" {
            bake_room = true;
        } else if arg == "--mrq" {
            let Some(q) = args.next() else {
                eprintln!("Expected path to .mrq.json after --mrq.");
                std::process::exit(2);
            };
            mrq_queue = Some(std::path::PathBuf::from(q));
        } else if arg == "--help" || arg == "-h" {
            println!("Usage: rust3d [--startup-timing] [PROJECT_DIRECTORY_OR_SCENE_FILE]\n       rust3d --mrq <queue.mrq.json> [--resume-frames] [PROJECT_DIRECTORY_OR_SCENE_FILE]\n       rust3d --bake-room PROJECT_DIRECTORY_OR_SCENE_FILE");
            return Ok(());
        } else if path.is_none() {
            path = Some(std::path::PathBuf::from(arg));
        } else {
            eprintln!("Expected at most one project path. Use --help for usage.");
            std::process::exit(2);
        }
    }
    if resume_frames && mrq_queue.is_none() {
        eprintln!("--resume-frames requires --mrq.");
        std::process::exit(2);
    }
    if bake_room {
        let Some(project_path) = path.as_deref().filter(|_| mrq_queue.is_none()) else {
            eprintln!("--bake-room requires one existing project and cannot be combined with --mrq.");
            std::process::exit(2);
        };
        if let Err(err) = editor::run_headless_room_bake(project_path) {
            eprintln!("Room bake failed: {err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(queue_path) = mrq_queue {
        if let Err(err) = editor::run_headless_mrq(&queue_path, path.as_deref(), resume_frames) {
            eprintln!("MRQ batch render failed: {err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size(launcher::SPLASH_SIZE)
        .with_decorations(false)
        .with_resizable(false);
    if let Ok(icon) = image::load_from_memory_with_format(
        include_bytes!("assets/rust3d-icon.png"),
        image::ImageFormat::Png,
    ) {
        let icon = icon.into_rgba8();
        let (width, height) = icon.dimensions();
        viewport = viewport.with_icon(eframe::egui::IconData {
            rgba: icon.into_raw(),
            width,
            height,
        });
    }
    eframe::run_native(
        "Rust3D",
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            centered: true,
            wgpu_options: native_graphics(),
            viewport,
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

fn native_graphics() -> egui_wgpu::WgpuConfiguration {
    #[cfg(windows)]
    {
        let mut config = egui_wgpu::WgpuConfiguration::default();
        if wgpu::Backends::from_env().is_none() {
            if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
                // Prefer DX12 hardware for a Windows scene that may contain water.
                // Preserve Vulkan fallback and explicit WGPU_BACKEND overrides.
                setup.native_adapter_selector = Some(std::sync::Arc::new(|adapters, surface| {
                    adapters
                        .iter()
                        .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
                        .max_by_key(|adapter| {
                            let info = adapter.get_info();
                            let hardware = match info.device_type {
                                wgpu::DeviceType::DiscreteGpu => 3,
                                wgpu::DeviceType::IntegratedGpu => 2,
                                wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 1,
                                wgpu::DeviceType::Cpu => 0,
                            };
                            hardware
                                + if hardware > 0 && info.backend == wgpu::Backend::Dx12 {
                                    4
                                } else {
                                    0
                                }
                        })
                        .cloned()
                        .ok_or_else(|| "No graphics adapter supports this window".to_string())
                }));
            }
        }
        config
    }
    #[cfg(not(windows))]
    egui_wgpu::WgpuConfiguration::default()
}
