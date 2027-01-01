# Play Test

**Play Test** in the main toolbar starts a local first-person walkthrough from the current viewport eye and direction. Pilot a saved camera before starting if you want a repeatable viewpoint. This is separate from **Play Animation**.

- **WASD / arrow keys:** walk. Hold **Shift** while moving forward to sprint. **Click the viewport:** capture the mouse for first-person look. **Right-drag** remains available without capture. **Space:** jump. Movement accelerates and brakes instead of snapping to full speed, and a jump pressed just before landing is queued briefly.
- **Escape:** pause and release the mouse. **Resume** (or Escape again) returns to play without re-capturing; click the viewport to capture again. **Restart** returns to the start. **Stop Play Test** returns to the editor.
- Losing window focus pauses automatically. Returning focus does not resume. If you held a movement key while leaving the window, release it and press it again after resuming. Timed objectives and cutscenes do not advance during the pause.
- Assign **Details → Physics → Static Collider** to the meshes you need to bump into. By default the controller uses the authored box, sphere, or capsule proxy. An upright, visible Landscape uses its sculpted heights and holes as collision. The Y=0 floor is used only when there is no supported Landscape, so valleys below zero and holes have no invisible floor. Falling far below the terrain respawns the player. Dynamic rigid bodies and moving platforms are not yet supported.
- **Open passages:** on a static, unskinned mesh, turn on **Use mesh in Play Test** to walk through doorways or hollow machinery. This replaces the solid proxy for player movement and interaction sight lines only. Each visible instance counts toward a combined 250,000 triangle limit. Play Test refuses invalid or over-budget meshes rather than silently changing collision. Transparent pixels are not openings. The actor's regular collider still applies to cinematic physics. This does not add character bone physics.
- **Curbs and stairs:** place a static Box collider on each level tread. For predictable walking, use 15 cm risers with 40 cm deep treads and clear headroom. Walk into the steps normally, without jumping. The controller follows the edge over several physics ticks. It does not infer a flight of stairs from a single box around an entire staircase. Taller barriers still require a jump. This moves the first-person collision capsule, not a visible character's foot bones.
- The view uses authored static actor transforms rather than playing the Sequencer. Play Test keeps its camera, input, and collisions in memory, so it cannot move authored actors or write timeline keys. Starting it pauses animation playback and stopping preserves the playhead.

This is the gameplay foundation shared by the editor preview and Windows player. Spawn actors, general game scripting, gamepads, and runtime animation are future work.

## Headless Play Test

Run a saved Main level from a terminal or CI runner without opening a window,
starting audio or requesting a GPU. Use the Rust3D binary, not the packaged
Play.exe launcher. Project paths can be directories or their scene.re5.json.

```text
rust3d --headless "My Game"
rust3d --headless --ticks 300 "My Game"
rust3d --headless --replay route.json "My Game"
```

With no replay, the player stands still for 60 ticks by default. Each tick
represents 1/60 second, not wall-clock time. A project with play-course.json
uses its spawn, movement, mission and optional Game Logic. Without a course,
the result is free_play at the default camera, not the last editor view.
This mode uses Play Test's CPU movement, static collision, landscape,
interaction and mission code. It does not play the Sequencer, validate
graphics or run a multiplayer server. Use [--mrq for offline frames or
--bake-room for room lighting](rendering-and-export.md) separately.

Example route.json for a course with an intro and an exit straight ahead:

```json
{
  "steps": [
    { "ticks": 1, "skip": true },
    { "ticks": 120, "forward": 1 }
  ],
  "expect": "complete"
}
```

A step holds forward/right (−1 to 1), sprint (boolean) and look (relative
mouse [x,y] per tick, ±4096) for its positive tick count. Jump, interact and
skip are one-shot buttons on the first tick only. Use lowercase field names.
Unspecified controls are neutral. During intro/outro shots only skip applies.
A terminal win or loss stops the run early. Replay limit: 256 KiB, 108,000
ticks total (30 simulated minutes). Do not combine --ticks and --replay.

Read the single JSON result on stdout. It includes feet in metres, elapsed
ticks, phase transitions, objective, failure, score and the last 64 graph
events. Node indices are zero-based within the loaded graph, not persistent
identifiers. Optional expect accepts free_play, intro, playing, outro,
complete or failed. Exit 0 means the requested phase was met, or no failure
occurred when expect was absent. Use expect: "complete" to reject unfinished
runs. Exit 1 signals a load/replay error, unexpected loss or phase mismatch.
Invalid command combinations print usage on stderr and exit 2.

