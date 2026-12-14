# Widget Blueprint Studio

Open **Content Drawer → Widget Blueprints**. This tool edits the active level's interactive canvas. **Scene Blueprints** is still the separate scalar animation graph.

## Design and reuse

Add panels, labels, buttons, and checkboxes. Drag widgets or enter coordinates under Layout. The hierarchy controls drawing order. Use the [layout preset library](reusable-widget-layouts.md) to reuse authored layouts; inserted copies have independent IDs and event bindings.

## Wire events and functions

Add an **On Click** node bound to a button, then connect its **Next** pin to a **Set Text** node bound to a label. **Example: Button changes label** creates that graph for you. Right-click an output to remove its wire.

For reusable behavior within a level, add **Function Entry**, give it a name, and wire its output to a chain of actions. Add **Call Function** to another chain and pick the named entry. The caller continues at its own **Next** pin after the function reaches **Return** or the end of its chain. Functions can share level Booleans and call other functions. Recursive calls and graph cycles are rejected. There are no parameter or return-value pins yet.

Events: preview start, button click, checkbox change. Actions include widget text and visibility, Boolean checks and branching, sequence play/pause/seek, and actor preview overrides. **Set Actor Visibility**, **Set Actor Offset** (world-space metres), **Set Actor Yaw Offset** (local Y), and **Reset Actor Overrides** affect the main viewport and camera inset while **Interactive Preview** is open. They don't change authored transforms, physics, the Outliner, or movie scene actors.

## Preview, save, and export

**Interactive Preview** runs the controls without overwriting saved defaults. **Restart Preview** resets widget and actor overrides and runs the start event again. **Save Project** writes the active level; undo and redo cover authoring edits.

Enable **Render Widget Overlay** in Movie Render Queue for either MP4 or PNG sequence. Export runs **On Preview Start** once and composites the resulting widgets after motion blur, spatial AA resolve, and color grading, so captions and panels stay sharp. Pointer events and Sequencer or scene side effects do not run in offline overlays. The 16:9 authored canvas scales to fit the output, including portrait exports.

The executor is bounded and has no filesystem, process, or network operations. This is a level-oriented visual scripting system, not a standalone game UI runtime.
