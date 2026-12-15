//! Portable VRM mouth keys and preset morph bindings.
use crate::sequence::MAX_LAST_FRAME;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Rest,
    A,
    I,
    U,
    E,
    O,
}

impl Shape {
    pub const VOWELS: [Self; 5] = [Self::A, Self::I, Self::U, Self::E, Self::O];
    pub fn slot(self) -> Option<usize> {
        Self::VOWELS.iter().position(|v| *v == self)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Rest => "Rest",
            Self::A => "A",
            Self::I => "I",
            Self::U => "U",
            Self::E => "E",
            Self::O => "O",
        }
    }
}

pub type Keys = BTreeMap<u32, Shape>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CueFile {
    cues: Vec<Cue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cue {
    start: f64,
    end: f64,
    shape: Shape,
}

/// Import WAV-relative timing into regular, editable mouth keys.
/// Never replaces keys inside the generated span.
pub(crate) fn read_cue_keys(
    path: &std::path::Path,
    dialogue: &crate::audio::Dialogue,
    fps: u32,
    last_frame: u32,
    existing: &Keys,
    supports: impl Fn(Shape) -> bool,
) -> anyhow::Result<Keys> {
    use anyhow::ensure;
    use std::io::Read;
    const MAX_BYTES: u64 = 32 * 1024;
    let file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Select a JSON cue file");
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "Cue file exceeds 32 KiB");
    let file: CueFile = serde_json::from_slice(&bytes)?;
    ensure!((1..=240).contains(&file.cues.len()), "Provide 1 to 240 cues");
    dialogue.validate()?;
    ensure!(crate::sequence::RATES.contains(&fps), "Invalid sequence frame rate");
    let duration = f64::from(dialogue.samples) / f64::from(dialogue.rate);
    let frame = |seconds: f64| dialogue.start + (seconds * f64::from(fps)).round() as u32;
    let mut keys = Keys::from([(dialogue.start, Shape::Rest)]);
    let mut previous_time = 0.;
    let mut previous_frame = dialogue.start;
    for (index, cue) in file.cues.into_iter().enumerate() {
        let n = index + 1;
        ensure!(
            cue.start.is_finite() && cue.end.is_finite()
                && cue.start >= previous_time && cue.end > cue.start && cue.end <= duration + 1e-9,
            "Cue {n}: times must be ordered, non-overlapping and inside the WAV"
        );
        ensure!(supports(cue.shape), "Cue {n}: this avatar has no {} preset", cue.shape.label());
        let start = frame(cue.start);
        let end = frame(cue.end);
        ensure!(start < end && end <= last_frame, "Cue {n}: needs at least one frame and a rest key inside the timeline");
        if start > previous_frame {
            keys.insert(start - 1, Shape::Rest);
        }
        keys.insert(start, cue.shape);
        keys.insert(end - 1, cue.shape);
        keys.insert(end, Shape::Rest);
        previous_time = cue.end;
        previous_frame = end;
    }
    ensure!(
        existing.range(dialogue.start..=previous_frame).next().is_none(),
        "Clear the existing mouth keys in frames {}–{} or undo the previous import first",
        dialogue.start,
        previous_frame
    );
    Ok(keys)
}

pub fn sample(keys: &Keys, frame: f32) -> [f32; 5] {
    let mut out = [0.; 5];
    if !frame.is_finite() || frame < 0. {
        return out;
    }
    let frame = frame.min(MAX_LAST_FRAME as f32);
    let Some((&left, &shape)) = keys.range(..=frame.floor() as u32).next_back() else {
        return out;
    };
    if let Some((&right, &next)) = keys.range(left + 1..).next() {
        let t = (frame - left as f32) / (right - left) as f32;
        if let Some(slot) = shape.slot() {
            out[slot] += 1. - t;
        }
        if let Some(slot) = next.slot() {
            out[slot] += t;
        }
    } else if let Some(slot) = shape.slot() {
        out[slot] = 1.;
    }
    out
}

/// Independent, normalized animation channels, layered with the dialogue vowels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Face {
    Happy, Angry, Sad, Relaxed, Surprised, Blink, BlinkLeft, BlinkRight,
}

