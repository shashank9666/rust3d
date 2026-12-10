# Main editor UI acceptance target

Target: the UE 5.8.4 ReferenceLevel screenshot supplied with the request to use a stronger model. Scope is the animation workspace, not a clone of Epic branding, default landscape, third-party integrations, gameplay toolbars, or the excluded renderer features. Keep original icons and assets.

## Compare the window, not the scene

Use the same physical Windows display, scaling, window maximization, a stable fixture, a closed Content Drawer, and no selected actor when comparing the default workspace. Ignore the OS taskbar and the reference scene's geometry and lighting when judging editor UI. Then compare the same controls in use, not just the default screenshot.

| Region | Observed reference | Acceptance check |
| --- | --- | --- |
| Top chrome | Compact menu and level tab above a separate action strip, project name at the right | Menu, project and level controls occupy distinct rows; relevant controls are accessible without extra window chrome |
| Viewport | Left ~72% of the work area; slim toolbar with transform/snapping at left and view mode at right | View mode, camera navigation and tested snapping controls stay available at supported sizes |
| Outliner | Right ~28%; titled tab, search, labeled columns, row selection and count | Search, selection and visibility are functional; count and panel size respond to scene and window changes |
| Details | Lower-right split with a quiet empty-state hint | Selecting a scene actor opens its properties in place; selecting none restores the hint |
| Status | Persistent bottom row, Content Drawer on left and save status toward right | Drawer opens as an overlay, docking resizes the viewport, save state reflects actual project changes |

## Behavior that should not regress

- New Project can be dragged by its title; Create stays reachable in the supported minimum window.
- Drop/import an OBJ, FBX, GLB, or VRM fixture, place it, select it, edit its transform, save, and reopen.
- Switch Lit/Unlit and confirm the viewport actually rerenders. Moving the mouse over static controls should not trigger a new 3D render.
- Open the Content Drawer, dismiss by outside click, open again, and dock the browser.
- Set two Transform keys in Sequencer, scrub between them, and verify the saved sequence after reopening.

Exact parity additionally needs screenshot checks on Windows at the same viewport and scaling. Features not implemented in Rust Engine 5 must not appear to be functional substitutes.

## Default outdoor scene

The follow-up screenshot requests the outdoor scene itself as a starter, not merely workspace chrome. New projects should select Landscape by default, while retaining Blank. Use the later “first achieve this” screenshot as the primary startup view: an elevated perspective with checker-textured tan hills across almost the full viewport, cool diagonal shadows, and only a narrow strip of sky. Keep the tiled stage from the earlier ground-level reference available as an actor but out of the default shot. Terrain and sky must respond to camera motion rather than being a rendered screenshot.

The outdoor workspace gives the Outliner more of the right column, preserving the Details tab below and the closed-by-default Drawer/Sequencer. The split must remain adjustable. The target does not require adding the reference's gameplay, streaming, plugin or service entries.
