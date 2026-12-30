//! Camera-only temporal anti-aliasing for static editor geometry, with a translucent rejection mask.
//! History lives before display effects and never crosses an authored scene edit.
use super::*;

const SHADER:&str=r#"
struct Params {
    current_inverse:mat4x4f,
    previous:mat4x4f,
    current_eye:vec4f,
    current_forward:vec4f,
    previous_eye:vec4f,
    previous_forward:vec4f,
    gate:vec4f,
    control:vec4f, // history valid, previous world pixel size per depth / ortho, orthographic, transparent mask enabled
};
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var current:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_depth_2d;
@group(0) @binding(3) var history:texture_2d<f32>;
@group(0) @binding(4) var history_depth:texture_2d<f32>;
@group(0) @binding(5) var transparent_mask:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(f32((i<<1u)&2u)*2.-1., f32(i&2u)*2.-1.,0.,1.);
}
struct Out {@location(0) color:vec4f,@location(1) linear_depth:f32};
fn inside(q:vec2i)->bool {
    let lo=vec2i(params.gate.xy);
    return all(q>=lo)&&all(q<lo+vec2i(params.gate.zw));
}
@fragment fn fs(@builtin(position) frag:vec4f)->Out {
    let q=vec2i(frag.xy);
    let color=textureLoad(current,q,0);
    let z=textureLoad(depth,q,0);
    if !inside(q)||z>=1. {return Out(color,0.);}
    // No reliable single depth exists through glass. Reject the visible
    // coverage and one neighboring pixel; depth zero also invalidates
    // subsequent frames that reveal previously translucent pixels.
    if params.control.w>0.5 {
        for(var y=-1;y<=1;y+=1){for(var x=-1;x<=1;x+=1){
            let p=q+vec2i(x,y);
            if inside(p)&&textureLoad(transparent_mask,p,0).r>0.5{return Out(color,0.);}
        }}
    }
    let uv=(frag.xy-params.gate.xy)/params.gate.zw;
    let world_h=params.current_inverse*vec4f(uv.x*2.-1.,1.-uv.y*2.,z,1.);
    if abs(world_h.w)<1e-8 {return Out(color,0.);}
    let world=world_h.xyz/world_h.w;
    let linear=dot(world-params.current_eye.xyz,params.current_forward.xyz);
    if linear<=0.||params.control.x<=0.5 {return Out(color,max(linear,0.));}
    let clip=params.previous*vec4f(world,1.);
    if clip.w<=1e-6 {return Out(color,linear);}
    let ndc=clip.xyz/clip.w;
    if ndc.z<0.||ndc.z>=1.||any(abs(ndc.xy)>=vec2f(1.)){return Out(color,linear);}
    let expected=dot(world-params.previous_eye.xyz,params.previous_forward.xyz);
    if expected<=0. {return Out(color,linear);}
    let hp=params.gate.xy+(vec2f(ndc.x,-ndc.y)*0.5+0.5)*params.gate.zw-0.5;
    let lo=vec2i(floor(hp));let f=fract(hp);
    // World-space depth agreement, not nonlinear hardware-depth tolerance.
    let footprint=params.control.y*select(expected,1.,params.control.z>0.5);
    let tolerance=max(0.008,expected*0.0015+footprint*0.85);
    var old=vec3f(0.);var weight=0.;
    for(var y=0;y<2;y+=1){for(var x=0;x<2;x+=1){
        let p=lo+vec2i(x,y);
        if !inside(p){continue;}
        let pd=textureLoad(history_depth,p,0).r;
        if pd<=0.||abs(pd-expected)>tolerance{continue;}
        let w=select(1.-f.x,f.x,x==1)*select(1.-f.y,f.y,y==1);
        old+=textureLoad(history,p,0).rgb*w;weight+=w;
    }}
    if weight<0.15{return Out(color,linear);}
    old/=weight;
    // Exclude radiance outside the current 3x3 neighborhood. This rejects
    // newly exposed colors and constrains view-dependent shading changes.
    var low=color.rgb;var high=color.rgb;
    for(var y=-1;y<=1;y+=1){for(var x=-1;x<=1;x+=1){
        let p=q+vec2i(x,y);
        if !inside(p){continue;}
        let c=textureLoad(current,p,0).rgb;
        low=min(low,c);high=max(high,c);
    }}
    old=clamp(old,low,high);
    let shift=length(hp-vec2f(q));
    let blend=0.80*clamp(weight,0.,1.)*(1.-smoothstep(3.,20.,shift));
    return Out(vec4f(mix(color.rgb,old,blend),color.a),linear);
}
"#;

