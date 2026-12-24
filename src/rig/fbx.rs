//! Native FBX skinning and skeletal takes, evaluated by ufbx.
//! Positions use the same world Y-up metres as the static importer. For a
//! skinned span, influences stay mesh-local and ufbx supplies mesh-to-bone binds.
use super::*;
use anyhow::{ensure, Context};
use std::collections::{BTreeMap, BTreeSet};

const MAX_NODES: usize = 1024;
const MAX_TAKES: usize = 32;
const MAX_PALETTE: usize = 4096;
const MAX_EVALUATIONS: usize = 1_200_000;
const HZ: f64 = 60.;
const MAX_MORPH_CORNERS: usize = 4_000_000; // Dense renderer spans, ~92 MiB of delta pairs.

struct Morph<'a> {
    channel: &'a ufbx::BlendChannel,
    shape: &'a ufbx::BlendShape,
    name: String,
    semantic: Option<String>,
}
type MorphSlots = BTreeMap<u32, Vec<usize>>;

fn collect_morphs<'a>(scene: &'a ufbx::Scene, warnings: &mut Vec<String>) -> (Vec<Morph<'a>>, MorphSlots) {
    let mut morphs = Vec::new();
    let mut slots: MorphSlots = BTreeMap::new();
    let mut remaining = MAX_MORPH_CORNERS;
    let mut unsupported = 0;
    let mut limited = 0;
    for source in &scene.meshes {
        let corners = source.num_triangles.saturating_mul(3).saturating_mul(source.element.instances.len());
        if corners == 0 { continue; }
        let mut seen = BTreeSet::new();
        for deformer in &source.blend_deformers {
            for channel in &deformer.channels {
                if !seen.insert(channel.element.typed_id) { continue; }
                let Some(key) = channel.keyframes.get(0).filter(|key| {
                    channel.keyframes.len() == 1 && (key.target_weight - 1.).abs() < 1e-6
                }) else {
                    unsupported += 1;
                    continue;
                };
                let shape = &*key.shape;
                let count = shape.num_offsets;
                if count == 0 || !channel.weight.is_finite()
                    || shape.offset_vertices.len() != count || shape.position_offsets.len() != count
                    || (!shape.normal_offsets.is_empty() && shape.normal_offsets.len() != count)
                    || !shape.offset_vertices.iter().all(|&i| (i as usize) < source.num_vertices)
                    || !shape.position_offsets.iter().chain(shape.normal_offsets.iter()).all(|&v| {
                        let v = v3(v);
                        v.is_finite() && v.abs().max_element() < 1e8
                    })
                {
                    unsupported += 1;
                    continue;
                }
                if morphs.len() == crate::mouth::RAW_MORPH_LIMIT || corners > remaining {
                    limited += 1;
                    continue;
                }
                remaining -= corners;
                let raw = channel.element.name.as_ref();
                let authored = if raw.trim().is_empty() { shape.element.name.as_ref() } else { raw };
                let semantic = (!authored.trim().is_empty() && authored.len() <= 256
                    && !authored.chars().any(char::is_control)).then(|| authored.to_owned());
                let name = crate::mouth::clean_raw_name(authored);
                let name = if name.is_empty() { format!("FBX Blend Shape {}", morphs.len() + 1) } else { name };
                slots.entry(source.element.typed_id).or_default().push(morphs.len());
                morphs.push(Morph { channel, shape, name, semantic });
            }
        }
    }
    if unsupported > 0 {
        warnings.push(format!("FBX: skipped {unsupported} unsupported blend-shape channels (progressive, non-unit or invalid targets)"));
    }
    if limited > 0 {
        warnings.push(format!("FBX: skipped {limited} blend shapes beyond the morph budget"));
    }
    (morphs, slots)
}

