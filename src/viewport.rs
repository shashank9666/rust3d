//! Native GPU viewport. The editor presents a registered texture without a CPU readback.
#[path = "storm_render.rs"]
mod storm_render;

use crate::material_mips::MipKind;
use crate::mesh::{ImportedImage, Material, Mesh, Primitive, TexCoords, TextureMap, Vertex, Wrap};
use bytemuck::{Pod, Zeroable};
use eframe::egui::{TextureId, Vec2};
use glam::{Mat4, Vec3};
use std::sync::atomic::{AtomicU64, Ordering};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const FOV: f32 = std::f32::consts::FRAC_PI_4;
const MESH_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3];
const INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4
];

const UV_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![8 => Float32x2, 9 => Float32x2, 10 => Float32x2, 11 => Float32x2, 12 => Float32x4];
const ACES_LUT_SIZE: u32 = 49;
const ACES_LUT: &[u8; (ACES_LUT_SIZE as usize).pow(3) * 8] =
    include_bytes!("shaders/luts/aces13_srgb_49_rgba16f.bin");

/// Perspective orbit, a camera-aligned orthographic view, or a cardinal editor view.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Projection {
    #[default]
    Perspective,
    CameraOrthographic { height_m: f32 },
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
            Self::Perspective | Self::CameraOrthographic { .. } => return None,
            Self::Top => (Vec3::Y, -Vec3::Z, 1.0),
            Self::Bottom => (-Vec3::Y, Vec3::Z, 1.0),
            Self::Left => (-Vec3::X, Vec3::Y, 0.0),
            Self::Right => (Vec3::X, Vec3::Y, 0.0),
            Self::Front => (Vec3::Z, Vec3::Y, 2.0),
            Self::Back => (-Vec3::Z, Vec3::Y, 2.0),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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

/// Movie Render Queue sample counts, shared by validation and the renderer.
pub(crate) const EXPORT_SAMPLE_COUNTS: [u32; 5] = [1, 2, 4, 8, 16];

// Centered subpixel patterns, in pixel units. Each set averages to zero
// on both axes so the image does not shift when quality changes.
fn export_pixel_offset(index: usize, count: usize) -> Option<[f32; 2]> {
    let pattern: &[[f32; 2]] = match count {
        2 => &[[-0.25, 0.25], [0.25, -0.25]],
        4 => &[[-0.375, -0.125], [0.125, -0.375], [0.375, 0.125], [-0.125, 0.375]],
        8 => &[
            [-0.4375, -0.1875], [0.1875, -0.4375],
            [0.3125, 0.0625], [-0.0625, 0.3125],
            [0.4375, 0.1875], [-0.1875, 0.4375],
            [-0.3125, -0.0625], [0.0625, -0.3125],
        ],
        // Opposite pairs with one sample in each of 16 strata per axis.
        16 => &[
            [0.03125, -0.15625], [-0.03125, 0.15625],
            [0.09375, 0.34375], [-0.09375, -0.34375],
            [0.15625, -0.46875], [-0.15625, 0.46875],
            [0.21875, 0.09375], [-0.21875, -0.09375],
            [0.28125, 0.40625], [-0.28125, -0.40625],
            [0.34375, -0.28125], [-0.34375, 0.28125],
            [0.40625, 0.21875], [-0.40625, -0.21875],
            [0.46875, -0.03125], [-0.46875, 0.03125],
        ],
        _ => return None,
    };
    pattern.get(index).copied()
}

#[cfg(test)]
#[test]
fn export_subpixel_patterns_stay_centered_and_distinct() {
    for n in EXPORT_SAMPLE_COUNTS.into_iter().filter(|&n| n > 1).map(|n| n as usize) {
        let mut offsets = Vec::new();
        for i in 0..n {
            let p = export_pixel_offset(i, n).unwrap();
            assert!(p.into_iter().all(|v| v.abs() < 0.5));
            assert!(!offsets.contains(&p));
            offsets.push(p);
        }
        for axis in 0..2 {
            assert_eq!(offsets.iter().map(|p| p[axis]).sum::<f32>(), 0.0);
            if n == 16 {
                let mut strata = [false; 16];
                for p in &offsets {
                    strata[((p[axis] + 0.5) * 16.0) as usize] = true;
                }
                assert!(strata.into_iter().all(|hit| hit));
            }
        }
        assert_eq!(export_pixel_offset(n, n), None);
    }
    assert_eq!(export_pixel_offset(0, 1), None);
}

/// Pixel rectangle used by both the viewport and exported camera data.
pub(crate) fn film_gate(size: [u32; 2], sensor_aspect: Option<f32>) -> [f32; 4] {
    let [width, height] = size.map(|n| n as f32);
    let mut gate = [0., 0., width, height];
    if let Some(aspect) = sensor_aspect.filter(|a| a.is_finite() && *a > 0.) {
        if width > height * aspect {
            let fit = (height * aspect).round().clamp(1., width);
            gate = [((width - fit) * 0.5).floor(), 0., fit, height];
        } else {
            let fit = (width / aspect).round().clamp(1., height);
            gate = [0., ((height - fit) * 0.5).floor(), width, fit];
        }
    }
    gate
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

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// Rotation about camera-local +Z (back), in radians.
    #[serde(default, skip_serializing_if = "zero_camera_roll")]
    pub roll: f32,
}

fn zero_camera_roll(value: &f32) -> bool { *value == 0. }
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViewportBookmark {
    pub camera: OrbitCamera,
    pub config: ViewConfig,
}

impl ViewportBookmark {
    pub fn valid(self) -> bool {
        let camera = self.camera;
        let config = self.config;
        let valid_clip = |value: f32| value.is_finite() && value > 0.;
        camera.target.is_finite() && camera.distance.is_finite() && camera.distance > 0.
            && camera.yaw.is_finite() && camera.pitch.is_finite() && camera.roll.is_finite()
            && config.fov_deg > 0. && config.fov_deg < 180.
            && match config.projection {
                Projection::CameraOrthographic { height_m } => (0.01..=100_000.).contains(&height_m),
                _ => true,
            }
            && config.near_clip.is_none_or(valid_clip)
            && config.far_clip.is_none_or(valid_clip)
            && config.near_clip.zip(config.far_clip).is_none_or(|(near, far)| near < far)
    }
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 0.5, 0.0),
            distance: 6.5,
            yaw: 0.76,
            pitch: 0.42,
            roll: 0.,
        }
    }
}
impl OrbitCamera {
    pub fn outdoor() -> Self {
        Self {
            target: Vec3::new(2.3, 1.6, -52.0),
            distance: 48.0,
            yaw: 0.11,
            pitch: 0.13,
            roll: 0.,
        }
    }

    fn offset_direction(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(sy * cp, sp, cy * cp)
    }

    fn perspective_axes(self) -> (Vec3, Vec3, Vec3) {
        let back = self.offset_direction();
        let (sy, cy) = self.yaw.sin_cos();
        let level_right = Vec3::new(cy, 0., -sy);
        let level_up = back.cross(level_right);
        let (s, c) = self.roll.sin_cos();
        (level_right * c + level_up * s, level_up * c - level_right * s, back)
    }

    pub fn eye(self) -> Vec3 {
        self.target + self.offset_direction() * self.distance
    }

    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw = (self.yaw - delta.x * 0.009).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + delta.y * 0.009).clamp(-1.54, 1.54);
    }

    /// Turn the free editor view without orbiting its pivot.
    pub fn look(&mut self, delta: Vec2) {
        let eye = self.target + self.offset_direction() * self.distance;
        self.orbit(delta);
        self.target = eye - self.offset_direction() * self.distance;
    }

    pub fn fly(&mut self, [strafe, vertical, advance, local_up]: [f32; 4], step: f32) {
        let (right, up, back) = self.perspective_axes();
        let forward = -back;
        let direction = right * strafe + Vec3::Y * vertical + forward * advance + up * local_up;
        self.target += direction.clamp_length_max(1.) * step;
    }

    pub fn ground_dolly(&mut self, distance: f32) {
        self.target -= Vec3::new(self.yaw.sin(), 0., self.yaw.cos()) * distance;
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
            let (right, up, back) = self.perspective_axes();
            let near = manual_near.unwrap_or((self.distance / 2500.0).max(0.0001));
            let far = manual_far
                .unwrap_or((self.distance * 50.0).max(100.0))
                .max(near + (near * 0.000001).max(0.001));
            ViewBasis {
                eye: self.target + self.distance * back,
                back,
                right,
                up,
                near,
                far,
                vertical_half: match config.projection {
                    Projection::CameraOrthographic { height_m } => height_m * 0.5,
                    _ => (sane_fov(config.fov_deg) * 0.5).tan(),
                },
                grid_normal: 1.0,
            }
        }
    }
}

#[derive(Clone, Copy)]
struct DrawBounds {
    min: Vec3,
    max: Vec3,
}

impl DrawBounds {
    fn new(vertices: &[Vertex]) -> Option<Self> {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for vertex in vertices {
            let p = Vec3::from_array(vertex.position);
            if !p.is_finite() {
                return None;
            }
            min = min.min(p);
            max = max.max(p);
        }
        (!vertices.is_empty()).then_some(Self { min, max })
    }

    fn visible(self, planes: &[glam::Vec4]) -> bool {
        planes.iter().all(|&plane| self.in_front_of(plane))
    }

    fn in_front_of(self, plane: glam::Vec4) -> bool {
        let direction = plane.truncate();
        let corner = Vec3::select(direction.cmpge(Vec3::ZERO), self.max, self.min);
        let distance = direction.dot(corner) + plane.w;
        let tolerance = 1.0e-5 * (direction.abs().dot(corner.abs()) + plane.w.abs()).max(1.);
        distance >= -tolerance
    }
}

fn clip_planes(local_to_clip: Mat4) -> [glam::Vec4; 6] {
    // GPU clip space: -w <= x,y <= w, 0 <= z <= w.
    let [x, y, z, w] = local_to_clip
        .transpose()
        .to_cols_array_2d()
        .map(glam::Vec4::from_array);
    [w + x, w - x, w + y, w - y, z, w - z]
}

#[derive(Clone)]
pub struct GpuMesh {
    id: u64,
    // Stable topology identity for mutable posed variants.
    deformation_key: Option<u64>,
    shadow_geometry_key: u64,
    draw_bounds: Option<DrawBounds>,
    draw_sections: Vec<(std::ops::Range<u32>, DrawBounds)>,
    // Matches textured primitive order. Never retained for deformed variants.
    opaque_section_bounds: Vec<Option<DrawBounds>>,
    surface: f32,
    terrain_half_extent: [f32; 2],
    vertices: wgpu::Buffer,
    count: u32,
    textured: Option<TexturedMesh>,
    skin: Option<GpuSkin>,
    // Bounded CPU positions for exact opaque rigid-mesh GI visibility.
    bounce_triangles: std::sync::Arc<[[Vec3;3]]>,
}

/// GPU skinning state of a posed variant: the palette is rewritten every
/// frame and the compute pass poses `GpuMesh::vertices` from the rest mesh.
#[derive(Clone)]
struct GpuSkin {
    palette: wgpu::Buffer,
    weights: wgpu::Buffer,
    group: wgpu::BindGroup,
    joints: usize,
}

static NEXT_MESH: AtomicU64 = AtomicU64::new(1);

fn next_mesh_id() -> u64 {
    NEXT_MESH.fetch_add(1, Ordering::Relaxed)
}

impl GpuMesh {
    pub(crate) fn revision(&self) -> u64 { self.id }
}

#[derive(Clone)]
struct TexturedMesh {
    uv: wgpu::Buffer,
    primitives: Vec<Primitive>,
    blend_centers: Vec<Option<Vec3>>,
    // Include live class overrides without duplicating texture bindings.
    rough_glass: std::sync::Arc<[bool]>,
    materials: std::sync::Arc<[wgpu::BindGroup]>,
    bindings: std::sync::Arc<[MaterialBinding]>,
    _texture_lease: Option<std::sync::Arc<crate::texture_telemetry::TextureLease>>,
}

#[derive(Clone)]
struct MaterialPalette {
    bindings: std::sync::Arc<[MaterialBinding]>,
    groups: std::sync::Arc<[wgpu::BindGroup]>,
    texture_lease: Option<std::sync::Arc<crate::texture_telemetry::TextureLease>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TextureSamplerKey([u8; 6]);

impl TextureSamplerKey {
    fn for_map(map: &TextureMap, anisotropy: u8) -> Self {
        let wrap = |mode| match mode {
            Wrap::Clamp => 0,
            Wrap::Repeat => 1,
            Wrap::Mirror => 2,
        };
        let trilinear = map.min_linear && map.mag_linear && map.mip_linear == Some(true);
        let anisotropy = if trilinear { anisotropy } else { 1 };
        Self([
            wrap(map.wrap_u), wrap(map.wrap_v), u8::from(map.min_linear),
            u8::from(map.mag_linear), u8::from(map.mip_linear == Some(true)), anisotropy,
        ])
    }

    fn descriptor(&self) -> wgpu::SamplerDescriptor<'static> {
        let [u, v, min, mag, mip, anisotropy] = self.0;
        let address = |mode| match mode {
            1 => wgpu::AddressMode::Repeat,
            2 => wgpu::AddressMode::MirrorRepeat,
            _ => wgpu::AddressMode::ClampToEdge,
        };
        let filter = |linear| if linear != 0 {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };
        wgpu::SamplerDescriptor {
            address_mode_u: address(u),
            address_mode_v: address(v),
            min_filter: filter(min),
            mag_filter: filter(mag),
            mipmap_filter: filter(mip),
            anisotropy_clamp: u16::from(anisotropy),
            ..Default::default()
        }
    }
}

struct MaterialResources {
    layout: wgpu::BindGroupLayout,
    white: wgpu::TextureView,
    flat_normal: wgpu::TextureView,
    sampler: wgpu::Sampler,
    // Anisotropy adds at most one trilinear entry per wrap pair. Samplers
    // remain shared; this does not add a texture or a render pass.
    anisotropy: u8,
    samplers: std::cell::RefCell<std::collections::HashMap<TextureSamplerKey, wgpu::Sampler>>,
    texture_meter: crate::texture_telemetry::TextureMeter,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MaterialData {
    base: [f32; 4],
    params: [f32; 4], // metallic, roughness, normal scale, has normal map
    flags: [f32; 4],  // alpha cutoff (negative when off), unlit, alpha blend, AO strength
    emissive: [f32; 4],
    clearcoat: [f32; 4],
    volume: [f32; 4], // RGB absorption per metre, scalar thickness
}

impl MaterialData {
    // One continuous scalar volume is a single optical path. Do not
    // assume the rear face is covered by the front for masked materials,
    // alpha blending or patterned transmission.
    fn continuous_volume(&self) -> bool {
        self.volume[3] > 0. && self.clearcoat[2] > 0. && self.flags[1] < 0.5
            && self.flags[0] < 0. && self.clearcoat[3] < 0.5 && self.emissive[3] < 0.5
    }

    fn needs_frost(&self) -> bool {
        self.clearcoat[2] > 0. && (self.params[1] > 0.12 || self.volume[3] > 0.) && self.flags[1] < 0.5
    }
}

// Keep handles, not a second set of texture pixels. A class changes
// scalar factors by replacing only the affected uniform/bind group.
#[derive(Clone)]
struct MaterialBinding {
    params: MaterialData,
    maps: [(wgpu::TextureView, wgpu::Sampler); 6],
}

impl MaterialResources {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, anisotropy: u8) -> Self {
        let pairs = (0..6).flat_map(|i| {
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
            anisotropy,
            samplers: Default::default(),
            texture_meter: Default::default(),
        }
    }

    fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &Mesh,
    ) -> Option<TexturedMesh> {
        self.upload_with_palette(device, queue, mesh, None)
    }

    fn upload_with_palette(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &Mesh,
        palette: Option<&MaterialPalette>,
    ) -> Option<TexturedMesh> {
        if mesh.primitives.is_empty()
            || mesh.materials.is_empty()
            || mesh.uvs.len() != mesh.vertices.len()
        {
            return None;
        }
        let mut uvs = std::borrow::Cow::Borrowed(mesh.uvs.as_slice());
        for p in &mesh.primitives {
            let material = mesh.materials.get(p.material)?;
            if material.uv_tiling == crate::mesh::identity_tiling() {
                continue;
            }
            let end = p.first.checked_add(p.count)?;
            for uv in uvs.to_mut().get_mut(p.first as usize..end as usize)? {
                uv.base = material.tile_uv(uv.base);
                uv.metal_rough = material.tile_uv(uv.metal_rough);
                uv.normal = material.tile_uv(uv.normal);
                uv.emissive = material.tile_uv(uv.emissive);
                uv.occlusion = material.tile_uv(uv.occlusion);
                uv.transmission = material.tile_uv(uv.transmission);
            }
        }
        let uv = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mesh UVs"),
            contents: bytemuck::cast_slice(uvs.as_ref()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let palette = palette.cloned()
            .unwrap_or_else(|| self.bind_palette(device, queue, &mesh.materials));
        debug_assert_eq!(palette.groups.len(), mesh.materials.len());
        Some(TexturedMesh {
            rough_glass: palette.bindings.iter().map(|b| b.params.needs_frost()).collect(),
            uv,
            primitives: mesh.primitives.clone(),
            blend_centers: mesh
                .primitives
                .iter()
                .map(|p| {
                    if !mesh.materials.get(p.material)?.uses_blending() {
                        return None;
                    }
                    let vertices = mesh
                        .vertices
                        .get(p.first as usize..p.first.saturating_add(p.count) as usize)?;
                    if vertices.is_empty() {
                        return None;
                    }
                    let (lo, hi) = vertices.iter().fold(
                        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                        |(lo, hi), v| {
                            let p = Vec3::from_array(v.position);
                            (lo.min(p), hi.max(p))
                        },
                    );
                    Some(lo * 0.5 + hi * 0.5)
                })
                .collect(),
            materials: palette.groups,
            bindings: palette.bindings,
            _texture_lease: palette.texture_lease,
        })
    }

    fn bind_palette(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        materials: &[Material],
    ) -> MaterialPalette {
        let mut textures = std::collections::HashMap::new();
        let mut footprint = crate::texture_telemetry::TextureFootprint::default();
        let bindings: std::sync::Arc<[MaterialBinding]> = materials.iter()
            .map(|mat| self.bind_material(device, queue, mat, &mut textures, &mut footprint))
            .collect();
        let groups = bindings.iter().map(|b| self.material_group(device, b, b.params)).collect();
        MaterialPalette { bindings, groups, texture_lease: self.texture_meter.track(footprint) }
    }

    fn bind_material(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mat: &Material,
        textures: &mut std::collections::HashMap<(*const ImportedImage, bool, MipKind), wgpu::TextureView>,
        footprint: &mut crate::texture_telemetry::TextureFootprint,
    ) -> MaterialBinding {
        let mut upload_map = |map: Option<&TextureMap>,
                          srgb,
                          kind: MipKind,
                          fallback: &wgpu::TextureView,
                          textures: &mut std::collections::HashMap<
            (*const ImportedImage, bool, MipKind),
            wgpu::TextureView,
        >| {
            if let Some(map) = map {
                let kind = if map.mip_linear.is_some() { kind } else { MipKind::None };
                let key = (std::sync::Arc::as_ptr(&map.image), srgb, kind);
                let dim_limit = device.limits().max_texture_dimension_2d;
                if map.image.width <= dim_limit && map.image.height <= dim_limit {
                    let image = &map.image;
                    let view = textures
                        .entry(key)
                        .or_insert_with(|| {
                            let (view, levels, payload_bytes) = texture_view_with_mips(
                                device,
                                queue,
                                &image.name,
                                image.width,
                                image.height,
                                &image.rgba,
                                srgb,
                                kind,
                            );
                            footprint.add_rgba8(image.width, image.height, levels, payload_bytes);
                            view
                        })
                        .clone();
                    // Preserve the filter and mip coverage of masked and blended materials.
                    let anisotropy = if mat.alpha_cutoff.is_none() && !mat.alpha_blend
                        && image.width.max(image.height) > 1 { self.anisotropy } else { 1 };
                    let key = TextureSamplerKey::for_map(map, anisotropy);
                    let sampler = self.samplers.borrow_mut().entry(key)
                        .or_insert_with(|| device.create_sampler(&key.descriptor())).clone();
                    return (view, sampler, true);
                }
            }
            (fallback.clone(), self.sampler.clone(), false)
        };
        let cutoff = mat.alpha_cutoff.and_then(|cutoff| {
            let tex_cutoff = cutoff / mat.base_color[3];
            (tex_cutoff > 0. && tex_cutoff <= 1.).then(|| (tex_cutoff * 255.).ceil() as u8)
        });
        let (base, base_sampler, _) =
            upload_map(mat.base_color_texture.as_ref(), true, cutoff.map_or(
                if mat.alpha_blend { MipKind::SrgbAlpha } else { MipKind::Srgb }, MipKind::Coverage),
                &self.white, textures);
        let (mr, mr_sampler, _) = upload_map(
            mat.metal_rough_texture.as_ref(),
            false,
            MipKind::Linear,
            &self.white,
            textures,
        );
        let (normal, normal_sampler, has_normal) = upload_map(
            mat.normal_texture.as_ref(),
            false,
            MipKind::Linear,
            &self.flat_normal,
            textures,
        );
        let (emissive, emissive_sampler, _) =
            upload_map(mat.emissive_texture.as_ref(), true, MipKind::Srgb, &self.white, textures);
        let (occlusion, occlusion_sampler, has_occlusion) =
            upload_map(mat.occlusion_texture.as_ref(), false, MipKind::Linear, &self.white, textures);
        let (transmission, transmission_sampler, has_mask) = upload_map(
            mat.transmission_texture.as_ref(), false, MipKind::Linear, &self.white, textures,
        );
        // If a map exceeds the adapter limit, fail closed instead of making
        // solid parts transparent by treating a missing mask as white.
        let factor = if mat.transmission_texture.is_some() && !has_mask {
            0.
        } else {
            mat.thin_transmission()
        };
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
                f32::from(u8::from(mat.uses_blending())),
                if has_occlusion {
                    mat.occlusion_strength
                } else {
                    0.
                },
            ],
            emissive: Vec3::from_array(mat.emissive).extend(f32::from(u8::from(has_mask))).to_array(),
            volume: mat.volume.shader_params(),
            clearcoat: [mat.clearcoat[0], mat.clearcoat[1], factor, f32::from(u8::from(mat.alpha_blend))],
        };
        MaterialBinding {
            params,
            maps: [(base,base_sampler), (mr,mr_sampler), (normal,normal_sampler),
                   (emissive,emissive_sampler), (occlusion,occlusion_sampler),
                   (transmission,transmission_sampler)],
        }
    }

    fn material_group(&self, device:&wgpu::Device, binding:&MaterialBinding, params:MaterialData) -> wgpu::BindGroup {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("PBR factors"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let entries: [_;13] = std::array::from_fn(|i| {
            let resource = if i == 0 {
                buffer.as_entire_binding()
            } else if i % 2 == 1 {
                wgpu::BindingResource::TextureView(&binding.maps[(i-1)/2].0)
            } else {
                wgpu::BindingResource::Sampler(&binding.maps[(i-1)/2].1)
            };
            wgpu::BindGroupEntry { binding:i as u32, resource }
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("PBR slot"),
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
    texture_view_with_mips(device, queue, label, width, height, rgba, srgb, MipKind::None).0
}

fn texture_view_with_mips(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    srgb: bool,
    kind: MipKind,
) -> (wgpu::TextureView, u32, usize) {
    let mips = (kind != MipKind::None && (width > 1 || height > 1)).then(|| crate::material_mips::chain(width, height, rgba, kind));
    let (levels, data) = mips.as_ref().map_or((1, rgba), |(n, data)| (*n, data.as_slice()));
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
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
        data,
    );
    (texture.create_view(&Default::default()), levels, data.len())
}

#[derive(Clone, Copy)]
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayGrade {
    pub filmic: bool,
    pub aces_sdr: bool,
    pub contrast: f32,
    pub saturation: f32,
    pub vignette: f32,
    pub film_grain: f32,
    pub bloom: f32,
    pub bloom_threshold: f32,
    pub bloom_taps: u8,
    pub lens_flare: f32,
    pub lens_flare_threshold: f32,
    pub chromatic_aberration: f32,
    /// Normalized radius where chromatic aberration starts fading in.
    pub chromatic_aberration_start: f32,
    pub lens_dirt: f32,
    pub pixelation: f32,
    pub outline: f32,
    pub temperature: f32,
    pub tint: f32,
    pub gamma: f32,
    pub sharpen: f32,
    pub lens_distortion: f32,
    pub lift: [f32; 3],
    pub gain: [f32; 3],
    pub wheel_gamma: f32,
    /// Film tone curve: toe steepens shadows, shoulder compresses highlights,
    /// black/white clip remap the input range.
    pub film_toe: f32,
    pub film_shoulder: f32,
    pub film_black_clip: f32,
    pub film_white_clip: f32,
    /// Per-luminance range gain, UE-style shadows/midtones/highlights.
    pub shadows: [f32; 3],
    pub midtones: [f32; 3],
    pub highlights: [f32; 3],
    pub neutral_lut: bool,
    /// Transient preview mask; do not serialize it or disable the selected ACES curve.
    pub bypass_custom_lut: bool,
    pub auto_exposure: f32,
    pub ssr: f32,
    pub ssr_max_roughness: f32,
    pub ao_radius: f32,
    pub ao_intensity: f32,
    /// Screen-space one-bounce GI gather strength and pixel radius.
    pub gi: f32,
    pub gi_radius: f32,
    /// Experimental light-space single spotlight diffuse bounce.
    pub spot_bounce: f32,
    pub spot_bounce_reach: f32,
    pub spot_bounce_full_res: bool,
    pub spot_bounce_dense_sources: bool,
    pub spot_bounce_second: bool,
    /// Auto-exposure adaptation limits in stops around the metered value.
    pub exposure_min_ev: f32,
    pub exposure_max_ev: f32,
    pub edge_aa: bool,
    pub fxaa: bool,
}

impl Default for DisplayGrade {
    fn default() -> Self {
        Self {
            filmic: false,
            aces_sdr: false,
            contrast: 1.,
            saturation: 1.,
            vignette: 0.,
            film_grain: 0.,
            bloom: 0.,
            bloom_threshold: 1.,
            bloom_taps: 16,
            lens_flare: 0.,
            lens_flare_threshold: 2.,
            chromatic_aberration: 0.,
            chromatic_aberration_start: 0.,
            lens_dirt: 0.,
            pixelation: 0.,
            outline: 0.,
            temperature: 0.,
            tint: 0.,
            gamma: 1.,
            sharpen: 0.,
            lens_distortion: 0.,
            lift: [0., 0., 0.],
            gain: [1., 1., 1.],
            wheel_gamma: 1.,
            film_toe: 0.,
            film_shoulder: 0.,
            film_black_clip: 0.,
            film_white_clip: 1.,
            shadows: [1., 1., 1.],
            midtones: [1., 1., 1.],
            highlights: [1., 1., 1.],
            neutral_lut: false,
            bypass_custom_lut: false,
            auto_exposure: 0.,
            ssr: 0.,
            ssr_max_roughness: 0.6,
            ao_radius: 0.42,
            ao_intensity: 0.65,
            gi: 0.,
            gi_radius: 12.,
            spot_bounce: 0.,
            spot_bounce_reach: 8.,
            spot_bounce_full_res:false,
            spot_bounce_dense_sources:false,
            spot_bounce_second:false,
            exposure_min_ev: -2.,
            exposure_max_ev: 2.,
            edge_aa: false,
            fxaa: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FocusBlur {
    pub focal_distance: f32,
    /// Computed lens factor in fractions of sensor height.
    pub normalized_radius: f32,
}

#[path = "viewport_bloom.rs"]
mod viewport_bloom;
#[path = "viewport_msaa.rs"]
mod viewport_msaa;
#[path = "viewport_glass.rs"]
mod viewport_glass;
#[path = "viewport_spot_bounce.rs"]
mod viewport_spot_bounce;
#[path = "viewport_spot_bvh.rs"]
mod viewport_spot_bvh;
#[path = "viewport_instancing.rs"]
mod viewport_instancing;
#[path = "viewport_indirect.rs"]
mod viewport_indirect;
#[path = "viewport_velocity_blur.rs"]
mod viewport_velocity_blur;
pub(crate) use viewport_velocity_blur::Motion as VelocityMotion;

// One vec4 per member of the WGSL Display uniform.
type DisplayValues = [[f32; 4]; 17];
const DISPLAY_BUFFER_SIZE: u64 = std::mem::size_of::<DisplayValues>() as u64;
const DISPLAY_SHADER: &str = r#"
@group(0) @binding(0) var scene: texture_2d<f32>;
struct Display { grade: vec4<f32>, lens: vec4<f32>, gate: vec4<f32>, finish: vec4<f32>, bloom: vec4<f32>, flare: vec4<f32>, color: vec4<f32>, wheels0: vec4<f32>, wheels1: vec4<f32>, extra: vec4<f32>, film: vec4<f32>, shadows: vec4<f32>, midtones: vec4<f32>, highlights: vec4<f32>, extra2: vec4<f32>, extra3: vec4<f32>, projection: vec4<f32> };
@group(0) @binding(1) var<uniform> display: Display;
@group(0) @binding(2) var scene_depth: texture_depth_2d;
@group(0) @binding(3) var ssr_surface: texture_2d<f32>;
@group(0) @binding(4) var ssr_surface_depth: texture_depth_2d;
@group(0) @binding(5) var ssr_response: texture_2d<f32>;
@group(0) @binding(6) var ssr_fallback: texture_2d<f32>;
@group(0) @binding(7) var ssr_current: texture_2d<f32>;
@group(0) @binding(8) var gi_diffuse: texture_2d<f32>;
@group(0) @binding(9) var spot_diffuse: texture_2d<f32>;
@group(0) @binding(10) var spot_depth: texture_depth_2d;
struct SpotOccluder { view_to_local:mat4x4<f32>, address:vec4<f32> };
struct SpotBounce { light_to_view:mat4x4<f32>, view_to_light:mat4x4<f32>, position_power:vec4<f32>, direction_range:vec4<f32>, color_outer:vec4<f32>, params:vec4<f32>,
    occluders:vec4<f32>, transport:vec4<f32>, meshes:array<SpotOccluder,64> };
@group(0) @binding(11) var<uniform> spot_bounce:SpotBounce;
@group(0) @binding(12) var spot_bvh:texture_2d<f32>;
@group(0) @binding(13) var spot_gather:texture_2d<f32>;
@group(0) @binding(14) var spot_relay:texture_2d<f32>;
@group(1) @binding(0) var aces_lut: texture_3d<f32>;
@group(1) @binding(1) var aces_sampler: sampler;
@group(2) @binding(0) var bloom_pyramid: texture_2d<f32>;
@group(2) @binding(1) var bloom_sampler: sampler;

fn aces_sdr(rgb: vec3<f32>) -> vec3<f32> {
    // From scene-linear Rec.709 to display-linear sRGB. An sRGB attachment
    // performs the only output encoding, after display-linear effects.
    let u = log2(vec3<f32>(1.) + 100. * clamp(rgb, vec3<f32>(0.), vec3<f32>(64.))) / log2(6401.);
    let lut_uv = (u * 48. + vec3<f32>(0.5)) / 49.;
    return textureSampleLevel(aces_lut, aces_sampler, lut_uv, 0.).rgb;
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn linear_depth(depth: f32) -> f32 {
    let near = display.lens.x;
    let far = display.lens.y;
    return near / max(1.0 - depth * (1.0 - near / far), near / far);
}

fn circle_radius(z: f32) -> f32 {
    return min(14.0, abs(z - display.lens.z) / max(z, 0.0001) * display.lens.w * display.gate.w);
}

fn distorted_pixel(pixel: vec2<i32>) -> vec2<i32> {
    let dist = display.color.z;
    if abs(dist) <= 0.0001 { return pixel; }
    let gate_min = vec2<i32>(display.gate.xy);
    let gate_max = gate_min + vec2<i32>(display.gate.zw) - 1;
    // Gate bars are not part of the lens. Work in texel-index coordinates
    // so opposite pixel centres see equal and opposite radial displacements.
    if any(pixel < gate_min) || any(pixel > gate_max) { return pixel; }
    let half_size = 0.5 * display.gate.zw;
    let offset = vec2<f32>(pixel - gate_min) + 0.5 - half_size;
    let p = offset / max(half_size, vec2<f32>(0.5));
    let shift = vec2<i32>(round(offset * (dist * dot(p, p))));
    return clamp(pixel + shift, gate_min, gate_max);
}

// Below half a pixel there is no resolvable blur. Grow the contribution
// of one fixed small disc rather than rounding individual rays on/off as
// focus crosses a pixel. Larger discs interpolate from that same footprint.
const SMALL_DISC: f32 = 1.5;
fn defocus_coverage(radius: f32) -> f32 {
    return smoothstep(0.5, SMALL_DISC, radius);
}

// Treat a rejected texel as zero weight, not black. Both ends of a
// fractional tap must pass the foreground test independently.
fn disc_tap(q: vec2i, min_depth: f32) -> vec4f {
    let valid = linear_depth(textureLoad(scene_depth, q, 0)) >= min_depth;
    return select(vec4f(0.), vec4f(textureLoad(scene, q, 0).rgb, 1.), valid);
}

fn scene_with_focus(pixel: vec2<i32>) -> vec3<f32> {
    var color = max(textureLoad(scene, pixel, 0).rgb, vec3<f32>(0.0));
    let ca = display.flare.z;
    let gate_min = vec2<i32>(display.gate.xy);
    let gate_max = gate_min + vec2<i32>(display.gate.zw) - 1;
    if ca > 0.0 && all(pixel >= gate_min) && all(pixel <= gate_max) {
        let point = vec2f(pixel) + 0.5;
        let center = display.gate.xy + 0.5 * display.gate.zw;
        let dir = (point - center) / max(display.gate.zw * 0.5, vec2f(0.5));
        let start = clamp(display.extra3.x, 0.0, 0.999);
        let fade = smoothstep(start, 1.0, length(dir));
        if fade > 0. {
            // Shift the HDR channels by fractional pixels. Clamp to the
            // outer texel centres so the filter cannot sample film bars.
            let shift = dir * ca * 4.0 * fade;
            let lo = vec2f(gate_min) + 0.5;
            let hi = vec2f(gate_max) + 0.5;
            let size = vec2f(textureDimensions(scene));
            let pr = clamp(point + shift, lo, hi) / size;
            let pb = clamp(point - shift, lo, hi) / size;
            // The linear sampler stays bound even when bloom is off.
            let red = textureSampleLevel(scene, bloom_sampler, pr, 0.).r;
            let blue = textureSampleLevel(scene, bloom_sampler, pb, 0.).b;
            color = max(vec3f(red, color.g, blue), vec3f(0.));
        }
    }
    if display.lens.w <= 0.0 { return color; }
    if any(pixel < gate_min) || any(pixel > gate_max) { return color; }
    let z = linear_depth(textureLoad(scene_depth, pixel, 0));
    let radius = circle_radius(z);
    if radius <= 0.5 { return color; }
    let min_depth = select(z * 0.80, 0., z <= display.lens.z);
    // Interpolate between the original 1.5, 2, 3 ... 14 px discs.
    // The first interval is only half a pixel wide.
    let lower = max(SMALL_DISC, floor(radius));
    let upper = ceil(radius);
    let blend = max(0., radius - lower) * select(1., 2., lower == SMALL_DISC);
    var sum = vec4f(color * 2., 2.);
    let rays = array<vec2<f32>, 12>(
        vec2<f32>(0.32, 0.0), vec2<f32>(-0.35, 0.08), vec2<f32>(0.02, 0.44),
        vec2<f32>(-0.08, -0.47), vec2<f32>(0.7, 0.22), vec2<f32>(0.5, 0.65),
        vec2<f32>(-0.54, 0.66), vec2<f32>(-0.8, 0.29), vec2<f32>(-0.72, -0.57),
        vec2<f32>(-0.23, -0.88), vec2<f32>(0.62, -0.55), vec2<f32>(0.91, -0.24));
    for (var i = 0u; i < 12u; i += 1u) {
        let ray = rays[i];
        let q = clamp(pixel + vec2i(round(ray * lower)), gate_min, gate_max);
        var tap = disc_tap(q, min_depth);
        if blend > 0. {
            let next = clamp(pixel + vec2i(round(ray * upper)), gate_min, gate_max);
            if any(q != next) {
                tap = mix(tap, disc_tap(next, min_depth), blend);
            }
        }
        sum += tap;
    }
    return mix(color, sum.rgb / sum.a, defocus_coverage(radius));
}

fn bloom_band(uv: vec2<f32>, diameter: f32) -> vec3<f32> {
    let lod = log2(max(2., display.gate.w * diameter) * 0.5);
    return textureSampleLevel(bloom_pyramid, bloom_sampler, uv, lod).rgb;
}

// A deterministic screen-space lens surface, not a change to scene lighting.
// Distinct irregular spots and a broad smudge become visible only where
// the HDR bloom pyramid contains light.
fn lens_dirt_mask(uv: vec2<f32>) -> f32 {
    let grid = uv * vec2<f32>(11.0, 8.0);
    let cell = floor(grid);
    let hash = fract(sin(dot(cell, vec2<f32>(47.13, 97.37))) * 831.7);
    let center = vec2<f32>(0.22 + hash * 0.5, 0.22 + fract(hash * 5.37) * 0.5);
    let spot = (1.0 - smoothstep(0.025, 0.14 + hash * 0.09, length(fract(grid) - center)))
        * (0.25 + 0.75 * hash);
    let smudge = 1.0 - smoothstep(0.09, 0.33, length((uv - vec2<f32>(0.41, 0.47)) * vec2<f32>(1.45, 1.0)));
    return spot * 0.73 + smudge * 0.27;
}

fn bloom_light(pixel: vec2<i32>, sensor: vec2<i32>) -> vec3<f32> {
    let budget = display.bloom.z;
    if display.bloom.x <= 0. || budget <= 0. { return vec3<f32>(0.); }
    let lo = vec2<i32>(display.gate.xy);
    let hi = lo + vec2<i32>(display.gate.zw);
    if any(pixel < lo) || any(pixel >= hi) { return vec3<f32>(0.); }
    let uv = (vec2<f32>(pixel) + 0.5) / (2. * vec2<f32>(textureDimensions(bloom_pyramid)));
    // Blend positive, filtered scales; a sparse highlight never produces the
    // separate copies left by the old ring taps.
    let core = bloom_band(uv, 0.030);
    var glow = 0.32 * core;
    if budget >= 8. {
        glow += 0.48 * bloom_band(uv, select(0.048, 0.065, budget >= 16.));
    }
    if budget >= 24. { glow += 0.20 * bloom_band(uv, 0.14); }
    if display.extra3.y > 0. {
        let gate_uv = (vec2<f32>(sensor - lo) + 0.5) / display.gate.zw;
        let scatter = bloom_band(uv, 0.18);
        glow += scatter * lens_dirt_mask(gate_uv) * display.extra3.y * vec3<f32>(1.0, 0.86, 0.70);
    }
    return glow * display.bloom.x;
}

// Three small screen-space lens ghosts. Inverse mapping samples the original
// HDR image around each ghost's source; out-of-gate samples contribute zero.
fn flare_tap(p: vec2i, w: vec4f, lo: vec2i, hi: vec2i) -> vec3f {
    // Centre the gather between the four texels, even at odd resolutions.
    // Gather order: bottom left, bottom right, top right, top left.
    let uv = vec2f(p + 1) / vec2f(textureDimensions(scene));
    let r = max(textureGather(0, scene, bloom_sampler, uv), vec4f(0.));
    let g = max(textureGather(1, scene, bloom_sampler, uv), vec4f(0.));
    let b = max(textureGather(2, scene, bloom_sampler, uv), vec4f(0.));
    let luma = 0.2126*r + 0.7152*g + 0.0722*b;
    if all(luma <= vec4f(display.flare.y)) { return vec3f(0.); }

    // Apply the knee before filtering. A clamping sampler alone would
    // duplicate bright edge texels, so mask each out-of-gate lane.
    let excess = max(luma - display.flare.y, vec4f(0.));
    let knee = smoothstep(vec4f(0.), vec4f(max(0.15, display.flare.y * 0.4)), excess);
    var gain = w * knee * min(excess, vec4f(8.)) / max(luma, vec4f(0.00001));
    if any(p < lo) || any(p >= hi) {
        let x = p.x + vec4i(0, 1, 1, 0);
        let y = p.y + vec4i(1, 1, 0, 0);
        let valid = (x >= vec4i(lo.x)) & (x <= vec4i(hi.x)) &
                    (y >= vec4i(lo.y)) & (y <= vec4i(hi.y));
        gain = select(vec4f(0.), gain, valid);
    }
    return vec3f(dot(r, gain), dot(g, gain), dot(b, gain));
}

fn lens_ghosts(pixel: vec2<i32>) -> vec3<f32> {
    if display.flare.x <= 0. { return vec3<f32>(0.); }
    let gate_size = max(display.gate.zw, vec2<f32>(1.));
    let lo = vec2<i32>(display.gate.xy);
    let hi = lo + vec2<i32>(gate_size) - 1;
    if any(pixel < lo) || any(pixel > hi) { return vec3<f32>(0.); }
    let center = vec2<f32>(lo) + (gate_size - 1.) * 0.5;
    let axes = array<f32, 3>(-0.75, -0.38, 0.54);
    let tints = array<vec3<f32>, 3>(
        vec3<f32>(0.58, 0.84, 1.), vec3<f32>(1., 0.52, 0.28), vec3<f32>(0.45, 1., 0.71));
    let weights = array<f32, 3>(0.055, 0.035, 0.018);
    let widths = array<f32, 3>(0.007, 0.015, 0.011);
    var ghost = vec3<f32>(0.);
    for (var i = 0u; i < 3u; i += 1u) {
        let source = center + (vec2<f32>(pixel) - center) / axes[i];
        let centered = (source - center) / gate_size;
        // Fade cropped sources at the edge instead of sampling the letterbox.
        let edge = 1. - smoothstep(0.42, 0.5, max(abs(centered.x), abs(centered.y)));
        if edge <= 0. { continue; }
        let delta = i32(clamp(round(gate_size.y * widths[i]), 1., 20.));
        // Keep the subpixel phase of the inverse warp. Apply the brightness
        // knee to each HDR texel before filtering: averaging first can erase
        // a small bright light against a dark background. The five kernel
        // offsets are integral, so they share one set of bilinear weights.
        let base = vec2i(floor(source));
        let f = fract(source);
        let x = vec2i(delta, 0);
        let y = vec2i(0, delta);
        let w = vec4f((1.-f.x)*f.y, f.x*f.y, f.x*(1.-f.y), (1.-f.x)*(1.-f.y));
        let rgb = 0.36 * flare_tap(base, w, lo, hi) + 0.16 * (
            flare_tap(base + x, w, lo, hi) + flare_tap(base - x, w, lo, hi) +
            flare_tap(base + y, w, lo, hi) + flare_tap(base - y, w, lo, hi));
        ghost += rgb * weights[i] * edge * tints[i];
    }
    return ghost * display.flare.x;
}

// An edge-directed spatial filter, independent of the temporal history.
fn edge_luma(rgb: vec3<f32>) -> f32 {
    return sqrt(clamp(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 4.0));
}

// Avoid injecting sharp source samples into pixels already blurred by the lens.
// Sharp areas still receive AA even with the camera's DoF switch enabled.
fn detail_visibility(pixel: vec2<i32>, step: i32) -> f32 {
    if display.lens.w <= 0.0 { return 1.; }
    var widest = 0.;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let q = pixel + vec2<i32>(x,y) * step;
            widest = max(widest, circle_radius(linear_depth(textureLoad(scene_depth, q, 0))));
            if widest >= SMALL_DISC { return 0.; }
        }
    }
    return 1. - defocus_coverage(widest);
}

fn aa_sample(pos: vec2<f32>) -> vec3<f32> {
    let p = vec2<i32>(floor(pos));
    let t = fract(pos);
    let a = mix(textureLoad(scene,p,0).rgb, textureLoad(scene,p+vec2<i32>(1,0),0).rgb,t.x);
    let b = mix(textureLoad(scene,p+vec2<i32>(0,1),0).rgb, textureLoad(scene,p+vec2<i32>(1,1),0).rgb,t.x);
    return max(mix(a,b,t.y),vec3<f32>(0.));
}

// Compact native FXAA-style filter: find the edge tangent using diagonal
// luminance and integrate subpixel samples along it. Retain our fast filter.
fn directional_spatial_aa(pixel: vec2<i32>, source: vec3<f32>) -> vec3<f32> {
    let lo = vec2<i32>(display.gate.xy) + 3;
    let hi = vec2<i32>(display.gate.xy + display.gate.zw) - 4;
    if any(pixel < lo) || any(pixel > hi) { return source; }
    let visibility = detail_visibility(pixel, 2);
    if visibility <= 0. { return source; }
    let nw = edge_luma(textureLoad(scene,pixel+vec2<i32>(-1,-1),0).rgb);
    let ne = edge_luma(textureLoad(scene,pixel+vec2<i32>(1,-1),0).rgb);
    let sw = edge_luma(textureLoad(scene,pixel+vec2<i32>(-1,1),0).rgb);
    let se = edge_luma(textureLoad(scene,pixel+vec2<i32>(1,1),0).rgb);
    let center = edge_luma(source);
    let low = min(center,min(min(nw,ne),min(sw,se)));
    let high = max(center,max(max(nw,ne),max(sw,se)));
    if high-low < max(0.045, high*0.12) { return source; }
    let edge = vec2<f32>((sw+se)-(nw+ne),(nw+sw)-(ne+se));
    let direction = edge / max(max(abs(edge.x),abs(edge.y)), 0.001);
    let base = vec2<f32>(pixel);
    let short = (aa_sample(base+direction*0.45)+aa_sample(base-direction*0.45))*0.5;
    let long = short*0.65+(aa_sample(base+direction*1.5)+aa_sample(base-direction*1.5))*0.175;
    let luma = edge_luma(long);
    return mix(source, select(long,short,luma<low || luma>high), visibility);
}

fn spatial_edge(pixel: vec2<i32>, source: vec3<f32>) -> vec3<f32> {
    if display.finish.w < 0.5 { return source; }
    if display.finish.w > 1.5 { return directional_spatial_aa(pixel, source); }
    let lo = vec2<i32>(display.gate.xy) + 1;
    let hi = vec2<i32>(display.gate.xy + display.gate.zw) - 2;
    if any(pixel < lo) || any(pixel > hi) { return source; }
    let visibility = detail_visibility(pixel, 1);
    if visibility <= 0. { return source; }
    let dx = vec2<i32>(1, 0);
    let dy = vec2<i32>(0, 1);
    let north = textureLoad(scene, pixel - dy, 0).rgb;
    let south = textureLoad(scene, pixel + dy, 0).rgb;
    let west = textureLoad(scene, pixel - dx, 0).rgb;
    let east = textureLoad(scene, pixel + dx, 0).rgb;
    let c = edge_luma(source);
    let n = edge_luma(north);
    let s = edge_luma(south);
    let w = edge_luma(west);
    let e = edge_luma(east);
    let high = max(c, max(max(n,s), max(w,e)));
    let low = min(c, min(min(n,s), min(w,e)));
    let contrast = high - low;
    if contrast < max(0.06, high * 0.16) { return source; }
    let gx = e - w;
    let gy = s - n;
    let slope = min(abs(gx), abs(gy)) / max(max(abs(gx), abs(gy)), 0.00001);
    // Keep screen-aligned lines and symmetric one-pixel details sharp.
    if slope < 0.15 { return source; }
    let x = select(west, east, abs(e - c) > abs(w - c));
    let y = select(north, south, abs(s - c) > abs(n - c));
    let opposite = (x * abs(gx) + y * abs(gy)) / max(abs(gx) + abs(gy), 0.00001);
    let amount = 0.30 * smoothstep(0.15, 0.68, slope) * visibility;
    return mix(source, max(opposite, vec3<f32>(0.0)), amount);
}

// Filter real spatial detail, not chroma. A single luminance ratio keeps
// RGB proportions intact. Resolved shutter inputs carry accumulated weight
// in alpha, unlike the regular HDR target, whose alpha holds material data.
fn detail_luma(rgb: vec3f) -> f32 {
    return max(0., dot(rgb, vec3f(0.2126, 0.7152, 0.0722)));
}
fn detail_tap(pixel: vec2i, resolved: bool) -> f32 {
    let sample = textureLoad(scene, pixel, 0);
    return detail_luma(sample.rgb) / select(1., max(sample.a, 0.00001), resolved);
}
fn sharpen_detail(pixel: vec2i, rgb: vec3f, resolved: bool) -> vec3f {
    let amount = display.flare.w;
    if amount <= 0. || display.extra3.z * display.gate.w / 1080. >= 1.5 { return rgb; }
    let lo = vec2i(display.gate.xy) + 1;
    let hi = vec2i(display.gate.xy + display.gate.zw) - 2;
    if any(pixel < lo) || any(pixel > hi) { return rgb; }
    let c = detail_luma(rgb);
    if c <= 0.0001 { return rgb; }
    let a = detail_tap(pixel-vec2i(1,0), resolved);
    let b = detail_tap(pixel+vec2i(1,0), resolved);
    let d = detail_tap(pixel-vec2i(0,1), resolved);
    let e = detail_tap(pixel+vec2i(0,1), resolved);
    let low = min(c, min(min(a,b),min(d,e)));
    let high = max(c, max(max(a,b),max(d,e)));
    let span = high-low;
    // Attenuate near-flat noise and high-contrast silhouettes. Do not
    // recreate hard stair steps at an MSAA resolve or bright HDR boundary.
    let contrast = span / (high+0.025);
    let gain = smoothstep(0.018,0.09,contrast)*(1.-smoothstep(0.55,0.94,contrast));
    let detail = (c-0.25*(a+b+d+e))*gain*amount;
    let bound = min(c*0.16,span*0.24);
    return rgb * (1.+clamp(detail,-bound,bound)/c);
}

fn pixel_noise(pixel: vec2<u32>, frame: u32) -> f32 {
    var n = (pixel.x * 1836311903u) ^ (pixel.y * 2971215073u) ^ (frame * 1597334677u);
    n = (n ^ (n >> 16u)) * 2246822519u;
    n = (n ^ (n >> 13u)) * 3266489917u;
    return f32((n ^ (n >> 16u)) & 65535u) / 65535.0 - 0.5;
}

fn depth_at(pixel: vec2<i32>) -> f32 {
    let dims = textureDimensions(scene_depth);
    let p = clamp(pixel, vec2<i32>(0), vec2<i32>(dims) - 1);
    return textureLoad(scene_depth, p, 0);
}

fn outline_view_depth(z: f32) -> f32 {
    if display.midtones.w > 0.5 { return mix(display.lens.x, display.lens.y, z); }
    return linear_depth(z);
}

// One-sided ink: darken only the foreground side of a visible depth step.
// Gate-clamped cardinal taps never see a fake discontinuity at the film edge.
fn with_depth_outline(pixel: vec2<i32>, color: vec3<f32>) -> vec3<f32> {
    let strength = display.extra3.w;
    if strength <= 0.0 { return color; }
    let lo = vec2<i32>(display.gate.xy);
    let hi = lo + vec2<i32>(display.gate.zw) - vec2<i32>(1);
    if any(pixel < lo) || any(pixel > hi) { return color; }
    let center_z = depth_at(pixel);
    if center_z >= 1.0 { return color; }
    let reach = max(1, i32(round(display.gate.w / 720.0)));
    let horizontal = vec2<i32>(reach, 0);
    let vertical = vec2<i32>(0, reach);
    let farthest = max(
        max(depth_at(clamp(pixel + horizontal, lo, hi)), depth_at(clamp(pixel - horizontal, lo, hi))),
        max(depth_at(clamp(pixel + vertical, lo, hi)), depth_at(clamp(pixel - vertical, lo, hi))),
    );
    let foreground = outline_view_depth(center_z);
    let gap = (outline_view_depth(farthest) - foreground) / max(foreground, 0.1);
    return color * (1.0 - strength * smoothstep(0.015, 0.065, gap));
}

// Reconstruct in the same camera coordinates as the beauty pass, including
// a cropped gate and the current temporal subpixel projection translation.
fn inside_gate(pixel: vec2<i32>) -> bool {
    let lo = vec2<i32>(display.gate.xy);
    return all(pixel >= lo) && all(pixel < lo + vec2<i32>(display.gate.zw));
}

fn view_pos(pixel: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(pixel) + 0.5 - display.gate.xy) / display.gate.zw;
    let ndc = vec2<f32>(2. * uv.x - 1., 1. - 2. * uv.y) - display.projection.zw;
    let z = outline_view_depth(depth);
    let span = select(z, 1., display.midtones.w > 0.5);
    return vec3<f32>(ndc * display.projection.xy * span, -z);
}

fn project_uv(p: vec3<f32>) -> vec2<f32> {
    let span = select(max(-p.z, 0.0001), 1., display.midtones.w > 0.5);
    let ndc = p.xy / (display.projection.xy * span) + display.projection.zw;
    return vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
}

fn valid_depth(d: f32) -> bool { return d >= 0. && d < 1.; }

fn view_direction(p: vec3<f32>) -> vec3<f32> {
    return select(normalize(-p), vec3<f32>(0., 0., 1.), display.midtones.w > 0.5);
}

// At depth boundaries choose the contiguous side rather than differentiating
// across the silhouette or a sky/letterbox sample. Orient toward the camera.
struct ViewTangent {
    contiguous: vec3<f32>,
    opposite: vec3<f32>,
    both_valid: bool,
    step: i32,
}

fn view_tangent(pixel: vec2<i32>, p: vec3<f32>, axis: vec2<i32>) -> ViewTangent {
    var negative = vec3<f32>(0.);
    var positive = vec3<f32>(0.);
    var ne = 1e20;
    var pe = 1e20;
    if inside_gate(pixel - axis) {
        let d = depth_at(pixel - axis);
        if valid_depth(d) {
            negative = p - view_pos(pixel - axis, d);
            ne = abs(negative.z);
        }
    }
    if inside_gate(pixel + axis) {
        let d = depth_at(pixel + axis);
        if valid_depth(d) {
            positive = view_pos(pixel + axis, d) - p;
            pe = abs(positive.z);
        }
    }
    return ViewTangent(select(positive, negative, ne < pe),
                       select(negative, positive, ne < pe), max(ne,pe) < 1e20,
                       select(1,-1,ne < pe));
}

struct ViewPlane {
    normal: vec3<f32>,
    inward: vec2<i32>,
}

// Reuse normal recovery's four depths. If the opposite neighbor isn't on
// this plane, point inward to the contiguous side for color validation.
fn view_plane(pixel: vec2<i32>, p: vec3<f32>, tolerance: f32) -> ViewPlane {
    let a = view_tangent(pixel, p, vec2<i32>(1,0));
    let b = view_tangent(pixel, p, vec2<i32>(0,1));
    let raw = cross(a.contiguous,b.contiguous);
    let norm = length(raw);
    if norm < 1e-12 { return ViewPlane(vec3<f32>(0.),vec2<i32>(0)); }
    let n = raw / norm;
    let inward = vec2<i32>(
        select(a.step,0,a.both_valid && abs(dot(a.opposite,n)) <= tolerance),
        select(b.step,0,b.both_valid && abs(dot(b.opposite,n)) <= tolerance));
    return ViewPlane(select(-n, n, dot(n, view_direction(p)) >= 0.),inward);
}

fn view_normal(pixel: vec2<i32>, p: vec3<f32>) -> vec3<f32> {
    return view_plane(pixel,p,0.).normal;
}

// Negative distance means the ray is still in front of visible geometry.
// Reject clear depth (including sky) and do not clamp outside the picture.
fn ray_gap(p: vec3<f32>, uv: vec2<f32>) -> f32 {
    if any(uv < vec2<f32>(0.)) || any(uv >= vec2<f32>(1.)) { return -1e20; }
    let sp = vec2<i32>(display.gate.xy + uv * display.gate.zw);
    let d = depth_at(sp);
    if !valid_depth(d) { return -1e20; }
    return -p.z - outline_view_depth(d);
}

fn ssr_decode_normal(encoded: vec2<f32>) -> vec3<f32> {
    let xy=encoded*2.-1.;
    let z=1.-abs(xy.x)-abs(xy.y);
    let sn=select(vec2<f32>(-1.),vec2<f32>(1.),xy>=vec2<f32>(0.));
    return normalize(vec3<f32>(select((1.-abs(xy.yx))*sn,xy,z>=0.),z));
}

// A bounded deterministic cone-footprint approximation. Sample a continuous
// screen footprint around the refined hit, but only accept texels belonging
// to the local hit plane. Missing samples retain probe lighting, rather than
// smearing unrelated foreground geometry across a glossy reflection.
fn ssr_plane_weight(q:vec2<i32>,center:vec3<f32>,normal:vec3<f32>,tolerance:f32) -> f32 {
    if !inside_gate(q) {return 0.;}
    let z=depth_at(q);
    if !valid_depth(z) {return 0.;}
    let separation=abs(dot(view_pos(q,z)-center,normal));
    return 1.-smoothstep(tolerance*0.4,tolerance,separation);
}

// Reprojection tracks receiver geometry, not the independent path of a
// reflected source. Large changes at a source texel must use current
// radiance, while small changes can still benefit from scene history.
fn ssr_source_radiance(q:vec2<i32>) -> vec3<f32> {
    let accumulated=max(textureLoad(scene,q,0).rgb,vec3<f32>(0.));
    if display.extra.w<0.5 {return accumulated;}
    let current=max(textureLoad(ssr_current,q,0).rgb,vec3<f32>(0.));
    let delta=abs(current-accumulated);
    let magnitude=max(max(current,accumulated),vec3<f32>(0.05));
    let relative=delta/magnitude;
    let reactive=0.85*smoothstep(0.04,0.20,max(relative.x,max(relative.y,relative.z)));
    return mix(accumulated,current,reactive);
}

fn ssr_plane_bilinear(pos:vec2<f32>,center:vec3<f32>,normal:vec3<f32>,
                      tolerance:f32) -> vec4<f32> {
    let lo=vec2<i32>(floor(pos));
    let f=fract(pos);
    var result=vec4<f32>(0.);
    for (var y=0; y<2; y+=1) {
        for (var x=0; x<2; x+=1) {
            let q=lo+vec2<i32>(x,y);
            var plane=ssr_plane_weight(q,center,normal,tolerance);
            if plane<=0. {continue;}
            // Resolved MSAA color can mix two depth layers although nearest
            // depth still reports the foreground. Erode one pixel at a
            // discontinuity before trusting its color for rough reflections.
            if display.extra.z>0.5 {
                plane=min(plane,ssr_plane_weight(q+vec2<i32>(1,0),center,normal,tolerance));
                plane=min(plane,ssr_plane_weight(q+vec2<i32>(-1,0),center,normal,tolerance));
                plane=min(plane,ssr_plane_weight(q+vec2<i32>(0,1),center,normal,tolerance));
                plane=min(plane,ssr_plane_weight(q+vec2<i32>(0,-1),center,normal,tolerance));
                if plane<=0. {continue;}
            }
            let wx=select(1.-f.x,f.x,x==1);
            let wy=select(1.-f.y,f.y,y==1);
            let weight=wx*wy*plane;
            result+=vec4<f32>(ssr_source_radiance(q)*weight,weight);
        }
    }
    return result;
}

// Estimate the receiver pixel's projected reflection footprint on the same
// accepted hit plane. Two local differentials avoid tracing additional full
// screen rays. Clamp their extent; unmatched taps use probe radiance.
fn ssr_hit_differential(offset:vec2<f32>,p:vec3<f32>,geometric:vec3<f32>,n:vec3<f32>,
                        hit_center:vec3<f32>,hit_normal:vec3<f32>,bias:f32,
                        center_uv:vec2<f32>) -> vec2<f32> {
    let ortho=display.midtones.w>0.5;
    let delta=vec2<f32>(2.,-2.)*display.projection.xy*offset/display.gate.zw;
    let eye=select(vec3<f32>(0.),vec3<f32>(p.xy+delta,0.),ortho);
    let dir=select(normalize(p+vec3<f32>(delta*(-p.z),0.)),vec3<f32>(0.,0.,-1.),ortho);
    let denom=dot(dir,geometric);
    if abs(denom)<0.05 {return vec2<f32>(0.);}
    let t=dot(p-eye,geometric)/denom;
    if t<=0. {return vec2<f32>(0.);}
    let origin=eye+dir*t+geometric*bias;
    let reflected=reflect(dir,n);
    let hit_denom=dot(reflected,hit_normal);
    if abs(hit_denom)<0.05 {return vec2<f32>(0.);}
    let travel=dot(hit_center-origin,hit_normal)/hit_denom;
    if travel<=0. {return vec2<f32>(0.);}
    let hit=origin+reflected*travel;
    if -hit.z<=display.lens.x {return vec2<f32>(0.);}
    let delta_screen=(project_uv(hit)-center_uv)*display.gate.zw;
    return delta_screen*min(1.,4./max(length(delta_screen),0.0001));
}

fn ssr_guard() -> bool { return true; }

fn ssr_rough_radiance(hit_pixel:vec2<i32>,hit_uv:vec2<f32>,roughness:f32,
                      travel:f32,footprint:f32,dx:vec2<f32>,dy:vec2<f32>) -> vec4<f32> {
    // Roughness is perceptual; GGX alpha = roughness squared. Convert a
    // compact angular footprint into screen pixels at the actual hit depth.
    let radius=clamp(0.45*roughness*roughness*travel/max(footprint,0.0001),0.,12.);
    let blend=smoothstep(0.10,0.20,roughness)*smoothstep(0.65,1.5,radius);
    let center=view_pos(hit_pixel,depth_at(hit_pixel));
    let normal=view_normal(hit_pixel,center);
    if dot(normal,normal)<0.5 {
        // An isolated texel (e.g. a wire against the sky) has no plane
        // with which to validate neighbours. Trust only its own bilinear
        // footprint, not a full-strength nearest sample. Uncovered weight
        // retains the receiver's existing directional probe contribution.
        let offset = display.gate.xy + hit_uv * display.gate.zw - (vec2<f32>(hit_pixel) + 0.5);
        let tent = max(vec2<f32>(0.), 1. - abs(offset));
        let weight = tent.x * tent.y;
        return vec4<f32>(ssr_source_radiance(hit_pixel),select(1., weight, ssr_guard()));
    }
    let tolerance=max(0.006,footprint*0.6);
    let pos=display.gate.xy+hit_uv*display.gate.zw-0.5;
    // Interpolate at the actual fractional hit, even on a mirror. Retain
    // only depth-compatible bilinear taps and keep their coverage, so
    // disoccluded parts fade to the existing reflection environment.
    var central=ssr_plane_bilinear(pos,center,normal,tolerance);
    let minification=smoothstep(0.75,1.5,max(length(dx),length(dy)));
    if minification>0.0001 && blend<0.999 {
        var aa=vec4<f32>(0.);
        for (var y=-1; y<=1; y+=2) {
            for (var x=-1; x<=1; x+=2) {
                aa+=ssr_plane_bilinear(pos+(dx*f32(x)+dy*f32(y))*0.25,center,normal,tolerance);
            }
        }
        central=mix(central,aa*0.25,minification);
    }
    if blend<=0.0001 {
        return vec4<f32>(central.rgb/max(central.w,0.0001),central.w);
    }
    // Fixed concentric kernel; unlike per-frame stochastic rotation this
    // has no random flicker. Nine inner taps and four outer taps.
    let offsets=array<vec2<f32>,13>(
        vec2<f32>(0.), vec2<f32>(0.47,0.17), vec2<f32>(-0.47,-0.17),
        vec2<f32>(-0.17,0.47), vec2<f32>(0.17,-0.47),
        vec2<f32>(0.30,0.64),vec2<f32>(-0.30,-0.64),
        vec2<f32>(-0.64,0.30),vec2<f32>(0.64,-0.30),
        vec2<f32>(0.86,0.31),vec2<f32>(-0.86,-0.31),
        vec2<f32>(-0.31,0.86),vec2<f32>(0.31,-0.86));
    var gathered=vec4<f32>(0.);
    var total=0.;
    for (var i=0u;i<13u;i+=1u) {
        let o=offsets[i];
        let weight=exp(-2.0*dot(o,o));
        gathered+=ssr_plane_bilinear(pos+o*radius,center,normal,tolerance)*weight;
        total+=weight;
    }
    let support=clamp(gathered.w/max(total,0.0001),0.,1.);
    let confidence=mix(central.w,support,blend);
    // Interpolate covered radiance, not two independently normalized values.
    let covered=mix(central.rgb,gathered.rgb/max(total,0.0001),blend);
    return vec4<f32>(covered/max(confidence,0.0001),confidence);
}

fn ssr(pixel: vec2<i32>, color: vec3<f32>) -> vec3<f32> {
    let strength = clamp(display.extra.x, 0., 1.);
    if strength <= 0.0001 || !inside_gate(pixel) { return color; }
    let d = depth_at(pixel);
    if !valid_depth(d) { return color; }
    let p = view_pos(pixel, d);
    let limit=clamp(display.extra.y,0.,1.);
    if limit<=0. {return color;}
    let info=textureLoad(ssr_surface,pixel,0);
    if info.w<=0. || info.z>=limit { return color; }
    let rough_fade=1.-smoothstep(max(0.,limit-0.15),limit,info.z);
    let footprint = 2. * display.projection.y *
        select(-p.z,1.,display.midtones.w > 0.5) / display.gate.w;
    let center_depth=textureLoad(ssr_surface_depth,pixel,0);
    // Center geometry must agree with the foreground resolved sample.
    if !valid_depth(center_depth) || abs(outline_view_depth(center_depth)+p.z)>max(0.004,footprint*1.5) {return color;}
    let geometric=view_normal(pixel,p);
    if dot(geometric,geometric)<0.5 {return color;}
    let n=ssr_decode_normal(info.xy);
    let v=view_direction(p);
    if dot(n,v)<=0. {return color;}
    let r=reflect(-v,n);
    if dot(r,geometric)<=0. {return color;}
    let origin=p+geometric*max(0.001,footprint*0.2);
    var stride = max(0.005, footprint * 0.5);
    var distance = stride;
    var previous = 0.;
    var previous_gap = -1.;
    // Preserve all 48 geometric endpoints and the original maximum reach.
    // A long step can skip over an entire post or window frame before the
    // crossing test runs. Subdivide only spans wide in projected pixels.
    let ssr_budget = 3u;
    var endpoint = distance;
    var step_size = stride;
    var remaining = 1u;
    var intervals = 1u;
    for (var i = 0u; i < 48u * ssr_budget; i += 1u) {
        let ray = origin + r * distance;
        if -ray.z < display.lens.x || -ray.z >= display.lens.y { break; }
        let uv = project_uv(ray);
        if any(uv < vec2<f32>(0.)) || any(uv >= vec2<f32>(1.)) { break; }
        let sp = vec2<i32>(display.gate.xy + uv * display.gate.zw);
        let gap = ray_gap(ray, uv);
        if gap >= 0. && previous_gap < 0. && any(sp != pixel) {
            // Refine the front/behind crossing. A depth discontinuity is not a
            // hit if its final depth separation exceeds the surface thickness.
            var low = previous;
            var high = distance;
            for (var j = 0; j < 7; j += 1) {
                let mid = (low + high) * 0.5;
                let test = origin + r * mid;
                if ray_gap(test, project_uv(test)) >= 0. { high = mid; }
                else { low = mid; }
            }
            let hit = origin + r * high;
            let hit_uv = project_uv(hit);
            let hit_pixel = vec2<i32>(display.gate.xy + hit_uv * display.gate.zw);
            let hit_gap = ray_gap(hit, hit_uv);
            let hit_footprint = 2. * display.projection.y *
                select(-hit.z,1.,display.midtones.w > 0.5) / display.gate.w;
            let thickness = max(0.015, hit_footprint * 1.5);
            if hit_gap >= 0. && hit_gap <= thickness && inside_gate(hit_pixel)
                && any(hit_pixel != pixel) && high > footprint {
                // The depth march brackets a raster depth sample. Intersect
                // the local hit plane to remove that sample-center staircase.
                // Keep the correction bounded and reject a different depth layer.
                var sample_uv=hit_uv;
                var sample_pixel=hit_pixel;
                var sample_travel=high;
                var dx=vec2<f32>(0.);
                var dy=vec2<f32>(0.);
                let center=view_pos(hit_pixel,depth_at(hit_pixel));
                let plane=view_normal(hit_pixel,center);
                let denom=dot(r,plane);
                if dot(plane,plane)>0.5 && abs(denom)>0.05 {
                    let t=dot(center-origin,plane)/denom;
                    let max_correction=2.*hit_footprint/max(abs(denom),0.15);
                    if t>footprint && abs(t-high)<=max_correction {
                        let refined=origin+r*t;
                        let uv2=project_uv(refined);
                        if all(uv2>=vec2<f32>(0.)) && all(uv2<vec2<f32>(1.)) &&
                           length((uv2-hit_uv)*display.gate.zw)<=1.5 {
                            let q=vec2<i32>(display.gate.xy+uv2*display.gate.zw);
                            if any(q!=pixel) && ssr_plane_weight(q,center,plane,max(0.006,hit_footprint*0.6))>0.5 {
                                sample_uv=uv2;
                                sample_pixel=q;
                                sample_travel=t;
                                if info.z<0.2 {
                                    let bias=max(0.001,footprint*0.2);
                                    dx=ssr_hit_differential(vec2<f32>(1.,0.),p,geometric,n,center,plane,bias,uv2);
                                    dy=ssr_hit_differential(vec2<f32>(0.,1.),p,geometric,n,center,plane,bias,uv2);
                                }
                            }
                        }
                    }
                }
                let edge = min(sample_uv, 1. - sample_uv);
                let fade = smoothstep(0., 0.035, min(edge.x, edge.y));
                let filtered=ssr_rough_radiance(sample_pixel,sample_uv,info.z,sample_travel,hit_footprint,dx,dy);
                let radiance=filtered.rgb;
                let response=textureLoad(ssr_response,pixel,0).rgb;
                let fallback=min(color,max(textureLoad(ssr_fallback,pixel,0).rgb,vec3<f32>(0.)));
                let confidence=fade*rough_fade*strength*filtered.w;
                // The scene and fallback are already exposed. Replace only
                // the directional environment lobe; no second exposure or
                // Fresnel multiplication on the removed probe contribution.
                return max(color+confidence*(radiance*response-fallback),vec3<f32>(0.));
            }
        }
        previous = distance;
        previous_gap = gap;
        remaining -= 1u;
        if remaining == 0u {
            if intervals == 48u { break; }
            intervals += 1u;
            stride *= 1.13;
            endpoint += stride;
            let ahead = origin + r * endpoint;
            let span = abs(project_uv(ahead) - uv) * display.gate.zw;
            // Clamp in float before conversion for rays approaching the eye.
            let pixels = max(span.x, span.y);
            let spacing = select(4., 0.5, ssr_budget > 3u);
            remaining = u32(clamp(ceil(pixels / spacing), 1., f32(ssr_budget)));
            step_size = stride / f32(remaining);
        }
        distance = select(distance + step_size, endpoint, remaining == 1u);
    }
    // Misses retain the forward-shaded environment/probe reflection.
    return color;
}

fn film_curve(rgb: vec3<f32>, film: vec4<f32>) -> vec3<f32> {
    // film = toe, shoulder, black clip, white clip
    let span = max(film.w - film.z, 0.0001);
    let x = clamp((rgb - vec3<f32>(film.z)) / span, vec3<f32>(0.0), vec3<f32>(1.0));
    let luma = dot(x, vec3<f32>(0.2126, 0.7152, 0.0722));
    let toe = max(1.0 + film.x, 0.05);
    let shoulder = max(1.0 + film.y, 0.05);
    let low = pow(luma, toe);
    let high = 1.0 - pow(1.0 - luma, shoulder);
    let curved = mix(low, high, luma);
    return x * (curved / max(luma, 0.00001));
}

fn range_grade(rgb: vec3<f32>, shadows: vec3<f32>, midtones: vec3<f32>, highlights: vec3<f32>) -> vec3<f32> {
    let luma = clamp(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    let low = 1.0 - smoothstep(0.0, 0.5, luma);
    let high = smoothstep(0.5, 1.0, luma);
    let mid = max(1.0 - low - high, 0.0);
    return max(
        rgb
            * mix(vec3<f32>(1.0), shadows, low)
            * mix(vec3<f32>(1.0), midtones, mid)
            * mix(vec3<f32>(1.0), highlights, high),
        vec3<f32>(0.0),
    );
}

// A one-bounce screen-space estimate, with bounded projected source area.
// Visible source planes must face the receiver. Missing taps represent
// missing solid angle, not permission to amplify the surviving samples.
fn ssgi(pixel: vec2<i32>, color: vec3<f32>) -> vec3<f32> {
    // Negative strength is emitted only by the native A/B test harness.
    let legacy=display.extra2.x<0.;
    let strength = clamp(abs(display.extra2.x), 0.0, 1.0);
    if strength <= 0.0001 || !inside_gate(pixel) { return color; }
    let center_depth = depth_at(pixel);
    if !valid_depth(center_depth) { return color; }
    let center = view_pos(pixel, center_depth);
    var response=vec3<f32>(1.);
    if !legacy {
        let material=textureLoad(gi_diffuse,pixel,0);
        let material_depth=textureLoad(ssr_surface_depth,pixel,0);
        let footprint=2.*display.projection.y*select(-center.z,1.,display.midtones.w>0.5)/display.gate.w;
        if material.a<=0. || !valid_depth(material_depth) ||
            abs(outline_view_depth(material_depth)+center.z)>max(0.004,footprint*1.5) {return color;}
        response=material.rgb;
        if max(response.r,max(response.g,response.b))<=0. {return color;}
    }
    let normal = view_normal(pixel, center);
    if dot(normal,normal) < 0.5 { return color; }
    let radius = clamp(display.extra2.y, 1.0, 64.0);
    // A parallel projection has no distance-dependent magnification. Use
    // the focus distance of a matching 45-degree orbit view, not eye depth.
    let scale = select(abs(center.z), display.projection.y / tan(radians(22.5)),
                       display.midtones.w > 0.5);
    let max_distance = max(scale * 0.25, 0.25);
    let low = vec2<i32>(display.gate.xy);
    let high = vec2<i32>(display.gate.xy + display.gate.zw) - vec2<i32>(1);
    var bounce = vec3<f32>(0.0);
    var total = 0.0;
    // Golden-angle spiral keeps successive taps decorrelated.
    for (var k = 0; k < 8; k = k + 1) {
        let angle = f32(k) * 2.3999632;
        let reach = radius * sqrt((f32(k) + 0.5) / 8.0);
        let offset = vec2<i32>(vec2<f32>(cos(angle), sin(angle)) * reach);
        let sp = select(pixel+offset,clamp(pixel+offset,low,high),legacy);
        if !inside_gate(sp) {continue;}
        let d = depth_at(sp);
        if d <= 0.0 || d >= 1.0 { continue; }
        let sample_position = view_pos(sp, d);
        let delta = sample_position - center;
        let distance = length(delta);
        if distance < 0.0001 || distance > max_distance { continue; }
        let direction=delta/distance;
        let cosine = max(dot(direction, normal), 0.0);
        if cosine <= 0.0 { continue; }
        var weight = cosine / (1.0 + distance * distance);
        var inward=vec2<i32>(0);
        if !legacy {
            let footprint=2.*display.projection.y*select(-sample_position.z,1.,display.midtones.w>0.5)/display.gate.w;
            if distance<max(0.002,footprint*1.5) {continue;}
            let tolerance=max(0.002,footprint*0.5);
            let source_plane=view_plane(sp,sample_position,tolerance);
            let source_normal=source_plane.normal;
            let outgoing=max(dot(-direction,source_normal),0.);
            if outgoing<=0. || dot(source_normal,source_normal)<0.5 {continue;}
            if display.extra.z>0.5 {
                inward=source_plane.inward;
                // At corners the diagonal was not part of the normal stencil.
                if all(inward!=vec2<i32>(0)) &&
                   ssr_plane_weight(sp+inward,sample_position,source_normal,tolerance)<=0. {continue;}
            }
            let facing=max(dot(source_normal,view_direction(sample_position)),0.15);
            // Uniform screen-disk taps approximate projected differential
            // area; divide by camera foreshortening to estimate patch area.
            // Pi cancels in disk area / Lambert's pi. Cap singular estimates.
            let area=(radius*footprint)*(radius*footprint)/8./facing;
            weight=min(cosine*outgoing*area/max(distance*distance,0.000004),0.25);
            weight*=1.-smoothstep(max_distance*0.65,max_distance,distance);
            if weight<=0.00001 {continue;}
            // A visible near-depth blocker along the segment is evidence
            // against transport. Wider gaps are uncertain in screen space.
            var blocked=false;
            for (var j=1; j<=3; j+=1){
                let p=mix(center,sample_position,f32(j)*0.25);
                let uv=project_uv(p);
                let q=vec2<i32>(display.gate.xy+uv*display.gate.zw);
                if !inside_gate(q){blocked=true;break;}
                let z=depth_at(q);
                if valid_depth(z){
                    let gap=-p.z-outline_view_depth(z);
                    let thickness=max(0.012,footprint*2.);
                    if gap>thickness && gap<max(0.12,footprint*8.){blocked=true;break;}
                }
            }
            if blocked {continue;}
        }
        // Resolved MSAA color mixes layers but depth keeps only the nearest.
        // Bound the mixed color by the source interior instead of discarding
        // all silhouette energy. Never amplify or copy brighter neighbors.
        var radiance=textureLoad(scene,sp,0).rgb;
        if any(inward!=vec2<i32>(0)) {
            radiance=min(radiance,textureLoad(scene,sp+inward,0).rgb);
        }
        bounce += max(radiance,vec3<f32>(0.)) * weight;
        total += weight;
    }
    if total <= 0.0001 { return color; }
    return color + response * bounce / select(max(1.,total),total,legacy) * strength;
}

// Fixed 4x4 quadrature over the 64x64 light-space capture. The geometry
// and material cache sees off-camera casters; its second leg is conservative
// depth evidence, not a scene ray trace.
fn spot_view_point(pixel:vec2<i32>,depth:f32)->vec3<f32>{
    let size=vec2<f32>(textureDimensions(spot_depth));
    let ndc=((vec2<f32>(pixel)+0.5)/size)*vec2<f32>(2.,-2.)+vec2<f32>(-1.,1.);
    let p=spot_bounce.light_to_view*vec4<f32>(ndc,depth,1.);
    return p.xyz/p.w;
}
fn spot_pixel(point:vec3<f32>)->vec2<i32>{
    let p=spot_bounce.view_to_light*vec4<f32>(point,1.);
    if p.w<=0. || p.z<0. || p.z>=p.w {return vec2<i32>(-1);}
    let uv=p.xy/p.w*vec2<f32>(0.5,-0.5)+0.5;
    if any(uv<vec2<f32>(0.)) || any(uv>=vec2<f32>(1.)){return vec2<i32>(-1);}
    return vec2<i32>(uv*vec2<f32>(textureDimensions(spot_depth)));
}
fn spot_bvh_texel(index:u32)->vec4<f32>{
    let width=textureDimensions(spot_bvh).x;
    return textureLoad(spot_bvh,vec2<i32>(i32(index%width),i32(index/width)),0);
}
fn spot_bvh_aabb(o:vec3<f32>,inverse:vec3<f32>,parallel:vec3<bool>,lo:vec3<f32>,hi:vec3<f32>,margin:f32)->bool{
    // Parallel components are tested explicitly; reciprocals are computed
    // once per instance rather than repeating three divisions per node.
    if any(select(vec3<bool>(false),o<lo,parallel)) ||
        any(select(vec3<bool>(false),o>hi,parallel)){return false;}
    let a=(lo-o)*inverse;let b=(hi-o)*inverse;
    let en=select(min(a,b),vec3<f32>(-1e20),parallel);
    let ex=select(max(a,b),vec3<f32>(1e20),parallel);
    return max(margin,max(en.x,max(en.y,en.z)))<=min(1.-margin,min(ex.x,min(ex.y,ex.z)));
}
fn spot_bvh_triangle(o:vec3<f32>,ray:vec3<f32>,address:u32,margin:f32)->bool {
    let a=spot_bvh_texel(address).xyz;let b=spot_bvh_texel(address+1u).xyz;let c=spot_bvh_texel(address+2u).xyz;
    let e1=b-a;let e2=c-a;let h=cross(ray,e2);let det=dot(e1,h);
    if abs(det)<=1e-8{return false;}
    let inv=1./det;let s=o-a;let u=dot(s,h)*inv;
    if u<0.||u>1.{return false;}
    let q=cross(s,e1);let v=dot(ray,q)*inv;
    if v<0.||u+v>1.{return false;}
    let t=dot(e2,q)*inv;
    return t>margin&&t<1.-margin;
}
fn spot_bvh_visible(center:vec3<f32>,source:vec3<f32>)->bool{
    // Global visit budget across instances. On exhaustion visibility is
    // unknown, NOT permission to leak light through an opaque blocker.
    // Preserve the original endpoint tolerance up to eight metres.
    // Beyond that distance never discard more than 8 cm at either end.
    let margin=0.08/max(8.,distance(center,source));
    var remaining=384u;
    for(var i=0u;i<u32(spot_bounce.occluders.x);i+=1u){
        let mesh=spot_bounce.meshes[i];
        let o=(mesh.view_to_local*vec4<f32>(center,1.)).xyz;
        let ray=(mesh.view_to_local*vec4<f32>(source-center,0.)).xyz;
        let parallel=abs(ray)<vec3<f32>(1e-8);
        let inverse=1./select(ray,vec3<f32>(1.),parallel);
        let nodes=u32(mesh.address.x);let count=u32(mesh.address.y);let triangles=u32(mesh.address.z);
        var node=0u;
        while node<count{
            if remaining==0u{return false;}remaining-=1u;
            let lo=spot_bvh_texel(nodes+2u*node);let hi=spot_bvh_texel(nodes+2u*node+1u);
            let escape=u32(lo.w);
            if !spot_bvh_aabb(o,inverse,parallel,lo.xyz,hi.xyz,margin){node=escape;continue;}
            if hi.w<0.{node+=1u;continue;}
            // Three low bits store count minus one; see leaf_key on the CPU.
            let key=u32(hi.w);let first=key/8u;let len=key%8u+1u;
            for(var j=0u;j<len;j+=1u){
                if spot_bvh_triangle(o,ray,triangles+3u*(first+j),margin){return false;}
            }
            node=escape;
        }
    }
    return true;
}
fn spot_segment_visible(center:vec3<f32>,source:vec3<f32>,footprint:f32)->bool {
    // A surface between the camera and a ray sample is not necessarily
    // between the reflector and receiver. Trust bounded triangle visibility
    // when complete; missing geometry still needs the conservative veto.
    if spot_bounce.occluders.y>1.5 {return spot_bvh_visible(center,source);}
    // Reject supported depth blockers before the more expensive BVH.
    for(var j=1;j<=5;j+=1){
        let p=mix(center,source,f32(j)/6.);
        if p.z<0. {
            let q=vec2<i32>(display.gate.xy+project_uv(p)*display.gate.zw);
            if inside_gate(q){
                let d=depth_at(q);
                if valid_depth(d){
                    let gap=-p.z-outline_view_depth(d);
                    let px=2.*display.projection.y*select(-p.z,1.,display.midtones.w>0.5)/display.gate.w;
                    if gap>max(0.012,px*2.) && gap<max(0.12,px*8.) {return false;}
                }
            }
        }
        let t=spot_pixel(p);
        if all(t>=vec2<i32>(0)){
            let d=textureLoad(spot_depth,t,0);
            if valid_depth(d){
                let hit=spot_view_point(t,d);
                let gap=length(p-spot_bounce.position_power.xyz)-length(hit-spot_bounce.position_power.xyz);
                if gap>max(0.025,footprint*1.2) && gap<max(0.20,footprint*4.) {return false;}
            }
        }
    }
    return spot_bvh_visible(center,source);
}
fn spot_source_pixel(x:i32,y:i32,grid:i32,edge:vec2<i32>)->vec2<i32>{
    let stride=edge/grid;
    // One source per cell; stagger both axes, clamping the outer
    // ring for depth derivatives. No frame-varying jitter.
    // Four deterministic strata for complete groups of movie samples.
    // Zero phase preserves the preview for unpaired samples.
    let frame_phase=i32(spot_bounce.occluders.z);
    let tile_shift=vec2<i32>(4*(frame_phase%2),4*(frame_phase/2));
    let phase=(vec2<i32>(7-y,x)+tile_shift)%vec2<i32>(8);
    return clamp(vec2<i32>(x,y)*stride+select(stride/2,phase,grid==8),vec2<i32>(1),edge-2);
}

fn spot_footprint(r:f32,width:i32)->f32{
    return 2.*r*sqrt(max(0.,1.-spot_bounce.color_outer.w*spot_bounce.color_outer.w))/max(spot_bounce.color_outer.w,0.05)/f32(width);
}

// Reconstruct the same oriented patch for emitting and receiving light.
fn spot_source_plane(t:vec2<i32>,footprint:f32,toward:vec3<f32>)->vec4<f32>{
    let lx=textureLoad(spot_depth,t-vec2<i32>(1,0),0);
    let rx=textureLoad(spot_depth,t+vec2<i32>(1,0),0);
    let uy=textureLoad(spot_depth,t-vec2<i32>(0,1),0);
    let dy=textureLoad(spot_depth,t+vec2<i32>(0,1),0);
    if !valid_depth(lx)||!valid_depth(rx)||!valid_depth(uy)||!valid_depth(dy){return vec4<f32>(0.);}
    let dx=(spot_view_point(t+vec2<i32>(1,0),rx)-spot_view_point(t-vec2<i32>(1,0),lx))*0.5;
    let dv=(spot_view_point(t+vec2<i32>(0,1),dy)-spot_view_point(t-vec2<i32>(0,1),uy))*0.5;
    let raw=cross(dx,dv);let area=length(raw);

    if area<1e-9 || max(length(dx),length(dv))>max(0.04,footprint*4.){return vec4<f32>(0.);}
    var n=raw/area;
    if dot(n,toward)<0.{n=-n;}
    return vec4<f32>(n,area);
}

fn spot_incident(center:vec3<f32>,normal:vec3<f32>,first_leg:bool)->vec3<f32>{
    let lamp=spot_bounce.position_power.xyz;
    let range=spot_bounce.direction_range.w;
    let reach=min(range,spot_bounce.transport.x);
    let edge=vec2<i32>(textureDimensions(spot_depth));
    let grid=select(4,8,spot_bounce.occluders.y>0.5);
    let stride=edge/grid;
    var bounce=vec3<f32>(0.);
    var support=0.;
    for(var y=0;y<grid;y+=1){for(var x=0;x<grid;x+=1){
        let t=spot_source_pixel(x,y,grid,edge);
        let depth=textureLoad(spot_depth,t,0);
        var albedo=textureLoad(spot_diffuse,t,0);
        if !valid_depth(depth)||albedo.a<=0.||(grid==4&&max(albedo.r,max(albedo.g,albedo.b))<=0.){continue;}
        let p=spot_view_point(t,depth);
        let delta=p-center;let dist=length(delta);
        if dist<0.025||dist>=reach{continue;}
        let dir=delta/dist;let rec=max(dot(dir,normal),0.);
        if rec<=0.{continue;}
        // The screen gather owns a source which is actually visible in the
        // camera image. Avoid double-counting that light when both are on.
        if !first_leg && display.extra2.x>0.0001 && p.z<0. {
            let q=vec2<i32>(display.gate.xy+project_uv(p)*display.gate.zw);
            if inside_gate(q){
                let zd=depth_at(q);let span=2.*display.projection.y*select(-p.z,1.,display.midtones.w>0.5)/display.gate.w;
                if valid_depth(zd)&&abs(outline_view_depth(zd)+p.z)<max(0.01,span*2.){continue;}
            }
        }
        let ld=lamp-p;let r=length(ld);
        if r<0.005 || r>=range {continue;}
        let toward=ld/r;
        let footprint=spot_footprint(r,edge.x);
        let plane=spot_source_plane(t,footprint,toward);
        let area=plane.w;
        if area<=0.{continue;}
        let n=plane.xyz;
        let outgoing=max(dot(n,-dir),0.);let incident=max(dot(n,toward),0.);
        if outgoing<=0.||incident<=0.{continue;}

        // Filter source reflectance within the reconstructed light-space
        // patch only. Do not cross a depth break or a masked hole.
        if grid==8 {
            var value=albedo.rgb;
            var hits=1.;
            for(var k=0;k<4;k+=1){
                var offset=vec2<i32>(1,3);
                if k==1{offset=vec2<i32>(-3,1);}
                if k==2{offset=vec2<i32>(-1,-3);}
                if k==3{offset=vec2<i32>(3,-1);}
                let tap=t+offset;
                if any(tap<vec2<i32>(0))||any(tap>=edge){continue;}
                let zd=textureLoad(spot_depth,tap,0);
                if !valid_depth(zd){continue;}
                let point=spot_view_point(tap,zd);
                if abs(dot(n,point-p))>max(0.0005,footprint*0.15) || length(point-p)>footprint*5.{continue;}
                let surface=textureLoad(spot_diffuse,tap,0);
                if surface.a<=0.{continue;}
                value+=surface.rgb;hits+=1.;
            }
            albedo=vec4<f32>(value/hits,albedo.a);
            if max(albedo.r,max(albedo.g,albedo.b))<=0.{continue;}
        }
        let face=dot(-toward,spot_bounce.direction_range.xyz);
        let outer=spot_bounce.color_outer.w;let inner=spot_bounce.params.x;
        var cone=0.;
        if inner==0. {cone=smoothstep(outer,mix(outer,1.,0.24),face);}
        else if inner<=outer {cone=step(outer,face);}
        else {cone=smoothstep(outer,inner,face);}
        let ratio=(r/range)*(r/range);
        var atten=pow(max(1.-ratio,0.),2.)/(1.+0.10*r*r);
        if spot_bounce.params.y>0.5{atten=pow(max(1.-ratio*ratio,0.),2.)/max(r*r,0.0025);}
        let weight=min(0.25,rec*outgoing*area*f32(stride.x*stride.y)/(3.14159265*max(dist*dist,0.000625)))*
            (1.-smoothstep(reach*0.65,reach,dist));
        if weight<=0.00001 || cone<=0. || !spot_segment_visible(center,p,footprint){continue;}
        var radiance=albedo.rgb*spot_bounce.color_outer.rgb*spot_bounce.position_power.w*atten*cone*incident*spot_bounce.params.z;
        // The relay contains incident light before this patch's albedo.
        // Exposure is included once at the original emitter; the user's
        // strength is applied once in the final receiver resolve.
        if !first_leg && textureDimensions(spot_relay).x>1u {
            radiance+=albedo.rgb*textureLoad(spot_relay,vec2<i32>(x,y),0).rgb;
        }
        bounce+=max(radiance,vec3<f32>(0.))*weight;support+=weight;
    }}
    return bounce/max(1.,support);
}

// A single feed-forward step. One texel per source, never a second
// source loop per screen pixel. No history or light from the previous frame.
@fragment
fn spot_relay_fs(@builtin(position) pos:vec4<f32>)->@location(0) vec4<f32>{
    let grid=select(4,8,spot_bounce.occluders.y>0.5);
    let edge=vec2<i32>(textureDimensions(spot_depth));
    let t=spot_source_pixel(i32(pos.x),i32(pos.y),grid,edge);
    let depth=textureLoad(spot_depth,t,0);
    if !valid_depth(depth)||textureLoad(spot_diffuse,t,0).a<=0.{return vec4<f32>(0.);}
    let center=spot_view_point(t,depth);
    let delta=spot_bounce.position_power.xyz-center;
    let r=length(delta);
    if r<0.005 || r>=spot_bounce.direction_range.w {return vec4<f32>(0.);}
    let n=spot_source_plane(t,spot_footprint(r,edge.x),delta/r);
    if n.w<=0.{return vec4<f32>(0.);}
    return vec4<f32>(min(spot_incident(center,n.xyz,true),vec3<f32>(65500.)),1.);
}

fn spot_trace(pixel:vec2<i32>)->vec4<f32>{
    if spot_bounce.params.w<=0.0001 || !inside_gate(pixel){return vec4<f32>(0.);}
    let d=depth_at(pixel);
    if !valid_depth(d){return vec4<f32>(0.);}
    let center=view_pos(pixel,d);
    let response=textureLoad(gi_diffuse,pixel,0);
    let material_depth=textureLoad(ssr_surface_depth,pixel,0);
    let pixel_span=2.*display.projection.y*select(-center.z,1.,display.midtones.w>0.5)/display.gate.w;
    if response.a<=0. ||
        !valid_depth(material_depth) || abs(outline_view_depth(material_depth)+center.z)>max(0.004,pixel_span*1.5){return vec4<f32>(0.);}
    let normal=view_normal(pixel,center);
    if dot(normal,normal)<0.5{return vec4<f32>(0.);}
    let incident=spot_incident(center,normal,false);
    return vec4<f32>(min(incident*spot_bounce.params.w,vec3<f32>(65500.)),spot_pack_normal(normal));
}

// Eleven bits of exact integer precision in half-float alpha are enough
// for two 5-bit octahedral components and zero reserved for invalid geometry.
fn spot_pack_normal(n:vec3<f32>)->f32{
    let v=n/max(abs(n.x)+abs(n.y)+abs(n.z),0.00001);
    let sn=select(vec2<f32>(-1.),vec2<f32>(1.),v.xy>=vec2<f32>(0.));
    let xy=select((1.-abs(v.yx))*sn,v.xy,v.z>=0.);
    let q=vec2<u32>(round(clamp(xy*0.5+0.5,vec2<f32>(0.),vec2<f32>(1.))*31.));
    return f32(q.x*32u+q.y+1u);
}
fn spot_unpack_normal(value:f32)->vec3<f32>{
    let q=u32(value)-1u;
    return ssr_decode_normal(vec2<f32>(f32(q/32u),f32(q%32u))/31.);
}
fn spot_rep(q:vec2<i32>)->vec2<i32>{
    return min(q*2+vec2<i32>(1),vec2<i32>(textureDimensions(scene_depth))-1);
}
@fragment
fn spot_half_fs(@builtin(position) p:vec4<f32>)->@location(0) vec4<f32>{
    return spot_trace(spot_rep(vec2<i32>(p.xy)));
}
fn spot_support(q:vec2<i32>,center:vec3<f32>,n:vec3<f32>,footprint:f32)->vec4<f32>{
    let sample=textureLoad(spot_gather,q,0);
    if sample.a<1.||dot(n,spot_unpack_normal(sample.a))<0.92{return vec4<f32>(0.);}
    let representative=spot_rep(q);
    if !inside_gate(representative){return vec4<f32>(0.);}
    let zd=depth_at(representative);
    if !valid_depth(zd){return vec4<f32>(0.);}
    let delta=view_pos(representative,zd)-center;
    if abs(dot(delta,n))>max(0.002,footprint*0.75) ||
        length(delta)>max(0.012,footprint*5.){return vec4<f32>(0.);}
    return vec4<f32>(sample.rgb,1.);
}
fn spot_indirect(pixel:vec2<i32>,color:vec3<f32>)->vec3<f32>{
    if spot_bounce.params.w<=0.0001 || !inside_gate(pixel){return color;}
    let response=textureLoad(gi_diffuse,pixel,0);
    if response.a<=0. || max(response.r,max(response.g,response.b))<=0.{return color;}
    let d=depth_at(pixel);
    if !valid_depth(d){return color;}
    let center=view_pos(pixel,d);
    let material_depth=textureLoad(ssr_surface_depth,pixel,0);
    let footprint=2.*display.projection.y*select(-center.z,1.,display.midtones.w>0.5)/display.gate.w;
    if !valid_depth(material_depth) || abs(outline_view_depth(material_depth)+center.z)>max(0.004,footprint*1.5){return color;}
    let dims=vec2<i32>(textureDimensions(spot_gather));
    if dims.x<=1 || dims.y<=1{return color+response.rgb*spot_trace(pixel).rgb;}
    let n=view_normal(pixel,center);
    if dot(n,n)<0.5{return color;}
    let coord=(vec2<f32>(pixel)-1.)*0.5;
    let base=vec2<i32>(floor(coord));
    let frac=fract(coord);
    var total=0.;var sum=vec3<f32>(0.);
    var low=vec3<f32>(65500.);var high=vec3<f32>(0.);
    var darkest=vec3<f32>(0.);var dark_luma=1e20;
    for(var y=0;y<=1;y+=1){for(var x=0;x<=1;x+=1){
        let weight=select(1.-frac.x,frac.x,x==1)*select(1.-frac.y,frac.y,y==1);
        if weight<0.0001{continue;}
        let q=clamp(base+vec2<i32>(x,y),vec2<i32>(0),dims-1);
        let sample=spot_support(q,center,n,footprint);
        if sample.a<1.{continue;}
        total+=weight;sum+=sample.rgb*weight;
        if weight>0.05{
            low=min(low,sample.rgb);high=max(high,sample.rgb);
            let lum=dot(sample.rgb,vec3<f32>(0.2126,0.7152,0.0722));
            if lum<dark_luma{dark_luma=lum;darkest=sample.rgb;}
        }
    }}
    // Geometry boundaries can leave partial bilinear support. Search
    // adjacent representatives only if the first footprint has too little.
    // Never reuse unrelated layers just to avoid a full trace.
    // For dense shutter samples, reconstruct only from an intact
    // neighbourhood. Compensating for missing samples on a moving depth
    // edge can alternate between bright and dark from one frame to the next.
    let repair=spot_bounce.occluders.w>0.5;
    if !repair && total<0.25{
        total=0.;sum=vec3<f32>(0.);low=vec3<f32>(65500.);high=vec3<f32>(0.);dark_luma=1e20;
        let nearest=vec2<i32>(round(coord));
        for(var y=-1;y<=1;y+=1){for(var x=-1;x<=1;x+=1){
            let q=clamp(nearest+vec2<i32>(x,y),vec2<i32>(0),dims-1);
            let sample=spot_support(q,center,n,footprint);
            if sample.a<1.{continue;}
            let delta=vec2<f32>(q)-coord;
            let weight=1./(1.+dot(delta,delta));
            total+=weight;sum+=sample.rgb*weight;
            low=min(low,sample.rgb);high=max(high,sample.rgb);
            let lum=dot(sample.rgb,vec3<f32>(0.2126,0.7152,0.0722));
            if lum<dark_luma{dark_luma=lum;darkest=sample.rgb;}
        }}
    }
    // At abrupt same-surface visibility changes prefer the darker compatible
    // sample: conservative one-pixel darkening is preferable to bright leaks.
    // The full-resolution option remains the reference without this bias.
    let spread=max(high.r-low.r,max(high.g-low.g,high.b-low.b));
    let peak=max(high.r,max(high.g,high.b));
    // Reuse the existing exact fallback for depth breaks and strong
    // visibility changes; do not spend extra rays on smooth gradients.
    if total<=0.0001 || (repair && (total<0.999 || spread>max(0.001,peak*0.5))){
        return color+response.rgb*spot_trace(pixel).rgb;
    }
    let bias=smoothstep(max(0.02,peak*0.35),max(0.04,peak*0.65),spread);
    return color+response.rgb*mix(sum/max(total,0.0001),darkest,bias);
}

/// Fallback for devices without compute: 4x4 samples. Every pixel
/// meters the same image, so exposure is global instead of local.
fn metered_luminance() -> f32 {
    let lo = vec2<i32>(display.gate.xy);
    let hi = vec2<i32>(display.gate.xy + display.gate.zw) - vec2<i32>(1);
    var total = 0.0;
    for (var y = 0; y < 4; y = y + 1) {
        for (var x = 0; x < 4; x = x + 1) {
            let t = (vec2<f32>(f32(x), f32(y)) + 0.5) / 4.0;
            let sp = clamp(vec2<i32>(display.gate.xy + t * display.gate.zw), lo, hi);
            let rgb = clamp(textureLoad(scene, sp, 0).rgb, vec3<f32>(0.0), vec3<f32>(64.0));
            total += log2(1.0 + 100.0 * dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        }
    }
    return max((exp2(total / 16.0) - 1.0) / 100.0, 0.0001);
}

fn apply_grade(source: vec3<f32>, pixel: vec2<f32>) -> vec4<f32> {
    let grade = display.grade;
    var rgb = source;
    // Auto exposure meters the whole frame, then clamps the adaptation in EV
    // (strength in display.color.w).
    let auto_exp = clamp(display.color.w, 0.0, 1.0);
    if auto_exp > 0.0001 {
        // Equal bounds mean pinned EV, either authored or GPU-metered.
        var ev = display.extra2.z;
        if display.extra2.w > ev {
            ev = clamp(log2(0.18 / metered_luminance()), ev, display.extra2.w);
        }
        rgb *= mix(1.0, exp2(ev), auto_exp);
    }
    if grade.y != 1.0 {
        rgb = 0.18 * pow(rgb / 0.18, vec3<f32>(grade.y));
    }
    // White balance / tint
    let wb_t = display.color.x;
    let wb_g = display.color.y;
    if abs(wb_t) > 0.0001 || abs(wb_g) > 0.0001 {
        rgb = max(rgb * vec3<f32>(1.0 + wb_t * 0.25, 1.0 - wb_g * 0.15, 1.0 - wb_t * 0.25), vec3<f32>(0.0));
    }
    // Color grading wheels (lift/gamma/gain).
    let lift = display.wheels0.xyz;
    let wheel_gamma = max(display.wheels0.w, 0.1);
    let gain = display.wheels1.xyz;
    rgb = max(rgb * gain + lift, vec3<f32>(0.0));
    if abs(wheel_gamma - 1.0) > 0.0001 {
        rgb = pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / wheel_gamma));
    }
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = max(mix(vec3<f32>(luma), rgb, grade.z), vec3<f32>(0.0));
    let lut_mode = display.wheels1.w;
    let lut_size = display.shadows.w;
    if lut_size > 0.5 && lut_mode < 0.5 {
        // A user .cube LUT grades the display-referred image: encode to sRGB,
        // sample the volume at texel centers, then decode to display-linear.
        // Use the same piecewise transfer as the sRGB output attachment.
        // A 2.2 power approximation crushes low codes in non-identity cubes.
        let lin = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let encoded = select(1.055 * pow(lin, vec3<f32>(1.0 / 2.4)) - 0.055,
            lin * 12.92, lin <= vec3<f32>(0.0031308));
        let uv = (encoded * (lut_size - 1.0) + 0.5) / lut_size;
        let mapped = max(textureSampleLevel(aces_lut, aces_sampler, uv, 0.).rgb, vec3<f32>(0.0));
        rgb = select(pow((mapped + 0.055) / 1.055, vec3<f32>(2.4)),
            mapped / 12.92, mapped <= vec3<f32>(0.04045));
    } else if grade.x > 1.5 && lut_mode < 0.5 {
        rgb = aces_sdr(rgb);
    } else if grade.x > 0.5 {
        // Neutral film-style shoulder, using the peak channel to preserve hue.
        let peak = max(rgb.r, max(rgb.g, rgb.b));
        let shoulder = max(peak - 0.5, 0.0);
        let rolled = min(peak, 0.5) + 0.5 * shoulder / (shoulder + 0.5);
        rgb *= rolled / max(peak, 0.00001);
    }
    if any(display.film != vec4<f32>(0.0, 0.0, 0.0, 1.0)) {
        rgb = film_curve(rgb, display.film);
    }
    rgb = range_grade(rgb, display.shadows.xyz, display.midtones.xyz, display.highlights.xyz);
    let local = (pixel - display.gate.xy) / max(display.gate.zw, vec2<f32>(1.0));
    if all(local >= vec2<f32>(0.0)) && all(local < vec2<f32>(1.0)) {
        if display.finish.x > 0.0 {
            let radius = length(local * 2.0 - 1.0);
            rgb *= 1.0 - display.finish.x * smoothstep(0.35, 1.4142, radius);
        }
        if display.finish.y > 0.0 {
            let light = dot(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
            let amplitude = sqrt(light * (1.0 - light)) * display.finish.y * 0.22;
            rgb = max(rgb + vec3<f32>(amplitude * pixel_noise(vec2<u32>(pixel), u32(display.finish.z))), vec3<f32>(0.0));
        }
    }
    let gamma = max(display.bloom.w, 0.1);
    if abs(gamma - 1.0) > 0.0001 {
        rgb = pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / gamma));
    }
    // The sRGB attachment converts the linear result exactly once.
    return vec4<f32>(rgb, 1.0);
}

// Quantize the center sample relative to the picture gate. Keep letterbox
// pixels intact and size blocks by gate height, not preview window pixels.
fn display_pixel(pixel: vec2<i32>) -> vec2<i32> {
    let block = i32(round(display.extra3.z * display.gate.w / 1080.0));
    if block <= 1 { return pixel; }
    let lo = vec2<i32>(display.gate.xy);
    let hi = lo + vec2<i32>(display.gate.zw) - vec2<i32>(1);
    if any(pixel < lo) || any(pixel > hi) { return pixel; }
    return min(lo + (pixel - lo) / block * block + vec2<i32>(block / 2), hi);
}

@fragment
fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    // Negative highlights.w is the viewport-only inspection mode.
    // Isolate before adding to the beauty signal, avoiding cancellation.
    let inspect = display.highlights.w < 0.;
    let pixel = select(display_pixel(vec2<i32>(p.xy)), vec2<i32>(p.xy), inspect);
    // Remap once: depth, AA taps, lighting and bloom all belong to the
    // same source texel. Grain, vignette and lens dirt stay on the sensor.
    let src = select(distorted_pixel(pixel), pixel, inspect);
    var lit = vec3<f32>(0.);
    if !inspect {
        var focused = scene_with_focus(src);
        if display.flare.w > 0. {
            if inside_gate(src-vec2i(1)) && inside_gate(src+vec2i(1)) {
                let visibility = detail_visibility(src, 1);
                if visibility > 0. {
                    focused = mix(focused, sharpen_detail(src, focused, false), visibility);
                }
            }
        }
        lit = ssgi(src, spatial_edge(src, focused));
    }
    let bounced = spot_indirect(src,lit);
    if inspect { return vec4<f32>(bounced*32.,1.); }
    let base = ssr(src, bounced);
    return apply_grade(with_depth_outline(src, base) + bloom_light(src, pixel) + lens_ghosts(src), vec2<f32>(pixel) + 0.5);
}

@fragment
fn accumulate(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(p.xy);
    if display.highlights.w > 0.5 { return textureLoad(scene, pixel, 0) * display.grade.w; }
    // Bloom extraction includes a threshold, so filtering the resolved exposure
    // would erase a highlight that crosses the threshold for only part of the shutter.
    let src = distorted_pixel(pixel);
    let base = ssr(src, spot_indirect(src, ssgi(src, scene_with_focus(src))));
    let rgb = with_depth_outline(src, base) + bloom_light(src, pixel) + lens_ghosts(src);
    return vec4<f32>(rgb * display.grade.w, display.grade.w);
}

@fragment
fn resolve_motion(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = display_pixel(vec2<i32>(p.xy));
    let accumulated = textureLoad(scene, pixel, 0);
    let rgb = accumulated.rgb / max(accumulated.a, 0.00001);
    return apply_grade(sharpen_detail(pixel, rgb, true), vec2<f32>(pixel) + 0.5);
}
"#;

// The GPU reduces opaque depth to 16 x 16 pixel tiles. A tile stores the
// farthest depth, including clear pixels, so it can prove total occlusion
// without assuming that the occluder fills its bounding rectangle.
const OCC_TILE: u32 = 16;
const OCCLUSION_SHADER: &str = r#"
@group(0) @binding(0) var opaque_depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> tile_max: array<f32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let dimensions = textureDimensions(opaque_depth);
    let tiles = (dimensions + vec2<u32>(15)) / 16u;
    if any(id.xy >= tiles) { return; }
    let first = id.xy * 16u;
    let end = min(first + vec2<u32>(16u), dimensions);
    var farthest = 0.0;
    for (var y = first.y; y < end.y; y += 1u) {
        for (var x = first.x; x < end.x; x += 1u) {
            farthest = max(farthest, textureLoad(opaque_depth, vec2<i32>(i32(x), i32(y)), 0));
        }
    }
    tile_max[id.y * tiles.x + id.x] = farthest;
}
"#;

struct OcclusionGrid {
    size: [u32; 2],
    tiles_x: usize,
    depths: Vec<f32>,
}

impl OcclusionGrid {
    fn hides(&self, bounds: DrawBounds, local_to_clip: Mat4) -> bool {
        let mut min_px = glam::Vec2::splat(f32::INFINITY);
        let mut max_px = glam::Vec2::splat(f32::NEG_INFINITY);
        let mut closest = 1.0_f32;
        let size = glam::Vec2::new(self.size[0] as f32, self.size[1] as f32);
        for x in [bounds.min.x, bounds.max.x] {
            for y in [bounds.min.y, bounds.max.y] {
                for z in [bounds.min.z, bounds.max.z] {
                    let projected = local_to_clip * glam::Vec4::new(x, y, z, 1.);
                    if !projected.is_finite() || projected.w <= 0. {
                        return false;
                    }
                    let ndc = projected.truncate() / projected.w;
                    // Bypass clipping/near-plane intersections; the bounds need all corners.
                    if ndc.x.abs() >= 1. || ndc.y.abs() >= 1. || !(0.0..1.0).contains(&ndc.z) {
                        return false;
                    }
                    let px = (glam::Vec2::new(ndc.x, -ndc.y) * 0.5 + 0.5) * size;
                    min_px = min_px.min(px);
                    max_px = max_px.max(px);
                    closest = closest.min(ndc.z);
                }
            }
        }
        let lo = (min_px.floor() - glam::Vec2::ONE)
            .max(glam::Vec2::ZERO)
            .as_uvec2()
            / OCC_TILE;
        let hi = (max_px.ceil() + glam::Vec2::ONE)
            .min(size - glam::Vec2::ONE)
            .as_uvec2()
            / OCC_TILE;
        (lo.y..=hi.y).all(|y| {
            (lo.x..=hi.x).all(|x| {
                let offset = y as usize * self.tiles_x + x as usize;
                self.depths
                    .get(offset)
                    .is_some_and(|&z| z + 0.00002 < closest)
            })
        })
    }
}

struct PendingOcclusion {
    read: wgpu::Buffer,
    done: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    size: [u32; 2],
    valid: bool,
}

struct Occlusion {
    pipeline: wgpu::ComputePipeline,
    grid: Option<OcclusionGrid>,
    pending: Option<PendingOcclusion>,
    failed: bool,
}

impl Occlusion {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("occlusion depth tiles"),
            source: wgpu::ShaderSource::Wgsl(OCCLUSION_SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("occlusion depth tiles"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            grid: None,
            pending: None,
            failed: false,
        }
    }

    fn poll(&mut self, device: &wgpu::Device, unchanged: bool) {
        if !unchanged {
            self.grid = None;
            if let Some(pending) = &mut self.pending {
                pending.valid = false;
            }
        }
        let Some(pending) = &self.pending else {
            return;
        };
        let _ = device.poll(wgpu::Maintain::Poll);
        let status = pending.done.try_recv();
        if matches!(status, Err(std::sync::mpsc::TryRecvError::Empty)) {
            return;
        }
        let pending = self.pending.take().unwrap();
        if let Ok(Ok(())) = status {
            if pending.valid {
                let slice = pending.read.slice(..);
                let map = slice.get_mapped_range();
                self.grid = Some(OcclusionGrid {
                    size: pending.size,
                    tiles_x: pending.size[0].div_ceil(OCC_TILE) as usize,
                    depths: bytemuck::cast_slice(&map).to_vec(),
                });
            }
            pending.read.unmap();
        } else {
            self.failed = true;
        }
    }

    fn submit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &Target,
        encoder: &mut Option<wgpu::CommandEncoder>,
    ) {
        let Some(encoder_ref) = encoder.as_mut() else {
            return;
        };
        let [tw, th] = target.size.map(|n| n.div_ceil(OCC_TILE));
        let bytes = u64::from(tw) * u64::from(th) * 4;
        let tiles = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("occlusion tile depths"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("occlusion readback"),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("occlusion depth source"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&target.depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: tiles.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder_ref.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("reduce opaque depth"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(tw.div_ceil(8), th.div_ceil(8), 1);
        }
        encoder_ref.copy_buffer_to_buffer(&tiles, 0, &read, 0, bytes);
        queue.submit([encoder.take().unwrap().finish()]);
        let (tx, done) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.pending = Some(PendingOcclusion {
            read,
            done,
            size: target.size,
            valid: true,
        });
    }
}

struct TemporalTarget {
    texture: wgpu::Texture,
    size: [u32; 2],
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

impl TemporalTarget {
    fn new(
        device: &wgpu::Device,
        target: &Target,
        layout: &wgpu::BindGroupLayout,
        grade: &wgpu::Buffer,
    ) -> Self {
        let [width, height] = target.size;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("linear shutter accumulation"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let dummy=viewport_surface::Target::new(device,[1,1],[1,1]);
        let spot=viewport_spot_bounce::SpotBounce::new(device);
        let spot_dummy=spot_gather_view(device,[1,1]);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shutter resolve source"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: grade.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&target.depth_view),
                },
                wgpu::BindGroupEntry {binding:3,resource:wgpu::BindingResource::TextureView(&dummy.info)},
                wgpu::BindGroupEntry {binding:4,resource:wgpu::BindingResource::TextureView(&dummy.depth)},
                wgpu::BindGroupEntry {binding:5,resource:wgpu::BindingResource::TextureView(&dummy.response)},
                wgpu::BindGroupEntry {binding:6,resource:wgpu::BindingResource::TextureView(&dummy.fallback)},
                wgpu::BindGroupEntry {binding:7,resource:wgpu::BindingResource::TextureView(&view)},
                wgpu::BindGroupEntry{binding:8,resource:wgpu::BindingResource::TextureView(&dummy.diffuse)},
                wgpu::BindGroupEntry{binding:9,resource:wgpu::BindingResource::TextureView(&spot.target.diffuse)},
                wgpu::BindGroupEntry{binding:10,resource:wgpu::BindingResource::TextureView(&spot.target.depth)},
                wgpu::BindGroupEntry{binding:11,resource:spot.params.as_entire_binding()},
                wgpu::BindGroupEntry{binding:12,resource:wgpu::BindingResource::TextureView(&spot.bvh.view)},
                wgpu::BindGroupEntry{binding:13,resource:wgpu::BindingResource::TextureView(&spot_dummy)},
                wgpu::BindGroupEntry{binding:14,resource:wgpu::BindingResource::TextureView(&spot_dummy)},
            ],
        });
        Self {
            texture,
            size: target.size,
            view,
            group,
        }
    }
}

fn spot_gather_view(device:&wgpu::Device,size:[u32;2])->wgpu::TextureView{
    device.create_texture(&wgpu::TextureDescriptor{label:Some("half-resolution spotlight irradiance"),
        size:wgpu::Extent3d{width:size[0],height:size[1],depth_or_array_layers:1},mip_level_count:1,
        sample_count:1,dimension:wgpu::TextureDimension::D2,format:HDR_FORMAT,
        usage:wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING,view_formats:&[]})
        .create_view(&Default::default())
}
struct Target {
    glass_background: std::sync::OnceLock<viewport_glass::Background>,
    _hdr: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    grade_group: wgpu::BindGroup,
    surface: viewport_surface::Target,
    spot: viewport_spot_bounce::SpotBounce,
    spot_dummy:wgpu::TextureView,
    spot_relay:Option<(u32,wgpu::TextureView)>,
    spot_half:Option<([u32;2],wgpu::TextureView)>,
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    size: [u32; 2],
}
impl Target {
    fn relay_view(&self) -> &wgpu::TextureView {
        self.spot_relay.as_ref().map_or(&self.spot_dummy, |(_, view)| view)
    }
    fn configure_relay(&mut self, device: &wgpu::Device, edge: Option<u32>) -> bool {
        if self.spot_relay.as_ref().map(|(n,_)| *n) == edge { return false; }
        self.spot_relay = edge.map(|n| (n, spot_gather_view(device, [n,n])));
        true
    }
    fn half_view(&self)->&wgpu::TextureView{self.spot_half.as_ref().map_or(&self.spot_dummy,|(_,v)|v)}
    fn configure_spot_half(&mut self,device:&wgpu::Device,enabled:bool)->bool{
        if enabled {
            let size=[self.size[0].div_ceil(2),self.size[1].div_ceil(2)];
            if self.spot_half.as_ref().is_some_and(|(s,_)|*s==size){return false;}
            self.spot_half=Some((size,spot_gather_view(device,size)));true
        } else {self.spot_half.take().is_some()}
    }
    fn display_group(&self,device:&wgpu::Device,layout:&wgpu::BindGroupLayout,grade:&wgpu::Buffer,
        beauty:&wgpu::TextureView,gather:&wgpu::TextureView,relay:&wgpu::TextureView)->wgpu::BindGroup{
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label:Some("SSR display source"),layout,
                entries:&[
                    wgpu::BindGroupEntry {binding:0,resource:wgpu::BindingResource::TextureView(beauty)},
                    wgpu::BindGroupEntry {binding:1,resource:grade.as_entire_binding()},
                    wgpu::BindGroupEntry {binding:2,resource:wgpu::BindingResource::TextureView(&self.depth_view)},
                    wgpu::BindGroupEntry {binding:3,resource:wgpu::BindingResource::TextureView(&self.surface.info)},
                    wgpu::BindGroupEntry {binding:4,resource:wgpu::BindingResource::TextureView(&self.surface.depth)},
                wgpu::BindGroupEntry {binding:5,resource:wgpu::BindingResource::TextureView(&self.surface.response)},
                wgpu::BindGroupEntry {binding:6,resource:wgpu::BindingResource::TextureView(&self.surface.fallback)},
                wgpu::BindGroupEntry {binding:7,resource:wgpu::BindingResource::TextureView(&self.hdr_view)},
                wgpu::BindGroupEntry{binding:8,resource:wgpu::BindingResource::TextureView(&self.surface.diffuse)},
                wgpu::BindGroupEntry{binding:9,resource:wgpu::BindingResource::TextureView(&self.spot.target.diffuse)},
                wgpu::BindGroupEntry{binding:10,resource:wgpu::BindingResource::TextureView(&self.spot.target.depth)},
                wgpu::BindGroupEntry{binding:11,resource:self.spot.params.as_entire_binding()},
                wgpu::BindGroupEntry{binding:12,resource:wgpu::BindingResource::TextureView(&self.spot.bvh.view)},
                wgpu::BindGroupEntry{binding:13,resource:wgpu::BindingResource::TextureView(gather)},
                wgpu::BindGroupEntry{binding:14,resource:wgpu::BindingResource::TextureView(relay)},
                ],
            })
    }
    fn rebind_grade(&mut self,device:&wgpu::Device,layout:&wgpu::BindGroupLayout,grade:&wgpu::Buffer){
        self.grade_group=self.display_group(device,layout,grade,&self.hdr_view,self.half_view(),self.relay_view());
    }
    fn new(
        device: &wgpu::Device,
        size: [u32; 2],
        layout: &wgpu::BindGroupLayout,
        grade: &wgpu::Buffer,
    ) -> Self {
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
        let hdr = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("linear HDR scene"),
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            ..desc
        });
        let hdr_view = hdr.create_view(&Default::default());
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport depth"),
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            ..desc
        });
        let depth_view = depth.create_view(&Default::default());
        let surface = viewport_surface::Target::new(device,[1,1],[1,1]);
        let spot=viewport_spot_bounce::SpotBounce::new(device);
        let spot_dummy=spot_gather_view(device,[1,1]);
        let grade_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("display-grade source"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: grade.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {binding:3,resource:wgpu::BindingResource::TextureView(&surface.info)},
                wgpu::BindGroupEntry {binding:4,resource:wgpu::BindingResource::TextureView(&surface.depth)},
                wgpu::BindGroupEntry {binding:5,resource:wgpu::BindingResource::TextureView(&surface.response)},
                wgpu::BindGroupEntry {binding:6,resource:wgpu::BindingResource::TextureView(&surface.fallback)},
                wgpu::BindGroupEntry {binding:7,resource:wgpu::BindingResource::TextureView(&hdr_view)},
                wgpu::BindGroupEntry{binding:8,resource:wgpu::BindingResource::TextureView(&surface.diffuse)},
                wgpu::BindGroupEntry{binding:9,resource:wgpu::BindingResource::TextureView(&spot.target.diffuse)},
                wgpu::BindGroupEntry{binding:10,resource:wgpu::BindingResource::TextureView(&spot.target.depth)},
                wgpu::BindGroupEntry{binding:11,resource:spot.params.as_entire_binding()},
                wgpu::BindGroupEntry{binding:12,resource:wgpu::BindingResource::TextureView(&spot.bvh.view)},
                wgpu::BindGroupEntry{binding:13,resource:wgpu::BindingResource::TextureView(&spot_dummy)},
                wgpu::BindGroupEntry{binding:14,resource:wgpu::BindingResource::TextureView(&spot_dummy)},
            ],
        });
        Self {
            surface,
            spot,spot_dummy,spot_half:None,spot_relay:None,
            glass_background: Default::default(),
            _hdr: hdr,
            hdr_view,
            grade_group,
            color_view: color.create_view(&Default::default()),
            depth_view,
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
    shadow_optics: [f32; 4],
}

#[derive(Clone, Debug)]
pub(crate) struct DeviceInfo {
    pub name: String,
    pub backend: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
    pub max_texture_2d: u32,
    pub msaa4: bool,
    pub lakes: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum ViewMode {
    #[default]
    Lit = 0,
    Unlit = 1,
    Wireframe = 2,
    DetailLighting = 3,
    LightingOnly = 4,
    Reflections = 5,
    LightComplexity = 6,
    BaseColor = 7,
    Roughness = 8,
    Metallic = 9,
    Specular = 10,
    WorldNormal = 11,
    AmbientOcclusion = 12,
    SceneDepth = 13,
    Opacity = 14,
    ShadingModel = 15,
    LandscapeNormal = 16,
    ActorColors = 17,
    SpotBounce = 18,
}
impl ViewMode {
    pub fn label(self) -> &'static str {
        use ViewMode::*;
        match self {
            Lit => "Lit",
            Unlit => "Unlit",
            Wireframe => "Wireframe",
            DetailLighting => "Detail Lighting",
            LightingOnly => "Lighting Only",
            Reflections => "Reflections",
            LightComplexity => "Light Complexity",
            BaseColor => "Base Color",
            Roughness => "Roughness",
            Metallic => "Metallic",
            Specular => "Specular",
            WorldNormal => "World Normal",
            AmbientOcclusion => "Ambient Occlusion",
            SceneDepth => "Scene Depth",
            Opacity => "Opacity",
            ShadingModel => "Shading Model",
            LandscapeNormal => "Landscape Normal",
            ActorColors => "Actor Colors",
            SpotBounce => "Spotlight Bounce (32×)",
        }
    }
    fn diagnostic(self) -> bool {
        self == Self::Wireframe || self as u8 >= Self::LightComplexity as u8
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct SceneEffects {
    // Light count, any authored light flag, fog height, fog falloff.
    control: [f32; 4],
    sky_ambient: [f32; 4],
    fog: [f32; 4],
    atmosphere: [f32; 4],
    sun: [f32; 4],
    sun_radiance: [f32; 4],
    clouds: [f32; 4],
    // X/Z wind in m/s, deterministic evaluation time, authored-layer flag.
    cloud_motion: [f32; 4],
    // View mode, outdoors flag, authored atmosphere present, reserved.
    display: [f32; 4],
    lights: [PreviewLight; MAX_PREVIEW_LIGHTS],
    lake_frame: [f32; 4],
    lakes: [crate::water::LakeGpu; crate::water::MAX_LAKES],
    // Aerial haze scale and start in metres, visible height fog marker, storm flash.
    aerial: [f32; 4],
    // Wetness, receiver height in metres, reserved, reserved.
    weather_ground: [f32; 4],
    // Leaf palette in linear RGB and enabled flag; ground tint and snow coverage.
    season_leaf: [f32; 4],
    season_ground: [f32; 4],
    // Spotlight scattering gain, background mode (sky/default clear/black), sun gain, reserved.
    fog_lighting: [f32; 4],
}

#[derive(Clone)]
struct LakePass {
    depth_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl LakePass {
    fn new(device: &wgpu::Device, camera_layout: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dedicated lake shader"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/viewport.wgsl"),
                    include_str!("shaders/lake.wgsl")
                )
                .into(),
            ),
        });
        let lake_depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lake opaque depth input"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 11,
                visibility: wgpu::ShaderStages::FRAGMENT,
                count: None,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            }],
        });
        let lake_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lake composite layout"),
            bind_group_layouts: &[camera_layout, &lake_depth_layout],
            push_constant_ranges: &[],
        });
        let lake_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lake surface"),
            layout: Some(&lake_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("lake_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("lake_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        Self {
            depth_layout: lake_depth_layout,
            pipeline: lake_pipeline,
        }
    }
}

impl SceneEffects {
    fn apply_weather(&mut self, weather: crate::weather::Sample) {
        self.aerial[3] = weather.flash;
        self.weather_ground[0] = weather.conditions.wetness;
        self.weather_ground[1] = weather.ground_height_m;
        if self.aerial[2] > 0. {
            self.fog[3] = weather.conditions.fog_density;
        }
        if self.cloud_motion[3] > 0. {
            self.clouds[0] = weather.conditions.cloud_cover;
            self.cloud_motion[..2].copy_from_slice(&weather.wind_xz);
        }
        // Attenuate the atmosphere sun consistently in the sky and on surfaces.
        // Fill lights, interior lights, fog falloff, and aerial haze stay authored.
        self.sun_radiance[3] *= weather.conditions.sunlight;
        for light in &mut self.lights[..self.control[0] as usize] {
            if light.shape[3] > 0. {
                light.color_power[3] *= weather.conditions.sunlight;
            }
        }
    }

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
                    result.sky_ambient[3] = 1.;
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
                    result.aerial[2] = 1.;
                    result.fog_lighting[0] = fog.spotlight_scattering.clamp(0., 4.);
                    result.fog_lighting[2] = fog.sun_scattering.clamp(0., 4.);
                    continue;
                }
                SceneActor::SkyAtmosphere(atmosphere) if !atmosphere_seen => {
                    result.atmosphere = [
                        atmosphere.color[0],
                        atmosphere.color[1],
                        atmosphere.color[2],
                        atmosphere.strength.max(0.0),
                    ];
                    result.aerial[0] = atmosphere.aerial_haze.clamp(0.0, 4.0);
                    result.aerial[1] = atmosphere.aerial_start_m.clamp(0.0, 10_000.0);
                    atmosphere_seen = true;
                    result.display[2] = 1.;
                    continue;
                }
                SceneActor::WaterLake(lake) => {
                    let index = result.lake_frame[0] as usize;
                    if index < crate::water::MAX_LAKES {
                        result.lakes[index] = lake.gpu(transform);
                        result.lake_frame[0] += 1.;
                    }
                    continue;
                }
                SceneActor::VolumetricCloud(c) if result.cloud_motion[3] == 0.0 => {
                    result.clouds = [c.coverage, c.opacity, c.altitude, c.thickness];
                    let (sin, cos) = c.wind_heading_deg.to_radians().sin_cos();
                    result.cloud_motion = [c.wind_speed * cos, c.wind_speed * sin, 0., 1.];
                    continue;
                }
                _ => continue,
            };
            result.control[1] = 1.0;
            let index = result.control[0] as usize;
            let direction = transform.transform_vector3(-Vec3::Z).normalize_or_zero();
            let direction = if direction == Vec3::ZERO {
                -Vec3::Z
            } else {
                direction
            };
            let scale = transform.x_axis.truncate().length();

            let use_sun = kind == 1.0 && settings.atmosphere_sun && result.sun[3] == 0.0;
            if use_sun {
                result.sun = (-direction).extend(1.).to_array();
                let color = settings.effective_color();
                result.sun_radiance = [
                    color[0], color[1], color[2], settings.intensity.clamp(0., 10_000.),
                ];
            }
            // The sky is independent of the direct-light draw budget.
            if index >= MAX_PREVIEW_LIGHTS {
                continue;
            }
            result.control[0] += 1.0;
            let color = settings.effective_color();
            result.lights[index] = PreviewLight {
                position_kind: origin.extend(kind).to_array(),
                direction_range: direction.extend(settings.range.max(0.01)).to_array(),
                color_power: [
                    color[0],
                    color[1],
                    color[2],
                    settings.intensity.clamp(0.0, 10_000.0),
                ],
                shape: [
                    settings.cone_deg.clamp(1.0, 89.5).to_radians().cos(),
                    if kind == 1. || kind == 3. {
                        // Directional and spot lights do not use rectangular extent.
                        f32::from(settings.live_shadows.unwrap_or(use_sun))
                    } else {
                        (settings.width * scale).max(0.01)
                    },
                    (settings.height * scale).max(0.01),
                    f32::from(use_sun),
                ],
                shadow_optics: [
                    if kind == 1. {
                        (settings.shadow_source_size.unwrap_or(0.).clamp(0., 12.).to_radians() * 0.5).tan()
                    } else if kind == 3. {
                        settings.shadow_source_size.unwrap_or(0.).clamp(0., 1.)
                    } else { 0. },
                    if kind == 1. || kind == 3. {
                        settings.contact_shadow_length.unwrap_or(0.).clamp(0., 1.)
                    } else { 0. },
                    // Reuse a spare uniform channel without changing the light buffer layout.
                    f32::from(settings.inverse_square_falloff && (kind == 2. || kind == 3.)),
                    // Zero is a safe legacy sentinel; supported cone angles are under 90°.
                    if kind == 3. { settings.spot_inner_cone_cos().unwrap_or(0.) } else { 0. },
                ],
            };
        }
        result
    }
}

// One compact, non-virtual directional depth map shared by viewport and capture.
const LIVE_SHADOW_EDGE: u32 = 1024;
const CINEMATIC_SHADOW_EDGE: u32 = 2048;
pub(crate) const CINEMATIC_SHADOW_TIER: u8 = 5;

fn live_shadow_edge(tier: u32, limit: u32) -> u32 {
    (if tier >= u32::from(CINEMATIC_SHADOW_TIER) { CINEMATIC_SHADOW_EDGE } else { LIVE_SHADOW_EDGE }).min(limit)
}

fn live_depth_view(device: &wgpu::Device, edge: u32, label: &str) -> wgpu::TextureView {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: edge, height: edge, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    }).create_view(&Default::default())
}

fn bind_camera_effects<'a>(
    device: &wgpu::Device, layout: &wgpu::BindGroupLayout,
    resources: impl IntoIterator<Item = wgpu::BindingResource<'a>>,
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources.into_iter().enumerate().map(|(index, resource)|
        wgpu::BindGroupEntry { binding: index as u32, resource }
    ).collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("viewport camera and effects"), layout, entries: &entries,
    })
}
const LIVE_SPOT_SHADOW_EDGE: u32 = 512;
const CINEMATIC_SPOT_SHADOW_EDGE: u32 = 1024;

fn live_spot_shadow_edge(tier: u32, limit: u32) -> u32 {
    (if tier >= u32::from(CINEMATIC_SHADOW_TIER) { CINEMATIC_SPOT_SHADOW_EDGE } else { LIVE_SPOT_SHADOW_EDGE }).min(limit)
}
const CONTACT_DEPTH_EDGE: u32 = 512;

impl SceneEffects {
    fn live_shadow_slot(&self, kind: f32) -> Option<usize> {
        let lights = self.lights.iter().enumerate().filter(|(_, light)| {
            light.position_kind[3] == kind && light.color_power[3] > 0. && light.shape[1] > 0.5
        });
        if kind == 1. {
            if let Some((slot, _)) = lights.clone().find(|(_, light)| light.shape[3] > 0.5) {
                return Some(slot);
            }
        }
        lights.map(|(slot, _)| slot).next()
    }

    fn live_spot_projection(&self) -> Option<(usize, Mat4)> {
        let slot = self.live_shadow_slot(3.)?;
        let light = self.lights[slot];
        let origin = Vec3::from_array(light.position_kind[..3].try_into().ok()?);
        let direction = Vec3::from_array(light.direction_range[..3].try_into().ok()?);
        let far = light.direction_range[3];
        let near = (far * 0.01).clamp(0.005, 0.05).min(far * 0.5);
        let up = if direction.y.abs() > 0.98 { Vec3::Z } else { Vec3::Y };
        let projection = Mat4::perspective_rh(2. * light.shape[0].acos(), 1., near, far)
            * Mat4::look_to_rh(origin, direction, up);
        projection.is_finite().then_some((slot, projection))
    }
}

// Quantize the scale as well as the center: a snapped center alone cannot
// prevent the whole world-space texel grid from sliding as a camera zooms.
// Round up so the requested area always fits; use narrow bands for density.
fn live_sun_radius(distance: f32) -> f32 {
    const RADII: [f32; 14] = [
        16., 18., 20., 23., 26., 30., 34., 39., 45., 52., 60., 70., 82., 96.,
    ];
    let requested = (distance * 1.25).clamp(RADII[0], RADII[RADII.len() - 1]);
    RADII.into_iter().find(|&r| r >= requested).unwrap_or(RADII[RADII.len() - 1])
}

fn live_sun_projection(basis: &ViewBasis, distance: f32, toward_sun: Vec3, edge: u32) -> Mat4 {
    let radius = live_sun_radius(distance);
    let up = if toward_sun.y.abs() > 0.98 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let light_view = Mat4::look_to_rh(Vec3::ZERO, -toward_sun, up);
    let center = light_view.transform_point3(basis.eye - basis.back * radius * 0.45);
    let texel = 2. * radius / edge as f32;
    let snapped = (center / texel).round() * texel;
    Mat4::orthographic_rh(-radius, radius, -radius, radius, 0., 384.)
        * Mat4::from_translation(Vec3::new(-snapped.x, -snapped.y, -snapped.z - 192.))
        * light_view
}

#[derive(Clone)]
struct DepthPrograms {
    layout: wgpu::BindGroupLayout,
    opaque: wgpu::RenderPipeline,
    masked: wgpu::RenderPipeline,
}

impl DepthPrograms {
    fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        materials: &wgpu::BindGroupLayout,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("live shadow depth draw"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(144),
                },
                count: None,
            }],
        });
        let make = |textured| {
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
            let mut groups = vec![&layout];
            if textured {
                groups.push(materials);
                buffers.push(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<TexCoords>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &UV_ATTRIBUTES,
                });
            }
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("live shadow depth layout"),
                bind_group_layouts: &groups,
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("live sun depth"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(if textured {
                        "live_depth_textured"
                    } else {
                        "live_depth"
                    }),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: textured.then(|| wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("live_mask"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview: None,
                cache: None,
            })
        };
        let opaque = make(false);
        let masked = make(true);
        Self { layout, opaque, masked }
    }
}

struct LiveDepthShadow {
    view: wgpu::TextureView,
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    programs: DepthPrograms,
    previous: Option<Mat4>,
    casters: Vec<(u64, Mat4)>,
}

impl LiveDepthShadow {
    fn new(
        device: &wgpu::Device,
        view: wgpu::TextureView,
        buffer: wgpu::Buffer,
        programs: &DepthPrograms,
    ) -> Self {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("live shadow depth draw"),
            layout: &programs.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self {
            view,
            buffer,
            group,
            programs: programs.clone(),
            previous: None,
            casters: Vec::new(),
        }
    }

    fn render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        projection: Option<(usize, Mat4)>,
        camera_depth: Option<[f32; 2]>,
        instance_buffer: &wgpu::Buffer,
        instances: &[Instance<'_>],
    ) {
        let mut uniforms = [[0.; 4]; 5];
        let Some((slot, matrix)) = projection else {
            if self.previous.take().is_some() {
                queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&uniforms));
            }
            return;
        };
        let keys = || instances.iter().map(|i| (i.mesh.id, i.transform));
        let rebuild = self.previous != Some(matrix) || !self.casters.iter().copied().eq(keys());
        uniforms[..4].copy_from_slice(&matrix.to_cols_array_2d());
        uniforms[4][0] = (slot + 1) as f32;
        // Live depth shares the Camera layout. Only contacts project from
        // the viewer; leave spot and sunlight projection untouched.
        if let Some(interval) = camera_depth {
            uniforms[4][2..4].copy_from_slice(&interval);
        }
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&uniforms));
        if !rebuild {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("live shadow occluders"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(1, instance_buffer.slice(..));
        for (idx, item) in instances.iter().enumerate() {
            if item.mesh.count == 0 {
                continue;
            }
            let planes = clip_planes(matrix * item.transform);
            if item.mesh.draw_bounds.is_some_and(|b| !b.visible(&planes)) {
                continue;
            }
            let idx = idx as u32 + 1;
            pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
            if let Some(mesh) = &item.mesh.textured {
                pass.set_pipeline(&self.programs.masked);
                pass.set_vertex_buffer(2, mesh.uv.slice(..));
                for (prim, alpha) in mesh.primitives.iter().zip(&mesh.blend_centers) {
                    if alpha.is_some() {
                        continue;
                    }
                    if let Some(material) = mesh.materials.get(prim.material) {
                        pass.set_bind_group(1, material, &[]);
                        pass.draw(prim.first..prim.first + prim.count, idx..idx + 1);
                    }
                }
            } else {
                pass.set_pipeline(&self.programs.opaque);
                if item.mesh.draw_sections.is_empty() {
                    pass.draw(0..item.mesh.count, idx..idx + 1);
                } else {
                    for (range, bounds) in &item.mesh.draw_sections {
                        if bounds.visible(&planes) {
                            pass.draw(range.clone(), idx..idx + 1);
                        }
                    }
                }
            }
        }
        self.previous = Some(matrix);
        self.casters.clear();
        self.casters.extend(keys());
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ViewportWork {
    pub(crate) mesh_draws: u32,
    pub(crate) indirect_draws: u32,
    pub(crate) triangles: u64,
    pub(crate) bloom_taps: u8,
    pub(crate) reused: bool,
}

impl ViewportWork {
    fn mesh_draw(&mut self, vertices: u32) {
        self.mesh_draw_instanced(vertices, 1);
    }

    fn mesh_draw_instanced(&mut self, vertices: u32, instances: u32) {
        self.mesh_draws += 1;
        self.triangles += u64::from(vertices / 3) * u64::from(instances);
    }
}

/// Job-local graphics context and immutable program handles. The seed
/// carries no viewport targets, shadow maps, material caches or frame history.
pub(crate) struct CapturePipelineSeed {
    state: egui_wgpu::RenderState,
    meshes: wgpu::RenderPipeline,
    unlit_meshes: wgpu::RenderPipeline,
    textured_meshes: wgpu::RenderPipeline,
    textured_unlit: wgpu::RenderPipeline,
    glass: std::sync::Arc<viewport_glass::Programs>,
    blended_meshes: wgpu::RenderPipeline,
    blended_unlit: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    camera_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    depth: DepthPrograms,
    grade_layout: wgpu::BindGroupLayout,
    stock_aces: wgpu::BindGroup,
    aces_lut_group: wgpu::BindGroup,
    lut_layout: wgpu::BindGroupLayout,
    custom_lut: Option<u32>,
    grade_pipeline: wgpu::RenderPipeline,
    accumulation_pipeline: wgpu::RenderPipeline,
    resolve_motion_pipeline: wgpu::RenderPipeline,
    bloom_filter: viewport_bloom::Bloom,
    lake_pass: Option<LakePass>,
}

/// Lazily created compute program that poses skinned meshes on the GPU.
struct SkinProgram {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl SkinProgram {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gpu skinning"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/skin.wgsl").into()),
        });
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let weights = wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(crate::mouth::MORPH_UNIFORM_BYTES as u64),
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu skinning"),
            entries: &[
                storage(0, true),
                storage(1, true),
                storage(2, true),
                storage(3, false),
                weights,
                storage(5, true),
                storage(6, true),
                storage(7, true),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gpu skinning"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gpu skinning"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("skin"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, layout }
    }
}

#[path = "viewport_meter.rs"]
mod viewport_meter;

#[path = "viewport_camera_taa.rs"]
mod viewport_camera_taa;

#[path = "viewport_surface.rs"]
mod viewport_surface;

#[path = "viewport_selection.rs"]
mod viewport_selection;

pub struct Viewport {
    pub(crate) work: ViewportWork,
    state: egui_wgpu::RenderState,
    meshes: wgpu::RenderPipeline,
    unlit_meshes: wgpu::RenderPipeline,
    textured_meshes: wgpu::RenderPipeline,
    textured_unlit: wgpu::RenderPipeline,
    glass: std::sync::Arc<viewport_glass::Programs>,
    blended_meshes: wgpu::RenderPipeline,
    blended_unlit: wgpu::RenderPipeline,
    materials: MaterialResources,
    pub unlit: bool,
    pub view_mode: ViewMode,
    pub realtime: bool,
    pub(crate) screen_ambient_occlusion: bool,
    pub material_quality: u8,
    pub outdoor: bool,
    pub fov_deg: f32,
    pub projection: Projection,
    pub near_clip: Option<f32>,
    pub far_clip: Option<f32>,
    pub exposure_ev: f32,
    pub sensor_aspect: Option<f32>,
    pub display_grade: DisplayGrade,
    pub(crate) focus_blur: Option<FocusBlur>,
    pub(crate) temporal_aa: bool,
    pub(crate) reprojected_taa: bool,
    #[cfg(test)] taa_shadow_rejection:bool,
    #[cfg(test)] taa_reflection_rejection:bool,
    #[cfg(test)] legacy_ssgi:bool,
    #[cfg(test)] ssr_audit: u8,
    #[cfg(test)] legacy_spot_reconstruction:bool,
    camera_history: Option<viewport_camera_taa::History>,
    previous_reprojected_taa: bool,
    history_context: Option<(Option<usize>,Option<u32>,Option<u32>)>,
    pub(crate) msaa4: bool,
    msaa4_supported: bool,
    previous_msaa4: bool,
    multisampled_scene: Option<viewport_msaa::Scene>,
    // Keep a custom scene shader for lazy 4x pipeline creation. Production
    // captures use the embedded default without allocating a second source.
    custom_scene_shader: Option<Box<str>>,
    multisampled_target: Option<viewport_msaa::Target>,
    surface_passes: [Option<viewport_surface::Pass>;3],
    pub(crate) occlusion_enabled: bool,
    gpu_instancing: bool,
    gpu_indirect: bool,
    indirect_stream: Option<viewport_indirect::Stream>,
    occlusion: Option<Occlusion>,
    taa_samples: usize,
    previous_taa: bool,
    pub(crate) draw_distance: Option<f32>,
    last_draw_distance: Option<f32>,
    last_focus_blur: Option<FocusBlur>,
    meter: Option<viewport_meter::Meter>,
    #[cfg(test)] legacy_meter: bool,
    grade_buffer: wgpu::Buffer,
    grade_layout: wgpu::BindGroupLayout,
    stock_aces: wgpu::BindGroup,
    aces_lut_group: wgpu::BindGroup,
    aces_lut_layout: wgpu::BindGroupLayout,
    /// Edge size when a user .cube LUT replaced the ACES display LUT.
    custom_lut: Option<u32>,
    grade_pipeline: wgpu::RenderPipeline,
    spot_half_pipeline:Option<wgpu::RenderPipeline>,
    spot_relay_pipeline:Option<wgpu::RenderPipeline>,
    bloom_filter: viewport_bloom::Bloom,
    accumulation_pipeline: wgpu::RenderPipeline,
    resolve_motion_pipeline: wgpu::RenderPipeline,
    temporal_target: Option<TemporalTarget>,
    pub(crate) linear_capture: bool,
    pub(crate) transparent_capture: bool,
    last_linear_accumulated: bool,
    velocity_blur: Option<viewport_velocity_blur::VelocityBlur>,
    last_used_velocity_blur: bool,
    last_grade: Option<DisplayGrade>,
    last_spot_inspection: bool,
    /// Bumped by [`Viewport::set_color_lut`] so cached frames are invalidated.
    lut_revision: u64,
    last_lut_revision: u64,
    pub(crate) finish_frame: u32,
    last_finish_frame: u32,
    sky: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    pub show_grid: bool,
    pub grid_step: f32,
    camera: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    camera_group_dirty: bool,
    room_light: crate::room_light::gpu::Gpu,
    environment: crate::environment_probe::Gpu,
    scene_buffer: wgpu::Buffer,
    shadow_buffer: wgpu::Buffer,
    shadow_texture: wgpu::Texture,
    live_sun: LiveDepthShadow,
    live_sun_edge: u32,
    live_spot_edge: u32,
    live_spot: LiveDepthShadow,
    contact_depth: LiveDepthShadow,
    baked_shadow: Option<std::sync::Arc<crate::light_bake::Shadow>>,
    scene_effects: SceneEffects,
    lake_camera_layout: wgpu::BindGroupLayout,
    lake_pass: Option<LakePass>,
    selection_outline: Option<viewport_selection::Selection>,
    pub(crate) particle_time: f32,
    pub(crate) cloud_time: f32,
    emitters: Vec<crate::particles::RenderInput>,
    particle_inputs: Vec<crate::particles::RenderInput>,
    particle_view: Option<(f32, Vec3)>,
    particle_meshes: Vec<GpuMesh>,
    particle_palette: Option<MaterialPalette>,
    rain_sample: Option<crate::weather::Sample>,
    rain_view: Option<(crate::weather::Sample, Vec3)>,
    rain_mesh: Option<GpuMesh>,
    last_scene_effects: Option<SceneEffects>,
    instance_buffer: wgpu::Buffer,
    instances_allocated: usize,
    skin: Option<SkinProgram>,
    target: Target,
    texture: Option<TextureId>,
    last_view: Option<(
        OrbitCamera,
        bool,
        bool,
        bool,
        f32,
        ViewConfig,
        f32,
        u8,
        Option<f32>,
    )>,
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

    pub(crate) fn capture_pipeline_seed(&self) -> CapturePipelineSeed {
        CapturePipelineSeed {
            state: self.state.clone(),
            meshes: self.meshes.clone(),
            unlit_meshes: self.unlit_meshes.clone(),
            textured_meshes: self.textured_meshes.clone(),
            textured_unlit: self.textured_unlit.clone(),
            glass: self.glass.clone(),
            blended_meshes: self.blended_meshes.clone(),
            blended_unlit: self.blended_unlit.clone(),
            sky: self.sky.clone(),
            grid: self.grid.clone(),
            camera_layout: self.lake_camera_layout.clone(),
            material_layout: self.materials.layout.clone(),
            depth: self.live_sun.programs.clone(),
            grade_layout: self.grade_layout.clone(),
            stock_aces: self.stock_aces.clone(),
            aces_lut_group: self.aces_lut_group.clone(),
            lut_layout: self.aces_lut_layout.clone(),
            custom_lut: self.custom_lut,
            grade_pipeline: self.grade_pipeline.clone(),
            accumulation_pipeline: self.accumulation_pipeline.clone(),
            resolve_motion_pipeline: self.resolve_motion_pipeline.clone(),
            bloom_filter: self.bloom_filter.without_targets(),
            lake_pass: self.lake_pass.clone(),
        }
    }

    pub(crate) fn new_capture_with_seed(
        state: &egui_wgpu::RenderState,
        seed: &CapturePipelineSeed,
    ) -> Option<Self> {
        // Native wgpu compares context-local IDs. Require this editor's
        // renderer origin too, and use the seed's own device and queue even
        // though the caller's state should be another clone of them.
        let compatible = std::sync::Arc::ptr_eq(&state.renderer, &seed.state.renderer)
            && state.device == seed.state.device
            && state.queue == seed.state.queue;
        compatible.then(|| Self::with_scene_shader_progress(
            &seed.state, false, include_str!("shaders/viewport.wgsl"), Some(seed), |_| {},
        ))
    }

    pub(crate) fn supports_lakes(&self) -> bool {
        crate::water::supported(self.state.adapter.get_info().backend)
    }

    pub(crate) fn device_info(&self) -> DeviceInfo {
        let info = self.state.adapter.get_info();
        let limits = self.state.device.limits();
        DeviceInfo {
            name: info.name,
            backend: format!("{:?}", info.backend),
            vendor_id: info.vendor,
            device_id: info.device,
            device_type: format!("{:?}", info.device_type),
            driver: info.driver,
            driver_info: info.driver_info,
            max_texture_2d: limits.max_texture_dimension_2d,
            msaa4: self.msaa4_supported,
            lakes: crate::water::supported(info.backend),
        }
    }

    pub(crate) fn render_state(&self) -> egui_wgpu::RenderState {
        self.state.clone()
    }

    fn with_target(state: &egui_wgpu::RenderState, display: bool) -> Self {
        Self::with_scene_shader(state, display, include_str!("shaders/viewport.wgsl"))
    }

    #[cfg(test)]
    pub(crate) fn capture_with_shader(state: &egui_wgpu::RenderState, scene_shader: &str) -> Self {
        Self::with_scene_shader(state, false, scene_shader)
    }

    fn with_scene_shader(state: &egui_wgpu::RenderState, display: bool, scene_shader: &str) -> Self {
        Self::with_scene_shader_progress(state, display, scene_shader, None, |_| {})
    }

    pub(crate) fn new_with_progress(state: &egui_wgpu::RenderState, progress: impl Fn(u8)) -> Self {
        Self::with_scene_shader_progress(state, true, include_str!("shaders/viewport.wgsl"), None, progress)
    }

    fn with_scene_shader_progress(
        state: &egui_wgpu::RenderState,
        display: bool,
        scene_shader: &str,
        seed: Option<&CapturePipelineSeed>,
        progress: impl Fn(u8),
    ) -> Self {
        let device = &state.device;
        let shader = seed.is_none().then(|| device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport"),
            source: wgpu::ShaderSource::Wgsl(scene_shader.into()),
        }));
        progress(10);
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
        let live_sun_edge = live_shadow_edge(0, device.limits().max_texture_dimension_2d);
        let live_view = live_depth_view(device, live_sun_edge, "live sun depth map");
        let live_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live sun transform"),
            size: 144,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let live_spot_edge = live_spot_shadow_edge(0, device.limits().max_texture_dimension_2d);
        let spot_view = live_depth_view(device, live_spot_edge, "live spot depth map");
        let spot_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live spot transform"),
            size: 144,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let contact_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("contact camera depth map"),
                size: wgpu::Extent3d {
                    width: CONTACT_DEPTH_EDGE,
                    height: CONTACT_DEPTH_EDGE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let contact_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("contact camera transform"),
            size: 144,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_layout = seed.map(|s| s.camera_layout.clone()).unwrap_or_else(|| {
            let mut camera_entries = vec![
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
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(80),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(80),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
            ];
            camera_entries.extend(crate::room_light::gpu::Gpu::entries());
            camera_entries.extend(crate::environment_probe::Gpu::entries());
            camera_entries.push(crate::room_light::gpu::Gpu::depth_entry());
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("viewport camera and effects"),
                entries: &camera_entries,
            })
        });
        let room_light = crate::room_light::gpu::Gpu::new(device);
        let environment = crate::environment_probe::Gpu::new(device, &state.queue);
        let camera_group = bind_camera_effects(device, &camera_layout, [
            camera.as_entire_binding(), scene_buffer.as_entire_binding(),
            shadow_buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&shadow_view),
            live_buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&live_view),
            spot_buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&spot_view),
            wgpu::BindingResource::TextureView(&contact_view),
        ].into_iter().chain(room_light.resources()).chain(environment.bindings()).chain(std::iter::once(room_light.depth_resource())));
        let layout = seed.is_none().then(|| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport pipeline layout"),
            bind_group_layouts: &[&camera_layout],
            push_constant_ranges: &[],
        }));
        let anisotropy = if state.adapter.get_downlevel_capabilities().flags
            .contains(wgpu::DownlevelFlags::ANISOTROPIC_FILTERING) { 4 } else { 1 };
        let mut materials = MaterialResources::new(device, &state.queue, anisotropy);
        if let Some(s) = seed {
            materials.layout = s.material_layout.clone();
        }
        let depth = seed.map(|s| s.depth.clone()).unwrap_or_else(|| {
            DepthPrograms::new(device, shader.as_ref().unwrap(), &materials.layout)
        });
        let live_sun = LiveDepthShadow::new(device, live_view, live_buffer, &depth);
        let live_spot = LiveDepthShadow::new(device, spot_view, spot_buffer, &depth);
        let contact_depth = LiveDepthShadow::new(device, contact_view, contact_buffer, &depth);
        let textured_layout = seed.is_none().then(|| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("textured viewport pipeline layout"),
            bind_group_layouts: &[&camera_layout, &materials.layout],
            push_constant_ranges: &[],
        }));
        progress(20);
        // The driver does not report progress inside one pipeline compile. Advance
        // only after a pipeline (or an earlier resource group) actually completes.
        let completed_pipelines = std::cell::Cell::new(0_u8);
        let pipeline = |label, topology, fragment, writes_depth, sky, textured| {
            let result = viewport_msaa::scene_pipeline(
                device, shader.as_ref().unwrap(), layout.as_ref().unwrap(),
                textured_layout.as_ref().unwrap(), label, topology, fragment,
                writes_depth, sky, textured, 1,
            );
            let completed = completed_pipelines.get() + 1;
            completed_pipelines.set(completed);
            progress(35 + 6 * completed.min(8));
            result
        };
        let grade_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("display grade"),
            size: DISPLAY_BUFFER_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (
            grade_layout, aces_lut_group, bloom_filter, grade_pipeline,
            accumulation_pipeline, resolve_motion_pipeline, lut_layout, custom_lut,
        ) = if let Some(s) = seed {
            (
                s.grade_layout.clone(), s.aces_lut_group.clone(), s.bloom_filter.without_targets(),
                s.grade_pipeline.clone(), s.accumulation_pipeline.clone(), s.resolve_motion_pipeline.clone(),
                s.lut_layout.clone(), s.custom_lut,
            )
        } else {
            let grade_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("linear HDR input"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(DISPLAY_BUFFER_SIZE),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding:3,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},
                            view_dimension:wgpu::TextureViewDimension::D2,multisampled:false},
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding:4,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Depth,
                            view_dimension:wgpu::TextureViewDimension::D2,multisampled:false},
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding:6,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},
                            view_dimension:wgpu::TextureViewDimension::D2,multisampled:false},
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding:5,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},
                            view_dimension:wgpu::TextureViewDimension::D2,multisampled:false},
                    },
                    wgpu::BindGroupLayoutEntry {binding:7,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                    wgpu::BindGroupLayoutEntry {binding:8,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                    wgpu::BindGroupLayoutEntry {binding:9,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                    wgpu::BindGroupLayoutEntry {binding:10,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Depth,view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                    wgpu::BindGroupLayoutEntry {binding:11,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Buffer {ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,min_binding_size:wgpu::BufferSize::new(viewport_spot_bounce::PARAM_BYTES)}},
                    wgpu::BindGroupLayoutEntry {binding:12,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                    wgpu::BindGroupLayoutEntry {binding:13,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                    wgpu::BindGroupLayoutEntry {binding:14,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
                        ty:wgpu::BindingType::Texture {sample_type:wgpu::TextureSampleType::Float{filterable:false},view_dimension:wgpu::TextureViewDimension::D2,multisampled:false}},
                ],
            });
            let aces_lut_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ACES 1.3 display LUT"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
            let aces_lut = device.create_texture_with_data(
                &state.queue,
                &wgpu::TextureDescriptor {
                    label: Some("ACES 1.3 / sRGB SDR LUT"),
                    size: wgpu::Extent3d {
                        width: ACES_LUT_SIZE,
                        height: ACES_LUT_SIZE,
                        depth_or_array_layers: ACES_LUT_SIZE,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                ACES_LUT,
            );
            let aces_lut_view = aces_lut.create_view(&Default::default());
            let aces_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ACES 1.3 trilinear sampler"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let aces_lut_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ACES 1.3 display LUT and sampler"),
                layout: &aces_lut_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&aces_lut_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&aces_sampler),
                    },
                ],
            });
            let grade_source = DISPLAY_SHADER;
            // Use the spare negative range of the reactive flag only in
            // native tests. Production shaders have a constant tap budget.
            #[cfg(test)]
            let grade_source = if std::env::var_os("RUST3D_SSR_AUDIT").is_some() {
                std::borrow::Cow::Owned(grade_source.replace("let ssr_budget = 3u;",
                    "let ssr_budget = select(3u, u32(max(0., -display.extra.w)), display.extra.w < 0.);")
                    .replace("fn ssr_guard() -> bool { return true; }",
                        "fn ssr_guard() -> bool { return display.extra.w != -3.; }"))
            } else {
                std::borrow::Cow::Borrowed(grade_source)
            };
            let grade_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("display grade"),
                source: wgpu::ShaderSource::Wgsl(grade_source.into()),
            });
            let bloom_filter = viewport_bloom::Bloom::new(device);
            let grade_pipeline_layout =
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("display grade"),
                    bind_group_layouts: &[&grade_layout, &aces_lut_layout, &bloom_filter.layout],
                    push_constant_ranges: &[],
                });
            let resolve_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("shutter resolve output"),
                bind_group_layouts: &[&grade_layout, &aces_lut_layout],
                push_constant_ranges: &[],
            });
            let make_display_pass = |entry, format, blend| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("filmic output transform"),
                    layout: Some(if entry == "resolve_motion" { &resolve_layout } else { &grade_pipeline_layout }),
                    vertex: wgpu::VertexState {
                        module: &grade_shader,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &grade_shader,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview: None,
                    cache: None,
                })
            };
            let add = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            let grade_pipeline = make_display_pass("fs", FORMAT, None);
            let accumulation_pipeline = make_display_pass(
                "accumulate",
                HDR_FORMAT,
                Some(wgpu::BlendState {
                    color: add,
                    alpha: add,
                }),
            );
            let resolve_motion_pipeline = make_display_pass("resolve_motion", FORMAT, None);
            (
                grade_layout, aces_lut_group, bloom_filter, grade_pipeline,
                accumulation_pipeline, resolve_motion_pipeline, aces_lut_layout, None,
            )
        };
        let target = Target::new(device, [1, 1], &grade_layout, &grade_buffer);
        let texture = display.then(|| {
            state.renderer.write().register_native_texture(
                device,
                &target.color_view,
                wgpu::FilterMode::Linear,
            )
        });
        progress(35);
        let viewport = Self {
            state: state.clone(),
            meshes: seed.map(|s| s.meshes.clone()).unwrap_or_else(|| pipeline(
                "viewport meshes",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh",
                true,
                false,
                false,
            )),
            unlit_meshes: seed.map(|s| s.unlit_meshes.clone()).unwrap_or_else(|| pipeline(
                "viewport unlit meshes",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_unlit",
                true,
                false,
                false,
            )),
            textured_meshes: seed.map(|s| s.textured_meshes.clone()).unwrap_or_else(|| pipeline(
                "viewport materials",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_textured",
                true,
                false,
                true,
            )),
            textured_unlit: seed.map(|s| s.textured_unlit.clone()).unwrap_or_else(|| pipeline(
                "viewport unlit materials",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_textured_unlit",
                true,
                false,
                true,
            )),
            glass: seed.map(|s| s.glass.clone()).unwrap_or_default(),
            blended_meshes: seed.map(|s| s.blended_meshes.clone()).unwrap_or_else(|| pipeline(
                "viewport translucent",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_textured",
                false,
                false,
                true,
            )),
            blended_unlit: seed.map(|s| s.blended_unlit.clone()).unwrap_or_else(|| pipeline(
                "viewport translucent unlit",
                wgpu::PrimitiveTopology::TriangleList,
                "mesh_textured_unlit",
                false,
                false,
                true,
            )),
            sky: seed.map(|s| s.sky.clone()).unwrap_or_else(|| pipeline(
                "viewport sky",
                wgpu::PrimitiveTopology::TriangleList,
                "sky_fs",
                false,
                true,
                false,
            )),
            grid: seed.map(|s| s.grid.clone()).unwrap_or_else(|| pipeline(
                "viewport grid",
                wgpu::PrimitiveTopology::TriangleList,
                "grid_fs",
                false,
                false,
                false,
            )),
            unlit: false,
            view_mode: ViewMode::default(),
            realtime: false,
            screen_ambient_occlusion: false,
            material_quality: 0,
            outdoor: false,
            fov_deg: 45.0,
            projection: Projection::Perspective,
            near_clip: None,
            far_clip: None,
            exposure_ev: 0.0,
            sensor_aspect: None,
            display_grade: DisplayGrade::default(),
            focus_blur: None,
            last_focus_blur: None,
            temporal_aa: false,
            reprojected_taa: false,
            #[cfg(test)] taa_shadow_rejection:true,
            #[cfg(test)] taa_reflection_rejection:true,
            #[cfg(test)] legacy_ssgi:false,
            #[cfg(test)] ssr_audit:0,
            #[cfg(test)] legacy_spot_reconstruction:false,
            camera_history: None,
            previous_reprojected_taa: false,
            history_context:None,
            msaa4: false,
            msaa4_supported: viewport_msaa::supported(&state.adapter),
            previous_msaa4: false,
            multisampled_scene: None,
            surface_passes: [None,None,None],
            custom_scene_shader: (scene_shader != include_str!("shaders/viewport.wgsl"))
                .then(|| scene_shader.into()),
            multisampled_target: None,
            occlusion_enabled: false,
            gpu_instancing: false,
            gpu_indirect: false,
            indirect_stream: None,
            occlusion: None,
            taa_samples: 0,
            previous_taa: false,
            draw_distance: None,
            last_draw_distance: None,
            meter: None,
            #[cfg(test)] legacy_meter: false,
            grade_buffer,
            grade_layout,
            stock_aces: seed.map_or_else(|| aces_lut_group.clone(), |s| s.stock_aces.clone()),
            aces_lut_group,
            aces_lut_layout: lut_layout,
            custom_lut,
            grade_pipeline,
            spot_half_pipeline:None,
            spot_relay_pipeline:None,
            bloom_filter,
            accumulation_pipeline,
            resolve_motion_pipeline,
            temporal_target: None,
            linear_capture: false,
            transparent_capture: false,
            last_linear_accumulated: false,
            velocity_blur: None,
            last_used_velocity_blur: false,
            last_grade: None,
            last_spot_inspection: false,
            lut_revision: 0,
            last_lut_revision: 0,
            finish_frame: 0,
            last_finish_frame: 0,
            materials,
            show_grid: true,
            grid_step: 0.1,
            camera,
            camera_group,
            camera_group_dirty: false,
            room_light,
            environment,
            scene_buffer,
            shadow_buffer,
            shadow_texture,
            live_sun,
            live_sun_edge,
            live_spot_edge,
            live_spot,
            contact_depth,
            baked_shadow: None,
            scene_effects: SceneEffects::zeroed(),
            lake_camera_layout: camera_layout,
            lake_pass: seed.and_then(|s| s.lake_pass.clone()),
            selection_outline: None,
            particle_time: 0.,
            cloud_time: 0.,
            emitters: Vec::new(),
            particle_inputs: Vec::new(),
            particle_view: None,
            particle_meshes: Vec::new(),
            particle_palette: None,
            rain_sample: None,
            rain_view: None,
            rain_mesh: None,
            last_scene_effects: None,
            instance_buffer: make_instance_buffer(device, 32),
            instances_allocated: 32,
            skin: None,
            target,
            texture,
            last_view: None,
            last_instances: Vec::new(),
            work: ViewportWork::default(),
            #[cfg(test)]
            render_passes: 0,
        };
        progress(90);
        viewport
    }

    pub(crate) fn texture_memory(&self) -> crate::texture_telemetry::TextureMemory {
        self.materials.texture_meter.snapshot()
    }

    pub fn upload(&self, mesh: &Mesh) -> GpuMesh {
        let mut gpu = upload_vertices(&self.state.device, &mesh.vertices, &mesh.name);

        gpu.draw_sections = mesh
            .draw_sections
            .iter()
            .filter_map(|range| {
                let vertices = mesh
                    .vertices
                    .get(range.start as usize..range.end as usize)?;
                Some((range.clone(), DrawBounds::new(vertices)?))
            })
            .collect();
        // Malformed section metadata must never cause partial draws.
        if gpu.draw_sections.len() != mesh.draw_sections.len() {
            gpu.draw_sections.clear();
        }
        gpu.textured = self
            .materials
            .upload(&self.state.device, &self.state.queue, mesh);
        gpu.bounce_triangles=viewport_spot_bvh::opaque_triangles(mesh,gpu.textured.is_some());
        if gpu.textured.is_some() && mesh.rig.is_none() && mesh.primitives.len() > 1 {
            gpu.opaque_section_bounds = mesh.primitives.iter().map(|prim| {
                if mesh.materials.get(prim.material)?.uses_blending() {
                    return None;
                }
                let end = prim.first.checked_add(prim.count)?;
                DrawBounds::new(mesh.vertices.get(prim.first as usize..end as usize)?)
            }).collect();
        }
        gpu
    }

    pub(crate) fn class_variant(&self, base: &GpuMesh, look: &crate::actor_classes::Look) -> GpuMesh {
        let mut mesh = base.clone();
        if let Some(materials) = mesh.textured.as_mut() {
            let mut groups = materials.materials.to_vec();
            for (&slot, surface) in look {
                if let Some(binding) = materials.bindings.get(slot) {
                    let mut factors = binding.params;
                    factors.base[..3].copy_from_slice(&surface.color);
                    factors.params[0] = surface.metallic;
                    factors.params[1] = surface.roughness;
                    if materials.rough_glass[slot] != factors.needs_frost() {
                        std::sync::Arc::make_mut(&mut materials.rough_glass)[slot] = factors.needs_frost();
                    }
                    groups[slot] = self.materials.material_group(&self.state.device, binding, factors);
                }
            }
            materials.materials = groups.into();
            mesh.id = next_mesh_id();
        }
        mesh
    }

    pub(crate) fn rig_mesh_key(&self, original: &GpuMesh) -> u64 {
        original.id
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
        variant.deformation_key = Some(variant.id);
        variant.surface = original.surface;
        variant.terrain_half_extent = original.terrain_half_extent;
        variant.textured = original.textured.clone();
        refresh_variant_bounds(&mut variant, vertices);
        variant
    }

    /// Rewrite a posed variant in place: same vertex count and material slots,
    /// only positions/normals change. Returns false when the counts differ and
    /// the caller must fall back to [`Self::upload_variant`].
    pub(crate) fn update_variant(&mut self, variant: &mut GpuMesh, vertices: &[Vertex]) -> bool {
        if variant.count as usize != vertices.len() {
            return false;
        }
        // A new revision invalidates instance caches and shadow casters that
        // compare mesh ids instead of vertex contents.
        variant.id = next_mesh_id();
        variant.shadow_geometry_key = variant.id;
        // CPU-posed geometry is not eligible for cached static BVH triangles.
        variant.bounce_triangles=std::sync::Arc::from([]);
        self.state.queue.write_buffer(
            &variant.vertices,
            0,
            bytemuck::cast_slice(vertices),
        );
        refresh_variant_bounds(variant, vertices);
        true
    }

    /// Reuse the project look in secondary viewports on this device. Comparing
    /// the binding, not just the cube dimensions, catches same-size replacements.
    pub(crate) fn sync_color_lut(&mut self, source: &Self) {
        if self.custom_lut.is_none() && source.custom_lut.is_none() { return; }
        if self.aces_lut_group != source.aces_lut_group {
            self.aces_lut_group = source.aces_lut_group.clone();
            self.custom_lut = source.custom_lut;
            self.lut_revision = self.lut_revision.wrapping_add(1);
        }
    }

    /// Replace the display LUT. `None` restores the baked ACES 1.3 SDR LUT.
    pub(crate) fn set_color_lut(&mut self, lut: Option<&crate::lut_cube::CubeLut>) {
        let device = &self.state.device;
        let Some(lut) = lut else {
            if self.custom_lut.take().is_some() {
                self.aces_lut_group = self.stock_aces.clone();
                self.lut_revision = self.lut_revision.wrapping_add(1);
            }
            return;
        };
        let (label, size, data) = ("color grade LUT", lut.size, lut.data_rgba16f.as_slice());
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: size,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.state.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size * 8),
                rows_per_image: Some(size),
            },
            wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: size,
            },
        );
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("display LUT sampler"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        self.aces_lut_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("display LUT and sampler"),
            layout: &self.aces_lut_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        self.custom_lut = Some(size);
        self.lut_revision = self.lut_revision.wrapping_add(1);
    }

    /// GPU-skinned posed variant: `base` supplies materials, UVs and draw
    /// sections, while positions/normals are posed by [`Self::skin_variant`].
    pub(crate) fn gpu_skin_variant(
        &mut self,
        base: &GpuMesh,
        data: &crate::rig::GpuSkinData,
    ) -> Option<GpuMesh> {
        if data.rest.is_empty()
            || data.rest.len() != data.influences.len()
            || data.rest.len() != base.count as usize
        {
            return None;
        }
        let layout = self.skin_program().layout.clone();
        let device = &self.state.device;
        let rest = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("skin rest"),
            contents: bytemuck::cast_slice(&data.rest),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let influences = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("skin influences"),
            contents: bytemuck::cast_slice(&data.influences),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let storage = |label, contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let zero = [0u32; 4];
        let morph_ranges = if data.morph_ranges.is_empty() {
            storage("skin morph ranges", bytemuck::cast_slice(&zero))
        } else {
            storage("skin morph ranges", bytemuck::cast_slice(&data.morph_ranges))
        };
        let morph_entries = if data.morph_entries.is_empty() {
            storage("skin morph entries", bytemuck::cast_slice(&zero))
        } else {
            storage("skin morph entries", bytemuck::cast_slice(&data.morph_entries))
        };
        let morph_deltas = if data.morph_deltas.is_empty() {
            storage("skin morph deltas", bytemuck::cast_slice(&[0.0f32; 6]))
        } else {
            storage("skin morph deltas", bytemuck::cast_slice(&data.morph_deltas))
        };
        let palette = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("skin palette"),
            size: (data.joints * std::mem::size_of::<crate::rig::GpuJoint>()).max(16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let weights = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("skin morph weights"),
            size: crate::mouth::MORPH_UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let posed = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("skinned character"),
            size: (data.rest.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpu skinning"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: rest.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: influences.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: palette.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: posed.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: weights.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: morph_ranges.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: morph_entries.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: morph_deltas.as_entire_binding() },
            ],
        });
        let mut variant = base.clone();
        variant.id = next_mesh_id();
        variant.deformation_key = Some(variant.id);
        variant.shadow_geometry_key = variant.id;
        // Posed bounds are only known after skinning; skipping the cull keeps
        // moving limbs from being clipped by the rest-pose box.
        variant.draw_bounds = None;
        variant.vertices = posed;
        variant.skin = Some(GpuSkin { palette, weights, group, joints: data.joints });
        variant.bounce_triangles=std::sync::Arc::from([]);
        Some(variant)
    }

    /// Skin one posed variant on the GPU, publishing its palette and morph
    /// weights. Returns false when the variant was not built by
    /// [`Self::gpu_skin_variant`].
    pub(crate) fn skin_variant(
        &mut self,
        variant: &mut GpuMesh,
        palette: &[crate::rig::GpuJoint],
        weights: &[f32; crate::mouth::TOTAL_MORPHS],
    ) -> bool {
        let Some(skin) = variant.skin.as_ref() else {
            return false;
        };
        if palette.len() != skin.joints || variant.count == 0 {
            return false;
        }
        let (group, palette_buffer, weights_buffer) =
            (skin.group.clone(), skin.palette.clone(), skin.weights.clone());
        let pipeline = self.skin_program().pipeline.clone();
        let mut padded = [0.0f32; crate::mouth::MORPH_PADDED];
        padded[..weights.len()].copy_from_slice(weights);
        self.state.queue.write_buffer(&palette_buffer, 0, bytemuck::cast_slice(palette));
        self.state.queue.write_buffer(&weights_buffer, 0, bytemuck::cast_slice(&padded));
        let mut encoder = self.state.device.create_command_encoder(
            &wgpu::CommandEncoderDescriptor { label: Some("gpu skinning") },
        );
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("gpu skinning"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(variant.count.div_ceil(64), 1, 1);
        }
        self.state.queue.submit([encoder.finish()]);
        variant.id = next_mesh_id();
        variant.shadow_geometry_key = variant.id;
        true
    }

    fn skin_program(&mut self) -> &SkinProgram {
        if self.skin.is_none() {
            self.skin = Some(SkinProgram::new(&self.state.device));
        }
        self.skin.as_ref().expect("skin program was just created")
    }

    pub fn upload_landscape(&self, mesh: &Mesh, stage: bool) -> GpuMesh {
        let mut gpu = self.upload(mesh);
        gpu.surface = if stage { 2.0 } else if mesh.reference_grid { 3.0 } else { 1.0 };
        if !stage {
            if let Some(bounds) = gpu.draw_bounds {
                let half = bounds.min.abs().max(bounds.max.abs());
                gpu.terrain_half_extent = [half.x, half.z];
            }
        }
        gpu
    }

    /// Update lighting with the evaluated world transforms of visible scene actors.
    pub fn set_scene_effects<'a>(
        &mut self,
        actors: impl IntoIterator<Item = (&'a crate::project::SceneActor, Mat4)>,
    ) {
        self.set_scene_effects_sampled(
            actors.into_iter().map(|(scene, world)| ((), scene, world)),
            |(), settings, _, world| crate::particles::RenderInput::stationary(settings, world),
        );
    }

    /// Same authored motion sampling for editor displays and movies; only visible
    /// scene actors supplied by the caller contribute effects.
    pub(crate) fn set_timeline_scene_effects<'a>(
        &mut self,
        actors: impl IntoIterator<Item = (usize, &'a crate::project::Actor, Mat4)>,
        sequence: &crate::sequence::Sequence,
        blueprint: &crate::blueprint::Blueprint,
        use_keys: bool,
        preview_live_seconds: Option<f32>,
    ) {
        self.set_scene_effects_sampled(
            actors.into_iter().filter_map(|(index, actor, world)| {
                actor.scene.as_ref().map(|scene| ((index, actor), scene, world))
            }),
            |(index, actor), settings, time, world| crate::particles::RenderInput::timeline(
                settings, world, time, actor, index, sequence, blueprint, use_keys,
            ),
        );
        let season = sequence.season;
        if !season.is_off() {
            let appearance = season.appearance();
            self.scene_effects.season_leaf = appearance.foliage_tint.extend(1.).to_array();
            self.scene_effects.season_ground =
                appearance.ground_tint.extend(appearance.snow_coverage).to_array();
        }
        if let Some(weather) = sequence.weather.sample(self.particle_time, preview_live_seconds) {
            self.scene_effects.apply_weather(weather);
            if weather.conditions.rain_intensity > 0. {
                self.rain_sample = Some(weather);
            }
            if let Some(time) = weather.dynamic_time {
                self.cloud_time = time;
            }
        }
    }

    fn set_scene_effects_sampled<'a, K>(
        &mut self,
        actors: impl IntoIterator<Item = (K, &'a crate::project::SceneActor, Mat4)>,
        mut trace: impl FnMut(K, crate::particles::Emitter, f32, Mat4) -> crate::particles::RenderInput,
    ) {
        self.emitters.clear();
        self.rain_sample = None;
        let time = self.particle_time;
        self.scene_effects = SceneEffects::from_actors(actors.into_iter().map(|(key, scene, world)| {
            if let crate::project::SceneActor::ParticleEmitter(settings) = scene {
                if self.emitters.len() < 16 {
                    self.emitters.push(trace(key, *settings, time, world));
                }
            }
            (scene, world)
        }));
    }

    pub(crate) fn apply_editor_show_flags(
        &mut self,
        atmosphere: bool,
        cloud: bool,
        fog: bool,
        fx_tier: u8,
        shadow_tier: u8,
    ) {
        if !atmosphere {
            self.scene_effects.atmosphere[3] = 0.;
        }
        if !cloud {
            self.scene_effects.cloud_motion[3] = 1.;
            self.scene_effects.clouds[0] = 0.;
        }
        if !fog {
            self.scene_effects.fog[3] = 0.;
        }
        self.scene_effects.display[3] = f32::from(fx_tier);
        self.apply_shadow_tier(shadow_tier);
    }

    /// Apply after evaluating the scene. Keep preview-only effects and AO independent.
    pub(crate) fn apply_shadow_tier(&mut self, tier: u8) {
        let flags = self.scene_effects.display[3] as u8;
        self.scene_effects.display[3] = f32::from((flags & !(7 << 3)) | ((tier & 7) << 3));
    }

    #[cfg(test)]
    pub(crate) fn live_sun_map_edge(&self) -> u32 {
        self.live_sun_edge
    }

    #[cfg(test)]
    pub(crate) fn active_particle_meshes(&self) -> usize {
        self.particle_meshes.len()
    }

    pub(crate) fn hide_precipitation(&mut self) {
        self.rain_sample = None;
    }

    fn prepare_rain(&mut self, eye: Vec3, visible: bool) {
        let sample = self.rain_sample.filter(|_| visible).map(|sample| (sample, eye));
        if self.rain_view != sample {
            self.rain_mesh = sample.and_then(|(sample, eye)| {
                let mesh = storm_render::rain_mesh(sample, eye);
                (!mesh.vertices.is_empty()).then(|| self.upload(&mesh))
            });
            self.rain_view = sample;
        }
    }

    fn prepare_particles(&mut self, eye: Vec3) {
        if self.emitters.is_empty() {
            self.particle_inputs.clear();
            self.particle_meshes.clear();
            self.particle_view = None;
            return;
        }
        let view = (self.particle_time, eye);
        if self.particle_view == Some(view) && self.particle_inputs == self.emitters {
            return;
        }
        // Every emitter uses the same twelve sprite opacity materials; tint
        // lives in the vertices. Rebinding the palette per emitter per sample
        // can exhaust DX12's sampler heap even when video memory is available.
        self.particle_meshes.clear();
        let device = &self.state.device;
        let queue = &self.state.queue;
        for input in &self.emitters {
            let mesh = input.mesh(self.particle_time, eye);
            if mesh.vertices.is_empty() {
                continue;
            }
            let palette = self.particle_palette.get_or_insert_with(|| {
                self.materials.bind_palette(device, queue, &mesh.materials)
            });
            let mut gpu = upload_vertices(device, &mesh.vertices, &mesh.name);
            gpu.textured = self.materials.upload_with_palette(device, queue, &mesh, Some(palette));
            self.particle_meshes.push(gpu);
        }
        self.particle_inputs.clone_from(&self.emitters);
        self.particle_view = Some(view);
    }

    /// CPU bake data is uploaded only when the active bake changes, not every frame.
    pub(crate) fn set_environment(&mut self, value: Option<&crate::environment_probe::Resolved>) {
        let (changed,rebind) = self.environment.set(&self.state.device,&self.state.queue,value);
        self.camera_group_dirty |= rebind;
        if changed { self.last_view = None; }
    }

    pub(crate) fn set_room_lighting(&mut self, probes: Option<std::sync::Arc<crate::room_light::ProbeSet>>) {
        let lut_changed = probes.is_some() && self.environment.ensure_lut(&self.state.device, &self.state.queue);
        if self.room_light.set(&self.state.device, &self.state.queue, probes) || lut_changed {
            self.camera_group_dirty = true;
            self.last_view = None;
        }
    }

    fn rebuilt_camera_group(&self) -> wgpu::BindGroup {
        let baked = self.shadow_texture.create_view(&Default::default());
        bind_camera_effects(&self.state.device, &self.lake_camera_layout, [
            self.camera.as_entire_binding(), self.scene_buffer.as_entire_binding(),
            self.shadow_buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&baked),
            self.live_sun.buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&self.live_sun.view),
            self.live_spot.buffer.as_entire_binding(), wgpu::BindingResource::TextureView(&self.live_spot.view),
            wgpu::BindingResource::TextureView(&self.contact_depth.view),
                ].into_iter().chain(self.room_light.resources()).chain(self.environment.bindings()).chain(std::iter::once(self.room_light.depth_resource())))
    }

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

    pub(crate) fn local_bounds(mesh: &GpuMesh) -> Option<(Vec3, Vec3)> {
        mesh.draw_bounds.map(|b| (b.min, b.max))
    }

    pub(crate) fn shadow_geometry_key(mesh: &GpuMesh) -> u64 {
        mesh.shadow_geometry_key
    }

    pub(crate) fn drawable_size(&self, size: [u32; 2]) -> [u32; 2] {
        // Headless movie targets may supersample; the editing viewport stays capped.
        let max_edge = if self.texture.is_some() { 2048 } else { 2560 };
        limit_size(
            size,
            self.state
                .device
                .limits()
                .max_texture_dimension_2d
                .min(max_edge),
        )
    }

    pub(crate) fn drawable_extent(&self) -> [u32; 2] {
        self.target.size
    }

    pub fn active_view_mode(&self) -> ViewMode {
        if self.unlit {
            ViewMode::Unlit
        } else {
            self.view_mode
        }
    }

    pub(crate) fn set_gpu_indirect(&mut self, requested: bool) {
        let enabled = requested && self.gpu_instancing && viewport_indirect::Stream::supported(&self.state);
        if self.gpu_indirect != enabled {
            self.gpu_indirect = enabled;
            self.last_view = None;
            if !enabled { self.indirect_stream = None; }
        }
    }

    pub(crate) fn set_gpu_instancing(&mut self, enabled: bool) {
        if self.gpu_instancing != enabled {
            self.gpu_instancing = enabled;
            self.last_view = None;
        }
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        self.unlit = mode == ViewMode::Unlit;
        self.view_mode = if self.unlit { ViewMode::Lit } else { mode };
    }

    pub fn view_config(&self) -> ViewConfig {
        ViewConfig {
            projection: self.projection,
            fov_deg: self.fov_deg,
            near_clip: self.near_clip,
            far_clip: self.far_clip,
        }
    }

    pub(crate) fn texture_id(&self) -> Option<TextureId> {
        self.texture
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
        self.render_temporal(size, camera, instances, None);
    }

    /// A consecutive run of samples starts at 0 and publishes only at count-1.
    pub(crate) fn needs_occlusion_poll(&self) -> bool {
        self.occlusion
            .as_ref()
            .is_some_and(|o| !o.failed && o.grid.is_none())
    }

    #[cfg(test)]
    pub(crate) fn set_ssr_audit(&mut self, budget: u8) {
        self.ssr_audit = budget;
        self.last_grade = None;
    }

    pub(crate) fn hardware_msaa_supported(&self) -> bool { self.msaa4_supported }

    pub(crate) fn preview_uses_custom_lut(&self) -> bool {
        self.custom_lut.is_some() && self.last_lut_revision == self.lut_revision
            && self.last_grade.is_some_and(|grade| !grade.bypass_custom_lut && !grade.neutral_lut)
            && !self.active_view_mode().diagnostic()
    }

    fn ambient_occlusion_enabled(&self, mode: ViewMode, grade: &DisplayGrade) -> bool {
        self.screen_ambient_occlusion && !self.unlit && mode == ViewMode::Lit
            && grade.ao_intensity > 0. && grade.ao_radius > 0.
    }

    /// The last composited main view, not the selected camera's authored overrides.
    pub(crate) fn post_preview_snapshot(&self) -> Option<(DisplayGrade, bool, bool, bool, bool)> {
        let grade = self.last_grade?;
        let mode = self.active_view_mode();
        let dof = self.last_focus_blur.is_some_and(|focus| focus.normalized_radius > 0.)
            && !self.projection.is_orthographic() && !mode.diagnostic();
        let ao = self.ambient_occlusion_enabled(mode, &grade);
        Some((grade, dof, ao, self.previous_msaa4, self.previous_taa))
    }

    /// Explicit edit/camera cut or discontinuous timeline seek, even if
    /// camera poses are nearly identical. No history is shared across it.
    pub(crate) fn set_camera_taa_context(&mut self,camera:Option<usize>,cut:Option<u32>,frame:Option<u32>) {
        let changed=self.history_context.is_some_and(|(old_camera,old_cut,old_frame)| {
            old_camera!=camera || old_cut!=cut || match (old_frame,frame) {
                (Some(a),Some(b))=>b<a || b>a.saturating_add(1),
                (None,None)=>false,
                _=>true,
            }
        });
        if changed && self.reprojected_taa {self.last_view=None;}
        self.history_context=Some((camera,cut,frame));
    }

    pub(crate) fn needs_aa_samples(&self) -> bool {
        self.temporal_aa && (1..if self.previous_reprojected_taa {8}else{4}).contains(&self.taa_samples)
    }

    pub(crate) fn render_temporal(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
        temporal: Option<(usize, usize)>,
    ) {
        self.render_sample(size, camera, instances, temporal, false, None);
    }

    pub(crate) fn render_movie_sample(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
        temporal: Option<(usize, usize)>,
    ) {
        self.render_sample(size, camera, instances, temporal, true, None);
    }

    pub(crate) fn render_movie_velocity(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
        motion: &VelocityMotion,
    ) {
        self.render_sample(size, camera, instances, None, true, Some(motion));
    }

    fn render_sample(
        &mut self,
        size: [u32; 2],
        camera: &OrbitCamera,
        instances: &[Instance<'_>],
        temporal: Option<(usize, usize)>,
        movie_jitter: bool,
        motion: Option<&VelocityMotion>,
    ) {
        debug_assert!(temporal.is_none_or(|(i, count)| count >= 2 && i < count));
        let size = self.drawable_size(size);
        let config = self.view_config();
        // Inspect the actual Lit receiver and its active light, not the
        // diagnostic geometry shader. Never apply the gain to an export.
        let requested = self.active_view_mode();
        let inspect_spot = requested == ViewMode::SpotBounce && !movie_jitter && temporal.is_none();
        let mode = if requested == ViewMode::SpotBounce { ViewMode::Lit } else { requested };
        let grade = if mode.diagnostic() {
            DisplayGrade::default()
        } else {
            self.display_grade
        };
        let linear_capture = movie_jitter && self.linear_capture && !mode.diagnostic();
        let transparent_capture = linear_capture && self.transparent_capture;
        if transparent_capture {
            // Preserve lighting/probes, but exclude the world backdrop and fog
            // so this foreground plate can be composited over another background.
            self.scene_effects.fog[3] = 0.;
            self.scene_effects.aerial[0] = 0.;
            self.scene_effects.fog_lighting[0] = 0.;
            self.scene_effects.fog_lighting[2] = 0.;
        }
        // EXR data passes read the half-float target directly. Reserve a
        // private shader selector for lossless Z, not the editor's false color.
        let data_pass = movie_jitter && matches!(mode, ViewMode::SceneDepth | ViewMode::WorldNormal | ViewMode::ActorColors);
        self.scene_effects.display[0] = if data_pass && mode == ViewMode::SceneDepth { 19. } else { mode as u8 as f32 };
        let ao = self.ambient_occlusion_enabled(mode, &grade);
        self.scene_effects.display[3] = (((self.scene_effects.display[3] as u32) & 127) | (u32::from(ao) << 7)) as f32;
        self.scene_effects.weather_ground[2] = grade.ao_radius.max(0.);
        self.scene_effects.weather_ground[3] = self.display_grade.ao_intensity.clamp(0.0, 4.0);
        self.scene_effects.display[1] = f32::from(self.outdoor);
        let camera_basis = camera.basis(config);
        let lake_count = if self.supports_lakes() {
            self.scene_effects.lake_frame[0] as usize
        } else {
            0
        };
        self.scene_effects.lake_frame[2] = camera_basis.near;
        self.scene_effects.lake_frame[3] = camera_basis.far;
        if lake_count > 0 {
            self.scene_effects.lake_frame[1] = self.cloud_time.max(0.);
            let distance = |lake: &crate::water::LakeGpu| {
                let [x, y, z, _] = lake.center_ripple;
                (Vec3::new(x, y, z) - camera_basis.eye).dot(-camera_basis.back)
            };
            self.scene_effects.lakes[..lake_count]
                .sort_by(|a, b| distance(b).total_cmp(&distance(a)));
        }
        self.prepare_particles(camera_basis.eye);
        self.prepare_rain(camera_basis.eye, !mode.diagnostic() && !self.unlit);
        // Cardinal drafting views keep a neutral background. Orthographic
        // cameras opt in through authored sky actors or a visible panorama;
        // the implicit outdoor starter backdrop remains perspective-only.
        let camera_view = config.projection.cardinal().is_none();
        let ortho = config.projection.is_orthographic();
        let moving_clouds = if self.scene_effects.cloud_motion[3] > 0. {
            self.scene_effects.clouds[0] > 0.
                && self.scene_effects.clouds[1] > 0.
                && (self.scene_effects.cloud_motion[0] != 0.
                    || self.scene_effects.cloud_motion[1] != 0.)
        } else {
            self.outdoor && !ortho && self.scene_effects.atmosphere[3] <= 0.
        };
        self.scene_effects.cloud_motion[2] =
            if moving_clouds && camera_view {
                self.cloud_time.max(0.)
            } else {
                0.
            };
        let combined;
        let instances = if self.particle_meshes.is_empty() && self.rain_mesh.is_none() {
            instances
        } else {
            combined = instances
                .iter()
                .copied()
                .chain(self.particle_meshes.iter().chain(self.rain_mesh.iter()).map(|mesh| Instance {
                    mesh,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }))
                .collect::<Vec<_>>();
            combined.as_slice()
        };
        let device = &self.state.device;
        let queue = &self.state.queue;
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
            self.material_quality,
            self.sensor_aspect,
        );
        let msaa = self.msaa4 && self.msaa4_supported && !mode.diagnostic();
        let static_view = size == self.target.size
            && self.previous_msaa4 == msaa
            && self.last_view == Some(view)
            && self.last_spot_inspection == inspect_spot
            && self.last_grade == Some(grade)
            && self.last_lut_revision == self.lut_revision
            && (grade.film_grain == 0. || self.last_finish_frame == self.finish_frame)
            && self.last_focus_blur == self.focus_blur
            && self
                .last_instances
                .iter()
                .copied()
                .eq(instances.iter().map(instance_key))
            && self.draw_distance == self.last_draw_distance;
        let unchanged = static_view && self.last_scene_effects == Some(self.scene_effects);
        let depth_unchanged = static_view
            && self.last_scene_effects.is_some_and(|mut previous| {
                // Cloud advection affects color but cannot change opaque depth.
                previous.cloud_motion[2] = self.scene_effects.cloud_motion[2];
                previous == self.scene_effects
            });
        let motion = motion.filter(|_| temporal.is_none() && !mode.diagnostic());
        let temporal_enabled=!inspect_spot && motion.is_none() && self.temporal_aa && self.texture.is_some() && temporal.is_none();
        let limits=device.limits();
        // Extra instancing rows are bounded by Plan::MAX_EXTRA_RECORDS.
        let row_count=instances.len().saturating_add(16_385).checked_next_power_of_two();
        let row_storage_supported=limits.max_storage_buffers_per_shader_stage>0 && limits.max_color_attachments>=3
            && limits.max_sampled_textures_per_shader_stage>=10
            && row_count.is_some_and(|n|(n as u64).saturating_mul(80)<=u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size));
        let reprojection=temporal_enabled && self.reprojected_taa && !movie_jitter && !msaa && row_storage_supported && self.custom_scene_shader.is_none() &&
            !self.show_grid && !mode.diagnostic() && matches!(mode,ViewMode::Lit|ViewMode::Unlit) &&
            lake_count==0 && self.particle_meshes.is_empty() && self.rain_mesh.is_none();
        let taa=temporal_enabled&&!reprojection;
        let camera_compatible=self.last_view.is_some_and(|old| {
            let prior=old.0.basis(config);
            old.1==view.1 && old.2==view.2 && old.3==view.3 && old.4==view.4 &&
            old.5==view.5 && old.6==view.6 && old.7==view.7 && old.8==view.8 &&
            prior.back.dot(camera_basis.back)>0.995 &&
            prior.eye.distance(camera_basis.eye)<(camera.distance*0.12).max(0.12) &&
            (camera.distance-old.0.distance).abs()<old.0.distance.max(0.01)*0.15
        });
        let history_valid=reprojection && self.previous_reprojected_taa && size==self.target.size &&
            camera_compatible && self.last_grade==Some(grade) && self.last_lut_revision==self.lut_revision &&
            self.last_focus_blur==self.focus_blur && self.last_scene_effects==Some(self.scene_effects) &&
            self.last_draw_distance==self.draw_distance &&
            self.camera_history.as_ref().is_some_and(|h|h.matches(size) && h.compatible_instances(&self.last_instances,instances));
        let use_occlusion = self.occlusion_enabled
            && !temporal_enabled
            && temporal.is_none()
            && self.sensor_aspect.is_none()
            && mode != ViewMode::Wireframe
            && self.texture.is_some();
        if use_occlusion {
            self.occlusion
                .get_or_insert_with(|| Occlusion::new(device))
                .poll(device, depth_unchanged);
        } else {
            self.occlusion = None;
        }
        let reduce_depth = depth_unchanged
            && self
                .occlusion
                .as_ref()
                .is_some_and(|o| !o.failed && o.grid.is_none() && o.pending.is_none());
        if !temporal_enabled || !self.previous_taa || !unchanged || reprojection!=self.previous_reprojected_taa {
            self.taa_samples = 0;
        }
        let settled=if reprojection{8}else{4};
        if temporal_enabled && self.taa_samples>=settled
            || !temporal_enabled
                && !self.previous_taa
                && temporal.is_none()
                // A live editor still animates when camera, scene time, or
                // material state changes. Static UI repaints can reuse color.
                && (self.texture.is_some() || !self.realtime)
                && unchanged
                && motion.is_none()
                && !self.last_used_velocity_blur
                && !reduce_depth
        {
            self.work.reused = true;
            return;
        }
        let mut work = ViewportWork {
            bloom_taps: if !linear_capture && grade.bloom > 0. { grade.bloom_taps } else { 0 },
            ..ViewportWork::default()
        };
        self.previous_taa = temporal_enabled;
        self.previous_reprojected_taa=reprojection;
        if reprojection {
            if self.camera_history.as_ref().is_none_or(|h|!h.matches(size)) {
                self.camera_history=Some(viewport_camera_taa::History::new(device,size,&self.lake_camera_layout,&self.materials.layout,
                    limits.max_vertex_buffers>=4 && limits.max_vertex_attributes>=14 &&
                    self.state.adapter.get_texture_format_features(wgpu::TextureFormat::Rgba32Float).allowed_usages.contains(wgpu::TextureUsages::RENDER_ATTACHMENT|wgpu::TextureUsages::TEXTURE_BINDING)));
            }
        } else {self.camera_history=None;}
        self.previous_msaa4 = msaa;
        if msaa {
            let scene = self.multisampled_scene.get_or_insert_with(|| {
                viewport_msaa::Scene::new(device, &self.lake_camera_layout, &self.materials.layout,
                    self.custom_scene_shader.as_deref().unwrap_or(include_str!("shaders/viewport.wgsl")))
            });
            if self.multisampled_target.as_ref().is_none_or(|t| t.size != size) {
                self.multisampled_target = Some(viewport_msaa::Target::new(device, size, &scene.depth_layout));
            }
        } else {
            self.multisampled_target = None;
        }
        let temporal = if taa {
            Some((self.taa_samples, 4))
        } else {
            temporal
        };
        if size != self.target.size {
            let mut target = Target::new(device, size, &self.grade_layout, &self.grade_buffer);
            // The spotlight capture and local-mesh BVHs are independent of
            // output dimensions. Keep their cache while resizing the viewport.
            std::mem::swap(&mut target.spot,&mut self.target.spot);
            target.rebind_grade(device,&self.grade_layout,&self.grade_buffer);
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
            self.temporal_target = None;
        }
        let surface_enabled = grade.ssr > 0.0001 && grade.ssr_max_roughness > 0. && !linear_capture;
        let spot_bounce_enabled=grade.spot_bounce>0.0001 && !linear_capture && !self.unlit && mode==ViewMode::Lit
            && (((self.scene_effects.display[3] as u32)>>3)&7)!=1 && !self.room_light.has_probes()
            && self.scene_effects.live_spot_projection().is_some();
        let half_spot=spot_bounce_enabled && !grade.spot_bounce_full_res;
        let relay = (spot_bounce_enabled && grade.spot_bounce_second)
            .then_some(if grade.spot_bounce_dense_sources {8} else {4});
        let relay_changed = self.target.configure_relay(device, relay);
        if self.target.configure_spot_half(device,half_spot) || relay_changed {
            self.target.rebind_grade(device,&self.grade_layout,&self.grade_buffer);
        }
        let gi_enabled=(grade.gi>0.0001 || spot_bounce_enabled) && !linear_capture;
        let surface_needed=surface_enabled || gi_enabled;
        let surface_index=usize::from(surface_enabled)+2*usize::from(gi_enabled);
        let surface_size=if surface_enabled { size } else { [1,1] };
        let gi_size=if gi_enabled { size } else { [1,1] };
        if self.target.surface.size != surface_size || self.target.surface.diffuse_size != gi_size {
            self.target.surface=viewport_surface::Target::new(device,surface_size,gi_size);
            self.target.rebind_grade(device,&self.grade_layout,&self.grade_buffer);
        }
        if surface_needed && self.surface_passes[surface_index-1].is_none() {
            self.surface_passes[surface_index-1]=Some(viewport_surface::Pass::new(device,&self.lake_camera_layout,&self.materials.layout,
                self.custom_scene_shader.as_deref().unwrap_or(include_str!("shaders/viewport.wgsl")),surface_enabled,gi_enabled));
        }
        self.last_linear_accumulated = linear_capture && temporal.is_some();
        if temporal.is_some() && self.temporal_target.as_ref().is_none_or(|t| t.size != size) {
            self.temporal_target = Some(TemporalTarget::new(
                device,
                &self.target,
                &self.grade_layout,
                &self.grade_buffer,
            ));
        }

        let mut payload: Vec<_> = std::iter::once(InstanceData::new(Mat4::IDENTITY, false))
            .chain(instances.iter().map(|item| {
                let mut data = InstanceData::new(item.transform, item.selected);
                data.selection[1] = item.mesh.surface;
                data.selection[2..4].copy_from_slice(&item.mesh.terrain_half_extent);
                data
            }))
            .collect();
        let gate = film_gate(size, self.sensor_aspect);
        let aspect = gate[2] / gate[3];
        let basis = camera.basis(config);
        let mut view_projection = basis.view_projection(aspect, config);
        // With a stationary camera, an independent moving actor supplies
        // fractional coverage through object motion itself. Jittering the
        // entire unchanged background can instead introduce visible shimmer.
        let object_moves=history_valid && self.last_view.is_some_and(|old|old.0==*camera)
            && self.last_instances.iter().zip(instances).any(|(old,item)|old.1!=item.transform||old.0!=item.mesh.id);
        let jitter = if reprojection {
            if history_valid && !object_moves {
                export_pixel_offset(self.camera_history.as_ref().unwrap().phase,8)
            } else {Some([0.,0.])}
        } else if taa {
            // Editor history is stationary only and resets on view or scene changes.
            Some([[0., 0.], [-0.375, -0.250], [0.375, -0.125], [0., 0.375]][self.taa_samples])
        } else if movie_jitter {
            // Each movie frame owns its accumulation; no history crosses a camera cut.
            temporal.and_then(|(index, count)| export_pixel_offset(index, count))
        } else {
            None
        };
        if let Some([x, y]) = jitter {
            view_projection =
                Mat4::from_translation(Vec3::new(2. * x / gate[2], 2. * y / gate[3], 0.))
                    * view_projection;
        }
        // Only the main beauty pass batches. Diagnostic actor IDs, shadows,
        // motion and selection continue to address the original instance rows.
        let distance = self.draw_distance.map(|limit| basis.back.extend(limit - basis.back.dot(basis.eye)));
        let instance_plan = if self.gpu_instancing && matches!(mode, ViewMode::Lit | ViewMode::Unlit) {
            let occlusion = self.occlusion.as_ref().and_then(|o| o.grid.as_ref());
            // Reprojected motion depends on CPU-addressable history rows.
            let indirect = self.gpu_indirect && !movie_jitter && !reprojection
                && occlusion.is_none() && self.texture.is_some();
            viewport_instancing::Plan::build(instances, &mut payload, view_projection, distance, occlusion, indirect)
        } else {
            viewport_instancing::Plan::default()
        };
        if payload.len() > self.instances_allocated {
            self.instances_allocated = payload.len().next_power_of_two();
            self.instance_buffer = make_instance_buffer(device, self.instances_allocated);
        }
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&payload));
        let draw_sky = (self.outdoor && !ortho)
            || self.scene_effects.atmosphere[3] > 0.0
            || (self.scene_effects.cloud_motion[3] > 0. && (!ortho || self.scene_effects.clouds[3] > 0.))
            || self.environment.show_background();
        let live_enabled = !self.unlit
            && !mode.diagnostic()
            && (((self.scene_effects.display[3] as u32) >> 3) & 7) != 1;
        let sun_slot = live_enabled.then(|| self.scene_effects.live_shadow_slot(1.)).flatten();
        let draw_background_fog = mode == ViewMode::Lit
            && self.scene_effects.fog[3] > 0.
            && ((self.scene_effects.fog_lighting[2] > 0. && sun_slot.is_some())
                || (self.scene_effects.fog_lighting[0] > 0.
                    && self.scene_effects.lights.iter().any(|light| {
                        light.position_kind[3] == 3. && light.color_power[3] > 0.
                    })));
        self.scene_effects.fog_lighting[1] = if draw_sky || !draw_background_fog {
            0.
        } else if self.sensor_aspect.is_some() {
            2.
        } else {
            1.
        };
        let vp = view_projection.to_cols_array_2d();
        let values = [
            vp[0],
            vp[1],
            vp[2],
            vp[3],
            basis.eye.extend(1.0).to_array(),
            (basis.right * aspect * basis.vertical_half)
                .extend(self.grid_step)
                .to_array(),
            (basis.up * basis.vertical_half).extend(grade.ssr_max_roughness.clamp(0.,1.)).to_array(),
            (-basis.back).extend(camera.distance).to_array(),
            [
                // 0 perspective, 1 orthographic camera, 2 cardinal editor.
                if camera_view { f32::from(ortho) } else { 2. },
                basis.grid_normal,
                exposure,
                f32::from(self.material_quality),
            ],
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
        viewport_indirect::Stream::encode(&mut self.indirect_stream, &self.state,
            &mut encoder, &instance_plan.gpu, view_projection, distance);
        let tier = ((self.scene_effects.display[3] as u32) >> 3) & 7;
        let edge = live_shadow_edge(if sun_slot.is_some() { tier } else { 0 },
            device.limits().max_texture_dimension_2d);
        if edge != self.live_sun_edge {
            self.live_sun.view = live_depth_view(device, edge, "live sun depth map");
            self.live_sun_edge = edge;
            self.live_sun.previous = None;
            self.live_sun.casters.clear();
            self.camera_group_dirty = true;
        }
        let spot_projection = live_enabled.then(|| self.scene_effects.live_spot_projection()).flatten();
        let spot_edge = live_spot_shadow_edge(if spot_projection.is_some() { tier } else { 0 },
            device.limits().max_texture_dimension_2d);
        if spot_edge != self.live_spot_edge {
            self.live_spot.view = live_depth_view(device, spot_edge, "live spot depth map");
            self.live_spot_edge = spot_edge;
            self.live_spot.previous = None;
            self.live_spot.casters.clear();
            self.camera_group_dirty = true;
        }
        if self.camera_group_dirty {
            self.camera_group = self.rebuilt_camera_group();
            self.camera_group_dirty = false;
        }
        let live_projection = sun_slot.map(|slot| {
            let direction = self.scene_effects.lights[slot].direction_range;
            let toward = -Vec3::new(direction[0], direction[1], direction[2]);
            (slot, live_sun_projection(&basis, camera.distance, toward, edge))
        });
        let contact_enabled = live_enabled && mode == ViewMode::Lit
            && self.scene_effects.lights.iter().any(|light| {
                light.color_power[3] > 0. && light.shadow_optics[1] > 0.
            });
        self.contact_depth.render(
            queue,
            &mut encoder,
            (contact_enabled || ao).then_some((0, view_projection)),
            (!ortho).then_some([basis.near, basis.far]),
            &self.instance_buffer,
            instances,
        );
        self.live_spot.render(
            queue,
            &mut encoder,
            spot_projection,
            None,
            &self.instance_buffer,
            instances,
        );
        self.live_sun.render(
            queue,
            &mut encoder,
            live_projection,
            None,
            &self.instance_buffer,
            instances,
        );
        let source_phase = viewport_spot_bounce::source_phase(movie_jitter, temporal);
        let repair = half_spot && grade.spot_bounce_dense_sources
            && viewport_spot_bounce::dense_shutter(movie_jitter, temporal);
        #[cfg(test)]
        let repair = repair && !self.legacy_spot_reconstruction;
        let bvh_binding_changed=self.target.spot.prepare(device,queue,&mut encoder,spot_projection.filter(|_|spot_bounce_enabled)
            .map(|(slot,matrix)|(matrix,self.scene_effects.lights[slot])),&basis,exposure,grade.spot_bounce.clamp(0.,1.),grade.spot_bounce_dense_sources,
            source_phase, repair, grade.spot_bounce_reach,
            &self.live_spot.programs.layout,&self.materials.layout,
            self.custom_scene_shader.as_deref().unwrap_or(include_str!("shaders/viewport.wgsl")),&self.instance_buffer,instances);
        if bvh_binding_changed{self.target.rebind_grade(device,&self.grade_layout,&self.grade_buffer);}
        let shadow_tracking=reprojection && mode==ViewMode::Lit && !self.unlit && limits.max_color_attachments>=4
            && limits.max_color_attachment_bytes_per_sample>=20
            && (sun_slot.is_some()||spot_projection.is_some()||contact_enabled);
        #[cfg(test)] let shadow_tracking=shadow_tracking&&self.taa_shadow_rejection;
        let geometry_moves=history_valid && !self.last_instances.iter().copied().eq(instances.iter().map(instance_key));
        if let Some(history)=&mut self.camera_history{
            history.prepare_shadow_track(device,&self.lake_camera_layout,&self.materials.layout,shadow_tracking,history_valid,geometry_moves);
        }
        let shadow_scene=self.camera_history.as_ref().and_then(|h|h.shadow_track.as_ref());
        let mut surface_draws=Vec::new();
        let mut early_depth = false;
        let msaa_target = self.multisampled_target.as_ref();
        let msaa_scene = self.multisampled_scene.as_ref().filter(|_| msaa);
        {
            let mut color_attachments=vec![Some(wgpu::RenderPassColorAttachment {
                    view: msaa_target.map_or(&self.target.hdr_view, |t| &t.color),
                    resolve_target: msaa_target.map(|_| &self.target.hdr_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if transparent_capture || data_pass {
                            wgpu::Color::TRANSPARENT
                        } else if self.sensor_aspect.is_some() {
                            wgpu::Color::BLACK
                        } else {
                            wgpu::Color {
                                r: 0.017,
                                g: 0.023,
                                b: 0.034,
                                a: 1.0,
                            }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })];
            if let Some(s)=shadow_scene{color_attachments.push(Some(wgpu::RenderPassColorAttachment{
                view:&s.current,resolve_target:None,ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::WHITE),store:wgpu::StoreOp::Store}
            }));}
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{
                label:Some("viewport scene"),color_attachments:&color_attachments,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: msaa_target.map_or(&self.target.depth_view, |t| &t.depth),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_viewport(gate[0], gate[1], gate[2], gate[3], 0., 1.);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            let mut transparent = Vec::new();

            for batch in &instance_plan.groups {
                pass.set_vertex_buffer(0, batch.mesh.vertices.slice(..));
                if let (Some(mesh), Some(material)) = (&batch.mesh.textured, batch.material) {
                    pass.set_pipeline(if self.unlit {
                        msaa_scene.map_or(&self.textured_unlit, |s| &s.pipelines[3])
                    } else {
                        shadow_scene.map_or_else(||msaa_scene.map_or(&self.textured_meshes, |s| &s.pipelines[2]),|s|&s.pipelines[1])
                    });
                    pass.set_vertex_buffer(2, mesh.uv.slice(..));
                    pass.set_bind_group(1, &mesh.materials[material], &[]);
                } else {
                    pass.set_pipeline(if self.unlit {
                        msaa_scene.map_or(&self.unlit_meshes, |s| &s.pipelines[1])
                    } else {
                        shadow_scene.map_or_else(||msaa_scene.map_or(&self.meshes, |s| &s.pipelines[0]),|s|&s.pipelines[0])
                    });
                }
                work.mesh_draw_instanced(batch.vertices.end - batch.vertices.start,
                    batch.instances.end - batch.instances.start);
                if surface_needed || reprojection {surface_draws.push(viewport_surface::Draw {mesh:batch.mesh,material:batch.material,
                    vertices:batch.vertices.clone(),instances:batch.instances.clone(),translucent:false,indirect:batch.indirect});}
                if let Some(slot) = batch.indirect {
                    work.indirect_draws += 1;
                    self.indirect_stream.as_ref().unwrap().draw(&mut pass, slot, batch.instances.start, &self.instance_buffer);
                } else {
                    pass.draw(batch.vertices.clone(), batch.instances.clone());
                }
            }

            for (index, item) in instances.iter().enumerate() {
                if item.mesh.count == 0 || instance_plan.handles(index) {
                    continue;
                }

                let local_to_clip = view_projection * item.transform;
                let planes = clip_planes(local_to_clip);
                let occlusion = self.occlusion.as_ref().and_then(|o| o.grid.as_ref());
                let distance_plane = self.draw_distance.map(|limit| {
                    let plane = basis.back.extend(limit - basis.back.dot(basis.eye));
                    item.transform.transpose() * plane
                });
                let visible = |bounds: DrawBounds| {
                    bounds.visible(&planes)
                        && distance_plane.is_none_or(|plane| bounds.in_front_of(plane))
                        && occlusion.is_none_or(|grid| !grid.hides(bounds, local_to_clip))
                };
                if item.mesh.draw_bounds.is_some_and(|b| !visible(b)) {
                    continue;
                }
                let instance_id = index as u32 + 1;
                pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
                if let Some(mesh) = &item.mesh.textured {
                    pass.set_pipeline(if self.unlit {
                        msaa_scene.map_or(&self.textured_unlit, |s| &s.pipelines[3])
                    } else {
                        shadow_scene.map_or_else(||msaa_scene.map_or(&self.textured_meshes, |s| &s.pipelines[2]),|s|&s.pipelines[1])
                    });
                    pass.set_vertex_buffer(2, mesh.uv.slice(..));
                    for (section, (prim, center)) in mesh.primitives.iter().zip(&mesh.blend_centers).enumerate() {
                        if let Some(center) = center {
                            let depth = (item.transform.transform_point3(*center) - basis.eye)
                                .dot(-basis.back);
                            transparent.push((depth, instance_id, item, mesh, prim));
                            continue;
                        }
                        // Camera frustum only: an offscreen section may still cast a visible shadow.
                        if item.mesh.opaque_section_bounds.get(section).copied().flatten()
                            .is_some_and(|bounds| !bounds.visible(&planes))
                        {
                            continue;
                        }
                        if let Some(material) = mesh.materials.get(prim.material) {
                            pass.set_bind_group(1, material, &[]);
                            pass.draw(
                                prim.first..prim.first + prim.count,
                                instance_id..instance_id + 1,
                            );
                            if surface_needed || reprojection {surface_draws.push(viewport_surface::Draw {mesh:item.mesh,material:Some(prim.material),
                                vertices:prim.first..prim.first+prim.count,instances:instance_id..instance_id+1,indirect:None,translucent:false});}
                            work.mesh_draw(prim.count);
                        }
                    }
                } else {
                    pass.set_pipeline(if self.unlit {
                        msaa_scene.map_or(&self.unlit_meshes, |s| &s.pipelines[1])
                    } else {
                        shadow_scene.map_or_else(||msaa_scene.map_or(&self.meshes, |s| &s.pipelines[0]),|s|&s.pipelines[0])
                    });

                    if item.mesh.draw_sections.is_empty() {
                        if surface_needed || reprojection {surface_draws.push(viewport_surface::Draw {mesh:item.mesh,material:None,
                            vertices:0..item.mesh.count,instances:instance_id..instance_id+1,indirect:None,translucent:false});}
                        pass.draw(0..item.mesh.count, instance_id..instance_id + 1);
                        work.mesh_draw(item.mesh.count);
                    } else {
                        for (range, bounds) in &item.mesh.draw_sections {
                            if visible(*bounds) {
                                if surface_needed || reprojection {surface_draws.push(viewport_surface::Draw {mesh:item.mesh,material:None,
                                    vertices:range.clone(),instances:instance_id..instance_id+1,indirect:None,translucent:false});}
                                pass.draw(range.clone(), instance_id..instance_id + 1);
                                work.mesh_draw(range.end - range.start);
                            }
                        }
                    }
                }
            }
            // Shade only background pixels after opaque geometry has written depth.
            if camera_view
                && !mode.diagnostic()
                && !transparent_capture && (draw_sky || draw_background_fog)
            {
                pass.set_pipeline(shadow_scene.map_or_else(||msaa_scene.map_or(&self.sky, |s| &s.pipelines[6]),|s|&s.pipelines[3]));
                pass.draw(0..3, 0..1);
            }
            if self.show_grid {
                pass.set_pipeline(msaa_scene.map_or(&self.grid, |s| &s.pipelines[7]));
                pass.draw(0..3, 0..1);
            }
            if !transparent.is_empty() {
                transparent.sort_by(|a, b| b.0.total_cmp(&a.0));
                // Only snapshot when a lit, potentially rough pane is visible.
                // Depth is read-only during transparency. Resolve once, before
                // this pass rather than after it, for multisampled scenes.
                let rough = |mesh: &TexturedMesh, index: usize| {
                    #[cfg(test)]
                    if self.glass.no_frost { return false; }
                    mesh.rough_glass[index]
                };
                if mode == ViewMode::Lit && !self.unlit && self.material_quality < 2
                    && !transparent_capture && self.custom_scene_shader.is_none()
                    && limits.max_sampled_textures_per_shader_stage >= 15
                    && limits.max_bind_groups >= 3
                    && transparent.iter().any(|(_,_,_,mesh,p)| rough(mesh, p.material))
                {
                    drop(pass);
                    if let Some((scene, target)) = msaa_scene.zip(msaa_target) {
                        scene.resolve_depth(&mut encoder, target, &self.target.depth_view);
                        early_depth = true;
                    }
                    let frost = self.glass.frost.get_or_init(|| viewport_glass::Frost::new(device));
                    let programs = frost.pipelines(device, &self.lake_camera_layout, &self.materials.layout,
                        msaa, shadow_scene.is_some());
                    let bg = self.target.glass_background.get_or_init(||
                        viewport_glass::Background::new(device, &frost.layout, &self.target));
                    bg.snapshot(&mut encoder, queue, &self.target._hdr, gate);
                    for attachment in color_attachments.iter_mut().flatten() {
                        attachment.ops.load = wgpu::LoadOp::Load;
                    }
                    pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("filtered background and sorted transparency"),
                        color_attachments: &color_attachments,
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: msaa_target.map_or(&self.target.depth_view, |t| &t.depth),
                            depth_ops: None, stencil_ops: None,
                        }),
                        timestamp_writes: None, occlusion_query_set: None,
                    });
                    pass.set_viewport(gate[0], gate[1], gate[2], gate[3], 0., 1.);
                    pass.set_bind_group(0, &self.camera_group, &[]);
                    pass.set_bind_group(2, &bg.group, &[]);
                    pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                    for &(_, id, item, mesh, prim) in &transparent {
                        if !rough(mesh, prim.material) { continue; }
                        pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
                        pass.set_vertex_buffer(2, mesh.uv.slice(..));
                        pass.set_bind_group(1, &mesh.materials[prim.material], &[]);
                        let first = usize::from(item.transform.determinant() < 0.);
                        for side in [first, 1 - first] {
                            pass.set_pipeline(&programs[side]);
                            pass.draw(prim.first..prim.first + prim.count, id..id + 1);
                            work.mesh_draw(prim.count);
                        }
                    }
                }
                let blend_pipeline = if self.unlit {
                    msaa_scene.map_or(&self.blended_unlit, |s| &s.pipelines[5])
                } else {
                    shadow_scene.map_or_else(||msaa_scene.map_or(&self.blended_meshes, |s| &s.pipelines[4]),|s|&s.pipelines[2])
                };
                pass.set_pipeline(blend_pipeline);
                for (_, id, item, mesh, prim) in transparent {
                    if let Some(material) = mesh.materials.get(prim.material) {
                        pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
                        pass.set_vertex_buffer(2, mesh.uv.slice(..));
                        pass.set_bind_group(1, material, &[]);
                        if surface_needed || reprojection {surface_draws.push(viewport_surface::Draw {mesh:item.mesh,material:Some(prim.material),
                            vertices:prim.first..prim.first+prim.count,instances:id..id+1,indirect:None,translucent:true});}
                        if mode == ViewMode::Lit && !self.unlit && mesh.bindings[prim.material].params.clearcoat[2] > 0. {
                            let layers = self.glass.layers(
                                device, &self.lake_camera_layout, &self.materials.layout,
                                self.custom_scene_shader.as_deref().unwrap_or(include_str!("shaders/viewport.wgsl")),
                                msaa, shadow_scene.is_some(),
                            );
                            // Negative scale reverses raster winding, not physical depth.
                            let mirrored = item.transform.determinant() < 0.;
                            // Last layer is the physical entry wall even for
                            // mirrored actors. Keep both surface highlights,
                            // but only tint the transmitted path on entry.
                            let tint_once = mesh.bindings[prim.material].params.continuous_volume()
                                && self.custom_scene_shader.is_none();
                            for i in 0..layers.len() {
                                let layer = &layers[if mirrored { layers.len() - 1 - i } else { i }];
                                let filter = (!tint_once || i + 1 == layers.len()).then_some(&layer.filter);
                                for pipeline in filter.into_iter().chain([&layer.surface]) {
                                    pass.set_pipeline(pipeline);
                                    pass.draw(prim.first..prim.first + prim.count, id..id + 1);
                                    work.mesh_draw(prim.count);
                                }
                            }
                            pass.set_pipeline(blend_pipeline);
                        } else {
                            pass.draw(prim.first..prim.first + prim.count, id..id + 1);
                            work.mesh_draw(prim.count);
                        }
                    }
                }
            }
        }
        if surface_needed {
            self.surface_passes[surface_index-1].as_ref().unwrap().encode(&mut encoder,&self.target.surface,gate,
                &self.camera_group,&self.instance_buffer,&surface_draws,self.indirect_stream.as_ref());
        }
        if let Some((scene, target)) = msaa_scene.zip(msaa_target).filter(|_| !early_depth) {
            scene.resolve_depth(&mut encoder, target, &self.target.depth_view);
        }
        if lake_count > 0 && !mode.diagnostic() {
            let camera_layout = &self.lake_camera_layout;
            let lake_pass = self
                .lake_pass
                .get_or_insert_with(|| LakePass::new(device, camera_layout));
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("lake scene depth"),
                layout: &lake_pass.depth_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(&self.target.depth_view),
                }],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lake composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target.hdr_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_viewport(gate[0], gate[1], gate[2], gate[3], 0., 1.);
            pass.set_pipeline(&lake_pass.pipeline);
            pass.set_bind_group(0, &self.camera_group, &[]);
            pass.set_bind_group(1, &group, &[]);
            pass.draw(0..6, 0..lake_count as u32);
        }
        // A cheap motion-vector pass runs once over the current depth/HDR.
        // Feed the blurred linear image to the normal bloom and display paths.
        self.last_used_velocity_blur = false;
        if let Some(motion) = motion {
            let blur = self.velocity_blur.get_or_insert_with(|| viewport_velocity_blur::VelocityBlur::new(device));
            if let Some(blurred) = blur.encode(
                device, queue, &mut encoder, size, gate, view_projection, basis.near, basis.far,
                ortho, &self.target.depth_view, &self.target.hdr_view, instances, motion,
            ) {
                encoder.copy_texture_to_texture(
                    blurred.as_image_copy(), self.target._hdr.as_image_copy(),
                    wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                );
                self.last_used_velocity_blur = true;
            }
        }
        // Keep the existing raw HDR image available during display; the
        // TAA history already owns the resolved beauty so no new target or
        // extra geometry pass is necessary. Only dynamic geometry needs the
        // reactive source tap. Keep a short tail while history settles.
        let mut reactive_ssr=false;
        if let Some(h)=&mut self.camera_history {
            h.reflection_frames=if !history_valid {0} else if geometry_moves {8} else {h.reflection_frames.saturating_sub(1)};
            reactive_ssr=surface_enabled && h.reflection_frames>0;
        }
        #[cfg(test)] {reactive_ssr=reactive_ssr&&self.taa_reflection_rejection;}
        if reprojection {
            self.camera_history.as_mut().unwrap().encode(device,queue,&mut encoder,&self.target,
                viewport_camera_taa::Camera{vp:view_projection,eye:basis.eye,forward:-basis.back,
                    vertical_half:basis.vertical_half,ortho},gate,history_valid,
                    &self.camera_group,&self.materials.layout,&self.lake_camera_layout,&self.instance_buffer,instances,&self.last_instances,
                    &instance_plan.original_rows,&surface_draws,reactive_ssr);
        }
        let resolved=self.camera_history.as_ref().filter(|_|reactive_ssr).map(|h|h.resolved_view());
        let reactive_group=resolved.map(|beauty|self.target.display_group(device,&self.grade_layout,&self.grade_buffer,beauty,self.target.half_view(),self.target.relay_view()));
        let focus = self.focus_blur.filter(|_| !ortho && !mode.diagnostic());
        let gi_strength=grade.gi.clamp(0.,1.);
        #[cfg(test)] let gi_strength=if self.legacy_ssgi {-gi_strength}else{gi_strength};
        let reactive = f32::from(reactive_ssr);
        #[cfg(test)]
        let reactive = if self.ssr_audit != 0 { -f32::from(self.ssr_audit) } else { reactive };
        // Never sample a custom texture using the baked ACES lookup coordinates.
        let bypass_lut = grade.bypass_custom_lut || mode.diagnostic();
        let lut_group = if bypass_lut { &self.stock_aces } else { &self.aces_lut_group };
        let display_values: DisplayValues = [
            [
                if grade.aces_sdr { 2. } else { f32::from(grade.filmic) },
                grade.contrast,
                grade.saturation,
                temporal.map_or(0., |(_, count)| 1. / count as f32),
            ],
            [
                basis.near,
                basis.far,
                focus.map_or(1., |f| f.focal_distance),
                focus.map_or(0., |f| f.normalized_radius),
            ],
            gate,
            [
                grade.vignette,
                grade.film_grain,
                self.finish_frame as f32,
                if grade.fxaa { 2. } else { f32::from(grade.edge_aa) },
            ],
            [grade.bloom, grade.bloom_threshold, f32::from(grade.bloom_taps), grade.gamma],
            [grade.lens_flare, grade.lens_flare_threshold, grade.chromatic_aberration, grade.sharpen],
            [grade.temperature, grade.tint, grade.lens_distortion, grade.auto_exposure.clamp(0.0, 1.0)],
            [grade.lift[0], grade.lift[1], grade.lift[2], grade.wheel_gamma],
            [grade.gain[0], grade.gain[1], grade.gain[2], if grade.neutral_lut { 1.0 } else { 0.0 }],
            // SSR strength, roughness limit, MSAA source-edge guard, reactive radiance.
            [grade.ssr, grade.ssr_max_roughness, f32::from(msaa), reactive],
            [grade.film_toe, grade.film_shoulder, grade.film_black_clip, grade.film_white_clip],
            [grade.shadows[0], grade.shadows[1], grade.shadows[2], if bypass_lut { 0. } else { self.custom_lut.unwrap_or(0) as f32 }],
            [grade.midtones[0], grade.midtones[1], grade.midtones[2], f32::from(ortho)],
            [grade.highlights[0], grade.highlights[1], grade.highlights[2], if inspect_spot { -1. } else { f32::from(linear_capture) }],
            [gi_strength, grade.gi_radius, grade.exposure_min_ev, grade.exposure_max_ev],
            [grade.chromatic_aberration_start, grade.lens_dirt, grade.pixelation, grade.outline],
            // Inverse projection scales at unit depth (perspective) or
            // absolute image-plane half extents (orthographic), NDC jitter.
            [basis.vertical_half * aspect, basis.vertical_half,
             2. * jitter.map_or(0., |j| j[0]) / gate[2],
             2. * jitter.map_or(0., |j| j[1]) / gate[3]],
        ];
        queue.write_buffer(&self.grade_buffer, 0, bytemuck::cast_slice(&display_values));
        for (enabled, slot, entry, relay_pass) in [
            (relay.is_some(), &mut self.spot_relay_pipeline, "spot_relay_fs", true),
            (half_spot, &mut self.spot_half_pipeline, "spot_half_fs", false),
        ] {
            if !enabled { continue; }
            let pipeline=slot.get_or_insert_with(|| {
                let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("spot half irradiance"),source:wgpu::ShaderSource::Wgsl(DISPLAY_SHADER.into())});
                let layout=device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor{label:Some("spot half irradiance"),
                    bind_group_layouts:&[&self.grade_layout],push_constant_ranges:&[]});
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor{label:Some("spot half irradiance"),layout:Some(&layout),
                    vertex:wgpu::VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),buffers:&[]},
                    primitive:Default::default(),depth_stencil:None,multisample:Default::default(),
                    fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some(entry),compilation_options:Default::default(),
                        targets:&[Some(wgpu::ColorTargetState{format:HDR_FORMAT,blend:None,write_mask:wgpu::ColorWrites::ALL})]}),
                    multiview:None,cache:None})
            });
            // The output must not also be bound as an input on this pass.
            let source=self.target.display_group(device,&self.grade_layout,&self.grade_buffer,
                &self.target.hdr_view,&self.target.spot_dummy,
                if relay_pass { &self.target.spot_dummy } else { self.target.relay_view() });
            let view = if relay_pass { self.target.relay_view() } else { self.target.half_view() };
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor{label:Some(entry),
                color_attachments:&[Some(wgpu::RenderPassColorAttachment{view,resolve_target:None,
                    ops:wgpu::Operations{load:wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),store:wgpu::StoreOp::Store}})],
                depth_stencil_attachment:None,occlusion_query_set:None,timestamp_writes:None});
            pass.set_pipeline(pipeline);pass.set_bind_group(0,&source,&[]);pass.draw(0..3,0..1);
        }
        let bloom_group = self.bloom_filter.encode(
            device, &mut encoder, size, resolved.unwrap_or(&self.target.hdr_view), &self.grade_buffer,
            gate[3], viewport_bloom::widest_band(work.bloom_taps, grade.lens_dirt > 0.),
        );
        if let Some((i, _)) = temporal {
            let target = self.temporal_target.as_ref().expect("temporal target");
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("accumulate shutter sample"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if i == 0 {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.accumulation_pipeline);
            pass.set_bind_group(2, bloom_group, &[]);
            pass.set_bind_group(0, reactive_group.as_ref().unwrap_or(&self.target.grade_group), &[]);
            pass.set_bind_group(1, lut_group, &[]);
            pass.draw(0..3, 0..1);
        }
        if !linear_capture && (taa || temporal.is_none_or(|(i, count)| i + 1 == count)) {
            let meter = !inspect_spot && grade.auto_exposure > 0.0001
                && grade.exposure_min_ev < grade.exposure_max_ev
                && viewport_meter::Meter::supported(&limits);
            #[cfg(test)]
            let meter = meter && !self.legacy_meter;
            if meter {
                let picture = if temporal.is_some() {
                    &self.temporal_target.as_ref().expect("shutter exposure").view
                } else {
                    resolved.unwrap_or(&self.target.hdr_view)
                };
                self.meter.get_or_insert_with(|| viewport_meter::Meter::new(device))
                    .encode(device, &mut encoder, picture, &self.grade_buffer);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("HDR to display"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if temporal.is_some() {
                pass.set_pipeline(&self.resolve_motion_pipeline);
                pass.set_bind_group(
                    0,
                    &self
                        .temporal_target
                        .as_ref()
                        .expect("temporal target")
                        .group,
                    &[],
                );
            } else {
                pass.set_pipeline(&self.grade_pipeline);
                pass.set_bind_group(2, bloom_group, &[]);
                pass.set_bind_group(0, reactive_group.as_ref().unwrap_or(&self.target.grade_group), &[]);
            }
            pass.set_bind_group(1, lut_group, &[]);
            pass.draw(0..3, 0..1);
        }
        if !movie_jitter && (taa || temporal.is_none_or(|(i, count)| i + 1 == count))
            && instances.iter().any(|item| item.selected) {
            let outline = self.selection_outline.get_or_insert_with(|| viewport_selection::Selection::new(
                device, &self.lake_camera_layout, &self.materials.layout,
            ));
            outline.draw(device, &mut encoder, &self.target, gate, &self.camera_group, &self.instance_buffer, instances);
        }
        if reactive_ssr {self.camera_history.as_ref().unwrap().copy_resolved(&mut encoder,&self.target);}
        let mut encoder = Some(encoder);
        if reduce_depth {
            self.occlusion
                .as_mut()
                .unwrap()
                .submit(device, queue, &self.target, &mut encoder);
        }
        if let Some(encoder) = encoder {
            queue.submit([encoder.finish()]);
        }
        self.work = work;
        self.last_grade = Some(grade);
        self.last_spot_inspection = inspect_spot;
        self.last_lut_revision = self.lut_revision;
        self.last_finish_frame = self.finish_frame;
        self.last_focus_blur = self.focus_blur;
        self.last_view = (temporal_enabled || temporal.is_none()).then_some(view);
        self.last_draw_distance = self.draw_distance;
        self.taa_samples += usize::from(temporal_enabled);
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
        output: impl std::io::Write,
    ) -> anyhow::Result<()> {
        self.read_capture(expected_size, &self.target._color, 4, staging, output)
    }

    /// Read the pre-display render target as packed little-endian RGBA16F.
    pub(crate) fn read_linear_rgba(
        &self,
        size: [u32; 2],
        staging: &mut Option<wgpu::Buffer>,
        output: impl std::io::Write,
    ) -> anyhow::Result<()> {
        let source = if self.last_linear_accumulated {
            &self.temporal_target.as_ref().expect("linear shutter target").texture
        } else {
            &self.target._hdr
        };
        self.read_capture(size, source, 8, staging, output)
    }

    fn read_capture(
        &self,
        expected_size: [u32; 2],
        source: &wgpu::Texture,
        pixel_bytes: u32,
        staging: &mut Option<wgpu::Buffer>,
        mut output: impl std::io::Write,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.target.size == expected_size,
            "Export resolution exceeds this GPU's texture limit"
        );
        let [width, height] = self.target.size;
        let row = width * pixel_bytes;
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
                texture: source,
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
    let mut shadow_key = crate::light_bake::Fingerprint::new();
    shadow_key.integer(vertices.len() as u64);
    for vertex in vertices {
        for coordinate in vertex.position {
            shadow_key.float(coordinate);
        }
    }
    GpuMesh {
        shadow_geometry_key: shadow_key.finish(),
        draw_bounds: DrawBounds::new(vertices),
        draw_sections: Vec::new(),
        opaque_section_bounds: Vec::new(),
        surface: 0.0,
        terrain_half_extent: [0.; 2],
        textured: None,
        skin: None,
        bounce_triangles:std::sync::Arc::from([]),
        id: next_mesh_id(),
        deformation_key: None,
        vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC,
        }),
        count: vertices.len() as u32,
    }
}

/// Recompute culling bounds and alpha-blend centers after a variant rewrite.
fn refresh_variant_bounds(variant: &mut GpuMesh, vertices: &[Vertex]) {
    variant.draw_bounds = DrawBounds::new(vertices);
    if let Some(textured) = &mut variant.textured {
        for (center, prim) in textured.blend_centers.iter_mut().zip(&textured.primitives) {
            if center.is_some() {
                let bounds = vertices
                    .get(prim.first as usize..(prim.first + prim.count) as usize)
                    .and_then(DrawBounds::new);
                if let Some(bounds) = bounds {
                    *center = Some((bounds.min + bounds.max) * 0.5);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "shadow_motion_tests.rs"]
mod shadow_motion_tests;

#[cfg(test)]
#[path = "classroom_motion_tests.rs"]
mod classroom_motion_tests;

#[cfg(test)]
#[path = "viewport_environment_tests.rs"]
mod environment_tests;

#[cfg(test)]
#[path = "viewport_capture_seed_tests.rs"]
mod capture_seed_tests;

#[cfg(test)]
#[path = "viewport_skin_tests.rs"]
mod skin_tests;

#[cfg(test)]
#[path = "viewport_gi_tests.rs"]
mod gi_tests;

#[cfg(test)]
#[path = "viewport_grade_tests.rs"]
mod grade_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "native GPU: city-scale forward depth, both draw orders and camera paths"]
    fn city_depth_preserves_millimetre_layers_away_from_origin() -> anyhow::Result<()> {
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let panel = |color| Mesh {
            vertices: [[-6., -6., 0.], [6., -6., 0.], [6., 6., 0.],
                       [-6., -6., 0.], [6., 6., 0.], [-6., 6., 0.]]
                .map(|position| Vertex { position, normal: [0., 0., 1.], color }).to_vec(),
            ..Default::default()
        };
        for movie in [false, true] {
            let mut view = if movie { Viewport::new_capture(&state) } else { Viewport::new(&state) };
            view.show_grid = false;
            view.unlit = true;
            view.temporal_aa = false;
            view.near_clip = Some(0.045);
            view.far_clip = Some(1250.);
            let front = view.upload(&panel([0., 0.9, 0.]));
            let back = view.upload(&panel([0.9, 0., 0.]));
            for z in [0., 1000., -1800.] {
                let camera = OrbitCamera { target: Vec3::Z * z, distance: 10.,
                    yaw: 0.15, pitch: 0.07, roll: 0. };
                let mut layers = [(&front, z + 0.003), (&back, z)].map(|(mesh, offset)| Instance {
                    mesh, transform: Mat4::from_translation(Vec3::Z * offset), selected: false,
                });
                for _ in 0..2 {
                    view.render([64, 64], &camera, &layers);
                    let mut rgba = Vec::new();
                    view.read_rgba([64, 64], &mut None, &mut rgba)?;
                    for row in rgba.chunks_exact(64 * 4).skip(16).take(32) {
                        assert!(row[64..192].chunks_exact(4).all(|p| p[1] > p[0]),
                            "rear panel visible at z={z}, movie={movie}");
                    }
                    layers.reverse();
                }
            }
        }
        Ok(())
    }

    #[test]
    fn sampler_cache_key_preserves_every_supported_filter_and_wrap() {
        let image = std::sync::Arc::new(ImportedImage {
            name: "cache fixture".into(), width: 1, height: 1, rgba: vec![255; 4],
        });
        let wraps = [
            (Wrap::Clamp, wgpu::AddressMode::ClampToEdge),
            (Wrap::Repeat, wgpu::AddressMode::Repeat),
            (Wrap::Mirror, wgpu::AddressMode::MirrorRepeat),
        ];
        let filters = [(false, wgpu::FilterMode::Nearest), (true, wgpu::FilterMode::Linear)];
        let mut keys = std::collections::HashSet::new();
        for (wrap_u, address_u) in wraps {
            for (wrap_v, address_v) in wraps {
                for (min_linear, min) in filters {
                    for (mag_linear, mag) in filters {
                        for (linear, mip) in filters {
                            let mut map = TextureMap {
                                image: image.clone(), tex_coord: 0, uv_transform: glam::Affine2::IDENTITY,
                                wrap_u, wrap_v, min_linear, mag_linear, mip_linear: Some(linear),
                            };
                            let key = TextureSamplerKey::for_map(&map, 1);
                            let enhanced = TextureSamplerKey::for_map(&map, 4);
                            if min_linear && mag_linear && linear {
                                assert_ne!(enhanced, key);
                                assert_eq!(enhanced.descriptor().anisotropy_clamp, 4);
                            } else {
                                assert_eq!(enhanced, key, "authored filters must not change");
                            }
                            let desc = key.descriptor();
                            assert!(keys.insert(key));
                            assert_eq!((desc.address_mode_u, desc.address_mode_v), (address_u, address_v));
                            assert_eq!((desc.min_filter, desc.mag_filter, desc.mipmap_filter), (min, mag, mip));
                            if !linear {
                                map.mip_linear = None;
                                assert_eq!(key, TextureSamplerKey::for_map(&map, 4));
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(keys.len(), 72);
    }

    #[test]
    #[ignore = "native wgpu adapter; checks shared particle GPU sampler bindings"]
    fn moving_particle_emitters_reuse_one_gpu_material_palette() -> anyhow::Result<()> {
        use crate::particles::{Emitter, RenderInput};
        let gpu = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let mut view = Viewport::new_capture(&gpu);
        view.emitters = (0..4).map(|i| RenderInput::stationary(Emitter {
            seed: i + 1,
            color: [0.2 * i as f32, 0.4, 1.],
            ..Default::default()
        }, Mat4::from_translation(Vec3::new((i as f32 - 1.5) * 0.2, 0., 0.)))).collect();
        let camera = OrbitCamera { target: Vec3::Y, yaw: 0., pitch: 0., distance: 5., roll: 0., };
        let eye = camera.basis(view.view_config()).eye;
        view.particle_time = 0.6;
        view.prepare_particles(eye);
        let palette = view.particle_palette.as_ref().unwrap().groups.clone();
        let uploaded = view.texture_memory().uploaded_bytes;
        assert_eq!(view.particle_meshes.len(), 4);
        assert_eq!(palette.len(), 12);
        for time in [0.63, 0.666, 1.25, 1.09] {
            view.particle_time = time;
            view.prepare_particles(eye);
            assert_eq!(view.particle_meshes.len(), 4);
            for mesh in &view.particle_meshes {
                assert!(std::sync::Arc::ptr_eq(&palette, &mesh.textured.as_ref().unwrap().materials));
            }
            assert_eq!(view.texture_memory().uploaded_bytes, uploaded);
        }

        let same = view.particle_meshes.clone();
        let original: Vec<_> = view.emitters.iter().map(|e| view.upload(&e.mesh(view.particle_time, eye))).collect();
        view.emitters.clear(); // Render exactly one copy of each batch.
        let mut capture = |meshes: &[GpuMesh]| -> anyhow::Result<Vec<u8>> {
            let instances: Vec<_> = meshes.iter().map(|mesh| Instance {
                mesh, transform: Mat4::IDENTITY, selected: false,
            }).collect();
            view.render([96,54], &camera, &instances);
            let mut rgba = Vec::new();
            view.read_rgba([96,54], &mut None, &mut rgba)?;
            Ok(rgba)
        };
        let cached = capture(&same)?;
        assert!(cached.chunks_exact(4).any(|p| u16::from(p[2]) > u16::from(p[0]) + u16::from(p[0].min(40))), "Expected tinted particles");
        assert!(cached == capture(&original)?, "Shared palette changed blended particle pixels");
        Ok(())
    }

    #[test]
    fn sun_texel_phase_is_stable_as_editor_camera_zooms_and_pans() {
        let toward_sun = Vec3::new(0.50, 0.76, 0.42).normalize();
        let edge = 2048;
        let config = ViewConfig::default();
        let camera = |frac: f32| OrbitCamera {
            target: Vec3::new(3. + frac * 0.12, 0.5, -3.2),
            distance: 16.20 + frac * 1.80, // requested radii 20.25 through 22.5
            yaw: 0.8 + frac * 0.05,
            pitch: 0.45,
            roll: 0.,
        };
        let texel = |m: Mat4, p: Vec3| m.transform_point3(p).truncate() * (edge as f32 * 0.5);
        let p = Vec3::new(-4.3, 0.6, -1.8);
        let initial = camera(0.);
        let first = live_sun_projection(&initial.basis(config), initial.distance, toward_sun, edge);
        for step in 1..=24 {
            let cam = camera(step as f32 / 24.);
            let m = live_sun_projection(&cam.basis(config), cam.distance, toward_sun, edge);
            assert_eq!(live_sun_radius(cam.distance), 23.);
            for world in [p, p + Vec3::X, p + 2. * Vec3::Z] {
                let delta = texel(m, world) - texel(first, world);
                assert!((delta - delta.round()).length() < 0.001,
                    "stationary surfaces must see whole-texel shifts, got {delta:?} at {step}");
            }
        }
        for tenth in 1..=1000 {
            let distance = tenth as f32 / 10.;
            let requested = (distance * 1.25).clamp(16., 96.);
            let actual = live_sun_radius(distance);
            assert!(actual >= requested && actual / requested <= 1.18);
        }
    }


    #[test]
    #[ignore = "requires a native GPU; decodes the directional cast shadow across a pivot change"]
    fn fixed_view_does_not_crawl_when_the_shadow_fit_distance_changes() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let gpu = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Shadow stability adapter: {:?}", gpu.adapter.get_info());
        let mut v = Viewport::new_capture(&gpu);
        let panel = |r: f32, shade: f32| Mesh {
            vertices: [[-r,-r,0.],[r,-r,0.],[r,r,0.],[-r,-r,0.],[r,r,0.],[-r,r,0.]]
                .into_iter().map(|position| Vertex { position, normal: [0.,0.,1.], color: [shade;3] })
                .collect(),
            ..Mesh::default()
        };
        let receiver = v.upload(&panel(3., 0.65));
        let caster = v.upload(&panel(0.45, 0.11));
        let light = Vec3::new(0.64, 0.35, 0.68).normalize();
        let key = SceneActor::DirectionalLight(LightSettings {
            color: [1.;3], intensity: 1.1, range: 25., cone_deg: 45., width: 1., height: 1.,
            atmosphere_sun: false, live_shadows: Some(true), shadow_source_size: None,
            contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let light_pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, light));
        let instances = [
            Instance { mesh: &receiver, transform: Mat4::IDENTITY, selected: false },
            Instance { mesh: &caster, transform: Mat4::from_translation(light * 1.9)
                * Mat4::from_rotation_z(0.32), selected: false },
        ];
        let size = [320, 200];
        v.show_grid = false;
        v.near_clip = Some(0.1);
        v.far_clip = Some(100.);
        v.set_scene_effects([(&key, light_pose)]);
        v.scene_effects.display[3] = (5u32 << 3) as f32;
        let mut read = |distance: f32| -> anyhow::Result<Vec<u8>> {
            // Hold the optical camera fixed. Moving only its invisible editor
            // pivot isolates shadow projection shimmer from actual parallax.
            let camera = OrbitCamera {
                target: Vec3::Z * (4. - distance), distance, yaw: 0., pitch: 0.,
                roll: 0.,
            };
            v.render(size, &camera, &instances);
            let mut rgba = Vec::new();
            v.read_rgba(size, &mut None, &mut rgba)?;
            Ok(rgba)
        };
        let before = read(16.25)?;
        let color = |rgba: &[u8], x: usize, y: usize| rgba[(y * size[0] as usize + x) * 4 + 1];
        assert!(color(&before, 52, 100) > color(&before, 160, 100) + 45,
            "test must contain a real visible cast shadow");
        for distance in [16.75, 17.25, 18.] {
            let next = read(distance)?;
            let max_code_change = before.iter().zip(&next).map(|(&a, &b)| a.abs_diff(b)).max().unwrap();
            eprintln!("same view, shadow fit distance {distance}: max change {max_code_change} codes");
            assert!(max_code_change <= 1, "the same camera saw a shadow-map phase change");
        }
        Ok(())
    }


    #[test]
    fn weather_samples_alter_only_visible_environment_layers() -> anyhow::Result<()> {
        use crate::project::{Project, SceneActorKind};
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Weather Effects")?;
        project.add_outdoor_lighting()?;
        project.place_scene_actor(SceneActorKind::PointLight, Vec3::Z)?;
        let original = SceneEffects::from_actors(project.actors.iter().filter_map(|a|
            a.scene.as_ref().map(|s| (s, Mat4::IDENTITY))));
        let mut expected = original;
        let mut weather = crate::weather::Settings {
            mode: crate::weather::Mode::Timeline,
            ..Default::default()
        };
        expected.apply_weather(weather.sample(30., None).unwrap());
        assert_eq!(expected.fog[3], weather.target.fog_density);
        assert_eq!(expected.clouds[0], weather.target.cloud_cover);
        assert_eq!(expected.aerial, original.aerial);
        assert_eq!(expected.fog[..3], original.fog[..3]);
        assert!(expected.sun_radiance[3] < original.sun_radiance[3]);
        let point = original.lights.iter().position(|l| l.position_kind[3] == 2.).unwrap();
        assert_eq!(expected.lights[point].color_power, original.lights[point].color_power);
        weather.mode = crate::weather::Mode::Live;
        let mut fallback = original;
        fallback.apply_weather(weather.sample(30., None).unwrap());
        assert!(expected == fallback, "live export must use the same timeline sample");
        let mut absent = SceneEffects::from_actors([]);
        absent.apply_weather(weather.sample(30., None).unwrap());
        assert_eq!(absent.fog[3], 0.);
        assert_eq!(absent.cloud_motion[3], 0.);
        Ok(())
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; compares ground and wall pixels"]
    fn wet_film_preserves_off_plane_and_vertical_materials() -> anyhow::Result<()> {
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Wet pavement adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new_capture(&state);
        view.show_grid = false;
        view.outdoor = false;
        let camera = OrbitCamera {target:Vec3::ZERO,distance:8.,yaw:0.,pitch:0.35, roll: 0.,};
        let mut material=crate::import::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb"),
        )?.materials[0].clone();
        material.base_color=[0.46,0.46,0.46,1.];
        material.base_color_texture=None; material.metal_rough_texture=None;
        material.normal_texture=None; material.occlusion_texture=None;
        material.emissive_texture=None; material.emissive=[0.;3]; material.metallic=0.; material.roughness=0.72;
        material.alpha_cutoff=None; material.alpha_blend=false; material.unlit=false;
        let quad=|positions:[[f32;3];4],normal| view.upload(&Mesh {
            vertices:[0,1,2,0,2,3].into_iter().map(|i|Vertex{position:positions[i],normal,color:[1.;3]}).collect(),
            uvs:vec![TexCoords::default();6], primitives:vec![Primitive{first:0,count:6,material:0}],
            materials:vec![material.clone()], ..Mesh::default()
        });
        let ground=quad([[-9.,0.,9.],[9.,0.,9.],[9.,0.,-9.],[-9.,0.,-9.]],[0.,1.,0.]);
        let wall=quad([[-9.,-5.,0.],[9.,-5.,0.],[9.,9.,0.],[-9.,9.,0.]],[0.,0.,1.]);
        let mut weather=crate::weather::Settings {mode:crate::weather::Mode::Manual,..Default::default()};
        let draw=|v:&mut Viewport, mesh, settings:crate::weather::Settings| {
            v.scene_effects=SceneEffects::zeroed();
            v.scene_effects.apply_weather(settings.sample(0.,None).unwrap());
            v.render([64,64],&camera,&[Instance{mesh,transform:Mat4::IDENTITY,selected:false}]);
            read64(&state,v)
        };
        let floor_dry=draw(&mut view,&ground,weather);
        let wall_dry=draw(&mut view,&wall,weather);
        weather.start.wetness=0.9;
        let floor_wet=draw(&mut view,&ground,weather);
        let changed=floor_dry.chunks_exact(4).zip(floor_wet.chunks_exact(4))
            .filter(|(a,b)| a[0].abs_diff(b[0])>4).count();
        eprintln!("Wetness changed {changed} floor pixels");
        assert!(changed>200,"Wet film must visibly change pavement");
        assert_eq!(wall_dry,draw(&mut view,&wall,weather),"vertical walls must stay unchanged");
        weather.ground_height_m=3.;
        assert_eq!(floor_dry,draw(&mut view,&ground,weather),"off-plane surfaces must stay dry");
        Ok(())
    }


    #[test]
    #[ignore = "requires a native wgpu adapter; reads storm render pixels"]
    fn rain_is_depth_tested_and_lightning_changes_hdr() -> anyhow::Result<()> {
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Storm adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new_capture(&state);
        view.outdoor = false;
        view.show_grid = false;
        view.temporal_aa = false;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 8., yaw: 0., pitch: 0., roll: 0., };
        let eye = camera.basis(view.view_config()).eye;
        let wall = view.upload(&Mesh {
            vertices: [[-20., -20., 0.], [20., -20., 0.], [0., 20., 0.]]
                .into_iter().map(|position| Vertex { position, normal: [0., 0., 1.], color: [0.25; 3] }).collect(),
            ..Mesh::default()
        });
        let settings = crate::weather::Settings {
            mode: crate::weather::Mode::Manual,
            ..Default::default()
        };
        let dry = settings.sample(0.25, None).unwrap();
        let wet = crate::weather::Sample {
            conditions: crate::weather::Conditions {
                rain_intensity: 1., rain_drop_size: 1.4, ..dry.conditions
            },
            precipitation_time: 0.25,
            ..dry
        };
        let draw = |view: &mut Viewport, sample: crate::weather::Sample, close: bool| {
            view.scene_effects = SceneEffects::zeroed();
            view.scene_effects.apply_weather(sample);
            view.rain_sample = (sample.conditions.rain_intensity > 0.).then_some(sample);
            let z = if close { eye.z - 0.35 } else { -16. };
            view.render([64, 64], &camera, &[Instance {
                mesh: &wall, transform: Mat4::from_translation(Vec3::Z * z), selected: false,
            }]);
            read64(&state, view)
        };
        let dry_far = draw(&mut view, dry, false);
        let wet_far = draw(&mut view, wet, false);
        let altered = dry_far.chunks_exact(4).zip(wet_far.chunks_exact(4))
            .filter(|(a,b)| a[0].abs_diff(b[0]) > 4).count();
        assert!(altered >= 8, "rain must reach the image; changed {altered} pixels");
        let _ = draw(&mut view, crate::weather::Sample { precipitation_time: 3.5, ..wet }, false);
        assert_eq!(draw(&mut view, wet, false), wet_far, "seeking restores identical precipitation");
        assert_eq!(draw(&mut view, dry, true), draw(&mut view, wet, true), "opaque wall must occlude rain");
        let flash = draw(&mut view, crate::weather::Sample { flash: 1., ..dry }, true);
        let unflashed = draw(&mut view, dry, true);
        assert!(flash[(32 * 64 + 32) * 4] > unflashed[(32 * 64 + 32) * 4] + 12,
            "lightning must illuminate opaque geometry");
        Ok(())
    }

    #[test]
    #[ignore = "requires native wgpu and compares seasonal materials in preview and shutter"]
    fn seasonal_ground_and_foliage_render_without_changing_weather_or_opaque_props() -> anyhow::Result<()> {
        use crate::{project::Project, season::Season};
        let gpu = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Season adapter: {:?}", gpu.adapter.get_info());
        let mut v = Viewport::new_capture(&gpu);
        v.show_grid = false;
        v.temporal_aa = false;
        let tmp = tempfile::tempdir()?;
        let mut project = Project::open(tmp.path())?;
        project.sequence.weather.mode = crate::weather::Mode::Manual;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 8., yaw: 0., pitch: 0.48, roll: 0., };
        let plane = Mesh {
            vertices: [
                [-6.,0.,6.], [6.,0.,6.], [6.,0.,-6.],
                [-6.,0.,6.], [6.,0.,-6.], [-6.,0.,-6.],
            ].into_iter().map(|position| Vertex {
                position, normal: [0.,1.,0.], color: [0.49,0.54,0.41],
            }).collect(),
            ..Mesh::default()
        };
        let land = v.upload_landscape(&plane, false);
        let prop = v.upload(&plane);
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut material = crate::import::load(&source)?.materials[0].clone();
        material.unlit = false;
        material.base_color = [0.07, 0.65, 0.04, 1.];
        material.base_color_texture = None;
        material.alpha_blend = false;
        material.alpha_cutoff = Some(0.55);
        material.emissive = [0.; 3];
        let leaves = v.upload(&Mesh {
            vertices: plane.vertices.clone().into_iter().map(|v| Vertex { color: [1.;3], ..v }).collect(),
            uvs: vec![TexCoords::default(); 6],
            primitives: vec![Primitive { first: 0, count: 6, material: 0 }],
            materials: vec![material],
            ..Mesh::default()
        });
        let mut weather = None;
        let mut capture = |project: &mut Project, view: &mut Viewport, season, mesh, transform, shutter| {
            project.sequence.season = season;
            view.set_timeline_scene_effects(
                project.actors.iter().enumerate().map(|(i, a)| (i, a, Mat4::IDENTITY)),
                &project.sequence, &project.blueprint, true, None,
            );
            let state = (view.scene_effects.fog, view.scene_effects.weather_ground, view.rain_sample);
            assert_eq!(state, *weather.get_or_insert(state), "season must not change weather");
            let instance = Instance { mesh, transform, selected: false };
            if shutter {
                for i in 0..2 {
                    view.render_temporal([64,64], &camera, &[instance], Some((i,2)));
                }
            } else {
                view.render([64,64], &camera, &[instance]);
            }
            read64(&gpu, view)
        };
        let average = |pixels: &[u8]| -> [u8;3] {
            let sample: Vec<_> = (29..35).flat_map(|y| (29..35).map(move |x| (y*64+x)*4)).collect();
            std::array::from_fn(|c| (sample.iter().map(|&p| u32::from(pixels[p+c])).sum::<u32>()
                / sample.len() as u32) as u8)
        };
        let mut colors = Vec::new();
        for season in Season::ALL {
            let result = capture(&mut project,&mut v,season,&land,Mat4::IDENTITY,false);
            let rgb = average(&result);
            assert!(!colors.contains(&rgb), "all presets must visibly differ: {season:?}: {rgb:?}");
            colors.push(rgb);
        }
        let flat_gain = i32::from(colors[4][2]) - i32::from(colors[0][2]);
        let tilt = Mat4::from_rotation_x(72_f32.to_radians());
        let bare = capture(&mut project,&mut v,Season::Off,&land,tilt,false);
        let steep = capture(&mut project,&mut v,Season::Winter,&land,tilt,false);
        let steep_gain = i32::from(average(&steep)[2]) - i32::from(average(&bare)[2]);
        assert!(flat_gain >= 24 && steep_gain < flat_gain / 3, "snow should settle on flat ground: {flat_gain}, {steep_gain}");
        let leaf_off = average(&capture(&mut project,&mut v,Season::Off,&leaves,Mat4::IDENTITY,false));
        let leaf_autumn = average(&capture(&mut project,&mut v,Season::Autumn,&leaves,Mat4::IDENTITY,false));
        assert!(leaf_off[1] > leaf_off[0]+20 && leaf_autumn[0] > leaf_autumn[1]+20,
            "green cutout leaves should become amber: {leaf_off:?} -> {leaf_autumn:?}");
        let opaque = capture(&mut project,&mut v,Season::Off,&prop,Mat4::IDENTITY,false);
        let untouched = capture(&mut project,&mut v,Season::Winter,&prop,Mat4::IDENTITY,false);
        assert_eq!(opaque,untouched,"untagged opaque props must stay unchanged");
        let preview = capture(&mut project,&mut v,Season::Winter,&land,Mat4::IDENTITY,false);
        let shutter = capture(&mut project,&mut v,Season::Winter,&land,Mat4::IDENTITY,true);
        let parity = preview.iter().zip(&shutter).map(|(a,b)| a.abs_diff(*b)).max().unwrap();
        assert!(parity <= 1, "season must stick in shutter samples; delta {parity}");
        eprintln!("Season terrain averages: {colors:?}; flat/steep snow gain {flat_gain}/{steep_gain}; foliage {leaf_off:?}->{leaf_autumn:?}; shutter delta {parity}");
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn weather_capture_is_visible_and_repeatable_after_seeking() -> anyhow::Result<()> {
        use crate::project::{Project, SceneActorKind};
        let state = gpu_fixture();
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Weather Render")?;
        project.add_outdoor_lighting()?;
        project.sequence.weather = crate::weather::Settings {
            mode: crate::weather::Mode::Live,
            start: crate::weather::Conditions::PRESETS[0].1,
            target: crate::weather::Conditions::PRESETS[3].1,
            transition_seconds: 8.,
            loop_transition: false,
            ..Default::default()
        };
        let fog = project.outdoor_role(SceneActorKind::HeightFog).unwrap();
        if let Some(crate::project::SceneActor::HeightFog(fog)) = &mut project.actors[fog].scene {
            fog.color = [0.1, 0.7, 0.8];
        }
        let mut view = Viewport::new_capture(&state);
        view.outdoor = true;
        view.show_grid = false;
        view.temporal_aa = false;
        let mesh = view.upload(&Mesh {
            vertices: [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]].into_iter().map(|position| Vertex {
                position, normal: [0., 0., 1.], color: [0.6; 3],
            }).collect(),
            ..Mesh::default()
        });
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 24., yaw: 0., pitch: 0.04, roll: 0., };
        let draw = |view: &mut Viewport, time: f32, live| {
            view.particle_time = time;
            view.cloud_time = time;
            view.set_timeline_scene_effects(project.actors.iter().enumerate()
                .map(|(i, a)| (i, a, Mat4::IDENTITY)), &project.sequence, &project.blueprint, true, live);
            view.render([64, 64], &camera, &[Instance {
                mesh: &mesh, transform: Mat4::from_scale(Vec3::splat(15.)), selected: false,
            }]);
            read64(&state, view)
        };
        let clear = draw(&mut view, 0., None);
        let mist = draw(&mut view, 8., None);
        let pixels_changed = clear.chunks_exact(4).zip(mist.chunks_exact(4))
            .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(x, y)| x.abs_diff(*y) > 8)).count();
        assert!(pixels_changed > 64, "weather must visibly change the same scene, got {pixels_changed} pixels");
        assert!(draw(&mut view, 0., Some(8.)) == mist, "live and export must render identically at equal weather times");
        assert!(draw(&mut view, 0., None) == clear, "returning to frame zero must produce the same image");
        Ok(())
    }

    #[test]
    fn cinematic_live_shadow_resolution_respects_device_limit() {
        assert_eq!(live_shadow_edge(4, 4096), 1024);
        assert_eq!(live_shadow_edge(5, 4096), 2048);
        assert_eq!(live_shadow_edge(5, 1024), 1024);
        assert_eq!(live_spot_shadow_edge(4, 4096), 512);
        assert_eq!(live_spot_shadow_edge(5, 4096), 1024);
        assert_eq!(live_spot_shadow_edge(5, 512), 512);
    }

    #[test]

    fn terrain_components_cover_every_vertex_and_cull_conservatively() {
        let mesh = crate::landscape::terrain();
        assert!(mesh.draw_sections.len() > 1);
        let mut end = 0;
        for range in &mesh.draw_sections {
            assert_eq!(range.start, end);
            assert!(range.len() <= 32 * 32 * 6 && range.len() % 3 == 0);
            end = range.end;
        }
        assert_eq!(end as usize, mesh.vertices.len());
        let bounds = DrawBounds {
            min: Vec3::new(-0.5, -0.5, 0.25),
            max: Vec3::new(0.5, 0.5, 0.75),
        };
        assert!(bounds.visible(&clip_planes(Mat4::IDENTITY)));
        assert!(bounds.visible(&clip_planes(Mat4::from_translation(Vec3::new(1.5, 0., 0.)))));
        assert!(!bounds.visible(&clip_planes(Mat4::from_translation(Vec3::new(1.6, 0., 0.)))));
        assert!(!bounds.visible(&clip_planes(Mat4::from_translation(-Vec3::Z))));
        assert!(!bounds.visible(&clip_planes(Mat4::from_translation(Vec3::Z))));
    }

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
    #[ignore = "native GPU readback for lake shading and depth"]
    fn lake_surface_animates_and_respects_opaque_scene_depth() {
        use crate::project::SceneActor;
        let state = gpu_fixture();
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            pitch: 0.85,
            distance: 9.,
            ..Default::default()
        };
        let actor = SceneActor::WaterLake(crate::water::Lake {
            width: 12.,
            length: 12.,
            ripple: 0.8,
            ..Default::default()
        });
        let floor = Mesh {
            vertices: [
                (-16., -16.),
                (16., -16.),
                (16., 16.),
                (-16., -16.),
                (16., 16.),
                (-16., 16.),
            ]
            .map(|(x, z)| Vertex {
                position: [x, 0., z],
                normal: [0., 1., 0.],
                color: [0.60, 0.60, 0.52],
            })
            .to_vec(),
            ..Default::default()
        };
        let gpu_floor = viewport.upload(&floor);
        let floor_at = |y| {
            [Instance {
                mesh: &gpu_floor,
                transform: Mat4::from_translation(Vec3::Y * y),
                selected: false,
            }]
        };
        let below = floor_at(-1.5);
        viewport.render([64, 64], &camera, &below);
        let dry = read64(&state, &viewport);
        viewport.set_scene_effects([(&actor, Mat4::IDENTITY)]);
        viewport.render([64, 64], &camera, &below);
        let wet = read64(&state, &viewport);
        if !viewport.supports_lakes() {
            assert_eq!(
                dry, wet,
                "unsupported backends must keep rendering the opaque scene"
            );
            assert!(
                viewport.lake_pass.is_none(),
                "unsupported backends must not compile the lake pipeline"
            );
            return;
        }
        let changed = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
        };
        assert!(
            changed(&dry, &wet) > 250,
            "visible water should alter the floor's color"
        );
        viewport.cloud_time = 0.7;
        viewport.render([64, 64], &camera, &below);
        let moving = read64(&state, &viewport);
        assert!(
            changed(&wet, &moving) > 40,
            "water must animate in the capture renderer"
        );
        let above = floor_at(0.5);
        viewport.render([64, 64], &camera, &above);
        let occluded = read64(&state, &viewport);
        viewport.set_scene_effects([]);
        viewport.render([64, 64], &camera, &above);
        assert_eq!(
            occluded,
            read64(&state, &viewport),
            "water must never composite over nearer terrain"
        );
    }

    fn gpu_fixture() -> egui_wgpu::RenderState {
        gpu_fixture_with_preference(wgpu::PowerPreference::None)
    }
    pub(super) fn gpu_fixture_with_preference(power_preference: wgpu::PowerPreference) -> egui_wgpu::RenderState {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference, ..Default::default() }))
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

    #[test]
    #[ignore = "requires a native wgpu adapter and verifies uploaded material texture accounting"]
    fn texture_telemetry_counts_actual_uploads_and_shares_pose_textures() -> anyhow::Result<()> {
        use std::sync::Arc;
        let gpu = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Texture telemetry adapter: {:?}", gpu.adapter.get_info());
        let view = Viewport::new(&gpu);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mesh = crate::import::load(&path)?;
        let mut material = mesh.materials[0].clone();
        let mut shared = material.base_color_texture.clone().expect("fixture texture");
        shared.image = Arc::new(ImportedImage {
            name: "RGBA8 footprint".to_owned(), width: 4, height: 4, rgba: vec![128; 64],
        });
        shared.mip_linear = Some(true);
        material.alpha_cutoff = None;
        material.alpha_blend = false;
        material.base_color_texture = Some(shared.clone());
        material.emissive_texture = Some(shared.clone()); // same image and same format
        material.normal_texture = Some(shared); // same bytes, different texture view format/filter contract
        material.metal_rough_texture = None;
        material.occlusion_texture = None;
        mesh.materials.iter_mut().for_each(|slot| *slot = material.clone());
        let before = view.texture_memory();
        assert_eq!(before.live.textures, 0);
        let uploaded = view.upload(&mesh);
        let actual = view.texture_memory();
        assert_eq!(actual.live.textures, 2);
        assert_eq!(actual.live.levels, 6);
        assert_eq!((actual.live.base_bytes, actual.live.mip_bytes), (128, 40));
        let posed = view.upload_variant(&uploaded, &mesh.vertices, "borrow material textures");
        assert_eq!(view.texture_memory(), actual);
        drop(uploaded);
        assert_eq!(view.texture_memory(), actual);
        let separate = view.upload(&mesh);
        assert_eq!(view.texture_memory().live.bytes(), 336);
        drop(separate);
        drop(posed);
        assert_eq!(view.texture_memory().live.bytes(), 0);
        assert_eq!(view.texture_memory().peak_bytes, 336);
        assert_eq!(view.texture_memory().uploaded_bytes, 336);

        if let Some(dir) = std::env::var_os("RUST3D_TEXTURE_METRICS_PROJECT") {
            let project = crate::project::Project::open(std::path::Path::new(&dir))?;
            let onset = view.texture_memory().uploaded_bytes;
            let meshes: Vec<_> = project.assets.iter().map(|asset| view.upload(&asset.mesh)).collect();
            let stats = view.texture_memory();
            eprintln!("Imported workload: {} asset uploads, {} texture maps, {} levels; base {} B + mips {} B = {} B; newly uploaded {} B",
                meshes.len(), stats.live.textures, stats.live.levels, stats.live.base_bytes,
                stats.live.mip_bytes, stats.live.bytes(), stats.uploaded_bytes - onset);
            assert!(stats.live.textures >= 1);
            drop(meshes);
            assert_eq!(view.texture_memory().live.bytes(), 0);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a Vulkan adapter; optional RUST3D_CLEARCOAT_CARS and RUST3D_CLEARCOAT_PNG_DIR"]
    fn clearcoat_wraps_the_base_and_renders_actual_car_paint() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let mut view = Viewport::new_capture(&state);
        view.show_grid = false;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut material = crate::import::load(&fixture)?.materials[0].clone();
        material.base_color = [0.12, 0.21, 0.32, 1.];
        material.base_color_texture = None;
        material.metal_rough_texture = None;
        material.normal_texture = None;
        material.occlusion_texture = None;
        material.emissive_texture = None;
        material.emissive = [0.; 3];
        material.alpha_cutoff = None;
        material.alpha_blend = false;
        material.roughness = 0.7;
        material.metallic = 0.;
        material.unlit = false;
        let mut mesh = Mesh {
            vertices: [[-2., -2., 0.], [2., -2., 0.], [0., 2., 0.]]
                .map(|position| Vertex { position, normal: [0.,0.,1.], color: [1.;3] })
                .to_vec(),
            uvs: vec![TexCoords::default(); 3],
            primitives: vec![Primitive { first: 0, count: 3, material: 0 }],
            materials: vec![material],
            ..Mesh::default()
        };
        let light = LightSettings {
            intensity: 0.5, color: [1.;3], range: 100., cone_deg: 45., width: 5., height: 3.,
            atmosphere_sun: false, live_shadows: None, shadow_source_size: None, contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let key = SceneActor::DirectionalLight(light);
        let render = |view: &mut Viewport, mesh: &Mesh, camera: &OrbitCamera, size| -> anyhow::Result<Vec<u8>> {
            let gpu = view.upload(mesh);
            view.render(size, camera, &[Instance { mesh: &gpu, transform: Mat4::IDENTITY, selected: false }]);
            let mut pixels = Vec::new();
            view.read_rgba(size, &mut None, &mut pixels)?;
            Ok(pixels)
        };
        let sample = |pixels: Vec<u8>| -> [u8;3] { pixels[(32*64+32)*4..][..3].try_into().unwrap() };
        view.set_scene_effects([(&key, Mat4::IDENTITY)]);
        mesh.materials[0].clearcoat = [0., 0.8];
        let bare = sample(render(&mut view, &mesh, &camera, [64, 64])?);
        mesh.materials[0].clearcoat = [0., 0.3];
        assert_eq!(bare, sample(render(&mut view, &mesh, &camera, [64, 64])?));
        mesh.materials[0].clearcoat = [1., 0.3];
        let coated = sample(render(&mut view, &mesh, &camera, [64, 64])?);
        assert!(coated.iter().zip(bare).all(|(a,b)| *a > b+15), "{bare:?} -> {coated:?}");
        view.set_scene_effects([(&key, Mat4::from_rotation_y(63_f32.to_radians()))]);
        let off_peak = sample(render(&mut view, &mesh, &camera, [64,64])?);
        mesh.materials[0].clearcoat = [0.;2];
        let bare_off_peak = sample(render(&mut view, &mesh, &camera, [64,64])?);
        assert!(off_peak[2] < bare_off_peak[2], "coat must attenuate base outside its lobe: {bare_off_peak:?} -> {off_peak:?}");
        eprintln!("Synthetic clearcoat RGB: {bare:?} -> {coated:?}; off-peak {bare_off_peak:?} -> {off_peak:?}");

        if let Some(folder) = std::env::var_os("RUST3D_CLEARCOAT_CARS") {
            let folder = std::path::PathBuf::from(folder);
            let out = std::env::var_os("RUST3D_CLEARCOAT_PNG_DIR").map(std::path::PathBuf::from);
            for (name, expected_names) in [
                ("Executive-Sedan", &["Paint_Blue"][..]),
                ("Muscle-Coupe", &["Paint_Black", "Paint_Orange"][..]),
            ] {
                let car = crate::import::load(&folder.join(format!("{name}.glb")))?;
                let coats = car.materials.iter().filter(|m| m.clearcoat[0] > 0.).collect::<Vec<_>>();
                assert_eq!(coats.len(), expected_names.len());
                for expected in expected_names {
                    assert!(coats.iter().any(|m| m.name == *expected && m.clearcoat == [1.0, 0.03]));
                }
                let mut bare_car = car.clone();
                for m in &mut bare_car.materials { m.clearcoat = [0.;2]; }
                let tight = std::env::var_os("RUST3D_CLEARCOAT_TIGHT").is_some();
                let car_cam = if tight {
                    OrbitCamera { target: Vec3::new(0.11,0.73,1.18), distance: 3.8, yaw: 0.57, pitch: 0.48, roll: 0., }
                } else {
                    OrbitCamera { target: Vec3::new(0.,0.6,0.), distance: 7.4, yaw: 0.66, pitch: 0.31, roll: 0., }
                };
                let warm = Mat4::from_rotation_y(0.31) * Mat4::from_rotation_x(-0.63);
                let fill = SceneActor::SkyLight(LightSettings { intensity: 0.54, color:[0.83,0.91,1.], ..light });
                let mut spot = SceneActor::SpotLight(light);
                let mut spot_transform = Mat4::IDENTITY;
                if tight {
                    // Select the visible surface under the framing center. Put the real
                    // spotlight along its mirror direction, not at an arbitrarily amplified
                    // intensity. A/B differ only in whether the imported coat is enabled.
                    let toward_eye = car_cam.offset_direction();
                    let eye = car_cam.target + toward_eye * car_cam.distance;
                    let ray = -toward_eye;
                    let mut hit = None;
                    for prim in &car.primitives {
                        let coated = car.materials[prim.material].clearcoat[0] > 0.0;
                        let span = prim.first as usize..(prim.first + prim.count) as usize;
                        for t in car.vertices[span].chunks_exact(3) {
                            let a = Vec3::from_array(t[0].position);
                            let e1 = Vec3::from_array(t[1].position) - a;
                            let e2 = Vec3::from_array(t[2].position) - a;
                            let h = ray.cross(e2);
                            let det = e1.dot(h);
                            if det.abs() < 1e-8 { continue; }
                            let v = eye - a;
                            let u = v.dot(h) / det;
                            let q = v.cross(e1);
                            let w = ray.dot(q) / det;
                            let distance = e2.dot(q) / det;
                            if u < 0. || w < 0. || u + w > 1. || distance <= 0. { continue; }
                            if hit.is_some_and(|(old, _, _)| old <= distance) { continue; }
                            let normal = (Vec3::from_array(t[0].normal) * (1. - u - w) +
                                Vec3::from_array(t[1].normal) * u + Vec3::from_array(t[2].normal) * w).normalize();
                            hit = Some((distance, normal, coated));
                        }
                    }
                    let (distance, normal, coated) = hit.expect("center ray should hit car");
                    assert!(coated, "{name}: framing center did not hit painted surface, distance {distance}");
                    let aim = eye + ray * distance;
                    let mirror = (2.0 * normal * normal.dot(toward_eye) - toward_eye).normalize();
                    let position = aim + mirror * 2.2;
                    let orientation = glam::Quat::from_rotation_arc(-Vec3::Z, -mirror);
                    spot_transform = Mat4::from_rotation_translation(orientation, position);
                    spot = SceneActor::SpotLight(LightSettings { intensity: 0.58, cone_deg: 38., range: 14., ..light });
                    view.display_grade.filmic = true;
                    eprintln!("{name}: aim {aim:?}, normal {normal:?}, light {position:?}");
                }
                let mut lights = vec![(&key, warm), (&fill, Mat4::IDENTITY)];
                if tight { lights.push((&spot, spot_transform)); }
                view.set_scene_effects(lights);
                let size = if tight { [768, 432] } else { [640, 360] };
                let off = render(&mut view, &bare_car, &car_cam, size)?;
                let on = render(&mut view, &car, &car_cam, size)?;
                let delta = off.chunks_exact(4).zip(on.chunks_exact(4))
                    .filter(|(a,b)| a[..3].iter().zip(&b[..3]).any(|(x,y)| x.abs_diff(*y) >= 3)).count();
                assert!(delta > 30, "{name}: too little changed ({delta} pixels)");
                eprintln!("{name}: {delta} visible pixels changed by at least 3 SDR levels; imported clearcoat {expected_names:?}");
                if let Some(out) = &out {
                    for (suffix, rgba) in [("off", off), ("on", on)] {
                        image::save_buffer(out.join(format!("{name}{}-{suffix}.png", if tight { "-tight" } else { "" })), &rgba, size[0], size[1], image::ColorType::Rgba8)?;
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter; validates authored-light RGB in linear HDR"]
    fn authored_light_ggx_matches_linear_hdr_reference() {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("PBR adapter: {:?}", state.adapter.get_info());
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let size = [65, 65];
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut material = crate::import::load(&asset).unwrap().materials[0].clone();
        const BASE: [f32; 3] = [0.55, 0.26, 0.10];
        material.base_color = [BASE[0], BASE[1], BASE[2], 1.];
        material.base_color_texture = None;
        material.metal_rough_texture = None;
        material.normal_texture = None;
        material.occlusion_texture = None;
        material.emissive_texture = None;
        material.emissive = [0.; 3];
        material.alpha_cutoff = None;
        material.alpha_blend = false;
        material.unlit = false;
        let mut mesh = Mesh {
            vertices: [[-2., -2., 0.], [2., -2., 0.], [0., 2., 0.]]
                .map(|position| Vertex { position, normal: [0.,0.,1.], color: [1.;3] })
                .to_vec(),
            uvs: vec![TexCoords::default(); 3],
            primitives: vec![Primitive { first: 0, count: 3, material: 0 }],
            materials: vec![material],
            ..Mesh::default()
        };
        let light = LightSettings {
            intensity: 0.7, color: [1.,0.8,0.6], range: 10.,
            cone_deg: 45., width: 5., height: 3., atmosphere_sun: false,
            live_shadows: None,
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let device = &state.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("linear PBR test readback"), size: 8,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let read = |v: &Viewport| -> [f32; 3] {
            let mut cmd = device.create_command_encoder(&Default::default());
            cmd.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &v.target._hdr, mip_level: 0,
                    origin: wgpu::Origin3d {x:32,y:32,z:0}, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: Default::default() },
                wgpu::Extent3d {width:1, height:1, depth_or_array_layers:1});
            state.queue.submit([cmd.finish()]);
            let slice = buffer.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| tx.send(res).unwrap());
            let _ = device.poll(wgpu::Maintain::Wait);
            rx.recv().unwrap().unwrap();
            let data = slice.get_mapped_range();
            let values = std::array::from_fn(|i| {
                let bits = u16::from_le_bytes([data[2*i],data[2*i+1]]);
                let e = i32::from((bits >> 10) & 31);
                let m = f32::from(bits & 1023) / 1024.0;
                assert_eq!(bits >> 15, 0, "negative HDR output");
                assert_ne!(e, 31, "nonfinite HDR output");
                if e == 0 { m * 2.0f32.powi(-14) } else { (1.0+m) * 2.0f32.powi(e-15) }
            });
            drop(data);
            buffer.unmap();
            values
        };
        let mut checked = 0;
        for metal in [0.0, 0.5, 1.0] {
            for rough in [0.26, 0.43, 0.82] {
                mesh.materials[0].metallic = metal;
                mesh.materials[0].roughness = rough;
                let gpu = viewport.upload(&mesh);
                for degrees in [0.0_f32, 27.0, 58.0, 94.0] {
                    let rotation = Mat4::from_rotation_y(degrees.to_radians());
                    let direction = rotation.transform_vector3(Vec3::Z);
                    for point in [false, true] {
                        let (actor, transform) = if point {
                            (SceneActor::PointLight(light), Mat4::from_translation(direction * 3.))
                        } else {
                            (SceneActor::DirectionalLight(light), rotation)
                        };
                        viewport.set_scene_effects([(&actor, transform)]);
                        viewport.render(size, &camera, &[Instance {
                            mesh: &gpu, transform: Mat4::IDENTITY, selected: false
                        }]);
                        let rgb = read(&viewport);
                        // Independent reference using Smith's Lambda and the full BRDF
                        // denominator instead of the shader's reduced visibility form.
                        let nl = direction.z.max(0.0);
                        let expected = std::array::from_fn::<_, 3, _>(|i| {
                            let base = BASE[i];
                            let ambient = 0.035 * base * (1.0-metal) * 0.96;
                            if nl <= 0.0 { return ambient; }
                            let h = (direction+Vec3::Z).normalize();
                            let a2 = rough.powi(4);
                            let d = a2 / (std::f32::consts::PI * (1.0 + (a2-1.0)*h.z*h.z).powi(2));
                            let lambda = ((1.0 + a2 * (1.0-nl*nl)/(nl*nl)).sqrt()-1.0)*0.5;
                            let f0 = 0.04 * (1.0-metal)+base*metal;
                            let f = f0 + (1.0-f0)*(1.0-h.z).powi(5);
                            let fr = f*d / (4.0*nl*(1.0+lambda));
                            let fd = base*(1.0-f)*(1.0-metal) / std::f32::consts::PI;
                            let attenuation = if point { (1.0_f32-9.0/100.0).powi(2)/(1.0+0.9) } else { 1.0 };
                            ambient + (fr+fd)*std::f32::consts::PI*light.color[i]*light.intensity*attenuation*nl
                        });
                        for i in 0..3 {
                            let eps = 0.0015_f32.max(expected[i].abs() * 0.008);
                            assert!((rgb[i]-expected[i]).abs() < eps,
                                "metal={metal} rough={rough} angle={degrees} point={point}: got {rgb:?}, expected {expected:?}");
                        }
                        checked += 1;
                    }
                }
            }
        }
        eprintln!("Verified {checked} authored-light combinations; direct lighting fits linear HDR reference.");

        // Compare the centre HDR pixel before tone mapping. The same on-axis
        // material and camera cancel out of the ratio; remove ambient first.
        // Use a bright enough lobe to avoid half-float subnormals at 36 m.
        mesh.materials[0].metallic = 1.;
        mesh.materials[0].roughness = 0.5;
        let gpu = viewport.upload(&mesh);
        let physical = LightSettings { inverse_square_falloff: true, range: 40., ..light };
        for actor in [SceneActor::PointLight(physical), SceneActor::SpotLight(physical)] {
            let mut sample = |distance: f32, rotation: f32| {
                let transform = Mat4::from_translation(Vec3::Z * distance) * Mat4::from_rotation_y(rotation);
                viewport.set_scene_effects([(&actor, transform)]);
                viewport.render(size, &camera, &[Instance {
                    mesh: &gpu, transform: Mat4::IDENTITY, selected: false,
                }]);
                read(&viewport)[0]
            };
            let dark = sample(50., 0.);
            assert_eq!(sample(40., 0.), dark);
            let one = sample(1., 0.) - dark;
            assert!(one > 0.01);
            for distance in [0.01_f32, 0.05, 2., 4., 20., 36.] {
                let ratio = (sample(distance, 0.) - dark) / one;
                let expected = (1. - (distance / 40.).powi(4)).powi(2) / distance.max(0.05).powi(2);
                assert!((ratio - expected).abs() < expected * 0.01,
                    "{actor:?} at {distance}m: ratio {ratio} vs {expected}");
            }
            if matches!(actor, SceneActor::SpotLight(_)) {
                assert_eq!(sample(1., std::f32::consts::FRAC_PI_2), dark);
            }
        }

        // Subpixel opposite normal tilts have the same average direction as
        // a flat normal but should yield a wider, less intense GGX lobe.
        mesh.uvs = [[0., 0.], [1., 0.], [0.5, 1.]]
            .map(|normal| TexCoords { normal, ..Default::default() }).to_vec();
        mesh.materials[0].metallic = 1.0;
        mesh.materials[0].roughness = 0.24;
        let template = crate::import::load(&asset).unwrap().materials[0].base_color_texture.clone().unwrap();
        let render_normal = |v: &mut Viewport, mesh: &mut Mesh, varied: bool, scale: f32, angle: Option<f32>| {
            let pixels = (0..512 * 512).flat_map(|i| {
                if !varied { [128, 128, 255, 255] }
                else { [if i % 2 == 0 { 51 } else { 204 }, 128, 230, 255] }
            }).collect();
            mesh.materials[0].normal_scale = scale;
            mesh.materials[0].normal_texture = Some(crate::mesh::TextureMap {
                image: std::sync::Arc::new(ImportedImage {
                    name: "Normal variance fixture".into(), width: 512, height: 512, rgba: pixels,
                }),
                min_linear: true, mag_linear: true, mip_linear: Some(true),
                ..template.clone()
            });
            let gpu = v.upload(mesh);
            let actor = SceneActor::DirectionalLight(light);
            let transform = if let Some(degrees) = angle {
                v.set_scene_effects([(&actor, Mat4::from_rotation_y(degrees.to_radians()))]);
                Mat4::IDENTITY
            } else {
                // With no placed lights, align the panel with the half-vector
                // of the default key and the centre-pixel camera ray.
                v.set_scene_effects([]);
                let key = Vec3::new(0.50, 0.90, 0.65).normalize();
                Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, (Vec3::Z + key).normalize()))
            };
            v.render(size, &camera, &[Instance { mesh: &gpu, transform, selected: false }]);
            read(v)[0]
        };
        let peak = [false, true].map(|varied| render_normal(&mut viewport, &mut mesh, varied, 1.0, Some(0.)));
        let shoulder = [false, true].map(|varied| render_normal(&mut viewport, &mut mesh, varied, 1.0, Some(42.)));
        let disabled = [false, true].map(|varied| render_normal(&mut viewport, &mut mesh, varied, 0.0, Some(0.)));
        eprintln!("Normal variance linear HDR red: peak {peak:?}, shoulder {shoulder:?}, disabled {disabled:?}");
        assert!(peak[1] < peak[0] * 0.5 && shoulder[1] > shoulder[0] * 2.0);
        assert_eq!(disabled[0], disabled[1]);

        let default_peak = [false, true].map(|varied| render_normal(&mut viewport, &mut mesh, varied, 1., None));
        let default_off = [false, true].map(|varied| render_normal(&mut viewport, &mut mesh, varied, 0., None));
        eprintln!("Default light linear HDR red: peak {default_peak:?}, disabled {default_off:?}");
        assert!(default_peak[0] > 1. && default_peak[1] < default_peak[0] * 0.5);
        assert_eq!(default_off[0], default_off[1]);
    }


    #[test]
    #[ignore = "native wgpu; set RUST3D_IMPORT_SCENE to a textured GLB"]
    fn imported_scene_streams_survive_save_reopen_and_render() -> anyhow::Result<()> {
        use crate::project::{LightSettings, Project, SceneActor};
        use anyhow::Context;
        use sha2::{Digest, Sha256};
        let source = std::env::var_os("RUST3D_IMPORT_SCENE").context("set RUST3D_IMPORT_SCENE")?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Large scene")?;
        let asset = project.import(std::path::Path::new(&source))?;
        let actor = project.place(asset)?;
        let fingerprint = |mesh: &Mesh| {
            let mut hash = Sha256::new();
            hash.update(bytemuck::cast_slice::<_, u8>(&mesh.vertices));
            hash.update(bytemuck::cast_slice::<_, u8>(&mesh.uvs));
            for p in &mesh.primitives {
                hash.update(p.first.to_le_bytes());
                hash.update(p.count.to_le_bytes());
                hash.update(p.material.to_le_bytes());
            }
            hash.finalize()
        };
        let mesh = &project.assets[asset].mesh;
        eprintln!("Imported {} triangles, {} primitives, {} materials; warnings: {:?}",
            mesh.vertices.len()/3, mesh.primitives.len(), mesh.materials.len(), mesh.warnings);
        if let Ok(expected) = std::env::var("RUST3D_EXPECT_TRIANGLES") {
            assert_eq!(mesh.vertices.len()/3, expected.parse::<usize>()?);
        }
        let original = fingerprint(mesh);
        project.save()?;
        let root = project.root.clone();
        drop(project);
        let reopened = Project::open_existing(&root)?;
        let mesh = &reopened.assets[reopened.actors[actor].asset].mesh;
        assert_eq!(original, fingerprint(mesh));
        let transform = reopened.actors[actor].transform();
        let state = gpu_fixture();
        let mut view = Viewport::new_capture(&state);
        let gpu = view.upload(mesh);
        let uv = &gpu.textured.as_ref().context("missing material buffers")?.uv;
        assert_eq!(gpu.count as usize, mesh.vertices.len());
        assert_eq!(mesh.uvs.len(), mesh.vertices.len());
        assert_eq!(gpu.vertices.size(), std::mem::size_of_val(mesh.vertices.as_slice()) as u64);
        assert_eq!(uv.size(), std::mem::size_of_val(mesh.uvs.as_slice()) as u64);
        eprintln!("{:?}: vertices {} B, UV {} B", state.adapter.get_info(), gpu.vertices.size(), uv.size());
        let (lo,hi) = mesh.vertices.iter().map(|v| transform.transform_point3(Vec3::from_array(v.position)))
            .fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                |(lo,hi), p| (lo.min(p), hi.max(p)));
        let span = (hi - lo).max_element();
        let light = LightSettings {
            intensity: 2.1, color: [1., 0.87, 0.70], range: 10., cone_deg: 45., width: 1., height: 1.,
            atmosphere_sun: false, live_shadows: Some(true), shadow_source_size: Some(0.04),
            contact_shadow_length: None, temperature_kelvin: None, spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let sun = SceneActor::DirectionalLight(light);
        let sky = SceneActor::SkyLight(LightSettings {
            intensity: 0.32, color: [0.72, 0.83, 1.], ..light
        });
        let rotation = Mat4::from_rotation_y(-1.9) * Mat4::from_rotation_x(-0.82);
        view.set_scene_effects([(&sun, rotation), (&sky, Mat4::IDENTITY)]);
        view.show_grid = false;
        view.msaa4 = true;
        view.fov_deg = 36.;
        view.near_clip = Some(span * 0.01);
        view.far_clip = Some(span * 8.);
        view.display_grade.filmic = true;
        let size = [1152, 720];
        let instances = [Instance { mesh: &gpu, transform, selected: false }];
        let mut staging = None;
        for (i, (yaw, pitch, distance)) in [(0.42, 0.68, 1.75), (-0.39, 0.33, 1.06)].into_iter().enumerate() {
            let camera = OrbitCamera { target: (lo + hi) * 0.5, distance: span * distance, yaw, pitch, roll: 0. };
            view.render(size, &camera, &instances);
            let mut preview = Vec::new();
            view.read_rgba(size, &mut staging, &mut preview)?;
            view.render_movie_sample(size, &camera, &instances, None);
            let mut movie = Vec::new();
            view.read_rgba(size, &mut staging, &mut movie)?;
            assert!(preview == movie, "preview/export mismatch in view {i}");
            assert!(preview.chunks_exact(4).filter(|p| p[..3] != preview[..3]).count() > 5000);
            if let Some(output) = std::env::var_os("RUST3D_IMPORT_OUT") {
                std::fs::create_dir_all(&output)?;
                image::save_buffer(std::path::Path::new(&output).join(format!("Rust3D-view-{i}.png")),
                    &preview, size[0], size[1], image::ColorType::Rgba8)?;
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter and a local textured GLB; set RUST3D_PBR_ASSET"]
    fn imported_material_normal_filter_ab() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        use anyhow::{ensure, Context};
        let asset = std::env::var_os("RUST3D_PBR_ASSET").context("Set RUST3D_PBR_ASSET")?;
        let asset = std::path::Path::new(&asset);
        let mesh = crate::import::load(asset)?;
        ensure!(mesh.materials.iter().any(|m| m.normal_texture.is_some() &&
            m.base_color_texture.is_some() && m.metal_rough_texture.is_some()),
            "Use a material with imported base color, normal, and roughness");
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Material A/B adapter: {:?}", state.adapter.get_info());
        let shader = include_str!("shaders/viewport.wgsl");
        let filtered_line = "let spread = min(0.22, 0.25 * variance * scale_sq);";
        ensure!(shader.contains(filtered_line), "Control shader did not disable the filter");
        let control = shader.replace(filtered_line, "let spread = 0.0;");
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for v in &mesh.vertices {
            let p = Vec3::from_array(v.position);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let center = (lo + hi) * 0.5;
        let extent = (hi - lo).max_element();
        ensure!(extent.is_finite() && extent > 0.0, "Empty material fixture");
        let light = SceneActor::DirectionalLight(LightSettings {
            intensity: 2.1, color: [1., 0.93, 0.85], range: 10.,
            cone_deg: 45., width: 5., height: 3., atmosphere_sun: false,
            live_shadows: None, shadow_source_size: None, contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let light_pose = Mat4::from_rotation_y(27.0f32.to_radians())
            * Mat4::from_rotation_x(-13.0f32.to_radians());
        let size = [384, 384];
        let default_light = std::env::var_os("RUST3D_PBR_DEFAULT_LIGHT").is_some();
        let output = std::env::var_os("RUST3D_PBR_AB_OUTPUT").map(std::path::PathBuf::from);
        let mut captured = Vec::new();
        for (label, source) in [("before", control.as_str()), ("after", shader)] {
            let mut view = Viewport::with_scene_shader(&state, false, source);
            view.show_grid = false;
            view.exposure_ev = -0.5;
            let gpu = view.upload(&mesh);
            let mut staging = None;
            let mut frames = Vec::new();
            for i in 0..9 {
                let near = i == 8;
                let camera = OrbitCamera { target: center,
                    distance: extent * if near { 2.1 } else { 5.5 },
                    yaw: 0.13 + i.min(7) as f32 * 0.006, pitch: 0.09, roll: 0. };
                if default_light {
                    view.set_scene_effects([]);
                } else {
                    view.set_scene_effects([(&light, light_pose)]);
                }
                view.render(size, &camera, &[Instance { mesh: &gpu, transform: Mat4::IDENTITY, selected: false }]);
                let mut rgba = Vec::new();
                view.read_rgba(size, &mut staging, &mut rgba)?;
                if i == 3 || near {
                    if let Some(dir) = &output {
                        std::fs::create_dir_all(dir)?;
                        image::save_buffer(dir.join(format!("{label}-{}.png", if near { "close" } else { "motion" })),
                            &rgba, size[0], size[1], image::ColorType::Rgba8)?;
                    }
                }
                frames.push(rgba);
            }
            captured.push(frames);
        }
        let (before, after) = (&captured[0], &captured[1]);
        // The default-light check covers arbitrary models, whose centre can
        // be empty. Keep the original authored-light crop for its fixture.
        let offsets: Vec<usize> = if default_light {
            (0..384*384*4).step_by(4).collect()
        } else {
            (167..217).flat_map(|y| (167..217).map(move |x| (y*384+x)*4)).collect()
        };
        let rms = |frames: &[Vec<u8>]| {
            let mut total = 0.0;
            let mut count = 0;
            for group in frames[..8].windows(3) {
                for &i in &offsets {
                    for c in 0..3 {
                        let x = f64::from(group[0][i+c]) - 2.0*f64::from(group[1][i+c]) + f64::from(group[2][i+c]);
                        total += x*x;
                        count += 1;
                    }
                }
            }
            (total / f64::from(count)).sqrt()
        };
        let delta = |index: usize| -> f64 {
            offsets.iter().map(|&i| {
                (0..3).map(|c| f64::from(before[index][i+c].abs_diff(after[index][i+c]))).sum::<f64>()
            }).sum::<f64>() / (offsets.len() * 3) as f64
        };
        let (old_rms, new_rms) = (rms(before), rms(after));
        let region = if default_light { "default full frame" } else { "authored center" };
        eprintln!("Eight-frame {region} temporal RMS: {old_rms:.5} -> {new_rms:.5}; encoded RGB mean difference {:.5} mid, {:.5} close",
            delta(3), delta(8));
        let min_change = if default_light { 0. } else { 0.01 };
        ensure!(delta(3) > min_change && delta(8) > min_change, "Imported material did not exercise filtering");
        ensure!(new_rms <= old_rms * 1.01, "Temporal variation increased on the real material");
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter; tests viewport and capture mapping after reopen"]
    fn transformed_glb_matches_viewport_and_capture_after_reopen() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("Transformed panels.glb");
        std::fs::write(&source, crate::import::transformed_material_fixture())?;
        let mut project = crate::project::Project::create(dir.path(), "UV render")?;
        let idx = project.import(&source)?;
        project.place(idx)?;
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("GLB mapping adapter: {:?}", state.adapter.get_info());
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4.4, yaw: 0., pitch: 0., roll: 0., };
        let draw = |v: &mut Viewport, mesh: &Mesh| {
            v.show_grid = false;
            v.unlit = true;
            let mesh = v.upload(mesh);
            v.render([64,64], &camera, &[Instance {
                mesh: &mesh, transform: Mat4::IDENTITY, selected: false,
            }]);
            read64(&state,v)
        };
        let mut editor = Viewport::new(&state);
        let transformed = draw(&mut editor, &project.assets[idx].mesh);
        let raw = crate::import::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb"))?;
        let baseline = draw(&mut editor, &raw);
        let visible_changes = baseline.chunks_exact(4).zip(transformed.chunks_exact(4))
            .filter(|(a,b)| a[..3].iter().zip(&b[..3]).any(|(a,b)| a.abs_diff(*b)>25)).count();
        assert!(visible_changes > 100, "the imported mapping had no visible effect: {visible_changes}");
        project.save()?;
        let reopened = crate::project::Project::open_existing(&project.root)?;
        let mut capture = Viewport::new_capture(&state);
        assert_eq!(transformed, draw(&mut capture, &reopened.assets[idx].mesh));
        eprintln!("Transformed GLB: {visible_changes} visibly changed pixels; viewport and capture match after reopening.");
        Ok(())
    }


    #[test]
    #[ignore = "requires a wgpu adapter with anisotropic filtering"]
    fn oblique_trilinear_material_preserves_cross_slope_texture_detail() {
        let state = gpu_fixture();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut material = crate::import::load(&fixture).unwrap().materials[0].clone();
        material.base_color = [1.; 4];
        material.unlit = true;
        material.alpha_blend = false;
        material.alpha_cutoff = None;
        material.emissive = [0.; 3];
        material.emissive_texture = None;
        let map = material.base_color_texture.as_mut().unwrap();
        map.image = std::sync::Arc::new(ImportedImage {
            name: "Oblique filter witness".into(), width: 256, height: 256,
            rgba: (0..256 * 256).flat_map(|i| {
                let level = if i / 256 / 3 % 2 == 0 { 18 } else { 237 };
                [level, level, level, 255]
            }).collect(),
        });
        map.min_linear = true;
        map.mag_linear = true;
        map.mip_linear = Some(true);
        let mesh = Mesh {
            vertices: [
                [-2.,-2.,0.],[2.,-2.,0.],[2.,2.,0.],
                [-2.,-2.,0.],[2.,2.,0.],[-2.,2.,0.],
            ].into_iter().map(|position| Vertex {
                position, normal:[0.,0.,1.], color:[1.;3],
            }).collect(),
            uvs: [[0.,0.],[1.,0.],[1.,1.],[0.,0.],[1.,1.],[0.,1.]].into_iter()
                .map(|base| TexCoords { base, ..Default::default() }).collect(),
            primitives: vec![Primitive { first: 0, count: 6, material: 0 }],
            materials: vec![material],
            ..Mesh::default()
        };
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        assert_eq!(v.materials.anisotropy, 4);
        eprintln!("Material filtering adapter: {:?}", state.adapter.get_info());
        let filtered = v.upload(&mesh);
        v.materials.anisotropy = 1;
        let ordinary = v.upload(&mesh);
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 1.28, pitch: 0., roll: 0., };
        let signal = |v: &mut Viewport, mesh| {
            let size = [128, 128];
            v.render_movie_sample(size, &camera, &[Instance { mesh, transform: Mat4::IDENTITY, selected: false }], None);
            let mut rgba = Vec::new();
            v.read_rgba(size, &mut None, &mut rgba).unwrap();
            let values = (48..80).map(|y| f32::from(rgba[(y * 128 + 64) * 4]));
            let values = values.collect::<Vec<_>>();
            values.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>()
        };
        let base = signal(&mut v, &ordinary);
        let enhanced = signal(&mut v, &filtered);
        eprintln!("Interior stripe contrast, trilinear -> anisotropic: {base:.2} -> {enhanced:.2}");
        assert!(enhanced > base * 1.15 + 20., "oblique stripes should retain more contrast");
    }

    #[test]
    #[ignore = "requires a wgpu adapter; measures imported texture minification"]
    fn opaque_material_mips_reduce_camera_motion_shimmer() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut mat = crate::import::load(&fixture).unwrap().materials[0].clone();
        mat.base_color = [1.; 4];
        mat.alpha_cutoff = None;
        mat.alpha_blend = false;
        mat.unlit = true;
        mat.emissive = [0.; 3];
        mat.emissive_texture = None;
        let map = mat.base_color_texture.as_mut().unwrap();
        let mut rgba = Vec::new();
        for y in 0..256 {
            for x in 0..256 {
                let v = if (x + y) % 2 == 0 { 10 } else { 244 };
                rgba.extend([v,v,v,255]);
            }
        }
        map.image = std::sync::Arc::new(ImportedImage {
            name: "opaque mipmap motion fixture".into(), width: 256, height: 256, rgba,
        });
        map.min_linear = true;
        map.mag_linear = true;
        map.mip_linear = None;
        let mut mesh = Mesh {
            vertices: [
                [-2.,-2.,0.],[2.,-2.,0.],[2.,2.,0.],
                [-2.,-2.,0.],[2.,2.,0.],[-2.,2.,0.],
            ].into_iter().map(|position| Vertex {
                position, normal:[0.,0.,1.], color:[1.;3],
            }).collect(),
            uvs: [[0.,0.],[1.,0.],[1.,1.],[0.,0.],[1.,1.],[0.,1.]].into_iter()
                .map(|base| TexCoords { base, ..Default::default() }).collect(),
            primitives: vec![Primitive { first: 0, count: 6, material: 0 }],
            materials: vec![mat],
            ..Mesh::default()
        };
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        let baseline = viewport.upload(&mesh);
        mesh.materials[0].base_color_texture.as_mut().unwrap().mip_linear = Some(true);
        let filtered = viewport.upload(&mesh);
        let sample = |v: &mut Viewport, camera: &OrbitCamera, mesh, size| {
            v.render(size, camera, &[Instance { mesh, transform: Mat4::IDENTITY, selected: false }]);
            let mut rgba = Vec::new();
            v.read_rgba(size, &mut None, &mut rgba).unwrap();
            rgba
        };
        let mut camera = OrbitCamera { target: Vec3::ZERO, distance: 2.7, yaw: 0., pitch: 0., roll: 0., };
        let close = sample(&mut viewport, &camera, &baseline, [384,384]);
        assert_eq!(close, sample(&mut viewport, &camera, &filtered, [384,384]), "magnified level zero changed");
        camera.distance = 12.0;
        let mut last = [Vec::<u8>::new(), Vec::<u8>::new()];
        let mut motion = [0u64; 2];
        for frame in 0..16 {
            camera.target.x = (frame as f32 - 7.5) * 0.014;
            for (i, gpu) in [&baseline, &filtered].into_iter().enumerate() {
                let rgba = sample(&mut viewport, &camera, gpu, [64,64]);
                let interior: Vec<_> = (24..40).flat_map(|y| (24..40).map(move |x| (64*y+x)*4))
                    .map(|k| rgba[k]).collect();
                motion[i] += interior.iter().zip(&last[i]).map(|(&a,&b)| u64::from(a.abs_diff(b))).sum::<u64>();
                last[i] = interior;
            }
        }
        eprintln!("Opaque material motion {:?}: absolute interior changes {motion:?}; magnified capture unchanged.",
                  state.adapter.get_info());
        assert!(motion[0] > 1000 && motion[1] < motion[0] / 4,
                "mip chain failed to stabilize the minified texture: {motion:?}");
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
            roll: 0.,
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
    #[ignore="native GPU: shared-texture class material vs physical material upload"]
    fn actor_classes_material_pixels_share_source_textures() -> anyhow::Result<()>{
        use crate::actor_classes::{Look,Surface};
        let asset=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mesh=crate::import::load(&asset)?;
        let state=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let mut view=Viewport::new(&state);
        let camera=OrbitCamera{target:Vec3::ZERO,distance:4.4,yaw:0.,pitch:0.,roll:0.};
        let source=view.upload(&mesh);
        let prior=view.texture_memory();
        let mut slot=Surface::from_material(&mesh.materials[0]);
        slot.color=[0.08,0.34,0.16];
        slot.metallic=0.35;
        slot.roughness=0.2;
        let variant=view.class_variant(&source,&Look::from([(0,slot.clone())]));
        assert_eq!(view.texture_memory(),prior);
        slot.apply(&mut mesh.materials[0]);
        let expected=view.upload(&mesh);
        let draw=|v:&mut Viewport,m:&GpuMesh|{
            v.draw([64,64],&camera,&[Instance{mesh:m,transform:Mat4::IDENTITY,selected:false}]);
            read64(&state,v)
        };
        let a=draw(&mut view,&source);
        let b=draw(&mut view,&variant);
        let c=draw(&mut view,&expected);
        assert_eq!(b,c,"Class factors must match the directly authored PBR slot");
        assert_eq!(a,draw(&mut view,&source),"Class must not change its source");
        let changes=a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(p,q)|p!=q).count();
        eprintln!("Class material changed {changes} pixels; upload bytes before/after variant: {}",prior.uploaded_bytes);
        assert!(changes>64);
        Ok(())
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
            roll: 0.,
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

        let mut patterned = mesh.clone();
        let map = patterned.materials[0].base_color_texture.as_mut().unwrap();
        map.image = std::sync::Arc::new(ImportedImage {
            name: "Tiling test checker".into(),
            width: 2,
            height: 2,
            rgba: vec![
                255, 255, 255, 255, 10, 10, 10, 255, 10, 10, 10, 255, 255, 255, 255, 255,
            ],
        });
        map.wrap_u = Wrap::Repeat;
        map.wrap_v = Wrap::Repeat;
        map.min_linear = false;
        map.mag_linear = false;
        let one = draw(&mut viewport, &patterned);
        patterned.materials[0].uv_tiling = [3., 2.];
        let tiled = draw(&mut viewport, &patterned);
        assert!(
            one.chunks_exact(4)
                .zip(tiled.chunks_exact(4))
                .filter(|(a, b)| a[0].abs_diff(b[0]) > 30)
                .count()
                > 30,
            "editor texture tiling did not reach the renderer"
        );
        let mut capture = Viewport::new_capture(&state);
        capture.unlit = true;
        let captured_mesh = capture.upload(&patterned);
        capture.render(
            [64, 64],
            &camera,
            &[Instance {
                mesh: &captured_mesh,
                transform: Mat4::IDENTITY,
                selected: false,
            }],
        );
        assert_eq!(tiled, read64(&state, &capture));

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
    fn native_skinning_changes_rendered_character_pixels() {
        let state = gpu_fixture();
        let mut view = Viewport::new(&state);
        view.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::new(0., 0.78, 0.),
            distance: 3.1,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/two-joint-arm.glb");
        let mesh = crate::import::load(&file).unwrap();
        let rig = mesh.rig.as_ref().unwrap();
        let base = view.upload(&mesh);
        let play = crate::rig::Playback::new(0);
        let pose = |view: &mut Viewport, frame| {
            let animated = view.upload_variant(
                &base,
                &rig.pose(Some(play), frame, 24).unwrap(),
                "sampled arm",
            );
            view.draw(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &animated,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            read64(&state, view)
        };
        let first = pose(&mut view, 0.);
        let later = pose(&mut view, 24.);
        assert!(
            first
                .chunks_exact(4)
                .zip(later.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
                > 80
        );
        assert_eq!(first, pose(&mut view, 0.));
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; optional baseline shader and output folder"]
    fn outdoor_starter_keeps_sky_stable_and_responds_to_authored_fog() -> anyhow::Result<()> {
        use crate::project::{FogSettings, SceneActor};
        let state = gpu_fixture();
        let terrain = crate::landscape::Terrain::new(crate::landscape::TerrainRecord::default())?;
        let mut view = Viewport::new_capture(&state);
        let mut alternate = OrbitCamera::outdoor();
        alternate.yaw = -0.31;
        alternate.pitch = 0.19;
        let cameras = [OrbitCamera::outdoor(), alternate];
        let dense = SceneActor::HeightFog(FogSettings {
            density: 0.04, color: [0.60, 0.65, 0.73], falloff: 0.02,
            spotlight_scattering: 0.,
            sun_scattering: 0.,
        });
        let size = [960, 540];
        let out = std::env::var_os("RUST3D_STARTER_QA").map(std::path::PathBuf::from);
        let mut older = std::env::var_os("RUST3D_STARTER_BASELINE_SHADER")
            .map(std::fs::read_to_string).transpose()?
            .map(|s| Viewport::with_scene_shader(&state, false, &s));
        let terrain_mesh = terrain.mesh();
        let gpu = view.upload_landscape(&terrain_mesh, false);
        let instances = [Instance { mesh: &gpu, transform: Mat4::IDENTITY, selected: false }];
        let frame = |v: &mut Viewport, camera: &OrbitCamera, heavy: bool| -> anyhow::Result<Vec<u8>> {
            v.outdoor = true;
            v.show_grid = false;
            v.fov_deg = 52.;
            v.set_scene_effects(heavy.then_some((&dense, Mat4::IDENTITY)));
            v.render(size, camera, &instances);
            let mut out = Vec::new();
            v.read_rgba(size, &mut None, &mut out)?;
            Ok(out)
        };
        for (i, camera) in cameras.iter().enumerate() {
            let refreshed = frame(&mut view, camera, false)?;
            let foggy = frame(&mut view, camera, true)?;
            let changed = refreshed.chunks_exact(4).zip(foggy.chunks_exact(4))
                .filter(|(a,b)| a[1].abs_diff(b[1]) > 8).count();
            anyhow::ensure!(changed > 4_000, "authored fog did not affect the terrain");
            if let Some(old) = &mut older {
                let before = frame(old, camera, false)?;
                let sky = 12 * size[0] as usize * 4;
                anyhow::ensure!(before[..sky] == refreshed[..sky], "starter terrain changed open sky");
                if let Some(folder) = &out {
                    std::fs::create_dir_all(folder)?;
                    image::save_buffer(folder.join(format!("before-{i}.png")), &before, size[0], size[1], image::ColorType::Rgba8)?;
                }
            }
            if let Some(folder) = &out {
                std::fs::create_dir_all(folder)?;
                image::save_buffer(folder.join(format!("after-{i}.png")), &refreshed, size[0], size[1], image::ColorType::Rgba8)?;
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "native GPU: orthographic cloud motion, parallax and movie sample parity"]
    fn orthographic_clouds_use_per_pixel_origins() -> anyhow::Result<()> {
        use crate::project::{CloudSettings, SceneActor};
        let state = gpu_fixture();
        eprintln!("Cloud adapter: {:?}", state.adapter.get_info());
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.temporal_aa = false;
        v.msaa4 = false;
        let camera = OrbitCamera {
            target: Vec3::new(0., 135., -15.),
            distance: 20.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let sky = SceneActor::VolumetricCloud(CloudSettings {
            coverage: 0.72,
            opacity: 0.9,
            wind_speed: 24.,
            ..CloudSettings::default()
        });
        let sample = |v: &mut Viewport, camera: &OrbitCamera, time: f32, movie: bool| {
            v.cloud_time = time;
            if movie {
                v.render_movie_sample([64, 64], camera, &[], None);
            } else {
                v.render([64, 64], camera, &[]);
            }
            read64(&state, v)
        };
        // Cardinal editing views should retain their plain background.
        v.projection = Projection::Front;
        let plain = sample(&mut v, &camera, 0., false);
        v.set_scene_effects([(&sky, Mat4::IDENTITY)]);
        assert!(plain == sample(&mut v, &camera, 2., false));
        v.projection = Projection::CameraOrthographic { height_m: 64. };
        let start = sample(&mut v, &camera, 0., false);
        let wind = sample(&mut v, &camera, 2., false);
        let replay = sample(&mut v, &camera, 0., false);
        assert!(start == replay);
        v.last_view = None;
        assert!(wind == sample(&mut v, &camera, 2., true));
        // A horizontal pan by eight metres should reveal the next eight
        // columns of the same cloud field, not slide the entire background.
        let moved = OrbitCamera {
            target: camera.target + Vec3::X * 8.,
            ..camera
        };
        let pan = sample(&mut v, &moved, 0., false);
        let different = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(p, q)| p[0].abs_diff(q[0]) > 2)
                .count()
        };
        let aligned: usize = start
            .chunks_exact(256)
            .zip(pan.chunks_exact(256))
            .map(|(a, b)| different(&a[32..], &b[..224]))
            .sum();
        let motion = different(&start, &wind);
        let parallax = different(&start, &pan);
        eprintln!("Ortho clouds, wind={motion}, pan={parallax}, aligned={aligned}");
        assert!(motion > 100 && parallax > 100 && aligned < 16);
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter; optionally set RUST3D_CLOUD_CAPTURE to a PNG path"]
    fn curved_cloud_shell_has_no_horizontal_gap() {
        use crate::project::{CloudSettings, SceneActor};
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.outdoor = true;
        viewport.show_grid = false;
        viewport.fov_deg = 5.;
        let camera = OrbitCamera {
            target: Vec3::new(0., 135., -15.),
            distance: 20.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let mut settings = CloudSettings {
            coverage: 1.,
            wind_speed: 0.,
            opacity: 0.,
            ..CloudSettings::default()
        };
        let clear = SceneActor::VolumetricCloud(settings);
        viewport.set_scene_effects([(&clear, Mat4::IDENTITY)]);
        viewport.draw([64, 64], &camera, &[]);
        let clear = read64(&state, &viewport);

        viewport.apply_editor_show_flags(true, true, true, 5, 5);
        viewport.draw([64, 64], &camera, &[]);
        assert_eq!(clear, read64(&state, &viewport), "Cinematic sampling must not recolor clear sky");
        settings.opacity = 0.9;
        let cloud = SceneActor::VolumetricCloud(settings);
        viewport.set_scene_effects([(&cloud, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(true, true, true, 1, 5);
        viewport.draw([64, 64], &camera, &[]);
        let cloudy = read64(&state, &viewport);
        viewport.apply_editor_show_flags(true, true, true, 5, 5);
        viewport.draw([64, 64], &camera, &[]);
        let cinematic = read64(&state, &viewport);
        assert!(cloudy.chunks_exact(4).zip(cinematic.chunks_exact(4))
            .filter(|(a,b)| a[0].abs_diff(b[0]) > 2).count() > 40,
            "Cinematic cloud integration must affect the rendered volume");
        for y in [31, 32] {
            // These rays are within 0.001 of horizontal. The old plane
            // implementation skipped them entirely, leaving a gap.
            let row = y * 64 * 4;
            let end = row + 64 * 4;
            let cloud_pixels = cloudy[row..end]
                .chunks_exact(4)
                .zip(clear[row..end].chunks_exact(4))
                .filter(|(a, b)| a[0].abs_diff(b[0]) > 8)
                .count();
            assert!(cloud_pixels > 16, "missing clouds in horizon row {y}");
        }

        if let Some(path) = std::env::var_os("RUST3D_CLOUD_CAPTURE") {
            let cloud = SceneActor::VolumetricCloud(CloudSettings::default());
            viewport.set_scene_effects([(&cloud, Mat4::IDENTITY)]);
            viewport.apply_editor_show_flags(true, true, true, 5, 5);
            viewport.fov_deg = 65.;
            let camera = OrbitCamera {
                target: Vec3::new(0., 8., -15.),
                ..camera
            };
            let terrain =
                crate::landscape::Terrain::new(crate::landscape::TerrainRecord::flat()).unwrap();
            let mesh = viewport.upload_landscape(&terrain.mesh(), false);
            let size = [960, 540];
            viewport.draw(
                size,
                &camera,
                &[Instance {
                    mesh: &mesh,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            let mut rgba = Vec::new();
            viewport.read_rgba(size, &mut None, &mut rgba).unwrap();
            image::save_buffer(path, &rgba, size[0], size[1], image::ColorType::Rgba8).unwrap();
        }
    }


    #[test]
    #[ignore = "requires a native wgpu adapter; optional RUST3D_CLOUD_QA output directory"]
    fn default_cloud_self_shadow_adds_depth_without_darkening_clear_sky() -> anyhow::Result<()> {
        use crate::project::{CloudSettings, LightSettings, SceneActor};

        let state = gpu_fixture();
        let shader = include_str!("shaders/viewport.wgsl");
        let without_self_shadow = shader.replace(
            "if (!panorama || authored_sun) && (fx_tier == 0u || fx_tier >= 3u) && toward_sun.y > -0.08 {",
            "if false {",
        );
        assert_ne!(shader, without_self_shadow, "missing cloud light-ray test switch");
        let mut flat = Viewport::with_scene_shader(&state, false, &without_self_shadow);
        let mut lit = Viewport::new_capture(&state);
        let sun = SceneActor::DirectionalLight(LightSettings {
            atmosphere_sun: true,
            intensity: 2.15,
            color: [1.; 3],
            range: 10.,
            cone_deg: 45.,
            width: 5.,
            height: 3.,
            live_shadows: None,
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let sun_transform = Mat4::from_quat(glam::Quat::from_rotation_arc(
            Vec3::Z,
            Vec3::new(-0.58, 0.53, -0.62).normalize(),
        ));
        let camera = OrbitCamera {
            target: Vec3::new(0., 40., -80.),
            distance: 20.,
            yaw: 0.,
            pitch: 0.18,
            roll: 0.,
        };
        let size = [960, 540];
        let draw = |v: &mut Viewport, opacity| -> anyhow::Result<Vec<u8>> {
            let clouds = SceneActor::VolumetricCloud(CloudSettings {
                opacity,
                wind_speed: 0.,
                ..Default::default()
            });
            v.outdoor = true;
            v.show_grid = false;
            v.fov_deg = 66.;
            v.exposure_ev = -0.4;
            v.set_scene_effects([(&clouds, Mat4::IDENTITY), (&sun, sun_transform)]);
            v.render(size, &camera, &[]);
            let mut pixels = Vec::new();
            v.read_rgba(size, &mut None, &mut pixels)?;
            Ok(pixels)
        };

        let clear = draw(&mut lit, 0.)?;
        assert_eq!(clear, draw(&mut flat, 0.)?, "cloud shadow changed clear sky");
        let before = draw(&mut flat, 0.9)?;
        let after = draw(&mut lit, 0.9)?;
        let mut shaded = 0;
        let mut clear_pixels = 0;
        for ((a, b), sky) in before.chunks_exact(4).zip(after.chunks_exact(4))
            .zip(clear.chunks_exact(4))
        {
            if a == sky && b == sky {
                clear_pixels += 1;
            }
            if b[1].saturating_add(8) < a[1] {
                shaded += 1;
            }
        }
        eprintln!("Cloud self-shadow: {shaded} shaded pixels, {clear_pixels} unchanged sky pixels");
        assert!(shaded > 4_000, "cloud depth effect was too small");
        assert!(clear_pixels > 4_000, "test frame did not include enough clear sky");
        assert_eq!(after, draw(&mut lit, 0.9)?, "identical camera and time must be stable");

        if let Some(folder) = std::env::var_os("RUST3D_CLOUD_QA").map(std::path::PathBuf::from) {
            std::fs::create_dir_all(&folder)?;
            for (name, pixels) in [("before", &before), ("after", &after)] {
                image::save_buffer(
                    folder.join(format!("{name}.png")), pixels, size[0], size[1], image::ColorType::Rgba8,
                )?;
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn authored_sun_color_and_intensity_change_cloud_lighting() {
        use crate::project::{CloudSettings, LightSettings, SceneActor};
        let state = gpu_fixture();
        let mut viewport = Viewport::new_capture(&state);
        viewport.outdoor = true;
        viewport.show_grid = false;
        viewport.exposure_ev = -1.;
        let camera = OrbitCamera {
            target: Vec3::new(0., 35., -90.),
            distance: 100.,
            yaw: 0.,
            pitch: 0.17,
            roll: 0.,
        };
        let clouds = SceneActor::VolumetricCloud(CloudSettings {
            coverage: 1.,
            opacity: 1.,
            wind_speed: 0.,
            ..Default::default()
        });
        let transform = |elev: f32| {
            let toward = Vec3::new(0., elev, -1.).normalize();
            Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, toward))
        };
        let draw = |v: &mut Viewport, color, intensity, elev, enabled| {
            let sun = SceneActor::DirectionalLight(LightSettings {
                color,
                intensity,
                atmosphere_sun: enabled,
                range: 10.,
                cone_deg: 45.,
                width: 5.,
                height: 3.,
                live_shadows: None,
                shadow_source_size: None,
                contact_shadow_length: None,
                temperature_kelvin: None,
                spot_inner_cone_deg: None,
                inverse_square_falloff: false,
            });
            v.set_scene_effects([(&clouds, Mat4::IDENTITY), (&sun, transform(elev))]);
            v.render([64, 64], &camera, &[]);
            read64(&state, v)
        };
        let red = draw(&mut viewport, [1., 0.15, 0.1], 2.15, 0.6, true);
        let blue = draw(&mut viewport, [0.1, 0.15, 1.], 2.15, 0.6, true);
        let dark = draw(&mut viewport, [1., 0.15, 0.1], 0., 0.6, true);
        let differing = red.chunks_exact(4).zip(blue.chunks_exact(4)).zip(dark.chunks_exact(4))
            .filter(|((warm, cool), off)| warm[0] > cool[0].saturating_add(15)
                && cool[2] > warm[2].saturating_add(15) && warm[0] > off[0].saturating_add(15))
            .count();
        assert!(differing > 100, "{differing} cloud pixels respond to authored sun color and power");
        let sunset = draw(&mut viewport, [1.; 3], 2.15, 0.045, true);
        let noon = draw(&mut viewport, [1.; 3], 2.15, 0.65, true);
        let warmth = |pixels: &[u8]| pixels.chunks_exact(4)
            .map(|c| i64::from(c[0]) - i64::from(c[2])).sum::<i64>();
        assert!(warmth(&sunset) > warmth(&noon), "low sun must warm the cloud layer");
        let after_sunset = draw(&mut viewport, [1.; 3], 2.15, -0.075, true);
        let after_sunset_off = draw(&mut viewport, [1.; 3], 0., -0.075, true);
        assert_eq!(after_sunset, after_sunset_off, "a sun below the horizon must not illuminate clouds");
        let fallback = draw(&mut viewport, [1.; 3], 2.15, 0.6, false);
        assert_eq!(draw(&mut viewport, [0.1, 0.15, 1.], 0., 0.6, false), fallback,
            "ordinary directional lights must not recolor clouds");
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn cloud_wind_and_flat_terrain_horizon_match_sky() {
        use crate::project::{CloudSettings, SceneActor};
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.outdoor = true;
        viewport.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::new(0., 8., -15.),
            distance: 20.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let mut settings = CloudSettings {
            coverage: 0.72,
            wind_speed: 24.,
            ..CloudSettings::default()
        };
        let cloud = SceneActor::VolumetricCloud(settings);
        viewport.set_scene_effects([(&cloud, Mat4::IDENTITY)]);
        viewport.draw([64, 64], &camera, &[]);
        let first = read64(&state, &viewport);
        viewport.cloud_time = 4.;
        viewport.draw([64, 64], &camera, &[]);
        let moved = read64(&state, &viewport);
        assert!(
            first
                .chunks_exact(4)
                .zip(moved.chunks_exact(4))
                .filter(|(a, b)| a[0].abs_diff(b[0]) > 12)
                .count()
                > 60
        );
        viewport.cloud_time = 0.;
        viewport.draw([64, 64], &camera, &[]);
        assert_eq!(
            first,
            read64(&state, &viewport),
            "seeking back must reproduce the same clouds"
        );

        settings.wind_speed = 0.;
        let cloud = SceneActor::VolumetricCloud(settings);
        viewport.set_scene_effects([(&cloud, Mat4::IDENTITY)]);
        viewport.cloud_time = 7.;
        viewport.draw([64, 64], &camera, &[]);
        assert_eq!(
            first,
            read64(&state, &viewport),
            "zero wind must freeze the layer"
        );

        viewport.set_scene_effects([]);
        viewport.fov_deg = 13.7;
        viewport.draw([64, 64], &camera, &[]);
        let sky = read64(&state, &viewport);
        let terrain =
            crate::landscape::Terrain::new(crate::landscape::TerrainRecord::flat()).unwrap();
        let mesh = viewport.upload_landscape(&terrain.mesh(), false);
        viewport.draw(
            [64, 64],
            &camera,
            &[Instance {
                mesh: &mesh,
                transform: Mat4::IDENTITY,
                selected: true,
            }],
        );
        let land = read64(&state, &viewport);
        let mut rim = 0;
        let mut near = 0;
        for y in 0..64 {
            let ndc_y = 1. - (y as f32 + 0.5) / 32.;
            let (eye, d) = camera.ray_for(1., glam::Vec2::new(0., ndc_y), viewport.view_config());
            if d.y >= 0. {
                continue;
            }
            let z = (eye - d * (eye.y / d.y)).z.abs();
            let k = (y * 64 + 32) * 4;
            let diff = (0..3)
                .map(|c| land[k + c].abs_diff(sky[k + c]))
                .max()
                .unwrap();
            if (139. ..148.).contains(&z) {
                rim += 1;
                assert!(
                    diff <= 9,
                    "flat terrain rim differs from sky by {diff} at {z}"
                );
            }
            if z < 95. && diff > 15 {
                near += 1;
            }
        }
        assert!(
            rim > 0 && near > 0,
            "test must see both the horizon and foreground (rim {rim}, near {near})"
        );
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn local_fill_does_not_replace_outdoor_sky_or_ambient() {
        use crate::project::{Project, SceneActor, SceneActorKind};
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.outdoor = true;
        viewport.show_grid = false;
        let camera = OrbitCamera::outdoor();
        let terrain = viewport.upload_landscape(&crate::landscape::terrain(), false);
        let mesh = crate::import::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/import/material-panels.glb")
                .as_path(),
        )
        .unwrap();
        let material = viewport.upload(&mesh);
        let actors = [
            Instance {
                mesh: &terrain,
                transform: Mat4::IDENTITY,
                selected: false,
            },
            Instance {
                mesh: &material,
                transform: Mat4::from_translation(camera.target)
                    * Mat4::from_scale(Vec3::splat(6.)),
                selected: false,
            },
        ];
        viewport.draw([64, 64], &camera, &actors);
        let baseline = read64(&state, &viewport);
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::open(dir.path()).unwrap();
        let light = project
            .place_scene_actor(SceneActorKind::PointLight, Vec3::ZERO)
            .unwrap();
        let point = project.actors[light].scene.unwrap();
        viewport.set_scene_effects([(&point, Mat4::from_translation(Vec3::splat(10_000.)))]);
        viewport.draw([64, 64], &camera, &actors);
        assert_eq!(
            baseline,
            read64(&state, &viewport),
            "an out-of-range point light must not change bare landscape illumination"
        );
        let sun = project
            .place_scene_actor(SceneActorKind::DirectionalLight, Vec3::ZERO)
            .unwrap();
        let SceneActor::DirectionalLight(mut light) = project.actors[sun].scene.unwrap() else {
            unreachable!()
        };
        light.atmosphere_sun = true;
        let sun = SceneActor::DirectionalLight(light);
        viewport.set_scene_effects(
            (0..MAX_PREVIEW_LIGHTS)
                .map(|_| (&point, Mat4::IDENTITY))
                .chain([(&sun, Mat4::IDENTITY)]),
        );
        assert_eq!(
            viewport.scene_effects.control[0] as usize,
            MAX_PREVIEW_LIGHTS
        );
        assert_eq!(
            viewport.scene_effects.sun[3], 1.,
            "the direct light limit must not erase the sky sun"
        );
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn viewport_diagnostics_use_mesh_and_material_data() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.show_grid = false;
        let source = crate::import::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/import/material-panels.glb")
                .as_path(),
        )
        .unwrap();
        let mesh = viewport.upload(&source);
        let camera = OrbitCamera {
            target: Vec3::new(0., 0., 0.),
            yaw: 0.,
            pitch: 0.,
            distance: 4.5,
            roll: 0.,
        };
        let actors = [Instance {
            mesh: &mesh,
            transform: Mat4::IDENTITY,
            selected: false,
        }];
        let render = |v: &mut Viewport, mode| {
            v.set_view_mode(mode);
            v.draw([64, 64], &camera, &actors);
            read64(&state, v)
        };
        let lit = render(&mut viewport, ViewMode::Lit);
        let unlit = render(&mut viewport, ViewMode::Unlit);
        let wire = render(&mut viewport, ViewMode::Wireframe);
        let normals = render(&mut viewport, ViewMode::WorldNormal);
        let roughness = render(&mut viewport, ViewMode::Roughness);
        assert_ne!(lit, unlit);
        assert_ne!(wire, unlit);
        assert_ne!(normals, roughness);
        assert!(
            wire.chunks_exact(4).filter(|p| p[2] > 165).count() > 3,
            "wireframe must draw triangle edges"
        );
        assert!(
            normals.chunks_exact(4).any(|p| p[2] > 228),
            "front-facing normals should show blue"
        );
        assert_eq!(lit, render(&mut viewport, ViewMode::Lit));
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
    #[ignore = "native GPU: cutout coverage inside an MSAA triangle"]
    fn msaa_mask_tracks_subpixel_edge() -> anyhow::Result<()> {
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let mut v = Viewport::new_capture(&state);
        anyhow::ensure!(v.hardware_msaa_supported(), "4x MSAA required");
        v.show_grid = false;
        v.screen_ambient_occlusion = false;
        v.temporal_aa = false;
        v.fov_deg = 90.;
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut m = crate::import::load(&asset)?.materials[0].clone();
        m.unlit = true;
        m.base_color = [1.; 4];
        m.alpha_blend = false;
        m.alpha_cutoff = Some(0.5);
        m.emissive = [0.; 3];
        m.emissive_texture = None;
        m.base_color_texture = Some(TextureMap {
            image: std::sync::Arc::new(ImportedImage {
                name: "vertical mask edge".into(), width: 2, height: 1,
                rgba: vec![255, 255, 255, 0, 255, 255, 255, 255],
            }),
            tex_coord: 0, uv_transform: glam::Affine2::IDENTITY,
            wrap_u: Wrap::Clamp, wrap_v: Wrap::Clamp,
            min_linear: true, mag_linear: true, mip_linear: Some(true),
        });
        // One oversized triangle, so raster edges never cross the probe.
        // At distance 2 and 90 degrees FOV one pixel is 1/16 world unit.
        let gpu = v.upload(&Mesh {
            vertices: [[-3., -3., 0.], [9., -3., 0.], [-3., 9., 0.]]
                .map(|position| Vertex { position, normal: [0., 0., 1.], color: [1.; 3] }).to_vec(),
            uvs: [[-1., 0.], [5., 0.], [-1., 1.]]
                .map(|base| TexCoords { base, ..Default::default() }).to_vec(),
            primitives: vec![Primitive { first: 0, count: 3, material: 0 }],
            materials: vec![m],
            ..Mesh::default()
        });
        let mut staging = None;
        let mut bytes = Vec::new();
        for unlit in [true, false] {
            v.unlit = unlit;
            let mut reference = Vec::new();
            for msaa in [false, true, false] {
                v.msaa4 = msaa;
                let mut samples = Vec::new();
                for step in 0..=4 {
                    let camera = OrbitCamera {
                        target: Vec3::X * (step as f32 * 0.25 - 1.) / 16.,
                        distance: 2., yaw: 0., pitch: 0., roll: 0.,
                    };
                    v.render([64, 64], &camera, &[Instance {
                        mesh: &gpu, transform: Mat4::IDENTITY, selected: false,
                    }]);
                    bytes.clear();
                    v.read_linear_rgba([64, 64], &mut staging, &mut bytes)?;
                    let red = |x: usize| {
                        let i = (32 * 64 + x) * 8;
                        crate::exr::f16_to_f32(u16::from_le_bytes([bytes[i], bytes[i + 1]]))
                    };
                    assert!(red(42) - red(22) > 0.1);
                    let value = (red(32) - red(22)) / (red(42) - red(22));
                    samples.push(value);
                    if msaa {
                        assert!((value - step as f32 * 0.25).abs() < 0.02, "{samples:?}");
                    } else {
                        assert!(value < 0.02 || value > 0.98, "{samples:?}");
                    }
                }
                eprintln!("MSAA={msaa} unlit={unlit} coverage={samples:?}");
                if !msaa {
                    if !reference.is_empty() { assert_eq!(samples, reference); }
                    reference = samples;
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "native GPU: dense minified cutouts and directional shadows"]
    fn dense_mask_motion_and_cast_shadow() -> anyhow::Result<()> {
        check_mask_motion(&[(1, 2), (2, 2), (3, 2), (3, 4), (5, 4)], 0.6)
    }

    #[test]
    #[ignore = "native GPU: sparse minified cutouts and directional shadows"]
    fn sparse_mask_motion_and_cast_shadow() -> anyhow::Result<()> {
        check_mask_motion(&[(1, 4), (1, 8)], 0.6)
    }

    #[test]
    #[ignore = "native GPU: sparse cutouts at default and nearby thresholds"]
    fn sparse_mask_cutoff_sweep() -> anyhow::Result<()> {
        for cutoff in [0.4, 0.5, 0.51] {
            check_mask_motion(&[(1, 4), (1, 8)], cutoff)?;
        }
        Ok(())
    }

    fn check_mask_motion(patterns: &[(usize, usize)], cutoff: f32) -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Cutout mask adapter {:?}", state.adapter.get_info());
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.screen_ambient_occlusion = false;
        v.temporal_aa = false;
        v.fov_deg = 42.;
        let plane = |r: f32| Mesh {
            vertices: [
                [-r, -r, 0.],
                [r, -r, 0.],
                [r, r, 0.],
                [-r, -r, 0.],
                [r, r, 0.],
                [-r, r, 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [1.; 3],
            })
            .collect(),
            ..Mesh::default()
        };
        let receiver = v.upload(&plane(5.));
        let solid = v.upload(&plane(1.));
        let asset =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mat = crate::import::load(&asset)?.materials[0].clone();
        mat.base_color = [1.; 4];
        mat.alpha_cutoff = Some(cutoff);
        mat.alpha_blend = false;
        mat.unlit = true;
        mat.emissive = [0.; 3];
        mat.emissive_texture = None;
        let mut card = plane(1.);
        card.uvs = [[0., 0.], [1., 0.], [1., 1.], [0., 0.], [1., 1.], [0., 1.]]
            .into_iter()
            .map(|base| TexCoords {
                base,
                ..Default::default()
            })
            .collect();
        card.primitives = vec![Primitive {
            first: 0,
            count: 6,
            material: 0,
        }];
        card.materials = vec![mat];
        let sun = Vec3::new(0.74, 0.26, 0.62).normalize();
        let light = SceneActor::DirectionalLight(LightSettings {
            color: [1.; 3],
            intensity: 1.2,
            range: 25.,
            cone_deg: 45.,
            width: 1.,
            height: 1.,
            atmosphere_sun: false,
            live_shadows: Some(true),
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, sun));
        v.set_scene_effects([(&light, pose)]);
        v.apply_shadow_tier(4);
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        // For shadow measurements the caster is outside the measured
        // patch and its shadow covers it. Use open and solid controls.
        let mut staging = None;
        let mut draw = |view: &mut Viewport,
                        camera: &OrbitCamera,
                        mesh: &GpuMesh,
                        offset: Vec3,
                        cast: bool|
         -> anyhow::Result<Vec<f32>> {
            let draws = [
                Instance {
                    mesh: &receiver,
                    transform: Mat4::IDENTITY,
                    selected: false,
                },
                Instance {
                    mesh,
                    transform: Mat4::from_translation(offset),
                    selected: false,
                },
            ];
            view.render([64, 64], camera, &draws[usize::from(!cast)..]);
            let mut data = vec![];
            view.read_linear_rgba([64, 64], &mut staging, &mut data)?;
            Ok((20..44)
                .flat_map(|y| (20..44).map(move |x| (64 * y + x) * 8))
                .map(|i| crate::exr::f16_to_f32(u16::from_le_bytes([data[i], data[i + 1]])))
                .collect())
        };
        let legacy = std::env::var_os("RUST3D_INDEPENDENT_MASK_TIES").is_some();
        for &(population, period) in patterns {
            let mut bytes = Vec::with_capacity(512 * 512 * 4);
            for y in 0..512 {
                for x in 0..512 {
                    let filled = x % period + period * (y % 2) < population;
                    bytes.extend([0, 240, 0, if filled { 255 } else { 0 }]);
                }
            }
            card.materials[0].base_color_texture = Some(TextureMap {
                image: std::sync::Arc::new(ImportedImage {
                    name: "dense leaf mask".into(),
                    width: 512,
                    height: 512,
                    rgba: bytes,
                }),
                tex_coord: 0,
                uv_transform: glam::Affine2::IDENTITY,
                wrap_u: Wrap::Clamp,
                wrap_v: Wrap::Clamp,
                min_linear: true,
                mag_linear: true,
                mip_linear: Some(true),
            });
            let leaves = v.upload(&card);
            for (distance, tier) in [(4., 4), (5.4, 5)] {
                v.apply_shadow_tier(tier);
                let camera = OrbitCamera { distance, ..camera };
                let lit = draw(&mut v, &camera, &solid, Vec3::X * 12., true)?;
                let dark = draw(&mut v, &camera, &solid, sun * 3., true)?;
                assert!(lit.iter().zip(&dark).all(|(a, b)| a - b > 0.1));
                for cast in [false, true] {
                    let mut last: Vec<f32> = Vec::new();
                    let mut motion = 0.;
                    let mut means = vec![];
                    for frame in 0..16 {
                        let p = Vec3::new(0.009, 0.004, 0.) * (frame as f32 - 7.5);
                        let pixels = draw(
                            &mut v,
                            &camera,
                            &leaves,
                            if cast { sun * 3. + p } else { p },
                            cast,
                        )?;
                        let coverage: Vec<f32> = pixels
                            .iter()
                            .enumerate()
                            .map(|(i, &x)| {
                                if cast {
                                    ((lit[i] - x) / (lit[i] - dark[i])).clamp(0., 1.)
                                } else {
                                    f32::from(x < 0.001)
                                }
                            })
                            .collect();
                        means.push(coverage.iter().sum::<f32>() / coverage.len() as f32);
                        motion += coverage
                            .iter()
                            .zip(&last)
                            .map(|(a, b)| (a - b).abs())
                            .sum::<f32>()
                            / coverage.len() as f32;
                        last = coverage;
                    }
                    let mean = means.iter().sum::<f32>() / 16.;
                    let spread = (means.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / 16.).sqrt();
                    let total = 2 * period;
                    let expected = population as f32 / total as f32;
                    eprintln!("Cutout {population}/{total} threshold={cutoff} tier={tier} cast={cast} mean={mean:.5} stdev={spread:.5} motion={:.5}",motion/15.);
                    if !legacy {
                        // An 8 percentage point tolerance alone would allow
                        // a 1/16 mask to disappear entirely.
                        let tolerance = (0.6 * expected).min(0.08);
                        assert!(
                            (mean - expected).abs() < tolerance,
                            "cutout or shadow lost its authored density"
                        );
                        assert!(spread < 0.04, "coverage changed abruptly");
                        assert!(motion / 15. < 0.12, "excessive temporal variation");
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a real wgpu adapter; compares native alpha-cutout sampling"]
    fn masked_mips_reduce_cutout_coverage_jitter() {
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let mut material = crate::import::load(&asset).unwrap().materials[0].clone();
        material.base_color = [1.; 4];
        material.alpha_cutoff = Some(0.6);
        material.alpha_blend = false;
        material.unlit = true;
        material.emissive = [0.; 3];
        let mut bytes = Vec::with_capacity(512 * 512 * 4);
        for y in 0..512 {
            for x in 0..512 {
                let population = [0, 1, 2, 3][(x / 64 + y / 64) % 4];
                let active = (x % 2 + 2 * (y % 2)) < population;
                bytes.extend([25, 230, 12, if active { 255 } else { 0 }]);
            }
        }
        material.base_color_texture = Some(TextureMap {
            image: std::sync::Arc::new(ImportedImage {
                name: "native foliage cutout fixture".into(), width: 512, height: 512, rgba: bytes,
            }),
            tex_coord: 0,
            uv_transform: glam::Affine2::IDENTITY, wrap_u: Wrap::Clamp, wrap_v: Wrap::Clamp,
            min_linear: true, mag_linear: true, mip_linear: None,
        });
        let mut mesh = Mesh {
            vertices: [
                [-2., -2., 0.], [2., -2., 0.], [2., 2., 0.],
                [-2., -2., 0.], [2., 2., 0.], [-2., 2., 0.],
            ].into_iter().map(|position| Vertex {
                position, normal: [0., 0., 1.], color: [1.; 3],
            }).collect(),
            uvs: [[0.,0.],[1.,0.],[1.,1.],[0.,0.],[1.,1.],[0.,1.]].into_iter()
                .map(|base| TexCoords { base, ..Default::default() }).collect(),
            primitives: vec![Primitive { first: 0, count: 6, material: 0 }],
            materials: vec![material],
            ..Mesh::default()
        };
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        let adapter = state.adapter.get_info();
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        let old = viewport.upload(&mesh);
        mesh.materials[0].base_color_texture.as_mut().unwrap().mip_linear = Some(true);
        let new = viewport.upload(&mesh);
        let mut camera = OrbitCamera { target: Vec3::ZERO, distance: 10., yaw: 0., pitch: 0., roll: 0., };
        let mut counts = [Vec::new(), Vec::new()];
        let mut previous = [Vec::<bool>::new(), Vec::<bool>::new()];
        let mut flips = [0usize; 2];
        for i in 0..16 {
            camera.target.x = (i as f32 - 7.5) * 0.018;
            for (slot, (bin, mesh)) in counts.iter_mut().zip([&old, &new]).enumerate() {
                viewport.render([64,64], &camera, &[Instance {
                    mesh, transform: Mat4::IDENTITY, selected: false
                }]);
                let pixels = read64(&state, &viewport);
                let read = |idx: usize| {
                    let p = &pixels[idx * 4..idx * 4 + 4];
                    p[1] > 180 && p[0] < 55 && p[2] < 55
                };
                bin.push((0..4096).filter(|&i| read(i)).count());
                let roi: Vec<_> = (22..42).flat_map(|y| (22..42).map(move |x| 64 * y + x))
                    .map(read).collect();
                flips[slot] += roi.iter().zip(&previous[slot]).filter(|(a, b)| a != b).count();
                previous[slot] = roi;
            }
        }
        let stats = |x: &[usize]| {
            let mean = x.iter().sum::<usize>() as f64 / x.len() as f64;
            let deviation = (x.iter().map(|&n| (n as f64 - mean).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
            (mean, deviation)
        };
        let (old_mean, old_std) = stats(&counts[0]);
        let (new_mean, new_std) = stats(&counts[1]);
        eprintln!("{} {:?}: visible pixels mean/stdev before={old_mean:.2}/{old_std:.2}, after={new_mean:.2}/{new_std:.2}. {:?}", adapter.name, adapter.backend, counts);
        assert!(new_mean > 60., "the small cutouts disappeared");
        eprintln!("Interior temporal pixel changes: before={}, after={}", flips[0], flips[1]);
        assert!(flips[1] < flips[0] * 3 / 4, "screen mask is still shimmering");
        assert!((new_mean - old_mean).abs() < old_mean * 0.22, "mask density changed too much");

        // A vertical or horizontal cutout can be stored reversed if the
        // UVs are reversed too. Both representations must render the same
        // moving ribs at mip 1, not shift by half a source texel.
        viewport.fov_deg = 45.;
        for axis in 0..2 {
            let upload = |v: &mut Viewport, reversed: bool| {
                let mut card = mesh.clone();
                let map = card.materials[0].base_color_texture.as_mut().unwrap();
                let mut rgba = Vec::with_capacity(65 * 65 * 4);
                for y in 0..65 {
                    for x in 0..65 {
                        let s = [x, y][axis];
                        let k = if reversed { 64 - s } else { s };
                        let color = if !(4..=60).contains(&k) {
                            [255, 0, 255, 0]
                        } else if k % 5 == 0 {
                            [220, 200, 50, 255]
                        } else {
                            [25, 85, 12, 255]
                        };
                        rgba.extend_from_slice(&color);
                    }
                }
                map.image = std::sync::Arc::new(ImportedImage {
                    name: "odd cutout".into(), width: 65, height: 65, rgba,
                });
                map.mip_linear = Some(false);
                if reversed {
                    for uv in &mut card.uvs { uv.base[axis] = 1. - uv.base[axis]; }
                }
                v.upload(&card)
            };
            let pair = [upload(&mut viewport, false), upload(&mut viewport, true)];
            let mut delta = 0u64;
            let mut span = 0;
            for frame in 0..16 {
                camera.target = Vec3::ZERO;
                camera.target[axis] = (frame as f32 - 7.5) * 0.018;
                let [a,b] = pair.each_ref().map(|m| {
                    viewport.render([64,64], &camera, &[Instance {
                        mesh: m, transform: Mat4::IDENTITY, selected: false,
                    }]);
                    read64(&state, &viewport)
                });
                for y in 22..42 {
                    for x in 22..42 {
                        let i = (y * 64 + x) * 4;
                        span = span.max(a[i].abs_diff(a[i+1]));
                        delta += u64::from(a[i].abs_diff(b[i]));
                    }
                }
            }
            eprintln!("Odd cutout axis {axis}: reversed UV absolute red delta {delta}, contrast {span}");
            assert!(span > 20, "fixture needs visible detail");
            assert!(delta <= 16 * 400, "odd mip spatial bias exceeded one code on average");
        }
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
            roll: 0.,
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
    fn emissive_ao_and_sorted_translucency_reach_the_gpu() {
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb");
        let source = crate::import::load(&asset).unwrap();
        let state = gpu_fixture();
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let plane = |rgba, unlit, alpha_blend| {
            let mut material = source.materials[0].clone();
            material.base_color = rgba;
            material.base_color_texture = None;
            material.normal_texture = None;
            material.metal_rough_texture = None;
            material.metallic = 0.;
            material.roughness = 1.;
            material.alpha_cutoff = None;
            material.alpha_blend = alpha_blend;
            material.unlit = unlit;
            let vertices = [
                [-2., -2., 0.],
                [2., -2., 0.],
                [2., 2., 0.],
                [-2., -2., 0.],
                [2., 2., 0.],
                [-2., 2., 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [1.; 3],
            })
            .collect();
            Mesh {
                vertices,
                materials: vec![material],
                uvs: vec![TexCoords::default(); 6],
                primitives: vec![Primitive {
                    first: 0,
                    count: 6,
                    material: 0,
                }],
                ..Mesh::default()
            }
        };
        let pick = |viewport: &mut Viewport, layers: &[(&GpuMesh, f32)]| {
            let draws: Vec<_> = layers
                .iter()
                .map(|(mesh, z)| Instance {
                    mesh,
                    transform: Mat4::from_translation(Vec3::Z * *z),
                    selected: false,
                })
                .collect();
            viewport.render([64, 64], &camera, &draws);
            let pixels = read64(&state, viewport);
            let offset = (32 * 64 + 32) * 4;
            [pixels[offset], pixels[offset + 1], pixels[offset + 2]]
        };
        let base = viewport.upload(&plane([0., 0., 1., 1.], true, false));
        let red = viewport.upload(&plane([1., 0., 0., 0.5], true, true));
        let green = viewport.upload(&plane([0., 1., 0., 0.5], true, true));
        let layered = pick(&mut viewport, &[(&red, 1.), (&green, 0.5), (&base, 0.)]);
        assert!(
            layered[0] > layered[1] && layered[1].abs_diff(layered[2]) < 4,
            "{layered:?}"
        );
        assert_eq!(
            layered,
            pick(&mut viewport, &[(&base, 0.), (&green, 0.5), (&red, 1.)])
        );
        assert_eq!(pick(&mut viewport, &[(&base, 2.), (&red, 0.)]), [0, 0, 255]);

        let mut glowing = plane([0., 0., 0., 1.], false, false);
        glowing.materials[0].emissive = [0.0, 0.65, 0.0];
        let glow = viewport.upload(&glowing);
        let p = pick(&mut viewport, &[(&glow, 0.)]);
        assert!(p[1] > 190 && p[0] < 20 && p[2] < 20, "{p:?}");

        let mut material = plane([0.7, 0.7, 0.7, 1.], false, false);
        let plain = viewport.upload(&material);
        let co = &mut material.materials[0];
        co.occlusion_strength = 1.;
        co.occlusion_texture = Some(TextureMap {
            image: std::sync::Arc::new(ImportedImage {
                name: "black".into(),
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
            }),
            tex_coord: 0,
            uv_transform: glam::Affine2::IDENTITY,
            wrap_u: Wrap::Clamp,
            wrap_v: Wrap::Clamp,
            min_linear: false,
            mip_linear: None,
            mag_linear: false,
        });
        let with_ao = viewport.upload(&material);
        let p = pick(&mut viewport, &[(&plain, 0.)]);
        let q = pick(&mut viewport, &[(&with_ao, 0.)]);
        assert!(q[0] > 30 && p[0] > q[0] + 15, "{p:?} -> {q:?}");
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn focus_blur_keeps_the_focal_plane_sharp() {
        let state = gpu_fixture();
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.unlit = true;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let mesh = v.upload(&Mesh {
            vertices: [
                [-2., -2., 0.],
                [0., -2., 0.],
                [0., 2., 0.],
                [-2., -2., 0.],
                [0., 2., 0.],
                [-2., 2., 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [1., 0., 0.],
            })
            .collect(),
            ..Mesh::default()
        });
        let sample = |v: &mut Viewport, focus_blur| {
            v.focus_blur = focus_blur;
            v.render(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &mesh,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            read64(&state, v)[(32 * 64 + 30) * 4]
        };
        let sharp = sample(&mut v, None);
        let focused = sample(
            &mut v,
            Some(FocusBlur {
                focal_distance: 4.,
                normalized_radius: 0.1,
            }),
        );
        let blurred = sample(
            &mut v,
            Some(FocusBlur {
                focal_distance: 20.,
                normalized_radius: 0.1,
            }),
        );
        assert_eq!(focused, sharp);
        assert!(
            blurred < sharp.saturating_sub(5),
            "out-of-focus edge should soften: {sharp} -> {blurred}"
        );

        // At 4 m with an 8 m focus, the disc radius is exactly the lens
        // factor times the image height. The outer ray reaches the edge
        // between 1.5 and 2 px; it must not snap at the half-texel crossing.
        let edge = [1.5, 1.75, 2.0].map(|radius| {
            sample(
                &mut v,
                Some(FocusBlur {
                    focal_distance: 8.,
                    normalized_radius: radius / 64.,
                }),
            )
        });
        assert!(edge[0] > edge[1] && edge[1] > edge[2], "{edge:?}");

        // A fractional gather on the distant background must not pick
        // up the bright red foreground from either of its footprints.
        for radius in [1.75, 5.5, 12.25] {
            sample(
                &mut v,
                Some(FocusBlur {
                    focal_distance: 4.,
                    normalized_radius: radius / 64.,
                }),
            );
            let frame = read64(&state, &v);
            let red = |x: usize| frame[(32 * 64 + x) * 4];
            assert!(red(32).abs_diff(red(48)) <= 1, "foreground bleed at {radius}");
        }
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn opaque_depth_tiles_cull_only_proven_hidden_bounds() {
        let state = gpu_fixture();
        let mut v = Viewport::new(&state);
        v.show_grid = false;
        v.unlit = true;
        v.occlusion_enabled = true;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let plane = |r: f32, color| Mesh {
            vertices: [
                [-r, -r, 0.],
                [r, -r, 0.],
                [r, r, 0.],
                [-r, -r, 0.],
                [r, r, 0.],
                [-r, r, 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color,
            })
            .collect(),
            ..Mesh::default()
        };
        let front = v.upload(&plane(1.15, [0., 0., 1.]));
        let hidden = v.upload(&plane(0.16, [1., 0., 0.]));
        let cover = Mat4::from_translation(Vec3::Z);
        let behind = Instance {
            mesh: &hidden,
            transform: Mat4::IDENTITY,
            selected: false,
        };
        let draws = [
            Instance {
                mesh: &front,
                transform: cover,
                selected: false,
            },
            behind,
        ];
        v.render([64, 64], &camera, &draws);
        assert!(
            !v.occlusion.as_ref().unwrap().pending.is_some(),
            "skip readback while changing"
        );
        v.render([64, 64], &camera, &draws);
        let _ = state.device.poll(wgpu::Maintain::Wait);
        v.render([64, 64], &camera, &draws);
        let grid = v
            .occlusion
            .as_ref()
            .and_then(|o| o.grid.as_ref())
            .expect("depth tiles ready");
        assert!(grid.hides(hidden.draw_bounds.unwrap(), camera.matrix(1.)));
        assert!(!grid.hides(front.draw_bounds.unwrap(), camera.matrix(1.) * cover));
        let pixel = |v: &Viewport| {
            let bytes = read64(&state, v);
            let i = (32 * 64 + 32) * 4;
            [bytes[i], bytes[i + 1], bytes[i + 2]]
        };
        assert_eq!(pixel(&v), [0, 0, 255]);
        v.render([64, 64], &camera, &draws[1..]);
        assert!(
            v.occlusion.as_ref().unwrap().grid.is_none(),
            "removing the occluder invalidates the tiles"
        );
        assert_eq!(pixel(&v), [255, 0, 0]);
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn spatial_edge_aa_smooths_first_frame_without_softening_flat_regions() {
        let state = gpu_fixture();
        let mut view = Viewport::new_capture(&state);
        view.unlit = true;
        view.show_grid = false;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let mesh = view.upload(&Mesh {
            vertices: [[-1., -1., 0.], [1., -1., 0.], [0.13, 1., 0.]]
                .into_iter().map(|position| Vertex {
                    position, normal: [0., 0., 1.], color: [1., 1., 1.],
                }).collect(), ..Mesh::default()
        });
        let instances = [Instance {mesh: &mesh, transform: Mat4::IDENTITY, selected: false}];
        view.render([64, 64], &camera, &instances);
        let before = read64(&state, &view);
        view.display_grade.edge_aa = true;
        view.render([64, 64], &camera, &instances);
        let after = read64(&state, &view);
        let changed = before.chunks_exact(4).zip(after.chunks_exact(4))
            .filter(|(a,b)| a[0].abs_diff(b[0]) > 3).count();
        assert!((20..200).contains(&changed), "expected a narrow silhouette filter, got {changed} pixels");
        assert_eq!(&before[0..4], &after[0..4]);
        let center=(32 * 64 + 32) * 4;
        assert_eq!(&before[center..center+4], &after[center..center+4]);
        assert_eq!(view.taa_samples, 0);
        view.display_grade.edge_aa = false;
        view.display_grade.fxaa = true;
        // Effective DoF is below one pixel here: do not disable AA just because a camera enables it.
        view.focus_blur = Some(FocusBlur { focal_distance: 4., normalized_radius: 0.0001 });
        view.render([64, 64], &camera, &instances);
        let directional = read64(&state, &view);
        let changed = before.chunks_exact(4).zip(directional.chunks_exact(4))
            .filter(|(a,b)| a[0].abs_diff(b[0]) > 3).count();
        assert!((20..260).contains(&changed), "FXAA-style filter touched {changed} pixels");
        assert_eq!(&before[center..center+4], &directional[center..center+4]);
        view.display_grade.fxaa = false;
        view.render([64, 64], &camera, &instances);
        assert_eq!(before, read64(&state, &view));
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; compares rendered pixels and submitted geometry"]
    fn static_textured_sections_cull_offscreen_without_changing_pixels() {
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Textured section culling adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new_capture(&state);
        view.show_grid = false;
        view.temporal_aa = false;
        let opaque = Material {
            name: "opaque".into(), base_color: [0.85, 0.2, 0.1, 1.], metallic: 0.,
            roughness: 1., clearcoat: [0.; 2], transmission: 0., transmission_texture: None, volume: Default::default(), base_color_texture: None,
            metal_rough_texture: None, normal_texture: None, normal_scale: 1., uv_tiling: [1.; 2],
            alpha_cutoff: None, alpha_blend: false, emissive: [0.; 3], emissive_texture: None,
            occlusion_strength: 0., occlusion_texture: None, unlit: true,
        };
        let masked = Material { name: "masked".into(), base_color: [0.15, 0.9, 0.2, 1.],
            alpha_cutoff: Some(0.5), ..opaque.clone() };
        let blended = Material { name: "blended".into(), base_color: [0.1, 0.25, 1., 0.5],
            alpha_blend: true, ..opaque.clone() };
        let mut mesh = Mesh { name: "Five sections".into(), materials: vec![opaque, masked, blended],
            ..Mesh::default() };
        for (x, material) in [(0., 0), (1.8, 0), (20., 1), (32., 0), (40., 2)] {
            let first = mesh.vertices.len() as u32;
            mesh.vertices.extend([[-0.9, -1., 0.], [0.9, -1., 0.], [0., 1., 0.]]
                .into_iter().map(|p| Vertex { position: [p[0] + x, p[1], p[2]],
                    normal: [0., 0., 1.], color: [1.; 3] }));
            mesh.uvs.extend([TexCoords::default(); 3]);
            mesh.primitives.push(Primitive { first, count: 3, material });
        }
        let optimized = view.upload(&mesh);
        let mut baseline = view.upload(&mesh);
        baseline.opaque_section_bounds.clear();
        assert_eq!(optimized.opaque_section_bounds.iter().filter(|s| s.is_some()).count(), 4);
        let posed = view.upload_variant(&optimized, &mesh.vertices, "unchecked variants draw normally");
        assert!(posed.opaque_section_bounds.is_empty());
        let draw = |view: &mut Viewport, mesh: &GpuMesh, x| {
            let cam = OrbitCamera { target: Vec3::X * x, distance: 4., yaw: 0., pitch: 0., roll: 0., };
            view.render([64, 64], &cam, &[Instance { mesh, transform: Mat4::IDENTITY, selected: false }]);
            (read64(&state, view), view.work.mesh_draws, view.work.triangles)
        };
        for (x, expected) in [(0., 3), (20., 2)] {
            let (a, all_draws, all_triangles) = draw(&mut view, &baseline, x);
            let (b, culled_draws, culled_triangles) = draw(&mut view, &optimized, x);
            assert_eq!(a, b, "Culling changed pixels at camera x={x}");
            assert_eq!((all_draws, all_triangles), (5, 5));
            assert_eq!((culled_draws, culled_triangles), (expected, u64::from(expected)));
            eprintln!("Section culling x={x}: {all_draws} -> {culled_draws} draws, identical pixels.");
        }
    }

    #[test]
    #[ignore = "requires native GPU; camera and rigid history, disocclusion, cut, masking and batching"]
    fn moving_camera_taa_reprojects_static_geometry_and_rejects_changes() -> anyhow::Result<()> {
        let state=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Camera TAA adapter: {:?}",state.adapter.get_info());
        let mut view=Viewport::new(&state);
        view.show_grid=false;
        view.unlit=true;
        view.temporal_aa=true;
        view.near_clip=Some(0.05);
        view.far_clip=Some(40.);
        let size=[128,96];
        let camera=OrbitCamera{target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0.};
        let mut stripes=Mesh::default();
        for i in 0..160 {
            let x=-2.+i as f32*0.025;
            let w=x+0.025;
            let color=if i%2==0{[0.85;3]}else{[0.05;3]};
            stripes.vertices.extend([[x,-1.8,0.],[w,-1.8,0.],[w,1.8,0.],[x,-1.8,0.],[w,1.8,0.],[x,1.8,0.]]
                .map(|position|Vertex{position,normal:[0.,0.,1.],color}));
        }
        let stripes=view.upload(&stripes);
        let capture=|v:&mut Viewport,cam:&OrbitCamera,instances:&[Instance<'_>]|->anyhow::Result<Vec<u8>>{
            v.render(size,cam,instances);
            let mut buf=Vec::new();v.read_rgba(size,&mut None,&mut buf)?;Ok(buf)
        };
        let stripe_inst=[Instance{mesh:&stripes,transform:Mat4::IDENTITY,selected:false}];
        let mut metric=[0u64;2];
        for (i,moving) in [false,true].into_iter().enumerate() {
            view.reprojected_taa=moving;
            let mut frames=Vec::new();
            let mut reused=0;
            for frame in 0..20 {
                let cam=OrbitCamera{target:Vec3::X*(frame as f32*0.006-0.06),..camera};
                frames.push(capture(&mut view,&cam,&stripe_inst)?);
                if view.camera_history.as_ref().is_some_and(|h|h.reused){reused+=1;}
            }
            eprintln!("Camera TAA mode {moving} reused {reused} / 20 frames");
            assert_eq!(reused,if moving{19}else{0});
            for y in 24..72 {for x in 24..104 {
                let k=(y*size[0] as usize+x)*4;
                for j in 5..frames.len()-1 {
                    metric[i]+=(i32::from(frames[j-1][k])-2*i32::from(frames[j][k])+i32::from(frames[j+1][k])).unsigned_abs() as u64;
                }
            }}
        }
        eprintln!("Camera TAA stripe temporal second difference old/new {metric:?}");
        assert!(metric[0]>1000 && metric[1]*100<metric[0]*70,"moving camera did not reduce shimmer");
        for _ in 0..9 {let _=capture(&mut view,&camera,&stripe_inst)?;}
        assert_eq!(view.taa_samples,8);
        assert!(!view.needs_aa_samples() && view.work.reused,"new static history must settle");
        view.set_camera_taa_context(Some(0),Some(0),Some(10));
        let _=capture(&mut view,&camera,&stripe_inst)?;
        view.set_camera_taa_context(Some(0),Some(11),Some(11));
        let near_cut=OrbitCamera{target:Vec3::X*0.002,..camera};
        let _=capture(&mut view,&near_cut,&stripe_inst)?;
        assert!(!view.camera_history.as_ref().unwrap().reused,"explicit nearby cut reused history");
        // A large cut never reuses the old camera. Its first sample must match a clean render.
        let cut=OrbitCamera{yaw:0.75,..camera};
        let after_cut=capture(&mut view,&cut,&stripe_inst)?;
        assert!(!view.camera_history.as_ref().unwrap().reused);
        view.temporal_aa=false;
        let direct=capture(&mut view,&cut,&stripe_inst)?;
        assert_eq!(after_cut,direct,"cut inherited old pixels");
        assert!(view.camera_history.is_none(),"disabled camera TAA must release history");
        // Smooth rigid translation/rotation at a stationary camera. Unlike
        // camera-only TAA, this can use the prior object-local surface.
        let mut rigid_metric=[0u64;2];
        for (i, enabled) in [false,true].into_iter().enumerate() {
            view.temporal_aa=true;view.reprojected_taa=enabled;
            view.set_camera_taa_context(Some(0),Some(20+i as u32),Some(20));
            let mut frames=Vec::new();let mut reused=0;
            for frame in 0..20 {
                let transform=Mat4::from_translation(Vec3::X*(frame as f32*0.006-0.06))
                    *Mat4::from_rotation_z(frame as f32*0.001);
                frames.push(capture(&mut view,&camera,&[Instance{mesh:&stripes,transform,selected:false}])?);
                reused+=usize::from(view.camera_history.as_ref().is_some_and(|h|h.reused));
            }
            assert_eq!(reused,if enabled{19}else{0});
            for y in 24..72 {for x in 24..104 {
                let k=(y*size[0] as usize+x)*4;
                for j in 5..frames.len()-1 {
                    rigid_metric[i]+=(i32::from(frames[j-1][k])-2*i32::from(frames[j][k])+i32::from(frames[j+1][k])).unsigned_abs() as u64;
                }
            }}
        }
        eprintln!("Rigid TAA temporal second difference old/new {rigid_metric:?}");
        assert!(rigid_metric[0]>1000 && rigid_metric[1]*100<rigid_metric[0]*85);
        // Two instances of the same mesh have no persistent actor identity.
        // The changed transform is ambiguous and must invalidate history.
        let duplicates=[Instance{mesh:&stripes,transform:Mat4::IDENTITY,selected:false},
            Instance{mesh:&stripes,transform:Mat4::from_translation(Vec3::X*4.),selected:false}];
        let _=capture(&mut view,&camera,&duplicates)?;
        let mut moved=duplicates;
        moved[0].transform=Mat4::from_translation(Vec3::X*0.2);
        let after_move=capture(&mut view,&camera,&moved)?;
        assert!(!view.camera_history.as_ref().unwrap().reused);
        view.temporal_aa=false;
        assert_eq!(after_move,capture(&mut view,&camera,&moved)?);
        // Exports do not consume ordinary live-camera history.
        let mut export=Viewport::new_capture(&state);
        export.show_grid=false;export.unlit=true;export.near_clip=Some(0.05);export.far_clip=Some(40.);
        let e0=capture(&mut export,&camera,&stripe_inst)?;
        export.temporal_aa=true;export.reprojected_taa=true;
        let e1=capture(&mut export,&camera,&stripe_inst)?;
        assert_eq!(e0,e1);
        assert!(export.camera_history.is_none());
        // Camera translation reveals a deeper green wall from behind a red
        // foreground card. A per-tap depth comparison must reject the card.
        let square=|z:f32,w:f32,c:[f32;3]|Mesh{vertices:[[-w,-2.,z],[w,-2.,z],[w,2.,z],[-w,-2.,z],[w,2.,z],[-w,2.,z]]
            .map(|position|Vertex{position,normal:[0.,0.,1.],color:c}).to_vec(),..Default::default()};
        let back=view.upload(&square(0.,2.,[0.,0.8,0.]));
        let front=view.upload(&square(2.5,0.35,[0.9,0.,0.]));
        let layers=[&back,&front].map(|mesh|Instance{mesh,transform:Mat4::IDENTITY,selected:false});
        view.temporal_aa=true;
        let _=capture(&mut view,&camera,&layers)?;
        let pan=OrbitCamera{target:Vec3::X*0.10,..camera};
        let on=capture(&mut view,&pan,&layers)?;
        assert!(view.camera_history.as_ref().unwrap().reused);
        view.temporal_aa=false;
        let prior=capture(&mut view,&camera,&layers)?;
        let current=capture(&mut view,&pan,&layers)?;
        let mut count=0;let mut contaminated=0;
        for y in 20..76 {for x in 2..size[0]-2 {
            let k=((y*size[0]+x)*4) as usize;
            if prior[k]>180 && (k-8..=k+8).step_by(4).all(|p|current[p]<3 && current[p+1]>180) {
                count+=1;contaminated+=usize::from(on[k]>3);
            }
        }}
        eprintln!("Camera TAA disocclusion {count} pixels, red contamination {contaminated}");
        assert!(count>30 && contaminated==0);
        // Moving foreground geometry reveals the background while the camera
        // stays fixed; the old identity and depth must reject its old color.
        view.temporal_aa=true;
        let _=capture(&mut view,&camera,&layers)?;
        let moving_layers=[layers[0],Instance{transform:Mat4::from_translation(Vec3::X*0.10),..layers[1]}];
        let moved_on=capture(&mut view,&camera,&moving_layers)?;
        assert!(view.camera_history.as_ref().unwrap().reused);
        view.temporal_aa=false;
        let moved_direct=capture(&mut view,&camera,&moving_layers)?;
        let mut moved_count=0;let mut moved_ghost=0;
        for y in 20..76 {for x in 2..size[0]-2 {
            let k=((y*size[0]+x)*4) as usize;
            if prior[k]>180 && (k-8..=k+8).step_by(4).all(|p|moved_direct[p]<3 && moved_direct[p+1]>180) {
                moved_count+=1;moved_ghost+=usize::from(moved_on[k]>3);
            }
        }}
        eprintln!("Rigid TAA disocclusion {moved_count} pixels, red contamination {moved_ghost}");
        assert!(moved_count>30 && moved_ghost==0);
        // Near-coplanar disocclusion: depth tolerance alone cannot identify
        // the object, and the current 3x3 clamp includes both red and green.
        let shallow=view.upload(&square(0.003,0.35,[0.9,0.,0.]));
        let shallow_old=[layers[0],Instance{mesh:&shallow,transform:Mat4::IDENTITY,selected:false}];
        let shallow_new=[shallow_old[0],Instance{transform:Mat4::from_translation(Vec3::X*0.12),..shallow_old[1]}];
        view.temporal_aa=true;
        let shallow_prior=capture(&mut view,&camera,&shallow_old)?;
        // Force an unjittered sample for the exact edge witness only.
        view.camera_history.as_mut().unwrap().phase=8;
        let shallow_on=capture(&mut view,&camera,&shallow_new)?;
        assert!(view.camera_history.as_ref().unwrap().reused);
        view.temporal_aa=false;
        let shallow_direct=capture(&mut view,&camera,&shallow_new)?;
        let mut close_count=0;let mut close_ghost=0;
        for y in 20..76 {for x in 2..size[0]-2 {
            let k=((y*size[0]+x)*4) as usize;
            if shallow_prior[k]>180 && shallow_direct[k]<3 && shallow_direct[k+1]>180
                && (shallow_direct[k-4]>180||shallow_direct[k+4]>180) {
                close_count+=1;close_ghost+=usize::from(shallow_on[k]>3);
            }
        }}
        eprintln!("Near-coplanar identity rejection {close_count} edge pixels, red contamination {close_ghost}");
        assert!(close_count>30 && close_ghost==0);
        // Static repeated instances share a beauty draw but must retain
        // distinct canonical history IDs when an independent object moves.
        let small=Mat4::from_scale(Vec3::splat(0.35));
        let repeated=[Instance{mesh:&stripes,transform:Mat4::from_translation(Vec3::X*-1.1)*small,selected:false},
            Instance{mesh:&stripes,transform:Mat4::from_translation(Vec3::X*1.1)*small,selected:false}];
        let mut batched=Vec::new();
        for enabled in [false,true] {
            view.gpu_instancing=enabled;view.temporal_aa=true;
            view.set_camera_taa_context(Some(0),Some(100+u32::from(enabled)),Some(100));
            let mut captures=Vec::new();
            for frame in 0..6 {
                let moving=Instance{mesh:&shallow,transform:Mat4::from_translation(Vec3::X*frame as f32*0.01),selected:false};
                captures.push(capture(&mut view,&camera,&[repeated[0],repeated[1],moving])?);
            }
            assert!(view.camera_history.as_ref().unwrap().reused);
            assert_eq!(view.work.mesh_draws,if enabled{2}else{3});
            if enabled{assert_eq!(captures,batched,"batch identity mapping changed temporal result");}else{batched=captures;}
        }
        view.gpu_instancing=false;view.temporal_aa=false;
        // Transparent pixels have no reliable single depth. On a static
        // glass layer the scene should still reuse opaque history, while
        // newly uncovered background does not inherit glass tint.
        let mut glass_data=square(2.5,0.35,[1.;3]);
        glass_data.uvs=vec![TexCoords::default();6];
        glass_data.primitives=vec![crate::mesh::Primitive{first:0,count:6,material:0}];
        glass_data.materials=vec![crate::mesh::Material{name:"translucent test".into(),base_color:[0.9,0.,0.,0.9],
            metallic:0.,roughness:0.5,clearcoat:[0.;2], transmission: 0., transmission_texture: None, volume: Default::default(),base_color_texture:None,metal_rough_texture:None,
            normal_texture:None,normal_scale:1.,uv_tiling:[1.;2],alpha_cutoff:None,alpha_blend:true,
            emissive:[0.;3],emissive_texture:None,occlusion_strength:0.,occlusion_texture:None,unlit:true}];
        let glass=view.upload(&glass_data);
        let mut invisible_data=glass_data.clone();
        for vertex in &mut invisible_data.vertices{vertex.position[2]=0.;}
        invisible_data.materials[0].base_color[3]=0.;
        invisible_data.materials[0].alpha_blend=false;
        invisible_data.materials[0].alpha_cutoff=Some(0.5);
        let invisible=view.upload(&invisible_data);
        // A fully masked coplanar triangle must not overwrite another
        // object's identity despite passing the equal hardware-depth test.
        let mut alpha_baseline=Vec::new();
        for with_mask in [false,true] {
            view.temporal_aa=true;
            view.set_camera_taa_context(Some(0),Some(150+u32::from(with_mask)),Some(150));
            let mut captures=Vec::new();
            let mut scene=stripe_inst.to_vec();
            if with_mask {scene.push(Instance{mesh:&invisible,transform:Mat4::IDENTITY,selected:false});}
            for frame in 0..8 {
                let cam=OrbitCamera{target:Vec3::X*(frame as f32*0.006),..camera};
                captures.push(capture(&mut view,&cam,&scene)?);
            }
            if with_mask{assert_eq!(captures,alpha_baseline,"masked coplanar surface corrupted history");}else{alpha_baseline=captures;}
        }
        view.temporal_aa=false;
        let _=capture(&mut view,&camera,&stripe_inst)?;
        let transparent_layers=[&back,&glass].map(|mesh|Instance{mesh,transform:Mat4::IDENTITY,selected:false});
        view.temporal_aa=true;
        let _=capture(&mut view,&camera,&transparent_layers)?;
        let glass_on=capture(&mut view,&pan,&transparent_layers)?;
        assert!(view.camera_history.as_ref().unwrap().reused,"glass must not disable opaque history");
        view.temporal_aa=false;
        let glass_prior=capture(&mut view,&camera,&transparent_layers)?;
        let glass_current=capture(&mut view,&pan,&transparent_layers)?;
        let mut glass_count=0;
        let mut glass_ghost=0;
        for y in 20..76 {for x in 2..size[0]-2 {
            let k=((y*size[0]+x)*4) as usize;
            if glass_prior[k]>180 && (k-8..=k+8).step_by(4).all(|p|glass_current[p]<3 && glass_current[p+1]>180) {
                glass_count+=1;glass_ghost+=usize::from(glass_on[k]>3);
            }
        }}
        eprintln!("Camera TAA glass disocclusion {glass_count} pixels, red contamination {glass_ghost}");
        assert!(glass_count>30 && glass_ghost==0);

        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn stationary_temporal_history_and_draw_distance_are_viewport_only() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.show_grid = false;
        viewport.unlit = true;
        viewport.temporal_aa = true;
        let mut camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let dot = viewport.upload(&Mesh {
            vertices: [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]]
                .into_iter()
                .map(|position| Vertex {
                    position,
                    normal: [0., 0., 1.],
                    color: [1., 0., 0.],
                })
                .collect(),
            ..Mesh::default()
        });
        let draw = |view: &mut Viewport, cam: &OrbitCamera| {
            view.render(
                [64, 64],
                cam,
                &[Instance {
                    mesh: &dot,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
        };
        for n in 1..=4 {
            draw(&mut viewport, &camera);
            assert_eq!(viewport.taa_samples, n);
            assert_eq!(viewport.needs_aa_samples(), n != 4);
        }
        let done = viewport.render_passes;
        assert_eq!((viewport.work.mesh_draws, viewport.work.triangles), (1, 1));
        assert!(!viewport.work.reused);
        draw(&mut viewport, &camera);
        assert_eq!(viewport.render_passes, done);
        assert!(viewport.work.reused);
        assert_eq!((viewport.work.mesh_draws, viewport.work.triangles), (1, 1));
        camera.distance = 6.;
        draw(&mut viewport, &camera);
        assert_eq!(viewport.taa_samples, 1);
        let center = |view: &Viewport| read64(&state, view)[(32 * 64 + 32) * 4];
        assert!(center(&viewport) > 240);
        viewport.draw_distance = Some(4.);
        draw(&mut viewport, &camera);
        assert_eq!(viewport.taa_samples, 1);
        assert!(center(&viewport) < 70, "far triangle must be culled");
        assert_eq!((viewport.work.mesh_draws, viewport.work.triangles), (0, 0));
        assert!(!viewport.work.reused);
        let mut movie = Viewport::new_capture(&state);
        movie.unlit = true;
        movie.show_grid = false;
        draw(&mut movie, &camera);
        assert!(
            center(&movie) > 240,
            "preview limit must not be applied to capture"
        );
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn realtime_editor_reuses_static_frames_and_redraws_changed_views() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new(&state);
        viewport.realtime = true;
        viewport.temporal_aa = false;
        viewport.occlusion_enabled = false;
        let camera = OrbitCamera::default();
        viewport.draw([64, 64], &camera, &[]);
        let first = viewport.render_passes;
        assert!(!viewport.work.reused);
        for _ in 0..24 {
            viewport.draw([64, 64], &camera, &[]);
            assert!(viewport.work.reused);
        }
        assert_eq!(viewport.render_passes, first);
        viewport.draw([80, 64], &camera, &[]);
        assert!(!viewport.work.reused);
        viewport.draw([80, 64], &OrbitCamera { yaw: 0.4, ..camera }, &[]);
        assert!(!viewport.work.reused);
        let moved = viewport.render_passes;
        viewport.outdoor = true;
        viewport.cloud_time = 0.;
        viewport.draw([80, 64], &camera, &[]);
        viewport.cloud_time = 1.;
        viewport.draw([80, 64], &camera, &[]);
        assert!(!viewport.work.reused, "cloud advection must invalidate the cached frame");
        assert_eq!(viewport.render_passes, moved + 2);
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn shutter_samples_accumulate_linearly_before_grading() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        viewport.unlit = true;
        viewport.exposure_ev = 2.;
        viewport.display_grade.filmic = true;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let dot = viewport.upload(&Mesh {
            vertices: [
                [-0.2, -1., 0.],
                [0.2, -1., 0.],
                [0.2, 1., 0.],
                [-0.2, -1., 0.],
                [0.2, 1., 0.],
                [-0.2, 1., 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [1., 0., 0.],
            })
            .collect(),
            ..Mesh::default()
        });
        let draw = |viewport: &mut Viewport, index, x| {
            viewport.render_temporal(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &dot,
                    transform: Mat4::from_translation(Vec3::X * x),
                    selected: false,
                }],
                Some((index, 2)),
            );
        };
        draw(&mut viewport, 0, -0.5);
        draw(&mut viewport, 1, 0.5);
        let motion = read64(&state, &viewport);
        let red = |bytes: &[u8], x: usize| bytes[(32 * 64 + x) * 4];
        assert!(
            red(&motion, 22) > 228 && red(&motion, 41) > 228,
            "both HDR samples must contribute before tonemapping"
        );
        assert!(
            red(&motion, 32) < 70,
            "samples are evaluated at different scene positions"
        );
        viewport.render_temporal([64, 64], &camera, &[], Some((0, 2)));
        viewport.render_temporal([64, 64], &camera, &[], Some((1, 2)));
        let blank = read64(&state, &viewport);
        assert!(
            red(&blank, 22) < 70 && red(&blank, 41) < 70,
            "a new frame must not inherit the previous shutter accumulation"
        );
        draw(&mut viewport, 0, -0.5);
        draw(&mut viewport, 1, 0.5);
        assert_eq!(read64(&state, &viewport), motion);
    }


    #[test]
    #[ignore = "native GPU; SSGI source-facing and projected support witnesses"]
    fn screen_space_gi_rejects_backside_and_unsupported_bounce() -> anyhow::Result<()> {
        let state=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("SSGI adapter: {:?}",state.adapter.get_info());
        let mut v=Viewport::new_capture(&state);
        v.show_grid=false;v.unlit=true;v.msaa4=false;v.temporal_aa=false;v.fov_deg=40.;
        v.near_clip=Some(0.05);v.far_clip=Some(20.);v.display_grade.gi_radius=40.;
        let cam=OrbitCamera{target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0.};let size=[200,128];
        let quad=|p:[[f32;3];4],normal,color|Mesh{vertices:[0,1,2,0,2,3].map(|i|Vertex{position:p[i],normal,color}).to_vec(),..Default::default()};
        let receiver=v.upload(&quad([[-2.,-1.4,0.],[2.,-1.4,0.],[2.,1.4,0.],[-2.,1.4,0.]],[0.,0.,1.],[0.06;3]));
        let back=v.upload(&quad([[-0.68,-0.45,0.35],[-0.15,-0.45,0.35],[-0.15,0.45,0.35],[-0.68,0.45,0.35]],[0.,0.,1.],[1.,0.,0.]));
        let facing=Vec3::new(0.65,0.,0.53).normalize().to_array();
        let front=v.upload(&quad([[-0.68,-0.45,0.75],[-0.15,-0.45,0.10],[-0.15,0.45,0.10],[-0.68,0.45,0.75]],facing,[1.,0.,0.]));
        let small=v.upload(&quad([[-0.52,-0.12,0.56],[-0.32,-0.12,0.315],[-0.32,0.12,0.315],[-0.52,0.12,0.56]],facing,[1.,0.,0.]));
        let mut stat=[[0u64;3];3];
        for (i,source) in [&back,&front,&small].into_iter().enumerate(){
            let instances=[Instance{mesh:&receiver,transform:Mat4::IDENTITY,selected:false},Instance{mesh:source,transform:Mat4::IDENTITY,selected:false}];
            let mut clips=Vec::new();
            for mode in 0..3{
                v.display_grade.gi=if mode==0{0.}else{1.};v.legacy_ssgi=mode==1;v.last_grade=None;
                v.render(size,&cam,&instances);let mut bytes=Vec::new();v.read_rgba(size,&mut None,&mut bytes)?;clips.push(bytes);
            }
            for y in 35..93{for x in 80..145{
                let k=(y*200+x)*4;
                if clips[0][k].abs_diff(clips[0][k+1])>1 || clips[0][k]>100 {continue;}
                stat[i][0]+=1;
                for m in 1..3{stat[i][m]+=u64::from(clips[m][k].saturating_sub(clips[0][k]));}
            }}
        }
        eprintln!("SSGI receiver pixel count/legacy/new backside {:?}, facing {:?}, smaller facing {:?}",stat[0],stat[1],stat[2]);
        assert!(stat[0][1]>1000 && stat[0][2]*100<stat[0][1]*10,"backside leakage not rejected");
        assert!(stat[1][2]>100 && stat[1][2]<stat[1][1],"facing source must provide bounded nonzero bounce");
        assert!(stat[2][2]<stat[1][2],"smaller source should illuminate less");
        Ok(())
    }


    #[test]
    #[ignore = "native GPU; material response in preview and SDR shutter samples"]
    fn screen_space_gi_respects_receiver_material_and_coverage() -> anyhow::Result<()> {
        use crate::mesh::{ImportedImage,Material,Primitive,TextureMap,Wrap};
        let state=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("SSGI material adapter: {:?}",state.adapter.get_info());
        let mut v=Viewport::new_capture(&state);
        v.show_grid=false;v.unlit=true;v.temporal_aa=false;v.fov_deg=40.;
        v.near_clip=Some(0.05);v.far_clip=Some(20.);v.display_grade.gi_radius=40.;
        v.display_grade.ssr_max_roughness=0.7;
        let cam=OrbitCamera{target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0.};let size=[200,128];
        let quad=|p:[[f32;3];4],normal,color|Mesh{vertices:[0,1,2,0,2,3].map(|i|Vertex{position:p[i],normal,color}).to_vec(),..Default::default()};
        let mut receiver=quad([[-2.,-1.4,0.],[2.,-1.4,0.],[2.,1.4,0.],[-2.,1.4,0.]],[0.,0.,1.],[1.;3]);
        receiver.uvs=vec![TexCoords::default();6];
        receiver.primitives=vec![Primitive{first:0,count:6,material:0}];
        let mat=Material{name:"SSGI response".into(),base_color:[0.35,0.35,0.35,1.],metallic:0.,roughness:1.,
            clearcoat:[0.;2], transmission: 0., transmission_texture: None, volume: Default::default(),base_color_texture:None,metal_rough_texture:None,normal_texture:None,normal_scale:1.,
            uv_tiling:[1.;2],alpha_cutoff:None,alpha_blend:false,emissive:[0.;3],emissive_texture:None,
            occlusion_strength:0.,occlusion_texture:None,unlit:false};
        let map=|rgba:[u8;4]|TextureMap{image:std::sync::Arc::new(ImportedImage{name:"SSGI texel".into(),width:1,height:1,rgba:rgba.to_vec()}),
            tex_coord:0,uv_transform:glam::Affine2::IDENTITY,wrap_u:Wrap::Clamp,wrap_v:Wrap::Clamp,min_linear:false,mag_linear:false,mip_linear:None};
        let variants=[
            mat.clone(),
            Material{base_color:[0.08,0.08,0.08,1.],..mat.clone()},
            Material{base_color:[0.,0.,0.,1.],..mat.clone()},
            Material{base_color_texture:Some(map([0,255,255,255])),..mat.clone()},
            Material{metallic:1.,metal_rough_texture:Some(map([255,255,255,255])),..mat.clone()},
            Material{metallic:1.,metal_rough_texture:Some(map([255,255,0,255])),..mat.clone()},
            Material{occlusion_strength:1.,occlusion_texture:Some(map([0,0,0,255])),..mat.clone()},
            Material{unlit:true,..mat.clone()},
        ];
        let receivers:Vec<_>=variants.into_iter().map(|material|{receiver.materials=vec![material];v.upload(&receiver)}).collect();
        let facing=Vec3::new(0.65,0.,0.53).normalize().to_array();
        let source=v.upload(&quad([[-0.68,-0.45,0.75],[-0.15,-0.45,0.10],[-0.15,0.45,0.10],[-0.68,0.45,0.75]],facing,[1.,0.,0.]));
        let mut overlay=receiver.clone();
        for vertex in &mut overlay.vertices {vertex.position[2]=0.02;}
        overlay.materials=vec![Material{base_color:[1.,1.,1.,0.0],alpha_cutoff:Some(0.5),..mat.clone()}];
        let holes=v.upload(&overlay);
        overlay.materials=vec![Material{base_color:[1.,1.,1.,0.5],alpha_blend:true,..mat.clone()}];
        let glass=v.upload(&overlay);
        let capture=|v:&mut Viewport,receiver:&GpuMesh,extra:Option<&GpuMesh>,gi:f32,ssr:f32,samples:usize|->anyhow::Result<Vec<u8>>{
            let mut instances=vec![Instance{mesh:receiver,transform:Mat4::IDENTITY,selected:false},Instance{mesh:&source,transform:Mat4::IDENTITY,selected:false}];
            if let Some(mesh)=extra {instances.push(Instance{mesh,transform:Mat4::IDENTITY,selected:false});}
            v.display_grade.gi=gi;v.display_grade.ssr=ssr;
            if samples==1 {v.render(size,&cam,&instances);}
            else {for i in 0..samples {v.render_movie_sample(size,&cam,&instances,Some((i,samples)));}}
            assert_eq!(v.target.surface.diffuse_size,if gi>0.{size}else{[1,1]});
            assert_eq!(v.target.surface.size,if ssr>0.{size}else{[1,1]});
            let mut bytes=Vec::new();v.read_rgba(size,&mut None,&mut bytes)?;Ok(bytes)
        };
        let measure=|off:&[u8],on:&[u8]|->u64 {
            (35..93).map(|y|(100..145).map(|x|{let k=(y*200+x)*4;u64::from(on[k].saturating_sub(off[k]))}).sum::<u64>()).sum()
        };
        for (msaa,samples) in [(false,1),(true,1),(true,4)] {
            v.msaa4=msaa;
            let mut result=Vec::new();
            for receiver in &receivers {
                let off=capture(&mut v,receiver,None,0.,0.,samples)?;
                let on=capture(&mut v,receiver,None,1.,0.,samples)?;
                result.push(measure(&off,&on));
            }
            eprintln!("SSGI material MSAA4={msaa} samples={samples}: white/dark/black/tinted-map/metal/map-dielectric/AO/unlit {result:?}");
            assert!(result[0]>200);
            assert!(result[1]>0 && result[1]<result[0],"dark material must receive less diffuse bounce");
            for i in [2,3,4,6,7] {assert_eq!(result[i],0,"no red diffuse response for material {i}");}
            assert_eq!(result[0],result[5],"metallic blue map must override metallic scalar");
            let on=capture(&mut v,&receivers[0],None,1.,0.,samples)?;
            let both=capture(&mut v,&receivers[0],None,1.,0.5,samples)?;
            assert_eq!(on,both,"combined pass must preserve diffuse-only render on rough surface");
            let cutout=capture(&mut v,&receivers[0],Some(&holes),1.,0.,samples)?;
            assert_eq!(on,cutout,"masked hole must retain underlying diffuse response");
            let glass_off=capture(&mut v,&receivers[0],Some(&glass),0.,0.,samples)?;
            let glass_on=capture(&mut v,&receivers[0],Some(&glass),1.,0.,samples)?;
            assert_eq!(measure(&glass_off,&glass_on),0,"translucent overlay must not receive opaque diffuse bounce");
        }
        Ok(())
    }


    #[test]
    #[ignore = "native GPU; off-camera light-space diffuse transport"]
    fn spotlight_bounce_recovers_hidden_surface_and_tracks_light() -> anyhow::Result<()> {
        use crate::project::{LightSettings,SceneActor};
        let state=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Spot bounce adapter: {:?}",state.adapter.get_info());
        let mut v=Viewport::new_capture(&state);
        v.show_grid=false;v.temporal_aa=false;v.fov_deg=38.;v.msaa4=false;
        v.near_clip=Some(0.05);v.far_clip=Some(20.);
        let cam=OrbitCamera{target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0.};let size=[200,128];
        let quad=|p:[[f32;3];4],normal,color|Mesh{vertices:[0,1,2,0,2,3].map(|i|Vertex{position:p[i],normal,color}).to_vec(),..Default::default()};
        let receiver=v.upload(&quad([[-1.5,-1.2,0.],[1.5,-1.2,0.],[1.5,1.2,0.],[-1.5,1.2,0.]],[0.,0.,1.],[0.55;3]));
        let hidden=|color|quad([[-2.45,-1.3,0.4],[-2.45,-1.3,2.35],[-2.45,1.3,2.35],[-2.45,1.3,0.4]],[1.,0.,0.],color);
        let red=v.upload(&hidden([0.9,0.,0.]));
        let green=v.upload(&hidden([0.,0.9,0.]));
        let black=v.upload(&hidden([0.;3]));
        let divider=v.upload(&quad([[-1.25,-1.4,0.05],[-1.25,-1.4,2.4],[-1.25,1.4,2.4],[-1.25,1.4,0.05]],[1.,0.,0.],[0.07;3]));
        // Same physical divider, 2,048 triangles, previously excluded by the
        // tiny exact triangle cap. Geometry stays outside the lit source cone.
        let mut dense=Mesh::default();
        for y in 0..32 {for z in 0..32 {
            let y0=-1.4+2.8*y as f32/32.;let y1=-1.4+2.8*(y+1) as f32/32.;
            let z0=0.05+2.35*z as f32/32.;let z1=0.05+2.35*(z+1) as f32/32.;
            dense.vertices.extend(quad([[-1.25,y0,z0],[-1.25,y0,z1],[-1.25,y1,z1],[-1.25,y1,z0]],[1.,0.,0.],[0.07;3]).vertices);
        }}
        let dense=v.upload(&dense);
        assert_eq!(dense.bounce_triangles.len(),2048);
        let lamp=Vec3::new(-1.5,0.,1.35);
        let pose=Mat4::from_rotation_translation(glam::Quat::from_rotation_arc(Vec3::Z,Vec3::X),lamp);
        let settings=LightSettings{color:[1.;3],intensity:8.,range:8.,cone_deg:30.,width:1.,height:1.,
            atmosphere_sun:false,live_shadows:Some(true),shadow_source_size:None,contact_shadow_length:None,
            temperature_kelvin:None,spot_inner_cone_deg:None,inverse_square_falloff:true};
        let capture=|v:&mut Viewport,source:&GpuMesh,divider:Option<&GpuMesh>,power:f32,strength:f32,samples:usize,raw:bool|->anyhow::Result<Vec<u8>>{
            let light=SceneActor::SpotLight(LightSettings{intensity:power,..settings});
            v.set_scene_effects([(&light,pose)]);
            v.apply_shadow_tier(5);
            v.display_grade.spot_bounce=strength;v.linear_capture=raw;
            let mut instances=vec![Instance{mesh:&receiver,transform:Mat4::IDENTITY,selected:false},Instance{mesh:source,transform:Mat4::IDENTITY,selected:false}];
            if let Some(mesh)=divider{instances.push(Instance{mesh,transform:Mat4::IDENTITY,selected:false});}
            let now=std::time::Instant::now();
            if samples==1 {v.render(size,&cam,&instances);}
            else {for i in 0..samples {v.render_movie_sample(size,&cam,&instances,Some((i,samples)));}}
            let mut bytes=Vec::new();
            if raw{v.read_linear_rgba(size,&mut None,&mut bytes)?;}
            else{v.read_rgba(size,&mut None,&mut bytes)?;}
            eprintln!("Spot bounce capture power={power} strength={strength} samples={samples} raw={raw} {:.2}ms",now.elapsed().as_secs_f64()*1000.);
            Ok(bytes)
        };
        let difference=|off:&[u8],on:&[u8]|-> [u64;3] {
            let mut sums=[0u64;3];for y in 35..93{for x in 90..135{
                let k=(y*200+x)*4;for c in 0..3{sums[c]+=u64::from(on[k+c].saturating_sub(off[k+c]));}
            }}sums
        };
        let mut full_reference:Option<Vec<u8>>=None;
        for (msaa,samples,full_res) in [(false,1,true),(false,1,false),(true,4,true),(true,4,false)] {
            v.msaa4=msaa;v.display_grade.spot_bounce_full_res=full_res;
            let off=capture(&mut v,&red,None,8.,0.,samples,false)?;
            let on=capture(&mut v,&red,None,8.,1.,samples,false)?;
            let red_sum=difference(&off,&on);
            assert_eq!(v.target.spot_half.is_none(),full_res);
            if full_res {full_reference=Some(on.clone());}
            else {
                let reference=full_reference.as_ref().unwrap();
                let abs:u64=reference.iter().zip(&on).map(|(a,b)|u64::from(a.abs_diff(*b))).sum();
                let peak=reference.iter().zip(&on).map(|(a,b)|a.abs_diff(*b)).max().unwrap();
                eprintln!("Half vs full spotlight RGB(A) absolute sum {abs}, peak {peak}, samples {samples}");
                assert!(abs < (size[0]*size[1]*4) as u64*2,"half-resolution reconstruction lost excessive image fidelity");
            }
            let green_off=capture(&mut v,&green,None,8.,0.,samples,false)?;
            let green_on=capture(&mut v,&green,None,8.,1.,samples,false)?;
            let green_sum=difference(&green_off,&green_on);
            let black_off=capture(&mut v,&black,None,8.,0.,samples,false)?;
            let black_on=capture(&mut v,&black,None,8.,1.,samples,false)?;
            let low_off=capture(&mut v,&red,None,2.,0.,samples,false)?;
            let low_on=capture(&mut v,&red,None,2.,1.,samples,false)?;
            let low_sum=difference(&low_off,&low_on);
            let div_off=capture(&mut v,&red,Some(&divider),8.,0.,samples,false)?;
            let div_on=capture(&mut v,&red,Some(&divider),8.,1.,samples,false)?;
            let div_sum=difference(&div_off,&div_on);
            eprintln!("Spot bounce RGB sums msaa={msaa} samples={samples} full={full_res}: red {red_sum:?}, green {green_sum:?}, low {low_sum:?}, divider {div_sum:?}");
            assert_eq!(off,green_off,"hidden source color must not change direct beauty");
            assert_eq!(off,black_off,"hidden source must stay outside direct beauty");
            assert_eq!(black_off,black_on,"black source must not emit reflected radiance");
            assert!(red_sum[0]>500 && red_sum[0]>red_sum[1]*4,"hidden red source failed");
            assert!(green_sum[1]>500 && green_sum[1]>green_sum[0]*4,"hidden source color not applied");
            assert!(low_sum[0]>100 && low_sum[0]<red_sum[0],"light intensity not reflected in hidden contribution");
            assert!(div_sum[0]*100<red_sum[0]*10,"small opaque divider must block hidden bounce");
            let dense_off=capture(&mut v,&red,Some(&dense),8.,0.,samples,false)?;
            let dense_on=capture(&mut v,&red,Some(&dense),8.,1.,samples,false)?;
            let dense_sum=difference(&dense_off,&dense_on);
            assert!(dense_sum[0]*100<red_sum[0]*10,"2,048-triangle divider must block hidden bounce");
            let builds=v.target.spot.bvh.builds;
            let light=SceneActor::SpotLight(settings);
            v.set_scene_effects([(&light,pose)]);v.apply_shadow_tier(5);
            let moved=[Instance{mesh:&receiver,transform:Mat4::IDENTITY,selected:false},
                Instance{mesh:&red,transform:Mat4::IDENTITY,selected:false},
                Instance{mesh:&dense,transform:Mat4::from_translation(Vec3::Y*5.),selected:false}];
            if samples==1{v.render(size,&cam,&moved);}
            else{for i in 0..samples{v.render_movie_sample(size,&cam,&moved,Some((i,samples)));}}
            let mut bytes=Vec::new();v.read_rgba(size,&mut None,&mut bytes)?;
            let moved_sum=difference(&off,&bytes);
            eprintln!("Dense divider RGB {dense_sum:?}, moved out {moved_sum:?}, BVH rebuild count {builds}->{}",v.target.spot.bvh.builds);
            assert_eq!(v.target.spot.bvh.builds,builds,"rigid transform must reuse packed mesh BVH");
            assert!(moved_sum[0]*100>red_sum[0]*95,"moving dense divider away must restore light");
            v.render([208,136],&cam,&moved);
            assert_eq!(v.target.spot.bvh.builds,builds,"resizing viewport must retain camera-independent geometry cache");

        }
        let black_strip=v.upload(&quad([[-0.035,-0.9,0.55],[0.035,-0.9,0.55],[0.035,0.9,0.55],[-0.035,0.9,0.55]],[0.,0.,1.],[0.;3]));
        let off=capture(&mut v,&red,Some(&black_strip),8.,0.,1,false)?;
        let half=capture(&mut v,&red,Some(&black_strip),8.,1.,1,false)?;
        v.display_grade.spot_bounce_full_res=true;
        let full=capture(&mut v,&red,Some(&black_strip),8.,1.,1,false)?;
        let mut checked=0;
        for y in 35..93{for x in 97..103{let k=(y*200+x)*4;
            if off[k]==0&&off[k+1]==0&&off[k+2]==0{checked+=1;assert_eq!(&half[k..k+3],&full[k..k+3],"half gather must not bleed into black foreground");}
        }}
        assert!(checked>50,"needs a thin foreground witness");
        let bright_strip=v.upload(&quad([[-0.035,-0.9,0.55],[0.035,-0.9,0.55],[0.035,0.9,0.55],[-0.035,0.9,0.55]],[0.,0.,1.],[0.65;3]));
        v.display_grade.spot_bounce_full_res=true;
        let bright_full=capture(&mut v,&red,Some(&bright_strip),8.,1.,1,false)?;
        v.display_grade.spot_bounce_full_res=false;
        let bright_half=capture(&mut v,&red,Some(&bright_strip),8.,1.,1,false)?;
        let mut edge_peak=0u8;let mut edge_sum=0u64;
        for y in 35..93{for x in 95..105{let k=(y*200+x)*4;for c in 0..3{
            let diff=bright_full[k+c].abs_diff(bright_half[k+c]);edge_peak=edge_peak.max(diff);edge_sum+=u64::from(diff);
        }}}
        eprintln!("Thin foreground depth edge: peak SDR difference {edge_peak}, sum {edge_sum}, black pixels exact {checked}");
        assert!(edge_peak<=8,"depth-aware reconstruction must not smear indirect light across thin foreground");

        // A narrow moving strip can sit entirely between the old 4x4 source
        // rows. Its direct contribution stays outside the camera frustum.
        v.display_grade.spot_bounce_dense_sources = true;
        v.set_view_mode(ViewMode::SpotBounce);
        let invisible = capture(&mut v,&red,None,8.,0.,1,false)?;
        assert!(invisible.chunks_exact(4).all(|p| p[..3] == [0;3]));
        let isolated = capture(&mut v,&red,None,8.,1.,1,false)?;
        let channels = difference(&invisible,&isolated);
        assert!(channels[0] > 500 && channels[1..] == [0,0]);
        let export = capture(&mut v,&red,None,8.,1.,4,false)?;
        let _ = capture(&mut v,&red,None,8.,1.,1,false)?;
        v.set_view_mode(ViewMode::Lit);
        let restored = capture(&mut v,&red,None,8.,1.,1,false)?;
        assert!(restored != isolated, "inspection reused as beauty");
        assert!(export == capture(&mut v,&red,None,8.,1.,4,false)?, "inspection leaked into movie");
        // A thin reflector and a black strip in front of the projected
        // segment. The strip does not intersect any segment to the central
        // patch. Moving it into the segment should block that patch.
        let narrow = v.upload(&quad([[-2.45,-1.3,1.29],[-2.45,-1.3,1.41],
            [-2.45,1.3,1.41],[-2.45,1.3,1.29]], [1.,0.,0.],[0.9,0.,0.]));
        let strip = |z| quad([[-1.25,-0.8,z],[-1.15,-0.8,z],[-1.15,0.8,z],[-1.25,0.8,z]],
            [0.,0.,1.],[0.;3]);
        let near = v.upload(&strip(0.765));
        let cross = v.upload(&strip(0.66));
        let patch = |v: &mut Viewport, blocker: Option<&GpuMesh>| -> anyhow::Result<u64> {
            let dark = capture(v,&narrow,blocker,8.,0.,1,false)?;
            let lit = capture(v,&narrow,blocker,8.,1.,1,false)?;
            let mut sum = 0;
            for y in 60..68 { for x in 99..101 {
                let k=(y*200+x)*4;
                sum += u64::from(lit[k].saturating_sub(dark[k]));
            }}
            Ok(sum)
        };
        v.display_grade.spot_bounce_full_res=true;
        let clear = patch(&mut v,None)?;
        v.target.spot.force_depth_veto=true;
        let old = patch(&mut v,Some(&near))?;
        v.target.spot.force_depth_veto=false;
        let foreground = patch(&mut v,Some(&near))?;
        assert!(v.target.spot.complete_visibility);
        let blocked = patch(&mut v,Some(&cross))?;
        eprintln!("Indirect red patch: clear {clear}, legacy {old}, foreground {foreground}, intersecting {blocked}");
        assert!(clear>0 && old<foreground && foreground==clear && blocked*4<clear);
        let mut incomplete = v.upload(&strip(0.765));
        incomplete.bounce_triangles = std::sync::Arc::from([]);
        assert_eq!(patch(&mut v,Some(&incomplete))?, old);
        assert!(!v.target.spot.complete_visibility);
        v.display_grade.spot_bounce_full_res=false;
        // An illuminated red wall more than eight metres from every
        // sampled receiver. Keep the direct light and exposure identical.
        let distant = v.upload(&quad([[-9.45,-1.,2.5],[-9.45,-1.,4.5],
            [-9.45,1.,4.5],[-9.45,1.,2.5]], [1.,0.,0.], [0.9,0.,0.]));
        let wall = v.upload(&quad([[-4.,-2.,0.],[-4.,-2.,4.],[-4.,2.,4.],[-4.,2.,0.]],
            [1.,0.,0.],[0.;3]));
        let far = |v: &mut Viewport, reach: f32, range: f32, blocked: bool, samples: usize| -> anyhow::Result<Vec<u8>> {
            let lamp = SceneActor::SpotLight(LightSettings { intensity: 320., range, ..settings });
            let transform = Mat4::from_translation(Vec3::new(-7.,0.,2.15))*pose;
            v.set_scene_effects([(&lamp,transform)]);
            v.apply_shadow_tier(5);
            v.display_grade.spot_bounce_reach = reach;
            v.display_grade.spot_bounce = 1.;
            let items = [&receiver,&distant,&wall].map(|mesh| Instance {
                mesh, transform: Mat4::IDENTITY, selected:false
            });
            let items = &items[..if blocked {3} else {2}];
            if samples == 1 { v.render(size,&cam,items); }
            else { for i in 0..samples { v.render_movie_sample(size,&cam,items,Some((i,samples))); } }
            let mut bytes=Vec::new();
            v.read_rgba(size,&mut None,&mut bytes)?;
            Ok(bytes)
        };
        for samples in [1,4] {
            let original=far(&mut v,8.,30.,false,samples)?;
            let extended=far(&mut v,24.,30.,false,samples)?;
            let capped=far(&mut v,24.,8.,false,samples)?;
            let behind=far(&mut v,24.,30.,true,samples)?;
            let gain=difference(&original,&extended);
            eprintln!("Long bounce: samples={samples}, gain={gain:?}, blocked={:?}",difference(&original,&behind));
            assert!(gain[0]>500 && gain[1]==0 && gain[2]==0);
            assert_eq!(difference(&original,&capped),[0;3]);
            assert_eq!(difference(&original,&behind),[0;3]);
        }
        v.display_grade.spot_bounce_reach=8.;
        // A concave, off-camera corner under the same spotlight. Direct
        // lighting is unchanged; only the extra diffuse path is enabled.
        let side = |color| quad([[-2.45,-1.,1.64],[-2.45,1.,1.64],
            [-1.96,1.,1.64],[-1.96,-1.,1.64]],[0.,0.,-1.],color);
        let white = v.upload(&side([0.85;3]));
        let dark = v.upload(&side([0.;3]));
        for (samples,full) in [(1,false),(4,true)] {
            v.display_grade.spot_bounce_full_res=full;
            let one = capture(&mut v,&red,Some(&white),8.,1.,samples,false)?;
            let black_one = capture(&mut v,&red,Some(&dark),8.,1.,samples,false)?;
            assert!(v.target.spot_relay.is_none());
            v.display_grade.spot_bounce_second=true;
            let two = capture(&mut v,&red,Some(&white),8.,1.,samples,false)?;
            assert_eq!(v.target.spot_relay.as_ref().unwrap().0,8);
            let rgb = difference(&one,&two);
            eprintln!("Second bounce samples={samples}: {rgb:?}");
            assert!(rgb[0]>0 && rgb[1]==0 && rgb[2]==0);
            let black_two = capture(&mut v,&red,Some(&dark),8.,1.,samples,false)?;
            assert!(black_one==black_two,"black relay must not emit");
            assert!(two==capture(&mut v,&red,Some(&white),8.,1.,samples,false)?,"relay history leaked");
            v.display_grade.spot_bounce_second=false;
            assert!(one==capture(&mut v,&red,Some(&white),8.,1.,samples,false)?);
        }
        v.display_grade.spot_bounce_full_res=false;
        v.display_grade.spot_bounce_dense_sources=false;
        v.display_grade.spot_bounce_second=true;
        let _ = capture(&mut v,&red,Some(&white),8.,1.,1,false)?;
        assert_eq!(v.target.spot_relay.as_ref().unwrap().0,4);
        let _ = capture(&mut v,&red,Some(&white),8.,0.,1,false)?;
        assert!(v.target.spot_relay.is_none());
        let _ = capture(&mut v,&red,Some(&white),8.,1.,4,true)?;
        assert!(v.target.spot_relay.is_none());
        v.display_grade.spot_bounce_second=false;
        v.display_grade.spot_bounce_dense_sources=true;
        let mut source_sums = [0u64; 2];
        for y in [0.035, 0.055, 0.075, 0.095] {
            let strip = v.upload(&quad([
                [-2.45,y-0.032,0.4], [-2.45,y-0.032,2.35],
                [-2.45,y+0.032,2.35], [-2.45,y+0.032,0.4],
            ], [1.,0.,0.], [0.,0.9,0.]));
            let direct = capture(&mut v,&strip,None,8.,0.,1,false)?;
            for (i, sum) in source_sums.iter_mut().enumerate() {
                v.display_grade.spot_bounce_dense_sources = i == 1;
                let lit = capture(&mut v,&strip,None,8.,1.,1,false)?;
                *sum += difference(&direct,&lit)[1];
            }
        }
        eprintln!("Narrow green source sums (standard, dense): {source_sums:?}");
        assert!(source_sums[1] > source_sums[0], "missed off-camera narrow source");
        for full in [false, true] {
            v.display_grade.spot_bounce_full_res = full;
            let off = capture(&mut v,&red,None,8.,0.,4,false)?;
            let on = capture(&mut v,&red,None,8.,1.,4,false)?;
            let blocked = capture(&mut v,&red,Some(&dense),8.,1.,4,false)?;
            let blocked_off = capture(&mut v,&red,Some(&dense),8.,0.,4,false)?;
            let open = difference(&off,&on)[0];
            assert!(open > 500 && difference(&blocked_off,&blocked)[0]*10 < open);
            assert!(off == capture(&mut v,&black,None,8.,1.,4,false)?, "black source added light");
            assert!(on == capture(&mut v,&red,None,8.,1.,4,false)?, "dense movie retained history");
            v.display_grade.spot_bounce_dense_sources = false;
            assert!(off == capture(&mut v,&red,None,8.,0.,4,false)?, "disabled bounce changed direct light");
            v.display_grade.spot_bounce_dense_sources = true;
        }
        v.display_grade.spot_bounce_full_res = false;
        let off=capture(&mut v,&red,None,8.,0.,4,true)?;
        let on=capture(&mut v,&red,None,8.,1.,4,true)?;
        assert_eq!(off,on,"raw scene-linear export excludes this display effect");
        assert!(v.target.spot_half.is_none(),"raw capture must release the half-resolution gather");
        Ok(())
    }

    #[test]
    #[ignore = "native GPU; rough SSR spatial and subpixel-motion witness"]
    fn rough_ssr_filters_reflected_detail_without_cross_depth_bleed() -> anyhow::Result<()> {
        let gpu=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Rough SSR adapter: {:?}",gpu.adapter.get_info());
        let mut view=Viewport::new(&gpu);
        view.show_grid=false;
        view.unlit=true;
        view.temporal_aa=false;
        view.msaa4=false;
        view.near_clip=Some(0.05);
        view.far_clip=Some(30.);
        view.fov_deg=35.;
        view.display_grade.ssr_max_roughness=0.8;
        let quad=|corners:[[f32;3];4],normal,color| -> Mesh {
            Mesh{vertices:[0,1,2,0,2,3].map(|i|Vertex{position:corners[i],normal,color}).to_vec(),
                ..Default::default()}
        };
        let mut floor=quad([[-5.,0.,-5.],[-5.,0.,5.],[5.,0.,5.],[5.,0.,-5.]],[0.,1.,0.],[0.;3]);
        floor.uvs=vec![TexCoords::default();6];
        floor.primitives=vec![crate::mesh::Primitive{first:0,count:6,material:0}];
        floor.materials=vec![crate::mesh::Material{name:"rough SSR fixture".into(),base_color:[1.;4],metallic:0.,roughness:0.07,
            clearcoat:[0.;2], transmission: 0., transmission_texture: None, volume: Default::default(),base_color_texture:None,metal_rough_texture:None,normal_texture:None,normal_scale:1.,
            uv_tiling:[1.;2],alpha_cutoff:None,alpha_blend:false,emissive:[0.;3],emissive_texture:None,
            occlusion_strength:0.,occlusion_texture:None,unlit:false}];
        let mirror=view.upload(&floor);
        floor.materials[0].roughness=0.45;
        let rough=view.upload(&floor);
        let wall=|x0:f32,x1:f32,z:f32,color:[f32;3]| quad([[x0,0.3,z],[x1,0.3,z],[x1,1.8,z],[x0,1.8,z]],[0.,0.,1.],color);
        let mut stripes=Mesh::default();
        for i in 0..40 {
            let x=-1.6+i as f32*0.08;
            stripes.vertices.extend(wall(x,x+0.08,-2.,if i%2==0{[1.,0.,0.]}else{[0.;3]}).vertices);
        }
        let stripe_gpu=view.upload(&stripes);
        let red_gpu=view.upload(&wall(-0.9,0.9,-2.,[1.,0.,0.]));
        let green_gpu=view.upload(&wall(-2.,2.,-2.75,[0.,1.,0.]));
        let size=[200,120];
        let target=Vec3::new(0.,0.45,-0.7);
        let delta=Vec3::new(0.25,3.,4.)-target;
        let camera=OrbitCamera{target,distance:delta.length(),yaw:delta.x.atan2(delta.z),
            pitch:(delta.y/delta.length()).asin(),roll:0.};
        let aspect=size[0] as f32/size[1] as f32;
        let config=view.view_config();
        let mask=|cam:OrbitCamera,x:u32,y:u32,edge:bool| {
            let ndc=glam::Vec2::new(2.*(x as f32+0.5)/size[0] as f32-1.,1.-2.*(y as f32+0.5)/size[1] as f32);
            let (o,d)=cam.ray_for(aspect,ndc,config);
            let t=-o.y/d.y;
            let p=o+d*t;
            let r=Vec3::new(d.x,-d.y,d.z);
            let travel=(-2.-p.z)/r.z;
            let hit=p+r*travel;
            let proj=cam.matrix_for(aspect,config).project_point3(hit);
            let direct_t=(-2.-o.z)/d.z;
            let direct=o+d*direct_t;
            t>0. && travel>0. && hit.y>0.58 && hit.y<1.52 && proj.x.abs()<0.85 && proj.y.abs()<0.85 &&
            !(direct_t>0. && direct_t<t && direct.x.abs()<1.6 && direct.y>0.3 && direct.y<1.8) &&
            if edge { hit.x.abs()>0.65 && hit.x.abs()<0.86 } else { hit.x.abs()<0.75 }
        };
        let capture=|v:&mut Viewport,cam:&OrbitCamera,receiver:&GpuMesh,source:&GpuMesh,behind:Option<&GpuMesh>,strength:f32,samples:usize,shift:f32|->anyhow::Result<Vec<u8>>{
            let mut instances=vec![Instance{mesh:receiver,transform:Mat4::IDENTITY,selected:false},Instance{mesh:source,transform:Mat4::from_translation(Vec3::X*shift),selected:false}];
            if let Some(mesh)=behind {instances.push(Instance{mesh,transform:Mat4::IDENTITY,selected:false});}
            v.display_grade.ssr=strength;
            if samples==1 {v.render(size,cam,&instances);}
            else {for i in 0..samples {v.render_movie_sample(size,cam,&instances,Some((i,samples)));}}
            let mut bytes=Vec::new();v.read_rgba(size,&mut None,&mut bytes)?;Ok(bytes)
        };
        let mut stats=[[0u64;4];2];
        let mut linear_red=[0f64;2];
        let evidence=std::env::var_os("RUST3D_ROUGH_SSR_QA").map(std::path::PathBuf::from);
        if let Some(folder)=&evidence {std::fs::create_dir(folder)?;}
        for (i,receiver) in [&mirror,&rough].into_iter().enumerate() {
            let mut frames=Vec::new();
            for frame in 0..12 {
                let cam=OrbitCamera{target:camera.target+Vec3::X*((frame as f32-5.5)*0.008),..camera};
                frames.push(capture(&mut view,&cam,receiver,&stripe_gpu,None,1.,1,0.)?);
            }
            if let Some(folder)=&evidence {
                image::save_buffer(folder.join(if i==0 {"mirror.png"}else{"rough.png"}),&frames[6],
                    size[0],size[1],image::ColorType::Rgba8)?;
            }
            for y in 1..size[1]-1 {for x in 1..size[0]-1 {
                if !mask(camera,x,y,false) || !mask(camera,x+1,y,false) {continue;}
                let k=((y*size[0]+x)*4) as usize;
                stats[i][0]+=1;
                for frame in &frames {
                    stats[i][1]+=u64::from(frame[k].abs_diff(frame[k+4]));
                    stats[i][2]+=u64::from(frame[k]);
                    let red=f64::from(frame[k])/255.;
                    linear_red[i]+=if red<=0.04045 {red/12.92}else{((red+0.055)/1.055).powf(2.4)};
                }
                for j in 1..frames.len()-1 {
                    stats[i][3]+=(i32::from(frames[j-1][k])-2*i32::from(frames[j][k])+i32::from(frames[j+1][k])).unsigned_abs() as u64;
                }
            }}
        }
        eprintln!("SSR stripe count/spatial variation/red sum/temporal second difference mirror {:?}, rough {:?}",stats[0],stats[1]);
        assert!(stats[0][0]>100 && stats[1][0]==stats[0][0] && stats[1][2]>1000);
        eprintln!("SSR stripe linear red sum {linear_red:?}");
        // Recorded nearest-pixel P1000 baseline for this exact 797-pixel scan:
        // 107654 temporal second difference. Keep the improvement bounded
        // while preserving the measured linear light below.
        assert!(stats[0][3]<105500,"sharp mirror subpixel camera motion regressed");
        assert!(stats[1][1]*100 < stats[0][1]*40,"rough surface still has mirror-like detail");
        assert!(stats[1][3]*100 < stats[0][3]*85,"rough reflection did not reduce abrupt motion change");
        assert!((0.75..=1.25).contains(&(linear_red[1]/linear_red[0])),
            "filter lost/gained excessive linear light");
        // A moving reflected source with a stationary camera catches the
        // separate raster/sample instability that a camera-only scan misses.
        for msaa in [false,true] {
            view.msaa4=msaa;
            let mut frames=Vec::new();
            for frame in 0..12 {
                frames.push(capture(&mut view,&camera,&mirror,&stripe_gpu,None,1.,1,(frame as f32-5.5)*0.008)?);
            }
            let mut motion=[0u64;2]; // spatial first frame and temporal second differences
            for y in 1..size[1]-1 {for x in 1..size[0]-1 {
                if !mask(camera,x,y,false) || !mask(camera,x+1,y,false) {continue;}
                let k=((y*size[0]+x)*4) as usize;
                motion[0]+=u64::from(frames[0][k].abs_diff(frames[0][k+4]));
                for j in 1..frames.len()-1 {
                    motion[1]+=(i32::from(frames[j-1][k])-2*i32::from(frames[j][k])+i32::from(frames[j+1][k])).unsigned_abs() as u64;
                }
            }}
            eprintln!("SSR moving reflected source MSAA {msaa}: spatial/temporal {motion:?}");
            assert!(motion[0]>100 && motion[1]>100);
            // Nearest-pixel baseline: 107668 (1x), 53994 (4x).
            assert!(motion[1] < if msaa {43000} else {105500},
                "moving reflected source lost the subpixel stability improvement");
            // A camera cut followed by seeking back must reproduce the frame,
            // not leave old reflected source pixels in a history buffer.
            let cut=OrbitCamera{yaw:camera.yaw+0.7,..camera};
            let _=capture(&mut view,&cut,&mirror,&stripe_gpu,None,1.,1,0.9)?;
            assert_eq!(frames[0],capture(&mut view,&camera,&mirror,&stripe_gpu,None,1.,1,-5.5*0.008)?);
        }
        view.msaa4=false;
        // Compare reflection motion independently from the directly visible
        // source. A static camera keeps geometry/depth exactly matched.
        for (case,receiver) in [&mirror,&rough].into_iter().enumerate(){
            let mut clips=Vec::new();
            for mode in 0..3 {
                view.temporal_aa=mode!=0;view.reprojected_taa=mode!=0;
                view.taa_reflection_rejection=mode==2;
                view.set_camera_taa_context(Some(0),Some((case*10+mode) as u32),Some(0));
                let mut frames=Vec::new();let mut reused=0;
                for frame in 0..20{
                    frames.push(capture(&mut view,&camera,receiver,&stripe_gpu,None,1.,1,(frame as f32-9.5)*0.012)?);
                    reused+=usize::from(view.camera_history.as_ref().is_some_and(|h|h.reused));
                }
                assert_eq!(reused,if mode==0{0}else{19});
                clips.push(frames);
            }
            let mut error=[0u64;2];let mut temporal_error=[0u64;3];let mut count=0;
            for y in 1..size[1]-1{for x in 1..size[0]-1{
                if !mask(camera,x,y,false){continue;}
                let k=((y*size[0]+x)*4) as usize;
                count+=1;
                for f in 1..20{for i in 0..2{error[i]+=u64::from(clips[0][f][k].abs_diff(clips[i+1][f][k]));}}
                for f in 1..19{for i in 0..3{temporal_error[i]+=(i32::from(clips[i][f-1][k])-2*i32::from(clips[i][f][k])+i32::from(clips[i][f+1][k])).unsigned_abs() as u64;}}
            }}
            eprintln!("SSR reactive {case}: {count} reflection pixels; error {error:?}, temporal second diff {temporal_error:?}");
            assert_eq!(clips[0][0],clips[2][0]);
            assert!(error[0]>1000 && error[1]*100<error[0]*40,"reactive SSR failed to recover moving radiance");
            assert!(temporal_error[2]*100<temporal_error[0]*110,"reactivity introduced excess variation over fresh shading");
            assert_eq!(view.camera_history.as_ref().unwrap().reflection_frames,8);
            view.set_camera_taa_context(Some(0),Some(90+case as u32),Some(0));
            assert_eq!(clips[0][0],capture(&mut view,&camera,receiver,&stripe_gpu,None,1.,1,-9.5*0.012)?);
            assert_eq!(view.camera_history.as_ref().unwrap().reflection_frames,0);
        }
        // Geometry-static camera motion must not change the existing source
        // filtering, regardless of the new reactive feature switch.
        let mut camera_only=Vec::new();
        for enabled in [false,true]{
            view.taa_reflection_rejection=enabled;
            view.set_camera_taa_context(Some(0),Some(200+u32::from(enabled)),Some(0));
            let mut frames=Vec::new();
            for f in 0..12{
                let cam=OrbitCamera{target:camera.target+Vec3::X*((f as f32-5.5)*0.008),..camera};
                frames.push(capture(&mut view,&cam,&mirror,&stripe_gpu,None,1.,1,0.)?);
                assert_eq!(view.camera_history.as_ref().unwrap().reflection_frames,0);
            }
            camera_only.push(frames);
        }
        assert_eq!(camera_only[0],camera_only[1]);
        view.temporal_aa=false;
        let compare_edge=|v:&mut Viewport,receiver:&GpuMesh,samples|->anyhow::Result<[u64;4]> {
            let off=capture(v,&camera,receiver,&red_gpu,Some(&green_gpu),0.,samples,0.)?;
            let on=capture(v,&camera,receiver,&red_gpu,Some(&green_gpu),1.,samples,0.)?;
            let mut stat=[0u64;4]; // count, red contribution, green contamination, green polluted pixels
            for y in 1..size[1]-1 {for x in 1..size[0]-1 {
                if !mask(camera,x,y,true) {continue;}
                let k=((y*size[0]+x)*4) as usize;
                if off[k]>8 || off[k+1]>8 {continue;}
                let red=on[k].saturating_sub(off[k]);
                let green=on[k+1].saturating_sub(off[k+1]);
                stat[0]+=1;stat[1]+=u64::from(red);stat[2]+=u64::from(green);
                stat[3]+=u64::from(green>3);
            }}
            Ok(stat)
        };
        for (name,receiver) in [("mirror",&mirror),("rough",&rough)] {
            view.msaa4=false;
            let edge=compare_edge(&mut view,receiver,1)?;
            view.msaa4=true;
            let movie=compare_edge(&mut view,receiver,4)?;
            eprintln!("SSR {name} different-depth edge count/red sum/green sum/polluted pixels preview {edge:?}, movie {movie:?}");
            assert!(edge[0]>30 && edge[1]>100 && movie[1]>100);
            assert_eq!((edge[3],movie[3]),(0,0),"unrelated depth layer polluted a reflection");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a native GPU and analytic screen-space reflection witnesses"]
    fn screen_space_reflections_match_camera_projection() -> anyhow::Result<()> {
        let gpu = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("SSR adapter: {:?}", gpu.adapter.get_info());
        let mut view = Viewport::new_capture(&gpu);
        view.show_grid = false;
        view.unlit = true;
        view.temporal_aa = false;
        view.msaa4 = false;
        view.near_clip = Some(0.05);
        view.far_clip = Some(30.);
        let quad = |corners: [[f32;3];4], normal, color| Mesh {
            vertices: [0,1,2,0,2,3].map(|i| Vertex {
                position: corners[i], normal, color,
            }).to_vec(),
            ..Mesh::default()
        };
        let mut floor_data=quad([[-5.,0.,-5.],[-5.,0.,5.],[5.,0.,5.],[5.,0.,-5.]], [0.,1.,0.], [0.;3]);
        floor_data.uvs=vec![TexCoords::default();6];
        floor_data.materials=vec![crate::mesh::Material {name:"glossy dielectric".into(),base_color:[1.;4],metallic:0.,roughness:0.07,
            clearcoat:[0.;2], transmission: 0., transmission_texture: None, volume: Default::default(),base_color_texture:None,metal_rough_texture:None,normal_texture:None,normal_scale:1.,
            uv_tiling:[1.;2],alpha_cutoff:None,alpha_blend:false,emissive:[0.;3],emissive_texture:None,
            occlusion_strength:0.,occlusion_texture:None,unlit:false}];
        floor_data.primitives=vec![crate::mesh::Primitive{first:0,count:6,material:0}];
        let floor=view.upload(&floor_data);
        let card = view.upload(&quad([[-0.9,0.3,-2.],[0.9,0.3,-2.],[0.9,1.8,-2.],[-0.9,1.8,-2.]], [0.,0.,1.], [1.,0.,0.]));
        let actors = [&floor,&card].map(|mesh| Instance { mesh, transform: Mat4::IDENTITY, selected:false });
        let target = Vec3::new(0.,0.45,-0.7);
        let eye = Vec3::new(0.25,3.,4.);
        let delta = eye-target;
        let camera = OrbitCamera {target,distance:delta.length(),yaw:delta.x.atan2(delta.z),
            pitch:(delta.y/delta.length()).asin(),roll:0.};
        let size=[160,96];
        for (name,projection,fov,gate) in [
            ("narrow",Projection::Perspective,35.,[0,0,160,96]),
            ("wide",Projection::Perspective,75.,[0,0,160,96]),
            ("pillar",Projection::Perspective,48.,[32,0,96,96]),
            ("letter",Projection::Perspective,50.,[0,16,160,64]),
            ("ortho",Projection::CameraOrthographic{height_m:4.},45.,[0,0,160,96]),
        ] {
            view.projection=projection;
            view.fov_deg=fov;
            view.sensor_aspect=if gate==[0,0,160,96] {None} else {Some(gate[2] as f32/gate[3] as f32)};
            let aspect=gate[2] as f32/gate[3] as f32;
            let clip=camera.matrix_for(aspect,view.view_config());
            let capture=|v:&mut Viewport, ssr, samples:usize| -> anyhow::Result<Vec<u8>> {
                v.display_grade.ssr=ssr;
                if samples==1 {v.render(size,&camera,&actors);}
                else {for i in 0..samples {v.render_movie_sample(size,&camera,&actors,Some((i,samples)));}}
                let mut buf=Vec::new();
                v.read_rgba(size,&mut None,&mut buf)?;
                Ok(buf)
            };
            let off=capture(&mut view,0.,1)?;
            let on=capture(&mut view,1.,1)?;
            let movie=capture(&mut view,1.,4)?;
            let mut stats=[0usize;5]; // visible truth, true positives, false positives, missed, movie true positives
            for y in gate[1]..gate[1]+gate[3] {for x in gate[0]..gate[0]+gate[2] {
                let ndc=glam::Vec2::new(2.*(x as f32+0.5-gate[0] as f32)/gate[2] as f32-1.,
                    1.-2.*(y as f32+0.5-gate[1] as f32)/gate[3] as f32);
                let (origin,dir)=camera.ray_for(aspect,ndc,view.view_config());
                let t=-origin.y/dir.y;
                let p=origin+dir*t;
                if t<=0. || p.x.abs()>4.8 || p.z.abs()>4.8 {continue;}
                let idx=((y*size[0]+x)*4) as usize;
                if off[idx]>8 {continue;} // source visible directly, not mirror
                let r=Vec3::new(dir.x,-dir.y,dir.z);
                let travel=(-2.-p.z)/r.z;
                let q=p+r*travel;
                let proj=clip.project_point3(q);
                let inside=travel>0. && q.x.abs()<0.9 && q.y>0.3 && q.y<1.8
                    && proj.x.abs()<0.97 && proj.y.abs()<0.97 && (0.0..1.0).contains(&proj.z);
                let found=on[idx]>off[idx].saturating_add(12) && on[idx]>on[idx+1].saturating_add(12);
                let film=movie[idx]>off[idx].saturating_add(12) && movie[idx]>movie[idx+1].saturating_add(12);
                stats[0]+=usize::from(inside);
                stats[1]+=usize::from(inside&&found);
                stats[2]+=usize::from(!inside&&found);
                stats[3]+=usize::from(inside&&!found);
                stats[4]+=usize::from(inside&&film);
            }}
            eprintln!("{name}: truth/TP/FP/FN/movie TP {stats:?}");
            assert!(stats[0]>30,"fixture must contain visible reflection pixels");
            assert!(stats[1]*100 >= stats[0]*80, "{name}: insufficient preview reflection coverage");
            assert!(stats[2]*5 <= stats[0], "{name}: too many false reflected pixels");
            assert!(stats[4]*100 >= stats[0]*80, "{name}: sampled export lost reflections");
            for y in 0..size[1] {for x in 0..size[0] {
                if x>=gate[0] && x<gate[0]+gate[2] && y>=gate[1] && y<gate[1]+gate[3] {continue;}
                let k=((y*size[0]+x)*4) as usize;
                assert_eq!(&on[k..k+4],&off[k..k+4],"SSR must not paint letterbox pixels");
                assert_eq!(&movie[k..k+4],&off[k..k+4],"SSR shutter must not paint letterbox pixels");
            }}
        }
        // The material map is sampled with its own UVs, and cutout/unlit/
        // transparent state must not inject a mirror into the post stack.
        view.projection=Projection::Perspective;
        view.fov_deg=35.;
        view.sensor_aspect=None;
        let map=|name:&str,width:u32,rgba:Vec<u8>| crate::mesh::TextureMap {
            image:std::sync::Arc::new(crate::mesh::ImportedImage {name:name.into(),width,height:1,rgba}),
            tex_coord:0,uv_transform:glam::Affine2::IDENTITY,
            wrap_u:crate::mesh::Wrap::Clamp,wrap_v:crate::mesh::Wrap::Clamp,
            min_linear:false,mag_linear:false,mip_linear:None,
        };
        for (uv,vertex) in floor_data.uvs.iter_mut().zip(&floor_data.vertices) {
            let p=vertex.position;
            let coord=[(p[0]+5.)/10.,(p[2]+5.)/10.];
            uv.metal_rough=coord;
            uv.normal=coord;
        }
        let mut patterned=floor_data.clone();
        patterned.materials[0].roughness=1.;
        patterned.materials[0].metal_rough_texture=Some(map("split roughness",2,vec![255,18,0,255,255,230,0,255]));
        let patterned_gpu=view.upload(&patterned);
        let read=|v:&mut Viewport, mesh:&GpuMesh, strength:f32, max:f32, samples:usize| -> anyhow::Result<Vec<u8>> {
            v.display_grade.ssr=strength;
            v.display_grade.ssr_max_roughness=max;
            let instances=[mesh,&card].map(|mesh|Instance{mesh,transform:Mat4::IDENTITY,selected:false});
            if samples==1 {v.render(size,&camera,&instances);}
            else {for i in 0..samples {v.render_movie_sample(size,&camera,&instances,Some((i,samples)));}}
            let mut out=Vec::new();v.read_rgba(size,&mut None,&mut out)?;Ok(out)
        };
        for msaa in [false,true] {
            view.msaa4=msaa;
            let off=read(&mut view,&patterned_gpu,0.,0.6,1)?;
            assert_eq!(view.target.surface.size,[1,1]);
            let enabled=read(&mut view,&patterned_gpu,1.,0.6,1)?;
            assert_eq!(view.target.surface.size,size);
            let zero=read(&mut view,&patterned_gpu,1.,0.,1)?;
            assert_eq!(off,zero,"zero max roughness must disable all rays");
            assert_eq!(view.target.surface.size,[1,1]);
            let all=read(&mut view,&patterned_gpu,1.,1.,1)?;
            let film_off=read(&mut view,&patterned_gpu,0.,0.6,4)?;
            let film_on=read(&mut view,&patterned_gpu,1.,0.6,4)?;
            let mut counts=[0usize;6];
            for y in 1..size[1]-1 {for x in 1..size[0]-1 {
                let ndc=glam::Vec2::new(2.*(x as f32+0.5)/size[0] as f32-1.,1.-2.*(y as f32+0.5)/size[1] as f32);
                let (o,d)=camera.ray_for(size[0] as f32/size[1] as f32,ndc,view.view_config());
                let t=-o.y/d.y;
                let p=o+d*t;
                if t<=0. || p.x.abs()<0.05 || p.x.abs()>4.8 || p.z.abs()>4.8 {continue;}
                let idx=((y*size[0]+x)*4) as usize;
                if off[idx]>8 || film_off[idx]>8 {continue;}
                let side=usize::from(p.x>0.);
                counts[side]+=usize::from(enabled[idx]>off[idx].saturating_add(12));
                counts[2+side]+=usize::from(all[idx]>off[idx].saturating_add(12));
                counts[4+side]+=usize::from(film_on[idx]>film_off[idx].saturating_add(12));
            }}
            eprintln!("SSR split roughness MSAA {msaa}: polished/matte, open threshold, sampled export {counts:?}");
            assert!(counts[0]>200 && counts[1]==0 && counts[3]>100 &&
                counts[4]>200 && counts[5]==0,"map and maximum roughness must agree in both paths");
        }
        view.msaa4=false;
        let glossy=view.upload(&floor_data);
        let flat=read(&mut view,&glossy,1.,0.6,1)?;
        let mut tilted=floor_data.clone();
        tilted.materials[0].normal_texture=Some(map("tilted normal",1,vec![185,128,241,255]));
        let tilted_gpu=view.upload(&tilted);
        let angled=read(&mut view,&tilted_gpu,1.,0.6,1)?;
        let changes=flat.chunks_exact(4).zip(angled.chunks_exact(4)).filter(|(a,b)| a[0].abs_diff(b[0])>12).count();
        eprintln!("SSR mapped normal changes {changes} pixels");
        assert!(changes>200,"normal map did not redirect the ray");
        // Two unresolved opposing normals average to an upright direction
        // but their effective roughness (>0.4) excludes mirror-like SSR.
        let mut ridges = floor_data.clone();
        let texels = [51, 128, 230, 255, 204, 128, 230, 255].repeat(512);
        ridges.materials[0].normal_texture = Some(crate::mesh::TextureMap {
            min_linear: true, mag_linear: true, mip_linear: Some(true),
            ..map("subpixel ridges", 1024, texels)
        });
        let ridged = view.upload(&ridges);
        ridges.materials[0].normal_scale = 0.;
        let smooth = view.upload(&ridges);
        for samples in [1, 4] {
            let off = read(&mut view, &ridged, 0., 0.4, samples)?;
            let filtered = read(&mut view, &ridged, 1., 0.4, samples)?;
            let bypass = read(&mut view, &smooth, 1., 0.4, samples)?;
            let hits = |frame: &[u8]| frame.chunks_exact(4).zip(off.chunks_exact(4))
                .filter(|(a, b)| a[0] > b[0].saturating_add(12)).count();
            eprintln!("SSR at {samples} sample(s): zero scale {}, filtered {}", hits(&bypass), hits(&filtered));
            assert!(hits(&bypass) > 200 && hits(&filtered) == 0);
        }
        let mut metal_data=floor_data.clone();
        for vertex in &mut metal_data.vertices {vertex.color=[0.35;3];}
        let dielectric=view.upload(&metal_data);
        metal_data.materials[0].metallic=1.;
        let metal=view.upload(&metal_data);
        let energy=|v:&mut Viewport,m:&GpuMesh| -> anyhow::Result<u64> {
            let off=read(v,m,0.,0.6,1)?;
            let on=read(v,m,1.,0.6,1)?;
            Ok(off.chunks_exact(4).zip(on.chunks_exact(4)).map(|(a,b)|
                u64::from(b[0].saturating_sub(a[0]))).sum())
        };
        let d=energy(&mut view,&dielectric)?;
        let m=energy(&mut view,&metal)?;
        let direct_off=read(&mut view,&dielectric,0.,0.6,1)?;
        let direct_on=read(&mut view,&dielectric,1.,0.6,1)?;
        assert!(direct_off.iter().zip(&direct_on).all(|(a,b)|b>=a),
            "a black/colored reflection must never darken unrelated diffuse without an environment lobe");
        eprintln!("SSR dielectric vs metal red energy {d} -> {m}");
        assert!(m>d*2 && d>100);
        let mut unlit_data=floor_data.clone();
        unlit_data.materials[0].unlit=true;
        let unlit=view.upload(&unlit_data);
        assert_eq!(read(&mut view,&unlit,0.,0.6,1)?,read(&mut view,&unlit,1.,0.6,1)?);
        // A cutout with fully discarded alpha must leave the underlying
        // reflection unchanged; a visible blend overlay must suppress it.
        let mut overlay=floor_data.clone();
        for vertex in &mut overlay.vertices { vertex.position[1]+=0.02; }
        overlay.materials[0].base_color[3]=0.;
        overlay.materials[0].alpha_cutoff=Some(0.5);
        let masked=view.upload(&overlay);
        overlay.materials[0].alpha_cutoff=None;
        overlay.materials[0].alpha_blend=true;
        overlay.materials[0].base_color[3]=0.5;
        let transparent=view.upload(&overlay);
        let capture_overlay=|v:&mut Viewport, overlay:&GpuMesh, strength:f32| -> anyhow::Result<Vec<u8>> {
            v.display_grade.ssr=strength;
            v.display_grade.ssr_max_roughness=0.6;
            let instances=[&glossy,&card,overlay].map(|mesh|Instance{mesh,transform:Mat4::IDENTITY,selected:false});
            v.render(size,&camera,&instances);
            let mut bytes=Vec::new(); v.read_rgba(size,&mut None,&mut bytes)?;Ok(bytes)
        };
        assert_eq!(capture_overlay(&mut view,&masked,1.)?,flat,"discarded cutout changed SSR");
        assert_eq!(capture_overlay(&mut view,&transparent,0.)?,capture_overlay(&mut view,&transparent,1.)?,
            "visible transparent layer should not inherit opaque SSR");
        // The visible screen sample equal to the probe must be neutral. A
        // black hit must match the same room with only its directional cube
        // zeroed; the SH diffuse irradiance and multiple scatter remain.
        use crate::room_light::{cube::Cube,Bounds,Probe,ProbeSet,EDGE};
        let grey_cube=Cube::capture(EDGE, |_|Vec3::splat(0.5));
        let black_cube=Cube::capture(EDGE, |_|Vec3::ZERO);
        let make_probe=|cube:&Cube| std::sync::Arc::new(ProbeSet{probes:vec![Probe{
            bounds:Bounds{centre:Vec3::ZERO,half:Vec3::splat(8.)},
            sh:grey_cube.diffuse(),spatial:None,sample_origins:None,visibility:None,
            reflection_depth:false,mips:cube.mips(),
        }]});
        let grey_probe=make_probe(&grey_cube);
        let black_probe=make_probe(&black_cube);
        let mut receiver_data=floor_data.clone();
        for vertex in &mut receiver_data.vertices {vertex.color=[0.35;3];}
        let receiver=view.upload(&receiver_data);
        let mut source=quad([[-0.9,0.3,-2.],[0.9,0.3,-2.],[0.9,1.8,-2.],[-0.9,1.8,-2.]], [0.,0.,1.], [1.;3]);
        source.uvs=vec![TexCoords::default();6];
        source.primitives=vec![crate::mesh::Primitive{first:0,count:6,material:0}];
        source.materials=floor_data.materials.clone();
        source.materials[0].unlit=true;
        source.materials[0].base_color=[0.5,0.5,0.5,1.];
        let grey_source=view.upload(&source);
        source.materials[0].base_color=[0.,0.,0.,1.];
        let black_source=view.upload(&source);
        view.unlit=false;
        view.msaa4=false;
        view.display_grade.ssr_max_roughness=0.6;
        let probe_capture=|v:&mut Viewport,source:&GpuMesh,probe:std::sync::Arc<ProbeSet>,strength:f32,samples:usize|->anyhow::Result<Vec<u8>> {
            v.set_room_lighting(Some(probe));
            v.display_grade.ssr=strength;
            let instances=[&receiver,source].map(|mesh|Instance{mesh,transform:Mat4::IDENTITY,selected:false});
            if samples==1 {v.render(size,&camera,&instances);}
            else {for i in 0..samples {v.render_movie_sample(size,&camera,&instances,Some((i,samples)));}}
            let mut bytes=Vec::new();v.read_rgba(size,&mut None,&mut bytes)?;Ok(bytes)
        };
        for samples in [1,4] {
            let grey_off=probe_capture(&mut view,&grey_source,grey_probe.clone(),0.,samples)?;
            let grey_on=probe_capture(&mut view,&grey_source,grey_probe.clone(),1.,samples)?;
            let black_off=probe_capture(&mut view,&black_source,grey_probe.clone(),0.,samples)?;
            let black_on=probe_capture(&mut view,&black_source,grey_probe.clone(),1.,samples)?;
            let expected=probe_capture(&mut view,&black_source,black_probe.clone(),0.,samples)?;
            let aspect=size[0] as f32/size[1] as f32;
            let clip=camera.matrix_for(aspect,view.view_config());
            let mut count=0usize;
            let mut neutral=0usize;
            let mut replaced=0usize;
            let mut err_before=0u64;
            let mut err_after=0u64;
            for y in 1..size[1]-1 {for x in 1..size[0]-1 {
                let ndc=glam::Vec2::new(2.*(x as f32+0.5)/size[0] as f32-1.,1.-2.*(y as f32+0.5)/size[1] as f32);
                let (o,d)=camera.ray_for(aspect,ndc,view.view_config());
                let t=-o.y/d.y;
                let p=o+d*t;
                let r=Vec3::new(d.x,-d.y,d.z);
                let travel=(-2.-p.z)/r.z;
                let hit=p+r*travel;
                let projection=clip.project_point3(hit);
                let direct_t=(-2.-o.z)/d.z;
                let direct=o+d*direct_t;
                if t<=0. || travel<=0. || hit.x.abs()>0.65 || hit.y<0.55 || hit.y>1.55
                    || projection.x.abs()>0.88 || projection.y.abs()>0.88 ||
                    (direct_t>0. && direct_t<t && direct.x.abs()<0.9 && direct.y>0.3 && direct.y<1.8) {continue;}
                let k=((y*size[0]+x)*4) as usize;
                let error=|a:&[u8],b:&[u8]| (0..3).map(|i|a[k+i].abs_diff(b[k+i])).max().unwrap();
                if error(&black_off,&expected)<3 {continue;}
                count+=1;
                neutral+=usize::from(error(&grey_on,&grey_off)<=1);
                replaced+=usize::from(error(&black_on,&expected)<=2);
                err_before+=u64::from(error(&black_off,&expected));
                err_after+=u64::from(error(&black_on,&expected));
            }}
            eprintln!("SSR directional replacement {samples} sample: {count} checked, neutral {neutral}, black replacement {replaced}; error {err_before} -> {err_after}");
            assert!(count>100 && neutral*100>=count*90 && replaced*100>=count*80 &&
                err_after*4<err_before,"SSR must replace directionally reflected energy without removing diffuse");
        }
        view.set_room_lighting(None);
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn sixteen_export_samples_resolve_a_moving_subpixel_edge() {
        let state = gpu_fixture();
        eprintln!("Export AA adapter: {:?}", state.adapter.get_info());
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        viewport.unlit = true;
        let mut camera = OrbitCamera {
            target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0.,
        };
        let mesh = viewport.upload(&Mesh {
            vertices: [
                [-2., -1., 0.], [0., -1., 0.], [0., 1., 0.],
                [-2., -1., 0.], [0., 1., 0.], [-2., 1., 0.],
            ].into_iter().map(|position| Vertex {
                position, normal: [0., 0., 1.], color: [1., 0., 0.],
            }).collect(),
            ..Mesh::default()
        });
        let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
        let pixel_span = camera.basis(viewport.view_config()).vertical_half * 2. * camera.distance / 64.;
        let read_edge = |v: &Viewport| read64(&state, v)[(32 * 64 + 32) * 4];
        let mut baseline = Vec::new();
        let mut accumulated = Vec::new();
        // Slide the edge across one pixel. Each frame freezes the pose for all samples.
        for step in 0..8 {
            camera.target.x = -(step as f32 + 0.5) * pixel_span / 8.;
            viewport.render_movie_sample([64, 64], &camera, &instances, None);
            baseline.push(read_edge(&viewport));
            for i in 0..16 {
                viewport.render_movie_sample([64, 64], &camera, &instances, Some((i, 16)));
            }
            accumulated.push(read_edge(&viewport));
        }
        eprintln!("1 sample: {baseline:?}; 16 samples: {accumulated:?}");
        baseline.dedup();
        assert_eq!(baseline.len(), 2, "one sample should step across the edge");
        assert!(accumulated.windows(2).all(|pair| pair[0] < pair[1]),
            "16 samples should resolve each subpixel camera step");
    }

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn bloom_small_emitter_resolution_and_phase_stability() -> anyhow::Result<()> {
        let gpu = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Bloom adapter: {:?}", gpu.adapter.get_info());
        let mut v = Viewport::new_capture(&gpu);
        v.show_grid = false;
        v.unlit = true;
        v.exposure_ev = 4.;
        v.display_grade.bloom_taps = 24;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let panel = |value: f32| v.upload(&Mesh {
            vertices: [
                [-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0.5, 0.5, 0.],
                [-0.5, -0.5, 0.], [0.5, 0.5, 0.], [-0.5, 0.5, 0.],
            ].into_iter().map(|position| Vertex {
                position, normal: [0., 0., 1.], color: [value; 3],
            }).collect(),
            ..Mesh::default()
        });
        let emitter = panel(1.);
        let matte = panel(0.02);
        let unit = 2. * camera.distance * camera.basis(v.view_config()).vertical_half / 256.;
        let mut template = vec![];
        for (side, center_offset) in [(256u32, 0.), (512, 0.), (256, 1.)] {
            let samples = [
                Instance { mesh: &matte, transform:
                    Mat4::from_translation(Vec3::new(0., 0., -0.5)) *
                    Mat4::from_scale(Vec3::new(20., 20., 1.)), selected: false },
                Instance { mesh: &emitter, transform:
                    Mat4::from_translation(Vec3::new(center_offset * unit, 0., 0.)) *
                    Mat4::from_scale(Vec3::new(4. * unit, 4. * unit, 1.)), selected: false },
            ];
            let mut staging = None;
            let mut off = Vec::new();
            let mut on = Vec::new();
            v.display_grade.bloom = 0.;
            v.render([side, side], &camera, &samples);
            v.read_rgba([side, side], &mut staging, &mut off)?;
            v.display_grade.bloom = 1.;
            v.render([side, side], &camera, &samples);
            v.read_rgba([side, side], &mut staging, &mut on)?;
            let delta = |x: i32, y: i32| {
                let center = side as i32 / 2;
                let i = ((center + y) * side as i32 + center + x) as usize * 4;
                on[i].saturating_sub(off[i]) as f32
            };
            let scale = side as i32 / 256;
            let profile: Vec<_> = [4, 6, 8, 12, 16, 24, 32].into_iter().map(|r| {
                let (x, y) = (r * scale, r * scale);
                let c = center_offset as i32 * scale;
                (delta(c + x, 0) + delta(c - x, 0) + delta(c, y) + delta(c, -y)) * 0.25
            }).collect();
            eprintln!("{side}px, center offset {center_offset}: {profile:?}");
            assert!(profile[0] >= 8. && profile[3] > 0. && profile[6] <= 3.,
                "a small emitter needs a local halo, not global glow: {profile:?}");
            assert!(profile.windows(2).all(|pair| pair[1] <= pair[0] + 1.),
                "halo should decay away from emitter without separated rings: {profile:?}");
            assert_eq!(delta(-80 * scale, 45 * scale), 0., "matte midtone must not glow");
            if template.is_empty() {
                template = profile;
            } else {
                let differences = profile.iter().zip(&template).map(|(a, b)| (a - b).abs());
                assert!(differences.clone().fold(0., f32::max) <= 6.,
                    "resolution or pixel-phase shift changed normalized halo: {profile:?} vs {template:?}");
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn hdr_bloom_spreads_bright_pixels_in_preview_and_shutter_resolve() {
        let state = gpu_fixture();
        let mut viewport = Viewport::new_capture(&state);
        viewport.show_grid = false;
        viewport.unlit = true;
        viewport.exposure_ev = 3.;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let mesh = viewport.upload(&Mesh {
            vertices: [
                [-0.2, -0.7, 0.], [0.2, -0.7, 0.], [0.2, 0.7, 0.],
                [-0.2, -0.7, 0.], [0.2, 0.7, 0.], [-0.2, 0.7, 0.],
            ].into_iter().map(|position| Vertex { position, normal: [0., 0., 1.], color: [1.; 3] })
                .collect(),
            ..Mesh::default()
        });
        let draw = |v: &mut Viewport, temporal| {
            v.render_temporal([64, 64], &camera, &[Instance {
                mesh: &mesh, transform: Mat4::IDENTITY, selected: false,
            }], temporal);
        };
        draw(&mut viewport, None);
        let clean = read64(&state, &viewport);
        viewport.display_grade.bloom = 1.;
        draw(&mut viewport, None);
        let glowed = read64(&state, &viewport);
        let at = |x: usize| (32 * 64 + x) * 4;
        assert!((24..30).any(|x| glowed[at(x)] > clean[at(x)].saturating_add(20)),
            "bright source should spread into adjacent pixels");
        assert_eq!(glowed[at(5)], clean[at(5)]);
        draw(&mut viewport, Some((0, 2)));
        draw(&mut viewport, Some((1, 2)));
        let capture = read64(&state, &viewport);
        let max_delta = capture.iter().zip(&glowed)
            .map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        // The composite passes through an additional f16 blend/rounding stage.
        assert!(max_delta <= 1, "stationary preview and capture differ by {max_delta} sRGB codes");
        viewport.display_grade.bloom_taps = 4;
        draw(&mut viewport, None);
        let compact = read64(&state, &viewport);
        assert!((24..29).any(|x| glowed[at(x)] > compact[at(x)].saturating_add(10)),
            "wider bloom reaches beyond the cheaper filter");
        viewport.display_grade.bloom_taps = 24;
        draw(&mut viewport, None);
        let wide = read64(&state, &viewport);
        assert!((20..28).any(|x| wide[at(x)] > glowed[at(x)].saturating_add(5)),
            "the Cinematic preview budget adds a wider halo");
        viewport.display_grade.bloom_threshold = 16.;
        draw(&mut viewport, None);
        assert_eq!(read64(&state, &viewport), clean, "threshold suppresses sub-threshold scenery");
        // Pulse at linear luminance 8 for one of two equal samples. Its
        // mean luminance is only 4; a threshold of 6 must not erase the halo.
        viewport.display_grade.bloom_threshold = 6.;
        let draw_pulse = |v: &mut Viewport| {
            draw(v, Some((0, 2)));
            v.render_temporal([64, 64], &camera, &[], Some((1, 2)));
        };
        draw_pulse(&mut viewport);
        let pulse = read64(&state, &viewport);
        viewport.display_grade.bloom = 0.;
        draw_pulse(&mut viewport);
        let pulse_off = read64(&state, &viewport);
        let halo_delta = (20..30).map(|x| pulse[at(x)].saturating_sub(pulse_off[at(x)]))
            .max().unwrap();
        eprintln!("stationary max delta: {max_delta}; pulse halo delta: {halo_delta}");
        assert!(halo_delta > 8,
            "bloom from one subframe survives threshold on the lower-average frame");
        assert_eq!(pulse[at(5)], pulse_off[at(5)]);

    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn aces_sdr_matches_reference_in_preview_and_movie_resolve() {
        let state = gpu_fixture();
        let mut v = Viewport::new(&state);
        let mut movie = Viewport::new_capture(&state);
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        for viewport in [&mut v, &mut movie] {
            viewport.show_grid = false;
            viewport.unlit = true;
            viewport.display_grade.aces_sdr = true;
            viewport.display_grade.filmic = true; // ACES overrides the legacy flag.
        }
        // Reference bytes from OCIO 2.4.2, ACES 1.3 CG, sRGB SDR view.
        // Inspect actual output attachment bytes, so a double encode fails.
        for (color, expected) in [
            ([0.18; 3], [91u8; 3]),
            ([1.0; 3], [207; 3]),
            ([4.0; 3], [244; 3]),
            ([16.0; 3], [255; 3]),
            ([4.0, 0.5, 0.1], [255, 190, 105]),
            ([0.03, 0.17, 0.9], [0, 88, 203]),
        ] {
            let mesh = Mesh {
                vertices: [
                    [-2., -2., 0.], [2., -2., 0.], [2., 2., 0.],
                    [-2., -2., 0.], [2., 2., 0.], [-2., 2., 0.],
                ].into_iter().map(|position| Vertex {
                    position, normal: [0., 0., 1.], color,
                }).collect(),
                ..Mesh::default()
            };
            let g = v.upload(&mesh);
            let m = movie.upload(&mesh);
            v.render([64, 64], &camera, &[Instance {
                mesh: &g, transform: Mat4::IDENTITY, selected: false,
            }]);
            for i in 0..2 {
                movie.render_temporal([64, 64], &camera, &[Instance {
                    mesh: &m, transform: Mat4::IDENTITY, selected: false,
                }], Some((i, 2)));
            }
            let preview = read64(&state, &v);
            let exported = read64(&state, &movie);
            let center = (32 * 64 + 32) * 4;
            assert_eq!(preview, exported, "ACES must be shared by preview and export");
            assert!(
                preview[center..center + 3].iter().zip(expected)
                    .all(|(value, expected)| value.abs_diff(expected) <= 3),
                "{color:?}: got {:?}, expected {expected:?}", &preview[center..center + 3],
            );
            if color == [1.; 3] {
                let instances = [Instance { mesh: &g, transform: Mat4::IDENTITY, selected: false }];
                v.display_grade.filmic = false;
                v.render([64, 64], &camera, &instances);
                assert_eq!(read64(&state, &v), preview, "ACES never chains the legacy shoulder");
                v.exposure_ev = 2.;
                v.render([64, 64], &camera, &instances);
                assert!(read64(&state, &v)[center].abs_diff(244) <= 3, "+2 EV should match the separate 4.0 patch");
                v.exposure_ev = 0.;
                v.display_grade.filmic = true;
                v.display_grade.aces_sdr = false;
                v.render([64, 64], &camera, &instances);
                assert!(read64(&state, &v)[center].abs_diff(expected[0]) > 5, "legacy Filmic is not ACES");
                v.display_grade.aces_sdr = true;
            }
        }
    }


    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn hdr_lens_flare_follows_bright_source_and_matches_shutter() {
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Lens flare adapter: {:?}", state.adapter.get_info());
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.unlit = true;
        v.exposure_ev = 3.;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let panel = |color| v.upload(&Mesh {
            vertices: [
                [0., -0.5, 0.], [1., -0.5, 0.], [1., 0.5, 0.],
                [0., -0.5, 0.], [1., 0.5, 0.], [0., 0.5, 0.],
            ].into_iter().map(|position| Vertex {
                position, normal: [0., 0., 1.], color,
            }).collect(),
            ..Mesh::default()
        });
        let mesh = panel([1.; 3]);
        let blocker = panel([0.; 3]);
        // Place quads on exact pixel boundaries, even at different depths.
        let slope = camera.basis(v.view_config()).vertical_half / 32.;
        let rect = |left: f32, width: f32, z: f32| {
            let unit = (camera.distance - z) * slope;
            Mat4::from_translation(Vec3::new((left - 32.) * unit, 0., z))
                * Mat4::from_scale(Vec3::new(width * unit, 6. * unit, 1.))
        };
        let lamp = Instance { mesh: &mesh, transform: rect(1., 13., 0.), selected: false };
        let draw = |v: &mut Viewport, temporal| {
            v.render_temporal([64, 64], &camera, &[lamp], temporal);
        };
        draw(&mut v, None);
        let off = read64(&state, &v);
        v.display_grade.lens_flare = 0.6;
        draw(&mut v, None);
        let on = read64(&state, &v);
        let center_byte = |x: usize| (32 * 64 + x) * 4 + 2;
        let delta = |rgba: &[u8], x| rgba[center_byte(x)].saturating_sub(off[center_byte(x)]);
        let ghost_peak = |rgba: &[u8]| (38..56).map(|x| delta(rgba, x)).max().unwrap();
        let peak = ghost_peak(&on);
        assert!(peak >= 12, "bright source did not produce an opposite-side ghost: {peak}");
        draw(&mut v, Some((0, 2)));
        draw(&mut v, Some((1, 2)));
        let parity = read64(&state, &v).iter().zip(&on)
            .map(|(a,b)| a.abs_diff(*b)).max().unwrap();
        assert!(parity <= 1, "stationary HDR preview vs shutter delta: {parity}");
        v.display_grade.lens_flare_threshold = 16.;
        draw(&mut v, None);
        assert!(read64(&state, &v) == off, "sub-threshold input should match disabled flare");
        v.display_grade.lens_flare_threshold = 2.;
        v.display_grade.lens_flare = 0.15;
        draw(&mut v, None);
        let dim = ghost_peak(&read64(&state, &v));
        assert!(dim > 0 && dim < peak, "adjustable ghost intensity: {dim} vs {peak}");

        // Pixel 14 borders the lamp but sits outside the nearest green ghost.
        v.display_grade.lens_flare = 0.;
        v.display_grade.bloom = 1.;
        draw(&mut v, None);
        let bloom = read64(&state, &v);
        let halo = delta(&bloom, 14);
        assert!(halo >= 12 && ghost_peak(&bloom) == 0 && delta(&on, 14) == 0);
        v.display_grade.lens_flare = 0.6;
        draw(&mut v, None);
        let both = read64(&state, &v);
        assert_eq!((delta(&both, 14), ghost_peak(&both)), (halo, peak));
        v.display_grade.bloom = 0.;

        // Lens dirt only scatters a qualifying bloom signal, and stays
        // frame-stable across the stationary shutter path.
        v.display_grade.lens_flare = 0.;
        v.display_grade.lens_dirt = 2.;
        draw(&mut v, None);
        assert_eq!(read64(&state, &v), off, "no bloom means no lens dirt");
        v.display_grade.bloom = 1.;
        draw(&mut v, None);
        let dusty = read64(&state, &v);
        assert_ne!(dusty, bloom, "bright sources illuminate lens dirt");
        assert_eq!(dusty, read64(&state, &v));
        draw(&mut v, Some((0, 2)));
        draw(&mut v, Some((1, 2)));
        let parity = read64(&state, &v).iter().zip(&dusty)
            .map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(parity <= 1, "lens dirt preview/shutter delta: {parity}");
        v.display_grade.lens_dirt = 0.;
        v.display_grade.bloom = 0.;
        v.display_grade.pixelation = 128.;
        draw(&mut v, None);
        let pixelated = read64(&state, &v);
        assert_ne!(pixelated, off, "pixelation must change a visible edge");
        assert_eq!(pixelated[center_byte(8)], pixelated[center_byte(15)], "shared 8px block");
        draw(&mut v, Some((0, 2)));
        draw(&mut v, Some((1, 2)));
        let parity = read64(&state, &v).iter().zip(&pixelated)
            .map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(parity <= 1, "pixelation preview/shutter delta: {parity}");
        v.display_grade.pixelation = 0.;
        // The bloom source above is intentionally clipped in SDR. Lower
        // exposure so an intermediate outline step can be measured.
        v.exposure_ev = -1.;
        draw(&mut v, None);
        let outline_off = read64(&state, &v);
        v.display_grade.outline = 1.;
        draw(&mut v, None);
        let outlined = read64(&state, &v);
        assert!(outlined[center_byte(13)] + 32 < outline_off[center_byte(13)], "outline darkens the foreground edge");
        for x in [4, 8, 14, 30] {
            assert_eq!(outlined[center_byte(x)], outline_off[center_byte(x)], "no ink away from the foreground edge at {x}");
        }
        v.display_grade.outline = 0.5;
        draw(&mut v, None);
        let half = read64(&state, &v)[center_byte(13)];
        assert!(half > outlined[center_byte(13)] && half < outline_off[center_byte(13)], "intermediate ink intensity: {half}");
        v.display_grade.outline = 1.;
        draw(&mut v, Some((0, 2)));
        draw(&mut v, Some((1, 2)));
        let parity = read64(&state, &v).iter().zip(&outlined)
            .map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(parity <= 1, "depth outline preview/shutter delta: {parity}");
        v.display_grade.outline = 0.;
        v.exposure_ev = 3.;
        v.display_grade.lens_flare = 0.6;

        // Opaque foreground geometry hides progressively more of the lamp.
        let energy = |rgba: &[u8]| (38..56).map(|x| u32::from(delta(rgba, x))).sum::<u32>();
        let masked = [7., 14.].map(|width| {
            let screen = Instance { mesh: &blocker, transform: rect(0., width, 2.), selected: false };
            v.render([64, 64], &camera, &[lamp, screen]);
            energy(&read64(&state, &v))
        });
        assert!(energy(&on) > masked[0] && masked[0] > 0 && masked[1] == 0,
            "occluded ghost energy: {} -> {masked:?}", energy(&on));

        // The first three positions show the same three lit columns: the
        // ghost must fade *before* the lens clips any part of the lamp.
        let fade = [7., 1., 0., -5.].map(|left| {
            let strip = Instance { transform: rect(left, 3., 0.), ..lamp };
            v.render([64, 64], &camera, &[strip]);
            ghost_peak(&read64(&state, &v))
        });
        assert!(fade.windows(2).all(|pair| pair[0] > pair[1]) && fade[3] == 0,
            "moving the lamp through the gate should taper its ghosts: {fade:?}");

        // Cut between two cameras without clearing any targets ourselves.
        // The next shot's first four-sample frame must match a clean render.
        let away = OrbitCamera { target: Vec3::X * 4., ..camera };
        let frame = |v: &mut Viewport, cam: &OrbitCamera| {
            for i in 0..4 {
                v.render_movie_sample([64, 64], cam, &[lamp], Some((i, 4)));
            }
            read64(&state, v)
        };
        let clean = frame(&mut v, &away);
        assert_eq!(ghost_peak(&clean), 0);
        assert!(ghost_peak(&frame(&mut v, &camera)) >= 12);
        assert!(frame(&mut v, &away) == clean, "previous shot leaked through the camera cut");
        eprintln!("lens ghost +{peak}, dim +{dim}, halo +{halo}, shutter delta {parity}, \
            occlusion {} -> {masked:?}, edge {fade:?}, shot cut exact", energy(&on));
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn filmic_rolloff_preserves_overbright_highlight_detail() {
        let state = gpu_fixture();
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.unlit = true;
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let mesh = v.upload(&Mesh {
            vertices: [
                [-2., -2., 0.],
                [2., -2., 0.],
                [2., 2., 0.],
                [-2., -2., 0.],
                [2., 2., 0.],
                [-2., 2., 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [1., 0.5, 0.2],
            })
            .collect(),
            ..Mesh::default()
        });
        let sample = |v: &mut Viewport, ev| {
            v.exposure_ev = ev;
            v.render(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &mesh,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            let pixels = read64(&state, v);
            let i = (32 * 64 + 32) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2]]
        };
        assert_eq!(sample(&mut v, 1.)[0], 255);
        assert_eq!(sample(&mut v, 2.)[0], 255);
        v.display_grade.filmic = true;
        let a = sample(&mut v, 1.);
        let b = sample(&mut v, 2.);
        assert!(a[0] < b[0] && b[0] < 255, "{a:?} -> {b:?}");
        v.display_grade.saturation = 0.;
        let mono = sample(&mut v, 2.);
        assert_eq!(mono[0], mono[1]);
        assert_eq!(mono[1], mono[2]);

        v.display_grade = DisplayGrade::default();
        let render_finish = |v: &mut Viewport| {
            v.exposure_ev = -1.;
            v.render(
                [64, 64],
                &camera,
                &[Instance {
                    mesh: &mesh,
                    transform: Mat4::IDENTITY,
                    selected: false,
                }],
            );
            read64(&state, v)
        };
        let clean = render_finish(&mut v);
        v.display_grade.vignette = 0.85;
        let vignetted = render_finish(&mut v);
        let center = (32 * 64 + 32) * 4;
        let corner = (4 * 64 + 4) * 4;
        assert_eq!(vignetted[center], clean[center]);
        assert!(vignetted[corner] + 30 < clean[corner]);
        v.display_grade.film_grain = 1.;
        let grain = render_finish(&mut v);
        assert_ne!(grain, vignetted);
        assert_eq!(render_finish(&mut v), grain);
        v.finish_frame += 1;
        assert_ne!(render_finish(&mut v), grain);
        v.finish_frame -= 1;
        assert_eq!(render_finish(&mut v), grain);
    }

    #[test]
    #[ignore = "native GPU: moving cast-shadow history compared against current-frame reference"]
    fn temporal_shadow_visibility_rejects_moving_shadow_trails() -> anyhow::Result<()> {
        use crate::project::{LightSettings,SceneActor};
        let state=gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("TAA shadow adapter: {:?}",state.adapter.get_info());
        let mut v=Viewport::new(&state);
        v.show_grid=false;v.fov_deg=35.;v.near_clip=Some(0.05);v.far_clip=Some(40.);
        v.apply_shadow_tier(CINEMATIC_SHADOW_TIER);
        let size=[256,160];let cam=OrbitCamera{target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0.};
        let plane=|r:f32,tint:f32|Mesh{vertices:[[-r,-r,0.],[r,-r,0.],[r,r,0.],[-r,-r,0.],[r,r,0.],[-r,r,0.]]
            .map(|position|Vertex{position,normal:[0.,0.,1.],color:[tint;3]}).to_vec(),..Default::default()};
        let receiver=v.upload(&plane(3.,0.65));let caster=v.upload(&plane(0.30,0.12));
        let settings=LightSettings{color:[1.;3],intensity:1.6,range:10.,cone_deg:45.,width:1.,height:1.,
            atmosphere_sun:false,live_shadows:Some(true),shadow_source_size:Some(0.055),contact_shadow_length:None,
            temperature_kelvin:None,spot_inner_cone_deg:None,inverse_square_falloff:false};
        let sun=Vec3::new(0.66,0.22,0.74).normalize();
        let spot=Vec3::new(1.7,0.35,3.4);
        for (case,(key,pose,origin,tilt)) in [
            (SceneActor::DirectionalLight(settings),Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z,sun)),
                sun*1.8,0.),
            (SceneActor::SpotLight(LightSettings{intensity:6.,shadow_source_size:Some(0.25),..settings}),
                Mat4::from_rotation_translation(glam::Quat::from_rotation_arc(Vec3::Z,spot.normalize()),spot),spot*0.45,0.18)
        ].into_iter().enumerate(){
            v.set_scene_effects([(&key,pose)]);
            v.apply_shadow_tier(CINEMATIC_SHADOW_TIER);
            let mut clips=Vec::new();
            for mode in 0..3{
                v.temporal_aa=mode!=0;v.reprojected_taa=mode!=0;v.taa_shadow_rejection=mode==2;
                v.set_camera_taa_context(Some(0),Some((case*10+mode) as u32),Some(0));
                let mut images=Vec::new();let mut reuse=0;
                for frame in 0..20{
                    let shift=(frame as f32-9.)*0.027;
                    let scene=[Instance{mesh:&receiver,transform:Mat4::from_rotation_y(tilt),selected:false},
                        Instance{mesh:&caster,transform:Mat4::from_translation(origin+Vec3::X*shift)*Mat4::from_rotation_z(0.23),selected:false}];
                    v.render(size,&cam,&scene);
                    if let Some(h)=&v.camera_history{
                        reuse+=usize::from(h.reused);
                        assert_eq!(h.shadow_track.is_some(),mode==2);
                    }
                    let mut rgba=Vec::new();v.read_rgba(size,&mut None,&mut rgba)?;images.push(rgba);
                }
                assert_eq!(reuse,if mode==0{0}else{19});
                clips.push(images);
            }
            // No temporal filter is allowed to change the first sample,
            // including the optional MRT beauty shader.
            assert_eq!(clips[0][0],clips[2][0],"signature changed initial beauty");
            let mut err=[0u64;2];let mut moving_pixels=0;
            let mut dark_trails=[0u64;2];let mut bright_trails=[0u64;2];
            for frame in 1..20{for y in 25..135{for x in 24..170{
                let k=(y*256+x)*4;let now=clips[0][frame][k];let last=clips[0][frame-1][k];
                // Central/left wall receiver excludes the near caster itself.
                if now.abs_diff(last)>8{moving_pixels+=1;}
                for i in 0..2{
                    let delta=i32::from(clips[i+1][frame][k])-i32::from(now);
                    err[i]+=u64::from(delta.unsigned_abs());
                    if now>last.saturating_add(8){dark_trails[i]+=u64::from((-delta).max(0) as u32);}
                    if last>now.saturating_add(8){bright_trails[i]+=u64::from(delta.max(0) as u32);}
                }
            }}}
            eprintln!("Moving shadow case {case}: receiver error {err:?}; changed {moving_pixels}; dark trails {dark_trails:?}; bright trails {bright_trails:?}");
            assert!(moving_pixels>100&&err[0]>1000);
            assert!(err[1]*100<err[0]*70,"visibility rejection did not reduce shadow error");
            assert!(dark_trails[1]<=dark_trails[0]&&bright_trails[1]<=bright_trails[0]);
            let stopped=[Instance{mesh:&receiver,transform:Mat4::from_rotation_y(tilt),selected:false},
                Instance{mesh:&caster,transform:Mat4::from_translation(origin+Vec3::X*(10.*0.027))*Mat4::from_rotation_z(0.23),selected:false}];
            assert_eq!(v.camera_history.as_ref().unwrap().shadow_track.as_ref().unwrap().reactive_frames,8);
            for _ in 0..7 {v.render(size,&cam,&stopped);}
            assert_eq!(v.camera_history.as_ref().unwrap().shadow_track.as_ref().unwrap().reactive_frames,1);
        }
        // When disabled the optional targets must be released.
        v.temporal_aa=false;
        v.render(size,&cam,&[Instance{mesh:&receiver,transform:Mat4::IDENTITY,selected:false}]);
        assert!(v.camera_history.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires native GPU; compares PCF coverage at an angled cast-shadow edge"]
    fn fractional_sun_filter_smooths_cast_shadow_without_erasing_it() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Shadow edge adapter: {:?}", state.adapter.get_info());
        let shader = include_str!("shaders/viewport.wgsl");
        let old_shader = shader.replace("const FRACTIONAL_SUN_PCF: bool = true;",
            "const FRACTIONAL_SUN_PCF: bool = false;");
        assert_ne!(old_shader, shader);
        let mut old = Viewport::with_scene_shader(&state, false, &old_shader);
        let mut current = Viewport::new_capture(&state);
        let plane = |r: f32, tint: f32| Mesh {
            vertices: [[-r,-r,0.],[r,-r,0.],[r,r,0.],[-r,-r,0.],[r,r,0.],[-r,r,0.]]
                .into_iter().map(|position| Vertex { position, normal: [0.,0.,1.], color: [tint;3] })
                .collect(),
            ..Mesh::default()
        };
        let receiver = current.upload(&plane(3., 0.65));
        let caster = current.upload(&plane(0.45, 0.11));
        let light = Vec3::new(0.64, 0.35, 0.68).normalize();
        let key = SceneActor::DirectionalLight(LightSettings {
            color: [1.;3], intensity: 1.1, range: 25., cone_deg: 45., width: 1., height: 1.,
            atmosphere_sun: false, live_shadows: Some(true), shadow_source_size: None,
            contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let pose = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, light));
        let camera = OrbitCamera { target: Vec3::new(0., 0., -44.), distance: 48., yaw: 0., pitch: 0., roll: 0., };
        let size = [512, 320];
        let render = |v: &mut Viewport, tier: u32| -> anyhow::Result<Vec<u8>> {
            v.show_grid = false;
            v.set_scene_effects([(&key, pose)]);
            v.scene_effects.display[3] = (tier << 3) as f32;
            v.render(size, &camera, &[
                Instance { mesh: &receiver, transform: Mat4::IDENTITY, selected: false },
                Instance { mesh: &caster, transform: Mat4::from_translation(light * 1.9)
                    * Mat4::from_rotation_z(0.32), selected: false },
            ]);
            let mut rgba = Vec::new();
            v.read_rgba(size, &mut None, &mut rgba)?;
            Ok(rgba)
        };
        let before = render(&mut old, 4)?;
        let after = render(&mut current, 4)?;
        assert_eq!(current.live_sun_edge, 1024);
        let cinematic = render(&mut current, 5)?;
        assert_eq!(current.live_sun_edge, 2048);
        let restored = render(&mut current, 4)?;
        assert_eq!(current.live_sun_edge, 1024);
        assert_eq!(restored, after, "switching back must restore the standard shadow render");
        let pixel = |a: &[u8], x: usize, y: usize| a[(y * size[0] as usize + x) * 4 + 1];
        let levels = |a: &[u8]| (70..250).flat_map(|y| (155..323).map(move |x| pixel(a,x,y)))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(pixel(&cinematic, 256, 160), pixel(&after, 256, 160), "cinematic preserves the shadow core");
        assert_eq!(pixel(&cinematic, 45, 160), pixel(&after, 45, 160), "cinematic preserves lit areas");
        assert_ne!(cinematic, after, "the denser map must change the rendered edge");
        let a = levels(&before);
        let b = levels(&after);
        assert_eq!(pixel(&before, 256, 160), pixel(&after, 256, 160), "shadow core");
        assert_eq!(pixel(&before, 45, 160), pixel(&after, 45, 160), "lit region");
        assert!(pixel(&after, 45, 160) > pixel(&after, 256, 160) + 50, "real shadow remains");
        assert!(b.len() >= a.len() * 2, "distinct edge intensities: {} -> {}", a.len(), b.len());
        eprintln!("Distinct edge intensity levels: {} -> {}", a.len(), b.len());
        if let Some(folder) = std::env::var_os("RUST3D_EDGE_QA") {
            let folder = std::path::PathBuf::from(folder);
            for (label, rgba) in [("Before", before), ("Epic1024", after), ("Cinematic2048", cinematic)] {
                image::save_buffer(folder.join(format!("Shadow Edge {label}.png")),
                    &rgba, size[0], size[1], image::ColorType::Rgba8)?;
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn grazing_sun_keeps_box_faces_lit_without_erasing_cast_shadows() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};

        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Box shadow adapter: {:?}", state.adapter.get_info());
        let current_shader = include_str!("shaders/viewport.wgsl");
        let old_shader = current_shader.replace(
            "let receiver = cross(dpdx(in.world), dpdy(in.world));",
            "let plane = cross(dpdx(in.world), dpdy(in.world)); let receiver = select(vec3<f32>(0.0), plane, is_terrain(in.surface));",
        );
        assert_ne!(old_shader, current_shader);
        let mut prior = Viewport::with_scene_shader(&state, false, &old_shader);
        let mut current = Viewport::new_capture(&state);
        let plane = |r: f32| Mesh {
            vertices: [[-r,-r,0.],[r,-r,0.],[r,r,0.],[-r,-r,0.],[r,r,0.],[-r,r,0.]]
                .into_iter()
                .map(|position| Vertex { position, normal: [0.,0.,1.], color: [0.7;3] })
                .collect(),
            ..Mesh::default()
        };
        let face = current.upload(&plane(3.));
        let caster = current.upload(&plane(0.35));
        let sun = LightSettings {
            color: [1.;3], intensity: 2.0, range: 25., cone_deg: 45., width: 1., height: 1.,
            atmosphere_sun: true, live_shadows: Some(true), shadow_source_size: None,
            contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let camera = OrbitCamera { target: Vec3::new(0., 0., -44.), distance: 48., yaw: 0., pitch: 0., roll: 0., };
        let light_dir = Vec3::new(0.96, 0.18, 0.20).normalize();
        let light = Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z, light_dir));
        let size = [512, 320];
        let capture = |v: &mut Viewport, enabled: bool, angle, occluded: bool| -> anyhow::Result<Vec<u8>> {
            let key = SceneActor::DirectionalLight(LightSettings {
                live_shadows: Some(enabled), shadow_source_size: angle, ..sun
            });
            v.show_grid = false;
            v.set_scene_effects([(&key, light)]);
            let mut instances = vec![Instance { mesh: &face, transform: Mat4::IDENTITY, selected: false }];
            if occluded {
                instances.push(Instance {
                    mesh: &caster,
                    transform: Mat4::from_translation(light_dir * 1.65),
                    selected: false,
                });
            }
            v.render(size, &camera, &instances);
            let mut rgba = Vec::new();
            v.read_rgba(size, &mut None, &mut rgba)?;
            Ok(rgba)
        };
        let reference = capture(&mut current, false, None, false)?;
        let darkened = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4).zip(b.chunks_exact(4))
                .filter(|(a,b)| a[1] > b[1].saturating_add(4)).count()
        };
        for (label, angle) in [("PCF", None), ("PCSS", Some(0.7357))] {
            let before = capture(&mut prior, true, angle, false)?;
            let after = capture(&mut current, true, angle, false)?;
            let real = capture(&mut current, true, angle, true)?;
            let real_off = capture(&mut current, false, angle, true)?;
            let original_acne = darkened(&reference, &before);
            let remaining_acne = darkened(&reference, &after);
            let real_shadow = darkened(&real_off, &real);
            eprintln!("{label}: spurious dark pixels {original_acne} -> {remaining_acne}; real shadow {real_shadow}");
            if let Some(folder) = std::env::var_os("RUST3D_BOX_SHADOW_QA") {
                let folder = std::path::PathBuf::from(folder);
                for (kind, img) in [("before", &before), ("after", &after), ("cast shadow", &real)] {
                    image::save_buffer(folder.join(format!("{label} {kind}.png")), img,
                        size[0],size[1],image::ColorType::Rgba8)?;
                }
            }
            assert!(original_acne > 1000, "{label} did not reproduce self-shadowing");
            assert!(remaining_acne * 10 < original_acne, "{label} failed to remove acne");
            assert!(real_shadow > 150, "{label} removed the real cast shadow");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a GPU adapter and optionally a baseline shader"]
    fn terrain_shadow_taps_keep_planar_hills_lit() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture();
        let mut current = Viewport::new_capture(&state);
        let mut old = std::env::var_os("RUST3D_SHADOW_BASELINE")
            .map(std::fs::read_to_string).transpose()?
            .map(|s| Viewport::with_scene_shader(&state, false, &s));
        let sun = SceneActor::DirectionalLight(LightSettings {
            color: [1.; 3], intensity: 1.5, range: 10., cone_deg: 45.,
            width: 1., height: 1., atmosphere_sun: true, live_shadows: None, shadow_source_size: None, contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let tilt = 0.32;
        let points = [[-60., -60. * tilt, -60.], [-60., -60. * tilt, 60.],
                      [60., 60. * tilt, 60.], [60., 60. * tilt, -60.]];
        let n = Vec3::new(-tilt, 1., 0.).normalize().to_array();
        let mesh = current.upload_landscape(&Mesh {
            name: "Planar hill shadow receiver".into(),
            vertices: [0,1,2,0,2,3].into_iter().map(|i| Vertex {
                position: points[i], normal: n, color: [0.45; 3],
            }).collect(), ..Mesh::default()
        }, false);
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 40., yaw: 0.22, pitch: 0.47, roll: 0., };
        let size = [640, 360];
        let light = Mat4::from_rotation_y(-0.65) * Mat4::from_rotation_x(-0.40);
        let capture = |v: &mut Viewport, tier| -> anyhow::Result<Vec<u8>> {
            v.show_grid = false;
            v.set_scene_effects([(&sun, light)]);
            v.apply_editor_show_flags(true, true, true, 0, tier);
            v.render(size, &camera, &[Instance {mesh: &mesh, transform: Mat4::IDENTITY, selected: false}]);
            let mut rgba = Vec::new();
            v.read_rgba(size, &mut None, &mut rgba)?;
            Ok(rgba)
        };
        let reference = capture(&mut current, 1)?;
        let corrected = capture(&mut current, 5)?;
        let acne = |image: &[u8]| {
            reference.chunks_exact(4).zip(image.chunks_exact(4))
                .filter(|(a,b)| a[1] > b[1].saturating_add(5)).count()
        };
        let remaining = acne(&corrected);
        assert!(remaining < 300, "terrain darkened itself at {remaining} pixels");
        if let Some(old) = &mut old {
            let before = capture(old, 5)?;
            let previous = acne(&before);
            assert!(previous > 1000 && remaining * 10 < previous,
                "did not reproduce or remove terrain bands: {previous} -> {remaining}");
            eprintln!("False dark pixels: {previous} -> {remaining}");
            if let Some(folder) = std::env::var_os("RUST3D_SHADOW_QA") {
                let folder = std::path::PathBuf::from(folder);
                for (label, pixels) in [("Before - terrain shadow bands", before), ("After - corrected terrain shadows", corrected)] {
                    image::save_buffer(folder.join(format!("{label}.png")), &pixels,
                        size[0], size[1], image::ColorType::Rgba8)?;
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn live_sun_moves_with_the_caster_in_preview_and_export() {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture();
        let sun = SceneActor::DirectionalLight(LightSettings {
            color: [1.; 3],
            intensity: 1.1,
            range: 10.,
            cone_deg: 45.,
            width: 1.,
            height: 1.,
            atmosphere_sun: true,
            live_shadows: None,
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let rotation = Mat4::from_rotation_x(-0.45);
        let camera = OrbitCamera {
            target: Vec3::new(0., -0.483, 0.),
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let mut viewport = Viewport::new(&state);
        let mut export = Viewport::new_capture(&state);
        for target in [&mut viewport, &mut export] {
            target.show_grid = false;
            target.set_scene_effects([(&sun, rotation)]);
        }
        let plane = |r: f32| Mesh {
            vertices: [
                [-r, -r, 0.],
                [r, -r, 0.],
                [r, r, 0.],
                [-r, -r, 0.],
                [r, r, 0.],
                [-r, r, 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [0.55; 3],
            })
            .collect(),
            ..Mesh::default()
        };
        let ground = viewport.upload(&plane(2.));
        let caster = viewport.upload(&plane(0.28));
        let sample = |v: &mut Viewport, x| {
            v.render(
                [64, 64],
                &camera,
                &[
                    Instance {
                        mesh: &ground,
                        transform: Mat4::IDENTITY,
                        selected: false,
                    },
                    Instance {
                        mesh: &caster,
                        transform: Mat4::from_translation(Vec3::new(x, 0., 1.)),
                        selected: false,
                    },
                ],
            );
            let pixels = read64(&state, v);
            pixels[(32 * 64 + 32) * 4]
        };
        let shadow = sample(&mut viewport, 0.);
        let lit = sample(&mut viewport, 1.25);
        assert!(
            lit > shadow + 40,
            "moving the caster should reveal sunlight: {shadow} -> {lit}"
        );
        assert_eq!(sample(&mut export, 0.), shadow);
        assert_eq!(sample(&mut export, 1.25), lit);
        assert_eq!(sample(&mut viewport, 0.), shadow);
    }

    #[test]
    #[ignore = "requires a wgpu adapter and image readback"]
    fn cone_clipped_fog_matches_dense_reference_without_more_samples() -> anyhow::Result<()> {
        use crate::project::{FogSettings, LightSettings, SceneActor};
        const SIZE: [u32; 2] = [192, 128];
        let state = gpu_fixture();
        eprintln!("Fog integration adapter: {:?}", state.adapter.get_info());
        let shader = include_str!("shaders/viewport.wgsl");
        // Recreate the previous range-sphere march; only sample placement and
        // reference sample count change. The lighting and grading are shared.
        let clip_start = shader.find("    let extent = chord / range;").unwrap();
        let clip_end = clip_start + shader[clip_start..].find("    let step =").unwrap();
        let mut baseline_shader = shader.to_owned();
        baseline_shader.replace_range(clip_start..clip_end, concat!(
            "    let lo = max(0.0, axial - chord);\n",
            "    let hi = min(distance, axial + chord);\n",
            "    if hi <= lo { return vec3<f32>(0.0); }\n\n",
        ));
        let reference_shader = baseline_shader
            .replacen("let step = (hi - lo) / 24.0;", "let step = (hi - lo) / 384.0;", 1)
            .replacen("index < 24u;", "index < 384u;", 1);
        let mut variants = [
            Viewport::capture_with_shader(&state, &baseline_shader),
            Viewport::new_capture(&state),
            Viewport::capture_with_shader(&state, &reference_shader),
        ];
        let fog = SceneActor::HeightFog(FogSettings {
            density: 0.12, color: [0.03; 3], falloff: 0., sun_scattering: 0., spotlight_scattering: 3.,
        });
        let pose = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::new(2., 0., 0.),
        );
        let mut changed = [0u64; 2];
        let mut error = [0u64; 2];
        let mut staging = None;
        for (case, (yaw, angle, range)) in [(0., 23., 5.), (0.22, 9., 15.), (1.52, 56., 7.)].into_iter().enumerate() {
            let spot = SceneActor::SpotLight(LightSettings {
                color: [1., 0.46, 0.13], intensity: 32., range, cone_deg: angle,
                width: 1., height: 1., atmosphere_sun: false, live_shadows: Some(false),
                shadow_source_size: None, contact_shadow_length: None, temperature_kelvin: None,
                spot_inner_cone_deg: None,
                inverse_square_falloff: false,
            });
            let camera = OrbitCamera { target: Vec3::ZERO, distance: 5., yaw, pitch: 0., roll: 0. };
            let mut frames = [Vec::new(), Vec::new(), Vec::new()];
            for (v, pixels) in variants.iter_mut().zip(&mut frames) {
                v.show_grid = false;
                v.set_scene_effects([(&fog, Mat4::IDENTITY), (&spot, pose)]);
                v.render(SIZE, &camera, &[]);
                v.read_rgba(SIZE, &mut staging, pixels)?;
            }
            for i in 0..2 {
                let mut frame_error = 0u64;
                let mut frame_changed = 0u64;
                for (render, reference) in frames[i].chunks_exact(4).zip(frames[2].chunks_exact(4)) {
                    for channel in 0..3 {
                        let diff = u64::from(render[channel].abs_diff(reference[channel]));
                        frame_changed += u64::from(diff >= 2);
                        frame_error += diff;
                    }
                }
                eprintln!("case {case}, method {i}: absolute RGB error {frame_error}, channel values >=2 off {frame_changed}");
                error[i] += frame_error;
                changed[i] += frame_changed;
            }
            if let Some(dir) = std::env::var_os("RUST3D_FOG_INTEGRATION_PROOF") {
                for (label, pixels) in ["before", "clipped", "reference"].into_iter().zip(&frames) {
                    image::save_buffer(std::path::Path::new(&dir).join(format!("{case}-{label}.png")),
                        pixels, SIZE[0], SIZE[1], image::ColorType::Rgba8)?;
                }
            }
        }
        assert!(error[0] > 0 && error[1] * 2 < error[0], "absolute error: {error:?}");
        assert!(changed[0] > 0 && changed[1] * 2 < changed[0], "visible-sized channel changes: {changed:?}");
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter and image readback"]
    fn refined_fog_shadow_edges_match_dense_reference() -> anyhow::Result<()> {
        use crate::project::{FogSettings, LightSettings, SceneActor};
        const SIZE: [u32; 2] = [256, 192];
        let state = gpu_fixture();
        let shader = include_str!("shaders/viewport.wgsl");
        let basic = shader.replace(
            "const FOG_SHADOW_REFINE_INTERVALS: u32 = 4u;",
            "const FOG_SHADOW_REFINE_INTERVALS: u32 = 0u;",
        );
        assert_ne!(basic, shader);
        let reference = basic
            .replacen("let step = (hi - lo) / 24.0;", "let step = (hi - lo) / 384.0;", 1)
            .replacen("index < 24u;", "index < 384u;", 1);
        let mut views = [
            Viewport::capture_with_shader(&state, &basic),
            Viewport::new_capture(&state),
            Viewport::capture_with_shader(&state, &reference),
        ];
        let fog = SceneActor::HeightFog(FogSettings {
            density: 0.12, color: [0.03; 3], falloff: 0., sun_scattering: 0., spotlight_scattering: 3.,
        });
        let spot = SceneActor::SpotLight(LightSettings {
            color: [1., 0.46, 0.13], intensity: 32., range: 5., cone_deg: 23.,
            width: 1., height: 1., atmosphere_sun: false, live_shadows: Some(true),
            shadow_source_size: None, contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        let light = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::new(2., 0., 0.),
        );
        let caster = views[0].upload(&Mesh {
            vertices: [
                [0., -0.24, -0.7], [0., -0.24, 0.7], [0., 0.24, 0.7],
                [0., -0.24, -0.7], [0., 0.24, 0.7], [0., 0.24, -0.7],
            ].into_iter().map(|position| Vertex {
                position, normal: [1., 0., 0.], color: [0.25; 3],
            }).collect(),
            ..Default::default()
        });
        let mut error = [0u64; 2];
        let mut staging = None;
        for (i, (offset, yaw, tilt)) in [(0., 0., 0.), (0.16, 0.18, 0.45), (-0.12, -0.23, -0.35)].into_iter().enumerate() {
            let camera = OrbitCamera { target: Vec3::ZERO, distance: 5., yaw, pitch: 0., roll: 0. };
            let instance = [Instance {
                mesh: &caster, selected: false,
                transform: Mat4::from_rotation_translation(
                    glam::Quat::from_rotation_x(tilt), Vec3::new(1.1, offset, 0.),
                ),
            }];
            let mut frames = [Vec::new(), Vec::new(), Vec::new()];
            for (view, pixels) in views.iter_mut().zip(&mut frames) {
                view.show_grid = false;
                view.set_scene_effects([(&fog, Mat4::IDENTITY), (&spot, light)]);
                view.render(SIZE, &camera, &instance);
                view.read_rgba(SIZE, &mut staging, pixels)?;
            }
            let errors = [0, 1].map(|mode| {
                frames[mode].chunks_exact(4).zip(frames[2].chunks_exact(4)).map(|(a, b)| {
                    (0..3).map(|ch| u64::from(a[ch].abs_diff(b[ch]))).sum::<u64>()
                }).sum::<u64>()
            });
            eprintln!("Fog shadow case {i}, absolute RGB error before/refined: {errors:?}");
            assert!(errors[1] < errors[0], "refinement must improve each caster pose");
            for j in 0..2 { error[j] += errors[j]; }
            if let Some(dir) = std::env::var_os("RUST3D_FOG_EDGE_PROOF") {
                for (label, pixels) in ["before", "refined", "reference"].into_iter().zip(&frames) {
                    image::save_buffer(std::path::Path::new(&dir).join(format!("{i}-{label}.png")),
                        pixels, SIZE[0], SIZE[1], image::ColorType::Rgba8)?;
                }
            }
        }
        eprintln!("Aggregate RGB error before/refined: {error:?}");
        assert!(error[1] * 4 < error[0] * 3, "target at least 25% less error");
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter and image readback"]
    fn spotlight_fog_is_occluded_in_preview_and_capture() -> anyhow::Result<()> {
        use crate::project::{FogSettings, LightSettings, SceneActor};
        let state = gpu_fixture();
        eprintln!("Spotlight fog adapter: {:?}", state.adapter.get_info());
        let mut preview = Viewport::new(&state);
        let mut capture = Viewport::new_capture(&state);
        preview.show_grid = false;
        capture.show_grid = false;
        let camera = OrbitCamera {
            target: Vec3::ZERO, distance: 5., yaw: 0., pitch: 0., roll: 0.,
        };
        let light = LightSettings {
            color: [1., 0.46, 0.13], intensity: 32., range: 5., cone_deg: 23.,
            width: 1., height: 1., atmosphere_sun: false, live_shadows: Some(true),
            shadow_source_size: None, contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let light_pose = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::new(2., 0., 0.),
        );
        let caster = preview.upload(&Mesh {
            vertices: [
                [0., -0.24, -0.7], [0., -0.24, 0.7], [0., 0.24, 0.7],
                [0., -0.24, -0.7], [0., 0.24, 0.7], [0., 0.24, -0.7],
            ].into_iter().map(|position| Vertex {
                position, normal: [1., 0., 0.], color: [0.25; 3],
            }).collect(),
            ..Default::default()
        });
        let render = |v: &mut Viewport, strength, shadows, caster_y, foreground| -> anyhow::Result<Vec<u8>> {
            let fog = SceneActor::HeightFog(FogSettings {
                density: 0.12, color: [0.03; 3], falloff: 0., sun_scattering: 0., spotlight_scattering: strength,
            });
            let spot = SceneActor::SpotLight(LightSettings { live_shadows: Some(shadows), ..light });
            v.set_scene_effects([(&fog, Mat4::IDENTITY), (&spot, light_pose)]);
            let mut instances = vec![Instance {
                mesh: &caster,
                transform: Mat4::from_translation(Vec3::new(1.1, caster_y, 0.)),
                selected: false,
            }];
            if foreground {
                // Turn the same plane toward the camera well in front of the beam.
                instances.push(Instance {
                    mesh: &caster,
                    transform: Mat4::from_rotation_translation(
                        glam::Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2),
                        Vec3::new(0., 0., 2.),
                    ),
                    selected: false,
                });
            }
            v.render([256, 256], &camera, &instances);
            let mut pixels = Vec::new();
            v.read_rgba([256, 256], &mut None, &mut pixels)?;
            Ok(pixels)
        };
        let flat = render(&mut preview, 0., true, 0., false)?;
        let unshadowed = render(&mut preview, 3., false, 0., false)?;
        let shadowed = render(&mut preview, 3., true, 0., false)?;
        let moved = render(&mut preview, 3., true, 1.5, false)?;
        let capture_shadow = render(&mut capture, 3., true, 0., false)?;
        let capture_unshadowed = render(&mut capture, 3., false, 0., false)?;
        let at = |pixels: &[u8], x: usize, y: usize| pixels[(y * 256 + x) * 4];
        if let Some(dir) = std::env::var_os("RUST3D_FOG_PROOF") {
            for (label, pixels) in [
                ("height-only", &flat), ("unshadowed", &unshadowed),
                ("shadowed", &shadowed), ("caster-moved", &moved),
            ] {
                image::save_buffer(std::path::Path::new(&dir).join(format!("{label}.png")),
                    pixels, 256, 256, image::ColorType::Rgba8)?;
            }
        }
        let center = |pixels: &[u8]| u16::from(at(pixels, 128, 128));
        eprintln!("Center red (height/unshadowed/shadowed/moved) = {:?}",
            [&flat, &unshadowed, &shadowed, &moved].map(|p| center(p)));
        assert!(center(&unshadowed) > center(&flat) + 25);
        assert!(center(&unshadowed) > center(&shadowed) + 25, "caster must block in-scattered light");
        assert_eq!(center(&unshadowed), center(&moved), "moving the caster must reopen the beam");
        let foreground_flat = render(&mut preview, 0., false, 0., true)?;
        let foreground_fog = render(&mut preview, 3., false, 0., true)?;
        assert_eq!(center(&foreground_flat), center(&foreground_fog),
            "the beam must not show through a nearer opaque receiver");
        assert_eq!(shadowed, capture_shadow);
        assert_eq!(unshadowed, capture_unshadowed);

        // A placed orthographic camera also sees the shaft, but the
        // volumetric integral must stop at the opaque foreground.
        for v in [&mut preview, &mut capture] {
            v.projection = Projection::CameraOrthographic { height_m: 5. };
        }
        let off = render(&mut preview, 0., false, 0., false)?;
        let beam = render(&mut preview, 3., false, 0., false)?;
        let blocked = render(&mut preview, 3., true, 0., false)?;
        let foreground = render(&mut preview, 3., false, 0., true)?;
        let front_off = render(&mut preview, 0., false, 0., true)?;
        eprintln!("Orthographic red (off/open/blocked/front/front off) = {:?}",
            [&off, &beam, &blocked, &foreground, &front_off].map(|p| center(p)));
        assert!(center(&beam) > center(&off) + 25);
        assert!(center(&beam) > center(&blocked) + 25);
        assert_eq!(center(&foreground), center(&front_off));
        assert_eq!(at(&beam, 128, 8), at(&off, 128, 8), "outside cone");
        assert!(beam == render(&mut capture, 3., false, 0., false)?);
        assert!(blocked == render(&mut capture, 3., true, 0., false)?);
        Ok(())
    }

    #[test]
    #[ignore = "requires GPU linear readback; compares fractional spotlight shadow coverage"]
    fn fractional_spot_filter_smooths_wall_and_sloped_receiver_shadows() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Spot filter adapter: {:?}", state.adapter.get_info());
        let shader = include_str!("shaders/viewport.wgsl");
        let old_shader = shader.replace("const FRACTIONAL_SPOT_PCF: bool = true;",
            "const FRACTIONAL_SPOT_PCF: bool = false;");
        assert_ne!(old_shader, shader);
        let mut old = Viewport::capture_with_shader(&state, &old_shader);
        let mut current = Viewport::new_capture(&state);
        let plane = |r: f32| Mesh {
            vertices: [[-r,-r,0.],[r,-r,0.],[r,r,0.],[-r,-r,0.],[r,r,0.],[-r,r,0.]]
                .into_iter().map(|position| Vertex { position, normal: [0.,0.,1.], color: [0.55;3] })
                .collect(), ..Mesh::default()
        };
        let receiver = current.upload(&plane(3.));
        let caster = current.upload(&plane(0.23));
        let key = LightSettings {
            color: [1.;3], intensity: 6., range: 10., cone_deg: 45., width: 1., height: 1.,
            atmosphere_sun: false, live_shadows: Some(true), shadow_source_size: None,
            contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None, inverse_square_falloff: false,
        };
        let size = [640, 360];
        for (case, (light, tilt, tier)) in [(Vec3::new(1.7, 0.2, 3.4), 0., 4),
            (Vec3::new(-1.7, 0.35, 3.4), 0.25, 5)].into_iter().enumerate() {
            let pose = Mat4::from_rotation_translation(
                glam::Quat::from_rotation_arc(Vec3::Z, light.normalize()), light);
            let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0. };
            let instances = [
                Instance { mesh: &receiver, transform: Mat4::from_rotation_y(tilt), selected: false },
                Instance { mesh: &caster, transform: Mat4::from_translation(light * 0.45)
                    * Mat4::from_rotation_z(0.31), selected: false },
            ];
            let render = |view: &mut Viewport, shadows: bool, power: f32| -> anyhow::Result<Vec<f32>> {
                view.show_grid = false;
                view.fov_deg = 20.;
                view.msaa4 = case == 1;
                view.set_scene_effects([(&SceneActor::SpotLight(LightSettings {
                    live_shadows: Some(shadows), intensity: power, ..key
                }), pose)]);
                view.apply_shadow_tier(tier);
                view.render(size, &camera, &instances);
                let mut rgba = Vec::new();
                view.read_linear_rgba(size, &mut None, &mut rgba)?;
                Ok(rgba.chunks_exact(8).map(|p|
                    crate::exr::f16_to_f32(u16::from_le_bytes([p[0], p[1]]))).collect())
            };
            let ambient = render(&mut current, false, 0.)?;
            let lit = render(&mut current, false, key.intensity)?;
            let before = render(&mut old, true, key.intensity)?;
            let after = render(&mut current, true, key.intensity)?;
            let coverage = |image: &[f32]| {
                let mut levels = std::collections::BTreeSet::new();
                let mut dark = 0;
                let mut bright = 0;
                for y in 40..320 {
                    for x in 160..480 {
                        let i = y * 640 + x;
                        let direct = lit[i] - ambient[i];
                        if direct <= 0.05 { continue; }
                        let light = ((image[i] - ambient[i]) / direct).clamp(0., 1.);
                        if light < 0.025 { dark += 1; }
                        else if light > 0.975 { bright += 1; }
                        else { levels.insert((light * 100.).round() as u32); }
                    }
                }
                (levels.len(), dark, bright)
            };
            let a = coverage(&before);
            let b = coverage(&after);
            eprintln!("case {case} coverage levels/dark/lit: {a:?} -> {b:?}");
            assert!(a.1 > 100 && a.2 > 100 && b.1 > 100 && b.2 > 100,
                "both shadow core and lit receiver must remain visible");
            assert!(b.0 > a.0 + 12, "more fractional visibility levels required: {a:?} -> {b:?}");
            assert!((a.1 as f32 - b.1 as f32).abs() < a.1 as f32 * 0.1,
                "shadow core area must remain stable");
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn live_spot_shadows_only_its_own_light_in_preview_and_export() {
        use crate::project::{LightSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Shadow test adapter: {:?}", state.adapter.get_info());
        let key = LightSettings {
            color: [1., 0., 0.],
            intensity: 1.6,
            range: 10.,
            cone_deg: 45.,
            width: 1.,
            height: 1.,
            atmosphere_sun: false,
            live_shadows: Some(true),
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let spot = SceneActor::SpotLight(key);
        let disabled = SceneActor::SpotLight(LightSettings { live_shadows: Some(false), ..key });
        let fill = SceneActor::DirectionalLight(LightSettings {
            color: [0., 0., 1.], intensity: 0.6, live_shadows: Some(false), ..key
        });
        let light_pose = Mat4::from_translation(Vec3::new(0., 1., 3.));
        let camera = OrbitCamera {
            target: Vec3::new(0., -0.483, 0.),
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let mut viewport = Viewport::new(&state);
        let mut export = Viewport::new_capture(&state);
        for target in [&mut viewport, &mut export] {
            target.show_grid = false;
            target.set_scene_effects([(&fill, Mat4::IDENTITY), (&spot, light_pose)]);
        }
        let plane = |r: f32| Mesh {
            vertices: [
                [-r, -r, 0.],
                [r, -r, 0.],
                [r, r, 0.],
                [-r, -r, 0.],
                [r, r, 0.],
                [-r, r, 0.],
            ]
            .into_iter()
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                color: [0.55; 3],
            })
            .collect(),
            ..Mesh::default()
        };
        let ground = viewport.upload(&plane(2.));
        let caster = viewport.upload(&plane(0.28));
        let sample = |v: &mut Viewport, x| {
            v.render(
                [64, 64],
                &camera,
                &[
                    Instance {
                        mesh: &ground,
                        transform: Mat4::IDENTITY,
                        selected: false,
                    },
                    Instance {
                        mesh: &caster,
                        transform: Mat4::from_translation(Vec3::new(x, 0., 1.)),
                        selected: false,
                    },
                ],
            );
            let pixels = read64(&state, v);
            let i = (32 * 64 + 32) * 4;
            [pixels[i], pixels[i + 2]]
        };
        let shadow = sample(&mut viewport, 0.);
        let lit = sample(&mut viewport, 1.25);
        assert!(lit[0] > shadow[0] + 35, "expected spot shadow: {shadow:?} -> {lit:?}");
        assert!(shadow[1] > 0);
        assert_eq!(lit[1], shadow[1], "spot occlusion must not dim blue fill");
        assert_eq!(sample(&mut export, 0.), shadow);
        assert_eq!(sample(&mut export, 1.25), lit);

        for target in [&mut viewport, &mut export] {
            assert_eq!(target.live_spot_edge, 512);
            target.apply_shadow_tier(CINEMATIC_SHADOW_TIER);
            let cinema_shadow = sample(target, 0.);
            assert_eq!(target.live_spot_edge, 1024);
            let cinema_lit = sample(target, 1.25);
            assert!(cinema_lit[0] > cinema_shadow[0] + 35);
            assert_eq!(cinema_lit[1], cinema_shadow[1], "blue fill remains unshadowed");
            target.apply_shadow_tier(4);
            assert_eq!(sample(target, 1.25), lit);
            assert_eq!(target.live_spot_edge, 512);
            assert_eq!(sample(target, 0.), shadow);
        }

        // Moving the light invalidates the map even when occluders stay put.
        let moved = Mat4::from_translation(Vec3::new(1.4, 1., 3.));
        viewport.set_scene_effects([(&fill, Mat4::IDENTITY), (&spot, moved)]);
        assert!(sample(&mut viewport, 0.)[0] > shadow[0] + 35);
        viewport.set_scene_effects([(&fill, Mat4::IDENTITY), (&disabled, light_pose)]);
        assert_eq!(sample(&mut viewport, 0.), lit);
        viewport.set_scene_effects([(&fill, Mat4::IDENTITY), (&spot, light_pose)]);
        assert_eq!(sample(&mut viewport, 0.), shadow);

        let directional = SceneActor::DirectionalLight(LightSettings {
            color: [0., 0., 1.], intensity: 0.6, live_shadows: Some(true), ..key
        });
        let aim = Mat4::from_rotation_x(-0.45);
        viewport.set_scene_effects([(&fill, aim), (&spot, light_pose)]);
        let only_spot = sample(&mut viewport, 0.);
        viewport.set_scene_effects([(&directional, aim), (&spot, light_pose)]);
        let both_shadowed = sample(&mut viewport, 0.);
        assert_eq!(both_shadowed[0], only_spot[0]);
        assert!(both_shadowed[1] + 20 < only_spot[1],
            "directional shadow should also darken its own light: {only_spot:?} -> {both_shadowed:?}");
        assert!(viewport.live_sun.previous.is_some() && viewport.live_spot.previous.is_some());
    }

    #[test]
    #[ignore = "requires native wgpu adapter and pixel readback"]
    fn experimental_ambient_occlusion_grounds_visible_contacts_without_self_shadowing() -> anyhow::Result<()> {
        use crate::project::{SceneActor, SceneActorKind};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("AO adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new_capture(&state);
        view.show_grid = false;
        let plane = |radius: f32| Mesh {
            vertices: [[-radius,-radius,0.],[radius,-radius,0.],[radius,radius,0.],[-radius,-radius,0.],[radius,radius,0.],[-radius,radius,0.]]
                .into_iter().map(|position| Vertex {position,normal:[0.,0.,1.],color:[0.7;3]}).collect(),
            ..Mesh::default()
        };
        let floor = view.upload(&plane(1.5));
        let detail = view.upload(&plane(0.12));
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 3., yaw: 0., pitch: 0., roll: 0., };
        let sky = SceneActorKind::SkyLight.settings();
        assert!(matches!(sky, SceneActor::SkyLight(_)));
        view.set_scene_effects([(&sky, Mat4::IDENTITY)]);
        let mut capture = |enabled, include_detail| -> anyhow::Result<Vec<u8>> {
            view.screen_ambient_occlusion = enabled;
            let mut instances = vec![Instance { mesh: &floor, transform: Mat4::IDENTITY, selected: false }];
            if include_detail {
                instances.push(Instance {mesh: &detail, transform: Mat4::from_translation(Vec3::new(0.04,0.,0.12)), selected:false});
            }
            view.render([128,128], &camera, &instances);
            let mut pixels = Vec::new();
            view.read_rgba([128,128], &mut None, &mut pixels)?;
            Ok(pixels)
        };
        assert_eq!(capture(false,false)?,capture(true,false)?);
        let baseline = capture(false,true)?;
        let ao = capture(true,true)?;
        let grounded = baseline.chunks_exact(4).zip(ao.chunks_exact(4)).filter(|(a,b)| a[0] > b[0].saturating_add(2)).count();
        assert!(grounded > 10, "AO must darken the immediate surroundings of the nearer surface, got {grounded}");
        assert_eq!(baseline[0..4], ao[0..4], "distant region not affected");
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter and reads rendered shadow pixels"]
    fn variable_penumbra_and_screen_contact_shadow_pixels() -> anyhow::Result<()> {
        use crate::project::{LightSettings, SceneActor};
        const EDGE: usize = 256;
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Optical shadow test adapter: {:?}", state.adapter.get_info());
        let light = LightSettings {
            color: [1., 0., 0.], intensity: 1.6, range: 10., cone_deg: 45.,
            width: 1., height: 1., atmosphere_sun: false, live_shadows: Some(true),
            shadow_source_size: None, contact_shadow_length: None, temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let fill = SceneActor::DirectionalLight(LightSettings {
            color: [0., 0., 1.], intensity: 0.6, live_shadows: Some(false), ..light
        });
        let pose = Mat4::from_translation(Vec3::new(0., 1., 3.));
        let camera = OrbitCamera {
            target: Vec3::new(0., -0.483, 0.), distance: 4., yaw: 0., pitch: 0.,
            roll: 0.,
        };
        let plane = |r: f32| Mesh {
            vertices: [[-r,-r,0.], [r,-r,0.], [r,r,0.], [-r,-r,0.], [r,r,0.], [-r,r,0.]]
                .into_iter().map(|position| Vertex { position, normal: [0., 0., 1.], color: [0.55; 3] })
                .collect(),
            ..Mesh::default()
        };
        let mut viewport = Viewport::new_capture(&state);
        viewport.apply_shadow_tier(CINEMATIC_SHADOW_TIER);
        viewport.show_grid = false;
        let ground = viewport.upload(&plane(2.));
        let caster = viewport.upload(&plane(0.28));
        let detail = viewport.upload(&plane(0.045));
        let mut staging = None;
        let mut sample = |light, caster, location| -> anyhow::Result<Vec<u8>> {
            let spot = SceneActor::SpotLight(light);
            viewport.set_scene_effects([(&fill, Mat4::IDENTITY), (&spot, pose)]);
            let mut instances = vec![Instance { mesh: &ground, transform: Mat4::IDENTITY, selected: false }];
            if let Some(mesh) = caster {
                instances.push(Instance { mesh, transform: Mat4::from_translation(location), selected: false });
            }
            viewport.render([EDGE as u32; 2], &camera, &instances);
            let mut pixels = Vec::new();
            viewport.read_rgba([EDGE as u32; 2], &mut staging, &mut pixels)?;
            Ok(pixels)
        };

        let lit = sample(light, None, Vec3::ZERO)?;
        let fixed = sample(light, Some(&caster), Vec3::Z)?;
        let with_source = LightSettings { shadow_source_size: Some(0.85), ..light };
        let softened = sample(with_source, Some(&caster), Vec3::Z)?;
        let centre = (EDGE / 2 * EDGE + EDGE / 2) * 4;
        let partial = |pixels: &[u8]| (48..208).filter(|x| {
            let i = (EDGE / 2 * EDGE + x) * 4;
            pixels[i] > fixed[centre] + 12 && pixels[i].saturating_add(12) < lit[i]
        }).count();
        assert!(partial(&softened) > partial(&fixed),
            "area source should broaden the penumbra: {} -> {}", partial(&fixed), partial(&softened));
        assert_eq!(fixed[centre], softened[centre], "umbra should stay dark");
        assert_eq!(lit[centre + 2], softened[centre + 2], "filter must not dim fill");

        let no_maps = LightSettings { live_shadows: Some(false), ..light };
        let contact = LightSettings { contact_shadow_length: Some(0.65), ..no_maps };
        let clear = sample(contact, None, Vec3::ZERO)?;
        assert_eq!(clear, lit, "flat receiver must not self-occlude");
        let position = Vec3::new(0., -0.325, 0.32);
        let no_contact = sample(no_maps, Some(&detail), position)?;
        let grounded = sample(contact, Some(&detail), position)?;
        assert_eq!(no_contact[centre], lit[centre]);
        assert!(grounded[centre] + 20 < no_contact[centre],
            "small visible blocker should cast contact shadow: {} -> {}", no_contact[centre], grounded[centre]);
        assert_eq!(grounded[centre + 2], no_contact[centre + 2], "contact must not dim fill");
        let short = sample(LightSettings { contact_shadow_length: Some(0.10), ..no_maps }, Some(&detail), position)?;
        assert_eq!(short[centre], no_contact[centre], "blocker beyond contact reach");
        // Replay the same layout at 1/65 scale. A 4.92 mm detail must
        // cast into the 10 mm ray, but not into a 2 mm one.
        let scale = 1. / 65.;
        let world = Mat4::from_scale(Vec3::splat(scale));
        let size = [EDGE as u32; 2];
        viewport.temporal_aa = false;
        viewport.near_clip = Some(0.001);
        viewport.far_clip = Some(1.);
        let mut close_up = |offset, length, include_detail, movie| -> anyhow::Result<Vec<u8>> {
            let spot = SceneActor::SpotLight(LightSettings {
                contact_shadow_length: Some(length), ..no_maps
            });
            viewport.set_scene_effects([(&fill, Mat4::IDENTITY),
                (&spot, Mat4::from_translation(pose.w_axis.truncate() * scale))]);
            let mut actors = vec![Instance { mesh: &ground, transform: world, selected: false }];
            if include_detail {
                actors.push(Instance { mesh: &detail, transform: world * Mat4::from_translation(position), selected: false });
            }
            let cam = OrbitCamera { target: (camera.target + Vec3::X * offset) * scale,
                distance: camera.distance * scale, ..camera };
            if movie { viewport.render_movie_sample(size, &cam, &actors, None); }
            else { viewport.render(size, &cam, &actors); }
            let mut pixels = Vec::new();
            viewport.read_rgba(size, &mut staging, &mut pixels)?;
            Ok(pixels)
        };
        assert!(close_up(0., 0., false, false)? == close_up(0., 0.01, false, false)?);
        for x in [-0.01, 0., 0.01] {
            let off = close_up(x, 0., true, false)?;
            let tiny = close_up(x, 0.002, true, false)?;
            let on = close_up(x, 0.01, true, false)?;
            assert_eq!(off[centre], tiny[centre]);
            assert_eq!(off[centre + 2], on[centre + 2]);
            eprintln!("Macro spotlight at {x}: {} to {}", off[centre], on[centre]);
            assert!(off[centre].saturating_sub(on[centre]) > 20);
            assert!(on == close_up(x, 0.01, true, true)?);
        }
        let saved = serde_json::to_string(&LightSettings { contact_shadow_length: Some(0.65), ..with_source })?;
        let restored: LightSettings = serde_json::from_str(&saved)?;
        assert_eq!(restored.contact_shadow_length, Some(0.65));
        assert_eq!(restored.shadow_source_size, Some(0.85));
        Ok(())
    }

    #[test]
    #[ignore = "requires a wgpu adapter and rendered image readback"]
    fn authored_spot_falloff_is_visible_and_legacy_pixels_are_unchanged() -> anyhow::Result<()> {
        use crate::project::{SceneActor, SceneActorKind};
        const EDGE: usize = 256;
        const SIZE: [u32; 2] = [EDGE as u32; 2];
        let state = gpu_fixture();
        eprintln!("Spotlight falloff adapter: {:?}", state.adapter.get_info());
        // Compile the old attenuation expression against the identical scene pipeline.
        let shader = include_str!("shaders/viewport.wgsl");
        let start = shader.find("        let authored_inner = light.shadow_optics.w;").unwrap();
        let end = start + shader[start..].find("    } else if kind == 4.0 {").unwrap();
        let legacy_shader = format!(
            "{}        attenuation *= smoothstep(outer, mix(outer, 1.0, 0.24), face);\n{}",
            &shader[..start], &shader[end..],
        );
        let mut original = Viewport::capture_with_shader(&state, &legacy_shader);
        let mut capture = Viewport::new_capture(&state);
        let mut preview = Viewport::new(&state);
        let SceneActor::SpotLight(mut light) = SceneActorKind::SpotLight.settings()
        else { unreachable!() };
        light.intensity = 6.;
        light.range = 18.;
        light.cone_deg = 30.;
        light.live_shadows = Some(false);
        light.inverse_square_falloff = true;

        let plane = capture.upload(&Mesh {
            vertices: [[-3.,-3.,0.], [3.,-3.,0.], [3.,3.,0.], [-3.,-3.,0.], [3.,3.,0.], [-3.,3.,0.]]
                .into_iter().map(|position| Vertex { position, normal: [0., 0., 1.], color: [0.6; 3] })
                .collect(),
            ..Mesh::default()
        });
        let camera = OrbitCamera {
            target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0.,
        };
        let mut staging = None;
        let mut sample = |view: &mut Viewport, inner, enabled| -> anyhow::Result<Vec<u8>> {
            view.show_grid = false;
            let spot = SceneActor::SpotLight(crate::project::LightSettings {
                spot_inner_cone_deg: inner,
                intensity: if enabled { light.intensity } else { 0. },
                ..light
            });
            view.set_scene_effects([(&spot, Mat4::from_translation(Vec3::Z * 2.))]);
            view.render(SIZE, &camera, &[Instance {
                mesh: &plane, transform: Mat4::IDENTITY, selected: false,
            }]);
            let mut pixels = Vec::new();
            view.read_rgba(SIZE, &mut staging, &mut pixels)?;
            Ok(pixels)
        };
        let legacy = sample(&mut capture, None, true)?;
        let old = sample(&mut original, None, true)?;
        let soft = sample(&mut capture, Some(8.), true)?;
        let sharp = sample(&mut capture, Some(30.), true)?;
        let off = sample(&mut capture, None, false)?;
        assert_eq!(legacy, old);
        assert_eq!(soft, sample(&mut preview, Some(8.), true)?);
        let red = |pixels: &[u8], x| pixels[(EDGE / 2 * EDGE + x) * 4];
        assert_eq!(red(&soft, EDGE / 2), red(&legacy, EDGE / 2));
        assert!(red(&legacy, EDGE / 2) > red(&off, EDGE / 2) + 30);
        assert_eq!(red(&soft, EDGE - 4), red(&off, EDGE - 4));
        let in_transition = |pixels: &[u8]| (EDGE / 2..EDGE)
            .filter(|&x| red(pixels, x) > red(&off, x).saturating_add(4)
                && red(pixels, x).saturating_add(4) < red(&sharp, x)).count();
        let (before, after) = (in_transition(&legacy), in_transition(&soft));
        eprintln!("Partial-light pixel widths (legacy, custom): {before}, {after}");
        assert!(before > 0 && after > before * 2);
        if let Some(dir) = std::env::var_os("RUST3D_SPOT_FALLOFF_PROOF") {
            for (label, pixels) in [("legacy", &legacy), ("soft", &soft)] {
                image::save_buffer(std::path::Path::new(&dir).join(format!("{label}.png")),
                    pixels, SIZE[0], SIZE[1], image::ColorType::Rgba8)?;
            }
        }
        Ok(())
    }

    #[test]
    fn inverse_square_falloff_is_opt_in_and_local_to_each_point_or_spot() {
        use crate::project::{LightSettings, SceneActor, SceneActorKind};
        let SceneActor::PointLight(base) = SceneActorKind::PointLight.settings() else { unreachable!() };
        let json = serde_json::to_value(base).unwrap();
        assert!(json.get("inverse_square_falloff").is_none());
        let legacy: LightSettings = serde_json::from_value(json).unwrap();
        assert!(!legacy.inverse_square_falloff);
        let enabled = LightSettings { inverse_square_falloff: true, ..base };
        assert!(!SceneActor::RectLight(enabled).valid());
        assert!(!SceneActor::DirectionalLight(enabled).valid());
        assert!(!SceneActor::SkyLight(enabled).valid());
        let actors = [
            SceneActor::PointLight(legacy),
            SceneActor::PointLight(enabled),
            SceneActor::SpotLight(legacy),
            SceneActor::SpotLight(enabled),
        ];
        assert!(actors.iter().all(|a| a.valid()));
        let effects = SceneEffects::from_actors(actors.iter().map(|a| (a, Mat4::IDENTITY)));
        for (i, value) in [0., 1., 0., 1.].into_iter().enumerate() {
            assert_eq!(effects.lights[i].shadow_optics, [0., 0., value, 0.]);
        }
    }

    #[test]
    fn live_shadow_choices_preserve_legacy_and_ignore_atmosphere_when_explicit() {
        use crate::project::{LightSettings, SceneActor};
        let mut light = LightSettings {
            intensity: 1., color: [1.; 3], range: 10., cone_deg: 45.,
            width: 1., height: 1., atmosphere_sun: true, live_shadows: None, shadow_source_size: None, contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        let legacy = serde_json::to_value(light).unwrap();
        assert!(legacy.get("live_shadows").is_none());
        let legacy = serde_json::from_value(legacy).unwrap();
        let ordinary = SceneActor::DirectionalLight(crate::project::LightSettings {
            live_shadows: Some(true),
            shadow_source_size: None,
            contact_shadow_length: None,
            atmosphere_sun: false,
            ..light
        });
        light.live_shadows = Some(false);
        let saved = serde_json::to_value(light).unwrap();
        assert_eq!(saved["live_shadows"], false);
        let off = SceneActor::DirectionalLight(serde_json::from_value(saved).unwrap());
        let legacy = SceneActor::DirectionalLight(legacy);
        let actors = [(&ordinary, Mat4::IDENTITY), (&legacy, Mat4::IDENTITY)];
        assert_eq!(SceneEffects::from_actors(actors).live_shadow_slot(1.), Some(1));
        let effects = SceneEffects::from_actors([(&ordinary, Mat4::IDENTITY), (&off, Mat4::IDENTITY)]);
        assert_eq!(effects.live_shadow_slot(1.), Some(0));
        assert_eq!(effects.sun[3], 1.);
        assert_eq!(effects.lights[0].shape[3], 0.);
        assert_eq!(SceneEffects::from_actors([(&off, Mat4::IDENTITY)]).live_shadow_slot(1.), None);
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
            roll: 0.,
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
                atmosphere_sun: false,
                live_shadows: None,
                shadow_source_size: None,
                contact_shadow_length: None,
                temperature_kelvin: None,
                spot_inner_cone_deg: None,
                inverse_square_falloff: false,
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
            roll: 0.,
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
            atmosphere_sun: false,
            live_shadows: None,
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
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
            spotlight_scattering: 0.,
            sun_scattering: 0.,
        });
        viewport.set_scene_effects([(&fog, Mat4::IDENTITY)]);
        let fogged = center(frame(&mut viewport));
        assert!(fogged[1] as i32 - fogged[0] as i32 > 48);

        let atmosphere = SceneActor::SkyAtmosphere(AtmosphereSettings {
            color: [0.8, 0.2, 0.05],
            strength: 2.,
            aerial_haze: 0.,
            aerial_start_m: 0.,
        });
        viewport.set_scene_effects([(&atmosphere, Mat4::IDENTITY)]);
        let sky = frame(&mut viewport);
        assert!(
            sky[0] as i32 - sky[2] as i32 > 20,
            "atmosphere should tint uncovered sky"
        );
        let SceneActor::SkyAtmosphere(mut settings) = atmosphere else { unreachable!() };
        assert_eq!(baseline, center(sky.clone()), "zero haze must leave the mesh unchanged");
        settings.aerial_haze = 4.;
        let hazy = SceneActor::SkyAtmosphere(settings);
        viewport.set_scene_effects([(&hazy, Mat4::IDENTITY)]);
        let with_haze = frame(&mut viewport);
        assert_eq!(&with_haze[..4], &sky[..4], "haze must not recolor the sky");
        assert_ne!(center(with_haze), baseline, "the same mesh receives haze");
        settings.aerial_start_m = 12.;
        let distant = SceneActor::SkyAtmosphere(settings);
        viewport.set_scene_effects([(&distant, Mat4::IDENTITY)]);
        assert_eq!(center(frame(&mut viewport)), baseline, "near objects must stay clear");
        viewport.set_scene_effects([(&atmosphere, Mat4::IDENTITY), (&fog, Mat4::IDENTITY)]);
        assert_eq!(center(frame(&mut viewport)), fogged, "height fog remains independent");
        viewport.set_scene_effects([]);
        assert_eq!(
            baseline,
            center(frame(&mut viewport)),
            "clearing lights restores baseline"
        );
    }

    #[test]
    #[ignore = "requires a native wgpu adapter"]
    fn height_and_aerial_fog_compose_independently_at_near_and_far_depths() {
        use crate::project::{AtmosphereSettings, FogSettings, SceneActor};
        let state = gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
        eprintln!("Fog acceptance adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new_capture(&state);
        view.show_grid = false;
        view.outdoor = true;
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let mesh = view.upload(&Mesh {
            vertices: [[-3., -3., 0.], [3., -3., 0.], [3., 3., 0.],
                       [-3., -3., 0.], [3., 3., 0.], [-3., 3., 0.]]
                .into_iter()
                .map(|position| Vertex { position, normal: [0., 0., 1.], color: [0.14; 3] })
                .collect(),
            ..Default::default()
        });
        let render = |v: &mut Viewport, distance, height, density, haze, falloff| {
            let camera = OrbitCamera { distance, target: Vec3::Y * height, ..camera };
            let fog = SceneActor::HeightFog(FogSettings { density, color: [0., 0.8, 0.], falloff, sun_scattering: 0., spotlight_scattering: 0. });
            let sky = SceneActor::SkyAtmosphere(AtmosphereSettings {
                color: [0.15, 0.28, 0.85], strength: 1., aerial_haze: haze, aerial_start_m: 12.,
            });
            v.set_scene_effects([(&sky, Mat4::IDENTITY), (&fog, Mat4::IDENTITY)]);
            v.render([64, 64], &camera, &[Instance {
                mesh: &mesh, transform: Mat4::from_translation(Vec3::Y * height), selected: false,
            }]);
            let pixels = read64(&state, v);
            let i = (32 * 64 + 32) * 4;
            ([pixels[i], pixels[i + 1], pixels[i + 2]], [pixels[0], pixels[1], pixels[2]])
        };
        let near_none = render(&mut view, 8., 0., 0., 0., 0.2).0;
        let near_height = render(&mut view, 8., 0., 0.012, 0., 0.2).0;
        let near_aerial = render(&mut view, 8., 0., 0., 4., 0.2).0;
        let near_both = render(&mut view, 8., 0., 0.012, 4., 0.2).0;
        assert_eq!(near_aerial, near_none, "foreground is before the authored aerial start");
        assert_eq!(near_both, near_height, "aerial haze is not double applied to the foreground");
        assert!(near_height[1] > near_none[1] + 6, "{near_height:?} {near_none:?}");

        let (far_none, sky_none) = render(&mut view, 90., 0., 0., 0., 0.2);
        let (far_height, sky_height) = render(&mut view, 90., 0., 0.012, 0., 0.2);
        let (far_aerial, sky_aerial) = render(&mut view, 90., 0., 0., 4., 0.2);
        let (far_both, sky_both) = render(&mut view, 90., 0., 0.012, 4., 0.2);
        assert!(far_height[1] > far_none[1] + 30, "{far_height:?} {far_none:?}");
        assert!(far_aerial[2] > far_none[2] + 30, "{far_aerial:?} {far_none:?}");
        assert!(far_both[2] > far_height[2] + 12, "{far_both:?} {far_height:?}");
        assert!(far_both[1] > far_aerial[1] + 12, "{far_both:?} {far_aerial:?}");
        assert_eq!([sky_none; 3], [sky_height, sky_aerial, sky_both]);

        let high_none = render(&mut view, 90., 20., 0., 0., 0.2).0;
        let high_height = render(&mut view, 90., 20., 0.012, 0., 0.2).0;
        let high_uniform = render(&mut view, 90., 20., 0.012, 0., 0.).0;
        assert!(high_height[1].abs_diff(high_none[1]) < 10 && high_uniform[1] > high_height[1] + 30,
            "height falloff must clear high objects without clearing the lower deck: {high_none:?}, {high_height:?}, {high_uniform:?}");
        eprintln!("Fog RGB off/height/aerial/both: near={:?}, far={:?}; elevated green off/height/uniform={:?}; sky stable.",
            [near_none, near_height, near_aerial, near_both], [far_none, far_height, far_aerial, far_both],
            [high_none[1], high_height[1], high_uniform[1]]);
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
