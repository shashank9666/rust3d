//! Static asset export. GLB layout follows the Khronos glTF 2.0 specification:
//! https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html
use crate::mesh::{Material, Mesh, TexCoords, TextureMap, Vertex, Wrap};
use anyhow::{ensure, Context, Result};
use glam::Vec3;
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufWriter, Write},
    path::Path,
    sync::Arc,
};

const MAX_GLB_BYTES: usize = 256 * 1024 * 1024;

pub(crate) fn write(path: &Path, mesh: &Mesh) -> Result<()> {
    ensure!(
        !mesh.vertices.is_empty() && mesh.vertices.len() % 3 == 0,
        "Select a mesh with triangle geometry"
    );
    ensure!(!path.exists(), "The output file already exists");
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let is_glb = ext.eq_ignore_ascii_case("glb");
    ensure!(
        is_glb || ext.eq_ignore_ascii_case("obj"),
        "Export format must be .glb or .obj"
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).context("Create temporary model export")?;
    {
        let mut writer = BufWriter::new(temp.as_file_mut());
        if is_glb {
            Glb::default().write(&mut writer, mesh)?;
        } else {
            write_obj(&mut writer, mesh)?;
        }
        writer.flush()?;
    }
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .context("Save exported model")?;
    Ok(())
}

fn normalized(vertex: &Vertex) -> [f32; 3] {
    Vec3::from_array(vertex.normal)
        .try_normalize()
        .unwrap_or(Vec3::Y)
        .to_array()
}

