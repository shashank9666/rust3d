//! Screen-space rendering and hit testing for world-space transform handles.
use super::*;
use crate::project::Actor;
use glam::{EulerRot, Mat4, Quat};
use std::f32::consts::TAU;

const COLORS: [C; 3] = [
    C::from_rgb(238, 72, 68),
    C::from_rgb(112, 210, 75),
    C::from_rgb(63, 155, 255),
];
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const HANDLE: f32 = 65.;
const RING_SEGMENTS: usize = 64;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Select,
    #[default]
    Move,
    Rotate,
    Scale,
}

impl Mode {
    pub(super) const TOOLS: [(Self, Icon, &'static str, egui::Key); 4] = [
        (Self::Select, Icon::Cursor, "Select", egui::Key::Q),
        (Self::Move, Icon::Move, "Move (world axis)", egui::Key::W),
        (
            Self::Rotate,
            Icon::Rotate,
            "Rotate (world axis)",
            egui::Key::E,
        ),
        (Self::Scale, Icon::Scale, "Scale uniformly", egui::Key::R),
    ];
}

#[derive(Default)]
pub(super) struct Gizmo {
    pub(super) mode: Mode,
    drag: Option<Drag>,
    hovered: Option<usize>,
    /// True for the whole handle gesture, including the release frame.
    consumed_primary: bool,
}

#[derive(Clone, Copy)]
struct Guide {
    origin: Pos2,
    matrix: Mat4,
    world: Vec3,
    radius: f32,
    rect: Rect,
}

impl Guide {
    fn new(camera: OrbitCamera, view: ViewConfig, rect: Rect, world: Vec3) -> Option<Self> {
        if !rect.is_positive() {
            return None;
        }
        let matrix = camera.matrix_for(rect.aspect_ratio(), view);
        let (origin, depth) = project(matrix, rect, world)?;
        // For this perspective projection clip w is view-space distance. Invert
        // the vertical projection factor so handles remain usable when zooming.
        let radius = HANDLE * depth / (0.5 * rect.height() * matrix.row(1).truncate().length());
        (rect.expand(HANDLE + 10.).contains(origin) && radius.is_finite() && radius > 0.).then_some(
            Self {
                origin,
                matrix,
                world,
                radius,
                rect,
            },
        )
    }

    fn axis(&self, i: usize) -> Option<Pos2> {
        let end = project(self.matrix, self.rect, self.world + AXES[i] * self.radius)?.0;
        ((end - self.origin).length() > 13.).then_some(end)
    }

    fn ring(&self, i: usize) -> Vec<(Pos2, Pos2)> {
        let u = AXES[(i + 1) % 3];
        let v = AXES[(i + 2) % 3];
        let point = |j: usize| {
            let (s, c) = (TAU * j as f32 / RING_SEGMENTS as f32).sin_cos();
            project(
                self.matrix,
                self.rect,
                self.world + (u * c + v * s) * self.radius,
            )
            .map(|(p, _)| p)
        };
        (0..RING_SEGMENTS)
            .filter_map(|j| Some((point(j)?, point(j + 1)?)))
            .collect()
    }

