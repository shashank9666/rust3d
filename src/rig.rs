//! Bounded glTF joint and embedded transform-clip evaluator for animated meshes.
use crate::{clip_retarget::{self, Bindings, RestJoint}, mesh::Vertex};
use anyhow::{ensure, Context, Result};
use glam::{Mat4, Quat, Vec3, Vec4};
use gltf::animation::{util::ReadOutputs, Interpolation, Property};


#[cfg(test)]
pub(crate) fn test_vrma_source(path: &std::path::Path) -> Result<()> {
    use serde_json::{json, Map, Value};
    let bones = [
        ("hips", None, [0., 1., 0.]),
        ("spine", Some(0), [0., 0.3, 0.]),
        ("head", Some(1), [0., 0.4, 0.]),
        ("leftUpperArm", Some(1), [0.15, 0.25, 0.]),
        ("leftLowerArm", Some(3), [0.25, 0., 0.]),
        ("leftHand", Some(4), [0.2, 0., 0.]),
        ("rightUpperArm", Some(1), [-0.15, 0.25, 0.]),
        ("rightLowerArm", Some(6), [-0.25, 0., 0.]),
        ("rightHand", Some(7), [-0.2, 0., 0.]),
        ("leftUpperLeg", Some(0), [0.1, 0., 0.]),
        ("leftLowerLeg", Some(9), [0., -0.5, 0.]),
        ("leftFoot", Some(10), [0., -0.5, 0.]),
        ("rightUpperLeg", Some(0), [-0.1, 0., 0.]),
        ("rightLowerLeg", Some(12), [0., -0.5, 0.]),
        ("rightFoot", Some(13), [0., -0.5, 0.]),
    ];
    let mut nodes = Vec::new();
    let mut roles = Map::new();
    for (i, (_, _, position)) in bones.iter().enumerate() {
        let children: Vec<_> = bones.iter().enumerate()
            .filter_map(|(j, bone)| (bone.1 == Some(i)).then_some(j)).collect();
        let mut node = json!({"name":format!("marker_{i}"), "translation":position});
        if !children.is_empty() { node["children"] = json!(children); }
        nodes.push(node);
        roles.insert(bones[i].0.to_owned(), json!({"node":i}));
    }
    let times = [0., 1.];
    let rotations = [
        Quat::IDENTITY.to_array(),
        Quat::from_rotation_z(0.85).to_array(),
    ];
    let translations = [[0., 1., 0.], [0.25, 1., 0.]];
    let mut data = Vec::new();
    for x in times.into_iter().chain(rotations.into_iter().flatten()).chain(translations.into_iter().flatten()) {
        data.extend(x.to_le_bytes());
    }
    let metadata = json!({
        "asset":{"version":"2.0"},
        "scene":0, "scenes":[{"nodes":[0]}], "nodes":nodes,
        "extensionsUsed":["VRMC_vrm_animation"], "extensionsRequired":["VRMC_vrm_animation"],
        "extensions":{"VRMC_vrm_animation":{"specVersion":"1.0","humanoid":{"humanBones":Value::Object(roles)}}},
        "buffers":[{"byteLength":data.len()}],
        "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":8},
            {"buffer":0,"byteOffset":8,"byteLength":32},
            {"buffer":0,"byteOffset":40,"byteLength":24}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]},
            {"bufferView":1,"componentType":5126,"count":2,"type":"VEC4"},
            {"bufferView":2,"componentType":5126,"count":2,"type":"VEC3"}
        ],
        "animations":[{
            "name":"Greeting",
            "samplers":[{"input":0,"output":1,"interpolation":"LINEAR"},{"input":0,"output":2,"interpolation":"LINEAR"}],
            "channels":[{"sampler":0,"target":{"node":4,"path":"rotation"}},
                        {"sampler":1,"target":{"node":0,"path":"translation"}}]
        }]
    });
    let document = gltf::binary::Glb {
        header: gltf::binary::Header { magic: *b"glTF", version: 2, length: 0 },
        json: serde_json::to_vec(&metadata)?.into(),
        bin: Some(data.into()),
    };
    std::fs::write(path, document.to_vec()?)?;
    Ok(())
}

#[test]
fn vrma_rest_space_body_clip_and_optional_hip_travel_survive_project_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(dir.path())?;
    let motion = dir.path().join("greeting.vrma");
    let avatar = dir.path().join("hand.vrm");
    test_vrma_source(&motion)?;
    test_hand_avatar(&avatar)?;
    let source = project.import(&motion)?;
    let target = project.import(&avatar)?;
    assert!(project.assets[source].animation_only());
    assert!(project.assets[source].mesh.vertices.is_empty());
    assert!(project.place(source).is_err());
    assert!(project.install_retargeted_clip(source, target, 0, false).is_err());
    let actor = project.place(target)?;
    let installed = project.install_retargeted_clip(target, source, 0, false)?;
    assert_eq!(project.install_retargeted_clip(target, source, 0, false)?, installed);
    let playback = Playback { repeat: false, ..Playback::new(installed) };
    project.actors[actor].animation_sections = vec![Section { playback, end: 25 }];

    let hip_avatar = dir.path().join("hips.vrm");
    face_bones::test_avatar(&hip_avatar)?;
    let bytes = std::fs::read(&hip_avatar)?;
    let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
    let mut json: serde_json::Value = serde_json::from_slice(&glb.json)?;
    json["nodes"][1]["translation"] = serde_json::json!([0.,2.,0.]);
    glb.json = serde_json::to_vec(&json)?.into();
    std::fs::write(&hip_avatar, glb.to_vec()?)?;
    let hip_target = project.import(&hip_avatar)?;
    let travel = project.install_retargeted_clip(hip_target, source, 0, true)?;
    let hip_actor = project.place(hip_target)?;
    let hip_play = Playback { repeat: false, ..Playback::new(travel) };
    project.actors[hip_actor].animation_sections = vec![Section { playback: hip_play, end: 25 }];
    project.save()?;
    std::fs::remove_file(&motion)?;
    let reopened = crate::project::Project::open_existing(project.root.as_path())?;
    let rig = reopened.assets[target].mesh.rig.as_ref().unwrap();
    assert_eq!(rig.clips[installed].name, "VRM Animation: Greeting");
    let positions = |time| rig.skin_sample(reopened.actors[actor].rig_sample(rig, time, 24))
        .unwrap().iter().map(|v| v.position).collect::<Vec<_>>();
    assert_ne!(positions(0.), positions(24.), "VRMA rotation must drive the target skin");
    assert_ne!(positions(0.), positions(12.), "VRMA must interpolate through the target clip");
    let rig = reopened.assets[hip_target].mesh.rig.as_ref().unwrap();
    let point = |time| rig.joint_position(reopened.actors[hip_actor].rig_sample(rig, time, 24), 1).unwrap();
    assert!((point(24.) - point(0.) - Vec3::new(0.5,0.,0.)).length() < 1e-5,
        "hip motion must scale from the source rest height to the target rest height");
    Ok(())
}

#[test]
fn vrma_rejects_renamed_avatar() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("not-motion.vrma");
    test_hand_avatar(&path)?;
    assert!(format!("{:#}", crate::import::load(&path).unwrap_err()).contains("VRMC_vrm_animation"));
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_hand_avatar(path: &std::path::Path) -> Result<()> {
    use serde_json::json;
    let mut glb =
        gltf::binary::Glb::from_slice(include_bytes!("../fixtures/import/two-joint-arm.glb"))?;
    let mut v: serde_json::Value = serde_json::from_slice(&glb.json)?;
    v["nodes"][2]["children"] = json!([3]);
    v["nodes"].as_array_mut().unwrap().push(json!({
        "name":"Hand", "translation":[0,0.75,0]
    }));
    v["skins"][0]["joints"] = json!([1, 2, 3]);
    let data = glb.bin.as_mut().unwrap().to_mut();
    let offset = data.len();
    data.extend_from_within(312..440);
    for n in Mat4::from_translation(-1.5 * Vec3::Y).to_cols_array() {
        data.extend(n.to_le_bytes());
    }
    v["buffers"][0]["byteLength"] = json!(data.len());
    v["bufferViews"][5]["byteOffset"] = json!(offset);
    v["bufferViews"][5]["byteLength"] = json!(192);
    v["accessors"][5]["count"] = json!(3);
    v["extensionsUsed"] = json!(["VRMC_vrm"]);
    v["extensions"] = json!({"VRMC_vrm":{"specVersion":"1.0","humanoid":{"humanBones":{
        "leftUpperArm":{"node":1},"leftLowerArm":{"node":2},"leftHand":{"node":3}
    }}}});
    glb.json = serde_json::to_vec(&v)?.into();
    std::fs::write(path, glb.to_vec()?)?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_foot_avatar(path: &std::path::Path) -> Result<()> {
    use serde_json::json;
    test_hand_avatar(path)?;
    let bytes = std::fs::read(path)?;
    let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
    let mut value: serde_json::Value = serde_json::from_slice(&glb.json)?;
    value["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"] = json!({
        "leftUpperLeg":{"node":1},"leftLowerLeg":{"node":2},"leftFoot":{"node":3}
    });
    glb.json = serde_json::to_vec(&value)?.into();
    std::fs::write(path, glb.to_vec()?)?;
    Ok(())
}

#[test]
fn translated_and_rotated_character_preserves_world_ankle_through_subframes() -> Result<()> {
    use crate::{pose_ik::{Foot, FootKey}, project::Project};
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("foot.vrm");
    test_foot_avatar(&source)?;
    let mut project = Project::open(dir.path())?;
    let asset = project.import(&source)?;
    let index = project.place(asset)?;
    let actor = &mut project.actors[index];
    let anchor = Vec3::new(0.24, 1.18, 0.15);
    actor.foot_keys.insert(Foot::Left, [(0, FootKey::Plant(anchor)), (4, FootKey::Release)].into());
    project.save()?;
    let mut reopened = Project::open(&project.root)?;
    let rig = reopened.assets[asset].mesh.rig.clone().context("missing rig")?;
    assert!(rig.supports_foot(Foot::Left));
    assert!(!rig.supports_foot(Foot::Right));
    let actor = &mut reopened.actors[index];
    for frame in [0., 0.5, 1., 2.5, 3.99, 4.] {
        actor.position.x = frame * 0.12;
        actor.rotation.y = frame * 12.;
        let world = actor.transform();
        let mut sample = actor.rig_sample(&rig, frame, 24);
        let original = world.transform_point3(rig.foot_position(sample, Foot::Left).unwrap());
        actor.apply_foot_plants(&mut sample, frame, || world);
        let solved = world.transform_point3(rig.foot_position(sample, Foot::Left).unwrap());
        if frame < 4. {
            assert!(solved.distance(anchor) < 1e-4, "frame {frame}: {solved:?}");
            assert!(original.distance(anchor) > 0.1);
        } else {
            assert_eq!(solved, original);
        }
    }
    Ok(())
}

#[test]
fn oriented_foot_preserves_world_tilt_during_turn_and_fades_to_clip() -> Result<()> {
    use crate::{pose_ik::{Foot, FootKey}, project::Project};
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("oriented-foot.vrm");
    test_foot_avatar(&source)?;
    let mut project = Project::open(dir.path())?;
    let asset = project.import(&source)?;
    let index = project.place(asset)?;
    let position = Vec3::new(0.22, 1.19, 0.14);
    let rotation = Quat::from_rotation_x(0.29) * Quat::from_rotation_y(0.34);
    project.actors[index].foot_keys.insert(Foot::Left, [
        (0, FootKey::Oriented { position, rotation }),
        (3, FootKey::BlendOut),
    ].into());
    project.save()?;
    let scene = Project::open(&project.root)?;
    let rig = scene.assets[asset].mesh.rig.as_ref().context("missing rig")?;
    let mut actor = scene.actors[index].clone();
    for frame in [0., 0.5, 1.75, 2.99, 3.] {
        actor.position.x = frame * 0.12;
        actor.rotation.y = frame * 12.;
        actor.scale = 1.1;
        let world = actor.transform();
        let sample = actor.evaluated_rig_sample(rig, frame, 24, || world);
        let solved = world * rig.foot_transform(sample, Foot::Left).unwrap();
        assert!(solved.w_axis.truncate().distance(position) < 2e-4, "frame {frame}");
        assert!(similarity_rotation(solved).unwrap().dot(rotation).abs() > 0.9999);
    }
    let world = actor.transform();
    let pose = |frame, planted| {
        let sample = if planted { actor.evaluated_rig_sample(rig, frame, 24, || world) }
                     else { actor.rig_sample(rig, frame, 24) };
        world * rig.foot_transform(sample, Foot::Left).unwrap()
    };
    let orientation = |frame, planted| similarity_rotation(pose(frame, planted)).unwrap();
    let half = pose(5., true).w_axis.truncate();
    let rest = pose(5., false).w_axis.truncate();
    assert!(half.distance(position.lerp(rest, 0.5)) < 2e-4);
    assert!(orientation(6.999, true).dot(orientation(6.999, false)).abs() > 0.9999);
    assert_eq!(pose(7., true), pose(7., false));
    actor.position.x = 25.;
    let world = actor.transform();
    let reached = actor.evaluated_rig_sample(rig, 1., 24, || world);
    let plain = actor.rig_sample(rig, 1., 24);
    assert_eq!(rig.foot_transform(reached, Foot::Left), rig.foot_transform(plain, Foot::Left));
    Ok(())
}

#[test]
fn left_hand_rotation_reaches_target_without_stretching_the_rig() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("hand.vrm");
    test_hand_avatar(&source)?;
    let mesh = crate::import::load(&source)?;
    let rig = mesh.rig.context("missing fixture rig")?;
    let [upper, lower, hand] = rig.left_arm.context("no semantic arm")?;
    let mut local = rig.local.clone();
    let globals = rig.global_poses(&local);
    let target = Vec3::new(0.65, 1.1, 0.15);
    rig.apply_left_hand(&mut local, &globals, target, None, 1.0)
        .context("hand solve")?;
    let result = rig.global_poses(&local);
    let pos = |ms: &[Mat4], i: usize| ms[i].w_axis.truncate();
    assert!(pos(&result, hand).distance(target) < 1e-5);
    assert_eq!(pos(&globals, upper), pos(&result, upper));
    for (a, b) in [(upper, lower), (lower, hand)] {
        assert!(
            (pos(&result, a).distance(pos(&result, b))
                - pos(&globals, a).distance(pos(&globals, b)))
            .abs()
                < 1e-5
        );
    }
    Ok(())
}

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


