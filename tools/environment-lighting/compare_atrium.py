"""Compare native Sponza probes against a registered linear Cycles reference."""
import argparse
from pathlib import Path
import hashlib
import json
import numpy as np
from PIL import Image, ImageDraw, ImageFont

W, H = 480, 270
Y = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
REGIONS = {
    "lit_floor_anchor": (222, 221, 260, 248),
    "left_gallery": (18, 43, 57, 86),
    "right_gallery": (404, 74, 455, 132),
    "far_wall": (219, 77, 270, 112),
}


def read(path, dtype, channels):
    p = np.fromfile(path, dtype=dtype)
    if p.size != W * H * channels or not np.isfinite(p).all():
        raise ValueError(f"Unexpected dimensions or non-finite values: {path}")
    return p.reshape(H, W, channels)[:, :, :3].astype(np.float32)


def median(frame, rect):
    l, t, r, b = rect
    return float(np.median(frame[t:b, l:r] @ Y))


def srgb(rgb, gain):
    v = np.clip(rgb * gain, 0., 1.)
    return np.rint(np.where(v <= 0.0031308, 12.92 * v, 1.055 * v ** (1. / 2.4) - 0.055) * 255.).astype(np.uint8)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path, help="Has match.json and direct/prior/latest/ plus cycles-linear/")
    cli.add_argument("out", type=Path, help="New output directory")
    cli.add_argument("--font-dir", type=Path, help="Optional directory containing Inter fonts")
    cli.add_argument("--no-diffuse-reference", type=Path,
                     help="Optional Cycles render of view 1 with diffuse bounces disabled")
    args = cli.parse_args()
    root, out = args.root, args.out
    reference = json.loads((root / "match.json").read_text())
    if [reference["width"], reference["height"]] != [W, H] or len(reference["frames"]) != 2:
        raise ValueError("Expected the two 480x270 Sponza views")
    def camera(config):
        return (
            [config[k] for k in ["width", "height", "near_clip", "far_clip"]],
            [[f[k] for k in ["eye", "target", "up", "fov_y_deg"]] for f in config["frames"]],
        )
    frames = {"cycles": [read(root / "cycles-linear" / f"{i:04}.rgb32f", "<f4", 3) for i in range(2)]}
    for kind in ("direct", "prior", "latest"):
        config = json.loads((root / f"match-{kind}.json").read_text())
        if camera(config) != camera(reference) or config["light"] != reference["light"]:
            raise ValueError(f"Camera, lens, or native light setup differs: {kind}")
        metadata = json.loads((root / kind / "render.json").read_text())
        if [metadata["width"], metadata["height"], metadata["frames"]] != [W, H, 2]:
            raise ValueError(f"Unexpected native metadata: {kind}")
        frames[kind] = [read(root / kind / f"{i:04}.rgba16f", "<f2", 4) for i in range(2)]
    # One floor-patch scale set from native direct and Cycles at the first pose.
    # Never fit the bake variants independently or use shaded regions as anchors.
    floor = REGIONS["lit_floor_anchor"]
    native_anchor = median(frames["direct"][0], floor)
    reference_anchor = median(frames["cycles"][0], floor)
    if min(native_anchor, reference_anchor) <= 0.01:
        raise ValueError("Bright floor patch unavailable for calibration")
    scale = reference_anchor / native_anchor
    display_gain = 0.62 / scale
    variants = {}
    for name, track in frames.items():
        calibrated = [im if name == "cycles" else im * scale for im in track]
        variants[name] = dict(
            region_linear_luma_by_view=[
                {label: median(im, roi) for label, roi in REGIONS.items()} for im in calibrated
            ],
            mean_display_rgb_mae_codes=float(np.mean([
                np.abs(srgb(im, display_gain).astype(np.int16)
                       - srgb(ref, display_gain).astype(np.int16)).mean()
                for im, ref in zip(calibrated, frames["cycles"])
            ])),
        )
    report = dict(
        shared_glb_sha256=hashlib.sha256((root / "sponza.glb").read_bytes()).hexdigest(),
        asset="Sponza by Frank Meinl/Crytek, CC BY 3.0, Radiance untextured GLB conversion",
        native_linear_gain=scale, shared_display_gain=display_gain,
        floor_anchor_native=native_anchor, floor_anchor_cycles=reference_anchor,
        regions_px=REGIONS, variants=variants,
        caveat="Registered visual trend, not photometric validation. Spot evaluation, shadows and sky transport differ.",
    )
    if args.no_diffuse_reference is not None:
        ablated = read(args.no_diffuse_reference / "0001.rgb32f", "<f4", 3)
        report["cycles_view_1_diffuse_bounce_test"] = {
            name: dict(full=median(frames["cycles"][1], roi), no_diffuse_bounces=median(ablated, roi))
            for name, roi in REGIONS.items()
        }
    out.mkdir(parents=True, exist_ok=False)
    (out / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))

    def font(weight, size):
        files = sorted(args.font_dir.glob(f"*{weight}*.ttf")) if args.font_dir else []
        return ImageFont.truetype(str(files[0]), size) if files else ImageFont.load_default(size)
    image = Image.new("RGB", (1012, 728), "#121923")
    draw = ImageDraw.Draw(image)
    draw.text((18, 15), "Sponza | Lighting across the galleries", font=font("Bold", 24), fill="#f1f6fb")
    for i, (key, label) in enumerate([
        ("direct", "01  Rust3D | No room bake"),
        ("prior", "02  Rust3D | Previous spatial bake"),
        ("latest", "03  Rust3D | Normal-aware bake"),
        ("cycles", "04  Blender Cycles | Offline reference"),
    ]):
        x, y = 18 + (i % 2) * 496, 81 + (i // 2) * 310
        draw.text((x, y - 25), label, font=font("SemiBold", 16), fill="#a8dbff" if i >= 2 else "#d9e5ef")
        image.paste(Image.fromarray(srgb(frames[key][1], display_gain if key == "cycles" else 0.62)), (x, y))
    draw.text((18, 669), "Same untextured geometry and camera. One floor-based calibration, fixed across both views.",
              font=font("Regular", 14), fill="#c7d4e3")
    draw.text((18, 694), "Sponza: Frank Meinl / Crytek, McGuire archive, Radiance conversion (CC BY 3.0).",
              font=font("Regular", 13), fill="#9bacc0")
    image.save(out / "Rust3D-Sponza-Cycles-Lighting.png")


if __name__ == "__main__":
    main()
