# Animation interchange

| Input | What Rust3D imports |
| --- | --- |
| **.gltf** | glTF 2.0 meshes, skins and supported embedded transform and raw blend-shape clips. Local buffer and PNG/JPEG sidecars are packed into a self-contained GLB in the project's Content folder. Accepted base64 data URIs are packed too. Remote URLs, paths outside the asset folder and unsupported compression are rejected. |
| **.glb / .vrm** | Embedded glTF geometry, skinning and skeletal transform clips; compatible VRM avatars also expose their supported expression controls. Supported raw morph-weight curves play with the original skinned mesh. |
| **.vrma** | VRM Animation 1.0 humanoid rotation channels, plus optional hip travel. The file must contain real VRMC_vrm_animation metadata and an embedded binary buffer. Motion sources cannot be added to the scene as meshes. |
| **.fbx** | Static meshes, native linear/rigid skinning, and embedded skeletal takes. Named humanoid skeleton-only takes can be retargeted. Native named blend shapes and supported animated weights. Up to eight perspective or orthographic cameras with a shared take via **File → Import FBX Camera**. No FBX textures or animation export. |

## Native FBX skeletal animation

Import the FBX directly and place the mesh. Select an embedded take on its **Skeletal Animation** row; it blends and saves as an ordinary skeletal clip. A skeleton-only file with recognizable humanoid joints appears as a non-placeable source in **Project Motion Library**. Recognizable humanoid takes from a skinned FBX can also be used there. No conversion process runs on import.

