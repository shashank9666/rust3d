# Rendering and export

## Viewport

Use Lit, Unlit, Wireframe, and available material views to inspect lights, geometry and maps. Light Complexity shows light contributions rather than render time. The viewport uses a native wgpu pipeline and supported PBR inputs. An atmosphere sun drives live sun shadows. A direct-shadow bake is separate and does not simulate bounced light.

The viewport uses a linear HDR scene target before converting for display. Exposure, filmic grading, vignette and grain can change the output look. MP4 is SDR. Viewport scalability and screen percentage affect the working viewport, not the export size. Cinematic shadows use a 2048×2048 live directional shadow map instead of 1024×1024 and a 1024×1024 live spotlight map instead of 512×512 on supported adapters. Baked shadows do not change. The five AA presets range from Off to spatial AA combined with stationary temporal accumulation. Ambient occlusion remains an optional contact effect, not global illumination. Reflections in the root build have limited coverage.

### Find a setting and compare it safely

Use **Edit > Project Settings > Rendering** for saved defaults. **Viewport**
filters to interactive quality options; **Postprocessing** goes to the
authored look. Search accepts labels, native keys such as `temporal_aa`,
and aliases such as MSAA, TAA, FXAA, SSR and SSGI.
**Keys** exposes a Copy button for settings names, not a console. The
desktop editor lists configurable pages only. Apply writes project defaults;
a camera or higher-priority volume can still change the result.

- New defaults: white-balance temperature and tint, display gamma, sharpen,
  chromatic aberration and its start radius, and lens distortion. Older
  projects keep the neutral settings. Non-default values use new keys;
  older strict readers may reject those files.
- **Chromatic Aberration** offsets red and blue in opposite directions.
  Try 0.10 for a subtle fringe and **Chromatic Aberration Start** at 0.45
  to leave the middle of the frame alone. The SDR preview and movie
  samples now resolve fractional offsets, so existing nonzero settings
  may look different. Zero still disables the effect.
- **Lens Distortion** bends the scene inside the camera gate. The SDR
  preview and each movie shutter sample use the same source position for
  colour, depth of field, spatial AA, screen-space lighting, outlines and
  bloom. The gate bars stay clear. Grain, vignette and the lens dirt mask
  stay fixed to the output. This is a nearest-pixel radial effect, not
  calibrated lens correction; strong settings can stretch border pixels.
- **Show > Post Processing** and **Post Effects > Viewport Render Status &
  Show Flags** share 18 preview switches. A check permits an effect, it
  does not turn up a zero intensity. **Reset preview switches** restores
  preview defaults including experimental AO off. These controls don't
  overwrite project, camera, volume, or export settings. Low scalability
  hides the finish; DOF and AO have separate switches.
- **Color Grading + LUT** now bypasses custom .cube grading, white balance,
  wheels, range gains, contrast, saturation and gamma together, without
  selecting a different tone mapper. **Tonemapper** resets the film curve
  as well as the built-in transform. Custom cubes replace the built-in
  lookup. Camera inset, animation preview and Shot Edit monitor follow
  the loaded project cube; the monitor uses the authored look rather than
  the main view's color comparison switches.
- **Sharpen** is an edge-detail adjustment, not saturation. Start around
  0.2. It limits contrast near very sharp edges, avoids letterbox taps and
  skips intentionally pixelated blocks. Shutter renders apply it to the
  normalized composite; raw linear output remains unaffected. Previously
  authored nonzero Sharpen values will now look different.

### VSync at launch

The viewport performance menu has **VSync (next launch)**. It defaults on
and is saved separately from the project for this OS user. Restart the
editor or relaunch the standalone player to change presentation. Off asks
for unsynchronized presentation; the driver or compositor may still sync.
It changes neither game simulation timing settings nor movie FPS.

### SDR display transforms

In **Edit > Project Settings > Rendering > Default Postprocessing**, choose
**ACES 1.3 SDR (sRGB)** for the OCIO CG config's **ACES 1.0 - SDR Video** view.
It is opt-in and replaces the legacy **Filmic Tonemapping** curve rather than
stacking with it. Disabling ACES restores the saved legacy setting. Lighting,
exposure, bloom and shutter accumulation remain scene-linear; the display
transform runs once before sRGB encoding in the viewport and export. It is an
SDR display look, not HDR output or an interchange transform. See
[the LUT recipe and caveats](../src/shaders/luts/README.md).

Bloom thresholds the linear HDR image before downsampling, so a small bright
emitter can contribute even if a larger averaged pixel falls below threshold.
Preview and export use the same filter. Preview scalability changes the number
and width of the glow bands, not export settings. Bloom is independent of lens
flare and does not affect pixels outside the camera gate.

