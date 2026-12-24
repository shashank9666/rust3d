# Rust3D UE5 gap checklist: working status

The [original 124-item checklist](ue5_gap_analysis_checklist.md) is preserved as received. This page records current Rust3D evidence against those item numbers. It does not describe R3F Engine.

**Status convention:** Complete means the stated workflow has been exercised; partial means there is a useful native subset; unlisted items are open and have not been classified. Native equivalents only. Nanite, Virtual Shadow Maps, Lumen and hardware ray tracing stay out of scope.

## Current implementation batch

### Character authoring

| ID | Status | Scope |
| --- | --- | --- |
| 1 | Partial | Compatible meshes share a named profile with hierarchy, rest matrices, humanoid bindings, sockets and hip transfer preference. Standalone JSON import and export allow reuse across projects. Mesh skin data is still held by each rig. |
| 2 | Partial | Named sockets and virtual bones support editable offsets. Supported prop attachments follow live in the viewport and movie, or can be baked to transforms or a rig hand. |
| 5 | Partial | Bake mapped hip translation and planar yaw into actor keys, locking to the first sampled hip pose. Single non-looping take only; no general root-bone or gameplay extractor. |
| 7–8 | Partial | Native linear-skinned FBX and skeletal takes, humanoid motion-only FBX, and named single-target morph curves in FBX and GLB/glTF. Compatible names transfer and retain editor overrides. Imports up to eight perspective or orthographic FBX cameras from one shared take. Orientation and both kinds of zoom stay editable. A picker chooses one take from up to twelve per file. Progressive morphs and animated projection switching remain open. |
| 9–12 | Partial | Timed named clip states, loop or hold, smooth crossfades, and a two-clip scalar blend in viewport and movie. Held scalar keys can gate an edge by threshold. No full Event/Anim Graph pair, arbitrary event input, multiple outgoing edges per state, inertialization or multidimensional Blend Spaces. |
| 27 | Partial | Body pose capture, recall and favorites are saved in-project. Recapture updates the same preset. [VRM Posing Desktop benchmarks](vrm-posing-desktop-reference.md) cover the remaining transition, mirroring and contact checks. |
| 3 | Partial | Configurable far-distance bone LOD freezes selected complete branches relative to their retained ancestor in the skin palette. Does not compact mesh or palette buffers. |
| 26 | Partial | Bake editable world-consistent hand IK targets against a moving prop over a chosen range. No runtime switching among arbitrary control spaces or orientation constraint. |
| 31 | Partial | Inspect the source and solved target skeletons before installing the retargeted clip. Skin rendering, editable chain maps, bind-pose alignment and contact adaptation remain open. |
| 38 | Partial | Grounded plants support authored heel strike, heel-to-flat settle, and toe pivot with gradual heel lift. Opt-in runtime grounding samples the upright Landscape near mapped soles and honors authored foot controls. Bounded pelvis drop helps reach during double support; no general mesh probing, contact detection, or dynamic weight transfer. |
| 40 | Partial | Optional local Rhubarb recognition of existing speech WAVs adds editable mouth cues; existing keys are protected. Does not synthesize speech or stream facial capture. |
| 41 | Partial | Overlapping WAV lanes support placement, per-clip gain, mute, non-destructive trims and edge fades in a shared preview and export mix. General gain automation and submix DSP remain open. |
| 61 | Partial | Inspect and highlight skin joints and edit shared display aliases without changing hierarchy, skin weights, or attachments. Destructive hierarchy editing remains open. |

See [Shared skeletons and sockets](skeletons-and-sockets.md) for compatibility rules, examples and checks.

### Cinematic editing and viewport tools

See [Motion and measurement tools](motion-and-measurement.md) for commands, limits and regression tests. The original checklist remains intact.

