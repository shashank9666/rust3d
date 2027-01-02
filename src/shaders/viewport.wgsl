struct Camera {
    view_projection: mat4x4<f32>,
    eye: vec4<f32>, ray_x: vec4<f32>, ray_y: vec4<f32>, ray_forward: vec4<f32>,
    view_settings: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
struct PreviewLight {
    position_kind: vec4<f32>,
    direction_range: vec4<f32>,
    color_power: vec4<f32>,
    shape: vec4<f32>,
    shadow_optics: vec4<f32>,
};
struct Lake {
    center_ripple: vec4<f32>,
    extents_axis: vec4<f32>,
    shallow_clarity: vec4<f32>,
    deep_speed: vec4<f32>,
};
struct SceneEffects {
    control: vec4<f32>,
    sky_ambient: vec4<f32>,
    fog: vec4<f32>,
    atmosphere: vec4<f32>,
    sun: vec4<f32>,
    sun_radiance: vec4<f32>,
    clouds: vec4<f32>,
    cloud_motion: vec4<f32>,
    display: vec4<f32>,
    lights: array<PreviewLight, 8>,
    lake_frame: vec4<f32>,
    lakes: array<Lake,8>,
    aerial: vec4<f32>,
    weather_ground: vec4<f32>,
    season_leaf: vec4<f32>,
    season_ground: vec4<f32>,
    fog_lighting: vec4<f32>,
};
@group(0) @binding(1) var<uniform> scene: SceneEffects;
struct BakedShadow { world_to_atlas: mat4x4<f32>, params: vec4<f32> };
@group(0) @binding(2) var<uniform> shadow: BakedShadow;
@group(0) @binding(3) var shadow_map: texture_2d<f32>;


@group(0) @binding(4) var<uniform> live_shadow: BakedShadow;
@group(0) @binding(5) var live_shadow_map: texture_depth_2d;
@group(0) @binding(6) var<uniform> spot_shadow: BakedShadow;
@group(0) @binding(7) var spot_shadow_map: texture_depth_2d;
@group(0) @binding(8) var contact_depth_map: texture_depth_2d;

struct Material {
    base: vec4<f32>, params: vec4<f32>, flags: vec4<f32>, emissive: vec4<f32>, clearcoat: vec4<f32>,
    volume: vec4<f32>,
};
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_map: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
@group(1) @binding(3) var mr_map: texture_2d<f32>;
@group(1) @binding(4) var mr_sampler: sampler;
@group(1) @binding(5) var normal_map: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;
@group(1) @binding(7) var emissive_map: texture_2d<f32>;
@group(1) @binding(8) var emissive_sampler: sampler;
@group(1) @binding(9) var occlusion_map: texture_2d<f32>;
@group(1) @binding(10) var occlusion_sampler: sampler;
@group(1) @binding(11) var transmission_map: texture_2d<f32>;
@group(1) @binding(12) var transmission_sampler: sampler;

struct Inputs {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) model_x: vec4<f32>,
    @location(4) model_y: vec4<f32>,
    @location(5) model_z: vec4<f32>,
    @location(6) model_w: vec4<f32>,
    @location(7) selection: vec4<f32>,
};
struct Projected {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) selection: f32,
    @location(3) local: vec3<f32>,
    @location(4) world: vec3<f32>,
    @location(5) @interpolate(flat) surface: f32,
    @location(6) uv_base: vec2<f32>,
    @location(7) uv_mr: vec2<f32>,
    @location(8) uv_normal: vec2<f32>,
    @location(9) sun_visibility: f32,
    @location(10) uv_emissive: vec2<f32>,
    @location(11) uv_ao_transmission: vec4<f32>,
    @location(12) bary: vec3<f32>,
    @location(13) @interpolate(flat) actor_id: u32,
    @location(14) @interpolate(flat) terrain_half_extent: vec2<f32>,
    // At a silhouette the pixel centre can be outside the triangle. Use
    // a covered location for room lookup, but keep centre derivatives
    // for the receiver plane, normal maps, direct shadows and motion.
    @location(15) @interpolate(perspective, centroid) room_world: vec3<f32>,
};

// Keep forward-Z for the existing depth consumers. Two separately rounded
// dot products for Z and W lose the small separation at large translations.
// Evaluate Z = W + (W - far) * near / (far - near) from the same W instead.
fn stable_clip(clip: vec4<f32>, interval: vec2<f32>) -> vec4<f32> {
    let n = interval.x;
    let f = interval.y;
    if n <= 0.0 || f <= n { return clip; }
    let w = clip.w;
    var z = w + (w - f) * (n / (f - n));
    if w < 2.0 * n { z = (w - n) * (f / (f - n)); }
    return vec4<f32>(clip.xy, z, w);
}

fn project_camera(world: vec4<f32>) -> vec4<f32> {
    let clip = camera.view_projection * world;
    if camera.view_settings.x > 0.5 { return clip; }
    return stable_clip(clip, scene.lake_frame.zw);
}

// Live shadow cameras use only binding 0. Only perspective contact depth
// receives the camera interval in the spare parameters of that binding.
fn project_occluder(model: mat4x4<f32>, position: vec3<f32>) -> vec4<f32> {
    let p = vec4<f32>(position, 1.0);
    if camera.eye.z <= 0.0 { return camera.view_projection * model * p; }
    return stable_clip(camera.view_projection * (model * p), camera.eye.zw);
}

fn world_vertex(in: Inputs, vertex: u32, actor_id: u32) -> Projected {
    var out: Projected;
    let world =
        mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w) *
        vec4<f32>(in.position, 1.0);
    out.position = world;
    out.room_world = world.xyz;
    out.world = world.xyz; out.local = in.position; out.surface = in.selection.y;
    // Cofactors transform normals correctly under rotation and non-uniform scale.
    let x = in.model_x.xyz;
    let y = in.model_y.xyz;
    let z = in.model_z.xyz;
    let cofactors = mat3x3<f32>(cross(y, z), cross(z, x), cross(x, y));
    out.normal = cofactors * in.normal * select(-1.0, 1.0, dot(x, cross(y, z)) >= 0.0);
    out.color = in.color;
    let corner = vertex % 3u;
    out.bary = select(vec3<f32>(0.),vec3<f32>(1.),vec3<bool>(corner == 0u, corner == 1u, corner == 2u));
    out.actor_id = actor_id;
    out.selection = in.selection.x;
    out.terrain_half_extent = in.selection.zw;
    out.sun_visibility = clamp(2.0 * length(in.normal) - 1.0, 0.0, 1.0);
    return out;
}

fn project(in: Inputs, vertex: u32, actor_id: u32) -> Projected {
    var out = world_vertex(in, vertex, actor_id);
    out.position = project_camera(out.position);
    return out;
}

// The spotlight capture has its own light matrix and only binds group 0,
// binding 0. It must not read the viewer's scene depth interval (binding 1).
fn project_spot_source(in: Inputs) -> Projected {
    var out = world_vertex(in, 0u, 0u);
    out.position = camera.view_projection * out.position;
    return out;
}

@vertex
fn spot_source_vs(in: Inputs) -> Projected {
    return project_spot_source(in);
}

@vertex
fn spot_source_vs_textured(in: Inputs, @location(8) base: vec2<f32>,
    @location(9) mr: vec2<f32>) -> Projected {
    var out = project_spot_source(in);
    out.uv_base = base;
    out.uv_mr = mr;
    return out;
}

@vertex
fn vs(in: Inputs, @builtin(vertex_index) vertex: u32, @builtin(instance_index) actor_index: u32) -> Projected {
    return project(in, vertex, actor_index);
}

@vertex
fn vs_textured(in: Inputs, @location(8) base: vec2<f32>, @location(9) mr: vec2<f32>,
    @location(10) normal_uv: vec2<f32>, @location(11) emissive_uv: vec2<f32>,
    @location(12) ao_transmission: vec4<f32>,
    @builtin(vertex_index) vertex: u32, @builtin(instance_index) actor_index: u32) -> Projected {
    var out = project(in, vertex, actor_index);
    out.uv_base = base;
    out.uv_mr = mr;
    out.uv_normal = normal_uv;
    out.uv_emissive = emissive_uv;
    out.uv_ao_transmission = ao_transmission;
    return out;
}

@vertex
fn live_depth(in: Inputs) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w);
    return project_occluder(model, in.position);
}

struct DepthMask {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn live_depth_textured(in: Inputs, @location(8) uv: vec2<f32>) -> DepthMask {
    let model = mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w);
    return DepthMask(project_occluder(model, in.position), uv);
}

@fragment
fn live_mask(in: DepthMask) {
    if material.flags.x >= 0.0 && textureSample(base_map, base_sampler, in.uv).a * material.base.a < material.flags.x {
        discard;
    }
}

// Preserve the exact transform grouping used by the main geometry pass.
@vertex
fn selection_vs(in: Inputs) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w);
    let world = model * vec4<f32>(in.position, 1.0);
    return project_camera(world);
}

@vertex
fn selection_vs_textured(in: Inputs, @location(8) uv: vec2<f32>) -> DepthMask {
    let model = mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w);
    let world = model * vec4<f32>(in.position, 1.0);
    return DepthMask(project_camera(world), uv);
}

// Replay beauty coverage at equal depth, with the original alpha test.
@fragment
fn taa_identity_plain(in: Projected) -> @location(0) u32 { return in.actor_id; }

@fragment
fn taa_identity_textured(in: Projected) -> @location(0) u32 {
    let alpha = textureSample(base_map, base_sampler, in.uv_base).a * material.base.a;
    if material.flags.x >= 0.0 && alpha < material.flags.x { discard; }
    return in.actor_id;
}

// Previous local positions interpolate over the CURRENT triangle.
struct TaaDeformed {
    @builtin(position) position:vec4f,
    @location(0) previous_local:vec3f,
    @location(1) uv:vec2f,
    @location(2) @interpolate(flat) row:u32,
};
@vertex
fn taa_deformed_vs(in:Inputs,@location(13) previous_local:vec3f,@builtin(instance_index) row:u32)->TaaDeformed {
    let model=mat4x4f(in.model_x,in.model_y,in.model_z,in.model_w);
    let world=model*vec4f(in.position,1.);
    return TaaDeformed(project_camera(world),previous_local,vec2f(0.),row);
}
@vertex
fn taa_deformed_textured_vs(in:Inputs,@location(8) uv:vec2f,@location(13) previous_local:vec3f,@builtin(instance_index) row:u32)->TaaDeformed {
    let model=mat4x4f(in.model_x,in.model_y,in.model_z,in.model_w);
    let world=model*vec4f(in.position,1.);
    return TaaDeformed(project_camera(world),previous_local,uv,row);
}
@fragment
fn taa_deformed_plain(in:TaaDeformed)->@location(0) vec4f {
    return vec4f(in.previous_local,f32(in.row));
}
@fragment
fn taa_deformed_textured(in:TaaDeformed)->@location(0) vec4f {
    let alpha=textureSample(base_map,base_sampler,in.uv).a*material.base.a;
    if material.flags.x>=0. && alpha<material.flags.x{discard;}
    return vec4f(in.previous_local,f32(in.row));
}

@fragment
fn selection_solid() -> @location(0) f32 { return 1.0; }

@fragment
fn selection_textured(in: DepthMask) -> @location(0) f32 {
    let alpha = textureSample(base_map, base_sampler, in.uv).a * material.base.a;
    if alpha < max(material.flags.x, 0.03) { discard; }
    return 1.0;
}

fn exposed(color: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(clamp(color * camera.view_settings.z, vec3<f32>(0.0), vec3<f32>(65500.0)), 1.0);
}

fn select_color(base: vec3<f32>, amount: f32) -> vec3<f32> {
    return mix(base, vec3<f32>(0.18, 0.55, 1.0), amount * 0.20);
}

struct LightSample { toward: vec3<f32>, radiance: vec3<f32> };

fn sample_light(light: PreviewLight, world: vec3<f32>) -> LightSample {
    let kind = light.position_kind.w;
    let forward = light.direction_range.xyz;
    let radiance = light.color_power.rgb * light.color_power.w;

    if kind == 1.0 {
        let sunlight = select(vec3<f32>(1.0), sun_filter(-forward.y), light.shape.w > 0.5);
        return LightSample(-forward, radiance * sunlight);
    }

    let to_light = light.position_kind.xyz - world;
    let distance_squared = dot(to_light, to_light);
    let toward = to_light / sqrt(max(distance_squared, 0.00000001));
    let range = light.direction_range.w;
    let ratio_squared = distance_squared / (range * range);
    var attenuation: f32;
    if light.shadow_optics.z > 0.5 {
        // Point/spot 1/rÂ² outside a 5 cm core. Squaring the quartic window
        // gives zero intensity and zero slope at the finite influence radius.
        let window = max(1.0 - ratio_squared * ratio_squared, 0.0);
        attenuation = window * window / max(distance_squared, 0.05 * 0.05);
    } else {
        let window = max(1.0 - ratio_squared, 0.0);
        attenuation = window * window / (1.0 + 0.10 * distance_squared);
    }
    let face = dot(-toward, forward);
    if kind == 3.0 {
        let outer = light.shape.x;
        let authored_inner = light.shadow_optics.w;
        if authored_inner == 0.0 {
            attenuation *= smoothstep(outer, mix(outer, 1.0, 0.24), face);
        } else if authored_inner <= outer {
            // Equal angles request a hard edge. smoothstep has undefined results here.
            attenuation *= step(outer, face);
        } else {
            attenuation *= smoothstep(outer, authored_inner, face);
        }
    } else if kind == 4.0 {
        // Finite broad-source approximation for the viewport, not shadow casting.
        let extent = light.shape.y * light.shape.z * 0.25;
        attenuation *= max(face, 0.0) * extent / (extent + 0.16 * distance_squared + 0.0001);
    }
    return LightSample(toward, radiance * attenuation);
}

// Three-by-three box filtering of cached depth; ambient and other lights remain unshadowed.
fn baked_visibility(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    let projected = (shadow.world_to_atlas * vec4<f32>(world + normal * 0.025, 1.0)).xyz;
    if any(projected < vec3<f32>(0.0)) || any(projected >= vec3<f32>(1.0)) { return 1.0; }
    let size = vec2<i32>(textureDimensions(shadow_map));
    let tile = vec2<i32>(projected.xy * vec2<f32>(size));
    var visibility = 0.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let pixel = clamp(tile + vec2<i32>(x, y), vec2<i32>(0), size - 1);
            let depth = textureLoad(shadow_map, pixel, 0).x;
            visibility += select(0.0, 1.0, projected.z <= depth + 0.0025);
        }
    }
    return visibility / 9.0;
}


// In an orthographic shadow map each matrix row is an orthogonal world
// axis scaled into clip space. Tilt the comparison plane per filter tap
// instead of comparing neighboring texels to the center pixel's depth.
fn receiver_shadow_slope(plane: vec3<f32>) -> vec2<f32> {
    let m = live_shadow.world_to_atlas;
    let rx = vec3<f32>(m[0].x, m[1].x, m[2].x);
    let ry = vec3<f32>(m[0].y, m[1].y, m[2].y);
    let rz = vec3<f32>(m[0].z, m[1].z, m[2].z);
    let denom = dot(plane, rz);
    if abs(denom) <= length(plane) * length(rz) * 0.06 { return vec2<f32>(0.0); }
    return -vec2<f32>(dot(plane, rx) / dot(rx, rx), dot(plane, ry) / dot(ry, ry))
        * dot(rz, rz) / denom;
}

// Interpolate visibility, not depth, so a silhouette never creates a
// fictitious blocker between adjacent texels.
fn local_depth_pass(map: texture_depth_2d, q: vec2<i32>, size: vec2<i32>,
                   receiver: vec2<f32>, depth: f32, slope: vec2<f32>) -> f32 {
    let tc = clamp(q, vec2<i32>(0), size - 1);
    let dz = clamp(dot(slope, vec2<f32>(tc) + 0.5 - receiver), -0.014, 0.014);
    return select(0.0, 1.0, depth + dz <= textureLoad(map, tc, 0));
}

fn fractional_local_compare(map: texture_depth_2d, texel: vec2<f32>, depth: f32,
                            size: vec2<i32>, receiver: vec2<f32>, slope: vec2<f32>) -> f32 {
    let grid = texel - 0.5;
    let base = vec2<i32>(floor(grid));
    let f = fract(grid);
    let a = local_depth_pass(map, base, size, receiver, depth, slope);
    let b = local_depth_pass(map, base + vec2<i32>(1, 0), size, receiver, depth, slope);
    let c = local_depth_pass(map, base + vec2<i32>(0, 1), size, receiver, depth, slope);
    let d = local_depth_pass(map, base + vec2<i32>(1, 1), size, receiver, depth, slope);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn depth_in_metres(depth: f32, near: f32, far: f32) -> f32 {
    return near * far / max(far - depth * (far - near), 0.000001);
}

const FRACTIONAL_SOFT_SUN_PCF: bool = true;
// Blend blocker contributions rather than interpolating raw depths. A
// background texel contributes zero weight, not an imaginary intermediate
// occluder. Retain the receiver-plane correction at each physical texel.
fn blocker_sample(map: texture_depth_2d, q: vec2<i32>, size: vec2<i32>,
                  receiver: vec2<f32>, depth: f32, bias: f32,
                  slope: vec2<f32>, near_far: vec2<f32>) -> vec2<f32> {
    let tc = clamp(q, vec2<i32>(0), size - 1);
    let dz = clamp(dot(slope, vec2<f32>(tc) + 0.5 - receiver), -0.014, 0.014);
    let z = textureLoad(map, tc, 0);
    if z >= depth + dz - bias { return vec2<f32>(0.0); }
    let blocker_z = z - dz;
    let metres = select(blocker_z * near_far.y,
        depth_in_metres(blocker_z, near_far.x, near_far.y), near_far.x > 0.0);
    return vec2<f32>(metres, 1.0);
}

fn fractional_blocker(map: texture_depth_2d, tap: vec2<f32>, size: vec2<i32>,
                      receiver: vec2<f32>, depth: f32, bias: f32,
                      slope: vec2<f32>, near_far: vec2<f32>) -> vec2<f32> {
    let grid = tap - 0.5;
    let base = vec2<i32>(floor(grid));
    let f = fract(grid);
    let a = blocker_sample(map, base, size, receiver, depth, bias, slope, near_far);
    let b = blocker_sample(map, base + vec2<i32>(1, 0), size, receiver, depth, bias, slope, near_far);
    let c = blocker_sample(map, base + vec2<i32>(0, 1), size, receiver, depth, bias, slope, near_far);
    let d = blocker_sample(map, base + vec2<i32>(1, 1), size, receiver, depth, bias, slope, near_far);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

const FRACTIONAL_PCSS_BLOCKERS: bool = true;

// Search a bounded footprint for blockers, then grow the filter with
// receiver-to-blocker separation. Directional maps store linear depth;
// perspective maps must be linearized before measuring that separation.
fn soft_visibility(map: texture_depth_2d, texel: vec2<f32>, depth: f32,
                   bias: f32, slope: vec2<f32>, pixels_per_metre: f32,
                   source: f32, near_far: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(map));
    let perspective = near_far.x > 0.0;
    // Soft directional shadows use a separate PCSS path from ordinary sun
    // PCF. Floor-sampled taps in this path show visible steps as a camera
    // crosses a penumbra. Keep the extra filtered taps to the Cinematic tier.
    let fractional = (perspective || FRACTIONAL_SOFT_SUN_PCF) &&
        ((u32(scene.display.w) >> 3u) & 7u) >= 5u;
    let weighted_blockers = FRACTIONAL_PCSS_BLOCKERS && fractional;
    let span = near_far.y;
    let receiver = select(depth * span, depth_in_metres(depth, near_far.x, span), perspective);
    let footprint_scale = select(1.0, f32(size.x) / 512.0, perspective);
    let search = clamp(source * pixels_per_metre, 2.0 * footprint_scale, 8.0 * footprint_scale);
    var sum = 0.0;
    var count = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let tap = texel + vec2<f32>(f32(x), f32(y)) * (search * 0.5);
            if weighted_blockers {
                let contribution = fractional_blocker(map, tap, size, texel, depth, bias, slope, near_far);
                sum += contribution.x;
                count += contribution.y;
                continue;
            }
            let q = clamp(vec2<i32>(tap), vec2<i32>(0), size - 1);
            let dz = clamp(dot(slope, vec2<f32>(q) + 0.5 - texel), -0.014, 0.014);
            let z = textureLoad(map, q, 0);
            if z < depth + dz - bias {
                let blocker_z = z - dz;
                sum += select(blocker_z * span, depth_in_metres(blocker_z, near_far.x, span), perspective);
                count += 1.0;
            }
        }
    }
    if count == 0.0 { return 1.0; }
    let blocker = sum / count;
    let separation = max(receiver - blocker, 0.0);
    let width = source * separation / select(1.0, max(blocker, near_far.x), perspective);
    let radius = clamp(width * pixels_per_metre, footprint_scale, 10.0 * footprint_scale);
    var visible = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let delta = vec2<f32>(f32(x), f32(y)) * (radius * 0.5);
            // Fractional tap positions reduce steps in broad penumbrae.
            if fractional {
                visible += fractional_local_compare(map, texel + delta, depth - bias, size, texel, slope);
                continue;
            }
            let q = clamp(vec2<i32>(texel + delta), vec2<i32>(0), size - 1);
            let dz = clamp(dot(slope, vec2<f32>(q) + 0.5 - texel), -0.014, 0.014);
            visible += select(0.0, 1.0, depth + dz - bias <= textureLoad(map, q, 0));
        }
    }
    // When the last fractional blocker leaves the search footprint, fade
    // its vanishing support instead of abruptly dropping the entire shadow.
    let support = select(1.0, smoothstep(0.0, 0.25, count), weighted_blockers);
    return mix(1.0, visible / 25.0, support);
}

