//! Transient, view-space mesh component selection for static modeling assets.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PickKind {
    #[default]
    Object,
    Vertex,
    Edge,
    Triangle,
}

impl PickKind {
    const ALL: [Self; 4] = [Self::Object, Self::Vertex, Self::Edge, Self::Triangle];
    fn label(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Vertex => "Vertex",
            Self::Edge => "Edge",
            Self::Triangle => "Face",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Component {
    Vertex(usize),
    Edge(usize),
    Triangle,
}

#[derive(Clone, Copy)]
struct Selection {
    actor: usize,
    asset: usize,
    revision: u64,
    triangle: usize,
    component: Component,
}

#[derive(Default)]
pub(super) struct ModelComponents {
    kind: PickKind,
    hit: Option<Selection>,
}

fn component_at(kind: PickKind, point: Pos2, points: [Pos2; 3]) -> Option<Component> {
    let closest = |measure: &dyn Fn(usize) -> f32| {
        let (index, distance) = (0..3)
            .map(|i| (i, measure(i)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        (distance <= 18.).then_some(index)
    };
    match kind {
        PickKind::Object => None,
        PickKind::Triangle => Some(Component::Triangle),
        PickKind::Vertex => closest(&|i| point.distance(points[i])).map(Component::Vertex),
        PickKind::Edge => closest(&|i| {
            let start = points[i];
            let axis = points[(i + 1) % 3] - start;
            let v = ((point - start).dot(axis) / axis.length_sq().max(0.001)).clamp(0., 1.);
            point.distance(start + axis * v)
        })
        .map(Component::Edge),
    }
}

impl Editor {
    fn editable_components_actor(&self) -> Option<(usize, &crate::project::Actor)> {
        if self.modes.active != modes::EditorMode::Modeling {
            return None;
        }
        let i = self.selected_actor?;
        let a = self.project.actors.get(i)?;
        let item = self.project.assets.get(a.asset)?;
        (a.visible
            && a.scene.is_none()
            && item.builtin.is_none()
            && item.mesh.rig.is_none()
            && item.mesh.vertices.len() >= 3)
            .then_some((i, a))
    }

    pub(super) fn component_pick_active(&self) -> bool {
        self.modes.components.kind != PickKind::Object
            && !self.modes.has_modeling_preview()
            && self.editable_components_actor().is_some()
    }

    fn current_component(&self) -> Option<Selection> {
        if !self.component_pick_active() {
            return None;
        }
        let (i, actor) = self.editable_components_actor()?;
        self.modes.components.hit.filter(|h| {
            h.actor == i
                && h.asset == actor.asset
                && self
                    .meshes
                    .get(actor.asset)
                    .is_some_and(|mesh| mesh.revision() == h.revision)
        })
    }

    pub(super) fn modeling_components_ui(&mut self, ui: &mut egui::Ui) {
        if self.editable_components_actor().is_none() || self.modes.has_modeling_preview() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Select");
            for kind in PickKind::ALL {
                let button = ui.selectable_label(self.modes.components.kind == kind, kind.label());
                if button.clicked() && self.modes.components.kind != kind {
                    self.modes.components.kind = kind;
                    self.modes.components.hit = None;
                }
            }
        });
        if self.component_pick_active() {
            if let Some(hit) = self.current_component() {
                let label = match hit.component {
                    Component::Vertex(_) => "Vertex",
                    Component::Edge(_) => "Edge",
                    Component::Triangle => "Triangle",
                };
                ui.weak(format!(
                    "{label} selected on triangle {}.",
                    hit.triangle + 1
                ));
                if hit.component == Component::Triangle {
                    let action = ui.button("Extrude Face Region…")
                        .on_hover_text("Expand this triangle to its connected flat face region, then preview an extrusion");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-face-extrude"), action.rect));
                    if action.clicked() { self.begin_modeling_face_extrude(hit.actor, hit.triangle); }
                }
            } else {
                ui.weak("Click the selected mesh. Face selection follows the triangles in the imported mesh.");
            }
        }
        ui.add_space(4.);
    }

    pub(super) fn pick_modeling_component(&mut self, rect: Rect, point: Pos2) -> bool {
        if !self.component_pick_active() || !rect.is_positive() {
            return false;
        }
        let (index, actor) = self.editable_components_actor().unwrap();
        let asset = actor.asset;
        let transform = self.actor_visual_transform(index, actor);
        let inv = transform.inverse();
        let (camera, cfg) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), cfg);
        let (eye, ray) = Self::screen_ray(camera, cfg, rect, point);
        let local_eye = inv.transform_point3(eye);
        let local_ray = inv.transform_vector3(ray);
        let vertices = &self.project.assets[asset].mesh.vertices;
        let hit = vertices
            .chunks_exact(3)
            .enumerate()
            .filter_map(|(i, t)| {
                let local = [t[0], t[1], t[2]].map(|v| Vec3::from_array(v.position));
                let distance = gizmo::triangle_hit(local_eye, local_ray, local)?;
                gizmo::project(matrix, rect, eye + ray * distance)?;
                Some((distance, i, local))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        self.modes.components.hit = hit.and_then(|(_, triangle, local)| {
            let mut points = [Pos2::ZERO; 3];
            if self.modes.components.kind != PickKind::Triangle {
                for (dst, point) in points.iter_mut().zip(local) {
                    *dst = gizmo::project(matrix, rect, transform.transform_point3(point))?.0;
                }
            }
            let component = component_at(self.modes.components.kind, point, points)?;
            Some(Selection {
                actor: index,
                asset,
                revision: self.meshes.get(asset)?.revision(),
                triangle,
                component,
            })
        });
        true
    }

    pub(super) fn paint_modeling_component(&self, ui: &egui::Ui, rect: Rect) {
        let Some(h) = self.current_component() else {
            return;
        };
        let Some(actor) = self.project.actors.get(h.actor) else {
            return;
        };
        let v = &self.project.assets[h.asset].mesh.vertices;
        let start = h.triangle * 3;
        let Some(tri) = v.get(start..start + 3) else {
            return;
        };
        let (camera, cfg) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), cfg);
        let transform = self.actor_visual_transform(h.actor, actor);
        let mut projected = [Pos2::ZERO; 3];
        for (dst, v) in projected.iter_mut().zip(tri) {
            let Some((p, _)) = gizmo::project(
                matrix,
                rect,
                transform.transform_point3(Vec3::from_array(v.position)),
            ) else {
                return;
            };
            *dst = p;
        }
        let painter = ui.painter().with_clip_rect(rect);
        let highlight = C::from_rgb(255, 174, 71);
        match h.component {
            Component::Vertex(i) => {
                painter.circle_filled(projected[i], 5., highlight);
            }
            Component::Edge(i) => {
                painter.line_segment(
                    [projected[i], projected[(i + 1) % 3]],
                    Stroke::new(3.0_f32, highlight),
                );
            }
            Component::Triangle => {
                painter.add(egui::Shape::convex_polygon(
                    projected.to_vec(),
                    C::from_rgba_unmultiplied(255, 164, 48, 55),
                    Stroke::new(2.0_f32, highlight),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_component_distances_distinguish_corner_edge_and_face() {
        let p = [Pos2::new(0., 0.), Pos2::new(100., 0.), Pos2::new(0., 100.)];
        assert_eq!(
            component_at(PickKind::Vertex, Pos2::new(3., 4.), p),
            Some(Component::Vertex(0))
        );
        assert_eq!(
            component_at(PickKind::Edge, Pos2::new(50., 4.), p),
            Some(Component::Edge(0))
        );
        assert_eq!(component_at(PickKind::Vertex, Pos2::new(50., 4.), p), None);
        assert_eq!(
            component_at(PickKind::Triangle, Pos2::new(20., 20.), p),
            Some(Component::Triangle)
        );
    }

    #[test]
    #[ignore = "native DX12 adapter exercises the editor's actual component viewport picker"]
    fn component_picker_selects_fronts_and_preserves_project_state() -> anyhow::Result<()> {
        let gpu =
            super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Component selection")?;
        let asset = project.import(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/triangle.glb"),
        )?;
        let actor = project.place(asset)?;
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.modes.active = modes::EditorMode::Modeling;
        app.select_actor(actor);
        app.modes.components.kind = PickKind::Triangle;
        app.camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 4.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let tri = &app.project.assets[asset].mesh.vertices[..3];
        let xform = app.actor_visual_transform(actor, &app.project.actors[actor]);
        let points =
            [tri[0], tri[1], tri[2]].map(|v| xform.transform_point3(Vec3::from_array(v.position)));
        let (cam, cfg) = app.displayed_view();
        let matrix = cam.matrix_for(rect.aspect_ratio(), cfg);
        let [a, b, c] = points.map(|p| gizmo::project(matrix, rect, p).unwrap().0);
        let centroid = Pos2::new((a.x + b.x + c.x) / 3., (a.y + b.y + c.y) / 3.);
        let before = serde_json::to_vec(&app.project.actors[actor])?;
        assert!(app.pick_modeling_component(rect, centroid));
        assert!(matches!(
            app.current_component().unwrap().component,
            Component::Triangle
        ));
        app.modes.components.kind = PickKind::Vertex;
        assert!(app.pick_modeling_component(rect, a.lerp(centroid, 0.02)));
        assert!(matches!(
            app.current_component().unwrap().component,
            Component::Vertex(0)
        ));
        app.modes.components.kind = PickKind::Edge;
        assert!(app.pick_modeling_component(rect, a.lerp(b, 0.5).lerp(centroid, 0.02)));
        assert!(matches!(
            app.current_component().unwrap().component,
            Component::Edge(0)
        ));
        assert_eq!(serde_json::to_vec(&app.project.actors[actor])?, before);
        assert!(!app.dirty);
        app.modes.components.kind = PickKind::Object;
        assert!(app.current_component().is_none());
        assert!(!app.pick_modeling_component(rect, centroid));
        Ok(())
    }

    #[test]
    #[ignore = "requires an offscreen native adapter; uses the face picker and Modeling UI action"]
    fn face_component_extrusion_cancel_accept_and_reopen() -> anyhow::Result<()> {
        let gpu = super::super::tests::offscreen_gpu_preferred(wgpu::PowerPreference::HighPerformance)?;
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Extrude picked face")?;
        let source = project.import(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/triangle.glb"),
        )?;
        let actor = project.place(source)?;
        let other = project.place(source)?;
        project.actors[other].position.x += 4.;
        let content = project.root.join("Content");
        let src = content.join(&project.assets[source].file);
        let bytes = std::fs::read(&src)?;
        let file_count = || std::fs::read_dir(&content).unwrap().count();
        let files = file_count();
        let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
        app.modes.active = modes::EditorMode::Modeling;
        app.select_actor(actor);
        app.modes.components.kind = PickKind::Triangle;
        app.camera = OrbitCamera { target: Vec3::ZERO, distance: 4., yaw: 0., pitch: 0., roll: 0., };
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 600.));
        let (camera, cfg) = app.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), cfg);
        let local = &app.project.assets[source].mesh.vertices;
        let transform = app.actor_visual_transform(actor, &app.project.actors[actor]);
        let point = [local[0], local[1], local[2]].map(|v|
            gizmo::project(matrix, rect, transform.transform_point3(Vec3::from_array(v.position))).unwrap().0);
        let centroid = Pos2::new(
            (point[0].x + point[1].x + point[2].x) / 3.,
            (point[0].y + point[1].y + point[2].y) / 3.,
        );
        let ctx = egui::Context::default();
        theme(&ctx);
        let frame = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput { screen_rect: Some(rect), events, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.modeling_components_ui(ui));
            });
        };
        let start = |app: &mut Editor| {
            assert!(app.pick_modeling_component(rect, centroid));
            frame(app, Vec::new());
            let target = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-face-extrude"))).unwrap().center();
            for pressed in [true, false] {
                frame(app, vec![egui::Event::PointerMoved(target), egui::Event::PointerButton {
                    pos: target, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                }]);
            }
            assert!(app.modes.has_modeling_preview(), "{}", app.status.1);
        };
        start(&mut app);
        assert!(!app.dirty);
        assert_eq!(file_count(), files);
        app.set_modeling_extrude_distance(0.);
        app.accept_modeling_preview();
        assert!(app.modes.has_modeling_preview(), "invalid distance must not accept the last valid mesh");
        assert_eq!(app.project.actors[actor].asset, source);
        assert_eq!(file_count(), files);
        app.cancel_modeling_preview();
        assert!(!app.modes.has_modeling_preview());
        assert!(!app.dirty);
        start(&mut app);
        app.set_modeling_extrude_distance(0.45);
        app.accept_modeling_preview();
        assert!(app.status.0, "{}", app.status.1);
        let derived = app.project.actors[actor].asset;
        assert_ne!(derived, source);
        assert_eq!(app.project.actors[other].asset, source);
        assert_eq!(app.project.assets[derived].mesh.vertices.len(), 24);
        assert_eq!(std::fs::read(&src)?, bytes);
        assert!(app.save());
        let reopened = Project::open(&app.project.root)?;
        assert_eq!(reopened.actors[other].asset, source);
        assert_eq!(reopened.assets[reopened.actors[actor].asset].mesh.vertices.len(), 24);
        Ok(())
    }

}
