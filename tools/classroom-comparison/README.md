# Matched Classroom motion reference
This optional Blender-side benchmarking tool writes to an external work directory. It is not an engine feature and does not require Blender to build Rust3D.

1. Download [Classroom by Christophe Seux (CC0)](https://www.blender.org/download/demo-files/) from the [official mirror](https://download.blender.org/demo/test/classroom.zip). Unzip all files, leaving the linked libraries/textures next to the `classroom.blend` file.
2. Use Blender 4.3.2 and start export from the original Classroom `classroom.blend` (the file opens in its main scene and saved render camera). Set `CLASSROOM_WORKDIR` to a scratch directory for the GLB, metadata and frames; default is your working directory. Use a fresh directory for a new render so existing frames are not reused.

```sh
CLASSROOM_WORKDIR="/absolute/scratch/class-motion" blender -b /absolute/classroom/classroom.blend \
  -t 3 --python-exit-code 2 -P /path/to/rust3d/tools/classroom-comparison/export_shared.py
CLASSROOM_WORKDIR="/absolute/scratch/class-motion" CYCLES_THREADS=5 CYCLES_SPP=12 \
  blender -b -t 5 --python-exit-code 3 -P /path/to/rust3d/tools/classroom-comparison/render_cycles.py
```

Use the official Blender binary for the render (some distribution builds lack Open Image Denoise). `CYCLES_OUTPUT` changes the frame folder; `CYCLES_FRAMES` can restrict frame indexes with a comma-separated list. The default renders 480×270 PNGs, 48 frames at 16 fps, with 12 spp, fixed sampling seed and CPU OIDN using color/albedo/normals. Lens shift and motion blur are off. Stored clips are 0.05–55 m. The camera makes a parallel 0.68 m lateral truck using the original Blender camera orientation and 39.60° vertical FOV. Both renderers consume `classroom-shared.glb` and the camera/light inputs in `match.json`; Cycles does not render the original Blender-only materials separately. GLB translation realizes render-visible object and curve instances; inactive scenes and the synthetic exterior portal are stripped from the scene graph. The portable materials recover original image colors with simplified BRDF values. Original procedural layering, native glass, multiple scene lights and compositing are not preserved. This is a closely registered visual comparison, not proof of equivalent photometry, material support or temporal reconstruction.

## Rust3D and the comparison

With a native Vulkan adapter (software Vulkan is adequate for the benchmark),
run from the Rust3D checkout:

```sh
export RUST3D_CLASSROOM_GLB="$CLASSROOM_WORKDIR/classroom-shared.glb"
export RUST3D_CLASSROOM_MATCH="$CLASSROOM_WORKDIR/match.json"
export RUST3D_CLASSROOM_OUT="$CLASSROOM_WORKDIR/rust"
cargo test --locked native_classroom_motion_capture -- --ignored --nocapture
python3 tools/classroom-comparison/audit_shared_glb.py "$RUST3D_CLASSROOM_GLB"
python3 tools/classroom_motion_compare.py \
  --match "$RUST3D_CLASSROOM_MATCH" --shared-glb "$RUST3D_CLASSROOM_GLB" \
  --rust "$RUST3D_CLASSROOM_OUT" --cycles "$CLASSROOM_WORKDIR/cycles-oidn" \
  --out "$CLASSROOM_WORKDIR/comparison" --cycles-label "Cycles · CPU + OIDN"
```

The camera-space test also runs without a GPU. The repository's
`match-baseline.json` records all 48 camera samples for an auditable reference.
The Rust3D path writes linear RGBA16F before display, uses 4× MSAA, the 1024²
Cinematic spotlight and no AO, temporal accumulation, motion blur or tone
mapper. It uses a relative-power spotlight, inverse-square falloff and
constant sky fill in place of Cycles' path-traced bounce. Cone falloff, source
normalization and indirect lighting aren't equivalent. For display only, the
comparison script fits one fixed scale from the first-frame ceiling ROI and
applies it to every Rust3D image. Cycles uses Standard sRGB. Do not use the
display error as an engine-wide accuracy or motion-stability score.

The shared GLB in the controlled run hashed to
`df9d137bcac00131a4c64041d6a453e669bbd26f8fb747a5d04a7dd650f307c4`.
The scene graph holds 607,478 instanced triangles, 114 of which have zero area.
Rust3D imported exactly the 607,364 nonzero-area triangles and did not trim the
room. The shared materials are a portable translation with 45 albedo maps, not
a complete recreation of the source node graphs.

The comparison script needs Pillow and NumPy, and produces 48 full views
followed by a labeled 48-frame crop replay. Optional native silent VP9
encoding (no FFmpeg):

```sh
python3 tools/classroom_motion_y4m.py "$CLASSROOM_WORKDIR/comparison" 16 | \
  vpxenc --codec=vp9 --good --cpu-used=6 --threads=4 --row-mt=1 \
  --end-usage=q --cq-level=24 --passes=1 --webm --color-space=bt709 \
  -o "$CLASSROOM_WORKDIR/Classroom-Motion.webm" -
vpxdec --noblit --summary "$CLASSROOM_WORKDIR/Classroom-Motion.webm"
```


## Isolate angular beam falloff

For a Rust3D-only A/B, use the same GLB and camera samples and set only
`light.spot_inner_cone_deg` in a copy of `match.json`. Leave it absent for
the legacy beam. Use a new output directory and the same fixed exposure
for both. This setting does not affect the Cycles script. This checks the
beam's edge, not shadow penumbra or indirect illumination.

## Isolate skylight in the room bake

In a Rust3D-only A/B, keep the mesh, spot, camera, room geometry and display gain
fixed. Add `room_bake` to copies of `match.json` with the same axis-aligned
`centre` and `half` vectors in glTF coordinates. Vary only `sky_strength`
(0 for the existing room bake, a nonnegative relative strength for an upper
hemisphere). Capture into distinct output directories. This invokes the same
CPU room bake as the editor. It deliberately bypasses scene authoring and cache
serialization. Interior geometry that closes off all apertures can yield
identical lighting; don't increase global fill to hide that outcome.

For the spatial-bounce A/B, also hold `room_bake.sky_strength` fixed and vary
only `room_bake.spatial_diffuse` (false vs true). This isolates position-dependent
diffuse lighting from direct shadows and the unchanged reflection cube.

With `room_bake.spatial_diffuse` enabled, the benchmark-only
`room_bake.geometry_aware` flag switches between fixed and geometry-aware
placement. It defaults to true. The log reports unchanged, relocated, and
center-fallback counts. Compare at the same exposure with the same room,
lights and mesh; only the probe capture positions should change.

### Compare pre- and post-change bakes against Cycles

Use `compare_bakes.py` on captures that share the same GLB and registered
camera poses. Pass the selected indices from the full match file as
`--frames 0 24`, and put the native captures for those poses in slots
`0000`, `0001` within each variant directory. Render the reference with
`CYCLES_FRAMES=0,24` and preserve its original indices. Provide a JSON map
from visible feature names to normalized `[left, top, right, bottom]` boxes.
Pass each native configuration using `--variant LABEL FOLDER CAPTURE_MATCH`;
poses, lens and clip distances are validated against the reference order. Pass the
actual reference sample budget via `--cycles-spp`. Reuse a preselected `--gain` for every variant rather than independently
normalizing their brightness. The report stores the shared asset hash,
full-frame mean absolute error in display RGB codes and median luminance
in each named region. This isolates trends; it is not photometric validation
because both engines' light units, shading and shadow methods still differ.

The recorded [probe lighting comparison](probe-reference-results.json) uses
the same shared GLB in all three Rust3D variants and Cycles, camera positions
0 and 24, 96 requested Cycles samples with OIDN, and a frozen 0.408467× linear
display gain across the native captures. The fixed and geometry-aware bake
variants differ **only** in placement. The older no-room-bake comparison also
uses the legacy inner cone, so it does not isolate the bake by itself.

Mean display RGB absolute deviation across the two views was 13.70 code values
without the room bake, 20.96 with fixed probes, and 12.74 with geometry-aware
probes. At pose 24 the geometry-aware chalkboard rectangle is still too dark
and the radiator still too bright relative to Cycles. These measurements single
out local lighting distribution and shading as the next diagnostic, not global
exposure. No frame-rate, temporal stability, or physically equivalent light
transport conclusions follow from this run.
