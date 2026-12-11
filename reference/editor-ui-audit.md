# Rust3D editor UI audit against Unreal

Scope: cinematic and animation editing. A visible label is not counted as a working feature.

## Fixed in this pass

- **Sequencer search:** dialogue and secondary lanes now participate in filtering. Search accepts actor, track and placed animation clip names; dedicated mouth, hand and lens keys remain visible for other actors. Ctrl+F focuses the field. Verified keyboard focus, positive matches and the empty state.
- **Outliner → Only Selected:** selected descendants remain visible through collapsed ancestors, while unrelated folders are hidden. Disabling the filter restores the previous collapse state.
- **Viewport Scalability → Shadows:** presets no longer select a shadow tier the renderer does not offer. Low disables native shadows; other whole-viewport presets use the supported shadow-on setting. Unsupported cells are disabled with help, rather than pretending to change quality.

## Major UI gaps still worth building

1. **Sequencer navigation and editorial structure:** the timeline still has a fixed frame span and no free pan/zoom, reusable shot sequences, or selected-clip multiselect. Priority: zoom/pan and fit, then longer and nested sequences.
2. **Collections and content operations:** the Content Browser supports paths, assets and docking, but lacks saved cross-folder collections, a dependency/reference viewer and a complete asset batch workflow.
3. **Batch render management:** MP4, PNG sequence and reusable quality settings work. There is still one export job at a time, with no persistent render queue or batch rerun.
4. **Character controls:** current IK posing and mouth keys are usable but do not replace a full rig authoring UI, foot locking, or live dialogue preview.

Reference-only controls remain disabled where Rust3D lacks a backend, including platform emulation, advanced illumination, true streaming/HLOD, and packaging. Nanite, Lumen, MegaLights, virtual shadow maps and gameplay are out of scope rather than broken controls.

References: [Unreal Outliner](https://dev.epicgames.com/documentation/en-us/unreal-engine/outliner-in-unreal-engine), [Sequencer hotkeys](https://dev.epicgames.com/documentation/unreal-engine/sequencer-hotkeys-in-unreal-engine), [Scalability reference](https://dev.epicgames.com/documentation/unreal-engine/scalability-reference-for-unreal-engine), [Movie Render Pipeline](https://dev.epicgames.com/documentation/unreal-engine/movie-render-pipeline-in-unreal-engine).