fn build_morphs(morphs: &[Morph<'_>], slots: &[usize], control_points: &[u32]) -> Vec<Vec<[Vec3; 2]>> {
    let mut overrides = vec![Vec::new(); crate::mouth::MORPH_COUNT + morphs.len()];
    for &slot in slots {
        let shape = morphs[slot].shape;
        overrides[crate::mouth::MORPH_COUNT + slot] = control_points.iter().map(|&point| {
            let index = ufbx::get_blend_shape_offset_index(shape, point as usize) as usize;
            if index >= shape.num_offsets { return [Vec3::ZERO; 2]; }
            [v3(shape.position_offsets[index]), shape.normal_offsets.get(index).copied().map_or(Vec3::ZERO, v3)]
        }).collect();
    }
    overrides
}

fn v3(v: ufbx::Vec3) -> Vec3 { Vec3::new(v.x as f32, v.y as f32, v.z as f32) }
fn matrix(m: &ufbx::Matrix) -> Mat4 {
    Mat4::from_cols_array(&[
        m.m00 as f32, m.m10 as f32, m.m20 as f32, 0.,
        m.m01 as f32, m.m11 as f32, m.m21 as f32, 0.,
        m.m02 as f32, m.m12 as f32, m.m22 as f32, 0.,
        m.m03 as f32, m.m13 as f32, m.m23 as f32, 1.,
    ])
}

fn pose(t: ufbx::Transform) -> Result<Pose> {
    let location = v3(t.translation);
    let scale = v3(t.scale);
    let q = t.rotation;
    let rotation = Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32);
    ensure!(
        location.is_finite() && location.abs().max_element() < 1e8
            && scale.is_finite() && scale.abs().min_element() > 1e-8 && scale.abs().max_element() < 1e8
            && rotation.is_finite() && rotation.length_squared() > 1e-8,
        "FBX transform is non-finite, singular or out of range"
    );
    Ok(Pose { matrix: None, location, rotation: rotation.normalize(), scale })
}

fn append_channel(
    out: &mut Vec<Channel>, node: usize, kind: Property, times: &[f32],
    mut values: Vec<Vec4>, rest: Vec4, budget: &mut usize,
) -> Result<()> {
    // Retarget recipes need no channels that are unchanged from bind. Do keep
    // a one-key channel for a take with a different, constant starting pose.
    let equal = |a: Vec4, b: Vec4| match kind {
        Property::Rotation => a.abs_diff_eq(b, 1e-6) || a.abs_diff_eq(-b, 1e-6),
        _ => a.abs_diff_eq(b, 1e-6),
    };
    let first = values[0];
    let constant = values.iter().all(|&value| equal(value, first));
    if constant {
        if equal(first, rest) { return Ok(()); }
        values.truncate(1);
    }
    *budget = budget.checked_sub(values.len()).context("FBX animation exceeds the key budget")?;
    out.push(Channel {
        node, kind, interpolation: Interpolation::Linear,
        times: times[..values.len()].to_vec(), values,
    });
    Ok(())
}

