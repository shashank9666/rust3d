# Renderer Preview

The original repository builds the root desktop editor. The experimental renderer, custom WGSL, and local MCP tools are available in the [separate Rust3D public copy](https://github.com/shashank9666/rust3d-public/tree/main/renderer-preview).

See the [preview documentation and setup guides](https://github.com/shashank9666/rust3d-public/blob/main/documentation/renderer-preview.md). Use a copy of an important project before opening it in the preview. The preview is not required to build the root editor and may save fields the root editor does not accept.

## Live shadows per light

Select a Directional Light or Spot Light and use **Details > Live Shadows**.
**Auto** keeps the existing behavior: the active atmosphere sun casts a live
shadow, and other lights do not. **On** requests a live map independently of
whether the light drives the sky. **Off** disables that light's live map, not
the light itself or an existing baked directional shadow.

The viewport and movie renderer share the same budget: one directional map
(1024 x 1024) and one perspective spotlight map (512 x 512). If multiple
eligible lights of the same type request a map, the active atmosphere sun
has directional priority, then scene order decides. The spotlight uses a
fixed 3 x 3 depth filter; it does not provide variable penumbra, point-light
shadows, or contact shadows.