Rust3D uses [ufbx](https://github.com/ufbx/ufbx) to resolve pivots, rotation order, bind matrices, and Y-up metre units. Takes sample local translation/rotation/scale at roughly 60 Hz with both endpoints kept. Sharp steps and procedural rigs should be baked before import. A supported mesh uses one linear or rigid deformer with the four strongest weights per point. More influences are renormalized, and unsupported skins such as dual-quaternion import only the static geometry with a warning, rather than silently changing skin mode. The importer bounds FBX file size, nodes, clips, samples and keys. Use the separate camera command below for cameras. Lights, textures, vertex caches, and FBX animation export are not part of this path. The [optional Blender converter](fbx-conversion.md) remains available as an alternative for skeletal assets outside these limits.

## Import an FBX camera

1. Export up to eight perspective or orthographic cameras with up to twelve takes. Include animated parent transforms or bake the desired world motion before export.
2. In Rust3D, put the playhead at the intended start, leave room for the take, then choose **File → Import FBX Camera**. If the FBX has multiple takes, choose one in the picker. The command creates separate Cine Cameras at the same playhead start. It does not replace cameras, change sequence duration or insert cuts.
3. Edit the generated **Transform** and **Focal Length** keys in Sequencer. Pilot the imported camera or add it to Camera Cuts when you want it to become the active shot. Save to keep the camera and tracks; the source FBX is not needed to reopen.

The importer samples world position and aim at the project frame rate, with the take’s endpoint retained. It converts FBX units to metres and uses the resolved film gate and focal/zoom values to preserve perspective framing. It imports static near and far planes. A static camera stays unkeyed even when other cameras in the same file move. A file containing an unsupported camera is rejected without changing the project. Imported orientation includes roll, which is visible in the piloted viewport and movie renders. For orthographic cameras, edit Ortho Height (m) in Details, or key it in Sequencer → Lens; an animated FBX OrthoZoom curve imports as editable height keys. Perspective focal length and optical depth of field do not apply. Aperture and focus stay at Rust3D defaults. Lens shifts, animated switching between projection modes or film-gate aspect/clipping, camera cuts, and FBX export are not supported. The import is a single undoable edit, for files up to 16 MiB and takes up to 1,801 sampled frames. [Epic cinematic FBX interchange reference](https://dev.epicgames.com/documentation/unreal-engine/import-and-export-cinematic-fbx-animations-in-unreal-engine).

## Native FBX blend-shape animation

Import a skinned or rigid FBX with named blend shapes. Its default weights are visible before a take starts. Embedded takes can combine bone motion with named shape animation or contain shape animation alone. Play them through the same **Skeletal Animation** row and override individual weights with **Blend Shapes** keys. **Include Named Blend Shapes** also transfers matching weight curves to a compatible imported actor.

The importer supports one full-weight target per channel and samples 0–1 weights at roughly 60 Hz. It supports up to 128 named slots under a separate delta budget. Progressive or in-between targets, non-unit target weights, and invalid deltas are skipped with a warning; they do not replace the asset’s supported shapes.

## Embedded glTF blend-shape animation

Select the original imported skinned actor and play its embedded clip using **Skeletal Animation**, or put that embedded clip on its Sequencer row. Custom blend shapes keep their imported names; morph curves blend with clip transitions and survive project reopen. LINEAR, STEP and CUBICSPLINE weight samplers are supported, including morph-only clips. Author a **Blend Shapes** track on that actor to override that entire raw channel, including an explicit zero.

This path supports unambiguous raw blend shapes on skinned glTF meshes that have a single node instance, using Rust3D's 0–1 weight range. It does not animate canonical VRM expression bindings from those mesh weights, or apply mesh default weights. Unsupported or malformed morph weight channels leave skeletal animation available; see import warnings. [Epic Morph Target Pipeline reference](https://dev.epicgames.com/documentation/unreal-engine/fbx-morph-target-pipeline-in-unreal-engine).

## Reuse named blend-shape curves on another skinned mesh

Select the destination actor and open **Sequencer → +** on its skeletal animation row. In **Project Motion Library**, enable **Include Named Blend Shapes** and choose the imported take. The same option is available in **Animation → Motion Library → Project Takes**. A skinned mesh with matching names can accept a morph-only take even without a humanoid skeleton. A compatible humanoid take can bring body and facial motion together. This transfers weights, not vertex positions: the destination uses its own shape deltas. The control is opt-in for humanoids; older retarget recipes keep their original result.

Cross-rig transfer requires exact, case-sensitive, explicitly authored names unique among supported raw targets on both rigs. Generated labels, duplicate names and canonical VRM expressions do not map. No names or deltas are written to either imported asset. Use the destination actor's **Blend Shapes** keys to override a transferred channel.

## Apply imported motion to a character

1. Import and place a compatible humanoid VRM or glTF/GLB. A GLB target needs a complete, recognized humanoid map.
2. Use **Import** to add the motion file. A VRMA tile in Content is an animation source, not a placeable model.
3. Select the character. Open **Sequencer** and choose **+** on the character's skeletal animation row, then **Project Motion Library**.
4. Select the source clip. Leave **Include Hip Motion** off for in-place body performance; turn it on if the source includes hips translation and you want to carry over travel. VRMA hip travel scales to the target's rest hip height. If you bake that travel to Transform keys, do not also apply it as an independent movement path.
5. Trim or move the resulting animation section like another clip. Save the project to retain the generated clip, its source, and the retarget recipe.

Newly added motion also aligns upright humanoids that face different directions in their imported rest poses. It uses agreeing left/right shoulder and hip landmarks, not the file extension, and carries hip travel through the same yaw correction once. A-to-T arm correction is then evaluated in that common frame. Missing, crossed or inconsistent landmarks retain the previous rest-space fallback rather than guessing.

Previously saved retarget recipes keep their original behavior and clip indices. To use the corrected mapping in an older scene, add the source clip again with the normal imported-motion picker and replace the desired section; this does not alter the old clip or an embedded/baked performance. This is automatic yaw/rest-space alignment, not a full interactive IK retarget editor or a guarantee of planted feet on different body proportions.

The same mapped bones can have different bind orientations across source and target. Rust3D converts the rotation through their rest-space bases rather than copying local quaternion components. The current VRMA path handles body motion only. It does not apply expression, LookAt or custom channel tracks, collapse unmatched optional bones onto neighboring target bones, or export VRMA. The skin and other sequence layers remain independent.

[VRM Animation 1.0 format and rest-pose compatibility](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm_animation-1.0/README.md). [glTF 2.0 specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).
