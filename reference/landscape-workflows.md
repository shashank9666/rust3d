# Landscape workflow reference

Review: the five official pages below, including 35 article images and resource thumbnails. Image numbers are one-based, in page order (site logos excluded). This records what the figures demonstrate; reference artwork is not stored in the repo.

## Creating landscapes
[Source](https://dev.epicgames.com/documentation/unreal-engine/creating-landscapes-in-unreal-engine)

- Enter via the mode menu or Shift+2. Manage hosts New, Import and component operations, separate from Sculpt and Paint. Existing landscapes are chosen from the Landscape Editor selector.
- New has Create New and Import from File, followed by material and layer setup, three transform rows, section size, subdivision preset, component counts, resolution and total components. The example uses 63 quads per section, one section per component, and 8 by 8 components; shared boundaries give 505 by 505 vertices. Section size affects LOD and culling, not just world scale. Partition sizing appears only for partitioned worlds.
- Before committing, the viewport previews a green component grid with a transform gizmo. Fill World changes sizing; Create commits. A flat plane without an assigned material uses the default surface; layered materials need corresponding layer data.
- Figures: 1 green grid banner; 2 mode switcher and shortcut; 3 Manage selected in the pane; 4 existing Landscape selector; 5 full creation form with grid preview; 6 extra partition rows; 7 dimension/readout and action close-up; 8 green live grid and gizmo; 9 material picker highlight; 10 completed flat surface. The page separately embeds a transform video.

## Custom heightmaps and target layers
[Source](https://dev.epicgames.com/documentation/unreal-engine/creating-and-using-custom-heightmaps-and-layers-in-unreal-engine)

- Elevation data is best preserved as 16-bit grayscale; 8-bit grayscale is typical for material weights. A sculpt edit layer is not a named shader target layer. The material graph exposes named targets, Layer Info assigns their saved data, and Paint edits the selected target. An uninitialized layered surface may appear dark.
- Weightmap dimensions should match the terrain grid. The illustrated mismatch warns of a pad or crop rather than silently scaling the layer. Keep the source dimensions readable and ask before a destructive conversion.
- Figures: 1 banner; 2 forest and cliff reference scene; 3 grayscale document setup; 4 material graph with terrain coordinates, three textures and a blend; 5 assigning the material with a dark unpainted preview; 6 creating a Layer Info asset; 7 populated Target Layers list; 8 mismatch dialog with explicit choices; 9 editing link thumbnail; 10 Paint Mode thumbnail; 11 creation grid thumbnail.

## Heightmap import and export
[Source](https://dev.epicgames.com/documentation/unreal-engine/importing-and-exporting-landscape-heightmaps-in-unreal-engine)

- Import a new terrain under New > Import from File, or modify one under Import > Import. Inspect dimensions and orientation before committing. Black is low, white high; keep 16-bit samples where possible. PNG, R8, R16, and RAW with companion metadata are distinct inputs. Vertical scale maps normalized heights into world units; do not change it implicitly when fitting X/Y.
- Existing-terrain modes distinguish native-sized placement, expansion, resampling, and subregion placement. Layer and region controls are independent; snapping may be off or aligned to vertices or components. Export runs from the same panel and can save the combined elevation or a selected edit layer and weights. Single PNG/R16 differs from tiled export.
- Figures: 1 finished landscape banner; 2 grayscale elevation example; 3 New import form with file row, grid settings, transform, Fit To Data and edit layers; 4 existing Import with radio selector, type, flip, resolution, reset location and gizmo snapping; 5 Export beside Import with output path and layer/region options.

## Custom landscape importers
[Source](https://dev.epicgames.com/documentation/unreal-engine/creating-custom-landscape-importers-in-unreal-engine)

- This page describes an extension contract, not another menu. Height and weights expose format information and validation before decode, and optionally export. Height samples are 16-bit; weight samples are 8-bit and tied to a named material target. Validation can return a diagnostic and possible resolutions; decode takes the expected resolution, and export includes scale. Rust3D keeps native codecs separate from the panel without a plug-in ABI.
- Figure 1: decorative city banner only.

## Mesh Terrain
[Source](https://dev.epicgames.com/documentation/unreal-engine/mesh-terrain-in-unreal-engine)

- Mesh Terrain is a separate experimental mesh workflow: overhangs, caves, cliffs, or irregular geometry require more than one elevation at a point. A partition definition describes sections and a base mesh; editor preview sections are separate from compiled output. Ordered, transformable modifiers change geometry or vertex weight channels without overwriting the base.
- Figures: 1 panorama banner; 2 full rocky valley with overhanging slab; 3 Mesh Terrain tool palette and modifier bounds; 4 stylized authored mesh islands; 5 partition-definition icon; 6 blended surface weights; 7 procedural query/write nodes; 8 virtual-texture icon. The six cards are links to extra tutorials, not six controls in the classic heightfield panel.
- Proposed native architecture: mesh asset and partition metadata, then ordered modifiers and preview, then weight channels and section rebuild. It does not use or replace the heightfield import UI.

## Rust3D status and UI checks

- Landed: Manage > New with Create New / Import from File; existing Landscape > Manage > Import with Import / Export. File picker and typed paths, orientation, source dimensions, Z scale, Original and Resample, and a live destination resolution readout. The new-landscape form has placement transforms and a green viewport footprint using the actual chunk boundaries. The same base data serves the viewport, sculpting, saves and recovery. Importing on an existing landscape retains sculpt deltas, tint and holes, and can be undone. Export writes combined local elevations to a new PNG or R16, without overwriting a file.

## Second native implementation pass

- New and Resize select a component extent. Resizing repartitions the 157-by-157 heightfield rather than scaling or resampling it. Select works on the map or in the viewport. Delete masks a component from mesh draws, height queries, and brush picking; Add restores the retained data within the original footprint. Layout and masks save with the project and support undo. Changing the component size requires restoring deleted slots first.
- Import can stitch same-stem coordinate-named tiles by matching shared border samples. Select any tile from a complete rectangle, inspect the stitched dimensions, then select Original or Resample. Flip Y applies after stitching. This is a single editable heightfield, not region streaming.
- Paint > Target Layers supports named 8-bit masks with color swatches, grayscale import/export, a selected-layer brush, and Shift to subtract. Masks blend into the landscape's vertex color and save with the project. This does not yet blend PBR texture sets per layer.
- Manage > Mesh Terrain is a separate authoring panel. The native arch and tunnel presets generate non-heightfield mesh geometry, with a reorderable local Elevate / Noise / Tint modifier stack. Bake places a mesh actor and saves a reusable recipe. Arbitrary input partitions, live preview of every modifier, spline/boolean mesh operators, and pixel-exact UI matching are still open.

## UI component pass: Landscape Outliner

The screenshots show a Landscape parent row that folds to reveal individual LandscapeStreamingProxy rows. Selecting a row highlights just that terrain block and shows its own header in Details. General/Actor/LOD/Misc examples are references for later Details passes; gameplay and HLOD controls are not part of this change.

Rust3D uses the existing, shared-heightfield render components for these children. Editor Preferences > Outliner > Show Landscape Streaming Proxies is on by default. The rows are inspectable and frameable, not independently transformable actors or disk-streamed regions. Component editing remains in Landscape Manage.

### Follow-on reference: Details panel

The Landscape screenshots show the selected-instance strip, its root component, search, and the category tabs. General shows separate location, rotation and scale rows; Actor shows identity and advanced metadata; LOD shows the limit and HLOD sections; Misc includes navigation and gameplay-only groups. Keep these separate from the proxy hierarchy.

The five later SM_SkySphere captures are Details references for static mesh actors, not the Landscape proxy inspector: (1) Physics solver/body settings and the Collision fold, (2) collision presets and disabled dependent controls, (3) per-channel trace and object response matrix, (4) advanced physics/collision rows and streaming overlaps, and (5) Rendering material slot controls, lighting, and advanced flags. Replicate the shared Details chrome and row layout first; only expose editable settings that the Rust3D renderer or physics actually honors.

### Static mesh Details screenshot ledger, continuation

1. Advanced lighting: distance-field shadow toggles and bias/visibility, triangle sorting and reverse culling, indirect cache and lightmap choices, shadow cache, emissive and indirect/distance-field contribution.
2. Shadow continuation: contact, self, far, inset, cinematic, hidden and two-sided shadows, group attachments, stationary sampling, static flag and channel 0/1/2.
3. Mesh Painting: vertex/texture painting and source texture; Rendering visibility and primitive data; Virtual Texture binding list.
4. Virtual Texture: main pass and three advanced numeric controls; collapsed Ray Tracing, Texture Streaming, Material Parameters and Mobile groups.
5. Expanded Ray Tracing and Texture Streaming show WPO/far field, group/culling, instance exclusion, distance multiplier and forced mip streaming.
6. Expanded Material Parameters and Mobile show caching and CSM receive.
7. Earlier static-mesh captures cover Materials / Lighting, Physics solver and body options, Collision presets and response matrix, overlaps and advanced collision. Earlier Landscape captures cover parent/proxy layout, General transform, Actor metadata, LOD/HLOD, and Misc groups.
Native controls in this pass: rendered visibility, existing material-slot editors, and existing native physics settings. Unsupported engine-specific properties are reference-only. The broader Details layout, individual specialized control geometry, per-actor shadow options, mesh-paint texture pipeline, streaming and ray-tracing backends are not considered complete.

### Streaming and World Settings screenshots

1. Actor Streaming: HLOD component/actor and layer, runtime grid and spatial load, assigned and external data layers.
2. World Settings top: partition setup and runtime hash, runtime partitions and transformer stack, the default HLOD layer, Game Mode, and initial Physics rows.
3. World Physics continuation, physics classes, Lightmass, client streaming volumes and Kill Z.
4. VR scale, volume-lighting range, precomputed visibility, broadphase, network and foliage grid.
5. Landscape spline grid, navigation cells and data layers, distance-field rendering settings, Nanite and Audio.
6. Audio, Tick, Bookmark, Networking, AI and the next World Partition group.
7. Bottom: default bookmark, network roles, partition defaults, runtime/editor-only asset user data, and Cooking.
World Settings uses the same search and foldable rows. Animation frame rate remains editable; non-native systems are shown as disabled references, not simulated.

### Further editor screenshot references

- Directional light: Light, editor billboard, HLOD, Lightmass, Light Shafts, Cascaded Shadow Maps, Distance Field Shadows, Ray Tracing, Atmosphere and Cloud, Performance, Light Function, Tags, Cooking, Physics, Networking, Actor, World Partition, LOD, Asset User Data, Navigation, Level Instance, and Data Layers. Compatible light properties are editable; UE-specific controls are cataloged as reference only. The sky is procedural, not an imported sky sphere mesh.
- HLOD Outliner: HLOD > HLOD0_Instancing > signed OpenWorld_MainGrid coordinates. Rust3D documents actual occupied 64-unit editor cells based on enabled Landscape component centers. It does not bake or stream HLOD proxies.
- Outliner controls: filter menu and options; add folder, create nested folder, rename, group, ungroup, move, and reorder. The reference also shows specialized loading, revision control, editor context, custom filters, and data-layer controls; those are not provided by these folders.
- Viewport Scalability: Default/Low/Medium/High/Epic/Cinematic/Auto, row-level tiers, performance monitor and preview resolution. The screenshot includes GI, Reflections, Textures, Foliage and Landscape tiers and a Play-In-Editor section. Rust3D only enables controls with a native effect.
- Viewport Show: searchable common flags, defaults, stats, and grouped flags for Sprites, Foliage and Volumes. Screenshot-only controls that have no native behavior are disabled.
- Window layouts: one pane, two splits, four three-pane arrangements, five four-pane arrangements, Immersive View F11 and Restore All Viewports. Window > Layout can restore defaults. Content Browser can float inside Rust3D and snap to top or bottom.
- Latest toolbar references: Transform Tools (modes, coordinate system, gizmo and selection groups); Snapping (surface, location, rotation, scale, actor, socket, vertex and planar); rotation increment and divisions of 360; Add > Volumes (navigation, HLOD, precomputed visibility, audio, blocking, camera, culling, physics, Kill Z, streaming, Lightmass, location, mesh merge, damage, post process, trigger, logger, volumetric, minimap, water, and PCG).
## Water system reference

Reference: https://dev.epicgames.com/documentation/en-us/unreal-engine/water-body-actors-in-unreal-engine

The latest viewport screenshot is a lake-like body with a clear green shallows-to-depth transition, windswept ripples, warm elongated sun glint, and terrain occlusion. The native first pass exposes **Add > Visual Effects > Water Body Lake**. Set water level with Location (vertical Z in the editor), rotate the rectangular footprint with yaw, and edit Width, Length, Ripple Strength, Wave Speed, Depth / Clarity and both colors in Details. The viewport and MP4 export share wave sampling and current directional light; opaque scene depth drives the color/opacity transition. Reflections currently approximate the sky and sun, not nearby objects. Overlapping transparent objects, underwater rendering, river splines, and ocean tiles are outside this first pass. On Windows this pass uses DirectX 12; Vulkan still opens existing scenes, but the lake pass is disabled and a movie containing visible water cannot be exported on that backend.

Verification: save/reopen the actor, compare two frames at different sequence times for motion and matching viewport/export behavior, rotate the sun and verify moving glint, check that nearshore colors follow depth and land occludes the water.

### Next workspace references: Build, Actor, and Blueprints

- **Build**: searchable, scrollable sections for Level, Lighting (bake, quality, info, error colors and stats), Reflections, Visibility, Geometry, Navigation, PCG, World Partition and Texture Streaming. Rust3D already has a directional bake; don't label it a reflection, visibility, navigation, or HLOD build.
- **Actor**: search plus asset, view, and actor options. Prioritize browse/edit the selected asset, frame selected, move camera/object, edit, visibility, transform, snapping and grouping. Selection-sensitive unsupported items should remain disabled rather than calling unrelated commands.
- **Content Browser**: Favorites, project tree, Add/Import/Save All, breadcrumbs, search/filter, dock control and a Blueprints folder with a Blueprint Class asset tile. Rust3D's current graph is scene data, not a reusable class asset. Keep an open-scene-graph entry distinct unless reusable graph assets and actor instances are implemented.
