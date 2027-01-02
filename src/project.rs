#[path = "project_files.rs"]
mod project_files;
#[path = "project_world.rs"]
mod project_world;
#[path = "root_motion.rs"]
mod root_motion;
pub(crate) use project_files::Level;
pub(crate) use project_world::*;
use crate::{blueprint::Blueprint, import, landscape, mesh::Mesh, sequence::Sequence};
use anyhow::{anyhow, bail, ensure, Context, Result};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

/// Editor-native scene entities. No importer, gameplay runtime or retained
/// external object is needed to load one from the project manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SceneActorKind {
    Empty,
    Camera,
    CineCamera,
    DirectionalLight,
    PointLight,
    SpotLight,
    RectLight,
    SkyLight,
    HeightFog,
    SkyAtmosphere,
    VolumetricCloud,
    WaterLake,
    ParticleEmitter,
    Volume,
    LevelSequence,
}

impl SceneActorKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty Actor",
            Self::Camera => "Camera Actor",
            Self::CineCamera => "Cine Camera Actor",
            Self::DirectionalLight => "Directional Light",
            Self::PointLight => "Point Light",
            Self::SpotLight => "Spot Light",
            Self::RectLight => "Rect Light",
            Self::SkyLight => "Sky Light",
            Self::HeightFog => "Exponential Height Fog",
            Self::SkyAtmosphere => "Sky Atmosphere",
            Self::VolumetricCloud => "Volumetric Cloud",
            Self::WaterLake => "Water Body Lake",
            Self::ParticleEmitter => "Particle Emitter",
            Self::Volume => "Bounds Volume",
            Self::LevelSequence => "Level Sequence Actor",
        }
    }

    pub(crate) fn default_rotation(self) -> Vec3 {
        match self {
            Self::DirectionalLight => Vec3::new(-50., -30., 0.),
            Self::SpotLight => Vec3::new(-32., 0., 0.),
            Self::RectLight => Vec3::new(-25., 0., 0.),
            _ => Vec3::ZERO,
        }
    }

    pub(crate) fn settings(self) -> SceneActor {
        use SceneActorKind as K;
        let camera = CameraSettings {
            fov_deg: 45.,
            aperture: 2.8,
            focus_distance: default_camera_focus_distance(),
            lens: None,
            depth_of_field: false,
            focus_blur_scale: 1.,
            look_at: None,
            focus_tracking: None,
            focus_on_face: false,
            orthographic_height_m: None,
            near_clip_m: None,
            far_clip_m: None,
            exposure_ev: None,
            motion_blur: false,
            shutter_angle_deg: 180.,
            post: None,
            shake: None,
            crane: None,
        };
        let light = LightSettings {
            intensity: 4.,
            color: [1.; 3],
            range: 24.,
            cone_deg: 45.,
            width: 5.,
            height: 3.,
            atmosphere_sun: false,
            live_shadows: None,
            shadow_source_size: None,
            contact_shadow_length: None,
            temperature_kelvin: None,
            spot_inner_cone_deg: None,
            inverse_square_falloff: false,
        };
        match self {
            K::Empty => SceneActor::Empty,
            K::Camera => SceneActor::Camera(camera),
            K::CineCamera => SceneActor::CineCamera(CameraSettings {
                fov_deg: 39.6,
                lens: Some(CineLens::default()),
                ..camera
            }),
            K::DirectionalLight => SceneActor::DirectionalLight(LightSettings {
                intensity: 0.9,
                ..light
            }),
            K::PointLight => SceneActor::PointLight(light),
            K::SpotLight => SceneActor::SpotLight(LightSettings {
                intensity: 7.,
                ..light
            }),
            K::RectLight => SceneActor::RectLight(LightSettings {
                intensity: 6.,
                ..light
            }),
            K::SkyLight => SceneActor::SkyLight(LightSettings {
                intensity: 0.35,
                ..light
            }),
            K::HeightFog => SceneActor::HeightFog(FogSettings {
                density: 0.004,
                color: [0.53, 0.63, 0.71],
                falloff: 0.1,
                spotlight_scattering: 0.,
                sun_scattering: 0.,
            }),
            K::SkyAtmosphere => SceneActor::SkyAtmosphere(AtmosphereSettings {
                color: [0.41, 0.60, 0.83],
                strength: 1.,
                aerial_haze: legacy_aerial_haze(),
                aerial_start_m: legacy_aerial_start_m(),
            }),
            K::VolumetricCloud => SceneActor::VolumetricCloud(CloudSettings::default()),
            K::WaterLake => SceneActor::WaterLake(crate::water::Lake::default()),
            K::LevelSequence => SceneActor::LevelSequence,
            K::ParticleEmitter => SceneActor::ParticleEmitter(crate::particles::Emitter::default()),
            K::Volume => SceneActor::Volume(VolumeSettings {
                size: Vec3::splat(6.),
                room_lighting: false,
                room_sky: false,
                room_spatial_diffuse: false,
                room_probe_visibility: false,
                room_extended_bounces: false,
                room_reflection_depth: false,
                room_reflection_high_detail: false,
                unbound: false,
                priority: 0.0,
                blend_weight: 1.0,
                blend_radius: 0.0,
                post: None,
            }),
        }
    }
}

pub(crate) fn orbit_view_from_transform(transform: Mat4) -> Option<crate::viewport::OrbitCamera> {
    let forward = transform.transform_vector3(-Vec3::Z).try_normalize()?;
    let right = transform.transform_vector3(Vec3::X);
    orbit_view_from_basis(transform.w_axis.truncate(), forward, right, None, None)
}

fn orbit_view_from_basis(
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    head_offset_deg: Option<(f32, f32)>,
    authored_roll: Option<f32>,
) -> Option<crate::viewport::OrbitCamera> {
    let back = -forward;
    let horizontal = back.x.hypot(back.z);
    let mut yaw = if horizontal < 1e-6 {
        (-right.z).atan2(right.x)
    } else {
        back.x.atan2(back.z)
    };
    let limit = std::f32::consts::FRAC_PI_2 - 1e-6;
    let roll = authored_roll.unwrap_or_else(|| {
        let level_right = Vec3::new(yaw.cos(), 0., -yaw.sin());
        let level_up = back.cross(level_right);
        level_up.dot(right).atan2(level_right.dot(right))
    });
    let mut pitch = back.y.atan2(horizontal);
    if let Some((head_yaw, head_pitch)) = head_offset_deg {
        yaw += head_yaw.to_radians();
        pitch += head_pitch.to_radians();
    }
    pitch = pitch.clamp(-limit, limit);
    let (s, c) = pitch.sin_cos();
    let back = Vec3::new(yaw.sin() * c, s, yaw.cos() * c);
    Some(crate::viewport::OrbitCamera {
        target: eye - back * 8.,
        distance: 8.,
        yaw,
        pitch,
        roll,
    })
}

fn default_camera_focus_distance() -> f32 { 10. }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraSettings {
    /// Vertical field of view in degrees.
    pub fov_deg: f32,
    pub aperture: f32,
    #[serde(default = "default_camera_focus_distance")]
    pub focus_distance: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<CineLens>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub depth_of_field: bool,
    /// Artistic multiplier on physical circle of confusion; 1 is optical.
    #[serde(default = "default_focus_blur_scale", skip_serializing_if = "is_default_focus_blur_scale")]
    pub focus_blur_scale: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<LookAtTracking>,
    /// Independent of framing; replaces manual focus only for a valid target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_tracking: Option<LookAtTracking>,
    /// Use the tracked humanoid's animated eyes or head instead of its pivot.
    #[serde(default, skip_serializing_if = "is_false")]
    pub focus_on_face: bool,
    /// World-space image height for a parallel-projection camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orthographic_height_m: Option<f32>,
    /// Optional per-shot clipping distance for better depth precision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near_clip_m: Option<f32>,
    /// Optional far clip distance. Unset uses the viewport default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_clip_m: Option<f32>,
    /// A fixed camera exposure, in stops. Unset inherits the viewport/export EV.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_ev: Option<f32>,
    /// Render motion blur for this camera in movie export.
    #[serde(default, skip_serializing_if = "is_false")]
    pub motion_blur: bool,
    /// Shutter angle in degrees for motion blur (360 = one frame).
    #[serde(default = "default_shutter_angle", skip_serializing_if = "is_default_shutter_angle")]
    pub shutter_angle_deg: f32,
    /// Camera-local grade overrides layered over the project post processing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<PostProcessSettings>,
    /// Deterministic procedural handheld shake for preview and export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shake: Option<CameraShake>,
    /// Optional crane appendage that offsets the camera eye from the actor's
    /// placed pivot. Unset keeps the authored transform as the camera eye.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crane: Option<CameraCrane>,
}

/// Physical camera crane controls relative to the actor's placed pivot.
/// The actor Transform is the crane base; the boom extends in base-local
/// coordinates and the head offsets layer over the authored aim.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraCrane {
    /// Height of the crane pivot/mast tip above the actor origin, in metres.
    pub mast_height_m: f32,
    /// Boom arm length from the mast tip to the camera head, in metres.
    pub boom_length_m: f32,
    /// Boom rotation around vertical, in degrees. 0 extends toward base +Z.
    pub boom_yaw_deg: f32,
    /// Boom elevation, in degrees. Positive raises the camera head.
    pub boom_pitch_deg: f32,
    /// Operator pan added to the authored camera aim, in degrees.
    pub head_yaw_deg: f32,
    /// Operator tilt added to the authored camera aim, in degrees.
    pub head_pitch_deg: f32,
}

impl Default for CameraCrane {
    fn default() -> Self {
        Self {
            mast_height_m: 2.,
            boom_length_m: 4.,
            boom_yaw_deg: 0.,
            boom_pitch_deg: 20.,
            head_yaw_deg: 0.,
            head_pitch_deg: 0.,
        }
    }
}

impl CameraCrane {
    pub(crate) fn valid(self) -> bool {
        self.mast_height_m.is_finite() && (0. ..=100.).contains(&self.mast_height_m)
            && self.boom_length_m.is_finite() && (0.05..=100.).contains(&self.boom_length_m)
            && self.boom_yaw_deg.is_finite() && (-360. ..=360.).contains(&self.boom_yaw_deg)
            && self.boom_pitch_deg.is_finite() && (-85. ..=85.).contains(&self.boom_pitch_deg)
            && self.head_yaw_deg.is_finite() && (-180. ..=180.).contains(&self.head_yaw_deg)
            && self.head_pitch_deg.is_finite() && (-85. ..=85.).contains(&self.head_pitch_deg)
    }

    /// Camera head offset in the crane base's local axes.
    fn local_offset(self) -> Vec3 {
        let yaw = self.boom_yaw_deg.to_radians();
        let pitch = self.boom_pitch_deg.to_radians();
        Vec3::new(
            self.boom_length_m * pitch.cos() * yaw.sin(),
            self.mast_height_m + self.boom_length_m * pitch.sin(),
            self.boom_length_m * pitch.cos() * yaw.cos(),
        )
    }

    /// Solve mechanical crane arm + operator head angles so the head reaches
    /// `target_head_world` (within boom limits) and optionally aims at `look_at_world`.
    pub(crate) fn solve_ik(
        self,
        base_world: Mat4,
        target_head_world: Vec3,
        look_at_world: Option<Vec3>,
        allow_telescoping: bool,
    ) -> Self {
        let inv = base_world.inverse();
        let local = inv.transform_point3(target_head_world);
        let arm = Vec3::new(local.x, local.y - self.mast_height_m, local.z);
        let horiz = arm.x.hypot(arm.z);
        let mut solved = self;
        if horiz > 1e-4 {
            solved.boom_yaw_deg = arm.x.atan2(arm.z).to_degrees().clamp(-360., 360.);
        }
        let dist = arm.length();
        if dist > 1e-4 {
            solved.boom_pitch_deg = arm.y.atan2(horiz).to_degrees().clamp(-85., 85.);
            if allow_telescoping {
                solved.boom_length_m = dist.clamp(0.05, 100.);
            }
        }
        if let Some(aim_world) = look_at_world {
            let head_world = base_world.transform_point3(solved.local_offset());
            let dir_local = inv
                .transform_vector3(aim_world - head_world)
                .normalize_or_zero();
            if dir_local.length_squared() > 0.25 {
                // Base look axis looks toward -Z when yaw/pitch = 0.
                let horiz = dir_local.x.hypot(dir_local.z);
                let yaw = (-dir_local.x).atan2(-dir_local.z).to_degrees();
                let pitch = dir_local.y.atan2(horiz).to_degrees();
                solved.head_yaw_deg = yaw.clamp(-180., 180.);
                solved.head_pitch_deg = pitch.clamp(-85., 85.);
            }
        }
        solved
    }
}

/// Display tone mapping choice for camera and post-process volume overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneMapper {
    Filmic,
    Aces,
    Neutral,
}

/// Camera-local display grade overrides. Unset fields keep the project grade;
/// these are view transforms, not scene lighting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostProcessSettings {
    /// Temporarily bypass the layer without deleting its authored overrides.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bypass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vignette: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film_grain: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bloom: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bloom_threshold: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens_flare: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens_flare_threshold: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chromatic_aberration: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gamma: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharpen: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens_distortion: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_lift: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_gain: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_wheel_gamma: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neutral_lut: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_exposure: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convolution_bloom: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssr: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssr_max_roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao_intensity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film_toe: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film_shoulder: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film_black_clip: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub film_white_clip: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows_gain: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midtones_gain: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlights_gain: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_mapper: Option<ToneMapper>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gi: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gi_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_bounce: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_bounce_reach: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_bounce_full_res: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_bounce_dense_sources: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_bounce_second: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_min_ev: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_max_ev: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chromatic_aberration_start: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens_dirt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixelation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<f32>,
}

impl PostProcessSettings {
    pub fn is_empty(self) -> bool {
        self.contrast.is_none()
            && self.saturation.is_none()
            && self.vignette.is_none()
            && self.film_grain.is_none()
            && self.bloom.is_none()
            && self.bloom_threshold.is_none()
            && self.lens_flare.is_none()
            && self.lens_flare_threshold.is_none()
            && self.chromatic_aberration.is_none()
            && self.temperature.is_none()
            && self.tint.is_none()
            && self.gamma.is_none()
            && self.sharpen.is_none()
            && self.lens_distortion.is_none()
            && self.color_lift.is_none()
            && self.color_gain.is_none()
            && self.color_wheel_gamma.is_none()
            && self.neutral_lut.is_none()
            && self.auto_exposure.is_none()
            && self.convolution_bloom.is_none()
            && self.ssr.is_none()
            && self.ssr_max_roughness.is_none()
            && self.ao_radius.is_none()
            && self.ao_intensity.is_none()
            && self.film_toe.is_none()
            && self.film_shoulder.is_none()
            && self.film_black_clip.is_none()
            && self.film_white_clip.is_none()
            && self.shadows_gain.is_none()
            && self.midtones_gain.is_none()
            && self.highlights_gain.is_none()
            && self.tone_mapper.is_none()
            && self.gi.is_none()
            && self.gi_radius.is_none()
            && self.spot_bounce.is_none()
            && self.spot_bounce_reach.is_none()
            && self.spot_bounce_full_res.is_none()
            && self.spot_bounce_dense_sources.is_none()
            && self.spot_bounce_second.is_none()
            && self.exposure_min_ev.is_none()
            && self.exposure_max_ev.is_none()
            && self.chromatic_aberration_start.is_none()
            && self.lens_dirt.is_none()
            && self.pixelation.is_none()
            && self.outline.is_none()
    }

    pub(crate) fn valid(self) -> bool {
        let inside = |value: Option<f32>, range: std::ops::RangeInclusive<f32>| {
            value.is_none_or(|v| v.is_finite() && range.contains(&v))
        };
        let rgb = |v: Option<[f32;3]>, r: std::ops::RangeInclusive<f32>| v.is_none_or(|c| c.iter().all(|v| v.is_finite() && r.contains(v)));
        inside(self.contrast, 0.25..=4.)
            && inside(self.saturation, 0. ..=4.)
            && inside(self.vignette, 0. ..=2.)
            && inside(self.film_grain, 0. ..=2.)
            && inside(self.bloom, 0. ..=8.)
            && inside(self.bloom_threshold, 0.01..=64.)
            && inside(self.lens_flare, 0. ..=4.)
            && inside(self.lens_flare_threshold, 0.01..=64.)
            && inside(self.chromatic_aberration, 0. ..=1.)
            && inside(self.temperature, -1. ..=1.)
            && inside(self.tint, -1. ..=1.)
            && inside(self.gamma, 0.1..=4.)
            && inside(self.sharpen, 0. ..=1.)
            && inside(self.lens_distortion, -1. ..=1.)
            && rgb(self.color_lift, -1. ..=1.)
            && rgb(self.color_gain, 0. ..=2.)
            && inside(self.color_wheel_gamma, 0.1..=4.)
            && inside(self.auto_exposure, 0. ..=1.)
            && inside(self.ssr, 0. ..=1.)
            && inside(self.ssr_max_roughness, 0. ..=1.)
            && inside(self.ao_radius, 0. ..=10.)
            && inside(self.ao_intensity, 0. ..=4.)
            && inside(self.film_toe, -1. ..=4.)
            && inside(self.film_shoulder, -1. ..=4.)
            && inside(self.film_black_clip, 0. ..=1.)
            && inside(self.film_white_clip, 0. ..=4.)
            && rgb(self.shadows_gain, 0. ..=4.)
            && rgb(self.midtones_gain, 0. ..=4.)
            && rgb(self.highlights_gain, 0. ..=4.)
            && inside(self.gi, 0. ..=1.)
            && inside(self.gi_radius, 1. ..=64.)
            && inside(self.spot_bounce, 0. ..=1.)
            && inside(self.spot_bounce_reach, 1. ..=32.)
            && inside(self.exposure_min_ev, -8. ..=8.)
            && inside(self.exposure_max_ev, -8. ..=8.)
            && inside(self.chromatic_aberration_start, 0. ..=1.)
            && inside(self.lens_dirt, 0. ..=2.)
            && inside(self.pixelation, 0. ..=128.)
            && inside(self.outline, 0. ..=1.)
    }

    /// Layer the authored overrides over an already-resolved project grade.
    /// Turning bloom on from a camera enables the default filter band budget;
    /// the project taps are kept when bloom is already active.
    pub(crate) fn apply(self, mut grade: crate::viewport::DisplayGrade) -> crate::viewport::DisplayGrade {
        if self.bypass { return grade; }
        if let Some(v) = self.contrast { grade.contrast = v; }
        if let Some(v) = self.saturation { grade.saturation = v; }
        if let Some(v) = self.vignette { grade.vignette = v; }
        if let Some(v) = self.film_grain { grade.film_grain = v; }
        if let Some(v) = self.bloom {
            grade.bloom = v;
            if v > 0. && grade.bloom_taps == 0 {
                grade.bloom_taps = 16;
            }
        }
        if let Some(v) = self.bloom_threshold { grade.bloom_threshold = v; }
        if let Some(v) = self.lens_flare { grade.lens_flare = v; }
        if let Some(v) = self.lens_flare_threshold { grade.lens_flare_threshold = v; }
        if let Some(v) = self.chromatic_aberration { grade.chromatic_aberration = v; }
        if let Some(v) = self.temperature { grade.temperature = v; }
        if let Some(v) = self.tint { grade.tint = v; }
        if let Some(v) = self.gamma { grade.gamma = v; }
        if let Some(v) = self.sharpen { grade.sharpen = v; }
        if let Some(v) = self.lens_distortion { grade.lens_distortion = v; }
        if let Some(v) = self.color_lift { grade.lift = v; }
        if let Some(v) = self.color_gain { grade.gain = v; }
        if let Some(v) = self.color_wheel_gamma { grade.wheel_gamma = v; }
        if let Some(v) = self.neutral_lut { grade.neutral_lut = v; }
        if let Some(v) = self.auto_exposure { grade.auto_exposure = v; }
        // The existing convolution option selects the widest bloom band.
        // Respect explicit Off as well as On, including on Cinematic previews.
        if let Some(wide) = self.convolution_bloom {
            grade.bloom_taps = if wide { 24 } else { grade.bloom_taps.min(16) };
        }
        if let Some(v) = self.ssr { grade.ssr = v; }
        if let Some(v) = self.ssr_max_roughness { grade.ssr_max_roughness = v; }
        if let Some(v) = self.ao_radius { grade.ao_radius = v; }
        if let Some(v) = self.ao_intensity { grade.ao_intensity = v; }
        if let Some(v) = self.gi { grade.gi = v; }
        if let Some(v) = self.gi_radius { grade.gi_radius = v; }
        if let Some(v) = self.spot_bounce_reach { grade.spot_bounce_reach = v; }
        if let Some(v) = self.spot_bounce { grade.spot_bounce = v; }
        if let Some(v) = self.spot_bounce_full_res {grade.spot_bounce_full_res=v;}
        if let Some(v) = self.spot_bounce_dense_sources {grade.spot_bounce_dense_sources=v;}
        if let Some(v) = self.spot_bounce_second {grade.spot_bounce_second=v;}
        if let Some(v) = self.exposure_min_ev { grade.exposure_min_ev = v; }
        if let Some(v) = self.exposure_max_ev { grade.exposure_max_ev = v; }
        // A single overridden endpoint may cross the inherited one. Keep
        // the authored endpoint, and never send reversed clamp bounds to WGSL.
        if grade.exposure_min_ev > grade.exposure_max_ev {
            match (self.exposure_min_ev, self.exposure_max_ev) {
                (Some(_), None) => grade.exposure_max_ev = grade.exposure_min_ev,
                (None, Some(_)) => grade.exposure_min_ev = grade.exposure_max_ev,
                _ => std::mem::swap(&mut grade.exposure_min_ev, &mut grade.exposure_max_ev),
            }
        }
        if let Some(v) = self.chromatic_aberration_start { grade.chromatic_aberration_start = v; }
        if let Some(v) = self.lens_dirt { grade.lens_dirt = v; }
        if let Some(v) = self.pixelation { grade.pixelation = v; }
        if let Some(v) = self.outline { grade.outline = v; }
        if let Some(v) = self.film_toe { grade.film_toe = v; }
        if let Some(v) = self.film_shoulder { grade.film_shoulder = v; }
        if let Some(v) = self.film_black_clip { grade.film_black_clip = v; }
        if let Some(v) = self.film_white_clip { grade.film_white_clip = v; }
        if let Some(v) = self.shadows_gain { grade.shadows = v; }
        if let Some(v) = self.midtones_gain { grade.midtones = v; }
        if let Some(v) = self.highlights_gain { grade.highlights = v; }
        if let Some(mapper) = self.tone_mapper {
            match mapper {
                ToneMapper::Filmic => { grade.filmic = true; grade.aces_sdr = false; }
                ToneMapper::Aces => { grade.filmic = false; grade.aces_sdr = true; }
                ToneMapper::Neutral => { grade.filmic = false; grade.aces_sdr = false; }
            }
        }
        grade
    }

