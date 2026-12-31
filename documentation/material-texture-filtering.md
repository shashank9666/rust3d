# Material texture minification

Rust3D builds mip levels for imported base color, emissive, metallic/roughness, normal and occlusion textures when the map's sampler supports mip filtering. The RGB channels of sRGB images are averaged in linear light. Blended base colors use alpha-weighted RGB; alpha-tested base colors keep the previous coverage-preserving filter. Data channels are averaged as linear values. The source image, level-zero bytes, UVs, and wrap modes are unchanged.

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

This implements the scalar part of
[KHR_materials_transmission](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_transmission).
glTF and GLB import, per-material project overrides, shared lit preview/movie
rendering and static GLB export use the same factor. An absent override keeps
the source value. A transmissionTexture currently raises a warning and
disables transmission rather than applying clear glass to the entire object.
Reference for compositing: [Epic's material blend modes](https://dev.epicgames.com/documentation/en-us/unreal-engine/material-blend-modes-in-unreal-engine).

The renderer filters background RGB in linear HDR immediately before
drawing the surface, in existing back-to-front primitive order. The filter
is one extra draw per visible transmitting primitive, with no new scene copy.
Fresnel at a fixed index of 1.5 and the metal and clearcoat weights reduce
transmission; surface highlights and emission do not fade with the diffuse
layer. Fully metallic pixels transmit no light.

This is a thin-sheet approximation. There is no bending of rays, rough
transmission blur, thickness/volume absorption, caustics or colored cast
shadows. Like other blended primitives, the entire section is excluded
from opaque depth, shadow and bounce geometry, including opaque portions.
Overlapping faces in a single section are not individually sorted. Separate
intersecting shells into distinct sections where possible. Transparent
background exports cannot encode arbitrary RGB filtering in a single
alpha channel; composite against the intended background inside Rust3D.