Optional camera and Post Process Volume overrides:
- **Lens Flare** adds three tinted reflections of bright, visible sources.
  The preview and SDR movie now filter fractional source positions after
  the brightness threshold. Thin highlights can look different in existing
  shots. This costs more when enabled; set intensity to zero to skip it.
  Off-screen lights do not generate ghosts.
- **Lens Dirt (uses bloom)** adds subtle warm scattering through a fixed procedural lens
  pattern. It needs positive Bloom Intensity and a highlight brighter than Bloom
  Threshold. It does not use an imported dirt map or add glow to dark areas by itself.
  With dirt enabled, even lower bloom qualities build the wider scatter
  band from the current frame. This can cost extra downsampling work.
- **Pixelation (px at 1080p)** samples the picture in blocks. Size is normalized to
  gate height so framing is consistent across preview and export resolutions; set it
  to zero to disable. The camera gate and letterbox bars are preserved.

- **Outline Intensity** darkens the foreground side of visible depth discontinuities.
  It outlines depth-writing geometry at silhouettes and overlaps, not internal color
  or normal seams on a continuous surface.

These overrides stay off in older projects and apply in still and shutter render paths.

### Viewport anti-aliasing

Open **Visibility & Anti-Aliasing** in the viewport performance menu and enable **Spatial Edge AA** to reduce stair-steps on angled, high-contrast edges on the first frame. It can be used independently of **Temporal AA (stationary)**. For a per-project default, use **Edit > Project Settings > Rendering > Default Viewport** and apply the setting.

This filter is preview-only and skips views using depth of field. It does not round mesh corners, fix faceted normals, or stabilize all textures during motion. Use geometry bevels or corrected normals for shape and shading problems; use **125% Render Scale** for spatial supersampling on export.

Opaque trilinear material textures use up to 4× anisotropic filtering on supported adapters, preserving more detail at grazing angles in preview and export. Nearest, non-mipmapped, masked, and blended materials retain their existing filtering. This is separate from silhouette and shadow anti-aliasing.

Choose **4× Hardware MSAA** under **Default Viewport** to save it as the project's viewport default. It is exclusive with stationary temporal AA and the spatial edge filters in the viewport. On an unsupported adapter the saved preference is retained but the viewport uses single-sample rendering. The **Movie Export** MSAA setting is separate.

Under **Rendering → Default Postprocessing**, project defaults also cover auto-exposure strength and EV bounds, screen-space reflections and maximum roughness, lens dirt, and outline intensity. Cameras and bounded Post Process Volumes can override these defaults. Lens dirt requires bloom; SSR only reflects visible screen data. SSR and screen-space GI use the active camera projection (including orthographic views and film gates) and are applied to SDR shutter samples. Max Roughness now fades and rejects SSR by the actual opaque PBR surface, including its roughness map; mapped normals steer the ray and metallic reflectivity changes the blend. Enabled SSR and/or SSGI allocate a shared single-sample material/depth replay; neither allocates a full-size target when disabled. Transparent, authored unlit and legacy non-PBR surfaces are not SSR receivers. A screen hit replaces the directional RGB environment specular term while preserving diffuse, direct light, broad scattering and emission. SSR alone uses 28 bytes per output pixel; SSGI alone uses 8 bytes and both use 32 bytes. SSGI now filters incident bounce by linear receiver base color/texture, metallic, AO, coat and fog attenuation, rejects authored unlit and transparent receivers, and respects cutout holes and foreground depth. This is conservative screen-space one-bounce lighting; it is not full dynamic GI. Rough reflections use a bounded depth-aware cone-footprint filter; sharp hits use a local plane-corrected fractional sample and a bounded projected pixel footprint to reduce motion aliasing. Invalid samples retain probe lighting. Four-sample MSAA uses a conservative source-depth edge guard. Multi-direction GGX tracing, temporal reprojection and dynamic offscreen reflections remain limited. Raw scene-linear output excludes display effects.

**Screen Space GI**, **GI Radius (px)**, **Spotlight Bounce (Experimental)**
and **Spotlight Bounce Full Resolution** are available in project-wide
**Rendering → Default Postprocessing**. When experimental bounce is on,
the default half-resolution gather reconstructs incident light using
geometry-aware upsampling and conservative edge handling; it leaves
material texture and the final picture full resolution. Check **Spotlight
Bounce Full Resolution** for the original full-resolution reference path.
**Spotlight Bounce Reach (m)** controls the distance from a lit surface
to a receiving surface, not the direct spotlight radius. For large rooms,
try 16–24 m, then compare against the unchanged 8 m default. Valid values
are 1–32 m. The spotlight's own range remains an upper bound. The indirect
contribution fades over the final 35% of that distance. This setting is
also available in camera and volume overrides; volume weights interpolate
the distance. Longer distances may require more visibility tests and can
make light leaks more apparent in scenes with incomplete occluder coverage.
This does not add extra bounces.

