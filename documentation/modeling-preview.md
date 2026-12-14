# Preview mesh edits and material drafts

In **Modeling**, select an imported or generated static mesh, choose an operation, and select **Preview**. The preview replaces only the selected actor's displayed mesh. **Accept** (Enter) creates a new mesh asset and assigns it to that actor; **Cancel** (Escape) discards the preview. Changing the target or leaving the mode also discards it. Undo and redo restore the actor's mesh assignment. An accepted mesh copy stays in the Content Browser after undo so redo can restore it. Neither preview nor acceptance writes over the source.

In the **Material Editor**, turn on **On Asset Slot** to see a material draft on the imported surface with the slot's own UVs. Turn it off to compare on the preview sphere. The choice only changes the preview. **Apply** updates the material for that asset in the scene; **Save** keeps the change when reopening the project.

These tools operate on whole static meshes and material parameters. They do not add vertex/edge selection, mesh-paint strokes, or a material graph compiler.

