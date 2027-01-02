//! Sorted transmission for closed, consistently wound convex sections.
//! Each face filters the light already behind it,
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
    pub frost: OnceLock<Frost>,
    #[cfg(test)]
    pub no_frost: bool,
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
            // Keep older live shader overrides on their paired centre-sample
            // entries. Mixing masks between passes leaves coloured fringes.
            let masked = msaa && source.contains("fn msaa_glass_filter(");
            let layer = |cull| Layer {
                filter: pipeline(
                    if shadow {
                        "taa_glass_filter"
                    } else if masked {
                        "msaa_glass_filter"
                    } else {
                        "glass_filter"
                    },
                    cull,
                ),
                surface: pipeline(
                    if shadow {
                        "taa_shadow_textured"
                    } else if masked {
                        "msaa_textured"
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

// Per-viewport scratch, never shared between preview and movie targets.
pub(super) struct Background {
    image: wgpu::Texture,
    gate: wgpu::Buffer,
    pub group: wgpu::BindGroup,
}

impl Background {
    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, target: &Target) -> Self {
        let image = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glass opaque HDR"),
            size: target._hdr.size(),
            mip_level_count: 1, sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = image.create_view(&Default::default());
        let gate = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass gate"), size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass background"), layout,
            entries: &[
                wgpu::BindGroupEntry {binding: 0, resource: wgpu::BindingResource::TextureView(&view)},
                wgpu::BindGroupEntry {binding: 1, resource: wgpu::BindingResource::TextureView(&target.depth_view)},
                wgpu::BindGroupEntry {binding: 2, resource: gate.as_entire_binding()},
            ],
        });
        Self { image, gate, group }
    }

    pub fn snapshot(&self, encoder: &mut wgpu::CommandEncoder, queue: &wgpu::Queue,
                    hdr: &wgpu::Texture, gate: [f32;4]) {
        queue.write_buffer(&self.gate, 0, bytemuck::bytes_of(&gate));
        encoder.copy_texture_to_texture(hdr.as_image_copy(), self.image.as_image_copy(), hdr.size());
    }
}

pub(super) struct Frost {
    pub layout: wgpu::BindGroupLayout,
    pipelines: [OnceLock<[wgpu::RenderPipeline;2]>;3],
}

