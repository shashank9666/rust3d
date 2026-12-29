# Play Test

**Play Test** in the main toolbar starts a local first-person walkthrough from the current viewport eye and direction. Pilot a saved camera before starting if you want a repeatable viewpoint. This is separate from **Play Animation**.

- **WASD / arrow keys:** walk. **Right-drag:** look. **Space:** jump.
- **Respawn:** return to the start. **Esc** or **Stop:** return to the editor.
- Assign **Details → Physics → Static Collider** to the meshes you need to bump into. The controller uses the authored box, sphere, or capsule proxy, not the visible triangles. The built-in Y=0 floor is always present in this first slice; landscape collision, dynamic rigid bodies, and moving platforms are not yet supported.
- The view uses authored static actor transforms rather than playing the Sequencer. Play Test keeps its camera, input, and collisions in memory, so it cannot move authored actors or write timeline keys. Starting it pauses animation playback and stopping preserves the playhead.

This is a gameplay foundation, not a standalone game player. Spawn actors, game logic, interactions, gamepads, runtime animation, and packaged builds are future work.
