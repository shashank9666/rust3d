//! Native multisampled HDR scene and resolved depth for the single-sample post stack.
use super::*;

const COUNT: u32 = 4;

pub(super) fn supported(adapter: &wgpu::Adapter) -> bool {
    let hdr = adapter.get_texture_format_features(HDR_FORMAT);
    let depth = adapter.get_texture_format_features(DEPTH);
    hdr.flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4 |
        wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE)
        && depth.flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
        && depth.allowed_usages.contains(wgpu::TextureUsages::TEXTURE_BINDING)
}

pub(super) struct Target {
    pub(super) color: wgpu::TextureView,
    pub(super) depth: wgpu::TextureView,
    pub(super) size: [u32; 2],
    input: wgpu::BindGroup,
}

impl Target {
    pub(super) fn new(device: &wgpu::Device, size: [u32; 2], layout: &wgpu::BindGroupLayout) -> Self {
        let view = |label, format, usage| device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label), format, usage, sample_count: COUNT,
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1, dimension: wgpu::TextureDimension::D2, view_formats: &[],
        }).create_view(&Default::default());
        let color = view("4x viewport HDR", HDR_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let depth = view("4x viewport depth", DEPTH,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("MSAA depth source"), layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&depth) }],
        });
        Self { color, depth, size, input }
    }
}

pub(super) struct Scene {
    pub(super) pipelines: [wgpu::RenderPipeline; 8],
    pub(super) depth_layout: wgpu::BindGroupLayout,
    depth_resolve: wgpu::RenderPipeline,
}

impl Scene {
    pub(super) fn new(device: &wgpu::Device, camera: &wgpu::BindGroupLayout, material: &wgpu::BindGroupLayout, scene_shader: &str) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("4x MSAA scene shader"), source: wgpu::ShaderSource::Wgsl(scene_shader.into()),
        });
        let layout = |name: &str, bind_group_layouts: &[&wgpu::BindGroupLayout]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(name), bind_group_layouts, push_constant_ranges: &[],
        });
        let plain = layout("MSAA viewport", &[camera]);
        let textured = layout("MSAA viewport textured", &[camera, material]);
        let pipelines = [
            ("mesh", true, false, false),
            ("mesh_unlit", true, false, false),
            ("msaa_textured", true, false, true),
            ("msaa_textured_unlit", true, false, true),
            ("mesh_textured", false, false, true),
            ("mesh_textured_unlit", false, false, true),
            ("sky_fs", false, true, false),
            ("grid_fs", false, false, false),
        ].map(|(frag, writes, sky, tex)| scene_pipeline(
            device, &shader, &plain, &textured, "4x MSAA viewport", wgpu::PrimitiveTopology::TriangleList,
            frag, writes, sky, tex, COUNT,
        ));
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("multisampled depth input"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, count: None,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2, multisampled: true },
            }],
        });
        let ds = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("foreground depth resolve"), source: wgpu::ShaderSource::Wgsl(r#"
@group(0) @binding(0) var samples: texture_depth_multisampled_2d;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let vertices = array(vec2f(-1., -1.), vec2f(3., -1.), vec2f(-1., 3.));
    return vec4f(vertices[i], 0., 1.);
}
@fragment fn fs(@builtin(position) pos: vec4f) -> @builtin(frag_depth) f32 {
    let p = vec2i(pos.xy);
    return min(min(textureLoad(samples,p,0),textureLoad(samples,p,1)),
               min(textureLoad(samples,p,2),textureLoad(samples,p,3)));
}
"#.into()),
        });
        let dl = layout("MSAA depth resolve layout", &[&depth_layout]);
        let depth_resolve = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("resolve MSAA depth for post effects"), layout: Some(&dl),
            vertex: wgpu::VertexState { module: &ds, entry_point: Some("vs"), buffers: &[],
                compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module: &ds, entry_point: Some("fs"),
                targets: &[], compilation_options: Default::default() }),
            primitive: Default::default(), multisample: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Always, stencil: Default::default(), bias: Default::default() }),
            multiview: None, cache: None,
        });
        Self { pipelines, depth_layout, depth_resolve }
    }

    pub(super) fn resolve_depth(&self, encoder: &mut wgpu::CommandEncoder, src: &Target, dst: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("resolve MSAA depth"), color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: dst, depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.), store: wgpu::StoreOp::Store,
                }), stencil_ops: None,
            }), occlusion_query_set: None, timestamp_writes: None,
        });
        pass.set_pipeline(&self.depth_resolve);
        pass.set_bind_group(0, &src.input, &[]);
        pass.draw(0..3, 0..1);
    }
}
pub(super) fn scene_pipeline(
    device: &wgpu::Device, shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout, textured_layout: &wgpu::PipelineLayout,
    label: &str, topology: wgpu::PrimitiveTopology, fragment: &str,
    writes_depth: bool, sky: bool, textured: bool, samples: u32,
) -> wgpu::RenderPipeline {
    scene_pipeline_targets(device,shader,layout,textured_layout,label,topology,fragment,writes_depth,sky,textured,samples,false,None)
}

