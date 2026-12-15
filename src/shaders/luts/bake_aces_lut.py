"""Bake and validate the ACES SDR output LUT; runtime needs no OCIO dependency.

Reproduce: python -m pip install opencolorio==2.4.2 numpy
           python bake_aces_lut.py [output_directory]
"""
from pathlib import Path
import hashlib
import json
import sys

import numpy as np
import PyOpenColorIO as ocio

CONFIG = "ocio://cg-config-v2.2.0_aces-v1.3_ocio-v2.4"
SOURCE = "Linear Rec.709 (sRGB)"
DISPLAY = "sRGB - Display"
VIEW = "ACES 1.0 - SDR Video"
SIZE = 49
MAX_SCENE = 64.0
SCALE = 100.0


def srgb_encode(x):
    x = np.clip(x, 0, 1)
    return np.where(x <= 0.0031308, x * 12.92, 1.055 * x ** (1 / 2.4) - 0.055)


def srgb_decode(x):
    x = np.clip(x, 0, 1)
    return np.where(x <= 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)


def to_shaped(x):
    return np.log2(1 + SCALE * np.clip(x, 0, MAX_SCENE)) / np.log2(1 + SCALE * MAX_SCENE)


def to_input(s):
    return (np.exp2(s * np.log2(1 + SCALE * MAX_SCENE)) - 1) / SCALE


def sample_trilinear(cube, colors):
    grid = to_shaped(colors) * (SIZE - 1)
    base = np.floor(grid).astype(np.int32).clip(0, SIZE - 2)
    frac = grid - base
    rgb = np.zeros((len(colors), 3))
    for b in range(2):
        for g in range(2):
            for r in range(2):
                delta = np.array((r, g, b))
                index = base + delta
                weight = np.prod(np.where(delta, frac, 1 - frac), axis=1)
                rgb += cube[index[:, 2], index[:, 1], index[:, 0], :3] * weight[:, None]
    return rgb


def main(out):
    if ocio.GetVersion() != "2.4.2":
        raise RuntimeError("Use exact pinned opencolorio==2.4.2 for reproducible baking")
    out.mkdir(parents=True, exist_ok=True)
    config = ocio.Config.CreateFromFile(CONFIG)
    reference = config.getProcessor(
        ocio.DisplayViewTransform(src=SOURCE, display=DISPLAY, view=VIEW)
    ).getDefaultCPUProcessor()

    ramp = to_input(np.linspace(0, 1, SIZE, dtype=np.float64))
    # Shape B, G, R, channels. NumPy C order makes R the fastest voxel axis.
    b, g, r = np.meshgrid(ramp, ramp, ramp, indexing="ij")
    encoded = np.ascontiguousarray(np.stack((r, g, b), axis=-1).reshape(-1, 3), dtype=np.float32)
    reference.applyRGB(encoded)
    rgba = np.ones((SIZE**3, 4), dtype="<f2")
    rgba[:, :3] = srgb_decode(encoded)
    payload = rgba.tobytes(order="C")
    filename = f"aces13_srgb_{SIZE}_rgba16f.bin"
    (out / filename).write_bytes(payload)
    cube = np.frombuffer(payload, dtype="<f2").reshape((SIZE, SIZE, SIZE, 4)).astype(np.float32)

    rng = np.random.default_rng(442322)
    reference_steps = np.array([0, 0.001, 0.01, 0.18, 1, 2, 4, 10, 16, 64], dtype=np.float32)
    tests = {
        "creative_scene": rng.uniform(0, 1, (30_000, 3)) * (2.0 ** rng.uniform(-8, 6, (30_000, 1))),
        "independent_channels": to_input(rng.random((30_000, 3))),
        "neutral": np.repeat(np.geomspace(0.000001, MAX_SCENE, 8_192)[:, None], 3, axis=1),
        "saturated": np.concatenate([np.geomspace(1e-6, MAX_SCENE, 4_096)[:, None] * h
                                      for h in np.array([[1,0,0],[0,1,0],[0,0,1],[1,1,0],[1,0,1],[0,1,1]])]),
    }
    metrics = {}
    for label, colors in tests.items():
        intended = np.ascontiguousarray(colors, dtype=np.float32)
        reference.applyRGB(intended)
        intended = np.clip(intended, 0, 1)
        estimated = srgb_encode(sample_trilinear(cube, colors))
        error = np.abs(estimated - intended) * 255
        per_pixel = error.max(axis=1)
        metrics[label] = {
            "sample_count": len(colors),
            "mean_abs_channel_error_in_8bit_steps": round(float(error.mean()), 6),
            "p99_max_channel_error_in_8bit_steps": round(float(np.quantile(per_pixel, .99)), 6),
            "maximum_channel_error_in_8bit_steps": round(float(error.max()), 6),
        }
    expected = np.repeat(reference_steps[:, None], 3, axis=1)
    reference.applyRGB(expected)
    bytes_lut = np.rint(srgb_encode(sample_trilinear(cube, np.repeat(reference_steps[:, None], 3, axis=1))) * 255).astype(np.uint8)
    gpu_patches = np.array([[.18]*3, [1.]*3, [4.]*3, [16.]*3,
                            [4., .5, .1], [.03, .17, .9]], dtype=np.float32)
    patch_ref = gpu_patches.copy()
    reference.applyRGB(patch_ref)
    patch_lut = srgb_encode(sample_trilinear(cube, gpu_patches))
    results = {
        "ocio_version": ocio.GetVersion(), "config": CONFIG, "source": SOURCE,
        "display": DISPLAY, "view": VIEW, "size": SIZE, "bytes": len(payload),
        "file": filename, "sha256": hashlib.sha256(payload).hexdigest(),
        "encoding": "little-endian RGBA f16, display-linear sRGB RGB, alpha 1",
        "order": "red/x fastest, green/y, blue/z slowest",
        "shape": f"log2(1 + {SCALE}*clamp(scene,0,{MAX_SCENE}))/log2({1+SCALE*MAX_SCENE})",
        "texture_coordinate": f"(shaped*{SIZE-1}+0.5)/{SIZE}",
        "metrics": metrics,
        "gpu_regression_inputs": gpu_patches.tolist(),
        "gpu_regression_reference_8bit": np.rint(np.clip(patch_ref, 0, 1)*255).astype(np.uint8).tolist(),
        "gpu_regression_lut_8bit": np.rint(patch_lut*255).astype(np.uint8).tolist(),
        "neutral_input": [float(x) for x in reference_steps],
        "neutral_reference_8bit": np.rint(np.clip(expected[:, 0], 0, 1)*255).astype(np.uint8).tolist(),
        "neutral_lut_8bit": bytes_lut[:, 0].tolist(),
    }
    if not (metrics["creative_scene"]["p99_max_channel_error_in_8bit_steps"] < 4
            and metrics["neutral"]["maximum_channel_error_in_8bit_steps"] < 1
            and np.all(np.diff(bytes_lut[:, 0].astype(np.int32)) >= 0)):
        raise RuntimeError(f"ACES LUT validation envelope violated: {metrics}")
    (out / "aces13_lut_qa.json").write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main(Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent)
