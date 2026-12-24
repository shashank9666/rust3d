# Rendering and export

## Viewport

Use Lit, Unlit, Wireframe, and available material views to inspect lights, geometry and maps. Light Complexity shows light contributions rather than render time. The viewport uses a native wgpu pipeline and supported PBR inputs. An atmosphere sun drives live sun shadows. A direct-shadow bake is separate and does not simulate bounced light.

The viewport uses a linear HDR scene target before converting for display. Exposure, filmic grading, vignette and grain can change the output look. MP4 is SDR. Viewport scalability and screen percentage affect the working viewport, not the export size. Cinematic shadows use a 2048×2048 live directional shadow map instead of 1024×1024 on supported adapters; baked and spot shadows do not change. The five AA presets range from Off to spatial AA combined with stationary temporal accumulation. Ambient occlusion remains an optional contact effect, not global illumination. Reflections in the root build have limited coverage.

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
- **Lens Dirt (uses bloom)** adds subtle warm scattering through a fixed procedural lens
  pattern. It needs positive Bloom Intensity and a highlight brighter than Bloom
  Threshold. It does not use an imported dirt map or add glow to dark areas by itself.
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

## Export

1. Verify timeline fps and the first camera cut in the export range. Before the first cut, output can use the free camera captured at export start.
2. Open **Export MP4** in Sequencer, or **Window → Cinematics → Movie Render Queue**. Set the inclusive frame range and a new destination.
3. Use 1920×1080 for Full HD or 1080×1920 for vertical output. The root spatial AA option captures at 125% and resolves back to the chosen size. Both MP4 and PNG average pixel coverage in linear light before writing sRGB, which avoids a darker-than-intended blend on bright/dark edges. It does not turn on viewport temporal AA.
4. In **Anti-Aliasing & Motion Blur**, choose **Sampled shutter** for the existing multi-render method, or **Fast motion vectors** to shade once and blur from camera and rigid-object motion. The shutter timing is clipped to the current shot; neither mode samples the previous camera across a cut.
5. Export H.264 MP4 with FFmpeg or choose lossless PNG frames without FFmpeg. PNG sequences carry no audio; video includes dialogue if it overlaps the range. Editor guides and overlays do not render.

Before starting, **Render Check** shows the inclusive output frame count, runtime, and opening camera for the selected range. If the first frame would use the free viewport, the check warns without preventing the export. PNG export warns when the sequence has audio that the image files cannot carry. An invalid range or destination blocks the job before starting the encoder or GPU work. Encoder and device failures can still be reported after the job starts.

**Fast motion vectors** exports one shaded color image per frame plus a cheap
motion/depth pass. It approximates camera and rigid-object blur with a bounded
screen-space trail. Use **Sampled shutter** when hair, cloth, facial or skin
deformation, particles, alpha-blended glass, or changing shadows need to blur
through the shutter. The 24 fps output cadence and slow-motion edits are
unchanged by the motion-blur choice.

**Quality > Cinematic Sun Shadows** is an optional MP4 and PNG export setting saved in named presets. With an active live directional shadow caster, it requests the same 2048 x 2048 shadow map and filter as the Cinematic viewport tier on supported GPUs. Existing presets and new exports default to 1024 x 1024. Camera insets and the Animation Editor follow viewport Shadows, not the export override. Render scale, baked shadows, spot lights and ambient occlusion are separate.

**Cancel Export** stops FFmpeg even if it has stopped reading frames. Wait for cancellation to finish, then choose **Start Export** to retry the same unused path. Rust3D discards the partial MP4 and never overwrites an existing movie. If the GPU is still compiling shaders or reading back a frame, the editor must wait for that operation to return.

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
