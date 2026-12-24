use super::*;
use crate::skeleton::{self, BoneLod, Skeleton, Socket};

#[derive(Clone, Default)]
struct Draft {
    socket: Socket,
    selected: Option<usize>,
    name: String,
    target: Option<usize>,
    start: u32,
    end: u32,
    replace: bool,
    hand: bool,
    search: String,
    inspect_joint: Option<usize>,
    joint_alias: String,
    bone_lod: BoneLod,
    hips: bool,
}

impl Editor {
    pub(super) fn paint_socket(&self, ui: &egui::Ui, rect: Rect) {
        let bone_marker = egui::Id::new("skeleton-joint-preview");
        if let Some((owner, p)) = ui.data_mut(|data| data.remove_temp::<(usize, Vec3)>(bone_marker)) {
            if self.selected_actor == Some(owner) && self.show_sequencer {
                let (camera, config) = self.displayed_view();
                let matrix = camera.matrix_for(rect.aspect_ratio(), config);
                if let Some((point, _)) = super::gizmo::project(matrix, rect, p) {
                    ui.painter().with_clip_rect(rect).circle_stroke(
                        point, 8., egui::Stroke::new(2_f32, C::YELLOW),
                    );
                }
            }
        }
        let marker = egui::Id::new("socket-world-preview");
        let Some((owner, world)) =
            ui.data_mut(|data| data.remove_temp::<(usize, glam::Mat4)>(marker))
        else {
            return;
        };
        if self.selected_actor != Some(owner) || !self.show_sequencer {
            return;
        }
        let (camera, config) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), config);
        let p = world.w_axis.truncate();
        let Some((start, _)) = super::gizmo::project(matrix, rect, p) else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect);
        for (axis, color) in [
            (world.x_axis, C::LIGHT_RED),
            (world.y_axis, C::LIGHT_GREEN),
            (world.z_axis, C::LIGHT_BLUE),
        ] {
            let end = p + axis.truncate().normalize_or_zero() * 0.15;
            if let Some((point, _)) = super::gizmo::project(matrix, rect, end) {
                painter.line_segment([start, point], egui::Stroke::new(2_f32, color));
            }
        }
        painter.circle_stroke(start, 5., egui::Stroke::new(2_f32, C::WHITE));
    }

    pub(super) fn socket_controls(&mut self, ui: &mut egui::Ui, owner: usize) {
        let asset = self.project.actors[owner].asset;
        let Some(rig) = self.project.assets[asset].mesh.rig.clone() else {
            return;
        };
        if rig.animation_only() {
            return;
        }
        ui.collapsing("Skeleton, sockets and virtual bones", |ui| {
            self.skeleton_panel(ui, owner, asset, &rig);
        });
    }

    fn skeleton_panel(
        &mut self,
        ui: &mut egui::Ui,
        owner: usize,
        asset: usize,
        rig: &crate::rig::Rig,
    ) {
        let h = rig.hierarchy();
        let joints: Vec<_> = rig
            .trail_joints()
            .into_iter()
            .filter(|(id, _)| h.joints.contains(id))
            .collect();
        let Some(&(first, _)) = joints.first() else {
            return;
        };
        let seq = &self.project.sequence;
        let slot = seq.skeletons.iter().position(|s| s.hierarchy == h);
        let existing = slot.map(|i| &seq.skeletons[i]);
        let id = ui.id().with((&self.project.root, owner, asset, slot));
        let mut d = ui
            .data(|data| data.get_temp::<Draft>(id))
            .unwrap_or_else(|| Draft {
                name: existing.map_or_else(
                    || format!("Skeleton {}", seq.skeletons.len() + 1),
                    |s| s.name.clone(),
                ),
                hips: existing.is_some_and(|s| s.hip_motion),
                bone_lod: existing.and_then(|s| s.bone_lod.clone()).unwrap_or_default(),
                socket: Socket {
                    joint: first,
                    ..Default::default()
                },
                start: self.transport.frame(),
                end: self.transport.frame(),
                ..Default::default()
            });
        let joint_label = |node: usize, source: &str| {
            existing.and_then(|profile| profile.joint_aliases.get(&node))
                .map_or_else(|| source.to_owned(), |alias| format!("{alias}  [{node}]"))
        };
        let mut alias_edit = None;
        let tree = ui.collapsing("Skeleton tree", |ui| {
            ui.add(egui::TextEdit::singleline(&mut d.search).hint_text("Find bone"));
            let query = d.search.trim().to_lowercase();
            let mut children = vec![Vec::new(); h.parents.len() + 1];
            for (node, parent) in h.parents.iter().enumerate() {
                children[parent.unwrap_or(h.parents.len())].push(node);
            }
            let names: std::collections::BTreeMap<_, _> = joints.iter().cloned().collect();
            let mut stack = vec![(h.parents.len(), 0usize)];
            egui::ScrollArea::vertical()
                .id_salt("skeleton-tree-scroll")
                .max_height(160.)
                .show(ui, |ui| {
                    while let Some((node, depth)) = stack.pop() {
                        let mut next = depth;
                        if let Some(name) = names.get(&node) {
                            let label = joint_label(node, name);
                            if name.to_lowercase().contains(&query) || label.to_lowercase().contains(&query) {
                                ui.horizontal(|ui| {
                                    ui.add_space((depth.min(12) * 9) as f32);
                                    let response = ui.selectable_label(d.inspect_joint == Some(node), label)
                                        .on_hover_text(name);
                                    #[cfg(test)]
                                    if node == first || Some(&node) == h.joints.last() {
                                        let name = if node == first { "first-skeleton-joint" } else { "last-skeleton-joint" };
                                        ui.data_mut(|d| d.insert_temp(egui::Id::new(name), response.rect));
                                    }
                                    if response.clicked() {
                                        d.inspect_joint = Some(node);
                                        d.joint_alias = existing.and_then(|profile| profile.joint_aliases.get(&node)).cloned().unwrap_or_default();
                                    }
                                });
                            }
                            next += 1;
                        }
                        stack.extend(children[node].iter().rev().map(|&n| (n, next)));
                    }
                });
            if let Some(node) = d.inspect_joint {
                ui.label(format!("Source: {}  |  node {node}", names[&node]));
                let parent = h.parents[node].map_or_else(|| "root".to_owned(), |p| {
                    names.get(&p).map_or_else(|| format!("helper node {p}"), |name| joint_label(p, name))
                });
                ui.label(format!("Parent: {parent}"));
                let local = h.rest[node];
                ui.monospace(format!("Rest local    {:.3}    {:.3}    {:.3}", local[12], local[13], local[14]));
                let actor = &self.project.actors[owner];
                let world = self.widget_ui.actor_transform(owner, self.actor_visual_transform(owner, actor));
                let (camera, config) = self.displayed_view();
                let eye = camera.ray_for(1., glam::Vec2::ZERO, config).0;
                let frame = self.transport.frame();
                let mut sample = self.project.character_pose_sample(owner, actor, rig, frame as f32, seq.fps, world, Some(eye));
                self.apply_ik_draft(owner, frame, world, &mut sample);
                if let Some((channel, value)) = self.fk_draft(owner, frame) {
                    sample.body_offsets[channel as usize] = value;
                }
                if let Some(point) = rig.joint_position(sample, node).map(|p| world.transform_point3(p))
                    .filter(|p| p.is_finite())
                {
                    ui.monospace(format!("Posed world   {:.3}    {:.3}    {:.3}", point.x, point.y, point.z));
                    if self.widget_ui.actor_visible(owner, actor.visible) {
                        ui.data_mut(|data| data.insert_temp(egui::Id::new("skeleton-joint-preview"), (owner, point)));
                    }
                }
                if let Some(profile) = existing {
                    ui.horizontal_wrapped(|ui| {
                        let input = ui.add(egui::TextEdit::singleline(&mut d.joint_alias)
                            .hint_text("Authoring-only joint alias").char_limit(96));
                        let prior = profile.joint_aliases.get(&node).map(String::as_str);
                        let label = d.joint_alias.trim();
                        let set = ui.add_enabled(
                            !label.is_empty() && prior != Some(label),
                            egui::Button::new("Save alias"),
                        );
                        let clear = ui.add_enabled(prior.is_some(), egui::Button::new("Clear alias"));
                        #[cfg(test)]
                        ui.data_mut(|d| {
                            d.insert_temp(egui::Id::new("joint-alias-input"), input.rect);
                            d.insert_temp(egui::Id::new("joint-alias-save"), set.rect);
                        });
                        let _ = input;
                        if set.clicked() {
                            alias_edit = Some((node, Some(d.joint_alias.trim().to_owned())));
                        } else if clear.clicked() {
                            d.joint_alias.clear();
                            alias_edit = Some((node, None));
                        }
                    });
                    let marked = d.bone_lod.joints.contains(&node);
                    let button = ui.add_enabled(!marked, egui::Button::new("Mark branch for far LOD"));
                    #[cfg(test)]
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("mark-lod-branch"), button.rect));
                    if button.clicked() {
                        d.bone_lod.joints.extend(h.skin_branch(node));
                        d.bone_lod.joints.sort_unstable();
                        d.bone_lod.joints.dedup();
                    }
                    if marked {
                        ui.weak("Marked for far LOD. Clear the draft to select different branches.");
                    }
                    if ui.button("Use as socket parent").clicked() {
                        d.socket.joint = node;
                        if d.socket.aim == Some(node) {
                            d.socket.aim = None;
                        }
                    }
                } else {
                    ui.weak("Create a shared skeleton profile to add an alias.");
                }
            }
        });
        #[cfg(test)]
        ui.data_mut(|d| d.insert_temp(egui::Id::new("skeleton-tree"), tree.header_response.rect));
        let _ = tree;
        let mut save = false;
        let mut remove = false;
        let mut bake = false;
        let mut attach = false;
        let mut detach = false;
        let mut update = false;
        let mut imported = None;
        let mut save_lod = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} skin joints", joints.len()));
            ui.text_edit_singleline(&mut d.name);
            ui.checkbox(&mut d.hips, "Include hip motion on retarget");
            let update_button = ui.button(if existing.is_some() {
                "Update profile"
            } else {
                "Create shared skeleton"
            });
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(egui::Id::new("profile-button"), update_button.rect));
            update = update_button.clicked();
            if let Some(profile) = existing {
                if ui.button("Export skeleton").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Skeleton JSON", &["json"])
                        .set_file_name("character.skeleton.json")
                        .save_file()
                    {
                        self.status = match profile.export(&path) {
                            Ok(()) => (true, format!("Exported {}", path.display())),
                            Err(e) => (false, e.to_string()),
                        };
                    }
                }
            } else if ui.button("Import skeleton").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Skeleton JSON", &["json"])
                    .pick_file()
                {
                    match Skeleton::import(&path, &h) {
                        Ok(profile) => imported = Some(profile),
                        Err(e) => self.status = (false, e.to_string()),
                    }
                }
            }
        });
        if let Some(profile) = existing {
            ui.push_id("bone-lod", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Far deformation LOD");
                    ui.add(egui::DragValue::new(&mut d.bone_lod.distance).range(1. ..=10000.).suffix(" m"));
                    ui.label(format!("{} of {} joints marked", d.bone_lod.joints.len(), skeleton::MAX_LOD_JOINTS));
                    if ui.button("Clear marked joints").clicked() {
                        d.bone_lod.joints.clear();
                    }
                    let restore = ui.button("Restore saved LOD");
                    #[cfg(test)]
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("far-lod-restore"), restore.rect));
                    if restore.clicked() {
                        d.bone_lod = profile.bone_lod.clone().unwrap_or_default();
                    }
                    let changed = profile.bone_lod.as_ref() != (!d.bone_lod.joints.is_empty()).then_some(&d.bone_lod);
                    let save = ui.add_enabled(changed, egui::Button::new("Save far LOD"));
                    #[cfg(test)]
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("save-bone-lod"), save.rect));
                    save_lod = save.clicked();
                });
                ui.weak("Mark secondary branches in the Skeleton tree. Near the camera uses the full deformation.");
            });
            ui.weak("Shared by level meshes with the same joint indices, parents, rest pose and humanoid mapping.");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(d.selected.is_none(), "New socket")
                    .clicked()
                {
                    d.selected = None;
                    d.socket = Socket {
                        joint: first,
                        ..Default::default()
                    };
                }
                for (i, s) in profile.sockets.iter().enumerate() {
                    if ui
                        .selectable_label(d.selected == Some(i), &s.name)
                        .clicked()
                    {
                        d.selected = Some(i);
                        d.socket = s.clone();
                        d.replace = false;
                    }
                }
            });
            let label = |n: usize| {
                joints
                    .iter()
                    .find(|(i, _)| *i == n)
                    .map(|(joint, s)| joint_label(*joint, s))
                    .unwrap_or_else(|| format!("Joint {n}"))
            };
            ui.horizontal_wrapped(|ui| {
                ui.label("Socket name");
                let name_edit = ui.text_edit_singleline(&mut d.socket.name);
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new("socket-name"), name_edit.rect));
                #[cfg(not(test))]
                let _ = name_edit;
                egui::ComboBox::from_label("Parent joint")
                    .selected_text(label(d.socket.joint))
                    .show_ui(ui, |ui| {
                        for (n, name) in &joints {
                            ui.selectable_value(&mut d.socket.joint, *n, joint_label(*n, name));
                        }
                    });
                egui::ComboBox::from_label("Virtual bone target")
                    .selected_text(d.socket.aim.map_or_else(|| "Use joint axes".into(), label))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.socket.aim, None, "Use joint axes");
                        for (n, name) in &joints {
                            if *n != d.socket.joint {
                                ui.selectable_value(&mut d.socket.aim, Some(*n), joint_label(*n, name));
                            }
                        }
                    });
            });
            for (title, values, speed) in [
                ("Offset", &mut d.socket.offset, 0.01),
                ("Rotation (deg)", &mut d.socket.degrees, 0.5),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(title);
                    for i in 0..3 {
                        ui.add(
                            egui::DragValue::new(&mut values[i])
                                .prefix(["X ", "Y ", "Z "][i])
                                .speed(speed),
                        );
                    }
                });
            }
            if let Ok(m) =
                skeleton::socket_world(&self.project, owner, &d.socket, self.transport.frame())
            {
                let p = m.w_axis;
                let marker = egui::Id::new("socket-world-preview");
                ui.data_mut(|data| data.insert_temp(marker, (owner, m)));
                ui.monospace(format!(
                    "World position    {:.3}    {:.3}    {:.3}",
                    p.x, p.y, p.z
                ));
            }
            ui.horizontal(|ui| {
                let button = ui.button("Save socket");
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new("socket-save"), button.rect));
                save = button.clicked();
                remove = ui
                    .add_enabled(d.selected.is_some(), egui::Button::new("Remove socket"))
                    .clicked();
            });
            if d.selected.and_then(|i| profile.sockets.get(i)) == Some(&d.socket) {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_label("Attach to socket")
                        .selected_text(
                            d.target
                                .and_then(|i| self.project.actors.get(i))
                                .map_or("Select actor", |a| a.name.as_str()),
                        )
                        .show_ui(ui, |ui| {
                            for (i, a) in self.project.actors.iter().enumerate() {
                                if i != owner {
                                    ui.selectable_value(
                                        &mut d.target,
                                        Some(i),
                                        format!("{} ({i})", a.name),
                                    );
                                }
                            }
                        });
                    ui.checkbox(&mut d.hand, "Target left hand IK");
                    let last = seq.last_frame();
                    ui.add(
                        egui::DragValue::new(&mut d.start)
                            .range(0..=last)
                            .prefix("In "),
                    );
                    ui.add(
                        egui::DragValue::new(&mut d.end)
                            .range(0..=last)
                            .prefix("Out "),
                    );
                    if ui.button("Full range").clicked() {
                        d.start = 0;
                        d.end = last;
                    }
                    ui.checkbox(&mut d.replace, "Replace existing keys in range");
                    let current = d.target.and_then(|target| seq.socket_attachments.get(&target));
                    let follows_this = current.is_some_and(|link| {
                        link.owner == owner && Some(link.profile) == slot && link.socket == d.socket.name
                    });
                    let live_target = d.target.and_then(|i| self.project.actors.get(i)).is_some_and(|a| {
                        let asset = &self.project.assets[a.asset];
                        a.scene.is_none() && a.physics.is_none() && asset.builtin.is_none() && asset.mesh.rig.is_none()
                    });
                    if follows_this {
                        detach = ui.button("Detach live prop").clicked();
                    } else {
                        attach = ui.add_enabled(
                            live_target && !d.hand && current.is_none(),
                            egui::Button::new("Follow socket live"),
                        ).on_hover_text("Snap the prop to the socket without writing transform keys.")
                            .on_disabled_hover_text("Choose an imported static prop without physics or an existing live link.")
                            .clicked();
                    }
                    bake = ui
                        .add_enabled(d.target.is_some() && current.is_none(), egui::Button::new("Bake attachment"))
                        .clicked();
                });
                ui.weak("Live props follow during preview and movie rendering. Detach to return to authored transforms.");
                ui.weak("Bake attachment writes one key per frame for a chosen range.");
            }
        }
        if save || remove || update || bake || attach || detach || imported.is_some() || alias_edit.is_some() || save_lod {
            let before = self.history_snapshot();
            let apply = || -> anyhow::Result<()> {
                if attach {
                    return skeleton::attach_live(&mut self.project, d.target.unwrap(), owner,
                        slot.unwrap(), &d.socket.name);
                }
                if detach {
                    self.project.sequence.socket_attachments.remove(&d.target.unwrap());
                    return Ok(());
                }
                if bake {
                    return skeleton::bake(
                        &mut self.project,
                        owner,
                        d.target.unwrap(),
                        &d.socket,
                        d.start,
                        d.end,
                        d.hand,
                        d.replace,
                    );
                }
                let mut profiles = self.project.sequence.skeletons.clone();
                let mut profile = imported
                    .or_else(|| slot.map(|i| profiles[i].clone()))
                    .unwrap_or(Skeleton {
                        name: String::new(),
                        hierarchy: h,
                        hip_motion: false,
                        sockets: Vec::new(),
                        joint_aliases: Default::default(),
                        bone_lod: None,
                    });
                if update {
                    profile.name = d.name.trim().to_string();
                    profile.hip_motion = d.hips;
                }
                if save_lod {
                    profile.bone_lod = (!d.bone_lod.joints.is_empty()).then(|| d.bone_lod.clone());
                }
                if let Some((joint, alias)) = alias_edit {
                    if let Some(alias) = alias {
                        profile.joint_aliases.insert(joint, alias);
                    } else {
                        profile.joint_aliases.remove(&joint);
                    }
                }
                if remove || save {
                    if let Some(n) = d.selected {
                        anyhow::ensure!(n < profile.sockets.len(), "Select a saved socket");
                        let prior_name = &profile.sockets[n].name;
                        anyhow::ensure!((!remove && *prior_name == d.socket.name)
                            || !self.project.sequence.socket_attachments.values().any(|link| {
                                Some(link.profile) == slot && link.socket == *prior_name
                            }), "Detach live props before removing or renaming this socket");
                        if remove {
                            profile.sockets.remove(n);
                        } else {
                            profile.sockets[n] = d.socket.clone();
                        }
                    } else if save {
                        profile.sockets.push(d.socket.clone());
                    }
                }
                if let Some(n) = slot {
                    profiles[n] = profile;
                } else {
                    profiles.push(profile);
                }
                skeleton::validate(&profiles)?;
                self.project.sequence.skeletons = profiles;
                Ok(())
            };
            match apply() {
                Err(error) => self.status = (false, error.to_string()),
                Ok(()) => {
                    if remove {
                        d.selected = None;
                        d.socket = Socket {
                            joint: first,
                            ..Default::default()
                        };
                    }
                    if save && d.selected.is_none() {
                        d.selected =
                            Some(self.project.sequence.skeletons[slot.unwrap()].sockets.len() - 1);
                    }
                    d.replace = false;
                    self.pose_draft = None;
                    self.transport.pause();
                    self.dirty = true;
                    let title = if attach {
                        "Attach live socket"
                    } else if detach {
                        "Detach live socket"
                    } else if bake {
                        "Bake socket attachment"
                    } else if save_lod {
                        "Edit far bone LOD"
                    } else {
                        "Edit skeleton profile"
                    };
                    self.record_edit(title, before);
                    self.status = (
                        true,
                        format!("{title} saved in the current edit. Save the project to keep it."),
                    );
                }
            }
        }
        ui.data_mut(|data| data.insert_temp(id, d));
    }
}

