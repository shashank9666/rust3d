//! Optional scene-level illumination from a portable linear Radiance panorama.
//! Cooking happens off the UI thread; authored strength/yaw don't recook it.
use crate::room_light::cube::{to_f16, Cube};
use anyhow::{ensure, Context, Result};
use glam::{Vec2, Vec3};
use image::ImageDecoder;
use serde::{Deserialize, Serialize};
use std::{
    f32::consts::{PI, TAU},
    fs, io::{self, BufReader},
    path::{Component, Path, PathBuf},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    pub asset: String,
    pub label: String,
    pub strength: f32,
    pub yaw_degrees: f32,
    pub background: bool,
}

impl Settings {
    pub(crate) fn validate(&self) -> Result<()> {
        let p = Path::new(&self.asset);
        let mut parts = p.components();
        ensure!(
            matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
                && p.extension().is_some_and(|v| v.eq_ignore_ascii_case("hdr"))
                && !self.asset.contains([':', '/', '\\']),
            "HDRI must refer to an owned .hdr file in Content"
        );
        ensure!(
            (0. ..=64.).contains(&self.strength) && (-360. ..=360.).contains(&self.yaw_degrees),
            "invalid HDRI yaw or strength"
        );
        Ok(())
    }

    pub(crate) fn resolve(&self, root: &Path) -> Result<PathBuf> {
        self.validate()?;
        let content = content_dir(root)?;
        let entry = content.join(&self.asset);
        ensure!(entry.symlink_metadata()?.is_file(), "HDRI must be a regular file");
        let entry = entry.canonicalize()?;
        ensure!(entry.parent() == Some(content.as_path()), "Invalid HDRI location");
        Ok(entry)
    }

}

fn content_dir(root: &Path) -> Result<PathBuf> {
    let root = root.canonicalize()?;
    let content = root.join("Content").canonicalize()?;
    ensure!(content.parent() == Some(root.as_path()), "Invalid project Content directory");
    Ok(content)
}

pub(crate) fn import(root: &Path, source: &Path) -> Result<(Settings, Arc<Data>)> {
    let label = source.file_name().and_then(|s| s.to_str())
        .context("HDRI requires a UTF-8 filename")?.to_owned();
    ensure!(
        source.extension().is_some_and(|s| s.eq_ignore_ascii_case("hdr")),
        "Choose a Radiance .hdr panorama"
    );
    let content = content_dir(root)?;
    let mut input = fs::File::open(source)?;
    ensure!(input.metadata()?.is_file(), "Choose a regular HDRI file");
    let mut temp = tempfile::Builder::new().prefix(".hdri-import-").tempfile_in(&content)?;
    io::copy(&mut input,temp.as_file_mut())?;
    let data = Data::load(temp.path())?;
    // Never overwrite an existing import, including assets referenced by undo/redo.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_micros();
    let mut suffix = 0u64;
    loop {
        let asset = format!("environment-{stamp}-{suffix}.hdr");
        match temp.persist_noclobber(content.join(&asset)) {
            Ok(_) => return Ok((Settings { asset,label,strength:1.,yaw_degrees:0.,background:false },data)),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                temp = e.file;
                suffix = suffix.checked_add(1).context("HDRI name collision")?;
            }
            Err(e) => return Err(e.error).context("Store imported HDRI in Content"),
        }
    }
}

struct Panorama {
    pixels: Vec<[f32;3]>,
    size: [u32;2],
}

impl Panorama {
    fn read(path: &Path) -> Result<Self> {
        let decoder = image::codecs::hdr::HdrDecoder::new(BufReader::new(fs::File::open(path)?))
            .context("Decode Radiance HDR panorama")?;
        let (w,h) = decoder.dimensions();
        ensure!(h >= 2 && h.checked_mul(2) == Some(w), "HDRI requires a 2:1 equirectangular panorama");
        let count = (w as usize).checked_mul(h as usize).context("Invalid HDRI dimensions")?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(count).context("Insufficient memory for HDRI pixels")?;
        pixels.resize(count, [0.;3]);
        decoder.read_image(bytemuck::cast_slice_mut(&mut pixels))?;
        ensure!(pixels.iter().flatten().all(|c: &f32| c.is_finite() && *c >= 0.), "Invalid HDRI radiance");
        Ok(Self { pixels, size:[w,h] })
    }

