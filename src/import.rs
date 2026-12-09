//! Static mesh import. Imported scene transforms are baked into a right-handed,
//! Y-up triangle list; external sidecars and embedded media are not loaded.
use crate::mesh::{Mesh, Vertex};
use anyhow::{anyhow, ensure, Context, Result};
use glam::{Mat4, Vec3};
use gltf::{buffer::Source, mesh::Mode};
use std::{fs::File, io::Read, path::Path};

pub const EXTENSIONS: &[&str] = &["glb", "vrm", "fbx", "obj"];
const FILE_LIMIT: u64 = 64 * 1024 * 1024;
const VERTEX_LIMIT: usize = 3_000_000;
const ALLOCATOR_LIMIT: usize = 256 * 1024 * 1024;
const COLOR: [f32; 3] = [0.58, 0.68, 0.78];

pub fn load(path: &Path) -> Result<Mesh> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        EXTENSIONS.contains(&ext.as_str()),
        "choose a GLB, VRM, FBX, or OBJ file"
    );
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "choose a regular asset file");
    ensure!(
        metadata.len() <= FILE_LIMIT,
        "the asset exceeds the 64 MiB import limit"
    );
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= FILE_LIMIT,
        "the asset exceeds the 64 MiB import limit"
    );
    let mut vertices = Vec::new();
    match ext.as_str() {
        "glb" | "vrm" => glb(&bytes, &mut vertices)?,
        "fbx" => fbx_or_obj(&bytes, ufbx::FileFormat::Fbx, &mut vertices)?,
        "obj" => fbx_or_obj(&bytes, ufbx::FileFormat::Obj, &mut vertices)?,
        _ => unreachable!(),
    }
    ensure!(
        !vertices.is_empty(),
        "the asset contains no supported nondegenerate triangles"
    );
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok(Mesh { name, vertices })
}

fn emit(out: &mut Vec<Vertex>, p: [Vec3; 3], n: [Vec3; 3], color: [f32; 3]) -> Result<()> {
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
        out.len() <= VERTEX_LIMIT - 3,
        "the asset exceeds the 1,000,000 triangle import limit"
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

fn glb(bytes: &[u8], out: &mut Vec<Vertex>) -> Result<()> {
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
        )
    });
    let asset = gltf::Document::from_json(json).context("validate binary glTF")?;
    let binary = container
        .bin
        .as_deref()
        .context("missing embedded GLB geometry buffer")?;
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
    for accessor in asset.accessors() {
        ensure!(
            (1..=VERTEX_LIMIT).contains(&accessor.count()),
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
    let scene = asset
        .default_scene()
        .or_else(|| asset.scenes().next())
        .context("missing glTF scene")?;
    let mut stack: Vec<_> = scene
        .nodes()
        .map(|node| (node, Mat4::IDENTITY, 0))
        .collect();
    let mut visited = 0;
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
                    indices.len() <= VERTEX_LIMIT,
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
            let [r, g, b, _] = prim.material().pbr_metallic_roughness().base_color_factor();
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
                emit(out, p, n, [r, g, b])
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
        }
    }
    Ok(())
}

fn vec3(v: ufbx::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn fbx_or_obj(bytes: &[u8], format: ufbx::FileFormat, out: &mut Vec<Vertex>) -> Result<()> {
    let scene = ufbx::load_memory(
        bytes,
        ufbx::LoadOpts {
            file_format: format,
            ignore_animation: true,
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
    .map_err(|e| anyhow!("could not parse {format:?}: {e:?}"))?;
    let mut indices = Vec::new();
    for node in &scene.nodes {
        let Some(mesh) = node.mesh.as_deref() else {
            continue;
        };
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
                emit(out, p, n, color)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(file: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import")
            .join(file)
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
        let mut vertices = Vec::new();
        assert!(glb(&data, &mut vertices).is_err());
        assert!(vertices.is_empty());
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
