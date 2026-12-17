use super::*;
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
    joint: Option<(usize, usize)>,
    ghosts: bool,
    step: u32,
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
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut t.trail, "Motion trail").on_hover_text(
                "Alt-click a knot to seek. Alt-drag to reposition it in the camera plane.",
            );
            ui.checkbox(&mut t.ghosts, "Onion skin")
                .on_hover_text("Previous and next mesh poses. Blue is earlier, orange is later.");
            t.step = t.step.max(1);
            ui.add(
                egui::DragValue::new(&mut t.step)
                    .range(1..=120)
                    .suffix(" frames"),
            );
        });
        if let Some(asset) = self.project.assets.get(self.project.actors[actor].asset) {
            if t.ghosts && asset.mesh.vertices.len() > 300000 {
                ui.weak("Onion skin preview is limited to 300,000 vertices per actor.");
            }
            if t.trail {
                if let Some(rig) = asset.mesh.rig.as_ref() {
                    let joints = rig.trail_joints();
                    let label = joints
                        .iter()
                        .find(|(i, _)| t.joint == Some((actor, *i)))
                        .map_or("Actor origin", |(_, name)| name.as_str());
                    egui::ComboBox::from_label("Trail target")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut t.joint, None, "Actor origin");
                            for (id, name) in joints {
                                ui.selectable_value(&mut t.joint, Some((actor, id)), name);
                            }
                        });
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
        if let Some(op) = action {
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
        let actor = &self.project.actors[id];
        let rig = self
            .project
            .assets
            .get(actor.asset)
            .and_then(|a| a.mesh.rig.as_ref());
        let joint = t
            .joint
            .filter(|(owner, _)| *owner == id)
            .and_then(|(_, node)| rig.map(|r| (r, node)));
        let (cam, view) = self.displayed_view();
        let matrix = cam.matrix_for(rect.aspect_ratio(), view);
        let painter = ui.painter().with_clip_rect(rect);
        let now = self.transport.frame();
        let step = t.step.max(1);
        let blue = C::from_rgb(75, 186, 255);
        let orange = C::from_rgb(255, 157, 65);
        if t.ghosts {
            let actor = &self.project.actors[id];
            if let Some(asset) = self.project.assets.get(actor.asset) {
                let mesh = &asset.mesh;
                if mesh.vertices.len() <= 300000 {
                    for (at, c) in [
                        (now.checked_sub(step), blue),
                        (
                            now.checked_add(step).filter(|v| *v <= seq.last_frame()),
                            orange,
                        ),
                    ] {
                        let Some(frame) = at else {
                            continue;
                        };
                        let mut a = actor.clone();
                        if let Some(pose) = seq.sample(id, frame) {
                            pose.apply(&mut a);
                        } else if rig.is_none() {
                            continue;
                        }
                        let posed = rig.and_then(|r| {
                            r.skin_sample(actor.evaluated_rig_sample(
                                r,
                                frame as f32,
                                seq.fps,
                                || a.transform(),
                            ))
                        });
                        let vertices = posed.as_deref().unwrap_or(&mesh.vertices);
                        let m = matrix * a.transform();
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
                        painter.add(egui::Shape::mesh(ghost));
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
        for frame in lo..=hi {
            let pose = seq.sample(id, frame);
            let position = if let Some((rig, node)) = joint {
                let transform = if let Some(p) = pose {
                    let mut a = actor.clone();
                    p.apply(&mut a);
                    a.transform()
                } else {
                    actor.transform()
                };
                let sample = actor.evaluated_rig_sample(rig, frame as f32, seq.fps, || transform);
                rig.joint_position(sample, node)
                    .map(|local| transform.transform_point3(local))
            } else {
                pose.map(|p| p.position)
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
        if joint.is_some() {
            return;
        }
        let Some(keys) = seq.tracks.get(&id) else {
            return;
        };
        let mut selected = None;
        for (&frame, pose) in keys.range(lo..=hi) {
            let Some((point, _)) = gizmo::project(matrix, rect, pose.position) else {
                continue;
            };
            painter.circle_filled(point, 4., C::WHITE);
            if !rect.contains(point) || !ui.input(|i| i.modifiers.alt) {
                continue;
            }
            let response = ui.interact(
                Rect::from_center_size(point, egui::vec2(14., 14.)),
                ui.id().with(("motion-knot", id, frame)),
                egui::Sense::click_and_drag(),
            );
            if response.clicked() {
                selected = Some((frame, None));
            }
            if response.dragged() || response.drag_stopped() {
                // egui clears press_origin on release. Keep the grab offset until the commit.
                let grab_id = response.id.with("grab-offset");
                if let Some(start) = ui.input(|i| i.pointer.press_origin()) {
                    ui.data_mut(|d| d.insert_temp(grab_id, point - start));
                }
                let offset = ui
                    .data(|d| d.get_temp::<egui::Vec2>(grab_id))
                    .unwrap_or_default();
                let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) else {
                    continue;
                };
                let target = pointer + offset;
                painter.line_segment([point, target], Stroke::new(2_f32, C::WHITE));
                painter.circle_filled(target, 5., orange);
                if response.drag_stopped() {
                    ui.data_mut(|d| d.remove::<egui::Vec2>(grab_id));
                    let w = (matrix * pose.position.extend(1.)).w;
                    let delta = target - point;
                    let right = matrix.row(0).truncate();
                    let up = matrix.row(1).truncate();
                    let mut key = *pose;
                    key.position += right
                        * (2. * delta.x * w / (rect.width() * right.length_squared()))
                        - up * (2. * delta.y * w / (rect.height() * up.length_squared()));
                    selected = Some((frame, Some(key)));
                }
            }
        }
        if let Some((frame, change)) = selected {
            if let Some(key) = change {
                let before = self.history_snapshot();
                if let Err(e) = self.project.sequence.key(id, frame, key) {
                    self.status = (false, e.to_string());
                    return;
                }
                self.dirty = true;
                self.record_edit("Move motion trail knot", before);
            }
            self.seek_sequence(frame);
        }
    }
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
        step: 3,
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
