"""Generate the original Rust3D skeletal FBX import fixture; requires Blender 5.3."""
import sys
import bpy
from pathlib import Path

bpy.ops.wm.read_factory_settings(use_empty=True)
out = Path(sys.argv[sys.argv.index("--") + 1])
scene = bpy.context.scene
scene.render.fps = 24
scene.frame_start, scene.frame_end = 1, 25

armature = bpy.data.armatures.new("Fixture bones")
rig = bpy.data.objects.new("Offset fixture rig", armature)
scene.collection.objects.link(rig)
rig.location = (0.25, -0.15, 0.1)
bpy.context.view_layer.objects.active = rig
rig.select_set(True)
bpy.ops.object.mode_set(mode="EDIT")
hips = armature.edit_bones.new("Hips")
hips.head, hips.tail = (0, 0, 0), (0, 0, 1)
spine = armature.edit_bones.new("Spine")
spine.head, spine.tail = (0, 0, 1), (0, 0, 2)
spine.parent = hips
spine.use_connect = True
bpy.ops.object.mode_set(mode="OBJECT")

mesh = bpy.data.meshes.new("Weighted rectangle")
mesh.from_pydata([(-.2,0,0),(.2,0,0),(-.2,0,1),(.2,0,1),(-.2,0,2),(.2,0,2)],
                 [], [(0,1,3,2),(2,3,5,4)])
mesh.update()
panel = bpy.data.objects.new("Weighted panel", mesh)
scene.collection.objects.link(panel)
panel.location = rig.location
a = panel.vertex_groups.new(name="Hips")
b = panel.vertex_groups.new(name="Spine")
for group, ids, weight in [(a,[0,1],1.),(a,[2,3],.75),(b,[2,3],.25),(b,[4,5],1.)]:
    group.add(ids, weight, "REPLACE")
modifier = panel.modifiers.new("Skin", "ARMATURE")
modifier.object = rig

hips = rig.pose.bones["Hips"]
spine = rig.pose.bones["Spine"]
spine.rotation_mode = "XYZ"
for frame, shift, rotation in [(1,0.,0.),(13,.3,.55),(25,.6,1.1)]:
    hips.location.x = shift
    spine.rotation_euler.z = rotation
    hips.keyframe_insert("location", frame=frame)
    spine.keyframe_insert("rotation_euler", frame=frame)
rig.animation_data.action.name = "Step and bend"
scene.frame_set(1)
panel.select_set(True)
bpy.ops.export_scene.fbx(filepath=str(out), use_selection=True, add_leaf_bones=False,
                         bake_anim_use_nla_strips=False, bake_anim_use_all_actions=True,
                         bake_anim_simplify_factor=0, axis_forward="-Z", axis_up="Y")
panel.select_set(False)
bpy.ops.export_scene.fbx(filepath=str(out.with_name("skeleton-only-animated.fbx")),
                         use_selection=True, add_leaf_bones=False,
                         bake_anim_use_nla_strips=False, bake_anim_use_all_actions=True,
                         bake_anim_simplify_factor=0, axis_forward="-Z", axis_up="Y")