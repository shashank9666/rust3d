//! A local topological view of a triangle stream. Weld only exact positions;
//! render corners retain independent material, color, normal and UV data.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FaceRegionStats {
    pub triangles: usize,
    pub boundary_edges: usize,
    pub closed_sheet: bool,
}

type Edge = [u32; 2];

fn edge(a: u32, b: u32) -> Edge { [a.min(b), a.max(b)] }

#[derive(Default)]
struct Incidence {
    corners: [usize; 2],
    count: u8,
}

impl Incidence {
    fn push(&mut self, corner: usize) {
        if self.count < 2 {
            self.corners[self.count as usize] = corner;
        }
        self.count = self.count.saturating_add(1);
    }
}

struct Wall {
    corner: usize, // triangle * 3 + the directed first corner of this edge
    from: u32,
    to: u32,
    u: f64,
    length: f64,
}

struct FaceRegion {
    selected: Vec<bool>,
    boundary: Vec<Wall>,
    normal: DVec3,
    stats: FaceRegionStats,
}

fn position(v: &Vertex) -> DVec3 { Vec3::from_array(v.position).as_dvec3() }

impl FaceRegion {
    fn pick(mesh: &Mesh, seed: usize) -> Result<Self> {
        let total = mesh.vertices.len() / 3;
        ensure!(seed < total, "Select a valid mesh face");
        let seed_tri = &mesh.vertices[seed * 3..seed * 3 + 3];
        ensure!(!degenerate(seed_tri), "Cannot extrude a degenerate face");
        let normal = face_cross(seed_tri).normalize();
        let origin = position(&seed_tri[0]);
        let local_scale = (position(&seed_tri[1]) - origin).length()
            .max((position(&seed_tri[2]) - origin).length());
        let tolerance = (local_scale * 1.0e-5).clamp(1.0e-8, 1.0e-4);
        let mut points: HashMap<[u32; 3], u32> = HashMap::new();
        let mut incidence: HashMap<Edge, Incidence> = HashMap::new();
        let mut candidate = vec![false; total];
        // Only allocate adjacency for the seed plane, then count how *all*
        // source triangles use those edges, including neighboring faces.
        for (i, tri) in mesh.vertices.chunks_exact(3).enumerate() {
            if tri.iter().any(|v| ((position(v) - origin).dot(normal)).abs() > tolerance)
                || degenerate(tri)
                || face_cross(tri).normalize().dot(normal) < 0.99999
            {
                continue;
            }
            candidate[i] = true;
            let ids = std::array::from_fn::<_, 3, _>(|k| {
                let next = points.len() as u32;
                *points.entry(smooth_key(tri[k].position)).or_insert(next)
            });
            for k in 0..3 {
                incidence.entry(edge(ids[k], ids[(k + 1) % 3])).or_default();
            }
        }
        for (i, tri) in mesh.vertices.chunks_exact(3).enumerate() {
            let ids = std::array::from_fn::<_, 3, _>(|k| points.get(&smooth_key(tri[k].position)).copied());
            for k in 0..3 {
                if let (Some(a), Some(b)) = (ids[k], ids[(k + 1) % 3]) {
                    if let Some(uses) = incidence.get_mut(&edge(a, b)) {
                        uses.push(i * 3 + k);
                    }
                }
            }
        }

        let mut selected = vec![false; total];
        let mut pending = vec![seed];
        selected[seed] = true;
        let mut picked = 0usize;
        let mut open = 0usize;
        let mut boundary = Vec::new();
        while let Some(i) = pending.pop() {
            picked += 1;
            let tri = &mesh.vertices[i * 3..i * 3 + 3];
            for k in 0..3 {
                let a = points[&smooth_key(tri[k].position)];
                let b = points[&smooth_key(tri[(k + 1) % 3].position)];
                let corner = i * 3 + k;
                let uses = &incidence[&edge(a, b)];
                ensure!(uses.count <= 2, "The region has a non-manifold edge");
                if uses.count == 2 {
                    let other = if uses.corners[0] == corner { uses.corners[1] } else { uses.corners[0] };
                    ensure!(
                        other / 3 != i && smooth_key(mesh.vertices[other].position)
                            == smooth_key(tri[(k + 1) % 3].position),
                        "The region meets inconsistent face winding"
                    );
                    let neighbor = other / 3;
                    if candidate[neighbor] {
                        if !selected[neighbor] {
                            selected[neighbor] = true;
                            pending.push(neighbor);
                        }
                        continue;
                    }
                } else {
                    open += 1;
                }
                boundary.push(Wall {
                    corner,
                    from: a,
                    to: b,
                    u: 0.,
                    length: (position(&tri[(k + 1) % 3]) - position(&tri[k])).length(),
                });
            }
        }
        ensure!(!boundary.is_empty(), "The face region has no boundary");
        ensure!(
            open == 0 || open == boundary.len(),
            "The region touches both open and attached edges; close the mesh first"
        );

        // A boundary can have multiple loops (e.g. a panel with a hole).
        // Reject touching/bow-tie outlines instead of manufacturing a junction.
        boundary.sort_by_key(|wall| wall.corner);
        let mut outgoing = HashMap::with_capacity(boundary.len());
        let mut incoming = std::collections::HashSet::with_capacity(boundary.len());
        for (i, wall) in boundary.iter().enumerate() {
            ensure!(
                outgoing.insert(wall.from, i).is_none() && incoming.insert(wall.to),
                "The region boundary is not a set of simple edge loops"
            );
        }
        let mut visited = vec![false; boundary.len()];
        for root in 0..boundary.len() {
            if visited[root] { continue; }
            let mut next = root;
            let mut u = 0.;
            loop {
                ensure!(!visited[next], "The region boundary does not close");
                visited[next] = true;
                let wall = &mut boundary[next];
                wall.u = u;
                u += wall.length;
                next = *outgoing.get(&wall.to)
                    .ok_or_else(|| anyhow::anyhow!("The region boundary does not close"))?;
                if next == root { break; }
            }
        }
        let stats = FaceRegionStats {
            triangles: picked,
            boundary_edges: boundary.len(),
            closed_sheet: open > 0,
        };
        Ok(Self { selected, boundary, normal, stats })
    }
}

