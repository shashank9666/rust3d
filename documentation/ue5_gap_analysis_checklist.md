# Unreal Engine 5 vs. Rust3D: Animation & Editor Gap Analysis

> **Scope:** This document compares **Rust3D**'s current editor and animation capabilities against **Unreal Engine 5 (UE5)** based on UE5's official documentation and Rust3D's documented workflows (`editor-and-scene.md`, `animation-and-cameras.md`).  
> **Exclusions:** Per request, **Nanite**, **Virtual Shadow Maps (VSM)**, and **Lumen** are excluded.

---

## Executive Summary

Rust3D currently provides a focused, deterministic linear-content and scene-staging workflow:
- **Editor:** Viewport (perspective/orthographic, Q/W/E/R gizmos, snapping), Outliner & Details, Content Browser, docked/saved Window layouts, Output Log, Static Mesh & Material Editors (override-based), basic Modeling primitives/operations, Landscape heightfield sculpting/tinting, Placement, seeded billboard Particles, and deterministic translation-only rigid-body Physics.
- **Animation & Cinematics:** Sequencer (0–239 default frames, 24/25/30/60 fps), Transform/Lens/Exposure keys, Camera Cuts, Camera Spline Rails (constant-speed & distance retiming), Cine Camera DoF & Focus Target tracking, VRM/GLB skeletal clip playback & overlap transitions, basic humanoid retargeting, authored Foot Plants (and Landscape sole alignment), Path-to-Walk fitting, Hip Motion baking, manual Facial Expression / Eye Aim / Jaw keys, WAV dialogue preview/scrubbing, and a basic transform-offset Animation Node Editor.

Compared to **Unreal Engine 5**, Rust3D is missing **runtime/gameplay animation systems**, **in-engine rigging & weight painting**, **full graph-based editors** (AnimGraph, Material Graph, Niagara, Blueprints), **non-destructive layered/procedural level workflows** (World Partition, Data Layers, PCG, Foliage), and **deep Sequencer/Curve/Control Rig tooling**.

---

## Master Gap Checklist (124 Items)

### Part 1: Animation, Rigging & Cinematics (62 Items)

#### A. Skeletal Mesh & Asset Pipeline
- [ ] **1. Skeleton Asset Sharing:** Dedicated `Skeleton` asset decoupled from individual meshes so multiple meshes share one bone hierarchy and retargeting profile.
- [ ] **2. Virtual Bones & Sockets:** Authoring named sockets and virtual bones directly on a skeleton in-editor for weapon/prop attachment and IK targets.
- [ ] **3. Bone Reduction & LODs:** Skeletal mesh LOD generation and per-LOD bone stripping/reduction tools.
- [ ] **4. Additive & Mesh-Space Animations:** Native support for additive animation clips (Local Space and Mesh Space) for breathing, recoil, and hit reactions.
- [ ] **5. Root Motion Extraction & Lock:** Automatic root motion extraction (translation + yaw rotation) with runtime/sequencer root-lock options.
- [ ] **6. Animation Compression & Curve Baking:** Per-bone/per-track compression settings and custom float-curve baking on import.
- [ ] **7. Morpher / Blendshape Arbitrary Naming:** Support for arbitrary glTF/FBX morph target names beyond VRM presets and fixed recognized face morphs.
- [ ] **8. FBX Full Skeletal & Morph Import:** Parity with glTF/VRM for FBX skeletal animations, blendshapes, and embedded cameras.

#### B. Animation Blueprints & Runtime State Machines
- [ ] **9. Animation Blueprint (AnimBP) Editor:** Dual-graph visual editor with an **Event Graph** (logic/variables) and **Anim Graph** (pose evaluation).
- [ ] **10. State Machines:** Hierarchical state machines with states, conduits, state aliases, and rule-based transition graphs.
- [ ] **11. Transition Blending & Inertialization:** Crossfade blending, inertialization (dead-blending) nodes, and custom blend profiles.
- [ ] **12. 1D & 2D Blend Spaces:** Plotting animation clips on 1D/2D parameter axes (e.g., speed × direction) with triangulation and smoothing.
- [ ] **13. Aim Offsets (AO):** 1D/2D additive pose grids for upper-body aiming/looking driven by pitch/yaw.
- [ ] **14. Layered Blend Per Bone:** Masking upper/lower body or limb branches with per-bone blend weights.
- [ ] **15. Pose Caching & Linked Anim Layers:** Saving intermediate poses (`Save Cached Pose`) and dynamically swapping modular AnimBP layers at runtime.
- [ ] **16. Anim Montages & Slots:** Gameplay-triggered one-shot/looping montages with named sections, branching points, and slot blending.
- [ ] **17. Anim Notifies & Notify States:** Timeline markers on clips that fire events, sounds, particles, or continuous state windows during playback.
- [ ] **18. Sync Groups & Distance Matching:** Phase-syncing footfalls across locomotion clips and distance-matching start/stop/pivot animations.

