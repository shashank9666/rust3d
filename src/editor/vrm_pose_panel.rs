//! Shared typed edit path for the live slider panel and local pose-key files.
use super::*;
use crate::{
    mouth::{self, Face},
    rig::{
        body_pose::{self, Channel as Body},
        face_bones::Channel as Joint,
    },
};
use std::{collections::BTreeMap, io::Read};

const PANEL_OPEN: &str = "vrm-pose-panel-open";
const LIMIT: usize = 2048;

#[derive(Clone, Copy, Default, PartialEq)]
enum RigPage {
    Body,
    #[default]
    Face,
    Hands,
    Eyes,
    Library,
    Motion,
    Clips,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum FacePage {
    #[default]
    Expressions,
    BlendShapes,
}

const RIG_PAGE: &str = "vrm-rig-page";
const DIGITS: [&str; 5] = ["Thumb", "Index", "Middle", "Ring", "Little"];
const CURL_LIMIT: [[f32; 3]; 5] = [
    [15., 38., 55.],
    [70., 88., 65.],
    [73., 90., 68.],
    [75., 90., 70.],
    [77., 90., 72.],
];
const HANDS: [[[Body; 3]; 5]; 2] = {
    use Body::*;
    [
        [
            [LeftThumbMetacarpal, LeftThumbProximal, LeftThumbDistal],
            [LeftIndexProximal, LeftIndexIntermediate, LeftIndexDistal],
            [LeftMiddleProximal, LeftMiddleIntermediate, LeftMiddleDistal],
            [LeftRingProximal, LeftRingIntermediate, LeftRingDistal],
            [LeftLittleProximal, LeftLittleIntermediate, LeftLittleDistal],
        ],
        [
            [RightThumbMetacarpal, RightThumbProximal, RightThumbDistal],
            [RightIndexProximal, RightIndexIntermediate, RightIndexDistal],
            [
                RightMiddleProximal,
                RightMiddleIntermediate,
                RightMiddleDistal,
            ],
            [RightRingProximal, RightRingIntermediate, RightRingDistal],
            [
                RightLittleProximal,
                RightLittleIntermediate,
                RightLittleDistal,
            ],
        ],
    ]
};

type CurlAxes = [[Option<Vec3>; 3]; 5];

fn hand_curl_axes(rig: &crate::rig::Rig, right: bool) -> CurlAxes {
    use crate::rig::Sample;
    let rest = |channel: Body| {
        let joint = rig
            .body_pose
            .skeleton
            .iter()
            .find(|joint| joint.role.as_deref() == Some(channel.role()))?;
        rig.socket_pose(Sample::default(), joint.node, None)
    };
    let hand = HANDS[usize::from(right)];
    let joints = hand.map(|digit| digit.map(rest));
    let Some(wrist) = rest(if right {
        Body::RightHand
    } else {
        Body::LeftHand
    }) else {
        return [[None; 3]; 5];
    };
    let position = |m: glam::Mat4| m.w_axis.truncate();
    let palm = (|| {
        let across = position(joints[1][0]?) - position(joints[4][0]?);
        let forward = (position(joints[1][0]?) + position(joints[4][0]?)) * 0.5 - position(wrist);
        let normal = across.cross(forward).try_normalize()?;
        Some(if right { normal } else { -normal })
    })();
    let Some(palm) = palm else {
        return [[None; 3]; 5];
    };
    std::array::from_fn(|digit| {
        std::array::from_fn(|segment| {
            let channel = hand[digit][segment];
            if !rig.body_pose.supports(channel) {
                return None;
            }
            let m = joints[digit][segment]?;
            let direction = joints[digit]
                .get(segment + 1)
                .copied()
                .flatten()
                .map(|next| position(next) - position(m))
                .or_else(|| {
                    segment
                        .checked_sub(1)
                        .and_then(|prior| joints[digit][prior])
                        .map(|prior| position(m) - position(prior))
                })?;
            let world = direction.try_normalize()?.cross(palm).try_normalize()?;
            let local = m.inverse().transform_vector3(world);
            local.is_finite().then_some(local)?.try_normalize()
        })
    })
}

fn rotation(degrees: Vec3) -> glam::Quat {
    let r = degrees * (std::f32::consts::PI / 180.);
    glam::Quat::from_euler(glam::EulerRot::YXZ, r.y, r.x, r.z)
}

fn curl_twist(q: glam::Quat, axis: Vec3) -> glam::Quat {
    let amount = Vec3::new(q.x, q.y, q.z).dot(axis);
    let around = axis * amount;
    let twist = glam::Quat::from_xyzw(around.x, around.y, around.z, q.w);
    if twist.length_squared() > 1e-8 {
        twist.normalize()
    } else {
        glam::Quat::IDENTITY
    }
}

fn replace_curl(degrees: Vec3, axis: Vec3, desired: f32) -> [f32; 3] {
    let q = rotation(degrees);
    let result =
        q * curl_twist(q, axis).inverse() * glam::Quat::from_axis_angle(axis, desired.to_radians());
    let (y, x, z) = result.normalize().to_euler(glam::EulerRot::YXZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()].map(|v| v.clamp(-180., 180.))
}

fn hand_curl_value(
    keys: &body_pose::Keys,
    right: bool,
    digit: usize,
    axes: &CurlAxes,
    frame: u32,
) -> f32 {
    let mut sum = 0.;
    let mut count = 0.;
    for (i, channel) in HANDS[usize::from(right)][digit].into_iter().enumerate() {
        if let Some(axis) = axes[digit][i] {
            let q = rotation(body_pose::sample(keys, channel, frame as f32));
            let twist = curl_twist(q, axis);
            sum += twist.to_scaled_axis().dot(axis).to_degrees() / CURL_LIMIT[digit][i];
            count += 1.;
        }
    }
    if count > 0. {
        (sum / count).clamp(0., 1.)
    } else {
        0.
    }
}

fn hand_keys(
    keys: &body_pose::Keys,
    right: bool,
    axes: &CurlAxes,
    frame: u32,
    values: [Option<f32>; 5],
) -> Vec<PoseValue> {
    let mut result = Vec::new();
    for (digit, value) in values.into_iter().enumerate() {
        let Some(value) = value else {
            continue;
        };
        for (i, joint) in HANDS[usize::from(right)][digit].into_iter().enumerate() {
            let Some(axis) = axes[digit][i] else {
                continue;
            };
            let angles = body_pose::sample(keys, joint, frame as f32);
            let value = replace_curl(angles, axis, value * CURL_LIMIT[digit][i]);
            result.push(PoseValue::Body {
                joint,
                value: Some(value),
            });
        }
    }
    result
}

fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer)
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(tag = "channel", rename_all = "snake_case", deny_unknown_fields)]
enum PoseValue {
    Body {
        joint: Body,
        #[serde(deserialize_with = "required_nullable")]
        value: Option<[f32; 3]>,
    },
    Expression {
        shape: Face,
        #[serde(deserialize_with = "required_nullable")]
        value: Option<f32>,
    },
    EyeJaw {
        joint: Joint,
        #[serde(deserialize_with = "required_nullable")]
        value: Option<f32>,
    },
    BlendShape {
        shape: String,
        #[serde(deserialize_with = "required_nullable")]
        value: Option<f32>,
    },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PoseKey {
    frame: u32,
    value: PoseValue,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PoseKeyFile {
    version: u32,
    keys: Vec<PoseKey>,
}

fn set<K: Ord + Copy, V: Copy + PartialEq>(
    tracks: &mut BTreeMap<K, BTreeMap<u32, V>>,
    key: K,
    frame: u32,
    value: Option<V>,
) -> bool {
    if let Some(value) = value {
        tracks.entry(key).or_default().insert(frame, value) != Some(value)
    } else if let Some(track) = tracks.get_mut(&key) {
        let removed = track.remove(&frame).is_some();
        if track.is_empty() {
            tracks.remove(&key);
        }
        removed
    } else {
        false
    }
}

fn clear_pose_gesture(response: &egui::Response, actor: usize, frame: u32) {
    if response.drag_started() || !response.dragged() {
        let id = response.id.with((actor, frame, "pose-drag"));
        response.ctx.data_mut(|d| d.remove::<bool>(id));
    }
}

impl Editor {
    fn apply_pose_key_file(
        &mut self,
        actor: usize,
        path: &std::path::Path,
    ) -> anyhow::Result<usize> {
        let file = std::fs::File::open(path)?;
        anyhow::ensure!(file.metadata()?.is_file(), "Choose a regular JSON file.");
        let mut json = Vec::new();
        const MAX_BYTES: u64 = 1024 * 1024;
        file.take(MAX_BYTES + 1).read_to_end(&mut json)?;
        anyhow::ensure!(
            json.len() <= MAX_BYTES as usize,
            "Pose-key file exceeds 1 MiB."
        );
        let pose: PoseKeyFile = serde_json::from_slice(&json)?;
        anyhow::ensure!(pose.version == 1, "Unsupported pose-key version.");
        self.apply_pose_keys(actor, &pose.keys, false)
    }

    fn apply_pose_keys(
        &mut self,
        actor: usize,
        keys: &[PoseKey],
        merge: bool,
    ) -> anyhow::Result<usize> {
        anyhow::ensure!(
            !keys.is_empty() && keys.len() <= LIMIT,
            "Choose 1 to {LIMIT} pose keys."
        );
        let mut draft = self
            .project
            .actors
            .get(actor)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Select a rigged actor."))?;
        let rig = self.project.assets[draft.asset]
            .mesh
            .rig
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Select a rigged actor."))?;
        let mut changed = 0;
        for &PoseKey { frame, ref value } in keys {
            anyhow::ensure!(
                frame <= self.project.sequence.last_frame(),
                "Frame {frame} is outside the timeline."
            );
            let changed_key = match *value {
                PoseValue::Body { joint, value } => {
                    anyhow::ensure!(
                        rig.body_pose.supports(joint),
                        "Unsupported body control: {}",
                        joint.label()
                    );
                    let value = value.map(Vec3::from_array);
                    anyhow::ensure!(value.is_none_or(|v| joint.valid(v)), "Invalid body offset.");
                    set(&mut draft.body_pose_keys, joint, frame, value)
                }
                PoseValue::Expression { shape, value } => {
                    anyhow::ensure!(
                        rig.supports_face(shape),
                        "Unsupported expression: {}",
                        shape.label()
                    );
                    anyhow::ensure!(
                        value.is_none_or(|v| (0. ..=1.).contains(&v)),
                        "Expression weight must be 0–1."
                    );
                    set(&mut draft.face_keys, shape, frame, value)
                }
                PoseValue::EyeJaw { joint, value } => {
                    let range = rig.face_bones.range(joint).ok_or_else(|| {
                        anyhow::anyhow!("Unsupported eye/jaw control: {}", joint.label())
                    })?;
                    anyhow::ensure!(
                        value.is_none_or(|v| range.contains(&v)),
                        "Angle outside joint range."
                    );
                    set(&mut draft.face_bone_keys, joint, frame, value)
                }
                PoseValue::BlendShape { ref shape, value } => {
                    let mut slots = rig
                        .raw_names
                        .iter()
                        .enumerate()
                        .filter(|(_, name)| *name == shape);
                    let (slot, _) = slots
                        .next()
                        .ok_or_else(|| anyhow::anyhow!("Unknown raw shape: {shape}"))?;
                    anyhow::ensure!(slots.next().is_none(), "Ambiguous raw shape: {shape}");
                    anyhow::ensure!(
                        value.is_none_or(|v| (0. ..=1.).contains(&v)),
                        "Shape weight must be 0–1."
                    );
                    set(&mut draft.raw_morph_keys, slot, frame, value)
                }
            };
            changed += usize::from(changed_key);
        }
        if changed != 0 {
            let before = self.history_snapshot();
            self.project.actors[actor] = draft;
            self.transport.pause();
            self.dirty = true;
            self.record_pose_panel_edit(before, merge);
        }
        Ok(changed)
    }

    pub(super) fn pose_panel_button(&self, ui: &mut egui::Ui) {
        let id = egui::Id::new(PANEL_OPEN);
        let open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let toggle = ui
            .selectable_label(open, "Pose Editor")
            .on_hover_text("Edit additive body, eye, and expression sliders");
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-vrm-pose-toggle"), toggle.rect));
        if toggle.clicked() {
            ui.ctx().data_mut(|data| data.insert_temp(id, !open));
        }
    }

    pub(in crate::editor) fn open_character_rig(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| {
            let docked = self.modes.active == crate::editor::modes::EditorMode::Animation;
            d.insert_temp(egui::Id::new(PANEL_OPEN), !docked);
            if docked { d.insert_temp(egui::Id::new(RIG_PAGE), RigPage::Body); }
        });
    }

    pub(in crate::editor) fn open_character_face(&self, ctx: &egui::Context) {
        self.open_character_rig(ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(RIG_PAGE), RigPage::Face));
    }

