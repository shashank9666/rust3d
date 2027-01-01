// Same DisplayValues uniform as the display pass. Restrict sampling to
// pixel centres inside the picture gate, including on a cropped sensor.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: array<vec4f, 17>;
@group(0) @binding(2) var<storage, read_write> measured: vec2f;
var<workgroup> sums: array<f32, 128>;

@compute @workgroup_size(128)
fn meter(@builtin(local_invocation_index) lane: u32) {
    let gate = params[2];
    let size = vec2i(textureDimensions(picture));
    let lo = clamp(vec2i(ceil(gate.xy - 0.5)), vec2i(0), size - 1);
    let hi = clamp(vec2i(ceil(gate.xy + gate.zw - 0.5)), lo + 1, size);
    let extent = vec2u(hi - lo);
    let grid = min(extent, vec2u(64u));
    let count = grid.x * grid.y;
    var sum = 0.;
    for (var i = lane; i < count; i += 128u) {
        let cell = vec2u(i % grid.x, i / grid.x);
        // Fixed, stratified offsets avoid locking to periodic detail and
        // introduce no random flicker across repeated frames or cuts.
        let jitter = (vec2f(vec2u((i * 37u + i / 64u * 17u) % 64u,
                            (i * 23u + i / 64u * 43u) % 64u)) + 0.5) / 64.;
        let xy = lo + vec2i((vec2f(cell) + jitter) * vec2f(extent) / vec2f(grid));
        let sample = textureLoad(picture, min(xy, hi - 1), 0);
        // Partial stationary TAA resolves have not accumulated unit weight.
        let weight = select(1., max(sample.a, 0.00001), params[0].w > 0.);
        let rgb = clamp(sample.rgb / weight, vec3f(0.), vec3f(64.));
        sum += log2(1. + 100. * dot(rgb, vec3f(0.2126, 0.7152, 0.0722)));
    }
    sums[lane] = sum;
    workgroupBarrier();
    for (var step = 64u; step > 0u; step >>= 1u) {
        if lane < step { sums[lane] += sums[lane + step]; }
        workgroupBarrier();
    }
    if lane == 0u {
        let luma = max((exp2(sums[0] / f32(count)) - 1.) / 100., 0.0001);
        measured = vec2f(clamp(log2(0.18 / luma), params[14].z, params[14].w));
    }
}
