# Editor and scene tools

- **Viewport:** Inspect the scene, switch between perspective and orthographic views, and transform objects.
- **Outliner and Details:** Find actors, toggle visibility, and edit properties. Right-click a row for available actions such as framing, renaming and organizing it. The built-in **Lighting** folder is shown even when empty, unless **Hide Empty Folders** is enabled. It does not add lights to the scene.
- **Content Browser:** Import, inspect and place assets. **Ctrl+Space** toggles the Content Drawer (Cmd on macOS). Dock and resize the Content Browser if you want it always visible.
- **Window:** Toggle panels, save and load named layouts, or reset the default layout. Panel placement does not affect exports.
- **Output Log:** Check diagnostics for failed imports, GPU problems, and export errors.

Use **Q/W/E/R** to select, move, rotate and scale. Drag a handle, and press **Esc** to cancel. **F** frames the selection. Orbit with **Alt+left-drag**, pan with middle-drag, and use right mouse plus **W/A/S/D** to fly in Perspective. **Q/E** moves down/up during flight. Configure snapping under **Edit → Editor Preferences**. Show or hide the viewport grid independently.

| Tool | What it does |
| --- | --- |
| Static Mesh Editor | Separate preview, mesh statistics, UV and material-slot inspection |
| Material Editor | Edit supported PBR material values. **Apply** updates scene instances; saving keeps the override |
| Modeling | Creates primitives or applies supported mesh/normal/UV operations. **Apply to Copy** creates a variant and keeps the source intact |
| Mesh Paint | Instance tint for supported meshes. No vertex-paint brush |
| Landscape | Sculpt and tint the native heightfield; import supported heightmaps and export height data |
| Placement | Add cameras, sun/point/spot/rect/sky lights, fog, sky and available scene actors |
| Particles | Seeded billboards driven by sequence time; edit emission, spread, lifetime and size |
| Physics | Deterministic, translation-only rigid bodies with axis-aligned mesh bounds, contact against upright visible Landscape under the body center, and a Floor Y plane used only outside visible terrain or over a hole. Terrain can support bodies below Floor Y. The explicit frame 0 key initializes the body; later keys do not drive it. Play previews simulation without changing authored placement. Pause, stop, or scrub to edit at the current frame. Movie export still samples physics regardless of preview transport state. No contact-driven rotation, arbitrary mesh collision, or live cloth |

Use a copy for destructive geometry experiments. Full history-based mesh editing, arbitrary material graphs, and open-world streaming should not be assumed.

## Viewport bookmarks and speed

In the Perspective menu, open **Bookmarks** to set, jump to, or clear a slot.
**Ctrl+0-9** records the current view; **0-9** restores it. A bookmark stores the
camera pose, projection, field of view and clipping. Save the level to keep its
bookmarks across restarts; each level has independent slots.
Open **Camera Speed** for Fine, Normal, and Fast presets and the manual slider.
Hold the right mouse button over the viewport and scroll to tune flight speed.

## Jump to an edit state

Open **Edit > Undo History** and select a recorded state to jump straight to it.
You can move backward or forward without repeating Undo or Redo. Making a new
edit discards later states. Landscape sculpts still have separate Undo/Redo.
