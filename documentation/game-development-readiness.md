# Rust3D game-development checklist

**Target:** Ship a small single-player Windows game that a developer can author in Rust3D, a new player can finish without instructions from us, and a tester can reproduce. Last Shift is one acceptance fixture, not the product. Keep general fixes in the engine. Rendering and cinematic export have their own [production checklist](production-readiness.md).

**Hardware:** Windows 10/11 x64 first. Record separate results for a real PC, software Vulkan, and the 4 GB Quadro P1000 class. No RTX-only baseline. Linux and macOS player distribution, online play, and storefront integration are later gates, not commitments for the first game.

- `[x]` = this exact, limited acceptance test has evidence. **Open** includes partial, unverified, experimental, and hardware-blocked work. Editor code, a compiled binary, or a pretty video alone is not a pass.
- Each pass picks one to three IDs, adds a test where practical, and records the command, environment, outcome, and limitation. When a regression reappears, reopen the ID instead of concealing it behind a new one.
- Use a fresh, unmodified project for compatibility; use a copy for the gameplay fixture. Reopen exported artifacts on another path. Distinguish headless simulation, offscreen native UI, and human/player tests.
- Suggested order: **01** author a mission → **02** capture, pause, and rebind input → **03** physical interaction and doors → **04** persistent checkpoint → **05** one navigable opponent → **06** a clean Windows shipping rehearsal. Larger systems earn time after those pass.

## A · Start, author, and finish a mission (P0)

- [x] **GA-01** Editor Play Test launches independently of Sequencer. Start with the playhead parked, drive real player input, and verify the timeline never plays.
- [x] **GA-02** Return to authoring without side effects. Escape restores the editor camera, display mode, dirty flag, and parked playhead.
- [x] **GA-03** Create and revise a course without typing JSON. Through the editor, save spawn, aim, exit, labels, and at least two ordered interactions; reopen and Play Test the saved result.
- [x] **GA-04** Course overwrite protection. Invalid, cancelled, stale, or failed saves must leave the previous on-disk course untouched; prove successful reopen of a valid edit.
- [ ] **GA-05** World-space course gizmos. Toggle spawn cone and zone bounds; resizing or dragging a zone updates only its course draft and undo restores its position.
- [ ] **GA-06** Multiple playable map entries. Open a named level with a different spawn and objective; editor launch and packaged launch resolve the same configured entry.
- [x] **GA-07** Ordered steps and a separate exit interaction. Attempt Exit early and out-of-order actions; accept the final E press only after the required sequence.
- [x] **GA-08** Fail, retry, and win. Last Shift sprint failure and R retry reset the mission clock and objectives; a quiet run reaches success in the native input test.
- [x] **GA-09** Playable intro and outro. Camera moves/cuts work, Enter skips, and progression can't advance before entering the gameplay phase.
- [ ] **GA-10** Validate a course before launch/export. Report an unusable spawn, overlapping unreachable zones, missing actor bindings, and absent entry level with fixes the developer can act on.

## B · Player control and input (P0)

- [x] **IN-01** Keyboard movement, acceleration, diagonal normalization, sprint and buffered jump. Test each at fixed 120 Hz simulation independently of render frame rate.
- [x] **IN-02** Authored walk/run speeds and optional step-driven view motion. Measure 1.65/4 m/s in the fixture, verify no bob when blocked, and ensure the toggle never changes the collider.
- [ ] **IN-03** Conventional first-person pointer capture. Click to capture, turn continuously, release cleanly for pause/focus loss, and restore the cursor on quit.
- [ ] **IN-04** Safe resume and focus handling. Alt-Tab while holding movement and sprint; return without stuck keys, unrequested recapture, or a time jump.
- [x] **IN-05** Pause state for existing gameplay systems. Pause freezes movement, mission timing and cutscenes, cancels active footstep cues, and keeps resume and quit responsive. AI pause will be checked when runtime AI exists.
- [ ] **IN-06** Actions and bindings. Rebind movement, use, sprint, jump, and pause; show conflicts accurately and recover defaults without editing files.
- [ ] **IN-07** Mouse comfort. Sensitivity, invert Y, and FOV persist across restart; no forced acceleration or rollover at extreme input.
- [ ] **IN-08** Windows controller basics. Hot-plug a real Xbox-compatible pad, tune dead zones, and achieve move/look/use/pause without a keyboard.
- [ ] **IN-09** Deterministic input recording. Replay the same tick-stamped actions at two render rates and compare positions, action order, and outcome.
- [ ] **IN-10** Player controller presets. Select first/third-person or spectator behavior per level; switching cannot duplicate input ownership.

