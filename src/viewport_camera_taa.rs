//! Camera, rigid-object and deformed-mesh temporal AA with depth, identity and translucent rejection.
//! Ambiguous topology/identity edits invalidate history.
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
    flags:vec4f, // current signature, previous signature, moving-caster rejection
};
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var current:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_depth_2d;
@group(0) @binding(3) var history:texture_2d<f32>;
@group(0) @binding(4) var history_depth:texture_2d<f32>;
@group(0) @binding(5) var transparent_mask:texture_2d<f32>;
@group(0) @binding(6) var current_id:texture_2d<u32>;
@group(0) @binding(7) var history_id:texture_2d<u32>;
struct Row { previous_from_current:mat4x4f, identity:vec4u };
@group(0) @binding(8) var<storage,read> rows:array<Row>;
@group(0) @binding(9) var previous_deformed:texture_2d<f32>;
@group(0) @binding(10) var current_visibility:texture_2d<f32>;
@group(0) @binding(11) var history_visibility:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(f32((i<<1u)&2u)*2.-1., f32(i&2u)*2.-1.,0.,1.);
}
struct Out {@location(0) color:vec4f,@location(1) linear_depth:f32,@location(2) identity:u32};
struct ShadowOut {@location(0) color:vec4f,@location(1) linear_depth:f32,@location(2) identity:u32,@location(3) visibility:vec4f};
fn inside(q:vec2i)->bool {
    let lo=vec2i(params.gate.xy);
    return all(q>=lo)&&all(q<lo+vec2i(params.gate.zw));
}
fn resolve(frag:vec4f)->ShadowOut {
    let q=vec2i(frag.xy);
    let color=textureLoad(current,q,0);
    var visibility=vec4f(1.);
    if params.flags.x>0.5{visibility=textureLoad(current_visibility,q,0);}
    let z=textureLoad(depth,q,0);
    if !inside(q)||z>=1. {return ShadowOut(color,0.,0u,visibility);}
    // No reliable single depth exists through glass. Reject the visible
    // coverage and one neighboring pixel; depth zero also invalidates
    // subsequent frames that reveal previously translucent pixels.
    if params.control.w>0.5 {
        for(var y=-1;y<=1;y+=1){for(var x=-1;x<=1;x+=1){
            let p=q+vec2i(x,y);
            if inside(p)&&textureLoad(transparent_mask,p,0).r>0.5{return ShadowOut(color,0.,0u,visibility);}
        }}
    }
    let uv=(frag.xy-params.gate.xy)/params.gate.zw;
    let world_h=params.current_inverse*vec4f(uv.x*2.-1.,1.-uv.y*2.,z,1.);
    if abs(world_h.w)<1e-8 {return ShadowOut(color,0.,0u,visibility);}
    let world=world_h.xyz/world_h.w;
    let linear=dot(world-params.current_eye.xyz,params.current_forward.xyz);
    let row=textureLoad(current_id,q,0).r;
    if row==0u||row>=arrayLength(&rows){return ShadowOut(color,0.,0u,visibility);}
    let identity=rows[row].identity.x;
    if identity==0u{return ShadowOut(color,0.,0u,visibility);}
    if linear<=0.||params.control.x<=0.5 {return ShadowOut(color,max(linear,0.),identity,visibility);}
    var previous_world=(rows[row].previous_from_current*vec4f(world,1.)).xyz;
    // A changed deformation needs an actual previous vertex sample.
    if rows[row].identity.y==2u{return ShadowOut(color,linear,identity,visibility);}
    if rows[row].identity.y==1u{
        let deformed=textureLoad(previous_deformed,q,0);
        if u32(deformed.w)!=row{return ShadowOut(color,linear,identity,visibility);}
        previous_world=(rows[row].previous_from_current*vec4f(deformed.xyz,1.)).xyz;
    }
    let clip=params.previous*vec4f(previous_world,1.);
    if clip.w<=1e-6 {return ShadowOut(color,linear,identity,visibility);}
    let ndc=clip.xyz/clip.w;
    if ndc.z<0.||ndc.z>=1.||any(abs(ndc.xy)>=vec2f(1.)){return ShadowOut(color,linear,identity,visibility);}
    let expected=dot(previous_world-params.previous_eye.xyz,params.previous_forward.xyz);
    if expected<=0. {return ShadowOut(color,linear,identity,visibility);}
    let hp=params.gate.xy+(vec2f(ndc.x,-ndc.y)*0.5+0.5)*params.gate.zw-0.5;
    let lo=vec2i(floor(hp));let f=fract(hp);
    // World-space depth agreement, not nonlinear hardware-depth tolerance.
    let footprint=params.control.y*select(expected,1.,params.control.z>0.5);
    let tolerance=max(0.008,expected*0.0015+footprint*0.85);
    var old=vec3f(0.);var old_visibility=vec4f(0.);var weight=0.;
    for(var y=0;y<2;y+=1){for(var x=0;x<2;x+=1){
        let p=lo+vec2i(x,y);
        if !inside(p){continue;}
        let pd=textureLoad(history_depth,p,0).r;
        if pd<=0.||abs(pd-expected)>tolerance||textureLoad(history_id,p,0).r!=identity{continue;}
        let w=select(1.-f.x,f.x,x==1)*select(1.-f.y,f.y,y==1);
        old+=textureLoad(history,p,0).rgb*w;
        if params.flags.y>0.5{old_visibility+=textureLoad(history_visibility,p,0)*w;}
        weight+=w;
    }}
    if weight<0.15{return ShadowOut(color,linear,identity,visibility);}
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
    var blend=0.80*clamp(weight,0.,1.)*(1.-smoothstep(3.,20.,shift));
    // Compare the accumulated visibility, not just last frame's raw shadow:
    // a slow moving penumbra otherwise builds a long-lived lighting trail.
    if params.flags.y>0.5 {
        old_visibility/=weight;
        let d=abs(old_visibility-visibility);
        let change=max(max(d.x,d.y),max(d.z,d.w));
        if params.flags.z>0.5{blend*=1.-smoothstep(0.035,0.17,change);}
        visibility=mix(visibility,old_visibility,blend);
    }
    return ShadowOut(vec4f(mix(color.rgb,old,blend),color.a),linear,identity,visibility);
}
@fragment fn fs(@builtin(position) frag:vec4f)->Out {
    let r=resolve(frag); return Out(r.color,r.linear_depth,r.identity);
}
@fragment fn fs_shadow(@builtin(position) frag:vec4f)->ShadowOut {return resolve(frag);}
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
    id_view:wgpu::TextureView,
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
        let ids=tex("TAA canonical identity history",wgpu::TextureFormat::R32Uint,wgpu::TextureUsages::empty());
        Self{color_view:color.create_view(&Default::default()),depth_view:depth.create_view(&Default::default()),id_view:ids.create_view(&Default::default()),color}
    }
}
/// Repeated mesh transforms are ambiguous without persistent actor IDs.
fn compatible_instances(previous:&[(u64,Mat4,bool)],previous_keys:&[Option<u64>],current:&[Instance<'_>])->bool {
    if previous.len()!=current.len()||previous_keys.len()!=current.len(){return false;}
    if previous.iter().copied().eq(current.iter().map(instance_key)){return true;}
    let mut counts=std::collections::HashMap::new();
    for item in current {*counts.entry(item.mesh.deformation_key.unwrap_or(item.mesh.id)).or_insert(0usize)+=1;}
    previous.iter().zip(previous_keys).zip(current).all(|((&(id,old,selected),&old_key),item)| {
        if selected!=item.selected||old_key!=item.mesh.deformation_key{return false;}
        if id!=item.mesh.id&&old_key.is_none(){return false;}
        let key=item.mesh.deformation_key.unwrap_or(item.mesh.id);
        old==item.transform || (counts[&key]==1 && old.is_finite() && item.transform.is_finite()
            && item.transform.determinant().abs()>1e-8 && old.determinant().abs()>1e-8
            && (old*item.transform.inverse()).is_finite())
    })
}

#[repr(C)]
#[derive(Clone,Copy,bytemuck::Pod,bytemuck::Zeroable)]
struct Row { previous_from_current:[[f32;4];4],identity:[u32;4] }

fn row_buffer(device:&wgpu::Device,count:usize)->wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor{label:Some("TAA rigid reprojection rows"),
        size:(count*std::mem::size_of::<Row>()) as u64,
        usage:wgpu::BufferUsages::STORAGE|wgpu::BufferUsages::COPY_DST,mapped_at_creation:false})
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
    current_id:wgpu::TextureView,
    identity_plain:wgpu::RenderPipeline,
    identity_textured:wgpu::RenderPipeline,
    rows:wgpu::Buffer,
    row_capacity:usize,
    previous_keys:Vec<Option<u64>>,
    deformation:Option<Deformation>,
    deformation_supported:bool,
    empty_deformation:wgpu::TextureView,
    pub(super) shadow_track:Option<ShadowTrack>,
    pub(super) phase:usize,
    pub(super) reflection_frames:u8,
    pub(super) reused:bool,
    #[cfg(test)] pub(super) deformed_rows:usize,
}
impl History {
    pub(super) fn new(device:&wgpu::Device,size:[u32;2],camera_layout:&wgpu::BindGroupLayout,material_layout:&wgpu::BindGroupLayout,deformation_supported:bool)->Self{
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{
            label:Some("camera TAA shader"),source:wgpu::ShaderSource::Wgsl(SHADER.into())
        });
        let tex=|binding,ty|wgpu::BindGroupLayoutEntry{binding,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
            ty:wgpu::BindingType::Texture{sample_type:ty,view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}};
        let float=wgpu::TextureSampleType::Float{filterable:false};
        let layout=device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor{label:Some("camera TAA inputs"),
            entries:&[wgpu::BindGroupLayoutEntry{binding:0,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                ty:wgpu::BindingType::Buffer{ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,
                    min_binding_size:wgpu::BufferSize::new(15*16)}},
                tex(1,float),tex(2,wgpu::TextureSampleType::Depth),tex(3,float),tex(4,float),tex(5,float),
                tex(6,wgpu::TextureSampleType::Uint),tex(7,wgpu::TextureSampleType::Uint),
                wgpu::BindGroupLayoutEntry{binding:8,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                    ty:wgpu::BindingType::Buffer{ty:wgpu::BufferBindingType::Storage{read_only:true},has_dynamic_offset:false,min_binding_size:wgpu::BufferSize::new(80)}},tex(9,float),tex(10,float),tex(11,float)]});
        let pipeline_layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{
            label:Some("camera TAA"),bind_group_layouts:&[&layout],push_constant_ranges:&[]});
        let pipeline=device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
            label:Some("camera TAA resolve"),layout:Some(&pipeline_layout),
            vertex:wgpu::VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),buffers:&[]},
            fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some("fs"),compilation_options:Default::default(),
                targets:&[HDR_FORMAT,wgpu::TextureFormat::R32Float,wgpu::TextureFormat::R32Uint].map(|format|Some(wgpu::ColorTargetState{
                    format,blend:None,write_mask:wgpu::ColorWrites::ALL}))}),
            primitive:Default::default(),depth_stencil:None,multisample:Default::default(),multiview:None,cache:None});
        let uniform=device.create_buffer(&wgpu::BufferDescriptor{label:Some("camera TAA matrices"),
            size:15*16,usage:wgpu::BufferUsages::UNIFORM|wgpu::BufferUsages::COPY_DST,mapped_at_creation:false});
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
        let current_id=device.create_texture(&wgpu::TextureDescriptor{
            label:Some("TAA current raw instance identity"),size:wgpu::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},
            mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format:wgpu::TextureFormat::R32Uint,
            usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING,view_formats:&[],
        }).create_view(&Default::default());
        let identity_pipeline=|textured:bool|{
            let mut layouts=vec![camera_layout];
            let mut buffers=vec![
                wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<Vertex>() as u64,step_mode:wgpu::VertexStepMode::Vertex,attributes:&MESH_ATTRIBUTES},
                wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<InstanceData>() as u64,step_mode:wgpu::VertexStepMode::Instance,attributes:&INSTANCE_ATTRIBUTES}];
            if textured{layouts.push(material_layout);buffers.push(wgpu::VertexBufferLayout{
                array_stride:std::mem::size_of::<TexCoords>() as u64,step_mode:wgpu::VertexStepMode::Vertex,attributes:&UV_ATTRIBUTES});}
            let layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{label:Some("TAA object identity"),bind_group_layouts:&layouts,push_constant_ranges:&[]});
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
                label:Some("TAA visible identity"),layout:Some(&layout),
                vertex:wgpu::VertexState{module:&mask_shader,entry_point:Some(if textured{"vs_textured"}else{"vs"}),compilation_options:Default::default(),buffers:&buffers},
                fragment:Some(wgpu::FragmentState{module:&mask_shader,entry_point:Some(if textured{"taa_identity_textured"}else{"taa_identity_plain"}),compilation_options:Default::default(),
                    targets:&[Some(wgpu::TextureFormat::R32Uint.into())]}),
                primitive:Default::default(),depth_stencil:Some(wgpu::DepthStencilState{format:DEPTH,depth_write_enabled:false,
                    depth_compare:wgpu::CompareFunction::Equal,stencil:Default::default(),bias:Default::default()}),
                multisample:Default::default(),multiview:None,cache:None})
        };
        let identity_plain=identity_pipeline(false);let identity_textured=identity_pipeline(true);
        Self{size,frames:[Frame::new(device,size),Frame::new(device,size)],index:0,previous:None,pipeline,layout,uniform,mask,mask_pipeline,
            current_id,identity_plain,identity_textured,rows:row_buffer(device,1),row_capacity:1,
            previous_keys:Vec::new(),deformation:None,deformation_supported,
            empty_deformation:deformation_texture(device,[1,1],wgpu::TextureFormat::Rgba16Float),
            shadow_track:None,phase:0,reflection_frames:0,reused:false,#[cfg(test)] deformed_rows:0}
    }
    pub(super) fn resolved_view(&self)->&wgpu::TextureView{&self.frames[self.index].color_view}
    pub(super) fn copy_resolved(&self,encoder:&mut wgpu::CommandEncoder,target:&Target){
        encoder.copy_texture_to_texture(self.frames[self.index].color.as_image_copy(),target._hdr.as_image_copy(),
            wgpu::Extent3d{width:self.size[0],height:self.size[1],depth_or_array_layers:1});
    }
    pub(super) fn matches(&self,size:[u32;2])->bool{self.size==size}
    pub(super) fn prepare_shadow_track(&mut self,device:&wgpu::Device,camera:&wgpu::BindGroupLayout,material:&wgpu::BindGroupLayout,enabled:bool,valid:bool,moving:bool){
        if enabled{
            if self.shadow_track.is_none(){self.shadow_track=Some(ShadowTrack::new(device,self.size,camera,material,&self.layout));}
            let s=self.shadow_track.as_mut().unwrap();
            // Track visibility while the scene is still, but only reject on
            // actual caster/receiver motion and its short settling tail.
            // Camera-only sampling should continue to accumulate soft edges.
            s.reactive_frames=if !valid{0}else if moving{8}else{s.reactive_frames.saturating_sub(1)};
        }else{self.shadow_track=None;}
    }
    #[cfg(test)] pub(super) fn without_deformation_snapshot(&mut self){self.deformation_supported=false;self.deformation=None;}
    pub(super) fn compatible_instances(&self,previous:&[(u64,Mat4,bool)],current:&[Instance<'_>])->bool {
        compatible_instances(previous,&self.previous_keys,current)
    }
    pub(super) fn encode(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,encoder:&mut wgpu::CommandEncoder,
                        target:&Target,current:Camera,gate:[f32;4],valid:bool,
                        camera_group:&wgpu::BindGroup,material_layout:&wgpu::BindGroupLayout,camera_layout:&wgpu::BindGroupLayout,instance_buffer:&wgpu::Buffer,instances:&[Instance<'_>],
                        previous:&[(u64,Mat4,bool)],appended:&[u32],draws:&[viewport_surface::Draw<'_>],defer_copy:bool){
        if self.deformation_supported && instances.iter().any(|item|item.mesh.deformation_key.is_some()){
            if self.deformation.is_none(){
                self.deformation=Some(Deformation::new(device,self.size,camera_layout,material_layout));
            }
        }else{self.deformation=None;}
        let mut rows=vec![Row{previous_from_current:Mat4::IDENTITY.to_cols_array_2d(),identity:[0;4]}];
        for (i,item) in instances.iter().enumerate(){
            let mut matrix=Mat4::IDENTITY;
            let mut kind=0;
            if valid {
                if previous[i].0!=item.mesh.id {
                    kind=2;
                    if item.mesh.deformation_key.and_then(|key|self.deformation.as_ref()?.snapshots.get(&key))
                        .is_some_and(|s|s.revision==previous[i].0 && s.count==item.mesh.count) {
                        kind=1;matrix=previous[i].1;
                    }
                }else if previous[i].1!=item.transform {matrix=previous[i].1*item.transform.inverse();}
            }
            rows.push(Row{previous_from_current:matrix.to_cols_array_2d(),identity:[i as u32+1,kind,0,0]});
        }
        #[cfg(test)] {self.deformed_rows=rows.iter().filter(|r|r.identity[1]==1).count();}
        for &id in appended {rows.push(rows[id as usize]);}
        if rows.len()>self.row_capacity {
            self.row_capacity=rows.len().next_power_of_two();
            self.rows=row_buffer(device,self.row_capacity);
        }
        queue.write_buffer(&self.rows,0,bytemuck::cast_slice(&rows));
        {
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{
                label:Some("TAA depth-equal object identities"),
                color_attachments:&[Some(wgpu::RenderPassColorAttachment{view:&self.current_id,resolve_target:None,
                    ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store}})],
                depth_stencil_attachment:Some(wgpu::RenderPassDepthStencilAttachment{view:&target.depth_view,depth_ops:None,stencil_ops:None}),
                timestamp_writes:None,occlusion_query_set:None});
            pass.set_viewport(gate[0],gate[1],gate[2],gate[3],0.,1.);
            pass.set_bind_group(0,camera_group,&[]);
            pass.set_vertex_buffer(1,instance_buffer.slice(..));
            for draw in draws.iter().filter(|d|!d.translucent){
                pass.set_vertex_buffer(0,draw.mesh.vertices.slice(..));
                if let (Some(mesh),Some(material))=(&draw.mesh.textured,draw.material){
                    pass.set_pipeline(&self.identity_textured);pass.set_vertex_buffer(2,mesh.uv.slice(..));
                    pass.set_bind_group(1,&mesh.materials[material],&[]);
                }else{pass.set_pipeline(&self.identity_plain);}
                pass.draw(draw.vertices.clone(),draw.instances.clone());
            }
        }
        if let Some(deformation)=&self.deformation{
            deformation.replay(encoder,target,gate,camera_group,instance_buffer,draws,&rows);
        }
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
            [f32::from(valid),2.*prev.vertical_half/gate[3],f32::from(prev.ortho),f32::from(translucent)],
            [f32::from(self.shadow_track.is_some()),f32::from(valid&&self.shadow_track.as_ref().is_some_and(|s|s.valid)),
                f32::from(self.shadow_track.as_ref().is_some_and(|s|s.reactive_frames>0)),0.]];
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
                wgpu::BindGroupEntry{binding:5,resource:wgpu::BindingResource::TextureView(&self.mask)},
                wgpu::BindGroupEntry{binding:6,resource:wgpu::BindingResource::TextureView(&self.current_id)},
                wgpu::BindGroupEntry{binding:7,resource:wgpu::BindingResource::TextureView(&src.id_view)},
                wgpu::BindGroupEntry{binding:8,resource:self.rows.as_entire_binding()},
                wgpu::BindGroupEntry{binding:9,resource:wgpu::BindingResource::TextureView(self.deformation.as_ref().map_or(&self.empty_deformation,|d|&d.previous_local))},
                wgpu::BindGroupEntry{binding:10,resource:wgpu::BindingResource::TextureView(self.shadow_track.as_ref().map_or(&self.empty_deformation,|s|&s.current))},
                wgpu::BindGroupEntry{binding:11,resource:wgpu::BindingResource::TextureView(self.shadow_track.as_ref().map_or(&self.empty_deformation,|s|&s.frames[self.index]))}]});
        {
            let mut attachments=vec![&dst.color_view,&dst.depth_view,&dst.id_view];
            if let Some(s)=&self.shadow_track{attachments.push(&s.frames[next]);}
            let attachments:Vec<_>=attachments.into_iter().map(|view|Some(wgpu::RenderPassColorAttachment{view,resolve_target:None,
                ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store}})).collect();
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{
                label:Some("reproject camera history"),color_attachments:&attachments,
                depth_stencil_attachment:None,occlusion_query_set:None,timestamp_writes:None});
            pass.set_pipeline(self.shadow_track.as_ref().map_or(&self.pipeline,|s|&s.resolve));pass.set_bind_group(0,&group,&[]);pass.draw(0..3,0..1);
        }
        if !defer_copy {encoder.copy_texture_to_texture(dst.color.as_image_copy(),target._hdr.as_image_copy(),
            wgpu::Extent3d{width:self.size[0],height:self.size[1],depth_or_array_layers:1});}
        if let Some(deformation)=&mut self.deformation{deformation.snapshot(device,encoder,instances);}
        if let Some(s)=&mut self.shadow_track{s.valid=true;}
        self.previous_keys.clear();self.previous_keys.extend(instances.iter().map(|item|item.mesh.deformation_key));
        self.index=next;self.previous=Some(current);self.reused=valid;
        self.phase=if valid{(self.phase+1)%8}else{1};
    }
}


