# Rust3D File menu and storage

The project folder is the portable unit. Main stays in scene.re5.json. Named levels are versioned JSON snapshots under Levels and reference files in the same Content directory. Existing folders require no conversion. Global preferences and project settings stay in their existing sidecars. Recent levels and assets are local navigation history, not scene data.

- New Level creates an empty scene, with the current level's imported assets available. Open Level stays inside the active project. Save Current Level As creates a new level and never overwrites an existing one.
- Opening a different level protects unsaved changes, keeps the old scene if the destination fails, and offers recovery for newer autosaves. Named levels have independent recovery copies.
- Save All and Choose Files to Save currently operate on the active level. Other levels are closed and saved; imported file contents are written on import.
- Open Asset and Recent Assets target registered imported meshes. Export All writes placed meshes as individual transformed GLBs. Export Selected uses the static asset exporter; neither path emits a cinematic scene.
- Zip Project archives the saved scenes, owned Content, and persisted settings and terrain recipes. Generated shadow caches are rebuilt as needed. It skips autosaves, recents, external links, and exports. The archive is a standard uncompressed ZIP; it preserves existing files and cannot overwrite an archive.
- This does not change the native project format to USD; USD interchange is a separate feature.
