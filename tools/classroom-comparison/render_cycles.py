import bpy, json, math, os, time
from mathutils import Vector, Matrix
from pathlib import Path
root=Path(os.environ.get('CLASSROOM_WORKDIR','.')).resolve()
data=json.loads(Path(os.getenv('CYCLES_MATCH', root/'match.json')).read_text())
asset=Path(os.getenv('CYCLES_ASSET', root/'classroom-shared.glb')).resolve()
linear=os.getenv('CYCLES_LINEAR') == '1'
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=str(asset))
raw_reference = os.getenv("CYCLES_RAW_REFERENCE") == "1"
if raw_reference:
    # Rust3D imports meshes, not the GLB's punctual light actors.
    for ob in list(bpy.data.objects):
        if ob.type == 'LIGHT':
            bpy.data.objects.remove(ob, do_unlink=True)
    if os.getenv('CYCLES_EMISSION_OFF') == '1':
        for mat in bpy.data.materials:
            if not mat.use_nodes:
                continue
            for node in mat.node_tree.nodes:
                if node.type == 'BSDF_PRINCIPLED':
                    strength = node.inputs['Emission Strength']
                    if strength.is_linked:
                        raise ValueError('Expected scalar emissive strength')
                    strength.default_value = 0.
s=bpy.context.scene
s.render.engine='CYCLES'
s.cycles.device='CPU'
s.cycles.samples=int(os.getenv("CYCLES_SPP","12"))
if raw_reference:
    s.cycles.use_denoising = False
    s.cycles.use_adaptive_sampling = False
else:
    s.cycles.use_denoising=True
    s.cycles.denoiser="OPENIMAGEDENOISE"
    s.cycles.denoising_input_passes="RGB_ALBEDO_NORMAL"
s.render.use_persistent_data=True
s.cycles.max_bounces=5
s.cycles.diffuse_bounces=int(os.getenv("CYCLES_DIFFUSE_BOUNCES", "3"))
s.cycles.glossy_bounces=3
s.cycles.transmission_bounces=2
s.cycles.volume_bounces=0
s.cycles.seed=0
s.cycles.use_animated_seed=False
s.render.resolution_x=data['width']; s.render.resolution_y=data['height']
s.render.resolution_percentage=100
s.render.fps=data['fps']; s.render.image_settings.file_format='PNG'
s.render.image_settings.color_mode='RGB'; s.render.image_settings.color_depth='8'
if linear:
    s.render.image_settings.file_format='OPEN_EXR'
    s.render.image_settings.color_depth='32'
s.render.use_motion_blur=False
s.render.threads_mode='FIXED'; s.render.threads=int(os.getenv('CYCLES_THREADS','4'))
s.view_settings.view_transform='Standard'
s.view_settings.look='None'
s.view_settings.exposure=0
s.view_settings.gamma=1
s.world=bpy.data.worlds.new('Matched neutral ambient')
s.world.use_nodes=True
background=s.world.node_tree.nodes.get('Background')
background.inputs[0].default_value=(*data.get('world_rgb', [1., 1., 1.]),1)
background.inputs[1].default_value=data['world_strength']
L=data['light']
light=bpy.data.lights.new('Matched warm spotlight','SPOT'); light.energy=L['watts'];light.color=L['color']
light.shadow_soft_size=L['radius_m'];light.spot_size=math.radians(2*L['cone_deg'])
outer_cos=math.cos(math.radians(L['cone_deg']))
inner=L.get('spot_inner_cone_deg')
inner_cos=math.cos(math.radians(inner)) if inner is not None else outer_cos + 0.24*(1.-outer_cos)
light.spot_blend=L.get('cycles_spot_blend', (inner_cos-outer_cos)/(1.-outer_cos))
def z_up(v):
    return [v[0],-v[2],v[1]]
def blender_vectors(item, fields):
    return item['blender'] if 'blender' in item else {k:z_up(item[k]) for k in fields}
ob=bpy.data.objects.new('Matched warm spotlight',light);s.collection.objects.link(ob)
light_pose=blender_vectors(L, ['position','target'])
ob.location=light_pose['position'];ob.rotation_euler=(Vector(light_pose['target'])-ob.location).to_track_quat('-Z','Y').to_euler()
ca=bpy.data.cameras.new('Matched camera'); cm=bpy.data.objects.new('Matched camera',ca);s.collection.objects.link(cm);s.camera=cm
ca.sensor_fit='HORIZONTAL';ca.sensor_width=36.
ca.clip_start=data['near_clip'];ca.clip_end=data['far_clip']
out=root/os.getenv("CYCLES_OUTPUT","cycles-oidn")
out.mkdir(parents=True,exist_ok=True)
for i,item in enumerate(data["frames"]):
    frame=out/f'{i:04}.exr' if linear else out/f'{i:04}.png'
    raw=frame.with_suffix('.rgb32f')
    if os.getenv("CYCLES_FRAMES") and i not in [int(n) for n in os.getenv("CYCLES_FRAMES").split(",")]: continue
    if frame.exists() and (not linear or raw.exists()):continue
    b=blender_vectors(item, ['eye','target','up'])
    cm.location=b['eye']
    fwd=(Vector(b['target'])-cm.location).normalized()
    right=fwd.cross(Vector(b['up'])).normalized()
    up=right.cross(fwd).normalized()
    cm.rotation_euler=Matrix((right,up,-fwd)).transposed().to_euler()
    ca.lens=ca.sensor_width * data['height']/data['width']/(2*math.tan(math.radians(item['fov_y_deg'])/2))
    s.render.filepath=str(frame.resolve())
    bpy.ops.render.render(write_still=True)
    if linear:
        # Blender orders image rows from the bottom, Rust3D captures from the top.
        import numpy as np
        im=bpy.data.images.load(str(frame.resolve()), check_existing=False)
        w,h=im.size
        pixels=np.empty(w*h*4, dtype='<f4')
        im.pixels.foreach_get(pixels)
        pixels.reshape(h,w,4)[::-1,:,:3].tofile(raw)
        bpy.data.images.remove(im)
    print('REFERENCE_READY', i, time.monotonic(), flush=True)
    if os.getenv('PREVIEW_ONLY'):break