const FRACTIONAL_SUN_PCF: bool = true;

fn directional_kernel(offset: vec2<i32>, radius: i32, tier: u32) -> f32 {
    let a = abs(offset);
    if max(a.x, a.y) > radius || (tier == 3u && a.x + a.y > 1) { return 0.; }
    return select(1., f32((3 - a.x) * (3 - a.y)), radius == 2);
}

fn live_visibility(world: vec3<f32>, normal: vec3<f32>, cosine: f32, receiver_plane: vec3<f32>, source: f32) -> f32 {
    let size = vec2<i32>(textureDimensions(live_shadow_map));
    let m = live_shadow.world_to_atlas;
    let px_per_m = length(vec3<f32>(m[0].x, m[1].x, m[2].x)) * f32(size.x) * 0.5;
    // Receiver-plane correction already handles the depth change per tap.
    // A fixed 45 mm offset translates thin shadows by several texels up close.
    // Keep the previous fallback on degenerate/grazing receivers.
    let correction = select(0.0, smoothstep(0.06, 0.12, cosine), any(receiver_plane != vec3<f32>(0.0)));
    let lift = mix(0.045, min(0.045, 0.25 / px_per_m), correction);
    let p = (m * vec4<f32>(world + normal * lift, 1.0)).xyz;
    if max(abs(p.x), abs(p.y)) >= 1.0 || p.z < 0.0 || p.z >= 1.0 { return 1.0; }
    let texel = (p.xy * vec2<f32>(0.5, -0.5) + 0.5) * vec2<f32>(size);
    let pixel = vec2<i32>(texel);
    var depth_step = vec2<f32>(0.0);
    if any(receiver_plane != vec3<f32>(0.0)) {
        depth_step = receiver_shadow_slope(receiver_plane) * vec2<f32>(2.0, -2.0) / vec2<f32>(size);
    }
    let bias = mix(0.00028, 0.00009, cosine);
    if source > 0.0 {
        let visibility = soft_visibility(live_shadow_map, texel, p.z, bias, depth_step,
                                         px_per_m, source, vec2<f32>(0.0, 384.0));
        return mix(visibility, 1.0, smoothstep(0.83, 1.0, max(abs(p.x), abs(p.y))));
    }
    let tier = (u32(scene.display.w) >> 3u) & 7u;
    // Cinematic also uses a denser live directional depth map.
    let radius = select(select(1, 0, tier == 2u), 2, tier >= 5u);
    // Filter comparisons, not depth. Fold four shifted PCF kernels into one
    // neighborhood (16 taps instead of 36 for the default 3x3 filter).
    // The receiver plane is still evaluated at each individual texel.
    let fractional = FRACTIONAL_SUN_PCF && radius > 0;
    let grid = texel - 0.5;
    let base_pixel = select(pixel, vec2<i32>(floor(grid)), fractional);
    let fraction = fract(grid);
    let last = radius + select(0, 1, fractional);
    var passes = 0.0;
    var total = 0.0;
    for (var y = -radius; y <= last; y += 1) {
        for (var x = -radius; x <= last; x += 1) {
            let k = vec2<i32>(x, y);
            var weight = directional_kernel(k, radius, tier);
            if fractional {
                let row0 = mix(weight, directional_kernel(k - vec2<i32>(1, 0), radius, tier), fraction.x);
                let row1 = mix(directional_kernel(k - vec2<i32>(0, 1), radius, tier),
                    directional_kernel(k - vec2<i32>(1, 1), radius, tier), fraction.x);
                weight = mix(row0, row1, fraction.y);
            }
            if weight <= 0. { continue; }
            let q = clamp(base_pixel + k, vec2<i32>(0), size - 1);
            let dz = clamp(dot(depth_step, vec2<f32>(q) + 0.5 - texel), -0.014, 0.014);
            passes += select(0.0, weight, p.z + dz - bias <= textureLoad(live_shadow_map, q, 0));
            total += weight;
        }
    }
    return mix(passes / total, 1.0, smoothstep(0.83, 1.0, max(abs(p.x), abs(p.y))));
}

fn sun_filter(elevation: f32) -> vec3<f32> {
    let daylight = smoothstep(0.015, 0.36, elevation);
    let visibility = smoothstep(-0.012, 0.075, elevation);
    return mix(vec3<f32>(1.0, 0.32, 0.13), vec3<f32>(1.0, 0.96, 0.87), daylight) * visibility;
}

// Relative scale calibrated to the Outdoor starter light; ground lighting
// still uses the full authored intensity. The cap keeps the approximation bounded.
fn sky_sun_energy() -> vec3<f32> {
    return max(scene.sun_radiance.rgb, vec3<f32>(0.0))
        * min(scene.sun_radiance.w / 2.15, 8.0)
        * sun_filter(scene.sun.y);
}

fn sky_daylight() -> f32 {
    return select(1.0, smoothstep(0.025, 0.35, scene.sun.y), scene.sun.w > 0.5);
}

fn legacy_sun() -> bool {
    return !hdri_active() && scene.display.y > 0.5 && scene.display.z < 0.5 && scene.sun.w < 0.5;
}

const FRACTIONAL_SPOT_PCF: bool = true;

// Perspective local map: bias the receiver in metres toward the light
// before projection instead of applying the directional map's NDC bias.
fn spot_visibility(world: vec3<f32>, normal: vec3<f32>, cosine: f32,
                   receiver_plane: vec3<f32>, light: PreviewLight) -> f32 {
    let toward = normalize(light.position_kind.xyz - world);
    let plane_length = length(receiver_plane);
    let plane = receiver_plane / max(plane_length, 1e-12);
    let facing = select(-plane, plane, dot(plane, normal) >= 0.0);
    let offset_normal = select(normal, facing, plane_length > 1e-12);
    let receiver = world + offset_normal * mix(0.018, 0.004, cosine) + toward * 0.003;
    let m = spot_shadow.world_to_atlas;
    let clip = m * vec4<f32>(receiver, 1.0);
    if clip.w <= 0.0 { return 1.0; }
    let p = clip.xyz / clip.w;
    if max(abs(p.x), abs(p.y)) >= 1.0 || p.z < 0.0 || p.z >= 1.0 { return 1.0; }
    let size = vec2<i32>(textureDimensions(spot_shadow_map));
    let texel = (p.xy * vec2<f32>(0.5, -0.5) + 0.5) * vec2<f32>(size);
    let far = light.direction_range.w;
    let near = min(clamp(far * 0.01, 0.005, 0.05), far * 0.5);
    // A receiver plane has affine projected depth in NDC. Reproject the
    // tap depth along that plane instead of comparing every tap at centre Z.
    let offset = receiver - light.position_kind.xyz;
    let denom = dot(facing, offset);
    var slope = vec2<f32>(0.0);
    if plane_length > 1e-12 && abs(denom) > length(offset) * 0.04 {
        let row_x = vec3<f32>(m[0].x, m[1].x, m[2].x);
        let row_y = vec3<f32>(m[0].y, m[1].y, m[2].y);
        slope = (-near * far / ((far - near) * denom))
            * vec2<f32>(dot(facing, row_x) / dot(row_x, row_x),
                        dot(facing, row_y) / dot(row_y, row_y))
            * vec2<f32>(2.0, -2.0) / vec2<f32>(size);
    }
    if light.shadow_optics.x > 0.0 {
        let c = light.shape.x;
        let px_per_m = c * inverseSqrt(max(1.0 - c * c, 0.00001)) * f32(size.x) * 0.5 / clip.w;
        return soft_visibility(spot_shadow_map, texel, p.z, 0.0,
                               slope, px_per_m, light.shadow_optics.x, vec2<f32>(near, far));
    }
    let tier = (u32(scene.display.w) >> 3u) & 7u;
    if FRACTIONAL_SPOT_PCF && tier >= 4u {
        // Combine four translated 3x3 comparison kernels into 16 taps.
        // Preserve the receiver-plane comparison and interpolate coverage,
        // not depth. The inexpensive 9-tap path stays for lower tiers.
        let grid = texel - 0.5;
        let base = vec2<i32>(floor(grid));
        let f = fract(grid);
        var sum = 0.0;
        for (var y = -1; y <= 2; y += 1) {
            let wy = select(select(1.0, f.y, y == 2), 1.0 - f.y, y == -1);
            for (var x = -1; x <= 2; x += 1) {
                let wx = select(select(1.0, f.x, x == 2), 1.0 - f.x, x == -1);
                sum += wx * wy * local_depth_pass(spot_shadow_map,
                    base + vec2<i32>(x, y), size, texel, p.z, slope);
            }
        }
        return sum / 9.0;
    }
    let pixel = vec2<i32>(texel);
    var sum = 0.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            sum += local_depth_pass(spot_shadow_map, pixel + vec2<i32>(x, y), size, texel, p.z, slope);
        }
    }
    return sum / 9.0;
}

// Short screen-space ray. A depth hit must lie above the receiver tangent
// plane; a thickness window rejects unrelated foreground silhouettes.
fn contact_visibility(world: vec3<f32>, normal: vec3<f32>, light: PreviewLight) -> f32 {
    let distance = light.shadow_optics.y;
    if distance <= 0.0 || scene.display.x != 0.0 || ((u32(scene.display.w) >> 3u) & 7u) == 1u {
        return 1.0;
    }
    let eye = camera.eye.xyz;
    let forward = camera.ray_forward.xyz;
    let centre = camera.view_projection * vec4<f32>(eye + forward, 1.0);
    let ndc_shift = centre.xy / centre.w;
    let ortho = camera.view_settings.x > 0.5;
    let near = scene.lake_frame.z;
    let far = scene.lake_frame.w;
    let size = vec2<f32>(textureDimensions(contact_depth_map));
    // A fixed 12 mm rejection plane misses tiny blockers on short
    // rays. Keep the prior tolerances for normal and long reaches; shrink
    // the start, hit window and neighbor test together on close-ups.
    let contact_scale = min(distance * 4.0, 1.0);
    let start = world + normal * (0.008 * contact_scale);
    let min_gap = 0.003 * contact_scale;
    let min_height = 0.012 * contact_scale;
    let toward = select(normalize(light.position_kind.xyz - world),
                        -light.direction_range.xyz, light.position_kind.w == 1.0);
    let travel = select(min(distance, length(light.position_kind.xyz - world)), distance, light.position_kind.w == 1.0);
    let max_gap = max(0.045 * contact_scale, travel * 0.12);
    for (var step = 1; step <= 12; step++) {
        // Quadratic spacing keeps the same sample budget and reach while
        // resolving the first centimetres around feet and small props.
        let t = f32(step) / 12.0;
        let grounding = normal.y > 0.65;
        let along = select(t, t * (0.20 + 0.80 * t), grounding);
        let sample_world = start + toward * (travel * along);
        let clip = camera.view_projection * vec4<f32>(sample_world, 1.0);
        if clip.w <= 0.0 { break; }
        let ndc = clip.xyz / clip.w;
        if max(abs(ndc.x), abs(ndc.y)) >= 1.0 || ndc.z <= 0.0 || ndc.z >= 1.0 { break; }
        let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
        let pixel = vec2<i32>(uv * size);
        let stored = textureLoad(contact_depth_map, pixel, 0);
        if stored >= 1.0 { continue; }
        let view_z = select(depth_in_metres(stored, near, far), mix(near, far, stored), ortho);
        let gap = dot(sample_world - eye, forward) - view_z;
        if gap <= min_gap || gap > max_gap { continue; }
        let q = ((vec2<f32>(pixel) + 0.5) / size - 0.5) * vec2<f32>(2.0, -2.0) - ndc_shift;
        let sample_surface = eye + forward * view_z + (camera.ray_x.xyz * q.x + camera.ray_y.xyz * q.y)
                             * select(view_z, 1.0, ortho);
        if dot(sample_surface - world, normal) > min_height {
            let edge = smoothstep(0.90, 1.0, max(abs(ndc.x), abs(ndc.y)));
            if !grounding {
                return 1.0 - 0.85 * (1.0 - edge) * (1.0 - smoothstep(0.7, 1.0, along));
            }
            // Verify a candidate in the same depth neighbourhood instead of
            // letting a single silhouette texel stamp a dark spot. Only pay
            // for these taps once the primary depth ray finds a plausible hit.
            var supported = 1.0;
            let offsets = array<vec2<i32>, 4>(
                vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1));
            for (var tap = 0u; tap < 4u; tap += 1u) {
                let p = pixel + offsets[tap];
                if any(p < vec2<i32>(0)) || any(vec2<f32>(p) >= size) { continue; }
                let depth = textureLoad(contact_depth_map, p, 0);
                if depth >= 1.0 { continue; }
                let z = select(depth_in_metres(depth, near, far), mix(near, far, depth), ortho);
                let neighbour_gap = dot(sample_world - eye, forward) - z;
                if neighbour_gap <= min_gap || neighbour_gap > max_gap { continue; }
                let ray = ((vec2<f32>(p) + 0.5) / size - 0.5) * vec2<f32>(2.0, -2.0) - ndc_shift;
                let point = eye + forward * z + (camera.ray_x.xyz * ray.x + camera.ray_y.xyz * ray.y)
                            * select(z, 1.0, ortho);
                supported += select(0.0, 1.0, dot(point - world, normal) > min_height);
            }
            let coverage = smoothstep(0.2, 0.9, supported * 0.2);
            if coverage <= 0.0 { continue; }
            return 1.0 - 0.85 * coverage * (1.0 - edge) * (1.0 - smoothstep(0.7, 1.0, along));
        }
    }
    return 1.0;
}

// Only the temporal shadow MRT wrappers consume this per-fragment value.
// Record the actual sampled visibility, independently of material luminance.
var<private> taa_light_visibility:vec4f;
fn light_visibility(i: u32, world: vec3<f32>, normal: vec3<f32>, cosine: f32, receiver_plane: vec3<f32>) -> f32 {
    let light = scene.lights[i];
    var visibility = 1.0;
    if u32(spot_shadow.params.x) == i + 1u {
        visibility = spot_visibility(world, normal, cosine, receiver_plane, light);
    } else if u32(live_shadow.params.x) == i + 1u {
        visibility = live_visibility(world, normal, cosine, receiver_plane, light.shadow_optics.x);
    } else if u32(shadow.params.x) == i + 1u {
        visibility = baked_visibility(world, normal);
    }
    if visibility > 0.001 {
        // The actual triangle plane prevents smooth terrain normals from
        // making the same surface look like a blocker at grazing angles.
        let plane_length = length(receiver_plane);
        let plane = receiver_plane / max(plane_length, 1e-12);
        let facing = select(-plane, plane, dot(plane, normal) >= 0.0);
        let contact_normal = select(normal, facing, plane_length > 1e-12 && facing.y > 0.65 && normal.y > 0.65);
        visibility = min(visibility, contact_visibility(world, contact_normal, light));
    }
    if u32(live_shadow.params.x)==i+1u {taa_light_visibility.x=min(taa_light_visibility.x,visibility);}
    if u32(spot_shadow.params.x)==i+1u {taa_light_visibility.y=min(taa_light_visibility.y,visibility);}
    if u32(shadow.params.x)==i+1u {taa_light_visibility.z=min(taa_light_visibility.z,visibility);}
    taa_light_visibility.w=min(taa_light_visibility.w,visibility);
    return visibility;
}

// Only the 4x textured entry sets these. Fragment-private storage keeps
// the single-sample and terrain paths on their original distribution.
const SAMPLE_GLINTS = true;
const RESOLVE_NARROW_GLINTS = true;
const VIEW_GLINT_FOOTPRINT = true;
var<private> glint_view_dx: vec3f;
var<private> glint_view_dy: vec3f;
var<private> glint_mask: u32;
var<private> glint_dx: vec3f;
var<private> glint_dy: vec3f;
var<private> glint_variance: f32;