## Game Logic: a playable first graph

On a saved **Main** level, choose **Game Logic** next to Play Test or
**File > Game Logic**. The separate Scene Blueprints graph still authors
animation. These gameplay events run only in Play Test and the standalone
game. They never write Sequencer keys or change the scene.

1. For a new, flat project, choose **Key & exit**, then **Save & Play**.
   The starter places a one-use interaction at spawn, not a physical key
   mesh. Press **E** to pick it up. Walk forward with **W** about four
   metres, stop at the exit prompt and press **E**. To test the false
   branch, visit the exit before picking up the key.
2. Reopen **Game Logic**, select **Check Flag**, and inspect the green
   True and orange False links. The first goes to **Win**; the second
   changes the objective. The flag named **HasKey** starts false.
3. To add points, click the **Next** pin on **Set Flag**, then choose
   **+ Add node > Add Score**. The editor inserts it into the wire and
   keeps the old destination. Save and play again to earn 10 points when
   you take the key. Change that amount in the inspector.
4. Use **File > Export Windows Game** to package the saved Main level
   with its mission. Keep the output folder together. In an existing
   level, place the trigger zones where the player can actually walk.

**Editing.** Drag a card to move it. Drag a right output to another card
or click the output and then the target. Right-click an output to unlink.
The inspector also has target lists and a Delete button. Use the wheel
to zoom, drag empty space to pan, or select **Fit**. Undo and Redo are
local to the graph draft. **Remove graph** restores the simple goal rule
on save. Cancel does not change the saved game. A graph and a timed
ordered challenge cannot be active at the same time. Switching off a
timed challenge and saving a graph replaces that challenge.

**Events.** Begin Play runs on the first gameplay tick after any intro.
After Time fires once after the configured number of active simulation
seconds. Enter Zone fires on entry, including starting inside it; the
repeat option requires leaving and re-entering. Interact uses one E
press in the nearest eligible zone, breaking ties by node number. Zone
distance is measured from the player's feet, not the camera. Spawn,
Goal and Selection buttons copy positions, not live entity references.
There is no wall or aiming check on graph zones yet.

**Actions and conditions.** Set Flag and Check Flag use exact,
case-sensitive names. Add Score changes the shared integer score;
Check Score takes True at or above the threshold. Set Objective changes
the HUD. Win begins the configured outro; Fail shows a reason and allows
R to retry. Restart clears flags, score, timers, objective overrides and
one-shot state. Pause suspends logic. Simultaneous events execute in
node order until a terminal outcome. Each output has one target; several
links may share a destination. Actions can end a chain without a wire.

**Debugging in Play Test.** Press **F3** or click **Logic (F3)** to
show a resizable panel with the current score, flags, remaining timers
and the last 64 executed nodes. Node numbers match the canvas. The
newest entries appear first; the branch result and score on a row are
the values when it ran, not the current values. For example, interact
at the exit before and after collecting the key to compare the False
and True paths. The trace is collected from the start of editor play
even when hidden. Restart clears it. It is not saved to disk or
collected by the standalone runtime.

**Limits.** Up to 64 nodes within the existing 32 KiB course budget.
Saving rejects cycles, missing event or branch outputs, unknown flag
reads, disconnected action nodes, and graphs without a reachable Win.
Structural validation does not prove physical reachability or that all
conditions can be satisfied. No custom code, actor spawning, physical
door movement or cross-session variable persistence. Older Rust3D builds
that do not know the optional logic field cannot load a graph course.

## Mission Setup in the editor

Open the saved **Main** level and choose **File → Mission Setup…**. Before
opening the form, aim the perspective viewport where the player should start.
In the form, **Use viewport position & aim** captures those two points. Set the
goal in metres, or capture the position of the uniquely named actor selected
in the saved Main scene. Save scene changes first if actor capture is disabled.

A simple mission ends on reaching the goal. Enable **Timed ordered interactions**
to add, remove or reorder steps, set their reach and prompts, and set the
countdown. Timed missions need at least two steps. Existing intro/outro shots,
movement settings, and footstep gain stay in the course. Existing noise and
success motion stay in a timed challenge unless you explicitly disable the
challenge and save.

