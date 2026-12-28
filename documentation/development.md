# Architecture and testing

| Source | Responsibility |
| --- | --- |
| `src/main.rs`, `src/launcher.rs` | Startup, application host and Project Browser |
| `src/editor.rs`, `src/editor/` | Menus, workspaces, actor editing, timeline and export UI |
| `src/project.rs`, `src/project_files.rs`, `src/settings.rs` | Project data, level files, validation and settings |
| `src/import.rs`, `src/mesh.rs`, `src/model_export.rs` | Import, materials/mesh data, and static model export |
| `src/sequence.rs`, `src/rig.rs`, `src/clip_retarget.rs`, `src/mouth.rs` | Timeline evaluation and character controls |
| `src/viewport.rs`, `src/shaders/`, `src/light_bake.rs` | GPU shading, viewport, and direct-shadow bake |
| `src/modeling.rs`, `src/landscape/`, `src/particles.rs`, `src/physics.rs` | Scene tools and deterministic effects |
| `fixtures/` | Small original import and project fixtures |

Use `cargo test --locked` for the root crate. Some ignored tests require a GPU adapter, FFmpeg, or external fixtures; run targeted ignored tests only after reading their requirements. Run `cargo test --locked --manifest-path tools/rust3d-mcp/Cargo.toml` for the separate MCP crate.

The [Regression tests workflow](../.github/workflows/regression.yml) runs both suites on Windows and Linux for pull requests to and pushes on `main`. Compiling the Windows editor test binary also checks Windows-only opt-in tests, but does not run them. GPU rendering, audio-device checks, lint, and package install checks are separate release evidence.

For code changes, exercise the user-facing entry point and test save/reopen. If a change affects rendering, capture the same shot before and after and record GPU adapter, backend, output size and settings. Keep CPU, GPU and memory results separate. Avoid adding release binaries, private models, or unlicensed materials to source commits.

### Weather and large-scale effects

Keep rain and storm illumination in the shared weather sampler. A tornado or
coastal surge should be a placed, keyframeable effect with a world location
and scale, not a scene-wide weather preset:

- **Tornado:** start with an animated 3D funnel, a widened ground debris
  emitter, and controls for path, height, width, and spin. Verify the same
  funnel position and silhouette when seeking, saving, and exporting. Add
  collision and debris interaction separately.
- **Coastal surge:** start with a traveling water front that reads registered
  shoreline elevation and adds foam as it runs up the shore. It needs more
  than a taller wind wave. Compare a fixed shoreline and moving camera in
  viewport and export before adding flooding or object physics.

### Modeling workflow reference

The locally installed Blender 5.3 runtime was used as a workflow reference,
not as a dependency. A useful first milestone for Rust3D is vertex, edge, and
face selection plus an interactive face Extrude or Inset with a numeric amount,
live preview, and one undo. Preserve material boundaries and per-corner UV
seams in the edit representation. A separate later milestone is a saved,
reorderable modifier stack, starting with an existing operation such as Mirror;
baking should be explicit rather than the only way to retain a change.
