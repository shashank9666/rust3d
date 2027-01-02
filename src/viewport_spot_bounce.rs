//! Bounded one-spotlight reflective shadow map. Geometry capture is independent
//! of the main camera, cached by light projection and posed mesh revision.
use super::*;
const EDGE:u32=64;
const PARAM_VECS:usize=14+5*viewport_spot_bvh::MAX_INSTANCES;
pub(super) const PARAM_BYTES:u64=(PARAM_VECS*16) as u64;
pub(super) struct SpotBounce {
    pub(super) target:viewport_surface::Target,
    pub(super) params:wgpu::Buffer,
    pub(super) bvh:viewport_spot_bvh::Cache,
    camera:wgpu::Buffer,
    pass:Option<viewport_surface::Pass>,
    previous:Option<Mat4>,
    active:bool,
    #[cfg(test)] pub(super) force_depth_veto:bool,
    #[cfg(test)] pub(super) complete_visibility:bool,
    casters:Vec<(u64,Mat4)>,
}
impl SpotBounce {
    pub(super) fn new(device:&wgpu::Device)->Self {
        let buffer=|label,size|device.create_buffer(&wgpu::BufferDescriptor{label:Some(label),size,
            usage:wgpu::BufferUsages::COPY_DST|wgpu::BufferUsages::UNIFORM,mapped_at_creation:false});
        Self{target:viewport_surface::Target::new(device,[1,1],[EDGE,EDGE]),
            params:buffer("spot bounce transport",PARAM_BYTES),bvh:viewport_spot_bvh::Cache::new(device),camera:buffer("spot bounce capture projection",144),
            #[cfg(test)] force_depth_veto:false,
            #[cfg(test)] complete_visibility:false,
            pass:None,previous:None,active:false,casters:Vec::new()}
    }
    pub(super) fn prepare(&mut self,device:&wgpu::Device,queue:&wgpu::Queue,
        encoder:&mut wgpu::CommandEncoder,projection:Option<(Mat4,PreviewLight)>,basis:&ViewBasis,
        exposure:f32,strength:f32,dense_sources:bool,source_phase:u32,repair:bool,reach:f32,layout:&wgpu::BindGroupLayout,materials:&wgpu::BindGroupLayout,
        source:&str,instance_buffer:&wgpu::Buffer,instances:&[Instance<'_>])->bool {
        let Some((matrix,light))=projection else {
            if std::mem::take(&mut self.active) {queue.write_buffer(&self.params,0,bytemuck::cast_slice(&[[0f32;4];PARAM_VECS]));}return self.bvh.clear_gpu(device);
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
        let (count,dirty)=self.bvh.prepare(device,queue,instances,world_lamp,view.inverse(),&mut params[14..]);
        params[12][0]=count as f32;
        // 0 = standard; 1 = dense with depth fallback; 2 = dense with
        // every rigid opaque instance represented in the triangle atlas.
        // A partially covered mesh (including masked faces) is not enough.
        let covered = dense_sources && count > 0 && count == instances.len()
            && instances.iter().all(|item| {
                let m = item.mesh;
                m.surface == 0. && m.bounce_triangles.len() * 3 == m.count as usize
            });
        #[cfg(test)]
        let covered = covered && !self.force_depth_veto;
        #[cfg(test)]
        { self.complete_visibility = covered; }
        params[12][1]=if covered { 2. } else { f32::from(dense_sources) };
        params[12][2]=if dense_sources {source_phase as f32} else {0.};
        params[12][3]=f32::from(repair);
        params[13][0]=if reach.is_finite() {reach.clamp(1.,32.)} else {8.};
        queue.write_buffer(&self.params,0,bytemuck::cast_slice(&params));
        let keys=||instances.iter().map(|i|(i.mesh.id,i.transform));
        if self.previous==Some(matrix)&&self.casters.iter().copied().eq(keys()){return dirty;}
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
                    draws.push(viewport_surface::Draw{mesh:item.mesh,material:Some(prim.material),vertices:prim.first..prim.first+prim.count,instances:rows.clone(),indirect:None,translucent:false});
                }
            } else if item.mesh.draw_sections.is_empty() {
                draws.push(viewport_surface::Draw{mesh:item.mesh,material:None,vertices:0..item.mesh.count,instances:rows,indirect:None,translucent:false});
            } else {
                for (range,bounds) in &item.mesh.draw_sections{
                    if bounds.visible(&planes){draws.push(viewport_surface::Draw{mesh:item.mesh,material:None,vertices:range.clone(),instances:rows.clone(),indirect:None,translucent:false});}
                }
            }
        }
        pass.encode(encoder,&self.target,[0.,0.,EDGE as f32,EDGE as f32],&group,instance_buffer,&draws,None);
        self.previous=Some(matrix);self.casters.clear();self.casters.extend(keys());
        dirty
    }
}

pub(super) fn dense_shutter(movie: bool, sample: Option<(usize, usize)>) -> bool {
    movie && matches!(sample, Some((index, count @ (4 | 8 | 16))) if index < count)
}

// Repeat the same four strata every output frame. Never advance from
// wall time, editor TAA history, or a preceding camera cut.
pub(super) fn source_phase(movie: bool, sample: Option<(usize, usize)>) -> u32 {
    match sample {
        Some((index, _)) if dense_shutter(movie, sample) => (index % 4) as u32,
        _ => 0,
    }
}

#[cfg(test)]
#[test]
fn dense_spot_source_phases_are_frame_local() {
    assert_eq!(source_phase(true, None), 0);
    assert_eq!(source_phase(true, Some((1, 2))), 0);
    assert_eq!(source_phase(true, Some((3, 5))), 0);
    for n in [4, 8, 16] {
        let mut used = [0; 4];
        for i in 0..n {
            assert_eq!(source_phase(false, Some((i, n))), 0);
            let phase = source_phase(true, Some((i, n)));
            assert_eq!(phase, (i % 4) as u32);
            used[phase as usize] += 1;
        }
        assert_eq!(used, [n / 4; 4]);
    }
}

#[cfg(test)]
#[test]
fn dense_repair_requires_a_complete_movie_pattern() {
    assert!(!dense_shutter(true, None));
    for count in [0, 1, 2, 3, 4, 5, 8, 16, 32] {
        for i in 0..=count {
            assert!(!dense_shutter(false, Some((i, count))));
            assert_eq!(dense_shutter(true, Some((i, count))), i < count && [4, 8, 16].contains(&count));
        }
    }
}