**Save** updates only `play-course.json`; **Save & Play** also enters the
ordinary Play Test and is available when Main has no pending scene edits.
**Cancel** does not change the file. If validation fails, the draft stays
open for corrections. If a separate edit changed the course while the form
was open, cancel and reopen instead of overwriting it. Waypoint gizmos,
multiple playable levels and reachability analysis are [separate checklist
items](game-development-readiness.md).

## Optional course and cutscenes

Open **File → Mission Setup → Cutscenes** on a saved Main level.
Set up the viewport before opening the dialog. **+ From view** copies
the perspective eye, viewing direction and vertical FOV into a stationary shot;
**+ From spawn** uses the draft spawn and aim instead. Change **From**,
**To**, **Look at** and the duration to make a moving shot. **End at view**
copies the captured eye and aim, leaving the start intact. Keep the aim
point more than 10 cm from the whole path. Reorder or remove shots with
the row buttons. Each track allows up to eight shots, 0.1–15 seconds each.

**Shot lens** sets the vertical field of view for one intro or outro shot.
Use the same **Start FOV** and **End FOV** for a fixed lens. For example,
70° → 32° starts wide and pushes in without moving the camera. The lens
eases in magnification, not degrees, with the same timing as the camera.
For a dolly zoom, move directly toward or away from **Look at**, choose
**Start FOV**, then click **Match size** to calculate the end angle. This
matches scale at the aim plane throughout a straight axial move; on
other paths it matches the endpoints only. Click again after changing
the path or start angle. The button is disabled for unchanged distance
or a required angle outside the supported range.
**End at view** also takes the captured end angle when Shot lens is on.
Turn Shot lens off to inherit the player lens, as older shots and new
**+ From spawn** shots do. A shot does not change project settings.
In JSON, set the shot's optional `"fov_deg": [70, 32]` (5°–170° per angle).

For a smoother start, turn on **Blend to player** after adding an intro.
This adds 0.1–5 seconds after its last shot (initially 0.75). Only the
camera changes, easing to the first-person eye, aim and lens, including
ground and pitch corrections. Turn on **Curve path to player** to steer
the move around scenery. Adjust **Curve control** in world metres: the
camera bends toward this point, not through it. For example, placing
the control 2 m above the midpoint raises the midpoint by 1 m.

At launch Rust3D sweeps an 8 cm sphere along the handoff path against
the static Play Test collision world, including terrain and opted-in mesh
colliders. A blocked blend holds the final pose and lens and cuts at the
scheduled time instead of flying through the obstruction. Play Test
flags the blocked path during the intro. Move the control point and
try **Save & Play** again. A straight path needs one check, a curved path
uses 32 segments. This only checks the final handoff, not the authored
shots, the full camera frustum, moving actors or meshes without collision.
It does not animate the character, adjust focus or import Sequencer tracks. Leave the option off to keep a
hard cut. **Save & Play** tests the saved course. Enter skips the remaining
intro including the blend, or jumps to the final outro pose. Movement
begins on the next gameplay tick. Restart bypasses the intro.

In JSON use `intro_blend_seconds` for a blend and optionally set
`intro_blend_control` to [x, y, z]. Omit both for an immediate cut.
Headless replays report the final view and the launch-time path check
under `camera` (`eye`, `yaw_rad`, `pitch_rad`, `fov_deg`, `blend_blocked`), separately
from the collision controller’s `feet`. The CLI uses the saved Project Settings
FOV or 45° without a settings file. An invalid settings file fails the replay.
Play Test returns to the lens active when starting play, which can differ
from the project default if you temporarily changed the viewport.

A saved project can supply a `play-course.json` beside its scene manifest. The
file defines a title, goal center and radius, a spawn eye and aim point, and
optional `intro` and `outro` shot lists. Each shot defines `eye_from`,
`eye_to`, `look_at`, and `seconds`. Camera travel eases in and out within
a shot; camera changes between shots are cuts. Enter skips an intro or outro
shot sequence. On a simple course, reaching the goal triggers the outro once. Restart returns to
the playable start. No course file is needed for an ordinary walkthrough.

### Timed interactions

