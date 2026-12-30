//! Reproducible native capture for a shared glTF scene and sampled camera path.
//! The asset and reference are deliberately external inputs, not embedded in the benchmark.
use super::*;
use crate::project::{LightSettings, SceneActor};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{fs, path::PathBuf, time::Instant};

#[derive(Deserialize)]
struct Frame {
    eye: Vec3,
    target: Vec3,
    up: Vec3,
    fov_y_deg: f32,
}

#[derive(Deserialize)]
struct Spot {
    position: Vec3,
    target: Vec3,
    color: [f32; 3],
    cone_deg: f32,
    #[serde(default)]
    spot_inner_cone_deg: Option<f32>,
    radius_m: f32,
    watts: f32,
}

#[derive(Deserialize)]
struct RoomBake {
    centre: Vec3,
    half: Vec3,
    #[serde(default)]
    sky_strength: f32,
    #[serde(default)]
    spatial_diffuse: bool,
    geometry_aware: Option<bool>,
    #[serde(default)]
    prior_spatial: bool,
    #[serde(default)]
    disable_probe_visibility: bool,
    #[serde(default)]
    extended_bounces: bool,
    #[serde(default)]
    reflection_depth: bool,
    #[serde(default)]
    high_detail_reflections: bool,
}

#[derive(Deserialize)]
struct Match {
    width: u32,
    height: u32,
    fps: f32,
    near_clip: f32,
    far_clip: f32,
    frames: Vec<Frame>,
    light: Spot,
    world_strength: Option<f32>,
    room_bake: Option<RoomBake>,
    #[serde(default)]
    isolate_lighting: bool,
    #[serde(default)]
    compare_visibility: bool,
    #[serde(default)]
    compare_spot_filter: bool,
    #[serde(default)]
    compare_soft_blockers: bool,
    #[serde(default)]
    compare_extended_bounces: bool,
    #[serde(default)]
    compare_reflection_depth: bool,
    #[serde(default)]
    compare_screen_space: bool,
    expect_ssr: Option<bool>,
    #[serde(default)]
    compare_moving_taa: bool,
    #[serde(default)]
    compare_rigid_taa: bool,
    #[serde(default)]
    compare_deformed_taa: bool,
    #[serde(default)]
    compare_shadow_taa: bool,
}

fn sample_camera(frame: &Frame) -> Result<OrbitCamera> {
    let delta = frame.eye - frame.target;
    let distance = delta.length();
    ensure!(frame.eye.is_finite() && frame.target.is_finite() && frame.up.is_finite()
        && distance > 0.001 && (5. ..=110.).contains(&frame.fov_y_deg), "Invalid camera path sample");
    let back = delta / distance;
    let yaw = back.x.atan2(back.z);
    let pitch = back.y.clamp(-1., 1.).asin();
    let (sy, cy) = yaw.sin_cos();
    let level_right = Vec3::new(cy, 0., -sy);
    let level_up = back.cross(level_right);
    let up = (frame.up - back * frame.up.dot(back)).try_normalize()
        .context("Camera up is parallel to the viewing axis")?;
    let roll = (-up.dot(level_right)).atan2(up.dot(level_up));
    Ok(OrbitCamera { target: frame.target, distance, yaw, pitch, roll })
}

#[test]
fn matched_camera_preserves_optical_origin_and_local_up() -> Result<()> {
    let frame = Frame { eye: Vec3::new(2., 1.5, -4.), target: Vec3::new(-1., 1., 2.),
        up: Vec3::new(0.4, 1., 0.1), fov_y_deg: 43. };
    let camera = sample_camera(&frame)?;
    let (right, up, back) = camera.perspective_axes();
    assert!(camera.eye().distance(frame.eye) < 0.0001);
    assert!(back.distance((frame.eye - frame.target).normalize()) < 0.0001);
    assert!(up.distance((frame.up - back * frame.up.dot(back)).normalize()) < 0.0001);
    assert!(right.cross(up).distance(back) < 0.0001);
    Ok(())
}

