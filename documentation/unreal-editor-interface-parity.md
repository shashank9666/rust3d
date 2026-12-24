# Rust3D editor interface parity

Behavior and visual reference: [Unreal Editor Interface (UE 5.9)](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface).
This covers the Level Editor described there, not all Unreal subsystems. Use Rust3D's own icons, branding and renderer. Keep Sequencer and VRM authoring first-class. A label or disabled control is not parity.

## Local Windows UI reference: deepseek_unreal

Use the separate local prototype for visual comparison. The debug directory contains the Project Browser executable; the useful reference material is in sibling directories:

- `screenshots/first.png` and `screenshots/second.png`: compare the three-column Project Browser (categories, templates, preview and defaults) and the fixed bottom row for location, name and Create/Cancel.
- `src/app.rs`: inspect the Project Browser surfaces and layout. `src/editor.rs`: inspect the editor palette, top menus, action groups and dock layout. Palette samples from the editor: background `#141414`, panel `#1E1E1E`, header `#282828`, active accent `#0070E0`; compare text contrast separately.
- Prefer the prototype's spacing and hierarchy as visual references, not proof of working commands. Several top menus contain only placeholder labels. Keep Rust3D's live actions, shortcuts, original branding and artwork; do not import the prototype's binaries, branded art, assets, or placeholder implementations.

## Six embedded demos reviewed

| Demo | Behavior to preserve when comparing the native editor |
| --- | --- |
| Viewport types and modes | Default exposes editor overlays; Cinematic is a clean preview. Visualization changes are local to the viewport, not a change to the scene. |
| Scalability | Hover/fly out from the viewport performance menu; the active tier stays visibly selected. Grouped quality controls update the live preview. |
| Left-mouse navigation | A drag on empty space steers and dollies; a click still selects/deselects. It must not steal a gizmo drag. |
| Right-mouse navigation | Hold right mouse and fly using WASD/QE. Releasing returns to editing, without dragging or keying an actor unless piloting it. |
| Transform gizmos | The selected actor is outlined and highlighted in the Outliner. The gizmo and XYZ readouts update together through the drag; move/rotate/scale are distinct. |
| Content Drawer | Drawer opens above the existing viewport. Folder navigation remains usable, clicking away dismisses it, and Dock in Layout turns it into a persistent browser without retiring the drawer shortcut. |

## Interface acceptance map

| Surface | Native baseline | End-to-end acceptance / remaining work |
| --- | --- | --- |
| Menu bar | File, Edit, Window, Tools, Build, Select, Actor and Help | Consistent menu widths, separators and shortcut labels. Verify New/Open/Save All, cancellation, keyboard focus and restoration. Only show available actions. |
| Main toolbar | Save, mode selector, Add, cinematics and playback; extra animation commands | Match action grouping and spacing at narrow widths and high DPI. Test save, mode switching, add, play, pause and stop without losing edit selection. Game deployment and PIE are not equivalent to animation preview. |
| Viewport toolbar | Transform tools, snap controls, views, show flags, performance | Test controls in free, orthographic and piloted views; keep toggle states visible. Compare snapping behavior, mode defaults and the quality flyout against the demos. Unavailable options are gaps. |
| Level viewport | Perspective/orthographic, overlays, gizmos, navigation, selection | Test empty-space vs gizmo drags, F focus, outlines, Escape, and projection changes on the same scene. Match editing feedback, not the rendering of Epic's template. |
| Outliner | Hierarchy, visibility, search, folders, row menus | Test bidirectional selection, filters, empty deselection and drag/drop. Multiple independently filtered Outliners and full column layouts are not verified. |
| Details | Search, categories, actor properties and a selection lock | With A inspected, lock Details and select B. B stays selected in the scene while Details shows A; unlock follows B. Removal releases or remaps the lock. Component tree and richer per-component editing are separate work. |
| Content Drawer / Browser | Temporary drawer, a docked instance and a floating browser | Recheck Ctrl+Space, click-away, Dock in Layout, independent folder state and browser resizing together. Asset thumbnails and folder tools should remain functional at small sizes. |
| Bottom toolbar | Content Drawer, Output Log and save status | Check placement and keyboard access. Unreal trace/stall tools, Derived Data, Live Coding and revision controls are not implied by matching the toolbar's look. |

## Layout and interaction gate

Check 1280x720 and 1920x1080, plus Windows scaling at 125%: header controls remain reachable; long lists scroll without enlarging docks; editing and viewport shortcuts do not fire while typing. Compare margins, row height, tab active backgrounds, separators, and hover/focus states using the same panel contents. Layout acceptance is to drag, resize, detach, re-dock, save, reopen, and reset without losing project edits. Native panel-specific undocking and saved sizes are not equivalent to free-form tab docking for every panel.

Prioritize a new reusable dock layout and visual tokens over duplicating one-off widgets. Keep camera cuts, actor transform keys, faces, hands and the motion library reachable in the Animation workspace. Verify using an editable Rust3D project, not a static screenshot.
