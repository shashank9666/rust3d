# Renderer Preview

## Experimental ambient occlusion

Enable **Viewport Show > Post Processing > Ambient Occlusion (Experimental)**. This viewport-only test uses a bounded camera depth map and two radial samples in eight directions to darken visible nearby diffuse ambient light. It is disabled by default. It is not GI, a full separate GTAO pass, or an export setting; off-camera geometry cannot contribute.

The original repository builds the root desktop editor. The experimental renderer, custom WGSL, and local MCP tools are available in the [separate Rust3D public copy](https://github.com/shashank9666/rust3d-public/tree/main/renderer-preview).

See the [preview documentation and setup guides](https://github.com/shashank9666/rust3d-public/blob/main/documentation/renderer-preview.md). Use a copy of an important project before opening it in the preview. The preview is not required to build the root editor and may save fields the root editor does not accept.

## Material texture memory

Enable **Show > Viewport Stats**. Material texture bytes are the unpadded RGBA8
payload owned by that viewport's uploaded mesh materials. The display splits
base levels from smaller mips, and tracks the live map count, peak live
bytes, and cumulative uploaded bytes. Shared maps in one mesh upload and
pose-only mesh variants do not double-count. A separate asset upload can
allocate its own copy. These are not OS GPU residency or total VRAM:
render targets, depth maps, staging, postponed GPU destruction, and driver
overhead are not included. This is measurement only, not a streaming budget.

## Live shadows per light

Select a Directional Light or Spot Light and use **Details > Live Shadows**.
**Auto** keeps the existing behavior: the active atmosphere sun casts a live
shadow, and other lights do not. **On** requests a live map independently of
whether the light drives the sky. **Off** disables that light's live map, not
the light itself or an existing baked directional shadow.

The viewport and movie renderer share the same budget: one directional map
(1024 x 1024) and one perspective spotlight map (512 x 512). If multiple
eligible lights of the same type request a map, the active atmosphere sun
has directional priority, then scene order decides.

Use **Shadow Source Angle (degrees)** for a directional light or **Shadow Source
Radius (m)** for a spot light. At zero the existing fixed filters are unchanged.
A positive value estimates blocker distance before choosing the filter width.
This affects shadow visibility only, not the direct light's highlight or falloff.
The Cinematic tier interpolates spotlight visibility between depth texels to
reduce stair-stepping in soft edges. Other tiers retain the lower-cost filter.
Point and Rect lights do not cast live shadow maps in this renderer.

**Contact Shadow Length (m)** is a separate, short camera-depth trace for
directional and spot lights in the Lit view, on or off independently of their
live map. At zero it is disabled. It only darkens the light that owns it, and
uses a shared 512 x 512 opaque and alpha-tested depth pass when needed. It
does not see transparent, occluded or off-screen blockers, and is not ambient
occlusion. The added passes have not been performance-budgeted in large scenes.
