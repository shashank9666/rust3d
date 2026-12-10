//! Bounded glTF joint and embedded transform-clip evaluator for animated meshes.
use crate::mesh::Vertex;
use anyhow::{ensure, Context, Result};
use glam::{Mat4, Quat, Vec3, Vec4};
use gltf::animation::{util::ReadOutputs, Interpolation, Property};

#[test]
fn imported_clip_poses_skin_and_survives_project_reopen() -> Result<()> {
    use crate::project::Project;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Rig test")?;
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    let asset = project.import(&file)?;
    let actor = project.place(asset)?;
    let rig = project.assets[asset]
        .mesh
        .rig
        .as_ref()
        .context("missing skin")?;
    assert_eq!(rig.joint_count(), 2);
    assert_eq!(rig.clips[0].name, "Arm Test");
    let mut play = Playback::new(0);
    play.start_frame = 12;
    let root = rig.pose(None, 0., 24).unwrap();
    let before = rig.pose(Some(play), 4., 24).unwrap();
    assert!(root
        .iter()
        .zip(&before)
        .all(|(a, b)| a.position == b.position));
    let bent = rig.pose(Some(play), 36., 24).unwrap();
    assert_eq!(
        bent[0].position, root[0].position,
        "unmoving root vertices must stay put"
    );
    let span = bent
        .iter()
        .zip(&root)
        .any(|(a, b)| (Vec3::from_array(a.position) - Vec3::from_array(b.position)).length() > 0.5);
    assert!(
        span,
        "joint motion must deform the mesh, not just the actor transform"
    );
    let halfway = rig.pose(Some(play), 24.5, 24).unwrap();
    assert_ne!(
        halfway[8].position, bent[8].position,
        "subframes should be interpolated"
    );
    project.actors[actor].playback = Some(play);
    project.save()?;
    let reopened = Project::open(&project.root)?;
    assert_eq!(reopened.actors[actor].playback, Some(play));
    assert_eq!(
        reopened.assets[asset].mesh.rig.as_ref().unwrap().clips[0].name,
        "Arm Test"
    );
    Ok(())
}

#[test]
fn overlapping_sections_seek_and_roundtrip() -> Result<()> {
    use crate::project::{Project, SceneActorKind};
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Animation sections")?;
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    let asset = project.import(&file)?;
    let actor = project.place(asset)?;
    let rig = project.assets[asset].mesh.rig.as_ref().unwrap().clone();
    let wide = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    let close = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::Y)?;
    project.sequence.set_cut(0, wide, &project.actors)?;
    project.sequence.set_cut(96, close, &project.actors)?;
    let sections = [
        Section {
            playback: Playback::new(0),
            end: 84,
        },
        Section {
            playback: Playback {
                start_frame: 72,
                speed: 0.5,
                ..Playback::new(0)
            },
            end: 240,
        },
    ];
    assert!(rig.valid_sections(&sections));
    let mut invalid = sections.to_vec();
    invalid.insert(
        1,
        Section {
            playback: Playback {
                start_frame: 64,
                ..Playback::new(0)
            },
            end: 90,
        },
    );
    assert!(
        !rig.valid_sections(&invalid),
        "a third overlapping section must be rejected"
    );
    assert!(!rig.valid_sections(&[Section {
        end: 241,
        ..sections[0]
    }]));
    let evaluate = |at| rig.sample(None, &sections, at, 24);
    assert!(evaluate(71.).blend.is_none());
    assert_eq!(evaluate(72.).blend.unwrap().1, 0.);
    assert_eq!(evaluate(78.).blend.unwrap().1, 0.5);
    assert!(evaluate(83.5).blend.unwrap().1 > 0.99);
    assert!(evaluate(84.).blend.is_none());
    let mix = evaluate(78.);
    let single = |moment| Sample {
        primary: moment,
        blend: None,
    };
    let a = rig.skin_sample(single(mix.primary)).unwrap();
    let b = rig.skin_sample(single(mix.blend.map(|(p, _)| p))).unwrap();
    let middle = rig.skin_sample(mix).unwrap();
    assert!(a
        .iter()
        .zip(&b)
        .zip(&middle)
        .any(|((a, b), c)| a.position != c.position && b.position != c.position));
    project.actors[actor].animation_sections = sections.to_vec();
    project.save()?;
    let reopened = Project::open(&project.root)?;
    let loaded = reopened.assets[asset].mesh.rig.as_ref().unwrap();
    assert_eq!(reopened.sequence.cut_at(95), Some(wide));
    assert_eq!(reopened.sequence.cut_at(96), Some(close));
    for frame in [96., 71., 83.5, 72., 239., 84., 78., 0., 95.] {
        let sample = loaded.sample(None, &reopened.actors[actor].animation_sections, frame, 24);
        assert_eq!(sample, evaluate(frame));
        assert!(loaded
            .skin_sample(sample)
            .unwrap()
            .iter()
            .zip(rig.skin_sample(evaluate(frame)).unwrap())
            .all(|(a, b)| a.position == b.position));
    }
    Ok(())
}

