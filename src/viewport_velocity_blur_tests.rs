use super::*;
use crate::{
    mesh::{Mesh, Vertex},
    viewport::{tests::gpu_fixture_with_preference, Viewport},
};
use glam::Vec3;

#[test]
fn rejects_invalid_motion_gates_and_clipping_planes() {
    assert!(valid_viewport([1920, 1080], [240., 0., 1440., 1080.], 0.1, 240.));
    assert!(!valid_viewport([64, 64], [-1., 0., 64., 64.], 0.1, 240.));
    assert!(!valid_viewport([64, 64], [0., 0., 65., 64.], 0.1, 240.));
    assert!(!valid_viewport([64, 64], [0., 0., f32::NAN, 64.], 0.1, 240.));
    assert!(!valid_viewport([64, 64], [0., 0., 64., 64.], 0.1, 0.01));
}

fn panel(x0: f32, x1: f32, y0: f32, y1: f32, z: f32, light: f32) -> Mesh {
    let vertices = [
        [x0, y0, z], [x1, y0, z], [x1, y1, z],
        [x0, y0, z], [x1, y1, z], [x0, y1, z],
    ].into_iter().map(|position| Vertex { position, normal: [0., 0., 1.], color: [light; 3] }).collect();
    Mesh { vertices, ..Default::default() }
}

fn red_channel(
    state: &egui_wgpu::RenderState,
    mut encoder: w::CommandEncoder,
    texture: &w::Texture,
) -> Vec<u16> {
    let read = state.device.create_buffer(&w::BufferDescriptor {
        label: Some("read motion blur HDR"),
        size: 64 * 64 * 8,
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        w::TexelCopyTextureInfo { texture, mip_level: 0, origin: w::Origin3d::ZERO, aspect: w::TextureAspect::All },
        w::TexelCopyBufferInfo {
            buffer: &read,
            layout: w::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(512), rows_per_image: Some(64) },
        },
        w::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
    );
    state.queue.submit([encoder.finish()]);
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(w::MapMode::Read, move |result| tx.send(result).expect("readback receiver"));
    let _ = state.device.poll(w::Maintain::Wait);
    rx.recv().expect("readback callback").expect("HDR mapped");
    let samples = slice.get_mapped_range().chunks_exact(8).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    read.unmap();
    samples
}

#[test]
#[ignore = "requires a native wgpu adapter"]
fn one_shading_motion_vectors_blur_rigid_and_camera_motion_without_crossing_depth_or_cut() {
    let state = gpu_fixture_with_preference(w::PowerPreference::HighPerformance);
    eprintln!("Velocity blur adapter {:?}", state.adapter.get_info());
    let mut view = Viewport::new_capture(&state);
    view.show_grid = false;
    view.unlit = true;
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
    let plate = view.upload(&panel(-0.35, 0.35, -0.65, 0.65, 0., 1.));
    // A dark foreground patch covers the upper part of the left-edge trail.
    let near_panel = view.upload(&panel(-0.40, -0.25, 0.12, 0.50, 1., 0.));
    let instances = [
        Instance { mesh: &plate, transform: Mat4::IDENTITY, selected: false },
        Instance { mesh: &near_panel, transform: Mat4::IDENTITY, selected: false },
    ];
    view.render([64, 64], &camera, &instances);
    let encode = || state.device.create_command_encoder(&Default::default());
    let baseline = red_channel(&state, encode(), &view.target._hdr);
    let mut blur = VelocityBlur::new(&state.device);
    let config = view.view_config();
    let basis = camera.basis(config);
    let vp = camera.matrix_for(1., config);
    let gate = [0., 0., 64., 64.];
    let movement = |x| Mat4::from_translation(Vec3::X * x);
    let centered = Motion {
        open: (camera, config), close: (camera, config), past_fraction: 0.5,
        rigid: vec![Some((movement(-0.45), movement(0.45))), None],
    };
    let draw = |blur: &mut VelocityBlur, motion: &Motion| -> Option<Vec<u16>> {
        let mut encoder = encode();
        let image = blur.encode(&state.device, &state.queue, &mut encoder, [64, 64], gate, vp, basis.near, basis.far,
            false, &view.target.depth_view, &view.target.hdr_view, &instances, motion)?;
        Some(red_channel(&state, encoder, image))
    };
    let at = |x: usize, y: usize| y * 64 + x;
    let rigid = draw(&mut blur, &centered).expect("rigid motion pass");
    assert!(rigid[at(23, 32)] > baseline[at(23, 32)] + 64, "rigid motion did not soften the bright edge");
    assert_eq!(rigid[at(23, 24)], baseline[at(23, 24)], "background streak leaked through a nearer opaque object");
    assert_eq!(rigid[at(4, 32)], baseline[at(4, 32)], "out-of-range pixels changed");
    let asymmetric = Motion { past_fraction: 0., ..centered };
    let late = draw(&mut blur, &asymmetric).expect("one-sided motion pass");
    assert_eq!(late[at(23, 32)], baseline[at(23, 32)], "opening alignment reached backwards");
    assert!(late[at(41, 32)] > baseline[at(41, 32)] + 64, "opening alignment omitted the outgoing trail");

    let offset = |x| OrbitCamera { target: Vec3::X * x, ..camera };
    let tracked = Motion { open: (offset(-0.45), config), close: (offset(0.45), config),
        rigid: vec![None, None], past_fraction: 0.5 };
    let camera_blur = draw(&mut blur, &tracked).expect("camera-only pass");
    assert!(camera_blur[at(23, 32)] > baseline[at(23, 32)] + 64, "camera pan did not soften the edge");
    let cut = Motion { open: (camera, config), close: (camera, config), ..tracked };
    assert!(draw(&mut blur, &cut).is_none(), "a zero-span cut must not reuse an earlier motion field");
    // The actual viewport export entry point must feed the composited HDR
    // into grading, then render a normal frame again without history bleed.
    let mut staging = None;
    let mut pristine = Vec::new();
    view.render_movie_sample([64,64], &camera, &instances, None);
    view.read_rgba([64,64], &mut staging, &mut pristine).unwrap();
    let mut integrated = Vec::new();
    view.render_movie_velocity([64,64], &camera, &instances, &asymmetric);
    view.read_rgba([64,64], &mut staging, &mut integrated).unwrap();
    assert_ne!(pristine, integrated, "fast export must grade the motion-vector HDR output");
    let mut after_cut = Vec::new();
    view.render_movie_sample([64,64], &camera, &instances, None);
    view.read_rgba([64,64], &mut staging, &mut after_cut).unwrap();
    assert_eq!(pristine, after_cut, "a normal frame must not retain motion-vector color");
    eprintln!("Foreground protected; camera/rigid motion visible; integrated graded color clears on a cut.");
}
