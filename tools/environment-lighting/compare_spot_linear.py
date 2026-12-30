"""Compare pre-grade movie light to final display. Not a ground-truth metric."""
import argparse
import json
from pathlib import Path

import numpy as np


def compare(folder):
    meta = json.loads((folder / "spot-audit.json").read_text())
    shape = meta["height"], meta["width"], 4
    rows = []
    for pose in range(meta["frames"]):
        def read(mode, suffix, dtype):
            path = folder / f"{pose:04}-{mode}.{suffix}"
            return np.fromfile(path, dtype).reshape(shape).astype(np.float32)

        def linear(mode):
            p = read(mode, "pregrade.rgba16f", "<f2")
            if not np.isfinite(p).all() or (p[..., 3] <= 0).any():
                raise ValueError(f"bad shutter weights or color at pose {pose}: {mode}")
            return p[..., :3] / p[..., 3:]

        def srgb(mode, target):
            return read(mode, target + ".rgba8", "u1")[..., :3]

        reference = linear("off")
        off = srgb("off", "movie")
        if srgb("off", "inspect").any():
            raise ValueError("disabled spotlight inspection was not black")
        for mode in ("standard", "dense"):
            diff = linear(mode) - reference
            coverage = np.any(diff > 0, axis=-1)
            codes = abs(srgb(mode, "movie") - off).max(axis=-1)
            rows.append({
                "pose": pose, "mode": mode,
                "positive_linear_pixels": int(coverage.sum()),
                "negative_linear_pixels": int(np.any(diff < 0, axis=-1).sum()),
                "peak_linear_increment": float(diff.max()),
                "linear_rgb_sum": float(diff.sum(dtype=np.float64)),
                "positive_but_same_sdr": int((coverage & (codes == 0)).sum()),
                "sdr_changed": int((codes > 0).sum()),
                "sdr_over_two": int((codes > 2).sum()),
                "peak_sdr_change": int(codes.max()),
                "inspection_pixels": int(srgb(mode, "inspect").any(axis=-1).sum()),
            })
    return {**meta, "results": rows}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.capture), indent=2))