#### C. Motion Matching & Pose Search
- [ ] **19. Pose Search Database:** Indexing raw motion-capture/animation libraries by bone velocities, positions, and trajectory.
- [ ] **20. Motion Matching Node:** Query-based runtime pose selection replacing manual state machines for fluid locomotion.
- [ ] **21. Trajectory Prediction:** Character trajectory history/future prediction component feeding Motion Matching queries.

#### D. Control Rig & In-Engine Rigging
- [ ] **22. Control Rig Graph:** Visual node-based procedural rigging editor (Forward Solve, Backward Solve, Construction Event).
- [ ] **23. In-Engine Keyframe Authoring on Rigs:** FK/IK control gizmos directly in the viewport for posing and keying characters without external DCCs.
- [ ] **24. Full-Body IK (FBIK) Solver:** Multi-effector, mass/stiffness-weighted full-body IK solver (beyond single-limb 2-bone reach).
- [ ] **25. Spine / Aim / Limb / Spline IK Nodes:** Dedicated procedural solvers for spines, tails, tentacles, and look-at chains.
- [ ] **26. Space Switching:** Dynamic parent-space switching for hands/props (e.g., world space ↔ weapon space ↔ hip space) with bake-back.
- [ ] **27. Pose Library & Mirroring:** Saving/applying reusable hand/body poses and mirroring poses/animations across L/R symmetry planes.
- [ ] **28. Selection Sets & Picker UI:** Custom character picker widgets and bone/control selection sets for animators.
- [ ] **29. Rig Logic / Corrective Shapes:** Driving corrective morph targets or helper joints from bone angles (e.g., RBF / Pose Driver).

#### E. IK Rig & Cross-Skeleton Retargeting
- [ ] **30. IK Rig Asset:** Visual chain-mapping asset (Spine, LeftArm, RightLeg, etc.) with configurable retarget roots and goals.
- [ ] **31. IK Retargeter Editor:** Side-by-side source/target viewport preview with live pose-diffing and stride/scale adaptation.
- [ ] **32. Automatic Bind-Pose Alignment:** Interactive/automatic A-pose ↔ T-pose and arbitrary rest-pose alignment across non-humanoid/quadruped rigs.
- [ ] **33. Chain Speed & Contact Preservation:** Preserving foot/hand world-space contacts during retargeting onto differently proportioned skeletons.

#### F. Physics-Driven & Procedural Character Animation
- [ ] **34. Physics Asset (PhAT) Editor:** Ragdoll and capsule/sphere/convex body authoring per bone with angular/twist/swing joint limits.
- [ ] **35. Physical Animation Component:** Blending physics simulation with kinematic animation (hit reactions, floppy limbs).
- [ ] **36. Chaos Cloth Simulation:** Live vertex-painted cloth simulation with wind, collision capsules, and self-collision.
- [ ] **37. Hair / Groom & Spring-Bone Physics:** Real-time spring-bone/pendulum chains (AnimDynamics / KawaiiPhysics-style) and strand-based Groom physics.
- [ ] **38. Automatic Terrain Foot Placement & Heel/Toe Roll:** Runtime raycast/capsule ground detection with hip compensation and heel-to-toe roll.

#### G. Facial Animation, Audio & Lip Sync
- [ ] **39. Live Link / Facial Capture:** Real-time streaming of ARKit/LiveLink Face, mocap suits, and virtual cameras into the editor.
- [ ] **40. Automatic Audio-to-Lip-Sync:** Phoneme/viseme extraction from WAV/dialogue audio to auto-generate Mouth/morph keys.
- [ ] **41. Multi-Track Audio Mixer & Submixes:** Non-destructive multi-track audio editing, volume/pitch automation, attenuation, and DSP effects.
- [ ] **42. Cross-Platform Audio Preview:** Audio playback and scrubbing support on macOS and Linux (currently Windows-only in Rust3D).