    /// Apply these overrides to `grade` and keep `weight` of the difference.
    /// Shared by post-process volumes in preview and movie export.
    pub(crate) fn blend_into(self, grade: &mut crate::viewport::DisplayGrade, weight: f32) {
        if self.bypass { return; }
        let target = self.apply(*grade);
        let t = weight.clamp(0.0, 1.0);
        grade.contrast += (target.contrast - grade.contrast) * t;
        grade.saturation += (target.saturation - grade.saturation) * t;
        grade.vignette += (target.vignette - grade.vignette) * t;
        grade.film_grain += (target.film_grain - grade.film_grain) * t;
        grade.bloom += (target.bloom - grade.bloom) * t;
        if t > 0.5 {
            grade.bloom_taps = target.bloom_taps;
        } else if grade.bloom > 0. && grade.bloom_taps == 0 && t > 0. {
            grade.bloom_taps = 16;
        }
        grade.bloom_threshold += (target.bloom_threshold - grade.bloom_threshold) * t;
        grade.lens_flare += (target.lens_flare - grade.lens_flare) * t;
        grade.lens_flare_threshold +=
            (target.lens_flare_threshold - grade.lens_flare_threshold) * t;
        grade.chromatic_aberration +=
            (target.chromatic_aberration - grade.chromatic_aberration) * t;
        grade.temperature += (target.temperature - grade.temperature) * t;
        grade.tint += (target.tint - grade.tint) * t;
        grade.gamma += (target.gamma - grade.gamma) * t;
        grade.sharpen += (target.sharpen - grade.sharpen) * t;
        grade.lens_distortion += (target.lens_distortion - grade.lens_distortion) * t;
        for i in 0..3 {
            grade.lift[i] += (target.lift[i] - grade.lift[i]) * t;
            grade.gain[i] += (target.gain[i] - grade.gain[i]) * t;
            grade.shadows[i] += (target.shadows[i] - grade.shadows[i]) * t;
            grade.midtones[i] += (target.midtones[i] - grade.midtones[i]) * t;
            grade.highlights[i] += (target.highlights[i] - grade.highlights[i]) * t;
        }
        grade.wheel_gamma += (target.wheel_gamma - grade.wheel_gamma) * t;
        grade.auto_exposure += (target.auto_exposure - grade.auto_exposure) * t;
        grade.ssr += (target.ssr - grade.ssr) * t;
        grade.ssr_max_roughness += (target.ssr_max_roughness - grade.ssr_max_roughness) * t;
        grade.ao_radius += (target.ao_radius - grade.ao_radius) * t;
        grade.ao_intensity += (target.ao_intensity - grade.ao_intensity) * t;
        grade.gi += (target.gi - grade.gi) * t;
        grade.gi_radius += (target.gi_radius - grade.gi_radius) * t;
        grade.spot_bounce_reach += (target.spot_bounce_reach - grade.spot_bounce_reach) * t;
        grade.spot_bounce += (target.spot_bounce - grade.spot_bounce) * t;
        grade.exposure_min_ev += (target.exposure_min_ev - grade.exposure_min_ev) * t;
        grade.exposure_max_ev += (target.exposure_max_ev - grade.exposure_max_ev) * t;
        grade.chromatic_aberration_start +=
            (target.chromatic_aberration_start - grade.chromatic_aberration_start) * t;
        grade.lens_dirt += (target.lens_dirt - grade.lens_dirt) * t;
        grade.pixelation += (target.pixelation - grade.pixelation) * t;
        grade.outline += (target.outline - grade.outline) * t;
        grade.film_toe += (target.film_toe - grade.film_toe) * t;
        grade.film_shoulder += (target.film_shoulder - grade.film_shoulder) * t;
        grade.film_black_clip += (target.film_black_clip - grade.film_black_clip) * t;
        grade.film_white_clip += (target.film_white_clip - grade.film_white_clip) * t;
        if t > 0.5 {
            grade.spot_bounce_full_res=target.spot_bounce_full_res;
            grade.spot_bounce_dense_sources=target.spot_bounce_dense_sources;
            grade.spot_bounce_second=target.spot_bounce_second;
            grade.neutral_lut = target.neutral_lut;
            grade.filmic = target.filmic;
            grade.aces_sdr = target.aces_sdr;
        }
    }
}

#[test]
fn lens_dirt_and_pixelation_overrides_round_trip_and_blend() {
    use crate::viewport::DisplayGrade;

    let legacy: PostProcessSettings = serde_json::from_str(r#"{"bloom":0.8}"#).unwrap();
    assert!(legacy.lens_dirt.is_none() && legacy.pixelation.is_none() && legacy.outline.is_none());
    assert_eq!(legacy.apply(DisplayGrade::default()).lens_dirt, 0.);
    let overrides = PostProcessSettings {
        lens_dirt: Some(1.4),
        pixelation: Some(28.),
        outline: Some(0.8),
        ..Default::default()
    };
    assert!(overrides.valid() && !overrides.is_empty());
    assert_eq!(overrides, serde_json::from_value(serde_json::to_value(overrides).unwrap()).unwrap());
    let mut grade = DisplayGrade::default();
    overrides.blend_into(&mut grade, 0.5);
    assert_eq!((grade.lens_dirt, grade.pixelation, grade.outline), (0.7, 14., 0.4));
    assert!(!PostProcessSettings { lens_dirt: Some(2.01), ..Default::default() }.valid());
    assert!(!PostProcessSettings { pixelation: Some(-1.), ..Default::default() }.valid());
    assert!(!PostProcessSettings { outline: Some(1.01), ..Default::default() }.valid());
}

/// Procedural handheld camera motion. It is evaluated from authored time and
/// seed, so preview, PNG frames and MP4 subframe samples agree.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraShake {
    /// Eye sway amplitude in metres.
    #[serde(default = "default_shake_amplitude")]
    pub amplitude_m: f32,
    /// Yaw and pitch sway amplitude in degrees.
    #[serde(default = "default_shake_rotation")]
    pub rotation_deg: f32,
    /// Base oscillation rate in hertz.
    #[serde(default = "default_shake_frequency")]
    pub frequency_hz: f32,
    #[serde(default)]
    pub seed: u32,
}

fn default_shake_amplitude() -> f32 { 0.03 }
fn default_shake_rotation() -> f32 { 0.5 }
fn default_shake_frequency() -> f32 { 1.2 }

impl Default for CameraShake {
    fn default() -> Self {
        Self {
            amplitude_m: default_shake_amplitude(),
            rotation_deg: default_shake_rotation(),
            frequency_hz: default_shake_frequency(),
            seed: 0,
        }
    }
}

impl CameraShake {
    pub(crate) fn valid(self) -> bool {
        self.amplitude_m.is_finite() && (0. ..=2.).contains(&self.amplitude_m)
            && self.rotation_deg.is_finite() && (0. ..=30.).contains(&self.rotation_deg)
            && self.frequency_hz.is_finite() && (0.01..=20.).contains(&self.frequency_hz)
    }

    /// Bounded sum of incommensurate sines in roughly [-1, 1], driven only by
    /// the seed and channel so it is deterministic and frame-rate independent.
    fn noise(seed: u32, channel: u32, time: f32) -> f32 {
        let mut state = seed ^ channel.wrapping_mul(0x9E37_79B9);
        let mut sum = 0.;
        for (multiple, weight) in [(1.0_f32, 0.58_f32), (1.618, 0.29), (2.414, 0.13)] {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let phase = (state >> 8) as f32 / 16_777_216.0 * std::f32::consts::TAU;
            sum += weight * (std::f32::consts::TAU * multiple * time + phase).sin();
        }
        sum
    }

    pub(crate) fn apply(self, camera: &mut crate::viewport::OrbitCamera, seconds: f32) {
        if !seconds.is_finite() || (self.amplitude_m == 0. && self.rotation_deg == 0.) {
            return;
        }
        let t = seconds * self.frequency_hz;
        let (sy, cy) = camera.yaw.sin_cos();
        let (sp, cp) = camera.pitch.sin_cos();
        let back = Vec3::new(sy * cp, sp, cy * cp);
        let forward = -back;
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let right = if right.length_squared() > 0.5 { right } else { Vec3::X };
        let eye = camera.target + back * camera.distance;
        let sway = right * Self::noise(self.seed, 1, t)
            + Vec3::Y * Self::noise(self.seed, 2, t)
            + forward * Self::noise(self.seed, 3, t);
        let shaken_eye = eye + sway * self.amplitude_m;
        let rotation = self.rotation_deg.to_radians();
        let yaw = camera.yaw + rotation * Self::noise(self.seed, 4, t);
        let pitch = (camera.pitch + rotation * Self::noise(self.seed, 5, t)).clamp(-1.54, 1.54);
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let back = Vec3::new(sy * cp, sp, cy * cp);
        camera.yaw = yaw;
        camera.pitch = pitch;
        camera.target = shaken_eye - back * camera.distance;
    }
}

pub(crate) const CAMERA_EXPOSURE_RANGE: std::ops::RangeInclusive<f32> = -8. ..=8.;

