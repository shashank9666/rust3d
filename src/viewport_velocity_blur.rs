//! Single-color-sample motion blur for the fixed shutter window of one frame.
//! Camera motion is reconstructed from current depth; animated rigid transforms
//! override it in a cheap depth-equal pass. No previous color/depth is kept.

use super::{clip_planes, Instance, OrbitCamera, ViewConfig, DEPTH, HDR_FORMAT};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use wgpu as w;

const TILE: u32 = 16;
const MAX_RIGID_IDS: usize = 2048; // exact integer identities in rgba16float
const VECTOR_FORMAT: w::TextureFormat = w::TextureFormat::Rgba16Float;
const SHADER: &str = include_str!("shaders/viewport_velocity_blur.wgsl");
const POSITION: [w::VertexAttribute; 1] = w::vertex_attr_array![0 => Float32x3];
const POSES: [w::VertexAttribute; 12] = w::vertex_attr_array![
    1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4,
    5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4,
    9 => Float32x4, 10 => Float32x4, 11 => Float32x4, 12 => Float32x4
];

/// Explicit transforms at the two ends of a clipped shutter window. The color
/// frame represents past_fraction of the interval; normally 0.5. Per-model
/// pairs are in the same order as the authored scene instances; appended
/// particles and skipped/unsupported entries get only camera motion.
pub(crate) struct Motion {
    pub(crate) open: (OrbitCamera, ViewConfig),
    pub(crate) close: (OrbitCamera, ViewConfig),
    pub(crate) rigid: Vec<Option<(Mat4, Mat4)>>,
    pub(crate) past_fraction: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    current: [[f32; 4]; 4],
    world_from_current: [[f32; 4]; 4],
    shutter_open: [[f32; 4]; 4],
    shutter_close: [[f32; 4]; 4],
    gate: [f32; 4],
    depth: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Rigid {
    current: [[f32; 4]; 4],
    shutter_open: [[f32; 4]; 4],
    shutter_close: [[f32; 4]; 4],
}

struct Targets {
    size: [u32; 2],
    source_depth: w::TextureView,
    source_hdr: w::TextureView,
    _vectors: w::Texture,
    vectors: w::TextureView,
    _tiles: w::Texture,
    tiles: w::TextureView,
    output: w::Texture,
    output_view: w::TextureView,
    camera_group: w::BindGroup,
    tile_group: w::BindGroup,
    gather_group: w::BindGroup,
}

pub(super) struct VelocityBlur {
    uniform: w::Buffer,
    uniform_group: w::BindGroup,
    depth_layout: w::BindGroupLayout,
    tile_layout: w::BindGroupLayout,
    gather_layout: w::BindGroupLayout,
    camera: w::RenderPipeline,
    rigid: w::RenderPipeline,
    tile: w::RenderPipeline,
    gather: w::RenderPipeline,
    targets: Option<Targets>,
    poses: w::Buffer,
    capacity: usize,
}

fn texture_entry(binding: u32, sample_type: w::TextureSampleType) -> w::BindGroupLayoutEntry {
    w::BindGroupLayoutEntry {
        binding,
        visibility: w::ShaderStages::FRAGMENT,
        ty: w::BindingType::Texture { sample_type, view_dimension: w::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn pose_buffer(device: &w::Device, capacity: usize) -> w::Buffer {
    device.create_buffer(&w::BufferDescriptor {
        label: Some("rigid shutter transform stream"),
        size: (capacity * std::mem::size_of::<Rigid>()) as u64,
        usage: w::BufferUsages::VERTEX | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl VelocityBlur {
    pub(super) fn new(device: &w::Device) -> Self {
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("single shading motion blur"),
            source: w::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = |label: &str, entries: &[w::BindGroupLayoutEntry]| device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some(label), entries,
        });
        let global = layout("motion transforms uniform layout", &[w::BindGroupLayoutEntry {
            binding: 0, visibility: w::ShaderStages::VERTEX_FRAGMENT,
            ty: w::BindingType::Buffer {
                ty: w::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: w::BufferSize::new(std::mem::size_of::<Uniform>() as u64),
            },
            count: None,
        }]);
        let float = w::TextureSampleType::Float { filterable: false };
        let depth_layout = layout("camera velocity depth layout", &[texture_entry(0, w::TextureSampleType::Depth)]);
        let tile_layout = layout("motion tile input layout", &[texture_entry(2, float)]);
        let gather_layout = layout("motion gather input layout", &[
            texture_entry(0, w::TextureSampleType::Depth), texture_entry(1, float),
            texture_entry(2, float), texture_entry(3, float),
        ]);
        let scene_layout = |label, extra: Option<&w::BindGroupLayout>| {
            let mut bind = vec![&global];
            bind.extend(extra);
            device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
                label: Some(label), bind_group_layouts: &bind, push_constant_ranges: &[],
            })
        };
        let camera_layout = scene_layout("camera velocity layout", Some(&depth_layout));
        let rigid_layout = scene_layout("rigid velocity layout", None);
        let reduction_layout = scene_layout("motion tile layout", Some(&tile_layout));
        let resolve_layout = scene_layout("HDR motion gather layout", Some(&gather_layout));
        let rigid_buffers = [
            w::VertexBufferLayout {
                array_stride: std::mem::size_of::<crate::mesh::Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex, attributes: &POSITION,
            },
            w::VertexBufferLayout {
                array_stride: std::mem::size_of::<Rigid>() as u64,
                step_mode: w::VertexStepMode::Instance, attributes: &POSES,
            },
        ];
        let pipeline = |label, layout, vertex, fragment, format, is_rigid: bool| device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some(label), layout: Some(layout),
            vertex: w::VertexState {
                module: &module, entry_point: Some(vertex),
                compilation_options: Default::default(),
                buffers: if is_rigid { &rigid_buffers } else { &[] },
            },
            fragment: Some(w::FragmentState {
                module: &module, entry_point: Some(fragment), compilation_options: Default::default(),
                targets: &[Some(w::ColorTargetState { format, blend: None, write_mask: w::ColorWrites::ALL })],
            }),
            primitive: w::PrimitiveState::default(),
            depth_stencil: is_rigid.then_some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: false,
                depth_compare: w::CompareFunction::Equal,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(), multiview: None, cache: None,
        });
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("camera shutter transforms and gate"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_group = device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("motion blur uniform group"), layout: &global,
            entries: &[w::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        Self {
            camera: pipeline("reconstruct camera velocity", &camera_layout, "fullscreen", "camera_velocity", VECTOR_FORMAT, false),
            rigid: pipeline("depth-equal rigid velocity", &rigid_layout, "rigid", "rigid_velocity", VECTOR_FORMAT, true),
            tile: pipeline("motion tile maxima", &reduction_layout, "fullscreen", "tile_max", VECTOR_FORMAT, false),
            gather: pipeline("depth-aware motion gather", &resolve_layout, "fullscreen", "gather", HDR_FORMAT, false),
            uniform, uniform_group, depth_layout, tile_layout, gather_layout,
            targets: None, capacity: 1, poses: pose_buffer(device, 1),
        }
    }

    fn targets(&self, device: &w::Device, size: [u32; 2], depth: &w::TextureView, hdr: &w::TextureView) -> Targets {
        let make = |label, [w, h]: [u32; 2], format, usage| device.create_texture(&w::TextureDescriptor {
            label: Some(label), size: w::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: w::TextureDimension::D2,
            format, usage, view_formats: &[],
        });
        let sampled_output = w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::TEXTURE_BINDING;
        let vectors_tex = make("visible pixel motion", size, VECTOR_FORMAT, sampled_output);
        let tiles_tex = make("tile maximum velocity", size.map(|x| x.div_ceil(TILE)), VECTOR_FORMAT, sampled_output);
        let output = make("motion blurred linear HDR", size, HDR_FORMAT,
            w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC);
        let vectors = vectors_tex.create_view(&Default::default());
        let tiles = tiles_tex.create_view(&Default::default());
        let output_view = output.create_view(&Default::default());
        let group = |label, layout, views: &[(u32, &w::TextureView)]| {
            let entries: Vec<_> = views.iter().map(|&(binding, view)| w::BindGroupEntry {
                binding, resource: w::BindingResource::TextureView(view),
            }).collect();
            device.create_bind_group(&w::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        Targets {
            size, source_depth: depth.clone(), source_hdr: hdr.clone(),
            camera_group: group("reproject opaque depth", &self.depth_layout, &[(0, depth)]),
            tile_group: group("reduce current velocity", &self.tile_layout, &[(2, &vectors)]),
            gather_group: group("read HDR, depth and velocity", &self.gather_layout,
                &[(0, depth), (1, hdr), (2, &vectors), (3, &tiles)]),
            _vectors: vectors_tex, vectors, _tiles: tiles_tex, tiles, output, output_view,
        }
    }

    /// The scene has already written HDR and depth. If the shutter interval is
    /// stationary, or contains no trusted inputs, leave the HDR exactly alone.
    /// Returned color can be copied back into the viewport's HDR after encoding.
    pub(super) fn encode(
        &mut self,
        device: &w::Device,
        queue: &w::Queue,
        encoder: &mut w::CommandEncoder,
        size: [u32; 2],
        gate: [f32; 4],
        current_vp: Mat4,
        near: f32,
        far: f32,
        orthographic: bool,
        depth: &w::TextureView,
        hdr: &w::TextureView,
        instances: &[Instance<'_>],
        motion: &Motion,
    ) -> Option<&w::Texture> {
        if !valid_viewport(size, gate, near, far) || motion.rigid.len() > instances.len() || !motion.past_fraction.is_finite() {
            return None;
        }
        let inverse = current_vp.inverse();
        let aspect = gate[2] / gate[3];
        let opened = motion.open.0.matrix_for(aspect, motion.open.1);
        let closed = motion.close.0.matrix_for(aspect, motion.close.1);
        if !current_vp.is_finite() || !inverse.is_finite() || !opened.is_finite() || !closed.is_finite() {
            return None;
        }
        let camera_moves = opened != closed;
        let movers: Vec<_> = instances.iter().zip(&motion.rigid).filter_map(|(item, endpoints)| {
            let (start, end) = (*endpoints)?;
            if start == end || item.mesh.count == 0
                || !start.is_finite() || !end.is_finite() || !item.transform.is_finite() {
                return None;
            }
            let planes = clip_planes(current_vp * item.transform);
            if item.mesh.draw_bounds.is_some_and(|b| !b.visible(&planes)) {
                return None;
            }
            if let Some(mesh) = &item.mesh.textured {
                if mesh.blend_centers.iter().all(Option::is_some) {
                    return None;
                }
            }
            Some((item.mesh, Rigid {
                current: item.transform.to_cols_array_2d(),
                shutter_open: start.to_cols_array_2d(),
                shutter_close: end.to_cols_array_2d(),
            }))
        }).take(MAX_RIGID_IDS).collect();
        if !camera_moves && movers.is_empty() {
            return None;
        }
        if self.targets.as_ref().is_none_or(|cache|
            cache.size != size || &cache.source_depth != depth || &cache.source_hdr != hdr
        ) {
            self.targets = Some(self.targets(device, size, depth, hdr));
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&Uniform {
            current: current_vp.to_cols_array_2d(),
            world_from_current: inverse.to_cols_array_2d(),
            shutter_open: opened.to_cols_array_2d(),
            shutter_close: closed.to_cols_array_2d(),
            gate, depth: [near, far, f32::from(orthographic), motion.past_fraction.clamp(0., 1.)],
        }));
        let cache = self.targets.as_ref().expect("motion blur targets");
        if camera_moves {
            self.fullscreen(encoder, &cache.vectors, &self.camera, &cache.camera_group);
        }
        if !movers.is_empty() {
            if movers.len() > self.capacity {
                self.capacity = movers.len().next_power_of_two();
                self.poses = pose_buffer(device, self.capacity);
            }
            let poses: Vec<_> = movers.iter().map(|(_, pose)| *pose).collect();
            queue.write_buffer(&self.poses, 0, bytemuck::cast_slice(&poses));
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("visible rigid-motion vectors, no lighting"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &cache.vectors, resolve_target: None,
                    ops: w::Operations {
                        load: if camera_moves { w::LoadOp::Load } else { w::LoadOp::Clear(w::Color::TRANSPARENT) },
                        store: w::StoreOp::Store,
                    },
                })],
                // Depth was written by the real color pass. Equal rejects
                // hidden triangles, including holes in alpha-tested geometry.
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment { view: depth, depth_ops: None, stencil_ops: None }),
                timestamp_writes: None, occlusion_query_set: None,
            });
            pass.set_viewport(gate[0], gate[1], gate[2], gate[3], 0., 1.);
            pass.set_pipeline(&self.rigid);
            pass.set_bind_group(0, &self.uniform_group, &[]);
            pass.set_vertex_buffer(1, self.poses.slice(..));
            for (i, (mesh, _)) in movers.into_iter().enumerate() {
                let index = i as u32;
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                if let Some(textured) = &mesh.textured {
                    for (part, blend) in textured.primitives.iter().zip(&textured.blend_centers) {
                        if blend.is_none() {
                            pass.draw(part.first..part.first + part.count, index..index + 1);
                        }
                    }
                } else {
                    pass.draw(0..mesh.count, index..index + 1);
                }
            }
        }
        self.fullscreen(encoder, &cache.tiles, &self.tile, &cache.tile_group);
        self.fullscreen(encoder, &cache.output_view, &self.gather, &cache.gather_group);
        Some(&cache.output)
    }

    fn fullscreen(&self, encoder: &mut w::CommandEncoder, out: &w::TextureView,
                  pipeline: &w::RenderPipeline, scene: &w::BindGroup) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("single sample velocity blur stages"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: out, resolve_target: None,
                ops: w::Operations { load: w::LoadOp::Clear(w::Color::TRANSPARENT), store: w::StoreOp::Store },
            })],
            depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.uniform_group, &[]);
        pass.set_bind_group(1, scene, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn valid_viewport(size: [u32; 2], gate: [f32; 4], near: f32, far: f32) -> bool {
    gate.into_iter().all(f32::is_finite)
        && near.is_finite() && far.is_finite() && near > 0. && far > near
        && gate[0] >= 0. && gate[1] >= 0. && gate[2] >= 1. && gate[3] >= 1.
        && gate[0] + gate[2] <= size[0] as f32 && gate[1] + gate[3] <= size[1] as f32
}

#[cfg(test)]
#[path = "viewport_velocity_blur_tests.rs"]
mod tests;
