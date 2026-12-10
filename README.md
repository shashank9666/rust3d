# Rust3D

Formerly Rust Engine 5. Existing scene, autosave, and project-settings formats are unchanged. The default Windows executable from a release build is `target\release\rust3d.exe`.

An animation-first native Rust editor. It combines a GPU viewport, a Content Browser, an Outliner, and a Sequencer for camera cuts and movie export. It is not Unreal Engine, is not affiliated with Epic Games, and does not include gameplay systems.

## Run the editor

Install Rust stable and the platform's native compiler/linker (the FBX/OBJ parser includes C code). Use a system with a wgpu-compatible graphics adapter and drivers. From the repository:

```sh
cargo run --locked --release
```

With no arguments, the editor shows a splash, then opens the **Project Browser**. From **Home** or **My Projects**, choose **New Project** to open the modal. Drag its title bar to reposition it; **Create** stays inside the app window. Starter templates are in the middle, their preview and defaults are on the right, and name/location are along the bottom. **Landscape** is selected by default. Pick **Blank** for an empty viewport. Enter a name and an existing location, then click **Create**. This saves and opens the selected template in a new folder. To reopen, select a recent project or specify a project folder or its `scene.re5.json`. Recent projects persist per user. You can still pass an existing project path or a workspace directory as the optional command-line argument to skip the Project Browser.