**Spotlight Bounce Dense Sources** independently raises the number of
light-space samples from 16 to 64, reducing misses on narrow reflectors.
It defaults off and costs extra render time. The preview uses a fixed
pattern. With 4, 8 or 16 movie samples the pattern cycles through four
positions within each output frame, without reusing past frames. Other
counts use the fixed preview pattern. At 4, 8 or 16 movie samples with
Dense Sources enabled and Full Resolution off, the renderer now retraces
pixels at incomplete depth boundaries and sharp indirect-light changes
instead of relying on neighboring pixels. This can increase export time,
especially on intricate geometry. It does not allocate another render
target or use previous frames. Both quality settings can be
overridden on cameras and volumes.

**Second Spotlight Bounce** is an optional extra diffuse reflection.
Enable Spotlight Bounce first, then toggle this option in project defaults
or in a camera or volume under **Global Illumination & Reflections**.
It transfers light between two surface patches visible to the same spotlight
before shading the receiver. Try it on corners with light-colored walls.
Changing this switch does not change lamp power or exposure. Both paths
share the original bounce strength. The reach limit applies per segment.
There is no persistent history. Toggle off for a cheaper single bounce.
This cannot find a second reflector completely hidden from the spotlight,
and it is not multi-light or infinite-bounce GI.

Open **Lit → Buffer Visualization → Spotlight Bounce (32×)** or type
`viewmode spotbounce` to inspect the contribution to the receiver without
direct light, tone mapping, bloom, or grading. The image is amplified
32 times in linear space so weak reflections of diffuse light are visible;
bright values can clip. Black is expected with the effect off, with a room
bake, or without an eligible spotlight. The view uses a stationary pattern
with temporal accumulation disabled. Return to **Lit** (Alt+4) to judge the
real brightness. This diagnostic gain is never applied to movie samples.
The same spotlight intensity (0–1, default off) is available in camera/volume
**Global Illumination & Reflections**. It uses one selected shadow-casting
spotlight with light-space surface capture, so some bounce can come from
outside the camera. It is deliberately disabled when a room lighting bake
is active. Opaque rigid mesh primitives receive bounded software BVH segment tests
(up to 1,864,135 unique triangles and 64 instances, subject to adapter
texture limits). One rigid mesh shared by multiple actors counts once
toward the triangle budget. Whole meshes nearest the lamp are considered
first. A device limited to 2048×2048 can fit roughly 1,048,576 triangles;
a 4096-pixel texture limit accommodates the full triangle budget. This
can require about 114 MiB of atlas storage on the GPU plus a CPU copy
and up to 36 bytes per eligible triangle for retained positions. These
aren't total memory estimates. Masked, deformed
and over-budget geometry still use incomplete depth evidence. With
Dense Sources and complete rigid opaque coverage, an object visible
in front of a light path no longer blocks it unless the path intersects
geometry. Incomplete coverage retains the conservative depth fallback. The atlas
is cached across camera changes and rigid transforms and released from GPU
memory when disabled; CPU geometry and packed cache are retained for reuse.
At present the feature has a substantial render-time cost on a P1000,
so keep it off for ordinary gameplay/preview until optimization improves. This is an experimental one- or two-bounce approximation, not
Lumen, full-scene ray tracing, or a raw HDR effect. Leave it off when
unwanted light leakage or excessive contribution appears.

### GPU instancing in the viewport

Open **Viewport Performance → Visibility & Anti-Aliasing → GPU Instancing
(static meshes)**. To keep it on when opening this project, use **Edit → Project
Settings → Rendering → Default Viewport**. It defaults off in older projects.

In Lit and Unlit views, visible copies of the same mesh revision share an
instanced draw per opaque or alpha-masked material section. The same mesh can
batch even if its actors are not adjacent in the Outliner. Actors keep their
own transforms and selection; this does not merge meshes or reduce triangle
counts. Frustum, distance and available occlusion culling still apply.

Selected objects, meshes with blended sections, skinned meshes, chunked
terrain, diagnostic views, shadow passes and movie export keep their existing
draw paths. Leave the option off for coincident surfaces that depend on draw
order. On its own this setting batches on the CPU. It does not generate LODs.

### Experimental GPU culling and indirect drawing

Enable **GPU Instancing (static meshes)**, then **GPU Culling + Indirect
Draws** in Viewport Performance or in the project's Default Viewport
settings. This is opt-in. In the viewport or Play Test, open the FPS
overlay: a nonzero indirect count means the path was used. Triangle counts
marked <= are pre-cull upper bounds; reading exact counts back would stall
the GPU. An indirect command may draw zero instances.

For 32 or more compatible copies, the CPU still groups meshes by revision.
A compute pass tests camera planes, the draw-distance limit and material
section bounds, and writes visible transforms and instance counts directly
for drawing. The screen-space reflection and GI material pass reuses those
counts. A group is split every 2,048 copies. There is a 16,384 candidate
section-row budget. Small or over-budget groups, unsupported adapters,
reprojected TAA and a valid stationary occlusion grid keep the CPU path.
This is not moving-camera depth occlusion. Shadow, picking and movie passes
do not consume the indirect stream. An extra dispatch and candidate upload
can cost more than CPU batching; compare frame times on the target scene.