impl Face {
    pub const ALL: [Self; 8] = [
        Self::Happy, Self::Angry, Self::Sad, Self::Relaxed, Self::Surprised,
        Self::Blink, Self::BlinkLeft, Self::BlinkRight,
    ];
    pub fn slot(self) -> usize { self as usize }
    pub fn label(self) -> &'static str {
        ["Happy", "Angry", "Sad", "Relaxed", "Surprised", "Blink", "Blink Left", "Blink Right"][self.slot()]
    }
}

pub const MORPH_COUNT: usize = 5 + Face::ALL.len();
pub type FaceKeys = BTreeMap<Face, BTreeMap<u32, f32>>;

/// Copy semantic channels to the target rig without changing existing
/// interpolation. Even disjoint keys can change a curve, so skip it whole.
pub(crate) fn transfer_face_keys(
    source: &FaceKeys, target: &FaceKeys, supports: impl Fn(Face) -> bool,
) -> (FaceKeys, usize, usize) {
    let mut copied = FaceKeys::new();
    let (mut unsupported, mut occupied) = (0, 0);
    for (&face, curve) in source {
        if curve.is_empty() { continue; }
        if !supports(face) { unsupported += 1; }
        else if target.contains_key(&face) { occupied += 1; }
        else { copied.insert(face, curve.clone()); }
    }
    (copied, unsupported, occupied)
}

#[test]
fn expression_transfer_preserves_curve_timing_and_existing_channels() {
    use Face::*;
    let source = FaceKeys::from([
        (Happy, BTreeMap::from([(0, 0.), (8, 1.)])),
        (Blink, BTreeMap::from([(4, 1.)])),
        (Sad, BTreeMap::from([(8, 0.6)])),
    ]);
    let existing = FaceKeys::from([(Sad, BTreeMap::from([(2, 0.3)]))]);
    let (copied, unsupported, occupied) = transfer_face_keys(&source, &existing, |face| face != Blink);
    assert_eq!((copied.len(), unsupported, occupied), (1, 1, 1));
    assert_eq!(face_value(&copied[&Happy], 4.), 0.5);
    assert_eq!(existing[&Sad][&2], 0.3);
}


pub fn face_value(keys: &BTreeMap<u32, f32>, frame: f32) -> f32 {
    if !frame.is_finite() || frame < 0. { return 0.; }
    let Some((&left, &a)) = keys.range(..=frame.floor() as u32).next_back() else { return 0.; };
    use std::ops::Bound::{Excluded, Unbounded};
    let Some((&right, &b)) = keys.range((Excluded(left), Unbounded)).next() else { return a; };
    a + (b - a) * ((frame - left as f32) / (right - left) as f32).clamp(0., 1.)
}

#[derive(Clone, Copy)]
struct Binding {
    target: usize,
    index: usize,
    weight: f32,
}

#[derive(Default)]
pub struct Bindings {
    by_shape: [Vec<Binding>; MORPH_COUNT],
    pub binary: [bool; MORPH_COUNT],
    by_node: bool,
}

fn named_slot(name: &str) -> Option<usize> {
    if name.len() > 64 { return None; }
    let normal: String = name.chars().filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase()).collect();
    let face = match normal.as_str() {
        "visemeaa" | "visemea" => return Some(0),
        "visemeih" | "visemei" => return Some(1),
        "visemeou" | "visemeu" => return Some(2),
        "visemeee" | "visemee" => return Some(3),
        "visemeoh" | "visemeo" => return Some(4),
        "happy" | "joy" | "smile" => Face::Happy,
        "angry" => Face::Angry,
        "sad" | "sorrow" => Face::Sad,
        "relaxed" => Face::Relaxed,
        "surprised" => Face::Surprised,
        "blink" | "eyeblink" => Face::Blink,
        "blinkleft" | "blinkl" | "eyeblinkleft" => Face::BlinkLeft,
        "blinkright" | "blinkr" | "eyeblinkright" => Face::BlinkRight,
        _ => return None,
    };
    Some(5 + face.slot())
}

