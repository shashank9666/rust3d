@group(0) @binding(0) var mask: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(position.xy);
    if textureLoad(mask, p, 0).r > 0.5 { discard; }
    let dims = vec2<i32>(textureDimensions(mask));
    var edge = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            if x * x + y * y <= 5 {
                let q = clamp(p + vec2<i32>(x,y), vec2<i32>(0), dims - vec2<i32>(1));
                edge = max(edge, textureLoad(mask, q, 0).r);
            }
        }
    }
    if edge < 0.5 { discard; }
    return vec4<f32>(1.0, 0.23, 0.018, 0.95);
}
