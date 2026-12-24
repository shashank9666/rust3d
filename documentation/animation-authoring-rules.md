# Rust3D animation authoring rules for AI editors

Read this before changing animation in a Rust3D project, whether you work in Sequencer, key a rig programmatically, retarget a clip, or edit a timeline manifest. Use the same rules for stylized anime: simplify poses or hold frames by choice, but preserve weight, contact, intent and timing. This is a workflow guide, not a claim that the engine automates every step.

## Non-negotiable

1. **Inspect the actual shot.** Identify the editable project, actor, rig, shot camera, FPS, frame range, audio/cue offsets, and source rights. Read the rig and current tracks instead of assuming bone names, axes, units, or pose support. Do not mistake the last saved scene for an open, unsaved editor.
2. **Preserve editable layers.** Keep world/root motion, body clips, hand and foot contacts, finger poses, face, gaze, mouth, secondary motion, cameras and audio separately editable where the editor supports them. Work on a versioned copy when changing a lot. Keep imported originals and the artist's unrequested keys. Bake only a separate delivery copy.
3. **Key intent before motion.** For each beat write the actor's goal, gaze target, support foot or other contact, and first/last frames. Block a few strong poses in stepped preview. Confirm silhouette and weight before splining.
4. **One owner for travel.** Use either source/root displacement or actor/Transform travel. Do not add both. Solve contact in the coordinate space it belongs in: planted foot in world space, grip in the moving prop's space, local FK for free arcs. Calibrate axes and scale before editing.
5. **Judge in motion.** Check the actual shot at normal speed and frame by frame. A good screenshot, smoother interpolation, motion blur, or higher export FPS cannot prove good animation. Report what was tested and what is unsupported.

## A repeatable pass order

| Pass | Make a decision | Stop and fix if |
| --- | --- | --- |
| Reference and timing | Mark audio words, starts, stops, pivots, actions, holds and camera cuts. Use authorized footage or record your own from front and side. | The purpose of a move or the subject of a reaction is unclear. |
| Blocking | Set key poses, anticipation, contact, reaction and settle. Define where the character looks and which limb bears weight. | The pose only reads in one view or weight sits over the wrong foot. |
| Breakdown and paths | Choose elbow, wrist, ankle, pelvis and head arcs. Add a deliberate breakdown if the spline chooses the wrong route. | The hand shortcuts through the body, a knee flips, or the pelvis outruns leg reach. |
| Contact and curves | Align root distance and gait; set plant/heel roll or grip and release. Use curve shapes for mass and moments of impact. | A support point drifts, a blend dips through the floor, or the motion accelerates at the wrong beat. |
| Acting and polish | Layer gaze, breath, speech, asymmetry, small follow-through and secondary motion. | All layers peak together, the face never rests, or secondary movement hides the action. |
| Review and save | Compare normal speed, frame stepping, a second angle, the shot camera, save/reopen and a short export if the shot will be rendered. | The timeline looks right only when played forward from frame 0, or the export differs from the preview. |

## Human locomotion: stand, walk, turn, stop

### Walk anatomy to animate

A stride is heel contact to the **same** foot's next contact. A step is one foot to the other. A typical level adult walk spends more of the stride in stance than swing; there are two short intervals when both feet support the body. Speed, gait style and proportions change the timings. Use these phases as observational labels, not rigid poses:

- **Contact:** the front heel reaches ground while the rear foot is finishing push-off. The pelvis already travels; the front knee is not locked rigidly.
- **Load / down:** the front foot comes flat, accepts weight and the knee yields. Pelvis height dips slightly. Keep the base of support under the weight shift rather than moving the character as a rigid upright block.
- **Passing:** the swing foot clears the planted foot with knee flexion. The pelvis and torso pass over the support leg. Do not pull the swing foot straight through the floor or the inside leg.
- **Rise / push-off:** the support heel rises over the ball of the foot; the toe is the pivot until toe-off. Let the body rise through the single-support phase, then lower into the next contact.
- **Swing and placement:** the free foot arcs forward, toes clear the floor, then decelerates into contact. Knees and hands need arcs, not straight lines in screen space.

