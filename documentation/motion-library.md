
# Motion Library

Switch to **Animation Mode → Motion Library** to browse **Installed Packs** or **Project Takes** directly in the resizable sidebar. Select a humanoid VRM or supported rigged GLB to insert a motion at the playhead. Opening a multi-take pack switches to its individual takes, ready to select. In the same sidebar, **Bones**, **Expressions**, **Eyes & Gaze**, **Hands**, and **Pose Library** edit the selected avatar. Edits use the main viewport and existing sequence; there is no second timeline to sync.

Use **Sequence Clips** in Animation Mode to select, move the start or end, change speed or looping, split or trim at the playhead, or delete a body clip. These actions do not change Camera Cuts and are undoable. If a take loaded but could not be inserted at the current frame, clear the conflict or choose another frame and use **Add loaded clip at playhead**.

The **+** on a Sequencer **Animation** track is also available:
- **Project Motion Library** searches previously imported motions and shows each take and its duration.
- **Local Motion Library** scans `Downloads/Rust3D Motion Library` and the existing Mixamo shelf. Set `RUST3D_MOTION_LIBRARY` to a different folder. Sort packs into subfolders and click **Refresh** after adding clips.
- Import `.bvh`, `.vrma`, or animated humanoid `.glb` through the normal Import dialog or by dropping the file. A single-take shelf file goes straight to the playhead; a multi-take GLB is imported first, then you choose its take in Project Motion Library.
- The source is copied into the project. You can reuse it on other actors, trim it, and use the existing timeline blends without the original library folder. Use Play or scrub the timeline to preview the result.

**Include Hip Motion** transfers BVH pelvis translation relative to its first frame and scales it to the target. Off keeps the actor in place. The importer supports common Y-up humanoid BVH naming (including 100STYLE/XSens names), and preserves the source frame time and rotation channel order. It does not infer the skeleton of an arbitrary BVH, add foot locks, or turn on collision. Native animated FBX is not part of this workflow; convert a rigged animation to GLB first.

## Original motion sources

- [Quaternius Universal Animation Library 1](https://quaternius.com/packs/universalanimationlibrary.html) and [2](https://quaternius.com/packs/universalanimationlibrary2.html): CC0. The free second pack includes a subset of its full catalog.
- [100STYLE](https://www.ianxmason.com/100style/) by Ian Mason, Sebastian Starke, and Taku Komura: CC BY 4.0. Keep attribution and note edits to any redistributed clips. The author's frame-cut list identifies T-pose and setup frames worth trimming.
- [ACCAD Open Motion Project](https://accad.osu.edu/research/motion-lab/mocap-system-and-data), The Ohio State University: CC BY 3.0, with attribution. Check download formats for each collection.

These are upstream assets, not a mirror of KinemIQ. No third-party dataset is bundled.

For an in-place walk without travel keys, select its strip in **Animation Mode > Sequence Clips** and click **Walk Forward**. It measures the target avatar’s gait and adds two editable Transform keys in its facing direction. It does not overwrite existing Transform keys; for an existing straight, level path, use **Fit Walk to Path** instead. For a take with original travel, enable **Include Hip Motion** before adding it, or bake its travel to the Transform track. These tools do not infer turns, terrain, or obstacles.

If you already added rotation-only BVH or GLB motion and there are no actor Transform keys yet, **Sequence Clips > Recover Source Travel** reuses the local source takes without importing them again. Supported strips contribute their original horizontal travel; overlapping strips blend it. Moving loops carry their trimmed cycle distance forward instead of jumping back at each wrap. This keeps backward and side movement and leaves the original body clips intact. To avoid doubling the movement, use strips retargeted without hip translation. Genuinely in-place loops still need **Walk Forward** or **Fit Walk to Path**.

## Compare a retarget before applying it

In **Animation → Motion Library → Project Takes**, expand **Compare retargeted pose**, choose an imported body-motion source/take, and scrub **Take time**. The front and side views compare the original animated humanoid skeleton against the result of the same native conversion used when adding the take. A diagnostic reports transferred animated bindings and lists source bindings not represented in the result. If conversion fails (for example, hip travel is enabled but absent), the panel shows the converter's error without adding anything.

The comparison does not install a clip, add keys, or move the playhead. Each skeleton is fit to its panel, so use it to judge poses and mapping, not absolute scale or foot drift. It does not show mesh skin, facial morphs, or world contact constraints. [Epic IK Retargeter reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/ik-rig-animation-retargeting-in-unreal-engine).