## Export

1. Verify timeline fps and the first camera cut in the export range. Before the first cut, output can use the free camera captured at export start.
2. Open **Export MP4** in Sequencer, or **Window → Cinematics → Movie Render Queue**. Set the inclusive frame range and a new destination.
3. Use 1920×1080 for Full HD, 1080×1920 for vertical, or **Custom Width × Height** for even output dimensions from 2 to 2048 on each axis. Capture can still be limited by the GPU, especially at 125% render scale. The root spatial AA option captures at 125% and resolves back to the chosen size. Both MP4 and PNG average pixel coverage in linear light before writing sRGB, which avoids a darker-than-intended blend on bright/dark edges. It does not turn on viewport temporal AA.
4. In **Anti-Aliasing & Motion Blur**, choose **Sampled shutter** for the existing multi-render method, or **Fast motion vectors** to shade once and blur from camera and rigid-object motion. The shutter timing is clipped to the current shot; neither mode samples the previous camera across a cut.
5. Export H.264 MP4 with FFmpeg or choose lossless PNG frames without FFmpeg. PNG sequences carry no audio; video includes dialogue if it overlaps the range. Editor guides and overlays do not render.

Enable **4× MSAA (Hardware)** in **Anti-Aliasing & Motion Blur** to smooth geometry edges in the exported beauty pass, independently of viewport AA, render scale, and shutter sampling. EXR diagnostic passes such as depth and object IDs remain single-sample. An unsupported adapter blocks the requested MSAA job instead of quietly reducing quality. Presets and queued jobs remember the setting; older ones default to off.

In **Batch Render Queue**, choose **Edit** on an existing job to update its destination, resolution, or inclusive frame range without changing its order or other render settings. Applying a changed job returns it to Pending; save the queue JSON to keep the edit across sessions.

**Save Queue JSON** and **Load Queue JSON** keep job order, output destinations,
inclusive frame ranges, and render overrides such as shutter samples, explicit
MSAA, and EXR passes. While the batch runs, the export dialog shows the active
job’s settings, not the settings left in the direct-export form. A newer
unsupported queue version is reported rather than loaded with partial defaults.
The live editor's Composure stack is not a saved per-job override.

Render startup checks the frame range, output dimensions, shutter settings, and
destination before capturing frames. It verifies the output directory with a
temporary write and checks available space: EXR is uncompressed, so the engine
can check a lower bound based on the selected channels and frame count. For
compressed PNG and MP4, this is only a staging-space check, not a file-size
prediction. Free space can change while rendering. An existing file, folder,
or symbolic link is never replaced by an export.

**Cancel Export** pauses the batch before publishing; completed jobs and pending jobs are kept. Use **Requeue** on a canceled, failed, interrupted, or partial job, then **Render Queue**. Retry starts from the first requested frame and will not overwrite a destination: edit the job to use a new destination if any output already exists. Cancellation is disabled once completed output is being published. A saved job left in Running is displayed as Interrupted when reopened, not silently rerun.

**Preview Export Frame** in Movie Render Queue renders a still using the
current export settings without writing a file. **Proof Frame** on a queued
job uses that job’s saved settings instead. Both use the playhead clamped to
the job’s range. For a Shot Edit export, use the root edit playhead; if it is
not available, the preview uses the first output frame. A proof is a snapshot:
refresh after changing the camera, sequence, or job settings.

The proof uses the actual export camera cuts, exposure, post volumes, AO,
resolution and shutter sampling. The preview image is scaled for the dialog
only after it is rendered. The interactive viewport and **Preview Framing**
remain separate and may use cheaper settings. The proof shows the color
image before encoding, not MP4 compression, selectable subtitles, or sound.
It does not display scene-linear EXR or diagnostic AOVs.

**Contact Shadow Length (m)** on directional and spot lights controls
short camera-depth rays. For small details try 0.01 m (1 cm). Below
0.25 m the start offset and blocker tolerances now shrink with reach;
zero disables these rays. This is distinct from ambient occlusion:
it darkens the selected light only and cannot see hidden geometry.
Keep ordinary cast shadows for coverage beyond the camera view.

**Ambient Occlusion (Render)** enables the same camera-depth effect as the
viewport. It darkens diffuse indirect light around visible contacts; it does
not replace soft cast shadows, contact shadows or bounced lighting. Set **AO
Intensity** and **AO Radius** in the camera or a Post Process Volume.
A zero radius or intensity disables the effect. For close-ups, set the
radius in metres (0.01 for 1 cm). Below the default 0.42 m, the bias
and distance fade now scale with the radius, so millimetre gaps can
receive contact shading. Positive radii have a 0.1 mm numerical floor.
The blocker still needs to be visible in the camera depth map.
Use named presets or the MRQ job field
`"ambient_occlusion": true` to reproduce it independently of the viewport Show
menu. Older queues and presets remain off. The effect can contribute to the
beauty render, not EXR data passes such as normals or object IDs.

