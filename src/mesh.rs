#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub draw_sections: Vec<std::ops::Range<u32>>,
    pub uvs: Vec<TexCoords>,
    pub primitives: Vec<Primitive>,
    pub materials: Vec<Material>,
    pub warnings: Vec<String>,
    pub rig: Option<std::sync::Arc<crate::rig::Rig>>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TexCoords {
    pub base: [f32; 2],
    pub metal_rough: [f32; 2],
    pub normal: [f32; 2],
    pub emissive: [f32; 2],
    pub occlusion: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct Primitive {
    pub first: u32,
    pub count: u32,
    pub material: usize,
}

#[derive(Clone, Debug)]
pub struct ImportedImage {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub enum Wrap {
    Clamp,
    Repeat,
    Mirror,
}

#[derive(Clone, Debug)]
pub struct TextureMap {
    pub image: std::sync::Arc<ImportedImage>,
    pub tex_coord: u32,
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    pub min_linear: bool,
    pub mag_linear: bool,
}

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub base_color_texture: Option<TextureMap>,
    pub metal_rough_texture: Option<TextureMap>,
    pub normal_texture: Option<TextureMap>,
    pub normal_scale: f32,
    pub alpha_cutoff: Option<f32>,
    pub alpha_blend: bool,
    pub emissive: [f32; 3],
    pub emissive_texture: Option<TextureMap>,
    pub occlusion_strength: f32,
    pub occlusion_texture: Option<TextureMap>,
    pub unlit: bool,
}

/// Mutable factors of an imported material. Texture maps remain sourced from
/// the model, so an edit does not rewrite or duplicate the imported file.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MaterialParams {
    pub base_rgb: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub normal_scale: f32,
    pub unlit: bool,
}

impl MaterialParams {
    pub fn from_material(material: &Material) -> Self {
        Self {
            base_rgb: material.base_color[..3].try_into().unwrap(),
            metallic: material.metallic,
            roughness: material.roughness,
            normal_scale: material.normal_scale,
            unlit: material.unlit,
        }
    }

    pub fn valid(self) -> bool {
        self.base_rgb
            .into_iter()
            .chain([self.metallic, self.roughness])
            .all(|v| (0. ..=1.).contains(&v))
            && (-16. ..=16.).contains(&self.normal_scale)
    }

    pub fn apply(self, material: &mut Material) {
        material.base_color[..3].copy_from_slice(&self.base_rgb);
        material.metallic = self.metallic;
        material.roughness = self.roughness;
        material.normal_scale = self.normal_scale;
        material.unlit = self.unlit;
    }
}

impl Material {
    pub fn textures(&self) -> impl Iterator<Item = &'_ TextureMap> {
        [
            self.base_color_texture.as_ref(),
            self.metal_rough_texture.as_ref(),
            self.normal_texture.as_ref(),
            self.emissive_texture.as_ref(),
            self.occlusion_texture.as_ref(),
        ]
        .into_iter()
        .flatten()
    }
}

impl Mesh {
    pub fn center_radius(&self) -> (glam::Vec3, f32) {
        let mut low = glam::Vec3::splat(f32::INFINITY);
        let mut high = glam::Vec3::splat(f32::NEG_INFINITY);
        for v in &self.vertices {
            let p = glam::Vec3::from_array(v.position);
            low = low.min(p);
            high = high.max(p);
        }
        if !low.is_finite() || !high.is_finite() {
            return (glam::Vec3::ZERO, 1.);
        }
        (
            low * 0.5 + high * 0.5,
            ((high - low).length() * 0.5).max(0.01),
        )
    }
}
