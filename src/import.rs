//! Mesh and animation interchange. Imported scene transforms are baked into a right-handed,
//! Y-up triangle list. GLB materials use embedded PNG/JPEG maps.
use crate::mesh::{ImportedImage, Material, Mesh, Primitive, TexCoords, TextureMap, Vertex, Wrap};
use anyhow::{anyhow, ensure, Context, Result};
use glam::{Affine2, Mat4, Vec2, Vec3};
use gltf::{buffer::Source, mesh::Mode};
use std::{
    collections::HashMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

pub const EXTENSIONS: &[&str] = &["glb", "gltf", "vrm", "vrma", "bvh", "fbx", "obj"];
// OBJ/FBX and non-index accessor limits are independent of static GPU streams.
const VERTEX_LIMIT: usize = 3_000_000;
// The renderer submits separate position/normal/color and material UV buffers.
// Budget each against the default wgpu device limit, rounding to whole faces.
const STREAM_BUDGET: usize = 256 * 1024 * 1024;
pub(crate) const GLTF_TRIANGLES: usize = {
    let vertex = std::mem::size_of::<[Vertex; 3]>();
    let uv = std::mem::size_of::<[TexCoords; 3]>();
    STREAM_BUDGET / if vertex > uv { vertex } else { uv }
};
pub(crate) const ALLOCATOR_LIMIT: usize = 256 * 1024 * 1024;
const COLOR: [f32; 3] = [0.58, 0.68, 0.78];

pub fn load(path: &Path) -> Result<Mesh> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        EXTENSIONS.contains(&ext.as_str()),
        "choose a GLB, glTF, VRM, VRMA, BVH, FBX, or OBJ file"
    );
    let bytes = if ext == "gltf" {
        crate::gltf_package::pack(path)?
    } else {
        let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        ensure!(file.metadata()?.is_file(), "choose a regular asset file");
        let mut bytes = Vec::new();
        if ext == "bvh" {
            file.take(crate::rig::bvh::MAX_BYTES + 1).read_to_end(&mut bytes)?;
        } else if ext == "fbx" {
            file.take(ALLOCATOR_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= ALLOCATOR_LIMIT, "FBX file exceeds 256 MiB");
        } else {
            file.read_to_end(&mut bytes)?;
        }
        bytes
    };
    let mut mesh = Mesh::default();
    match ext.as_str() {
        "glb" | "gltf" | "vrm" => glb(&bytes, &mut mesh)?,
        "vrma" => vrma(&bytes, &mut mesh)?,
        "bvh" => {
            let label = path.file_stem().unwrap_or_default().to_string_lossy();
            mesh.rig = Some(Arc::new(crate::rig::Rig::read_bvh(&bytes, &label)?));
        }
        "fbx" => {
            let scene = load_ufbx(&bytes, ufbx::FileFormat::Fbx)?;
            let rig = match crate::rig::Rig::read_native_fbx(&scene, &mut mesh) {
                Ok(rig) => rig,
                Err(err) if !scene.meshes.is_empty() => {
                    // Preserve the previous static-import workflow for an unsupported skin.
                    mesh.vertices.clear();
                    mesh.warnings.push(format!("FBX imported as static geometry: {err:#}"));
                    None
                }
                Err(err) => return Err(err),
            };
            if let Some(rig) = rig {
                mesh.rig = Some(Arc::new(rig));
            } else {
                for node in &scene.nodes {
                    ufbx_node_triangles(node, &mut mesh.vertices, |_, _| Ok(()))?;
                }
            }
        }
        "obj" => {
            let scene = load_ufbx(&bytes, ufbx::FileFormat::Obj)?;
            for node in &scene.nodes {
                ufbx_node_triangles(node, &mut mesh.vertices, |_, _| Ok(()))?;
            }
        }
        _ => unreachable!(),
    }
    ensure!(
        mesh.rig.as_ref().is_some_and(|rig| rig.animation_only()) || !mesh.vertices.is_empty(),
        "the asset contains no supported nondegenerate triangles"
    );
    mesh.name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok(mesh)
}

fn emit<const LIMIT: usize>(out: &mut Vec<Vertex>, p: [Vec3; 3], n: [Vec3; 3], color: [f32; 3]) -> Result<()> {
    ensure!(
        p.iter()
            .all(|v| v.is_finite() && v.abs().max_element() <= 1.0e12),
        "invalid transformed vertex position"
    );
    let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
    if normal == Vec3::ZERO {
        return Ok(());
    }
    ensure!(
        out.len() <= LIMIT - 3,
        "the asset exceeds the {} triangle import limit", LIMIT / 3
    );
    for (position, source_normal) in p.into_iter().zip(n) {
        let source_normal = source_normal.normalize_or_zero();
        out.push(Vertex {
            position: position.to_array(),
            normal: if source_normal == Vec3::ZERO {
                normal
            } else {
                source_normal
            }
            .to_array(),
            color: color.map(|c| if c.is_finite() { c.clamp(0., 1.) } else { 0.65 }),
        });
    }
    Ok(())
}

fn check_accessor_range(
    offset: usize,
    count: usize,
    element: usize,
    stride: usize,
    length: usize,
) -> Result<()> {
    ensure!(
        stride >= element
            && (count - 1)
                .checked_mul(stride)
                .and_then(|end| end.checked_add(element))
                .and_then(|end| end.checked_add(offset))
                .is_some_and(|end| end <= length),
        "GLB accessor exceeds its buffer view"
    );
    Ok(())
}

fn validate_embedded_accessors(asset: &gltf::Document, binary: &[u8]) -> Result<()> {
    for b in asset.buffers() {
        ensure!(
            matches!(b.source(), Source::Bin) && b.length() <= binary.len(),
            "GLB geometry must use a valid embedded buffer"
        );
    }
    for view in asset.views() {
        ensure!(
            view.offset()
                .checked_add(view.length())
                .is_some_and(|end| end <= view.buffer().length())
                && view
                    .stride()
                    .is_none_or(|stride| (4..=252).contains(&stride)),
            "invalid GLB buffer view"
        );
    }
    // An indexed primitive can have many more corners than source positions.
    // Do not lift the cap on unrelated animation, skin or vertex attributes.
    let index_ids: std::collections::HashSet<_> = asset.meshes()
        .flat_map(|m| m.primitives())
        .filter_map(|p| p.indices().map(|a| a.index()))
        .collect();
    for accessor in asset.accessors() {
        let limit = if index_ids.contains(&accessor.index())
            && accessor.dimensions() == gltf::accessor::Dimensions::Scalar
        { GLTF_TRIANGLES * 3 } else { VERTEX_LIMIT };
        ensure!(
            (1..=limit).contains(&accessor.count()),
            "invalid or oversized GLB accessor"
        );
        // Out-of-range offsets and size arithmetic must be rejected before constructing
        // upstream iterators, which expect validator-checked accessor ranges.
        if let Some(view) = accessor.view() {
            check_accessor_range(
                accessor.offset(),
                accessor.count(),
                accessor.size(),
                view.stride().unwrap_or(accessor.size()),
                view.length(),
            )?;
        }
        if let Some(sparse) = accessor.sparse() {
            ensure!(
                (1..=accessor.count()).contains(&sparse.count()),
                "invalid GLB sparse accessor count"
            );
            let indices = sparse.indices();
            let values = sparse.values();
            check_accessor_range(
                indices.offset(),
                sparse.count(),
                indices.index_type().size(),
                indices.index_type().size(),
                indices.view().length(),
            )?;
            check_accessor_range(
                values.offset(),
                sparse.count(),
                accessor.size(),
                accessor.size(),
                values.view().length(),
            )?;
        }
    }
    Ok(())
}

fn vrma(bytes: &[u8], out: &mut Mesh) -> Result<()> {
    ensure!(bytes.starts_with(b"glTF"), "VRM Animation must use the binary glTF container");
    let container = gltf::binary::Glb::from_slice(bytes)?;
    let metadata: serde_json::Value = serde_json::from_slice(&container.json)?;
    let mut json: gltf::json::Root = gltf::json::deserialize::from_slice(&container.json)?;
    json.extensions_required.retain(|name| name != "VRMC_vrm_animation");
    let asset = gltf::Document::from_json(json).context("validate VRM Animation glTF")?;
    let binary = container.bin.as_deref().context("Missing embedded VRM Animation data")?;
    ensure!(asset.buffers().len() == 1, "VRM Animation must contain one embedded buffer");
    validate_embedded_accessors(&asset, binary)?;
    out.rig = Some(Arc::new(crate::rig::Rig::read_vrma(&asset, binary, &metadata)?));
    let extension = &metadata["extensions"]["VRMC_vrm_animation"];
    if extension.get("expressions").is_some() || extension.get("lookAt").is_some() {
        out.warnings.push("Imported humanoid body motion. VRM Animation expressions and LookAt are not supported.".into());
    }
    Ok(())
}

