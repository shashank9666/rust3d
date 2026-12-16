//! Regression checks for planted transitions in the shared skeletal sampler.
use super::*;
use crate::pose_ik::{Foot, FootContact, FootKey};

#[test]
fn plant_carries_the_sampled_knee_through_the_turn() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("leg.vrm");
    test_foot_avatar(&path)?;
    let mut rig = crate::import::load(&path)?.rig.context("missing leg")?;
    let rig = std::sync::Arc::make_mut(&mut rig);
    let [hip, knee, ankle] = rig.legs[0].unwrap();
    rig.local[hip].location = Vec3::new(0.1, 0.8, -0.2);
    rig.local[hip].rotation = Quat::from_rotation_x(0.1);
    rig.local[knee].rotation = Quat::from_rotation_x(-0.2);
    let pose = rig.global_poses(&rig.local);
    let [a, b, c] = [hip, knee, ankle].map(|i| pose[i].w_axis.truncate());

    // At 0.1 rad the target ray passes through the old knee. The bend must
    // keep turning with the leg, not reverse as the target passes that ray.
    for angle in [0.15, 0., 0.0999, 0.1001, 0.1, 0.15, -0.12] {
        let turn = Quat::from_rotation_x(angle);
        let target = a + turn * (c - a);
        for rotation in [None, Some(Quat::IDENTITY)] {
            let mut sample = Sample::default();
            sample.foot_targets[0] = Some(FootContact {
                position: target,
                rotation,
                weight: 1.,
            });
            let (_, solved) = rig.solved_pose(sample);
            let actual = solved[knee].w_axis.truncate();
            assert!(
                actual.distance(a + turn * (b - a)) < 2e-5,
                "knee flipped at {angle}: {actual:?}"
            );
            assert!(solved[ankle].w_axis.truncate().distance(target) < 2e-5);
            if let Some(q) = rotation {
                assert!(similarity_rotation(solved[ankle]).unwrap().dot(q).abs() > 0.99999);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires RUST3D_MOTION_PROJECT pointing at the saved 24 fps walk/turn/stop acceptance shot"]
fn inspect_transitions() -> Result<()> {
    let path =
        std::env::var_os("RUST3D_MOTION_PROJECT").context("RUST3D_MOTION_PROJECT required")?;
    let scene = crate::project::Project::open_existing(std::path::Path::new(&path))?;
    let (idx, actor) = scene
        .actors
        .iter()
        .enumerate()
        .find(|(_, a)| a.animation_sections.len() >= 3 && a.foot_keys.len() == 2)
        .context("missing animated actor")?;
    let rig = scene.assets[actor.asset]
        .mesh
        .rig
        .as_ref()
        .context("missing rig")?;
    let [hip, knee, foot] = rig.legs[0].context("missing left leg")?;
    let [start, end] =
        [Foot::Left, Foot::Right].map(|f| *actor.foot_keys[&f].keys().next().unwrap());
    let FootKey::Oriented { position, rotation } = actor.foot_keys[&Foot::Left][&start] else {
        anyhow::bail!("expected an oriented left foot plant");
    };
    let fps = scene.sequence.fps;
    ensure!(
        start < end && fps == 24,
        "expected a 24 fps left to right planted turn"
    );
    let mut prev: Option<(Vec3, Quat)> = None;
    let mut peak_speed = 0.0_f32;
    let mut peak_angular = 0.0_f32;
    let mut worst_drift = 0.0_f32;
    let mut min_bend = f32::INFINITY;
    let mut tested = 0;
    let steps = 16;
    for i in start * steps..=end * steps {
        let frame = i as f32 / steps as f32;
        let world = actor.authored_transform(scene.sequence.sample_subframe(idx, frame), None);
        let sample = actor.evaluated_rig_sample(rig, frame, fps, || world);
        let (_, global) = rig.solved_pose(sample);
        let [a, b, c] = [hip, knee, foot].map(|j| global[j].w_axis.truncate());
        let lifted = rig.global_poses(&rig.blended_pose(sample));
        let raw = [knee, foot].map(|j| lifted[j].w_axis.truncate());
        let bend = |k: Vec3, f: Vec3| (k - a).reject_from_normalized((f - a).normalize());
        let source = bend(raw[0], raw[1]);
        let solved = bend(b, c);
        // At full extension the bend direction is undefined.
        if source.length() > 0.001 && solved.length() > 0.001 {
            min_bend = min_bend.min(source.normalize().dot(solved.normalize()));
            tested += 1;
        }
        let knee_world = world * global[knee];
        let p = knee_world.w_axis.truncate();
        let q = similarity_rotation(knee_world).context("bad shin rotation")?;
        if let Some((last, last_rot)) = prev {
            let rate = (steps * fps) as f32;
            peak_speed = peak_speed.max(p.distance(last) * rate);
            let delta = q.conjugate() * last_rot;
            peak_angular = peak_angular
                .max(2. * delta.xyz().length().atan2(delta.w.abs()).to_degrees() * rate);
        }
        prev = Some((p, q));
        let ankle = world * global[foot];
        worst_drift = worst_drift.max(ankle.w_axis.truncate().distance(position));
        assert!(similarity_rotation(ankle).unwrap().dot(rotation).abs() > 0.99999);
    }
    eprintln!("Turn {start}..={end}: {tested} bent samples, min bend agreement {min_bend:.4}, peak {peak_speed:.3} m/s {peak_angular:.1} deg/s, ankle drift {:.3} mm", 1000.*worst_drift);
    assert!(tested > 0 && min_bend > 0.);
    assert!(worst_drift < 0.004);
    Ok(())
}
