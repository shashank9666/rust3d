//! Non-destructive tools for the triangle-list modeling workspace.
use crate::mesh::{Mesh, TexCoords, Vertex};
use anyhow::{ensure, Result};
use glam::{DVec3, Vec3};
use std::collections::HashMap;

mod face_region;
pub(crate) use face_region::{extrude_face_region, FaceRegionStats};

const MAX_VERTICES: usize = 3_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Subdivide,
    MirrorX,
    MirrorY,
    MirrorZ,
    FlipFaces,
    FlatNormals,
    SmoothNormals,
    RemoveDegenerates,
    CenterPivot,
    GroundPivot,
    RotateX,
    RotateY,
    RotateZ,
    PlanarUvX,
    PlanarUvY,
    PlanarUvZ,
    PlaneCutX,
    PlaneCutY,
    PlaneCutZ,
    ExtrudeFaceRegion,
}

impl Tool {
    pub(crate) fn cut_axis(self) -> Option<usize> {
        match self {
            Self::PlaneCutX => Some(0),
            Self::PlaneCutY => Some(1),
            Self::PlaneCutZ => Some(2),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Subdivide => "Subdivide",
            Self::MirrorX => "Mirror X",
            Self::MirrorY => "Mirror Y",
            Self::MirrorZ => "Mirror Z",
            Self::FlipFaces => "Flip Faces",
            Self::FlatNormals => "Flat Normals",
            Self::SmoothNormals => "Smooth Normals",
            Self::RemoveDegenerates => "Remove Degenerates",
            Self::CenterPivot => "Center Pivot",
            Self::GroundPivot => "Ground Pivot",
            Self::RotateX => "Rotate X 90°",
            Self::RotateY => "Rotate Y 90°",
            Self::RotateZ => "Rotate Z 90°",
            Self::PlanarUvX => "Planar UV X",
            Self::PlanarUvY => "Planar UV Y",
            Self::PlanarUvZ => "Planar UV Z",
            Self::PlaneCutX => "Plane Cut +X",
            Self::PlaneCutY => "Plane Cut +Y",
            Self::PlaneCutZ => "Plane Cut +Z",
            Self::ExtrudeFaceRegion => "Extrude Face Region",
        }
    }
}

fn validate(mesh: &Mesh) -> Result<()> {
    let count = mesh.vertices.len();
    ensure!(
        count > 0 && count <= MAX_VERTICES && count % 3 == 0,
        "Expected a nonempty triangle-list mesh"
    );
    ensure!(
        mesh.uvs.is_empty() || mesh.uvs.len() == count,
        "Invalid mesh UV stream"
    );
    ensure!(
        mesh.vertices
            .iter()
            .all(|v| Vec3::from_array(v.position).is_finite()),
        "Invalid mesh positions"
    );
    if !mesh.primitives.is_empty() {
        let mut cursor = 0usize;
        for p in &mesh.primitives {
            ensure!(
                p.first as usize == cursor
                    && p.count > 0
                    && p.count % 3 == 0
                    && p.material < mesh.materials.len(),
                "Invalid or non-contiguous material primitive ranges"
            );
            cursor += p.count as usize;
            ensure!(cursor <= count, "Material primitive extends past geometry");
        }
        ensure!(
            cursor == count && mesh.uvs.len() == count,
            "Incomplete mesh material streams"
        );
    }
    ensure!(
        mesh.draw_sections.iter().all(|r| r.start <= r.end
            && r.end as usize <= count
            && r.start % 3 == 0
            && r.end % 3 == 0),
        "Invalid mesh draw sections"
    );
    Ok(())
}

fn bounds(mesh: &Mesh) -> (Vec3, Vec3) {
    mesh.vertices
        .iter()
        .map(|v| Vec3::from_array(v.position))
        .fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(p), hi.max(p)),
        )
}

fn face_cross(tri: &[Vertex]) -> DVec3 {
    let p = |i: usize| Vec3::from_array(tri[i].position).as_dvec3();
    (p(1) - p(0)).cross(p(2) - p(0))
}

