# Shared skeletons and sockets

## Attach a prop to a hand

1. Import a skinned GLB or VRM and place the character and prop in the level. Add an animation clip to the character.
2. Select the character and open **Sequencer → Transform Curve Editor → Skeleton, sockets and virtual bones**. The skeleton controls also work before the first actor transform key.
3. Name the skeleton and click **Create shared skeleton**. The hip motion setting controls future clip retargeting on compatible meshes. Existing clips retain their original settings.
4. Choose **New socket**. Type a name such as **Grip** and choose the hand under **Parent joint** or inspect it in **Skeleton tree** and click **Use as socket parent**. A blank search shows all skin joints. The tree skips non-skin helper nodes.
5. Adjust local offset and rotation in degrees. The viewport shows the socket origin and three axes. The world position readout follows the playhead. Click **Save socket**.
6. Under **Attach to socket**, choose the prop. Set an inclusive In and Out range or select **Full range**. A single frame places one key. **Bake attachment** samples the solved character at each integer frame and writes ordinary linear transform keys. Save the project to keep the edits.

The bake preserves the prop's sampled scale. Existing keys inside the range block the operation unless **Replace existing keys in range** is checked. Keys outside the interval remain in place. Interpolation into and out of the interval can change. A failed bake leaves the target unchanged. The prop needs another bake after changing the socket, source clip or character movement.

## Follow a socket live

Under **Attach to socket**, choose an imported static mesh prop without physics, then click **Follow socket live**. The prop snaps to the socket, follows the evaluated character during viewport playback and movie rendering, and keeps its own scale and existing Transform keys. Changes to the saved socket offset and character animation take effect without baking. This binding spans the scene; for an attachment over only part of a shot, use a ranged bake instead.

Click **Detach live prop** to return to the authored Transform. The link saves with the scene and attaches or detaches as one undoable edit. The linked prop is made Movable so static lighting does not freeze its placement; detaching does not change Mobility back. Detach before renaming or removing an in-use socket. Deleting the prop or driver removes the link automatically.

Live links are one-way from a rig to a prop. Nested links, simulated props, live hand-to-hand IK, camera-driven head/eye sockets, joint editing, and USD attachment export are not part of this workflow. Use a bake for an editable range or external exporter. The workflow is informed by [Epic's Skeletal Mesh Sockets guide](https://dev.epicgames.com/documentation/unreal-engine/skeletal-mesh-sockets-in-unreal-engine).

## Aim a virtual bone

Choose a second joint under **Virtual bone target**. The new frame starts at the parent and points positive X toward the second joint. Apply socket rotation after this alignment. The virtual frame has no independent twist control. Avoid coincident endpoints and an abrupt reversal through negative X.

For a handoff, choose a second character as the target and check **Target left hand IK**. The editor converts the socket's world position into that character's local coordinates. The existing two-bone solver handles reach. This writes left-hand positions only. Keep the two characters separate.

## Inspect and label joints

Expand **Skeleton tree**, search source names or saved aliases, and select a skin joint. The inspector reports its source node number, parent, local rest position, and evaluated world position at the current frame. A yellow ring marks the joint in the regular viewport.

With a shared profile, enter a short name and click **Save alias**. **Clear alias** restores the source label. Aliases are undoable, search-friendly, and shared across compatible meshes in the level. They survive project save/reopen and profile JSON export/import. They change only authoring labels, never hierarchy parents, skin weights, retargeting, animation, or saved socket joint IDs. Joint reparenting and bone LOD authoring are not supplied by this inspector.

## Author a far deformation LOD

In a shared profile, select a secondary joint in **Skeleton tree** and click **Mark branch for far LOD**. This marks that joint and all its skin descendants, including through non-skin helpers. Choose a distance in **Far deformation LOD** and click **Save far LOD**. **Clear marked joints** followed by **Save far LOD** restores full detail at all distances. Invalid selections, including root branches or joints used by saved sockets, do not change the profile.

At the threshold or farther, perspective viewport and movie skinning use the retained ancestor's motion for the selected branches. Rest appearance is preserved. The saved skin, animation and rig stay intact, so joint inspection, contact solving and attachment evaluation still have their original controls. Inspect the result both near and far before using it in a shot. This is one discrete deformation tier (up to 32 selected joints), not topology editing, automatic bone selection, mesh simplification, a reduced GPU buffer or a guarantee of better frame times. Orthographic views and the isolated animation workspace always show full-detail deformation. Rig overlays still show the full skeleton. The workflow is informed by [Epic's Skeletal Mesh LODs guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/skeletal-mesh-lods-in-unreal-engine).

## Share a profile

Compatible meshes in the same level use the same profile automatically. They must have identical node order, parents, rest matrices, skin joint indices and humanoid bindings. Material differences are allowed. The mesh keeps its own skin weights and animation data.

**Export skeleton** saves a standalone JSON asset. Choose an unused filename. **Import skeleton** is available on a compatible character without a profile. A mismatched profile is rejected. Imported data is stored with the level, so moving the JSON file later does not break the project. File edits do not automatically propagate to other projects.

## Checks

Run from the source directory with the Rust toolchain installed.

```powershell
cargo test --locked skeleton::tests::animated_attachment_roundtrip
cargo test --locked socket_editor_roundtrip -- --ignored
cargo test --locked bone_lod -- --include-ignored
```

The last two commands include tests that require a graphics adapter. The optional character test reads a local VRM selected by the user. It does not package that model.

```powershell
$env:RUST3D_CHARACTER = Read-Host "Absolute path of a VRM with a right hand and a supported left arm"
cargo test --locked character_attachment_roundtrip -- --ignored
```
