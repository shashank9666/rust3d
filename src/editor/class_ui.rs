//! Edit defaults and instance exceptions separately. The modal stages
//! changes until an explicit Apply; one accepted action is one history step.
use super::*;
use crate::actor_classes::{Binding, Cycle, Definition, Look, Surface, CYCLES};
use anyhow::{ensure, Context, Result};

pub(super) struct Panel {
    actor: Option<usize>,
    asset: usize,
    name: String,
    new: bool,
    class: Definition,
    link: Binding,
    instance: bool,
    restore: bool,
    slot: usize,
    error: Option<String>,
}
#[derive(Clone, Copy)]
enum Action {
    Apply,
    Place,
    Detach,
    Delete,
    Cancel,
}
fn button(ui: &mut egui::Ui, label: &str, id: &'static str, enabled: bool) -> bool {
    let b = ui.add_enabled(enabled, egui::Button::new(label));
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("classes", id)), b.rect));
    #[cfg(not(test))]
    let _ = id;
    b.clicked()
}

impl Panel {
    fn load(
        p: &Project,
        actor: Option<usize>,
        asset: usize,
        slot: usize,
        name: Option<&str>,
    ) -> Result<Self> {
        let source = p.assets.get(asset).context("Choose a mesh")?;
        ensure!(
            source.builtin.is_none() && !source.animation_only(),
            "Select a placed imported mesh or character"
        );
        let actor = actor.filter(|&i| p.actors.get(i).is_some_and(|a| a.asset == asset));
        let selected = actor.map(|i| &p.actors[i]);
        let active = selected.and_then(|a| a.world.class.as_ref());
        let (new, name, class) = if let Some(name) = name {
            let d = p.world.classes.get(name).context("Class not found")?;
            ensure!(source.file == d.file, "Class uses another asset");
            (false, name.to_string(), d.clone())
        } else {
            let class = Definition::from_actor(source, selected);
            let stem = std::path::Path::new(&source.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Actor");
            let mut name: String = stem.chars().take(44).collect();
            if name.trim().is_empty() {
                name = "Actor".into();
            }
            let base = name.clone();
            for i in 2..=130 {
                if !p
                    .world
                    .classes
                    .keys()
                    .any(|n| n.eq_ignore_ascii_case(&name))
                {
                    break;
                }
                name = format!("{base} {i}");
            }
            (true, name, class)
        };
        let linked = active.filter(|l| l.class == name);
        let link = linked.cloned().unwrap_or_else(|| Binding {
            class: name.clone(),
            ..Default::default()
        });
        let restore = selected.is_none_or(|a| {
            if linked.is_some() {
                a.playback == class.playback(&link)
            } else {
                a.playback.is_none()
            }
        });
        Ok(Self {
            actor,
            asset,
            name,
            new,
            class,
            link,
            restore,
            instance: false,
            slot,
            error: None,
        })
    }
    fn draw(&mut self, ui: &mut egui::Ui, p: &Project) -> Option<Action> {
        let asset = &p.assets[self.asset];
        let actor = self.actor.and_then(|i| p.actors.get(i));
        let linked = actor
            .and_then(|a| a.world.class.as_ref())
            .is_some_and(|b| b.class == self.name)
            && !self.new;
        let defaults_changed = !self.new && p.world.classes.get(&self.name) != Some(&self.class);
        let link_changed = !self.new
            && actor
                .and_then(|a| a.world.class.as_ref())
                .filter(|b| b.class == self.name)
                .cloned()
                .unwrap_or_else(|| Binding {
                    class: self.name.clone(),
                    ..Default::default()
                })
                != self.link;
        let pending = defaults_changed || link_changed;
        let count = p
            .actors
            .iter()
            .filter(|a| a.world.class.as_ref().is_some_and(|b| b.class == self.name))
            .count();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Actor Classes");
            ui.separator();
            ui.weak(&asset.name);
        });
        ui.horizontal_wrapped(|ui| {
            if self.new {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .char_limit(64)
                        .desired_width(210.),
                );
            } else {
                ui.strong(&self.name);
                ui.small(format!("{count} linked"));
            }
            ui.add_enabled_ui(!pending, |ui| {
                ui.menu_button("Library", |ui| {
                    if ui.button("New from this mesh").clicked() {
                        if let Ok(next) = Panel::load(p, self.actor, self.asset, self.slot, None) {
                            *self = next;
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(230.)
                        .show(ui, |ui| {
                            for (key, d) in &p.world.classes {
                                if ui.button(key).clicked() {
                                    if let Ok(index) = p.class_asset(&d.file) {
                                        if let Ok(next) =
                                            Panel::load(p, self.actor, index, 0, Some(key))
                                        {
                                            *self = next;
                                        }
                                    }
                                    ui.close_menu();
                                }
                            }
                        });
                })
            })
            .response
            .on_hover_text("Switch classes. Cancel or apply pending edits first.");
        });
        // The library may just have changed the asset. Re-read it before drawing.
        let asset = &p.assets[self.asset];
        let actor = self.actor.map(|i| &p.actors[i]);
        let mut action = None;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!link_changed, |ui| {
                ui.selectable_value(&mut self.instance, false, "Class defaults");
            });
            let r = ui.add_enabled(
                !self.new && !defaults_changed && actor.is_some(),
                egui::SelectableLabel::new(self.instance, "Instance overrides"),
            );
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("classes", "overrides")), r.rect));
            if r.clicked() {
                self.instance = true;
            }
            if let Some(a) = actor {
                ui.label(&a.name);
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(ERROR, e);
        }
        let height = (ui.ctx().screen_rect().height() - 260.).clamp(125., 505.);
        egui::ScrollArea::vertical().id_salt("class-fields").max_height(height).auto_shrink([false,true]).show(ui,|ui|{
            ui.add_space(6.);
            ui.colored_label(C::LIGHT_BLUE,"MATERIAL SLOTS");
            let materials=&asset.mesh.materials;
            if materials.is_empty()||asset.mesh.primitives.is_empty(){
                ui.weak("No editable imported PBR slots.");
            }else{
                self.slot=self.slot.min(materials.len()-1);
                egui::ComboBox::from_id_salt("class-material").width(265.)
                    .selected_text(format!("{}  /  {}",self.slot+1,materials[self.slot].name))
                    .show_ui(ui,|ui|{
                        for (i,m) in materials.iter().enumerate(){
                            ui.selectable_value(&mut self.slot,i,format!("{}  /  {}",i+1,m.name));
                        }
                    });
                let slot=self.slot;
                let base=Surface::from_material(&materials[slot]);
                if self.instance{
                    surface(ui,slot,self.class.materials.get(&slot).unwrap_or(&base),&mut self.link.materials,"Override class slot");
                }else{
                    surface(ui,slot,&base,&mut self.class.materials,"Override source slot");
                }
                ui.small("Textures stay shared. Disable a slot override to inherit its parent again.");
            }
            ui.add_space(6.);
            ui.separator();
            ui.colored_label(C::LIGHT_BLUE,"ANIMATION CYCLES");
            if let Some(rig)=asset.mesh.rig.as_ref().filter(|r|!r.clips.is_empty()){
                if self.instance{
                    ui.horizontal_wrapped(|ui|{
                        ui.label("Active cycle");
                        ui.selectable_value(&mut self.link.cycle,None,"Inherit");
                        for (i,label) in CYCLES.iter().enumerate(){
                            ui.selectable_value(&mut self.link.cycle,Some(i),*label);
                        }
                    });
                    let current=self.link.cycle.unwrap_or(self.class.default_cycle);
                    if let Some(c)=&self.class.cycles[current] {
                        ui.label(format!("{}  /  {}",CYCLES[current],c.name));
                        let mut override_speed=self.link.rate.is_some();
                        if ui.checkbox(&mut override_speed,"Override speed").changed(){
                            self.link.rate=override_speed.then_some(c.speed);
                        }
                        if let Some(rate)=self.link.rate.as_mut(){
                            ui.add(egui::Slider::new(rate,0.05..=4.).text("Speed"));
                        }
                        ui.add(egui::DragValue::new(&mut self.link.phase).range(0..=crate::sequence::MAX_LAST_FRAME).prefix("Phase offset  ").suffix(" frames"));
                    }else{ui.weak("This cycle is unassigned: bind pose.");}
                    if ui.button("Reset all instance overrides").clicked(){
                        self.link=Binding{class:self.name.clone(),..Default::default()};
                        self.restore=true;
                    }
                }else{
                    ui.small("Choose a default with the radio buttons. Loops use this mesh's embedded or retargeted clips.");
                    for (i,label) in CYCLES.iter().enumerate(){
                        ui.push_id(i,|ui|{
                            ui.horizontal_wrapped(|ui|{
                                ui.radio_value(&mut self.class.default_cycle,i,*label);
                                let cycle=&mut self.class.cycles[i];
                                let mut clip=cycle.as_ref().map(|c|c.clip);
                                egui::ComboBox::from_id_salt("cycle").width(185.)
                                    .selected_text(cycle.as_ref().map_or("Bind pose",|c|c.name.as_str()))
                                    .show_ui(ui,|ui|{
                                        ui.selectable_value(&mut clip,None,"Bind pose");
                                        for (j,c) in rig.clips.iter().enumerate(){
                                            ui.selectable_value(&mut clip,Some(j),format!("{}  /  {}",j+1,c.name));
                                        }
                                    });
                                if clip!=cycle.as_ref().map(|c|c.clip){
                                    *cycle=clip.map(|j|Cycle{clip:j,name:rig.clips[j].name.clone(),speed:1.,in_place:true});
                                }
                                if let Some(c)=cycle {
                                    ui.add(egui::DragValue::new(&mut c.speed).speed(0.01).range(0.05..=4.).suffix("x"));
                                    ui.checkbox(&mut c.in_place,"In place").on_hover_text("Suppress translation on a mapped humanoid hip.");
                                }
                            });
                        });
                    }
                }
                if actor.is_some_and(|a|!a.animation_sections.is_empty()){
                    ui.colored_label(C::YELLOW,"Sequencer sections take priority in shots. These edits never overwrite them.");
                }
                if !self.restore || actor.is_some_and(|a| if linked { a.world.class.as_ref().is_some_and(|b|p.world.classes.get(&b.class).is_some_and(|d|d.playback(b)!=a.playback)) } else { a.playback.is_some() }) {
                    ui.checkbox(&mut self.restore,"Replace custom single-clip playback with class cycle");
                }
            }else{ui.weak("No clips on this asset. Import or retarget a motion to use cycles.");}
            ui.separator();
            if self.instance{
                ui.small("These values belong to this actor only. Reset to inherit shared defaults.");
            }else{
                ui.small("Apply updates linked actors except their overrides. Save the level after applying.");
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Cancel", "cancel", true) {
                action = Some(Action::Cancel);
            }
            let label = if self.instance {
                if linked {
                    "Apply overrides"
                } else {
                    "Link selected"
                }
            } else if self.new {
                if self.actor.is_some() {
                    "Create & link"
                } else {
                    "Create class"
                }
            } else {
                "Apply defaults"
            };
            if button(ui, label, "apply", true) {
                action = Some(Action::Apply);
            }
            if !self.new && !pending {
                if button(ui, "Place instance", "place", true) {
                    action = Some(Action::Place);
                }
                if linked && button(ui, "Unlink", "detach", true) {
                    action = Some(Action::Detach);
                }
                if !linked && count == 0 && button(ui, "Delete unused class", "delete", true) {
                    action = Some(Action::Delete);
                }
            }
        });
        action
    }
}

