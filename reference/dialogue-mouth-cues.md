# Import timed dialogue mouth cues

1. In Sequencer, add the intended 16-bit PCM WAV under **Audio**.
2. Select the speaking VRM actor.
3. Choose **Mouth → Import Dialogue Mouth Cues…** and select a JSON file:

```json
{
  "cues": [
    {"start": 0.12, "end": 0.24, "shape": "A"},
    {"start": 0.28, "end": 0.44, "shape": "O"}
  ]
}
```

Times are seconds from the start of the WAV, not the start of the sequence.
Use A, I, U, E, O, or Rest. Cues must be ordered and must not overlap, and each
must round to at least one timeline frame. Leave gaps for neutral mouth poses.
Your avatar must have the presets the file uses. A cue ending outside the WAV or
without room for its final rest key is rejected.

The result is standard editable Mouth Shapes keys, not a live link. Existing
keys in the affected range are protected. Undo the import or remove those keys
before re-importing. If the dialogue's position or the sequence frame rate
changes, re-import to align the keys again. Mouth Shapes keys preview when
scrubbed; the WAV plays in the exported MP4, not the live timeline.

Rust3D does not analyze the WAV in this workflow. The input must already contain
timed cues. Rest returns to the neutral avatar pose; it doesn't guarantee a
fully closed mouth on every rig. The synthetic export test is not a test of
recognition or Telugu pronunciation.
