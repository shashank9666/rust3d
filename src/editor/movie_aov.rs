//! EXR data passes are sampled at the reference frame, never through the display transform.
use super::*;
use crate::sequence::ShotEditMap;
use glam::{Vec2, Vec3};

/// A repeated take can reuse the same camera AND the same source range.
/// Comparing camera IDs or source times alone can't identify that splice.
pub(super) fn previous_sample(
    seq: &Sequence,
    edit: Option<&ShotEditMap>,
    first: u32,
    frame: u32,
) -> Option<f32> {
    if frame <= first {
        return None;
    }
    let cuts = seq.camera_cuts();
    if let Some(map) = edit {
        let current = map.at(frame, cuts)?;
        let prev = map.at(frame - 1, cuts)?;
        let span = map.spans().partition_point(|s| s.end <= f64::from(frame));
        if map.spans().get(span)?.start > f64::from(frame - 1)
            || current.begin != prev.begin
            || current.camera != prev.camera
        {
            return None;
        }
        Some(prev.source_sample(prev.subframe))
    } else {
        (!cuts.contains_key(&frame)).then_some((frame - 1) as f32)
    }
}

pub(super) fn sensor(size: [u32; 2], scene: Option<&SceneActor>) -> Option<f32> {
    // Portrait output fills the frame using the authored vertical field of view.
    if size[0] < size[1] {
        return None;
    }
    scene
        .and_then(SceneActor::cine_lens)
        .and_then(crate::project::CineLens::gate_aspect)
}

fn view(
    scene: &MovieScene,
    index: Option<usize>,
    sample: f32,
    size: [u32; 2],
) -> (OrbitCamera, ViewConfig, [f32; 4]) {
    let transforms = scene.transforms_at(sample);
    let time = scene.sequence.dilated_frame(sample);
    let (cam, cfg) = scene.view_at_camera(index, time, &transforms);
    let actor = index.and_then(|i| scene.actors.get(i)?.scene_at(time));
    (
        cam,
        cfg,
        crate::viewport::film_gate(size, sensor(size, actor.as_ref())),
    )
}

/// Backward optical displacement in delivered pixels. Camera-only: the
/// surface is reprojected as stationary, not tracked through deformation.
pub(super) fn motion(
    scene: &MovieScene,
    index: Option<usize>,
    previous: f32,
    current: f32,
    size: [u32; 2],
    output: [u32; 2],
    depth: &[f32],
    dx: &mut [f32],
    dy: &mut [f32],
) {
    let (old, old_cfg, a) = view(scene, index, previous, size);
    let (new, new_cfg, b) = view(scene, index, current, size);
    if (old, old_cfg, a) == (new, new_cfg, b) {
        return;
    }
    let project = old.matrix_for(a[2] / a[3], old_cfg);
    let origin = Vec2::new(a[0], a[1]);
    let extent = Vec2::new(a[2], a[3]);
    let scale = Vec2::new(
        output[0] as f32 / size[0] as f32,
        output[1] as f32 / size[1] as f32,
    );
    let aspect = b[2] / b[3];
    let (eye, forward) = new.ray_for(aspect, Vec2::ZERO, new_cfg);
    let ortho = new_cfg.projection.is_orthographic();
    let axis = |uv| {
        let (start, dir) = new.ray_for(aspect, uv, new_cfg);
        if ortho {
            start - eye
        } else {
            dir / dir.dot(forward) - forward
        }
    };
    let right = axis(Vec2::X);
    let up = axis(Vec2::Y);
    for (i, &z) in depth.iter().enumerate() {
        if z <= 0. || !z.is_finite() {
            continue;
        }
        let p = sample_center(i, size, output);
        let uv = (p - Vec2::new(b[0], b[1])) / Vec2::new(b[2], b[3]);
        let offset = right * (uv.x * 2. - 1.) + up * (1. - uv.y * 2.);
        let world = eye + forward * z + offset * if ortho { 1. } else { z };
        let clip = project * world.extend(1.);
        if clip.w <= 1e-5 || !clip.is_finite() || clip.z < 0. {
            continue;
        }
        let old_uv = Vec2::new(clip.x, -clip.y) * (0.5 / clip.w) + Vec2::splat(0.5);
        let delta = (origin + old_uv * extent - p) * scale;
        if delta.is_finite() && delta.abs().max_element() <= 65504. {
            dx[i] = delta.x;
            dy[i] = delta.y;
        }
    }
}

// Sample the nearest native texel to the output pixel center at 125% scale.
// Reprojection uses that exact same texel; otherwise a still camera drifts.
fn sample_center(i: usize, size: [u32; 2], output: [u32; 2]) -> Vec2 {
    let x = i as u32 % output[0];
    let y = i as u32 / output[0];
    let at = |i: u32, j: usize| ((2 * i + 1) * size[j] / (2 * output[j])) as f32 + 0.5;
    Vec2::new(at(x, 0), at(y, 1))
}

pub(super) fn samples<'a>(
    raw: &'a [u8],
    size: [u32; 2],
    output: [u32; 2],
) -> impl Iterator<Item = Vec3> + 'a {
    (0..output[0] as usize * output[1] as usize).map(move |i| {
        let p = sample_center(i, size, output);
        let base = (p.y as usize * size[0] as usize + p.x as usize) * 8;
        let channel = |n: usize| {
            crate::exr::f16_to_f32(u16::from_le_bytes([raw[base + n], raw[base + n + 1]]))
        };
        Vec3::new(channel(0), channel(2), channel(4))
    })
}

pub(super) fn unpack_z(v: Vec3) -> f32 {
    let bits = v.x as u32 | ((v.y as u32) << 11) | ((v.z as u32) << 22);
    let z = f32::from_bits(bits);
    if z.is_finite() && z > 0. {
        z
    } else {
        0.
    }
}
