# Editor and scene tools

- **Viewport:** Inspect the scene, switch between perspective and orthographic views, and transform objects.
- **Outliner and Details:** Find actors, toggle visibility, and edit properties. Right-click a row for available actions such as framing, renaming and organizing it. The built-in **Lighting** folder is shown even when empty, unless **Hide Empty Folders** is enabled. It does not add lights to the scene.
- **Content Browser:** Import, inspect and place assets. **Ctrl+Space** toggles the Content Drawer (Cmd on macOS). Dock and resize the Content Browser if you want it always visible.
- **Window:** Toggle panels, save and load named layouts, or reset the default layout. Panel placement does not affect exports.
- **Output Log:** Check diagnostics for failed imports, GPU problems, and export errors.

Use **Q/W/E/R** to select, move, rotate and scale. Drag a handle, and press **Esc** to cancel. **F** frames the selection. Orbit with **Alt+left-drag**, pan with middle-drag, and use right mouse plus **W/A/S/D** to fly in Perspective. **Q/E** moves down/up during flight. Configure snapping under **Edit → Editor Preferences**. Show or hide the viewport grid independently.

**Getting back to Free View.** When piloting a camera or actor, or following Camera Cuts, click **Free View** at the top left of the viewport or press **Esc**. This returns to the previous editor camera without moving the actor or editing the sequence. A focus picker or other active tool can take the first Escape. **Lock** on the Camera Cuts row ends any manual pilot; **Unlock** returns to free navigation, not to the old pilot. Use **Frame Selected** (default **F**) instead to leave the camera and center your selection. During right-mouse flight, **F** retains its navigation function.

Game View and immersive mode hide the Free View button. After leaving a camera, press **Esc** again to restore hidden Game View and immersive controls. Play Test has separate pause controls.

| Tool | What it does |
| --- | --- |
| Static Mesh Editor | Separate preview, mesh statistics, UV and material-slot inspection |
| Material Editor | Edit supported PBR material values. **Apply** updates scene instances; saving keeps the override |
| Modeling | Creates primitives or applies supported mesh/normal/UV operations. **Apply to Copy** creates a variant and keeps the source intact |
| Mesh Paint | Instance tint for supported meshes. No vertex-paint brush |
| Landscape | Sculpt and tint the native heightfield; import supported heightmaps and export height data |
| Placement | Add cameras, sun/point/spot/rect/sky lights, fog, sky and available scene actors |
| Particles | [Seeded particles](particles.md) with continuous or timed burst emission, optional floor bounce, and shared viewport/export sampling |
| Physics | [Rigid bodies](rigid-body-physics.md) with an opt-in Rapier solver for box, sphere and capsule colliders, plus the legacy translation-only solver. Play and movie export evaluate physics; paused editing stays authored. |

Use a copy for destructive geometry experiments. Full history-based mesh editing, arbitrary material graphs, and open-world streaming should not be assumed.

## Actor Classes: shared materials and character loops

1. Place an imported mesh or rig, select it and choose **File > Actor Classes** (also available through **Classes** in the character toolbar). The Material Editor opens the same dialog at its current slot after you apply/reset any draft.
2. Name the class, e.g. **Scout**. Use **Library > New from this mesh** when a class already exists. Enable **Override source slot** for each material you want to control. Change base colour, roughness and metallic together; the mesh and texture maps stay shared.
3. For a rig, assign embedded or retargeted clips to **Idle**, **Walk** and **Run**. Pick the default loop with the radio button. Unassigned cycles use the bind pose. These are explicit loop choices, not automatic movement transitions.
4. Choose **Create & link**, then reopen the class and use **Place instance**. For an existing actor with the same asset choose the class from **Library**, open **Instance overrides** and use **Link selected**. If no actor is selected, **Create class** just adds a definition.
5. Under **Instance overrides**, choose a different cycle, speed or phase, or override a whole slot for this actor. Disable that override to follow the class again. **Apply defaults** updates linked instances; custom single clips are preserved unless you opt to replace them. Sequencer sections and keyframes stay separate. Play Test uses the single clip on the gameplay clock, not the parked timeline.
6. Save the level. Classes belong to that level, not to a global asset library. Unlinking restores source material factors but leaves the current single clip. Unlink all instances and delete the unused class before replacing/removing its source, or import a separate copy.

Limits: 128 definitions per level, 32 overridden slots per definition or instance and the existing eight live rig budget. No class inheritance tree, script methods or automatic locomotion controller.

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


### Workspace panels

- Drag the dotted edge of the **Inspector**, **Sequencer**, or a docked **Content Browser** to resize.
- Drag the divider between **Outliner** and **Details** to adjust their split, or double-click it to reset.
- Drag the **Content Browser** title bar to float it; drop near an edge to dock it there.
- Drag the **Sequencer** title out or double-click it to open the floating, resizable **Animation Editor**. Choose **Dock Timeline** to return.
- The **Character Rig & Face** window moves by its title bar and resizes from its edges or corners.
- Active and named workspace layouts remember panel sizes. **Window → Load Layout → Default Editor Layout** clears the custom sizes.

### Locking Details

Select an actor and click **Lock** in the Details header. Selecting a different
actor changes the viewport and Outliner selection without changing the actor
shown in Details. Click **Unlock** to follow selection again. The lock is a
temporary editor state, not saved to the project. Scene removal and pivot
operations require the inspected actor to be selected.

See the [Unreal Editor interface parity map](unreal-editor-interface-parity.md).
