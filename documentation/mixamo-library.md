# Local Mixamo motion library

1. Download the Mixamo animation FBXs you want to use, keeping the folder categories that make sense to you.
2. Use Blender 5.3+ in background mode to prepare them. For example, on Windows from the Rust3D checkout:

   ```powershell
   & "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --factory-startup --disable-autoexec --python-exit-code 8 --python tools/mixamo_library.py -- "$HOME\Downloads\Mixamo\animations" "$HOME\Downloads\Mixamo\Rust3D Library"
   ```

   The converter preserves the category folders and never overwrites existing files. It keeps each verified skeleton and take with a tiny marker, not the source character mesh. The two bundled Remy models are skipped; this shelf is for motions and poses.
3. Select a humanoid VRM or compatible rigged GLB. In **Sequencer → Animation + → Local Mixamo Library**, search by filename or category and select a motion. This installs it at the playhead through the normal retargeting pipeline. **Include Hip Motion** is optional; leave it off for rotations only. Move the playhead if the existing sections block insertion.
4. Save the project. Used motion files are copied into project **Content** on demand and are reused when a matching file is selected again. A project can reopen without the local shelf. Static pose takes get a one-second section rather than a one-frame flash.

Set `RUST3D_MIXAMO_LIBRARY` before launching to use a different prepared GLB directory. The shelf is local; Rust3D does not fetch files from Mixamo or bundle any Mixamo assets. The existing project cap of 16 retarget recipes still applies.
