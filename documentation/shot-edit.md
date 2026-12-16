# Shot Edit

Use **Sequencer > Shot Edit** to assemble a film from editable ranges of the
project's existing source timeline. Moving, slowing, grouping, or changing the
take of a shot does not rewrite source animation, lens keys, camera cuts, or
dialogue.

1. Place the source playhead within a camera cut and click **Add Current Camera
   Cut**. Or use **Add Source Range** to name a shot and enter inclusive in/out
   frames.
2. Use **Up** and **Down** to reorder. The edit closes gaps automatically. Under
   **Shot**, change the name, trim, or **Speed**, then click **Apply Trim /
   Speed / Take**. At 50%, a four-frame source range plays for eight edit
   frames. The monitor shows the exact source time, which can be between keys.
3. To work on part of a film separately, select adjacent row numbers in
   **Group Range**. Click **Open Nested** to edit that group's local timeline.
   Back in the parent, trim or retime that edit as one shot. An untrimmed group
   follows the length of its children; explicit trims are preserved. Restore the
   full range and 100% speed before ungrouping.
4. To try different performances, place the source playhead at the start of an
   alternate performance. Open the original shot's menu and choose **Add
   Alternate From Source Playhead**. Name the take, optionally pick a camera,
   and apply. Switch between it and **Original** without moving the clip or
   changing its speed. Changing the shot's trim moves the bounds of every take
   together. A take without a camera override uses the original cut track at
   the source time of that take.
5. Scrub or play in Shot Edit; this does not seek the main Sequencer. Use **Go
   to Source** to deliberately jump to the corresponding source range. Use
   **Export Full Edit** or **Shot > Export This Shot** from the master edit.
   Movie and PNG ranges use edit frame numbers. Motion blur stays within the
   active nested span and camera cut. MP4 dialogue follows the same retiming;
   changing speed also changes dialogue pitch. On Windows, Play Edit now previews the dialogue with the same source-range and speed mapping as export, including the currently opened nested take. It shares Sequencer's Audio preview and audible-scrubbing switches. Pause, closing the window and leaving Sequencer stop playback.
6. Save to keep edits and active takes. Undo and redo affect the arrangement,
   not the source keys. Existing flat edits still load with no retiming or
   take changes.

Nested edits live inline in the project and share its animation source.
Separate sequence asset files, crossfades between shots, and pitch-preserving
dialogue retiming are not available.
