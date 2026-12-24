//! Analytic, fixed-cost two-bone IK for limb targets.
use glam::{DQuat, DVec3, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Foot {
    Left,
    Right,
}

impl Foot {
    pub(crate) const ALL: [Self; 2] = [Self::Left, Self::Right];
    pub(crate) fn slot(self) -> usize { self as usize }
    pub(crate) fn label(self) -> &'static str {
        match self { Self::Left => "Left Foot Plant", Self::Right => "Right Foot Plant" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum FootKey {
    // Keep the old externally tagged form readable by existing projects.
    Plant(Vec3),
    Oriented { position: Vec3, rotation: Quat },
    Grounded { position: Vec3, rotation: Quat, toe_local: Quat },
    ToeRoll {
        position: Vec3,
        rotation: Quat,
        toe_local: Quat,
        pivot_offset: Vec3,
        axis: Vec3,
        degrees: f32,
        frames: u32,
    },
    HeelStrike {
        position: Vec3,
        rotation: Quat,
        toe_local: Quat,
        pivot_offset: Vec3,
        axis: Vec3,
        degrees: f32,
        frames: u32,
    },
    Release,
    BlendOut,
    TimedBlendOut { frames: u32 },
}

impl FootKey {
    pub(crate) const DEFAULT_BLEND_FRAMES: u32 = 4;
    pub(crate) const MAX_BLEND_FRAMES: u32 = 120;
    pub(crate) const MAX_TOE_ROLL_FRAMES: u32 = 30;
    pub(crate) const MAX_TOE_ROLL_DEGREES: f32 = 60.;
    pub(crate) const MAX_HEEL_STRIKE_DEGREES: f32 = 45.;
    pub(crate) const MAX_HEEL_STRIKE_FRAMES: u32 = 30;

    pub(crate) fn settled_ground(self, elapsed: u32) -> Option<Self> {
        match self {
            Self::Grounded { .. } => Some(self),
            Self::HeelStrike { position, rotation, toe_local, frames, .. } if elapsed >= frames =>
                Some(Self::Grounded { position, rotation, toe_local }),
            _ => None,
        }
    }

    pub(crate) fn blended_release(frames: u32) -> Self {
        if frames == Self::DEFAULT_BLEND_FRAMES { Self::BlendOut } else { Self::TimedBlendOut { frames } }
    }

    pub(crate) fn blend_frames(self) -> Option<u32> {
        match self {
            Self::BlendOut => Some(Self::DEFAULT_BLEND_FRAMES),
            Self::TimedBlendOut { frames } if (1..=Self::MAX_BLEND_FRAMES).contains(&frames) => Some(frames),
            _ => None,
        }
    }

    pub(crate) fn valid(self) -> bool {
        match self {
            Self::Plant(position) => valid_target(position),
            Self::Oriented { position, rotation } => valid_target(position) && rotation.is_normalized(),
            Self::Grounded { position, rotation, toe_local } => valid_target(position)
                && rotation.is_normalized() && toe_local.is_normalized(),
            Self::ToeRoll { position, rotation, toe_local, pivot_offset, axis, degrees, frames } => {
                valid_target(position) && rotation.is_normalized() && toe_local.is_normalized()
                    && pivot_offset.is_finite() && (1e-5..=10.).contains(&pivot_offset.length())
                    && axis.is_normalized() && (1. ..=Self::MAX_TOE_ROLL_DEGREES).contains(&degrees)
                    && (1..=Self::MAX_TOE_ROLL_FRAMES).contains(&frames)
                    && valid_target(position + rotation * (pivot_offset - Quat::from_axis_angle(axis, degrees.to_radians()) * pivot_offset))
            }
            Self::HeelStrike { position, rotation, toe_local, pivot_offset, axis, degrees, frames } => {
                valid_target(position) && rotation.is_normalized() && toe_local.is_normalized()
                    && pivot_offset.is_finite() && (1e-5..=10.).contains(&pivot_offset.length())
                    && axis.is_normalized() && (1. ..=Self::MAX_HEEL_STRIKE_DEGREES).contains(&degrees)
                    && (1..=Self::MAX_HEEL_STRIKE_FRAMES).contains(&frames)
                    && valid_target(position + rotation * (pivot_offset - Quat::from_axis_angle(axis, -degrees.to_radians()) * pivot_offset))
            }
            Self::Release | Self::BlendOut => true,
            Self::TimedBlendOut { .. } => self.blend_frames().is_some(),
        }
    }

    pub(crate) fn is_plant(self) -> bool {
        matches!(self, Self::Plant(_) | Self::Oriented { .. } | Self::Grounded { .. } | Self::ToeRoll { .. } | Self::HeelStrike { .. })
    }

    fn contact(self, elapsed: f32) -> Option<FootContact> {
        match self {
            Self::Plant(position) => Some(FootContact { position, rotation: None, toe_local: None, weight: 1. }),
            Self::Oriented { position, rotation } => Some(FootContact { position, rotation: Some(rotation), toe_local: None, weight: 1. }),
            Self::Grounded { position, rotation, toe_local } => Some(FootContact {
                position, rotation: Some(rotation), toe_local: Some(toe_local), weight: 1.,
            }),
            Self::ToeRoll { position, rotation, toe_local, pivot_offset, axis, degrees, frames } => {
                let progress = 1. - smooth_fade(elapsed / frames as f32);
                let delta = Quat::from_axis_angle(axis, progress * degrees.to_radians());
                Some(FootContact {
                    position: position + rotation * (pivot_offset - delta * pivot_offset),
                    rotation: Some((rotation * delta).normalize()),
                    toe_local: Some((delta.conjugate() * toe_local).normalize()),
                    weight: 1.,
                })
            }
            Self::HeelStrike { position, rotation, toe_local, pivot_offset, axis, degrees, frames } => {
                if elapsed >= frames as f32 {
                    return Self::Grounded { position, rotation, toe_local }.contact(0.);
                }
                let delta = Quat::from_axis_angle(axis, -degrees.to_radians() * smooth_fade(elapsed / frames as f32));
                Some(FootContact {
                    position: position + rotation * (pivot_offset - delta * pivot_offset),
                    rotation: Some((rotation * delta).normalize()),
                    // The forefoot lowers with the foot; unlike toe-off it is not pinned.
                    toe_local: Some(toe_local),
                    weight: 1.,
                })
            }
            Self::Release | Self::BlendOut | Self::TimedBlendOut { .. } => None,
        }
    }
}

/// Contact target in world space when sampled, in rig space before solving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FootContact {
    pub(crate) position: Vec3,
    pub(crate) rotation: Option<Quat>,
    pub(crate) toe_local: Option<Quat>,
    pub(crate) weight: f32,
}

pub(crate) type FootKeys = std::collections::BTreeMap<Foot, std::collections::BTreeMap<u32, FootKey>>;

pub(crate) fn foot_contact(keys: &FootKeys, foot: Foot, frame: f32) -> Option<FootContact> {
    if !frame.is_finite() || frame < 0. { return None; }
    let track = keys.get(&foot)?;
    let mut prior = track.range(..=frame.floor() as u32).rev();
    let (&at, &key) = prior.next()?;
    if let Some(duration) = key.blend_frames() {
        // Timeline frames, sampled continuously at movie shutter subframes.
        let weight = smooth_fade((frame - at as f32) / duration as f32);
        // Freeze any moving contact at release, then fade that pose into the clip.
        let (&start, &source) = prior.next()?;
        let mut contact = source.contact((at - start) as f32)?;
        contact.weight = weight;
        (weight > 0.).then_some(contact)
    } else {
        key.contact(frame - at as f32)
    }
}

pub(crate) fn smooth_fade(t: f32) -> f32 {
    let x = t.clamp(0., 1.);
    1. - x * x * (3. - 2. * x)
}

#[test]
fn legacy_foot_plant_holds_until_the_exact_release_frame() {
    let keys = FootKeys::from([(Foot::Left, [(4, FootKey::Plant(Vec3::X)), (8, FootKey::Release)].into())]);
    let anchor = |foot, frame| foot_contact(&keys, foot, frame).map(|c| c.position);
    assert_eq!(anchor(Foot::Left, 3.99), None);
    assert_eq!(anchor(Foot::Left, 4.0), Some(Vec3::X));
    assert_eq!(anchor(Foot::Left, 7.99), Some(Vec3::X));
    assert_eq!(anchor(Foot::Left, 8.0), None);
    assert_eq!(anchor(Foot::Right, 5.0), None);
}

#[test]
fn oriented_contact_round_trips_and_blend_out_is_continuous() {
    let rotation = Quat::from_rotation_x(0.31);
    let key = FootKey::Oriented { position: Vec3::X, rotation };
    let keys = FootKeys::from([(Foot::Left, [(2, key), (6, FootKey::BlendOut)].into())]);
    let keys: FootKeys = serde_json::from_slice(&serde_json::to_vec(&keys).unwrap()).unwrap();
    let sample = |frame| foot_contact(&keys, Foot::Left, frame);
    assert_eq!(sample(5.99), sample(6.));
    let half = sample(8.).unwrap();
    assert_eq!(half.weight, 0.5);
    assert_eq!(half.rotation, Some(rotation));
    assert_eq!(half.position, Vec3::X);
    assert!(sample(9.99).unwrap().weight < 0.001);
    assert_eq!(sample(10.), None);
}

#[test]
fn custom_foot_release_duration_roundtrips_with_the_project() -> anyhow::Result<()> {
    use crate::project::Project;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("leg.vrm");
    crate::rig::test_foot_avatar(&file)?;
    let mut project = Project::create(dir.path(), "Foot Release Timing")?;
    let asset = project.import(&file)?;
    let actor = project.place(asset)?;
    let replant = Vec3::Y;
    let custom = FootKey::blended_release(8);
    assert_eq!(FootKey::blended_release(4), FootKey::BlendOut);
    assert!(!FootKey::blended_release(0).valid());
    assert!(!FootKey::blended_release(121).valid());

    project.actors[actor].foot_keys = FootKeys::from([(Foot::Left, [
        (2, FootKey::Plant(Vec3::X)), (6, custom), (17, FootKey::Plant(replant)),
        (20, custom), (24, FootKey::Plant(Vec3::ONE)), (30, FootKey::BlendOut),
    ].into())]);
    project.save()?;
    let reopened = Project::open_existing(&project.root)?;
    let keys = &reopened.actors[actor].foot_keys;
    assert_eq!(keys, &project.actors[actor].foot_keys);
    let left = |frame| foot_contact(keys, Foot::Left, frame);
    assert_eq!(left(5.99), left(6.));
    assert!((left(8.5).unwrap().weight - smooth_fade(2.5 / 8.)).abs() < 1e-6);
    assert_eq!(left(10.).unwrap().weight, 0.5);
    assert!(left(13.99).unwrap().weight < 0.001);
    assert_eq!(left(14.), None);
    assert_eq!(left(17.).unwrap().position, replant);
    assert_eq!(left(23.).unwrap().position, replant);
    assert_eq!(left(24.).unwrap().weight, 1.);
    assert_eq!(left(24.).unwrap().position, Vec3::ONE);
    assert_eq!(left(32.).unwrap().weight, 0.5);
    assert_eq!(left(34.), None);
    assert_eq!(foot_contact(keys, Foot::Right, 6.), None);
    Ok(())
}

pub(crate) type HandKeys = std::collections::BTreeMap<u32, Vec3>;

pub(crate) fn valid_target(target: Vec3) -> bool {
    target.is_finite() && target.abs().max_element() <= 100_000.
}

pub(crate) fn sample_hand(keys: &HandKeys, frame: f32) -> Option<Vec3> {
    if !frame.is_finite() || frame < 0. {
        return None;
    }
    let (&start, &from) = keys.range(..=frame.floor() as u32).next_back()?;
    let Some((&end, &to)) = keys
        .range((std::ops::Bound::Excluded(start), std::ops::Bound::Unbounded))
        .next()
    else {
        return Some(from);
    };
    Some(from.lerp(to, (frame - start as f32) / (end - start) as f32))
}

#[test]
fn hand_target_starts_at_first_key_and_interpolates_subframes() {
    let keys = HandKeys::from([(4, Vec3::ZERO), (6, Vec3::X)]);
    assert_eq!(sample_hand(&keys, 3.99), None);
    assert_eq!(sample_hand(&keys, 4.), Some(Vec3::ZERO));
    assert_eq!(sample_hand(&keys, 4.5), Some(Vec3::X * 0.25));
    assert_eq!(sample_hand(&keys, 11.), Some(Vec3::X));
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Solution {
    pub(crate) middle: Vec3,
    pub(crate) end: Vec3,
    /// Model-space rotation taking the sampled upper bone to its solved direction.
    pub(crate) upper_delta: Quat,
    /// Model-space rotation applied to the lower bone *after* upper_delta.
    pub(crate) lower_delta: Quat,
    /// Whether the unclamped target lies within the limb's reach interval.
    pub(crate) reached_target: bool,
}

/// Solve three consecutive joint positions in a common model space. A pole is
/// a point in that space; when omitted or collinear, the sampled elbow/knee
/// supplies the bend side. The root stays fixed and neither bone stretches.
/// This does not solve twist, enforce joint limits, or handle nonuniform scale
/// when converting the returned rotations to a skeletal hierarchy.
pub(crate) fn solve(
    root: Vec3,
    middle: Vec3,
    end: Vec3,
    target: Vec3,
    pole: Option<Vec3>,
) -> Option<Solution> {
    if ![root, middle, end, target].iter().all(|v| v.is_finite())
        || pole.is_some_and(|v| !v.is_finite())
    {
        return None;
    }

    // Use double precision in the triangle calculation, especially near full
    // extension/fold where cancellation can otherwise lose the bend height.
    let root = root.as_dvec3();
    let a = middle.as_dvec3() - root;
    let b = end.as_dvec3() - middle.as_dvec3();
    let (upper, lower) = (a.length(), b.length());
    let longest = upper.max(lower);
    if upper.min(lower) <= (longest * 1e-7).max(1e-6) {
        return None;
    }

    let reach_min = (upper - lower).abs();
    let reach_max = upper + lower;
    let target_offset = target.as_dvec3() - root;
    let distance = target_offset.length();
    let reach = distance.clamp(reach_min, reach_max);
    let reached_target = (reach_min..=reach_max).contains(&distance);
    let direction = target_offset
        .try_normalize()
        .or_else(|| (a + b).try_normalize())
        .unwrap_or(a / upper);
    let bend = pole
        .and_then(|v| plane_direction(v.as_dvec3() - root, direction))
        .or_else(|| plane_direction(a, direction))
        .unwrap_or_else(|| perpendicular(direction));

    let along = if reach == 0. {
        0.
    } else {
        // Equivalent to (upper² - lower² + reach²) / (2 reach),
        // but the difference of squares is formed without subtracting squares.
        (reach * 0.5 + (upper - lower) * (upper + lower) / (2. * reach)).clamp(-upper, upper)
    };
    let height = if reach == reach_max || (reach_min > 0. && reach == reach_min) {
        0.
    } else {
        ((upper - along) * (upper + along)).max(0.).sqrt()
    };
    let solved_upper = direction * along + bend * height;
    let solved_end = direction * reach;
    let solved_lower = solved_end - solved_upper;
    let upper_delta = rotation_between(a / upper, solved_upper / upper);
    let lower_delta = rotation_between(upper_delta * (b / lower), solved_lower / lower);

    let solution = Solution {
        middle: (root + solved_upper).as_vec3(),
        end: (root + solved_end).as_vec3(),
        upper_delta: upper_delta.as_quat().normalize(),
        lower_delta: lower_delta.as_quat().normalize(),
        reached_target,
    };
    (solution.middle.is_finite()
        && solution.end.is_finite()
        && solution.upper_delta.is_finite()
        && solution.lower_delta.is_finite())
    .then_some(solution)
}

fn plane_direction(v: DVec3, axis: DVec3) -> Option<DVec3> {
    let projected = v - axis * v.dot(axis);
    // Reject near-collinear poles instead of amplifying floating-point noise.
    (projected.length_squared() > v.length_squared() * 1e-12).then(|| projected.normalize())
}

fn perpendicular(unit: DVec3) -> DVec3 {
    let abs = unit.abs();
    let basis = if abs.x <= abs.y && abs.x <= abs.z {
        DVec3::X
    } else if abs.y <= abs.z {
        DVec3::Y
    } else {
        DVec3::Z
    };
    (basis - unit * basis.dot(unit)).normalize()
}

fn rotation_between(from: DVec3, to: DVec3) -> DQuat {
    let cross = from.cross(to);
    let sine = cross.length();
    let cosine = from.dot(to).clamp(-1., 1.);
    if sine > 1e-12 {
        DQuat::from_axis_angle(cross / sine, sine.atan2(cosine))
    } else if cosine < 0. {
        DQuat::from_axis_angle(perpendicular(from), std::f64::consts::PI)
    } else {
        DQuat::IDENTITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: Vec3, expected: Vec3) {
        assert!(
            actual.abs_diff_eq(expected, 2e-5),
            "{actual:?} != {expected:?}"
        );
    }

    fn consistent(root: Vec3, middle: Vec3, end: Vec3, result: Solution) {
        let upper = middle - root;
        let lower = end - middle;
        close(root + result.upper_delta * upper, result.middle);
        close(
            result.middle + result.lower_delta * (result.upper_delta * lower),
            result.end,
        );
        assert!(((result.middle - root).length() - upper.length()).abs() < 2e-5);
        assert!(((result.end - result.middle).length() - lower.length()).abs() < 2e-5);
    }

    #[test]
    fn reaches_target_in_3d_and_switches_bend_with_pole() {
        let root = Vec3::new(2., -1., 3.);
        let elbow = root + Vec3::X;
        let end = elbow + Vec3::Y * 1.4;
        let target = root + Vec3::new(0.4, 0.8, 0.6);
        let dir = (target - root).normalize();
        let bend = (Vec3::Z - dir * dir.z).normalize();
        for side in [-1., 1.] {
            let solved = solve(root, elbow, end, target, Some(root + bend * side)).unwrap();
            assert!(solved.reached_target);
            assert!((solved.middle - root).dot(bend) * side > 0.5);
            close(solved.end, target);
            consistent(root, elbow, end, solved);
        }
    }

    #[test]
    fn clamps_inner_and_outer_reach_without_stretching() {
        for (upper, lower) in [(1.5, 0.5), (0.5, 1.5)] {
            let root = Vec3::ZERO;
            let middle = Vec3::X * upper;
            let end = middle + Vec3::Y * lower;
            for (target, expected) in [(Vec3::Z * 3., Vec3::Z * 2.), (Vec3::Z * 0.1, Vec3::Z)] {
                let solved = solve(root, middle, end, target, None).unwrap();
                assert!(!solved.reached_target);
                close(solved.end, expected);
                consistent(root, middle, end, solved);
            }
        }
    }

    #[test]
    fn folds_equal_bones_to_root_and_handles_collinear_opposite_direction() {
        let root = Vec3::ZERO;
        let middle = Vec3::X;
        let end = Vec3::X * 2.;
        let folded = solve(root, middle, end, root, Some(Vec3::Z)).unwrap();
        assert!(folded.reached_target);
        close(folded.middle, Vec3::Z);
        close(folded.end, root);
        consistent(root, middle, end, folded);
        let target = -end;
        let reversed = solve(root, middle, end, target, Some(target * 2.)).unwrap();
        close(reversed.end, target);
        consistent(root, middle, end, reversed);
    }

    #[test]
    fn prefers_sampled_bend_when_pole_is_absent_or_collinear() {
        let root = Vec3::ZERO;
        let middle = Vec3::Y;
        let end = Vec3::Y + Vec3::X;
        let target = Vec3::X * 0.75;
        for pole in [None, Some(Vec3::X * 2.)] {
            let solved = solve(root, middle, end, target, pole).unwrap();
            assert!(solved.middle.y > 0.75);
            close(solved.end, target);
            consistent(root, middle, end, solved);
        }
    }

    #[test]
    fn rejects_invalid_and_zero_length_chains() {
        assert!(solve(Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::Y, None).is_none());
        assert!(solve(Vec3::ZERO, Vec3::X, Vec3::X, Vec3::Y, None).is_none());
        assert!(solve(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::NAN, None).is_none());
        assert!(solve(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, Some(Vec3::NAN)).is_none());
    }
}
