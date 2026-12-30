"""Audit identical Rust3D cameras with one and two spotlight bounces."""
import argparse
import json
from pathlib import Path

import numpy as np


def rgb(path, shape, linear=False):
    buf = np.fromfile(path, "<f2" if linear else "u1").reshape(*shape, 4).astype(np.float32)
    if not np.isfinite(buf).all() or (buf[..., 3] <= 0).any():
        raise ValueError(f"Invalid accumulation or alpha at {path}")
    return buf[..., :3] / buf[..., 3:] if linear else buf[..., :3]


def difference(one, two):
    change = two - one
    return {"mean_rgb_increment": float(change.mean(dtype=np.float64)),
            "pixels_brighter": int(np.any(change > 0, axis=-1).sum()),
            "pixels_darker": int(np.any(change < 0, axis=-1).sum()),
            "peak_abs": float(np.abs(change).max())}


def compare(root, setup):
    shape = (setup["height"], setup["width"])
    frames = setup["frames"]
    if len(frames) < 3 or frames[0] != frames[-1] or frames[0] == frames[1]:
        raise ValueError("Capture needs motion followed by a repeated opening pose")
    results = {}
    for ext in ("rgba16f", "rgba8"):
        def load(i, label):
            return rgb(root / f"{i:04}-{label}.{ext}", shape, ext == "rgba16f")
        for label in ("one", "two"):
            if not np.array_equal(load(0, label), load(len(frames)-1, label)):
                raise ValueError(f"History dependence in {label}.{ext}")
        results[ext] = [difference(load(i, "one"), load(i, "two"))
                        for i in range(len(frames)-1)]
    if not any(row["pixels_brighter"] for row in results["rgba16f"]):
        raise ValueError("No measured positive linear contribution")
    for name in ("lit", "bounce"):
        pair = [root / f"{label}-{name}.rgba8" for label in ("one", "two")]
        if any(p.exists() for p in pair):
            results[name] = difference(*(rgb(p, (450, 800)) for p in pair))
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    parser.add_argument("settings", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.capture, json.loads(args.settings.read_text())), indent=2))
