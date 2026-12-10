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
};
struct SceneEffects {
    control: vec4<f32>,
    sky_ambient: vec4<f32>,
    fog: vec4<f32>,
    atmosphere: vec4<f32>,
    lights: array<PreviewLight, 8>,
};
@group(0) @binding(1) var<uniform> scene: SceneEffects;
struct BakedShadow { world_to_atlas: mat4x4<f32>, params: vec4<f32> };
@group(0) @binding(2) var<uniform> shadow: BakedShadow;
@group(0) @binding(3) var shadow_map: texture_2d<f32>;


struct Material {
    base: vec4<f32>, params: vec4<f32>, flags: vec4<f32>,
};
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_map: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
@group(1) @binding(3) var mr_map: texture_2d<f32>;
@group(1) @binding(4) var mr_sampler: sampler;
@group(1) @binding(5) var normal_map: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;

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
};

fn project(in: Inputs) -> Projected {
    var out: Projected;
    let world =
        mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w) *
        vec4<f32>(in.position, 1.0);
    out.position = camera.view_projection * world;
    out.world = world.xyz; out.local = in.position; out.surface = in.selection.y;
    // Cofactors transform normals correctly under rotation and non-uniform scale.
    let x = in.model_x.xyz;
    let y = in.model_y.xyz;
    let z = in.model_z.xyz;
    let cofactors = mat3x3<f32>(cross(y, z), cross(z, x), cross(x, y));
    out.normal = cofactors * in.normal * select(-1.0, 1.0, dot(x, cross(y, z)) >= 0.0);
    out.color = in.color;
    out.selection = in.selection.x;
    out.sun_visibility = clamp(2.0 * length(in.normal) - 1.0, 0.0, 1.0);
    return out;
}

@vertex
fn vs(in: Inputs) -> Projected {
    return project(in);
}

@vertex
fn vs_textured(in: Inputs, @location(8) base: vec2<f32>, @location(9) mr: vec2<f32>,
    @location(10) normal_uv: vec2<f32>) -> Projected {
    var out = project(in);
    out.uv_base = base;
    out.uv_mr = mr;
    out.uv_normal = normal_uv;
    return out;
}

fn exposed(color: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(color * camera.view_settings.z, 1.0);
}

fn select_color(base: vec3<f32>, amount: f32) -> vec3<f32> {
    return mix(base, vec3<f32>(0.18, 0.55, 1.0), amount * 0.20);
}

struct LightSample { toward: vec3<f32>, radiance: vec3<f32> };