#[test]
fn named_gltf_bindings_skip_ambiguous_names_and_do_not_guess_generic_vowels() {
    let doc = serde_json::json!({"meshes":[
        {"extras":{"targetNames":["Smile","eyeBlinkLeft","viseme_aa","I"]}},
        {"extras":{"targetNames":["Smile","Happy","eyeBlinkRight"]}}
    ]});
    let bindings = Bindings::read(&doc);
    let happy = &bindings.by_shape[5 + Face::Happy.slot()];
    assert_eq!(happy.len(), 1);
    assert_eq!((happy[0].target, happy[0].index), (0, 0));
    assert_eq!(bindings.by_shape[0][0].index, 2);
    assert!(bindings.by_shape[1].is_empty());
    assert_eq!(bindings.by_shape[5 + Face::BlinkRight.slot()][0].target, 1);
}

impl Bindings {
    pub fn read(root: &Value) -> Self {
        let mut out = Self::default();
        let vrm = &root["extensions"];
        if let Some(presets) = vrm["VRMC_vrm"]["expressions"]["preset"].as_object() {
            out.by_node = true;
            for (i, name) in ["happy", "angry", "sad", "relaxed", "surprised", "blink", "blinkLeft", "blinkRight"].iter().enumerate() {
                if let Some(v) = presets.get(*name) {
                    out.read_shape(i + 5, v, "morphTargetBinds", "node", 1.);
                }
            }
            for (slot, name) in ["aa", "ih", "ou", "ee", "oh"].iter().enumerate() {
                if let Some(v) = presets.get(*name) {
                    out.read_shape(slot, v, "morphTargetBinds", "node", 1.);
                }
            }
        } else if let Some(groups) = vrm["VRM"]["blendShapeMaster"]["blendShapeGroups"].as_array() {
            for (i, name) in ["joy", "angry", "sorrow", "fun", "", "blink", "blink_l", "blink_r"].iter().enumerate() {
                if let Some(v) = groups.iter().find(|v| !name.is_empty() && v["presetName"].as_str() == Some(*name)) {
                    out.read_shape(i + 5, v, "binds", "mesh", 100.);
                }
            }
            for (slot, name) in ["a", "i", "u", "e", "o"].iter().enumerate() {
                if let Some(v) = groups
                    .iter()
                    .find(|v| v["presetName"].as_str() == Some(*name))
                {
                    out.read_shape(slot, v, "binds", "mesh", 100.);
                }
            }
        } else if let Some(meshes) = root["meshes"].as_array() {
            // Explicit morph names for rigged glTF files. VRM presets take precedence.
            for (mesh, value) in meshes.iter().enumerate() {
                let Some(names) = value["extras"]["targetNames"].as_array() else { continue; };
                let mut indices = [None; MORPH_COUNT];
                let mut ambiguous = [false; MORPH_COUNT];
                for (index, name) in names.iter().enumerate() {
                    if let Some(slot) = name.as_str().and_then(named_slot) {
                        ambiguous[slot] |= indices[slot].replace(index).is_some();
                    }
                }
                for (slot, index) in indices.into_iter().enumerate() {
                    if let Some(index) = index.filter(|_| !ambiguous[slot]) {
                        out.by_shape[slot].push(Binding { target: mesh, index, weight: 1. });
                    }
                }
            }
        }
        out
    }
    fn read_shape(&mut self, slot: usize, v: &Value, list: &str, id: &str, divisor: f32) {
        self.binary[slot] = v["isBinary"].as_bool().unwrap_or(false);
        if let Some(binds) = v[list].as_array().filter(|v| v.len() <= 64) {
            self.by_shape[slot] = binds
                .iter()
                .filter_map(|v| {
                    let weight = v["weight"].as_f64()? as f32 / divisor;
                    if !(0. < weight && weight <= 1.) {
                        return None;
                    }
                    Some(Binding {
                        target: usize::try_from(v[id].as_u64()?).ok()?,
                        index: usize::try_from(v["index"].as_u64()?).ok()?,
                        weight,
                    })
                })
                .collect();
        }
    }

