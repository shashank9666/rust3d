use super::*;
use glam::Mat4;
use crate::sequence::{Interpolation, Sequence};

#[derive(Clone, Copy, Default)]
pub(super) struct Tools {
    start: u32,
    end: Option<u32>,
    all: bool,
    offset: i32,
    percent: Option<u32>,
    grid: u32,
    trail: bool,
    target: Option<(usize, TrailTarget)>,
    ghosts: bool,
    ghost_before: Option<u32>,
    ghost_after: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TrailTarget {
    Joint(usize),
    Hand(bool),
    Foot(bool),
}

impl TrailTarget {
    fn keys(self, actor: &crate::project::Actor) -> Option<&crate::pose_ik::HandKeys> {
        match self {
            Self::Hand(false) => Some(&actor.left_hand_keys),
            Self::Hand(true) => Some(&actor.right_hand_keys),
            Self::Foot(right) => actor.foot_target_keys.get(&crate::pose_ik::Foot::ALL[right as usize]),
            Self::Joint(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Op {
    Retime,
    Bake,
    Unwrap,
}

impl Tools {
    fn edit(self, src: &Sequence, actor: usize, op: Op) -> anyhow::Result<Sequence> {
        let mut out = src.clone();
        let end = self.end.unwrap_or(src.last_frame());
        anyhow::ensure!(
            self.start <= end && end <= src.last_frame(),
            "Invalid frame range"
        );
        let grid = self.grid.max(1);
        let mut total: usize = src.tracks.values().map(|k| k.len()).sum();
        for (&id, old) in &src.tracks {
            if (!self.all && id != actor) || old.is_empty() {
                continue;
            }
            let keys = out.tracks.get_mut(&id).unwrap();
            match op {
                Op::Retime => {
                    keys.retain(|&t, _| t < self.start || t > end);
                    for (&t, &pose) in old.range(self.start..=end) {
                        let hundredths =
                            (t - self.start) as i64 * self.percent.unwrap_or(100) as i64;
                        let snapped =
                            (hundredths + 50 * grid as i64) / (100 * grid as i64) * grid as i64;
                        let target = self.start as i64 + self.offset as i64 + snapped;
                        anyhow::ensure!(
                            (0..=src.last_frame() as i64).contains(&target),
                            "Actor {id}: key outside sequence at {target}"
                        );
                        anyhow::ensure!(
                            keys.insert(target as u32, pose).is_none(),
                            "Actor {id}: key collision at {target}. Reduce snap or increase scale."
                        );
                    }
                }
                Op::Bake => {
                    keys.retain(|&t, _| t < self.start || t > end);
                    total = total - old.len()
                        + keys.len()
                        + ((end - self.start).div_ceil(grid) + 1) as usize;
                    anyhow::ensure!(
                        total <= crate::sequence::MAX_KEYS,
                        "Bake exceeds the key budget. Increase Step or reduce the range."
                    );
                    for frame in (self.start..end)
                        .step_by(grid as usize)
                        .chain(std::iter::once(end))
                    {
                        let mut pose = src
                            .sample(id, frame)
                            .ok_or_else(|| anyhow::anyhow!("No transform sample"))?;
                        if frame < end {
                            pose.interpolation = Interpolation::Linear;
                        }
                        keys.insert(frame, pose);
                    }
                }
                Op::Unwrap => {
                    let mut prev = old.range(..self.start).next_back().map(|(_, p)| p.rotation);
                    for (_, p) in keys.range_mut(self.start..=end) {
                        if let Some(r) = prev {
                            for axis in 0..3 {
                                let delta = p.rotation[axis] - r[axis];
                                if delta.abs() > 180. {
                                    p.rotation[axis] -= (delta / 360.).round() * 360.;
                                }
                            }
                        }
                        prev = Some(p.rotation);
                    }
                }
            }
        }
        anyhow::ensure!(src.tracks != out.tracks, "No transform keys changed");
        Ok(out)
    }
}

impl Editor {
    pub(super) fn motion_controls(&mut self, ui: &mut egui::Ui, actor: usize) {
        let last = self.project.sequence.last_frame();
        let current = self.transport.frame();
        let t = &mut self.motion_tools;
        let mut seed_fk = None;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut t.trail, "Motion trail").on_hover_text(
                "Alt-click a knot to seek. Alt-drag to reposition it in the camera plane.",
            );
            ui.checkbox(&mut t.ghosts, "Onion skin")
                .on_hover_text("Previous and next mesh poses. Blue is earlier, orange is later.");
            if t.ghosts {
                for (label, offset) in [
                    ("Before", &mut t.ghost_before),
                    ("After", &mut t.ghost_after),
                ] {
                    ui.label(label);
                    ui.add(egui::DragValue::new(offset.get_or_insert(1)).range(0..=120))
                        .on_hover_text("Offset in timeline frames. Set to 0 to hide this side.");
                }
            }
        });
        if let Some(asset) = self.project.assets.get(self.project.actors[actor].asset) {
            if t.ghosts && asset.mesh.vertices.len() > 300000 {
                ui.weak("Onion skin preview is limited to 300,000 vertices per actor.");
            }
            if t.trail {
                if let Some(rig) = asset.mesh.rig.as_ref() {
                    let mut targets = Vec::new();
                    for (right, side) in [(false, "Left"), (true, "Right")] {
                        if rig.ik_chain(true, right as usize).is_some() {
                            targets.push((TrailTarget::Hand(right), format!("{side} Hand IK target")));
                        }
                        if rig.ik_chain(false, right as usize).is_some() {
                            targets.push((TrailTarget::Foot(right), format!("{side} Foot IK target")));
                        }
                    }
                    targets.extend(rig.trail_joints().into_iter().map(|(id, label)| {
                        (TrailTarget::Joint(id), label)
                    }));
                    let target = t.target.filter(|(owner, _)| *owner == actor).map(|(_, t)| t);
                    let label = targets.iter().find(|(id, _)| Some(*id) == target)
                        .map_or("Actor origin", |(_, name)| name.as_str());
                    egui::ComboBox::from_label("Trail target")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut t.target, None, "Actor origin");
                            for (id, name) in &targets {
                                ui.selectable_value(&mut t.target, Some((actor, *id)), name);
                            }
                        });
                    match target {
                        Some(TrailTarget::Joint(node)) => {
                            if let Some(driver) = rig.trail_driver(node) {
                                let body = &self.project.actors[actor].body_pose_keys;
                                let keyed = body.get(&driver).is_some_and(|k| k.contains_key(&current));
                                ui.weak(format!("FK trail · {}. Alt-drag a key to adjust this joint.", driver.label()));
                                if ui.add_enabled(!keyed, egui::Button::new("Key current FK pose")).clicked() {
                                    let value = crate::rig::body_pose::sample(body, driver, current as f32);
                                    seed_fk = Some((driver, value));
                                }
                            } else {
                                ui.weak("Read-only pose path: no mapped FK parent control.");
                            }
                        }
                        Some(ik) => {
                            if ik.keys(&self.project.actors[actor]).is_none_or(|keys| keys.is_empty()) {
                                ui.weak("Add an IK target key in Pose or with its viewport handle.");
                            } else {
                                ui.weak("Alt-drag a white knot to move the IK target. Alt-click to seek.");
                            }
                        }
                        None => {}
                    }
                }
            }
        }
        let mut action = None;
        ui.collapsing("Transform dope sheet",|ui|{
            t.start=t.start.min(last);
            let end=t.end.get_or_insert(last);
            *end=(*end).min(last);
            ui.horizontal_wrapped(|ui|{
                ui.checkbox(&mut t.all,"All actors");
                ui.add(egui::DragValue::new(&mut t.start).range(0..=last).prefix("In "));
                if ui.small_button("Set in").clicked(){t.start=current;}
                ui.add(egui::DragValue::new(end).range(0..=last).prefix("Out "));
                if ui.small_button("Set out").clicked(){*end=current;}
                if ui.small_button("Full range").clicked(){t.start=0;*end=last;}
            });
            ui.horizontal_wrapped(|ui|{
                ui.add(egui::DragValue::new(t.percent.get_or_insert(100)).range(1..=2000).suffix("%"));
                ui.add(egui::DragValue::new(&mut t.offset).range(-(last as i32)..=last as i32).prefix("Shift "));
                t.grid=t.grid.max(1);
                ui.add(egui::DragValue::new(&mut t.grid).range(1..=120).prefix("Step "));
            });
            ui.horizontal_wrapped(|ui|{
                if ui.button("Scale & snap").on_hover_text("Scale about In, snap relative to In, then shift. Collisions cancel the entire edit.").clicked(){action=Some(Op::Retime);}
                if ui.button("Bake range").on_hover_text("Replace keys with linear samples at Step intervals, including both endpoints.").clicked(){action=Some(Op::Bake);}
                if ui.button("Euler filter").on_hover_text("Remove rotation jumps above 180 degrees, including deliberate spins.").clicked(){action=Some(Op::Unwrap);}
            });
            ui.weak("Transform keys only. Cuts, audio, clips and lens keys stay at their original frames.");
        });
        if let Some((driver, value)) = seed_fk {
            self.edit_body_pose(actor, driver, current, Some(value));
        }
        if let Some(op) = action {
            let t = self.motion_tools;
            let result = t.edit(&self.project.sequence, actor, op).and_then(|s| {
                s.validate(&self.project.actors)?;
                Ok(s)
            });
            match result {
                Ok(seq) => {
                    let before = self.history_snapshot();
                    self.project.sequence = seq;
                    self.transport.pause();
                    self.pose_draft = None;
                    self.dirty = true;
                    let label = match op {
                        Op::Retime => "Retime transforms",
                        Op::Bake => "Bake transforms",
                        Op::Unwrap => "Filter Euler rotations",
                    };
                    self.record_edit(label, before);
                    self.status = (true, label.into());
                }
                Err(e) => self.status = (false, e.to_string()),
            }
        }
    }

    pub(super) fn motion_overlay(&mut self, ui: &egui::Ui, rect: Rect) {
        let t = self.motion_tools;
        if !self.show_sequencer || (!t.trail && !t.ghosts) || self.chrome.immersive {
            return;
        }
        let Some(id) = self.selected_actor else {
            return;
        };
        let seq = &self.project.sequence;
        let Some(actor) = self.project.actors.get(id).filter(|actor| self.widget_ui.actor_visible(id, actor.visible)) else {
            return;
        };
        let rig = self
            .project
            .assets
            .get(actor.asset)
            .and_then(|a| a.mesh.rig.as_ref());
        let target = t.target.filter(|(owner, _)| *owner == id && rig.is_some())
            .map(|(_, target)| target);
        let ik = target.filter(|target| !matches!(target, TrailTarget::Joint(_)));
        let weighted_pose = |frame| seq.sample_subframe(id, seq.dilated_frame(frame as f32));
        let adjustments = |frame| self.project.blueprint.adjustment(id, frame, seq.fps);
        let world_at = |pose, procedural: Option<crate::blueprint::Adjustment>| {
            self.widget_ui.actor_transform(id, actor.authored_transform(pose, procedural.as_ref()))
        };
        let authored_world = |frame| world_at(weighted_pose(frame), adjustments(frame));
        let (cam, view) = self.displayed_view();
        let eye = cam.ray_for(1., glam::Vec2::ZERO, view).0;
        let matrix = cam.matrix_for(rect.aspect_ratio(), view);
        let painter = ui.painter().with_clip_rect(rect);
        let now = self.transport.frame();
        let before = t.ghost_before.unwrap_or(1);
        let after = t.ghost_after.unwrap_or(1);
        let blue = C::from_rgb(75, 186, 255);
        let orange = C::from_rgb(255, 157, 65);
        if t.ghosts {
            if let Some(asset) = self.project.assets.get(actor.asset) {
                let mesh = &asset.mesh;
                if mesh.vertices.len() <= 300000 {
                    for (at, c) in [
                        (now.checked_sub(before).filter(|_| before > 0), blue),
                        (
                            now.checked_add(after).filter(|v| after > 0 && *v <= seq.last_frame()),
                            orange,
                        ),
                    ] {
                        let Some(frame) = at else {
                            continue;
                        };
                        // Match the ordinary viewport's authored transform at the sampled
                        // playhead. Rig controls, gaze and contact are evaluated in display time.
                        let pose = weighted_pose(frame);
                        let procedural = adjustments(frame);
                        if pose.is_none() && procedural.is_none() && rig.is_none() {
                            continue;
                        }
                        let world = world_at(pose, procedural);
                        let posed = rig.and_then(|r| {
                            r.skin_sample(self.project.character_pose_sample(
                                id, actor, r, frame as f32, seq.fps, world, Some(eye),
                            ))
                        });
                        let vertices = posed.as_deref().unwrap_or(&mesh.vertices);
                        let m = matrix * world;
                        let mut ghost = egui::Mesh::default();
                        for tri in vertices.chunks_exact(3) {
                            let project = |i: usize| {
                                gizmo::project(m, rect, Vec3::from_array(tri[i].position))
                                    .map(|p| p.0)
                            };
                            if let (Some(a), Some(b), Some(d)) =
                                (project(0), project(1), project(2))
                            {
                                let n = ghost.vertices.len() as u32;
                                for point in [a, b, d] {
                                    ghost.colored_vertex(point, c.gamma_multiply(0.12));
                                }
                                ghost.add_triangle(n, n + 1, n + 2);
                            }
                        }
                        if !ghost.indices.is_empty() {
                            painter.add(egui::Shape::mesh(ghost));
                        }
                    }
                }
            }
        }
        if !t.trail {
            return;
        }
        let lo = now.saturating_sub(120);
        let hi = seq.last_frame().min(now + 120);
        if lo > hi {
            return;
        }
        let mut previous = None;
        // The time-dilation integrator runs per sampled transform. Use a coarser
        // path in that mode; actual editable keys are still projected individually.
        let step = if target.is_some() && !seq.time_dilation.is_empty() { 4 } else { 1 };
        for frame in (lo..hi).step_by(step).chain(std::iter::once(hi)) {
            let position = match target {
                Some(TrailTarget::Joint(node)) => rig.and_then(|rig| {
                    let world = authored_world(frame);
                    let pose = self.project.character_pose_sample(
                        id, actor, rig, frame as f32, seq.fps, world, Some(eye),
                    );
                    rig.joint_position(pose, node).map(|p| world.transform_point3(p))
                }),
                Some(ik) => ik.keys(actor)
                    .and_then(|keys| crate::pose_ik::sample_hand(keys, frame as f32))
                    .map(|pos| if matches!(ik, TrailTarget::Hand(_)) {
                        authored_world(frame).transform_point3(pos)
                    } else {
                        pos
                    }),
                None => seq.sample(id, frame).map(|p| p.position),
            };
            let point = position
                .and_then(|p| gizmo::project(matrix, rect, p))
                .map(|v| v.0);
            if let (Some(a), Some(b)) = (previous, point) {
                let c = if frame <= now { blue } else { orange };
                painter.line_segment([a, b], Stroke::new(1.6_f32, c));
                if frame % 5 == 0 {
                    painter.circle_filled(b, 2., c);
                }
            }
            previous = point;
        }
        let mut selected = None;
        let mut fk_change = None;
        if let (Some(TrailTarget::Joint(node)), Some(rig)) = (target, rig) {
            if let Some(driver) = rig.trail_driver(node) {
                if let Some(keys) = actor.body_pose_keys.get(&driver) {
                    for (&frame, _) in keys.range(lo..=hi) {
                        let world = authored_world(frame);
                        let sample = self.project.character_pose_sample(
                            id, actor, rig, frame as f32, seq.fps, world, Some(eye),
                        );
                        let Some(pos) = rig.joint_position(sample, node) else { continue; };
                        if let Some(change) = trail_knot(
                            ui, &painter, rect, matrix, id, target, frame, world.transform_point3(pos),
                        ) {
                            selected = Some((frame, None));
                            fk_change = change.map(|goal| {
                                use crate::rig::body_pose::Channel;
                                let role = driver.role();
                                let controlled_by_ground = driver == Channel::Pelvis
                                    || driver == Channel::HipsRotation || role.ends_with("Leg")
                                    || role.ends_with("Foot") || role.ends_with("Toes");
                                anyhow::ensure!(!actor.landscape_foot_ik || !controlled_by_ground,
                                    "Turn off automatic Landscape Foot Placement to edit this FK path");
                                rig.move_trail_joint(sample, node, world.inverse().transform_point3(goal))
                            });
                        }
                    }
                }
            }
        } else if let Some(ik) = ik {
            let Some(keys) = ik.keys(actor) else { return; };
            for (&frame, &value) in keys.range(lo..=hi) {
                let world = match ik {
                    TrailTarget::Hand(_) => authored_world(frame),
                    _ => Mat4::IDENTITY,
                };
                let pos = world.transform_point3(value);
                if let Some(change) = trail_knot(ui, &painter, rect, matrix, id, target, frame, pos) {
                    selected = Some((frame, change.map(|p| world.inverse().transform_point3(p))));
                }
            }
        } else if target.is_none() {
            let Some(keys) = seq.tracks.get(&id) else { return; };
            for (&frame, pose) in keys.range(lo..=hi) {
                if let Some(change) = trail_knot(ui, &painter, rect, matrix, id, target, frame, pose.position) {
                    selected = Some((frame, change));
                }
            }
        }

        if let Some((frame, change)) = selected {
            if let Some(result) = fk_change {
                match result {
                    Ok((driver, value)) => { self.edit_body_pose(id, driver, frame, Some(value)); }
                    Err(error) => self.status = (false, error.to_string()),
                }
            }
            if let Some(pos) = change {
                match ik {
                    Some(TrailTarget::Hand(right)) => {
                        self.edit_hand_target(id, frame, Some(pos), false, right);
                    }
                    Some(TrailTarget::Foot(right)) => {
                        self.edit_foot_ik_target(id, crate::pose_ik::Foot::ALL[right as usize], frame, Some(pos), false, false);
                    }
                    _ => {
                        let before = self.history_snapshot();
                        let mut key = self.project.sequence.tracks[&id][&frame];
                        key.position = pos;
                        if let Err(e) = self.project.sequence.key(id, frame, key) {
                            self.status = (false, e.to_string());
                            return;
                        }
                        self.dirty = true;
                        self.record_edit("Move motion trail knot", before);
                    }
                }
            }
            self.seek_sequence(frame);
        }
    }

}

