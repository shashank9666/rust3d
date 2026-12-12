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

Use `cargo test --locked` for the root crate. Some ignored tests require a GPU adapter, FFmpeg, or external fixtures; run targeted ignored tests only after reading their requirements. The experimental crate has its own manifest and test suite.

For code changes, exercise the user-facing entry point and test save/reopen. If a change affects rendering, capture the same shot before and after and record GPU adapter, backend, output size and settings. Keep CPU, GPU and memory results separate. Avoid adding release binaries, private models, or unlicensed materials to source commits.
