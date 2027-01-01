use super::*;
use crate::{environment_probe::{Data, Resolved, Settings},project::{LightSettings, SceneActor}};
use anyhow::{Context, Result};
use std::path::Path;
use std::fs;

fn render_linear(view:&mut Viewport,cam:&OrbitCamera,size:[u32;2],actors:&[Instance<'_>]) -> Result<Vec<u8>> {
    view.render(size,cam,actors);
    let stride=(size[0]*8).div_ceil(256)*256;
    let buffer=view.state.device.create_buffer(&wgpu::BufferDescriptor {
        label:Some("environment HDR readback"),size:u64::from(stride)*u64::from(size[1]),
        usage:wgpu::BufferUsages::COPY_DST|wgpu::BufferUsages::MAP_READ,mapped_at_creation:false,
    });
    let mut cmd=view.state.device.create_command_encoder(&Default::default());
    cmd.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture:&view.target._hdr,mip_level:0,origin:wgpu::Origin3d::ZERO,aspect:wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer:&buffer,layout:wgpu::TexelCopyBufferLayout {offset:0,bytes_per_row:Some(stride),rows_per_image:Some(size[1])} },
        wgpu::Extent3d {width:size[0],height:size[1],depth_or_array_layers:1},
    );
    view.state.queue.submit([cmd.finish()]);
    let (send, recv)=std::sync::mpsc::channel();
    let slice=buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read,move |r| { let _=send.send(r); });
    let _=view.state.device.poll(wgpu::Maintain::Wait);
    recv.recv()??;
    let view=slice.get_mapped_range();
    let linear=view.chunks_exact(stride as usize).flat_map(|row|row[..size[0] as usize*8].iter().copied()).collect();
    drop(view);buffer.unmap();
    Ok(linear)
}

fn read_center(data:&[u8],size:[u32;2]) -> Vec3 {
    let index=(size[0]*(size[1]/2)+size[0]/2) as usize*8;
    // Convert IEEE half floats exactly for finite, nonnegative output.
    let half = |i| {
        let h=u16::from_le_bytes(data[i..i+2].try_into().unwrap());
        let e=(h >> 10) & 31; let m=(h&1023) as f32 / 1024.;
        if e==0 { m * 2f32.powi(-14) } else { (1.+m)*2f32.powi(e as i32 - 15) }
    };
    Vec3::new(half(index),half(index+2),half(index+4))
}

fn state() -> Result<egui_wgpu::RenderState> {
    let state=crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Environment probe adapter: {:?}",state.adapter.get_info());
    Ok(state)
}

