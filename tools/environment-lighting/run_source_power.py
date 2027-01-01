"""Run matched camera + light tests with external GLBs. No private data in git."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
CASES = {"sponza": ("sponza-baked", 256), "classroom": ("spot-bounce-classroom-room", 128),
         "playset": ("spot-bounce-playset", 256)}


HASHES = {
    "sponza": "581b0eb4817fb92223412f1be15a39557c115d6555c099ce7f114885fce7f5bd",
    "classroom": "df9d137bcac00131a4c64041d6a453e669bbd26f8fb747a5d04a7dd650f307c4",
    "playset": "69bce5a89553139d0cb804213929009689178e977ec3839f7bf08d235d612371",
}


def configure(name):
    preset, _ = CASES[name]
    cfg = json.loads((HERE / (preset + ".json")).read_text())
    if name != "sponza":
        cfg.update(width=480, height=270, compare_spot_bounce=False)
    if name == "classroom":
        cfg["room_bake"].update(spatial_diffuse=True, disable_probe_visibility=False)
    return cfg


def run(root, name, asset):
    cfg = configure(name)
    base = root / (name + ".json")
    base.write_text(json.dumps(cfg, indent=2))
    # Our environment chooses a single scene light. Suppress imported glTF
    # lamps on the reference side, not emissive geometry or material textures.
    subprocess.run(["blender", "--disable-autoexec", "-b", "--python-exit-code", "3",
                    "-P", HERE.parent / "classroom-comparison/render_cycles.py"],
                   env=dict(os.environ, CYCLES_ASSET=str(asset), CYCLES_MATCH=str(base),
                            CYCLES_SPP=str(CASES[name][1]), CYCLES_LINEAR="1", CYCLES_RAW_REFERENCE="1",
                            CYCLES_OUTPUT=str(root / (name + "-cycles")), CYCLES_FRAMES="",
                            PREVIEW_ONLY="", CYCLES_DIFFUSE_BOUNCES="3"), check=True)
    for mode in ["before", "watts"]:
        match = base
        if mode == "watts":
            cfg["light"]["source_power"] = True
            match = root / (name + "-watts.json")
            match.write_text(json.dumps(cfg, indent=2))
        subprocess.run(["cargo", "test", "--locked", "native_classroom_motion_capture", "--",
                        "--ignored", "--nocapture", "--test-threads=1"], cwd=HERE.parents[1],
                       env=dict(os.environ, RUST3D_CLASSROOM_GLB=str(asset),
                                RUST3D_CLASSROOM_MATCH=str(match),
                                RUST3D_CLASSROOM_OUT=str(root / (name + "-" + mode))), check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="Fresh work directory holding <scene>.glb only")
    parser.add_argument("scenes", nargs="+", choices=list(CASES))
    args = parser.parse_args()
    root = args.root.resolve()
    for name in args.scenes:
        asset = root / (name + ".glb")
        if not asset.is_file() or any((root / (name + suffix)).exists() for suffix in
                                      [".json", "-watts.json", "-before", "-watts", "-cycles"]):
            parser.error(f"Need {asset} with no previous outputs for {name}")
        if sha256(asset.read_bytes()).hexdigest() != HASHES[name]:
            parser.error(f"Unexpected {asset} revision; verify the source before comparing")
        run(root, name, asset)