#### H. Sequencer & Cinematics
- [ ] **43. Subsequences & Shot Tracks:** Nesting sequences inside master sequences for multi-shot film/cutscene assembly.
- [ ] **44. Takes & Take Recorder:** Recording live gameplay, mocap, or viewport puppeteering directly into Sequencer takes.
- [ ] **45. Rich Curve Editor:** Dedicated multi-channel Curve Editor with Bézier tangents, weighted tangents, auto-tangents, infinity/extrapolation modes, and Euler filter.
- [ ] **46. Dope Sheet & Keyframe Retiming:** Global/selection-based key scaling, snapping, baking, and time-dilation tracks.
- [ ] **47. Camera Rig Crane & Rig Rail Progress Track:** Functional crane boom/arm/pitch controls and explicit 0–1 progress/speed curves on spline rails.
- [ ] **48. Camera Shake & Post-Process Tracks:** Keyframable procedural camera shakes, lens flares, color grading, and vignette tracks in Sequencer.
- [ ] **49. Sequencer Event & Spawnable Tracks:** Triggering arbitrary logic/events at frames and spawning/destroying temporary actors scoped to a shot.
- [ ] **50. Movie Render Queue (MRQ) Features:** Multi-pass EXR/AOV exports (depth, normals, cryptomatte/object IDs, motion vectors), anti-aliasing temporal/spatial sub-sampling, and render-farm/CLI batching.

#### I. Deformers & Geometry Animation
- [ ] **51. ML Deformer:** Neural-network-based real-time skinning/muscle/cloth deformation approximation.
- [ ] **52. Deformer Graph:** Node-based GPU vertex/skinning deformer pipeline (delta mush, wrinkle maps, custom compute deformers).
- [ ] **53. Alembic / Geometry Cache Playback:** Streaming baked vertex caches (`.abc`) for complex destruction or fluid sims.

#### J. Crowd & Grooming
- [ ] **54. Crowd / Mass Entity Animation:** Instanced/VAT (Vertex Animation Texture) or LOD-driven crowd simulation.
- [ ] **55. Control Rig in Sequencer Layering:** Additive/override animation layers directly on top of baked clips inside Sequencer.
- [ ] **56. Ghosting / Onion Skinning:** Viewport motion-trail and previous/next-frame silhouette ghosting for animators.
- [ ] **57. Motion Trails:** Editable 3D spline motion paths in the viewport for any bone or actor.
- [ ] **58. Timecode & Genlock Support:** SMPTE timecode sync across cameras, audio, and recorded takes.
- [ ] **59. Virtual Production / Composure:** Real-time compositing, chroma-keying, and LED-wall/nDisplay workflows.
- [ ] **60. Animation Blueprint Debugging:** Live watch-values, active state highlighting, and pose-snapshot inspection during playback.
- [ ] **61. Skeleton Tree & Bone Manipulation:** Viewport bone-picking, local/world/parent gizmos, and rest-pose preview in a dedicated Skeleton Editor.
- [ ] **62. Constraint System (Parent, Aim, Orient, Point):** Viewport actor-to-actor and bone-to-actor constraints with offset preservation.

---

### Part 2: Level Editor, World Building & Tools (62 Items)

#### A. Viewport & Navigation
- [ ] **63. Multi-Viewport Layouts:** Simultaneous 4-way (Top/Front/Side/Perspective) or 2-way split viewports.
- [ ] **64. Bookmarks & Camera Speed Presets:** Saved viewport camera bookmarks (`Ctrl+1..9`) and mouse-wheel fly-speed scaling.
- [ ] **65. Viewport View Modes & Buffer Visualizations:** Lit, Unlit, Wireframe, Detail Lighting, Lighting Only, Shader Complexity, Overdraw, UV/Texel Density, and G-Buffer inspectors.
- [ ] **66. Game View & Immersive Mode:** One-key toggle (`G` / `F11`) to hide all editor icons, grids, gizmos, and UI chrome.
- [ ] **67. Pilot Actor:** Snapping the viewport camera to any actor/light/camera to aim it interactively in first-person.
- [ ] **68. Vertex Snapping & Surface Snapping:** Holding `V` to snap pivots/vertices to other mesh vertices, and aligning actors to surface normals on drag.
- [ ] **69. Pivot Editing:** Temporary or permanent pivot-offset editing (`Alt+Middle-Click` / Bake Pivot) directly in the viewport.
- [ ] **70. Measure Tool:** Middle-mouse orthographic/perspective distance, angle, and bounding-box measurement tools.

