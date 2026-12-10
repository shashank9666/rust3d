# Unreal lighting bake study for Rust Engine 5

## What to borrow

Epic’s [static light mobility](https://dev.epicgames.com/documentation/unreal-engine/static-light-mobility-in-unreal-engine) combines a fixed scene, a build command, and reusable lighting data. Static geometry receives per-level lightmaps. Movable actors need a separate lighting path; do not assume a precomputed lightmap remains valid after animating the receiver.

Epic’s [GPU Lightmass documentation for UE 5.8](https://dev.epicgames.com/documentation/unreal-engine/gpu-lightmass-global-illumination-in-unreal-engine?application_version=5.8) describes baking direct and indirect light into a separate texture parameterization. Its useful prerequisites for us are nonoverlapping, padded lightmap charts inside 0–1 and a scene snapshot that cannot change underneath a running bake. Imported material UVs are not automatically suitable: repeating or mirrored UVs will introduce false texel sharing. GPU Lightmass uses DXR; adopting its authoring workflow does not require bringing its implementation or hardware requirements into this project.

## First native pass

**Build → Bake Directional Shadows** generates a 512² directional depth atlas on the CPU from the fixed world-space triangles. The viewport and MP4 renderer use the same atlas on the GPU to modulate one directional light. This isolates reusable occlusion and supports static terrain/mesh shadows before implementing a UV baker. It is a projected direct-shadow cache, not a per-asset lightmap or global illumination. There is no bounce, local-light bake, probe volume, dynamic casting, or per-surface irradiance.

The first eligible Static Directional Light and visible opaque Static meshes without transform keys or Blueprint motion are used. The **Details > Transform > Mobility** control borrows the authoring distinction from [Unreal Actor Mobility](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-mobility-in-unreal-engine), not its lighting behavior. Movable meshes can still receive this atlas, and no dynamic shadows are generated. Keyed and cutout geometry does not cast into the bake; lit moving geometry may still receive shadows from the fixed set. Selection and camera motion do not invalidate the atlas. Changing caster transforms, visibility, terrain mesh, eligible membership, or the selected light’s direction makes the cached result inactive until the inputs match again or it is rebuilt. The editor stores its own rebuildable atlas in a separate project sidecar, inspired by the separation of authoring data and generated [Unreal lighting BuiltData](https://dev.epicgames.com/documentation/unreal-engine/using-precomputed-lighting-scenarios-in-unreal-engine). It does not use Unreal’s format or implement Lighting Scenarios.

## What to build next

1. Add a lightmap UV channel with chart padding. Test instanced actors independently and reject overlapping UV charts before baking.
2. Bake direct irradiance into UV space and validate on a small room, including thin blockers and textured receivers. Then evaluate one diffuse bounce, comparing quality, bake time, and memory on the user’s Windows hardware. Do not claim Lightmass parity.

Acceptance: a blocker darkens only the chosen light's occluded region; unoccluded pixels and other lights are unchanged; selection/camera changes do not rebuild; geometry and direction changes disable stale shadows; preview and an MP4 at the same frame agree on which camera and static atlas are used. Keep cache limits explicit.
