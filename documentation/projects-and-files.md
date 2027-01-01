# Projects and files

Rust3D starts with a compact splash. The moving progress bar is an estimate; a project only shows Ready after it has loaded. Opening a project directly keeps the splash visible until the editor is ready, without flashing the Project Browser. If loading fails, the Project Browser opens with the error so you can choose another project.

| Project path | Purpose |
| --- | --- |
| `scene.re5.json` | Project entry and main level manifest |
| `Levels/*.level.re5.json` | Named levels in the same project |
| `Content/` | Managed copies of imported source assets |
| `Content/Audio/` | Managed dialogue WAV |
| `project-settings.re5.json` | Native project defaults, including rendering/export settings |
| `editor-preferences.json` | Project editor preferences |
| `scene.autosave.re5.json` | Recovery copy of the main level |

Use **File → New/Open Project** to switch projects, or **New/Open Level** to work within the current project. **Save Current Level As** creates a separate named level without copying the shared Content directory. **Save All** and **Choose Files to Save** handle pending edits. Use Recent Levels, Assets, and Projects to return to recent work. Recovery is separate from a manual save; keep the whole folder together when moving a project.

### Keep material edits when switching levels

A changed Material Editor preview counts as **Unsaved**, even if nothing
else changed. **Apply** updates the live scene without saving it. An explicit
level save (including **Save All** and **Save Current Level As**) includes
the draft. **Reset Draft** before saving to leave it out. The autosave
captures applied scene edits, not unapplied previews. Close, switch and
exit prompts let you keep editing. A failed save leaves the preview intact.

Reimport and removal of that asset wait for you to resolve the draft.
**Asset Audit > Remove from Level** removes an unused entry only from the
current level. It never deletes the managed Content file: other levels, the
previous manual save and recovery copies may still need it. This command
does not reclaim disk space.

### Restore a moved Content folder

If a project or level cannot open because a managed mesh, avatar, or motion file is missing, use **Restore missing project assets → Restore and Open**. Choose **that project's original Content folder**, not an unrelated folder with similarly named files. The repair checks the entire opened level against temporary copies first, then copies back only the missing managed files, under their original names. Existing project assets, sources, actor references, and scene JSON are not replaced. A later disk error may leave the files already restored in place so retry can finish. A failed compatibility check copies nothing into Content.