fn default_focus_blur_scale() -> f32 { 1. }
fn is_default_focus_blur_scale(value: &f32) -> bool { *value == 1. }
fn default_shutter_angle() -> f32 { 180. }
fn is_default_shutter_angle(value: &f32) -> bool { (*value - 180.).abs() < 0.0001 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookAtTracking {
    pub enabled: bool,
    pub target: Option<usize>,
    /// Target-local offset, in project units (metres).
    pub offset: Vec3,
}

impl LookAtTracking {
    pub(crate) fn point(
        self,
        camera: usize,
        transform: impl FnOnce(usize) -> Option<Mat4>,
    ) -> Option<Vec3> {
        let target = self.target.filter(|&i| self.enabled && i != camera)?;
        let point = transform(target)?.transform_point3(self.offset);
        point.is_finite().then_some(point)
    }

    fn actor_removed(&mut self, index: usize) {
        self.target = self
            .target
            .and_then(|target| (target != index).then(|| target - usize::from(target > index)));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CineLens {
    pub sensor_width_mm: f32,
    pub sensor_height_mm: f32,
    pub min_focal_mm: f32,
    pub max_focal_mm: f32,
    pub squeeze: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unconstrained: bool,
}

impl Default for CineLens {
    fn default() -> Self {
        Self {
            sensor_width_mm: 23.76,
            sensor_height_mm: 13.365,
            min_focal_mm: 4.,
            max_focal_mm: 1000.,
            squeeze: 1.,
            unconstrained: false,
        }
    }
}

impl CineLens {
    fn valid(self) -> bool {
        (1. ..=100.).contains(&self.sensor_width_mm)
            && (1. ..=100.).contains(&self.sensor_height_mm)
            && (1. ..=2000.).contains(&self.min_focal_mm)
            && (self.min_focal_mm..=2000.).contains(&self.max_focal_mm)
            && (1. ..=3.).contains(&self.squeeze)
    }
    pub fn aspect(self) -> f32 {
        self.sensor_width_mm * self.squeeze / self.sensor_height_mm
    }
    pub fn gate_aspect(self) -> Option<f32> {
        (!self.unconstrained).then(|| self.aspect())
    }
    pub fn focal_length(self, vfov_deg: f32) -> f32 {
        self.sensor_height_mm / (2. * (vfov_deg.to_radians() * 0.5).tan())
    }
    pub fn vertical_fov(self, focal_mm: f32) -> f32 {
        let focal = focal_mm.clamp(self.min_focal_mm, self.max_focal_mm);
        (2. * (self.sensor_height_mm / (2. * focal)).atan())
            .to_degrees()
            .clamp(5., 170.)
    }
}

impl CameraSettings {
    /// Apply this camera's optional grade overrides to a resolved project grade.
    pub(crate) fn apply_post(self, grade: crate::viewport::DisplayGrade) -> crate::viewport::DisplayGrade {
        self.post.map_or(grade, |post| post.apply(grade))
    }

    /// Apply this camera's optional procedural shake at a sequence frame.
    pub(crate) fn with_shake(
        self,
        mut view: crate::viewport::OrbitCamera,
        frame: f32,
        fps: u32,
    ) -> crate::viewport::OrbitCamera {
        if let Some(shake) = self.shake {
            shake.apply(&mut view, frame / fps.max(1) as f32);
        }
        view
    }

    pub(crate) fn view_config(self, fallback: crate::viewport::ViewConfig) -> crate::viewport::ViewConfig {
        crate::viewport::ViewConfig {
            fov_deg: self.fov_deg,
            projection: self.orthographic_height_m.map_or(crate::viewport::Projection::Perspective,
                |height_m| crate::viewport::Projection::CameraOrthographic { height_m }),
            near_clip: self.near_clip_m.or(fallback.near_clip),
            far_clip: self.far_clip_m.or(fallback.far_clip),
            ..fallback
        }
    }

    /// Shared by editor previews and each movie subframe. No previous-frame state.
    pub(crate) fn orbit_view(
        self,
        index: usize,
        transform: Mat4,
        target_transform: impl FnOnce(usize) -> Option<Mat4>,
    ) -> Option<crate::viewport::OrbitCamera> {
        let eye = self.crane.map_or_else(
            || transform.w_axis.truncate(),
            |crane| transform.transform_point3(crane.local_offset()),
        );
        let target = self
            .look_at
            .and_then(|track| track.point(index, target_transform));
        let authored_forward = transform.transform_vector3(-Vec3::Z).try_normalize()?;
        let right = transform.transform_vector3(Vec3::X);
        let forward = target
            .map(|point| point - eye)
            .filter(|delta| delta.length_squared() > 1e-8)
            .and_then(Vec3::try_normalize)
            .unwrap_or(authored_forward);
        // Tracking replaces aim, not bank. Crane head offsets likewise leave bank intact.
        let authored_roll = target.and_then(|_| orbit_view_from_basis(eye, authored_forward, right, None, None)).map(|view| view.roll);
        orbit_view_from_basis(eye, forward, right, self.crane.map(|c| (c.head_yaw_deg, c.head_pitch_deg)), authored_roll)
    }

    pub(crate) fn tracking_focus_distance(
        self,
        index: usize,
        view: crate::viewport::OrbitCamera,
        target_transform: impl FnOnce(usize) -> Option<Mat4>,
    ) -> Option<f32> {
        let point = self.focus_tracking?.point(index, target_transform)?;
        let (eye, forward) = view.ray_for(1., glam::Vec2::ZERO, Default::default());
        // Depth of field is measured along the optical axis, not the diagonal
        // distance to an off-centre actor.
        let depth = (point - eye).dot(forward);
        (0.01..=10_000.).contains(&depth).then_some(depth)
    }

    pub(crate) fn with_tracking_focus(
        mut self,
        index: usize,
        view: crate::viewport::OrbitCamera,
        target_transform: impl FnOnce(usize) -> Option<Mat4>,
    ) -> Self {
        if let Some(depth) = self.tracking_focus_distance(index, view, target_transform) {
            self.focus_distance = depth;
        }
        self
    }

    pub(crate) fn focus_blur(self) -> Option<crate::viewport::FocusBlur> {
        if !self.depth_of_field || self.orthographic_height_m.is_some() {
            return None;
        }
        let lens = self.lens.unwrap_or_default();
        let focal = lens.focal_length(self.fov_deg) / 1000.;
        let sensor_height = lens.sensor_height_mm / 1000.;
        let normalized_radius = self.focus_blur_scale * focal * focal
            / (2. * self.aperture * (self.focus_distance - focal).max(0.001) * sensor_height);
        Some(crate::viewport::FocusBlur {
            focal_distance: self.focus_distance,
            normalized_radius,
        })
    }
}

#[cfg(test)]
#[test]
fn camera_focus_uses_optical_depth_and_falls_back_without_a_valid_target() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let extra = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
    let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    let target = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
    let Some(SceneActor::CineCamera(settings)) = &mut project.actors[camera].scene else {
        unreachable!()
    };
    settings.focus_distance = 7.;
    settings.focus_tracking = Some(LookAtTracking {
        enabled: true, target: Some(target), offset: -Vec3::Z,
    });
    project.save()?;
    let mut saved = Project::open(&project.root)?;
    let actor = &mut saved.actors[camera];
    let Some(SceneActor::CineCamera(settings)) = actor.scene else { unreachable!() };
    let view = settings.orbit_view(camera, Mat4::IDENTITY, |_| None).unwrap();
    let world = Mat4::from_translation(Vec3::new(3., 2., -4.));
    assert_eq!(settings.with_tracking_focus(camera, view, |_| Some(world)).focus_distance, 5.);
    assert_eq!(settings.with_tracking_focus(camera, view, |_| None).focus_distance, 7.);
    let behind = Mat4::from_translation(Vec3::Z * 4.);
    assert_eq!(settings.with_tracking_focus(camera, view, |_| Some(behind)).focus_distance, 7.);
    actor.remap_look_at_after_removal(extra);
    let Some(SceneActor::CineCamera(settings)) = actor.scene else { unreachable!() };
    assert_eq!(settings.focus_tracking.unwrap().target, Some(target - 1));
    actor.remap_look_at_after_removal(target - 1);
    let Some(SceneActor::CineCamera(settings)) = actor.scene else { unreachable!() };
    assert_eq!(settings.focus_tracking.unwrap().target, None);
    Ok(())
}

#[test]
fn look_at_roundtrips_and_handles_reindexing_and_degenerate_targets() -> Result<()> {
    use crate::viewport::ViewConfig;

    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let earlier = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
    let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    let target = project.place_scene_actor(SceneActorKind::Empty, Vec3::new(5., 1., -6.))?;
    let Some(SceneActor::CineCamera(settings)) = &mut project.actors[camera].scene else {
        unreachable!()
    };
    settings.look_at = Some(LookAtTracking {
        enabled: true,
        target: Some(target),
        offset: Vec3::Y,
    });
    let settings = *settings;
    project.save()?;
    let reopened = Project::open(dir.path())?;
    assert_eq!(
        reopened.actors[camera].scene,
        Some(SceneActor::CineCamera(settings))
    );
    let center = |view: crate::viewport::OrbitCamera| {
        view.ray_for(1., glam::Vec2::ZERO, ViewConfig::default()).1
    };
    let eye = Mat4::IDENTITY;
    let target_tf = Mat4::from_rotation_translation(
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        project.actors[target].position,
    );
    let tracked = settings
        .orbit_view(camera, eye, |i| (i == target).then_some(target_tf))
        .unwrap();
    assert!(center(tracked).abs_diff_eq(Vec3::new(4., 1., -6.).normalize(), 1e-5));
    let vertical = settings
        .orbit_view(camera, eye, |_| Some(Mat4::IDENTITY))
        .unwrap();
    assert!(center(vertical).dot(Vec3::Y) > 0.99999);
    let coincident = Mat4::from_translation(-Vec3::Y);
    let fallback = settings
        .orbit_view(camera, eye, |_| Some(coincident))
        .unwrap();
    assert!(center(fallback).abs_diff_eq(-Vec3::Z, 1e-6));
    let old_camera = &mut project.actors[camera];
    old_camera.remap_look_at_after_removal(earlier);
    let Some(SceneActor::CineCamera(remapped)) = old_camera.scene else {
        unreachable!()
    };
    assert_eq!(remapped.look_at.unwrap().target, Some(target - 1));
    old_camera.remap_look_at_after_removal(target - 1);
    let Some(SceneActor::CineCamera(cleared)) = old_camera.scene else {
        unreachable!()
    };
    assert_eq!(cleared.look_at.unwrap().target, None);
    assert!(center(
        cleared
            .orbit_view(camera - 1, eye, |_| panic!("removed target"))
            .unwrap()
    )
    .abs_diff_eq(-Vec3::Z, 1e-6));
    Ok(())
}

impl SceneActor {
    pub(crate) fn cine_lens(&self) -> Option<CineLens> {
        match self {
            Self::CineCamera(settings) => settings.lens,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightSettings {
    /// Preview-light multiplier; not a photometric lumen or lux measure.
    pub intensity: f32,
    pub color: [f32; 3],
    pub range: f32,
    /// Outer cone angle, in degrees, from light axis to the edge.
    pub cone_deg: f32,
    /// Optional full-brightness half-angle for spotlights; absent preserves legacy falloff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot_inner_cone_deg: Option<f32>,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub atmosphere_sun: bool,
    /// None preserves the legacy atmosphere-sun shadow selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_shadows: Option<bool>,
    /// Directional full angle (degrees), or spotlight source radius (metres).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_source_size: Option<f32>,
    /// Length of the screen-space contact ray in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_shadow_length: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_kelvin: Option<f32>,
    /// Point/spot only. Missing or disabled keeps the original relative light response.
    #[serde(default, skip_serializing_if = "is_false")]
    pub inverse_square_falloff: bool,
}

impl LightSettings {
    // The direct shader and static room bake store pi-scaled BRDF response.
    // For a point source, irradiance on-axis at 1 m is W / (4 pi).
    // A spot masks the same sphere without concentrating its full power.
    const WATTS_PER_UNIT: f32 = 4. * std::f32::consts::PI * std::f32::consts::PI;
    pub(crate) const MAX_SOURCE_WATTS: f32 = 1000. * Self::WATTS_PER_UNIT;

    pub(crate) fn source_watts(self) -> f32 {
        self.intensity * Self::WATTS_PER_UNIT
    }

    pub(crate) fn intensity_from_watts(watts: f32) -> f32 {
        (watts / Self::WATTS_PER_UNIT).clamp(0., 1000.)
    }

    pub(crate) fn legacy_spot_inner_cone_deg(self) -> f32 {
        let outer = self.cone_deg.to_radians().cos();
        (outer + 0.24 * (1. - outer)).acos().to_degrees()
    }

    pub(crate) fn spot_inner_cone_cos(self) -> Option<f32> {
        self.spot_inner_cone_deg.map(|angle| angle.clamp(0., self.cone_deg).to_radians().cos())
    }

    pub(crate) fn clamp_spot_inner_cone(&mut self) {
        if let Some(angle) = self.spot_inner_cone_deg.as_mut() {
            *angle = angle.min(self.cone_deg);
        }
    }

    pub fn effective_color(self) -> [f32; 3] {
        let Some(k) = self.temperature_kelvin else {
            return self.color;
        };
        let neutral = Vec3::ONE;
        let tint = if k < 6500. {
            neutral.lerp(
                Vec3::new(1., 0.30, 0.045),
                ((6500. - k) / 5000.).clamp(0., 1.),
            )
        } else {
            neutral.lerp(
                Vec3::new(0.50, 0.69, 1.),
                ((k - 6500.) / 13500.).clamp(0., 1.),
            )
        };
        (Vec3::from_array(self.color) * tint).to_array()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CloudSettings {
    pub coverage: f32,
    pub opacity: f32,
    pub altitude: f32,
    pub thickness: f32,
    pub wind_speed: f32,
    pub wind_heading_deg: f32,
}

impl CloudSettings {
    pub(crate) const THICKNESS_METRES: std::ops::RangeInclusive<f32> = 5. ..=10_000.;
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            coverage: 0.56,
            opacity: 0.9,
            altitude: 110.,
            thickness: 55.,
            wind_speed: 9.,
            wind_heading_deg: 32.,
        }
    }
}

#[test]
fn extended_cloud_layer_height_survives_project_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let index = project.place_scene_actor(SceneActorKind::VolumetricCloud, Vec3::ZERO)?;
    let Some(SceneActor::VolumetricCloud(cloud)) = &mut project.actors[index].scene else {
        unreachable!()
    };
    cloud.thickness = 10_000.;
    let expected = *cloud;
    project.save()?;
    let reopened = Project::open(&project.root)?;
    assert_eq!(reopened.actors[index].scene, Some(SceneActor::VolumetricCloud(expected)));
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FogSettings {
    pub density: f32,
    pub color: [f32; 3],
    pub falloff: f32,
    // Off for existing projects; the legacy height fog is unchanged.
    #[serde(default, skip_serializing_if = "scattering_is_off")]
    pub spotlight_scattering: f32,
    #[serde(default, skip_serializing_if = "scattering_is_off")]
    pub sun_scattering: f32,
}

fn scattering_is_off(value: &f32) -> bool { *value == 0. }

#[cfg(test)]
#[test]
fn legacy_height_fog_loads_with_spotlight_scattering_off() -> Result<()> {
    let mut fog: FogSettings = serde_json::from_str(
        r#"{"density":0.04,"color":[0.5,0.6,0.7],"falloff":0.2}"#,
    )?;
    assert_eq!(fog.spotlight_scattering, 0.);
    assert!(!serde_json::to_string(&fog)?.contains("spotlight_scattering"));
    assert_eq!(fog.sun_scattering, 0.);
    assert!(!serde_json::to_string(&fog)?.contains("sun_scattering"));
    fog.sun_scattering = 1.25;
    fog.spotlight_scattering = 1.5;
    assert_eq!(serde_json::from_str::<FogSettings>(&serde_json::to_string(&fog)?)?, fog);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtmosphereSettings {
    pub color: [f32; 3],
    pub strength: f32,
    #[serde(default = "legacy_aerial_haze")]
    pub aerial_haze: f32,
    #[serde(default = "legacy_aerial_start_m")]
    pub aerial_start_m: f32,
}

fn legacy_aerial_haze() -> f32 { 1. }
fn legacy_aerial_start_m() -> f32 { 12. }

#[cfg(test)]
#[test]
fn atmosphere_aerial_controls_preserve_legacy_and_explicit_zero() -> Result<()> {
    let mut sky: AtmosphereSettings =
        serde_json::from_str(r#"{"color":[0.41,0.60,0.83],"strength":1.0}"#)?;
    assert_eq!((sky.aerial_haze, sky.aerial_start_m), (1., 12.));
    sky.aerial_haze = 0.;
    sky.aerial_start_m = 35.;
    let reopened: AtmosphereSettings = serde_json::from_slice(&serde_json::to_vec(&sky)?)?;
    assert_eq!(reopened, sky);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeSettings {
    /// Full local-space size (not a radius or half extent).
    pub size: Vec3,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_lighting: bool,
    /// Allow static skylight through unoccluded openings when baking this room.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_sky: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_spatial_diffuse: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_probe_visibility: bool,
    /// Opt-in longer static diffuse paths; existing room bakes remain unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_extended_bounces: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_reflection_depth: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) room_reflection_high_detail: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unbound: bool,
    #[serde(default)]
    pub priority: f32,
    #[serde(default = "default_volume_blend_weight")]
    pub blend_weight: f32,
    #[serde(default)]
    pub blend_radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<PostProcessSettings>,
}

fn default_volume_blend_weight() -> f32 { 1.0 }

impl VolumeSettings {
    /// Returns blend influence (0..=blend_weight) for a world point given this actor's world transform.
    pub fn influence_at(&self, world: glam::Vec3, actor_transform: glam::Mat4) -> f32 {
        let w = self.blend_weight.clamp(0.0, 1.0);
        if w <= 0.0 { return 0.0; }
        if self.unbound { return w; }
        let local = actor_transform.inverse().transform_point3(world);
        if !local.is_finite() { return 0.0; }
        let half = self.size * 0.5;
        let nearest = local.clamp(-half, half);
        // The box is authored in local units but Blend Radius is in metres.
        let outside = actor_transform.transform_vector3(local - nearest).length();
        if outside <= 0.0 { return w; }
        if self.blend_radius <= 0.0 { return 0.0; }
        let t = (1.0 - (outside / self.blend_radius)).clamp(0.0, 1.0);
        w * t * t * (3.0 - 2.0 * t)
    }
}

/// Layer the authored camera and the visible volumes in the same order in
/// every preview and the export. Callers pass their evaluated scene effects.
pub(crate) fn resolve_post_grade<'a>(
    project: crate::viewport::DisplayGrade,
    shot: Option<CameraSettings>,
    eye: Vec3,
    actors: impl IntoIterator<Item = (&'a Actor, glam::Mat4)>,
) -> crate::viewport::DisplayGrade {
    let mut grade = shot.map_or(project, |settings| settings.apply_post(project));
    let mut volumes: Vec<_> = actors.into_iter().filter_map(|(actor, world)| {
        let Some(SceneActor::Volume(volume)) = actor.scene else { return None; };
        let post = volume.post?;
        let weight = volume.influence_at(eye, world);
        (weight > 0.).then_some((volume.priority, weight, post))
    }).collect();
    // Stable sort preserves scene order when two volumes have equal priority.
    volumes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, weight, post) in volumes {
        post.blend_into(&mut grade, weight);
    }
    grade
}

#[cfg(test)]
#[test]
fn volume_blend_radius_is_in_world_metres() -> anyhow::Result<()> {
    let SceneActor::Volume(mut volume) = SceneActorKind::Volume.settings() else {
        unreachable!();
    };
    volume.size = Vec3::splat(2.);
    volume.blend_radius = 2.;
    volume.unbound = false;
    let scale = glam::Mat4::from_scale(Vec3::new(3., 2., 1.));
    for (x, expected) in [(3., 1.), (4., 0.5), (5., 0.)] {
        let actual = volume.influence_at(Vec3::new(x, 0., 0.), scale);
        assert!((actual - expected).abs() < 1e-6, "x={x}: {actual} != {expected}");
    }
    assert_eq!(volume.influence_at(Vec3::ZERO, glam::Mat4::ZERO), 0.);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "settings",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum SceneActor {
    Empty,
    Camera(CameraSettings),
    CineCamera(CameraSettings),
    DirectionalLight(LightSettings),
    PointLight(LightSettings),
    SpotLight(LightSettings),
    RectLight(LightSettings),
    SkyLight(LightSettings),
    HeightFog(FogSettings),
    SkyAtmosphere(AtmosphereSettings),
    VolumetricCloud(CloudSettings),
    WaterLake(crate::water::Lake),
    ParticleEmitter(crate::particles::Emitter),
    Volume(VolumeSettings),
    LevelSequence,
}

impl SceneActor {
    pub const fn kind(self) -> SceneActorKind {
        match self {
            Self::Empty => SceneActorKind::Empty,
            Self::Camera(_) => SceneActorKind::Camera,
            Self::CineCamera(_) => SceneActorKind::CineCamera,
            Self::DirectionalLight(_) => SceneActorKind::DirectionalLight,
            Self::PointLight(_) => SceneActorKind::PointLight,
            Self::SpotLight(_) => SceneActorKind::SpotLight,
            Self::RectLight(_) => SceneActorKind::RectLight,
            Self::SkyLight(_) => SceneActorKind::SkyLight,
            Self::HeightFog(_) => SceneActorKind::HeightFog,
            Self::SkyAtmosphere(_) => SceneActorKind::SkyAtmosphere,
            Self::VolumetricCloud(_) => SceneActorKind::VolumetricCloud,
            Self::WaterLake(_) => SceneActorKind::WaterLake,
            Self::ParticleEmitter(_) => SceneActorKind::ParticleEmitter,
            Self::Volume(_) => SceneActorKind::Volume,
            Self::LevelSequence => SceneActorKind::LevelSequence,
        }
    }

    pub fn environment_member(self) -> bool {
        matches!(
            self,
            Self::DirectionalLight(_)
                | Self::HeightFog(_)
                | Self::SkyAtmosphere(_)
                | Self::SkyLight(_)
                | Self::VolumetricCloud(_)
        )
    }

    pub fn valid(self) -> bool {
        let color = |v: [f32; 3]| v.into_iter().all(|c| (0.0..=1.).contains(&c));
        match self {
            Self::Empty | Self::LevelSequence => true,
            Self::Camera(c) | Self::CineCamera(c) => {
                (5.0..=170.).contains(&c.fov_deg)
                    && (0.7..=64.).contains(&c.aperture)
                    && (0.01..=100_000.).contains(&c.focus_distance)
                    && (1. ..=24.).contains(&c.focus_blur_scale)
                    && c.orthographic_height_m.is_none_or(|height| (0.01..=100_000.).contains(&height))
                    && c.near_clip_m.is_none_or(|near| (0.001..=10.).contains(&near))
                    && c.far_clip_m.is_none_or(|far| (0.1..=1_000_000.).contains(&far))
                    && c.near_clip_m.zip(c.far_clip_m).is_none_or(|(n, f)| n < f)
                    && c.exposure_ev.is_none_or(|ev| CAMERA_EXPOSURE_RANGE.contains(&ev))
                    && c.lens.is_none_or(CineLens::valid)
                    && c.post.is_none_or(crate::project::PostProcessSettings::valid)
                    && c.shake.is_none_or(crate::project::CameraShake::valid)
                    && c.crane.is_none_or(crate::project::CameraCrane::valid)
                    && [c.look_at, c.focus_tracking].into_iter().flatten().all(|track| {
                        track.offset.is_finite() && track.offset.abs().max_element() <= 10_000.
                    })
            }
            Self::DirectionalLight(l)
            | Self::PointLight(l)
            | Self::SpotLight(l)
            | Self::RectLight(l)
            | Self::SkyLight(l) => {
                (0.0..=1000.).contains(&l.intensity)
                    && color(l.color)
                    && (!l.inverse_square_falloff || matches!(self, Self::PointLight(_) | Self::SpotLight(_)))
                    && l.temperature_kelvin
                        .is_none_or(|k| (1500. ..=20_000.).contains(&k))
                    && l.shadow_source_size.is_none_or(|value| {
                        let max = if matches!(self, Self::DirectionalLight(_)) { 12. } else { 1. };
                        (0. ..=max).contains(&value)
                    })
                    && l.contact_shadow_length.is_none_or(|value| (0. ..=1.).contains(&value))
                    && (0.05..=10_000.).contains(&l.range)
                    && (1.0..=89.).contains(&l.cone_deg)
                    && l.spot_inner_cone_deg.is_none_or(|angle| {
                        matches!(self, Self::SpotLight(_)) && (0. ..=l.cone_deg).contains(&angle)
                    })
                    && (0.01..=10_000.).contains(&l.width)
                    && (0.01..=10_000.).contains(&l.height)
            }
            Self::HeightFog(f) => {
                color(f.color)
                    && (0.0..=2.).contains(&f.density)
                    && (0.0..=10.).contains(&f.falloff)
                    && (0.0..=4.).contains(&f.sun_scattering)
            }
            Self::SkyAtmosphere(s) => color(s.color) && (0.0..=4.).contains(&s.strength),
            Self::VolumetricCloud(c) => {
                (0.0..=1.).contains(&c.coverage)
                    && (0.0..=1.).contains(&c.opacity)
                    && (5. ..=5000.).contains(&c.altitude)
                    && CloudSettings::THICKNESS_METRES.contains(&c.thickness)
                    && (0. ..=150.).contains(&c.wind_speed)
                    && (-360. ..=360.).contains(&c.wind_heading_deg)
            }
            Self::WaterLake(lake) => lake.valid(),
            Self::ParticleEmitter(e) => e.valid(),
            Self::Volume(v) => {
                v.size.is_finite()
                    && v.size.min_element() >= 0.01
                    && v.size.max_element() <= 10_000.
                    && v.priority.is_finite()
                    && (0.0..=1.0).contains(&v.blend_weight)
                    && v.blend_radius.is_finite()
                    && v.blend_radius >= 0.0
                    && v.post.is_none_or(PostProcessSettings::valid)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mobility {
    #[default]
    Static,
    Movable,
}

impl Mobility {
    fn is_static(&self) -> bool {
        *self == Self::Static
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub name: String,
    pub asset: usize,
    pub position: Vec3,
    pub rotation: Vec3,
    pub scale: f32,
    #[serde(default = "unit_scale_axes", skip_serializing_if = "is_unit_scale_axes")]
    pub(crate) scale_axes: Vec3,
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Mobility::is_static")]
    pub mobility: Mobility,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) outliner_folder: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) outliner_order: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_tint: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<crate::physics::PhysicsSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<crate::rig::Playback>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation_sections: Vec<crate::rig::Section>,
    #[serde(default, skip_serializing_if = "crate::mouth::Keys::is_empty")]
    pub mouth_keys: crate::mouth::Keys,
    #[serde(default, skip_serializing_if = "crate::mouth::FaceKeys::is_empty")]
    pub(crate) face_keys: crate::mouth::FaceKeys,
    #[serde(default, skip_serializing_if = "crate::mouth::RawMorphKeys::is_empty")]
    pub(crate) raw_morph_keys: crate::mouth::RawMorphKeys,
    #[serde(default, skip_serializing_if = "crate::rig::face_bones::Keys::is_empty")]
    pub(crate) face_bone_keys: crate::rig::face_bones::Keys,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) eye_motion: Option<crate::rig::face_bones::EyeMotion>,
    #[serde(default, skip_serializing_if = "crate::rig::body_pose::Keys::is_empty")]
    pub(crate) body_pose_keys: crate::rig::body_pose::Keys,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) smooth_face: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) spring_bones: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) landscape_foot_ik: bool,
    #[serde(default, skip_serializing_if = "crate::pose_ik::HandKeys::is_empty")]
    pub left_hand_keys: crate::pose_ik::HandKeys,
    #[serde(default, skip_serializing_if = "crate::pose_ik::HandKeys::is_empty")]
    pub(crate) left_hand_pole_keys: crate::pose_ik::HandKeys,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) left_hand_ik_blend: std::collections::BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "crate::pose_ik::HandKeys::is_empty")]
    pub(crate) right_hand_keys: crate::pose_ik::HandKeys,
    #[serde(default, skip_serializing_if = "crate::pose_ik::HandKeys::is_empty")]
    pub(crate) right_hand_pole_keys: crate::pose_ik::HandKeys,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) right_hand_ik_blend: std::collections::BTreeMap<u32, f32>,
    #[serde(default, skip_serializing_if = "crate::pose_ik::FootKeys::is_empty")]
    pub(crate) foot_keys: crate::pose_ik::FootKeys,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) foot_target_keys: std::collections::BTreeMap<crate::pose_ik::Foot, crate::pose_ik::HandKeys>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) foot_pole_keys: std::collections::BTreeMap<crate::pose_ik::Foot, crate::pose_ik::HandKeys>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) foot_ik_blend: std::collections::BTreeMap<crate::pose_ik::Foot, std::collections::BTreeMap<u32, f32>>,
    #[serde(default, skip_serializing_if = "crate::sequence::LensKeys::is_empty")]
    pub lens_keys: crate::sequence::LensKeys,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<SceneActor>,
    #[serde(default, skip_serializing_if = "ActorWorldMeta::is_empty")]
    pub(crate) world: ActorWorldMeta,
}

pub(crate) fn unit_scale_axes() -> Vec3 {
    Vec3::ONE
}

pub(crate) fn is_unit_scale_axes(axes: &Vec3) -> bool {
    *axes == Vec3::ONE
}

pub(crate) fn valid_scale_axes(axes: Vec3) -> bool {
    axes.is_finite() && axes.min_element() >= 1e-6 && axes.max_element() <= 1.000001e6
}

pub(crate) fn effective_scale(uniform: f32, axes: Vec3) -> Vec3 {
    (uniform * axes).clamp(Vec3::splat(0.001), Vec3::splat(1000.))
}

impl Actor {
    pub(crate) fn spawn_visible(&self, frame: u32) -> bool {
        self.world
            .spawn_window
            .is_none_or(|[s, e]| frame >= s && frame <= e)
    }

    pub(crate) fn effective_scale(&self) -> Vec3 {
        effective_scale(self.scale, self.scale_axes)
    }

    pub(crate) fn set_effective_scale(&mut self, scale: Vec3) {
        for i in 0..3 {
            if self.effective_scale()[i] != scale[i] {
                self.set_axis_scale(i, scale[i]);
            }
        }
    }

    pub(crate) fn set_axis_scale(&mut self, axis: usize, scale: f32) {
        self.scale_axes[axis] = scale.clamp(0.001, 1000.) / self.scale;
    }

    pub(crate) fn scene_at(&self, frame: f32) -> Option<SceneActor> {
        self.scene.map(|scene| match scene {
            SceneActor::CineCamera(settings) => {
                SceneActor::CineCamera(self.lens_keys.evaluate(settings, frame))
            }
            other => other,
        })
    }

    pub(crate) fn remap_look_at_after_removal(&mut self, index: usize) {
        if let Some(SceneActor::Camera(camera) | SceneActor::CineCamera(camera)) = &mut self.scene {
            for tracking in [&mut camera.look_at, &mut camera.focus_tracking]
                .into_iter().filter_map(Option::as_mut)
            {
                tracking.actor_removed(index);
            }
        }
    }

    pub(crate) fn rig_sample(
        &self,
        rig: &crate::rig::Rig,
        frame: f32,
        fps: u32,
    ) -> crate::rig::Sample {
        self.rig_sample_from(rig, frame, fps, |at| {
            rig.sample(self.playback, &self.animation_sections, at, fps)
        })
    }

    pub(crate) fn rig_sample_from(
        &self, rig: &crate::rig::Rig, frame: f32, fps: u32,
        base_at: impl Fn(f32) -> crate::rig::Sample,
    ) -> crate::rig::Sample {
        let mut sample = base_at(frame);
        sample.mouth = crate::mouth::sample(&self.mouth_keys, frame);
        self.apply_face_animation(&mut sample, rig, frame, fps, None);
        for (&slot, keys) in &self.raw_morph_keys {
            if slot < sample.raw.len() {
                sample.raw[slot] = crate::mouth::sample_raw(keys, frame);
            }
        }
        for (&channel, keys) in &self.face_bone_keys {
            sample.face_angles[channel as usize] = crate::mouth::face_value(keys, frame, true);
        }
        sample.body_offsets = crate::rig::body_pose::offsets(&self.body_pose_keys, frame);
        if self.spring_bones {
            sample.spring_history = rig.spring_history(&self.body_pose_keys, frame, fps, &base_at);
        }
        sample.left_hand = crate::pose_ik::sample_hand(&self.left_hand_keys, frame);
        sample.left_hand_pole = crate::pose_ik::sample_hand(&self.left_hand_pole_keys, frame);
        sample.left_hand_ik_blend = {
            let keys = &self.left_hand_ik_blend;
            if keys.is_empty() { 1.0 } else {
                let f = frame.max(0.0);
                let k0 = f.floor() as u32;
                let k1 = f.ceil() as u32;
                let a = keys.range(..=k0).next_back().map(|(_,v)|*v).or_else(|| keys.values().next().copied()).unwrap_or(1.0);
                let b = keys.range(k1..).next().map(|(_,v)|*v).or_else(|| keys.values().next_back().copied()).unwrap_or(a);
                if k0==k1 { a } else { a + (b-a) * (f-k0 as f32) }
            }
        };
        sample.right_hand = crate::pose_ik::sample_hand(&self.right_hand_keys, frame);
        sample.right_hand_pole = crate::pose_ik::sample_hand(&self.right_hand_pole_keys, frame);
        sample.right_hand_ik_blend = {
            let keys = &self.right_hand_ik_blend;
            if keys.is_empty() { 1.0 } else {
                let f = frame.max(0.0);
                let k0 = f.floor() as u32;
                let k1 = f.ceil() as u32;
                let a = keys.range(..=k0).next_back().map(|(_,v)|*v).or_else(|| keys.values().next().copied()).unwrap_or(1.0);
                let b = keys.range(k1..).next().map(|(_,v)|*v).or_else(|| keys.values().next_back().copied()).unwrap_or(a);
                if k0==k1 { a } else { a + (b-a) * (f-k0 as f32) }
            }
        };
        sample
    }

    /// Set the authored face weights with either deterministic timeline blink or
    /// an explicit editor-only eyelid preview. Body, mouth, gaze and keys stay untouched.
    pub(crate) fn apply_face_animation(
        &self, sample: &mut crate::rig::Sample, rig: &crate::rig::Rig,
        frame: f32, fps: u32, blink_preview: Option<f32>,
    ) {
        sample.face.fill(0.);
        for (&face, keys) in &self.face_keys {
            sample.face[face.slot()] = crate::mouth::face_value(keys, frame, self.smooth_face);
        }
        let auto_blink = blink_preview.unwrap_or_else(|| self.eye_motion.map_or(0., |eye| eye.blink_weight(frame, fps)));
        if auto_blink > 0. {
            use crate::mouth::Face::*;
            for channel in if rig.supports_face(Blink) { [Some(Blink), None] }
                else { [Some(BlinkLeft), Some(BlinkRight)] }.into_iter().flatten()
            {
                if rig.supports_face(channel) {
                    let weight = &mut sample.face[channel.slot()];
                    *weight = weight.max(auto_blink);
                }
            }
        }
        if self.smooth_face || auto_blink > 0. {
            rig.blink_rules.apply(&mut sample.face, &rig.binary_morphs);
        }
    }

    /// Evaluate the same authored body, face and IK layers at any timeline time.
    /// The caller supplies its resolved world transform (including preview-only overrides).
    pub(crate) fn evaluated_rig_sample(
        &self,
        rig: &crate::rig::Rig,
        frame: f32,
        fps: u32,
        world: impl FnOnce() -> Mat4,
    ) -> crate::rig::Sample {
        let mut sample = self.rig_sample(rig, frame, fps);
        self.apply_foot_plants(&mut sample, frame, world);
        sample
    }

    /// Lens target from the evaluated head/eyes, before camera-gaze feedback.
    /// Keep axes in actor space so the focus offset keeps its usual meaning.
    pub(crate) fn portrait_focus_transform(
        &self, rig: Option<&crate::rig::Rig>, frame: f32, fps: u32, world: Mat4,
    ) -> Mat4 {
        let Some(rig) = rig.filter(|rig| self.visible && rig.has_portrait_anchor()) else { return world };
        let sample = self.evaluated_rig_sample(rig, frame, fps, || world);
        let Some(point) = rig.portrait_anchor(sample).map(|p| world.transform_point3(p))
            .filter(|p| p.is_finite()) else { return world };
        Mat4 { w_axis: point.extend(1.), ..world }
    }

