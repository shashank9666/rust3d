# VRM Posing Desktop reference for Rust3D

[VRM Posing Desktop](https://vpd.achioki.com/) is a behavior reference, not a source or asset dependency. The developer documents VRM 0.x/1.0, VRMA export, and [pose transitions and looping](https://www.youtube.com/watch?v=XbmiI_sqPlM). The Windows installation was located; hands-on A/B measurements are still pending.

| Benchmark | Rust3D starting point | First acceptance check |
| --- | --- | --- |
| Capture and recall poses | Project Pose Library stores supported body offsets and hand/foot IK, not complete arbitrary bone poses. | Capture, edit, and recapture at the same frame; keep one preset and its favorite flag. Reopen and apply. |
| Pose transitions and repeatable loops | Sequencer has clip overlaps and separate keyed pose layers. Pose Library Apply keys the current frame; it is not a transition editor. | Compare two poses with the same avatar, timings, and camera. Check entry/exit speed, hand arcs, and the last-to-first seam. Confirm scrubbing and movie sampling agree. |
| Limb contact and symmetry | Editable hand/foot IK targets, poles, and blends. | Use a turn with a planted foot and a reach with a fixed hand; check at normal speed and frame by frame. Benchmark mirrored poses on an asymmetric avatar before claiming parity. |
| Facial acting | Face, Mouth, gaze, and Blend Shapes are authored separately. | Keep eye aim and a blink editable while the body transitions. Verify no change to facial keys when applying a body preset. |
| VRMA interchange | Use the existing Rust3D VRMA import/retarget path. | Export a short reference VRMA from the installed app, import it on the same model first, then a differently proportioned model. Check orientation, duration, and visible motion after reopening. |

Start with one avatar, a fixed camera, 24 fps, and a 3–5 second stance-to-turn-to-stance sequence. Disable simulated physics for the baseline so playback is driven by authored motion. Measure planted-foot drift, inspect the loop seam, and compare viewport and offline samples before expanding to a full shot.