This does not guess renamed source files or automatically recover separate WAV, LUT, or HDRI dependencies. For legacy files without saved hashes, Rust3D checks compatibility but cannot prove the donor files have the original visual content. The familiar workflow is described in [Unreal's Asset Redirectors reference](https://dev.epicgames.com/documentation/unreal-engine/asset-redirectors-in-unreal-engine), but Rust3D restores owned files rather than creating redirectors.

### Open older versions safely

A legacy camera without a saved focus distance now opens with a 10 m manual focus distance. Authored values are preserved. Opening old scenes or settings does not rewrite them. If an existing level or project settings file becomes unreadable, Save refuses to overwrite it. Use **Save Current Level As** for an editable copy. Future/unsupported scene versions are refused, not silently downgraded.

### Recover an autosave without replacing the original

Opening a project or a named level with a newer autosave offers **Recover as New Level**, **Open Last Save**, and **Cancel**. Recovery writes a new named level, for example **Main Recovered**. Subsequent Save and autosave operations stay in that level. The original level and source autosave are not overwritten by recovery. Content files remain shared; this is not an independent copy of the project or its assets. A damaged autosave reports an error and does not replace the last manual save. If the Main manifest is missing, **Open Last Save** is unavailable.

Normal saves stage and sync the manifest in the same directory before replacing it. With **One File Per Actor (OFPA)** enabled, the manifest points to a complete, separately staged actor generation. A failed or interrupted save cannot partially replace the previous generation. Old actor generations remain on disk so older manifests and backups can still refer to them; automated cleanup is not implemented. **Zip Project** includes only actor generations referenced by the saved levels, not superseded generations. Pre-snapshot OFPA projects still open; save with a current build before relying on this protection. Older editor builds do not read the new OFPA snapshot reference. Autosaves still use the 8 MiB scene-manifest limit. This does not guarantee survival of filesystem or hardware failure. See [Epic's Recovery Hub](https://dev.epicgames.com/documentation/unreal-engine/recovery-hub-in-unreal-engine) for the related recovery workflow reference.


**Zip Project** packages the saved project and managed assets. Check what you have permission to redistribute before sharing. Do not rely on external links or missing sidecar textures when sharing a project.

| Format | Use and limits |
| --- | --- |
| GLB / glTF 2.0 | Static meshes, supported materials and compatible skeletal clips. Text glTF packs local BIN and PNG/JPEG sidecars into one managed GLB so the project can reopen without the source folder. Network and parent-directory URIs are not read. |
| VRM | Compatible humanoid rig and supported vowel expressions. Extensions and custom materials vary. |
| VRMA | Motion-only VRM Animation 1.0 asset. Import, then retarget its supported body clips onto a compatible avatar in Sequencer. It is not a placeable model. |
| FBX | Static geometry, [native linear skinning and skeletal takes](animation-interchange.md#native-fbx-skeletal-animation), and [supported animated blend shapes](animation-interchange.md#native-fbx-blend-shape-animation). |
| OBJ | Static geometry; external MTL material behavior is not guaranteed. |
| WAV | Dialogue: 16-bit PCM, mono/stereo, 8–96 kHz, up to 16 MiB. |

**Embedded lights and bright materials.** GLB mesh import accepts
`KHR_lights_punctual` and reports the number of declared lights. It does
not spawn scene actors: add lights separately. `KHR_materials_emissive_strength`
scales linear emissive RGB before texture sampling. Old projects keep the
default peak of 64. For brighter imports, open **Material Details → Advanced
PBR → Use Source HDR** to recover the source color up to 2048, then Apply,
Save and rebuild any static room lighting. Values above the limit scale
together to preserve hue. This changes the shared material, not the source
file. The default remains 64 on a fresh import of a re-exported GLB;
the original strength is available again in the editor.

GLB export writes normalized RGB plus the strength extension above 1.
An emissive mesh alone does not cast dynamic light on its surroundings;
add a light actor or bake static room lighting. Check exposure and bloom
before enabling high values. HDR output and display tone mapping differ.

3D model import does not impose a fixed source file-size cap. Large meshes and embedded textures still need enough memory to decode, edit, and render; texture dimensions and geometry validation are checked separately.

For static GLB and packed glTF, Rust3D counts triangles across every
mesh placement in the selected scene before it decodes the textures.
The current geometry budget is **1,864,135 candidate triangles**. It comes
from the larger of two separate buffers: 36 bytes per vertex for positions,
normals and color, and 48 for UVs, each capped at 256 MiB. Repeated nodes
count each time. Strips and fans count before degenerate faces are removed.
Source vertex attributes still have a 3,000,000-element limit; large index
streams may reference those same vertices more than once. This is not a
total VRAM estimate. Materials, textures, shadows and render targets need
additional memory.

If a file exceeds that budget, split it into multiple assets. The importer
does not decimate the mesh. OBJ, FBX, skinning and modeling tools retain
their separate limits. Experimental spotlight bounce can test the opaque
rigid triangles of large imports when they fit the device's shared
visibility atlas. See [Rendering and export](rendering-and-export.md).

**File → Export Model** writes the selected static mesh to GLB or OBJ in local coordinates. GLB keeps supported embedded materials and maps; OBJ is for mesh geometry, normals and base UVs. Model export does not include actor placement, rig or animation.

**File > Export Scene to USD** writes the current level as one ASCII USD (.usda)
stage in the project folder. Mesh topology, UVs, normals, camera properties
and time-sampled actor transforms stay editable in USD tools. It is not a
round-trip Rust3D project archive. Skeletal poses export at rest. Material
networks, renderer-specific lighting and effects, sound, and a portable camera
edit track are not included. Keep the native manifest and Content folder as
the editable Rust3D source.