fn degenerate(tri: &[Vertex]) -> bool {
    let p = |i: usize| Vec3::from_array(tri[i].position).as_dvec3();
    let a = p(1) - p(0);
    let b = p(2) - p(0);
    let cross = a.cross(b);
    cross.length_squared() <= a.length_squared() * b.length_squared() * 1.0e-16
}

fn swap_winding(mesh: &mut Mesh) {
    for tri in mesh.vertices.chunks_exact_mut(3) {
        tri.swap(1, 2);
    }
    for uv in mesh.uvs.chunks_exact_mut(3) {
        uv.swap(1, 2);
    }
}

fn mid(a: Vertex, b: Vertex, fallback: Vec3) -> Vertex {
    let avg = |x: [f32; 3], y: [f32; 3]| {
        (Vec3::from_array(x) * 0.5 + Vec3::from_array(y) * 0.5).to_array()
    };
    let n = Vec3::from_array(avg(a.normal, b.normal))
        .try_normalize()
        .unwrap_or(fallback);
    Vertex {
        position: avg(a.position, b.position),
        normal: n.to_array(),
        color: avg(a.color, b.color),
    }
}

fn mid_uv(a: TexCoords, b: TexCoords) -> TexCoords {
    fn avg([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> [f32; 2] {
        [ax * 0.5 + bx * 0.5, ay * 0.5 + by * 0.5]
    }
    TexCoords {
        base: avg(a.base, b.base),
        metal_rough: avg(a.metal_rough, b.metal_rough),
        normal: avg(a.normal, b.normal),
        emissive: avg(a.emissive, b.emissive),
        occlusion: avg(a.occlusion, b.occlusion),
        transmission: avg(a.transmission, b.transmission),
    }
}

const SUBDIVIDE_ORDER: [usize; 12] = [0, 3, 5, 3, 1, 4, 5, 4, 2, 3, 4, 5];

fn subdivide(source: &Mesh, dest: &mut Mesh) {
    dest.vertices.clear();
    dest.uvs.clear();
    dest.vertices.reserve(source.vertices.len() * 4);
    dest.uvs.reserve(source.uvs.len() * 4);
    for tri in source.vertices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]];
        let n = face_cross(tri)
            .try_normalize()
            .map(|n| n.as_vec3())
            .unwrap_or(Vec3::Y);
        let split = [a, b, c, mid(a, b, n), mid(b, c, n), mid(c, a, n)];
        dest.vertices.extend(SUBDIVIDE_ORDER.map(|i| split[i]));
    }
    for tri in source.uvs.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]];
        let split = [a, b, c, mid_uv(a, b), mid_uv(b, c), mid_uv(c, a)];
        dest.uvs.extend(SUBDIVIDE_ORDER.map(|i| split[i]));
    }
    for p in &mut dest.primitives {
        p.first *= 4;
        p.count *= 4;
    }
    for r in &mut dest.draw_sections {
        r.start *= 4;
        r.end *= 4;
    }
}

fn remove_degenerates(source: &Mesh, dest: &mut Mesh) -> Result<()> {
    dest.vertices.clear();
    dest.uvs.clear();
    let mut offsets = Vec::with_capacity(source.vertices.len() / 3 + 1);
    for (i, tri) in source.vertices.chunks_exact(3).enumerate() {
        offsets.push(dest.vertices.len() as u32);
        if !degenerate(tri) {
            dest.vertices.extend_from_slice(tri);
            if !source.uvs.is_empty() {
                dest.uvs.extend_from_slice(&source.uvs[i * 3..i * 3 + 3]);
            }
        }
    }
    ensure!(
        !dest.vertices.is_empty(),
        "Removing degenerates would leave an empty mesh"
    );
    offsets.push(dest.vertices.len() as u32);
    remap_ranges(dest, &offsets);
    Ok(())
}