For a gentle adult walk, a **starter block, not a prescription**, is a 28-frame stride at 24 fps: left contact 0, load 3, passing 7, rise 11, right contact 14, right load 17, right passing 21, right rise 25, next left contact 28. For the left foot, allow heel rise before left toe-off near frame 17. At the seam compare 27 -> 28 -> first moving sample of the next stride. A duplicate endpoint is useful for key comparison but should not create an extra held frame in cyclic playback. The pelvis turns with the legs and shifts toward support; thorax and opposing arm provide subtle counter-rotation. Delay forearm and wrist follow-through slightly. Keep head bounce smaller than hip movement unless the performance calls for it.

### Translate without skating

- On steady level travel, start with **speed = distance covered per stride / seconds per stride**. If estimating from step length and steps per second, multiply those two, not step length by strides per second. Measure the actual retargeted rig, not a generic human average.
- During flat support, hold a point on the sole in world space. During heel rise, hold the ball/toe pivot, not the ankle. A strongly moving ankle can be correct if the contact point is stationary.
- On a turn, pre-shift weight, plant or take a turning step, rotate root and torso in controlled phases and move the other foot to the new heading. Let eyes and head anticipate if motivated. Do not spin both planted shoes or apply a straight-walk fit over a curved path.
- **Starting:** weight shift first, push off, take a shorter committed step and build cadence; do not snap from idle to full stride. **Stopping:** shorten or brake with a placed foot, transfer weight onto it, let the trailing foot close or adjust, then settle. Do not ease only the world path while continuing a constant-speed walk cycle.
- For uneven ground, establish contact heights and normals and check clearance and reach. For stairs, test every riser contact. For a chair, verify feet before loading, forward torso lean, seat contact and the phase where weight leaves the feet during rise.
- Use markers for each contact/release. In Rust3D, use supported foot plants and explicit releases; a landscape plant is not automatic probing of imported meshes, and an ankle anchor is not a toe-roll control. Read [Animation and cameras](animation-and-cameras.md) before choosing Walk Fit, motion recovery, or a bake. If an effect is unavailable, author keys or mark the limitation instead of implying it exists.

## Upper-body motion and props

- Use FK for free arcs. Use IK or constraints when the hand must stay on a surface or move with a prop. Match the FK and IK poses before changing the influence. Keep sensible elbow and knee bend planes and avoid exact extension if the solver becomes unstable.
- For a reach: look/find, shift weight, lead with the appropriate shoulder or elbow, stage an approach, make visible contact, close fingers around the prop, load it, then release. The shoulder/clavicle contributes to long reaches instead of stretching the forearm.
- For a held object, choose one owner: follow the gripping hand via attachment, or animate the object and anchor the hands to it. In two-hand work choose the primary driver and solve the other hand against the object; do not create a circular dependency. Check grip, knuckles, wrist roll and intersections from a second angle.
- Contact-heavy performances need phase-specific anchors. For a bicycle, check saddle load, both grips, foot/pedal contact and steering on turns; an in-place cycling clip alone does not establish any of them.
- Idle is a pose with an intention, not random movement. Keep feet and the body weight coherent while letting breath, focus or posture move. Offsetting every channel with sine waves gives a mechanical result.

## Talking, listening and facial performance

1. **Anchor to the actual recording or an explicit timing sheet.** Use the actor's language and timing, not a universal English phoneme table. If the scene is silent or only captioned, do not invent or promise audio lip sync; label performance as authored or reference-timed.
2. **Start with the phrase, not each letter.** Mark stressed syllables, pauses, breaths and emphasis. Block jaw aperture and overall mouth rhythm first. Then add a few high-value speech shapes: a brief M/B/P lip closure, F/V lower-lip-to-upper-teeth hint, rounded OO/W and a clearer open stressed vowel where heard. Adapt to the actor's available controls. Tongue/teeth poses are optional and should not be faked with unrelated shapes.
3. **Blend across sounds.** Mouth shapes overlap; lips may prepare for the coming shape while a sound ends. Keep a visible closure before the release when appropriate. Avoid full-strength spikes on every phoneme and forced returns to neutral after each syllable. Do not stack an expressive smile and full independent dialogue shapes blindly: inspect lids, lip corners and closures in the combined result.
4. **Separate the rest of the acting.** Use the eyes to establish attention, the head to follow when motivated, and brows/cheeks to show thought or a change of feeling. Blink at natural attention changes rather than at every word or on a fixed dramatic beat. The listener has a gaze target and an occasional reaction; they should not mouth the speaker's line.
5. **Gesture to intention.** Plan anticipation -> meaningful stroke -> hold or retract, typically near a stressed beat, not one gesture per word. Offset hands, face and torso to avoid simultaneous starts and stops. Hold through a meaningful pause instead of filling it with motion.
6. **Test close-up with and without sound.** Check meaningful closures and peaks against the waveform or cue marks. Inspect whether auto blink/look-at, imported face curves and manual shape keys fight one another. Preserve these independent layers. Rust3D mouth cues and manually authored face keys do not imply automatic dialogue recognition or facial capture.

