use super::HDR_FORMAT;

/// Threshold before reducing resolution so a thin highlight is not averaged
/// below threshold. Subsequent levels filter only extracted linear radiance.
const SHADER: &str = r#"
struct Display { grade: vec4<f32>, lens: vec4<f32>, gate: vec4<f32>, finish: vec4<f32>, bloom: vec4<f32>, flare: vec4<f32>, color: vec4<f32> }
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> params: Display;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn highlight(pixel: vec2<i32>) -> vec3<f32> {
    let lo = vec2<i32>(params.gate.xy);
    let hi = min(lo + vec2<i32>(params.gate.zw), vec2<i32>(textureDimensions(source)));
    if any(pixel < lo) || any(pixel >= hi) { return vec3<f32>(0.); }
    let rgb = clamp(textureLoad(source, pixel, 0).rgb, vec3<f32>(0.), vec3<f32>(65504.));
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let excess = max(luma - params.bloom.y, 0.);
    let soft = smoothstep(0., max(0.05, params.bloom.y * 0.5), excess);
    return rgb * (excess / max(luma, 0.00001)) * soft;
}

@fragment
fn extract(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let q = vec2<i32>(p.xy) * 2;
    return vec4<f32>(0.25 * (highlight(q) + highlight(q + vec2<i32>(1, 0)) +
        highlight(q + vec2<i32>(0, 1)) + highlight(q + vec2<i32>(1, 1))), 0.);
}

@fragment
fn reduce(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let size = textureDimensions(source);
    let dst_size = max(size / 2u, vec2<u32>(1u));
    let d = vec2<f32>(0.75) / vec2<f32>(size);
    let uv = p.xy / vec2<f32>(dst_size);
    return 0.25 * (textureSampleLevel(source, linear_sampler, uv + d, 0.) +
        textureSampleLevel(source, linear_sampler, uv - d, 0.) +
        textureSampleLevel(source, linear_sampler, uv + vec2<f32>(d.x, -d.y), 0.) +
        textureSampleLevel(source, linear_sampler, uv + vec2<f32>(-d.x, d.y), 0.));
}
"#;

pub(super) struct Bloom {
    pub layout: wgpu::BindGroupLayout,
    source_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    off: wgpu::BindGroup,
    target: Option<BloomTarget>,
    #[cfg(test)]
    pub(super) force_full_pyramid: bool,
}

struct BloomTarget {
    size: [u32; 2],
    display: wgpu::BindGroup,
    levels: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
}

fn texture_binding(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

const SAMPLER_BINDING: wgpu::BindGroupLayoutEntry = wgpu::BindGroupLayoutEntry {
    binding: 1,
    visibility: wgpu::ShaderStages::FRAGMENT,
    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
    count: None,
};

fn display_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bloom display pyramid"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn pyramid_texture(device: &wgpu::Device, size: [u32; 2], mip_level_count: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("linear highlights pyramid"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

// Largest active bloom_band diameter in thousandths of the film gate's
// height (see bloom_light in viewport.rs). The dirt scatter is independent
// of the number of regular bands. Zero means no bloom pass at all.
pub(super) fn widest_band(taps: u8, dirt: bool) -> u8 {
    match taps {
        0 => 0,
        _ if dirt => 180,
        1..=7 => 30,
        8..=15 => 48,
        16..=23 => 65,
        _ => 140,
    }
}

fn required_levels(gate_height: f32, band_per_mille: u8) -> usize {
    // Start at half resolution. Fractional LOD needs both neighbours.
    let diameter = gate_height * (f32::from(band_per_mille) / 1000.);
    (diameter.max(2.) * 0.5).log2().ceil() as usize + 1
}

impl Bloom {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom composite inputs"),
            entries: &[texture_binding(0), SAMPLER_BINDING],
        });
        let source_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom downsample inputs"),
            entries: &[
                texture_binding(0),
                SAMPLER_BINDING,
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        // Bloom reads the first seven vec4s of the display uniform.
                        min_binding_size: wgpu::BufferSize::new(7 * 16),
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let off = display_group(
            device,
            &layout,
            &sampler,
            &pyramid_texture(device, [1, 1], 1).create_view(&Default::default()),
        );
        Self {
            layout,
            source_layout,
            sampler,
            off,
            pipelines: None,
            target: None,
            #[cfg(test)]
            force_full_pyramid: false,
        }
    }

    /// The layouts, static black fallback and any already built programs
    /// are immutable. Each view/job starts with a new highlight pyramid.
    pub(super) fn without_targets(&self) -> Self {
        Self {
            layout: self.layout.clone(),
            source_layout: self.source_layout.clone(),
            sampler: self.sampler.clone(),
            pipelines: self.pipelines.clone(),
            off: self.off.clone(),
            target: None,
            #[cfg(test)]
            force_full_pyramid: false,
        }
    }

    fn pipelines(
        device: &wgpu::Device,
        source_layout: &wgpu::BindGroupLayout,
    ) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bloom pyramid"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let passes = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bloom pyramid"),
            bind_group_layouts: &[source_layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&passes),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        (pipeline("extract"), pipeline("reduce"))
    }

    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        source: &wgpu::TextureView,
        params: &wgpu::Buffer,
        gate_height: f32,
        band_per_mille: u8,
    ) -> &wgpu::BindGroup {
        if band_per_mille == 0 {
            self.target = None;
            return &self.off;
        }
        let (extract, reduce) = self
            .pipelines
            .get_or_insert_with(|| Self::pipelines(device, &self.source_layout));
        let half = size.map(|s| s.div_ceil(2));
        let count = half[0].max(half[1]).ilog2() + 1;
        if self
            .target
            .as_ref()
            .is_none_or(|target| target.size != size)
        {
            let texture = pyramid_texture(device, half, count);
            let display = display_group(
                device,
                &self.layout,
                &self.sampler,
                &texture.create_view(&Default::default()),
            );
            let mut prev = source.clone();
            let levels = (0..count)
                .map(|level| {
                    let view = texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    });
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("bloom mip source"),
                        layout: &self.source_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&prev),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&self.sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: params.as_entire_binding(),
                            },
                        ],
                    });
                    prev = view.clone();
                    (view, group)
                })
                .collect();
            self.target = Some(BloomTarget {
                size,
                display,
                levels,
            });
        }
        let target = self.target.as_ref().unwrap();
        let needed = required_levels(gate_height, band_per_mille);
        #[cfg(test)]
        let needed = if self.force_full_pyramid {
            target.levels.len()
        } else {
            needed
        };
        for (i, (view, group)) in target.levels.iter().take(needed).enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom extract / downsample"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(if i == 0 { extract } else { reduce });
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        &target.display
    }
}

#[test]
fn bloom_builds_only_the_levels_its_active_bands_sample() {
    for dirt in [false, true] {
        assert_eq!(widest_band(0, dirt), 0);
    }
    for (taps, levels) in [(4, 3), (8, 3), (16, 4), (24, 5)] {
        assert_eq!(required_levels(144., widest_band(taps, false)), levels);
        assert_eq!(required_levels(144., widest_band(taps, true)), 5);
        assert_eq!(required_levels(192., widest_band(taps, true)), 6);
    }
    assert_eq!(required_levels(192., widest_band(24, false)), 5);
    assert_eq!(required_levels(1., widest_band(24, true)), 1);
}
