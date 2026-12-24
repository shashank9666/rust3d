mod alpha_mips;
mod audio;
mod blueprint;
mod widget_blueprint;
mod clip_retarget;
mod editor;
mod engine_integrations;
mod environment_probe;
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
    let mut timing = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--startup-timing" {
            timing = true;
        } else if arg == "--help" || arg == "-h" {
            println!("Usage: rust3d [--startup-timing] [PROJECT_DIRECTORY_OR_SCENE_FILE]");
            return Ok(());
        } else if path.is_none() {
            path = Some(std::path::PathBuf::from(arg));
        } else {
            eprintln!("Expected at most one project path. Use --help for usage.");
            std::process::exit(2);
        }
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
