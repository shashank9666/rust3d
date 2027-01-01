use super::*;

#[test]
#[ignore = "requires a wgpu adapter"]
fn organized_import_opens_type_folders_and_survives_reopen() -> anyhow::Result<()> {
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("project");
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(&root)?)?;
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
    assert!(app.import_file(fixture.clone(), true));
    assert_eq!(app.content_path, ContentPath::Model(0, ContentKind::All));
    let ctx = egui::Context::default();
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(950., 380.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.content_ui(ui, false, false));
            },
        );
    };
    draw(&mut app, vec![]);
    for name in ["Materials", "StaticMeshes", "Textures"] {
        assert!(ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-content-folder", name))))
            .is_some());
    }
    let pos = ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-content-folder", "StaticMeshes"))))
        .unwrap()
        .center();
    for pressed in [true, false] {
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.content_path, ContentPath::Model(0, ContentKind::Meshes));
    draw(&mut app, vec![]);
    assert!(ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-asset-tile", 0_usize))))
        .is_some());
    app.place_selected();
    assert_eq!(app.project.actors.len(), 1);
    assert!(app.import_file(fixture, true));
    let expected = vec![
        (0, "material-panels".to_owned()),
        (1, "material-panels_2".to_owned()),
    ];
    assert_eq!(model_folders(&app.project), expected);
    assert!(app.save());
    let reopened = Project::open(&root)?;
    assert_eq!(model_folders(&reopened), expected);
    assert!(model_subfolders(&reopened.assets[0]).any(|kind| kind == ContentKind::Textures));
    assert_eq!(reopened.actors[0].asset, 0);
    Ok(())
}
use anyhow::{Context, Result};

#[test]
#[ignore = "native wgpu adapter required; optionally set RUST3D_CAPTURE to a PNG path"]
fn editor_import_place_save_reopen_and_draw() -> Result<()> {
    const W: u32 = 1360;
    const H: u32 = 850;
    let state = offscreen_gpu()?;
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
    input
        .events
        .push(egui::Event::PointerMoved(Pos2::new(1350., 230.)));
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
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let frame = |app: &mut Editor, input: egui::RawInput| {
        let output = context.run(input, |ctx| app.draw(ctx));
        textures.borrow_mut().append(output.textures_delta);
        output.shapes
    };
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
    frame(&mut app, raw());
    frame(&mut app, raw());
    let full_viewport = widget("test-viewport-rect");
    assert!(!app.drawer_open && !app.show_content);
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
    assert!(app.drawer_open && !app.show_content);
    assert_eq!(widget("test-viewport-rect"), full_viewport);
    if let Some(path) = std::env::var_os("RE5_DRAWER_CAPTURE") {
        let shapes = frame(&mut app, raw());
        snapshot(
            &state,
            &context,
            shapes,
            textures.borrow().clone(),
            [W, H],
            path,
        )?;
    }
    let outside = full_viewport.left_top() + egui::vec2(50., 55.);
    frame(&mut app, click(outside, true));
    frame(&mut app, click(outside, false));
    assert!(!app.drawer_open, "outside click must dismiss an overlay");
    let mut shortcut = raw();
    shortcut.events.push(egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL.plus(egui::Modifiers::COMMAND),
    });
    frame(&mut app, shortcut);
    frame(&mut app, raw());
    assert!(app.drawer_open);
    let dock = widget("test-dock-content").center();
    frame(&mut app, click(dock, true));
    frame(&mut app, click(dock, false));
    frame(&mut app, raw());
    assert!(
        app.show_content && !app.drawer_open,
        "Dock in Layout must dock the browser"
    );
    assert!(widget("test-viewport-rect").height() < full_viewport.height());
    let docked_viewport = widget("test-viewport-rect");
    let drawer = widget("test-toggle-drawer").center();
    frame(&mut app, click(drawer, true));
    frame(&mut app, click(drawer, false));
    frame(&mut app, raw());
    assert!(app.show_content && app.drawer_open);
    assert_eq!(widget("test-viewport-rect"), docked_viewport);
    assert_ne!(
        app.content_path, app.drawer_view.2,
        "browsers must keep separate folders"
    );
    let mut esc = raw();
    esc.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    frame(&mut app, esc);
    assert!(app.show_content && !app.drawer_open);
    frame(&mut app, raw());
    let close = widget("test-close-browser").center();
    frame(&mut app, click(close, true));
    frame(&mut app, click(close, false));
    frame(&mut app, raw());
    assert!(!app.show_content && !app.drawer_open);
    assert_eq!(widget("test-viewport-rect"), full_viewport);

    app.chrome.performance.realtime = false;
    frame(&mut app, raw());
    let before = app.gpu.render_passes;
    for _ in 0..12 {
        frame(&mut app, raw());
    }
    assert_eq!(
        app.gpu.render_passes, before,
        "unchanged UI frames must not submit the 3D viewport"
    );
    app.gpu.unlit = !app.gpu.unlit;
    frame(&mut app, raw());
    assert_eq!(
        app.gpu.render_passes,
        before + 1,
        "a view mode change must redraw"
    );
    app.gpu.unlit = !app.gpu.unlit;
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
        None,
    );
    assert_eq!(app.project.actors.len(), count + 1);
    assert_eq!(app.project.assets.len(), 6);
    assert!(!app.status.0 && app.status.1.contains("Imported 1 file(s)"));
    app.drawer_open = false;
    app.toggle_sequencer();
    frame(&mut app, raw());
    frame(&mut app, raw());
    let selected = app.selected_actor.unwrap();
    for name in ["test-seq-add", "test-seq-key"] {
        let p = widget(name).center();
        frame(&mut app, click(p, true));
        frame(&mut app, click(p, false));
        frame(&mut app, raw());
    }
    assert!(app.project.sequence.tracks[&selected].contains_key(&0));
    let expand = widget("test-transform-expand").center();
    frame(&mut app, click(expand, true));
    frame(&mut app, click(expand, false));
    frame(&mut app, raw());
    assert!(
        widget("test-curve-location-x").is_positive(),
        "expanded channel must render"
    );
    frame(&mut app, click(expand, true));
    frame(&mut app, click(expand, false));
    frame(&mut app, raw());
    let ruler = widget("test-seq-ruler");
    let ruler_point = |at| {
        Pos2::new(
            ruler.left()
                + 5.
                + (ruler.width() - 10.) * at as f32 / crate::sequence::DEFAULT_LAST_FRAME as f32,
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
    let key_zero = context
        .data(|d| d.get_temp::<Pos2>(egui::Id::new("test-transform-key-zero")))
        .context("missing transform key")?;
    for pressed in [true, false] {
        let mut input = click(key_zero, pressed);
        if let egui::Event::PointerButton { button, .. } = &mut input.events[1] {
            *button = egui::PointerButton::Secondary;
        }
        frame(&mut app, input);
    }
    frame(&mut app, raw());
    let hold = widget("test-transform-hold").center();
    frame(&mut app, click(hold, true));
    frame(&mut app, click(hold, false));
    let mut held = app.project.actors[selected].clone();
    app.animated_pose(selected).unwrap().apply(&mut held);
    assert_eq!(
        held.position.x, 0.,
        "Hold keeps the first key until the next key"
    );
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

    let Some(file) = std::env::var_os("RUST3D_CAPTURE") else {
        return Ok(());
    };
    let demo = fixtures
        .parent()
        .context("fixtures directory")?
        .join("demo/Studio sculpture.obj");
    assert!(app.import_file(demo, true));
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
    snapshot(
        &state,
        &context,
        shapes,
        textures.into_inner(),
        [W, H],
        file,
    )
}

pub(crate) fn offscreen_gpu() -> Result<egui_wgpu::RenderState> {
    offscreen_gpu_preferred(wgpu::PowerPreference::default())
}

pub(crate) fn offscreen_gpu_preferred(power_preference: wgpu::PowerPreference) -> Result<egui_wgpu::RenderState> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            ..Default::default()
        })).context("adapter")?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    Ok(egui_wgpu::RenderState {
        adapter,
        available_adapters: vec![],
        renderer: std::sync::Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &device, format, None, 1, false,
        ))),
        device,
        queue,
        target_format: format,
    })
}