fn glint_distribution(n: vec3f, h: vec3f, view: vec3f, nh: f32, a2: f32, centre: f32) -> f32 {
    // Keep broad lobes and flat surfaces cheap. Split only D, not the
    // lighting loop, shadow lookup, texture sampling or visibility term.
    let v = glint_variance;
    if glint_mask == 0u || v < 1e-9 || a2 >= 8. * v || nh < 0.9 { return centre; }
    // Same 4x sample order as msaa_base. Linearized geometric variation
    // around the shaded normal. Use sinÂ² via cross to resolve narrow peaks.
    var sx = cross(glint_dx, h) * 0.125;
    var sy = cross(glint_dy, h) * 0.125;
    if VIEW_GLINT_FOOTPRINT {
        // h = normalize(view + light). Treat light as locally constant.
        // d(n x h) = dn x h + n x dh. Bound nearly opposing directions.
        let scale = 0.125 / max(2. * dot(view, h), 0.25);
        let dhx = glint_view_dx - h * dot(h, glint_view_dx);
        let dhy = glint_view_dy - h * dot(h, glint_view_dy);
        sx += cross(n, dhx) * scale;
        sy += cross(n, dhy) * scale;
    }
    let c = cross(n, h);
    let u = sx + 3. * sy;
    let w = 3. * sx - sy;
    let s = clamp(vec4f(dot(c-u,c-u), dot(c+w,c+w), dot(c-w,c-w), dot(c+u,c+u)),
                  vec4f(0.), vec4f(1.));
    // The centre estimate already includes the full pixel's variance.
    // Each subcell has half its width and a quarter of that variance.
    let sub = max(a2 - 0.75 * v, 0.07 * 0.07 * 0.07 * 0.07);
    let den = s * (1. - sub) + sub;
    let weights = select(vec4f(0.), vec4f(1.), (vec4u(glint_mask) & vec4u(1u,2u,4u,8u)) != vec4u(0u));
    let mean = dot(weights, vec4f(sub) / (den * den)) / f32(countOneBits(glint_mask));
    let blend = smoothstep(0.9, 0.98, nh) * (1. - smoothstep(4., 8., a2 / v));
    // Retain half the full-pixel estimate: the rotated grid alone can
    // miss a narrow peak between samples. Fade before the derivative cap.
    let fade = blend * (1. - smoothstep(0.01, 0.02, v));
    let coarse = mix(centre, mean, 0.5 * fade);
    // A full-coverage narrow highlight can travel between the four
    // rotated MSAA sites. Integrate only the GGX distribution, using the
    // same linearized slopes. Do not sample outside a cutout or silhouette.
    if !RESOLVE_NARROW_GLINTS || glint_mask != 15u || a2 >= 4. * v || dot(c,c) >= 32. * v {
        return coarse;
    }
    // At one quarter the pixel width, residual slope variance is v/16.
    let local_a2 = max(a2 - (15./16.) * v, 0.07 * 0.07 * 0.07 * 0.07);
    var sums = vec4f(0.);
    for (var i = -3; i <= 3; i += 2) {
        let offset = c + f32(i) * sy;
        let p = offset - 3. * sx;
        let q = offset - sx;
        let r = offset + sx;
        let t = offset + 3. * sx;
        let sin2 = min(vec4f(1.), vec4f(dot(p,p), dot(q,q), dot(r,r), dot(t,t)));
        let d = sin2 * (1. - local_a2) + local_a2;
        sums += vec4f(local_a2) / (d * d);
    }
    let fine = dot(sums, vec4f(1./16.));
    let strength = fade * (1. - smoothstep(2., 4., a2 / v))
        * (1. - smoothstep(16., 32., dot(c,c) / v));
    return mix(coarse, fine, strength);
}

// Optional full-coverage normal/roughness samples. These are prepared
// once per shaded fragment, not per light. Untextured, coat and 1x
// paths have no mapped footprint and never access these textures here.
const TEXTURED_FOOTPRINT = true;
var<private> mapped_lobes: array<vec4f, 16>;
var<private> mapped_blend: f32;

fn mapped_distribution(h: vec3f, nh: f32, original: f32) -> f32 {
    if mapped_blend <= 0. || nh <= 0.8 { return original; }
    var sum = 0.;
    for (var i = 0u; i < 16u; i++) {
        let q = mapped_lobes[i];
        let cosine = clamp(dot(q.xyz, h), 0., 1.);
        let d = (1. - cosine * cosine) + cosine * cosine * q.w;
        sum += q.w / (d * d);
    }
    // A single glossy texel within the grid can create another
    // firefly. Bound the correction relative to the filtered lobe;
    // this is not a clamp on HDR radiance or on the original peak.
    let estimate = clamp(sum * 0.0625, 0.5 * original, 1.5 * original);
    return mix(original, estimate, mapped_blend * smoothstep(0.8, 0.95, nh));
}

// Single-scatter GGX with height-correlated Smith visibility. Visibility
// already includes 1/(4 NoL NoV); do not divide the lobe by that again.
fn direct_brdf(base: vec3<f32>, f0: vec3<f32>, metal: f32, rough: f32,
               n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, nl: f32) -> vec3<f32> {
    let nv = max(dot(n, v), 0.0001);
    let sum = v + l;
    let h = sum * inverseSqrt(max(dot(sum, sum), 1e-8));
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let vh = clamp(dot(v, h), 0.0, 1.0);
    let a2 = rough * rough * rough * rough;
    let spread = max(1.0 - nh * nh, 0.0) + nh * nh * a2;
    let filtered = glint_distribution(n, h, v, nh, a2, a2 / (spread * spread));
    let d_pi = mapped_distribution(h, nh, filtered);
    let gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    let visibility = 0.5 / max(gv + gl, 1e-6);
    let x = 1.0 - vh;
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * (x * x * x * x * x);
    // Both lobes share a pi calibration to preserve legacy matte light units.
    let diffuse_pi = base * (vec3<f32>(1.0) - fresnel) * (1.0 - metal);
    return diffuse_pi + fresnel * (d_pi * visibility);
}

// Scalar KHR_materials_clearcoat: fixed IOR 1.5 and its own (unmapped)
// surface normal. The specular-only lobe is weighted by Fresnel once.
fn coat_weight(geom: vec3<f32>, v: vec3<f32>, factor: f32) -> f32 {
    let x = 1.0 - clamp(abs(dot(geom, v)), 0.0, 1.0);
    return factor * (0.04 + 0.96 * x * x * x * x * x);
}

fn coat_brdf_pi(geom: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32) -> f32 {
    let nv = clamp(dot(geom, v), 0.0, 1.0);
    let nl = clamp(dot(geom, l), 0.0, 1.0);
    if nv <= 0.0 || nl <= 0.0 { return 0.0; }
    let sum = v + l;
    let h = sum * inverseSqrt(max(dot(sum, sum), 1e-8));
    let nh = clamp(dot(geom, h), 0.0, 1.0);
    // A small perceptual roughness floor limits a delta-like highlight in this
    // renderer; retain the original authored factor for export.
    let r = max(rough, 0.07);
    let a2 = r * r * r * r;
    let spread = max(1.0 - nh * nh, 0.0) + nh * nh * a2;
    let d_pi = glint_distribution(geom, h, v, nh, a2, a2 / (spread * spread));
    let gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    return d_pi * 0.5 / max(gv + gl, 1e-6);
}

fn layer_direct(
    base: vec3<f32>, f0: vec3<f32>, metal: f32, rough: f32,
    n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, l: vec3<f32>,
    nl: f32, geometric_nl: f32, coat: vec2<f32>
) -> vec3<f32> {
    var bottom = vec3<f32>(0.0);
    if nl > 0.0 { bottom = direct_brdf(base, f0, metal, rough, n, v, l, nl) * nl; }
    if coat.x <= 0.0 { return bottom; }
    return mix(bottom, vec3<f32>(coat_brdf_pi(geom, v, l, coat.y) * geometric_nl), coat.x);
}

fn authored_direct_pbr(base: vec3<f32>, f0: vec3<f32>, metal: f32, rough: f32,
                       n: vec3<f32>, geom: vec3<f32>, v: vec3<f32>, world: vec3<f32>, receiver_plane: vec3<f32>, coat: vec2<f32>) -> vec3<f32> {
    var total = vec3<f32>(0.0);
    for (var i = 0u; i < u32(scene.control.x); i += 1u) {
        let light = sample_light(scene.lights[i], world);
        let nl = clamp(dot(n, light.toward), 0.0, 1.0);
        let geometric_nl = dot(geom, light.toward);
        if geometric_nl <= 0.0 || (nl <= 0.0 && coat.x <= 0.0) { continue; }
        let visibility = light_visibility(i, world, geom, geometric_nl, receiver_plane);
        if coat.x <= 0.0 {
            total += direct_brdf(base, f0, metal, rough, n, v, light.toward, nl)
                * light.radiance * (nl * visibility);
        } else {
            total += layer_direct(base, f0, metal, rough, n, geom, v, light.toward, nl, geometric_nl, coat)
                * light.radiance * visibility;
        }
    }
    // Retain the default outdoor key in legacy worlds lacking an atmosphere sun.
    if legacy_sun() {
        let l = normalize(vec3<f32>(0.90, 0.305, -0.435));
        let nl = clamp(dot(n, l), 0.0, 1.0);
        let geometric_nl = dot(geom, l);
        if geometric_nl > 0.0 && (nl > 0.0 || coat.x > 0.0) {
            if coat.x <= 0.0 {
                total += direct_brdf(base, f0, metal, rough, n, v, l, nl) * vec3<f32>(1.18,1.10,0.99) * nl;
            } else {
                total += layer_direct(base, f0, metal, rough, n, geom, v, l, nl, geometric_nl, coat)
                    * vec3<f32>(1.18,1.10,0.99);
            }
        }
    }
    return total;
}

fn direct_lighting(normal: vec3<f32>, world: vec3<f32>, receiver_plane: vec3<f32>) -> vec3<f32> {
    var total = vec3<f32>(0.0);
    for (var i = 0u; i < u32(scene.control.x); i += 1u) {
        let light = sample_light(scene.lights[i], world);
        let cosine = max(dot(normal, light.toward), 0.0);
        if cosine > 0.0 {
            total += light.radiance * cosine * light_visibility(i, world, normal, cosine, receiver_plane);
        }
    }
    return total;
}


fn contact_plane_normal(normal: vec3<f32>, plane: vec3<f32>) -> vec3<f32> {
    let l2 = dot(plane, plane);
    let n = plane * inverseSqrt(max(l2, 1e-20));
    return select(normal, select(-n, n, dot(n, normal) >= 0.0), l2 > 1e-20);
}

fn screen_ambient_visibility(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (u32(scene.display.w) & 128u) == 0u { return 1.0; }
    let eye = camera.eye.xyz;
    let forward = camera.ray_forward.xyz;
    let clip = camera.view_projection * vec4<f32>(world, 1.0);
    if clip.w <= 0.0 { return 1.0; }
    let centre = camera.view_projection * vec4<f32>(eye + forward, 1.0);
    let ndc_shift = centre.xy / centre.w;
    let uv = clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5;
    let size = vec2<f32>(textureDimensions(contact_depth_map));
    let ortho = camera.view_settings.x > 0.5;
    let radius = max(scene.weather_ground.z, 0.0001);
    // At macro scales a fixed 12 mm horizon bias exceeds the entire
    // authored search disk. Scale the tolerances with the radius below
    // the default 42 cm, retaining the previous response above it.
    let contact_scale = min(radius / 0.42, 1.0);
    let bias = 0.012 * contact_scale;
    let fade_start = 0.06 * contact_scale;
    let min_distance = 0.001 * contact_scale;
    let ao_strength = clamp(scene.weather_ground.w, 0.0, 4.0);
    let receiver_depth = dot(world - eye, forward);
    let scale = select(max(receiver_depth, 0.01), 1.0, ortho);
    let radius_uv = radius * 0.5 / max(vec2<f32>(length(camera.ray_x.xyz), length(camera.ray_y.xyz)) * scale, vec2<f32>(0.0001));
    var total = 0.0;
    for (var i = 0u; i < 8u; i += 1u) {
        let angle = f32(i) * 0.78539816;
        let radial = vec2<f32>(cos(angle), sin(angle));
        var horizon = 0.0;
        for (var ring = 1u; ring <= 2u; ring += 1u) {
            let probe = uv + radial * radius_uv * (0.32 * f32(ring));
            if any(probe <= vec2<f32>(0.0)) || any(probe >= vec2<f32>(1.0)) { continue; }
            let px = vec2<i32>(probe * size);
            let z = textureLoad(contact_depth_map, px, 0);
            if z >= 1.0 { continue; }
            let metres = select(depth_in_metres(z, scene.lake_frame.z, scene.lake_frame.w), mix(scene.lake_frame.z, scene.lake_frame.w, z), ortho);
            let q = ((vec2<f32>(px) + 0.5) / size - 0.5) * vec2<f32>(2.0, -2.0) - ndc_shift;
            let surface = eye + forward * metres + (camera.ray_x.xyz * q.x + camera.ray_y.xyz * q.y) * select(metres, 1.0, ortho);
            let delta = surface - world;
            let distance = length(delta);
            let elevation = (dot(delta, normal) - bias) / max(distance, min_distance);
            horizon = max(horizon, smoothstep(0.0, 0.65, elevation) * (1.0 - smoothstep(fade_start, radius, distance)));
        }
        total += horizon;
    }
    return clamp(1.0 - ao_strength * total / 8.0, 0.0, 1.0);
}

// Artistic thin water film, limited to upward-facing ground within 22 cm
// of the authored plane. No indoor exposure or fluid simulation is implied.
fn ground_wetness(world: vec3<f32>, geometric_normal: vec3<f32>) -> f32 {
    if scene.weather_ground.x <= 0.0 { return 0.0; }
    let slope = smoothstep(0.68, 0.93, geometric_normal.y);
    let elevation = 1.0 - smoothstep(0.035, 0.22, abs(world.y - scene.weather_ground.y));
    return scene.weather_ground.x * slope * elevation;
}

fn storm_fill(normal: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.82, 0.92, 1.12) * scene.aerial.w * (0.38 + 0.65 * max(normal.y, 0.));
}


struct RoomLightProbe {
    low: vec4<f32>,
    high: vec4<f32>,
    diffuse_sh: array<vec4<f32>, 9>,
    spatial_sh: array<array<vec4<f32>, 9>, 8>,
    sample_origins: array<vec4<f32>, 8>,
    visibility: array<vec4<u32>, 128>,
};
struct RoomLights {
    count: vec4<u32>,
    probes: array<RoomLightProbe, 4>,
};
@group(0) @binding(9) var<uniform> room_lights: RoomLights;
@group(0) @binding(10) var room_cube: texture_cube_array<f32>;
@group(0) @binding(11) var room_sampler: sampler;

fn room_index(world: vec3<f32>) -> i32 {
    // A planar wall can lie exactly on a probe face; perspective interpolation
    // may shift individual world coordinates a few ULPs either way. A 0.5 mm
    // allowance stays below half of the validated 2 mm gap between probes.
    let face_epsilon = vec3<f32>(0.0005);
    for (var i = 0u; i < room_lights.count.x; i += 1u) {
        if all(world >= room_lights.probes[i].low.xyz - face_epsilon) &&
            all(world <= room_lights.probes[i].high.xyz + face_epsilon) {
            return i32(i);
        }
    }
    return -1;
}

fn environment_sh(n: vec3<f32>, coeff: array<vec4<f32>, 9>) -> vec3<f32> {
    let basis = array<f32, 9>(
        0.2820948, 0.48860252*n.y, 0.48860252*n.z, 0.48860252*n.x,
        1.0925485*n.x*n.y, 1.0925485*n.y*n.z, 0.31539157*(3.*n.z*n.z - 1.),
        1.0925485*n.x*n.z, 0.54627424*(n.x*n.x - n.y*n.y)
    );
    var result = vec3<f32>(0.);
    for (var j = 0u; j < 9u; j += 1u) { result += coeff[j].rgb * basis[j]; }
    return max(vec3<f32>(0.), result);
}

fn room_diffuse(world: vec3<f32>, n: vec3<f32>, plane_n: vec3<f32>) -> vec4<f32> {
    let i = room_index(world);
    if i < 0 { return vec4<f32>(0.); }
    if room_lights.probes[i].low.w < 0.5 {
        return vec4<f32>(environment_sh(n, room_lights.probes[i].diffuse_sh), 1.);
    }
    let low = room_lights.probes[i].low.xyz;
    let high = room_lights.probes[i].high.xyz;
    // Captures are at the centers of the eight subvolumes (1/4, 3/4).
    // Huge coordinates can collapse a thin component to one f32 value.
    let width = max(high - low, vec3<f32>(1e-5));
    let t = clamp(2.0 * (world - low) / width - 0.5, vec3<f32>(0.), vec3<f32>(1.));
    var sh: array<vec4<f32>, 9>;
    if room_lights.probes[i].low.w > 1.5 {
        var weight_sum = 0.;
        // Decode the surrounding eight visibility masks once, then smoothly
        // blend each probe's binary line-of-sight over the cell footprint.
        var masks: array<u32, 8>;
        var cell_weights: array<f32, 8>;
        var blocked_fraction = 0.;
        var open_links = 0.;
        let use_visibility = room_lights.probes[i].low.w > 2.5;
        if use_visibility {
            // Mode 3: original 8Â³ cache. Mode 4: 16Ã—8Ã—16 bake, same eight taps.
            let fine = room_lights.probes[i].low.w > 3.5;
            let dims = select(vec3<u32>(8u), vec3<u32>(16u,8u,16u), fine);
            let pos = clamp(vec3<f32>(dims) * (world - low) / width - 0.5,
                vec3<f32>(0.), vec3<f32>(dims) - 1.);
            let base = vec3<u32>(floor(pos));
            let f = fract(pos);
            // Opposite faces of a thin wall share almost the same grid
            // position. Use a narrower rear transition on the finer grid
            // so a sample just behind a wall cannot dominate its front.
            // Transform the plane normal to cell coordinates; normal maps
            // still steer the SH lobe rather than visibility.
            let scaled = plane_n * width / vec3<f32>(dims);
            let grid_n = scaled * inverseSqrt(max(dot(scaled, scaled), 1e-12));
            // Vertical spacing did not change. Retain the original
            // transition on floors and ceilings; blend on slopes.
            let fade = select(0.25, 0.10 + 0.15 * abs(grid_n.y), fine);
            var support = 0.;
            for (var c = 0u; c < 8u; c += 1u) {
                let corner = vec3<bool>((c & 1u) != 0u, (c & 2u) != 0u, (c & 4u) != 0u);
                let xyz = min(base + select(vec3<u32>(0), vec3<u32>(1), corner), dims - 1u);
                let linear = xyz.x + dims.x * (xyz.y + dims.y * xyz.z);
                let word = room_lights.probes[i].visibility[linear / 16u][linear / 4u % 4u];
                masks[c] = (word >> (8u * (linear % 4u))) & 255u;
                let blend = select(1. - f, f, corner);
                let side = smoothstep(-fade, 0., dot(grid_n, vec3<f32>(xyz) - pos));
                cell_weights[c] = blend.x * blend.y * blend.z * side;
                support += cell_weights[c];
                blocked_fraction += select(cell_weights[c], 0., masks[c] == 255u);
                open_links += cell_weights[c] * f32(countOneBits(masks[c]));
            }
            // Keep probe confidence independent of the discarded footprint.
            let norm = 1. / max(support, 1e-6);
            blocked_fraction *= norm;
            open_links = clamp(open_links * norm * 0.125, 0., 1.);
            for (var c = 0u; c < 8u; c += 1u) {
                cell_weights[c] *= norm;
            }
        }
        var legacy_sh: array<vec4<f32>, 9>;
        var legacy_sum = 0.;
        var raw_support = 0.;
        var mask_support = 0.;
        var front_support = 0.;
        for (var k = 0u; k < 8u; k += 1u) {
            let capture = room_lights.probes[i].sample_origins[k];
            let corner = vec3<bool>((k & 1u) != 0u, (k & 2u) != 0u, (k & 4u) != 0u);
            let blend = select(1. - t, t, corner);
            let offset = capture.xyz - world;
            let toward = offset * inverseSqrt(max(dot(offset, offset), 1e-8));
            // Don't borrow most of a sample's light from behind the receiving
            // normal. A soft floor maintains continuity at grazing angles.
            let face = mix(0.08, 1.0, smoothstep(-0.12, 0.45, dot(n, toward)));
            let base_weight = blend.x * blend.y * blend.z * face;
            var w = base_weight;
            if use_visibility {
                var visible = 0.;
                for (var c = 0u; c < 8u; c += 1u) {
                    visible += cell_weights[c] * f32((masks[c] >> k) & 1u);
                }
                // Preserve the original interpolation when all cells see this
                // probe. A small reserve allows an adjacent visible probe to
                // replace an occluded one, even beyond the nominal grid edge.
                let available = base_weight + blocked_fraction * 0.0125 * face;
                let coverage = clamp(visible, 0., 1.);
                raw_support += available * coverage * coverage;
                // Mixed masks are less reliable behind the receiver.
                let cosine = dot(plane_n, toward);
                let front = smoothstep(-0.125, 0., cosine);
                let confidence = smoothstep(0., 0.95, coverage)
                    * mix(coverage * coverage, 1., front);
                w = available * confidence * confidence;
                mask_support += w;
                if room_lights.probes[i].low.w > 3.5 {
                    // Small opaque features can fit between cells. Even unanimous
                    // masks can see past them. Fade strongly rearward paths on
                    // the geometric plane, keeping grazing and near-plane links.
                    // A floor preserves normalization if all probes are behind.
                    let rear = smoothstep(0.4, 0.65, -cosine)
                        * smoothstep(0.004, 0.008, -dot(plane_n, offset));
                    let horizon = 1. - 0.75 * rear;
                    // Recover a well-supported front path without boosting
                    // weak links at the other side of a thin obstruction.
                    // Where few probes can see this area, rely a little more
                    // on the remaining paths. Keep full and zero support exact.
                    let pivot = 0.4 + 0.1 * open_links;
                    let facing = smoothstep(0.05, 0.45, cosine);
                    // A probe outside the trilinear footprint can be the
                    // only one with clear line of sight. Its reserve is
                    // smaller than the ordinary fallback threshold. Track
                    // geometric evidence independently of distance weight.
                    front_support = max(front_support, facing * smoothstep(0.5, 1., coverage));
                    let gain = 1. + facing * (1. - confidence) * (confidence - pivot);
                    let response = horizon * gain;
                    w *= response * response;
                }
                legacy_sum += base_weight;
                for (var j = 0u; j < 9u; j += 1u) {
                    legacy_sh[j] += room_lights.probes[i].spatial_sh[k][j] * base_weight;
                }
            }
            weight_sum += w;
            for (var j = 0u; j < 9u; j += 1u) {
                sh[j] += room_lights.probes[i].spatial_sh[k][j] * w;
            }
        }
        // Sharpening redistributes existing support. Do not switch back to
        // unoccluded interpolation just because weak paths were downweighted.
        // Still fade to the legacy estimate if no usable weight survives.
        // The horizon changes the relative weights, not mask reliability.
        // Otherwise suppressing a rear link can restore the very leak via fallback.
        // Don't blend blocked light back into a clearly supported
        // receiver. Keep the old fallback for unresolved and legacy masks,
        // and fade to it continuously when usable energy weights vanish.
        let trust = max(front_support, smoothstep(0.001, 0.03, max(raw_support, mask_support)))
            * smoothstep(0., 0.001, mask_support);
        for (var j = 0u; j < 9u; j += 1u) {
            sh[j] /= max(weight_sum, 1e-6);
            if use_visibility {
                sh[j] = mix(legacy_sh[j] / max(legacy_sum, 1e-6), sh[j], trust);
            }
        }
        return vec4<f32>(environment_sh(n, sh), 1.);
    }
    for (var j = 0u; j < 9u; j += 1u) {
        let a = mix(room_lights.probes[i].spatial_sh[0][j], room_lights.probes[i].spatial_sh[1][j], t.x);
        let b = mix(room_lights.probes[i].spatial_sh[2][j], room_lights.probes[i].spatial_sh[3][j], t.x);
        let c = mix(room_lights.probes[i].spatial_sh[4][j], room_lights.probes[i].spatial_sh[5][j], t.x);
        let d = mix(room_lights.probes[i].spatial_sh[6][j], room_lights.probes[i].spatial_sh[7][j], t.x);
        sh[j] = mix(mix(a, b, t.y), mix(c, d, t.y), t.z);
    }
    return vec4<f32>(environment_sh(n, sh), 1.);
}

