# Native multi-environment lighting checks

Use the cases as different tests, not interchangeable photorealism scores.

- **Classroom** (enclosed; Christophe Seux, CC0, [Blender demo files](https://www.blender.org/download/demo-files/)): export the shared GLB as in the Classroom comparison guide. Set `isolate_lighting: true` alongside the existing geometry-aware `room_bake` settings. The native capture keeps its baked data when disabling the live spotlight and disables only diffuse or only room specular in the other variants. Output is linear RGBA16F. Normal maps are absent from the portable translation.
- **Sponza** (open roof; Frank Meinl/Crytek, adapted from Marko Dabrović, McGuire archive, [Radiance CC BY 3.0 GLB conversion](https://radiance.typeshade.dev/examples/sponza/)): use the untextured original-archive conversion, which excludes the original texture-dependent cutout geometry. [Pinned asset](https://raw.githubusercontent.com/typeshade/radiance/e2ab19e74fe90418cfec2ad414a3b2caa202d0d6/site/public/assets/sponza.glb), SHA-256 `581b0eb4817fb92223412f1be15a39557c115d6555c099ce7f114885fce7f5bd`. Use the two checked-in match presets with the same GLB, camera and exposure. This is a sky-opening/bounce case, not a PBR texture comparison.
- **Sunlit Trail** (open outdoors; existing Rust3D editable Landscape with [Boulder 01](https://polyhaven.com/a/boulder_01), Rico Cilliers, and [Tree Stump 01](https://polyhaven.com/a/tree_stump_01), Rob Tuytel; both Poly Haven CC0): open the existing saved level; toggle only live directional shadows for a matched static rendered pair. This case has no room bake.

The geometry and render settings are unchanged between each within-scene A/B, except the property under test. Test captures are natively rasterized. Software Vulkan results are not real GPU timing or temporal-stability measurements.

```sh
RUST3D_CLASSROOM_GLB=/absolute/sponza.glb \
RUST3D_CLASSROOM_MATCH=/absolute/rust3d/tools/environment-lighting/sponza-baked.json \
RUST3D_CLASSROOM_OUT=/absolute/scratch/atrium \
cargo test --locked native_classroom_motion_capture -- --ignored --nocapture

RUST3D_OUTDOOR_EXISTING=/absolute/sunlit-trail-project \
RUST3D_OUTDOOR_AB=/absolute/scratch/trail \
cargo test --locked native_outdoor_shadow_ab_for_saved_project -- --ignored --nocapture
```

The test-only `room_bake.prior_spatial` flag selects the previous narrow
placement and unweighted interpolation. Leave it absent in normal regression
runs. On identical frames it is possible to compare that baseline with the
expanded-search, normal-aware bake while holding the reflection cube, lights
and display fixed. Keep Sunlit Trail as a no-room-bake regression.

In the native renderer check on two registered Classroom and Sponza poses,
the wider search removed all four Sponza center fallbacks. Some gallery
shadows became darker; there was no matched offline reference for Sponza, so
that is not evidence of reference parity. On Classroom pose 24, the
radiator rectangle `[444,187,463,217]` (480×270) went from 0.07583 to
0.01558 in median scene-linear luminance. The chalkboard remained dark
(0.01074 to 0.01109 for `[223,116,280,134]`). The two no-bake Sunlit Trail
shadow-test PNGs were byte-identical before and after the room changes.
