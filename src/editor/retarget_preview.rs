//! Read-only project-take comparison. Never installs a clip or changes Sequencer.
use crate::{
    project::Project,
    rig::{Clip, Rig},
};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use glam::Vec3;
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Front,
    Side,
}

#[derive(Clone)]
struct Preview {
    source: Weak<Rig>,
    target: Weak<Rig>,
    take: usize,
    hips: bool,
    result: Arc<Result<Clip, String>>,
}

impl Preview {
    fn new(source: &Arc<Rig>, target: &Arc<Rig>, take: usize, hips: bool) -> Self {
        Self {
            source: Arc::downgrade(source),
            target: Arc::downgrade(target),
            take,
            hips,
            result: Arc::new(
                target
                    .retarget_clip(source, take, hips, true)
                    .map_err(|error| format!("{error:#}")),
            ),
        }
    }

    fn matches(&self, source: &Arc<Rig>, target: &Arc<Rig>, take: usize, hips: bool) -> bool {
        self.take == take
            && self.hips == hips
            && self.source.ptr_eq(&Arc::downgrade(source))
            && self.target.ptr_eq(&Arc::downgrade(target))
    }
}

pub(super) fn show(ui: &mut egui::Ui, project: &Project, target_id: usize, hips: bool) {
    let Some(target) = project
        .assets
        .get(target_id)
        .and_then(|asset| asset.mesh.rig.as_ref())
        .filter(|rig| rig.retarget_destination())
    else {
        return;
    };
    let header = ui.collapsing("Compare retargeted pose", |ui| {
        let candidates = project.assets.iter().enumerate().filter_map(|(id, asset)| {
            if id == target_id || !(asset.file.ends_with(".glb") || asset.file.ends_with(".fbx") || asset.animation_only()) {
                return None;
            }
            let rig = asset.mesh.rig.as_ref()?;
            (!rig.retarget_sources().is_empty()).then_some((id, asset.name.as_str(), rig))
        }).collect::<Vec<_>>();
        let Some(&first) = candidates.first() else {
            ui.weak("Import a compatible BVH, VRMA, or animated humanoid GLB first.");
            return;
        };
        let state_id = ui.id().with((&project.root, target_id, "compare-rigs"));
        let cached = ui.data(|data| data.get_temp::<Preview>(state_id));
        let old = ui.data(|data| data.get_temp::<(usize, usize, f32)>(state_id.with("selection")));
        let mut source_id = old.map_or(first.0, |state| state.0);
        let mut take = old.map_or(0, |state| state.1);
        let source_name = candidates.iter().find(|entry| entry.0 == source_id)
            .map_or(first.1, |entry| entry.1);
        egui::ComboBox::from_id_salt("source-rig").selected_text(source_name).show_ui(ui, |ui| {
            for &(id, name, _) in &candidates {
                ui.selectable_value(&mut source_id, id, name);
            }
        });
        let &(id, _, source) = candidates.iter().find(|entry| entry.0 == source_id).unwrap_or(&first);
        if old.is_none_or(|state| state.0 != id) { take = 0; }
        let takes = source.retarget_sources();
        take = take.min(takes.len() - 1);
        egui::ComboBox::from_id_salt("source-take").selected_text(&takes[take].name).show_ui(ui, |ui| {
            for (i, clip) in takes.iter().enumerate() {
                ui.selectable_value(&mut take, i, &clip.name);
            }
        });
        ui.weak(if hips { "Comparing rotation and hip travel." } else { "Comparing in-place body motion." });
        let preview = cached.filter(|entry| entry.matches(source, target, take, hips))
            .unwrap_or_else(|| Preview::new(source, target, take, hips));
        let clip = match preview.result.as_ref() {
            Ok(clip) => clip,
            Err(error) => {
                ui.colored_label(Color32::LIGHT_RED, format!("Cannot retarget: {error}"));
                ui.data_mut(|data| {
                    data.insert_temp(state_id, preview);
                    data.insert_temp(state_id.with("selection"), (id, take, 0_f32));
                });
                return;
            }
        };
        let mut seconds = old.filter(|state| (state.0, state.1) == (id, take)).map_or(0., |state| state.2)
            .clamp(0., clip.duration);
        ui.add(egui::Slider::new(&mut seconds, 0.0..=clip.duration).text("Take time (s)"));
        let mut view = ui.data(|data| data.get_temp::<View>(state_id.with("view"))).unwrap_or(View::Front);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut view, View::Front, "Front");
            ui.selectable_value(&mut view, View::Side, "Side");
        });
        let src = &takes[take];
        ui.columns(2, |cols| {
            cols[0].strong("Source skeleton");
            draw_pose(&mut cols[0], source, src, seconds, view, Color32::LIGHT_BLUE);
            cols[1].strong("Retargeted skeleton");
            draw_pose(&mut cols[1], target, clip, seconds, view, Color32::GOLD);
        });
        let animated = source.animated_humanoid_bindings(src);
        let mapped = target.animated_humanoid_bindings(clip);
        let missing = animated.iter().filter(|name| !mapped.contains(name)).copied().collect::<Vec<_>>();
        ui.label(format!("Transferred animated bindings: {}", mapped.len()));
        if !missing.is_empty() {
            ui.weak(format!("Not transferred: {}", missing.join(", ")));
        }
        ui.weak("Each skeleton is fit to its panel. This compares body poses only; no clip or keys are added.");
        ui.data_mut(|data| {
            data.insert_temp(state_id, preview);
            data.insert_temp(state_id.with("selection"), (id, take, seconds));
            data.insert_temp(state_id.with("view"), view);
        });
    });
    #[cfg(test)]
    ui.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("retarget-compare-toggle"),
            header.header_response.rect,
        )
    });
    #[cfg(not(test))]
    let _ = header;
}