    /// As above, with the actual perspective/ortho camera eye for bone gaze.
    pub(crate) fn evaluated_rig_sample_for_eye(
        &self, rig: &crate::rig::Rig, frame: f32, fps: u32,
        world: impl FnOnce() -> Mat4, eye: Vec3,
    ) -> crate::rig::Sample {
        let world = world();
        let mut sample = self.evaluated_rig_sample(rig, frame, fps, || world);
        self.apply_camera_gaze(rig, &mut sample, world, eye);
        sample
    }

    pub(crate) fn apply_camera_gaze(
        &self, rig: &crate::rig::Rig, sample: &mut crate::rig::Sample, world: Mat4, eye: Vec3,
    ) {
        let Some(motion) = self.eye_motion.filter(|motion| motion.camera && motion.strength > 0.)
            .filter(|_| rig.face_bones.supports_camera_gaze())
        else { return; };
        let target = world.inverse().transform_point3(eye);
        if target.is_finite() {
            sample.eye_target = Some((target, motion.strength));
        }
    }

    pub(crate) fn authored_transform(
        &self,
        pose: Option<crate::sequence::Pose>,
        procedural: Option<&crate::blueprint::Adjustment>,
    ) -> Mat4 {
        if pose.is_none() && procedural.is_none() {
            return self.transform();
        }
        let mut actor = self.clone();
        if let Some(pose) = pose {
            pose.apply(&mut actor);
        }
        if let Some(procedural) = procedural {
            procedural.apply(&mut actor);
        }
        actor.transform()
    }

    pub(crate) fn apply_foot_plants(
        &self,
        sample: &mut crate::rig::Sample,
        frame: f32,
        world: impl FnOnce() -> Mat4,
    ) {
        use crate::pose_ik::{Foot, foot_contact, valid_target};
        let contacts = Foot::ALL.map(|foot| foot_contact(&self.foot_keys, foot, frame));
        let has_target = Foot::ALL.into_iter().any(|f| self.foot_target_keys.get(&f).is_some_and(|k| !k.is_empty()) || self.foot_pole_keys.get(&f).is_some_and(|k| !k.is_empty()) || self.foot_ik_blend.get(&f).is_some_and(|k| !k.is_empty()));
        if contacts.iter().all(Option::is_none) && !has_target { return; }
        let world = world();
        let inverse = world.inverse();
        if inverse.is_finite() {
            let model_rotation = crate::rig::similarity_rotation(world).map(|q| q.conjugate());
            sample.foot_targets = contacts.map(|contact| {
                let mut contact = contact?;
                contact.position = inverse.transform_point3(contact.position);
                contact.rotation = contact.rotation.zip(model_rotation).map(|(q, inv)| (inv * q).normalize());
                valid_target(contact.position).then_some(contact)
            });
            for foot in Foot::ALL {
                let slot = foot.slot();
                if let Some(keys) = self.foot_target_keys.get(&foot) {
                    if let Some(target) = crate::pose_ik::sample_hand(keys, frame) {
                        let p = inverse.transform_point3(target);
                        if valid_target(p) {
                            let existing = sample.foot_targets[slot].unwrap_or(crate::pose_ik::FootContact { position: p, rotation: None, toe_local: None, weight: 1.0 });
                            sample.foot_targets[slot] = Some(crate::pose_ik::FootContact { position: p, rotation: existing.rotation, toe_local: existing.toe_local, weight: 1.0 });
                        }
                    }
                }
                if let Some(keys) = self.foot_pole_keys.get(&foot) {
                    if let Some(pole) = crate::pose_ik::sample_hand(keys, frame) {
                        let p = inverse.transform_point3(pole);
                        if valid_target(p) { sample.foot_poles[slot] = Some(p); }
                    }
                }
                if let Some(keys) = self.foot_ik_blend.get(&foot) {
                    if !keys.is_empty() {
                        let f = frame.max(0.0);
                        let k0 = f.floor() as u32;
                        let k1 = f.ceil() as u32;
                        let a = keys.range(..=k0).next_back().map(|(_,v)|*v).or_else(|| keys.values().next().copied()).unwrap_or(1.0);
                        let b = keys.range(k1..).next().map(|(_,v)|*v).or_else(|| keys.values().next_back().copied()).unwrap_or(a);
                        sample.foot_ik_blend[slot] = if k0==k1 { a } else { a + (b-a) * (f-k0 as f32) };
                    }
                }
            }
        }
    }

    pub(crate) fn has_skeletal_animation(&self) -> bool {
        self.playback.is_some()
            || !self.animation_sections.is_empty()
            || !self.mouth_keys.is_empty()
            || !self.face_keys.is_empty()
            || !self.raw_morph_keys.is_empty()
            || !self.face_bone_keys.is_empty()
            || self.eye_motion.is_some_and(|motion| motion.blink || motion.camera)
            || !self.body_pose_keys.is_empty()
            || !self.left_hand_keys.is_empty()
            || !self.left_hand_pole_keys.is_empty()
            || !self.left_hand_ik_blend.is_empty()
            || !self.right_hand_keys.is_empty()
            || !self.right_hand_pole_keys.is_empty()
            || !self.right_hand_ik_blend.is_empty()
            || self.spring_bones
            || self.landscape_foot_ik
            || !self.foot_keys.is_empty()
            || !self.foot_target_keys.is_empty()
            || !self.foot_pole_keys.is_empty()
            || !self.foot_ik_blend.is_empty()
    }

    pub fn is_camera(&self) -> bool {
        matches!(
            self.scene,
            Some(SceneActor::Camera(_) | SceneActor::CineCamera(_))
        )
    }

    pub fn transform(&self) -> Mat4 {
        let r = self.rotation.to_array().map(f32::to_radians);
        Mat4::from_scale_rotation_translation(
            self.effective_scale(),
            Quat::from_euler(glam::EulerRot::XYZ, r[0], r[1], r[2]),
            self.position,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Starter {
    Outdoor,
    Blank,
    Basic,
}

/// Stable recipe identifiers. Keep these names and geometry stable for existing projects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Builtin {
    Landscape,
    Stage,
    SceneProxy,
}

impl Builtin {
    fn file(self) -> &'static str {
        match self {
            Self::Landscape => "starter-landscape-v1",
            Self::Stage => "starter-stage-v1",
            Self::SceneProxy => "scene-actor-proxy-v1",
        }
    }

    fn asset(self, name: String, terrain: Option<&landscape::Terrain>) -> Asset {
        let mesh = match self {
            Self::Landscape => terrain.expect("initialized terrain").mesh(),
            Self::Stage => landscape::stage(),
            Self::SceneProxy => Mesh::default(),
        };
        Asset {
            name,
            file: self.file().to_owned(),
            mesh,
            builtin: Some(self),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone)]
pub struct Asset {
    pub name: String,
    pub file: String,
    pub mesh: Mesh,
    pub builtin: Option<Builtin>,
}

fn set_bvh_name(mesh: &mut crate::mesh::Mesh, filename: &str) {
    let name = std::path::Path::new(filename).file_stem().unwrap_or_default().to_string_lossy();
    mesh.name = name.to_string();
    if let Some(rig) = &mut mesh.rig {
        if let Some(clip) = std::sync::Arc::make_mut(rig).clips.first_mut() {
            clip.name = name.into_owned();
        }
    }
}

impl Asset {
    pub(crate) fn animation_only(&self) -> bool {
        self.mesh.rig.as_ref().is_some_and(|rig| rig.animation_only())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    assets: Vec<AssetRef>,
    actors: Vec<Actor>,
    #[serde(default, skip_serializing_if = "is_false")]
    external_actors: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    external_actor_snapshot: Option<ExternalActorSnapshot>,
    #[serde(default, skip_serializing_if = "WorldMetadata::is_empty")]
    world: WorldMetadata,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retargeted: Vec<RetargetRecipe>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    outliner_folders: Vec<OutlinerFolder>,
    #[serde(default)]
    sequence: Sequence,
    #[serde(default, skip_serializing_if = "Blueprint::is_empty")]
    blueprint: Blueprint,
    #[serde(default, skip_serializing_if = "crate::widget_blueprint::WidgetBlueprint::is_empty")]
    widget_blueprint: crate::widget_blueprint::WidgetBlueprint,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    viewport_bookmarks: std::collections::BTreeMap<u8, crate::viewport::ViewportBookmark>,
    #[serde(default, skip_serializing_if = "crate::pose_library::PoseLibrary::is_empty")]
    pose_library: crate::pose_library::PoseLibrary,
    #[serde(default, skip_serializing_if = "is_false")]
    outdoor: bool,
    #[serde(
        default,
        skip_serializing_if = "landscape::TerrainRecord::procedural_default"
    )]
    terrain: landscape::TerrainRecord,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetRef {
    name: String,
    file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    builtin: Option<Builtin>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    material_overrides: std::collections::BTreeMap<usize, crate::mesh::MaterialParams>,
}

#[derive(Clone, Debug)]
pub(crate) struct MissingContentAsset {
    root: PathBuf,
    manifest: PathBuf,
    pub(crate) file: String,
}
impl std::fmt::Display for MissingContentAsset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Missing project asset Content/{}", self.file)
    }
}
impl std::error::Error for MissingContentAsset {}

fn asset_leaf(name: &str) -> Result<&Path> {
    let leaf = Path::new(name);
    ensure!(leaf.file_name() == Some(leaf.as_os_str()) && !name.contains([':', '\\', '/'])
        && !name.starts_with('.') && name.len() <= 255 && !name.chars().any(char::is_control),
        "invalid project asset path");
    Ok(leaf)
}

impl MissingContentAsset {
    /// Restore owned asset files from the project's original moved Content
    /// folder. No scene bytes, asset indices or source files are changed.
    pub(crate) fn restore_from(&self, donor: &Path) -> Result<usize> {
        const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
        let donor = donor.canonicalize().context("Choose the project's original Content folder")?;
        ensure!(donor.is_dir(), "Choose a folder, not a file");
        let content = self.root.join("Content");
        ensure!(donor != content, "Choose the moved Content folder, not this project's Content");
        let manifest_path = self.root.join(&self.manifest);
        let parent = manifest_path.parent().context("Missing scene manifest directory")?;
        ensure!(self.root.canonicalize()? == self.root && parent.canonicalize()? == parent,
            "Project path changed; reopen the project before restoring files");
        let (manifest, original) = Project::read_manifest(&manifest_path)?;
        let mut missing = std::collections::BTreeSet::new();
        for item in manifest.assets.iter().filter(|item| item.builtin.is_none()) {
            let leaf = asset_leaf(&item.file)?;
            match content.join(leaf).symlink_metadata() {
                Ok(_) => {},
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => { missing.insert(leaf.to_owned()); },
                Err(err) => return Err(err).context("Check existing project assets"),
            }
        }
        ensure!(!missing.is_empty(), "The missing assets are back on disk. Open the project again.");
        let staged = tempfile::Builder::new().prefix(".relink-").tempdir_in(&self.root)?;
        let mut total = 0;
        for leaf in &missing {
            let source = donor.join(leaf);
            ensure!(source.symlink_metadata().is_ok_and(|m| m.is_file()),
                "Selected folder does not contain the original {}", leaf.display());
            let reader = fs::File::open(source)?;
            let mut copy = fs::OpenOptions::new().write(true).create_new(true)
                .open(staged.path().join(leaf))?;
            total += std::io::copy(&mut reader.take(MAX_BYTES - total + 1), &mut copy)?;
            ensure!(total <= MAX_BYTES, "Relinking exceeds the 2 GiB staging limit");
            copy.sync_all()?;
        }
        // Validate the full saved level (including actor and retarget references)
        // with the staged files before touching the live Content directory.
        let _ = Project::open_manifest_with_assets(&self.root, &self.manifest, false, Some(staged.path()))
            .context("The supplied files do not reopen the saved level")?;
        ensure!(Project::read_manifest(&manifest_path)?.1 == original,
            "Saved level changed during relinking; no files were published");
        match fs::create_dir(&content) {
            Ok(()) => {},
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {},
            Err(err) => return Err(err).context("Restore project Content directory"),
        }
        ensure!(content.symlink_metadata()?.is_dir() && content.canonicalize()? == content,
            "Project Content must be a real directory inside the project");
        let mut restored = 0;
        for leaf in &missing {
            // Atomic, same-volume, no-clobber publication. Previously restored
            // files remain usable if a later filesystem operation fails.
            tempfile::TempPath::try_from_path(staged.path().join(leaf))?
                .persist_noclobber(content.join(leaf))
                .with_context(|| format!("Could not restore {} ({restored} files restored; no existing files replaced)", leaf.display()))?;
            restored += 1;
        }
        Ok(restored)
    }
}

