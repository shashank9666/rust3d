# Sequencer audio lanes

Open Sequencer and choose **Audio > Add or replace WAV** to set primary dialogue.
**Import Dialogue Mouth Cues** uses this lane; [automatic lip sync](automatic-lip-sync.md) can analyze any lane. Choose **Add audio layer**
at the playhead for up to seven additional WAV lanes, with or without primary
dialogue. A layer does not replace dialogue or modify other audio or mouth keys.

Right-click a WAV section in the timeline, or expand the lane under **Audio**.
Set its source-timeline **Start frame**, **Gain** (0-200%), and **Mute in preview
and export**. With the playhead inside a lane, **Trim start to playhead** keeps
the surviving audio in place and **Trim end to playhead** sets the exclusive end.
You can also edit the source trim offsets and linear fade durations in seconds.
Source trims and fades are stored at WAV sample precision. Press **Apply audio
settings** to commit as one Undo step. Resetting trims and fades keeps the
current timeline start.
Removing a lane removes the section, not its source WAV. Imported WAVs remain
under the project's `Content/Audio/` folder. Audio and mouth timing are separate:
moving or trimming dialogue does not edit existing mouth keys. Automatic lip sync
analyzes only the retained speech before volume and fades. For manual JSON cue
import, give times relative to the first retained sample. Recheck old mouth keys
after changing the cut.

Windows preview, audible scrubbing, and MP4 use the same sample mix. Source
exports use source timeline positions; Shot Edit previews and exports remap
every lane through the assembled take order and speed. When layering or changing
gain, Rust3D mixes to 48 kHz stereo, resamples WAV sources as needed, and clamps
the final sum to signed 16-bit PCM. Reduce lane gain if the mix clips. A single
unmodified dialogue lane retains its original sample rate and channel layout.
The audible-scrubbing and preview switches do not affect exports; lane mute does.

Input is 16-bit PCM, mono or stereo, 8-96 kHz, up to 16 MiB per WAV. Long mixes
are bounded to 128 MiB PCM per rendered range. Image sequence exports omit audio.
The editor does not yet support lane submixes, gain automation beyond edge
fades, spatial attenuation, pitch preservation for retimed shots, audio
capture, or macOS/Linux playback.

Workflow reference: [Epic's Sequencer Audio Track](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-audio-track-in-unreal-engine).
