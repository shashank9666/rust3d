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
    pub reference_grid: bool,
    pub uvs: Vec<TexCoords>,
    pub primitives: Vec<Primitive>,
    pub materials: Vec<Material>,
    /// Source GLB peaks above the compatibility ceiling, indexed by local
    /// material slot. Never uploaded until the artist opts in for that slot.
    pub source_hdr: std::collections::BTreeMap<usize, [f32; 3]>,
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
    pub transmission: [f32; 2],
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
    /// GLB-authored transform, baked into the per-slot mesh coordinates on import.
    pub uv_transform: glam::Affine2,
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    pub min_linear: bool,
    pub mag_linear: bool,
    pub mip_linear: Option<bool>,
}

/// Scalar glTF volume; an absent attenuation distance means no absorption.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassVolume {
    pub thickness: f32,
    pub color: [f32; 3],
    pub distance: Option<f32>,
}

impl Default for GlassVolume {
    fn default() -> Self {
        Self { thickness: 0., color: [1.; 3], distance: None }
    }
}

impl GlassVolume {
    pub fn shader_params(self) -> [f32; 4] {
        let mut data = [0., 0., 0., self.thickness];
        if let Some(distance) = self.distance {
            for (dst, color) in data[..3].iter_mut().zip(self.color) {
                *dst = -color.max(1e-8).ln() / distance.max(1e-8);
            }
        }
        data
    }
}

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub transmission: f32, // dielectric; independent of coverage
    pub volume: GlassVolume,
    pub clearcoat: [f32; 2], // factor, perceptual roughness
    pub base_color_texture: Option<TextureMap>,
    pub metal_rough_texture: Option<TextureMap>,
    pub normal_texture: Option<TextureMap>,
    pub normal_scale: f32,
    pub uv_tiling: [f32; 2],
    pub alpha_cutoff: Option<f32>,
    pub alpha_blend: bool,
    pub emissive: [f32; 3],
    pub emissive_texture: Option<TextureMap>,
    pub occlusion_strength: f32,
    pub occlusion_texture: Option<TextureMap>,
    pub transmission_texture: Option<TextureMap>,
    pub unlit: bool,
}

/// Explicit coverage override; absent overrides retain the imported mode.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MaterialAlpha {
    Opaque,
    Masked(f32),
    Translucent,
}

impl MaterialAlpha {
    pub(crate) fn from_material(material: &Material) -> Self {
        if material.alpha_blend {
            Self::Translucent
        } else if let Some(cutoff) = material.alpha_cutoff {
            Self::Masked(cutoff)
        } else {
            Self::Opaque
        }
    }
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
    #[serde(
        default = "identity_tiling",
        skip_serializing_if = "is_identity_tiling"
    )]
    pub uv_tiling: [f32; 2],
    pub unlit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<MaterialAlpha>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transmission: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_thickness: Option<f32>,
}

pub(crate) fn identity_tiling() -> [f32; 2] {
    [1., 1.]
}

fn is_identity_tiling(value: &[f32; 2]) -> bool {
    *value == identity_tiling()
}

// Keep headroom below binary16 saturation for direct light and grading.
pub(crate) const MAX_MATERIAL_EMISSION: f32 = 2048.;

impl MaterialParams {
    pub fn from_material(material: &Material) -> Self {
        Self {
            base_rgb: material.base_color[..3].try_into().unwrap(),
            metallic: material.metallic,
            roughness: material.roughness,
            normal_scale: material.normal_scale,
            uv_tiling: material.uv_tiling,
            unlit: material.unlit,
            alpha: Some(MaterialAlpha::from_material(material)),
            emissive: Some(material.emissive),
            occlusion_strength: Some(material.occlusion_strength),
            clearcoat: Some(material.clearcoat),
            transmission: Some(material.transmission),
            glass_thickness: Some(material.volume.thickness),
        }
    }

