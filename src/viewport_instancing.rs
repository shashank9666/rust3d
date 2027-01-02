//! CPU visibility and grouping for GPU-instanced, depth-writing viewport draws.
//! The original instance records stay put for shadows, picking IDs and motion.
use super::{clip_planes, GpuMesh, Instance, InstanceData, Mat4, OcclusionGrid};
use glam::Vec4;
use std::{collections::HashMap, ops::Range};

use super::viewport_indirect as indirect;

pub(super) const MAX_EXTRA_RECORDS: usize = 16_384;

pub(super) struct Batch<'a> {
    pub(super) mesh: &'a GpuMesh,
    pub(super) material: Option<usize>,
    pub(super) vertices: Range<u32>,
    pub(super) indirect: Option<u32>,
    pub(super) instances: Range<u32>,
}

#[derive(Default)]
pub(super) struct Plan<'a> {
    pub(super) groups: Vec<Batch<'a>>,
    pub(super) gpu: indirect::Plan,
    handled: Vec<bool>,
    pub(super) original_rows: Vec<u32>,
}

impl<'a> Plan<'a> {
    pub(super) fn build(
        instances: &[Instance<'a>],
        payload: &mut Vec<InstanceData>,
        view_projection: Mat4,
        distance: Option<Vec4>,
        occlusion: Option<&OcclusionGrid>,
        indirect: bool,
    ) -> Self {
        let mut mesh_groups = Vec::<Vec<usize>>::new();
        let mut keys = HashMap::new();
        for (index, item) in instances.iter().enumerate() {
            let mesh = item.mesh;
            if item.selected
                || mesh.count == 0
                || mesh.skin.is_some()
                || !mesh.draw_sections.is_empty()
                || mesh
                    .textured
                    .as_ref()
                    .is_some_and(|t| t.blend_centers.iter().any(Option::is_some))
            {
                continue;
            }
            // The revision fixes vertex/UV buffers, section ranges, and material
            // bind groups. Distinct LODs and material variants never share a group.
            let group = *keys.entry(mesh.id).or_insert_with(|| {
                mesh_groups.push(Vec::new());
                mesh_groups.len() - 1
            });
            mesh_groups[group].push(index);
        }

        let mut plan = Self {
            groups: Vec::new(),
            gpu: indirect::Plan::default(),
            handled: vec![false; instances.len()],
            original_rows: Vec::new(),
        };
        let original_len = payload.len();
        for group in mesh_groups.iter().filter(|g| g.len() > 1) {
            let mesh = instances[group[0]].mesh;
            let sections = mesh.textured.as_ref().map_or(1, |t| t.primitives.len());
            if indirect && group.len() >= indirect::MIN_GROUP && sections > 0
                && mesh.textured.as_ref().is_none_or(|t| t.primitives.iter().all(|p| p.material < t.materials.len()))
                && group.len().saturating_mul(sections) <= MAX_EXTRA_RECORDS - plan.gpu.capacity
            {
                if let Some(bounds) = mesh.draw_bounds {
                    // One upload per candidate, shared across all its materials.
                    // Keep the original instance rows intact for picking and shadows.
                    for chunk in group.chunks(indirect::MAX_GROUP) {
                        let input = plan.gpu.source.len() as u32;
                        for &index in chunk {
                            plan.gpu.source.push(payload[index + 1]);
                            plan.handled[index] = true;
                        }
                        let mut add = |material, vertices: Range<u32>, section| {
                            let (slot, instances) = plan.gpu.section(
                                bounds, section, input, chunk.len() as u32, &vertices,
                            );
                            plan.groups.push(Batch {
                                mesh, material, vertices, instances, indirect: Some(slot),
                            });
                        };
                        if let Some(textured) = &mesh.textured {
                            for (i, p) in textured.primitives.iter().enumerate() {
                                let section = mesh.opaque_section_bounds.get(i).copied().flatten();
                                add(Some(p.material), p.first..p.first + p.count, section);
                            }
                        } else {
                            add(None, 0..mesh.count, None);
                        }
                    }
                    continue;
                }
            }
            let visible: Vec<_> = group
                .iter()
                .filter_map(|&index| {
                    let instance = instances[index];
                    let local_to_clip = view_projection * instance.transform;
                    let planes = clip_planes(local_to_clip);
                    let distance_plane = distance.map(|p| instance.transform.transpose() * p);
                    if mesh.draw_bounds.is_some_and(|bounds| {
                        !bounds.visible(&planes)
                            || distance_plane.is_some_and(|p| !bounds.in_front_of(p))
                            || occlusion.is_some_and(|tiles| tiles.hides(bounds, local_to_clip))
                    }) {
                        return None;
                    }
                    Some((index, planes))
                })
                .collect();
            if visible.len() < 2 {
                continue;
            }
            if payload.len() - original_len + sections.saturating_mul(visible.len())
                > MAX_EXTRA_RECORDS
            {
                continue;
            }

            let mut add = |material, vertices: Range<u32>, section: Option<usize>| {
                let start = payload.len() as u32;
                for (index, planes) in &visible {
                    if section
                        .and_then(|s| mesh.opaque_section_bounds.get(s).copied().flatten())
                        .is_none_or(|bounds| bounds.visible(planes))
                    {
                        payload.push(payload[*index + 1]);
                        plan.original_rows.push(*index as u32 + 1);
                    }
                }
                let end = payload.len() as u32;
                if end > start {
                    plan.groups.push(Batch {
                        mesh,
                        material,
                        vertices,
                        instances: start..end,
                        indirect: None,
                    });
                }
            };
            if let Some(textured) = &mesh.textured {
                for (i, prim) in textured.primitives.iter().enumerate() {
                    if textured.materials.get(prim.material).is_some() {
                        add(
                            Some(prim.material),
                            prim.first..prim.first + prim.count,
                            Some(i),
                        );
                    }
                }
            } else {
                add(None, 0..mesh.count, None);
            }
            // Only replace the regular path after the whole group was accepted.
            for (index, _) in visible {
                plan.handled[index] = true;
            }
        }
        plan
    }

    pub(super) fn handles(&self, index: usize) -> bool {
        self.handled.get(index).copied().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::tests::offscreen_gpu,
        mesh::{Material, Mesh, Primitive, TexCoords, Vertex},
        viewport::{OrbitCamera, ViewMode, Viewport},
    };
    use glam::Vec3;

    #[test]
    #[ignore = "Needs a native graphics adapter to compare instance GPU draws and pixels"]
    fn static_mesh_instancing_reduces_draws_without_changing_pixels() -> anyhow::Result<()> {
        let state = offscreen_gpu()?;
        eprintln!("GPU instancing adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new(&state);
        view.show_grid = false;
        let make_material = |base_color| Material {
            name: "Instancing fixture".into(),
            base_color,
            metallic: 0.,
            roughness: 1.,
            clearcoat: [0.; 2], transmission: 0., transmission_texture: None, volume: Default::default(),
            base_color_texture: None,
            metal_rough_texture: None,
            normal_texture: None,
            normal_scale: 1.,
            uv_tiling: [1., 1.],
            alpha_cutoff: None,
            alpha_blend: false,
            emissive: [0.; 3],
            emissive_texture: None,
            occlusion_strength: 0.,
            occlusion_texture: None,
            unlit: true,
        };
        let vertices: Vec<_> = [
            [-0.083, -0.08, 0.],
            [0.083, -0.08, 0.],
            [-0.083, 0.08, 0.],
            [-0.083, 0.08, 0.],
            [0.083, -0.08, 0.],
            [0.083, 0.08, 0.],
        ]
        .map(|position| Vertex {
            position,
            normal: [0., 0., 1.],
            color: [1.; 3],
        })
        .to_vec();
        let painted = make_material([0.85, 0.20, 0.10, 1.]);
        let cutout = Material {
            alpha_cutoff: Some(0.5),
            ..make_material([0.15, 0.65, 0.30, 1.])
        };
        let tile = view.upload(&Mesh {
            vertices: vertices.clone(),
            uvs: vec![TexCoords::default(); 6],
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
            materials: vec![painted, cutout],
            ..Mesh::default()
        });
        let plain = view.upload(&Mesh {
            vertices: vertices[..3].to_vec(),
            ..Mesh::default()
        });
        let mut scene: Vec<_> = (0..100)
            .map(|i| Instance {
                mesh: if i % 5 == 0 { &plain } else { &tile },
                transform: Mat4::from_translation(Vec3::new(
                    (i % 10) as f32 * 0.26 - 1.17,
                    (i / 10) as f32 * 0.26 - 1.17,
                    0.,
                )),
                selected: false,
            })
            .collect();
        scene.push(Instance {
            mesh: &tile,
            transform: Mat4::from_translation(Vec3::X * 100.),
            selected: false,
        });
        let read = |view: &mut Viewport, camera: &OrbitCamera, enabled| -> anyhow::Result<_> {
            view.set_gpu_instancing(enabled);
            view.render([160, 160], camera, &scene);
            let mut pixels = Vec::new();
            view.read_rgba([160, 160], &mut None, &mut pixels)?;
            Ok((pixels, view.work.mesh_draws, view.work.triangles))
        };
        for msaa in [false, true] {
            if msaa {
                anyhow::ensure!(view.hardware_msaa_supported(), "Test adapter lacks 4× MSAA");
            }
            view.msaa4 = msaa;
            for x in [0., 1.4] {
                let camera = OrbitCamera {
                    target: Vec3::X * x,
                    distance: 5.,
                    yaw: 0.,
                    pitch: 0.,
                    roll: 0.,
                };
                let (baseline, before, triangles) = read(&mut view, &camera, false)?;
                let (instanced, after, batch_triangles) = read(&mut view, &camera, true)?;
                if x == 0. {
                    assert_eq!((before, triangles), (180, 180));
                }
                assert!(before > after && after <= 3);
                assert_eq!(triangles, batch_triangles);
                assert!(
                    baseline == instanced,
                    "Instancing changed the picture with camera x={x}, MSAA={msaa}"
                );
                eprintln!("Camera x={x}, 4× MSAA={msaa}: {before} -> {after} draws, {triangles} triangles, identical pixels");
            }
        }
        view.set_view_mode(ViewMode::ActorColors);
        let camera = OrbitCamera {
            distance: 5.,
            target: Vec3::ZERO,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        assert!(
            read(&mut view, &camera, false)? == read(&mut view, &camera, true)?,
            "Actor IDs must stay unchanged when toggling instancing"
        );
        Ok(())
    }
}
