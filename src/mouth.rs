//! Portable VRM mouth keys and preset morph bindings.
use crate::sequence::MAX_LAST_FRAME;
pub(crate) mod rhubarb;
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
/// Extra morph targets imported as raw blend shapes beyond the canonical VRM set.
pub const RAW_MORPH_LIMIT: usize = 128;
pub const TOTAL_MORPHS: usize = MORPH_COUNT + RAW_MORPH_LIMIT;
/// GPU morph weights are uploaded as packed `vec4<f32>` values.
pub const MORPH_VECTORS: usize = TOTAL_MORPHS.div_ceil(4);
pub const MORPH_PADDED: usize = MORPH_VECTORS * 4;
pub const MORPH_UNIFORM_BYTES: usize = MORPH_PADDED * 4;
pub type FaceKeys = BTreeMap<Face, BTreeMap<u32, f32>>;
/// Per-raw-slot scalar tracks, indexed by the slot in `Rig::raw_names`.
pub type RawMorphKeys = BTreeMap<usize, BTreeMap<u32, f32>>;

/// Raw blend shapes are linear 0..1 weights. Zero and negative values rest.
pub(crate) fn sample_raw(keys: &BTreeMap<u32, f32>, frame: f32) -> f32 {
    face_value(keys, frame, false).clamp(0., 1.)
}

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
    assert_eq!(face_value(&copied[&Happy], 4., false), 0.5);
    assert_eq!(existing[&Sad][&2], 0.3);
}


/// Author an asymmetric blink only on an open, unkeyed interval. Guard
/// adjacent values too: adding zeros under a held wink would change it.
pub(crate) fn blink_keys(
    tracks: &FaceKeys, start: u32, fps: u32, last: u32,
) -> Option<[(u32, f32); 3]> {
    let peak = start.checked_add((fps as f32 * 0.08).round().max(1.) as u32)?;
    let end = peak.checked_add((fps as f32 * 0.16).round().max(1.) as u32)?;
    if end > last { return None; }
    for channel in [Face::Blink, Face::BlinkLeft, Face::BlinkRight] {
        let Some(keys) = tracks.get(&channel) else { continue; };
        if keys.range(start..=end).next().is_some()
            || keys.range(..start).next_back().is_some_and(|(_, &v)| v > 0.)
            || keys.range(end..).next().is_some_and(|(_, &v)| v > 0.)
        {
            return None;
        }
    }
    Some([(start, 0.), (peak, 1.), (end, 0.)])
}

/// Scalar face tracks use authored frame times, including fractional shutter
/// samples. Hold the ends; older actors keep their exact linear interpolation.
pub fn face_value(keys: &BTreeMap<u32, f32>, frame: f32, smooth: bool) -> f32 {
    if !frame.is_finite() || frame < 0. { return 0.; }
    let Some((&left, &a)) = keys.range(..=frame.floor() as u32).next_back() else { return 0.; };
    use std::ops::Bound::{Excluded, Unbounded};
    let Some((&right, &b)) = keys.range((Excluded(left), Unbounded)).next() else { return a; };
    let span = (right - left) as f32;
    let t = ((frame - left as f32) / span).clamp(0., 1.);
    if !smooth || a == b || t == 0. { return a + (b - a) * t; }

    // Shape-preserving cubic Hermite interpolation. A weighted harmonic
    // mean gives the same velocity on both sides of a key even when the
    // time intervals differ. Stops, reversals, and endpoints ease to rest.
    fn tangent(h0: f32, h1: f32, d0: f32, d1: f32) -> f32 {
        if d0 * d1 <= 0. { return 0.; }
        let w0 = 2. * h1 + h0;
        let w1 = h1 + 2. * h0;
        (w0 + w1) / (w0 / d0 + w1 / d1)
    }
    let slope = (b - a) / span;
    let enter = keys.range(..left).next_back().map_or(0., |(&f, &v)| {
        let h = (left - f) as f32;
        tangent(h, span, (a - v) / h, slope)
    });
    let leave = keys.range((Excluded(right), Unbounded)).next().map_or(0., |(&f, &v)| {
        let h = (f - right) as f32;
        tangent(span, h, slope, (v - b) / h)
    });
    let u = 1. - t;
    let eased = a + (b - a) * t * t * (3. - 2. * t);
    (eased + span * t * u * (u * enter - t * leave)).clamp(a.min(b), a.max(b))
}

