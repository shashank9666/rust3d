//! Bake mapped hip translation to editable transform keys without applying it in the skin twice.
use super::*;
use crate::{
    rig::Section,
    sequence::{Interpolation, Pose},
};

impl Project {
    /// Recover horizontal travel for already-retargeted rotation-only strips.
    /// The original poses remain untouched; editable actor keys accumulate the
    /// source velocities and blend them across clip transitions.
    pub(crate) fn recover_source_travel(&mut self, actor: usize) -> Result<(usize, f32)> {
        let item = self.actors.get(actor).context("Select a rigged actor")?;
        let sections = &item.animation_sections;
        ensure!(!sections.is_empty(), "Select an actor with library clips on the timeline");
        ensure!(self.sequence.tracks.get(&actor).is_none_or(|keys| keys.is_empty()),
            "Existing Transform keys were left alone. Use an unkeyed actor to recover source travel.");
        ensure!(!item.physics.is_some_and(|p| p.enabled), "Disable simulated physics before adding travel");
        let rig = self.assets[item.asset].mesh.rig.as_ref().context("Missing rig")?;
        ensure!(!sections.iter().any(|s| rig.has_hip_translation(s.playback.clip) && !s.playback.hips_in_place),
            "Some clips still apply hip translation in the pose. Use rotation-only strips to avoid double travel.");
        let origin_frame = sections[0].start();
        let end = sections.last().unwrap().end.min(self.sequence.duration_frames());
        ensure!((2..=3600).contains(&end.saturating_sub(origin_frame)),
            "Use a range of 2 to 3,600 frames to recover travel");
        let recipes: Vec<_> = self.retargeted.iter().copied().filter(|r| r.target == item.asset).collect();
        let embedded = rig.clips.len().checked_sub(recipes.len()).context("Retargeted clip inventory changed")?;
        let world = item.transform();
        let mut paths = Vec::with_capacity(sections.len());
        for section in sections {
            if section.playback.hips_in_place || section.end <= section.start() + 1 {
                paths.push(None);
                continue;
            }
            let recipe = section.playback.clip.checked_sub(embedded).and_then(|i| recipes.get(i));
            let Some(recipe) = recipe else { paths.push(None); continue; };
            let source = self.assets[recipe.source].mesh.rig.as_ref().context("Missing source motion")?;
            let Ok(moving) = rig.retarget_clip(source, recipe.clip, true, recipe.align_facing) else {
                paths.push(None);
                continue;
            };
            let mut with_hips = (**rig).clone();
            let playback = crate::rig::Playback { clip: with_hips.clips.len(), walk: None, ..section.playback };
            with_hips.clips.push(moving);
            let samples = with_hips.hip_motion_track(playback, section.end - 1, self.sequence.fps).ok().and_then(|motion| {
                let steps: Vec<_> = std::iter::once(Vec3::ZERO)
                    .chain(motion.windows(2).map(|p| world.transform_vector3(p[1] - p[0]).with_y(0.))).collect();
                let displacement: Vec3 = steps.iter().copied().sum();
                (displacement.length() >= 0.05).then_some(steps)
            });
            paths.push(samples);
        }
        let count = paths.iter().filter(|p| p.is_some()).count();
        ensure!(count > 0, "No library strips with usable source travel were found");
        let mut sequence = self.sequence.clone();
        let mut position = item.position;
        let mut travelled = 0.;
        let base = Pose { interpolation: Interpolation::Linear, ..Pose::capture(item) };
        for frame in origin_frame..end {
            let step = |i: usize| paths[i].as_ref()
                .and_then(|p| p.get((frame - sections[i].start()) as usize)).copied().unwrap_or(Vec3::ZERO);
            let mut active = sections.iter().enumerate().filter(|(_, s)| s.start() <= frame && frame < s.end);
            if let Some((i, a)) = active.next() {
                let mut delta = step(i);
                if let Some((j, b)) = active.next() {
                    let u = (frame - b.start()) as f32 / (a.end - b.start()) as f32;
                    delta = delta.lerp(step(j), u * u * (3. - 2. * u));
                }
                travelled += delta.length();
                position += delta;
            }
            sequence.key(actor, frame, Pose { position, ..base })?;
        }
        ensure!((0.05..=10_000.).contains(&travelled), "Recovered path distance outside the supported range");
        sequence.set_interpolation(actor, end - 1, Interpolation::Hold);
        self.sequence = sequence;
        Ok((count, travelled))
    }

