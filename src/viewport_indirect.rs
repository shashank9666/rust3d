//! GPU visibility for repeated static meshes. No readback in the frame loop.
use super::{DrawBounds, InstanceData, Mat4, Pod, Zeroable};
use glam::Vec4;
use wgpu::BufferUsages as Usage;

pub(super) const MIN_GROUP: usize = 32;
pub(super) const MAX_GROUP: usize = 64 * u32::BITS as usize;
const ROW: u64 = std::mem::size_of::<InstanceData>() as u64;
const COMMAND: u64 = 16;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Camera {
    vp: [[f32; 4]; 4],
    distance_plane: [f32; 4],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Job {
    mesh_min: [f32; 4],
    mesh_max: [f32; 4],
    section_min: [f32; 4],
    section_max: [f32; 4],
    rows: [u32; 4],
    vertices: [u32; 4],
}

#[derive(Default)]
pub(super) struct Plan {
    pub(super) source: Vec<InstanceData>,
    pub(super) capacity: usize,
    jobs: Vec<Job>,
}

impl Plan {
    pub(super) fn section(
        &mut self,
        bounds: DrawBounds,
        section: Option<DrawBounds>,
        input: u32,
        count: u32,
        vertices: &std::ops::Range<u32>,
    ) -> (u32, std::ops::Range<u32>) {
        let slot = self.jobs.len() as u32;
        let start = self.capacity as u32;
        let clip = section.unwrap_or(bounds);
        self.jobs.push(Job {
            mesh_min: bounds.min.extend(0.).to_array(),
            mesh_max: bounds.max.extend(0.).to_array(),
            section_min: clip.min.extend(0.).to_array(),
            section_max: clip.max.extend(0.).to_array(),
            rows: [input, start, count, u32::from(section.is_some())],
            vertices: [vertices.start, vertices.end - vertices.start, 0, 0],
        });
        self.capacity += count as usize;
        (slot, start..start + count)
    }
}

pub(super) struct Stream {
    pipeline: wgpu::ComputePipeline,
    buffers: Buffers,
}

struct Buffers {
    camera: wgpu::Buffer,
    jobs: wgpu::Buffer,
    source: wgpu::Buffer,
    compacted: wgpu::Buffer,
    commands: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Buffers {
    fn new(device: &wgpu::Device, pipeline: &wgpu::ComputePipeline, plan: &Plan) -> Self {
        let buffer = |name, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(name),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let rows = plan.capacity.next_power_of_two() as u64;
        let groups = plan.jobs.len().next_power_of_two() as u64;
        let camera = buffer(
            "culling view",
            std::mem::size_of::<Camera>() as u64,
            Usage::UNIFORM | Usage::COPY_DST,
        );
        let source = buffer(
            "candidate rows",
            rows * ROW,
            Usage::STORAGE | Usage::COPY_DST,
        );
        let compacted = buffer("visible rows", rows * ROW, Usage::STORAGE | Usage::VERTEX);
        let jobs = buffer(
            "cull sections",
            groups * std::mem::size_of::<Job>() as u64,
            Usage::STORAGE | Usage::COPY_DST,
        );
        let commands = buffer(
            "indirect draws",
            groups * COMMAND,
            Usage::STORAGE | Usage::INDIRECT | Usage::COPY_SRC,
        );
        let entries: Vec<_> = [&camera, &jobs, &source, &compacted, &commands]
            .into_iter()
            .enumerate()
            .map(|(index, b)| wgpu::BindGroupEntry {
                binding: index as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("static mesh culling"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            camera,
            jobs,
            source,
            compacted,
            commands,
            group,
        }
    }
}

impl Stream {
    pub(super) fn supported(state: &egui_wgpu::RenderState) -> bool {
        let limits = state.device.limits();
        let bytes = (super::viewport_instancing::MAX_EXTRA_RECORDS as u64) * ROW;
        state.adapter.get_downlevel_capabilities().flags.contains(
            wgpu::DownlevelFlags::COMPUTE_SHADERS | wgpu::DownlevelFlags::INDIRECT_EXECUTION,
        ) && limits.max_storage_buffers_per_shader_stage >= 4
            && limits.max_compute_workgroup_size_x >= 64
            && limits.max_compute_invocations_per_workgroup >= 64
            && limits.max_compute_workgroup_storage_size >= 256
            && limits.max_compute_workgroups_per_dimension >= 1024
            && u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size)
                >= bytes
    }

    pub(super) fn encode(
        cache: &mut Option<Self>,
        state: &egui_wgpu::RenderState,
        encoder: &mut wgpu::CommandEncoder,
        plan: &Plan,
        vp: Mat4,
        distance: Option<Vec4>,
    ) {
        if plan.jobs.is_empty() {
            return;
        }
        let device = &state.device;
        let stream = cache.get_or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("static instance culling"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shaders/instance_cull.wgsl").into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("compact visible instance rows"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
            let buffers = Buffers::new(device, &pipeline, plan);
            Self { pipeline, buffers }
        });
        if stream.buffers.compacted.size() < plan.capacity as u64 * ROW
            || stream.buffers.commands.size() < plan.jobs.len() as u64 * COMMAND
        {
            stream.buffers = Buffers::new(device, &stream.pipeline, plan);
        }
        let b = &stream.buffers;
        let camera = Camera {
            vp: vp.to_cols_array_2d(),
            distance_plane: distance.unwrap_or(Vec4::W).to_array(),
        };
        state
            .queue
            .write_buffer(&b.camera, 0, bytemuck::bytes_of(&camera));
        state
            .queue
            .write_buffer(&b.source, 0, bytemuck::cast_slice(&plan.source));
        state
            .queue
            .write_buffer(&b.jobs, 0, bytemuck::cast_slice(&plan.jobs));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("frustum and draw distance"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&stream.pipeline);
        pass.set_bind_group(0, &b.group, &[]);
        pass.dispatch_workgroups(plan.jobs.len() as u32, 1, 1);
    }

    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        slot: u32,
        start: u32,
        original: &wgpu::Buffer,
    ) {
        pass.set_vertex_buffer(1, self.buffers.compacted.slice(u64::from(start) * ROW..));
        pass.draw_indirect(&self.buffers.commands, u64::from(slot) * COMMAND);
        pass.set_vertex_buffer(1, original.slice(..));
    }
}

#[cfg(test)]
#[test]
#[ignore = "native GPU: read back indirect arguments and compare to CPU instancing"]
fn indirect_matches_static_batches_in_motion() -> anyhow::Result<()> {
    use super::{Instance, OrbitCamera, ViewMode, Viewport};
    use glam::Vec3;
    let state =
        crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Indirect GPU: {:?}", state.adapter.get_info());
    anyhow::ensure!(
        Stream::supported(&state),
        "requires compute and indirect execution"
    );
    let mut v = Viewport::new(&state);
    v.show_grid = false;
    v.temporal_aa = false;
    v.occlusion_enabled = false;
    v.set_gpu_instancing(true);
    let read = |v: &mut Viewport,
                scene: &[Instance<'_>],
                x: f32,
                limit: Option<f32>|
     -> anyhow::Result<Vec<u8>> {
        v.draw_distance = limit;
        let camera = OrbitCamera {
            target: Vec3::X * x,
            distance: 5.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        v.render([256, 160], &camera, scene);
        let mut pixels = vec![];
        v.read_rgba([256, 160], &mut None, &mut pixels)?;
        Ok(pixels)
    };
    for (name, n, scale) in [("material-panels", 161, 0.10), ("triangle", 2113, 0.06)] {
        let path = format!("fixtures/import/{name}.glb");
        let mesh = v.upload(&crate::import::load(std::path::Path::new(&path))?);
        let scene: Vec<_> = (0..n)
            .map(|i| Instance {
                mesh: &mesh,
                selected: false,
                transform: Mat4::from_translation(Vec3::new(
                    ((i % 23) as f32 - 11.) * 0.39,
                    ((i / 23) as f32 - 3.) * 0.38,
                    (i % 3) as f32 * 0.35,
                )) * Mat4::from_scale(Vec3::new(
                    if i % 2 == 0 { scale } else { -scale },
                    scale,
                    scale,
                )),
            })
            .collect();
        for msaa in [false, true] {
            v.msaa4 = msaa;
            v.display_grade.gi = if msaa { 0.3 } else { 0. };
            v.display_grade.ssr = if msaa { 0.5 } else { 0. };
            let poses = [
                (0., None),
                (1.1, None),
                (1.4, Some(4.8)),
                (20., None),
                (0., None),
            ];
            v.set_gpu_indirect(false);
            let mut expected = vec![];
            for (x, d) in poses {
                expected.push((read(&mut v, &scene, x, d)?, v.work.triangles));
            }
            assert!(expected[0].1 > expected[2].1 && expected[2].1 > 0);
            assert_eq!(expected[3].1, 0);
            assert!(expected[0].0 != expected[3].0, "empty control");
            v.set_gpu_indirect(true);
            for ((x, d), (image, triangles)) in poses.into_iter().zip(expected) {
                let actual = read(&mut v, &scene, x, d)?;
                assert!(image == actual, "{name} x={x}, msaa={msaa}: pixel mismatch");
                let draws = v.work.indirect_draws;
                assert!(
                    draws >= 2 && draws == v.work.mesh_draws,
                    "expected multiple indirect commands"
                );
                let device = &state.device;
                let size = u64::from(draws) * COMMAND;
                let staging = device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage: Usage::MAP_READ | Usage::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut encoder = device.create_command_encoder(&Default::default());
                encoder.copy_buffer_to_buffer(
                    &v.indirect_stream.as_ref().unwrap().buffers.commands,
                    0,
                    &staging,
                    0,
                    size,
                );
                state.queue.submit([encoder.finish()]);
                let (tx, rx) = std::sync::mpsc::channel();
                staging
                    .slice(..)
                    .map_async(wgpu::MapMode::Read, move |s| tx.send(s).unwrap());
                let _ = device.poll(wgpu::Maintain::Wait);
                rx.recv()??;
                let data = staging.slice(..).get_mapped_range();
                let args: &[[u32; 4]] = bytemuck::cast_slice(&data);
                let count: u64 = args
                    .iter()
                    .map(|&[verts, copies, _, first]| {
                        assert_eq!(first, 0);
                        u64::from(verts / 3) * u64::from(copies)
                    })
                    .sum();
                assert_eq!(triangles, count);
                eprintln!("{name} {n} candidates MSAA={msaa} x={x}: {draws} commands, {count} triangles, identical");
            }
        }
        v.set_view_mode(ViewMode::ActorColors);
        read(&mut v, &scene, 0., None)?;
        assert_eq!(v.work.indirect_draws, 0);
        v.set_view_mode(ViewMode::Lit);
    }
    Ok(())
}
