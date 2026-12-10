use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_LAKES: usize = 8;

pub(crate) fn supported(backend: wgpu::Backend) -> bool {
    // Keep Windows Vulkan available for existing scenes, but do not compile
    // the lake pipeline on a backend that faults on the supported Quadro.
    (!cfg!(windows) && backend != wgpu::Backend::Gl) || backend == wgpu::Backend::Dx12
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Lake {
    pub width: f32,
    pub length: f32,
    pub ripple: f32,
    pub speed: f32,
    pub clarity: f32,
    pub shallow: [f32; 3],
    pub deep: [f32; 3],
}

impl Default for Lake {
    fn default() -> Self {
        Self {
            width: 85.,
            length: 65.,
            ripple: 0.38,
            speed: 1.2,
            clarity: 2.0,
            shallow: [0.15, 0.49, 0.34],
            deep: [0.018, 0.12, 0.15],
        }
    }
}

impl Lake {
    pub(crate) fn valid(self) -> bool {
        (0.5..=4000.).contains(&self.width)
            && (0.5..=4000.).contains(&self.length)
            && (0. ..=1.).contains(&self.ripple)
            && (0. ..=6.).contains(&self.speed)
            && (0.1..=30.).contains(&self.clarity)
            && self
                .shallow
                .into_iter()
                .chain(self.deep)
                .all(|x| (0. ..=1.).contains(&x))
    }

    pub(crate) fn gpu(self, transform: Mat4) -> LakeGpu {
        let center = transform.w_axis;
        let right = transform.x_axis;
        let scale = right.truncate().length().clamp(0.001, 1000.);
        let axis = Vec2::new(right.x, right.z)
            .try_normalize()
            .unwrap_or(Vec2::X);
        LakeGpu {
            center_ripple: [center.x, center.y, center.z, self.ripple],
            extents_axis: [
                self.width * scale * 0.5,
                self.length * scale * 0.5,
                axis.x,
                axis.y,
            ],
            shallow_clarity: [
                self.shallow[0],
                self.shallow[1],
                self.shallow[2],
                self.clarity,
            ],
            deep_speed: [self.deep[0], self.deep[1], self.deep[2], self.speed],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct LakeGpu {
    pub center_ripple: [f32; 4],
    pub extents_axis: [f32; 4],
    pub shallow_clarity: [f32; 4],
    pub deep_speed: [f32; 4],
}

#[test]
fn lake_reopens_and_retains_size_and_level() -> anyhow::Result<()> {
    use crate::project::{Project, SceneActor, SceneActorKind};
    let dir = tempfile::tempdir()?;
    let mut project = Project::create(dir.path(), "Lake")?;
    let pos = glam::Vec3::new(1., 2., 3.);
    let i = project.place_scene_actor(SceneActorKind::WaterLake, pos)?;
    let lake = Lake {
        width: 43.,
        speed: 2.,
        ..Default::default()
    };
    project.actors[i].scene = Some(SceneActor::WaterLake(lake));
    project.save()?;
    let reopened = Project::open(&project.root)?;
    assert_eq!(reopened.actors[i].scene, Some(SceneActor::WaterLake(lake)));
    assert_eq!(reopened.actors[i].position, pos);
    assert_eq!(
        lake.gpu(reopened.actors[i].transform()).extents_axis,
        [21.5, 32.5, 1., 0.]
    );
    assert!(!Lake {
        width: f32::NAN,
        ..lake
    }
    .valid());
    Ok(())
}