#[derive(Clone, Copy, Debug, Default)]
enum BlinkRule {
    #[default]
    None,
    Blend,
    Block,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BlinkRules([BlinkRule; Face::ALL.len()]);

impl BlinkRules {
    /// VRM 1.0 overrideBlink, only for supported non-blink face presets.
    /// Work on the sampled weights, never the keys or the dialogue channel.
    pub(crate) fn apply(&self, face: &mut [f32; Face::ALL.len()], binary: &[bool; MORPH_COUNT]) {
        let mut suppression = 0.;
        for (i, weight) in face.iter_mut().enumerate() {
            if binary[5 + i] { *weight = if *weight > 0.5 { 1. } else { 0. }; }
            match self.0[i] {
                BlinkRule::Block if *weight > 0. => suppression = 1.,
                BlinkRule::Blend => suppression += *weight,
                _ => {}
            }
        }
        if suppression <= 0. { return; }
        let remaining = (1.0_f32 - suppression).max(0.);
        for blink in [Face::Blink, Face::BlinkLeft, Face::BlinkRight] {
            let i = blink.slot();
            face[i] *= if binary[5 + i] { 0. } else { remaining };
        }
    }
}

#[derive(Clone, Copy)]
struct Binding {
    target: usize,
    index: usize,
    weight: f32,
}

#[derive(Clone, Debug)]
struct RawBinding {
    mesh: usize,
    index: usize,
    name: String,
    semantic: Option<String>,
}

#[derive(Default)]
pub struct Bindings {
    by_shape: [Vec<Binding>; MORPH_COUNT],
    pub binary: [bool; MORPH_COUNT],
    pub(crate) blink_rules: BlinkRules,
    by_node: bool,
    raw: Vec<RawBinding>,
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
                    // A blink cannot suppress its own family of channels.
                    if !matches!(Face::ALL[i], Face::Blink | Face::BlinkLeft | Face::BlinkRight) {
                        out.blink_rules.0[i] = match v["overrideBlink"].as_str() {
                            Some("block") => BlinkRule::Block,
                            Some("blend") => BlinkRule::Blend,
                            _ => BlinkRule::None,
                        };
                    }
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
        out.read_raw(root);
        out
    }