| ID | Status | Scope |
| --- | --- | --- |
| 45 | Partial | Per-axis Euler filtering in a selected range. Weighted handles, infinity settings and simultaneous channel graphs remain open. |
| 46 | Partial | Scale, offset, snap and bake transform keys on one or all actors. Time dilation and non-transform tracks remain open. |
| 47 | Partial | Camera spline rails support constant-speed travel and distance retiming. Cameras also support an optional crane rig with mast, boom length/yaw/pitch and head pan/tilt; Cine Cameras can key all six crane channels in Sequencer. A normalized 0–1 rail progress track now keys distance along any actor's Transform track (Track menu), replacing time-based placement. A full IK crane rig remains open. |
| 48 | Partial | Cameras support deterministic procedural shake (amplitude, rotation, frequency, seed), per-camera contrast, saturation, vignette, grain, bloom, lens-flare, film toe/shoulder/black-white clip and shadows/midtones/highlights gain overrides, and frame-keyed shake/post tracks sampled in preview and export. Post-process volumes are authored in Details with unbound/priority/blend and the same override list, and share one blend routine with export. |
| 56 | Partial | Independent frame offsets for previous/next skeleton-deformed mesh previews, following retimed actor travel. Still a screen overlay with mesh and near-plane limits. |
| 57 | Partial | Alt-drag actor transform knots and authored hand/foot IK target keys in the viewport. Mapped FK paths edit the direct parent rotation (or pelvis offset) with preserved segment length. Helpers without an FK driver are read-only. |
| 66 | Complete | G toggles Game View. F11 toggles immersive view. The native shortcut regression checks both toggles, grid suppression and retention of the saved grid preference. |
| 70 | Complete | Middle-click mesh surfaces for world bounds, distances and angle. The native regression clicks an imported OBJ in Perspective and Top, then clears the measurement. The geometry test covers right angles and coincident points. Measurement uses the picking mesh. |

The transform regression suite covers all-track collisions, scaling, snapping, invalid destinations, Euler unwrapping, integer-frame baking and project reopening. The native motion tests compare VRM ghost vertices with the sampled pose, check hand/foot trail-key dragging, Undo and reopen, and retain the rigid OBJ regression. No full-list parity claim is made.

### Physics and particles

| ID | Status | Scope |
| --- | --- | --- |
| 102 | Partial | [Particles](particles.md) support opt-in bounce on a world-space plane. No arbitrary scene collision, collision events, or secondary emitters. |
| 108 | Partial | [Rigid bodies](rigid-body-physics.md) have box, sphere and capsule colliders fitted to mesh bounds. Mesh and convex-hull colliders are still open. |
| 109 | Partial | Opt-in Rapier bodies support friction, angular contact response and a rotation lock. Landscape/floor support still uses deterministic height sampling rather than full contact manifolds. |

### Previous work

| ID | Status | Evidence and acceptance |
| --- | --- | --- |
| 64 | Complete | Per-level bookmarks retain camera pose, projection, FOV and clips. Save/reopen/clear and the Windows camera-menu/shortcut regression passed. Camera Speed includes Fine, Normal and Fast and retains RMB+wheel tuning. |
| 121 | Complete | Edit > Undo History jumps directly to a recorded state. Windows UI test exercises clicks in both directions, ordinary Undo, and rejection of stale history. Terrain keeps separate Undo/Redo. |

Verification: default suite rerun clean (`254 passed; 0 failed; 165 ignored`). The 165 ignored tests remain adapter/asset-gated as a group; this session did not run every ignored test.