impl Frost {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None,
        };
        let tex = |sample_type| wgpu::BindingType::Texture {
            sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rough glass background"),
            entries: &[
                entry(0, tex(wgpu::TextureSampleType::Float {filterable: false})),
                entry(1, tex(wgpu::TextureSampleType::Depth)),
                entry(2, wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false, min_binding_size: None,
                }),
            ],
        });
        Self { layout, pipelines: Default::default() }
    }

    pub fn pipelines(&self, device: &wgpu::Device, camera: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout, msaa: bool, shadow: bool) -> &[wgpu::RenderPipeline; 2] {
        self.pipelines[if shadow { 2 } else { usize::from(msaa) }].get_or_init(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("frosted glass"),
                source: wgpu::ShaderSource::Wgsl(concat!(include_str!("shaders/viewport.wgsl"), "\n",
                    include_str!("shaders/frost.wgsl")).into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("glass filter inputs"),
                bind_group_layouts: &[camera, material, &self.layout], push_constant_ranges: &[],
            });
            [wgpu::Face::Front, wgpu::Face::Back].map(|face| viewport_msaa::scene_pipeline_targets(
                device, &shader, &layout, &layout, "rough glass", wgpu::PrimitiveTopology::TriangleList,
                if shadow { "taa_glass_frost" } else if msaa { "msaa_glass_frost" } else { "glass_frost" },
                false, false, true,
                if msaa {4} else {1}, shadow, Some(face)))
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
                assert_eq!(v.work.mesh_draws, 6);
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

    #[test]
    #[ignore = "native GPU; requires RUST3D_GLASS_FIXTURES"]
    fn rough_glass_import_motion_matches_movie() -> Result<()> {
        use image::ImageEncoder;
        let root = std::env::var_os("RUST3D_GLASS_FIXTURES").context("missing fixtures")?;
        let state = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.temporal_aa = false;
        v.screen_ambient_occlusion = false;
        let mut before = old_view(&v)?;
        before.glass = Arc::new(Programs { no_frost: true, ..Default::default() });
        let size = [640, 416];
        for name in ["TransmissionTest", "FlightHelmet"] {
            let mut mesh = crate::import::load(&Path::new(&root).join(format!("{name}.gltf")))?;
            let helmet = name == "FlightHelmet";
            let original = v.upload(&mesh);
            // A stress variant isolates the new filter without changing
            // the lighting, tint, transmission masks or surface between A/B.
            for m in &mut mesh.materials {
                if m.thin_transmission() > 0. {
                    m.roughness = 0.95;
                    // Removing the packed map also removes the blue dielectric mask.
                    // glTF defaults the scalar to 1, which would make the lens metal.
                    m.metallic = 0.;
                    m.metal_rough_texture = None;
                }
            }
            let frosted = v.upload(&mesh);
            for msaa in [false, true] {
                for view in [&mut v, &mut before] {
                    view.msaa4 = msaa;
                    view.outdoor = helmet;
                }
                let mut changes = [0usize; 2];
                for i in 0..5 {
                    let camera = OrbitCamera {
                        target: if helmet { Vec3::new(0.,0.562,0.12) } else { Vec3::new(0.219,0.235,0.02) },
                        distance: if helmet { 0.28 } else { 0.5 },
                        yaw: (i as f32 - 2.) * 0.025,
                        pitch: 0., roll: 0.,
                    };
                    for (k, model) in [&original, &frosted].into_iter().enumerate() {
                        let shot = |view: &mut Viewport, movie| {
                            frame(view, &camera, model, Mat4::IDENTITY, size, movie)
                        };
                        let a = shot(&mut before, false)?;
                        let b = shot(&mut v, false)?;
                        changes[k] += changed(&a, &b);
                        assert!(b == shot(&mut v, true)?, "preview/movie mismatch at {name} {i}");
                        if msaa && i==2 {
                            if let Some(dir) = std::env::var_os("RUST3D_GLASS_OUT") {
                                for (tag, data) in [("before", a), ("after", b)] {
                                    let path = Path::new(&dir).join(format!("{name}-{k}-{tag}.png"));
                                    image::codecs::png::PngEncoder::new(std::fs::File::create_new(path)?)
                                        .write_image(&data, size[0], size[1], image::ExtendedColorType::Rgba8)?;
                                }
                            }
                        }
                    }
                }
                eprintln!("Frost {name} msaa={msaa} original/stress: {changes:?}");
                assert!(changes[1] > 500);
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu: refraction, Beer-Lambert and opaque foreground"]
    fn volume_refracts_a_known_edge_without_pulling_foreground() -> Result<()> {
        let state = crate::editor::tests::offscreen_gpu()?;
        let mut v = Viewport::new_capture(&state);
        v.show_grid = false;
        v.temporal_aa = false;
        v.screen_ambient_occlusion = false;
        v.projection = Projection::CameraOrthographic { height_m: 2. };
        let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0. };
        let size = [192, 128];
        let mut base = crate::import::load(&Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import/material-panels.glb"))?.materials.remove(0);
        base.base_color_texture = None;
        base.normal_texture = None;
        base.metal_rough_texture = None;
        base.occlusion_texture = None;
        base.emissive_texture = None;
        base.emissive = [0.; 3];
        base.metallic = 0.;
        base.roughness = 0.05;
        base.alpha_cutoff = None;
        base.alpha_blend = false;
        base.clearcoat = [0.; 2];
        base.base_color = [1.; 4];
        base.unlit = true;
        let capture = |view: &mut Viewport, depth: f32, tint: bool, blocker: bool, shell: Option<(f32, bool)>| -> Result<Vec<Vec3>> {
            let mut pane = base.clone();
            pane.unlit = false;
            pane.transmission = 1.;
            pane.volume.thickness = depth;
            if let Some((red, _)) = shell {
                pane.base_color[0] = red;
            }
            if tint {
                pane.volume.color = [0.25, 1., 1.];
                pane.volume.distance = Some(0.8);
            }
            let mut mesh = Mesh { materials: vec![base.clone(), pane], ..Mesh::default() };
            let mut quad = |left: f32, right: f32, z: f32, color, material| {
                mesh.primitives.push(Primitive { first: mesh.vertices.len() as u32, count: 6, material });
                for [x,y] in [[left,-1.], [right,-1.], [right,1.], [left,-1.], [right,1.], [left,1.]] {
                    let normal = if material == 1 { [0.6,0.,0.8] } else { [0.,0.,1.] };
                    mesh.vertices.push(Vertex { position: [x,y,z], normal, color });
                    mesh.uvs.push(TexCoords::default());
                }
            };
            quad(-1.5, 0., -1., [1.,0.,0.], 0);
            quad(0., 1.5, -1., [0.,0.,1.], 0);
            if blocker { quad(-0.1, -0.01, 0.5, [0.,1.,0.], 0); }
            quad(-1., 1., 0., [1.; 3], 1);
            // Add a second wall to the same section, opposite winding.
            if shell.is_some() {
                let mut back = mesh.vertices[mesh.vertices.len()-6..].to_vec();
                for face in back.chunks_exact_mut(3) {
                    face.swap(1,2);
                    for vertex in face {
                        vertex.position[2] = -0.4;
                        vertex.normal = [0.,0.,-1.];
                    }
                }
                mesh.vertices.extend(back);
                mesh.uvs.resize(mesh.vertices.len(), TexCoords::default());
                mesh.primitives.last_mut().unwrap().count += 6;
            }
            let gpu = view.upload(&mesh);
            let transform = if shell.is_some_and(|(_, mirrored)| mirrored) {
                Mat4::from_scale(Vec3::new(-1., 1., 1.))
            } else { Mat4::IDENTITY };
            let preview = frame(view, &camera, &gpu, transform, size, false)?;
            let measured = linear(view, size, 1)?;
            let movie = frame(view, &camera, &gpu, transform, size, true)?;
            assert!(preview == movie);
            Ok(measured)
        };
        for msaa in [false,true] {
            v.msaa4 = msaa;
            let thin = capture(&mut v, 0., false, false, None)?;
            let bent = capture(&mut v, 0.4, false, false, None)?;
            let dyed = capture(&mut v, 0.4, true, false, None)?;
            let covered = capture(&mut v, 0.4, false, true, None)?;
            let row = 64 * 192;
            let boundary = |image: &[Vec3]| (75..116).find(|&x| image[row+x].z > image[row+x].x).unwrap();
            let shift = boundary(&bent) - boundary(&thin);
            let ratio = dyed[row+77].x / bent[row+77].x;
            eprintln!("MSAA {msaa}: edge moved {shift} px, red transmittance {ratio}, occluded sample {:?}", covered[row+99]);
            // sin(theta_i) = 0.6, eta = 1/1.5, projected travel = 5.89 px.
            assert!((5..=7).contains(&shift));
            assert!((ratio - 0.5).abs() < 0.02);
            assert!(covered[row+99].z > 0.8 && covered[row+99].y < 0.05);
            assert_eq!(thin[row+14], bent[row+14]);
            for mirrored in [false, true] {
                let sample = row + if mirrored { 114 } else { 77 };
                let mut ratio = |depth: f32| -> Result<f32> {
                    let white = capture(&mut v, depth, false, false, Some((1., mirrored)))?;
                    let colored = capture(&mut v, depth, false, false, Some((0.3, mirrored)))?;
                    Ok(colored[sample].x / white[sample].x)
                };
                let sheet_pair = ratio(0.)?;
                let volume = ratio(0.4)?;
                eprintln!("Shell MSAA {msaa} mirror {mirrored}: two sheets {sheet_pair}, volume {volume}");
                assert!((sheet_pair - 0.09).abs() < 0.004, "zero thickness must retain thin layers");
                assert!((volume - 0.3).abs() < 0.004, "closed volume tint applied twice");
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "native GPU: projection, glass, reflections and fog in studio and sunlight"]
    fn parallel_rays_keep_orthographic_materials_stable() -> Result<()> {
        use crate::project::{FogSettings, SceneActor};
        let state =
            crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Parallel ray adapter: {:?}", state.adapter.get_info());
        let mut view = Viewport::new_capture(&state);
        view.show_grid = false;
        view.temporal_aa = false;
        view.screen_ambient_occlusion = false;
        let mut data = crate::import::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb"),
        )?;
        // Retain the mapped paint on the left. Exercise both glass passes on the right.
        data.materials[1].transmission = 0.75;
        data.materials[1].clearcoat = [0.5, 0.24];
        let mesh = view.upload(&data);
        let near = OrbitCamera {
            target: Vec3::ZERO,
            distance: 1.0,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let far = OrbitCamera {
            distance: 8.,
            ..near
        };
        let size = [128, 80];
        let ortho = Projection::CameraOrthographic { height_m: 2. };
        let mut failures = vec![];
        for outdoor in [false, true] {
            view.outdoor = outdoor;
            view.set_scene_effects([]);
            view.projection = ortho;
            for (mode, msaa) in [
                (ViewMode::Lit, false),
                (ViewMode::Lit, true),
                (ViewMode::Reflections, false),
            ] {
                view.msaa4 = msaa;
                view.view_mode = mode;
                let preview = frame(&mut view, &near, &mesh, Mat4::IDENTITY, size, false)?;
                let a = linear(&view, size, 1)?;
                let movie = frame(&mut view, &near, &mesh, Mat4::IDENTITY, size, true)?;
                assert!(preview == movie, "preview and movie disagree in {mode:?}");
                let distant = frame(&mut view, &far, &mesh, Mat4::IDENTITY, size, false)?;
                let b = linear(&view, size, 1)?;
                let drift = a
                    .iter()
                    .zip(&b)
                    .map(|(p, q)| (*p - *q).abs().max_element())
                    .fold(0f32, f32::max);
                let pixels = changed(&preview, &distant);
                eprintln!("outdoor={outdoor} {mode:?} msaa={msaa} dolly: {pixels} changed, peak linear delta={drift}");
                assert!(a.iter().all(|p| p.is_finite()) && b.iter().all(|p| p.is_finite()));
                assert!(a.iter().any(|p| p.max_element() > 0.01));
                if pixels != 0 || drift > 0.002 {
                    failures.push((outdoor, mode, msaa, pixels));
                }
            }
            view.view_mode = ViewMode::Lit;
            view.msaa4 = false;
            // Match the projected size of these flat panels. Perspective rays
            // still converge, so the highlights must change even without scaling.
            view.projection = Projection::Perspective;
            view.fov_deg = 90.;
            let a = frame(&mut view, &near, &mesh, Mat4::IDENTITY, size, false)?;
            view.fov_deg = 2. * (1. / far.distance).atan().to_degrees();
            let b = frame(&mut view, &far, &mesh, Mat4::IDENTITY, size, false)?;
            let count = changed(&a, &b);
            eprintln!("outdoor={outdoor} perspective: {count} changed");
            assert!(count > 100, "perspective highlights must still respond");

            // Eight pixels right and up at 40 pixels/metre. Compare the same
            // world points, not the same screen pixels. Fog should vary with
            // height and depth but not with distance from the centre of frame.
            view.projection = ortho;
            let fog = SceneActor::HeightFog(FogSettings {
                density: 0.12,
                color: [0.2, 0.7, 0.8],
                falloff: 0.8,
                spotlight_scattering: 0.,
                sun_scattering: 0.,
            });
            view.set_scene_effects([(&fog, Mat4::IDENTITY)]);
            let pan = OrbitCamera {
                target: Vec3::new(0.2, 0.2, 0.),
                ..near
            };
            let a = frame(&mut view, &near, &mesh, Mat4::IDENTITY, size, false)?;
            let b = frame(&mut view, &pan, &mesh, Mat4::IDENTITY, size, false)?;
            let mut pixels = 0;
            for y in 17..63 {
                for x in 12..116 {
                    let i = (y * 128 + x) * 4;
                    let j = ((y + 8) * 128 + x - 8) * 4;
                    pixels += changed(&a[i..i + 4], &b[j..j + 4]);
                }
            }
            eprintln!("outdoor={outdoor} fog pan: {pixels} changed");
            if pixels > 4 {
                failures.push((outdoor, ViewMode::Lit, false, pixels));
            }
        }
        assert!(failures.is_empty(), "orthographic drift: {failures:?}");
        Ok(())
    }

    fn linear(view: &Viewport, size: [u32; 2], scale: usize) -> Result<Vec<Vec3>> {
        let mut bytes = vec![];
        view.read_linear_rgba(size, &mut None, &mut bytes)?;
        let width = size[0] as usize;
        let mut out = vec![Vec3::ZERO; bytes.len() / (8 * scale * scale)];
        for (i, pixel) in bytes.chunks_exact(8).enumerate() {
            let ch = |k: usize| crate::exr::f16_to_f32(u16::from_le_bytes([pixel[k], pixel[k + 1]]));
            let dst = i / width / scale * (width / scale) + (i % width) / scale;
            out[dst] += Vec3::new(ch(0), ch(2), ch(4)) / (scale * scale) as f32;
        }
        Ok(out)
    }

    #[test]
    #[ignore = "native 4x MSAA; requires RUST3D_GLASS_FIXTURES"]
    fn direct_highlights_in_motion() -> Result<()> {
        check_highlights(HighlightBaseline::NoCurvature)
    }

    #[test]
    #[ignore = "native 4x MSAA; requires RUST3D_GLASS_FIXTURES"]
    fn multisample_highlights_in_motion() -> Result<()> {
        check_highlights(HighlightBaseline::Centre)
    }

    #[test]
    #[ignore = "native 4x MSAA; requires RUST3D_GLASS_FIXTURES"]
    fn narrow_highlights_in_motion() -> Result<()> {
        check_highlights(HighlightBaseline::FourSites)
    }

    #[test]
    #[ignore = "native 4x MSAA; requires RUST3D_GLASS_FIXTURES"]
    fn view_footprint_in_motion() -> Result<()> {
        check_highlights(HighlightBaseline::FixedView)
    }

    #[test]
    #[ignore = "native 4x MSAA; requires RUST3D_GLASS_FIXTURES"]
    fn mapped_highlights_in_motion() -> Result<()> {
        check_highlights(HighlightBaseline::NoMappedSlopes)
    }

    #[test]
    #[ignore = "native 4x MSAA; requires RUST3D_GLASS_FIXTURES and RUST3D_GLINT_BOTTLE"]
    fn textured_footprints_in_motion() -> Result<()> {
        anyhow::ensure!(std::env::var_os("RUST3D_GLINT_BOTTLE").is_some(), "missing WaterBottle");
        check_highlights(HighlightBaseline::CentreMap)
    }

    #[derive(Clone, Copy)]
    enum HighlightBaseline {
        NoCurvature,
        Centre,
        FourSites,
        FixedView,
        NoMappedSlopes,
        CentreMap,
    }

    fn check_highlights(baseline: HighlightBaseline) -> Result<()> {
        use image::ImageEncoder;
        let root = std::env::var_os("RUST3D_GLASS_FIXTURES").context("missing fixtures")?;
        let state =
            crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let source = include_str!("shaders/viewport.wgsl");
        // A 1× reference never uses the multi-sample path. Keep curvature
        // filtering active on the baseline and reference when isolating it.
        let (tag, switch) = match baseline {
            HighlightBaseline::NoCurvature => ("glint", "CURVATURE_AA"),
            HighlightBaseline::Centre => ("msaa", "SAMPLE_GLINTS"),
            HighlightBaseline::CentreMap => ("footprint", "TEXTURED_FOOTPRINT"),
            HighlightBaseline::NoMappedSlopes => ("mapped", "RESOLVED_NORMAL_SLOPES"),
            HighlightBaseline::FixedView => ("view", "VIEW_GLINT_FOOTPRINT"),
            HighlightBaseline::FourSites => ("narrow", "RESOLVE_NARROW_GLINTS"),
        };
        let old = source.replace(
            &format!("const {switch} = true;"),
            &format!("const {switch} = false;"),
        );
        assert_ne!(old, source);
        let mut before = Viewport::capture_with_shader(&state, &old);
        let mut after = Viewport::new_capture(&state);
        anyhow::ensure!(after.hardware_msaa_supported(), "4x MSAA required");
        // Custom shader captures skip rough transmission. Match that choice
        // on both sides to isolate the directional specular footprint.
        after.glass = Arc::new(Programs {
            no_frost: true,
            ..Default::default()
        });
        let size = [288, 192];
        let big = size.map(|n| 4 * n);
        let mut cases = vec![
            ("TransmissionTest", true),
            ("TransmissionTest", false),
            ("FlightHelmet", true),
        ];
        let bottle = std::env::var_os("RUST3D_GLINT_BOTTLE");
        if matches!(baseline, HighlightBaseline::NoMappedSlopes | HighlightBaseline::CentreMap) && bottle.is_some() {
            cases.push(("WaterBottle", true));
        }
        let mut failures = Vec::new();
        for (name, outdoor) in cases {
            let helmet = name == "FlightHelmet";
            let path = if name == "WaterBottle" {
                Path::new(bottle.as_ref().context("missing WaterBottle")?).to_owned()
            } else {
                Path::new(&root).join(format!("{name}.gltf"))
            };
            let mesh = crate::import::load(&path)?;
            let model = after.upload(&mesh);
            for v in [&mut before, &mut after] {
                v.outdoor = outdoor;
                v.temporal_aa = false;
                v.screen_ambient_occlusion = false;
                v.show_grid = false;
            }
            let mut previous: [Vec<Vec3>; 2] = [vec![], vec![]];
            let mut spatial = [0f64; 2];
            let mut motion = [0f64; 2];
            let mut energy = [0f64; 3];
            let mut peaks = [0f32; 3];
            // At the baseline maximum compare all three paths at that exact
            // location and time. Sequence maxima alone can move between frames.
            let mut hotspot = [0f32; 3];
            let mut hot_index = (0,0,0);
            for i in 0..6 {
                let camera = OrbitCamera {
                    target: if name == "WaterBottle" {
                        Vec3::ZERO
                    } else if helmet {
                        Vec3::new(0., 0.562, 0.12)
                    } else {
                        Vec3::new(0.219, 0.235, 0.02)
                    },
                    distance: if helmet { 0.28 } else { 0.50 },
                    yaw: (i as f32 - 3.) * 0.013,
                    pitch: 0.,
                    roll: 0.,
                };
                before.msaa4 = false;
                frame(&mut before, &camera, &model, Mat4::IDENTITY, big, false)?;
                let reference = linear(&before, big, 4)?;
                for r in &reference {
                    peaks[2] = peaks[2].max(r.max_element());
                    energy[2] += f64::from(r.element_sum());
                }
                for (k, v) in [&mut before, &mut after].into_iter().enumerate() {
                    v.msaa4 = true;
                    let shot = frame(v, &camera, &model, Mat4::IDENTITY, size, false)?;
                    let mut error = linear(v, size, 1)?;
                    assert_eq!(error.len(), reference.len());
                    if matches!(baseline, HighlightBaseline::CentreMap) {
                        if k == 0 {
                            for (index, pixel) in error.iter().enumerate() {
                                for channel in 0..3 {
                                    if pixel[channel] > hotspot[0] {
                                        hotspot[0] = pixel[channel];
                                        hotspot[2] = reference[index][channel];
                                        hot_index = (i, index, channel);
                                    }
                                }
                            }
                        } else if hot_index.0 == i {
                            hotspot[1] = error[hot_index.1][hot_index.2];
                        }
                    }
                    for (e, r) in error.iter_mut().zip(&reference) {
                        peaks[k] = peaks[k].max(e.max_element());
                        energy[k] += f64::from(e.element_sum());
                        *e -= *r;
                        spatial[k] += f64::from(e.length_squared());
                    }
                    for (e, p) in error.iter().zip(&previous[k]) {
                        motion[k] += f64::from((*e - *p).length_squared());
                    }
                    previous[k] = error;
                    if k == 1 {
                        assert!(shot == frame(v, &camera, &model, Mat4::IDENTITY, size, true)?);
                    }
                    if let Some(dir) = std::env::var_os("RUST3D_GLASS_OUT") {
                        let path = Path::new(&dir).join(format!("{tag}-{name}-{outdoor}-{i}-{k}.png"));
                        image::codecs::png::PngEncoder::new(std::fs::File::create_new(path)?)
                            .write_image(&shot, size[0], size[1], image::ExtendedColorType::Rgba8)?;
                    }
                }
            }
            let n = f64::from(size[0] * size[1] * 3);
            let rgb = spatial.map(|x| (x / (6. * n)).sqrt());
            let delta = motion.map(|x| (x / (5. * n)).sqrt());
            eprintln!("{tag} {name} outdoor={outdoor}: RMS {rgb:?}, delta RMS {delta:?}, peaks {peaks:?}, mean {:?}", energy.map(|x| x / (6. * n)));
            assert!(rgb.iter().chain(&delta).all(|x| x.is_finite()));
            // Do not pass by simply suppressing illumination. Only demand
            // a large win on the known under-sampled polished surfaces.
            if matches!(baseline, HighlightBaseline::CentreMap) {
                eprintln!("Baseline hotspot (frame, pixel, channel): {hot_index:?} -> {hotspot:?}");
                assert!((energy[1] / energy[0] - 1.).abs() < 0.005);
                let limit = if helmet { 0.995 } else { 1.01 };
                if rgb[1] > limit * rgb[0] || delta[1] > limit * delta[0] {
                    failures.push(name);
                }
                if helmet {
                    assert!((hotspot[1] - hotspot[2]).abs() < (hotspot[0] - hotspot[2]).abs());
                }
                assert!((peaks[1] - peaks[2]).abs() <= (peaks[0] - peaks[2]).abs() + 0.01 * peaks[2]);
            } else if matches!(baseline, HighlightBaseline::NoMappedSlopes) {
                assert!((energy[1] / energy[0] - 1.).abs() < 0.01);
                let limit = if helmet { 0.995 } else { 1.01 };
                assert!(rgb[1] <= limit * rgb[0] && delta[1] <= limit * delta[0]);
                assert!((peaks[1] - peaks[2]).abs() <= (peaks[0] - peaks[2]).abs() + 0.01 * peaks[2]);
            } else if matches!(baseline, HighlightBaseline::FourSites | HighlightBaseline::FixedView) {
                assert!((energy[1] / energy[0] - 1.).abs() < 0.01);
                if !helmet && matches!(baseline, HighlightBaseline::FixedView) {
                    // Check the brightest channel before tone mapping. RMS
                    // alone can hide a small, severely overbright glint.
                    let old_error = (peaks[0] - peaks[2]).abs();
                    let new_error = (peaks[1] - peaks[2]).abs();
                    assert!(new_error <= (0.5 * old_error).max(0.01 * peaks[2]));
                }
                // Real textured metal is a non-regression control. The
                // polished glass chart should show an actual improvement.
                let limit = if helmet { 1.01 } else { 0.99 };
                assert!(rgb[1] <= limit * rgb[0] && delta[1] <= limit * delta[0]);
            } else if !helmet {
                assert!(rgb[1] < 0.9 * rgb[0] && delta[1] < 0.9 * delta[0]);
                assert!((energy[1] / energy[2] - 1.).abs() < 0.05);
            }
        }
        anyhow::ensure!(failures.is_empty(), "Spatial or motion regression: {failures:?}");
        Ok(())
    }

    #[test]
    #[ignore = "native 4x MSAA; set RUST3D_GLASS_FIXTURES to Adobe TransmissionTest folder"]
    fn glass_mask_motion_against_spatial_reference() -> Result<()> {
        // Compare in scene-linear RGB. The error in consecutive differences
        // discounts legitimate changes caused by camera movement.
        let root = std::env::var_os("RUST3D_GLASS_FIXTURES").context("missing fixtures")?;
        let state = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        eprintln!("Glass mask: {:?}", state.adapter.get_info());
        let mut v = Viewport::new_capture(&state);
        anyhow::ensure!(v.hardware_msaa_supported(), "4x MSAA required");
        v.show_grid = false;
        v.temporal_aa = false;
        v.screen_ambient_occlusion = false;
        let mesh = crate::import::load(&Path::new(&root).join("TransmissionTest.gltf"))?;
        assert!(mesh.materials.iter().any(|m| m.thin_transmission() > 0. && m.alpha_cutoff.is_some()));
        let model = v.upload(&mesh);
        let size = [288, 192];
        for outdoor in [false, true] {
            v.outdoor = outdoor;
            let mut previous: [Vec<Vec3>; 2] = [vec![], vec![]];
            let mut spatial = [0f64; 2];
            let mut motion = [0f64; 2];
            // The blue cutout is centred near (201, 96), radius ~48 px.
            // Stay inside the silhouette throughout the pan. Whole-frame
            // squared error also includes unrelated HDR specular highlights.
            let interior = |i: usize| {
                let x = (i % size[0] as usize) as i32 - 201;
                let y = (i / size[0] as usize) as i32 - 96;
                x*x + y*y <= 40*40
            };
            let mut mask = [0f64; 2];
            let mut mask_delta = [0f64; 2];
            for i in 0..6 {
                let cam = OrbitCamera {
                    target: Vec3::new(0.219, 0.235, 0.02),
                    distance: 0.50,
                    yaw: (i as f32 - 3.) * 0.013,
                    pitch: 0.,
                    roll: 0.,
                };
                v.msaa4 = false;
                let big = size.map(|n| 4 * n);
                frame(&mut v, &cam, &model, Mat4::IDENTITY, big, false)?;
                let reference = linear(&v, big, 4)?;
                for k in 0..2 {
                    v.msaa4 = k == 1;
                    let shot = frame(&mut v, &cam, &model, Mat4::IDENTITY, size, false)?;
                    let mut error = linear(&v, size, 1)?;
                    assert_eq!(error.len(), reference.len());
                    for (j, (e, r)) in error.iter_mut().zip(&reference).enumerate() {
                        *e -= *r;
                        spatial[k] += f64::from(e.length_squared());
                        if interior(j) {
                            mask[k] += f64::from(e.abs().element_sum());
                        }
                    }
                    for (j, (e, p)) in error.iter().zip(&previous[k]).enumerate() {
                        let d = *e - *p;
                        motion[k] += f64::from(d.length_squared());
                        if interior(j) {
                            mask_delta[k] += f64::from(d.abs().element_sum());
                        }
                    }
                    previous[k] = error;
                    if k == 1 {
                        assert!(shot == frame(&mut v, &cam, &model, Mat4::IDENTITY, size, true)?);
                        if i == 3 {
                            if let Some(dir) = std::env::var_os("RUST3D_GLASS_OUT") {
                                let path = Path::new(&dir).join(format!("mask-{outdoor}.png"));
                                use image::ImageEncoder;
                                image::codecs::png::PngEncoder::new(std::fs::File::create_new(path)?)
                                    .write_image(&shot, size[0], size[1], image::ExtendedColorType::Rgba8)?;
                            }
                        }
                    }
                }
            }
            let n = f64::from(size[0] * size[1] * 3);
            let rgb = spatial.map(|x| (x / (6. * n)).sqrt());
            let delta = motion.map(|x| (x / (5. * n)).sqrt());
            eprintln!("Mask outdoor={outdoor}, [1x, MSAA4] RMS {rgb:?}, delta RMS {delta:?}");
            let count = (0..previous[0].len()).filter(|&j| interior(j)).count() as f64 * 3.;
            let mae = mask.map(|x| x / (6. * count));
            let change = mask_delta.map(|x| x / (5. * count));
            eprintln!("Blue interior, [1x, MSAA4] MAE {mae:?}, delta MAE {change:?}");
            assert!(rgb.iter().chain(&delta).all(|x| x.is_finite()));
            // Also guard the whole frame. Previously the interior passed
            // while bright outdoor reflections were less stable at 4×.
            assert!(rgb[1] < rgb[0] && delta[1] < delta[0]);
            assert!(mae[1] < mae[0] && change[1] < change[0]);
        }
        Ok(())
    }
}
