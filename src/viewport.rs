//! Native GPU viewport. The editor presents a registered texture without a CPU readback.
use crate::mesh::{Mesh, Vertex};
use bytemuck::{Pod, Zeroable};
use eframe::egui::{TextureId, Vec2};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const FOV: f32 = std::f32::consts::FRAC_PI_4;
const MESH_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
];

#[derive(Clone, Copy, Debug)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}
impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 0.5, 0.0),
            distance: 6.5,
            yaw: 0.76,
            pitch: 0.42,
        }
    }
}
impl OrbitCamera {
    fn offset_direction(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(sy * cp, sp, cy * cp)
    }

    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw = (self.yaw - delta.x * 0.009).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + delta.y * 0.009).clamp(-1.54, 1.54);
    }

    pub fn pan(&mut self, delta: Vec2, height: f32) {
        let direction = self.offset_direction();
        let side = Vec3::Y.cross(direction).normalize();
        let up = direction.cross(side);
        let units = 2.0 * self.distance * (FOV * 0.5).tan() / height.max(1.0);
        self.target += units * (-delta.x * side + delta.y * up);
    }

    pub fn zoom(&mut self, scroll_delta: f32) {
        self.distance = (self.distance * (-scroll_delta * 0.0025).exp()).clamp(0.01, 1.0e7);
    }

    pub fn frame(&mut self, center: Vec3, radius: f32) {
        self.target = center;
        self.distance = (radius.max(0.005) * 3.7).clamp(0.01, 1.0e7);
    }

    fn matrix(self, aspect: f32) -> Mat4 {
        let eye = self.target + self.distance * self.offset_direction();
        let view = Mat4::look_at_rh(eye, self.target, Vec3::Y);
        let near = (self.distance / 2500.0).max(0.0001);
        let far = (self.distance * 50.0).max(100.0);
        Mat4::perspective_rh(FOV, aspect, near, far) * view
    }
}

pub struct GpuMesh {
    vertices: wgpu::Buffer,
    count: u32,
}

pub struct Instance<'a> {
    pub mesh: &'a GpuMesh,
    pub transform: Mat4,
    pub selected: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceData {
    transform: [[f32; 4]; 4],
    selection: [f32; 4],
}
impl InstanceData {
    fn new(transform: Mat4, selected: bool) -> Self {
        Self {
            transform: transform.to_cols_array_2d(),
            selection: [u32::from(selected) as f32, 0.0, 0.0, 0.0],
        }
    }
}

struct Target {
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    size: [u32; 2],
}
impl Target {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let size_3d = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let desc = wgpu::TextureDescriptor {
            label: Some("viewport color"),
            size: size_3d,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        };
        let color = device.create_texture(&desc);
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport depth"),
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            ..desc
        });
        Self {
            color_view: color.create_view(&Default::default()),
            depth_view: depth.create_view(&Default::default()),
            _color: color,
            _depth: depth,
            size,
        }
    }
}

pub struct Viewport {
    state: egui_wgpu::RenderState,
    meshes: wgpu::RenderPipeline,
    unlit_meshes: wgpu::RenderPipeline,
    pub unlit: bool,
    grid: wgpu::RenderPipeline,
    grid_buffer: GpuMesh,
    camera: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    instance_buffer: wgpu::Buffer,
    instances_allocated: usize,
    target: Target,
    texture: TextureId,
}

