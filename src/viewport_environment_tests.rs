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