Before starting, **Render Check** shows the inclusive output frame count, runtime, and opening camera for the selected range. If the first frame would use the free viewport, the check warns without preventing the export. PNG export warns when the sequence has audio that the image files cannot carry. An invalid range or destination blocks the job before starting the encoder or GPU work. Encoder and device failures can still be reported after the job starts.

**Override Camera Shutter** makes the queue's shutter angle apply to camera
cuts as well as the free viewport. Leave it off to use each camera's
**Motion Blur (movie)** setting and shutter angle. In Sampled mode, a
camera with blur disabled or a zero-degree shutter still uses the selected
edge samples without changing the pose. **1 (no sampled blur)** is one
color render, even if a camera normally uses motion blur.

**Fast motion vectors** exports one shaded color image per frame plus a cheap
motion/depth pass. It approximates camera and rigid-object blur with a bounded
screen-space trail. Use **Sampled shutter** when hair, cloth, facial or skin
deformation, particles, alpha-blended glass, or changing shadows need to blur
through the shutter. The 24 fps output cadence and slow-motion edits are
unchanged by the motion-blur choice.

**Quality > Cinematic Shadows** is an optional MP4 and PNG export setting saved in named presets. With an active live directional shadow caster, it requests the same 2048 x 2048 shadow map and filter as the Cinematic viewport tier on supported GPUs. Existing presets and new exports default to 1024 x 1024. Camera insets and the Animation Editor follow viewport Shadows, not the export override. With an active live spotlight, it requests a 1024 x 1024 map instead of 512 x 512 and smoother soft-spotlight filtering. The filter footprint stays proportional to the authored light size. Render scale, baked shadows and ambient occlusion are separate.

**Cancel Export** stops FFmpeg even if it has stopped reading frames. Wait for cancellation to finish, then choose **Start Export** to retry the same unused path. Rust3D discards the partial MP4 and never overwrites an existing movie. If the GPU is still compiling shaders or reading back a frame, the editor must wait for that operation to return.

### EXR color and transparency

In **Movie Render Queue → Output → EXR (AOV) → EXR Beauty**, choose:
- **Display-graded (legacy):** the existing 8-bit display image decoded back
  to linear numbers. It keeps the finished look but cannot recover highlights
  lost before export. It remains the default for old queue files.
- **Scene-linear HDR:** pre-display RGBA in linear sRGB/Rec.709 primaries, with
  D65 chromaticities in the EXR header. It retains rendered light and manual
  camera exposure, including values above 1.0. Auto exposure, tone mapping,
  grading/LUT, lens and display effects (including bloom, DOF and screen-space
  reflections), widgets and Composure are not baked into this plate.
- **Scene-linear HDR + transparent background:** the same HDR output with
  premultiplied alpha. Sky, background/scene fog and aerial perspective are
  omitted; environment lighting and reflections remain. The silhouette and
  letterbox can be composited over another background. This option is not
  available with visible Water Lake actors.

Linear EXR supports Sampled shutter, 125% Render Scale, and 4× hardware MSAA.
Fast motion vectors and display composites are rejected rather than silently
substituted. Half and Float beauty channels come from the same half-float
GPU capture. The beauty mode is saved
in MRQ jobs (also editable per job), not in quality presets. PNG and MP4
exports are opaque. H.264 MP4 uses SDR sRGB transfer, BT.709 primaries and
YCbCr matrix, limited range and explicit metadata. This is not HDR video.

### EXR data channels

Data channels sample the reference frame, not a shutter average. They
bypass grading and Unlit shading. At 125% render scale they select the
same nearest texel at each output pixel center instead of averaging across
surface boundaries. Background and filmback bars are zero (no hit).

- **Depth (Z)** is FLOAT camera-forward distance in scene units, not
  Euclidean ray length. It no longer decodes the 256-unit log preview.
  Treat zero as an empty pixel before applying depth-based effects.
- **Normals** are signed world-space unit vectors on valid surfaces.
  **Object ID** is a diagnostic RGB color, not Cryptomatte or a permanent
  actor identifier.
- **Camera Motion Vectors** are offsets from this pixel to the previous
  frame in output pixels (+X right, +Y down). The first requested frame
  and incoming shots are zero, even for a repeated take. A resumed job
  retains the original frame range. These channels do not track independent
  actor motion or deformation. Fast motion blur on beauty uses a separate
  camera and rigid-object pass.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| MP4 cannot start | FFmpeg/libx264, destination permissions, and whether output already exists |
