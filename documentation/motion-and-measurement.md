# Motion and measurement tools

## Retime a shot

Open Sequencer, select an actor with transform keys and open the Transform Curve Editor. Expand **Transform dope sheet**. Set an inclusive In and Out range. **Set in** and **Set out** use the playhead.

1. Set the scale to 150% to stretch time. With In at frame 10, a key at frame 30 moves to frame 40.
2. Use Step to snap to a frame grid starting at In. Shift moves the snapped result by a signed number of frames.
3. Enable **All actors** to edit all transform tracks together. Press **Scale & snap**. A collision or an out-of-range destination cancels the whole edit.

**Bake range** replaces the selected interval with linear samples from the original transform curve. Step 1 samples each integer frame. The final endpoint is always included. Intermediate subframes and spline segments adjoining the selection can change. The sequence limit is 16,384 transform keys.

**Euler filter** unwraps each axis relative to the previous key. A rotation from 350 to 10 degrees becomes 350 to 370 degrees. Avoid this operation on deliberate full turns.

These actions affect transform tracks. Lens keys, camera cuts, animation clips, dialogue and shot edits keep their times. Save the project to retain edits.

## Preview movement

Enable **Motion trail** or **Onion skin** in the Transform Curve Editor. Leave Sequencer open in the regular viewport. Blue indicates the past and orange the future. The frame interval beside Onion skin controls both ghost offsets.

The trail shows up to 120 frames on either side of the playhead. Hold Alt and click a white actor knot to seek. Hold Alt through the end of a drag to move a knot in the camera plane. Rotate the view to edit depth. For a rig, choose a joint under **Trail target** to see its sampled motion. Joint paths are read-only.

Onion skins use projected mesh triangles up to 300,000 vertices. They appear over the scene without depth testing. Triangles crossing a camera clipping plane may disappear. The preview uses transform and rig samples, so physics and procedural offsets can differ. Overlays stay out of movie exports.

## Inspect the viewport

Press **G** to toggle Game View and **F11** to toggle immersive view. Both suppress the grid and editor overlays. F11 also removes the main editor panels. Toggle each shortcut again to restore normal editing.

In a regular perspective or orthographic viewport, middle-click a mesh for its world-axis bounding box. Click a second point to measure straight-line distance and a third to measure the angle at the second point. A fourth click starts again. Shift and middle-click clears the measurement. Middle-drag still pans.

Measurements are world-space snapshots in metres. Picking uses the actor transform and base mesh. For a deformed character the surface can differ from the posed skin.

## Regression checks

Run these from the source root. The last three checks require a working graphics adapter.

```powershell
cargo test --locked
cargo test --locked sequencer_shortcuts_scrub_key_and_respect_context -- --ignored
cargo test --locked middle_click_geometry_in_both_views -- --ignored
cargo test --locked motion_knots_and_ghosts -- --ignored
```
