# Preview mesh edits and material drafts

In **Modeling**, select an imported or generated static mesh, choose an operation, and select **Preview**. The preview replaces only the selected actor's displayed mesh. **Accept** (Enter) creates a new mesh asset and assigns it to that actor; **Cancel** (Escape) discards the preview. Changing the target or leaving the mode also discards it. Undo and redo restore the actor's mesh assignment. An accepted mesh copy stays in the Content Browser after undo so redo can restore it. Neither preview nor acceptance writes over the source.

In the **Material Editor**, turn on **On Asset Slot** to see a material draft on the imported surface with the slot's own UVs. Turn it off to compare on the preview sphere. The choice only changes the preview. **Apply** updates the material for that asset in the scene; **Save** keeps the change when reopening the project.

To inspect mesh components, select an editable static mesh actor and choose **Vertex**, **Edge**, or **Face** in the Modeling panel. Click the mesh to highlight one component. Face selection follows the imported triangles, not reconstructed n-gons. Switch back to **Object** for the transform gizmo. Selection does not modify the asset or mark the project dirty.

## Extrude a planar face region

1. Select a static mesh actor in **Modeling**, switch the component picker to **Face**, and click a triangle on the surface you want to move.
2. Choose **Extrude Face Region…**. Rust3D includes the connected coplanar triangles and builds walls around that region, not along the hidden triangulation edges. The preview reports the number of faces and boundary edges.
3. Set **Distance along face normal** in local meters. A positive distance extends the face; a negative distance recesses it. **Accept** generates a new mesh copy, or **Cancel** leaves the mesh and project unchanged. Invalid distances leave the last valid preview visible but block acceptance.

The moved cap keeps its source material assignments and all imported corner UV streams. New walls inherit the corresponding face material and get a continuous perimeter UV strip, one UV unit per local meter. An isolated flat sheet gets a base cap as well. Coincident vertices are connected by exact positions, even when UVs or material slots differ; almost-coincident geometry is not welded. A junction with more than two faces, conflicting winding, or a region with a mix of open and attached edges is rejected.

This is a planar, static-mesh tool. It does not resolve collisions with other faces, retain original quads or n-gons, run a solid Boolean, or provide Blender-style modal transform snapping. **Vertex** and **Edge** remain inspection picks. Explicit multi-face selection, arbitrary nonplanar extrusion, inset, bevel, knife, loop cuts, UV island editing, and a non-destructive modifier stack are not implemented here.

Behavior references: [Blender's Extrude Faces](https://docs.blender.org/manual/en/5.0/modeling/meshes/editing/face/extrude_faces.html) and [BMesh topology](https://developer.blender.org/docs/features/objects/mesh/bmesh/). Rust3D reconstructs only the local adjacency needed for this operation from its triangle stream.
