//! Bounded, deterministic set dressing using ordinary scene actors.
use super::{Editor, DIM, ERROR};
use crate::project::{Builtin, Project};
use anyhow::{bail, Context as _, Result};
use eframe::egui::{self, Pos2, Rect};
use glam::{Vec2, Vec3, Vec3Swizzles};

const MAX_BATCH: usize = 96;
const MAX_FLOOR_RAY: f32 = 4096.0;

pub(super) struct SetDressing {
    foliage: Scatter,
    pcg: Scatter,
    stroke: u64,
}

impl Default for SetDressing {
    fn default() -> Self {
        Self {
            foliage: Scatter {
                count: 5,
                radius: 4.0,
                gap: 0.35,
                seed: 5,
                scale: 1.0,
                variation: 25,
                rotate: true,
            },
            pcg: Scatter {
                count: 24,
                radius: 15.0,
                gap: 1.0,
                seed: 5,
                scale: 1.0,
                variation: 25,
                rotate: true,
            },
            stroke: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Scatter {
    count: usize,
    radius: f32,
    gap: f32,
    seed: u64,
    scale: f32,
    variation: u32,
    rotate: bool,
}

impl Scatter {
    fn controls(&mut self, ui: &mut egui::Ui, cap: usize) {
        egui::Grid::new("set-dressing-options")
            .num_columns(2)
            .spacing([12., 6.])
            .show(ui, |ui| {
                ui.label("Count");
                ui.add(egui::DragValue::new(&mut self.count).range(1..=cap));
                ui.end_row();
                ui.label("Radius");
                ui.add(
                    egui::DragValue::new(&mut self.radius)
                        .range(0.1..=150.)
                        .speed(0.1),
                );
                ui.end_row();
                ui.label("Min spacing");
                ui.add(
                    egui::DragValue::new(&mut self.gap)
                        .range(0. ..=150.)
                        .speed(0.05),
                );
                ui.end_row();
                ui.label("Seed");
                ui.add(egui::DragValue::new(&mut self.seed).range(0..=u32::MAX as u64));
                ui.end_row();
                ui.label("Scale");
                ui.add(
                    egui::DragValue::new(&mut self.scale)
                        .range(0.01..=100.)
                        .speed(0.05),
                );
                ui.end_row();
                ui.label("Scale variation");
                ui.add(
                    egui::DragValue::new(&mut self.variation)
                        .range(0..=90)
                        .suffix("%"),
                );
                ui.end_row();
            });
        ui.checkbox(&mut self.rotate, "Randomize yaw");
    }

    fn plan(self, center: Vec3, mut surface: impl FnMut(Vec2) -> Option<Vec3>) -> Vec<Sample> {
        let mut state = self.seed;
        let cap = self.count.clamp(1, MAX_BATCH);
        let mut result: Vec<Sample> = Vec::with_capacity(cap);
        let mut next = || unit(&mut state);
        let center = center.xz();
        let gap = self.gap * self.gap;
        for attempt in 0..cap * 12 {
            let theta = next() * std::f32::consts::TAU;
            let distance = self.radius * next().sqrt();
            let scale = self.scale * (1. + (2. * next() - 1.) * (self.variation as f32 / 100.));
            let yaw = if self.rotate { next() * 360. } else { 0. };
            // A one-item brush lands under the cursor, rather than up to a radius away.
            let candidate = if cap == 1 && attempt == 0 {
                center
            } else {
                center + Vec2::from_angle(theta) * distance
            };
            if result
                .iter()
                .any(|item| item.point.xz().distance_squared(candidate) < gap)
            {
                continue;
            }
            let Some(point) = surface(candidate) else {
                continue;
            };
            if !point.is_finite() {
                continue;
            }
            result.push(Sample {
                point,
                yaw,
                scale: scale.clamp(0.01, 100.),
            });
            if result.len() == cap {
                break;
            }
        }
        result
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Sample {
    point: Vec3,
    yaw: f32,
    scale: f32,
}

fn unit(state: &mut u64) -> f32 {
    // SplitMix64, then use the high 24 bits for a reproducible [0,1) fraction.
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 40) as f32 * (1.0 / 16_777_216.)
}

impl Editor {
    pub(super) fn foliage_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Foliage");
        ui.colored_label(DIM, "Paint a fixed number of instances per click using the mesh selected in the Content Browser.");
        let ready = self.set_dressing_asset(ui);
        self.set_dressing.foliage.controls(ui, 24);
        if ui
            .add_enabled(ready, egui::Button::new("Paint at Focus"))
            .clicked()
        {
            self.paint_foliage(self.camera.target);
        }
    }

    pub(super) fn pcg_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("PCG");
        ui.colored_label(DIM, "Scatter the selected mesh around the selected actor or viewport focus. Repeatable layout from the same seed; adds new actors.");
        let ready = self.set_dressing_asset(ui);
        self.set_dressing.pcg.controls(ui, MAX_BATCH);
        if ui
            .add_enabled(ready, egui::Button::new("Scatter Selected Mesh"))
            .clicked()
        {
            let center = self
                .selected_actor
                .and_then(|i| self.project.actors.get(i))
                .map_or(self.camera.target, |actor| actor.position);
            self.apply_scatter("PCG scatter", self.set_dressing.pcg, center);
        }
    }

    pub(super) fn foliage_click(&mut self, viewport: Rect, cursor: Pos2) {
        let (origin, direction) = self.world_ray(viewport, cursor);
        if let Some(point) = surface_hit(&self.project, origin, direction) {
            self.paint_foliage(point);
        } else {
            self.status = (
                false,
                "Paint over the landscape, stage, or blank-level grid.".into(),
            );
        }
    }

    fn paint_foliage(&mut self, center: Vec3) {
        let mut brush = self.set_dressing.foliage;
        brush.seed = brush.seed.wrapping_add(self.set_dressing.stroke);
        if self.apply_scatter("Foliage paint", brush, center) {
            self.set_dressing.stroke = self.set_dressing.stroke.wrapping_add(1);
        }
    }

    fn set_dressing_asset(&self, ui: &mut egui::Ui) -> bool {
        match prop_index(&self.project, self.selected_asset) {
            Ok(index) => {
                ui.label(format!("Mesh: {}", self.project.assets[index].name));
                true
            }
            Err(error) => {
                ui.colored_label(ERROR, error.to_string());
                false
            }
        }
    }

    fn apply_scatter(&mut self, action: &str, settings: Scatter, center: Vec3) -> bool {
        let result = (|| -> Result<(usize, usize)> {
            let asset = prop_index(&self.project, self.selected_asset)?;
            let ceiling = projection_height(&self.project);
            let samples = settings.plan(center, |xz| {
                surface_hit(&self.project, Vec3::new(xz.x, ceiling, xz.y), -Vec3::Y)
            });
            let count = place_samples(&mut self.project, asset, &samples)?;
            Ok((asset, count))
        })();
        match result {
            Ok((asset, count)) => {
                self.selected_asset = Some(asset);
                // Keep the PCG origin stable when executing the same seed again.
                self.actors_search.clear();
                self.dirty = true;
                self.status = (
                    true,
                    format!("{action}: added {count}/{} actors", settings.count),
                );
                true
            }
            Err(error) => {
                self.status = (false, format!("{action}: {error:#}"));
                false
            }
        }
    }
}

fn prop_index(project: &Project, selected: Option<usize>) -> Result<usize> {
    let i = selected.context("Select a mesh in the Content Browser first.")?;
    let mesh = project
        .assets
        .get(i)
        .context("The selected mesh is no longer available.")?;
    if mesh.builtin.is_some() {
        bail!("Choose an imported prop, not the starter landscape or stage.");
    }
    Ok(i)
}

fn place_samples(project: &mut Project, asset: usize, samples: &[Sample]) -> Result<usize> {
    if samples.is_empty() {
        bail!("No usable ground inside the scatter area. Adjust the center, radius, or spacing.");
    }
    let bottom = project
        .assets
        .get(asset)
        .context("Mesh no longer present")?
        .mesh
        .vertices
        .iter()
        .map(|vertex| vertex.position[1])
        .fold(f32::INFINITY, f32::min);
    if !bottom.is_finite() {
        bail!("Selected mesh has no finite base.");
    }

    let start = project.actors.len();
    for sample in samples {
        let result = project.place(asset);
        let index = match result {
            Ok(index) => index,
            Err(error) => {
                project.actors.truncate(start);
                return Err(error).context("No part of this batch was added");
            }
        };
        let actor = &mut project.actors[index];
        actor.position = sample.point - Vec3::Y * bottom * sample.scale;
        actor.rotation.y = sample.yaw;
        actor.scale = sample.scale;
    }
    Ok(project.actors.len() - start)
}

fn projection_height(project: &Project) -> f32 {
    // The origin needs to be above the ground, but not so far that f32 ray/point
    // reconstruction loses enough Y precision to make props hover or sink.
    project
        .actors
        .iter()
        .filter(|actor| actor.visible && project.assets[actor.asset].builtin.is_some())
        .map(|actor| {
            let (center, radius) = project.assets[actor.asset].mesh.center_radius();
            actor.transform().transform_point3(center).y + actor.effective_scale().max_element() * radius + 8.0
        })
        .fold(8.0, f32::max)
}

fn surface_hit(project: &Project, origin: Vec3, direction: Vec3) -> Option<Vec3> {
    let terrain = project
        .terrain_actor()
        .filter(|&i| project.actors[i].visible);
    let mut nearest = terrain.and_then(|i| project.terrain_world_hit(i, origin, direction));
    let mut any_ground = terrain.is_some();
    for stage in project
        .actors
        .iter()
        .filter(|a| a.visible && project.assets[a.asset].builtin == Some(Builtin::Stage))
    {
        any_ground = true;
        let transform = stage.transform();
        let inverse = transform.inverse();
        let local_origin = inverse.transform_point3(origin);
        let local_direction = inverse.transform_vector3(direction);
        for triangle in project.assets[stage.asset].mesh.vertices.chunks_exact(3) {
            // Only the walkable top surface, not any vertical sides or underside.
            if triangle[0].normal[1] < 0.5 {
                continue;
            }
            let [a, b, c] =
                [triangle[0], triangle[1], triangle[2]].map(|v| Vec3::from_array(v.position));
            if let Some(t) = triangle_hit(local_origin, local_direction, a, b, c) {
                let point = origin + direction * t;
                if nearest
                    .is_none_or(|old| point.distance_squared(origin) < old.distance_squared(origin))
                {
                    nearest = Some(point);
                }
            }
        }
    }
    if nearest.is_none() && !any_ground && direction.y < -0.001 {
        let t = -origin.y / direction.y;
        if t.is_finite() && t > 0.0 && t <= MAX_FLOOR_RAY {
            return Some(origin + direction * t);
        }
    }
    nearest
}

fn triangle_hit(origin: Vec3, direction: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = direction.cross(e2);
    let det = e1.dot(p);
    if det.abs() <= 1.0e-7 {
        return None;
    }
    let t = origin - a;
    let u = t.dot(p) / det;
    if !(0. ..=1.).contains(&u) {
        return None;
    }
    let q = t.cross(e1);
    let v = direction.dot(q) / det;
    let distance = e2.dot(q) / det;
    (v >= 0. && u + v <= 1. && distance > 0.0 && distance.is_finite()).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_is_repeatable_and_respects_radius_spacing_and_surface() {
        let config = SetDressing::default().pcg;
        let center = Vec3::new(10., 1., -5.);
        let floor = |xz: Vec2| Some(Vec3::new(xz.x, xz.x * 0.2 + 1., xz.y));
        let a = config.plan(center, floor);
        let b = config.plan(center, floor);
        assert_eq!(a, b);
        assert_eq!(a.len(), config.count);
        for (i, sample) in a.iter().enumerate() {
            assert!(sample.point.xz().distance(center.xz()) <= config.radius);
            assert_eq!(sample.point.y, floor(sample.point.xz()).unwrap().y);
            assert!((0.75..=1.25).contains(&sample.scale));
            for other in &a[..i] {
                assert!(other.point.xz().distance(sample.point.xz()) >= config.gap);
            }
        }
        let c = Scatter {
            seed: config.seed + 1,
            ..config
        }
        .plan(center, floor);
        assert_ne!(a, c);
    }

    #[test]
    fn one_item_brush_uses_exact_center_and_skips_missing_ground() {
        let snap = Scatter {
            count: 1,
            ..SetDressing::default().foliage
        };
        let center = Vec3::new(3., 10., 6.);
        let floor = |xz: Vec2| Some(Vec3::new(xz.x, 2., xz.y));
        assert_eq!(snap.plan(center, floor)[0].point, Vec3::new(3., 2., 6.));
        assert!(snap.plan(center, |_| None).is_empty());
    }
    #[test]
    fn places_and_persists_props_on_transformed_landscape() {
        use crate::project::Starter;
        let dir = tempfile::tempdir().unwrap();
        let mut project =
            Project::create_with_starter(dir.path(), "Scatter Test", Starter::Blank).unwrap();
        let terrain = project.create_terrain().unwrap();
        project.actors[terrain].position.y = 3.5;
        let asset = project
            .import(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/quad.obj"),
            )
            .unwrap();
        let config = Scatter {
            count: 4,
            ..SetDressing::default().pcg
        };
        let ceiling = projection_height(&project);
        let samples = config.plan(Vec3::ZERO, |xz| {
            surface_hit(&project, Vec3::new(xz.x, ceiling, xz.y), -Vec3::Y)
        });
        assert_eq!(samples.len(), 4);
        assert!(samples
            .iter()
            .all(|sample| (sample.point.y - 3.5).abs() < 1e-4));
        assert_eq!(place_samples(&mut project, asset, &samples).unwrap(), 4);
        project.save().unwrap();
        let restored = Project::open_existing(&project.root).unwrap();
        assert_eq!(restored.actors.len(), 5);
        assert_eq!(restored.actors[1].position, project.actors[1].position);
        assert_eq!(restored.actors[1].rotation, project.actors[1].rotation);
        assert_eq!(restored.actors[1].scale, project.actors[1].scale);

        // A batch exceeding available actor slots must not keep a partial result.
        project.actors.resize(1023, project.actors[1].clone());
        assert!(place_samples(&mut project, asset, &samples).is_err());
        assert_eq!(project.actors.len(), 1023);
    }
}
