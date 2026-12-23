# Rust3D

Rust3D is an animation-first desktop editor written in Rust. Use it to stage imported models, animate cameras and characters, and render clips from a Sequencer timeline.

## Build and run

Install stable Rust, a native compiler/linker, and a graphics driver supported by wgpu. Install FFmpeg with libx264 on PATH for MP4 export.

```sh
cargo run --locked --release
cargo test --locked
```

On Windows with a GNU Rust toolchain, use the repository launcher if the editor builds but exits with `0xc0000139` (`STATUS_ENTRYPOINT_NOT_FOUND`). It keeps the MinGW runtime DLLs together without changing your system PATH.

```powershell
.\tools\run-windows.ps1 -Release
.\tools\run-windows.ps1 .\reference\Downloaded\vrm_smooth_demo_project
```

If you have multiple MinGW installs, pass `-MingwBin` with the matching 64-bit compiler's `bin` directory.

From the Project Browser, create a Blank or Landscape project, or open an existing folder containing `scene.re5.json`. Drop GLB, glTF, VRM, FBX or OBJ assets into the editor. Drop onto the viewport to place the asset immediately, or import to the Content Browser and place it later.

## Documentation

- [Documentation index](documentation/README.md)
- [Agent skill and MCP workflow](.agents/skills/rust3d/SKILL.md)
- [Editor and scene tools](documentation/editor-and-scene.md)
- [Animation and cameras](documentation/animation-and-cameras.md)
- [Rendering and export](documentation/rendering-and-export.md)
- [Renderer Preview: custom shaders and MCP](documentation/renderer-preview.md)

## License

Rust3D's original source code is available under the [MIT License](LICENSE). Third-party dependencies and separately acquired assets retain their own licenses.
