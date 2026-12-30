"""Check native spotlight captures. Change and motion are not accuracy scores."""
import argparse
import json
from pathlib import Path

import numpy as np


def compare(folder, baseline=None):
    meta = json.loads((folder / "render.json").read_text())
    if not meta["compare_spot_bounce"] or meta["rust3d_baked_room_sky_strength"] is not None:
        raise ValueError("expected a completed unbaked spotlight capture")
    shape = meta["height"], meta["width"], 4
    result = {"dimensions": shape[:2], "fixed": [], "motion": {}}
    checked = 0

    def read(name, legacy=True):
        nonlocal checked
        data = (folder / name).read_bytes()
        if legacy and baseline is not None:
            if data != (baseline / name).read_bytes():
                raise ValueError(f"legacy capture changed: {name}")
            checked += 1
        if name.endswith("rgba16f"):
            linear = np.frombuffer(data, dtype="<f2").reshape(shape)
            if not np.isfinite(linear).all():
                raise ValueError(f"non-finite HDR values: {name}")
            return
        return np.frombuffer(data, dtype=np.uint8).reshape(shape)[..., :3].astype(np.int16)

    for i in range(meta["frames"]):
        read(f"{i:04}.rgba16f")
        for suffix in ("", "-movie"):
            def capture(mode):
                return read(f"{i:04}-spot-bounce-{mode}{suffix}.rgba8", mode != "dense")

            off = capture("off")
            changed = {}
            for mode in ("full", "on", "dense"):
                delta = capture(mode) - off
                changed[mode] = int((np.abs(delta).max(axis=2) > 2).sum())
            result["fixed"].append({"pose": i, "movie": bool(suffix), "pixels_over_2": changed})

    def motion(mode):
        return np.stack([read(f"motion-{i:04}-spot-{mode}.rgba8", mode != "dense")
                         for i in range(12)])

    off = motion("off")
    for mode in ("full", "half", "dense"):
        increment = motion(mode) - off
        result["motion"][mode] = {
            "absolute_increment": int(np.abs(increment).sum()),
            "absolute_second_difference": int(np.abs(np.diff(increment, n=2, axis=0)).sum()),
        }
    result["identical_legacy_files"] = checked
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    parser.add_argument("--baseline", type=Path, help="Require bit-identical pre-dense paths")
    args = parser.parse_args()
    print(json.dumps(compare(args.capture, args.baseline), indent=2))
