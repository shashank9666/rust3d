# Normal-map highlight filtering

Under authored lights, the textured PBR path uses the length lost when a
normal map is filtered to estimate variation below a pixel. That estimate
widens the GGX highlight; it does not replace the source roughness channel,
rewrite any maps, or change the normal-map strength control. A zero-strength
normal map adds no highlight filtering.

The linear HDR regression checks flat surfaces and a subpixel-normal fixture.
The optional A/B regression takes a local GLB with base-color, roughness, and
normal maps via `RUST3D_PBR_ASSET`. The mesh, maps, camera, and light remain
identical; only the highlight filter differs between the two renderer instances.
Set `RUST3D_PBR_AB_OUTPUT` to save stills to an optional local output directory.

This is a specular stability change, not implementation of HDR environment
convolution, local reflection probes, or glass transmission.
