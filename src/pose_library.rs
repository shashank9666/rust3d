//! Named body-pose presets stored in the project manifest.
//!
//! A preset snapshots the body layers only: body pose channels (Pelvis,
//! Head), hand IK targets/poles/blends and foot targets/poles/blends in
//! rig model space. Face and expression tracks are intentionally excluded,
//! matching the reference posing workflow.
use glam::Vec3;
use serde::{Deserialize, Serialize};

pub const MAX_POSES: usize = 64;
pub const MAX_POSE_NAME: usize = 48;

fn is_false(value: &bool) -> bool {
    !*value
}

/// One hand's IK data in rig model space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandPose {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Vec3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<Vec3>,
    pub blend: Option<f32>,
}

/// One foot's IK data in rig model space. Targets are model space; the
/// apply path converts them through the actor world transform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootPose {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Vec3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<Vec3>,
    pub blend: Option<f32>,
}

/// A named snapshot of an actor's body pose layers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PosePreset {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub favorite: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pelvis: Option<Vec3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Vec3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_hand: Option<HandPose>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_hand: Option<HandPose>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_foot: Option<FootPose>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_foot: Option<FootPose>,
}

impl PosePreset {
    pub fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.chars().count() <= MAX_POSE_NAME
            && (self.left_hand.as_ref().is_none_or(|h| {
                h.target.as_ref().is_none_or(|t| t.is_finite() && t.abs().max_element() <= 100_000.)
                    && h.pole.as_ref().is_none_or(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
                    && h.blend.is_none_or(|b| (0.0..=1.0).contains(&b) && b.is_finite())
            }))
            && (self.right_hand.as_ref().is_none_or(|h| {
                h.target.as_ref().is_none_or(|t| t.is_finite() && t.abs().max_element() <= 100_000.)
                    && h.pole.as_ref().is_none_or(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
                    && h.blend.is_none_or(|b| (0.0..=1.0).contains(&b) && b.is_finite())
            }))
            && (self.left_foot.as_ref().is_none_or(|f| {
                f.target.as_ref().is_none_or(|t| t.is_finite() && t.abs().max_element() <= 100_000.)
                    && f.pole.as_ref().is_none_or(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
                    && f.blend.is_none_or(|b| (0.0..=1.0).contains(&b) && b.is_finite())
            }))
            && (self.right_foot.as_ref().is_none_or(|f| {
                f.target.as_ref().is_none_or(|t| t.is_finite() && t.abs().max_element() <= 100_000.)
                    && f.pole.as_ref().is_none_or(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
                    && f.blend.is_none_or(|b| (0.0..=1.0).contains(&b) && b.is_finite())
            }))
            && self.pelvis.as_ref().is_none_or(|v| v.is_finite() && v.abs().max_element() <= 100_000.)
            && self.head.as_ref().is_none_or(|v| v.is_finite() && v.abs().max_element() <= 100_000.)
    }
}

impl Default for PosePreset {
    fn default() -> Self {
        Self {
            name: String::new(),
            favorite: false,
            pelvis: None,
            head: None,
            left_hand: None,
            right_hand: None,
            left_foot: None,
            right_foot: None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PoseLibrary {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poses: Vec<PosePreset>,
}

impl PoseLibrary {
    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    pub fn upsert(&mut self, mut preset: PosePreset) -> bool {
        if !preset.valid() {
            return false;
        }
        if let Some(existing) = self.poses.iter_mut().find(|entry| entry.name == preset.name) {
            preset.favorite = existing.favorite;
            *existing = preset;
            return true;
        }
        if self.poses.len() >= MAX_POSES {
            return false;
        }
        self.poses.push(preset);
        true
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.poses.len() {
            self.poses.remove(index);
        }
    }

    pub fn toggle_favorite(&mut self, index: usize) {
        if index < self.poses.len() {
            self.poses[index].favorite = !self.poses[index].favorite;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_library_round_trips_through_json() {
        let mut library = PoseLibrary::default();
        library.upsert(PosePreset {
            name: "Wave".into(),
            favorite: true,
            pelvis: Some(Vec3::new(0.5, 0.0, 0.0)),
            head: None,
            left_hand: None,
            right_hand: None,
            left_foot: None,
            right_foot: None,
        });
        library.upsert(PosePreset {
            name: "Hands".into(),
            favorite: false,
            pelvis: None,
            head: Some(Vec3::ZERO),
            left_hand: Some(HandPose {
                target: Some(Vec3::new(1., 2., 3.)),
                pole: Some(Vec3::new(0., 0., 1.)),
                blend: Some(0.5),
            }),
            right_hand: None,
            left_foot: None,
            right_foot: None,
        });
        let json = serde_json::to_value(&library).unwrap();
        let restored: PoseLibrary = serde_json::from_value(json).unwrap();
        assert_eq!(restored.poses.len(), 2);
        assert!(restored.poses[0].favorite);
        assert!(restored.poses[1].left_hand.as_ref().unwrap().target.is_some());
        assert!(!restored.poses[1].favorite);
        assert!(!restored.poses[1].pelvis.is_some());
        // An explicitly keyed neutral offset is different from an omitted channel.
        assert_eq!(restored.poses[0].head, None);
        assert_eq!(restored.poses[1].head, Some(Vec3::ZERO));
        assert!(PoseLibrary::default().is_empty());
        assert!(restored.poses[0].valid());
        assert!(restored.poses[1].valid());
    }

    #[test]
    fn recapture_replaces_in_place_and_preserves_favorite_even_at_capacity() {
        let mut library = PoseLibrary::default();
        for i in 0..MAX_POSES {
            assert!(library.upsert(PosePreset {
                name: format!("Pose {i}"),
                favorite: i == 1,
                ..PosePreset::default()
            }));
        }
        assert!(!library.upsert(PosePreset {
            name: "An additional pose".into(),
            ..PosePreset::default()
        }));
        assert!(library.upsert(PosePreset {
            name: "Pose 1".into(),
            head: Some(Vec3::X),
            ..PosePreset::default()
        }));
        let restored: PoseLibrary =
            serde_json::from_value(serde_json::to_value(library).unwrap()).unwrap();
        assert_eq!(restored.poses.len(), MAX_POSES);
        assert_eq!(restored.poses[1].name, "Pose 1");
        assert_eq!(restored.poses[1].head, Some(Vec3::X));
        assert!(restored.poses[1].favorite);
        assert_eq!(restored.poses[2].name, "Pose 2");
    }
}

/// Convert a sampled body pose into a preset. Channels the target rig does
/// not support are left out.
impl PosePreset {
    pub fn capture(rig: &crate::rig::Rig, sample: &crate::rig::Sample) -> PosePreset {
        use crate::pose_ik::Foot;
        use crate::rig::body_pose::Channel;
        let mut preset = PosePreset {
            name: String::new(),
            favorite: false,
            pelvis: None,
            head: None,
            left_hand: None,
            right_hand: None,
            left_foot: None,
            right_foot: None,
        };
        if rig.body_pose.supports(Channel::Pelvis) {
            preset.pelvis = Some(sample.body_offsets[0]);
        }
        if rig.body_pose.supports(Channel::Head) {
            preset.head = Some(sample.body_offsets[Channel::Head as usize]);
        }
        if rig.supports_left_hand() {
            if let Some(target) = sample.left_hand {
                preset.left_hand = Some(HandPose {
                    target: Some(target),
                    pole: sample.left_hand_pole,
                    blend: Some(sample.left_hand_ik_blend),
                });
            }
        }
        if rig.supports_right_hand() {
            if let Some(target) = sample.right_hand {
                preset.right_hand = Some(HandPose {
                    target: Some(target),
                    pole: sample.right_hand_pole,
                    blend: Some(sample.right_hand_ik_blend),
                });
            }
        }
        for (foot, pose) in [
            (Foot::Left, &mut preset.left_foot),
            (Foot::Right, &mut preset.right_foot),
        ] {
            if !rig.supports_foot(foot) {
                continue;
            }
            if let Some(contact) = sample.foot_targets[foot.slot()] {
                *pose = Some(FootPose {
                    target: Some(contact.position),
                    pole: sample.foot_poles[foot.slot()],
                    blend: Some(sample.foot_ik_blend[foot.slot()]),
                });
            }
        }
        preset
    }
}

/// Key a preset into the actor's body layers at `frame`. Foot targets and
/// poles are stored in world space: they are authored in model space, so the
/// caller supplies the actor world transform at `frame`.
pub fn apply(
    actor: &mut crate::project::Actor,
    rig: &crate::rig::Rig,
    frame: u32,
    world: glam::Mat4,
    preset: &PosePreset,
) -> bool {
    use crate::rig::body_pose::Channel;
    if frame > crate::sequence::MAX_LAST_FRAME || !preset.valid() {
        return false;
    }
    // Validate first to avoid partial mutation.
    let mut foot_world: Vec<(crate::pose_ik::Foot, Option<Vec3>, Option<Vec3>, Option<f32>)> = Vec::new();
    if let Some(value) = &preset.pelvis {
        if !rig.body_pose.supports(Channel::Pelvis) || !crate::pose_ik::valid_target(*value) { return false; }
    }
    if let Some(value) = &preset.head {
        if !rig.body_pose.supports(Channel::Head) || !crate::pose_ik::valid_target(*value) { return false; }
    }
    for (hand, supported) in [(&preset.left_hand, rig.supports_left_hand()), (&preset.right_hand, rig.supports_right_hand())] {
        if let Some(hand) = hand {
            if !supported || !valid_hand(hand) { return false; }
            if hand.target.is_some_and(|t| !crate::pose_ik::valid_target(t)) { return false; }
            if hand.pole.is_some_and(|p| !crate::pose_ik::valid_target(p)) { return false; }
            if hand.blend.is_some_and(|b| !(0.0..=1.0).contains(&b) || !b.is_finite()) { return false; }
        }
    }
    for (foot, pose) in [(crate::pose_ik::Foot::Left, &preset.left_foot), (crate::pose_ik::Foot::Right, &preset.right_foot)] {
        let Some(pose) = pose else { continue; };
        if !rig.supports_foot(foot) || !valid_foot(pose) { return false; }
        let wt = match pose.target {
            Some(t) => {
                if !crate::pose_ik::valid_target(t) { return false; }
                let w = world.transform_point3(t);
                if !crate::pose_ik::valid_target(w) { return false; }
                Some(w)
            }
            None => None,
        };
        let wp = match pose.pole {
            Some(p) => {
                if !crate::pose_ik::valid_target(p) { return false; }
                let w = world.transform_point3(p);
                if !crate::pose_ik::valid_target(w) { return false; }
                Some(w)
            }
            None => None,
        };
        if pose.blend.is_some_and(|b| !(0.0..=1.0).contains(&b) || !b.is_finite()) { return false; }
        foot_world.push((foot, wt, wp, pose.blend));
    }

    // Apply.
    if let Some(value) = preset.pelvis {
        actor.body_pose_keys.entry(Channel::Pelvis).or_default().insert(frame, value);
    }
    if let Some(value) = preset.head {
        actor.body_pose_keys.entry(Channel::Head).or_default().insert(frame, value);
    }
    if let Some(hand) = &preset.left_hand {
        if let Some(target) = hand.target { actor.left_hand_keys.insert(frame, target); }
        if let Some(pole) = hand.pole { actor.left_hand_pole_keys.insert(frame, pole); }
        if let Some(blend) = hand.blend { actor.left_hand_ik_blend.insert(frame, blend); }
    }
    if let Some(hand) = &preset.right_hand {
        if let Some(target) = hand.target { actor.right_hand_keys.insert(frame, target); }
        if let Some(pole) = hand.pole { actor.right_hand_pole_keys.insert(frame, pole); }
        if let Some(blend) = hand.blend { actor.right_hand_ik_blend.insert(frame, blend); }
    }
    for (foot, wt, wp, blend) in foot_world {
        if let Some(target) = wt { actor.foot_target_keys.entry(foot).or_default().insert(frame, target); }
        if let Some(pole) = wp { actor.foot_pole_keys.entry(foot).or_default().insert(frame, pole); }
        if let Some(blend) = blend { actor.foot_ik_blend.entry(foot).or_default().insert(frame, blend); }
    }
    true
}

fn valid_hand(hand: &HandPose) -> bool {
    hand.target.as_ref().is_none_or(|t| t.is_finite() && t.abs().max_element() <= 100_000.)
        && hand.pole.as_ref().is_none_or(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
        && hand.blend.is_none_or(|b| (0.0..=1.0).contains(&b) && b.is_finite())
}

fn valid_foot(pose: &FootPose) -> bool {
    pose.target.as_ref().is_none_or(|t| t.is_finite() && t.abs().max_element() <= 100_000.)
        && pose.pole.as_ref().is_none_or(|p| p.is_finite() && p.abs().max_element() <= 100_000.)
        && pose.blend.is_none_or(|b| (0.0..=1.0).contains(&b) && b.is_finite())
}