| Wrong camera | Frame range and camera cuts; viewport Lock does not alter export |
| No dialogue | Clip overlap and output format; timeline preview for dialogue is silent |
| Edges shimmer or look jagged | Compare exports with spatial AA, check texture aliasing, then try more shutter samples for motion artifacts |
| Imported surfaces look wrong | Inspect source maps, transparency, and supported material inputs; try a self-contained GLB |
| GPU memory pressure | Reduce viewport screen percentage, use smaller textures or a smaller export, and measure on the target GPU rather than inferring from software-render timings |

### Volumetric cloud lighting

With default, High, Epic, or Cinematic Effects, clouds attenuate sunlight through their own density. Low and Medium use simpler lighting; Cinematic takes more samples toward the sun. The setting does not add moving cloud shadows to terrain.

For an **Orthographic** shot, add a **Volumetric Cloud** actor and aim
through the layer. The clouds move with their wind settings and the pan
reveals different parts of the layer. A visible HDRI or Sky Atmosphere alone
can look uniform because every pixel faces the same direction. The default
outdoor backdrop without a sky actor or visible HDRI remains perspective-only.
The six axis-aligned editing views retain a neutral background.

**Last Render Report** shows the most recent attempt in the export dialog.
An MRQ row's **Last Attempt Report** follows that job and is preserved when
you save and reload the queue. A retry replaces the report when it starts,
not when you edit or requeue the job. The headless command emits a
`Rust3D MRQ report:` JSON record for each finished attempt and stores it in the
queue it updates. A failure before any job starts is still a CLI setup error.

The report includes the requested destination, successful output path, frame
range/counts, adapter and backend, elapsed time, last stage, warnings, and
the error chain if the attempt failed. Rendered frames can be staged, not
published. Resume reports count the verified prefix separately from newly
rendered frames; an interrupted attempt or incomplete cleanup can leave the
published count unknown. The **Copy Report JSON** button includes paths and
error details, so review the report before sharing it.

The export dialog reports encoder startup, GPU renderer preparation, the first shutter samples, frame counts, and finalization separately. Editor-started exports reuse pipeline programs already compiled for the same graphics device, including the mesh, shadow and color passes. Each job still starts with fresh render targets, shadow state and shutter accumulation. A cold renderer or shader paths not yet used (such as water or bloom) can still compile and delay the first frame. Reuse cuts redundant startup work; it does not change per-frame shading or encoding cost. Start with a short range and one sample when checking framing.

### Weather

Open **Window → Environment Light Mixer → Weather**. **Use scene actors** keeps
the authored look unchanged. In **Manual**, choose a starting preset or edit cloud
coverage, fog density, sunlight and wind directly. Use **Add Missing Environment
Actors** if the scene has no clouds, height fog or atmosphere sun. Weather changes
the visible actors' render values without overwriting their authored settings.

**Dynamic (timeline)** blends between two editable conditions from the beginning
of Sequencer. Set the time to reach the target and optionally loop back to the
start. **Dynamic (real time)** runs independently of playback in the viewport;
exports use sequence time instead of the live clock so rerenders are repeatable.
The **Rain** and **Thunderstorm** presets add falling, wind-tilted rain.
Adjust **Rain intensity**, **Raindrop size**, and **Lightning strength**
independently. In Manual mode rain animates in the regular viewport; opening
Sequencer uses its playhead so you can preview the exact shot time. In Dynamic
modes rain blends between the start and target. Lightning is a distant flash, not a bolt or sound effect.
Set **Ground height** to the elevation of a flat outdoor receiver such as a road or courtyard.
**Ground wetness** darkens and smooths lit ground near that height; in Dynamic modes
it blends between the start and target. **Rain impacts on this plane** adds rings
and small sprays where falling drops meet the receiver. This is not puddle accumulation
or arbitrary mesh collision: sloped terrain, roofs and indoor rain exclusion are separate work.
Weather does not use a location feed or change the authored fog shape or local lights.

**Post Process Volumes:** Bounded volumes use the viewing camera's physical
position, not its focus or orbit pivot. Blend Radius is measured in world
metres even when the volume is scaled. The main viewport, camera inset,
Animation Editor preview and Movie Render Queue all respect visible volumes
and their evaluated transforms. A hidden volume does not apply; an unbound
volume does not require the camera to enter its box. The Post Effects panel
calls out when the selected volume has no influence in the viewport.

### Comparing effects without losing settings

- In **Post Effects**, select the camera or volume first. Uncheck
  **Override Post Processing** to bypass that layer. Its values survive
  save/reopen and return when re-enabled. This also mutes keyed effects
  on that camera while bypassed. **Clear Post Overrides** removes the
  static settings, not the animation tracks. An older editor may not
  read a saved bypass flag; re-enable the layer before saving for it.
- For switches, **Inherit** uses the underlying grade. **Off** explicitly
  overrides it. A volume changes switches above 50% influence. Numeric
  fields still blend continuously. The order is project, camera, then
  volumes in ascending priority.