pub(crate) fn snapshot(
    state: &egui_wgpu::RenderState,
    context: &egui::Context,
    shapes: Vec<egui::epaint::ClippedShape>,
    textures: egui::TexturesDelta,
    size_px: [u32; 2],
    file: impl AsRef<std::path::Path>,
) -> Result<()> {
    let [w, h] = size_px;
    let format = state.target_format;
    let jobs = context.tessellate(shapes, 1.);
    let size = wgpu::Extent3d {
        width: w,
        height: h,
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
    let pitch = (w * 4).div_ceil(256) * 256;
    let read = state.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(pitch) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = state.device.create_command_encoder(&Default::default());
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [w, h],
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
                    rows_per_image: Some(h),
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
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for row in map.chunks_exact(pitch as usize) {
        pixels.extend_from_slice(&row[..w as usize * 4]);
    }
    anyhow::ensure!(
        pixels
            .chunks_exact(4)
            .filter(|p| {
                let high = p[0].max(p[1]).max(p[2]);
                let low = p[0].min(p[1]).min(p[2]);
                high > 80 && high - low > 12
            })
            .count()
            > 300,
        "expected colored editor controls or viewport geometry"
    );
    let mut png = png::Encoder::new(std::fs::File::create(file)?, w, h);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(&pixels)?;
    Ok(())
}

/// Verify the compact workspace using the same Editor::draw callback and real wgpu viewport.
#[test]
#[ignore = "native wgpu adapter required; RE5_VIEW_MODES_CAPTURE optionally saves a PNG"]
fn viewport_view_modes_menu_switches_render_state() -> Result<()> {
    use crate::viewport::ViewMode;
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let project =
        Project::create_with_starter(dir.path(), "View Modes", crate::project::Starter::Outdoor)?;
    let mut editor = Editor::from_project(Viewport::new(&state), project)?;
    let size = [1300, 810];
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0] as f32, size[1] as f32));
    let mut textures = egui::TexturesDelta::default();
    let mut draw = |editor: &mut Editor, events, modifiers| {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| editor.draw(ctx),
        );
        textures.append(out.textures_delta);
        out.shapes
    };
    draw(&mut editor, vec![], egui::Modifiers::NONE);
    let click_event = |pos, pressed| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let location = |id| {
        ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id)))
            .unwrap()
            .center()
    };
    let menu = location("test-view-modes-menu");
    for pressed in [true, false] {
        draw(
            &mut editor,
            click_event(menu, pressed),
            egui::Modifiers::NONE,
        );
    }
    for _ in 0..10 {
        draw(&mut editor, vec![], egui::Modifiers::NONE);
    }
    let shapes = draw(&mut editor, vec![], egui::Modifiers::NONE);
    let wire = location("test-view-mode-wireframe");
    for pressed in [true, false] {
        draw(
            &mut editor,
            click_event(wire, pressed),
            egui::Modifiers::NONE,
        );
    }
    assert_eq!(editor.gpu.active_view_mode(), ViewMode::Wireframe);
    draw(
        &mut editor,
        vec![egui::Event::Key {
            key: egui::Key::Num4,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::ALT,
        }],
        egui::Modifiers::ALT,
    );
    assert_eq!(editor.gpu.active_view_mode(), ViewMode::Lit);
    if let Some(path) = std::env::var_os("RE5_VIEW_MODES_CAPTURE") {
        snapshot(&state, &ctx, shapes, textures, size, path)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires native wgpu adapter; drives actual Outliner selections"]
fn landscape_outliner_proxies_follow_preferences_and_real_components() -> Result<()> {
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    super::theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Outliner terrain")?;
    let actor = project.create_terrain()?;
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    let frame = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1500., 900.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let click = |app: &mut Editor, id: egui::Id| {
        let at = ctx
            .data(|d| d.get_temp::<Rect>(id))
            .expect("visible Outliner widget")
            .center();
        for pressed in [true, false] {
            frame(
                app,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    };
    assert!(app.settings.show_landscape_streaming_proxies);
    for _ in 0..2 {
        frame(&mut app, vec![]);
    }
    let id = egui::Id::new(("test-outliner-proxy", actor, [0usize, 0]));
    assert!(ctx.data(|d| d.get_temp::<Rect>(id)).is_none());
    click(
        &mut app,
        egui::Id::new(("test-outliner-landscape-fold", actor)),
    );
    frame(&mut app, vec![]);
    click(&mut app, id);
    assert_eq!(app.selected_landscape_proxy(), Some((actor, [0, 0])));
    app.remove_selected();
    assert_eq!(
        app.project.actors.len(),
        1,
        "proxy Delete must not remove the parent"
    );
    app.settings.show_landscape_streaming_proxies = false;
    ctx.data_mut(|d| d.remove::<Rect>(id));
    frame(&mut app, vec![]);
    assert!(ctx.data(|d| d.get_temp::<Rect>(id)).is_none());
    assert_eq!(app.selected_landscape_proxy(), None);
    app.settings.show_landscape_streaming_proxies = true;
    let mut snapshot = app.project.terrain_edits().unwrap();
    snapshot.set_component_enabled(0, 0, false)?;
    app.project.restore_terrain(snapshot)?;
    frame(&mut app, vec![]);
    assert!(ctx.data(|d| d.get_temp::<Rect>(id)).is_none());
    assert!(ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-outliner-proxy", actor, [0usize, 1]))))
        .is_some());
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn content_browser_drags_to_both_side_docks_and_restores_preference() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Dock Test")?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.show_content = true;
    let ctx = egui::Context::default();
    theme(&ctx);
    let size = Vec2::new(1460., 880.);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let widget = |name| ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name))).unwrap();
    let press = |pos, pressed| egui::Event::PointerButton {
        pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
    };
    let drag = |app: &mut Editor, target| {
        let start = widget("test-browser-dock-grab").center();
        draw(app, vec![egui::Event::PointerMoved(start), press(start, true)]);
        draw(app, vec![egui::Event::PointerMoved(target)]);
        assert_eq!(app.settings.browser_dock, 3);
        draw(app, vec![egui::Event::PointerMoved(target), press(target, false)]);
        for _ in 0..3 { draw(app, vec![]); }
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    let original = widget("test-viewport-rect");
    drag(&mut app, Pos2::new(10., 285.));
    assert_eq!(app.settings.browser_dock, 4);
    let left = widget("test-viewport-rect");
    assert!(left.left() > original.left() + 180.);
    drag(&mut app, Pos2::new(size.x - 10., 285.));
    assert_eq!(app.settings.browser_dock, 5);
    let right = widget("test-viewport-rect");
    assert!(right.right() < original.right() - 180.);
    assert!(right.width() > 330.);
    let reopened = Editor::from_project(Viewport::new(&gpu), Project::open(&app.project.root)?)?;
    assert_eq!(reopened.settings.browser_dock, 5);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required; set RE5_WORKSPACE_CAPTURE for a PNG"]
fn workspace_chrome_controls_and_layout() -> Result<()> {
    let state = offscreen_gpu()?;
    let context = egui::Context::default();
    theme(&context);
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Studio Sequence")?;
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/demo/Studio sculpture.obj");
    assert!(app.import_file(demo, true));
    app.place_selected();
    assert!(app.save());
    app.selected_actor = None;
    app.drawer_open = false;
    let mut textures = egui::TexturesDelta::default();
    let mut frame = |app: &mut Editor, size: [u32; 2], event: Option<(Pos2, bool)>| {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(size[0] as f32, size[1] as f32),
            )),
            ..Default::default()
        };
        if let Some((pos, pressed)) = event {
            input.events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
        }
        let out = context.run(input, |ctx| app.draw(ctx));
        textures.append(out.textures_delta);
        out.shapes
    };
    let widget = |name| {
        context
            .data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
            .unwrap()
    };
    // Actual default launcher window, then the reference-shaped 16:9 desktop.
    for size in [[1136, 680], [1500, 800]] {
        for _ in 0..3 {
            frame(&mut app, size, None);
        }
        let viewport = widget("test-viewport-rect");
        assert!(
            viewport.width() > size[0] as f32 * 0.65
                && viewport.top() < 150.
                && viewport.bottom() <= size[1] as f32 - 25.
        );
        for id in [
            "test-workspace-world",
            "test-workspace-log",
            "test-workspace-play",
        ] {
            let r = widget(id);
            assert!(
                r.is_positive()
                    && r.left() >= 0.
                    && r.right() <= size[0] as f32
                    && r.bottom() <= size[1] as f32
            );
        }
    }
    let size = [1500, 800];
    for id in [
        "test-workspace-world",
        "test-workspace-log",
        "test-workspace-play",
    ] {
        let p = widget(id).center();
        for down in [true, false] {
            frame(&mut app, size, Some((p, down)));
        }
    }
    assert!(app.chrome.world && app.chrome.log_open && app.transport.playing && app.show_sequencer);
    assert_eq!(
        app.chrome.log.back().map(|e| e.1.as_str()),
        Some("Project saved")
    );
    app.chrome.world = false;
    app.chrome.log_open = false;
    app.toggle_sequencer();
    frame(&mut app, size, None);
    assert!(app.gpu.show_grid);
    for id in ["test-viewport-show", "test-viewport-show-grid"] {
        let p = widget(id).center();
        for down in [true, false] {
            frame(&mut app, size, Some((p, down)));
        }
        frame(&mut app, size, None);
    }
    assert!(!app.gpu.show_grid);
    assert_eq!(
        EditorSettings::load(&app.project.root.join("editor-preferences.json"))?.show_grid,
        Some(false)
    );
    assert!(
        app.settings.translation_snap,
        "visibility must not affect snapping"
    );
    assert!(!app.dirty);
    app.settings.show_grid = Some(true);

    // Resize an existing editor preserves its user-resizable Outliner width.
    // Fresh screenshot should use the default dock split for its own desktop size.
    if let Some(path) = std::env::var_os("RE5_WORKSPACE_CAPTURE") {
        context.memory_mut(|m| *m = Default::default());
        for _ in 0..3 {
            frame(&mut app, size, None);
        }
        let shapes = frame(&mut app, size, None);
        snapshot(&state, &context, shapes, textures, size, path)?;
    }
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required; RE5_SETTINGS_CAPTURE optionally saves a PNG"]
fn project_settings_shortcut_and_apply_update_and_reopen() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let folder = tempfile::tempdir()?;
    let project =
        Project::create_with_starter(folder.path(), "Settings", crate::project::Starter::Outdoor)?;
    let root = project.root.clone();
    let mut editor = Editor::from_project(Viewport::new(&gpu), project)?;
    let size = [1600, 900];
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let draw = |editor: &mut Editor, events| {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(size[0] as f32, size[1] as f32),
            )),
            events,
            ..Default::default()
        };
        if let Some(egui::Event::Key { modifiers, .. }) = input.events.first() {
            input.modifiers = *modifiers;
        }
        let out = ctx.run(input, |ctx| editor.draw(ctx));
        textures.borrow_mut().append(out.textures_delta);
        out.shapes
    };
    draw(&mut editor, vec![]);
    draw(
        &mut editor,
        vec![egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                ctrl: true,
                alt: true,
                command: true,
                ..Default::default()
            },
        }],
    );
    assert!(editor.project_settings.open);
    for _ in 0..18 {
        draw(&mut editor, vec![]);
    }
    let shapes = draw(&mut editor, vec![]);
    if let Some(path) = std::env::var_os("RE5_SETTINGS_CAPTURE") {
        snapshot(
            &gpu,
            &ctx,
            shapes,
            std::mem::take(&mut *textures.borrow_mut()),
            size,
            path,
        )?;
    }
    let click = |editor: &mut Editor, name| {
        draw(editor, vec![]);
        let pos = ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
            .expect("visible setting")
            .center();
        for pressed in [true, false] {
            draw(
                editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    };
    editor.project_settings.search = "Spatial Edge AA".into();
    click(&mut editor, "ps-post-tab");
    assert!(editor.project_settings.search.is_empty());
    editor.project_settings.search = "Filmic".into();
    click(&mut editor, "ps-test-filmic");
    assert!(
        !editor.display_grade().filmic,
        "draft must not apply before confirmation"
    );
    click(&mut editor, "ps-test-apply");
    assert!(editor.display_grade().filmic);
    let reopened = Editor::from_project(Viewport::new(&gpu), Project::open(&root)?)?;
    assert!(reopened.display_grade().filmic);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn cine_focus_click_picks_nearest_visible_surface_and_persists() -> Result<()> {
    use crate::project::{SceneActor, SceneActorKind};
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let asset = project.import(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/quad.obj"),
    )?;
    for (z, visible) in [(2., false), (-2., true), (0., true)] {
        let actor = project.place(asset)?;
        project.actors[actor].position.z = z;
        project.actors[actor].rotation.x = 90.;
        project.actors[actor].visible = visible;
    }
    let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Z * 5.)?;
    project.actors[camera].rotation = Vec3::ZERO;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.selected_actor = Some(camera);
    app.pilot_camera = Some(camera);
    app.focus_pick_camera = Some(camera);
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400., 800.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    for _ in 0..3 {
        draw(&mut app, vec![]);
    }
    let viewport = ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect")))
        .context("missing viewport")?;
    let pos = viewport.center() + egui::vec2(30., 0.);
    for pressed in [true, false] {
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.focus_pick_camera, None);
    assert_eq!(app.selected_actor, Some(camera));
    assert!(app.dirty);
    let Some(SceneActor::CineCamera(lens)) = app.project.actors[camera].scene else {
        panic!("camera missing")
    };
    assert!(lens.depth_of_field);
    assert!(
        (lens.focus_distance - 5.).abs() < 1e-4,
        "{}",
        lens.focus_distance
    );
    app.project.save()?;
    let reopened = Project::open(&app.project.root)?;
    let Some(SceneActor::CineCamera(saved)) = reopened.actors[camera].scene else {
        panic!("saved camera missing")
    };
    assert_eq!(saved.focus_distance, lens.focus_distance);
    assert!(saved.depth_of_field);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn freeze_pose_creates_a_separate_static_asset_that_survives_reopen() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    let original_asset = project.import(&source)?;
    let actor = project.place(original_asset)?;
    let play = crate::rig::Playback::new(0);
    project.actors[actor].playback = Some(play);
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let frame = 24;
    let frozen = app.freeze_actor_pose(actor, frame)?;
    assert_ne!(frozen, original_asset);
    assert_eq!(app.project.actors.len(), 1);
    assert_eq!(app.project.actors[actor].asset, original_asset);
    assert_eq!(app.project.actors[actor].playback.unwrap().clip, play.clip);
    let source_mesh = &app.project.assets[original_asset].mesh;
    let rig = source_mesh.rig.as_ref().context("missing original rig")?;
    let expected = rig
        .pose(Some(play), frame as f32, app.project.sequence.fps)
        .context("missing animated pose")?;
    let baked = &app.project.assets[frozen].mesh;
    assert!(baked.rig.is_none());
    assert_eq!(baked.materials.len(), source_mesh.materials.len());
    assert_eq!(baked.vertices.len(), expected.len());
    assert!(expected
        .iter()
        .zip(&baked.vertices)
        .all(|(a, b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) < 1e-5));
    assert!(source_mesh
        .vertices
        .iter()
        .zip(&baked.vertices)
        .any(|(a, b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) > 0.1));
    let placed = app.project.place(frozen)?;
    app.project.save()?;
    let reopened = Project::open(&app.project.root)?;
    assert_eq!(reopened.actors[placed].asset, frozen);
    assert!(reopened.assets[frozen].mesh.rig.is_none());
    assert!(reopened.assets[original_asset].mesh.rig.is_some());
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn ctrl_l_aims_only_the_atmosphere_sun_and_saves_rotation() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project =
        Project::create_with_starter(dir.path(), "Aim Sun", crate::project::Starter::Outdoor)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let sun = app.project.actors.iter().position(|a|
        matches!(a.scene, Some(crate::project::SceneActor::DirectionalLight(light)) if light.atmosphere_sun))
        .context("missing sun")?;
    let other = app
        .project
        .place_scene_actor(crate::project::SceneActorKind::DirectionalLight, Vec3::ZERO)?;
    app.selected_actor = Some(other);
    let previous = app.project.actors[sun].rotation;
    let other_rotation = app.project.actors[other].rotation;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, modifiers, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400., 800.))),
                modifiers,
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    for _ in 0..3 {
        draw(&mut app, egui::Modifiers::NONE, vec![]);
    }
    let center = ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect")))
        .context("missing viewport")?
        .center();
    draw(
        &mut app,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(center)],
    );
    let mods = egui::Modifiers::CTRL;
    draw(
        &mut app,
        mods,
        vec![egui::Event::Key {
            key: egui::Key::L,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: mods,
        }],
    );
    draw(
        &mut app,
        mods,
        vec![egui::Event::PointerMoved(center + egui::vec2(35., 22.))],
    );
    let aimed = app.project.actors[sun].rotation;
    assert!(aimed.distance(previous) > 1.);
    assert_eq!(app.project.actors[other].rotation, other_rotation);
    assert!(app.dirty);
    draw(
        &mut app,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(center)],
    );
    assert_eq!(app.project.actors[sun].rotation, aimed);
    app.project.save()?;
    let reopened = Project::open(&app.project.root)?;
    assert_eq!(reopened.actors[sun].rotation, aimed);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required; optional RE5_LANDSCAPE_CAPTURE renders a PNG"]
