# Animation editor: tutorial parity

This checklist tracks Rust3D editor features against the tutorial workflows. Add future tutorial batches here.

## Viewport and modeling

| Workflow | State |
|---|---|
| RMB fly, WASD/Q/E; mouse-wheel speed; F frame | Working. Plain LMB drag can look and walk when no gizmo or brush captures it. MMB pans; Alt+LMB orbits. |
| W/E/R, snapping, Outliner, Details, Ctrl+Space Drawer, save | Working. Scale is uniform. The Outliner eye hides an actor; H is not bound. |
| Orthographic views and wireframe | Working. No middle-drag measurement overlay or unit selector. |
| Show FPS | Missing. A quality preset's frame target is not measured FPS. |
| Primitive modeling and Edit Pivot | Primitive dimensions and center/ground pivot tools work. No interactive Edit Pivot; modeling is native and does not need plugins. |
| Stairs, Cube Grid, Path Extrude | Missing. Build as authoring tools, not gameplay systems. |
| Find in Content Drawer and assign selected material | Missing for existing actors. The separate Material Editor changes an existing imported material, not the actor's material assignment. |
| Simulate | Native animation physics preview exists. Gameplay simulation is out of scope. |

## Lighting

| Workflow | State |
|---|---|
| Environment Light Mixer | Partial. Outdoor starter and Outliner's + Lighting create or restore the sun, Sky Light, Sky Atmosphere, Height Fog, and clouds. No dedicated mixer or blank-scene one-click preset. |
| Directional Light | Working. v0.43: hover the free viewport, hold Ctrl+L and move the mouse to rotate the visible Atmosphere Sun Light. No mouse button needed. Save Project to keep the rotation. It does not overwrite a keyed Transform track. |
| Sun Source Angle | Missing. Existing live shadows are filtered but have no authored source-angle softness control. |
| Point Light | Intensity, color, and Attenuation Radius work. |
| Spot Light | Radius and Outer Cone Angle work. The inner fade is fixed, not editable. |
| Rect Light | Width and height work through an approximate emitter. No barn doors or local-light shadows. |
| Height Fog and volumetric beams | Distance/height haze works; no local-light scattering or shadowed shafts. Volumetric clouds are separate. |
| Indirect lighting | Sky fill and approximate sky reflections work. There is no surface-to-surface bounce lighting. |
| Hangar blockout | Basic primitives and rect fixtures work. Add a small original interior reference scene to check preview/export parity before attempting full volumetric lighting. |
## Materials (parts 6–8)

| Workflow | State |
|---|---|
| Base color, metallic, roughness | Editable per imported material slot. The editor previews drafts before Apply and saves changes with the project. |
| Specular and emissive | Renderer evaluates specular and imports emissive color/maps. There is no independent authored specular or emissive control in Material Editor yet. Emissive does not light neighboring geometry. |
| Material instances and graphs | Partial: saved per-asset parameter edits affect all scene instances of that asset; per-actor tint is separate. No parent/child material assets, node graph, or arbitrary material assignment. |
| UV tiling | v0.44: edit U/V in Material Editor to scale all maps together, preserving their sampler wrap modes. Preview and movie capture agree; GLB export bakes the scale into UVs. This is not texture variation or an unwrap tool. |
| Texture sources and packed maps | Embedded glTF maps work, including glTF's packed metallic/roughness and AO conventions. No Bridge/Megascans integration, general packed-channel remapping, or new map assignment. |
| Anti-repetition | Missing. UV tiling controls frequency but does not hide repeating patterns. |
| Normals, UV cleanup and detail | Flat/smooth normal tools and planar projection exist, and single-map normal strength is editable. No Auto UV unwrap, layered normal blending, or height-driven displacement. External texture-generation tools are optional references, not dependencies. |

Suggested next material slice: allow a material slot to take project-owned image maps and expose the sRGB/data-map distinction. Follow with emission controls and a second detail normal; add anti-repetition after the slot workflow works.


## Post-processing, HDRI, and glass (chapters 10–11)

| Workflow | State |
|---|---|
| Post Process Volume | Partial: project-wide settings and viewport overrides are available. No bounded volumes, priority, or volume blending. |
| Exposure, vignette, film grain | Fixed exposure already worked. v0.45 adds vignette and deterministic frame-based grain to preview and movie rendering. Both are off by default. |
| Bloom and lens flare | Not implemented. Lens flare is already absent. Add a thresholded HDR bloom pass before considering flares. |
| Lumen, hardware ray tracing, ray-traced shadows, path tracing | Not implemented. Lumen remains out of scope. Current lighting and shadows use the native raster renderer. No bounce-count or ray-reflection settings. |
| HDRI import, backdrop, and alignment | Not implemented. Procedural sky and sky-based reflections are not HDRI lighting. A future backdrop needs a scene-linear lat-long image, intensity/orientation, and a separate reflections path. |
| Glass | Imported alpha blend works, not physical transmission or refraction. A future glass preset should be explicit about whether it only blends or actually refracts. |
| Scalability | Viewport quality and screen percentage can be lowered without reducing the chosen MP4 output resolution. No ray-tracing quality tiers. |