Example for an editable 4-second shot at 24 fps: at 0-17 the listener notices the partner and shifts eyes, at 18-29 breath/preparation, at 30-59 phrase A with a supporting hand accent on the stressed word, at 60-71 a thought pause, at 72-87 phrase B or a silent response depending on the audio, then settle through 95. Replace every timing marker with the matched recording, not the other way around.

## Getting smoother without making it mushy

- Use **stepped** for blocking or deliberate held poses, **linear** for truly constant travel, and **clamped/eased** channels where the actor accelerates and decelerates. A landing can be fast into contact and slow out of compression. Do not apply ease-in/out to every footstep or smooth through a cut.
- Check both values and slopes. An overlap can match the pose yet still have a velocity kink. Align stance and gait phase before extending a crossfade; keep the same support foot and compatible facing through a blend. Bake or blend world travel separately only when the tool preserves intended distance and editability.
- If the rig jumps at a join, check FPS, trim boundaries, A-vs-T rest pose, axis conversions, units, quaternion sign / Euler wrap, pre/post holds, IK space, and duplicated root motion before adding more keys. Do not average raw Euler values across a wrap like 179 to -179 degrees; handle the intended rotation path explicitly.
- At loops check pose **and velocity** around the seam, with root displacement factored out for traveling cycles and no teleport in world motion. Test two or more full cycles. Check contacts, audio timing and procedural layers when seeking as well as when playing forward.
- Favor clear preparation, quick changes on strong beats, selective holds and small delayed settling. Damping every channel to the same timing tends to erase the performance. Add motion blur only after motion reads with blur off.

## Evidence to hand back

- State actor/rig, shot, FPS and tested frame range; name which tracks changed and which originals were kept. Include one before/after example or a short representative preview when practical.
- For a walk, log support foot, contact start/end, world displacement and any unexpected drift of the actual contact point. When measurable, use a project tolerance, for example **about 1 cm of unwanted flat-sole drift** per planted interval for a human-scale close-up as a QA starting point, not a universal pass/fail rule. Flag deliberate toe rolls or pivot steps separately.
- For speech, verify at least one marked lip closure, one stressed vowel and one rest against the recording; for a close-up, start by checking within roughly a frame at shot FPS, then adjust by ear and eye. Note if only caption timing was available.
- Review start, stop, turn, two loop seams, contacts and cuts relevant to the shot. Compare front/side and shot camera. If editing code, distinguish math/unit tests from native playback or visual validation. Say what you did not test; do not claim realistic motion based on passing unit tests alone.

## References

- **Body mechanics:** [Effect of walking speed on gait sub-phase durations](https://pubmed.ncbi.nlm.nih.gov/26256534/).
- **Expressive speech animation:** [JALI: An Animator-Centric Viseme Model for Expressive Lip-Synchronization](https://www.dgp.toronto.edu/~elf/jali.html).
- **Epic workflow comparisons:** [Fix Foot Sliding with IK Retargeter](https://dev.epicgames.com/documentation/unreal-engine/fix-foot-sliding-with-ik-retargeter-in-unreal-engine), [Root Motion](https://dev.epicgames.com/documentation/unreal-engine/root-motion-in-unreal-engine), [Animation Curve Editor](https://dev.epicgames.com/documentation/unreal-engine/animation-curve-editor-in-unreal-engine), and [Cinematic Animation Track](https://dev.epicgames.com/documentation/unreal-engine/cinematic-animation-track-in-unreal-engine).
- **Rust3D controls:** [Animation and cameras](animation-and-cameras.md), [Motion library](motion-library.md), [VRM Pose editor](vrm-pose-editor.md), [Eye motion](eye-motion.md), and the [Unreal reference/video index](unreal-reference.md).