fn draw_pose(ui: &mut egui::Ui, rig: &Rig, clip: &Clip, seconds: f32, view: View, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(22.), 132.),
        egui::Sense::hover(),
    );
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, 3., Color32::from_gray(21));
    let hierarchy = rig.hierarchy();
    let pose = rig.retarget_preview_pose(clip, seconds);
    let mut joints = hierarchy.bindings.values().copied().collect::<Vec<_>>();
    joints.sort_unstable();
    joints.dedup();
    let project = |position: Vec3| {
        Vec2::new(
            if view == View::Front {
                position.x
            } else {
                position.z
            },
            -position.y,
        )
    };
    let point = |node: usize| {
        pose.get(node)
            .map(|matrix| project(matrix.w_axis.truncate()))
            .filter(|p| p.is_finite())
    };
    let Some(bounds) = joints
        .iter()
        .filter_map(|&node| point(node))
        .map(|p| Rect::from_min_max(Pos2::ZERO + p, Pos2::ZERO + p))
        .reduce(|a, b| a.union(b))
    else {
        return;
    };
    let scale = ((rect.width() - 14.) / bounds.width().max(0.001))
        .min((rect.height() - 14.) / bounds.height().max(0.001));
    let screen = |p: Vec2| rect.center() + (Pos2::ZERO + p - bounds.center()) * scale;
    for node in joints.iter().copied() {
        let Some(p) = point(node) else {
            continue;
        };
        let mut parent = hierarchy.parents[node];
        while let Some(i) = parent {
            if joints.binary_search(&i).is_ok() {
                if let Some(q) = point(i) {
                    paint.line_segment([screen(p), screen(q)], Stroke::new(1.5_f32, color));
                }
                break;
            }
            parent = hierarchy.parents[i];
        }
        paint.circle_filled(screen(p), 2.3, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retarget_comparison_samples_body_without_installing() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (source_file, target_file) = crate::rig::test_retarget_pair_with_motion(dir.path())?;
        let mut project = Project::create(dir.path(), "Comparison")?;
        let source_id = project.import(&source_file)?;
        let target_id = project.import(&target_file)?;
        let source = project.assets[source_id].mesh.rig.as_ref().unwrap();
        let target = project.assets[target_id].mesh.rig.as_ref().unwrap();
        let preview = Preview::new(source, target, 0, true);
        assert!(preview.matches(source, target, 0, true));
        assert!(!preview.matches(source, target, 0, false));
        let converted = preview.result.as_ref().as_ref().expect("native conversion");
        assert!(!target.animated_humanoid_bindings(converted).is_empty());
        let source_clip = &source.retarget_sources()[0];
        assert_ne!(
            source.retarget_preview_pose(source_clip, 0.),
            source.retarget_preview_pose(source_clip, source_clip.duration)
        );
        let middle = converted.duration * 0.37;
        assert_ne!(
            target.retarget_preview_pose(converted, 0.),
            target.retarget_preview_pose(converted, middle)
        );
        let expected = target.retarget_preview_pose(converted, middle);
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 720.));
        let draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| show(ui, &project, target_id, true));
                },
            )
        };
        draw(vec![]);
        let point = ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new("retarget-compare-toggle")))
            .expect("visible comparison toggle")
            .center();
        for pressed in [true, false] {
            draw(vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let mut output = draw(vec![]);
        for _ in 0..3 {
            output = draw(vec![]);
        }
        let circle = |color| {
            output.shapes.iter().any(
                |shape| matches!(&shape.shape, egui::Shape::Circle(mark) if mark.fill == color),
            )
        };
        assert!(circle(Color32::LIGHT_BLUE), "the source diagram is visible");
        assert!(circle(Color32::GOLD), "the converted diagram is visible");
        assert!(project.retargeted().is_empty());
        assert!(project.actors.is_empty());
        let installed = project.install_retargeted_clip(target_id, source_id, 0, true)?;
        let target = project.assets[target_id].mesh.rig.as_ref().unwrap();
        assert_eq!(
            expected,
            target.retarget_preview_pose(&target.clips[installed], middle)
        );
        Ok(())
    }
}
