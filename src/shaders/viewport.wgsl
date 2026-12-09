struct Camera {
    view_projection: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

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
};

@vertex
fn vs(in: Inputs) -> Projected {
    var out: Projected;
    out.position = camera.view_projection *
        mat4x4<f32>(in.model_x, in.model_y, in.model_z, in.model_w) *
        vec4<f32>(in.position, 1.0);
    // Cofactors transform normals correctly under rotation and non-uniform scale.
    let x = in.model_x.xyz;
    let y = in.model_y.xyz;
    let z = in.model_z.xyz;
    let cofactors = mat3x3<f32>(cross(y, z), cross(z, x), cross(x, y));
    out.normal = cofactors * in.normal * select(-1.0, 1.0, dot(x, cross(y, z)) >= 0.0);
    out.color = in.color;
    out.selection = in.selection.x;
    return out;
}

@fragment
fn mesh(in: Projected, @builtin(front_facing) facing: bool) -> @location(0) vec4<f32> {
    let magnitude = max(length(in.normal), 0.0001);
    let n = (in.normal / magnitude) * select(-1.0, 1.0, facing);
    let key = max(dot(n, normalize(vec3<f32>(0.50, 0.90, 0.65))), 0.0);
    let fill = max(dot(n, normalize(vec3<f32>(-0.7, 0.45, -0.5))), 0.0);
    let base = mix(in.color, vec3<f32>(0.18, 0.55, 1.0), in.selection * 0.28);
    return vec4<f32>(base * (0.26 + key * 0.70 + fill * 0.18), 1.0);
}

@fragment
fn mesh_unlit(in: Projected) -> @location(0) vec4<f32> {
    let base = mix(in.color, vec3<f32>(0.18, 0.55, 1.0), in.selection * 0.28);
    return vec4<f32>(base, 1.0);
}

@fragment
fn grid(in: Projected) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