// Some(None) means seek without modifying the track; a dragged knot returns a
// world point at the same clip depth, regardless of projection or camera roll.
fn trail_knot(
    ui: &egui::Ui, painter: &egui::Painter, rect: Rect, matrix: Mat4,
    actor: usize, target: Option<TrailTarget>, frame: u32, world: Vec3,
) -> Option<Option<Vec3>> {
    let (point, _) = gizmo::project(matrix, rect, world)?;
    painter.circle_filled(point, 4., C::WHITE);
    if !rect.contains(point) || !ui.input(|i| i.modifiers.alt) { return None; }
    let response = ui.interact(
        Rect::from_center_size(point, egui::vec2(14., 14.)),
        ui.id().with(("motion-knot", actor, target, frame)),
        egui::Sense::click_and_drag(),
    );
    if response.clicked() { return Some(None); }
    if !response.dragged() && !response.drag_stopped() { return None; }
    let grab_id = response.id.with("grab-offset");
    if let Some(start) = ui.input(|i| i.pointer.press_origin()) {
        ui.data_mut(|d| d.insert_temp(grab_id, point - start));
    }
    let offset = ui.data(|d| d.get_temp::<egui::Vec2>(grab_id)).unwrap_or_default();
    let goal = ui.input(|i| i.pointer.interact_pos())? + offset;
    painter.line_segment([point, goal], Stroke::new(2_f32, C::WHITE));
    painter.circle_filled(goal, 5., C::from_rgb(255, 157, 65));
    if !response.drag_stopped() { return None; }
    ui.data_mut(|d| d.remove::<egui::Vec2>(grab_id));
    if goal.distance_sq(point) < 0.01 { return Some(None); }
    let clip = matrix * world.extend(1.);
    let x = 2. * (goal.x - rect.left()) / rect.width() - 1.;
    let y = 1. - 2. * (goal.y - rect.top()) / rect.height();
    let p = matrix.inverse() * glam::Vec4::new(x * clip.w, y * clip.w, clip.z, clip.w);
    let world = p.truncate() / p.w;
    world.is_finite().then_some(Some(world))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        project::{Project, SceneActorKind},
        sequence::Pose,
    };
    fn fixture() -> Sequence {
        let mut seq = Sequence::default();
        for actor in 0..2 {
            for at in [0, 4, 10] {
                seq.key(
                    actor,
                    at,
                    Pose {
                        position: Vec3::X * at as f32,
                        rotation: Vec3::Y * if at == 0 { 350. } else { 10. },
                        scale: 1.,
                        scale_axes: Vec3::ONE,
                        interpolation: Interpolation::Linear,
                    },
                )
                .unwrap();
            }
        }
        seq
    }
    #[test]
    fn all_or_nothing() {
        let mut src = fixture();
        let t = Tools {
            end: Some(4),
            all: true,
            offset: 1,
            percent: Some(150),
            grid: 4,
            ..Default::default()
        };
        let out = t.edit(&src, 0, Op::Retime).unwrap();
        for id in 0..2 {
            assert_eq!(out.tracks[&id][&9], src.tracks[&id][&4]);
        }
        src.key(1, 9, src.tracks[&1][&4]).unwrap();
        let original = src.tracks.clone();
        assert!(t.edit(&src, 0, Op::Retime).is_err());
        assert_eq!(src.tracks, original);
        assert!(Tools { offset: -1, ..t }.edit(&src, 0, Op::Retime).is_err());
        assert!(Tools {
            percent: Some(1),
            ..t
        }
        .edit(&src, 0, Op::Retime)
        .is_err());
    }
    #[test]
    fn bake_euler_and_reopen() -> anyhow::Result<()> {
        let mut src = fixture();
        src.set_interpolation(0, 0, Interpolation::EaseInOut);
        let t = Tools {
            end: Some(10),
            ..Default::default()
        };
        let baked = t.edit(&src, 0, Op::Bake)?;
        assert_eq!(src.tracks[&1], baked.tracks[&1]);
        for frame in 0..=10 {
            assert_eq!(
                baked.sample(0, frame).unwrap().position,
                src.sample(0, frame).unwrap().position
            );
        }
        let filtered = t.edit(&src, 0, Op::Unwrap)?;
        assert_eq!(filtered.tracks[&0][&4].rotation.y, 370.);
        let tmp = tempfile::tempdir()?;
        let mut project = Project::create(tmp.path(), "Motion tools")?;
        let id = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        project.sequence.tracks.insert(id, baked.tracks[&0].clone());
        project.save()?;
        let loaded = Project::open_existing(&project.root)?;
        assert_eq!(loaded.sequence.tracks[&id], baked.tracks[&0]);
        Ok(())
    }
}