fn remap_ranges(dest: &mut Mesh, offsets: &[u32]) {
    let remap = |n: u32| offsets[n as usize / 3];
    dest.primitives.retain_mut(|p| {
        let end = remap(p.first + p.count);
        p.first = remap(p.first);
        p.count = end - p.first;
        p.count > 0
    });
    dest.draw_sections.retain_mut(|r| {
        r.start = remap(r.start);
        r.end = remap(r.end);
        r.start < r.end
    });
}

fn clip_uv(a: TexCoords, b: TexCoords, t: f32) -> TexCoords {
    fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
        std::array::from_fn(|axis| a[axis] * (1.0 - t) + b[axis] * t)
    }
    TexCoords {
        base: lerp(a.base, b.base, t),
        metal_rough: lerp(a.metal_rough, b.metal_rough, t),
        normal: lerp(a.normal, b.normal, t),
        emissive: lerp(a.emissive, b.emissive, t),
        occlusion: lerp(a.occlusion, b.occlusion, t),
        transmission: lerp(a.transmission, b.transmission, t),
    }
}

fn clip_edge(
    a: (Vertex, TexCoords),
    b: (Vertex, TexCoords),
    axis: usize,
    offset: f32,
    fallback: Vec3,
) -> (Vertex, TexCoords) {
    // Neighboring triangles can traverse a shared edge in opposite directions.
    // Sort endpoints before interpolation so their boundary positions match.
    let (a, b) = if a.0.position[axis] <= b.0.position[axis] { (a, b) } else { (b, a) };
    let t = ((f64::from(offset) - f64::from(a.0.position[axis]))
        / (f64::from(b.0.position[axis]) - f64::from(a.0.position[axis]))) as f32;
    let lerp = |x, y| Vec3::from_array(x).lerp(Vec3::from_array(y), t);
    let mut position = DVec3::from_array(a.0.position.map(f64::from))
        .lerp(DVec3::from_array(b.0.position.map(f64::from)), f64::from(t))
        .as_vec3().to_array();
    position[axis] = offset;
    (
        Vertex {
            position,
            normal: lerp(a.0.normal, b.0.normal)
                .try_normalize()
                .unwrap_or(fallback)
                .to_array(),
            color: lerp(a.0.color, b.0.color).to_array(),
        },
        clip_uv(a.1, b.1, t),
    )
}

/// Keep the positive side of the selected local coordinate plane. This is a
/// surface cut, not a solid boolean: the new boundary is deliberately open.
fn plane_cut(source: &Mesh, dest: &mut Mesh, axis: usize, offset: f32) -> Result<()> {
    ensure!(offset.is_finite(), "Plane position must be finite");
    dest.vertices.clear();
    dest.uvs.clear();
    let has_uv = !source.uvs.is_empty();
    let mut offsets = Vec::with_capacity(source.vertices.len() / 3 + 1);
    for (i, tri) in source.vertices.chunks_exact(3).enumerate() {
        offsets.push(dest.vertices.len() as u32);
        let corners: [(Vertex, TexCoords); 3] = std::array::from_fn(|j| {
            (
                tri[j],
                source.uvs.get(i * 3 + j).copied().unwrap_or_default(),
            )
        });
        let mut clipped = [corners[0]; 4];
        let mut count = 0;
        let fallback = face_cross(tri)
            .try_normalize()
            .map(|n| n.as_vec3())
            .unwrap_or(Vec3::Y);
        for edge in 0..3 {
            let a = corners[edge];
            let b = corners[(edge + 1) % 3];
            let pa = a.0.position[axis];
            let pb = b.0.position[axis];
            if pa >= offset {
                clipped[count] = a;
                count += 1;
            }
            if (pa < offset && pb > offset) || (pa > offset && pb < offset) {
                clipped[count] = clip_edge(a, b, axis, offset, fallback);
                count += 1;
            }
        }
        for corner in 2..count {
            let face = [clipped[0], clipped[corner - 1], clipped[corner]];
            let vertices = face.map(|c| c.0);
            if !degenerate(&vertices) {
                ensure!(
                    dest.vertices.len() <= MAX_VERTICES - 3,
                    "Plane cut would exceed the triangle limit"
                );
                dest.vertices.extend(vertices);
                if has_uv {
                    dest.uvs.extend(face.map(|c| c.1));
                }
            }
        }
    }
    ensure!(
        !dest.vertices.is_empty(),
        "No mesh faces remain on the positive side of this plane"
    );
    offsets.push(dest.vertices.len() as u32);
    remap_ranges(dest, &offsets);
    Ok(())
}

