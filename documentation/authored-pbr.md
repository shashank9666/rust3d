# Authored material lighting

Lit imported materials use single-scatter GGX, height-correlated Smith visibility, and Schlick Fresnel under placed directional, point, spot and rectangle lights. Diffuse direct reflectance falls to zero for fully metallic materials. The material occlusion channel attenuates indirect fill, not the direct light. Existing light attenuation, cone/rectangle approximations, and shadow maps remain in place.

The shader calibrates both BRDF lobes by pi to retain the editor's relative matte light scale. Light intensities are not physical lumen values. The lowest-quality preview keeps its cheaper diffuse path. Unlit, diagnostic modes, terrain, and the studio fallback still use their previous path.

This does not implement scene reflection probes, multiple-scattering compensation, or transmission. The analytic sky remains an approximation, so metal in a scene without a reflection source can still look dark away from highlights.

The ignored `authored_light_ggx_matches_linear_hdr_reference` test checks raw HDR pixels before tone mapping against an independent Smith Lambda reference. Equations are documented in [Filament's physically based rendering reference](https://google.github.io/filament/main/filament.html#materialsystem/specularbrdf); no engine source is copied.
