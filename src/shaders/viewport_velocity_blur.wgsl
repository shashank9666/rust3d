// Screen-space shutter approximation. No color/history buffer from another frame.
struct ViewMotion {
    current: mat4x4<f32>,
    world_from_current: mat4x4<f32>,
    shutter_open: mat4x4<f32>,
    shutter_close: mat4x4<f32>,
    gate: vec4<f32>,
    depth: vec4<f32>, // near, far, orthographic, elapsed fraction of shutter
};

@group(0) @binding(0) var<uniform> view: ViewMotion;
@group(1) @binding(0) var scene_depth: texture_depth_2d;
@group(1) @binding(1) var hdr: texture_2d<f32>;
@group(1) @binding(2) var vectors: texture_2d<f32>;
@group(1) @binding(3) var tiles: texture_2d<f32>;

const TILE_EDGE: i32 = 16;
const MAX_SWEEP: f32 = 16.0;

@vertex
fn fullscreen(@builtin(vertex_index) id: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((id << 1u) & 2u) * 2.0 - 1.0, f32(id & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn in_gate(p: vec2<i32>) -> bool {
    return all(p >= vec2<i32>(view.gate.xy)) && all(p < vec2<i32>(view.gate.xy + view.gate.zw));
}

fn sweep(a: vec4<f32>, b: vec4<f32>, id: f32) -> vec4<f32> {
    // Never smear projected points through the near plane or infinity.
    if !(a.w > 0.00001 && b.w > 0.00001 && a.z >= 0.0 && b.z >= 0.0) {
        return vec4<f32>(0.0, 0.0, id, 0.0);
    }
    let na = a.xy / a.w;
    let nb = b.xy / b.w;
    if !(all(abs(na) < vec2<f32>(4.0)) && all(abs(nb) < vec2<f32>(4.0))) {
        return vec4<f32>(0.0, 0.0, id, 0.0);
    }
    var d = (nb - na) * view.gate.zw * vec2<f32>(0.5, -0.5);
    d *= min(1.0, MAX_SWEEP / max(length(d), 0.0001));
    return vec4<f32>(d, id, 0.0);
}

@fragment
fn camera_velocity(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pixel.xy);
    if !in_gate(p) {
        return vec4<f32>(0.0);
    }
    let depth = textureLoad(scene_depth, p, 0);
    if depth >= 1.0 {
        // Sky, clear pixels and letterbox have no trusted surface motion.
        return vec4<f32>(0.0);
    }
    let uv = (pixel.xy - view.gate.xy) / view.gate.zw;
    let ndc = uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let world = view.world_from_current * vec4<f32>(ndc, depth, 1.0);
    return sweep(view.shutter_open * world, view.shutter_close * world, 0.0);
}

struct RigidInput {
    @location(0) position: vec3<f32>,
    @location(1) current_x: vec4<f32>,
    @location(2) current_y: vec4<f32>,
    @location(3) current_z: vec4<f32>,
    @location(4) current_w: vec4<f32>,
    @location(5) open_x: vec4<f32>,
    @location(6) open_y: vec4<f32>,
    @location(7) open_z: vec4<f32>,
    @location(8) open_w: vec4<f32>,
    @location(9) close_x: vec4<f32>,
    @location(10) close_y: vec4<f32>,
    @location(11) close_z: vec4<f32>,
    @location(12) close_w: vec4<f32>,
};

struct RigidProjected {
    @builtin(position) position: vec4<f32>,
    @location(0) opened: vec4<f32>,
    @location(1) closed: vec4<f32>,
    @location(2) @interpolate(flat) id: u32,
};

// Depth-equal replay must match viewport.wgsl, including rounding.
fn stable_clip(clip: vec4<f32>, interval: vec2<f32>) -> vec4<f32> {
    let n = interval.x;
    let f = interval.y;
    if n <= 0.0 || f <= n { return clip; }
    let w = clip.w;
    var z = w + (w - f) * (n / (f - n));
    if w < 2.0 * n { z = (w - n) * (f / (f - n)); }
    return vec4<f32>(clip.xy, z, w);
}

@vertex
fn rigid(in: RigidInput, @builtin(instance_index) id: u32) -> RigidProjected {
    let p = vec4<f32>(in.position, 1.0);
    let current = mat4x4<f32>(in.current_x, in.current_y, in.current_z, in.current_w);
    let opened = mat4x4<f32>(in.open_x, in.open_y, in.open_z, in.open_w);
    let closed = mat4x4<f32>(in.close_x, in.close_y, in.close_z, in.close_w);
    var clip = view.current * (current * p);
    if view.depth.z < 0.5 { clip = stable_clip(clip, view.depth.xy); }
    return RigidProjected(
        clip,
        view.shutter_open * (opened * p),
        view.shutter_close * (closed * p),
        id + 1u
    );
}

@fragment
fn rigid_velocity(in: RigidProjected) -> @location(0) vec4<f32> {
    return sweep(in.opened, in.closed, f32(in.id));
}

@fragment
fn tile_max(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let start = vec2<i32>(pixel.xy) * TILE_EDGE;
    let end = min(start + vec2<i32>(TILE_EDGE), vec2<i32>(textureDimensions(vectors, 0)));
    var best = vec2<f32>(0.0);
    var best_squared = 0.0;
    for (var y = start.y; y < end.y; y += 1) {
        for (var x = start.x; x < end.x; x += 1) {
            let v = textureLoad(vectors, vec2<i32>(x, y), 0).xy;
            let n = dot(v, v);
            if n > best_squared {
                best_squared = n;
                best = v;
            }
        }
    }
    return vec4<f32>(best, 0.0, 0.0);
}

fn view_depth(p: vec2<i32>) -> f32 {
    let z = textureLoad(scene_depth, p, 0);
    let n = view.depth.x;
    let f = view.depth.y;
    if view.depth.z > 0.5 {
        return mix(n, f, z);
    }
    return n / max(1.0 - z * (1.0 - n / f), n / f);
}

fn reaches(offset: vec2<f32>, v: vec2<f32>, elapsed: f32) -> bool {
    let n = dot(v, v);
    if n < 0.36 {
        return false;
    }
    let u = dot(offset, v) / n;
    let padded = 0.75 / sqrt(n);
    return u >= -elapsed - padded && u <= 1.0 - elapsed + padded
        && distance(offset, v * u) <= 1.15;
}

@fragment
fn gather(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pixel.xy);
    let base = textureLoad(hdr, p, 0);
    if !in_gate(p) {
        return base;
    }
    let center = textureLoad(vectors, p, 0);
    var axis = center.xy;
    var speed = dot(axis, axis);
    // A static/background receiver can receive a nearby foreground sweep.
    // Movers prefer their own axis rather than the fastest adjacent vehicle.
    if center.z == 0.0 {
        let tile = p / vec2<i32>(TILE_EDGE);
        let limit = vec2<i32>(textureDimensions(tiles, 0)) - 1;
        for (var y = -1; y <= 1; y += 1) {
            for (var x = -1; x <= 1; x += 1) {
                let q = clamp(tile + vec2<i32>(x, y), vec2<i32>(0), limit);
                let candidate = textureLoad(tiles, q, 0).xy;
                let n = dot(candidate, candidate);
                if n > speed {
                    speed = n;
                    axis = candidate;
                }
            }
        }
    }
    if speed < 0.36 {
        return base;
    }
    let z = view_depth(p);
    let elapsed = view.depth.w;
    let tolerance = max(0.02, z * 0.018);
    var rgb = 2.0 * base.rgb;
    for (var tap = 0; tap < 8; tap += 1) {
        let phase = (f32(tap) + 0.5) / 8.0;
        let q = p + vec2<i32>(round(axis * (elapsed - phase)));
        var sample = base.rgb;
        if in_gate(q) {
            let source = textureLoad(vectors, q, 0);
            let source_z = view_depth(q);
            let same_surface = source.z == center.z && abs(source_z - z) <= tolerance;
            let foreground = center.z == 0.0 && source_z < z - tolerance;
            // Reject surfaces behind the receiver entirely, and require a ray
            // from the sample's own motion to reach this receiver. Nothing is
            // reconstructed from hidden color or from a previous frame.
            if (same_surface || foreground) && reaches(vec2<f32>(p - q), source.xy, elapsed) {
                sample = textureLoad(hdr, q, 0).rgb;
            }
        }
        rgb += sample;
    }
    return vec4<f32>(rgb / 10.0, base.a);
}
