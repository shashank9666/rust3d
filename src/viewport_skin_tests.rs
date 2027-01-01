//! GPU skinning must reproduce the CPU reference path vertex for vertex.

use super::*;
use anyhow::{Context, Result};

fn read_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    size: u64,
) -> Vec<u8> {
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("skin readback"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("skin readback"),
    });
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::Maintain::Wait);
    let data = slice.get_mapped_range().to_vec();
    staging.unmap();
    data
}

fn assert_gpu_matches_cpu(
    viewport: &mut Viewport,
    state: &egui_wgpu::RenderState,
    base: &GpuMesh,
    rig: &std::sync::Arc<crate::rig::Rig>,
    sample: crate::rig::Sample,
) -> Result<()> {
    let cpu = rig.skin_sample(sample).context("cpu skin")?;
    let data = rig.gpu_skin_data().context("gpu skin data")?;
    let palette = rig.gpu_skin_palette(sample).context("gpu palette")?;
    let weights = rig.morph_weights(sample);
    assert_eq!(palette.len(), data.joints);

    let mut variant = viewport.gpu_skin_variant(base, &data).context("gpu variant")?;
    assert_eq!(variant.count as usize, cpu.len());
    assert!(viewport.skin_variant(&mut variant, &palette, &weights));

    let size = (variant.count as usize * std::mem::size_of::<Vertex>()) as u64;
    let bytes = read_buffer(&state.device, &state.queue, &variant.vertices, size);
    let gpu: Vec<Vertex> = bytes
        .chunks_exact(std::mem::size_of::<Vertex>())
        .map(bytemuck::pod_read_unaligned)
        .collect();
    assert_eq!(gpu.len(), cpu.len());

    let mut worst = 0.0_f32;
    for (expected, actual) in cpu.iter().zip(&gpu) {
        let error = expected
            .position
            .iter()
            .chain(&expected.normal)
            .chain(&expected.color)
            .zip(actual.position.iter().chain(&actual.normal).chain(&actual.color))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        worst = worst.max(error);
    }
    assert!(worst < 1e-4, "gpu skinning deviates from the cpu path by {worst}");
    Ok(())
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn gpu_skin_matches_cpu_skin_sample() -> Result<()> {
    let state = crate::editor::tests::offscreen_gpu()?;
    let mut viewport = Viewport::new(&state);
    let dir = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(dir.path())?;
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    let asset = project.import(&source)?;
    let actor = project.place(asset)?;
    let rig = project.assets[asset].mesh.rig.clone().context("fixture has a rig")?;
    let sections = project.actors[actor].animation_sections.clone();
    let sample = rig.sample(None, &sections, 36., 24);
    let base = viewport.upload(&project.assets[asset].mesh);
    assert_gpu_matches_cpu(&mut viewport, &state, &base, &rig, sample)
}

#[test]
#[ignore = "requires a wgpu adapter and RUST3D_PROFILE_PROJECT with a morph-animated rig"]
fn gpu_skin_with_morphs_matches_cpu_skin_sample() -> Result<()> {
    let Some(root) =
        std::env::var_os("RUST3D_PROFILE_PROJECT").map(std::path::PathBuf::from)
    else {
        return Ok(());
    };
    let state = crate::editor::tests::offscreen_gpu()?;
    let mut viewport = Viewport::new(&state);
    let project = crate::project::Project::open(&root)?;
    let (actor, rig) = project
        .actors
        .iter()
        .enumerate()
        .find_map(|(i, actor)| {
            let rig = project.assets.get(actor.asset)?.mesh.rig.clone()?;
            let morphs = rig
                .spans
                .iter()
                .any(|span| span.morphs.iter().any(|deltas| !deltas.is_empty()));
            morphs.then_some((i, rig))
        })
        .context("no morph-animated rig in the project")?;
    let sections = project.actors[actor].animation_sections.clone();
    let mut sample = rig.sample(None, &sections, 36., 30);
    // Force every mouth morph on so the sparse delta path runs.
    sample.mouth = [0.5; 5];
    let base = viewport.upload(&project.assets[project.actors[actor].asset].mesh);
    assert_gpu_matches_cpu(&mut viewport, &state, &base, &rig, sample)
}


// A two-joint synthetic stripe mesh isolates non-rigid shear from camera
// motion and lighting. The same vertex ordering is updated by CPU and GPU.
#[test]
#[ignore = "native GPU: temporal reprojection of changing CPU/GPU skin vertices"]
fn deformed_taa_uses_previous_cpu_and_gpu_vertices() -> Result<()> {
    let state=super::tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("Deformed TAA adapter: {:?}",state.adapter.get_info());
    let mut view=Viewport::new(&state);
    view.show_grid=false;view.unlit=true;view.near_clip=Some(0.05);view.far_clip=Some(40.);
    let size=[128,96];
    let camera=OrbitCamera{target:Vec3::ZERO,distance:4.,yaw:0.,pitch:0.,roll:0.};
    let mut mesh=Mesh::default();
    for i in 0..160 {
        let x=-2.+i as f32*0.025;let w=x+0.025;
        let color=if i%2==0{[0.85;3]}else{[0.05;3]};
        mesh.vertices.extend([[x,-1.8,0.],[w,-1.8,0.],[w,1.8,0.],[x,-1.8,0.],[w,1.8,0.],[x,1.8,0.]]
            .map(|position|Vertex{position,normal:[0.,0.,1.],color}));
    }
    // Exercise the textured depth-equal path even though the stripe color is
    // vertex-authored. The GPU skinning palette moves the upper/lower joints.
    mesh.uvs=vec![TexCoords::default();mesh.vertices.len()];
    mesh.primitives=vec![Primitive{first:0,count:mesh.vertices.len() as u32,material:0}];
    mesh.materials=vec![Material{name:"TAA skin test".into(),base_color:[1.;4],metallic:0.,roughness:1.,
        clearcoat:[0.;2], transmission: 0., transmission_texture: None, volume: Default::default(),base_color_texture:None,metal_rough_texture:None,normal_texture:None,normal_scale:1.,
        uv_tiling:[1.;2],alpha_cutoff:None,alpha_blend:false,emissive:[0.;3],emissive_texture:None,
        occlusion_strength:0.,occlusion_texture:None,unlit:true}];
    let base=view.upload(&mesh);
    let data=crate::rig::GpuSkinData{
        rest:mesh.vertices.clone(),
        influences:mesh.vertices.iter().map(|v|crate::rig::GpuInfluence{
            joints:[0,1,0,0],weights:if v.position[1]>0.{[0.,1.,0.,0.]}else{[1.,0.,0.,0.]}
        }).collect(),joints:2,
        morph_ranges:(0..mesh.vertices.len()).map(|i|[i as u32,1]).collect(),
        morph_entries:(0..mesh.vertices.len()).map(|i|[0,i as u32]).collect(),
        morph_deltas:mesh.vertices.iter().flat_map(|v|[v.position[0]*0.03,0.,0.,0.,0.,0.]).collect()};
    let joint=|x:f32|crate::rig::GpuJoint{
        point:Mat4::from_translation(Vec3::X*x).to_cols_array(),normal:Mat4::IDENTITY.to_cols_array()};
    let mut metrics=[[0u64;2];3];
    for (path,(gpu,morph)) in [(false,false),(true,false),(true,true)].into_iter().enumerate(){
        let mut posed=if gpu{view.gpu_skin_variant(&base,&data).context("GPU skin variant")?}
            else{view.upload_variant(&base,&mesh.vertices,"CPU skin variant")};
        for (mode,enabled) in [false,true].into_iter().enumerate(){
            view.temporal_aa=true;view.reprojected_taa=enabled;
            view.set_camera_taa_context(Some(0),Some((path*2+mode) as u32),Some(0));
            let mut frames=Vec::new();let mut reused=0;let mut deformed=0;
            for frame in 0..20 {
                let shift=if morph{0.}else{(frame as f32-10.)*0.006};
                if gpu{
                    let mut weights=[0.;crate::mouth::TOTAL_MORPHS];
                    if morph{weights[0]=frame as f32/19.;}
                    assert!(view.skin_variant(&mut posed,&[joint(-shift),joint(shift)],&weights));
                }else{
                    let mut vertices=mesh.vertices.clone();
                    for v in &mut vertices{v.position[0]+=if v.position[1]>0.{shift}else{-shift};}
                    assert!(view.update_variant(&mut posed,&vertices));
                }
                view.render(size,&camera,&[Instance{mesh:&posed,transform:Mat4::IDENTITY,selected:false}]);
                if let Some(h)=&view.camera_history{reused+=usize::from(h.reused);deformed+=h.deformed_rows;}
                let mut rgba=Vec::new();view.read_rgba(size,&mut None,&mut rgba)?;frames.push(rgba);
            }
            assert_eq!(reused,if enabled{19}else{0});
            assert_eq!(deformed,if enabled{19}else{0});
            for y in 24..72 {for x in 24..104{
                let k=(y*128+x)*4;
                for j in 5..frames.len()-1 {
                    metrics[path][mode]+=(i32::from(frames[j-1][k])-2*i32::from(frames[j][k])+i32::from(frames[j+1][k])).unsigned_abs() as u64;
                }
            }}
        }
        assert!(metrics[path][0]>1000 && metrics[path][1]*100<metrics[path][0]*85,
            "deformation path {gpu} did not improve: {:?}",metrics[path]);
    }
    eprintln!("CPU skin, GPU skin, GPU morph temporal second differences {metrics:?}");
    // Exercise actual imported animated skin data, not only the witness.
    let arm=crate::import::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb"))?;
    let rig=arm.rig.as_ref().context("imported fixture rig")?;
    let arm_base=view.upload(&arm);
    let mut arm_pose=view.gpu_skin_variant(&arm_base,&rig.gpu_skin_data().context("imported skin data")?).context("imported GPU pose")?;
    let cam=OrbitCamera{target:Vec3::new(0.,0.78,0.),distance:3.1,..camera};
    view.set_camera_taa_context(Some(0),Some(30),Some(0));
    let mut changed=0;let mut last=Vec::new();
    for frame in 0..16{
        let sample=rig.sample(Some(crate::rig::Playback::new(0)),&[],frame as f32,24);
        assert!(view.skin_variant(&mut arm_pose,&rig.gpu_skin_palette(sample).context("imported palette")?,&rig.morph_weights(sample)));
        view.render(size,&cam,&[Instance{mesh:&arm_pose,transform:Mat4::IDENTITY,selected:false}]);
        let mut rgba=Vec::new();view.read_rgba(size,&mut None,&mut rgba)?;
        if frame>0 {
            assert_eq!(view.camera_history.as_ref().unwrap().deformed_rows,1);
            changed+=rgba.chunks_exact(4).zip(last.chunks_exact(4)).filter(|(a,b)|a!=b).count();
        }
        last=rgba;
    }
    assert!(changed>200,"imported animated arm did not move");
    // A near cut cannot reuse a previous deformation, even with the same mesh.
    view.set_camera_taa_context(Some(0),Some(31),Some(16));
    view.render(size,&cam,&[Instance{mesh:&arm_pose,transform:Mat4::IDENTITY,selected:false}]);
    assert!(!view.camera_history.as_ref().unwrap().reused);
    assert_eq!(view.camera_history.as_ref().unwrap().deformed_rows,0);
    view.temporal_aa=false;
    view.render(size,&cam,&[Instance{mesh:&arm_pose,transform:Mat4::IDENTITY,selected:false}]);
    assert!(view.camera_history.is_none());
    eprintln!("Imported arm: {changed} changed pixels over 15 pose steps");

    // A moving deformed card almost coplanar with its background must not
    // retain red where a green surface becomes newly visible. Two pose
    // writes occur between renders: only the previous rendered pose is valid.
    let square=|z:f32,w:f32,c:[f32;3]|Mesh{vertices:[[-w,-2.,z],[w,-2.,z],[w,2.,z],[-w,-2.,z],[w,2.,z],[-w,2.,z]]
        .map(|position|Vertex{position,normal:[0.,0.,1.],color:c}).to_vec(),..Default::default()};
    let green=view.upload(&square(0.,2.,[0.,0.8,0.]));
    let red_data=square(0.003,0.35,[0.9,0.,0.]);
    let red_base=view.upload(&red_data);
    let mut red=view.upload_variant(&red_base,&red_data.vertices,"deforming red card");
    let capture=|v:&mut Viewport,red:&GpuMesh|->Result<Vec<u8>>{
        v.render(size,&camera,&[Instance{mesh:&green,transform:Mat4::IDENTITY,selected:false},
            Instance{mesh:red,transform:Mat4::IDENTITY,selected:false}]);
        let mut rgba=Vec::new();v.read_rgba(size,&mut None,&mut rgba)?;Ok(rgba)
    };
    view.temporal_aa=true;
    let before=capture(&mut view,&red)?;
    let mut interim=red_data.vertices.clone();
    for v in &mut interim{v.position[0]+=1.;}
    assert!(view.update_variant(&mut red,&interim));
    let mut vertices=red_data.vertices.clone();
    for v in &mut vertices{v.position[0]+=0.12;}
    assert!(view.update_variant(&mut red,&vertices));
    let animated=capture(&mut view,&red)?;
    assert_eq!(view.camera_history.as_ref().unwrap().deformed_rows,1);
    view.temporal_aa=false;
    let direct=capture(&mut view,&red)?;
    let mut count=0;let mut ghost=0;
    for y in 20..76 {for x in 2..126 {
        let k=(y*128+x)*4;
        if before[k]>180 && direct[k]<3 && direct[k+1]>180 && (direct[k-4]>180||direct[k+4]>180){
            count+=1;ghost+=usize::from(animated[k]>3);
        }
    }}
    eprintln!("Deformed near-coplanar edge disocclusion: {count}, red contamination {ghost}");
    assert!(count>30 && ghost==0);
    // An unavailable/deactivated snapshot must reject only the deformed
    // history, while the rest of the viewport can still reuse history.
    view.temporal_aa=true;
    let _=capture(&mut view,&red)?;
    view.camera_history.as_mut().unwrap().without_deformation_snapshot();
    assert!(view.update_variant(&mut red,&red_data.vertices));
    let fallback=capture(&mut view,&red)?;
    assert!(view.camera_history.as_ref().unwrap().reused);
    assert_eq!(view.camera_history.as_ref().unwrap().deformed_rows,0);
    view.temporal_aa=false;
    assert_eq!(fallback,capture(&mut view,&red)?);
    Ok(())
}

// Optional external VRM exercises a production asset, without checking it in.
#[test]
#[ignore = "native GPU and RUST3D_TAA_VRM pointing to a local authorized VRM"]
fn deformed_taa_imported_vrm_pose_motion() -> Result<()> {
    let path=std::env::var_os("RUST3D_TAA_VRM").context("Set RUST3D_TAA_VRM")?;
    let mesh=crate::import::load(std::path::Path::new(&path))?;
    let rig=mesh.rig.as_ref().context("VRM has no rig")?;
    let (min,max)=mesh.bounds().context("VRM bounds")?;
    let state=super::tests::gpu_fixture_with_preference(wgpu::PowerPreference::HighPerformance);
    eprintln!("VRM TAA adapter: {:?}, vertices {}",state.adapter.get_info(),mesh.vertices.len());
    let mut view=Viewport::new(&state);
    view.show_grid=false;view.unlit=true;view.temporal_aa=true;
    let base=view.upload(&mesh);
    let mut variant=view.gpu_skin_variant(&base,&rig.gpu_skin_data().context("VRM GPU data")?).context("VRM GPU variant")?;
    let camera=OrbitCamera{target:(min+max)*0.5,distance:(max-min).length()*1.7,yaw:0.,pitch:0.,roll:0.};
    let size=[320,240];
    let mut metrics=[0u64;2];let mut changed=0;
    for (mode,enabled) in [false,true].into_iter().enumerate(){
        view.reprojected_taa=enabled;
        view.set_camera_taa_context(Some(0),Some(mode as u32),Some(0));
        let mut images=Vec::new();let mut deformed=0;
        for frame in 0..16{
            let mut sample=crate::rig::Sample::default();
            let t=frame as f32/15.;
            sample.body_offsets[crate::rig::body_pose::Channel::LeftUpperArm as usize]=Vec3::new(0.,0.,-35.*t);
            sample.body_offsets[crate::rig::body_pose::Channel::Head as usize]=Vec3::new(0.,10.*t,0.);
            sample.face[crate::mouth::Face::Happy.slot()]=0.5*t;
            assert!(view.skin_variant(&mut variant,&rig.gpu_skin_palette(sample).context("VRM palette")?,&rig.morph_weights(sample)));
            view.render(size,&camera,&[Instance{mesh:&variant,transform:Mat4::IDENTITY,selected:false}]);
            deformed+=view.camera_history.as_ref().map_or(0,|h|h.deformed_rows);
            let mut rgba=Vec::new();view.read_rgba(size,&mut None,&mut rgba)?;images.push(rgba);
        }
        assert_eq!(deformed,if enabled{15}else{0});
        for j in 4..images.len()-1{
            metrics[mode]+=images[j-1].iter().zip(&images[j]).zip(&images[j+1]).enumerate().filter(|(k,_)|k%4!=3)
                .map(|(_,((&a,&b),&c))|(i32::from(a)-2*i32::from(b)+i32::from(c)).unsigned_abs() as u64).sum::<u64>();
        }
        if enabled{changed=images[0].chunks_exact(4).zip(images[15].chunks_exact(4)).filter(|(a,b)|a!=b).count();}
    }
    assert!(changed>100,"VRM pose did not change");
    eprintln!("VRM 16 pose frames: changed endpoint pixels {changed}, temporal RGB second differences {metrics:?}");
    Ok(())
}
