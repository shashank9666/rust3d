# Rust3D Roadmap & TODO

Tracks both the **UI/UX improvements** from this session and the **UE5 parity gaps** compiled from [ue5_gap_analysis_checklist.md](documentation/ue5_gap_analysis_checklist.md), [ue5-gap-progress.md](documentation/ue5-gap-progress.md), and [window_menu.rs](src/editor/window_menu.rs).
For the Windows cinematic release gates and prioritized iteration queue, see [Production readiness](documentation/production-readiness.md).

---

## Completed

- [x] **Global theme & spacing overhaul** ([src/editor.rs](src/editor.rs)) — increased `button_padding`, `item_spacing`, `interact_size`, checkbox/radio icon sizing, `menu_margin`, scrollbar width, and widget/menu corner rounding.
- [x] **Loosened tight menu/page spacing** — updated [add_menu.rs](src/editor/add_menu.rs), [camera_menu.rs](src/editor/camera_menu.rs), [modes.rs](src/editor/modes.rs), and [project_settings.rs](src/editor/project_settings.rs).
- [x] **Cleaned stale release executables** — removed 15 old `rust3d-*.exe` binaries in `target/release/`, keeping `rust3d.exe`.
- [x] **Fixed Windows MinGW `clock_gettime64` DLL mismatch** — synced `libgcc_s_seh-1.dll`, `libstdc++-6.dll`, and `libwinpthread-1.dll` into `target/debug/` and `target/release/`.
- [x] **UE5-style Post Processing Panel & `Post Process Volume`** ([placement.rs](src/editor/placement.rs), [add_menu.rs](src/editor/add_menu.rs)) — enabled `Post Process Volume` placement (default Unbound), organized all 40 post-processing controls into searchable UE5 categories (`Lens`, `Color Grading`, `Film`, `Global Illumination & Reflections`, `Ambient Occlusion`, `Rendering Features & Stylization`), and made `Post Effects` work with Volumes, Cine Cameras, or Cameras.
- [x] **Fixed Animation sidebar overflow gap** ([modes.rs](src/editor/modes.rs), [vrm_pose_panel.rs](src/editor/vrm_pose_panel.rs), [face_controls.rs](src/editor/face_controls.rs)) — widened `editor_mode_tools` width range (`184..=520`), constrained `ScrollArea` width, wrapped long actor names, and wrapped `Manual gaze keys`.
- [x] **Phase 1 UI / UX, Theme & Dockable Panels complete**:
  - [x] **Panel spacing & contrast audit** ([workspace.rs](src/editor/workspace.rs), [details_panel.rs](src/editor/details_panel.rs)) — increased Details item spacing and category tab spacing, and wrapped long actor headers.
  - [x] **Resize grip feedback** ([workspace.rs](src/editor/workspace.rs)) — `dock_grip` now renders a 2px accent edge highlight across the full panel boundary on hover/drag.
  - [x] **Draggable / floatable panels** ([workspace.rs](src/editor/workspace.rs)) — Outliner, Details/World Settings, and Output Log now support `Undock` / `Dock` into draggable, resizable floating windows (alongside Content Browser and Sequencer).
  - [x] **Release build & test verification** — verified with `cargo test --locked` and `cargo build --release --locked`.

---

## Phase 2: Viewport & Level Editor (UE5 Parity)

*(Checklist items already complete: `#64` Bookmarks & Camera Speed, `#66` Game/Immersive View, `#70` Measure Tool, `#121` Undo History.)*

- [x] **Pilot any actor** (`#67`) — extended piloting beyond scene cameras to lights, meshes, and arbitrary actors (`Pilot Actor` in Details & Viewport `Pilot` menu, plus interactive RMB + WASD steering with undo).
- [x] **Vertex & surface snapping** (`#68`) — `V`-hold / Vertex toggle snapping, Surface snap toggle + normal alignment during drag, and `End` key surface drop with undo.
- [x] **Interactive pivot editing** (`#69`) — `Alt+Middle-Click` / `Edit Pivot` temporary pivot offsets for orbiting & scaling, plus `Reset Pivot` and `Bake Pivot` to a derived mesh copy.
- [x] **Property Matrix (bulk editor)** (`#77`) and **Details search/favorites** (`#78`) — spreadsheet-style multi-actor batch editor ([property_matrix.rs](src/editor/property_matrix.rs), `Window > Property Matrix` & Outliner context menu) with atomic Undo/Redo, plus multi-term Details search/clear and pin-to-favorites across categories ([details_panel.rs](src/editor/details_panel.rs)).
- [x] **Asset tools** (`#79–82`) — Reference Viewer, Size Map treemap & memory table, Asset Audit/Redirectors/Migrate, Collections/Smart Filters, and background file-watcher Auto-Reimport ([asset_tools.rs](src/editor/asset_tools.rs), [project.rs](src/project.rs)).
- [x] **Collaboration & large worlds** (`#72–76`) — Data Layers, World Partition spatial grid streaming, Level Instances / Packed Level Actors, One File Per Actor (OFPA) + Git source control, and Actor Prefabs ([project_world.rs](src/project_world.rs), [large_worlds.rs](src/editor/large_worlds.rs)).
- [x] **Disabled Window Menu entries** ([window_menu.rs](src/editor/window_menu.rs)) — implemented live `Layers`, `Light Mixer`, `Hierarchical LOD Outliner`, `Console Variables`, `Variant Manager`, `World Partition`, and `Device Output Log` panels ([world_panels.rs](src/editor/world_panels.rs), [large_worlds.rs](src/editor/large_worlds.rs)).

