# Landscape sculpt edit layers

Open **Landscape → Sculpt → Sculpt Edit Layers**. Name and add a layer,
then sculpt normally. Add another named layer for a second set of edits.
Each layer stores independent, sparse height offsets on the same grid.

- Toggle a layer's checkbox to hide its contribution without removing it.
- Choose a layer's weight from 0%, 25%, 50%, 75%, or 100%, or rename it from
  the same menu. A layer must be visible and at 100% to sculpt into it.
- Select **Base Surface** to edit the original terrain offsets. Existing
  terrain maps to Base Surface when a project has no named layers.
- Erase on a named layer removes that layer's height contribution only.
  Visibility, Copy and Mirror require Base Surface. Paint and target
  weight maps remain independent of the sculpt stack.
- The heightmap exporter writes the visible, composed terrain. The project
  save retains layers, including hidden samples. In Manage, resetting Base
  Surface keeps the named sculpt layers.
- Undo and Redo work for layer changes and sculpt strokes. Existing scene
  size and editable grid limits still apply.

This is an additive height-only layer stack. It does not add layered
material painting, layered holes, spline layers or component streaming.
