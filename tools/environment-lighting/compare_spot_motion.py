"""Measure half-resolution reconstruction against a matched full receiver grid.

The reference uses the same light samples, camera, MSAA and shutter. Not a
path-traced reference or a proof of perceptual stability. Last pose must
repeat the first after the camera has moved; it is excluded from scoring.
"""
import argparse
import json
from pathlib import Path

import numpy as np


def metrics(test, reference):
    """Absolute spatial and frame-to-frame reconstruction error."""
    if test.shape != reference.shape or test.shape[0] < 3:
        raise ValueError("need three or more matched frames")
    if not (np.isfinite(test).all() and np.isfinite(reference).all()):
        raise ValueError("nonfinite reconstruction")
    residual = test - reference
    delta = np.diff(residual, axis=0)
    return {
        "mae": float(np.abs(residual).mean(dtype=np.float64)),
        "temporal_mae": float(np.abs(delta).mean(dtype=np.float64)),
        "temporal_peak": float(np.abs(delta).max()),
        "temporal_rmse": float(np.sqrt(np.square(delta, dtype=np.float64).mean())),
    }


def compare(folder):
    meta = json.loads((folder / "sequence.json").read_text())
    shape = meta["height"], meta["width"], 4
    count = meta["frames"]
    if not 4 <= count <= 120:
        raise ValueError("need three moving frames plus one repeated pose")

    def read(mode, ext):
        def frame(i):
            path = folder / f"{i:04}-{mode}.{ext}"
            dtype = "<f2" if ext == "rgba16f" else "u1"
            p = np.fromfile(path, dtype).reshape(shape).astype(np.float32)
            if ext == "rgba16f":
                if not np.isfinite(p).all() or (p[..., 3] <= 0).any():
                    raise ValueError(f"invalid shutter: {path}")
                return p[..., :3] / p[..., 3:]
            return p[..., :3]

        frames = np.stack([frame(i) for i in range(count)])
        if not np.array_equal(frames[0], frames[-1]):
            raise ValueError(f"{mode}/{ext}: first pose changed after camera return")
        if np.array_equal(frames[0], frames[1]):
            raise ValueError(f"{mode}/{ext}: no motion on first step")
        return frames[:-1]

    for ext in ("rgba16f", "rgba8"):
        ref = read("reference", ext)
        meta[ext] = {mode: metrics(read(mode, ext), ref) for mode in ("legacy", "repair")}
    return meta


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.capture), indent=2))