    /// Create a straight, level path without replacing existing actor transforms.
    pub(crate) fn add_straight_walk_travel(&mut self, actor: usize, index: usize) -> Result<f32> {
        let item = self.actors.get(actor).context("Select a rigged actor")?;
        let mut clip = *item.animation_sections.get(index).context("Select a walk clip")?;
        ensure!(self.sequence.tracks.get(&actor).is_none_or(|keys| keys.is_empty()),
            "This actor already has Transform keys. Keep them and choose Fit Walk to Path instead.");
        ensure!(!item.physics.is_some_and(|p| p.enabled), "Disable simulated physics before adding a walk path");
        ensure!(!clip.playback.hips_in_place, "This clip already had hip motion baked to Transform");
        ensure!(!item.animation_sections.iter().enumerate().any(|(i, s)| i != index && s.start() < clip.end && clip.start() < s.end),
            "Create the walk path before adding transitions");
        let rig = self.assets[item.asset].mesh.rig.as_ref().context("Missing rig")?;
        let last = clip.end.saturating_sub(1).min(self.sequence.last_frame());
        let span = last.saturating_sub(clip.start());
        let world = item.transform();
        ensure!(crate::rig::similarity_rotation(world).is_some(), "Walk travel requires uniform actor scale");
        let (model_travel, frames) = rig.straight_walk_delta(clip.playback, self.sequence.fps, span)?;
        let projected = world.transform_vector3(model_travel);
        ensure!(projected.y.abs() <= projected.with_y(0.).length() * 0.05,
            "Keep the actor upright for a level walk");
        let delta = projected.with_y(0.);
        let distance = delta.length();
        ensure!(distance > 0.001 && distance <= 10_000., "Travel distance is outside the supported range");
        let base = Pose { interpolation: Interpolation::Linear, ..Pose::capture(item) };
        let mut sequence = self.sequence.clone();
        sequence.key(actor, clip.start(), base)?;
        sequence.key(actor, clip.start() + frames, Pose {
            position: base.position + delta, interpolation: Interpolation::Hold, ..base
        })?;
        clip.playback.walk = None;
        self.sequence = sequence;
        self.actors[actor].animation_sections[index] = clip;
        Ok(distance)
    }

    /// Extract translation and planar heading into editable actor keys.
    /// Compensate the first-frame hip pivot so the baked pose does not jump.
    pub(crate) fn bake_root_heading(&mut self, actor: usize) -> Result<(Section, f32)> {
        let item = self.actors.get(actor).context("Select a rigged character")?;
        let [mut clip] = item.animation_sections.as_slice() else {
            anyhow::bail!("Select a character with exactly one body section");
        };
        ensure!(self.sequence.tracks.get(&actor).is_none_or(|keys| keys.is_empty()),
            "The existing Transform track was left untouched");
        ensure!(self.sequence.time_dilation.is_empty(),
            "Bake heading before adding sequence time dilation");
        ensure!(!self.blueprint.affects_actor(actor) && !item.landscape_foot_ik,
            "Disable procedural Transform and landscape placement before baking heading");
        ensure!(!item.physics.is_some_and(|p| p.enabled)
            && !self.sequence.socket_attachments.contains_key(&actor),
            "Disable simulated motion and prop attachment before baking");
        ensure!(item.left_hand_keys.is_empty() && item.right_hand_keys.is_empty()
            && item.left_hand_pole_keys.is_empty() && item.right_hand_pole_keys.is_empty()
            && item.foot_keys.is_empty() && item.foot_target_keys.is_empty()
            && item.foot_pole_keys.is_empty() && item.body_pose_keys.is_empty()
            && !item.spring_bones,
            "Bake heading before authoring IK, FK offsets or spring simulation");
        ensure!(item.rotation.x.rem_euclid(360.).min((-item.rotation.x).rem_euclid(360.)) < 1e-4
            && item.rotation.z.rem_euclid(360.).min((-item.rotation.z).rem_euclid(360.)) < 1e-4,
            "Keep the actor upright before baking planar heading");
        let world = item.transform();
        ensure!(crate::rig::similarity_rotation(world).is_some(),
            "Baking heading requires uniform actor scale");
        let rig = self.assets[item.asset].mesh.rig.as_ref().context("The selected actor has no rig")?;
        let last = clip.end.saturating_sub(1).min(self.sequence.last_frame());
        let (reference, frames) = rig.root_yaw_frames(clip.playback, last, self.sequence.fps)?;
        let pivot = frames[0].position;
        let base = Pose::capture(item);
        let mut sequence = self.sequence.clone();
        let degrees = frames.last().unwrap().yaw.to_degrees();
        for (frame, root) in (clip.start()..=last).zip(frames) {
            let corrected = root.position - glam::Quat::from_rotation_y(root.yaw) * pivot;
            sequence.key(actor, frame, Pose {
                position: base.position + world.transform_vector3(corrected),
                rotation: Vec3::new(0., base.rotation.y + root.yaw.to_degrees(), 0.),
                ..base
            })?;
        }
        sequence.set_interpolation(actor, last, Interpolation::Hold);
        clip.playback.root_yaw_reference = Some(reference);
        self.sequence = sequence;
        self.actors[actor].animation_sections[0] = clip;
        Ok((clip, degrees))
    }

