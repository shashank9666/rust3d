# Animation and cameras

With Sequencer open, select an actor and press I in the viewport or click **Key Transform**. The first key creates the track. Enable **Auto Key** to record gizmo and Details transform edits at the playhead; with Auto Key off, edits to an already animated actor remain a preview until you key them.

Right-click an incoming skeletal animation clip and use **Transition from Previous** to set a cut or an overlap in frames. Changing the transition moves only the outgoing clip’s end. The clips retain their source trims, starting frames, and playback speeds. The overlap eases between the two poses; hard cuts between unrelated source poses can still snap.

**Sequencer → Face → Copy Expression Tracks From** copies supported expression channels to the selected character without replacing its existing channels. Target bindings come from VRM presets or recognized named morph targets in a rigged GLB.

**Sequencer → Pose → Plant Current Foot** holds the ankle position and orientation. **Release** blends the planted foot back into its body animation over the chosen number of frames (default: four). This is an authored contact, not automatic terrain detection or heel/toe roll.


## Sequencer

The timeline defaults to frames **0–239** at **24, 25, 30 or 60 fps**. Set a Transform key, change the actor at another frame, and set a second key. Use Linear, Hold, or Ease In/Out on a segment. **Curves** displays transform channels, which share their key times. Open **Window → Cinematics → Animation Editor** for the separate shot preview and timeline.

The transport's **Previous / Next Key or Section Edge** buttons navigate the same timeline edit points as the corresponding keyboard shortcuts, even with no actor selected. They include transform, lens, face, body and IK keys, camera cuts, and the start and end of skeletal and audio sections.

Use **Camera** at the playhead to create and bind a camera from the current view, or use the **Camera Cuts** track to bind an existing camera. Move cuts to change shot timing. Cuts are hard switches; **Lock** only changes how the main viewport previews them.

## Camera spline rail

Add at least two camera Transform keys in Sequencer (three or more for a curved move). With the camera selected, choose **Track > Convert Camera Track to Spline Rail**, or right-click an individual Transform key and choose **Spline Position** for its outgoing segment. The purple guide and knots appear on the selected camera in the free viewport when actor guides are enabled. Move a keyed camera position to adjust the path; frame spacing controls timing. Holds, rotation and lens controls stay separate. Preview and movie export use the same curve. For steady travel between knots, choose **Track > Use Constant-Speed Camera Rail**, or **Spline Position (Constant Speed)** for one outgoing segment. This mode advances by distance rather than the cubic parameter, leaves every knot on its authored frame, and does not change rotation, scale, lens timing, or Hold segments. Segments with different lengths per frame can still have different speeds. **Track > Retime Camera Rail by Distance** moves intermediate Transform keys to even out speed across each continuous move. It preserves each move’s first and last frame, holds and stationary spans. Cuts and lens keys stay put. Frame rounding can leave small speed differences; give very short moves more frames if needed. This rail does not have a separate progress track or a crane rig.

## Camera crane rig

Select a **Camera** or **Cine Camera**, open **Details → Camera Crane Rig**, and enable **Enable Camera Crane Rig**. The camera actor's placed Transform becomes the crane base. **Mast Height (m)** raises the pivot above the actor origin, **Boom Length (m)** sets the arm, and **Boom Yaw (deg)** / **Boom Pitch (deg)** place the camera head in base-local axes (yaw 0 extends toward base +Z; positive pitch raises the head). **Head Pan (deg)** and **Head Tilt (deg)** then offset the authored aim. **Look At** and tracked focus measure from the boom tip, and procedural shake applies after the crane view. With the rig disabled or removed the actor Transform remains the camera eye, so older projects and existing paths are unchanged. The rig moves the camera view; it does not create a physical crane prop or an articulated IK control rig.

On a Cine Camera, **Sequencer → Lens Keys** also keys **Crane Mast**, **Crane Boom Length**, **Crane Boom Yaw**, **Crane Boom Pitch**, **Crane Head Yaw** and **Crane Head Pitch**. Keyed channels interpolate linearly and override the corresponding static crane value; unkeyed static crane values are preserved, and an omitted static rig starts from the Camera Crane Rig defaults. Active camera, camera inset, Animation Editor preview, Shot Edit monitor and MP4/PNG export evaluate the same boom-tip view. This adds boom and head controls; it is not a separate 0–1 rail progress track.

**Modeling > Create** can place original Film Camera, Camera Dolly, Camera Crane and Straight Stairs meshes. The equipment meshes are staging props, not controls for camera movement. Use the spline rail to animate the camera itself.