#[test]
#[ignore = "requires a native render adapter"]
fn hdri_native_yaw_strength_and_original_clear() -> Result<()> {
    let dir=tempfile::tempdir()?;
    let mut project=crate::project::Project::open(dir.path())?;
    let path=dir.path().join("oriented.hdr");
    let w=128;
    let h=64;
    let swatch=(0..h).flat_map(|_| (0..w).map(|x| {
        let at=x as f32 / w as f32;
        // Map center (-Z) is warm, longitude +90 (+X) is green.
        image::Rgb(if (at-0.5).abs()<0.09 { [4.,0.125,0.05] }
                   else if (at-0.75).abs()<0.09 { [0.12,3.,0.08] }
                   else { [0.02,0.02,0.02] })
    })).collect::<Vec<_>>();
    image::codecs::hdr::HdrEncoder::new(fs::File::create(&path)?).encode(&swatch,w,h)?;
    let (mut settings,data)=crate::environment_probe::import(&project.root,&path)?;
    settings.background=true;
    project.sequence.environment=Some(settings.clone());
    project.save()?;
    let reopened=crate::project::Project::open_existing(&project.root)?;
    assert_eq!(reopened.sequence.environment.as_ref(),Some(&settings));
    assert_eq!(fs::read(settings.resolve(&reopened.root)?)?,fs::read(&path)?);

    let mut view=Viewport::new_capture(&state()?);
    view.show_grid=false;
    let cam=OrbitCamera { target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0., roll: 0., };
    let size=[64,64];
    let initial=render_linear(&mut view,&cam,size,&[])?;
    let mut input=Resolved {settings,data};
    view.set_environment(Some(&input));
    let a=read_center(&render_linear(&mut view,&cam,size,&[])?,size);
    assert!(a.x>3.8 && a.y<0.2,"marker should be warm, found {a:?}");
    input.settings.yaw_degrees=90.;
    view.set_environment(Some(&input));
    let b=read_center(&render_linear(&mut view,&cam,size,&[])?,size);
    assert!(b.x<0.2 && b.y>2.8,"yaw should point to green, found {b:?}");
    input.settings.strength=0.5;
    view.set_environment(Some(&input));
    let c=read_center(&render_linear(&mut view,&cam,size,&[])?,size);
    assert!(c.abs_diff_eq(b*0.5,0.005),"gain should be linear, found {c:?} vs {b:?}");
    eprintln!("HDRI center linear at 0Â°, 90Â°, then 0.5Ã—: {a:?}, {b:?}, {c:?}");
    // Exercise the same actor + capture path used by the movie renderer.
    let clear = render_linear(&mut view, &cam, size, &[])?;
    let cloud = SceneActor::VolumetricCloud(crate::project::CloudSettings {
        coverage: 0.85,
        opacity: 1.2,
        ..Default::default()
    });
    view.set_scene_effects([(&cloud, Mat4::IDENTITY)]);
    let cloudy = render_linear(&mut view, &cam, size, &[])?;
    let changed = |a: &[u8], b: &[u8]| {
        a.chunks_exact(8).zip(b.chunks_exact(8)).filter(|(x, y)| x != y).count()
    };
    assert!(changed(&clear, &cloudy) > 64, "HDRI hid the cloud layer");
    let lower = 48 * 64 * 8;
    assert_eq!(changed(&clear[lower..], &cloudy[lower..]), 0, "clouds behind ground");
    view.cloud_time = 4.;
    let moved = render_linear(&mut view, &cam, size, &[])?;
    assert!(changed(&cloudy, &moved) > 64, "wind did not move clouds");
    view.apply_editor_show_flags(true, false, true, 0, 0);
    assert_eq!(changed(&clear, &render_linear(&mut view, &cam, size, &[])?), 0);
    view.cloud_time = 0.;
    view.set_scene_effects(std::iter::empty());
    view.set_environment(None);
    assert_eq!(initial,render_linear(&mut view,&cam,size,&[])?);
    Ok(())
}

#[test]
#[ignore = "requires an explicitly supplied private GLB/HDRI calibration case and native adapter"]
fn matched_light_probe_native_fixture() -> Result<()> {
    let folder=std::env::var_os("RUST3D_CALIBRATION_CASE")
        .context("Set RUST3D_CALIBRATION_CASE to the prepared chart folder")?;
    let root=Path::new(&folder);
    let spec:serde_json::Value=serde_json::from_slice(&fs::read(root.join("spec.json"))?)?;
    let out=root.join("frames");fs::create_dir_all(&out)?;
    let size:[u32;2]=serde_json::from_value(spec["size"].clone())?;
    // Calibration manifests may deliberately specify a measured gain
    // conversion. Old fixtures stay at 1.0. Production defaults are untouched.
    let gain = spec["probe_intensity"].as_f64().unwrap_or(1.) as f32;
    anyhow::ensure!(gain > 0. && gain.is_finite() && gain <= 64., "Invalid test HDRI gain");
    let eye:[f32;3]=serde_json::from_value(spec["eye"].clone())?;
    let ray:[f32;3]=serde_json::from_value(spec["ray"].clone())?;
    assert_eq!(eye[..2],[0.,0.]);
    let cam=OrbitCamera {target:Vec3::ZERO,distance:eye[2],yaw:0.,pitch:0., roll: 0.,};
    let state=state()?;
    let mut view=Viewport::new_capture(&state);
    view.show_grid=false;
    view.fov_deg=spec["vfov"].as_f64().unwrap() as f32;
    let chart=crate::import::load(&root.join("Chart.glb"))?;
    let mesh=view.upload(&chart);
    let actors=[Instance {mesh:&mesh,transform:Mat4::IDENTITY,selected:false}];
    let rot=Mat4::from_quat(glam::Quat::from_rotation_arc(-Vec3::Z,Vec3::from(ray).normalize()));
    let model=spec["sha256"].clone();
    let marker=Data::load(&root.join("Marker.hdr"))?;
    let panorama=Data::load(&root.join("StudioLighting.hdr"))?;
    let resolve=|file:&str,data:&std::sync::Arc<Data>,yaw| Resolved {
        settings:Settings {asset:file.to_owned(),label:file.to_owned(),strength:gain,yaw_degrees:yaw,background:false},
        data:data.clone(),
    };
    let mut passes=Vec::new();
    for pass in spec["passes"].as_array().unwrap() {
        let name=pass.as_str().unwrap();
        let mode=match name {"BaseColor"=>ViewMode::BaseColor,"Roughness"=>ViewMode::Roughness,_=>ViewMode::Lit};
        let power=spec["powers"][name].as_f64().unwrap_or(0.) as f32;
        let sun=SceneActor::DirectionalLight(LightSettings {
            intensity:power,color:[1.;3],range:10.,cone_deg:45.,width:5.,height:3.,
            atmosphere_sun:false,live_shadows:Some(false),shadow_source_size:None,
            contact_shadow_length:None,temperature_kelvin:None,spot_inner_cone_deg: None, inverse_square_falloff:false,
        });
        let env=match name {
            "MarkerZero"=>Some(resolve("Marker.hdr",&marker,0.)),
            "MarkerRight"=>Some(resolve("Marker.hdr",&marker,90.)),
            "StudioZero"=>Some(resolve("StudioLighting.hdr",&panorama,0.)),
            "StudioRight"=>Some(resolve("StudioLighting.hdr",&panorama,90.)),
            _=>None,
        };
        view.set_scene_effects([(&sun,rot)]);
        view.set_environment(env.as_ref());
        view.set_view_mode(mode);
        let data=render_linear(&mut view,&cam,size,&actors)?;
        fs::write(out.join(format!("Rust3D-{name}.f16")),data)?;
        passes.push(name);
        eprintln!("Wrote {name} on {:?}",state.adapter.get_info().backend);
    }
    fs::write(out.join("Rust3D.json"),serde_json::to_vec_pretty(&serde_json::json!({
        "adapter":format!("{:?}",state.adapter.get_info()),"mesh":model,"width":size[0],"height":size[1],
        "version":fs::read_to_string(root.join("revision.txt"))?,"camera":eye,"vfov":view.fov_deg,
        "ray":ray,"exposure_ev":0.,"atmosphere":false,"powers":spec["powers"],"passes":passes,
        "probe_sha256":spec["probe_sha256"],"probe_intensity":gain,"mesh_triangles":chart.vertices.len()/3,
    }))?)?;
    Ok(())
}

