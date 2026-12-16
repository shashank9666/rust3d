# Preview mesh edits and material drafts

In **Modeling**, select an imported or generated static mesh, choose an operation, and select **Preview**. The preview replaces only the selected actor's displayed mesh. **Accept** (Enter) creates a new mesh asset and assigns it to that actor; **Cancel** (Escape) discards the preview. Changing the target or leaving the mode also discards it. Undo and redo restore the actor's mesh assignment. An accepted mesh copy stays in the Content Browser after undo so redo can restore it. Neither preview nor acceptance writes over the source.

In the **Material Editor**, turn on **On Asset Slot** to see a material draft on the imported surface with the slot's own UVs. Turn it off to compare on the preview sphere. The choice only changes the preview. **Apply** updates the material for that asset in the scene; **Save** keeps the change when reopening the project.

To inspect mesh components, select an editable static mesh actor and choose **Vertex**, **Edge**, or **Face** in the Modeling panel. Click the mesh to highlight one component. Face selection follows the imported triangles, not reconstructed n-gons. Switch back to **Object** for the transform gizmo. Selection does not modify the asset or mark the project dirty.

Existing modeling operations still act on the whole mesh; the component picker does not yet edit individual vertices, extrude faces, or inset polygons.
