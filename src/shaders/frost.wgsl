// Filter the opaque background before any sorted transparency. In particular,
// never spread highlights from the glass itself, or sample the history buffer.
@group(2) @binding(0) var behind: texture_2d<f32>;
@group(2) @binding(1) var opaque_z: texture_depth_2d;
@group(2) @binding(2) var<uniform> film_gate: vec4f;

// This pass does not shade terrain. Reuse its unused local position
// interpolator to carry actor scale without expanding the vertex layout.
@vertex
fn vs_glass_background(in: Inputs, @location(8) base: vec2f, @location(9) mr: vec2f,
    @location(12) ao_transmission: vec4f) -> Projected {
    var out = project(in, 0u, 0u);
    out.uv_base = base;
    out.uv_mr = mr;
    out.uv_ao_transmission = ao_transmission;
    out.local = vec3f(length(in.model_x.xyz), length(in.model_y.xyz), length(in.model_z.xyz));
    return out;
}

fn frost(in: Projected) -> vec4f {
    return frost_base(in, textureSample(base_map, base_sampler, in.uv_base).a * material.base.a);
}

fn frost_base(in: Projected, alpha: f32) -> vec4f {
    let mr = textureSample(mr_map, mr_sampler, in.uv_mr);
    let rough = clamp(material.params.y * mr.g, 0., 1.);
    let metal = clamp(material.params.x * mr.b, 0., 1.);
    let c = coverage(alpha);
    let t = c * glass_through(in, metal, transmission_at(in));
    let thick = material.volume.w > 0.;
    let n = in.normal / max(length(in.normal), 1e-7);
    var diameter = 1e5;
    if thick {
        // A material-wide path length can greatly exceed a small curved
        // object's diameter. On a sphere dP = R*dN, including perspective.
        // Estimate the local radius from both axes before any discard.
        // Flat panes have constant normals and keep their authored depth.
        let px = dpdx(in.world);
        let py = dpdy(in.world);
        let nx = dpdx(n);
        let ny = dpdy(n);
        let dn2 = dot(nx,nx) + dot(ny,ny);
        if dn2 > 1e-12 {
            diameter = 2. * sqrt((dot(px,px) + dot(py,py)) / dn2);
        }
    }
    if (material.flags.x >= 0. && alpha < material.flags.x) || t <= 0. || (!thick && rough <= 0.12) {
        discard;
    }
    let p = vec2i(in.position.xy);
    let lo = vec2i(ceil(film_gate.xy - 0.5));
    let hi = vec2i(ceil(film_gate.xy + film_gate.zw - 0.5));
    var shift = vec2f(0.);
    var absorption = vec3f(1.);
    if thick {
        let eye_ray = in.world - camera.eye.xyz;
        let ray = select(eye_ray / max(length(eye_ray), 1e-7),
            camera.ray_forward.xyz, camera.view_settings.x > 0.5);
        // Apply once on entry. Back walls still contribute surface lighting.
        if dot(n, ray) >= 0. { discard; }
        let inside = refract(ray, n, 1. / 1.5);
        let chord = diameter * max(0., -dot(n, inside));
        let distance_m = min(material.volume.w * length(inside * in.local), min(chord, 1e5));
        absorption = exp(-material.volume.rgb * distance_m);
        let clip = camera.view_projection * vec4f(in.world, 1.);
        let exit_clip = clip + camera.view_projection * vec4f(inside * distance_m, 0.);
        if clip.w > 1e-6 && exit_clip.w > 1e-6 {
            let ndc = exit_clip.xy / exit_clip.w - clip.xy / clip.w;
            let pixels = ndc * film_gate.zw * vec2f(0.5, -0.5);
            let limit = min(48., 0.08 * min(film_gate.z, film_gate.w));
            shift = pixels * min(1., limit / max(length(pixels), 1e-5));
        }
    }

    // Smooth glass uses four bilinear taps. A continuous Gaussian reuses
    // the existing rough-glass budget. Neither reads past the camera gate
    // or a nearer opaque object; unsupported samples fall back to straight through.
    let spread = smoothstep(0.12, 1., rough);
    let sigma = 0.32 + spread * clamp(film_gate.w / 420., 1.1, 1.9);
    let falloff = -0.7213475 / (sigma * sigma);
    let blur = smoothstep(0.12, 0.32, rough);
    let clear = thick && rough <= 0.12;
    let start = select(-3, 0, clear);
    let end = select(3, 1, clear);
    let origin = p + vec2i(select(round(shift), floor(shift), clear));
    var sum = vec3f(0.);
    var count = 0.;
    for (var y = start; y <= end; y++) {
        for (var x = start; x <= end; x++) {
            let q = origin + vec2i(x, y);
            if any(q < lo) || any(q >= hi) { continue; }
            if textureLoad(opaque_z, q, 0) < in.position.z { continue; }
            let d = vec2f(q - p) - shift;
            let tent = max(vec2f(1.) - abs(d), vec2f(0.));
            var weight = tent.x * tent.y;
            if !clear {
                let gaussian = exp2(dot(d, d) * falloff);
                weight = select(gaussian, mix(weight, gaussian, blur), thick);
            }
            sum += weight * textureLoad(behind, q, 0).rgb;
            count += weight;
        }
    }
    if count <= 1e-7 {
        if !thick || textureLoad(opaque_z, p, 0) < in.position.z { discard; }
        sum = textureLoad(behind, p, 0).rgb;
        count = 1.;
    }
    // The tint and surface layers apply 1-c+t later. Preserve uncovered light.
    let opacity = select(blur, 1., thick) * t / max(1. - c + t, 1e-7);
    return vec4f((sum / count) * absorption, opacity);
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
