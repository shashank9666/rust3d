# Rust3D

Rust3D is an animation-first desktop editor written in Rust. Use it to stage imported models, animate cameras and characters, and render clips from a Sequencer timeline.

## Build and run

Install stable Rust, a native compiler/linker, and a graphics driver supported by wgpu. Install FFmpeg with libx264 on PATH for MP4 export.

```sh
cargo run --locked --release
cargo test --locked
```

From the Project Browser, create a Blank or Landscape project, or open an existing folder containing `scene.re5.json`. Drop GLB, glTF, VRM, FBX or OBJ assets into the editor. Drop onto the viewport to place the asset immediately, or import to the Content Browser and place it later.

## Editor workflows

- **Layout:** Use the Viewport, Outliner, Details, and Content Browser. Save named workspace layouts from **Window**.
- **Cameras and timeline:** Key object transforms, arrange animation clips, and add camera cuts. Cine Cameras expose lens and focus settings. Timed mouth cues can be imported for compatible VRM characters.
- **Export:** Render a frame range to landscape or portrait MP4, or export a PNG sequence. MP4 export supports optional spatial anti-aliasing.
- **Projects:** Save named levels and workspace settings without changing imported source files.

## License

Rust3D's original source code is available under the [MIT License](LICENSE). Third-party dependencies and separately acquired assets retain their own licenses.
