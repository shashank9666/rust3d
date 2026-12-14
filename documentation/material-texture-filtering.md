# Material texture minification

Rust3D builds mip levels for imported base color, emissive, metallic/roughness, normal and occlusion textures when the map's sampler supports mip filtering. The RGB channels of sRGB images are averaged in linear light. Blended base colors use alpha-weighted RGB; alpha-tested base colors keep the previous coverage-preserving filter. Data channels are averaged as linear values. The source image, level-zero bytes, UVs, and wrap modes are unchanged.

Explicit non-mipmap minification retains level zero only. Mip-enabled maps preserve the authored nearest or linear blend between levels. The GPU upload cache separates mip policies even when slots share source image bytes.

The extra levels add roughly one third to square RGBA GPU textures; unusually thin maps can approach one additional base level. These levels are generated during upload. This is not texture streaming, anisotropic filtering, or full anti-aliasing of specular highlights.

Reference: [glTF 2.0 materials and texture samplers](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).
