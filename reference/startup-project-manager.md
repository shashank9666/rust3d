# Startup and Project Manager

## Native project format

Keep the versioned Rust3D JSON manifest (scene.re5.json) and existing Content folder. Existing projects should open without migration; a Rust3D-branded descriptor can be introduced later if needed, with explicit legacy readers. Use the native store for editor preferences, workspace and asset references, Sequencer, repair and recovery. OpenUSD is a future scene interchange layer, not the project database. [OpenUSD introduction](https://openusd.org/release/intro.html)

## Startup phase

- Center the native splash. Embed original generated art without third-party branding.
- Show real graphics preparation and project-load stages. No minimum splash display duration or estimated completion percentage.
- Record timings and failures to a bounded, local startup log. No upload or telemetry. This does not yet replace the editor Output Log.

## Project Manager phase

- Separate New Project and My Projects workflows.
- Projects gallery: filter by name/path, explicit ordering, selected path and unavailable file state.
- New Project: Blank (empty), Basic (small studio scene, lights, Cine Camera and cut), Landscape (existing outdoor starter).
- Preserve old projects, show validated names and location, and verify create, cancel, and reopen at ordinary Windows window sizes.