#[test]
#[ignore = "native GPU for editor transform trail and onion skins"]
fn motion_knots_and_ghosts() -> anyhow::Result<()> {
    let state = super::tests::offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(
        Viewport::new(&state),
        Project::create(dir.path(), "Motion studio")?,
    )?;
    let demo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/demo/Studio sculpture.obj");
    assert!(app.import_file(demo, false));
    app.place_selected();
    app.drawer_open = false;
    app.frame_selected();
    app.show_sequencer = true;
    app.motion_tools = Tools {
        trail: true,
        ghosts: true,
        ghost_before: Some(3),
        ghost_after: Some(3),
        ..Default::default()
    };
    let id = app.selected_actor.unwrap();
    let mut pose = crate::sequence::Pose::capture(&app.project.actors[id]);
    pose.position = app.camera.target;
    let origin = pose.position;
    app.project.sequence.key(id, 0, pose)?;
    pose.position.x += 0.3;
    app.project.sequence.key(id, 10, pose)?;
    app.seek_sequence(5);
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100., 720.));
    let mods = egui::Modifiers::ALT;
    let draw = |app: &mut Editor, events| {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                modifiers: mods,
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.motion_overlay(ui, rect));
            },
        );
        output
            .shapes
            .into_iter()
            .filter(|s| matches!(&s.shape,egui::Shape::Mesh(m) if !m.indices.is_empty()))
            .count()
    };
    let start = rect.center();
    let end = start + egui::vec2(43., 28.);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: mods,
    };
    for _ in 0..2 {
        draw(&mut app, vec![egui::Event::PointerMoved(start)]);
    }
    assert_eq!(draw(&mut app, vec![]), 2);
    draw(&mut app, vec![button(start, true)]);
    draw(&mut app, vec![egui::Event::PointerMoved(end)]);
    draw(&mut app, vec![button(end, false)]);
    let changed = app.project.sequence.tracks[&id][&0].position;
    assert_ne!(origin, changed);
    let (cam, config) = app.displayed_view();
    let point = gizmo::project(cam.matrix_for(rect.aspect_ratio(), config), rect, changed)
        .unwrap()
        .0;
    assert!(
        point.distance(end) < 1.,
        "projected {point:?}, expected {end:?}"
    );
    app.run_command(&ctx, super::commands::Action::Undo);
    assert_eq!(app.project.sequence.tracks[&id][&0].position, origin);
    Ok(())
}