---

## Phase 3: Cinematics, Sequencer & Export

- [x] **Full Curve Editor** (`#45` partial → complete) — Bézier/weighted tangents, auto-tangents, infinity/extrapolation curves, and simultaneous multi-channel view ([transform_curves.rs](src/editor/transform_curves.rs), [sequence.rs](src/sequence.rs)).
- [x] **Dope Sheet & Time Dilation** (`#46` partial → complete) — added time-dilation tracks (`dilated_frame`) and switchable multi-track key retiming across transform, rail, lens, face, mouth, time dilation, and events ([dope_sheet.rs](src/editor/dope_sheet.rs)).
- [x] **Camera Crane IK & Sequencer Tracks** (`#47–49`) — full IK crane solver (`CameraCrane::solve_ik`), Sequencer event track (`tick_sequence_events`), and shot-scoped spawnable actors (`spawn_visible`).
- [x] **Takes & Take Recorder** (`#44`, enabled in [window_menu.rs](src/editor/window_menu.rs)) — live puppeteering/flythrough take capture into Sequencer + `Content/Takes/*.take.json` & Takes Browser, plus live `Camera Shake Previewer` (`#48`) ([cinematics_panels.rs](src/editor/cinematics_panels.rs)).
- [x] **Movie Render Queue (MRQ) passes** (`#50` partial → complete) — linear multi-pass OpenEXR AOV export (`Beauty RGBA`, `Depth Z`, `Normals N.X/Y/Z`, `ObjectID`, `Motion.X/Y`, 16-bit Half / 32-bit Float), 16x temporal/MSAA sample counts, batch render queue UI & headless CLI `rust3d --mrq <queue.mrq.json>` ([exr.rs](src/exr.rs), [movie.rs](src/editor/movie.rs)).
- [x] **Timecode, Genlock & Composure** (`#58–59`) — SMPTE timecode/drop-frame/genlock settings on sequences & EXR headers plus virtual production multi-layer Composure stack with YUV chroma keying and spill suppression ([cinematics_panels.rs](src/editor/cinematics_panels.rs)).

---

## Phase 4: Character Authoring, Animation & Audio

