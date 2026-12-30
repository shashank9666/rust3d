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
3. Select a state in **Edit state**, then use **Add transition**. Set a destination, an **After** time measured from entry, and a **Fade** duration. Add more destinations when needed. A state with no outgoing transitions stays put. Make a cycle by linking states back together.
4. Scrub the playhead. The inspector shows the active state or fade percentage; the same pose path drives preview and movie rendering. Save the project to retain the machine.

During a fade the destination starts at its own clip time zero and the outgoing clip continues playing. The fade cannot run past the destination's next transition. Removing a state removes incoming links to it. Existing Sequencer clip sections override the whole machine, including gaps. Like the Blend node, this does not bake travel or replace authored IK/facial tracks.

This machine is timeline-driven, not a gameplay state graph. It supports one outgoing transition per destination, repeatable loops, and out-of-order seeking. Event conditions, arbitrary Blueprint signals, concurrent states, phase synchronization, and inertialization are not included. The design uses Epic's [State Machines reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/state-machines-in-unreal-engine) as a workflow reference, not a parity claim.


### Gate a transition with a keyed parameter

On a state with an outgoing edge, choose **Parameter at least** or **Parameter below**, select the **Transition input**, then enter a **Threshold**. **After** remains the minimum residence time. A transition becomes eligible at that time if its condition is true, otherwise at the next key that satisfies it. The earliest eligible transition wins. For simultaneous transitions, use **Up** and **Down** to set priority: the higher row wins. A later **Timer only** transition can serve as a fallback.

Open **Transition Inputs**. **Default** is the input used by older projects. Use **Add input** and name a separate track, such as Speed or Gesture Cue. Select the input, move the Sequencer playhead, and use **Key value at playhead** or **Key 0 / Key 1**; **Remove key here** affects only that input at the current frame. Each input starts at 0 and holds its last value between keys. Rust3D supports Default plus seven named inputs, each with up to 256 keys. Renaming an input preserves its transition bindings. Reassign those transitions before removing the input.

For idle → moving → idle, use opposite Speed threshold comparisons and key 0 → 1 → 0. A separate outgoing transition can listen to Gesture Cue without responding to Speed. To combine inputs on a single transition, set its first condition, then choose **Add condition** (up to four total). **All conditions (AND)** waits until every condition is true at the same time; for example, Speed is at least 2 and Gesture Cue is at least 1. **Any condition (OR)** allows the first passing condition. All conditions still respect **After**. If several inputs key on the same frame, the rule uses their new values together. **Timer only** clears the conditions; use Undo if you need them back.

Keying, deleting, and changing a threshold are undoable graph edits. The runtime reads saved keys rather than keeping previous playback state, so scrubbing directly into a fade still gives the correct pose. See [Epic's Transition Rules](https://dev.epicgames.com/documentation/en-us/unreal-engine/transition-rules-in-unreal-engine) for the conceptual comparison.
