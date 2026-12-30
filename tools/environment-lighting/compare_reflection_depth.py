"""Compare identical box/depth probe renders; reuse previously fixed display gains."""
import argparse
import hashlib
import json
from pathlib import Path
import numpy as np


def rgb(path, w, h, dtype, channels):
    a = np.fromfile(path, dtype=dtype)
    if a.size != w*h*channels or not np.isfinite(a).all():
        raise ValueError(f"Invalid linear image: {path}")
    return a.reshape(h, w, channels)[..., :3].astype(np.float32)


def srgb(x):
    x = np.clip(x, 0, 1)
    return np.rint(np.where(x <= .0031308, 12.92*x, 1.055*x**(1/2.4)-.055)*255).astype(np.int16)


def compare(name, base, asset, gains):
    root = base/f"{name.lower()}-reflection-depth"
    reference = base/f"{name.lower()}-extended-cycles"
    meta = json.loads((root/"render.json").read_text())
    if not meta.get("compare_reflection_depth"):
        raise ValueError("Not an isolated depth reflection A/B")
    native_gain, cycles_gain = gains
    w, h = meta["width"], meta["height"]
    frames = []
    for i in range(meta["frames"]):
        leaf = f"{i:04}.rgba16f"
        box = rgb(root/"box-reflection"/leaf,w,h,"<f2",4)
        corrected = rgb(root/leaf,w,h,"<f2",4)
        ref = rgb(reference/f"{i:04}.rgb32f",w,h,"<f4",3)
        d = np.abs(box-corrected)
        ref_display = srgb(ref*cycles_gain)
        frames.append({
            "frame": i,
            "changed_pixels": int(np.count_nonzero(d.max(axis=-1))),
            "mean_abs_linear_rgb_difference": float(d.mean()),
            "max_abs_linear_rgb_difference": float(d.max()),
            "box_mean_abs_rgb8": float(np.abs(srgb(box*native_gain)-ref_display).mean()),
            "depth_mean_abs_rgb8": float(np.abs(srgb(corrected*native_gain)-ref_display).mean()),
        })
    if name == "Sponza" and any(f["changed_pixels"] for f in frames):
        raise ValueError("Rough-only Sponza should bypass the depth lookup exactly")
    if name == "Classroom" and not any(f["changed_pixels"] for f in frames):
        raise ValueError("Classroom did not exercise real glossy reflections")
    return {
        "scene":name,"asset_sha256":hashlib.sha256(asset.read_bytes()).hexdigest(),
        "native_gain":native_gain,"cycles_gain":cycles_gain,"render":meta,"frames":frames,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base",type=Path,required=True)
    parser.add_argument("--classroom-asset",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    args = parser.parse_args()
    prior = json.loads((Path(__file__).parent/"extended-bounce-results.json").read_text())
    gains = {c["case"]:(c["native_gain"],c["cycles_gain"]) for c in prior["cases"]}
    cases = [compare("Sponza",args.base,args.base/"sponza.glb",gains["Sponza"]),
             compare("Classroom",args.base,args.classroom_asset,gains["Classroom"])]
    report = {"note":"Identical native bakes and cameras with depth flag disabled/enabled. Fixed gains reused from extended-bounce comparison. Reference has different GI and material sampling; differences are not proof of physical accuracy.","cases":cases}
    args.output.write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    for case in cases:
        print(case["scene"],case["frames"])


if __name__ == "__main__":
    main()
