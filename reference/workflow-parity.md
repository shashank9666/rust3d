# Rust3D / Unreal: scoped workflow scorecard

**20.5 / 30 weighted points (68%)** for the defined animation-and-scene-editor workflows below. There are **16 usable baselines, 9 partials, and 5 missing**. Baseline = 1, partial = 0.5, missing = 0; each row weighs the same. "Baseline" means the named task is usable locally, not that every option in the Unreal tool is matched. These scores are an implementation audit, not a comprehensive side-by-side compatibility test. This is **not a percentage of all Unreal Engine**.

| # | Workflow | Score | Scope or limit |
|---|---|---:|---|
| 1 | Create, open and save a project | 1 | Native project browser, scene save and reopen |
| 2 | Import and place supported static models | 1 | GLB/FBX/OBJ, not Unreal asset import |
| 3 | Select, frame and transform actors | 1 | Viewport and Outliner, no claim of every snapping mode |
| 4 | Outliner folders and grouping | 1 | Create, rename, regroup and change row order |
| 5 | Viewport layouts and navigation | 1 | Perspective/orthographic, splits, fly, immersive and named project-local panel layouts |
| 6 | File/Edit, shortcuts and history | 0.5 | Configurable shortcuts, scene clipboard and bounded scene/clip undo; not editor-wide transactional history |
| 7 | Content Browser asset workflow | 0.5 | Import, folders, previews and four-edge docking; not reusable Blueprint class assets or dependency management |
| 8 | Autosave and recovery | 1 | Restore a separate recovery copy |
| 9 | Inspect and edit scene/actor settings | 1 | Implemented properties and World Settings; reference-only rows do not count |
| 10 | Data Layers and multi-level authoring | 0 | No full layer or package system |
| 11 | Key and interpolate actor transforms | 1 | Timeline, keys and curves |
| 12 | Sequence camera cuts | 1 | Cut binding, scrub and preview |
| 13 | Play and blend imported skeletal clips | 1 | Supported rigs and clips, with source trim, looping and phase-preserving splits |
| 14 | Render a cinematic to a video file | 1 | MP4 export, not full Unreal Movie Render Queue |
| 15 | Author a camera lens and focus | 1 | Filmback, focal length, aperture, focus and tracking |
| 16 | Dialogue timing and mouth animation | 0.5 | WAV export and manual vowel keys, not automatic lip sync |
| 17 | Procedural animation graphs | 0.5 | Scene signal graph, not reusable Blueprint classes or a gameplay graph |
| 18 | IK posing and retargeting workflow | 0.5 | Hand IK and supported humanoid GLB-to-VRM retargeting with optional hip motion; not full-body IK or foot locking |
| 19 | Full Control Rig and character constraints | 0 | No full rig authoring tool |
| 20 | Animation state machines and transitions | 0 | Clip blending is not a runtime state machine |
| 21 | Sky, fog and animated clouds | 1 | Native outdoor preview, not a pixel match |
| 22 | PBR material authoring | 0.5 | PBR textures and parameters, no full material graph |
| 23 | Landscape authoring and heightmap import | 1 | Sculpt, paint, edit blocks, and import compatible tiled heightmaps |
| 24 | Water body editing | 0.5 | Local DX12 lake pass only; no ocean/river suite |
| 25 | Shadow light baking and rendering | 0.5 | Directional baking and native shadow maps, not Unreal shadow parity |
| 26 | Large-scene rendering optimization | 0.5 | Culling/quality controls, not Nanite or virtualized geometry |
| 27 | Place and adjust common light types | 1 | Directional, point, spot, rect, sky |
| 28 | Visualize mesh/material/scene buffers | 1 | Native viewport diagnostic modes |
| 29 | Advanced global illumination and reflections | 0 | No Lumen-equivalent pipeline |
| 30 | True World Partition/HLOD streaming | 0 | Inspector grid is not streaming or proxy generation |

Totals: workspace 8/10, animation 6.5/10, rendering/world 6/10. A strict count without giving partial credit is 16/30 (53%). Gameplay, networking, packaging, plugins, full physics/Niagara and the rest of the wider engine are **outside this denominator**.

Re-audited against Rust3D main at commit 7d297b8: no rows changed classification. New work makes previously scored workflows deeper. Across the same list, 25/30 (83%) have at least a partial implementation, which is coverage, not parity.

References: [Epic's Tools and Editors overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/tools-and-editors-in-unreal-engine), [Animation Editors](https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-editors-in-unreal-engine). The weights and scores are Rust3D's assessment, not Epic's.
