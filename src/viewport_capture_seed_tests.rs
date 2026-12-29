//! The warm movie path must share programs, not the editor's current picture.
use super::*;
use crate::project::{LightSettings, SceneActor};
use anyhow::{Context, Result};
use std::{path::Path, time::Instant};

fn pixels(view: &Viewport, size: [u32; 2]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    view.read_rgba(size, &mut None, &mut bytes)?;
    Ok(bytes)
}

#[test]
#[ignore = "requires a native graphics adapter for movie capture and queue timing"]
fn warm_movie_preserves_pixels_and_fresh_histories() -> Result<()> {
    let state = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let started = Instant::now();
    let mut editor = Viewport::new(&state);
    let cold_setup = started.elapsed();
    let model = crate::import::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/material-panels.glb"),
    )?;
    // Literally the same GPU scene data the real editor hands to its worker.
    let mesh = editor.upload(&model);
    let sun = SceneActor::DirectionalLight(LightSettings {
        intensity: 4., color: [1.,0.8,0.63], range: 12., cone_deg: 45.,
        width: 3., height: 3., atmosphere_sun: false, live_shadows: Some(true),
        shadow_source_size: Some(0.53), contact_shadow_length: None,
        temperature_kelvin: None, spot_inner_cone_deg: None, inverse_square_falloff: false,
    });
    let aim = Mat4::from_rotation_x(-0.42) * Mat4::from_rotation_y(0.17);
    let camera = OrbitCamera { target: Vec3::ZERO, distance: 4.5, yaw: 0., pitch: 0., roll: 0., };
    let output = [96,64];
    let frame = |v: &mut Viewport| -> Result<Vec<u8>> {
        v.show_grid = false;
        v.unlit = false;
        v.exposure_ev = 1.;
        v.temporal_aa = false;
        v.display_grade = DisplayGrade {
            aces_sdr:true, bloom:0.6, bloom_threshold:0.3, ..Default::default()
        };
        v.set_scene_effects([(&sun,aim)]);
        v.apply_shadow_tier(CINEMATIC_SHADOW_TIER);
        for sample in 0..3 {
            let transform = Mat4::from_translation(Vec3::X*(sample as f32 - 1.)*0.09);
            v.render_movie_sample(output,&camera,&[Instance {mesh:&mesh,transform,selected:false}],Some((sample,3)));
        }
        pixels(v,output)
    };
    let started = Instant::now();
    let expected = frame(&mut editor)?;
    let cold_first = started.elapsed();
    assert!(editor.live_sun.previous.is_some(),"a real live shadow draw is required");
    assert!(editor.work.mesh_draws > 0,"the textured fixture must be visible");

    // Change view, settings and targets, then leave an unfinished shutter run.
    editor.show_grid = true;
    editor.exposure_ev = -3.;
    editor.display_grade = DisplayGrade::default();
    editor.temporal_aa = true;
    editor.set_scene_effects([(&sun, Mat4::from_rotation_x(0.17))]);
    let other_camera = OrbitCamera {yaw:0.7,pitch:0.28,..camera};
    let other_mesh = [Instance {mesh:&mesh, transform:Mat4::IDENTITY,selected:true}];
    let other_output = [80,72];
    editor.render(other_output,&other_camera,&other_mesh);
    let alternate = pixels(&editor,other_output)?;
    editor.render_movie_sample(other_output,&other_camera,&other_mesh,Some((0,4)));
    assert!(editor.temporal_target.is_some());
    assert!(editor.live_sun.previous.is_some());

    let started = Instant::now();
    let seed = editor.capture_pipeline_seed();
    let mut capture = Viewport::new_capture_with_seed(&state,&seed).context("device should be identical")?;
    let warm_setup = started.elapsed();
    assert_eq!(capture.meshes,editor.meshes);
    assert_eq!(capture.grade_pipeline,editor.grade_pipeline);
    assert_eq!(capture.live_sun.programs.masked,editor.live_sun.programs.masked);
    assert_eq!(capture.live_sun.programs.masked,capture.live_spot.programs.masked);
    assert_eq!(capture.live_sun.programs.masked,capture.contact_depth.programs.masked);
    assert_eq!(capture.aces_lut_group,editor.aces_lut_group);
    assert_ne!(capture.camera,editor.camera);
    assert_ne!(capture.scene_buffer,editor.scene_buffer);
    assert_ne!(capture.grade_buffer,editor.grade_buffer);
    assert_ne!(capture.target._hdr,editor.target._hdr);
    assert_ne!(capture.live_sun.buffer,editor.live_sun.buffer);
    assert_ne!(capture.live_sun.view,editor.live_sun.view);
    assert!(capture.texture.is_none());
    assert!(capture.temporal_target.is_none() && capture.last_view.is_none());
    assert!(capture.live_sun.previous.is_none() && capture.live_sun.casters.is_empty());
    assert_eq!(capture.taa_samples,0);

    let started = Instant::now();
    let actual = frame(&mut capture)?;
    let warm_first = started.elapsed();
    let count = expected.iter().zip(&actual).filter(|(a,b)| a != b).count();
    assert_eq!(count,0,"fresh warm render must match unchanged cold pixels");
    assert_eq!(pixels(&editor,other_output)?,alternate,"worker must not overwrite editor targets");

    drop(capture);
    drop(editor);
    let mut retry = Viewport::new_capture_with_seed(&state,&seed).context("retry device should match")?;
    assert!(retry.temporal_target.is_none() && retry.live_sun.previous.is_none());
    assert_eq!(frame(&mut retry)?,actual);
    drop(retry);

    // An adapter can serve more than one device. Never derive identity from
    // adapter info; rejection happens before any bind group or target exists.
    let independent = crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    assert!(!std::sync::Arc::ptr_eq(&independent.renderer,&state.renderer));
    assert!(Viewport::new_capture_with_seed(&independent,&seed).is_none());
    eprintln!(
        "Warm capture adapter {:?}: cold create {:.2?}, first 3-sample frame+readback {:.2?}; warm seed+create {:.2?}, first frame+readback {:.2?}; two fresh warm frames equal old cold frame.",
        state.adapter.get_info(), cold_setup,cold_first,warm_setup,warm_first
    );
    Ok(())
}