    pub(in crate::editor) fn open_character_hands(&self, ctx: &egui::Context) {
        self.open_character_rig(ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(RIG_PAGE), RigPage::Hands));
    }

    pub(in crate::editor) fn vrm_pose_panel(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new(PANEL_OPEN);
        let mut open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if !open {
            return;
        }
        egui::Window::new("Character Rig & Face")
            .default_size([405., 535.])
            .min_size([290., 240.])
            .max_size((ctx.screen_rect().size() - egui::vec2(24., 44.)).max(egui::vec2(290., 240.)))
            .constrain_to(ctx.screen_rect())
            .resizable(true)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| self.character_controls(ui, false));
        ctx.data_mut(|d| d.insert_temp(id, open));
    }

    pub(in crate::editor) fn character_controls(&mut self, ui: &mut egui::Ui, docked: bool) {
        let ctx = ui.ctx().clone();
        let page_id = egui::Id::new(RIG_PAGE);
        let mut page = ctx.data(|d| d.get_temp::<RigPage>(page_id))
            .unwrap_or(if docked { RigPage::Motion } else { RigPage::default() });
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (RigPage::Motion, "Motion Library"),
                (RigPage::Clips, "Sequence Clips"),
                (RigPage::Body, "Bones"),
                (RigPage::Face, "Expressions"),
                (RigPage::Eyes, "Eyes & Gaze"),
                (RigPage::Hands, "Hands"),
                (RigPage::Library, "Pose Library"),
            ] {
                let button = ui.selectable_value(&mut page, tab, label);
                #[cfg(test)]
                if docked {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new(("test-animation-page", label)), button.rect));
                }
                #[cfg(not(test))]
                let _ = button;
            }
        });
        ctx.data_mut(|d| d.insert_temp(page_id, page));
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(("character-controls", page as u8))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.character_page(ui, page, docked);
            });
    }

    fn character_page(&mut self, ui: &mut egui::Ui, page: RigPage, docked: bool) {
        let ctx = ui.ctx().clone();
        if page == RigPage::Motion {
            self.animation_motion_library(ui);
            return;
        }
        if page == RigPage::Clips {
            self.animation_sequence_clips(ui);
            return;
        }
        if page == RigPage::Body && docked {
            let mut fk = self.gizmo.fk_enabled;
            if ui.checkbox(&mut fk, "FK Bone Gizmos").changed() {
                self.gizmo.fk_user_choice = Some(fk);
                self.update_auto_rig_gizmos();
            }
            let mut ik = !self.gizmo.ik_hidden;
            if ui.checkbox(&mut ik, "IK Targets & Poles").changed() {
                self.gizmo.ik_hidden = !ik;
            }
        }
        let Some(actor) = self.selected_actor else { ui.weak("Select a rigged character."); return; };
        let item = &self.project.actors[actor];
        let Some(rig) = self.project.assets[item.asset].mesh.rig.clone() else {
            ui.weak("Select a rigged GLB or VRM character.");
            return;
        };
        let frame = self.transport.frame();
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Label::new(RichText::new(&item.name).strong()).wrap());
            ui.weak(format!("Frame {frame:04}"));
        });
        ui.weak("Sliders key the current frame over the underlying clip.");
        let mut changed = None;
        let mut batch = None;
        let mut smooth_face = item.smooth_face;
        let mut spring_bones = item.spring_bones;
        let mut spring_changed = false;

        let mut import = false;
        let face_id = ui.id().with("face-page");
        let mut face = ctx.data(|d| d.get_temp::<FacePage>(face_id)).unwrap_or_default();
        if page == RigPage::Body && rig.spring_link_count() > 0 {
            spring_changed = ui.checkbox(&mut spring_bones, "Spring Bones").changed();
        }
        if page == RigPage::Body { ui.group(|ui| {
            let available: Vec<_> = Body::ALL.into_iter().filter(|&j| rig.body_pose.supports(j)).collect();
            ui.small(format!("{} pose controls mapped on this avatar", available.len()));
            ui.weak("Bone rotations layer over the clip. Hand and foot IK take priority when active.");
            let search_id = ui.id().with("body-bone-search");
            let choice_id = ui.id().with(("body-bone-choice", actor, item.asset));
            let mut search = ctx.data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut search).hint_text("Find a bone: spine, hand, index…").desired_width(ui.available_width()));
            ctx.data_mut(|d| d.insert_temp(search_id, search.clone()));
            let q = search.to_lowercase();
            let visible: Vec<_> = available.into_iter().filter(|j| {
                j.label().to_lowercase().contains(&q) || j.role().to_lowercase().contains(&q)
            }).collect();
            let previous = ctx.data(|d| d.get_temp::<Body>(choice_id));
            let marker = self.animation_workspace.joint
                .filter(|&(selected, _)| selected == actor)
                .and_then(|(_, node)| rig.body_pose.skeleton.iter().find(|j| j.node == node))
                .and_then(|j| j.role.as_deref())
                .and_then(|role| previous.filter(|p| p.role() == role).or_else(|| Body::from_role(role)));
            let mut joint = marker.or(previous).filter(|j| visible.contains(j))
                .or_else(|| visible.first().copied());
            let mut picked = false;
            egui::ComboBox::from_id_salt("rig-bone-select")
                .selected_text(joint.map_or("No matching bone", Body::label))
                .show_ui(ui, |ui| {
                    for j in visible { picked |= ui.selectable_value(&mut joint, Some(j), j.label()).clicked(); }
                });
            if let Some(joint) = joint {
                if picked {
                    if let Some(matched) = rig.body_pose.skeleton.iter().find(|j| j.role.as_deref() == Some(joint.role())) {
                        self.animation_workspace.joint = Some((actor, matched.node));
                    }
                }
                ctx.data_mut(|d| d.insert_temp(choice_id, joint));
                ui.push_id(joint, |ui| {
                ui.strong(joint.label());
                let mut value = body_pose::sample(&item.body_pose_keys, joint, frame as f32);
                for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                    let response = ui.add(egui::Slider::new(&mut value[i], -joint.limit()..=joint.limit())
                        .text(axis).max_decimals(2));
                    clear_pose_gesture(&response, actor, frame);
                    if response.changed() {
                        changed = Some((PoseValue::Body { joint, value: Some(value.to_array()) }, response));
                    }
                }
                ui.horizontal(|ui| {
                    let zero = ui.button("Key Neutral");
                    if zero.clicked() {
                        changed = Some((PoseValue::Body { joint, value: Some([0.; 3]) }, zero));
                    }
                    let keyed = item.body_pose_keys.get(&joint).is_some_and(|keys| keys.contains_key(&frame));
                    let remove = ui.add_enabled(keyed, egui::Button::new("Remove Key"));
                    if remove.clicked() {
                        changed = Some((PoseValue::Body { joint, value: None }, remove));
                    }
                });
                });
            } else { ui.weak("No supported joint matches this filter."); }
        }); }
        if page == RigPage::Face {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut face, FacePage::Expressions, "Expressions");
                ui.selectable_value(&mut face, FacePage::BlendShapes, "Blend Shapes");
            });
            ctx.data_mut(|d| d.insert_temp(face_id, face));
        }
        if page == RigPage::Face && face == FacePage::Expressions { ui.group(|ui| {
            ui.checkbox(&mut smooth_face, "Smooth expressions")
                .on_hover_text("Ease expression keys and honor VRM blink blending.");
            use Face::*;
            let emotions = [Happy, Angry, Sad, Relaxed, Surprised];
            ui.horizontal_wrapped(|ui| {
                for preset in std::iter::once(None).chain(emotions.map(Some)) {
                    let name = preset.map_or("Neutral", Face::label);
                    let enabled = preset.is_none_or(|f| rig.supports_face(f))
                        && emotions.iter().any(|&f| rig.supports_face(f));
                    if ui.add_enabled(enabled, egui::Button::new(name))
                        .on_hover_text("Key expression weights without changing blink or eye motion").clicked() {
                        batch = Some((emotions.into_iter().filter(|&shape| rig.supports_face(shape))
                            .map(|shape| PoseValue::Expression { shape, value: Some(if Some(shape) == preset { 1. } else { 0. }) })
                            .collect::<Vec<_>>(), None));
                    }
                }
            });
            if !Face::ALL.into_iter().any(|shape| rig.supports_face(shape)) {
                ui.weak("This model has no supported expression presets. Check Raw Blend Shapes.");
            }
            for shape in Face::ALL.into_iter().filter(|&f| rig.supports_face(f)) {
                let mut v = item.face_keys.get(&shape).map_or(0., |k|
                    mouth::face_value(k, frame as f32, item.smooth_face));
                let response = ui.add(egui::Slider::new(&mut v, 0. ..=1.).text(shape.label()).max_decimals(2));
                    clear_pose_gesture(&response, actor, frame);
                #[cfg(test)]
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-vrm-expression", shape.slot())), response.rect));
                if response.changed() {
                    changed = Some((PoseValue::Expression { shape, value: Some(v) }, response));
                }
            }
        }); }
        if page == RigPage::Eyes { ui.group(|ui| {
            if !Joint::ALL.into_iter().any(|joint| rig.face_bones.range(joint).is_some()) {
                ui.weak("This avatar has no mapped eye or jaw rotations.");
            }
            for joint in Joint::ALL {
                let Some(range) = rig.face_bones.range(joint) else { continue; };
                let mut v = item.face_bone_keys.get(&joint).map_or(0., |k| mouth::face_value(k, frame as f32, true));
                let response = ui.add(egui::Slider::new(&mut v, range).text(joint.label()).max_decimals(2));
                    clear_pose_gesture(&response, actor, frame);
                if response.changed() {
                    changed = Some((PoseValue::EyeJaw { joint, value: Some(v) }, response));
                }
            }
        }); }
        if page == RigPage::Face && face == FacePage::BlendShapes {
            ui.group(|ui| {
                if rig.raw_names.is_empty() { ui.weak("This avatar exposes no extra raw blend shapes."); }
                let search_id = ui.id().with("shape-search");
                let mut search = ctx.data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
                ui.add(egui::TextEdit::singleline(&mut search).hint_text("Find a blend shape").desired_width(ui.available_width()));
                ctx.data_mut(|d| d.insert_temp(search_id, search.clone()));
                let query = search.to_lowercase();
                let mut visible = 0;

                for (slot, shape) in rig.raw_names.iter().enumerate() {
                    if rig.raw_names.iter().filter(|name| *name == shape).take(2).count() != 1 { continue; }
                    if !shape.to_lowercase().contains(&query) { continue; }
                    visible += 1;
                    let mut v = item.raw_morph_keys.get(&slot).map_or(0., |k| mouth::sample_raw(k, frame as f32));
                    let response = ui.add(egui::Slider::new(&mut v, 0. ..=1.).text(shape).max_decimals(2));
                    clear_pose_gesture(&response, actor, frame);
                    if response.changed() {
                        changed = Some((PoseValue::BlendShape { shape: shape.clone(), value: Some(v) }, response));
                    }
                }
                if visible == 0 && !rig.raw_names.is_empty() { ui.weak("No uniquely named shapes match."); }
            });
        }
        if page == RigPage::Hands {
            let side_id = ui.id().with("hand-side");
            let mut right = ctx.data(|d| d.get_temp::<bool>(side_id)).unwrap_or(false);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut right, false, "Left Hand");
                ui.selectable_value(&mut right, true, "Right Hand");
            });
            ctx.data_mut(|d| d.insert_temp(side_id, right));
            ui.push_id(right, |ui| {
                type CachedAxes = (std::sync::Weak<crate::rig::Rig>, CurlAxes);
                let axis_id = ui.id().with("hand-curl-axes");
                let weak = std::sync::Arc::downgrade(&rig);
                let axes = ctx.data(|d| d.get_temp::<CachedAxes>(axis_id))
                    .filter(|(cached, _)| cached.ptr_eq(&weak)).map(|(_, axes)| axes)
                    .unwrap_or_else(|| {
                        let axes = hand_curl_axes(&rig, right);
                        ctx.data_mut(|d| d.insert_temp(axis_id, (weak, axes)));
                        axes
                    });
                let available = axes.map(|digit| digit.into_iter().any(|axis| axis.is_some()));
                if !available.into_iter().any(|v| v) {
                    ui.weak("No editable finger chains or usable palm orientation on this hand.");
                } else {
                    ui.weak("Curl offsets layer over the clip. Open applies zero extra curl.");
                    ui.horizontal_wrapped(|ui| {
                        for (label, curls, must_map) in [
                            ("Open", [0.; 5], None),
                            ("Relaxed", [0.15, 0.18, 0.28, 0.33, 0.40], None),
                            ("Fist", [0.72, 1., 1., 1., 1.], None),
                            ("Point", [0.62, 0., 0.92, 0.97, 1.], Some(1_usize)),
                            ("Peace", [0.64, 0., 0., 0.95, 1.], Some(2_usize)),
                        ] {
                            let enabled = must_map.is_none_or(|i| available[1] && available[i]);
                            let preset = ui.add_enabled(enabled, egui::Button::new(label));
                            #[cfg(test)]
                            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-animation-hand-preset", label)), preset.rect));
                            if preset.clicked() {
                                batch = Some((hand_keys(&item.body_pose_keys, right, &axes, frame, curls.map(Some)), None));
                            }
                        }
                    });
                }
                for (digit, label) in DIGITS.into_iter().enumerate() {
                    let mut curl = hand_curl_value(&item.body_pose_keys, right, digit, &axes, frame);
                    let response = ui.add_enabled(available[digit], egui::Slider::new(&mut curl, 0. ..=1.).text(label).max_decimals(2));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("test-vrm-finger", right, digit)), response.rect));
                    clear_pose_gesture(&response, actor, frame);
                    if response.changed() {
                        let mut values = [None; 5];
                        values[digit] = Some(curl);
                        batch = Some((hand_keys(&item.body_pose_keys, right, &axes, frame, values), Some(response)));
                    }
                }
            });
        }
        ui.separator();
        #[cfg(target_os = "windows")]
        { import = ui.button("Import Pose Keys (JSON)…").clicked(); }
        if spring_changed {
            let before = self.history_snapshot();
            self.project.actors[actor].spring_bones = spring_bones;
            self.dirty = true;
            self.record_edit("Spring Bones", before);
        }
        if smooth_face != self.project.actors[actor].smooth_face {
            let before = self.history_snapshot();
            self.project.actors[actor].smooth_face = smooth_face;
            self.transport.pause();
            self.dirty = true;
            self.record_edit("Smooth Expressions", before);
        }
        if let Some((value, response)) = changed {
            batch = Some((vec![value], Some(response)));
        }
        if let Some((values, response)) = batch {
            let keys: Vec<_> = values.into_iter().map(|value| PoseKey { frame, value }).collect();
            if let Some(response) = response {
            let gesture = response.id.with((actor, frame, "pose-drag"));
            let merge = response.dragged() && !response.drag_started()
                && ctx.data(|d| d.get_temp::<bool>(gesture)).unwrap_or(false);
            match self.apply_pose_keys(actor, &keys, merge) {
                Ok(n) => {
                    ctx.data_mut(|d| d.insert_temp(gesture, response.dragged() && (merge || n > 0)));
                }
                Err(err) => self.status = (false, format!("{err:#}")),
            }
            } else if let Err(err) = self.apply_pose_keys(actor, &keys, false) {
                self.status = (false, format!("{err:#}"));
            }
        }
        if page == RigPage::Eyes {
            ui.collapsing("Eye Behavior", |ui| self.eye_motion_menu(ui, actor, frame));
        }
        if page == RigPage::Hands {
            ui.collapsing("Hand IK", |ui| {
                ui.menu_button("Left Hand", |ui| self.hand_target_menu(ui, actor, frame, false));
                ui.menu_button("Right Hand", |ui| self.hand_target_menu(ui, actor, frame, true));
            });
        }
        if page == RigPage::Body {
            ui.collapsing("Foot IK", |ui| {
                use crate::pose_ik::Foot;
                ui.menu_button("Left Foot", |ui| self.foot_target_menu(ui, actor, frame, Foot::Left));
                ui.menu_button("Right Foot", |ui| self.foot_target_menu(ui, actor, frame, Foot::Right));
            });
        }
        if page == RigPage::Library {
            if docked { self.pose_library_menu(ui, actor); }
            else { ui.menu_button("Browse poses", |ui| self.pose_library_menu(ui, actor)); }
        }
        #[cfg(target_os = "windows")]
        if import {
            if let Some(path) = rfd::FileDialog::new().set_title("Import Rust3D pose keys")
                .add_filter("Pose-key JSON", &["json"]).pick_file() {
                self.status = match self.apply_pose_key_file(actor, &path) {
                    Ok(n) => (true, format!("Applied {n} pose keys")),
                    Err(err) => (false, format!("Pose import failed: {err:#}")),
                };
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let id = ui.id().with("pose-key-path");
            let mut path = ctx.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            ui.text_edit_singleline(&mut path).on_hover_text("Local pose-key JSON path");
            ctx.data_mut(|d| d.insert_temp(id, path.clone()));
            if ui.button("Import Pose Keys (JSON)").clicked() && !path.trim().is_empty() {
                self.status = match self.apply_pose_key_file(actor, std::path::Path::new(path.trim())) {
                    Ok(n) => (true, format!("Applied {n} pose keys")),
                    Err(err) => (false, format!("Pose import failed: {err:#}")),
                };
            }
            let _ = &mut import;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "native GPU, a mapped VRM and an installed multi-take motion pack"]
    fn animation_dock_adds_pack_take_and_keys_the_same_avatar() -> anyhow::Result<()> {
        use anyhow::Context as _;
        let pack = std::path::PathBuf::from(std::env::var_os("R3D_ANIMATION_TEST_PACK").context("motion pack")?);
        let avatar = std::env::var_os("R3D_RIG_TEST_VRM").context("mapped avatar")?;
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        let asset = project.import(std::path::Path::new(&avatar))?;
        let actor = project.place(asset)?;
        let other = project.place(asset)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        let ctx = egui::Context::default();
        theme(&ctx);
        app.modes.active = crate::editor::modes::EditorMode::Animation;
        app.select_actor(actor);
        app.transport.seek(15);
        let size = [1280, 840];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let draw = |app: &mut Editor, events| {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32))),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(output.textures_delta);
            output.shapes
        };
        let click = |app: &mut Editor, id: egui::Id| -> anyhow::Result<()> {
            draw(app, vec![]);
            draw(app, vec![]);
            let rect: Rect = ctx.data(|d| d.get_temp(id)).with_context(|| format!("missing UI control: {id:?}"))?;
            let pos = rect.center();
            for pressed in [true, false] {
                draw(app, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE },
                ]);
            }
            draw(app, vec![]);
            Ok(())
        };
        // Search the installed designation without depending on the user's pack ordering.
        let mut ctx_ready = false;
        for _ in 0..3 {
            draw(&mut app, vec![]);
            if ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("test-animation-motion-file", &pack)))).is_some() {
                ctx_ready = true;
            }
        }
        anyhow::ensure!(ctx_ready, "test pack did not appear in Installed Packs");
        // Use a large UI for the real sidebar and select the test pack near the top
        // by supplying this pack's containing folder as the test library.
        click(&mut app, egui::Id::new(("test-animation-motion-file", &pack)))?;
        assert_eq!(app.project.assets.len(), 2, "click imports a multi-take pack");
        assert!(app.project.actors[actor].animation_sections.is_empty());
        click(&mut app, egui::Id::new(("test-animation-project-take", 1_usize, 0_usize)))?;
        let section = app.project.actors[actor].animation_sections[0];
        assert_eq!(section.start(), 15);
        assert!(app.project.actors[other].animation_sections.is_empty());
        for page in ["Bones", "Expressions", "Eyes & Gaze", "Pose Library", "Hands"] {
            click(&mut app, egui::Id::new(("test-animation-page", page)))?;
        }
        click(&mut app, egui::Id::new(("test-animation-hand-preset", "Fist")))?;
        assert!(app.project.actors[actor].body_pose_keys.iter().any(|(joint, keys)|
            joint.role().starts_with("leftIndex") && keys.contains_key(&15)));
        assert!(app.project.actors[other].body_pose_keys.is_empty());
        if let Some(file) = std::env::var_os("R3D_ANIMATION_QA_CAPTURE") {
            let shapes = draw(&mut app, vec![]);
            crate::editor::tests::snapshot(&gpu, &ctx, shapes, textures.borrow().clone(), size, file)?;
        }
        click(&mut app, egui::Id::new(("test-animation-page", "Sequence Clips")))?;
        app.transport.seek(20);
        click(&mut app, egui::Id::new(("test-sequence-clip-edit", "Trim left")))?;
        assert_eq!(app.project.actors[actor].animation_sections[0].start(), 20);
        assert!(app.project.actors[actor].animation_sections[0].playback.phase_frames > 0);
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert_eq!(app.project.actors[actor].animation_sections, [section]);
        click(&mut app, egui::Id::new(("test-sequence-clip-edit", "Delete clip")))?;
        assert!(app.project.actors[actor].animation_sections.is_empty());
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert_eq!(app.project.actors[actor].animation_sections, [section]);
        assert!(app.save());
        let reopened = Project::open_existing(dir.path())?;
        assert_eq!(reopened.actors[actor].animation_sections, [section]);
        assert!(!reopened.actors[actor].body_pose_keys.is_empty());
        Ok(())
    }

    #[test]
    fn hand_presets_key_only_selected_side_and_curl_preserves_swing() {
        let axes = [[Some(Vec3::Z); 3]; 5];
        let keys = body_pose::Keys::from([(
            Body::RightIndexProximal,
            [(12, Vec3::new(30., -11., 20.))].into(),
        )]);
        let authored = hand_keys(&keys, true, &axes, 12, [None, Some(0.64), None, None, None]);
        assert_eq!(authored.len(), 3);
        let mut saved = keys.clone();
        for key in authored {
            let PoseValue::Body {
                joint,
                value: Some(value),
            } = key
            else {
                panic!("not a body key");
            };
            assert!(joint.role().starts_with("rightIndex"));
            set(&mut saved, joint, 12, Some(Vec3::from_array(value)));
        }
        assert!((hand_curl_value(&saved, true, 1, &axes, 12) - 0.64).abs() < 1e-5);
        assert_eq!(hand_curl_value(&saved, false, 1, &axes, 12), 0.);
        let swing = |keys| {
            let q = rotation(body_pose::sample(keys, Body::RightIndexProximal, 12.));
            q * curl_twist(q, Vec3::Z).inverse()
        };
        assert!(swing(&keys).dot(swing(&saved)).abs() > 0.99999);
    }

    #[test]
    fn pose_key_json_uses_known_channels() {
        let input = r#"{"version":1,"keys":[{"frame":12,"value":{"channel":"body","joint":"Head","value":[0,15,-3]}}]}"#;
        let file: PoseKeyFile = serde_json::from_str(input).unwrap();
        assert_eq!(file.version, 1);
        assert!(matches!(
            file.keys[0].value,
            PoseValue::Body {
                joint: Body::Head,
                ..
            }
        ));
        assert!(serde_json::from_str::<PoseKeyFile>(&input.replace("Head", "Unmapped")).is_err());
        assert!(
            serde_json::from_str::<PoseKeyFile>(&input.replace("\"joint\"", "\"unknown\""))
                .is_err()
        );
    }

    #[test]
    #[ignore = "native GPU: live pose panel sliders, rig evaluation and JSON round trip"]
    fn vrm_panel_slider_and_typed_keys_share_saved_expression_tracks() -> anyhow::Result<()> {
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("blink.vrm");
        crate::mouth::test_blink_avatar(&path)?;
        let mut project = Project::open(dir.path())?;
        let asset = project.import(&path)?;
        let actor = project.place(asset)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.select_actor(actor);
        app.transport.seek(12);
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(PANEL_OPEN), true));
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(780., 540.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.vrm_pose_panel(ctx),
            );
        };
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let rect: Rect = ctx
            .data(|d| d.get_temp(egui::Id::new(("test-vrm-expression", Face::Happy.slot()))))
            .unwrap();
        let pos = egui::pos2(rect.left() + 60., rect.center().y);
        for pressed in [true, false] {
            draw(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let weight = app.project.actors[actor].face_keys[&Face::Happy][&12];
        assert!(weight > 0.1 && weight < 0.9, "actual slider key {weight}");
        app.refresh_rig_poses(Some(actor));
        let sample = app.posed_meshes[&actor].sample;
        assert_eq!(sample.face[Face::Happy.slot()], weight);
        let rig = app.project.assets[asset].mesh.rig.as_ref().unwrap();
        let mut neutral = sample;
        neutral.face[Face::Happy.slot()] = 0.;
        let neutral = rig.skin_sample(neutral).unwrap();
        let posed = rig.skin_sample(sample).unwrap();
        assert!(posed
            .iter()
            .zip(neutral)
            .any(|(a, b)| a.position != b.position));

        let path = dir.path().join("keys.json");
        std::fs::write(
            &path,
            r#"{"version":1,"keys":[{"frame":24,"value":{"channel":"expression","shape":"Happy","value":0.9}}]}"#,
        )?;
        assert_eq!(app.apply_pose_key_file(actor, &path)?, 1);
        let bad = [
            PoseKey {
                frame: 30,
                value: PoseValue::Expression {
                    shape: Face::Happy,
                    value: Some(0.),
                },
            },
            PoseKey {
                frame: u32::MAX,
                value: PoseValue::Expression {
                    shape: Face::Happy,
                    value: Some(1.),
                },
            },
        ];
        assert!(app.apply_pose_keys(actor, &bad, false).is_err());
        assert!(!app.project.actors[actor].face_keys[&Face::Happy].contains_key(&30));
        assert!(app.save());
        let project = Project::open_existing(dir.path())?;
        assert_eq!(project.actors[actor].face_keys[&Face::Happy][&12], weight);
        assert_eq!(project.actors[actor].face_keys[&Face::Happy][&24], 0.9);
        Ok(())
    }
}

