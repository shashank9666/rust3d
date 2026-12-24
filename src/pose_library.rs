//! Named humanoid posing snapshots stored in the project manifest.
use glam::{Quat, Vec3};
use std::collections::BTreeMap;
use crate::{mouth::{Face, Shape}, rig::{body_pose::Channel as Bone, face_bones::Channel as FacialJoint}};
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

/// Present for full snapshots; omitted legacy files remain additive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct CompletePose {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bones: BTreeMap<Bone, Vec3>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    face: BTreeMap<Face, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    face_joints: BTreeMap<FacialJoint, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    morphs: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mouth: Option<Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left_orientation: Option<FootOrientation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    right_orientation: Option<FootOrientation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct FootOrientation {
    ankle_model: Quat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    toe_local: Option<Quat>,
}

fn weight_valid(value: f32) -> bool { (0. ..=1.).contains(&value) }

impl CompletePose {
    fn valid(&self) -> bool {
        self.bones.iter().all(|(&c, &v)| c.valid(v))
            && self.face.values().copied().all(weight_valid)
            && self.face_joints.values().all(|v| (-180. ..=180.).contains(v))
            && self.morphs.len() <= crate::mouth::RAW_MORPH_LIMIT
            && self.morphs.iter().all(|(name, &v)| name.len() <= 4096 && weight_valid(v))
            && [self.left_orientation, self.right_orientation].into_iter().flatten().all(|v|
                v.ankle_model.is_normalized() && v.toe_local.is_none_or(|t| t.is_normalized()))
    }
}

/// A named snapshot of an actor's editable pose layers.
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) complete: Option<CompletePose>,
}

