# Rust Engine 5

An animation-first native Rust editor. It combines a GPU viewport, a Content Browser, an Outliner, and a Sequencer for camera cuts and movie export. It is not Unreal Engine, is not affiliated with Epic Games, and does not include gameplay systems.

## Run the editor

Install Rust stable and the platform's native compiler/linker (the FBX/OBJ parser includes C code). Use a system with a wgpu-compatible graphics adapter and drivers. From the repository:

```sh
cargo run --locked --release
```

With no arguments, the editor shows a splash, then opens the **Project Browser**. From **Home** or **My Projects**, choose **New Project** to open the modal. Drag its title bar to reposition it; **Create** stays inside the app window. Starter templates are in the middle, their preview and defaults are on the right, and name/location are along the bottom. **Landscape** is selected by default. Pick **Blank** for an empty viewport. Enter a name and an existing location, then click **Create**. This saves and opens the selected template in a new folder. To reopen, select a recent project or specify a project folder or its `scene.re5.json`. Recent projects persist per user. You can still pass an existing project path or a workspace directory as the optional command-line argument to skip the Project Browser.

From the editor, **File → New Project…** and **File → Open Project…** return to the Project Browser. The editor asks before leaving a project with unsaved changes. The browser follows the project name/location, Create, Recent Projects and Browse workflow in Epic’s [Creating a New Project](https://dev.epicgames.com/documentation/unreal-engine/creating-a-new-project-in-unreal-engine?lang=en-US) and [Opening an Existing Project](https://dev.epicgames.com/documentation/unreal-engine/opening-an-existing-unreal-engine-project?lang=en-US) guides. It uses original Rust Engine 5 artwork, not Unreal’s branding.

The editor separates its menu and level tab from the compact action strip and the viewport toolbar. The File, Edit and Window menus cover import into the level, duplicate/delete, preferences and Content Browser visibility. Windows Import uses a native multi-file picker filtered to GLB, FBX, VRM and OBJ. The path dialog remains available on other platforms; drag-and-drop works independently of the picker. Drop **fixtures/demo/Studio sculpture.obj** directly over the viewport to import it and place it in the scene. Drop a model outside the viewport, or use **Import**, to add it to the Content Browser without creating an actor. To place an existing mesh, drag its tile into the viewport or use **Add to Scene**. Double-click an imported mesh tile to inspect it in the Static Mesh Editor. The Materials and Textures filters show the dependencies that were imported with a mesh.

- Open **Content Drawer** with the status bar or **Ctrl+Space**. It overlays the existing editor layout and closes on outside click or Escape. **Dock in Layout** makes it a resizable Content Browser panel, also available under **Window → Content Browser → Content Browser 1**.
- **Show → Grid** toggles an editor-only ground grid without changing snapping. Lines are world-aligned and fade toward the horizon; tenfold spacing changes blend smoothly as you zoom. Blank projects start with the grid on and Landscape projects start with it off. This follows the separate visibility and snapping controls documented in [Unreal Engine Viewport Show Flags](https://dev.epicgames.com/documentation/en-us/unreal-engine/viewport-show-flags-in-unreal-engine) and [Viewport Settings](https://dev.epicgames.com/documentation/unreal-engine/API/Editor/UnrealEd/ULevelEditorViewportSettings?application_version=5.8).
- In the **Viewport**, left-drag to orbit, right-drag to pan, scroll to zoom, and press **F** to frame the selected object. Click a mesh to select it. Use **Q** (Select), **W** (Move), **E** (Rotate), or **R** (Uniform Scale), then drag the appropriate gizmo handle. **Esc** cancels an in-progress gizmo drag. Switch **Lit / Unlit** to preview lighting or show material colors without lighting.
- In the **Outliner**, select an object, filter the list, or toggle visibility. The **Details** panel edits its translation, rotation, and uniform scale.
- **Edit → Editor Preferences** (Ctrl+Alt+E) lets you set location, rotation and uniform-scale snap increments. **Apply** saves the settings for this project. Fields take inspiration from [Epic’s actor snapping documentation](https://dev.epicgames.com/documentation/unreal-engine/actor-snapping-in-unreal-engine).
- **File → Save Project** (Ctrl+S) writes `scene.re5.json` to the project folder. Source meshes are copied into its `Content/` folder. Launch with the same project directory to reopen. The editor prompts before closing over unsaved scene edits.
- **Autosave** runs every minute while the project has unsaved changes. It writes a separate `scene.autosave.re5.json` recovery copy, without overwriting the manual save. When you next open a project with a newer recovery copy, choose **Recover Autosave** or **Open Last Save**. Recovery stays unsaved until you use **Save Project**. An explicit discard removes this editing session's recovery copy. Temporary poses are not autosaved until keyed.

## Inspect meshes and edit materials

Select an imported mesh and use **Window → Asset Editors → Static Mesh Editor…**, or double-click its asset tile. The separate preview has its own orbit and zoom, mesh counts, UV display, and material slot inspection. Open **Material Editor…** for a live preview of the selected material slot. **Apply** updates scene instances; **Save Project** preserves the material settings without modifying the original model. The editor changes supported PBR parameters, not a material shader graph. See Epic’s [Static Mesh Editor](https://dev.epicgames.com/documentation/unreal-engine/static-mesh-editor-ui-in-unreal-engine) and [Material Editor](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-material-editor-ui) for the interface references.

## Add and Place Actors

Use the cube-plus menu next to the mode selector. Type to search or hover a category; clicking an item places it. The **Place Actors Panel** keeps the same searchable palette open for repeated placement and drag-and-drop. **Recent** includes recently placed actor types and meshes for this session.

- **Get Content** opens the importer, Content Browser, or the external Fab website. No Fab marketplace plugin is embedded.
- **Basic, Shapes, Geometry** create empty actors and editable meshes or brush primitives.
- **Lights** affect GPU preview: Directional, Point, Spot, Rect and Sky Light. Edit intensity and color in Details; local lights also have attenuation, spot angle, or rectangular size controls as applicable. Rectangular emission is approximated, not ray-traced. The viewport supports up to eight direct lights; see the static directional shadow bake below. There are no dynamic cast shadows. See [Epic’s light type reference](https://dev.epicgames.com/documentation/unreal-engine/light-types-and-their-mobility-in-unreal-engine).
- **Cinematic** supplies Camera Actor and Cine Camera Actor (select **Pilot Camera** in Details and press **Esc** to exit), and a Level Sequence Actor linked to the project Sequencer. Camera FOV affects preview; aperture and focal distance are stored, not rendered as depth of field.
- **Media Plate** imports an upright still-image plate from PNG/JPEG with the original aspect ratio and embedded image. No video playback.
- **Visual Effects** supplies Exponential Height Fog and Sky Atmosphere preview controls. **Volumes** supplies a visible editable Bounds Volume, not a gameplay collision volume.

Gameplay triggers, camera rigs, volumetric cloud actors, and unsupported Unreal-only effects are shown disabled rather than silently creating placeholder actors.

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

## Viewport camera

Open **Perspective** for six orthographic planes, camera pilot, lens FOV and manual clipping, fixed exposure, Default/Cinematic views, camera creation, and bookmarks. **Alt+G** returns to Perspective; **Alt+J / K / H** select Top / Left / Front, and adding **Shift** selects the opposite view. The orthographic grid, picking, and editing tools share the rendered projection. **Ctrl+0–9** stores a bookmark and **0–9** recalls it during the session.

Use **Camera Speed** to tune navigation. Hold a mouse button over the viewport and scroll to change speed; scroll without a button to zoom. Hold **right mouse** and use **W/A/S/D** to move in Perspective, with **Q/E** to descend or ascend. Distance-based speed scales navigation relative to the camera focus. See [Epic’s viewport toolbar guide](https://dev.epicgames.com/documentation/unreal-engine/viewport-toolbar?lang=en-US).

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