## Imported assets and crowd assembly (chapters 12–14)

| Workflow | State |
|---|---|
| GLB with embedded materials and scene assembly | Working: import and place, then scale, rotate, and duplicate. Pick local files; no built-in Sketchfab browser. |
| Combine static meshes | The importer combines source primitives into a single placeable mesh asset, retaining material slots; there is no combine/split import switch. |
| Skeletal mesh and animations | Supported skinned GLB/VRM clips appear on the actor's Sequencer track. Skeleton, physics asset, and clips are not standalone Content Drawer assets; there is no drag-to-create animated actor from a clip tile. |
| Mixamo FBX character and separate animation files | FBX geometry import works, not FBX skinning or animation-only import. Automatic retargeting and batch binding to a selected skeleton are still pending. |
| Manual texture repair | The separate Material Editor edits imported factors and tiling. New image-map assignment is not available. |
| Static pose variants | v0.46: freeze a rigged actor's current local pose into a new GLB mesh asset for repeat placement. Original animation remains intact. |
| Props attached to bones, formations and jitter | No bone attachments, structured grid duplication, or seeded position/scale jitter. Ordinary actor duplication and placement work. |
| Nanite and hardware ray-traced shadow fixes | Remain out of scope. Reuse static assets and test ordinary raster culling/shadows instead. |


## Decals and camera motion (chapters 15–16)

| Workflow | State |
|---|---|
| Decals | No projected decal actor, per-axis projection size, or per-object receive setting. Existing transparent images on planes are not decals and cannot conform to a surface. |
| Asset sources | Local model and image import work within supported formats. No Bridge or Polycam integration; import a compatible local photogrammetry export as a mesh. |
| Cine Camera and pilot | Working, with focal length, aperture, filmback, anamorphic squeeze/gate, camera cuts, and screen-space depth of field in preview and movie. |
| Pick manual focus | v0.47 adds a viewport focus picker. It pilots the camera and measures view-axis depth to the hit surface, enabling depth of field. It skips alpha-blended primitives but does not sample alpha-mask holes. No debug focus plane or continuously tracking focus. |
| Look-at tracking | Working for aiming at a target actor and an offset. It does not follow the target's position or change the focus distance. |
| Rail and crane rigs | Not implemented. Transform keyframes can author camera motion today, but cannot attach a camera to a spline carriage or articulated boom. |


## Sequencer, lens animation, and final output (chapters 17–finale)

| Workflow | State |
|---|---|
| Create a Level Sequence | A Level Sequence Actor opens the project timeline. Multiple independently saved sequence assets and sequence folders are not implemented. |
| Add actors and create keys | Select an actor and use Add/Key in Sequencer. S or Enter keys the selected transform when the pointer is over Sequencer. No Outliner-to-timeline drag-and-drop or auto-key workflow. |
| Transform curves | Expand channels and edit values or Linear/Hold/Ease In Out in Curve Editor. Transform channels share key times; no weighted tangents. |
| Skeletal animation tracks | Embedded GLB/VRM clips can be added, moved, looped, speed-adjusted, and crossfaded. Separate Mixamo FBX animation files are not supported. |
| Cameras and shots | Cine Cameras and transform tracks work. Use Camera Cuts for hard cuts and the viewport lock for preview. Look-at tracks a target with an editable relative offset; it does not animate focus. |
| Lens animation | v0.48 adds independent linear tracks for focal length, focus distance, and aperture. Shutter subframes evaluate lens settings without changing which camera the cut uses. No debug focus plane. |
| Final movie output | Sequencer exports MP4 to a chosen path and frame range, with selectable resolution, shutter angle, and 1/2/4/8 temporal samples. Camera-lock preview exists. Named per-project MP4 presets save resolution, export-only 125% render scale, and motion blur. 9:16 output fills the portrait frame using the camera vertical field of view. There is no multi-job render queue. |
| Quality and console presets | Project Settings JSON handles native project defaults. There is no saved console-variable preset system or per-light samples-per-pixel control. Viewport screen percentage is independent of optional 125% export supersampling. |
| Ray-traced workflow | Lumen, hardware ray tracing, ray-traced culling commands, and path tracing are not implemented. The native raster renderer offers temporal shutter samples; they are not path-tracing samples or a promise to eliminate all flicker. |

Portrait framing preview: pick a resolution and use Preview Framing in Render Export, or toggle 9:16 Preview in the undocked Animation Editor. It follows Camera Cuts without changing the main viewport.

Render Export also offers a native PNG Sequence. Choose a new output folder. Lossless frames use their original sequence numbers (e.g. frame_0012.png). Camera cuts, filmback, range, motion blur, and resolution follow the same capture workflow. Optional supersampling is resized to the selected dimensions before PNG encoding. Dialogue is MP4-only; PNG export needs no FFmpeg and refuses to replace an existing folder.