## C · Gameplay actions and state (P0/P1)

- [x] **GP-01** Explicit proximity interaction. Press E inside range once; outside, held, or repeated input cannot double-activate a step.
- [ ] **GP-02** Line of sight and focus. A wall blocks the use ray; look at two adjacent interactables and confirm the nearer visible target gets the prompt.
- [ ] **GP-03** Stable game entity references. Rename, duplicate, delete, and save/reopen a linked door using durable IDs; references cannot silently point to a new actor.
- [ ] **GP-04** Author a reusable key/door/checkpoint loop. A key is picked up once, a locked door stays locked before use, and a one-use checkpoint advances only after crossing.
- [ ] **GP-05** Real doors and switches. Opening a gate changes both render and collision state; closing handles a blocking player without tunneling or crushing by default.
- [ ] **GP-06** Gameplay components. Add/duplicate/strip interaction and trigger components without modifying unrelated mesh, material, or cinematic settings.
- [ ] **GP-07** Runtime messages and events. A trigger notifies two listeners once; save/replay orders events deterministically and removes listeners when an entity dies.
- [ ] **GP-08** Objective state beyond a fixed list. Verify optional and branching goals, mutually exclusive outcomes, and useful errors for impossible prerequisites.
- [x] **GP-09** Gameplay logic editor/runtime. Author conditions, variables and events, then run the same bounded graph in Play Test and a packaged game.
- [ ] **GP-10** Runtime spawn/despawn. Spawn from an authored prefab, remove it during play, and verify stable IDs, collisions, cleanup, and non-destructive restart.

## D · Collision and physics (P0/P1)

- [x] **PH-01** Static box/sphere/capsule collision for the player. Hit an obstacle, slide without penetrating, jump, and land on the simulation floor.
- [x] **PH-02** Landscape collision matches authored terrain heights and holes, including translated/scaled/yawed terrain and below-zero valleys.
- [ ] **PH-03** Authored collision layers and masks. Separate player, triggers, props and query-only geometry; verify no unintended contacts.
- [ ] **PH-04** Practical static mesh collision. Import a doorway/stairs mesh; generated triangles or proxy hulls preserve an opening and can be visualized/edit-corrected.
- [x] **PH-05** Grounded stairs and slopes. Ascend a 15 cm step and approved slope; reject a too-high step and steep slope without repeated micro-jumps.
- [ ] **PH-06** Runtime rigid bodies. Push a crate that collides with the scene, settles, and resets; collision/audio hooks cannot overwrite the authored transform.
- [ ] **PH-07** Moving/rotating platforms. Carry a standing player and launch with platform momentum; no accumulating drift or ghost collision.
- [ ] **PH-08** Physics trigger events. Enter, stay, and exit overlap volumes without blocking movement; teleport and deletion produce recoverable exit state.
- [ ] **PH-09** Physics budgets and failure modes. Fast objects don't tunnel, the editor remains responsive under a bounded body budget, invalid colliders fail preflight.
- [ ] **PH-10** Constraints and narrow-scope ragdoll. A hinge respects limits; a character can fall, settle, and reset without invalid poses or unbounded energy.

## E · Character control, animation, and cameras (P1)

