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
                toe_local: None,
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

fn test_bake(
    project: &mut crate::project::Project,
    asset: usize,
    source: usize,
    clip: usize,
    rotation: Vec3,
) -> Result<(usize, Vec<Vec3>)> {
    let moving = project.install_retargeted_clip(asset, source, clip, true)?;
    let plain = project.install_retargeted_clip(asset, source, clip, false)?;
    let idx = project.place(asset)?;
    let actor = &mut project.actors[idx];
    actor.position = Vec3::new(2., 0., 4.);
    actor.rotation = rotation;
    actor.scale = 1.2;
    let world = actor.transform();
    let section = Section {
        playback: Playback {
            start_frame: 9,
            repeat: false,
            source_in: 0.05,
            speed: 1.1,
            ..Playback::new(moving)
        },
        end: 22,
    };
    actor.animation_sections = vec![section];
    let rig = project.assets[asset].mesh.rig.as_ref().unwrap().clone();
    let hip = rig.humanoid["hips"];
    let hips = |sample| rig.solved_pose(sample).1[hip].w_axis.truncate();
    let fps = project.sequence.fps;
    let moving_at = |f| hips(rig.sample(None, &[section], f, fps));
    let nonmoving = Section {
        playback: Playback {
            clip: plain,
            ..section.playback
        },
        ..section
    };
    let plain_at = |f| hips(rig.sample(None, &[nonmoving], f, fps));
    let first = section.start() as f32;
    let samples: Vec<_> = (section.start()..section.end)
        .map(|f| world.transform_point3(plain_at(first) + moving_at(f as f32) - moving_at(first)))
        .collect();
    let travel = samples[0].distance(*samples.last().unwrap());
    assert!(
        travel > 0.01,
        "expected meaningful root travel; got {travel}m"
    );
    let baked = project.bake_hip_motion(idx, 0)?;
    assert!(baked.playback.hips_in_place);
    assert!(project.bake_hip_motion(idx, 0).is_err());
    for (f, wanted) in (section.start()..section.end).zip(samples.iter()) {
        let sample = rig.sample(None, &[baked], f as f32, fps);
        let unkeyed = rig
            .solved_pose(rig.sample(None, &[nonmoving], f as f32, fps))
            .0;
        let (local, _) = rig.solved_pose(sample);
        assert!(hips(sample).distance(plain_at(f as f32)) < 1e-5);
        assert!(local
            .iter()
            .zip(unkeyed)
            .all(|(a, b)| a.rotation.dot(b.rotation).abs() > 0.99999));
        let posed = project.actors[idx].authored_transform(project.sequence.sample(idx, f), None);
        assert!(posed.transform_point3(hips(sample)).distance(*wanted) < 2e-5);
    }
    eprintln!("Actor {idx}: {travel:.3} m of source travel baked once to Transform keys");
    Ok((idx, samples))
}

#[test]
fn root_bake_is_atomic_when_there_are_existing_keys_and_persists_without_duplication() -> Result<()>
{
    use crate::{project::Project, sequence::Pose as Key};
    let temp = tempfile::tempdir()?;
    let mut project = Project::create(temp.path(), "Baked root motion")?;
    let (src, dest) = test_retarget_pair_with_motion(temp.path())?;
    let src = project.import(&src)?;
    let dest = project.import(&dest)?;
    let (idx, samples) = test_bake(&mut project, dest, src, 0, Vec3::new(0., 38., 0.))?;
    let original = project.actors[idx].animation_sections[0];
    let accepted = project.sequence.tracks[&idx].clone();
    project.actors[idx].animation_sections[0]
        .playback
        .hips_in_place = false;
    assert!(project.bake_hip_motion(idx, 0).is_err());
    assert_eq!(project.sequence.tracks[&idx], accepted);
    assert!(
        !project.actors[idx].animation_sections[0]
            .playback
            .hips_in_place
    );
    project.actors[idx].animation_sections[0] = original;
    assert_ne!(
        project.sequence.sample(idx, 21),
        Some(Key::capture(&project.actors[idx]))
    );
    project.save()?;
    let reopened = Project::open(&project.root)?;
    check_baked_reopen(&reopened, idx, &samples)?;
    Ok(())
}