    /// Starts at the actor's current position and stays at the final position.
    /// Intentionally limited to one non-looping section and an unkeyed actor:
    /// retiming or blending a baked path should not silently rewrite other keys.
    pub(crate) fn bake_hip_motion(&mut self, actor: usize, section: usize) -> Result<Section> {
        let item = self.actors.get(actor).context("Select a rigged actor")?;
        let mut clip = *item
            .animation_sections
            .get(section)
            .context("Select an animation section")?;
        ensure!(
            item.animation_sections.len() == 1 && !clip.playback.repeat,
            "Bake an actor with a single non-looping section"
        );
        ensure!(
            self.sequence
                .tracks
                .get(&actor)
                .is_none_or(|keys| keys.is_empty()),
            "Remove or move the actor's transform keys before baking"
        );
        ensure!(
            !item.physics.is_some_and(|physics| physics.enabled),
            "Disable simulated physics before baking actor motion"
        );
        let rig = self.assets[item.asset]
            .mesh
            .rig
            .as_ref()
            .context("Missing rig")?;
        let last = clip.end.min(self.sequence.last_frame());
        let first = clip.start();
        let moves = rig.hip_motion_track(clip.playback, last, self.sequence.fps)?;
        let origin = moves[0];
        let world = item.transform();
        let base = Pose::capture(item);
        let mut sequence = self.sequence.clone();
        for (frame, motion) in (first..=last).zip(moves) {
            let position = base.position + world.transform_vector3(motion - origin);
            sequence.key(actor, frame, Pose { position, ..base })?;
        }
        sequence.set_interpolation(actor, last, Interpolation::Hold);
        clip.playback.hips_in_place = true;
        self.sequence = sequence;
        self.actors[actor].animation_sections[section] = clip;
        Ok(clip)
    }
}

#[cfg(test)]
#[test]
#[ignore = "uses local Quaternius pack and the owner's Cyberpunk VRM"]
fn native_walk_forward_creates_real_travel_and_keeps_original_keys_safe() -> Result<()> {
    use anyhow::Context as _;
    let vrm = std::env::var_os("R3D_WALK_TARGET").context("VRM target")?;
    let library = std::env::var_os("R3D_WALK_PACK").context("Quaternius motion pack")?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let dst = project.import(Path::new(&vrm))?;
    let src = project.import(Path::new(&library))?;
    let take = project.assets[src].mesh.rig.as_ref().context("library rig")?
        .retarget_sources().iter().position(|clip| clip.name == "Walk_Loop").context("Walk_Loop")?;
    let clip = project.install_retargeted_clip(dst, src, take, false)?;
    let actor = project.place(dst)?;
    project.actors[actor].position = Vec3::new(2., 0.5, 1.);
    project.actors[actor].rotation.y = 48.;
    project.actors[actor].animation_sections.push(Section {
        playback: crate::rig::Playback { start_frame: 8, repeat: true, ..crate::rig::Playback::new(clip) },
        end: 81,
    });
    let base = project.actors[actor].position;
    assert!(project.sequence.sample(actor, 8).is_none());
    let distance = project.add_straight_walk_travel(actor, 0)?;
    assert!((0.5..8.0).contains(&distance), "walk should move several metres over three seconds: {distance}");
    let keys = project.sequence.tracks[&actor].clone();
    assert_eq!(keys.len(), 2);
    let first = project.sequence.sample(actor, 8).unwrap();
    let middle = project.sequence.sample(actor, 44).unwrap();
    let last = project.sequence.sample(actor, 80).unwrap();
    assert_eq!(first.position, base);
    assert!((first.position.distance(middle.position) - distance * 0.5).abs() < 1e-4);
    assert!((first.position.distance(last.position) - distance).abs() < 1e-4);
    assert_eq!(last.position.y, first.position.y);
    assert_eq!(project.sequence.sample(actor, 90), Some(last));
    assert!(project.add_straight_walk_travel(actor, 0).is_err());
    assert_eq!(project.sequence.tracks[&actor], keys);
    project.save()?;
    let saved = Project::open_existing(dir.path())?;
    assert_eq!(saved.sequence.sample(actor, 80), Some(last));
    assert_eq!(saved.actors[actor].animation_sections, project.actors[actor].animation_sections);
    Ok(())
}