fn budget_faces(current: usize, mode: Mode, count: usize) -> Result<usize> {
    let added = match mode {
        Mode::Triangles => {
            ensure!(count % 3 == 0, "triangle list has an incomplete face");
            count / 3
        }
        Mode::TriangleFan | Mode::TriangleStrip => count.saturating_sub(2),
        _ => 0,
    };
    let total = current.checked_add(added).context("GLB triangle count overflow")?;
    ensure!(total <= GLTF_TRIANGLES,
        "GLB expands to at least {total} triangles across scene nodes; maximum {GLTF_TRIANGLES} (256 MiB per geometry buffer). Split the scene into separate assets.");
    Ok(total)
}

fn glb(bytes: &[u8], out: &mut Mesh) -> Result<()> {
    ensure!(
        bytes.starts_with(b"glTF"),
        "GLB/VRM files must use the binary glTF container"
    );
    let container = gltf::binary::Glb::from_slice(bytes)?;
    let mut json: gltf::json::Root = gltf::json::deserialize::from_slice(&container.json)?;
    // These extensions alter presentation, avatar semantics or animation, not the
    // static primitive positions we read. Do not bypass geometry compression.
    json.extensions_required.retain(|name| {
        !matches!(
            name.as_str(),
            "VRM"
                | "VRMC_vrm"
                | "VRMC_materials_mtoon"
                | "VRMC_springBone"
                | "VRMC_node_constraint"
                | "KHR_materials_unlit"
                | TRANSMISSION
                | VOLUME
                | UV_TRANSFORM
        )
    });
    let asset = gltf::Document::from_json(json).context("validate binary glTF")?;
    // This entry point loads a mesh, not a level. Report the distinction
    // explicitly rather than silently discarding a scene's illumination.
    if let Some(count) = asset.lights().map(|lights| lights.count()).filter(|&n| n > 0) {
        out.warnings.push(format!(
            "GLB declares {count} KHR_lights_punctual light(s). Mesh import does not create light actors; add lights in the scene."
        ));
    }
    let binary = container
        .bin
        .as_deref()
        .context("missing embedded GLB geometry buffer")?;
    validate_embedded_accessors(&asset, binary)?;
    let scene = asset
        .default_scene()
        .or_else(|| asset.scenes().next())
        .context("missing glTF scene")?;
    // Count instances, not just unique meshes, before decoding any images.
    // Strips and fans expand to n-2 faces. Count degenerate candidates too
    // to bound expansion work; emit still omits zero-area faces as before.
    let mut stack: Vec<_> = scene
        .nodes()
        .map(|node| (node, Mat4::IDENTITY, 0))
        .collect();
    let mut visited = 0;
    let mut draws = Vec::new();
    let mut faces = 0;
    while let Some((node, parent, depth)) = stack.pop() {
        visited += 1;
        ensure!(
            depth <= 128 && visited <= 100_000,
            "glTF scene hierarchy exceeds import limits"
        );
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        ensure!(world.is_finite(), "invalid glTF node transform");
        stack.extend(node.children().map(|child| (child, world, depth + 1)));
        let Some(mesh) = node.mesh() else { continue };
        for prim in mesh.primitives() {
            let count = prim.indices().or_else(|| prim.get(&gltf::Semantic::Positions))
                .map_or(0, |a| a.count());
            faces = budget_faces(faces, prim.mode(), count)?;
        }
        draws.push((node, world, mesh));
    }
    let corners = faces * 3;
    out.vertices.try_reserve_exact(corners).context("reserve GLB vertex stream")?;
    out.uvs.try_reserve_exact(corners).context("reserve GLB UV stream")?;
    let mut rig = match crate::rig::Rig::read(&asset, binary) {
        Ok(value) => value,
        Err(err) => {
            out.warnings
                .push(format!("Imported as static geometry: {err:#}"));
            None
        }
    };
    let mouth = if rig.is_some() {
        let data: serde_json::Value = serde_json::from_slice(&container.json)?;
        crate::mouth::Bindings::read(&data)
    } else {
        crate::mouth::Bindings::default()
    };
    let mut images = ImageCache::default();
    let mut material_indices = HashMap::new();
    for (node, world, mesh) in draws {
        let determinant = world.determinant();
        let direction = world.inverse().transpose();
        for prim in mesh.primitives() {
            if !matches!(
                prim.mode(),
                Mode::Triangles | Mode::TriangleFan | Mode::TriangleStrip
            ) {
                continue;
            }
            let reader = prim.reader(|_| Some(binary));
            let positions = reader
                .read_positions()
                .context("missing binary positions")?;
            ensure!(
                positions.len() <= VERTEX_LIMIT,
                "vertex accessor exceeds import limits"
            );
            let positions: Vec<_> = positions.map(Vec3::from_array).collect();
            let vertex_colors = reader.read_colors(0).map(|colors| {
                colors
                    .into_rgb_f32()
                    .map(|color| color.map(|c| if c.is_finite() { c.clamp(0., 1.) } else { 1. }))
                    .collect::<Vec<_>>()
            });
            let normals: Vec<_> = if let Some(normals) = reader.read_normals() {
                ensure!(
                    normals.len() == positions.len(),
                    "normal and position counts differ"
                );
                normals.map(Vec3::from_array).collect()
            } else {
                Vec::new()
            };
            let indices: Vec<u32> = if let Some(indices) = reader.read_indices() {
                let indices = indices.into_u32();
                ensure!(
                    indices.len() <= GLTF_TRIANGLES * 3,
                    "index accessor exceeds import limits"
                );
                indices.collect()
            } else {
                (0..positions.len() as u32).collect()
            };
            ensure!(
                indices.iter().all(|i| (*i as usize) < positions.len()),
                "triangle index outside position data"
            );
            let source_material = prim.material();
            let material = *material_indices
                .entry(source_material.index())
                .or_insert_with(|| {
                    let index = out.materials.len();
                    if let Some(rgb) = source_hdr(&source_material) {
                        out.source_hdr.insert(index, rgb);
                    }
                    out.materials.push(read_material(
                        &asset,
                        source_material,
                        binary,
                        &mut images,
                        &mut out.warnings,
                    ));
                    index
                });
            let descriptor = &out.materials[material];
            let mut selected_uv = |map: Option<&TextureMap>| -> Vec<[f32; 2]> {
                let Some(map) = map else {
                    return Vec::new();
                };
                if let Some(values) = reader.read_tex_coords(map.tex_coord) {
                    let values = values.into_f32();
                    if values.len() == positions.len() {
                        return values
                            .map(|uv| {
                                let uv = Vec2::from_array(uv.map(bounded_uv));
                                map.uv_transform.transform_point2(uv).to_array().map(bounded_uv)
                            })
                            .collect();
                    }
                }
                let message = format!(
                    "Material {} has no matching TEXCOORD_{}; missing UVs use (0, 0).",
                    descriptor.name, map.tex_coord
                );
                if !out.warnings.contains(&message) {
                    out.warnings.push(message);
                }
                Vec::new()
            };
            let base = if descriptor.base_color_texture.is_some() {
                selected_uv(descriptor.base_color_texture.as_ref())
            } else {
                reader
                    .read_tex_coords(0)
                    .map(|values| {
                        values
                            .into_f32()
                            .map(|uv| {
                                uv.map(|v| {
                                    if v.is_finite() {
                                        v.clamp(-1.0e6, 1.0e6)
                                    } else {
                                        0.
                                    }
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            let mr = selected_uv(descriptor.metal_rough_texture.as_ref());
            let normal_uv = selected_uv(descriptor.normal_texture.as_ref());
            let emissive_uv = selected_uv(descriptor.emissive_texture.as_ref());
            let occlusion_uv = selected_uv(descriptor.occlusion_texture.as_ref());
            let transmission_uv = selected_uv(descriptor.transmission_texture.as_ref());
            let skin_index = node.skin().map(|skin| skin.index());
            let skin_attrs = if let (Some(binding), Some(skin)) = (&rig, skin_index) {
                let palette = binding.palette_size(skin);
                let decoded = reader.read_joints(0).zip(reader.read_weights(0)).and_then(
                    |(joints, weights)| {
                        let joints = joints.into_u16();
                        let weights = weights.into_f32();
                        if joints.len() != positions.len()
                            || weights.len() != positions.len()
                            || positions.len() > crate::rig::MAX_VERTICES
                            || reader.read_joints(1).is_some()
                        {
                            return None;
                        }
                        joints
                            .zip(weights)
                            .map(|(joints, mut weights)| {
                                if weights.iter().any(|w| !(0. ..=1.).contains(w))
                                    || joints
                                        .iter()
                                        .zip(weights)
                                        .any(|(&j, w)| w > 0. && usize::from(j) >= palette)
                                {
                                    return None;
                                }
                                let sum: f32 = weights.iter().sum();
                                if sum <= 1e-7 {
                                    return None;
                                }
                                weights.iter_mut().for_each(|w| *w /= sum);
                                Some((joints, weights))
                            })
                            .collect::<Option<Vec<_>>>()
                    },
                );
                if decoded.is_none() {
                    out.warnings.push("Imported as static geometry: skin attributes exceed supported bounds or use more than four influences.".into());
                    rig = None;
                }
                decoded
            } else {
                None
            };
            let morph = if skin_attrs.is_some() {
                mouth.primitive(
                    node.index(),
                    mesh.index(),
                    prim.clone(),
                    binary,
                    positions.len(),
                )
            } else {
                Vec::new()
            };
            let mut expanded: Vec<Vec<[Vec3; 2]>> = vec![Vec::new(); crate::mouth::TOTAL_MORPHS];
            let mut influences = Vec::new();
            let first = out.vertices.len();
            let mut triangle = |mut ids: [u32; 3]| -> Result<()> {
                if determinant < 0. {
                    ids.swap(1, 2);
                }
                let ids = ids.map(|i| i as usize);
                let p = ids.map(|i| world.transform_point3(positions[i]));
                let n = ids.map(|i| {
                    normals
                        .get(i)
                        .map(|n| direction.transform_vector3(*n))
                        .unwrap_or(Vec3::ZERO)
                });
                let offset = out.vertices.len();
                emit::<{ GLTF_TRIANGLES * 3 }>(&mut out.vertices, p, n, [1.; 3])?;
                if offset != out.vertices.len() {
                    if let Some(colors) = &vertex_colors {
                        for (vertex, index) in out.vertices[offset..].iter_mut().zip(ids) {
                            vertex.color = colors.get(index).copied().unwrap_or([1.; 3]);
                        }
                    }
                    if let Some(skin) = &skin_attrs {
                        if offset + 3 <= crate::rig::MAX_VERTICES {
                            for (vertex, i) in out.vertices[offset..].iter().zip(ids) {
                                for (dst, deltas) in expanded.iter_mut().zip(&morph) {
                                    if let Some(delta) = deltas.get(i) {
                                        dst.push(*delta);
                                    }
                                }
                                let (joints, weights) = skin[i];
                                influences.push(crate::rig::Influence {
                                    position: positions[i],
                                    normal: normals.get(i).copied().unwrap_or_else(|| {
                                        world
                                            .transpose()
                                            .transform_vector3(Vec3::from_array(vertex.normal))
                                            .normalize_or_zero()
                                    }),
                                    joints,
                                    weights,
                                });
                            }
                        }
                    }
                    out.uvs.extend(ids.map(|i| TexCoords {
                        base: base.get(i).copied().unwrap_or_default(),
                        metal_rough: mr.get(i).copied().unwrap_or_default(),
                        normal: normal_uv.get(i).copied().unwrap_or_default(),
                        emissive: emissive_uv.get(i).copied().unwrap_or_default(),
                        occlusion: occlusion_uv.get(i).copied().unwrap_or_default(),
                        transmission: transmission_uv.get(i).copied().unwrap_or_default(),
                    }));
                }
                Ok(())
            };
            match prim.mode() {
                Mode::Triangles => {
                    ensure!(
                        indices.len() % 3 == 0,
                        "triangle list has an incomplete face"
                    );
                    for c in indices.chunks_exact(3) {
                        triangle([c[0], c[1], c[2]])?;
                    }
                }
                Mode::TriangleStrip => {
                    for (i, c) in indices.windows(3).enumerate() {
                        triangle(if i % 2 == 0 {
                            [c[0], c[1], c[2]]
                        } else {
                            [c[1], c[0], c[2]]
                        })?;
                    }
                }
                Mode::TriangleFan => {
                    for c in indices.get(1..).unwrap_or_default().windows(2) {
                        triangle([indices[0], c[0], c[1]])?;
                    }
                }
                _ => unreachable!(),
            }
            let count = out.vertices.len() - first;
            if rig.is_some() && out.vertices.len() > crate::rig::MAX_VERTICES {
                out.warnings.push(
                    "Imported as static geometry: rig exceeds 450,000 expanded vertices.".into(),
                );
                rig = None;
            } else if let (Some(rig), Some(skin)) = (&mut rig, skin_index) {
                if !influences.is_empty() {
                    rig.spans.push(crate::rig::Span {
                        first,
                        skin,
                        vertices: influences,
                        morphs: expanded,
                    });
                }
            }
            if count > 0 {
                out.primitives.push(Primitive {
                    first: first as u32,
                    count: count as u32,
                    material,
                });
            }
        }
    }
    if let Some(mut rig) = rig.filter(|value| !value.spans.is_empty()) {
        rig.binary_morphs = mouth.binary;
        rig.blink_rules = mouth.blink_rules;
        rig.set_raw_names(mouth.raw_names(), mouth.raw_semantic_names());
        match rig.read_embedded_raw_morphs(&asset, binary, &mouth) {
            Ok(count) if count > 0 => out.warnings.push(format!(
                "Skipped {count} morph animation channel(s) without an unambiguous raw shape binding")),
            Err(error) => out.warnings.push(format!("Skipped embedded blend-shape animation: {error:#}")),
            _ => {}
        }
        rig.read_humanoid(&asset, &container.json);
        if asset
            .extensions_used()
            .any(|e| matches!(e, "VRM" | "VRMC_vrm"))
        {
            rig.add_vrm_preview_clips(&container.json);
        }
        rig.source = out.vertices.clone();
        rig.calibrate_grounded_soles();
        if let Some(rest) = rig.pose(None, 0., 24) {
            out.vertices = rest;
            out.rig = Some(Arc::new(rig));
        }
    }
    Ok(())
}

const UV_TRANSFORM: &str = "KHR_texture_transform";

fn bounded_uv(value: f32) -> f32 {
    if value.is_finite() { value.clamp(-1.0e6, 1.0e6) } else { 0.0 }
}

#[derive(serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TextureTransform {
    offset: [f32; 2],
    scale: [f32; 2],
    rotation: f32,
    tex_coord: Option<u32>,
}

impl Default for TextureTransform {
    fn default() -> Self {
        Self { offset: [0., 0.], scale: [1., 1.], rotation: 0., tex_coord: None }
    }
}

impl TextureTransform {
    fn from_extension(extension: Option<&serde_json::Value>, warnings: &mut Vec<String>) -> Self {
        match extension {
            None => Self::default(),
            Some(value) => match serde_json::from_value::<Self>(value.clone()) {
                Ok(transform) if transform.offset.into_iter().chain(transform.scale)
                    .chain([transform.rotation]).all(f32::is_finite) => transform,
                _ => {
                    let message = "Ignored invalid KHR_texture_transform; used the original UV set and mapping.";
                    if !warnings.iter().any(|warning| warning == message) { warnings.push(message.into()); }
                    Self::default()
                }
            },
        }
    }

    fn affine(&self) -> Affine2 {
        Affine2::from_scale_angle_translation(Vec2::from_array(self.scale), self.rotation, Vec2::from_array(self.offset))
    }
}
#[derive(Default)]
struct ImageCache {
    items: HashMap<usize, Option<Arc<ImportedImage>>>,
}

impl ImageCache {
    fn map(
        &mut self,
        texture: gltf::Texture<'_>,
        tex_coord: u32,
        extension: Option<&serde_json::Value>,
        bin: &[u8],
        warnings: &mut Vec<String>,
    ) -> Option<TextureMap> {
        use gltf::texture::{MagFilter, MinFilter, WrappingMode};
        let source = texture.source();
        let index = source.index();
        let image = if let Some(image) = self.items.get(&index) {
            image.clone()
        } else {
            let name = source
                .name()
                .or_else(|| texture.name())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Image {index}"));
            let image = self
                .decode_image(source, bin, name.clone())
                .map(Arc::new)
                .map_err(|e| warnings.push(format!("{name}: {e:#}")))
                .ok();
            self.items.insert(index, image.clone());
            image
        }?;
        let wrap = |mode| match mode {
            WrappingMode::ClampToEdge => Wrap::Clamp,
            WrappingMode::MirroredRepeat => Wrap::Mirror,
            WrappingMode::Repeat => Wrap::Repeat,
        };
        let sampler = texture.sampler();
        let transform = TextureTransform::from_extension(extension, warnings);
        Some(TextureMap {
            image,
            tex_coord: transform.tex_coord.unwrap_or(tex_coord),
            uv_transform: transform.affine(),
            wrap_u: wrap(sampler.wrap_s()),
            wrap_v: wrap(sampler.wrap_t()),
            min_linear: !matches!(
                sampler.min_filter(),
                Some(
                    MinFilter::Nearest
                        | MinFilter::NearestMipmapNearest
                        | MinFilter::NearestMipmapLinear
                )
            ),
            mag_linear: !matches!(sampler.mag_filter(), Some(MagFilter::Nearest)),
            mip_linear: match sampler.min_filter() {
                Some(MinFilter::Nearest | MinFilter::Linear) => None,
                Some(MinFilter::NearestMipmapNearest | MinFilter::LinearMipmapNearest) => Some(false),
                _ => Some(true),
            },
        })
    }

    fn decode_image(
        &mut self,
        source: gltf::Image<'_>,
        bin: &[u8],
        name: String,
    ) -> Result<ImportedImage> {
        use gltf::image::Source;
        let Source::View { view, mime_type } = source.source() else {
            anyhow::bail!("external and URI images are not imported; export the GLB with embedded PNG or JPEG.");
        };
        let format = match mime_type {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            _ => anyhow::bail!("unsupported texture format {mime_type}; use PNG or JPEG."),
        };
        let data = bin
            .get(view.offset()..view.offset() + view.length())
            .context("image view lies outside the GLB buffer")?;
        const MAX_IMAGE_DECODE_BYTES: u64 = 128 * 1024 * 1024;
        let (width, height) =
            image::ImageReader::with_format(Cursor::new(data), format).into_dimensions()?;
        ensure!(
            width > 0 && height > 0 && width <= 4096 && height <= 4096,
            "texture exceeds the 4096 × 4096 limit."
        );
        let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(MAX_IMAGE_DECODE_BYTES);
        reader.limits(limits);
        let rgba = reader.decode()?.into_rgba8().into_raw();
        Ok(ImportedImage {
            name,
            width,
            height,
            rgba,
        })
    }
}

const VOLUME: &str = "KHR_materials_volume";

fn scalar_volume(value: Option<&serde_json::Value>, name: &str, warnings: &mut Vec<String>) -> crate::mesh::GlassVolume {
    let Some(value) = value else { return Default::default() };
    let parse = || {
        let fields = value.as_object()?;
        if fields.contains_key("thicknessTexture") { return None; }
        let thickness = match fields.get("thicknessFactor") {
            Some(t) => t.as_f64()? as f32,
            None => 0.,
        };
        let color: [f32; 3] = match fields.get("attenuationColor") {
            Some(rgb) => serde_json::from_value(rgb.clone()).ok()?,
            None => [1.; 3],
        };
        let distance = match fields.get("attenuationDistance") {
            Some(d) => Some(d.as_f64()? as f32),
            None => None,
        };
        (thickness.is_finite() && thickness >= 0.
            && color.iter().all(|v| (0. ..=1.).contains(v))
            && distance.is_none_or(|d| d.is_finite() && d > 0.))
            .then_some(crate::mesh::GlassVolume { thickness, color, distance })
    };
    parse().unwrap_or_else(|| {
        warnings.push(format!("Material {name}: invalid or texture-driven {VOLUME}; using thin transmission."));
        Default::default()
    })
}

const TRANSMISSION: &str = "KHR_materials_transmission";

fn scalar_transmission(value: Option<&serde_json::Value>, name: &str, warnings: &mut Vec<String>) -> f32 {
    let Some(value) = value else { return 0. };
    let Some(extension) = value.as_object() else {
        warnings.push(format!("Material {name}: malformed {TRANSMISSION}; using 0."));
        return 0.;
    };
    match extension.get("transmissionFactor") {
        None => 0.,
        Some(v) => match v.as_f64() {
            Some(t) if (0. ..=1.).contains(&t) => t as f32,
            _ => {
                warnings.push(format!("Material {name}: invalid {TRANSMISSION}.transmissionFactor; using 0."));
                0.
            }
        },
    }
}

const CLEARCOAT: &str = "KHR_materials_clearcoat";

fn scalar_clearcoat(
    value: Option<&serde_json::Value>,
    name: &str,
    unlit: bool,
    warnings: &mut Vec<String>,
) -> [f32; 2] {
    let Some(value) = value else { return [0.; 2] };
    if unlit {
        warnings.push(format!("Material {name}: {CLEARCOAT} is not used with unlit materials."));
        return [0.; 2];
    }
    let Some(object) = value.as_object() else {
        warnings.push(format!("Material {name}: malformed {CLEARCOAT}; clearcoat disabled."));
        return [0.; 2];
    };
    let mut factor = |field| {
        let Some(value) = object.get(field) else { return 0. };
        match value.as_f64() {
            Some(v) if (0. ..=1.).contains(&v) => v as f32,
            _ => {
                warnings.push(format!("Material {name}: invalid {CLEARCOAT}.{field}; using 0."));
                0.
            }
        }
    };
    let result = [factor("clearcoatFactor"), factor("clearcoatRoughnessFactor")];
    for field in ["clearcoatTexture", "clearcoatRoughnessTexture", "clearcoatNormalTexture"] {
        if object.contains_key(field) {
            warnings.push(format!(
                "Material {name}: {CLEARCOAT}.{field} is unsupported; using scalar clearcoat with the geometric surface normal."
            ));
        }
    }
    result
}

// Keep legacy project appearance on reopen. Recover authored linear color
// separately, clamping all channels by one common multiplier before any
// extreme strength can overflow. The texture is still applied exactly once.
fn source_hdr(material: &gltf::Material<'_>) -> Option<[f32; 3]> {
    use crate::mesh::MAX_MATERIAL_EMISSION;
    let strength = material.emissive_strength()?;
    let rgb = material.emissive_factor();
    if !strength.is_finite() || !rgb.iter().all(|v| v.is_finite() && *v >= 0.) {
        return None;
    }
    let peak = rgb.into_iter().fold(0_f32, f32::max);
    if peak <= 0. || strength <= 64. / peak { return None; }
    let gain = strength.min(MAX_MATERIAL_EMISSION / peak);
    Some(rgb.map(|v| (v * gain).min(MAX_MATERIAL_EMISSION)))
}

fn read_material(
    document: &gltf::Document,
    material: gltf::Material<'_>,
    bin: &[u8],
    cache: &mut ImageCache,
    warnings: &mut Vec<String>,
) -> Material {
    let name = material.name().map(str::to_owned).unwrap_or_else(|| {
        material
            .index()
            .map_or_else(|| "Default Material".into(), |i| format!("Material {i}"))
    });
    let pbr = material.pbr_metallic_roughness();
    let base_color_texture = pbr
        .base_color_texture()
        .and_then(|t| cache.map(t.texture(), t.tex_coord(), t.extension_value(UV_TRANSFORM), bin, warnings));
    let metal_rough_texture = pbr
        .metallic_roughness_texture()
        .and_then(|t| cache.map(t.texture(), t.tex_coord(), t.extension_value(UV_TRANSFORM), bin, warnings));
    let normal = material.normal_texture();
    let normal_texture = normal
        .as_ref()
        .and_then(|t| cache.map(t.texture(), t.tex_coord(), t.extension_value(UV_TRANSFORM), bin, warnings));
    let normal_scale = normal.map_or(1., |t| t.scale()).clamp(-16., 16.);
    use gltf::material::AlphaMode;
    let alpha_cutoff =
        (material.alpha_mode() == AlphaMode::Mask).then(|| material.alpha_cutoff().unwrap_or(0.5));
    let emissive_texture = material
        .emissive_texture()
        .and_then(|t| cache.map(t.texture(), t.tex_coord(), t.extension_value(UV_TRANSFORM), bin, warnings));
    let occlusion = material.occlusion_texture();
    let occlusion_texture = occlusion
        .as_ref()
        .and_then(|t| cache.map(t.texture(), t.tex_coord(), t.extension_value(UV_TRANSFORM), bin, warnings));
    let mut emissive = material.emissive_factor();
    if let Some(strength) = material.emissive_strength() {
        if strength.is_finite() && strength >= 0. {
            // Scale linear RGB before the existing texture multiplication.
            // Preserve the original scene lighting unless a slot opts in.
            let peak = emissive.into_iter().fold(0_f32, f32::max);
            let limit = if peak > 0. { 64. / peak } else { f32::MAX };
            if strength > limit {
                warnings.push(format!("Material {name}: emissive peak limited to 64 by default. Use Source HDR in Material Details (up to 2048)."));
            }
            emissive = emissive.map(|v| (v * strength.min(limit)).min(64.));
        } else {
            warnings.push(format!("Material {name}: invalid emissiveStrength; using 1."));
        }
    }
    let extension = material.extension_value(TRANSMISSION);
    let mut transmission = scalar_transmission(extension, &name, warnings);
    // gltf::Document does not validate references inside custom extensions.
    // Resolve the index without indexing into the image array directly.
    let transmission_texture = extension.and_then(|ext| ext.get("transmissionTexture")).and_then(|info| {
        let resolve = || {
            let index = usize::try_from(info.get("index")?.as_u64()?).ok()?;
            let coord = match info.get("texCoord") {
                Some(value) => u32::try_from(value.as_u64()?).ok()?,
                None => 0,
            };
            Some((document.textures().nth(index)?, coord))
        };
        let map = resolve().and_then(|(texture, coord)| {
            let transform = info.get("extensions").and_then(|ext| ext.get(UV_TRANSFORM));
            cache.map(texture, coord, transform, bin, warnings)
        });
        if map.is_none() {
            // Never turn a masked frame into a clear pane on a broken reference.
            transmission = 0.;
            warnings.push(format!("Material {name}: invalid {TRANSMISSION}.transmissionTexture; transmission disabled."));
        }
        map
    });
    let volume = scalar_volume(material.extension_value(VOLUME), &name, warnings);
    let clearcoat = scalar_clearcoat(material.extension_value(CLEARCOAT), &name, material.unlit(), warnings);
    Material {
        name,
        base_color: pbr.base_color_factor(),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        clearcoat,
        transmission,
        volume,
        transmission_texture,
        base_color_texture,
        metal_rough_texture,
        normal_texture,
        normal_scale,
        uv_tiling: crate::mesh::identity_tiling(),
        alpha_cutoff,
        alpha_blend: material.alpha_mode() == AlphaMode::Blend,
        emissive,
        emissive_texture,
        occlusion_strength: occlusion.map_or(0., |t| t.strength().clamp(0., 1.)),
        occlusion_texture,
        unlit: material.unlit(),
    }
}

fn vec3(v: ufbx::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn load_ufbx(bytes: &[u8], format: ufbx::FileFormat) -> Result<ufbx::SceneRoot> {
    ufbx::load_memory(
        bytes,
        ufbx::LoadOpts {
            file_format: format,
            ignore_animation: format != ufbx::FileFormat::Fbx,
            inherit_mode_handling: ufbx::InheritModeHandling::HelperNodes,
            clean_skin_weights: true,
            ignore_embedded: true,
            load_external_files: false,
            generate_missing_normals: true,
            index_error_handling: ufbx::IndexErrorHandling::AbortLoading,
            node_depth_limit: 128,
            target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
            target_unit_meters: 1.0,
            temp_allocator: ufbx::AllocatorOpts {
                memory_limit: ALLOCATOR_LIMIT,
                ..Default::default()
            },
            result_allocator: ufbx::AllocatorOpts {
                memory_limit: ALLOCATOR_LIMIT,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .map_err(|e| anyhow!("could not parse {format:?}: {e:?}"))
}

pub(crate) fn ufbx_node_triangles(
    node: &ufbx::Node, out: &mut Vec<Vertex>,
    mut on_triangle: impl FnMut([usize; 3], usize) -> Result<()>,
) -> Result<()> {
    let mut indices = Vec::new();
    let Some(mesh) = node.mesh.as_deref() else { return Ok(()); };
    let world = &node.geometry_to_world;
    let normals = ufbx::matrix_for_normals(world);
    let mirrored = ufbx::matrix_determinant(world) < 0.;
    ensure!(
        mesh.num_triangles <= (VERTEX_LIMIT - out.len()) / 3,
        "the asset exceeds the 1,000,000 triangle import limit"
    );
    for (i, face) in mesh.faces.iter().copied().enumerate() {
        if face.num_indices < 3 || mesh.face_hole.get(i).copied().unwrap_or(false) {
            continue;
        }
        let count = ufbx::triangulate_face_vec(&mut indices, mesh, face) as usize;
        indices.truncate(count * 3);
        let color = mesh
            .face_material
            .get(i)
            .and_then(|&id| node.materials.get(id as usize))
            .filter(|mat| mat.pbr.base_color.has_value)
            .map(|mat| {
                let v = mat.pbr.base_color.value_vec4;
                [v.x as f32, v.y as f32, v.z as f32]
            })
            .unwrap_or(COLOR);
        for c in indices.chunks_exact(3) {
            let [a, b, c] = [c[0] as usize, c[1] as usize, c[2] as usize];
            let ids = if mirrored { [a, c, b] } else { [a, b, c] };
            let p = ids.map(|i| vec3(ufbx::transform_position(world, mesh.vertex_position[i])));
            let n = ids.map(|i| {
                if mesh.vertex_normal.exists {
                    vec3(ufbx::transform_direction(&normals, mesh.vertex_normal[i]))
                } else {
                    Vec3::ZERO
                }
            });
            let first = out.len();
            emit::<VERTEX_LIMIT>(out, p, n, color)?;
            if out.len() != first {
                on_triangle(ids, first)?;
            }
        }
    }
    Ok(())
}


#[cfg(test)]
pub(crate) fn transformed_material_fixture() -> Vec<u8> {
    use serde_json::json;
    let bytes = include_bytes!("../fixtures/import/material-panels.glb");
    let mut glb = gltf::binary::Glb::from_slice(bytes).unwrap();
    let mut doc: serde_json::Value = serde_json::from_slice(&glb.json).unwrap();
    doc["extensionsUsed"] = json!([UV_TRANSFORM]);
    doc["extensionsRequired"] = json!([UV_TRANSFORM]);
    let m = &mut doc["materials"][0];
    let pbr = &mut m["pbrMetallicRoughness"];
    pbr["baseColorTexture"]["extensions"][UV_TRANSFORM] = json!({
        "texCoord": 1, "offset": [0.21,0.41], "scale": [0.35,0.53], "rotation": std::f32::consts::FRAC_PI_2
    });
    pbr["metallicRoughnessTexture"]["extensions"][UV_TRANSFORM] = json!({ "offset": [0.33,0.11] });
    m["normalTexture"]["extensions"][UV_TRANSFORM] = json!({ "texCoord": 0, "scale":[-0.5,0.75] });
    m["emissiveTexture"] = json!({ "index": 0, "extensions": { (UV_TRANSFORM): { "offset": [0.64,0.17] } } });
    m["occlusionTexture"] = json!({ "index": 0, "extensions": { (UV_TRANSFORM): { "texCoord": 1, "scale": [0.5,0.25] } } });
    glb.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc).unwrap());
    glb.to_vec().unwrap()
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_fbx_morph_takes_match_ufbx_and_reopen() -> anyhow::Result<()> {
        use crate::rig::{Playback, Section};
        let dir = tempfile::tempdir()?;
        let mut project = crate::project::Project::create(dir.path(), "Native FBX morphs")?;
        let mut cases = Vec::new();
        for fixture in ["morph-animated-panel.fbx", "skinned-morph-animated-panel.fbx"] {
            let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import").join(fixture);
            let asset = project.import(&input)?;
            let actor = project.place(asset)?;
            let rig = project.assets[asset].mesh.rig.as_ref()
                .ok_or_else(|| anyhow::anyhow!("missing morph rig: {:?}", project.assets[asset].mesh.warnings))?;
            assert_eq!(rig.raw_names, ["Upper Sweep", "Lower Spread"]);
            assert_eq!(rig.clips.len(), 1);
            assert!(rig.supports_raw_morph(0) && rig.supports_raw_morph(1));
            let fps = project.sequence.fps;
            let playback = Playback { start_frame: 7, repeat: false, ..Playback::new(0) };
            let duration = rig.clips[0].duration;
            project.actors[actor].animation_sections = vec![Section {
                playback, end: 8 + (duration * fps as f32).ceil() as u32,
            }];
            cases.push((input, asset, actor));
        }
        let target_path = dir.path().join("Reordered glTF targets.glb");
        crate::mouth::test_named_morphs(&target_path, &["Lower Spread", "Upper Sweep"])?;
        let target_asset = project.import(&target_path)?;
        let source_asset = cases[0].1;
        let source_actor = cases[0].2;
        let transfer = project.install_retargeted_clip_with_named_morphs(target_asset, source_asset, 0, false, true)?;
        let target_actor = project.place(target_asset)?;
        project.actors[target_actor].playback = Some(Playback { repeat: false, ..Playback::new(transfer) });
        project.save()?;
        let mut reopened = crate::project::Project::open_existing(&project.root)?;
        let fps = reopened.sequence.fps;
        let source = reopened.assets[source_asset].mesh.rig.as_ref().unwrap();
        let target = reopened.assets[target_asset].mesh.rig.as_ref().unwrap();
        let midpoint = 0.5 * source.clips[0].duration * fps as f32;
        let src = reopened.actors[source_actor].rig_sample(source, 7. + midpoint, fps);
        let dst = reopened.actors[target_actor].rig_sample(target, midpoint, fps);
        assert_eq!(&dst.raw[..2], &[src.raw[1], src.raw[0]]);
        for (input, asset, actor) in cases {
            let bytes = std::fs::read(&input)?;
            let reference = super::load_ufbx(&bytes, ufbx::FileFormat::Fbx)?;
            let stack = &reference.anim_stacks[0];
            let rig = reopened.assets[asset].mesh.rig.clone().unwrap();
            let duration = rig.clips[0].duration;
            let fps = reopened.sequence.fps;
            let mut samples = Vec::new();
            let mut extrema = Vec::new();
            for time in [0., duration * 0.5, duration] {
                let source_time = stack.time_begin + f64::from(time);
                let scene = ufbx::evaluate_scene(&reference, &stack.anim, source_time,
                    ufbx::EvaluateOpts { evaluate_skinning: true, ..Default::default() })
                    .map_err(|e| anyhow::anyhow!("ufbx evaluator: {e:?}"))?;
                let mut expected = Vec::new();
                let mut weights = Vec::new();
                for node in &scene.nodes {
                    let Some(mesh) = node.mesh.as_deref() else { continue; };
                    for blend in &mesh.blend_deformers {
                        weights.extend(blend.channels.iter().map(|shape| shape.weight as f32));
                    }
                    let mut scratch = Vec::new();
                    super::ufbx_node_triangles(node, &mut scratch, |indices, _| {
                        for i in indices {
                            let v = mesh.skinned_position[i];
                            let world = if mesh.skinned_is_local {
                                ufbx::transform_position(&node.geometry_to_world, v)
                            } else { v };
                            expected.push(super::vec3(world));
                        }
                        Ok(())
                    })?;
                }
                let sample = reopened.actors[actor].rig_sample(&rig, 7. + time * fps as f32, fps);
                for (&actual, expected) in sample.raw.iter().zip(weights.iter()) {
                    assert!((actual - expected).abs() < 1e-4, "{input:?} frame {time}: {actual} != {expected}");
                }
                let actual = rig.skin_sample(sample).unwrap();
                assert_eq!(actual.len(), 6);
                assert_eq!(expected.len(), actual.len());
                for (vertex, expected) in actual.iter().zip(expected) {
                    let p = glam::Vec3::from_array(vertex.position);
                    assert!(p.distance(expected) < 0.002, "{input:?} frame {time}: Rust3D {p:?}, ufbx {expected:?}");
                }
                samples.push(sample.raw);
                extrema.push(actual);
            }
            assert!(samples[2][0] - samples[0][0] > 0.6 && samples[2][1] - samples[0][1] > 0.4,
                "{input:?}: fixture must include animated weights");
            assert!(extrema[0].iter().zip(&extrema[2]).any(|(a, b)| {
                glam::Vec3::from_array(a.position).distance(glam::Vec3::from_array(b.position)) > 0.2
            }));
            let item = &mut reopened.actors[actor];
            let outside = item.rig_sample(&rig, 0., fps);
            let expected_defaults: Vec<_> = reference.blend_channels.iter().map(|c| c.weight as f32).collect();
            assert_eq!(&outside.raw[..2], expected_defaults.as_slice());
            for (actual, rest) in rig.skin_sample(outside).unwrap().iter().zip(&reopened.assets[asset].mesh.vertices) {
                assert_eq!(actual.position, rest.position);
            }
            item.raw_morph_keys.insert(0, [(7, 0.)].into());
            assert_eq!(item.rig_sample(&rig, 7. + duration * fps as f32, fps).raw[0], 0.);
        }
        reopened.save()?;
        let override_project = crate::project::Project::open_existing(&project.root)?;
        let first = &override_project.actors[0];
        let rig = override_project.assets[first.asset].mesh.rig.as_ref().unwrap();
        let sample = first.rig_sample(rig, 31., override_project.sequence.fps);
        assert_eq!(sample.raw[0], 0.);
        assert!(sample.raw[1] > 0.4);
        Ok(())
    }

    #[test]
    fn native_fbx_skin_matches_ufbx_evaluation_and_reopens() -> anyhow::Result<()> {
        use crate::rig::{Playback, Section};
        let dir = tempfile::tempdir()?;
        let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/skinned-animated-panel.fbx");
        let bytes = std::fs::read(&input)?;
        let reference = super::load_ufbx(&bytes, ufbx::FileFormat::Fbx)?;
        let stack = &reference.anim_stacks[0];
        let mut project = crate::project::Project::create(dir.path(), "Native FBX skin")?;
        let asset = project.import(&input)?;
        let actor = project.place(asset)?;
        let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
        assert_eq!(rig.clips.len(), 1);
        assert!(rig.clips[0].name.contains("Step and bend"));
        let fps = project.sequence.fps;
        let duration = rig.clips[0].duration;
        let playback = Playback { start_frame: 3, repeat: false, ..Playback::new(0) };
        project.actors[actor].animation_sections = vec![Section { playback, end: 3 + (duration * fps as f32).ceil() as u32 + 1 }];
        project.save()?;
        let reopened = crate::project::Project::open_existing(&project.root)?;
        let rig = reopened.assets[asset].mesh.rig.as_ref().unwrap();
        let item = &reopened.actors[actor];
        assert_eq!(item.animation_sections[0].playback, playback);
        let mut ends = Vec::new();
        for time in [0., duration * 0.5, duration] {
            let scene = ufbx::evaluate_scene(&reference, &stack.anim, stack.time_begin + f64::from(time),
                ufbx::EvaluateOpts { evaluate_skinning: true, ..Default::default() })
                .map_err(|e| anyhow::anyhow!("ufbx evaluator: {e:?}"))?;
            let mut expected = Vec::new();
            for node in &scene.nodes {
                let Some(mesh) = node.mesh.as_deref() else { continue; };
                let mut scratch = Vec::new();
                super::ufbx_node_triangles(node, &mut scratch, |indices, _| {
                    for i in indices {
                        let v = mesh.skinned_position[i];
                        let world = if mesh.skinned_is_local {
                            ufbx::transform_position(&node.geometry_to_world, v)
                        } else { v };
                        expected.push(super::vec3(world));
                    }
                    Ok(())
                })?;
            }
            let sample = item.rig_sample(rig, 3. + time * fps as f32, fps);
            let actual = rig.skin_sample(sample).unwrap();
            assert_eq!(actual.len(), 12);
            assert_eq!(expected.len(), actual.len());
            for (vertex, expected) in actual.iter().zip(expected) {
                let p = glam::Vec3::from_array(vertex.position);
                assert!(p.distance(expected) < 0.002, "time {time}: Rust3D {p:?}, ufbx {expected:?}");
            }
            ends.push(actual);
        }
        assert!(ends[0].iter().zip(&ends[2]).any(|(a, b)| {
            glam::Vec3::from_array(a.position).distance(glam::Vec3::from_array(b.position)) > 0.4
        }));
        Ok(())
    }

    #[test]
    fn skeleton_only_fbx_is_a_non_placeable_humanoid_take() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/skeleton-only-animated.fbx");
        let mut project = crate::project::Project::create(dir.path(), "Native FBX motion")?;
        let asset = project.import(&input)?;
        assert!(project.assets[asset].animation_only());
        assert!(project.assets[asset].mesh.vertices.is_empty());
        assert!(project.place(asset).is_err());
        let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
        assert_eq!(rig.retarget_sources().len(), 1);
        assert!(rig.retarget_sources()[0].name.contains("Step and bend"));
        Ok(())
    }


    #[test]
    fn imports_and_reopens_glb_larger_than_old_file_limit() -> Result<()> {
        use std::io::Write;
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("Large material panels.glb");
        let fixture = transformed_material_fixture();
        let model = gltf::binary::Glb::from_slice(&fixture)?;
        let mut json: serde_json::Value = serde_json::from_slice(&model.json)?;
        let bin_bytes = 64_u32 * 1024 * 1024;
        json["buffers"][0]["byteLength"] = serde_json::json!(bin_bytes);
        let mut json = serde_json::to_vec(&json)?;
        json.resize(json.len().next_multiple_of(4), b' ');
        let json_bytes = u32::try_from(json.len())?;
        {
            let mut file = File::create(&source)?;
            file.write_all(b"glTF")?;
            file.write_all(&2_u32.to_le_bytes())?;
            file.write_all(&(28 + json_bytes + bin_bytes).to_le_bytes())?;
            file.write_all(&json_bytes.to_le_bytes())?;
            file.write_all(b"JSON")?;
            file.write_all(&json)?;
            file.write_all(&bin_bytes.to_le_bytes())?;
            file.write_all(b"BIN\0")?;
            file.write_all(model.bin.as_deref().context("fixture has no BIN chunk")?)?;
            file.set_len(u64::from(28 + json_bytes + bin_bytes))?;
        }
        let mut project = crate::project::Project::create(dir.path(), "Large GLB")?;
        let id = project.import(&source)?;
        project.place(id)?;
        project.save()?;
        let expected = project.assets[id].mesh.vertices.len();
        let root = project.root.clone();
        drop(project);
        std::fs::remove_file(&source)?;
        let opened = crate::project::Project::open_existing(&root)?;
        let mesh = &opened.assets[id].mesh;
        assert_eq!(mesh.vertices.len(), expected);
        assert!(mesh.warnings.is_empty(), "{:?}", mesh.warnings);
        assert!(mesh.materials.iter().any(|m| m.base_color_texture.is_some()));
        Ok(())
    }

    #[test]
    fn glass_volume_absorption_and_unsupported_fallbacks() {
        use serde_json::json;
        let mut warnings = vec![];
        let clear = scalar_volume(None, "old", &mut warnings);
        assert_eq!(clear.shader_params(), [0.; 4]);
        let volume = scalar_volume(Some(&json!({"thicknessFactor":0.15,"attenuationDistance":0.3,
            "attenuationColor":[0.25,1.0,0.0]})), "glass", &mut warnings);
        let data = volume.shader_params();
        assert!(((-data[0]*data[3]).exp() - 0.5).abs() < 1e-6);
        assert_eq!(data[1], 0.);
        assert!(data[2].is_finite());
        assert_eq!(data[3], 0.15);
        assert!(warnings.is_empty());
        for value in [json!({"thicknessTexture":{"index":1}}), json!({"thicknessFactor":-0.5}),
                      json!({"attenuationDistance":0}), json!({"attenuationColor":[2,1,0]})] {
            assert_eq!(scalar_volume(Some(&value), "bad", &mut warnings), clear);
        }
        assert_eq!(warnings.len(), 4);
    }

    #[test]
    fn transmission_import_keeps_alpha_mode_and_reports_unusable_inputs() -> Result<()> {
        use serde_json::json;
        let fixture = transformed_material_fixture();
        let mut container = gltf::binary::Glb::from_slice(&fixture)?;
        let mut doc: serde_json::Value = serde_json::from_slice(&container.json)?;
        doc["extensionsUsed"] = json!([super::TRANSMISSION, super::UV_TRANSFORM]);
        doc["extensionsRequired"] = json!([super::TRANSMISSION]);
        doc["materials"][0]["alphaMode"] = json!("MASK");
        for (ext, expected, warn) in [
            (json!({}), 0., false),
            (json!({"transmissionFactor": 0.8}), 0.8, false),
            (json!({"transmissionFactor": -0.1}), 0., true),
            (json!({"transmissionFactor": 1.2}), 0., true),
            (json!({"transmissionFactor": 1,"transmissionTexture":{"index":0}}), 1., false),
            (json!({"transmissionFactor": 1,"transmissionTexture":{"index":9999}}), 0., true),
            (json!({"transmissionFactor": 1,"transmissionTexture":{"index":0,"texCoord":-1}}), 0., true),
        ] {
            doc["materials"][0]["extensions"][super::TRANSMISSION] = ext;
            container.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc)?);
            let mut mesh = crate::mesh::Mesh::default();
            super::glb(&container.to_vec()?, &mut mesh)?;
            let m = &mesh.materials[0];
            assert_eq!(m.transmission, expected);
            assert_eq!(m.uses_blending(), expected > 0.);
            assert!(m.alpha_cutoff.is_some() && !m.alpha_blend);
            assert_eq!(mesh.warnings.iter().any(|s| s.contains(super::TRANSMISSION)), warn);
        }
        Ok(())
    }

    #[test]
    fn transmission_map_keeps_own_transform_on_reopen_and_glb_export() -> Result<()> {
        use serde_json::json;
        let fixture = transformed_material_fixture();
        let mut container = gltf::binary::Glb::from_slice(&fixture)?;
        let mut doc: serde_json::Value = serde_json::from_slice(&container.json)?;
        doc["extensionsUsed"] = json!([TRANSMISSION, UV_TRANSFORM]);
        doc["materials"][0]["extensions"][TRANSMISSION] = json!({
            "transmissionFactor": 0.625,
            "transmissionTexture": {"index":0, "texCoord":0, "extensions":{
                (UV_TRANSFORM):{"texCoord":1, "offset":[0.1,0.2], "scale":[0.3,0.4]}
            }}
        });
        container.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc)?);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("glass.glb");
        std::fs::write(&path, container.to_vec()?)?;
        let mut project = crate::project::Project::create(dir.path(), "Patterned glass")?;
        let index = project.import(&path)?;
        project.place(index)?;
        project.save()?;
        let reopened = crate::project::Project::open_existing(&project.root)?;
        let mut mesh = reopened.assets[index].mesh.clone();
        let baseline = load(&self::fixture("material-panels.glb"))?;
        let mat = &mut mesh.materials[0];
        let map = mat.transmission_texture.as_ref().unwrap();
        assert_eq!(map.tex_coord, 1);
        assert!(Arc::ptr_eq(&map.image, &mat.occlusion_texture.as_ref().unwrap().image));
        mat.uv_tiling = [2., 3.];
        mat.transmission_texture.as_mut().unwrap().mip_linear = Some(false);
        let out = dir.path().join("out.glb");
        crate::model_export::write(&out, &mesh)?;
        let exported = load(&out)?;
        let again = &exported.materials[0];
        assert_eq!(again.transmission, 0.625);
        let map = again.transmission_texture.as_ref().unwrap();
        assert_eq!(map.tex_coord, 5);
        assert_eq!(map.mip_linear, Some(false));
        assert_eq!(map.image.rgba, mesh.materials[0].transmission_texture.as_ref().unwrap().image.rgba);
        let p = &mesh.primitives[0];
        for i in p.first as usize..(p.first+p.count) as usize {
            let [u,v] = baseline.uvs[i].metal_rough;
            let expected = Vec2::new(0.1+0.3*u,0.2+0.4*v);
            assert!(Vec2::from_array(mesh.uvs[i].transmission).abs_diff_eq(expected,1e-6));
            assert!(Vec2::from_array(exported.uvs[i].transmission).abs_diff_eq(expected*Vec2::new(2.,3.),1e-6));
        }
        Ok(())
    }

    #[test]
    fn scalar_clearcoat_import_defaults_and_warns_about_unsupported_maps() -> Result<()> {
        use serde_json::json;
        let fixture = transformed_material_fixture();
        let mut container = gltf::binary::Glb::from_slice(&fixture)?;
        let mut doc: serde_json::Value = serde_json::from_slice(&container.json)?;
        let mut value_to_mesh = |extension: Option<serde_json::Value>| -> Result<crate::mesh::Mesh> {
            if let Some(extension) = extension {
                doc["materials"][0]["extensions"][super::CLEARCOAT] = extension;
            }
            container.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc)?);
            let mut mesh = crate::mesh::Mesh::default();
            super::glb(&container.to_vec()?, &mut mesh)?;
            Ok(mesh)
        };
        assert_eq!(value_to_mesh(None)?.materials[0].clearcoat, [0.; 2]);
        let painted = value_to_mesh(Some(json!({"clearcoatFactor":1.0,"clearcoatRoughnessFactor":0.03})))?;
        assert_eq!(painted.materials[0].clearcoat, [1., 0.03]);
        assert!(painted.warnings.is_empty(), "{:?}", painted.warnings);
        let mapped = value_to_mesh(Some(json!({"clearcoatFactor":0.7,"clearcoatNormalTexture":{"index":0}})))?;
        assert_eq!(mapped.materials[0].clearcoat, [0.7, 0.]);
        assert!(mapped.warnings.iter().any(|w| w.contains("clearcoatNormalTexture is unsupported")));
        let invalid = value_to_mesh(Some(json!({"clearcoatFactor":-10,"clearcoatRoughnessFactor":2})))?;
        assert_eq!(invalid.materials[0].clearcoat, [0.; 2]);
        assert!(invalid.warnings.iter().any(|w| w.contains("invalid KHR_materials_clearcoat")));
        Ok(())
    }

    #[test]
    fn transformed_material_import_survives_project_reopen() -> Result<()> {
        let input = transformed_material_fixture();
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("Tiled panels.glb");
        std::fs::write(&source, &input)?;
        let mut project = crate::project::Project::create(dir.path(), "UV Mapping")?;
        let idx = project.import(&source)?;
        let i = project.place(idx)?;
        project.save()?;
        let reopened = crate::project::Project::open_existing(&project.root)?;
        let mesh = &reopened.assets[reopened.actors[i].asset].mesh;
        assert!(mesh.warnings.is_empty(), "{:?}", mesh.warnings);
        assert_eq!(std::fs::read(reopened.root.join("Content").join(&reopened.assets[idx].file))?, input);
        let baseline = load(&fixture("material-panels.glb"))?;
        let first = &baseline.primitives[0];
        let m = &mesh.materials[mesh.primitives[0].material];
        assert_eq!(m.base_color_texture.as_ref().unwrap().tex_coord, 1);
        assert_eq!(m.normal_texture.as_ref().unwrap().tex_coord, 0);
        assert!(mesh.uvs.len() >= 6 && mesh.uvs.len() == baseline.uvs.len());
        let verify = |a: [f32;2], b: [f32;2]| assert!(Vec2::from_array(a).abs_diff_eq(Vec2::from_array(b), 1e-6), "{a:?} != {b:?}");
        for i in first.first as usize..(first.first+first.count) as usize {
            let a = baseline.uvs[i];
            let b = mesh.uvs[i];
            let [u0,v0] = a.base;
            let [u1,v1] = a.metal_rough;
            verify(b.base, [0.21 - 0.53*v1, 0.41 + 0.35*u1]);
            verify(b.metal_rough, [u1+0.33,v1+0.11]);
            verify(b.normal, [-0.5*u0, 0.75*v0]);
            verify(b.emissive, [u0+0.64,v0+0.17]);
            verify(b.occlusion, [0.5*u1,0.25*v1]);
        }
        Ok(())
    }

    use super::*;
    fn fixture(file: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import")
            .join(file)
    }
    #[test]
    fn required_light_extensions_preserve_static_glb_and_bounded_emission() -> Result<()> {
        use serde_json::json;
        let bytes = include_bytes!("../fixtures/import/material-panels.glb");
        let mut source = gltf::binary::Glb::from_slice(bytes)?;
        let mut doc: serde_json::Value = serde_json::from_slice(&source.json)?;
        let lights = "KHR_lights_punctual";
        let strength = "KHR_materials_emissive_strength";
        doc["extensionsUsed"] = json!([lights, strength]);
        doc["extensionsRequired"] = json!([lights, strength]);
        doc["extensions"][lights] = json!({"lights":[{"type":"point","intensity":4}]});
        doc["nodes"][0]["extensions"][lights] = json!({"light":0});
        doc["materials"][0]["emissiveFactor"] = json!([1,0.5,0.25]);
        for (factor, peak) in [(8.,8.), (64.,64.), (1500.,64.), (9000.,64.), (0.,0.), (-1.,1.)] {
            doc["materials"][0]["extensions"][strength] = json!({"emissiveStrength":factor});
            source.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc)?);
            let mut mesh = Mesh::default();
            glb(&source.to_vec()?, &mut mesh)?;
            assert!(!mesh.vertices.is_empty());
            assert_eq!(mesh.materials[0].emissive, [peak, peak*0.5, peak*0.25]);
            let hdr = (factor as f32).min(crate::mesh::MAX_MATERIAL_EMISSION);
            assert_eq!(mesh.source_hdr.get(&0).copied(),
                (factor > 64.).then_some([hdr, hdr * 0.5, hdr * 0.25]));
            assert_eq!(mesh.warnings.iter().filter(|w| w.contains(lights)).count(), 1);
            assert_eq!(mesh.warnings.iter().any(|w| w.contains("limited to 64")), factor > 64.);
            assert_eq!(mesh.warnings.iter().any(|w| w.contains("invalid emissiveStrength")), factor < 0.);
        }
        doc["extensionsRequired"] = json!(["EXT_unknown_geometry"]);
        source.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc)?);
        assert!(glb(&source.to_vec()?, &mut Mesh::default()).is_err());
        Ok(())
    }

    #[test]
    fn gltf_reads_emission_and_alpha_blend_without_converting_to_mask() {
        let input = br#"{"asset":{"version":"2.0"},"materials":[
            {"name":"Glass","alphaMode":"BLEND","emissiveFactor":[0.15,0.2,0.3],
             "pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.4]}},
            {"alphaMode":"MASK","alphaCutoff":0.7}]}"#;
        let file = gltf::Gltf::from_slice(input).unwrap();
        let mut cache = ImageCache::default();
        let mut warnings = Vec::new();
        let material: Vec<_> = file
            .document
            .materials()
            .map(|m| read_material(&file.document, m, &[], &mut cache, &mut warnings))
            .collect();
        assert!(material[0].alpha_blend);
        assert_eq!(material[0].alpha_cutoff, None);
        assert_eq!(material[0].base_color[3], 0.4);
        assert_eq!(material[0].emissive, [0.15, 0.2, 0.3]);
        assert!(!material[1].alpha_blend);
        assert_eq!(material[1].alpha_cutoff, Some(0.7));
    }

    #[test]
    fn unreadable_embedded_texture_warns_but_keeps_mesh_and_other_maps() {
        let mut bytes = std::fs::read(fixture("material-panels.glb")).unwrap();
        let png = b"\x89PNG\r\n\x1a\n";
        let offset = bytes.windows(png.len()).position(|w| w == png).unwrap();
        bytes[offset] = 0;
        let mut mesh = Mesh::default();
        glb(&bytes, &mut mesh).unwrap();
        assert_eq!(mesh.vertices.len(), 12);
        let material = &mesh.materials[mesh.primitives[0].material];
        assert!(material.base_color_texture.is_none());
        assert!(material.normal_texture.is_some());
        assert!(mesh.warnings.iter().any(|w| w.contains("Paint Bands")));
    }

    #[test]
    fn glb_preserves_material_slots_maps_and_uv_sets() {
        let mesh = load(&fixture("material-panels.glb")).unwrap();
        assert!(mesh.warnings.is_empty(), "{:?}", mesh.warnings);
        assert_eq!(mesh.primitives.len(), 2);
        assert_eq!(mesh.vertices.len(), 12);
        assert_eq!(mesh.uvs.len(), mesh.vertices.len());
        let first = &mesh.primitives[0];
        let printed = &mesh.materials[first.material];
        let enamel = &mesh.materials[mesh.primitives[1].material];
        assert_eq!(printed.name, "Printed Paint");
        assert_eq!(enamel.base_color, [0.04, 0.16, 0.94, 1.0]);
        assert_eq!(printed.metallic, 0.85);
        assert_eq!(printed.roughness, 0.9);
        assert_eq!(printed.normal_scale, 0.8);
        let base = printed.base_color_texture.as_ref().unwrap();
        assert_eq!(base.image.name, "Paint Bands");
        assert_eq!([base.image.width, base.image.height], [4, 4]);
        assert_eq!(&base.image.rgba[..4], &[235, 22, 18, 255]);
        assert_eq!(printed.metal_rough_texture.as_ref().unwrap().tex_coord, 1);
        assert_eq!(printed.normal_texture.as_ref().unwrap().tex_coord, 1);
        assert_ne!(
            mesh.uvs[first.first as usize].base,
            mesh.uvs[first.first as usize].normal
        );
    }

    #[test]
    fn expanded_geometry_is_bounded_by_both_gpu_streams() -> Result<()> {
        let max = GLTF_TRIANGLES;
        assert!(max > 1_499_072);
        let bytes = |n: usize| n * 3 * std::mem::size_of::<Vertex>().max(std::mem::size_of::<TexCoords>());
        assert!(bytes(max) <= STREAM_BUDGET && bytes(max + 1) > STREAM_BUDGET);
        assert!(STREAM_BUDGET as u64 <= wgpu::Limits::downlevel_defaults().max_buffer_size);
        assert_eq!(budget_faces(0, Mode::Triangles, max * 3)?, max);
        assert!(budget_faces(1, Mode::Triangles, max * 3).is_err());
        assert!(budget_faces(0, Mode::Triangles, 4).is_err());
        for mode in [Mode::TriangleFan, Mode::TriangleStrip] {
            assert_eq!(budget_faces(0, mode, max + 2)?, max);
            assert!(budget_faces(0, mode, max + 3).is_err());
            assert_eq!(budget_faces(9, mode, 1)?, 9);
        }
        assert_eq!(budget_faces(max, Mode::Lines, 12)?, max);
        assert!(budget_faces(usize::MAX, Mode::Triangles, 3).is_err());
        Ok(())
    }

    #[test]
    fn repeated_nodes_over_budget_fail_before_allocating_or_copying() -> Result<()> {
        use serde_json::json;
        let mut glb_file = gltf::binary::Glb::from_slice(include_bytes!("../fixtures/import/triangle.glb"))?;
        let mut doc: serde_json::Value = serde_json::from_slice(&glb_file.json)?;
        // A tiny indexed mesh can expand beyond the device budget by instancing.
        const COPIES: usize = 2048;
        let faces = GLTF_TRIANGLES / COPIES + 1;
        let mut bin = glb_file.bin.take().unwrap()[..36].to_vec();
        bin.extend([0_u8, 0, 1, 0, 2, 0].repeat(faces));
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        doc["bufferViews"][1]["byteLength"] = json!(faces * 6);
        doc["accessors"][1]["count"] = json!(faces * 3);
        doc["nodes"] = json!(vec![json!({"mesh":0}); COPIES]);
        doc["scenes"][0]["nodes"] = json!((0..COPIES).collect::<Vec<_>>());
        glb_file.json = std::borrow::Cow::Owned(serde_json::to_vec(&doc)?);
        glb_file.bin = Some(std::borrow::Cow::Owned(bin));
        let bytes = glb_file.to_vec()?;
        let mut mesh = Mesh::default();
        let error = glb(&bytes, &mut mesh).unwrap_err().to_string();
        assert!(error.contains("Split the scene"), "{error}");
        assert_eq!((mesh.vertices.capacity(), mesh.uvs.capacity()), (0,0));
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("Oversize.glb");
        std::fs::write(&source, bytes)?;
        let mut project = crate::project::Project::create(dir.path(), "Limit")?;
        let count = project.assets.len();
        assert!(project.import(&source).is_err());
        assert_eq!(project.assets.len(), count);
        assert_eq!(std::fs::read_dir(project.root.join("Content"))?.count(), 0);
        Ok(())
    }

    #[test]
    fn malformed_glb_accessor_is_rejected_without_rendering() {
        let mut data = std::fs::read(fixture("triangle.glb")).unwrap();
        let marker = b"\"count\":3";
        let position = data
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap();
        data[position + marker.len() - 1] = b'9';
        let mut mesh = Mesh::default();
        assert!(glb(&data, &mut mesh).is_err());
        assert!(mesh.vertices.is_empty());
    }

    #[test]
    fn imports_a_transformed_lit_asset_in_each_supported_format() {
        for (file, count) in [
            ("triangle.glb", 3),
            ("triangle.vrm", 3),
            ("triangle.fbx", 3),
            ("binary-triangle.fbx", 3),
            ("quad.obj", 6),
        ] {
            let mesh = load(&fixture(file)).unwrap_or_else(|e| panic!("{file}: {e:#}"));
            assert_eq!(mesh.vertices.len(), count, "{file}");
            assert!(
                mesh.vertices.iter().all(|v| {
                    let n = Vec3::from_array(v.normal);
                    n.is_finite() && (n.length() - 1.).abs() < 0.001
                }),
                "{file}"
            );
            if file != "quad.obj" {
                assert!(
                    mesh.vertices
                        .iter()
                        .any(|v| (v.position[0] - 2.).abs() < 0.001),
                    "{file}: node translation missing"
                );
            }
        }
    }
}