- [ ] **CH-01** Runtime idle/walk/run/jump states on a visible character. Blend each transition at varied frame rates without resetting unrelated curves.
- [ ] **CH-02** Terrain-aware foot grounding. On a curb and slope, foot contacts remain within a documented tolerance during walk and climb.
- [ ] **CH-03** Root-motion/controller ownership. Walk a measured clip into a wall; no double travel and no foot movement pretending to pass through collision.
- [ ] **CH-04** Animation events. Clip notifies align footsteps, item grabs and door interactions with the visual action, including reverse/loop boundaries where supported.
- [ ] **CH-05** Upper/lower-body layering. Use an item while walking and confirm the lower-body locomotion stays intact and root motion isn't duplicated.
- [ ] **CH-06** Reusable character profile. Retarget one locomotion set to two model proportions and validate default pose, bone map, limits and clip compatibility.
- [ ] **CH-07** Third-person camera obstruction. Move behind a corner, maintain a clear view without wall clipping, and use smooth camera recovery when the path opens.
- [ ] **CH-08** First-person view model. Hands and props follow input without passing through walls; camera FOV changes do not break reach or lighting.
- [ ] **CH-09** Gameplay/cinematic handoff. Return from an authored cut to the exact intended control position and shell orientation without a pop or lost input.
- [ ] **CH-10** Runtime animation diagnostics. Inspector shows active state, blend weights, contacts, bone tier and fixed-step cost while a game plays.

## F · NPCs, navigation, and threat (P1)

- [ ] **AI-01** Generate a navigation mesh for a two-room level. Paths go around a wall, through a valid doorway, and reject a blocked goal.
- [ ] **AI-02** Author navigable layers and links. Make a stair, jump link, and restricted area; inspect valid paths for two different agent sizes.
- [ ] **AI-03** Move a ground agent along a path. Verify corners, stop distance, avoidance from another agent, and stable motion at varying frame rates.
- [ ] **AI-04** Replan after a door or obstruction. An agent responds to a closed passage and handles no available path without a retry storm.
- [ ] **AI-05** Perception. Occluded player stays unseen; a noisy run produces a bounded audible event with range, cooldown and evidence the designer can inspect.
- [ ] **AI-06** Small state machine. One opponent patrols, investigates, searches, and returns to patrol after losing the player; run the same scripted sequence twice.
- [ ] **AI-07** Authored patrol and encounter volumes. Move one patrol waypoint in the editor and verify play uses the updated route without hand-edited IDs.
- [ ] **AI-08** Failure/recovery loop. A pursuing antagonist can cause defeat, retry resets perception, and a quiet route can complete without a scripted loss.
- [ ] **AI-09** NPC interaction. Add a simple talk, handoff, or follow action; cancel on interruption and validate completion state and subtitle timing.
- [ ] **AI-10** Navigation/perception profiling. A fixed set of active agents stays within a stated CPU budget, exposes stalled agents, and never blocks the render thread.

## G · Worlds, prefabs, and imported content (P1)

- [ ] **CT-01** Game starter template. A new developer creates a project with authored player spawn, a simple goal, collision and working play/export without a shell.
- [ ] **CT-02** Prefab authoring. Place two instances, edit the source once, and retain chosen instance overrides after reopening.
- [ ] **CT-03** Multi-scene game routing. Author start/menu/mission/return destinations; missing targets produce a warning instead of an empty running scene.
- [ ] **CT-04** Gameplay-friendly import. Bring in a credited GLB prop with correct scale, materials, UVs, collision setting and LOD selection; replace it without breaking links.
- [ ] **CT-05** Reimport transactions. A valid source update stays undoable; a corrupted source leaves prior imported content intact.
- [ ] **CT-06** Asset dependency inspection. Show which game maps use an asset, whether it ships, and what missing deps prevent packaging.
- [ ] **CT-07** Authored world partitions. Stream two cells while crossing a boundary; transforms, objectives and collisions remain consistent on unload/reload.
- [ ] **CT-08** Large-world spawn and precision. At a documented world scale, crossing origin shifts does not misalign physics, navigation, or interaction zones.
- [ ] **CT-09** Gameplay layer visibility. Mark editor-only guides, game-only objects and collision proxies; confirm packaged visuals, physics and browser contents are correctly scoped.
- [ ] **CT-10** License manifest. Package credited third-party assets and surface missing license records without exposing unrelated project files.

## H · HUD, menus, and accessibility (P1)

