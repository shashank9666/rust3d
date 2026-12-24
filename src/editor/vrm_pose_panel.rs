//! Shared typed edit path for the live slider panel and local pose-key files.
use super::*;
use crate::{mouth::{self, Face}, rig::{body_pose::{self, Channel as Body}, face_bones::Channel as Joint}};
use std::{collections::BTreeMap, io::Read};

const PANEL_OPEN: &str = "vrm-pose-panel-open";
const LIMIT: usize = 2048;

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
    Body { joint: Body, #[serde(deserialize_with = "required_nullable")] value: Option<[f32; 3]> },
    Expression { shape: Face, #[serde(deserialize_with = "required_nullable")] value: Option<f32> },
    EyeJaw { joint: Joint, #[serde(deserialize_with = "required_nullable")] value: Option<f32> },
    BlendShape { shape: String, #[serde(deserialize_with = "required_nullable")] value: Option<f32> },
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
        if track.is_empty() { tracks.remove(&key); }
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
    fn apply_pose_key_file(&mut self, actor: usize, path: &std::path::Path) -> anyhow::Result<usize> {
        let file = std::fs::File::open(path)?;
        anyhow::ensure!(file.metadata()?.is_file(), "Choose a regular JSON file.");
        let mut json = Vec::new();
        const MAX_BYTES: u64 = 1024 * 1024;
        file.take(MAX_BYTES + 1).read_to_end(&mut json)?;
        anyhow::ensure!(json.len() <= MAX_BYTES as usize, "Pose-key file exceeds 1 MiB.");
        let pose: PoseKeyFile = serde_json::from_slice(&json)?;
        anyhow::ensure!(pose.version == 1, "Unsupported pose-key version.");
        self.apply_pose_keys(actor, &pose.keys, false)
    }

    fn apply_pose_keys(&mut self, actor: usize, keys: &[PoseKey], merge: bool) -> anyhow::Result<usize> {
        anyhow::ensure!(!keys.is_empty() && keys.len() <= LIMIT, "Choose 1 to {LIMIT} pose keys.");
        let mut draft = self.project.actors.get(actor).cloned()
            .ok_or_else(|| anyhow::anyhow!("Select a rigged actor."))?;
        let rig = self.project.assets[draft.asset].mesh.rig.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Select a rigged actor."))?;
        let mut changed = 0;
        for &PoseKey { frame, ref value } in keys {
            anyhow::ensure!(frame <= self.project.sequence.last_frame(), "Frame {frame} is outside the timeline.");
            let changed_key = match *value {
                PoseValue::Body { joint, value } => {
                    anyhow::ensure!(rig.body_pose.supports(joint), "Unsupported body control: {}", joint.label());
                    let value = value.map(Vec3::from_array);
                    anyhow::ensure!(value.is_none_or(|v| joint.valid(v)), "Invalid body offset.");
                    set(&mut draft.body_pose_keys, joint, frame, value)
                }
                PoseValue::Expression { shape, value } => {
                    anyhow::ensure!(rig.supports_face(shape), "Unsupported expression: {}", shape.label());
                    anyhow::ensure!(value.is_none_or(|v| (0. ..=1.).contains(&v)), "Expression weight must be 0–1.");
                    set(&mut draft.face_keys, shape, frame, value)
                }
                PoseValue::EyeJaw { joint, value } => {
                    let range = rig.face_bones.range(joint)
                        .ok_or_else(|| anyhow::anyhow!("Unsupported eye/jaw control: {}", joint.label()))?;
                    anyhow::ensure!(value.is_none_or(|v| range.contains(&v)), "Angle outside joint range.");
                    set(&mut draft.face_bone_keys, joint, frame, value)
                }
                PoseValue::BlendShape { ref shape, value } => {
                    let mut slots = rig.raw_names.iter().enumerate().filter(|(_, name)| *name == shape);
                    let (slot, _) = slots.next().ok_or_else(|| anyhow::anyhow!("Unknown raw shape: {shape}"))?;
                    anyhow::ensure!(slots.next().is_none(), "Ambiguous raw shape: {shape}");
                    anyhow::ensure!(value.is_none_or(|v| (0. ..=1.).contains(&v)), "Shape weight must be 0–1.");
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
        let toggle = ui.selectable_label(open, "Pose Editor")
            .on_hover_text("Edit additive body, eye, and expression sliders");
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-vrm-pose-toggle"), toggle.rect));
        if toggle.clicked() { ui.ctx().data_mut(|data| data.insert_temp(id, !open)); }
    }

    pub(in crate::editor) fn open_character_rig(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(PANEL_OPEN), true));
    }

    pub(in crate::editor) fn vrm_pose_panel(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new(PANEL_OPEN);
        let mut open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if !open { return; }
        egui::Window::new("Character Rig & Face")
            .default_width(378.)
            .open(&mut open)
            .show(ctx, |ui| {
                let Some(actor) = self.selected_actor else { ui.weak("Select a rigged character."); return; };
                let item = &self.project.actors[actor];
                let Some(rig) = self.project.assets[item.asset].mesh.rig.clone() else {
                    ui.weak("Select a rigged GLB or VRM character.");
                    return;
                };
                let frame = self.transport.frame();
                ui.label(format!("{} · Frame {frame:04}", item.name));
                ui.weak("Sliders key the current frame over the underlying clip.");
                let mut changed = None;
                let mut smooth_face = item.smooth_face;
                ui.checkbox(&mut smooth_face, "Smooth expressions")
                    .on_hover_text("Ease expression keys and honor VRM blink blending.");
                let mut import = false;
                egui::ScrollArea::vertical().max_height(460.).show(ui, |ui| {
                    ui.collapsing("Body & Finger Rig", |ui| {
                        let available: Vec<_> = Body::ALL.into_iter().filter(|&j| rig.body_pose.supports(j)).collect();
                        ui.small(format!("{} pose controls mapped on this avatar", available.len()));
                        ui.weak("Bone rotations layer over the clip. Hand and foot IK take priority when active.");
                        let search_id = ui.id().with("body-bone-search");
                        let choice_id = ui.id().with(("body-bone-choice", actor, item.asset));
                        let mut search = ctx.data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
                        ui.add(egui::TextEdit::singleline(&mut search).hint_text("Find a bone: spine, hand, index…"));
                        ctx.data_mut(|d| d.insert_temp(search_id, search.clone()));
                        let q = search.to_lowercase();
                        let visible: Vec<_> = available.into_iter().filter(|j| {
                            j.label().to_lowercase().contains(&q) || j.role().to_lowercase().contains(&q)
                        }).collect();
                        let mut joint = ctx.data(|d| d.get_temp::<Body>(choice_id))
                            .filter(|j| visible.contains(j)).or_else(|| visible.first().copied());
                        egui::ComboBox::from_id_salt("rig-bone-select")
                            .selected_text(joint.map_or("No matching bone", Body::label))
                            .show_ui(ui, |ui| {
                                for j in visible { ui.selectable_value(&mut joint, Some(j), j.label()); }
                            });
                        if let Some(joint) = joint {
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
                    });
                    egui::CollapsingHeader::new("Facial Expressions").default_open(true).show(ui, |ui| {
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
                    });
                    ui.collapsing("Eyes and Jaw", |ui| {
                        for joint in Joint::ALL {
                            let Some(range) = rig.face_bones.range(joint) else { continue; };
                            let mut v = item.face_bone_keys.get(&joint).map_or(0., |k| mouth::face_value(k, frame as f32, true));
                            let response = ui.add(egui::Slider::new(&mut v, range).text(joint.label()).max_decimals(2));
                                clear_pose_gesture(&response, actor, frame);
                            if response.changed() {
                                changed = Some((PoseValue::EyeJaw { joint, value: Some(v) }, response));
                            }
                        }
                    });
                    if !rig.raw_names.is_empty() {
                        ui.collapsing("Raw Blend Shapes", |ui| {
                            for (slot, shape) in rig.raw_names.iter().enumerate() {
                                if rig.raw_names.iter().filter(|name| *name == shape).take(2).count() != 1 { continue; }
                                let mut v = item.raw_morph_keys.get(&slot).map_or(0., |k| mouth::sample_raw(k, frame as f32));
                                let response = ui.add(egui::Slider::new(&mut v, 0. ..=1.).text(shape).max_decimals(2));
                                clear_pose_gesture(&response, actor, frame);
                                if response.changed() {
                                    changed = Some((PoseValue::BlendShape { shape: shape.clone(), value: Some(v) }, response));
                                }
                            }
                        });
                    }
                    ui.separator();
                    #[cfg(target_os = "windows")]
                    { import = ui.button("Import Pose Keys (JSON)…").clicked(); }
                });
                if smooth_face != self.project.actors[actor].smooth_face {
                    let before = self.history_snapshot();
                    self.project.actors[actor].smooth_face = smooth_face;
                    self.transport.pause();
                    self.dirty = true;
                    self.record_edit("Smooth Expressions", before);
                }
                if let Some((value, response)) = changed {
                    let gesture = response.id.with((actor, frame, "pose-drag"));
                    let merge = response.dragged() && !response.drag_started()
                        && ctx.data(|d| d.get_temp::<bool>(gesture)).unwrap_or(false);
                    match self.apply_pose_keys(actor, &[PoseKey { frame, value }], merge) {
                        Ok(n) => {
                            ctx.data_mut(|d| d.insert_temp(gesture, response.dragged() && (merge || n > 0)));
                        }
                        Err(err) => self.status = (false, format!("{err:#}")),
                    }
                }
                ui.collapsing("Eye Behavior", |ui| self.eye_motion_menu(ui, actor, frame));
                ui.collapsing("Hand and Foot IK", |ui| {
                    ui.menu_button("Left Hand", |ui| self.hand_target_menu(ui, actor, frame, false));
                    ui.menu_button("Right Hand", |ui| self.hand_target_menu(ui, actor, frame, true));
                    use crate::pose_ik::Foot;
                    ui.menu_button("Left Foot", |ui| self.foot_target_menu(ui, actor, frame, Foot::Left));
                    ui.menu_button("Right Foot", |ui| self.foot_target_menu(ui, actor, frame, Foot::Right));
                });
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
            });
        ctx.data_mut(|d| d.insert_temp(id, open));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_key_json_uses_known_channels() {
        let input = r#"{"version":1,"keys":[{"frame":12,"value":{"channel":"body","joint":"Head","value":[0,15,-3]}}]}"#;
        let file: PoseKeyFile = serde_json::from_str(input).unwrap();
        assert_eq!(file.version, 1);
        assert!(matches!(file.keys[0].value, PoseValue::Body { joint: Body::Head, .. }));
        assert!(serde_json::from_str::<PoseKeyFile>(&input.replace("Head", "Unmapped")).is_err());
        assert!(serde_json::from_str::<PoseKeyFile>(&input.replace("\"joint\"", "\"unknown\"")).is_err());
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
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(780., 540.))),
                events,
                ..Default::default()
            }, |ctx| app.vrm_pose_panel(ctx));
        };
        for _ in 0..3 { draw(&mut app, vec![]); }
        let rect: Rect = ctx.data(|d| d.get_temp(egui::Id::new(("test-vrm-expression", Face::Happy.slot())))).unwrap();
        let pos = egui::pos2(rect.left() + 60., rect.center().y);
        for pressed in [true, false] {
            draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
            }]);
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
        assert!(posed.iter().zip(neutral).any(|(a,b)| a.position != b.position));

        let path = dir.path().join("keys.json");
        std::fs::write(&path, r#"{"version":1,"keys":[{"frame":24,"value":{"channel":"expression","shape":"Happy","value":0.9}}]}"#)?;
        assert_eq!(app.apply_pose_key_file(actor, &path)?, 1);
        let bad = [
            PoseKey { frame: 30, value: PoseValue::Expression { shape: Face::Happy, value: Some(0.) } },
            PoseKey { frame: u32::MAX, value: PoseValue::Expression { shape: Face::Happy, value: Some(1.) } },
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
    let path=std::env::var_os("R3D_RIG_TEST_VRM").context("real VRM fixture")?;
    let state=crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    let dir=tempfile::tempdir()?;
    let mut project=crate::project::Project::open(dir.path())?;
    let asset=project.import(std::path::Path::new(&path))?;
    let actor=project.place(asset)?;
    let mut app=Editor::from_project(crate::viewport::Viewport::new(&state),project)?;
    let rig=app.project.assets[asset].mesh.rig.clone().context("humanoid rig")?;
    let total=Body::ALL.into_iter().filter(|&joint| rig.body_pose.supports(joint)).count();
    eprintln!("{total} mapped pose controls on real VRM");
    assert!(total>=49);
    let values=r#"{"version":1,"keys":[
        {"frame":24,"value":{"channel":"body","joint":"Spine","value":[5,9,0]}},
        {"frame":24,"value":{"channel":"body","joint":"LeftUpperArm","value":[-10,15,-32]}},
        {"frame":24,"value":{"channel":"body","joint":"RightLowerLeg","value":[53,0,0]}},
        {"frame":24,"value":{"channel":"body","joint":"LeftIndexIntermediate","value":[0,0,-51]}},
        {"frame":24,"value":{"channel":"expression","shape":"Happy","value":0.62}}
    ]}"#;
    let keys:PoseKeyFile=serde_json::from_str(values)?;
    let reference=rig.skin_sample(app.project.actors[actor].rig_sample(&rig,0.,24)).context("rest skin")?;
    assert_eq!(app.apply_pose_keys(actor,&keys.keys,false)?,5);
    let sample=app.project.actors[actor].rig_sample(&rig,24.,24);
    let pose=rig.skin_sample(sample).context("edited skin")?;
    assert!(reference.iter().zip(&pose).filter(|(a,b)|Vec3::from(a.position).distance(Vec3::from(b.position))>0.02).count()>300);
    assert!(app.save());
    let project=crate::project::Project::open_existing(dir.path())?;
    let rig=project.assets[asset].mesh.rig.as_ref().context("reopened rig")?;
    let reopened=project.actors[actor].rig_sample(rig,24.,24);
    assert_eq!(reopened,sample);
    let app=Editor::from_project(crate::viewport::Viewport::new(&state),project)?;
    let ctx=egui::Context::default();
    app.open_character_rig(&ctx);
    assert!(ctx.data(|d|d.get_temp::<bool>(egui::Id::new(PANEL_OPEN))).unwrap_or(false));
    Ok(())
}
