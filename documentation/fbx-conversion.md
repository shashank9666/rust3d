# Bring a baked FBX animation into Rust3D

Rust3D directly imports supported [skeletal FBX takes and linear skinning](animation-interchange.md#native-fbx-skeletal-animation). For assets outside the native path, this optional local converter uses Blender's FBX importer and glTF exporter to produce an animated **GLB**. The converter does not run inside Rust3D.

## Convert

1. In the source app, export a **binary FBX**, with one character armature, its skinned mesh, and baked animation takes. Keep any linked textures where the FBX can find them, or embed them at export. An animation-only FBX without skin is not supported by this bridge.
2. Use Blender 5.3 or later. From the Rust3D checkout on Windows, run:

   ```powershell
   & "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" `
     --background --factory-startup --disable-autoexec --python-exit-code 1 `
     --python .\tools\fbx_to_glb.py -- "D:\Assets\My Character.fbx" "D:\Assets\My Character.glb"
   ```

   Adjust Blender's executable path and the two file paths. The output directory must already exist, and the converter refuses to overwrite an existing file. It doesn't modify the FBX, install add-ons, upload files, or require Blender to be open.

3. **Import** the resulting GLB in Rust3D. Place the character, select it, and open **+** on its skeletal animation row in Sequencer, then choose the clip by name under **Add Animation at Playhead**. A humanoid clip intended for a different character still needs a compatible [retargeting setup](animation-interchange.md).

The converter preserves skin/joints and compatible baked transform actions. Actions are separate clips, sampled once per source frame and starting at 0 seconds. The command prints each exported skeletal clip and its duration. Mesh, animation and available PNG/JPEG image data are embedded; fix any missing-texture warnings in the source. Camera and light objects aren't exported.

This is tested on a baked two-bone FBX, not every FBX exporter or rig. Complex constraint setups should be baked before export, and multi-armature scenes should be exported one character at a time. If Blender cannot preserve a layered take, export each take as its own FBX. Rust3D's current GLB importer still determines what will play, including its limits on rig size and its lack of glTF morph-weight playback. The bridge is not native FBX animation import or export.

[Blender glTF 2.0 animation export](https://docs.blender.org/manual/en/5.3/addons/scene_gltf2.html)
