# Landscape layout and environment lights

## Landscape layout

In **Landscape > Manage**, start a new terrain or choose **Resample to Fit** for
a new import. **Size from Sections** calculates the actual editable width and
depth from section quads, sections per component, and component counts.

- Each axis has `quads per section × sections per component axis × components + 1`
  samples. The extra sample is the far boundary, not an extra grid cell.
- For example, 63 quads, 2 × 2 sections, and 2 × 2 components yield 253 × 253
  samples. At one metre per sample, the surface spans 252 × 252 metres before
  applying the actor scale.
- **Use Layout** writes the calculated component size and sample counts into the
  existing creation form. **Original** heightmap import still keeps the file's
  native dimensions. The editor rejects a layout larger than its editable limit.
- The section setting is a sizing tool, not a new subsection rendering or LOD
  system. Existing sculpt, paint, component, and heightmap controls remain
  available and do not change solely because you opened the calculator.

## Environment Light Mixer

Open **Window > Environment Light Mixer**. Create individual missing roles or
take **Add Missing Environment Actors** to complete the setup in one action.
The mixer edits existing scene actors directly and leaves their settings intact
when adding other actors.

- Atmosphere Sun: pitch, yaw, light intensity and color, and supported shadow
  controls. A regular Directional Light is not silently converted.
- Sky Light and Sky Atmosphere: editable fill and sky settings.
- Exponential Height Fog: height, density, falloff, and color.
- Volumetric Clouds: coverage, opacity, altitude, thickness, and wind.
- Visibility toggles affect rendering. **Locate** selects the actor in the
  Outliner. Save the scene to persist your edits.

When several actors share the same role, the mixer shows the first visible one
(or the first matching hidden one). Other actors can still be edited in the
Outliner and Details.

### Fog and aerial haze

- Select **Sky Atmosphere** in the Outliner. **Aerial Haze** scales the haze on distant objects without changing the sky. Set it to **0** for a clear comparison, or increase **Haze Start Distance (m)** to keep more of the foreground clear.
- Select **Exponential Height Fog** to change ground-level fog density, falloff, and color independently. For a fog-free export, set both **Aerial Haze** and **Fog Density** to **0** in the scene, not just in the viewport's Show menu.
- Older scenes retain their original haze scale and start distance when opened. Both controls are scene settings evaluated by the viewport and movie renderer.

### HDRI lighting

In the mixer, open **HDRI Lighting → Import HDRI** and choose a 2:1 equirectangular Radiance `.hdr` panorama with linear Rec.709/sRGB primaries. Rust3D copies the panorama into the project's Content folder and prepares diffuse lighting and roughness-filtered reflections in the background. The panorama midpoint points down world −Z at zero yaw. Use **Intensity** to set a relative lighting scale, **Yaw** to turn the whole probe (diffuse and reflections rotate together), and **Show HDRI background** to show the panorama as the sky. The HDRI replaces the analytic Sky Light fill and the fallback sun, not authored directional, point, spot, or rect lights. Remove it to restore the existing analytic sky. Use separate fog and atmosphere controls as needed. HDRI and baked room reflections share the energy-compensated GGX environment response, so very rough white metals retain incident energy without artificially brightening tinted metals. This uses the existing integrated lookup and diffuse irradiance, not ray-traced reflections.

The settings survive save/reopen and undo. The main viewport, camera inset, shot monitor, and movie export use the same baked probe. Export won’t start while a panorama is still loading or unreadable, so it never silently uses different lighting. Include the project's Content folder when sharing the scene. The optional background uses the same compact 128-pixel-per-face cube as the lighting probe, not the original panorama resolution. This is distant environment lighting, not indoor bounce lighting, refraction, or exact cross-engine photometric parity.

### Seasons

Choose **Window > Environment Light Mixer > Season** to switch the Landscape
and compatible foliage between Spring, Summer, Autumn, and Winter. Spring
brightens the greens; summer deepens them and warms the ground; autumn turns
leaves amber; winter adds slope-aware snow on native Landscape. Leaf tints affect green pixels on lit alpha-cutout materials, not arbitrary opaque meshes. **Off** restores the authored materials.
The season is saved with the level and shared by preview and exports. It does
not start rain or snowfall, alter weather timing, or change the mesh geometry.
Use **Weather** separately for cloud cover, fog, rain, and wind.
