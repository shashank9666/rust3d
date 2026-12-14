# Widget Blueprint Studio

Open **Content Drawer → Widget Blueprints**. This tool edits the active level's interactive canvas. The separate **Scene Blueprints** tool still handles scalar animation graphs.

1. **Designer:** Add a Button and a Label. Drag them apart or set precise coordinates under Layout. The hierarchy controls drawing order. Panels, labels, buttons, and checkboxes are supported.
2. **Event Graph:** Click **Example: Button changes label** to create a working graph. To build one yourself, add an **On Click** node and bind it to the button, then add a **Set Text** node and bind it to the label. Click **Next**, then **In**. Right-click an output to remove its connection.
3. **Interactive Preview:** Click the live button to see the label change. **Restart Preview** resets widget and Boolean state and runs the start event.
4. **Save Project** writes the active level. Reopen it to keep editing. Undo and redo cover authoring edits; preview values never replace authored defaults.

## Nodes and execution

Events: preview start, button click, checkbox change. Actions: set text or visibility, set a Boolean, copy a checkbox into a Boolean, play or pause the editor sequence, and seek to a frame. Branch routes **True** and **False** to separate paths. A node may be unbound while authoring; an unbound parameter does not change a target. Seek is clamped to the open sequence. One entry is allowed per event; cyclic connections are rejected. The executor has no filesystem, process, or network operations.

This is an editor-preview visual scripting foundation, not a complete general-purpose scripting or application runtime. One canvas per level is supported. Nested reusable widgets, responsive constraints, custom functions, arbitrary actor/component APIs, external game HUDs, and movie compositing are not included.