## Per-camera look and camera shake

A selected **Camera** or **Cine Camera** has **Post Process Overrides** and **Camera Shake** in Details. Both are optional and saved with the actor; unchecked or cleared settings keep the project look and authored camera path.

- **Post Process Overrides:** check any field to override the project grade only while that camera is active: Contrast, Saturation, Vignette, Film Grain, Bloom Intensity, Bloom Threshold, Lens Flare Intensity and Lens Flare Threshold. Unchecked fields inherit the project value. A camera bloom override enables the default 16-tap bloom filter when project bloom is off. Viewport **Show > Post Processing** switches still apply last. The active camera, camera inset, Animation Editor preview, Shot Edit monitor and MP4/PNG export evaluate the same overrides at each frame.
- **Camera Shake:** enable to add deterministic handheld sway. **Sway Amplitude (m)** moves the eye in camera-local right/up/forward axes, **Rotation Sway (deg)** perturbs yaw and pitch, **Frequency (Hz)** scales the rate, and **Seed** selects a different motion. Shake is evaluated from authored time, so it is frame-rate independent and identical at 24, 25, 30 or 60 fps, and in subframe motion-blur samples. Focus tracking still resolves against the shaken view. Amplitude 0 with rotation 0 is a no-op. Shake layers after authored Transform keys and spline rails; it is not baked into keys and does not change USD export.
- **Keyed shake and post tracks:** on a selected Cine Camera, **Sequencer → Lens Keys** (also under **Animation Editor → Lens Keys**) adds, updates and deletes frame keys for **Shake Amplitude**, **Shake Rotation**, **Shake Frequency**, **Contrast**, **Saturation**, **Vignette**, **Film Grain**, **Bloom Intensity**, **Bloom Threshold**, **Lens Flare** and **Flare Threshold**. Values interpolate linearly between keys and hold before the first and after the last. A keyed channel overrides that channel's static camera value while leaving unkeyed static values and the seed untouched. Without a static shake block, keying shake starts from zero amplitude/rotation so the keyed channel is the only motion. Keyed post channels create or update the camera's post override; a keyed bloom intensity also enables the default bloom filter budget when needed. Tracks are saved with the actor, checked on project validation, listed on the Sequencer timeline, and sampled at the same frames in preview, camera cuts and movie export.

## Lens and focus

Cine Camera settings cover focal length, filmback, squeeze, aperture, and manual focus. Enable **Depth of Field**. In **Details → Focus Settings → Pick Focus in Viewport**, click a subject to set focus. The **Lens** row can key focal length, depth-of-field focus distance, and aperture independently. Look-at tracking aims the camera independently of focus. Under **Focus Settings**, enable Depth of Field and **Track Focus Target**, then select an actor. Adjust Focus Offset to follow a point such as the character's eye height. Preview and movie exports evaluate the same optical depth; the target can move without turning the camera. Manual distance and focus keys are the fallback for an unset, deleted, or behind-camera target. **Pick Focus in Viewport** switches back to manual focus on a successful pick. For a rack focus, turn off focus tracking and set a Focus Distance key on each subject at the desired start and end frames.

Use **Cine Camera > Details > Exposure > Override Viewport Exposure** to set a fixed exposure for that camera. In **Sequencer > Lens**, **Exposure (EV)** keys take priority and interpolate between frames, including at shutter subframes. Camera cuts switch to the incoming camera’s settings. Without an override or keys, existing cameras still inherit viewport exposure for preview and export. Each positive EV doubles scene-linear exposure before the tone curve.

## Rigs, dialogue, and procedural motion

1. Import and place a compatible rigged GLB or VRM. Use **Skeletal Animation** to pick an embedded clip, or add a clip section in Sequencer.
2. Move, trim and overlap clip sections for timing and blending. Keep world travel on the Transform track. For an in-place clip, leave hip travel off. Use authored foot plants at stance changes; retargeting does not add them automatically.
3. On a compatible VRM character, use **Pose** to key a left-hand target. The target works in model space and is limited by arm reach. Use **Mouth** to key vowel expressions, import timed mouth cues, or [generate editable mouth keys from a speech WAV](automatic-lip-sync.md) with the optional offline Rhubarb recognizer.
4. Use **Audio → Add or replace WAV** to place dialogue. MP4 mixes the audio when the export overlaps the section. On Windows, **Audio > Preview Dialogue Audio** plays it through the default audio device during normal-speed playback. **Audible Scrubbing** plays an 80 ms, edge-faded grain when a paused playhead moves. Pause, closing/hiding Sequencer, project switching and project/import/preferences dialogs stop the preview. Shuttle playback is silent. These session-only switches do not mute exported audio. Device/file errors appear in Audio and the status bar; no device volume is changed.
5. **Freeze Pose as Static Mesh** saves a separate GLB of the current pose. It does not export timeline animation.
6. The animation node editor connects time and math to actor transform offsets for procedural motion.

