"""Exercise the built sidecar over its actual stdio transport."""
import json
import pathlib
import queue
import subprocess
import sys
import tempfile
import threading

binary = pathlib.Path(sys.argv[1]).resolve(strict=True)
with tempfile.TemporaryDirectory() as directory:
    root = pathlib.Path(directory)
    manifest = root / "scene.re5.json"
    manifest.write_text(json.dumps({
        "version": 1, "assets": [{"file": "not-loaded.glb"}],
        "actors": [{"name": "Cine camera", "visible": True,
                    "scene": {"kind": "cine_camera"}}],
        "sequence": {"fps": 24, "duration_frames": 1440, "camera_cuts": {"674": 0}},
    }), encoding="utf-8")
    before = manifest.read_bytes()
    with subprocess.Popen([str(binary), str(root)], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, encoding="utf-8") as proc:
        lines = queue.Queue()
        threading.Thread(target=lambda: [lines.put(line) for line in proc.stdout], daemon=True).start()
        def send(method, params, ident=None):
            msg = {"jsonrpc": "2.0", "method": method, "params": params}
            if ident is not None:
                msg["id"] = ident
            proc.stdin.write(json.dumps(msg) + "\n")
            proc.stdin.flush()
            if ident is not None:
                response = json.loads(lines.get(timeout=15))
                assert response["id"] == ident, response
                return response

        hello = send("initialize", {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "rust3d-stdio-smoke", "version": "1"},
        }, 1)
        assert "tools" in hello["result"]["capabilities"], hello
        send("notifications/initialized", {})
        tools = send("tools/list", {}, 2)["result"]["tools"]
        assert {x["name"] for x in tools} == {"scene_summary", "list_actors", "list_camera_cuts"}, tools
        assert all(x["annotations"]["readOnlyHint"] for x in tools), tools
        def call(name, args, ident):
            result = send("tools/call", {"name": name, "arguments": args}, ident)["result"]
            assert not result.get("isError"), result
            return json.loads(result["content"][0]["text"])
        assert call("scene_summary", {}, 3)["duration_frames"] == 1440
        assert call("list_actors", {"limit": 1}, 4)["actors"][0]["name"] == "Cine camera"
        cut = call("list_camera_cuts", {}, 5)["cuts"][0]
        assert (cut["first_frame"], cut["end_frame_exclusive"]) == (674, 1440), cut
        denied = send("tools/call", {"name": "list_actors", "arguments": {"path": "elsewhere"}}, 6)
        assert "error" in denied or denied["result"].get("isError"), denied
        proc.stdin.close()
        assert proc.wait(timeout=15) == 0, proc.stderr.read()
    assert manifest.read_bytes() == before and list(root.iterdir()) == [manifest]
print("MCP stdio handshake, three tools, rejected path, and unchanged project verified.")
