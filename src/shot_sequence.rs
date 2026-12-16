//! Non-destructive shot placement, nested edits and alternate source takes.
use crate::{project::Actor, sequence::MAX_DURATION_FRAMES};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const MAX_SHOTS: usize = 256;
const MAX_LEVELS: usize = 8;
pub(crate) const MIN_SPEED: u16 = 25;
pub(crate) const MAX_SPEED: u16 = 400;
pub(crate) const MAX_TAKES: usize = 16;
const EPSILON: f64 = 1e-8;

fn unit_speed() -> u16 {
    100
}
fn is_unit_speed(speed: &u16) -> bool {
    *speed == unit_speed()
}
fn is_primary(take: &usize) -> bool {
    *take == 0
}
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}
fn snap_integer(time: f64) -> f64 {
    let round = time.round();
    if (time - round).abs() < EPSILON {
        round
    } else {
        time
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShotTake {
    pub name: String,
    /// Relative to the primary source timeline. Moving trim in/out moves
    /// both ends of every take by the same amount; it never moves a key.
    pub offset: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shot {
    pub name: String,
    /// With no child edit, these are global source frames. Otherwise these
    /// are inclusive local frames of the assembled children.
    pub first: u32,
    pub last: u32,
    #[serde(default = "unit_speed", skip_serializing_if = "is_unit_speed")]
    pub speed: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Shot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<ShotTake>,
    /// 0 is the original range, 1..=takes.len() are the named alternatives.
    #[serde(default, skip_serializing_if = "is_primary")]
    pub active_take: usize,
}

impl Shot {
    pub(crate) fn source(name: impl Into<String>, first: u32, last: u32) -> Self {
        Self {
            name: name.into(),
            first,
            last,
            speed: unit_speed(),
            children: Vec::new(),
            takes: Vec::new(),
            active_take: 0,
        }
    }

    pub(crate) fn group(name: impl Into<String>, children: Vec<Self>) -> Result<Self> {
        ensure!(
            !children.is_empty(),
            "A nested edit needs at least one shot"
        );
        let last = Self::edit_len(&children)
            .checked_sub(1)
            .context("Empty nested edit")?;
        Ok(Self {
            children,
            ..Self::source(name, 0, last)
        })
    }

    pub(crate) fn selected_take(&self) -> Option<&ShotTake> {
        self.active_take
            .checked_sub(1)
            .and_then(|index| self.takes.get(index))
    }

    pub(crate) fn len(&self) -> u32 {
        let source_len = u64::from(self.last.saturating_sub(self.first)) + 1;
        (source_len * 100)
            .div_ceil(u64::from(self.speed.max(1)))
            .min(u64::from(u32::MAX)) as u32
    }

    pub(crate) fn edit_len(shots: &[Self]) -> u32 {
        shots
            .iter()
            .fold(0, |sum, shot| sum.saturating_add(shot.len()))
    }

    pub(crate) fn validate_tree(shots: &[Self], source_end: u32) -> Result<()> {
        fn validate(
            shots: &[Shot],
            source_end: u32,
            level: usize,
            count: &mut usize,
        ) -> Result<()> {
            ensure!(
                level <= MAX_LEVELS,
                "Shot edits can nest up to {MAX_LEVELS} levels"
            );
            *count = count.saturating_add(shots.len());
            ensure!(
                *count <= MAX_SHOTS,
                "Shot Edit supports {MAX_SHOTS} shots across nested edits"
            );
            for shot in shots {
                ensure!(
                    valid_name(&shot.name) && shot.first <= shot.last,
                    "A shot has an invalid name or reversed range"
                );
                ensure!(
                    (MIN_SPEED..=MAX_SPEED).contains(&shot.speed),
                    "Shot speed must be {MIN_SPEED}–{MAX_SPEED}%"
                );
                if shot.children.is_empty() {
                    ensure!(
                        shot.last <= source_end,
                        "Shot '{}' goes past the source end",
                        shot.name
                    );
                    ensure!(
                        shot.takes.len() <= MAX_TAKES && shot.active_take <= shot.takes.len(),
                        "Invalid take list or selection"
                    );
                    for take in &shot.takes {
                        let offset = i64::from(take.offset);
                        let first = i64::from(shot.first) + offset;
                        let last = i64::from(shot.last) + offset;
                        ensure!(valid_name(&take.name) && first >= 0 && last <= i64::from(source_end),
                            "Take '{}' lies outside the source timeline; adjust the trim or its source in", take.name);
                    }
                } else {
                    ensure!(
                        shot.takes.is_empty() && shot.active_take == 0,
                        "Assign takes to individual shots, not a nested edit"
                    );
                    validate(&shot.children, source_end, level + 1, count)?;
                    ensure!(
                        shot.last < Shot::edit_len(&shot.children),
                        "Trim '{}' to fit its nested edit before shortening the children",
                        shot.name
                    );
                }
            }
            ensure!(
                Shot::edit_len(shots) <= MAX_DURATION_FRAMES,
                "A shot edit exceeds {MAX_DURATION_FRAMES} frames"
            );
            Ok(())
        }
        let mut count = 0;
        validate(shots, source_end, 1, &mut count)
    }

    pub(crate) fn valid_cameras(shots: &[Self], actors: &[Actor]) -> bool {
        shots.iter().all(|s| {
            s.takes.iter().all(|t| {
                t.camera
                    .is_none_or(|i| actors.get(i).is_some_and(Actor::is_camera))
            }) && Self::valid_cameras(&s.children, actors)
        })
    }

    pub(crate) fn actor_removed(shots: &mut [Self], removed: usize) {
        for s in shots {
            for t in &mut s.takes {
                t.camera = t.camera.and_then(|i| match i.cmp(&removed) {
                    std::cmp::Ordering::Less => Some(i),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(i - 1),
                });
            }
            Self::actor_removed(&mut s.children, removed);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EditSpan {
    pub start: f64,
    pub end: f64,
    source_start: f64,
    pub speed: f64,
    /// Max playable picture time; the final authored frame still has a
    /// full frame's worth of audio and no extra picture key.
    picture_last: f64,
    camera: Option<usize>,
}

impl EditSpan {
    pub(crate) fn source_at(self, edit_time: f64) -> f64 {
        snap_integer(self.source_start + (edit_time - self.start) * self.speed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShotTime {
    pub source: u32,
    pub subframe: f64,
    pub begin: f64,
    pub end: f64,
    pub speed: f64,
    pub camera: Option<usize>,
}

impl ShotTime {
    pub(crate) fn source_sample(self, time: f64) -> f32 {
        let sample = time as f32;
        // Rounding to a GPU frame coordinate must not land on the first
        // frame of the following cut when the intended sample is below it.
        if time < self.end && f64::from(sample) >= self.end {
            sample.next_down()
        } else {
            sample
        }
    }
}

#[derive(Default)]
pub(crate) struct ShotEditMap {
    spans: Vec<EditSpan>,
}

impl ShotEditMap {
    pub(crate) fn from_shots(shots: &[Shot]) -> Self {
        let mut spans = Vec::new();
        let mut start = 0;
        for shot in shots {
            let len = shot.len();
            let speed = f64::from(shot.speed) / 100.0;
            let at = f64::from(start);
            let lo = f64::from(shot.first);
            let hi = f64::from(shot.last) + 1.;
            let natural_end = snap_integer(at + (hi - lo) / speed);
            let end = f64::from(start + len);
            if shot.children.is_empty() {
                let (offset, camera) = shot
                    .selected_take()
                    .map_or((0., None), |t| (f64::from(t.offset), t.camera));
                spans.push(EditSpan {
                    start: at,
                    end: natural_end,
                    source_start: lo + offset,
                    speed,
                    picture_last: hi - 1. + offset,
                    camera,
                });
            } else {
                for span in Self::from_shots(&shot.children).spans {
                    let first = span.start.max(lo);
                    let last = span.end.min(hi);
                    if last - first <= EPSILON {
                        continue;
                    }
                    spans.push(EditSpan {
                        start: snap_integer(at + (first - lo) / speed),
                        end: snap_integer(at + (last - lo) / speed),
                        source_start: span.source_at(first),
                        speed: span.speed * speed,
                        picture_last: span.picture_last,
                        camera: span.camera,
                    });
                }
            }
            if end - natural_end > EPSILON {
                if let Some(tail) = spans.last().copied() {
                    // Round the displayed duration up to a whole frame. A
                    // nested parent may sample this fractional padding; hold
                    // the outgoing picture there without leaking later audio.
                    let out = tail.source_at(tail.end);
                    let hold = if out <= tail.picture_last && tail.speed > 0. {
                        f64::from((out as f32).next_down()).max(tail.source_start)
                    } else {
                        out.min(tail.picture_last)
                    };
                    spans.push(EditSpan {
                        start: natural_end,
                        end,
                        source_start: hold,
                        speed: 0.,
                        ..tail
                    });
                }
            }
            start += len;
        }
        Self { spans }
    }

    pub(crate) fn spans(&self) -> &[EditSpan] {
        &self.spans
    }

    pub(crate) fn at(
        &self,
        master: u32,
        cuts: &std::collections::BTreeMap<u32, usize>,
    ) -> Option<ShotTime> {
        let t = f64::from(master);
        let span = *self.spans.get(self.spans.partition_point(|s| s.end <= t))?;
        if t < span.start {
            return None;
        }
        let subframe = span.source_at(t).min(span.picture_last);
        let source = subframe.floor() as u32;
        let mut begin = span.source_start.min(span.picture_last);
        let mut end = span.source_at(span.end).min(span.picture_last);
        let camera = span.camera.or_else(|| {
            let current = cuts
                .range(..=source)
                .next_back()
                .map(|(&frame, &camera)| (frame, camera));
            if let Some((frame, _)) = current {
                begin = begin.max(f64::from(frame));
            }
            if let Some((&next, _)) = cuts.range((source + 1)..).next() {
                end = end.min(f64::from(next));
            }
            current.map(|(_, camera)| camera)
        });
        Some(ShotTime {
            source,
            subframe,
            begin,
            end,
            speed: span.speed,
            camera,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        project::{Project, SceneActorKind},
        sequence::Sequence,
    };
    use glam::Vec3;

    #[test]
    fn nested_trim_rate_and_take_use_piecewise_source_time() -> Result<()> {
        let mut a = Shot::source("A", 10, 15);
        a.speed = 50;
        let mut b = Shot::source("B", 20, 23);
        b.speed = 200;
        b.takes.push(ShotTake {
            name: "Alt".into(),
            offset: 40,
            camera: Some(7),
        });
        b.active_take = 1;
        let mut inner = Shot::group("Inner", vec![a, b])?;
        inner.first = 7;
        inner.speed = 200;
        let mut outer = Shot::group("Outer", vec![Shot::source("Lead", 0, 1), inner])?;
        outer.first = 1;
        outer.speed = 50;
        Shot::validate_tree(&[outer.clone()], 100)?;
        assert_eq!(outer.len(), 10);
        let map = ShotEditMap::from_shots(&[outer]);
        let cuts = [(0, 0), (14, 1), (61, 2)].into();
        let sample = |frame| map.at(frame, &cuts).unwrap();
        assert_eq!(
            (0..10).map(|f| sample(f).subframe).collect::<Vec<_>>(),
            [1., 1., 13.5, 14., 14.5, 15., 15., 60., 62., 63.],
        );
        assert_eq!(sample(2).camera, Some(0));
        assert_eq!(sample(2).end, 14.);
        assert_eq!(sample(3).camera, Some(1));
        assert_eq!(sample(3).begin, 14.);
        assert_eq!(sample(7).camera, Some(7));
        assert_eq!(sample(9).speed, 0.);
        assert!(map.at(10, &cuts).is_none());

        // An alternate that changes the camera and source doesn't move the
        // placement, so trims and frame numbering are stable.
        let legacy: Sequence = serde_json::from_value(serde_json::json!({
            "fps": 24, "tracks": {}, "shots": [{"name":"Legacy", "first":4, "last":7}]
        }))?;
        assert_eq!(legacy.shot_at(2).unwrap().source, 6);
        assert_eq!(
            serde_json::to_value(&legacy)?["shots"][0],
            serde_json::json!({
                "name":"Legacy", "first":4, "last":7
            })
        );
        Ok(())
    }

    #[test]
    fn rounded_nested_padding_cannot_expose_camera_after_trim() -> Result<()> {
        let leaf = Shot::source("Source", 10, 20);
        let mut inner = Shot::group("Fast Trim", vec![leaf])?;
        inner.last = 4; // Source 15 is outside this trim.
        inner.speed = 200; // Duration rounds up from 2.5 to 3 edit frames.
        let mut outer = Shot::group("Slow Parent", vec![inner])?;
        outer.speed = 50; // Source mapping samples the partial padding at edit 5.
        let map = ShotEditMap::from_shots(&[outer]);
        let padded = map.at(5, &[(0, 0), (15, 1)].into()).unwrap();
        assert_eq!(padded.speed, 0.);
        assert_eq!(padded.camera, Some(0));
        assert!(padded.source_sample(padded.subframe) < 15.);
        Ok(())
    }

    #[test]
    fn saved_alternate_takes_round_trip_and_rebind_after_camera_deletion() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let subject = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let first_camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        let alt_camera = project.place_scene_actor(SceneActorKind::Camera, Vec3::Y)?;
        project.sequence.set_cut(0, first_camera, &project.actors)?;
        project.sequence.key(
            subject,
            8,
            crate::sequence::Pose::capture(&project.actors[subject]),
        )?;
        let mut shot = Shot::source("Dialogue", 8, 11);
        shot.takes.push(ShotTake {
            name: "Take B".into(),
            offset: 20,
            camera: Some(alt_camera),
        });
        shot.active_take = 1;
        shot.speed = 50;
        let mut group = Shot::group("Assembly", vec![shot.clone()])?;
        group.first = 1;
        project.sequence.set_shots(vec![group.clone()])?;
        let root = project.root.clone();
        project.save()?;
        let mut opened = Project::open_existing(&root)?;
        assert_eq!(opened.sequence.shots(), &[group]);
        assert_eq!(opened.sequence.shot_at(0).unwrap().subframe, 28.5);
        assert_eq!(opened.sequence.shot_at(0).unwrap().camera, Some(alt_camera));
        assert!(opened.sequence.sample(subject, 8).is_some());
        opened.actors.remove(subject);
        opened.sequence.actor_removed(subject);
        assert_eq!(
            opened.sequence.shot_at(0).unwrap().camera,
            Some(alt_camera - 1)
        );
        opened.actors.remove(alt_camera - 1);
        opened.sequence.actor_removed(alt_camera - 1);
        opened.sequence.validate(&opened.actors)?;
        assert_eq!(
            opened.sequence.shot_at(0).unwrap().camera,
            Some(first_camera - 1)
        );
        Ok(())
    }

    #[test]
    fn invalid_nested_ranges_and_inactive_take_offsets_are_atomic() -> Result<()> {
        let mut sequence = Sequence::default();
        let shot = Shot::source("Safe", 9, 12);
        sequence.set_shots(vec![shot.clone()])?;
        let mut invalid = Shot::group("Edit", vec![shot.clone()])?;
        invalid.last = 4;
        assert!(sequence.set_shots(vec![invalid]).is_err());
        let mut invalid = shot.clone();
        invalid.takes.push(ShotTake {
            name: "Bad offset".into(),
            offset: -20,
            camera: None,
        });
        assert!(sequence.set_shots(vec![invalid]).is_err());
        let mut deep = shot.clone();
        for _ in 0..MAX_LEVELS {
            deep = Shot::group("Too deep", vec![deep])?;
        }
        assert!(sequence.set_shots(vec![deep]).is_err());
        assert_eq!(sequence.shots(), &[shot]);
        Ok(())
    }
}
