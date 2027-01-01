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

## Sponza path-traced reference

Copy `sponza-baked.json` to `match.json` in the capture directory. Keep the
licensed GLB there as `sponza.glb`. The same Cycles harness accepts either
native coordinates or authored Blender coordinates. The conversion of falloff
to a Cycles spotlight uses the cosine start and end of the authored cone.
Emitter integration, the Rust3D finite-range window, and the background
response are still different from Cycles.

```sh
CLASSROOM_WORKDIR="$PWD" CYCLES_ASSET="$PWD/sponza.glb" \
  CYCLES_MATCH="$PWD/match.json" CYCLES_SPP=96 CYCLES_LINEAR=1 \
  CYCLES_OUTPUT=cycles-linear blender -b --python-exit-code 3 \
  -P /absolute/rust3d/tools/classroom-comparison/render_cycles.py
```

Write the three native captures into `direct/`, `prior/`, and `latest/`.
Their JSON configurations must be `match-direct.json`, `match-prior.json`,
and `match-latest.json`. Use the no-bake and current-bake presets, and set
`room_bake.prior_spatial=true` only in the prior variant. Source geometry,
camera samples and light setup are shared. Then run:

```sh
python /absolute/rust3d/tools/environment-lighting/compare_atrium.py "$PWD" proof
```

The comparator locks a single linear gain to the bright floor in the first
direct-only Rust3D view, then applies it to both views and all native variants.
It reports the floor separately from the galleries and far wall. An optional
Cycles ablation (`CYCLES_FRAMES=1 CYCLES_DIFFUSE_BOUNCES=0` with a fresh
output folder) measures the sensitivity to diffuse bounces inside the same
offline renderer; pass that folder with `--no-diffuse-reference`. Direct and
glossy lighting are still on in that ablation.

### Recorded result

The [registered Sponza result](sponza-reference-results.json) uses the pinned
asset, two matched camera poses, Cycles CPU at a 96-sample budget with OIDN,
and native software Vulkan. Mean display RGB deviation across the two views
was 12.34 codes without a room bake, 12.31 with the prior bake, and 11.19 with
the normal-aware bake. The comparison rejects mismatched camera/lens/light
inputs. It does not validate performance or full photometric equivalence.

The darker bake is closer in the right gallery and far wall samples, while
the left patch lacks light. At the second pose, disabling diffuse bounces in
Cycles dropped the right-gallery median from 0.002395 to 0.000310 in linear
luma. The latest native bake's right-gallery patch was still about 1.5×
that of the full Cycles reference. More global fill is therefore not the
appropriate lever; resolve diffuse distribution by surface and position.

## Experimental receiver-visibility comparison

To preserve the earlier Sponza reference, pass
`room_bake.disable_probe_visibility=true` in the matched native capture
configuration. To evaluate the new grid, set `compare_visibility=true` at
the top level instead and leave that disable flag absent. The native capture
renders the same bake twice: the full visibility grid and the identical
SH, origins and reflection cube with the visibility grid removed
(`native/no-probe-visibility/`). Use the same match JSON for Cycles.

The new option is off by default in saved editor scenes. A real-time
renderer cannot infer visibility from probe position alone; the bounded
static grid is an approximation rather than dynamic global illumination.

Use `compare_visibility.py` with the fixed display gains from prior reference
registrations, two poses per environment, and the native linear and Cycles
float32 files in their respective directories. For example:

```sh
python tools/environment-lighting/compare_visibility.py /tmp/visibility-proof \
  --case Sponza /absolute/sponza/sponza.glb /absolute/sponza 0.62 1.841397 \
  --case Classroom /absolute/classroom/classroom-shared.glb /absolute/classroom 0.408467 1.0
```

Inspect both the whole-frame RGB deviation and actual aligned views; lower
numbers do not imply all materials or local shadows improved. The controlled
divider proof tests static visibility independently of scene matching.

### Recorded static visibility result

[Run data](visibility-results.json) includes the two inputs and the matched
geometry, camera and lighting configurations. Native Vulkan software
rendering, Cycles CPU at 96 spp with OIDN. Overall mean absolute display
RGB code difference over both poses: Classroom 12.785 to 12.759; Sponza
11.186 to 11.236. The differences are mixed and too small to establish a
general visual improvement. In the controlled divider shader test, the
dark receiver's red code dropped from 110 to 37 while the lit receiver went
from 203 to 222. The new option therefore remains experimental and default
off. Coarse cells cannot replace higher-resolution visibility, local
lightmap transport or dynamic GI. No P1000 performance measurement was made.
398 standard tests passed, plus the targeted native visibility, smooth
spatial blend and UI save/reopen checks.

## Hard spotlight filter A/B (Windows/P1000)

Run the existing native import/capture test with the two
spot-filter configuration JSON files in this folder. It captures both current
and legacy shadow-filter shader variants with identical illumination, geometry,
camera and 4x MSAA. The optional comparison rejects nonzero source radius.

