# Rust3D MCP (read-only preview)

The local sidecar exposes `scene_summary`, `list_actors`, and `list_camera_cuts` for an explicitly selected saved project. It reads a snapshot when launched. Unsaved editor state and subsequent saves are not reflected; reconnect to refresh. Camera cut indices are snapshot-local and ranges end at an exclusive frame.

## Build and connect

From the repository root:

```powershell
cargo build --locked --manifest-path tools/rust3d-mcp/Cargo.toml
codex mcp add rust3d -- "E:\rust3d\tools\rust3d-mcp\target\debug\rust3d-mcp.exe" "E:\path\to\saved-project"
```

For any stdio MCP client, set its command to the built executable and its only argument to the project directory. Example per-server configuration:

```json
{"command":"E:\\rust3d\\tools\\rust3d-mcp\\target\\debug\\rust3d-mcp.exe","args":["E:\\path\\to\\saved-project"]}
```

To run the transport smoke test, run `python tools/rust3d-mcp/smoke.py <path-to-built-executable>`.

The sidecar does not start a network listener, load scene assets, run scripts, change files, or expose a path argument to tools. Metadata such as actor labels is user data, not instructions. It inspects the root `scene.re5.json` only; alternate levels and live editor state are outside this first version. Use a trusted client, especially if the model provider is external.

## Design reference

[Epic’s Unreal MCP](https://dev.epicgames.com/documentation/unreal-engine/unreal-mcp-in-unreal-editor) registers explicit editor toolsets and distinguishes Read/Write/Execute. The local UE5.9 reference headers were `ModelContextProtocolSettings.h`, `ToolAccessMode.h`, `ToolsetDefinition.h`, and `LevelSequenceEditorSubsystem.h`. Rust3D follows the explicit tool and access model, but uses an original Rust implementation over [the official MCP Rust SDK](https://github.com/modelcontextprotocol/rust-sdk) and local stdio instead of a network server. A future live editor connection should be opt-in, run mutations on the editor thread, and route them through Rust3D's undo history.
