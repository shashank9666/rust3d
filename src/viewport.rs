//! Native GPU viewport. The editor presents a registered texture without a CPU readback.
use crate::mesh::{ImportedImage, Material, Mesh, Primitive, TexCoords, TextureMap, Vertex, Wrap};
use bytemuck::{Pod, Zeroable};
use eframe::egui::{TextureId, Vec2};
use glam::{Mat4, Vec3};
use std::sync::atomic::{AtomicU64, Ordering};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const FOV: f32 = std::f32::consts::FRAC_PI_4;
const MESH_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
];

const UV_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![8 => Float32x2, 9 => Float32x2, 10 => Float32x2];

/// Perspective orbit or one of the six cardinal, world-aligned editor views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projection {
    #[default]
    Perspective,
    Top,
    Bottom,
    Left,
    Right,
    Front,
    Back,
}

impl Projection {
    pub fn is_orthographic(self) -> bool {
        self != Self::Perspective
    }

    // Back and up vectors, followed by the normal coordinate of the grid plane.
    fn cardinal(self) -> Option<(Vec3, Vec3, f32)> {
        Some(match self {
            Self::Perspective => return None,
            Self::Top => (Vec3::Y, -Vec3::Z, 1.0),
            Self::Bottom => (-Vec3::Y, Vec3::Z, 1.0),
            Self::Left => (-Vec3::X, Vec3::Y, 0.0),
            Self::Right => (Vec3::X, Vec3::Y, 0.0),
            Self::Front => (Vec3::Z, Vec3::Y, 2.0),
            Self::Back => (-Vec3::Z, Vec3::Y, 2.0),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewConfig {
    pub projection: Projection,
    pub fov_deg: f32,
    /// View-space camera distance to the visible interval; None is automatic.
    pub near_clip: Option<f32>,
    pub far_clip: Option<f32>,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            projection: Projection::Perspective,
            fov_deg: 45.,
            near_clip: None,
            far_clip: None,
        }
    }
}

struct ViewBasis {
    eye: Vec3,
    back: Vec3,
    right: Vec3,
    up: Vec3,
    near: f32,
    far: f32,
    vertical_half: f32,
    grid_normal: f32,
}

impl ViewBasis {
    fn view_projection(&self, aspect: f32, config: ViewConfig) -> Mat4 {
        let view = Mat4::look_to_rh(self.eye, -self.back, self.up);
        let projection = if config.projection.is_orthographic() {
            let half_x = self.vertical_half * aspect;
            Mat4::orthographic_rh(
                -half_x,
                half_x,
                -self.vertical_half,
                self.vertical_half,
                self.near,
                self.far,
            )
        } else {
            Mat4::perspective_rh(sane_fov(config.fov_deg), aspect, self.near, self.far)
        };
        projection * view
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub fn outdoor() -> Self {
        Self {
            target: Vec3::new(2.3, 1.6, -52.0),
            distance: 48.0,
            yaw: 0.11,
            pitch: 0.448,
        }
    }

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
        self.pan_for(delta, height, ViewConfig::default());
    }

    pub fn pan_for(&mut self, delta: Vec2, height: f32, config: ViewConfig) {
        let basis = self.basis(config);
        let units = 2.0
            * basis.vertical_half
            * if config.projection.is_orthographic() {
                1.0
            } else {
                self.distance
            }
            / height.max(1.0);
        self.target += units * (-delta.x * basis.right + delta.y * basis.up);
    }

    pub fn zoom(&mut self, scroll_delta: f32) {
        self.distance = (self.distance * (-scroll_delta * 0.0025).exp()).clamp(0.01, 1.0e7);
    }

    pub fn frame(&mut self, center: Vec3, radius: f32) {
        self.target = center;
        self.distance = (radius.max(0.005) * 3.7).clamp(0.01, 1.0e7);
    }

    pub(crate) fn matrix(self, aspect: f32) -> Mat4 {
        self.matrix_with_fov(aspect, 45.0)
    }

    pub(crate) fn matrix_with_fov(self, aspect: f32, fov_deg: f32) -> Mat4 {
        self.matrix_for(
            aspect,
            ViewConfig {
                fov_deg,
                ..ViewConfig::default()
            },
        )
    }

    pub fn matrix_for(self, aspect: f32, config: ViewConfig) -> Mat4 {
        self.basis(config)
            .view_projection(aspect.max(0.0001), config)
    }

    /// Cast from a viewport NDC coordinate, with x right and y up.
    /// Perspective rays start at the camera; orthographic rays start on its
    /// image plane with parallel directions and per-pixel origins.
    pub fn ray_for(self, aspect: f32, ndc: glam::Vec2, config: ViewConfig) -> (Vec3, Vec3) {
        let basis = self.basis(config);
        let spatial =
            (basis.right * (ndc.x * aspect.max(0.0001)) + basis.up * ndc.y) * basis.vertical_half;
        if config.projection.is_orthographic() {
            (basis.eye + spatial, -basis.back)
        } else {
            (basis.eye, (spatial - basis.back).normalize())
        }
    }

    fn basis(self, config: ViewConfig) -> ViewBasis {
        let manual_near = config
            .near_clip
            .filter(|n| n.is_finite() && (0.0001..=10_000_000.).contains(n));
        let manual_far = config
            .far_clip
            .filter(|f| f.is_finite() && (0.001..=10_000_000.).contains(f));
        if let Some((back, up, grid_normal)) = config.projection.cardinal() {
            // Camera depth is independent of orthographic zoom. With manual clip
            // limits put the orbit focus midway through the visible interval.
            let default_depth = (self.distance * 3.).max(128.);
            let near = manual_near.unwrap_or(0.01);
            let far = manual_far
                .unwrap_or((2.0 * default_depth).max(near + 256.))
                .max(near + (near * 0.000001).max(0.001));
            let distance = if manual_near.is_some() || manual_far.is_some() {
                near + (far - near) * 0.5
            } else {
                default_depth
            };
            ViewBasis {
                eye: self.target + back * distance,
                back,
                right: up.cross(back),
                up,
                near,
                far,
                vertical_half: self.distance.max(0.01) * (FOV * 0.5).tan(),
                grid_normal,
            }
        } else {
            let back = self.offset_direction();
            let right = Vec3::Y.cross(back).normalize();
            let near = manual_near.unwrap_or((self.distance / 2500.0).max(0.0001));
            let far = manual_far
                .unwrap_or((self.distance * 50.0).max(100.0))
                .max(near + (near * 0.000001).max(0.001));
            ViewBasis {
                eye: self.target + self.distance * back,
                back,
                right,
                up: back.cross(right),
                near,
                far,
                vertical_half: (sane_fov(config.fov_deg) * 0.5).tan(),
                grid_normal: 1.0,
            }
        }
    }
}

#[derive(Clone)]
pub struct GpuMesh {
    id: u64,
    shadow_geometry_key: u64,
    surface: f32,
    vertices: wgpu::Buffer,
    count: u32,
    textured: Option<TexturedMesh>,
}

#[derive(Clone)]
struct TexturedMesh {
    uv: wgpu::Buffer,
    primitives: Vec<Primitive>,
    materials: Vec<wgpu::BindGroup>,
}

struct MaterialResources {
    layout: wgpu::BindGroupLayout,
    white: wgpu::TextureView,
    flat_normal: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialData {
    base: [f32; 4],
    params: [f32; 4], // metallic, roughness, normal scale, has normal map
    flags: [f32; 4],  // alpha cutoff (negative when off), unlit, reserved
}

impl MaterialResources {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let pairs = (0..3).flat_map(|i| {
            [
                wgpu::BindGroupLayoutEntry {
                    binding: i * 2 + 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: i * 2 + 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ]
        });
        let entries: Vec<_> = std::iter::once(wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<MaterialData>() as u64),
            },
            count: None,
        })
        .chain(pairs)
        .collect();
        Self {
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("mesh material layout"),
                entries: &entries,
            }),
            white: texture_view(device, queue, "neutral white", 1, 1, &[255; 4], false),
            flat_normal: texture_view(
                device,
                queue,
                "neutral normal",
                1,
                1,
                &[128, 128, 255, 255],
                false,
            ),
            sampler: device.create_sampler(&Default::default()),
        }
    }

    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &Mesh,
    ) -> Option<TexturedMesh> {
        if mesh.primitives.is_empty()
            || mesh.materials.is_empty()
            || mesh.uvs.len() != mesh.vertices.len()
        {
            return None;
        }
        let uv = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh UVs"),
            contents: bytemuck::cast_slice(&mesh.uvs),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut textures = std::collections::HashMap::new();
        let materials = mesh
            .materials
            .iter()
            .map(|mat| self.bind_material(device, queue, mat, &mut textures))
            .collect();
        Some(TexturedMesh {
            uv,
            primitives: mesh.primitives.clone(),
            materials,
        })
    }

    fn bind_material(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mat: &Material,
        textures: &mut std::collections::HashMap<(*const ImportedImage, bool), wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let upload_map = |map: Option<&TextureMap>,
                          srgb,
                          fallback: &wgpu::TextureView,
                          textures: &mut std::collections::HashMap<
            (*const ImportedImage, bool),
            wgpu::TextureView,
        >| {
            if let Some(map) = map {
                let key = (std::sync::Arc::as_ptr(&map.image), srgb);
                let dim_limit = device.limits().max_texture_dimension_2d;
                if map.image.width <= dim_limit && map.image.height <= dim_limit {
                    let image = &map.image;
                    let view = textures
                        .entry(key)
                        .or_insert_with(|| {
                            texture_view(
                                device,
                                queue,
                                &image.name,
                                image.width,
                                image.height,
                                &image.rgba,
                                srgb,
                            )
                        })
                        .clone();
                    let address = |wrap| match wrap {
                        Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
                        Wrap::Repeat => wgpu::AddressMode::Repeat,
                        Wrap::Mirror => wgpu::AddressMode::MirrorRepeat,
                    };
                    let filter = |linear| {
                        if linear {
                            wgpu::FilterMode::Linear
                        } else {
                            wgpu::FilterMode::Nearest
                        }
                    };
                    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                        address_mode_u: address(map.wrap_u),
                        address_mode_v: address(map.wrap_v),
                        min_filter: filter(map.min_linear),
                        mag_filter: filter(map.mag_linear),
                        ..Default::default()
                    });
                    return (view, sampler, true);
                }
            }
            (fallback.clone(), self.sampler.clone(), false)
        };
        let (base, base_sampler, _) =
            upload_map(mat.base_color_texture.as_ref(), true, &self.white, textures);
        let (mr, mr_sampler, _) = upload_map(
            mat.metal_rough_texture.as_ref(),
            false,
            &self.white,
            textures,
        );
        let (normal, normal_sampler, has_normal) = upload_map(
            mat.normal_texture.as_ref(),
            false,
            &self.flat_normal,
            textures,
        );
        let params = MaterialData {
            base: mat.base_color,
            params: [
                mat.metallic,
                mat.roughness,
                mat.normal_scale,
                f32::from(u8::from(has_normal)),
            ],
            flags: [
                mat.alpha_cutoff.unwrap_or(-1.),
                f32::from(u8::from(mat.unlit)),
                0.,
                0.,
            ],
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&mat.name),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&base),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&base_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&mr),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(&mr_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&normal),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(&normal_sampler),
            },
        ];
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(&mat.name),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

