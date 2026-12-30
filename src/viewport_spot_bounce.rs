//! Bounded one-spotlight reflective shadow map. Geometry capture is independent
//! of the main camera, cached by light projection and posed mesh revision.
use super::*;
const EDGE:u32=64;
pub(super) const MAX_TRIANGLES:usize=48;
const PARAM_VECS:usize=13+3*MAX_TRIANGLES;
pub(super) const PARAM_BYTES:u64=(PARAM_VECS*16) as u64;
pub(super) struct SpotBounce {
    pub(super) target:viewport_surface::Target,
    pub(super) params:wgpu::Buffer,
    camera:wgpu::Buffer,
    pass:Option<viewport_surface::Pass>,
    previous:Option<Mat4>,
    active:bool,
    casters:Vec<(u64,Mat4)>,
}
impl SpotBounce {
    pub(super) fn new(device:&wgpu::Device)->Self {
        let buffer=|label,size|device.create_buffer(&wgpu::BufferDescriptor{label:Some(label),size,
            usage:wgpu::BufferUsages::COPY_DST|wgpu::BufferUsages::UNIFORM,mapped_at_creation:false});
        Self{target:viewport_surface::Target::new(device,[1,1],[EDGE,EDGE]),
            params:buffer("spot bounce transport",PARAM_BYTES),camera:buffer("spot bounce capture projection",144),
            pass:None,previous:None,active:false,casters:Vec::new()}
    }
    pub(super) fn prepare(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,
        encoder:&mut wgpu::CommandEncoder,projection:Option<(Mat4,PreviewLight)>,basis:&ViewBasis,
        exposure:f32,strength:f32,layout:&wgpu::BindGroupLayout,materials:&wgpu::BindGroupLayout,
        source:&str,instance_buffer:&wgpu::Buffer,instances:&[Instance<'_>]) {
        let Some((matrix,light))=projection else {
            if std::mem::take(&mut self.active) {queue.write_buffer(&self.params,0,bytemuck::cast_slice(&[[0f32;4];PARAM_VECS]));}return;
        };
        self.active=true;
        let view=Mat4::look_to_rh(basis.eye,-basis.back,basis.up);
        let to_view=view*matrix.inverse();let to_light=matrix*view.inverse();
        let origin=view.transform_point3(Vec3::from_array(light.position_kind[..3].try_into().unwrap()));
        let direction=view.transform_vector3(Vec3::from_array(light.direction_range[..3].try_into().unwrap()));
        let a=to_view.to_cols_array_2d();let b=to_light.to_cols_array_2d();
        let mut params=[[0f32;4];PARAM_VECS];
        params[..12].copy_from_slice(&[a[0],a[1],a[2],a[3],b[0],b[1],b[2],b[3],
            origin.extend(light.color_power[3]).to_array(),direction.extend(light.direction_range[3]).to_array(),
            [light.color_power[0],light.color_power[1],light.color_power[2],light.shape[0]],
            [light.shadow_optics[3],light.shadow_optics[2],exposure,strength]]);
        let world_lamp=Vec3::from_array(light.position_kind[..3].try_into().unwrap());
        let mut small=instances.iter().filter(|i|!i.mesh.bounce_triangles.is_empty() && i.mesh.skin.is_none())
            .filter_map(|i|{
                let b=i.mesh.draw_bounds?;
                let centre=i.transform.transform_point3((b.min+b.max)*0.5);
                Some((centre.distance_squared(world_lamp),i))
            }).collect::<Vec<_>>();
        small.sort_by(|a,b|a.0.total_cmp(&b.0));
        let mut count=0usize;
        for (_,i) in small{
            if count+i.mesh.bounce_triangles.len()>MAX_TRIANGLES{continue;}
            let transform=view*i.transform;
            for tri in i.mesh.bounce_triangles.iter(){
                for j in 0..3{params[13+count*3+j]=transform.transform_point3(tri[j]).extend(0.).to_array();}
                count+=1;
            }
        }
        params[12][0]=count as f32;
        queue.write_buffer(&self.params,0,bytemuck::cast_slice(&params));
        let keys=||instances.iter().map(|i|(i.mesh.id,i.transform));
        if self.previous==Some(matrix)&&self.casters.iter().copied().eq(keys()){return;}
        let mut uniforms=[[0f32;4];9];uniforms[..4].copy_from_slice(&matrix.to_cols_array_2d());
        queue.write_buffer(&self.camera,0,bytemuck::cast_slice(&uniforms));
        let group=device.create_bind_group(&wgpu::BindGroupDescriptor{label:Some("spot bounce capture"),
            layout,entries:&[wgpu::BindGroupEntry{binding:0,resource:self.camera.as_entire_binding()}]});
        let pass=self.pass.get_or_insert_with(||viewport_surface::Pass::new_source(device,layout,materials,source));
        let mut draws=Vec::new();
        for (i,item) in instances.iter().enumerate(){
            let planes=clip_planes(matrix*item.transform);
            if item.mesh.count==0 || item.mesh.draw_bounds.is_some_and(|b|!b.visible(&planes)){continue;}
            let rows=i as u32+1..i as u32+2;
            if let Some(mesh)=&item.mesh.textured {
                for (prim,blend) in mesh.primitives.iter().zip(&mesh.blend_centers) {
                    if blend.is_some(){continue;}
                    draws.push(viewport_surface::Draw{mesh:item.mesh,material:Some(prim.material),vertices:prim.first..prim.first+prim.count,instances:rows.clone(),translucent:false});
                }
            } else if item.mesh.draw_sections.is_empty() {
                draws.push(viewport_surface::Draw{mesh:item.mesh,material:None,vertices:0..item.mesh.count,instances:rows,translucent:false});
            } else {
                for (range,bounds) in &item.mesh.draw_sections{
                    if bounds.visible(&planes){draws.push(viewport_surface::Draw{mesh:item.mesh,material:None,vertices:range.clone(),instances:rows.clone(),translucent:false});}
                }
            }
        }
        pass.encode(encoder,&self.target,[0.,0.,EDGE as f32,EDGE as f32],&group,instance_buffer,&draws);
        self.previous=Some(matrix);self.casters.clear();self.casters.extend(keys());
    }
}