pub(crate) const OUTDOOR_ACTORS: [(SceneActorKind, &str); 5] = [
    (SceneActorKind::DirectionalLight, "DirectionalLight"),
    (SceneActorKind::HeightFog, "ExponentialHeightFog"),
    (SceneActorKind::SkyAtmosphere, "SkyAtmosphere"),
    (SceneActorKind::SkyLight, "SkyLight"),
    (SceneActorKind::VolumetricCloud, "VolumetricCloud"),
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutlinerFolder {
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub order: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RetargetRecipe {
    pub target: usize,
    pub source: usize,
    pub clip: usize,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hip_motion: bool,
    /// Missing on older projects: preserve their original retarget result.
    #[serde(default, skip_serializing_if = "is_false")]
    pub align_facing: bool,
    /// Only transfer raw curves the editor explicitly opted into.
    #[serde(default, skip_serializing_if = "is_false")]
    pub named_morphs: bool,
}

pub struct Project {
    pub root: PathBuf,
    pub(crate) level: Level,
    retargeted: Vec<RetargetRecipe>,
    pub assets: Vec<Asset>,
    material_overrides: std::collections::BTreeMap<
        usize,
        std::collections::BTreeMap<usize, crate::mesh::MaterialParams>,
    >,
    pub actors: Vec<Actor>,
    pub(crate) outliner_folders: Vec<OutlinerFolder>,
    pub sequence: Sequence,
    pub blueprint: Blueprint,
    pub(crate) widget_blueprint: crate::widget_blueprint::WidgetBlueprint,
    pub(crate) viewport_bookmarks: std::collections::BTreeMap<u8, crate::viewport::ViewportBookmark>,
    pub pose_library: crate::pose_library::PoseLibrary,
    pub outdoor: bool,
    terrain: Option<landscape::Terrain>,
    pub(crate) world: WorldMetadata,
}

impl Project {
    pub const MAX_PHYSICS_BODIES: usize = 32;
    pub const MAX_EMITTERS: usize = 16;
    pub const MANIFEST: &'static str = "scene.re5.json";
    const RECOVERY: &'static str = "scene.autosave.re5.json";
    const MAX_MANIFEST: u64 = 8 * 1024 * 1024;

    pub fn name(&self) -> String {
        self.root
            .file_name()
            .unwrap_or(self.root.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    /// Open only a saved project. Browsing to a typo cannot create a workspace.
    pub fn open_existing(path: &Path) -> Result<Self> {
        let root = Self::workspace_path(path);
        ensure!(
            root.is_dir(),
            "Choose a project folder or its {}",
            Self::MANIFEST
        );
        ensure!(
            root.join(Self::MANIFEST).is_file(),
            "No saved project found under {}",
            root.display()
        );
        Self::open(root)
    }

    pub(crate) fn workspace_path(path: &Path) -> &Path {
        if !path.is_dir() && path.file_name().is_some_and(|n| n == Self::MANIFEST) {
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
        } else {
            path
        }
    }

    pub(crate) fn recovery_available(root: &Path) -> bool {
        let path = root.join(Self::RECOVERY);
        let Ok(recovery) = path.symlink_metadata() else {
            return false;
        };
        if !recovery.is_file() || recovery.len() > Self::MAX_MANIFEST {
            return false;
        }
        match fs::metadata(root.join(Self::MANIFEST)) {
            Ok(manual) => match (recovery.modified(), manual.modified()) {
                (Ok(a), Ok(b)) => a >= b,
                _ => false,
            },
            Err(err) => err.kind() == std::io::ErrorKind::NotFound,
        }
    }

    pub(crate) fn open_recovery(root: &Path) -> Result<Self> {
        Self::open_manifest(root, Self::RECOVERY, false)
    }

    /// Blank project helper for fixtures and tests.
    #[cfg(test)]
    pub fn create(parent: &Path, name: &str) -> Result<Self> {
        Self::create_with_starter(parent, name, Starter::Blank)
    }

    /// Save a project in a new folder; do not modify existing projects.
    pub fn create_with_starter(parent: &Path, name: &str, starter: Starter) -> Result<Self> {
        let name = name.trim();
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].into_iter().any(|dev| {
            stem.strip_prefix(dev).is_some_and(|digit| {
                matches!(
                    digit,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
        ensure!(
            !name.is_empty()
                && name.chars().count() <= 64
                && !name.ends_with('.')
                && !name.chars().any(|c| c.is_control()
                    || matches!(c, '<' | '>' | ':' | '/' | '\\' | '"' | '|' | '?' | '*'))
                && !reserved,
            "Choose a valid project name of 1–64 characters"
        );
        let parent = parent
            .canonicalize()
            .context("Choose an existing location for the project")?;
        ensure!(parent.is_dir(), "Project location must be a directory");
        let root = parent.join(name);
        fs::create_dir(&root).with_context(|| {
            format!(
                "Create a new folder at {} (it must not already exist)",
                root.display()
            )
        })?;
        let mut project = Self::open(&root)?;
        if starter == Starter::Outdoor {
            project.outdoor = true;
            let mut terrain = landscape::TerrainRecord::default();
            terrain.reference_grid = true;
            project.terrain = Some(landscape::Terrain::new(terrain)?);
            project.assets.extend([
                Builtin::Landscape.asset("Landscape".to_owned(), project.terrain.as_ref()),
                Builtin::Stage.asset("Tiled Platform".to_owned(), None),
            ]);
            project.place(0)?;
            // Keep the optional stage in Content, not in the landscape viewport.
            project.add_outdoor_lighting()?;
            for actor in &mut project.actors {
                match actor.scene.as_mut() {
                    Some(SceneActor::VolumetricCloud(cloud)) => {
                        cloud.coverage = 0.49;
                        cloud.altitude = 125.;
                        cloud.thickness = 48.;
                    }
                    Some(SceneActor::DirectionalLight(light)) if light.atmosphere_sun => {
                        actor.rotation = Vec3::new(29., 145., 0.);
                    }
                    _ => {}
                }
            }
        } else if starter == Starter::Basic {
            project.assets.push(Builtin::Stage.asset("Studio Floor".to_owned(), None));
            project.place(0)?;
            let light = project.place_scene_actor(SceneActorKind::DirectionalLight, Vec3::ZERO)?;
            project.actors[light].name = "Studio Key Light".into();
            project.actors[light].rotation = Vec3::new(38., 125., 0.);
            let fill = project.place_scene_actor(SceneActorKind::SkyLight, Vec3::ZERO)?;
            project.actors[fill].name = "Studio Fill".into();
            let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 3., 9.))?;
            project.actors[camera].name = "Studio Camera".into();
            project.actors[camera].rotation.x = -12.;
            project.sequence.set_cut(0, camera, &project.actors)?;
        }
        project.save()?;
        Ok(project)
    }

    pub(crate) fn outdoor_role(&self, kind: SceneActorKind) -> Option<usize> {
        let matches = |actor: &Actor| actor.scene.is_some_and(|scene| match scene {
            SceneActor::DirectionalLight(light) if kind == SceneActorKind::DirectionalLight => light.atmosphere_sun,
            _ => scene.kind() == kind,
        });
        // The renderer evaluates visible environment actors first.
        self.actors.iter().position(|actor| actor.visible && matches(actor))
            .or_else(|| self.actors.iter().position(matches))
    }

    pub(crate) fn needs_outdoor_lighting(&self) -> bool {
        self.outdoor && OUTDOOR_ACTORS.into_iter().any(|(kind, _)| self.outdoor_role(kind).is_none())
    }

    pub(crate) fn add_outdoor_role(&mut self, kind: SceneActorKind) -> Result<Option<usize>> {
        let (_, label) = OUTDOOR_ACTORS.into_iter().find(|(role, _)| *role == kind)
            .context("Not an environment lighting role")?;
        if self.outdoor_role(kind).is_some() {
            return Ok(None);
        }
        let name = if kind == SceneActorKind::DirectionalLight
            && self.actors.iter().any(|a| a.name == label) {
            "AtmosphereSun"
        } else { label };
        let index = self.place_scene_actor(kind, Vec3::ZERO)?;
        let actor = &mut self.actors[index];
        actor.name = name.to_owned();
        match actor.scene.as_mut() {
            Some(SceneActor::DirectionalLight(sun)) => {
                sun.atmosphere_sun = true;
                sun.intensity = 2.15;
                actor.rotation = Vec3::new(25., 147., 0.);
            }
            Some(SceneActor::HeightFog(fog)) => {
                fog.density = 0.0015;
                fog.falloff = 0.065;
                fog.color = [0.52, 0.63, 0.73];
            }
            Some(SceneActor::SkyLight(light)) => {
                light.intensity = 0.33;
                light.color = [0.64, 0.75, 0.96];
            }
            _ => {}
        }
        Ok(Some(index))
    }

    pub(crate) fn add_outdoor_lighting(&mut self) -> Result<()> {
        let missing = OUTDOOR_ACTORS.into_iter()
            .filter(|(kind, _)| self.outdoor_role(*kind).is_none()).count();
        ensure!(self.actors.len() + missing <= 1024, "Not enough room for the missing environment actors");
        for (kind, _) in OUTDOOR_ACTORS {
            self.add_outdoor_role(kind)?;
        }
        Ok(())
    }

    pub fn open(root: &Path) -> Result<Self> {
        Self::open_manifest(root, Self::MANIFEST, true)
    }

    fn read_manifest(path: &Path) -> Result<(Manifest, Vec<u8>)> {
        let metadata = path.symlink_metadata()?;
        ensure!(metadata.is_file() && metadata.len() <= Self::MAX_MANIFEST,
            "scene manifest is not a regular file or is too large");
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(Self::MAX_MANIFEST + 1).read_to_end(&mut bytes)
            .context("read scene manifest bytes")?;
        ensure!(bytes.len() as u64 <= Self::MAX_MANIFEST, "scene manifest is too large");
        let json = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        let manifest: Manifest = serde_json::from_slice(json).context("read scene manifest")?;
        ensure!(manifest.version == 1, "Unsupported scene manifest version {}", manifest.version);
        ensure!(manifest.assets.len() <= 256 && manifest.actors.len() <= 1024, "unsupported scene size");
        Ok((manifest, bytes))
    }

    fn open_manifest(root: &Path, name: impl AsRef<Path>, allow_missing: bool) -> Result<Self> {
        Self::open_manifest_with_assets(root, name.as_ref(), allow_missing, None)
    }

    fn open_manifest_with_assets(
        root: &Path, name: &Path, allow_missing: bool, staged_assets: Option<&Path>,
    ) -> Result<Self> {
        if allow_missing {
            fs::create_dir_all(root).context("create project directory")?;
        }
        let root = root.canonicalize()?;
        let manifest = match Self::read_manifest(&root.join(name)) {
            Ok((manifest, _)) => Some(manifest),
            Err(err) if allow_missing && err.downcast_ref::<std::io::Error>()
                .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) => None,
            Err(err) => return Err(err),
        };
        let content = root.join("Content");
        if allow_missing && manifest.is_none() {
            fs::create_dir(&content).or_else(|err| {
                if err.kind() == std::io::ErrorKind::AlreadyExists { Ok(()) } else { Err(err) }
            })?;
        }
        match content.symlink_metadata() {
            Ok(meta) => ensure!(meta.is_dir() && content.canonicalize()? == content,
                "project Content must be a real directory inside the project"),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {},
            Err(err) => return Err(err).context("read Content directory"),
        }
        let mut project = Self {
            root,
            level: Level::Main,
            assets: vec![],
            material_overrides: Default::default(),
            retargeted: vec![],
            actors: vec![],
            outliner_folders: vec![],
            sequence: Sequence::default(),
            blueprint: Blueprint::default(),
            widget_blueprint: Default::default(),
            viewport_bookmarks: Default::default(),
            pose_library: Default::default(),
            outdoor: false,
            terrain: None,
            world: WorldMetadata::default(),
        };
        let Some(manifest) = manifest else { return Ok(project); };
        ensure!(manifest.external_actor_snapshot.is_none() || (manifest.external_actors && manifest.actors.is_empty()),
            "Invalid external actor snapshot manifest");
        let manifest_actors = if manifest.external_actors && manifest.actors.is_empty() {
            let lvl = Level::from_manifest_path(name);
            load_external_actors(&project.root, &lvl, manifest.external_actor_snapshot.as_ref())?
        } else {
            manifest.actors
        };
        if manifest_actors.len() > 1024 {
            bail!("unsupported scene actor count");
        }
        ensure!(manifest.world.partition.valid(), "invalid world partition configuration");
        project.world = manifest.world;
        project.outdoor = manifest.outdoor;
        ensure!(
            manifest.outliner_folders.len() <= 128,
            "too many Outliner folders"
        );
        let mut ids = std::collections::BTreeSet::from([0, 1]);
        for folder in &manifest.outliner_folders {
            ensure!(
                folder.id > 1
                    && ids.contains(&folder.parent)
                    && ids.insert(folder.id)
                    && !folder.name.trim().is_empty()
                    && folder.name.len() <= 120
                    && !folder.name.chars().any(char::is_control),
                "invalid Outliner folder"
            );
        }
        ensure!(
            manifest_actors
                .iter()
                .all(|actor| actor.outliner_folder.is_none_or(|id| ids.contains(&id))),
            "invalid Outliner actor folder"
        );
        project.outliner_folders = manifest.outliner_folders;
        let mut terrain_record = Some(manifest.terrain);
        let mut builtins_seen = std::collections::HashSet::new();
        for item in manifest.assets {
            if let Some(builtin) = item.builtin {
                ensure!(
                    item.material_overrides.is_empty(),
                    "built-in assets do not support imported material overrides"
                );
                ensure!(
                    (project.outdoor || builtin != Builtin::Landscape)
                        && item.file == builtin.file()
                        && !item.name.trim().is_empty()
                        && builtins_seen.insert(builtin),
                    "invalid or duplicate built-in asset"
                );
                if builtin == Builtin::Landscape {
                    project.terrain = Some(landscape::Terrain::new(
                        terrain_record.take().unwrap_or_default(),
                    )?);
                }
                project
                    .assets
                    .push(builtin.asset(item.name, project.terrain.as_ref()));
                continue;
            }
            let leaf = asset_leaf(&item.file)?;
            ensure!(!item.name.trim().is_empty(), "invalid project asset name");
            let requested = content.join(leaf);
            let full = match requested.symlink_metadata() {
                Ok(_) => {
                    let full = requested.canonicalize().with_context(|| format!("locate {}", item.name))?;
                    ensure!(full.parent() == Some(content.as_path()), "asset points outside project Content");
                    full
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => match staged_assets {
                    Some(staged) => staged.join(leaf),
                    None => return Err(MissingContentAsset {
                        root: project.root.clone(), manifest: name.to_path_buf(), file: item.file,
                    }.into()),
                },
                Err(err) => return Err(err).with_context(|| format!("locate {}", item.name)),
            };
            let mut mesh = import::load(&full).with_context(|| format!("load {}", item.name))?;
            if item.file.ends_with(".bvh") { set_bvh_name(&mut mesh, &item.name); }
            for (&slot, &edits) in &item.material_overrides {
                ensure!(edits.valid(), "invalid material settings in {}", item.name);
                let material = mesh
                    .materials
                    .get_mut(slot)
                    .context("material override points to a missing slot")?;
                edits.apply(material);
            }
            if !item.material_overrides.is_empty() {
                project
                    .material_overrides
                    .insert(project.assets.len(), item.material_overrides);
            }
            project.assets.push(Asset {
                name: item.name,
                file: item.file,
                mesh,
                builtin: None,
            });
        }
        ensure!(
            terrain_record
                .as_ref()
                .map_or(true, landscape::TerrainRecord::procedural_default),
            "landscape edits require a landscape asset"
        );
        for recipe in manifest.retargeted {
            ensure!(!project.retargeted.contains(&recipe), "Duplicate retarget recipe");
            project.install_retarget_recipe(recipe)
                .context("Restore retargeted animation")?;
        }
        Self::validate_simulation_budget(&manifest_actors)?;
        for actor in &manifest_actors {
            project.validate_actor(actor)?;
        }
        project.validate_classes(&manifest_actors)?;
        manifest.sequence.validate(&manifest_actors)?;
        manifest.blueprint.validate(manifest_actors.len())?;
        project.sequence = manifest.sequence;
        manifest.widget_blueprint.validate()?;
        manifest.widget_blueprint.validate_actors(manifest_actors.len())?;
        project.widget_blueprint = manifest.widget_blueprint;
        Self::validate_viewport_bookmarks(&manifest.viewport_bookmarks)?;
        project.viewport_bookmarks = manifest.viewport_bookmarks;
        project.blueprint = manifest.blueprint;
        project.actors = manifest_actors;
        project.pose_library = manifest.pose_library;
        Ok(project)
    }

    pub(crate) fn edit_material(
        &mut self,
        asset: usize,
        slot: usize,
        edits: crate::mesh::MaterialParams,
    ) -> Result<()> {
        self.edit_material_then(asset, slot, edits, |_| Ok(()))
    }

    // A failed Save (including Save As) must leave both the live material
    // and its sparse override exactly as they were before the preview.
    pub(crate) fn edit_material_then(
        &mut self,
        asset: usize,
        slot: usize,
        mut edits: crate::mesh::MaterialParams,
        persist: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        let previous = self.material_overrides.get(&asset).and_then(|slots| slots.get(&slot)).copied();
        let asset_ref = self
            .assets
            .get_mut(asset)
            .context("select an imported mesh")?;
        ensure!(
            asset_ref.builtin.is_none(),
            "built-in materials cannot be edited here"
        );
        let material = asset_ref
            .mesh
            .materials
            .get_mut(slot)
            .context("select a material slot")?;
        // Only persist newly authored advanced fields. Changing roughness
        // must not turn every imported PBR factor into a permanent override.
        let current = crate::mesh::MaterialParams::from_material(material);
        macro_rules! retain_override {
            ($field:ident) => {
                if edits.$field.is_none() || edits.$field == current.$field {
                    edits.$field = previous.and_then(|saved| saved.$field);
                }
            };
        }
        retain_override!(alpha);
        retain_override!(emissive);
        retain_override!(occlusion_strength);
        retain_override!(clearcoat);
        retain_override!(transmission);
        retain_override!(glass_thickness);
        ensure!(edits.valid(), "invalid material values");
        edits.apply(material);
        self.material_overrides
            .entry(asset)
            .or_default()
            .insert(slot, edits);
        if let Err(error) = persist(self) {
            current.apply(&mut self.assets[asset].mesh.materials[slot]);
            let slots = self.material_overrides.get_mut(&asset).unwrap();
            if let Some(old) = previous {
                slots.insert(slot, old);
            } else {
                slots.remove(&slot);
                if slots.is_empty() {
                    self.material_overrides.remove(&asset);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn retargeted(&self) -> &[RetargetRecipe] {
        &self.retargeted
    }

    pub fn rename_asset(&mut self, index: usize, new_name: &str) -> Result<()> {
        let trimmed = new_name.trim();
        ensure!(
            !trimmed.is_empty() && trimmed.len() <= 128,
            "Enter a valid asset name (1–128 characters)"
        );
        let asset = self.assets.get_mut(index).context("invalid asset index")?;
        ensure!(asset.builtin.is_none(), "Built-in assets cannot be renamed");
        asset.name = trimmed.to_owned();
        Ok(())
    }

    pub fn reimport_asset(&mut self, index: usize, source_override: Option<&Path>) -> Result<()> {
        let (file, builtin, mut name) = {
            let asset = self.assets.get(index).context("invalid asset index")?;
            (asset.file.clone(), asset.builtin, asset.name.clone())
        };
        ensure!(builtin.is_none(), "Built-in assets cannot be reimported");
        ensure!(!self.world.classes.values().any(|d| d.file == file),
            "This mesh provides class slots and cycles. Import a separate copy instead.");
        let content = self.root.join("Content").canonicalize()?;
        let dest = content.join(&file);
        let load_from = match source_override {
            Some(src) => {
                let ext = src
                    .extension()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                ensure!(
                    import::EXTENSIONS.contains(&ext.as_str()),
                    "Unsupported source file extension for reimport"
                );
                let mut temp = tempfile::Builder::new()
                    .prefix(".reimport-")
                    .suffix(&format!(".{ext}"))
                    .tempfile_in(&content)?;
                if ext == "gltf" {
                    let bytes = crate::gltf_package::pack(src)
                        .with_context(|| format!("pack {}", src.display()))?;
                    temp.as_file_mut().write_all(&bytes)?;
                } else {
                    let mut input = fs::File::open(src)
                        .with_context(|| format!("open {}", src.display()))?;
                    ensure!(input.metadata()?.is_file(), "Source is not a regular file");
                    if ext == "bvh" {
                        use std::io::Read as _;
                        let copied = std::io::copy(
                            &mut input.take(crate::rig::bvh::MAX_BYTES + 1),
                            temp.as_file_mut(),
                        )?;
                        ensure!(
                            copied <= crate::rig::bvh::MAX_BYTES,
                            "BVH file exceeds 16 MiB"
                        );
                    } else {
                        std::io::copy(&mut input, temp.as_file_mut())?;
                    }
                }
                let loaded = import::load(temp.path())
                    .with_context(|| format!("reimport {}", src.display()))?;
                temp.persist(&dest).context("replace Content asset file")?;
                if let Some(stem) = src.file_name().and_then(|n| n.to_str()) {
                    name = stem.to_owned();
                }
                loaded
            }
            None => {
                ensure!(dest.is_file(), "Content file Content/{file} is missing");
                import::load(&dest).with_context(|| format!("reload Content/{file}"))?
            }
        };
        let mut mesh = load_from;
        if file.ends_with(".bvh") {
            set_bvh_name(&mut mesh, &name);
        }
        if let Some(overrides) = self.material_overrides.get(&index) {
            for (&slot, &edits) in overrides {
                if let Some(mat) = mesh.materials.get_mut(slot) {
                    if edits.valid() {
                        edits.apply(mat);
                    }
                }
            }
        }
        let recipes: Vec<_> = self
            .retargeted
            .iter()
            .filter(|r| r.target == index)
            .copied()
            .collect();
        self.retargeted.retain(|r| r.target != index);
        self.assets[index].mesh = mesh;
        for recipe in recipes {
            let _ = self.install_retarget_recipe(recipe);
        }
        Ok(())
    }

    pub fn remove_unused_asset(&mut self, index: usize) -> Result<String> {
        let asset = self.assets.get(index).context("invalid asset index")?;
        ensure!(asset.builtin.is_none(), "Built-in assets cannot be removed");
        ensure!(!self.world.classes.values().any(|d| d.file == asset.file),
            "Asset is still used by a class in this level");
        ensure!(
            self.actors.iter().all(|a| a.asset != index),
            "Asset is still placed in the current level"
        );
        ensure!(
            self.retargeted
                .iter()
                .all(|r| r.source != index && r.target != index),
            "Asset is used by a retargeted animation recipe"
        );
        let removed = self.assets.remove(index);
        for actor in &mut self.actors {
            if actor.asset > index {
                actor.asset -= 1;
            }
        }
        self.material_overrides.remove(&index);
        let mut remapped_overrides = std::collections::BTreeMap::new();
        for (k, v) in std::mem::take(&mut self.material_overrides) {
            remapped_overrides.insert(if k > index { k - 1 } else { k }, v);
        }
        self.material_overrides = remapped_overrides;
        for recipe in &mut self.retargeted {
            if recipe.source > index {
                recipe.source -= 1;
            }
            if recipe.target > index {
                recipe.target -= 1;
            }
        }
        // This is a level edit, not a disk purge. The last manual save,
        // another level or its recovery copy may still need the same file.
        Ok(removed.file)
    }

    pub fn migrate_asset_to_project(
        &self,
        index: usize,
        destination_root: &Path,
    ) -> Result<usize> {
        let asset = self.assets.get(index).context("invalid asset index")?;
        ensure!(asset.builtin.is_none(), "Built-in assets do not need migration");
        ensure!(
            destination_root.canonicalize().ok() != Some(self.root.clone()),
            "Choose a different destination project folder"
        );
        let mut dest = Project::open_existing(destination_root)
            .context("Destination must be an existing Rust3D project directory")?;
        let src_file = self.root.join("Content").join(&asset.file);
        ensure!(src_file.is_file(), "Source Content/{} is missing", asset.file);
        let mut temp = tempfile::Builder::new()
            .prefix(".migrate-")
            .suffix(&format!(
                ".{}",
                src_file.extension().and_then(|e| e.to_str()).unwrap_or("glb")
            ))
            .tempfile_in(&dest.root)?;
        std::io::copy(&mut fs::File::open(&src_file)?, temp.as_file_mut())?;
        let new_idx = dest.import(temp.path())?;
        dest.assets[new_idx].name = asset.name.clone();
        if let Some(overrides) = self.material_overrides.get(&index) {
            dest.material_overrides.insert(new_idx, overrides.clone());
            for (&slot, &edits) in overrides {
                if let Some(mat) = dest.assets[new_idx].mesh.materials.get_mut(slot) {
                    if edits.valid() {
                        edits.apply(mat);
                    }
                }
            }
        }
        dest.save()?;
        Ok(new_idx)
    }

    pub(crate) fn install_retargeted_clip(
        &mut self, target: usize, source: usize, clip: usize, hip_motion: bool,
    ) -> Result<usize> {
        self.install_retargeted_clip_with_named_morphs(target, source, clip, hip_motion, false)
    }

    pub(crate) fn install_retargeted_clip_with_named_morphs(
        &mut self, target: usize, source: usize, clip: usize, hip_motion: bool, named_morphs: bool,
    ) -> Result<usize> {
        self.install_retarget_recipe(RetargetRecipe { target, source, clip, hip_motion, align_facing: true, named_morphs })
    }

    fn install_retarget_recipe(&mut self, recipe: RetargetRecipe) -> Result<usize> {
        let RetargetRecipe { target, source, clip, hip_motion, align_facing, named_morphs } = recipe;
        ensure!(target != source, "Choose a different source asset");
        let get_rig = |index: usize| {
            self.assets.get(index).and_then(|asset| asset.mesh.rig.as_ref())
                .context("Choose a skinned asset")
        };
        let dst = get_rig(target)?;
        if let Some(pos) = self.retargeted.iter().filter(|r| r.target == target)
            .position(|r| *r == recipe) {
            let count = self.retargeted.iter().filter(|r| r.target == target).count();
            return Ok(dst.clips.len() - count + pos);
        }
        ensure!(self.retargeted.len() < 16, "This project already has 16 retargeted clips");
        let mut converted = if named_morphs {
            dst.retarget_clip_with_named_morphs(get_rig(source)?, clip, hip_motion, align_facing, true)?
        } else {
            dst.retarget_clip(get_rig(source)?, clip, hip_motion, align_facing)?
        };
        // Most individual Mixamo FBXs call the take "mixamo.com". Use
        // the portable source filename to distinguish them on the timeline.
        if converted.name.contains("mixamo.com") {
            if let Some(name) = Path::new(&self.assets[source].name).file_stem().and_then(|s| s.to_str()) {
                converted.name = format!("Mixamo: {name}");
            }
        }
        let rig = std::sync::Arc::make_mut(self.assets[target].mesh.rig.as_mut().unwrap());
        let index = rig.clips.len();
        rig.clips.push(converted);
        self.retargeted.push(recipe);
        Ok(index)
    }

    pub fn import(&mut self, source: &Path) -> Result<usize> {
        if self.assets.len() >= 256 {
            bail!("this prototype supports up to 256 assets");
        }
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow!("asset needs a UTF-8 filename"))?
            .to_owned();
        let ext = source
            .extension()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !import::EXTENSIONS.contains(&ext.as_str()) {
            bail!("choose a .glb, .gltf, .vrm, .vrma, .bvh, .fbx, or .obj file");
        }
        let content_folder = self.root.join("Content");
        match fs::create_dir(&content_folder) {
            Ok(()) => {},
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {},
            Err(err) => return Err(err).context("Create project Content directory"),
        }
        let content = content_folder.canonicalize()?;
        if content != content_folder {
            bail!("invalid project Content directory");
        }
        let saved_ext = if ext == "gltf" { "glb" } else { &ext };
        let suffix = format!(".{saved_ext}");
        let mut copy = tempfile::Builder::new()
            .prefix(".import-")
            .suffix(&suffix)
            .tempfile_in(&content)?;
        if ext == "gltf" {
            let bytes = crate::gltf_package::pack(source).with_context(|| format!("pack {name}"))?;
            copy.as_file_mut().write_all(&bytes)?;
        } else {
            let mut input = fs::File::open(source).with_context(|| format!("open {name}"))?;
            ensure!(input.metadata()?.is_file(), "choose a regular asset file");
            if ext == "bvh" {
                use std::io::Read as _;
                let copied = std::io::copy(&mut input.take(crate::rig::bvh::MAX_BYTES + 1), copy.as_file_mut())?;
                ensure!(copied <= crate::rig::bvh::MAX_BYTES, "BVH file exceeds 16 MiB");
            } else {
                std::io::copy(&mut input, copy.as_file_mut())?;
            }
        }
        let mut mesh = import::load(copy.path()).with_context(|| format!("import {name}"))?;
        if ext == "bvh" {
            set_bvh_name(&mut mesh, &name);
        }
        for i in 1..=10000 {
            let file = format!("asset-{i:04}.{saved_ext}");
            let dest = content.join(&file);
            match copy.persist_noclobber(&dest) {
                Ok(_) => {
                    self.assets.push(Asset {
                        name,
                        file,
                        mesh,
                        builtin: None,
                    });
                    return Ok(self.assets.len() - 1);
                }
                Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    copy = err.file
                }
                Err(err) => return Err(err.error).context("save imported asset"),
            }
        }
        bail!("no free asset filename");
    }

    fn validate_simulation_budget(actors: &[Actor]) -> Result<()> {
        ensure!(
            actors
                .iter()
                .filter(|actor| matches!(actor.scene, Some(SceneActor::WaterLake(_))))
                .count()
                <= crate::water::MAX_LAKES,
            "Scene exceeds the supported lake count"
        );

        ensure!(
            actors.iter().filter(|a| a.physics.is_some()).count() <= Self::MAX_PHYSICS_BODIES,
            "A scene can contain up to {} physics bodies",
            Self::MAX_PHYSICS_BODIES
        );
        ensure!(
            actors
                .iter()
                .filter(|a| matches!(a.scene, Some(SceneActor::ParticleEmitter(_))))
                .count()
                <= Self::MAX_EMITTERS,
            "A scene can contain up to {} emitters",
            Self::MAX_EMITTERS
        );
        Ok(())
    }

    fn validate_actor(&self, actor: &Actor) -> Result<()> {
        let asset = self
            .assets
            .get(actor.asset)
            .context("invalid actor asset index")?;
        if !actor.animation_sections.is_empty() {
            let root = self.assets.get(actor.asset).and_then(|a| a.mesh.rig.as_ref())
                .with_context(|| format!("Actor {:?} has animation clips but no rig", actor.name))?;
            let clips = &actor.animation_sections;
            ensure!(clips.iter().all(|s| s.playback.clip < root.clips.len()),
                "Actor {:?} has a missing animation clip reference", actor.name);
            ensure!(clips.iter().all(|s| s.start() < s.end && s.end <= crate::sequence::MAX_LAST_FRAME + 1),
                "Actor {:?} has an empty, inverted, or out-of-bounds animation clip range", actor.name);
            ensure!(root.valid_sections(clips),
                "Actor {:?} has invalid clip timing or an unsupported overlap", actor.name);
        }
        ensure!(
            !asset.animation_only() && !actor.name.trim().is_empty()
                && actor.position.is_finite()
                && actor.position.abs().max_element() <= 100_000.
                && actor.rotation.is_finite()
                && actor.rotation.abs().max_element() <= 360_000.
                && (0.001..=1000.).contains(&actor.scale)
                && valid_scale_axes(actor.scale_axes)
                && actor
                    .material_tint
                    .map_or(true, |c| c.iter().all(|v| (0.0..=1.0).contains(v))),
            "invalid actor in scene"
        );
        ensure!(
            (asset.builtin == Some(Builtin::SceneProxy)) == actor.scene.is_some()
                && actor.scene.map_or(true, SceneActor::valid)
                && (actor.lens_keys.is_empty()
                    || (matches!(actor.scene, Some(SceneActor::CineCamera(_)))
                        && actor.lens_keys.valid()))
                && actor
                    .physics
                    .is_none_or(|s| actor.scene.is_none() && s.valid())
                && actor.playback.is_none_or(|p| asset
                    .mesh
                    .rig
                    .as_ref()
                    .is_some_and(|r| p.valid(r)))
                && actor.foot_keys.iter().all(|(&foot, keys)| {
                    !keys.is_empty() && asset.mesh.rig.as_ref().is_some_and(|r| r.supports_foot(foot))
                        && keys.iter().all(|(&frame, &key)| {
                            frame <= crate::sequence::MAX_LAST_FRAME && key.valid()
                        })
                })
                && (actor.left_hand_keys.is_empty()
                    || (asset
                        .mesh
                        .rig
                        .as_ref()
                        .is_some_and(|r| r.supports_left_hand())
                        && actor.left_hand_keys.iter().all(|(&frame, &target)| {
                            frame <= crate::sequence::MAX_LAST_FRAME
                                && crate::pose_ik::valid_target(target)
                        })))
                && (actor.left_hand_pole_keys.is_empty()
                    || (asset.mesh.rig.as_ref().is_some_and(|r| r.supports_left_hand())
                        && actor.left_hand_pole_keys.iter().all(|(&frame, &target)| {
                            frame <= crate::sequence::MAX_LAST_FRAME && crate::pose_ik::valid_target(target)
                        })))
                && (actor.left_hand_ik_blend.is_empty()
                    || actor.left_hand_ik_blend.iter().all(|(&frame, &v)| frame <= crate::sequence::MAX_LAST_FRAME && v.is_finite() && (0.0..=1.0).contains(&v)))
                && (actor.right_hand_keys.is_empty()
                    || (asset
                        .mesh
                        .rig
                        .as_ref()
                        .is_some_and(|r| r.supports_right_hand())
                        && actor.right_hand_keys.iter().all(|(&frame, &target)| {
                            frame <= crate::sequence::MAX_LAST_FRAME
                                && crate::pose_ik::valid_target(target)
                        })))
                && (actor.right_hand_pole_keys.is_empty()
                    || (asset.mesh.rig.as_ref().is_some_and(|r| r.supports_right_hand())
                        && actor.right_hand_pole_keys.iter().all(|(&frame, &target)| {
                            frame <= crate::sequence::MAX_LAST_FRAME && crate::pose_ik::valid_target(target)
                        })))
                && (actor.right_hand_ik_blend.is_empty()
                    || actor.right_hand_ik_blend.iter().all(|(&frame, &v)| frame <= crate::sequence::MAX_LAST_FRAME && v.is_finite() && (0.0..=1.0).contains(&v)))
                && actor.foot_target_keys.iter().all(|(&foot, keys)| {
                    asset.mesh.rig.as_ref().is_some_and(|r| r.supports_foot(foot))
                        && keys.iter().all(|(&frame, &target)| frame <= crate::sequence::MAX_LAST_FRAME && crate::pose_ik::valid_target(target))
                })
                && actor.foot_pole_keys.iter().all(|(&foot, keys)| {
                    asset.mesh.rig.as_ref().is_some_and(|r| r.supports_foot(foot))
                        && keys.iter().all(|(&frame, &target)| frame <= crate::sequence::MAX_LAST_FRAME && crate::pose_ik::valid_target(target))
                })
                && actor.foot_ik_blend.iter().all(|(&foot, keys)| {
                    asset.mesh.rig.as_ref().is_some_and(|r| r.supports_foot(foot))
                        && keys.iter().all(|(&frame, &v)| frame <= crate::sequence::MAX_LAST_FRAME && v.is_finite() && (0.0..=1.0).contains(&v))
                })
                && (!actor.spring_bones || asset.mesh.rig.as_ref().is_some_and(|r| r.spring_link_count() > 0))
                && actor.body_pose_keys.iter().all(|(&channel, keys)| {
                    !keys.is_empty() && asset.mesh.rig.as_ref().is_some_and(|rig| rig.body_pose.supports(channel))
                        && keys.iter().all(|(&frame, &value)| frame <= crate::sequence::MAX_LAST_FRAME && channel.valid(value))
                })
                && actor.eye_motion.is_none_or(|motion| {
                    motion.valid() && asset.mesh.rig.as_ref().is_some_and(|rig| {
                        (!motion.blink || crate::rig::face_bones::EyeMotion::supports_blink(rig))
                            && (!motion.camera || rig.face_bones.supports_camera_gaze())
                    })
                })
                && actor.face_bone_keys.iter().all(|(&channel, keys)| {
                    !keys.is_empty() && asset.mesh.rig.as_ref()
                        .and_then(|rig| rig.face_bones.range(channel))
                        .is_some_and(|range| keys.iter().all(|(&frame, value)| {
                            frame <= crate::sequence::MAX_LAST_FRAME && range.contains(value)
                        }))
                })
                && actor.face_keys.iter().all(|(&face, keys)| {
                    !keys.is_empty()
                        && asset.mesh.rig.as_ref().is_some_and(|r| r.supports_face(face))
                        && keys.iter().all(|(&f, &v)| f <= crate::sequence::MAX_LAST_FRAME && (0.0..=1.0).contains(&v))
                })
                && actor.raw_morph_keys.iter().all(|(&slot, keys)| {
                    !keys.is_empty()
                        && asset.mesh.rig.as_ref().is_some_and(|r| r.supports_raw_morph(slot))
                        && keys.iter().all(|(&f, &v)| {
                            f <= crate::sequence::MAX_LAST_FRAME && v.is_finite() && (0.0..=1.0).contains(&v)
                        })
                })
                && actor.mouth_keys.iter().all(|(&frame, &shape)| {
                    frame <= crate::sequence::MAX_LAST_FRAME
                        && asset
                            .mesh
                            .rig
                            .as_ref()
                            .is_some_and(|r| r.supports_mouth(shape))
                }),
            "invalid settings or asset for scene actor"
        );
        Ok(())
    }

    pub fn place(&mut self, asset: usize) -> Result<usize> {
        let item = self.assets.get(asset).context("select an imported asset")?;
        ensure!(!item.animation_only(), "This asset is a motion source: add it through Sequencer on a humanoid actor");
        ensure!(
            item.builtin != Some(Builtin::SceneProxy),
            "choose a scene actor type to place"
        );
        let stem = Path::new(&item.name)
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Mesh")
            .to_owned();
        self.place_named(asset, &stem, Vec3::ZERO, None)
    }

    pub fn place_scene_actor(&mut self, kind: SceneActorKind, position: Vec3) -> Result<usize> {
        ensure!(
            position.is_finite() && position.abs().max_element() <= 100_000.,
            "invalid placement position"
        );
        ensure!(
            self.actors.len() < 1024,
            "this prototype supports up to 1024 objects"
        );
        if kind == SceneActorKind::WaterLake {
            ensure!(
                self.actors
                    .iter()
                    .filter(|actor| matches!(actor.scene, Some(SceneActor::WaterLake(_))))
                    .count()
                    < crate::water::MAX_LAKES,
                "Lake limit reached"
            );
        }
        if kind == SceneActorKind::ParticleEmitter {
            ensure!(
                self.actors
                    .iter()
                    .filter(|a| matches!(a.scene, Some(SceneActor::ParticleEmitter(_))))
                    .count()
                    < Self::MAX_EMITTERS,
                "A scene can contain up to {} emitters",
                Self::MAX_EMITTERS
            );
        }
        let proxy = Builtin::SceneProxy;
        let asset = if let Some(i) = self.assets.iter().position(|a| a.builtin == Some(proxy)) {
            i
        } else {
            ensure!(
                self.assets.len() < 256,
                "this prototype supports up to 256 assets"
            );
            self.assets
                .push(proxy.asset("Scene Actor Proxy".to_owned(), None));
            self.assets.len() - 1
        };
        let actor = self.place_named(asset, kind.label(), position, Some(kind.settings()))?;
        self.actors[actor].rotation = kind.default_rotation();
        Ok(actor)
    }

    fn place_named(
        &mut self,
        asset: usize,
        stem: &str,
        position: Vec3,
        scene: Option<SceneActor>,
    ) -> Result<usize> {
        ensure!(
            self.actors.len() < 1024,
            "this prototype supports up to 1024 objects"
        );
        let mut name = stem.to_owned();
        let mut suffix = 2;
        while self.actors.iter().any(|actor| actor.name == name) {
            name = format!("{stem} {suffix}");
            suffix += 1;
        }
        let uid = if self.world.ofpa_enabled {
            Some(self.world.alloc_uid())
        } else {
            None
        };
        self.actors.push(Actor {
            name,
            asset,
            position,
            rotation: Vec3::ZERO,
            scale: 1.,
            scale_axes: Vec3::ONE,
            visible: true,
            mobility: Mobility::Static,
            outliner_folder: None,
            outliner_order: None,
            material_tint: None,
            physics: None,
            playback: None,
            animation_sections: Vec::new(),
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
            scene,
            world: ActorWorldMeta { uid, ..Default::default() },
        });
        Ok(self.actors.len() - 1)
    }

    fn terrain_asset(&self) -> Option<usize> {
        self.assets
            .iter()
            .position(|asset| asset.builtin == Some(Builtin::Landscape))
    }

    pub fn terrain_actor(&self) -> Option<usize> {
        let key = self.terrain_asset()?;
        self.actors
            .iter()
            .position(|actor| actor.asset == key && actor.visible)
            .or_else(|| self.actors.iter().position(|actor| actor.asset == key))
    }

    pub fn create_terrain(&mut self) -> Result<usize> {
        self.create_terrain_with_record(None)
    }

    pub(crate) fn create_terrain_with_record(
        &mut self,
        record: Option<landscape::TerrainRecord>,
    ) -> Result<usize> {
        if let Some(actor) = self.terrain_actor() {
            return Ok(actor);
        }
        ensure!(
            self.actors.len() < 1024,
            "this prototype supports up to 1024 objects"
        );
        let asset = if let Some(asset) = self.terrain_asset() {
            if let Some(record) = record {
                self.restore_terrain(record)?;
            }
            asset
        } else {
            ensure!(
                self.assets.len() < 256,
                "this prototype supports up to 256 assets"
            );
            let terrain =
                landscape::Terrain::new(record.unwrap_or_else(landscape::TerrainRecord::flat))?;
            self.assets
                .push(Builtin::Landscape.asset("Landscape".to_owned(), Some(&terrain)));
            self.terrain = Some(terrain);
            self.assets.len() - 1
        };
        let actor = self.place(asset)?;
        self.outdoor = true;
        Ok(actor)
    }

    pub fn terrain_hit(&self, actor: usize, ray_origin: Vec3, ray_direction: Vec3) -> Option<Vec3> {
        self.terrain_hit_impl(actor, ray_origin, ray_direction, false)
    }

    pub fn terrain_hit_through_holes(
        &self,
        actor: usize,
        ray_origin: Vec3,
        ray_direction: Vec3,
    ) -> Option<Vec3> {
        self.terrain_hit_impl(actor, ray_origin, ray_direction, true)
    }

    fn terrain_hit_impl(
        &self,
        actor: usize,
        ray_origin: Vec3,
        ray_direction: Vec3,
        include_holes: bool,
    ) -> Option<Vec3> {
        let item = self.actors.get(actor)?;
        if !item.visible || self.terrain_asset()? != item.asset {
            return None;
        }
        let inv = item.transform().inverse();
        let o = inv.transform_point3(ray_origin);
        let d = inv.transform_vector3(ray_direction);
        let terrain = self.terrain.as_ref()?;
        if include_holes {
            terrain.ray_hit_through_holes(o, d)
        } else {
            terrain.ray_hit(o, d)
        }
    }

    pub(crate) fn physics_landscape(
        &self,
    ) -> Option<(usize, crate::physics::GroundTransform, &landscape::Terrain)> {
        let index = self.terrain_actor()?;
        let actor = self.actors.get(index)?.visible.then_some(&self.actors[index])?;
        let ground = crate::physics::GroundTransform::new(actor.transform())?;
        Some((index, ground, self.terrain.as_ref()?))
    }

    pub(crate) fn character_pose_sample(
        &self,
        index: usize,
        actor: &Actor,
        rig: &crate::rig::Rig,
        frame: f32,
        fps: u32,
        world: Mat4,
        eye: Option<Vec3>,
    ) -> crate::rig::Sample {
        let mut sample = self.blueprint.pose_sample(index, actor, rig, frame, fps, world, eye);
        if actor.landscape_foot_ik {
            let ground = self.physics_landscape().map(|(_, map, terrain)| (map, terrain));
            rig.apply_landscape_foot_ik(actor, world, ground, &mut sample);
        }
        sample
    }

    pub fn terrain_local_height(&self, x: f32, z: f32) -> Option<f32> {
        self.terrain.as_ref()?.surface_height(x, z)
    }

    /// A short downward ray and four local samples for an authored foot plant.
    /// Returns no plant on holes, cliffs or where the ankle is too far away.
    pub(crate) fn landscape_foot_patch(&self, ankle: Vec3, scale: f32) -> Option<(Vec3, Vec3)> {
        let terrain = self.terrain_actor()?;
        let radius = (0.045 * scale).clamp(0.015, 0.12);
        let above = (0.25 * scale).clamp(0.07, 0.55);
        let below = (0.45 * scale).clamp(0.12, 0.8);
        let probe = |delta| {
            let p = self.terrain_world_hit(terrain, ankle + Vec3::Y * above + delta, -Vec3::Y)?;
            (p.y >= ankle.y - below).then_some(p)
        };
        let center = probe(Vec3::ZERO)?;
        let [x0, x1, z0, z1] = [-Vec3::X, Vec3::X, -Vec3::Z, Vec3::Z].map(|direction|
            probe(direction * radius));
        let [x0,x1,z0,z1] = [x0?,x1?,z0?,z1?];
        let up = (z1 - z0).cross(x1 - x0).try_normalize()?;
        let coplanar = [x0,x1,z0,z1].iter().all(|p| (*p - center).dot(up).abs() < radius * 0.45);
        (coplanar && up.y > 0.5).then_some((center, up))
    }

    pub fn terrain_world_hit(
        &self,
        actor: usize,
        ray_origin: Vec3,
        ray_direction: Vec3,
    ) -> Option<Vec3> {
        let local = self.terrain_hit(actor, ray_origin, ray_direction)?;
        Some(self.actors.get(actor)?.transform().transform_point3(local))
    }

    #[cfg(test)]
    pub fn brush_terrain(
        &mut self,
        actor: usize,
        hit: Vec3,
        radius: f32,
        strength: f32,
        tool: landscape::Brush,
    ) -> Result<bool> {
        self.brush_terrain_with(
            actor,
            hit,
            landscape::BrushSettings {
                radius,
                strength,
                ..Default::default()
            },
            tool,
        )
    }

    #[cfg(test)]
    pub fn brush_terrain_with(
        &mut self,
        actor: usize,
        hit: Vec3,
        settings: landscape::BrushSettings,
        tool: landscape::Brush,
    ) -> Result<bool> {
        self.brush_terrain_path(actor, &[hit], settings, tool)
    }

    pub(crate) fn brush_terrain_path(
        &mut self,
        actor: usize,
        hits: &[Vec3],
        settings: landscape::BrushSettings,
        tool: landscape::Brush,
    ) -> Result<bool> {
        ensure!(
            (1..=8).contains(&hits.len()) && hits.iter().all(|p| p.is_finite()),
            "invalid brush stroke"
        );
        let asset = self.terrain_asset().context("create a landscape first")?;
        ensure!(
            self.actors
                .get(actor)
                .is_some_and(|item| item.asset == asset && item.visible),
            "select a visible landscape"
        );
        let terrain = self.terrain.as_mut().context("create a landscape first")?;
        let mut changed = false;
        for &hit in hits {
            changed |= terrain.dab_with(hit, settings, tool)?;
        }
        if changed {
            self.assets[asset].mesh = terrain.mesh();
        }
        Ok(changed)
    }

    pub(crate) fn landscape_heightmap_pixels(&self, z_scale: f32, flip: bool) -> Result<Vec<u16>> {
        self.terrain
            .as_ref()
            .context("Create a landscape first")?
            .heightmap_pixels(z_scale, flip)
    }

    pub(crate) fn terrain_record(&self) -> Option<&landscape::TerrainRecord> {
        self.terrain.as_ref().map(|t| &t.record)
    }

    pub(crate) fn terrain_weight_layers(&self) -> Option<&landscape::weightmap::WeightLayers> {
        self.terrain_record().map(|r| &r.weights)
    }

    pub fn terrain_edits(&self) -> Option<landscape::TerrainRecord> {
        Some(self.terrain.as_ref()?.record.clone())
    }

    pub fn restore_terrain(&mut self, snapshot: landscape::TerrainRecord) -> Result<()> {
        let asset = self.terrain_asset().context("create a landscape first")?;
        let terrain = landscape::Terrain::new(snapshot)?;
        self.assets[asset].mesh = terrain.mesh();
        self.terrain = Some(terrain);
        Ok(())
    }

    pub fn reset_terrain(&mut self) -> Result<()> {
        let original = self
            .terrain
            .as_ref()
            .context("create a landscape first")?
            .record
            .without_edits();
        self.restore_terrain(original)
    }

    pub fn save(&self) -> Result<()> {
        self.write_manifest(&self.level.manifest(false), false, false).map(|_| ())
    }

    pub(crate) fn save_recovery(&self) -> Result<bool> {
        self.write_manifest(&self.level.manifest(true), true, false)
    }

    pub(crate) fn clear_recovery(&self) -> Result<()> {
        match fs::remove_file(self.root.join(self.level.manifest(true))) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err).context("remove superseded recovery copy"),
        }
    }

    fn validate_viewport_bookmarks(
        bookmarks: &std::collections::BTreeMap<u8, crate::viewport::ViewportBookmark>,
    ) -> Result<()> {
        ensure!(
            bookmarks.iter().all(|(&slot, mark)| slot < 10 && mark.valid()),
            "Invalid viewport bookmark"
        );
        Ok(())
    }

    fn write_manifest(&self, name: &Path, skip_unchanged: bool, new_only: bool) -> Result<bool> {
        self.write_manifest_with(name, skip_unchanged, new_only, |file, data| {
            file.write_all(data)?;
            Ok(())
        })
    }

    fn write_manifest_with(
        &self, name: &Path, skip_unchanged: bool, new_only: bool,
        write: impl FnOnce(&mut fs::File, &[u8]) -> Result<()>,
    ) -> Result<bool> {
        Self::validate_viewport_bookmarks(&self.viewport_bookmarks)?;
        if name.components().count() > 1 {
            self.level_directory(true)?;
        }
        let path = self.root.join(name);
        let protected = !new_only && !skip_unchanged;
        let original = if protected {
            match path.symlink_metadata() {
                Ok(_) => Some(Self::read_manifest(&path)
                    .context("Refusing to overwrite an unreadable or unsupported save; use Save Current Level As")?.1),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => return Err(err).context("Check existing scene before saving"),
            }
        } else {
            None
        };
        Self::validate_simulation_budget(&self.actors)?;
        for actor in &self.actors {
            self.validate_actor(actor)?;
        }
        self.validate_classes(&self.actors)?;
        self.sequence.validate(&self.actors)?;
        self.blueprint.validate(self.actors.len())?;
        self.widget_blueprint.validate()?;
        self.widget_blueprint.validate_actors(self.actors.len())?;
        ensure!(self.world.partition.valid(), "invalid world partition configuration");
        let level = Level::from_manifest_path(name);
        let is_recovery = name == level.manifest(true);
        let mut world_copy = self.world.clone();
        let mut actors_copy = self.actors.clone();
        let use_ofpa = !is_recovery && world_copy.ofpa_enabled && !actors_copy.is_empty();
        let staged = use_ofpa.then(|| {
            stage_external_actors(&self.root, &level, &mut actors_copy, &mut world_copy)
        }).transpose()?;
        let manifest = Manifest {
            version: 1,
            assets: self
                .assets
                .iter()
                .enumerate()
                .map(|(i, a)| AssetRef {
                    name: a.name.clone(),
                    file: a.file.clone(),
                    builtin: a.builtin,
                    material_overrides: self
                        .material_overrides
                        .get(&i)
                        .cloned()
                        .unwrap_or_default(),
                })
                .collect(),
            actors: if use_ofpa { Vec::new() } else { actors_copy },
            external_actors: use_ofpa,
            external_actor_snapshot: staged.as_ref().map(|stage| stage.snapshot.clone()),
            world: world_copy,
            retargeted: self.retargeted.clone(),
            outliner_folders: self.outliner_folders.clone(),
            sequence: self.sequence.clone(),
            blueprint: self.blueprint.clone(),
            widget_blueprint: self.widget_blueprint.clone(),
            viewport_bookmarks: self.viewport_bookmarks.clone(),
            pose_library: self.pose_library.clone(),
            outdoor: self.outdoor,
            terrain: self.terrain_edits().unwrap_or_default(),
        };
        let mut data = serde_json::to_vec_pretty(&manifest)?;
        data.push(b'\n');
        ensure!(
            data.len() as u64 <= Self::MAX_MANIFEST,
            "scene manifest exceeds 8 MiB; remove unused animation tracks or assets before saving"
        );
        if skip_unchanged {
            if let Ok(metadata) = path.symlink_metadata() {
                if metadata.is_file() && metadata.len() == data.len() as u64 {
                    if let Ok(file) = fs::File::open(&path) {
                        let mut previous = Vec::with_capacity(data.len());
                        if file
                            .take(Self::MAX_MANIFEST + 1)
                            .read_to_end(&mut previous)
                            .is_ok()
                            && previous == data
                        {
                            return Ok(false);
                        }
                    }
                }
            }
        }
        let mut file = tempfile::NamedTempFile::new_in(path.parent().context("scene directory")?)?;
        write(file.as_file_mut(), &data).context("write staged scene manifest")?;
        file.as_file().sync_all()?;
        if new_only || (protected && original.is_none()) {
            file.persist_noclobber(path).context("create level without overwriting")?;
        } else {
            if let Some(original) = original {
                let current = Self::read_manifest(&path).context("Saved scene changed during Save")?.1;
                ensure!(current == original, "Saved scene changed during Save; kept the current file");
            }
            file.persist(path).context("save scene manifest")?;
        }
        if let Some(stage) = staged { stage.published(); }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_focus_distance_defaults_and_named_saves_protect_unreadable_originals() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Legacy Camera")?;
        let cam = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
        project.save()?;
        let file = project.root.join(Project::MANIFEST);
        let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        let camera = legacy["actors"][cam]["scene"]["settings"].as_object_mut()
            .context("expected legacy camera record")?;
        assert!(camera.remove("focus_distance").is_some());
        let legacy = serde_json::to_vec(&legacy)?;
        fs::write(&file, &legacy)?;
        let open = Project::open_existing(&project.root)?;
        let Some(SceneActor::CineCamera(settings)) = open.actors[cam].scene else { bail!("missing camera") };
        assert_eq!(settings.focus_distance, default_camera_focus_distance());
        assert_eq!(fs::read(&file)?, legacy, "opening older files must not migrate them on disk");
        open.save()?;
        assert!(String::from_utf8(fs::read(&file)?)?.contains("focus_distance"));
        let named = Level::named("Alternate")?;
        open.write_new_level(&named, false)?;
        let alt_path = open.root.join(named.manifest(false));
        let alternate = open.open_level(&named, false)?;
        let mut future: serde_json::Value = serde_json::from_slice(&fs::read(&alt_path)?)?;
        future["version"] = 987.into();
        let unsupported = serde_json::to_vec(&future)?;
        fs::write(&alt_path, &unsupported)?;
        for (path, bytes, opened) in [
            (&file, b"{unreadable".as_slice(), &open), (&alt_path, unsupported.as_slice(), &alternate)
        ] {
            fs::write(path, bytes)?;
            let error = opened.save().expect_err("save must not overwrite unreadable or future manifests");
            assert!(format!("{error:#}").contains("Refusing to overwrite"));
            assert_eq!(fs::read(path)?, bytes);
        }
        alternate.write_new_level(&Level::named("Safe Alternate Copy")?, false)?;
        assert_eq!(fs::read(&alt_path)?, unsupported);
        Ok(())
    }

    #[test]
    fn relink_restores_moved_content_without_rewriting_any_level_or_asset_reference() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Moved Assets")?;
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb");
        let asset = project.import(&src)?;
        let actor = project.place(asset)?;
        project.actors[actor].animation_sections.push(crate::rig::Section {
            playback: crate::rig::Playback::new(0), end: 15,
        });
        project.save()?;
        let alt = Level::named("Alternate")?;
        project.write_new_level(&alt, false)?;
        let main_path = project.root.join(Project::MANIFEST);
        let alt_path = project.root.join(alt.manifest(false));
        let original_main = fs::read(&main_path)?;
        let original_alt = fs::read(&alt_path)?;
        let leaf = &project.assets[asset].file;
        let content = project.root.join("Content");
        let bytes = fs::read(content.join(leaf))?;
        let donor = dir.path().join("Moved Content");
        fs::rename(&content, &donor)?;
        let missing = project.open_level(&alt, false).err().context("expected broken link")?
            .downcast::<MissingContentAsset>()?;
        assert_eq!(&missing.file, leaf);
        assert!(!content.exists(), "opening a missing project must not create an empty asset folder");
        let wrong = dir.path().join("Wrong donor");
        fs::create_dir(&wrong)?;
        fs::write(wrong.join(leaf), b"not an authentic glb")?;
        assert!(missing.restore_from(&wrong).is_err());
        assert!(!content.exists());
        assert_eq!(missing.restore_from(&donor)?, 1);
        assert_eq!(fs::read(content.join(leaf))?, bytes);
        assert_eq!(fs::read(donor.join(leaf))?, bytes);
        assert_eq!(fs::read(main_path)?, original_main);
        assert_eq!(fs::read(alt_path)?, original_alt);
        assert!(missing.restore_from(&donor).is_err(), "repeat must not overwrite");
        for reopened in [Project::open_existing(&project.root)?, project.open_level(&alt, false)?] {
            assert_eq!(&reopened.assets[asset].file, leaf);
            assert_eq!(reopened.actors[actor].asset, asset);
            assert_eq!(reopened.actors[actor].animation_sections, project.actors[actor].animation_sections);
        }
        Ok(())
    }

    #[test]
    fn saving_refuses_an_on_disk_edit_between_staging_and_commit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Concurrent Edit")?;
        let path = project.root.join(Project::MANIFEST);
        let mut updated: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        updated["sequence"]["fps"] = 30.into();
        let updated = serde_json::to_vec(&updated)?;
        project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        let error = project.write_manifest_with(Path::new(Project::MANIFEST), false, false, |f, bytes| {
            f.write_all(bytes)?;
            fs::write(&path, &updated)?;
            Ok(())
        }).unwrap_err();
        assert!(format!("{error:#}").contains("Saved scene changed during Save"), "{error:#}");
        assert_eq!(fs::read(&path)?, updated);
        assert_eq!(Project::open_existing(&project.root)?.sequence.fps, 30);
        Ok(())
    }

    #[test]
    fn project_refuses_bad_clip_ranges_references_and_triple_overlap_without_repair() -> Result<()> {
        use crate::rig::{Playback, Section};
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Clip validation")?;
        let asset = project.import(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/import/two-joint-arm.glb"))?;
        let actor = project.place(asset)?;
        let section = |start_frame, end, clip| Section {
            playback: Playback { start_frame, ..Playback::new(clip) }, end,
        };
        project.actors[actor].animation_sections = vec![section(0, 24, 0)];
        project.save()?;
        let path = project.root.join(Project::MANIFEST);
        let valid: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        let cases = [
            (vec![section(10, 5, 0)], "inverted"),
            (vec![section(0, 24, usize::MAX)], "missing animation clip"),
            (vec![section(0, 24, 0), section(4, 30, 0), section(8, 36, 0)], "overlap"),
        ];
        for (clips, message) in cases {
            let mut data = valid.clone();
            data["actors"][actor]["animation_sections"] = serde_json::to_value(clips)?;
            let corrupt = serde_json::to_vec(&data)?;
            fs::write(&path, &corrupt)?;
            let result = Project::open_existing(&project.root);
            assert!(result.is_err_and(|e| format!("{e:#}").contains(message)), "expected {message}");
            assert_eq!(fs::read(&path)?, corrupt, "open must not silently repair a source file");
        }
        Ok(())
    }

    #[test]
    fn interrupted_scene_save_keeps_manifest_and_its_external_actor_generation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for ofpa in [false, true] {
            let mut project = Project::create(dir.path(), if ofpa { "OFPA" } else { "Inline" })?;
            project.world.ofpa_enabled = ofpa;
            let kept = project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
            project.actors[kept].name = "Original".into();
            project.place_scene_actor(SceneActorKind::PointLight, Vec3::X)?;
            project.save()?;
            let path = project.root.join(Project::MANIFEST);
            let old = fs::read(&path)?;
            project.actors[kept].name = "Edit".into();
            project.actors.pop();
            project.save_recovery()?;
            for failure in [std::io::ErrorKind::StorageFull, std::io::ErrorKind::PermissionDenied] {
                let error = project.write_manifest_with(Path::new(Project::MANIFEST), false, false,
                    |file, data| {
                        if failure == std::io::ErrorKind::StorageFull {
                            file.write_all(&data[..data.len()/2])?;
                        }
                        Err(std::io::Error::from(failure).into())
                    }).unwrap_err();
                assert!(format!("{error:#}").contains("write staged scene manifest"));
                assert_eq!(fs::read(&path)?, old);
            }
            let reopen = Project::open_existing(&project.root)?;
            assert_eq!(reopen.actors.len(), 2, "old actor deletion was not published");
            assert_eq!(reopen.actors[kept].name, "Original");
            assert_eq!(Project::open_recovery(&project.root)?.actors[kept].name, "Edit");
            if ofpa {
                assert_eq!(fs::read_dir(external_actors_dir(&project.root, &Level::Main))?.count(), 1);
            }
            project.save()?;
            let newer = Project::open_existing(&project.root)?;
            assert_eq!(newer.actors.len(), 1);
            assert_eq!(newer.actors[kept].name, "Edit");
            if ofpa {
                // Backups that still reference the old generation remain readable.
                let snapshot: Manifest = serde_json::from_slice(&old)?;
                let actors = load_external_actors(&project.root, &Level::Main, snapshot.external_actor_snapshot.as_ref())?;
                assert_eq!(actors.len(), 2);
                assert_eq!(actors[kept].name, "Original");
            }
        }
        Ok(())
    }

    #[test]
    fn legacy_external_actors_open_and_migrate_without_rewriting_old_files() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut project = Project::create(folder.path(), "Legacy OFPA")?;
        project.world.ofpa_enabled = true;
        project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        project.save()?;
        let manifest = project.root.join(Project::MANIFEST);
        let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        let snapshot = legacy.as_object_mut().unwrap().remove("external_actor_snapshot").unwrap();
        let base = external_actors_dir(&project.root, &Level::Main);
        let generation = base.join(snapshot["directory"].as_str().unwrap());
        let actor = fs::read_dir(generation)?.next().unwrap()?;
        let fixed = base.join(actor.file_name());
        fs::copy(actor.path(), &fixed)?;
        let original = fs::read(&fixed)?;
        fs::write(&manifest, serde_json::to_vec_pretty(&legacy)?)?;
        let mut opened = Project::open_existing(&project.root)?;
        assert_eq!(opened.actors.len(), 1);
        opened.actors[0].name = "Migrated".into();
        opened.save()?;
        assert_eq!(fs::read(fixed)?, original);
        assert_eq!(Project::open_existing(&project.root)?.actors[0].name, "Migrated");
        Ok(())
    }

    #[test]
    fn viewport_bookmarks_round_trip_without_changing_legacy_manifests() -> Result<()> {
        use crate::viewport::{OrbitCamera, Projection, ViewConfig, ViewportBookmark};
        let dir = tempfile::tempdir()?;
        let mut project = Project::open(dir.path())?;
        project.save()?;
        assert!(!fs::read_to_string(dir.path().join(Project::MANIFEST))?.contains("viewport_bookmarks"));
        let mark = ViewportBookmark {
            camera: OrbitCamera::outdoor(),
            config: ViewConfig {
                projection: Projection::Top, fov_deg: 36., near_clip: Some(0.1), far_clip: Some(145.),
            },
        };
        project.viewport_bookmarks.insert(4, mark);
        project.save()?;
        let mut reopened = Project::open_existing(dir.path())?;
        assert_eq!(reopened.viewport_bookmarks.get(&4), Some(&mark));
        reopened.viewport_bookmarks.insert(10, mark);
        assert!(reopened.save().is_err());
        assert_eq!(Project::open_existing(dir.path())?.viewport_bookmarks.len(), 1);
        reopened.viewport_bookmarks.clear();
        reopened.save()?;
        assert!(Project::open_existing(dir.path())?.viewport_bookmarks.is_empty());
        Ok(())
    }

    #[test]
    fn native_scene_entities_share_proxy_and_round_trip_without_outdoor_template() -> Result<()> {
        use SceneActorKind::*;
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "typed-actors")?;
        let kinds = [
            Empty,
            Camera,
            CineCamera,
            DirectionalLight,
            PointLight,
            SpotLight,
            RectLight,
            SkyLight,
            HeightFog,
            SkyAtmosphere,
            Volume,
            LevelSequence,
        ];
        for (i, kind) in kinds.into_iter().enumerate() {
            let id = project.place_scene_actor(kind, Vec3::new(i as f32, 2., -1.))?;
            assert_eq!(id, i);
            assert_eq!(project.actors[id].name, kind.label());
            assert_eq!(project.actors[id].scene.unwrap().kind(), kind);
        }
        assert_eq!(project.assets.len(), 1);
        assert_eq!(project.assets[0].builtin, Some(Builtin::SceneProxy));
        assert!(project.assets[0].mesh.vertices.is_empty());
        assert!(project.place(0).is_err());
        let duplicate = project.place_scene_actor(Camera, Vec3::ZERO)?;
        assert_eq!(project.actors[duplicate].name, "Camera Actor 2");
        let SceneActor::Camera(mut lens) = project.actors[1].scene.unwrap() else {
            unreachable!()
        };
        lens.fov_deg = 70.;
        project.actors[1].scene = Some(SceneActor::Camera(lens));
        project.save()?;
        let reopened = Project::open_existing(&project.root)?;
        assert!(!reopened.outdoor);
        assert_eq!(reopened.actors.len(), project.actors.len());
        assert!(reopened
            .actors
            .iter()
            .zip(&project.actors)
            .all(|(a, b)| a.scene == b.scene && a.position == b.position));
        assert_eq!(reopened.actors[1].scene, Some(SceneActor::Camera(lens)));
        Ok(())
    }

    #[test]
    fn point_and_spot_source_watts_roundtrip_without_changing_saved_units() -> Result<()> {
        for kind in [SceneActorKind::SpotLight, SceneActorKind::PointLight] {
            let (SceneActor::PointLight(mut l) | SceneActor::SpotLight(mut l)) = kind.settings()
                else { unreachable!() };
            l.inverse_square_falloff = true;
            for w in [0., 0.01, 50., 850., 5500., LightSettings::MAX_SOURCE_WATTS] {
                l.intensity = LightSettings::intensity_from_watts(w);
                assert!((l.source_watts() - w).abs() <= w * 2e-7);
                let json = serde_json::to_value(l)?;
                assert!(json.get("source_watts").is_none());
                assert_eq!(serde_json::from_value::<LightSettings>(json)?, l);
            }
            // Unit-albedo Lambertian normal to a 4π W source at 1 m:
            // one unit of irradiance, 1/π outgoing radiance, before range fade.
            let unit = LightSettings::intensity_from_watts(4. * std::f32::consts::PI);
            assert!((unit - std::f32::consts::FRAC_1_PI).abs() < 1e-6);
        }
        Ok(())
    }

    #[test]
    fn light_optics_reopen_and_reject_out_of_range_values() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "light-optics")?;
        let index = project.place_scene_actor(SceneActorKind::SpotLight, Vec3::ZERO)?;
        let Some(SceneActor::SpotLight(mut light)) = project.actors[index].scene else { unreachable!() };
        light.shadow_source_size = Some(0.2);
        light.contact_shadow_length = Some(0.45);
        project.actors[index].scene = Some(SceneActor::SpotLight(light));
        project.save()?;
        assert_eq!(Project::open_existing(&project.root)?.actors[index].scene, Some(SceneActor::SpotLight(light)));
        light.shadow_source_size = Some(1.1);
        project.actors[index].scene = Some(SceneActor::SpotLight(light));
        assert!(project.save().is_err());
        light.shadow_source_size = Some(0.2);
        light.contact_shadow_length = Some(-0.1);
        project.actors[index].scene = Some(SceneActor::SpotLight(light));
        assert!(project.save().is_err());
        Ok(())
    }

    #[test]
    fn spot_inner_angle_validates_and_preserves_legacy_json() -> Result<()> {
        let SceneActor::SpotLight(legacy) = SceneActorKind::SpotLight.settings()
        else { unreachable!() };
        let json = serde_json::to_value(legacy)?;
        assert!(json.get("spot_inner_cone_deg").is_none());
        let decoded: LightSettings = serde_json::from_value(json)?;
        assert_eq!(decoded, legacy);
        for angle in [-1., legacy.cone_deg + 0.1, f32::NAN] {
            assert!(!SceneActor::SpotLight(LightSettings {
                spot_inner_cone_deg: Some(angle), ..legacy
            }).valid());
        }
        let mut explicit = LightSettings { spot_inner_cone_deg: Some(legacy.cone_deg), ..legacy };
        assert!(SceneActor::SpotLight(explicit).valid());
        assert!(!SceneActor::PointLight(explicit).valid());
        explicit.cone_deg = 9.;
        explicit.clamp_spot_inner_cone();
        assert_eq!(explicit.spot_inner_cone_deg, Some(9.));
        assert!(SceneActor::SpotLight(explicit).valid());
        Ok(())
    }

    #[test]
    fn invalid_scene_actor_edit_never_replaces_saved_project() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "invalid-actors")?;
        let i = project.place_scene_actor(SceneActorKind::SpotLight, Vec3::ZERO)?;
        project.save()?;
        let valid = fs::read(project.root.join(Project::MANIFEST))?;
        let SceneActor::SpotLight(mut settings) = project.actors[i].scene.unwrap() else {
            unreachable!()
        };
        settings.cone_deg = 90.;
        project.actors[i].scene = Some(SceneActor::SpotLight(settings));
        assert!(project.save().is_err());
        project.actors[i].scene = None;
        assert!(project.save().is_err());
        let index = project.actors.len();
        assert!(project
            .place_scene_actor(SceneActorKind::SkyLight, Vec3::splat(f32::INFINITY))
            .is_err());
        assert_eq!(project.actors.len(), index);
        assert_eq!(valid, fs::read(project.root.join(Project::MANIFEST))?);
        Ok(())
    }

    #[test]
    fn utf8_bom_manifest_opens_without_rewriting_the_file() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut project = Project::create(temp.path(), "Windows scene")?;
        project.place_scene_actor(SceneActorKind::Empty, Vec3::ZERO)?;
        project.save()?;
        let path = project.root.join(Project::MANIFEST);
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend(fs::read(&path)?);
        fs::write(&path, &bytes)?;
        let reopened = Project::open_existing(&path)?;
        assert_eq!(reopened.actors.len(), 1);
        assert_eq!(fs::read(path)?, bytes);
        Ok(())
    }

    #[test]
    fn oversized_manifest_is_rejected_on_load() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = Project::create(temp.path(), "oversized")?;
        let file = fs::OpenOptions::new()
            .write(true)
            .open(project.root.join(Project::MANIFEST))?;
        file.set_len(Project::MAX_MANIFEST + 1)?;
        let err = Project::open_existing(&project.root)
            .err()
            .expect("must reject oversized manifests");
        assert!(err.to_string().contains("too large"));
        Ok(())
    }

    #[test]
    fn terrain_holes_persist_and_can_be_painted_back_in_project() -> Result<()> {
        use landscape::{Brush, BrushSettings};
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "holes")?;
        let actor = project.create_terrain()?;
        let ray = Vec3::new(0.3, 15., 0.5);
        let point = project.terrain_hit(actor, ray, -Vec3::Y).unwrap();
        let brush = BrushSettings {
            radius: 5.,
            strength: 1.,
            ..Default::default()
        };
        let original_faces = project.assets[project.actors[actor].asset]
            .mesh
            .vertices
            .len();
        assert!(project.brush_terrain_with(
            actor,
            point,
            brush,
            Brush::Visibility { hidden: true }
        )?);
        project.save()?;
        let mut p = Project::open_existing(&project.root)?;
        assert!(p.terrain_hit(actor, ray, -Vec3::Y).is_none());
        let hit = p.terrain_hit_through_holes(actor, ray, -Vec3::Y).unwrap();
        assert_eq!(hit, point);
        assert!(p.brush_terrain_with(actor, hit, brush, Brush::Visibility { hidden: false })?);
        assert_eq!(p.terrain_hit(actor, ray, -Vec3::Y), Some(point));
        assert_eq!(
            p.assets[p.actors[actor].asset].mesh.vertices.len(),
            original_faces
        );
        Ok(())
    }

    #[test]
    fn editable_terrain_world_hit_round_trip_restore_and_reset() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "editable-terrain")?;
        assert!(project.terrain_actor().is_none());
        let i = project.create_terrain()?;
        assert_eq!(project.create_terrain()?, i);
        project.actors[i].position = Vec3::new(20., 3., -8.);
        project.actors[i].scale = 2.;
        let o = Vec3::new(20., 100., -8.);
        let hit = project.terrain_hit(i, o, -Vec3::Y).unwrap();
        assert_eq!(hit, Vec3::ZERO);
        let original = project.terrain_edits().unwrap();
        assert!(project.brush_terrain(i, hit, 6.0, 1.0, landscape::Brush::Raise)?);
        assert!(project.brush_terrain(
            i,
            hit,
            6.0,
            1.0,
            landscape::Brush::Paint([0.1, 0.3, 0.6])
        )?);
        let current = project.terrain_edits().unwrap();
        let height = project.terrain_world_hit(i, o, -Vec3::Y).unwrap().y;
        assert!((height - 6.6).abs() < 1e-3);
        project.restore_terrain(original)?;
        assert!((project.terrain_world_hit(i, o, -Vec3::Y).unwrap().y - 3.).abs() < 1e-3);
        project.restore_terrain(current)?;
        project.actors[i].material_tint = Some([0.1, 0.3, 0.6]);
        project.save()?;
        let mut reopened = Project::open_existing(&project.root)?;
        assert_eq!(reopened.terrain_actor(), Some(i));
        assert_eq!(reopened.actors[i].material_tint, Some([0.1, 0.3, 0.6]));
        let a = &project.assets[project.actors[i].asset].mesh.vertices;
        let b = &reopened.assets[reopened.actors[i].asset].mesh.vertices;
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(a),
            bytemuck::cast_slice::<_, u8>(b)
        );
        reopened.reset_terrain()?;
        assert!((reopened.terrain_world_hit(i, o, -Vec3::Y).unwrap().y - 3.).abs() < 1e-3);
        Ok(())
    }

    #[test]
    fn outdoor_template_round_trips_builtins_and_actor_edits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project =
            Project::create_with_starter(dir.path(), "Landscape test", Starter::Outdoor)?;
        assert!(project.outdoor);
        assert_eq!(project.assets.len(), 3);
        assert_eq!(project.actors.len(), 6);
        assert!(!project.actors.iter().any(|actor| project.assets[actor.asset].builtin == Some(Builtin::Stage)));
        assert_eq!(
            project
                .actors
                .iter()
                .filter(|a| a.scene.is_some_and(SceneActor::environment_member))
                .count(),
            5
        );
        let fog_index = project.actors.iter().position(|a| {
            matches!(a.scene, Some(SceneActor::HeightFog(_)))
        }).unwrap();
        assert!(matches!(project.actors[fog_index].scene,
            Some(SceneActor::HeightFog(fog)) if fog.density == 0.0015));
        if let Some(SceneActor::HeightFog(fog)) = &mut project.actors[fog_index].scene {
            fog.density = 0.02;
            fog.sun_scattering = 0.85;
            fog.spotlight_scattering = 0.25;
        }
        project.add_outdoor_lighting()?;
        assert!(matches!(project.actors[fog_index].scene,
            Some(SceneActor::HeightFog(fog)) if fog.density == 0.02));
        assert_eq!(project.assets[0].builtin, Some(Builtin::Landscape));
        assert_eq!(project.assets[1].builtin, Some(Builtin::Stage));
        assert!(project.assets[..2]
            .iter()
            .all(|a| !a.mesh.vertices.is_empty()));
        assert_eq!(fs::read_dir(project.root.join("Content"))?.count(), 0);
        project.actors[0].visible = false;
        project.actors[1].position.x = 3.;
        project.save()?;
        let reopened = Project::open_existing(&project.root)?;
        assert!(reopened.outdoor);
        assert!(matches!(reopened.actors[fog_index].scene,
            Some(SceneActor::HeightFog(fog)) if fog.sun_scattering == 0.85 && fog.spotlight_scattering == 0.25));
        assert!(reopened.terrain_record().unwrap().reference_grid);
        assert!(reopened.assets[0].mesh.reference_grid);
        assert!(!landscape::TerrainRecord::default().reference_grid);
        assert_eq!(
            reopened.assets[0].mesh.vertices.len(),
            project.assets[0].mesh.vertices.len()
        );
        assert!(!reopened.actors[0].visible);
        assert_eq!(reopened.actors[1].position.x, 3.);
        let blank = Project::create(dir.path(), "Blank test")?;
        assert!(!blank.outdoor && blank.actors.is_empty());
        Ok(())
    }

    #[test]
    fn import_place_save_and_reopen_independent_objects() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Triangle.obj");
        fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
        let root = dir.path().join("project");
        let mut project = Project::open(&root)?;
        let asset = project.import(&path)?;
        let first = project.place(asset)?;
        let second = project.place(asset)?;
        project.actors[second].position.x = 2.;
        project.actors[second].visible = false;
        project.save()?;
        fs::remove_file(&path)?;
        let opened = Project::open(&root)?;
        assert_eq!(opened.assets[0].mesh.vertices.len(), 3);
        assert_eq!(opened.actors[first].name, "Triangle");
        assert_eq!(opened.actors[second].name, "Triangle 2");
        assert_eq!(opened.actors[second].position.x, 2.);
        assert!(!opened.actors[second].visible);
        Ok(())
    }

    #[test]
    fn malformed_asset_leaves_no_entry_or_copy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("empty.obj");
        fs::write(&path, "")?;
        let mut project = Project::open(&dir.path().join("project"))?;
        assert!(project.import(&path).is_err());
        assert!(project.assets.is_empty());
        assert_eq!(fs::read_dir(project.root.join("Content"))?.count(), 0);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn cine_near_clip_roundtrips_without_changing_legacy_camera() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut project = Project::open(dir.path())?;
    let a = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    let b = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::ZERO)?;
    let Some(SceneActor::CineCamera(c)) = project.actors[a].scene.as_mut() else { unreachable!() };
    c.near_clip_m = Some(0.1);
    project.save()?;
    let reopened = Project::open_existing(dir.path())?;
    let Some(SceneActor::CineCamera(a)) = reopened.actors[a].scene else { unreachable!() };
    let Some(SceneActor::CineCamera(b)) = reopened.actors[b].scene else { unreachable!() };
    let fallback = crate::viewport::ViewConfig { near_clip: Some(0.02), far_clip: Some(250.), ..Default::default() };
    assert_eq!(a.view_config(fallback).near_clip, Some(0.1));
    assert_eq!(a.view_config(fallback).far_clip, Some(250.));
    assert_eq!(b.view_config(fallback).near_clip, Some(0.02));
    assert!(!SceneActor::CineCamera(CameraSettings { near_clip_m: Some(-1.), ..a }).valid());
    Ok(())
}

