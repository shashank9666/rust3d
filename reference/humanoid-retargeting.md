# Native humanoid GLB to VRM retargeting

1. Import a skinned humanoid GLB that contains an animation, and a VRM avatar.
2. Place and select the VRM avatar (the source need not be placed).
3. Set the Sequencer playhead. Open the plus menu on the actor's Animation row, then choose Retarget from imported GLB.
4. Choose the source clip. Rust3D appends the rotation-only clip to the target asset, inserts a non-looping section, and saves the recipe with the scene.

The source needs recognizable humanoid joint names (including supported Mixamo-style aliases) and a compatible forward orientation. The conversion preserves the VRM rest position and scale, transferring only mapped rotations. It ignores root motion, animation-only GLB files lacking a skinned mesh, unsupported or ambiguous joints, and FBX animation. It does not solve feet or hands to contact points or offer Unreal's editable chain/pose retargeter.

Workflow reference: [Epic IK Rig Animation Retargeting](https://dev.epicgames.com/documentation/en-us/unreal-engine/ik-rig-animation-retargeting-in-unreal-engine).