fn outdoor_workspace_starts_with_the_starter_view() -> Result<()> {
    let state = offscreen_gpu()?;
    let context = egui::Context::default();
    theme(&context);
    let dir = tempfile::tempdir()?;
    let preview = std::env::var_os("RUST3D_BASE_PREVIEW_DIR").map(PathBuf::from);
    let (parent, name) = if let Some(path) = preview.as_deref() {
        (path.parent().context("preview parent")?, path.file_name().and_then(|n| n.to_str()).context("preview name")?)
    } else {
        (dir.path(), "Outdoor Stage")
    };
    let project = Project::create_with_starter(parent, name, crate::project::Starter::Outdoor)?;
    assert_eq!(project.actors.len(), 6);
    assert!(!project.actors.iter().any(|actor| project.assets[actor.asset].builtin == Some(crate::project::Builtin::Stage)));


    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    let sun = app.project.actors.iter().position(|a| matches!(a.scene, Some(crate::project::SceneActor::DirectionalLight(light)) if light.atmosphere_sun))
        .context("starter sun missing")?;
    let toward_sun = app.project.actors[sun]
        .transform()
        .transform_vector3(Vec3::Z);
    assert!(toward_sun.y > 0.25 && toward_sun.z < -0.5);
    assert!(app.gpu.outdoor);
    assert!(app.selected_actor.is_none());
    assert!(!app.drawer_open && !app.show_sequencer);
    let size = [1280, 680];
    let mut textures = egui::TexturesDelta::default();
    let mut shapes = Vec::new();
    for _ in 0..4 {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(size[0] as f32, size[1] as f32),
            )),
            ..Default::default()
        };
        let out = context.run(raw, |ctx| app.draw(ctx));
        textures.append(out.textures_delta);
        shapes = out.shapes;
    }
    assert!(app.gpu.render_passes > 0);
    let rect = |name| context.data(|d| d.get_temp::<Rect>(egui::Id::new(name)).unwrap());
    let viewport = rect("test-viewport-rect");
    let split = (rect("test-outliner-divider").center().y - viewport.top()) / viewport.height();
    assert!((0.28..0.44).contains(&split), "outdoor default split was {split}");
    let right_share = (size[0] as f32 - viewport.right()) / size[0] as f32;
    assert!((0.24..0.30).contains(&right_share), "inspector width share was {right_share}");
    let world_label = rect("test-outliner-world-label");
    let lighting_label = rect("test-outliner-lighting");
    let sun_label = context.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-outliner-actor", sun)))).unwrap();
    assert!(world_label.left() < lighting_label.left() && lighting_label.left() < sun_label.left(),
        "World, folder, and actor indentations must be ordered: {world_label:?}, {lighting_label:?}, {sun_label:?}");
    let header = rect("test-outliner-type-header");
    let sun_type = context.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-outliner-type", sun)))).unwrap();
    assert!((header.left() - sun_type.left()).abs() <= 3.0,
        "Type header and sun row drifted: {header:?} instead of {sun_type:?}");
    if let Some(file) = std::env::var_os("RE5_LANDSCAPE_CAPTURE") {
        snapshot(
            &state,
            &context,
            shapes.clone(),
            textures.clone(),
            size,
            file,
        )?;
    }
    assert!(context
        .data(|d| d.get_temp::<Rect>(egui::Id::new("test-outliner-lighting")))
        .is_some());
    app.project.actors[sun].rotation = Vec3::new(4., 150., 0.);
    assert!((0.01..0.10).contains(
        &app.project.actors[sun]
            .transform()
            .transform_vector3(Vec3::Z)
            .y
    ));
    let before_sunset = app.gpu.render_passes;
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(size[0] as f32, size[1] as f32),
        )),
        ..Default::default()
    };
    let sunset = context.run(raw, |ctx| app.draw(ctx));
    assert!(app.gpu.render_passes > before_sunset);
    if let Some(file) = std::env::var_os("RE5_SUNSET_CAPTURE") {
        textures.append(sunset.textures_delta);
        snapshot(&state, &context, sunset.shapes, textures, size, file)?;
    }
    let before = app.gpu.render_passes;
    app.camera.orbit(egui::vec2(28., 0.));
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(size[0] as f32, size[1] as f32),
        )),
        ..Default::default()
    };
    let _ = context.run(raw, |ctx| app.draw(ctx));
    assert_eq!(
        app.gpu.render_passes,
        before + 1,
        "orbit must redraw the outdoor view"
    );
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn dropping_files_and_content_tiles_places_meshes_in_the_viewport() -> Result<()> {
    let state = offscreen_gpu()?;
    let context = egui::Context::default();
    theme(&context);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/quad.obj");
    let frame = |app: &mut Editor, events: Vec<egui::Event>, paths: Vec<PathBuf>| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 800.))),
            events,
            dropped_files: paths
                .into_iter()
                .map(|path| egui::DroppedFile {
                    path: Some(path),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let _ = context.run(input, |ctx| app.draw(ctx));
    };
    let widget = |id: egui::Id| context.data(|d| d.get_temp::<Rect>(id)).unwrap();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut app, vec![], vec![]);
    let target = widget(egui::Id::new("test-viewport-rect")).center();
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(target)],
        vec![fixture],
    );
    assert_eq!(app.project.assets.len(), 1);
    assert_eq!(app.project.actors.len(), 1);
    assert_eq!(app.selected_actor, Some(0));
    assert!(!app.drawer_open);
    assert!(
        (app.project.actors[0].position.y
            + app.project.assets[0]
                .mesh
                .vertices
                .iter()
                .map(|v| v.position[1])
                .fold(f32::INFINITY, f32::min))
        .abs()
            < 1e-4
    );
    app.show_content = true;
    frame(&mut app, vec![], vec![]);
    frame(&mut app, vec![], vec![]);
    let view = widget(egui::Id::new("test-viewport-rect"));
    let tile = widget(egui::Id::new(("test-asset-tile", 0_usize))).center();
    let target = view.center() + Vec2::new(80., 24.);
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(tile), button(tile, true)],
        vec![],
    );
    frame(&mut app, vec![egui::Event::PointerMoved(target)], vec![]);
    frame(&mut app, vec![button(target, false)], vec![]);
    assert_eq!(app.project.assets.len(), 1, "tile drop must not reimport");
    assert_eq!(
        app.project.actors.len(),
        2,
        "tile drop must create an actor"
    );
    assert_eq!(app.selected_actor, Some(1));
    assert_ne!(
        app.project.actors[0].position,
        app.project.actors[1].position
    );
    assert!(app.save());
    assert_eq!(Project::open(dir.path())?.actors.len(), 2);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required; RE5_TEST_GLB can select a local GLB"]