fn sample_light(light: PreviewLight, world: vec3<f32>) -> LightSample {
    let kind = light.position_kind.w;
    let forward = light.direction_range.xyz;
    let radiance = light.color_power.rgb * light.color_power.w;
    if kind == 1.0 { return LightSample(-forward, radiance); }

    let to_light = light.position_kind.xyz - world;
    let distance_squared = dot(to_light, to_light);
    let toward = to_light / sqrt(max(distance_squared, 0.00000001));
    let range = light.direction_range.w;
    let ratio_squared = distance_squared / (range * range);
    let window = max(1.0 - ratio_squared, 0.0);
    var attenuation = window * window / (1.0 + 0.10 * distance_squared);
    let face = dot(-toward, forward);
    if kind == 3.0 {
        let outer = light.shape.x;
        attenuation *= smoothstep(outer, mix(outer, 1.0, 0.24), face);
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

fn authored_light(normal: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    var total = vec3<f32>(0.035) + scene.sky_ambient.rgb * (0.55 + 0.45 * max(normal.y, 0.0));
    for (var i = 0u; i < u32(scene.control.x); i += 1u) {
        let light = sample_light(scene.lights[i], world);
        let cosine = max(dot(normal, light.toward), 0.0);
        var visibility = 1.0;
        if cosine > 0.0 && u32(shadow.params.x) == i + 1u {
            visibility = baked_visibility(world, normal);
        }
        total += light.radiance * cosine * visibility;
    }
    return total;
}

fn authored_fog(color: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    if scene.fog.w <= 0.0 { return color; }
    let eye_y = camera.eye.y;
    let fog_y = scene.control.z;
    let falloff = scene.control.w;
    let a = exp(-max(eye_y - fog_y, 0.0) * falloff);
    let b = exp(-max(world.y - fog_y, 0.0) * falloff);
    let mid = exp(-max(0.5 * (eye_y + world.y) - fog_y, 0.0) * falloff);
    let optical_depth = distance(camera.eye.xyz, world) * scene.fog.w * (a + b + 4.0 * mid) / 6.0;
    return mix(scene.fog.rgb, color, exp(-optical_depth));
}

@fragment
fn mesh_textured_unlit(in: Projected) -> @location(0) vec4<f32> {
    let color = textureSample(base_map, base_sampler, in.uv_base) * material.base;
    if material.flags.x >= 0.0 && color.a < material.flags.x { discard; }
    return exposed(select_color(color.rgb * in.color, in.selection));
}

fn mapped_normal(in: Projected, n: vec3<f32>) -> vec3<f32> {
    // Build the local tangent frame from world-space and UV derivatives, so
    // normal maps work on static files without authored tangents.
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    let ux = dpdx(in.uv_normal);
    let uy = dpdy(in.uv_normal);
    let tex = textureSample(normal_map, normal_sampler, in.uv_normal).xyz * 2.0 - 1.0;
    let value = vec3<f32>(tex.xy * material.params.z, tex.z);
    let determinant = ux.x * uy.y - ux.y * uy.x;
    if material.params.w < 0.5 || abs(determinant) < 1e-10 { return n; }
    let inv = 1.0 / determinant;
    let tangent = (dx * uy.y - dy * ux.y) * inv;
    let v_dir = (dy * ux.x - dx * uy.x) * inv;
    let along = tangent - n * dot(n, tangent);
    if dot(along, along) < 1e-10 || dot(value, value) < 1e-10 { return n; }
    let t = normalize(along);
    let cross_nt = cross(n, t);
    let b = cross_nt * select(-1.0, 1.0, dot(cross_nt, v_dir) >= 0.0);
    return normalize(mat3x3<f32>(t, b, n) * value);
}

@fragment
fn mesh_textured(in: Projected, @builtin(front_facing) facing: bool) -> @location(0) vec4<f32> {
    let rgba = textureSample(base_map, base_sampler, in.uv_base) * material.base;
    let mr = textureSample(mr_map, mr_sampler, in.uv_mr);
    let geometry_normal = in.normal / max(length(in.normal), 1e-6) * select(-1.0, 1.0, facing);
    let n = mapped_normal(in, geometry_normal);
    if material.flags.x >= 0.0 && rgba.a < material.flags.x { discard; }
    let base = rgba.rgb * in.color;
    if material.flags.y > 0.5 { return exposed(authored_fog(select_color(base, in.selection), in.world)); }
    let metal = clamp(material.params.x * mr.b, 0.0, 1.0);
    let rough = clamp(material.params.y * mr.g, 0.07, 1.0);
    if scene.control.y > 0.5 {
        let l = authored_light(n, in.world);
        let view_dir = normalize(camera.eye.xyz - in.world);
        let fresnel = pow(1.0 - max(dot(n, view_dir), 0.0), 5.0);
        let diffuse = base * (1.0 - metal * 0.60);
        let gloss = mix(vec3<f32>(0.03), base, metal) * (1.0 - rough) * (0.10 + 0.34 * fresnel);
        let shaded = (diffuse + gloss) * l;
        return exposed(authored_fog(select_color(shaded, in.selection), in.world));
    }
    let v = normalize(camera.eye.xyz - in.world);
    let l = normalize(vec3<f32>(0.50, 0.90, 0.65));
    let h = normalize(v + l);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 1e-4);
    let nh = max(dot(n, h), 0.0);
    let vh = max(dot(v, h), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let den = nh * nh * (a2 - 1.0) + 1.0;
    let distribution = a2 / (3.14159 * den * den);
    let k = (rough + 1.0) * (rough + 1.0) * 0.125;
    let vis = (nl / (nl * (1.0 - k) + k)) * (nv / (nv * (1.0 - k) + k));
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let diffuse = (vec3<f32>(1.0) - fresnel) * (1.0 - metal) * base / 3.14159;
    let specular = fresnel * distribution * vis / max(4.0 * nl * nv, 1e-4);
    let ambient = base * mix(0.36, 0.20, metal);
    let shaded = ambient + (diffuse + specular) * nl * 1.55;
    return exposed(authored_fog(select_color(shaded, in.selection), in.world));
}

// Antiderivative of a unit checker wave, integrated over a pixel footprint.
// This converges to the mean at distance instead of flickering at the skyline.
fn tri(x: vec2<f32>) -> vec2<f32> { return 1.0 - abs(fract(x * 0.5) * 2.0 - 1.0); }
fn check(p: vec2<f32>) -> f32 {
    let w = clamp(fwidth(p), vec2<f32>(0.0001), vec2<f32>(100.0));
    let wave = (tri(p+w*0.5)-tri(p-w*0.5))/w;
    return wave.x*wave.y;
}
fn land_base(in:Projected) -> vec3<f32> {
    if in.surface > 1.5 {
        // Align tile space with the slab perimeter (the prototype is yawed).
        let p = vec2<f32>(0.991562*in.local.x-0.129634*in.local.z,
                           0.129634*in.local.x+0.991562*in.local.z) / 2.8;
        let delta = vec2<f32>(0.5)-abs(fract(p)-0.5);
        let aa = max(fwidth(p)*0.65,vec2<f32>(0.0004));
        let fill = smoothstep(vec2<f32>(0.004)-aa,vec2<f32>(0.004)+aa,delta);
        let tone = 0.98 + 0.018*check(p);
        return mix(vec3<f32>(0.16,0.14,0.14),in.color*tone,fill.x*fill.y);
    }
    return in.color * (0.92+0.064*check(in.local.xz/0.30));
}
@fragment
fn mesh(in: Projected, @builtin(front_facing) facing: bool) -> @location(0) vec4<f32> {
    let magnitude = max(length(in.normal), 0.0001);
    let n = (in.normal / magnitude) * select(-1.0, 1.0, facing);
    if scene.control.y > 0.5 {
        let base = select_color(select(in.color, land_base(in), in.surface > 0.5), in.selection);
        let shaded = base * authored_light(n, in.world);
        return exposed(authored_fog(shaded, in.world));
    }
    if in.surface > 0.5 {
        let sun = normalize(vec3<f32>(0.90,0.305,-0.435));
        let visibility = select(in.sun_visibility, 1.0, in.surface > 1.5);
        let diffuse = max(dot(n,sun),0.0) * visibility;
        let hemi = mix(vec3<f32>(0.095,0.115,0.17),vec3<f32>(0.115,0.145,0.24),clamp(n.y,0.0,1.0));
        let base = land_base(in);
        let lit = base*(hemi+vec3<f32>(1.96,1.77,1.57)*diffuse);
        let haze = 0.23*(1.0-exp(-distance(in.world,camera.eye.xyz)*0.009));
        let color = mix(lit,vec3<f32>(0.59,0.65,0.69),haze);
        return exposed(authored_fog(mix(color,vec3<f32>(0.18,0.55,1.0),in.selection*0.28), in.world));
    }
    let key = max(dot(n, normalize(vec3<f32>(0.50, 0.90, 0.65))), 0.0);
    let fill = max(dot(n, normalize(vec3<f32>(-0.7, 0.45, -0.5))), 0.0);
    let base = mix(in.color, vec3<f32>(0.18, 0.55, 1.0), in.selection * 0.28);
    return exposed(authored_fog(base * (0.26 + key * 0.70 + fill * 0.18), in.world));
}

@fragment
fn mesh_unlit(in: Projected) -> @location(0) vec4<f32> {
    if in.surface > 0.5 {return exposed(mix(land_base(in),vec3<f32>(0.18,0.55,1.0),in.selection*0.28));}
    let base = mix(in.color, vec3<f32>(0.18, 0.55, 1.0), in.selection * 0.28);
    return exposed(base);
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
    let first_color = select(red, blue, axis_normal == 0u);
    let second_color = select(green, blue, axis_normal == 1u);
    let axis_color = select(first_color, second_color, z_axis > x_axis);
    let color = mix(grid_color, axis_color, axis);
    let distance = max(camera.ray_forward.w, 0.01);
    let perspective_fade = (1.0 - smoothstep(distance * 5.0, distance * 46.0, t))
        * smoothstep(0.002, 0.027, abs(along));
    let fade = select(perspective_fade, 1.0, orthographic);
    let world_clip = camera.view_projection * vec4<f32>(world, 1.0);
    let depth = world_clip.z / max(world_clip.w, 0.000001);
    let opacity = max(coverage, axis) * fade;
    if t <= 0.0 || depth <= 0.0 || depth >= 1.0 || opacity < 0.001 {
        discard;
    }
    return GridPixel(vec4<f32>(color, opacity), depth);
}
fn hash(p:vec2<f32>)->f32 {
    let q=fract(vec3<f32>(p.xyx)*vec3<f32>(0.1031,0.1030,0.0973));
    let v=q+dot(q,q.yzx+33.33);
    return fract((v.x+v.y)*v.z);
}
fn noise(p:vec2<f32>)->f32 {
    let i=floor(p);
    let f=fract(p);
    let u=f*f*(3.0-2.0*f);
    return mix(mix(hash(i),hash(i+vec2<f32>(1.0,0.0)),u.x),
               mix(hash(i+vec2<f32>(0.0,1.0)),hash(i+vec2<f32>(1.0,1.0)),u.x),u.y);
}
// Value field sampled on a curved shell; the third axis keeps nearby
// cumulus forms round when viewed from a shallow camera angle.
fn volume(p:vec3<f32>)->f32 {
    let l=floor(p.z);
    let f=fract(p.z);
    let offset=vec2<f32>(37.0,17.0);
    return mix(noise(p.xy+l*offset),noise(p.xy+(l+1.0)*offset),f*f*(3.0-2.0*f));
}
fn bank(p:vec3<f32>)->f32 {
    var q=p;
    var sum=0.0;
    var amp=0.52;
    for(var i=0;i<5;i=i+1) {
        sum+=amp*volume(q);
        q=q.yzx*2.06+vec3<f32>(17.27,9.13,21.02);
        amp*=0.49;
    }
    return sum;
}
@fragment
fn sky_fs(in:SkyVarying)->@location(0) vec4<f32> {
    let d=normalize(in.ray);
    // Modest curvature/perspective for distant cloud banks without horizon singularities.
    let h=clamp(d.y,0.0,1.0);
    let distance_scale = 1.0+1.3*exp(-h*9.0);
    let p = d*vec3<f32>(7.5,8.5,7.5)*distance_scale + camera.eye.xyz*0.0028 + vec3<f32>(12.13,4.7,3.81);
    let sky=mix(vec3<f32>(0.085,0.155,0.27),vec3<f32>(0.145,0.30,0.56),1.0-exp(-h*5.0));
    let f=bank(p);
    let density=smoothstep(0.416,0.565,f);
    let lit=clamp(0.55+2.9*(f-volume(p-vec3<f32>(0.16,0.21,0.08))*0.52-0.23),0.0,1.0);
    let cloud=mix(vec3<f32>(0.48,0.53,0.60),vec3<f32>(0.93,0.89,0.85),lit);
    let alpha=density*(0.06+0.91*smoothstep(-0.11,-0.022,d.y));
    let painted = mix(sky,cloud,alpha);
    let strength = scene.atmosphere.w;
    let atmosphere = scene.atmosphere.rgb * (0.5 + 0.8 * (1.0 - h));
    return exposed(mix(painted, atmosphere, strength / (1.0 + strength)));
}
