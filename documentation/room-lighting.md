# Baked room lighting

Use a **Bounds Volume** for each enclosed room that needs color bounce and local reflections. Enable **Room Lighting** in Details, leave rotation at zero, and fit the volume to the inside walls. A capture shoots rays from its center, so don't put the center inside a solid mesh. Neighboring volumes must not touch or overlap; leave a narrow gap at each dividing wall.

Choose **Build > Bake Room Lighting**. The editor traces light in the background and reports when the bake is ready. Use visible **Static** mesh actors for the floor, walls and sources. An unanimated, visible Static point, spot, rectangular, or non-atmosphere directional light can contribute. Masked surfaces use their alpha cutoff; glass and other alpha-blended surfaces do not act as baffles in this bake.

New bakes include a second diffuse bounce: reflected light from a first surface can reach another static surface before being captured by the probe. The background bake takes more CPU work, but the viewport and render still sample the same probe data, with no added render pass or cache growth. Existing caches still open; choose **Bake Room Lighting** again to get the second bounce. This is bounded, room-scale lighting, not dynamic global illumination, per-object contact shadows or a lightmap.

Move the camera and compare a matte surface with a rough metal surface. The matte surface receives directional diffuse bounce, while roughness blurs the local reflection. Close a room with real mesh walls, not the Bounds Volume itself. The volume defines where to sample the lighting; it does not collide, cast shadows, or physically block lights.

Room lighting uses the same baked data in the main viewport, camera monitor, Animation Editor and movie rendering. It overrides ambient sky within the volume but does not disable separate direct lights. Existing projects stay unchanged until a room bake is authored. Static scene edits invalidate the current bake; choose **Bake Room Lighting** again. **Clear Room Lighting** removes the derived cache, not the volumes or scene. The cache is level-specific and reloads when the same scene is opened. Project ZIP files include the saved volumes and content, not derived probe data; rebake after extracting a ZIP.

Rust3D supports up to four non-overlapping, axis-aligned rooms. It approximates reflections with a box-projected, roughness-filtered 32×32 HDR cube per room. It does not bounce dynamic light, light through glass, or replace direct shadows. Textures are sampled into a small capture; very thin details may not appear. The nominal six-mip cube payload is 65,520 bytes per room before driver allocation overhead. There is no full-scene real-time GI pass.

## Skylight through openings

For an interior with windows or an open roof, enable **Details > Room Lighting >
Bake Skylight Through Openings** on its Bounds Volume, add a visible **Static Sky
Light**, and rebuild. The baker uses its color and intensity as a uniform upper
hemisphere. It adds that light only in directions not blocked by static geometry,
including objects outside the volume. Light from the sky can reflect off the
floor or walls into the probe rather than lifting all shadows uniformly. Rooms
with the option off keep the old bake. Moving or animated lights don't contribute.

Rebuild any room with nonzero sky input after upgrading. At the first
reflecting surface the baker now checks 32 sky directions distributed
over the part of the diffuse lobe above the horizon. With no blockers,
a vertical wall receives half the sky contribution of a horizontal floor.
The additional checks increase CPU baking work, not runtime GPU passes.
The existing local-light and extended diffuse paths keep their original
sampling sequence.

This is baked lighting, not Lumen, a dynamic sky, an HDRI bake, or a glass
transmission simulation. An open mesh can admit light even where it looks
closed; alpha-blended geometry is non-occluding. One probe still serves the
whole volume, so it cannot reproduce the exact brightness falloff from every
window. The cache size and runtime sampling are unchanged.

## Spatial diffuse bounce

For one open, enclosed room, turn on **Details > Room Lighting > Spatial
Diffuse Bounce** and rebuild. Rust3D traces eight additional diffuse samples
at the centers of a 2×2×2 grid and blends them per shaded position. The
existing center reflection capture remains unchanged. This works with or
without baked skylight, in the viewport and Movie Render Queue.

Use separate volumes for rooms divided by a wall. Interpolation inside one
volume does not resolve interior partition visibility, and a sparse grid is not
a substitute for texel lightmaps or dynamic GI. Keep the capture region out of
dense solid geometry. Bakes take more CPU time. There are no new passes or
reflection textures; the new spatial cache costs 1,284 bytes per room
(including the flag in a cache containing any spatial room), and the room
uniform is 5,840 bytes total. With the option off, the single-sample mode and
old cache format are retained.

Spatial captures use a small geometry-aware search. A candidate too close to an
opaque surface, or blocked from the volume center by one, is moved to the
closest clear candidate in the same subvolume. If there is no clear candidate,
that slot uses the central probe. The nominal interpolation grid and the
reflection cube do not move. Rebuild older spatial room caches to use the new
placement; single-sample room caches are unaffected. This is only a
bake-time placement check, not a substitute for separate volumes on opposite
sides of a wall or for per-pixel visibility.

