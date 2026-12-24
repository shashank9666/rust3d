//! Opt-in, seek-stable stride matching for a straight, level, in-place walk.
//! Calibrate once in the editor; no previous-frame state, physics or floor probes.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct WalkFit {
    forward: Vec3,
    pub(crate) stride: f32,
    pub(crate) cadence: f32,
}

impl WalkFit {
    pub(super) fn valid(self) -> bool {
        self.forward.is_normalized()
            && self.forward.y.abs() < 1e-4
            && (0.35..=1.18).contains(&self.stride)
            && (0.72..=1.2).contains(&self.cadence)
    }
}

fn point(matrix: Mat4) -> Vec3 {
    matrix.w_axis.truncate()
}

impl Rig {
    /// Match motion over the central portion of a shot so that idle crossfades
    /// and a short ease into the next shot don't set the pace for the whole walk.
    pub(crate) fn fit_walk(
        &self,
        section: Section,
        fps: u32,
        world: impl Fn(f32) -> Mat4,
    ) -> Result<WalkFit> {
        let play = section.playback;
        ensure!(
            play.valid(self) && section.end > section.start() && fps > 0,
            "Select a valid walk section"
        );
        let span = (section.end - section.start()) as f32;
        let a = section.start() as f32 + span * 0.2;
        let b = a + span * 0.6;
        let start = world(a);
        let basis = similarity_rotation(start).context("Walk fit requires uniform scale")?;
        let end = world(b);
        ensure!(
            similarity_rotation(end).is_some_and(|q| q.dot(basis).abs() > 0.995),
            "Split the turn from the straight walk before fitting"
        );
        let delta = start.inverse().transform_vector3(point(end) - point(start));
        let horizontal = delta.with_y(0.);
        let forward = horizontal
            .try_normalize()
            .context("Key a forward actor path first")?;
        ensure!(
            delta.y.abs() < 0.05 * horizontal.length(),
            "Walk fit needs a level path"
        );
        let speed = horizontal.length() * fps as f32 / (b - a);
        let ratio = speed / self.walk_step_speed(play, forward)?;
        let cadence = ratio.sqrt().clamp(0.72, 1.2);
        let fit = WalkFit {
            forward,
            stride: ratio / cadence,
            cadence,
        };
        ensure!(
            fit.valid(),
            "Path speed is too far from this walk. Adjust clip speed or distance."
        );
        Ok(fit)
    }

    /// Derive forward speed from the alternating stance feet, in target model space.
    fn walk_step_speed(&self, play: Playback, forward: Vec3) -> Result<f32> {
        ensure!(play.valid(self), "Select a valid walk section");
        let [Some(l), Some(r)] = self.legs else {
            anyhow::bail!("The rig needs two mapped legs")
        };
        let hip = *self
            .humanoid
            .get("hips")
            .context("The rig needs mapped hips")?;
        let clip = &self.clips[play.clip];
        ensure!(
            play.root_yaw_reference.is_none() && (play.hips_in_place || !clip
                .channels
                .iter()
                .any(|c| c.node == hip && c.kind == Property::Translation)),
            "Use a rotation-only in-place walk. Disable Include Hip Motion when retargeting."
        );
        let (from, to) = play.source_range(clip.duration).context("Bad walk trim")?;
        let dt = (to - from) / 96.;
        ensure!(dt > 1e-6, "Walk clip is too short");
        let rest = self.global_poses(&self.local);
        let legs = [l, r];
        let reach = point(rest[l[0]]).distance(point(rest[l[2]]));
        ensure!(reach.is_finite() && reach > 1e-5, "No usable leg length");
        // The lower ankle should be receding along the direction of travel.
        // Measure the target skeleton after retargeting, not the source's stature.
        let mut receding = vec![];
        let mut supports = [0, 0];
        let mut previous = [Vec3::ZERO; 2];
        for i in 0..=96 {
            let pose = self.sample_local(Some(Moment {
                clip: play.clip,
                hips_in_place: play.hips_in_place,
                root_yaw_reference: None,
                time: from + i as f32 * dt,
                walk: None,
            }));
            let globals = self.global_poses(&pose);
            let ankles = legs.map(|[_, _, foot]| point(globals[foot]) - point(rest[foot]));
            let lower = usize::from(ankles[1].y < ankles[0].y);
            if i > 0 && ankles[lower].y.abs() < reach * 0.14 {
                let v = (previous[lower] - ankles[lower]).dot(forward) / dt;
                if v.is_finite() && v > 0.1 * reach {
                    receding.push(v);
                    supports[lower] += 1;
                }
            }
            previous = ankles;
        }
        ensure!(
            supports.iter().all(|&n| n >= 12),
            "Need alternating forward steps on both feet"
        );
        receding.sort_by(f32::total_cmp);
        Ok(receding[receding.len() / 2] * play.speed)
    }