    /// Every morph target not already driving a canonical VRM expression,
    /// in mesh/target order. Names use `extras.targetNames` when available.
    fn read_raw(&mut self, root: &Value) {
        let node_mesh: Vec<Option<usize>> = root["nodes"]
            .as_array()
            .map(|nodes| {
                nodes
                    .iter()
                    .map(|node| {
                        node["mesh"]
                            .as_u64()
                            .and_then(|mesh| usize::try_from(mesh).ok())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut bound = std::collections::BTreeSet::new();
        for bindings in &self.by_shape {
            for binding in bindings {
                let mesh = if self.by_node {
                    node_mesh.get(binding.target).copied().flatten()
                } else {
                    Some(binding.target)
                };
                if let Some(mesh) = mesh {
                    bound.insert((mesh, binding.index));
                }
            }
        }
        let Some(meshes) = root["meshes"].as_array() else { return; };
        for (mesh, value) in meshes.iter().enumerate() {
            let names = value["extras"]["targetNames"].as_array();
            let target_count = value["primitives"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|primitive| primitive["targets"].as_array().map(Vec::len))
                .max()
                .unwrap_or(0)
                .max(names.map_or(0, Vec::len));
            for index in 0..target_count {
                if self.raw.len() >= RAW_MORPH_LIMIT {
                    return;
                }
                if bound.contains(&(mesh, index)) {
                    continue;
                }
                let authored = names.and_then(|names| names.get(index)).and_then(Value::as_str);
                let semantic = authored.filter(|name| {
                    !name.trim().is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
                }).map(str::to_owned);
                let name = authored.map(clean_raw_name)
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| format!("Mesh {mesh} Target {index}"));
                self.raw.push(RawBinding { mesh, index, name, semantic });
            }
        }
    }

    pub(crate) fn raw_slots_for_mesh(&self, mesh: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.raw.iter().enumerate().filter(move |(_, bind)| bind.mesh == mesh)
            .map(|(slot, bind)| (slot, bind.index))
    }

    pub(crate) fn raw_names(&self) -> Vec<String> {
        self.raw.iter().map(|raw| raw.name.clone()).collect()
    }
    pub(crate) fn raw_semantic_names(&self) -> Vec<Option<String>> {
        self.raw.iter().map(|raw| raw.semantic.clone()).collect()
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

    /// Deltas for every canonical slot followed by every raw blend shape.
    pub fn primitive(
        &self,
        node: usize,
        mesh: usize,
        prim: gltf::Primitive<'_>,
        bytes: &[u8],
        count: usize,
    ) -> Vec<Vec<[Vec3; 2]>> {
        let target = if self.by_node { node } else { mesh };
        let reader = prim.reader(|_| Some(bytes));
        let extract = |targets: Vec<(usize, f32)>| -> Vec<[Vec3; 2]> {
            let mut delta: Vec<[Vec3; 2]> = Vec::new();
            for (index, weight) in targets {
                let Some((Some(positions), normals, _)) =
                    reader.read_morph_targets().nth(index)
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
                        dst[0] += p * weight;
                    }
                    if n.is_finite() && n.abs().max_element() <= 1e6 {
                        dst[1] += n * weight;
                    }
                }
            }
            delta
        };
        let mut out = Vec::with_capacity(TOTAL_MORPHS);
        for slot in 0..MORPH_COUNT {
            let targets = self.by_shape[slot]
                .iter()
                .filter(|binding| binding.target == target)
                .map(|binding| (binding.index, binding.weight))
                .collect();
            out.push(extract(targets));
        }
        for raw in &self.raw {
            let targets = if raw.mesh == mesh {
                vec![(raw.index, 1.0)]
            } else {
                Vec::new()
            };
            out.push(extract(targets));
        }
        out
    }
}

/// Keep imported JSON names printable and bounded for menus and saved keys.
fn clean_raw_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(64)
        .collect()
}

#[test]
fn raw_morph_names_skip_canonical_bindings_and_are_bounded() {
    let doc = serde_json::json!({
        "nodes":[{"mesh":0}],
        "meshes":[{
            "primitives":[{"targets":[{},{},{},{}]}],
            "extras":{"targetNames":["Happy","Blink","Tail Tip",""]}
        }],
        "extensions":{"VRMC_vrm":{"expressions":{"preset":{
            "happy":{"morphTargetBinds":[{"node":0,"index":0,"weight":1}]},
            "blink":{"morphTargetBinds":[{"node":0,"index":1,"weight":1}]}
        }}}}
    });
    let bindings = Bindings::read(&doc);
    assert_eq!(bindings.raw_names(), ["Tail Tip", "Mesh 0 Target 3"]);

    let fallback = serde_json::json!({"meshes":[{
        "primitives":[{"targets":[{}]}],
        "extras":{"targetNames":["Smile","Spare"]}
    }]});
    let bindings = Bindings::read(&fallback);
    assert_eq!(bindings.raw_names(), ["Spare"]);

    let targets = vec![serde_json::json!({}); 200];
    let large = serde_json::json!({"meshes":[{"primitives":[{"targets": targets}]}]});
    let names = Bindings::read(&large).raw_names();
    assert_eq!(names.len(), RAW_MORPH_LIMIT);
    assert_eq!(names[0], "Mesh 0 Target 0");
    assert_eq!(names[RAW_MORPH_LIMIT - 1], format!("Mesh 0 Target {}", RAW_MORPH_LIMIT - 1));
}

#[test]
fn raw_morph_pipeline_fits_the_gpu_weight_uniform() {
    assert_eq!(TOTAL_MORPHS, MORPH_COUNT + RAW_MORPH_LIMIT);
    assert_eq!(MORPH_PADDED, MORPH_VECTORS * 4);
    assert!(TOTAL_MORPHS <= MORPH_PADDED);
    assert_eq!(MORPH_UNIFORM_BYTES, MORPH_VECTORS * 16);
    let shader = include_str!("shaders/skin.wgsl");
    let expected = format!("array<vec4<f32>, {MORPH_VECTORS}>");
    assert!(shader.contains(&expected), "skin.wgsl must declare {expected}");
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

#[test]
fn smooth_face_curves_preserve_timing_bounds_and_velocity() {
    let keys = BTreeMap::from([(7, 0.), (11, 0.4), (28, 1.), (30, 1.), (31, 0.1), (43, 0.)]);
    let at = |t| face_value(&keys, t, true);
    assert_eq!(at(f32::NAN), 0.);
    assert_eq!(at(6.99), 0.);
    assert_eq!(at(44.), 0.);
    for (&frame, &value) in &keys {
        assert_eq!(at(frame as f32), value);
    }
    assert!(at(8.) < face_value(&keys, 8., false));
    let incoming = (at(11.) - at(10.99)) / 0.01;
    let outgoing = (at(11.01) - at(11.)) / 0.01;
    assert!(incoming > 0. && (incoming - outgoing).abs() < 0.001);
    for (first, last) in keys.iter().zip(keys.iter().skip(1)) {
        let ((&a, &x), (&b, &y)) = (first, last);
        let mut prev = x;
        for sub in a * 32 + 1..=b * 32 {
            let now = at(sub as f32 / 32.);
            assert!((x.min(y)..=x.max(y)).contains(&now));
            assert!((now - prev) * (y - x) >= 0.);
            prev = now;
        }
    }
}

#[test]
fn blink_gesture_respects_frame_rate_bounds_and_authored_winks() {
    let mut tracks = FaceKeys::new();
    assert_eq!(blink_keys(&tracks, 12, 24, 18), Some([(12, 0.), (14, 1.), (18, 0.)]));
    assert_eq!(blink_keys(&tracks, 12, 60, 27), Some([(12, 0.), (17, 1.), (27, 0.)]));
    assert!(blink_keys(&tracks, 12, 24, 17).is_none());
    tracks.insert(Face::BlinkLeft, BTreeMap::from([(0, 1.), (25, 0.)]));
    assert!(blink_keys(&tracks, 12, 24, 50).is_none());
    tracks.insert(Face::BlinkLeft, BTreeMap::from([(15, 0.)]));
    assert!(blink_keys(&tracks, 12, 24, 50).is_none());
    assert!(blink_keys(&tracks, 16, 24, 50).is_some());
}

#[test]
fn vrm_blink_rules_respect_block_blend_binary_and_channel_families() {
    use Face::*;
    let bindings = Bindings::read(&serde_json::json!({
        "extensions":{"VRMC_vrm":{"expressions":{"preset":{
            "happy":{"overrideBlink":"blend"}, "angry":{"overrideBlink":"blend"},
            "sad":{"overrideBlink":"block", "isBinary":true},
            "blink":{"overrideBlink":"block"}, "blinkRight":{"isBinary":true}
        }}}}
    }));
    let evaluate = |happy, angry, sad| {
        let mut weights = [happy, angry, sad, 0., 0., 1., 0.5, 1.];
        bindings.blink_rules.apply(&mut weights, &bindings.binary);
        (weights[Blink.slot()], weights[BlinkLeft.slot()], weights[BlinkRight.slot()])
    };
    assert_eq!(evaluate(0., 0., 0.5), (1., 0.5, 1.));
    assert_eq!(evaluate(0., 0., 0.51), (0., 0., 0.));
    assert_eq!(evaluate(0.25, 0.25, 0.), (0.5, 0.25, 0.));
    assert_eq!(evaluate(0.75, 0.5, 0.), (0., 0., 0.));
}

#[cfg(test)]
pub(crate) fn test_blink_avatar(path: &std::path::Path) -> anyhow::Result<()> {
    use serde_json::json;
    test_avatar(path)?;
    let file = std::fs::read(path)?;
    let mut glb = gltf::binary::Glb::from_slice(&file)?;
    let mut root: Value = serde_json::from_slice(&glb.json)?;
    let presets = &mut root["extensions"]["VRMC_vrm"]["expressions"]["preset"];
    presets["happy"]["overrideBlink"] = json!("blend");
    presets["blink"] = json!({"morphTargetBinds":[{"node":0,"index":0,"weight":1}]});
    glb.json = serde_json::to_vec(&root)?.into();
    std::fs::write(path, glb.to_vec()?)?;
    Ok(())
}

#[test]
fn smooth_face_changes_visible_blink_on_opt_in_only_and_survives_reopen() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("smile.vrm");
    test_blink_avatar(&source)?;
    let mut project = crate::project::Project::open(dir.path())?;
    let asset = project.import(&source)?;
    let id = project.place(asset)?;
    let actor = &mut project.actors[id];
    actor.face_keys.insert(Face::Happy, BTreeMap::from([(0, 0.), (8, 1.)]));
    actor.face_keys.insert(Face::Blink, BTreeMap::from([(2, 0.), (4, 1.), (8, 0.)]));
    let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
    let legacy = actor.rig_sample(rig, 4., 24);
    assert_eq!(legacy.face[Face::Blink.slot()], 1.);
    assert!(serde_json::to_value(&*actor)?.get("smooth_face").is_none());
    actor.smooth_face = true;
    let peak = actor.rig_sample(rig, 4., 24);
    assert_eq!(peak.face[Face::Happy.slot()], 0.5);
    assert_eq!(peak.face[Face::Blink.slot()], 0.5);
    let old = rig.skin_sample(legacy).unwrap();
    let new = rig.skin_sample(peak).unwrap();
    assert!(old.iter().zip(new).any(|(a, b)| (a.position[0] - b.position[0]).abs() > 0.01));
    let between = actor.rig_sample(rig, 2.5, 24);
    project.save()?;
    let saved = crate::project::Project::open_existing(dir.path())?;
    let actor = &saved.actors[id];
    let rig = saved.assets[asset].mesh.rig.as_ref().unwrap();
    assert!(actor.smooth_face);
    assert_eq!(actor.face_keys[&Face::Blink][&4], 1.);
    assert_eq!(actor.rig_sample(rig, 2.5, 24), between);
    assert_eq!(actor.rig_sample(rig, 4., 24), peak);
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

#[cfg(test)]
pub(crate) fn test_named_morphs(input: &std::path::Path, names: &[&str]) -> anyhow::Result<()> {
    use serde_json::json;
    test_avatar(input)?;
    let original = std::fs::read(input)?;
    let mut glb = gltf::binary::Glb::from_slice(&original)?;
    let mut root: Value = serde_json::from_slice(&glb.json)?;
    root.as_object_mut().unwrap().remove("extensions");
    root.as_object_mut().unwrap().remove("extensionsUsed");
    let mesh = &mut root["meshes"][0];
    let delta = mesh["primitives"][0]["targets"][0].clone();
    mesh["primitives"][0]["targets"] = json!([delta.clone(), delta]);
    mesh["extras"] = json!({"targetNames":names});
    let data = glb.bin.as_mut().unwrap().to_mut();
    let mut add = |values: &[f32], timestamp| {
        let offset = data.len();
        for v in values { data.extend(v.to_le_bytes()); }
        let views = root["bufferViews"].as_array_mut().unwrap();
        let view = views.len();
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":values.len()*4}));
        let mut accessor = json!({"bufferView":view,"componentType":5126,"count":values.len(),"type":"SCALAR"});
        if timestamp { accessor["min"] = json!([0]); accessor["max"] = json!([1]); }
        let accessors = root["accessors"].as_array_mut().unwrap();
        let index = accessors.len();
        accessors.push(accessor);
        index
    };
    let time = add(&[0.,1.], true);
    let linear = add(&[0.,0.,1.,0.4], false);
    let step = add(&[0.2,0.8,0.9,0.1], false);
    let cubic = add(&[0.,0.,0.,0.,0.,0., 0.,0.,1.,0.4,0.,0.], false);
    root["animations"] = json!([
        {"name":"Lift", "samplers":[{"input":time,"output":linear,"interpolation":"LINEAR"}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}]},
        {"name":"Hold", "samplers":[{"input":time,"output":step,"interpolation":"STEP"}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}]},
        {"name":"Ease", "samplers":[{"input":time,"output":cubic,"interpolation":"CUBICSPLINE"}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"weights"}}]}
    ]);
    root["buffers"][0]["byteLength"] = json!(data.len());
    glb.json = serde_json::to_vec(&root)?.into();
    std::fs::write(input, glb.to_vec()?)?;
    Ok(())
}