#[cfg(test)]
pub(crate) fn test_retarget_pair(
    folder: &std::path::Path,
) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    use serde_json::json;
    let source = folder.join("source.glb");
    let mut glb = gltf::binary::Glb::from_slice(include_bytes!("../fixtures/import/two-joint-arm.glb"))?;
    let mut metadata: serde_json::Value = serde_json::from_slice(&glb.json)?;
    metadata["nodes"][1]["name"] = json!("mixamorig:LeftArm");
    metadata["nodes"][2]["name"] = json!("mixamorig:LeftForeArm");
    glb.json = serde_json::to_vec(&metadata)?.into();
    std::fs::write(&source, glb.to_vec()?)?;
    let target = folder.join("target.vrm");
    test_hand_avatar(&target)?;
    let bytes = std::fs::read(&target)?;
    let mut avatar = gltf::binary::Glb::from_slice(&bytes)?;
    let mut metadata: serde_json::Value = serde_json::from_slice(&avatar.json)?;
    metadata.as_object_mut().unwrap().remove("animations");
    metadata["nodes"][2]["rotation"] = json!(Quat::from_rotation_y(0.38).to_array());
    avatar.json = serde_json::to_vec(&metadata)?.into();
    std::fs::write(&target, avatar.to_vec()?)?;
    Ok((source, target))
}

#[test]
fn retargeted_rotation_clip_deforms_vrm_and_restores_sequencer_section() -> Result<()> {
    use crate::project::Project;
    let dir = tempfile::tempdir()?;
    let (source, target) = test_retarget_pair(dir.path())?;
    let mut project = Project::create(dir.path(), "Retargeted")?;
    let target = project.import(&target)?;
    let source = project.import(&source)?;
    let actor = project.place(target)?;
    let index = project.install_retargeted_clip(target, source, 0, false)?;
    assert_eq!(project.install_retargeted_clip(target, source, 0, false)?, index);
    assert!(project.install_retargeted_clip(target, source, 999, false).is_err());
    let section = Section {
        playback: Playback { start_frame: 12, repeat: false, ..Playback::new(index) },
        end: 60,
    };
    project.actors[actor].animation_sections.push(section);
    project.save()?;
    let measure = |project: &Project| -> Result<Vec<[f32; 3]>> {
        let rig = project.assets[target].mesh.rig.as_ref().context("missing VRM rig")?;
        assert_eq!(rig.clips[index].name, "Retargeted: Arm Test");
        assert_eq!(rig.clips[index].channels[0].node, 2);
        assert_eq!(rig.clips[index].channels.len(), 1);
        let sections = &project.actors[actor].animation_sections;
        assert_eq!(sections, &[section]);
        let start = rig.pose(None, 0., 24).context("bind pose")?;
        let during = rig.skin_sample(rig.sample(None, sections, 36., 24)).context("retargeted pose")?;
        assert!(start.iter().zip(&during).any(|(a,b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) > 0.3));
        Ok(during.iter().map(|vertex| vertex.position).collect())
    };
    assert_eq!(measure(&project)?, measure(&Project::open(&project.root)?)?);
    Ok(())
}


#[cfg(test)]
pub(crate) fn test_retarget_pair_with_motion(
    folder: &std::path::Path,
) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    use serde_json::json;
    let (source, target) = test_retarget_pair(folder)?;
    let bytes = std::fs::read(&source)?;
    let mut glb = gltf::binary::Glb::from_slice(&bytes)?;
    let mut metadata: serde_json::Value = serde_json::from_slice(&glb.json)?;
    metadata["nodes"][1]["name"] = json!("mixamorig:Hips");
    metadata["nodes"][1]["translation"] = json!([0., 0.1, 0.]);
    metadata["nodes"].as_array_mut().unwrap().push(json!({"scale":[2.,2.,2.],"children":[1]}));
    metadata["scenes"][0]["nodes"] = json!([0,3]);
    let data = glb.bin.as_mut().unwrap().to_mut();
    let offset = data.len();
    for x in [0.0_f32, 0.4, 0.8] {
        for value in [x, 0.1, 0.0] { data.extend(value.to_le_bytes()); }
    }
    metadata["buffers"][0]["byteLength"] = json!(data.len());
    let views = metadata["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":36}));
    let accessors = metadata["accessors"].as_array_mut().unwrap();
    let accessor = accessors.len();
    accessors.push(json!({"bufferView":view,"componentType":5126,"count":3,"type":"VEC3"}));
    metadata["animations"][0]["channels"].as_array_mut().unwrap().push(
        json!({"sampler":1,"target":{"node":1,"path":"translation"}}));
    metadata["animations"][0]["samplers"].as_array_mut().unwrap().push(
        json!({"input":6,"output":accessor,"interpolation":"LINEAR"}));
    glb.json = serde_json::to_vec(&metadata)?.into();
    std::fs::write(&source, glb.to_vec()?)?;

    let bytes = std::fs::read(&target)?;
    let mut vrm = gltf::binary::Glb::from_slice(&bytes)?;
    let mut metadata: serde_json::Value = serde_json::from_slice(&vrm.json)?;
    metadata["nodes"][1]["translation"] = json!([0., 0.35, 0.]);
    let bones = metadata.pointer_mut("/extensions/VRMC_vrm/humanoid/humanBones")
        .unwrap().as_object_mut().unwrap();
    bones.remove("leftUpperArm");
    bones.insert("hips".into(), json!({"node":1}));
    vrm.json = serde_json::to_vec(&metadata)?.into();
    std::fs::write(&target, vrm.to_vec()?)?;
    Ok((source, target))
}

#[test]
fn retargeted_hip_motion_is_optional_and_survives_reopen() -> Result<()> {
    use crate::project::Project;
    let dir = tempfile::tempdir()?;
    let (source, target) = test_retarget_pair_with_motion(dir.path())?;
    let mut project = Project::create(dir.path(), "Hip Motion")?;
    let source = project.import(&source)?;
    let target = project.import(&target)?;
    let in_place = project.install_retargeted_clip(target, source, 0, false)?;
    let moving = project.install_retargeted_clip(target, source, 0, true)?;
    assert_ne!(in_place, moving);
    assert_eq!(project.install_retargeted_clip(target, source, 0, true)?, moving);
    let actor = project.place(target)?;
    let initial = project.actors[actor].position;
    project.actors[actor].animation_sections.push(Section {
        playback: Playback { start_frame: 10, repeat: false, ..Playback::new(moving) },
        end: 58,
    });
    project.save()?;
    let reopened = Project::open(&project.root)?;
    let rig = reopened.assets[target].mesh.rig.as_ref().unwrap();
    let hips = rig.humanoid["hips"];
    let in_place = rig.sample_local(rig.moment(Playback::new(in_place), 24., 24));
    let section = reopened.actors[actor].animation_sections[0];
    let moving = rig.sample_local(rig.moment(section.playback, 34., 24));
    assert!(in_place[hips].location.abs_diff_eq(Vec3::new(0., 0.35, 0.), 1e-5));
    assert!(moving[hips].location.abs_diff_eq(Vec3::new(0.8, 0.35, 0.), 1e-5));
    assert_eq!(reopened.actors[actor].position, initial);
    Ok(())
}


