# Unreal reference loop: viewport and final image

Public Epic references: [Viewport Toolbar](https://dev.epicgames.com/documentation/unreal-engine/viewport-toolbar), [Viewport Show Flags](https://dev.epicgames.com/documentation/unreal-engine/viewport-show-flags-in-unreal-engine), [Post Process Effects](https://dev.epicgames.com/documentation/unreal-engine/post-process-effects-in-unreal-engine), [Environmental Lighting](https://dev.epicgames.com/documentation/en-us/unreal-engine/environmental-light-with-fog-clouds-sky-and-atmosphere-in-unreal-engine).

Cycle: pick one end-to-end Unreal workflow, compare controls and rendered pixels, implement Rust3D behavior without copying Unreal code or assets, test preview and export, then record the remaining gaps.

- Bloom: native optional HDR highlight glow with intensity and threshold, before tonemapping, shared by preview and MP4. This compact two-ring filter is not Unreal's multiscale or convolution bloom. Defaults preserve the existing look and avoid extra reads.
- Viewport Show: Bloom, Color Grading, Depth of Field, Film Grain, Tonemapper, and Vignette can be isolated without changing the authored grade or MP4. The selected camera inset respects the same flags. Scalability can still disable all viewport post effects.
- Atmospheric sun: the selected directional light now drives color and intensity of the sun disc, horizon glow, and direct cloud illumination. The existing cloud march uses separate sky fill and tinted sun, with no extra cloud-ray steps. This does not add cloud self-shadowing or a physically calibrated atmosphere.
- Viewport scalability: Post Processing Low disables preview effects; Medium, High, Epic, and Cinematic use 4, 8, 16, or 24 bloom samples per pixel when enabled. MP4 keeps the authored 16-sample filter.
- Viewport Stats: actual target/display dimensions, cached frame reuse, post-culling geometry draws and triangles (main scene only), and the current bloom sample budget. UI FPS is not GPU time.
- MP4 render scale: optional 125% headless capture with area downsampling to the selected output size. At 1080p it captures 2400 × 1350, then encodes 1920 × 1080. It stays independent of viewport screen percentage and temporal shutter sampling. Closest workflow reference: [Epic's cinematic image quality controls](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-rendering-image-quality-settings-in-unreal-engine). The Rust3D mode is not the same as UE spatial jitter sampling.
- Next candidates: cloud shading quality comparisons; GPU timestamp profiling where available.
- Scope: cinematic/animation workflows and mid-range GPU performance. No Lumen, Nanite, MegaLights, or virtual shadow maps.
