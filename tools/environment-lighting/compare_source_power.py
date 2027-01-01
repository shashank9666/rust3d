"""Registered Rust3D vs Cycles, with no exposure fitting or image alignment."""
import argparse
from hashlib import sha256
import json
from pathlib import Path

import flip_evaluator as flip
import numpy as np
from skimage.metrics import structural_similarity


def read(path, width, height, channels):
    raw = np.fromfile(path, dtype="<f2" if channels == 4 else "<f4")
    if raw.size != width * height * channels or not np.isfinite(raw).all():
        raise ValueError(f"Invalid plate: {path}")
    return raw.reshape(height, width, channels)[:, :, :3].astype(np.float32)


def srgb(linear):
    x = np.clip(linear, 0, 1)
    return np.where(x <= 0.0031308, 12.92 * x, 1.055 * x ** (1 / 2.4) - 0.055)


def metrics(reference, test):
    # Both inputs share Standard sRGB, zero EV. Record a separate unclipped
    # scene-linear residual so a white clipped highlight cannot hide error.
    a, b = srgb(reference), srgb(test)
    error, mean, _ = flip.evaluate(a, b, "LDR", inputsRGB=True, applyMagma=False,
                                   parameters={"ppd": 67.0})
    mse = float(np.mean((a - b) ** 2, dtype=np.float64))
    return dict(flip_mean=float(mean), flip_p95=float(np.percentile(error, 95)),
                ssim=float(structural_similarity(a, b, data_range=1.0, channel_axis=2)),
                psnr_db=float(-10 * np.log10(mse)) if mse else None,
                linear_mae=float(np.mean(np.abs(reference - test), dtype=np.float64)),
                over_one_fraction=float(np.mean(test.max(axis=2) > 1)))


def compare(root, name):
    cfg = json.loads((root / f"{name}.json").read_text())
    alt = json.loads((root / f"{name}-watts.json").read_text())
    if alt["light"].pop("source_power", None) is not True or cfg != alt:
        raise ValueError("Only Source Power may change between runs")
    w, h, n = cfg["width"], cfg["height"], len(cfg["frames"])
    result = dict(glb_sha256=sha256((root / f"{name}.glb").read_bytes()).hexdigest(),
                  width=w, height=h, watts=cfg["light"]["watts"])
    for mode in ["before", "watts"]:
        folder = root / f"{name}-{mode}"
        meta = json.loads((folder / "render.json").read_text())
        power = cfg["light"]["watts"] / (4 * np.pi ** (2 if mode == "watts" else 1))
        if ([meta[k] for k in ("width", "height", "frames")] != [w, h, n]
                or meta["source_power"] != (mode == "watts")
                or not np.isclose(meta["rust3d_relative_power"], power)):
            raise ValueError(f"Capture metadata does not match {mode} settings")
        result[mode] = [metrics(
            read(root / f"{name}-cycles" / f"{i:04}.rgb32f", w, h, 3),
            read(folder / f"{i:04}.rgba16f", w, h, 4)) for i in range(n)]
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("scenes", nargs="+")
    args = parser.parse_args()
    print(json.dumps({s: compare(args.root, s) for s in args.scenes}, indent=2, allow_nan=False))
