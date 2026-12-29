import bpy, json, math, os, struct
from collections import Counter
from pathlib import Path
from mathutils import Vector
BASE=Path(os.environ.get('CLASSROOM_WORKDIR', '.')).resolve()
BASE.mkdir(parents=True, exist_ok=True)
MATCH=BASE/'match.json'
FINAL=BASE/'classroom-shared.glb'
RAW=BASE/'classroom-export-intermediate.glb'
source=bpy.context.scene
cam=source.camera
eye=cam.matrix_world.translation.copy()
q=cam.matrix_world.to_quaternion().normalized()
forward=q @ Vector((0,0,-1))
right=q @ Vector((1,0,0))
up=q @ Vector((0,1,0))
WIDTH, HEIGHT, FPS, N = 480,270,16,48
fov=2*math.degrees(math.atan((cam.data.sensor_width * HEIGHT/WIDTH)/(2*cam.data.lens)))
def rust(v):return [v[0], v[2], -v[1]]
def body(e):
    target=e+forward*6
    return dict(eye=rust(e), target=rust(target), up=rust(up), fov_y_deg=fov,
                blender=dict(eye=list(e),target=list(target),up=list(up)))
p=(2.35,-1.15,2.85)
t=(-0.50,1.55,0.55)
c=(1,.91,.80)
data=dict(width=WIDTH,height=HEIGHT,fps=FPS,near_clip=.05,far_clip=55.,
          frames=[dict(body(eye+right*(-.34+.68*i/(N-1))), time_s=i/FPS) for i in range(N)],
          light=dict(position=rust(p),target=rust(t),color=c,cone_deg=56.,radius_m=.10,watts=850.,cycles_spot_blend=.45,
                     blender=dict(position=p,target=t)),
          world_strength=.16,world_rgb=[.75,.75,.75],
          cycles_settings=dict(view_transform='Standard',exposure_ev=0,gamma=1,max_bounces=5,
                               diffuse_bounces=3,glossy_bounces=3,transmission_bounces=2,
                               samples_per_pixel=12,animated_seed=False,
                               denoiser='OpenImageDenoise CPU (RGB + albedo + normals)'),
          camera_lens_shift=[0,0], motion_blur=False,
          source={"url":"https://download.blender.org/demo/test/classroom.zip","name":"Classroom","author":"Christophe Seux",
                  "license":"CC0; Blender demo page","geometry":"Evaluated original render-visible static geometry including linked furniture instances and curves; old scene lights, camera, and synthetic daylight portal excluded.","materials":"Legacy color/texture inputs translated to portable Principled glTF; source procedural blends, transparency, and original compositing unavailable; both engines consume this same GLB."})
MATCH.write_text(json.dumps(data,indent=2)+'\n')
print("MATCH READY",flush=True)
snap=bpy.context.window.scene
scratch=bpy.data.collections.new("Shared classroom")
# Leave the new collection unlinked while extracting dependency-graph data.
dg=bpy.context.evaluated_depsgraph_get(); meshes={}
items=[]
for inst in dg.object_instances:
    ob=inst.object
    if ob.type not in {'MESH','CURVE','SURFACE'} or ob.hide_render or not inst.show_self: continue
    mats=[m.material for m in ob.material_slots if m.material]
    if mats and all('portal' in m.name.lower() for m in mats): continue
    mat=inst.matrix_world.copy()
    key=ob.original
    if key not in meshes:
        try:
            mesh=bpy.data.meshes.new_from_object(ob,preserve_all_data_layers=True,depsgraph=dg)
        except RuntimeError:
            continue
        if len(mesh.polygons)==0: continue
        meshes[key]=mesh
    items.append((key,mat))
print("GEOMETRY",len(items),len(meshes),flush=True)
# Translate legacy materials once. Source texture images are loaded from the
# supplied source archive; never invent a replacement texture.
material_map={}
def pick_image(sock,depth=0):
    if not sock or not sock.is_linked or depth >= 9: return None
    n=sock.links[0].from_node
    if n.type=='TEX_IMAGE' and n.image and n.image.source=='FILE':return n.image
    if n.type in ['BSDF_GLOSSY','BUMP','MATH','TEX_NOISE','TEX_COORD','ATTRIBUTE','NORMAL_MAP','NEW_GEOMETRY']:return None
    for inp in sorted((i for i in n.inputs if i.enabled),key=lambda s:(s.name in ('Fac','Factor','Hue','Normal'),s.name)):
        got=pick_image(inp,depth+1)
        if got:return got
