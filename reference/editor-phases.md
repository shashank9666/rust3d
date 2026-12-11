# Rust3D editor phases

Work one user-facing module at a time. A button is not complete until the result is visible in the editor, survives save/reopen when appropriate, and is covered by a regression. Keep unsupported choices unavailable and explain why. Do not start the next module just to add another menu item.

## 1. Selection and Transform

- Click actor, group or folder rows to select; click empty Outliner or viewport space to clear the selection without editing the scene.
- Transform gizmos use a predictable axis and respect snapping. Each colored scale grip resizes only its local axis; the center grip keeps proportions.
- Numeric scale values match the handles. Saved scenes and Sequencer transform keys retain independent axes. Legacy scenes retain their original uniform scale.
- Regression gate: row and background clicks; real X/Y/Z handles on a rotated mesh; uniform handle; Escape; save/reopen; retained animation keys. Do not claim negative/mirror scaling until it has its own workflow and checks.

## 2. Modeling

- Use a new scratch scene. Verify primitives, then each enabled mesh operation in the scene viewport and the Static Mesh Editor. Verify obvious results, valid geometry, unchanged source assets, and save/reopen.
- Make derived-copy and preview behavior clear. Operations unsupported for rigged meshes must not silently destroy rigs.
- Do not move on to Mesh Paint until each enabled tool works or is clearly disabled with a reason.

## 3. Mesh Paint

- First separate source-asset preview from instance tint so the user can see what changed and where.
- Then implement and verify a real localized brush, with radius/strength controls, undoable strokes, saved per-instance results, and no changes to the source asset or another instance. Until then, describe existing tint as tint, not vertex painting.
