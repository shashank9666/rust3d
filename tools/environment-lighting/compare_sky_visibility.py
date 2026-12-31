"""Compare linear baked lighting to a same-renderer high-ray reference."""
from pathlib import Path
import argparse
import json

import numpy as np


def measure(folder, setup, *, local=False):
    shape = (setup["height"], setup["width"], 4)
    frames = setup["frames"]
    if len(frames) < 3 or frames[0] == frames[1] or frames[-1] != frames[0]:
        raise ValueError("expected two camera poses and an opening pose repeat")

    def read(variant):
        values = []
        for i in range(len(frames)):
            path = folder / f"{i:04}-{variant}.rgba16f"
            data = np.fromfile(path, dtype="<f2").reshape(shape).astype(np.float64)
            if not np.isfinite(data).all():
                raise ValueError(f"nonfinite capture at {path}")
            values.append(data[..., :3])
        if not np.array_equal(values[0], values[-1]):
            raise ValueError(f"camera return mismatch: {variant}")
        if np.array_equal(values[0], values[1]):
            raise ValueError(f"no camera motion: {variant}")
        return np.stack(values[:-1])

    reference = read("reference")
    report = {}
    variants = ["fixed", "tiled"] if local else ["legacy", "projected"]
    # Old captures predate these paths; partial new ones must fail.
    if local and any(folder.glob("*-guided.rgba16f")):
        variants.append("guided")
    if not local and any(folder.glob("*-interleaved.rgba16f")):
        variants.append("interleaved")
    for name in variants:
        error = read(name) - reference
        report[name] = {
            "mean_absolute": float(np.mean(np.abs(error))),
            "rmse": float(np.sqrt(np.mean(error**2))),
            "peak_absolute": float(np.max(np.abs(error))),
            "pose_mae": [float(np.mean(np.abs(frame))) for frame in error],
        }
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    parser.add_argument("settings", type=Path)
    parser.add_argument("--local", action="store_true", help="compare local bounce instead of sky")
    args = parser.parse_args()
    print(json.dumps(measure(args.capture, json.loads(args.settings.read_text()), local=args.local), indent=2))