fn texture_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    srgb: bool,
) -> wgpu::TextureView {
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if srgb {
                FORMAT
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba,
    );
    texture.create_view(&Default::default())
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

fn sane_fov(degrees: f32) -> f32 {
    if degrees.is_finite() {
        degrees.clamp(5.0, 170.0).to_radians()
    } else {
        FOV
    }
}

const MAX_PREVIEW_LIGHTS: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct PreviewLight {
    position_kind: [f32; 4],
    direction_range: [f32; 4],
    color_power: [f32; 4],
    shape: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct SceneEffects {
    // Light count, any authored light flag, fog height, fog falloff.
    control: [f32; 4],
    sky_ambient: [f32; 4],
    fog: [f32; 4],
    atmosphere: [f32; 4],
    lights: [PreviewLight; MAX_PREVIEW_LIGHTS],
}

impl SceneEffects {
    fn from_actors<'a>(
        actors: impl IntoIterator<Item = (&'a crate::project::SceneActor, Mat4)>,
    ) -> Self {
        use crate::project::SceneActor;
        let mut result = Self::zeroed();
        let mut fog_seen = false;
        let mut atmosphere_seen = false;
        for (actor, transform) in actors {
            if !transform.is_finite() {
                continue;
            }
            let origin = transform.w_axis.truncate();
            let (kind, settings) = match actor {
                SceneActor::DirectionalLight(light) => (1.0, light),
                SceneActor::PointLight(light) => (2.0, light),
                SceneActor::SpotLight(light) => (3.0, light),
                SceneActor::RectLight(light) => (4.0, light),
                SceneActor::SkyLight(light) => {
                    result.control[1] = 1.;
                    for (channel, color) in result.sky_ambient.iter_mut().zip(light.color) {
                        *channel = (*channel + color * light.intensity).clamp(0.0, 64.0);
                    }
                    continue;
                }
                SceneActor::HeightFog(fog) if !fog_seen => {
                    result.control[2] = origin.y;
                    result.control[3] = fog.falloff.clamp(0.0, 10.0);
                    result.fog = [
                        fog.color[0],
                        fog.color[1],
                        fog.color[2],
                        fog.density.max(0.0),
                    ];
                    fog_seen = true;
                    continue;
                }
                SceneActor::SkyAtmosphere(atmosphere) if !atmosphere_seen => {
                    result.atmosphere = [
                        atmosphere.color[0],
                        atmosphere.color[1],
                        atmosphere.color[2],
                        atmosphere.strength.max(0.0),
                    ];
                    atmosphere_seen = true;
                    continue;
                }
                _ => continue,
            };
            result.control[1] = 1.0;
            let index = result.control[0] as usize;
            if index >= MAX_PREVIEW_LIGHTS {
                continue;
            }
            let direction = transform.transform_vector3(-Vec3::Z).normalize_or_zero();
            let direction = if direction == Vec3::ZERO {
                -Vec3::Z
            } else {
                direction
            };
            let scale = transform.x_axis.truncate().length();
            result.control[0] += 1.0;
            result.lights[index] = PreviewLight {
                position_kind: origin.extend(kind).to_array(),
                direction_range: direction.extend(settings.range.max(0.01)).to_array(),
                color_power: [
                    settings.color[0],
                    settings.color[1],
                    settings.color[2],
                    settings.intensity.clamp(0.0, 10_000.0),
                ],
                shape: [
                    settings.cone_deg.clamp(1.0, 89.5).to_radians().cos(),
                    (settings.width * scale).max(0.01),
                    (settings.height * scale).max(0.01),
                    0.0,
                ],
            };
        }
        result
    }
}

pub struct Viewport {
    state: egui_wgpu::RenderState,
    meshes: wgpu::RenderPipeline,
    unlit_meshes: wgpu::RenderPipeline,
    textured_meshes: wgpu::RenderPipeline,
    textured_unlit: wgpu::RenderPipeline,
    materials: MaterialResources,
    pub unlit: bool,
    pub outdoor: bool,
    pub fov_deg: f32,
    pub projection: Projection,
    pub near_clip: Option<f32>,
    pub far_clip: Option<f32>,
    pub exposure_ev: f32,
    sky: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    pub show_grid: bool,
    pub grid_step: f32,
    camera: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    scene_buffer: wgpu::Buffer,
    shadow_buffer: wgpu::Buffer,
    shadow_texture: wgpu::Texture,
    baked_shadow: Option<std::sync::Arc<crate::light_bake::Shadow>>,
    scene_effects: SceneEffects,
    last_scene_effects: Option<SceneEffects>,
    instance_buffer: wgpu::Buffer,
    instances_allocated: usize,
    target: Target,
    texture: Option<TextureId>,
    last_view: Option<(OrbitCamera, bool, bool, bool, f32, ViewConfig, f32)>,
    last_instances: Vec<(u64, Mat4, bool)>,
    #[cfg(test)]
    pub render_passes: usize,
}

impl Viewport {
    pub fn new(state: &egui_wgpu::RenderState) -> Self {
        Self::with_target(state, true)
    }

    pub(crate) fn new_capture(state: &egui_wgpu::RenderState) -> Self {
        Self::with_target(state, false)
    }

    pub(crate) fn render_state(&self) -> egui_wgpu::RenderState {
        self.state.clone()
    }

    fn with_target(state: &egui_wgpu::RenderState, display: bool) -> Self {
        let device = &state.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport.wgsl").into()),
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport camera"),
            size: 144,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let scene_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport authored lighting and effects"),
            size: std::mem::size_of::<SceneEffects>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("baked directional shadow"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let edge = crate::light_bake::SIZE;
        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("baked directional depth atlas"),
            size: wgpu::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&Default::default());
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport camera layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(144),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<SceneEffects>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(80),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport camera and effects"),
            layout: &camera_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: scene_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: shadow_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport pipeline layout"),
            bind_group_layouts: &[&camera_layout],
            push_constant_ranges: &[],
        });
        let materials = MaterialResources::new(device, &state.queue);
        let textured_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("textured viewport pipeline layout"),
            bind_group_layouts: &[&camera_layout, &materials.layout],
            push_constant_ranges: &[],
        });
        let pipeline = |label, topology, fragment, writes_depth, sky, textured| {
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
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(if textured { &textured_layout } else { &layout }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if sky || grid {
                        "sky_vs"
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
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: grid.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
        };
        let target = Target::new(device, [1, 1]);
        let texture = display.then(|| {
            state.renderer.write().register_native_texture(
                device,
                &target.color_view,
                wgpu::FilterMode::Linear,
            )
        });
        Self {
            state: state.clone(),
            meshes: pipeline(
                "viewport meshes",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh",
                true,
                false,
                false,
            ),
            unlit_meshes: pipeline(
                "viewport unlit meshes",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_unlit",
                true,
                false,
                false,
            ),
            textured_meshes: pipeline(
                "viewport materials",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_textured",
                true,
                false,
                true,
            ),
            textured_unlit: pipeline(
                "viewport unlit materials",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_textured_unlit",
                true,
                false,
                true,
            ),
            sky: pipeline(
                "viewport sky",
                wgpu::PrimitiveTopology::TriangleList,
                "sky_fs",
                false,
                true,
                false,
            ),
            grid: pipeline(
                "viewport grid",
                wgpu::PrimitiveTopology::TriangleList,
                "grid_fs",
                false,
                false,
                false,
            ),
            unlit: false,
            outdoor: false,
            fov_deg: 45.0,
            projection: Projection::Perspective,
            near_clip: None,
            far_clip: None,
            exposure_ev: 0.0,
            materials,
            show_grid: true,
            grid_step: 10.,
            camera,
            camera_group,
            scene_buffer,
            shadow_buffer,
            shadow_texture,
            baked_shadow: None,
            scene_effects: SceneEffects::zeroed(),
            last_scene_effects: None,
            instance_buffer: make_instance_buffer(device, 32),
            instances_allocated: 32,
            target,
            texture,
            last_view: None,
            last_instances: Vec::new(),
            #[cfg(test)]
            render_passes: 0,
        }
    }

    pub fn upload(&self, mesh: &Mesh) -> GpuMesh {
        let mut gpu = upload_vertices(&self.state.device, &mesh.vertices, &mesh.name);
        gpu.textured = self
            .materials
            .upload(&self.state.device, &self.state.queue, mesh);
        gpu
    }

    /// Upload only changed vertices, retaining texture maps, material slots and UVs.
    /// Asset mode variants preserve vertex count and ordering.
    pub(crate) fn upload_variant(
        &self,
        original: &GpuMesh,
        vertices: &[Vertex],
        name: &str,
    ) -> GpuMesh {
        debug_assert_eq!(original.count as usize, vertices.len());
        let mut variant = upload_vertices(&self.state.device, vertices, name);
        variant.surface = original.surface;
        variant.textured = original.textured.clone();
        variant
    }

    pub fn upload_landscape(&self, mesh: &Mesh, stage: bool) -> GpuMesh {
        let mut gpu = self.upload(mesh);
        gpu.surface = if stage { 2.0 } else { 1.0 };
        gpu
    }

    /// Update lighting with the evaluated world transforms of visible scene actors.
    pub fn set_scene_effects<'a>(
        &mut self,
        actors: impl IntoIterator<Item = (&'a crate::project::SceneActor, Mat4)>,
    ) {
        self.scene_effects = SceneEffects::from_actors(actors);
    }

    /// CPU bake data is uploaded only when the active bake changes, not every frame.
    pub(crate) fn set_baked_shadow(
        &mut self,
        next: Option<std::sync::Arc<crate::light_bake::Shadow>>,
    ) {
        if match (&self.baked_shadow, &next) {
            (None, None) => true,
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        } {
            return;
        }
        let mut uniforms = [[0f32; 4]; 5];
        if let Some(shadow) = &next {
            uniforms[..4].copy_from_slice(&shadow.matrix.to_cols_array_2d());
            uniforms[4][0] = (shadow.light_slot + 1) as f32;
            let edge = crate::light_bake::SIZE;
            self.state.queue.write_texture(
                self.shadow_texture.as_image_copy(),
                bytemuck::cast_slice(&shadow.depth),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(edge * 4),
                    rows_per_image: Some(edge),
                },
                wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.state
            .queue
            .write_buffer(&self.shadow_buffer, 0, bytemuck::cast_slice(&uniforms));
        self.baked_shadow = next;
        self.last_view = None;
    }

    pub(crate) fn shadow_geometry_key(mesh: &GpuMesh) -> u64 {
        mesh.shadow_geometry_key
    }

    pub fn view_config(&self) -> ViewConfig {
        ViewConfig {
            projection: self.projection,
            fov_deg: self.fov_deg,
            near_clip: self.near_clip,
            far_clip: self.far_clip,
        }
    }

    pub fn draw(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
    ) -> TextureId {
        self.render(size, camera, instances);
        self.texture.expect("display viewport has an egui texture")
    }

    pub(crate) fn render(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
    ) {
        let device = &self.state.device;
        let queue = &self.state.queue;
        let size = limit_size(size, device.limits().max_texture_dimension_2d.min(2048));
        let config = self.view_config();
        let exposure = if self.exposure_ev.is_finite() {
            self.exposure_ev.clamp(-12.0, 12.0).exp2()
        } else {
            1.0
        };
        let view = (
            *camera,
            self.unlit,
            self.outdoor,
            self.show_grid,
            self.grid_step,
            config,
            exposure,
        );
        if size == self.target.size
            && self.last_view == Some(view)
            && self.last_scene_effects == Some(self.scene_effects)
            && self
                .last_instances
                .iter()
                .copied()
                .eq(instances.iter().map(instance_key))
        {
            return;
        }
        if size != self.target.size {
            let target = Target::new(device, size);
            if let Some(texture) = self.texture {
                self.state
                    .renderer
                    .write()
                    .update_egui_texture_from_wgpu_texture(
                        device,
                        &target.color_view,
                        wgpu::FilterMode::Linear,
                        texture,
                    );
            }
            self.target = target;
        }

        let payload: Vec<_> = std::iter::once(InstanceData::new(Mat4::IDENTITY, false))
            .chain(instances.iter().map(|item| {
                let mut data = InstanceData::new(item.transform, item.selected);
                data.selection[1] = item.mesh.surface;
                data
            }))
            .collect();
        if payload.len() > self.instances_allocated {
            self.instances_allocated = payload.len().next_power_of_two();
            self.instance_buffer = make_instance_buffer(device, self.instances_allocated);
        }
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&payload));
        let aspect = size[0] as f32 / size[1] as f32;
        let basis = camera.basis(config);
        let ortho = config.projection.is_orthographic();
        let vp = basis.view_projection(aspect, config).to_cols_array_2d();
        let values = [
            vp[0],
            vp[1],
            vp[2],
            vp[3],
            basis.eye.extend(1.0).to_array(),
            (basis.right * aspect * basis.vertical_half)
                .extend(self.grid_step)
                .to_array(),
            (basis.up * basis.vertical_half).extend(0.).to_array(),
            (-basis.back).extend(camera.distance).to_array(),
            [u32::from(ortho) as f32, basis.grid_normal, exposure, 0.0],
        ];
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&values));
        if self.last_scene_effects != Some(self.scene_effects) {
            queue.write_buffer(
                &self.scene_buffer,
                0,
                bytemuck::bytes_of(&self.scene_effects),
            );
        }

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
            if !ortho && (self.outdoor || self.scene_effects.atmosphere[3] > 0.0) {
                pass.set_pipeline(&self.sky);
                pass.draw(0..3, 0..1);
            }
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));

            for (index, item) in instances.iter().enumerate() {
                if item.mesh.count == 0 {
                    continue;
                }
                let instance_id = index as u32 + 1;
                pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
                if let Some(mesh) = &item.mesh.textured {
                    pass.set_pipeline(if self.unlit {
                        &self.textured_unlit
                    } else {
                        &self.textured_meshes
                    });
                    pass.set_vertex_buffer(2, mesh.uv.slice(..));
                    for prim in &mesh.primitives {
                        if let Some(material) = mesh.materials.get(prim.material) {
                            pass.set_bind_group(1, material, &[]);
                            pass.draw(
                                prim.first..prim.first + prim.count,
                                instance_id..instance_id + 1,
                            );
                        }
                    }
                } else {
                    pass.set_pipeline(if self.unlit {
                        &self.unlit_meshes
                    } else {
                        &self.meshes
                    });
                    pass.draw(0..item.mesh.count, instance_id..instance_id + 1);
                }
            }
            if self.show_grid {
                pass.set_pipeline(&self.grid);
                pass.draw(0..3, 0..1);
            }
        }
        queue.submit([encoder.finish()]);
        self.last_view = Some(view);
        self.last_scene_effects = Some(self.scene_effects);
        self.last_instances.clear();
        self.last_instances
            .extend(instances.iter().map(instance_key));
        #[cfg(test)]
        {
            self.render_passes += 1;
        }
    }

    /// Read the capture target as tightly packed, top-down sRGB RGBA8.
    /// A single staging buffer is reused for every frame of a fixed-size export.
    pub(crate) fn read_rgba(
        &self,
        expected_size: [u32; 2],
        staging: &mut Option<wgpu::Buffer>,
        mut output: impl std::io::Write,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.target.size == expected_size,
            "Export resolution exceeds this GPU's texture limit"
        );
        let [width, height] = self.target.size;
        let row = width * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes = u64::from(padded) * u64::from(height);
        let device = &self.state.device;
        if staging.as_ref().is_none_or(|buffer| buffer.size() != bytes) {
            *staging = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("movie frame staging"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }));
        }
        let buffer = staging.as_ref().expect("capture staging was allocated");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("movie frame copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target._color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.state.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let _ = device.poll(wgpu::Maintain::Wait);
        rx.recv()??;
        let result = {
            let bytes = slice.get_mapped_range();
            if row == padded {
                output.write_all(&bytes)
            } else {
                bytes
                    .chunks_exact(padded as usize)
                    .try_for_each(|line| output.write_all(&line[..row as usize]))
            }
        };
        buffer.unmap();
        result?;
        Ok(())
    }
}