Checked child items are native Rust3D milestones, not UE feature parity. A parent remains open while any of its listed requirements are missing. See [implementation scope and evidence](documentation/ue5-gap-progress.md#current-implementation-batch).

- [ ] **Skeleton & Sockets completion** (`#1–3, #61`) — shared mesh skin data, auto socket updates, bone reduction/LODs, and editable skeleton joint hierarchy.
  - [x] Live prop-to-socket links update in viewport and movie playback without baking or overwriting Transform keys. Profile-wide mesh skin sharing, bone LOD and hierarchy editing remain open.
  - [x] Inspect source ID, parent, rest and posed transforms in the Skeleton Tree; edit reusable joint display aliases without changing skin or socket bindings.
  - [x] Author a far-distance bone LOD for complete branches, preserving bind offsets and full-detail socket/IK evaluation. Physical palette compaction, mesh LOD generation, and editing source parent topology remain open.
- [ ] **FBX & Blendshape parity** (`#5, #7–8`) — full yaw/root-lock extraction, arbitrary glTF/FBX morph names, and native FBX skeletal/morph/camera import without Blender bridge.
  - [x] Embedded glTF raw morph-weight curves play on the original skinned actor, including named custom shapes, timeline blends, and editable overrides. FBX camera interchange, advanced in-between morphs, and generalized root-lock extraction remain open.
  - [x] Opt-in transfer of GLB/glTF morph curves by explicit, unambiguous names, including reordered slots and editable destination overrides.
  - [x] Native FBX linear skin and skeletal takes plus named humanoid motion-only FBX.
  - [x] Native FBX morph-only and combined skeletal/morph takes with named single-target blend shapes, editable overrides, and exact-name retargeting. Progressive blend shapes remain open.
  - [x] Import up to eight perspective FBX cameras from one shared take with independent baked Transform and focal length keys. Still cameras stay unkeyed; authored cuts and roll are preserved. Orthographic cameras preserve world-space framing in preview and export, including editable Ortho Height animation from FBX. For files with multiple takes, choose one named take per import (up to twelve in the file). Animated projection mode and animated film gates remain open.
  - [x] Bake mapped hip travel and planar heading to editable actor keys, with first-sampled-frame lock and no double travel. Single non-looping section only.
- [ ] **Control Rig & IK Retargeting** (`#22–26, #30–33, #62`) — node-based Control Rig graph, Full-Body IK, space switching, visual IK Rig & side-by-side Retargeter with contact preservation, and general viewport constraints.
  - [x] Hold a chosen support foot through an overlapping clip blend with one editable plant/release pair. No automatic stance detection or full-body IK claim.
  - [x] Side-by-side source and solved target skeleton previews with a time scrubber and mapping diagnostics, before installing a retargeted clip.
  - [x] Bake an explicitly bounded hand-to-prop follow with editable IK keys and release, without snapping at the start. Runtime switching between arbitrary spaces remains open.
- [ ] **Motion Trails & Onion Skinning polish** (`#56–57`) — editable joint motion paths and rigged character ghosting validation.
  - [x] Independent past/future ghost offsets with a native VRM overlay check against viewport pose and retimed travel.
  - [x] Hand and foot IK target paths support viewport key dragging, Undo, and save/reopen; helper joints without an FK driver remain read-only.
  - [x] Edit mapped FK joint and pelvis paths on existing Body Pose keys. FK turns preserve segment length and reject changes that move active IK contacts.
- [ ] **Animation Blueprint (AnimBP) Runtime** (`#9–21, #60`) — Event/Anim graphs, State Machines, inertialization, 1D/2D Blend Spaces, Aim Offsets, Layered Blend Per Bone, Montages, Notifies, Sync Groups, and Motion Matching.
  - [x] An Animation Blueprint 1D Clip Blend node drives two skeletal takes with a scalar input; Sequencer clips retain priority. Full Blend Space assets remain open.
  - [x] Named timed clip states with an entry, per-state loop or hold, and directed crossfades in preview and movie samples. Added held scalar keys with threshold guards for deterministic transitions in preview and movie. Multiple outgoing transitions choose the earliest eligible exit, with reorderable priority for ties and independently keyed named inputs. A transition can combine up to four conditions with AND/OR. Arbitrary events, inertialization and motion matching remain open.
- [ ] **Character Physics & Deformers** (`#34–38, #51–53`) — PhAT ragdoll editor, Physical Animation, Chaos Cloth, strand Groom, auto terrain foot placement with heel/toe roll, ML Deformer, Deformer Graph, and Alembic caches.
  - [x] Authored heel strike pins a calibrated heel and eases the sole flat. A later toe-off lifts the heel around the mapped toe. Release freezes either roll at the release frame before fading. Automatic gait detection and shoe collisions remain open.
  - [x] Opt-in runtime terrain placement on the visible upright Landscape using mapped sole offsets, without overwriting contacts or authored keys. No arbitrary mesh probing or planted-foot dynamics.
  - [x] Bounded camera-independent pelvis drop for double support where both nearby automatic foot targets benefit from more reach, with explicit foot authoring and high swing protected.
- [ ] **Audio & Lip Sync** (`#39–42, #119`) — auto audio-to-lip-sync, Live Link capture, multi-track mixer, MetaSounds, and macOS/Linux audio playback.
  - [x] Layer WAV clips in Sequencer with gain, mute and placement, sharing the mix between Windows preview and export. Trim-to-playhead and reversible sample-accurate edge fades preserve the source WAV and work through reordered/retimed shots. General gain automation and submix DSP remain open.
  - [x] Optional offline Rhubarb recognition analyzes an existing WAV lane and applies editable mouth cues without overwriting existing keys. Requires a separately installed executable; Live Link and synthetic voice are not part of it.

---

## Phase 5: World Building, Materials, VFX & Gameplay

- [ ] **Modeling Mode & UVs** (`#83–89`) — bevel, loop cut, knife, booleans, dynamic mesh sculpting, UV unwrap/UDIMs, vertex-color brush, remeshing, and UCX/convex collision authoring.
- [ ] **Landscape, Foliage & PCG** (`#90–95`) — Landscape Splines, non-destructive edit layers (`#91` partial), Foliage Paint Mode, node-based PCG, and spline Ocean/Lake/River water with buoyancy/foam.
- [ ] **Node-Based Material Graph** (`#96–99`) — visual shader graph, Material Instances, Material Functions, and Substrate layering.
- [ ] **Niagara-Style VFX** (`#100–103`) — programmable GPU/CPU emitter stacks, mesh/ribbon/beam emitters, scene collision/events (`#102` partial), and fluid/pyro sims.
- [ ] **Lighting & Post-Processing** (`#113–117`) — localized Reflection Captures, Volumetric Fog volumes, Deferred Decals, Light Functions, and IES profiles.
- [ ] **Physics & Destruction** (`#108–111`) — triangle-mesh and convex-hull colliders, full 6-DOF stacking, physics joints/constraints, and mesh fracture/destruction.
- [ ] **Gameplay Framework & Extensibility** (`#71, #104–107, #112, #118, #120, #122–124`) — PIE/SIE, full Blueprints, Enhanced Input, triggers, UMG/CommonUI runtime binding, Python/Editor Utility Widgets, Localization/DataTables, Packaging/Cooking, and Plugins.
