# Rust Engine 5

An animation-first native Rust editor. This is v0.2, the scene-staging and editor-controls milestone: a GPU viewport, a Content Browser, an Outliner, and a Details panel. It is not Unreal Engine, is not affiliated with Epic Games, and does not include gameplay systems.

## Run the editor

Install Rust stable and the platform's native compiler/linker (the FBX/OBJ parser includes C code). Use a system with a wgpu-compatible graphics adapter and drivers. From the repository:

```sh
cargo run --locked --release -- workspace
```

The optional argument is a project directory. The File, Edit and Window menus cover the first set of functional editor commands: save, import into the level, duplicate/delete, preferences and Content Browser visibility. Windows Import uses a native multi-file picker filtered to GLB, FBX, VRM and OBJ. The path dialog remains available on other platforms; drag-and-drop works independently of the picker. Drag **fixtures/demo/Studio sculpture.obj** into the window, or use **Import** and enter its file path. Select the imported asset in the **Content Browser** and choose **Add to Scene** (or double-click the asset). You can place the same asset more than once.

- In the **Viewport**, left-drag to orbit, right-drag to pan, scroll to zoom, and press **F** to frame the selected object. Switch **Lit / Unlit** to preview lighting or show material colors without lighting.
- In the **Outliner**, select an object, filter the list, or toggle visibility. The **Details** panel edits its translation, rotation, and uniform scale.
- **Edit → Editor Preferences** (Ctrl+Alt+E) lets you set location, rotation and uniform-scale snap increments. **Apply** saves the settings for this project. Fields take inspiration from [Epic’s actor snapping documentation](https://dev.epicgames.com/documentation/unreal-engine/actor-snapping-in-unreal-engine).
- **Save Current Level** writes `scene.re5.json` to the project folder. Source meshes are copied into its `Content/` folder. Launch with the same project directory to reopen. The editor prompts before closing over unsaved scene edits.

## Formats and scope

| Format | v0.1 imports |
| --- | --- |
| GLB | Embedded binary triangle geometry, node transforms, normals, basic material color |
| VRM | Static glTF geometry only; no humanoid behavior, materials specific to VRM, or posing |
| FBX | Static mesh geometry (ASCII and binary fixtures were tested), transforms, normals, material colors via [ufbx](https://docs.rs/ufbx/0.11.5/ufbx/) |
| OBJ | Static polygons triangulated for display; no MTL or other external sidecars |

Assets must be self-contained; external textures and linked files are not opened. A mesh format being accepted does not imply support for animation clips, rigs, skinning, blend shapes, or textures. Animation timeline, skeletal posing, and clip export are later milestones, not features of this build.

The layout draws on Epic's [Level Editor](https://dev.epicgames.com/documentation/unreal-engine/level-editor-in-unreal-engine?lang=en-US) and [Unreal Editor Interface](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface): a prominent perspective viewport, right-side Outliner and Details, and a bottom Content Browser. Icons are original vector drawings. Format references: [glTF 2.0](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html) and [VRM 1.0](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/README.md).

## Tests

```sh
cargo test --locked
cargo test --locked -- --include-ignored
```

The second command also needs a native wgpu adapter. It exercises actual depth-tested viewport pixels and an offscreen editor workflow from file drop to scene placement and save/reopen. The v0.2 tests use Linux software Vulkan. The previous build launched on Windows; this release’s native picker and physical GPU output have not been exercised there yet.

## Design references

See [reference/](reference/README.md) for an offline guide to the Unreal Editor, asset imports, Sequencer, camera cuts, and rendering, with links to Epic's public documentation. The screenshot catalog in `reference/images/desctiption_of_umages.md` indexes 36 local reference captures; keep the source captures in the Windows checkout under that same folder. The captures themselves are not redistributed.
