//! GPU skinning must reproduce the CPU reference path vertex for vertex.

use super::*;
use anyhow::{Context, Result};

fn read_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    size: u64,
) -> Vec<u8> {
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("skin readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("skin readback"),
    });
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::Maintain::Wait);
    let data = slice.get_mapped_range().to_vec();
    staging.unmap();
    data
}

fn assert_gpu_matches_cpu(
    viewport: &mut Viewport,
    state: &egui_wgpu::RenderState,
    base: &GpuMesh,
    rig: &std::sync::Arc<crate::rig::Rig>,
    sample: crate::rig::Sample,
) -> Result<()> {
    let cpu = rig.skin_sample(sample).context("cpu skin")?;
    let data = rig.gpu_skin_data().context("gpu skin data")?;
    let palette = rig.gpu_skin_palette(sample).context("gpu palette")?;
    let weights = rig.morph_weights(sample);
    assert_eq!(palette.len(), data.joints);

    let mut variant = viewport.gpu_skin_variant(base, &data).context("gpu variant")?;
    assert_eq!(variant.count as usize, cpu.len());
    assert!(viewport.skin_variant(&mut variant, &palette, &weights));

    let size = (variant.count as usize * std::mem::size_of::<Vertex>()) as u64;
    let bytes = read_buffer(&state.device, &state.queue, &variant.vertices, size);
    let gpu: Vec<Vertex> = bytes
        .chunks_exact(std::mem::size_of::<Vertex>())
        .map(bytemuck::pod_read_unaligned)
        .collect();
    assert_eq!(gpu.len(), cpu.len());

    let mut worst = 0.0_f32;
    for (expected, actual) in cpu.iter().zip(&gpu) {
        let error = expected
            .position
            .iter()
            .chain(&expected.normal)
            .chain(&expected.color)
            .zip(actual.position.iter().chain(&actual.normal).chain(&actual.color))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        worst = worst.max(error);
    }
    assert!(worst < 1e-4, "gpu skinning deviates from the cpu path by {worst}");
    Ok(())
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn gpu_skin_matches_cpu_skin_sample() -> Result<()> {
    let state = crate::editor::tests::offscreen_gpu()?;
    let mut viewport = Viewport::new(&state);
    let dir = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(dir.path())?;
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    let asset = project.import(&source)?;
    let actor = project.place(asset)?;
    let rig = project.assets[asset].mesh.rig.clone().context("fixture has a rig")?;
    let sections = project.actors[actor].animation_sections.clone();
    let sample = rig.sample(None, &sections, 36., 24);
    let base = viewport.upload(&project.assets[asset].mesh);
    assert_gpu_matches_cpu(&mut viewport, &state, &base, &rig, sample)
}

#[test]
#[ignore = "requires a wgpu adapter and RUST3D_PROFILE_PROJECT with a morph-animated rig"]
fn gpu_skin_with_morphs_matches_cpu_skin_sample() -> Result<()> {
    let Some(root) =
        std::env::var_os("RUST3D_PROFILE_PROJECT").map(std::path::PathBuf::from)
    else {
        return Ok(());
    };
    let state = crate::editor::tests::offscreen_gpu()?;
    let mut viewport = Viewport::new(&state);
    let project = crate::project::Project::open(&root)?;
    let (actor, rig) = project
        .actors
        .iter()
        .enumerate()
        .find_map(|(i, actor)| {
            let rig = project.assets.get(actor.asset)?.mesh.rig.clone()?;
            let morphs = rig
                .spans
                .iter()
                .any(|span| span.morphs.iter().any(|deltas| !deltas.is_empty()));
            morphs.then_some((i, rig))
        })
        .context("no morph-animated rig in the project")?;
    let sections = project.actors[actor].animation_sections.clone();
    let mut sample = rig.sample(None, &sections, 36., 30);
    // Force every mouth morph on so the sparse delta path runs.
    sample.mouth = [0.5; 5];
    let base = viewport.upload(&project.assets[project.actors[actor].asset].mesh);
    assert_gpu_matches_cpu(&mut viewport, &state, &base, &rig, sample)
}
