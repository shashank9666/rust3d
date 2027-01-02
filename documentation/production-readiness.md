# Rust3D production readiness

**Release target:** a Windows-first cinematic editor that can reliably import assets, animate characters, light and edit a sequence, recover interrupted work, and deliver repeatable final frames on a Quadro P1000-class 4 GB GPU. Unreal is a workflow reference, not the release scope. No RTX requirement.

This is a backlog of **acceptance checks**, not a claim that every capability is absent. Track each item as open until the specified check passes. In each pass, pick the highest-priority unblocked item, reproduce it, make the smallest useful change, run focused and regression tests, and record commit, fixture, backend, and what remains unverified. Keep features marked experimental until their production gates pass. Use an existing checkout, don't create a branch per item, and don't push until requested.

References for workflow decisions: [Epic Sequencer workflow](https://dev.epicgames.com/documentation/unreal-engine/cinematic-workflow-tips-for-sequencer-in-unreal-engine) and [Epic Movie Render Queue output and presets](https://dev.epicgames.com/documentation/unreal-engine/cinematic-render-settings-and-formats-in-unreal-engine). These are references, not Rust3D specifications.

## P0 · Protect edits and deliver frames

### Timeline and project integrity
- [x] TL-01 Reject retime collisions with untouched keys without changing data, selection, or undo history.
- [x] TL-02 Reject retime collisions between moved keys after rounding, snapping, or boundary clamps.
- [x] TL-03 Retime all keyed post-processing lanes alongside camera and actor keys; verify synchronization on export.
- [x] TL-04 Name exact retime scope in the UI; handle or explicitly exclude cuts, clips, rig, and audio spans.
- [x] TL-05 Verify undo/redo of trim, split, move, speed, delete, and multiselection as single transactions.
- [x] TL-06 Validate clip overlap, missing references, and inverted ranges at load without silent repair.
- [x] TL-07 Preview and export the same scene at cut boundaries and nonzero start frames.
- [x] TL-08 Preserve edits after a crash during Save; test interrupted writes and recovery selection.
- [x] TL-09 Validate migrations using older scene manifests and project defaults; never overwrite an unreadable original.
- [x] TL-10 Relink moved asset roots and restore undoable references without renaming original assets.
- [x] TL-11 Exercise autosave retention, restore to copy, and read-only or full-disk failures.
- [x] TL-12 Compare content hashes after save, close, reopen, and redo of representative sequences.
- [x] TL-13 Protect unapplied material drafts during level switches and exit; retain shared Content during level cleanup.

### Movie export and render queue
- [x] EX-01 Add explicit Movie Export hardware AA selector and report the effective sample count or fallback.
- [x] EX-02 Decide and test viewport project-default persistence for MSAA separately from export.
- [x] EX-03 Add custom width × height to direct and queued renders with backend-derived validation and preset round-trip.
- [x] EX-04 Edit existing queue jobs without deleting and recreating them; preserve order and identity.
- [x] EX-05 Ensure queue reload restores overrides, paths, frame ranges, and explicit AA.
- [x] EX-06 Preflight codec dimensions, frame ranges, writable outputs, disk space, and overwrite conflicts.
- [x] EX-07 Make cancel and retry predictable; distinguish completed, partial, and failed outputs.
- [x] EX-08 Resume frame-sequence jobs only when scene and render settings match the completed frames.
- [x] EX-09 Verify frame numbering, first/last frame timing, captions, and audio sync at 24/25/30/60 fps.
- [x] EX-10 Verify HDR/EXR transfer, SDR encodes, color metadata, and transparent frame exports.
- [x] EX-11 Use the same effective exposure, camera overrides, AO, and motion sampling in the export-frame preview and export.
- [x] EX-12 Report output path, frame count, backend, timing, warnings, and failure details per job.
- [ ] EX-13 Produce a deterministic 30-second 1080p reference sequence with cuts, mocap, and subtitles.

## P1 · Make the cinematic workflow dependable

### Editor, inspection, and accessibility
- [x] UI-01 Add editable alpha mode/cutoff, emissive color, baked AO strength, and clearcoat for supported materials.
- [x] UI-02 Add project defaults for SSR, auto-exposure EV bounds, lens dirt, and outlines; show camera/volume precedence.
- [ ] UI-03 Display declared, inherited, overridden, disabled, and unsupported render settings distinctly.
- [ ] UI-04 Audit menu items, hotkeys, panel buttons, and tooltips against their actual commands.
- [ ] UI-05 Persist dock layout and panel size; recover safely after monitor and DPI changes.
- [x] UI-06 Ensure Escape exits camera pilot and restores familiar viewport controls. Native editor checks cover pilot → cut lock → free view, focus precedence, click release, wheel navigation, Frame Selected, and unchanged tracks after reopen (software Vulkan).
- [ ] UI-07 Test picking, outlines, gizmo hit targets, and drag updates with panels docked or floating.
- [ ] UI-08 Add keyboard focus navigation, accessible labels, and visible focus to primary editing flows.
- [ ] UI-09 Check light/dark contrast, 125–200% scaling, long filenames, and narrow windows.
- [ ] UI-10 Unify status, progress, cancellation, errors, and actionable logs across import/bake/export.
- [ ] UI-11 Provide searchable shortcuts, conflict checks, and resettable user keymaps.
- [ ] UI-12 Add fast outliner/content search, filters, and robust multiselect under city-scale loads.

### Character, sequencer, sound
- [ ] AN-01 Retarget VRM 0/1, BVH, FBX, and GLB through measured skeleton compatibility fixtures.
- [ ] AN-02 Preview source and target rest pose, root axes, units, and unmapped bones before import.
- [ ] AN-03 Validate translational root motion through blend, speed change, cycle wrap, and reversal.
- [ ] AN-04 Test planted feet across curbs, slopes, stairs, and clip transitions; report drift in millimeters.
- [ ] AN-05 Verify hand grip constraints through prop motion and release with FK/IK matching and no wrist snap.
- [ ] AN-06 Test independent expression, blink, gaze, jaw, and viseme layers during scrub, play, and export.
- [ ] AN-07 Validate per-finger controls, mirrored poses, and pose library remaps across two distinct skeletons.
- [ ] AN-08 Add usable tangent and curve editing with selection, zoom, and interpolation undo.
- [ ] AN-09 Check shot edits and animation timing with non-integer playback rates and exact frame jumps.
- [ ] AN-10 Verify simulation starts, resets, world colliders, and cached playback at arbitrary seek times.
- [ ] AN-11 Make licensed motion packs searchable and importable while preserving pack attribution.
- [ ] AN-12 Verify waveform seek accuracy, trims, gain/fades, and mixed audio/video timing.
- [ ] AN-13 Produce contact-checked idle-to-mount, turn, hop, and dismount reference shots; document what is baked.

### Lighting, materials, and render quality
- [x] RN-01 Validate white furnace energy conservation across roughness, tint, and IBL modes.
- [ ] RN-02 Compare Cornell Box and Classroom indirect bounce against matched offline renders and perceptual error maps.
- [ ] RN-03 Show room-probe coverage, invalidation, rebake status, and sealed-room leak checks.
- [ ] RN-04 Stabilize contact and soft shadows under moving cameras and animated actors.
- [ ] RN-05 Measure temporal stability on foliage, thin wires, moving silhouettes, and glossy detail.
- [ ] RN-06 Verify alpha cutout silhouettes, mip coverage, shadow casting, and transparent ordering.
- [ ] RN-07 Validate SDR filmic rolloff, white balance, exposure adaptation, and HDR output.
- [ ] RN-08 Match normal, roughness, metallic, AO and emissive maps with known GLTF fixtures.
- [ ] RN-09 Distinguish geometric edges, specular shimmer, shadow aliasing, and texture aliasing in QA.
- [ ] RN-10 Expand and verify volumetric shadows for sun/points; label unsupported light types.
- [ ] RN-11 Validate reflections with off-screen occluders and compare SSR fallback behavior.
- [ ] RN-12 Stress DOF, bloom, motion blur, and fog in motion; publish effective settings in reference captures.
- [ ] RN-13 Keep lighting and post-processing believable on a continuous day-to-night sequence.
- [ ] RN-14 Quantify z-fighting and depth precision in large scenes with near camera movement.

### Asset interchange and large scenes
- [ ] AS-01 Preserve PBR material semantics, tangents, unit conversion and hierarchy across import/export.
- [ ] AS-02 Provide Blender graph-to-PBR bake instructions and validate two materials before batch conversion.
- [ ] AS-03 Report unsupported extensions and exact lost capabilities without rejecting otherwise usable GLB assets.
- [ ] AS-04 Handle embedded lights predictably with explicit import or ignore choices.
- [ ] AS-05 Import a full Bistro-class scene through bounded chunking; report per-chunk triangles and memory.
- [ ] AS-06 Preserve actor/material assignments and edited overrides across asset reimport.
- [ ] AS-07 Detect missing late-loaded textures, broken asset paths, and stale derived caches.
- [ ] AS-08 Package a relocatable project with dependency manifest, credits, and checksum report.
- [ ] AS-09 Validate asynchronous import/cancel and corrupted asset recovery without UI lockups.
- [ ] AS-10 Track original source, license, author credit, and modifications for demo assets.

## P2 · Performance, validation, and shipping

### Hardware and regression gates
- [ ] PF-01 Record P1000 Vulkan and DX12 baseline: p50/p95 frame time, peak VRAM, load, and export throughput.
- [ ] PF-02 Verify adapter selection, no silent iGPU fallback, and visible capability downgrades.
- [ ] PF-03 Record CPU render checks separately; never report them as a hardware FPS benchmark.
- [ ] PF-04 Stress 4 GB VRAM pressure and device loss; confirm the project remains recoverable.
- [ ] PF-05 Measure moving-camera frustum/occlusion culling with stable pixels and draw counts.
- [ ] PF-06 Measure geometry and rig LOD transitions with distance hysteresis and no visible popping.
- [ ] PF-07 Set texture streaming and upload budgets from measured peaks on target hardware.
- [ ] PF-08 Profile city import, timeline scrub latency, shader compilation, and UI responsiveness.
- [ ] PF-09 Add fixed-camera pixel fixtures; use realistic tolerances across backends and document differences.
- [ ] PF-10 Run long mixed-scene playback/export soak tests for memory growth and resource reinitialization.
- [ ] PF-11 Establish supported driver/backend matrix and explicit fallback instructions.

### Distribution and support
- [ ] SH-01 Build reproducible release artifacts with version, commit, and dependency manifest.
- [ ] SH-02 Install and launch on a clean Windows profile without a development toolchain.
- [ ] SH-03 Verify upgrade and rollback preserve project files, preferences, and external libraries.
- [ ] SH-04 Run lint, unit, scene fixture, and packaging checks in CI with useful logs.
  - Windows/Linux editor and MCP test jobs are defined; first hosted run, lint, and packaging checks remain open.
- [ ] SH-05 Add crash-report opt-in and redact local paths/asset names from shareable diagnostics.
- [ ] SH-06 Document limits, hardware tiers, first project, import, sequencer, render, and recovery.
- [ ] SH-07 Ship curated free reference scenes with legal attribution and expected results.
- [ ] SH-08 Review dependencies and notices, importer bounds, script trust, and external path handling.
- [ ] SH-09 Track regressions by reproduction scene, version, severity, and release-blocking status.
- [ ] SH-10 Run clean-room artist acceptance: project → import → pose → sequence → render → reopen/revise.
- [ ] SH-11 Require no known silent data loss, verified backup recovery, and a published hardware test report before calling a build production-ready.

## Iteration order and release evidence

1. **Protect edits and expose existing controls.** TL-01 through TL-04, EX-01 through EX-04, UI-01 and UI-02. This batch does not imply Windows or Quadro acceptance.
2. **Lock down recovery and delivery.** TL-05 through TL-12 and EX-05 through EX-13, with interrupted saves, queue failures, nonzero in/out, and camera-cut fixtures.
3. **Prove the filmmaker workflow.** Run one licensed 30-second scene with contact-checked character motion, dialogue, cuts, matched light and materials, and repeatable export. Track individual AN, RN, and AS issues rather than declaring parity from a reel.
4. **Scale on the target device, then ship.** Run the Windows Vulkan/DX12 hardware matrix, set frame-time/VRAM budgets from those measurements, then require a clean install and artist acceptance run.

For each checked item record **test or fixture → exact scope → result → remaining limits**. A checkbox is not a benchmark. A feature that passes on software Vulkan still needs the relevant Windows/P1000 check. Use the numbered entries above for commits and follow-ups.

### EX-13 · Reference sequence acceptance plan

- Use one small, relocatable set and one licensed character/mocap pair.
  Keep source, author, license, and asset changes in the project manifest.
  Choose the set after an import/reopen check; do not use raw assets whose
  licenses prohibit redistribution in the reference project. First candidates:
  [Poly Haven’s The Shed](https://blog.polyhaven.com/the-shed/) for the set
  and a walk/idle pair from [Universal Animation Library 2](https://quaternius.com/packs/universalanimationlibrary2.html).
  Verify the exact downloads and the separate character license before saving
  a redistributable fixture. Staged prop candidates are the unmodified texture
  and mesh payloads for [Planter Box 01](https://polyhaven.com/a/planter_box_01)
  and [Bench Vice 01](https://polyhaven.com/a/bench_vice_01), repacked as
  self-contained GLBs at 1K. Their source files contain packed occlusion
  imagery but no glTF occlusion binding; keep that distinction visible in QA.
- Target **1920×1080, 24 fps, frames 0–719**. Include a wide shot that
  reveals the lighting and contacts, a tracked walking/stop/turn shot with
  planted feet, and a dialogue close-up with readable captions. Lock camera
  cuts, motion clips, exposure, and seed settings before comparing runs.
  Suggested edit: frames 0–239 show the set and the actor entering; 240–479
  show the actor stopping and turning beside the bench at ground level;
  480–719 cover a line, a look back, and a settled hold.
- Use the same saved queue and adapter for two exports and compare lossless
  PNG frames and exact shot boundaries. Verify the deliverable's decoded
  frame count, 30-second video duration, caption cues, and audio alignment.
  Record GPU model/API, AA and shutter configuration, elapsed time, peak
  VRAM, and any rejected or downgraded setting. Software results are
  separate from a P1000 run.
- Mark the gate complete only when the scene, provenance, reports, and
  rerun are available. A three-shot plan or short smoke render is not
  evidence that a 30-second production export is reliable.

### Pass 01 implementation

- TL-01–TL-04: all touched lanes preflight before any mutation. Camera post keys follow camera/actor retimes, and the editor lists which lanes are excluded. No ripple edit.
- EX-01–EX-04: separate saved viewport and export MSAA settings, custom dimensions, and in-place job edits. An adapter that cannot run requested export MSAA rejects that job; no silent fallback. Exact custom framing is checked with a frame export.
- UI-01–UI-02: advanced imported material overrides and project-wide post defaults. Existing imported asset bytes stay unchanged; project defaults yield to explicit camera/volume overrides. Undo for material edits is a separate production gap.

The first pass is based on `866570b`. The Linux regression suite passed 342 tests (229 opt-in tests excluded from that count). No toolchain or dependency changes are part of the patch. Follow up on protected project saves and recovery first, then run the Windows/P1000 acceptance checks and a matched cut-spanning export with retimed post effects.

Three opt-in software Vulkan checks passed: Dope Sheet collision visibility plus undo/redo/reopen; Material Editor preview and save without rewriting source GLB; custom 122 × 82 PNG export with 4× MSAA enabled and disabled (149 pixels changed on the rotated cube fixture). TL-03 remained open at the end of that pass. Windows and Quadro P1000 verification remain open.

### Pass 02 implementation

- TL-08: One File Per Actor now publishes a complete actor snapshot via the staged scene manifest rather than mutating files the previous save still references. Injected partial-write/storage-full and permission errors retained the last saved level and its actor files; legacy fixed-directory OFPA still opens. Old generations are not pruned automatically.
- TL-11: the project and level open paths offer **Recover as New Level**, **Open Last Save**, and **Cancel**. The copy can be saved repeatedly without replacing the original level or the source autosave. Corrupt recovery input leaves both untouched. Content is shared, and the existing 8 MiB autosave limit remains.
- Saved-project ZIPs include the external actor generations referenced by their pinned saved manifests, not superseded actor files.

- TL-03: a software Vulkan PNG export was pixel-identical on frame 3, before the cut. Retiming the second camera’s bloom changed 2,560 pixels on frame 4 and 2,564 on frame 5, without moving the cut.

Verification scope: Linux cloud regression suite, 347 passed. Physical disk failure or power-loss durability and Windows filesystem/Quadro P1000 validation are not covered by these tests.

Software Vulkan also passed the focused launcher recovery dialog, autosave cadence, and cut-spanning retime checks. The broader outdoor startup smoke test timed out during an unrelated reopen on the initial run; it was not counted as passing.

### Pass 03 implementation

- **TL-05 · Clip transactions.** A speed drag, trim, split, move, or delete is one animation history transaction. History restores the clip selection. In Animation → Clips, Shift-click rows to move or delete a set of clips on one actor as a single edit. Validate the entire group against the timeline and rig before committing. A clip edit without a valid undo snapshot is refused rather than applied silently.
- **TL-06 · Clip validation.** Loading a scene reports invalid clip references, inverted bounds, and unsupported overlaps instead of silently repairing the saved data. Two-way ordered crossfades remain supported.
- **TL-07 · Cut parity.** The test compares the Shot Edit monitor with decoded export frames in a nonzero-start range across a camera cut, including the first frame on the new camera.
- **EX-07 · Queue recovery.** Canceled jobs pause the batch, and completed/pending neighbors stay unchanged. A queue file reopened with a Running job marks it Interrupted. Requeue validates the destination, preserves settings, and restarts from the first requested frame; it does not overwrite old outputs. PNG and EXR publication use the same cleanup path and report Partial if written frames cannot be removed.

Verified: 350 standard Linux tests passed, including cancellation of a stalled encoder process. Four additional software Vulkan/editor checks passed: the actual clip panel and timeline gestures with history, the Shot Edit monitor against a nonzero-start export, and cancel/retry through the render worker. This did not test Windows/P1000 or resumable partial export.

### Pass 04 implementation

- **TL-09 · Compatibility and safe writes.** Legacy cameras with no focus-distance field open with a 10 m default. Older project defaults retain their existing values and default newer fields. Opening is non-destructive; Save refuses to replace a malformed or unsupported manual scene/settings file. A manual scene change detected during staging is preserved.
- **TL-10 · Relink moved project Content.** The project and level open flows can validate a level against missing managed mesh, avatar, and motion files from the project's original Content folder, then restore those exact names without clobbering existing files. Original scene bytes, source asset bytes, actor IDs, and timeline links stay unchanged, so no reference edit needs to be undone. This does not guess renamed files or recover separate WAV, LUT, or HDRI dependencies.
- **TL-12 · Round-trip evidence.** The fixture checks byte-for-byte manifest and owned GLB equality after timeline authoring, Save, Undo, Redo, close, reopen, and Save again, with transform, skeletal, camera cut, and keyed bloom data.
- **Verification:** 354 standard Linux regression tests and two targeted software Vulkan checks (launcher relink and timeline save/undo/reopen) passed. Windows/P1000 are not covered.

### Pass 05 implementation

- **EX-05 · Saved render jobs.** Queue round trips preserve every serialized override, the output path, the inclusive first/last frames, and job order. Unversioned legacy jobs still load; newer unsupported versions are rejected without replacing the current queue. While rendering, the dialog displays the active queued job's format, destination, dimensions, frame range and MSAA. The editor's live Composure stack is not a saved per-job override.
- **EX-06 · Render preflight.** Direct exports and queue jobs share validation for dimensions, sequence bounds, frame rate, shutter samples and EXR passes. The render worker rejects existing destinations (including dangling links) and probes actual writes against the output directory. It checks disk space against uncompressed EXR channel data or a minimum staging allowance for compressed PNG/MP4; compressed size is not guaranteed. GPU limits account for 125% render scale. These checks do not reserve disk space or resume incomplete sequences.
- Reference workflow: [Epic Movie Render Queue](https://dev.epicgames.com/documentation/unreal-engine/movie-render-pipeline-in-unreal-engine); Windows storage check uses [GetDiskFreeSpaceExW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw) for space available to the current user.
- **Verification:** 357 standard Linux tests passed. The editor queue worker rendered a reloaded job with 4× MSAA enabled into exactly three 80×126 PNGs, numbered 0004–0006. Software Vulkan also passed multipass EXR and queue cancel/retry regression checks. The synthetic click harness did not verify the Save/Load buttons themselves; the save/load file path and editor worker were exercised directly. Windows/P1000 remain unverified.

### Pass 06 implementation

- **EX-08 · Safe frame resume.** Opt-in `--mrq QUEUE --resume-frames` publishes complete PNG/EXR images without overwriting while recording frame digests. It verifies the contiguous completed prefix and renders only the missing tail. The signature covers the saved main scene, Content (including external actors), terrain definitions, project/editor settings, LUT, baked caches, render overrides, executable and graphics adapter. Changed inputs, incomplete or altered frames, and pre-existing folders without matching checkpoints cannot be reused.
- **Verification:** 359 standard tests passed. Two additional software Vulkan checks passed: a canceled animated-object sequence resumed after its first frame and matched all three uninterrupted PNG and EXR frames byte-for-byte; a saved queue refused an edited camera and then rendered just the missing frame after the original scene was restored, leaving the first frame untouched. This is a headless saved-project workflow, not a UI or MP4 resume feature. Windows/P1000 and physical power-loss durability were not tested.

### Pass 07 implementation

- **EX-09 · Export timing and captions.** MP4 exports and saved queue jobs accept an optional project-relative UTF-8 SRT. Cues are authored against frame zero of the selected Sequencer or Shot Edit timeline, clipped to the export range, and rebased to start at movie time zero. The movie carries selectable captions, not burned-in text. PNG/EXR still contain no audio or captions.
- **Verification:** 361 standard Linux tests and the full software Vulkan/FFmpeg matrix passed. At 24, 25, 30 and 60 fps, the fixture exported exactly 12 frames numbered 7–18 to PNG/EXR, verified every decoded MP4 video timestamp and duration, detected the frame-11 camera cut, and extracted two correctly timed caption cues, including Telugu text. At each rate, decoded AAC crossed the signal threshold 6 samples (0.125 ms at 48 kHz) after the authored start in this fixture. This is not a general hardware latency benchmark. Windows/P1000 were not tested.
- Reference: [Epic's Subtitles and Closed Captions](https://dev.epicgames.com/documentation/unreal-engine/subtitles-and-closed-captions-plugin-in-unreal-engine). Rust3D's SRT cues are likewise independent of audio, but it does not yet provide a native caption track editor.

### Pass 08 implementation

- **EX-10 · HDR and compositing plates.** EXR can now read the linear half-float render target before display grading, with optional transparent sky and premultiplied coverage. The old display-graded option remains the default. Linear EXR carries Rec.709/sRGB chromaticities and supports 4× MSAA, 125% Render Scale and sampled shutter accumulation. Transparent plates retain scene lighting but omit sky and fog, and reject Water Lake. Linear modes reject fast vector blur and display composites; PNG and MP4 remain opaque.
- **EX-10 · SDR metadata.** MP4 explicitly converts full-range RGB to limited-range BT.709 YCbCr, retains the renderer's sRGB transfer, and records these properties in the coded stream and MP4 color box. Encoder settings alone were not sufficient to preserve primaries and transfer on the Linux FFmpeg build.
- Reference: [Epic Movie Render Queue formats and color output](https://dev.epicgames.com/documentation/unreal-engine/cinematic-render-settings-and-formats-in-unreal-engine) and [FFmpeg filters](https://ffmpeg.org/ffmpeg-filters.html).
- **Verification:** 363 standard Linux tests passed. The software Vulkan/FFmpeg fixture independently decoded EXRs and MP4: peak linear value 4.000 in both frames; background alpha 0, solid alpha 1, and premultiplied edge alpha 0.135 with red 0.540 at 4× MSAA plus 125% scale and four shutter samples. The opaque Half EXR retained its sky and HDR values, the legacy EXR stayed bounded to SDR, and the MP4 recorded limited-range BT.709 plus sRGB transfer. Decoded MP4 mean error against the matching PNG was 3.002/255 per RGB channel (lossy encode, one fixture). P1000/Windows were not exercised.

### PF-05: indirect static batches in motion

- [x] Opt-in GPU frustum, section and distance tests, stable compaction and
  one indirect draw per material per up-to-2,048 candidates. CPU still
  groups by mesh and uploads candidates. See [settings and fallbacks](rendering-and-export.md#experimental-gpu-culling-and-indirect-drawing).
- [ ] Moving-camera depth occlusion, production scene timing and memory profiles.
- [ ] Investigate Intel P630 Vulkan: during the older direct-instancing test
  after the 1x comparisons, Windows logged an access violation in igc64.dll
  31.0.101.2135. This test does not enable indirect draws. It passed on
  Intel DX12, including 4x MSAA. No driver or project defaults were changed.

Run with WGPU_BACKEND=vulkan and again with dx12 on Windows:

    cargo test --locked --bin rust3d indirect_matches_static_batches_in_motion -- --ignored --nocapture

On Quadro P1000, both backends matched CPU-instanced RGBA and triangle
counts in 20/20 comparisons each at 256x160. Readback of indirect arguments
is test-only. Each row below covers the initial view, lateral shift, shift
with a distance limit, completely offscreen and return. Results repeated
with 4x MSAA and screen lighting enabled. Actor-ID mode stayed direct.

| Imported fixture | Candidates | Indirect commands | Triangles drawn per pose |
| --- | ---: | ---: | --- |
| material-panels.glb | 161 | 2 | 450 / 458 / 292 / 0 / 450 |
| triangle.glb | 2113 | 2 | 137 / 138 / 88 / 0 / 137 |

These are correctness fixtures, not FPS benchmarks. Reference:
[Epic visibility and occlusion culling](https://dev.epicgames.com/documentation/en-us/unreal-engine/visibility-and-occlusion-culling-in-unreal-engine).

### GPU instancing follow-up

- **Repeated static meshes.** Enable the optional GPU Instancing switch from Viewport Performance, or save it as a project default. The viewport groups matching geometry and material revisions, writes compact per-instance transform records, and issues one draw per visible material section. Individual actors and editing remain unchanged. Special views, shadow and movie passes, selected objects, skinned meshes, meshes with blended sections, and chunked terrain are not batched.
- **Scope and reference:** this targets the draw submission bottleneck addressed by [Unreal's Instanced Static Mesh component](https://dev.epicgames.com/documentation/unreal-engine/instanced-static-mesh-component-in-unreal-engine). Rust3D uses a native, opt-in viewport path without converting actors to that authoring model. Draw count is not a frame-time claim: the P1000 benchmark and the broader PF items remain open.
- **Verification:** 364 standard tests passed. In software Vulkan with 100 visible objects (including a mesh with two material sections), main-pass draws fell from 180 to 3 with identical images and triangle counts, with and without 4× MSAA. A shifted camera culled some objects and gave 150 → 3 draws with the same pixels. Actor-ID output was unchanged. Windows/P1000 frame time and hardware rendering are not covered.


### Pass 09 implementation

- **EX-11 · Export-frame proof.** Movie Render Queue now offers **Preview Export Frame** for the current settings and **Proof Frame** for saved jobs. It renders only the selected frame without producing output files. It shares the movie capture, shutter policy, display readback, supersampling and compositing. The proof scales for the dialog after capture; the live viewport and framing monitor still use interactive settings. Scene-linear EXR, diagnostic AOVs, audio and soft subtitles are not shown in the proof.
- **EX-11 · Evaluation parity.** Volume spawn windows apply to the main viewport and movie grading. Fast motion vectors now resolve animated cameras on the same dilated time as actor transforms.
- **Verification:** 366 standard Linux tests passed. In software Vulkan, the preview worker and PNG export matched all 24,576 RGBA bytes on each frame 7–9 across a cut, with AO enabled in the job but off in the interactive viewport. The fixture also verifies that the outgoing camera's sampled shutter changes the image and that a blur-disabled incoming camera matches an explicit zero shutter. The separate AO fixture measured 428/482 darkened pixels (one/two shutter samples). Windows/P1000 and live-viewport pixel equivalence are not claimed.
- Reference: [Epic Movie Render Queue image-quality settings](https://dev.epicgames.com/documentation/unreal-engine/cinematic-rendering-image-quality-settings-in-unreal-engine), particularly the separation of interactive previews, spatial sampling, and temporal sampling.


### Pass 10 implementation

- **EX-12 · Last-attempt render reports.** The editor exposes a copyable JSON
  report for the last render and for each queue row. Saving a queue retains
  the report. Headless MRQ saves it with the queue and prints one JSON record
  for each finished attempt. Reports capture destination, successful output
  path, output frame range, elapsed wall time and last stage, adapter/API,
  warnings, and the error chain. They distinguish staged renders, verified
  resume frames and published output. Interrupted or partially rolled-back
  publication does not invent a frame count.
- **Verification:** 369 standard Linux tests passed. Three software Vulkan
  checks passed: a headless two-frame PNG job and a blocked destination
  (0 published, existing file intact); an editor queue report retained
  through save/reload; and a resumed headless job reporting 1 reused,
  1 newly rendered and 2 published frames. A changed saved camera was
  refused against the original checkpoint. No Windows/P1000 timing is
  inferred from these fixtures.
- **EX-13 remains open.** The reference edit and measurement protocol are
  defined, and two CC0 source props have been staged with their maps and
  credits. The 30-second sequence has not been assembled or rendered.
- Workflow reference: [Epic Movie Render Pipeline](https://dev.epicgames.com/documentation/en-us/unreal-engine/movie-render-pipeline-in-unreal-engine).

### SH-04 follow-up: Windows regression coverage

- Fixed a Windows-only dialogue test that did not compile after project-switch recovery gained an argument.
- Local Windows GNU: 368 standard editor tests and 2 MCP tests passed. The opt-in dialogue UI test also passed, including playback, pause, seek, hiding the Sequencer, and project-switch cleanup.
- Two opt-in Movie Render Queue checks passed on Quadro P1000/Vulkan. A blocked job preserved its existing output. A resumed PNG job refused an edited camera, then reused one frame and regenerated the other byte-for-byte once the original scene was restored.
- The Windows/Linux regression workflow is defined but has not run on GitHub. These fixtures are not a performance benchmark and do not close EX-13.

### RN-05 follow-up · soft sunlight while the camera moves

Cinematic live directional lights with a nonzero source size now use fractional
depth comparisons across the PCSS penumbra. The blocker search, shadow map
resolution, spotlight behavior and standard-tier path are unchanged. This targets
quantization at a soft sun edge; it is not motion-vector anti-aliasing.

**Measured:** `cinematic_soft_sun_filter_smooths_camera_motion` ran on Vulkan
llvmpipe at 33 camera positions, with a 256×144 capture and the same 2048²
shadow maps. The tracked edge had 6 → 14 distinct 8-bit luminance values and
the largest adjacent brightness jump fell from 50 to 25 codes. Fully shadowed
and lit endpoints were unchanged (27 and 154), and the standard-tier A/B
sample series was identical. The existing 48-frame railing/slope test at
960×540 passed after the patch: 2.08 mm peak adjacent shadow drift and no
acne on the sampled clear receivers. The slope test was not a paired A/B.
Neither fixture is a Classroom/Cycles comparison or a P1000 frame-rate measure.

**Cost and remaining gate:** The Cinematic penumbra filter can require up to
100 depth comparison reads instead of 25, in addition to the existing blocker
search. Measure its frame time on the P1000 before changing the gameplay default.
RN-05 stays open for moving foliage, thin silhouettes, specular shimmer and a
second matched scene. See Epic's [Virtual Shadow Maps overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/virtual-shadow-maps-in-unreal-engine)
for the distinction between shadow-map quality and other temporal artifacts.

### RN-05 visual follow-up · matched moving Classroom

One 3-second lateral truck now runs on a shared Blender Classroom GLB in both
Rust3D and Cycles. See [reproduction instructions](../tools/classroom-comparison/README.md).
The Rust3D importer retained every nonzero-area triangle; both paths use the
same 48 poses and FOV, with no lens shift or motion blur. A single first-frame
ceiling patch sets the Rust3D comparison display multiplier, which stays fixed
for all frames. The shared portable materials omit native procedural layering
and normal maps. The spotlight has similar geometry but is not photometrically
matched; Rust3D uses constant indirect fill while Cycles traces diffuse bounces.

The shot's most obvious disagreement is lighting distribution: a harder and
brighter spotlight footprint around the teacher's desk and chair legs, and less
bounce detail on the upper back wall and chalkboard in Rust3D. After one fixed
ceiling-patch display scale (0.408× linear), the fixed screen chalkboard crop
averaged 7 vs. 30 median luma codes (Rust3D vs. Cycles, 0–255); the teacher's
desk crop averaged 80 vs. 68. These are screen crops, not calibrated material
or temporal scores. The cause is not isolated by this two-engine comparison.
See [capture data and measurements](../tools/classroom-comparison/baseline-results.json). Next, hold the geometry and light fixed
and run direct-only vs. indirect-light A/Bs at the same exposure; then isolate the
spotlight cone profile. The existing broader temporal-stability gate is still
open. Hardware frame-rate and Quadro P1000 VRAM are not measured by this
software-rendered comparison.

### RN-04/RN-05 follow-up: fractional hard-spotlight shadows

Epic/Cinematic zero-source-radius spotlight shadows interpolate projected
coverage with a 16-tap receiver-plane-corrected PCF rather than snapping a
nine-tap kernel to integer texels. Lower tiers retain nine taps; source-radius
PCSS remains unchanged. No new map, hardware ray tracing or scene-specific
materials. A/B custom shader selection also now propagates to the lazy 4x
MSAA pipeline: without this, test captures with an alternate shader could be
silently identical when MSAA was active.

On Windows/Quadro P1000 Vulkan (582.99), the controlled wall and tilted receiver
fixtures measured 8 -> 95 partial visibility bins in both cases. Shadow-core
area stayed within 3.1% (Epic 1x and Cinematic 4x). Two real mesh environments at
480x270, 4x MSAA and Cinematic confirmed the filter affects visible lighting
without scene edits: Classroom 7,622 / 7,379 changed pixels, Sponza 15,482 /
14,353 of 129,600 pixels across two views. These are difference counts, not
reference accuracy or performance improvements. The source assets, configs,
and exact reproduction steps are in [the benchmark README](../tools/environment-lighting/README.md).
Keep RN-04/RN-05 open: full moving-camera and soft-source blocker-search
stability, sun/spot costs, and reference alignment remain unverified.
Reference: [Epic shadowing properties](https://dev.epicgames.com/documentation/en-us/unreal-engine/shadowing-in-unreal-engine).
### RN-04/RN-05 follow-up: fractional soft-source blocker search

Cinematic soft sunlight and spotlights now blend blocker weights and
linear-distance contributions at fractional texel positions, in addition to
the existing fractional visibility filter. Lit texels do not interpolate
into invented occluders; receiver-plane bias still applies per texel. Fade
vanishing blocker support to avoid a discontinuous transition into full
light. The hard-source paths and lower shadow tiers are unchanged. This is
a bounded PCSS approximation of contact hardening, not ray tracing or
virtual shadow maps.

Native Quadro P1000 / Vulkan 582.99 verification:

- 121 moving camera samples across two overlapping cast shadows. Compared
  with fractional final PCF but integer blocker search, largest adjacent
  green-code step 31 -> 29, sum of absolute second differences 180 -> 160
  (11.1% lower), unchanged full shadow and clear endpoints; lower-tier
  samples identical. The synchronized tiny 256x144 capture took 0.14 s vs
  0.21 s in one run; no production frame-rate claim. Cinematic blocker
  search may use up to 100 depth loads rather than 25.
- Moving slope/rail contact check, 48 frames at 960x540: peak adjacent drift
  1.92 mm, peak absolute rail offset 3.67 mm, no clear-slope darkening.
- Both sun and local spotlight preview/export regression checks passed.
- 12 paired moving-camera poses each in Classroom and Sponza at 480x270,
  4x MSAA, 0.2 m source radius: respectively 6,664-7,561 and 7,132-7,505
  changed pixels per matched frame. Mean absolute linear RGB differences
  across all poses 0.000337 and 0.000120. This confirms the new path runs in
  both imported environments, not that it is closer to ground truth.
- 399 standard tests passed; 264 ignored native/external fixtures, including
  the targeted tests run separately in this pass.

[Reproduction and capture data](../tools/environment-lighting/README.md).
RN-04 and RN-05 remain open: quantified reference alignment, actual animated
casters, temporal foliage and glossy stability, and real workload costs are
not yet validated. Continue with indirect light transport and reflection
accuracy rather than calibrating scene-specific exposure.
Behavior reference: [Epic virtual shadow maps, soft shadows](https://dev.epicgames.com/documentation/unreal-engine/virtual-shadow-maps-in-unreal-engine).

### RN-02/RN-03 follow-up: bounded extended diffuse light transport

An opt-in room-bake setting extends the old two-surface path to four
surface interactions, accumulating emissive, direct-lit diffuse and sky
contributions with albedo-weighted path throughput. Shared bake path for
editor/headless, identical runtime probe format. Cache key changes only
for enabled rooms. Geometry and material edits still invalidate the bake.

In two sealed cavities, the analytical emitted radiance (finite geometric
series) for RGB reflectance (0.5, 0.4, 0.25) and emissive radiance
(0.1, 0.15, 0.2) is (0.15, 0.21, 0.25) at two surface hits, and
(0.1875, 0.2436, 0.265625) at four. Measured four-hit
(0.18743122, 0.24353835, 0.2655999), maximum relative error <0.04%.
Adjacent nonemitting sealed room remains exactly zero, including reflection
cube data. Disabled mode matches the earlier no-option bake byte-for-byte.
Native Details click, cache-key invalidation and save/reopen passed.
400 ordinary tests passed, zero failed.

RN-02/RN-03 stay open: this is static low-resolution probe transport,
not per-pixel GI, dynamic updates, or full offline-reference equivalence.

The matched Cycles comparison was completed on Quadro P1000 Vulkan (582.99),
with the exact shared GLBs, two camera views each, 480x270 / 4x MSAA,
fixed gains across bake variants and a Blender Cycles CPU 96 spp four-diffuse-
bounce OIDN reference. Mean absolute displayed RGB-code error fell from
11.1957 to 11.0747 in Sponza (1.08%) and from 13.3394 to 12.9908 in Classroom
(2.61%). The debug CPU bake times were 69.08 s -> 210.12 s (Sponza) and
42.32 s -> 109.23 s (Classroom). This is a modest measured improvement,
not proof of physically identical light transport. Keep the feature
experimental because coarse probe spatial resolution and approximate
material/light sampling remain.
[Matched environment data](../tools/environment-lighting/extended-bounce-results.json).

### RN-01 completed: shared multiple-scattering probe response

The single-scatter GGX lookup dropped most rough-conductor energy at high
roughness. Use the existing integrated scale/bias table to estimate the lost
energy, recover the broad multiple-scatter contribution from normalized
probe irradiance, and reserve the residual energy for diffuse reflection.
The same 64x64 RG16F table is used by authored HDRI and local room probes,
even with HDRI disabled. Created once per viewport on demand (16 KiB);
no additional passes, cube textures, or cache changes. Clearcoat retains
its existing independently weighted path; analytic sky without a probe
and direct lighting retain their existing models.

Native Quadro P1000, Vulkan 582.99, 4x MSAA, linear RGBA16F, 45 cases
(five roughness values x three view angles x white conductor, tinted
conductor and white dielectric), in each of two constant-radiance probe
modes. Room precedence also checked with a zero-strength HDRI present.
At normal incidence, white conductor:

| Roughness | Previous single scatter (HDRI) | Compensated HDRI | Compensated room |
| --- | ---: | ---: | ---: |
| 0.08 | 1.000000 | 1.000000 | 1.000000 |
| 0.25 | 0.999512 | 1.000000 | 1.000000 |
| 0.50 | 0.916992 | 0.999512 | 1.000000 |
| 0.75 | 0.628906 | 0.999512 | 1.000000 |
| 1.00 | 0.318115 | 0.999512 | 1.000000 |

Across all cases, maximum white energy error and room/HDRI discrepancy
were 0.000488 (0.049%). Tinted conductor retained ordered absorption,
maximum channel 0.840820; no color-to-white normalization. Shared local
probe result did not change when the unrelated HDRI was enabled. Existing
nonuniform two-room color bounce/red-reflection test, HDRI rotation/strength
and restore, and direct spotlight preview/export parity passed;
400 standard tests passed (265 native/external fixtures ignored by default).

This closes the specified IBL white-furnace gate, not overall reflection
accuracy. Nonuniform lighting is still approximated by split-sum and sparse
probe interpolation; off-screen reflection geometry, full GGX direct-light
multiple scattering, translucency, and clearcoat furnace validation remain
outside this check. RN-11 remains open.
References: [Fdez-Aguera, multiple-scattering IBL](https://jcgt.org/published/0008/01/03/),
[Epic physically based materials](https://dev.epicgames.com/documentation/en-us/unreal-engine/physically-based-materials-in-unreal-engine).

### RN-11 follow-up: static depth-corrected probe parallax

Added opt-in radial depth in the centre probe's existing level-zero alpha,
with a v5 cache depth flag and compatibility for v1-v4. The bounded
nearest-depth query refines a bracketed ray crossing, rejects discontinuous
or hidden-shell cases, and falls back to box projection. Fade with
roughness, no extra render passes or textures. Editor/headless share bake,
cache-key invalidation, and saved checkbox.

P1000 Vulkan 582.99, 240x135, 4x MSAA: six analytically aligned camera
positions spanning horizontal and vertical mirrors. Every actual emitting
card vertex was outside the camera frustum. Identical radiance was used
in both probe variants; at the predicted reflected source, old box
projection measured zero red linear radiance, depth correction at least
1.4226. The rough mirror centre (roughness 0.75) was identical between
variants. SSR off/on at the offscreen witness both yielded display RGB
[255, 27, 27], confirming fallback in these two controlled poses.
Mixed v5 cache round trip, invalid depth rejection and native Details
toggle/cache invalidation/save-reopen passed.

RN-11 remains open for more complex static occluders, temporal stability,
actual material-driven screen-space reflections and dynamic reflection
geometry. The P1000 tests establish specific correctness, not full-scene
frame-rate guarantees.
Reference: [Epic reflection captures](https://dev.epicgames.com/documentation/unreal-engine/reflections-captures-in-unreal-engine).

Imported geometry A/B on Quadro P1000 Vulkan, 480x270 / 4x MSAA,
two registered views, identical single-centre/two-surface probes:
Classroom changed 9,831 and 12,737 pixels of 129,600, with mean absolute
display RGB-code error versus the fixed-gain Cycles reference decreasing
13.1081 -> 13.0085 (0.76%). This is a small measured improvement, not
physical equivalence; the reference uses different light transport.
Rough-only Sponza (all material roughness 0.85) was exactly unchanged
in both captures, confirming the roughness bypass on a real mesh.
No changes to asset geometry, material settings, lights or exposure.
Debug CPU centre bakes took 18.88 s (Classroom) and 28.51 s (Sponza).
The v5 disk format adds at most 1,800 bytes per room relative to v1
(or four bytes relative to v4) because it includes prior optional slots;
GPU radiance payload and uniform size are unchanged. Previous 45-case
white furnace and sealed-room native checks passed; 401 ordinary tests
passed, zero failures (266 native/external fixtures ignored by default).
[Recorded real environment result](../tools/environment-lighting/reflection-depth-results.json).

### RN-11 follow-up: higher-detail reflection silhouette

The optional High Detail Reflection Capture setting uses 64px radiance and
radial-depth faces, retaining
the 32px centre diffuse capture and existing spatial diffuse grid.
Mixed-resolution array uploads preserve legacy mip coordinates, including
nearest radial depth. Cache v6 carries per-probe size with strict bounds
checks, legacy v1-v5 reads, and the enabled-only fingerprint upgrade.
A parallel centre capture limits worker count to four without changing
ray order. Existing 32px non-depth rooms and cached legacy modes are not
upgraded until an opted-in bake requests it.

A naive 64px-only upgrade was rejected: the 32px analytic silhouette's
10,208 mismatched pixels became 11,173. Doubling the bounded depth steps,
tightening the crossing tolerance with texel size and rejecting the
foreground-as-wall fallback reduced errors to 4,736 across the same
six native horizontal/vertical mirror views (53.6% fewer). Aggregate
intersection-over-union rose from 0.7314 to 0.8636. Both mixed 32/64
native witness checks saw zero difference in the 32px probe. All six
off-screen marker centres, the roughness bypass, and SSR fallback still
passed. The final bake path isolates the original diffuse coefficients
so increased glossy resolution does not silently relight the scene.

Reference: [Epic reflection capture resolution](https://dev.epicgames.com/documentation/unreal-engine/rendering-settings-in-the-unreal-engine-project-settings).
RN-11 remains open for robust dynamic/SSR geometry, temporal aliasing,
thin silhouette disocclusion and representative performance.

Final imported-scene run isolated centre diffuse coefficients (identical
to the 32px bake). With identical source assets, camera, lights and fixed
display gains, Sponza mean reference error was essentially unchanged
17.4330 -> 17.4292; high-detail depth/box variants were byte identical
because every surface is rough. Classroom global mean error increased
13.0085 -> 13.2280 (1.69%). This confirms the analytic silhouette improvement
does not imply better whole-image fidelity across all assets. Therefore
64px is a separate opt-in checkbox, and existing 32px depth mode keeps its
exact cache identity. Final CPU bakes 47.54 s Sponza, 27.79 s Classroom,
versus previous 28.51 s / 18.88 s. No GPU FPS claim. The native Details option, save/reopen and 32px key
restoration passed. Mixed-resolution cache rejection, parallel ray order,
sealed-room probe behavior and all 403 ordinary tests passed.

[Recorded native and analytic results](../tools/environment-lighting/reflection-resolution-results.json).

### RN-11 follow-up: screen-space camera geometry and sampled export

The display shader now reconstructs actual view coordinates using the camera's
vertical half extent or FOV, gate aspect and origin, orthographic depth and
per-sample NDC jitter. SSR uses side-selected depth tangents, a bounded
48-step march, seven crossing refinements, thickness rejection and an edge
fade; misses keep the existing forward shading. SSGI shares the corrected
position and camera-facing normal reconstruction. Both run for each SDR movie
shutter sample, instead of disappearing when the sample count exceeds one.
Raw scene-linear output still excludes display-stage effects by design.

Native Quadro P1000 Vulkan 582.99, analytic visible red-card reflection on a
black plane: five camera/gate configurations, 3,238 expected positive pixels.
Old preview found 88 (2.7%); corrected preview finds 2,915 (90.0%) with 172
false positives vs 365 before. Four-sample export finds 3,026 (93.5%) vs zero
before. Per-configuration thresholds and untouched letterbox pixels are gated
by the native regression test. The geometry fixture is not a photorealistic
scene or a material-accuracy test.

Classroom (606,026 triangles) and Sponza (227,326 triangles) confirmed both
SSR and SSGI active in preview and four-sample SDR export at two fixed camera
poses each, 480x270, 4x MSAA. See [measurements](../tools/environment-lighting/screen-space-results.json)
and the two `screen-space-*.json` inputs for `native_classroom_motion_capture`.
These on/off counts are not Cycles accuracy or FPS measurements. RN-11 stays
open: the forward renderer still lacks a per-pixel specular/roughness and
shading-normal G-buffer for SSR; Max Roughness currently does not gate the
trace. Further work must also address thin/transparent surfaces, temporal
stability, and performance at production resolutions.

### RN-11 follow-up: material-aware SSR

The existing **SSR Max Roughness** controls now fade and reject reflection
rays using the visible PBR material, including the green metallic-roughness
texture channel, wetness and normal variance where the beauty path uses it.
A separate, lazy single-sampled RGBA16F surface + Depth32F pass replays the
same visible opaque/instanced/transparent draw ranges, with actual UVs,
alpha-style coverage and the shared normal-map tangent frame. It stores an
octahedral view normal, perceptual roughness and achromatic F0 computed from
base color and the metallic factor/blue texture channel. Center depth must
agree with beauty depth before tracing. Cutout holes preserve the underlying
receiver; visible blend overlays, authored unlit and legacy non-PBR geometry
are not SSR receivers. The existing probe/HDRI contribution survives misses.
At zero strength or roughness limit the pass is skipped and only 1x1 dummy
bindings remain. One extra geometry pass costs 12 bytes per output pixel
(~23.7 MiB at 1920x1080), regardless of MSAA. Actual performance remains unmeasured.

Quadro P1000 native tests: the camera-projection fixture still achieves
~90% preview coverage. A split roughness texture gives 417 polished / 0
matte changed pixels at the default threshold, 437 / 0 with 4x MSAA, and
438 / 0 or 463 / 0 in sampled export. Raising Max Roughness to 1 restores
509/527 matte pixels in this deliberate test. Normal-map tilt redirected
1117 pixels and metal increased the red contribution sum from 7465 to 41304
with the same unlit base-color fixture. Zero threshold, cutouts, unlit and
blend suppression were checked against matching images.

Classroom preview changed 8,456/7,889 pixels instead of 37,656/34,689 in
the prior depth-only SSR test, and both of Sponza's rough-only frames were
byte-identical with SSR on/off, in preview and four-sample export. SSGI counts
are unchanged. See [measurements](../tools/environment-lighting/screen-space-material-results.json).
These are effect isolation tests, not a Cycles comparison or photorealism score.
RN-11 remains open: the current single-ray display blend uses scalar Fresnel,
not separate RGB specular replacement or a stochastic rough-lobe integration;
clearcoat, true transparent/water reflections and moving temporal stability
remain separate work. Reference: [Epic reflection settings](https://dev.epicgames.com/documentation/unreal-engine/post-process-effects-in-unreal-engine).

### RN-11 follow-up: replace only directional specular energy

The optional surface pass now stores RGB directional response and exposed RGB
single-scatter fallback separately. The display trace uses
`color + confidence * (hitRadiance * response - fallback)` instead of mixing
into the entire shaded pixel. The renderer shares its existing split-sum IBL
single-scatter term and analytic fallback with the auxiliary pass, leaving
SH diffuse, broad multiple scattering, direct highlights, emission and coat
contribution intact. Receiver AO, base-layer coat attenuation, selection and
fog transmission scale the replacement; exposure is not applied a second time.
The roughness threshold rejects before expensive probe reconstruction.
Two extra RGBA16F attachments make enabled SSR's single-sample surface/depth
allocation 28 bytes/pixel (~55.4 MiB at 1080p); disabled SSR retains only tiny
bindings and skips the pass. Frame-time and VRAM pressure remain unmeasured.

Native P1000: 480 analytic interior reflection pixels were tested with a
constant grey probe and two unlit cards. Equal-radiance screen hits preserved
all 480 pixels within one display code; black hits matched a reference with
only the cube zeroed (same diffuse SH) in all 480 pixels within two codes.
Summed maximum-channel error against that reference: 4,198 -> 4 in preview,
4,201 -> 4 with sampled movie export. Existing geometry, roughness mapping,
normal and transparency checks pass. White furnace 45 cases still retain
maximum white energy error 0.000488 in both supported probe sources.

Two imported environments at 480x270, 4x MSAA and four shutter samples pass,
including an additional matched Classroom capture with its room bake.
Sponza's rough surfaces remain unchanged with SSR enabled. Twenty raw HDR,
SSR-disabled and SSGI-only frames from the direct Classroom/Sponza runs are
byte-identical to the prior revision. See [recorded measurements](../tools/environment-lighting/screen-space-specular-results.json).
This verifies composition and regression behavior, not an engine-wide image
accuracy score. Remaining RN-11 work: multiple rays or depth-aware rough-lobe
reconstruction, temporal quality, offscreen dynamic reflections, coat/water
and transparent surfaces, and integrating SSR earlier than display blur.

### RN-11 follow-up: rough reflection reconstruction

Screen hits now have a bounded, deterministic 13-position cone-footprint
filter. Perceptual roughness squared, ray travel, and the projected hit
footprint determine the radius (maximum 12 pixels). Near-mirror receivers
retain the original sharp path. Bilinear source taps must agree with the
local reconstructed hit plane; clipped or depth-incompatible samples lower
confidence so the existing probe supplies missing energy. With 4x MSAA, a
one-pixel depth-discontinuity guard rejects potentially mixed source colors.
The filter adds no full-size texture or additional pass, but has extra
per-hit depth/color sampling cost. This is a bounded single-hit
reconstruction, not a full GGX ray distribution or temporal denoiser.

Native P1000 test, 12 camera positions, 797 interior reflection pixels:
roughness 0.07 and 0.45 previously had identical mirror-like stripe detail.
The new rough result has spatial variation 305,576 -> 17,580 (94.2% lower)
and temporal second-difference sum 107,654 -> 61,526 (42.8% lower).
Mirror statistics are unchanged; decoded linear red sum is 274.09 versus
275.96 for the mirror (0.68% difference). The first filter had 83
cross-depth green-contaminated MSAA shutter pixels; the added guard leaves
zero in 231 checked edge pixels both in preview and four-sample 4x MSAA
export, while red contribution remains visible. Reproduction:
`rough_ssr_filters_reflected_detail_without_cross_depth_bleed` (optionally
set `RUST3D_ROUGH_SSR_QA` to a fresh output folder for PNG witnesses).

Native Classroom, Classroom with room bake, and Sponza pass at 480x270,
4x MSAA and four shutter samples. Thirty raw HDR / SSR-off / SSGI-only
captures are byte-identical to the preceding revision; rough-only Sponza
still shows no SSR contribution at the default limit. See [results](../tools/environment-lighting/screen-space-rough-filter-results.json).
Aggregate capture timing includes all variants and readbacks, not GPU-only
performance. Existing projection and specular isolation checks pass.
Remaining RN-11: actual multisample rough-direction integration and temporal
reprojection/history rejection, dynamic offscreen coverage, robust thin
transparency/clearcoat/water, and proper pre-lens composition.

### RN-11 follow-up: subpixel mirror motion stability

The refined raster depth crossing is now corrected to its local hit plane,
only when the correction is bounded to 1.5 projected pixels and the new
sample agrees with the original depth plane. Near-mirror hits use
fractional, depth-checked bilinear reconstruction instead of integer texel
loads. Two local reflected-ray differentials (camera ray -> receiver plane
-> reflected ray -> hit plane) estimate the actual pixel footprint. For
minified sharp reflections, a bounded 2x2 sample footprint reduces aliasing
without applying the rough-material cone to a mirror. Directional probe
replacement retains sample coverage so rejected depth layers fall back.
No history buffer, additional full-resolution target or pass was added.

Native P1000, 797 pixels and 12 poses: mirror stripe spatial variation
305,576 -> 277,479; camera-motion second-difference sum 107,654 -> 102,838
(4.5% lower). For a stationary camera and moving rigid striped source,
107,668 -> 102,857 (4.5%) at 1x, and 53,994 -> 33,410 (38.1%) at 4x MSAA.
Both moving-source paths reproduce the exact original frame after a cut
and seek. Near-mirror linear red sum changes by 0.24%; rough reconstruction
is essentially unchanged (temporal 61,526 -> 61,666). The depth-edge test has
zero green pollution in 231 tested pixels, for both mirror and rough
surfaces in 1x preview and sampled 4x MSAA export. The five projection
witnesses preserve coverage exactly and all 480 specular-isolation pixels
still pass in preview and export; offscreen probe witnesses unchanged.

Classroom, baked Classroom and Sponza at 480x270, 4x MSAA and four shutter
samples pass; all 30 raw / SSR-off / SSGI-only captures remain identical to
the preceding build. See [results](../tools/environment-lighting/screen-space-subpixel-results.json).
This is limited spatial reconstruction measured over motion, not general
history-based TAA, character-motion validation or UE5 parity. The larger
remaining quality work is true temporal reprojection with rejection,
physically sampled rough directions, dynamic offscreen coverage, and
higher-density GI. Reference: [Epic anti-aliasing documentation](https://dev.epicgames.com/documentation/unreal-engine/anti-aliasing-and-upscaling-in-unreal-engine).

### RN-05 / RN-11 baseline: opt-in camera-only TAA (superseded below)

**Project Settings → Rendering → Default Viewport → Anti-Aliasing Method →
Temporal AA (moving camera, experimental)**, or enable Temporal AA and its
moving-camera option under Viewport Scalability / Visibility & Anti-Aliasing.
Legacy projects retain their stationary four-sample mode. Hide the editor
grid to use reprojection in the main viewport; insets/animation previews and
movie export retain their previous sampling paths.

The history pass reprojects current depth into the previous jittered camera,
compares per-tap linear world depth, rejects disocclusion, clips history to
the current 3x3 RGB range and resolves exposed HDR before lens/display effects.
A conservative depth-tested mask rejects visible blended geometry and its
one-pixel neighborhood, including the next frame's disocclusion. Static
opaque sections still reuse history in scenes with glass. Authored camera
cut markers, discontinuous timeline seeks, large camera jumps, actor/material
or light changes, and incompatible render settings invalidate history.
Skinned meshes, grid, lake/particle/rain modes fall back to stationary AA.
There are no per-object motion vectors yet. SSR and post effects evaluate
from the current depth and temporally resolved beauty; this is not a dedicated
SSR history filter or temporal upscaler. Static views settle after eight
samples; disabling frees history. Ping-pong HDR/R32F plus R8 mask cost 25
bytes/pixel (~49.4 MiB at 1080p). One fullscreen pass/copy and an extra
mask draw only when translucent sections exist; no GPU FPS claim yet.

Native Quadro P1000: 20 moving-camera stripe frames reduced the sum of
absolute temporal second differences from 4,468,320 to 1,585,296 (64.5%).
History reused 19/20 frames. All 336 checked opaque and 336 checked glass
background disocclusion pixels had zero red contamination. Explicit nearby
cut, large cut and rigid actor change reset history; stationary AA, capture
isolation and saved opt-in setting passed. The imported 16-frame matched
camera paths reuse history on 15/16 frames in Classroom and Sponza. Total
RGB second differences improve by 7.9% in Classroom and 1.2% in Sponza; the
difference is a motion proxy, not an accuracy score. Initial Classroom
fallback exposed four blend materials, motivating the rejection mask.
Four raw comparison frames remain byte-identical with the mode off.
See [measurements](../tools/environment-lighting/moving-taa-results.json)
and the two `moving-taa-*.json` native capture inputs. 404 regressions passed.
Remaining work includes per-object and skinned motion vectors, confidence
for view-dependent shading, real performance measurement, camera cut tests
through more interactive editor paths and production temporal filtering.
Reference: [Epic temporal reconstruction](https://dev.epicgames.com/documentation/unreal-engine/temporal-super-resolution-in-unreal-engine).

### RN-05 baseline: rigid-object temporal reprojection (extended below)

The existing experimental viewport mode now uses previous rigid transforms,
not camera motion alone. The depth-equal identity pass replays exactly the
visible opaque beauty draw list, including texture alpha tests. Batched
draw rows map back to original instance indices. Each current surface point
is mapped into its previous rigid transform, then previous camera space;
each history tap must match both linear depth and canonical identity.
Visible blended coverage still rejects history. A fixed camera avoids
whole-scene jitter while rigid actors move, preventing static background
shimmer observed in the first Sponza run. Camera motion and stationary
settling retain jitter. The experimental mode is still opt-in, with no
movie export change.

Native P1000 Vulkan: the 20-frame translating/rotating stripe witness
reduced temporal second differences from 4,485,894 to 598,357 (86.7%).
No red contamination in 336 moving-object disocclusions or 56 near-coplanar
edge pixels. Six frames with two static instanced copies and an independent
mover were byte-identical with or without batching (2 vs 3 beauty draws);
an invisible coplanar alpha-cutout did not overwrite identity.
Camera-only stripe/glass/cut results remain valid.

With a fixed camera and an independently moving striped test card placed
in the unchanged imported Classroom and Sponza environments, respectively,
the 16-frame full-image RGB temporal second differences improved
40,826,520 to 9,573,016 (76.6%) and 16,097,372 to 2,501,263 (84.5%).
Central test-card regions improved 77.7% and 85.8%. Each reused history on
15/16 frames. This is a temporal-change proxy, not a photorealism or
ground-truth accuracy score. The original moving-camera paths retain their
previous measured totals; four raw captures with the option off match the
published build exactly. See [measurements](../tools/environment-lighting/rigid-taa-results.json).

Additional R32Uint identity targets cost 12 bytes/pixel (37 total, about
73 MiB at 1080p) plus an 80-byte row per current draw-instance record and
one depth-equal pass. Adapter storage/attachment limits are guarded.
Repeated mesh movement still resets history because persistent actor
identities are not yet supplied by the renderer; distinct rigid meshes
can move. Skinned/deforming geometry, moving reflections and shadow
transport, fast disocclusion, camera plus actor motion across more dynamic
scenes, and measured viewport frame time/VRAM remain open. No temporal
upscaling or UE5 parity claim.

Reference: [Epic temporal reconstruction](https://dev.epicgames.com/documentation/unreal-engine/temporal-super-resolution-in-unreal-engine).

### RN-05 follow-up: temporal reprojection for CPU/GPU deformed meshes

The experimental viewport AA mode now retains stable topology identity for
posed variants while their ordinary mesh revision still invalidates shadow
and render caches. It copies the actual last rendered vertex buffer after
the resolve, not the most recent intermediate pose evaluation. Previous
local vertex positions are perspective-interpolated over the current
depth-equal triangle with the original material alpha test. The resolve
transforms that position by the previous actor matrix and camera, requiring
matching object identity and linear depth. A missing/unsupported snapshot
rejects only those deformed pixels; other opaque objects still reuse
history. For unchanged poses the rigid path is retained.

On Quadro P1000 Vulkan, the 20-frame stripe shear witness improved identical
CPU and GPU skinning second differences from 1,030,080 to 207,816 (79.8%).
The independent GPU morph witness improved 776,736 to 168,680 (78.3%).
An imported two-joint GLB animated 15 pose steps, with 1,116 changed pixels;
the local 127,434-vertex VRM arm/head/expression test reused previous
deformed geometry on 15/16 poses and changed 846 endpoint pixels. The actual
VRM full-frame second differences improved modestly, 957,884 to 938,319
(2.0%), not the stripe test's result. 56 near-coplanar disocclusion edge
pixels had no red contamination despite two intermediate pose evaluations.
The unavailable-snapshot fallback, explicit cut and disabling/releasing
history were checked.

The independent GPU-skinned witness in the unchanged Classroom and Sponza
scenes at 480x270 reduced full-frame RGB second differences from
20,257,061 to 4,169,377 (79.4%) and 8,288,536 to 1,356,256 (83.6%);
the central witness regions improved 81.1% and 84.8% respectively. Both
reuse 15/16 previous poses. Moving-camera-only totals were unchanged;
four raw comparison frames matched the published baseline byte-for-byte.
This is a temporal-change proxy, not a ground-truth accuracy rating.
See [measurements](../tools/environment-lighting/deformed-taa-results.json).

The optional deformation pass requires a renderable/sampled RGBA32Float
position target and four vertex buffers. It adds 16 bytes/pixel (53 total,
about 105 MiB at 1080p) and at most 64 MiB of last-rendered vertex snapshots.
The VRM fixture requires about 4.4 MiB of vertex snapshot storage.
Disabled/non-deformed views release the full-sized deformation resources;
no movie export change. No frame-rate claim. More work remains on
persistent actor IDs for moving repeated meshes, dynamic shadow and
reflection history, character motion under moving cameras, temporal
upscaling and GPU performance. Reference: [Epic temporal reconstruction](https://dev.epicgames.com/documentation/unreal-engine/temporal-super-resolution-in-unreal-engine).

### RN-04 / RN-05 follow-up: moving-shadow reactive history

The opt-in animated-object viewport TAA mode now retains a four-channel
visibility signature from the actual lit beauty fragment (selected live
directional, selected live spotlight, baked visibility and combined light
visibility including contact shadows). MRT writes the signal alongside the
HDR color without evaluating shadow maps a second time. The resolve
reprojects it using the same depth/identity-validated taps and tracks its
accumulated value with the color blend. Visibility disagreement reduces
history weight between 0.035 and 0.17, so existing depth/identity matches
cannot preserve an outdated cast shadow. Blended coverage still rejects
history locally. Four-channel RGBA8 history and current signal add 12
bytes/pixel, about 23.7 MiB at 1080p, only on a supported lit viewport with
live shadow tracking; no added shadow rendering pass. Adapter texture and
attachment limits are checked.

The first version reduced shadow trail error but worsened camera-only
shimmer on static geometry. The final version records visibility on static
frames but applies rejection only when instance transform/mesh revisions
change, plus an eight-render settling tail. This preserves camera-only
AA. Ordinary capture, stationary AA, MSAA and movie export do not use
this extra target. Existing lighting edits/camera cuts still invalidate
history.

Native Quadro P1000 Vulkan, fixed camera and 20 independently moving
casters: compare legacy and reactive TAA against fresh unjittered 1x
renders of identical frames. On the wall receiver, directional red-channel
absolute error 443,116 to 40,736 (90.8% lower) and spotlight on a tilted
receiver 760,982 to 364,781 (52.1% lower); both dark and bright trails
improved. The first beauty frame was identical, and stopping the caster
retained the settling tail. The prior unlit camera/rigid/disocclusion and
deformed-model pathways retain their existing behavior.

On the unchanged 606,026-triangle Classroom and 227,326-triangle Sponza
assets, a moving geometric blocker in the original spotlight beam was
checked against fresh per-frame reference renders at 480x270; excluding
the entire projected blocker envelope, full RGB absolute receiver error
fell 390,540 to 303,462 (22.3%) and 1,931,829 to 518,213 (73.2%).
Camera-only static geometry captures: all 32 reprojected frames matched
the preceding baseline byte-for-byte after motion gating. Four raw HDR
frames with TAA off also matched. See [measurements](../tools/environment-lighting/shadow-taa-results.json).
This is error relative to the same engine's fresh shading, not a
path-traced ground truth or universal visual quality score. The change
reduces temporal lighting trails; it does not improve raw shadow
resolution, add a moving light's temporal history, denoise fog or add a
ray-traced reflection. Contact-only motion, more error cases, real
frame-time/VRAM measurement and dynamic reflection/GI history remain open.

Reference: [Epic shadowing](https://dev.epicgames.com/documentation/unreal-engine/shadowing-in-unreal-engine) and [temporal reconstruction](https://dev.epicgames.com/documentation/unreal-engine/temporal-super-resolution-in-unreal-engine).


### RN-11 follow-up: reactive reflected-source radiance in animated TAA

Screen-space reflection rays now read both the current linear HDR beauty and
its reprojected resolve when animated geometry has changed. The previous
color estimate corresponds to visible source geometry, not to the reflected
ray's motion; stale source color could smear or dim moving reflections.
After the existing depth-plane acceptance, each radiance tap compares the
relative RGB difference and blends toward the current source between 4% and
20% disagreement, with an 85% cap. The cap preserves some AA: an uncapped
version increased temporal second differences beyond fresh 1x shading.
The gate uses transform/mesh revisions and an eight-render settling tail;
static camera motion, stationary AA, MSAA, movie export and SSR-off behavior
retain their existing paths. No additional full-resolution texture, ray or
geometry pass is required: the current HDR target remains available until
the display pass reads the existing resolved history, then the normal
history-to-HDR copy runs. This is a reactive source-tap filter, not a
standalone reprojected reflection buffer or an off-screen ray tracer.

On Quadro P1000 Vulkan, 20 matched frames at 200x120 (819 analytic reflected
pixels, fixed camera, independently moving striped source), red-channel
absolute error against fresh same-engine shading fell 157,783 to 30,015
(81.0%) for a mirror, and 47,650 to 6,689 (86.0%) for a rough receiver.
Temporal second difference remained below unfiltered direct shading
(263,286 vs 289,345 mirror and 172,368 vs 181,844 rough), but higher than
the excessively smoothed legacy history; this is an accuracy/stability
tradeoff, not a claim to eliminate shimmer. The existing SSR different-depth
edge test continued to show zero green contamination in preview and movie.

In Classroom and Sponza, unchanged imported assets and lighting were
rendered with an independently moving test source and polished witness.
16 frames each, 480x270; 3,183 and 1,340 analytic reflection pixels:
absolute red-channel error fell 246,758 to 45,818 (81.4%) and 165,032 to
30,883 (81.3%). Both temporal second differences remained below fresh 1x
shading. All 32 camera-only baseline frames and four scene-linear TAA-off
frames matched byte-for-byte; eight SSR-off dynamic frames and eight
SSR-on raw HDR dynamic frames also matched legacy TAA exactly. These are
controlled reflection witnesses, not claims for the original classroom
material's reflection accuracy. [Measurements](../tools/environment-lighting/reflection-taa-results.json).
RN-11 remains open for true rough-direction integration, reflection hit
motion/disocclusion history, dynamic offscreen geometry and frame time.
Reference: [Epic reflection controls](https://dev.epicgames.com/documentation/unreal-engine/post-process-effects-in-unreal-engine#reflections).


### RN-02 / RN-03 follow-up: bounded screen-space diffuse transport

The former eight-tap SSGI gather normalized by the accepted weights, so one
bright sample could add almost its full color irrespective of coverage, and
it accepted the invisible backside of a visible source plane. The new
screen-space gather uses both receiver and depth-reconstructed source
hemisphere cosines; estimates source area by the projected disk footprint
at hit depth with bounded camera foreshortening; weights by inverse squared
separation; limits each tap to 0.25 and total support to one; smoothly fades
the distance limit; and rejects samples outside the camera gate rather than
clamping and repeating border pixels. Three intermediate depth checks reject
near-depth blockers; large depth gaps remain ambiguous and off-screen
geometry is unavailable. This is conservative one-bounce transport with the
same strength/radius controls, not full dynamic GI. Existing projects with
SSGI enabled will see a deliberately smaller, less halo-prone contribution.
There is no added full-resolution target or geometry pass, but additional
depth reads have not been profiled. Receiver diffuse material response,
transparent sources and true off-screen/multi-bounce transport remain open.

Native Quadro P1000 Vulkan, 200x128: on 3,198 non-source receiver pixels the
parallel backside red contribution fell from 303,738 display code units to
zero. A tilted source that faces the receiver still added 22,627 units
(legacy 304,482 on 3,218 pixels); reducing its area gave 1,716 units (legacy
66,960 on 3,710 pixels). These are controlled display contribution measures,
not a calibrated radiometric error or complete light-leak test.

Two matched views each of Classroom (606,026 triangles), Sponza (227,326
triangles), and baked Classroom: SSGI strength 0.25, default radius 12 px,
4x MSAA and four shutter samples in movie export. Geometry-aware GI still
changed 3,916–8,179 pixels in preview and 4,034–7,544 pixels in movie
(>2 display codes). The old large halos around lamps, bulletin boards,
furniture and columns are reduced; total absolute display contribution is
much lower, so this fix must not be interpreted as adding stronger GI.
All 30 GI-disabled/SSR-only/raw HDR captures equal the previous files
byte-for-byte; standard regressions and native display grade test pass.
See [measurements](../tools/environment-lighting/ssgi-geometry-results.json).
Reference: [Epic screen-space global illumination](https://dev.epicgames.com/documentation/unreal-engine/screen-space-global-illumination).

### RN-02 / RN-03 follow-up: diffuse receiver response

SSGI now multiplies bounded incident bounce by a linear RGB receiver response,
rather than adding the same radiance to black, metal and white materials.
The optional center-sampled material replay uses base color texture/factor
and vertex color, metallic (including the glTF blue channel), material AO,
clearcoat attenuation, weather tint/wetness and fog transmission. Its diffuse
factor uses a conservative dielectric 0.96; this is not a complete
angle-dependent BRDF. Plain and procedural terrain meshes receive their
diffuse base color. Alpha masks keep holes, visible blended overlays and
authored unlit materials reject opaque diffuse bounce, and resolved foreground
depth must agree with the receiver. The geometric source/receiver facing
test remains unchanged. No new authoring controls or source asset changes.

GI alone allocates RGBA8 plus shared center depth (8 bytes/pixel, ~15.8 MiB
at 1080p); SSR alone stays 28 bytes/pixel, both share one draw-list replay and
32 bytes/pixel. Neither allocates full-size material targets when disabled
or rendering raw scene-linear output. GPU frame-time impact is unmeasured.

Native Quadro P1000 Vulkan (200x128, radius 40 px, strength 1, unlit beauty
for material isolation): 1x preview red contribution sums were 2776 for a
gray dielectric and 1445 for a dark dielectric; black, cyan base-color map,
fully metallic, fully occluded (AO map) and authored unlit all reached zero.
A metallic-factor-one surface with blue channel zero matched the dielectric
exactly. Cutout holes preserved the underlying render byte-for-byte; visible
glass suppressed the opaque bounce. Results also passed 4x MSAA preview and
four-sample SDR shutter export, plus the combined SSR/GI pass on a rough
receiver. The source-facing and display-grade witnesses still pass.

Matched two-view Classroom, Sponza and baked Classroom (480x270, strength
0.25, radius 12 px, 4x MSAA): 644-1215 preview and 622-935 movie pixels still
changed by more than two codes, but the earlier overly uniform rebound is
further reduced. All 30 GI-disabled, SSR-only and raw HDR captures remained
byte-identical. 404 regular regressions passed. These are isolation tests,
not proof of increased overall photorealism. Dynamic off-screen transport,
mapped receiver normals, source diffuse/specular separation and temporal
stability of the actual bounce gather remain open.
See [measurements](../tools/environment-lighting/ssgi-material-results.json)
and [Epic material inputs](https://dev.epicgames.com/documentation/unreal-engine/material-inputs-in-unreal-engine).

### RN-03 follow-up: experimental light-space spotlight bounce

Screen-only indirect lighting cannot recover a source that is outside the
camera. The optional **Spotlight Bounce (Experimental)** intensity uses a
separate 64x64 first-hit diffuse-material/depth capture from the selected
shadow-casting spotlight, reusing the posed mesh draw infrastructure but
culling in the light frustum instead of the camera frustum. Material RGB,
metallic and alpha cutouts participate; authored unlit and fully metallic
surfaces remain occluders but produce no diffuse bounce. Light pose and
mesh revisions invalidate capture; camera/exposure and lamp power/color
update transport parameters without needing a new geometry capture.
Sixteen fixed stratified source patches reconstruct positions, geometric
source normals, area and spotlight attenuation. Both hemispheres, bounded
projected solid angle, an eight-metre support cap and diffuse receiver
response constrain the contribution. Visible sources are skipped when
screen-space GI is also enabled. The new control defaults off, works in
project defaults, camera overrides and volume blending, shares the SDR
shutter path, and is suppressed with an active room bake to avoid duplicate
transport. Raw HDR output still intentionally excludes this display effect.

Depth evidence from camera and light alone leaked through a divider outside
the primary receiver region. The bounded segment test now intersects up to
48 actual triangles from small opaque static meshes, selected in stable
light-distance order, rejecting endpoints. Masked, blended, rigged and
deformed meshes do not enter the exact set; complex surfaces still use
incomplete depth evidence. This is not a full-scene BVH or general
light-leak solution. Capped quadrature can miss small patches and moving
occluders beyond the selected set; source normal maps, multiple dynamic
lights, sun bounce, emissive and multi-bounce transport remain open.

Native Quadro P1000 Vulkan, 200x128 controlled test, source wall never visible
to camera: positive red receiver difference 79,071 SDR code units with red
source, zero red and 79,071 green with green source, and zero increment with
black source. Reducing light power 8 to 2 gave 24,956 red units. Without
exact small-mesh intersections the divider leaked 70,810 red units; with
them the divider contribution is zero. Four-sample 4x MSAA movie confirms
the same behavior (79,078 red/green, low power 24,971, divider zero).
Direct images are identical for the hidden red/green/black sources.

Two matched camera views each of Classroom and Sponza at 480x270, strength
0.25, 4x MSAA, four SDR shutter samples: Classroom mean absolute display
difference 1.91-2.30 code units and Sponza 0.24-0.26, with nonzero preview
and export contribution. Baked Classroom is byte-identical on/off; all 18
disabled and raw images match the previous engine. These are contribution
tests, not a calibrated match to Cycles. In one warm Classroom view
render+readback was 27.19 ms off and 35.05 ms on (four samples 95.15/112.15 ms).
First activation included pipeline creation (~948 ms), so no 1080p FPS or
VRAM claim is justified. 404 standard tests pass plus native witnesses.
See [measurements](../tools/environment-lighting/spot-bounce-results.json).
References: [Epic Lumen technical details](https://dev.epicgames.com/documentation/unreal-engine/lumen-technical-details-in-unreal-engine)
and [Reflective Shadow Maps](https://users.soe.ucsc.edu/~pang/160/s13/proposal/mijallen/proposal/media/p203-dachsbacher.pdf).

### RN-03 follow-up: rigid-mesh indirect visibility accelerator

Replace the previous 48-triangle list with a texture-packed, stackless
per-mesh bounding-volume hierarchy (BVH). Opaque rigid geometry contributes
actual local-space triangles, including opaque primitives of mixed-material
GLBs; masked/blended primitives and deformed/rigged variants remain excluded
from exact traversal. The CPU captures positions for individually bounded
meshes and sorts triangle centroids into eight-triangle leaves. Preorder
nodes store subtree escape indices, and the RGBA32F atlas is independent of
camera/light transform. Up to 64 rigid instances share trees across
copies; their inverse model-view matrices are updated without repacking when
actors move. A one-million-unique-triangle budget and a 384-node-visit
shared segment budget limit work; an exhausted visit budget rejects unknown
bounce rather than leaking it. Depth evidence from both views remains a
fallback for geometry excluded from exact traversal. For known depth
blockers, the depth checks now precede tree traversal; per-instance
reciprocals replace per-node division. Output resize preserves the light
capture and atlas; disabling the feature releases the large GPU atlas,
although its CPU packed cache can be reused on re-enable.

Native Quadro P1000 Vulkan, same controlled camera and hidden wall as the
previous witness. Subdividing the opaque divider into 2,048 triangles (well
beyond 48) reduces positive red display contribution from 79,071 to 2 in
preview and 79,078 to zero in four-sample movie. Moving that rigid divider
away restores exactly 79,071/79,078 without a hierarchy rebuild (6->6
preview, 12->12 movie); resizing also keeps the cache. The original
red/green/black, low-power and small-divider checks remain valid. CPU
preorder packing covers every triangle exactly once with contained bounds.

Matched actual Classroom and Sponza assets, two camera views, 480x270,
strength 0.25, 4x MSAA and four SDR shutter samples. Classroom traced
578,686 opaque triangles (33.81 MiB resident atlas); Sponza 227,326 (12.41
MiB). One geometry build each across toggles and viewpoint changes. In
Classroom the first view's total absolute SDR bounce difference decreases
from 744,327 to 445,291 codes; in Sponza from 100,753 to 76,396. These
measures show less unoccluded contribution, not path-tracer error.
All 18 disabled/raw captures remain byte-exact from the previous engine;
baked Classroom is still byte-identical with the setting on/off. Reordering
depth tests and changing the slab check preserves all 12 initial-BVH
enabled captures byte-exact. Full standard suite: 405 passed.

The performance cost remains significant: warm Classroom view 1 measured
147.05 ms preview / 519.83 ms for four samples including render, readback and
atlas re-upload on activation (initial BVH 156.78 / 554.11 ms).
Corresponding Sponza figures are 74.16 / 272.34 ms. First Classroom
activation includes a ~3.08 s CPU build, upload and pipeline setup.
This mode remains opt-in, not production real-time on P1000. Next work:
lower-resolution geometry-aware indirect gather and edge-safe upsampling,
a broader acceleration budget, masked/deformed occluders, multi-light and
offscreen source coverage; do not claim Lumen parity. See
[measurements](../tools/environment-lighting/spot-bvh-results.json) and
[Epic's software ray-tracing reference](https://dev.epicgames.com/documentation/unreal-engine/lumen-technical-details-in-unreal-engine).

### RN-03 follow-up: half-resolution indirect gather

The expensive experimental single-spotlight BVH bounce can now trace at
half width and height, keeping direct shading, base colors, depth, SSR and
the final display at full resolution. A quarter-pixel-count RGBA16Float
target stores exposed incident light (not lit surface color) and a packed
5+5-bit octahedral geometric normal plus validity. Reconstruction matches
the original pixel's material-depth record, geometric depth plane, nearby
world position and normal. It uses normalized bilinear weights where
supported, extends to a 3x3 compatible-neighbor search for thin geometry,
and runs a full trace only when no compatible sample exists. At large
same-surface visibility contrast, a conservative darker compatible sample
reduces bright bleeding at the expense of some edge darkening. Receiver
response is still evaluated at full resolution, so material transitions
do not inherit unrelated diffuse reflectance. The half gather consumes
approximately 2 bytes per full-resolution pixel (~3.96 MiB at 1080p)
and is allocated only when enabled. The new **Spotlight Bounce Full
Resolution** checkbox in project defaults and camera/volume overrides
retains the previous exact path; half resolution is the default when
experimental spotlight bounce is enabled. Raw HDR and room-bake exclusions
remain in place; preview and every SDR shutter sample share the new pass.

Native Quadro P1000 Vulkan fixture: full/half hidden-wall RGB(A) difference
sums 211 preview and 251 four-sample export at 200x128, peak one code.
The dense-divider leakage remains zero for half preview/movie; moving
the divider away restores the light. The thin bright foreground depth-edge
witness peaks at one display code; 232 black foreground pixels exactly
match full resolution. The existing material-aware SSGI native check,
405 ordinary regressions and non-test application check pass.

Matched Classroom and Sponza, 480x270, strength 0.25, 4x MSAA:
warming both modes before timing (forced render and CPU readback),
mean preview wall times are 148.13 -> 105.69 ms Classroom (-28.65%) and
72.04 -> 52.28 ms Sponza (-27.43%). Four-sample SDR movie means are
511.63 -> 363.84 ms (-28.88%) and 274.98 -> 207.43 ms (-24.57%).
These are render+readback times at this resolution, not GPU FPS or 4K
performance. Initial conservative full-trace repairs gave only minor savings;
compatible-neighbor reconstruction reduced those repairs. The existing SSGI material witness retains its measured contributions;
all 30 previous spotlight off/full/raw captures match byte-identically. Baked
Classroom is unchanged, with no half target allocated.

Full-vs-half mean absolute SDR code error 0.034-0.059 Classroom and
0.006-0.009 Sponza across fixed preview/movie captures, p95 zero; maximum
localized difference 33 codes (Classroom) and 7 (Sponza). Twelve matched
moving camera poses in each environment have mean 0.0515 and 0.0089 codes
of half-vs-full difference. Temporal second-difference sums of the
spotlight increment (subtracting off frames) are 5,495,843 -> 5,436,627
Classroom and 1,159,223 -> 1,159,797 Sponza: no meaningful increase in
this limited movement test, but no claim of general temporal stability.
The exact full mode remains appropriate for inspection and final-quality
thin features. Native P1000 full scene bounce remains costly; next steps
are trace-free display reconstruction/adaptive repair scheduling and
temporal reuse. See [measurements](../tools/environment-lighting/spot-half-results.json)
and [Epic Lumen performance reference](https://dev.epicgames.com/documentation/unreal-engine/lumen-performance-guide-for-unreal-engine).

### RN-03 follow-up: surface-area BVH construction

A separate full-resolution reconstructed contribution texture did not improve
timings consistently, cost another 8 bytes/pixel, and added quantization;
the experiment was discarded. Instead the ray-occlusion acceleration structure
now chooses a bounded 12-bin surface-area partition across all three centroid
axes, with median fallback for degenerate/imbalanced splits. Non-root leaves
retain at least four triangles (at most eight), preserving the conservative
atlas allocation and exact packed integer addressing. The 384-node per-ray
fail-closed budget, material eligibility, shader intersection and half-resolution
reconstruction are unchanged. A new CPU test verifies that uneven clusters
separate and the atlas bound holds for 1 to 512 triangles.

On Quadro P1000 Vulkan, same Classroom and Sponza inputs, 480x270, 4x MSAA,
strength 0.25, warmed render plus CPU readback:
- Classroom full preview 148.13 -> 68.85 ms (-53.5%); half 105.69 -> 54.77
  ms (-48.2%). Four-sample full/half 511.62 -> 247.07 and 363.84 -> 203.72 ms.
- Sponza full preview 72.04 -> 43.35 ms (-39.8%); half 52.28 -> 35.86
  ms (-31.4%). Four-sample full/half 274.98 -> 166.57 and 207.43 -> 141.03 ms.

Atlas allocation changes from 33.81 to 32.56 MiB Classroom and 12.41 to
12.78 MiB Sponza; one build per mesh across repeated views. This does not
measure cold-build cost or 1080p frame rate. Native controlled hidden-source,
dense-divider, moving occluder, thin-depth-edge and raw-capture results
match the previous algorithm. All 24 moving off frames, twelve fixed off
frames and six raw frames are byte-identical; the baked-room captures stay
byte-identical with the spotlight feature disabled/enabled. Twelve moving
poses per scene give new full-vs-half code MAE 0.0570 and 0.0080 (p95 zero).
The full-quality bounce increment is higher (first fixed view +15.1% and
+9.6% respectively), consistent with fewer budget-rejected visibility rays;
this is not an independent proof of GI correctness. Absolute temporal
second-difference sums increase with the larger lighting contribution
(Classroom 5.50M -> 5.98M, Sponza 1.16M -> 1.21M); investigate temporal
stability and matched offline lighting before claiming a visual improvement.
Remaining production gaps include dynamic multi-light transport, masked and
deformed occluders, offscreen reflections and temporal reuse. See the
[matched measurements](../tools/environment-lighting/spot-sah-results.json).

### RN-03 follow-up: optional dense light-space sources

The 4×4 light-space grid can miss a narrow off-camera reflector.
**Spotlight Bounce Dense Sources** uses an 8×8 staggered pattern and
averages reflectance over the centre and up to four taps subject to alpha,
depth, distance and local plane checks. It reuses the 64×64 light capture
and per-ray BVH budget. This can cost four times as many visibility rays
plus extra texture fetches. The default remains off. 4/8/16-sample movies
repeat four strata inside each output frame; no feedback across cuts.

Previous Linux software Vulkan comparison (Mesa 25.0.7, 160×90, 4× MSAA,
0.25 strength, two preview/movie poses, twelve moving preview poses per
scene): standard -> dense affected 163 -> 3,642 Sponza and 108 -> 133
Playset pixels by more than two SDR codes in the first preview. In
the earlier dense implementation all 50 legacy Sponza outputs matched
d5c346c. Absolute RGB second-difference sums of the bounce increment
rose 140,952 -> 402,314 and 15,646 -> 27,521 respectively while total
absolute increments rose 109,364 -> 673,078 and 19,357 -> 28,201.
These numbers include parallax and changes in coverage; they do not
prove a reduction in flicker. The bright Playset fixture clips highlights;
at one tenth power it failed the original >2-code movie check. Do not
increase light intensity just to satisfy a display-space threshold.
See [the capture guide](../tools/environment-lighting/README.md#dense-spotlight-sources-and-dim-light-diagnostics).

### Separate the spotlight signal from display conversion

The editor now has a **Spotlight Bounce (32×)** buffer view. The shader
uses the active Lit geometry and receiver response with a zero base, then
applies a fixed gain without grading; this is not the finished picture.
Static viewport reuse distinguishes inspection from Lit. Movie readbacks
from the controlled test matched with or without inspection. The narrow
strip witness retained 0 vs 15,548 summed green codes. The new audit
compares the linear shutter buffer before tone mapping with the same
shutter's SDR output. Neither capture changes light intensity. See
[Epic's before-tonemapping reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/post-process-materials-in-unreal-engine).

Cloud software Vulkan, 160×90, 4× MSAA, four accumulated samples, strength
0.25. Counts below are pixels with positive RGB change in the half-float
shutter buffer, then pixels with a change in the delivered sRGB frame:

| Scene and spotlight power input | Pose | Standard linear / SDR | Dense linear / SDR |
|---|---:|---:|---:|
| Playset 5 | 0 | 346 / 148 | 664 / 217 |
| Playset 5 | 1 | 335 / 131 | 710 / 224 |
| Sponza 550 | 0 | 8,993 / 1,166 | 11,740 / 5,146 |
| Sponza 550 | 1 | 8,605 / 1,055 | 11,816 / 4,722 |
| Playset 50 | 0 | 389 / 281 | 1,197 / 360 |
| Playset 50 | 1 | 378 / 276 | 1,232 / 358 |

Dim Playset dense pose 0: 447 of 664 positive linear changes landed on
the same SDR code. None exceeded two codes; the original visibility test
therefore still fails even though bounce is present. The display path
includes grading and quantization. This A/B cannot isolate either one,
or count light below half-float precision. No global gain or threshold
adjustment. Next: evaluate low-signal temporal stability on moving shots
before choosing a display treatment. Hardware timing and matched offline
accuracy remain open.

### RN-03: Dense movie receiver edges

A first experiment rotating the sampled receiver within each 2×2 cell
worsened the mean absolute temporal reconstruction error in both scenes.
It was rejected. Instead, dense half-resolution SDR movies with 4, 8 or
16 samples now evaluate the original full trace for the current pixel
when the bilinear neighborhood is incomplete or the local RGB spread
exceeds both 0.001 and half the local peak. Uniform regions still use the
existing gather. This targets changes in support at depth and visibility
boundaries, not direct-shadow filtering. The cost is additional per-pixel
tracing, potentially substantial in a detailed view. No new texture or
history buffer. Default 16-source sampling, single-sample preview, full
resolution, baked lighting and raw HDR retain their prior paths.

[Matched motion test](../tools/environment-lighting/README.md#matched-camera-motion-residuals)
and [measurements](../tools/environment-lighting/spot-motion-results.json).
Errors are relative to the same renderer tracing all receivers; they
exclude motion shared with that reference, not just visible flicker.
Compare [Epic's temporal stability discussion](https://dev.epicgames.com/documentation/en-us/unreal-engine/temporal-super-resolution-in-unreal-engine)
for context. This change is spatial, not temporal upscaling.

On Linux software Vulkan, 160×90, 4× MSAA and 4 movie samples, temporal
mean absolute SDR residual fell from 0.04191 to 0.01324 codes in Sponza
and from 0.001779 to 0.000238 in Playset. Corresponding pre-grade errors
fell 69.8% and 81.9%. Every return pose matched its first render and all
72 control files matched across the two experiments. These small absolute
errors measure reconstruction only. No inference about P1000 cost or
motion artifacts shared by the full-resolution path.

### RN-03: remove false depth vetoes on dense rigid-mesh bounce

The five-step camera and light depth tests could reject valid indirect
paths merely because something lay in front of a point along the path.
For Dense Sources, when the atlas covers all submitted instances and their
opaque triangles, test the actual receiver-to-source segment instead.
Keep the prior conservative depth checks when the atlas is partial,
including masked/deformed/over-budget cases or landscape surfaces. This
does not change the direct light, exposure, default 16-source setting,
or traversal budget. Traversal still fails closed on budget exhaustion.
Bypassing early depth rejection can cost extra BVH work.

A controlled 200×128 Vulkan test placed an opaque strip in front of a
projected segment without touching it. The 16-pixel patch had a summed
red increment of 80 with no blocker, 0 under the old veto, and 80 with
complete visibility. A strip actually crossing the ray bundle reduced
it to 0. Omitting the strip from the atlas explicitly retained the legacy
fallback. On 800×450 viewport pairs using the motion-test presets, the
inspection pass changed by more than two codes at 5,101 Playset and 8,258
Sponza pixels, but the ordinary Lit view changed by that amount at only
0 and 36 pixels respectively. Inspection gain is 32×; this is local
visibility correction, not a large global lighting change. Recheck GPU
cost and real-world thin blockers before recommending this for gameplay.

### RN-03: control how far a spotlight reflection travels

The old fixed reach started fading at 5.2 m and stopped at 8 m even if
the lamp had much more range. **Spotlight Bounce Reach (m)** now accepts
1–32 m, still capped by the light's range. It defaults to 8 m and is
omitted from project defaults at that setting. Camera and volume overrides
are optional. For longer segments the BVH endpoint tolerance stops growing
at 8 cm instead of ignoring up to 32 cm. No change to the direct pass,
source sample count, or exposure. An extra uniform vector costs 16 bytes;
longer visibility rays can be slower. This is still single bounce.

The hidden wall test moved the reflector more than 8 m from the sampled
patch. At 24 m reach, the summed red increment went from zero to 156,160
in preview and 156,686 in the four-sample movie. Adding a divider or
limiting lamp range to 8 m returned the increment to zero.

[Cloud software Vulkan comparison](../tools/environment-lighting/README.md#reflected-light-distance),
Sponza, fixed 1800 input, 0.25 strength, 800×450, 4× MSAA. Changing only
reach from 8 to 24 m raised average far-wall RGB from 40.229 to 40.574 of
255. The floor changed from 166.112 to 166.130. In the isolated 32× view
the wall changed from 20.004 to 30.401. Extended reach restores a missing
path but does not by itself make the wall look much brighter. All 26
small-scene Playset files remained byte-identical. Broad diffuse skylight
and additional reflected paths still need separate validation.
The default 8 m setting also reproduced all 14 Sponza control files exactly.

### RN-03: optional second diffuse bounce for spotlights

A small light-space pass evaluates incident light at each source patch,
using the same phased sample positions, surface normals, attenuation,
solid-angle weights and visibility checks as the main gather. The final
receiver adds this incident term through the second patch's diffuse
response. No loop over pairs per screen pixel, no history and no extra
exposure or strength multiplier. The relay target is 4×4 or 8×8 RGBA16F
(128 or 512 bytes of texel data before allocation overhead). The extra
pass visits at most 256 or 4,096 source pairs per sample. It is disabled
by default, including for old projects, and released when disabled, baked
or capturing raw linear output. This is bounded transport within one
spotlight's surface capture, not arbitrary hidden-surface GI or Lumen.
[Related UE reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/lumen-global-illumination-and-reflections-in-unreal-engine).

Cloud software Vulkan, Mesa llvmpipe 25.0.7. In a red/white corner the
extra patch contribution summed to [6021,0,0] preview and [5228,0,0]
four-sample SDR codes. Blackening the relay erased the difference.
Repeated captures and toggling back to one bounce matched. A 16-source
pass used a 4×4 target; turning off bounce and rendering raw released it.

[Matched test](../tools/environment-lighting/README.md#secondary-spotlight-transport):
160×90 moving shutters, three poses plus exact repeated start in both
environments. First-pose linear increases appeared at 10,464 Sponza and
407 Playset pixels, but only 625 and 23 pixels brightened in SDR.
At 800×450, the largest Lit change was one display code in both scenes.
The Sponza far-wall mean moved only 40.5743 → 40.5795. A small number
of pixels decreased (177 Sponza and 76 Playset in Lit); the existing
contrast-sensitive receiver reconstruction is not monotone. These are
signal checks, not proof of visual accuracy. Don't add gain to disguise
the small effect. Sky visibility and transport from surfaces absent in
the spotlight map remain open. No physical GPU timing claim.

### RN-03: hemisphere-aware sky visibility at the first reflector

The prior estimator sampled the entire cosine disk with 16 rays shared
with local transport. A wall could spend roughly half of those directions
below the horizon. The new one maps 32 sky-only samples into the fraction
above it, with analytic weight (1 + normal.y) / 2 for a unit normal.
This is exact for unblocked uniform sky. The existing secondary sequence
for local direct sources, emission and further bounces is unchanged. When
sky input is zero the extra rays are skipped. Nonzero skylight requires a
rebake; no new probe payload, material field or runtime GPU pass.
[Sky lighting reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/sky-lights-in-unreal-engine).

[Matched cloud check](../tools/environment-lighting/README.md#baked-sky-visibility),
[measurements](../tools/environment-lighting/sky-visibility-results.json):
mean linear RGB error vs a separate 256-direction check fell on both
poses in both scenes. Sponza 0.00010218 → 0.00005010; Playset 0.000000885
→ 0.00000000777 (tiny to begin with). Sponza's worst individual channel
error **increased** from 0.000458 to 0.000835. This is not an offline
path tracer comparison and doesn't establish a visible improvement at
normal exposure. Sponza baking took 22.6 vs 33.1 s in one concurrent
debug run, not a release benchmark. Both opening poses reproduced exactly.
Tests include 84 unblocked surface orientations, an exterior roof that
keeps a sealed room dark, existing cache invalidation and native UI
save/reopen. Thin openings and highly localized sky occlusion remain
limited by the fixed directional pattern and low probe density.

### RN-03: reduce coherent skylight error near openings

The fixed projected disk improved the average but missed the same
directions at every nearby reflector. Room lighting now interleaves 16
deterministic disk patterns across a 4×4 probe tile. Each texel still
traces at most 32 sky rays. The tile covers 512 radial and azimuthal
strata, **not** 512 rays per point. This improves integration over
smooth surfaces but nearby hits may have different visibility. It does
not increase probe density or guarantee less noise in sharp reflections.
Rebuild Room Lighting for nonzero baked sky. No change to direct light,
exposure, sky-disabled cache keys, runtime shader or GPU buffers.

[Two-scene check](../tools/environment-lighting/README.md#baked-sky-visibility)
against the same 256-ray sky-only integration check, not a path tracer:
[linear RGB measurements](../tools/environment-lighting/sky-visibility-results.json)
on Linux software Vulkan, 320×180, two poses and an exact opening repeat.
At fixed ray count Sponza mean absolute error fell 0.00005010 → 0.00000621
and peak channel error fell 0.0008354 → 0.0000610. Playset's peak stayed
0.0002441; mean error **increased** from 7.77e-9 to 4.68e-8 (122 of
345,600 channel samples differed from the reference, previously 30).
Absolute changes are small; no perceptual, hardware speed or FPS claim.
Tests also cover thin screen occlusion with analytically known visibility,
open slopes, blocked skylight, and stable 16/32/64-pixel cube addressing
in serial and parallel capture.

### RN-03: parallel CPU capture for room bakes

Previously the regular centre probe and the eight spatial captures
traced rays serially. Depth-enabled reflection captures divided a cube
into static chunks, so expensive interior directions could end up on
one worker. All these room captures now share 64-ray tiles among at
most four CPUs including the bake thread. A worker writes only its own
slice. Projection, mip filtering and all sums keep the same order.
Single-lane and small (<16px) captures stay serial. Image-based environment
map conversion is unchanged. No new settings, cache version or GPU work.

[Reproduction and parity check](../tools/environment-lighting/README.md#cpu-room-bake-parity-and-timing)
against 875eade, with only the test cache dump added to the baseline.
One matched run per build after warm-up, Linux debug test profile on a
9-logical-CPU cloud host. CPU bake time includes geometry preparation
and filtering but not cache writes, renderer initialization or readback.

| Scene | Original | Tiled | Cache and 12 linear frames |
| --- | ---: | ---: | --- |
| Playset, 64px reflection depth + spatial | 3.14 s | 1.88 s | identical |
| Sponza, 32px without depth + spatial | 75.17 s | 21.60 s | identical |

Both full caches and all 24 matching 320×180 RGBA16F frames compared
byte for byte on Mesa llvmpipe Vulkan. The no-baked-diffuse and
no-room-reflections captures differ from the fully lit versions in both
scenes, so the comparisons exercised the affected paths. The opening
pose also reproduced exactly after the second pose. These timings
describe CPU baking, not realtime rendering speed, release performance
or results on Windows/P1000. This is not a change in lighting quality.

### RN-03: decorrelate local indirect lighting between probe texels

The 16 local rays at coplanar hits used to point in identical directions.
A narrow lit surface could fall between those directions everywhere.
Room lighting now permutes radial and angular sub-bins in each 4×4 tile
and gives the optional longer paths distinct continuation seeds. Each
point still traces 16 local samples, not 256. A tile spans 256 bins in
each dimension. Direct lighting, projected sky, exposure, GPU passes and
cache layout are unchanged. Rebuild Room Lighting: old derived caches
are invalidated because the local estimator changed. Scene data is not
rewritten.

An analytic test places a red reflector spanning 0.20 radians between
fixed directions. The fixed gather returned zero. The new tile average
is within one sample (1/256) of the expected 0.20/(2π) incident red
and adds no green or blue. Existing sealed-partition, emissive cavity
and open/blocked sky checks still pass.

[Native A/B method](../tools/environment-lighting/README.md#local-diffuse-bounce-sampling)
and [measurements](../tools/environment-lighting/local-bounce-results.json):
on cloud software Vulkan, Sponza mean absolute linear RGB error against
a separate 128-ray disk fell 0.00025661 → 0.00011534 (55%); RMSE fell
61%. Playset **regressed** on both poses: mean error rose 0.000000837 →
0.000004738. Peak error was unchanged on each scene. Both opening poses
repeated exactly. These are small absolute differences, not a visible
realism score. The reference still uses the same probe and materials;
sparse bright emitters and glossy reflections need further validation.
The two-pose comparison does not validate extended paths in real scenes.

### RN-03: respect metalness textures in baked indirect light

The Playset investigation found two distinct problems. In a temporary
diagnostic on 698862e, disabling only the secondary hit's emitted
radiance made fixed and tiled agree exactly with the 1,024-ray check.
With it enabled their mean absolute errors were 9.01e-7 and 5.09e-6.
This traced the original discrepancy to sampling emissive geometry.
It did **not** prove the rest of the room received correct bounce:
both the baker and reference ignored packed metalness maps. Four
Playset materials used scalar 1 with a map. Two of those maps were
entirely nonmetallic in blue, yet neither material returned any diffuse
light from the baker.

The CPU baker now multiplies the scalar by linear blue at the metalness
slot's interpolated UV, with authored tiling and wrap. It borrows the
mesh UVs instead of copying arrays into every triangle. Only affected
materials add a cache signature marker. Rebuild Room Lighting for
affected scenes. Direct lights, exposure, mesh files, emission and the
runtime shader were not edited. This is diffuse transport, not a new
rough specular integrator.

[Method](../tools/environment-lighting/README.md#material-aware-bounce-check)
and [measurements](../tools/environment-lighting/metallic-bounce-results.json):
in two cloud Vulkan Playset poses, against one corrected 1,024-ray
reference, mean absolute linear RGB error went from 0.005066 to
0.0001134 for the same 16-ray tiled pattern. With maps active, the
fixed 16-ray comparison scored 0.000474. The nine Sponza captures
(two poses plus opening repeat, three variants) matched 698862e
byte-for-byte. This comparison uses the same engine, not a path tracer.
It does not resolve all variance from small bright emitters, and is
not a visual-quality percentage or a Windows GPU benchmark.

### RN-03: target small HDR emitters in baked diffuse transport

A 16-ray cosine gather can miss a small luminous panel completely. The
baker now builds an area × peak-emission distribution for each room's
overlapping triangles with an authored emission channel above 1. It
uses up to eight additional directions per first reflector and combines
the two sampling methods with the balance heuristic. Only emission at
the secondary hit is weighted: the same ray's reflected light, longer
paths, direct lighting, sky, exposure and grading retain their normal
weights. The first visible triangle must be the selected source, with
the same room exit and alpha mask as other rays. No change to GPU passes
or serialized scene fields. Rebuild Room Lighting for scenes with HDR
emitters. No targeting rays are launched for an empty distribution.

[Analytic and native checks](../tools/environment-lighting/README.md#guided-emissive-bounce):
a 4 cm square at 1 m, red radiance 16, contributed zero across a
4×4 tile before. It now yields 0.0081362 (analytic 0.0081444). A 2 m
square at the same distance yielded 8.8215 (analytic 8.8660). A solid
blocker, a fully cut-out source, an emitter behind the surface and one
outside the volume each returned zero.

[Matched native measurements](../tools/environment-lighting/guided-emission-results.json):
Playset's mean absolute linear RGB error relative to a 1,024-ray
cosine-only check fell from 0.00011343 to 0.00006092 (46%).
RMSE fell 39%; peak channel error stayed 0.0625. Both poses improved,
and the opening pose reproduced exactly. In this concurrent debug run
the Playset CPU bake took 1.98 s before and 2.54 s with targeting; this
is not a release speed estimate. The Sponza control had no qualifying
HDR emitter and gave byte-identical previous and guided captures.
All renders used Linux llvmpipe Vulkan at 320×180, not a P1000.
These small absolute errors compare two estimates in Rust3D, not live
footage or a path tracer. Textured sources use their authored peak
rather than the actual luminous area for selection; tiny bright islands
on large dark triangles and deeper paths can still be undersampled.

References: [Epic's emissive lighting discussion](https://dev.epicgames.com/documentation/en-us/unreal-engine/lumen-global-illumination-and-reflections-in-unreal-engine)
and [PBRT's multiple importance sampling discussion](https://pbr-book.org/4ed/Monte_Carlo_Integration/Improving_Efficiency).

### RN-03: filter material textures at baked room hits

Room lighting used one nearest texel even when the visible material
requested smooth magnification. The CPU baker now follows the point
sample's level-zero magnification mode: interpolate four neighbouring
texels for linear filtering, address each tap with the correct axis
wrap and retain the nearest path for nearest samplers. Base and emission
RGB decode through the engine's sRGB conversion before interpolation;
alpha coverage and metallic blue stay linear. Cutout visibility uses
that same filtered alpha. Only affected materials mark old room caches
for rebuilding. The viewport shader, emission strength and exposure are
unchanged. No mip-level estimation, anisotropy or screen derivatives
are implied for these CPU rays.

[Native verification](../tools/environment-lighting/README.md#room-texture-filtering)
on Mesa llvmpipe Vulkan: in 15 controlled mip-zero UV cases across clamp,
repeat and mirror, the largest absolute linear RGB mismatch to an unlit
GPU material fell from 0.5 to 0.0006923 or less. The two-pose Playset
A/B changed 13,264 of 115,200 pixels at 320×180, with mean absolute
linear RGB change 0.00001614. Sponza has no maps and all three images
were byte-identical. Both scenes reproduced the opening pose exactly.
These are checks of sampling consistency, not scene-wide accuracy
or a visual score. No Windows hardware or performance claim.

### RN-03: keep the two faces of a divider distinct

Spatial room lighting interpolated visibility across both sides of a
thin wall. The shader now smoothly rejects cell centres behind the
receiving triangle over a quarter cell and renormalizes the remaining
weights. The plane is transformed into the non-cubic grid's coordinate
system. Material normal maps still steer the lighting lobe, not which
side of the wall to sample. No new texture, rays, cache version or
rebake is required. Legacy probes without visibility are unchanged.

[Receiver-side checks](../tools/environment-lighting/README.md#receiver-side-visibility)
on software Vulkan (Mesa 25.0.7 llvmpipe, LLVM 19.1.7):

- Both faces of the wall at x = −0.1, 0, +0.1 m matched their one-sided
  controls at half precision. Worst linear red error was 0.24561 before
  and zero after. On the dark face at −0.1 m, 0.26367 became 0.01833.
- Sponza: visibility MAE across 30,376 links fell 0.16787 → 0.15144.
  Visible-link error fell 0.60024 → 0.44884; **blocked-link error rose**
  0.08357 → 0.09346. The coarse grid can still admit light around
  complex occluders. Playset: 8,288 links, overall 0.06975 → 0.06608,
  blocked 0.25089 → 0.24456, visible 0.04436 → 0.04106.
- Native 320×180, 4× MSAA, two views plus a repeat, same sky and direct
  lights. Removing either baked diffuse or visibility gave byte-identical
  controls, as did the room caches and repeated views. Full-frame mean
  absolute linear RGB **change**, not reference error: 0.000120 Sponza
  (peak 0.00465), 0.000380 Playset (peak 0.44263).

This checks opaque partitions, not every wall angle, empty-cell fallback
or moving occluder. Track the Sponza blocked-link regression separately;
a lower average does not establish leak-free GI. Windows GPU cost and
moving-camera visual acceptance remain open.

### RN-03: suppress mixed-cell leaks without discarding open paths

An upper cell can see over a divider even when the receiver below it
cannot. After receiver-side interpolation, spatial room lighting now
smooths fractional visibility and reduces uncertain contributions from
behind the geometric plane. A fully visible probe keeps its original
support. The fallback uses the unfiltered support too, so suppressing
weak paths does not by itself switch the shader back to unoccluded light.
The change uses the same grid, cache, eight probes and pass count.
No extra runtime rays, rebake, direct-light or exposure change.

[Checks against b3569c6](../tools/environment-lighting/README.md#receiver-side-visibility)
on software Vulkan (Mesa 25.0.7 llvmpipe, LLVM 19.1.7). Native mixed-wall
excess linear red fell from 0.012192 to 0.000641 (94.7% less leakage in
this controlled case). The original six full-divider samples still matched
their same-side controls. The near/mid/far spatial gradient test passed.

Mean absolute error of the CPU visibility estimate against geometry rays,
before final lighting weights (lower is better):

| Scene / ray origin | Links | Blocked | Visible | All |
| --- | ---: | --- | --- | --- |
| Sponza centre | 30,376 | 0.09346 → 0.07782 | 0.44884 → 0.43504 | 0.15144 → 0.13610 |
| Sponza offset | 30,632 | 0.09648 → 0.07985 | 0.42129 → 0.40773 | 0.15038 → 0.13425 |
| Playset centre | 8,288 | 0.24456 → 0.23420 | 0.04106 → 0.03428 | 0.06608 → 0.05886 |
| Playset offset | 8,520 | 0.28154 → 0.27347 | 0.03697 → 0.03028 | 0.06571 → 0.05885 |

The centre Sponza blocked result also beats the pre-divider 0.08357.
The 8³ grid still misses narrow openings, particularly visible paths
in Sponza. This is not a complete fix for leaks or a photorealism score.

The two-view, 320×180, 4× MSAA captures produced identical repeat frames
and cache bytes. All twelve controls with visibility or baked diffuse
disabled remained byte-identical. Mean absolute full-frame linear RGB
change (not reference error) was 0.000068 on Sponza and 0.000406 on
Playset. The peak Playset change was 1.390625 in a bright HDR pixel
(blue 18.96875 → 17.578125); only one of 115,200 pixels changed by more
than 1.0. Check bright details in longer moving shots before judging
temporal stability. Windows/P1000 verification remains outstanding.

### RN-03: resolve smaller horizontal openings in static visibility

New experimental Probe Visibility bakes sample 16×8×16 cells. X and Z
spacing is halved; Y spacing is unchanged so the floor samples stay at
the same height. On the fine grid the rear-side fade spans 0.10 cell
on vertical walls, blending back to 0.25 on horizontal surfaces. Baking
now skips visibility work entirely for disabled rooms. Enabled rooms use
up to 16,384 segments, previously 4,096, with no extra render passes
and the same eight visibility taps. The 14,032-byte uniform has a compile
time 16 KiB cap. Old 8³ caches remain readable at their original spacing;
rebake to opt into the finer data. No change to project fields.

[Reproduction](../tools/environment-lighting/README.md#probe-grid-resolution)
on software Vulkan (Mesa llvmpipe 25.0.7). Visibility MAE vs line-of-sight
rays, old → new; before final SH weights and fallback:

| Scene / origin | Blocked | Visible | All |
| --- | --- | --- | --- |
| Sponza centre | 0.07782 → 0.06618 | 0.43504 → 0.40973 | 0.13610 → 0.12223 |
| Sponza offset | 0.07985 → 0.06253 | 0.40773 → 0.36874 | 0.13425 → 0.11334 |
| Playset centre | 0.23420 → 0.20958 | 0.03428 → 0.02980 | 0.05886 → 0.05190 |
| Playset offset | 0.27347 → 0.21321 | 0.03028 → 0.02732 | 0.05885 → 0.04916 |

A 12³ candidate substantially worsened Playset centre MAE (0.42416);
a 16×8×16 candidate with a uniform 0.10-cell fade increased blocked
Sponza centre error to 0.08110. Neither was retained. These environments
informed the choice, so verify on further scenes before generalizing.

A 25 mm vertical slot passed the CPU ray check where the old adjacent
cells were blocked. In the independent GPU addressing check the isolated
fine cell changed linear red from 0.01833 to 0.73047; sealing it returned
0.01833. Mixed-wall excess remained 0.00064. This does not establish a
minimum feature size or fix moving occluders. The grid still misses
some open paths, notably in Sponza. Windows and hardware cost remain
unverified for this change.

All 60 native 320×180, 4× MSAA captures were finite. Repeat poses and
both controls (visibility removed or baked diffuse removed) matched
byte-for-byte, as did the non-visibility lighting payloads. Full-frame
absolute linear RGB change, mean / peak: Sponza 0.000321 / 0.00758,
Playset 0.001437 / 2.01563. These are differences, not reference errors.
Check the largest HDR changes in motion. The standard Linux suite passed
428 tests, plus native divider, spatial gradient and editor reopen checks.

### UI-03 / UI-04: control stability and verification

- The Material Editor asks before discarding a changed draft. **Apply and
  Close** updates the project in memory; save the project separately.
  Mesh UV preview now includes emissive and ambient occlusion coordinates.
- **Sequencer > Time View > Follow Playhead** recentres on jumps outside
  the visible span. Paused manual pans remain in place. Changing the
  display frame rate is undoable and keeps authored frame indices fixed.
- [Post Effects and Light Mixer](rendering-and-export.md#comparing-effects-without-losing-settings):
  the 45-field test isolates each override and checks camera and volume
  routing plus bypass serialization. This is not a rendered-pixel test
  of every setting or combination. Exposure, bloom, grading and selected
  lighting paths have separate native checks.
- Play Test and the standalone player use the same capped simulation
  time for character movement and mission timers. The 10 fps test compares
  walking and jumping against 120 Hz steps, including a long stall.

Keep the wider accessibility, DPI, controller, backend and full option
matrix checks open. These fixes do not certify every menu or input device.

### TL-13: material drafts and level integrity

On Windows the native editor test
    `draft_only_save_switch_and_exit_keep_the_correct_material` exercises a
draft-only close request, project and file prompts, failed Save As,
a failed switch without saving, Save and Continue, removing an earlier
asset, Save As to a new level and Save All. It reopens the saved levels
and compares the intended material slot, not just the status bar.
The test uses the repository triangle and material panel GLBs, not a
private project. Additional tests inject a failed write with and without
a prior override and reopen an alternate level and recovery snapshot
after removal. See [manual save vs autosave](projects-and-files.md#keep-material-edits-when-switching-levels).

This does not add crash recovery for a preview that was never applied,
a disk purge, or matching of reordered material slots on reimport.

### RN-03: rear light on receivers smaller than a visibility cell

This pass changes the shared fine-grid room diffuse shader, not the demo,
direct lights, exposure, material, bake or file format. A geometric fade
limits a rear probe's relative influence even when the eight neighbouring
masks all miss an opaque receiver. Fallback still uses the original mask
support, not the reduced weights. Existing coarse caches use the old rule.

In the synthetic divider test with uniformly open masks, excess linear red
above the same-side reference fell from 0.052963 to 0.004211. This 92%
reduction is specific to that fixture. The isolated aperture still reads
0.73047 open and 0.01833 closed. The separate sealed room had zero
unexpected lit pixels.

[Protocol](../tools/environment-lighting/README.md#sub-cell-receiver-horizon)
vs e6ef1f2. Two origins pooled by sample count. The first three error
columns are CPU estimates against visibility rays, not rendered RGB.
The last column estimates the normalized share of weight on blocked
probes for receivers with both open and blocked paths. Lower is better.

| Scene | Links | Blocked MAE | Visible MAE | Overall MAE | Blocked share |
| --- | ---: | --- | --- | --- | --- |
| Chess | 20072 | 0.43711 -> 0.42351 | 0.09776 -> 0.09974 | 0.15617 -> 0.15547 | 0.21805 -> 0.21396 |
| Playset | 16808 | 0.21138 -> 0.20697 | 0.02854 -> 0.02861 | 0.05051 -> 0.05005 | 0.06838 -> 0.06748 |
| Sponza | 61008 | 0.06435 -> 0.05847 | 0.38897 -> 0.38917 | 0.11777 -> 0.11289 | 0.39872 -> 0.39238 |
| Classroom | 65536 | 0.20980 -> 0.20290 | 0.39452 -> 0.39486 | 0.31872 -> 0.31609 | 0.21965 -> 0.21776 |

The wider fade starting at rear cosine 0.15 cut divider leakage by
93% but increased overall chess error by 0.35%. Starting at 0.40 instead
lowered overall MAE at both origins for each scene. Visible-only error
still increased slightly, especially on thin chess pieces. These fixtures
informed the change; they are not an independent photorealism benchmark.

Windows, Vulkan, Quadro P1000, 4x MSAA. Captures used the same three
views plus a repeat per scene, five lighting variants, 480x270 (Chess
480x300). Geometry: Khronos A Beautiful Game reduced to 593,534 rendered
triangles, PlaysetLightTest 129,388, Sponza 227,326 and Classroom 606,026.
All 160 baseline/final linear RGB captures were finite, repeat frames
matched, and all four bake payloads and both negative controls (no
visibility or no baked diffuse) stayed byte-identical. Peak linear RGB
change by scene in the full view: 0.04773, 0.34814, 0.00513, 0.09277.
435 standard tests and three native room checks passed. Frame time,
moving occluders and agreement with path-traced footage remain open.

### RN-03: recover clear front paths without a global lift

[Protocol](../tools/environment-lighting/README.md#front-facing-path-recovery).
The fine-grid shader reuses eight masks and counts open bits to move
the pivot of a continuous front-facing contrast curve between 0.40
and 0.50. It leaves the existing rear fade, fallback threshold, direct
light, exposure, SH coefficients, cache format and legacy grids alone.
No extra textures, passes or bake rays. Runtime cost was not profiled.

CPU visibility error against traced segments, relative to 939ca0c.
The first two origins informed the curve; the third was held out from
tuning, in the same geometry. Baseline third-origin rays were evaluated
with the original cache and scene BVH. Positive numbers mean lower MAE.

| Scene | Open paths, first two | Blocked paths, first two | Overall, first two | Overall, third |
| --- | ---: | ---: | ---: | ---: |
| Chess | 4.063% | -0.138% | 2.093% | 2.023% |
| Playset | 6.340% | 0.656% | 3.515% | 3.589% |
| Sponza | 0.828% | 0.364% | 0.627% | 0.831% |
| Classroom | 0.230% | 0.206% | 0.224% | 0.513% |

Blocked error still rose slightly on Chess and at the third Sponza
origin. Normalized blocked weight on mixed receivers was flat or lower.
The native front test changed linear red from 0.02525 to 0.02252 at
one-quarter support and 0.16650 to 0.17834 at three-quarters. Unresolved
divider excess stayed 0.004211; the sealed room had no unexpected lit pixels.

Windows: 436 standard and three native room checks passed. Same P1000
Vulkan captures and dimensions as above: 80 fresh frames, four byte-identical
bakes, exact repeat poses and unchanged no-visibility and no-diffuse controls.
Full-lighting mean absolute linear RGB change: Chess 0.0000061, Playset
0.0000372, Sponza 0.0000074 and Classroom 0.0001286. These small changes
are not a path-traced image match or an assessment of motion stability.

### RN-03: trust a clear indirect path beyond the local cell

[Reproduction](../tools/environment-lighting/README.md#single-clear-probe-outside-the-interpolation-region).
The previous fallback could restore light from blocked probes when the
only visible one had just the 0.0125 reserve, below the 0.03 threshold.
On the fine grid only, a clear, front-facing link now raises confidence
in the visible mix without changing its normalized weights. Zero usable
support, legacy grids, off modes and baked data retain their old behaviour.
No new texture reads or bake rays. Frame time not measured.

Native two-sided test (linear red): for the dark receiver the constant
mask control gave 0.48511, now 0.01833; on reversing sides it gave
0.26636, now 0.73340. Both match the respective same-side reference at
readback precision. The closed-room check reported zero lit pixels.

Pooled mean share of indirect interpolation weight assigned to occluded
probes, over three traced origins. Lower is better. "Worse" counts
individual mixed-visibility samples where this share rose by more than
1e-6. These are geometric weights, not image errors or realism scores.

| Scene | Before | After | Samples | Changed | Worse |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sponza | 39.1249% | 38.4166% | 8,424 | 274 | 2 |
| Playset | 6.7298% | 6.7298% | 2,420 | 0 | 0 |
| Classroom | 21.7482% | 21.7315% | 11,993 | 29 | 1 |
| Chess | 22.0763% | 22.0419% | 2,339 | 12 | 1 |

Windows: 443 standard tests and three native room tests passed. P1000
Vulkan, 4x MSAA: compared 80 linear captures with the 349a97e baseline
(four frames per configuration including repeated poses). All four
cache files, repeat poses and 32 no-visibility/no-baked-diffuse control
frames matched byte for byte. The change is localized. Across unique
full-lighting poses the mean absolute linear RGB differences were
0.00001014, 0.00000752, 0.00000348 and 0.00000085 respectively. The
Playset ray audit did not sample a change, but 30 of 259,200 rendered
pixels changed, including a 1.453125 peak channel delta on an HDR edge.
Neither the mean nor that outlier establishes a visual match to a path
tracer. Temporal stability during a continuous move was not measured.

### RN-03: moving room edges under 4x MSAA

[Motion audit](../tools/environment-lighting/README.md#moving-msaa-room-edges)
and [inputs/results](../tools/environment-lighting/room-edge-results.json).
For a partially covered triangle, the pixel centre may extrapolate a
room position across a wall. Only the room diffuse coordinate now uses
centroid interpolation. The centre position still drives direct lighting,
derivatives, normal maps and reflection rays. One additional float3
varying; no new textures, bake format or history. Runtime cost not profiled.

P1000 Vulkan, 480x270, 4x MSAA, TAA and motion blur off. Each scene used
13 moving poses plus an exact return, three sampling methods, and both
full and zeroed diffuse plates (252 captures in total). Mean absolute
frame-to-frame change in the linear RGB diffuse residual against
sample-frequency room interpolation:

| Scene | Pixel centre | Centroid | Reduction | Steps with lower error |
| --- | ---: | ---: | ---: | ---: |
| Playset | 0.000128713 | 0.000029404 | 77.2% | 12/12 |
| Classroom | 0.000094621 | 0.000065015 | 31.3% | 12/12 |
| Sponza | 0.000002575 | 0.000002218 | 13.9% | 12/12 |

Return poses matched byte for byte, as did the three bakes and the centre
variant's endpoints against 061e275. Zeroed controls differed at 4, 379
and 5 pixels respectively between centre and centroid, but centroid and
sample controls matched exactly. The partially covered sealed card read
zero instead of the open ambient contribution of 0.00437. This tests a
specific source of edge shimmer, not path-traced lighting, every pixel,
other MSAA adapters, or a long cinematic sequence. Sponza's worst diffuse
temporal error did not change.

### RN-06: remove directional bias in odd-sized cutout mips

When reducing a masked image from 5 texels to 2, rounding the split to
an integer assigned the whole middle texel to the right. Now both sides
get half. Filter premultiplied colour in linear space and weight opacity
by the same overlap before the existing coverage correction. The source
level, alpha threshold, tie policy, GPU bindings and texture sizes are
unchanged. No new per-frame work. Odd dimensions can require extra CPU
reads on upload. No speedup measured.

Reproduce with `cargo test --locked alpha_mips` and
`cargo test --locked masked_mips_reduce_cutout_coverage_jitter -- --ignored --nocapture`.
The 65x65 fixture compares the same cutout stored in reverse with a
compensating UV flip. It moves 16 times along each axis at mip 1 and
sums absolute red-channel code differences over the central 20x20
pixels per frame. On P1000 Vulkan the previous 29fff3e filter scored
302,100 per axis (47.2 codes/sample); the corrected filter scored zero
on both axes. The 512x512 foliage control preserved the same 185 interior
changes across the pan. This is an alignment test, not a percentage
reduction in all temporal aliasing.

Windows: 445 standard tests and four native checks passed (masked and
opaque motion, seasonal ground/foliage and imported material panels).
Cloud: 447 standard tests passed. Odd centre strips, a single opaque
centre texel, transparent colour rejection and agreement with opaque
sRGB mips are covered. Dense foliage in motion, coverage tie patterns,
and alpha-tested distant shadows still need independent validation.

### RN-05 / RN-06: dense alpha-tested coverage and live sun shadows

[Reproduction and limits](native-foliage.md#dense-masks-at-a-distance).
Windows, Quadro P1000 Vulkan. Compared 42e70a5's independent threshold
decisions against locally balanced ties. Five patterns, two distance/tier
pairs and 16 positions per pattern, separately for the visible surface and
its cast shadow (320 measured frames per implementation plus controls).

| Measure | Previous | Balanced |
| --- | ---: | ---: |
| Mean visible coverage error, percentage points | 5.665 | 1.109 |
| Mean shadow coverage error, percentage points | 6.112 | 0.948 |
| Mean visible pixel change per step | 0.07391 | 0.05263 |
| Mean shadow change per step, tier 4 at 4.0 | 0.05087 | 0.04186 |
| Mean shadow change per step, tier 5 at 5.4 | 0.05713 | 0.05776 |

The quarter-density mask in the first setup went from 13.05% to 23.85%
visible and from 15.14% to 24.16% shadow against a 25% target. Mean
coverage error fell in all ten visible cases and nine shadow cases.
The second setup's half-density shadow went from 50.03% to 50.51%.
Average shadow motion rose 1.1% in that setup, despite improved coverage.
These controlled tests do not prove stability in wind-blown tree canopies,
other viewing angles, indirect bakes, or spotlight cutouts.

All 448 standard Windows tests and eight native checks passed. On the
separate 512x512 mixed cutout fixture, interior flips went from 185 at
42e70a5 to 133 here. The odd cutout's mirrored UV delta remained zero.

### RN-05 / RN-06: sparse masks below the gain limit

[Method and scope](native-foliage.md#sparse-masks-below-the-gain-limit).
Compared 87c07da to the sparse tie correction on Linux software Vulkan
(llvmpipe, Mesa 25.0.7). The 512x512 masks use a 0.6 cutoff, linear
minification and linear mip blending. Two setups, 16 positions, surface
and sun-shadow passes: 128 measured frames per version plus controls.
Before the fix, all eight means were zero.

| Target | Distance / tier | Visible | Shadow |
| --- | --- | ---: | ---: |
| 12.5% | 4.0 / 4 | 11.19% | 10.86% |
| 12.5% | 5.4 / 5 | 14.02% | 10.65% |
| 6.25% | 4.0 / 4 | 3.90% | 4.19% |
| 6.25% | 5.4 / 5 | 6.78% | 3.83% |

Mean absolute error across the four settings fell from 9.375 percentage
points to 1.430 visible and 1.994 shadow. The worst residual was 2.42
points. The empty baseline cannot be a motion reference. Peak within-run
coverage standard deviation was 0.642 percentage points; this does not
establish flicker-free motion. The previous dense cinematic shadow
variation and real canopy performance on the P1000 remain open.

452 standard Linux tests and six targeted Vulkan checks passed (sparse and
dense shadows, cutout jitter, opaque motion, import, seasonal foliage).
Playset and Sponza were negative controls: two camera poses plus a repeat
in each, 160x90, 4x MSAA, linear RGBA16F, byte-identical before and after.
Use the first/last/first frames of the spot-bounce presets with comparison
disabled. Neither environment validates real sparse foliage.

### RN-05 / RN-06: sparse shadows at the default cutoff

[Cutoff sweep](native-foliage.md#sparse-cutoffs-at-the-gain-boundary),
b9638aa versus consistent sparse filtering. Cloud Vulkan, Mesa 25.0.7
llvmpipe. Three cutoffs, two mask densities, two paired distance/tier
settings, 16 positions, surface and cast shadow: 384 measured frames per
build plus controls. The 6.25% mask at distance 5.4, tier 5 had 0.319%
shadow at cutoff 0.50 but 5.444% at 0.51. The corresponding new results
are 5.500% and 5.444%. Coverage is still approximate.

| Absolute density error (percentage points) | b9638aa | Updated |
| --- | ---: | ---: |
| Mean shadow | 2.438 | 1.081 |
| Worst shadow | 5.931 | 2.064 |
| Mean visible | 1.526 | 1.365 |
| Worst visible | 3.472 | 2.517 |

Six of twelve shadow cases improved and six were unchanged. The two
12.5% tier 5 visible cases at 0.40 and 0.50 overshot more than before.
Mean absolute per-pixel change rose from 0.02437 to 0.03353 for shadows
and 0.02846 to 0.03010 for surfaces. This includes the reappearance of
moving detail and is not proof of smoother motion. Wind-driven foliage,
dense cinematic shadow stability and P1000 testing remain open.

453 standard Linux tests and nine native software Vulkan checks passed.
All six 160x90 linear HDR control frames (Playset and Sponza, two poses
plus repeat each) matched b9638aa byte for byte. These scenes check for
unintended changes, not foliage quality.

### RN-05 / RN-06: 4x MSAA inside cutout triangles

[Coverage test and limitations](native-foliage.md#four-sample-mask-coverage).
Compared e1ada22 with per-sample mask tests on Mesa 25.0.7 llvmpipe
(Vulkan CPU). Used node 0 of the Poly Haven 1K [Fern 02](https://polyhaven.com/a/fern_02)
and [Pine Sapling Small](https://polyhaven.com/a/pine_sapling_small)
(CC0, Rob Tuytel and Rico Cilliers). Packed the supplied diffuse and
separate alpha into RGBA with the original MASK threshold 0.5. No TAA.
320x320, 4x MSAA, 17 horizontal positions plus a repeat. Fern camera
(0,.95,1.35) toward (0,.16,0) at 32 degrees, pine (0,.7,1.92) toward
(0,.54,0) at 38 degrees. Translate eye and target by -8 through +8
times .001 or .00144 on X respectively. Spotlight (-1,2,1.6) aimed
at the midpoint target, 380 W, 42/64 degrees, radius .02, world .48.

Mean absolute temporal second difference of linear Rec.709 luminance
over all pixels fell from .008245 to .006049 for fern (26.6%) and
.010982 to .010689 for pine (2.7%). Mean luminance changed less than
0.01% in both. This measures abrupt changes including real motion, not
agreement with an offline reference. Pine needles still shimmer.
All six Playset/Sponza control frames matched byte for byte. The analytic
edge followed 0/25/50/75/100% within 0.04 percentage points. 453 standard
tests and five targeted native tests passed. Hardware cost is unmeasured.

### RN-09 / RN-11: HDRI backdrop detail versus material lighting

For 2:1 Radiance sources at least 1024 pixels wide, prepare a 256x256
face level for the visible background. Sample four subdirections per
texel. Do not use this extra level to generate diffuse SH or to change
the roughness distribution: mirror through rough material reflections
continue to address the same 128x128 through 1x1 GGX levels. Smaller
sources keep the existing layout. No new bindings or project fields.
The extra six RGBA16F faces take 3 MiB in the prepared CPU data and
3 MiB of GPU texture payload per uploaded cube, even when hidden.
This also costs additional import time; neither timing nor Windows
performance was measured. There is no panorama parallax.

Set `RUST3D_BACKDROP_HDR` to a detailed .hdr and optionally set
`RUST3D_BACKDROP_OUT` to an existing output directory. Run
`cargo test --locked hdri_background_detail_and_lighting_parity -- --ignored --nocapture`.
Each yaw renders both chains. Check that material-panels.glb with the
background hidden produces identical linear HDR pixels. Sky files
`sky-{0,1}-{yaw}.rgba16f` are respectively the old and detailed levels.

Cloud Vulkan, llvmpipe Mesa 25.0.7, 320x180, 60 degree vertical FOV,
unit strength and yaw 0/90/180/270. Compared against bilinear samples of
the original 2048x1024 RGBE panorama, wrapping longitude. For pixel-centre
coordinates x,y use u=(x-160)*tan(30 degrees)/90 and
v=(90-y)*tan(30 degrees)/90. Reference UV is
(0.5+atan(u)/(2*pi)+yaw/360, acos(v/sqrt(1+u*u+v*v))/pi).
Average absolute differences of log(1+linear RGB) across all channels,
pixels and yaws. This is a backdrop reconstruction test, not a score
for lighting or overall scene realism.

| Poly Haven source (CC0) | 128 | 256 | Worst channel error, 128 to 256 |
| --- | ---: | ---: | ---: |
| [Aircraft Workshop 01](https://polyhaven.com/a/aircraft_workshop_01), Oliksiy Yakovlyev | .06228 | .03084 | 3.081 to 2.478 |
| [Hangar Interior](https://polyhaven.com/a/hangar_interior), Dimitrios Savva and Jarod Guest | .04677 | .02551 | 4.161 to 3.710 |

All eight 128x96 lighting controls matched byte for byte. 454 standard
Linux tests, both panorama checks, the HDRI orientation/strength check
and the environment white furnace passed. Tiny light sources remain
imperfect and temporal stability is a separate check. The Flight Helmet
fixture also exposes missing KHR_materials_transmission support; sharper
panoramas do not provide glass refraction.

### Opt-in collision dents | 2027-01-01

Linux, software Vulkan (llvmpipe), 458 standard tests passed, 286 ignored.
Four additional offscreen runs passed: the existing rigid-body check,
`impact_dents_match_movie_and_reset_after_reopen` (opposite hits: 3,604
and 4,601 changed pixels), and two runs of `impact_dents_imported_vehicle_proof`.
Run the latter with `RUST3D_DENT_MESH=/path/to/model.glb cargo test --locked
impact_dents_imported_vehicle_proof -- --ignored --nocapture`. Optional
`RUST3D_DENT_OUTPUT` takes an existing empty directory for 640x360 RGBA8 pairs.

The 1,450 kg box proxy moves at 11 m/s into a fixed sphere, restitution 0.45.
Only the fixture's mesh is hidden from the camera. At frame 14, holding pose,
camera and lighting fixed, the results with the vertex warp enabled vs disabled:

| Imported GLB | Expanded vertices moved >0.1 mm | Peak displacement | Changed pixels |
| --- | ---: | ---: | ---: |
| [1977 Old Truck](https://sketchfab.com/3d-models/1977-old-truck-3f82b08b0303417f9c6903f4319d8e3a), Raphael Escamilla | 46,312 / 201,540 | 262.28 mm | 16,925 |
| [SWAT Police Van](https://sketchfab.com/3d-models/swat-police-van-5b9076973cda47e98609640d745bb8ce), Zack_Hawley | 6,185 / 70,347 | 271.96 mm | 11,784 |

Both assets [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), external
fixtures only. Substituting each preview mesh into the movie render reproduced
the independently evaluated dented export byte for byte. This checks geometry
parity, not interactive window capture, real crash accuracy or hardware speed.
The collider stays rigid. A scripted rollover without simulated contact does
not trigger the effect. See [setup and limits](rigid-body-physics.md#impact-dents-optional).

### Scalar thin transmission | 2027-01-01

- [x] Import scalar KHR_materials_transmission, edit **Thin Transmission**
  without replacing coverage, preserve overrides on reopen, export the
  scalar to GLB, and check lit viewport/movie parity.
- [x] Transmission maps (see the textured pass below).
- [ ] Rough transmitted light, refraction, thickness,
  colored shadows and reliable ordering of overlapping surfaces.
  See [thin glass limits](material-texture-filtering.md#thin-glass-in-the-material-editor).

Linux llvmpipe (Mesa 25.0.7, LLVM 19, Vulkan). 459 standard tests passed
(288 ignored). Six targeted native checks passed: transmission_thin_pane_linear_energy,
transmission_imported_scene_check, emissive_ao_and_sorted_translucency_reach_the_gpu,
dedicated_editors_preview_and_keep_material_changes,
warm_movie_preserves_pixels_and_fresh_histories and
temporal_shadow_visibility_rejects_moving_shadow_trails. The last four are
regression controls, not a moving glass test.

A smooth white dielectric pane against alternating black and white cards in
a white HDR environment measured 0.03998 reflected and 0.96002 transmitted
at normal incidence (linear RGB, 64x64, both 1x and 4x MSAA). A tinted
pane passed RGB (0.96, 0.48, 0.24) within 0.003 per channel. Partial
coverage, mask rejection, zero transmission, metal and studio lighting
controls passed. This is not a path-traced reference match.

The external CC0 [FlightHelmet](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/FlightHelmet)
and [Adobe TransmissionTest](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/TransmissionTest)
glTF fixtures used outdoor and studio lighting respectively. For each, four
fixed cameras at 480x320 with MSAA off and 4x gave 16/16 byte-identical
preview vs single-sample movie comparisons. All 16 opaque control repeats
matched after switching back. Versus the scalar disabled, the 4x close-ups
changed 12,539 and 48,098 pixels respectively by at least three SDR levels
in one channel. These are visibility checks, not accuracy scores. The chart's
mapped red/blue samples still use fallback; the tinted helmet interior remains
dark. No Windows hardware or performance claim.

To reproduce, point RUST3D_GLASS_FIXTURES at a directory with FlightHelmet.gltf
and TransmissionTest.gltf plus their original relative resources. Optionally
set RUST3D_GLASS_OUT to an empty directory for the four close-up PNGs.
Run `cargo test --locked transmission_ -- --include-ignored --nocapture --test-threads=1`.

### Textured thin transmission | 2027-01-01

- [x] Support KHR_materials_transmission.transmissionTexture, independent UV
  transforms, linear red times scalar, separate alpha coverage, UV inspection,
  saved projects and static GLB round trips with mip sampler settings.
- [x] Check grazing-angle streaks and overlapping back/front faces in motion (see ordered shells below).
  The outdoor red sphere shows short lines near its left silhouette. This
  pass keeps primitive sorting and straight-through rays; it does not prove
  per-triangle ordering, refraction or rough glass.

Linux software Vulkan (llvmpipe Mesa 25.0.7, LLVM 19), 460 standard tests
passed, 288 ignored. Seven explicit native tests passed: the two glass
checks above plus the asset editor, deformed TAA, sorted transparency,
texture telemetry and static instancing controls. No Windows/P1000 timing.

On a white-lit card, two background readings isolate how much light passes
through. At scalar 0.625 with tint (1, 0.5, 0.25), linear red bytes 0, 128
and 255 passed 0, 0.30078 and 0.59961 in the first output channel. All 12
cases (three levels, two coverage modes, 1x and 4x) matched their analytic
and scalar controls within 0.003 per channel. The other channels of the
mask intentionally disagree with red. An independent UV set and 2x tiling
choose the correct texel.

Repeat the previous fixture command in a fresh output directory. The 16
FlightHelmet and Adobe TransmissionTest pairs plus four new chart close-ups
matched preview vs single-sample movie output byte-for-byte. Control frames
also repeated exactly. On the six previously unsupported mapped slots only,
simulate the former fallback by removing the map and setting the factor to
zero. At 480x320, the 4x close-up changed 36,189 pixels in studio light and
34,939 outdoors (at least three levels in one SDR channel). This measures
visibility, not reference accuracy. See [costs and limits](material-texture-filtering.md#thin-glass-in-the-material-editor).

### Ordered glass shells | 2027-01-01

- [x] Composite the far and near sides of a convex transmission section
  separately. Check negative scales, MSAA, temporal shadow targets and
  preview/movie parity. No asset or authored material changes.
- [ ] Same-facing intersections, concave sections, rough transmission
  and refraction are not solved by facing order.

Linux llvmpipe, Mesa 25.0.7 software Vulkan. 460 standard tests passed, 290
ignored. Six targeted native tests passed: both glass_shell_ tests, both
transmission_ render tests, warm movie seed and sorted alpha/emission/AO.
No Windows or P1000 timing. See [costs and limits](material-texture-filtering.md#thin-glass-in-the-material-editor).

The prior renderer filtered all faces before shading any of them, then
blended front and back in file order. For Adobe TransmissionTest, reverse
triangle submission within each transmitting primitive without changing
winding, UVs or scene settings. Count pixel positions that change by at
least three SDR levels in any RGB channel across seven camera angles,
480x320, comparing each angle only with its own reversed-order control:

| Lighting | MSAA | Previous order | Back then front |
| --- | --- | ---: | ---: |
| Studio | Off | 171,075 | 0 |
| Studio | 4x | 170,008 | 0 |
| Outdoor | Off | 138,905 | 0 |
| Outdoor | 4x | 138,514 | 0 |

This is sensitivity to file order, not a temporal error score or a match
to an offline renderer. The 28 camera samples matched the single-sample
movie path byte-for-byte. The existing FlightHelmet and chart checks
also passed all 20 comparisons. For the two-plane control, the merged
primitive matched separately sorted layers exactly with both positive
and mirrored X scales. Previously 2,092 (1x) or 2,126 (4x) pixel positions
differed per view. The first temporal shadow frame matched plain HDR
after display processing. Run `cargo test --locked glass_shell_ -- --ignored
--nocapture --test-threads=1` with the same RUST3D_GLASS_FIXTURES folder
and an empty optional RUST3D_GLASS_OUT directory.

### Rough transmission of opaque backgrounds | 2027-01-01

- [x] Roughness controls how sharp opaque detail looks through a thin
  surface. Keep foreground occluders, uncovered pixels and highlights
  out of the blur. Test both ordinary and class-overridden materials.
- [ ] Bending, volume thickness, rough layers behind other glass and
  overlapping non-convex surfaces remain open. This is a screen-space
  approximation, not reference-path-traced transmission. See
  [limits and cost](material-texture-filtering.md#rough-transmission).

Linux, Mesa 25.0.7 llvmpipe Vulkan. A 64x64 linear HDR test measures
the red-channel difference across two adjacent pixels at a black/white
boundary. Higher roughness should lower this difference; uniform color
should remain uniform. The 1x and 4x MSAA results agreed:

| Roughness | Dark side | Bright side | Difference |
| --- | ---: | ---: | ---: |
| 0 | 0.0000 | 0.9600 | 0.9600 |
| 0.45 | 0.1956 | 0.7686 | 0.5730 |
| 0.95 | 0.3462 | 0.6211 | 0.2749 |

Moving the white card in front of the pane kept the neighboring dark
sample below 0.09 and the white one above 0.97. The rough class override
on the clear base mesh matched the directly authored material exactly.

Reproduce with RUST3D_GLASS_FIXTURES pointing at both glTFs and
optionally set RUST3D_GLASS_OUT to an empty folder:

    cargo test --locked -- --ignored --nocapture --test-threads=2 rough_glass_ glass_shell_ transmission_ warm_movie_preserves_pixels_and_fresh_histories emissive_ao_and_sorted_translucency_reach_the_gpu

The new comparison uses five camera yaws for each asset at 640x416,
with 1x and 4x MSAA, TAA and screen AO off. Compare the same material
with the background filter bypassed vs enabled, not two differently lit
images. Test both original maps and a dielectric stress variant (0.95
roughness, metalness zero, no packed MR map). An initial test variant
accidentally left the FlightHelmet lens at scalar metalness 1 after
removing the map; it correctly showed zero filtering. Reinstating
dielectric behavior in that test leaves all original imports untouched.

| Asset / lighting | MSAA | Original | Stress |
| --- | --- | ---: | ---: |
| Adobe TransmissionTest / studio | off | 2,708 | 24,369 |
| Adobe TransmissionTest / studio | 4x | 2,699 | 24,353 |
| FlightHelmet / outdoor | off | 1,408 | 16,778 |
| FlightHelmet / outdoor | 4x | 2,069 | 17,200 |

Counts are pixel-frames changed by at least three SDR levels in any RGB
channel, not an accuracy or temporal stability score. The 40 filtered
frames matched the single-sample movie path byte for byte. The earlier
28 reverse-order checks stayed at zero order-sensitive pixel-frames.
463 standard tests and seven targeted checks passed (six together,
then the corrected fixture separately). Windows and P1000 pending.

### Masked transmission at 4× MSAA | 2027-01-01

- [x] Share sample coverage between background blur, tint and lit glass.
  Previously the raster silhouette was antialiased but a cutout within
  the triangle was all or nothing. See [cost and limits](material-texture-filtering.md#masked-glass-edges).
- [ ] Investigate the remaining high-intensity outdoor error separately.
  This change is not a whole-frame or general specular AA fix.

Linux software Vulkan (llvmpipe, Mesa 25.0.7). On a black/white step
behind a tinted pane, moving the cutout by quarters of one pixel gave
linear red levels 1.000, 0.882, 0.764, 0.646, 0.527 for clear and 1.000,
0.835, 0.671, 0.507, 0.343 for roughness 0.95. Both stay within 0.005
of interpolating the two endpoints.

Adobe TransmissionTest, six camera yaws per light setup, 288×192 versus
1152×768 at 1× box-averaged in linear RGB (not a path tracer). Same
camera, material and lighting; TAA and screen AO off. Compare 4× before
(83db577 with the measurement harness) and after. Inside the blue sphere
(radius 40 px at 201,96 to avoid the outer silhouette), mean absolute
error and error of consecutive frame differences, lower is better:

| Light | RGB before | RGB after | Motion before | Motion after |
| --- | ---: | ---: | ---: | ---: |
| Studio | 0.014200 | 0.011824 | 0.017308 | 0.015288 |
| Outdoor | 0.002567 | 0.001328 | 0.002306 | 0.001176 |

The original test assumption that 4× always beats 1× on whole-frame HDR
RMS failed outdoors on **both** revisions: 1.237770 before and 1.237757
after, versus 1.210560 at 1×. Studio RMS went 0.304592 to 0.304460.
The test reports both global RMS values but gates the change on interior
RGB and motion MAE against 1× and the separate quarter-step control.
The 12 MSAA frames matched movie output exactly in SDR. FlightHelmet
outdoor rough-glass checks and all 28 reverse-order comparisons passed.
463 standard tests and nine targeted native checks passed across runs.
Windows and P1000 untested.

Use the same two glTF fixtures and environment variables as above:

    cargo test --locked -- --ignored --nocapture --test-threads=2 glass_mask_motion_against transmission_ msaa_mask_tracks glass_shell_ rough_glass_ warm_movie_preserves_pixels_and_fresh_histories emissive_ao_and_sorted_translucency_reach_the_gpu

### RN-05: direct highlights in motion | 2027-01-01

- [x] Reduce direct specular aliasing on curved textured geometry. No
  whole-image blur, exposure adjustment, or edits to the fixtures.
  See [scope and cost](material-texture-filtering.md#highlights-on-curved-surfaces).
- [ ] Isolate the remaining 4× vs 1× discrepancy at curved silhouettes.
  Test moving reflections separately. Windows / P1000 performance pending.

Linux llvmpipe Vulkan, Mesa 25.0.7. With the same glTF assets and
RUST3D_GLASS_FIXTURES as above, use an empty optional RUST3D_GLASS_OUT:

    cargo test --locked -- --ignored --nocapture --test-threads=2 direct_highlights_in_motion glass_mask_motion_against
    cargo test --locked -- --ignored --nocapture --test-threads=2 clearcoat_wraps_the_base environment_multiscatter_white_furnace transmission_thin_pane_linear_energy rough_glass_import_motion_matches_movie warm_movie_preserves_pixels_and_fresh_histories

The first check compares the direct-light filter off/on with a **fixed**
unfiltered 1152×768 reference, averaged in linear RGB to 288×192. Six
camera positions per case; no TAA, screen AO or frost on either side
(custom shader controls bypass frost). Both candidates use 4× MSAA.
Motion RMS is the error of consecutive frame differences, not the
amount of motion. These are whole-frame linear errors, not perceptual
scores, timing results or offline lighting ground truth.

| Asset / lighting | RGB RMS before → after | Motion RMS before → after | Peak channel before → after / reference |
| --- | --- | --- | --- |
| TransmissionTest outdoors | 1.23776 → 0.25515 | 1.35518 → 0.26624 | 803 → 171.63 / 139.95 |
| TransmissionTest studio | 0.30446 → 0.06208 | 0.38674 → 0.06317 | 152.50 → 40.34 / 31.85 |
| FlightHelmet outdoors | 0.05372 → 0.05060 | 0.05954 → 0.05242 | 9.25 → 8.33 / 7.76 |

Mean linear RGB over each sequence changed less than 0.3% relative to
its baseline. Only 1.30%, 0.55% and 0.74% of SDR pixel-frames respectively
changed by at least three levels in any channel. Large HDR improvements
are localized. All 18 candidate frames matched the movie path in SDR.

The separate standard masked-glass test keeps frosting on and uses the
updated renderer for its high-resolution reference. Outdoors, whole-frame
RMS still slightly favors 1× (0.21053 vs 0.21969), even as the blue
interior motion MAE favors MSAA (0.00224 vs 0.00118). The gap isn't closed.
463 standard tests and seven targeted native checks passed, including
the furnace, clearcoat, warm movie and both rough-glass fixtures.

### RN-05: resolve the outdoor 4× highlight regression | 2027-01-01

- [x] Weight narrow direct highlight samples by raster and material
  coverage on curved textured surfaces. Guard both the full frame
  and the interior cutout against 1×. No change to camera settings,
  assets, exposure, probe filtering or the 1× sample count.
- [ ] Check moving reflected detail and glossy normal maps in wider
  environments. Validate P1000 frame times before drawing performance
  conclusions. See [filter limits](material-texture-filtering.md#4-msaa-on-curved-highlights).

Same models, camera path, software Vulkan backend, resolution and
fixture variables as the direct-highlight test above. The added
multisample_highlights_in_motion comparison keeps curvature filtering
enabled for **both** 4× candidates and the fixed 1152×768 1× reference.
It toggles only the new distribution estimate. No frost for this
isolation test. Six views per case; lower linear RMS is better.

| Asset / lighting | RGB RMS before → after | Motion RMS before → after |
| --- | --- | --- |
| TransmissionTest outdoors | 0.21969 → 0.17036 | 0.21122 → 0.16118 |
| TransmissionTest studio | 0.06060 → 0.03684 | 0.06046 → 0.03398 |
| FlightHelmet outdoors | 0.05041 → 0.05056 | 0.05219 → 0.05168 |

A four-tap-only trial reduced outdoor error, but raised studio motion
error to 0.07185. Keeping half the full-pixel estimate avoided that
regression on this path. The helmet changed little: frame error rose
0.29% and motion error fell 0.96%. Mean RGB changed by under 0.16%
on each sequence. These are small test scenes, not a general quality
score. The original curvature comparison still uses its own unfiltered
reference and should not be mixed with this table.

With ordinary frosting restored, whole-frame outdoor MSAA motion RMS
is now 0.16118 vs 0.20894 at 1×; studio 0.03401 vs 0.07264. The new
test checks the 4× case against the previous shader and the original
masked-glass test also requires lower whole-frame RMS and motion RMS
than 1×. For reproduction, use fresh optional output directories:

    cargo test --locked -- --ignored --nocapture --test-threads=2 multisample_highlights_in_motion direct_highlights_in_motion glass_mask_motion_against
    cargo test --locked -- --ignored --nocapture --test-threads=2 msaa_mask_tracks_subpixel_edge clearcoat_wraps_the_base transmission_thin_pane_linear_energy warm_movie_preserves_pixels_and_fresh_histories glass_shell_motion_is_independent_of_triangle_order

Final check: 463 standard and eight targeted native tests passed.
The 18 multisample candidate frames matched the movie path in SDR,
and the 28 reversed-order glass checks retained zero changed pixels.

### RN-11: projected reflection stride | 2027-01-01

- [x] Test for skipped screen-space depth crossings along moving views.
  Keep the original ray extent and refine projected gaps, not every step.
- [ ] Check cost on the P1000. Thin reflected objects can still break
  into specks; this does not reconstruct objects outside the image.

In the shared display shader, spans above four screen pixels on either
axis now receive one or two extra depth checks. This preserves the 48
geometric endpoints. Worst-case march probes rise from 48 to 142 per
eligible ray, before any crossing refinements; most rays exit sooner.
No new render targets. Enable Screen Space Reflections to use the
change. Raw linear export does not include the display pass.
See [Epic's screen-space reflection overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/screen-space-reflections-in-unreal-engine).

[Reproduction and asset attribution](../tools/environment-lighting/README.md#projected-reflection-stride-audit).
480×270, 4× MSAA, six camera poses, Linux llvmpipe software Vulkan.
Use temporary polished materials in both scenes. Against a denser march
in the same engine, lower SDR RGB RMS is better. Motion error measures
consecutive differences relative to that reference, not raw variation.

| Scene / spotlight | Frame RMS old → new | Motion RMS old → new | Pixel-frames changed ≥3 levels |
| --- | --- | --- | ---: |
| Sponza 5500 W | 2.644 → 2.365 | 3.379 → 3.046 | 4299 |
| Sponza 550 W | 0.823 → 0.740 | 1.053 → 0.962 | 4200 |
| Playset 50 W | 1.283 → 1.022 | 1.717 → 1.394 | 331 |
| Playset 5 W | 2.473 → 1.715 | 3.238 → 2.372 | 320 |

Fewer than 0.6% of pixel-frames changed by at least three levels in
any channel per run. Absolute second differences rose slightly in all
four runs, as did those of the dense control vs the old march. Do not
interpret the error reduction as a flicker or photorealism percentage.
All 24 preview frames matched the corresponding SDR movie output.
The production display shader validated, cargo check and 463 standard
tests passed, plus projection, rough reflection and GI material checks.

### RN-11: isolated source hits in screen-space reflections | 2027-01-01

- [x] Avoid full-strength nearest sampling on an isolated source when
  screen-space depth cannot reconstruct a local plane. Use only the
  hit texel's own bilinear weight. Leave the rest to the environment
  already on the receiver. No extra depth/color reads or render targets.
- [ ] This does not recover offscreen geometry or interpolate through
  the sky. Thin reflections can still break up when the ray misses.

[Audit method, inputs and attribution](../tools/environment-lighting/README.md#isolated-reflection-support-audit).
See [Epic's screen-space reflections overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/screen-space-reflections-in-unreal-engine).
Linux llvmpipe software Vulkan, 480×270, six views per case. Count
isolated bright contributions across the sequence. Errors are in SDR
codes relative to the previous shader with four jittered samples.

| Playset light | Spikes old → new (reference) | RMS old → new | Motion RMS old → new | Absolute signal retained |
| --- | --- | --- | --- | --- |
| 5 W | 304 → 236 (140) | 5.410 → 5.393 | 7.000 → 6.970 | 99.59% |
| 50 W | 711 → 658 (406) | 4.023 → 4.008 | 5.165 → 5.136 | 99.45% |

Rejected a broad low-support fade: it suppressed legitimate reflections
near the bright sphere and raised 5 W Playset RMS to 5.573. Rejecting
plane-less taps entirely also erased thin detail under the abacus.
The final path keeps partial contribution and avoids changing supported
surfaces. Sponza produced identical captures at both light levels. The
initial test incorrectly required a change in every environment; the
explicit control mode instead requires exact equality and checks that
turning SSR off changes every frame.

463 standard tests and seven native runs passed, plus the spike metric
unit test. All 24 single-sample SDR movie frames matched preview.
The separate different-depth control measured no green contamination
in 231 edge pixels for mirror and rough receivers in preview and movie.
GPU cost on the P1000 is not measured.

### Auto exposure: moving picture meter | 2027-01-01

- [x] Replace sparse 4×4 metering on compute-capable devices, keep
  authored EV limits, and meter normalized shutter/TAA weights.
- [ ] Profile the extra compute dispatch on P1000. Test wider lighting
  ranges, small bright sources and artistic time-dependent adaptation.

One 128-thread workgroup reduces up to 4096 stratified HDR samples.
The GPU copies the result into the two EV bounds of the per-resolve
uniform, not the project or camera. There is no readback or persistent
exposure history. The next frame uploads fresh authored bounds. Manual,
pinned and raw linear paths skip the dispatch. See [usage](rendering-and-export.md#auto-exposure-in-motion)
and [Epic's exposure overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/auto-exposure-in-unreal-engine).

Use the [six-pose match files](../tools/environment-lighting/README.md#projected-reflection-stride-audit)
and pinned external GLBs, setting the same three RUST3D_CLASSROOM paths.
Do not enable any SSR audits. The meter audit keeps imported materials
unchanged, with 4× MSAA, filmic SDR, strength 1 and a ±2 EV range.
Compare to the CPU log meter over every HDR pixel, using the same display
shader with the reference EV pinned. These are SDR RGB RMS code errors
and RMS of the change in error across adjacent frames, not a lighting
reference or a general flicker score. Linux llvmpipe Vulkan, 480×270.

| Scene / spot | RGB RMS before → after | Motion RMS before → after |
| --- | --- | --- |
| Sponza 5500 W | 4.871 → 0.536 | 5.994 → 0.739 |
| Sponza 550 W | 0 → 0 | 0 → 0 |
| Playset 50 W | 2.574 → 0.315 | 4.077 → 0.382 |
| Playset 5 W | 1.298 → 0.335 | 1.903 → 0.382 |

All 24 single-sample movie frames matched preview. No all-white (255
in all channels) pixels were observed before or after with filmic on.
Dim Sponza was already at the EV limit. A separate uniform 0.09 gray
test uses a 95×79 letterboxed viewport and verifies all four partial
TAA resolves, four-sample movie resolve, EV bounds and disabling auto.

    RUST3D_METER_AUDIT=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    cargo test --locked -- --ignored --test-threads=2 exposure_meter_uses_picture film_curve_and_range_grades aces_sdr_matches_reference filmic_rolloff_preserves_overbright warm_movie_preserves_pixels_and_fresh_histories

### Point/spot lamp calibration and independent reference check

- [x] Details accepts equivalent radiant watts for inverse-square point
  and spot lights without changing legacy scene intensities. UI input,
  undo, redo, save and reopen verified on a spotlight.
- [x] Compare two fixed views of each [benchmark case](../tools/environment-lighting/README.md#fixed-exposure-source-power-comparison)
  to Cycles 4.3.2, no exposure fitting. [Per-view measurements](../tools/environment-lighting/source-power-results.json).
  Cloud Mesa llvmpipe Vulkan, 480×270 with 4× MSAA; no P1000, frame-rate
  or temporal claim. Mean LDR-FLIP, RGB SSIM and PSNR in dB:

| Scene | FLIP ↓ | SSIM ↑ | PSNR ↑ |
| --- | --- | --- | --- |
| Classroom, 850 W | 0.536 → 0.260 | 0.456 → 0.561 | 14.06 → 20.31 |
| Sponza, 5500 W | 0.362 → 0.184 | 0.701 → 0.775 | 17.16 → 25.04 |
| Playset, 50 W | 0.706 → 0.788 | 0.687 → 0.645 | 9.27 → 8.51 |

These changes are relative to the older benchmark's W/(4π) input,
not a claim that opening an arbitrary existing scene changes its lighting.
The bare Sponza floor patch (first view) measured 1.103 → 0.351 median
linear luminance against 0.386 in Cycles; it was not used to fit the gain.
The first two scenes improve, but Playset gets worse. Both Playset runs
exclude embedded punctual lights. The emitter strength is 1500 in the
asset but capped at 64 on Rust3D import; unlike Cycles the no-bake case
has no mesh-emission bounce. Visible backgrounds differ too. The brighter
legacy spotlight obscured some of that discrepancy. These are confounders,
not isolated causal estimates. Noisy reference shadows also affect scores.

### HDR emissive materials: source recovery, not dynamic GI

- [x] Preserve the legacy 64 peak on GLB import. Material Details → Advanced
  PBR → Use Source HDR restores brighter authored emission on request, up
  to 2048 with a common RGB multiplier. The UI test clicks the control,
  checks the draft is isolated, applies it through the project API, saves,
  reopens and verifies the exported GLB factor and strength. A separate
  panel test checks proportional static-bake emission at 64 and 1500.
- [ ] Measure bounced light on nearby surfaces with and without rebuilt
  static probes. Unbaked emissive surfaces do **not** provide dynamic
  bounce. Restoring the emitter alone cannot establish global illumination
  parity, and old static room lighting needs a rebake.

Two 480×270 views per scene on cloud Mesa 25.0.7 llvmpipe Vulkan,
4× MSAA. Compare Playset against Blender 4.3.2 Cycles CPU, 64 fixed
samples, no denoise. Composite native premultiplied RGB over the same
neutral 0.11 backdrop as Cycles. No tone map, exposure fit or clipping.
RGB MAE is the mean absolute linear error, **not** a perceptual score.

| Playset view | Emitter core pixels | Median emission delta: default / restored / Cycles | Whole-frame MAE: default / restored / both off | Other opaque pixels MAE: restored / both off |
| --- | ---: | ---: | ---: | ---: |
| 0 | 1,272 | 63.97 / 1499.91 / 1500.41 | 16.9706 / 2.5271 / 0.00426 | 7.6631 / 0.01274 |
| 1 | 1,245 | 63.97 / 1499.91 / 1500.43 | 16.5960 / 2.4824 / 0.00412 | 7.4795 / 0.01236 |

Subtract the corresponding off plate before taking the emitter median.
Core means all native restored-minus-off channels exceed 1400. Whole-frame
MAE falls about 85% across both views, driven by these very bright pixels.
Other opaque pixels exclude the native emitting silhouette plus a two-pixel
margin (35,517 and 35,428 pixels retained). Their error remains large with
emission active: the reference lights surrounding objects, while the native
unbaked path does not. This diagnostic also includes differences in material
response, reflection, sampling and shadowing. It does not isolate diffuse GI.
Both Sponza views were byte-identical in default, restored and off modes.
No Windows, hardware GPU, playback or FPS claim.

Reproduce from the repo root in a clean shell with Vulkan, Blender 4.3.2,
NumPy and a fresh external directory containing only the [pinned Playset
and Sponza GLBs](../tools/environment-lighting/README.md#fixed-exposure-source-power-comparison).
No imported light actors, no room bake. Use the source-power spot in
both engines. The native audit selects the retained material factors
directly; editor interaction is tested separately.

```bash
set -e
export WORK=/absolute/work
python - <<'PYCONFIG'
from pathlib import Path
from hashlib import sha256
import json, os, sys
sys.path.insert(0, 'tools/environment-lighting')
from run_source_power import HASHES, HERE
root = Path(os.environ['WORK'])
for scene, preset in [('playset', 'spot-bounce-playset'), ('sponza', 'screen-space-sponza')]:
    assert sha256((root / (scene + '.glb')).read_bytes()).hexdigest() == HASHES[scene]
    cfg = json.loads((HERE / (preset + '.json')).read_text())
    cfg.update(width=480, height=270, compare_screen_space=False, compare_spot_bounce=False)
    cfg['light']['source_power'] = True
    (root / (scene + '.json')).write_text(json.dumps(cfg))
PYCONFIG
cargo test --locked -- --test-threads=4
for scene in playset sponza; do
  for mode in default source off; do
    RUST3D_CLASSROOM_GLB="$WORK/$scene.glb" RUST3D_CLASSROOM_MATCH="$WORK/$scene.json" \
    RUST3D_CLASSROOM_OUT="$WORK/$scene-$mode" RUST3D_EMISSION_AUDIT="$mode" \
      cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
  done
done
for off in 0 1; do
  CYCLES_LINEAR=1 CYCLES_THREADS=3 CYCLES_RAW_REFERENCE=1 CYCLES_SPP=64 \
  CYCLES_EMISSION_OFF="$off" CYCLES_ASSET="$WORK/playset.glb" \
  CYCLES_MATCH="$WORK/playset.json" CYCLES_OUTPUT="$WORK/cycles-$off" \
    blender -t 3 -b --factory-startup --disable-autoexec --python-exit-code 3 \
      -P tools/classroom-comparison/render_cycles.py
done
python tools/environment-lighting/compare_hdr.py "$WORK"
```

### UI-03 / UI-04: render controls and local detail | 2027-01-01

The previous Sharpen operation increased saturation around each pixel's
own luma. It could not change a grayscale edge. It now takes four adjacent
luminance samples and applies a bounded scalar gain before single-frame
edge AA or after shutter reconstruction. Zero strength avoids extra taps.
Non-accumulated frames skip out-of-focus neighborhoods. The shutter path
uses already filtered samples and never reads the last sample's depth.

Cloud software Vulkan (llvmpipe), 384×216, two camera positions each,
Sharpen 0 vs 0.65. Mean absolute horizontal/vertical difference of display
luma, in 8-bit code values:

| Scene | Single sample | Four shutter samples |
| --- | --- | --- |
| Khronos Playset | 2.669 → 3.081 | 2.357 → 2.697 |
| Sponza | 5.726 → 6.591 | 5.212 → 5.945 |

The single-sample viewport and movie readbacks matched byte-for-byte
for both settings in both scenes. Higher local contrast is not a realism
score. No frame-rate or Windows GPU claim. Repeat using the existing
`native_classroom_motion_capture` harness with `RUST3D_DETAIL_AUDIT=1`,
`RUST3D_CLASSROOM_GLB`, `RUST3D_CLASSROOM_OUT` and `RUST3D_CLASSROOM_MATCH`
set to the matching spot-bounce-playset or spot-bounce-sponza JSON from
tools/environment-lighting, with width 384 and height 216. The audit
records off/on RGBA8 pairs with and without four-sample integration.

The UI tests cover clicks on 18 preview switches, reset, new saved
defaults, and a VSync toggle in a temporary profile. Native checks cover
grayscale contrast, flat areas, LUT switching and two-view synchronization.
Verify physical display pacing, narrow Windows layouts and animated detail
on the target workstation before closing these checklist entries.

### RN-05 / RN-11 · Glossy detail without placed lights

In a scene without a light rig, the default key treated an averaged normal
as a perfectly smooth surface. Small opposing slopes could therefore make
a mirror-like highlight at a distance. The material shader now applies
the existing normal-map variance after wetness in both lighting paths.
The screen-space reflection (SSR) pass uses the same effective roughness
before deciding whether a pixel can receive reflections. No new texture
fetch, pass, project setting or change to the stored material. Mesh
curvature filtering remains separate and the coat still uses its own
normal. Workflow reference: [Epic’s forward renderer, Normal to Roughness](https://dev.epicgames.com/documentation/en-us/unreal-engine/forward-shading-renderer-in-unreal-engine).

On the cloud CPU Vulkan adapter (Mesa 25.0.7 llvmpipe), the controlled
65×65 metal panel's unresolved normal ridges returned **21.6875 → 1.5127**
in the central linear HDR red channel. The flat panel stayed at 21.8906;
zero normal strength stayed at 22.2344. The authored lamp retained its
28.46875 / 1.09570 flat / ridged readings and passed 72 analytical cases.
The 160×96 reflection test at a roughness cutoff of 0.4 found 1,005
bright reflected pixels on the ridges before the fix and zero afterward.
The four-sample shutter also gave zero; disabling the normal map restored
1,001 / 1,057 pixels for one / four samples. These are controlled cases,
not estimates for arbitrary scenes.

I rejected an unbounded transfer of the authored-light filter to the
fixed key: DamagedHelmet motion RMS increased from 2.20040 to 2.29395.
The fallback now caps added GGX width at half the estimated lost
normal variance after the dead zone and scale. This limits highlight
broadening for small changes on near-flat surfaces.

Full-frame RMS of encoded RGB temporal second differences over eight
384×384 camera positions at −0.5 EV, default light, same source mesh,
camera and textures. The comparison build disables the normal spread
term only; the ninth closer pose is excluded from motion statistics.
The measure includes real camera motion and is not a perceptual score.

| GLB | Before | After |
| --- | ---: | ---: |
| DamagedHelmet | 2.20040 | 2.19867 |
| WaterBottle | 0.57565 | 0.57565 |
| PlaysetLightTest | 2.40435 | 2.40437 |

The three real GLBs showed little overall change, including a slight
increase on Playset. No broad motion-quality gain is established. A fourth
fixture, ABeautifulGame (1,499,072 instanced triangles after expansion),
failed the existing 1,000,000-triangle import guard before rendering; no
geometry was trimmed or limit raised. RN-05 and RN-11 remain open for
wider moving-scene and reflection checks. Windows/P1000 untested.

Reproduce with the external [Khronos sample assets](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models).
Use each asset's `glTF-Binary` version. The models are not part of Rust3D.

- DamagedHelmet: theblueturtle_ (CC BY-NC 4.0), ctxwing (CC BY 4.0); SHA-256 `a1e3b04de97b11de564ce6e53b95f02954a297f0008183ac63a4f5974f6b32d8`.
- PlaysetLightTest: Inter IKEA Systems B.V. (CC BY-NC-SA 4.0); SHA-256 `69bce5a89553139d0cb804213929009689178e977ec3839f7bf08d235d612371`.
- WaterBottle: Microsoft, public domain (CC0), SHA-256 `b337e526fd6a162013c2984aeec163f5fbb4f717252724dfc3f3458bd51df94b`.

```sh
cargo test --locked -- --ignored --nocapture authored_light_ggx_matches_linear_hdr_reference screen_space_reflections_match_camera_projection
for name in DamagedHelmet PlaysetLightTest WaterBottle; do
  RUST3D_PBR_DEFAULT_LIGHT=1 RUST3D_PBR_ASSET="$ASSETS/$name.glb" \
    cargo test --locked imported_material_normal_filter_ab -- --ignored --nocapture
done
```

### AS-05 · Memory-bounded GLB import (partial)

A full [A Beautiful Game](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/ABeautifulGame)
previously failed at one million triangles. The shared importer now
counts placements in the selected scene, including repeated meshes and
triangle strip/fan expansion, before decoding images. It reserves vertex
and UV vectors once, based on that forecast. The current layout supports
1,864,135 candidate triangles within 256 MiB per stream. Degenerate faces
count toward the expansion budget but are still omitted from the draw.
This does not add chunk streaming, lift the single position-accessor cap,
or close the full Bistro acceptance check. Experimental spotlight bounce
still skips meshes above its own million-triangle ceiling.

Cloud check: Linux software Vulkan, Mesa llvmpipe, 1152×720, filmic
display, requested 4× MSAA, two fixed views. The project import, placement,
save and reopen path retained the hash of the vertex stream, six UV sets
and all primitive ranges and material indices. The reopened viewport and
single-time-sample movie readbacks matched byte for byte at each angle.

| Khronos GLB | Rendered triangles | Primitives / materials | Vertex buffer | UV buffer |
| --- | ---: | ---: | ---: | ---: |
| ABeautifulGame | 1,499,056 | 49 / 15 | 161,898,048 B | 215,864,064 B |
| WaterBottle | 4,510 | 1 / 1 | 487,080 B | 649,440 B |

An independent traversal of the original chess GLB counted 1,499,072
candidate faces. Exactly four faces per bishop have collinear positions
(zero cross product), accounting for all 16 skipped faces. No source edits
or decimation. Sizes above are buffer lengths, not total memory or a claim
about Windows, P1000 frame rate, image quality or VRAM headroom.

The ordinary test suite covers the last fitting triangle, first overrun,
strip/fan accounting, incomplete lists and repeated-node rejection before
reserving either stream. A refused import leaves no content copy or asset.
Reproduce with unmodified GLBs from Khronos glTF-Sample-Assets (no bundled
assets): ABeautifulGame by ASWF and Ed Mackey, CC BY 4.0, SHA-256
`bd7133b4b322aae97c589b8839dae8155ad2546acb35ae32a127e722a959d007`;
[WaterBottle](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/WaterBottle)
by Microsoft, CC0, SHA-256
`b337e526fd6a162013c2984aeec163f5fbb4f717252724dfc3f3458bd51df94b`.

```sh
for pair in ABeautifulGame:1499056 WaterBottle:4510; do
  name=${pair%:*}
  RUST3D_IMPORT_SCENE="$ASSETS/$name.glb" RUST3D_EXPECT_TRIANGLES="${pair#*:}" \
    RUST3D_IMPORT_OUT="$OUT/$name" cargo test --locked \
    imported_scene_streams_survive_save_reopen_and_render -- --ignored --nocapture
done
```

### RN-03 / AS-05 · Spotlight coverage after the large-GLB import change

**Two independent problems.** The light-space reflectance pass selected
the main viewport vertex shader. Its stable perspective correction now
reads the scene camera interval, which is absent in the spotlight layout.
Before the shader fix, both imported scenes and the hidden-surface test
failed Vulkan pipeline validation at group 0 binding 1. Dedicated plain
and textured source entry points now share the world-space transform
but project with the light's own matrix. The camera still uses stable
depth. The distant city layers and reopened GLB projection checks pass.

A mesh above one million faces previously had no triangle visibility
tree. That meant reliance on depth evidence, **not** necessarily no
indirect lighting. The atlas now accepts up to the GLB stream budget of
1,864,135 unique, eligible triangles, with lower limits on small devices.
Packing a first-face index times 16 plus a leaf length could lose low
bits in an f32 above 1,048,575. Store count minus one in three bits instead.
All addresses remain exact below 2²⁴. The atlas budget counts singleton
trees as five texels, not four. The 64-instance and 384-node visit limits
remain; incomplete coverage still allows fallback. No ray-tracing hardware
is required.

**Software Vulkan checks, Mesa llvmpipe.** In the controlled room,
a 2,048-face divider blocked all measured red bounce, and moving the
divider clear restored the unobstructed sum (79,381 at full resolution,
79,301 with four shutter samples and MSAA), without a rebuild. An
unrelated foreground strip preserved the red patch (80 codes summed),
whereas a strip across the light path reduced it to zero. The four-sample
long-range and second-bounce checks also passed.

Dense Sources at strength 0.5, filmic, two external scenes, two camera
positions each. The two columns of pixel counts compare to a depth-only
visibility control with the same geometry and lighting, using an absolute
difference above 2 in any 8-bit RGB channel. This measures changed
coverage, not accuracy against a path tracer.

| Scene | Opaque faces | Atlas bytes | Camera 1 | Camera 2 |
| --- | ---: | ---: | ---: | ---: |
| Sponza, 480×270 | 227,326 | 13,402,112 | 16,203 | 20,434 |
| ABeautifulGame, 480×300 | 1,463,728 | 86,147,072 | 60 | 145 |

Each atlas was built once for both camera positions. Native viewport
and single-time movie captures matched exactly. Switching the effect
off released the resident atlas. Chess is a mixed-material case: both
pawn-top materials use transmission, totaling 35,328 faces. Those are
**not** treated as solid blockers. The first regression check expected
every face to be opaque; it failed correctly. The revised check counts
all eligible faces from the original material ranges, requires an exact
match, and verifies that conservative depth fallback stays active for the
mixed model. Sponza is entirely opaque and does not need that fallback.

Use the same chess GLB as AS-05 and the Radiance Sponza conversion
pinned in [the lighting guide](../tools/environment-lighting/README.md).
Set `$ASSETS` to the directory with those two files and `$OUT` to a
writable output directory. These are geometry and consistency checks, not
a physical accuracy score or Windows/P1000 timing. BVH construction and
initial mesh upload can still be expensive. Streaming remains open.

```sh
cargo test --locked spotlight_bounce_recovers_hidden_surface_and_tracks_light -- --ignored --nocapture
for pair in ABeautifulGame:chess sponza:sponza; do
  case_name=${pair#*:}
  RUST3D_SPOT_MESH_AUDIT=1 RUST3D_CLASSROOM_GLB="$ASSETS/${pair%:*}.glb" \
    RUST3D_CLASSROOM_MATCH="tools/environment-lighting/spot-bounce-$case_name.json" \
    RUST3D_CLASSROOM_OUT="$OUT/$case_name" \
    cargo test --locked native_classroom_motion_capture -- --ignored --nocapture
done
```

### AS-01 / RN-12 · Scalar glass thickness and refraction (partial)

The earlier thin pass could tint or soften the background but did not
displace it. The shared lit viewport/capture pass now uses scalar volume
thickness, Snell refraction at fixed IOR 1.5 and Beer–Lambert absorption.
See [material controls and limits](material-texture-filtering.md#thickness-and-refraction).
A first version used only the material scalar. In ABeautifulGame that is
0.22 on a pawn sphere about 0.022 across. It produced an implausible
swirl, so the final shader caps travel at a curvature-estimated chord.
This bound is heuristic for non-spherical surfaces. Neither underlying
model nor its authored values were edited for that test.

Software Vulkan (Mesa llvmpipe): in a 192×128 orthographic test a 0.4 m
glass path with normal (0.6, 0, 0.8) should move an edge by 5.89 pixels.
Both single sampling and 4× MSAA moved it 6 pixels. Red transmittance
was 0.5 with attenuation color (0.25, 1, 1) at 0.8 m. A nearer green strip
did not contaminate the blue background. The tests also cover zero
thickness, mirrored shells, old manifests, invalid inputs, Material Editor
slider interaction, project save/reopen and static GLB export/reload.

The comparison renders use identical lights, mesh, textures, camera and
post-processing, with zero thickness as the control. Counts below are
pixels that changed by more than two encoded values in any RGB channel,
not a quality score. The glass-enabled viewport and single-sample movie
readbacks matched byte for byte. No P1000, Windows, real-time throughput
or offscreen ray-tracing claim.

| Scene | Size | Changed pixels per view |
| --- | --- | --- |
| ABeautifulGame, white and dark pawn | 896×560 | 69,090 / 44,674 |
| TransmissionTest with added scalar thickness | 576×360 | 9,836 / 9,436 |
| Same chart, small horizontal sweep | 384×240 | 5,203 / 5,211 / 5,233 / 5,192 / 5,110 / 5,085 / 5,027 |

The chart is Adobe’s CC0 [TransmissionTest](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/TransmissionTest)
with a 0.06 m scalar volume on transmitting materials only. For its extra
seven-position check, use 384×240 with eye x from −0.096 through +0.096
at increments of 0.032 and the same y, z, target and FOV. This checks
submission parity while moving, not the absence of shimmer. The chess
source is the unmodified AS-05 GLB. Neither asset is included.

```sh
cargo test --locked -- --ignored --nocapture volume_refracts_a_known_edge_without_pulling_foreground glass_shell_matches_separate_layers
python tools/environment-lighting/glass_chart.py "$ASSETS/TransmissionTest.glb" "$ASSETS/Chart.glb"
for pair in ABeautifulGame:chess Chart:chart; do
  scene=${pair#*:}
  RUST3D_GLASS_PATH_AUDIT=1 RUST3D_CLASSROOM_GLB="$ASSETS/${pair%:*}.glb" \
    RUST3D_CLASSROOM_MATCH="tools/environment-lighting/glass-$scene.json" \
    RUST3D_CLASSROOM_OUT="$OUT/$scene" \
    cargo test --locked native_classroom_motion_capture -- --ignored --nocapture
done
```

### RN-08 follow-up · One base tint per continuous glass path

A closed scalar volume tinted the backdrop on both walls. For a single
uniform 30% red base tint this made the background about 9% as bright
as behind clear glass. In the native fixture, linear red relative to
an otherwise identical clear shell rose from 0.089825 to 0.299682.
Two zero-thickness sheets still measured 0.089825. Mirroring the actor
and switching 4× MSAA on or off gave the same ratios. The 6-pixel
displacement, half-strength red absorption and foreground rejection
checks above also passed. Run the two native tests from the scalar
thickness section to reproduce.

Continuous volumes omit the rear tint draw but keep both surface draws,
including Fresnel, specular and emissive terms. The front filter remains
in physical entry order when actor winding is reversed. Alpha-blended,
cutout and texture-masked transmission keep independent filters, as do
thin sheets and custom shaders. Unlike a full path tracer, this assumes
the viewer is outside a closed shell and has no exit refraction.

The same chess and Adobe chart camera presets were rendered again on
software Vulkan. At both angles in both scenes, the zero-thickness control
was unchanged byte for byte; the volume preview matched the single-sample
movie capture. The chart registered 12,607 and 12,297 pixels different
from the thin control (>2 encoded RGB codes in any channel).
Chess registered 73,055 and 55,023. Against the previous refracted build
(0ac956e), in a radius-80-pixel disk centred at (448, 255) on the green
pawn, mean encoded RGB rose from (19.76, 30.51, 23.85) to
(28.25, 38.93, 31.92) with identical exposure, geometry and light.
These are display values, not linear radiometric measurements. No
channels reached 254 in that disk. Windows hardware remains untested.

### RN-05 follow-up · Narrow highlights between 4× sample positions

- [x] Compare the new distribution estimate against the previous 4×
  shader, keeping geometric curvature filtering on for both.
- [ ] Profile this branch on the P1000 and check glints on moving
  reflective environments. This only addresses direct highlights.

Use the same Khronos glTF fixtures as above, with both scene files and
their dependencies under RUST3D_GLASS_FIXTURES. Run:

    cargo test --locked narrow_highlights_in_motion -- --ignored --nocapture

Cloud Vulkan (llvmpipe), 288×192, six camera positions per row. The
reference is 1152×768 1× Rust3D averaged in linear RGB over 4×4 pixels,
not a path tracer. Motion RMS measures the error in consecutive frame
differences. Both measures cover the entire frame. TAA, SSAO and rough
transmission filtering were disabled to isolate direct highlights.

| Scene | RGB RMS, old → new | Motion RMS, old → new |
| --- | ---: | ---: |
| TransmissionTest, outdoor | 0.170357 → 0.164500 | 0.161179 → 0.157946 |
| TransmissionTest, studio | 0.036836 → 0.032304 | 0.033978 → 0.032800 |
| FlightHelmet, outdoor | 0.050564 → 0.050566 | 0.051618 → 0.051619 |

All 18 new viewport captures matched their movie samples byte for byte.
Mean linear RGB shifted by less than 0.01% in each case. The helmet
changed slightly for the worse (under 0.004% in both metrics). The
studio peak also rose from 33.19 to 34.81 against a 30.69 reference.
Lower average error does not mean every bright pixel is more accurate.
The check requires at least 1% improvement in both errors on each glass
setup, no more than 1% regression on the helmet, and under 1% mean drift.
The separate glass_mask_motion_against_spatial_reference check retained
rough transmission filtering and passed in both lighting setups.

### RN-05 follow-up · Camera ray footprint on moving glints

- [x] Differentiate the camera ray across both direct-highlight grids
  and check peak intensity **before** tone mapping.
- [ ] Check textured helmet reflections, close-range local lights, and
  hardware cost on the P1000. This is not an environment-filter fix.

Reproduce with the same RUST3D_GLASS_FIXTURES directory as above:

    cargo test --locked view_footprint_in_motion -- --ignored --nocapture

Software Vulkan, same six views per setup, same 288×192 output and
1152×768 linear reference as the preceding test. The baseline holds the
view direction constant within a pixel (ed96eea). The peak is the
brightest linear RGB channel across all six frames, not a percentage of
clipped pixels. The reference is a supersampled Rust3D image, not an
independent renderer or a photograph.

| Setup | RGB RMS, old → new | Motion RMS, old → new | Peak, old → new (reference) |
| --- | ---: | ---: | ---: |
| Glass, outdoor | 0.164500 → 0.153683 | 0.157946 → 0.150521 | 126.375 → 117.188 (117.127) |
| Glass, studio | 0.032304 → 0.026458 | 0.032800 → 0.031367 | 34.813 → 30.672 (30.686) |
| FlightHelmet, outdoor | 0.050566 → 0.050587 | 0.051619 → 0.051621 | 8.328 → 8.328 (7.726) |

Updating only the 4×4 grid worsened studio motion RMS by 5.0% despite
better still frames. Applying the same derivative at partially covered
pixels and on the coarse grid instead reduced studio motion RMS by 4.4%
and outdoor glass motion RMS by 4.7%. Mean RGB shifted by less than
0.016% in each setup. All 18 new previews matched movie samples exactly.
The helmet's motion error increased 0.004% and peak remained 7.8% high.

The glass regression test requires the previous frame and motion error
limits plus a halving of peak error or agreement within 1% of reference.
See [view-direction filtering](material-texture-filtering.md#view-direction-within-a-pixel).

### RN-05 follow-up · Normal-mapped metal in motion

- [x] Check resolved tangent-space slope filtering on two textured
  objects and the glass controls, using the same camera sequences.
- [ ] Resolve the single brightest metal sample without darkening the
  surface. Profile on the P1000 before recommending a performance tier.

Use the same RUST3D_GLASS_FIXTURES as above. Set RUST3D_GLINT_BOTTLE to
the Khronos glTF Sample Assets WaterBottle.glb to include the holdout.
The bottle uses a zero target, distance 0.50 and the same six yaw angles.

    cargo test --locked mapped_highlights_in_motion -- --ignored --nocapture

Software Vulkan, 4× MSAA, 3336a81 vs resolved slopes. Same high-resolution
1× reference and pre-tone-map linear measurements as the view-ray test.
The 24 new previews matched their corresponding movie samples byte for byte.

| Setup | RGB RMS, old → new | Motion RMS, old → new |
| --- | ---: | ---: |
| FlightHelmet, outdoor | 0.05058654 → 0.04973772 | 0.05162149 → 0.05112214 |
| WaterBottle, outdoor | 0.00974895 → 0.00973347 | 0.00355335 → 0.00355096 |
| Glass, outdoor | 0.153683 → 0.153683 | 0.150521 → 0.150521 |
| Glass, studio | 0.026458 → 0.026458 | 0.031367 → 0.031367 |

The helmet's mean RGB changed by −0.020%. Its brightest channel remained
8.328 versus a sequence reference maximum of 7.726. A separate unlit
material-ID capture located that sample on MetalPartsMat at (217, 71)
in the sixth frame. At that exact pixel the reference red was 6.440,
not 7.726. Temporarily omitting normal maps from both renders reduced
the red discrepancy from 1.888 to 0.187. This isolates a contribution
from mapped detail, not a reason to remove it: the shipped path keeps
all the maps. The slope estimate helped on average but did not fix this
particular sample. The bottle peak was also unchanged at 19.672 vs 18.936.

### RN-07 / EX-08 · Keep saved lighting and grading in headless jobs

- [x] Prepare the owned HDR panorama without relying on a GUI tick.
- [x] Share the editor's color LUT binding and immutable capture programs
  with headless jobs. Each job still owns its frame history.
- [x] Reject a failed project LUT on display exports before publishing.
  Allow scene-linear and data-only EXR to bypass the display LUT.
- [ ] Check a full film sequence and MP4 / EXR output on Windows hardware.

Regression check against 643a295, Linux software Vulkan (llvmpipe
LLVM 19.1.7). Each 96×64 test saves a project, reopens it through the
headless queue and checks the actual PNG or the failed-job record.

| Test | Before | After |
| --- | --- | --- |
| Studio, constant red 2³ cube | Center RGB 35, 42, 52 | 255, 0, 0 |
| Outdoor, green 2:1 HDR backdrop, resume enabled | HDRI not ready | 0, 255, 0 |
| Selected cube missing | Reported success and wrote a frame | Failed with the file path; no output folder |

These are signal checks, not realism or speed scores. Separate headless
tests verified checkpoint reuse, rejection of a changed scene and
protection of existing output. The format rule for MP4 and EXR was
unit-tested, not validated via encoded movies or EXR pixel readback here.

    cargo test --locked failed_lut_only_blocks_display_outputs
    cargo test --locked -- --ignored --test-threads=1 headless_saved_look headless_resume_reuses_checkpoint headless_mrq_reports_success

### RN-07 follow-up · Verify mixed deliverables and protect saved settings

- [x] Decode display and linear exports from the same saved HDRI project.
- [x] Honor the sRGB toe in .cube input and output instead of using gamma 2.2.
- [x] Reject a corrupt project settings file before publishing any frame.
- [ ] Verify on Windows/P1000 and on a full-duration complex sequence.

On Linux software Vulkan (llvmpipe), a 96×64, two-frame headless queue
alternated PNG, scene-linear EXR, MP4 and display-graded EXR. Against
00edd4d the constant (0.75, 0.25, 0.5) sRGB transform changed the PNG
center from (193, 62, 128) to (191, 64, 127); decoded MP4 changed from
(192, 60, 127) to (190, 62, 126). Both frames agreed. Display EXR matched
the linearized PNG within 0.002 per channel; linear EXR preserved the
source (0.125, 4.0, 0.25, 1.0) without applying the cube. The studio
viewport returned (5, 15, 127) for a dark (0.02, 0.06, 0.5) swatch.
The separate 64×48 emitter test preserved the 4.0 peak and associated
alpha and measured 3.002/255 mean absolute decoded MP4 vs PNG RGB error.

A malformed settings file previously produced a completed job with
fallback settings. That case now fails with a repair message and no
output directory. The failure is tracked separately from the editor's
transient status. Projects with no settings file still open normally.
The shared render path is tested using FFmpeg and ffprobe for file checks:

    cargo test --locked -- --ignored --test-threads=2 mixed_queue_keeps broken_saved_settings_stop film_curve_and_range_grades_change_rendered_pixels headless_saved_look exr_hdr_and_associated_alpha_and_sdr_mp4_match_contract

### EXR depth and motion at cuts · 2027-01-01

- [x] Reset camera vectors on the first requested frame, authored cuts
  and edit boundaries, including adjacent copies of the same retimed shot.
  Clip history to the requested start, not the checkpoint resume point.
- [x] Use the render gate, dilated camera time, orthographic projection
  and output-pixel scale when reprojecting EXR camera motion.
- [x] Keep the rigid blur row list aligned with spawned movie instances.
- [ ] Verify a moving production sequence on Windows/P1000. Independent
  deformations are not represented by the camera-only EXR channel.

Cloud Vulkan (llvmpipe): a 96×64 perspective-to-orthographic cut produced
a 46.574 px peak false motion component on 4ff605c. The corrected cut
is zero. A 0.125-unit orthographic pan over a 4-unit frame height now
gives 2 px instead of a spurious 47.5 px peak; the 64×96 Unlit variant
at 125% scale gives 3 px. A moving prop retained its Fast shutter blur
with a hidden actor before it: no channel differed by more than 2/255
versus removing that actor; disabling blur changed 1,680 channels above
the same threshold. These are diagnostic fixtures, not a realism score.

Workflow reference: [Epic render passes](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-render-passes-in-unreal-engine).
Rust3D reports backward displacement in pixels, not normalized UVs.

The Unlit cine camera fixture decoded a 300.25-unit surface at 300.25,
normal (0, 0, 1), nonzero ActorColors and all-zero empty background. The
data output uses pre-display half-float channels, not 8-bit preview colors.
Z splits its f32 bits across three exact integer components before readback;
this does not increase the precision of geometry or the hardware depth test.

    cargo test --locked -- --ignored --nocapture --test-threads=2 movie_aov_test exr_multipass_export one_shading_motion_vectors movie_cut_reopens_without_bleed retimed_bloom_reaches_png_export orthographic_fbx_preview_and_movie mixed_queue_keeps

### RN-05 · Correlated normal and roughness samples in motion

- [x] Reduce the error at the previous maximum AND overall frame and
  motion RMS on the textured helmet. Compare the same channel at the same
  pixel and time, in addition to measuring the sequence peak.
- [ ] Recover the remaining WaterBottle motion loss without trading away
  the helmet improvement. Check moving authored local lights, thin
  silhouettes, P1000 frame time and shader cost before recommending a tier.

Cloud Vulkan (llvmpipe), 4× MSAA compared with the same shader with
TEXTURED_FOOTPRINT disabled (aa23bb0 behavior). Six views per setup,
288×192, reference averaged from 1152×768 at 1×. Errors are linear RGB RMS
and RMS of frame-to-frame differences against that reference. This is
a sampling check against Rust3D itself, not a path-tracing accuracy test.
All 24 viewport images matched their corresponding movie samples.

| Setup | RGB RMS before → after | Motion RMS before → after |
| --- | ---: | ---: |
| FlightHelmet, outdoor | 0.04973772 → 0.04858500 | 0.05112214 → 0.04964138 |
| WaterBottle, outdoor | 0.00973347 → 0.00972474 | 0.00355096 → 0.00357134 |
| TransmissionTest, outdoor | 0.153683 → 0.153683 | 0.150521 → 0.150521 |
| TransmissionTest, studio | 0.026458 → 0.026458 | 0.031367 → 0.031367 |

Helmet red at (217, 71) on view six: 8.328 → 7.145 vs 6.440,
62.7% less absolute error. Its sequence peak moved below the reference
(8.328 → 7.180 vs 7.726). Mean helmet RGB shifted by −0.008%.
A 2×2 estimate reduced temporal error but increased helmet frame RMS,
so it was rejected. The selected 4×4 footprint reduced both on the helmet.
Bottle motion error rose 0.57%, within the 1% holdout tolerance, not a win.
The bottle peak remained 19.672 vs 18.936. No scene-dependent settings.

With RUST3D_GLASS_FIXTURES and RUST3D_GLINT_BOTTLE as above:

    cargo test --locked textured_footprints_in_motion -- --ignored --nocapture

### RN-05 / RN-11 · Camera distance must not steer orthographic reflections

- [x] Match parallel camera rays in surface lighting, the Reflections view,
  transmission, MSAA highlight derivatives and the SSR/GI material passes.
  Height and aerial fog now use the distance along each pixel's ray and
  height fog starts at that ray's image-plane origin.
- [ ] Check moving outdoor glass on Windows/P1000. This test does not
  validate cloud parallax, volumetric spotlight scattering in orthographic
  views, or off-screen reflection accuracy.

[Orthographic camera workflow reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/orthographic-camera-in-unreal-engine).
Rust3D already used parallel rays for picking and SSR tracing, but the
surface shader aimed each pixel at the central eye. Pulling back without
changing the orthographic framing therefore moved highlights.

Cloud Vulkan (Mesa llvmpipe), 128×80, material-panels.glb with mapped paint
and coated glass. Distance 1 → 8 m, fixed 2 m image height, no fog, no TAA
or screen AO. Changed pixels (at least 3/255 in one RGB channel), old
shader at 58f4ba8 → corrected:

| Lighting | Lit 1× | Lit 4× MSAA | Reflections 1× |
| --- | ---: | ---: | ---: |
| Studio | 1,953 → 0 | 1,939 → 0 | 5,158 → 0 |
| Outdoor | 0 → 0 | 0 → 0 | 5,158 → 0 |

All six dolly pairs had zero peak linear RGB difference after the fix;
outdoor Lit previously had a small 0.00107 peak below the display threshold.
Six preview/movie pairs matched. The perspective control still responded
to distance at matched panel size (1,953 and 6,200 changed pixels).
In a separate diagonal 8-pixel pan with height fog, comparing the same
4,784 locations after alignment, studio drift fell from 2,430 pixels to
zero and outdoor drift from 2,348 to zero. Fog may still change on a
dolly as the path length changes. This is a projection invariant, not a
photorealism score.

    cargo test --locked parallel_rays_keep_orthographic_materials_stable -- --ignored --nocapture

### RN-10 / RN-12 · Orthographic camera volumes

- [x] Trace authored clouds and the existing spotlight fog from per-pixel
  origins for orthographic cameras. Leave cardinal drafting views neutral.
- [ ] Point volumetric shadows and P1000 timings remain open; see the RN-10 local sun check below.

[Cloud rendering reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-cloud-component-in-unreal-engine)
and [volumetric fog reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine).
The previous renderer skipped the background, froze the cloud clock and
disabled shaft scattering for every parallel projection. No new render
pass, texture or sampling loop. Enabling the existing effects does cost
shading time on cameras that previously skipped them.

Cloud Vulkan (Mesa llvmpipe) against 483c318. Both new checks failed
before the change. At 64×64, two seconds of wind changed 1,384 red
samples by more than 2/255 (previously zero). An 8 m pan changed 600;
aligning by eight pixels left zero over threshold in the overlap. Seeking
to zero reproduced the initial frame; preview matched the movie sample.
At 256×256 with one spot and height fog, centre red off/open/blocked was
35/35/35 before and 35/154/35 after. An opaque foreground stayed at 33
with or without the beam. Preview matched offscreen capture. Perspective
controls, editor grid and parallel material regressions passed too.

    cargo test --locked -- --ignored --nocapture orthographic_clouds_use_per_pixel_origins spotlight_fog_is_occluded_in_preview_and_capture

### RN-02 / RN-05 · Mesh emission between room-probe directions

- [x] Sample small HDR surfaces directly at the centre and all active
  spatial diffuse probes. Keep specular mips and secondary transport
  independent. Compare a fixed receiver as the camera tilts past the light.
- [ ] Check animated emissive changes without a rebake, textured emitters
  in a cluttered scene and performance on Windows. These are not Lumen
  parity or full-scene accuracy results.

[Reference behavior: emissive lighting](https://dev.epicgames.com/documentation/en-us/unreal-engine/lumen-global-illumination-and-reflections-in-unreal-engine).
The former baker aimed extra rays at emitters from secondary surfaces only.
The primary cube could still miss a bright sign or charge an entire cell for
a tiny hit. The new estimator combines the same cube and 256 stratified
emitter samples by their angular densities. It weights only emission,
not the reflected light at that hit. No new runtime buffer or pass. Older
HDR-emitter caches require **Build > Bake Room Lighting**.

Isolated square panel, emission (1024, 256, 32), 1 m above probe. Red
constant spherical harmonic coefficient versus exact solid angle × 1024
× 0.2820948. Offset is per axis in the plane. Not a pixel error metric.

| Width (m) | Offset (m) | Before | After | Analytic |
| ---: | ---: | ---: | ---: | ---: |
| 0.02 | 0 | 0 | 0.115534 | 0.115534 |
| 0.02 | 0.03125 | 1.124821 | 0.115196 | 0.115197 |
| 0.02 | 0.60 | 0.506685 | 0.051216 | 0.051223 |
| 0.20 | 0 | 17.789670 | 11.450564 | 11.440390 |
| 2.00 | 0 | 605.003050 | 605.063660 | 604.997600 |

Worst relative error across these five cases: 889% → 0.089%. The large
panel regressed slightly (0.0009% → 0.011%). All five reflection mip
chains stayed identical. A solid divider blocked the panel, and clipping
one of two differently colored emitters removed that contribution. The
local bounce audit now holds the primary estimator fixed across secondary
sampling variants; do not compare new absolute values to historical runs
without regenerating their controls.

Cloud Vulkan (Mesa llvmpipe), 160×120. One 2 cm panel in a controlled
lighting volume; sampled the same matte floor point while tilting until
the panel was out of frame. Red display codes (0–255):

| Lighting and panel offset | Unbaked, off-screen | Old grid, off-screen | New bake, five poses |
| --- | ---: | ---: | --- |
| Studio, 0 | 45 | 0 | 91, 91, 91, 91, 91 |
| Outdoor, 0.03125 m | 170 | 255 | 162, 162, 162, 162, 162 |

The unbaked control uses the engine's ambient fallback; it is not a
ground truth. The analytically checked quantity is probe energy above.
All ten preview frames matched their respective movie samples. No screen
space GI or camera-specific gain was required.

    cargo test --locked primary_mesh_emission_is_stable_between_probe_rays -- --nocapture
    cargo test --locked offscreen_emission_survives_camera_tilt -- --ignored --nocapture

### RN-02 · Textured mesh-light sampling

[Emissive mask workflow reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-emissive-material-input-in-unreal-engine).
A mostly black material can have a large emitting triangle but only a
narrow lit region. The old proposal used the same density over that
entire triangle. The new room bake builds an equal-area hierarchy from
filtered surface brightness and samples both the face and a patch within
it. A small uniform sampling component preserves coverage away from bright
patches. Primary and secondary gathers use the corresponding density when
weighting their other rays. The hierarchy guides sampling only: a normal
visibility query must still hit the selected face.

Measured against 5789740. Each case uses a one-metre square one metre
above a probe. Only one column of the texture emits. Metric: absolute
relative error in the constant red diffuse SH coefficient against the
strip solid angle. Linear-filter references integrate the tent footprint
with 64 shifted rectangles. This is not an image-wide or UE parity score.

| Texture width / column | Filter | Before | After |
| --- | --- | ---: | ---: |
| 64 / 0 | nearest | 62.21% | 0.98% |
| 64 / 14 | nearest | 86.85% | 1.37% |
| 64 / 32 | nearest | 60.51% | 0.13% |
| 64 / 41 | nearest | 4.94% | 0.20% |
| 128 / 63 | nearest | 25.93% | 0.82% |
| 64 / 21 | linear | 49.80% | 2.39% |
| 128 / 96 | linear | 70.64% | 0.47% |

Mean across seven cases: 51.56% → 0.91%. The first version still
overweighted a nearest-filter edge. At an exact patch boundary, the
denser adjacent proposal now wins over the dark cell. A separate
secondary gather measured 0.06882 red against a 0.06872 numerical
reference and zero behind a solid blocker.

Cloud Mesa llvmpipe Vulkan, 160×120: the fixed matte floor point stayed
at red code 104 in the studio (64/14 nearest) and 155 outdoors (128/96
linear) over five tilt positions each as the bright strip left the view.
The uniform panel controls remained 91 and 162 respectively. All 20
preview frames matched the corresponding movie samples. No P1000 timing,
animated light updates or production city-scale validation yet.

    cargo test --locked textured_
    cargo test --locked every_mask_cell
    cargo test --locked offscreen_emission_survives_camera_tilt -- --ignored --nocapture

### Screen-space bounce: orthographic reach and 4× MSAA edges

In the shared display and SDR movie shader the world-distance fade used
eye depth even when an orthographic camera had a fixed vertical span.
The new scale is the distance that would give the same span in the
45° orbit view. Perspective cameras still use the surface depth. The
screen-space search disk is unchanged.

MSAA resolves color across samples but selects the nearest depth. When
a dark angled surface cuts across a bright wall this can transfer some
of the wall color back onto the wall as false indirect light. Reuse
the four depths from normal reconstruction to identify where the
opposite neighbor departs from the source plane. Limit the source RGB
to the lesser of the edge and the inward neighbor per channel. Validate
diagonals against the plane at corners. This costs an extra color read
at suspect edges and a depth check at corners, not a new render target.
It cannot recover per-sample radiance, and can attenuate real one-pixel
features, especially on highly curved surfaces.

Controlled tests on software Vulkan (Mesa llvmpipe), 200×128, GI strength
1, 40 px radius, TAA off. Measure positive red-channel display differences
between GI on/off on a 45×80 receiver patch, not linear power or frame-wide
image quality. With a red card in front of the receiver, an orthographic
dolly through 1.1, 2, 4, 8 and 16 m used to lose all measured bounce at
the closest position. At both 2.5 and 3.5 m vertical spans and 1×/4×,
the patched bounce stayed nonzero with zero measured drift and exact
preview/movie agreement across all 20 receiver patches.

For eight lateral positions spaced 3 mm apart (4× MSAA), the black-card false bounce
sum dropped from 193 to 0 in perspective and 255 to 0 in orthographic.
A first attempt rejected every edge, losing too much of the red card's
light. Keeping the same projection scale for each row:

| Red card, sum over pan | 1× control | 4× reject edges | 4× inward limit |
|---|---:|---:|---:|
| Perspective | 20,768 | 17,775 | 20,343 |
| Orthographic (3 m) | 14,379 | 12,122 | 14,316 |

The 1× column is a check against excessive removal, not path-traced
ground truth. All black-card patches agree between preview and movie.

    cargo test --locked --bin rust3d -- --ignored --nocapture screen_space_gi_

Scene regression: use the [lighting harness](../tools/environment-lighting/README.md)
with the pinned Sponza and PlaysetLightTest assets. Use screen-space-sponza.json
and spot-bounce-playset.json (set the latter to 480×270, compare_spot_bounce
false, compare_screen_space and expect_ssr true). Two poses per scene,
4× MSAA, TAA off, GI 0.25 with 12 px radius, preview and four-sample movie.
Against 29bb237, all 16 GI-off and SSR-only SDR controls were byte
identical. Of 129,600 pixels per GI frame, 21–35 on Playset and 18–58
on Sponza changed by more than two codes in any RGB channel. Summed
positive RGB GI-on minus GI-off contributions retained 98.9–99.2%
and 90.6–91.0% respectively, compared with 78.0–80.4% and 69.8–71.7%
for the rejected edge-discard variant. These scene deltas measure scope,
not accuracy. No P1000 performance or off-screen GI claim.

### RN-04 (partial): contact shading for miniature scenes

The camera-depth AO shader used a 12 mm bias even for a 10 mm search
radius. A surface inside that radius could never clear the bias. Below
42 cm, the bias, falloff start and minimum distance now shrink together
with the radius. The default and larger radii retain the old distances.
A zero radius also disables the preview indicator and avoids requesting
a depth pass just for AO. No extra samples, assets or textures are needed.

[Native reproduction](../tools/environment-lighting/README.md#close-up-ambient-occlusion-rn-04)
on cloud Mesa llvmpipe Vulkan, two views per external GLB at 320×180.
Scaled all geometry, camera, clip distances and AO radius by 1/42.
Values sum positive display-code differences between AO off and on.
The last column is the sum of absolute per-channel changes in that
signal divided by the full-size sum, not a photorealism score.

| Scene / pose | Full, 42 cm | Old 1 cm | New 1 cm | Relative difference |
|---|---:|---:|---:|---:|
| Playset 0 | 32,435 | 0 | 32,410 | 0.24% |
| Playset 1 | 32,552 | 0 | 32,543 | 0.19% |
| Sponza 0 | 117,365 | 0 | 117,196 | 0.65% |
| Sponza 1 | 119,468 | 0 | 119,405 | 0.69% |

Both AO-off images and the full-size AO image per pose matched
efd0c94's shader byte for byte. This isolates scale response, not
agreement with a path tracer. Camera-depth resolution and clipping
still limit small features. Directional and spotlight contact rays
are independent, and this does not establish temporal stability or
hardware performance.

At 128×128 and 10 mm radius, a 3 mm gap darkened 444 perspective and
436 orthographic pixels by over two red codes, with exact single-sample
preview/movie agreement. A flat receiver, a 15 mm gap and zero radius
remained unchanged. The separate PNG queue regression also passed at
one and two shutter samples.

### RN-04 · Scale short contact rays independently of AO (partial)

Spot and directional contact lengths under 25 cm now scale the normal
offset, receiver plane bias, gap and thickness tolerances together.
Ground taps and the neighbor confirmation share the same thresholds.
No additional depth reads, taps or buffers. Fixed thresholds previously
missed small details and could accept unrelated layers in other scenes.

[Scale check](../tools/environment-lighting/README.md#short-direct-contact-shadows-rn-04)
on Mesa llvmpipe Vulkan, 320×180, 4× MSAA, two poses per GLB. Scale geometry,
camera, clip distances and directional contact reach together by 1/25.
Values sum the positive display-code darkening vs contacts off. The last
column sums the absolute per-channel differences in that signal between
the full and new miniature views, divided by the full-size signal.

| Pose | 25 cm full | 1 cm prior | 1 cm new | Relative difference |
|---|---:|---:|---:|---:|
| Playset 0 | 55,587 | 5,672 | 55,827 | 0.44% |
| Playset 1 | 59,909 | 6,205 | 59,807 | 0.46% |
| Sponza 0 | 170,853 | 280,792 | 170,533 | 0.56% |
| Sponza 1 | 168,392 | 308,336 | 168,159 | 0.40% |

All 12 contacts-off and original-scale controls matched the 6a28577
shader byte for byte. With a separate 4.92 mm spotlight blocker at three
camera positions, 10 mm reach darkened the center red channel from 232
to 104; 2 mm reach did not. Blue fill stayed unchanged. All three 256×256
preview and single-sample movie pairs matched exactly. This is a check of
scale behavior, not offline accuracy. Screen-edge losses, full moving
sequences, thin silhouettes and P1000 performance remain open.

### RN-12 · Keep post effects registered under radial distortion (partial)

At f4f41dd, radial distortion moved the central colour lookup but left
focus depth, bokeh taps and several lighting terms at the output position.
It could also stretch the last colour into the camera bars. Both the SDR
preview and the shutter accumulator now choose the scene coordinate once,
using the pixel centre relative to the film gate. The lens dirt mask,
vignette and grain remain in output coordinates. This does not add a
render target, a geometry pass or extra bokeh taps.

**Reproduction.** Use the [pinned GLBs](../tools/environment-lighting/README.md)
named `sponza.glb` and `playset.glb`. The check imports them without changing
materials. It takes the first two cameras and clip limits from
`sponza-direct.json` and `spot-bounce-playset.json`, not those presets' lights.
For the baseline, apply only the new test to f4f41dd.

    RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d native_lens_registration_in_motion -- --ignored --nocapture

Cloud Vulkan, Mesa 25.0.7 llvmpipe, 240×144, 4× MSAA, no TAA or screen
AO. Skylight, bloom 0.28 (threshold 0.08), SSR 0.5, GI 0.35, outline 0.25,
preview FXAA and an intentionally strong normalized blur radius of 0.10.
Sponza: 1.5 aspect, 7 m focus. Playset: 2.0 aspect, 2.3 m focus. Each
scene covers two previews plus one moving two-sample movie exposure at
distortion +0.00025, −0.12 and +0.12. The CPU independently remaps the
zero-distortion result of each path in double precision, skipping samples
within 0.0001 pixel of a texel tie. Count a pixel if any RGB channel differs
by more than one 8-bit code; also require the bars to be unchanged.

| Scene | Mismatches across nine frames, before → after | Movie at −0.12, before → after |
| --- | ---: | ---: |
| Sponza | 131,684 → 0 | 21,595 → 0 |
| Playset | 40,254 → 0 | 7,647 → 0 |

The Sponza mismatches included 3,456 changed bar pixels per frame.
This checks registration, not photorealism or a calibrated physical lens.
Nearest-texel resampling and edge clamping can still cause shimmer and
stretch; raw linear EXR is deliberately outside this display effect.
No hardware performance or Windows result. Reference: Epic's
[camera calibration overview](https://dev.epicgames.com/documentation/unreal-engine/camera-lens-calibration-overview)
and [cinematic depth of field](https://dev.epicgames.com/documentation/unreal-engine/cinematic-depth-of-field-in-unreal-engine).

### RN-12 · Smooth the onset of depth of field (partial)

At eb7fef5 a 0.75 px blur radius suddenly enabled the disc gather and
disabled local preview AA and sharpening. In SDR preview and movie samples
the existing depth-rejected disc now fades in from 0.5 to 1.5 px, holding
its sample positions at the 1.5 px footprint during the fade. Preview
detail filters fade out using the widest radius in their neighborhood.
No additional render target or taps per gather; pixels in the transition
may now run both filters. This is a sampling approximation, not a change
to the camera lens equation or a physical bokeh reference. See Epic's
[Cinematic Depth of Field](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-depth-of-field-in-unreal-engine)
for the underlying camera workflow.

Use the same [two pinned GLBs](../tools/environment-lighting/README.md)
and camera presets as the lens registration test. For the baseline apply
only the new test to eb7fef5.

    RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d native_small_defocus_ramp -- --ignored --nocapture

Cloud Vulkan (Mesa 25.0.7 llvmpipe), 192×108, 4× MSAA, sky light, no TAA
or screen AO. Fixed focus: Sponza 0.60 m, Playset 0.25 m. Sweep lens factor
× image height from 0.50 to 1.50 px in 20 equal steps; actual radius varies
with depth. Preview uses camera 0 with sharpen 0.4 and one spatial filter.
Movie repeats the same two camera poses inside each shutter without
sharpen or spatial AA. Only blur strength changes between exposures.

Largest adjacent sum of absolute 8-bit RGB differences divided by the
sharp-to-endpoint difference for that run (smaller means less change
concentrated in a single step; limit 15%). The first frame must match
disabled DoF exactly, and the endpoint must produce measurable blur.

| Scene | Edge AA, before → after | FXAA, before → after | Movie, before → after |
| --- | ---: | ---: | ---: |
| Sponza | 31.62% → 7.57% | 50.14% → 10.22% | 25.76% → 7.21% |
| Playset | 33.69% → 6.38% | 50.48% → 11.03% | 41.39% → 6.68% |

Endpoint differences retained 92.6–98.2% of baseline. This isolates the onset
of defocus, not large-radius tap stepping, temporal AA, individual pixel
outliers or gameplay frame time. No Windows/P1000 measurement yet.

### RN-12 · Reduce stepping in larger defocus discs (partial)

On f6d54e7, a ray rounding to the next texel could replace a whole
highlight in one frame. SDR preview and shutter accumulation now interpolate
between the footprints at radii 1.5, 2, 3, …, 14 px. Reject nearer surfaces
at each endpoint separately and interpolate both colour sums and accepted
weights before dividing. Otherwise the edge of a sharp foreground object
could tint or darken the background. No extra pass or history. A fractional
disc can now cost up to 24 colour/depth pairs instead of 12. Identical
coordinates, integer radii and the small-disc fade skip the second fetch.
Windows and P1000 cost remain unmeasured.

Use the preceding [pinned scenes](../tools/environment-lighting/README.md),
cameras, lighting, focus, MSAA and 192×108 settings. For the baseline use
only the new capture test on f6d54e7.

    RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d native_large_defocus_ramp -- --ignored --nocapture

Sweep lens factor × gate height over 1.5–2.5, 5.5–6.5 and 11.5–12.5 px
in 0.125 px increments. As above, actual radii vary by depth. For each
of the seven interior frames per sweep, count a pixel once if any 8-bit
RGB channel changes slope by more than four codes:
`abs(previous - 2 * current + next) > 4`. No comparison spans a sweep
boundary. This checks temporal spikes, not absolute optical accuracy.
Each row has 435,456 pixel comparisons. Test limit: <0.5% per row.

| Mesa 25.0.7 llvmpipe Vulkan | Spikes before → after | Sum of RGB differences across the three sweep endpoints, before → after |
| --- | ---: | ---: |
| Sponza FXAA | 7,645 → 16 | 192,286 → 162,050 |
| Sponza two-pose shutter | 2,275 → 0 | 145,209 → 120,975 |
| Playset FXAA | 3,757 → 372 | 130,877 → 129,536 |
| Playset two-pose shutter | 1,053 → 422 | 108,556 → 110,614 |

Across all four cases the separate sharp-to-strong-blur RGB difference
(lens factor × gate height = 32 px, 14 px radius cap) was unchanged.
That is not a claim of pixel equality throughout the sweep. The synthetic
edge check also covers the 1.75 px midpoint and near-colour rejection.
The gather is still sparse; highlights can still break up, especially in
Playset. No TAA, independently moving subjects or linear EXR tested here.

### RN-12 · Subpixel chromatic aberration in SDR (partial)

At cfa32a7, intensity 0.10 produced exactly the same output as Off:
the maximum shift per axis was 0.4 px and rounded away. Larger values
jumped at half-pixel boundaries. Evaluate direction at pixel centres,
clamp both red and blue lookups to the film gate's outer texel centres,
and sample linear HDR with the existing bilinear sampler. This replaces
two nearest reads with two filtered reads, not an extra render pass.
The sampler is available independently of the bloom switch. No settings
schema or default change. Workflow reference: Epic's [Chromatic Aberration
controls](https://dev.epicgames.com/documentation/en-us/unreal-engine/post-process-effects-in-unreal-engine).

    RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d native_chromatic_film_gate -- --ignored --nocapture

Apply the capture test alone to cfa32a7 for the baseline. Use the
[pinned GLBs](../tools/environment-lighting/README.md) named sponza.glb
and playset.glb, cameras and clip planes from sponza-direct and
spot-bounce-playset respectively. Mesa 25.0.7 llvmpipe Vulkan, 241×145,
4× MSAA, sky light, no TAA, screen AO, bloom or tone curve. Two previews
and a two-pose shutter exposure per scene, start radius 0.45, strengths
0.10 and 0.60. A separate double-precision CPU calculation filters
pre-display RGBA16F, averages shutter samples in linear light and encodes
sRGB. Count each red or blue value differing by more than two 8-bit levels.

| Scene (gate aspect) | Changed pixels vs Off at 0.10 across three images | Channel errors across both strengths |
| --- | ---: | ---: |
| Sponza (1.5) | 0 → 17,777 | 16,475 → 0 |
| Playset (2.0) | 0 → 4,586 | 7,079 → 0 |

Green, alpha, the protected centre and the bars were unchanged in all
12 cases. This checks the implemented radial filter, not a physical lens
calibration. It does not change linear EXR or interpolate the separate
lens-distortion warp. No Windows/P1000 timing or image comparison yet.

### RN-10 · Local directional volume shadow check

- [x] Height Fog → Volumetric Sun, independent of the spotlight gain.
  Reuses one live directional map. Default zero; old settings load unchanged,
  and both gains survive outdoor project save/reopen. Point/rect unsupported.
- [x] Cloud Vulkan, Mesa 25.0.7 llvmpipe, 384×216, 4× MSAA, TAA and SSAO
  off. Two perspective views then one orthographic view of each pinned
  [environment](../tools/environment-lighting/README.md). All six movie
  samples matched preview exactly. Zero gain matched the pre-change shader
  (0830296) byte for byte. Disabling the live map removed the contribution
  in each scene's first view.

Mean absolute RGB differences in 8-bit levels. The open control disables
only volume shadow comparisons, leaving surface shadows intact. The dense
reference uses 192 steps of the **same** model vs 24 in the product.

| Scene | Open vs shadowed volume | 24 vs 192 steps |
| --- | --- | --- |
| Sponza | 16.6594 / 14.9625 / 26.6926 | 0.1023 / 0.1853 / 0.0659 |
| Playset | 1.4920 / 1.5214 / 2.3432 | 0.3800 / 0.3581 / 0.5828 |

Reproduce with the two GLBs named sponza.glb and playset.glb:

    git show 0830296:src/shaders/viewport.wgsl > /tmp/prior-sun.wgsl
    RUST3D_SUN_BASELINE_SHADER=/tmp/prior-sun.wgsl RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d -- --ignored --nocapture native_shadowed_sun_fog

This bounds sampling error on these views only. Playset uses deliberately
dense fog against a blank background, not a calibrated outdoor sky. Thin
casters may step in motion. Isotropic single scattering, 16–20 m fade,
no incident-medium attenuation or multiple scattering. Up to 96 depth
reads per shaded fragment when enabled, no extra shadow pass. P1000 cost,
motion stability and matched offline reference remain unverified.
[Behavior reference: Epic volumetric fog](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine).

### RN-10 · Sun shafts in motion

- [x] Refine up to four shadow boundaries along the local fog ray. Each
  gets three extra bilinear visibility comparisons, adjusting the two
  neighboring half-bins with their own extinction weights. Keep a third
  of the midpoint estimate to avoid popping on thin blockers. Up to 144
  depth reads instead of 96, no extra shadow pass or frame history.
- [x] Repeat the preceding test on Mesa 25.0.7 llvmpipe Vulkan, setting
  RUST3D_SUN_BASELINE_SHADER to the shader from d0e7071. Seven equally
  spaced perspective frames per scene at 384×216, 4× MSAA, no TAA; the
  orthographic cut is checked separately. Preview/movie matched and zero
  gain was unchanged across all 16 views.

Sum absolute RGB differences from the unrefined 192-step march, then
compare the signed frame changes with those of the same reference.
Spikes count channel changes wrong by at least four 8-bit levels.

| Scene | Spatial error | Frame-change error | Spikes |
| --- | ---: | ---: | ---: |
| Sponza | 255882 → 157017 | 316654 → 209622 | 157 → 95 |
| Playset | 636977 → 303479 | 108102 → 90330 | 115 → 76 |

Full correction was rejected: despite lower spatial error, Playset spikes
rose to 118. Both paths can still miss thin casters between samples.
These are short, tuned camera sweeps against the same light model,
not an independent reference or a hardware performance result.

### RN-12 · Lens dirt after bloom quality changes (partial)

The lens dirt shader samples at 18% of gate height but the renderer
built only the 3–14% bands used by ordinary bloom. Depending on the
resolution, wider mip levels were either empty or left over from an
earlier frame at a higher quality setting. Build through the upper
neighbour of the widest **active** band, including dirt. This adds up
to three small downsample passes when needed, with no new texture or
history. Dirt off keeps the old budget; bloom off still skips extraction.
See Epic's [bloom dirt mask](https://dev.epicgames.com/documentation/en-us/unreal-engine/bloom-in-unreal-engine)
for the effect, not the exact filter or pattern.

    RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d native_bloom_dirt_history -- --ignored --nocapture

Compare 02f7b40 with only the test and test-only full-chain switch
against the fix. Cloud Mesa 25.0.7 llvmpipe Vulkan, [pinned GLBs](../tools/environment-lighting/README.md),
skylight, 4× MSAA, no screen AO or TAA. Use the first two poses and
clip limits from sponza-direct and spot-bounce-playset. The four cases
in each row are 320×144 with 4, 8 and 16 taps and 320×192 with 24 taps;
8 and 24 use a moving two-sample shutter, the others use preview.
The first check compares cold lens dirt (2, bloom 0.8, threshold 0.08,
+2 EV) to building all mip levels. The second primes a fresh pyramid
with ordinary 24-tap bloom, then cuts to −12 EV, threshold 16 and dirt
enabled. No light in that exposure should qualify, so compare against
dirt off. Count pixels with **any** 8-bit RGB difference, not the
magnitude or perceptual visibility of the difference.

| Scene | Cold mismatches before | Dark-cut mismatches before | Both after |
| --- | --- | --- | --- |
| Sponza | 13227, 13076, 12820, 13384 | 14055, 14054, 13953, 0 | All zero |
| Playset | 11439, 10574, 9594, 9979 | 12939, 12923, 12901, 0 | All zero |

This is a mip-coverage regression, not a physical lens comparison.
It does not test switching between raw and temporally resolved source
views. Windows and P1000 cost and correctness remain unverified.

### RN-12 · Subpixel lens flare in preview and shutter samples (partial)

At f9c2f9a the inverse map for each lens ghost snapped to a whole source
pixel. Small moving lights could skip samples. Both SDR paths now
interpolate the five-tap response between source texel centres. Threshold
and cap each HDR texel **before** interpolation, with zero outside the
picture gate. No new target, setting or pass. Intensity zero still skips
the work. When all three ghosts cover a pixel the upper bound increases
from 15 to 60 source loads. Benchmark enabled cost on hardware before
making quality or speed recommendations. Design reference: Epic's
[image-based lens flare controls](https://dev.epicgames.com/documentation/en-us/unreal-engine/post-process-effects-in-unreal-engine#lensflare).

    RUST3D_LENS_SCENES=/path/to/glbs cargo test --locked --bin rust3d native_flare_in_motion -- --ignored --nocapture

Use the [pinned GLBs](../tools/environment-lighting/README.md), applying
only the test to f9c2f9a for baseline. Mesa 25.0.7 software Vulkan,
241×145, 4× MSAA, TAA and screen AO off, skylight, flare intensity 1,
+3 EV and threshold 0.5. First two camera poses from sponza-direct
(aspect 1.5) and spot-bounce-playset (2.0); two previews and a two-sample
moving exposure per scene. The CPU thresholds the entire linear HDR
capture per pose, reconstructs three ghost images in double precision,
then averages samples before sRGB encoding. Count RGB channels over two
8-bit codes from that reference, including a separate check of the
change between the two previews.

| Scene | Two previews combined | Movie | Preview change |
| --- | ---: | ---: | ---: |
| Sponza | 48 → 0 | 2 → 0 | 50 → 0 |
| Playset | 1,214 → 0 | 461 → 0 | 739 → 0 |

Peak absolute error after filtering was one code and no bar pixels
changed. A second run at 0 EV and threshold 0.08 showed no errors over
two codes in Sponza even before the change; Playset preview-change misses
went from 510 to zero. The isolated lamp test also passed threshold,
occlusion, edge fade, stationary shutter and cut checks. This validates
the chosen filter, not a physical lens or long-run temporal stability.
It does not address undersampling of very thin emitters, the separate
radial distortion warp, off-screen sources or raw EXR. See the Windows results below.

### RN-12 / PF · Lens flare display cost on the Quadro P1000

The preview and shutter shaders now gather a 2×2 footprint per channel,
skip the brightness curve on dark footprints and mask individual texels
outside the gate. All four texels still contribute according to the
fractional source position. This replaces four separate RGB loads per
tap with three component gathers; this is not a claim about bandwidth.
No additional render target or change to saved controls.

Set `RUST3D_PROFILE_FLARE=1` for the `native_flare_in_motion` command above.
To reproduce the baseline, use 02f7b40 with only the timing harness added.
Windows, Quadro P1000, driver 582.99, Vulkan, debug test binary. First
pose of each scene, same gate aspect and settings as the +3 EV test, on
a 1920×1080 target. Alternate the order of off and on, discard the first
two pairs, take the median of nine batches of eight display passes. Each
batch times submission through device completion, divided by eight.
Geometry, command recording and readback are outside the interval.

| Scene | Flare off, ms before -> after | Flare on, ms before -> after |
| --- | ---: | ---: |
| Sponza | 1.600 -> 1.548 | 4.241 -> 3.446 |
| Playset | 1.626 -> 1.590 | 4.525 -> 3.420 |

These are local display-pass measurements, not whole-frame times, GPU
timestamp queries or sustained game FPS. Off timings also moved slightly;
do not infer a speedup with flare disabled. The separate 241×145 accuracy
test covers an odd-sized gate, both preview poses and the moving shutter.
On the P1000, both Vulkan and DX12 stayed within one 8-bit code of the
CPU reference in every case; the bars stayed unchanged. DX12 was not timed.
