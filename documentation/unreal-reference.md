# Unreal Engine reference for Rust3D

Start with [Epic Games Product Documentation](https://dev.epicgames.com/documentation) or the [Unreal Engine 5.9 documentation hub](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-9-documentation). Use the version selector when a tutorial or screenshot shows a different release.

- **All indexed guides:** [Searchable English link snapshot](unreal-reference-links.txt), built from Epic's 28 Unreal Engine guide sitemap files. The [live Epic sitemap](https://dev.epicgames.com/documentation/sitemap.xml) remains authoritative. This is a URL index, not an offline copy of the docs.
- **API references:** [C++](https://dev.epicgames.com/documentation/unreal-engine/API), [Blueprint](https://dev.epicgames.com/documentation/unreal-engine/BlueprintAPI), [Python](https://dev.epicgames.com/documentation/unreal-engine/PythonAPI), [Web](https://dev.epicgames.com/documentation/unreal-engine/WebAPI). Individual API symbols are maintained in Epic's separate API indexes.
- **Video catalog:** [Epic Developer Community Learning](https://dev.epicgames.com/community/unreal-engine/learning). Start with the linked demos and courses below; use the live catalog for additional lessons.
- **Rust3D implementation tracker:** [Editor interface parity](unreal-editor-interface-parity.md) and [UE5 gap progress](ue5-gap-progress.md). Listing an Unreal feature here does not mean Rust3D supports it.

## Full chapter map

All 21 chapter cards on the UE 5.9 documentation hub are included. Their child pages are indexed in the English snapshot above.

| Area | Official chapters |
| --- | --- |
| Start here | [What's New](https://dev.epicgames.com/documentation/unreal-engine/whats-new); [Understanding the Basics of Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/understanding-the-basics-of-unreal-engine); [Samples and Tutorials for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/samples-and-tutorials-for-unreal-engine) |
| Build scenes | [Working with Content in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/working-with-content-in-unreal-engine); [Building Virtual Worlds in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/building-virtual-worlds-in-unreal-engine); [Designing Visuals, Rendering, and Graphics with Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/designing-visuals-rendering-and-graphics-with-unreal-engine); [Creating Visual Effects in Niagara for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/creating-visual-effects-in-niagara-for-unreal-engine) |
| Create animation and UI | [Animating Characters and Objects in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/animating-characters-and-objects-in-unreal-engine); [Motion Design in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/motion-design-in-unreal-engine); [Creating User Interfaces With UMG and Slate in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/creating-user-interfaces-with-umg-and-slate-in-unreal-engine); [Working with Audio in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/working-with-audio-in-unreal-engine); [Working with Media in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/working-with-media-in-unreal-engine) |
| Programming and gameplay | [Blueprints Visual Scripting in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/blueprints-visual-scripting-in-unreal-engine); [Programming with C++ in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/programming-with-cplusplus-in-unreal-engine); [Gameplay Systems in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/gameplay-systems-in-unreal-engine); [Gameplay Tutorials for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/gameplay-tutorials-for-unreal-engine); [AI Features, Tools, and Plugins in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/ai-features-tools-and-plugins-in-unreal-engine) |
| Production and release | [Setting Up Your Production Pipeline in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/setting-up-your-production-pipeline-in-unreal-engine); [Testing and Optimizing Your Content](https://dev.epicgames.com/documentation/unreal-engine/testing-and-optimizing-your-content); [Sharing and Releasing Projects for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/sharing-and-releasing-projects-for-unreal-engine); [Getting Started with Mobile Development in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/getting-started-with-mobile-development-in-unreal-engine) |

## Feature deep links

### Editor UI, controls and workspace

- [Unreal Editor Interface](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface)
- [Level Editor in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/level-editor-in-unreal-engine)
- [Unreal Engine Interface and Navigation](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-interface-and-navigation)
- [Viewport Toolbar](https://dev.epicgames.com/documentation/unreal-engine/viewport-toolbar)
- [Viewport Controls in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/viewport-controls-in-unreal-engine)
- [Viewport Modes in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/viewport-modes-in-unreal-engine)
- [Cinematic Viewport Controls in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/cinematic-viewport-controls-in-unreal-engine)
- [Actor Snapping in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-snapping-in-unreal-engine)
- [Outliner in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/outliner-in-unreal-engine)
- [Level Editor Details Panel in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/level-editor-details-panel-in-unreal-engine)
- [Components Window in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/components-window-in-unreal-engine)
- [Content Browser in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/content-browser-in-unreal-engine)
- [Content Browser Interface in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-interface-in-unreal-engine)
- [Unreal Editor Preferences](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-preferences)
- [Customizing Keyboard Shortcuts in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/customizing-keyboard-shortcuts-in-unreal-engine)
- [Slate Overview for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/slate-overview-for-unreal-engine)
- [Slate UI Widget Examples for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/slate-ui-widget-examples-for-unreal-engine)
- [Using the Slate Widget Reflector in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/using-the-slate-widget-reflector-in-unreal-engine)
- [Editor Utility Widgets in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/editor-utility-widgets-in-unreal-engine)
- [Scripting the Unreal Editor using Blueprints](https://dev.epicgames.com/documentation/unreal-engine/scripting-the-unreal-editor-using-blueprints)

### Sequencer, shots and cameras

- [Cinematics and Movie Making in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/cinematics-and-movie-making-in-unreal-engine)
- [Sequencer Cinematic Editor Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/sequencer-cinematic-editor-unreal-engine)
- [Unreal Engine Sequencer Movie Tool Overview](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-sequencer-movie-tool-overview)
- [How to Animate with Sequencer](https://dev.epicgames.com/documentation/unreal-engine/how-to-animate-with-sequencer)
- [Creating Camera Cuts Using Sequencer in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/creating-camera-cuts-using-sequencer-in-unreal-engine)
- [Cinematic Cameras in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/cinematic-cameras-in-unreal-engine)
- [How to Animate Cinematic Cameras in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/how-to-animate-cinematic-cameras-in-unreal-engine)
- [Animation Editor Mode in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/animation-editor-mode-in-unreal-engine)

### Rigging, retargeting and animation

- [Control Rig in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/control-rig-in-unreal-engine)
- [Animating with Control Rig in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/animating-with-control-rig-in-unreal-engine)
- [IK Rig in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/ik-rig-in-unreal-engine)
- [IK Rig Animation Retargeting in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/ik-rig-animation-retargeting-in-unreal-engine)
- [Retargeting Bipeds with IK Rig in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/retargeting-bipeds-with-ik-rig-in-unreal-engine)
- [Root Motion in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/root-motion-in-unreal-engine)
- [FBX Animation Pipeline in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/fbx-animation-pipeline-in-unreal-engine)

### Lighting, materials and atmosphere

- [Light Types and Their Mobility in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/light-types-and-their-mobility-in-unreal-engine)
- [Sky Lights in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/sky-lights-in-unreal-engine)
- [Physically Based Materials in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/physically-based-materials-in-unreal-engine)
- [Environmental Light with Fog, Clouds, Sky and Atmosphere in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/environmental-light-with-fog-clouds-sky-and-atmosphere-in-unreal-engine)
- [Sky Atmosphere Component in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/sky-atmosphere-component-in-unreal-engine)
- [Volumetric Cloud Component in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/volumetric-cloud-component-in-unreal-engine)
- [Exponential Height Fog in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/exponential-height-fog-in-unreal-engine)
- [Lumen Global Illumination and Reflections in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/lumen-global-illumination-and-reflections-in-unreal-engine)

### Post-processing, anti-aliasing and export

- [Post Process Effects in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/post-process-effects-in-unreal-engine)
- [Post Process Materials in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/post-process-materials-in-unreal-engine)
- [Depth of Field in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/depth-of-field-in-unreal-engine)
- [Anti Aliasing and Upscaling in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/anti-aliasing-and-upscaling-in-unreal-engine)
- [Temporal Upscalers in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/temporal-upscalers-in-unreal-engine)
- [Movie Render Pipeline in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/movie-render-pipeline-in-unreal-engine)
- [Cinematic Rendering Image Quality Settings in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-rendering-image-quality-settings-in-unreal-engine)
- [Rendering High Quality Frames with Movie Render Queue in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/rendering-high-quality-frames-with-movie-render-queue-in-unreal-engine)

### Physics, particles and environment tools

- [Physics in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/physics-in-unreal-engine)
- [Collision in Unreal Engine - Overview](https://dev.epicgames.com/documentation/unreal-engine/collision-in-unreal-engine-overview)
- [Constraints User Guide in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/constraints-user-guide-in-unreal-engine)
- [Destruction Overview](https://dev.epicgames.com/documentation/unreal-engine/destruction-overview)
- [Destruction Quick Start](https://dev.epicgames.com/documentation/unreal-engine/destruction-quick-start)
- [Panel Cloth Editor Overview](https://dev.epicgames.com/documentation/unreal-engine/panel-cloth-editor-overview)
- [Chaos Modular Vehicles Overview](https://dev.epicgames.com/documentation/unreal-engine/chaos-modular-vehicles-overview)
- [Overview of Niagara Effects for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/overview-of-niagara-effects-for-unreal-engine)
- [Quick Start for Niagara Effects in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/quick-start-for-niagara-effects-in-unreal-engine)
- [Landscape Sculpt Mode in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/landscape-sculpt-mode-in-unreal-engine)
- [Foliage Mode in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/foliage-mode-in-unreal-engine)
- [Mesh Paint Mode in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/mesh-paint-mode-in-unreal-engine)
- [Modeling Mode Quick Start in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/modeling-mode-quick-start-in-unreal-engine)

### Asset interchange, scripting and profiling

- [Importing Assets Using Interchange in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/importing-assets-using-interchange-in-unreal-engine)
- [Universal Scene Description in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/universal-scene-description-in-unreal-engine)
- [Overview of Blueprints Visual Scripting in Unreal Engine](https://dev.epicgames.com/documentation/en-us/unreal-engine/overview-of-blueprints-visual-scripting-in-unreal-engine)
- [Scalability Reference for Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/scalability-reference-for-unreal-engine)
- [Introduction to Performance Profiling and Configuration in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/introduction-to-performance-profiling-and-configuration-in-unreal-engine)
- [Stat Commands in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/stat-commands-in-unreal-engine)
- [Render Dependency Graph in Unreal Engine](https://dev.epicgames.com/documentation/unreal-engine/render-dependency-graph-in-unreal-engine)

## Editor interface demos

These are all six clips embedded in [Unreal Editor Interface](https://dev.epicgames.com/documentation/unreal-engine/unreal-editor-interface), reviewed for the Rust3D parity map. If the embedded player does not load, open the direct player below.

| Video | What to compare |
| --- | --- |
| [Default and Cinematic viewport modes](https://dev.epicgames.com/community/api/cms/videos/V_OmFAlz/embed.html) | Check which editing overlays disappear without changing scene state. |
| [Viewport Scalability](https://dev.epicgames.com/community/api/cms/videos/V_fen0tO/embed.html) | Check grouping, selected quality tiers and immediate preview changes. |
| [Left-mouse navigation](https://dev.epicgames.com/community/api/cms/videos/V_C82Mti/embed.html) | Distinguish an empty-space drag from a click or gizmo drag. |
| [Right-mouse flight](https://dev.epicgames.com/community/api/cms/videos/V_DHHSmZ/embed.html) | Check press-to-fly, release-to-edit and camera speed. |
| [Transform gizmos](https://dev.epicgames.com/community/api/cms/videos/V_6Pmoqm/embed.html) | Watch the Outliner, outline, gizmo and transform readouts together. |
| [Content Drawer and Dock in Layout](https://dev.epicgames.com/community/api/cms/videos/V_gcypZW/embed.html) | Check overlay dismissal, folders and the docked browser. |

## More courses and video references

Epic-hosted course and demo entry points. Some were recorded on earlier versions; compare behavior against the current documentation before adopting specific controls.

| Workflow | Course or demo |
| --- | --- |
| Editor basics | [Your First Hour in Unreal Engine 5.0](https://dev.epicgames.com/community/learning/courses/ZpX/your-first-hour-in-unreal-engine-5-0) |
| Editor basics | [Unreal Engine Quickstart](https://dev.epicgames.com/community/learning/courses/pGR/unreal-engine-quickstart) |
| Timeline | [Sequencer introduction](https://dev.epicgames.com/community/learning/courses/P0v/unreal-engine-sequencer-introduction-for-game-development) |
| Character rigging | [Creating and Modifying Control Rig](https://dev.epicgames.com/community/learning/courses/5vL/unreal-engine-creating-and-modifying-control-rig) |
| Character rigging | [Rigging in Unreal Engine workshop](https://dev.epicgames.com/community/learning/talks-and-demos/jZ74/workshop-rigging-in-unreal-engine) |
| Face and poses | [Face Rig Workshop: Sequencer and poses](https://dev.epicgames.com/community/learning/courses/rnG/unreal-engine-face-rig-workshop/6G1z5/unreal-engine-face-rig-workshop-day-5-production-tips-sequencer-and-poses) |
| Motion capture | [Virtual Production Visualization Guide: Retargeting](https://dev.epicgames.com/community/learning/courses/lPA/unreal-engine-virtual-production-visualization-guide-chapter-1-fundamentals/ELe7/unreal-engine-retargeting) |
| Linear animation | [Technical Guide to Linear Content: Rigging & Animation](https://dev.epicgames.com/community/learning/courses/eER/unreal-engine-technical-guide-to-linear-content-creation-production/37DV/unreal-engine-rigging-animation) |
| Render export | [Movie Render Queue Essentials](https://dev.epicgames.com/community/learning/courses/Aq/unreal-engine-movie-render-queue-essentials/mZB/unreal-engine-movie-render-queue-essentials-startup-prerequisites) |
| Render export | [Using Movie Render Queue for high-quality renders](https://dev.epicgames.com/community/learning/tutorials/kG5P/unreal-engine-using-movie-render-queue-to-create-high-quality-renders) |
| Particles | [Niagara for Linear Content](https://dev.epicgames.com/community/learning/courses/b6v/unreal-engine-fortnite-using-niagara-for-linear-content/PdDR/unreal-engine-getting-started-with-niagara-for-linear-content) |
| Destruction and VFX | [Chaos Destruction and Niagara](https://dev.epicgames.com/community/learning/tutorials/wrdj/unreal-engine-chaos-destruction-niagara) |

## Apply the references when building

1. Find the official chapter and the most specific page for the feature. Where Epic shows a demo, check it before designing an interaction.
2. For UI, compare layout, spacing, state, keyboard focus, shortcuts, drag targets, docking and persistence. Verify a real user workflow, not only a screenshot.
3. For rendering, separate viewport appearance, animation in motion and final export. Compare with the same scene, camera and lighting, then test on Rust3D's supported GPU/backend.
4. Record the source, Unreal version, what Rust3D verified, and what differs. Implement native Rust3D behavior with original or separately licensed code, shaders, icons and assets. Do not treat a reference as permission to copy implementation or claim parity.