// Snapshot only the geometry from the last rendered frame, not intermediate
// animation evaluations. This works for both GPU and CPU skinning and morphs.
const SNAPSHOT_BUDGET:u64=64*1024*1024;
struct Snapshot {buffer:wgpu::Buffer,revision:u64,count:u32}
struct Deformation {
    previous_local:wgpu::TextureView,
    plain:wgpu::RenderPipeline,
    textured:wgpu::RenderPipeline,
    snapshots:std::collections::HashMap<u64,Snapshot>,
}

fn deformation_texture(device:&wgpu::Device,size:[u32;2],format:wgpu::TextureFormat)->wgpu::TextureView{
    device.create_texture(&wgpu::TextureDescriptor{
        label:Some("TAA previous deformed local position"),
        size:wgpu::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},
        mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format,
        usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING,view_formats:&[],
    }).create_view(&Default::default())
}

impl Deformation {
    fn new(device:&wgpu::Device,size:[u32;2],camera:&wgpu::BindGroupLayout,material:&wgpu::BindGroupLayout)->Self{
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{
            label:Some("TAA previous deformed position shader"),
            source:wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport.wgsl").into())});
        const PREVIOUS:[wgpu::VertexAttribute;1]=wgpu::vertex_attr_array![13=>Float32x3];
        let pipeline=|textured:bool|{
            let mut layouts=vec![camera];
            let mut buffers=vec![
                wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<Vertex>() as u64,step_mode:wgpu::VertexStepMode::Vertex,attributes:&MESH_ATTRIBUTES},
                wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<InstanceData>() as u64,step_mode:wgpu::VertexStepMode::Instance,attributes:&INSTANCE_ATTRIBUTES}];
            if textured{
                layouts.push(material);
                buffers.push(wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<TexCoords>() as u64,
                    step_mode:wgpu::VertexStepMode::Vertex,attributes:&UV_ATTRIBUTES});
            }
            buffers.push(wgpu::VertexBufferLayout{array_stride:std::mem::size_of::<Vertex>() as u64,
                step_mode:wgpu::VertexStepMode::Vertex,attributes:&PREVIOUS});
            let layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{
                label:Some("TAA previous deformed position"),bind_group_layouts:&layouts,push_constant_ranges:&[]});
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
                label:Some("TAA depth-equal deformed position"),layout:Some(&layout),
                vertex:wgpu::VertexState{module:&shader,entry_point:Some(if textured{"taa_deformed_textured_vs"}else{"taa_deformed_vs"}),
                    compilation_options:Default::default(),buffers:&buffers},
                fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some(if textured{"taa_deformed_textured"}else{"taa_deformed_plain"}),
                    compilation_options:Default::default(),targets:&[Some(wgpu::TextureFormat::Rgba32Float.into())]}),
                primitive:Default::default(),depth_stencil:Some(wgpu::DepthStencilState{format:DEPTH,depth_write_enabled:false,
                    depth_compare:wgpu::CompareFunction::Equal,stencil:Default::default(),bias:Default::default()}),
                multisample:Default::default(),multiview:None,cache:None})
        };
        Self{previous_local:deformation_texture(device,size,wgpu::TextureFormat::Rgba32Float),
            plain:pipeline(false),textured:pipeline(true),snapshots:Default::default()}
    }

    fn replay(&self,encoder:&mut wgpu::CommandEncoder,target:&Target,gate:[f32;4],camera:&wgpu::BindGroup,
              instances:&wgpu::Buffer,draws:&[viewport_surface::Draw<'_>],rows:&[Row]){
        if !rows.iter().any(|r|r.identity[1]==1){return;}
        let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{
            label:Some("TAA reconstruct previous deformed surfaces"),
            color_attachments:&[Some(wgpu::RenderPassColorAttachment{view:&self.previous_local,resolve_target:None,
                ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store}})],
            depth_stencil_attachment:Some(wgpu::RenderPassDepthStencilAttachment{view:&target.depth_view,depth_ops:None,stencil_ops:None}),
            timestamp_writes:None,occlusion_query_set:None});
        pass.set_viewport(gate[0],gate[1],gate[2],gate[3],0.,1.);
        pass.set_bind_group(0,camera,&[]);
        pass.set_vertex_buffer(1,instances.slice(..));
        for draw in draws.iter().filter(|d|!d.translucent){
            let Some(snapshot)=draw.mesh.deformation_key.and_then(|key|self.snapshots.get(&key))else{continue;};
            if !draw.instances.clone().any(|i|rows[i as usize].identity[1]==1){continue;}
            pass.set_vertex_buffer(0,draw.mesh.vertices.slice(..));
            if let (Some(mesh),Some(material))=(&draw.mesh.textured,draw.material){
                pass.set_pipeline(&self.textured);
                pass.set_vertex_buffer(2,mesh.uv.slice(..));pass.set_vertex_buffer(3,snapshot.buffer.slice(..));
                pass.set_bind_group(1,&mesh.materials[material],&[]);
            }else{
                pass.set_pipeline(&self.plain);pass.set_vertex_buffer(2,snapshot.buffer.slice(..));
            }
            // Only rows with a verified previous revision are allowed to
            // produce a prior local point, including batched instances.
            for i in draw.instances.clone().filter(|&i|rows[i as usize].identity[1]==1){
                pass.draw(draw.vertices.clone(),i..i+1);
            }
        }
    }

    fn snapshot(&mut self,device:&wgpu::Device,encoder:&mut wgpu::CommandEncoder,instances:&[Instance<'_>]){
        let active:std::collections::HashSet<_>=instances.iter().filter_map(|i|i.mesh.deformation_key).collect();
        self.snapshots.retain(|key,_|active.contains(key));
        let mut bytes=self.snapshots.values().map(|s|s.buffer.size()).sum::<u64>();
        for item in instances{
            let Some(key)=item.mesh.deformation_key else{continue;};
            let count=item.mesh.count;
            let size=u64::from(count)*std::mem::size_of::<Vertex>() as u64;
            if size==0||size>device.limits().max_buffer_size{continue;}
            if !self.snapshots.contains_key(&key){
                if bytes+size>SNAPSHOT_BUDGET{continue;}
                let buffer=device.create_buffer(&wgpu::BufferDescriptor{
                    label:Some("TAA last rendered deformed vertices"),size,
                    usage:wgpu::BufferUsages::COPY_DST|wgpu::BufferUsages::VERTEX,mapped_at_creation:false});
                self.snapshots.insert(key,Snapshot{buffer,revision:0,count});
                bytes+=size;
            }
            let snapshot=self.snapshots.get_mut(&key).unwrap();
            if snapshot.count!=count||snapshot.revision==item.mesh.id{continue;}
            encoder.copy_buffer_to_buffer(&item.mesh.vertices,0,&snapshot.buffer,0,size);
            snapshot.revision=item.mesh.id;
        }
    }
}