From the editor, **File → New Project…** and **File → Open Project…** return to the Project Browser. The editor asks before leaving a project with unsaved changes. The browser follows the project name/location, Create, Recent Projects and Browse workflow in Epic’s [Creating a New Project](https://dev.epicgames.com/documentation/unreal-engine/creating-a-new-project-in-unreal-engine?lang=en-US) and [Opening an Existing Project](https://dev.epicgames.com/documentation/unreal-engine/opening-an-existing-unreal-engine-project?lang=en-US) guides. It uses original Rust3D artwork, not Unreal’s branding.

The editor separates its menu and level tab from the compact action strip and the viewport toolbar. The File, Edit and Window menus cover import into the level, duplicate/delete, preferences and Content Browser visibility. Windows Import uses a native multi-file picker filtered to GLB, FBX, VRM and OBJ. The path dialog remains available on other platforms; drag-and-drop works independently of the picker. Drop **fixtures/demo/Studio sculpture.obj** directly over the viewport to import it and place it in the scene. Drop a model outside the viewport, or use **Import**, to add it to the Content Browser without creating an actor. To place an existing mesh, drag its tile into the viewport or use **Add to Scene**. Double-click an imported mesh tile to inspect it in the Static Mesh Editor. The Materials and Textures filters show the dependencies that were imported with a mesh.

- Open **Content Drawer** with the status bar or **Ctrl+Space** (**Cmd+Space** on macOS). It overlays the existing layout and closes on a click away or Escape. **Dock in Layout** creates a resizable Content Browser. You can still open the temporary drawer over it; each keeps its own folder and filters while both are open. Close the docked browser with its **×** or use **Window → Content Browser → Content Browser 1**. See Epic's [Content Browser workflow](https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-in-unreal-engine).
- **Show → Grid** toggles an editor-only ground grid without changing snapping. Lines are world-aligned and fade toward the horizon; tenfold spacing changes blend smoothly as you zoom. Blank projects start with the grid on and Landscape projects start with it off. This follows the separate visibility and snapping controls documented in [Unreal Engine Viewport Show Flags](https://dev.epicgames.com/documentation/en-us/unreal-engine/viewport-show-flags-in-unreal-engine) and [Viewport Settings](https://dev.epicgames.com/documentation/unreal-engine/API/Editor/UnrealEd/ULevelEditorViewportSettings?application_version=5.8).
- In the **Viewport**, right-drag to look around, **Alt+left-drag** to orbit, middle-drag to pan, and press **F** to frame the selected object. Click a mesh to select it. Use **Q** (Select), **W** (Move), **E** (Rotate), or **R** (Uniform Scale), then drag the appropriate gizmo handle. **Esc** cancels an in-progress gizmo drag. Switch **Lit / Unlit** to preview lighting or show material colors without lighting.
- In the **Outliner**, click the name or type to select an object, filter the list, or use the eye to toggle visibility without selecting it. A viewport pick reveals the corresponding row, expands its parent if needed, and opens **Details**. It clears the search only if the filter would hide the picked actor.
- **Edit → Editor Preferences** (Ctrl+Alt+E) lets you set location, rotation and uniform-scale snap increments. **Apply** saves the settings for this project. Fields take inspiration from [Epic’s actor snapping documentation](https://dev.epicgames.com/documentation/unreal-engine/actor-snapping-in-unreal-engine).
- **File → Save Project** (Ctrl+S) writes `scene.re5.json` to the project folder. Source meshes are copied into its `Content/` folder. Launch with the same project directory to reopen. The editor prompts before closing over unsaved scene edits.
- **Autosave** runs every minute while the project has unsaved changes. It writes a separate `scene.autosave.re5.json` recovery copy, without overwriting the manual save. When you next open a project with a newer recovery copy, choose **Recover Autosave** or **Open Last Save**. Recovery stays unsaved until you use **Save Project**. An explicit discard removes this editing session's recovery copy. Temporary poses are not autosaved until keyed.

## Pose a VRM avatar's left hand

Select a rigged VRM avatar, open **Sequencer → Pose**, and drag the X/Y/Z
values to put a left-hand target at the playhead. **Set Key** records the
displayed value without moving it; **Key Current Wrist** records the wrist
from the original body pose. Click the **Left Hand IK** track to seek.
Targets interpolate in model space and hold after the last key. They affect
the viewport and MP4 renderer. The arm preserves its length and clamps to
its reach; this is not a full-body rig or a world-space pin.

## Key camera lenses

Select a Cine Camera and open **Sequencer → Lens**. Set independent keys
for focal length, focus distance, or aperture at the playhead. Click a
marker on its timeline row to jump back and edit it. Values interpolate
linearly; movie export also samples between frames for shutter blur.
Enable **Depth of Field** to see focus and aperture changes. With a focus
track authored, the viewport focus picker writes a focus key at the playhead.

## Pick focus from a camera

In a Cine Camera's **Details → Focus Settings**, choose **Pick Focus in
Viewport**. The main viewport pilots that camera. Click a subject inside the
camera frame to set manual focus and enable Depth of Field; **Esc** cancels.
Save Project to keep the setting. The picker uses mesh geometry, skips
alpha-blended surfaces, and does not check holes in alpha-mask textures.

## Freeze a character pose for set dressing

Scrub to a pose, select the rigged actor, and choose **Sequencer → Pose →
Freeze Pose as Static Mesh**. This creates a separate project GLB at that
frame, including skeletal clips, keyed mouth shapes, and the hand target
when present. The original rig and actor are untouched. Drag the new asset
from the Content Drawer to place copies. This freezes local mesh geometry,
not actor placement or transform keys. Save Project to persist the new asset.

## Frame finishing

Open **Edit → Project Settings → Rendering → Default Postprocessing** to
save vignette and film grain strengths for the project, or preview them in
the viewport's **Exposure** controls. Both default to zero. The effect stays
inside the camera frame and MP4 uses the same output pass. Grain changes
with the sequence frame and stays stable while paused.

## Aim the sun

Hover the free viewport, hold **Ctrl+L**, and move the mouse to rotate the first
visible Directional Light marked **Atmosphere Sun Light**. Release the keys to
resume navigation. The sky and live shadows follow the light; **Save Project**
keeps the new rotation. A sun with Transform keys should be edited in Sequencer.

See the [tutorial parity checklist](reference/tutorial-parity.md) for viewport,
modeling, and lighting coverage.

## Key an avatar's mouth shapes

Select a rigged VRM avatar and choose **Sequencer → Mouth → A / I / U / E / O** at the playhead. Add **Rest** to close the mouth; markers on the Mouth Shapes row are clickable. The editor blends between keys in the viewport and MP4 export. This supports authored vowel presets on skinned meshes in VRM 0.x and VRM 1.0. It does not analyze the audio or create keys automatically.

## Add dialogue to a movie

In **Sequencer → Audio → Add or replace WAV**, choose a mono or stereo 16-bit PCM WAV (8–96 kHz, up to 16 MiB). One dialogue section per sequence is supported. It starts at the playhead; the **Audio** menu adjusts its start or removes it, and clicking the green section jumps to its start. Save the project to keep the edit. A copy lives in the project's `Content/Audio` folder, so the original recording can move.

MP4 export mixes the section into the selected frame range as AAC, padding before and after it with silence as needed. A range outside the section exports without an audio track. The editor preview is still silent, and lip sync is not generated yet. See [Epic's Audio Track documentation](https://dev.epicgames.com/documentation/unreal-engine/cinematic-audio-track-in-unreal-engine) for the reference workflow and the [VRM expression reference](https://vrm.dev/vrm1/expression/) for vowel preset names.

## Shape transform key timing

Expand an actor’s **Transform** row to see the Location, Rotation, and Uniform Scale channels. Click a channel label or use **Curves** to open the Curve Editor. The channels currently share the existing transform key times.

Right-click a Transform key in **Sequencer** and choose **Linear**, **Hold**, or **Ease In/Out** for the segment leading to the next key. Hold stays still until the next key; Ease In/Out starts and ends the move gently. The choice is saved with the project and used in preview and movie export. Existing keys remain Linear until changed.

## Blend skeletal clips in Sequencer

Select a rigged actor with embedded clips and open **Sequencer**. On its **Animation** row, use **+** to insert a clip at the playhead. Drag the clip to move it, or right-click to edit its start, exclusive end, speed and looping. Overlap two clips to crossfade joint transforms; the amber line marks the blend range. An Animation row overrides the legacy single-clip preview when it has sections; gaps use the bind pose. Keep world movement on the separate Transform track. This uses the [UE5 Animation Track](https://dev.epicgames.com/documentation/unreal-engine/cinematic-animation-track-in-unreal-engine) workflow as a reference; root alignment, foot locking and retargeting are not part of this pass.

## Inspect meshes and edit materials

Select an imported mesh and use **Window → Asset Editors → Static Mesh Editor…**, or double-click its asset tile. The separate preview has its own orbit and zoom, mesh counts, UV display, and material slot inspection. Open **Material Editor…** for a live preview of the selected material slot. **Apply** updates scene instances; **Save Project** preserves the material settings without modifying the original model. The editor changes supported PBR parameters, not a material shader graph. See Epic’s [Static Mesh Editor](https://dev.epicgames.com/documentation/unreal-engine/static-mesh-editor-ui-in-unreal-engine) and [Material Editor](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-material-editor-ui) for the interface references.

## Add and Place Actors

Use the cube-plus menu next to the mode selector. Type to search or hover a category; clicking an item places it. The **Place Actors Panel** keeps the same searchable palette open for repeated placement and drag-and-drop. **Recent** includes recently placed actor types and meshes for this session.

- **Get Content** opens the importer, Content Browser, or the external Fab website. No Fab marketplace plugin is embedded.
- **Basic, Shapes, Geometry** create empty actors and editable meshes or brush primitives.
- **Lights** affect GPU preview: Directional, Point, Spot, Rect and Sky Light. Edit intensity and color in Details; local lights also have attenuation, spot angle, or rectangular size controls as applicable. Rectangular emission is approximated, not ray-traced. The viewport supports up to eight direct lights; see the static directional shadow bake below. A designated atmosphere sun casts live shadows; other direct lights use the static directional bake where eligible. See [Epic’s light type reference](https://dev.epicgames.com/documentation/unreal-engine/light-types-and-their-mobility-in-unreal-engine).
- **Cinematic** supplies Camera Actor and Cine Camera Actor (select **Pilot Camera** in Details and press **Esc** to exit), and a Level Sequence Actor linked to the project Sequencer. Camera FOV affects preview; Cine Camera aperture and focal distance drive the optional depth-of-field pass.
- **Media Plate** imports an upright still-image plate from PNG/JPEG with the original aspect ratio and embedded image. No video playback.
- **Visual Effects** supplies Exponential Height Fog and Sky Atmosphere preview controls. **Volumes** supplies a visible editable Bounds Volume, not a gameplay collision volume.

Gameplay triggers, camera rigs, and unsupported Unreal-only effects are shown disabled rather than silently creating placeholder actors.

## Organized imports and large scenes

The Content Browser groups each imported model under its source name, with StaticMeshes and, when present, Materials and Textures inside it. Select a folder in the tree or click its tile; Content returns to the root. Search and type filters find assets across folders from the root. These are virtual folders: the original project copy and its embedded maps stay intact. Existing projects get the same organization without a migration.

Landscape assets have a separate Landscapes folder. The viewport and export skip offscreen landscape sections and offscreen mesh instances using conservative bounds. This does not add landscape LOD, streaming, or automatic mesh simplification.

References: [Unreal Interchange folder settings](https://dev.epicgames.com/documentation/en-us/unreal-engine/python-api/class/InterchangeGenericAssetsPipeline?application_version=5.7) and the [Unreal Landscape Technical Guide](https://dev.epicgames.com/documentation/unreal-engine/landscape-technical-guide-in-unreal-engine). In existing scenes with a baked Landscape, rebake once after upgrading: the sectioned vertex layout changes the terrain's bake fingerprint.

## Imported material shading

Self-contained glTF binary assets also retain emissive factor and color texture, ambient-occlusion strength and linear red-channel texture, and the original Opaque, Mask or Blend alpha mode. Masked surfaces keep depth and cutout shadows; blended primitives are drawn back to front against opaque depth and do not cast live sun shadows. This is ordinary alpha compositing, not light transmission or refraction; intersecting transparent surfaces can still sort imperfectly. Emission does not cast light onto neighboring meshes. The material preview and MP4 capture use the same shader path.

## Outdoor lighting

New Landscape projects start with editable DirectionalLight, ExponentialHeightFog, SkyAtmosphere, SkyLight and VolumetricCloud actors under the Outliner's Lighting folder. On older outdoor projects, **+ Lighting** adds missing actors without replacing existing settings. In the sun's Details panel, choose Daylight or Sunset or edit its rotation manually. **Atmosphere Sun Light** links that directional light to the sky and cloud color. Distant terrain blends into the same atmospheric colors as the sky, not a screen-space blur.

The native cloud renderer integrates a procedural density field through a world-space layer, with softer distant haze. Add **Volumetric Cloud** or use **+ Lighting**, then edit coverage, opacity, layer altitude and height, and wind speed and heading in Details. Realtime free view advances with editor time; Sequencer, piloted cameras and MP4 evaluate at the timeline time. A bare landscape still uses a default sky and terrain-edge blend. This does not implement Unreal's multiple scattering or volumetric shadow renderer. See [Epic's Volumetric Cloud component reference](https://dev.epicgames.com/documentation/unreal-engine/volumetric-cloud-component-properties-in-unreal-engine?lang=en-US). SkySphere, HLOD and World Partition placeholders are not duplicated. The five starter actors follow Epic's [Open World Default Map](https://dev.epicgames.com/documentation/unreal-engine/world-partition-in-unreal-engine) and [environment lighting overview](https://dev.epicgames.com/documentation/unreal-engine/environmental-light-with-fog-clouds-sky-and-atmosphere-in-unreal-engine). The native procedural terrain retains its own dimensions and shape.

## Imported material shading

Self-contained glTF binary assets also retain emissive factor and color texture, ambient-occlusion strength and linear red-channel texture, and the original Opaque, Mask or Blend alpha mode. Masked surfaces keep depth and cutout shadows; blended primitives are drawn back to front against opaque depth and do not cast live sun shadows. This is ordinary alpha compositing, not light transmission or refraction; intersecting transparent surfaces can still sort imperfectly. Emission does not cast light onto neighboring meshes. The material preview and MP4 capture use the same shader path.

## Outdoor lighting

The first visible **Directional Light** with **Atmosphere Sun Light** enabled drives the sky and casts soft shadows from terrain and moving meshes. It uses a single fixed-size, camera-local GPU depth map, not a virtual or cascaded shadow system. Its shadows fade near the map edge. The live map takes precedence over a static bake for that sun; other eligible baked directional lights keep working. The viewport and MP4 capture share the same lighting path. Rough or metallic materials also pick up an approximation of the rendered sky when both Sky Light and Sky Atmosphere are present. This is not a scene reflection capture. Height fog and aerial haze blend the distant landscape into the horizon.

## Bake directional shadows

Add a visible **Directional Light**, then choose **Build → Bake Directional Shadows**. The editor precomputes static occlusion for that light once and uses it in the Lit viewport and MP4 export. Select a mesh or directional light and use **Details > Transform > Mobility** to choose **Static** or **Movable**. Static is the backward-compatible default. Movable and animated meshes do not cast into the cache, but can receive shadows from static set pieces. Only Static directional lights are eligible for baking. If you change the light direction or the static casting geometry, build again. The cache is saved beside the scene, separate from the scene file. Save your scene to open it with the same geometry and light direction next time. Missing or invalid caches never stop the project from opening. **Build → Clear Baked Shadows** removes the saved bake.

This is a direct-shadow cache, not bounced lighting or a saved lightmap. See the [Unreal lighting bake study](reference/ue5-lighting-bake-study.md) for the design and next tests.

## Landscape starter

The starter opens to an elevated native 3D view of original rolling checker terrain under a procedural daylight sky. Orbit, pan, or zoom to inspect it. A tiled stage is available for the earlier ground-level composition; it is not the focus of the default shot. Landscape and Tiled Platform are scene actors you can select, hide, move, or remove. Projects save the starter recipe and actor state, so the view can reopen without external assets. Existing projects are unchanged. Resize the divider between **Outliner** and **Details** to change their split.

Epic’s [Open World default map](https://dev.epicgames.com/documentation/en-us/unreal-engine/world-partition-in-unreal-engine#usingtheopenworlddefaultmap) was the workflow and appearance reference. This uses original meshes and shaders, not Epic's map, terrain materials, or renderer. It is a compact set for animation, not World Partition streaming or volumetric cloud simulation.

## Edit Modes

The top-left mode selector follows the order and keyboard shortcuts in [Epic’s Level Editor Modes](https://dev.epicgames.com/documentation/en-us/unreal-engine/level-editor-modes-in-unreal-engine) and the project’s screenshot reference. **Shift+1–9** switches workspaces. These are native tools for animation set dressing, not replicas of Unreal subsystems.

| Mode | Shortcut | What works |
| --- | --- | --- |
| Selection | Shift+1 | Select actors and use the normal transform tools. |
| Landscape | Shift+2 | Create flat terrain, use the Sculpt palette and shape/falloff controls, paint a surface tint, and save. |
| Foliage | Shift+3 | Pick an imported prop and click or brush-place copies on the terrain. |
| Mesh Paint | Shift+4 | Apply a per-actor material tint without changing its texture maps or asset instances. No vertex/texture brushes yet. |
| Modeling | Shift+5 | Author dimensioned box, plane, cylinder, cone, and sphere meshes. |
| Fracture | Shift+6 | Preview separated mesh sections without changing the scene. No geometry-collection authoring or physics. |
| Brush Editing | Shift+7 | Create and replace dimensioned brush boxes, ramps, and prisms. No CSG. |
| Animation | Shift+8 | Opens the transform Sequencer workspace. |
| PCG | Shift+9 | Scatter props with a repeatable seed and adjustable radius, density, and spacing. No graph editor. |

The **Sculpt** palette has Sculpt, Erase, Smooth, Flatten, Ramp, Erosion, Hydro, Noise, Visibility, Mirror, Copy, and Select. The brush can be circular, square, or diamond-shaped with a smooth, linear, spherical, or tip falloff. Adjust strength, size, falloff width, and clay buildup. Left-drag to paint or sculpt; **Shift** reverses Sculpt and can restore holes in Visibility mode. Ramp and Copy use two clicks. Flatten holds the first hit height for the stroke. **[ / ]** resize; **Ctrl+Z / Ctrl+Y** undo/redo; **Ctrl+S** saves the height, tint, and visibility edits with the scene.

This version supports one fixed-resolution heightfield with height and tint editing. Thermal and hydraulic erosion are local approximations, not Unreal's solvers. Texture-layer materials, Blueprint brushes, and external heightmap import are not implemented. See [Epic’s Landscape Sculpt Mode](https://dev.epicgames.com/documentation/unreal-engine/landscape-sculpt-mode-in-unreal-engine).

## Editor visibility and anti-aliasing

Open **Performance > Visibility & Anti-Aliasing**. The optional draw-distance limit skips objects and terrain sections fully behind a view-relative distance plane. It does not alter the projection's Far View Plane or MP4 export. Free View FOV also stays independent of Cine Camera lens settings. **Temporal AA (stationary)** combines four jittered frames once the view stops moving. Changing the camera, scene or grade resets the history to avoid trails. It does not yet provide motion-vector reprojection during camera or object motion. **Occlusion Culling (stationary)** asynchronously reduces opaque GPU depth into tiles and skips fully hidden bounds only while the view and all draw inputs remain unchanged. Moving the view or scene immediately invalidates the tiles. It is disabled in Temporal AA, gated Cine Camera views, and MP4 capture.

## Transform gizmos and world grid

Grab the thicker axis shafts or tips to move along one world axis; the center circle moves in the viewport plane. Nearly head-on perspective axes get a short depth grip. Rotation rings have a larger hit region, and every scale grip still scales uniformly. The gizmo, actor Details, orientation triad, and grid show Unreal-style axes (X red, Y green, Z blue and up), without changing project, renderer, or model-export coordinates. The world grid marks its origin, separate from the selected actor pivot. New projects use **10 cm** grid snapping; old project preferences are preserved, and **Translation snapping** in the viewport toolbar lets you pick **10 cm** manually.

## Modeling, model export, and simulation

- **Modeling Mode** (Shift+5) offers a tool rail for primitive creation, transforms, topology, normals and UVs. Choose a tool and click **Apply to Copy** to create a new GLB asset and use it on the selected actor without editing its original or other instances. Built-in assets are protected. Planar UV tools edit the base UV stream only.
- **File > Export Model** exports the selected static mesh in local coordinates. GLB preserves supported materials, embedded maps, normals, colors and UVs; OBJ is a mesh, normals and base UV export with no materials. Existing files are not overwritten. This does not export scene animation or rigging.
- **Add > Visual Effects > Particle Emitter** creates seeded, soft billboards. Set rate, lifetime, spread, velocity, size and color in Details, then scrub or play the Sequencer. Preview and MP4 compute the same timeline-driven effect; moving an emitter moves the front of this first implementation with it, rather than leaving world-space trails. Up to 16 emitters and 192 live particles per emitter.
- **Details > Physics** on an editable scene mesh offers a static collider or simulation. Simulated bodies move and bounce from their authored starting pose at frame zero, using deterministic 120 Hz axis-aligned bounds and a flat floor. Preview and MP4 share it. Up to 32 bodies; does not simulate contact torque, cloth, or arbitrary terrain colliders.

## Motion blur in MP4 exports

In **Sequencer > Export MP4**, motion blur defaults to **4 samples at 180°**. Set **Temporal Samples** to Off, 2, 4 or 8 and choose a **Shutter** angle. Start with **4 samples at 180°**; more samples improve smoothness but take longer. Off (one sample) or a zero-degree shutter retains sharp frames. Subframes sample camera and actor keyframes and Blueprint-driven motion, resolve depth of field separately, and accumulate on the GPU in linear HDR before applying the display grade. The exposure interval is clipped at Camera Cuts and sequence ends so adjacent shots never mix. This is an export effect, not a real-time viewport effect.

## HDR and color grading

The viewport composites sky, lighting and translucency into a linear 16-bit float GPU target before converting to display sRGB. Open **Perspective > Exposure** to adjust exposure, enable **Filmic Tonemapping** for a soft highlight rolloff, or tune contrast and saturation. The main camera viewport, selected-camera preview and MP4 capture use the same display grade. These are session controls; the exported MP4 is SDR, not HDR video. The default display mode preserves the previous look.

## Cine Camera Actor

Select a Cine Camera to see a live bottom-right inset, or select **Pilot Camera** to view through it. The **Current Camera Settings** groups include filmback presets, editable sensor dimensions, focal range, focal length, squeeze factor, aperture and manual focus distance. Focal length and sensor height set vertical FOV; sensor width and squeeze set the optional frame gate. The same gate applies to piloted view, the animation preview and MP4 Camera Cuts without changing output dimensions. Legacy scene cameras keep their existing framing. Enable **Depth of Field** under Focus Settings to use focus distance, aperture and focal length in the camera inset, piloted view and MP4. This is bounded screen-space blur based on opaque depth; translucent edges can be approximate. See [Epic's Cine Camera Actor documentation](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-cameras-in-unreal-engine).

In Cine Camera Details, open **Look-at Tracking Settings**, enable tracking, and choose **Actor to Track**. Use **Relative Offset** to aim above or beside the actor's pivot in its local space. Tracking follows evaluated target positions while you scrub, pilot, or render a Camera Cut, including MP4 motion-blur subframes. An unset, deleted, or coincident target falls back to authored camera rotation. This version tracks instantly and doesn't keyframe the binding or change focus distance.

## Skeletal Animation (embedded clips)

Import a rigged GLB or VRM, place it, and select the actor. Under **Details > Skeletal Animation**, choose a clip, set its start frame, speed and loop behavior, then scrub or play **Sequencer**. Bind pose is available when a model has no embedded clip. The same joint poses are evaluated in the viewport, Animation Editor preview and MP4 export (including shutter subframes). Clip selection saves in the project. Compatible VRM humanoids without embedded clips can use the built-in **Idle** and **Walk In Place** previews; animate the actor transform separately for travel. These procedural previews do not perform foot locking, FBX retargeting or facial animation.

This first pass handles native glTF joint skinning with four weights per vertex. The CPU poses at most eight visible characters at once and retains GPU materials and UVs. Very large or unsupported rigs import as static with a warning. VRM expressions, spring bones, Mixamo/FBX retargeting, clip blending and skinned-model export are not implemented. Try the original `fixtures/import/two-joint-arm.glb` fixture, which contains the **Arm Test** clip.

## Viewport View Modes

The View Mode menu supports **Wireframe, Unlit, Lit, Detail Lighting, Lighting Only, Reflections**, and **Light Complexity**. Alt+2 through Alt+7 switch to supported modes; the menu accepts `viewmode <name>`. In this renderer Reflections is a sky-only material preview, and Light Complexity counts direct-light contributions, not shader time. Material buffer views inspect actual base color, roughness, metallic, specular reflectance, normal, AO, depth, opacity, and shading classification. Landscape Normal and Actor Colors are also available. Unsupported Unreal render and gameplay diagnostics are disabled rather than approximated with unrelated data. See the [Epic Viewport Modes reference](https://dev.epicgames.com/documentation/unreal-engine/viewport-modes-in-unreal-engine).

## Actor Icons and Guides

**Viewport > Show** toggles actor icons and selected-actor guides separately. Cameras show a lens-driven framing frustum; directional lights show their direction; point and spot lights show their configured influence; rect lights show their source plane; bounds volumes show a transformed wire box. These are editor overlays and do not render into MP4. The design uses original glyphs with [Unreal-style sprite and frustum behavior](https://dev.epicgames.com/documentation/unreal-engine/viewport-show-flags-in-unreal-engine).

## Project Settings

Open **Edit > Project Settings** (**Ctrl+Alt+P**) for searchable native project defaults. **Apply** writes `project-settings.re5.json` beside the scene manifest and updates the editor. Closing without applying discards the draft. Import/export supports Rust3D JSON only, not Unreal INI files. General sets realtime preview; Rendering sets viewport AA, occlusion, screen percentage and FOV plus exposure and grading; Streaming sets the viewport draw-distance limit, not asset streaming. Mobile and unsupported categories are marked unavailable. Existing viewport toolbar controls remain session overrides.

## Viewport camera

Open the gauge dropdown next to **Show** for **Realtime Viewport**, **Preview Platform**, **Viewport Scalability**, **Material Quality Level**, and **Screen Percentage**. With Realtime off, the viewport reuses unchanged frames but still responds to edits, navigation and explicit Sequencer playback. Scalability presets configure preview resolution, material detail and idle refresh rate. The screen percentage override changes the GPU target; overlays stay at native UI resolution. Preview Platform uses the native desktop renderer only; mobile and console emulation are not implemented. None of these settings change MP4 export resolution or material quality. See [Epic's viewport toolbar](https://dev.epicgames.com/documentation/unreal-engine/viewport-toolbar).

Open **Perspective** for six orthographic planes, camera pilot, lens FOV and manual clipping, fixed exposure, Default/Cinematic views, camera creation, and bookmarks. **Alt+G** returns to Perspective; **Alt+J / K / H** select Top / Left / Front, and adding **Shift** selects the opposite view. The orthographic grid, picking, and editing tools share the rendered projection. **Ctrl+0–9** stores a bookmark and **0–9** recalls it during the session.

In Perspective, hold **right mouse** and move the mouse to look, **W/A/S/D** or arrow keys to fly, **Q/E** or **Page Down/Page Up** to move along world up, and **F/R** to move along camera up. Hold **Z/C** during flight to temporarily widen/narrow the field of view. Hold a mouse button and scroll to change **Camera Speed**. Scroll alone moves forward/back. **Alt+left/middle/right drag** orbits, pans or dollies around the focus; right-drag pans in orthographic views. See [Epic's viewport controls](https://dev.epicgames.com/documentation/unreal-engine/viewport-controls-in-unreal-engine). See [Epic’s viewport toolbar guide](https://dev.epicgames.com/documentation/unreal-engine/viewport-toolbar?lang=en-US).

## Animate an object in Sequencer

Open **Window → Cinematics → Sequencer** or use the toolbar. Select a mesh actor in the Outliner, click **Add**, and use **Key Transform** at frame 0. Click or drag the ruler to another frame, change Location, Rotation, or Scale in Details, then click **Key Transform** again. For an actor with keys, Details edits are a temporary preview until keyed. Scrubbing, playing, or closing Sequencer discards that temporary pose. **Save All** saves the sequence alongside the level; closing Sequencer restores the base transforms in the viewport without changing the saved keys.

Sequencer provides one 240-frame sequence, a 24 fps default (also 25, 30, or 60 fps), linear transform interpolation, track search, explicit key deletion, and playback, loop, frame and key navigation. Its toolbar, track area, frame ruler and transport follow [Epic’s Sequencer Editor layout](https://dev.epicgames.com/documentation/unreal-engine/sequencer-cinematic-editor-unreal-engine) and the local screenshot catalog (references 1, 33 and 34). Curve editing is not implemented; the current layout has not been verified pixel-for-pixel.

### Work in the Animation Editor

Choose **Window → Cinematics → Animation Editor…**, or click **Undock** in Sequencer. The separate workspace shows a clean shot preview above the same timeline, so your playhead and tracks stay in sync. The preview follows camera cuts even when the main viewport is unlocked. Choose an actor, change its transform, then click **Set Transform Key** to keep the edit at the current frame. **Dock Timeline** returns to the compact layout.

### Cut between cameras

- At a frame on the ruler, click **Camera** to create a Cine Camera from the current view, add its transform track, and start a cut. Use **Camera Cuts → +** instead to bind a camera already in the scene.
- Sections run to the next cut or the sequence end. Click a section to jump to its start. To retime, scrub to an unused frame and right-click the section → **Move start to frame**. The right-click menu can also replace the camera or remove the cut.
- **Lock** switches the main viewport to the active camera as you scrub or play. Frames before the first cut use your previous view. Unlock, press **Esc**, or close Sequencer to return to that view. Locking never changes Outliner selection.
- Cine Cameras use the same transform keys as other actors. Camera cuts and transform keys save with the level. This track uses hard cuts, not camera blending. See [Epic’s Camera Cuts workflow](https://dev.epicgames.com/documentation/unreal-engine/creating-camera-cuts-using-sequencer-in-unreal-engine) for the editor reference.

### Export a movie

Select **Export MP4…** in Sequencer or **Window → Cinematics → Movie Render Queue…**. Pick **720p** or **1080p**, enter the inclusive frame range, and choose a new `.mp4` filename. Rendering uses the sequence frame rate and camera cuts regardless of whether viewport Lock is enabled. Before the first cut, it renders from the free viewport as captured at export start.

The scene is rendered on the graphics adapter without editor overlays and encoded as a silent H.264 MP4 using [FFmpeg](https://ffmpeg.org/download.html) with `libx264` on PATH. Encoding uses the CPU. Export runs in the background with progress and cancellation; it will not overwrite an existing file. No audio, camera blending, or render queue batching yet.

### Procedural animation with nodes

Open **Window → Cinematics → Animation Blueprint…**, or **Blueprint Graph…** in the Animation Editor. Add nodes such as Sequence Time, Number, Add, Multiply, Sine Wave, and Actor Output. Select an output pin, then an input pin to wire them. Actor Output adds a transform offset or scale multiplier on top of the actor's keyframed or base transform. Scrub or play to preview the result. The graph saves with the project and evaluates per frame for MP4 export. This is visual scripting for animation, not an Unreal Blueprint importer or gameplay framework. See [Epic's Blueprint Graph Editor](https://dev.epicgames.com/documentation/unreal-engine/graph-editor-for-the-blueprints-visual-scripting-editor-in-unreal-engine) for the reference.

## Formats and scope

| Format | Import support |
| --- | --- |
| GLB | Embedded triangle geometry, node transforms, normals, UVs, and per-primitive materials. Supports embedded base-color, metallic/roughness, and normal maps. |
| VRM | Static glTF geometry only; no humanoid behavior, materials specific to VRM, or posing |
| FBX | Static mesh geometry (ASCII and binary fixtures were tested), transforms, normals, material colors via [ufbx](https://docs.rs/ufbx/0.11.5/ufbx/) |
| OBJ | Static polygons triangulated for display; no MTL or other external sidecars |

Assets must be self-contained; external textures and linked files are not opened. Materials are restored from the project copy of the original GLB on reopen. FBX and OBJ do not load textures in this build. Importing a mesh does not import rigs, skinning, blend shapes, or animation clips. Skeletal posing and exporting individual imported animation clips are not features of this build.

The layout draws on Epic's [Level Editor](https://dev.epicgames.com/documentation/unreal-engine/level-editor-in-unreal-engine?lang=en-US) and [Unreal Editor Interface](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface): a prominent perspective viewport, right-side Outliner and Details, and a bottom Content Browser. Icons are original vector drawings. Format references: [glTF 2.0](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html) and [VRM 1.0](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/README.md).

## Tests

```sh
cargo test --locked
cargo test --locked -- --include-ignored
```

The second command also needs a native wgpu adapter. It exercises actual depth-tested viewport pixels and an offscreen editor workflow from file drop to scene placement, keying, scrubbing, and save/reopen. The offscreen tests use Linux software Vulkan. The editor test checks that opening the drawer leaves the viewport rectangle unchanged and docking it resizes the viewport. The offscreen startup test checks the first splash frame, submits the New Project and Open forms, and verifies the resulting manifest and recent entries. v0.5.1 was verified on Windows for dragging the New Project dialog and creating and opening a saved project. This release has not been validated against the target screenshot at Windows display scaling.

## Startup and viewport performance

Pass `--startup-timing` to print the graphics/window setup, first splash/browser UI frame, project read/import, viewport creation and mesh upload, and first editor UI frame timings to stderr. The UI-frame timers measure CPU-side milestones, not monitor presentation. Project file reading and mesh parsing now happen on a background thread; editor viewport pipelines and uploads are not built until a project is opened. Drawing unchanged editor UI no longer resubmits the 3D scene. GPU-driver setup is still required before the splash, and viewport setup still runs on the main thread. No Windows startup-speed claim has been measured.

## Design references

See [reference/](reference/README.md) for an offline guide to the Unreal Editor, asset imports, Sequencer, camera cuts, and rendering, with links to Epic's public documentation. See [main workspace acceptance checks](reference/editor-workspace-target.md) for how to compare the editor layout and behavior separately from viewport imagery. The screenshot catalog in `reference/images/desctiption_of_umages.md` indexes 36 local reference captures; keep the source captures in the Windows checkout under that same folder. The captures themselves are not redistributed.