fn smooth_key(position: [f32; 3]) -> [u32; 3] {
    position.map(|v| if v == 0. { 0 } else { v.to_bits() })
}

fn smooth(mesh: &mut Mesh) {
    let mut sums: HashMap<[u32; 3], DVec3> = HashMap::new();
    for tri in mesh.vertices.chunks_exact(3) {
        let weighted = face_cross(tri);
        for v in tri {
            *sums.entry(smooth_key(v.position)).or_insert(DVec3::ZERO) += weighted;
        }
    }
    for v in &mut mesh.vertices {
        if let Some(normal) = sums[&smooth_key(v.position)].try_normalize() {
            v.normal = normal.as_vec3().to_array();
        }
    }
}

fn rotate(v: [f32; 3], axis: usize) -> [f32; 3] {
    let [x, y, z] = v;
    match axis {
        0 => [x, -z, y],
        1 => [z, y, -x],
        _ => [-y, x, z],
    }
}

fn planar_uv(mesh: &mut Mesh, axis: usize) {
    let (lo, hi) = bounds(mesh);
    let (u, v) = match axis {
        0 => (2, 1),
        1 => (0, 2),
        _ => (0, 1),
    };
    let norm = |x: f32, i: usize| {
        if hi[i] > lo[i] {
            ((f64::from(x) - f64::from(lo[i])) / (f64::from(hi[i]) - f64::from(lo[i]))) as f32
        } else {
            0.5
        }
    };
    mesh.uvs.resize(mesh.vertices.len(), TexCoords::default());
    for (vert, tex) in mesh.vertices.iter().zip(&mut mesh.uvs) {
        // Preserve separate material-specific normal, roughness, emissive, and AO UVs.
        tex.base = [norm(vert.position[u], u), 1. - norm(vert.position[v], v)];
    }
}

pub fn apply(source: &Mesh, tool: Tool) -> Result<Mesh> {
    apply_with_cut_offset(source, tool, 0.)
}

pub(crate) fn cut_position_range(source: &Mesh, tool: Tool) -> Option<[f32; 2]> {
    let axis = tool.cut_axis()?;
    let (lo, hi) = bounds(source);
    Some([lo[axis], hi[axis]])
}

