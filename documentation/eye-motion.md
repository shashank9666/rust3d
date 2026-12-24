# Eye Motion

Select a rigged avatar, then open **Sequencer → Eye**.

- **Manual gaze keys** set yaw and pitch offsets in degrees. Drag a slider to create a key at the playhead. Use **Zero** or **Delete** to reset the current key. Positive values look right/up from the character’s perspective.
- **Look at Camera** uses the current viewport camera or the resolved camera cut in movie rendering. **Camera Strength** blends from the manual gaze at 0 to camera gaze at 1, within the model’s supported bone ranges. The look contribution falls away for cameras behind the head.
- **Auto Blink** repeats on sequence time, with editable interval, closing, hold and opening times. The first blink starts after one interval, and the same frame reproduces the same eyelid weight when scrubbed or rendered. Authored eyelid keys are not replaced.

Settings are saved per actor. In an editable project manifest the optional **eye_motion** object accepts numeric interval, close, hold, open and strength fields and Boolean blink and camera fields. Manual keys are still in **face_bone_keys**. Blink requires a combined blink morph or two side-specific blink morphs; gaze currently requires mapped bone-driven eyes, not expression-only look-at. Neither feature requires a body clip.
