# Authored material lighting

Lit imported materials use single-scatter GGX, height-correlated Smith visibility, and Schlick Fresnel under placed directional, point, spot and rectangle lights. Diffuse direct reflectance falls to zero for fully metallic materials. The material occlusion channel attenuates indirect fill, not the direct light. The cone/rectangle approximations and shadow maps remain in place.

For a **Point Light** or **Spot Light**, enable **Details > Inverse Square Falloff** to make a lamp illuminate nearby objects much more strongly than distant ones. At 2 m the direct light is about one quarter of the 1 m level, and at 4 m about one sixteenth, well inside the attenuation radius. The falloff is capped within 5 cm and fades smoothly to zero at the radius. Intensity is still relative, not calibrated in lumens. The option is per light and off by default, including in older projects. It affects both the viewport and movie capture.

For a **Spot Light**, turn on **Details > Custom Cone Falloff** to set an **Inner Cone Angle**. Inside the inner cone the beam is at full strength; it fades out toward the **Outer Cone Angle**. Both are measured from the beam axis. Lower the inner angle for a wider, more gradual fade without changing the light aim, outer cone or shadow-map framing. Equal angles give a sharp beam edge. With the setting off, existing projects retain their original beam. The setting affects surfaces, spotlight fog and room bakes; rebake room lighting after editing a static light. It does not change geometric shadow softness or add bounce light.

The shader calibrates both BRDF lobes by pi to retain the editor's relative matte light scale. Light intensities are not physical lumen values. The lowest-quality preview keeps its cheaper diffuse path. Unlit, diagnostic modes, terrain, and the studio fallback still use their previous path.

This does not implement scene reflection probes, multiple-scattering compensation, or transmission. The analytic sky remains an approximation, so metal in a scene without a reflection source can still look dark away from highlights.

The ignored `authored_light_ggx_matches_linear_hdr_reference` test checks raw HDR pixels before tone mapping against an independent Smith Lambda reference. Equations are documented in [Filament's physically based rendering reference](https://google.github.io/filament/main/filament.html#materialsystem/specularbrdf); no engine source is copied.
