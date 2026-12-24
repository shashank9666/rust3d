//! First-frame planar root lock for an already baked section.
use super::*;

#[derive(Clone, Copy)]
pub(crate) struct RootYawFrame {
    /// Hip position in model space before extraction.
    pub position: Vec3,
    /// Continuous relative rotation around the model's up axis.
    pub yaw: f32,
}

impl Rig {
    fn hip_basis(&self, hip: usize) -> Mat4 {
        let mut basis = Mat4::IDENTITY;
        let mut parent = self.parents[hip];
        while let Some(i) = parent {
            basis = self.local[i].matrix() * basis;
            parent = self.parents[i];
        }
        basis
    }

    fn hip_root_pose(&self, clip: &Clip, hip: usize, time: f32) -> (Vec3, Quat) {
        let node = self.local[hip];
        let mut position = node.location;
        let mut rotation = node.rotation;
        for channel in &clip.channels {
            if channel.node != hip { continue; }
            match channel.kind {
                Property::Translation => position = channel.sample(time).truncate(),
                Property::Rotation => rotation = Quat::from_array(channel.sample(time).to_array()).normalize(),
                _ => {}
            }
        }
        (position, rotation)
    }

    /// Extract the twist of the orientation change about model-space up.
    fn yaw_delta(basis: Quat, initial: Quat, current: Quat) -> Option<f32> {
        let delta = basis * current * initial.conjugate() * basis.conjugate();
        if delta.is_finite() && delta.y * delta.y + delta.w * delta.w > 1e-6 {
            Some(2. * delta.y.atan2(delta.w))
        } else {
            None
        }
    }

    pub(super) fn lock_hip_yaw(&self, clip: usize, reference: f32, local: &mut [Pose]) {
        let Some(&hip) = self.humanoid.get("hips") else { return; };
        let Some(basis) = similarity_rotation(self.hip_basis(hip)) else { return; };
        let (position, rotation) = self.hip_root_pose(&self.clips[clip], hip, reference);
        let current = local[hip].rotation;
        if let Some(yaw) = Self::yaw_delta(basis, rotation, current) {
            local[hip].location = position;
            local[hip].rotation = (basis.conjugate() * Quat::from_rotation_y(-yaw) * basis * current)
                .normalize();
        }
    }

    pub(crate) fn root_yaw_frames(&self, play: Playback, last: u32, fps: u32) -> Result<(f32, Vec<RootYawFrame>)> {
        ensure!(play.valid(self) && !play.repeat && play.walk.is_none() && !play.hips_in_place
            && play.root_yaw_reference.is_none() && (1..=3599).contains(&last.saturating_sub(play.start_frame)),
            "Select one unbaked, non-looping take of 2–3,600 frames without Walk Fit");
        let &hip = self.humanoid.get("hips").context("The rig needs mapped hips")?;
        let clip = &self.clips[play.clip];
        ensure!(self.has_hip_yaw(play.clip) && self.local[hip].matrix.is_none(),
            "This take has no editable mapped hip rotation");
        let mut parent = self.parents[hip];
        while let Some(i) = parent {
            ensure!(!clip.channels.iter().any(|c| c.node == i), "The hips need a static parent chain");
            parent = self.parents[i];
        }
        let basis = self.hip_basis(hip);
        let basis_rot = similarity_rotation(basis).context("The hips parent needs uniform scale")?;
        // Moving the actor also turns any separate weighted skeleton branch.
        // Do not claim a no-snap bake for rigs that would deform differently.
        let mut supported = vec![false; self.local.len()];
        for &bone in &self.order {
            supported[bone] = bone == hip || self.parents[bone].is_some_and(|i| supported[i]);
        }
        ensure!(self.spans.iter().map(|s| s.vertices.len()).sum::<usize>() == self.source.len()
            && self.spans.iter().all(|s| s.vertices.iter().all(|v| {
                v.joints.into_iter().zip(v.weights).all(|(i, w)| {
                    w <= 0. || self.skins[s.skin].joints.get(i as usize).is_some_and(|&j| supported[j])
                })
            })), "All deforming joints must be under the mapped hips, without separate unskinned geometry");

        let reference = self.source_time(play, play.start_frame, fps).context("Invalid source trim")?;
        let (_, initial) = self.hip_root_pose(clip, hip, reference);
        let mut frames = Vec::with_capacity((last - play.start_frame + 1) as usize);
        let mut previous = 0.;
        let mut continuous = 0.;
        for frame in play.start_frame..=last {
            let time = self.source_time(play, frame, fps).context("Invalid source frame")?;
            let (p, rotation) = self.hip_root_pose(clip, hip, time);
            let raw = Self::yaw_delta(basis_rot, initial, rotation)
                .context("The source has an upside-down pose with undefined planar heading")?;
            continuous += (raw - previous + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            previous = raw;
            frames.push(RootYawFrame { position: basis.transform_point3(p), yaw: continuous });
        }
        ensure!(frames.iter().any(|f| f.yaw.abs() > 0.01), "This take has no useful mapped hip yaw");
        Ok((reference, frames))
    }
}
