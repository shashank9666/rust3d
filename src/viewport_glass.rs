//! Sorted transmission for closed, consistently wound convex sections.
//! No extra render targets. Each face filters the light already behind it,
//! then contributes its own lighting, before the next face is considered.
use super::*;
use std::sync::OnceLock;

pub(super) struct Layer {
    pub filter: wgpu::RenderPipeline,
    pub surface: wgpu::RenderPipeline,
}

#[derive(Default)]
pub(super) struct Programs {
    // Normal HDR, 4x HDR, and temporal shadow MRT have different attachments.
    variants: [OnceLock<Vec<Layer>>; 3],
    #[cfg(test)]
    legacy: bool,
}

impl Programs {
    pub(super) fn layers(
        &self,
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout,
        source: &str,
        msaa: bool,
        shadow: bool,
    ) -> &[Layer] {
        debug_assert!(!msaa || !shadow);
        let variant = if shadow { 2 } else { usize::from(msaa) };
        self.variants[variant].get_or_init(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("ordered glass"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ordered glass materials"),
                bind_group_layouts: &[camera, material],
                push_constant_ranges: &[],
            });
            let pipeline = |entry, cull| {
                viewport_msaa::scene_pipeline_targets(
                    device,
                    &shader,
                    &layout,
                    &layout,
                    "ordered glass",
                    wgpu::PrimitiveTopology::TriangleList,
                    entry,
                    false,
                    false,
                    true,
                    if msaa { 4 } else { 1 },
                    shadow,
                    cull,
                )
            };
            let layer = |cull| Layer {
                filter: pipeline(
                    if shadow {
                        "taa_glass_filter"
                    } else {
                        "glass_filter"
                    },
                    cull,
                ),
                surface: pipeline(
                    if shadow {
                        "taa_shadow_textured"
                    } else {
                        "mesh_textured"
                    },
                    cull,
                ),
            };
            #[cfg(test)]
            if self.legacy {
                return vec![layer(None)];
            }
            // Cull front-facing triangles first to composite the far wall.
            vec![
                layer(Some(wgpu::Face::Front)),
                layer(Some(wgpu::Face::Back)),
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context, Result};
    use std::{path::Path, sync::Arc};

    fn frame(
        view: &mut Viewport,
        camera: &OrbitCamera,
        mesh: &GpuMesh,
        transform: Mat4,
        size: [u32; 2],
        movie: bool,
    ) -> Result<Vec<u8>> {
        let scene = [Instance {
            mesh,
            transform,
            selected: false,
        }];
        view.last_view = None;
        if movie {
            view.render_movie_sample(size, camera, &scene, None);
        } else {
            view.render(size, camera, &scene);
        }
        let mut pixels = vec![];
        view.read_rgba(size, &mut None, &mut pixels)?;
        Ok(pixels)
    }

    fn old_view(view: &Viewport) -> Result<Viewport> {
        let mut old = Viewport::new_capture_with_seed(&view.state, &view.capture_pipeline_seed())
            .context("missing compatible seed")?;
        old.glass = Arc::new(Programs {
            legacy: true,
            ..Default::default()
        });
        old.show_grid = false;
        old.temporal_aa = false;
        old.screen_ambient_occlusion = false;
        Ok(old)
    }

    fn changed(a: &[u8], b: &[u8]) -> usize {
        assert_eq!(a.len(), b.len());
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) >= 3))
            .count()
    }

    #[test]
    #[ignore = "native GPU: mirrored transmission, reference layers, TAA and seed checks"]
    fn glass_shell_matches_separate_layers() -> Result<()> {
        use crate::project::{LightSettings, SceneActor};
        let state =
            crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let mut v = Viewport::new(&state);
        v.temporal_aa = false;
        v.screen_ambient_occlusion = false;
        v.show_grid = false;
        let mut old = old_view(&v)?;
        let mut m = crate::import::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb"),
        )?
        .materials
        .remove(0);
        m.base_color_texture = None;
        m.metal_rough_texture = None;
        m.normal_texture = None;
        m.occlusion_texture = None;
        m.emissive_texture = None;
        m.base_color = [1.; 4];
        m.metallic = 0.;
        m.roughness = 0.3;
        m.emissive = [0.; 3];
        m.alpha_cutoff = None;
        m.alpha_blend = false;
        m.unlit = false;
        m.transmission = 0.62;
        // Near (red) submitted before far (blue). The two independent
        // sections give a reference via the original section distance sort.
        let mut mesh = Mesh {
            materials: vec![m],
            uvs: vec![TexCoords::default(); 12],
            primitives: vec![Primitive {
                first: 0,
                count: 12,
                material: 0,
            }],
            ..Default::default()
        };
        for side in [1., -1.] {
            let color = if side > 0. {
                [1., 0.35, 0.12]
            } else {
                [0.12, 0.75, 1.]
            };
            for [x, y] in [
                [-1., -1.],
                [1., -1.],
                [1., 1.],
                [-1., -1.],
                [1., 1.],
                [-1., 1.],
            ] {
                mesh.vertices.push(Vertex {
                    position: [x * side, y, 0.25 * side],
                    normal: [0., 0., side],
                    color,
                });
            }
        }
        let whole = v.upload(&mesh);
        mesh.primitives = vec![
            Primitive {
                first: 0,
                count: 6,
                material: 0,
            },
            Primitive {
                first: 6,
                count: 6,
                material: 0,
            },
        ];
        let split = v.upload(&mesh);
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.09,
            pitch: 0.,
            roll: 0.,
        };
        let size = [96, 80];
        let mut warm = Viewport::new_capture_with_seed(&state, &v.capture_pipeline_seed()).unwrap();
        warm.show_grid = false;
        warm.temporal_aa = false;
        warm.screen_ambient_occlusion = false;
        assert!(Arc::ptr_eq(&warm.glass, &v.glass));
        assert!(v.glass.variants.iter().all(|slot| slot.get().is_none()));
        for msaa in [false, true] {
            old.msaa4 = msaa;
            v.msaa4 = msaa;
            warm.msaa4 = msaa;
            for sign in [1., -1.] {
                let model = Mat4::from_scale(Vec3::new(sign, 1., 1.));
                let expected = frame(&mut old, &camera, &split, model, size, false)?;
                let wrong = frame(&mut old, &camera, &whole, model, size, false)?;
                let actual = frame(&mut v, &camera, &whole, model, size, false)?;
                eprintln!(
                    "4x={msaa}, X={sign}, vs separate: {} -> {}",
                    changed(&wrong, &expected),
                    changed(&actual, &expected)
                );
                assert!(changed(&wrong, &expected) > 300);
                assert!(actual == expected);
                assert_eq!(v.work.mesh_draws, 4);
                assert!(actual == frame(&mut warm, &camera, &whole, model, size, true)?);
            }
        }
        // The temporal shadow pass has a second color attachment; its first
        // frame must match the ordinary single-sample beauty pass.
        let sun = SceneActor::DirectionalLight(LightSettings {
            color: [1.; 3],
            intensity: 1.6,
            range: 10.,
            cone_deg: 45.,
            width: 1.,
            height: 1.,
            atmosphere_sun: false,
            live_shadows: Some(true),
            shadow_source_size: Some(0.055),
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        });
        v.set_scene_effects([(&sun, Mat4::from_rotation_y(0.4))]);
        v.msaa4 = false;
        let base = frame(&mut v, &camera, &whole, Mat4::IDENTITY, size, false)?;
        v.temporal_aa = true;
        v.reprojected_taa = true;
        v.taa_shadow_rejection = true;
        v.set_camera_taa_context(Some(0), Some(0), Some(0));
        let taa = frame(&mut v, &camera, &whole, Mat4::IDENTITY, size, false)?;
        assert!(v.glass.variants[2].get().is_some());
        assert!(base == taa);
        Ok(())
    }

    #[test]
    #[ignore = "native GPU: set RUST3D_GLASS_FIXTURES to Adobe TransmissionTest glTF folder"]
    fn glass_shell_motion_is_independent_of_triangle_order() -> Result<()> {
        use image::ImageEncoder;
        let root = std::env::var_os("RUST3D_GLASS_FIXTURES").context("missing fixture folder")?;
        let state =
            crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Glass order: {:?}", state.adapter.get_info());
        let mut v = Viewport::new_capture(&state);
        v.temporal_aa = false;
        v.show_grid = false;
        v.screen_ambient_occlusion = false;
        let mut old = old_view(&v)?;
        let mut mesh = crate::import::load(&Path::new(&root).join("TransmissionTest.gltf"))?;
        let original = v.upload(&mesh);
        // Reverse submission order within each transmission primitive only.
        // Keep winding, material IDs, per-corner UVs and the camera intact.
        for p in &mesh.primitives {
            if mesh.materials[p.material].thin_transmission() <= 0. {
                continue;
            }
            let n = p.count as usize / 3;
            for i in 0..n / 2 {
                for j in 0..3 {
                    let a = p.first as usize + 3 * i + j;
                    let b = p.first as usize + 3 * (n - i - 1) + j;
                    mesh.vertices.swap(a, b);
                    mesh.uvs.swap(a, b);
                }
            }
        }
        let reversed = v.upload(&mesh);
        let size = [480, 320];
        for outdoor in [false, true] {
            for msaa in [false, true] {
                for view in [&mut old, &mut v] {
                    view.outdoor = outdoor;
                    view.msaa4 = msaa;
                }
                let mut errors = [0; 2];
                for i in 0..7 {
                    let cam = OrbitCamera {
                        target: Vec3::new(0.219, 0.235, 0.02),
                        distance: 0.50,
                        yaw: (i as f32 - 3.) * 0.024,
                        pitch: 0.,
                        roll: 0.,
                    };
                    let shot = |view: &mut Viewport, mesh: &GpuMesh, movie| {
                        frame(view, &cam, mesh, Mat4::IDENTITY, size, movie)
                    };
                    let before = shot(&mut old, &original, false)?;
                    errors[0] += changed(&before, &shot(&mut old, &reversed, false)?);
                    let after = shot(&mut v, &original, false)?;
                    errors[1] += changed(&after, &shot(&mut v, &reversed, false)?);
                    assert!(after == shot(&mut v, &original, true)?);
                    if msaa && i == 3 {
                        if let Some(dir) = std::env::var_os("RUST3D_GLASS_OUT") {
                            for (tag, data) in [("before", before), ("after", after)] {
                                let path =
                                    Path::new(&dir).join(format!("order-{outdoor}-{tag}.png"));
                                image::codecs::png::PngEncoder::new(std::fs::File::create_new(
                                    path,
                                )?)
                                .write_image(
                                    &data,
                                    size[0],
                                    size[1],
                                    image::ExtendedColorType::Rgba8,
                                )?;
                            }
                        }
                    }
                }
                eprintln!(
                    "Outdoor={outdoor} 4x={msaa}: order-sensitive pixels over 7 frames: {errors:?}"
                );
                assert!(errors[0] > 100 && errors[1] * 10 < errors[0]);
            }
        }
        Ok(())
    }
}