On rebake, heavily obstructed subvolumes now search a wider range inside their
own octant before falling back to the center. The actual sample origins are
saved with the grid. Mixing still follows the nominal grid, but samples behind
the receiver normal contribute less, avoiding a hard on/off edge while the
camera or a character moves. This does not trace receiver-to-probe visibility;
a partition still needs separate room volumes. Runtime uses the same textures
and adds 512 bytes to the four-room uniform. Bake again to update spatial
caches; single-sample projects do not need to rebuild.

## Moving edges with 4x MSAA

When only part of a pixel covers a surface, the renderer uses a covered
position for baked diffuse lighting. This avoids sampling a neighbouring
room or exterior just because the pixel centre lies off the surface.
Direct shadows and normal-map derivatives keep their original sampling.
No new setting or rebake is needed. This does not filter texture shimmer
or replace temporal AA.

## Experimental static probe visibility

With Spatial Diffuse Bounce enabled, turn on **Probe Visibility
(Experimental)** and choose **Build > Bake Room Lighting**. New bakes use
a 16×8×16 visibility grid (X, Y, Z). This makes it easier to distinguish openings
from the solid wall beside them without increasing the number of light
probes. The baker traces from eight sample origins to each cell centre
(up to 16,384 segments per room, previously 4,096). The editor and
headless baker skip this step for rooms with visibility disabled.

At render time, the shader still reads eight neighbouring masks. It
downweights samples hidden behind the receiving surface and falls back
to normal-aware blending when too little evidence remains. No extra
reflection textures or passes are required. The four-room uniform uses
14,032 bytes, below the 16 KiB limit.

Fine grids also use the receiving surface's geometric plane to reduce
light from probes behind small opaque details, even when all nearby cells
miss that detail. The fade leaves front-facing and grazing paths alone,
has a 4 mm near-plane allowance, and retains a minimum weight to avoid a
hard cutoff. It changes the relative contribution of probes; it cannot
make a correct sample appear when none of the probes can see the surface.
On the front side, a continuous confidence curve favours links supported
by most of the local coverage and reduces weaker contributions. In
enclosed areas the curve is less strict, so one of the few remaining
clear paths is less likely to be lost. Fully open and sealed links retain
their original front weights. When the nearest probes are behind a
partition, a clear front probe outside the usual interpolation region can
now prevent a fallback to those hidden probes. This requires more than
half of the local coverage and fades in gradually. If no probe has usable
support, the original fallback still applies. No rebake is needed for
an existing 16x8x16 cache.

Saved scenes and cache keys are unchanged. Existing 8×8×8 caches render
at their original resolution until you rebake. A cache containing a new
grid uses format 7, with a 2,048-byte visibility slot per room instead of
512 bytes. Earlier engine builds need to rebake such a cache.

The approximation does not resolve sub-cell occluders, moving objects or
multi-bounce paths behind corners. Leave it off when a large volume has
complex partitions; use separate room volumes or a denser future probe
system. It is opt-in until broader scene validation and real GPU timing.

## Experimental extended diffuse bounces

Enable **Details > Room Lighting > Extended Diffuse Bounces (Experimental)**
and choose **Build > Bake Room Lighting**. The existing two-surface
diffuse path becomes a path with up to four surface interactions, including
emissive materials and unoccluded sky. Each further cosine-weighted
reflection multiplies the transported light by the surface diffuse albedo.
The original 16-ray secondary gather remains the path budget; additional
segments do not spawn a branching ray tree.

The CPU bake may take significantly longer. There are no new runtime
GPU passes, probe textures, or cache bytes. Work on saved scenes using
the same setting in the headless bake. It is disabled by default; old
projects and cache keys are preserved, while opting in invalidates the
old derived cache and requires a rebake. Both viewport and export
consume the same baked probe data.

