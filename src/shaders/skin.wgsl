// Linear-blend skinning for one posed mesh with sparse morph deltas.
// Mirrors the CPU path in Rig::skin_sample: morph deltas are added to the
// rest source first, then influences are blended. Vertices no span covers,
// or spans without an active influence, keep their rest position/normal/color.

struct Influence {
    joints: vec4<u32>,
    weights: vec4<f32>,
};

struct Joint {
    point: mat4x4<f32>,
    normal: mat4x4<f32>,
};

@group(0) @binding(0) var<storage, read> rest: array<f32>;
@group(0) @binding(1) var<storage, read> influences: array<Influence>;
@group(0) @binding(2) var<storage, read> palette: array<Joint>;
@group(0) @binding(3) var<storage, read_write> posed: array<f32>;
@group(0) @binding(4) var<uniform> morph_weights: array<vec4<f32>, 36>;
@group(0) @binding(5) var<storage, read> morph_ranges: array<vec2<u32>>;
@group(0) @binding(6) var<storage, read> morph_entries: array<vec2<u32>>;
@group(0) @binding(7) var<storage, read> morph_deltas: array<f32>;

// position.xyz, normal.xyz, color.rgb
const STRIDE: u32 = 9u;
const DELTA: u32 = 6u;
const LIMIT: f32 = 1e12;

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3<u32>) {
    let vertex = id.x;
    if (vertex * STRIDE >= arrayLength(&posed)) {
        return;
    }
    let base = vertex * STRIDE;
    for (var c = 0u; c < STRIDE; c += 1u) {
        posed[base + c] = rest[base + c];
    }
    var source = vec3<f32>(rest[base], rest[base + 1u], rest[base + 2u]);
    var source_normal = vec3<f32>(rest[base + 3u], rest[base + 4u], rest[base + 5u]);
    let morph_range = morph_ranges[vertex];
    for (var e = 0u; e < morph_range.y; e += 1u) {
        let morph_entry = morph_entries[morph_range.x + e];
        let morph_weight = morph_weights[morph_entry.x / 4u][morph_entry.x % 4u];
        if (morph_weight <= 0.0) {
            continue;
        }
        let delta_base = morph_entry.y * DELTA;
        source += vec3<f32>(
            morph_deltas[delta_base],
            morph_deltas[delta_base + 1u],
            morph_deltas[delta_base + 2u],
        ) * morph_weight;
        source_normal += vec3<f32>(
            morph_deltas[delta_base + 3u],
            morph_deltas[delta_base + 4u],
            morph_deltas[delta_base + 5u],
        ) * morph_weight;
    }
    let influence = influences[vertex];
    var position = vec3<f32>(0.0);
    var normal = vec3<f32>(0.0);
    var has_influence = false;
    for (var k = 0u; k < 4u; k += 1u) {
        let weight = influence.weights[k];
        if (weight <= 0.0) {
            continue;
        }
        let joint = palette[influence.joints[k]];
        position += (joint.point * vec4<f32>(source, 1.0)).xyz * weight;
        normal += (joint.normal * vec4<f32>(source_normal, 0.0)).xyz * weight;
        has_influence = true;
    }
    // Same guards as the CPU path: finite, bounded position first.
    if (has_influence && all(position == clamp(position, vec3<f32>(-LIMIT), vec3<f32>(LIMIT)))) {
        posed[base] = position.x;
        posed[base + 1u] = position.y;
        posed[base + 2u] = position.z;
        let length_sq = dot(normal, normal);
        if (length_sq > 0.0 && length_sq <= LIMIT * LIMIT) {
            let unit = normal / sqrt(length_sq);
            posed[base + 3u] = unit.x;
            posed[base + 4u] = unit.y;
            posed[base + 5u] = unit.z;
        }
    }
}
