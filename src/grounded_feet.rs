//! Create an editable plant from a local patch of the Landscape, not from
//! history-dependent collision queries during pose evaluation.
use super::*;
use crate::pose_ik::{Foot, FootKey};

impl Rig {
    fn toe_joint(&self, foot: Foot) -> Option<usize> {
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let toe = *self.humanoid.get(match foot {
            Foot::Left => "leftToes",
            Foot::Right => "rightToes",
        })?;
        (self.parents[toe] == Some(ankle) && self.local[toe].matrix.is_none()).then_some(toe)
    }

    /// A neutral sole offset from the loaded skin, in mesh units. Read once
    /// when authoring the key. A dominant foot/toe weight excludes skirt/leg mesh.
    fn sole_clearance(&self, ankle: usize, toe: usize, ankle_height: f32) -> Option<f32> {
        let mut bottom = f32::INFINITY;
        for span in &self.spans {
            let skin = &self.skins[span.skin];
            for (i, v) in span.vertices.iter().enumerate() {
                let weight: f32 = v
                    .joints
                    .iter()
                    .zip(v.weights)
                    .filter_map(|(&j, w)| {
                        skin.joints
                            .get(j as usize)
                            .filter(|&&n| n == ankle || n == toe)
                            .map(|_| w)
                    })
                    .sum();
                if weight > 0.5 {
                    bottom = bottom.min(self.source[span.first + i].position[1]);
                }
            }
        }
        let gap = ankle_height - bottom;
        (gap.is_finite() && (0.0..=0.4).contains(&gap)).then_some(gap)
    }

    pub(crate) fn surface_foot_plant(
        &self,
        foot: Foot,
        pose: Mat4,
        scale: f32,
        point: Vec3,
        normal: Vec3,
    ) -> Option<FootKey> {
        let [_, _, ankle] = self.legs[foot.slot()]?;
        let toe = self.toe_joint(foot)?;
        let rest = self.global_poses(&self.local);
        let ankle_point = rest[ankle].w_axis.truncate();
        let neutral = similarity_rotation(rest[ankle])?;
        let axis = (rest[toe].w_axis.truncate() - ankle_point)
            .with_y(0.)
            .try_normalize()?;
        let neutral_yaw = Quat::from_rotation_y(axis.x.atan2(axis.z));
        let oriented = similarity_rotation(pose)? * neutral.conjugate();
        let n = normal.try_normalize()?;
        // The same heading, on the measured supporting plane.
        let heading = (oriented * axis)
            .reject_from_normalized(n)
            .try_normalize()?;
        let tilt = Quat::from_mat3(&glam::Mat3::from_cols(n.cross(heading), n, heading));
        let clearance = self.sole_clearance(ankle, toe, ankle_point.y)? * scale;
        let key = FootKey::Grounded {
            position: point + n * clearance,
            rotation: (tilt * neutral_yaw.conjugate() * neutral).normalize(),
            toe_local: self.local[toe].rotation.normalize(),
        };
        key.valid().then_some(key)
    }

    pub(super) fn hold_toe(&self, foot: Foot, local: &mut [Pose], rotation: Quat, weight: f32) {
        if let Some(toe) = self.toe_joint(foot) {
            local[toe].rotation = local[toe].rotation.slerp(rotation, weight).normalize();
        }
    }
}
