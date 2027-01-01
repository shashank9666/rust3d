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
mod play_world;
mod headless;
mod game_course;
mod actor_classes;
mod play_package;
mod pose_ik;
mod pose_library;
mod presentation;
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
    let mut play_package = false;
    let mut timing = false;
    let mut headless = false;
    let mut replay = None;
    let mut ticks = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--headless" {
            headless = true;
        } else if arg == "--ticks" {
            let Some(value) = args.next().and_then(|s| s.to_str()?.parse::<u32>().ok()).filter(|_| ticks.is_none()) else {
                eprintln!("Expected one unsigned integer after --ticks.");
                std::process::exit(2);
            };
            ticks = Some(value);
        } else if arg == "--replay" {
            let Some(value) = args.next().filter(|_| replay.is_none()) else {
                eprintln!("Expected one input file after --replay.");
                std::process::exit(2);
            };
            replay = Some(std::path::PathBuf::from(value));
        } else if arg == "--startup-timing" {
            timing = true;
        } else if arg == "--resume-frames" {
            resume_frames = true;
        } else if arg == "--play-package" {
            play_package = true;
        } else if arg == "--bake-room" {
            bake_room = true;
        } else if arg == "--mrq" {
            let Some(q) = args.next() else {
                eprintln!("Expected path to .mrq.json after --mrq.");
                std::process::exit(2);
            };
            mrq_queue = Some(std::path::PathBuf::from(q));
        } else if arg == "--help" || arg == "-h" {
            println!("Usage: rust3d [--startup-timing] [PROJECT_DIRECTORY_OR_SCENE_FILE]\n       rust3d --mrq <queue.mrq.json> [--resume-frames] [PROJECT_DIRECTORY_OR_SCENE_FILE]\n       rust3d --bake-room PROJECT_DIRECTORY_OR_SCENE_FILE\n       rust3d --play-package PROJECT_DIRECTORY_OR_SCENE_FILE\n       rust3d --headless [--ticks N | --replay INPUT.json] PROJECT_DIRECTORY_OR_SCENE_FILE");
            return Ok(());
        } else if path.is_none() {
            path = Some(std::path::PathBuf::from(arg));
        } else {
            eprintln!("Expected at most one project path. Use --help for usage.");
            std::process::exit(2);
        }
    }
    let current_exe = std::env::current_exe().ok();
    let is_installed_game = current_exe.as_ref().and_then(|exe| exe.file_name())
        .is_some_and(|name| name.eq_ignore_ascii_case("Play.exe"));
    if headless || ticks.is_some() || replay.is_some() {
        if !headless || play_package || is_installed_game || bake_room || mrq_queue.is_some()
            || resume_frames || timing || path.is_none() || (ticks.is_some() && replay.is_some())
        {
            eprintln!("Usage: rust3d --headless [--ticks N | --replay INPUT.json] PROJECT_DIRECTORY_OR_SCENE_FILE");
            std::process::exit(2);
        }
        if !headless::run(path.as_deref().unwrap(), replay.as_deref(), ticks) {
            std::process::exit(1);
        }
        return Ok(());
    }
    if play_package || is_installed_game {
        if resume_frames || mrq_queue.is_some() || bake_room || (!play_package && path.is_some()) {
            return Err(eframe::Error::AppCreation("A packaged game cannot run editor or render queue commands".into()));
        }
        let project_path = if play_package {
            path
        } else {
            current_exe.as_deref().and_then(play_package::bundled_project_for)
        };
        let result = project_path.map_or_else(|| Err(eframe::Error::AppCreation(
            "Game data was not found. Keep Play.exe beside the Rust3DGame folder, or pass a project to --play-package.".into())),
            run_game);
        #[cfg(windows)]
        if is_installed_game {
            if let Err(error) = &result {
                rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error)
                    .set_title("Could not start game").set_description(error.to_string()).show();
            }
        }
        return result;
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
    let config = egui_wgpu::WgpuConfiguration {
        present_mode: presentation::present_mode(),
        ..Default::default()
    };
    #[cfg(windows)]
    {
        let mut config = config;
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
    config
}

fn run_game(path: std::path::PathBuf) -> eframe::Result {
    use eframe::egui;
    let title = game_course::Course::load(project::Project::workspace_path(&path))
        .and_then(|course| course.ok_or_else(|| anyhow::anyhow!("The game project has no play-course.json")))
        .map_err(|error| eframe::Error::AppCreation(error.into_boxed_dyn_error()))?.title;
    eframe::run_native(
        &title,
        eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            centered: true,
            wgpu_options: native_graphics(),
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1280., 720.])
                .with_min_inner_size([640., 360.]),
            ..Default::default()
        },
        Box::new(move |cc| {
            let gpu = cc.wgpu_render_state.as_ref()
                .ok_or("The packaged game needs a wgpu graphics adapter")?;
            editor::theme(&cc.egui_ctx);
            let game = editor::StandaloneGame::open(gpu, &path)
                .map_err(|error| error.into_boxed_dyn_error())?;
            Ok(Box::new(game))
        }),
    )
}