    fn sample(&self, direction: Vec3) -> Vec3 {
        // At yaw 0, panorama midpoint points north (-Z); horizontal progress points east (+X).
        let uv = Vec2::new(
            direction.x.atan2(-direction.z) / TAU + 0.5,
            direction.y.clamp(-1.,1.).acos() / PI,
        );
        let xy = uv * Vec2::new(self.size[0] as f32,self.size[1] as f32) - 0.5;
        let floor = xy.floor();
        let a = floor.as_ivec2();
        let f = xy - floor;
        let texel = |x:i32,y:i32| Vec3::from_array(self.pixels[
            y.clamp(0,self.size[1] as i32-1) as usize*self.size[0] as usize
                + x.rem_euclid(self.size[0] as i32) as usize
        ]);
        texel(a.x,a.y).lerp(texel(a.x+1,a.y),f.x)
            .lerp(texel(a.x,a.y+1).lerp(texel(a.x+1,a.y+1),f.x),f.y)
    }

    fn sample_footprint(&self, direction: Vec3) -> Vec3 {
        let axis = if direction.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
        let right = axis.cross(direction).normalize();
        let up = direction.cross(right);
        let mut sum = Vec3::ZERO;
        for j in 0..4 {
            for i in 0..4 {
                let x = (i as f32-1.5)/(2.*CUBE_EDGE as f32);
                let y = (j as f32-1.5)/(2.*CUBE_EDGE as f32);
                sum += self.sample((direction+right*x+up*y).normalize());
            }
        }
        sum*(1./16.)
    }
}

const CUBE_EDGE: u32 = 128;
const DFG_EDGE: u32 = 64;
pub(crate) struct Data {
    diffuse: [[f32;4];9],
    levels: Vec<(u32,Vec<u16>)>,
}

impl Data {
    pub(crate) fn load(path: &Path) -> Result<Arc<Self>> {
        let pano = Panorama::read(path)?;
        let mut result = Self::capture(CUBE_EDGE, |direction| pano.sample_footprint(direction));
        result.add_backdrop(&pano);
        // Warm the immutable Fresnel fit once on this same CPU worker.
        dfg_table();
        Ok(Arc::new(result))
    }

    // Keep material reflections on their original 128-face prefilter.
    // The sky gets one finer level only for sufficiently detailed sources.
    // Four stratified samples integrate the smaller angular footprint.
    fn add_backdrop(&mut self, pano: &Panorama) {
        let edge = 2 * CUBE_EDGE;
        if pano.size[0] < 4 * edge { return; }
        let sky = Cube::capture(edge, |d| {
            let axis = if d.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
            let right = axis.cross(d).normalize() * (0.5 / edge as f32);
            let up = d.cross(right);
            (pano.sample((d - right - up).normalize())
                + pano.sample((d + right - up).normalize())
                + pano.sample((d - right + up).normalize())
                + pano.sample((d + right + up).normalize())) * 0.25
        });
        self.levels.insert(0, (edge, sky.into_radiance()));
    }

    fn capture(edge: u32, lookup: impl FnMut(Vec3) -> Vec3) -> Self {
        let cube = Cube::capture(edge, lookup);
        Self { diffuse: cube.diffuse(), levels: cube.environment_mips() }
    }
}

fn dfg_weights(cos_v: f32, roughness: f32) -> Vec2 {
    let v = Vec3::new((1.-cos_v*cos_v).sqrt(), 0., cos_v);
    let alpha2 = roughness.powi(4);
    let mut weights = Vec2::ZERO;
    const N: u32 = 256;
    for i in 0..N {
        let phi = (i as f32 + 0.5)*TAU/N as f32;
        let u = i.reverse_bits() as f32 * (1./4294967296.);
        let cos_h = ((1.-u)/(1.+(alpha2-1.)*u)).sqrt();
        let sin_h = (1.-cos_h*cos_h).max(0.).sqrt();
        let h = Vec3::new(sin_h*phi.cos(), sin_h*phi.sin(), cos_h);
        let voh = v.dot(h).max(0.);
        let cos_l = (2.*voh*h-v).z;
        if cos_l > 0. {
            let smith = cos_l*(cos_v*cos_v*(1.-alpha2)+alpha2).sqrt()
                + cos_v*(cos_l*cos_l*(1.-alpha2)+alpha2).sqrt();
            let ratio = 2.*cos_l*voh/(smith*cos_h).max(1e-7);
            let fresnel = (1.-voh).powi(5);
            weights += ratio * Vec2::new(1.-fresnel, fresnel);
        }
    }
    (weights / N as f32).clamp(Vec2::ZERO,Vec2::ONE)
}

fn dfg_table() -> &'static [u16] {
    static DATA: OnceLock<Vec<u16>> = OnceLock::new();
    DATA.get_or_init(|| {
        (0..DFG_EDGE).flat_map(|y| {
            (0..DFG_EDGE).flat_map(move |x| {
                let w = dfg_weights((x as f32+0.5)/DFG_EDGE as f32,(y as f32+0.5)/DFG_EDGE as f32);
                [to_f16(w.x),to_f16(w.y)]
            })
        }).collect()
    })
}

