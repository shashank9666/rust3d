//! Infer only an upright humanoid's yaw from two independent semantic pairs.
//! Never infer facing from an extension, root quaternion, arm bend, or node name.
use super::*;

fn lateral(rig: &Rig) -> Option<Vec3> {
    let global = rig.global_poses(&rig.local);
    let point = |name| {
        let node = *rig.humanoid.get(name)?;
        similarity_rotation(*global.get(node)?)?;
        Some(global[node].w_axis.truncate())
    };
    let upright = (point("head")? - point("hips")?).try_normalize()?;
    if upright.dot(Vec3::Y) < 0.9 {
        return None;
    }
    let pair = |left, right| -> Option<Vec3> {
        let v = (point(left)? - point(right)?).try_normalize()?;
        // A crossed, collapsed or strongly tilted rest body is ambiguous.
        if v.y.abs() > 0.35 {
            return None;
        }
        Vec3::new(v.x, 0., v.z).try_normalize()
    };
    let shoulders = pair("leftUpperArm", "rightUpperArm")?;
    let hips = pair("leftUpperLeg", "rightUpperLeg")?;
    if shoulders.dot(hips) < 0.95 {
        return None;
    }
    (shoulders + hips).try_normalize()
}

pub(super) fn forward(rig: &Rig) -> Option<Vec3> {
    lateral(rig)?.cross(Vec3::Y).try_normalize()
}

