# Native humanoid GLB to VRM retargeting

1. Import a skinned humanoid GLB that contains an animation, and a VRM avatar.
2. Place and select the VRM avatar (the source need not be placed).
3. Set the Sequencer playhead. Open the plus menu on the actor's Animation row, then choose Retarget from imported GLB.
4. Choose the source clip. Rust3D appends the clip to the target asset, inserts a non-looping section, and saves the recipe with the scene. In-place transfer is the default. Enable **Include Hip Motion** to also transfer a compatible hips-translation channel.

The source needs recognizable humanoid joint names (including supported Mixamo-style aliases) and a compatible forward orientation. The conversion uses mapped rotations and preserves the target's rest proportions. Optional hip motion transfers displacement relative to the target hips' rest location and compensates uniform parent scales. It is not actor/world root motion, foot locking, or automatic stride fitting. Animation-only GLBs without a skinned mesh, unsupported or ambiguous joints, and FBX animation are not supported. It does not solve feet or hands to contact points or offer Unreal's editable chain/pose retargeter.

Workflow reference: [Epic IK Rig Animation Retargeting](https://dev.epicgames.com/documentation/en-us/unreal-engine/ik-rig-animation-retargeting-in-unreal-engine).

## Trim the source clip

Right-click a Sequencer animation section to set its source in/out times, or set them from the frame under the playhead. These controls change which part of the source plays, without moving either end of the timeline section. Looping repeats only the source window; without looping, the last source pose holds until the section ends. Older scenes default to the full clip.

## Decoded MP4 regression

The Windows integration test renders two matching shots from a reopened synthetic VRM scene: in-place and hip-motion retargeting. It decodes both MP4s, checks the frame count, and checks that the subject is farther right at the same frame with hip motion enabled. Use the `RUST3D_RETARGET_PROOF_DIR` environment variable with a new directory to retain the comparison clips and scene. No external character assets are needed.

A section can also be right-clicked and **Split at Playhead**. Both pieces retain
their source trim and playback speed, and the second continues from the same
source phase, including when looping or holding the final pose. Splitting inside
an existing blend is disabled; split outside the overlap to preserve the blend.

Undo and Redo in the Edit menu (Ctrl+Z / Ctrl+Y by default) now cover animation
section edits without moving the playhead or unlocking the camera cuts.
Undoing a retargeted section removes its timeline instance, not the generated
clip from the asset; the clip remains available to place again.
