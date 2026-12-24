"""Convert one baked, skinned FBX locally using Blender's background mode.

Usage: blender --background --factory-startup --disable-autoexec \
  --python-exit-code 1 --python tools/fbx_to_glb.py -- input.fbx output.glb
"""

import argparse
import json
import math
import os
from pathlib import Path
import struct
import sys
import tempfile

import bpy
import mathutils


FBX_SIGNATURE = b"Kaydara FBX Binary  \x00\x1a\x00"
TRANSFORMS = {"translation", "rotation", "scale"}
COMPRESSED_DATA = {
    "EXT_meshopt_compression",
    "KHR_meshopt_compression",
    "KHR_draco_mesh_compression",
    "EXT_texture_webp",
    "EXT_texture_avif",
    "KHR_texture_basisu",
}


def arguments(argv):
    parser = argparse.ArgumentParser(
        description="Export a baked, skinned binary FBX as an animated, self-contained GLB."
    )
    parser.add_argument("input", type=Path, help="Existing source .fbx")
    parser.add_argument("output", type=Path, help="New .glb in an existing directory")
    return parser.parse_args(argv[argv.index("--") + 1:] if "--" in argv else [])


def check_paths(source, dest):
    source = source.expanduser()
    dest = dest.expanduser()
    if source.suffix.lower() != ".fbx" or dest.suffix.lower() != ".glb":
        raise ValueError("Use an .fbx input and a new .glb output.")
    source = source.resolve(strict=True)
    if not source.is_file():
        raise ValueError(f"Input is not a file: {source}")
    with source.open("rb") as f:
        if f.read(len(FBX_SIGNATURE)) != FBX_SIGNATURE:
            raise ValueError("Input is not a binary FBX; re-export it as binary FBX with Bake Animation.")
    dest = dest.parent.resolve(strict=True) / dest.name
    if not dest.parent.is_dir():
        raise ValueError(f"Output directory does not exist: {dest.parent}")
    if os.path.lexists(dest):
        raise FileExistsError(f"Refusing to overwrite: {dest}")
    return source, dest


def inspect_glb(path):
    """Check that the staged file can represent embedded skin and timed body motion."""
    with path.open("rb") as f:
        header = f.read(20)
        if len(header) != 20:
            raise ValueError("The exporter produced a truncated GLB header.")
        magic, version, size, json_size, chunk_type = struct.unpack("<4sIII4s", header)
        if (magic, version, chunk_type) != (b"glTF", 2, b"JSON"):
            raise ValueError("The exporter did not produce a binary glTF 2.0 file.")
        if size != path.stat().st_size or json_size > size - 28:
            raise ValueError("The exporter produced inconsistent GLB chunk lengths.")
        data = json.loads(f.read(json_size))
        bin_header = f.read(8)
        if len(bin_header) != 8:
            raise ValueError("GLB has no embedded binary chunk.")
        bin_size, chunk_type = struct.unpack("<I4s", bin_header)
        if chunk_type != b"BIN\x00" or 28 + json_size + bin_size != size:
            raise ValueError("GLB binary chunk is invalid.")

    buffers = data.get("buffers", [])
    if (
        len(buffers) != 1
        or "uri" in buffers[0]
        or not 0 < buffers[0].get("byteLength", 0) <= bin_size
    ):
        raise ValueError("GLB geometry and animation are not fully embedded.")
    if COMPRESSED_DATA.intersection(data.get("extensionsUsed", [])):
        raise ValueError("Blender emitted an unsupported mesh or texture compression format.")
    images = data.get("images", [])
    if any(
        "uri" in img or "bufferView" not in img
        or img.get("mimeType") not in {"image/png", "image/jpeg"}
        for img in images
    ):
        raise ValueError("GLB image data must be embedded PNG or JPEG.")

    nodes = data.get("nodes", [])
    meshes = data.get("meshes", [])
    skins = data.get("skins", [])
    skinned = [
        node for node in nodes
        if "mesh" in node and "skin" in node and any(
            {"JOINTS_0", "WEIGHTS_0"}.issubset(prim["attributes"])
            for prim in meshes[node["mesh"]]["primitives"]
        )
    ]
    if not skins or not skinned:
        raise ValueError("No skinned mesh was exported; include the character mesh with the baked armature.")

    joints = {j for skin in skins for j in skin["joints"]}
    parents = {child: i for i, node in enumerate(nodes) for child in node.get("children", [])}
    body_nodes = set(joints)
    for joint in joints:
        while joint in parents and parents[joint] not in body_nodes:
            joint = parents[joint]
            body_nodes.add(joint)

    accessors = data["accessors"]
    clips = []
    for i, anim in enumerate(data.get("animations", [])):
        name = anim.get("name") or f"Animation {i + 1}"
        duration = 0.0
        samples = 0
        for ch in anim["channels"]:
            target = ch["target"]
            if target.get("node") not in body_nodes or target["path"] not in TRANSFORMS:
                continue
            sampler = anim["samplers"][ch["sampler"]]
            times = accessors[sampler["input"]]
            t0, = times["min"]
            t1, = times["max"]
            if times["count"] >= 2 and math.isfinite(t0) and math.isfinite(t1) and 0 <= t0 < t1:
                duration = max(duration, t1)
                samples = max(samples, times["count"])
        if samples:
            clips.append((name, duration, samples))
    if not clips:
        raise ValueError("No timed skeletal motion was exported; bake the action in the source application.")
    return len(joints), len(images), clips


