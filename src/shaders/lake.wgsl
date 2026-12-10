
@group(1) @binding(11) var lake_depth: texture_depth_2d;

struct LakeVarying {
    @builtin(position) pixel: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) index: u32,
};

@vertex
fn lake_vs(@builtin(vertex_index) vid:u32,@builtin(instance_index) index:u32)->LakeVarying {
    let corners=array<vec2<f32>,6>(vec2(-1.,-1.),vec2(1.,-1.),vec2(-1.,1.),
        vec2(-1.,1.),vec2(1.,-1.),vec2(1.,1.));
    let lake=scene.lakes[index];
    let local=corners[vid]*lake.extents_axis.xy;
    let axis=lake.extents_axis.zw;
    let offset=axis*local.x+vec2<f32>(-axis.y,axis.x)*local.y;
    let world=lake.center_ripple.xyz+vec3<f32>(offset.x,0.,offset.y);
    return LakeVarying(camera.view_projection*vec4<f32>(world,1.),world,corners[vid],index);
}

fn water_linear_depth(depth:f32)->f32 {
    let near=scene.lake_frame.z;
    let far=scene.lake_frame.w;
    return select(near*far / max(far - depth*(far-near),0.000001),mix(near,far,depth),
        camera.view_settings.x > 0.5);
}

@fragment
fn lake_fs(in:LakeVarying)->@location(0) vec4<f32> {
    let lake=scene.lakes[in.index];
    let dims=vec2<i32>(textureDimensions(lake_depth));
    let terrain=textureLoad(lake_depth,clamp(vec2<i32>(in.pixel.xy),vec2<i32>(0),dims-1),0);
    if terrain <= in.pixel.z { discard; }
    // Approximate optical thickness from the opaque depth seen through the lake.
    let distance=max(0.,water_linear_depth(terrain)-water_linear_depth(in.pixel.z));
    let view=select(normalize(camera.eye.xyz-in.world),-camera.ray_forward.xyz,camera.view_settings.x>0.5);
    let thickness=distance * max(0.12,abs(view.y));
    let depth_mix=1.0-exp(-thickness/lake.shallow_clarity.w);
    let border=1.-max(abs(in.uv.x),abs(in.uv.y));
    let t=scene.lake_frame.y*lake.deep_speed.w;
    let xz=in.world.xz;
    let w0=sin(dot(xz,vec2<f32>(1.1,0.55))-t*1.7);
    let w1=sin(dot(xz,vec2<f32>(-1.92,1.05))-t*2.4);
    let w2=sin(dot(xz,vec2<f32>(0.65,-3.64))+t*3.05);
    let amplitude=lake.center_ripple.w*0.22;
    let n=normalize(vec3<f32>((0.60*w0-0.25*w1+0.15*w2)*amplitude,1.,
        (0.2*w0+0.48*w1-0.24*w2)*amplitude));
    let f=0.028+0.972*pow(1.-clamp(dot(view,n),0.,1.),5.);
    let reflected=reflect(-view,n);
    let sky=sky_air(vec3<f32>(reflected.x,max(0.0,reflected.y),reflected.z));
    var sun_direction=select(vec3<f32>(0.36,0.73,-0.58),scene.sun.xyz,scene.sun.w>0.);
    var sun_color=select(vec3<f32>(0.),vec3<f32>(1.45,1.26,1.04),legacy_sun());
    for(var i=0u;i<u32(scene.control.x);i+=1u) {
        let light=scene.lights[i];
        if abs(light.position_kind.w-1.)<0.1 && (scene.sun.w<0.5 || light.shape.w>0.5) {
            let sample=sample_light(light,in.world);
            sun_direction=sample.toward;
            sun_color=sample.radiance;
            break;
        }
    }
    let h=normalize(view+sun_direction+vec3<f32>(0.,0.00001,0.));
    let glint=pow(max(dot(n,h),0.),mix(210.,85.,lake.center_ripple.w)) *
        smoothstep(-0.03,0.09,sun_direction.y);
    let tint=mix(lake.shallow_clarity.xyz,lake.deep_speed.xyz,depth_mix);
    let color=mix(tint,sky,f*0.88)+sun_color*glint*0.72;
    let opacity=mix(0.17,0.96,max(depth_mix,f))*smoothstep(0.,0.018,border)*
        smoothstep(0.,0.06,distance);
    return vec4<f32>(exposed(color).rgb,opacity);
}
