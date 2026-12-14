# Animation and camera workflow

This guide covers a single Rust3D sequence, from blocking a shot to exporting it.

1. **Set the duration.** Open Sequencer and use **Duration** to set the frame count.
   A minute at 24 fps is 1,440 frames (0 through 1,439). Earlier projects with no saved
   duration still open at 240 frames. A shorter duration is refused if it would exclude
   existing cuts, keys, animation sections or the start of dialogue.
2. **Block the performance.** Import and place a rigged GLB/VRM actor. Add a clip on
   its **Animation** lane, move or split the section, and use **Source In/Out** to trim
   the motion without changing its timeline placement. Use transform keys for actor
   blocking. Supported rigs also expose the existing hand and mouth-key tools.
3. **Create a shot.** Frame the main perspective viewport, choose a frame, and press
   **Camera** in Sequencer (or **New Camera + Cut** in the Animation Editor). The new
   Cine Camera is placed at the current view and starts a cut at the playhead.
   Creation and binding undo together. Use the **+** in the Camera Cuts row to bind
   an existing camera; right-click a cut to move, replace or remove it.
4. **Animate the camera.** Undock the Animation Editor and select the shot's camera.
   Turn **Lock** off on Camera Cuts and stop piloting before navigating the free
   perspective viewport. At the start and end of the move, use **Key from Free View**
   to capture the position and rotation without changing lens settings. The detached
   preview still follows the cuts. This command deliberately refuses an orthographic
   view or a camera whose active look-at/procedural transform would override the pose.
   Right-click a transform key to move it to an empty playhead frame, delete it, or
   change its outgoing interpolation. **Time View** fits, zooms around the playhead,
   or pans to an exact starting frame without changing the sequence.
5. **Set the lens and check the cut.** Use **Lens Keys** to animate focal length,
   focus distance and aperture. Enable Depth of Field on the camera if you want
   focus and aperture changes to affect blur. Scrub before, at and after each cut.
6. **Save and render.** Open Movie Render Queue from Sequencer and review the frame
   range, resolution and shutter options. With multiple temporal samples, **Shutter
   Timing** places the exposure after (**Frame Open**), around (**Frame Center**),
   or before (**Frame Close**) each output frame. This is an export setting saved
   in named render presets. Samples stay inside the current cut and shot trim; if
   no exposure interval fits, that frame renders at its exact time. Old presets
   default to Frame Center. Choose MP4 or PNG frames. H.264 MP4 export
   needs FFmpeg; a full-length test export should be decoded and checked, not judged
   only by the presence of an MP4 file.

This is a single-sequence workflow. Nested shots, camera-cut blends, dedicated
rail/crane rigs, generalized character constraints and live dialogue playback are
not part of this change.