    pub fn primitive(
        &self,
        node: usize,
        mesh: usize,
        prim: gltf::Primitive<'_>,
        bytes: &[u8],
        count: usize,
    ) -> [Vec<[Vec3; 2]>; MORPH_COUNT] {
        let target = if self.by_node { node } else { mesh };
        let reader = prim.reader(|_| Some(bytes));
        std::array::from_fn(|slot| {
            let mut delta: Vec<[Vec3; 2]> = Vec::new();
            for binding in self.by_shape[slot].iter().filter(|b| b.target == target) {
                let Some((Some(positions), normals, _)) =
                    reader.read_morph_targets().nth(binding.index)
                else {
                    continue;
                };
                if positions.len() != count || normals.as_ref().is_some_and(|n| n.len() != count) {
                    continue;
                }
                if delta.is_empty() {
                    delta.resize(count, [Vec3::ZERO; 2]);
                }
                let mut normals = normals.into_iter().flatten();
                for (dst, p) in delta.iter_mut().zip(positions) {
                    let n = normals.next().map(Vec3::from_array).unwrap_or(Vec3::ZERO);
                    let p = Vec3::from_array(p);
                    if p.is_finite() && p.abs().max_element() <= 1e6 {
                        dst[0] += p * binding.weight;
                    }
                    if n.is_finite() && n.abs().max_element() <= 1e6 {
                        dst[1] += n * binding.weight;
                    }
                }
            }
            delta
        })
    }
}

#[cfg(test)]
pub(crate) fn test_avatar(path: &std::path::Path) -> anyhow::Result<()> {
    use serde_json::json;
    let mut glb =
        gltf::binary::Glb::from_slice(include_bytes!("../fixtures/import/two-joint-arm.glb"))?;
    let mut v: Value = serde_json::from_slice(&glb.json)?;
    let data = glb.bin.as_mut().unwrap().to_mut();
    let offset = data.len();
    for i in 0..6 {
        let displacement = if i >= 4 { 0.85_f32 } else { 0. };
        data.extend(displacement.to_le_bytes());
        data.extend([0; 8]);
    }
    v["buffers"][0]["byteLength"] = json!(data.len());
    let views = v["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":72,"target":34962}));
    let accessors = v["accessors"].as_array_mut().unwrap();
    let index = accessors.len();
    accessors.push(json!({"bufferView":view,"componentType":5126,"count":6,"type":"VEC3","min":[0,0,0],"max":[0.85,0,0]}));
    v["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":index}]);
    v["extensionsUsed"] = json!(["VRMC_vrm"]);
    v["extensions"] = json!({"VRMC_vrm":{"specVersion":"1.0","expressions":{"preset":{"aa":{"morphTargetBinds":[{"node":0,"index":0,"weight":1}]},"happy":{"morphTargetBinds":[{"node":0,"index":0,"weight":0.5}]}}}}});
    glb.json = serde_json::to_vec(&v)?.into();
    std::fs::write(path, glb.to_vec()?)?;
    Ok(())
}