pub(super) fn scene_pipeline_targets(
    device:&wgpu::Device,shader:&wgpu::ShaderModule,layout:&wgpu::PipelineLayout,textured_layout:&wgpu::PipelineLayout,
    label:&str,topology:wgpu::PrimitiveTopology,fragment:&str,writes_depth:bool,sky:bool,textured:bool,samples:u32,signature:bool,
    cull_mode: Option<wgpu::Face>,
)->wgpu::RenderPipeline {
    let mut buffers = vec![
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &MESH_ATTRIBUTES,
        },
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceData>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE_ATTRIBUTES,
        },
    ];
    if textured {
        buffers.push(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TexCoords>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &UV_ATTRIBUTES,
        });
    }
    let grid = fragment == "grid_fs";
    if sky || grid {
        buffers.clear();
    }
    let blend = if matches!(fragment, "glass_frost" | "taa_glass_frost" | "msaa_glass_frost") {
        Some(wgpu::BlendState {
            color: wgpu::BlendState::ALPHA_BLENDING.color,
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        })
    } else if matches!(fragment, "glass_filter" | "taa_glass_filter" | "msaa_glass_filter") {
        Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        })
    } else {
        (grid || textured && !writes_depth).then_some(wgpu::BlendState::ALPHA_BLENDING)
    };
    let mut targets=vec![Some(wgpu::ColorTargetState{
        format:HDR_FORMAT,blend,
        write_mask:wgpu::ColorWrites::ALL,
    })];
    if signature {
        targets.push(Some(wgpu::ColorTargetState{format:wgpu::TextureFormat::Rgba8Unorm,blend:None,
            write_mask:if writes_depth{wgpu::ColorWrites::ALL}else{wgpu::ColorWrites::empty()}}));
    }
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(if textured { textured_layout } else { layout }),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(if sky || grid {
                "sky_vs"
            } else if matches!(fragment, "glass_frost" | "msaa_glass_frost" | "taa_glass_frost") {
                "vs_glass_background"
            } else if textured {
                "vs_textured"
            } else {
                "vs"
            }),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology,
            cull_mode,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: writes_depth,
            depth_compare: if grid {
                wgpu::CompareFunction::Less
            } else {
                wgpu::CompareFunction::LessEqual
            },
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview: None,
        cache: None,
    })
}

#[test]
#[ignore = "requires native 4x multisampling"]
fn hardware_msaa_adds_coverage_with_resolved_depth() -> anyhow::Result<()> {
    let state = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    anyhow::ensure!(supported(&state.adapter), "adapter does not support 4x viewport MSAA");
    eprintln!("MSAA on {:?}", state.adapter.get_info());
    let mut v = Viewport::new_capture(&state);
    v.show_grid = false;
    v.unlit = true;
    let gpu = v.upload(&Mesh {
        vertices: [[-0.81,-0.7,0.], [0.9,-0.45,0.], [-0.14,0.82,0.]].map(|position| Vertex {
            position, normal: [0., 0., 1.], color: [0.85, 0.85, 0.85],
        }).to_vec(), ..Default::default()
    });
    let obj = Instance { mesh: &gpu, transform: Mat4::IDENTITY, selected: false };
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 2.7, yaw: 0., pitch: 0., roll: 0., };
    let size = [128, 96];
    let draw = |v: &mut Viewport, camera: &OrbitCamera| -> anyhow::Result<Vec<u8>> {
        v.render(size, camera, std::slice::from_ref(&obj));
        let mut frame=vec![];
        v.read_rgba(size, &mut None, &mut frame)?;
        Ok(frame)
    };
    let single = draw(&mut v, &camera)?;
    v.msaa4 = true;
    let multi = draw(&mut v, &camera)?;
    assert!(v.multisampled_target.is_some());
    let background = single[0];
    let interior = single[(48*128+64)*4];
    let mixtures = multi.chunks_exact(4).filter(|p| p[0]>background+3 && p[0]<interior-3).count();
    assert!(mixtures > 45, "only {mixtures} partial-coverage pixels");
    let moving = draw(&mut v, &OrbitCamera { yaw: 0.12, ..camera })?;
    assert_ne!(multi,moving);
    v.display_grade.outline = 1.;
    let outline = draw(&mut v, &camera)?;
    assert_ne!(outline,multi,"depth did not reach the outline pass");
    v.display_grade.outline = 0.;
    v.focus_blur = Some(FocusBlur { focal_distance: 1.0, normalized_radius: 0.08 });
    let blurred = draw(&mut v, &camera)?;
    assert_ne!(blurred,multi,"depth of field did not run with MSAA");
    v.focus_blur = None;
    v.msaa4 = false;
    assert_eq!(draw(&mut v, &camera)?, single, "the 1x path changed after toggling MSAA");
    Ok(())
}