This is not dynamic GI, ray-traced reflections, translucency, or per-texel
irradiance. The static probe grid, material approximation, and light
sampling can still over or underestimate local illumination. Leave it off
when the simpler bake is closer to the desired physically matched result.
Behavior reference: [Epic Lightmass bounce controls](https://dev.epicgames.com/documentation/unreal-engine/static-light-mobility-in-unreal-engine).

## Consistent rough reflections

Room probes and HDRI now share the integrated GGX environment response,
including a broad multiple-scatter energy term. The shader allocates
remaining energy to diffuse reflection to prevent a white rough conductor
from darkening artificially, without removing real tinted-metal absorption.
The local probe takes precedence regardless of the HDRI setting; toggling
an unrelated HDRI no longer changes its reflection coefficient. No rebake
or scene setting change is required for this shader correction.
The constant-light furnace passed on Quadro P1000, but room reflection
parallax and sparse-capture resolution still approximate the scene.

## Experimental depth-corrected reflections

Enable **Details > Room Lighting > Depth-Corrected Reflections (Experimental)**,
then rebuild the room lighting. The centre capture records radial first-hit
distance from the same static, opaque/masked geometry that supplies the
reflection color. The glossy shader searches for the reflected ray's
crossing of this captured depth shell, rather than assuming all reflected
objects are on the Bounds Volume faces. This can retain an off-camera
object's local parallax on a floor or wall mirror.

The correction is strongest below roughness 0.18, fades to box projection
by roughness 0.45, and falls back to box projection when the receiver is
behind the captured shell or the hit has inconsistent depth. It uses
24 bounded steps and up to five refinement steps, with a nearest depth
sampler (no blending depth silhouettes). No new render target, cube
texture or GPU pass is required. The existing level-zero HDR cube alpha
stores normalized radial distance. The version-five derived cache includes
an explicit depth flag and previous optional fields; older versions still
load and disabled projects keep their original cache keys and format.
The setting applies to both editor and headless baking.

This is one static, low-resolution depth capture, not dynamic or multi-view
ray tracing. Objects hidden from the capture and moving reflectors still
cannot be recovered reliably; grazing/silhouette hits, very small blockers,
and temporal motion need broader validation. Additional glossy shader
samples have a cost; leave the option disabled when box projection is
adequate. SSR remains a separate screen-space approximation.

### Higher-detail depth capture

With Depth-Corrected Reflections enabled, select **High Detail Reflection
Capture (64px)** and rebake to capture glossy radiance and radial distance
at 64x64 per cube face. It defaults off, preserving the original 32px mode.
Diffuse SH
retains the original 32x32 centre sampling grid; the existing spatial
16x16 diffuse samples are not changed. A bounded four-worker CPU capture
preserves ray order. Only opted-in rooms become higher resolution; a mixed
probe array uploads ordinary 32px bakes starting at mip 1, with both
radiance and nearest-depth addressing adjusted. The low-resolution probe
continues to sample the same angular mip levels.

The finer query uses up to 48 depth steps and six binary refinement steps
with a tighter texel-scaled depth tolerance. If the hit is uncertain and
the box wall lies behind a nearer captured surface, it falls back to the
unprojected environment direction rather than projecting that foreground
surface onto the room wall. Old 32px bakes keep their original behavior.
Version-six derived caches store an explicit resolution for each probe;
v1-v5 are still readable. Only high-detail rooms get a new bake fingerprint:
choose **Build > Bake Room Lighting** to enable that quality tier. Switching
back to 32px restores the old depth-mode cache identity (rebake as needed).
No extra textures or passes. A four-room mixed/high-resolution cube array is bounded at about
1 MiB of raw radiance/depth payload; extra CPU bake work and glossy
shader queries are still real costs.

## Matching a point or spot lamp by power

Select the light and enable **Details > Inverse Square Falloff**. Enter
**Source Power** in equivalent radiant watts (not a bulb's electrical
wattage). It edits the same value as **Intensity** in Details and the
Light Mixer. There is no extra multiplier, file format change, or automatic
change to old project brightness. Rebuild static room lighting after editing.

The reference is a white isotropic point source before tint, distance
window or spotlight masking. At one metre it gives W/(4π) incident power
per unit area. Rust3D uses a π-scaled material response, so its relative
intensity is W/(4π²). A narrower spot masks more light, it does not
redistribute the same flux into a smaller cone. This is not a conversion
from lumens, measured IES data, or a guarantee of matching another renderer's
falloff, near-source model or indirect light.

## Small bright mesh lights

For a light strip, sign or luminous panel, use a visible **Static** mesh
inside a Room Lighting volume. Set the material's emission, then choose
**Build > Bake Room Lighting**. Rebuild older bakes with bright emitters
before comparing shots. The camera does not need to see the panel for a
matte surface inside the same volume to receive the baked light.

When the brightest authored emission channel exceeds 1, the baker aims
extra samples at these surfaces as well as sampling the normal cube grid.
Only the diffuse estimate changes. This helps when a small emitter falls
between grid directions, or fills much less than a cell but hits its centre.
The sampler checks the nearest surface and respects alpha cutouts and room
boundaries. Extra CPU work is bounded to 256 primary visibility samples per
probe position across all eligible emitters, not per light or per frame.

This is **static** lighting. Changing emission, moving a blocker or turning
a light off still requires a rebake. Tiny bright patches in otherwise dark
textures, many small emitters competing for samples, and sharp glossy
reflections can still lose detail. No extra runtime textures or passes.

### Signs and other partially glowing surfaces

Use a material with an emissive texture rather than making the whole mesh
glow. For example, put a thin bright stripe on a dark sign. With emission
above 1 on at least one channel, **Build > Bake Room Lighting** now directs
more samples toward the bright areas. Rebuild older bakes that use these
textures. No new material toggle is needed.

The baker estimates brightness on equal-area patches of each eligible
triangle using the emissive UVs, texture filter and alpha cutoff. It shares
up to 32,768 patch samples per room across probe locations and bounces.
This adds CPU setup and lookup work, not another rendering pass or a larger
saved probe. Very fine details between samples can still be missed. Faces
too small for a 16-cell allocation keep uniform area sampling. This does
not animate the lighting or make a sharper mirror reflection.
