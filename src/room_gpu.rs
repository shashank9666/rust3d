use super::{DiffuseGrid, ProbeSet, SampleOrigins, FINE_BYTES, MAX};
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ProbeUniform {
    low: [f32; 4],
    high: [f32; 4],
    diffuse_sh: [[f32; 4]; 9],
    spatial_sh: DiffuseGrid,
    sample_origins: SampleOrigins,
    visibility: [[u32; 4]; FINE_BYTES / 16],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    count: [u32; 4],
    probes: [ProbeUniform; MAX],
}

const _: () = assert!(std::mem::size_of::<Uniform>() <= 16 * 1024);

pub(crate) struct Gpu {
    uniform: wgpu::Buffer,
    cube: wgpu::TextureView,
    sampler: wgpu::Sampler,
    depth_sampler: wgpu::Sampler,
    active: Option<Arc<ProbeSet>>,
}

impl Gpu {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            uniform: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Room lighting bounds and diffuse SH"),
                contents: bytemuck::bytes_of(&Uniform::zeroed()),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
            cube: make_cube_array(device, 1, 1, 1).create_view(&cube_descriptor()),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Room lighting GGX mip sampling"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            depth_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Nearest static reflection depth"),
                ..Default::default()
            }),
            active: None,
        }
    }

    pub(crate) fn entries() -> [wgpu::BindGroupLayoutEntry; 3] {
        use wgpu::{BindGroupLayoutEntry as E, BindingType as B};
        let add = |binding, ty| E {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        [
            add(
                9,
                B::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniform>() as u64),
                },
            ),
            add(
                10,
                B::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::CubeArray,
                    multisampled: false,
                },
            ),
            add(11, B::Sampler(wgpu::SamplerBindingType::Filtering)),
        ]
    }

    pub(crate) fn has_probes(&self)->bool {self.active.is_some()}

    pub(crate) fn depth_entry() -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding: 16, visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering), count: None,
        }
    }

    pub(crate) fn depth_resource(&self) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Sampler(&self.depth_sampler)
    }

    pub(crate) fn resources(&self) -> [wgpu::BindingResource<'_>; 3] {
        [
            self.uniform.as_entire_binding(),
            wgpu::BindingResource::TextureView(&self.cube),
            wgpu::BindingResource::Sampler(&self.sampler),
        ]
    }

    pub(crate) fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        probes: Option<Arc<ProbeSet>>,
    ) -> bool {
        match (&self.active, &probes) {
            (None, None) => return false,
            (Some(current), Some(next)) if Arc::ptr_eq(current, next) => return false,
            _ => {}
        }
        let mut data = Uniform::zeroed();
        let texture = if let Some(set) = &probes {
            let count = set.probes.len() as u32;
            data.count[0] = count;
            let max_edge = set.probes.iter().map(|p| p.edge()).max().unwrap_or(1);
            let texture = make_cube_array(device, max_edge, count, max_edge.ilog2()+1);
            for (slot, probe) in set.probes.iter().enumerate() {
                let uniforms = &mut data.probes[slot];
                let mode = probe.spatial_mode() as f32;
                if let Some(grid) = &probe.visibility {
                    uniforms.visibility[..grid.len()].copy_from_slice(grid);
                }
                uniforms.low = probe.bounds.min().extend(mode).to_array();
                if let Some(origins) = probe.sample_origins {
                    uniforms.sample_origins = origins;
                }
                // A 32px probe in a 64px array starts at mip 1. Never sample
                // its unused mip 0, including the radial depth query.
                let mip_offset = max_edge.ilog2() - probe.edge().ilog2();
                let reflection_mode = u32::from(probe.reflection_depth) + 2*mip_offset;
                uniforms.high = probe.bounds.max().extend(reflection_mode as f32).to_array();
                uniforms.diffuse_sh = probe.sh;
                if let Some(grid) = &probe.spatial {
                    uniforms.spatial_sh = **grid;
                }
                for (i, (edge, rgba)) in probe.mips.iter().enumerate() {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &texture,
                            mip_level: i as u32 + mip_offset,
                            origin: wgpu::Origin3d {
                                x: 0,
                                y: 0,
                                z: slot as u32 * 6,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        bytemuck::cast_slice(rgba),
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(edge * 8),
                            rows_per_image: Some(*edge),
                        },
                        wgpu::Extent3d {
                            width: *edge,
                            height: *edge,
                            depth_or_array_layers: 6,
                        },
                    );
                }
            }
            texture
        } else {
            make_cube_array(device, 1, 1, 1)
        };
        self.cube = texture.create_view(&cube_descriptor());
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&data));
        self.active = probes;
        true
    }
}

fn cube_descriptor() -> wgpu::TextureViewDescriptor<'static> {
    wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::CubeArray),
        label: Some("Room lighting cube array"),
        ..Default::default()
    }
}

fn make_cube_array(device: &wgpu::Device, edge: u32, count: u32, mips: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Static room reflections"),
        size: wgpu::Extent3d {
            width: edge,
            height: edge,
            depth_or_array_layers: count * 6,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
