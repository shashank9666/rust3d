# UE5 rendering study for Rust Engine 5

**Goal:** improve the native animation viewport and eventually render the same scene reproducibly to video. Do not add gameplay systems or depend on Unreal Engine at runtime.

## What was reviewed

This pass used Epic’s public shader, material, color and rendering architecture documentation and inspected our own WGSL and Rust renderer. The official Unreal Engine GitHub checkout was not accessible with the available credentials. No Epic implementation, shader file or asset was copied.

- [Unreal Engine source access](https://www.unrealengine.com/ue-on-github)
- [Shader Development](https://dev.epicgames.com/documentation/unreal-engine/shader-development-in-unreal-engine?lang=en-US)
- [Physically Based Materials](https://dev.epicgames.com/documentation/en-us/unreal-engine/physically-based-materials-in-unreal-engine)
- [Render Dependency Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/render-dependency-graph-in-unreal-engine)
- [Color Grading and the Filmic Tonemapper](https://dev.epicgames.com/documentation/unreal-engine/color-grading-and-the-filmic-tonemapper-in-unreal-engine)
- [Avoiding Runtime Shader Compilation](https://dev.epicgames.com/documentation/unreal-engine/avoiding-runtime-shader-compilation-in-unreal-engine)

## Baseline in our editor

`src/shaders/viewport.wgsl` transforms mesh vertices and normals, then applies fixed key and fill directions to a vertex color. It also tints the selected mesh inside the shader and draws the grid. `src/viewport.rs` renders into an 8-bit sRGB target with depth and gives the GPU texture directly to egui. The importer currently flattens geometry into a triangle list: it does not retain glTF material bindings, UVs, skinning, or textures. This is a useful fast **Studio Preview**; it is not yet a shot renderer.

## What to adopt, in order

1. **Separate scene lighting from the editor overlays.** Epic distinguishes material shaders from shader work such as fullscreen effects. Keep our existing cheap preview for staging. Define a second, film-oriented path with explicit passes: scene color and depth → exposure and tone mapping → final image. Draw the grid and selection as editor-only overlays, not part of the output. Keep the pass interfaces small; a general-purpose scheduler or an RDG clone is premature. A shot should render identically whether its actor is selected or not.
2. **Make material inputs survive GLB import.** Epic’s material model shows why base color alone cannot distinguish matte plastic from polished metal. Preserve mesh primitives, UVs and material IDs. For the first physically based path, read embedded GLB base-color and metallic/roughness textures, retain documented glTF defaults, and implement an original opaque forward shader in WGSL. Base color and emissive are color data; metallic, roughness, and normals are data maps and should not get an sRGB decode. Defer normal maps, transparency, skinning and VRM shading extensions until this is stable.
3. **Use the same exposure and output transform in preview and capture.** Work in linear light, accumulate to a floating-point color target, then map to display range once. Start with locked exposure and a clearly labeled filmic curve. Do not call it an exact Unreal/ACES match. Keep the display encoding separate and verify the frame is not gamma-encoded twice. Add shadows after the basic material/color path is testable; a single directional shadow map is enough to begin.
4. **Prebuild the handful of pipelines we need.** Compile the grid, depth/opaque, overlay and tonemap pipelines with explicit layouts. Use material parameters rather than generating a new shader for every swatch. Profile first use and frame-to-frame stability before considering a disk cache. Unreal-level shader permutations, deferred rendering, Lumen and Nanite are not prerequisites for this editor.

## First test scene and acceptance checks

Use an original mesh with a neutral color checker and a row of spheres that vary in roughness and metalness. Use one light, fixed exposure, and a deterministic camera move. Check:

- Changing roughness visibly broadens the highlight; the material is not flattened to its base color.
- Color checker and grayscale ramp survive the full linear-to-display path without clipped midtones or double encoding.
- Selecting an object, toggling the grid, or resizing editor panels does not change an offscreen shot at the same camera/frame/resolution.
- Two repeated captures on the same adapter/settings match; no scene image is mapped back to the CPU during interaction.
- The Studio Preview remains available if the expensive path is a poor fit. Verify actual frame time and memory on the Quadro P1000 before making performance claims.

**Priority for the animation tool:** Sequencer-style transform and camera keys still come before a large renderer rewrite. The smallest rendering improvement worth doing alongside them is separating the shot render from editor decorations; textured materials can follow without changing the animation model.
