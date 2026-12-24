# Blueprint animation: 1D Clip Blend

Open **Window → Animation Blueprint**. Rust3D opens **Scene Blueprints**. Its signal nodes can drive an actor transform or, with **1D Clip Blend**, blend the pose of a rigged actor.

1. Import or retarget two playable animations to the same character. Use aligned, in-place clips for predictable locomotion; use actor Transform keys for travel.
2. Add a **1D Clip Blend** node. In its details, select the rigged actor and the clips at weight **0** and **1**.
3. Connect a **Number** node to **Weight** to compare the clips. Try 0, 0.5, and 1; the preview clamps values outside that range.
4. Replace Number with **Action Progress** for a timed eased transition. Scrub the Sequencer to inspect either side or the midpoint, then save the project.

The graph samples both looping clips at sequence time and blends their skeletal poses, including embedded morph weights. The usual editable body poses, hand/foot IK, facial tracks and spring replay still layer on top. A connected blend replaces the actor’s base clip without baking any keys. An actor with authored Sequencer clip sections uses those sections instead, even during their gaps. An unwired or invalid blend leaves the original animation unchanged.

This node is a two-endpoint 1D pose blend rather than a general blend tree. Clip phases are not synchronized automatically; choose phase-matched loops when blending gait. It does not extract travel, provide inertialization or events, or implement 2D Blend Spaces or Motion Matching. Use [Unreal Engine’s Blend Space reference](https://dev.epicgames.com/documentation/unreal-engine/blend-spaces-in-unreal-engine) for the workflow this takes inspiration from, not as a Rust3D feature list.


## Timed Animation State Machine

Use **Window → Animation Blueprint → + Node → Animation State Machine** to sequence named clips without laying out Transform keys. Bind a rigged actor. Its actor can have one Blueprint pose output, either this machine or a 1D Clip Blend.

1. **Add state** and give each state a distinct name, for example Gesture and Settle. Assign a clip and choose whether it repeats or holds its final pose.
2. Set the **Entry state**. Frame 0 starts that state at the beginning of its clip.
3. Select a state in **Edit state**. Set its next state, the time **After** its own entry at which to transition, and a **Fade** duration. **Stay in this state** has no outgoing edge. Make a cycle by linking two or more states back together.
4. Scrub the playhead. The inspector shows the active state or fade percentage; the same pose path drives preview and movie rendering. Save the project to retain the machine.

During a fade the destination starts at its own clip time zero and the outgoing clip continues playing. The fade cannot run past the destination's next transition. Removing a state removes incoming links to it. Existing Sequencer clip sections override the whole machine, including gaps. Like the Blend node, this does not bake travel or replace authored IK/facial tracks.

This machine is timed, not a gameplay state graph: each state has one outgoing edge based on time in state. It supports repeatable loops and out-of-order seeking. Parameter or event conditions, concurrent states, phase synchronization, and inertialization are not included. The design uses Epic's [State Machines reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/state-machines-in-unreal-engine) as a workflow reference, not a parity claim.