### Edit several body clips together

Open **Animation → Clips** on one actor and **Shift-click** rows to add or remove clips from the selection. Enter a signed frame offset and choose **Move Selected**, or choose **Delete Selected** to remove the selected strips without deleting source takes. A move keeps each strip's duration, source trim, and relative spacing. If any strip would move beyond the timeline or create an invalid overlap, the entire edit is refused.

One Undo or Redo restores the edit and the clip selection. A speed drag is one undo step, as are the single-clip trim, split, move, and delete commands. If the scene is too large for Rust3D's undo history, clip edits are refused rather than applied without a way back. The gestures are based on the [Sequencer section editing workflow](https://dev.epicgames.com/documentation/unreal-engine/sequencer-hotkeys-in-unreal-engine).

## Retargeting a humanoid clip

See [Animation interchange](animation-interchange.md) for glTF sidecars, VRM Animation, and current FBX limits.

Select a humanoid VRM or fully mapped humanoid GLB actor and use **Animation > Imported glTF / GLB / VRMA**. Map motion from a skinned source, not an unrigged model. Common mannequin-style names such as `thigh_l`, `calf_l`, `foot_l`, and `upperarm_r` work alongside canonical and Mixamo names. Explicit VRM binding metadata takes priority. Ambiguous names, IK targets and twist helpers are not matched as humanoid bones by guesswork. Extra spine segments and nonstandard helper chains do not get a full chain solve.

When the source has a clear A-pose and the VRM has a T-pose, the converter can align both arm segments before transferring animated rotations. This requires consecutive upper arm, forearm and hand joints and rotation keys on both segments. It never edits the original mesh or bind pose. Retarget recipes are evaluated on reopen, so review arm poses and existing foot anchors in older projects.

The shared pose evaluator applies VRM 1.0 aim, roll and rotation constraints after limb IK. This helps sleeves and twist bones follow the body. Cyclic dependencies and invalid bindings fall back to the base animation. For secondary hair and accessory motion, see [VRM Spring Bones](vrm-spring-bones.md). It is distinct from these constraints and is not cloth simulation.

## Foot plants

On a compatible VRM or humanoid GLB, use **Sequencer → Pose → Plant Current Foot** under Left or Right Foot Plant. Move the character with the Transform track, then add **Release** at toe-off. Filled markers plant; hollow markers release. A plant holds the ankle position in world space until release or a new plant, subject to the leg's reach. New plants on compatible rigs also hold ankle orientation. Set the release duration (1-120 timeline frames) next to **Release**. To change a saved fade, seek to its release marker, adjust the duration and click **Update Release**. Existing four-frame and instant-release keys retain their previous behavior until edited. A new plant interrupts the fade. Plant Current Foot itself does not detect the ground, lift the heel or compensate the hips. For a slope-aligned plant and a separate authored toe-off, see Plant on Landscape below. Rigs need a mapped, consecutive thigh → shin → ankle chain without nonuniform joint scaling.

### Extract root travel and heading

In **Animation → Clips**, choose **Bake Root Travel and Heading** on a character with one non-looping section and no existing Transform keys. Rust3D moves the mapped hip's translation and up-axis turn to editable actor keys and locks the sampled skeleton to its first hip position and heading. The tool respects source trim, speed, and phase. The imported clip is unchanged, and one Undo restores both the section and actor track.

Use an upright, uniformly scaled actor with a static hip parent and no separate skinned branches or unskinned geometry. Bake before adding time dilation, authored IK/FK, or spring simulation. This is a sampled cinematic bake: full turns unwrap across ±180°, integer-frame poses are preserved, and in-between transforms interpolate. Retime the two tracks together. Looping yaw, evaluating arbitrary root bones, and automatic gameplay extraction are not part of this tool.

### Keep a support foot planted across a clip blend

Create an overlap between two body clips, scrub into it while the support foot is on the ground, and choose **Pose > Left/Right Foot Plant > Hold Through Clip Blend**. Rust3D keys the evaluated foot at the playhead and starts a four-frame release as the outgoing clip ends. Both editable markers are a single Undo step. Use **Update Release** to tune the fade afterwards. The command refuses to overwrite existing contact keys or manual target/blend tracks on that foot.

