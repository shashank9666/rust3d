# Shot Edit

Use **Sequencer > Shot Edit** to assemble a film from editable ranges of your
existing source sequence. The edit is separate from the source timeline. Moving
or removing a shot does not move or delete any source keys, camera cuts, or audio.

1. Place the source playhead on a camera cut and click **Add Current Camera Cut**.
   Or use **Add Source Range** to name a shot and enter inclusive in/out frames.
2. Use **Up** and **Down** to reorder the selected ranges. The master edit
   closes the gaps automatically. The range list shows both time coordinates.
3. Use **Shot > Apply Trim / Rename** to commit changes, or **Go to Source** to
   jump back to the source and edit animation, lenses, rigs or dialogue.
4. Scrub or play the assembled picture in the separate monitor. Timeline audio
   is still silent in the editor. Camera cuts inside a source range are retained.
5. Choose **Export Full Edit** or **Shot > Export This Shot**. The export range
   uses assembled edit frames. MP4 dialogue follows those same boundaries.
   For a clean image sequence, PNG frame numbers retain their edit positions.
6. Save the project to keep the named ranges and their order. Undo and redo work
   on the edit without rewriting the source sequence.

The editor supports a single level of assembly over the project's source
timeline, at its frame rate. Repeat a range to reuse it. There are no separate
child-sequence assets, recursive nesting, take management, or crossfades yet.
Projects without shots retain the normal Sequencer export and existing file format.