#### B. Outliner, Details & Scene Organization
- [ ] **71. Play-In-Editor (PIE) & Simulate (SIE):** Running interactive gameplay/physics inside the viewport, ejecting from the player, and inspecting live runtime state.
- [ ] **72. World Partition & Spatial Streaming:** Grid-based automatic cell streaming for large/open worlds instead of single-file level loading.
- [ ] **73. Data Layers:** Toggling subsets of actors (e.g., Day/Night, Destruction states, Quest phases) in-editor and at runtime.
- [ ] **74. Level Instances & Packed Level Actors:** Nesting sub-levels as reusable prefabs/instances with in-place editing.
- [ ] **75. One File Per Actor (OFPA) & Source Control:** Per-actor file storage for multi-user collaboration with Git/Perforce lock/diff/checkout integration.
- [ ] **76. Actor Grouping & Prefab/Blueprint Workflows:** Grouping actors, converting selections to reusable Blueprint/Prefab classes, and propagating property overrides.
- [ ] **77. Property Matrix (Bulk Editing):** Spreadsheet-style multi-actor/multi-asset property editor for batch-editing values across hundreds of items.
- [ ] **78. Details Panel Customization & Search:** Advanced regex/type filtering, favorite properties, and per-component hierarchy inspection.

#### C. Content Browser & Asset Management
- [ ] **79. Reference Viewer & Size Map:** Visual dependency graph showing what references an asset and memory/disk size breakdowns.
- [ ] **80. Asset Audit & Redirectors:** Finding unused assets, fixing moved-file redirectors, and batch-renaming/migrating assets between projects.
- [ ] **81. Collections & Smart Filters:** Color-coded folders, local/shared collections, and saved search filter queries.
- [ ] **82. Auto-Reimport & Source File Watching:** Automatic background re-import when external `.glb`, `.fbx`, `.png`, or `.wav` files change on disk.

#### D. Modeling Mode & Geometry Tools
- [ ] **83. Full Non-Destructive / History Stack or Destructive Poly-Edit:** Extrude, Inset, Bevel, Bridge, Loop Cut, Knife, and Weld on arbitrary meshes.
- [ ] **84. Sculpting Brushes (Dynamic Mesh):** Clay, Smooth, Pinch, Flatten, Inflate, and Move brushes directly on meshes.
- [ ] **85. Boolean, Mirror, Pattern & Lattice Deformers:** Live/baked CSG booleans, radial/linear arrays, and FFD lattice deformation.
- [ ] **86. UV Unwrapping & Layout Editor:** Interactive seam marking, auto-unwrap, island packing, texel-density normalization, and UDIM support.
- [ ] **87. Vertex Color & Attribute Painting:** Brush-based RGBA vertex-color and weight painting (Rust3D currently only has instance tint, no vertex-paint brush).
- [ ] **88. Mesh Simplification & Remeshing:** Decimation, quad/voxel remeshing, hole-filling, and normal/tangent recalculation.
- [ ] **89. Pivot & Collision Authoring in Modeling Mode:** Generating custom convex hulls, boxes, capsules, and UCX collision meshes.

#### E. Landscape, Foliage & Procedural Content (PCG)
- [ ] **90. Landscape Splines:** Road, river, and path splines that automatically deform terrain height and paint material layers.
- [ ] **91. Landscape Edit Layers & Non-Destructive Brushes:** Stacked heightmap layers (base, erosion, blueprint splines) with blend modes.
- [ ] **92. Landscape Material Layer Painting:** Multi-layer weight-blended terrain materials (grass, rock, dirt, snow) with slope/height auto-masks.
- [ ] **93. Foliage Paint Mode:** Brush-based scattering of instanced meshes (trees, grass, rocks) with density, scale/rotation jitter, slope/height filters, and culling.
- [ ] **94. Procedural Content Generation (PCG) Framework:** Node-based spatial graph for scattering forests, rocks, buildings, and roads using splines, terrain, and bounds.
- [ ] **95. Water System:** Built-in spline-based Ocean, Lake, and River actors with buoyancy, waves, and shoreline foam.

