# Rust3D UE5 gap checklist: working status

The [original 124-item checklist](ue5_gap_analysis_checklist.md) is preserved as received. This page records current Rust3D evidence against those item numbers. It does not describe R3F Engine.

**Status convention:** Complete means the stated workflow has been exercised; partial means there is a useful native subset; unlisted items are open and have not been classified. Native equivalents only. Nanite, Virtual Shadow Maps, Lumen and hardware ray tracing stay out of scope.

## Current implementation batch

| ID | Status | Evidence and acceptance |
| --- | --- | --- |
| 64 | Complete | Per-level bookmarks retain camera pose, projection, FOV and clips. Save/reopen/clear and the Windows camera-menu/shortcut regression passed. Camera Speed includes Fine, Normal and Fast and retains RMB+wheel tuning. |
| 121 | Complete | Edit > Undo History jumps directly to a recorded state. Windows UI test exercises clicks in both directions, ordinary Undo, and rejection of stale history. Terrain keeps separate Undo/Redo. |

Windows release verification: 241 default tests passed, plus the two separately run native GPU regressions for camera menus and Undo History. The original checklist remains unchanged.

## Baseline audit

| IDs | Status | Current scope and what is still missing |
| --- | --- | --- |
| 4, 55 | Partial | Keyed pelvis, head, jaw and eye offsets layer over clips; no additive clip asset or general rig layers. |
| 5, 7, 8 | Partial | Translation-only hip bake, recognized GLB/VRM morph names, static FBX plus optional Blender motion conversion. Missing yaw/root-lock, arbitrary morph naming and native FBX parity. |
| 9, 11, 18 | Partial | Transform logic graph, overlapping clip crossfades, and authored walk fitting. No AnimBP pose graph, inertialization or runtime phase synchronization. |
| 23, 25, 30–33, 38, 62 | Partial | Hand/foot controls, authored terrain contacts, humanoid mapping, limited bind-pose correction, camera look-at and imported VRM constraints. No general rig graph, chain editor or automatic contact-preserving retargeting. |
| 40–42 | Partial | Authored mouth cues and one dialogue WAV; Windows audio playback. No automatic lip sync or multi-track mixer. |
| 43–48, 50, 57 | Partial | Nested same-project shot editing, alternate takes, basic transform curves, single-key retiming, camera rails, lens/exposure keys, PNG/MP4 export with sampling. No live take recorder, weighted curve tangents, batch retiming, general actor/bone motion trails, EXR passes or farm queue. |
| 66, 67 | Partial | Immersive view and scene camera pilot; do not count arbitrary actor pilot or full Game View parity. |
| 74, 83, 91, 92 | Partial | Named levels, mesh face extrusion, additive height sculpt layers, and separate terrain weight maps. No packed sublevel instances or full editing parity. |
| 104, 118, 123 | Partial | Limited visual logic and Widget Blueprint preview, plus a release build workflow. No full gameplay graph/component surface, CommonUI routing or complete in-editor packaging. |

See [Animation and Cameras](animation-and-cameras.md), [Shot Edit](shot-edit.md), [Interchange](animation-interchange.md), [Editor and Scene](editor-and-scene.md), [Sculpt Layers](landscape-sculpt-layers.md), [Widget Blueprints](widget-blueprints.md), and [Rendering and Export](rendering-and-export.md).

## Implementation order

1. **Cinematic authoring:** multi-key retiming (46), transform curve editing (45), and motion trails/ghosting (56–57). Check that viewport preview and export sample the same authored animation.
2. **Character workflows:** skeleton asset identity (1), sockets (2), animation interchange (5–8), and then viewport rig authoring and retargeting (22–38). Test a real imported character, not just primitives.
3. **Level tools:** scene organization and physics (71–78, 108–112), then mesh and landscape workflows (83–95). Keep authored, saved, and simulated state separate.
4. **Expansion after the foundations:** animation runtime, VFX, material graphs, editor extensibility, and packaging. Each item needs its own evidence; placeholders do not count.