@group(0) @binding(16) var room_depth_sampler: sampler;

// Optional radial depth captured from the same static geometry as radiance.
// Point sampling avoids inventing a surface by interpolating across a
// silhouette. A miss stores 1.0; the distance scale encloses the room.
fn room_depth_gap(point: vec3<f32>, slot: i32, distance_scale: f32, base_lod: f32) -> vec2<f32> {
    let radius = length(point);
    if radius < 1e-5 { return vec2<f32>(distance_scale, 0.0); }
    let z = textureSampleLevel(room_cube, room_depth_sampler, point, slot, base_lod).a;
    if z >= 0.9995 { return vec2<f32>(distance_scale, 0.0); }
    return vec2<f32>(z * distance_scale - radius, 1.0);
}

// Intersect the captured radial depth shell by a bounded bracket and refine.
// This is static, single-origin visibility, not a ray query against all scene
// geometry. If a receiver is hidden from the probe or the depth transition
// is discontinuous, use the original box approximation instead.
fn room_depth_intersection(local_start: vec3<f32>, ray: vec3<f32>, limit: f32,
                           distance_scale: f32, slot: i32, base_lod: f32) -> vec3<f32> {
    if limit <= 0.001 { return vec3<f32>(0.0); }
    let bias = max(0.006, distance_scale * 0.0015);
    let resolution = textureDimensions(room_cube, u32(base_lod)).x;
    let angular_tolerance = 2.08 / f32(resolution);
    let steps = select(24u, 48u, resolution >= 64u);
    let refinements = select(5u, 6u, resolution >= 64u);
    let initial = room_depth_gap(local_start, slot, distance_scale, base_lod);
    if initial.x < -max(bias, 0.06 * length(local_start)) { return vec3<f32>(0.0); }
    var previous = 0.0;
    var entered = initial.x > bias;
    for (var j = 1u; j <= steps; j += 1u) {
        let t = limit * f32(j) / f32(steps);
        let point = local_start + ray * t;
        let gap = room_depth_gap(point, slot, distance_scale, base_lod);
        if gap.x > 0.0 {
            previous = t;
            entered = entered || gap.x > bias;
            continue;
        }
        if !entered { continue; }
        var lo = previous;
        var hi = t;
        for (var k = 0u; k < refinements; k += 1u) {
            let mid = (lo + hi) * 0.5;
            if room_depth_gap(local_start + ray * mid, slot, distance_scale, base_lod).x > 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let hit = local_start + ray * hi;
        let residual = room_depth_gap(hit, slot, distance_scale, base_lod);
        // A depth edge can cross the bracket without containing an actual
        // intersection. Reject giant jumps and no-hit texels.
        let tolerance = max(2.0 * bias, angular_tolerance * length(hit));
        if residual.y > 0.5 && abs(residual.x) <= tolerance && dot(hit, hit) > 1e-8 {
            return hit;
        }
        return vec3<f32>(0.0);
    }
    return vec3<f32>(0.0);
}

fn room_reflection(world: vec3<f32>, ray: vec3<f32>, roughness: f32) -> vec4<f32> {
    let i = room_index(world);
    if i < 0 { return vec4<f32>(0.); }
    let low = room_lights.probes[i].low.xyz;
    let high = room_lights.probes[i].high.xyz;
    let start = clamp(world, low, high);
    let boundary = select(low, high, ray >= vec3<f32>(0.));
    let safe_direction = select(-vec3<f32>(1.), vec3<f32>(1.), ray >= vec3<f32>(0.)) * max(abs(ray), vec3<f32>(1e-6));
    let times = select(vec3<f32>(1e20), (boundary - start) / safe_direction, abs(ray) > vec3<f32>(1e-6));
    let d = min(times.x, min(times.y, times.z));
    let centre = (low + high) * 0.5;
    let box_look = start + ray * max(0., d) - centre;
    var look = select(ray, box_look, dot(box_look, box_look) > 1e-8);
    let mode = u32(room_lights.probes[i].high.w);
    let base_lod = f32(mode >> 1u);
    if (mode & 1u) != 0u && roughness < 0.45 {
        let scale = length((high - low) * 0.5) + 0.01;
        let hit = room_depth_intersection(start - centre, ray, d, scale, i, base_lod);
        if dot(hit, hit) > 1e-8 {
            // Fade to the box-projected approximation as the specular lobe
            // broadens; one narrow depth ray cannot describe a rough cone.
            let blend = 1.0 - smoothstep(0.18, 0.45, roughness);
            let direction = mix(normalize(look), normalize(hit), blend);
            if dot(direction, direction) > 1e-8 { look = direction; }
        } else if textureDimensions(room_cube, u32(base_lod)).x >= 64u {
            // If the box target is well behind the captured first surface,
            // projecting that nearer object onto the wall creates a ghost
            // reflection. On an uncertain depth hit use the unprojected
            // environment direction rather than inventing wall geometry.
            let box_gap = room_depth_gap(box_look, i, scale, base_lod);
            let tolerance = max(0.012, 0.0325 * length(box_look));
            if box_gap.y > 0.5 && box_gap.x < -tolerance {
                let blend = 1.0 - smoothstep(0.18, 0.45, roughness);
                let direction = mix(normalize(look), normalize(ray), blend);
                if dot(direction, direction) > 1e-8 { look = direction; }
            }
        }
    }
    let mip = base_lod + clamp(roughness, 0., 1.) * (f32(textureNumLevels(room_cube) - 1u) - base_lod);
    return vec4<f32>(textureSampleLevel(room_cube, room_sampler, look, i, mip).rgb, 1.);
}

struct HdriProbe {
    controls: vec4<f32>,
    diffuse_sh: array<vec4<f32>, 9>,
};
@group(0) @binding(12) var<uniform> hdri: HdriProbe;
@group(0) @binding(13) var hdri_cube: texture_cube<f32>;
@group(0) @binding(14) var hdri_sampler: sampler;
@group(0) @binding(15) var hdri_dfg: texture_2d<f32>;

fn hdri_active() -> bool { return hdri.controls.w > 0.5; }

fn hdri_direction(n: vec3<f32>) -> vec3<f32> {
    let s = hdri.controls.x;
    let c = hdri.controls.y;
    return vec3<f32>(c*n.x - s*n.z, n.y, s*n.x + c*n.z);
}

fn hdri_radiance(ray: vec3<f32>, roughness: f32) -> vec3<f32> {
    let levels = f32(textureNumLevels(hdri_cube) - 1u);
    // An optional 256px backdrop precedes the original 128..1 GGX chain.
    let start = max(levels - 7., 0.);
    let lod = start + clamp(roughness, 0., 1.) * (levels - start);
    return hdri.controls.z * textureSampleLevel(hdri_cube, hdri_sampler, hdri_direction(ray), lod).rgb;
}

fn has_authored_lighting(world: vec3<f32>) -> bool {
    return scene.control.y > 0.5 || legacy_sun() || hdri_active() || room_index(world) >= 0;
}

// Shared split-sum response for HDRI and room probes. The remaining energy
// after specular scattering is available to the diffuse lobe. The coat
// caller already applies its own Fresnel weight, so keep that path separate.
struct EnvironmentSpecular {
    radiance: vec3<f32>,
    diffuse_weight: vec3<f32>,
    // Only this directional lobe is replaced by a screen-space hit.
    single_radiance: vec3<f32>,
    single_weight: vec3<f32>,
};

const MULTI_SCATTER_IBL: bool = true;

fn probe_specular(world:vec3<f32>, ray:vec3<f32>, n_dot_v:f32, roughness:f32,
                  f0:vec3<f32>, fallback:vec3<f32>, irradiance:vec3<f32>,
                  coat:bool) -> EnvironmentSpecular {
    let room = room_reflection(world, ray, roughness);
    let has_room = room.a >= 1.0;
    let has_hdri = hdri_active();

    if !MULTI_SCATTER_IBL {
        // Historical path retained only as a controlled native A/B witness.
        var global = fallback;
        var coefficient = f0 + (max(vec3<f32>(1. - roughness),f0) - f0)*pow(1.-n_dot_v,5.);
        if has_hdri {
            let dfg = textureSampleLevel(hdri_dfg, hdri_sampler, vec2<f32>(n_dot_v,roughness), 0.).rg;
            coefficient = f0*dfg.x + dfg.y;
            global = hdri_radiance(ray,roughness) * select(coefficient,vec3<f32>(1.),coat);
        }
        let result=mix(global,room.rgb*select(coefficient,vec3<f32>(1.),coat),room.a);
        return EnvironmentSpecular(result,vec3<f32>(0.96),result,coefficient);
    }
    if !has_room && !has_hdri {
        let fres=f0+(1.-f0)*pow(1.-clamp(n_dot_v,0.,1.),5.);
        return EnvironmentSpecular(fallback,vec3<f32>(0.96),fallback,fres);
    }
    var reflected = room.rgb;
    if !has_room {
        reflected = hdri_radiance(ray, roughness);
    }
    if coat {
        return EnvironmentSpecular(reflected,vec3<f32>(0.96),reflected,vec3<f32>(1.));
    }

    // Fdez-Aguera (JCGT 8(1), 2019), equations 13-18. Use normalized
    // cosine-convolved probe irradiance for the broad multiple-scatter lobe.
    // Guard against slight integration overshoot in the half-float LUT.
    let raw = textureSampleLevel(hdri_dfg, hdri_sampler, vec2<f32>(n_dot_v, roughness), 0.).rg;
    let weights = raw / max(1.0, raw.x + raw.y);
    let single = f0*weights.x + weights.y;
    let missing = max(0.0, 1.0 - weights.x - weights.y);
    let average_fresnel = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    let retained = missing * average_fresnel;
    let multiple = single * retained / max(vec3<f32>(1e-6), vec3<f32>(1.0) - retained);
    let remaining = clamp(vec3<f32>(1.0) - single - multiple, vec3<f32>(0.0), vec3<f32>(1.0));
    return EnvironmentSpecular(reflected*single + irradiance*multiple,remaining,reflected*single,single);
}

fn analytic_base_specular(reflection: vec3<f32>, rough: f32, f0: vec3<f32>, nv: f32) -> vec3<f32> {
    let upper_sky = atmosphere_color(normalize(mix(
        vec3<f32>(reflection.x,max(reflection.y,0.015),reflection.z),vec3<f32>(0.,1.,0.),rough*rough*0.72)));
    let reflectance=f0+(1.-f0)*pow(1.-clamp(nv,0.,1.),5.);
    return upper_sky*reflectance*scene.sky_ambient.rgb*clamp(scene.atmosphere.w,0.,1.)*
        mix(0.82,0.24,rough)*(0.28+0.72*smoothstep(-0.20,0.25,reflection.y));
}

fn ambient_at(normal: vec3<f32>, world: vec3<f32>, plane_n: vec3<f32>) -> vec3<f32> {
    let room = room_diffuse(world,normal,plane_n);
    if room.a >= 1.0 { return room.rgb + storm_fill(normal); }
    if hdri_active() {
        // Replacing (not stacking) implicit analytic fill is required for a
        // zero-strength probe to produce no environment light.
        let diffuse = environment_sh(hdri_direction(normal),hdri.diffuse_sh);
        return mix(diffuse*hdri.controls.z,room.rgb,room.a) + storm_fill(normal);
    }
    return authored_ambient(normal);
}

fn authored_ambient(normal: vec3<f32>) -> vec3<f32> {
    let ambient = mix(vec3<f32>(0.56, 0.37, 0.55), vec3<f32>(1.0), sky_daylight());
    let sky = select(scene.sky_ambient.rgb,vec3<f32>(0.16,0.21,0.31),legacy_sun() && scene.sky_ambient.w < 0.5);
    return vec3<f32>(0.035) + sky * ambient * (0.55 + 0.45 * max(normal.y, 0.0)) + storm_fill(normal);
}

fn authored_light_on_plane(normal: vec3<f32>, world: vec3<f32>, room_world: vec3<f32>, occlusion: f32, receiver_plane: vec3<f32>) -> vec3<f32> {
    let plane_n = contact_plane_normal(normal, receiver_plane);
    let base = ambient_at(normal,room_world,plane_n) * occlusion * screen_ambient_visibility(world, plane_n);
    let sun = normalize(vec3<f32>(0.90,0.305,-0.435));
    let fallback = select(vec3<f32>(0.), vec3<f32>(1.18,1.10,0.99)*max(dot(normal,sun),0.), legacy_sun());
    return base + fallback + direct_lighting(normal, world, receiver_plane);
}

fn atmosphere_color(direction: vec3<f32>) -> vec3<f32> {
    let day = sky_daylight();
    let h = 0.5 * (direction.y + sqrt(direction.y * direction.y + 0.0012));
    let grad = 1.0 - exp(-h * 4.1);
    let sun_glow = pow(max(dot(direction, scene.sun.xyz), 0.0), 6.0);
    let near_horizon = 1.0 - smoothstep(0.025, 0.50, abs(direction.y));
    // Keep the sunset lobe around the sun, not saturated across the sky.
    let sunset = smoothstep(-0.15, 0.026, scene.sun.y);
    let horizon_color = mix(vec3<f32>(0.13, 0.17, 0.26), vec3<f32>(0.43, 0.37, 0.36), sunset);
    let zenith_color = mix(vec3<f32>(0.043, 0.082, 0.18), vec3<f32>(0.17, 0.25, 0.43), sunset);
    let dusk = mix(horizon_color, zenith_color, grad)
        + vec3<f32>(1.06, 0.69, 0.43) * sky_sun_energy() * near_horizon * sun_glow;
    let tint = scene.atmosphere.rgb;
    let daylight = mix(tint * vec3<f32>(1.42, 1.24, 1.08), tint * vec3<f32>(0.36, 0.60, 0.91), grad);
    return mix(dusk, daylight, day);
}

// Average density along a ray for a layer that is constant below its base
// and fades exponentially above it. Integrate the part on either side of the
// base separately so a long diagonal ray cannot miss a thin surface layer.
fn height_fog_mean_density(y0: f32, y1: f32, falloff: f32) -> f32 {
    let lo = min(y0, y1);
    let hi = max(y0, y1);
    if hi <= 0.0 || falloff <= 0.0 { return 1.0; }
    let above_fraction = select(1.0, hi / max(hi - lo, 1e-10), lo < 0.0);
    let above_lo = max(lo, 0.0);
    let exponent_span = (hi - above_lo) * falloff;
    // Evaluate (1-exp(-x))/x without cancellation near a horizontal ray.
    var average: f32;
    if exponent_span < 0.01 {
        average = 1.0 - exponent_span * (0.5 - exponent_span / 6.0);
    } else {
        average = (1.0 - exp(-exponent_span)) / exponent_span;
    }
    return (1.0 - above_fraction) + above_fraction * exp(-above_lo * falloff) * average;
}

// Filter comparison results, not stored depths. A fog sample has no normal,
// so unlike a surface receiver it only needs a small bias toward the light.
fn fog_spot_visibility(world: vec3<f32>, toward: vec3<f32>) -> f32 {
    let clip = spot_shadow.world_to_atlas * vec4<f32>(world + toward * 0.003, 1.0);
    if clip.w <= 0.0 { return 1.0; }
    let p = clip.xyz / clip.w;
    if max(abs(p.x), abs(p.y)) >= 1.0 || p.z <= 0.0 || p.z >= 1.0 { return 1.0; }
    return fog_filtered_visibility(spot_shadow_map, p);
}

fn fog_filtered_visibility(map: texture_depth_2d, p: vec3f) -> f32 {
    let dims = vec2<i32>(textureDimensions(map));
    let uv = p.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let texel = uv * vec2<f32>(dims) - 0.5;
    let origin = vec2<i32>(floor(texel));
    let blend = fract(texel);
    var visible = 0.0;
    for (var y = 0; y < 2; y++) {
        for (var x = 0; x < 2; x++) {
            let pos = clamp(origin + vec2<i32>(x, y), vec2<i32>(0), dims - 1);
            let weight = select(1.0 - blend.x, blend.x, x != 0)
                       * select(1.0 - blend.y, blend.y, y != 0);
            visible += select(0.0, weight, p.z <= textureLoad(map, pos, 0));
        }
    }
    return visible;
}

// Single scattering from the same directional light and casters as live shadows.
// Outside the local map, fade back to authored fog rather than assuming open sky.
const SUN_FOG_STEPS: u32 = 24u;
const SUN_FOG_EDGE_LIMIT: u32 = 4u;

fn sun_fog_visibility(start: vec3f, slope: vec3f, t: f32) -> f32 {
    let p = start + slope * t;
    let edge = max(abs(p.x), abs(p.y));
    if edge >= 1. || p.z <= 0. || p.z >= 1. { return 0.; }
    let visibility = fog_filtered_visibility(live_shadow_map, p);
    return visibility * (1. - smoothstep(0.83, 1., edge)) * (1. - smoothstep(16., 20., t));
}

fn sun_fog(eye: vec3f, ray: vec3f, distance: f32) -> vec3f {
    let gain = scene.fog_lighting.z;
    let slot = u32(live_shadow.params.x);
    if gain <= 0. || scene.fog.w <= 0. || slot == 0u || distance <= 0.
        || scene.display.x != 0. || camera.view_settings.x > 1.5 {
        return vec3f(0.);
    }
    let light = sample_light(scene.lights[slot - 1u], eye);
    let m = live_shadow.world_to_atlas;
    let start = (m * vec4f(eye + light.toward * 0.003, 1.)).xyz;
    let slope = (m * vec4f(ray, 0.)).xyz;
    let y0 = eye.y - scene.control.z;
    let end = min(distance, 20.);
    var transmittance = 1.;
    var lo = 0.;
    var lit = 0.;
    var previous_mid = 0.;
    var previous_visibility = 0.;
    var previous_weight = 0.;
    var edges = 0u;
    for (var i = 1u; i <= SUN_FOG_STEPS; i++) {
        // Prefer nearby samples; integrate density exactly across each bin so
        // looking up through a thin layer cannot generate or lose fog energy.
        let u = f32(i) / f32(SUN_FOG_STEPS);
        let hi = end * u * u;
        let mid = 0.5 * (lo + hi);
        let tau = hi * scene.fog.w * height_fog_mean_density(y0, y0 + ray.y * hi, scene.control.w);
        let next = min(transmittance, exp(-tau));
        let visibility = sun_fog_visibility(start, slope, mid);
        let weight = transmittance - next;
        lit += weight * visibility;

        // A thin occluder can cross a midpoint in a single frame. Integrate
        // the two adjacent half-bins separately: the quadratic march gives
        // them different widths and extinction. Each shares at most half
        // its bin weight with this edge, even when both neighbours differ.
        let change = abs(visibility - previous_visibility);
        if i > 1u && change > 0.2 && edges < SUN_FOG_EDGE_LIMIT {
            let left = sun_fog_visibility(start, slope, 0.5 * (previous_mid + lo));
            let boundary = sun_fog_visibility(start, slope, lo);
            let right = sun_fog_visibility(start, slope, 0.5 * (lo + mid));
            // Trapezoids over two subintervals per half-bin, minus the
            // midpoint contribution already counted for that half.
            let a = (2. * left + boundary) - 3. * previous_visibility;
            let b = (2. * right + boundary) - 3. * visibility;
            // Retain 1/3 of the original estimate. Thin blockers can be
            // missed by both midpoints; full replacement would then pop
            // when the extra samples switch on and off across frames.
            lit += (1. / 12.) * smoothstep(0.2, 0.6, change) * (previous_weight * a + weight * b);
            edges += 1u;
        }
        previous_mid = mid;
        previous_visibility = visibility;
        previous_weight = weight;
        lo = hi;
        transmittance = next;
        if next < 0.0001 { break; }
    }
    return light.radiance * (lit * gain * 0.07957747);
}

// Clip a ray to the forward nappe of the light cone before integrating.
// Local t is centered at the ray's closest point to the light and measured
// in range units, so the polynomial is well-conditioned within [-1, 1].
fn spotlight_cone_interval(
    interval: vec2<f32>, offset: vec3<f32>, ray: vec3<f32>, axis: vec3<f32>, cosine: f32,
) -> vec2<f32> {
    let empty = vec2<f32>(1.0, -1.0);
    var lo = interval.x;
    var hi = interval.y;
    let axial_origin = dot(offset, axis);
    let axial_ray = dot(ray, axis);
    // The squared cone equation also describes a backward cone. Reject it.
    if axial_ray > 0.0 {
        lo = max(lo, -axial_origin / axial_ray);
    } else if axial_ray < 0.0 {
        hi = min(hi, -axial_origin / axial_ray);
    } else if axial_origin < 0.0 {
        return empty;
    }
    if hi <= lo { return empty; }

    let cos2 = cosine * cosine;
    // offset is perpendicular to ray, so there is no cross term in |p|Â².
    let a = axial_ray * axial_ray - cos2;
    let b = axial_origin * axial_ray;
    let c = axial_origin * axial_origin - dot(offset, offset) * cos2;
    if abs(a) <= 1e-6 {
        if b > 1e-7 {
            lo = max(lo, -c / (2.0 * b));
        } else if b < -1e-7 {
            hi = min(hi, -c / (2.0 * b));
        } else if c < 0.0 {
            return empty;
        }
        return vec2<f32>(lo, hi);
    }

    let discriminant = b * b - a * c;
    if discriminant <= 0.0 {
        // Entirely outside for a downward-opening parabola. For an upward
        // one, a tangent (or rounding near the apex) needs no further clip.
        if a < 0.0 { return empty; }
        return vec2<f32>(lo, hi);
    }
    let q = -b - select(-1.0, 1.0, b >= 0.0) * sqrt(discriminant);
    let r0 = q / a;
    let r1 = c / q;
    let entry = min(r0, r1);
    let exit = max(r0, r1);
    if a < 0.0 {
        lo = max(lo, entry);
        hi = min(hi, exit);
    } else if axial_ray > 0.0 {
        // Along-cone rays have one root on each nappe.
        lo = max(lo, exit);
    } else {
        hi = min(hi, entry);
    }
    return vec2<f32>(lo, hi);
}

// Keep the 24 lighting samples. Refine only intervals with strong changes
// in visibility, using the existing map and no extra scattering evaluations.
const FOG_SHADOW_REFINE_STEPS: u32 = 4u;
const FOG_SHADOW_REFINE_INTERVALS: u32 = 4u;

fn fog_shadow_interval_average(
    eye: vec3<f32>, ray: vec3<f32>, light: vec3<f32>,
    t0: f32, t1: f32, visibility0: f32, visibility1: f32,
) -> f32 {
    var a = t0;
    var b = t1;
    var va = visibility0;
    var vb = visibility1;
    var width = 1.0;
    var average = 0.5 * (va + vb);
    for (var i = 0u; i < FOG_SHADOW_REFINE_STEPS; i++) {
        let mid = 0.5 * (a + b);
        let p = eye + ray * mid;
        let to_light = light - p;
        let toward = to_light * inverseSqrt(max(dot(to_light, to_light), 1e-8));
        let vm = fog_spot_visibility(p, toward);
        // Replace the selected interval's trapezoid with two half-width ones.
        average += width * 0.5 * (vm - 0.5 * (va + vb));
        width *= 0.5;
        // The half with the larger visibility change contains the edge.
        if abs(vm - va) > abs(vb - vm) {
            b = mid;
            vb = vm;
        } else {
            a = mid;
            va = vm;
        }
    }
    return clamp(average, 0.0, 1.0);
}

// A capped single-scattering integral from the camera to the visible surface.
// Reuse the existing live shadow map; there's no extra render pass or volume
// allocation. Sky rays end at the light's finite influence boundary.
fn spotlight_fog(eye: vec3f, ray: vec3f, distance: f32) -> vec3<f32> {
    let density = scene.fog.w;
    let gain = scene.fog_lighting.x;
    // Only cardinal drafting views skip shafts, not orthographic cameras.
    if density <= 0.0 || gain <= 0.0 || scene.display.x != 0.0 || camera.view_settings.x > 1.5 {
        return vec3<f32>(0.0);
    }

    let shadow_slot = u32(spot_shadow.params.x);
    var slot = shadow_slot;
    if slot == 0u {
        for (var i = 0u; i < u32(scene.control.x); i++) {
            if scene.lights[i].position_kind.w == 3.0 && scene.lights[i].color_power.w > 0.0 {
                slot = i + 1u;
                break;
            }
        }
    }
    if slot == 0u { return vec3<f32>(0.0); }

    let light = scene.lights[slot - 1u];
    let origin = light.position_kind.xyz;
    let delta = origin - eye;
    let axial = dot(ray, delta);
    let perpendicular = delta - axial * ray;
    let range = light.direction_range.w;
    let remaining = range * range - dot(perpendicular, perpendicular);
    if remaining <= 0.0 { return vec3<f32>(0.0); }
    let chord = sqrt(remaining);
    let extent = chord / range;
    let start = max(-extent, -axial / range);
    let end = min(extent, (distance - axial) / range);
    if end <= start { return vec3<f32>(0.0); }
    let cone = spotlight_cone_interval(
        vec2<f32>(start, end), -perpendicular / range, ray, light.direction_range.xyz, light.shape.x,
    );
    if cone.y <= cone.x { return vec3<f32>(0.0); }
    let lo = max(0.0, axial + cone.x * range);
    let hi = min(distance, axial + cone.y * range);
    if hi <= lo { return vec3<f32>(0.0); }

    let step = (hi - lo) / 24.0;
    let base = scene.control.z;
    let falloff = scene.control.w;
    var sum = vec3<f32>(0.0);
    var previous_visibility = 1.0;
    var previous_weight = vec3<f32>(0.0);
    var refined_intervals = 0u;
    for (var index = 0u; index < 24u; index++) {
        let t = lo + (f32(index) + 0.5) * step;
        let p = eye + ray * t;
        let sample = sample_light(light, p);
        var visibility = 1.0;
        if shadow_slot != 0u {
            visibility = fog_spot_visibility(p, sample.toward);
        }
        let y = p.y - base;
        let medium = density * exp(-max(y, 0.0) * falloff);
        let view_depth = t * density * height_fog_mean_density(eye.y - base, y, falloff);
        let light_depth = length(origin - p) * density
            * height_fog_mean_density(origin.y - base, y, falloff);
        // Isotropic scattering (1/4pi), scaled by the authored artistic gain.
        let weight = sample.radiance * (medium * step * exp(-view_depth - light_depth));
        sum += weight * visibility;
        if shadow_slot != 0u && index > 0u && refined_intervals < FOG_SHADOW_REFINE_INTERVALS {
            let change = abs(previous_visibility - visibility);
            if change > 0.25 {
                let edge_average = fog_shadow_interval_average(
                    eye, ray, origin, t - step, t, previous_visibility, visibility,
                );
                let delta_visibility = edge_average - (previous_visibility + visibility) * 0.5;
                // Only reweight the interval bracketed by these two samples;
                // keep the original end half-bins and the same lighting work.
                sum += (previous_weight + weight) * (0.5 * delta_visibility * smoothstep(0.25, 0.55, change));
                refined_intervals += 1u;
            }
        }
        previous_visibility = visibility;
        previous_weight = weight;
    }
    return max(sum, vec3<f32>(0.0)) * (gain * 0.07957747);
}

// OrbitCamera::ray_for uses a separate origin for each orthographic pixel.
// The direction stays parallel even when the camera is close to a surface.
fn surface_view(world: vec3f) -> vec3f {
    if camera.view_settings.x > 0.5 { return -camera.ray_forward.xyz; }
    let delta = camera.eye.xyz - world;
    return delta * inverseSqrt(max(dot(delta, delta), 1e-8));
}

// Camera-to-surface direction and distance along that pixel's ray.
fn surface_fog_ray(world: vec3f) -> vec4f {
    let delta = world - camera.eye.xyz;
    if camera.view_settings.x > 0.5 {
        let forward = camera.ray_forward.xyz;
        return vec4f(forward, max(dot(delta, forward), 0.));
    }
    let d = max(length(delta), 0.0001);
    return vec4f(delta / d, d);
}

fn fog_depths(world: vec3f, ray: vec4f) -> vec2f {
    let view_dir = ray.xyz;
    let d = ray.w;
    let aerial_strength = scene.atmosphere.w * scene.aerial.x;
    if scene.fog.w <= 0.0 && aerial_strength <= 0.0 {return vec2<f32>(0.);}
    let origin_y = select(camera.eye.y, world.y - d * view_dir.y, camera.view_settings.x > 0.5);
    let height_depth=d*scene.fog.w*height_fog_mean_density(origin_y-scene.control.z,world.y-scene.control.z,scene.control.w);
    let horizon_band=exp(-abs(view_dir.y)*6.);
    let aerial_depth=max(d-scene.aerial.y,0.)*mix(0.0017,0.0041,horizon_band)*aerial_strength;
    return vec2<f32>(height_depth,aerial_depth);
}

fn authored_fog(color: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let ray = surface_fog_ray(world);
    let view_dir = ray.xyz;
    let depths = fog_depths(world, ray);
    let total_depth=depths.x+depths.y;
    if total_depth<=0. {return color;}
    let fog_color=mix(scene.fog.rgb,atmosphere_color(view_dir),depths.y/total_depth);
    // Use the same image-plane origin as the sky, stopping at this surface.
    let eye = select(camera.eye.xyz, world - view_dir * ray.w, camera.view_settings.x > 0.5);
    return mix(fog_color,color,exp(-total_depth))+spotlight_fog(eye,view_dir,ray.w)
        + sun_fog(eye, view_dir, ray.w);
}

fn viewport_mode() -> u32 { return u32(scene.display.x); }

fn wireframe(in: Projected) -> vec4<f32> {
    let pixels = in.bary / max(fwidth(in.bary), vec3<f32>(0.00001));
    if min(pixels.x,min(pixels.y,pixels.z)) > 0.72 { discard; }
    return vec4<f32>(mix(vec3<f32>(0.31,0.58,0.78),vec3<f32>(1.0,0.50,0.10),in.selection),1.);
}

fn diagnostic(in: Projected, mode: u32, base: vec3<f32>, n: vec3<f32>, metallic: f32,
              roughness: f32, ao: f32, alpha: f32, unlit_material: bool) -> vec4<f32> {
    var value = vec3<f32>(0.03);
    switch mode {
        case 6u: {
            var count = 0.0;
            for (var i = 0u; i < u32(scene.control.x); i += 1u) {
                let l = sample_light(scene.lights[i],in.world);
                if max(l.radiance.r,max(l.radiance.g,l.radiance.b)) > 0.0001 && dot(n,l.toward) > 0. {
                    count += 1.;
                }
            }
            value = mix(vec3<f32>(0.03,0.10,0.06),vec3<f32>(0.12,0.74,0.12),min(count,1.));
            value = mix(value,vec3<f32>(1.,0.55,0.025),clamp((count-1.)/2.,0.,1.));
            value = mix(value,vec3<f32>(1.,0.045,0.016),clamp((count-3.)/2.,0.,1.));
        }
        case 7u: { value = base; }
        case 8u: { value = vec3<f32>(roughness); }
        case 9u: { value = vec3<f32>(metallic); }
        case 10u: { value = mix(vec3<f32>(0.04),base,metallic); }
        case 11u: { value = n*0.5+0.5; }
        case 12u: { value = vec3<f32>(ao); }
        case 13u: {
            let distance = max(dot(in.world-camera.eye.xyz,camera.ray_forward.xyz),0.);
            value = vec3<f32>(1.-clamp(log2(1.+distance)/log2(257.),0.,1.));
        }
        case 19u: {
            // Preserve linear camera-space Z as 11+11+10 bits. Each
            // integer is exactly representable in the RGBA16F target.
            let z = max(dot(in.world-camera.eye.xyz,camera.ray_forward.xyz),0.);
            let bits = bitcast<u32>(z);
            value = vec3<f32>(f32(bits & 2047u), f32((bits >> 11u) & 2047u), f32(bits >> 22u));
        }
        case 14u: { value = vec3<f32>(alpha); }
        case 15u: { value = select(vec3<f32>(0.16,0.51,0.28),vec3<f32>(0.56,0.17,0.70),unlit_material); }
        case 16u: { value = select(vec3<f32>(0.035),n*0.5+0.5,is_terrain(in.surface)); }
        case 17u: {
            let h = fract(f32(in.actor_id)*0.61803399 + vec3<f32>(0.,0.3333,0.6667));
            value = clamp(abs(h*6.-3.)-1.,vec3<f32>(0.12),vec3<f32>(0.78));
        }
        default: {}
    }
    return vec4<f32>(value,1.);
}

fn environment_reflection(in: Projected, n: vec3<f32>) -> vec4<f32> {
    let reflection = reflect(-surface_view(in.world),n);
    let room = room_reflection(in.world,reflection,0.);
    if room.a >= 1. { return exposed(room.rgb); }
    if hdri_active() { return exposed(hdri_radiance(reflection,0.)); }
    return exposed(sky_air(reflection));
}

fn neutral_lighting(in: Projected, n: vec3<f32>) -> vec4<f32> {
    let key = max(dot(n,normalize(vec3<f32>(0.50,0.90,0.65))),0.);
    let value = select(vec3<f32>(0.22+0.9*key),authored_light_on_plane(n, in.world, in.room_world, 1., vec3<f32>(0.)),
        has_authored_lighting(in.world));
    return exposed(select_color(vec3<f32>(0.46)*value,in.selection));
}

// clearcoat.z holds scalar thin transmission. Coverage is independent:
// opaque/masked glass uses the sorted pass but not base-map alpha as opacity.
fn coverage(alpha: f32) -> f32 {
    return select(1., clamp(alpha, 0., 1.), material.clearcoat.w > 0.5);
}

// Independent UV pairs share one interpolator to stay within 16 locations.
// Both draws use exactly the same scalar times linear-red mask.
fn transmission_at(in: Projected) -> f32 {
    let factor = material.clearcoat.z;
    if factor <= 0. || material.emissive.w < 0.5 { return factor; }
    return factor * textureSample(transmission_map, transmission_sampler, in.uv_ao_transmission.zw).r;
}

fn glass_through(in: Projected, metal: f32, transmission: f32) -> f32 {
    if transmission <= 0. { return 0.; }
    let n = in.normal / max(length(in.normal), 1e-6);
    let view = surface_view(in.world);
    let f = coat_weight(n, view, 1.);
    return transmission * (1. - metal) * (1. - f) * (1. - f * material.clearcoat.x);
}

// Factor per-channel transmittance into a destination tint and scalar
// source-over. Uncovered samples must not be tinted, including alpha BLEND.
fn glass_tint(in: Projected) -> vec4f {
    return glass_tint_base(in, textureSample(base_map, base_sampler, in.uv_base) * material.base);
}

fn glass_tint_base(in: Projected, rgba: vec4f) -> vec4f {
    var metal = material.params.x;
    if camera.view_settings.w < 1.5 {
        metal *= textureSample(mr_map, mr_sampler, in.uv_mr).b;
    }
    if material.flags.x >= 0. && rgba.a < material.flags.x { discard; }
    let c = coverage(rgba.a);
    let transmitted = c * glass_through(in, clamp(metal, 0., 1.), transmission_at(in));
    let tint = clamp(rgba.rgb * in.color, vec3f(0.), vec3f(1.));
    return vec4f(mix(vec3f(1.), tint, transmitted / max(1. - c + transmitted, 1e-7)), 1.);
}

@fragment
fn glass_filter(in: Projected) -> @location(0) vec4f { return glass_tint(in); }

fn material_output(color: vec3<f32>, alpha: f32) -> vec4<f32> {
    return vec4<f32>(exposed(color).rgb, coverage(alpha));
}

fn surface_output(in: Projected, color: vec3f, alpha: f32, through: f32) -> vec4f {
    // Straight-alpha blending would attenuate specular and emission twice.
    // Dielectric Fresnel keeps the denominator >= 0.04.
    let opacity = 1. - through;
    let surface = select_color(color / opacity, in.selection);
    return vec4f(exposed(authored_fog(surface, in.world)).rgb, coverage(alpha) * opacity);
}

fn emission(in: Projected) -> vec3<f32> {
    if dot(material.emissive.rgb, material.emissive.rgb) == 0.0 { return vec3<f32>(0.0); }
    return material.emissive.rgb * textureSample(emissive_map, emissive_sampler, in.uv_emissive).rgb;
}

@fragment
fn mesh_textured_unlit(in: Projected) -> @location(0) vec4<f32> {
    let color = textureSample(base_map, base_sampler, in.uv_base) * material.base;
    if material.flags.x >= 0.0 && color.a < material.flags.x { discard; }
    return material_output(select_color(color.rgb * in.color, in.selection), color.a);
}

const RESOLVED_NORMAL_SLOPES = true;
var<private> mapped_slope_variance: f32;

fn mapped_normal(in: Projected, n: vec3<f32>, dry: f32) -> vec4<f32> {
    // Build the local tangent frame from world-space and UV derivatives, so
    // normal maps work on static files without authored tangents.
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    let ux = dpdx(in.uv_normal);
    let uy = dpdy(in.uv_normal);
    let mx = dpdx(in.uv_mr);
    let my = dpdy(in.uv_mr);
    let tex = textureSample(normal_map, normal_sampler, in.uv_normal).xyz * 2.0 - 1.0;
    let value = vec3<f32>(tex.xy * material.params.z, tex.z);
    let tx = dpdx(value.xy);
    let ty = dpdy(value.xy);
    let determinant = ux.x * uy.y - ux.y * uy.x;
    if material.params.w < 0.5 || abs(determinant) < 1e-10 { return vec4<f32>(n, 0.0); }
    let inv = 1.0 / determinant;
    let tangent = (dx * uy.y - dy * ux.y) * inv;
    let v_dir = (dy * ux.x - dx * uy.x) * inv;
    let along = tangent - n * dot(n, tangent);
    if dot(along, along) < 1e-10 { return vec4<f32>(n, 0.0); }
    let t = normalize(along);
    let cross_nt = cross(n, t);
    let b = cross_nt * select(-1.0, 1.0, dot(cross_nt, v_dir) >= 0.0);
    // Minification averages tangent-space normals before we normalize them.
    // Preserve the missing length as a variation estimate. A small dead zone
    // prevents normal-map encoding and quantization from dulling smooth maps.
    let variance = clamp(1.0 - dot(tex, tex) - 0.016, 0.0, 1.0);
    let scale_sq = material.params.z * material.params.z;
    let spread = min(0.22, 0.25 * variance * scale_sq);
    // Only the base direct lobe sees variation in the authored tangent map.
    // Stay in tangent space: mesh curvature already has its own filter.
    if RESOLVED_NORMAL_SLOPES && glint_mask != 0u {
        let slopes = (dot(tx, tx) + dot(ty, ty)) / 12.;
        mapped_slope_variance = max(0., min(slopes, 0.0025) - spread);
    }
    // Subdivide the footprint only on curved glossy surfaces. Keep
    // cutout edges, wet overrides, broad lobes and the unlit path out.
    // A 4x4 grid uses quarter-width texture gradients and a sixteenth of
    // the geometric variance in each cell. UV sets may differ.
    // Reserve the extra lookups for minified normals. Area avoids
    // triggering on just the longest edge of a thin grazing footprint.
    let dims = vec2f(textureDimensions(normal_map));
    let area = abs(determinant) * dims.x * dims.y;
    if TEXTURED_FOOTPRINT && glint_mask == 15u && dry < 0.60
        && glint_variance > 0.001 && area > 16. && material.flags.y < 0.5 {
        for (var i = 0u; i < 16u; i++) {
            let p = (vec2f(f32(i & 3u), f32(i >> 2u)) - 1.5) * 0.25;
            let q = textureSampleGrad(normal_map, normal_sampler,
                in.uv_normal + ux*p.x + uy*p.y, ux*0.25, uy*0.25).xyz * 2. - 1.;
            let mr = textureSampleGrad(mr_map, mr_sampler,
                in.uv_mr + mx*p.x + my*p.y, mx*0.25, my*0.25);
            let r = clamp(mr.g * material.params.y, 0.07, 1.);
            let ns = t * (q.x * material.params.z) + b * (q.y * material.params.z)
                   + n * q.z + glint_dx * p.x + glint_dy * p.y;
            let qv = min(0.22, 0.25 * max(0., 1. - dot(q, q) - 0.016) * scale_sq);
            let local = min(1., r*r*r*r + qv + 0.0625 * glint_variance);
            mapped_lobes[i] = vec4f(ns * inverseSqrt(max(1e-10, dot(ns, ns))), local);
        }
        mapped_blend = 0.6 * (1. - smoothstep(0.45, 0.60, dry))
                     * smoothstep(0.001, 0.003, glint_variance) * smoothstep(16., 32., area)
                     * (1. - smoothstep(0.01, 0.02, glint_variance));
    }
    if dot(value, value) < 1e-10 { return vec4<f32>(n, spread); }
    return vec4<f32>(normalize(mat3x3<f32>(t, b, n) * value), spread);
}

fn seasonal_leaf_albedo(base: vec3<f32>, masked: bool, up: f32) -> vec3<f32> {
    if scene.season_leaf.w <= 0. || !masked { return base; }
    // Only strongly green pixels on cutout materials opt in. This preserves
    // bark, neutral detail, opaque buildings and underlying opacity.
    let green = (base.g - max(base.r, base.b)) / max(base.g, 0.05);
    let strength = smoothstep(0.08, 0.30, green);
    let brightness = dot(base, vec3<f32>(0.2126, 0.7152, 0.0722));
    let leaves = mix(base, brightness * scene.season_leaf.rgb, 0.84 * strength);
    let frost = 0.38 * scene.season_ground.w * strength * smoothstep(0.18, 0.88, abs(up));
    return mix(leaves, vec3<f32>(0.64, 0.71, 0.79), frost);
}

fn mesh_textured_impl(in: Projected, facing: bool) -> vec4<f32> {
    let rgba = textureSample(base_map, base_sampler, in.uv_base) * material.base;
    return shade_textured(in, facing, rgba);
}

// Direct-light GGX is evaluated only once per pixel even at 4x MSAA.
// Estimate subpixel variation of the interpolated mesh normal, not the
// material map (its missing variance is handled separately). The two
// axes of a unit square each have variance 1/12. Bound grazing slivers.
const CURVATURE_AA = true;
fn curvature_variance(n: vec3f) -> f32 {
    if !CURVATURE_AA { return 0.; }
    let dx = dpdx(n);
    let dy = dpdy(n);
    let variance = (dot(dx, dx) + dot(dy, dy)) / 12.;
    if glint_mask != 0u && variance < 0.02 {
        glint_dx = dx;
        glint_dy = dy;
        glint_variance = variance;
    }
    return min(0.02, variance);
}

fn direct_roughness(rough: f32, variance: f32) -> f32 {
    if variance <= 1e-10 { return rough; }
    let r = max(rough, 0.07);
    return sqrt(sqrt(min(1., r*r*r*r + variance)));
}

// Filtering a normal map loses slope detail regardless of where the
// light came from. Apply that variance once, after wetness, to both the
// lit base layer and the SSR receiver. Geometry curvature is direct-only.
fn base_roughness(dry: f32, wet: f32, normal_variance: f32, authored: bool) -> f32 {
    let rough = mix(dry, min(dry, 0.18), wet * 0.72);
    if normal_variance <= 0.0 { return rough; }
    let alpha = rough * rough;
    let broadened = sqrt(min(1.0, alpha * alpha + normal_variance));
    // The editor's fixed key has no environment lobe. Bound the increase
    // in GGX width by the lost variance per axis so a small rounding
    // change in a near-flat mip cannot suddenly light the whole shoulder.
    return sqrt(select(min(broadened, alpha + 2.0 * normal_variance), broadened, authored));
}

fn shade_textured(in: Projected, facing: bool, rgba: vec4f) -> vec4<f32> {
    // Directional depth taps follow the actual triangle, never the normal map.
    let receiver_plane = cross(dpdx(in.world), dpdy(in.world));
    // Main viewport preview tiers. Offscreen capture keeps the defaults (Epic).
    let quality = camera.view_settings.w;
    let mode = viewport_mode();
    if mode == 2u { return wireframe(in); }
    var mr = vec4<f32>(1.0);
    if quality < 1.5 || mode >= 6u { mr = textureSample(mr_map, mr_sampler, in.uv_mr); }
    let geometry_normal = in.normal / max(length(in.normal), 1e-6) * select(-1.0, 1.0, facing);
    let curvature = curvature_variance(geometry_normal);
    var surface = vec4<f32>(geometry_normal, 0.0);
    if quality < 0.5 || mode == 3u || mode == 5u || mode == 11u { surface = mapped_normal(in, geometry_normal, material.params.y * mr.g); }
    let n = surface.xyz;
    if mode != 14u && material.flags.x >= 0.0 && rgba.a < material.flags.x { discard; }
    let authored_base = rgba.rgb * in.color;
    var ao = 1.0;
    if material.flags.w > 0.0 && (quality < 2.5 || mode == 12u) {
        ao = mix(1.0, textureSample(occlusion_map, occlusion_sampler, in.uv_ao_transmission.xy).r, material.flags.w);
    }
    if mode == 3u || mode == 4u { return neutral_lighting(in,select(n,geometry_normal,mode==4u)); }
    if mode == 5u { return environment_reflection(in,n); }
    if mode >= 6u {
        return diagnostic(in,mode,authored_base,n,clamp(material.params.x*mr.b,0.,1.),
            clamp(material.params.y*mr.g,0.,1.),ao,rgba.a,material.flags.y>0.5);
    }
    let glow = emission(in);
    if material.flags.y > 0.5 { return material_output(authored_fog(select_color(authored_base + glow, in.selection), in.world), rgba.a); }
    let opaque_ground = material.flags.z <= 0.5 && material.flags.x < 0.0;
    let wet = select(0.0, ground_wetness(in.world, geometry_normal), opaque_ground);
    let base = seasonal_leaf_albedo(authored_base, material.flags.x >= 0.0, geometry_normal.y) * mix(1.0, 0.72, wet);
    let metal = clamp(material.params.x * mr.b, 0.0, 1.0);
    let transmission = transmission_at(in);
    let through = glass_through(in, metal, transmission);
    let diffuse_base = base * (1. - transmission);
    if quality > 2.5 {
        var light = vec3<f32>(0.34 + 0.82 * max(dot(n, normalize(vec3<f32>(0.5, 0.9, 0.65))), 0.0));
        if has_authored_lighting(in.world) { light = authored_light_on_plane(n, in.world, in.room_world, ao, receiver_plane); }
        return surface_output(in, base * (1. - transmission * (1. - metal)) * light + glow, rgba.a, through);
    }
    // A wet surface changes the authored roughness after map evaluation.
    mapped_blend *= 1. - smoothstep(0., 0.05, wet);
    let rough_dry = clamp(material.params.y * mr.g, 0.07, 1.0);
    let authored = has_authored_lighting(in.world);
    let rough = base_roughness(rough_dry, wet, surface.w, authored);
    if authored {
        let view_dir = surface_view(in.world);
        let reflectance_color = clamp(base, vec3<f32>(0.0), vec3<f32>(1.0));
        let reflection = reflect(-view_dir, n);
        let f0 = mix(vec3<f32>(0.04), reflectance_color, metal);
        let analytic_sky=analytic_base_specular(reflection,rough,f0,dot(n,view_dir));
        let weight = coat_weight(geometry_normal, view_dir, material.clearcoat.x);
        let direct = authored_direct_pbr(reflectance_color * (1. - transmission), f0, metal,
            direct_roughness(rough, curvature + mapped_slope_variance), n, geometry_normal, view_dir, in.world, receiver_plane,
            vec2<f32>(weight, direct_roughness(material.clearcoat.y, curvature)));
        var ambient_visibility = 1.0;
        let plane_n = contact_plane_normal(geometry_normal, receiver_plane);
        if material.flags.z <= 0.5 { ambient_visibility = screen_ambient_visibility(in.world, plane_n); }
        let nv = clamp(dot(n,view_dir),0.,1.);
        let irradiance = ambient_at(n,in.room_world,plane_n) * ambient_visibility;
        let ibl = probe_specular(in.world,reflection,nv,rough,f0,analytic_sky,irradiance,false);
        let diffuse = reflectance_color * ((1.0 - metal) * ibl.diffuse_weight) * (1. - transmission);
        let emissive_diffuse = (diffuse * irradiance + ibl.radiance) * ao + glow;
        var shaded = direct + emissive_diffuse;
        if weight > 0.0 {
            let coat_ray = reflect(-view_dir, geometry_normal);
            let coat_rough = material.clearcoat.y;
            let coat_sky = atmosphere_color(normalize(mix(
                vec3<f32>(coat_ray.x, max(coat_ray.y, 0.015), coat_ray.z), vec3<f32>(0.0, 1.0, 0.0),
                coat_rough * coat_rough * 0.72))) * scene.sky_ambient.rgb *
                clamp(scene.atmosphere.w, 0.0, 1.0) * mix(0.82, 0.24, coat_rough) *
                (0.28 + 0.72 * smoothstep(-0.20, 0.25, coat_ray.y));
            let coat_nv = clamp(dot(geometry_normal,view_dir),0.,1.);
            let coat_environment = probe_specular(in.world,coat_ray,coat_nv,coat_rough,vec3<f32>(0.04),coat_sky,vec3<f32>(0.),true).radiance;
            shaded = direct + mix(emissive_diffuse, coat_environment * ao, weight);
        }
        return surface_output(in, shaded, rgba.a, through);
    }
    let v = surface_view(in.world);
    let l = normalize(vec3<f32>(0.50, 0.90, 0.65));
    let h = normalize(v + l);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 1e-4);
    let nh = max(dot(n, h), 0.0);
    let vh = max(dot(v, h), 0.0);
    let filtered = direct_roughness(rough, curvature + mapped_slope_variance);
    let a = filtered * filtered;
    let a2 = a * a;
    let den = nh * nh * (a2 - 1.0) + 1.0;
    var distribution = a2 / (3.14159 * den * den);
    if glint_mask != 0u {
        distribution = glint_distribution(n, h, v, nh, a2, a2 / (den * den)) / 3.14159;
    }
    let k = (filtered + 1.0) * (filtered + 1.0) * 0.125;
    let vis = (nl / (nl * (1.0 - k) + k)) * (nv / (nv * (1.0 - k) + k));
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let diffuse = (vec3<f32>(1.0) - fresnel) * (1.0 - metal) * diffuse_base / 3.14159;
    let specular = fresnel * distribution * vis / max(4.0 * nl * nv, 1e-4);
    let ambient = base * mix(0.36, 0.20, metal) * (1. - transmission * (1. - metal));
    var ambient_visibility = 1.0;
    if material.flags.z <= 0.5 { ambient_visibility = screen_ambient_visibility(in.world, contact_plane_normal(geometry_normal, receiver_plane)); }
    var shaded = (ambient + base * (1. - transmission * (1. - metal)) * storm_fill(n)) * ao * ambient_visibility + (diffuse + specular) * nl * 1.55 + glow;
    if material.clearcoat.x > 0.0 {
        let weight = coat_weight(geometry_normal, v, material.clearcoat.x);
        let highlight = coat_brdf_pi(geometry_normal, v, l, direct_roughness(material.clearcoat.y, curvature)) *
            max(dot(geometry_normal, l), 0.0) * (1.55 / 3.14159);
        shaded = mix(shaded, vec3<f32>(highlight), weight);
    }
    return surface_output(in, shaded, rgba.a, through);
}