#[cfg(test)]
#[test]
fn camera_post_overrides_layer_over_project_grade_and_validate() -> anyhow::Result<()> {
    use crate::viewport::DisplayGrade;
    let base = DisplayGrade { contrast: 1.2, saturation: 0.9, vignette: 0.1, bloom_taps: 0, ..Default::default() };
    let post = PostProcessSettings {
        vignette: Some(0.65),
        bloom: Some(0.8),
        bloom_threshold: Some(3.),
        ..Default::default()
    };
    let graded = post.apply(base);
    assert_eq!(graded.contrast, 1.2);
    assert_eq!(graded.saturation, 0.9);
    assert_eq!(graded.vignette, 0.65);
    assert_eq!(graded.bloom, 0.8);
    assert_eq!(graded.bloom_threshold, 3.);
    assert_eq!(graded.bloom_taps, 16, "camera bloom enables the default filter budget");
    let project_bloom = DisplayGrade { bloom: 0.3, bloom_taps: 4, ..Default::default() };
    assert_eq!(post.apply(project_bloom).bloom_taps, 4);
    assert!(PostProcessSettings::default().is_empty());
    for bad in [
        PostProcessSettings { contrast: Some(0.1), ..Default::default() },
        PostProcessSettings { saturation: Some(f32::NAN), ..Default::default() },
        PostProcessSettings { vignette: Some(-0.1), ..Default::default() },
        PostProcessSettings { bloom_threshold: Some(0.), ..Default::default() },
        PostProcessSettings { lens_flare_threshold: Some(100.), ..Default::default() },
    ] {
        assert!(!bad.valid());
        assert!(!SceneActor::Camera(CameraSettings { post: Some(bad), ..SceneActorKind::Camera.settings().into_camera() }).valid());
    }
    let saved: CameraSettings = serde_json::from_str(r#"{"fov_deg":45,"aperture":2.8,"focus_distance":10}"#)?;
    assert_eq!(saved.post, None);
    assert_eq!(saved.shake, None);
    let camera = CameraSettings { post: Some(post), ..saved };
    let roundtrip: CameraSettings = serde_json::from_slice(&serde_json::to_vec(&camera)?)?;
    assert_eq!(roundtrip, camera);
    Ok(())
}

#[cfg(test)]
#[test]
fn tone_mapper_override_applies_and_snaps_during_blend() {
    use crate::viewport::DisplayGrade;
    let post = PostProcessSettings { tone_mapper: Some(ToneMapper::Aces), ..Default::default() };
    let graded = post.apply(DisplayGrade::default());
    assert!(graded.aces_sdr && !graded.filmic);
    let base = DisplayGrade::default();
    let mut quarter = base;
    post.blend_into(&mut quarter, 0.25);
    assert!(!quarter.aces_sdr, "partial weight keeps the inherited mapper");
    let mut most = base;
    post.blend_into(&mut most, 0.75);
    assert!(most.aces_sdr, "past half weight the override wins");
    let roundtrip: PostProcessSettings =
        serde_json::from_slice(&serde_json::to_vec(&post).unwrap()).unwrap();
    assert_eq!(roundtrip, post);
    assert!(PostProcessSettings { tone_mapper: Some(ToneMapper::Neutral), ..Default::default() }.valid());
}

#[cfg(test)]
#[test]
fn film_curve_and_range_grades_apply_blend_and_validate() {
    use crate::viewport::DisplayGrade;
    let post = PostProcessSettings {
        film_toe: Some(1.2),
        film_shoulder: Some(0.8),
        film_black_clip: Some(0.02),
        film_white_clip: Some(1.5),
        shadows_gain: Some([0.8, 1.0, 1.2]),
        midtones_gain: Some([1.0, 1.1, 0.9]),
        highlights_gain: Some([1.3, 1.2, 1.0]),
        ..Default::default()
    };
    assert!(post.valid());
    assert!(!post.is_empty());
    let graded = post.apply(DisplayGrade::default());
    assert_eq!(graded.film_toe, 1.2);
    assert_eq!(graded.film_shoulder, 0.8);
    assert_eq!(graded.film_black_clip, 0.02);
    assert_eq!(graded.film_white_clip, 1.5);
    assert_eq!(graded.shadows, [0.8, 1.0, 1.2]);
    assert_eq!(graded.midtones, [1.0, 1.1, 0.9]);
    assert_eq!(graded.highlights, [1.3, 1.2, 1.0]);

    // A half-weight volume lands halfway between the base and the override.
    let base = DisplayGrade::default();
    let full = post.apply(base);
    let mut half = base;
    post.blend_into(&mut half, 0.5);
    for (a, b) in half.shadows.iter().zip(full.shadows.iter()) {
        assert!((a - (1. + b) * 0.5).abs() < 1e-6);
    }
    assert!((half.film_toe - 0.6).abs() < 1e-6);
    let mut untouched = base;
    post.blend_into(&mut untouched, 0.);
    assert_eq!(untouched, base);
    assert_eq!(post.apply(DisplayGrade::default()), full);

    for bad in [
        PostProcessSettings { film_toe: Some(-2.), ..Default::default() },
        PostProcessSettings { film_black_clip: Some(-0.1), ..Default::default() },
        PostProcessSettings { shadows_gain: Some([-1., 1., 1.]), ..Default::default() },
        PostProcessSettings { highlights_gain: Some([1., f32::NAN, 1.]), ..Default::default() },
    ] {
        assert!(!bad.valid());
    }
    let roundtrip: PostProcessSettings =
        serde_json::from_slice(&serde_json::to_vec(&post).unwrap()).unwrap();
    assert_eq!(roundtrip, post);

    let lens = PostProcessSettings {
        gi: Some(0.4),
        gi_radius: Some(20.),
        spot_bounce: Some(0.6),spot_bounce_full_res:Some(true),
        spot_bounce_dense_sources:Some(true),
        spot_bounce_second:Some(true),
        spot_bounce_reach:Some(24.),
        exposure_min_ev: Some(-3.),
        exposure_max_ev: Some(3.),
        chromatic_aberration_start: Some(0.35),
        ..Default::default()
    };
    assert!(lens.valid());
    let graded = lens.apply(DisplayGrade::default());
    assert_eq!((graded.gi, graded.gi_radius), (0.4, 20.));
    assert_eq!(graded.spot_bounce,0.6);assert!(graded.spot_bounce_full_res);
    assert!(graded.spot_bounce_dense_sources);
    assert!(graded.spot_bounce_second);
    assert_eq!(graded.spot_bounce_reach,24.);
    let mut blended=DisplayGrade::default();lens.blend_into(&mut blended,0.5);
    assert_eq!(blended.spot_bounce,0.3);assert!(!blended.spot_bounce_full_res);
    assert!(!blended.spot_bounce_dense_sources);
    assert!(!blended.spot_bounce_second);
    assert_eq!(blended.spot_bounce_reach,16.);
    lens.blend_into(&mut blended,0.75);assert!(blended.spot_bounce_full_res);
    assert!(blended.spot_bounce_dense_sources);
    assert!(blended.spot_bounce_second);
    assert_eq!(serde_json::from_slice::<PostProcessSettings>(&serde_json::to_vec(&lens).unwrap()).unwrap(),lens);
    assert_eq!(serde_json::from_str::<PostProcessSettings>("{}").unwrap().apply(DisplayGrade::default()).spot_bounce,0.);
    assert_eq!((graded.exposure_min_ev, graded.exposure_max_ev), (-3., 3.));
    assert_eq!(graded.chromatic_aberration_start, 0.35);
    for bad in [
        PostProcessSettings { gi: Some(2.), ..Default::default() },
        PostProcessSettings { gi_radius: Some(0.), ..Default::default() },
        PostProcessSettings { spot_bounce_reach: Some(0.), ..Default::default() },
        PostProcessSettings { spot_bounce_reach: Some(33.), ..Default::default() },
        PostProcessSettings { spot_bounce: Some(1.5), ..Default::default() },
        PostProcessSettings { chromatic_aberration_start: Some(1.5), ..Default::default() },
    ] {
        assert!(!bad.valid());
    }
}

#[cfg(test)]
trait IntoCameraForTest {
    fn into_camera(self) -> CameraSettings;
}

#[cfg(test)]
impl IntoCameraForTest for SceneActor {
    fn into_camera(self) -> CameraSettings {
        match self {
            SceneActor::Camera(settings) => settings,
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
#[test]
fn camera_shake_is_deterministic_bounded_and_seed_sensitive() -> anyhow::Result<()> {
    use crate::viewport::OrbitCamera;
    let state = |camera: &OrbitCamera| {
        let (sy, cy) = camera.yaw.sin_cos();
        let (sp, cp) = camera.pitch.sin_cos();
        let back = Vec3::new(sy * cp, sp, cy * cp);
        (camera.target + back * camera.distance, camera.yaw, camera.pitch)
    };
    let original = OrbitCamera::default();
    let shake = CameraShake::default();
    let mut a = original;
    let mut b = original;
    shake.apply(&mut a, 0.37);
    shake.apply(&mut b, 0.37);
    assert_eq!((a.target, a.yaw, a.pitch), (b.target, b.yaw, b.pitch));
    let (eye0, yaw0, pitch0) = state(&original);
    let (eye1, yaw1, pitch1) = state(&a);
    assert!(eye1.distance(eye0) > 1e-5 && eye1.distance(eye0) <= shake.amplitude_m * 1.8);
    assert!((yaw1 - yaw0).abs() <= shake.rotation_deg.to_radians() * 1.1);
    assert!((pitch1 - pitch0).abs() <= shake.rotation_deg.to_radians() * 1.1);
    let mut other = original;
    CameraShake { seed: 99, ..shake }.apply(&mut other, 0.37);
    assert_ne!((other.target, other.yaw), (a.target, a.yaw));
    // Same authored time yields the same view regardless of frame rate.
    let settings = CameraSettings { shake: Some(shake), ..SceneActorKind::Camera.settings().into_camera() };
    let frame60 = settings.with_shake(original, 30., 60);
    let frame24 = settings.with_shake(original, 12., 24);
    assert_eq!((frame60.target, frame60.yaw, frame60.pitch), (frame24.target, frame24.yaw, frame24.pitch));
    let still = CameraSettings { shake: Some(CameraShake { amplitude_m: 0., rotation_deg: 0., ..shake }), ..settings };
    let static_view = still.with_shake(original, 30., 60);
    assert_eq!((static_view.target, static_view.yaw, static_view.pitch), (original.target, original.yaw, original.pitch));
    assert!(CameraShake { amplitude_m: 3., ..shake }.valid() == false);
    assert!(CameraShake { frequency_hz: 0., ..shake }.valid() == false);
    assert!(!SceneActor::Camera(CameraSettings { shake: Some(CameraShake { rotation_deg: 45., ..shake }), ..settings }).valid());
    Ok(())
}

#[cfg(test)]
#[test]
fn camera_crane_offsets_boom_and_layers_head_controls_over_aim() -> anyhow::Result<()> {
    use crate::project::{CameraCrane, CameraSettings, LookAtTracking, SceneActor, SceneActorKind};
    use crate::viewport::ViewConfig;
    let SceneActor::Camera(base) = SceneActorKind::Camera.settings() else { unreachable!() };
    assert_eq!(base.crane, None);
    let legacy: CameraSettings = serde_json::from_str(
        r#"{"fov_deg":45,"aperture":2.8,"focus_distance":10}"#,
    )?;
    assert_eq!(legacy.crane, None);
    let partial: CameraCrane = serde_json::from_str(r#"{"boom_length_m":6}"#)?;
    assert_eq!(partial, CameraCrane { boom_length_m: 6., ..Default::default() });

    let crane = CameraCrane {
        mast_height_m: 2.,
        boom_length_m: 3.,
        boom_yaw_deg: 90.,
        boom_pitch_deg: 0.,
        head_yaw_deg: 0.,
        head_pitch_deg: 0.,
    };
    let settings = CameraSettings { crane: Some(crane), ..base };
    let view = settings.orbit_view(0, Mat4::IDENTITY, |_| None).unwrap();
    let (eye, forward) = view.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
    assert!(eye.abs_diff_eq(Vec3::new(3., 2., 0.), 1e-5), "boom yaw 90 should place eye on +X: {eye:?}");
    assert!(forward.abs_diff_eq(-Vec3::Z, 1e-5), "head-less crane keeps authored aim");

    let rotated = Mat4::from_rotation_translation(
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        Vec3::new(10., 0., -4.),
    );
    let view = settings.orbit_view(0, rotated, |_| None).unwrap();
    let (rotated_eye, _) = view.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
    assert!(rotated_eye.abs_diff_eq(Vec3::new(10., 2., -7.), 1e-4), "{rotated_eye:?}");

    let looked = CameraSettings {
        look_at: Some(LookAtTracking { enabled: true, target: Some(1), offset: Vec3::ZERO }),
        ..settings
    };
    let view = looked.orbit_view(0, Mat4::IDENTITY, |_| Some(Mat4::IDENTITY)).unwrap();
    let (_, aim) = view.ray_for(1., glam::Vec2::ZERO, ViewConfig::default());
    assert!(aim.abs_diff_eq(Vec3::new(-3., -2., 0.).normalize(), 1e-5), "Look At aims from the boom tip: {aim:?}");

    let headed = CameraSettings {
        crane: Some(CameraCrane { head_yaw_deg: 15., head_pitch_deg: 10., ..crane }),
        ..base
    };
    let view = headed.orbit_view(0, Mat4::IDENTITY, |_| None).unwrap();
    assert!((view.yaw - 15_f32.to_radians()).abs() < 1e-5);
    assert!((view.pitch - 10_f32.to_radians()).abs() < 1e-5);

    let roundtrip: CameraSettings = serde_json::from_slice(&serde_json::to_vec(&settings)?)?;
    assert_eq!(roundtrip, settings);
    for bad in [
        CameraCrane { boom_length_m: 0., ..crane },
        CameraCrane { boom_pitch_deg: 86., ..crane },
        CameraCrane { head_yaw_deg: f32::NAN, ..crane },
        CameraCrane { mast_height_m: -1., ..crane },
    ] {
        assert!(!bad.valid());
        assert!(!SceneActor::Camera(CameraSettings { crane: Some(bad), ..base }).valid());
    }
    Ok(())
}


#[test]
fn camera_roll_preserves_tracked_aim_and_legacy_viewport_bookmarks() -> anyhow::Result<()> {
    use crate::viewport::{OrbitCamera, ViewConfig};
    let level = serde_json::to_value(OrbitCamera::default())?;
    assert!(level.get("roll").is_none());
    assert_eq!(serde_json::from_value::<OrbitCamera>(level)?.roll, 0.);
    let angle = 0.62;
    let transform = Mat4::from_rotation_z(angle);
    let subject = Vec3::new(1., 1., -5.);
    let SceneActor::Camera(base) = SceneActorKind::Camera.settings() else { unreachable!() };
    let settings = CameraSettings {
        look_at: Some(LookAtTracking { enabled: true, target: Some(1), offset: Vec3::ZERO }),
        ..base
    };
    let config = ViewConfig::default();
    let view = settings.orbit_view(0, transform, |_| Some(Mat4::from_translation(subject))).unwrap();
    assert!(view.ray_for(1., glam::Vec2::ZERO, config).1.abs_diff_eq(subject.normalize(), 1e-5));
    assert!((view.roll - angle).abs() < 1e-5);
    let serialized = serde_json::to_vec(&view)?;
    assert_eq!(serde_json::from_slice::<OrbitCamera>(&serialized)?, view);
    // A vertical camera has no world-space horizon; recover its horizontal
    // axis from the authored orientation rather than returning a singular view.
    let vertical = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2) * transform;
    let view = orbit_view_from_transform(vertical).unwrap();
    let right = view.matrix_for(1., config).row(0).truncate().normalize();
    assert!(right.abs_diff_eq(vertical.transform_vector3(Vec3::X), 1e-5));
    Ok(())
}

#[test]
fn orbit_view_from_transform_pilots_any_actor_pose() {
    let tf = Mat4::from_rotation_translation(
        Quat::from_euler(glam::EulerRot::XYZ, -0.3, 0.7, 0.0),
        Vec3::new(4.0, 2.5, -3.0),
    );
    let view = orbit_view_from_transform(tf).expect("valid transform");
    let (eye, forward) = view.ray_for(1., glam::Vec2::ZERO, crate::viewport::ViewConfig::default());
    let expected_forward = tf.transform_vector3(-Vec3::Z).normalize();
    assert!(eye.abs_diff_eq(Vec3::new(4.0, 2.5, -3.0), 1e-4));
    assert!(forward.abs_diff_eq(expected_forward, 1e-4));
}

// Each listed field must survive the project format, change the camera
// grade and produce the same result through a fully weighted volume.
// This tests control routing, not pixel parity between render backends.
#[test]
fn all_post_controls_route_through_cameras_and_volumes() {
    use crate::viewport::DisplayGrade;
    let authored = PostProcessSettings {
        bypass: false,
        contrast: Some(2.), saturation: Some(2.), vignette: Some(0.5), film_grain: Some(0.5),
        bloom: Some(0.75), bloom_threshold: Some(2.), lens_flare: Some(0.5), lens_flare_threshold: Some(3.),
        chromatic_aberration: Some(0.5), temperature: Some(0.5), tint: Some(0.5), gamma: Some(2.),
        sharpen: Some(0.5), lens_distortion: Some(0.5), color_lift: Some([0.5,0.,0.]),
        color_gain: Some([1.,1.5,1.]), color_wheel_gamma: Some(2.), neutral_lut: Some(true),
        auto_exposure: Some(0.5), convolution_bloom: Some(true), ssr: Some(0.5), ssr_max_roughness: Some(0.75),
        ao_radius: Some(1.), ao_intensity: Some(1.), film_toe: Some(0.5), film_shoulder: Some(0.5),
        film_black_clip: Some(0.25), film_white_clip: Some(2.), shadows_gain: Some([1.,2.,1.]),
        midtones_gain: Some([2.,1.,1.]), highlights_gain: Some([1.,1.,2.]), tone_mapper: Some(ToneMapper::Aces),
        gi: Some(0.5), gi_radius: Some(16.), spot_bounce: Some(0.5), spot_bounce_reach: Some(16.),
        spot_bounce_full_res: Some(true), spot_bounce_dense_sources: Some(true),
        spot_bounce_second: Some(true), exposure_min_ev: Some(-3.), exposure_max_ev: Some(3.),
        chromatic_aberration_start: Some(0.5), lens_dirt: Some(1.), pixelation: Some(4.), outline: Some(0.5)
    };
    let values = serde_json::to_value(authored).unwrap();
    let fields = values.as_object().unwrap();
    assert_eq!(fields.len(), 45);
    for (key, value) in fields {
        let post: PostProcessSettings = serde_json::from_value(serde_json::json!({(key):value})).unwrap();
        assert!(post.valid() && !post.is_empty(), "{key}");
        let base = DisplayGrade::default();
        let camera = post.apply(base);
        assert_ne!(base, camera, "{key} did not reach the camera");
        let mut volume = base;
        post.blend_into(&mut volume, 1.);
        assert_eq!(camera, volume, "volume mismatch: {key}");
        let muted = PostProcessSettings { bypass: true, ..post };
        let mut restored: PostProcessSettings = serde_json::from_slice(&serde_json::to_vec(&muted).unwrap()).unwrap();
        assert_eq!(restored.apply(base), base);
        restored.blend_into(&mut volume, 0.75);
        assert_eq!(volume, camera);
        restored.bypass = false;
        assert_eq!(restored, post);
        assert!(serde_json::to_value(restored).unwrap().get("bypass").is_none());
    }
}

#[test]
fn post_override_limits_and_explicit_bloom_off() {
    use crate::viewport::DisplayGrade;
    let base = DisplayGrade { bloom: 1., bloom_taps: 24, ..Default::default() };
    let mut layer = PostProcessSettings {
        convolution_bloom: Some(false), exposure_min_ev: Some(4.), ..Default::default()
    };
    let g = layer.apply(base);
    assert_eq!((g.exposure_min_ev, g.exposure_max_ev, g.bloom_taps), (4., 4., 16));
    layer.exposure_min_ev = None;
    layer.exposure_max_ev = Some(-5.);
    let g = layer.apply(base);
    assert_eq!((g.exposure_min_ev, g.exposure_max_ev), (-5., -5.));
    let mut partial = base;
    layer.blend_into(&mut partial, 0.25);
    assert_eq!(partial.bloom_taps, 24);
    assert!(partial.exposure_min_ev <= partial.exposure_max_ev);
    layer.blend_into(&mut partial, 0.75);
    assert_eq!(partial.bloom_taps, 16);
}
