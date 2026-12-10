//! Portable VRM mouth keys and preset morph bindings.
use crate::sequence::LAST_FRAME;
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

pub fn sample(keys: &Keys, frame: f32) -> [f32; 5] {
    let mut out = [0.; 5];
    if !frame.is_finite() || frame < 0. {
        return out;
    }
    let frame = frame.min(LAST_FRAME as f32);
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

#[derive(Clone, Copy)]
struct Binding {
    target: usize,
    index: usize,
    weight: f32,
}

#[derive(Default)]
pub struct Bindings {
    by_shape: [Vec<Binding>; 5],
    pub binary: [bool; 5],
    by_node: bool,
}

impl Bindings {
    pub fn read(root: &Value) -> Self {
        let mut out = Self::default();
        let vrm = &root["extensions"];
        if let Some(presets) = vrm["VRMC_vrm"]["expressions"]["preset"].as_object() {
            out.by_node = true;
            for (slot, name) in ["aa", "ih", "ou", "ee", "oh"].iter().enumerate() {
                if let Some(v) = presets.get(*name) {
                    out.read_shape(slot, v, "morphTargetBinds", "node", 1.);
                }
            }
        } else if let Some(groups) = vrm["VRM"]["blendShapeMaster"]["blendShapeGroups"].as_array() {
            for (slot, name) in ["a", "i", "u", "e", "o"].iter().enumerate() {
                if let Some(v) = groups
                    .iter()
                    .find(|v| v["presetName"].as_str() == Some(*name))
                {
                    out.read_shape(slot, v, "binds", "mesh", 100.);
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
    ) -> [Vec<[Vec3; 2]>; 5] {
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
    v["extensions"] = json!({"VRMC_vrm":{"specVersion":"1.0","expressions":{"preset":{"aa":{"morphTargetBinds":[{"node":0,"index":0,"weight":1}]}}}}});
    glb.json = serde_json::to_vec(&v)?.into();
    std::fs::write(path, glb.to_vec()?)?;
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
