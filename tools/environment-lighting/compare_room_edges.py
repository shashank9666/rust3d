"""Compare MSAA room lookup against sample-frequency interpolation.

Run on a RUST3D_ROOM_EDGE_AUDIT folder. The final frame must repeat the
first. Only diffuse lookup coordinates use sample interpolation in the
reference shader. This is a raster reference, not a path-traced image.
"""
import argparse
import json
from pathlib import Path

import numpy as np


def compare(folder):
    meta = json.loads((folder / "render.json").read_text())
    shape = meta["height"], meta["width"], 4
    count = meta["frames"]
    if not 4 <= count <= 120 or meta["aa"] != "4x MSAA" or not meta["isolated_lighting"]:
        raise ValueError("need 4x MSAA, isolated lighting, moving frames and a repeat")

    def read(path, i):
        buf = (path / f"{i:04}.rgba16f").read_bytes()
        if not i and buf != (path / f"{count-1:04}.rgba16f").read_bytes():
            raise ValueError(f"first pose changed after return: {path}")
        rgba = np.frombuffer(buf, "<f2").reshape(shape)
        if not np.isfinite(rgba).all():
            raise ValueError(f"nonfinite frame: {path} {i}")
        return rgba[..., :3].astype(np.float32)

    modes = {"center": folder / "center", "centroid": folder, "sample": folder / "sample"}
    # Stream large captures, retaining only the previous residuals.
    stats = {}
    previous = {}
    changed = 0
    control = 0
    ref_control_peak = 0.
    better_steps = 0
    steps = count - 1
    for i in range(steps):
        full = {k: read(p, i) for k, p in modes.items()}
        off = {k: read(p / "no-baked-diffuse", i) for k, p in modes.items()}
        if not i:
            first = full["center"]
        if i == 1 and np.array_equal(first, full["center"]):
            raise ValueError("camera did not move on first step")
        changed += int(np.any(full["centroid"] != full["center"], axis=-1).sum())
        control += int(np.any(off["centroid"] != off["center"], axis=-1).sum())
        ref_control_peak = max(ref_control_peak, float(np.abs(off["centroid"] - off["sample"]).max()))
        diffuse_step = {}
        for mode in ("center", "centroid"):
            residual = full[mode] - full["sample"]
            for layer, error in (("full", residual),
                                 ("diffuse", residual - (off[mode] - off["sample"]))):
                key = f"{layer}_{mode}"
                data = stats.setdefault(key, dict(mae=0., temporal_mae=0., temporal_mse=0., peak=0.))
                data["mae"] += float(np.abs(error).mean(dtype=np.float64)) / steps
                if i:
                    delta = error - previous[key]
                    step_mae = float(np.abs(delta).mean(dtype=np.float64))
                    if layer == "diffuse":
                        diffuse_step[mode] = step_mae
                    data["temporal_mae"] += step_mae / (steps-1)
                    data["temporal_mse"] += float(np.square(delta, dtype=np.float64).mean()) / (steps-1)
                    data["peak"] = max(data["peak"], float(np.abs(delta).max()))
                previous[key] = error
        if i and diffuse_step["centroid"] < diffuse_step["center"]:
            better_steps += 1
    for data in stats.values():
        data["temporal_rmse"] = data.pop("temporal_mse") ** 0.5
    return dict(adapter=meta["adapter"], moving_frames=steps, changed_pixels=changed,
                control_pixels=control, control_vs_sample_peak=ref_control_peak,
                improved_diffuse_steps=better_steps, errors=stats)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    print(json.dumps(compare(parser.parse_args().capture), indent=2))