- **Convolution Bloom** controls Rust3D's wide third glow band, not a
  custom convolution kernel. Set Bloom Intensity above zero. **On** opts
  into the 24-tap tier, **Off** caps it at 16. Low viewport quality still
  disables the grade, and Show flags only affect preview.
- Search for **AO**, **SSGI**, **SSR**, **ACES**, **Color Grading** or
  **Reflections** to reach the corresponding controls. Auto Exposure
  bounds are in EV; a single override that crosses the inherited endpoint
  pins the range to your chosen value.
- **Light Mixer** offers **Auto / On / Off** for the directional and
  spot shadow maps. Auto follows the atmosphere sun. Point, sky and
  rectangle lights have no live shadow map here. A request for **On**
  does not add a second map of the same type.

### Shadowed sun fog

1. Select a **Directional Light** and turn **Live Shadows** on. In a scene
   with several eligible lights, the atmosphere sun takes priority, then
   the first eligible directional light. Keep viewport shadows enabled.
2. Select **Exponential Height Fog**, give it nonzero **Fog Density**, then
   raise **Volumetric Sun → Sun Scattering** from zero. Try 0.5 under a
   roof with openings. Aim sunlight across the openings and look along
   the shadow boundary in Lit mode.
3. Set the gain to zero to restore the original fog. Unlike the spotlight,
   this contribution also switches off without a live directional shadow
   map. Neither switch removes the base fog.

This adds single-scattered light between the camera and the first opaque
surface, including rays into the sky. It follows fog density and height
falloff, fades from 16 to 20 metres and fades out near the live map edges.
It does not change the sun's direct surface intensity. One directional and
one spot volume can coexist. Point and rect lights have no volume shadows.
The effect skips drafting views and transparent-background foreground plates.

### Shadowed spotlight fog

In a perspective or orthographic camera shot, select an **Exponential Height Fog** actor and open
**Volumetric Spotlight** in its details. Raise **Scattering** above zero and
give the fog some density. Place a Spot Light inside the effect and enable its
**Live Shadows**. An opaque object or a cutout mesh with an alpha mask can
then block the light in the fog, not just on surfaces.

Rust3D uses the spotlight selected by the existing live spot shadow pass (the
first eligible spot with Live Shadows enabled). If there is no live spotlight
shadow map, the first active spotlight still lights the fog without shadows.
Set Scattering back to zero to switch off the spotlight contribution. This is a bounded
single-scattering effect: one spot, no multiple scattering. The six axis-aligned
editing views do not draw the shaft.

The fog renderer samples only the part of a camera ray inside the active
light's cone, within range and in front of opaque geometry. This keeps the
24-sample limit but avoids wasting those samples outside the beam. The light
cone should appear smoother; fine shadow-map edges can still show steps.
When adjacent shadow checks disagree strongly, the renderer refines that
interval against the same shadow map. It performs at most 16 extra
visibility checks per ray, without more lighting samples or temporal noise.
Very thin occluders can still fall between the initial samples.

### Selectable MP4 captions

In **Movie Render Queue → Output**, enter a project-relative **SRT captions** path
such as `Content/captions.srt` when exporting MP4. Use UTF-8 SubRip with ordered,
non-overlapping cues. The source file is read without changes; the movie gets a
selectable text track rather than burned-in text. Player support and subtitle
appearance depend on the player.

Author cue times against frame zero of the timeline you are exporting: the source
sequence for Sequencer output, or the **assembled edit** for Shot Edit output.
Rust3D clips the cues to the inclusive export range, rebases them to movie time
zero, and rounds inward to whole milliseconds. It does not remap source cues
when you reorder shots. Each queue job saves its caption path; render-quality
presets do not change it. PNG and EXR do not carry captions or audio.

### Saved lighting and color in the command-line queue

The headless queue loads the saved HDRI from the project's Content folder
without waiting for an editor update. Its first use can take longer while
the engine prepares the environment. Subsequent jobs in the same queue
reuse that environment, not the previous frame's exposure or history.

PNG, MP4 and **Display Graded** EXR beauty use the project Color LUT.
Custom cubes expect sRGB input and output. The display shader uses the
piecewise sRGB transfer, including the linear segment near black. Looks
tuned against the previous 2.2 power approximation may need review,
particularly in the shadows. If a selected cube cannot be loaded, these
exports stop rather than publishing an ungraded image. Restore the file, or fix or clear **Color LUT**
in Project Settings and apply again before retrying. Scene-linear EXR
and data-only passes do not require a display LUT. The separate resume
checks below still apply; use a new output folder after changing inputs
or upgrading the renderer.

An absent project settings file still means defaults. A present but
unreadable or invalid settings file blocks export, including scene-linear
output: the engine cannot safely infer the camera and rendering defaults.
Repair the file and reopen the project. The editor remains available for
inspection and the original settings file is left intact.

