# Blueprint animation: 1D Clip Blend

Open **Window → Animation Blueprint**. Rust3D opens **Scene Blueprints**. Its signal nodes can drive an actor transform or, with **1D Clip Blend**, blend the pose of a rigged actor.

1. Import or retarget two playable animations to the same character. Use aligned, in-place clips for predictable locomotion; use actor Transform keys for travel.
2. Add a **1D Clip Blend** node. In its details, select the rigged actor and the clips at weight **0** and **1**.
3. Connect a **Number** node to **Weight** to compare the clips. Try 0, 0.5, and 1; the preview clamps values outside that range.
4. Replace Number with **Action Progress** for a timed eased transition. Scrub the Sequencer to inspect either side or the midpoint, then save the project.

The graph samples both looping clips at sequence time and blends their skeletal poses, including embedded morph weights. The usual editable body poses, hand/foot IK, facial tracks and spring replay still layer on top. A connected blend replaces the actor’s base clip without baking any keys. An actor with authored Sequencer clip sections uses those sections instead, even during their gaps. An unwired or invalid blend leaves the original animation unchanged.

This is a two-endpoint 1D pose blend rather than a state machine or a general blend tree. Clip phases are not synchronized automatically; choose phase-matched loops when blending gait. It does not extract travel, provide inertialization or events, or implement 2D Blend Spaces or Motion Matching. Use [Unreal Engine’s Blend Space reference](https://dev.epicgames.com/documentation/unreal-engine/blend-spaces-in-unreal-engine) for the workflow this takes inspiration from, not as a Rust3D feature list.