    pub fn valid(self) -> bool {
        self.base_rgb
            .into_iter()
            .chain([self.metallic, self.roughness])
            .all(|v| (0. ..=1.).contains(&v))
            && (-16. ..=16.).contains(&self.normal_scale)
            && self.uv_tiling.iter().all(|v| (0.01..=64.).contains(v))
            && !matches!(self.alpha, Some(MaterialAlpha::Masked(v)) if !(0. ..=1.).contains(&v))
            && self.emissive.is_none_or(|rgb| rgb.into_iter().all(|v| (0. ..=MAX_MATERIAL_EMISSION).contains(&v)))
            && self.occlusion_strength.is_none_or(|v| (0. ..=1.).contains(&v))
            && self.glass_thickness.is_none_or(|v| v.is_finite() && v >= 0.)
            && self.transmission.is_none_or(|v| (0. ..=1.).contains(&v))
            && self.clearcoat.is_none_or(|coat| coat.into_iter().all(|v| (0. ..=1.).contains(&v)))
    }

    pub fn apply(self, material: &mut Material) {
        material.base_color[..3].copy_from_slice(&self.base_rgb);
        material.metallic = self.metallic;
        material.roughness = self.roughness;
        material.normal_scale = self.normal_scale;
        material.uv_tiling = self.uv_tiling;
        material.unlit = self.unlit;
        if let Some(mode) = self.alpha {
            material.alpha_blend = mode == MaterialAlpha::Translucent;
            material.alpha_cutoff = match mode {
                MaterialAlpha::Masked(value) => Some(value),
                _ => None,
            };
        }
        if let Some(emissive) = self.emissive { material.emissive = emissive; }
        if let Some(strength) = self.occlusion_strength { material.occlusion_strength = strength; }
        if let Some(t) = self.transmission { material.transmission = t; }
        if let Some(t) = self.glass_thickness { material.volume.thickness = t; }
        if let Some(coat) = self.clearcoat { material.clearcoat = coat; }
    }
}

impl Material {
    pub(crate) fn thin_transmission(&self) -> f32 {
        if self.unlit { 0. } else { self.transmission.clamp(0., 1.) }
    }

    // Coverage (including alpha MASK) is independent of light transmission.
    pub(crate) fn uses_blending(&self) -> bool {
        self.alpha_blend || self.thin_transmission() > 0.
    }

    pub fn tile_uv(&self, uv: [f32; 2]) -> [f32; 2] {
        [uv[0] * self.uv_tiling[0], uv[1] * self.uv_tiling[1]]
    }

    pub fn textures(&self) -> impl Iterator<Item = &'_ TextureMap> {
        [
            self.base_color_texture.as_ref(),
            self.metal_rough_texture.as_ref(),
            self.normal_texture.as_ref(),
            self.emissive_texture.as_ref(),
            self.occlusion_texture.as_ref(),
            self.transmission_texture.as_ref(),
        ]
        .into_iter()
        .flatten()
    }
}

#[test]
fn material_params_legacy_project_defaults_to_identity_tiling() {
    let json =
        r#"{"base_rgb":[1,1,1],"metallic":0.0,"roughness":0.6,"normal_scale":1.0,"unlit":false}"#;
    let mut material: MaterialParams = serde_json::from_str(json).unwrap();
    assert_eq!(material.uv_tiling, [1., 1.]);
    assert!(material.valid());
    material.uv_tiling[0] = 0.;
    assert!(!material.valid());
    material.uv_tiling[0] = f32::NAN;
    assert!(!material.valid());
}

impl Mesh {
    pub(crate) fn bounds(&self) -> Option<(glam::Vec3, glam::Vec3)> {
        let mut low = glam::Vec3::splat(f32::INFINITY);
        let mut high = glam::Vec3::splat(f32::NEG_INFINITY);
        for v in &self.vertices {
            let p = glam::Vec3::from_array(v.position);
            low = low.min(p);
            high = high.max(p);
        }
        (low.is_finite() && high.is_finite()).then_some((low, high))
    }

    pub fn center_radius(&self) -> (glam::Vec3, f32) {
        let Some((low, high)) = self.bounds() else { return (glam::Vec3::ZERO, 1.); };
        (
            low * 0.5 + high * 0.5,
            ((high - low).length() * 0.5).max(0.01),
        )
    }
}