#[test]
#[ignore = "native GPU for socket controls on an imported skin"]
fn socket_editor_roundtrip() -> anyhow::Result<()> {
    let gpu = super::tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Socket UI")?;
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
    let asset = project.import(&file)?;
    let owner = project.place(asset)?;
    project.actors[owner].playback = Some(crate::rig::Playback::new(0));
    let rig = project.assets[asset].mesh.rig.clone().unwrap();
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let ctx = egui::Context::default();
    theme(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 700.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| app.skeleton_panel(ui, owner, asset, &rig));
            },
        );
    };
    let click = |app: &mut Editor, name: &str| {
        draw(app, vec![]);
        let pos = ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new(name)))
            .unwrap()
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
    click(&mut app, "profile-button");
    assert_eq!(app.project.sequence.skeletons.len(), 1);
    click(&mut app, "socket-name");
    draw(&mut app, vec![egui::Event::Text("Handle".into())]);
    click(&mut app, "socket-save");
    assert_eq!(app.project.sequence.skeletons[0].sockets[0].name, "Handle");
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(app.project.sequence.skeletons[0].sockets.is_empty());
    app.run_command(&ctx, super::commands::Action::Redo);
    app.project.save()?;
    assert_eq!(
        Project::open_existing(&app.project.root)?
            .sequence
            .skeletons[0]
            .sockets[0]
            .name,
        "Handle"
    );
    click(&mut app, "skeleton-tree");
    click(&mut app, "first-skeleton-joint");
    draw(&mut app, vec![]);
    let marked = ctx.data(|data| data.get_temp::<(usize, Vec3)>(egui::Id::new("skeleton-joint-preview")));
    assert!(marked.is_some_and(|(actor, point)| actor == owner && point.is_finite()));
    click(&mut app, "joint-alias-input");
    draw(&mut app, vec![egui::Event::Text("Grip locator".into())]);
    click(&mut app, "joint-alias-save");
    let h = rig.hierarchy();
    let joint = h.joints[0];
    assert_eq!(app.project.sequence.skeletons[0].joint_aliases[&joint], "Grip locator");
    assert_eq!(app.project.sequence.skeletons[0].hierarchy, h);
    assert_eq!(app.project.sequence.skeletons[0].sockets[0].name, "Handle");
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(app.project.sequence.skeletons[0].joint_aliases.is_empty());
    app.run_command(&ctx, super::commands::Action::Redo);
    app.project.save()?;
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.sequence.skeletons[0].joint_aliases[&joint], "Grip locator");

    // The root cannot be collapsed. A failed save leaves the profile intact.
    click(&mut app, "mark-lod-branch");
    click(&mut app, "save-bone-lod");
    assert!(!app.status.0);
    assert!(app.project.sequence.skeletons[0].bone_lod.is_none());
    // Reset the draft, then author and apply a leaf-only far tier.
    let tree_id = egui::Id::new("far-lod-restore");
    let reset = ctx.data(|data| data.get_temp::<Rect>(tree_id)).unwrap().center();
    for pressed in [true, false] {
        draw(&mut app, vec![egui::Event::PointerMoved(reset), egui::Event::PointerButton {
            pos: reset, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }]);
    }
    click(&mut app, "last-skeleton-joint");
    click(&mut app, "mark-lod-branch");
    click(&mut app, "save-bone-lod");
    let last = *h.joints.last().unwrap();
    assert_eq!(app.project.sequence.skeletons[0].bone_lod.as_ref().unwrap().joints, [last]);
    app.refresh_rig_poses_at_eye(None, Vec3::Z * 8., true);
    assert!(app.posed_meshes[&owner].sample.bone_lod[0].is_none());
    app.refresh_rig_poses_at_eye(None, Vec3::Z * 25., true);
    assert_eq!(app.posed_meshes[&owner].sample.bone_lod[0], Some(last));
    app.refresh_rig_poses_at_eye(None, Vec3::Z * 180., false);
    assert!(app.posed_meshes[&owner].sample.bone_lod[0].is_none());
    app.run_command(&ctx, super::commands::Action::Undo);
    assert!(app.project.sequence.skeletons[0].bone_lod.is_none());
    app.run_command(&ctx, super::commands::Action::Redo);
    app.project.save()?;
    let reopened = Project::open_existing(&app.project.root)?;
    assert_eq!(reopened.sequence.skeletons[0].bone_lod.as_ref().unwrap().joints, [last]);
    Ok(())
}
