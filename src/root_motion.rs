//! Bake mapped hip translation to editable transform keys without applying it in the skin twice.
use super::*;
use crate::{
    rig::Section,
    sequence::{Interpolation, Pose},
};

impl Project {
    /// Starts at the actor's current position and stays at the final position.
    /// Intentionally limited to one non-looping section and an unkeyed actor:
    /// retiming or blending a baked path should not silently rewrite other keys.
    pub(crate) fn bake_hip_motion(&mut self, actor: usize, section: usize) -> Result<Section> {
        let item = self.actors.get(actor).context("Select a rigged actor")?;
        let mut clip = *item
            .animation_sections
            .get(section)
            .context("Select an animation section")?;
        ensure!(
            item.animation_sections.len() == 1 && !clip.playback.repeat,
            "Bake an actor with a single non-looping section"
        );
        ensure!(
            self.sequence
                .tracks
                .get(&actor)
                .is_none_or(|keys| keys.is_empty()),
            "Remove or move the actor's transform keys before baking"
        );
        ensure!(
            !item.physics.is_some_and(|physics| physics.enabled),
            "Disable simulated physics before baking actor motion"
        );
        let rig = self.assets[item.asset]
            .mesh
            .rig
            .as_ref()
            .context("Missing rig")?;
        let last = clip.end.min(self.sequence.last_frame());
        let first = clip.start();
        let moves = rig.hip_motion_track(clip.playback, last, self.sequence.fps)?;
        let origin = moves[0];
        let world = item.transform();
        let base = Pose::capture(item);
        let mut sequence = self.sequence.clone();
        for (frame, motion) in (first..=last).zip(moves) {
            let position = base.position + world.transform_vector3(motion - origin);
            sequence.key(actor, frame, Pose { position, ..base })?;
        }
        sequence.set_interpolation(actor, last, Interpolation::Hold);
        clip.playback.hips_in_place = true;
        self.sequence = sequence;
        self.actors[actor].animation_sections[section] = clip;
        Ok(clip)
    }
}