// Actual beauty-pass light visibility, recorded with the same material and
// coverage as the HDR color. No duplicate shadow-map evaluation is needed.
pub(super) struct ShadowTrack {
    pub(super) current:wgpu::TextureView,
    pub(super) pipelines:[wgpu::RenderPipeline;5],
    frames:[wgpu::TextureView;2],
    resolve:wgpu::RenderPipeline,
    valid:bool,
    pub(super) reactive_frames:u8,
}
impl ShadowTrack {
    fn new(device:&wgpu::Device,size:[u32;2],camera:&wgpu::BindGroupLayout,material:&wgpu::BindGroupLayout,resolve_layout:&wgpu::BindGroupLayout)->Self{
        let texture=|label|device.create_texture(&wgpu::TextureDescriptor{
            label:Some(label),size:wgpu::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},
            mip_level_count:1,sample_count:1,dimension:wgpu::TextureDimension::D2,format:wgpu::TextureFormat::Rgba8Unorm,
            usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING,view_formats:&[],
        }).create_view(&Default::default());
        let scene=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("TAA shadow visibility beauty"),
            source:wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport.wgsl").into())});
        let layout=|label,groups:&[&wgpu::BindGroupLayout]|device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{
            label:Some(label),bind_group_layouts:groups,push_constant_ranges:&[]});
        let plain=layout("TAA shadow beauty plain",&[camera]);
        let textured=layout("TAA shadow beauty textured",&[camera,material]);
        let pipelines=[
            ("taa_shadow_mesh",true,false,false),
            ("taa_shadow_textured",true,false,true),
            ("taa_shadow_textured",false,false,true),
            ("taa_shadow_sky",false,true,false),
            ("taa_glass_filter",false,false,true),
        ].map(|(fragment,writes,sky,tex)|viewport_msaa::scene_pipeline_targets(device,&scene,&plain,&textured,
            "TAA shadow visibility beauty",wgpu::PrimitiveTopology::TriangleList,fragment,writes,sky,tex,1,true));
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("TAA shadow history resolve"),
            source:wgpu::ShaderSource::Wgsl(SHADER.into())});
        let layout=layout("TAA shadow history",&[resolve_layout]);
        let resolve=device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{
            label:Some("TAA visibility-aware resolve"),layout:Some(&layout),
            vertex:wgpu::VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),buffers:&[]},
            fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some("fs_shadow"),compilation_options:Default::default(),
                targets:&[HDR_FORMAT,wgpu::TextureFormat::R32Float,wgpu::TextureFormat::R32Uint,wgpu::TextureFormat::Rgba8Unorm].map(|format|
                    Some(wgpu::ColorTargetState{format,blend:None,write_mask:wgpu::ColorWrites::ALL}))}),
            primitive:Default::default(),depth_stencil:None,multisample:Default::default(),multiview:None,cache:None});
        Self{current:texture("TAA current shadow visibility"),
            frames:[texture("TAA accumulated shadow visibility A"),texture("TAA accumulated shadow visibility B")],
            pipelines,resolve,valid:false,reactive_frames:0}
    }
}