#[test]
fn embedded_glb_raw_morph_curves_blend_and_survive_project_reopen() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("lift.glb");
    test_named_morphs(&input, &["Cheek custom L", "Brow custom 02"])?;
    let mut project = crate::project::Project::create(dir.path(), "Custom morph playback")?;
    let asset = project.import(&input)?;
    let actor = project.place(asset)?;
    let take = |clip| crate::rig::Playback { repeat: false, ..crate::rig::Playback::new(clip) };
    project.actors[actor].playback = Some(take(0));
    let rig = project.assets[asset].mesh.rig.clone().unwrap();
    assert_eq!(rig.raw_names, ["Cheek custom L", "Brow custom 02"]);
    assert_eq!(rig.clips[0].duration, 1.);
    let sample = |p: &crate::project::Project, frame| p.actors[actor].rig_sample(&rig, frame, 24);
    let at_start = sample(&project, 0.);
    let at_mid = sample(&project, 12.);
    assert_eq!(&at_mid.raw[..2], &[0.5, 0.2]);
    let base = rig.skin_sample(at_start).unwrap();
    let moved = rig.skin_sample(at_mid).unwrap();
    assert!(base.iter().zip(&moved).any(|(a,b)| b.position[0] - a.position[0] > 0.4));
    let step_tick = rig.sample(Some(take(1)), &[], 23.5, 24);
    assert_eq!(&step_tick.raw[..2], &[0.2,0.8]);
    let cubic_tick = rig.sample(Some(take(2)), &[], 6., 24);
    assert_eq!(&cubic_tick.raw[..2], &[0.15625,0.0625]);
    use crate::rig::Section;
    project.actors[actor].animation_sections = vec![
        Section { playback: take(0), end: 24 },
        Section { playback: crate::rig::Playback { start_frame:12, ..take(1) }, end:37 },
    ];
    let tick = sample(&project, 18.);
    assert!((tick.raw[0] - 0.475).abs() < 1e-6);
    assert!((tick.raw[1] - 0.55).abs() < 1e-6);
    project.actors[actor].raw_morph_keys.insert(0, BTreeMap::from([(18, 0.)]));
    project.save()?;
    let reopened = crate::project::Project::open_existing(&project.root)?;
    let rig = reopened.assets[asset].mesh.rig.as_ref().unwrap();
    let authored = reopened.actors[actor].rig_sample(rig, 18., 24);
    assert_eq!(authored.raw[0], 0.);
    assert!((authored.raw[1] - 0.55).abs() < 1e-6);
    Ok(())
}

