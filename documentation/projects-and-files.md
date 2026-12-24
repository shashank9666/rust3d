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

**Zip Project** packages the saved project and managed assets. Check what you have permission to redistribute before sharing. Do not rely on external links or missing sidecar textures when sharing a project.

| Format | Use and limits |
| --- | --- |
| GLB / glTF 2.0 | Static meshes, supported materials and compatible skeletal clips. Text glTF packs local BIN and PNG/JPEG sidecars into one managed GLB so the project can reopen without the source folder. Network and parent-directory URIs are not read. |
| VRM | Compatible humanoid rig and supported vowel expressions. Extensions and custom materials vary. |
| VRMA | Motion-only VRM Animation 1.0 asset. Import, then retarget its supported body clips onto a compatible avatar in Sequencer. It is not a placeable model. |
| FBX | Static geometry, [native linear skinning and skeletal takes](animation-interchange.md#native-fbx-skeletal-animation), and [supported animated blend shapes](animation-interchange.md#native-fbx-blend-shape-animation). |
| OBJ | Static geometry; external MTL material behavior is not guaranteed. |
| WAV | Dialogue: 16-bit PCM, mono/stereo, 8–96 kHz, up to 16 MiB. |

3D model import does not impose a fixed source file-size cap. Large meshes and embedded textures still need enough memory to decode, edit, and render; texture dimensions and geometry validation are checked separately.

**File → Export Model** writes the selected static mesh to GLB or OBJ in local coordinates. GLB keeps supported embedded materials and maps; OBJ is for mesh geometry, normals and base UVs. Model export does not include actor placement, rig or animation.

**File > Export Scene to USD** writes the current level as one ASCII USD (.usda)
stage in the project folder. Mesh topology, UVs, normals, camera properties
and time-sampled actor transforms stay editable in USD tools. It is not a
round-trip Rust3D project archive. Skeletal poses export at rest. Material
networks, renderer-specific lighting and effects, sound, and a portable camera
edit track are not included. Keep the native manifest and Content folder as
the editable Rust3D source.