#[test]
#[ignore = "native adapter for the rigged onion skin overlay"]
fn onion_skin_tracks_rig_and_retimed_world_transform() -> anyhow::Result<()> {
    let state = super::tests::offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("Arm.vrm");
    crate::rig::test_hand_avatar(&source)?;
    let mut project = Project::create(dir.path(), "Rigged onion skins")?;
    let asset = project.import(&source)?;
    let id = project.place(asset)?;
    project.actors[id].playback = Some(crate::rig::Playback::new(0));
    let mut root = crate::sequence::Pose::capture(&project.actors[id]);
    root.position.x -= 0.4;
    project.sequence.key(id, 0, root)?;
    root.position.x += 1.6;
    project.sequence.key(id, 32, root)?;
    project.sequence.time_dilation.insert(0, 0.5);

    let mut app = Editor::from_project(Viewport::new(&state), project)?;
    app.selected_actor = Some(id);
    app.show_sequencer = true;
    app.frame_selected();
    app.camera.distance *= 2.;
    app.motion_tools = Tools {
        ghosts: true,
        ghost_before: Some(10),
        ghost_after: Some(7),
        ..Default::default()
    };
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100., 720.));
    let draw = |app: &mut Editor| {
        let out = ctx.run(egui::RawInput {
            screen_rect: Some(rect), ..Default::default()
        }, |ctx| { egui::CentralPanel::default().show(ctx, |ui| app.motion_overlay(ui, rect)); });
        out.shapes.into_iter().filter_map(|s| match s.shape {
            egui::Shape::Mesh(m) if !m.indices.is_empty() => Some(m),
            _ => None,
        }).collect::<Vec<_>>()
    };
    app.seek_sequence(12);
    let ghosts = draw(&mut app);
    assert_eq!(ghosts.len(), 2);
    assert_eq!(app.transport.frame(), 12);
    let mut deforms = false;
    for (ghost, frame) in ghosts.iter().zip([2, 19]) {
        app.seek_sequence(frame);
        let (cam, config) = app.displayed_view();
        let actor = &app.project.actors[id];
        let mesh = &app.project.assets[asset].mesh;
        let rig = mesh.rig.as_ref().unwrap();
        let world = app.actor_visual_transform(id, actor);
        let sample = actor.evaluated_rig_sample_for_eye(
            rig, frame as f32, app.project.sequence.fps, || world,
            cam.ray_for(1., glam::Vec2::ZERO, config).0,
        );
        let vertices = rig.skin_sample(sample).expect("rig avatar must skin");
        deforms |= vertices.iter().zip(&mesh.vertices).any(|(posed, rest)| {
            Vec3::from_array(posed.position).distance(Vec3::from_array(rest.position)) > 0.01
        });
        assert_eq!(ghost.vertices.len(), vertices.len());
        let projection = cam.matrix_for(rect.aspect_ratio(), config) * world;
        for (got, vertex) in ghost.vertices.iter().zip(&vertices) {
            let point = gizmo::project(projection, rect, Vec3::from_array(vertex.position)).unwrap().0;
            assert!(point.distance(got.pos) < 0.01, "frame {frame}: {point:?} != {:?}", got.pos);
        }
    }
    assert!(deforms, "fixture must test genuine skin deformation, not only actor travel");
    app.seek_sequence(12);
    app.motion_tools.ghost_before = Some(0);
    let future_only = draw(&mut app);
    assert_eq!(future_only.len(), 1);
    assert_eq!(future_only[0], ghosts[1]);
    app.seek_sequence(app.project.sequence.last_frame());
    assert!(draw(&mut app).is_empty(), "no ghost beyond sequence end");
    app.seek_sequence(12);
    app.project.actors[id].visible = false;
    assert!(draw(&mut app).is_empty(), "hidden actor must not show ghosts");
    Ok(())
}

