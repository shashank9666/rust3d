# Material texture minification

Rust3D builds mip levels for imported base color, emissive, metallic/roughness, normal, occlusion and transmission textures when the map's sampler supports mip filtering. The RGB channels of sRGB images are averaged in linear light. Blended base colors use alpha-weighted RGB; alpha-tested base colors keep the previous coverage-preserving filter. Data channels are averaged as linear values. The source image, level-zero bytes, UVs, and wrap modes are unchanged.

Explicit non-mipmap minification retains level zero only. Mip-enabled maps preserve the authored nearest or linear blend between levels. The GPU upload cache separates mip policies even when slots share source image bytes.

The extra levels add roughly one third to square RGBA GPU textures; unusually thin maps can approach one additional base level. These levels are generated during upload. This is not texture streaming, anisotropic filtering, or full anti-aliasing of specular highlights.

Reference: [glTF 2.0 materials and texture samplers](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).

## Thin glass in the Material Editor

Use **Thin Transmission** on a lit material. Start with white base color,
metallic 0 and transmission 1 for a clear pane. Darker base colors filter
the view through it. Leave coverage **Opaque** for continuous glass. Mask
cuts holes, and Translucent mixes covered and uncovered areas. Changing
transmission does not change the imported alpha mode. Unlit view shows
the base material, not the optical effect.

This implements scalar and texture-controlled thin transmission from
[KHR_materials_transmission](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_transmission).
glTF and GLB import, per-material project overrides, shared lit preview/movie
rendering and static GLB export use the same factor. An absent override keeps
the source value.

For patterned glass, `transmissionTexture` multiplies the slider by the
**linear red** channel. Black keeps the original opaque shading, white uses
the full slider setting, and 50% red passes half as much as white. The other
channels, including alpha on this map, do not control coverage. Use **Textures
→ Transmission (red)** to inspect the source and **UV Layout → Transmission**
to check the independent UVs. Texture transforms are baked into the coordinates;
static GLB export writes them with tiling to TEXCOORD_5. The source is not
modified. Missing UV sets follow the existing warning and (0, 0) fallback.
Invalid texture indices or failed image decoding disable transmission and
issue a warning. This is not an editor for painting or assigning new maps.

The map uses linear mip filtering when requested by its sampler. A shared
linear texture can reuse an existing upload; an sRGB view cannot substitute
for linear mask data. The UV stream grows from 40 to 48 bytes per expanded
textured vertex, even for materials without a mask. AO and transmission
share one four-component shader input, not coordinates. Each glass fragment that survives
culling samples the active mask once for tint and once for surface lighting;
no extra draw is added for the map.
See [Epic's texture mask guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-texture-masks-in-unreal-engine).

Reference for compositing: [Epic's material blend modes](https://dev.epicgames.com/documentation/en-us/unreal-engine/material-blend-modes-in-unreal-engine).

The renderer sorts transparent sections back to front. Inside each lit
transmitting section it draws back faces first, then front faces. Each
side filters the existing HDR background before adding its own highlights.
This keeps reflections from the far wall behind the near wall of a convex
shell. Negative actor scale reverses the culling order automatically.
Use consistent outward-facing winding. See also [Epic's transparency
sorting guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-transparency-in-unreal-engine-materials).

A transmitting section now submits four draws instead of two. Face culling
keeps the opposite side out of each draw. Extra vertex work still applies,
including to flat panes. Pipelines are compiled on first use per target type
and shared with seeded captures. No extra scene copy or depth target is
allocated. Ordinary alpha blending still uses one draw per section.

Fresnel at a fixed index of 1.5 and the metal and clearcoat weights reduce
transmission; surface highlights and emission do not fade with the diffuse
layer. Fully metallic pixels transmit no light.

This is a thin-sheet approximation. There is no bending of rays, rough
transmission blur, thickness/volume absorption, caustics or colored cast
shadows. Like other blended primitives, the entire section is excluded
from opaque depth, shadow and bounce geometry, including opaque portions.
Faces with the same winding are not individually sorted. Concave shapes,
intersecting shells and nested panes can still overlap incorrectly. Separate
independent layers into distinct sections where possible. Transparent
background exports cannot encode arbitrary RGB filtering in a single
alpha channel; composite against the intended background inside Rust3D.