An optional `challenge` object upgrades a course to an ordered mission:
`seconds` sets the countdown; `steps` supplies two to sixteen interaction
zones with a world-space `center`, `radius`, `objective`, and `prompt`;
`exit_prompt` and `failed` describe the final interaction and timeout.
Walk into a zone and press **E**. The clock starts with the first interaction
and pauses when the viewport loses focus. Holding E does not repeat an action.
The exit needs its own E press after the other steps. In Mission Setup, enable
**Require clear view and aim** to require both range and a clear collision ray
within 30 degrees of the stable player view. **Aim height above zone** is in
metres (0.1–3); choose a point in open space just in front of the intended
object, not inside its collider. This applies to the current ordered step and
exit, and both the E prompt and activation use the same check. Walls need
authored static colliders; render-only surfaces and moving geometry do not
block this query. Existing courses remain proximity-only unless enabled.
The optional JSON field is `challenge.focus_height` (for example, 1.6).
Press **R** after failure
to reset the full attempt.

Optional `noise` fields are `exposure_seconds` of running, the meter's quiet
`recovery_per_second`, and the `failure` message. This measures actual planar
movement while sprint is held; it is not acoustic propagation or enemy AI.
Optional `success_motion` names one visible static mesh (`actor`) and moves it
by a world-space `offset` over `seconds` during the outro. That visual change
is discarded on restart or exit and is not a runtime moving platform.

## Export a Windows game

In the **Windows build of Rust3D**, open and save the **Main** level with a
valid `play-course.json`. Choose **File → Export Windows Game…**, then choose
a parent directory. Rust3D creates a new `<project name> - Windows Game` folder
with `Play.exe` and its `Rust3DGame` data folder. An existing export is not
overwritten. Send the entire folder (or zip the folder), not just the EXE.
On Windows, double-click **Play.exe**. The game starts without the editor;
**Escape** opens Pause; choose **Quit Game** to exit the standalone window. The launcher
name and data-folder placement must stay intact.

The target is the architecture of the running Windows editor. The player uses
the same movement, static physics, authored lights, interactions, and cutscenes
as Play Test. The export is a portable development build, not an installer
or a signed Store release. It does not turn editor-only systems or arbitrary
Sequencer tracks into runtime gameplay. Room-bounce lighting cache portability is not part of this first export. Windows graphics drivers must support
one of the engine's wgpu backends. Exporting from another host to Windows is
not an editor feature, and Linux/macOS distribution is not yet supported.
For developer smoke tests only, `rust3d --play-package path/to/project` can
start the standalone player directly on a host with a matching Rust3D build.

### Walking pace and camera comfort

A course can optionally set `"movement": {"walk_mps": 1.65, "sprint_mps": 4.0}`.
Pace is in metres per second. The profile changes the runtime's collision-driven
movement speed, not the scale of the world. Legacy courses retain their old speeds.
**Camera sway** can be switched off in Play Test or the packaged player; it changes
only the view and never changes the player collider, interaction reach, or sprint noise.

### Footstep effects

Add `"footstep_gain": 0.72` at the top level of `play-course.json` to enable
the built-in heel/sole effects (0 is silent; 1 is full level). Existing courses
without this setting stay silent. Footstep contacts follow actual grounded
motion, not held keys, and use the same cadence whether **Camera sway** is on
or off. They stop when the player stands still, pushes against a wall, or is
airborne. The **Footsteps** checkbox mutes them during the current session.
Focus loss, cutscenes, restart, and exit cancel pending effects. Native audio
output currently uses the Windows default sound device, without changing its
volume or requiring an external player. Linux still runs the same simulation
and can render the test PCM to a file; it does not play these effects live.

### Static mesh regression

Use the external [iSpy WebGL CMS muon barrel](https://github.com/cms-outreach/ispy-webgl/blob/42b7d687344877f25213ec7650fc58148e87af2e/geometry/gltf/muon-barrel.glb)
(iSpy WebGL authors, MIT). Point `RUST3D_BARREL_GLB` to the downloaded
GLB and run:

    cargo test --locked play_test_open_barrel -- --ignored --nocapture

The test saves and reopens both collider choices, checks line of sight,
walks into the hollow detector and turns into its wall, then resets and
walks all the way through at a 10 Hz input rate. The collider uses all
49,656 source triangles before degenerate filtering, not a custom shape
for this model. The floor is the level's default Y=0 floor. This exercises
the first-person capsule, not ragdolls, moving meshes or skinned characters.