#[test]
#[ignore = "native Vulkan white furnace in HDRI and bounded room probe paths"]
fn environment_multiscatter_white_furnace_and_tinted_energy() -> Result<()> {
    use crate::mesh::{Mesh, Primitive, TexCoords, Vertex};
    use crate::room_light::{cube::Cube, Bounds, Probe, ProbeSet, EDGE};
    use std::sync::Arc;
    let state = state()?;
    let size = [96, 96];
    let shader = include_str!("shaders/viewport.wgsl");
    let legacy = shader.replace("const MULTI_SCATTER_IBL: bool = true;",
        "const MULTI_SCATTER_IBL: bool = false;");
    assert_ne!(legacy, shader);
    let mut before = Viewport::capture_with_shader(&state, &legacy);
    let mut after = Viewport::new_capture(&state);
    for view in [&mut before, &mut after] {
        view.show_grid = false;
        view.outdoor = false;
        view.msaa4 = true;
        view.temporal_aa = false;
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("furnace.hdr");
    image::codecs::hdr::HdrEncoder::new(fs::File::create(&path)?)
        .encode(&vec![image::Rgb([1., 1., 1.]); 32*16], 32, 16)?;
    let mut env = Resolved {
        settings: Settings { asset:"furnace.hdr".into(),label:"White furnace".into(),
            strength:1.,yaw_degrees:0.,background:false },
        data: Data::load(&path)?,
    };
    let cube = Cube::capture(EDGE, |_| Vec3::ONE);
    let room = Arc::new(ProbeSet { probes: vec![Probe {
        bounds: Bounds { centre:Vec3::ZERO,half:Vec3::splat(5.) },
        sh: cube.diffuse(), spatial: None, sample_origins: None, visibility: None,
        reflection_depth: false, mips: cube.mips(),
    }] });
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
    let mut clean = crate::import::load(&path)?.materials.remove(0);
    clean.base_color_texture = None;
    clean.metal_rough_texture = None;
    clean.normal_texture = None;
    clean.emissive_texture = None;
    clean.occlusion_texture = None;
    clean.emissive = [0.; 3];
    clean.clearcoat = [0.; 2];
    clean.alpha_cutoff = None;
    clean.alpha_blend = false;
    clean.unlit = false;
    let card = |metal: f32, roughness: f32, color: [f32;3]| {
        let mut material = clean.clone();
        material.metallic = metal;
        material.roughness = roughness;
        material.base_color = [color[0],color[1],color[2],1.];
        Mesh {
            vertices: [[-1.,-1.,0.],[1.,-1.,0.],[1.,1.,0.],[-1.,-1.,0.],[1.,1.,0.],[-1.,1.,0.]]
                .map(|position| Vertex{position,normal:[0.,0.,1.],color:[1.;3]}).into(),
            uvs: vec![TexCoords::default();6],
            primitives: vec![Primitive{first:0,count:6,material:0}],
            materials: vec![material],
            ..Default::default()
        }
    };
    let cam = |yaw: f32| OrbitCamera {target:Vec3::ZERO,distance:4.,yaw,pitch:0.,roll:0.};
    let sample = |view: &mut Viewport, mesh: &GpuMesh, yaw: f32| -> Result<Vec3> {
        let instance = Instance { mesh, transform:Mat4::IDENTITY, selected:false };
        view.render(size, &cam(yaw), &[instance]);
        let mut rgba=Vec::new();
        view.read_linear_rgba(size,&mut None,&mut rgba)?;
        Ok(read_center(&rgba,size))
    };
    let mut min_legacy = 1_f32;
    let mut max_error = 0_f32;
    let mut max_source_difference = 0_f32;
    let mut max_tint = 0_f32;
    let mut count = 0;
    for rough in [0.08,0.25,0.50,0.75,1.0] {
        for (metal,color) in [(1.,[1.;3]),(1.,[0.8,0.4,0.15]),(0.,[1.;3])] {
            let mat = card(metal, rough, color);
            let old_mesh = before.upload(&mat);
            let mesh = after.upload(&mat);
            for yaw in [0.,0.9,1.3] {
                env.settings.strength = 1.;
                before.set_environment(Some(&env));
                after.set_room_lighting(None);
                after.set_environment(Some(&env));
                let old = sample(&mut before,&old_mesh,yaw)?;
                let hdr = sample(&mut after,&mesh,yaw)?;
                after.set_environment(None);
                after.set_room_lighting(Some(room.clone()));
                let local = sample(&mut after,&mesh,yaw)?;
                env.settings.strength=0.;
                after.set_environment(Some(&env));
                let with_dark_hdri = sample(&mut after,&mesh,yaw)?;
                assert!(local.abs_diff_eq(with_dark_hdri,0.002),
                    "room specular changed when unrelated HDRI was enabled: {local:?} vs {with_dark_hdri:?}");
                max_source_difference=max_source_difference.max((hdr-local).abs().max_element());
                if color == [1.;3] {
                    max_error=max_error.max((hdr-Vec3::ONE).abs().max_element())
                        .max((local-Vec3::ONE).abs().max_element());
                    if metal == 1. { min_legacy=min_legacy.min(old.min_element()); }
                } else {
                    assert!(hdr.x>hdr.y && hdr.y>hdr.z && hdr.min_element()>0.,
                        "tinted conductor lost absorption/order: {hdr:?}");
                    max_tint=max_tint.max(hdr.max_element()).max(local.max_element());
                }
                if yaw==0. && metal==1. && color==[1.;3] {
                    eprintln!("Furnace roughness {rough}: single {old:?}, HDRI {hdr:?}, room {local:?}");
                }
                count+=1;
            }
        }
    }
    eprintln!("Furnace {count} cases: legacy white minimum {min_legacy:.6}, compensated white max error {max_error:.6}, source discrepancy {max_source_difference:.6}, max tinted channel {max_tint:.6}");
    assert!(min_legacy<0.5,"test must exercise the historical rough-metal energy loss");
    assert!(max_error<0.01,"white conductor/dielectric must preserve incident energy");
    assert!(max_source_difference<0.01,"uniform room and HDRI sources must agree");
    assert!(max_tint<1.0,"tinted metal must still absorb energy");
    Ok(())
}

#[test]
#[ignore = "native GPU: set RUST3D_BACKDROP_HDR to a 1K or larger Radiance panorama"]
fn hdri_background_detail_and_lighting_parity() -> Result<()> {
    let file = std::env::var_os("RUST3D_BACKDROP_HDR").context("set RUST3D_BACKDROP_HDR")?;
    let data = Data::load(Path::new(&file))?;
    let old = data.without_backdrop();
    let mut view = Viewport::new_capture(&state()?);
    view.show_grid = false;
    view.screen_ambient_occlusion = false;
    view.fov_deg = 60.;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
    let mesh = view.upload(&crate::import::load(&path)?);
    let actors = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0. };
    let mut input = Resolved {
        data: old.clone(),
        settings: Settings {
            asset: "probe.hdr".into(), label: "Test".into(), background: false,
            yaw_degrees: 0., strength: 1.,
        },
    };
    for yaw in [0., 90., 180., 270.] {
        input.settings.yaw_degrees = yaw;
        let mut images = Vec::new();
        for source in [&old, &data] {
            input.data = source.clone();
            input.settings.background = false;
            view.set_environment(Some(&input));
            let lit = render_linear(&mut view, &camera, [128, 96], &actors)?;
            input.settings.background = true;
            view.set_environment(Some(&input));
            let sky = render_linear(&mut view, &camera, [320, 180], &[])?;
            if let Some(dir) = std::env::var_os("RUST3D_BACKDROP_OUT") {
                let name = format!("sky-{}-{yaw}.rgba16f", images.len());
                fs::write(Path::new(&dir).join(name), &sky)?;
            }
            images.push((lit, sky));
        }
        let changed = images[0].0.iter().zip(&images[1].0).filter(|(a,b)| a != b).count();
        eprintln!("yaw={yaw}: {changed} changed lighting bytes");
        assert_eq!(changed, 0);
        assert_ne!(images[0].1, images[1].1, "expected detail in input panorama");
    }
    Ok(())
}