#[cfg(test)]
#[test]
fn cue_keys_follow_dialogue_and_reject_collisions() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("sample.wav");
    std::fs::write(&wav, crate::audio::fixture_wave())?;
    let dialogue = crate::audio::Dialogue::import(dir.path(), &wav, 10)?;
    let path = dir.path().join("cues.json");
    std::fs::write(&path, r#"{"cues":[{"start":0.02,"end":0.04,"shape":"A"},{"start":0.07,"end":0.1,"shape":"O"}]}"#)?;
    let keys = read_cue_keys(&path, &dialogue, 60, crate::sequence::DEFAULT_LAST_FRAME, &Keys::new(), |_| true)?;
    assert_eq!(sample(&keys, 10.), [0.; 5]);
    assert_eq!(sample(&keys, 11.), [1., 0., 0., 0., 0.]);
    assert_eq!(sample(&keys, 13.), [0.; 5]);
    assert_eq!(sample(&keys, 14.5), [0., 0., 0., 0., 1.]);
    assert_eq!(sample(&keys, 16.), [0.; 5]);
    assert!(read_cue_keys(&path, &dialogue, 60, crate::sequence::DEFAULT_LAST_FRAME, &Keys::from([(13, Shape::U)]), |_| true).is_err());
    assert!(read_cue_keys(&path, &dialogue, 60, crate::sequence::DEFAULT_LAST_FRAME, &Keys::new(), |s| s != Shape::O).is_err());
    std::fs::write(&path, r#"{"cues":[{"start":0,"end":0.07,"shape":"A"},{"start":0.06,"end":0.1,"shape":"O"}]}"#)?;
    assert!(read_cue_keys(&path, &dialogue, 60, crate::sequence::DEFAULT_LAST_FRAME, &Keys::new(), |_| true).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn mouth_keys_blend_and_rest_is_silent() {
    let keys = Keys::from([(8, Shape::A), (12, Shape::O), (16, Shape::Rest)]);
    assert_eq!(sample(&keys, 7.99), [0.; 5]);
    assert_eq!(sample(&keys, 8.), [1., 0., 0., 0., 0.]);
    assert_eq!(sample(&keys, 9.), [0.75, 0., 0., 0., 0.25]);
    assert_eq!(sample(&keys, 14.), [0., 0., 0., 0., 0.5]);
    assert_eq!(sample(&keys, 16.), [0.; 5]);
    let v0 = Bindings::read(
        &serde_json::json!({"extensions":{"VRM":{"blendShapeMaster":{"blendShapeGroups":[{"presetName":"a","binds":[{"mesh":2,"index":5,"weight":50}]}]}}}}),
    );
    let v1 = Bindings::read(
        &serde_json::json!({"extensions":{"VRMC_vrm":{"expressions":{"preset":{"aa":{"isBinary":true,"morphTargetBinds":[{"node":2,"index":5,"weight":0.5}]}}}}}}),
    );
    assert!(!v0.by_node && v1.by_node && v1.binary[0]);
    for b in [v0, v1] {
        let a = b.by_shape[0][0];
        assert_eq!((a.target, a.index, a.weight), (2, 5, 0.5));
    }
}

#[test]
fn expression_tracks_open_on_a_second_rig_with_a_different_morph_index() -> anyhow::Result<()> {
    use serde_json::json;
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source.vrm");
    test_avatar(&source)?;
    let file = std::fs::read(&source)?;
    let mut glb = gltf::binary::Glb::from_slice(&file)?;
    let mut root: Value = serde_json::from_slice(&glb.json)?;
    let object = root.as_object_mut().unwrap();
    object.remove("extensions");
    object.remove("extensionsUsed");
    let mesh = &mut root["meshes"][0];
    let morph = mesh["primitives"][0]["targets"][0].clone();
    mesh["primitives"][0]["targets"] = json!([morph.clone(), morph.clone(), morph.clone(), morph]);
    mesh["extras"] = json!({"targetNames":["Unused", "Smile", "Blink", "viseme_aa"]});
    glb.json = serde_json::to_vec(&root)?.into();
    let target = dir.path().join("target.glb");
    std::fs::write(&target, glb.to_vec()?)?;

    let mut project = crate::project::Project::open(dir.path())?;
    let first = project.import(&source)?;
    let second = project.import(&target)?;
    let source = project.place(first)?;
    let target = project.place(second)?;
    project.actors[source].face_keys.insert(Face::Happy, BTreeMap::from([(0, 0.), (8, 1.)]));
    project.actors[target].face_keys.insert(Face::Blink, BTreeMap::from([(4, 0.25)]));
    project.actors[target].mouth_keys.insert(4, Shape::A);
    let rig = project.assets[second].mesh.rig.as_ref().unwrap();
    assert!(rig.supports_face(Face::Happy));
    assert!(!rig.supports_face(Face::Sad));
    let (tracks, unsupported, occupied) = transfer_face_keys(
        &project.actors[source].face_keys, &project.actors[target].face_keys,
        |channel| rig.supports_face(channel),
    );
    assert_eq!((tracks.len(), unsupported, occupied), (1, 0, 0));
    project.actors[target].face_keys.extend(tracks);
    project.save()?;
    let restored = crate::project::Project::open(dir.path())?;
    let rig = restored.assets[restored.actors[target].asset].mesh.rig.as_ref().unwrap();
    let actor = &restored.actors[target];
    let zero = actor.rig_sample(rig, 0., 24);
    let mid = actor.rig_sample(rig, 4., 24);
    assert_eq!(mid.face[Face::Happy.slot()], 0.5);
    assert_eq!(mid.face[Face::Blink.slot()], 0.25);
    assert_eq!(mid.mouth[0], 1.);
    let base = rig.skin_sample(zero).unwrap();
    let shaped = rig.skin_sample(mid).unwrap();
    assert!(base.iter().zip(shaped).any(|(a,b)| b.position[0] - a.position[0] > 0.3));
    Ok(())
}
