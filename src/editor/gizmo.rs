//! Screen-space rendering and hit testing for world-space transform handles.
use super::*;
use crate::project::Actor;
use glam::{EulerRot, Mat3, Mat4, Quat};
use std::f32::consts::TAU;

const COLORS: [C; 3] = [
    C::from_rgb(238, 72, 68),
    C::from_rgb(63, 155, 255), // internal up (Unreal Z)
    C::from_rgb(112, 210, 75), // internal depth (Unreal Y)
];
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
const HANDLE: f32 = 78.;
const GRIP: f32 = 13.;
const PIVOT_GRIP: f32 = 8.;
pub(super) const AXIS_LABELS: [&str; 3] = ["X", "Z", "Y"];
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
        (Self::Scale, Icon::Scale, "Scale (local axes)", egui::Key::R),
    ];
}

#[derive(Default)]
pub(super) struct Gizmo {
    pub(super) mode: Mode,
    pub(super) vertex_snap: bool,
    pub(super) surface_snap: bool,
    pub(super) surface_align_normal: bool,
    pub(super) edit_pivot: bool,
    pub(super) temp_pivot: Option<(usize, Vec3)>,
    snap_indicator: Option<(Pos2, &'static str)>,
    drag: Option<Drag>,
    hovered: Option<usize>,
    /// True for the whole handle gesture, including the release frame.
    consumed_primary: bool,
    ik_hover: Option<IkHandle>,
    ik_drag: Option<IkDrag>,
    pub(super) fk_enabled: bool,
    pub(super) fk_user_choice: Option<bool>,
    pub(super) ik_hidden: bool,
    fk_hover: Option<usize>,
    fk_drag: Option<FkDrag>,
}

/// Draggable IK widgets: a limb target or its pole.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IkHandle {
    FootTarget(usize),
    FootPole(usize),
    HandTarget(usize),
    HandPole(usize),
}

impl IkHandle {
    fn slot(self) -> usize {
        match self {
            Self::FootTarget(slot)
            | Self::FootPole(slot)
            | Self::HandTarget(slot)
            | Self::HandPole(slot) => slot,
        }
    }

    fn pole(self) -> bool {
        matches!(self, Self::FootPole(_) | Self::HandPole(_))
    }

    fn hand(self) -> bool {
        matches!(self, Self::HandTarget(_) | Self::HandPole(_))
    }

    /// Stable id for test widgets and per-handle state.
    fn key(self) -> (usize, bool, bool) {
        (self.slot(), self.pole(), self.hand())
    }

    fn label(self) -> String {
        let side = if self.slot() == 0 { "Left" } else { "Right" };
        let limb = if self.hand() { "Hand" } else { "Foot" };
        let part = if self.pole() {
            "Pole"
        } else {
            "IK Target"
        };
        format!("{side} {limb} {part}")
    }
}

struct IkDrag {
    actor: usize,
    handle: IkHandle,
    asset: usize,
    start: Vec3,
    value: Vec3,
    plane: Vec3,
    normal: Vec3,
    inverse: Mat4,
    camera: OrbitCamera,
    view: ViewConfig,
    rect: Rect,
    frame: u32,
}


const FK_COLORS: [C; 3] = [
    C::from_rgb(238,72,68), C::from_rgb(112,210,75), C::from_rgb(63,155,255),
];

struct FkDrag {
    actor: usize, asset: usize, frame: u32, channel: crate::rig::body_pose::Channel,
    axis: usize, tangent: Vec2, pointer: Pos2, start: Vec3, value: Vec3, guide: Guide,
    translation: Option<PelvisTranslation>,
}

struct PelvisTranslation {
    basis: Mat4,
    camera: OrbitCamera,
    view: ViewConfig,
}

impl PelvisTranslation {
    fn delta(&self, guide: Guide, axis: usize, from: Pos2, to: Pos2) -> Option<Vec3> {
        let ray = |p| Editor::screen_ray(self.camera, self.view, guide.rect, p);
        let delta = to - from;
        if axis < 3 {
            let direction = AXES[axis];
            let projected = guide.axis(axis)? - guide.origin;
            let fallback = delta.dot(projected.normalized()) * guide.radius / projected.length();
            let amount = closest_axis(guide.world, direction, ray(to))
                .zip(closest_axis(guide.world, direction, ray(from)))
                .map(|(b, a)| b - a)
                .filter(|v| v.signum() == fallback.signum() && v.abs() <= fallback.abs() * 3.)
                .unwrap_or(fallback);
            Some(direction * amount)
        } else {
            let normal = guide.matrix.row(2).truncate().normalize_or_zero();
            let intersect = |p| {
                let (eye, dir) = ray(p);
                let denominator = dir.dot(normal);
                (denominator.abs() > 1e-6).then(|| eye + dir * (guide.world - eye).dot(normal) / denominator)
            };
            Some(intersect(to)? - intersect(from)?)
        }
    }
}
impl FkDrag {
    fn preview(&self, point: Pos2, settings: &EditorSettings) -> Vec3 {
        let delta = point - self.pointer;
        if delta.length_sq() <= 1. { return self.start; }
        if let Some(translation) = &self.translation {
            let Some(mut movement) = translation.delta(self.guide, self.axis, self.pointer, point) else {
                return self.start;
            };
            if settings.translation_snap {
                for i in 0..3 {
                    movement[i] = snapped(movement[i], Some(settings.translation_step), -100_000. ..=100_000.);
                }
            }
            let limit = self.channel.limit();
            let value = (self.start + translation.basis.transform_vector3(movement)).clamp(Vec3::splat(-limit), Vec3::splat(limit));
            return if self.channel.valid(value) { value } else { self.start };
        }
        let snap = settings.rotation_snap.then_some(settings.rotation_step);
        let r = (self.guide.radius * self.guide.rect.height() * self.guide.matrix.row(1).truncate().length()
            / (self.guide.matrix * self.guide.world.extend(1.)).w * 0.5).max(22.);
        let degrees = snapped(delta.dot(self.tangent) / r * 180. / std::f32::consts::PI, snap, -179. ..=179.);
        if degrees == 0. { return self.start; }
        let a = self.start.to_array().map(f32::to_radians);
        let q = Quat::from_euler(EulerRot::YXZ, a[1], a[0], a[2])
            * Quat::from_axis_angle(AXES[self.axis], degrees.to_radians());
        let (y,x,z) = q.to_euler(EulerRot::YXZ);
        Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
    }
}

struct FkOverlay {
    actor: usize,
    markers: Vec<FkMarker>,
    lines: Vec<(Pos2, Pos2)>,
    active: Option<(crate::rig::body_pose::Channel, usize, Guide)>,
    pelvis_basis: Option<Mat4>,
}
struct FkMarker {
    channel: crate::rig::body_pose::Channel,
    node: usize, point: Pos2, depth: f32, pivot: Vec3, directions: [Vec3;3], small: bool,
}
impl FkMarker {
    fn radius(&self, scale: f32) -> f32 {
        (if self.small { 3.5 } else { 5.75 }) * scale
    }
}

#[derive(Clone, Copy)]
struct Guide {
    origin: Pos2,
    matrix: Mat4,
    world: Vec3,
    radius: f32,
    rect: Rect,
    orthographic: bool,
    scale_directions: [Vec3; 3],
    ring_directions: [Vec3; 3],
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
                orthographic: view.projection.is_orthographic(),
                scale_directions: AXES,
                ring_directions: AXES,
            },
        )
    }

    fn axis(&self, i: usize) -> Option<Pos2> {
        self.axis_in(i, AXES)
    }

    fn axis_in(&self, i: usize, directions: [Vec3; 3]) -> Option<Pos2> {
        if let Some((end, _)) = project(self.matrix, self.rect, self.world + directions[i] * self.radius)
        {
            if (end - self.origin).length() >= 24.
                || self.orthographic && (end - self.origin).length() > 14.
            {
                return Some(end);
            }
        }
        if self.orthographic {
            return None;
        }
        // Keep a usable screen-space depth grip when the positive axis points nearly
        // at the eye. Place it away from the other visible axis shafts.
        let others: Vec<_> = (0..3)
            .filter(|&j| j != i)
            .filter_map(|j| {
                project(self.matrix, self.rect, self.world + directions[j] * self.radius)
                    .map(|(end, _)| end - self.origin)
            })
            .filter(|dir| dir.length_sq() > 13.0 * 13.0)
            .map(|dir| dir.normalized())
            .collect();
        let separation = |dir: Vec2| {
            others
                .iter()
                .map(|other| dir.dot(*other))
                .fold(-1.0, f32::max)
        };
        let dir = (0..12)
            .map(|n| {
                let (s, c) = (TAU * n as f32 / 12.).sin_cos();
                egui::vec2(c, s)
            })
            .min_by(|a, b| separation(*a).total_cmp(&separation(*b)))?;
        Some(self.origin + dir * 42.)
    }

    fn scale_endpoint(&self, i: usize) -> Option<Pos2> {
        Some(self.origin.lerp(self.axis_in(i, self.scale_directions)?, 0.76))
    }

    fn linear_pick(&self, pointer: Pos2, scale: bool) -> Option<(usize, Vec2)> {
        (0..3)
            .filter_map(|i| {
                let end = if scale {
                    self.scale_endpoint(i)?
                } else {
                    self.axis(i)?
                };
                let dir = (end - self.origin).normalized();
                let start = self.origin + dir * (PIVOT_GRIP + 3.);
                let d = segment_distance(pointer, start, end);
                // Prefer the nearest shaft; let the actual tip win near its label.
                let score = d - (1.0 - pointer.distance(end) / GRIP).max(0.) * 4.;
                (d <= GRIP).then_some((score, i, dir))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, dir)| (i, dir))
    }

    fn ring(&self, i: usize) -> Vec<(Pos2, Pos2)> {
        let u = self.ring_directions[(i + 1) % 3];
        let v = self.ring_directions[(i + 2) % 3];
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
            Mode::Move if pointer.distance(self.origin) <= PIVOT_GRIP => Some(Hit::MovePlane),
            Mode::Move => self.linear_pick(pointer, false).map(|(i, _)| Hit::Move(i)),
            Mode::Rotate => (0..3)
                .filter_map(|i| {
                    self.ring(i)
                        .into_iter()
                        .filter_map(|(a, b)| {
                            let d = segment_distance(pointer, a, b);
                            let tangent = (b - a).normalized();
                            (d <= 11. && (b - a).length() >= 1. && tangent.length_sq() > 0.)
                                .then_some((d, Hit::Rotate(i, tangent)))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, hit)| hit),
            Mode::Scale if pointer.distance(self.origin) <= 11. => Some(Hit::Scale),
            Mode::Scale => self
                .linear_pick(pointer, true)
                .map(|(i, dir)| Hit::ScaleGrip(i, dir)),
        }
    }
}