pub(super) fn source_basis(source: &Rig, target: &Rig) -> Quat {
    let (Some(from), Some(to)) = (lateral(source), lateral(target)) else {
        return Quat::IDENTITY;
    };
    let angle = from.cross(to).y.atan2(from.dot(to));
    if angle.abs() < 1e-6 {
        Quat::IDENTITY
    } else {
        Quat::from_rotation_y(angle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use serde_json::{json, Value};

    // Original small weighted fixture. Rotation axes differ independently of
    // model facing, so a half-turn-only shortcut cannot pass both regressions.
    fn fixture(path: &std::path::Path, a_pose: bool, yaw: f32, axes: bool) -> Result<()> {
        let dx = if a_pose { 0.25 } else { 0.125_f32.sqrt() };
        let dy = if a_pose { -0.25 } else { 0. };
        let bones = [
            ("hips", None, Vec3::new(0., 1., 0.)),
            ("spine", Some(0), Vec3::new(0., 1.3, 0.)),
            ("head", Some(1), Vec3::new(0., 1.8, 0.)),
            ("leftUpperArm", Some(1), Vec3::new(0.2, 1.6, 0.)),
            ("leftLowerArm", Some(3), Vec3::new(0.2 + dx, 1.6 + dy, 0.)),
            (
                "leftHand",
                Some(4),
                Vec3::new(0.2 + dx * 2., 1.6 + dy * 2., 0.),
            ),
            ("rightUpperArm", Some(1), Vec3::new(-0.2, 1.6, 0.)),
            ("rightLowerArm", Some(6), Vec3::new(-0.2 - dx, 1.6 + dy, 0.)),
            (
                "rightHand",
                Some(7),
                Vec3::new(-0.2 - dx * 2., 1.6 + dy * 2., 0.),
            ),
            ("leftUpperLeg", Some(0), Vec3::new(0.1, 1., 0.)),
            ("leftLowerLeg", Some(9), Vec3::new(0.1, 0.5, 0.)),
            ("leftFoot", Some(10), Vec3::new(0.1, 0., 0.)),
            ("rightUpperLeg", Some(0), Vec3::new(-0.1, 1., 0.)),
            ("rightLowerLeg", Some(12), Vec3::new(-0.1, 0.5, 0.)),
            ("rightFoot", Some(13), Vec3::new(-0.1, 0., 0.)),
        ];
        let q = Quat::from_rotation_y(yaw);
        let frames: Vec<_> = (0..bones.len())
            .map(|i| {
                if axes {
                    Quat::from_axis_angle(Vec3::new(1., 2., 3.).normalize(), 0.17 * (i + 1) as f32)
                } else {
                    Quat::IDENTITY
                }
            })
            .collect();
        let mut nodes = Vec::new();
        for (i, &(name, parent, position)) in bones.iter().enumerate() {
            let parent_q = parent.map_or(Quat::IDENTITY, |p| frames[p]);
            let parent_p = parent.map_or(Vec3::ZERO, |p| bones[p].2);
            let children: Vec<_> = bones
                .iter()
                .enumerate()
                .filter_map(|(j, b)| (b.1 == Some(i)).then_some(j))
                .collect();
            nodes.push(json!({"name":name,"translation":(parent_q.conjugate()*(position-parent_p)).to_array(),
                "rotation":(parent_q.conjugate()*frames[i]).to_array(),"children":children}));
        }
        nodes.push(json!({"mesh":0,"skin":0}));
        nodes.push(json!({"name":"Model frame", "rotation":q.to_array(),"children":[0]}));
        let mut bytes = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();
        let mut add = |data: Vec<u8>, count, kind: &str, component| {
            while bytes.len() % 4 != 0 {
                bytes.push(0);
            }
            let view = views.len();
            let accessor = accessors.len();
            views.push(json!({"buffer":0,"byteOffset":bytes.len(),"byteLength":data.len()}));
            bytes.extend(data);
            accessors.push(
                json!({"bufferView":view,"componentType":component,"count":count,"type":kind}),
            );
            accessor
        };
        let floats = |values: Vec<f32>| {
            values
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let points: Vec<_> = bones
            .iter()
            .flat_map(|b| {
                [
                    b.2 + Vec3::new(-0.02, 0., 0.01),
                    b.2 + Vec3::new(0.02, 0., 0.01),
                    b.2 + Vec3::new(0., 0.03, 0.01),
                ]
            })
            .map(|p| q * p)
            .collect();
        let p = add(
            floats(points.iter().flat_map(|p| p.to_array()).collect()),
            points.len(),
            "VEC3",
            5126,
        );
        let w = add(
            floats(points.iter().flat_map(|_| [1., 0., 0., 0.]).collect()),
            points.len(),
            "VEC4",
            5126,
        );
        let j = add(
            (0..bones.len())
                .flat_map(|i| [i as u16, 0, 0, 0].repeat(3))
                .flat_map(u16::to_le_bytes)
                .collect(),
            points.len(),
            "VEC4",
            5123,
        );
        let ib = add(
            floats(
                bones
                    .iter()
                    .enumerate()
                    .flat_map(|(i, b)| {
                        Mat4::from_rotation_translation(q * frames[i], q * b.2)
                            .inverse()
                            .to_cols_array()
                    })
                    .collect(),
            ),
            bones.len(),
            "MAT4",
            5126,
        );
        let times = add(floats(vec![0., 1.]), 2, "SCALAR", 5126);
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for (i, axis, angle) in [
            (0, Vec3::Y, 0.2),
            (3, Vec3::Z, -0.4),
            (4, Vec3::X, 0.3),
            (6, Vec3::X, -0.25),
            (7, Vec3::Z, 0.2),
        ] {
            let parent = bones[i].1.map_or(Quat::IDENTITY, |p| frames[p]);
            let rest = parent.conjugate() * frames[i];
            let end = parent.conjugate() * Quat::from_axis_angle(axis, angle) * frames[i];
            let values = add(
                floats(
                    [rest.to_array(), end.to_array()]
                        .into_iter()
                        .flatten()
                        .collect(),
                ),
                2,
                "VEC4",
                5126,
            );
            channels.push(json!({"sampler":samplers.len(),"target":{"node":i,"path":"rotation"}}));
            samplers.push(json!({"input":times,"output":values,"interpolation":"LINEAR"}));
        }
        let travel = add(floats(vec![0., 1., 0., 0., 1., 0.4]), 2, "VEC3", 5126);
        channels.push(json!({"sampler":samplers.len(),"target":{"node":0,"path":"translation"}}));
        samplers.push(json!({"input":times,"output":travel,"interpolation":"LINEAR"}));
        accessors[p]["min"] = json!(points.iter().copied().reduce(Vec3::min).unwrap().to_array());
        accessors[p]["max"] = json!(points.iter().copied().reduce(Vec3::max).unwrap().to_array());
        accessors[times]["min"] = json!([0.]);
        accessors[times]["max"] = json!([1.]);
        let metadata = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[bones.len(),bones.len()+1]}],
            "nodes":nodes,"meshes":[{"primitives":[{"attributes":{"POSITION":p,"WEIGHTS_0":w,"JOINTS_0":j}}]}],
            "skins":[{"joints":(0..bones.len()).collect::<Vec<_>>(),"inverseBindMatrices":ib}],
            "animations":[{"name":"Asymmetric motion","samplers":samplers,"channels":channels}],
            "buffers":[{"byteLength":bytes.len()}],"bufferViews":views,"accessors":accessors});
        let glb = gltf::binary::Glb {
            header: gltf::binary::Header {
                magic: *b"glTF",
                version: 2,
                length: 0,
            },
            json: serde_json::to_vec(&metadata)?.into(),
            bin: Some(bytes.into()),
        };
        std::fs::write(path, glb.to_vec()?)?;
        Ok(())
    }

    #[test]
    fn facing_and_bone_axes_retarget_independently_without_swapping_sides() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("source.glb");
        fixture(&source, true, 0., false)?;
        let mut project = Project::create(dir.path(), "Facing")?;
        let src = project.import(&source)?;
        let mut cases = Vec::new();
        for (n, yaw, axes) in [
            (0, 0., false),
            (1, std::f32::consts::PI, false),
            (2, 0., true),
            (3, std::f32::consts::PI, true),
            (4, 0.73, true),
        ] {
            let path = dir.path().join(format!("target{n}.glb"));
            fixture(&path, false, yaw, axes)?;
            let asset = project.import(&path)?;
            let actor = project.place(asset)?;
            let index = project.install_retargeted_clip(asset, src, 0, true)?;
            project.actors[actor].animation_sections.push(Section {
                playback: Playback {
                    repeat: false,
                    ..Playback::new(index)
                },
                end: 25,
            });
            cases.push((asset, actor, yaw));
        }
        let sample = |p: &Project, case: (usize, usize, f32), frame| {
            let (asset, actor, yaw) = case;
            let rig = p.assets[asset].mesh.rig.as_ref().unwrap();
            let pose = p.actors[actor].rig_sample(rig, frame, 24);
            let inverse = Quat::from_rotation_y(-yaw);
            let globals = rig.solved_pose(pose).1;
            let joints = rig
                .humanoid
                .iter()
                .map(|(&name, &i)| (name, inverse * globals[i].w_axis.truncate()))
                .collect::<std::collections::BTreeMap<_, _>>();
            let vertices = rig
                .skin_sample(pose)
                .unwrap()
                .iter()
                .map(|v| inverse * Vec3::from_array(v.position))
                .collect::<Vec<_>>();
            (joints, vertices)
        };
        for frame in [0., 3., 6., 12., 18., 24.] {
            let (expected, points) = sample(&project, cases[0], frame);
            if frame == 0. {
                let arm = (expected["leftLowerArm"] - expected["leftUpperArm"]).normalize();
                assert!(
                    arm.abs_diff_eq(Vec3::new(1., -1., 0.).normalize(), 1e-4),
                    "A-to-T rest correction: {arm:?}"
                );
                assert!(expected["leftHand"].x > expected["rightHand"].x);
            }
            for &case in &cases[1..] {
                let (actual, skin) = sample(&project, case, frame);
                for (bone, p) in &expected {
                    assert!(
                        p.distance(actual[bone]) < 2e-5,
                        "case {case:?}, {bone}, frame {frame}: {p:?} != {:?}",
                        actual[bone]
                    );
                }
                for (a, b) in points.iter().zip(skin) {
                    assert!(
                        a.distance(b) < 3e-5,
                        "weighted skin changed with frame/bone basis: {a:?} != {b:?}"
                    );
                }
            }
        }
        project.save()?;
        let reopened = Project::open_existing(&project.root)?;
        for case in cases {
            assert_eq!(sample(&project, case, 12.), sample(&reopened, case, 12.));
        }
        Ok(())
    }

    #[test]
    fn normalized_vrma_keeps_its_rest_pose_and_rotates_travel_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("source.vrma");
        test_vrma_source(&source)?;
        let mut project = Project::create(dir.path(), "VRMA facing")?;
        let source = project.import(&source)?;
        let mut cases = Vec::new();
        for (name, yaw, axes) in [
            ("same", 0., false),
            ("opposite", std::f32::consts::PI, true),
        ] {
            let path = dir.path().join(format!("{name}.glb"));
            fixture(&path, false, yaw, axes)?;
            let target = project.import(&path)?;
            let actor = project.place(target)?;
            let clip = project.install_retargeted_clip(target, source, 0, true)?;
            project.actors[actor].animation_sections.push(Section {
                playback: Playback {
                    repeat: false,
                    ..Playback::new(clip)
                },
                end: 25,
            });
            cases.push((target, actor, yaw));
        }
        for frame in [0., 6., 12., 24.] {
            let points: Vec<_> = cases
                .iter()
                .map(|&(target, actor, yaw)| {
                    let rig = project.assets[target].mesh.rig.as_ref().unwrap();
                    let global = rig
                        .solved_pose(project.actors[actor].rig_sample(rig, frame, 24))
                        .1;
                    rig.humanoid
                        .iter()
                        .map(|(&name, &i)| {
                            (
                                name,
                                Quat::from_rotation_y(-yaw) * global[i].w_axis.truncate(),
                            )
                        })
                        .collect::<std::collections::BTreeMap<_, _>>()
                })
                .collect();
            for (name, a) in &points[0] {
                assert!(
                    a.distance(points[1][name]) < 2e-5,
                    "VRMA {name} frame {frame}"
                );
            }
            assert!(
                points[0]["hips"].abs_diff_eq(Vec3::new(0.25 * frame / 24., 1., 0.), 2e-5),
                "VRMA hip travel must be transformed only once"
            );
            if frame == 0. {
                assert!(
                    (points[0]["leftLowerArm"] - points[0]["leftUpperArm"])
                        .normalize()
                        .abs_diff_eq(Vec3::X, 2e-5),
                    "VRMA normalized rest must not receive A-to-T correction"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn facing_fallback_and_same_facing_preserve_existing_mapping() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let a = dir.path().join("a.glb");
        let b = dir.path().join("b.glb");
        fixture(&a, true, 0., false)?;
        fixture(&b, false, 0., true)?;
        let am = crate::import::load(&a)?;
        let bm = crate::import::load(&b)?;
        let source = am.rig.as_ref().unwrap();
        let target = bm.rig.as_ref().unwrap();
        assert_eq!(source_basis(source, target), Quat::IDENTITY);
        let old = target.retarget_clip(source, 0, true, false)?;
        let new = target.retarget_clip(source, 0, true, true)?;
        assert_eq!(
            serde_json::to_value(
                &old.channels
                    .iter()
                    .map(|c| c.values.iter().map(|v| v.to_array()).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            )?,
            serde_json::to_value(
                &new.channels
                    .iter()
                    .map(|c| c.values.iter().map(|v| v.to_array()).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            )?
        );
        let opposite_path = dir.path().join("opposite.glb");
        fixture(&opposite_path, false, std::f32::consts::PI, true)?;
        let opposite_mesh = crate::import::load(&opposite_path)?;
        let opposite = opposite_mesh.rig.as_ref().unwrap();
        assert!(source_basis(source, opposite).dot(Quat::IDENTITY).abs() < 0.01);
        let mut incomplete = (**source).clone();
        incomplete.humanoid.remove("rightUpperLeg");
        assert_eq!(source_basis(&incomplete, opposite), Quat::IDENTITY);
        let mut crossed = (**source).clone();
        let l = crossed.humanoid["leftUpperLeg"];
        let r = crossed.humanoid["rightUpperLeg"];
        crossed.humanoid.insert("leftUpperLeg", r);
        crossed.humanoid.insert("rightUpperLeg", l);
        assert_eq!(source_basis(&crossed, opposite), Quat::IDENTITY);
        let mut tilted = (**source).clone();
        let root = *tilted
            .order
            .iter()
            .find(|&&i| tilted.parents[i].is_none() && i != 15)
            .unwrap();
        tilted.local[root].rotation = Quat::from_rotation_z(1.);
        assert_eq!(source_basis(&tilted, opposite), Quat::IDENTITY);
        Ok(())
    }

    #[test]
    fn saved_legacy_facing_is_preserved_and_new_clip_does_not_replace_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let a = dir.path().join("a.glb");
        let b = dir.path().join("b.glb");
        fixture(&a, true, 0., false)?;
        fixture(&b, false, std::f32::consts::PI, false)?;
        let mut project = Project::create(dir.path(), "Legacy Facing")?;
        let source = project.import(&a)?;
        let target = project.import(&b)?;
        let actor = project.place(target)?;
        let installed = project.install_retargeted_clip(target, source, 0, true)?;
        project.actors[actor].animation_sections.push(Section {
            playback: Playback {
                repeat: false,
                ..Playback::new(installed)
            },
            end: 25,
        });
        project.save()?;
        let path = project.root.join("scene.re5.json");
        let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        manifest["retargeted"][0]
            .as_object_mut()
            .unwrap()
            .remove("align_facing");
        std::fs::write(&path, serde_json::to_vec_pretty(&manifest)?)?;
        let mut old = Project::open_existing(&project.root)?;
        let rig = old.assets[target].mesh.rig.as_ref().unwrap();
        let expected = rig.retarget_clip(
            old.assets[source].mesh.rig.as_ref().unwrap(),
            0,
            true,
            false,
        )?;
        let values = |clip: &Clip| {
            clip.channels
                .iter()
                .map(|c| c.values.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(values(&expected), values(&rig.clips[installed]));
        let updated = old.install_retargeted_clip(target, source, 0, true)?;
        assert_ne!(installed, updated);
        let rig = old.assets[target].mesh.rig.as_ref().unwrap();
        assert_eq!(values(&expected), values(&rig.clips[installed]));
        assert_ne!(values(&expected), values(&rig.clips[updated]));
        old.save()?;
        let reopened = Project::open_existing(&old.root)?;
        let rig = reopened.assets[target].mesh.rig.as_ref().unwrap();
        assert_eq!(values(&expected), values(&rig.clips[installed]));
        assert_eq!(
            reopened.actors[actor].animation_sections[0].playback.clip,
            installed
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires privately supplied humanoid GLB and VRM paths"]
    fn real_asset_facing_and_arm_transfer_survive_normal_project_workflow() -> Result<()> {
        let source_path =
            std::env::var_os("RUST3D_RETARGET_SOURCE").context("RUST3D_RETARGET_SOURCE")?;
        let target_path =
            std::env::var_os("RUST3D_RETARGET_TARGET").context("RUST3D_RETARGET_TARGET")?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Real facing regression")?;
        let source = project.import(std::path::Path::new(&source_path))?;
        let target = project.import(std::path::Path::new(&target_path))?;
        let actor = project.place(target)?;
        let src = project.assets[source].mesh.rig.as_ref().unwrap();
        let dst = project.assets[target].mesh.rig.as_ref().unwrap();
        let basis = source_basis(src, dst);
        assert!(
            basis.dot(Quat::IDENTITY).abs() < 0.01,
            "this fixture should reproduce opposite facing"
        );
        let clip_count = src.retarget_sources().len();
        let baseline = dst.clone();
        let mut reports = Vec::new();
        for clip in 0..clip_count.min(7) {
            let installed = project.install_retargeted_clip(target, source, clip, false)?;
            let src = project.assets[source].mesh.rig.as_ref().unwrap();
            let dst = project.assets[target].mesh.rig.as_ref().unwrap();
            let mut legacy = (*baseline).clone();
            legacy
                .clips
                .push(legacy.retarget_clip(src, clip, false, false)?);
            let duration = src.clips[clip].duration;
            let mut old_error = 0.;
            let mut new_error = 0.;
            let mut count = 0;
            for step in 0..=24 {
                let frame = duration * 24. * step as f32 / 24.;
                let sg = src
                    .solved_pose(src.sample(
                        Some(Playback {
                            repeat: false,
                            ..Playback::new(clip)
                        }),
                        &[],
                        frame,
                        24,
                    ))
                    .1;
                for (rig, index, error) in [
                    (&legacy, legacy.clips.len() - 1, &mut old_error),
                    (&**dst, installed, &mut new_error),
                ] {
                    let dg = rig
                        .solved_pose(rig.sample(
                            Some(Playback {
                                repeat: false,
                                ..Playback::new(index)
                            }),
                            &[],
                            frame,
                            24,
                        ))
                        .1;
                    for (a, b) in [
                        ("leftUpperArm", "leftLowerArm"),
                        ("leftLowerArm", "leftHand"),
                        ("rightUpperArm", "rightLowerArm"),
                        ("rightLowerArm", "rightHand"),
                    ] {
                        let from = (sg[src.humanoid[b]].w_axis.truncate()
                            - sg[src.humanoid[a]].w_axis.truncate())
                        .normalize();
                        let to = (dg[rig.humanoid[b]].w_axis.truncate()
                            - dg[rig.humanoid[a]].w_axis.truncate())
                        .normalize();
                        *error += (basis * from).dot(to).clamp(-1., 1.).acos().to_degrees();
                    }
                }
                count += 4;
            }
            assert!(
                new_error / (count as f32) < 15.,
                "{} retarget arm angular error {}",
                src.clips[clip].name,
                new_error / count as f32
            );
            assert!(
                new_error < old_error * 0.4,
                "{} did not substantially improve",
                src.clips[clip].name
            );
            reports.push(json!({"clip":src.clips[clip].name,"samples":25,"arm_segments_per_sample":4,
                "legacy_mean_arm_error_degrees":old_error/count as f32,"aligned_mean_arm_error_degrees":new_error/count as f32}));
        }
        let installed = project.install_retargeted_clip(target, source, 0, false)?;
        project.actors[actor].animation_sections.push(Section {
            playback: Playback {
                repeat: false,
                ..Playback::new(installed)
            },
            end: 25,
        });
        let sample = |p: &Project| {
            let rig = p.assets[target].mesh.rig.as_ref().unwrap();
            rig.skin_sample(p.actors[actor].rig_sample(rig, 12., 24))
                .unwrap()
                .iter()
                .map(|v| v.position)
                .collect::<Vec<_>>()
        };
        let before = sample(&project);
        project.save()?;
        let reopened = Project::open_existing(&project.root)?;
        assert_eq!(before, sample(&reopened));
        // Embedded/baked performances remain untouched; only an added clip changes.
        let reopened_rig = reopened.assets[target].mesh.rig.as_ref().unwrap();
        for (a, b) in baseline.clips.iter().zip(&reopened_rig.clips) {
            assert_eq!(
                a.channels
                    .iter()
                    .map(|c| c.values.clone())
                    .collect::<Vec<_>>(),
                b.channels
                    .iter()
                    .map(|c| c.values.clone())
                    .collect::<Vec<_>>()
            );
        }
        let report = json!({"source":source_path.to_string_lossy(),"target":target_path.to_string_lossy(),"basis":basis.to_array(),"weighted_vertices":before.len(),"save_reopen_exact":true,"clips":reports});
        println!("{}", serde_json::to_string_pretty(&report)?);
        if let Some(path) = std::env::var_os("RUST3D_RETARGET_REPORT") {
            std::fs::write(path, serde_json::to_vec_pretty(&report)?)?;
        }
        Ok(())
    }
}