impl PosePreset {
    pub fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.chars().count() <= MAX_POSE_NAME
            && self.complete.as_ref().is_none_or(CompletePose::valid)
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
            complete: None,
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
            complete: None,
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
            complete: None,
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

/// Convert the current editable pose layers to a portable snapshot.
impl PosePreset {
    pub fn capture(rig: &crate::rig::Rig, sample: &crate::rig::Sample, actor: &crate::project::Actor, frame: u32) -> PosePreset {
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
            complete: None,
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
        let orientation = |foot: Foot| {
            let contact = sample.foot_targets[foot.slot()]?;
            Some(FootOrientation { ankle_model: contact.rotation?, toe_local: contact.toe_local })
        };
        preset.complete = Some(CompletePose {
            bones: Bone::ALL.into_iter()
                .filter(|&joint| !matches!(joint, Bone::Pelvis | Bone::Head) && rig.body_pose.supports(joint))
                .map(|joint| (joint, sample.body_offsets[joint as usize])).collect(),
            // Use authored expression weights; live blink/gaze applies once at evaluation.
            face: Face::ALL.into_iter().filter(|&c| rig.supports_face(c))
                .map(|c| (c, actor.face_keys.get(&c).map_or(0., |track|
                    crate::mouth::face_value(track, frame as f32, actor.smooth_face))))
                .collect(),
            face_joints: FacialJoint::ALL.into_iter().filter(|&c| rig.face_bones.range(c).is_some())
                .map(|c| (c, sample.face_angles[c as usize])).collect(),
            morphs: unique_morphs(rig).map(|(slot, name)| (name.to_owned(), sample.raw[slot])).collect(),
            mouth: Shape::VOWELS.into_iter().filter(|&s| rig.supports_mouth(s))
                .map(|s| (s, sample.mouth[s.slot().unwrap()]))
                .filter(|(_, v)| *v > 0.)
                .max_by(|a,b| a.1.total_cmp(&b.1)).map(|(shape,_)| shape)
                .or_else(|| rig.supports_mouth(Shape::Rest).then_some(Shape::Rest)),
            left_orientation: orientation(Foot::Left),
            right_orientation: orientation(Foot::Right),
        });
        for (foot, data) in [(Foot::Left, &mut preset.left_foot), (Foot::Right, &mut preset.right_foot)] {
            if let Some(data) = data {
                if let Some(contact) = sample.foot_targets[foot.slot()] {
                    data.blend = data.blend.map(|blend| blend * contact.weight);
                }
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
    if let Some(full) = &preset.complete {
        return apply_complete(actor, rig, frame, world, preset, full);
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

fn unique_morphs(rig: &crate::rig::Rig) -> impl Iterator<Item = (usize, &str)> {
    rig.raw_names.iter().enumerate().filter(|(slot, name)| {
        name.len() <= 4096 && rig.supports_raw_morph(*slot)
            && rig.raw_names.iter().filter(|candidate| *candidate == *name).take(2).count() == 1
    }).map(|(slot, name)| (slot, name.as_str()))
}

/// An IK blend with no authored keys previously defaults to one, including
/// before its first key. Preserve that default up to the pose's frame.
fn key_ik_blend(track: &mut BTreeMap<u32, f32>, frame: u32, blend: f32) {
    if track.is_empty() && frame > 0 && blend != 1. {
        track.insert(frame - 1, 1.);
    }
    track.insert(frame, blend);
}

fn apply_complete(
    actor: &mut crate::project::Actor, rig: &crate::rig::Rig, frame: u32,
    world: glam::Mat4, preset: &PosePreset, pose: &CompletePose,
) -> bool {
    use crate::pose_ik::{valid_target, Foot, FootKey};
    // Work on a draft, including checks on model-to-world IK conversion.
    let mut draft = actor.clone();
    for c in Bone::ALL.into_iter().filter(|&c| rig.body_pose.supports(c)) {
        let value = match c {
            Bone::Pelvis => preset.pelvis,
            Bone::Head => preset.head,
            _ => pose.bones.get(&c).copied(),
        }.unwrap_or(Vec3::ZERO);
        if !c.valid(value) { return false; }
        draft.body_pose_keys.entry(c).or_default().insert(frame, value);
    }
    for c in Face::ALL.into_iter().filter(|&c| rig.supports_face(c)) {
        draft.face_keys.entry(c).or_default().insert(frame, pose.face.get(&c).copied().unwrap_or(0.));
    }
    for (c, range) in FacialJoint::ALL.into_iter().filter_map(|c| Some((c, rig.face_bones.range(c)?))) {
        draft.face_bone_keys.entry(c).or_default().insert(frame,
            pose.face_joints.get(&c).copied().unwrap_or(0.).clamp(*range.start(), *range.end()));
    }
    for (slot, name) in unique_morphs(rig) {
        draft.raw_morph_keys.entry(slot).or_default().insert(frame, pose.morphs.get(name).copied().unwrap_or(0.));
    }
    if rig.supports_mouth(Shape::Rest) {
        draft.mouth_keys.insert(frame, pose.mouth.filter(|&s| rig.supports_mouth(s)).unwrap_or(Shape::Rest));
    }
    for (data, supported, targets, poles, blends) in [
        (&preset.left_hand, rig.supports_left_hand(), &mut draft.left_hand_keys, &mut draft.left_hand_pole_keys, &mut draft.left_hand_ik_blend),
        (&preset.right_hand, rig.supports_right_hand(), &mut draft.right_hand_keys, &mut draft.right_hand_pole_keys, &mut draft.right_hand_ik_blend),
    ] {
        if !supported { continue; }
        if let Some((data, target)) = data.as_ref().and_then(|data| Some((data, data.target?))) {
            targets.insert(frame, target);
            // A local fallback pole supplies the current target (collinear with the IK direction);
            // the solver then uses its normal anatomical bend fallback.
            poles.insert(frame, data.pole.unwrap_or(target));
            key_ik_blend(blends, frame, data.blend.unwrap_or(1.));
        } else {
            // Keep existing target animation intact while disabling it at this playhead.
            key_ik_blend(blends, frame, 0.);
        }
    }
    for (foot, data, orientation) in [
        (Foot::Left, &preset.left_foot, pose.left_orientation),
        (Foot::Right, &preset.right_foot, pose.right_orientation),
    ] {
        if !rig.supports_foot(foot) { continue; }
        let key = if let Some((data, target)) = data.as_ref().and_then(|data| Some((data, data.target?))) {
            let target = world.transform_point3(target);
            let pole = data.pole.map_or(target, |pole| world.transform_point3(pole));
            if !valid_target(target) || !valid_target(pole) { return false; }
            draft.foot_target_keys.entry(foot).or_default().insert(frame, target);
            draft.foot_pole_keys.entry(foot).or_default().insert(frame, pole);
            key_ik_blend(draft.foot_ik_blend.entry(foot).or_default(), frame, data.blend.unwrap_or(1.));
            if let Some((rotation, orientation)) = orientation.zip(crate::rig::similarity_rotation(world))
                .map(|(o, w)| ((w * o.ankle_model).normalize(), o)) {
                if let Some(toe_local) = orientation.toe_local {
                    FootKey::Grounded { position: target, rotation, toe_local }
                } else {
                    FootKey::Oriented { position: target, rotation }
                }
            } else {
                FootKey::Plant(target)
            }
        } else {
            key_ik_blend(draft.foot_ik_blend.entry(foot).or_default(), frame, 0.);
            FootKey::Release
        };
        if !key.valid() { return false; }
        draft.foot_keys.entry(foot).or_default().insert(frame, key);
    }
    *actor = draft;
    true
}

#[test]
fn legacy_preset_without_complete_data_keeps_legacy_shape() -> anyhow::Result<()> {
    let p: PosePreset = serde_json::from_str(r#"{"name":"Old","head":[0,2,0]}"#)?;
    assert!(p.complete.is_none());
    assert_eq!(p.head, Some(Vec3::Y * 2.));
    assert!(serde_json::to_value(p)?.get("complete").is_none());
    Ok(())
}

#[test]
#[ignore = "requires R3D_RIG_TEST_VRM with humanoid fingers, expressions and limbs"]
fn named_snapshot_rekeys_fingers_faces_and_disables_stale_ik() -> anyhow::Result<()> {
    use crate::pose_ik::{Foot, FootKey};
    use glam::Mat4;
    use anyhow::Context;
    let folder = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(folder.path())?;
    let path = std::env::var_os("R3D_RIG_TEST_VRM").context("test avatar")?;
    let asset = project.import(std::path::Path::new(&path))?;
    let index = project.place(asset)?;
    let rig = project.assets[asset].mesh.rig.clone().context("avatar rig")?;
    assert!(rig.body_pose.supports(Bone::LeftIndexIntermediate));
    assert!(rig.supports_face(Face::Happy));
    let actor = &mut project.actors[index];
    actor.body_pose_keys.entry(Bone::LeftIndexIntermediate).or_default().insert(6, Vec3::Z * 48.);
    actor.face_keys.entry(Face::Happy).or_default().insert(6, 0.55);
    let local_contact = Vec3::new(0.15, 0.14, 0.25);
    let ankle = Quat::from_rotation_y(0.15);
    actor.foot_keys.entry(Foot::Right).or_default().insert(6, FootKey::Oriented { position: local_contact, rotation: ankle });
    let sample = actor.evaluated_rig_sample(&rig, 6., 24, || Mat4::IDENTITY);
    let mut pose = PosePreset::capture(&rig, &sample, actor, 6);
    pose.name = "Named grip".into();
    pose.favorite = true;
    let pose: PosePreset = serde_json::from_slice(&serde_json::to_vec(&pose)?)?;
    actor.left_hand_keys.insert(7, Vec3::new(0.3, 1.1, 0.25));
    actor.foot_keys.entry(Foot::Left).or_default().insert(7, FootKey::Plant(Vec3::X));
    actor.face_keys.entry(Face::Happy).or_default().insert(7, 0.1);
    let world = Mat4::from_rotation_translation(Quat::from_rotation_y(0.35), Vec3::X * 4.);
    assert!(apply(actor, &rig, 10, world, &pose));
    assert_eq!(actor.evaluated_rig_sample(&rig, 8., 24, || world).left_hand_ik_blend, 1.);
    let applied = actor.evaluated_rig_sample(&rig, 10., 24, || world);
    assert_eq!(applied.body_offsets[Bone::LeftIndexIntermediate as usize], Vec3::Z * 48.);
    assert_eq!(applied.face[Face::Happy.slot()], 0.55);
    assert_eq!(applied.left_hand_ik_blend, 0.);
    assert_eq!(applied.foot_ik_blend[Foot::Left.slot()], 0.);
    let contact = applied.foot_targets[Foot::Right.slot()].context("restored ankle")?;
    assert!(contact.position.distance(local_contact) < 0.00001);
    assert!(contact.rotation.context("restored ankle orientation")?.dot(ankle).abs() > 0.99999);
    assert!(project.pose_library.upsert(pose));
    project.save()?;
    let reopened = crate::project::Project::open_existing(folder.path())?;
    assert_eq!(reopened.pose_library.poses[0].name, "Named grip");
    assert!(reopened.pose_library.poses[0].favorite);
    assert_eq!(reopened.actors[index].body_pose_keys[&Bone::LeftIndexIntermediate][&10], Vec3::Z * 48.);
    Ok(())
}
