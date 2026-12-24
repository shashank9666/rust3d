//! Bake a prop-relative contact into native hand IK and blend tracks.
use super::*;
use crate::{
    pose_ik::{HandKeys, valid_target},
    project::Project,
};
use anyhow::{Context, ensure};
use glam::Mat4;
use std::collections::BTreeMap;

const MAX_FRAMES: u32 = 240;

#[derive(Clone, Copy)]
struct Follow {
    actor: usize,
    right: bool,
    prop: usize,
    start: u32,
    end: u32,
    release: u32,
}

struct FollowKeys {
    targets: HandKeys,
    blend: BTreeMap<u32, f32>,
}

fn eligible_prop(project: &Project, actor: usize, prop: usize) -> bool {
    prop != actor
        && !project.sequence.socket_attachments.contains_key(&prop)
        && project.actors.get(prop).is_some_and(|item| {
            item.visible
                && item.scene.is_none()
                && item.physics.is_none()
                && project
                    .assets
                    .get(item.asset)
                    .is_some_and(|asset| asset.mesh.rig.is_none() && !asset.animation_only())
        })
}

fn authored_world(project: &Project, index: usize, frame: f32) -> Mat4 {
    let seq = &project.sequence;
    project.actors[index].authored_transform(
        seq.sample_subframe(index, frame),
        project
            .blueprint
            .adjustment_subframe(index, frame, seq.fps)
            .as_ref(),
    )
}

fn solve_bake(project: &Project, follow: Follow) -> anyhow::Result<FollowKeys> {
    let seq = &project.sequence;
    let actor = project
        .actors
        .get(follow.actor)
        .context("Select a character")?;
    let rig = project
        .assets
        .get(actor.asset)
        .and_then(|asset| asset.mesh.rig.as_ref())
        .context("Select a rigged character")?;
    let [_, _, wrist] = rig
        .ik_chain(true, usize::from(follow.right))
        .context("The rig lacks this hand's IK chain")?;
    ensure!(
        eligible_prop(project, follow.actor, follow.prop),
        "Choose a different visible mesh prop with no physics or live socket link"
    );
    ensure!(
        actor.physics.is_none()
            && seq.time_dilation.is_empty()
            && !seq.socket_attachments.contains_key(&follow.actor),
        "Bake requires a character without physics or a live socket, and no sequence time dilation"
    );
    let release_at = follow
        .end
        .checked_add(follow.release)
        .context("Invalid release frame")?;
    ensure!(
        (1..=24).contains(&follow.release)
            && follow.start <= follow.end
            && release_at <= seq.last_frame()
            && release_at - follow.start < MAX_FRAMES,
        "Choose a contact and release range of at most 240 frames within the sequence"
    );
    let free = if follow.right {
        actor.right_hand_keys.is_empty()
            && actor.right_hand_ik_blend.is_empty()
            && actor.right_hand_pole_keys.is_empty()
    } else {
        actor.left_hand_keys.is_empty()
            && actor.left_hand_ik_blend.is_empty()
            && actor.left_hand_pole_keys.is_empty()
    };
    ensure!(
        free,
        "This hand already has target, pole, or blend keys; nothing was replaced"
    );

    let fps = seq.fps;
    let scene = |frame: u32| {
        let at = frame as f32;
        let world = authored_world(project, follow.actor, at);
        let prop = authored_world(project, follow.prop, at);
        (world, prop)
    };
    let sample = |frame: u32, world: Mat4| {
        project
            .blueprint
            .pose_sample(follow.actor, actor, rig, frame as f32, fps, world, None)
    };
    let (world, prop) = scene(follow.start);
    let original = rig
        .joint_position(sample(follow.start, world), wrist)
        .context("No wrist pose")?;
    let offset = prop
        .inverse()
        .transform_point3(world.transform_point3(original));
    ensure!(
        offset.is_finite(),
        "Prop transform at the switch is not invertible"
    );

    let mut targets = HandKeys::new();
    let mut blend = BTreeMap::new();
    if let Some(before) = follow.start.checked_sub(1) {
        blend.insert(before, 0.);
    }
    for frame in follow.start..=release_at {
        let (world, prop) = scene(frame);
        let point = prop.transform_point3(offset);
        let local = world.inverse().transform_point3(point);
        ensure!(valid_target(local), "Invalid target at frame {frame}");
        let strength = if frame <= follow.end {
            1.
        } else {
            let x = (frame - follow.end) as f32 / follow.release as f32;
            1. - x * x * (3. - 2. * x)
        };
        if frame <= follow.end {
            let mut pose = sample(frame, world);
            if follow.right {
                pose.right_hand = Some(local);
                pose.right_hand_ik_blend = 1.;
            } else {
                pose.left_hand = Some(local);
                pose.left_hand_ik_blend = 1.;
            }
            let solved = rig
                .joint_position(pose, wrist)
                .map(|p| world.transform_point3(p));
            ensure!(
                solved.is_some_and(|p| p.distance(point) <= 0.01),
                "Wrist could not reach the prop at frame {frame} (1 cm tolerance); adjust the pose or shorten the contact"
            );
        }
        targets.insert(frame, local);
        // Sample each release frame: the hand blend evaluator holds exact integer keys.
        if frame >= follow.end || frame == follow.start {
            blend.insert(frame, strength);
        }
    }
    Ok(FollowKeys { targets, blend })
}