impl Viewport {
    pub fn new(state: &egui_wgpu::RenderState) -> Self {
        let device = &state.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport.wgsl").into()),
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport camera"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport camera"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport pipeline layout"),
            bind_group_layouts: &[&camera_layout],
            push_constant_ranges: &[],
        });
        let pipeline = |label, topology, fragment, writes_depth| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[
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
                    ],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: writes_depth,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let target = Target::new(device, [1, 1]);
        let texture = state.renderer.write().register_native_texture(
            device,
            &target.color_view,
            wgpu::FilterMode::Linear,
        );
        Self {
            state: state.clone(),
            meshes: pipeline(
                "viewport mesh",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh",
                true,
            ),
            unlit_meshes: pipeline(
                "viewport unlit mesh",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_unlit",
                true,
            ),
            unlit: false,
            grid: pipeline(
                "viewport grid",
                wgpu::PrimitiveTopology::LineList,
                "grid",
                false,
            ),
            grid_buffer: upload_vertices(device, &floor_grid(), "viewport grid"),
            camera,
            camera_group,
            instance_buffer: make_instance_buffer(device, 32),
            instances_allocated: 32,
            target,
            texture,
        }
    }

    pub fn upload(&self, mesh: &Mesh) -> GpuMesh {
        upload_vertices(&self.state.device, &mesh.vertices, &mesh.name)
    }

    pub fn draw(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
    ) -> TextureId {
        let device = &self.state.device;
        let queue = &self.state.queue;
        let size = limit_size(size, device.limits().max_texture_dimension_2d.min(2048));
        if size != self.target.size {
            let target = Target::new(device, size);
            self.state
                .renderer
                .write()
                .update_egui_texture_from_wgpu_texture(
                    device,
                    &target.color_view,
                    wgpu::FilterMode::Linear,
                    self.texture,
                );
            self.target = target;
        }

        let payload: Vec<_> = std::iter::once(InstanceData::new(Mat4::IDENTITY, false))
            .chain(
                instances
                    .iter()
                    .map(|item| InstanceData::new(item.transform, item.selected)),
            )
            .collect();
        if payload.len() > self.instances_allocated {
            self.instances_allocated = payload.len().next_power_of_two();
            self.instance_buffer = make_instance_buffer(device, self.instances_allocated);
        }
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&payload));
        queue.write_buffer(
            &self.camera,
            0,
            bytemuck::bytes_of(
                &camera
                    .matrix(size[0] as f32 / size[1] as f32)
                    .to_cols_array_2d(),
            ),
        );

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("viewport passes"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewport scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.017,
                            g: 0.023,
                            b: 0.034,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));

            pass.set_pipeline(if self.unlit {
                &self.unlit_meshes
            } else {
                &self.meshes
            });
            for (index, item) in instances.iter().enumerate() {
                if item.mesh.count == 0 {
                    continue;
                }
                let instance_id = index as u32 + 1;
                pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
                pass.draw(0..item.mesh.count, instance_id..instance_id + 1);
            }
            pass.set_pipeline(&self.grid);
            pass.set_vertex_buffer(0, self.grid_buffer.vertices.slice(..));
            pass.draw(0..self.grid_buffer.count, 0..1);
        }
        queue.submit([encoder.finish()]);
        self.texture
    }
}

impl Drop for Viewport {
    fn drop(&mut self) {
        self.state.renderer.write().free_texture(&self.texture);
    }
}

fn limit_size([width, height]: [u32; 2], limit: u32) -> [u32; 2] {
    let scale = (limit as f64 / width.max(height).max(1) as f64).min(1.0);
    [width, height].map(|v| ((f64::from(v) * scale).round() as u32).max(1))
}

fn make_instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("viewport instances"),
        size: (count * std::mem::size_of::<InstanceData>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn upload_vertices(device: &wgpu::Device, vertices: &[Vertex], label: &str) -> GpuMesh {
    let fallback = Vertex::zeroed();
    let data = if vertices.is_empty() {
        std::slice::from_ref(&fallback)
    } else {
        vertices
    };
    GpuMesh {
        vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::VERTEX,
        }),
        count: vertices.len() as u32,
    }
}

