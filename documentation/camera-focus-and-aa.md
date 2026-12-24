# Camera focus and anti-aliasing

Depth of field belongs to the selected camera inset, piloted camera, shot monitor,
and rendered cut; the free editor view stays sharp. Enable **Depth of Field** in the
Cine Camera's Focus Settings. Focus distance is in metres. A wide lens focused far
away can have less than a pixel of optical blur in the inset, even at a small
f-number. **Blur Amount** defaults to 1× (physical); raise it for an artistic
rack focus without changing the framing. The inset reports the predicted blur
radius for a very distant surface at the current render size. The viewport **Show
> Post Processing > Depth of Field** toggle controls the viewport only.

For a portrait, select the VRM and choose **Details > Skeletal Animation >
Focus Camera on Character**. This uses the active or only Cine Camera, enables
DoF, and sets a visibly stronger portrait blur without reframing. Or set the
camera up manually with **Track Focus Target > Focus on Eyes / Head**. The focus
point is the animated eye midpoint, with head and actor-pivot fallbacks.
Preview, movie shutter samples, and USD focus metadata use the same anchor.
Picking a manual focus point still turns tracking off. **Window > Post Effects**
puts the shot's DoF, aperture, blur amount and grade overrides in one window.
The camera property panel still exposes the full tracking target and offset.
The toolbar **Post Effects** button opens the same panel and shows the main
viewport's active effects separately from the saved camera settings. The
viewport visibility controls do not override the movie export.

Under **Visibility & Anti-Aliasing**, choose **4× MSAA (hardware)** for motion
and geometry edges. It uses a four-sample HDR color buffer and resolves the
nearest covered depth for post effects, including DoF. The first enable can
take a moment while the GPU builds its pipelines. It is an opt-in viewport
setting, not a project default or an export option. Unsupported GPU formats
and diagnostic views use the single-sample path. MSAA does not eliminate all
shimmer from alpha cutouts, detailed textures, or lighting.

Alternatively, pick **Off**, **Edge (fast)**, or **FXAA-style**. The spatial
filters can be combined with stationary temporal accumulation and skip optical
blur neighborhoods. Set the legacy AA default in **Project Settings > Rendering**.
Movie Render Queue has separate spatial supersampling and shutter samples.