#[test]
#[ignore = "native adapter for hand and foot trajectory interaction"]
fn ik_target_trail_drags_key_without_touching_pose_or_transform_tracks() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let mods = egui::Modifiers::ALT;
    let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100., 720.));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: mods,
    };
    for target in [TrailTarget::Hand(false), TrailTarget::Foot(false)] {
        let ctx = egui::Context::default();
        theme(&ctx);
        let dir = tempfile::tempdir()?;
        let fixture = dir.path().join("Limb.vrm");
        let hand = matches!(target, TrailTarget::Hand(_));
        if hand { crate::rig::test_hand_avatar(&fixture)?; }
        else { crate::rig::test_foot_avatar(&fixture)?; }
        let mut project = Project::create(dir.path(), "IK trajectory")?;
        let asset = project.import(&fixture)?;
        let actor = project.place(asset)?;
        let mut pose = crate::sequence::Pose::capture(&project.actors[actor]);
        pose.rotation.y = 31.;
        pose.scale = 1.3;
        project.sequence.key(actor, 0, pose)?;
        pose.position.x += 0.4;
        project.sequence.key(actor, 10, pose)?;
        let authored = project.sequence.tracks.clone();

        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.selected_actor = Some(actor);
        app.show_sequencer = true;
        app.frame_selected();
        app.camera.distance *= 1.6;
        app.motion_tools = Tools { trail: true, target: Some((actor, target)), ..Default::default() };
        let foot = crate::pose_ik::Foot::Left;
        let key = Vec3::new(-0.20, 0.70, 0.02);
        let other = Vec3::new(0.35, 0.90, 0.);
        for (at, p) in [(2, key), (10, other)] {
            if hand { assert!(app.edit_hand_target(actor, at, Some(p), false, false)); }
            else { assert!(app.edit_foot_ik_target(actor, foot, at, Some(p), false, false)); }
        }
        app.drawer_open = false;
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(bounds), modifiers: mods, events, ..Default::default()
            }, |ctx| app.draw(ctx));
        };
        app.seek_sequence(2);
        draw(&mut app, vec![]);
        draw(&mut app, vec![]);
        let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect")))
            .expect("editor viewport");
        let (camera, view) = app.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), view);
        let world = if hand { app.actor_visual_transform(actor, &app.project.actors[actor]) }
            else { Mat4::IDENTITY };
        let world_key = world.transform_point3(key);
        let start = gizmo::project(matrix, rect, world_key).unwrap().0;
        app.seek_sequence(6);
        let end = start + egui::vec2(41., -23.);
        assert!(rect.contains(start) && rect.contains(end));
        for _ in 0..2 { draw(&mut app, vec![egui::Event::PointerMoved(start)]); }
        draw(&mut app, vec![button(start, true)]);
        draw(&mut app, vec![egui::Event::PointerMoved(end)]);
        draw(&mut app, vec![button(end, false)]);

        assert_eq!(app.transport.frame(), 2);
        let keys = target.keys(&app.project.actors[actor]).unwrap();
        assert_ne!(keys[&2], key);
        assert_eq!(keys[&10], other);
        let moved = keys[&2];
        assert_eq!(app.displayed_view().0, camera, "a trail drag must not orbit the camera");
        let projected = gizmo::project(matrix, rect, world.transform_point3(moved)).unwrap().0;
        assert!(projected.distance(end) < 0.1, "{projected:?} != {end:?}");
        assert_eq!(app.project.sequence.tracks, authored);
        assert!(app.project.actors[actor].foot_keys.is_empty());
        assert!(app.project.actors[actor].body_pose_keys.is_empty());
        app.run_command(&ctx, super::commands::Action::Undo);
        assert_eq!(target.keys(&app.project.actors[actor]).unwrap()[&2], key);
        app.run_command(&ctx, super::commands::Action::Redo);
        assert!(app.save());
        let loaded = Project::open_existing(&app.project.root)?;
        assert_eq!(target.keys(&loaded.actors[actor]).unwrap()[&2], moved);
    }
    Ok(())
}