- [ ] **UX-01** Main menu and replay entry. Launch a packaged game to Start/Settings/Quit, complete a mission, and restart or return to menu without relaunching.
- [ ] **UX-02** Mission HUD authoring. Move the timer, objective, noise and use prompt into a reusable widget that resolves runtime values and handles long text.
- [ ] **UX-03** Interaction semantics. Keyboard/controller prompts update after rebinding, avoid flicker at boundaries, and never claim an unavailable action is usable.
- [ ] **UX-04** Resizable and high-DPI UI. Inspect 720p, 1080p, 4K and 150% scale; prompts, menus and safe areas avoid clipping.
- [ ] **UX-05** Keyboard/controller menu navigation. Activate and back out of every important menu without relying on pointer hover.
- [ ] **UX-06** Readability/accessibility. Text scale, contrast, subtitles and non-color states communicate success, threat and failure.
- [ ] **UX-07** Motion comfort. Keep bob and shake separately adjustable, respect reduced-motion configuration, and verify it doesn't affect gameplay.
- [ ] **UX-08** Controls/settings persistence. Audio, input, camera and graphics settings survive new sessions and reliably restore defaults.
- [ ] **UX-09** Failure and recovery messaging. A new player can identify why they lost and how to retry; the failure screen cannot hold a stale controller/game state.
- [ ] **UX-10** Localization path. Load two languages with different lengths and non-Latin text; labels render correctly and fallback keys stay visible and diagnosable.

## I · Runtime audio and effects (P1)

- [x] **AV-01** Distance-synced footstep events. Compare walk and sprint contact counts; blocked, airborne, and idle states are silent in the software cue test.
- [ ] **AV-02** Native audio device proof. Run the Windows build and hear footsteps, switch mute, lose focus, unplug/reconnect the device, and recover without stalls.
- [ ] **AV-03** Project-owned runtime samples. Author a WAV for concrete vs metal; validated export includes only linked sounds and preserves loop/envelope settings.
- [ ] **AV-04** Mixer groups and settings. Independent master, effects, ambience, music and dialogue levels persist, respect mute, and never change system volume.
- [ ] **AV-05** Spatial attenuation/occlusion. Walk past a sound source and behind a wall; pan/distance/obstruction change without zipper noise or channel inversion.
- [ ] **AV-06** Room ambience and transitions. Blend room/zone audio at a doorway without a restart click or stale loops after retry.
- [ ] **AV-07** Gameplay cue routing. Start, stop, fail and win trigger authored sounds/particles exactly once and clean them up on scene change.
- [ ] **AV-08** Cutscene dialogue and subtitles. Audio and captions stay synchronized across pause, skip, low frame rate and retries in the packaged player.
- [ ] **AV-09** Particle/decals at runtime. Spawn a controlled burst on contact, use pooling, and enforce a documented visible-instance budget.
- [ ] **AV-10** Sound/FX diagnostics. Inspector shows active voices, dropped effects, levels, asset failures and performance; mute/disable paths are testable.

## J · Budgets, diagnostics and automated testing (P0/P1)

- [ ] **QA-01** Windows functional smoke. On a clean Windows machine, use the actual exported EXE to launch, fail, retry, finish, open settings and quit.
- [ ] **QA-02** Windows dependency/driver matrix. Record supported OS, real GPUs, driver/backend, DLL requirements, and useful startup messages for unsupported setups.
- [ ] **QA-03** P1000 benchmark. Publish named scene, resolution/preset, frame-time p50/p95/p99, peak VRAM and bottleneck with no hardware ray tracing.
- [ ] **QA-04** Play/render cost telemetry. Show per-frame simulation, visibility, draw calls and render time; compare a known expensive setting before/after measurement.
- [ ] **QA-05** Runtime frame pacing. Compare 30/60 Hz and short stalls; record missed ticks, input-to-motion response, and no runaway catch-up.
- [ ] **QA-06** Asset/load time budget. Time cold and warm starts of a real packaged level; show progress and recover from failed or missing inputs.
- [ ] **QA-07** Long-run soak. Run a packaged mission for an hour with repeated retries; bound memory growth and confirm input, audio, and scene cleanup.
- [ ] **QA-08** Scenario fixtures in CI. Run deterministic fail/retry/win, blocked interaction, save/load and incompatible asset cases; report ignored hardware-only tests honestly.
- [ ] **QA-09** Graphics scalability proof. At a fixed camera route, compare LOD, culling and instancing choices for visible regressions and frame-time/VRAM impact.
- [ ] **QA-10** Player crash and error reports. Preserve actionable local logs with device and build identifiers, limit retention, and avoid unrelated private data.

