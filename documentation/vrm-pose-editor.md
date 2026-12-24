# Pose & Expressions editor

Select a rigged VRM or humanoid GLB and click **Rig & Face** in the top toolbar. You can also open **Sequencer → Pose Editor**. Leave the window open while scrubbing. Supported channels appear for the selected character. Drag a slider or type its value to key the current frame. Body offsets and eye/jaw angles layer over imported clips; expressions and raw blend shapes use their own tracks. Existing interpolation applies between keys; enable **Smooth expressions** for eased face weights. The Hand IK menus expose the existing target, pole and blend controls (not finger curls).

## Programmatic keys

Generate a local JSON file and choose **Import Pose Keys (JSON)** in the panel while the target actor is selected. It uses the same validated edit path as sliders. This is file-based, not a live network interface. The entire import is one undo step; an invalid frame, unsupported control or invalid value rejects the entire file. Files may contain up to 2048 keys and 1 MiB. Frames are zero-based.

```json
{
  "version": 1,
  "keys": [
    {"frame": 0, "value": {"channel": "body", "joint": "Head", "value": [0, 0, 0]}},
    {"frame": 12, "value": {"channel": "body", "joint": "Head", "value": [0, 15, -3]}},
    {"frame": 0, "value": {"channel": "expression", "shape": "Happy", "value": 0}},
    {"frame": 18, "value": {"channel": "expression", "shape": "Happy", "value": 0.7}}
  ]
}
```

- `body`: `Head` (X/Y/Z degrees) or `Pelvis` (X/Y/Z model units).
- `expression`: `Happy`, `Angry`, `Sad`, `Relaxed`, `Surprised`, `Blink`, `BlinkLeft`, or `BlinkRight`, at weights 0 to 1.
- `eye_jaw`: `EyeYaw`, `EyePitch` or `JawOpen`, in the rig's allowed degree range.
- `blend_shape`: exact, unique name of an extra imported raw shape, at weights 0 to 1.
- An explicit inner `"value": null` removes that key; use zero to key a neutral offset.

The Body & Finger Rig section supplies additive FK rotations for mapped humanoid joints, including limbs, feet and fingers. It is not a weight painting or skeleton creation tool: unmapped/helper bones, arbitrary constraints, mirror editing, and finger presets are not exposed here. Active IK still takes precedence over FK on its chain.