#[test]
#[ignore = "requires a native GPU and real R3D_RIG_TEST_VRM avatar"]
fn real_vrm_humanoid_rotations_and_face_survive_reopen() -> anyhow::Result<()> {
    use anyhow::Context;
    let path = std::env::var_os("R3D_RIG_TEST_VRM").context("real VRM fixture")?;
    let state =
        crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let dir = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(dir.path())?;
    let asset = project.import(std::path::Path::new(&path))?;
    let actor = project.place(asset)?;
    let mut app = Editor::from_project(crate::viewport::Viewport::new(&state), project)?;
    let rig = app.project.assets[asset]
        .mesh
        .rig
        .clone()
        .context("humanoid rig")?;
    let total = Body::ALL
        .into_iter()
        .filter(|&joint| rig.body_pose.supports(joint))
        .count();
    eprintln!("{total} mapped pose controls on real VRM");
    assert!(total >= 49);
    let values = r#"{"version":1,"keys":[
        {"frame":24,"value":{"channel":"body","joint":"Spine","value":[5,9,0]}},
        {"frame":24,"value":{"channel":"body","joint":"LeftUpperArm","value":[-10,15,-32]}},
        {"frame":24,"value":{"channel":"body","joint":"RightLowerLeg","value":[53,0,0]}},
        {"frame":24,"value":{"channel":"body","joint":"LeftIndexIntermediate","value":[0,0,-51]}},
        {"frame":24,"value":{"channel":"expression","shape":"Happy","value":0.62}}
    ]}"#;
    let keys: PoseKeyFile = serde_json::from_str(values)?;
    let reference = rig
        .skin_sample(app.project.actors[actor].rig_sample(&rig, 0., 24))
        .context("rest skin")?;
    assert_eq!(app.apply_pose_keys(actor, &keys.keys, false)?, 5);
    let sample = app.project.actors[actor].rig_sample(&rig, 24., 24);
    let pose = rig.skin_sample(sample).context("edited skin")?;
    assert!(
        reference
            .iter()
            .zip(&pose)
            .filter(|(a, b)| Vec3::from(a.position).distance(Vec3::from(b.position)) > 0.02)
            .count()
            > 300
    );
    for right in [false, true] {
        let axes = hand_curl_axes(&rig, right);
        assert!(
            axes.iter().all(|digit| digit.iter().any(Option::is_some)),
            "mapped rest geometry for all five digits"
        );
        let authored = hand_keys(
            &app.project.actors[actor].body_pose_keys,
            right,
            &axes,
            48,
            [Some(0.83); 5],
        );
        let keys: Vec<_> = authored
            .into_iter()
            .map(|value| PoseKey { frame: 48, value })
            .collect();
        assert!(app.apply_pose_keys(actor, &keys, false)? >= 10);
        let tracks = &app.project.actors[actor].body_pose_keys;
        assert!((hand_curl_value(tracks, right, 1, &axes, 48) - 0.83).abs() < 1e-4);
        let index = HANDS[usize::from(right)][1];
        let node = |joint: Body| {
            rig.body_pose
                .skeleton
                .iter()
                .find(|j| j.role.as_deref() == Some(joint.role()))
                .unwrap()
                .node
        };
        let active_pose = app.project.actors[actor].rig_sample(&rig, 48., 24);
        let before_pos = rig
            .joint_position(crate::rig::Sample::default(), node(index[2]))
            .unwrap();
        let after_pos = rig.joint_position(active_pose, node(index[2])).unwrap();
        assert!(
            after_pos.distance(before_pos) > 0.005,
            "distal joint moves when finger curls"
        );
    }
    let expected = [24., 48.].map(|frame| app.project.actors[actor].rig_sample(&rig, frame, 24));
    assert!(app.save());
    let project = crate::project::Project::open_existing(dir.path())?;
    let rig = project.assets[asset]
        .mesh
        .rig
        .as_ref()
        .context("reopened rig")?;
    let reopened = [24., 48.].map(|frame| project.actors[actor].rig_sample(rig, frame, 24));
    assert_eq!(reopened, expected);
    let app = Editor::from_project(crate::viewport::Viewport::new(&state), project)?;
    let ctx = egui::Context::default();
    app.open_character_rig(&ctx);
    assert!(ctx
        .data(|d| d.get_temp::<bool>(egui::Id::new(PANEL_OPEN)))
        .unwrap_or(false));
    Ok(())
}