## K · Build, distribute, and recover (P0/P1)

- [x] **PK-01** Portable Windows x64 export stages the saved scene, approved referenced data and launcher, rejects overwrite, and reopens after relocation through the packaging test.
- [ ] **PK-02** Reliable Windows GUI build from a clean machine. Verify the File menu export with a locally built/signed release and explicit version/preset metadata.
- [ ] **PK-03** Package profiles. Development vs release builds differ predictably in debug tools and logging; neither silently changes gameplay behavior.
- [ ] **PK-04** Full asset and cache portability. Render expected HDRI, shadow and room-lighting assets after unzip on another machine; report anything intentionally not shipped.
- [ ] **PK-05** Packaging progress and cancellation. Export a large project, cancel safely, and prove an existing output remains unchanged.
- [ ] **PK-06** Save/version compatibility. Open an earlier supported project and package, migrate deterministically, reject unsupported versions, and preserve editable originals.
- [ ] **PK-07** Incremental packaging and reproducibility. Same inputs reproduce a manifest hash; changing a texture updates only its documented dependency set.
- [ ] **PK-08** Windows distribution rehearsal. Verify install/uninstall or portable removal, basic antivirus/signing expectations, documentation, and local support diagnostics.
- [ ] **PK-09** Linux player distribution. Build on a supported Linux target and validate a portable target-specific package; don't treat software Vulkan editor tests as shipping proof.
- [ ] **PK-10** macOS player distribution. Validate a target-native signed/notarized package on supported Mac hardware with real gamepad, graphics and audio checks.

## L · Persistence, tools, and expansion (P1/P2)

- [ ] **PS-01** Separate runtime saves from project data. Game saves/settings do not modify the shipped folder; restart preserves checkpoints across process relaunch.
- [ ] **PS-02** Atomic progress save. A simulated interruption preserves the prior checkpoint; bad or newer data fails with a recovery message.
- [ ] **PS-03** Save scope and migration. Save objectives, inventory and checkpoint scene IDs; load after renaming/removing a noncritical actor without corrupting the slot.
- [ ] **PS-04** Multiple slots/autosave. Explicit new/load/delete operations act on the intended slot and never overwrite an existing slot without user confirmation.
- [ ] **PS-05** Inventory and collectible state. Pick up, use, drop, save and restore one item; reloading can't duplicate it or invalidate a completed objective.
- [ ] **PS-06** Runtime developer tools. Headless checks report schema, entity references and missing data using stable IDs; a trace shows objective and trigger transitions.
- [ ] **PS-07** Expandable component/API boundary. Changing a documented component version keeps old saves/restores usable; unsupported custom code cannot silently run.
- [ ] **PS-08** Gameplay extension safety. Limit event loops and script execution, define project trust, and verify that a broken behavior leaves the editor responsive.
- [ ] **PS-09** Co-op boundary, later. Prototype a small authoritative LAN test with two clients only after stable save/replay; document latency, reconnection and unsupported cases.
- [ ] **PS-10** Release regression process. Maintain one short playthrough and performance baseline per release, with documented known gaps and repeatable recovery steps.

## Iteration log

### 01 · Mission Setup

**Completed:** GA-03 and GA-04. **Next:** IN-03 and IN-05, then GP-02/GP-05.

- **Engine change:** File → Mission Setup for saved Main. Capture the spawn and aim
  from the perspective viewport or a zone center from the selected saved actor.
  Edit the goal, labels, radius, timer and ordered interactions, then save or
  save and enter the same Play Test runtime. The Main scene remains unchanged.