#[test]
fn optional_local_vrm_smoke() -> Result<()> {
    let Some(path) = std::env::var_os("RE5_TEST_VRM") else {
        return Ok(());
    };
    let mesh = crate::import::load(std::path::Path::new(&path))?;
    let rig = mesh
        .rig
        .as_ref()
        .with_context(|| format!("VRM imported without a rig: {:?}", mesh.warnings))?;
    let index = rig
        .clips
        .iter()
        .position(|c| c.name == "Walk In Place (VRM preview)")
        .context("VRM humanoid walk preview not available")?;
    let play = Playback::new(index);
    let idle = rig
        .clips
        .iter()
        .position(|c| c.name == "Idle (VRM preview)")
        .context("VRM humanoid idle preview not available")?;
    let sections = [
        Section {
            playback: play,
            end: 84,
        },
        Section {
            playback: Playback {
                start_frame: 72,
                ..Playback::new(idle)
            },
            end: 240,
        },
    ];
    assert!(rig.valid_sections(&sections));
    let middle = rig.sample(None, &sections, 78., 24);
    assert_eq!(middle.blend.unwrap().1, 0.5);
    assert!(rig
        .skin_sample(middle)
        .context("blended VRM pose")?
        .iter()
        .all(|v| Vec3::from_array(v.position).is_finite()));
    let a = rig.pose(Some(play), 0., 24).context("pose start")?;
    let b = rig.pose(Some(play), 7.5, 24).context("pose subframe")?;
    assert!(
        a.iter()
            .zip(b.iter())
            .filter(
                |(a, b)| (Vec3::from_array(a.position) - Vec3::from_array(b.position)).length()
                    > 0.005
            )
            .count()
            > 128
    );
    Ok(())
}

pub const MAX_VERTICES: usize = 450_000;
pub const ACTIVE_RIGS: usize = 8;
const MAX_NODES: usize = 2048;
const MAX_KEYS: usize = 131_072;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Playback {
    pub clip: usize,
    pub start_frame: u32,
    pub speed: f32,
    pub repeat: bool,
}
impl Playback {
    pub fn new(clip: usize) -> Self {
        Self {
            clip,
            start_frame: 0,
            speed: 1.,
            repeat: true,
        }
    }

    pub fn valid(self, rig: &Rig) -> bool {
        self.clip < rig.clips.len()
            && self.start_frame <= crate::sequence::LAST_FRAME
            && (0.05..=4.).contains(&self.speed)
    }
}

pub const MAX_SECTIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub playback: Playback,
    /// Exclusive sequence frame; 240 includes the last visible frame (239).
    pub end: u32,
}