    fn hit(&self, mode: Mode, pointer: Pos2) -> Option<Hit> {
        match mode {
            Mode::Select => None,
            Mode::Move => (0..3)
                .filter_map(|i| {
                    let end = self.axis(i)?;
                    let axis = end - self.origin;
                    let start = self.origin + axis.normalized() * 8.;
                    let d = segment_distance(pointer, start, end);
                    (d <= 8.).then_some((d, Hit::Move(i)))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, hit)| hit),
            Mode::Rotate => (0..3)
                .filter_map(|i| {
                    self.ring(i)
                        .into_iter()
                        .filter_map(|(a, b)| {
                            let d = segment_distance(pointer, a, b);
                            let tangent = (b - a).normalized();
                            (d <= 7. && (b - a).length() >= 1. && tangent.length_sq() > 0.)
                                .then_some((d, Hit::Rotate(i, tangent)))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, hit)| hit),
            Mode::Scale => (pointer.distance(self.origin) <= 11.).then_some(Hit::Scale),
        }
    }
}

fn project(matrix: Mat4, rect: Rect, world: Vec3) -> Option<(Pos2, f32)> {
    let clip = matrix * world.extend(1.);
    if !clip.is_finite() || clip.w <= 0. || clip.z < 0. || clip.z > clip.w {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some((
        rect.center() + egui::vec2(ndc.x * rect.width() * 0.5, -ndc.y * rect.height() * 0.5),
        clip.w,
    ))
}

fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_sq().max(0.001)).clamp(0., 1.);
    p.distance(a + d * t)
}

#[derive(Clone, Copy)]
enum Hit {
    Move(usize),
    Rotate(usize, Vec2),
    Scale,
}

impl Hit {
    fn axis(self) -> usize {
        match self {
            Self::Move(i) | Self::Rotate(i, _) => i,
            Self::Scale => 3,
        }
    }
}

struct Drag {
    index: usize,
    initial: Actor,
    hit: Hit,
    pointer: Pos2,
    move_start: f32,
    guide: Guide,
    camera: OrbitCamera,
    view: ViewConfig,
    frame: u32,
    is_preview: bool,
    previous_draft: Option<(usize, u32, Pose)>,
    preview: Pose,
}

impl Drag {
    fn calculate(&self, pointer: Pos2, settings: &EditorSettings) -> Option<Pose> {
        let delta = pointer - self.pointer;
        let mut a = self.initial.clone();
        // No motion means no change, including when the pose starts off grid.
        if delta.length_sq() > 1. {
            match self.hit {
                Hit::Move(i) => {
                    let p = Editor::screen_ray(self.camera, self.view, self.guide.rect, pointer);
                    let u = closest_axis(self.guide.world, AXES[i], p)?;
                    a.position[i] = snapped(
                        a.position[i] + u - self.move_start,
                        settings
                            .translation_snap
                            .then_some(settings.translation_step),
                        -100_000. ..=100_000.,
                    );
                }
                Hit::Rotate(i, tangent) => {
                    let angle = snapped(
                        delta.dot(tangent) / HANDLE * 180. / std::f32::consts::PI,
                        settings.rotation_snap.then_some(settings.rotation_step),
                        -720. ..=720.,
                    );
                    if angle != 0. {
                        let e = a.rotation.to_array().map(f32::to_radians);
                        let before = Quat::from_euler(EulerRot::XYZ, e[0], e[1], e[2]);
                        let q = Quat::from_axis_angle(AXES[i], angle.to_radians()) * before;
                        let (x, y, z) = q.to_euler(EulerRot::XYZ);
                        // Keep Euler angle representations nearest the starting pose.
                        let r = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
                        a.rotation = Vec3::from_array(std::array::from_fn(|j| {
                            (r[j] + ((a.rotation[j] - r[j]) / 360.).round() * 360.)
                                .clamp(-360_000., 360_000.)
                        }));
                    }
                }
                Hit::Scale => {
                    let value = a.scale * ((delta.x - delta.y) / HANDLE).clamp(-16., 16.).exp();
                    a.scale = snapped(
                        value,
                        settings.scale_snap.then_some(settings.scale_step),
                        0.001..=1000.,
                    );
                }
            }
        }
        Some(Pose::capture(&a))
    }
}

// Parameter u for the closest point pivot + u * axis to a traced ray.
fn closest_axis(pivot: Vec3, axis: Vec3, (eye, ray): (Vec3, Vec3)) -> Option<f32> {
    let cos = axis.dot(ray);
    let denominator = 1. - cos * cos;
    if denominator < 0.004 {
        return None;
    }
    let offset = eye - pivot;
    let u = (offset.dot(axis) - cos * offset.dot(ray)) / denominator;
    u.is_finite().then_some(u)
}

impl Editor {
    pub(super) fn pick_actor(&mut self, rect: Rect, point: Pos2) {
        let (camera, config) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), config);
        let (eye, ray) = Self::screen_ray(camera, config, rect, point);
        let nearest = self
            .project
            .actors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.visible)
            .filter_map(|(i, a)| {
                let transform = self.actor_visual_transform(i, a).inverse();
                let origin = transform.transform_point3(eye);
                let direction = transform.transform_vector3(ray);
                self.project.assets[a.asset]
                    .mesh
                    .vertices
                    .chunks_exact(3)
                    .filter_map(|t| {
                        triangle_hit(
                            origin,
                            direction,
                            [t[0], t[1], t[2]].map(|v| Vec3::from_array(v.position)),
                        )
                        .filter(|distance| project(matrix, rect, eye + ray * *distance).is_some())
                    })
                    .min_by(f32::total_cmp)
                    .map(|distance| (i, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = nearest {
            self.select_actor(i);
        } else {
            self.selected_actor = None;
            self.pose_draft = None;
        }
    }

    pub(super) fn transform_shortcuts(&mut self, ctx: &egui::Context) {
        if self.gizmo.drag.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                let drag = self.gizmo.drag.take().unwrap();
                self.pose_draft = drag.previous_draft;
                // Retain pointer capture until release; Escape must not pivot the camera.
            }
            return;
        }
        for (mode, _, _, key) in Mode::TOOLS {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                self.gizmo.mode = mode;
            }
        }
    }

