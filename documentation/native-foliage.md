# Native foliage cutout filtering

Rust3D's textured viewport and live directional shadow map already use the same authored glTF alpha cutoff and base-color alpha. Masked textures with mipmap-enabled samplers now generate their native mip chain instead of always sampling level zero. Explicit non-mipmapped samplers, opaque materials, and blended materials are unchanged.

RGB for lower levels is averaged in linear light with alpha weighting, then encoded for the sRGB texture. This avoids importing color from entirely clear texels. Alpha is filtered separately; lower levels are adjusted toward the original mask's coverage with bounded gain. Level zero keeps the original bytes. The binding cache includes the effective texture-alpha cutoff, so materials sharing an image but using different mask thresholds do not share the wrong mip chain. The extra GPU memory for these textures is at most roughly one-third for conventional square textures; it can approach a full additional base level for 1-pixel-wide strips. No multisample pipeline, temporal upscaler, or external renderer is required.

## Source references

- [Godot's forward alpha antialiasing code](https://github.com/godotengine/godot/blob/ed1daf0bf001b61586d9930840f2f1394092c079/servers/rendering/renderer_rd/shaders/scene_forward_aa_inc.glsl) is useful for a later alpha-hash or coverage AA pass.
- [Bevy's PBR fragment path](https://github.com/bevyengine/bevy/blob/451aa55b11f5b854a43f7776ed2d309b95f80f38/crates/bevy_pbr/src/render/pbr_fragment.wesl) shows alpha-to-coverage and alpha discard handling. Alpha-to-coverage needs multisampling; Rust3D does not import that path for this change.
- The implemented mip remap is an independent Rust implementation of the coverage principle described by [Ignacio Castaño](https://www.the-witness.net/news/2010/09/computing-alpha-mipmaps/), not copied engine code.

## Verify

Run cargo test --locked, then cargo test --locked masked_mips_reduce_cutout_coverage_jitter -- --ignored --nocapture with a hardware adapter. The camera sweep compares legacy non-mipmapped sampling with the new chain on a synthetic cutout material. It measures variation in visible area, not performance or full-scene photorealism.

## Dense masks at a distance

When many subpixel leaves collapse to exactly the same alpha, a single
multiplier cannot keep just some of them visible. In a full 4x4 block
of those tied texels, the mip builder assigns a local coverage quota,
shuffles four 2x2 patches, then splits the last patch if needed. The
ranking is fixed in texture space. A small bounded adjustment compensates
for the loss of minority coverage during linear filtering. Blocks with
distinct edge values or incomplete rows keep the previous per-texel
decision. It is still a binary cutout, not translucent foliage.

This only runs on lower mips when the gain correction cannot represent
the requested density. It does not change source pixels, material cutoffs,
texture allocation, shader samples or the non-mipmapped path. The same
base map is sampled in the visible and live shadow passes. The bounded CPU
work on upload has not been timed. Very small final mips cannot reproduce
arbitrary coverage, and spatial grouping can leave a coarser pattern.

### Motion and directional shadow check

Run `cargo test --locked dense_mask_motion_and_cast_shadow -- --ignored --nocapture`.
For the baseline, set `RUST3D_INDEPENDENT_MASK_TIES=1` for this test only.
Unset it for the candidate and normal test suite. This is a test-only
switch, not an editor setting. The 512x512 synthetic mask has 25%, 37.5%,
50%, 62.5% or 75% opacity coverage. Two setups pair 4.0 and 5.4 camera
distance with tiers 4 and 5 (1024 and 2048 sun depth respectively on the
test adapter). The changes in distance and tier are paired, so these are
not measurements of a resolution change in isolation.

Each setup moves a card in 16 steps. A 24x24 patch inside the 64x64
capture measures visible coverage, then shadow coverage separately with
the caster outside the measured patch. Shadow red is normalized between
unobstructed and solid-caster controls. Mean absolute coverage error is
the absolute difference between each run's mean and its authored density,
averaged equally over cases. Motion is the mean absolute per-pixel change
between consecutive frames; it includes true movement, not just aliasing.
Do not treat it as a perceptual score.

### Sparse masks below the gain limit

A regular lattice of fine needles or mesh can average down to one small
nonzero alpha value, optionally surrounded by clear texels. If even four
times that value falls below the cutoff, gain alone cannot keep a single
sample. For mips at least 4x4 with a nonzero target smaller than the
nonzero population, Rust3D now shares the existing tie splitter instead
of dropping the whole layer. No change to the global gain bound.

Full flat tiles receive the usual local quota. An extra one-byte bias on
one- and two-texel islands helps them survive blending between mips.
In mixed or partial tiles of such a layer, selected samples can reach
full opacity to survive interpolation against clear neighbours. Fully
clear texels remain clear. The same fix does not apply to a gradient of
different nonzero alpha values, a zero coverage target or the tiny tail
of a pyramid. The correction is on upload, not a new lighting pass.

Run `cargo test --locked sparse_mask_motion_and_cast_shadow -- --ignored --nocapture`
with the independent-tie switch unset. This uses the moving card check
above with one opaque texel in each 4x2 or 8x2 cell. To reproduce the
previous behaviour, run the same harness with only `src/alpha_mips.rs`
from 87c07da in a clean comparison build. The independent-tie switch
is for the earlier dense comparison, not this baseline.

### Sparse cutoffs at the gain boundary

A lattice averaging to alpha byte 32 used to enter the sparse path at
cutoff byte 129, but not at 128 (the usual 0.5 setting). Interpolating
against clear neighbours then erased nearly the whole shadow at 0.5.
The mip builder also applies the sparse rule to masks covering at most
two texels per 4x4 on average if the only nonzero bin is at most 32 and
lies below the cutoff. In non-flat tiles it gives chosen texels twice
the cutoff, capped at 255, so a linear sample toward a clear neighbour
can pass up to the midpoint when representable. Other alpha gradients
keep their previous treatment. This changes CPU mip construction, not
the shader, sampler, material setting or level zero.

Run `cargo test --locked sparse_mask_cutoff_sweep -- --ignored --nocapture`
with the independent-tie switch unset. This repeats both sparse patterns
and both distance/tier setups at 0.40, 0.50 and 0.51. To measure b9638aa
with this harness, use its alpha_mips.rs in a separate comparison build
and collect the printed measurements before applying the coverage bounds.
The old code fails the sparse coverage assertion. This is not a guarantee
of exact or monotonic coverage at every cutoff and distance.

### Four-sample mask coverage

When 4x MSAA is active, the depth-writing textured beauty pipelines
test the authored alpha cutoff at four rotated-grid locations inside
the pixel. Only passing samples contribute base colour. Raster coverage
still clips the sample mask. Lighting runs once, not four times. The
texture gradient stays at the pixel footprint. This is not alpha blending.

This costs three extra base-map lookups on cutouts. The rotated grid
approximates hardware sample locations, and gradients approximate
perspective within a pixel. Shadow-map creation, 1x, transparent blending
and the separate single-sample diagnostic passes are not supersampled.
The technique does not fix disappearing mip detail or guarantee agreement
between resolved depth and a single-sample reflection or selection pass.

Run `cargo test --locked msaa_mask_tracks_subpixel_edge -- --ignored --nocapture`.
A mask edge inside one triangle moves in quarter-pixel steps in lit and
unlit views. Check for five distinct coverage values and unchanged binary
coverage after switching back to 1x.
