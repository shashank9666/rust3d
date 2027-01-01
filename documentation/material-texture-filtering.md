# Material texture minification

Rust3D builds mip levels for imported base color, emissive, metallic/roughness, normal, occlusion and transmission textures when the map's sampler supports mip filtering. The RGB channels of sRGB images are averaged in linear light. Blended base colors use alpha-weighted RGB; alpha-tested base colors keep the previous coverage-preserving filter. Data channels are averaged as linear values. The source image, level-zero bytes, UVs, and wrap modes are unchanged.

Explicit non-mipmap minification retains level zero only. Mip-enabled maps preserve the authored nearest or linear blend between levels. The GPU upload cache separates mip policies even when slots share source image bytes.

The extra levels add roughly one third to square RGBA GPU textures; unusually thin maps can approach one additional base level. These levels are generated during upload. This is not texture streaming, anisotropic filtering, or full anti-aliasing of specular highlights.

Reference: [glTF 2.0 materials and texture samplers](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html).

## Thin glass in the Material Editor

Use **Thin Transmission** on a lit material. Start with white base color,
metallic 0 and transmission 1 for a clear pane. Darker base colors filter
the view through it. Leave coverage **Opaque** for continuous glass. Mask
cuts holes, and Translucent mixes covered and uncovered areas. Changing
transmission does not change the imported alpha mode. Unlit view shows
the base material, not the optical effect.

This implements scalar and texture-controlled thin transmission from
[KHR_materials_transmission](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_transmission).
glTF and GLB import, per-material project overrides, shared lit preview/movie
rendering and static GLB export use the same factor. An absent override keeps
the source value.

For patterned glass, `transmissionTexture` multiplies the slider by the
**linear red** channel. Black keeps the original opaque shading, white uses
the full slider setting, and 50% red passes half as much as white. The other
channels, including alpha on this map, do not control coverage. Use **Textures
→ Transmission (red)** to inspect the source and **UV Layout → Transmission**
to check the independent UVs. Texture transforms are baked into the coordinates;
static GLB export writes them with tiling to TEXCOORD_5. The source is not
modified. Missing UV sets follow the existing warning and (0, 0) fallback.
Invalid texture indices or failed image decoding disable transmission and
issue a warning. This is not an editor for painting or assigning new maps.