    fn gizmo_guide(&self, rect: Rect) -> Option<(usize, Actor, Guide)> {
        let i = self.selected_actor?;
        let mut a = self.project.actors.get(i)?.clone();
        if !a.visible {
            return None;
        }
        if let Some(pose) = self.animated_pose(i) {
            pose.apply(&mut a);
        }
        if let Some(d) = self.gizmo.drag.as_ref().filter(|d| d.index == i) {
            d.preview.apply(&mut a);
        }
        // The handle follows the evaluated actor. Editing still changes the authored
        // transform underneath the graph, rather than recording its offset twice.
        let mut displayed = a.clone();
        if let Some(adjustment) =
            self.project
                .blueprint
                .adjustment(i, self.transport.frame(), self.project.sequence.fps)
        {
            adjustment.apply(&mut displayed);
        }
        let guide = Guide::new(
            self.camera,
            self.free_view_config(),
            rect,
            displayed.position,
        )?;
        Some((i, a, guide))
    }

    pub(super) fn gizmo_active(&self) -> bool {
        self.gizmo.consumed_primary
    }

    pub(super) fn gizmo_pose(&self, index: usize) -> Option<Pose> {
        self.gizmo
            .drag
            .as_ref()
            .filter(|d| d.index == index && !d.is_preview)
            .map(|d| d.preview)
    }

