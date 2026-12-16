# Interchange acceptance checks

An export is not verified until an independent reader opens it and the data
that matters to the shot still matches. Keep the native Rust3D project as the
authoritative editable copy. Record the application versions and importer
settings used for each round-trip; do not equate loading a file with preserving
its behavior.

## Coverage priorities

| Path | First acceptance gate | Later coverage |
| --- | --- | --- |
| GLB / glTF | Mesh topology, PBR maps, UV seams, a skin and a named clip | Export rig, skin, morphs and clips; compatible animation interpolation |
| FBX | A rigged character and baked clip transferred through the optional conversion tool | Native skeletal ingest and export; multiple takes and root motion |
| VRM / VRMA | A reusable body-motion clip retargets to two differently proportioned avatars | Expressions, gaze, optional hip motion and version/facing parity |
| USD | Another reader opens editable meshes, transforms and cameras; match motion at three times | UsdSkel, material bindings, larger binary stages, lights and organized layers |
| Alembic | Pending: round-trip one baked vertex cache | Cloth, hair, destruction and meshes with changing topology |
| EXR and WAV | Pending: pass a scene-linear image sequence and a separate synchronized WAV to a compositor | OCIO config handoff, alpha and auxiliary render passes |

## Golden assets

1. **Rigged character.** Use a two-joint fixture for fast checks and a real
   humanoid for the visual pass. Include an off-center root, different rest
   pose/facing, skin weights, short named clips, a planted foot, a blink and
   a mouth cue. Check the facing, bind pose, scale, actual deformed vertices,
   clip start/end, loop boundary, and root displacement. Verify in-place and
   travel modes independently.
2. **Scene and camera.** Include two objects with duplicate display names, a
   mirrored transform, UV seams, one animated object, a camera move and two
   cuts. Check units, axes, transforms, winding, UVs, texture color spaces,
   lens and framing. Bake only what the target format cannot preserve as
   authoring data, and label lossy conversions.
3. **Delivery pass.** Reopen after moving the project folder so no accidental
   source path dependency remains. Read the export in a second application.
   Verify filenames, frame count and exact audio alignment; compare first,
   middle, last and cut-adjacent samples. Do not publish or overwrite assets
   during a test.

Specifications: [glTF 2.0](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html),
[VRM Animation](https://vrm.dev/en/vrma/),
[OpenUSD UsdSkel](https://openusd.org/release/api/usd_skel_page_front.html),
[Autodesk FBX workflow](https://help.autodesk.com/view/MAYAUL/2026/ENU/?guid=GUID-2DB6E7B0-04B8-4585-91E9-7D64B02D0338),
and [Alembic](https://docs.alembic.io/).