def convert(m):
    if m is None:return None
    if m in material_map:return material_map[m]
    out=bpy.data.materials.new(m.name+' | shared PBR');material_map[m]=out;out.use_nodes=True
    dst=out.node_tree
    b=next(n for n in dst.nodes if n.type=='BSDF_PRINCIPLED')
    nodes=list(m.node_tree.nodes) if m.node_tree else []
    diff=next((n for n in nodes if n.type=='BSDF_DIFFUSE'),None)
    gloss=next((n for n in nodes if n.type=='BSDF_GLOSSY'),None)
    principled=next((n for n in nodes if n.type=='BSDF_PRINCIPLED'),None)
    diffuse=(diff or principled or gloss)
    sock=next((s for s in (diffuse.inputs if diffuse else []) if s.name in ('Color','Base Color')),None)
    value=tuple(sock.default_value) if sock else tuple(m.diffuse_color)
    if max(value[:3])<.03 and not sock: value=(.17,.17,.17,1)
    b.inputs['Base Color'].default_value=(*value[:3],1.)
    im=pick_image(sock)
    # Legacy layered colors sometimes had a procedural path with an image only
    # on a bump/attenuation branch. Reuse the registered source albedo where clear.
    if not im:
        im=next((n.image for n in nodes if n.type=='TEX_IMAGE' and n.image and n.image.source=='FILE'
                 and not any(s in n.image.name.lower() for s in ('_ao','blur','bump','normal','check','glass'))),None)
    if im:
        ab=bpy.path.abspath(im.filepath,library=im.library)
        if os.path.isfile(ab):
            x=dst.nodes.new('ShaderNodeTexImage')
            x.image=bpy.data.images.load(ab,check_existing=True)
            dst.links.new(x.outputs['Color'],b.inputs['Base Color'])
    rough=(gloss or principled or diff)
    r=rough.inputs.get('Roughness') if rough else None
    b.inputs['Roughness'].default_value=min(.87,max(.15,float(r.default_value))) if r else .7
    label=m.name.lower()
    if not principled and any(k in label for k in ('baremetal','chrome','aluminium','aluminum','galvanized')):
        b.inputs['Metallic'].default_value=.63
    elif principled:
        b.inputs['Metallic'].default_value=principled.inputs['Metallic'].default_value
    if 'frostedglass' in label:
        b.inputs['Base Color'].default_value=(.66,.65,.60,1)
        b.inputs['Roughness'].default_value=.5
    return out

for mesh in meshes.values():
    for i,m in enumerate(list(mesh.materials)):
        converted=convert(m)
        if converted:mesh.materials[i]=converted

export_scene=bpy.data.scenes.new("Official Classroom portable comparison")
bpy.context.window.scene=export_scene
export_scene.collection.children.link(scratch)
for key,mat in items:
    ob=bpy.data.objects.new(key.name,meshes[key]);scratch.objects.link(ob);ob.matrix_world=mat
if bpy.context.view_layer:
    bpy.context.view_layer.update()
triangles=sum(sum(max(0,len(p.vertices)-2) for p in meshes[key].polygons) for key,_ in items)
print("COUNTS",triangles,len(items),len(material_map),flush=True)
data['triangles_realized']=triangles
data['material_total']=len(material_map)
data['materials_with_color_maps']=sum(any(n.type=='TEX_IMAGE' for n in m.node_tree.nodes) for m in material_map.values())
MATCH.write_text(json.dumps(data,indent=2)+'\n')
bpy.ops.export_scene.gltf(filepath=str(RAW),export_format='GLB',export_cameras=False,
                         export_lights=False, export_animations=False,export_yup=True,export_image_format='AUTO')
with RAW.open('rb') as f:
    n=struct.unpack('<I',f.read(20)[12:16])[0]
    j=json.loads(f.read(n)); rest=f.read()
scene=j['scenes'][j['scene']]
nodes=j['nodes']
def walk(i):
    yield i
    for c in nodes[i].get('children',[]):yield from walk(c)
ids=sorted({i for r in scene['nodes'] for i in walk(r)})
remap={i:n for n,i in enumerate(ids)}
scene['nodes']=[remap[r] for r in scene['nodes']]
j['nodes']=[nodes[i] for i in ids]
for node in j['nodes']:
    if 'children' in node:node['children']=[remap[c] for c in node['children']]
j['scenes']=[scene];j['scene']=0
for k in ['animations','skins','cameras']:
    j.pop(k,None)
# Keep GLB BIN payload byte for byte so all remaining indices reference the
# same original geometry/material data. Unused resource indices are harmless.
b=json.dumps(j,separators=(',',':')).encode()
b+=b' '*((-len(b))%4)
with FINAL.open('wb') as f:
    f.write(struct.pack('<4sIII4s',b'glTF',2,20+len(b)+len(rest),len(b),b'JSON'));f.write(b);f.write(rest)
RAW.unlink()
print("GLB FINAL", FINAL, len(ids), "nodes",flush=True)