#[test]
#[ignore = "native linear HDR thin glass coverage, tint and reflection checks"]
fn transmission_thin_pane_linear_energy() -> Result<()> {
    use crate::mesh::{Mesh, Primitive, TexCoords, Vertex};
    let gpu = state()?;
    let mut view = Viewport::new_capture(&gpu);
    view.show_grid = false;
    view.outdoor = false;
    view.temporal_aa = false;
    view.screen_ambient_occlusion = false;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb");
    let mut clean = crate::import::load(&path)?.materials.remove(0);
    clean.base_color_texture = None;
    clean.metal_rough_texture = None;
    clean.normal_texture = None;
    clean.emissive_texture = None;
    clean.occlusion_texture = None;
    clean.emissive = [0.; 3];
    clean.clearcoat = [0.; 2];
    clean.alpha_cutoff = None;
    clean.alpha_blend = false;
    clean.unlit = false;
    clean.metallic = 0.;
    clean.roughness = 0.18;
    clean.base_color = [1.; 4];
    let card = |mat| Mesh {
        vertices: [[-2.,-2.,0.],[2.,-2.,0.],[2.,2.,0.],[-2.,-2.,0.],[2.,2.,0.],[-2.,2.,0.]]
            .map(|position| Vertex{position,normal:[0.,0.,1.],color:[1.;3]}).into(),
        uvs: vec![TexCoords::default();6],
        primitives: vec![Primitive{first:0,count:6,material:0}],
        materials: vec![mat],
        ..Default::default()
    };
    let back = [0., 1.].map(|gray| {
        let mut m = clean.clone();
        m.unlit = true;
        m.base_color = [gray, gray, gray, 1.];
        view.upload(&card(m))
    });
    let cam = OrbitCamera { target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0. };
    let size = [64,64];
    let draw = |v: &mut Viewport, mat| -> Result<(Vec3, Vec3)> {
        let mut mesh = card(mat);
        for uv in &mut mesh.uvs {
            // Other roles sample texel zero. Tiling x2 selects the middle
            // texel for transmission only.
            uv.transmission = [0.25, 0.5];
        }
        let glass = v.upload(&mesh);
        let mut result = [Vec3::ZERO; 2];
        for (mesh, pixel) in back.iter().zip(&mut result) {
            let actors = [
                Instance {mesh:&glass, transform:Mat4::IDENTITY, selected:false},
                Instance {mesh, transform:Mat4::from_translation(-Vec3::Z), selected:false},
            ];
            *pixel = read_center(&render_linear(v,&cam,size,&actors)?,size);
        }
        Ok((result[0], result[1] - result[0]))
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("white.hdr");
    image::codecs::hdr::HdrEncoder::new(fs::File::create(&path)?)
        .encode(&vec![image::Rgb([1., 1., 1.]); 32*16], 32, 16)?;
    let env = Resolved {
        settings: Settings { asset:"white.hdr".into(),label:"White".into(),
            strength:1.,yaw_degrees:0.,background:false },
        data: Data::load(&path)?,
    };
    for msaa in [false,true] {
        view.msaa4 = msaa;
        view.set_environment(Some(&env));
        let mut pane = clean.clone();
        pane.transmission = 1.;
        pane.base_color[3] = 0.; // OPAQUE means full surface coverage even here.
        let (reflection, pass) = draw(&mut view,pane.clone())?;
        eprintln!("MSAA {msaa} reflection {reflection:?}, straight-through {pass:?}");
        assert!(reflection.abs_diff_eq(Vec3::splat(0.04),0.003));
        assert!(pass.abs_diff_eq(Vec3::splat(0.96),0.003));
        pane.base_color = [1.,0.5,0.25,0.5];
        let (highlight, tint) = draw(&mut view,pane.clone())?;
        assert!(highlight.abs_diff_eq(reflection,0.001));
        assert!(tint.abs_diff_eq(Vec3::new(0.96,0.48,0.24),0.003),"{tint:?}");
        let mut mapped = pane.clone();
        mapped.transmission = 0.625;
        mapped.uv_tiling = [2., 1.];
        for red in [0, 128, 255] {
            use crate::mesh::{ImportedImage, TextureMap, Wrap};
            mapped.transmission_texture = Some(TextureMap {
                image: std::sync::Arc::new(ImportedImage {
                    name: "linear transmission".into(), width: 3, height: 1,
                    rgba: vec![255,0,0,255, red,255,0,0, 0,0,255,255],
                }),
                tex_coord: 0, uv_transform: glam::Affine2::IDENTITY,
                wrap_u: Wrap::Clamp, wrap_v: Wrap::Clamp, min_linear: false,
                mag_linear: false, mip_linear: None,
            });
            let factor = 0.625 * f32::from(red) / 255.;
            let mut scalar = pane.clone();
            scalar.transmission = factor;
            for blend in [false,true] {
                mapped.alpha_blend = blend;
                scalar.alpha_blend = blend;
                let (surface, transmitted) = draw(&mut view, mapped.clone())?;
                let reference = draw(&mut view, scalar.clone())?;
                let expected = if blend { (Vec3::ONE + tint*factor)*0.5 } else { tint*factor };
                eprintln!("4x={msaa}, alpha={blend}, R={red}: {transmitted:?}");
                assert!(surface.abs_diff_eq(reference.0,0.003), "diffuse mismatch {surface:?} {reference:?}");
                assert!(transmitted.abs_diff_eq(expected,0.003));
                assert!(transmitted.abs_diff_eq(reference.1,0.003));
            }
        }
        pane.alpha_blend = true;
        let (half, blend) = draw(&mut view,pane.clone())?;
        assert!(half.abs_diff_eq(reflection*0.5,0.001));
        assert!(blend.abs_diff_eq(Vec3::ONE*0.5+tint*0.5,0.003),"{blend:?}");
        pane.alpha_blend = false;
        pane.alpha_cutoff = Some(0.7);
        let (mask, open) = draw(&mut view,pane.clone())?;
        assert_eq!(mask,Vec3::ZERO);
        assert_eq!(open,Vec3::ONE);
        pane.alpha_cutoff = None;
        pane.metallic = 1.;
        assert_eq!(draw(&mut view,pane.clone())?.1,Vec3::ZERO);
        pane.metallic = 0.;
        pane.transmission = 0.;
        assert_eq!(draw(&mut view,pane.clone())?.1,Vec3::ZERO);
        view.set_environment(None);
        pane.transmission = 0.5;
        assert!(draw(&mut view,pane)?.1.abs_diff_eq(tint*0.5,0.003));
        // Split black/white step edge behind the pane. Measure the two
        // center pixels in linear HDR before any film or sharpening pass.
        let edge = |v: &mut Viewport, glass: &GpuMesh, foreground: bool| -> Result<[f32; 2]> {
            let actors = [
                Instance {mesh: glass, transform:Mat4::IDENTITY, selected:false},
                Instance {mesh:&back[0], transform:Mat4::from_translation(-Vec3::Z), selected:false},
                Instance {mesh:&back[1], transform:Mat4::from_translation(
                    Vec3::new(2., 0., if foreground {0.5} else {-0.5})), selected:false},
            ];
            let hdr = render_linear(v, &cam, size, &actors)?;
            let i = (32 * 64 + 31) * 8;
            let left = read_center(&hdr[i..], [1, 1]);
            let right = read_center(&hdr, size);
            Ok([left.x, right.x])
        };
        let mut pane = clean.clone();
        pane.transmission = 1.;
        pane.roughness = 0.;
        let clear = view.upload(&card(pane.clone()));
        let mut previous = 2.;
        for r in [0., 0.45, 0.95] {
            pane.roughness = r;
            let glass = view.upload(&card(pane.clone()));
            let [a,b] = edge(&mut view, &glass, false)?;
            eprintln!("4x={msaa} roughness={r} step edge {a:.4}/{b:.4} contrast={:.4}",b-a);
            assert!(b-a < previous - 0.05 && b > a);
            previous = b-a;
            if r == 0. { assert!(b-a > 0.94); }
            if r == 0.95 {
                assert!(b-a < 0.4);
                let [near,white] = edge(&mut view,&glass,true)?;
                assert!(near < 0.09 && white > 0.97, "foreground bleed {near}/{white}");
                let look = [(0, crate::actor_classes::Surface::from_material(&pane))].into();
                let variant = view.class_variant(&clear, &look);
                assert_eq!(edge(&mut view,&variant,false)?, [a,b]);
            }
        }
        if msaa {
            use crate::mesh::{ImportedImage, TextureMap, Wrap};
            assert!(view.multisampled_target.is_some());
            // Move the cutout, not the backdrop or the specular highlight.
            // With a 90 degree FOV the right centre pixel spans x=[0,1/8].
            view.fov_deg = 90.;
            pane.alpha_cutoff = Some(0.5);
            pane.base_color = [0.55, 0.75, 1., 1.];
            pane.base_color_texture = Some(TextureMap {
                image: std::sync::Arc::new(ImportedImage {
                    name: "mask step".into(), width: 2, height: 1,
                    rgba: vec![255,255,255,0, 255,255,255,255],
                }),
                tex_coord: 0, uv_transform: glam::Affine2::IDENTITY,
                wrap_u: Wrap::Clamp, wrap_v: Wrap::Clamp,
                min_linear: true, mag_linear: true, mip_linear: None,
            });
            for roughness in [0., 0.95] {
                pane.roughness = roughness;
                let mut red = [0.; 5];
                for (step, value) in red.iter_mut().enumerate() {
                    let mut masked = card(pane.clone());
                    let boundary = (4 - step) as f32 / 32.;
                    for (uv, vertex) in masked.uvs.iter_mut().zip(&masked.vertices) {
                        uv.base = [0.5 + (vertex.position[0] - boundary) * 0.25, 0.5];
                    }
                    let gpu = view.upload(&masked);
                    *value = edge(&mut view, &gpu, false)?[1];
                }
                eprintln!("Glass mask roughness={roughness}, red={red:?}");
                assert!(red[0] > 0.99 && red[0] - red[4] > 0.3);
                for (step, value) in red.iter().enumerate() {
                    let expected = red[0] + (red[4] - red[0]) * step as f32 / 4.;
                    assert!((value - expected).abs() < 0.005, "{red:?}");
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "native GPU: supply Khronos FlightHelmet and TransmissionTest glTF folders"]
fn transmission_imported_scene_check() -> Result<()> {
    use image::ImageEncoder;
    let folder = std::env::var_os("RUST3D_GLASS_FIXTURES").context("set RUST3D_GLASS_FIXTURES")?;
    let root = Path::new(&folder);
    let mut view = Viewport::new_capture(&state()?);
    view.show_grid = false;
    view.temporal_aa = false;
    view.screen_ambient_occlusion = false;
    let size = [480,320];
    for name in ["FlightHelmet","TransmissionTest"] {
        let path = root.join(format!("{name}.gltf"));
        let mut source = crate::import::load(&path)?;
        let count = source.materials.iter().filter(|m| m.thin_transmission()>0.).count();
        assert!(count>0);
        let (lo,hi) = source.bounds().context("bounds")?;
        let span = hi-lo;
        let cam = OrbitCamera { target:(lo+hi)*0.5, distance:span.y.max(span.x/1.5)*1.55 + span.z*0.42,
            yaw:0.,pitch:0.,roll:0. };
        let glass = view.upload(&source);
        if name == "TransmissionTest" {
            // Previous fallback dropped transmission on texture-driven slots only.
            let mut old = source.clone();
            let mut mapped = 0;
            for m in &mut old.materials {
                if m.transmission_texture.take().is_some() {
                    m.transmission = 0.;
                    mapped += 1;
                }
            }
            assert_eq!(mapped, 6);
            let legacy = view.upload(&old);
            let close = OrbitCamera { target:Vec3::new(0.219, 0.235, 0.02), distance:0.50, ..cam };
            for outdoor in [false, true] {
                view.outdoor = outdoor;
                for msaa in [false,true] {
                    view.msaa4 = msaa;
                    let mut frame = |mesh: &GpuMesh, movie: bool| -> Result<Vec<u8>> {
                        let actors = [Instance { mesh, transform:Mat4::IDENTITY, selected:false }];
                        if movie { view.render_movie_sample(size,&close,&actors,None); }
                        else { view.render(size,&close,&actors); }
                        let mut pixels = vec![];
                        view.read_rgba(size,&mut None,&mut pixels)?;
                        Ok(pixels)
                    };
                    let a = frame(&legacy,false)?;
                    let b = frame(&glass,false)?;
                    assert!(frame(&glass,true)? == b);
                    assert!(frame(&legacy,false)? == a);
                    let mut changed = [0usize;2];
                    for (i,(x,y)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
                        if (0..3).any(|c| x[c].abs_diff(y[c])>=3) {
                            changed[usize::from(i % 480 >= 240)] += 1;
                        }
                    }
                    eprintln!("Map close-up outdoor={outdoor} 4x={msaa}: {changed:?}");
                    assert!(changed.iter().all(|&n| n>100));
                    if msaa {
                        if let Some(out) = std::env::var_os("RUST3D_GLASS_OUT") {
                            for (suffix,bytes) in [("off",a),("on",b)] {
                                let path = Path::new(&out).join(format!("mapped-{outdoor}-{suffix}.png"));
                                image::codecs::png::PngEncoder::new(fs::File::create_new(path)?)
                                    .write_image(&bytes,size[0],size[1],image::ExtendedColorType::Rgba8)?;
                            }
                        }
                    }
                }
            }
        }
        for m in &mut source.materials { m.transmission = 0.; }
        let before = view.upload(&source);
        view.outdoor = name == "FlightHelmet";
        for msaa in [false,true] {
            view.msaa4 = msaa;
            for angle in [0,1,2,3] {
                let mut cam = cam;
                cam.yaw = (angle as f32 - 1.)*0.12;
                // Fixed close-ups in source coordinates: lenses and the first
                // two columns of Adobe's material chart, without altering assets.
                if angle == 3 {
                    cam.yaw = 0.;
                    if name == "FlightHelmet" {
                        cam.target = Vec3::new(0., 0.562, 0.12);
                        cam.distance = 0.28;
                    } else {
                        cam.target = Vec3::new(-0.25, 0.23, 0.);
                        cam.distance = 0.50;
                    }
                }
                let mut capture = |mesh: &GpuMesh| -> Result<Vec<u8>> {
                    let actors = [Instance{mesh,transform:Mat4::IDENTITY,selected:false}];
                    view.render(size,&cam,&actors);
                    let mut frame=vec![];
                    view.read_rgba(size,&mut None,&mut frame)?;
                    Ok(frame)
                };
                let a = capture(&before)?;
                let b = capture(&glass)?;
                assert!(a==capture(&before)?,"glass state leaked to another draw");
                let change = a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x,y)|
                    (0..3).any(|i|x[i].abs_diff(y[i])>=3)).count();
                eprintln!("{name} {count} materials, msaa={msaa} angle={angle}: {change} changed pixels");
                assert!(change > 100 && change < (size[0]*size[1]) as usize/2);
                let actors = [Instance { mesh:&glass,transform:Mat4::IDENTITY,selected:false }];
                view.render_movie_sample(size,&cam,&actors,None);
                let mut movie = vec![];
                view.read_rgba(size,&mut None,&mut movie)?;
                assert!(movie == b, "movie and preview diverged for {name} at {angle}");
                if msaa && angle==3 {
                    if let Some(out) = std::env::var_os("RUST3D_GLASS_OUT") {
                        for (suffix,data) in [("off",a),("on",b)] {
                            let path = Path::new(&out).join(format!("{name}-{suffix}.png"));
                            image::codecs::png::PngEncoder::new(fs::File::create_new(path)?)
                                .write_image(&data,size[0],size[1],image::ExtendedColorType::Rgba8)?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