    pub(super) fn update_gizmo(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        res: &egui::Response,
        drawer_rect: Option<Rect>,
    ) {
        use egui::PointerButton::Primary;
        let (pointer, pressed, down, released) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.button_pressed(Primary),
                i.pointer.button_down(Primary),
                i.pointer.button_released(Primary),
            )
        });
        if !down && !released {
            self.gizmo.consumed_primary = false;
        }
        self.gizmo.hovered = None;
        if let Some(drag) = &mut self.gizmo.drag {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if self.selected_actor != Some(drag.index)
                || self.project.actors.get(drag.index).is_none()
                || (drag.is_preview
                    && (!self.show_sequencer || self.transport.frame() != drag.frame))
            {
                self.gizmo.drag = None;
                return;
            }
            if let Some(pose) = pointer.and_then(|p| drag.calculate(p, &self.settings)) {
                drag.preview = pose;
                if drag.is_preview {
                    self.pose_draft = if pose == Pose::capture(&drag.initial) {
                        drag.previous_draft
                    } else {
                        Some((drag.index, drag.frame, pose))
                    };
                }
            }
            if !down {
                let drag = self.gizmo.drag.take().unwrap();
                if !drag.is_preview && drag.preview != Pose::capture(&drag.initial) {
                    drag.preview.apply(&mut self.project.actors[drag.index]);
                    self.dirty = true;
                }
            }
            return;
        }
        if self.gizmo.consumed_primary
            || (!res.hovered() && !res.is_pointer_button_down_on())
            || self.show_import
            || self.preferences.is_some()
            || self.exit_prompt
            || self.project_prompt.is_some()
        {
            return;
        }
        let Some(pointer) =
            pointer.filter(|p| rect.contains(*p) && !drawer_rect.is_some_and(|r| r.contains(*p)))
        else {
            return;
        };
        let Some((index, initial, guide)) = self.gizmo_guide(rect) else {
            return;
        };
        let Some(hit) = guide.hit(self.gizmo.mode, pointer) else {
            return;
        };
        self.gizmo.hovered = Some(hit.axis());
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        if pressed && res.is_pointer_button_down_on() {
            let move_start = match hit {
                Hit::Move(i) => {
                    let Some(u) = closest_axis(guide.world, AXES[i], self.world_ray(rect, pointer))
                    else {
                        return;
                    };
                    u
                }
                _ => 0.,
            };
            self.gizmo.consumed_primary = true;
            self.transport.playing = false;
            self.gizmo.drag = Some(Drag {
                index,
                preview: Pose::capture(&initial),
                initial,
                hit,
                pointer,
                move_start,
                guide,
                camera: self.camera,
                view: self.free_view_config(),
                frame: self.transport.frame(),
                is_preview: self.animated_pose(index).is_some(),
                previous_draft: self.pose_draft,
            });
        }
    }

    pub(super) fn paint_gizmo(&self, ui: &egui::Ui, rect: Rect) {
        let Some((_, _, g)) = self.gizmo_guide(rect) else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect);
        let hot = self
            .gizmo
            .drag
            .as_ref()
            .map(|d| d.hit.axis())
            .or(self.gizmo.hovered);
        let color = |i: usize| {
            if hot == Some(i) {
                C::from_rgb(255, 220, 92)
            } else {
                COLORS.get(i).copied().unwrap_or(TEXT)
            }
        };
        match self.gizmo.mode {
            Mode::Select => {}
            Mode::Move => {
                for (i, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                    let Some(end) = g.axis(i) else {
                        continue;
                    };
                    let d = (end - g.origin).normalized();
                    let n = egui::vec2(-d.y, d.x);
                    painter.line_segment([g.origin, end], Stroke::new(4_f32, C::BLACK));
                    painter.line_segment([g.origin, end], Stroke::new(2_f32, color(i)));
                    painter.add(egui::Shape::convex_polygon(
                        vec![end, end - d * 10. + n * 4.8, end - d * 10. - n * 4.8],
                        color(i),
                        Stroke::new(1_f32, C::BLACK),
                    ));
                    painter.text(
                        end + d * 10.,
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(11.),
                        color(i),
                    );
                }
                painter.circle_filled(g.origin, 4., C::BLACK);
                painter.circle_filled(g.origin, 2.6, TEXT);
            }
            Mode::Rotate => {
                for path in [false, true] {
                    for i in 0..3 {
                        for (a, b) in g.ring(i) {
                            painter.line_segment(
                                [a, b],
                                Stroke::new(
                                    if path { 2_f32 } else { 4_f32 },
                                    if path { color(i) } else { C::BLACK },
                                ),
                            );
                        }
                    }
                }
            }
            Mode::Scale => {
                for (i, _) in AXES.iter().enumerate() {
                    if let Some(end) = g.axis(i) {
                        let end = g.origin + (end - g.origin) * 0.64;
                        painter.line_segment([g.origin, end], Stroke::new(2_f32, COLORS[i]));
                        painter.rect_filled(
                            Rect::from_center_size(end, Vec2::splat(7.)),
                            1.,
                            COLORS[i],
                        );
                    }
                }
                painter.rect(
                    Rect::from_center_size(g.origin, Vec2::splat(14.)),
                    2.,
                    color(3),
                    Stroke::new(1_f32, C::BLACK),
                    StrokeKind::Inside,
                );
                if hot == Some(3) {
                    painter.text(
                        g.origin + egui::vec2(0., -18.),
                        egui::Align2::CENTER_CENTER,
                        "Uniform scale",
                        egui::FontId::proportional(12.),
                        TEXT,
                    );
                }
            }
        }
    }
}

