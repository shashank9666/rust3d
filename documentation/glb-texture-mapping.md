# Imported GLB texture mapping

The Khronos KHR_texture_transform extension preserves texture UV set overrides, scale, rotation (radians), and offset. Rust3D applies the transform in that order to the imported coordinate stream for each supported map: base color, metallic/roughness, normal, emissive, and ambient occlusion. The textures retain their sampler settings. A map without this extension uses its existing UV set and mapping.

Rust3D keeps the original GLB bytes in Content. Reopening the project decodes the mapping again, so no extra editor setup or project migration is needed. Editor material tiling is an additional adjustment on top of the imported UV stream, not a replacement for the source mapping. This does not add missing image formats, transmission, or material animation support.

Reference: https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Khronos/KHR_texture_transform/README.md