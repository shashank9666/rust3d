"""Audit a matched hard or soft spotlight shader A/B; pixel change is NOT reference accuracy."""
import argparse
import json
from pathlib import Path
import numpy as np


def compare(name, root):
    meta = json.loads((root / "render.json").read_text())
    soft = meta.get("compare_soft_blockers", False)
    if soft == meta.get("compare_spot_filter", False):
        raise ValueError(f"{name}: expected exactly one spotlight A/B variant")
    variant = "legacy-soft-blockers" if soft else "legacy-spot-filter"
    frames = []
    for i in range(meta["frames"]):
        file = f"{i:04}.rgba16f"
        def rgb(path):
            pixels = np.fromfile(path, dtype="<f2").reshape(
                meta["height"], meta["width"], 4).astype(np.float32)
            if not np.isfinite(pixels).all():
                raise ValueError(f"{path}: non-finite pixels")
            return pixels[..., :3]
        old = rgb(root / variant / file)
        new = rgb(root / file)
        diff = np.abs(old - new)
        per_pixel = diff.max(axis=-1)
        frames.append({
            "frame": i, "pixels": int(per_pixel.size),
            "changed_pixels": int(np.count_nonzero(per_pixel)),
            "changed_over_0_001_linear": int(np.count_nonzero(per_pixel > 0.001)),
            "mean_absolute_linear_difference": float(diff.mean()),
            "maximum_linear_difference": float(diff.max()),
        })
    if not any(f["changed_pixels"] for f in frames):
        raise ValueError(f"{name}: identical captures; confirm visible spotlight and both shader paths")
    return {"case": name, "render": meta, "frames": frames}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", metavar=("NAME", "CAPTURE_DIR"), nargs=2,
                        action="append", required=True)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    report = {"note": "A/B linear RGB difference, not a ground-truth error score.",
              "cases": [compare(name, Path(root)) for name, root in args.case]}
    data = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.write_text(data, encoding="utf-8")
    else:
        print(data, end="")


if __name__ == "__main__":
    main()
