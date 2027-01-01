//! Projection and multisample regressions for the screen-space bounce gather.
use super::*;

const SIZE: [u32; 2] = [200, 128];

fn setup() -> Viewport {
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Bounce test: {:?}", state.adapter.get_info());
    let mut view = Viewport::new_capture(&state);
    view.show_grid = false;
    // Flat inputs let GI-on minus GI-off isolate only the screen-space transfer.
    view.unlit = true;
    view.temporal_aa = false;
    view.fov_deg = 40.;
    view.near_clip = Some(0.05);
    view.far_clip = Some(30.);
    view.display_grade.gi_radius = 40.;
    view
}

// An angled card facing the right half of the receiver. A black card cannot
// bounce light onto it, even if MSAA mixes the card edge with a bright wall.
fn cards(view: &Viewport, source: [f32; 3]) -> [GpuMesh; 2] {
    let quad = |p: [[f32; 3]; 4], normal, color| {
        view.upload(&Mesh {
            vertices: [0, 1, 2, 0, 2, 3]
                .map(|i| Vertex {
                    position: p[i],
                    normal,
                    color,
                })
                .to_vec(),
            ..Mesh::default()
        })
    };
    [
        quad(
            [[-4., -3., 0.], [4., -3., 0.], [4., 3., 0.], [-4., 3., 0.]],
            [0., 0., 1.],
            [0.25; 3],
        ),
        quad(
            [
                [-0.68, -0.45, 0.75],
                [-0.15, -0.45, 0.10],
                [-0.15, 0.45, 0.10],
                [-0.68, 0.45, 0.75],
            ],
            Vec3::new(0.65, 0., 0.53).normalize().to_array(),
            source,
        ),
    ]
}

fn bounce(
    view: &mut Viewport,
    meshes: &[GpuMesh; 2],
    distance: f32,
    x: f32,
    movie: bool,
) -> anyhow::Result<Vec<u8>> {
    let actors = meshes.each_ref().map(|mesh| Instance {
        mesh,
        transform: Mat4::IDENTITY,
        selected: false,
    });
    let cam = OrbitCamera {
        target: Vec3::X * x,
        distance,
        yaw: 0.,
        pitch: 0.,
        roll: 0.,
    };
    let mut frames = [Vec::new(), Vec::new()];
    for (i, bytes) in frames.iter_mut().enumerate() {
        view.display_grade.gi = i as f32;
        if movie {
            view.render_movie_sample(SIZE, &cam, &actors, None);
        } else {
            view.render(SIZE, &cam, &actors);
        }
        view.read_rgba(SIZE, &mut None, bytes)?;
    }
    let mut result = Vec::new();
    for y in 24..104 {
        for x in 100..145 {
            let k = 4 * (y * SIZE[0] as usize + x);
            result.push(frames[1][k].saturating_sub(frames[0][k]));
        }
    }
    Ok(result)
}

fn energy(frame: &[u8]) -> u64 {
    frame.iter().map(|&x| u64::from(x)).sum()
}

#[test]
#[ignore = "native GPU: fixed framing and moving orthographic camera"]
fn screen_space_gi_ortho_dolly() -> anyhow::Result<()> {
    let mut view = setup();
    let red = cards(&view, [1., 0., 0.]);
    let mut worst = 0.0_f64;
    for height_m in [2.5, 3.5] {
        view.projection = Projection::CameraOrthographic { height_m };
        for msaa in [false, true] {
            view.msaa4 = msaa;
            let mut data = Vec::new();
            for distance in [1.1, 2., 4., 8., 16.] {
                let frame = bounce(&mut view, &red, distance, 0., false)?;
                assert_eq!(frame, bounce(&mut view, &red, distance, 0., true)?);
                data.push(frame);
            }
            let sums: Vec<_> = data.iter().map(|v| energy(v)).collect();
            let diff = data
                .iter()
                .map(|v| {
                    v.iter()
                        .zip(&data[2])
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum::<u64>()
                })
                .max()
                .unwrap();
            eprintln!(
                "SSGI dolly height={height_m} msaa={msaa} sums={sums:?}, max absolute drift={diff}"
            );
            assert!(sums[2] > 1000);
            worst = worst.max(diff as f64 / sums[2] as f64);
        }
    }
    assert!(worst < 0.01, "fixed framing changed bounce by {worst}");
    Ok(())
}

#[test]
#[ignore = "native GPU: false SSGI from a dark silhouette over a bright surface"]
fn screen_space_gi_msaa_edge() -> anyhow::Result<()> {
    let mut view = setup();
    assert!(view.msaa4_supported);
    let black = cards(&view, [0.; 3]);
    let red = cards(&view, [1., 0., 0.]);
    let mut total_leaks = 0;
    for projection in [
        Projection::Perspective,
        Projection::CameraOrthographic { height_m: 3. },
    ] {
        view.projection = projection;
        let mut totals = [0; 2];
        let mut leaks = [0; 2];
        for (i, msaa) in [false, true].into_iter().enumerate() {
            view.msaa4 = msaa;
            for step in 0..8 {
                let x = step as f32 * 0.003;
                let dark = bounce(&mut view, &black, 4., x, false)?;
                leaks[i] += energy(&dark);
                totals[i] += energy(&bounce(&mut view, &red, 4., x, false)?);
                assert_eq!(dark, bounce(&mut view, &black, 4., x, true)?);
            }
        }
        eprintln!("SSGI pan {projection:?} 1x/4x black={leaks:?} red={totals:?}");
        total_leaks += leaks.iter().sum::<u64>();
        // Simply rejecting all edge taps loses 14–16% in this setup.
        assert!(totals[0] > 10000 && totals[1].abs_diff(totals[0]) * 10 < totals[0]);
    }
    assert_eq!(total_leaks, 0);
    Ok(())
}
