# Rust3D Window workspace

Window searches listed panel names and groups. It reopens the main Outliner and Details independently, controls the Content Browser/Drawer and its existing snap positions, lays out one to four viewports, and opens native animation, lighting display settings, still-media import, scene validation, level selection and log tools. World Settings is a tab in Details. The Message Log filters session errors; Output Log keeps the whole recent status stream. Viewport toolbar and on-screen guides can be hidden independently; fullscreen is separate from immersive editor mode.

Load Layout offers native Default and Classic Four-View. Save Layout remembers split, panel visibility and placement; Remove Layout removes only the named entry. Import/Export uses versioned Rust3D JSON and will not overwrite an existing layout or export file. Earlier layouts remain valid. The active saved layout reopens with the project.

Unimplemented engine services are disabled. The UI does not emulate devices, open Unreal layout files, or claim separate editor instances for panels that currently have one docked instance.