type Corner = (Vertex, TexCoords);

fn emit(mesh: &mut Mesh, mut triangle: [Corner; 3], reverse: bool, has_uv: bool) {
    if reverse {
        triangle.swap(1, 2);
        for (vertex, _) in &mut triangle {
            vertex.normal = vertex.normal.map(|n| -n);
        }
    }
    mesh.vertices.extend(triangle.map(|v| v.0));
    if has_uv { mesh.uvs.extend(triangle.map(|v| v.1)); }
}

fn side_uv(u: f64, height: f32) -> TexCoords {
    let uv = [u as f32, height];
    TexCoords { base: uv, metal_rough: uv, normal: uv, emissive: uv, occlusion: uv, transmission: uv }
}

pub(crate) fn extrude_face_region(source: &Mesh, seed: usize, distance: f32) -> Result<(Mesh, FaceRegionStats)> {
    validate(source)?;
    ensure!(source.rig.is_none(), "Face extrusion supports static meshes only");
    ensure!(distance.is_finite() && distance != 0., "Enter a finite nonzero extrusion distance");
    let region = FaceRegion::pick(source, seed)?;
    let stats = region.stats;
    let count = source.vertices.len() + stats.boundary_edges * 6
        + if stats.closed_sheet { stats.triangles * 3 } else { 0 };
    ensure!(count <= MAX_VERTICES, "Face extrusion would exceed the triangle limit");
    let delta = region.normal * f64::from(distance);
    let has_uv = !source.uvs.is_empty();
    let mut dest = source.clone();
    dest.name = format!("{} - {}", source.name, Tool::ExtrudeFaceRegion.label());
    dest.vertices.clear();
    dest.vertices.reserve(count);
    dest.uvs.clear();
    if has_uv { dest.uvs.reserve(count); }
    let mut offsets = Vec::with_capacity(region.selected.len() + 1);
    let mut walls = region.boundary.iter().peekable();
    let flip = stats.closed_sheet && distance < 0.;
    let translate = |mut v: Vertex| -> Result<Vertex> {
        let p = (position(&v) + delta).as_vec3();
        ensure!(p.is_finite() && p.to_array() != v.position,
            "Extrusion distance is outside the mesh's coordinate precision");
        v.position = p.to_array();
        Ok(v)
    };
    for (i, tri) in source.vertices.chunks_exact(3).enumerate() {
        offsets.push(dest.vertices.len() as u32);
        let corners: [Corner; 3] = std::array::from_fn(|k| {
            (tri[k], source.uvs.get(i * 3 + k).copied().unwrap_or_default())
        });
        if !region.selected[i] {
            emit(&mut dest, corners, false, has_uv);
            continue;
        }
        let mut cap = corners;
        for (v, _) in &mut cap { *v = translate(*v)?; }
        ensure!(!degenerate(&cap.map(|c| c.0)), "Extrusion collapsed the selected cap");
        emit(&mut dest, cap, flip, has_uv);
        if stats.closed_sheet {
            emit(&mut dest, corners, !flip, has_uv);
        }
        while let Some(wall) = walls.next_if(|wall| wall.corner / 3 == i) {
            let k = wall.corner % 3;
            let b = (k + 1) % 3;
            let normal = (position(&tri[b]) - position(&tri[k])).cross(delta)
                .normalize().as_vec3().to_array();
            let flat = |mut v: Vertex, u, h| -> Corner {
                v.normal = normal;
                (v, side_uv(u, h))
            };
            let u = wall.u;
            let v = u + wall.length;
            let depth = distance.abs();
            let a = flat(tri[k], u, 0.);
            let b0 = flat(tri[b], v, 0.);
            let a1 = flat(cap[k].0, u, depth);
            let b1 = flat(cap[b].0, v, depth);
            for t in [[a, b0, b1], [a, b1, a1]] {
                ensure!(!degenerate(&t.map(|c| c.0)), "Extrusion collapsed a side wall");
                emit(&mut dest, t, flip, has_uv);
            }
        }
    }
    offsets.push(dest.vertices.len() as u32);
    debug_assert_eq!(dest.vertices.len(), count);
    remap_ranges(&mut dest, &offsets);
    validate(&dest)?;
    Ok((dest, stats))
}
