"""Make the original Rust3D perspective camera fixture with Blender 5.3."""
import bpy
from pathlib import Path
import sys

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = 24
scene.render.resolution_x, scene.render.resolution_y = 1920, 1080
scene.frame_start, scene.frame_end = 1, 25
parent = bpy.data.objects.new("Camera Offset", None)
scene.collection.objects.link(parent)
parent.location = (0.5, -0.3, 0.4)
parent.rotation_euler.z = 0.2
camera = bpy.data.objects.new("Panel Camera", bpy.data.cameras.new("Panel Camera Lens"))
scene.collection.objects.link(camera)
camera.parent = parent
camera.data.sensor_fit = "HORIZONTAL"
camera.data.sensor_width = 36
camera.data.sensor_height = 24
camera.data.clip_start, camera.data.clip_end = 0.15, 245
scene.camera = camera
if "--orthographic" in sys.argv or "--ortho-zoom" in sys.argv:
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = 6.4

for frame, location, rotation, focal in [
    (1, (1.2, -3.5, 1.1), (1.35, 0.2, 0.12), 35),
    (13, (1.6, -3.1, 1.3), (1.30, 0.32, 0.24), 45),
    (25, (2.4, -2.4, 1.6), (1.23, 0.45, 0.35), 62),
]:
    camera.location = location
    camera.rotation_euler = rotation
    camera.data.lens = focal
    camera.keyframe_insert("location", frame=frame)
    camera.keyframe_insert("rotation_euler", frame=frame)
    camera.data.keyframe_insert("lens", frame=frame)

multiple_takes = "--takes" in sys.argv
if multiple_takes:
    data = camera.animation_data
    first = data.action
    first.name = "Wide Move"
    data.action = None
    camera.data.animation_data_clear()
    camera.data.lens = 40
    for frame, x in [(1, -1.0), (13, -2.0), (25, -3.0)]:
        camera.location = (x, -5.0, 1.8)
        camera.rotation_euler = (1.3, -0.1, 0.06)
        camera.keyframe_insert("location", frame=frame)
        camera.keyframe_insert("rotation_euler", frame=frame)
    second = data.action
    second.name = "Reverse Move"
    data.action = None
    track = data.nla_tracks.new()
    for name, frame, action in [("Wide Move", 1, first), ("Reverse Move", 31, second)]:
        track.strips.new(name, frame, action).name = name
    scene.frame_end = 55

objects = [parent, camera]
if "--multiple" in sys.argv:
    close = bpy.data.objects.new("Close Camera", camera.data.copy())
    scene.collection.objects.link(close)
    close.data.animation_data_clear()
    close.rotation_euler = (1.4, -0.25, -0.1)
    for frame, x, focal in [(1, -3.0, 52), (13, -2.0, 70), (25, -1.0, 85)]:
        close.location = (x, -4.0, 1.8)
        close.data.lens = focal
        close.keyframe_insert("location", frame=frame)
        close.data.keyframe_insert("lens", frame=frame)
    still = bpy.data.objects.new("Static Camera", camera.data.copy())
    still.data.animation_data_clear()
    still.data.lens = 28
    still.location = (0.0, -7.0, 3.0)
    still.rotation_euler = (1.1, 0.0, 0.0)
    scene.collection.objects.link(still)
    objects += [close, still]

scene.frame_set(1)
for obj in objects:
    obj.select_set(True)
bpy.context.view_layer.objects.active = camera
path = Path(sys.argv[sys.argv.index("--") + 1])
bpy.ops.export_scene.fbx(filepath=str(path), use_selection=True, object_types={'EMPTY','CAMERA'},
                         bake_anim_use_all_actions=False, bake_anim_use_nla_strips=multiple_takes,
                         bake_anim_simplify_factor=0., axis_forward="-Z", axis_up="Y")
if "--ortho-zoom" in sys.argv:
    # Blender bakes camera focal length but not OrthoZoom in its FBX exporter.
    # Rebind the generated scalar curve for this regression fixture only.
    from io_scene_fbx import parse_fbx, encode_bin

    root, version = parse_fbx.parse(str(path))
    child = lambda node, name: next(value for value in node.elems if value.id == name)
    objects = child(root, b"Objects").elems
    links = child(root, b"Connections").elems
    binding = next(link for link in links if link.props[-1] == b"FocalLength")
    node_id = binding.props[1]
    binding.props[3] = b"OrthoZoom"
    curve_id = next(link.props[1] for link in links if link.props[2] == node_id)
    curve = next(obj for obj in objects if obj.props[0] == curve_id)
    values = child(curve, b"KeyValueFloat").props[0]
    for i, value in enumerate(values):
        values[i] = 13.4 - value * 0.2  # Widths in metres: 6.4, 4.4, 1.0.

    methods = {
        "B": "bool", "C": "char", "Z": "int8", "Y": "int16", "I": "int32",
        "L": "int64", "F": "float32", "D": "float64", "R": "bytes", "S": "string",
        "i": "int32_array", "l": "int64_array", "f": "float32_array",
        "d": "float64_array", "b": "bool_array", "c": "byte_array",
    }

    def encode(node):
        elem = encode_bin.FBXElem(node.id)
        for typ, val in zip(node.props_type.decode("ascii"), node.props):
            getattr(elem, "add_" + methods[typ])(val)
        elem.elems.extend(map(encode, node.elems))
        return elem

    with encode_bin.FBXElem.enable_multithreading_cm():
        encoded = encode(root)
    encode_bin.write(str(path), encoded, version)

for frame in [1,13,25]:
    scene.frame_set(frame)
    def rust3d(v): return (v.x, v.z, -v.y)
    basis = camera.matrix_world.to_3x3()
    from mathutils import Vector
    print(frame, rust3d(camera.matrix_world.translation), rust3d(basis @ Vector((0,0,-1))), camera.data.lens)