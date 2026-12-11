# Windows shortcut map for Rust3D

This is a working comparison against Epic's [viewport controls](https://dev.epicgames.com/documentation/en-us/unreal-engine/viewport-controls-in-unreal-engine), [Sequencer hotkeys](https://dev.epicgames.com/documentation/en-us/unreal-engine/sequencer-hotkeys-in-unreal-engine), and the reference editor menus. It does not enumerate shortcuts added by every Unreal plugin, asset editor, or user profile. The installed Unreal editor's **Edit → Editor Preferences → Keyboard Shortcuts** is the authoritative inventory for that installation; its [INI export](https://dev.epicgames.com/documentation/en-us/unreal-engine/customizing-keyboard-shortcuts-in-unreal-engine) is for customized Unreal bindings, not a Rust3D profile.

## Workspace and viewport

| Shortcut | Rust3D |
|---|---|
| Ctrl+N / Ctrl+O / Ctrl+S | New, Open, and Save |
| Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z | Undo / Redo; scope depends on the active editor |
| Ctrl+X / C / V / D; Delete | Cut, Copy, Paste, Duplicate, and Delete actors |
| Ctrl+Alt+E / K / P | Editor Preferences, Keyboard Shortcuts, Project Settings |
| Ctrl+Space | Content Drawer |
| F / F11 | Frame Selected / Immersive View |
| Q / W / E / R | Select / Translate / Rotate / Scale |
| Ctrl+L + mouse | Aim the atmospheric sun |
| RMB + WASD; Q/E; wheel | Fly, descend/ascend, adjust fly speed |
| Alt+left drag | Orbit the subject |
| Alt+2/3/4/5/6/7 | Wireframe, Unlit, Lit, Detail Lighting, Lighting Only, Light Complexity |
| F2; G; End; Alt+drag actor | Rename, game view, snap to floor, duplicate-drag: not claimed as matching Rust3D defaults |
| Play In Editor, gameplay debugging, Blueprint and plugin-specific chords | Out of scope for the animation editor |

## Sequencer

Hover the Sequencer panel to use timeline chords. These appear under **Edit → Keyboard Shortcuts**; filter by action or by shortcut text. A shortcut typed into a focused text field edits the field, not the timeline.

| Shortcut | Rust3D status |
|---|---|
| Space; Down; K | Toggle playback, start forward playback, pause |
| Up; Ctrl+Up | Go to the first or last frame |
| Left/Right; Shift+Left/Right | Step 1 or 10 frames |
| J/L | Reverse/forward shuttle, adjustable with repeated presses up to 4× |
| Comma/Period | Seek the previous/next key, cut, or animation/dialogue edge |
| S; Enter | Key the selected actor's transform; no multi-track key selection |
| Ctrl+Slash | Split the selected skeletal animation section at the playhead |
| Ctrl+Comma / Ctrl+Period | Trim the selected skeletal section from the left/right to the playhead, preserving playback phase |
| Alt+Brackets | Track-wide trim shortcuts not implemented |
| Ctrl+Left/Right, Ctrl+M | Selection-based nudge/move shortcuts not implemented |
| Brackets; End; I/O; Page Up/Down | Playback and selection range shortcuts not implemented |
| M; Ctrl+Shift+Comma/Period | Timeline marker shortcuts not implemented |
| Ctrl+Shift+T, Ctrl+A, Shift+S, Ctrl+T, Ctrl+R | No matching bindings yet for time display, add actor, auto-scroll, time entry, or restore |
| RMB drag, wheel with modifiers, Alt+Shift+RMB, Home, Minus/Equals | Matching timeline pan, zoom, and frame commands not implemented |
| V / Shift+V, Ctrl+G / Shift+G | Matching track hierarchy commands not implemented |
| Ctrl+F | Focus the Sequencer track search field |
| Alt+Left/Right; Ctrl+Brackets | Nested shot history and range-selection shortcuts not implemented |
| Middle click; Ctrl+Shift+V | Cursor key placement and timeline clipboard not implemented |
| 1–5; Shift+W/E/R | Interpolation presets and per-component keying are not bound to these keys |
