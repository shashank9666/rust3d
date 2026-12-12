# Install and run

Install stable Rust, a native compiler/linker, and a graphics driver supported by wgpu. The root editor is tested on Windows. MP4 export requires FFmpeg with libx264 on PATH; PNG export does not. Check the encoder list with `ffmpeg -hide_banner -encoders`.

```sh
cargo run --locked --release
cargo test --locked
```

Open a project directly with `cargo run --locked --release -- /path/to/project`.

## First scene

1. Open the Project Browser and create a **Blank** or **Landscape** project in an existing parent folder.
2. Drag `fixtures/demo/Studio sculpture.obj` onto the viewport to import and place it. Drop an asset outside the viewport to import without placing it.
3. Select an actor, open Sequencer, and set a transform key. Move the playhead, change the transform, and set a second key.
4. Frame a shot and add a camera cut. Scrub the timeline to inspect it, then save and export a short MP4 or PNG sequence to a new destination.

The original `fixtures/import/two-joint-arm.glb` fixture contains an **Arm Test** clip. Use a copy when you try an important project in [Renderer Preview](renderer-preview.md).
