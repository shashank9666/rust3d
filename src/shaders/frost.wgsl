// Filter the opaque background before any sorted transparency. In particular,
// never spread highlights from the glass itself, or sample the history buffer.
@group(2) @binding(0) var behind: texture_2d<f32>;
@group(2) @binding(1) var opaque_z: texture_depth_2d;
@group(2) @binding(2) var<uniform> film_gate: vec4f;

fn frost(in: Projected) -> vec4f {
    return frost_base(in, textureSample(base_map, base_sampler, in.uv_base).a * material.base.a);
}

fn frost_base(in: Projected, alpha: f32) -> vec4f {
    let mr = textureSample(mr_map, mr_sampler, in.uv_mr);
    let rough = clamp(material.params.y * mr.g, 0., 1.);
    let metal = clamp(material.params.x * mr.b, 0., 1.);
    let c = coverage(alpha);
    let t = c * glass_through(in, metal, transmission_at(in));
    if (material.flags.x >= 0. && alpha < material.flags.x) || t <= 0. || rough <= 0.12 {
        discard;
    }
    let p = vec2i(in.position.xy);
    // Smoothly widen a small Gaussian. Integer locations and a fixed grid
    // avoid animated noise and quantized radius changes on moving surfaces.
    let spread = smoothstep(0.12, 1., rough);
    let sigma = 0.32 + spread * clamp(film_gate.w / 420., 1.1, 1.9);
    let falloff = -0.7213475 / (sigma * sigma);
    let lo = vec2i(ceil(film_gate.xy - 0.5));
    let hi = vec2i(ceil(film_gate.xy + film_gate.zw - 0.5));
    var sum = vec3f(0.);
    var count = 0.;
    for (var y = -3; y <= 3; y++) {
        for (var x = -3; x <= 3; x++) {
            let q = p + vec2i(x, y);
            if any(q < lo) || any(q >= hi) { continue; }
            // Reject opaque foreground (including the nearest MSAA sample).
            if textureLoad(opaque_z, q, 0) < in.position.z { continue; }
            let weight = exp2(f32(x*x + y*y) * falloff);
            sum += weight * textureLoad(behind, q, 0).rgb;
            count += weight;
        }
    }
    if count <= 0. { discard; }
    // Sorted tint + surface blending will subsequently multiply by 1-c+t.
    // Blur only the transmitted fraction, never uncovered background.
    return vec4f(sum / count, smoothstep(0.12, 0.32, rough) * t / max(1. - c + t, 1e-7));
}

@fragment
fn msaa_glass_frost(in: Projected) -> MaskedBeauty {
    let base = msaa_base(in.uv_base);
    return MaskedBeauty(frost_base(in, base.color.a), base.coverage);
}

@fragment
fn glass_frost(in: Projected) -> @location(0) vec4f { return frost(in); }
@fragment
fn taa_glass_frost(in: Projected) -> ShadowBeauty { return ShadowBeauty(frost(in), vec4f(1.)); }