Choose the support foot yourself and verify reach at the start and end. For a turn, plant only the foot that bears weight at this point. This does not detect stance, warp the character root, or retime the keys if you move the clips later. Compare the workflow with [Epic's foot-slide reference](https://dev.epicgames.com/documentation/unreal-engine/fix-foot-sliding-with-ik-retargeter-in-unreal-engine).

## Match an in-place walk to the path

Key a straight, level actor path. Use an in-place walk clip; for retargeted animation, leave **Include Hip Motion** off. In Sequencer, right-click the skeletal section and choose **Fit Walk to Path**. Rust3D measures the retargeted stride, then saves a stride and cadence adjustment for that section. Choose **Clear Walk Fit** to restore the original motion.

Refit after changing the path, clip trim, or timing. Split off turns and slopes rather than fitting them as part of the same walk. The fit does not sample terrain and does not replace authored foot-plant keys.

## Facial expression keys

Select a rigged VRM with expression presets or a rigged GLB with recognized named face morphs. Open **Sequencer → Face**. Add a zero key before the action, raise the expression at a later frame, then key zero again to return to neutral. Reopen Face at a marked frame to edit or delete a key.

- **Smooth expressions** is saved per actor. It eases in and out and preserves the range between each pair of keys, including between frames during movie export. It also respects the [VRM 1.0 blink override](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/expressions.md#procedural-override) on supported emotion presets. For example, a 60% smile with a blend override leaves 40% of the keyed blink. Face displays the authored weight, not the reduced result. Leave this option off for the original linear, independent channels.
- **Insert Blink** adds three editable keys to a supported Blink channel, closing faster than it opens. At 24 fps a blink inserted at frame 12 peaks at 14 and finishes at 18. It needs an open, unkeyed interval on all eyelid channels and room before the end of the sequence. One Undo removes all three keys.

These controls do not change the Mouth track or imported clip curves. Facial capture, material-only presets and automatic VRM gaze or mouth overrides are not supported here.

## Raw blend shapes

Select a rigged actor and open **Sequencer > Blend Shapes**. Rust3D lists morph targets imported from the model that are not already used by the canonical VRM/Mouth/Face channels (up to 128). Drag a value (0..1) to set a key at the playhead, then scrub to see the pose. **Reset at playhead** removes mouth, expression, raw blend-shape and face-bone keys at the current frame.

## Character motion tools

- [Motion Library](motion-library.md): search and retarget BVH, VRMA, and animated GLB motions at the playhead.
- [Pose & Expressions editor](vrm-pose-editor.md): key supported controls with sliders or a local rig-cue JSON file.
- [Eye Motion](eye-motion.md): enable timeline-timed blinks, manual gaze, and camera gaze on supported VRMs.

## Pose library

Open **Sequencer > Pose Library** on a selected rigged actor. **Capture Pose** saves the current body layers at the playhead (pelvis/head body pose, hand IK targets/poles/blends, foot contacts/poles/blends) as a named preset in the project. **Apply** keys that preset into the actor at the playhead. Use the star to mark favorites and **Delete** to remove a preset. Recapturing the same named preset updates it in place and keeps its favorite flag. The library is saved with the project and included in undo/redo. See the [VRM Posing Desktop comparison plan](vrm-posing-desktop-reference.md).

## Eye aim and jaw keys

Select a rigged character, open **Sequencer > Face**, and use **Eye yaw**, **Eye pitch** or **Jaw open**. These are independent offsets in degrees, added to the moving head and face after the body clips blend. They do not replace the clip, expression or Mouth tracks. Positive yaw looks to the character's right, positive pitch looks up, and jaw opening rotates downward.

- At the start of a glance, use **Add Key** at zero. Move forward several frames, then drag or type an angle to key it. At the return frame, **Zero** keys the neutral offset. **Delete** removes only the current channel's key. A single drag is one Undo.
- Each channel has a searchable timeline row. The offset starts at zero before its first key, eases between keys without overshooting and holds the final value. This easing is independent of the morph-only **Smooth expressions** switch.
- Controls appear only for eligible weighted joints under a mapped head. Eye aim requires both eyes; jaw opening requires a jaw. Use VRM humanoid bindings or unique, canonical GLB joint names (head, leftEye, rightEye, jaw). The rest pose must be upright, with a clear left/right axis from the eyes, upper arms or thighs. Matrix-only face joints, nonuniform bind scales and constrained target joints are unsupported.
- VRM 1.0 bone gaze respects the smaller inner/outer output limit and separate vertical limits. Expression-only gaze does not expose these eye controls. They are manual offsets, not per-eye convergence, automatic look-at, facial capture or lip sync.
### Smooth a character path without retiming clips

In the actor's **Animation** row, open **+ > Smooth Actor Motion**. Position and authored rotation ease through their existing transform keys without touching clip trims, overlaps, or the playhead. **Hold** keys stay as authored. To change a segment separately, choose **Smooth Motion** on that transform key. A hard cut or a source clip with a mismatched loop seam can still jump.

### Bake imported hip travel to editable keys

Retarget with **Include Hip Motion**, then right-click that section and choose **Bake Hip Motion to Transform**. The actor gets travel keys and the clip stops applying the same hip translation inside the skeleton. The path starts at the actor's placement and retains the last sampled position. Body rotations, trims, and clip speed are left alone. Complete named humanoid GLBs can be targets as well as humanoid VRMs.

Baking requires a single non-looping section, an empty Transform track, and no simulated physics on that actor. It bakes translation sampled at the sequence frame rate; it doesn't extract yaw, bake across overlapping sections, or automatically re-time the generated path when the clip moves. Undo restores the original clip and removes the generated keys together.

### Plant a foot on a slope

In **Pose > Left/Right Foot Plant**, choose **Plant on Landscape** at a stance frame. Rust3D samples a small patch below the ankle, aligns the sole and holds the toes, then saves an editable world-space contact. Use **Release** at toe-off. A contact fades out as the leg moves out of reach. This requires a nearby, visible Landscape and a mapped ankle/toe with usable sole weights; it does not automatically find stance frames or probe arbitrary imported meshes during playback.

**Landscape Foot Placement** in **Sequencer > Pose** is an optional per-character setting for near-ground feet. With a visible upright Landscape and a rig with mapped ankle/toe joints and usable sole weights, it aligns the near-ground sole to the sampled slope. It fades away for lifted swing feet and outside a small support patch. A foot with any authored plant, target, pole or IK blend keys is left entirely to those keys, including before and after a contact. The other foot can still follow the terrain. Preview and movie export use the same stateless placement at the sampled pose; toggling it is undoable. Old projects default to off.

When both near-ground feet are unkeyed, a mapped hips joint can lower slightly to keep the ankles within reach. The shift is bounded, changes the pose rather than the actor's Root/Transform, and turns off during swing or when either foot has explicit controls. This is not foot locking or automatic gait analysis. Placement does not collide with arbitrary props, follow animated Landscape transforms, or run while the actor is driven by rigid-body simulation. Use explicit plants and toe roll for timed contact.

For heel-first landing, seek to touchdown and choose **Key Heel Strike** in the same foot menu. It starts with the forefoot raised, holds an estimated heel pivot on the supporting plane, and eases the sole flat over the chosen frames. Start from a nearby visible Landscape or convert an existing **Plant on Landscape** key at that frame. **Update Heel Strike** edits the saved angle and settle duration without moving the anchor. After settling, the same key holds a flat stance and can feed a later **Key Toe Roll**. Match the incoming swing pose to the touchdown; this tool does not infer contacts or reshape the swing. It requires a mapped ankle and toe, a weighted mesh sole with a detectable heel, and a uniformly scaled actor. It does not solve shoe collisions or steps across multiple surfaces.

For toe-off, seek later than the grounded key and choose **Key Toe Roll** in the same foot menu. The angle and duration control a smooth heel lift around the mapped toe joint. Use **Release** after the roll to blend back to the clip. **Update Toe Roll** adjusts an existing roll at its key. A roll stores its own copy of the prior stance; update the roll if you reposition that stance. Neither tool detects contacts automatically or solves collisions with shoe geometry. A contact can still lose reach. For the slope-alignment workflow reference, see [Epic's Pose Warping documentation](https://dev.epicgames.com/documentation/unreal-engine/pose-warping-in-unreal-engine?lang=en-US).

Dialogue preview uses the same PCM range mapping as MP4 export. It caches imported WAVs for the current project and builds the remaining playback range on start or a discontinuous seek. This is not streaming audio; the existing PCM render-range bound still applies to long assembled edits. See [Audio lanes](audio-layers.md) for mixing imported PCM tracks and current limits. Non-Windows previews remain silent.
