# Bake a hand contact to a prop

In Sequencer, open the character's **Left Hand IK** or **Right Hand IK** controls. At the contact start playhead, expand **Bake Hand Follow** and choose a visible mesh prop. Set the last contact frame and the release duration, then select **Bake Prop Contact**.

Rust3D captures the current wrist relative to the prop, so switching at the current pose does not first snap the wrist to the prop's origin. It samples the prop's authored position, rotation and scale into editable hand IK targets. At release it fades back to the original animation. The original clip, prop track and other hand are untouched; one Undo removes the bake. Save and reopen as usual.

This is a baked position-only contact, not live parenting or a wrist orientation constraint. Stage the hand and prop where they should first touch before baking. The selected hand must not already have IK target, pole or blend keys. Time dilation, physics and live socket links on the participants are not supported. Contact plus release must fit within 240 frames and end inside the sequence. A contact that cannot reach within 1 cm at a sampled contact frame is refused without writing keys. Fast rotation between frames can need manual correction; if you change the prop animation after baking, undo or clear the old hand track and rebake.

[Unreal Control Rig space switching reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/reparent-control-rig-controls-in-realtime-in-unreal-engine).