// Antiderivative of a unit checker wave, integrated over a pixel footprint.
// This converges to the mean at distance instead of flickering at the skyline.
fn tri(x: vec2<f32>) -> vec2<f32> { return 1.0 - abs(fract(x * 0.5) * 2.0 - 1.0); }
fn check(p: vec2<f32>) -> f32 {
    let w = clamp(fwidth(p), vec2<f32>(0.0001), vec2<f32>(100.0));
    let wave = (tri(p+w*0.5)-tri(p-w*0.5))/w;
    return wave.x*wave.y;
}
// World-scale, band-limited detail; no texture assets are required for a starter.
fn terrain_hash(p: vec2<f32>) -> f32 {
    let q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.11369, 0.13787));
    let h = q + dot(q, q.yzx + 19.19);
    return fract((h.x + h.y) * h.z);
}
fn terrain_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    let low = mix(terrain_hash(i), terrain_hash(i + vec2<f32>(1.0, 0.0)), t.x);
    let high = mix(terrain_hash(i + vec2<f32>(0.0, 1.0)), terrain_hash(i + 1.0), t.x);
    return mix(low, high, t.y);
}
fn terrain_detail(p: vec2<f32>) -> f32 {
    let pixel = fwidth(p);
    let weight = 1.0 - smoothstep(0.30, 0.95, max(pixel.x, pixel.y));
    return mix(0.5, terrain_noise(p), weight);
}
fn is_terrain(surface: f32) -> bool {
    return surface == 1. || surface == 3.;
}
// Grayscale, world-aligned reference swatches. Both reflectance and
// perceptual roughness resolve to their average when cells get sub-pixel.
fn reference_checker(in: Projected) -> vec2<f32> {
    // Scene scale: a 100 cm tile is a 1 m tile in the renderer.
    let uv = in.world.xz;
    let light_cell = clamp(0.5 + check(uv) * 0.5, 0.0, 1.0);
    let edge = abs(fract(uv + 0.5) - 0.5);
    let footprint = max(fwidth(uv), vec2<f32>(0.001));
    let half_width = footprint * 0.5;
    let inner = smoothstep(vec2<f32>(0.012) - half_width, vec2<f32>(0.012) + half_width, edge);
    let line = (1.0 - inner.x * inner.y) * (1.0 - smoothstep(0.10, 0.48, max(footprint.x, footprint.y)));
    let diffuse = mix(mix(0.239583, 0.291667, light_cell), 0.338542, line);
    let roughness = mix(0.65, 0.50, light_cell);
    return vec2<f32>(diffuse, roughness);
}
fn land_base(in:Projected) -> vec3<f32> {
    if in.surface == 3. {
        return vec3<f32>(reference_checker(in).x);
    }
    if in.surface == 2. {
        // Align tile space with the slab perimeter (the prototype is yawed).
        let p = vec2<f32>(0.991562*in.local.x-0.129634*in.local.z,
                           0.129634*in.local.x+0.991562*in.local.z) / 2.8;
        let delta = vec2<f32>(0.5)-abs(fract(p)-0.5);
        let aa = max(fwidth(p)*0.65,vec2<f32>(0.0004));
        let fill = smoothstep(vec2<f32>(0.004)-aa,vec2<f32>(0.004)+aa,delta);
        let tone = 0.98 + 0.018*check(p);
        return mix(vec3<f32>(0.16,0.14,0.14),in.color*tone,fill.x*fill.y);
    }
    let p = in.local.xz;
    let macro_tone = terrain_detail(p * 0.088);
    let breakup = terrain_detail(p * 0.39 + vec2<f32>(11.0, 7.0));
    let grain = terrain_detail(p * 3.15);
    let steep = 1.0 - abs(in.normal.y) / max(length(in.normal), 0.0001);
    let rock = smoothstep(0.10, 0.37, steep + (macro_tone - 0.5) * 0.24 + (breakup - 0.5) * 0.13);
    let vegetation = mix(vec3<f32>(0.31, 0.48, 0.32), vec3<f32>(0.61, 0.70, 0.45), macro_tone);
    let mineral = mix(vec3<f32>(0.42, 0.41, 0.40), vec3<f32>(0.81, 0.68, 0.56), breakup);
    return in.color * mix(vegetation, mineral, rock) * (0.85 + grain * 0.30);
}
fn seasonal_snow(in: Projected, normal: vec3<f32>) -> f32 {
    if scene.season_ground.w <= 0. || !is_terrain(in.surface) { return 0.; }
    let up = clamp(normal.y, 0., 1.);
    let broad_patch = terrain_detail(in.world.xz * 0.48);
    let micro = terrain_detail(in.world.xz * 2.6);
    let variation = 0.19 * (broad_patch - 0.5) + 0.09 * (micro - 0.5);
    return smoothstep(0.50, 0.90, up + variation) * scene.season_ground.w;
}
fn seasonal_land_albedo(in: Projected, base: vec3<f32>, snow: f32) -> vec3<f32> {
    if scene.season_leaf.w <= 0. || !is_terrain(in.surface) { return base; }
    let grain = terrain_detail(in.world.xz * 4.1);
    let snow_albedo = vec3<f32>(0.76, 0.82, 0.89) * (0.94 + 0.10 * grain);
    return mix(base * scene.season_ground.rgb, snow_albedo, snow);
}
fn terrain_border(in: Projected, color: vec3<f32>) -> vec3<f32> {
    if !is_terrain(in.surface) || camera.view_settings.x > 0.5 {
        return color;
    }
    // This fades shading to the exact sky at the finite terrain perimeter.
    // No geometry, brush hit tests or collision are changed.
    // Normalize each axis independently. A fixed metre threshold turns every
    // interior pixel past the old starter's boundary into sky on large grids.
    let edge = abs(in.local.xz) / max(in.terrain_half_extent, vec2<f32>(0.01));
    let local_edge = max(edge.x, edge.y);
    let ray = in.world - camera.eye.xyz;
    let d = max(length(ray), 0.0001);
    let direction = ray / d;
    let edge_fade = smoothstep(123. / 148.2, 147.2 / 148.2, local_edge);
    if edge_fade <= 0. { return color; }
    return mix(color, sky_radiance(camera.eye.xyz, direction), edge_fade);
}
fn mesh_impl(in: Projected, facing: bool) -> vec4<f32> {
    // Use the triangle's geometric plane, not the smoothed lighting normal.
    let receiver = cross(dpdx(in.world), dpdy(in.world));
    let magnitude = max(length(in.normal), 0.0001);
    let n = (in.normal / magnitude) * select(-1.0, 1.0, facing);
    let mode = viewport_mode();
    if mode == 2u { return wireframe(in); }
    if mode == 3u || mode == 4u { return neutral_lighting(in,n); }
    if mode == 5u { return environment_reflection(in,n); }
    if in.surface == 3. {
        let swatch = reference_checker(in);
        let base = vec3<f32>(swatch.x);
        if mode >= 6u { return diagnostic(in,mode,base,n,0.,swatch.y,1.,1.,false); }
        if has_authored_lighting(in.world) {
            let view = surface_view(in.world);
            let wet = ground_wetness(in.world, n);
            let snow = seasonal_snow(in, n);
            let wet_base = seasonal_land_albedo(in, base, snow) * mix(1.0, 0.72, wet * (1.0 - snow));
            let rough = mix(mix(swatch.y, 0.18, wet * 0.72), 0.88, snow);
            let direct = authored_direct_pbr(wet_base, vec3<f32>(0.04), 0., rough, n, n, view, in.world, receiver, vec2<f32>(0.0));
            let reflection = reflect(-view,n);
            let nv = clamp(dot(n,view),0.,1.);
            let irradiance = ambient_at(n,in.room_world,contact_plane_normal(n,receiver)) * screen_ambient_visibility(in.world, n);
            let ibl = probe_specular(in.world,reflection,nv,rough,vec3<f32>(0.04),vec3<f32>(0.),irradiance,false);
            let shaded = direct + ibl.radiance + wet_base * ibl.diffuse_weight * irradiance;
            return exposed(terrain_border(in, authored_fog(select_color(shaded, in.selection), in.world)));
        }
    }
    if mode >= 6u { return diagnostic(in,mode,in.color,n,0.,0.8,1.,1.,false); }
    if has_authored_lighting(in.world) && !(legacy_sun() && in.surface > 0.5 && room_index(in.world) < 0) {
        let snow = seasonal_snow(in, n);
        let albedo = seasonal_land_albedo(in, select(in.color, land_base(in), in.surface > 0.5), snow);
        let base = select_color(albedo, in.selection);
        let shaded = base * mix(1.0, 0.72, ground_wetness(in.world, n) * (1.0 - snow)) * authored_light_on_plane(n, in.world, in.room_world, 1.0, receiver);
        return exposed(terrain_border(in, authored_fog(shaded, in.world)));
    }
    if in.surface > 0.5 {
        let sun = normalize(vec3<f32>(0.90,0.305,-0.435));
        let visibility = select(in.sun_visibility, 1.0, !is_terrain(in.surface));
        let diffuse = max(dot(n,sun),0.0) * visibility;
        let fallback = mix(vec3<f32>(0.095,0.115,0.17),vec3<f32>(0.115,0.145,0.24),clamp(n.y,0.0,1.0));
        let hemi = select(fallback,scene.sky_ambient.rgb*(0.55 + 0.45*max(n.y,0.)),scene.sky_ambient.w > 0.5);
        let snow = seasonal_snow(in, n);
        let base = seasonal_land_albedo(in, land_base(in), snow)
            * mix(1.0, 0.72, ground_wetness(in.world, n) * (1.0 - snow));
        let lit = base*((hemi + storm_fill(n)) * screen_ambient_visibility(in.world,contact_plane_normal(n,receiver)) +vec3<f32>(1.96,1.77,1.57)*diffuse+direct_lighting(n,in.world,receiver));
        let shaded = authored_fog(mix(lit,vec3<f32>(0.18,0.55,1.0),in.selection*0.28), in.world);
        return exposed(terrain_border(in, shaded));
    }
    let key = max(dot(n, normalize(vec3<f32>(0.50, 0.90, 0.65))), 0.0);
    let fill = max(dot(n, normalize(vec3<f32>(-0.7, 0.45, -0.5))), 0.0);
    let base = mix(in.color, vec3<f32>(0.18, 0.55, 1.0), in.selection * 0.28);
    return exposed(authored_fog(base * mix(1.0, 0.72, ground_wetness(in.world, n)) * (vec3<f32>(0.26 + key * 0.70 + fill * 0.18) + storm_fill(n)), in.world));
}