#### F. Material & Shader Authoring
- [ ] **96. Node-Based Material Graph Editor:** Full visual shader graph (math, textures, world-position offsets, subsurface, clearcoat, custom HLSL/WGSL nodes).
- [ ] **97. Material Instances & Parameter Inheritance:** Parent/child material hierarchy for instant, zero-recompile parameter tweaking.
- [ ] **98. Material Functions & Layering:** Reusable shader sub-graphs and multi-material blending stacks.
- [ ] **99. Substrate / Stratum Materials:** Layered physical material authoring (e.g., dust over clearcoat over brushed metal).

#### G. Visual Effects (Niagara)
- [ ] **100. Niagara Node/Stack VFX System:** Programmable GPU/CPU particle system with Emitter/System stacks, modules, and scratch-pad graphs (replacing seeded billboards).
- [ ] **101. Mesh, Ribbon & Beam Emitters:** Particles spawning 3D meshes, connected trails/ribbons, and lightning/laser beams.
- [ ] **102. Particle Collision & Events:** Particles colliding with scene geometry, spawning secondary emitters, and reading skeletal mesh surfaces.
- [ ] **103. Fluid / Smoke / Fire Simulation:** Grid-based 2D/3D Eulerian fluid and pyro simulation templates.

#### H. Visual Scripting & Gameplay Framework
- [ ] **104. Blueprint Visual Scripting:** Node-based gameplay/actor scripting (events, functions, macros, timelines, interfaces, casting).
- [ ] **105. Component-Based Actor Architecture:** Attaching arbitrary reusable components (meshes, colliders, audio, scripts, lights) to any actor.
- [ ] **106. Enhanced Input System:** Action/Axis mapping contexts, triggers, and modifiers for keyboard, mouse, and gamepad.
- [ ] **107. Gameplay Debugger & Profiler:** On-screen debug overlays, frame-time/draw-call/GPU profilers (Unreal Insights equivalent).

#### I. Physics, Collision & Destruction
- [ ] **108. Arbitrary Mesh & Convex Collision:** Triangle-mesh and multi-convex-hull collision (Rust3D currently uses axis-aligned bounds only).
- [ ] **109. Full 6-DOF Rigid Body Dynamics:** Contact-driven rotation, angular momentum, friction, restitution, and stacking.
- [ ] **110. Physics Constraints & Joints:** Hinges, ball-sockets, springs, and motors between rigid bodies.
- [ ] **111. Chaos Destruction / Geometry Collections:** Fracturing meshes into destructible chunks with strain fields and debris.
- [ ] **112. Triggers, Volumes & Overlap Events:** Box/Sphere/Capsule trigger volumes firing enter/exit events.

#### J. Lighting, Environment & Post-Processing (Non-Lumen/VSM)
- [ ] **113. Post-Process Volumes:** Localized/unbound volumes for Color Grading (LUTs, Lift/Gamma/Gain), Bloom, Vignette, Chromatic Aberration, and Tone Mapping.
- [ ] **114. Reflection Captures (Box/Sphere) & Planar Reflections:** Baked/realtime cubemap reflection probes for local metallic/rough surfaces.
- [ ] **115. Volumetric Fog & Local Fog Volumes:** Height/distance fog with volumetric scattering and local fog density boxes.
- [ ] **116. Decals (Deferred Decals):** Projecting grime, puddles, cracks, and signage onto arbitrary world surfaces.
- [ ] **117. Light Functions & IES Profiles:** Animated/textured light projection masks and real-world photometric IES light profiles.

#### K. UI, Audio & Editor Extensibility
- [ ] **118. UMG / CommonUI Runtime Integration:** Binding UI widgets directly to live gameplay/scene variables and input routing (extending Widget Blueprint Studio).
- [ ] **119. MetaSounds:** Node-based procedural audio synthesis and interactive sound-cue graphs.
- [ ] **120. Editor Utility Widgets & Python Scripting:** Building custom editor tools/panels in UI or Python for batch automation.
- [ ] **121. Undo/Redo History Panel:** Visual transaction history stack allowing jumps to any prior edit state.
- [ ] **122. Localization & Data Tables:** CSV/JSON DataTable assets and string-table localization pipelines.
- [ ] **123. Build, Packaging & Cooking:** One-click standalone executable packaging for Windows/macOS/Linux with asset cooking.
- [ ] **124. Plugin & Marketplace Architecture:** Modular plugin system for extending editor modes, importers, and runtime systems.
