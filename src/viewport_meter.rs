//! Frame-local exposure. One workgroup reduces the picture before SDR
//! grading. No CPU readback, previous-camera state or per-pixel reduction.
use super::DISPLAY_BUFFER_SIZE;

pub(super) struct Meter {
    pipeline: wgpu::ComputePipeline,
    result: wgpu::Buffer,
}

// DisplayValues[14] = GI strength, radius, minimum EV, maximum EV.
// Write the two bounds to the same measured EV for just this resolve.
// render_sample uploads fresh authored bounds before the next dispatch.
const EV_OFFSET: u64 = 14 * 16 + 8;
const _: () = assert!(DISPLAY_BUFFER_SIZE == 17 * 16);

impl Meter {
    pub fn supported(limits: &wgpu::Limits) -> bool {
        limits.max_compute_invocations_per_workgroup >= 128
            && limits.max_compute_workgroup_size_x >= 128
            && limits.max_compute_workgroup_storage_size >= 512
            && limits.max_storage_buffers_per_shader_stage > 0
    }

    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("picture exposure"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/meter.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("picture exposure"),
            layout: None,
            module: &module,
            entry_point: Some("meter"),
            compilation_options: Default::default(),
            cache: None,
        });
        let result = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("metered EV"),
            size: 8,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        Self { pipeline, result }
    }

    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        grade: &wgpu::Buffer,
    ) {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("exposure input"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 1, resource: grade.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.result.as_entire_binding() },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("meter HDR picture"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.result, 0, grade, EV_OFFSET, 8);
    }
}
