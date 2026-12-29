"""Score registered snapshots against one offline reference at fixed exposure.

This is a visual diagnostic, not a photometrically matched renderer score.
The reference and all native variants must come from the same scene/cameras.
"""
import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
from PIL import Image

LUMA = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


def to_srgb(linear):
    x = np.clip(linear, 0.0, 1.0)
    return np.rint(np.where(x <= 0.0031308, x * 12.92, 1.055 * x ** (1 / 2.4) - 0.055) * 255).astype(np.uint8)


def to_linear(rgb8):
    x = rgb8.astype(np.float32) / 255.0
    return np.where(x <= 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)


def native(path, width, height):
    pixels = np.fromfile(path, dtype="<f2")
    if pixels.size != width * height * 4 or not np.isfinite(pixels).all():
        raise ValueError(f"Malformed linear RGBA16F frame: {path}")
    return pixels.reshape((height, width, 4))[:, :, :3].astype(np.float32)


def reference(path, width, height):
    with Image.open(path) as im:
        if im.size != (width, height):
            raise ValueError(f"Wrong reference size {im.size}: {path}")
        return np.asarray(im.convert("RGB"))


def bounds(roi, width, height):
    left, top, right, bottom = (round(v * d) for v, d in zip(roi, [width, height] * 2))
    if not (0 <= left < right <= width and 0 <= top < bottom <= height):
        raise ValueError(f"Empty or out-of-frame comparison region: {roi}")
    return left, top, right, bottom


def measure(rgb, ref, regions):
    abs_rgb = np.abs(rgb.astype(np.int16) - ref.astype(np.int16))
    a, b = to_linear(rgb) @ LUMA, to_linear(ref) @ LUMA
    stats = {}
    for name, (left, top, right, bottom) in regions.items():
        r = np.s_[top:bottom, left:right]
        stats[name] = dict(
            rust_display_linear_luma_median=float(np.median(a[r])),
            cycles_display_linear_luma_median=float(np.median(b[r])),
            rgb_mae_codes=float(abs_rgb[r].mean()),
        )
    return dict(rgb_mae_codes=float(abs_rgb.mean()), regions=stats)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--match", type=Path, required=True, help="Full reference camera path JSON")
    p.add_argument("--asset", type=Path, required=True, help="Shared GLB, recorded by hash")
    p.add_argument("--cycles", type=Path, required=True)
    p.add_argument("--cycles-spp", type=int, required=True, help="Actual sample budget requested for the rendered reference")
    p.add_argument("--frames", nargs="+", type=int, required=True, help="Reference frame IDs in native capture order")
    p.add_argument("--variant", action="append", nargs=3, required=True, metavar=("LABEL", "FOLDER", "CAPTURE_MATCH"))
    p.add_argument("--gain", type=float, required=True, help="One previously chosen linear gain for all native variants")
    p.add_argument("--regions", type=Path, required=True, help="Named normalized rectangles [left,top,right,bottom]")
    p.add_argument("--out", type=Path, required=True, help="New output directory for results.json")
    args = p.parse_args()
    full = json.loads(args.match.read_text())
    width, height = full["width"], full["height"]
    if not (np.isfinite(args.gain) and args.gain > 0):
        p.error("gain must be positive and finite")
    if len(set(args.frames)) != len(args.frames) or not all(0 <= i < len(full["frames"]) for i in args.frames):
        p.error("reference frames must be unique and within the full match path")
    if len({label for label, _, _ in args.variant}) != len(args.variant):
        p.error("variant labels must be unique")
    if args.cycles_spp < 1:
        p.error("Cycles sample budget must be positive")
    regions = {name: bounds(roi, width, height) for name, roi in json.loads(args.regions.read_text()).items()}
    refs = [reference(args.cycles / f"{i:04}.png", width, height) for i in args.frames]
    results = {}
    for label, folder, capture_match in args.variant:
        folder = Path(folder)
        settings = json.loads(Path(capture_match).read_text())
        expected_poses = [full["frames"][i] for i in args.frames]
        camera_keys = ("eye", "target", "up", "fov_y_deg")
        def camera_rows(frames):
            return [[pose[k] for k in camera_keys] for pose in frames]
        if camera_rows(settings["frames"]) != camera_rows(expected_poses) or any(
            settings[key] != full[key] for key in ("width", "height", "near_clip", "far_clip")
        ):
            raise ValueError(f"Camera samples disagree with reference order: {capture_match}")
        capture = json.loads((folder / "render.json").read_text())
        if [capture["width"], capture["height"], capture["frames"]] != [width, height, len(refs)]:
            raise ValueError(f"Capture metadata disagrees with this comparison: {folder}")
        snapshots = [
            measure(to_srgb(native(folder / f"{i:04}.rgba16f", width, height) * args.gain), ref, regions)
            for i, ref in enumerate(refs)
        ]
        results[label] = dict(
            capture=capture,
            room_bake=settings.get("room_bake"),
            authored_inner_cone_deg=settings["light"].get("spot_inner_cone_deg"),
            rgb_mae_codes=float(np.mean([s["rgb_mae_codes"] for s in snapshots])),
            frames=dict(zip(args.frames, snapshots)),
        )
    with args.asset.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    args.out.mkdir(parents=True, exist_ok=False)
    (args.out / "results.json").write_text(json.dumps(dict(
        shared_asset_sha256=digest, width=width, height=height,
        frames=args.frames, native_gain=args.gain, regions=regions,
        cycles_settings={**full["cycles_settings"], "samples_per_pixel": args.cycles_spp},
        note="Shared visual registration. Light units, BRDFs and light transport are not identical.",
        variants=results,
    ), indent=2) + "\n")


if __name__ == "__main__":
    main()