- **Automated acceptance:** `cargo test --locked -- --test-threads=1` passed
  391 standard checks. The targeted
  `cargo test --locked mission_setup_saves_reopens_and_enters_play_test -- --ignored`
  passed on Linux software Vulkan. The test clicked the File menu, viewport
  capture, actor capture, timed challenge, Cancel, invalid Save, valid Save,
  and Save & Play. Separate tests checked round-trip preservation and rejection
  of stale or malformed files.
- **Limit:** No new Windows executable or real Windows UI run in this pass.
  No goal gizmos, reachability checks, or level-specific courses yet.

**Current count:** 14 verified checks, 106 open, 120 total.

Reference workflows (not source code): [Gameplay Framework](https://dev.epicgames.com/documentation/en-us/unreal-engine/gameplay-framework-in-unreal-engine), [Automation Test Framework](https://dev.epicgames.com/documentation/en-us/unreal-engine/automation-test-framework-in-unreal-engine), [Packaging Your Project](https://dev.epicgames.com/documentation/unreal-engine/packaging-your-project).

### 02 · Controls and one moving-image fix

**Game focus:** IN-03/IN-04/IN-05. Left-click to request mouse capture in the
playing viewport. Escape opens Pause and releases the cursor. Resume never
captures on its own, and focus loss requires an explicit resume. Right-drag
remains available. Stop or Quit is an explicit button.

- **Verified:** IN-05. 391 standard checks and three targeted, offscreen
  Linux/Vulkan UI checks passed: capture/pause/focus handling, standalone
  Pause → Quit, and Mission Setup → Save & Play.
- **Partial, still open:** IN-03 and IN-04. The tests feed raw mouse movement
  and window-focus events, assert the native viewport grab/release commands,
  freeze the timer and player, reject a held/repeated movement key, and
  verify a release and new press restore movement. Real desktop cursor grab
  behavior and a physical Windows Alt-Tab test are still outstanding.
- **Next:** Physical Windows focus/capture smoke; continue with GP-02 and GP-05
  (obstructed interactions and real door collision) while that smoke is pending.

**Separate graphics work:** [RN-05 soft-sun follow-up](production-readiness.md#rn-05-follow-up--soft-sunlight-while-the-camera-moves).
Do not count one controlled sun-edge improvement as completion of all motion
stability or as a new photorealism score.

**Latest count:** 15 verified checks, 105 open, 120 total.

### 03 - Collision-aware ordered interactions (partial GP-02)

Opt-in Mission Setup focus rule: range, a 30-degree aim cone and the static collision ray must all pass for both prompt and E activation. The setting survives save/reopen; older missions remain proximity-only. Windows: 399 ordinary tests, plus native Mission Setup and control-event tests passed (control fixture Intel Vulkan). A wall blocks a test interaction; looking away blocks it; the active ordered step remains authoritative. Arbitrary adjacent unordered targets, dynamic blockers and collision channels are still open, so GP-02 remains unchecked. Reference: [Epic trace overview](https://dev.epicgames.com/documentation/unreal-engine/traces-in-unreal-engine---overview).


### GP-09: visual game logic on Main

[Game Logic walkthrough](play-test.md#game-logic-a-playable-first-graph).
11 event, condition and action types; one optional, validated 64-node
graph in the existing 32 KiB course. The UI and runtime are separate
from the animation graph. No new native dependencies.

Windows native verification (Intel UHD Graphics P630, Vulkan): build with
cargo build --locked and set RUST3D_GAME_TEST_EXE to the absolute path
of the resulting rust3d.exe. Optionally set RUST3D_GAME_GRAPH_CAPTURE to
a PNG output path. Run:

    cargo test --locked game_graph_ui_wires_and_runs_key_exit -- --ignored --nocapture --test-threads=1

The test opened the toolbar, created Key & exit, dragged, undid and redid
a card, disconnected and rewired True, inserted Add Score via the menu,
undid and redid that insertion, saved, played with E/W/E, verified ten
points and a win, and reopened the graph. The Windows-only path exported
the actual 545,718,615-byte launcher to a temporary package, then ran the
same input through the in-process standalone runtime on that package.
The old 512 MiB launcher limit excluded this debug binary; the launcher
limit is now 768 MiB with the same total 2 GiB and individual asset limits.
This does not verify double-click startup on another PC.

Standard tests cover the locked branch, restart, cycle and invalid-edge
rejection, zone entry, timer, score, failure and old courses. GP-09 does
not include actor binding, a physical key/door, saved checkpoints, or
proof that authored game logic can always be won.

### PH-05 · First-person curb and incline contact

The lower hemisphere of the capsule can hit a level step at a steep
normal. Previously the controller stripped forward velocity every tick
as if the player had walked into a wall. For a grounded player at a low,
upright static box, retry at most one full capsule sweep with a relaxed
angle on that lip alone. The candidate must stay grounded and clear
other steep contacts and overhead blockers. Limit the retry to an
estimated rise of 19 cm and box spans of at least 20 cm on both
horizontal axes. A head-on stop now discards upward solver nudges past
the blocking contact. Reference for distinguishing slopes from steps:
[Epic Walkable Slope](https://dev.epicgames.com/documentation/unreal-engine/walkable-slope-in-unreal-engine).

Linux cloud checks, in metres, Y up:

    cargo test --locked gameplay:: -- --nocapture
    cargo test --locked -- --ignored --nocapture play_test_walks_curbs play_test_capture_pause

- Forward walk at 1.65 m/s, 15 cm box starting 1 m ahead: after 210
  fixed ticks (1.75 s), forward progress went from 0.871 m at 6411714
  to 2.646 m. Peak upward increment 6.51 mm or less, with no lost
  support after startup. Walking up a 25 degree ramp still covered
  2.457 m horizontally. Positions matched to 0.1 mm at 10 and 120 Hz
  input updates over 1.8 s. Simulation ran at 120 Hz in both cases.
- Three 15 cm rises at 40 cm spacing passed. A low ceiling blocked
  ascent; diagonal travel along a wall remained possible. Holding
  sprint head-on at 22 and 40 cm barriers and a 55 degree ramp produced
  no step cues and under 2 mm vertical variation over the final 149 ticks.
- Offscreen Play Test on Mesa llvmpipe Vulkan: reopened both the Relay
  level and Outdoor starter with a resized existing obstacle. W input
  crossed a 15 cm static box and stopped at the 40 cm version in both.
  This checks simulated input and resulting positions, not render speed.
  Pause, capture and return to authoring also passed.

This is capsule traversal, not animated shoe placement (CH-02 remains
open), arbitrary triangle stairs, a broad slope sweep or dynamic
platform support. Skin clearance, approach direction and uneven terrain
can change the effective rise. No Windows or P1000 result yet.

### PS-06 · CPU-only Play Test and bounded replay

[Headless CLI guide](play-test.md#headless-play-test). Reference for
unattended operation: [Epic's command-line arguments](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-command-line-arguments-reference).
Rust3D uses its own fixed-rate input format, not an Unreal-compatible CLI.

- [x] Run a saved Main level, trigger Game Logic, inspect score, phase and
  recent node execution, and fail a job on a mismatched expected phase.
- [ ] Stable cross-edit entity IDs and a full project reference audit remain
  open. Node indices refer only to the loaded graph. PS-06 remains partial.

Linux cloud, no display, Vulkan ICD pointed at a nonexistent file:
`cargo test --locked --test headless_cli` passed four binary-level tests.
On the 120-tick walking route, both box and triangle obstacles prevented
completion. Hiding the obstacle yielded a win on tick 39. A graph interaction
scored 12 and won on tick 4. Separate checks: the lake fixture twice produced
identical JSON across 120 ticks; an authored 0.5 s timeout fired on tick 30
and returned status 1 unless failure was the expected result.

The 479 standard unit tests passed. Four software Vulkan checks also passed
for shared Play Test input, indoor/outdoor curbs, Game Logic UI and standalone
pause/quit. Not Windows packaging, a hardware performance test or a server.

    cargo test --locked --bin rust3d -- --ignored play_test_walks_curbs_but_not_jump_barriers play_test_capture_pause_and_focus_restore_authoring_safely standalone_pause_quit_closes_instead_of_opening_editor game_graph_ui_wires_and_runs_key_exit

### CH-09 · Playable camera handoff (partial)

Mission Setup's Cutscenes tab now edits intro/outro camera shots without
manual JSON. An optional timed camera blend targets the controller's
actual eye and aim after spawn corrections. It does not reposition the
capsule or write Sequencer keys. Hard cuts remain the default. The
standalone player and Play Test share the same transition; the headless
runner reports the same camera path and phase. See [Play Test](play-test.md).

Cloud Linux, Mesa llvmpipe Vulkan: the native editor test captured both
tracks, enabled the blend, saved, reopened and entered Play Test without
modifying the Main manifest. Standalone entered the blend and accepted
Enter to skip. Unit checks cover the yaw seam, corrected eye height,
10/30/60/120 Hz, skip and the final outro pose. The 60 Hz CLI replay
kept the player still during a 0.25 s intro and 0.5 s handoff, measured
the camera midpoint at tick 30, returned control at tick 45, and accepted
movement after that. No Windows package or P1000 evidence. Character
pose blending, arbitrary Sequencer playback, obstruction avoidance, and
full input-capture testing across transitions remain open.

    cargo test --locked intro_handoff
    cargo test --locked --test headless_cli cli_handoff
    cargo test --locked --bin rust3d -- --ignored --test-threads=1 mission_setup_saves_reopens_and_enters_play_test standalone_intro_blends_and_allows_skip game_graph_ui_wires_and_runs_key_exit

### CH-09 · Camera clearance during a handoff (partial)

The launch path now checks an 8 cm sphere against the resolved Play
Test geometry. Straight handoffs use one sweep. Optional curved handoffs
test up to 32 segments once and display that same piecewise path. A hit
holds the last shot and returns control on schedule with a cut. Neither
the capsule nor the saved camera keys are moved.

    cargo test --locked --test headless_cli cli_checks_camera_clearance

The 60 Hz CLI regression checked both a box and the existing Stage
triangle mesh. With a visible obstacle the straight blend held at
z = −3 m instead of reaching the obstacle at tick 30. With the obstacle
hidden the same handoff reached z = 0 m. An overhead control at y = 3.6 m
cleared the obstruction with a midpoint at y = 2.6 m. Raising the obstacle
into that arc blocked it. A slab 45 mm above the central ray also blocked
the straight move. Both paths returned to the same player eye at tick 45.
This does not sweep individual authored shots, animated objects, or the
full camera near plane. Windows and human play testing are still open.

### CH-09 · Shot lenses and zoom (partial)

Intro and outro shots can override the gameplay lens. Angle endpoints,
camera timing and the optional player blend now use one view sampler.
A blocked path holds the end angle with the pose; skipping to control
restores the player angle immediately. **Match size** calculates an
end angle once, not a live target constraint. This covers field of view,
not focus pulls, aperture, character animation blending or lens distortion.
See [Mission Setup](play-test.md#optional-course-and-cutscenes).

The unit check projected an off-centre point through 61 samples of a
straight dolly (8 m → 3 m) with less than 0.00001 vertical NDC drift.
A saved 60° project replay at 60 Hz, 90° → 30° over half a second then a
half-second handoff, measured 30° at tick 30, 40.21° at tick 45 and 60°
at tick 60. The native UI test toggles the override, clicks Match size,
saves, reopens and starts Play Test. The standalone test checks Enter
during the transition. The separate frame check uses stationary cuts
and no manual scene or post-processing changes.

    cargo test --locked dolly_zoom
    cargo test --locked --test headless_cli cli_samples_optical_zoom
    RUST3D_LENS_SCENES=/path/to/glbs RUST3D_LENS_OUT=/existing/output cargo test --locked --bin rust3d standalone_lens_frames_change_and_recover_on_cut -- --ignored --nocapture

Use the [two pinned GLBs](../tools/environment-lighting/README.md)
as `sponza.glb` and `playset.glb`. The output directory is optional.
Cloud Vulkan (Mesa llvmpipe), 640×352: a cut from 45° to 23° changed
189,471 pixels in Sponza and 45° to 15° changed 198,498 in Playset.
Returning to 45° restored the original frame byte-for-byte in both cases.
These are framing checks, not image quality or hardware performance scores.