@fragment
fn mesh_unlit(in: Projected) -> @location(0) vec4<f32> {
    if in.surface > 0.5 {return exposed(mix(land_base(in),vec3<f32>(0.18,0.55,1.0),in.selection*0.28));}
    let base = mix(in.color, vec3<f32>(0.18, 0.55, 1.0), in.selection * 0.28);
    return exposed(base);
}

// Optional material information pass: view-space octahedral normal,
// perceptual roughness and receiver validity plus RGB directional response
// and exposed fallback radiance. Legacy/unlit/translucent surfaces are invalid.
fn ssr_encode_normal(n: vec3<f32>) -> vec2<f32> {
    let v = n / max(abs(n.x)+abs(n.y)+abs(n.z), 1e-7);
    let sign_xy = select(vec2<f32>(-1.),vec2<f32>(1.),v.xy >= vec2<f32>(0.));
    return select((1.-abs(v.yx))*sign_xy, v.xy, v.z >= 0.) * 0.5 + 0.5;
}

struct SsrSurface {
    @location(0) info: vec4<f32>,
    @location(1) response: vec4<f32>,
    @location(2) fallback: vec4<f32>,
};
fn no_ssr_surface() -> SsrSurface {return SsrSurface(vec4<f32>(0.),vec4<f32>(0.),vec4<f32>(0.));}
@fragment
fn ssr_surface_plain(in: Projected) -> SsrSurface {
    return no_ssr_surface();
}