pub(super) fn project(matrix: Mat4, rect: Rect, world: Vec3) -> Option<(Pos2, f32)> {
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
    MovePlane,
    Rotate(usize, Vec2),
    Scale,
    ScaleGrip(usize, Vec2),
}

impl Hit {
    fn axis(self) -> usize {
        match self {
            Self::Move(i) | Self::Rotate(i, _) | Self::ScaleGrip(i, _) => i,
            Self::MovePlane | Self::Scale => 3,
        }
    }
}

struct Drag {
    index: usize,
    initial: Actor,
    hit: Hit,
    pointer: Pos2,
    move_start: Option<f32>,
    world_pivot: Vec3,
    moving_pivot: bool,
    guide: Guide,
    camera: OrbitCamera,
    view: ViewConfig,
    frame: u32,
    is_preview: bool,
    previous_draft: Option<(usize, u32, Pose)>,
    preview: Pose,
}

impl Drag {
    fn move_world_delta(&self, pointer: Pos2, settings: &EditorSettings) -> Option<Vec3> {
        let delta = pointer - self.pointer;
        if delta.length_sq() <= 1. {
            return Some(Vec3::ZERO);
        }
        let snap = settings.translation_snap.then_some(settings.translation_step);
        match self.hit {
            Hit::Move(i) => {
                let p = Editor::screen_ray(self.camera, self.view, self.guide.rect, pointer);
                let end = self.guide.axis(i)?;
                let projected = end - self.guide.origin;
                let fallback = delta.dot(projected.normalized()) * self.guide.radius
                    / projected.length().max(32.);
                let amount = self
                    .move_start
                    .and_then(|start| closest_axis(self.guide.world, AXES[i], p).map(|u| u - start))
                    .filter(|u| u.signum() == fallback.signum() && u.abs() <= fallback.abs() * 3.0)
                    .unwrap_or(fallback);
                if amount.abs() < 0.0001 {
                    return Some(Vec3::ZERO);
                }
                let mut out = Vec3::ZERO;
                let base = if self.moving_pivot { self.world_pivot[i] } else { self.initial.position[i] };
                out[i] = snapped(base + amount, snap, -100_000. ..=100_000.) - base;
                Some(out)
            }
            Hit::MovePlane => {
                let right = self.guide.matrix.row(0).truncate().normalize_or_zero();
                let up = self.guide.matrix.row(1).truncate().normalize_or_zero();
                let displacement = (right * delta.x - up * delta.y) * (self.guide.radius / HANDLE);
                let mut out = Vec3::ZERO;
                for i in 0..3 {
                    if displacement[i].abs() > 0.0001 {
                        let base = if self.moving_pivot { self.world_pivot[i] } else { self.initial.position[i] };
                        out[i] = snapped(base + displacement[i], snap, -100_000. ..=100_000.) - base;
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    fn calculate(&self, pointer: Pos2, settings: &EditorSettings) -> Option<Pose> {
        let delta = pointer - self.pointer;
        let mut a = self.initial.clone();
        // No motion means no change, including when the pose starts off grid.
        if delta.length_sq() > 1. {
            match self.hit {
                Hit::Move(_) | Hit::MovePlane => {
                    let move_delta = self.move_world_delta(pointer, settings)?;
                    for i in 0..3 {
                        a.position[i] = (a.position[i] + move_delta[i]).clamp(-100_000., 100_000.);
                    }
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
                        let delta_q = Quat::from_axis_angle(AXES[i], angle.to_radians());
                        let q = delta_q * before;
                        let (x, y, z) = q.to_euler(EulerRot::XYZ);
                        // Keep Euler angle representations nearest the starting pose.
                        let r = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
                        a.rotation = Vec3::from_array(std::array::from_fn(|j| {
                            (r[j] + ((a.rotation[j] - r[j]) / 360.).round() * 360.)
                                .clamp(-360_000., 360_000.)
                        }));
                        a.position = (self.world_pivot + delta_q * (self.initial.position - self.world_pivot))
                            .clamp(Vec3::splat(-100_000.), Vec3::splat(100_000.));
                    }
                }
                Hit::Scale => {
                    let factor = ((delta.x - delta.y) / HANDLE).clamp(-16., 16.).exp();
                    a.scale = snapped(a.scale * factor, settings.scale_snap.then_some(settings.scale_step), 0.001..=1000.);
                    let ratio = a.scale / self.initial.scale.max(0.0001);
                    a.position = (self.world_pivot + (self.initial.position - self.world_pivot) * ratio)
                        .clamp(Vec3::splat(-100_000.), Vec3::splat(100_000.));
                }
                Hit::ScaleGrip(axis, direction) => {
                    let travel = delta.dot(direction);
                    if travel.abs() > 1. {
                        let factor = (travel / HANDLE).clamp(-16., 16.).exp();
                        let value = snapped(a.effective_scale()[axis] * factor,
                            settings.scale_snap.then_some(settings.scale_step), 0.001..=1000.);
                        a.set_axis_scale(axis, value);
                    }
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
    fn surface_hit_excluding(&self, (eye, ray): (Vec3, Vec3), exclude: Option<usize>) -> Option<(usize, Vec3, Vec3)> {
        let mut best: Option<(usize, f32, Vec3)> = None;
        for (i, a) in self.project.actors.iter().enumerate() {
            if !a.visible || exclude == Some(i) {
                continue;
            }
            let world = self.actor_visual_transform(i, a);
            let inv = world.inverse();
            let origin = inv.transform_point3(eye);
            let direction = inv.transform_vector3(ray);
            let normal_mat = inv.transpose();
            for t in self.project.assets[a.asset].mesh.vertices.chunks_exact(3) {
                let p = [t[0], t[1], t[2]].map(|v| Vec3::from_array(v.position));
                let Some(dist) = triangle_hit(origin, direction, p) else { continue; };
                if best.is_some_and(|(_, d, _)| dist >= d) {
                    continue;
                }
                let local_n = (p[1] - p[0]).cross(p[2] - p[0]);
                let mut world_n = normal_mat.transform_vector3(local_n).normalize_or_zero();
                if world_n.dot(ray) > 0. {
                    world_n = -world_n;
                }
                if world_n.length_squared() < 0.001 {
                    world_n = Vec3::Y;
                }
                best = Some((i, dist, world_n));
            }
        }
        best.map(|(i, dist, n)| (i, eye + ray * dist, n))
    }

    pub(super) fn mesh_hit(&self, rect: Rect, point: Pos2) -> Option<(usize,Vec3)> {
        let (camera, config) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), config);
        let (eye, ray) = Self::screen_ray(camera, config, rect, point);
        let (i, pos, _) = self.surface_hit_excluding((eye, ray), None)?;
        project(matrix, rect, pos)?;
        Some((i, pos))
    }

    fn nearest_vertex_snap(&self, rect: Rect, pointer: Pos2, exclude: Option<usize>) -> Option<(Vec3, Pos2)> {
        let (camera, config) = self.displayed_view();
        let matrix = camera.matrix_for(rect.aspect_ratio(), config);
        let mut best: Option<(f32, f32, Vec3, Pos2)> = None;
        for (i, a) in self.project.actors.iter().enumerate() {
            if !a.visible || exclude == Some(i) {
                continue;
            }
            let verts = &self.project.assets[a.asset].mesh.vertices;
            if verts.is_empty() {
                continue;
            }
            let tf = self.actor_visual_transform(i, a);
            let stride = (verts.len() / 24_000).max(1);
            for v in verts.iter().step_by(stride) {
                let world = tf.transform_point3(Vec3::from_array(v.position));
                let Some((screen, depth)) = project(matrix, rect, world) else { continue; };
                let dist = screen.distance(pointer);
                if dist > 36. {
                    continue;
                }
                if best.is_none_or(|(bd, bdepth, _, _)| dist < bd - 0.5 || ((dist - bd).abs() <= 0.5 && depth < bdepth)) {
                    best = Some((dist, depth, world, screen));
                }
            }
        }
        best.map(|(_, _, world, screen)| (world, screen))
    }

    fn rotation_aligned_to_normal(normal: Vec3, current_rotation_deg: Vec3) -> Vec3 {
        let n = normal.normalize_or_zero();
        if n.length_squared() < 0.001 {
            return current_rotation_deg;
        }
        let r = current_rotation_deg.to_array().map(f32::to_radians);
        let cur = Quat::from_euler(EulerRot::XYZ, r[0], r[1], r[2]);
        let fwd = cur * -Vec3::Z;
        let fwd_tangent = (fwd - n * fwd.dot(n)).try_normalize()
            .or_else(|| (Vec3::X - n * n.x).try_normalize())
            .unwrap_or(Vec3::Z);
        let right = fwd_tangent.cross(n).normalize_or_zero();
        let aligned_fwd = n.cross(right).normalize_or_zero();
        let q = Quat::from_mat3(&Mat3::from_cols(right, n, -aligned_fwd));
        let (x, y, z) = q.to_euler(EulerRot::XYZ);
        Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
    }

    fn actor_world_min_y(&self, index: usize) -> f32 {
        let actor = &self.project.actors[index];
        let tf = self.actor_visual_transform(index, actor);
        let verts = &self.project.assets[actor.asset].mesh.vertices;
        if actor.scene.is_some() || verts.is_empty() {
            return actor.position.y;
        }
        let stride = (verts.len() / 8_000).max(1);
        verts.iter().step_by(stride)
            .map(|v| tf.transform_point3(Vec3::from_array(v.position)).y)
            .min_by(f32::total_cmp)
            .unwrap_or(actor.position.y)
    }

    pub(super) fn snap_selected_to_surface(&mut self) {
        let Some(index) = self.selected_actor else { return; };
        let Some(actor) = self.project.actors.get(index) else { return; };
        let start = self.actor_world_min_y(index);
        let origin = Vec3::new(actor.position.x, actor.position.y.max(start) + 0.05, actor.position.z);
        let Some((_, hit_pos, hit_normal)) = self.surface_hit_excluding((origin, -Vec3::Y), Some(index)) else {
            self.status = (false, "No surface below the selected actor".into());
            return;
        };
        let delta_y = hit_pos.y - start;
        let before = self.history_snapshot();
        let a = &mut self.project.actors[index];
        a.position.y = (a.position.y + delta_y).clamp(-100_000., 100_000.);
        if self.gizmo.surface_align_normal {
            a.rotation = Self::rotation_aligned_to_normal(hit_normal, a.rotation);
        }
        self.transport.playing = false;
        self.dirty = true;
        self.record_edit("Snap to Surface", before);
        self.status = (true, format!("Snapped {} to surface", self.project.actors[index].name));
    }

    pub(super) fn set_temp_pivot_at(&mut self, rect: Rect, point: Pos2) {
        let Some(index) = self.selected_actor else { return; };
        let Some((_, hit_world)) = self.mesh_hit(rect, point) else { return; };
        let inv = self.actor_visual_transform(index, &self.project.actors[index]).inverse();
        let local = inv.transform_point3(hit_world);
        if local.is_finite() {
            self.gizmo.temp_pivot = Some((index, local));
            self.status = (true, "Set temporary actor pivot (Reset or Bake in Details)".into());
        }
    }

    pub(super) fn reset_temp_pivot(&mut self) {
        self.gizmo.temp_pivot = None;
        self.gizmo.edit_pivot = false;
    }

    pub(super) fn can_bake_temp_pivot(&self, index: usize) -> bool {
        let Some((owner, local)) = self.gizmo.temp_pivot else { return false; };
        if owner != index || local.length_squared() < 1e-8 {
            return false;
        }
        let Some(actor) = self.project.actors.get(index) else { return false; };
        let Some(asset) = self.project.assets.get(actor.asset) else { return false; };
        actor.scene.is_none()
            && asset.builtin.is_none()
            && asset.mesh.rig.is_none()
            && !self.project.sequence.tracks.contains_key(&index)
            && !self.project.blueprint.affects_actor(index)
    }

    pub(super) fn bake_temp_pivot(&mut self, index: usize) {
        if !self.can_bake_temp_pivot(index) {
            return;
        }
        let Some((_, local)) = self.gizmo.temp_pivot else { return; };
        let before = self.history_snapshot();
        let result = (|| -> anyhow::Result<()> {
            use anyhow::Context;
            let actor = &self.project.actors[index];
            let world_pivot = actor.transform().transform_point3(local);
            anyhow::ensure!(world_pivot.is_finite() && world_pivot.abs().max_element() <= 100_000., "Baked pivot is out of bounds");
            let asset = &self.project.assets[actor.asset];
            let mut mesh = asset.mesh.clone();
            for v in &mut mesh.vertices {
                v.position = (Vec3::from_array(v.position) - local).to_array();
            }
            let dir = tempfile::tempdir()?;
            let stem = std::path::Path::new(&asset.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Mesh");
            let safe_stem: String = stem
                .chars()
                .take(64)
                .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
                .collect();
            let path = dir.path().join(format!("{safe_stem}_pivot.glb"));
            crate::model_export::write(&path, &mesh)?;
            if !self.import_file(path, false) {
                anyhow::bail!("{}", self.status.1);
            }
            let new_asset = self.selected_asset.context("Derived mesh was not selected")?;
            let a = &mut self.project.actors[index];
            a.asset = new_asset;
            a.position = world_pivot;
            self.selected_actor = Some(index);
            self.gizmo.temp_pivot = None;
            self.gizmo.edit_pivot = false;
            self.dirty = true;
            self.record_edit("Bake Pivot", before);
            Ok(())
        })();
        self.status = match result {
            Ok(()) => (true, "Baked pivot into a new mesh copy".into()),
            Err(e) => (false, format!("Could not bake pivot: {e:#}")),
        };
    }

    pub(super) fn pick_actor(&mut self, rect: Rect, point: Pos2) {
        if let Some((i, _)) = self.mesh_hit(rect,point) {
            self.select_actor_in_viewport(i);
        } else {
            self.clear_scene_selection();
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
        if !ctx.wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::End)) {
            self.snap_selected_to_surface();
        }
        for (mode, _, _, key) in Mode::TOOLS {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                self.gizmo.mode = mode;
            }
        }
    }

    fn gizmo_guide(&self, rect: Rect) -> Option<(usize, Actor, Guide)> {
        if self.window_ui.hide_viewport_ui || self.chrome.gizmo_hidden || self.selected_landscape_proxy().is_some() {
            return None;
        }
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
        let base_world = if self.gizmo.drag.is_some() {
            displayed.transform()
        } else {
            self.actor_visual_transform(i, &self.project.actors[i])
        };
        let world_pivot = self
            .gizmo
            .temp_pivot
            .filter(|(owner, _)| *owner == i)
            .map_or(base_world.w_axis.truncate(), |(_, local)| base_world.transform_point3(local));
        let mut guide = Guide::new(
            self.camera,
            self.free_view_config(),
            rect,
            world_pivot,
        )?;
        guide.radius *= self.chrome.gizmo_scale.unwrap_or(1.);
        let [rx, ry, rz] = displayed.rotation.to_array().map(f32::to_radians);
        let rotation = Quat::from_euler(EulerRot::XYZ, rx, ry, rz);
        guide.scale_directions = AXES.map(|axis| rotation * axis);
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
        if pressed || (!down && !released) {
            self.gizmo.consumed_primary = false;
        }
        self.gizmo.hovered = None;
        self.gizmo.snap_indicator = None;
        if let Some(mut drag) = self.gizmo.drag.take() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if self.selected_actor != Some(drag.index)
                || self.project.actors.get(drag.index).is_none()
                || (drag.is_preview
                    && (!self.show_sequencer || self.transport.frame() != drag.frame))
            {
                return;
            }
            if let Some(p) = pointer {
                let want_vertex = self.gizmo.vertex_snap || ui.input(|i| i.key_down(egui::Key::V));
                let mut handled_snap = false;
                if drag.moving_pivot {
                    if want_vertex {
                        if let Some((target, screen_pos)) = self.nearest_vertex_snap(rect, p, None) {
                            let new_world = match drag.hit {
                                Hit::Move(axis) => {
                                    let mut w = drag.world_pivot;
                                    w[axis] = target[axis];
                                    w
                                }
                                Hit::MovePlane => target,
                                _ => drag.world_pivot,
                            };
                            let local = drag.initial.transform().inverse().transform_point3(new_world);
                            if local.is_finite() {
                                self.gizmo.temp_pivot = Some((drag.index, local));
                                self.gizmo.snap_indicator = Some((screen_pos, "Vertex"));
                            }
                            handled_snap = true;
                        }
                    } else if matches!(drag.hit, Hit::MovePlane) && self.gizmo.surface_snap {
                        let ray = self.world_ray(rect, p);
                        if let Some((_, target, _)) = self.surface_hit_excluding(ray, None) {
                            let (camera, config) = self.displayed_view();
                            if let Some((screen_pos, _)) = project(camera.matrix_for(rect.aspect_ratio(), config), rect, target) {
                                self.gizmo.snap_indicator = Some((screen_pos, "Surface"));
                            }
                            let local = drag.initial.transform().inverse().transform_point3(target);
                            if local.is_finite() {
                                self.gizmo.temp_pivot = Some((drag.index, local));
                            }
                            handled_snap = true;
                        }
                    }
                    if !handled_snap {
                        if let Some(delta) = drag.move_world_delta(p, &self.settings) {
                            let local = drag.initial.transform().inverse().transform_point3(drag.world_pivot + delta);
                            if local.is_finite() {
                                self.gizmo.temp_pivot = Some((drag.index, local));
                            }
                        }
                    }
                } else {
                    if want_vertex && matches!(drag.hit, Hit::Move(_) | Hit::MovePlane) {
                        if let Some((target, screen_pos)) = self.nearest_vertex_snap(rect, p, Some(drag.index)) {
                            let mut pose = Pose::capture(&drag.initial);
                            match drag.hit {
                                Hit::Move(axis) => {
                                    pose.position[axis] += target[axis] - drag.world_pivot[axis];
                                }
                                Hit::MovePlane => {
                                    pose.position += target - drag.world_pivot;
                                }
                                _ => {}
                            }
                            pose.position = pose.position.clamp(Vec3::splat(-100_000.), Vec3::splat(100_000.));
                            drag.preview = pose;
                            self.gizmo.snap_indicator = Some((screen_pos, "Vertex"));
                            handled_snap = true;
                        }
                    } else if matches!(drag.hit, Hit::MovePlane) && self.gizmo.surface_snap {
                        let ray = self.world_ray(rect, p);
                        if let Some((_, target, normal)) = self.surface_hit_excluding(ray, Some(drag.index)) {
                            let mut pose = Pose::capture(&drag.initial);
                            pose.position = (pose.position + (target - drag.world_pivot))
                                .clamp(Vec3::splat(-100_000.), Vec3::splat(100_000.));
                            if self.gizmo.surface_align_normal {
                                pose.rotation = Self::rotation_aligned_to_normal(normal, drag.initial.rotation);
                            }
                            drag.preview = pose;
                            let (camera, config) = self.displayed_view();
                            if let Some((screen_pos, _)) = project(camera.matrix_for(rect.aspect_ratio(), config), rect, target) {
                                self.gizmo.snap_indicator = Some((screen_pos, "Surface"));
                            }
                            handled_snap = true;
                        }
                    }
                    if !handled_snap {
                        if let Some(pose) = drag.calculate(p, &self.settings) {
                            drag.preview = pose;
                        }
                    }
                    if drag.is_preview {
                        self.pose_draft = if drag.preview == Pose::capture(&drag.initial) {
                            drag.previous_draft
                        } else {
                            Some((drag.index, drag.frame, drag.preview))
                        };
                    }
                }
            }
            if !down {
                if !drag.moving_pivot && drag.preview != Pose::capture(&drag.initial) {
                    if drag.is_preview && self.auto_key_active() {
                        self.write_transform_key(drag.index, drag.preview);
                    } else if !drag.is_preview {
                        let before = self.history_snapshot();
                        drag.preview.apply(&mut self.project.actors[drag.index]);
                        self.record_edit("Transform Actor", before);
                        self.dirty = true;
                    }
                }
            } else {
                self.gizmo.drag = Some(drag);
            }
            return;
        }
        if self.gizmo.fk_drag.is_some() && self.update_fk_gizmo(ui, rect, res, drawer_rect) { return; }
        let prefer_fk = self.gizmo.fk_enabled && ui.input(|i| i.modifiers.shift);
        if (!prefer_fk || self.gizmo.ik_drag.is_some())
            && self.update_ik_gizmo(ui, rect, res, drawer_rect) { return; }
        if self.update_fk_gizmo(ui, rect, res, drawer_rect) { return; }
        if self.gizmo.consumed_primary
            || (!res.hovered() && !res.is_pointer_button_down_on())
            || self.show_import
            || self.model_export.is_some()
            || ui.input(|i| i.modifiers.alt || i.pointer.secondary_down())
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
                Hit::Move(i) => closest_axis(guide.world, AXES[i], self.world_ray(rect, pointer)),
                _ => None,
            };
            let moving_pivot = self.gizmo.edit_pivot && matches!(hit, Hit::Move(_) | Hit::MovePlane);
            self.gizmo.consumed_primary = true;
            self.transport.playing = false;
            self.gizmo.drag = Some(Drag {
                index,
                preview: Pose::capture(&initial),
                initial,
                hit,
                pointer,
                move_start,
                world_pivot: guide.world,
                moving_pivot,
                guide,
                camera: self.camera,
                view: self.free_view_config(),
                frame: self.transport.frame(),
                is_preview: !moving_pivot && (self.animated_pose(index).is_some() || self.auto_key_active()),
                previous_draft: self.pose_draft,
            });
        }
    }


    fn fk_pose_overlay(&self, rect: Rect) -> Option<FkOverlay> {
        use crate::rig::body_pose::Channel;
        if !self.gizmo.fk_enabled || self.window_ui.hide_viewport_ui || self.chrome.gizmo_hidden {
            return None;
        }
        let actor = self.selected_actor?;
        let item = self.project.actors.get(actor).filter(|item| item.visible)?;
        let rig = self.project.assets.get(item.asset)?.mesh.rig.as_ref()?;
        let world = self.widget_ui.actor_transform(actor, self.actor_visual_transform(actor, item));
        let frame = self.transport.frame();
        let camera = self.camera;
        let config = self.free_view_config();
        let eye = camera.ray_for(rect.aspect_ratio(), glam::Vec2::ZERO, config).0;
        let mut sample = self.project.character_pose_sample(actor, item, rig, frame as f32, self.project.sequence.fps, world, Some(eye));
        if let Some((joint, value)) = self.fk_draft(actor, frame) {
            sample.body_offsets[joint as usize] = value;
        }
        self.apply_ik_draft(actor, frame, world, &mut sample);
        let bones = rig.posed_joint_matrices(sample);
        let view_proj = camera.matrix_for(rect.aspect_ratio(), config);
        let mut markers = Vec::new();
        let mut lines = Vec::new();
        let mut marked = vec![false; bones.len()];
        for joint in &rig.body_pose.skeleton {
            let Some(role) = joint.role.as_deref() else { continue; };
            let Some(channel) = Channel::from_role(role).filter(|&c| rig.body_pose.supports(c)) else { continue; };
            let Some(bone) = bones.get(joint.node) else { continue; };
            let model = world * *bone;
            let pivot = model.w_axis.truncate();
            let Some((point, depth)) = project(view_proj, rect, pivot) else { continue; };
            if !rect.contains(point) { continue; }
            let upper = Vec3::new(model.x_axis.truncate().length(), model.y_axis.truncate().length(), model.z_axis.truncate().length());
            if !upper.is_finite() || upper.min_element() <= 1e-6 { continue; }
            let directions = [model.x_axis.truncate(), model.y_axis.truncate(), model.z_axis.truncate()]
                .map(|v| v.normalize_or_zero());
            let small = role.contains("Intermediate") || role.contains("Distal") ||
                role.contains("Proximal") || role.contains("Metacarpal") || role.contains("Toes");
            markers.push(FkMarker { channel, node: joint.node, point, depth, pivot, directions, small });
            marked[joint.node] = true;
        }
        for marker in &markers {
            let mut parent = rig.joint_parent(marker.node);
            while let Some(node) = parent {
                if marked.get(node).copied().unwrap_or(false) {
                    if let Some(p) = markers.iter().find(|p| p.node == node) {
                        lines.push((p.point, marker.point));
                    }
                    break;
                }
                parent = rig.joint_parent(node);
            }
        }
        let active = self.animation_workspace.joint
            .filter(|&(owner, _)| owner == actor)
            .and_then(|(_, node)| markers.iter().find(|m| m.node == node))
            .and_then(|marker| {
                let mut guide = Guide::new(camera, config, rect, marker.pivot)?;
                guide.radius *= (if marker.small { 0.54 } else { 0.78 }) * self.chrome.gizmo_scale.unwrap_or(1.);
                guide.ring_directions = marker.directions;
                Some((marker.channel, marker.node, guide))
            });
        let pelvis_basis = active.filter(|(c, _, _)| *c == Channel::HipsRotation)
            .and_then(|(_, node, _)| {
                let parent = rig.joint_parent(node).map_or(Mat4::IDENTITY, |index| bones[index]);
                rig.body_pose.pelvis_drag_basis(parent, world)
            });
        Some(FkOverlay { actor, markers, lines, active, pelvis_basis })
    }

    pub(super) fn fk_draft(&self, actor: usize, frame: u32) -> Option<(crate::rig::body_pose::Channel, Vec3)> {
        self.gizmo.fk_drag.as_ref().filter(|d| d.actor == actor && d.frame == frame
            && self.gizmo.fk_enabled && self.selected_actor == Some(actor)
            && self.project.actors.get(actor).is_some_and(|a| a.asset == d.asset))
            .map(|d| (d.channel, d.value))
    }

    fn pelvis_move_mode(&self, overlay: &FkOverlay) -> bool {
        overlay.pelvis_basis.is_some() && self.gizmo.mode == Mode::Move
    }

    fn update_fk_gizmo(&mut self, ui: &egui::Ui, rect: Rect, response: &egui::Response, drawer_rect: Option<Rect>) -> bool {
        if !self.gizmo.fk_enabled { self.gizmo.fk_drag = None; return false; }
        let frame = self.transport.frame();
        let (pointer, pressed, down, cancel, blocked) = ui.input(|i| (
            i.pointer.interact_pos(), i.pointer.button_pressed(egui::PointerButton::Primary), i.pointer.primary_down(),
            i.key_pressed(egui::Key::Escape), i.modifiers.alt || i.pointer.secondary_down(),
        ));
        self.gizmo.fk_hover = None;
        if let Some(mut drag) = self.gizmo.fk_drag.take() {
            self.gizmo.consumed_primary = true;
            let valid = self.selected_actor == Some(drag.actor) && frame == drag.frame
                && self.project.actors.get(drag.actor).is_some_and(|a| a.asset == drag.asset);
            if cancel || !valid { return true; }
            if let Some(point) = pointer {
                drag.value = drag.preview(point, &self.settings);
            }
            if down {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                self.gizmo.fk_drag = Some(drag);
            } else if drag.value != drag.start {
                self.edit_body_pose(drag.actor, drag.channel, drag.frame, Some(drag.value));
            }
            return true;
        }
        if cancel { self.animation_workspace.joint = None; return true; }
        if blocked || self.show_import || self.model_export.is_some() || self.preferences.is_some()
            || self.exit_prompt || self.project_prompt.is_some()
            || (!response.hovered() && !response.is_pointer_button_down_on()) {
            return true;
        }
        let Some(pointer) = pointer.filter(|p| rect.contains(*p) && !drawer_rect.is_some_and(|r|r.contains(*p))) else { return true; };
        let Some(overlay) = self.fk_pose_overlay(rect) else { return false; };
        let marker = overlay.markers.iter()
            .filter(|m| m.point.distance(pointer) <= m.radius(self.chrome.gizmo_scale.unwrap_or(1.)) + 2.)
            .min_by(|a,b| a.point.distance(pointer).total_cmp(&b.point.distance(pointer))
                .then(a.depth.total_cmp(&b.depth)));
        let pelvis_move = self.pelvis_move_mode(&overlay);
        let on_active_pelvis = pelvis_move && marker.is_some_and(|m|
            self.animation_workspace.joint == Some((overlay.actor, m.node)));
        if let Some(marker) = marker.filter(|_| !on_active_pelvis) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if pressed && response.is_pointer_button_down_on() {
                self.gizmo.consumed_primary = true;
                self.animation_workspace.joint = Some((overlay.actor, marker.node));
                self.animation_workspace.pose_controls = true;
                self.transport.pause();
            }
            return true;
        }
        if let Some((channel, _, guide)) = overlay.active {
            let hit = if pelvis_move {
                guide.hit(Mode::Move, pointer).map(|hit| (hit.axis(), Vec2::ZERO))
            } else {
                match guide.hit(Mode::Rotate, pointer) {
                    Some(Hit::Rotate(axis, tangent)) => Some((axis, tangent)),
                    _ => None,
                }
            };
            if let Some((axis, tangent)) = hit {
                self.gizmo.fk_hover = Some(axis);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                if pressed && response.is_pointer_button_down_on() {
                    let item = &self.project.actors[overlay.actor];
                    let translation = overlay.pelvis_basis.filter(|_| pelvis_move).map(|basis| PelvisTranslation {
                        basis, camera: self.camera, view: self.free_view_config(),
                    });
                    let channel = if translation.is_some() { crate::rig::body_pose::Channel::Pelvis } else { channel };
                    let start = crate::rig::body_pose::sample(&item.body_pose_keys, channel, frame as f32);
                    self.gizmo.consumed_primary = true;
                    self.transport.pause();
                    self.gizmo.fk_drag = Some(FkDrag { actor: overlay.actor, asset: item.asset,
                        frame, channel, axis, tangent, pointer, start, value: start, guide, translation });
                }
            }
        }
        true
    }

    pub(super) fn paint_fk_gizmo(&self, ui: &egui::Ui, rect: Rect) {
        let Some(overlay) = self.fk_pose_overlay(rect) else { return; };
        #[cfg(test)]
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("test-fk-marker-count"), overlay.markers.len()));
        let painter = ui.painter().with_clip_rect(rect);
        let pelvis_move = self.pelvis_move_mode(&overlay);
        for (a,b) in overlay.lines {
            painter.line_segment([a,b], Stroke::new(3_f32, C::from_black_alpha(190)));
            painter.line_segment([a,b], Stroke::new(1.4_f32, C::from_rgba_unmultiplied(117,214,225,180)));
        }
        let marker_scale = self.chrome.gizmo_scale.unwrap_or(1.);
        let hovered_joint = ui.input(|i| i.pointer.hover_pos())
            .filter(|p| rect.contains(*p))
            .filter(|_| self.gizmo.ik_hover.is_none() || ui.input(|i| i.modifiers.shift))
            .and_then(|p| overlay.markers.iter()
                .filter(|m| m.point.distance(p) <= m.radius(marker_scale) + 2.)
                .min_by(|a,b| a.point.distance(p).total_cmp(&b.point.distance(p))
                    .then(a.depth.total_cmp(&b.depth)))
                .map(|m| (m.node, m.point, m.channel.label())));
        for m in overlay.markers {
            let selected = self.animation_workspace.joint == Some((overlay.actor, m.node));
            let r = m.radius(marker_scale);
            painter.circle_filled(m.point,r+1.4,C::from_black_alpha(220));
            let color = if selected || hovered_joint.is_some_and(|(node, _, _)| node == m.node) {
                C::GOLD
            } else if m.channel == crate::rig::body_pose::Channel::HipsRotation {
                C::from_rgb(250, 124, 92)
            } else { C::from_rgb(150, 223, 115) };
            painter.circle_filled(m.point, r, color);
        }
        if let Some((_, point, label)) = hovered_joint {
            let galley = painter.layout_no_wrap(format!("{label}  /  FK"), egui::FontId::proportional(12.), C::WHITE);
            let at = point + egui::vec2(11., -10. - galley.size().y);
            painter.rect_filled(Rect::from_min_size(at, galley.size()).expand(3.), 3., C::from_black_alpha(205));
            painter.galley(at, galley, C::WHITE);
        }
        if let Some((channel, _, live_guide)) = overlay.active {
            let drag = self.gizmo.fk_drag.as_ref();
            let moving = drag.map_or(pelvis_move, |drag| drag.translation.is_some());
            let guide = if moving { live_guide } else { drag.map_or(live_guide, |drag| drag.guide) };
            let hot = drag.map(|d| d.axis).or(self.gizmo.fk_hover);
            if moving {
                for (i, label) in AXIS_LABELS.into_iter().enumerate() {
                    let Some(end) = guide.axis(i) else { continue; };
                    let color = if hot == Some(i) { C::GOLD } else { COLORS[i] };
                    painter.line_segment([guide.origin, end], Stroke::new(6_f32, C::BLACK));
                    painter.arrow(guide.origin, end - guide.origin, Stroke::new(3_f32, color));
                    painter.text(end + (end - guide.origin).normalized() * 12., egui::Align2::CENTER_CENTER,
                        label, egui::FontId::proportional(11.), color);
                }
                painter.circle_stroke(guide.origin, 7., Stroke::new(2_f32, if hot == Some(3) { C::GOLD } else { C::WHITE }));
                painter.text(guide.origin + egui::vec2(10., -60.), egui::Align2::LEFT_BOTTOM,
                    "Pelvis Move (W)  /  Rotate (E)", egui::FontId::proportional(13.), C::WHITE);
                return;
            }
            for i in 0..3 {
                let color = if hot == Some(i) { C::GOLD } else { FK_COLORS[i] };
                for (a,b) in guide.ring(i) {
                    painter.line_segment([a,b],Stroke::new(4_f32,C::from_black_alpha(210)));
                    painter.line_segment([a,b],Stroke::new(2_f32,color));
                }
            }
            let label = drag.map_or_else(|| format!("{}  ·  local XYZ",channel.label()), |d| {
                format!("{}  ·  {:.1}° / {:.1}° / {:.1}°",channel.label(),d.value.x,d.value.y,d.value.z)
            });
            painter.text(guide.origin + egui::vec2(10., -80.), egui::Align2::LEFT_BOTTOM, label,
                egui::FontId::proportional(13.), C::WHITE);
        }
    }

    pub(super) fn has_ik_draft(&self, actor: usize, frame: u32) -> bool {
        self.gizmo.ik_drag.as_ref().is_some_and(|d| d.actor == actor && d.frame == frame
            && self.selected_actor == Some(actor) && !self.gizmo.ik_hidden
            && self.project.actors.get(actor).is_some_and(|a| a.asset == d.asset))
    }

    pub(super) fn apply_ik_draft(&self, actor: usize, frame: u32, world: Mat4, sample: &mut crate::rig::Sample) {
        if !self.has_ik_draft(actor, frame) { return; }
        let drag = self.gizmo.ik_drag.as_ref().unwrap();
        let i = drag.handle.slot();
        let value = if drag.handle.hand() { drag.value } else { world.inverse().transform_point3(drag.value) };
        if !crate::pose_ik::valid_target(value) { return; }
        match drag.handle {
            IkHandle::HandTarget(0) => sample.left_hand = Some(value),
            IkHandle::HandTarget(_) => sample.right_hand = Some(value),
            IkHandle::HandPole(0) => sample.left_hand_pole = Some(value),
            IkHandle::HandPole(_) => sample.right_hand_pole = Some(value),
            IkHandle::FootTarget(_) => {
                let old = sample.foot_targets[i].unwrap_or(crate::pose_ik::FootContact {
                    position: value, rotation: None, toe_local: None, weight: 1.,
                });
                sample.foot_targets[i] = Some(crate::pose_ik::FootContact { position: value, weight: 1., ..old });
            }
            IkHandle::FootPole(_) => sample.foot_poles[i] = Some(value),
        }
    }

    /// Foot controls are world-space anchors. Hands follow the actor.
    fn ik_handles(&self) -> Vec<(IkHandle, Vec3)> {
        if self.window_ui.hide_viewport_ui || self.chrome.gizmo_hidden || self.gizmo.ik_hidden {
            return Vec::new();
        }
        let Some(i) = self.selected_actor else { return Vec::new(); };
        let Some(actor) = self.project.actors.get(i).filter(|a| a.visible) else { return Vec::new(); };
        let Some(rig) = self.project.assets.get(actor.asset).and_then(|asset| asset.mesh.rig.as_ref()) else { return Vec::new(); };
        let world = self.widget_ui.actor_transform(i, self.actor_visual_transform(i, actor));
        let frame = self.transport.frame();
        let mut sample = self.project.character_pose_sample(i, actor, rig, frame as f32, self.project.sequence.fps, world, None);
        self.apply_ik_draft(i, frame, world, &mut sample);
        if let Some((channel, value)) = self.fk_draft(i, frame) {
            sample.body_offsets[channel as usize] = value;
        }
        let g = rig.posed_joint_matrices(sample);
        let inferred_pole = |chain: [usize; 3], fallback: Vec3| -> Option<Vec3> {
            let [a,b,c] = chain.map(|n| g[n].w_axis.truncate());
            let axis = (c-a).try_normalize()?;
            let offset = b-a-axis*(b-a).dot(axis);
            let alternative = (fallback-axis*fallback.dot(axis)).try_normalize().unwrap_or(Vec3::Y);
            Some(b + offset.try_normalize().filter(|_|offset.length_squared()>0.0001).unwrap_or(alternative)
                * (b.distance(a) + c.distance(b)).clamp(0.2, 2.) * 0.55)
        };
        let mut handles = Vec::new();
        for foot in crate::pose_ik::Foot::ALL {
            let slot=foot.slot();
            let Some(chain)=rig.ik_chain(false, slot) else { continue; };
            let target=actor.foot_target_keys.get(&foot)
                .and_then(|keys| crate::pose_ik::sample_hand(keys,frame as f32))
                .or_else(|| sample.foot_targets[slot].map(|c| world.transform_point3(c.position)))
                .unwrap_or_else(|| world.transform_point3(g[chain[2]].w_axis.truncate()));
            handles.push((IkHandle::FootTarget(slot),target));
            let pole=actor.foot_pole_keys.get(&foot)
                .and_then(|keys| crate::pose_ik::sample_hand(keys,frame as f32))
                .or_else(|| inferred_pole(chain,Vec3::Z).map(|p| world.transform_point3(p)));
            if let Some(pole)=pole { handles.push((IkHandle::FootPole(slot),pole)); }
        }
        for slot in 0..2 {
            let Some(chain)=rig.ik_chain(true, slot) else { continue; };
            let (target,pole) = if slot==0 { (sample.left_hand,sample.left_hand_pole) }
                else { (sample.right_hand,sample.right_hand_pole) };
            let target=target.unwrap_or_else(||g[chain[2]].w_axis.truncate());
            handles.push((IkHandle::HandTarget(slot),world.transform_point3(target)));
            if let Some(pole)=pole.or_else(||inferred_pole(chain,Vec3::new(if slot==0 {1.} else {-1.},-0.25,-1.))) {
                handles.push((IkHandle::HandPole(slot),world.transform_point3(pole)));
            }
        }
        handles
    }

    /// Keep the drag transient so an undo restores the preceding timeline key in one step.
    fn update_ik_gizmo(&mut self, ui: &egui::Ui, rect: Rect, res: &egui::Response, drawer_rect: Option<Rect>) -> bool {
        use egui::PointerButton::Primary;
        let (pointer, pressed, down, cancel, blocked) = ui.input(|i| (
            i.pointer.interact_pos(), i.pointer.button_pressed(Primary), i.pointer.button_down(Primary),
            i.key_pressed(egui::Key::Escape), i.modifiers.alt || i.pointer.secondary_down()
        ));
        if let Some(mut drag) = self.gizmo.ik_drag.take() {
            self.gizmo.consumed_primary = true;
            let valid = !self.gizmo.ik_hidden && self.selected_actor == Some(drag.actor)
                && self.transport.frame() == drag.frame
                && self.project.actors.get(drag.actor).is_some_and(|a| a.asset == drag.asset);
            if cancel || !valid { return true; }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if let Some(pointer) = pointer {
                let (eye, ray) = Self::screen_ray(drag.camera, drag.view, drag.rect, pointer);
                let denominator = drag.normal.dot(ray);
                if denominator.abs() > 1e-6 {
                    let distance = drag.normal.dot(drag.plane-eye)/denominator;
                    let p = drag.inverse.transform_point3(eye+ray*distance);
                    if distance>0. && crate::pose_ik::valid_target(p) && p.distance_squared(drag.start)>1e-10 {
                        drag.value=p;
                    } else if distance>0. && p.distance_squared(drag.start)<=1e-10 {
                        drag.value=drag.start;
                    }
                }
            }
            if down { self.gizmo.ik_drag=Some(drag); }
            else if drag.value != drag.start {
                match drag.handle {
                    IkHandle::FootTarget(_) | IkHandle::FootPole(_) => {
                        self.edit_foot_ik_target(drag.actor,crate::pose_ik::Foot::ALL[drag.handle.slot()],
                            drag.frame,Some(drag.value),false,drag.handle.pole());
                    }
                    IkHandle::HandPole(_) => { self.edit_hand_pole(drag.actor,drag.frame,Some(drag.value),drag.handle.slot()==1); }
                    IkHandle::HandTarget(_) => { self.edit_hand_target(drag.actor,drag.frame,Some(drag.value),false,drag.handle.slot()==1); }
                }
            }
            return true;
        }
        if blocked || self.show_import || self.model_export.is_some() || self.preferences.is_some()
            || self.exit_prompt || self.project_prompt.is_some() { return false; }
        let matrix = self.camera.matrix_for(rect.aspect_ratio(), self.free_view_config());
        let nearest = |handles: Vec<(IkHandle, Vec3)>, pointer: Pos2| {
            handles
                .into_iter()
                .filter_map(|(handle, world)| {
                    let (screen, _) = project(matrix, rect, world)?;
                    let distance = screen.distance(pointer);
                    (distance <= 11.).then_some((distance, handle, world))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        self.gizmo.ik_hover = None;
        let Some(pointer) = pointer.filter(|p| rect.contains(*p) && !drawer_rect.is_some_and(|r|r.contains(*p))) else {
            return false;
        };
        let Some((_, handle, world)) = nearest(self.ik_handles(), pointer) else {
            return false;
        };
        self.gizmo.ik_hover = Some(handle);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        if !pressed || !res.is_pointer_button_down_on() {
            return false;
        }
        let (_, ray) = self.world_ray(rect, pointer);
        let normal = ray.normalize_or_zero();
        let Some(index) = self.selected_actor else {
            return false;
        };
        if normal.length_squared() < 1e-6 {
            return false;
        }
        let item=&self.project.actors[index];
        let actor_world=self.widget_ui.actor_transform(index,self.actor_visual_transform(index,item));
        let inverse=if handle.hand() { actor_world.inverse() } else { Mat4::IDENTITY };
        let value=inverse.transform_point3(world);
        if !crate::pose_ik::valid_target(value) { return false; }
        let asset=item.asset;
        self.gizmo.consumed_primary = true;
        self.transport.pause();
        self.gizmo.ik_drag = Some(IkDrag {
            actor: index,
            handle,
            asset,
            start: value,
            value,
            plane: world,
            normal,
            inverse,
            camera: self.camera,
            view: self.free_view_config(),
            rect,
            frame: self.transport.frame(),
        });
        true
    }

    pub(super) fn paint_ik_gizmo(&self, ui: &egui::Ui, rect: Rect) {
        if self.gizmo.ik_hidden { return; }
        let matrix = self.camera.matrix_for(rect.aspect_ratio(), self.free_view_config());
        let painter = ui.painter().with_clip_rect(rect);
        for (handle, world) in self.ik_handles() {
            let world = match &self.gizmo.ik_drag {
                Some(drag) if drag.handle == handle && self.has_ik_draft(drag.actor,drag.frame) =>
                    drag.inverse.inverse().transform_point3(drag.value),
                _ => world,
            };
            let Some((pos, _)) = project(matrix, rect, world) else {
                continue;
            };
            let hot = self.gizmo.ik_hover == Some(handle)
                || self.gizmo.ik_drag.as_ref().is_some_and(|drag| drag.handle == handle);
            let color = if hot {
                C::from_rgb(255, 220, 92)
            } else if handle.pole() {
                C::from_rgb(81, 194, 230)
            } else if self.gizmo.fk_enabled {
                C::from_rgb(89, 135, 255)
            } else {
                C::from_rgb(112, 210, 75)
            };
            if handle.pole() {
                let diamond = |radius: f32| {
                    vec![
                        pos + egui::vec2(0., -radius),
                        pos + egui::vec2(radius, 0.),
                        pos + egui::vec2(0., radius),
                        pos + egui::vec2(-radius, 0.),
                    ]
                };
                painter.add(egui::Shape::convex_polygon(diamond(8.), C::BLACK, Stroke::NONE));
                painter.add(egui::Shape::convex_polygon(
                    diamond(6.),
                    color,
                    Stroke::new(1., C::BLACK),
                ));
            } else {
                painter.circle_filled(pos, 7., C::BLACK);
                painter.circle_stroke(pos, 6., Stroke::new(2., color));
                painter.circle_filled(pos, 2., color);
            }
            if hot {
                painter.text(
                    pos + egui::vec2(12., -10.),
                    egui::Align2::LEFT_BOTTOM,
                    handle.label(),
                    egui::FontId::proportional(12.),
                    C::WHITE,
                );
            }
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new(("test-ik-handle", handle.key())), pos)
            });
        }
    }

    pub(super) fn paint_gizmo(&self, ui: &egui::Ui, rect: Rect) {
        if self.gizmo.fk_enabled && self.selected_actor.and_then(|i| self.project.actors.get(i))
            .and_then(|a| self.project.assets.get(a.asset)).is_some_and(|a| a.mesh.rig.is_some()) { return; }
        let Some((index, _, g)) = self.gizmo_guide(rect) else {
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
                for (i, label) in AXIS_LABELS.into_iter().enumerate() {
                    let Some(end) = g.axis(i) else {
                        continue;
                    };
                    let d = (end - g.origin).normalized();
                    let n = egui::vec2(-d.y, d.x);
                    painter.line_segment([g.origin, end], Stroke::new(6_f32, C::BLACK));
                    painter.line_segment([g.origin, end], Stroke::new(3_f32, color(i)));
                    painter.add(egui::Shape::convex_polygon(
                        vec![end + d * 2., end - d * 13. + n * 6., end - d * 13. - n * 6.],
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
                painter.circle_filled(g.origin, 7., C::BLACK);
                painter.circle_stroke(g.origin, 5.5, Stroke::new(2_f32, color(3)));
                painter.circle_filled(g.origin, 2.0, color(3));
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
                    if let Some(end) = g.scale_endpoint(i) {
                        painter.line_segment([g.origin, end], Stroke::new(3_f32, color(i)));
                        painter.rect_filled(
                            Rect::from_center_size(end, Vec2::splat(10.)),
                            1.,
                            color(i),
                        );
                        if hot == Some(i) {
                            painter.text(end + Vec2::new(0., -12.), egui::Align2::CENTER_BOTTOM,
                                format!("Scale {}", AXIS_LABELS[i]), egui::FontId::proportional(12.), TEXT);
                        }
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
        let custom_pivot = self.gizmo.edit_pivot
            || self.gizmo.temp_pivot.is_some_and(|(owner, off)| owner == index && off.length_squared() > 1e-8);
        if custom_pivot && self.gizmo.mode != Mode::Select {
            let p = g.origin;
            let pivot_color = C::from_rgb(255, 190, 64);
            let diamond = vec![
                p + egui::vec2(0., -8.),
                p + egui::vec2(8., 0.),
                p + egui::vec2(0., 8.),
                p + egui::vec2(-8., 0.),
            ];
            painter.add(egui::Shape::convex_polygon(diamond, pivot_color, Stroke::new(1.5_f32, C::BLACK)));
            painter.text(
                p + egui::vec2(12., -12.),
                egui::Align2::LEFT_BOTTOM,
                if self.gizmo.edit_pivot { "Edit Pivot" } else { "Pivot" },
                egui::FontId::proportional(11.),
                pivot_color,
            );
        }
        if let Some((pos, label)) = self.gizmo.snap_indicator {
            let snap_color = C::from_rgb(38, 175, 233);
            painter.circle_stroke(pos, 8., Stroke::new(2.5_f32, C::BLACK));
            painter.circle_stroke(pos, 8., Stroke::new(1.5_f32, snap_color));
            painter.line_segment([pos - egui::vec2(11., 0.), pos + egui::vec2(11., 0.)], Stroke::new(1.2_f32, snap_color));
            painter.line_segment([pos - egui::vec2(0., 11.), pos + egui::vec2(0., 11.)], Stroke::new(1.2_f32, snap_color));
            painter.text(
                pos + egui::vec2(12., 10.),
                egui::Align2::LEFT_TOP,
                label,
                egui::FontId::proportional(11.),
                snap_color,
            );
        }
    }
}

// Retain world-length parameterization after transforming the normalized ray
// into an actor's local mesh space; do not normalize its transformed direction.
pub(super) fn triangle_hit(origin: Vec3, direction: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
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
    fn perspective_depth_grip_and_pivot_remain_selectable_head_on() {
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            distance: 10.,
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        let view = ViewConfig::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000., 600.));
        let guide = Guide::new(camera, view, rect, Vec3::ZERO).unwrap();
        let tip = guide.axis(2).unwrap();
        let direction = (tip - guide.origin).normalized();
        assert!(tip.distance(guide.origin) >= 24.);
        assert!(matches!(
            guide.hit(Mode::Move, tip + direction * 10.),
            Some(Hit::Move(2))
        ));
        assert!(matches!(
            guide.hit(Mode::Move, guide.origin),
            Some(Hit::MovePlane)
        ));
        let scale_tip = guide.scale_endpoint(2).unwrap();
        assert!(matches!(
            guide.hit(Mode::Scale, scale_tip),
            Some(Hit::ScaleGrip(2, _))
        ));
        let top = ViewConfig {
            projection: Projection::Top,
            ..view
        };
        let top_guide = Guide::new(camera, top, rect, Vec3::ZERO).unwrap();
        assert!(
            top_guide.axis(1).is_none(),
            "Orthographic view hides its normal axis"
        );
        assert_eq!(AXIS_LABELS, ["X", "Z", "Y"]);
    }


    #[test]
    #[ignore = "requires native graphics and R3D_RIG_TEST_VRM"]
    fn fk_gizmo_picks_a_real_joint_and_keys_rotation_once() -> anyhow::Result<()> {
        use anyhow::Context;
        use crate::rig::body_pose::Channel;
        let path = std::env::var_os("R3D_RIG_TEST_VRM").context("VRM fixture")?;
        let dir = tempfile::tempdir()?;
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut project = Project::open(dir.path())?;
        let asset = project.import(std::path::Path::new(&path))?;
        let actor = project.place(asset)?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        app.selected_actor = Some(actor);
        app.drawer_open = false;
        app.gizmo.fk_enabled = true;
        app.settings.rotation_snap = false;
        app.frame_selected();
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput { screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO, egui::vec2(1470., 900.))), events, ..Default::default() }, |ctx| app.draw(ctx));
        };
        let btn = |pos, pressed| vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }];
        for _ in 0..3 { draw(&mut app, vec![]); }
        let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect"))).context("viewport")?;
        let overlay = app.fk_pose_overlay(rect).context("overlay")?;
        assert!(overlay.markers.len() >= 49);
        let marker = overlay.markers.iter().find(|m| m.channel == Channel::Head).context("head marker")?;
        let joint = marker.node;
        draw(&mut app, btn(marker.point, true));
        draw(&mut app, btn(marker.point, false));
        assert_eq!(app.animation_workspace.joint, Some((actor,joint)));
        let overlay = app.fk_pose_overlay(rect).context("overlay")?;
        let (_, _, guide) = overlay.active.context("rotation rings")?;
        let (point, tangent) = (0..3).flat_map(|i| guide.ring(i)).find_map(|(a,b)| {
            let p = a.lerp(b,0.5);
            (rect.shrink(10.).contains(p) && overlay.markers.iter().all(|m|m.point.distance(p)>12.))
                .then(|| guide.hit(Mode::Rotate,p)).flatten().and_then(|hit| match hit {
                    Hit::Rotate(_, t) => Some((p,t)), _ => None,
                })
        }).context("ring hit")?;
        let start_cam = app.camera;
        draw(&mut app, btn(point,true));
        assert!(app.gizmo.fk_drag.is_some(), "rotation handle captured");
        let end = point + tangent * 36.;
        draw(&mut app, vec![egui::Event::PointerMoved(end)]);
        assert!(app.fk_draft(actor,0).is_some_and(|(_,v)| v.length() > 2.));
        assert!(app.project.actors[actor].body_pose_keys.is_empty(), "drag is only a preview");
        let posed = app.posed_meshes.get(&actor).context("live skinned preview")?;
        assert!(posed.sample.body_offsets[Channel::Head as usize].length() > 2.);
        draw(&mut app, btn(end,false));
        let angles = app.project.actors[actor].body_pose_keys[&Channel::Head][&0];
        assert!(angles.length() > 2.);
        assert_eq!(app.camera,start_cam);
        assert!(app.save());
        let reopened = Project::open_existing(dir.path())?;
        assert_eq!(reopened.actors[actor].body_pose_keys[&Channel::Head][&0],angles);
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert!(app.project.actors[actor].body_pose_keys.is_empty(), "one undo removes the entire gesture");
        Ok(())
    }

    #[test]
    #[ignore = "requires native graphics and R3D_RIG_TEST_VRM"]
    fn pelvis_drag_moves_skin_with_pinned_feet_without_moving_actor() -> anyhow::Result<()> {
        use anyhow::Context;
        use crate::pose_ik::{Foot, FootKey};
        use crate::rig::body_pose::Channel;
        let path = std::env::var_os("R3D_RIG_TEST_VRM").context("VRM fixture")?;
        let dir = tempfile::tempdir()?;
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut project = Project::open(dir.path())?;
        let asset = project.import(std::path::Path::new(&path))?;
        let actor = project.place(asset)?;
        project.actors[actor].position = Vec3::new(0.7, 0.1, -0.42);
        project.actors[actor].rotation.y = 23.;
        let rig = project.assets[asset].mesh.rig.clone().context("rig")?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        app.selected_actor = Some(actor);
        app.drawer_open = false;
        app.gizmo.fk_enabled = true;
        app.gizmo.mode = Mode::Move;
        app.settings.translation_snap = false;
        app.frame_selected();
        let world = app.actor_visual_transform(actor, &app.project.actors[actor]);
        let sample = app.project.actors[actor].evaluated_rig_sample(&rig, 0., app.project.sequence.fps, || world);
        let mut anchors = [Mat4::IDENTITY; 2];
        for foot in Foot::ALL {
            let pose = world * rig.foot_transform(sample, foot).context("mapped foot")?;
            anchors[foot.slot()] = pose;
            let rotation = crate::rig::similarity_rotation(pose).context("foot orientation")?;
            assert!(app.edit_foot_plant(actor, foot, 0, Some(FootKey::Oriented {
                position: pose.w_axis.truncate(), rotation,
            })));
        }
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let draw = |app: &mut Editor, events| {
            let output = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1470., 900.))),
                events, ..Default::default()
            }, |ctx| app.draw(ctx));
            textures.borrow_mut().append(output.textures_delta);
            output.shapes
        };
        let btn = |pos, pressed| vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE,
        }];
        for _ in 0..3 { draw(&mut app, vec![]); }
        let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect"))).context("viewport")?;
        let overlay = app.fk_pose_overlay(rect).context("overlay")?;
        let marker = overlay.markers.iter().find(|m| m.channel == Channel::HipsRotation).context("hips marker")?;
        let (joint, origin) = (marker.node, marker.point);
        let start_hip = (world * rig.posed_joint_matrices(sample)[joint]).w_axis.truncate();
        draw(&mut app, btn(origin, true));
        draw(&mut app, btn(origin, false));
        assert_eq!(app.animation_workspace.joint, Some((actor, joint)));
        let overlay = app.fk_pose_overlay(rect).context("overlay")?;
        assert!(app.pelvis_move_mode(&overlay));
        let (_, _, guide) = overlay.active.context("pelvis guide")?;
        let end = guide.axis(1).context("vertical handle")?;
        let handles = app.ik_handles();
        let p = (65..=100).rev().map(|u| guide.origin.lerp(end, u as f32 / 100.))
            .find(|&p| matches!(guide.hit(Mode::Move, p), Some(Hit::Move(1)))
                && overlay.markers.iter().all(|m| m.point.distance(p) > 8.)
                && handles.iter().all(|(_, w)| project_point_clear(guide, *w, p)))
            .context("unobstructed vertical handle")?;
        let target = p - (end - guide.origin).normalized() * 20.;
        draw(&mut app, btn(p,true));
        assert!(app.gizmo.fk_drag.as_ref().is_some_and(|d| d.channel == Channel::Pelvis && d.axis == 1));
        let shapes = draw(&mut app, vec![egui::Event::PointerMoved(target)]);
        if let Some(file) = std::env::var_os("R3D_PELVIS_CAPTURE") {
            super::super::tests::snapshot(&state, &ctx, shapes, textures.take(), [1470, 900], file)?;
        }
        assert!(app.project.actors[actor].body_pose_keys.is_empty());
        let live = app.posed_meshes.get(&actor).context("live skin")?.sample;
        let moved_hip = (world * rig.posed_joint_matrices(live)[joint]).w_axis.truncate() - start_hip;
        assert!(moved_hip.y < -0.02 && Vec3::new(moved_hip.x, 0., moved_hip.z).length() < 1e-4, "{moved_hip:?}");
        for foot in Foot::ALL {
            let pose = world * rig.foot_transform(live, foot).context("live foot")?;
            let anchor = anchors[foot.slot()];
            assert!(pose.w_axis.distance(anchor.w_axis) < 0.002, "{foot:?} slid");
            let angle = crate::rig::similarity_rotation(pose).context("live foot rotation")?
                .dot(crate::rig::similarity_rotation(anchor).unwrap()).abs();
            assert!(angle > 0.999, "{foot:?} tilted");
        }
        draw(&mut app, btn(target,false));
        let pelvis = app.project.actors[actor].body_pose_keys[&Channel::Pelvis][&0];
        assert_eq!(pelvis, live.body_offsets[Channel::Pelvis as usize]);
        assert_eq!(app.actor_visual_transform(actor, &app.project.actors[actor]), world);
        assert!(app.save());
        let reopened = Project::open_existing(dir.path())?;
        assert_eq!(reopened.actors[actor].body_pose_keys[&Channel::Pelvis][&0], pelvis);
        assert_eq!(reopened.actors[actor].foot_keys, app.project.actors[actor].foot_keys);
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert!(app.project.actors[actor].body_pose_keys.is_empty());
        assert_eq!(app.project.actors[actor].foot_keys.len(), 2);
        Ok(())
    }

    fn project_point_clear(guide: Guide, world: Vec3, pointer: Pos2) -> bool {
        project(guide.matrix, guide.rect, world).is_none_or(|(pos, _)| pos.distance(pointer) > 11.)
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn ik_handles_drag_foot_target_and_pole() -> anyhow::Result<()> {
        use crate::pose_ik::Foot;
        let dir = tempfile::tempdir()?;
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let mut project = Project::open(dir.path())?;
        let file = dir.path().join("leg.vrm");
        crate::rig::test_foot_avatar(&file)?;
        let asset = project.import(&file)?;
        let actor = project.place(asset)?;
        let hand_file = dir.path().join("hand.vrm");
        crate::rig::test_hand_avatar(&hand_file)?;
        let hand_asset = project.import(&hand_file)?;
        let hand_actor = project.place(hand_asset)?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        app.selected_actor = Some(actor);
        app.drawer_open = false;
        app.frame_selected();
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
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect"))).unwrap();
        let handle_id = |pole: bool| egui::Id::new(("test-ik-handle", (0usize, pole, false)));
        let target = ctx.data(|d| d.get_temp::<Pos2>(handle_id(false))).expect("ankle handle");
        assert!(rect.contains(target));
        assert!(app.ik_handles().iter().any(|(h,_)| *h==IkHandle::FootPole(0)));
        let camera = app.camera;
        let end = target + egui::vec2(36., -18.);
        frame(&mut app, button(target, true));
        assert!(app.gizmo_active());
        frame(&mut app, move_mouse(end));
        assert!(app.project.actors[actor].foot_target_keys.is_empty(), "IK drag must not key until release");
        let live = app.posed_meshes.get(&actor).expect("IK preview rendered before release");
        let draft = app.gizmo.ik_drag.as_ref().expect("captured IK drag");
        let world = app.actor_visual_transform(actor,&app.project.actors[actor]);
        assert!(live.sample.foot_targets[0].unwrap().position.distance(world.inverse().transform_point3(draft.value)) < 1e-5);
        frame(&mut app, button(end, false));
        assert_eq!(app.camera, camera, "IK drag must not move the camera");
        let keys = app.project.actors[actor].foot_target_keys.get(&Foot::Left).expect("target key");
        assert!(keys.contains_key(&0));
        let keyed = keys[&0];
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert!(app.project.actors[actor]
            .foot_target_keys
            .get(&Foot::Left)
            .is_none_or(|keys| !keys.contains_key(&0)));

        // A default bend handle is visible without authoring any pole keys.
        assert!(ctx.data(|d| d.get_temp::<Pos2>(handle_id(true))).is_some());
        assert!(app.edit_foot_ik_target(actor, Foot::Left, 0, Some(Vec3::new(0., 1., 1.)), false, true));
        frame(&mut app, vec![]);
        let pole = ctx.data(|d| d.get_temp::<Pos2>(handle_id(true))).expect("pole handle");
        let end = pole + egui::vec2(-24., 14.);
        frame(&mut app, button(pole, true));
        frame(&mut app, move_mouse(end));
        frame(&mut app, button(end, false));
        let moved_pole = app.project.actors[actor].foot_pole_keys[&Foot::Left][&0];
        assert_ne!(moved_pole, Vec3::new(0., 1., 1.));
        assert_ne!(moved_pole, keyed, "pole drag writes the pole track only");

        // Hand handles use the same pick/drag path on an arm rig.
        app.selected_actor = Some(hand_actor);
        for _ in 0..2 {
            frame(&mut app, vec![]);
        }
        let hand_id = egui::Id::new(("test-ik-handle", (0usize, false, true)));
        let hand = ctx.data(|d| d.get_temp::<Pos2>(hand_id)).expect("hand handle");
        let item = &app.project.actors[hand_actor];
        let rig = app.project.assets[item.asset].mesh.rig.clone().unwrap();
        let wrist = rig.ik_chain(true, 0).unwrap()[2];
        let body = item.evaluated_rig_sample(&rig,0.,app.project.sequence.fps,||Mat4::IDENTITY);
        let rest = rig.posed_joint_matrices(body)[wrist].w_axis.truncate();
        let end = hand + egui::vec2(-16., 21.);
        frame(&mut app, button(hand, true));
        frame(&mut app, move_mouse(end));
        assert!(app.project.actors[hand_actor].left_hand_keys.is_empty(), "hand drag has no committed key yet");
        let posed = &app.posed_meshes[&hand_actor];
        assert!(posed.sample.left_hand.is_some(), "live hand target reaches the rig");
        let wrist_now = rig.posed_joint_matrices(posed.sample)[wrist].w_axis.truncate();
        assert!(wrist_now.distance(rest) > 0.003, "wrist moves before release");
        frame(&mut app, button(end, false));
        assert!(app.project.actors[hand_actor].left_hand_keys.contains_key(&0));
        app.selected_actor = Some(actor);

        assert!(app.save());
        let reopened = Project::open(&app.project.root)?;
        assert_eq!(reopened.actors[actor].foot_pole_keys[&Foot::Left][&0], moved_pole);
        Ok(())
    }

    #[test]
    #[ignore = "native wgpu adapter required"]
    fn physics_actor_can_be_moved_after_pause() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        let project = Project::create(dir.path(), "Physics Edit")?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/demo/Studio sculpture.obj");
        assert!(app.import_file(demo, false));
        app.place_selected();
        app.drawer_open = false;
        app.frame_selected();
        app.gizmo.mode = Mode::Move;
        app.settings.translation_step = 0.25;
        let index = app.selected_actor.unwrap();
        app.project.actors[index].physics = Some(crate::physics::PhysicsSettings {
            enabled: true,
            linear_velocity: Vec3::X * 3.,
            ..Default::default()
        });
        let draw = |app: &mut Editor, events| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1136., 680.))),
                events,
                ..Default::default()
            }, |c| app.draw(c));
        };
        let button = |pos, pressed| vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        }];
        app.transport.seek(24);
        app.run_sequence_shortcut(super::super::commands::Action::SeqPlay);
        app.refresh_physics();
        let authored = app.project.actors[index].position;
        let world = |app: &Editor| app.actor_visual_transform(index, &app.project.actors[index])
            .w_axis.truncate();
        assert_ne!(world(&app), authored);
        app.run_sequence_shortcut(super::super::commands::Action::SeqPause);
        assert_eq!(app.transport.frame(), 24);
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        assert_eq!(world(&app), authored);
        let rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect"))).unwrap();
        let (_, _, guide) = app.gizmo_guide(rect).unwrap();
        let handle = guide.axis(0).unwrap();
        let direction = (handle - guide.origin).normalized();
        let perpendicular = egui::vec2(-direction.y, direction.x);
        let from = guide.origin + (handle - guide.origin) * 0.88 + perpendicular * 10.;
        let to = from + direction * 45.;
        draw(&mut app, button(from, true));
        assert!(app.gizmo_active());
        draw(&mut app, vec![egui::Event::PointerMoved(to)]);
        assert!(app.gizmo_pose(index).is_some());
        draw(&mut app, button(to, false));
        draw(&mut app, vec![]);
        let moved = app.project.actors[index].position;
        assert_ne!(moved.x, authored.x);
        assert_eq!(moved.yz(), authored.yz());
        assert_eq!(world(&app), moved, "physics must not override the released gizmo");
        assert_eq!(app.transport.frame(), 24);
        assert!(app.save());
        assert_eq!(Project::open(&app.project.root)?.actors[index].position, moved);
        Ok(())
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
        app.chrome.world = true;
        let world_fold = widget(egui::Id::new("test-outliner-world-fold")).center();
        for pressed in [true, false] {
            frame(&mut app, button(world_fold, pressed));
        }
        app.actors_search = "no actor fits this filter".into();
        for pressed in [true, false] {
            frame(&mut app, button(rect.center(), pressed));
        }
        assert_eq!(
            app.selected_actor,
            Some(index),
            "click over rendered mesh should pick it"
        );
        frame(&mut app, vec![]);
        assert!(!app.chrome.world);
        assert!(app.actors_search.is_empty());
        assert_eq!(
            ctx.data(|d| d.get_temp::<usize>(egui::Id::new("test-details-actor"))),
            Some(index),
        );
        let type_cell = widget(egui::Id::new(("test-outliner-type", index))).center();
        app.selected_actor = None;
        for pressed in [true, false] {
            frame(&mut app, button(type_cell, pressed));
        }
        assert_eq!(
            app.selected_actor,
            Some(index),
            "Type column must select the row"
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
        let perpendicular = egui::vec2(-screen_axis.y, screen_axis.x);
        let start_mouse = guide.origin + (handle - guide.origin) * 0.88 + perpendicular * 10.;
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

        for axis in 0..3 {
            let (_, _, guide) = app.gizmo_guide(rect).unwrap();
            let grip = guide.scale_endpoint(axis).unwrap();
            let end = grip + (grip - guide.origin).normalized() * 43.;
            let before = app.project.actors[index].effective_scale();
            frame(&mut app, button(grip, true));
            frame(&mut app, move_mouse(end));
            frame(&mut app, button(end, false));
            let after = app.project.actors[index].effective_scale();
            assert!(after[axis] > before[axis], "axis {axis} did not scale");
            for unchanged in (0..3).filter(|&i| i != axis) {
                assert_eq!(before[unchanged], after[unchanged]);
            }
        }
        assert!(app.save());
        let persisted = Project::open(&app.project.root)?;
        assert_eq!(persisted.actors[index].effective_scale(), app.project.actors[index].effective_scale());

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
        assert_eq!(actor.scale_axes, base.scale_axes, "center should preserve proportions");
        let keyed = Pose::capture(&actor);
        // The viewport shortcut captures the edited draft, not the base actor.
        frame(&mut app, key(egui::Key::I));
        assert_eq!(app.project.sequence.tracks[&index][&0], keyed);
        assert!(app.pose_draft.is_none());

        let auto = widget(egui::Id::new("test-seq-auto-key")).center();
        for pressed in [true, false] { frame(&mut app, button(auto, pressed)); }
        assert!(app.auto_key_active());
        app.seek_sequence(12);
        frame(&mut app, vec![]);
        let (_, _, guide) = app.gizmo_guide(rect).unwrap();
        let end = guide.origin + egui::vec2(50., -28.);
        frame(&mut app, button(guide.origin, true));
        frame(&mut app, move_mouse(end));
        assert!(!app.project.sequence.tracks[&index].contains_key(&12));
        frame(&mut app, button(end, false));
        let moved_key = app.project.sequence.tracks[&index][&12];
        assert_ne!(moved_key.scale, keyed.scale);
        assert_eq!(Pose::capture(&app.project.actors[index]), base);

        app.seek_sequence(23);
        frame(&mut app, vec![]);
        let reset = widget(egui::Id::new(("test-details-reset", "Location"))).center();
        for pressed in [true, false] { frame(&mut app, button(reset, pressed)); }
        assert_eq!(app.project.sequence.tracks[&index][&23].position, Vec3::ZERO);
        assert_eq!(Pose::capture(&app.project.actors[index]), base);
        app.run_command(&ctx, super::super::commands::Action::Undo);
        assert!(!app.project.sequence.tracks[&index].contains_key(&23));
        app.run_command(&ctx, super::super::commands::Action::Redo);
        assert_eq!(app.project.sequence.tracks[&index][&23].position, Vec3::ZERO);
        assert!(app.save());
        let reopened = Project::open(&app.project.root)?;
        assert_eq!(reopened.sequence.sample(index, 12), Some(moved_key));
        assert_eq!(reopened.sequence.sample(index, 23).unwrap().position, Vec3::ZERO);
        Ok(())
    }

    #[test]
    fn rotation_aligns_to_surface_normal_and_orbits_custom_pivot() {
        let normal = Vec3::new(0., 1., 1.).normalize();
        let rot = Editor::rotation_aligned_to_normal(normal, Vec3::ZERO);
        let r = rot.to_array().map(f32::to_radians);
        let q = Quat::from_euler(EulerRot::XYZ, r[0], r[1], r[2]);
        assert!((q * Vec3::Y - normal).length() < 1e-4);

        let mut actor = Actor {
            name: "Box".into(),
            asset: 0,
            position: Vec3::new(2., 0., 0.),
            rotation: Vec3::ZERO,
            scale: 1.,
            scale_axes: Vec3::ONE,
            visible: true,
            mobility: crate::project::Mobility::Movable,
            physics: None,
            playback: None,
            animation_sections: vec![],
            mouth_keys: Default::default(),
            face_keys: Default::default(),
            raw_morph_keys: Default::default(),
            face_bone_keys: Default::default(),
            eye_motion: None,
            body_pose_keys: Default::default(),
            smooth_face: false,
            spring_bones: false,
            landscape_foot_ik: false,
            left_hand_keys: Default::default(),
            left_hand_pole_keys: Default::default(),
            left_hand_ik_blend: Default::default(),
            right_hand_keys: Default::default(),
            right_hand_pole_keys: Default::default(),
            right_hand_ik_blend: Default::default(),
            foot_keys: Default::default(),
            foot_target_keys: Default::default(),
            foot_pole_keys: Default::default(),
            foot_ik_blend: Default::default(),
            lens_keys: Default::default(),
            scene: None,
            outliner_folder: None,
            outliner_order: None,
            material_tint: None,
            world: Default::default(),
        };
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.));
        let cam = OrbitCamera::default();
        let view = ViewConfig::default();
        let guide = Guide::new(cam, view, rect, Vec3::ZERO).unwrap();
        let drag = Drag {
            index: 0,
            initial: actor.clone(),
            hit: Hit::Rotate(1, Vec2::X),
            pointer: Pos2::new(400., 300.),
            move_start: None,
            world_pivot: Vec3::ZERO,
            moving_pivot: false,
            guide,
            camera: cam,
            view,
            frame: 0,
            is_preview: false,
            previous_draft: None,
            preview: Pose::capture(&actor),
        };
        let settings = EditorSettings { rotation_snap: false, ..Default::default() };
        let pose = drag.calculate(Pos2::new(400. + HANDLE * std::f32::consts::FRAC_PI_2, 300.), &settings).unwrap();
        pose.apply(&mut actor);
        assert!(actor.position.x.abs() < 0.05 && actor.position.z.abs() > 1.9, "rotated around world pivot: {:?}", actor.position);
    }
}