impl Section {
    pub fn start(self) -> u32 {
        self.playback.start_frame
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    clip: usize,
    time: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sample {
    primary: Option<Moment>,
    blend: Option<(Moment, f32)>,
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    matrix: Option<Mat4>,
    location: Vec3,
    rotation: Quat,
    scale: Vec3,
}
impl Pose {
    fn matrix(self) -> Mat4 {
        self.matrix.unwrap_or_else(|| {
            Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.location)
        })
    }
}

#[derive(Debug)]
struct Channel {
    node: usize,
    kind: Property,
    interpolation: Interpolation,
    times: Vec<f32>,
    values: Vec<Vec4>,
}
impl Channel {
    fn sample(&self, time: f32) -> Vec4 {
        let high = self.times.partition_point(|&key| key <= time);
        let a = high.saturating_sub(1);
        let cubic = self.interpolation == Interpolation::CubicSpline;
        let value = |i: usize| self.values[if cubic { i * 3 + 1 } else { i }];
        let start = value(a);
        if high == 0 || high == self.times.len() || self.interpolation == Interpolation::Step {
            return start;
        }
        let length = self.times[high] - self.times[a];
        let t = ((time - self.times[a]) / length).clamp(0., 1.);
        let end = value(high);
        if cubic {
            let t2 = t * t;
            let t3 = t2 * t;
            return start * (2. * t3 - 3. * t2 + 1.)
                + self.values[a * 3 + 2] * (length * (t3 - 2. * t2 + t))
                + end * (-2. * t3 + 3. * t2)
                + self.values[high * 3] * (length * (t3 - t2));
        }
        if self.kind == Property::Rotation {
            let quat = |v: Vec4| Quat::from_xyzw(v.x, v.y, v.z, v.w).normalize();
            return Vec4::from_array(quat(start).slerp(quat(end), t).to_array());
        }
        start.lerp(end, t)
    }
}

#[derive(Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    channels: Vec<Channel>,
}

#[derive(Debug)]
struct Skin {
    joints: Vec<usize>,
    inverse_bind: Vec<Mat4>,
}