fn ssr_surface_impl(in: Projected, facing: bool) -> SsrSurface {
    let receiver_plane=cross(dpdx(in.world),dpdy(in.world));
    let rgba = textureSample(base_map,base_sampler,in.uv_base)*material.base;
    let quality = camera.view_settings.w;
    var mr = vec4<f32>(1.);
    if quality < 1.5 { mr = textureSample(mr_map,mr_sampler,in.uv_mr); }
    let gn = in.normal/max(length(in.normal),1e-6)*select(-1.,1.,facing);
    var surface = vec4<f32>(gn,0.);
    if quality < 0.5 { surface = mapped_normal(in, gn, 1.); }
    if material.flags.x >= 0. && rgba.a < material.flags.x { discard; }
    if material.flags.z > 0.5 {
        // Suppress opaque SSR beneath visible transparent overlays.
        if coverage(rgba.a) <= 0.001 { discard; }
        return no_ssr_surface();
    }
    if material.flags.y > 0.5 || quality > 2.5 || viewport_mode()>1u { return no_ssr_surface(); }
    let wet = select(0.,ground_wetness(in.world,gn),material.flags.x < 0.);
    let base = seasonal_leaf_albedo(rgba.rgb*in.color,material.flags.x >= 0.,gn.y)*mix(1.,0.72,wet);
    let metal=clamp(material.params.x*mr.b,0.,1.);
    let dry=clamp(material.params.y*mr.g,0.07,1.);
    let rough = base_roughness(dry, wet, surface.w, has_authored_lighting(in.world));
    // Skip expensive room/HDRI reconstruction on receivers already excluded
    // by the authored threshold. ray_y.w was previously unused.
    var ao=1.;
    if material.flags.w>0. && quality<2.5 {
        ao=mix(1.,textureSample(occlusion_map,occlusion_sampler,in.uv_ao_transmission.xy).r,material.flags.w);
    }
    if rough>=camera.ray_y.w {return no_ssr_surface();}
    let n = surface.xyz;
    let view_n=vec3<f32>(dot(n,normalize(camera.ray_x.xyz)),dot(n,normalize(camera.ray_y.xyz)),
        -dot(n,camera.ray_forward.xyz));
    let f0=mix(vec3<f32>(0.04),clamp(base,vec3<f32>(0.),vec3<f32>(1.)),metal);
    // Match the base (not coat) directional environment component of the
    // beauty pass. Preserve direct highlights, diffuse, emission and the
    // broad multiple-scattering lobe. Both textures are in RGB, not luminance.
    let view = surface_view(in.world);
    let nv=clamp(dot(n,view),0.,1.);
    var response=f0+(1.-f0)*pow(1.-nv,5.);
    var fallback=vec3<f32>(0.);
    var attenuation=1.;
    if viewport_mode()==0u {
        attenuation=ao*(1.-coat_weight(gn,view,material.clearcoat.x))*(1.-in.selection*0.20);
        let depths = fog_depths(in.world, surface_fog_ray(in.world));
        attenuation*=exp(-depths.x-depths.y);
        if has_authored_lighting(in.world) {
            let reflection=reflect(-view,n);
            let plane_n=contact_plane_normal(gn,receiver_plane);
            let ambient_visibility=screen_ambient_visibility(in.world,plane_n);
            let irradiance=ambient_at(n,in.room_world,plane_n)*ambient_visibility;
            let ibl=probe_specular(in.world,reflection,nv,rough,f0,
                analytic_base_specular(reflection,rough,f0,nv),irradiance,false);
            fallback=ibl.single_radiance;
            response=ibl.single_weight;
        }
    }
    return SsrSurface(vec4<f32>(ssr_encode_normal(view_n),rough,1.),
        vec4<f32>(clamp(response*attenuation,vec3<f32>(0.),vec3<f32>(1.)),1.),
        exposed(fallback*attenuation));
}

@fragment
fn ssr_surface_textured(in: Projected, @builtin(front_facing) facing: bool) -> SsrSurface {
    return ssr_surface_impl(in,facing);
}

// Diffuse response is linear reflectance, not already-lit scene color.
// A zero response means no diffuse receiving lobe, including authored unlit,
// metals and transparent overlays. Keep their depth/coverage for occlusion.
fn gi_fog_transmission(in: Projected) -> f32 {
    if viewport_mode()!=0u {return 1.;}
    let depths = fog_depths(in.world, surface_fog_ray(in.world));
    return exp(-depths.x-depths.y);
}
fn gi_diffuse_plain(in: Projected,facing:bool) -> vec4<f32> {
    if viewport_mode()>1u {return vec4<f32>(0.);}
    let gn=in.normal/max(length(in.normal),1e-6)*select(-1.,1.,facing);
    var base=select(in.color,land_base(in),in.surface>0.5);
    if viewport_mode()==0u {
        if in.surface==3. {base=vec3<f32>(reference_checker(in).x);}
        let snow=seasonal_snow(in,gn);
        base=seasonal_land_albedo(in,base,snow)*mix(1.,0.72,ground_wetness(in.world,gn)*(1.-snow));
    }
    return vec4<f32>(clamp(base,vec3<f32>(0.),vec3<f32>(1.))*0.96*
        (1.-in.selection*0.28)*gi_fog_transmission(in),1.);
}
fn gi_diffuse_textured(in:Projected,facing:bool) -> vec4<f32> {
    let rgba=textureSample(base_map,base_sampler,in.uv_base)*material.base;
    let quality=camera.view_settings.w;
    var mr=vec4<f32>(1.);
    if quality<1.5 {mr=textureSample(mr_map,mr_sampler,in.uv_mr);}
    var ao=1.;
    if material.flags.w>0. && quality<2.5 {
        ao=mix(1.,textureSample(occlusion_map,occlusion_sampler,in.uv_ao_transmission.xy).r,material.flags.w);
    }
    if material.flags.x>=0. && rgba.a<material.flags.x {discard;}
    if material.flags.z>0.5 {
        if coverage(rgba.a)<=0.001 {discard;}
        return vec4<f32>(0.);
    }
    if material.flags.y>0.5 || viewport_mode()>1u {return vec4<f32>(0.);}
    let gn=in.normal/max(length(in.normal),1e-6)*select(-1.,1.,facing);
    var base=rgba.rgb*in.color;
    var attenuation=ao*(1.-in.selection*0.20);
    if viewport_mode()==0u {
        let wet=select(0.,ground_wetness(in.world,gn),material.flags.x<0.);
        base=seasonal_leaf_albedo(base,material.flags.x>=0.,gn.y)*mix(1.,0.72,wet);
        let view = surface_view(in.world);
        attenuation*=(1.-coat_weight(gn,view,material.clearcoat.x))*gi_fog_transmission(in);
    }
    let metal=clamp(material.params.x*mr.b,0.,1.);
    return vec4<f32>(clamp(base,vec3<f32>(0.),vec3<f32>(1.))*0.96*(1.-metal)*clamp(attenuation,0.,1.),1.);
}
@fragment
fn gi_surface_plain(in:Projected,@builtin(front_facing) facing:bool) -> @location(0) vec4<f32> {
    return gi_diffuse_plain(in,facing);
}
@fragment
fn gi_surface_textured(in:Projected,@builtin(front_facing) facing:bool) -> @location(0) vec4<f32> {
    return gi_diffuse_textured(in,facing);
}
struct ScreenSurface {
    @location(0) info:vec4<f32>,
    @location(1) response:vec4<f32>,
    @location(2) fallback:vec4<f32>,
    @location(3) diffuse:vec4<f32>,
};
@fragment
fn screen_surface_plain(in:Projected,@builtin(front_facing) facing:bool) -> ScreenSurface {
    let ssr=no_ssr_surface();
    return ScreenSurface(ssr.info,ssr.response,ssr.fallback,gi_diffuse_plain(in,facing));
}
@fragment
fn screen_surface_textured(in:Projected,@builtin(front_facing) facing:bool) -> ScreenSurface {
    let ssr=ssr_surface_impl(in,facing);
    return ScreenSurface(ssr.info,ssr.response,ssr.fallback,gi_diffuse_textured(in,facing));
}

// Light-space source reflectance: no camera exposure, ambient, selection,
// fog or already-lit color. Unlit/metal remain opaque occluders.
@fragment
fn gi_source_plain(in:Projected) -> @location(0) vec4<f32> {
    var base=in.color;
    if in.surface>0.5 {base=land_base(in);}
    return vec4<f32>(clamp(base,vec3<f32>(0.),vec3<f32>(1.))*0.96,1.);
}
@fragment
fn gi_source_textured(in:Projected) -> @location(0) vec4<f32> {
    let rgba=textureSample(base_map,base_sampler,in.uv_base)*material.base;
    let mr=textureSample(mr_map,mr_sampler,in.uv_mr);
    if material.flags.x>=0. && rgba.a<material.flags.x {discard;}
    if material.flags.z>0.5 {discard;}
    if material.flags.y>0.5 {return vec4<f32>(0.,0.,0.,1.);}
    let metal=clamp(material.params.x*mr.b,0.,1.);
    return vec4<f32>(clamp(rgba.rgb*in.color,vec3<f32>(0.),vec3<f32>(1.))*0.96*(1.-metal)*(1.-0.04*material.clearcoat.x),1.);
}