fn mesh_keeps_materials_and_texture_tiles_after_reopen() -> Result<()> {
    const W: u32 = 1280;
    const H: u32 = 800;
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let source = std::env::var_os("RE5_TEST_GLB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb")
        });
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let frame = |app: &mut Editor| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(W as f32, H as f32),
                )),
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        )
    };
    app.import_paths(vec![source], true, None);
    anyhow::ensure!(app.project.actors.len() == 1, "import: {}", app.status.1);
    assert_eq!(app.project.actors.len(), 1);
    let materials = &app.project.assets[0].mesh.materials;
    assert!(materials.iter().any(|m| m.base_color_texture.is_some()));
    assert!(materials.iter().any(|m| m.metal_rough_texture.is_some()));
    assert!(materials.iter().any(|m| m.normal_texture.is_some()));
    let slots = materials.len();
    let count = app.project.assets[0].mesh.primitives.len();
    assert!(app.save());
    drop(app);
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    assert_eq!(app.project.assets[0].mesh.materials.len(), slots);
    assert_eq!(app.project.assets[0].mesh.primitives.len(), count);
    assert_eq!(app.project.actors.len(), 1);
    app.show_content = true;
    app.content_kind = ContentKind::Textures;
    let mut textures = egui::TexturesDelta::default();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let output = frame(&mut app);
        textures.append(output.textures_delta);
        shapes = output.shapes;
    }
    assert!(app.texture_thumbnails.len() >= 3);
    if let Some(file) = std::env::var_os("RE5_MATERIAL_CAPTURE") {
        snapshot(&state, &ctx, shapes, textures, [W, H], file)?;
    }
    eprintln!(
        "Adapter: {}; {} material slots, {} mesh primitives, {} texture tiles",
        state.adapter.get_info().name,
        slots,
        count,
        app.texture_thumbnails.len()
    );
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required; RE5_TERRAIN_MODE_CAPTURE writes an editor screenshot"]
fn landscape_mode_sculpts_paints_undoes_and_saves_through_editor() -> Result<()> {
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let project = Project::create_with_starter(
        dir.path(),
        "Landscape workbench",
        crate::project::Starter::Outdoor,
    )?;
    let root = project.root.clone();
    let mut editor = Editor::from_project(Viewport::new(&state), project)?;
    let terrain = editor
        .project
        .terrain_actor()
        .context("outdoor landscape is missing")?;
    let asset = editor.project.actors[terrain].asset;
    let size = [1500, 860];
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let frame = |editor: &mut Editor, events: Vec<egui::Event>, modifiers| {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(size[0] as f32, size[1] as f32),
                )),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| editor.draw(ctx),
        );
        textures.borrow_mut().append(output.textures_delta);
        output.shapes
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let click = |editor: &mut Editor, pos| {
        let none = egui::Modifiers::NONE;
        frame(
            editor,
            vec![egui::Event::PointerMoved(pos), button(pos, true)],
            none,
        );
        frame(editor, vec![button(pos, false)], none);
    };
    let rect = |id: egui::Id| ctx.data(|d| d.get_temp::<Rect>(id)).unwrap();
    let vertices = |editor: &Editor| editor.project.assets[asset].mesh.vertices.clone();

    let none = egui::Modifiers::NONE;
    frame(&mut editor, vec![], none);
    frame(
        &mut editor,
        vec![key(egui::Key::Num2, egui::Modifiers::SHIFT)],
        egui::Modifiers::SHIFT,
    );
    assert_eq!(editor.modes.active, modes::EditorMode::Landscape);
    frame(&mut editor, vec![], none);
    let viewport = rect(egui::Id::new("test-viewport-rect"));
    let point = viewport.center() + Vec2::new(0., 35.);
    let before = vertices(&editor);
    click(&mut editor, point);
    let raised = vertices(&editor);
    assert!(raised
        .iter()
        .zip(&before)
        .any(|(a, b)| a.position[1] > b.position[1] + 1e-4));
    assert!(editor.dirty);
    frame(
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        egui::Modifiers::COMMAND,
    );
    assert!(vertices(&editor)
        .iter()
        .zip(&before)
        .all(|(a, b)| a.position == b.position));
    frame(
        &mut editor,
        vec![key(egui::Key::Y, egui::Modifiers::COMMAND)],
        egui::Modifiers::COMMAND,
    );
    assert!(vertices(&editor)
        .iter()
        .zip(&raised)
        .all(|(a, b)| a.position == b.position));
    click(
        &mut editor,
        rect(egui::Id::new(("test-terrain-tab", "Paint"))).center(),
    );
    click(&mut editor, point);
    let painted = vertices(&editor);
    assert!(painted
        .iter()
        .zip(&raised)
        .all(|(a, b)| a.position == b.position));
    assert!(painted.iter().zip(&raised).any(|(a, b)| a.color != b.color));
    assert!(editor.save());
    let reopened = Project::open(&root)?;
    let saved = &reopened.assets[asset].mesh.vertices;
    assert_eq!(saved.len(), painted.len());
    assert!(saved
        .iter()
        .zip(&painted)
        .all(|(a, b)| a.position == b.position && a.color == b.color));

    if let Some(path) = std::env::var_os("RE5_TERRAIN_MODE_CAPTURE") {
        click(
            &mut editor,
            rect(egui::Id::new(("test-terrain-tab", "Sculpt"))).center(),
        );
        let shapes = frame(&mut editor, vec![egui::Event::PointerMoved(point)], none);
        snapshot(&state, &ctx, shapes, textures.into_inner(), size, path)?;
    }
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn placed_cameras_pilot_and_scene_actor_properties_round_trip() -> Result<()> {
    use super::add_menu::AddItem;
    use crate::project::{SceneActor, SceneActorKind};
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut editor = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let default = editor.camera;
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200., 780.));
    let (initial_eye, initial_ray) = Editor::viewport_ray(default, rect, rect.center());
    assert!(editor.execute_add_item(AddItem::CineCameraActor, None));
    let camera_index = editor.selected_actor.unwrap();
    let Some(SceneActor::CineCamera(settings)) = editor.project.actors[camera_index].scene.as_mut()
    else {
        panic!("expected cine camera")
    };
    settings.fov_deg = 32.;
    editor.pilot_camera = Some(camera_index);
    let (camera, fov) = editor
        .active_scene_camera()
        .context("camera was not available to pilot")?;
    let (eye, ray) = Editor::viewport_ray_view(camera, fov, rect, rect.center());
    assert!((eye - initial_eye).length() < 1e-4);
    assert!((ray - initial_ray).length() < 1e-4);
    assert_eq!(fov, 32.);
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ctx| editor.draw(ctx),
    );
    assert_eq!(editor.gpu.fov_deg, 32.);
    assert!((editor.gpu.sensor_aspect.unwrap() - 16. / 9.).abs() < 0.001);
    assert!(
        editor.camera_inset.is_none(),
        "do not show the inset while piloting"
    );
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(rect),
            events: vec![escape],
            ..Default::default()
        },
        |ctx| editor.draw(ctx),
    );
    assert!(editor.pilot_camera.is_none());
    assert_eq!(editor.camera, default);
    assert_eq!(editor.gpu.fov_deg, 45.);
    assert!(editor.gpu.sensor_aspect.is_none());
    let inset = editor
        .camera_inset
        .as_ref()
        .context("selected Cine Camera did not produce a live inset")?;
    assert_eq!(inset.fov_deg, 32.);
    assert!(inset.render_passes > 0);

    let position = Vec3::new(7., 2., -3.);
    assert!(editor.execute_add_item(AddItem::PointLight, Some(position)));
    let light = editor.selected_actor.unwrap();
    assert_eq!(
        editor.project.actors[light].position,
        position + Vec3::Y * 3.
    );
    editor.duplicate_selected();
    let duplicate = editor.selected_actor.unwrap();
    assert_ne!(light, duplicate);
    assert_eq!(
        editor.project.actors[light].scene,
        editor.project.actors[duplicate].scene
    );
    assert!(editor.execute_add_item(AddItem::BoundsVolume, None));
    assert!(editor.execute_add_item(AddItem::LevelSequenceActor, None));
    assert!(editor.show_sequencer);
    assert!(editor.save());
    let reopened = Project::open(dir.path())?;
    let kinds: Vec<_> = reopened
        .actors
        .iter()
        .filter_map(|a| a.scene.map(|scene| scene.kind()))
        .collect();
    assert_eq!(
        kinds,
        [
            SceneActorKind::CineCamera,
            SceneActorKind::PointLight,
            SceneActorKind::PointLight,
            SceneActorKind::Volume,
            SceneActorKind::LevelSequence
        ]
    );
    if let Some(path) = std::env::var_os("RE5_ACTOR_GUIDES_CAPTURE") {
        let mut project = Project::create(dir.path(), "Actor Guides")?;
        let asset = project.import(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb"),
        )?;
        let animated = project.place(asset)?;
        project.actors[animated].playback = Some(crate::rig::Playback::new(0));
        for (kind, location) in [
            (SceneActorKind::DirectionalLight, Vec3::new(-3.4, 3.3, -2.)),
            (SceneActorKind::PointLight, Vec3::new(2.5, 2.1, -1.5)),
            (SceneActorKind::SpotLight, Vec3::new(-1.5, 3.1, 0.5)),
            (SceneActorKind::RectLight, Vec3::new(2.1, 3.8, -2.)),
            (SceneActorKind::Volume, Vec3::new(3.2, 0.5, 1.)),
        ] {
            project.place_scene_actor(kind, location)?;
        }
        let camera =
            project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(-2., 1.7, 3.6))?;
        project.actors[camera].rotation = Vec3::new(-10., -18., 0.);
        let mut demo = Editor::from_project(Viewport::new(&state), project)?;
        demo.camera = OrbitCamera {
            target: Vec3::new(0., 1.3, 1.),
            distance: 10.,
            yaw: 0.55,
            pitch: 0.34,
            roll: 0.,
        };
        demo.selected_actor = Some(camera);
        demo.transport.seek(24);
        let c = egui::Context::default();
        theme(&c);
        let mut textures = egui::TexturesDelta::default();
        let mut shapes = Vec::new();
        for _ in 0..5 {
            let out = c.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| demo.draw(ctx),
            );
            textures.append(out.textures_delta);
            shapes = out.shapes;
        }
        snapshot(&state, &c, shapes, textures, [1200, 780], path)?;
    }
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn modeled_copy_preserves_source_and_simulation_reopens() -> Result<()> {
    use super::add_menu::AddItem;
    let gpu = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    assert!(app.execute_add_item(AddItem::Cube, Some(Vec3::new(0., 5., 0.))));
    let index = app.selected_actor.unwrap();
    let source = app.project.actors[index].asset;
    let source_vertices = app.project.assets[source].mesh.vertices.len();
    app.modes.active = modes::EditorMode::Modeling;
    app.begin_modeling_preview(index, crate::modeling::Tool::Subdivide);
    app.accept_modeling_preview();
    assert!(app.status.0, "{}", app.status.1);
    let copy = app.project.actors[index].asset;
    assert_ne!(source, copy);
    assert_eq!(
        app.project.assets[source].mesh.vertices.len(),
        source_vertices
    );
    assert_eq!(
        app.project.assets[copy].mesh.vertices.len(),
        source_vertices * 4
    );
    let glb = dir.path().join("edited-cube.glb");
    crate::model_export::write(&glb, &app.project.assets[copy].mesh)?;
    assert_eq!(
        crate::import::load(&glb)?.vertices.len(),
        source_vertices * 4
    );

    app.project.actors[index].physics = Some(crate::physics::PhysicsSettings {
        enabled: true,
        ..Default::default()
    });
    let initial = app.project.actors[index].position.y;
    assert!(app.execute_add_item(AddItem::ParticleEmitter, Some(Vec3::new(0., 2., 0.))));
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1160., 780.));
    let draw = |app: &mut Editor| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let refresh_at = |app: &mut Editor, frame| {
        app.transport.seek(frame);
        app.run_sequence_shortcut(commands::Action::SeqPlay);
        app.refresh_physics();
    };
    refresh_at(&mut app, 12);
    let sampled = app.physics_preview.transforms[&index];
    assert!(sampled.w_axis.y < initial - 0.5);
    draw(&mut app);
    assert!(app.gpu.active_particle_meshes() > 0);
    refresh_at(&mut app, 24);
    refresh_at(&mut app, 12);
    assert_eq!(app.physics_preview.transforms[&index], sampled);
    assert_eq!(app.project.actors[index].position.y, initial);
    app.project.save()?;
    let reopened = Project::open(dir.path())?;
    assert_eq!(reopened.actors[index].asset, copy);
    assert!(reopened.actors[index].physics.unwrap().enabled);
    assert!(reopened.actors.iter().any(|a| matches!(
        a.scene,
        Some(crate::project::SceneActor::ParticleEmitter(_))
    )));
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn ue_viewport_flight_and_performance_menu() -> Result<()> {
    use egui::{Event, Key, Modifiers, PointerButton};
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1300., 800.));
    let frame = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let rect = |id| ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).unwrap();
    let mouse = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let key = |key, pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let click = |app: &mut Editor, pos| {
        frame(
            app,
            vec![
                Event::PointerMoved(pos),
                mouse(pos, PointerButton::Primary, true),
            ],
        );
        frame(app, vec![mouse(pos, PointerButton::Primary, false)]);
        frame(app, vec![]);
    };

    frame(&mut app, vec![]);
    let passes = app.gpu.render_passes;
    frame(&mut app, vec![]);
    assert!(
        app.gpu.render_passes > passes,
        "Realtime redraws unchanged views"
    );
    click(&mut app, rect("test-performance-menu").center());
    click(&mut app, rect("test-realtime-viewport").center());
    assert!(!app.chrome.performance.realtime);
    let row = rect("test-scalability-menu");
    click(&mut app, row.center());
    frame(&mut app, vec![]);
    let panel = rect("test-scalability-panel");
    assert!(panel.right() <= row.left(), "scalability must not cover its parent: {panel:?}, {row:?}");
    let aa = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-scalability-aa", 3_u8)))).unwrap();
    click(&mut app, aa.center());
    assert!(app.chrome.performance.fxaa);
    assert!(app.gpu.display_grade.fxaa);
    frame(&mut app, vec![key(Key::Escape, true)]);
    frame(&mut app, vec![key(Key::Escape, false)]);
    let passes = app.gpu.render_passes;
    frame(&mut app, vec![]);
    assert_eq!(app.gpu.render_passes, passes);

    let full = app.gpu.drawable_extent();
    app.chrome.performance.override_percent = Some(50);
    app.chrome.performance.material = workspace::MaterialQuality::Medium;
    frame(&mut app, vec![]);
    assert_eq!(app.gpu.drawable_extent(), full.map(|n| n.div_ceil(2)));
    assert_eq!(app.gpu.material_quality, 2);
    assert_eq!(Viewport::new_capture(&state).material_quality, 0);

    let at = rect("test-viewport-rect").center();
    let ray = |cam: OrbitCamera| cam.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
    let (eye, forward) = ray(app.camera);
    let fov = app.free_view_config().fov_deg;
    frame(
        &mut app,
        vec![
            Event::PointerMoved(at),
            mouse(at, PointerButton::Secondary, true),
        ],
    );
    frame(
        &mut app,
        vec![
            Event::PointerMoved(at + Vec2::new(20., 8.)),
            Event::MouseMoved(Vec2::new(20., 8.)),
        ],
    );
    let (same_eye, rotated) = ray(app.camera);
    assert!((eye - same_eye).length() < 1e-5, "RMB look turns in place");
    assert!((forward - rotated).length() > 0.025);

    frame(&mut app, vec![key(Key::W, true), key(Key::Z, true)]);
    let (advanced, _) = ray(app.camera);
    assert!((advanced - same_eye).dot(rotated) > 0.01);
    assert!(app.free_view_config().fov_deg > fov);
    frame(
        &mut app,
        vec![key(Key::W, false), key(Key::Z, false), key(Key::E, true)],
    );
    let (lifted, _) = ray(app.camera);
    let lift = lifted - advanced;
    assert!(
        lift.y > 0.01 && lift.x.abs() + lift.z.abs() < 1e-5,
        "E is world up"
    );
    frame(
        &mut app,
        vec![
            key(Key::E, false),
            mouse(at, PointerButton::Secondary, false),
        ],
    );
    assert!((app.free_view_config().fov_deg - fov).abs() < 1e-5);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn orthographic_view_controls_share_the_editor_ray_and_camera_speed() -> Result<()> {
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut editor = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/quad.obj");
    editor.import_paths(vec![model], true, None);
    assert_eq!(editor.project.actors.len(), 1);
    // Move the mesh off the origin, so a successful viewport click also tests
    // projection and pan offsets rather than just the center pixel.
    editor.project.actors[0].position = Vec3::new(1.1, 0., 0.5);
    editor.selected_actor = None;
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1300., 800.));
    let none = egui::Modifiers::NONE;
    let alt = egui::Modifiers::ALT;
    let frame = |editor: &mut Editor, events: Vec<egui::Event>, modifiers| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| editor.draw(ctx),
        );
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let mouse = |pos, button, pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: none,
    };
    let view_rect = || {
        ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect")))
            .unwrap()
    };
    frame(&mut editor, vec![], none);
    frame(&mut editor, vec![key(egui::Key::J, alt)], alt);
    assert_eq!(editor.gpu.projection, Projection::Top);
    let rect = view_rect();
    let config = editor.free_view_config();
    let mat = editor.camera.matrix_for(rect.aspect_ratio(), config);
    let p = mat.project_point3(editor.project.actors[0].position);
    let at = rect.center() + Vec2::new(p.x, -p.y) * rect.size() * 0.5;
    frame(
        &mut editor,
        vec![
            egui::Event::PointerMoved(at),
            mouse(at, egui::PointerButton::Primary, true),
        ],
        none,
    );
    frame(
        &mut editor,
        vec![mouse(at, egui::PointerButton::Primary, false)],
        none,
    );
    assert_eq!(editor.selected_actor, Some(0));
    let (_, d) = editor.world_ray(rect, at);
    assert!((d + Vec3::Y).length() < 1e-4);
    let center = rect.center();
    let speed = editor.camera_speed_multiplier(editor.camera);
    let distance = editor.camera.distance;
    frame(
        &mut editor,
        vec![
            egui::Event::PointerMoved(center),
            mouse(center, egui::PointerButton::Secondary, true),
        ],
        none,
    );
    frame(
        &mut editor,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0., 120.),
            modifiers: none,
        }],
        none,
    );
    frame(
        &mut editor,
        vec![mouse(center, egui::PointerButton::Secondary, false)],
        none,
    );
    assert!(editor.camera_speed_multiplier(editor.camera) > speed);
    assert_eq!(
        editor.camera.distance, distance,
        "hold+wheel adjusts speed, not distance"
    );
    frame(
        &mut editor,
        vec![egui::Event::Key {
            key: egui::Key::J,
            physical_key: Some(egui::Key::J),
            pressed: false,
            repeat: false,
            modifiers: none,
        }],
        none,
    );
    let shifted = alt.plus(egui::Modifiers::SHIFT);
    frame(&mut editor, vec![key(egui::Key::J, shifted)], shifted);
    assert_eq!(editor.gpu.projection, Projection::Bottom);
    assert!(editor.execute_add_item(super::add_menu::AddItem::CameraActor, None));
    let new_camera = editor.project.actors.last().unwrap();
    assert!(
        new_camera.rotation.is_finite(),
        "vertical view must author a valid camera basis"
    );
    assert!(
        (new_camera
            .transform()
            .transform_vector3(-Vec3::Z)
            .normalize()
            - Vec3::Y)
            .length()
            < 1e-4
    );
    frame(&mut editor, vec![key(egui::Key::G, alt)], alt);
    assert_eq!(editor.gpu.projection, Projection::Perspective);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required; optionally set RE5_CUTS_CAPTURE"]