fn instance_key(item: &Instance<'_>) -> (u64, Mat4, bool) {
    (item.mesh.id, item.transform, item.selected)
}

impl Drop for Viewport {
    fn drop(&mut self) {
        if let Some(texture) = self.texture {
            self.state.renderer.write().free_texture(&texture);
        }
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
    static NEXT_MESH: AtomicU64 = AtomicU64::new(1);
    let mut shadow_key = crate::light_bake::Fingerprint::new();
    shadow_key.integer(vertices.len() as u64);
    for vertex in vertices {
        for coordinate in vertex.position {
            shadow_key.float(coordinate);
        }
    }
    GpuMesh {
        shadow_geometry_key: shadow_key.finish(),
        surface: 0.0,
        textured: None,
        id: NEXT_MESH.fetch_add(1, Ordering::Relaxed),
        vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::VERTEX,
        }),
        count: vertices.len() as u32,
    }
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

    fn gpu_fixture() -> egui_wgpu::RenderState {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("wgpu adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
                .expect("wgpu device");
        egui_wgpu::RenderState {
            adapter,
            available_adapters: Vec::new(),
            renderer: std::sync::Arc::new(eframe::egui::mutex::RwLock::new(
                egui_wgpu::Renderer::new(&device, FORMAT, None, 1, false),
            )),
            device,
            queue,
            target_format: FORMAT,
        }
    }
    fn read64(state: &egui_wgpu::RenderState, viewport: &Viewport) -> Vec<u8> {
        assert_eq!(viewport.target.size, [64, 64]);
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
        readback.to_vec()
    }

    #[test]
    #[ignore = "needs a wgpu adapter and verifies actual grid pixels"]
    fn infinite_grid_tracks_large_pan_and_zoom_with_correct_depth() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        let camera = OrbitCamera {
            target: Vec3::new(17000.13, 0., -11500.24),
            distance: 8.,
            yaw: 0.37,
            pitch: 1.18,
        };
        for distance in [0.1, 8., 240.] {
            let camera = OrbitCamera { distance, ..camera };
            viewport.show_grid = false;
            viewport.draw([64, 64], &camera, &[]);
            let clear = read64(&state, &viewport);
            viewport.show_grid = true;
            viewport.draw([64, 64], &camera, &[]);
            let grid = read64(&state, &viewport);
            let changed = clear
                .chunks_exact(4)
                .zip(grid.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                (48..3500).contains(&changed),
                "grid must survive zoom and pan: {distance}, {changed}"
            );
        }
        viewport.draw([64, 64], &camera, &[]);
        let default_grid = read64(&state, &viewport);
        viewport.grid_step = 2.5;
        viewport.draw([64, 64], &camera, &[]);
        assert_ne!(
            default_grid,
            read64(&state, &viewport),
            "grid size must invalidate the cached pass"
        );
        let floor = Mesh {
            vertices: [
                (-30., -30.),
                (30., -30.),
                (30., 30.),
                (-30., -30.),
                (30., 30.),
                (-30., 30.),
            ]
            .map(|(x, z)| Vertex {
                position: [x, 0., z],
                normal: [0., 1., 0.],
                color: [0., 0.45, 0.],
            })
            .to_vec(),
            ..Default::default()
        };
        let gpu_floor = viewport.upload(&floor);
        let floor = [Instance {
            mesh: &gpu_floor,
            transform: Mat4::from_translation(camera.target + Vec3::Y),
            selected: false,
        }];
        viewport.draw([64, 64], &camera, &floor);
        let with_grid = read64(&state, &viewport);
        viewport.show_grid = false;
        viewport.draw([64, 64], &camera, &floor);
        assert_eq!(
            with_grid,
            read64(&state, &viewport),
            "opaque geometry in front of the grid must fully occlude it"
        );
    }

    #[test]
    #[ignore = "needs a wgpu adapter and verifies actual material pixels"]
    fn imported_glb_maps_and_material_slots_render() {
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mesh = crate::import::load(&asset).unwrap();
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.4,
            yaw: 0.0,
            pitch: 0.0,
        };
        let draw = |viewport: &mut Viewport, mesh: &Mesh| {
            let gpu = viewport.upload(mesh);
            viewport.draw(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &gpu,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            read64(&state, viewport)
        };

        viewport.unlit = true;
        let flat = draw(&mut viewport, &mesh);
        let count = |component: usize| {
            flat.chunks_exact(4)
                .filter(|p| {
                    p[component] > 175
                        && (0..3)
                            .filter(|&i| i != component)
                            .all(|i| p[component] > p[i].saturating_add(50))
                })
                .count()
        };
        for channel in 0..3 {
            assert!(
                count(channel) > 120,
                "missing channel {channel}: {}",
                count(channel)
            );
        }

        viewport.unlit = false;
        let shaded = draw(&mut viewport, &mesh);
        let changed = |b: &[u8]| {
            shaded
                .chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(a, b)| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 6))
                .count()
        };
        let mut no_normal = mesh.clone();
        no_normal.materials[0].normal_texture = None;
        assert!(
            changed(&draw(&mut viewport, &no_normal)) > 100,
            "normal map did not affect lighting"
        );
        let mut no_mr = mesh.clone();
        no_mr.materials[0].metal_rough_texture = None;
        assert!(
            changed(&draw(&mut viewport, &no_mr)) > 100,
            "metallic/roughness map did not affect lighting"
        );
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn outdoor_geometry_occludes_sky_and_camera_moves_clouds() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.outdoor = true;
        viewport.show_grid = false;
        let mut camera = OrbitCamera::outdoor();
        viewport.draw([64, 64], &camera, &[]);
        let sky = read64(&state, &viewport);
        let hills = viewport.upload_landscape(&crate::landscape::terrain(), false);
        let floor = viewport.upload_landscape(&crate::landscape::stage(), true);
        let actors = [&hills, &floor].map(|mesh| Instance {
            mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        });
        viewport.draw([64, 64], &camera, &actors);
        let with_land = read64(&state, &viewport);
        let row = 64 * 4;
        assert_eq!(
            &sky[..3 * row],
            &with_land[..3 * row],
            "nothing should occlude the sky overhead"
        );
        let changed = sky[48 * row..]
            .chunks_exact(4)
            .zip(with_land[48 * row..].chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 900, "landscape must cover the lower viewport");
        camera.orbit(Vec2::new(54.0, 0.0));
        viewport.draw([64, 64], &camera, &[]);
        let moved = read64(&state, &viewport);
        assert_ne!(
            &sky[..3 * row],
            &moved[..3 * row],
            "clouds must be world-anchored"
        );
    }
    #[test]
    #[ignore = "requires a wgpu adapter; run with --ignored to exercise native viewport pixels"]
    fn offscreen_viewport_renders_near_mesh_in_front() {
        let state = gpu_fixture();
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
            ..Mesh::default()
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
            let bytes = read64(&state, viewport);
            bytes[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4]
                .try_into()
                .unwrap()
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

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn baked_depth_darkens_only_the_matching_directional_light() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture();
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
        };
        let a = Vec3::new(-2., -2., 0.);
        let b = Vec3::new(2., -2., 0.);
        let c = Vec3::new(2., 2., 0.);
        let d = Vec3::new(-2., 2., 0.);
        let receiver = [[a, b, c], [a, c, d]];
        let mut triangles = receiver.to_vec();
        triangles.extend(receiver.map(|t| t.map(|p| p * 0.16 + Vec3::Z)));
        let mesh = viewport.upload(&Mesh {
            name: "receiver".into(),
            vertices: receiver
                .into_iter()
                .flatten()
                .map(|v| Vertex {
                    position: v.to_array(),
                    normal: [0., 0., 1.],
                    color: [0.5; 3],
                })
                .collect(),
            ..Mesh::default()
        });
        let light = |color| {
            SceneActor::DirectionalLight(LightSettings {
                color,
                intensity: 1.2,
                range: 10.,
                cone_deg: 45.,
                width: 1.,
                height: 1.,
            })
        };
        viewport.set_scene_effects([
            (&light([0., 1., 0.]), Mat4::IDENTITY),
            (&light([1., 0., 0.]), Mat4::IDENTITY),
        ]);
        let render = |v: &mut Viewport| -> anyhow::Result<Vec<u8>> {
            v.render(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &mesh,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            let mut output = Vec::new();
            v.read_rgba([64, 64], &mut None, &mut output)?;
            Ok(output)
        };
        let pixel = |image: &[u8], x: usize| -> [u8; 4] {
            let i = (32 * 64 + x) * 4;
            image[i..i + 4].try_into().unwrap()
        };
        let unbaked = render(&mut viewport)?;
        let atlas = std::sync::Arc::new(crate::light_bake::bake(&triangles, -Vec3::Z, 1)?);
        viewport.set_baked_shadow(Some(atlas.clone()));
        let baked = render(&mut viewport)?;
        let lit = pixel(&unbaked, 32);
        let shade = pixel(&baked, 32);
        assert!(lit[0] > shade[0] + 60, "{lit:?} did not become {shade:?}");
        assert_eq!(
            lit[1], shade[1],
            "the other directional light must stay lit"
        );
        assert_eq!(
            pixel(&unbaked, 48),
            pixel(&baked, 48),
            "unoccluded receiver must stay lit"
        );
        let passes = viewport.render_passes;
        viewport.set_baked_shadow(Some(atlas));
        assert_eq!(render(&mut viewport)?, baked);
        assert_eq!(
            viewport.render_passes, passes,
            "same atlas must not redraw the viewport"
        );
        viewport.set_baked_shadow(None);
        assert_eq!(render(&mut viewport)?, unbaked);
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn placed_light_types_fog_and_atmosphere_change_gpu_pixels() {
        use crate::project::{AtmosphereSettings, FogSettings, LightSettings, SceneActor};
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
        };
        let geometry = Mesh {
            name: "effect fixture".into(),
            vertices: [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]]
                .into_iter()
                .map(|position| Vertex {
                    position,
                    normal: [0., 0., 1.],
                    color: [0.9; 3],
                })
                .collect(),
            ..Mesh::default()
        };
        let fixed = viewport.upload(&geometry);
        let frame = |v: &mut Viewport| {
            v.draw(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &fixed,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            read64(&state, v)
        };
        let center = |frame: Vec<u8>| -> [u8; 4] {
            let i = (32 * 64 + 32) * 4;
            frame[i..i + 4].try_into().unwrap()
        };
        let baseline = center(frame(&mut viewport));
        assert!((baseline[0] as i32 - baseline[1] as i32).abs() <= 1);
        let lighting = LightSettings {
            intensity: 1.2,
            color: [1., 0., 0.],
            range: 10.,
            cone_deg: 45.,
            width: 5.,
            height: 3.,
        };
        let front = Mat4::from_translation(Vec3::Z * 3.);
        for (name, light) in [
            ("directional", SceneActor::DirectionalLight(lighting)),
            ("point", SceneActor::PointLight(lighting)),
            ("spot", SceneActor::SpotLight(lighting)),
            ("rect", SceneActor::RectLight(lighting)),
            ("sky", SceneActor::SkyLight(lighting)),
        ] {
            viewport.set_scene_effects([(&light, front)]);
            let pixel = center(frame(&mut viewport));
            assert!(
                pixel[0] as i32 - pixel[1] as i32 > 36,
                "{name} did not tint the surface: {pixel:?}"
            );
        }
        let point = SceneActor::PointLight(lighting);
        viewport.set_scene_effects([(&point, front)]);
        let near = center(frame(&mut viewport));
        let previous_passes = viewport.render_passes;
        viewport.set_scene_effects([(&point, front)]);
        assert_eq!(near, center(frame(&mut viewport)));
        assert_eq!(
            previous_passes, viewport.render_passes,
            "unchanged effects should not invalidate target"
        );
        viewport.set_scene_effects([(&point, Mat4::from_translation(Vec3::Z * 20.))]);
        let out_of_range = center(frame(&mut viewport));
        assert!(near[0] as i32 - out_of_range[0] as i32 > 36);

        let spot = SceneActor::SpotLight(lighting);
        viewport.set_scene_effects([(&spot, front)]);
        let aimed = center(frame(&mut viewport));
        viewport.set_scene_effects([(&spot, front * Mat4::from_rotation_y(std::f32::consts::PI))]);
        let averted = center(frame(&mut viewport));
        assert!(aimed[0] as i32 - averted[0] as i32 > 36);

        let fog = SceneActor::HeightFog(FogSettings {
            density: 1.0,
            color: [0., 1., 0.],
            falloff: 0.1,
        });
        viewport.set_scene_effects([(&fog, Mat4::IDENTITY)]);
        let fogged = center(frame(&mut viewport));
        assert!(fogged[1] as i32 - fogged[0] as i32 > 48);

        let atmosphere = SceneActor::SkyAtmosphere(AtmosphereSettings {
            color: [0.8, 0.2, 0.05],
            strength: 2.,
        });
        viewport.set_scene_effects([(&atmosphere, Mat4::IDENTITY)]);
        let sky = frame(&mut viewport);
        assert!(
            sky[0] as i32 - sky[2] as i32 > 20,
            "atmosphere should tint uncovered sky"
        );
        viewport.set_scene_effects([]);
        assert_eq!(
            baseline,
            center(frame(&mut viewport)),
            "clearing lights restores baseline"
        );
    }

    #[test]
    fn viewport_fov_changes_projection_without_moving_camera() {
        let camera = OrbitCamera::default();
        let tight = camera.matrix_with_fov(1.5, 22.5);
        let wide = camera.matrix_with_fov(1.5, 90.0);
        assert!(tight.x_axis.length() > wide.x_axis.length());
        assert_eq!(camera.matrix(1.5), camera.matrix_with_fov(1.5, 45.0));
    }

    #[test]
    fn cardinal_views_are_parallel_and_rays_match_projected_points() {
        let camera = OrbitCamera {
            target: Vec3::new(3.0, 5.0, 7.0),
            ..Default::default()
        };
        let aspect = 1.6;
        let offset = glam::Vec2::new(0.4, -0.7);
        for (projection, forward) in [
            (Projection::Top, -Vec3::Y),
            (Projection::Bottom, Vec3::Y),
            (Projection::Left, Vec3::X),
            (Projection::Right, -Vec3::X),
            (Projection::Front, -Vec3::Z),
            (Projection::Back, Vec3::Z),
        ] {
            let config = ViewConfig {
                projection,
                ..ViewConfig::default()
            };
            let matrix = camera.matrix_for(aspect, config);
            let (center, dir) = camera.ray_for(aspect, glam::Vec2::ZERO, config);
            let (origin, corner_dir) = camera.ray_for(aspect, offset, config);
            assert_eq!(dir, forward);
            assert_eq!(dir, corner_dir);
            assert!(origin.distance(center) > 0.5);
            for depth in [20.0, 90.0, 180.0] {
                let point = matrix.project_point3(origin + dir * depth);
                assert!(
                    point.truncate().distance(offset) < 0.00001,
                    "{projection:?}: {point:?}"
                );
                assert!((0.0..=1.0).contains(&point.z));
            }
            let mut moved = camera;
            moved.pan_for(Vec2::new(20.0, 15.0), 100.0, config);
            let motion = moved.target - camera.target;
            assert!(motion.length() > 0.1 && motion.dot(forward).abs() < 0.00001);
        }
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn orthographic_grid_geometry_clip_planes_and_exposure_use_gpu_projection() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 8.,
            ..Default::default()
        };
        let near = Some(1.0);
        let far = Some(21.0);
        viewport.near_clip = near;
        viewport.far_clip = far;
        let center = |bytes: Vec<u8>| -> [u8; 4] {
            let offset = (32 * 64 + 32) * 4;
            bytes[offset..offset + 4].try_into().unwrap()
        };

        for projection in [
            Projection::Top,
            Projection::Bottom,
            Projection::Left,
            Projection::Right,
            Projection::Front,
            Projection::Back,
        ] {
            viewport.projection = projection;
            let basis = camera.basis(viewport.view_config());
            let positions =
                [-basis.right - basis.up, basis.right - basis.up, basis.up].map(|p| p * 1.5);
            let mesh = viewport.upload(&Mesh {
                name: "cardinal fixture".into(),
                vertices: positions
                    .into_iter()
                    .map(|p| Vertex {
                        position: p.to_array(),
                        normal: basis.back.to_array(),
                        color: [0.5, 0.03, 0.03],
                    })
                    .collect(),
                ..Mesh::default()
            });
            viewport.show_grid = true;
            viewport.draw([64, 64], &camera, &[]);
            let grid = read64(&state, &viewport);
            viewport.show_grid = false;
            viewport.draw([64, 64], &camera, &[]);
            let empty = read64(&state, &viewport);
            assert!(
                grid.chunks_exact(4)
                    .zip(empty.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count()
                    > 100,
                "grid missing for {projection:?}"
            );

            let sample = |v: &mut Viewport, transform| {
                v.draw(
                    [64, 64],
                    &camera,
                    &[Instance {
                        mesh: &mesh,
                        transform,
                        selected: false,
                    }],
                );
                center(read64(&state, v))
            };
            viewport.unlit = true;
            viewport.exposure_ev = 0.0;
            let lit = sample(&mut viewport, Mat4::IDENTITY);
            assert!(lit[0] > 120, "missing triangle in {projection:?}");
            viewport.exposure_ev = -2.0;
            let dark = sample(&mut viewport, Mat4::IDENTITY);
            assert!(
                dark[0] + 25 < lit[0],
                "exposure did not change {projection:?}"
            );
            let clipped = sample(&mut viewport, Mat4::from_translation(-basis.back * 14.0));
            assert_eq!(
                clipped,
                center(empty),
                "far clipping did not remove {projection:?} geometry"
            );
        }
    }
}