struct SkyVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) ray: vec3<f32>,
    @location(1) ray_offset: vec3<f32>,
};
@vertex
fn sky_vs(@builtin(vertex_index) index:u32) -> SkyVarying {
    let p = vec2<f32>(f32((index << 1u) & 2u),f32(index & 2u))*2.0-1.0;
    var out:SkyVarying;
    out.position=vec4<f32>(p,1.0,1.0);
    let orthographic = camera.view_settings.x > 0.5;
    let screen_diff = camera.ray_x.xyz * p.x + camera.ray_y.xyz * p.y;
    out.ray = camera.ray_forward.xyz + select(screen_diff, vec3<f32>(0.0), orthographic);
    out.ray_offset = select(vec3<f32>(0.0), screen_diff, orthographic);
    return out;
}
struct GridPixel {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};
fn grid_coverage(world: vec2<f32>, footprint: vec2<f32>, cell: f32) -> f32 {
    let line_distance = abs(fract(world / cell + 0.5) - 0.5) * cell;
    let pixel_distance = line_distance / footprint;
    let coverage = (1.0 - smoothstep(vec2<f32>(0.15), vec2<f32>(0.9), pixel_distance))
        * (1.0 - smoothstep(vec2<f32>(0.10), vec2<f32>(0.40), footprint / cell));
    return max(coverage.x, coverage.y);
}
@fragment
fn grid_fs(in: SkyVarying) -> GridPixel {
    // Perspective and top/bottom use XZ at Y=0. Front/back use XY at Z=0,
    // left/right use ZY at X=0. Intersect the identical camera rays used by tools.
    let axis_normal = u32(camera.view_settings.y);
    let orthographic = camera.view_settings.x > 0.5;
    let origin = camera.eye.xyz + in.ray_offset;
    let along = in.ray[axis_normal];
    let safe = select(-max(abs(along), 0.00001), max(abs(along), 0.00001), along >= 0.0);
    let t = -origin[axis_normal] / safe;
    let world = origin + clamp(t, -1.0e8, 1.0e8) * in.ray;
    var plane = world.xz;
    if axis_normal == 0u { plane = world.zy; }
    if axis_normal == 2u { plane = world.xy; }
    let footprint = max(fwidth(plane), vec2<f32>(0.000001));
    let anchor = max(camera.ray_x.w, 0.001);
    let lod = clamp(log2(12.0 * max(footprint.x, footprint.y) / anchor) / log2(10.0), -5.0, 7.0);
    let cell = anchor * pow(10.0, floor(lod));
    let phase = smoothstep(0.0, 1.0, fract(lod));
    let fine = grid_coverage(plane, footprint, cell);
    let middle = grid_coverage(plane, footprint, cell * 10.0);
    let broad = grid_coverage(plane, footprint, cell * 100.0);
    let coverage = max(mix(fine * 0.21, middle * 0.21, phase),
                       mix(middle * 0.60, broad * 0.60, phase));
    let x_axis = (1.0 - smoothstep(0.18, 0.95, abs(plane.y) / footprint.y)) * 0.72;
    let z_axis = (1.0 - smoothstep(0.18, 0.95, abs(plane.x) / footprint.x)) * 0.72;
    let axis = max(x_axis, z_axis);
    let grid_color = vec3<f32>(0.105, 0.121, 0.151);
    let red = vec3<f32>(0.21, 0.055, 0.066);
    let green = vec3<f32>(0.046, 0.183, 0.084);
    let blue = vec3<f32>(0.047, 0.124, 0.26);
    // Internal Y is vertical; the editor labels it Z, matching Unreal.
    let first_color = select(red, green, axis_normal == 0u);
    let second_color = select(blue, green, axis_normal == 1u);
    let axis_color = select(first_color, second_color, z_axis > x_axis);
    let origin_marker = 1.0 - smoothstep(2.7, 4.0, length(plane / footprint));
    let color = mix(mix(grid_color, axis_color, axis), vec3<f32>(0.35, 0.36, 0.39), origin_marker * 0.8);
    let distance = max(camera.ray_forward.w, 0.01);
    let perspective_fade = (1.0 - smoothstep(distance * 5.0, distance * 46.0, t))
        * smoothstep(0.002, 0.027, abs(along));
    let fade = select(perspective_fade, 1.0, orthographic);
    let world_clip = project_camera(vec4<f32>(world, 1.0));
    let depth = world_clip.z / max(world_clip.w, 0.000001);
    let opacity = max(max(coverage, axis), origin_marker * 0.8) * fade;
    if t <= 0.0 || depth <= 0.0 || depth >= 1.0 || opacity < 0.001 {
        discard;
    }
    return GridPixel(vec4<f32>(color, opacity), depth);
}
// A world-space density field. Quintic interpolation keeps derivatives smooth
// at lattice boundaries, including when the wind moves the sampling domain.
fn cloud_hash(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn cloud_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f*f*f*(f*(f*6.0-15.0)+10.0);
    let a = mix(cloud_hash(i), cloud_hash(i+vec3<f32>(1.,0.,0.)), u.x);
    let b = mix(cloud_hash(i+vec3<f32>(0.,1.,0.)), cloud_hash(i+vec3<f32>(1.,1.,0.)), u.x);
    let c = mix(cloud_hash(i+vec3<f32>(0.,0.,1.)), cloud_hash(i+vec3<f32>(1.,0.,1.)), u.x);
    let d = mix(cloud_hash(i+vec3<f32>(0.,1.,1.)), cloud_hash(i+vec3<f32>(1.,1.,1.)), u.x);
    return mix(mix(a,b,u.y), mix(c,d,u.y), u.z);
}
fn sky_air(d: vec3<f32>) -> vec3<f32> {
    let h = 0.5 * (d.y + sqrt(d.y*d.y + 0.0012));
    let blue = mix(vec3<f32>(0.54,0.65,0.74), vec3<f32>(0.105,0.25,0.52), 1.0-exp(-h*3.8));
    let below = smoothstep(0.012, 0.48, -d.y);
    let legacy = mix(blue, vec3<f32>(0.34,0.43,0.53), below);
    let strength = clamp(scene.atmosphere.w, 0., 1.);
    let facing = max(dot(d, scene.sun.xyz), 0.);
    let disk = smoothstep(0.99945, 0.99985, facing) * scene.sun.w * smoothstep(-0.025, 0.005, scene.sun.y);
    let air = mix(atmosphere_color(d), atmosphere_color(vec3<f32>(0.,-1.,0.))*0.76, below * 0.50)
        + sky_sun_energy()*disk*2.0;
    return mix(legacy, air, strength);
}
// A spherical shell is intersected analytically: no dome mesh, texture seam,
// or flat-plane division by the view elevation. The local ground is tangent
// to the sphere at the world origin; the radius is an artistic world scale.
const CLOUD_PLANET_RADIUS = 2400.;

fn cloud_sphere_span(eye: vec3<f32>, d: vec3<f32>, r: f32) -> vec2<f32> {
    let radial = eye + vec3<f32>(0., CLOUD_PLANET_RADIUS, 0.);
    let b = dot(radial, d);
    let c = dot(radial, radial) - r*r;
    let discriminant = b*b-c;
    if discriminant < 0. { return vec2<f32>(1., -1.); }
    let root = sqrt(discriminant);
    // Compute the small root without subtracting two nearly equal numbers.
    let far_root = -b - select(-root, root, b >= 0.);
    if abs(far_root) < 0.00001 { return vec2<f32>(-b); }
    let other_root = c/far_root;
    return vec2<f32>(min(far_root, other_root), max(far_root, other_root));
}

// View and light rays share the same cloud shape and vertical envelope.
// Light samples use a coarser filter so small detail cannot flicker in shadows.
fn cloud_density(world: vec3<f32>, h: f32, wind: vec2<f32>, threshold: f32,
                 detail_weight: f32, fine_weight: f32) -> f32 {
    let envelope = smoothstep(0.,0.30,h) * (1.-smoothstep(0.64,1.,h));
    if envelope <= 0. { return 0.; }
    let horizontal = (world.xz-wind)*0.012;
    let q = vec3<f32>(horizontal.x, h*1.13, horizontal.y)+vec3<f32>(15.17,7.11,24.32);
    let shape = cloud_noise(q);
    let edge = threshold + 0.10*smoothstep(0.47,1.,h);
    // Include the maximum possible fine-detail contribution in the empty-space bound.
    if shape*(1.-detail_weight)+detail_weight+0.44*fine_weight < edge-0.055 { return 0.; }
    var field = shape;
    if detail_weight > 0.005 {
        let detail = cloud_noise(q*2.91+vec3<f32>(9.43,25.15,1.43));
        field = mix(shape,detail,detail_weight);
        if fine_weight > 0.004 && field < edge + 0.18 {
            let fine = cloud_noise(q*6.31+vec3<f32>(31.07,11.4,4.73));
            field += (fine-0.56)*fine_weight;
        }
    }
    return smoothstep(edge-0.055,edge+0.13,field)*envelope;
}

fn sky_radiance(eye: vec3f, d: vec3f) -> vec3<f32> {
    // A panorama replaces the clear sky, not an explicitly authored cloud layer.
    let panorama = hdri.controls.w > 1.5;
    var air: vec3<f32>;
    if panorama {
        air = hdri.controls.z * textureSampleLevel(hdri_cube, hdri_sampler, hdri_direction(d), 0.).rgb;
    } else {
        air = sky_air(d);
    }
    let authored = scene.cloud_motion.w > 0.5;
    if !authored && (panorama || scene.atmosphere.w > 0.) { return air; }
    let cfg = select(vec4<f32>(0.56, 0.9, 110., 55.), scene.clouds, authored);
    if cfg.x <= 0. || cfg.y <= 0. || cfg.w <= 0. { return air; }
    let base_radius = CLOUD_PLANET_RADIUS + cfg.z;
    let outer = cloud_sphere_span(eye, d, base_radius + cfg.w);
    let inner = cloud_sphere_span(eye, d, base_radius);
    var entry = max(outer.x, 0.);
    var exit = outer.y;
    // Use the first visible interval of the shell, whether the camera
    // is under, inside, or above it. Never trace behind the ground.
    if inner.x <= inner.y {
        if entry >= inner.x && entry < inner.y {
            entry = inner.y;
        } else if inner.x > entry {
            exit = min(exit, inner.x);
        }
    }
    let ground = cloud_sphere_span(eye, d, CLOUD_PLANET_RADIUS);
    if ground.x >= 0. && ground.x <= ground.y {
        exit = min(exit, ground.x);
    } else if ground.x < 0. && ground.y > 0. && d.y < 0. {
        return air;
    }
    let trace_limit = max(1500., cfg.z*5. + cfg.w*3.);
    exit = min(exit, trace_limit);
    if exit <= entry { return air; }
    let wind = select(vec2<f32>(7.63,4.77), scene.cloud_motion.xy, authored) * scene.cloud_motion.z;
    let path = exit-entry;
    // Keep neighboring rays on a continuous sampling pattern. Changing
    // the sample count with path length produces visible contour bands.
    let fx_tier = u32(scene.display.w) & 7u;
    let steps = select(select(select(14u, 8u, camera.view_settings.w >= 1.5),
        6u + fx_tier * 2u, fx_tier != 0u), 24u, fx_tier == 5u);
    let step_length = path/f32(steps);
    let threshold = mix(0.80,0.36,cfg.x);
    let toward_sun = select(normalize(vec3<f32>(0.58,0.72,-0.37)), scene.sun.xyz, scene.sun.w > 0.5);
    let day = select(1., sky_daylight(), scene.atmosphere.w > 0.);
    let sunward = pow(max(dot(d,toward_sun),0.), 4.);
    let bottom = mix(vec3<f32>(0.36,0.22,0.34), vec3<f32>(0.49,0.57,0.69), day);
    let top = mix(vec3<f32>(1.03,0.50,0.32), vec3<f32>(1.09,1.05,0.98), day);
    var direct = sky_sun_energy();
    let authored_sun = scene.sun.w > 0.5;
    let twilight = smoothstep(-0.17, 0.04, toward_sun.y);
    var sky_fill = mix(vec3<f32>(0.061,0.095,0.17), vec3<f32>(0.19,0.23,0.32), twilight)
        + vec3<f32>(0.27,0.29,0.30) * day;
    if panorama {
        // Match the probe's hemispherical diffuse light before marching.
        sky_fill = hdri.controls.z * environment_sh(vec3<f32>(0.,1.,0.), hdri.diffuse_sh);
        if !authored_sun { direct = vec3<f32>(0.); }
    }
    // Bounded forward lobe: water droplets brighten most near the light.
    let phase_cos = clamp(dot(d, toward_sun), -1., 1.);
    let forward_lobe = 0.72 / pow(1.30 - 1.10 * phase_cos, 1.5);
    let phase_gain = mix(0.82, 1.26, clamp(forward_lobe * 0.25, 0., 1.));
    // Prefilter the high frequency field as steps get wider. Distant
    // clouds still use the same volume rather than switching to a flat card.
    let detail_weight = 0.24*(1.-smoothstep(6.,26.,step_length));
    let fine_weight = 0.135*(1.-smoothstep(3.,14.,step_length));
    var light = vec3<f32>(0.);
    var transmittance = 1.;
    for (var i = 0u; i < steps; i += 1u) {
        let t = entry + (f32(i)+0.5)*step_length;
        let world = eye + d*t;
        let altitude = length(world+vec3<f32>(0.,CLOUD_PLANET_RADIUS,0.))-base_radius;
        let h = clamp(altitude/cfg.w, 0., 1.);
        let density = cloud_density(world, h, wind, threshold, detail_weight, fine_weight);
        if density <= 0. { continue; }
        let scatter = 1.-exp(-density*step_length*cfg.y*0.094);
        let shade = clamp(0.20+h*0.69+(0.48-density)*0.34+sunward*0.15,0.,1.);
        let distance_haze = smoothstep(trace_limit*0.12,trace_limit*0.92,t);
        // Trace a bounded segment toward the light, staying inside the shell.
        // Low/Medium keep the cheaper height-only lighting. Default/High/Epic
        // use one density tap; Cinematic resolves the light path with three.
        var direct_visibility = 1.;
        if (!panorama || authored_sun) && (fx_tier == 0u || fx_tier >= 3u) && toward_sun.y > -0.08 {
            let light_span = cloud_sphere_span(world, toward_sun, base_radius + cfg.w);
            let light_core = cloud_sphere_span(world, toward_sun, base_radius);
            var distance = clamp(light_span.y, 0., cfg.w);
            if light_core.x > 0. && light_core.x <= light_core.y {
                distance = min(distance, light_core.x);
            }
            let taps = select(1u, 3u, fx_tier == 5u);
            let stride = distance/f32(taps);
            var optical_depth = 0.;
            for (var j = 0u; j < taps; j += 1u) {
                let p = world + toward_sun * (f32(j)+0.5) * stride;
                let hp = (length(p + vec3<f32>(0., CLOUD_PLANET_RADIUS, 0.)) - base_radius)/cfg.w;
                optical_depth += cloud_density(p, hp, wind, threshold, 0.10, 0.) * stride;
            }
            // A small skylight/multiple-scattering floor keeps cloud bases
            // readable without turning the sun back on inside dense clouds.
            direct_visibility = mix(0.24, 1., exp(-optical_depth*cfg.y*0.049));
        }
        let shaded_color = shade * mix(0.58, 1., direct_visibility);
        let legacy_cloud = mix(bottom,top,shaded_color);
        // Separate neutral skylight from the directional sun contribution so
        // changing sun power or temperature does not recolor all shadow fill.
        let lit_cloud = sky_fill * (0.57 + 0.26*shade)
            + direct * (0.11 + 0.63*shade + 0.17*sunward) * direct_visibility * phase_gain;
        let flash_light = vec3<f32>(0.72, 0.82, 1.05) * scene.aerial.w * (0.38 + 0.34 * shade);
        let cloud_light = mix(select(legacy_cloud,lit_cloud,authored_sun || panorama) + flash_light,air,distance_haze);
        light += cloud_light*scatter*transmittance;
        transmittance *= 1.-scatter;
        if transmittance < 0.018 { break; }
    }
    return light + air*transmittance;
}

fn sky_impl(in: SkyVarying) -> vec4<f32> {
    let ray = normalize(in.ray);
    // Parallel rays differ in origin, not direction. The panorama remains
    // infinitely distant, but clouds and local light cones have parallax.
    let eye = camera.eye.xyz + in.ray_offset;
    let scatter = spotlight_fog(eye, ray, 1e20) + sun_fog(eye, ray, 1e20);
    if scene.fog_lighting.y > 0.5 {
        let clear = select(vec3<f32>(0.017, 0.023, 0.034), vec3<f32>(0.0), scene.fog_lighting.y > 1.5);
        return vec4<f32>(clear + exposed(scatter).xyz, 1.0);
    }
    let flash_glow = vec3<f32>(0.33, 0.42, 0.65) * scene.aerial.w * (0.5 + 0.5 * max(ray.y, 0.));
    return exposed(sky_radiance(eye, ray) + flash_glow + scatter);
}

// Intersect material and raster coverage. The 4x opaque pass and all
// three transmitting passes use this same mask, without running lighting,
// shadows or the background blur four times.
struct MaskedBeauty {
    @location(0) color: vec4f,
    @builtin(sample_mask) coverage: u32,
};

fn msaa_base(uv: vec2f) -> MaskedBeauty {
    if material.flags.x <= 0. {
        return MaskedBeauty(textureSample(base_map, base_sampler, uv) * material.base, 15u);
    }
    // Conventional 4x rotated grid, in framebuffer pixel units. Use the
    // original pixel footprint for all four lookups to keep mip selection.
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let a = (dx + 3. * dy) * 0.125;
    let b = (3. * dx - dy) * 0.125;
    let offsets = array<vec2f, 4>(-a, b, -b, a);
    var bits = 0u;
    var sum = vec3f(0.);
    for (var i = 0u; i < 4u; i++) {
        let texel = textureSampleGrad(base_map, base_sampler, uv + offsets[i], dx, dy) * material.base;
        if texel.a >= material.flags.x {
            bits |= 1u << i;
            sum += texel.rgb;
        }
    }
    if bits == 0u { discard; }
    // Never mix in the RGB of a rejected sample. Coverage, not alpha
    // blending, now determines which depth and color samples get written.
    return MaskedBeauty(vec4f(sum / f32(countOneBits(bits)), 1.), bits);
}

@fragment
fn msaa_glass_filter(in: Projected) -> MaskedBeauty {
    let base = msaa_base(in.uv_base);
    return MaskedBeauty(glass_tint_base(in, base.color), base.coverage);
}

@fragment
fn msaa_textured(in: Projected, @builtin(front_facing) facing: bool,
                 @builtin(sample_mask) raster: u32) -> MaskedBeauty {
    if SAMPLE_GLINTS && VIEW_GLINT_FOOTPRINT {
        let ray = surface_view(in.world);
        glint_view_dx = dpdx(ray);
        glint_view_dy = dpdy(ray);
    }
    let base = msaa_base(in.uv_base);
    if SAMPLE_GLINTS { glint_mask = raster & base.coverage & 15u; }
    return MaskedBeauty(shade_textured(in, facing, base.color), base.coverage);
}

@fragment
fn msaa_textured_unlit(in: Projected) -> MaskedBeauty {
    let base = msaa_base(in.uv_base);
    let color = material_output(select_color(base.color.rgb * in.color, in.selection), base.color.a);
    return MaskedBeauty(color, base.coverage);
}

// Beauty entry points preserve the ordinary single-target render path.
@fragment
fn mesh(in:Projected,@builtin(front_facing) facing:bool)->@location(0) vec4f {
    return mesh_impl(in,facing);
}
@fragment
fn mesh_textured(in:Projected,@builtin(front_facing) facing:bool)->@location(0) vec4f {
    return mesh_textured_impl(in,facing);
}
@fragment
fn sky_fs(in:SkyVarying)->@location(0) vec4f {return sky_impl(in);}

struct ShadowBeauty {
    @location(0) color:vec4f,
    @location(1) visibility:vec4f,
};
@fragment
fn taa_glass_filter(in: Projected) -> ShadowBeauty {
    return ShadowBeauty(glass_tint(in), vec4f(1.));
}
@fragment
fn taa_shadow_mesh(in:Projected,@builtin(front_facing) facing:bool)->ShadowBeauty {
    taa_light_visibility=vec4f(1.);
    let color=mesh_impl(in,facing);
    return ShadowBeauty(color,taa_light_visibility);
}
@fragment
fn taa_shadow_textured(in:Projected,@builtin(front_facing) facing:bool)->ShadowBeauty {
    taa_light_visibility=vec4f(1.);
    let color=mesh_textured_impl(in,facing);
    return ShadowBeauty(color,taa_light_visibility);
}
@fragment
fn taa_shadow_sky(in:SkyVarying)->ShadowBeauty {
    return ShadowBeauty(sky_impl(in),vec4f(1.));
}