    pub(crate) fn straight_walk_delta(&self, play: Playback, fps: u32, span: u32) -> Result<(Vec3, u32)> {
        let forward = super::retarget_facing::forward(self).context("Could not resolve this avatar's forward direction")?;
        let speed = self.walk_step_speed(play, forward)?;
        ensure!(fps > 0 && speed.is_finite() && speed > 0.001, "No usable forward walk speed");
        let count = if play.repeat { span } else {
            let (from, to) = play.source_range(self.clips[play.clip].duration).context("Bad walk trim")?;
            ((to - from) * fps as f32 / play.speed).ceil().max(0.) as u32
        };
        let count = if play.repeat { count } else { count.saturating_sub(play.phase_frames).min(span) };
        ensure!(count > 0, "The source walk is already at its end");
        Ok((forward * (speed * count as f32 / fps as f32), count))
    }

    /// Modify only this clip's sampled pose. User-authored plants and hand IK
    /// run after crossfading, so they retain priority and world-space meaning.
    pub(super) fn apply_walk_fit(&self, local: &mut [Pose], fit: WalkFit) -> Option<()> {
        let hip = *self.humanoid.get("hips")?;
        let legs = [self.legs[0]?, self.legs[1]?];
        if local[hip].matrix.is_some() {
            return None;
        }
        let rest = self.global_poses(&self.local);
        let global = self.global_poses(local);
        let hips_parent = self.parents[hip].map_or(Mat4::IDENTITY, |p| global[p]);
        similarity_rotation(hips_parent)?;
        let [l, r] = legs;
        let leg_length = point(rest[l[0]]).distance(point(rest[l[2]]));
        let side = (point(rest[l[0]]) - point(rest[r[0]]))
            .with_y(0.)
            .try_normalize()?;
        let heights = legs.map(|[_, _, ankle]| point(global[ankle]).y - point(rest[ankle]).y);
        let weight = ((heights[1] - heights[0]) / (0.13 * leg_length)).clamp(-1., 1.);
        let sway = side * (leg_length * 0.022 * weight);
        let mut lift = 0.0f32;
        let mut targets = [(Vec3::ZERO, Quat::IDENTITY); 2];
        for (i, [upper, lower, ankle]) in legs.into_iter().enumerate() {
            let root = point(global[upper]);
            let knee = point(global[lower]);
            let foot = point(global[ankle]);
            let neutral = point(rest[ankle]);
            let height = (heights[i] - heights[1 - i]).max(0.);
            let ground = crate::pose_ik::smooth_fade(height / (0.1 * leg_length));
            let goal = (foot + fit.forward * (foot - neutral).dot(fit.forward) * (fit.stride - 1.))
                .with_y(neutral.y + height * fit.stride.sqrt());
            // Reserve a slight knee bend even at heel strike. Keep the swing
            // foot clear while supporting the pelvis on the stance side.
            let reach = (root.distance(knee) + knee.distance(foot)) * 0.994;
            let horizontal = (goal - root - sway).with_y(0.).length_squared();
            let drop = goal.y + (reach * reach - horizontal).max(0.).sqrt() - root.y;
            lift = lift.min(drop);
            let rotation = similarity_rotation(global[ankle])?
                .slerp(similarity_rotation(rest[ankle])?, ground);
            targets[i] = (goal, rotation);
        }
        let offset = sway + Vec3::Y * lift.max(-0.13 * leg_length);
        local[hip].location += hips_parent.inverse().transform_vector3(offset);
        let shifted = self.global_poses(local);
        for (chain, (goal, rotation)) in legs.into_iter().zip(targets) {
            let [upper, lower, ankle] = chain;
            // A nearly straight retargeted knee has an unstable bend plane.
            let pole = point(shifted[lower]) + fit.forward * leg_length;
            self.apply_limb_with_pole(chain, local, &shifted, goal, Some(pole), 1.0);
            let parent = self.parents[upper].map_or(Mat4::IDENTITY, |p| shifted[p]);
            let shin = similarity_rotation(parent * local[upper].matrix() * local[lower].matrix())?;
            local[ankle].rotation = (shin.conjugate() * rotation).normalize();
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pose_ik::Foot;

    // Two 90 cm legs, 1 m/s in-place gait. Each ankle travels 50 cm
    // backwards in stance and swings forward in the other half-cycle.
    fn biped() -> Rig {
        let pose = |location| Pose {
            location,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            matrix: None,
        };
        let mut local = vec![pose(Vec3::Y)];
        let mut channels = Vec::new();
        for side in 0..2 {
            let x = if side == 0 { 0.09 } else { -0.09 };
            local.extend([
                pose(Vec3::X * x),
                pose(Vec3::NEG_Y * 0.45),
                pose(Vec3::NEG_Y * 0.45),
            ]);
            for joint in 0..3 {
                let times: Vec<f32> = (0..=48).map(|i| i as f32 / 48.).collect();
                let values = times
                    .iter()
                    .map(|t| {
                        let u = (t + side as f32 * 0.5).fract();
                        let z = (u - 0.5).abs() - 0.25;
                        let down =
                            0.85 - 0.14 * ((u - 0.5).max(0.) * std::f32::consts::TAU).sin().powi(2);
                        let alpha = (-z).atan2(down);
                        let bend = (down.hypot(z) / 0.9).acos();
                        let angle = [alpha - bend, 2. * bend, -alpha - bend][joint];
                        Vec4::from_array(Quat::from_rotation_x(angle).to_array())
                    })
                    .collect();
                channels.push(Channel {
                    node: 1 + side * 3 + joint,
                    kind: Property::Rotation,
                    interpolation: Interpolation::Linear,
                    times,
                    values,
                });
            }
        }
        Rig {
            node_names: Vec::new(),
            local,
            order: (0..7).collect(),
            parents: vec![None, Some(0), Some(1), Some(2), Some(0), Some(4), Some(5)],
            clips: vec![Clip {
                raw_morphs: Vec::new(),
                name: "level walk".into(),
                duration: 1.,
                channels,
            }],
            constraints: Default::default(),
            springs: Default::default(),
            humanoid: [("hips", 0)].into(),
            legs: [Some([1, 2, 3]), Some([4, 5, 6])],
            grounded_soles: [None; 2],
            skins: vec![],
            spans: vec![],
            source: vec![],
            binary_morphs: [false; crate::mouth::MORPH_COUNT],
            raw_names: Vec::new(),
            raw_semantic_names: Vec::new(),
            raw_rest: [0.; crate::mouth::RAW_MORPH_LIMIT],
            blink_rules: Default::default(),
            face_bones: Default::default(),
            body_pose: Default::default(),
            left_arm: None,
            right_arm: None,
            vrm_humanoid: true,
            bvh_source: false,
            embedded_count: 1,
        }
    }

    #[test]
    fn walk_fit_reduces_support_slip_and_preserves_authored_ik_and_split() -> Result<()> {
        let rig = biped();
        let section = Section {
            playback: Playback::new(0),
            end: 96,
        };
        let path = |frame: f32| Mat4::from_translation(Vec3::Z * (0.5 * frame / 24.));
        let fit = rig.fit_walk(section, 24, path)?;
        assert!((fit.stride * fit.cadence - 0.5).abs() < 0.005);
        let mut fitted = section;
        fitted.playback.walk = Some(fit);
        let fitted: Section = serde_json::from_str(&serde_json::to_string(&fitted)?)?;
        assert!(!serde_json::to_string(&section)?.contains("walk"));
        let foot = |section: Section, frame| {
            let sample = rig.sample(None, &[section], frame, 24);
            path(frame).transform_point3(rig.foot_position(sample, Foot::Left).unwrap())
        };
        assert!(foot(section, 3.).distance(foot(section, 9.)) > 0.12);
        let a = foot(fitted, 3. / fit.cadence);
        let b = foot(fitted, 9. / fit.cadence);
        assert!(a.distance(b) < 0.002, "world ankle slipped {a:?} to {b:?}");
        assert!((a.y - 0.1).abs() < 0.001);
        let split = fitted.split_at(11).unwrap();
        for t in [34.125, 7., 11., 10.99, 76., 7.] {
            assert_eq!(
                rig.sample(None, &split, t, 24),
                rig.sample(None, &[fitted], t, 24)
            );
        }
        let sample = rig.sample(None, &[fitted], 7., 24);
        let mut keyed = sample;
        let anchor = Vec3::new(0.11, 0.19, 0.01);
        keyed.foot_targets[0] = Some(crate::pose_ik::FootContact {
            position: anchor,
            rotation: None,
            toe_local: None,
            weight: 1.,
        });
        assert!(
            rig.foot_position(keyed, Foot::Left)
                .unwrap()
                .distance(anchor)
                < 0.001
        );
        assert_eq!(rig.sample(None, &[fitted], 7., 24), sample);
        Ok(())
    }

    #[test]
    fn walk_fit_rejects_unkeyed_or_unsupported_motion() {
        let mut rig = biped();
        let mut section = Section {
            playback: Playback::new(0),
            end: 96,
        };
        assert!(rig.fit_walk(section, 24, |_| Mat4::IDENTITY).is_err());
        assert!(rig
            .fit_walk(section, 24, |f| Mat4::from_translation(Vec3::Y * f))
            .is_err());
        assert!(rig
            .fit_walk(section, 24, |f| Mat4::from_translation(-Vec3::Z * f / 48.))
            .is_err());
        rig.legs[0] = None;
        assert!(rig
            .fit_walk(section, 24, |f| Mat4::from_translation(Vec3::Z * f / 48.))
            .is_err());
        section.playback.walk = Some(WalkFit {
            forward: Vec3::ZERO,
            stride: 1.,
            cadence: 1.,
        });
        assert!(!section.playback.valid(&rig));
    }
}
