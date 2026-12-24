# Automatic lip sync from a speech WAV

Rust3D can run [Rhubarb Lip Sync](https://github.com/DanielSWolf/rhubarb-lip-sync)
locally to analyze an existing speech recording. It writes ordinary VRM Mouth
Shapes keys in Sequencer. Rust3D does not synthesize speech or upload the WAV.

1. Download and extract the [official Rhubarb release](https://github.com/DanielSWolf/rhubarb-lip-sync/releases)
   separately. Keep its model files next to the executable in the extracted
   layout. Windows: select it using **Locate Rhubarb executable** below. You can
   also set `RUST3D_RHUBARB` to the absolute executable path before opening Rust3D.
   Rust3D does not bundle Rhubarb, search the project for executables, or install it.
2. Import a speech WAV in Sequencer **Audio** as primary dialogue or an audio
   layer. Set its start frame and include at least one frame after the full
   recording for the closing Rest key. The WAV limit is 120 seconds and the
   normal imported PCM WAV limits still apply.
3. Select the speaking VRM actor. Under **Mouth > Automatic Lip Sync (Rhubarb)**,
   select that actor's WAV lane. Choose **English words** (PocketSphinx, the
   default) or **Phonetic** (experimental for non-English recordings).
4. Choose **Generate editable mouth keys** and review the result in Sequencer.
   One Undo removes the import. Existing mouth keys in the recording's range
   are not overwritten. Eyes, face, body and audio settings remain separate.

The recognizer extracts real timings from the local recording, then Rust3D
reduces Rhubarb's alphabet of mouth shapes to the avatar's VRM vowels and Rest.
Closed contacts and pauses map to Rest. If an avatar is missing a preset that
the conversion needs, Rust3D reports it and does not apply a partial result.
This is not full facial capture, exact consonant/tongue animation, or live
microphone tracking. Confirm closed contacts and stressed vowels in a close-up
against the original recording; noisy or overlapping speakers can need cleanup
or different takes. Moving a WAV later does not move previously generated keys.

Using `RUST3D_RHUBARB_TEST_WAV` with an authorized existing speech WAV, and a
working graphics adapter, run the end-to-end editor regression:

```powershell
cargo test --locked rhubarb_native_mouth_menu_keys_undo_and_reopen -- --ignored
```

Behavior reference: [Epic MetaHuman audio-driven animation](https://dev.epicgames.com/documentation/en-us/metahuman/audio-driven-animation).