#[test]
#[ignore = "native adapter for mapped FK trajectory interaction"]
fn fk_joint_trail_rotates_parent_without_changing_bone_length() -> anyhow::Result<()> {
    use crate::rig::body_pose::Channel;
    let gpu = super::tests::offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let fixture = dir.path().join("Arm.vrm");
    crate::rig::test_hand_avatar(&fixture)?;
    let mut project = Project::create(dir.path(), "FK trajectory")?;
    let asset = project.import(&fixture)?;
    let actor = project.place(asset)?;
    project.actors[actor].position = Vec3::new(0.25, 0.1, 0.);
    project.actors[actor].rotation.y = 16.;
    let wrist = 3;
    let driver = Channel::LeftLowerArm;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    app.selected_actor = Some(actor);
    app.show_sequencer = true;
    app.drawer_open = false;
    app.frame_selected();
    app.camera.distance *= 1.5;
    app.motion_tools = Tools {
        trail: true, target: Some((actor, TrailTarget::Joint(wrist))), ..Default::default()
    };
    assert!(app.edit_body_pose(actor, driver, 2, Some(Vec3::ZERO)));
    let next = Vec3::new(0., 0., 34.);
    assert!(app.edit_body_pose(actor, driver, 9, Some(next)));

    let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(1100., 720.));
    let mods = egui::Modifiers::ALT;
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(bounds), modifiers: mods, events, ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: mods,
    };
    let pose_points = |project: &Project| {
        let item = &project.actors[actor];
        let rig = project.assets[asset].mesh.rig.as_ref().unwrap();
        assert_eq!(rig.trail_driver(wrist), Some(driver));
        let world = item.transform();
        let sample = project.character_pose_sample(actor, item, rig, 2., project.sequence.fps, world, None);
        let m = rig.posed_joint_matrices(sample);
        [rig.joint_parent(wrist).unwrap(), wrist].map(|j| world.transform_point3(m[j].w_axis.truncate()))
    };
    app.seek_sequence(2);
    draw(&mut app, vec![]);
    draw(&mut app, vec![]);
    let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect")))
        .expect("editor viewport");
    let (camera, view) = app.displayed_view();
    let projection = camera.matrix_for(rect.aspect_ratio(), view);
    let [pivot, old] = pose_points(&app.project);
    let start = gizmo::project(projection, rect, old).unwrap().0;
    let end = start + egui::vec2(41., -14.);
    assert!(rect.contains(start) && rect.contains(end));
    app.seek_sequence(5);
    for _ in 0..2 { draw(&mut app, vec![egui::Event::PointerMoved(start)]); }
    draw(&mut app, vec![button(start, true)]);
    draw(&mut app, vec![egui::Event::PointerMoved(end)]);
    draw(&mut app, vec![button(end, false)]);
    assert_eq!(app.transport.frame(), 2);
    assert_eq!(app.displayed_view().0, camera);
    let rig_keys = &app.project.actors[actor].body_pose_keys;
    let key = rig_keys[&driver][&2];
    assert_ne!(key, Vec3::ZERO, "{}", app.status.1);
    assert_eq!(rig_keys[&driver][&9], next);
    assert_eq!(rig_keys.len(), 1);
    let [new_pivot, moved] = pose_points(&app.project);
    assert!(new_pivot.distance(pivot) < 1e-5);
    assert!((moved.distance(pivot) - old.distance(pivot)).abs() < 1e-5);
    let point = gizmo::project(projection, rect, moved).unwrap().0;
    assert!(point.distance(end) < start.distance(end) * 0.55, "{point:?} not nearer to {end:?}");
    assert!(app.project.sequence.tracks.is_empty());
    assert!(app.project.actors[actor].left_hand_keys.is_empty());
    app.run_command(&ctx, super::commands::Action::Undo);
    assert_eq!(app.project.actors[actor].body_pose_keys[&driver][&2], Vec3::ZERO);
    app.run_command(&ctx, super::commands::Action::Redo);
    assert!(app.save());
    let restored = Project::open_existing(&app.project.root)?;
    assert_eq!(restored.actors[actor].body_pose_keys[&driver][&2], key);
    assert!(pose_points(&restored)[1].distance(moved) < 1e-5);

    let item = &restored.actors[actor];
    let rig = restored.assets[asset].mesh.rig.as_ref().unwrap();
    let mut planted = item.rig_sample(rig, 2., restored.sequence.fps);
    let hand = rig.joint_position(planted, wrist).unwrap();
    planted.left_hand = Some(hand);
    planted.left_hand_ik_blend = 1.;
    assert!(rig.move_trail_joint(planted, wrist, hand + Vec3::Z * 0.35).is_err(),
        "do not move a path marker currently held by an IK grip");
    Ok(())
}
