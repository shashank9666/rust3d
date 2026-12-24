//! Visible-silhouette outline for editor selection, after the display grade.
use super::*;

const MASK: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub(super) struct Selection {
    solid: wgpu::RenderPipeline,
    textured: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    target: Option<Mask>,
}

struct Mask {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    size: [u32; 2],
}

impl Selection {
    pub(super) fn new(device: &wgpu::Device, camera: &wgpu::BindGroupLayout, material: &wgpu::BindGroupLayout) -> Self {
        let scene = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("selection mask"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport.wgsl").into()),
        });
        let make_mask = |textured| {
            let mut groups = vec![camera];
            let mut buffers = vec![
                wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex, attributes: &MESH_ATTRIBUTES },
                wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<InstanceData>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance, attributes: &INSTANCE_ATTRIBUTES },
            ];
            if textured {
                groups.push(material);
                buffers.push(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<TexCoords>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex, attributes: &UV_ATTRIBUTES });
            }
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("selection mask"), bind_group_layouts: &groups, push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("selection mask"), layout: Some(&layout),
                vertex: wgpu::VertexState { module: &scene, entry_point: Some(if textured { "selection_vs_textured" } else { "selection_vs" }),
                    buffers: &buffers, compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState { module: &scene,
                    entry_point: Some(if textured { "selection_textured" } else { "selection_solid" }),
                    targets: &[Some(MASK.into())], compilation_options: Default::default() }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual, stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: -2, slope_scale: -0.25, clamp: 0. }, }),
                multisample: Default::default(), multiview: None, cache: None,
            })
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("selection display"), entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            }],
        });
        let blend_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("selection display"), bind_group_layouts: &[&layout], push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("selection display"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/selection.wgsl").into()),
        });
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("selection display"), layout: Some(&blend_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default() }),
            primitive: Default::default(), depth_stencil: None,
            multisample: Default::default(), multiview: None, cache: None,
        });
        Self { solid: make_mask(false), textured: make_mask(true), composite, layout, target: None }
    }

    pub(super) fn draw(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder,
        target: &Target, gate: [f32; 4], camera: &wgpu::BindGroup, transforms: &wgpu::Buffer, instances: &[Instance<'_>]) {
        if self.target.as_ref().is_none_or(|mask| mask.size != target.size) {
            let [width, height] = target.size;
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("selection mask"), size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                format: MASK, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("selection display"), layout: &self.layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
            });
            self.target = Some(Mask { _texture: texture, view, group, size: target.size });
        }
        let mask = self.target.as_ref().unwrap();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("visible selection mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &mask.view,
                    resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view, depth_ops: None, stencil_ops: None,
                }),
                timestamp_writes: None, occlusion_query_set: None,
            });
            pass.set_viewport(gate[0], gate[1], gate[2], gate[3], 0., 1.);
            pass.set_vertex_buffer(1, transforms.slice(..));
            for (i, item) in instances.iter().enumerate().filter(|(_, item)| item.selected) {
                let index = i as u32 + 1;
                pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
                if let Some(mesh) = &item.mesh.textured {
                    pass.set_pipeline(&self.textured);
                    pass.set_bind_group(0, camera, &[]);
                    pass.set_vertex_buffer(2, mesh.uv.slice(..));
                    for prim in &mesh.primitives {
                        if let Some(material) = mesh.materials.get(prim.material) {
                            pass.set_bind_group(1, material, &[]);
                            pass.draw(prim.first..prim.first + prim.count, index..index + 1);
                        }
                    }
                } else {
                    pass.set_pipeline(&self.solid);
                    pass.set_bind_group(0, camera, &[]);
                    pass.draw(0..item.mesh.count, index..index + 1);
                }
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("selection outline, after grade"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target.color_view,
                resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None,
        });
        pass.set_scissor_rect(gate[0] as u32, gate[1] as u32, gate[2] as u32, gate[3] as u32);
        pass.set_pipeline(&self.composite);
        pass.set_bind_group(0, &mask.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[test]
#[ignore = "requires a native graphics adapter"]
fn selection_outline_respects_depth_and_does_not_leak_to_movie() -> anyhow::Result<()> {
    let state = crate::editor::tests::offscreen_gpu()?;
    let mut view = Viewport::new_capture(&state);
    view.show_grid = false;
    view.set_view_mode(ViewMode::Unlit);
    let mesh = crate::mesh::Mesh {
        vertices: [[-0.6,-0.6,0.],[0.6,-0.6,0.],[0.6,0.6,0.],
            [-0.6,-0.6,0.],[0.6,0.6,0.],[-0.6,0.6,0.]]
            .into_iter().map(|position| Vertex { position, normal: [0.,0.,1.], color: [0.24;3] }).collect(),
        ..Default::default()
    };
    let gpu = view.upload(&mesh);
    let camera = OrbitCamera { target: Vec3::ZERO, yaw: 0., pitch: 0., distance: 4., roll: 0., };
    let item = |selected| Instance { mesh: &gpu, transform: Mat4::IDENTITY, selected };
    let blocker = Instance { mesh: &gpu, transform: Mat4::from_scale_rotation_translation(
        Vec3::splat(1.7), glam::Quat::IDENTITY, Vec3::Z * 0.25), selected: false };
    let pixels = |view: &Viewport| -> anyhow::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        view.read_rgba([120, 100], &mut None, &mut bytes)?;
        Ok(bytes)
    };
    let orange = |rgba: &[u8]| rgba.chunks_exact(4).filter(|p| p[0] > 210 && p[1] > 64 && p[1] < 182 && p[2] < 105).count();
    for msaa in [false, true] {
        if msaa && !view.hardware_msaa_supported() { continue; }
        view.msaa4 = msaa;
        view.render([120,100], &camera, &[item(true)]);
        let edge = pixels(&view)?;
        assert!(orange(&edge) > 75, "no selection silhouette (MSAA={msaa})");
        let p = (50 * 120 + 60) * 4;
        assert!(edge[p] < 210, "object interior must not be painted orange");
        view.render([120,100], &camera, &[item(true), blocker]);
        assert_eq!(orange(&pixels(&view)?), 0, "hidden meshes must not show through the blocker");
        view.render([120,100], &camera, &[item(false)]);
        assert_eq!(orange(&pixels(&view)?), 0, "outline must clear on deselection");
        view.render_movie_sample([120,100], &camera, &[item(true)], None);
        assert_eq!(orange(&pixels(&view)?), 0, "selection must not appear in movie frames");
    }
    Ok(())
}