### Resume headless PNG or EXR sequences

Save the main level and the render queue, then run:

```powershell
rust3d --mrq render-queue.mrq.json --resume-frames
```

Start with a fresh output folder under an existing parent. In this opt-in mode,
Rust3D publishes each complete image without overwriting and keeps its receipt
in a hidden `.rust3d-resume` folder. If interrupted while rendering, rerun the
same command. It verifies the contiguous saved frames and starts at the first
missing one. It fingerprints the saved scene plus Content, settings, LUT and
light caches, jobs' render overrides, the executable, and the graphics adapter.
If any of those change, or an existing frame fails verification, choose a new
output folder. Keep the receipt folder as long as you may need to resume.
The renderer holds an exclusive checkpoint lock while validating and writing
frames. It explicitly releases that lock on success or error, even if a
duplicated file descriptor is still open. Another active worker remains
excluded; never remove the checkpoint metadata to bypass a live lock.

This applies to the saved main level in headless mode. No resume for MP4 or
unsaved editor state. Existing non-checkpoint folders are never adopted. Keep
the project files stable while loading; the fingerprint check is not a project
file lock. The original non-resumable export still publishes as a batch.

### Headless room lighting

On a saved project, enable **Room Lighting** on a visible static **Bounds Volume**. Build the same disposable room cache used by **Bake Room Lighting** in the editor, without opening a window:

```powershell
rust3d --bake-room "E:\Projects\Classroom"
rust3d --mrq "E:\Projects\Classroom\render.mrq.json" --resume-frames "E:\Projects\Classroom"
```

The bake uses the saved level, existing static-light rules, and a graphics adapter to construct the same editor scene and cache fingerprint. It writes only the derived room-lighting cache, not the scene manifest. A missing room or invalid volume returns an error instead of silently delivering an unbaked scene. Rerun after changing the geometry, lights, or room volumes. For an A/B comparison, use distinct output destinations so frames from different lighting states are not combined.

**Temporal AA (camera + animated objects, experimental)** is opt-in under Project Settings > Rendering > Default Viewport, or Visibility & Anti-Aliasing after enabling Temporal AA. Hide the grid. It reprojects static meshes, unique rigid transforms and CPU/GPU skinned or morphed variants using previous rendered vertex positions, depth and object identities. Visible blended coverage or unavailable deformation samples reject history locally; topology/selection changes, ambiguous repeated-mesh movement and camera cuts invalidate frame history. A fixed camera avoids global jitter during object/pose motion. The deformation path adds a depth-equal draw pass, a 32-bit previous-position target and up to 64 MiB of vertex snapshots (about 105 MiB of total full-resolution AA targets at 1080p when a deforming mesh is present). With live lighting it also records actual directional/spot/contact visibility in the lit beauty pass and rejects stale shadow history during caster or receiver motion (plus a short settling tail). This adds 12 bytes per pixel only while live-shadow tracking is active. With SSR enabled, moving geometry also makes reflected radiance more responsive to current source colors, using the existing raw and resolved HDR textures without another full-sized target. This reduces stale moving reflections but is not off-screen reflection tracing. It does not change movie render AA. See the production checklist for measured quality and limits.


**Screen-space GI correction:** the existing strength and radius now control
an area- and orientation-bounded visible-surface bounce rather than a
normalized average of nearby bright pixels. This avoids strong false glow
from sparse or back-facing samples. It is intentionally a subtler addition
to baked/direct lighting; it cannot calculate off-screen or multiple
bounces, and it does not yet apply the receiving material's full diffuse BRDF.

In an orthographic shot, keep the vertical span fixed to
maintain the same GI reach while moving along the viewing axis. The
pixel radius still controls the screen area searched. With 4× MSAA, the
gather now checks source depth continuity to avoid treating background
light as if it came from a dark object in front. Fine silhouettes may
contribute less. These are live display and SDR movie corrections; no
room rebake is required. Raw linear plates still exclude screen-space GI.

### Auto exposure in motion

Raise **Auto Exposure Strength** in Rendering → Default Postprocessing,
or use a camera/volume override. Set minimum and maximum EV to the same
value to lock the correction. Leave strength at zero to keep manual
exposure. Filmic or ACES maps bright HDR values to SDR; metering alone
cannot recover a clipped input or guarantee that SDR highlights won't clip.

Compute-capable adapters now meter up to 64×64 fixed stratified samples
inside the picture gate once per SDR resolve, instead of using the same
16 positions in every output pixel. The meter keeps the original log
luminance calibration and 18% target. On partially accumulated stationary
AA frames it divides by the accumulated sample weight before measuring.
No previous-camera history is required, so scrubbing and cuts do not
depend on playback order. This is not time-based eye adaptation. Unsupported
devices keep the 4×4 fallback. Raw linear export bypasses the meter.
