// Stable compaction: one workgroup per section (up to 64 x 32 instances).
// The instance stream is rebound at each output offset, so firstInstance
// stays zero even without INDIRECT_FIRST_INSTANCE.
struct CameraCull {
    vp: mat4x4f,
    distance_plane: vec4f,
};
struct Job {
    mesh_min: vec4f,
    mesh_max: vec4f,
    section_min: vec4f,
    section_max: vec4f,
    rows: vec4u, // input base, output base, count, test section
    vertices: vec4u, // first, count, reserved, reserved
};
struct Row { model: mat4x4f, selection: vec4f };
@group(0) @binding(0) var<uniform> camera: CameraCull;
@group(0) @binding(1) var<storage,read> jobs: array<Job>;
@group(0) @binding(2) var<storage,read> source: array<Row>;
@group(0) @binding(3) var<storage,read_write> compacted: array<Row>;
@group(0) @binding(4) var<storage,read_write> commands: array<vec4u>;

fn front(p: vec4f, lo: vec3f, hi: vec3f) -> bool {
    let corner = select(lo, hi, p.xyz >= vec3f(0.));
    let tolerance = 1e-5 * max(1., dot(abs(p.xyz), abs(corner)) + abs(p.w));
    return dot(p.xyz, corner) + p.w >= -tolerance;
}

fn visible(m: mat4x4f, lo: vec3f, hi: vec3f) -> bool {
    // m is the transpose of local-to-clip. WebGPU depth is in [0,w].
    return front(m[3] + m[0], lo, hi) && front(m[3] - m[0], lo, hi)
        && front(m[3] + m[1], lo, hi) && front(m[3] - m[1], lo, hi)
        && front(m[2], lo, hi) && front(m[3] - m[2], lo, hi);
}

var<workgroup> offsets: array<u32,64>;
@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) lane: u32) {
    let job = jobs[group.x];
    let width = (job.rows.z + 63u) / 64u;
    let first = lane * width;
    var mask = 0u;
    for (var k = 0u; k < width && first + k < job.rows.z; k++) {
        let model = source[job.rows.x + first + k].model;
        let local = transpose(camera.vp * model);
        if visible(local, job.mesh_min.xyz, job.mesh_max.xyz)
            && front(transpose(model) * camera.distance_plane, job.mesh_min.xyz, job.mesh_max.xyz)
            && (job.rows.w == 0u || visible(local, job.section_min.xyz, job.section_max.xyz)) {
            mask |= 1u << k;
        }
    }
    offsets[lane] = countOneBits(mask);
    workgroupBarrier();
    if lane == 0u {
        var total = 0u;
        for (var i = 0u; i < 64u; i++) {
            let count = offsets[i];
            offsets[i] = total;
            total += count;
        }
        commands[group.x] = vec4u(job.vertices.y, total, job.vertices.x, 0u);
    }
    workgroupBarrier();
    var dest = job.rows.y + offsets[lane];
    while mask != 0u {
        let bit = firstTrailingBit(mask);
        compacted[dest] = source[job.rows.x + first + bit];
        dest++;
        mask &= mask - 1u;
    }
}
