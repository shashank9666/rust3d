"""Generate original position-only FBX morph fixtures with Blender 5.3."""
import sys
from pathlib import Path
import bpy

bpy.ops.wm.read_factory_settings(use_empty=True)
out = Path(sys.argv[sys.argv.index("--") + 1])
scene = bpy.context.scene
scene.render.fps = 24
scene.frame_start, scene.frame_end = 1, 25

mesh = bpy.data.meshes.new("Morph fixture panel")
mesh.from_pydata([(-.25,0,0),(.25,0,0),(-.25,0,1),(.25,0,1)], [], [(0,1,3,2)])
mesh.update()
panel = bpy.data.objects.new("Morph panel", mesh)
scene.collection.objects.link(panel)
panel.select_set(True)
bpy.context.view_layer.objects.active = panel
panel.shape_key_add(name="Basis")
bend = panel.shape_key_add(name="Upper Sweep")
bend.data[2].co.x += .35
bend.data[3].co.x += .35
spread = panel.shape_key_add(name="Lower Spread")
spread.data[0].co.x -= .3
spread.data[1].co.x += .3
for frame, a, b in [(1,.25,0.),(13,.65,.35),(25,1.,.5)]:
    bend.value = a
    spread.value = b
    bend.keyframe_insert("value", frame=frame)
    spread.keyframe_insert("value", frame=frame)
scene.frame_set(1)
def export(path):
    bpy.ops.export_scene.fbx(filepath=str(path), use_selection=True, add_leaf_bones=False,
                            bake_anim_use_nla_strips=False, bake_anim_use_all_actions=False,
                            bake_anim_simplify_factor=0, axis_forward="-Z", axis_up="Y")
export(out)

armature = bpy.data.armatures.new("Morph test bone")
rig = bpy.data.objects.new("Translated rig", armature)
scene.collection.objects.link(rig)
rig.select_set(True)
bpy.context.view_layer.objects.active = rig
bpy.ops.object.mode_set(mode="EDIT")
joint = armature.edit_bones.new("Hips")
joint.head, joint.tail = (0,0,0), (0,0,1)
bpy.ops.object.mode_set(mode="OBJECT")
group = panel.vertex_groups.new(name="Hips")
group.add(list(range(len(mesh.vertices))), 1., "REPLACE")
modifier = panel.modifiers.new("Linear skin", "ARMATURE")
modifier.object = rig
hip = rig.pose.bones["Hips"]
hip.rotation_mode = "XYZ"
for frame, travel, angle in [(1,0.,0.),(13,.1,.25),(25,.2,.5)]:
    hip.location.x = travel
    hip.rotation_euler.z = angle
    hip.keyframe_insert("location", frame=frame)
    hip.keyframe_insert("rotation_euler", frame=frame)
scene.frame_set(1)
export(out.with_name("skinned-morph-animated-panel.fbx"))