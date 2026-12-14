# Native foliage cutout filtering

Rust3D's textured viewport and live directional shadow map already use the same authored glTF alpha cutoff and base-color alpha. Masked textures with mipmap-enabled samplers now generate their native mip chain instead of always sampling level zero. Explicit non-mipmapped samplers, opaque materials, and blended materials are unchanged.

RGB for lower levels is averaged in linear light with alpha weighting, then encoded for the sRGB texture. This avoids importing color from entirely clear texels. Alpha is filtered separately; lower levels are adjusted toward the original mask's coverage with bounded gain. Level zero keeps the original bytes. The binding cache includes the effective texture-alpha cutoff, so materials sharing an image but using different mask thresholds do not share the wrong mip chain. The extra GPU memory for these textures is at most roughly one-third for conventional square textures; it can approach a full additional base level for 1-pixel-wide strips. No multisample pipeline, temporal upscaler, or external renderer is required.

## Source references

- [Godot's forward alpha antialiasing code](https://github.com/godotengine/godot/blob/ed1daf0bf001b61586d9930840f2f1394092c079/servers/rendering/renderer_rd/shaders/scene_forward_aa_inc.glsl) is useful for a later alpha-hash or coverage AA pass.
- [Bevy's PBR fragment path](https://github.com/bevyengine/bevy/blob/451aa55b11f5b854a43f7776ed2d309b95f80f38/crates/bevy_pbr/src/render/pbr_fragment.wesl) shows alpha-to-coverage and alpha discard handling. Alpha-to-coverage needs multisampling; Rust3D does not import that path for this change.
- The implemented mip remap is an independent Rust implementation of the coverage principle described by [Ignacio Castaño](https://www.the-witness.net/news/2010/09/computing-alpha-mipmaps/), not copied engine code.

## Verify

Run cargo test --locked, then cargo test --locked masked_mips_reduce_cutout_coverage_jitter -- --ignored --nocapture with a hardware adapter. The camera sweep compares legacy non-mipmapped sampling with the new chain on a synthetic cutout material. It measures variation in visible area, not performance or full-scene photorealism.