The map uses linear mip filtering when requested by its sampler. A shared
linear texture can reuse an existing upload; an sRGB view cannot substitute
for linear mask data. The UV stream grows from 40 to 48 bytes per expanded
textured vertex, even for materials without a mask. AO and transmission
share one four-component shader input, not coordinates. Each glass fragment that survives
culling samples the active mask once for tint and once for surface lighting;
no extra draw is added for the map.
See [Epic's texture mask guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-texture-masks-in-unreal-engine).

Reference for compositing: [Epic's material blend modes](https://dev.epicgames.com/documentation/en-us/unreal-engine/material-blend-modes-in-unreal-engine).

The renderer sorts transparent sections back to front. Inside each lit
transmitting section it draws back faces first, then front faces. A thin
pane filters the existing HDR background on each side. A continuous
volume with nonzero thickness applies the base tint only on entry, not
again at the far wall. Both surfaces retain highlights and Fresnel losses.
This keeps reflections from the far wall behind the near wall of a convex
shell. Negative actor scale reverses the culling order automatically.
Use consistent outward-facing winding. See also [Epic's transparency
sorting guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-transparency-in-unreal-engine-materials).

The standard surface and tint steps submit three draws for continuous
volumes or four for thin panes, masked coverage, alpha blending,
texture-controlled transmission and custom scene shaders. Those cases
keep independent layer tints because the nearer face may not cover the
same pixels. These counts exclude the background filter described below.
Face culling keeps the opposite side out of each draw. Extra vertex work still applies,
including to flat panes. Pipelines are compiled on first use per target type
and shared with seeded captures. Clear, zero-thickness panes need no extra scene copy or depth target. Ordinary alpha blending still uses one draw per section.

Fresnel at a fixed index of 1.5 and the metal and clearcoat weights reduce
transmission; surface highlights and emission do not fade with the diffuse
layer. Fully metallic pixels transmit no light.

### Thickness and refraction

In **Material Editor → Advanced PBR**, enable **Thin Transmission** on a
lit dielectric (metallic 0), then adjust **Glass Thickness**. Zero keeps
the original thin pane. For a solid object, start near its measured depth
in metres. Inspect a patterned background through a curved or angled face.
Use Lit with High or Epic materials. Apply, then save the project. The
value is a material override, not an edit to the source asset.

Rust3D imports and re-exports the scalar thickness, attenuation color and
optional attenuation distance from [KHR_materials_volume](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_materials_volume).
The thickness slider edits the scalar. Texture-driven thickness is not
supported; invalid or mapped volumes warn and fall back to thin glass.
Infinite attenuation distance (omitted in glTF) leaves the color unchanged
by absorption. A finite distance uses per-channel Beer–Lambert attenuation,
separate from the base tint. Transmission maps still use the red channel.

This approximates a single entry interface with Snell refraction at fixed
IOR 1.5, using interpolated geometry normals, scalar travel in imported
mesh units, and actor scale. Authored node transforms are baked into
geometry; per-node thickness rescaling is not recovered. Uniform actor
scale is exact; rotated nonuniform scale is approximate. On curved
surfaces, the path is capped by a local sphere chord estimated from
position and normal derivatives. This prevents small rounded details from
using a path longer than their apparent diameter. It is an approximation
for cylinders, seams, distorted normals and irregular volumes. The projected
offset is limited to the smaller of 48 pixels or 8% of the shorter gate
dimension. The existing opaque snapshot supplies four bilinear taps
for clear glass or the rough filter below. Samples outside the gate or
in front of the pane are rejected; if none remain, the view falls back
to the original pixel. A normal-facing flat pane may not visibly shift.
As with rough transmission, cheaper tiers, custom scene shaders and
transparent-background output skip this screen-space step.
See [Epic’s refraction workflow](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-refraction-in-unreal-engine).

### Rough transmission

In Lit view, set **Material Quality** to High or Epic and raise Roughness
on a transmitting material. Try 0.05 for clear and 0.95 for frosted.
The green channel of the metallic/roughness map scales roughness, so a
dark map can keep the material clear. The red transmission mask, metallic
weight, coverage and cutout still decide where light passes. Material
class overrides can switch the filter on or off. The normal movie path
uses the same filter; transparent-background capture, custom scene
shaders and cheaper material tiers intentionally skip it.

Rust3D snapshots opaque HDR once before sorted transparency. A bounded
7x7 Gaussian softens the background under rough glass, not the glass
lighting itself. Taps outside the camera gate or in front of the fragment
are excluded and remaining weights normalized. The effect starts above
roughness 0.12 and is limited to three pixels either side; the apparent
width can shrink at high resolutions. No new project fields. As a
workflow reference see [Epic's rough refraction overview](https://dev.epicgames.com/documentation/unreal-engine/overview-of-substrate-materials-in-unreal-engine).

Cost when active: a render pass split, one cached 8-byte/pixel copy
(15.8 MiB at 1920x1080, retained until target replacement), two extra
face-culled draws per potentially rough section, and up to 49 depth
and 49 color loads per affected fragment. 4x MSAA also resolves color
before transparency. Requires at least three bind groups and 15 sampled
textures per shader stage. This is not a performance claim.

Only opaque scene color, including sky, is filtered. Transparent layers
behind a pane are not blurred; overlapping panes share a single backdrop,
not independent light paths. The thickness approximation does not trace
exit faces, offscreen objects, internal reflections, caustics or colored cast
shadows. Like other blended primitives, the entire section is excluded
from opaque depth, shadow and bounce geometry, including opaque portions.
Faces with the same winding are not individually sorted. Concave shapes,
intersecting shells and nested panes can still overlap incorrectly. Separate
independent layers into distinct sections where possible. Transparent
background exports cannot encode arbitrary RGB filtering in a single
alpha channel; composite against the intended background inside Rust3D.

### Masked glass edges

Use **4× Hardware MSAA** for cutouts in transmitting materials in Lit
view. Enable it separately in Movie Export. A base-color alpha cutoff
controls which samples exist; the red transmission map still controls
how much light passes through them. The frost, tint and surface passes
now test the same four positions, so an opening cannot be tinted or
blurred by a different mask. A positive cutoff uses four base-map reads
instead of one per participating pass, with the original mip gradients.
Lighting and the frost kernel still run once per fragment. No new
render targets, draws or saved settings.

This smooths cutouts, not all texture detail. The sample pattern assumes
a standard rotated grid. Transparent blends without a cutoff, 1×, TAA,
and the single-sample diagnostic views do not gain extra mask samples.
See [Epic’s forward shading guide](https://dev.epicgames.com/documentation/en-us/unreal-engine/forward-shading-renderer-in-unreal-engine)
for the masked-material use case. Rust3D uses an explicit coverage mask.

### Highlights on curved surfaces

In Lit view and movie renders, smooth mesh normals that vary within
a pixel now broaden narrow direct-light highlights. This works at 1×
as well as 4× MSAA. It is automatic: no change to stored roughness,
imported maps, environment filtering, reflection probes or exposure.
A subpixel highlight can look slightly wider and less intermittent.

The textured shader estimates angular variance from the squared screen
derivatives of the normalized mesh normal, summed and divided by 12
(the variance of a unit-width box), capped at 0.02. It adds that estimate
to GGX alpha squared for the direct base and clearcoat lobes only.
The existing normal-map filter remains separate. No additional textures,
history buffers, passes or per-light loops. This is an isotropic estimate:
it can over-soften narrow ridges. It cannot fix a highlight breaking up
across unrelated triangles with flat normals, or aliasing in reflections.
See [Epic’s discussion of MSAA and specular aliasing](https://dev.epicgames.com/documentation/en-us/unreal-engine/forward-shading-renderer-in-unreal-engine).

### 4× MSAA on curved highlights

Select **4× Hardware MSAA** for the viewport or separately for movie
export. In Lit mode the textured pass now also estimates the narrow
part of a direct highlight at covered sample positions, including on
the clearcoat lobe. It uses the same rotated four-point grid as masked
glass. The fragment's incoming raster coverage and the material's cutout
mask must both accept a sample for it to contribute.

This is not full per-sample shading. Only the GGX normal distribution
term is split. It estimates subpixel normal offsets from the existing
geometric derivatives and keeps a quarter of the full-pixel angular
variance per tap. The four-tap mean and full-pixel estimate start
with equal weight near narrow peaks.

When all four raster and material sites are covered, a sharp glint can
still fall between them. Near the peak, the shader blends toward a 4×4
midpoint estimate of the distribution using the same normal derivatives.
Each cell is a quarter of the pixel width, so it keeps 1/16 of the slope
variance, subject to the existing roughness floor. This is not 16× MSAA.
Partially covered fragments keep the original four-site estimate. Full
coverage here means four accepted sites, not proof that the surface fills
the whole pixel.

The centre alone is used for flat
surfaces, broad lobes and extreme derivatives. No additional passes,
texture fetches, light loops, shadow lookups or render targets. Extra
shader arithmetic and branch divergence can cost GPU time. Test on the
target hardware. Reflected environments, normal-map detail and
occlusion within a triangle are not integrated per sample.

### View direction within a pixel

The small highlight on a curved surface moves with both the normal and
the camera ray. The 4× textured pass differentiates the normalized view
ray before the material can discard a fragment. Each active narrow lobe
projects those derivatives onto the tangent plane of the half-vector
`h = normalize(view + light)`. With locally constant light direction,
`dh = (dview - h * dot(h, dview)) / length(view + light)`. The shader
bounds the denominator from below at 0.25 near opposing directions.

Both the four covered sites and the finer full-coverage grid use the
same first-order change, `d(n × h) = dn × h + n × dh`. Keeping the
ray fixed on one grid but not the other can introduce a brightness
jump when a highlight crosses a triangle edge. No highlight clamp,
exposure adjustment or extra texture reads are needed. The new math
costs two ray derivatives per textured MSAA fragment and extra vector
arithmetic on qualifying highlights. It does not integrate the light's
direction change near a local emitter or solve reflected HDRI detail.

### Resolved normal-map slopes

The 4× textured pass estimates the variation still visible between
neighboring tangent-space normal samples, before transforming them into
the mesh frame. The estimate is the sum of the squared screen derivatives
of scaled tangent XY divided by 12. It is capped at 0.0025 (0.05 RMS
slope) to limit softening at abrupt transitions. Only the positive
remainder above the existing lost-length estimate contributes to the
direct base lobe. This is a conservative heuristic, not an exact
reconstruction of microscopic surface normals.

The clearcoat, environment lookup, 1× path and authored material values
are unchanged. This adds derivative arithmetic but no texture reads or
new render targets. It cannot recover variation that leaves nearly
identical samples on adjacent pixels. High-resolution comparison is
still needed for isolated glints.

### Curved surfaces with minified normal and roughness maps

On glossy curved materials, reducing a normal map to one direction and
a roughness map to one width can miss a highlight even when the neighboring
pixels agree. With Epic material quality and 4× MSAA, the direct base
highlight can also use a 4×4 estimate. Each cell uses quarter-sized texture
gradients, separate UVs for the two maps, and the local geometric slope.
The shader combines the sixteen GGX distributions, not four RGB values.
The correction is limited relative to the original distribution, not to
a display white point. There is no clamp on the HDR pixel.

This refinement requires all four coverage sites, a normal map and
a minified footprint. Partial coverage uses the existing edge path.
The effect fades out on rough surfaces, extreme curvature and wet
overrides. It does not change indirect reflections, clearcoat, 1×,
or saved material parameters.

The geometry-only and slope filters above need no extra texture reads.
This **additional** estimate can cost sixteen normal and sixteen roughness
samples per qualifying fragment, shared by the lights, plus arithmetic
inside the direct-light loop. It adds no render target. Measure GPU
frame time on the target hardware before selecting a performance preset.