#[test]
fn source_trim_loops_holds_and_preserves_legacy_projects() -> Result<()> {
    use crate::project::Project;
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let asset = project.import(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb").as_path())?;
    let actor = project.place(asset)?;
    let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
    let legacy: Playback = serde_json::from_str(r#"{"clip":0,"start_frame":2,"speed":1.0,"repeat":true}"#)?;
    assert_eq!(legacy.source_in, 0.);
    assert!(legacy.source_out.is_none());
    let clip = Playback { source_in: 0.5, source_out: Some(1.25), ..legacy };
    assert!(clip.valid(rig));
    assert_eq!(rig.source_time(clip, 1, 24), None);
    assert_eq!(rig.source_time(clip, 2, 24), Some(0.5));
    assert_eq!(rig.source_time(clip, 14, 24), Some(1.));
    assert_eq!(rig.source_time(clip, 20, 24), Some(0.5));
    let held = Playback { repeat: false, ..clip };
    assert_eq!(rig.source_time(held, 50, 24), Some(1.25));
    assert!(!Playback { source_out: Some(0.25), ..clip }.valid(rig));
    assert!(!Playback { source_out: Some(3.), ..clip }.valid(rig));
    assert!(!Playback { source_in: f32::NAN, ..clip }.valid(rig));
    project.actors[actor].animation_sections.push(Section { playback: held, end: 60 });
    project.save()?;
    let reopened = Project::open(&project.root)?;
    let saved = reopened.actors[actor].animation_sections[0];
    assert_eq!(saved.playback, held);
    let rig = reopened.assets[asset].mesh.rig.as_ref().unwrap();
    assert_eq!(rig.source_time(saved.playback, 2, 24), Some(0.5));
    Ok(())
}

#[test]
fn splitting_sections_preserves_source_phase_at_subframes() -> Result<()> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/import/two-joint-arm.glb");
    let dir = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(dir.path())?;
    let asset = project.import(&file)?;
    let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
    for repeat in [false, true] {
        let playback = Playback {
            start_frame: 9,
            repeat,
            speed: 1.5,
            source_in: 0.25,
            source_out: Some(0.75),
            ..Playback::new(0)
        };
        let original = Section { playback, end: 75 };
        assert!(original.split_at(9).is_none());
        assert!(original.split_at(75).is_none());
        let [left, right] = original.split_at(25).unwrap();
        let [middle, last] = right.split_at(40).unwrap();
        assert_eq!(last.playback.phase_frames, 31);
        let incoming = Section { playback: Playback::new(0), end: 16 };
        let outgoing = Section {
            playback: Playback { start_frame: 69, ..Playback::new(0) },
            end: 90,
        };
        let before = [incoming, original, outgoing];
        let after = [incoming, left, middle, last, outgoing];
        assert!(rig.valid_sections(&before));
        assert!(rig.valid_sections(&after));
        for rate in [24, 30, 60] {
            for step in 0..360 {
                let t = step as f32 / 4.;
                assert_eq!(
                    rig.sample(None, &before, t, rate),
                    rig.sample(None, &after, t, rate),
                    "sample changed at frame {t}, rate {rate}, loop={repeat}"
                );
            }
        }
    }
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
        end: crate::sequence::MAX_DURATION_FRAMES + 1,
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
        ..Sample::default()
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
    let neutral = rig
        .skin_sample(Sample::default())
        .context("neutral avatar")?;
    let base = Sample::default();
    let wrist = rig
        .left_hand_position(base)
        .context("VRoid left-hand chain")?;
    let pose = rig
        .skin_sample(Sample {
            left_hand: Some(wrist + Vec3::new(0., 0.1, 0.16)),
            ..base
        })
        .context("posed VRoid")?;
    assert!(pose
        .iter()
        .zip(&neutral)
        .any(|(a, b)| Vec3::from_array(a.position).distance(Vec3::from_array(b.position)) > 0.01));
    for shape in crate::mouth::Shape::VOWELS {
        assert!(
            rig.supports_mouth(shape),
            "missing avatar mouth preset {shape:?}"
        );
        let mut sample = Sample::default();
        sample.mouth[shape.slot().unwrap()] = 1.;
        let mouth = rig.skin_sample(sample).context("mouth pose")?;
        assert!(
            mouth
                .iter()
                .zip(&neutral)
                .any(
                    |(a, b)| (Vec3::from_array(a.position) - Vec3::from_array(b.position))
                        .length_squared()
                        > 1e-10
                ),
            "unchanged mouth: {shape:?}"
        );
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) walk: Option<walk_fit::WalkFit>,
    /// Its translation moved to the actor Transform track via Bake Hip Motion.
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) hips_in_place: bool,
    /// Source time to which a baked hip location and planar yaw are locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) root_yaw_reference: Option<f32>,
    pub start_frame: u32,
    pub speed: f32,
    pub repeat: bool,
    #[serde(default, skip_serializing_if = "source_starts_at_zero")]
    pub source_in: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_out: Option<f32>,
    /// Elapsed sequence frames already consumed before this section begins.
    #[serde(default, skip_serializing_if = "phase_is_zero")]
    pub phase_frames: u32,
}

fn bool_is_false(value: &bool) -> bool { !value }

fn phase_is_zero(frames: &u32) -> bool {
    *frames == 0
}

fn source_starts_at_zero(time: &f32) -> bool { *time == 0. }

pub(crate) const MIN_SOURCE_WINDOW: f32 = 0.0001;

impl Playback {
    pub fn new(clip: usize) -> Self {
        Self {
            clip,
            walk: None,
            hips_in_place: false,
            root_yaw_reference: None,
            start_frame: 0,
            speed: 1.,
            repeat: true,
            source_in: 0.,
            source_out: None,
            phase_frames: 0,
        }
    }

    fn source_range(self, duration: f32) -> Option<(f32, f32)> {
        if !duration.is_finite() || duration < 0. { return None; }
        if self.source_in == 0. && self.source_out.is_none() { return Some((0., duration)); }
        let end = self.source_out.unwrap_or(duration);
        ((0. ..=duration).contains(&self.source_in) && (0. ..=duration).contains(&end)
            && end - self.source_in >= MIN_SOURCE_WINDOW).then_some((self.source_in, end))
    }

    fn elapsed_source_time(self, frame: f32, fps: u32) -> f32 {
        let origin = i64::from(self.start_frame) - i64::from(self.phase_frames);
        let speed = self.speed * self.walk.map_or(1., |fit| fit.cadence);
        (frame - origin as f32) * speed / fps.max(1) as f32
    }

    pub fn valid(self, rig: &Rig) -> bool {
        rig.clips.get(self.clip).is_some_and(|clip| {
            self.source_range(clip.duration).is_some()
                && self.root_yaw_reference.is_none_or(|t| {
                    (0. ..=clip.duration).contains(&t) && !self.hips_in_place && self.walk.is_none()
                })
        })
            && self.start_frame <= crate::sequence::MAX_LAST_FRAME
            && (0.05..=4.).contains(&self.speed)
            && self.walk.is_none_or(|fit| fit.valid())
    }
}

pub const MAX_SECTIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub playback: Playback,
    /// Exclusive sequence frame; equal to duration when the clip reaches the end.
    pub end: u32,
}

impl Section {
    pub fn start(self) -> u32 {
        self.playback.start_frame
    }

    pub(crate) fn split_at(self, frame: u32) -> Option<[Self; 2]> {
        if frame <= self.start() || frame >= self.end {
            return None;
        }
        let mut right = self;
        right.playback.phase_frames = self.playback.phase_frames.checked_add(frame - self.start())?;
        right.playback.start_frame = frame;
        Some([Self { end: frame, ..self }, right])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    hips_in_place: bool,
    root_yaw_reference: Option<f32>,
    walk: Option<walk_fit::WalkFit>,
    clip: usize,
    time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sample {
    primary: Option<Moment>,
    blend: Option<(Moment, f32)>,
    pub(crate) mouth: [f32; 5],
    pub(crate) face: [f32; crate::mouth::Face::ALL.len()],
    pub(crate) raw: [f32; crate::mouth::RAW_MORPH_LIMIT],
    pub(crate) face_angles: [f32; face_bones::Channel::ALL.len()],
    pub(crate) eye_target: Option<(Vec3, f32)>,
    pub(crate) body_offsets: [Vec3; body_pose::Channel::ALL.len()],
    pub(crate) left_hand: Option<Vec3>,
    pub(crate) left_hand_pole: Option<Vec3>,
    pub(crate) left_hand_ik_blend: f32,
    pub(crate) right_hand: Option<Vec3>,
    pub(crate) right_hand_pole: Option<Vec3>,
    pub(crate) right_hand_ik_blend: f32,
    pub(crate) foot_targets: [Option<crate::pose_ik::FootContact>; 2],
    pub(crate) landscape_pelvis_offset: Vec3,
    pub(crate) foot_poles: [Option<Vec3>; 2],
    pub(crate) foot_ik_blend: [f32; 2],
    pub(crate) spring_history: Option<spring_bone::History>,
    pub(crate) bone_lod: [Option<usize>; crate::skeleton::MAX_LOD_JOINTS],
}

impl Default for Sample {
    fn default() -> Self {
        Self {
            primary: None,
            blend: None,
            mouth: [0.; 5],
            face: [0.; crate::mouth::Face::ALL.len()],
            raw: [0.; crate::mouth::RAW_MORPH_LIMIT],
            face_angles: [0.; face_bones::Channel::ALL.len()],
            eye_target: None,
            body_offsets: [Vec3::ZERO; body_pose::Channel::ALL.len()],
            left_hand: None,
            left_hand_pole: None,
            left_hand_ik_blend: 1.0,
            right_hand: None,
            right_hand_pole: None,
            right_hand_ik_blend: 1.0,
            foot_targets: [None; 2],
            landscape_pelvis_offset: Vec3::ZERO,
            foot_poles: [None; 2],
            foot_ik_blend: [1.0; 2],
            spring_history: None,
            bone_lod: [None; crate::skeleton::MAX_LOD_JOINTS],
        }
    }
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

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    channels: Vec<Channel>,
    // Each scalar channel targets a raw blend-shape slot, not a joint.
    raw_morphs: Vec<Channel>,
}

#[derive(Clone, Debug)]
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

#[derive(Clone, Debug)]
pub struct Span {
    pub first: usize,
    pub skin: usize,
    pub vertices: Vec<Influence>,
    pub morphs: Vec<Vec<[Vec3; 2]>>,
}

/// Per-vertex influence in flat GPU palette space: joint indices already
/// include the owning skin's offset.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuInfluence {
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}

/// One palette entry: the skinning matrix for positions and its
/// inverse-transpose for normals, as WGSL mat4x4 columns.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuJoint {
    pub point: [f32; 16],
    pub normal: [f32; 16],
}

/// Static inputs for GPU skinning; only the palette and morph weights
/// change per frame. Morphs are sparse: each vertex has a range of entries
/// in `morph_entries`, each naming a morph and its delta in `morph_deltas`
/// (six floats: position xyz then normal xyz).
pub(crate) struct GpuSkinData {
    pub rest: Vec<Vertex>,
    pub influences: Vec<GpuInfluence>,
    pub joints: usize,
    pub morph_ranges: Vec<[u32; 2]>,
    pub morph_entries: Vec<[u32; 2]>,
    pub morph_deltas: Vec<f32>,
}

#[path = "face_bones.rs"]
pub(crate) mod face_bones;
#[path = "body_pose.rs"]
pub(crate) mod body_pose;

#[path = "walk_fit.rs"]
mod walk_fit;
mod root_yaw;

#[cfg(test)]
#[path = "clip_continuity.rs"]
mod clip_continuity;

#[path = "grounded_feet.rs"]
mod grounded_feet;

#[path = "vrm_constraints.rs"]
mod vrm_constraints;

#[path = "rig/spring_bone.rs"]
pub(crate) mod spring_bone;

