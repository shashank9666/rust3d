# Offline Unreal Engine 5 reference

This is a focused, original summary of Epic's public documentation for **Rust Engine 5**, our animation editor. You can read the summaries without internet access; the links point to the upstream documentation for diagrams and current details. We do not include Unreal source code, copied documentation pages, or Epic assets.

## 1. Editor navigation and staging

Unreal separates browsing reusable project assets from editing objects that have already been placed. The Content Browser holds reusable assets. The Outliner is the list or hierarchy of scene objects. Details follows the selection, while the viewpoint can be moved without changing a shot camera.

**For Rust Engine 5:** keep assets and scene instances separate. Import one asset and allow multiple instances with separate transforms and visibility. Retain scene selection when filtering the Content Browser. Future camera preview should be distinct from the free orbit view.

Read: [Editor interface](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface).

## 2. Asset ingestion

The relevant Unreal workflow is to import a model into project content, inspect the generated asset, and then place it into a level. What an importer preserves is separate from what an editor can display: geometry, transforms, materials, textures, and animation each need explicit handling.

**For Rust Engine 5:** keep imported project files local. Show which mesh features were loaded or skipped rather than promising full FBX or VRM support. The current build imports static geometry from GLB, FBX, VRM, and OBJ; it does not yet import textures, skeletal animation, or VRM avatar behavior. Next, test UVs and embedded GLB materials with a small reference model.

Read: [FBX static mesh pipeline](https://dev.epicgames.com/documentation/en-us/unreal-engine/fbx-static-mesh-pipeline-in-unreal-engine), [glTF specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html), [VRM specification](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/README.md).

## 3. Sequencer and shot authoring

In Unreal, a Level Sequence stores the animation data. Tracks bind that data to objects, cameras, and properties. Sections occupy time ranges; keys define changes within those ranges. A camera-cut track chooses the active shot camera. Scrubbing the timeline is an editing operation, not a recording.

**For Rust Engine 5:** use stable object IDs and an integer-frame playhead. Start with one sequence, object transform keys, camera pose and field-of-view keys, and a camera-cut lane. Keep editor orbit independent of that sequence. An early test should scrub forward and backward, stop on either side of a cut, save and reopen, then confirm that the same frame evaluates to the same state. Add skeletal tools after the basic timeline is reliable.

Read: [Sequencer overview](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-sequencer-movie-tool-overview?lang=en-US), [Sequencer editor](https://dev.epicgames.com/documentation/unreal-engine/sequencer-cinematic-editor-unreal-engine), [Camera cuts](https://dev.epicgames.com/documentation/unreal-engine/creating-camera-cuts-using-sequencer-in-unreal-engine).

## 4. Shot rendering and delivery

Unreal distinguishes authoring a sequence from rendering it. The export job owns settings such as output size, frame rate and quality. The shot camera and timeline determine the frames, not the developer's mouse or the editor viewpoint.

**For Rust Engine 5:** render an explicit frame range at a fixed rate, without editing UI, selection tint, or the grid. Reuse the same scene evaluation for scrubbing and export. First verify frame count, camera cuts and output colors; later add image sequences or MP4 encoding. The exported shot should be independent of how the editor panels are sized.

Read: [How to make movies](https://dev.epicgames.com/documentation/en-us/unreal-engine/how-to-make-movies-in-unreal-engine).

## 5. Shaders, lighting and color

The companion [rendering study](ue5-rendering-study.md) compares Epic's public material and render-pass concepts with our current WGSL viewport and lays out an incremental plan for textured materials, filmic output, and pipeline reuse.

For the static-lighting workflow and roadmap, see [Unreal lighting bake study](ue5-lighting-bake-study.md).