fn sequencer_camera_button_and_lock_follow_scrub_and_playback() -> Result<()> {
    use crate::project::{SceneActor, Starter};
    let gpu = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let project = Project::create_with_starter(dir.path(), "Cuts", Starter::Outdoor)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let free = app.camera;
    let size = [1360u32, 850u32];
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let draw = |app: &mut Editor, events| {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(size[0] as f32, size[1] as f32),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
        textures.borrow_mut().append(output.textures_delta);
        output.shapes
    };
    let widget = |name| {
        ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
            .unwrap()
    };
    let click = |app: &mut Editor, pos| {
        for pressed in [true, false] {
            draw(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        draw(app, vec![]);
    };

    app.toggle_sequencer();
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    click(&mut app, widget("test-seq-camera").center());
    let a = app.selected_actor.context("missing first camera")?;
    assert_eq!(app.project.sequence.cut_at(0), Some(a));
    assert_eq!(app.active_camera_index(), Some(a));

    app.run_command(&ctx, super::commands::Action::Undo);
    assert_eq!(app.project.sequence.cut_at(0), None);
    assert!(!app.project.actors.iter().any(|actor| actor.is_camera()));
    app.run_command(&ctx, super::commands::Action::Redo);
    assert_eq!(app.project.sequence.cut_at(0), Some(a));
    assert!(app.project.actors[a].is_camera());
    // Switching from a pilot to cuts must not leave a hidden writable pilot.
    app.pilot_camera = Some(a);
    click(&mut app, widget("test-seq-cut-lock").center());
    assert_eq!(app.active_camera_index(), Some(a));
    assert!(app.pilot_camera.is_none(), "cut lock retained a hidden pilot");

    let scrub = |app: &mut Editor, frame: u32| {
        let rect = widget("test-seq-ruler");
        click(
            app,
            Pos2::new(
                rect.left()
                    + 5.
                    + (rect.width() - 10.) * frame as f32 / crate::sequence::DEFAULT_LAST_FRAME as f32,
                rect.center().y,
            ),
        );
        assert_eq!(app.transport.frame(), frame);
    };
    scrub(&mut app, 72);
    click(&mut app, widget("test-seq-camera").center());
    let b = app.selected_actor.context("missing second camera")?;
    assert_ne!(a, b);
    assert_eq!(app.project.sequence.cut_at(72), Some(b));
    app.project.actors[b].position.x += 12.;
    if let Some(SceneActor::CineCamera(settings)) = app.project.actors[b].scene.as_mut() {
        settings.fov_deg = 62.;
    }
    draw(&mut app, vec![]);
    assert_eq!(app.gpu.fov_deg, 62.);
    scrub(&mut app, 71);
    assert_eq!(app.active_camera_index(), Some(a));
    assert_ne!(app.gpu.fov_deg, 62.);
    assert_eq!(
        app.selected_actor,
        Some(b),
        "cuts must not change selection"
    );
    app.transport.playing = true;
    app.transport.tick(2. / 24., 24);
    app.transport.playing = false;
    draw(&mut app, vec![]);
    assert_eq!(app.active_camera_index(), Some(b));
    assert_eq!(app.gpu.fov_deg, 62.);
    let pos = app.project.actors[b].position;
    let mut animated = app.project.actors[b].clone();
    animated.position.y += 2.;
    app.project
        .sequence
        .key(b, 72, Pose::capture(&app.project.actors[b]))?;
    app.project.sequence.key(b, 96, Pose::capture(&animated))?;
    scrub(&mut app, 84);
    let (camera, config) = app.displayed_view();
    let viewport = widget("test-viewport-rect");
    let (eye, _) = Editor::screen_ray(camera, config, viewport, viewport.center());
    assert!((eye - (pos + Vec3::Y)).length() < 0.001);
    click(&mut app, widget("test-seq-cut-lock").center());
    assert_eq!(app.displayed_view().0, free);
    click(&mut app, widget("test-seq-cut-lock").center());
    assert_eq!(app.active_camera_index(), Some(b));

    if let Some(file) = std::env::var_os("RE5_CUTS_CAPTURE") {
        let shapes = draw(&mut app, vec![egui::Event::PointerGone]);
        snapshot(&gpu, &ctx, shapes, textures.borrow().clone(), size, file)?;
    }
    let key = |key, pressed| egui::Event::Key {
        key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE,
    };
    let tap = |app: &mut Editor, k| {
        draw(app, vec![key(k, true)]);
        draw(app, vec![key(k, false)]);
    };
    let tracks = app.project.sequence.tracks.clone();
    // A picker has priority, then a single Escape restores the original
    // camera, not the previously piloted actor. This must not edit a cut.
    app.focus_pick_camera = Some(b);
    tap(&mut app, egui::Key::Escape);
    assert_eq!(app.active_camera_index(), Some(b));
    assert!(app.focus_pick_camera.is_none());
    tap(&mut app, egui::Key::Escape);
    assert_eq!(app.active_camera_index(), None);
    assert_eq!(app.displayed_view().0, free);
    assert_eq!(app.transport.frame(), 84);
    assert_eq!(app.selected_actor, Some(b));
    assert!(app.gpu.sensor_aspect.is_none());

    // Both kinds of locked view expose the same clickable escape hatch.
    for from_cut in [false, true] {
        if from_cut {
            click(&mut app, widget("test-seq-cut-lock").center());
        } else {
            app.pilot_camera = Some(a);
        }
        draw(&mut app, vec![]);
        assert!(app.active_camera_index().is_some());
        click(&mut app, widget("test-camera-free-view").center());
        assert_eq!(app.active_camera_index(), None);
        assert_eq!(app.displayed_view().0, free);
    }
    app.game_view = true;
    app.chrome.immersive = true;
    draw(&mut app, vec![]);
    tap(&mut app, egui::Key::Escape);
    assert!(!app.game_view && !app.chrome.immersive);
    draw(&mut app, vec![]);
    // Mouse navigation now moves only the free camera.
    let center = widget("test-viewport-rect").center();
    draw(&mut app, vec![egui::Event::PointerMoved(center)]);
    draw(&mut app, vec![egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0., 100.),
        modifiers: egui::Modifiers::NONE,
    }]);
    assert_ne!(app.camera, free);
    assert_eq!(app.project.actors[b].position, pos);
    app.camera = free;
    app.pilot_camera = Some(a);
    tap(&mut app, egui::Key::F);
    assert_eq!(app.active_camera_index(), None);
    assert_ne!(app.camera, free);
    app.camera = free;
    assert!(app.save());
    let reopened = Project::open(&app.project.root)?;
    assert_eq!(reopened.sequence.cut_at(71), Some(a));
    assert_eq!(reopened.sequence.cut_at(72), Some(b));
    assert_eq!(reopened.sequence.tracks, tracks);
    app.set_cut_lock(true);
    assert_eq!(app.active_camera_index(), Some(b));
    app.toggle_sequencer();
    assert_eq!(app.displayed_view().0, free);
    Ok(())
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn actor_browse_reveals_the_mesh_and_content_opens_scene_blueprints() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/triangle.glb");
    assert!(app.import_file(fixture, true));
    app.place_selected();
    app.select_actor(0);
    app.navigate_content(ContentPath::Root);
    app.show_content = false;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360., 850.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let click = |app: &mut Editor, id| {
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).unwrap().center();
        for pressed in [true, false] {
            draw(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        draw(app, vec![]);
    };
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    click(&mut app, "test-actor-menu");
    click(&mut app, "test-actor-browse");
    assert!(app.show_content);
    assert_eq!(app.selected_asset, Some(0));
    assert_eq!(app.content_path, ContentPath::Model(0, ContentKind::Meshes));
    assert!(ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-asset-tile", 0_usize)))).is_some());

    click(&mut app, "test-content-blueprints");
    assert!(app.blueprint_ui.is_open());
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn viewport_show_bloom_is_independent_from_the_movie_grade_and_resets() -> Result<()> {
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    let grade = crate::viewport::DisplayGrade {
        bloom: 1., vignette: 0.3, film_grain: 0.2, filmic: true, contrast: 1.15, ..Default::default()
    };
    app.set_project_display(0.5, grade);
    let ctx = egui::Context::default();
    theme(&ctx);
    let frame = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500., 900.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let widget = |id| ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(id))).unwrap().center();
    let click = |app: &mut Editor, id| {
        let pos = widget(id);
        for pressed in [true, false] {
            frame(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        frame(app, vec![]);
    };
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    assert_eq!(app.gpu.display_grade, grade);
    click(&mut app, "test-viewport-show");
    click(&mut app, "test-viewport-show-search");
    frame(&mut app, vec![egui::Event::Text("bloom".into())]);
    for _ in 0..3 {
        frame(&mut app, vec![egui::Event::PointerMoved(widget("test-viewport-show-post"))]);
    }
    click(&mut app, "test-viewport-show-bloom");
    assert_eq!(app.gpu.display_grade, crate::viewport::DisplayGrade { bloom: 0., ..grade });
    assert_eq!(app.display_grade(), grade);
    assert_eq!(app.gpu.exposure_ev, 0.5);
    assert!(!app.dirty);
    click(&mut app, "test-viewport-show-defaults");
    assert_eq!(app.gpu.display_grade, grade);
    assert!(!app.dirty);
    app.chrome.performance.post_quality = workspace::PreviewQuality::Medium;
    frame(&mut app, vec![]);
    assert_eq!(app.gpu.display_grade.bloom_taps, 4);
    assert_eq!(app.display_grade(), grade);
    Ok(())
}

#[test]
#[ignore = "native wgpu adapter required"]
fn post_volume_tracks_camera_eye_visibility_and_timeline_in_preview_and_export() -> Result<()> {
    use crate::project::{PostProcessSettings, SceneActor};
    use super::add_menu::AddItem;
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(dir.path())?)?;
    app.set_project_display(0., crate::viewport::DisplayGrade::default());
    app.camera = OrbitCamera { target: Vec3::ZERO, distance: 8., yaw: 0., pitch: 0., roll: 0. };
    let eye = app.camera.eye();
    assert!(app.place_add_item(AddItem::PostProcessVolume, Some(eye)));
    let volume = app.selected_actor.unwrap();
    let SceneActor::Volume(mut settings) = app.project.actors[volume].scene.unwrap() else { unreachable!() };
    settings.size = Vec3::ONE;
    settings.unbound = false;
    settings.post = Some(PostProcessSettings {
        saturation: Some(0.35), bloom: Some(1.5), convolution_bloom: Some(true), ..Default::default()
    });
    app.project.actors[volume].scene = Some(SceneActor::Volume(settings));
    let mut moved = app.project.actors[volume].clone();
    app.project.sequence.key(volume, 0, Pose::capture(&moved))?;
    moved.position = Vec3::ZERO;
    app.project.sequence.key(volume, 24, Pose::capture(&moved))?;
    app.show_sequencer = true;
    assert!(app.place_add_item(AddItem::CineCameraActor, None));
    let camera = app.selected_actor.unwrap();
    app.project.actors[camera].rotation = Vec3::ZERO;
    app.selected_actor = Some(camera);
    let ctx = egui::Context::default();
    theme(&ctx);
    let input = || egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500., 900.))),
        ..Default::default()
    };
    let draw = |app: &mut Editor| {
        let _ = ctx.run(input(), |ctx| app.draw(ctx));
    };
    let mut export = Viewport::new_capture(&gpu);
    let close = |actual: f32, expected: f32, view: &str, frame| {
        assert!((actual - expected).abs() < 1e-5, "{view}, frame {frame}: expected {expected}, got {actual}");
    };
    for (frame, visible, expected) in [(0, true, 0.35), (24, true, 1.), (0, false, 1.)] {
        app.project.actors[volume].visible = visible;
        app.transport.seek(frame);
        draw(&mut app);
        close(app.gpu.display_grade.saturation, expected, "main viewport", frame);
        close(app.camera_inset.as_ref().context("camera inset was not rendered")?
            .display_grade.saturation, expected, "inset", frame);

        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.animation_preview(ui));
        });
        close(app.animation_workspace.preview.as_ref().context("animation preview missing")?
            .display_grade.saturation, expected, "animation preview", frame);
        let exported = super::sequencer::test_capture_post_grade(&mut app, &mut export, camera, frame)?;
        close(exported.saturation, expected, "movie capture", frame);
        if frame == 0 && visible {
            for grade in [app.gpu.display_grade, app.camera_inset.as_ref().unwrap().display_grade,
                          app.animation_workspace.preview.as_ref().unwrap().display_grade, exported] {
                assert_eq!((grade.bloom, grade.bloom_taps), (1.5, 24));
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a native wgpu adapter and clicks the actual Details controls"]
fn spotlight_details_live_shadow_setting_saves_and_reopens() -> Result<()> {
    use crate::project::{SceneActor, SceneActorKind};
    let state = offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&state), Project::open(dir.path())?)?;
    let i = app.project.place_scene_actor(SceneActorKind::SpotLight, Vec3::ZERO)?;
    app.selected_actor = Some(i);
    app.dirty = false;
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 900.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.actor_details(ui));
            },
        );
    };
    let click = |app: &mut Editor, name| -> Result<()> {
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
            .context(name)?.center();
        for pressed in [true, false] {
            draw(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        Ok(())
    };
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    click(&mut app, "test-light-shadows-menu")?;
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    click(&mut app, "test-light-shadows-on")?;
    let get = |p: &Project| match p.actors[i].scene {
        Some(SceneActor::SpotLight(light)) => light,
        _ => panic!("expected a spotlight"),
    };
    assert_eq!(get(&app.project).live_shadows, Some(true));
    assert!(!get(&app.project).inverse_square_falloff);
    draw(&mut app, vec![]);
    click(&mut app, "test-light-inverse-square")?;
    assert!(get(&app.project).inverse_square_falloff);
    app.run_command(&ctx, commands::Action::Undo);
    assert!(!get(&app.project).inverse_square_falloff);
    assert_eq!(get(&app.project).live_shadows, Some(true));
    app.run_command(&ctx, commands::Action::Redo);
    assert!(get(&app.project).inverse_square_falloff);
    let before = get(&app.project);
    draw(&mut app, vec![]);
    assert_eq!(get(&app.project), before);
    click(&mut app, "test-source-watts")?;
    draw(&mut app, vec![egui::Event::Text("850".into()), egui::Event::Key {
        key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    draw(&mut app, vec![]);
    assert!((get(&app.project).source_watts() - 850.).abs() < 0.001);
    app.run_command(&ctx, commands::Action::Undo);
    assert_eq!(get(&app.project), before);
    app.run_command(&ctx, commands::Action::Redo);
    assert!((get(&app.project).source_watts() - 850.).abs() < 0.001);
    draw(&mut app, vec![]);
    assert_eq!(get(&app.project).spot_inner_cone_deg, None);
    click(&mut app, "test-custom-spot-cone")?;
    let custom = get(&app.project);
    assert_eq!(custom.spot_inner_cone_deg, Some(custom.legacy_spot_inner_cone_deg()));
    app.run_command(&ctx, commands::Action::Undo);
    assert_eq!(get(&app.project).spot_inner_cone_deg, None);
    app.run_command(&ctx, commands::Action::Redo);
    assert_eq!(get(&app.project), custom);
    assert!(app.dirty);
    assert!(app.save());
    let saved = get(&Project::open(dir.path())?);
    assert_eq!(saved, custom);
    Ok(())
}

#[test]
#[ignore = "native Details property controls, undo/redo and save/reopen"]
fn details_resets_individual_actor_properties() -> Result<()> {
    use crate::project::{SceneActor, SceneActorKind, Starter};
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create_with_starter(dir.path(), "Reset Preview", Starter::Outdoor)?;
    let sun = project.outdoor_role(SceneActorKind::DirectionalLight).unwrap();
    project.actors[sun].rotation = Vec3::new(4., 150., 0.);
    if let Some(SceneActor::DirectionalLight(light)) = &mut project.actors[sun].scene {
        light.intensity = 4.25;
        light.color = [0.2, 0.45, 0.7];
        light.live_shadows = Some(false);
    }
    let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    if let Some(SceneActor::CineCamera(cam)) = &mut project.actors[camera].scene {
        cam.focus_distance = 37.;
        cam.aperture = 6.3;
    }
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(780., 980.))),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.actor_details(ui));
        });
    };
    let click = |app: &mut Editor, property: &str| {
        for _ in 0..2 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-details-reset",property))))
            .expect(property).center();
        for pressed in [true, false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    let light = |p: &Project| match p.actors[sun].scene {
        Some(SceneActor::DirectionalLight(s)) => s,
        _ => unreachable!(),
    };
    app.select_actor(sun);
    click(&mut app, "Intensity");
    assert_eq!(light(&app.project).intensity, 2.15);
    assert_eq!(light(&app.project).color, [0.2,0.45,0.7]);
    assert_eq!(app.project.actors[sun].rotation, Vec3::new(4.,150.,0.));
    click(&mut app, "Rotation (degrees)");
    assert_eq!(app.project.actors[sun].rotation, Vec3::new(29.,145.,0.));
    app.run_command(&ctx, commands::Action::Undo);
    assert_eq!(app.project.actors[sun].rotation, Vec3::new(4.,150.,0.));
    app.run_command(&ctx, commands::Action::Redo);
    assert_eq!(app.project.actors[sun].rotation, Vec3::new(29.,145.,0.));
    click(&mut app, "Live Shadows");
    assert_eq!(light(&app.project).live_shadows, None);
    click(&mut app, "Light Color");
    assert_eq!(light(&app.project).color, [1.;3]);
    app.select_actor(camera);
    click(&mut app, "Manual Focus Distance (m)");
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(light(&reopened).intensity, 2.15);
    assert_eq!(light(&reopened).live_shadows, None);
    assert_eq!(reopened.actors[sun].rotation, Vec3::new(29.,145.,0.));
    let Some(SceneActor::CineCamera(cam)) = reopened.actors[camera].scene else { unreachable!() };
    assert_eq!(cam.focus_distance, 10.);
    assert_eq!(cam.aperture, 6.3);
    Ok(())
}

#[test]
fn toolbar_icon_bounds_align_to_physical_pixels_at_mixed_dpi() {
    let rect = Rect::from_center_size(egui::pos2(30.23, 51.61), Vec2::splat(16.));
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let snapped = aligned_icon_rect(rect, scale);
        for v in [snapped.min.x, snapped.min.y, snapped.max.x, snapped.max.y] {
            let p = v * scale;
            assert!((p - p.round()).abs() < 0.0001);
        }
        assert!(snapped.center().distance(rect.center()) < 1.0 / scale);
    }
}

