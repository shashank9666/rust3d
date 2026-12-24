"""Build a private Rust3D motion shelf from already-downloaded Mixamo FBX files.

Run in Blender background after --. The source hierarchy is retained; original files are never changed.
"""
import argparse
import json
from pathlib import Path
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import fbx_to_glb as bridge

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("library", type=Path)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    source = args.source.resolve(strict=True)
    library = args.library.resolve()
    if not source.is_dir() or library == source or source in library.parents:
        raise ValueError("Choose the FBX folder and a separate motion library directory.")
    library.mkdir(parents=True, exist_ok=True)
    results = []
    for item in sorted(source.rglob("*")):
        if not item.is_file() or item.suffix.lower() != ".fbx" or item.is_symlink():
            continue
        relative = item.relative_to(source)
        if item.stem.casefold() == "remy":
            results.append({"file": str(relative), "status": "skipped", "reason": "bundled character, not a motion"})
            continue
        dest = library / relative.with_suffix(".glb")
        dest.parent.mkdir(parents=True, exist_ok=True)
        try:
            if dest.is_file():
                _, _, clips = bridge.inspect_glb(dest)
                status = "existing"
            else:
                fbx, target = bridge.check_paths(item, dest)
                with tempfile.TemporaryDirectory(prefix=".rust3d-mixamo-", dir=dest.parent) as folder:
                    staged = Path(folder) / dest.name
                    _, _, clips = bridge.make_glb(fbx, staged, motion_only=True)
                    bridge.publish_new_file(staged, target)
                status = "converted"
            entry = {"file": str(relative), "status": status, "clips": clips}
        except Exception as exc:
            entry = {"file": str(relative), "status": "failed", "reason": str(exc)}
        results.append(entry)
        print("RUST3D_MIXAMO", json.dumps(entry, ensure_ascii=False), flush=True)
    counts = {key: sum(r["status"] == key for r in results)
              for key in ("converted", "existing", "skipped", "failed")}
    print("RUST3D_MIXAMO_SUMMARY", json.dumps(counts), flush=True)
    if counts["converted"] + counts["existing"] == 0:
        raise RuntimeError("No reusable motions were produced.")

if __name__ == "__main__":
    main()
