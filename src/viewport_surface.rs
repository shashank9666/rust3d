//! Optional single-sample material surface buffer for screen-space reflections.
//! Replays the visible draw list, not the whole scene, only when SSR is enabled.
//! Center-sampled depth is checked against resolved beauty depth in the post shader.
use super::*;

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) struct Target {
    pub(super) info: wgpu::TextureView,
    pub(super) depth: wgpu::TextureView,
    pub(super) response: wgpu::TextureView,
    pub(super) fallback: wgpu::TextureView,
    pub(super) size: [u32; 2],
}

impl Target {
    pub(super) fn new(device: &wgpu::Device, size: [u32;2]) -> Self {
        let view = |label, format| device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width:size[0], height:size[1], depth_or_array_layers:1 },
            mip_level_count:1, sample_count:1, dimension:wgpu::TextureDimension::D2,
            format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats:&[],
        }).create_view(&Default::default());
        Self { info:view("SSR surface information",FORMAT), depth:view("SSR center depth", DEPTH),
            response:view("SSR RGB directional response",FORMAT),fallback:view("SSR exposed directional fallback",FORMAT),size }
    }
}

pub(super) struct Draw<'a> {
    pub mesh: &'a GpuMesh,
    pub material: Option<usize>,
    pub vertices: std::ops::Range<u32>,
    pub instances: std::ops::Range<u32>,
    pub translucent: bool,
}

pub(super) struct Pass {
    plain: wgpu::RenderPipeline,
    textured: wgpu::RenderPipeline,
    transparent: wgpu::RenderPipeline,
}

impl Pass {
    pub(super) fn new(device:&wgpu::Device, camera:&wgpu::BindGroupLayout,
        material:&wgpu::BindGroupLayout, source:&str) -> Self {
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label:Some("SSR material surface shader"), source:wgpu::ShaderSource::Wgsl(source.into())
        });
        let plain_layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label:Some("SSR plain surface"), bind_group_layouts:&[camera],push_constant_ranges:&[],
        });
        let textured_layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label:Some("SSR textured surface"), bind_group_layouts:&[camera,material],push_constant_ranges:&[],
        });
        let make=|textured:bool, transparent:bool| {
            let mut buffers=vec![
                wgpu::VertexBufferLayout {array_stride:std::mem::size_of::<Vertex>() as u64,
                    step_mode:wgpu::VertexStepMode::Vertex,attributes:&MESH_ATTRIBUTES},
                wgpu::VertexBufferLayout {array_stride:std::mem::size_of::<InstanceData>() as u64,
                    step_mode:wgpu::VertexStepMode::Instance,attributes:&INSTANCE_ATTRIBUTES},
            ];
            if textured { buffers.push(wgpu::VertexBufferLayout {
                array_stride:std::mem::size_of::<TexCoords>() as u64,
                step_mode:wgpu::VertexStepMode::Vertex,attributes:&UV_ATTRIBUTES
            }); }
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label:Some("SSR material surface"),
                layout:Some(if textured {&textured_layout} else {&plain_layout}),
                vertex:wgpu::VertexState {module:&shader,entry_point:Some(if textured {"vs_textured"} else {"vs"}),
                    compilation_options:Default::default(),buffers:&buffers},
                primitive:Default::default(),
                depth_stencil:Some(wgpu::DepthStencilState {format:DEPTH,depth_write_enabled:!transparent,
                    depth_compare:wgpu::CompareFunction::LessEqual,stencil:Default::default(),bias:Default::default()}),
                multisample:Default::default(),
                fragment:Some(wgpu::FragmentState {module:&shader,
                    entry_point:Some(if textured {"ssr_surface_textured"} else {"ssr_surface_plain"}),
                    compilation_options:Default::default(),targets:&[0,1,2].map(|_|Some(wgpu::ColorTargetState {
                        format:FORMAT,blend:None,write_mask:wgpu::ColorWrites::ALL
                    }))}),
                multiview:None,cache:None,
            })
        };
        Self {plain:make(false,false),textured:make(true,false),transparent:make(true,true)}
    }

    pub(super) fn encode(&self, encoder:&mut wgpu::CommandEncoder, target:&Target,
        gate:[f32;4], camera:&wgpu::BindGroup, instances:&wgpu::Buffer, draws:&[Draw<'_>]) {
        let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label:Some("SSR surface information"),
            color_attachments:&[&target.info,&target.response,&target.fallback].map(|view|Some(wgpu::RenderPassColorAttachment{
                view,resolve_target:None,ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store},
            })),
            depth_stencil_attachment:Some(wgpu::RenderPassDepthStencilAttachment {
                view:&target.depth,depth_ops:Some(wgpu::Operations {load:wgpu::LoadOp::Clear(1.),store:wgpu::StoreOp::Store}),
                stencil_ops:None,
            }),occlusion_query_set:None,timestamp_writes:None,
        });
        pass.set_viewport(gate[0],gate[1],gate[2],gate[3],0.,1.);
        pass.set_bind_group(0,camera,&[]);
        pass.set_vertex_buffer(1,instances.slice(..));
        for draw in draws {
            pass.set_vertex_buffer(0,draw.mesh.vertices.slice(..));
            if let (Some(mesh),Some(material))=(&draw.mesh.textured,draw.material) {
                pass.set_pipeline(if draw.translucent {&self.transparent} else {&self.textured});
                pass.set_vertex_buffer(2,mesh.uv.slice(..));
                pass.set_bind_group(1,&mesh.materials[material],&[]);
            } else { pass.set_pipeline(&self.plain); }
            pass.draw(draw.vertices.clone(),draw.instances.clone());
        }
    }
}