#[path = "retarget_facing.rs"]
mod retarget_facing;
#[path = "rig/bvh.rs"]
pub(crate) mod bvh;
#[path = "rig/fbx.rs"]
mod fbx;

#[derive(Clone, Debug)]
pub struct Rig {
    node_names: Vec<String>,
    constraints: vrm_constraints::Plan,
    springs: spring_bone::Plan,
    local: Vec<Pose>,
    order: Vec<usize>,
    parents: Vec<Option<usize>>,
    skins: Vec<Skin>,
    pub clips: Vec<Clip>,
    pub spans: Vec<Span>,
    pub source: Vec<Vertex>,
    pub binary_morphs: [bool; crate::mouth::MORPH_COUNT],
    pub(crate) raw_names: Vec<String>,
    raw_semantic_names: Vec<Option<String>>,
    raw_rest: [f32; crate::mouth::RAW_MORPH_LIMIT],
    pub(crate) blink_rules: crate::mouth::BlinkRules,
    pub(crate) face_bones: face_bones::Controls,
    pub(crate) body_pose: body_pose::Controls,
    left_arm: Option<[usize; 3]>,
    right_arm: Option<[usize; 3]>,
    legs: [Option<[usize; 3]>; 2],
    grounded_soles: [Option<grounded_feet::Sole>; 2],
    humanoid: Bindings,
    vrm_humanoid: bool,
    bvh_source: bool,
    embedded_count: usize,
}

pub(crate) fn similarity_rotation(m: Mat4) -> Option<Quat> {
    let x = m.x_axis.truncate();
    let y = m.y_axis.truncate();
    let z = m.z_axis.truncate();
    let length = x.length();
    if !m.is_finite() || length <= 1e-8 {
        return None;
    }
    let (x, y, z) = (x / length, y / length, z / length);
    let approx = |v: f32, expected: f32| (v - expected).abs() <= 1e-4;
    if !approx(y.length_squared(), 1.)
        || !approx(z.length_squared(), 1.)
        || !approx(x.dot(y), 0.)
        || !approx(x.dot(z), 0.)
        || !approx(y.dot(z), 0.)
        || !approx(x.cross(y).dot(z), 1.)
    {
        return None;
    }
    Some(Quat::from_mat3(&glam::Mat3::from_cols(x, y, z)).normalize())
}

/// Carry the sampled bend direction from the hip-to-ankle axis onto the
/// planted axis. Projecting the old knee directly onto the new axis can
/// flip its bend mid-turn when the target ray passes through the knee.
fn planted_knee_pole(hip: Vec3, knee: Vec3, ankle: Vec3, target: Vec3) -> Option<Vec3> {
    let from = (ankle - hip).try_normalize()?;
    let to = (target - hip).try_normalize()?;
    let thigh = knee - hip;
    let bend = thigh.reject_from_normalized(from);
    // Degenerate source pose or ambiguous half-turn: keep the IK fallback.
    if bend.length_squared() <= thigh.length_squared() * 1e-8 || from.dot(to) < -0.9999 {
        return None;
    }
    Some(hip + Quat::from_rotation_arc(from, to) * bend)
}

impl Rig {
    pub fn read(gltf: &gltf::Document, bytes: &[u8]) -> Result<Option<Self>> {
        Self::read_with_bindings(gltf, bytes, None)
    }

    pub(crate) fn read_vrma(
        document: &gltf::Document, bytes: &[u8], metadata: &serde_json::Value,
    ) -> Result<Self> {
        let extension = metadata.pointer("/extensions/VRMC_vrm_animation")
            .context("Missing VRMC_vrm_animation extension; a renamed GLB is not VRM Animation")?;
        ensure!(extension.get("specVersion").and_then(serde_json::Value::as_str) == Some("1.0"),
            "Only VRM Animation 1.0 is supported");
        ensure!(metadata.pointer("/extensions/VRMC_vrm").is_none()
            && metadata.pointer("/extensions/VRM").is_none() && document.skins().len() == 0
            && document.meshes().len() == 0,
            "VRM Animation sources must not contain a model or skin");
        ensure!(extension.pointer("/humanoid/humanBones").is_some_and(serde_json::Value::is_object),
            "This VRM Animation has no humanoid body track");
        let bindings = clip_retarget::bindings(metadata, document.nodes().map(|node| (node.index(), None)))?;
        ensure!(bindings.contains_key("hips") && !bindings.contains_key("leftEye")
            && !bindings.contains_key("rightEye"), "Invalid VRM Animation humanoid bindings");
        let mut rig = Self::read_with_bindings(document, bytes, Some(bindings))?
            .context("Missing VRM Animation rig")?;
        rig.clips.retain(|clip| !clip.channels.is_empty() && clip.duration > 0.);
        rig.embedded_count = rig.clips.len();
        ensure!(rig.embedded_count > 0, "No supported VRM Animation body keys");
        Ok(rig)
    }

    pub(crate) fn animation_only(&self) -> bool { self.skins.is_empty() }