fn write_obj(mut w: impl Write, mesh: &Mesh) -> Result<()> {
    let name: String = mesh
        .name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    writeln!(
        w,
        "# Rust3D\no {}",
        if name.is_empty() { "Mesh" } else { &name }
    )?;
    for [x, y, z] in mesh.vertices.iter().map(|v| v.position) {
        ensure!(
            [x, y, z].iter().all(|v| v.is_finite()),
            "Mesh contains invalid positions"
        );
        writeln!(w, "v {x} {y} {z}")?;
    }
    for [x, y, z] in mesh.vertices.iter().map(normalized) {
        writeln!(w, "vn {x} {y} {z}")?;
    }
    let textured = mesh.uvs.len() == mesh.vertices.len();
    if textured {
        for TexCoords { base: [u, v], .. } in &mesh.uvs {
            ensure!(u.is_finite() && v.is_finite(), "Mesh contains invalid UVs");
            writeln!(w, "vt {u} {}", 1. - v)?;
        }
    }
    for n in (1..mesh.vertices.len() + 1).step_by(3) {
        let (a, b) = (n + 1, n + 2);
        if textured {
            writeln!(w, "f {n}/{n}/{n} {a}/{a}/{a} {b}/{b}/{b}")?;
        } else {
            writeln!(w, "f {n}//{n} {a}//{a} {b}//{b}")?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    materials: Vec<Value>,
    images: Vec<Value>,
    samplers: Vec<Value>,
    textures: Vec<Value>,
    image_index: HashMap<usize, usize>,
    any_unlit: bool,
    any_clearcoat: bool,
    any_transmission: bool,
    any_volume: bool,
    any_emissive_strength: bool,
}

impl Glb {
    fn align(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }

    fn end_view(&mut self, start: usize, target: Option<u32>) -> usize {
        let mut view =
            json!({"buffer": 0, "byteOffset": start, "byteLength": self.bin.len() - start});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        let i = self.views.len();
        self.views.push(view);
        i
    }

    fn attr<const N: usize>(
        &mut self,
        count: usize,
        data: impl IntoIterator<Item = [f32; N]>,
        bounds: bool,
    ) -> Result<usize> {
        ensure!(
            self.bin.len().saturating_add(count.saturating_mul(N * 4)) <= MAX_GLB_BYTES,
            "Model exceeds the 256 MiB export limit"
        );
        self.align();
        let start = self.bin.len();
        let mut min = [f32::INFINITY; N];
        let mut max = [f32::NEG_INFINITY; N];
        for row in data {
            for (i, value) in row.into_iter().enumerate() {
                ensure!(
                    value.is_finite(),
                    "Mesh contains an invalid vertex attribute"
                );
                min[i] = min[i].min(value);
                max[i] = max[i].max(value);
                self.bin.extend(value.to_le_bytes());
            }
        }
        ensure!(
            self.bin.len() - start == count * N * 4,
            "Unexpected vertex attribute count"
        );
        let view = self.end_view(start, Some(34962));
        let mut accessor = json!({
            "bufferView": view, "componentType": 5126, "count": count,
            "type": if N == 2 { "VEC2" } else { "VEC3" }
        });
        if bounds {
            accessor["min"] = json!(min.as_slice());
            accessor["max"] = json!(max.as_slice());
        }
        let i = self.accessors.len();
        self.accessors.push(accessor);
        Ok(i)
    }

    fn texture(&mut self, map: &TextureMap, uv: u32) -> Result<Value> {
        let image_key = Arc::as_ptr(&map.image) as usize;
        let source = if let Some(&source) = self.image_index.get(&image_key) {
            source
        } else {
            let image = &map.image;
            ensure!(
                image.width > 0
                    && image.height > 0
                    && u64::from(image.width) * u64::from(image.height)
                        == image.rgba.len() as u64 / 4
                    && image.rgba.len() % 4 == 0,
                "Invalid material image dimensions"
            );
            ensure!(
                image.rgba.len() <= MAX_GLB_BYTES,
                "Material image exceeds the export limit"
            );
            let mut png = Vec::new();
            PngEncoder::new(&mut png).write_image(
                &image.rgba,
                image.width,
                image.height,
                ExtendedColorType::Rgba8,
            )?;
            ensure!(
                self.bin.len().saturating_add(png.len()).saturating_add(3) <= MAX_GLB_BYTES,
                "Model exceeds the 256 MiB export limit"
            );
            self.align();
            let start = self.bin.len();
            self.bin.extend(png);
            let view = self.end_view(start, None);
            let source = self.images.len();
            self.images
                .push(json!({"name": image.name, "mimeType": "image/png", "bufferView": view}));
            self.image_index.insert(image_key, source);
            source
        };
        let wrap = |w| match w {
            Wrap::Clamp => 33071,
            Wrap::Repeat => 10497,
            Wrap::Mirror => 33648,
        };
        let filter = |linear| if linear { 9729 } else { 9728 };
        // Keep both in-level and between-level filtering on reimport.
        let min_filter = match map.mip_linear {
            None => filter(map.min_linear),
            Some(false) => if map.min_linear { 9985 } else { 9984 },
            Some(true) => if map.min_linear { 9987 } else { 9986 },
        };
        let sampler = self.samplers.len();
        self.samplers.push(json!({"wrapS": wrap(map.wrap_u), "wrapT": wrap(map.wrap_v), "minFilter": min_filter, "magFilter": filter(map.mag_linear)}));
        let index = self.textures.len();
        self.textures
            .push(json!({"source": source, "sampler": sampler}));
        Ok(json!({"index": index, "texCoord": uv}))
    }

    fn add_material(&mut self, mat: &Material) -> Result<usize> {
        let mut material = json!({
            "name": mat.name,
            "doubleSided": true,
            "pbrMetallicRoughness": { "baseColorFactor": mat.base_color, "metallicFactor": mat.metallic, "roughnessFactor": mat.roughness },
            "emissiveFactor": mat.emissive
        });
        if mat.alpha_blend {
            material["alphaMode"] = json!("BLEND");
        } else if let Some(cutoff) = mat.alpha_cutoff {
            material["alphaMode"] = json!("MASK");
            material["alphaCutoff"] = json!(cutoff);
        }
        if mat.unlit {
            self.any_unlit = true;
            material["extensions"] = json!({"KHR_materials_unlit": {}});
        } else if mat.clearcoat[0] > 0. {
            self.any_clearcoat = true;
            material["extensions"] = json!({"KHR_materials_clearcoat": {
                "clearcoatFactor": mat.clearcoat[0],
                "clearcoatRoughnessFactor": mat.clearcoat[1],
            }});
        }
        let peak = mat.emissive.into_iter().fold(1_f32, f32::max);
        if !mat.unlit && (mat.thin_transmission() > 0. || mat.transmission_texture.is_some()) {
            self.any_transmission = true;
            if mat.volume.thickness > 0. {
                self.any_volume = true;
                let mut volume = json!({
                    "thicknessFactor": mat.volume.thickness,
                    "attenuationColor": mat.volume.color,
                });
                if let Some(distance) = mat.volume.distance {
                    volume["attenuationDistance"] = json!(distance);
                }
                material["extensions"]["KHR_materials_volume"] = volume;
            }
            material["extensions"]["KHR_materials_transmission"] =
                json!({"transmissionFactor": mat.transmission});
            if let Some(map) = &mat.transmission_texture {
                material["extensions"]["KHR_materials_transmission"]["transmissionTexture"] =
                    self.texture(map, 5)?;
            }
        }
        if peak > 1. {
            self.any_emissive_strength = true;
            material["emissiveFactor"] = json!(mat.emissive.map(|c| c / peak));
            material["extensions"]["KHR_materials_emissive_strength"] = json!({"emissiveStrength": peak});
        }
        if let Some(map) = &mat.base_color_texture {
            material["pbrMetallicRoughness"]["baseColorTexture"] = self.texture(map, 0)?;
        }
        if let Some(map) = &mat.metal_rough_texture {
            material["pbrMetallicRoughness"]["metallicRoughnessTexture"] = self.texture(map, 1)?;
        }
        if let Some(map) = &mat.normal_texture {
            let mut data = self.texture(map, 2)?;
            data["scale"] = json!(mat.normal_scale);
            material["normalTexture"] = data;
        }
        if let Some(map) = &mat.emissive_texture {
            material["emissiveTexture"] = self.texture(map, 3)?;
        }
        if let Some(map) = &mat.occlusion_texture {
            let mut data = self.texture(map, 4)?;
            data["strength"] = json!(mat.occlusion_strength);
            material["occlusionTexture"] = data;
        }
        let index = self.materials.len();
        self.materials.push(material);
        Ok(index)
    }

    fn write(mut self, mut w: impl Write, mesh: &Mesh) -> Result<()> {
        let mut primitives = Vec::new();
        let ranges = if mesh.primitives.is_empty() {
            vec![(0, mesh.vertices.len(), None)]
        } else {
            mesh.primitives
                .iter()
                .map(|p| (p.first as usize, p.count as usize, Some(p.material)))
                .collect()
        };
        let has_uvs = mesh.uvs.len() == mesh.vertices.len();
        let mut materials = HashMap::new();
        let mut fallback_material = None;
        for (first, count, material) in ranges {
            let end = first.checked_add(count).context("Invalid triangle range")?;
            let vertices = mesh
                .vertices
                .get(first..end)
                .context("Invalid triangle range")?;
            ensure!(count > 0 && count % 3 == 0, "Invalid triangle count");
            let mut attrs = json!({
                "POSITION": self.attr(count, vertices.iter().map(|v| v.position), true)?,
                "NORMAL": self.attr(count, vertices.iter().map(normalized), false)?,
                "COLOR_0": self.attr(count, vertices.iter().map(|v| v.color.map(|x| x.clamp(0., 1.))), false)?
            });
            let material_index = if let Some(id) = material {
                let mat = mesh.materials.get(id).context("Invalid material slot")?;
                ensure!(
                    has_uvs || mat.textures().next().is_none(),
                    "Textured material is missing UVs"
                );
                if has_uvs {
                    let uvs = &mesh.uvs[first..end];
                    let maps: [(&str, bool, fn(&TexCoords) -> [f32; 2]); 6] = [
                        ("TEXCOORD_0", mat.base_color_texture.is_some(), |v| v.base),
                        ("TEXCOORD_1", mat.metal_rough_texture.is_some(), |v| {
                            v.metal_rough
                        }),
                        ("TEXCOORD_2", mat.normal_texture.is_some(), |v| v.normal),
                        ("TEXCOORD_3", mat.emissive_texture.is_some(), |v| v.emissive),
                        ("TEXCOORD_4", mat.occlusion_texture.is_some(), |v| {
                            v.occlusion
                        }),
                        ("TEXCOORD_5", !mat.unlit && mat.transmission_texture.is_some(), |v| {
                            v.transmission
                        }),
                    ];
                    // glTF requires consecutive semantic indices, including unused intervening sets.
                    let last = maps
                        .iter()
                        .rposition(|(_, present, _)| *present)
                        .unwrap_or(0);
                    for &(name, _, accessor) in &maps[..=last] {
                        attrs[name] = json!(self.attr(
                            count,
                            uvs.iter().map(|uv| mat.tile_uv(accessor(uv))),
                            false
                        )?);
                    }
                }
                if let Some(&index) = materials.get(&id) {
                    index
                } else {
                    let index = self.add_material(mat)?;
                    materials.insert(id, index);
                    index
                }
            } else {
                if has_uvs {
                    attrs["TEXCOORD_0"] = json!(self.attr(
                        count,
                        mesh.uvs[first..end].iter().map(|uv| uv.base),
                        false
                    )?);
                }
                *fallback_material.get_or_insert_with(|| {
                    let index = self.materials.len();
                    self.materials.push(json!({"name":"Default Material","doubleSided":true,"pbrMetallicRoughness":{"metallicFactor":0.0,"roughnessFactor":0.8}}));
                    index
                })
            };
            primitives.push(json!({"attributes": attrs, "material": material_index, "mode": 4}));
        }
        let n = self.bin.len();
        self.align();
        let mut root = json!({
            "asset":{"version":"2.0","generator":"Rust3D"},
            "scene":0, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0,"name":mesh.name}],
            "meshes":[{"name":mesh.name,"primitives":primitives}],
            "buffers":[{"byteLength":n}], "bufferViews":self.views, "accessors":self.accessors,
            "materials":self.materials
        });
        if !self.images.is_empty() {
            root["images"] = json!(self.images);
            root["samplers"] = json!(self.samplers);
            root["textures"] = json!(self.textures);
        }
        let extensions_used = [
            self.any_unlit.then_some("KHR_materials_unlit"),
            self.any_transmission.then_some("KHR_materials_transmission"),
            self.any_volume.then_some("KHR_materials_volume"),
            self.any_clearcoat.then_some("KHR_materials_clearcoat"),
            self.any_emissive_strength.then_some("KHR_materials_emissive_strength"),
        ].into_iter().flatten().collect::<Vec<_>>();
        if !extensions_used.is_empty() {
            root["extensionsUsed"] = json!(extensions_used);
        }
        let mut metadata = serde_json::to_vec(&root)?;
        while metadata.len() % 4 != 0 {
            metadata.push(b' ');
        }
        let length = u32::try_from(28 + metadata.len() + self.bin.len())
            .context("GLB exceeds 32-bit size limits")?;
        w.write_all(b"glTF")?;
        w.write_all(&2_u32.to_le_bytes())?;
        w.write_all(&length.to_le_bytes())?;
        w.write_all(&(metadata.len() as u32).to_le_bytes())?;
        w.write_all(b"JSON")?;
        w.write_all(&metadata)?;
        w.write_all(&(self.bin.len() as u32).to_le_bytes())?;
        w.write_all(b"BIN\0")?;
        w.write_all(&self.bin)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_emission_exports_normalized_rgb_without_losing_clearcoat() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mesh = crate::import::load(&original)?;
        mesh.materials[0].emissive = [4., 16., 8.];
        mesh.materials[0].clearcoat = [0.5, 0.2];
        mesh.materials[0].transmission = 0.82;
        mesh.materials[0].volume = crate::mesh::GlassVolume {
            thickness: 0.23, color: [1., 0.7, 0.1], distance: Some(0.6),
        };
        let target = temp.path().join("bright.glb");
        write(&target, &mesh)?;
        let bytes = std::fs::read(&target)?;
        let parsed = gltf::Gltf::from_slice(&bytes)?;
        let mat = parsed.materials().next().unwrap();
        assert_eq!(mat.emissive_factor(), [0.25, 1., 0.5]);
        assert_eq!(mat.emissive_strength(), Some(16.));
        assert!(parsed.extensions_used().any(|s| s == "KHR_materials_emissive_strength"));
        let result = crate::import::load(&target)?;
        assert_eq!(result.materials[0].emissive, mesh.materials[0].emissive);
        assert_eq!(result.materials[0].clearcoat, mesh.materials[0].clearcoat);
        assert!(parsed.extensions_used().any(|s| s == "KHR_materials_transmission"));
        assert_eq!(result.materials[0].transmission, 0.82);
        assert!(parsed.extensions_used().any(|s| s == "KHR_materials_volume"));
        assert_eq!(result.materials[0].volume, mesh.materials[0].volume);
        assert_eq!(result.materials[0].alpha_blend, mesh.materials[0].alpha_blend);
        Ok(())
    }

    #[test]
    fn static_assets_round_trip_with_embedded_materials_without_overwriting() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let original =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
        let mut mesh = crate::import::load(&original)?;
        mesh.materials[0].uv_tiling = [3., 2.];
        let target = temp.path().join("mesh.glb");
        write(&target, &mesh)?;
        let bytes = std::fs::read(&target)?;
        let parsed = gltf::Gltf::from_slice(&bytes)?;
        assert!(parsed.document.images().count() > 0);
        let result = crate::import::load(&target)?;
        assert_eq!(result.vertices.len(), mesh.vertices.len());
        assert_eq!(result.materials.len(), mesh.materials.len());
        assert_eq!(result.materials[0].base_color, mesh.materials[0].base_color);
        assert_eq!(result.materials[0].uv_tiling, [1., 1.]);
        for section in &mesh.primitives {
            let first = section.first as usize;
            let end = first + section.count as usize;
            let mat = &mesh.materials[section.material];
            for (authored, exported) in mesh.uvs[first..end].iter().zip(&result.uvs[first..end]) {
                assert_eq!(exported.base, mat.tile_uv(authored.base));
                if mat.normal_texture.is_some() {
                    assert_eq!(exported.normal, mat.tile_uv(authored.normal));
                }
            }
        }
        assert_eq!(
            result.materials[0].normal_texture.is_some(),
            mesh.materials[0].normal_texture.is_some()
        );
        assert!(write(&target, &mesh).is_err());
        assert_eq!(std::fs::read(&target)?, bytes);

        let obj = temp.path().join("mesh.obj");
        write(&obj, &mesh)?;
        assert_eq!(
            crate::import::load(&obj)?.vertices.len(),
            mesh.vertices.len()
        );
        Ok(())
    }
}