#[test]
fn named_morph_retarget_requires_explicit_unambiguous_names() -> anyhow::Result<()> {
    use crate::{project::Project, rig::Playback};
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Named retarget")?;
    let mut get = |file: &str, names: &[&str]| -> anyhow::Result<usize> {
        let path = dir.path().join(file);
        test_named_morphs(&path, names)?;
        project.import(&path)
    };
    let source = get("Source.glb", &["Cheek custom L", "Brow custom 02"])?;
    let target = get("Target.glb", &["Brow custom 02", "Cheek custom L"])?;
    let duplicate = get("Duplicate.glb", &["Cheek custom L", "Cheek custom L"])?;
    let unnamed = get("Unnamed.glb", &[])?;
    let labels = get("Labels.glb", &["Mesh 0 Target 0", "Mesh 0 Target 1"])?;
    let case = get("DifferentCase.glb", &["cheek custom l", "brow custom 02"])?;
    assert!(project.install_retargeted_clip(target, source, 0, false).is_err());
    for (dst, src) in [(target, duplicate), (duplicate, source), (unnamed, labels), (labels, unnamed), (case, source)] {
        assert!(project.install_retargeted_clip_with_named_morphs(dst, src, 0, false, true).is_err());
    }
    assert!(project.retargeted().is_empty());
    let clip = project.install_retargeted_clip_with_named_morphs(target, source, 2, false, true)?;
    assert_eq!(clip, project.install_retargeted_clip_with_named_morphs(target, source, 2, false, true)?);
    let rig = project.assets[target].mesh.rig.as_ref().unwrap();
    let take = Playback { repeat: false, ..Playback::new(clip) };
    let base = rig.skin_sample(rig.sample(Some(take), &[], 0., 24)).unwrap();
    let cubic = rig.sample(Some(take), &[], 6., 24);
    assert_eq!(&cubic.raw[..2], &[0.0625, 0.15625]);
    let moved = rig.skin_sample(cubic).unwrap();
    assert!(base.iter().zip(moved).any(|(a, b)| b.position[0] - a.position[0] > 0.1));
    Ok(())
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
