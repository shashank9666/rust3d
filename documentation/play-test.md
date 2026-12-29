# Play Test

**Play Test** in the main toolbar starts a local first-person walkthrough from the current viewport eye and direction. Pilot a saved camera before starting if you want a repeatable viewpoint. This is separate from **Play Animation**.

- **WASD / arrow keys:** walk. Hold **Shift** while moving forward to sprint. **Right-drag:** look. **Space:** jump. Movement accelerates and brakes instead of snapping to full speed, and a jump pressed just before landing is queued briefly.
- **Respawn:** return to the start. **Esc** or **Stop:** return to the editor.
- Assign **Details → Physics → Static Collider** to the meshes you need to bump into. The controller uses the authored box, sphere, or capsule proxy, not the visible triangles. An upright, visible Landscape uses its sculpted heights and holes as collision. The Y=0 floor is used only when there is no supported Landscape, so valleys below zero and holes have no invisible floor. Falling far below the terrain respawns the player. Dynamic rigid bodies and moving platforms are not yet supported.
- The view uses authored static actor transforms rather than playing the Sequencer. Play Test keeps its camera, input, and collisions in memory, so it cannot move authored actors or write timeline keys. Starting it pauses animation playback and stopping preserves the playhead.

This is a gameplay foundation, not a standalone game player. Spawn actors, game logic, interactions, gamepads, runtime animation, and packaged builds are future work.

## Optional course and cutscenes

A saved project can supply a `play-course.json` beside its scene manifest. The
file defines a title, goal center and radius, a spawn eye and aim point, and
optional `intro` and `outro` shot lists. Each shot defines `eye_from`,
`eye_to`, `look_at`, and `seconds`. Camera travel eases in and out within
a shot; camera changes between shots are cuts. Enter skips an intro or outro
shot sequence. Reaching the goal triggers the outro once. Respawn returns to
the playable start. No course file is needed for an ordinary walkthrough.