#[derive(Clone)]
pub(crate) struct Resolved {
    pub settings: Settings,
    pub data: Arc<Data>,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    // Inverse yaw (sin, cos), radiance scale, mode (0 off, 1 lighting, 2 lighting + sky).
    controls: [f32;4],
    sh: [[f32;4];9],
}

fn texture(device: &wgpu::Device, label: &str, edge:u32, layers:u32,mips:u32,format:wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width:edge,height:edge,depth_or_array_layers:layers },
        mip_level_count:mips,sample_count:1,dimension:wgpu::TextureDimension::D2,
        format,
        usage:wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats:&[],
    })
}

fn write_tex(queue:&wgpu::Queue, tex:&wgpu::Texture, mip:u32, edge:u32, layers:u32, channels:u32, data:&[u16]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture:tex,mip_level:mip,origin:wgpu::Origin3d::ZERO,aspect:wgpu::TextureAspect::All },
        bytemuck::cast_slice(data),
        wgpu::TexelCopyBufferLayout { offset:0,bytes_per_row:Some(edge*channels*2),rows_per_image:Some(edge) },
        wgpu::Extent3d { width:edge,height:edge,depth_or_array_layers:layers },
    );
}

pub(crate) struct Gpu {
    uniform:wgpu::Buffer,
    sampler:wgpu::Sampler,
    empty_cube:wgpu::TextureView,
    empty_lut:wgpu::TextureView,
    cube:Option<wgpu::TextureView>,
    lut:Option<wgpu::TextureView>,
    data:Option<Arc<Data>>,
    last:Uniform,
}