#[test]
#[ignore = "native camera inset, pilot view and saved camera settings"]
fn camera_dof_and_spatial_aa_survive_low_post_quality() -> Result<()> {
    use crate::project::{SceneActor, SceneActorKind};
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let index = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Z * 20.)?;
    let mut camera = match project.actors[index].scene {
        Some(SceneActor::CineCamera(cam)) => cam,
        _ => unreachable!(),
    };
    camera.depth_of_field = true;
    camera.focus_distance = 19.;
    camera.fov_deg = 35.78;
    camera.aperture = 0.7;
    let optical = camera.focus_blur().unwrap();
    assert!(optical.normalized_radius * 220. < 0.75, "physical blur is subpixel in the reported setup");
    camera.focus_blur_scale = 12.;
    let enhanced = camera.focus_blur().unwrap();
    assert!(enhanced.normalized_radius * 220. > 2., "artistic blur should be visible in the inset");
    project.actors[index].scene = Some(SceneActor::CineCamera(camera));
    project.save()?;
    let reopened = Project::open_existing(&project.root)?;
    assert_eq!(reopened.actors[index].scene, Some(SceneActor::CineCamera(camera)));
    let mut app = Editor::from_project(Viewport::new(&gpu), reopened)?;
    app.select_actor(index);
    app.chrome.performance.post_quality = workspace::PreviewQuality::Low;
    app.chrome.performance.fxaa = true;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400.,880.))),
            ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    for _ in 0..3 { draw(&mut app); }
    let inset = app.camera_inset.as_ref().context("selected camera inset missing")?;
    assert_eq!(inset.focus_blur, Some(enhanced));
    assert!(inset.display_grade.fxaa);
    assert_eq!(inset.display_grade.bloom, 0.);
    assert_eq!(app.gpu.focus_blur, None, "free editor view should stay sharp");
    app.pilot_camera = Some(index);
    draw(&mut app);
    assert_eq!(app.gpu.focus_blur, Some(enhanced));
    app.chrome.show.post.depth_of_field = false;
    draw(&mut app);
    assert!(app.gpu.focus_blur.is_none());
    assert!(app.gpu.display_grade.fxaa);
    Ok(())
}