impl Editor {
    fn bake_follow(&mut self, follow: Follow) -> anyhow::Result<()> {
        let keys = solve_bake(&self.project, follow)?;
        let before = self.history_snapshot();
        let actor = &mut self.project.actors[follow.actor];
        if follow.right {
            actor.right_hand_keys = keys.targets;
            actor.right_hand_ik_blend = keys.blend;
        } else {
            actor.left_hand_keys = keys.targets;
            actor.left_hand_ik_blend = keys.blend;
        }
        self.transport.pause();
        self.pose_draft = None;
        self.dirty = true;
        self.record_edit("Bake Hand Follow", before);
        Ok(())
    }

    pub(super) fn hand_follow_menu(
        &mut self,
        ui: &mut egui::Ui,
        actor: usize,
        start: u32,
        right: bool,
    ) {
        let mut action = None;
        let header = ui.collapsing("Bake Hand Follow", |ui| {
            let last = self.project.sequence.last_frame();
            if last <= start {
                ui.weak("Move the playhead earlier to leave time for release.");
                return;
            }
            let props: Vec<_> = self.project.actors.iter().enumerate()
                .filter(|(i, _)| eligible_prop(&self.project, actor, *i))
                .map(|(i, item)| (i, item.name.as_str())).collect();
            let Some(&(first, _)) = props.first() else {
                ui.weak("Add a visible mesh prop without physics or a live socket link.");
                return;
            };
            let id = ui.id().with((actor, right, start, "hand-follow"));
            let default_release = 4_u32.min(last - start);
            let (mut prop, mut end, mut release) = ui.data(|data| data.get_temp::<(usize, u32, u32)>(id))
                .unwrap_or((first, start.saturating_add(24).min(last - default_release), default_release));
            let chosen = props.iter().find(|(i, _)| *i == prop).copied().unwrap_or(props[0]);
            prop = chosen.0;
            egui::ComboBox::from_id_salt(id.with("prop")).selected_text(chosen.1).show_ui(ui, |ui| {
                for (index, label) in props {
                    ui.selectable_value(&mut prop, index, label);
                }
            });
            let cap = last.min(start.saturating_add(MAX_FRAMES - 1));
            release = release.clamp(1, 24.min(cap - start));
            end = end.clamp(start, cap - release);
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::DragValue::new(&mut end).range(start..=cap - release).prefix("Contact end "));
                ui.add(egui::DragValue::new(&mut release).range(1..=24.min(cap - end)).prefix("Release frames "));
            });
            ui.data_mut(|data| data.insert_temp(id, (prop, end, release)));
            ui.weak(format!("Capture the wrist offset at frame {start}; follow the prop through {end}, then fade to the original pose by {}. Baked position only.", end + release));
            let button = ui.button("Bake Prop Contact");
            #[cfg(test)]
            ui.data_mut(|data| data.insert_temp(egui::Id::new("test-bake-hand-follow"), button.rect));
            if button.clicked() {
                action = Some(Follow { actor, prop, right, start, end, release });
            }
        });
        #[cfg(test)]
        ui.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("test-hand-follow-toggle"),
                header.header_response.rect,
            )
        });
        #[cfg(not(test))]
        let _ = header;
        if let Some(follow) = action {
            self.status = match self.bake_follow(follow) {
                Ok(()) => (
                    true,
                    "Baked editable wrist targets and release; one Undo removes them.".into(),
                ),
                Err(error) => (false, format!("Bake Hand Follow: {error:#}")),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires native adapter for Hand Follow widget and viewport/export sampling"]
    fn prop_relative_hand_follow_switches_without_snap_and_roundtrips() -> anyhow::Result<()> {
        let gpu = crate::editor::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("Avatar.vrm");
        crate::rig::test_hand_avatar(&source)?;
        let mut project = Project::create(dir.path(), "Prop contact")?;
        let avatar = project.import(&source)?;
        let model = project.import(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/demo/Studio sculpture.obj"),
        )?;
        let actor = project.place(avatar)?;
        let prop = project.place(model)?;
        let first = Pose::capture(&project.actors[prop]);
        let mut moved = first;
        moved.position += Vec3::new(0.02, -0.18, 0.06);
        moved.rotation.y += 8.0;
        project.sequence.key(prop, 2, first)?;
        project.sequence.key(prop, 7, moved)?;
        let world = authored_world(&project, actor, 2.0);
        let rig = project.assets[avatar].mesh.rig.as_ref().unwrap();
        let node = rig.ik_chain(true, 0).unwrap()[2];
        let sample = project.blueprint.pose_sample(
            actor,
            &project.actors[actor],
            rig,
            2.0,
            project.sequence.fps,
            world,
            None,
        );
        let wrist = world.transform_point3(rig.joint_position(sample, node).unwrap());
        let offset = authored_world(&project, prop, 2.0)
            .inverse()
            .transform_point3(wrist);

        // An impossible contact must fail before writing any keys.
        let mut impossible = moved;
        impossible.position.x += 5.;
        project.sequence.key(prop, 7, impossible)?;
        let follow = Follow {
            actor,
            prop,
            right: false,
            start: 2,
            end: 7,
            release: 4,
        };
        assert!(solve_bake(&project, follow).is_err());
        assert!(project.actors[actor].left_hand_keys.is_empty());
        project.sequence.key(prop, 7, moved)?;

        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.show_sequencer = true;
        app.select_actor(actor);
        app.seek_sequence(2);
        let ctx = egui::Context::default();
        theme(&ctx);
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(850., 620.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.hand_target_menu(ui, actor, 2, false));
                },
            );
        };
        let click = |app: &mut Editor, id: &str| {
            let pos = ctx
                .data(|d| d.get_temp::<Rect>(egui::Id::new(id)))
                .expect(id)
                .center();
            for pressed in [true, false] {
                draw(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        draw(&mut app, vec![]);
        click(&mut app, "test-hand-follow-toggle");
        for _ in 0..5 {
            draw(&mut app, vec![]);
        }
        click(&mut app, "test-bake-hand-follow");
        assert!(app.status.0, "{}", app.status.1);
        let hand = &app.project.actors[actor];
        assert!(hand.left_hand_keys.contains_key(&2));
        assert!(hand.right_hand_keys.is_empty());
        assert_eq!(hand.left_hand_ik_blend[&30], 0.);
        assert!(
            solve_bake(&app.project, follow).is_err(),
            "existing authoring must not be overwritten"
        );
        app.run_command(&ctx, crate::editor::commands::Action::Undo);
        assert!(app.project.actors[actor].left_hand_keys.is_empty());
        assert!(app.project.actors[actor].left_hand_ik_blend.is_empty());
        app.run_command(&ctx, crate::editor::commands::Action::Redo);
        assert!(app.save());

        let reopened = Project::open_existing(&app.project.root)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), reopened)?;
        app.show_sequencer = true;
        app.select_actor(actor);
        for at in [1, 2, 7, 26, 28, 30, 31] {
            app.seek_sequence(at);
            app.refresh_rig_poses(Some(actor));
            let rig = app.project.assets[avatar].mesh.rig.as_ref().unwrap();
            let pose = app.posed_meshes[&actor].sample;
            let world = app.actor_visual_transform(actor, &app.project.actors[actor]);
            let live_wrist = world.transform_point3(rig.joint_position(pose, node).unwrap());
            let exported =
                super::super::movie::test_export_joint_position(&mut app, actor, node, at)?;
            assert!(
                live_wrist.distance(exported) < 0.0001,
                "preview and export differed at {at}"
            );
            if (2..=26).contains(&at) {
                let desired =
                    authored_world(&app.project, prop, at as f32).transform_point3(offset);
                assert!(
                    live_wrist.distance(desired) <= 0.01,
                    "contact drifted at {at}"
                );
            } else if at != 28 {
                assert!(
                    live_wrist.distance(wrist) < 0.0001,
                    "unexpected IK outside contact at {at}"
                );
            } else {
                assert_eq!(pose.left_hand_ik_blend, 0.5);
            }
        }
        Ok(())
    }
}