impl Gpu {
    pub(crate) fn new(device:&wgpu::Device, queue:&wgpu::Queue) -> Self {
        use wgpu::TextureFormat::{Rg16Float,Rgba16Float};
        let empty_cube = texture(device,"empty HDRI cube",1,6,1,Rgba16Float);
        write_tex(queue,&empty_cube,0,1,6,4,&[0u16;24]);
        let empty_cube = empty_cube.create_view(&wgpu::TextureViewDescriptor {
            dimension:Some(wgpu::TextureViewDimension::Cube),..Default::default()
        });
        let empty_lut = texture(device,"empty HDRI DFG",1,1,1,Rg16Float);
        write_tex(queue,&empty_lut,0,1,1,2,&[0u16;2]);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label:Some("HDRI controls and diffuse coefficients"),size:std::mem::size_of::<Uniform>() as u64,
            usage:wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation:false,
        });
        let last = Uniform { controls:[0.;4],sh:[[0.;4];9] };
        queue.write_buffer(&uniform,0,bytemuck::bytes_of(&last));
        Self {
            uniform,
            sampler:device.create_sampler(&wgpu::SamplerDescriptor {
                label:Some("HDRI linear"),mag_filter:wgpu::FilterMode::Linear,min_filter:wgpu::FilterMode::Linear,
                mipmap_filter:wgpu::FilterMode::Linear,..Default::default()
            }),
            empty_cube,empty_lut:empty_lut.create_view(&Default::default()),
            last,data:None,cube:None,lut:None,
        }
    }

    pub(crate) fn entries() -> [wgpu::BindGroupLayoutEntry;4] {
        use wgpu::{BindingType as B,TextureViewDimension as D};
        let entry = |binding,ty| wgpu::BindGroupLayoutEntry {
            binding,ty,visibility:wgpu::ShaderStages::FRAGMENT,count:None,
        };
        let texture=|view_dimension| B::Texture { sample_type:wgpu::TextureSampleType::Float { filterable:true },view_dimension,multisampled:false };
        [
            entry(12,B::Buffer { ty:wgpu::BufferBindingType::Uniform,has_dynamic_offset:false,min_binding_size:wgpu::BufferSize::new(std::mem::size_of::<Uniform>() as u64) }),
            entry(13,texture(D::Cube)),
            entry(14,B::Sampler(wgpu::SamplerBindingType::Filtering)),
            entry(15,texture(D::D2)),
        ]
    }

    pub(crate) fn show_background(&self) -> bool { self.last.controls[3] > 1.5 }

    pub(crate) fn bindings(&self) -> [wgpu::BindingResource<'_>;4] {
        [
            self.uniform.as_entire_binding(),
            wgpu::BindingResource::TextureView(self.cube.as_ref().unwrap_or(&self.empty_cube)),
            wgpu::BindingResource::Sampler(&self.sampler),
            wgpu::BindingResource::TextureView(self.lut.as_ref().unwrap_or(&self.empty_lut)),
        ]
    }

    // The integrated GGX response belongs to every probe, not just a
    // panorama. Create it lazily when either reflection source is active.
    pub(crate) fn ensure_lut(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if self.lut.is_some() { return false; }
        let lut = texture(device, "integrated specular visibility", DFG_EDGE, 1, 1,
            wgpu::TextureFormat::Rg16Float);
        write_tex(queue, &lut, 0, DFG_EDGE, 1, 2, dfg_table());
        self.lut = Some(lut.create_view(&Default::default()));
        true
    }

    /// Returns (uniform or view changed, view changed).
    pub(crate) fn set(&mut self, device:&wgpu::Device, queue:&wgpu::Queue, input:Option<&Resolved>) -> (bool,bool) {
        let next = input.map(|value| &value.data);
        let lut_changed = next.is_some() && self.ensure_lut(device, queue);
        let rebind = match (&self.data,next) {
            (Some(a),Some(b)) => !Arc::ptr_eq(a,b),
            (None,None) => false,
            _ => true,
        };
        if rebind {
            self.cube = next.map(|data| {
                let cube = texture(device,"filtered HDRI cube",data.levels[0].0,6,data.levels.len() as u32,wgpu::TextureFormat::Rgba16Float);
                for (i,(edge,encoded)) in data.levels.iter().enumerate() {
                    write_tex(queue,&cube,i as u32,*edge,6,4,encoded);
                }
                cube.create_view(&wgpu::TextureViewDescriptor {
                    dimension:Some(wgpu::TextureViewDimension::Cube),..Default::default()
                })
            });
            self.data = next.cloned();
        }
        let uniform = input.map_or(Uniform {controls:[0.;4],sh:[[0.;4];9]},|v| {
            let (s,c) = v.settings.yaw_degrees.to_radians().sin_cos();
            Uniform { controls:[s,c,v.settings.strength, if v.settings.background { 2. } else { 1. }],sh:v.data.diffuse }
        });
        let changed = self.last != uniform;
        if changed {
            queue.write_buffer(&self.uniform,0,bytemuck::bytes_of(&uniform));
            self.last = uniform;
        }
        (changed || rebind || lut_changed,rebind || lut_changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_panorama_direction_and_seam_are_deterministic() {
        let pano = Panorama { size:[4,2],pixels:vec![[0.;3],[1.,0.,0.],[1.,0.,0.],[0.;3]].repeat(2) };
        assert_eq!(pano.sample(Vec3::NEG_Z),Vec3::X);
        assert_eq!(pano.sample(Vec3::Z),Vec3::ZERO);
        assert!(pano.sample(Vec3::new(-0.001,0.,1.).normalize())
            .abs_diff_eq(pano.sample(Vec3::new(0.001,0.,1.).normalize()),1e-6));
    }

    #[test]
    fn backdrop_retains_lighting_and_skips_small_sources() {
        let mut data = Data { diffuse: [[0.25; 4]; 9], levels: vec![(CUBE_EDGE, vec![7; 4])] };
        let old = data.levels.clone();
        let small = Panorama { size: [512, 256], pixels: vec![[0.; 3]; 512 * 256] };
        data.add_backdrop(&small);
        assert_eq!(data.levels, old);
        let full = Panorama { size: [1024, 512], pixels: vec![[2., 1., 0.]; 1024 * 512] };
        data.add_backdrop(&full);
        assert_eq!(data.diffuse, [[0.25; 4]; 9]);
        assert_eq!(data.levels[1..], old);
        let (size, sky) = &data.levels[0];
        assert_eq!(*size, 256);
        assert_eq!(sky.len(), 6 * 256 * 256 * 4);
        assert!(sky.chunks_exact(4).all(|p| p == [0x4000, 0x3c00, 0, 0x3c00]));
    }

    #[test]
    fn hdr_inverse_yaw_validity_and_dfg_anchor() {
        let w = dfg_weights(1.,0.01);
        assert!(w.abs_diff_eq(Vec2::X,0.002));
        assert!(dfg_weights(0.05,0.95).is_finite());
        let mut s = Settings { asset:"abc.hdr".into(),label:"probe".into(),strength:1.,yaw_degrees:90.,background:false };
        assert!(s.validate().is_ok());
        s.asset = "../other.hdr".into();
        assert!(s.validate().is_err());
        s.asset = "file.hdr".into();
        s.strength = f32::NAN;
        assert!(s.validate().is_err());
    }
}

#[cfg(test)]
impl Data {
    pub(crate) fn without_backdrop(&self) -> Arc<Self> {
        assert_eq!(self.levels[0].0, CUBE_EDGE * 2);
        Arc::new(Self { diffuse: self.diffuse, levels: self.levels[1..].to_vec() })
    }
}
