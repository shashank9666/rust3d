//! Shared setup for editor Play Test, packaged games and unattended runs.
use crate::{
    game_course::{Course, Run},
    gameplay::PlaySession,
    project::{Builtin, Level, Project},
    viewport::OrbitCamera,
};
use anyhow::{ensure, Result};
use glam::Vec3;

impl PlaySession {
    pub(crate) fn from_project(
        project: &Project,
        fallback: OrbitCamera,
        course: Option<&Course>,
        mut bounds: impl FnMut(usize) -> Option<(Vec3, Vec3)>,
    ) -> Result<(Self, Option<usize>)> {
        ensure!(
            project.level == Level::Main || !course.is_some_and(|c| c.logic.is_some()),
            "Game Logic belongs to the Main level. Open Main to play it."
        );
        let mut success_actor = None;
        if let Some(target) = course
            .and_then(|c| c.challenge.as_ref())
            .and_then(|c| c.success_motion.as_ref())
        {
            let mut matches = project
                .actors
                .iter()
                .enumerate()
                .filter(|(_, a)| a.visible && a.scene.is_none() && a.name == target.actor);
            success_actor = matches.next().map(|(index, _)| index);
            ensure!(
                success_actor.is_some() && matches.next().is_none(),
                "success motion needs one visible mesh named {}",
                target.actor
            );
        }
        let landscape = project
            .physics_landscape()
            .map(|(index, _, terrain)| (terrain, project.actors[index].transform()));
        let fixed = project.actors.iter().filter_map(|actor| {
            let settings = actor
                .physics
                .filter(|s| !s.enabled && actor.visible && actor.scene.is_none())?;
            let asset = project.assets.get(actor.asset)?;
            (asset.builtin != Some(Builtin::Landscape)).then_some((actor, asset, settings))
        });
        let collision = fixed.clone().filter_map(|(actor, _, settings)| {
            if settings.play_mesh {
                return None;
            }
            let (bounds_min, bounds_max) = bounds(actor.asset)?;
            Some(crate::physics::Body {
                transform: actor.transform(),
                bounds_min,
                bounds_max,
                settings,
            })
        });
        let mut session = Self::new(course.map_or(fallback, Course::spawn), collision, landscape);
        session.add_static_meshes(
            fixed
                .filter(|(_, _, s)| s.play_mesh)
                .map(|(actor, asset, _)| (actor.name.as_str(), &asset.mesh, actor.transform())),
        )?;
        let movement = course.and_then(|c| c.movement);
        if let Some(pace) = movement {
            session.set_pace(pace.walk_mps, pace.sprint_mps);
        }
        session.set_camera_sway(movement.is_some());
        Ok((session, success_actor))
    }

    pub(crate) fn advance_course(&self, run: &mut Run, dt: f32, sprint: bool, interact: bool) {
        let running = sprint && self.ground_speed() > run.running_threshold();
        run.update_play(self.feet(), interact, running, dt, |point| {
            self.can_focus(point)
        });
    }
}