fn check_baked_reopen(
    scene: &crate::project::Project,
    idx: usize,
    expected: &[Vec3],
) -> Result<()> {
    let item = &scene.actors[idx];
    let rig = scene.assets[item.asset]
        .mesh
        .rig
        .as_ref()
        .context("missing saved rig")?;
    assert!(item.animation_sections[0].playback.hips_in_place);
    for (frame, &point) in (item.animation_sections[0].start()..).zip(expected) {
        let world = item.authored_transform(scene.sequence.sample(idx, frame), None);
        let sample = item.evaluated_rig_sample(rig, frame as f32, scene.sequence.fps, || world);
        let hip = (world * rig.solved_pose(sample).1[rig.humanoid["hips"]])
            .w_axis
            .truncate();
        assert!(
            hip.distance(point) < 2e-5,
            "root travel changed reopening frame {frame}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "set RUST3D_MOTION_SOURCE to a real locomotion GLB and RE5_TEST_VRM/RUST3D_SECOND_RIG to a real VRM and a second humanoid"]
fn same_real_glb_drives_two_differently_proportioned_avatars() -> Result<()> {
    use crate::project::Project;
    use std::path::PathBuf;
    let files = ["RUST3D_MOTION_SOURCE", "RE5_TEST_VRM", "RUST3D_SECOND_RIG"].map(|k| {
        std::env::var_os(k)
            .map(PathBuf::from)
            .with_context(|| format!("{k} required"))
    });
    let [src, vrm_a, vrm_b] = files;
    let temp = tempfile::tempdir()?;
    let mut scene = Project::create(temp.path(), "Real root motion checks")?;
    let src = scene.import(&src?)?;
    let a = scene.import(&vrm_a?)?;
    let b = scene.import(&vrm_b?)?;
    let sources = scene.assets[src]
        .mesh
        .rig
        .as_ref()
        .context("source has no skeleton")?;
    let walk = sources
        .retarget_sources()
        .iter()
        .position(|c| c.name == "Walk_Relaxed")
        .context("choose a real Maya locomotion source")?;
    let proportions = [a, b].map(|i| {
        let rig = scene.assets[i].mesh.rig.as_ref().unwrap();
        let globals = rig.global_poses(&rig.local);
        let at = |name| globals[rig.humanoid[name]].w_axis.truncate();
        [
            at("hips").distance(at("leftFoot")),
            at("leftUpperArm").distance(at("leftHand")),
        ]
    });
    assert_ne!(proportions[0], proportions[1]);
    assert!(
        (proportions[0][0] / proportions[0][1] - proportions[1][0] / proportions[1][1]).abs()
            > 0.025
    );
    eprintln!("Different real rig proportions (hip→ankle / shoulder→wrist): {proportions:?}");
    let a = test_bake(&mut scene, a, src, walk, Vec3::new(0., 37., 0.))?;
    let b = test_bake(&mut scene, b, src, walk, Vec3::new(0., -42., 0.))?;
    scene.save()?;
    let reopened = Project::open(&scene.root)?;
    check_baked_reopen(&reopened, a.0, &a.1)?;
    check_baked_reopen(&reopened, b.0, &b.1)?;
    Ok(())
}

#[test]
fn motion_curve_keeps_positions_and_removes_speed_steps() -> Result<()> {
    use crate::sequence::{Interpolation, Pose, Sequence};
    let make = |position: Vec3, degrees: f32, interpolation| Pose {
        position,
        rotation: Vec3::Y * degrees,
        scale: 1.,
        scale_axes: Vec3::ONE,
        interpolation,
    };
    let mut sequence = Sequence::default();
    let keys = [
        (0, make(Vec3::ZERO, 0., Interpolation::Hold)),
        (12, make(Vec3::ZERO, 0., Interpolation::Linear)),
        (36, make(Vec3::Z, 15., Interpolation::Linear)),
        (
            60,
            make(Vec3::new(0.5, 0., 2.5), 60., Interpolation::Linear),
        ),
        (84, make(Vec3::new(1.2, 0., 3.), 90., Interpolation::Hold)),
    ];
    for (f, p) in keys {
        sequence.key(0, f, p)?;
        sequence.set_interpolation(0, f, p.interpolation);
    }
    let before = root_jumps(&sequence, 0);
    assert!(before.0 > 0.5 && before.1 > 15.);
    assert!(sequence.smooth_actor_motion(0));
    assert!(!sequence.smooth_actor_motion(0));
    let after = root_jumps(&sequence, 0);
    assert!(after.0 < 0.01 && after.1 < 0.4);
    for (f, p) in keys {
        let actual = sequence.sample(0, f).unwrap();
        assert_eq!(actual.position, p.position);
        assert_eq!(actual.rotation, p.rotation);
        if p.interpolation == Interpolation::Hold {
            assert_eq!(actual.interpolation, p.interpolation);
        }
    }
    let loaded: Sequence = serde_json::from_slice(&serde_json::to_vec(&sequence)?)?;
    assert_eq!(
        loaded.sample_subframe(0, 58.22),
        sequence.sample_subframe(0, 58.22)
    );
    Ok(())
}

fn root_jumps(sequence: &crate::sequence::Sequence, index: usize) -> (f32, f32) {
    let mut peak = (0.0_f32, 0.0_f32);
    let step = 1. / 128.;
    let h = sequence.fps as f32 / step;
    for &frame in sequence.tracks[&index].keys() {
        if frame == 0 || frame == sequence.last_frame() {
            continue;
        }
        let f = frame as f32;
        let before = sequence.sample_subframe(index, f - step).unwrap();
        let exact = sequence.sample(index, frame).unwrap();
        let after = sequence.sample_subframe(index, f + step).unwrap();
        peak.0 = peak
            .0
            .max((exact.position - before.position).distance(after.position - exact.position) * h);
        peak.1 = peak
            .1
            .max((exact.rotation - before.rotation).distance(after.rotation - exact.rotation) * h);
    }
    peak
}

#[test]
#[ignore = "requires RUST3D_MOTION_PROJECT pointing at the real idle, walk, turn, stop shot"]
fn real_walk_turn_overlaps_keep_poses_and_ramp_actor_velocity() -> Result<()> {
    use crate::project::Project;
    let value =
        std::env::var_os("RUST3D_MOTION_PROJECT").context("Missing RUST3D_MOTION_PROJECT")?;
    let scene = Project::open_existing(std::path::Path::new(&value))?;
    let (idx, actor) = scene
        .actors
        .iter()
        .enumerate()
        .find(|(idx, a)| a.animation_sections.len() >= 3 && scene.sequence.tracks.contains_key(idx))
        .context("Missing animated actor and transform path")?;
    let rig = scene.assets[actor.asset]
        .mesh
        .rig
        .as_ref()
        .context("No rig")?;
    let original = root_jumps(&scene.sequence, idx);
    let mut fixed = scene.sequence.clone();
    assert!(fixed.smooth_actor_motion(idx));
    let actual = root_jumps(&fixed, idx);
    eprintln!("Authored root speed discontinuity: {:.3} to {:.3} m/s; rotation speed step {:.2} to {:.2} deg/s",original.0,actual.0,original.1,actual.1);
    assert!(original.0 > 0.1 && actual.0 < 0.015);
    assert!(actual.1 < 0.75);
    let joints = [
        "hips",
        "head",
        "leftHand",
        "rightHand",
        "leftLowerLeg",
        "rightLowerLeg",
        "leftFoot",
        "rightFoot",
    ]
    .map(|name| rig.humanoid[name]);
    let evaluate = |f| {
        let world = actor.authored_transform(fixed.sample_subframe(idx, f), None);
        let sample = actor.evaluated_rig_sample(rig, f, fixed.fps, || world);
        let (_, joints_world) = rig.solved_pose(sample);
        joints.map(|i| world.transform_point3(joints_world[i].w_axis.truncate()))
    };
    let mut peak = 0.0_f32;
    for clips in actor.animation_sections.windows(2) {
        let (prev, next) = (clips[0], clips[1]);
        assert!(next.start() < prev.end);
        for frame in [next.start(), prev.end] {
            let a = evaluate(frame as f32 - 1. / 512.);
            let b = evaluate(frame as f32 + 1. / 512.);
            for (a, b) in a.into_iter().zip(b) {
                peak = peak.max(a.distance(b));
            }
        }
    }
    eprintln!(
        "Largest joint step at blend boundaries: {:.3} mm (across 1/256 frame)",
        peak * 1000.
    );
    assert!(peak < 0.001);
    Ok(())
}

#[test]
#[ignore = "requires RE5_TEST_VRM mapped ankle/toe VRM for flat and slope grounding"]
fn real_character_stance_on_flat_and_sloped_landscape() -> Result<()> {
    use crate::{
        landscape::{GridSpec, TerrainRecord},
        project::Project,
    };
    let temp = tempfile::tempdir()?;
    let file = std::env::var_os("RE5_TEST_VRM").context("Missing RE5_TEST_VRM")?;
    let mut scene = Project::create(temp.path(), "Grounded turn")?;
    let asset = scene.import(std::path::Path::new(&file))?;
    let index = scene.place(asset)?;
    let rig = scene.assets[asset].mesh.rig.clone().context("No VRM rig")?;
    let grid = GridSpec::new(2, 2, [4., 4.])?;
    let terrain = scene.create_terrain_with_record(Some(
        TerrainRecord::flat().with_native_heightmap(grid, vec![32768; 4], 100.)?,
    ))?;
    assert_eq!(scene.terrain_actor(), Some(terrain));
    let foot = Foot::Left;
    let [_, _, ankle] = rig.legs[foot.slot()].context("No left leg")?;
    let toe = rig.humanoid["leftToes"];
    let rest = rig.global_poses(&rig.local);
    let heel_local = rest[ankle]
        .inverse()
        .transform_point3(rest[ankle].w_axis.truncate().with_y(0.) - Vec3::Z * 0.07);
    let actor = scene.actors[index].clone();
    let start_y = -0.12;
    let mut last_key = None;
    for slope in [0.0_f32, 0.2] {
        let offset = (2. * slope * 128.) as u16;
        scene.restore_terrain(TerrainRecord::flat().with_native_heightmap(
            grid,
            vec![
                32768 - offset,
                32768 - offset,
                32768 + offset,
                32768 + offset,
            ],
            100.,
        )?)?;
        let world = Mat4::from_translation(Vec3::Y * start_y);
        let sample = actor.rig_sample(&rig, 0., 24);
        let current = world * rig.foot_transform(sample, foot).unwrap();
        let (point, normal) = scene
            .landscape_foot_patch(current.w_axis.truncate(), 1.)
            .context("no floor under ankle")?;
        assert!(normal.distance(Vec3::new(0., 1., -slope).normalize()) < 0.01);
        let plant = rig
            .surface_foot_plant(foot, current, 1., point, normal)
            .context("no weighted neutral sole")?;
        let mut actor = actor.clone();
        actor.foot_keys.insert(foot, [(0, plant)].into());
        let FootKey::Grounded {
            position, rotation, ..
        } = plant
        else {
            anyhow::bail!("missing ground alignment");
        };
        let sole_up = rotation * (similarity_rotation(rest[ankle]).unwrap().conjugate() * Vec3::Y);
        assert!(sole_up.distance(normal) < 1e-4);
        let mut drift: f32 = 0.;
        let mut heel_drift: f32 = 0.;
        let mut toe_drift: f32 = 0.;
        let mut free: f32 = 0.;
        let mut reference = None;
        for i in 0..=128 {
            let t = i as f32 / 128.;
            let f = t * 16.;
            let world = Mat4::from_rotation_translation(
                Quat::from_rotation_y(35.0_f32.to_radians() * t),
                Vec3::new(0.11 * t, start_y + 0.08 * slope * t, 0.08 * t),
            );
            let sample = actor.evaluated_rig_sample(&rig, f, 24, || world);
            let (_, solved) = rig.solved_pose(sample);
            let ankle_world = world * solved[ankle];
            let heel = ankle_world.transform_point3(heel_local);
            let toe = world.transform_point3(solved[toe].w_axis.truncate());
            let (h, to) = *reference.get_or_insert((heel, toe));
            drift = drift.max(position.distance(ankle_world.w_axis.truncate()));
            heel_drift = heel_drift.max(h.distance(heel));
            toe_drift = toe_drift.max(to.distance(toe));
            assert!(
                similarity_rotation(ankle_world)
                    .unwrap()
                    .dot(rotation)
                    .abs()
                    > 0.99999
            );
            let unheld = world
                * rig
                    .foot_transform(actor.rig_sample(&rig, f, 24), foot)
                    .unwrap();
            free = free.max(unheld.w_axis.truncate().distance(current.w_axis.truncate()));
        }
        eprintln!("Floor slope {slope:.2}: free travel {:.1} mm, ankle/heel/toe drift {:.4}/{:.4}/{:.4}mm",1000.*free,1000.*drift,1000.*heel_drift,1000.*toe_drift);
        assert!(free > 0.05 && drift < 0.001 && heel_drift < 0.001 && toe_drift < 0.001);
        let mut previous: Option<Vec3> = None;
        for i in 0..=640 {
            let t = i as f32 / 640.;
            let world = Mat4::from_translation(Vec3::new(1.4 * t, start_y, 0.1));
            let sample = actor.evaluated_rig_sample(&rig, 16. + 32. * t, 24, || world);
            let at = world.transform_point3(rig.foot_position(sample, foot).unwrap());
            if let Some(prev) = previous {
                assert!(
                    at.distance(prev) < 0.02,
                    "plant popped at step {i}: {at:?} vs {prev:?}"
                );
            }
            previous = Some(at);
            if i == 640 {
                let free = world.transform_point3(
                    rig.foot_position(actor.rig_sample(&rig, 48., 24), foot)
                        .unwrap(),
                );
                assert!(at.distance(free) < 1e-5);
            }
        }
        last_key = Some(plant);
    }
    scene.actors[index]
        .foot_keys
        .insert(foot, [(0, last_key.unwrap())].into());
    scene.save()?;
    let reopened = Project::open(&scene.root)?;
    assert_eq!(
        reopened.actors[index].foot_keys[&foot][&0],
        last_key.unwrap()
    );
    Ok(())
}