#[test]
#[ignore = "native widget studio editor integration"]
fn widget_blueprint_design_wire_preview_and_reopen() -> Result<()> {
    use crate::widget_blueprint::{Event, Op, Runtime, Wire};
    let gpu = offscreen_gpu()?;
    let temp = tempfile::tempdir()?;
    let mut app = Editor::from_project(Viewport::new(&gpu), Project::open(temp.path())?)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1470., 900.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, key: &str| {
        for _ in 0..2 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(key))).expect(key).center();
        for pressed in [true,false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    app.drawer_open = true;
    click(&mut app, "test-content-widgets");
    assert!(app.widget_ui.open);
    click(&mut app, "widget-add-button");
    click(&mut app, "widget-add-label");
    assert_eq!(app.project.widget_blueprint.widgets.len(), 2);
    click(&mut app, "widget-tab-graph");
    click(&mut app, "widget-example");
    assert_eq!(app.project.widget_blueprint.wires, [Wire { from: 1, port: 0, to: 2 }]);
    let before = app.history_snapshot();
    assert_eq!(app.project.widget_blueprint.add_node(Op::Seek { frame: 48 }), Some(3));
    app.record_edit("Add test seek node", before);
    click(&mut app, "widget-pin-out-2-0");
    click(&mut app, "widget-pin-in-3");
    assert_eq!(app.project.widget_blueprint.wires.len(), 2);
    app.run_command(&ctx, commands::Action::Undo);
    assert_eq!(app.project.widget_blueprint.wires.len(), 1);
    app.run_command(&ctx, commands::Action::Redo);
    assert_eq!(app.project.widget_blueprint.wires.len(), 2);
    click(&mut app, "widget-tab-preview");
    click(&mut app, "widget-live-1");
    assert_eq!(app.transport.frame(), 48);
    assert_eq!(app.project.widget_blueprint.widgets[1].text, "Label");
    click(&mut app, "widget-save");
    let loaded = Project::open_existing(temp.path())?;
    assert_eq!(loaded.widget_blueprint, app.project.widget_blueprint);
    let mut runtime = Runtime::new(&loaded.widget_blueprint);
    runtime.fire(&loaded.widget_blueprint, Event::Click(1));
    assert_eq!(runtime.widgets[1].text, "Button clicked!");
    Ok(())
}
#[test]
fn widget_functions_return_and_actor_targets_remap() -> Result<()> {
    use crate::widget_blueprint::{Command, Event, Op, Runtime, WidgetBlueprint, Wire};
    let mut doc = WidgetBlueprint::default();
    let start = doc.add_node(Op::OnStart).unwrap();
    let entry = doc.add_node(Op::Function { name: "Move prop".into() }).unwrap();
    let call = doc.add_node(Op::Call { function: Some(entry) }).unwrap();
    let offset = doc.add_node(Op::SetActorOffset { actor: Some(2), metres: [1., 2., 3.] }).unwrap();
    let yaw = doc.add_node(Op::SetActorYaw { actor: Some(2), degrees: 90. }).unwrap();
    let done = doc.add_node(Op::Return).unwrap();
    let seek = doc.add_node(Op::Seek { frame: 12 }).unwrap();
    for (from,to) in [(start,call),(call,seek),(entry,offset),(offset,yaw),(yaw,done)] {
        doc.connect(Wire {from, port:0, to})?;
    }
    assert!(doc.validate_actors(2).is_err());
    doc.validate_actors(3)?;
    assert!(doc.connect(Wire {from: yaw, port:0, to:call}).is_err());
    let mut rt = Runtime::new(&doc);
    assert_eq!(rt.fire(&doc, Event::Start), [Command::Seek(12)]);
    let m = rt.actor_transform(2, glam::Mat4::IDENTITY);
    assert!(m.transform_point3(Vec3::ZERO).abs_diff_eq(Vec3::new(1.,2.,3.), 1e-6));
    assert!(m.transform_vector3(Vec3::Z).abs_diff_eq(Vec3::X,1e-5));
    doc.actor_removed(0);
    doc.validate_actors(2)?;
    let mut rt = Runtime::new(&doc);
    rt.fire(&doc, Event::Start);
    assert_ne!(rt.actor_transform(1, glam::Mat4::IDENTITY), glam::Mat4::IDENTITY);
    assert_eq!(rt.actor_transform(0, glam::Mat4::IDENTITY), glam::Mat4::IDENTITY);
    doc.actor_removed(1);
    doc.validate_actors(1)?;
    doc.remove_node(entry);
    doc.validate()?;
    Ok(())
}

#[test]
#[ignore = "manual profiling; needs a wgpu adapter and RUST3D_PROFILE_PROJECT pointing at a project"]
fn profile_vrm_smooth_demo_frame_cost() -> Result<()> {
    use std::time::{Duration, Instant};
    let Some(root) = std::env::var_os("RUST3D_PROFILE_PROJECT").map(std::path::PathBuf::from)
    else {
        return Ok(());
    };
    let root = root.as_path();
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let project = Project::open(root).context("open demo project")?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project).context("editor from project")?;
    eprintln!("actors: {}", app.project.actors.len());

    // Whole-frame cost of the rig preview path.
    app.transport.seek(0);
    app.refresh_rig_poses(None);
    let frames = 30u32;
    let start = Instant::now();
    for frame in 0..frames {
        app.transport.seek(frame);
        app.refresh_rig_poses(None);
    }
    let total = start.elapsed();
    eprintln!(
        "refresh_rig_poses: {frames} frames {:?} => {:.2} ms/frame",
        total,
        total.as_secs_f64() * 1000.0 / frames as f64
    );
    eprintln!("posed meshes: {}", app.posed_meshes.len());

    // Where the per-frame time goes, for one frame.
    let frame = 30u32;
    app.transport.seek(frame);
    let fps = app.project.sequence.fps;
    let mut evaluated = Duration::ZERO;
    let mut rigs = Vec::new();
    for i in 0..app.project.actors.len() {
        if rigs.len() >= crate::rig::ACTIVE_RIGS {
            break;
        }
        let actor = &app.project.actors[i];
        let Some(rig) = animated_rig(&app.project, i, actor) else { continue };
        let t = Instant::now();
        let sample = actor.evaluated_rig_sample(rig, frame as f32, fps, || glam::Mat4::IDENTITY);
        evaluated += t.elapsed();
        rigs.push((rig.clone(), sample));
    }
    for (n, (rig, _)) in rigs.iter().enumerate() {
        let span_vertices: usize = rig.spans.iter().map(|s| s.vertices.len()).sum();
        let morph_entries: usize = rig
            .spans
            .iter()
            .map(|s| s.morphs.iter().map(Vec::len).sum::<usize>())
            .sum();
        eprintln!(
            "rig {n}: {} spans, {span_vertices} span vertices, source {}, morph entries {morph_entries} ({:.2} MiB)",
            rig.spans.len(),
            rig.source.len(),
            morph_entries as f64 * 24.0 / (1024.0 * 1024.0),
        );
    }
    let mut distinct = 0;
    for (n, (rig, sample)) in rigs.iter().enumerate() {
        if !rigs[..n]
            .iter()
            .any(|(r, s)| std::sync::Arc::ptr_eq(r, rig) && s == sample)
        {
            distinct += 1;
        }
    }
    eprintln!("{} live rigs, {distinct} distinct (rig, sample) poses", rigs.len());
    let vertices_total: u64 = rigs
        .iter()
        .filter_map(|(rig, sample)| rig.skin_sample(*sample))
        .map(|v| v.len() as u64)
        .sum();

    let t = Instant::now();
    let serial: Vec<_> = rigs.iter().map(|(rig, sample)| rig.skin_sample(*sample)).collect();
    let serial_time = t.elapsed();

    let parallel = || {
        std::thread::scope(|scope| {
            let handles: Vec<_> = rigs
                .iter()
                .map(|(rig, sample)| scope.spawn(move || rig.skin_sample(*sample)))
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
                .collect::<Vec<_>>()
        })
    };
    let t = Instant::now();
    let _warm = parallel();
    let warm_time = t.elapsed();
    let t = Instant::now();
    let _again = parallel();
    let parallel_time = t.elapsed();

    // In-place GPU rewrite of the same vertices.
    let t = Instant::now();
    let mut wrote = 0;
    let mut posed: Vec<_> = app.posed_meshes.values_mut().collect();
    for (posed, vertices) in posed.iter_mut().zip(serial.iter()) {
        if let Some(vertices) = vertices {
            if app.gpu.update_variant(&mut posed.mesh, vertices) {
                wrote += 1;
            }
        }
    }
    let update_time = t.elapsed();

    eprintln!(
        "{} rigs @ frame {frame}: evaluate {:?}, vertices {vertices_total}, skin serial {:?}, parallel(warm) {:?}, parallel {:?}, update_variant x{wrote} {:?}",
        rigs.len(), evaluated, serial_time, warm_time, parallel_time, update_time
    );
    Ok(())
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn foot_ik_target_pole_and_blend_edit_persist_and_reach_preview() -> Result<()> {
    use crate::pose_ik::Foot;
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let file = dir.path().join("leg.vrm");
    crate::rig::test_foot_avatar(&file)?;
    let asset = project.import(&file)?;
    let actor = project.place(asset)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let target = Vec3::new(0.15, 1.05, 0.08);
    let pole = Vec3::new(0.0, 0.9, 1.0);
    let last = app.project.sequence.last_frame();
    // Unsupported foot, out-of-range frame, invalid target and invalid blend.
    assert!(!app.edit_foot_ik_target(actor, Foot::Right, 3, Some(target), false, false));
    assert!(!app.edit_foot_ik_target(actor, Foot::Left, last + 1, Some(target), false, false));
    assert!(!app.edit_foot_ik_target(actor, Foot::Left, 3, Some(Vec3::new(f32::NAN, 0., 0.)), false, false));
    assert!(!app.edit_foot_ik_blend(actor, Foot::Left, 3, Some(1.5)));

    assert!(app.edit_foot_ik_target(actor, Foot::Left, 3, Some(target), false, false));
    assert!(app.edit_foot_ik_target(actor, Foot::Left, 3, Some(pole), false, true));
    assert!(app.edit_foot_ik_blend(actor, Foot::Left, 3, Some(0.35)));
    let sample_at = |app: &mut Editor| {
        app.transport.seek(3);
        app.refresh_rig_poses(Some(actor));
        app.posed_meshes[&actor].sample
    };
    let check = |app: &mut Editor| {
        let item = &app.project.actors[actor];
        assert_eq!(item.foot_target_keys[&Foot::Left][&3], target);
        assert_eq!(item.foot_pole_keys[&Foot::Left][&3], pole);
        assert_eq!(item.foot_ik_blend[&Foot::Left][&3], 0.35);
        let world = { let item = &app.project.actors[actor]; app.actor_visual_transform(actor, item) };
        let inverse = world.inverse();
        let sample = sample_at(app);
        assert_eq!(
            sample.foot_targets[Foot::Left.slot()].map(|contact| contact.position),
            Some(inverse.transform_point3(target))
        );
        assert_eq!(sample.foot_poles[Foot::Left.slot()], Some(inverse.transform_point3(pole)));
        assert!((sample.foot_ik_blend[Foot::Left.slot()] - 0.35).abs() < 1e-6);
    };
    check(&mut app);

    let ctx = egui::Context::default();
    theme(&ctx);
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(app.project.actors[actor].foot_ik_blend.is_empty());
    assert!(app.project.actors[actor].foot_target_keys.contains_key(&Foot::Left));
    app.run_command(&ctx, super::commands::Action::Redo);
    assert_eq!(app.project.actors[actor].foot_ik_blend[&Foot::Left][&3], 0.35);

    assert!(app.save());
    let project = Project::open(&app.project.root)?;
    assert_eq!(project.actors[actor].foot_target_keys[&Foot::Left][&3], target);
    assert_eq!(project.actors[actor].foot_pole_keys[&Foot::Left][&3], pole);
    assert_eq!(project.actors[actor].foot_ik_blend[&Foot::Left][&3], 0.35);
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    check(&mut app);

    // Clearing drops the whole foot IK setup in one undoable edit.
    assert!(app.edit_foot_ik_target(actor, Foot::Left, 3, None, true, false));
    let item = &app.project.actors[actor];
    assert!(item.foot_target_keys.is_empty());
    assert!(item.foot_pole_keys.is_empty());
    assert!(item.foot_ik_blend.is_empty());
    Ok(())
}

