use super::*;
use anyhow::{Context, Result};

#[test]
#[ignore = "native wgpu adapter required; optionally set RUST_ENGINE_5_CAPTURE to a PNG path"]
fn editor_import_place_save_reopen_and_draw() -> Result<()> {
    const W: u32 = 1360;
    const H: u32 = 850;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let adapter =
        pollster::block_on(instance.request_adapter(&Default::default())).context("adapter")?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let state = egui_wgpu::RenderState {
        adapter,
        available_adapters: vec![],
        renderer: std::sync::Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &device, format, None, 1, false,
        ))),
        device,
        queue,
        target_format: format,
    };
    let context = egui::Context::default();
    theme(&context);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import");
    let raw = || egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(W as f32, H as f32),
        )),
        ..Default::default()
    };
    let mut input = raw();
    for file in [
        "quad.obj",
        "triangle.vrm",
        "triangle.fbx",
        "binary-triangle.fbx",
        "triangle.glb",
    ] {
        input.dropped_files.push(egui::DroppedFile {
            path: Some(fixtures.join(file)),
            ..Default::default()
        });
    }
    let mut textures = egui::TexturesDelta::default();
    let mut frame = |app: &mut Editor, input: egui::RawInput| {
        let output = context.run(input, |ctx| app.draw(ctx));
        textures.append(output.textures_delta);
        output.shapes
    };
    frame(&mut app, input);
    anyhow::ensure!(
        app.project.assets.len() == 5,
        "not all formats were imported: {}",
        app.status.1
    );
    assert!(app.project.actors.is_empty());
    frame(&mut app, raw());
    frame(&mut app, raw());
    for press in [true, false] {
        let p = context
            .data(|d| d.get_temp::<Rect>(egui::Id::new("test-add-to-scene")))
            .context("missing Add button")?
            .center();
        let mut i = raw();
        i.events = vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: press,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        frame(&mut app, i);
    }
    assert_eq!(app.project.actors.len(), 1);
    assert_eq!(app.selected_actor, Some(0));
    let mut save = raw();
    save.events = vec![egui::Event::Key {
        key: egui::Key::S,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }];
    frame(&mut app, save);
    assert!(!app.dirty, "save action failed: {}", app.status.1);
    let restored = Project::open(dir.path())?;
    assert_eq!(restored.assets.len(), 5);
    assert_eq!(restored.actors.len(), 1);
    assert_eq!(restored.actors[0].asset, 4);
    // Exercise a real keyboard shortcut and the on-screen Apply button.
    let mut input = raw();
    input.events.push(egui::Event::Key {
        key: egui::Key::E,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND.plus(egui::Modifiers::ALT),
    });
    frame(&mut app, input);
    assert!(app.preferences.is_some());
    let current = app.settings.translation_step;
    app.preferences.as_mut().unwrap().translation_step = 2.5;
    assert_eq!(
        app.settings.translation_step, current,
        "draft must not apply early"
    );
    frame(&mut app, raw());
    frame(&mut app, raw());
    let pos = context
        .data(|d| d.get_temp::<Rect>(egui::Id::new("test-preferences-apply")))
        .context("missing Preferences Apply button")?
        .center();
    for pressed in [true, false] {
        let mut input = raw();
        input.events = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        frame(&mut app, input);
    }
    assert!(
        app.preferences.is_none() && app.status.0,
        "settings failed to apply: {}",
        app.status.1
    );
    assert_eq!(app.settings.translation_step, 2.5);
    let saved_settings = EditorSettings::load(&dir.path().join("editor-preferences.json"))?;
    assert_eq!(saved_settings, app.settings);
    assert_eq!(
        snapped(-3.9, Some(saved_settings.translation_step), -100. ..=100.),
        -5.
    );
    assert_eq!(snapped(-3.9, None, -100. ..=100.), -3.9);

    // Import Into Level places the valid files and reports failures without duplicating the original.
    let count = app.project.actors.len();
    app.import_paths(
        vec![fixtures.join("missing.obj"), fixtures.join("quad.obj")],
        true,
    );
    assert_eq!(app.project.actors.len(), count + 1);
    assert_eq!(app.project.assets.len(), 6);
    assert!(!app.status.0 && app.status.1.contains("Imported 1 file(s)"));
    app.toggle_sequencer();
    frame(&mut app, raw());
    frame(&mut app, raw());
    let click = |p: Pos2, pressed| {
        let mut input = raw();
        input.events = vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        input
    };
    let widget = |name| {
        context
            .data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
            .unwrap()
    };
    let selected = app.selected_actor.unwrap();
    for name in ["test-seq-add", "test-seq-key"] {
        let p = widget(name).center();
        frame(&mut app, click(p, true));
        frame(&mut app, click(p, false));
        frame(&mut app, raw());
    }
    assert!(app.project.sequence.tracks[&selected].contains_key(&0));
    let ruler = widget("test-seq-ruler");
    let ruler_point = |at| {
        Pos2::new(
            ruler.left()
                + 5.
                + (ruler.width() - 10.) * at as f32 / crate::sequence::LAST_FRAME as f32,
            ruler.center().y,
        )
    };
    let p = ruler_point(48);
    frame(&mut app, click(p, true));
    frame(&mut app, click(p, false));
    assert_eq!(app.transport.frame(), 48);
    let mut draft = app.project.actors[selected].clone();
    draft.position.x = 4.;
    app.pose_draft = Some((selected, 48, Pose::capture(&draft)));
    let p = widget("test-seq-key").center();
    frame(&mut app, click(p, true));
    frame(&mut app, click(p, false));
    assert!(app.pose_draft.is_none());
    let p = ruler_point(24);
    frame(&mut app, click(p, true));
    frame(&mut app, click(p, false));
    assert_eq!(app.transport.frame(), 24);
    let mut pose = app.project.actors[selected].clone();
    app.animated_pose(selected).unwrap().apply(&mut pose);
    assert_eq!(pose.position.x, 2.);
    assert_eq!(app.project.actors[selected].position.x, 0.);
    let play = widget("test-seq-play").center();
    frame(&mut app, click(play, true));
    frame(&mut app, click(play, false));
    assert!(app.transport.playing);
    for _ in 0..8 {
        frame(&mut app, raw());
    }
    assert!(app.transport.frame() > 24);
    frame(&mut app, click(play, true));
    frame(&mut app, click(play, false));
    assert!(!app.transport.playing);
    let p = ruler_point(24);
    frame(&mut app, click(p, true));
    frame(&mut app, click(p, false));
    assert!(app.save());
    let reopened = Project::open(dir.path())?;
    assert_eq!(
        reopened.sequence.sample(selected, 24),
        app.animated_pose(selected)
    );

    let Some(file) = std::env::var_os("RUST_ENGINE_5_CAPTURE") else {
        return Ok(());
    };
    let demo = fixtures
        .parent()
        .context("fixtures directory")?
        .join("demo/Studio sculpture.obj");
    assert!(app.import_file(demo));
    app.project.actors.clear();
    app.project.sequence.tracks.clear();
    app.selected_actor = None;
    app.place_selected();
    let actor = app.selected_actor.unwrap();
    let mut pose = app.project.actors[actor].clone();
    app.project.sequence.key(actor, 0, Pose::capture(&pose))?;
    pose.rotation.y = 30.;
    app.project.sequence.key(actor, 96, Pose::capture(&pose))?;
    let shapes = frame(&mut app, raw());
    let jobs = context.tessellate(shapes, 1.);
    let size = wgpu::Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let image = state.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = image.create_view(&Default::default());
    let pitch = (W * 4).div_ceil(256) * 256;
    let read = state.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(pitch) * u64::from(H),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = state.device.create_command_encoder(&Default::default());
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [W, H],
        pixels_per_point: 1.,
    };
    {
        let mut renderer = state.renderer.write();
        for (id, delta) in textures.set {
            renderer.update_texture(&state.device, &state.queue, id, &delta);
        }
        let prep = renderer.update_buffers(&state.device, &state.queue, &mut e, &jobs, &screen);
        {
            let mut pass = e
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        e.copy_texture_to_buffer(
            image.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(H),
                },
            },
            size,
        );
        state.queue.submit(prep.into_iter().chain([e.finish()]));
    }
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    state.device.poll(wgpu::Maintain::Wait);
    rx.recv()??;
    let map = slice.get_mapped_range();
    let mut pixels = Vec::with_capacity((W * H * 4) as usize);
    for row in map.chunks_exact(pitch as usize) {
        pixels.extend_from_slice(&row[..W as usize * 4]);
    }
    anyhow::ensure!(
        pixels
            .chunks_exact(4)
            .filter(|p| p[2] > 95 && p[2] > p[0].saturating_add(20))
            .count()
            > 300,
        "expected the editor blue accent or mesh"
    );
    let mut png = png::Encoder::new(std::fs::File::create(file)?, W, H);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