#[cfg(test)]
#[test]
#[ignore = "read-only test of the saved local bicycle scene"]
fn cropped_bvh_source_travel_recovers_the_existing_cyberpunk_sequence() -> Result<()> {
    let path = std::env::var_os("R3D_WALK_SAVED_PROJECT").context("Saved bicycle folder")?;
    let mut project = Project::open_existing(Path::new(&path))?;
    let actor = project.actors.iter().position(|a| a.name == "cyberpunk_girl")
        .context("Cyberpunk actor in saved scene")?;
    let sections = project.actors[actor].animation_sections.clone();
    let position = project.actors[actor].position;
    assert!(sections.len() >= 2, "expected multiple existing strips");
    assert!(project.sequence.sample(actor, 0).is_none(), "expected unkeyed actor");
    let (sources, distance) = project.recover_source_travel(actor)?;
    assert!(sources >= 2 && distance > 1., "expected meaningful travel, got {sources} clips / {distance}m");
    assert_eq!(project.actors[actor].animation_sections, sections);
    let path = &project.sequence.tracks[&actor];
    assert!(path.values().all(|p| (p.position.y - position.y).abs() < 1e-6));
    assert!(path.values().any(|p| p.position.distance(position) > 0.5));
    assert!(project.recover_source_travel(actor).is_err(), "never overwrite existing transforms");
    eprintln!("Recovered {distance:.2} m from {sources} of the selected actor's existing strips; original files were not edited.");
    Ok(())
}


#[cfg(test)]
#[test]
fn recover_looping_source_travel_unwraps_trimmed_cycles_and_survives_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (source, target) = crate::rig::test_retarget_pair_with_motion(dir.path())?;
    let mut project = Project::create(dir.path(), "Loop travel")?;
    let source = project.import(&source)?;
    let target = project.import(&target)?;
    let clip = project.install_retargeted_clip(target, source, 0, false)?;
    let actor = project.place(target)?;
    let item = &mut project.actors[actor];
    item.position = Vec3::new(2., 0.5, 1.);
    item.rotation.y = 90.;
    let initial = item.position;
    let step = item.transform().transform_vector3(Vec3::X * (0.8 * 1.5 / 24.)).with_y(0.);
    let section = Section {
        playback: crate::rig::Playback {
            start_frame: 10,
            phase_frames: 5,
            source_in: 0.25,
            source_out: Some(0.75),
            speed: 1.5,
            ..crate::rig::Playback::new(clip)
        },
        end: 39,
    };
    item.animation_sections.push(section);
    let (count, distance) = project.recover_source_travel(actor)?;
    assert_eq!(count, 1);
    assert!((distance - 28. * step.length()).abs() < 1e-4, "{distance}");
    let verify = |p: &Project| {
        assert_eq!(p.actors[actor].animation_sections, [section]);
        for frame in 10..39 {
            let position = p.sequence.sample(actor, frame).unwrap().position;
            assert!(position.abs_diff_eq(initial + step * ((frame - 10) as f32), 1e-4),
                "loop discontinuity at frame {frame}: {position:?}");
        }
        assert_eq!(p.sequence.sample(actor, 50), p.sequence.sample(actor, 38));
    };
    verify(&project);
    assert!(project.recover_source_travel(actor).is_err(), "do not replace edited keys");
    verify(&project);
    project.save()?;
    verify(&Project::open_existing(&project.root)?);
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "uses the local 100STYLE forward walk and owner's Cyberpunk VRM"]
fn native_loop_source_travel_crosses_real_bvh_wraps_on_vrm() -> Result<()> {
    let target = std::env::var_os("R3D_WALK_TARGET").context("VRM target")?;
    let source = std::env::var_os("R3D_LOOP_BVH").context("Moving BVH source")?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Real loop travel")?;
    let source = project.import(Path::new(&source))?;
    let target = project.import(Path::new(&target))?;
    let clip = project.install_retargeted_clip(target, source, 0, false)?;
    let actor = project.place(target)?;
    let section = Section {
        playback: crate::rig::Playback { source_out: Some(1.), ..crate::rig::Playback::new(clip) },
        end: 80,
    };
    project.actors[actor].animation_sections.push(section);
    let (count, distance) = project.recover_source_travel(actor)?;
    assert_eq!(count, 1);
    assert!((0.5..15.).contains(&distance), "unexpected walk travel: {distance}");
    let keys = &project.sequence.tracks[&actor];
    let peak_step = (1..80).map(|i| keys[&i].position.distance(keys[&(i-1)].position))
        .fold(0_f32, f32::max);
    assert!(peak_step < distance * 0.06, "loop warp: peak {peak_step:.3} m over {distance:.3} m");
    assert!(keys.values().all(|key| key.position.y == keys[&0].position.y));
    assert_eq!(project.actors[actor].animation_sections, [section]);
    eprintln!("Retargeted 100STYLE walk: {distance:.3} m over 79 intervals, largest step {peak_step:.3} m");
    Ok(())
}