fn takes(
    scene: &ufbx::Scene, nodes: &[&ufbx::Node], rest: &[Pose], morphs: &[Morph<'_>],
    warnings: &mut Vec<String>,
) -> Result<Vec<Clip>> {
    ensure!(scene.anim_stacks.len() <= MAX_TAKES, "FBX contains more than 32 animation takes");
    let mut remaining = MAX_EVALUATIONS;
    let mut budget = MAX_KEYS;
    let mut clips = Vec::new();
    let mut invalid_weight_tracks = 0;
    for stack in &scene.anim_stacks {
        let start = stack.time_begin;
        let end = stack.time_end;
        let duration = end - start;
        ensure!(start.is_finite() && end.is_finite() && (0. ..=7200.).contains(&duration),
            "Invalid FBX animation span");
        if duration <= 1e-6 { continue; }
        let steps = (duration * HZ).ceil() as usize;
        let frames = steps + 1;
        remaining = remaining.checked_sub(frames.saturating_mul(nodes.len() + morphs.len()))
            .context("FBX animation exceeds the sampling budget; split large takes before importing")?;
        let times: Vec<_> = (0..=steps).map(|step| (duration * step as f64 / steps as f64) as f32).collect();
        let mut channels = Vec::new();
        for (index, (&node, reference)) in nodes.iter().zip(rest).enumerate() {
            // ufbx inserts an artificial scene root for axis/unit conversion;
            // this transform is stable and must not be re-evaluated as a bone.
            if node.is_root { continue; }
            let mut translations = Vec::with_capacity(frames);
            let mut rotations = Vec::with_capacity(frames);
            let mut scales = Vec::with_capacity(frames);
            for step in 0..=steps {
                let time = start + duration * step as f64 / steps as f64;
                let value = pose(ufbx::evaluate_transform(&stack.anim, node, time))?;
                translations.push(value.location.extend(0.));
                rotations.push(Vec4::from_array(value.rotation.to_array()));
                scales.push(value.scale.extend(0.));
            }
            append_channel(&mut channels, index, Property::Translation, &times,
                translations, reference.location.extend(0.), &mut budget)?;
            append_channel(&mut channels, index, Property::Rotation, &times,
                rotations, Vec4::from_array(reference.rotation.to_array()), &mut budget)?;
            append_channel(&mut channels, index, Property::Scale, &times,
                scales, reference.scale.extend(0.), &mut budget)?;
        }
        let mut raw_morphs = Vec::new();
        for (slot, morph) in morphs.iter().enumerate() {
            let values: Option<Vec<_>> = (0..=steps).map(|step| {
                let time = start + duration * step as f64 / steps as f64;
                let weight = ufbx::evaluate_blend_weight(&stack.anim, morph.channel, time);
                weight.is_finite().then(|| Vec4::X * weight.clamp(0., 1.) as f32)
            }).collect();
            if let Some(values) = values {
                let rest = Vec4::X * morph.channel.weight.clamp(0., 1.) as f32;
                append_channel(&mut raw_morphs, slot, Property::MorphTargetWeights, &times, values, rest, &mut budget)?;
            } else {
                invalid_weight_tracks += 1;
            }
        }
        if !channels.is_empty() || !raw_morphs.is_empty() {
            let title = stack.element.name.as_ref();
            let name = if title.trim().is_empty() {
                format!("FBX Take {}", clips.len() + 1)
            } else {
                title.chars().filter(|c| !c.is_control()).take(120).collect()
            };
            clips.push(Clip { name, duration: duration as f32, channels, raw_morphs });
        }
    }
    if invalid_weight_tracks > 0 {
        warnings.push(format!("FBX: skipped {invalid_weight_tracks} non-finite animated blend-shape tracks"));
    }
    Ok(clips)
}

fn mesh_skin(
    node: &ufbx::Node,
    deformer: &ufbx::SkinDeformer,
    mapping: &BTreeMap<u32, usize>,
) -> Result<Skin> {
    ensure!(matches!(deformer.skinning_method, ufbx::SkinningMethod::Linear | ufbx::SkinningMethod::Rigid),
        "FBX dual-quaternion skinning is unsupported; export with linear skinning");
    let mut joints = Vec::with_capacity(deformer.clusters.len() + 1);
    let mut inverse_bind = Vec::with_capacity(joints.capacity());
    for cluster in &deformer.clusters {
        let bone = cluster.bone_node.as_deref().context("FBX skin cluster has no linked bone")?;
        joints.push(mapping[&bone.element.typed_id]);
        inverse_bind.push(matrix(&cluster.geometry_to_bone));
    }
    // An unweighted point follows its mesh node, as in the ufbx evaluator.
    joints.push(mapping[&node.element.typed_id]);
    inverse_bind.push(matrix(&node.geometry_to_node));
    ensure!(inverse_bind.iter().all(|m| m.is_finite() && m.inverse().is_finite()),
        "Invalid or singular FBX skin bind matrix");
    Ok(Skin { joints, inverse_bind })
}

fn point_influence(
    mesh: &ufbx::Mesh, skin: &ufbx::SkinDeformer, index: usize, fallback: Vec3,
) -> Result<Influence> {
    let control_point = *mesh.vertex_indices.get(index).context("Missing FBX control point index")? as usize;
    let point = skin.vertices.get(control_point).context("Missing FBX skin vertex")?;
    let begin = point.weight_begin as usize;
    let count = point.num_weights as usize;
    ensure!(begin.checked_add(count).is_some_and(|end| end <= skin.weights.len()), "Invalid FBX skin weight range");
    let mut joints = [0_u16; 4];
    let mut weights = [0.; 4];
    // ufbx sorts its control-point weights strongest first.
    for k in 0..count.min(4) {
        let weight = skin.weights[begin + k];
        ensure!((weight.cluster_index as usize) < skin.clusters.len()
            && weight.weight.is_finite() && weight.weight >= 0.,
            "Invalid FBX skin weight");
        joints[k] = weight.cluster_index as u16;
        weights[k] = weight.weight as f32;
    }
    let sum: f32 = weights.iter().sum();
    ensure!(sum.is_finite(), "Invalid FBX weight sum");
    if sum > 1e-8 {
        for weight in &mut weights { *weight /= sum; }
    } else {
        joints[0] = skin.clusters.len() as u16;
        weights[0] = 1.;
    }
    let position = v3(mesh.vertex_position[index]);
    ensure!(position.is_finite() && position.abs().max_element() < 1e12,
        "Invalid FBX skin input vertex");
    let normal = if mesh.vertex_normal.exists { v3(mesh.vertex_normal[index]).normalize_or_zero() } else { Vec3::ZERO };
    Ok(Influence { position, normal: if normal == Vec3::ZERO { fallback } else { normal }, joints, weights })
}

impl Rig {
    pub(crate) fn read_native_fbx(scene: &ufbx::Scene, mesh: &mut crate::mesh::Mesh) -> Result<Option<Self>> {
        let skinned = scene.meshes.iter().any(|mesh| !mesh.skin_deformers.is_empty());
        let (morphs, morph_slots) = collect_morphs(scene, &mut mesh.warnings);
        let deformable = skinned || !morphs.is_empty();
        if !deformable && (!scene.meshes.is_empty() || scene.bones.is_empty() || scene.anim_stacks.is_empty()) {
            return Ok(None);
        }
        let mut retained = BTreeSet::new();
        let mut eligible = BTreeSet::new();
        let mut palette = 0;
        let mut add = |mut node: &ufbx::Node| {
            loop {
                if !retained.insert(node.element.typed_id) { break; }
                let Some(parent) = node.parent.as_deref() else { break; };
                node = parent;
            }
        };
        for node in &scene.nodes {
            if node.bone.is_some() {
                eligible.insert(node.element.typed_id);
                add(node);
            }
            if node.mesh.as_deref().is_some_and(|mesh| mesh.skin_deformers.is_empty()
                && morph_slots.contains_key(&mesh.element.typed_id))
            {
                add(node);
                palette += 1;
                ensure!(palette <= MAX_PALETTE, "FBX exceeds the joint palette budget");
            }
            if let Some(source) = node.mesh.as_deref().filter(|m| !m.skin_deformers.is_empty()) {
                ensure!(source.skin_deformers.len() == 1, "FBX mesh uses multiple skin deformers");
                add(node);
                let skin = &source.skin_deformers[0];
                ensure!(!skin.clusters.is_empty(), "FBX skin has no bone clusters");
                palette += skin.clusters.len() + 1;
                ensure!(palette <= MAX_PALETTE, "FBX exceeds the joint palette budget");
                for cluster in &skin.clusters {
                    let bone = cluster.bone_node.as_deref().context("FBX skin cluster has no linked bone")?;
                    eligible.insert(bone.element.typed_id);
                    add(bone);
                }
            }
        }
        ensure!(retained.len() <= MAX_NODES, "FBX has too many skeleton and ancestor nodes");
        let mut nodes: Vec<&ufbx::Node> = scene.nodes.iter()
            .filter(|n| retained.contains(&n.element.typed_id)).map(|n| &**n).collect();
        nodes.sort_unstable_by_key(|n| (n.node_depth, n.element.typed_id));
        ensure!(nodes.iter().all(|node| node.inherit_mode == ufbx::InheritMode::Normal),
            "Unsupported FBX inherit-scale mode; bake transforms to plain TRS");
        let mapping: BTreeMap<_, _> = nodes.iter().enumerate().map(|(i, n)| (n.element.typed_id, i)).collect();
        let parents = nodes.iter().map(|n| n.parent.as_deref().map(|p| mapping[&p.element.typed_id])).collect();
        let local = nodes.iter().map(|n| pose(n.local_transform)).collect::<Result<Vec<_>>>()?;
        let node_names: Vec<String> = nodes.iter().map(|n| n.element.name.chars().take(256).collect()).collect();
        let candidates = nodes.iter().enumerate().filter(|(_, n)| eligible.contains(&n.element.typed_id))
            .map(|(index, _)| (index, Some(node_names[index].as_str())));
        let humanoid = clip_retarget::bindings(&serde_json::Value::Null, candidates)?;
        let clips = takes(scene, &nodes, &local, &morphs, &mut mesh.warnings)?;
        if !deformable {
            ensure!(!clips.is_empty() && !humanoid.is_empty(),
                "FBX contains no supported humanoid motion and no mesh");
        }
        let mut skins = Vec::new();
        let mut spans = Vec::new();
        let mut trimmed_influences = false;
        for node in &scene.nodes {
            let Some(source) = node.mesh.as_deref() else { continue; };
            let deformer = source.skin_deformers.get(0);
            let slots = morph_slots.get(&source.element.typed_id);
            if deformer.is_none() && slots.is_none() {
                crate::import::ufbx_node_triangles(node, &mut mesh.vertices, |_, _| Ok(()))?;
                continue;
            }
            trimmed_influences |= deformer.is_some_and(|skin| skin.max_weights_per_vertex > 4);
            let first = mesh.vertices.len();
            let mut vertices = Vec::new();
            let mut control_points = Vec::new();
            crate::import::ufbx_node_triangles(node, &mut mesh.vertices, |indices, _| {
                let [a, b, c] = indices.map(|i| v3(source.vertex_position[i]));
                let fallback = (b - a).cross(c - a).normalize_or_zero();
                for index in indices {
                    let influence = if let Some(deformer) = deformer {
                        point_influence(source, deformer, index, fallback)?
                    } else {
                        let position = v3(source.vertex_position[index]);
                        let normal = if source.vertex_normal.exists {
                            v3(source.vertex_normal[index]).normalize_or_zero()
                        } else { fallback };
                        Influence { position, normal, joints: [0; 4], weights: [1., 0., 0., 0.] }
                    };
                    vertices.push(influence);
                    if slots.is_some() { control_points.push(source.vertex_indices[index]); }
                }
                Ok(())
            })?;
            if !vertices.is_empty() {
                let skin = skins.len();
                skins.push(if let Some(deformer) = deformer {
                    mesh_skin(node, deformer, &mapping)?
                } else {
                    // A rigid span lets an otherwise static FBX use the same
                    // CPU/GPU blend-shape and Sequencer pipeline as a skin.
                    Skin {
                        joints: vec![mapping[&node.element.typed_id]],
                        inverse_bind: vec![matrix(&node.geometry_to_node)],
                    }
                });
                let deltas = slots.map_or_else(Vec::new, |slots| build_morphs(&morphs, slots, &control_points));
                spans.push(Span { first, skin, vertices, morphs: deltas });
            }
        }
        ensure!(!deformable || !skins.is_empty(), "FBX contains no supported deformable triangles");
        if trimmed_influences {
            mesh.warnings.push("FBX: renormalized the four strongest skin weights per control point".into());
        }
        let mut raw_rest = [0.; crate::mouth::RAW_MORPH_LIMIT];
        for (weight, morph) in raw_rest.iter_mut().zip(&morphs) {
            *weight = morph.channel.weight.clamp(0., 1.) as f32;
        }
        let mut rig = Rig {
            node_names, local, order: (0..nodes.len()).collect(), parents, skins, spans,
            source: mesh.vertices.clone(), embedded_count: clips.len(), clips, humanoid,
            constraints: Default::default(), springs: Default::default(),
            vrm_humanoid: false, bvh_source: false, binary_morphs: [false; crate::mouth::MORPH_COUNT],
            raw_names: morphs.iter().map(|m| m.name.clone()).collect(),
            raw_semantic_names: morphs.iter().map(|m| m.semantic.clone()).collect(),
            raw_rest, blink_rules: Default::default(),
            face_bones: Default::default(), body_pose: Default::default(), left_arm: None, right_arm: None,
            legs: [None; 2], grounded_soles: [None; 2],
        };
        if deformable {
            // Unanimated actors use the same skin rest pose and morph defaults.
            let rest = rig.pose(None, 0., 24).context("Could not evaluate the native FBX rest pose")?;
            mesh.vertices.clone_from(&rest);
            rig.source = rest;
        }
        Ok(Some(rig))
    }
}