def skeleton_action_names(armature):
    """Find action stacks Blender imported for this skeleton, including unused takes."""
    names = set()
    active = getattr(armature.animation_data, "action", None)
    for action in bpy.data.actions:
        for layer in action.layers:
            for strip in layer.strips:
                if strip.type != "KEYFRAME":
                    continue
                paths = [
                    curve.data_path for bag in strip.channelbags for curve in bag.fcurves
                ]
                if any(path.startswith('pose.bones["') for path in paths) or (
                    (action == active or action.name.startswith(f"{armature.name}|"))
                    and any(path in {
                        "location", "rotation_euler", "rotation_quaternion", "rotation_axis_angle", "scale"
                    } for path in paths)
                ):
                    names.add(action.name)
    return names


def make_motion_proxy(arm):
    # Retain the skeleton and takes, not the character geometry or textures.
    # Rust3D's skinned GLB importer needs a mesh bound to the joint hierarchy.
    for obj in list(bpy.context.scene.objects):
        if obj.type == "MESH":
            bpy.data.objects.remove(obj, do_unlink=True)
    bones = list(arm.data.bones)
    # A marker around the hips keeps rest-facing inference close to the root.
    bone = next((b for b in bones if b.name.lower().endswith("hips")), None)
    if bone is None:
        raise ValueError("This source does not have a Mixamo-style Hips bone.")
    point = bone.head_local
    size = max(0.001, bone.length * 0.04)
    mesh = bpy.data.meshes.new("Motion Source")
    mesh.from_pydata(
        [tuple(point + delta) for delta in (
            mathutils.Vector((-size, 0, -size)), mathutils.Vector((size, 0, -size)),
            mathutils.Vector((0, size, size)),
        )], [], [(0, 1, 2)],
    )
    mesh.update()
    obj = bpy.data.objects.new("Motion source marker", mesh)
    bpy.context.collection.objects.link(obj)
    obj.parent = arm
    obj.vertex_groups.new(name=bone.name).add([0, 1, 2], 1.0, "REPLACE")
    mod = obj.modifiers.new("Source Skeleton", "ARMATURE")
    mod.object = arm


def make_glb(source, staged, motion_only=False):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    status = bpy.ops.import_scene.fbx(
        filepath=str(source),
        use_anim=True,
        anim_offset=0.0,
        use_custom_props=False,
        use_image_search=False,
        automatic_bone_orientation=False,
    )
    if status != {"FINISHED"}:
        raise RuntimeError(f"Blender could not import the FBX: {status}")

    objects = bpy.context.scene.objects
    arms = [obj for obj in objects if obj.type == "ARMATURE"]
    if len(arms) != 1:
        raise ValueError(
            "This converter expects a single armature. For multiple characters, export each separately."
        )
    arm = arms[0]
    if motion_only:
        make_motion_proxy(arm)
    if not any(obj.type == "MESH" and obj.find_armature() == arm for obj in objects):
        raise ValueError("No mesh is bound to the armature; export one FBX with the character skin included.")
    imported_actions = skeleton_action_names(arm)
    if not imported_actions:
        raise ValueError("No skeletal actions were found in the FBX; export with Bake Animation enabled.")

    for img in bpy.data.images:
        if img.source == "FILE" and img.users > 0 and not img.packed_file and not img.size[0]:
            print(f"Warning: could not load image {img.name!r}; check the source FBX's texture paths.", file=sys.stderr)

    status = bpy.ops.export_scene.gltf(
        filepath=str(staged),
        export_format="GLB",
        export_yup=True,
        export_animations=True,
        export_animation_mode="ACTIONS",
        export_anim_single_armature=True,
        export_anim_slide_to_zero=True,
        export_frame_range=False,
        export_frame_step=1,
        export_force_sampling=True,
        export_current_frame=False,
        export_optimize_animation_size=False,
        export_skins=True,
        export_def_bones=False,
        export_leaf_bone=False,
        export_cameras=False,
        export_lights=False,
        export_draco_mesh_compression_enable=False,
        export_meshopt_compression_enable=False,
        export_image_add_compressed_images=False,
        export_use_ktx_compression=False,
        export_apply=False,
    )
    if status != {"FINISHED"}:
        raise RuntimeError(f"Blender could not export GLB: {status}")

    joint_count, image_count, clips = inspect_glb(staged)
    # Some Blender versions append a collision suffix, but never treat a lower
    # exported clip count as success after loading multiple known skeletal actions.
    if len(clips) < len(imported_actions):
        raise ValueError(
            f"Blender imported {len(imported_actions)} skeletal actions but exported only {len(clips)} "
            "timed clips. Bake/export one take per FBX."
        )
    return joint_count, image_count, clips


def publish_new_file(staged, dest):
    """Publish only a verified file, without replacing an existing destination."""
    if os.name == "nt":
        # On Windows, rename refuses an existing destination atomically.
        staged.rename(dest)
    else:
        # POSIX rename normally overwrites; the hard link has exclusive-create semantics.
        os.link(staged, dest)


def main():
    args = arguments(sys.argv)
    if not bpy.app.background:
        raise RuntimeError("Run this script with Blender --background, not in an open Blender session.")
    if bpy.app.version < (5, 3, 0):
        raise RuntimeError("Use Blender 5.3 or newer for this converter.")
    source, dest = check_paths(args.input, args.output)

    # Adjacent temporary directory keeps the move on the same filesystem.
    with tempfile.TemporaryDirectory(prefix=".rust3d-fbx-", dir=dest.parent) as work:
        staged = Path(work) / dest.name
        joints, images, clips = make_glb(source, staged)
        publish_new_file(staged, dest)
    print(f"Created {dest} ({joints} joints, {images} embedded images, {len(clips)} skeletal clips):")
    for name, duration, samples in clips:
        print(f"  {name}: {duration:.3f}s, up to {samples} sampled frames per track")


if __name__ == "__main__":
    main()