#[test]
#[ignore = "requires native adapter for the foot blend command"]
fn support_foot_hold_through_clip_blend_is_editable_and_preserves_keys() -> Result<()> {
    use crate::{pose_ik::{Foot, FootKey, foot_contact}, rig::{Playback, Section}};
    let gpu = offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let fixture = dir.path().join("leg.vrm");
    crate::rig::test_foot_avatar(&fixture)?;
    let mut project = Project::create(dir.path(), "Blend support foot")?;
    let asset = project.import(&fixture)?;
    let index = project.place(asset)?;
    let clips = vec![
        Section { playback: Playback::new(0), end: 20 },
        Section { playback: Playback { start_frame: 10, phase_frames: 6, ..Playback::new(0) }, end: 40 },
    ];
    project.actors[index].animation_sections = clips.clone();
    let mut pose = Pose::capture(&project.actors[index]);
    project.sequence.key(index, 10, pose)?;
    pose.position.x += 0.035;
    pose.rotation.y += 9.;
    project.sequence.key(index, 20, pose)?;
    let authored = project.sequence.tracks[&index].clone();
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.show_sequencer = true;
    app.transport.seek(9);
    assert!(app.hold_foot_through_clip_blend(index, Foot::Left, 4).is_err());
    app.transport.seek(12);
    app.project.actors[index].foot_keys.entry(Foot::Left).or_default().insert(18, FootKey::Plant(Vec3::X));
    assert!(app.hold_foot_through_clip_blend(index, Foot::Left, 4).is_err());
    assert_eq!(app.project.actors[index].foot_keys[&Foot::Left].len(), 1);
    app.project.actors[index].foot_keys.clear();

    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 600.))),
            events, ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| {
            app.foot_plants_menu(ui, index, 12, Some(Foot::Left));
        }); });
    };
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    let button = egui::Id::new(("test-hold-through-blend", Foot::Left.slot()));
    let pos = ctx.data(|d| d.get_temp::<Rect>(button)).context("missing hold button")?.center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }]);
    }
    let keys = &app.project.actors[index].foot_keys;
    assert!(keys[&Foot::Left][&12].is_plant());
    assert_eq!(keys[&Foot::Left][&20], FootKey::BlendOut);
    let anchor = foot_contact(keys, Foot::Left, 12.).unwrap().position;
    assert_eq!(foot_contact(keys, Foot::Left, 22.).unwrap().weight, 0.5);
    assert!(foot_contact(keys, Foot::Left, 24.).is_none());
    let rig = app.project.assets[asset].mesh.rig.as_ref().unwrap();
    for frame in [12., 14.5, 18.75, 19.99] {
        let item = &app.project.actors[index];
        let world = item.authored_transform(app.project.sequence.sample_subframe(index, frame), None);
        let sample = item.evaluated_rig_sample(rig, frame, app.project.sequence.fps, || world);
        let ankle = world.transform_point3(rig.foot_position(sample, Foot::Left).unwrap());
        assert!(ankle.distance(anchor) < 0.01, "{frame}: {ankle:?} != {anchor:?}");
    }
    assert_eq!(app.project.sequence.tracks[&index], authored);
    assert_eq!(app.project.actors[index].animation_sections, clips);
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(app.project.actors[index].foot_keys.is_empty());
    app.run_command(&ctx, super::commands::Action::Redo);
    assert!(app.save());
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.actors[index].foot_keys[&Foot::Left][&20], FootKey::BlendOut);
    Ok(())
}

#[test]
#[ignore = "native actor control via Widget Blueprint Preview"]
fn widget_blueprint_actor_action_changes_viewport_without_editing_scene() -> Result<()> {
    use crate::project::{SceneActorKind, Starter};
    use crate::widget_blueprint::{Op, WidgetKind, Wire};
    let gpu = offscreen_gpu()?;
    let temp = tempfile::tempdir()?;
    let mut project = Project::create_with_starter(temp.path(), "Widget Actor Preview", Starter::Outdoor)?;
    let sun = project.outdoor_role(SceneActorKind::DirectionalLight).context("starter sun")?;
    let button = project.widget_blueprint.add_widget(WidgetKind::Button).unwrap();
    let event = project.widget_blueprint.add_node(Op::OnClick { widget: Some(button) }).unwrap();
    let node = project.widget_blueprint.add_node(Op::SetActorVisible { actor: Some(sun), value: false }).unwrap();
    project.widget_blueprint.connect(Wire { from:event, port:0, to:node })?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.widget_ui.open = true;
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024., 710.))),
            events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let click = |app: &mut Editor, key: &str| {
        for _ in 0..2 { draw(app, vec![]); }
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(key))).expect(key).center();
        for pressed in [true,false] {
            draw(app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
        }
        draw(app, vec![]);
    };
    let pixels = |app: &Editor| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        app.gpu.read_rgba(app.gpu.drawable_extent(), &mut None, &mut bytes)?;
        Ok(bytes)
    };
    click(&mut app, "widget-tab-preview");
    let before = pixels(&app)?;
    click(&mut app, "widget-live-1");
    assert!(!app.widget_ui.actor_visible(sun, true));
    assert!(app.project.actors[sun].visible);
    let after = pixels(&app)?;
    assert_eq!(before.len(), after.len());
    let changed = before.chunks_exact(4).zip(after.chunks_exact(4)).filter(|(a,b)| a[1].abs_diff(b[1]) > 12).count();
    assert!(changed > 1000, "lighting visibility did not substantially affect rendered pixels: {changed}");
    app.widget_ui.open = false;
    draw(&mut app, vec![]);
    assert!(app.widget_ui.actor_visible(sun, true));
    Ok(())
}

#[test]
#[ignore = "requires a native adapter and R3D_PHYSICS_RECOVERY fixture directory"]
fn vrm_playback_lands_on_recovered_landscape() -> Result<()> {
    let root = std::env::var_os("R3D_PHYSICS_RECOVERY")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("Set R3D_PHYSICS_RECOVERY"))?;
    let mut project = if root.join("scene.autosave.re5.json").is_file() {
        Project::open_recovery(&root)?
    } else {
        Project::open_existing(&root)?
    };
    let actor = project.actors.iter().position(|a| a.name == "cyberpunk_girl")
        .ok_or_else(|| anyhow::anyhow!("Fixture needs cyberpunk_girl"))?;
    project.actors[actor].physics = Some(crate::physics::PhysicsSettings {
        enabled: true,
        ..Default::default()
    });
    let authored = project.actors[actor].position;
    let gpu = offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let info = gpu.adapter.get_info();
    eprintln!("{} ({:?})", info.name, info.backend);
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    app.run_sequence_shortcut(commands::Action::SeqPlay);
    assert!(app.transport.playing);
    let fps = app.project.sequence.fps;
    for _ in 0..8 {
        app.transport.tick(0.25, fps);
    }
    assert_eq!(app.transport.frame(), 2 * fps);
    app.refresh_physics();
    let item = &app.project.actors[actor];
    let (_, map, terrain) = app.project.physics_landscape().unwrap();
    let mesh = &app.meshes[item.asset];
    let (min, max) = Viewport::local_bounds(mesh).unwrap();
    let world = app.actor_visual_transform(actor, item);
    let pivot = world.transform_point3((min + max) * 0.5);
    let floor = map.height(terrain, pivot.x, pivot.z).unwrap();
    let rendered = world.transform_point3(min).y;
    eprintln!("Play frame {}: landscape Y={floor:.4}, collider bottom Y={rendered:.4}", app.transport.frame());
    assert!(floor < -0.1, "fixture should cover landscape below Floor Y = 0");
    assert!((rendered - floor).abs() < 0.005, "collider is not grounded on landscape");
    assert_eq!(item.position, authored, "Play must not mutate authored placement");
    app.run_sequence_shortcut(commands::Action::SeqPause);
    assert_eq!(app.transport.frame(), 2 * fps);
    assert_eq!(app.actor_visual_transform(actor, &app.project.actors[actor]).w_axis.truncate(), authored);
    app.project.actors[actor].position.y += 2.;
    app.refresh_physics();
    let edited = app.project.actors[actor].position;
    assert_eq!(app.actor_visual_transform(actor, &app.project.actors[actor]).w_axis.truncate(), edited);
    app.run_sequence_shortcut(commands::Action::SeqPlay);
    app.refresh_physics();
    let display = app.actor_visual_transform(actor, &app.project.actors[actor]);
    assert!((display.transform_point3(min).y - floor).abs() < 0.005);
    assert_eq!(app.project.actors[actor].position, edited);
    Ok(())
}

#[test]
#[ignore = "requires native graphics; optional R3D_RIG_FOCUS_PROJECT and R3D_RIG_FOCUS_VRM"]
fn project_opens_at_ground_and_animation_selection_shows_real_joint_markers() -> Result<()> {
    let state = offscreen_gpu()?;
    let temp = tempfile::tempdir()?;
    let mut project = if let Some(path) = std::env::var_os("R3D_RIG_FOCUS_PROJECT") {
        Project::open_existing(std::path::Path::new(&path))?
    } else {
        Project::create_with_starter(temp.path(), "Opening Focus", crate::project::Starter::Outdoor)?
    };
    let avatar = if let Some(path) = std::env::var_os("R3D_RIG_FOCUS_VRM") {
        PathBuf::from(path)
    } else {
        let path = temp.path().join("Arm.vrm");
        crate::rig::test_hand_avatar(&path)?;
        path
    };
    // Local project import copies assets into Content. Use the original
    // project only for a preview; never modify its assets or on-disk scene.
    let real_project = std::env::var_os("R3D_RIG_FOCUS_PROJECT").is_some();
    if real_project {
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        assert!(app.camera.target.abs().max_element() < 15. && app.camera.distance <= 18.1,
            "rather than the large outdoor default: {:?}", app.camera);
        let ctx = egui::Context::default();
        theme(&ctx);
        let size = [1470, 900];
        let mut snap_textures = egui::TexturesDelta::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let out = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO, Vec2::new(size[0] as f32, size[1] as f32))), ..Default::default() }, |ctx| app.draw(ctx));
            snap_textures.append(out.textures_delta);
            shapes = out.shapes;
        }
        if let Some(path) = std::env::var_os("R3D_OPENING_FOCUS_CAPTURE") {
            snapshot(&state, &ctx, shapes, snap_textures, size, path)?;
        }
        project = Project::create_with_starter(temp.path(), "Rig Controls", crate::project::Starter::Outdoor)?;
    }
    let terrain = project.terrain_actor().context("Landscape")?;
    project.actors[terrain].position.x = 43.;
    project.actors[terrain].position.z = -28.;
    let index = project.import(&avatar)?;
    let actor = project.place(index)?;
    project.actors[actor].position = Vec3::new(43., 0., -28.);
    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    assert!((app.camera.target.x-43.).abs() < 2. && (app.camera.target.z+28.).abs() < 2. && app.camera.distance <= 38.);
    app.select_actor(actor);
    assert!(!app.gizmo.fk_enabled, "ordinary selection should still allow actor transform");
    let ctx = egui::Context::default();
    theme(&ctx);
    let size = [1470, 900];
    let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
    let draw = |app: &mut Editor, events| {
        let out = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO, Vec2::new(size[0] as f32, size[1] as f32))), events, ..Default::default() }, |ctx| app.draw(ctx));
        textures.borrow_mut().append(out.textures_delta);
        out.shapes
    };
    let enter_animation = egui::Event::Key { key: egui::Key::Num8, physical_key: None,
        pressed: true, repeat: false, modifiers: egui::Modifiers::SHIFT };
    draw(&mut app, vec![enter_animation]);
    assert!(app.gizmo.fk_enabled, "Animation Mode should expose FK once a rig is selected");
    app.select_actor(terrain);
    assert!(!app.gizmo.fk_enabled);
    app.select_actor(actor);
    assert!(app.gizmo.fk_enabled);
    app.frame_selected();
    let mut shapes = Vec::new();
    for _ in 0..3 { shapes = draw(&mut app, vec![]); }
    let shown: usize = ctx.data(|d| d.get_temp(egui::Id::new("test-fk-marker-count"))).context("FK overlay drawn")?;
    assert!(shown >= 3);
    if std::env::var_os("R3D_RIG_FOCUS_VRM").is_some() { assert!(shown >= 40, "only {shown} joints"); }
    println!("Visible FK markers: {shown}");
    if let Some(path) = std::env::var_os("R3D_AUTO_RIG_CAPTURE") {
        snapshot(&state, &ctx, shapes, textures.take(), size, path)?;
    }
    Ok(())
}