#[derive(Clone, Copy, Debug)]
pub struct Influence {
    pub position: Vec3,
    pub normal: Vec3,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

#[derive(Debug)]
pub struct Span {
    pub first: usize,
    pub skin: usize,
    pub vertices: Vec<Influence>,
}

#[derive(Debug)]
pub struct Rig {
    local: Vec<Pose>,
    order: Vec<usize>,
    parents: Vec<Option<usize>>,
    skins: Vec<Skin>,
    pub clips: Vec<Clip>,
    pub spans: Vec<Span>,
    pub source: Vec<Vertex>,
}

impl Rig {
    pub fn read(gltf: &gltf::Document, bytes: &[u8]) -> Result<Option<Self>> {
        if gltf.skins().len() == 0 {
            return Ok(None);
        }
        let count = gltf.nodes().len();
        ensure!(
            count <= MAX_NODES && gltf.skins().len() <= 32,
            "rig exceeds the node or skin limit"
        );
        let mut parents = vec![None; count];
        let mut local = Vec::with_capacity(count);
        for node in gltf.nodes() {
            use gltf::scene::Transform;
            let pose = match node.transform() {
                Transform::Matrix { matrix } => Pose {
                    matrix: Some(Mat4::from_cols_array_2d(&matrix)),
                    location: Vec3::ZERO,
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                Transform::Decomposed {
                    translation,
                    rotation,
                    scale,
                } => {
                    let q = Quat::from_array(rotation);
                    ensure!(
                        q.is_finite() && q.length_squared() > 1e-10,
                        "invalid rig rotation"
                    );
                    Pose {
                        matrix: None,
                        location: Vec3::from_array(translation),
                        rotation: q.normalize(),
                        scale: Vec3::from_array(scale),
                    }
                }
            };
            ensure!(pose.matrix().is_finite(), "invalid rig transform");
            local.push(pose);
            for child in node.children() {
                ensure!(
                    parents[child.index()].replace(node.index()).is_none(),
                    "a rig node has multiple parents"
                );
            }
        }
        let mut todo: Vec<_> = gltf
            .nodes()
            .filter(|n| parents[n.index()].is_none())
            .collect();
        let mut order = Vec::with_capacity(count);
        while let Some(node) = todo.pop() {
            order.push(node.index());
            todo.extend(node.children());
        }
        ensure!(order.len() == count, "cyclic rig hierarchy");
        let mut skins = Vec::new();
        for skin in gltf.skins() {
            let joints: Vec<_> = skin.joints().map(|node| node.index()).collect();
            ensure!(
                !joints.is_empty() && joints.len() <= 512,
                "skin must have 1 to 512 joints"
            );
            let inverse_bind = skin
                .reader(|_| Some(bytes))
                .read_inverse_bind_matrices()
                .map(|m| {
                    m.take(joints.len())
                        .map(|v| Mat4::from_cols_array_2d(&v))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| vec![Mat4::IDENTITY; joints.len()]);
            ensure!(
                inverse_bind.len() == joints.len() && inverse_bind.iter().all(|m| m.is_finite()),
                "invalid inverse bind data"
            );
            skins.push(Skin {
                joints,
                inverse_bind,
            });
        }
        ensure!(
            gltf.animations().len() <= 64,
            "too many embedded animations"
        );
        let mut clips = Vec::new();
        let mut key_budget = MAX_KEYS;
        for animation in gltf.animations() {
            let mut duration: f32 = 0.;
            let mut channels = Vec::new();
            for channel in animation.channels() {
                let target = channel.target();
                let kind = target.property();
                if kind == Property::MorphTargetWeights {
                    continue;
                }
                let node = target.node().index();
                ensure!(
                    local[node].matrix.is_none(),
                    "animated rig node uses a matrix instead of TRS"
                );
                let interpolation = channel.sampler().interpolation();
                let reader = channel.reader(|_| Some(bytes));
                let times = reader.read_inputs().context("missing rig timestamps")?;
                ensure!(
                    times.len() > 0 && times.len() <= key_budget,
                    "embedded animation exceeds the key budget"
                );
                key_budget -= times.len();
                let times: Vec<_> = times.collect();
                ensure!(
                    times.iter().all(|t| (0. ..=7200.).contains(t))
                        && times.windows(2).all(|key| key[0] < key[1]),
                    "invalid animation timestamps"
                );
                let expect = times.len()
                    * if interpolation == Interpolation::CubicSpline {
                        3
                    } else {
                        1
                    };
                ensure!(
                    channel.sampler().output().count() == expect,
                    "invalid transform sampler size"
                );
                let values: Vec<Vec4> = match reader.read_outputs().context("missing rig values")? {
                    ReadOutputs::Translations(v) | ReadOutputs::Scales(v) => {
                        v.map(|x| Vec3::from_array(x).extend(0.)).collect()
                    }
                    ReadOutputs::Rotations(v) => v.into_f32().map(Vec4::from_array).collect(),
                    ReadOutputs::MorphTargetWeights(_) => unreachable!(),
                };
                ensure!(
                    values.len() == expect
                        && values
                            .iter()
                            .all(|v| v.is_finite() && v.abs().max_element() < 1e8),
                    "invalid animation values"
                );
                if kind == Property::Rotation {
                    let (skip, step) = if interpolation == Interpolation::CubicSpline {
                        (1, 3)
                    } else {
                        (0, 1)
                    };
                    ensure!(
                        values
                            .iter()
                            .skip(skip)
                            .step_by(step)
                            .all(|v| v.length_squared() > 1e-10),
                        "zero rotation quaternion"
                    );
                }
                duration = duration.max(*times.last().unwrap());
                channels.push(Channel {
                    node,
                    kind,
                    interpolation,
                    times,
                    values,
                });
            }
            clips.push(Clip {
                name: animation.name().unwrap_or("Embedded Animation").to_owned(),
                duration,
                channels,
            });
        }
        Ok(Some(Self {
            local,
            order,
            parents,
            skins,
            clips,
            spans: Vec::new(),
            source: Vec::new(),
        }))
    }

    /// Minimal procedural in-place clips for unanimated VRM avatars.
    /// Uses semantic humanoid bindings, not exporter-specific bone names.
    pub fn add_vrm_preview_clips(&mut self, json: &[u8]) {
        let Ok(root) = serde_json::from_slice::<serde_json::Value>(json) else {
            return;
        };
        let mut bindings = std::collections::BTreeMap::new();
        if let Some(bones) = root
            .pointer("/extensions/VRMC_vrm/humanoid/humanBones")
            .and_then(|v| v.as_object())
        {
            for (name, bone) in bones {
                if let Some(index) = bone
                    .get("node")
                    .and_then(|v| v.as_u64())
                    .filter(|&i| i < self.local.len() as u64)
                {
                    bindings.insert(name.as_str(), index as usize);
                }
            }
        } else if let Some(bones) = root
            .pointer("/extensions/VRM/humanoid/humanBones")
            .and_then(|v| v.as_array())
        {
            for bone in bones {
                if let (Some(name), Some(index)) = (
                    bone.get("bone").and_then(|v| v.as_str()),
                    bone.get("node")
                        .and_then(|v| v.as_u64())
                        .filter(|&i| i < self.local.len() as u64),
                ) {
                    bindings.insert(name, index as usize);
                }
            }
        }
        let bone = |name| bindings.get(name).copied();
        let (Some(hips), Some(left), Some(right)) =
            (bone("hips"), bone("leftUpperLeg"), bone("rightUpperLeg"))
        else {
            return;
        };
        if bone("leftLowerLeg").is_none() || bone("rightLowerLeg").is_none() {
            return;
        }
        let mut rest = vec![Mat4::IDENTITY; self.local.len()];
        for &i in &self.order {
            rest[i] = self.parents[i].map_or(Mat4::IDENTITY, |parent| rest[parent])
                * self.local[i].matrix();
        }
        let across = rest[right].w_axis.truncate() - rest[left].w_axis.truncate();
        let Some(side) = Vec3::new(across.x, 0., across.z).try_normalize() else {
            return;
        };
        let up = Vec3::Y;
        let front = side.cross(up);
        let height = bone("leftFoot").map_or(0.78, |foot| {
            (rest[hips].w_axis.y - rest[foot].w_axis.y)
                .abs()
                .clamp(0.12, 3.)
        });
        let parent_space = |node: usize, direction: Vec3| {
            let parent = self.parents[node].map_or(Mat4::IDENTITY, |i| rest[i]);
            let vector = parent.inverse().transform_vector3(direction);
            vector.is_finite().then_some(vector)
        };
        // Each channel is sampled by the same path as an imported animation.
        const ROLES: [&str; 10] = [
            "leftUpperLeg",
            "rightUpperLeg",
            "leftLowerLeg",
            "rightLowerLeg",
            "leftFoot",
            "rightFoot",
            "leftUpperArm",
            "rightUpperArm",
            "leftLowerArm",
            "rightLowerArm",
        ];
        for walk in [false, true] {
            let duration = if walk { 1.2 } else { 2.8 };
            let times: Vec<f32> = (0..=32).map(|i| duration * i as f32 / 32.).collect();
            let phase = |i: usize| std::f32::consts::TAU * i as f32 / 32.;
            let mut channels = Vec::new();
            let mut used = std::collections::BTreeSet::new();
            if let Some(vertical) =
                parent_space(hips, up).filter(|_| self.local[hips].matrix.is_none())
            {
                used.insert(hips);
                let values = (0..times.len())
                    .map(|i| {
                        let bob = if walk {
                            -(0.021 + 0.014 * (2. * phase(i)).cos()) * height
                        } else {
                            0.006 * phase(i).sin() * height
                        };
                        (self.local[hips].location + vertical * bob).extend(0.)
                    })
                    .collect();
                channels.push(Channel {
                    node: hips,
                    kind: Property::Translation,
                    interpolation: Interpolation::Linear,
                    times: times.clone(),
                    values,
                });
            }
            for (role, name) in ROLES.iter().enumerate() {
                let Some(node) =
                    bone(*name).filter(|&i| self.local[i].matrix.is_none() && used.insert(i))
                else {
                    continue;
                };
                let Some(axis) = parent_space(node, side).and_then(Vec3::try_normalize) else {
                    continue;
                };
                let Some(drop_axis) = parent_space(node, front).and_then(Vec3::try_normalize)
                else {
                    continue;
                };
                let sign = if role % 2 == 0 { 1. } else { -1. };
                let values = (0..times.len())
                    .map(|i| {
                        let cycle = phase(i);
                        let s = cycle.sin() * sign;
                        let c = cycle.cos() * sign;
                        let (swing, drop) = match role {
                            0..=1 if walk => (-0.48 * s, 0.),
                            2..=3 if walk => (0.08 + 0.69 * c.max(0.).powi(2), 0.),
                            4..=5 if walk => (-0.10 - 0.26 * c.max(0.), 0.),
                            6..=7 => (if walk { 0.24 * s } else { 0.04 * s }, sign * 1.12),
                            8..=9 => (if walk { -0.18 - 0.10 * s } else { -0.13 }, 0.),
                            _ => (0., 0.),
                        };
                        let rotation = Quat::from_axis_angle(axis, swing)
                            * Quat::from_axis_angle(drop_axis, drop)
                            * self.local[node].rotation;
                        Vec4::from_array(rotation.normalize().to_array())
                    })
                    .collect();
                channels.push(Channel {
                    node,
                    kind: Property::Rotation,
                    interpolation: Interpolation::Linear,
                    times: times.clone(),
                    values,
                });
            }
            if channels.len() >= 5 {
                self.clips.push(Clip {
                    name: if walk {
                        "Walk In Place (VRM preview)"
                    } else {
                        "Idle (VRM preview)"
                    }
                    .into(),
                    duration,
                    channels,
                });
            }
        }
    }

    pub fn joint_count(&self) -> usize {
        self.skins.iter().map(|skin| skin.joints.len()).sum()
    }

    pub fn palette_size(&self, skin: usize) -> usize {
        self.skins[skin].joints.len()
    }

    pub(crate) fn valid_sections(&self, sections: &[Section]) -> bool {
        sections.len() <= MAX_SECTIONS
            && sections.iter().all(|s| {
                s.playback.valid(self)
                    && s.start() < s.end
                    && s.end <= crate::sequence::LAST_FRAME + 1
            })
            && sections
                .windows(2)
                .all(|p| p[0].start() < p[1].start() && p[0].end < p[1].end)
            && sections.windows(3).all(|p| p[0].end <= p[2].start())
    }

    fn moment(&self, play: Playback, frame: f32, fps: u32) -> Option<Moment> {
        if !play.valid(self) || !frame.is_finite() || frame < play.start_frame as f32 {
            return None;
        }
        let duration = self.clips[play.clip].duration;
        let elapsed = (frame - play.start_frame as f32) * play.speed / fps.max(1) as f32;
        let time = if play.repeat && duration > 1e-6 {
            elapsed.rem_euclid(duration)
        } else {
            elapsed.min(duration)
        };
        Some(Moment {
            clip: play.clip,
            time,
        })
    }

    pub(crate) fn sample(
        &self,
        playback: Option<Playback>,
        sections: &[Section],
        frame: f32,
        fps: u32,
    ) -> Sample {
        if sections.is_empty() {
            return Sample {
                primary: playback.and_then(|p| self.moment(p, frame, fps)),
                blend: None,
            };
        }
        let mut active = sections
            .iter()
            .filter(|s| frame >= s.start() as f32 && frame < s.end as f32);
        let Some(a) = active.next() else {
            return Sample::default();
        };
        let primary = self.moment(a.playback, frame, fps);
        let blend = active.next().and_then(|b| {
            let next = self.moment(b.playback, frame, fps)?;
            let u = ((frame - b.start() as f32) / (a.end - b.start()) as f32).clamp(0., 1.);
            Some((next, u * u * (3. - 2. * u)))
        });
        Sample { primary, blend }
    }

    pub fn pose(&self, playback: Option<Playback>, frame: f32, fps: u32) -> Option<Vec<Vertex>> {
        self.skin_sample(self.sample(playback, &[], frame, fps))
    }

    fn sample_local(&self, moment: Option<Moment>) -> Vec<Pose> {
        let mut local = self.local.clone();
        if let Some(Moment { clip, time }) = moment {
            for c in &self.clips[clip].channels {
                let value = c.sample(time);
                let node = &mut local[c.node];
                match c.kind {
                    Property::Translation if value.is_finite() => node.location = value.truncate(),
                    Property::Scale if value.is_finite() => node.scale = value.truncate(),
                    Property::Rotation => {
                        let q = Quat::from_array(value.to_array());
                        if q.is_finite() && q.length_squared() > 1e-10 {
                            node.rotation = q.normalize();
                        }
                    }
                    _ => {}
                }
            }
        }
        local
    }

    pub(crate) fn skin_sample(&self, sample: Sample) -> Option<Vec<Vertex>> {
        if self.source.is_empty() {
            return None;
        }
        let mut local = self.sample_local(sample.primary);
        if let Some((next, weight)) = sample.blend.filter(|(_, w)| *w > 0.) {
            for (a, b) in local.iter_mut().zip(self.sample_local(Some(next))) {
                if a.matrix.is_none() {
                    a.location = a.location.lerp(b.location, weight);
                    a.rotation = a.rotation.slerp(b.rotation, weight).normalize();
                    a.scale = a.scale.lerp(b.scale, weight);
                }
            }
        }
        let mut global = vec![Mat4::IDENTITY; local.len()];
        for &i in &self.order {
            global[i] = if let Some(parent) = self.parents[i] {
                global[parent] * local[i].matrix()
            } else {
                local[i].matrix()
            };
        }
        let palettes: Vec<Vec<_>> = self
            .skins
            .iter()
            .map(|skin| {
                skin.joints
                    .iter()
                    .zip(&skin.inverse_bind)
                    .map(|(&joint, &bind)| {
                        let skin = global[joint] * bind;
                        let normal = skin.inverse().transpose();
                        (skin, normal)
                    })
                    .collect()
            })
            .collect();
        let mut out = self.source.clone();
        for span in &self.spans {
            let matrices = &palettes[span.skin];
            let expanded = out.get_mut(span.first..span.first + span.vertices.len())?;
            for (v, skin) in expanded.iter_mut().zip(&span.vertices) {
                let mut position = Vec3::ZERO;
                let mut normal = Vec3::ZERO;
                let mut active = false;
                for (&j, &w) in skin.joints.iter().zip(&skin.weights) {
                    if w <= 0. {
                        continue;
                    }
                    let &(point, vector) = matrices.get(usize::from(j))?;
                    position += point.transform_point3(skin.position) * w;
                    normal += if vector.is_finite() {
                        vector.transform_vector3(skin.normal) * w
                    } else {
                        Vec3::ZERO
                    };
                    active = true;
                }
                if active && position.is_finite() && position.abs().max_element() <= 1e12 {
                    v.position = position.to_array();
                    let normal = normal.normalize_or_zero();
                    if normal != Vec3::ZERO {
                        v.normal = normal.to_array();
                    }
                }
            }
        }
        Some(out)
    }
}