fn floor_grid() -> Vec<Vertex> {
    const LIMIT: i32 = 24;
    let grid = [0.044, 0.055, 0.075];
    let major = [0.075, 0.097, 0.135];
    let mut result = Vec::new();
    let mut line = |p, q, color| {
        result.extend([p, q].map(|position| Vertex {
            position,
            normal: [0.0, 1.0, 0.0],
            color,
        }));
    };
    let low = -LIMIT as f32;
    let high = LIMIT as f32;
    for i in -LIMIT..=LIMIT {
        let color = if i % 5 == 0 { major } else { grid };
        let c = i as f32;
        line(
            [c, 0.0, low],
            [c, 0.0, high],
            if i == 0 { [0.07, 0.22, 0.42] } else { color },
        );
        line(
            [low, 0.0, c],
            [high, 0.0, c],
            if i == 0 { [0.38, 0.08, 0.09] } else { color },
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_pan_and_frame_keep_camera_in_valid_range() {
        let mut camera = OrbitCamera::default();
        camera.frame(Vec3::new(12.0, 2.0, -4.0), 4.0);
        let origin = camera.matrix(1.5).project_point3(camera.target);
        assert!(origin.truncate().length() < 1.0e-5);
        assert!((0.0..=1.0).contains(&origin.z));
        let previous = camera.target;
        camera.pan(Vec2::new(25.0, 15.0), 720.0);
        assert_ne!(previous, camera.target);
        camera.orbit(Vec2::new(1000.0, 1000.0));
        assert!((0.0..std::f32::consts::TAU).contains(&camera.yaw));
        assert!(camera.matrix(1.0).is_finite());
        let distance = camera.distance;
        camera.zoom(120.0);
        assert!(camera.distance < distance);
        assert_eq!(limit_size([3840, 2160], 2048), [2048, 1152]);
    }

    #[test]
    #[ignore = "requires a wgpu adapter; run with --ignored to exercise native viewport pixels"]
    fn offscreen_viewport_renders_near_mesh_in_front() {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("wgpu adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
                .expect("wgpu device");
        let state = egui_wgpu::RenderState {
            adapter,
            available_adapters: Vec::new(),
            renderer: std::sync::Arc::new(eframe::egui::mutex::RwLock::new(
                egui_wgpu::Renderer::new(&device, FORMAT, None, 1, false),
            )),
            device,
            queue,
            target_format: FORMAT,
        };
        let mut viewport = Viewport::new(&state);
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        let mesh = |color| Mesh {
            name: "depth fixture".to_owned(),
            vertices: [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]]
                .into_iter()
                .map(|position| Vertex {
                    position,
                    normal: [0.0, 0.0, 1.0],
                    color,
                })
                .collect(),
        };
        let red = viewport.upload(&mesh([1.0, 0.0, 0.0]));
        let green = viewport.upload(&mesh([0.0, 1.0, 0.0]));
        let draw_scene = |viewport: &mut Viewport| {
            viewport.draw(
                [64, 64],
                &camera,
                &[
                    Instance {
                        mesh: &red,
                        transform: Mat4::from_translation(Vec3::Z),
                        selected: false,
                    },
                    Instance {
                        mesh: &green,
                        transform: Mat4::IDENTITY,
                        selected: false,
                    },
                ],
            )
        };
        let sample = |viewport: &mut Viewport| -> [u8; 4] {
            let tex_id = draw_scene(viewport);
            assert!(state.renderer.read().texture(&tex_id).is_some());
            let data = state.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("viewport test readback"),
                size: 64 * 64 * 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = state.device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &viewport.target._color,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &data,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(64),
                    },
                },
                wgpu::Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 1,
                },
            );
            state.queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            let slice = data.slice(..);
            slice.map_async(wgpu::MapMode::Read, move |result| {
                tx.send(result).unwrap();
            });
            let _ = state.device.poll(wgpu::Maintain::Wait);
            rx.recv().unwrap().unwrap();
            let readback = slice.get_mapped_range();
            let offset = (32 * 64 + 32) * 4;
            readback[offset..offset + 4].try_into().unwrap()
        };
        let pixel = sample(&mut viewport);
        assert!(
            pixel[0] > 100 && pixel[1] < 20 && pixel[2] < 20,
            "expected red foreground; got {pixel:?}"
        );
        viewport.unlit = true;
        let unlit = sample(&mut viewport);
        assert_eq!(unlit, [255, 0, 0, 255]);
        assert!(unlit[0] > pixel[0], "Unlit should bypass the lighting term");
    }
}
