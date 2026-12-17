use super::*;

#[derive(Default)]
pub(super) struct Measurement {
    points: Vec<Vec3>,
    bounds: Option<(Vec3, Vec3)>,
}

fn angle(a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let ab = (a - b).try_normalize()?;
    let cb = (c - b).try_normalize()?;
    Some(ab.dot(cb).clamp(-1., 1.).acos().to_degrees())
}

fn bounds(points: impl Iterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
    points
        .filter(|p| p.is_finite())
        .map(|v| (v, v))
        .reduce(|(lo, hi), (v, _)| (lo.min(v), hi.max(v)))
}

impl Editor {
    pub(super) fn measure_at(&mut self, rect: Rect, point: Pos2, clear: bool) {
        if clear {
            self.measurement = Default::default();
            return;
        }
        let Some((index, p)) = self.mesh_hit(rect, point) else {
            self.measurement = Default::default();
            return;
        };
        let actor = &self.project.actors[index];
        let transform = self.actor_visual_transform(index, actor);
        let mesh = &self.project.assets[actor.asset].mesh;
        let m = &mut self.measurement;
        if m.points.len() >= 3 {
            m.points.clear();
        }
        if m.points.is_empty() {
            m.bounds = bounds(
                mesh.vertices
                    .iter()
                    .map(|v| transform.transform_point3(Vec3::from_array(v.position))),
            );
        } else {
            m.bounds = None;
        }
        m.points.push(p);
    }

    pub(super) fn paint_measurement(&self, ui: &egui::Ui, rect: Rect) {
        let m = &self.measurement;
        if m.points.is_empty() {
            return;
        }
        let (camera, config) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), config);
        let project = |p| gizmo::project(matrix, rect, p).map(|v| v.0);
        let painter = ui.painter().with_clip_rect(rect);
        let color = C::from_rgb(255, 210, 84);
        let line = |a, b, stroke| {
            if let (Some(x), Some(y)) = (project(a), project(b)) {
                painter.line_segment([x, y], stroke);
            }
        };
        let mut label = String::new();
        if let Some((lo, hi)) = m.bounds {
            let d = hi - lo;
            label = format!(
                "World bounds   X {:.3}   Y {:.3}   Z {:.3} m",
                d.x, d.y, d.z
            );
            for mask in 0..8 {
                let p = Vec3::new(
                    if mask & 1 == 0 { lo.x } else { hi.x },
                    if mask & 2 == 0 { lo.y } else { hi.y },
                    if mask & 4 == 0 { lo.z } else { hi.z },
                );
                for axis in 0..3 {
                    if mask & (1 << axis) == 0 {
                        let mut end = p;
                        end[axis] = hi[axis];
                        line(p, end, Stroke::new(1_f32, color.gamma_multiply(0.72)));
                    }
                }
            }
        }
        for &point in &m.points {
            if let Some(p) = project(point) {
                painter.circle_filled(p, 4., color);
            }
        }
        for pair in m.points.windows(2) {
            line(pair[0], pair[1], Stroke::new(2_f32, color));
            label.push_str(&format!("   {:.3} m", pair[0].distance(pair[1])));
        }
        if let [a, b, c] = m.points.as_slice() {
            if let Some(degrees) = angle(*a, *b, *c) {
                label.push_str(&format!("   {:.2} deg", degrees));
            } else {
                label.push_str("   Coincident points");
            }
        }
        let text = painter.layout_no_wrap(
            format!("{label}    Shift + MMB to clear"),
            egui::FontId::monospace(13.),
            color,
        );
        let origin = rect.left_bottom() + egui::vec2(14., -34.);
        painter.rect_filled(
            Rect::from_min_size(origin, text.size()).expand(5.),
            3.,
            C::from_black_alpha(220),
        );
        painter.galley(origin, text, color);
    }
}

#[test]
fn measurement_geometry() {
    assert!((angle(Vec3::X, Vec3::ZERO, Vec3::Y).unwrap() - 90.).abs() < 0.001);
    assert_eq!(angle(Vec3::ZERO, Vec3::ZERO, Vec3::Y), None);
    assert_eq!(
        bounds([Vec3::X, -Vec3::Y, Vec3::Z * 3.].into_iter()),
        Some((-Vec3::Y, Vec3::new(1., 0., 3.)))
    );
}

#[test]
#[ignore = "native GPU for editor mesh picking and viewport measurement"]
fn middle_click_geometry_in_both_views() -> anyhow::Result<()> {
    let state = super::tests::offscreen_gpu()?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let dir = tempfile::tempdir()?;
    let mut app = Editor::from_project(
        Viewport::new(&state),
        Project::create(dir.path(), "Measure studio")?,
    )?;
    let demo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/demo/Studio sculpture.obj");
    assert!(app.import_file(demo, false));
    app.place_selected();
    app.drawer_open = false;
    app.frame_selected();
    let id = app.selected_actor.unwrap();
    let draw = |app: &mut Editor, events: Vec<egui::Event>, modifiers: egui::Modifiers| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1360., 850.))),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| app.draw(ctx),
        );
    };
    let click = |app: &mut Editor, pos, mods| {
        for pressed in [true, false] {
            draw(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Middle,
                        pressed,
                        modifiers: mods,
                    },
                ],
                mods,
            );
        }
    };
    for projection in [Projection::Perspective, Projection::Top] {
        app.set_projection(projection);
        for _ in 0..3 {
            draw(&mut app, vec![], egui::Modifiers::NONE);
        }
        let rect = ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect")))
            .unwrap();
        let points: Vec<_> = (-10..=10)
            .flat_map(|x| {
                (-10..=10).map(move |y| rect.center() + egui::vec2(x as f32 * 8., y as f32 * 8.))
            })
            .filter(|&p| app.mesh_hit(rect, p).is_some_and(|(i, _)| i == id))
            .collect();
        assert!(points.len() >= 3, "No projected fixture for {projection:?}");
        let pos = points[points.len() / 2];
        click(&mut app, pos, egui::Modifiers::NONE);
        assert!(app.measurement.bounds.is_some());
        click(&mut app, points[0], egui::Modifiers::NONE);
        click(&mut app, *points.last().unwrap(), egui::Modifiers::NONE);
        assert_eq!(app.measurement.points.len(), 3);
        click(&mut app, pos, egui::Modifiers::SHIFT);
        assert!(app.measurement.points.is_empty());
    }
    Ok(())
}