Real-asset/GPU verification (this session, Quadro P1000 Vulkan; FFmpeg = Gyan WinGet build; Blender 5.3.1 used only to convert real Mixamo FBX into GLB fixtures):
- Passed with real assets: `skeleton::tests::character_attachment_roundtrip` (shashank.vrm), `rig::face_bones::tests::imported_bone_gaze_moves_visible_vertices_without_a_jaw` (anime_boy.vrm), `rig::clip_continuity::real_character_stance_on_flat_and_sloped_landscape` (anime_boy.vrm), `usd_export::tests::write_external_fixture`, `gltf_package::fbx_bridge_glb_preserves_a_playable_skin_after_reopening` (remy.glb), `viewport::tests::imported_material_normal_filter_ab` (futuristic_armored_drone.glb), `rig::retarget_facing::tests::real_asset_facing_and_arm_transfer_survive_normal_project_workflow` (remy_opposite.glb/remy.glb), `rig::clip_continuity::same_real_glb_drives_two_differently_proportioned_avatars` (remy_walk.glb + cyberpunk_girl.vrm + claude.vrm), `matched_light_probe_native_fixture` (`reference/LightGateProbe`), `rig::clip_continuity::inspect_transitions` and `real_walk_turn_overlaps_keep_poses_and_ramp_actor_velocity` (temp motion fixture built from real remy_locomotion.glb clips).
- Fixed/confirmed this session: `editor::sequencer::movie::face_export_test::layers::expression_layers_survive_transfer_playback_and_movie` passes with a real VRM face fixture after a test-side framing fix (camera framed midpoint so source/target land on separate screen halves; deformation/ablation checks were already passing). `editor::sequencer::movie::tests::compare_imported_character_contact_shadow_frames` passes as an opt-in diagnostic on a patched copy of `reference/Glassline Recut/Glassline Recut v5 Contact AB` (added `atmosphere_sun` directional light; `R3D_CONTACT_BASELINE=src/shaders/viewport.wgsl`, same-shader baseline so the assertion is off-frame equivalence + render smoke, not an old-vs-new gain claim).
- Remaining blockers: full ignored-suite pass still depends on project-specific env fixtures/assets not present for every test; movie-module status beyond the two tests above was not fully rerun in this session. Item 47 remains Partial. The original checklist remains unchanged.

## Baseline audit

| IDs | Status | Current scope and what is still missing |
| --- | --- | --- |
| 4, 55 | Partial | Keyed pelvis, head, jaw and eye offsets layer over clips; no additive clip asset or general rig layers. |
| 5, 7, 8 | Partial | Translation-only hip bake, recognized GLB/VRM morph names, static FBX plus optional Blender motion conversion. Missing yaw/root-lock, arbitrary morph naming and native FBX parity. |
| 9, 11, 18 | Partial | Transform logic graph, overlapping clip crossfades, and authored walk fitting. No AnimBP pose graph, inertialization or runtime phase synchronization. |
| 23, 25, 30–33, 38, 62 | Partial | Hand/foot controls, authored terrain contacts, humanoid mapping, limited bind-pose correction, camera look-at and imported VRM constraints. No general rig graph, chain editor or automatic contact-preserving retargeting. |
| 40–42 | Partial | Authored mouth cues and one dialogue WAV; Windows audio playback. No automatic lip sync or multi-track mixer. |
| 43, 44, 47, 48, 50 | Partial | Nested same-project shot editing, alternate takes, camera rails, lens/exposure keys and PNG/MP4 export with sampling. Live take recording, EXR passes and farm queues remain open. |
| 67 | Partial | Scene cameras can be piloted. Arbitrary actors still need pilot support. |
| 74, 83, 91, 92 | Partial | Named levels, mesh face extrusion, additive height sculpt layers, and separate terrain weight maps. No packed sublevel instances or full editing parity. |
| 104, 118, 123 | Partial | Limited visual logic and Widget Blueprint preview, plus a release build workflow. No full gameplay graph/component surface, CommonUI routing or complete in-editor packaging. |

See [Animation and Cameras](animation-and-cameras.md), [Shot Edit](shot-edit.md), [Interchange](animation-interchange.md), [Editor and Scene](editor-and-scene.md), [Sculpt Layers](landscape-sculpt-layers.md), [Widget Blueprints](widget-blueprints.md), and [Rendering and Export](rendering-and-export.md).

## Implementation order

1. **Cinematic authoring:** multi-key retiming (46), transform curve editing (45), and motion trails/ghosting (56–57). Check that viewport preview and export sample the same authored animation.
2. **Character workflows:** skeleton asset identity (1), sockets (2), animation interchange (5–8), and then viewport rig authoring and retargeting (22–38). Test a real imported character, not just primitives.
3. **Level tools:** scene organization and physics (71–78, 108–112), then mesh and landscape workflows (83–95). Keep authored, saved, and simulated state separate.
4. **Expansion after the foundations:** animation runtime, VFX, material graphs, editor extensibility, and packaging. Each item needs its own evidence; placeholders do not count.