#[derive(Clone,Copy)]
pub(super) struct Camera {
    pub(super) vp:Mat4,
    pub(super) eye:Vec3,
    pub(super) forward:Vec3,
    pub(super) vertical_half:f32,
    pub(super) ortho:bool,
}

struct Frame {
    color:wgpu::Texture,
    color_view:wgpu::TextureView,
    depth_view:wgpu::TextureView,
}
impl Frame {
    fn new(device:&wgpu::Device,size:[u32;2])->Self {
        let tex=|label,format,copy|device.create_texture(&wgpu::TextureDescriptor{
            label:Some(label),size:wgpu::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},
            mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format,
            usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING|copy,view_formats:&[],
        });
        let color=tex("camera TAA HDR history",HDR_FORMAT,wgpu::TextureUsages::COPY_SRC);
        let depth=tex("camera TAA linear depth",wgpu::TextureFormat::R32Float,wgpu::TextureUsages::empty());
        Self{color_view:color.create_view(&Default::default()),depth_view:depth.create_view(&Default::default()),color}
    }
}
pub(super) struct History {
    size:[u32;2],
    frames:[Frame;2],
    index:usize,
    previous:Option<Camera>,
    pipeline:wgpu::RenderPipeline,
    layout:wgpu::BindGroupLayout,
    uniform:wgpu::Buffer,
    mask:wgpu::TextureView,
    mask_pipeline:wgpu::RenderPipeline,
    pub(super) phase:usize,
    pub(super) reused:bool,
}
impl History {
    pub(super) fn new(device:&wgpu::Device,size:[u32;2],camera_layout:&wgpu::BindGroupLayout)->Self{
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{
            label:Some("camera TAA shader"),source:wgpu::ShaderSource::Wgsl(SHADER.into())
        });
        let tex=|binding,ty|wgpu::BindGroupLayoutEntry{binding,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
            ty:wgpu::BindingType::Texture{sample_type:ty,view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}};
        let float=wgpu::TextureSampleType::Float{filterable:false};
        let layout=device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor{label:Some("camera TAA inputs"),
            entries:&[wgpu::BindGroupLayoutEntry{binding:0,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                ty:wgpu::BindingType::Buffer{ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,
                    min_binding_size:wgpu::BufferSize::new(14*16)}},
                tex(1,float),tex(2,wgpu::TextureSampleType::Depth),tex(3,float),tex(4,float),tex(5,float)]});
        let pipeline_layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{
            label:Some("camera TAA"),bind_group_layouts:&[&layout],push_constant_ranges:&[]});
        let pipeline=device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
            label:Some("camera TAA resolve"),layout:Some(&pipeline_layout),
            vertex:wgpu::VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),buffers:&[]},
            fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some("fs"),compilation_options:Default::default(),
                targets:&[HDR_FORMAT,wgpu::TextureFormat::R32Float].map(|format|Some(wgpu::ColorTargetState{
                    format,blend:None,write_mask:wgpu::ColorWrites::ALL}))}),
            primitive:Default::default(),depth_stencil:None,multisample:Default::default(),multiview:None,cache:None});
        let uniform=device.create_buffer(&wgpu::BufferDescriptor{label:Some("camera TAA matrices"),
            size:14*16,usage:wgpu::BufferUsages::UNIFORM|wgpu::BufferUsages::COPY_DST,mapped_at_creation:false});
        let mask=device.create_texture(&wgpu::TextureDescriptor{
            label:Some("camera TAA translucent rejection mask"),size:wgpu::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},
            mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format:wgpu::TextureFormat::R8Unorm,
            usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING,view_formats:&[],
        }).create_view(&Default::default());
        let mask_shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{
            label:Some("camera TAA conservative blended coverage"),source:wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport.wgsl").into())
        });
        let mask_layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{
            label:Some("camera TAA translucent mask"),bind_group_layouts:&[camera_layout],push_constant_ranges:&[]
        });
        let mask_pipeline=device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
            label:Some("camera TAA translucent coverage"),layout:Some(&mask_layout),
            vertex:wgpu::VertexState{module:&mask_shader,entry_point:Some("selection_vs"),compilation_options:Default::default(),
                buffers:&[
                    wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<Vertex>() as u64,step_mode:wgpu::VertexStepMode::Vertex,attributes:&MESH_ATTRIBUTES},
                    wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<InstanceData>() as u64,step_mode:wgpu::VertexStepMode::Instance,attributes:&INSTANCE_ATTRIBUTES},
                ]},
            fragment:Some(wgpu::FragmentState{module:&mask_shader,entry_point:Some("selection_solid"),compilation_options:Default::default(),
                targets:&[Some(wgpu::TextureFormat::R8Unorm.into())]}),
            primitive:Default::default(),depth_stencil:Some(wgpu::DepthStencilState{format:DEPTH,depth_write_enabled:false,
                depth_compare:wgpu::CompareFunction::LessEqual,stencil:Default::default(),bias:Default::default()}),
            multisample:Default::default(),multiview:None,cache:None});
        Self{size,frames:[Frame::new(device,size),Frame::new(device,size)],index:0,previous:None,pipeline,layout,uniform,mask,mask_pipeline,phase:0,reused:false}
    }
    pub(super) fn matches(&self,size:[u32;2])->bool{self.size==size}
    pub(super) fn encode(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,encoder:&mut wgpu::CommandEncoder,
                        target:&Target,current:Camera,gate:[f32;4],valid:bool,
                        camera_group:&wgpu::BindGroup,instance_buffer:&wgpu::Buffer,instances:&[Instance<'_>]){
        let translucent=instances.iter().any(|item|item.mesh.textured.as_ref().is_some_and(|m|m.blend_centers.iter().any(Option::is_some)));
        if translucent {
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{
                label:Some("reject blended surfaces from camera history"),
                color_attachments:&[Some(wgpu::RenderPassColorAttachment{view:&self.mask,resolve_target:None,
                    ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store}})],
                depth_stencil_attachment:Some(wgpu::RenderPassDepthStencilAttachment{view:&target.depth_view,
                    depth_ops:Some(wgpu::Operations{load:wgpu::LoadOp::Load,store:wgpu::StoreOp::Store}),stencil_ops:None}),
                timestamp_writes:None,occlusion_query_set:None});
            pass.set_viewport(gate[0],gate[1],gate[2],gate[3],0.,1.);
            pass.set_pipeline(&self.mask_pipeline);pass.set_bind_group(0,camera_group,&[]);
            pass.set_vertex_buffer(1,instance_buffer.slice(..));
            for (index,item) in instances.iter().enumerate(){
                if let Some(mesh)=&item.mesh.textured {
                    pass.set_vertex_buffer(0,item.mesh.vertices.slice(..));
                    let id=index as u32+1;
                    for (prim,blend) in mesh.primitives.iter().zip(&mesh.blend_centers) {
                        if blend.is_some(){pass.draw(prim.first..prim.first+prim.count,id..id+1);}
                    }
                }
            }
        }
        let prev=self.previous.unwrap_or(current);
        let valid=valid&&self.previous.is_some();
        let inv=current.vp.inverse().to_cols_array_2d();
        let vp=prev.vp.to_cols_array_2d();
        let values=[inv[0],inv[1],inv[2],inv[3],vp[0],vp[1],vp[2],vp[3],
            current.eye.extend(0.).to_array(),current.forward.extend(0.).to_array(),
            prev.eye.extend(0.).to_array(),prev.forward.extend(0.).to_array(),gate,
            [f32::from(valid),2.*prev.vertical_half/gate[3],f32::from(prev.ortho),f32::from(translucent)]];
        queue.write_buffer(&self.uniform,0,bytemuck::cast_slice(&values));
        let src=&self.frames[self.index];
        let next=1-self.index;
        let dst=&self.frames[next];
        let group=device.create_bind_group(&wgpu::BindGroupDescriptor{
            label:Some("camera TAA frame"),layout:&self.layout,entries:&[
                wgpu::BindGroupEntry{binding:0,resource:self.uniform.as_entire_binding()},
                wgpu::BindGroupEntry{binding:1,resource:wgpu::BindingResource::TextureView(&target.hdr_view)},
                wgpu::BindGroupEntry{binding:2,resource:wgpu::BindingResource::TextureView(&target.depth_view)},
                wgpu::BindGroupEntry{binding:3,resource:wgpu::BindingResource::TextureView(&src.color_view)},
                wgpu::BindGroupEntry{binding:4,resource:wgpu::BindingResource::TextureView(&src.depth_view)},
                wgpu::BindGroupEntry{binding:5,resource:wgpu::BindingResource::TextureView(&self.mask)}]});
        {
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{
                label:Some("reproject camera history"),color_attachments:&[&dst.color_view,&dst.depth_view].map(|view|
                    Some(wgpu::RenderPassColorAttachment{view,resolve_target:None,
                        ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store}})),
                depth_stencil_attachment:None,occlusion_query_set:None,timestamp_writes:None});
            pass.set_pipeline(&self.pipeline);pass.set_bind_group(0,&group,&[]);pass.draw(0..3,0..1);
        }
        encoder.copy_texture_to_texture(dst.color.as_image_copy(),target._hdr.as_image_copy(),
            wgpu::Extent3d{width:self.size[0],height:self.size[1],depth_or_array_layers:1});
        self.index=next;self.previous=Some(current);self.reused=valid;
        self.phase=if valid{(self.phase+1)%8}else{1};
    }
}