// Retain world-length parameterization after transforming the normalized ray
// into an actor's local mesh space; do not normalize its transformed direction.
fn triangle_hit(origin: Vec3, direction: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = direction.cross(e2);
    let det = e1.dot(p);
    if det * det
        <= f32::EPSILON.powi(2)
            * direction.length_squared()
            * e1.length_squared()
            * e2.length_squared()
    {
        return None;
    }
    let t = origin - a;
    let u = t.dot(p) / det;
    if !(0. ..=1.).contains(&u) {
        return None;
    }
    let q = t.cross(e1);
    let v = direction.dot(q) / det;
    if v < 0. || u + v > 1. {
        return None;
    }
    let distance = e2.dot(q) / det;
    (distance.is_finite() && distance > 0.).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{offscreen_gpu, snapshot};
    use glam::Vec3Swizzles;

    #[test]
    fn ray_parameter_is_world_distance_under_scaled_actor() {
        let tri = [
            Vec3::new(-2., -2., 0.),
            Vec3::new(2., -2., 0.),
            Vec3::new(0., 2., 0.),
        ];
        let origin = Vec3::new(0., 0., 8.);
        assert_eq!(triangle_hit(origin, Vec3::NEG_Z * 2., tri), Some(4.));
        assert_eq!(
            triangle_hit(origin + Vec3::X * 4., Vec3::NEG_Z * 2., tri),
            None
        );
        assert_eq!(triangle_hit(origin, Vec3::Z, tri), None);
        assert_eq!(
            closest_axis(Vec3::ZERO, Vec3::X, (origin, Vec3::NEG_Z)),
            Some(0.)
        );
        assert_eq!(
            closest_axis(Vec3::ZERO, Vec3::Z, (origin, Vec3::NEG_Z)),
            None
        );
    }

    #[test]
    #[ignore = "native wgpu adapter required; RE5_GIZMO_CAPTURE is optional"]
    fn editor_shortcuts_pick_and_drag_actual_gizmos() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut app = Editor::from_project(
            Viewport::new(&state),
            Project::create(dir.path(), "Studio Gizmo")?,
        )?;
        let demo =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/demo/Studio sculpture.obj");
        assert!(app.import_file(demo, false));
        app.place_selected();
        app.drawer_open = false;
        app.frame_selected();
        let index = app.selected_actor.unwrap();
        assert!(app.save());
        app.settings.translation_step = 0.25;
        app.settings.scale_step = 0.25;
        let size = [1136, 680];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let frame = |app: &mut Editor, events: Vec<egui::Event>| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |c| app.draw(c),
            );
            textures.borrow_mut().append(out.textures_delta);
            out.shapes
        };
        let move_mouse = |p| vec![egui::Event::PointerMoved(p)];
        let button = |p, pressed| {
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let key = |key| {
            vec![
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let widget = |id| ctx.data(|d| d.get_temp::<Rect>(id)).unwrap();
        let rect = widget(egui::Id::new("test-viewport-rect"));
        frame(&mut app, key(egui::Key::Q));
        assert_eq!(app.gizmo.mode, Mode::Select);
        let empty = rect.left_top() + egui::vec2(5., 5.);
        for pressed in [true, false] {
            frame(&mut app, button(empty, pressed));
        }
        assert!(app.selected_actor.is_none());
        for pressed in [true, false] {
            frame(&mut app, button(rect.center(), pressed));
        }
        assert_eq!(
            app.selected_actor,
            Some(index),
            "click over rendered mesh should pick it"
        );

        frame(&mut app, key(egui::Key::W));
        assert_eq!(app.gizmo.mode, Mode::Move);
        let camera = app.camera;
        let (_, start, guide) = app.gizmo_guide(rect).unwrap();
        if let Some(path) = std::env::var_os("RE5_GIZMO_CAPTURE") {
            let shapes = frame(&mut app, vec![]);
            snapshot(&state, &ctx, shapes, textures.borrow().clone(), size, path)?;
        }
        let handle = guide.axis(0).unwrap();
        let screen_axis = (handle - guide.origin).normalized();
        let start_mouse = guide.origin + (handle - guide.origin) * 0.88;
        let end_mouse = start_mouse + screen_axis * 45.;
        frame(&mut app, button(start_mouse, true));
        assert!(app.gizmo_active());
        frame(&mut app, move_mouse(end_mouse));
        assert!(app.gizmo_pose(index).is_some(), "visible drag preview");
        assert_eq!(
            app.project.actors[index].position, start.position,
            "no commit until mouse up"
        );
        frame(&mut app, button(end_mouse, false));
        assert_eq!(
            app.camera, camera,
            "the handle gesture must not move the camera"
        );
        let moved = app.project.actors[index].position;
        assert_ne!(moved.x, start.position.x);
        assert_eq!(moved.x % 0.25, 0.);
        assert_eq!(moved.yz(), start.position.yz());
        assert!(app.dirty);
        assert!(app.save());
        let reopened = Project::open(dir.path().join("Studio Gizmo").as_path())?;
        assert_eq!(reopened.actors[index].position, moved);

        frame(&mut app, key(egui::Key::E));
        assert_eq!(app.gizmo.mode, Mode::Rotate);
        let (_, before, guide) = app.gizmo_guide(rect).unwrap();
        let (a, b) = guide
            .ring(1)
            .into_iter()
            .find(|(a, b)| {
                matches!(
                    guide.hit(Mode::Rotate, a.lerp(*b, 0.5)),
                    Some(Hit::Rotate(1, _))
                )
            })
            .unwrap();
        let p = a.lerp(b, 0.5);
        let end = p + (b - a).normalized() * 40.;
        frame(&mut app, button(p, true));
        frame(&mut app, move_mouse(end));
        frame(&mut app, button(end, false));
        let rotated = app.project.actors[index].rotation;
        assert_ne!(rotated, before.rotation);
        assert!((rotated.y % 10.).abs() < 0.001 || (rotated.y % 10.).abs() > 9.999);

        let tool = widget(egui::Id::new(("test-gizmo-mode", "R"))).center();
        for pressed in [true, false] {
            frame(&mut app, button(tool, pressed));
        }
        assert_eq!(app.gizmo.mode, Mode::Scale);
        let (_, _, guide) = app.gizmo_guide(rect).unwrap();
        let end = guide.origin + egui::vec2(44., -25.);
        frame(&mut app, button(guide.origin, true));
        frame(&mut app, move_mouse(end));
        frame(&mut app, key(egui::Key::Escape));
        frame(&mut app, button(end, false));
        assert_eq!(app.project.actors[index].scale, 1.);
        assert_eq!(
            app.camera, camera,
            "Escape must consume the cancelled handle release"
        );

        // With an existing transform track, dragging updates the editable pose
        // draft without changing the underlying actor or keys.
        let base = Pose::capture(&app.project.actors[index]);
        app.project.sequence.key(index, 0, base)?;
        app.show_sequencer = true;
        frame(&mut app, vec![]);
        let rect = widget(egui::Id::new("test-viewport-rect"));
        let (_, _, guide) = app.gizmo_guide(rect).unwrap();
        let end = guide.origin + egui::vec2(44., -25.);
        frame(&mut app, button(guide.origin, true));
        frame(&mut app, move_mouse(end));
        frame(&mut app, button(end, false));
        assert_eq!(app.project.sequence.sample(index, 0), Some(base));
        assert_eq!(Pose::capture(&app.project.actors[index]), base);
        let mut actor = app.project.actors[index].clone();
        app.animated_pose(index).unwrap().apply(&mut actor);
        assert!(actor.scale > 1.);
        assert_eq!(actor.scale % 0.25, 0.);
        Ok(())
    }
}