pub(crate) fn apply_with_cut_offset(source: &Mesh, tool: Tool, offset: f32) -> Result<Mesh> {
    validate(source)?;
    if tool == Tool::Subdivide {
        ensure!(
            source.vertices.len() <= MAX_VERTICES / 4,
            "One subdivision would exceed the 1,000,000 triangle limit"
        );
    }
    let mut mesh = source.clone();
    mesh.name = format!("{} - {}", source.name, tool.label());
    use Tool::*;
    match tool {
        Subdivide => subdivide(source, &mut mesh),
        MirrorX | MirrorY | MirrorZ => {
            let axis = match tool {
                MirrorX => 0,
                MirrorY => 1,
                _ => 2,
            };
            for v in &mut mesh.vertices {
                v.position[axis] = -v.position[axis];
                v.normal[axis] = -v.normal[axis];
            }
            swap_winding(&mut mesh);
        }
        FlipFaces => {
            swap_winding(&mut mesh);
            for v in &mut mesh.vertices {
                v.normal = v.normal.map(|n| -n);
            }
        }
        FlatNormals => {
            for tri in mesh.vertices.chunks_exact_mut(3) {
                if let Some(n) = face_cross(tri).try_normalize() {
                    for v in tri {
                        v.normal = n.as_vec3().to_array();
                    }
                }
            }
        }
        SmoothNormals => smooth(&mut mesh),
        RemoveDegenerates => remove_degenerates(source, &mut mesh)?,
        CenterPivot | GroundPivot => {
            let (lo, hi) = bounds(source);
            let mut pivot = lo * 0.5 + hi * 0.5;
            if tool == GroundPivot {
                pivot.y = lo.y;
            }
            for vert in &mut mesh.vertices {
                vert.position = (Vec3::from_array(vert.position) - pivot).to_array();
            }
        }
        RotateX | RotateY | RotateZ => {
            let axis = match tool {
                RotateX => 0,
                RotateY => 1,
                _ => 2,
            };
            for v in &mut mesh.vertices {
                v.position = rotate(v.position, axis);
                v.normal = rotate(v.normal, axis);
            }
        }
        PlanarUvX => planar_uv(&mut mesh, 0),
        PlanarUvY => planar_uv(&mut mesh, 1),
        PlanarUvZ => planar_uv(&mut mesh, 2),
        PlaneCutX | PlaneCutY | PlaneCutZ => {
            plane_cut(source, &mut mesh, tool.cut_axis().unwrap(), offset)?
        }
        ExtrudeFaceRegion => anyhow::bail!("Select a face to extrude its region"),
    }
    validate(&mesh)?;
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{Material, Primitive};

    fn test_mesh() -> Mesh {
        let positions = [
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0., 0., 0.],
            [0., 0., 2.],
            [2., 0., 0.],
        ];
        let mat = || Material {
            name: "PBR".into(),
            base_color: [1.; 4],
            metallic: 0.,
            roughness: 0.6,
            clearcoat: [0.; 2], transmission: 0., transmission_texture: None, volume: Default::default(),
            base_color_texture: None,
            metal_rough_texture: None,
            normal_texture: None,
            normal_scale: 1.,
            uv_tiling: crate::mesh::identity_tiling(),
            alpha_cutoff: None,
            alpha_blend: false,
            emissive: [0.; 3],
            emissive_texture: None,
            occlusion_strength: 1.,
            occlusion_texture: None,
            unlit: false,
        };
        Mesh {
            name: "Corner".into(),
            reference_grid: false,
            source_hdr: Default::default(),
            rig: None,
            vertices: positions
                .map(|position| Vertex {
                    position,
                    normal: [0., 0., 1.],
                    color: [1.; 3],
                })
                .to_vec(),
            uvs: (0..6)
                .map(|i| TexCoords {
                    base: [i as f32 * 0.1, i as f32 * 0.12],
                    normal: [i as f32 * 0.03, 0.8],
                    emissive: [0.1, i as f32 * 0.14],
                    transmission: [i as f32 * 0.5, 0.9],
                    ..TexCoords::default()
                })
                .collect(),
            draw_sections: vec![0..3, 3..6],
            primitives: vec![
                Primitive {
                    first: 0,
                    count: 3,
                    material: 0,
                },
                Primitive {
                    first: 3,
                    count: 3,
                    material: 1,
                },
            ],
            materials: vec![mat(), mat()],
            warnings: Vec::new(),
        }
    }

    fn extrusion_fixture(solid: bool) -> Mesh {
        let top = [[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]];
        let bottom = top.map(|[x, y, _]| [x, y, -1.]);
        let mut triangles = vec![
            [top[0], top[1], top[2]],
            [top[0], top[2], top[3]],
        ];
        if solid {
            triangles.push([bottom[0], bottom[2], bottom[1]]);
            triangles.push([bottom[0], bottom[3], bottom[2]]);
            for i in 0..4 {
                let j = (i + 1) % 4;
                triangles.push([bottom[i], bottom[j], top[j]]);
                triangles.push([bottom[i], top[j], top[i]]);
            }
        }
        let mut mesh = test_mesh();
        mesh.vertices = triangles.into_iter().flat_map(|t| {
            let [a, b, c] = t.map(Vec3::from_array);
            let normal = (b - a).cross(c - a).normalize().to_array();
            t.map(|position| Vertex { position, normal, color: [0.1, 0.2, 0.3] })
        }).collect();
        mesh.uvs = (0..mesh.vertices.len()).map(|i| TexCoords {
            base: [i as f32 / 32., 0.27],
            normal: [i as f32 / 61., 0.31],
            metal_rough: [i as f32 / 64., 0.47],
            emissive: [i as f32 / 71., 0.73],
            occlusion: [i as f32 / 79., 0.11],
            transmission: [i as f32 * 0.5, 0.9],
        }).collect();
        let count = mesh.vertices.len() as u32;
        mesh.primitives = vec![
            Primitive { first: 0, count: 3, material: 0 },
            Primitive { first: 3, count: 3, material: 1 },
        ];
        if solid { mesh.primitives.push(Primitive { first: 6, count: count - 6, material: 0 }); }
        mesh.draw_sections = mesh.primitives.iter().map(|p| p.first..p.first + p.count).collect();
        mesh
    }

    fn assert_closed_with_consistent_winding(mesh: &Mesh) {
        let mut uses = HashMap::new();
        for t in mesh.vertices.chunks_exact(3) {
            assert!(!degenerate(t));
            let geometric = face_cross(t).normalize().as_vec3();
            assert!(t.iter().all(|v| geometric.dot(Vec3::from_array(v.normal)) > 0.999));
            for i in 0..3 {
                let a = smooth_key(t[i].position);
                let b = smooth_key(t[(i + 1) % 3].position);
                let entry = uses.entry([a.min(b), a.max(b)]).or_insert((0usize, 0i32));
                entry.0 += 1;
                entry.1 += if a < b { 1 } else { -1 };
            }
        }
        assert!(uses.values().all(|use_| *use_ == (2, 0)));
    }

    #[test]
    fn face_region_spans_uv_and_material_seams_without_an_internal_wall() -> Result<()> {
        let original = extrusion_fixture(true);
        let before = bytemuck::cast_slice::<_, u8>(&original.vertices).to_vec();
        for distance in [0.5, -0.25] {
            let (mesh, stats) = extrude_face_region(&original, 0, distance)?;
            assert_eq!(stats, FaceRegionStats {
                triangles: 2, boundary_edges: 4, closed_sheet: false,
            });
            assert_eq!(mesh.vertices.len(), 60);
            assert_eq!(mesh.primitives.iter().map(|p| (p.first, p.count, p.material)).collect::<Vec<_>>(),
                vec![(0, 15, 0), (15, 15, 1), (30, 30, 0)]);
            assert_eq!(mesh.draw_sections, [0..15, 15..30, 30..60]);
            for (src, dst) in [(0, 0), (3, 15)] {
                assert!(mesh.vertices[dst..dst + 3].iter().all(|v| v.position[2] == distance));
                assert_eq!(bytemuck::cast_slice::<_, u8>(&mesh.uvs[dst..dst+3]),
                    bytemuck::cast_slice::<_, u8>(&original.uvs[src..src+3]));
            }
            assert_eq!(bytemuck::cast_slice::<_, u8>(&mesh.vertices[30..]),
                &before[6 * std::mem::size_of::<Vertex>()..]);
            // New walls are continuous around the region and get nonzero UV area.
            let [a, b, c] = [mesh.uvs[3].base, mesh.uvs[4].base, mesh.uvs[5].base]
                .map(glam::Vec2::from_array);
            assert!((b-a).perp_dot(c-a).abs() > 0.01);
            assert_closed_with_consistent_winding(&mesh);
        }
        assert_eq!(bytemuck::cast_slice::<_, u8>(&original.vertices), before.as_slice());
        Ok(())
    }

    #[test]
    fn extruding_an_isolated_sheet_builds_an_outward_closed_shell_in_either_direction() -> Result<()> {
        let original = extrusion_fixture(false);
        for distance in [0.5, -0.5] {
            let (mesh, stats) = extrude_face_region(&original, 1, distance)?;
            assert_eq!(stats, FaceRegionStats { triangles: 2, boundary_edges: 4, closed_sheet: true });
            assert_eq!(mesh.vertices.len(), 36);
            assert_closed_with_consistent_winding(&mesh);
            let volume: f64 = mesh.vertices.chunks_exact(3).map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|v| Vec3::from_array(v.position).as_dvec3());
                a.dot(b.cross(c)) / 6.
            }).sum();
            assert!((volume - 2.).abs() < 1e-9);
        }
        assert_eq!(original.vertices.len(), 6);
        Ok(())
    }

    #[test]
    fn face_region_does_not_move_a_disconnected_coplanar_island() -> Result<()> {
        let mut source = extrusion_fixture(false);
        source.primitives.clear();
        source.draw_sections.clear();
        let mut island = source.vertices.clone();
        for v in &mut island { v.position[0] += 3.; }
        let uvs = source.uvs.clone();
        source.vertices.extend_from_slice(&island);
        source.uvs.extend_from_slice(&uvs);
        let (mesh, stats) = extrude_face_region(&source, 0, 0.25)?;
        assert_eq!(stats.triangles, 2);
        assert_eq!(bytemuck::cast_slice::<_, u8>(&mesh.vertices[36..]),
            bytemuck::cast_slice::<_, u8>(&island));
        assert_eq!(bytemuck::cast_slice::<_, u8>(&mesh.uvs[36..]),
            bytemuck::cast_slice::<_, u8>(&uvs));
        Ok(())
    }

    #[test]
    fn invalid_face_region_and_invalid_distance_do_not_mutate_the_source() {
        let mut source = extrusion_fixture(true);
        source.primitives.clear();
        source.draw_sections.clear();
        let duplicate = [source.vertices[0], source.vertices[1], source.vertices[2]];
        source.vertices.extend(duplicate);
        source.uvs.extend([TexCoords::default(); 3]);
        let before = bytemuck::cast_slice::<_, u8>(&source.vertices).to_vec();
        assert!(extrude_face_region(&source, 0, 0.25).unwrap_err().to_string().contains("non-manifold"));
        for distance in [0., f32::INFINITY, f32::NAN] {
            assert!(extrude_face_region(&source, 0, distance).is_err());
        }
        assert!(extrude_face_region(&source, 10_000, 0.25).is_err());
        assert_eq!(bytemuck::cast_slice::<_, u8>(&source.vertices), before.as_slice());
        let mut reversed = extrusion_fixture(true);
        reversed.vertices.swap(4, 5);
        assert!(extrude_face_region(&reversed, 0, 0.25).unwrap_err().to_string().contains("winding"));
    }

    #[test]
    fn subdivision_preserves_material_spans_and_interpolates_independent_uvs() -> Result<()> {
        let original = test_mesh();
        let result = apply(&original, Tool::Subdivide)?;
        assert_eq!(original.vertices.len(), 6);
        assert_eq!(result.vertices.len(), 24);
        assert_eq!(result.uvs.len(), 24);
        assert_eq!(result.draw_sections, vec![0..12, 12..24]);
        assert_eq!(result.primitives[1].first, 12);
        assert_eq!(result.primitives[1].count, 12);
        assert_eq!(result.primitives[1].material, 1);
        assert_eq!(result.vertices[1].position, [1., 0., 0.]);
        assert_eq!(result.uvs[1].emissive, [0.1, 0.07]);
        assert_eq!(result.uvs[1].normal, [0.015, 0.8]);
        assert_eq!(result.uvs[1].transmission, [0.25, 0.9]);
        Ok(())
    }

    #[test]
    fn reflection_preserves_winding_and_moves_uvs_with_vertices() -> Result<()> {
        let original = test_mesh();
        let result = apply(&original, Tool::MirrorX)?;
        assert_eq!(result.vertices[2].position, [-2., 0., 0.]);
        assert_eq!(result.uvs[1].base, original.uvs[2].base);
        assert_eq!(face_cross(&result.vertices[..3]).normalize(), DVec3::Z);
        let reversed = apply(&original, Tool::FlipFaces)?;
        assert_eq!(face_cross(&reversed.vertices[..3]).normalize(), -DVec3::Z);
        Ok(())
    }

    #[test]
    fn topology_cleanup_preserves_remaining_material_and_sections() -> Result<()> {
        let mut original = test_mesh();
        original.vertices[0].position = original.vertices[1].position;
        let result = apply(&original, Tool::RemoveDegenerates)?;
        assert_eq!(result.vertices.len(), 3);
        assert_eq!(result.primitives.len(), 1);
        assert_eq!(result.primitives[0].material, 1);
        assert_eq!(result.primitives[0].first, 0);
        assert_eq!(result.draw_sections, vec![0..3]);
        assert_eq!(result.uvs[0].normal, original.uvs[3].normal);
        Ok(())
    }

    #[test]
    fn plane_cut_clips_intersections_and_interpolates_uvs() -> Result<()> {
        let mut original = test_mesh();
        original.vertices[0].position = [-2., 0., 0.];
        original.vertices[1].position = [2., 0., 0.];
        original.vertices[2].position = [2., 2., 0.];
        let result = apply(&original, Tool::PlaneCutX)?;
        assert!(result.vertices.iter().all(|v| v.position[0] >= 0.));
        assert_eq!(result.primitives[0].count, 6);
        assert_eq!(result.primitives[1].first, 6);
        assert_eq!(result.primitives[1].material, 1);
        let edge = result
            .vertices
            .iter()
            .zip(&result.uvs)
            .find(|(v, _)| v.position == [0., 0., 0.])
            .unwrap()
            .1;
        assert_eq!(edge.base, [0.05, 0.06]);
        assert_eq!(edge.emissive, [0.1, 0.07]);
        Ok(())
    }

    #[test]
    fn offset_plane_cut_tracks_boundary_and_rejects_empty_or_nonfinite_cuts() -> Result<()> {
        let original = test_mesh();
        for offset in [0.25, 1.25] {
            let cut = apply_with_cut_offset(&original, Tool::PlaneCutX, offset)?;
            assert_eq!(cut.vertices.len(), 6);
            assert!(cut.vertices.iter().all(|v| v.position[0] >= offset));
            assert_eq!(cut.vertices.iter().filter(|v| v.position[0] == offset).count(), 4);
            assert_eq!(cut.primitives[1].material, original.primitives[1].material);
            assert_eq!(cut.draw_sections, vec![0..3, 3..6]);
            assert!(cut.vertices.chunks_exact(3).all(|tri| !degenerate(tri)));
        }
        assert!(apply_with_cut_offset(&original, Tool::PlaneCutX, 2.).is_err());
        assert!(apply_with_cut_offset(&original, Tool::PlaneCutX, f32::NAN).is_err());
        assert_eq!(original.vertices.len(), 6);
        Ok(())
    }

    #[test]
    fn projection_pivot_and_normal_tools_change_only_their_authored_streams() -> Result<()> {
        let original = test_mesh();
        let projected = apply(&original, Tool::PlanarUvZ)?;
        assert_eq!(projected.uvs[1].base, [1., 1.]);
        assert_eq!(projected.uvs[1].normal, original.uvs[1].normal);
        let centered = apply(&original, Tool::CenterPivot)?;
        assert_eq!(centered.vertices[0].position, [-1., -1., -1.]);
        let flat = apply(&original, Tool::FlatNormals)?;
        assert_eq!(flat.vertices[3].normal, [0., 1., 0.]);
        let smooth = apply(&original, Tool::SmoothNormals)?;
        let n = Vec3::from_array(smooth.vertices[0].normal);
        assert!((n - Vec3::new(0., 1., 1.).normalize()).length() < 1.0e-6);
        assert_eq!(smooth.uvs[0].base, original.uvs[0].base);
        Ok(())
    }
}
