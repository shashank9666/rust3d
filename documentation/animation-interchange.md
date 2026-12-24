# Animation interchange

| Input | What Rust3D imports |
| --- | --- |
| **.gltf** | glTF 2.0 meshes, skins and supported embedded transform and raw blend-shape clips. Local buffer and PNG/JPEG sidecars are packed into a self-contained GLB in the project's Content folder. Accepted base64 data URIs are packed too. Remote URLs, paths outside the asset folder and unsupported compression are rejected. |
| **.glb / .vrm** | Embedded glTF geometry, skinning and skeletal transform clips; compatible VRM avatars also expose their supported expression controls. Supported raw morph-weight curves play with the original skinned mesh. |
| **.vrma** | VRM Animation 1.0 humanoid rotation channels, plus optional hip travel. The file must contain real VRMC_vrm_animation metadata and an embedded binary buffer. Motion sources cannot be added to the scene as meshes. |
| **.fbx** | Static geometry only. Rigged FBX animation, skinning, and FBX animation export are not supported by this importer. Use the optional [Blender conversion tool](fbx-conversion.md) for baked skeletal motion. |

## Embedded blend-shape animation

Select the original imported skinned actor and play its embedded clip using **Skeletal Animation**, or put that embedded clip on its Sequencer row. Custom blend shapes keep their imported names; morph curves blend with clip transitions and survive project reopen. LINEAR, STEP and CUBICSPLINE weight samplers are supported, including morph-only clips. Author a **Blend Shapes** track on that actor to override that entire raw channel, including an explicit zero.

This path supports unambiguous raw blend shapes on skinned glTF meshes that have a single node instance, using Rust3D's 0–1 weight range. It does not transfer embedded weights across rigs, animate canonical VRM expression bindings from those mesh weights, apply mesh default weights, or import native FBX animation. Unsupported or malformed morph weight channels leave skeletal animation available; see import warnings. [Epic Morph Target Pipeline reference](https://dev.epicgames.com/documentation/unreal-engine/fbx-morph-target-pipeline-in-unreal-engine).

## Apply imported motion to a character

1. Import and place a compatible humanoid VRM or glTF/GLB. A GLB target needs a complete, recognized humanoid map.
2. Use **Import** to add the motion file. A VRMA tile in Content is an animation source, not a placeable model.
3. Select the character. Open **Sequencer** and choose **+** on the character's skeletal animation row, then **Imported glTF / GLB / VRMA**.
4. Select the source clip. Leave **Include Hip Motion** off for in-place body performance; turn it on if the source includes hips translation and you want to carry over travel. VRMA hip travel scales to the target's rest hip height. If you bake that travel to Transform keys, do not also apply it as an independent movement path.
5. Trim or move the resulting animation section like another clip. Save the project to retain the generated clip, its source, and the retarget recipe.

Newly added motion also aligns upright humanoids that face different directions in their imported rest poses. It uses agreeing left/right shoulder and hip landmarks, not the file extension, and carries hip travel through the same yaw correction once. A-to-T arm correction is then evaluated in that common frame. Missing, crossed or inconsistent landmarks retain the previous rest-space fallback rather than guessing.

Previously saved retarget recipes keep their original behavior and clip indices. To use the corrected mapping in an older scene, add the source clip again with the normal imported-motion picker and replace the desired section; this does not alter the old clip or an embedded/baked performance. This is automatic yaw/rest-space alignment, not a full interactive IK retarget editor or a guarantee of planted feet on different body proportions.

The same mapped bones can have different bind orientations across source and target. Rust3D converts the rotation through their rest-space bases rather than copying local quaternion components. The current VRMA path handles body motion only. It does not apply expression, LookAt or custom channel tracks, collapse unmatched optional bones onto neighboring target bones, or export VRMA. The skin and other sequence layers remain independent.

[VRM Animation 1.0 format and rest-pose compatibility](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm_animation-1.0/README.md). [glTF 2.0 specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).
