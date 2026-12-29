"""Compare synchronized native-classroom GLB renders; writes silent-video input.

Python 3 with Pillow and NumPy. Pass measured metadata and the native renderer
outputs; the two pipelines' indirect light and spotlight falloff need not agree.
No temporal denoising, motion interpolation, or per-frame exposure is applied.
"""
import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont


def srgb_to_linear(a):
    return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)


def display(a):
    a = np.clip(a, 0, 1)
    return np.uint8(np.rint(np.where(a <= 0.0031308, 12.92 * a,
                                    1.055 * a ** (1 / 2.4) - 0.055) * 255))


def luma(a):
    return a @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


def pixel_box(normalized, width, height):
    left, top, right, bottom = normalized
    return tuple(int(round(i * d)) for i, d in zip(
        (left, top, right, bottom), (width, height, width, height)))


def read_source(path):
    with Image.open(path) as image:
        return np.asarray(image.convert("RGB"))


def read_native(path, width, height):
    pixels = np.fromfile(path, dtype="<f2")
    if pixels.size != width * height * 4:
        raise ValueError(f"wrong capture byte count: {path.name}")
    rgb = pixels.reshape(height, width, 4)[..., :3].astype(np.float32)
    if not np.isfinite(rgb).all():
        raise ValueError(f"nonfinite native pixels: {path.name}")
    return np.maximum(rgb, 0)


def font(size, bold=False):
    path = "/usr/share/fonts/truetype/dejavu/DejaVuSans"
    try:
        return ImageFont.truetype(path + ("-Bold.ttf" if bold else ".ttf"), size)
    except OSError:
        return ImageFont.load_default()


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--match", type=Path, required=True)
    p.add_argument("--rust", type=Path, required=True)
    p.add_argument("--cycles", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--cycles-label", default="Cycles reference")
    p.add_argument("--scale", type=float)
    p.add_argument("--shared-glb", type=Path)
    args = p.parse_args()
    m = json.loads(args.match.read_text())
    w, h, count = m["width"], m["height"], len(m["frames"])
    args.out.mkdir(parents=True, exist_ok=True)
    if w % 2 or h % 2:
        raise ValueError("comparison panels need even dimensions for YUV 4:2:0")
    first_rust = read_native(args.rust / "0000.rgba16f", w, h)
    first_cycles = read_source(args.cycles / "0000.png")
    # Pre-declared first-frame patch on the upper wall/ceiling. All later
    # frames, including the detail replay, retain this single global scale.
    crop = pixel_box((0.53, 0.10, 0.62, 0.19), w, h)
    l, t, r, b = crop
    rust_roi = luma(first_rust[t:b, l:r])
    ref_roi = luma(srgb_to_linear(first_cycles[t:b, l:r].astype(np.float32) / 255))
    q = (rust_roi > 0.0001) & (ref_roi > 0.001) & (ref_roi < 0.7)
    scale = args.scale if args.scale is not None else (
        float(np.clip(np.median(ref_roi[q]) / np.median(rust_roi[q]), 0.125, 8.0))
        if int(q.sum()) >= 64 else 1.)
    if not np.isfinite(scale) or scale <= 0:
        raise ValueError("invalid display exposure scale")
    header, footer = 50, 22
    frame_count = 0
    metrics = []
    # These are fixed screen regions, not tracked physical material patches.
    regions = {
        "back_chalkboard": (0.48, 0.39, 0.60, 0.48),
        "right_window_bay": (0.91, 0.23, 0.97, 0.49),
        "teacher_desk_area": (0.58, 0.56, 0.70, 0.75),
    }
    region_values = {key: [] for key in regions}
    detail_box = pixel_box((0.54, 0.16, 1., 0.90), w, h)
    for segment in (0, 1):
        for i in range(count):
            native = read_native(args.rust / f"{i:04}.rgba16f", w, h)
            rust = display(native * scale)
            cycles = read_source(args.cycles / f"{i:04}.png")
            if cycles.shape != rust.shape:
                raise ValueError(f"reference frame {i} has a different size")
            if segment == 0:
                delta = (rust.astype(np.float32) - cycles.astype(np.float32)) / 255.
                metrics.append(float(np.mean(np.abs(delta))))
                for label, box in regions.items():
                    x0, y0, x1, y1 = pixel_box(box, w, h)
                    region_values[label].append([
                        float(np.median(luma(rust[y0:y1, x0:x1].astype(np.float32)))),
                        float(np.median(luma(cycles[y0:y1, x0:x1].astype(np.float32)))),
                    ])
            a, bimg = Image.fromarray(rust), Image.fromarray(cycles)
            if segment:
                # Preserve the source pixel aspect ratio. Crop the two
                # panes identically before fitting them to the same canvas.
                dl, dt, dr, db = detail_box
                dw, dh = dr - dl, db - dt
                fit_h = min(dh, int(dw * h / w))
                cw = int(round(fit_h * w / h))
                box = (dl + (dw - cw) // 2, dt + (dh - fit_h) // 2,
                       dl + (dw - cw) // 2 + cw, dt + (dh - fit_h) // 2 + fit_h)
                a = a.crop(box).resize((w, h), Image.Resampling.LANCZOS)
                bimg = bimg.crop(box).resize((w, h), Image.Resampling.LANCZOS)
            canvas = Image.new("RGB", (w * 2, h + header + footer), "#111724")
            canvas.paste(a, (0, header))
            canvas.paste(bimg, (w, header))
            d = ImageDraw.Draw(canvas)
            d.text((10, 6), "Rust3D · 4× MSAA", font=font(16, True), fill="#fafcff")
            d.text((w + 10, 6), args.cycles_label, font=font(16, True), fill="#fafcff")
            d.text((10, 29), "Cinematic spotlight · direct + constant fill", font=font(12), fill="#c1d0e0")
            d.text((w + 10, 29), "Same GLB · CPU path-traced bounce", font=font(12), fill="#c1d0e0")
            d.line([(w - 1, 0), (w - 1, h + header)], fill="#586a82", width=1)
            mode = "DETAIL REPLAY" if segment else "CAMERA TRUCK"
            d.text((10, h + header + 4),
                   f"{mode}  |  {i+1:02d}/{count}  |  Shared camera and geometry · approximate light match · Classroom by Christophe Seux (CC0)",
                   font=font(11), fill="#c1d0e0")
            canvas.save(args.out / f"frame_{frame_count:04}.png")
            if segment == 0 and i == count // 2:
                canvas.save(args.out / "matched-still.jpg", quality=93)
            frame_count += 1
    summary = {
        "matched_camera_samples": count, "fps": m["fps"], "comparison_frames": frame_count,
        "rust_fixed_linear_display_multiplier": scale,
        "calibration_roi_xyxy": crop, "calibration_pixels": int(q.sum()),
        "display_rgb_mae_on_shared_shot": float(np.mean(metrics)),
        "fixed_screen_regions_mean_of_per_frame_median_code_0_255": {
            key: {"rust3d": float(np.mean(values, axis=0)[0]),
                  "cycles": float(np.mean(values, axis=0)[1]), "normalized_xyxy": regions[key]}
            for key, values in region_values.items()
        },
        "metric_warning": "Not a photorealism score. Includes light/material differences, clipping and reference noise.",
    }
    if args.shared_glb is not None:
        with args.shared_glb.open("rb") as source:
            summary["shared_glb_sha256"] = hashlib.file_digest(source, "sha256").hexdigest()
    (args.out / "comparison.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
