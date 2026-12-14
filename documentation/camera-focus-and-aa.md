# Camera focus and anti-aliasing

Depth of field belongs to the selected camera inset, piloted camera, shot monitor,
and rendered cut; the free editor view stays sharp. Enable **Depth of Field** in the
Cine Camera's Focus Settings. Focus distance is in metres. A wide lens focused far
away can have less than a pixel of optical blur in the inset, even at a small
f-number. **Blur Amount** defaults to 1× (physical); raise it for an artistic
rack focus without changing the framing. The inset reports the predicted blur
radius for a very distant surface at the current render size. The viewport **Show
> Post Processing > Depth of Field** toggle controls the viewport only.

Under **Visibility & Anti-Aliasing**, pick **Off**, **Edge (fast)**, or
**FXAA-style**. Either spatial filter can be combined with stationary temporal
accumulation. Spatial AA works on sharp areas with DoF enabled; it skips
neighborhoods being optically blurred. Set the default in **Project Settings >
Rendering**. Movie Render Queue also has its own spatial supersampling and
shutter samples. The viewport choices are not motion-vector TAA, temporal
upscaling, hardware MSAA, or a full SMAA pass.