fn surface(ui: &mut egui::Ui, id: usize, base: &Surface, look: &mut Look, label: &str) {
    let mut active = look.contains_key(&id);
    let r = ui.checkbox(&mut active, label);
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("classes", "override-slot")), r.rect));
    if r.changed() {
        if active {
            look.insert(id, base.clone());
        } else {
            look.remove(&id);
        }
    }
    let mut preview = base.clone();
    let factors = look.get_mut(&id).unwrap_or(&mut preview);
    ui.add_enabled_ui(active, |ui| {
        ui.horizontal(|ui| {
            ui.label("Base colour");
            ui.color_edit_button_rgb(&mut factors.color);
        });
        ui.add(egui::Slider::new(&mut factors.roughness, 0. ..=1.).text("Roughness"));
        ui.add(egui::Slider::new(&mut factors.metallic, 0. ..=1.).text("Metallic"));
    });
}

impl Editor {
    pub(super) fn open_class_panel(&mut self, asset: Option<usize>, slot: usize) {
        let p = &self.project;
        let selected = self.selected_actor.filter(|&i| {
            p.actors.get(i).is_some_and(|a| {
                a.scene.is_none()
                    && p.assets[a.asset].builtin.is_none()
                    && asset.is_none_or(|j| j == a.asset)
            })
        });
        let linked = selected
            .and_then(|i| p.actors[i].world.class.as_ref())
            .map(|b| b.class.as_str());
        let fallback = asset
            .or_else(|| selected.map(|i| p.actors[i].asset))
            .or(self.selected_asset)
            .filter(|&i| {
                p.assets
                    .get(i)
                    .is_some_and(|a| a.builtin.is_none() && !a.animation_only())
            });
        let index = fallback.or_else(|| {
            p.world
                .classes
                .values()
                .next()
                .and_then(|d| p.class_asset(&d.file).ok())
        });
        let Some(index) = index else {
            self.status = (
                false,
                "Select an imported mesh or character to create its first class.".into(),
            );
            return;
        };
        let name = linked.or_else(|| {
            p.world
                .classes
                .iter()
                .find(|(_, d)| d.file == p.assets[index].file)
                .map(|(k, _)| k.as_str())
        });
        match Panel::load(p, selected, index, slot, name) {
            Ok(s) => {
                self.transport.pause();
                self.class_panel = Some(s);
            }
            Err(e) => self.status = (false, e.to_string()),
        }
    }
    pub(super) fn class_window(&mut self, ctx: &egui::Context) {
        let Some(mut panel) = self.class_panel.take() else {
            return;
        };
        let result = egui::Modal::new(egui::Id::new("class-editor")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 54.).clamp(290., 620.));
            panel.draw(ui, &self.project)
        });
        if let Some(action) = result.inner {
            if matches!(action, Action::Cancel) {
                return;
            }
            if let Err(e) = self.class_action(&panel, action) {
                panel.error = Some(e.to_string());
                self.class_panel = Some(panel);
            }
        } else {
            self.class_panel = Some(panel);
        }
    }
    fn class_action(&mut self, panel: &Panel, action: Action) -> Result<()> {
        let name = panel.name.trim();
        ensure!(
            self.project
                .assets
                .get(panel.asset)
                .is_some_and(|a| a.file == panel.class.file),
            "Source changed. Reopen Classes."
        );
        if let Some(i) = panel.actor {
            ensure!(
                self.project
                    .actors
                    .get(i)
                    .is_some_and(|a| a.asset == panel.asset),
                "Actor changed. Reopen Classes."
            );
        }
        let before = self
            .history_snapshot()
            .context("Class edit exceeds undo budget")?;
        let p = &mut self.project;
        match action {
            Action::Apply if panel.instance => {
                let i = panel.actor.context("Select an actor")?;
                p.bind_class(i, panel.link.clone(), panel.restore)?;
            }
            Action::Apply => {
                ensure!(
                    panel.new != p.world.classes.contains_key(name),
                    "Choose an unused class name"
                );
                p.define_class(name, panel.class.clone())?;
                if let Some(i) = panel.actor {
                    if panel.new {
                        p.bind_class(
                            i,
                            Binding {
                                class: name.to_string(),
                                ..Default::default()
                            },
                            panel.restore,
                        )?;
                    } else if panel.restore
                        && p.actors[i]
                            .world
                            .class
                            .as_ref()
                            .is_some_and(|b| b.class == name)
                    {
                        p.actors[i].playback = panel
                            .class
                            .playback(p.actors[i].world.class.as_ref().unwrap());
                    }
                }
            }
            Action::Place => {
                let position = panel
                    .actor
                    .map_or(self.camera.target, |i| p.actors[i].position + Vec3::X * 1.5);
                let i = p.spawn_class(name, position)?;
                self.select_actor(i);
            }
            Action::Detach => {
                let i = panel.actor.context("Select an instance")?;
                ensure!(
                    p.actors[i]
                        .world
                        .class
                        .as_ref()
                        .is_some_and(|b| b.class == name),
                    "Select a linked instance"
                );
                p.actors[i].world.class = None;
            }
            Action::Delete => {
                ensure!(
                    !p.actors.iter().any(|a| a
                        .world
                        .class
                        .as_ref()
                        .is_some_and(|b| b.class == name)),
                    "Unlink existing actors first"
                );
                p.world.classes.remove(name);
            }
            Action::Cancel => return Ok(()),
        }
        self.posed_meshes.clear();
        self.dirty = true;
        self.record_edit("Actor Class", Some(before));
        self.status = (
            true,
            format!("Updated class {name}. Save the level to keep changes."),
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
#[ignore = "native wgpu: create, edit and spawn via Actor Classes"]
fn actor_classes_ui_places_links_overrides_and_plays() -> Result<()> {
    use egui::{Event, Id, Modifiers, PointerButton};
    let temp = tempfile::tempdir()?;
    let gpu =
        crate::editor::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
    eprintln!("Classes on {:?}", gpu.adapter.get_info());
    let mut p = Project::create(temp.path(), "Character classes")?;
    let model = p.import(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb"),
    )?;
    let original = p.place(model)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), p)?;
    app.chrome.performance.override_percent = Some(25);
    app.chrome.performance.shadow_tier = 0;
    app.select_actor(original);
    let ctx = egui::Context::default();
    theme(&ctx);
    ctx.style_mut(|s| s.animation_time = 0.);
    let updates = std::cell::RefCell::new(egui::TexturesDelta::default());
    let clock = std::cell::Cell::new(0.);
    let draw = |app: &mut Editor, events| {
        clock.set(clock.get() + 1. / 30.);
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440., 860.))),
                time: Some(clock.get()),
                predicted_dt: 1. / 30.,
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
        updates.borrow_mut().append(out.textures_delta);
        out.shapes
    };
    let settle = |app: &mut Editor| {
        for _ in 0..3 {
            draw(app, vec![]);
        }
    };
    let click = |app: &mut Editor, id: Id| {
        settle(app);
        let pos = ctx
            .data(|d| d.get_temp::<Rect>(id))
            .expect("class control")
            .center();
        for pressed in [true, false] {
            draw(
                app,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        button: PointerButton::Primary,
                        pos,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        settle(app);
    };
    let action = |app: &mut Editor, id: &'static str| click(app, Id::new(("classes", id)));
    let open = |app: &mut Editor| {
        click(app, Id::new("file-command-menu"));
        click(app, Id::new("file-classes"));
        assert!(app.class_panel.is_some(), "{}", app.status.1);
    };
    open(&mut app);
    action(&mut app, "override-slot");
    let panel = app.class_panel.as_mut().unwrap();
    panel.name = "Scout".into();
    panel.class.materials.get_mut(&0).unwrap().color = [0.9, 0.12, 0.03];
    action(&mut app, "apply");
    assert!(app.class_panel.is_none(), "{}", app.status.1);
    assert_eq!(
        app.project.actors[0].world.class.as_ref().unwrap().class,
        "Scout"
    );
    open(&mut app);
    action(&mut app, "place");
    assert_eq!(app.project.actors.len(), 2);
    let second = app.selected_actor.unwrap();
    assert_eq!(second, 1);
    assert_eq!(app.project.actors[second].asset, model);
    app.scene_history(false);
    assert_eq!(app.project.actors.len(), 1);
    app.scene_history(true);
    assert_eq!(app.project.actors.len(), 2);
    app.select_actor(second);
    open(&mut app);
    action(&mut app, "overrides");
    action(&mut app, "override-slot");
    let panel = app.class_panel.as_mut().unwrap();
    panel.link.materials.get_mut(&0).unwrap().color = [0.05, 0.7, 0.28];
    panel.link.rate = Some(0.75);
    panel.link.phase = 9;
    action(&mut app, "apply");
    assert_eq!(app.project.actors[second].playback.unwrap().phase_frames, 9);
    open(&mut app);
    let d = &mut app.class_panel.as_mut().unwrap().class;
    d.cycles[0].as_mut().unwrap().speed = 1.25;
    d.materials.get_mut(&0).unwrap().roughness = 0.33;
    settle(&mut app);
    if let Some(file) = std::env::var_os("RUST3D_CLASS_CAPTURE") {
        let shapes = draw(&mut app, vec![Event::PointerMoved(Pos2::ZERO)]);
        crate::editor::tests::snapshot(&gpu, &ctx, shapes, updates.take(), [1440, 860], file)?;
    }
    action(&mut app, "apply");
    assert_eq!(app.project.actors[original].playback.unwrap().speed, 1.25);
    assert_eq!(app.project.actors[second].playback.unwrap().speed, 0.75);
    assert_eq!(
        app.project
            .class_surface(&app.project.actors[original], 0)
            .unwrap()
            .roughness,
        0.33
    );
    assert_ne!(
        app.project
            .class_surface(&app.project.actors[second], 0)
            .unwrap()
            .roughness,
        0.33
    );
    app.scene_history(false);
    assert_eq!(app.project.actors[original].playback.unwrap().speed, 1.);
    app.scene_history(true);
    assert!(app.save(), "{}", app.status.1);
    let project = Project::open_existing(&app.project.root)?;
    assert_eq!(project.world.classes, app.project.world.classes);
    let parked = app.transport.frame();
    app.start_play_test();
    settle(&mut app);
    let before = app.posed_meshes[&original].sample;
    assert_ne!(before, app.posed_meshes[&second].sample);
    settle(&mut app);
    assert_ne!(before, app.posed_meshes[&original].sample);
    assert_eq!(app.transport.frame(), parked);
    app.stop_play_test(&ctx);
    Ok(())
}
