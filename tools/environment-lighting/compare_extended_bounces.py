"""Compare two versus four surface-hit room bakes; fixed gains across variants."""
import argparse
import hashlib
import json
from pathlib import Path
import numpy as np

Y = np.array([.2126, .7152, .0722], dtype=np.float32)


def rgb(path, w, h, dtype, channels):
    a = np.fromfile(path, dtype=dtype)
    if a.size != w*h*channels or not np.isfinite(a).all():
        raise ValueError(f"Invalid linear image: {path}")
    return a.reshape(h, w, channels)[..., :3].astype(np.float32)


def srgb(x):
    x = np.clip(x, 0, 1)
    return np.rint(np.where(x <= .0031308, 12.92*x, 1.055*x**(1/2.4)-.055)*255).astype(np.int16)


def compare(name, root, asset, reference=None, native_gain=None, cycles_gain=None, anchor=None):
    meta = json.loads((root/"render.json").read_text())
    if not meta.get("compare_extended_bounces"):
        raise ValueError("Missing extended-bounce A/B capture flag")
    w,h = meta["width"],meta["height"]
    native = lambda p: rgb(p,w,h,"<f2",4)
    cycles = lambda p: rgb(p,w,h,"<f4",3)
    if anchor:
        # Compare direct-only captures, never fit each bounce variant.
        a,b = native(anchor[0])@Y,cycles(anchor[1])@Y
        lo_a,hi_a = np.quantile(a,[.80,.98])
        lo_b,hi_b = np.quantile(b,[.80,.98])
        valid = (a>max(lo_a,1e-4)) & (a<hi_a) & (b>max(lo_b,1e-4)) & (b<hi_b)
        if valid.sum()<100:
            raise ValueError("Not enough shared bright direct-only pixels for gain")
        native_gain=float(np.median(b[valid]/a[valid]))
        cycles_gain=1.
        calibration={"method":"median luminance ratio on common 80-98 percentile direct-only pixels",
                     "pixels":int(valid.sum())}
    else:
        calibration={"method":"previous fixed Sponza direct-floor registration"} if reference else None
    if reference and (not native_gain or not cycles_gain):
        raise ValueError("Reference comparison requires fixed positive gains")
    frames=[]
    for i in range(meta["frames"]):
        leaf=f"{i:04}.rgba16f"
        old,new=native(root/"legacy-transport"/leaf),native(root/leaf)
        delta=new-old
        row={"frame":i,"changed_pixels":int(np.count_nonzero(np.max(np.abs(delta),axis=-1))),
             "mean_linear_rgb_increase":float(delta.mean()),"mean_abs_linear_rgb_difference":float(np.abs(delta).mean())}
        if reference:
            ref=cycles(reference/f"{i:04}.rgb32f")
            display=srgb(ref*cycles_gain)
            row["two_surface_mean_abs_rgb8"]=float(np.abs(srgb(old*native_gain)-display).mean())
            row["four_surface_mean_abs_rgb8"]=float(np.abs(srgb(new*native_gain)-display).mean())
        frames.append(row)
    if not any(f["changed_pixels"] for f in frames):
        raise ValueError("Variants are identical")
    return {"case":name,"asset_sha256":hashlib.sha256(asset.read_bytes()).hexdigest(),
            "render":meta,"native_gain":native_gain,"cycles_gain":cycles_gain,
            "calibration":calibration,"frames":frames}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base",type=Path,required=True)
    parser.add_argument("--classroom-asset",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    args=parser.parse_args()
    b=args.base
    cases=[
      compare("Sponza",b/"sponza-extended",b/"sponza.glb",b/"sponza-extended-cycles",0.62,1.841397),
      compare("Classroom",b/"classroom-extended",args.classroom_asset,b/"classroom-extended-cycles",
              anchor=(b/"classroom-soft"/"0000.rgba16f",b/"classroom-extended-direct-cycles"/"0000.rgb32f")),
    ]
    result={"note":"Matched geometry and camera, fixed gains before A/B. Lighting and BRDF approximations differ; error is not absolute physical calibration.",
            "reference":"Blender Cycles CPU 96 spp, OIDN, four diffuse bounces, max five total","cases":cases}
    args.output.write_text(json.dumps(result,indent=2)+"\n",encoding="utf-8")
    for case in cases:
        old=np.mean([f["two_surface_mean_abs_rgb8"] for f in case["frames"]])
        new=np.mean([f["four_surface_mean_abs_rgb8"] for f in case["frames"]])
        print(case["case"],f"mean absolute display RGB8 error: {old:.4f} -> {new:.4f}",case["calibration"])


if __name__=="__main__":
    main()