#[test]
#[ignore = "needs a shared Classroom GLB/JSON and native GPU; writes matched linear frames"]
fn native_classroom_motion_capture() -> Result<()> {
    let folder = |name| std::env::var_os(name).map(PathBuf::from)
        .with_context(|| format!("Set {name} for the matched camera benchmark"));
    let glb = folder("RUST3D_CLASSROOM_GLB")?;
    let path = folder("RUST3D_CLASSROOM_MATCH")?;
    let output = folder("RUST3D_CLASSROOM_OUT")?;
    let setup: Match = serde_json::from_slice(&fs::read(path)?)?;
    ensure!((64..=1920).contains(&setup.width) && (64..=1080).contains(&setup.height)
        && (1. ..=60.).contains(&setup.fps) && (0.001..=10.).contains(&setup.near_clip)
        && setup.far_clip > setup.near_clip && setup.far_clip <= 3000.
        && (2..=120).contains(&setup.frames.len()), "Invalid render settings");
    ensure!(setup.light.position.is_finite() && setup.light.target.is_finite()
        && setup.light.color.iter().all(|c| (0. ..=4.).contains(c))
        && (1. ..=89.).contains(&setup.light.cone_deg)
        && setup.light.spot_inner_cone_deg.is_none_or(|inner| (0. ..=setup.light.cone_deg).contains(&inner))
        && (0. ..=1.).contains(&setup.light.radius_m)
        && (0. ..=50000.).contains(&setup.light.watts), "Invalid spot settings");
    let frames = setup.frames.iter().map(sample_camera).collect::<Result<Vec<_>>>()?;
    fs::create_dir_all(&output)?;
    let state = tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Classroom motion adapter: {:?}", state.adapter.get_info());
    let model = crate::import::load(&glb)?;
    let bounds = model.bounds().context("Shared GLB must have rendered vertices")?;
    eprintln!("Shared Classroom mesh: {} triangles, {} materials, bounds {:?}",
        model.vertices.len() / 3, model.materials.len(), bounds);
    for warning in &model.warnings { eprintln!("GLB: {warning}"); }

    let mut viewport = if setup.compare_moving_taa || setup.compare_rigid_taa || setup.compare_deformed_taa || setup.compare_shadow_taa {Viewport::new(&state)}else{Viewport::new_capture(&state)};
    viewport.show_grid = false;
    viewport.outdoor = false;
    viewport.screen_ambient_occlusion = false;
    viewport.msaa4 = true;
    viewport.temporal_aa = false;
    viewport.display_grade = DisplayGrade::default();
    viewport.near_clip = Some(setup.near_clip);
    viewport.far_clip = Some(setup.far_clip);
    let light_settings = LightSettings {
        intensity: setup.light.watts / (4. * std::f32::consts::PI),
        range: 30.,
        color: setup.light.color,
        cone_deg: setup.light.cone_deg,
        width: 1., height: 1., atmosphere_sun: false, live_shadows: Some(true),
        shadow_source_size: Some(setup.light.radius_m), contact_shadow_length: None,
        temperature_kelvin: None, spot_inner_cone_deg: setup.light.spot_inner_cone_deg, inverse_square_falloff: true,
    };
    let spot = SceneActor::SpotLight(light_settings);
    let forward = (setup.light.target - setup.light.position).try_normalize().context("Spot needs orientation")?;
    let pose = Mat4::from_rotation_translation(glam::Quat::from_rotation_arc(-Vec3::Z, forward),
        setup.light.position);
    let sky = SceneActor::SkyLight(LightSettings {
        intensity: setup.world_strength.unwrap_or(0.16).clamp(0., 2.),
        color: [1.; 3],
        spot_inner_cone_deg: None,
        ..light_settings
    });
    let mut legacy_transport = None;
    let probes = if let Some(room) = &setup.room_bake {
        use crate::room_light::{bake_spatial_comparison, Bounds, Light, MeshInput};
        let start = Instant::now();
        let (mut probes, audit) = bake_spatial_comparison(
            &[Bounds { centre: room.centre, half: room.half }],
            &[MeshInput { mesh: &model, world: Mat4::IDENTITY, tint: Vec3::ONE }],
            &[Light::from_actor(spot, pose).context("Expected a bakeable spotlight")?],
            &[Vec3::splat(room.sky_strength)],
            &[room.spatial_diffuse],
            room.geometry_aware.unwrap_or(true),
            room.prior_spatial, &[room.extended_bounces], &[room.reflection_depth], &[room.high_detail_reflections],
        )?;
        if room.disable_probe_visibility {
            for probe in &mut probes.probes { probe.visibility = None; }
        }
        eprintln!("Room bake took {:.2}s, diffuse DC {:?}, {audit:?}", start.elapsed().as_secs_f32(), probes.probes[0].sh[0]);
        if setup.compare_extended_bounces {
            ensure!(room.extended_bounces, "Extended bounce A/B needs extended room transport");
            let start = Instant::now();
            let (mut legacy, _) = bake_spatial_comparison(
                &[Bounds { centre: room.centre, half: room.half }],
                &[MeshInput { mesh: &model, world: Mat4::IDENTITY, tint: Vec3::ONE }],
                &[Light::from_actor(spot, pose).context("Expected a bakeable spotlight")?],
                &[Vec3::splat(room.sky_strength)], &[room.spatial_diffuse],
                room.geometry_aware.unwrap_or(true), room.prior_spatial, &[false], &[room.reflection_depth], &[room.high_detail_reflections],
            )?;
            if room.disable_probe_visibility {
                for probe in &mut legacy.probes { probe.visibility = None; }
            }
            eprintln!("Legacy transport bake took {:.2}s, diffuse DC {:?}", start.elapsed().as_secs_f32(), legacy.probes[0].sh[0]);
            legacy_transport = Some(std::sync::Arc::new(legacy));
        }
        Some(std::sync::Arc::new(probes))
    } else { None };
    let mesh = viewport.upload(&model);
    let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
    let size = [setup.width, setup.height];
    let mut staging = None;
    let start = Instant::now();
    // Keep identical scene/camera/bake and disable one contribution at a time.
    // The zero cube keeps the room reflection active (and global fallback off).
    let mut variants = vec![("", spot, probes.clone())];
    if setup.compare_extended_bounces {
        variants.push(("legacy-transport", spot, Some(legacy_transport.context("Missing legacy room bake")?)));
    }
    if setup.compare_reflection_depth {
        use crate::room_light::{Probe, ProbeSet};
        let original = probes.as_ref().context("Reflection depth comparison requires a room bake")?;
        ensure!(original.probes.iter().all(|p| p.reflection_depth), "Capture depth before comparing");
        let previous = ProbeSet { probes: original.probes.iter().map(|p| Probe {
            bounds: p.bounds, sh: p.sh, spatial: p.spatial.clone(),
            sample_origins: p.sample_origins, visibility: p.visibility.clone(),
            reflection_depth: false, mips: p.mips.clone(),
        }).collect() };
        variants.push(("box-reflection", spot, Some(std::sync::Arc::new(previous))));
    }
    if setup.compare_visibility {
        use crate::room_light::{Probe, ProbeSet};
        let original = probes.as_ref().context("Visibility comparison requires a room bake")?;
        let previous = ProbeSet { probes: original.probes.iter().map(|p| Probe {
            bounds: p.bounds, sh: p.sh, spatial: p.spatial.clone(),
            sample_origins: p.sample_origins, visibility: None, reflection_depth: p.reflection_depth, mips: p.mips.clone(),
        }).collect() };
        variants.push(("no-probe-visibility", spot, Some(std::sync::Arc::new(previous))));
    }
    if setup.isolate_lighting {
        use crate::room_light::{Probe, ProbeSet};
        let original = probes.as_ref().context("Lighting isolation requires a room bake")?;
        let without = |diffuse: bool| std::sync::Arc::new(ProbeSet {
            probes: original.probes.iter().map(|p| Probe {
                bounds: p.bounds,
                sample_origins: p.sample_origins,
                visibility: p.visibility.clone(),
                reflection_depth: diffuse && p.reflection_depth,
                sh: if diffuse { [[0.; 4]; 9] } else { p.sh },
                spatial: p.spatial.as_ref().map(|s| {
                    if diffuse { Box::new([[[0.; 4]; 9]; 8]) } else { s.clone() }
                }),
                mips: p.mips.iter().map(|(edge, rgba)| {
                    (*edge, if diffuse { rgba.clone() } else { vec![0; rgba.len()] })
                }).collect(),
            }).collect(),
        });
        variants.extend([
            ("no-spotlight", SceneActor::SpotLight(LightSettings { intensity: 0., ..light_settings }), probes.clone()),
            ("no-baked-diffuse", spot, Some(without(true))),
            ("no-room-reflections", spot, Some(without(false))),
        ]);
    }
    for (name, live_spot, bake) in variants {
        let folder = output.join(name);
        fs::create_dir_all(&folder)?;
        viewport.set_scene_effects([(&live_spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.set_room_lighting(bake);
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            viewport.render(size, camera, &instances);
            viewport.read_linear_rgba(size, &mut staging, fs::File::create(folder.join(format!("{index:04}.rgba16f")))?)?;
        }
        eprintln!("Captured {name:?} ({count} frames)", count=frames.len());
    }
    if setup.compare_screen_space {
        // SDR display captures; raw scene-linear plates intentionally exclude
        // display effects. Hold lighting, exposure, geometry and camera fixed.
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        for (index,(frame,camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            let mut captures = Vec::new();
            for (name,ssr,gi,samples) in [
                ("off",0.,0.,1), ("ssr",0.6,0.,1), ("ssr-movie",0.6,0.,4),
                ("gi",0.,0.25,1), ("gi-movie",0.,0.25,4),
                ("off-movie",0.,0.,4),
            ] {
                viewport.display_grade.ssr=ssr;
                viewport.display_grade.gi=gi;
                if samples==1 { viewport.render(size,camera,&instances); }
                else { for i in 0..samples { viewport.render_movie_sample(size,camera,&instances,Some((i,samples))); }}
                let mut rgba=Vec::new();
                viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("{index:04}-{name}.rgba8")), &rgba)?;
                captures.push(rgba);
            }
            let changed=|a:usize,b:usize| captures[a].chunks_exact(4).zip(captures[b].chunks_exact(4))
                .filter(|(x,y)| x[..3].iter().zip(&y[..3]).any(|(u,v)|u.abs_diff(*v)>2)).count();
            let counts=[changed(0,1),changed(5,2),changed(0,3),changed(5,4)];
            eprintln!("Screen-space frame {index}: changed SSR/SSR export/GI/GI export pixels {counts:?}");
            ensure!(counts[2..].iter().all(|&n|n>0),"SSGI missing from display or movie");
            if setup.expect_ssr.unwrap_or(true) {
                ensure!(counts[..2].iter().all(|&n|n>0),"SSR missing from display or movie");
            } else {
                ensure!(captures[0]==captures[1] && captures[5]==captures[2],"Rough-only scene should not receive SSR");
            }
        }
        viewport.display_grade=DisplayGrade::default();
    }
    if setup.compare_moving_taa {
        ensure!(setup.frames.len()>=2,"moving TAA requires two camera poses");
        viewport.msaa4=false;
        viewport.temporal_aa=true;
        viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let first=&setup.frames[0];
        let last=&setup.frames[1];
        ensure!((first.fov_y_deg-last.fov_y_deg).abs()<0.0001,"fixed FOV needed");
        viewport.fov_deg=first.fov_y_deg;
        let mut metrics=[0u64;2];
        let mut reuse=[0usize;2];
        for (i,moving) in [false,true].into_iter().enumerate() {
            viewport.reprojected_taa=moving;
            let mut images=Vec::new();
            for frame in 0..16 {
                let t=frame as f32/15.;
                let cam=sample_camera(&Frame{eye:first.eye.lerp(last.eye,t),target:first.target.lerp(last.target,t),
                    up:first.up.lerp(last.up,t),fov_y_deg:first.fov_y_deg})?;
                viewport.render(size,&cam,&instances);
                reuse[i]+=usize::from(viewport.camera_history.as_ref().is_some_and(|h|h.reused));
                let mut rgba=Vec::new();
                viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("motion-{frame:04}-{}.rgba8",if moving{"reprojected"}else{"stationary"})),&rgba)?;
                images.push(rgba);
            }
            for j in 4..images.len()-1 {
                metrics[i]+=images[j-1].iter().zip(&images[j]).zip(&images[j+1]).enumerate().filter(|(k,_)|k%4!=3)
                    .map(|(_,((&a,&b),&c))|(i32::from(a)-2*i32::from(b)+i32::from(c)).unsigned_abs() as u64).sum::<u64>();
            }
        }
        eprintln!("Imported moving TAA old/new second differences {metrics:?}; history reuse {reuse:?}");
        ensure!(metrics[0]>0 && reuse[1]>=12,"Imported motion did not exercise camera history (opaque scenes only)");
        viewport.temporal_aa=false;
        viewport.reprojected_taa=false;
    }
    if setup.compare_rigid_taa || setup.compare_deformed_taa {
        ensure!(!(setup.compare_rigid_taa && setup.compare_deformed_taa),"Choose rigid or deformed card test");
        // Independent moving geometric test card in front of the unchanged
        // imported environment. No artistic or lighting settings are refitted.
        viewport.msaa4=false;viewport.temporal_aa=true;
        viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let cam=frames[0];viewport.fov_deg=setup.frames[0].fov_y_deg;
        let (right,up,back)=cam.perspective_axes();
        let mut card=crate::mesh::Mesh::default();
        for i in 0..120 {
            let x=-0.26+i as f32*0.52/120.;
            let w=x+0.52/120.;
            let color=if i%2==0{[0.85;3]}else{[0.05;3]};
            card.vertices.extend([[x,-0.18,0.],[w,-0.18,0.],[w,0.18,0.],[x,-0.18,0.],[w,0.18,0.],[x,0.18,0.]]
                .map(|position|Vertex{position,normal:[0.,0.,1.],color}));
        }
        let card_base=viewport.upload(&card);
        let mut card=if setup.compare_deformed_taa {
            let data=crate::rig::GpuSkinData{rest:card.vertices.clone(),
                influences:card.vertices.iter().map(|v|crate::rig::GpuInfluence{
                    joints:[0,1,0,0],weights:if v.position[1]>0.{[0.,1.,0.,0.]}else{[1.,0.,0.,0.]}
                }).collect(),joints:2,morph_ranges:vec![[0,0];card.vertices.len()],morph_entries:Vec::new(),morph_deltas:Vec::new()};
            viewport.gpu_skin_variant(&card_base,&data).context("benchmark GPU skin")?
        }else{card_base};
        let joint=|x:f32|crate::rig::GpuJoint{
            point:Mat4::from_translation(Vec3::X*x).to_cols_array(),normal:Mat4::IDENTITY.to_cols_array()};
        let basis=Mat4::from_cols(right.extend(0.),up.extend(0.),back.extend(0.),(cam.eye()-back*1.2).extend(1.));
        let mut metrics=[0u64;2];let mut central=[0u64;2];let mut reuse=[0usize;2];let mut deformed=[0usize;2];
        for (i,moving) in [false,true].into_iter().enumerate(){
            viewport.reprojected_taa=moving;
            viewport.set_camera_taa_context(Some(0),Some(100+i as u32),Some(100));
            let mut images=Vec::new();
            for frame in 0..16{
                let shift=(frame as f32-8.)*0.002;
                let transform=if setup.compare_deformed_taa {
                    ensure!(viewport.skin_variant(&mut card,&[joint(-shift),joint(shift)],&[0.;crate::mouth::TOTAL_MORPHS]),"card palette");
                    basis
                }else{basis*Mat4::from_translation(Vec3::X*shift)*Mat4::from_rotation_z(frame as f32*0.001)};
                let mut scene=instances.to_vec();
                scene.push(Instance{mesh:&card,transform,selected:false});
                viewport.render(size,&cam,&scene);
                reuse[i]+=usize::from(viewport.camera_history.as_ref().is_some_and(|h|h.reused));
                deformed[i]+=viewport.camera_history.as_ref().map_or(0,|h|h.deformed_rows);
                let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("{}-{frame:04}-{}.rgba8",if setup.compare_deformed_taa{"deformed"}else{"rigid"},if moving{"reprojected"}else{"stationary"})),&rgba)?;
                images.push(rgba);
            }
            for j in 4..images.len()-1{
                for (k,((&a,&b),&c)) in images[j-1].iter().zip(&images[j]).zip(&images[j+1]).enumerate(){
                    if k%4==3{continue;}
                    let d=(i32::from(a)-2*i32::from(b)+i32::from(c)).unsigned_abs() as u64;
                    metrics[i]+=d;
                    let x=(k/4)%size[0] as usize;let y=k/4/size[0] as usize;
                    if x>size[0] as usize*2/5 && x<size[0] as usize*3/5 && y>size[1] as usize*2/5 && y<size[1] as usize*3/5 {central[i]+=d;}
                }
            }
        }
        eprintln!("Imported {} TAA full RGB second differences {metrics:?}, center {central:?}; reused {reuse:?}; deformed rows {deformed:?}",if setup.compare_deformed_taa{"deformed"}else{"rigid"});
        ensure!(reuse[1]==15 && central[0]>0 && central[1]<central[0] && metrics[1]<metrics[0],
            "Imported scene temporal test must improve both card and full frame");
        ensure!(deformed[1]==if setup.compare_deformed_taa{15}else{0},"Expected previous deformed geometry path");
        viewport.temporal_aa=false;viewport.reprojected_taa=false;
    }
    if setup.compare_shadow_taa {
        // Move a small geometric blocker in the existing spotlight beam.
        // Environment, lights, camera, exposure and materials are unchanged.
        viewport.msaa4=false;viewport.display_grade=DisplayGrade::default();
        viewport.set_room_lighting(probes.clone());
        viewport.set_scene_effects([(&spot,pose),(&sky,Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false,false,false,0,5);
        let cam=frames[0];viewport.fov_deg=setup.frames[0].fov_y_deg;
        let (right,_,_)=cam.perspective_axes();
        let distance=setup.light.position.distance(setup.light.target);
        let radius=(distance*0.05).clamp(0.16,0.85);
        let blocker=crate::mesh::Mesh{vertices:[[-radius,-radius,0.],[radius,-radius,0.],[radius,radius,0.],[-radius,-radius,0.],[radius,radius,0.],[-radius,radius,0.]]
            .map(|position|Vertex{position,normal:[0.,0.,1.],color:[0.12;3]}).to_vec(),..Default::default()};
        let blocker=viewport.upload(&blocker);
        let centre=setup.light.position.lerp(setup.light.target,0.57);
        let rotation=Mat4::from_quat(glam::Quat::from_rotation_arc(Vec3::Z,-forward));
        let mut clips=Vec::new();
        let mut bounds=[size[0] as i32,size[1] as i32,0,0];
        let projection=cam.matrix_for(size[0] as f32/size[1] as f32,viewport.view_config());
        for mode in 0..3 {
            viewport.temporal_aa=mode!=0;viewport.reprojected_taa=mode!=0;viewport.taa_shadow_rejection=mode==2;
            viewport.set_camera_taa_context(Some(0),Some(200+mode as u32),Some(0));
            let mut images=Vec::new();let mut reuse=0;
            for frame in 0..20 {
                let shift=(frame as f32-9.)*radius*0.13;
                let transform=Mat4::from_translation(centre+right*shift)*rotation;
                let mut scene=instances.to_vec();
                scene.push(Instance{mesh:&blocker,transform,selected:false});
                if mode==0{
                    for x in [-radius,radius]{for y in [-radius,radius]{
                        let p=projection*transform*Vec3::new(x,y,0.).extend(1.);
                        if p.w>0.001{
                            let xy=p.truncate()/p.w;
                            let px=((xy.x*0.5+0.5)*size[0] as f32).round() as i32;
                            let py=((0.5-xy.y*0.5)*size[1] as f32).round() as i32;
                            bounds[0]=bounds[0].min(px-3);bounds[1]=bounds[1].min(py-3);
                            bounds[2]=bounds[2].max(px+3);bounds[3]=bounds[3].max(py+3);
                        }
                    }}
                }
                viewport.render(size,&cam,&scene);
                if let Some(h)=&viewport.camera_history{
                    reuse+=usize::from(h.reused);ensure!(h.shadow_track.is_some()==(mode==2),"Expected shadow signature mode");
                }
                let mut rgba=Vec::new();viewport.read_rgba(size,&mut staging,&mut rgba)?;
                fs::write(output.join(format!("shadow-motion-{frame:04}-{}.rgba8",["direct","legacy","reactive"][mode])),&rgba)?;
                images.push(rgba);
            }
            ensure!(reuse==if mode==0{0}else{19},"Moving cast-shadow history reuse");
            clips.push(images);
        }
        // Exclude the entire blocker silhouette envelope from all frames.
        // The remaining pixels are unchanged scene geometry and lighting.
        ensure!(clips[0][0]==clips[2][0],"Signature beauty did not match direct first frame");
        let mut errors=[0u64;2];let mut changed=0usize;
        for f in 1..20{for y in 0..size[1] as i32{for x in 0..size[0] as i32{
            if x>=bounds[0]&&x<=bounds[2]&&y>=bounds[1]&&y<=bounds[3]{continue;}
            let k=((y*size[0] as i32+x)*4) as usize;
            if clips[0][f][k].abs_diff(clips[0][f-1][k])>8{changed+=1;}
            for i in 0..2{for c in 0..3{errors[i]+=u64::from(clips[0][f][k+c].abs_diff(clips[i+1][f][k+c]));}}
        }}}
        eprintln!("Imported cast-shadow receiver error {errors:?}; changed {changed}; excluded blocker bounds {bounds:?}");
        ensure!(changed>100 && errors[0]>0 && errors[1]<errors[0],"Shadow history must improve unchanged receiver pixels");
        viewport.temporal_aa=false;viewport.reprojected_taa=false;viewport.taa_shadow_rejection=true;
    }
    if setup.compare_spot_filter || setup.compare_soft_blockers {
        ensure!(!(setup.compare_spot_filter && setup.compare_soft_blockers), "Choose one shadow A/B");
        ensure!(if setup.compare_soft_blockers { setup.light.radius_m > 0. } else { setup.light.radius_m == 0. },
            "Soft blocker A/B requires positive source radius; hard filter A/B requires zero");

        let shader = include_str!("shaders/viewport.wgsl");
        let (toggle, variant) = if setup.compare_soft_blockers {
            ("FRACTIONAL_PCSS_BLOCKERS", "legacy-soft-blockers")
        } else { ("FRACTIONAL_SPOT_PCF", "legacy-spot-filter") };
        let old = shader.replace(&format!("const {toggle}: bool = true;"),
            &format!("const {toggle}: bool = false;"));
        ensure!(old != shader, "Missing spotlight filter toggle");
        // Drop current GPU resources before loading the identical scene again
        // so large imported scenes stay within the same memory budget.
        drop(mesh);
        drop(viewport);
        let mut viewport = Viewport::capture_with_shader(&state, &old);
        viewport.show_grid = false;
        viewport.outdoor = false;
        viewport.screen_ambient_occlusion = false;
        viewport.msaa4 = true;
        viewport.temporal_aa = false;
        viewport.display_grade = DisplayGrade::default();
        viewport.near_clip = Some(setup.near_clip);
        viewport.far_clip = Some(setup.far_clip);
        viewport.set_scene_effects([(&spot, pose), (&sky, Mat4::IDENTITY)]);
        viewport.apply_editor_show_flags(false, false, false, 0, 5);
        viewport.set_room_lighting(probes);
        let mesh = viewport.upload(&model);
        let instances = [Instance { mesh: &mesh, transform: Mat4::IDENTITY, selected: false }];
        let folder = output.join(variant);
        fs::create_dir_all(&folder)?;
        for (index, (frame, camera)) in setup.frames.iter().zip(&frames).enumerate() {
            viewport.fov_deg = frame.fov_y_deg;
            viewport.render(size, camera, &instances);
            viewport.read_linear_rgba(size, &mut staging, fs::File::create(folder.join(format!("{index:04}.rgba16f")))?)?;
        }
        eprintln!("Captured {variant} ({} frames)", frames.len());
    }
    let maps = model.materials.iter().filter(|m| m.base_color_texture.is_some()).count();
    let normals = model.materials.iter().filter(|m| m.normal_texture.is_some()).count();
    fs::write(output.join("render.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "frames": frames.len(), "fps": setup.fps, "width": setup.width, "height": setup.height,
        "triangles": model.vertices.len() / 3, "materials": model.materials.len(),
        "base_color_maps": maps, "normal_maps": normals, "adapter": state.adapter.get_info().name,
        "capture_elapsed_s": start.elapsed().as_secs_f64(), "shadow_tier": "Cinematic",
        "aa": "4x MSAA", "motion_blur": false, "direct_light": "spot inverse square",
        "rust3d_inner_cone_deg": setup.light.spot_inner_cone_deg,
        "rust3d_relative_power": setup.light.watts / (4. * std::f32::consts::PI),
        "rust3d_constant_fill": setup.world_strength.unwrap_or(0.16),
        "isolated_lighting": setup.isolate_lighting,
        "compare_visibility": setup.compare_visibility,
        "compare_spot_filter": setup.compare_spot_filter,
        "compare_soft_blockers": setup.compare_soft_blockers,
        "compare_extended_bounces": setup.compare_extended_bounces,
        "compare_reflection_depth": setup.compare_reflection_depth,
        "compare_screen_space": setup.compare_screen_space,
        "compare_moving_taa": setup.compare_moving_taa,
        "compare_rigid_taa": setup.compare_rigid_taa,
        "compare_deformed_taa": setup.compare_deformed_taa,
        "compare_shadow_taa": setup.compare_shadow_taa,
        "probe_visibility_disabled": setup.room_bake.as_ref().is_some_and(|r| r.disable_probe_visibility),
        "rust3d_spatial_diffuse": setup.room_bake.as_ref().is_some_and(|r| r.spatial_diffuse),
        "rust3d_baked_room_sky_strength": setup.room_bake.as_ref().map(|r| r.sky_strength),
        "notes": "Rust3D intensity is relative; division by 4pi is an approximation, not photometric calibration."
    }))?)?;
    Ok(())
}