- **Classroom:** Christophe Seux's CC0 official [Blender demo](https://www.blender.org/download/demo-files/),
  earlier portable GLB from the Classroom lookdev project: 606,026 triangles,
  76 materials, 42 base-color maps, no normal maps. The exact local witness
  GLB SHA-256 is 624c0cd5846a21b528f337e4f833bc18f22759e2a59b10e7060434cf8a153227.
- **Sponza:** [Radiance conversion](https://radiance.typeshade.dev/examples/sponza/),
  [pinned GLB](https://raw.githubusercontent.com/typeshade/radiance/e2ab19e74fe90418cfec2ad414a3b2caa202d0d6/site/public/assets/sponza.glb),
  credit Marko Dabrovic / Frank Meinl / Crytek, CC BY 3.0 per
  [source license](https://raw.githubusercontent.com/typeshade/radiance/e2ab19e74fe90418cfec2ad414a3b2caa202d0d6/site/public/assets/LICENSES.md).
  SHA-256 581b0eb4817fb92223412f1be15a39557c115d6555c099ce7f114885fce7f5bd.
  227,326 triangles, 22 materials; simplified untextured variant.

For each case set RUST3D_CLASSROOM_GLB to the external asset, RUST3D_CLASSROOM_MATCH
to the appropriate spot-filter JSON configuration, and RUST3D_CLASSROOM_OUT to
a fresh output directory. Run:

    cargo test --locked native_classroom_motion_capture -- --ignored --nocapture

Then run (NumPy required):

    python tools/environment-lighting/compare_spot_filter.py --case Classroom <classroom-output> --case Sponza <sponza-output>

The controlled linear-coverage regression is:

    cargo test --locked fractional_spot_filter_smooths_wall_and_sloped_receiver_shadows -- --ignored --nocapture

Recorded data: [spot-filter-results.json](spot-filter-results.json).
This is a matched shader A/B, not a Cycles ground-truth test, scene-wide accuracy
score, or hardware frame-rate claim.
## Soft spotlight blocker A/B (Windows/P1000)

Repeat the native capture instructions above with
`soft-blockers-classroom.json` and `soft-blockers-sponza.json` (same GLBs,
same two endpoints; 12 evenly interpolated camera positions, 0.2 m source
radius). `compare_soft_blockers` compares only fractional blocker search:
both variants retain fractional final PCF at Cinematic. The native capture
writes the legacy variant under `legacy-soft-blockers/`. Run the same
`compare_spot_filter.py` audit; it recognizes the new metadata and rejects
identical or nonfinite output. [Recorded differences](soft-blocker-results.json).

For a controlled temporal shadow-edge profile and contact preservation:

    cargo test --locked cinematic_fractional_blockers_smooth_mixed_depth_penumbra -- --ignored --nocapture
    cargo test --locked moving_slope_box_and_rail_shadows -- --ignored --nocapture

Tested on Quadro P1000 Vulkan 582.99. At 121 camera positions across
overlapping cast shadows, the max adjacent brightness-code step fell
31 -> 29 and the sum of absolute second differences fell 180 -> 160.
Lower-tier captures matched. Slope/rail test at 48 camera poses measured
1.92 mm max adjacent centre drift and 3.67 mm max absolute centre offset.
The imported environment data represent visible shader changes, not temporal
error metrics or reference accuracy. No full-scene GPU FPS claim.

## Extended diffuse transport A/B

The two `extended-bounces-*.json` match files compare the existing
two-surface bake and experimental four-surface path using the same
camera, GLB, room bounds, lights, spatial placement and display settings.
Set RUST3D_CLASSROOM_GLB, RUST3D_CLASSROOM_MATCH and RUST3D_CLASSROOM_OUT
as in the earlier native tests; the new `compare_extended_bounces` flag
writes `legacy-transport/` alongside the candidate. Probe visibility is
disabled for both to isolate transport depth. For a quantitative
finite-depth energy and leakage reference:

    cargo test --locked extended_diffuse_matches_emissive_cavity_series_and_sealed_room -- --nocapture

The imported environments use the same assets and hashes documented
above. To compare to an offline reference, run the existing
`tools/classroom-comparison/render_cycles.py` with the respective match
config, CYCLES_LINEAR=1, CYCLES_SPP=96 and CYCLES_DIFFUSE_BOUNCES=4.
Keep the prior Sponza display gains 0.62 (native) and 1.841397 (Cycles).
For Classroom, use the separate no-diffuse Cycles view 0 and the matching
direct-only native frame from the prior soft-blocker comparison.
`compare_extended_bounces.py` uses a single direct-only shared bright-pixel
gain for both Classroom transport depths, then measures mean absolute
display-code error against the full reference; do not fit the two bounce
variants independently. Both metrics remain approximate because direct
lighting units, light source size and material models differ.

The matched Cycles comparison was completed on Quadro P1000 Vulkan (582.99),
with the exact shared GLBs, two camera views each, 480x270 / 4x MSAA,
fixed gains across bake variants and a Blender Cycles CPU 96 spp four-diffuse-
bounce OIDN reference. Mean absolute displayed RGB-code error fell from
11.1957 to 11.0747 in Sponza (1.08%) and from 13.3394 to 12.9908 in Classroom
(2.61%). The debug CPU bake times were 69.08 s -> 210.12 s (Sponza) and
42.32 s -> 109.23 s (Classroom). This is a modest measured improvement,
not proof of physically identical light transport. Keep the feature
experimental because coarse probe spatial resolution and approximate
material/light sampling remain.
[Recorded numerical results](extended-bounce-results.json).

## Static reflection depth A/B

Run the existing native capture test with `reflection-depth-classroom.json`
and `reflection-depth-sponza.json` using the documented shared GLBs.
Both configs capture a single centre probe with two-surface transport and
depth enabled. The `compare_reflection_depth` flag writes a box-only
variant from exactly the same radiance and depth data with only the runtime
depth flag disabled. Use `compare_reflection_depth.py` with the recorded
Cycles frames and fixed display gains from the four-surface comparison.
The untextured Sponza conversion has roughness 0.85 everywhere and provides
a negative control: frames should be byte identical. Classroom exercises
glossy dielectrics. These comparisons are not ground-truth depth or
reflection calibrations.

Controlled native verification:

    cargo test --locked depth_corrected_room_probe_recovers_offscreen_reflection -- --ignored --nocapture
    cargo test --locked depth_room_cache_preserves_mixed_legacy_and_depth_flags -- --nocapture

The first test checks reflection of an analytically located, completely
offscreen card on two mirror orientations at three camera poses each,
including the SSR fallback and roughness cutoff.

Imported geometry A/B on Quadro P1000 Vulkan, 480x270 / 4x MSAA,
two registered views, identical single-centre/two-surface probes:
Classroom changed 9,831 and 12,737 pixels of 129,600, with mean absolute
display RGB-code error versus the fixed-gain Cycles reference decreasing
13.1081 -> 13.0085 (0.76%). This is a small measured improvement, not
physical equivalence; the reference uses different light transport.
Rough-only Sponza (all material roughness 0.85) was exactly unchanged
in both captures, confirming the roughness bypass on a real mesh.
No changes to asset geometry, material settings, lights or exposure.
Debug CPU centre bakes took 18.88 s (Classroom) and 28.51 s (Sponza).
The v5 disk format adds at most 1,800 bytes per room relative to v1
(or four bytes relative to v4) because it includes prior optional slots;
GPU radiance payload and uniform size are unchanged.
[Exact two-environment result](reflection-depth-results.json).

Set the optional `RUST3D_DEPTH_REFLECTION_QA` environment variable to a fresh
output directory to retain all twelve native linear RGBA16F mirror witness
frames (240x135) for before/after visual inspection.

## Reflection resolution comparison

The prior reflection depth result records the original 32px depth cube
from commit 139a0e2. New high-detail depth bakes use 64px glossy resolution
and a separate original 32px diffuse centre capture. The
`reflection-resolution-classroom.json` and `reflection-resolution-sponza.json`
configs enable high detail; the old reflection-depth configs keep 32px. Use a distinct
output directory for each asset (`classroom-reflection-depth64-diffuse32`
and `sponza-reflection-depth64-diffuse32`). The previous capture is the
32px baseline; within the 64px A/B, rough-only Sponza must still produce
identical box and depth-flag variants.

The optional RUST3D_DEPTH_REFLECTION_QA output now also writes the
32px comparison frames and independent binary analytic coverage masks.
Run the same native offscreen regression with a new output folder,
then use `compare_reflection_resolution.py --base <capture-root>
--witness <fresh-witness-folder> --output <report.json>`. The audit
uses the same fixed display gains and Cycles references, and computes
linear-red-threshold silhouette intersection/union and mismatch counts.
No new or modified scene assets.

Final high-detail comparison: 10,208 -> 4,736 mask errors. The real-scene
overall fixed-gain reference error was mixed (Classroom 13.0085 -> 13.2280;
Sponza 17.4330 -> 17.4292), so high detail is opt-in, not the 32px default.
[Recorded results](reflection-resolution-results.json).

## Dense spotlight sources and dim-light diagnostics

Use the Sponza GLB above with `spot-bounce-sponza.json` or the original
[Khronos PlaysetLightTest GLB](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/PlaysetLightTest)
(SHA-256 `69bce5a89553139d0cb804213929009689178e977ec3839f7bf08d235d612371`)
with `spot-bounce-playset.json`. Mesh import reports embedded lights; the
test uses its own single spotlight rather than the embedded lights.

Set RUST3D_CLASSROOM_GLB, RUST3D_CLASSROOM_MATCH and RUST3D_CLASSROOM_OUT
to absolute paths; use a fresh output folder for each test. The two
capture modes below have distinct purposes.

    cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_spot_sources.py <capture> [--baseline <previous>]

For the regular `compare_spot_bounce` mode, the optional baseline must use
the same inputs, resolution and backend. It checks every legacy output,
including the 12-pose sequences. Absolute second differences include
parallax and cannot by themselves establish image quality.

For a **linear audit**, copy the JSON, use 160×90, set
`compare_spot_bounce` to false and `audit_spot_linear` to true. Set
`light.watts` to 5 for dim Playset, 50 for bright Playset and 550 for
dim Sponza. Run the same cargo command for each, then:

    python tools/environment-lighting/compare_spot_linear.py <capture>

This compares four-sample RGBA16F shutter accumulators at strength 0, 0.25
and 0.25 dense. Each pixel is divided by its accumulated sample weight.
The same shutter is read after display conversion. This is not a raw
EXR capture (raw excludes the effect). The separate 32× preview is a
single-sample diagnostic and is not subtracted from movie frames. The
regular test's >2-code SDR visibility requirement remains unchanged.

## Matched camera-motion residuals

Use the same GLBs as the linear audit and **fresh output folders**.
Take the two endpoint poses in each spot-bounce JSON and generate eight
camera positions by linear interpolation of eye and target at i/7, for
i = 0…7. Append the first pose as a ninth sample, not a duplicate of
the last. Keep up and FOV unchanged. Use 160×90 with audit_spot_linear
true and compare_spot_bounce false. Use power input 5 (Playset) or 1800
(Sponza). Set the three capture paths as above and run:

    RUST3D_SPOT_SEQUENCE=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_spot_motion.py <capture>

The flag is checked by presence; unset it after testing. Also set
RUST3D_SPOT_PLATE for an optional 800×450 matched Lit and 32× inspection
pair at the first pose. These single viewport images are separate from
the quantitative four-sample shutter comparison.

The 4-sample movie path renders legacy and repaired half-resolution receiver
grids plus a full-resolution reference, all using the same dense source
samples. Report mean absolute error both directly and after differencing
the per-frame residual against full resolution. This subtracts motion
shared with the reference; it does not measure aliasing shared by all
three paths. Replaying the first pose must recover the same RGB in each
mode. The final return frame does not enter motion scores.

### Reflected-light distance

In the matched camera-motion test above, set `spot_bounce_reach` at the
top level of the JSON to 24 for the long-distance run. Omit it for the
8 m control. Keep the first three poses and append the first again.
With RUST3D_SPOT_PLATE present, compare lit.rgba8 (800×450 sRGB RGBA8)
for normal exposure and bounce.rgba8 only for the 32× diagnostic. Use
the same power in both runs. For Sponza, report ordinary RGB code means
at x=355:445, y=135:270 for the far wall and x=343:457, y=365:436 for
the foreground floor (zero-based, exclusive upper bounds). The small
Playset scene should not depend on extending the cutoff past 8 m.

## Secondary spotlight transport

Use the reflected-distance setup above at 24 m reach with the same four
poses (0/7, 1/7, 2/7 and 0/7). Use 160×90, 4× MSAA, 4 movie samples,
0.25 strength, dense sources and half-resolution receivers. Set the three
RUST3D_CLASSROOM paths as above, and leave RUST3D_SPOT_SEQUENCE unset.

    RUST3D_SPOT_RELAY=1 RUST3D_SPOT_PLATE=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_spot_relay.py <capture> <match.json>

Compare one and two bounces under identical lighting. The script checks
finite linear values, return-to-first-pose repeatability and presence of
a positive linear increment. Single-pose Lit and 32× views are optional;
their 800×450 channel codes are distinct from shutter data. A nonzero
delta alone is not proof of accuracy.

## Baked sky visibility

Use the same external Sponza and Playset GLBs. Start with each
spot-bounce preset. Set width to 320, height to 180, world_strength to
0.5, compare_spot_bounce to false, and append a copy of the first camera
after the second. Set room_bake to a single probe with sky_strength 0.5
and spatial_diffuse false. Use centre [0, 6.2, 0] and half
[14.93, 6.24, 9.18] for Sponza, centre [0, 0.45, 0] and half [1, 0.5, 1]
for Playset. Set the three RUST3D_CLASSROOM paths as above.

    RUST3D_SKY_VISIBILITY=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_sky_visibility.py <capture> <match.json>

The fixture omits direct lights, holds materials (including emission),
camera, probe resolution and exposure fixed, and varies only the first
surface's skylight integration. Each path renders two poses and repeats
the opening pose. In a fresh output directory compare three estimators:
`legacy` (shared local rays), `projected` (one fixed 32-ray disk), and
`interleaved` (current production, 32 rays per texel with 16 phases).
All three are measured against `reference`, a separate 256-direction
cosine-disk check in the same baker, **not** a path-traced reference.
Older captures with no interleaved files still yield two rows; require
all three rows for a new run. Errors shared with the reference, such as low
probe density, are outside the comparison.

## CPU room bake parity and timing

Use the scene inputs, two camera poses plus opening repeat, size, sky and
room dimensions from [Baked sky visibility](#baked-sky-visibility), but
**unset** `RUST3D_SKY_VISIBILITY` to keep the original spotlights active.
Set `isolate_lighting: true` and `room_bake.spatial_diffuse: true` on both.
Use default 32px reflections without depth on Sponza; set
`room_bake.reflection_depth` and `room_bake.high_detail_reflections` true
on Playset. Run the native capture with the same adapter, compilation
profile and JSON, writing to a new output directory each time.

    RUST3D_AUDIT_ROOM_CACHE=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1

The capture writes a test-only `audit.re5cache` with a fixed zero key
after printing `Room bake took`. Never install it into a project. For
comparisons to 875eade, backport **only** the cache dump in
`src/classroom_motion_tests.rs`. Compare all four lighting variants and
the full cache, not just the visible camera pixels. Example from the
directory containing the before and after captures for one scene:

```python
from pathlib import Path
a, b = Path("before"), Path("after")
assert (a / "audit.re5cache").read_bytes() == (b / "audit.re5cache").read_bytes()
for variant in ("", "no-spotlight", "no-baked-diffuse", "no-room-reflections"):
    frames = [(a / variant / f"{i:04}.rgba16f").read_bytes() for i in range(3)]
    assert frames[0] == frames[2] and frames[0] != frames[1]
    for i, frame in enumerate(frames):
        assert len(frame) == 320 * 180 * 8
        assert frame == (b / variant / f"{i:04}.rgba16f").read_bytes()
```

Use the logged CPU bake interval, not the test duration (which includes
viewport startup, shader compilation, rendering and readback). Keep
other build and benchmark jobs idle during timed runs.

## Local diffuse bounce sampling

Starting from each spot-bounce preset, keep the original spot, materials
and world strength. Set 320×180, `compare_spot_bounce: false`, append a
copy of the opening pose after the second and use the room dimensions
in [Baked sky visibility](#baked-sky-visibility). Set `sky_strength: 0`
and `spatial_diffuse: false` inside `room_bake`. Leave extra bounces and
depth correction off. Set the same three RUST3D_CLASSROOM paths with a
fresh output folder for each asset, without RUST3D_SKY_VISIBILITY.

    RUST3D_LOCAL_BOUNCE_AUDIT=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_sky_visibility.py --local <capture> <match.json>

Compare the old fixed 16-ray disk, current 16-ray tiled pattern and
a 128-ray golden-angle disk. The full linear render includes diffuse
and glossy probe response. The comparison varies only the local gather;
the separate sky audit holds local/emissive sampling at its original
fixed pattern for all paths. Both checks share Rust3D geometry, light
transport, probe placement and material approximations with their own
references. Neither measures perceptual realism or a match to Cycles.

### Material-aware bounce check

Run the local diffuse test above. For Playset, repeat in a fresh
directory with **both** `RUST3D_LOCAL_BOUNCE_AUDIT=1` and
`RUST3D_LOCAL_DENSE_CHECK=1`. The latter changes only the test reference
to 1,024 golden-angle rays per hit; the fixed and tiled captures should
still be byte-identical to their respective 128-reference-run counterparts.
The test may take longer. Leave the dense switch unset for the Sponza
negative control, which has no packed metallic-roughness maps.

To measure the material correction itself, save the two tiled captures
from 698862e before changing builds, then compare both builds' tiled
captures to **the same corrected** Playset 1,024-ray reference.
Do not compare error values that use different material models as
their respective targets. For example, using NumPy and fresh directories:

```python
from pathlib import Path
import numpy as np

def rgb(folder, variant):
    return np.stack([
        np.fromfile(Path(folder) / f"{i:04}-{variant}.rgba16f", "<f2")
          .reshape(180, 320, 4)[..., :3].astype(np.float64)
        for i in range(2)
    ])

target = rgb("mapped-playset", "reference")
for folder in ("local-playset", "mapped-playset"):
    error = rgb(folder, "tiled") - target
    print(folder, np.abs(error).mean(), np.abs(error).max())
```

The historical `local-bounce-results.json` used scalar-only metalness.
See [the material-aware results](metallic-bounce-results.json) for the
new baseline. Those historical tests used nearest texels in the CPU baker, not the
viewport's derivative-based filtering. The controlled material test
`diffuse_transport_uses_linear_metallic_blue_and_its_own_coordinates`
also checks partial metals and untextured fallback without relying on
a reference rendered by the same code.

## Guided emissive bounce

Use [Local diffuse bounce sampling](#local-diffuse-bounce-sampling)
with the [denser reference](#material-aware-bounce-check) enabled on
Playset only. The new `guided` capture uses the production baker, and
`tiled` retains the previous disk-only path. The reference path does
not use guided rays. Use a new output directory; the script accepts
old captures but fails if only some guided frames are present.

    python tools/environment-lighting/compare_sky_visibility.py --local <capture> <match.json>
    cargo test --locked room_light::trace::emission::tests -- --nocapture

Sponza has no eligible emitter: compare all three `guided` files
byte-for-byte to `tiled`. Check that the old fixed and tiled results
are still identical to metallic-bounce-results.json at matching ray
counts. The independent analytic tests use an unobstructed square of
half-width h one unit above a parallel receiver, with exact normalized
irradiance 4t atan(t)/π where t = h / sqrt(1 + h²). They also test a
solid blocker, alpha rejection, the wrong hemisphere and the room limit.

## Room texture filtering

Use the inputs and settings in [Local diffuse bounce sampling](#local-diffuse-bounce-sampling),
but unset the other RUST3D audit flags and enable `RUST3D_ROOM_FILTER_AUDIT=1`
instead. The CPU-only comparison copy disables magnification filtering on
base colour, metallic-roughness and emission textures. Both captures use
the same unmodified GPU mesh, current guided emitter sampling, room
bounds, spotlight, camera and exposure. Use a fresh output directory.

    RUST3D_ROOM_FILTER_AUDIT=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    cargo test --locked native_baker_matches_unlit_viewport_samples -- --ignored --nocapture --test-threads=1

Compare `0000-nearest.rgba16f` with `0000-guided.rgba16f` and repeat
for frame 1. Frame 2 must match the opening pose for each method. Sponza
(no textures) should be byte-identical across methods. Playset should
change because the authored textures use linear magnification. Frame
differences alone do not establish improved accuracy: the second test
uses the native unlit GPU material as an independent check on 15 UV and
address-mode cases at mip zero. Compare the centre pixel before display
grading. Tests for packed blue, cutout alpha and emissive RGB run in
the ordinary Rust suite.

### Receiver-side visibility

Use the [baked sky visibility](#baked-sky-visibility) 320×180 Sponza and
Playset setups with two poses plus the first repeated. Set both sky
strengths to 0.5, `room_bake.spatial_diffuse`, `compare_visibility` and
`isolate_lighting` to true; do not enable reflection depth, secondary
spotlight controls, or the sky-only audit. Run each scene in separate
output directories with the same settings before and after the change.

    cargo test --locked native_probe_visibility_rejects_a_blocked_bright_sample -- --ignored --nocapture
    RUST3D_AUDIT_RECEIVER_VISIBILITY=1 RUST3D_AUDIT_ROOM_CACHE=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1

The first check compares both sides of an opaque wall to same-side-only
lighting at three positions. It also checks a partially obstructed case
where a cell above the wall can see the bright side. Reproduce the first
leak with the 3e376c2 viewport shader and the mixed-cell leak with the
b3569c6 shader. For the second check, set the GLB, match and output
variables as for the other captures. The optional CPU diagnostic samples
4,096 directions each from the volume centre and a second origin offset
by (0.07, −0.05, 0.11) times the half-extents. It skips misses, then
traces from each hit offset 4 mm along the facing normal to each probe.
Compare the raw trilinear, receiver-sided and refined estimates against
these binary rays before final probe weighting, fallback, SH evaluation
or tone mapping. Keep the two origins and the blocked/visible classes
separate: a lower average can hide worse leakage.
Divide each printed error sum by its corresponding class count; for
overall MAE divide the sum of both errors by the total link count.
This is not a path-traced reference or an image-quality score.

Check for finite linear frames, exact repeat poses, identical cache bytes
and unchanged `no-probe-visibility` and `no-baked-diffuse` controls.

### Probe grid resolution

Use the [receiver-side visibility](#receiver-side-visibility) inputs above.
For an A/B, run the native capture once with `RUST3D_LEGACY_ROOM_GRID=1`
and again with it **unset**. The override is test-only; keep both audit
variables on. Use separate output directories. The first run uses an
8³ grid and the legacy addressing mode. The other uses 16×8×16. Compare the
**refined** columns at each origin; raw and sided are older interpolation
rules, not different grid sizes. Keep the blocked and visible subsets
separate. The grid only affects visibility, so the coefficients, probe
positions, reflection data, and captures with probe visibility or baked
diffuse removed should not change.

The ordinary test `fine_visibility_resolves_a_thin_opening_between_legacy_cells`
traces through a 25 mm slot at a known alignment and repeats with the
opening sealed. This tests an example missed by the old spacing, not a
minimum feature size. The native divider check also switches between the
two GPU layouts, with a single bright cell in a non-cubic room.

### Sub-cell receiver horizon

Compare the same fine grid against e6ef1f2 with the audit variables above.
The refined column now includes the fine-grid horizon. The mixed-receiver
line also compares the mean share of normalized interpolation weight
assigned to blocked probes. Revision 939ca0c reports before and after the horizon; newer
runs compare the horizon alone to the horizon with front recovery. It uses geometric
normals for both facing and visibility, including the shader's reserve and
fallback, with no normal maps or SH evaluation. It excludes receivers with
all eight probes visible or all eight blocked, because redistribution cannot
change their blocked share. This is not a brightness or image error metric.

In the native divider test, the unresolved case gives both layouts fully
open masks on purpose. The divider is still opaque: this isolates the
shader response when the grid misses the occluder. Subtract the same-side
reference from the red channel in linear space. Also check the isolated
aperture, mixed visibility and sealed divider; a global reduction in
illumination is not a fix.

### Front-facing path recovery

Use 939ca0c as the baseline with both visibility audits enabled. Set
RUST3D_AUDIT_EXTRA_ORIGIN=1 on the candidate to add a third origin at
(-0.20, 0.02, -0.23) times the half-extents relative to the room centre.
Compare the first two origins with the baseline as before. For the third,
the mixed-receiver line at revision 349a97e reports the mean fraction of
blocked probe weight for both algorithms in one pass. Each origin uses 4,096 directions;
exclude misses, pool errors using their class counts and keep the third
origin separate. These are probe-space rays, not movie camera placements.

The divider fixture also gives one bright front probe either one or three
of four neighbouring YZ quadrants. The 97x65 frame places its centre
pixel exactly on the split at either grid resolution. Check that the
one-quadrant result falls, the three-quadrant result rises, and the
rear-leak and isolated aperture checks still pass.

### Single clear probe outside the interpolation region

Run the same four-frame receiver audit with all three origins, as in
[front-facing recovery](#front-facing-path-recovery). The current
`[front, reserve]` pair compares the previous and new fallback in one pass.
Both use identical masks and weight curves. Only receivers with a mix of
traced visible and occluded links enter this metric. Pool per-origin
means by mixed receiver count. Affected means an absolute change above
1e-6 in the share given to occluded probes; worsened is the subset where
that share increased. These samples are not image pixels or independent
ground-truth lighting measurements.

In `native_probe_visibility_rejects_a_blocked_bright_sample`, put the
receiver beyond the nearest probes with exactly one clear link to the
far side of the grid. Constant masks and a fully front-facing visible
probe make the legacy grid a control for the previous fallback. Check
both a bright and a dark remote probe against a same-side reference.
A constant zero mask must retain the old behaviour. Compare raw linear
captures with identical inputs and camera poses; require byte-identical
bakes and no changes in either no-probe-visibility or no-baked-diffuse.

### Moving MSAA room edges

Use the receiver-side visibility scenes at 480x270. Keep the baked room
and light setup identical. Linearly interpolate eye, target and up from
the first to the second pose with t = i/12 for i=0..12, then append the
original first pose as a return check. Enable `isolate_lighting`, disable
other comparison switches, and use a separate output folder per scene.
With RUST3D_CLASSROOM_GLB, RUST3D_CLASSROOM_MATCH and RUST3D_CLASSROOM_OUT
set as for the other matched shots, run:

    RUST3D_ROOM_EDGE_AUDIT=1 RUST3D_AUDIT_ROOM_CACHE=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_room_edges.py "$RUST3D_CLASSROOM_OUT"
    python tools/environment-lighting/test_room_edges.py

The native run uses the same mesh, probes, lights, projection, 4x coverage
and linear HDR output in all three variants. The root is the shipping
centroid shader; center/ changes the room coordinate back to pixel centre.
The sample/ diagnostic asks for [per-sample interpolation](https://www.w3.org/TR/WGSL/#interpolation)
of that coordinate only. It may cost more and is not enabled in the editor.
Each variant also renders with room diffuse coefficients zeroed. The
volume is still present: crossing its edge can change whether a pixel
receives global ambient even in the zero-coefficient control.

The script subtracts each variant's control from its full frame, then
compares those contributions to the sample variant. Temporal MAE is
mean absolute change in that signed residual over consecutive frames.
This discounts real camera motion; it does not measure absolute accuracy
against a path tracer. Inspect peak errors and improved steps as well as
the mean. The byte-exact return is checked but not scored. For a separate
partial-coverage check run the native two_room_native_bounce test on a
4x-capable adapter.

### Projected reflection stride audit

Use the pinned Sponza and PlaysetLightTest GLBs listed above. For each
asset, set RUST3D_CLASSROOM_GLB and RUST3D_CLASSROOM_OUT (a fresh
directory). Generate the match files from this directory:

```python
import json
from pathlib import Path

for name, preset in [('sponza','screen-space-sponza'), ('playset','spot-bounce-playset')]:
    scene = json.loads(Path(preset + '.json').read_text())
    scene.update(width=480, height=270, compare_screen_space=False, compare_spot_bounce=False)
    a, b = scene['frames']
    scene['frames'] = [
        dict(a, **{key: [x + (y-x) * i / 5 for x,y in zip(a[key], b[key])]
                   for key in ('eye','target')}) for i in range(6)
    ]
    watts = scene['light']['watts']
    for label, scale in [('normal',1), ('dim',0.1)]:
        scene['light']['watts'] = watts * scale
        Path(f'{name}-{label}.json').write_text(json.dumps(scene))
```

Set RUST3D_CLASSROOM_MATCH to the absolute path of each generated JSON
in turn. From the repository root:

    RUST3D_SSR_AUDIT=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1

The stock frame is for inspection only. The audit temporarily sets lit,
non-blended materials to metallic 0.45 and roughness 0.14 and removes
the packed metallic/roughness map. Otherwise Sponza's uniform 0.85
roughness would exclude it from the test. Source files are not changed.
The three RGBA8 series use identical materials, lighting and camera:
old (single depth test per interval), new (adaptive), dense (up to
24 depth tests per interval, half-pixel target). Compare RMS of the
display RGB error and of consecutive differences in that error. Alpha
is opaque. A separate check requires exact preview/single-sample movie
equality for the new path. Dense is a sampling reference for the same
screen-space algorithm, not a ray-traced or full-scene reference.

### Isolated reflection support audit

Use the six-pose normal and dim matches above, 480×270 with 4× MSAA.
The same temporary material overrides apply, not changes to the assets.
PlaysetLightTest © 2024 Inter IKEA Systems B.V. ([source and terms](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/PlaysetLightTest),
[CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/)).
These external fixtures and rendered images are not part of the engine.

Set the same three RUST3D_CLASSROOM paths and use a fresh output folder
for each run. Set RUST3D_SSR_SUPPORT=1 for Playset, or use the literal
value control for Sponza (the unchanged-output check).

    RUST3D_SSR_AUDIT=1 RUST3D_SSR_SUPPORT=1 cargo test --locked native_classroom_motion_capture -- --ignored --nocapture --test-threads=1
    python tools/environment-lighting/compare_ssr_support.py "$RUST3D_CLASSROOM_OUT" "$RUST3D_CLASSROOM_MATCH"
    python tools/environment-lighting/test_ssr_support.py

Budget 3 in the test override bypasses only isolated-hit weighting.
All candidates retain adaptive ray steps. The audit subtracts matched
SSR-off images from the display output. Compare the resulting signed
RGB differences to those from the previous method with four jittered
movie samples (also with its own SSR-off control). A spike is a positive
maximum-channel difference ≥16 codes and ≥12 above all eight neighbours;
the outer pixel border is excluded. Count across the six poses. Also
check for lost signal and RMS error. This is not a test against full
ray tracing, and an isolated bright response can be correct.

## Fixed-exposure source power comparison

Use fresh external directories. Supply the pinned Sponza mesh above as
`sponza.glb`, [shared Classroom](../classroom-comparison/README.md) as
`classroom.glb`, and optionally the Khronos
[PlaysetLightTest](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/main/Models/PlaysetLightTest)
binary as `playset.glb` (Inter IKEA Systems B.V., CC BY-NC-SA 4.0).
Use Blender 4.3.2, a Vulkan adapter, NumPy, scikit-image and NVIDIA's
[flip-evaluator](https://github.com/NVlabs/flip) 1.7. No assets are distributed here.

    python tools/environment-lighting/run_source_power.py /absolute/work sponza classroom playset
    python tools/environment-lighting/compare_source_power.py /absolute/work sponza classroom playset

Each case uses two 480×270 camera views. Cycles uses 256 fixed samples
per pixel (128 for Classroom), no denoising, five maximum bounces, fixed
seed, and only the shared world, mesh emission and authored spot. Rust3D
uses 4× MSAA and the same spot settings, with a spatial room bake on
Sponza and Classroom, no room bake on Playset. Do not enable audit
environment variables. The two Rust3D runs differ only in the lamp power
conversion applied to live and baked lighting. The historic conversion
was a test convention, not how all existing scenes were lit.

Compare full linear plates after a common Standard sRGB transfer, clipped
to [0,1], no fitted gain or post-render registration. Report per-view
LDR-FLIP at 67 pixels per degree (lower is better), RGB SSIM (7×7 uniform
window) and PSNR (higher is better), plus unclipped linear MAE and fraction
of pixels over 1 in any channel. Average the two per-view scores per case.
These include differences in the visible background, finite light radius,
spot feather, materials, GI, shadow algorithms and reference sampling noise.
These are still-image diagnostics, not a temporal or hardware performance
test. Old results using a fitted exposure are not comparable.

## Close-up ambient occlusion (RN-04)

Use the pinned Sponza and PlaysetLightTest GLBs above. From the repo
root, run once with each pair of paths:

| RUST3D_CLASSROOM_GLB | RUST3D_CLASSROOM_MATCH (under tools/environment-lighting/) |
|---|---|
| sponza.glb | screen-space-sponza.json |
| playset.glb | spot-bounce-playset.json |

    cargo test --locked --bin rust3d native_ambient_scale_capture -- --ignored --nocapture

Optional: set RUST3D_AO_BASELINE_SHADER to a compatible earlier
src/shaders/viewport.wgsl to check that both AO-off images and the
default-radius image at each pose are identical. The test uses the
first two camera poses and clip planes, a sky light instead of the
preset spotlight, a 320×180 target, 4× MSAA on supported adapters,
no TAA, and the default AO intensity. It scales the model, camera,
clips and AO radius together by 1/42 while preserving framing.
Compare the positive per-channel difference between off and on.
The summed absolute change of that signal must stay below 10% of
the full-size sum. This is a scale-invariance check, not an offline
reference. It does not measure contact shadows from individual lights.

    cargo test --locked --bin rust3d macro_ambient_contacts -- --ignored --nocapture

The asset-free test checks 3 mm and 15 mm separations at 10 mm radius,
a flat receiver, zero radius and movie/preview agreement.

### Short direct contact shadows (RN-04)

Use the same two GLBs and camera presets as the AO scale check. To run
an A/B, export the older shader to a temporary file from commit 6a28577
and set RUST3D_CONTACT_BASELINE_SHADER to that path.

    cargo test --locked --bin rust3d native_contact_scale_capture -- --ignored --nocapture
    cargo test --locked --bin rust3d variable_penumbra_and_screen_contact_shadow_pixels -- --ignored --nocapture

The first check replaces AO with directional contact rays and a sky
fill, without shadow maps. The miniature is 1/25 scale, including
camera placement and clip planes. Contact reaches are 0.25 m and
0.01 m. Compare the display darkening at both scales, not the raw
beauty images. With the earlier shader supplied, both lengths set to
zero and the full-size 0.25 m control must match bit for bit. The
second check isolates short spotlight rays and a separate fill light.