    fn read_with_bindings(gltf: &gltf::Document, bytes: &[u8], animation_bones: Option<Bindings>) -> Result<Option<Self>> {
        if gltf.skins().len() == 0 && animation_bones.is_none() {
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
                if let Some(bones) = &animation_bones {
                    if !bones.values().any(|&bone| bone == node) { continue; }
                    ensure!(kind == Property::Rotation
                        || (kind == Property::Translation && bones.get("hips") == Some(&node)),
                        "VRM Animation body tracks allow rotations and hips translation only");
                }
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
                raw_morphs: Vec::new(),
            });
        }
        Ok(Some(Self {
            node_names: gltf.nodes().map(|n| n.name().unwrap_or_default().to_owned()).collect(),
            local,
            order,
            parents,
            skins,
            embedded_count: clips.len(),
            clips,
            constraints: Default::default(),
            springs: Default::default(),
            humanoid: animation_bones.unwrap_or_default(),
            vrm_humanoid: false,
            bvh_source: false,
            spans: Vec::new(),
            source: Vec::new(),
            binary_morphs: [false; crate::mouth::MORPH_COUNT],
            raw_names: Vec::new(),
            raw_semantic_names: Vec::new(),
            raw_rest: [0.; crate::mouth::RAW_MORPH_LIMIT],
            blink_rules: Default::default(),
            face_bones: Default::default(),
            body_pose: Default::default(),
            left_arm: None,
            right_arm: None,
            legs: [None; 2],
            grounded_soles: [None; 2],
        }))
    }

    pub(crate) fn read_embedded_raw_morphs(
        &mut self, document: &gltf::Document, bytes: &[u8], bindings: &crate::mouth::Bindings,
    ) -> Result<usize> {
        let mut instances = vec![0_u32; document.meshes().len()];
        for mesh in document.nodes().filter_map(|node| node.mesh()) {
            instances[mesh.index()] += 1;
        }
        let mut rejected = 0;
        let mut budget = MAX_KEYS;
        let mut decoded = Vec::new();
        for animation in document.animations() {
            let mut curves = Vec::new();
            let mut duration: f32 = 0.;
            let mut mapped = [false; crate::mouth::RAW_MORPH_LIMIT];
            for channel in animation.channels().filter(|c| c.target().property() == Property::MorphTargetWeights) {
                let node = channel.target().node();
                let Some(mesh) = node.mesh() else { rejected += 1; continue; };
                // Raw render weights address the asset's mesh slot. Do not let one
                // node's channel leak onto another instance of that mesh.
                if instances[mesh.index()] != 1 || node.skin().is_none() {
                    rejected += 1;
                    continue;
                }
                let slots: Vec<_> = bindings.raw_slots_for_mesh(mesh.index()).collect();
                let width = mesh.primitives().next().map_or(0, |p| p.morph_targets().len());
                if slots.is_empty() || width == 0 || slots.iter().all(|&(_, i)| i >= width) {
                    rejected += 1;
                    continue;
                }
                let interpolation = channel.sampler().interpolation();
                let stride = if interpolation == Interpolation::CubicSpline { 3 } else { 1 };
                let reader = channel.reader(|_| Some(bytes));
                let times = reader.read_inputs().context("Missing blend-shape timestamps")?;
                let rows = times.len().checked_mul(stride).context("Too many blend-shape samples")?;
                let values = rows.checked_mul(width).context("Too many blend-shape values")?;
                ensure!(rows > 0 && values <= budget && values == channel.sampler().output().count(),
                    "Invalid or oversized blend-shape weight data");
                budget -= values;
                let times: Vec<_> = times.collect();
                ensure!(times.iter().all(|time| (0. ..=7200.).contains(time))
                    && times.windows(2).all(|w| w[0] < w[1]), "Invalid blend-shape timestamps");
                let Some(ReadOutputs::MorphTargetWeights(output)) = reader.read_outputs() else {
                    anyhow::bail!("Missing blend-shape values");
                };
                let output: Vec<_> = output.into_f32().collect();
                ensure!(output.len() == values && output.iter().all(|x| x.is_finite() && x.abs() < 1e8),
                    "Invalid blend-shape weight values");
                for (slot, index) in slots.into_iter().filter(|&(_, i)| i < width) {
                    ensure!(!std::mem::replace(&mut mapped[slot], true), "Duplicate blend-shape channel");
                    curves.push(Channel {
                        node: slot,
                        kind: Property::MorphTargetWeights,
                        interpolation,
                        times: times.clone(),
                        values: output.iter().skip(index).step_by(width).map(|&x| Vec4::X * x).collect(),
                    });
                }
                duration = duration.max(*times.last().unwrap());
            }
            decoded.push((duration, curves));
        }
        for (clip, (duration, curves)) in self.clips.iter_mut().zip(decoded) {
            clip.duration = clip.duration.max(duration);
            clip.raw_morphs = curves;
        }
        Ok(rejected)
    }

    pub(crate) fn read_humanoid(&mut self, document: &gltf::Document, json: &[u8]) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(json) else { return; };
        self.constraints = vrm_constraints::Plan::read(&value, &self.parents, &self.local);
        let joints = self.skins.iter().flat_map(|skin| skin.joints.iter().copied())
            .collect::<std::collections::BTreeSet<_>>();
        let candidates = document.nodes()
            .filter(|node| joints.contains(&node.index()))
            .map(|node| (node.index(), node.name()));
        if let Ok(bindings) = clip_retarget::bindings(&value, candidates) {
            self.vrm_humanoid = !bindings.is_empty()
                && (value.pointer("/extensions/VRMC_vrm/humanoid/humanBones").is_some()
                || value.pointer("/extensions/VRM/humanoid/humanBones").is_some());
            self.humanoid = bindings;
            let bounds = [
                ["leftUpperLeg", "leftLowerLeg", "leftFoot"],
                ["rightUpperLeg", "rightLowerLeg", "rightFoot"],
            ];
            let global = self.global_poses(&self.local);
            self.springs = spring_bone::Plan::read(self, &value, &global);
            self.face_bones = face_bones::Controls::read(self, &global, &value);
            self.legs = bounds.map(|names| {
                let [Some(upper), Some(lower), Some(foot)] = names.map(|name| self.humanoid.get(name).copied()) else {
                    return None;
                };
                if self.parents[lower] != Some(upper)
                    || self.parents[foot] != Some(lower)
                    || self.local[upper].matrix.is_some()
                    || self.local[lower].matrix.is_some()
                    || !self.skins.iter().any(|skin| [upper, lower, foot].iter().all(|joint| skin.joints.contains(joint)))
                { return None; }
                let [a, b, c] = [upper, lower, foot].map(|i| global[i].w_axis.truncate());
                similarity_rotation(global[upper])?;
                similarity_rotation(global[lower])?;
                crate::pose_ik::solve(a, b, c, c, None)?;
                Some([upper, lower, foot])
            });
        }
        let global = self.global_poses(&self.local);
        self.body_pose = body_pose::Controls::read(self, document, &global, &value);
    }

    pub(crate) fn hierarchy(&self) -> crate::skeleton::Hierarchy {
        let mut joints: Vec<_> = self.skins.iter().flat_map(|s|s.joints.iter().copied()).collect();
        joints.sort_unstable();
        joints.dedup();
        crate::skeleton::Hierarchy {
            parents: self.parents.clone(),
            rest: self.local.iter().map(|p|p.matrix().to_cols_array()).collect(),
            joints,
            bindings: self.humanoid.iter().map(|(&key,&node)|(key.to_owned(),node)).collect(),
        }
    }

    pub(crate) fn has_portrait_anchor(&self) -> bool {
        self.humanoid.contains_key("head")
            || (self.humanoid.contains_key("leftEye") && self.humanoid.contains_key("rightEye"))
    }

    pub(crate) fn portrait_anchor(&self, sample: Sample) -> Option<Vec3> {
        let (_, global) = self.solved_pose(sample);
        let point = |name| self.humanoid.get(name).and_then(|&index| global.get(index))
            .map(|matrix| matrix.w_axis.truncate()).filter(|point| point.is_finite());
        point("leftEye").zip(point("rightEye")).map(|(left, right)| (left + right) * 0.5)
            .or_else(|| point("head"))
    }

    pub(crate) fn socket_pose(&self, sample: Sample, joint: usize, aim: Option<usize>) -> Option<Mat4> {
        let (_, global) = self.solved_pose(sample);
        let base = *global.get(joint)?;
        let Some(target) = aim else {return Some(base)};
        let origin = base.w_axis.truncate();
        let direction = (global.get(target)?.w_axis.truncate()-origin).try_normalize()?;
        let rotation = Quat::from_rotation_arc(Vec3::X,direction);
        Some(Mat4::from_rotation_translation(rotation,origin))
    }

    pub(crate) fn trail_joints(&self) -> Vec<(usize, String)> {
        let mut joints = std::collections::BTreeMap::new();
        for skin in &self.skins {
            for &index in &skin.joints {
                joints.entry(index).or_insert_with(|| {
                    self.node_names.get(index).filter(|name| !name.is_empty())
                        .map_or_else(|| format!("Joint {index}"), |name| format!("{name} [{index}]"))
                });
            }
        }
        for (&name, &index) in &self.humanoid {
            joints.insert(index, name.to_string());
        }
        joints.into_iter().collect()
    }

    pub(crate) fn posed_joint_matrices(&self, sample: Sample) -> Vec<Mat4> {
        self.solved_pose(sample).1
    }

    pub(crate) fn joint_parent(&self, node: usize) -> Option<usize> {
        self.parents.get(node).copied().flatten()
    }

    pub(crate) fn joint_position(&self, sample: Sample, node: usize) -> Option<Vec3> {
        let (_, global) = self.solved_pose(sample);
        let position = global.get(node)?.w_axis.truncate();
        position.is_finite().then_some(position)
    }

    pub(crate) fn retarget_destination(&self) -> bool {
        if self.animation_only() { return false; }
        if self.vrm_humanoid { return true; }
        // A complete named humanoid can be a target too. Do not extrapolate a
        // biped from a partial binding on miscellaneous skinned GLB assets.
        ["hips", "spine", "head",
         "leftUpperArm", "leftLowerArm", "leftHand", "rightUpperArm", "rightLowerArm", "rightHand",
         "leftUpperLeg", "leftLowerLeg", "leftFoot", "rightUpperLeg", "rightLowerLeg", "rightFoot"]
            .into_iter().all(|joint| self.humanoid.contains_key(joint))
    }

    pub(crate) fn retarget_sources(&self) -> &[Clip] {
        if self.humanoid.is_empty() { &[] } else { &self.clips[..self.embedded_count] }
    }

    fn retarget_rest_pose(&self) -> Vec<Option<RestJoint>> {
        let globals = self.global_poses(&self.local);
        self.local.iter().enumerate().map(|(i, pose)| {
            if pose.matrix.is_some() { return None; }
            Some(RestJoint {
                local_rotation: similarity_rotation(pose.matrix())?,
                common_rotation: similarity_rotation(globals[i])?,
                common_parent_rotation: self.parents[i]
                    .map(|parent| similarity_rotation(globals[parent])).unwrap_or(Some(Quat::IDENTITY))?,
                local_translation: pose.location,
            })
        }).collect()
    }

    /// Reconcile a source A-pose with a target T-pose before transferring
    /// motion. Both arm segments must be mapped and keyed, or retain the
    /// original rest-relative behavior. Never change either skeleton's bind pose.
    fn align_arm_rest(&self, source: &Rig, clip: &Clip, rest: &mut [Option<RestJoint>], source_basis: Quat) {
        let from = source.global_poses(&source.local);
        let to = self.global_poses(&self.local);
        for names in [
            ["leftUpperArm", "leftLowerArm", "leftHand"],
            ["rightUpperArm", "rightLowerArm", "rightHand"],
        ] {
            let chain = |rig: &Rig| -> Option<[usize; 3]> {
                let [a, b, c] = names.map(|name| rig.humanoid.get(name).copied());
                let (a, b, c) = (a?, b?, c?);
                (rig.parents[b] == Some(a) && rig.parents[c] == Some(b)).then_some([a, b, c])
            };
            let (Some(src), Some(dst)) = (chain(source), chain(self)) else { continue; };
            if !src[..2].iter().all(|&i| clip.channels.iter().any(|c|
                c.node == i && c.kind == Property::Rotation)) { continue; }
            let positions = |matrices: &[Mat4], ids: [usize; 3]| {
                ids.map(|i| matrices[i].w_axis.truncate())
            };
            let Some([upper, lower]) = arm_rest_alignment(positions(&from, src).map(|p| source_basis * p), positions(&to, dst))
                else { continue; };
            if dst[..2].iter().any(|&i| rest[i].is_none()) { continue; }
            // Carry the forearm's corrected frame into hands and fingers so
            // their animated deltas do not reintroduce the original offset.
            let mut corrections = vec![Quat::IDENTITY; self.parents.len()];
            for &i in &self.order {
                let parent = self.parents[i].map_or(Quat::IDENTITY, |p| corrections[p]);
                let correction = if i == dst[0] { upper } else if i == dst[1] { lower } else { parent };
                corrections[i] = correction;
                if correction == Quat::IDENTITY && parent == Quat::IDENTITY { continue; }
                if let Some(joint) = &mut rest[i] {
                    joint.common_rotation = (correction * joint.common_rotation).normalize();
                    joint.common_parent_rotation = (parent * joint.common_parent_rotation).normalize();
                    joint.local_rotation = (joint.common_parent_rotation.conjugate() * joint.common_rotation).normalize();
                }
            }
        }
    }

    pub(crate) fn retarget_clip(&self, source: &Rig, index: usize, hip_motion: bool, align_facing: bool) -> Result<Clip> {
        self.retarget_clip_with_named_morphs(source, index, hip_motion, align_facing, false)
    }

    pub(crate) fn named_morph_destination(&self) -> bool {
        self.raw_semantic_names.iter().enumerate().any(|(slot, name)| {
            name.is_some() && self.supports_raw_morph(slot)
        })
    }

    fn unique_raw_morph_slot(&self, name: &str) -> Option<usize> {
        let mut hits = self.raw_semantic_names.iter().enumerate()
            .filter(|(_, key)| key.as_deref() == Some(name));
        let (slot, _) = hits.next()?;
        (hits.next().is_none() && self.supports_raw_morph(slot)).then_some(slot)
    }

    fn named_morph_target(&self, source: &Rig, channel: &Channel) -> Option<usize> {
        let name = source.raw_semantic_names.get(channel.node)?.as_deref()?;
        (source.unique_raw_morph_slot(name) == Some(channel.node))
            .then(|| self.unique_raw_morph_slot(name)).flatten()
    }

    pub(crate) fn embedded_clips(&self) -> &[Clip] {
        &self.clips[..self.embedded_count]
    }

    pub(crate) fn matches_named_morphs(&self, source: &Rig, clip: &Clip) -> bool {
        clip.raw_morphs.iter().any(|channel| self.named_morph_target(source, channel).is_some())
    }

    pub(crate) fn retarget_clip_with_named_morphs(
        &self, source: &Rig, index: usize, hip_motion: bool, align_facing: bool, named_morphs: bool,
    ) -> Result<Clip> {
        let body = self.retarget_destination() && !source.retarget_sources().is_empty();
        ensure!(body || named_morphs && !hip_motion, "Choose humanoid bindings or matching named blend shapes");
        let clip = source.embedded_clips().get(index).context("No compatible embedded source clip")?;
        let mut rest = self.retarget_rest_pose();
        // Convert only the source common frame. Local rotations and bind matrices
        // stay untouched, and hip vectors use this same basis exactly once.
        let basis = if align_facing { retarget_facing::source_basis(source, self) } else { Quat::IDENTITY };
        let mut source_rest = source.retarget_rest_pose();
        if basis != Quat::IDENTITY {
            for joint in source_rest.iter_mut().flatten() {
                joint.common_rotation = (basis * joint.common_rotation).normalize();
                joint.common_parent_rotation = (basis * joint.common_parent_rotation).normalize();
            }
        }
        if body && (!source.animation_only() || source.bvh_source) {
            self.align_arm_rest(source, clip, &mut rest, basis);
        }
        let map = if body {
            match clip_retarget::map_joints(&source.humanoid, &self.humanoid, &source_rest, &rest, None) {
                Ok(map) => map,
                Err(_) if named_morphs && !hip_motion && self.matches_named_morphs(source, clip) => Default::default(),
                Err(err) => return Err(err),
            }
        } else {
            Default::default()
        };
        let hip_scale = if hip_motion {
            let &s = source.humanoid.get("hips").context("The source rig has no mapped hips")?;
            let &t = self.humanoid.get("hips").context("The target rig has no mapped hips")?;
            let parent_scale = |rig: &Rig, joint: usize| -> f32 {
                let globals = rig.global_poses(&rig.local);
                rig.parents[joint].map_or(1., |p| globals[p].x_axis.truncate().length())
            };
            let mut ratio = parent_scale(source, s) / parent_scale(self, t);
            if source.animation_only() {
                let height = |rig: &Rig, hips: usize| {
                    let globals = rig.global_poses(&rig.local);
                    let ground = ["leftFoot", "rightFoot"].into_iter()
                        .filter_map(|name| rig.humanoid.get(name).map(|&node| globals[node].w_axis.y))
                        .reduce(f32::min).unwrap_or(0.);
                    globals[hips].w_axis.y - ground
                };
                let from = height(source, s);
                let to = height(self, t);
                ensure!(from > 1e-4 && to > 1e-4,
                    "Hip travel requires positive rest hip height on both rigs");
                ratio *= to / from;
            }
            ensure!((0.01..=100.).contains(&ratio), "Unsupported hips scale ratio");
            Some((s, ratio))
        } else {
            None
        };
        let mut channels = Vec::new();
        let mut has_hip_motion = false;
        let mut budget = if source.bvh_source { bvh::RETARGET_KEYS } else { 65_536 };
        let mut used = std::collections::HashSet::new();
        for channel in &clip.channels {
            let shift = hip_scale.filter(|(hips, _)| *hips == channel.node
                && channel.kind == Property::Translation);
            let rotating = channel.kind == Property::Rotation;
            if !rotating && shift.is_none() { continue; }
            let Some(joint) = map.get(&channel.node) else { continue; };
            ensure!(used.insert((joint.target, rotating)), "Duplicate target animation channel");
            has_hip_motion |= shift.is_some();
            budget = budget.checked_sub(channel.values.len()).context("Retargeted clip has too many keys")?;
            let values = channel.values.iter().enumerate().map(|(i, &value)| {
                let tangent = channel.interpolation == Interpolation::CubicSpline && i % 3 != 1;
                if let Some((_, ratio)) = shift {
                    let translated = joint.translation(value.truncate(), tangent)
                        .context("Could not convert hips translation")?;
                    let origin = if tangent { Vec3::ZERO } else { self.local[joint.target].location };
                    let adjusted = origin + (translated - origin) * ratio;
                    ensure!(adjusted.is_finite() && adjusted.abs().max_element() < 1.0e8,
                        "Retargeted hips translation is out of range");
                    Ok(adjusted.extend(0.))
                } else {
                    joint.rotation(value, tangent).context("Could not convert a source rotation")
                }
            }).collect::<Result<Vec<_>>>()?;
            channels.push(Channel {
                node: joint.target,
                kind: channel.kind,
                interpolation: channel.interpolation,
                times: channel.times.clone(),
                values,
            });
        }
        ensure!(!hip_motion || has_hip_motion,
            "No compatible hips translation; turn off Include Hip Motion for an in-place clip");
        let mut raw_morphs = Vec::new();
        if named_morphs {
            for channel in &clip.raw_morphs {
                if let Some(slot) = self.named_morph_target(source, channel) {
                    budget = budget.checked_sub(channel.values.len()).context("Retargeted clip has too many keys")?;
                    raw_morphs.push(Channel { node: slot, ..channel.clone() });
                }
            }
        }
        ensure!((!channels.is_empty() || !raw_morphs.is_empty()) && clip.duration.is_finite() && clip.duration > 0.,
            "Source clip has no compatible animated humanoid channels or named blend shapes");
        let travel = if hip_motion { " (Hip Motion)" } else { "" };
        let face = if raw_morphs.is_empty() { "" } else { " (Named Blend Shapes)" };
        let prefix = if source.bvh_source { "BVH" } else if source.animation_only() { "VRM Animation" } else { "Retargeted" };
        Ok(Clip { name: format!("{prefix}: {}{travel}{face}", clip.name), duration: clip.duration, channels, raw_morphs })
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
        if let (Some(upper), Some(lower), Some(hand)) =
            (bone("leftUpperArm"), bone("leftLowerArm"), bone("leftHand"))
        {
            if self.parents[lower] == Some(upper)
                && self.parents[hand] == Some(lower)
                && self.local[upper].matrix.is_none()
                && self.local[lower].matrix.is_none()
                && self.skins.iter().any(|skin| skin.joints.contains(&hand))
            {
                let global = self.global_poses(&self.local);
                let a = global[upper].w_axis.truncate();
                let b = global[lower].w_axis.truncate();
                let c = global[hand].w_axis.truncate();
                if similarity_rotation(global[upper]).is_some()
                    && similarity_rotation(global[lower]).is_some()
                    && crate::pose_ik::solve(a, b, c, c, None).is_some()
                {
                    self.left_arm = Some([upper, lower, hand]);
                }
            }
        }
        if let (Some(upper), Some(lower), Some(hand)) =
            (bone("rightUpperArm"), bone("rightLowerArm"), bone("rightHand"))
        {
            if self.parents[lower] == Some(upper)
                && self.parents[hand] == Some(lower)
                && self.local[upper].matrix.is_none()
                && self.local[lower].matrix.is_none()
                && self.skins.iter().any(|skin| skin.joints.contains(&hand))
            {
                let global = self.global_poses(&self.local);
                let a = global[upper].w_axis.truncate();
                let b = global[lower].w_axis.truncate();
                let c = global[hand].w_axis.truncate();
                if similarity_rotation(global[upper]).is_some()
                    && similarity_rotation(global[lower]).is_some()
                    && crate::pose_ik::solve(a, b, c, c, None).is_some()
                {
                    self.right_arm = Some([upper, lower, hand]);
                }
            }
        }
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
                    raw_morphs: Vec::new(),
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
                    && s.end <= crate::sequence::MAX_LAST_FRAME + 1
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
        let (source_in, source_out) = play.source_range(self.clips[play.clip].duration)?;
        let duration = source_out - source_in;
        let elapsed = play.elapsed_source_time(frame, fps);
        let time = if play.repeat && duration > 1e-6 {
            elapsed.rem_euclid(duration)
        } else {
            elapsed.min(duration)
        };
        Some(Moment {
            hips_in_place: play.hips_in_place,
            root_yaw_reference: play.root_yaw_reference,
            walk: play.walk,
            clip: play.clip,
            time: source_in + time,
        })
    }

    pub(crate) fn has_hip_translation(&self, clip: usize) -> bool {
        self.humanoid.get("hips").is_some_and(|&hip| self.clips.get(clip).is_some_and(|clip|
            clip.channels.iter().any(|c| c.node == hip && c.kind == Property::Translation)))
    }

    pub(crate) fn has_hip_yaw(&self, clip: usize) -> bool {
        self.humanoid.get("hips").is_some_and(|&hip| self.clips.get(clip).is_some_and(|clip|
            clip.channels.iter().any(|c| c.node == hip && c.kind == Property::Rotation)))
    }

    /// Translate the mapped hip channel into mesh axes using its fixed parent basis.
    /// This is the same sampled translation stripped from the skin once baked.
    pub(crate) fn hip_motion_track(&self, play: Playback, last: u32, fps: u32) -> Result<Vec<Vec3>> {
        ensure!(play.valid(self) && !play.hips_in_place && play.root_yaw_reference.is_none()
            && play.walk.is_none()
            && play.start_frame < last && last <= crate::sequence::MAX_LAST_FRAME,
            "Select a hip-motion clip of at least two frames");
        let hip = *self.humanoid.get("hips").context("This rig has no mapped hips")?;
        let clip = &self.clips[play.clip];
        let channel = clip.channels.iter().find(|c| c.node == hip && c.kind == Property::Translation)
            .context("This clip has no hips translation. Retarget with Include Hip Motion.")?;
        let mut ancestor = self.parents[hip];
        while let Some(i) = ancestor {
            ensure!(!clip.channels.iter().any(|c| c.node == i), "Baking needs a static hips parent");
            ancestor = self.parents[i];
        }
        let globals = self.global_poses(&self.local);
        let basis = self.parents[hip].map_or(Mat4::IDENTITY, |i| globals[i]);
        let (source_in, source_out) = play.source_range(clip.duration).expect("validated source range");
        let duration = source_out - source_in;
        let sample = |time| channel.sample(time).truncate();
        let cycle = if play.repeat && duration > 1e-6 {
            let cycle = sample(source_out) - sample(source_in);
            ensure!(basis.transform_vector3(cycle).with_y(0.).length_squared() > 1e-6,
                "This loop has no net horizontal hip travel per source cycle");
            cycle
        } else {
            Vec3::ZERO
        };
        let motion: Vec<Vec3> = (play.start_frame..=last).map(|frame| {
            let elapsed = play.elapsed_source_time(frame as f32, fps);
            let hip_position = if play.repeat && duration > 1e-6 {
                let phase = elapsed.rem_euclid(duration);
                // Body playback wraps its local source time. The distance
                // covered by every completed cycle belongs to actor travel.
                let completed = ((elapsed - phase) / duration).round();
                sample(source_in + phase) + cycle * completed
            } else {
                sample(source_in + elapsed.min(duration))
            };
            basis.transform_vector3(hip_position)
        }).collect();
        ensure!(motion.iter().all(|v| v.is_finite()), "Non-finite hip translation");
        ensure!(motion.iter().any(|v| v.with_y(0.).distance_squared(motion[0].with_y(0.)) > 1e-6),
            "This section has no horizontal hip travel to bake");
        Ok(motion)
    }

    pub(crate) fn source_time(&self, playback: Playback, frame: u32, fps: u32) -> Option<f32> {
        self.moment(playback, frame as f32, fps).map(|moment| moment.time)
    }

    pub(crate) fn sample(
        &self,
        playback: Option<Playback>,
        sections: &[Section],
        frame: f32,
        fps: u32,
    ) -> Sample {
        if sections.is_empty() {
            let primary = playback.and_then(|p| self.moment(p, frame, fps));
            return Sample { primary, raw: self.embedded_raw_sample(primary), ..Sample::default() };
        }
        let mut active = sections
            .iter()
            .filter(|s| frame >= s.start() as f32 && frame < s.end as f32);
        let Some(a) = active.next() else {
            return self.compose_clip_pose(None, None);
        };
        let primary = self.moment(a.playback, frame, fps);
        let blend = active.next().and_then(|b| {
            let next = self.moment(b.playback, frame, fps)?;
            let u = ((frame - b.start() as f32) / (a.end - b.start()) as f32).clamp(0., 1.);
            Some((next, u * u * (3. - 2. * u)))
        });
        self.compose_clip_pose(primary, blend)
    }

    pub(crate) fn sample_clip_blend(
        &self, clips: [usize; 2], weight: f32, frame: f32, fps: u32,
    ) -> Option<Sample> {
        if !weight.is_finite() { return None; }
        let moments = clips.map(|clip| {
            self.moment(Playback { hips_in_place: true, ..Playback::new(clip) }, frame, fps)
        });
        let primary = moments[0]?;
        let incoming = moments[1]?;
        Some(match weight {
            amount if amount <= 0. => self.compose_clip_pose(Some(primary), None),
            amount if amount >= 1. => self.compose_clip_pose(Some(incoming), None),
            amount => self.compose_clip_pose(Some(primary), Some((incoming, amount))),
        })
    }

    pub(crate) fn sample_timed_state(
        &self, current: (usize, bool, f32), from: Option<((usize, bool, f32), f32)>,
    ) -> Option<Sample> {
        let moment = |(clip, repeat, seconds)| {
            self.moment(Playback { repeat, hips_in_place: true, ..Playback::new(clip) }, seconds, 1)
        };
        let current = moment(current)?;
        let Some((previous, weight)) = from else { return Some(self.compose_clip_pose(Some(current), None)); };
        let previous = moment(previous)?;
        Some(if weight <= 0. {
            self.compose_clip_pose(Some(previous), None)
        } else {
            self.compose_clip_pose(Some(previous), Some((current, weight)))
        })
    }

    fn compose_clip_pose(&self, primary: Option<Moment>, blend: Option<(Moment, f32)>) -> Sample {
        let mut raw = self.embedded_raw_sample(primary);
        if let Some((next, amount)) = blend {
            let incoming = self.embedded_raw_sample(Some(next));
            for (w, next) in raw.iter_mut().zip(incoming) { *w += (next - *w) * amount; }
        }
        Sample { primary, blend, raw, ..Sample::default() }
    }

    fn embedded_raw_sample(&self, moment: Option<Moment>) -> [f32; crate::mouth::RAW_MORPH_LIMIT] {
        let mut raw = self.raw_rest;
        if let Some(moment) = moment {
            for channel in &self.clips[moment.clip].raw_morphs {
                raw[channel.node] = channel.sample(moment.time).x.clamp(0., 1.);
            }
        }
        raw
    }

    pub fn pose(&self, playback: Option<Playback>, frame: f32, fps: u32) -> Option<Vec<Vertex>> {
        self.skin_sample(self.sample(playback, &[], frame, fps))
    }

    fn sample_local(&self, moment: Option<Moment>) -> Vec<Pose> {
        let mut local = self.local.clone();
        if let Some(Moment { clip, time, walk, hips_in_place, root_yaw_reference }) = moment {
            let in_place = hips_in_place.then(|| self.humanoid.get("hips")).flatten().copied();
            Self::apply_clip_channels(&self.clips[clip], time, in_place, &mut local);
            if let Some(reference) = root_yaw_reference {
                self.lock_hip_yaw(clip, reference, &mut local);
            }
            if let Some(fit) = walk {
                self.apply_walk_fit(&mut local, fit);
            }
        }
        local
    }

    fn apply_clip_channels(clip: &Clip, time: f32, in_place: Option<usize>, local: &mut [Pose]) {
        for c in &clip.channels {
            if c.kind == Property::Translation && Some(c.node) == in_place { continue; }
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

    /// Sample an embedded or scratch-retargeted skeletal clip without installing it.
    pub(crate) fn retarget_preview_pose(&self, clip: &Clip, seconds: f32) -> Vec<Mat4> {
        let mut local = self.local.clone();
        Self::apply_clip_channels(clip, seconds.clamp(0., clip.duration), None, &mut local);
        self.global_poses(&local)
    }

    pub(crate) fn animated_humanoid_bindings(&self, clip: &Clip) -> Vec<&'static str> {
        let keyed: std::collections::HashSet<_> = clip.channels.iter()
            .filter(|channel| channel.kind == Property::Rotation || channel.kind == Property::Translation)
            .map(|channel| channel.node).collect();
        let mut names: Vec<_> = self.humanoid.iter().filter_map(|(&name, id)|
            keyed.contains(id).then_some(name)).collect();
        names.sort_unstable();
        names
    }

    pub fn supports_mouth(&self, shape: crate::mouth::Shape) -> bool {
        match shape.slot() {
            Some(slot) => self.spans.iter().any(|s| s.morphs.get(slot).is_some_and(|d| !d.is_empty())),
            None => self
                .spans
                .iter()
                .any(|s| s.morphs.iter().take(5).any(|d| !d.is_empty())),
        }
    }

    pub(crate) fn supports_face(&self, face: crate::mouth::Face) -> bool {
        self.spans
            .iter()
            .any(|s| s.morphs.get(5 + face.slot()).is_some_and(|d| !d.is_empty()))
    }

    pub(crate) fn supports_raw_morph(&self, slot: usize) -> bool {
        slot < self.raw_names.len()
            && self
                .spans
                .iter()
                .any(|s| s.morphs.get(crate::mouth::MORPH_COUNT + slot).is_some_and(|d| !d.is_empty()))
    }

    pub(crate) fn set_raw_names(&mut self, names: Vec<String>, semantic: Vec<Option<String>>) {
        self.raw_semantic_names = semantic;
        self.raw_names = names
            .into_iter()
            .take(crate::mouth::RAW_MORPH_LIMIT)
            .collect();
    }

    fn blended_pose(&self, sample: Sample) -> Vec<Pose> {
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
        local
    }

    fn global_poses(&self, local: &[Pose]) -> Vec<Mat4> {
        let mut global = vec![Mat4::IDENTITY; local.len()];
        for &i in &self.order {
            global[i] = if let Some(parent) = self.parents[i] {
                global[parent] * local[i].matrix()
            } else {
                local[i].matrix()
            };
        }
        global
    }

    pub(crate) fn ik_chain(&self, hand: bool, slot: usize) -> Option<[usize;3]> {
        match (hand,slot) {
            (true,0) => self.left_arm, (true,1) => self.right_arm,
            (false,0..=1) => self.legs[slot], _ => None,
        }
    }

    pub(crate) fn supports_left_hand(&self) -> bool {
        self.left_arm.is_some()
    }

    pub(crate) fn supports_right_hand(&self) -> bool {
        self.right_arm.is_some()
    }

    pub(crate) fn left_hand_position(&self, sample: Sample) -> Option<Vec3> {
        let [_, _, hand] = self.left_arm?;
        let mut local = self.blended_pose(sample);
        self.body_pose.apply(&mut local, &sample.body_offsets);
        let global = self.global_poses(&local);
        let position = global[hand].w_axis.truncate();
        crate::pose_ik::valid_target(position).then_some(position)
    }

    pub(crate) fn right_hand_position(&self, sample: Sample) -> Option<Vec3> {
        let [_, _, hand] = self.right_arm?;
        let mut local = self.blended_pose(sample);
        self.body_pose.apply(&mut local, &sample.body_offsets);
        let global = self.global_poses(&local);
        let position = global[hand].w_axis.truncate();
        crate::pose_ik::valid_target(position).then_some(position)
    }

    pub(crate) fn supports_foot(&self, foot: crate::pose_ik::Foot) -> bool {
        self.legs[foot.slot()].is_some()
    }

    pub(crate) fn foot_transform(&self, sample: Sample, foot: crate::pose_ik::Foot) -> Option<Mat4> {
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let (_, global) = self.solved_pose(sample);
        let transform = global[ankle];
        crate::pose_ik::valid_target(transform.w_axis.truncate()).then_some(transform)
    }

    #[cfg(test)]
    pub(crate) fn foot_position(&self, sample: Sample, foot: crate::pose_ik::Foot) -> Option<Vec3> {
        self.foot_transform(sample, foot).map(|m| m.w_axis.truncate())
    }

    fn apply_left_hand(&self, local: &mut [Pose], global: &[Mat4], target: Vec3, pole: Option<Vec3>, ik_blend: f32) -> Option<()> {
        self.apply_limb_with_pole(self.left_arm?, local, global, target, pole, ik_blend)
    }

    fn apply_right_hand(&self, local: &mut [Pose], global: &[Mat4], target: Vec3, pole: Option<Vec3>, ik_blend: f32) -> Option<()> {
        self.apply_limb_with_pole(self.right_arm?, local, global, target, pole, ik_blend)
    }

    fn apply_limb(&self, chain: [usize; 3], local: &mut [Pose], global: &[Mat4], target: Vec3) -> Option<()> {
        self.apply_limb_with_pole(chain, local, global, target, None, 1.0)
    }

    fn apply_limb_with_pole(&self, [upper, lower, hand]: [usize; 3], local: &mut [Pose],
        global: &[Mat4], target: Vec3, pole: Option<Vec3>, ik_blend: f32) -> Option<()> {
        let point = |i: usize| global[i].w_axis.truncate();
        if pole.is_none() && point(hand).distance_squared(target) <= 1e-12 {
            return None;
        }
        let upper_parent = similarity_rotation(
            self.parents[upper].map_or(Mat4::IDENTITY, |parent| global[parent]),
        )?;
        // Local rotations represent model-space deltas only for positive
        // uniform scale without shear. Skip an unsupported animated frame.
        let old_lower_parent = similarity_rotation(global[upper])?;
        similarity_rotation(global[lower])?;
        if ![upper, lower].into_iter().all(|i| {
            let s = local[i].scale;
            local[i].matrix.is_none()
                && s.min_element() > 0.
                && (s.max_element() - s.min_element()) <= s.max_element() * 1e-4
        }) {
            return None;
        }
        let solved = crate::pose_ik::solve(point(upper), point(lower), point(hand), target, pole)?;
        let lower_parent = solved.upper_delta * old_lower_parent;
        let fk_upper = local[upper].rotation;
        let fk_lower = local[lower].rotation;
        let ik_upper = (upper_parent.conjugate() * solved.upper_delta * upper_parent * local[upper].rotation).normalize();
        let ik_lower = (lower_parent.conjugate() * solved.lower_delta * lower_parent * local[lower].rotation).normalize();
        let t = ik_blend.clamp(0.0, 1.0);
        local[upper].rotation = fk_upper.slerp(ik_upper, t).normalize();
        local[lower].rotation = fk_lower.slerp(ik_lower, t).normalize();
        Some(())
    }

    fn solved_pose(&self, sample: Sample) -> (Vec<Pose>, Vec<Mat4>) {
        let mut local = self.blended_pose(sample);
        self.body_pose.apply(&mut local, &sample.body_offsets);
        if sample.landscape_pelvis_offset != Vec3::ZERO {
            self.apply_landscape_pelvis_offset(&mut local, sample.landscape_pelvis_offset);
        }
        let angles = sample.eye_target.map_or(sample.face_angles, |(target, strength)| {
            self.face_bones.with_camera_gaze(sample.face_angles, &self.global_poses(&local), target, strength)
        });
        self.face_bones.apply(&mut local, angles);
        let mut global = self.global_poses(&local);
        let left_pole = sample.left_hand_pole.filter(|p| crate::pose_ik::valid_target(*p));
        if let Some(target) = sample.left_hand
            .or_else(|| self.left_arm.filter(|_| left_pole.is_some()).map(|chain| global[chain[2]].w_axis.truncate()))
            .filter(|p| crate::pose_ik::valid_target(*p))
        {
            let pole = left_pole;
            if self.apply_left_hand(&mut local, &global, target, pole, sample.left_hand_ik_blend).is_some() {
                global = self.global_poses(&local);
            }
        }
        let right_pole = sample.right_hand_pole.filter(|p| crate::pose_ik::valid_target(*p));
        if let Some(target) = sample.right_hand
            .or_else(|| self.right_arm.filter(|_| right_pole.is_some()).map(|chain| global[chain[2]].w_axis.truncate()))
            .filter(|p| crate::pose_ik::valid_target(*p))
        {
            let pole = right_pole;
            if self.apply_right_hand(&mut local, &global, target, pole, sample.right_hand_ik_blend).is_some() {
                global = self.global_poses(&local);
            }
        }
        for (foot, (chain, contact)) in crate::pose_ik::Foot::ALL
            .into_iter().zip(self.legs.into_iter().zip(sample.foot_targets)) {
            let Some(chain) = chain else { continue; };
            let Some(contact) = contact.or_else(|| {
                sample.foot_poles[foot.slot()].map(|_| crate::pose_ik::FootContact {
                    position: global[chain[2]].w_axis.truncate(), rotation: None,
                    toe_local: None, weight: 1.,
                })
            }) else { continue; };
            if !crate::pose_ik::valid_target(contact.position) || !contact.weight.is_finite() {
                continue;
            }
            let [upper, lower, ankle] = chain;
            let point = |i: usize| global[i].w_axis.truncate();
            let original = point(ankle);
            let mut weight = contact.weight.clamp(0., 1.);
            let mut goal = contact.position;
            if contact.toe_local.is_some() {
                // Ease out near joint extension. Blending a goal beyond full
                // extension can snap the knee straight before the fade begins.
                let root = point(upper);
                let a = root.distance(point(lower));
                let b = point(lower).distance(original);
                let reach = a + b;
                if !reach.is_finite() || a.min(b) < 1e-6 { continue; }
                let limit = reach - a.min(b) * 0.01;
                let inner = (a - b).abs() + a.min(b) * 0.01;
                let delta = goal - root;
                let distance = delta.length();
                if let Some(direction) = delta.try_normalize() {
                    let preferred = distance.clamp(inner, limit);
                    let fade = if distance < inner { (0.12 * reach).min(inner) } else { 0.12 * reach };
                    weight *= crate::pose_ik::smooth_fade((distance - preferred).abs() / fade.max(1e-6));
                    goal = root + direction * preferred;
                } else {
                    continue;
                }
            } else if contact.rotation.is_some() {
                // Outside the reachable shell, fade the contact instead of
                // holding a leg at full extension until a discontinuous release.
                let a = point(upper).distance(point(lower));
                let b = point(lower).distance(original);
                let reach = a + b;
                let distance = point(upper).distance(contact.position);
                let excess = (distance - reach).max((a - b).abs() - distance).max(0.);
                weight *= crate::pose_ik::smooth_fade(excess / (0.18 * reach).max(1e-6));
            }
            if weight <= 0. { continue; }
            let target = original.lerp(goal, weight);
            let pole = sample.foot_poles[foot.slot()]
                .filter(|p| crate::pose_ik::valid_target(*p))
                .or_else(|| planted_knee_pole(point(upper), point(lower), original, target));
            let blend = sample.foot_ik_blend[foot.slot()].clamp(0.0, 1.0);
            if self.apply_limb_with_pole(chain, &mut local, &global, target, pole, blend).is_some() {
                global = self.global_poses(&local);
            }
            // Match the ankle's world orientation independently of knee/hip
            // rotations. One ankle rotation preserves the captured sole angle
            // without stretching or moving the solved ankle translation.
            if let (Some(rotation), Some(parent)) = (contact.rotation, similarity_rotation(global[lower])) {
                if local[ankle].matrix.is_none() && similarity_rotation(global[ankle]).is_some() {
                    let desired = (parent.conjugate() * rotation).normalize();
                    local[ankle].rotation = local[ankle].rotation.slerp(desired, weight).normalize();
                    global = self.global_poses(&local);
                }
            }
            if let Some(toe_rotation) = contact.toe_local {
                self.hold_toe(foot, &mut local, toe_rotation, weight);
                global = self.global_poses(&local);
            }
        }
        self.constraints.apply(&self.parents, &self.local, &mut local, &mut global);
        if let Some(history) = sample.spring_history {
            self.springs.apply(self, history, &mut local, &mut global);
        }
        (local, global)
    }

    /// Freeze selected branches to their rest-local transforms relative to a
    /// retained skin ancestor. Keep the original inverse binds and weights:
    /// this is equivalent to following the ancestor's deformation from rest
    /// even on skins with bind corrections or helper nodes between joints.
    fn skin_world_matrices(&self, sample: Sample) -> Vec<Mat4> {
        let (_, mut global) = self.solved_pose(sample);
        for joint in sample.bone_lod.iter().flatten().copied() {
            let Some(local) = self.local.get(joint) else { continue; };
            let mut rest = local.matrix();
            let mut parent = self.parents[joint];
            while let Some(node) = parent {
                if !sample.bone_lod.contains(&Some(node))
                    && self.skins.iter().any(|skin| skin.joints.contains(&node))
                {
                    global[joint] = global[node] * rest;
                    break;
                }
                rest = self.local[node].matrix() * rest;
                parent = self.parents[node];
            }
        }
        global
    }

    pub(crate) fn skin_sample(&self, sample: Sample) -> Option<Vec<Vertex>> {
        if self.source.is_empty() {
            return None;
        }
        let global = self.skin_world_matrices(sample);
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
        let weights = self.morph_weights(sample);
        for span in &self.spans {
            let matrices = &palettes[span.skin];
            let expanded = out.get_mut(span.first..span.first + span.vertices.len())?;
            let active_morphs: Vec<_> = span
                .morphs
                .iter()
                .zip(weights)
                .filter(|(d, w)| !d.is_empty() && *w > 0.)
                .collect();
            for (i, (v, skin)) in expanded.iter_mut().zip(&span.vertices).enumerate() {
                let mut source_p = skin.position;
                let mut source_n = skin.normal;
                for &(deltas, weight) in &active_morphs {
                    let [dp, dn] = deltas[i];
                    source_p += dp * weight;
                    source_n += dn * weight;
                }
                let mut position = Vec3::ZERO;
                let mut normal = Vec3::ZERO;
                let mut active = false;
                for (&j, &w) in skin.joints.iter().zip(&skin.weights) {
                    if w <= 0. {
                        continue;
                    }
                    let &(point, vector) = matrices.get(usize::from(j))?;
                    position += point.transform_point3(source_p) * w;
                    normal += if vector.is_finite() {
                        vector.transform_vector3(source_n) * w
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

    pub(crate) fn morph_weights(&self, sample: Sample) -> [f32; crate::mouth::TOTAL_MORPHS] {
        std::array::from_fn(|i| {
            let w = if i < 5 {
                sample.mouth[i]
            } else if i < crate::mouth::MORPH_COUNT {
                sample.face[i - 5]
            } else {
                sample.raw[i - crate::mouth::MORPH_COUNT].clamp(0., 1.)
            };
            if i < crate::mouth::MORPH_COUNT && self.binary_morphs[i] {
                if w >= 0.5 { 1. } else { 0. }
            } else {
                w
            }
        })
    }

    fn skin_offsets(&self) -> Vec<usize> {
        let mut offsets = Vec::with_capacity(self.skins.len());
        let mut total = 0;
        for skin in &self.skins {
            offsets.push(total);
            total += skin.joints.len();
        }
        offsets
    }

    /// Static per-vertex inputs for GPU skinning: the rest vertices the CPU
    /// path would skin, and influences whose joint indices address one flat
    /// palette across every skin of the rig. None when the CPU path would
    /// also reject the mesh.
    pub(crate) fn gpu_skin_data(&self) -> Option<GpuSkinData> {
        if self.source.is_empty() {
            return None;
        }
        let offsets = self.skin_offsets();
        let joints = self.skins.iter().map(|skin| skin.joints.len()).sum();
        let mut rest = self.source.clone();
        let mut influences = vec![GpuInfluence::default(); rest.len()];
        let mut morph_ranges = vec![[0u32; 2]; rest.len()];
        let mut morph_entries = Vec::new();
        let mut morph_deltas = Vec::new();
        for span in &self.spans {
            let offset = *offsets.get(span.skin)?;
            let skin = &self.skins[span.skin];
            let end = span.first.checked_add(span.vertices.len())?;
            let rest = rest.get_mut(span.first..end)?;
            let influences = influences.get_mut(span.first..end)?;
            for ((v, out), influence) in rest.iter_mut().zip(influences).zip(&span.vertices) {
                v.position = influence.position.to_array();
                v.normal = influence.normal.to_array();
                for k in 0..4 {
                    let weight = influence.weights[k];
                    if weight <= 0. {
                        continue;
                    }
                    let joint = usize::from(influence.joints[k]);
                    if joint >= skin.joints.len() {
                        return None;
                    }
                    out.joints[k] = (offset + joint) as u32;
                    out.weights[k] = weight;
                }
            }
            let ranges = morph_ranges.get_mut(span.first..end)?;
            for (i, range) in ranges.iter_mut().enumerate() {
                let start = morph_entries.len() as u32;
                for (morph, deltas) in span.morphs.iter().enumerate() {
                    let Some([delta, normal]) = deltas.get(i) else {
                        continue;
                    };
                    morph_entries.push([morph as u32, (morph_deltas.len() / 6) as u32]);
                    morph_deltas.extend_from_slice(&[
                        delta.x, delta.y, delta.z, normal.x, normal.y, normal.z,
                    ]);
                }
                *range = [start, morph_entries.len() as u32 - start];
            }
        }
        Some(GpuSkinData {
            rest,
            influences,
            joints,
            morph_ranges,
            morph_entries,
            morph_deltas,
        })
    }

    /// Per-joint palette for a sample, in the flat order
    /// [`Self::gpu_skin_data`] resolves indices against.
    pub(crate) fn gpu_skin_palette(&self, sample: Sample) -> Option<Vec<GpuJoint>> {
        let global = self.skin_world_matrices(sample);
        let mut palette = Vec::with_capacity(self.skins.iter().map(|skin| skin.joints.len()).sum());
        for skin in &self.skins {
            for (&joint, &bind) in skin.joints.iter().zip(&skin.inverse_bind) {
                let point = *global.get(joint)? * bind;
                let normal = point.inverse().transpose();
                palette.push(GpuJoint {
                    point: point.to_cols_array(),
                    normal: normal.to_cols_array(),
                });
            }
        }
        Some(palette)
    }
}

/// Restrict automatic correction to unambiguous, same-facing A-to-T transfers.
fn arm_rest_alignment(source: [Vec3; 3], target: [Vec3; 3]) -> Option<[Quat; 2]> {
    let directions = |p: [Vec3; 3]| -> Option<[Vec3; 2]> {
        Some([(p[1] - p[0]).try_normalize()?, (p[2] - p[1]).try_normalize()?])
    };
    let [s0, s1] = directions(source)?;
    let [t0, t1] = directions(target)?;
    if t0.y.abs() > 0.15 || t1.y.abs() > 0.2 || t0.dot(t1) < 0.95
        || s0.y > -0.35 || s0.dot(t0) < 0.25 || s1.dot(t1) < 0.15 {
        return None;
    }
    Some([Quat::from_rotation_arc(t0, s0), Quat::from_rotation_arc(t1, s1)])
}

#[test]
fn arm_alignment_matches_both_segments_without_mirroring_or_degenerate_inputs() {
    for side in [Vec3::X, -Vec3::X] {
        let target = [Vec3::ZERO, side, side * 2.];
        let elbow = side - Vec3::Y;
        let source = [Vec3::ZERO, elbow, elbow * 2. + Vec3::Z];
        let [a, b] = arm_rest_alignment(source, target).unwrap();
        assert!((a * side).abs_diff_eq(elbow.normalize(), 1e-5));
        assert!((b * side).abs_diff_eq((elbow + Vec3::Z).normalize(), 1e-5));
        assert!(arm_rest_alignment(target, target).is_none());
        assert!(arm_rest_alignment(source, target.map(|v| -v)).is_none());
        assert!(arm_rest_alignment([Vec3::ZERO; 3], target).is_none());
    }
}
