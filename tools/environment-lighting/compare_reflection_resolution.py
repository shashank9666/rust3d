"""Audit matched 32/64px room bakes and analytic silhouette witnesses."""
import argparse
import json
from pathlib import Path
import numpy as np
from compare_reflection_depth import rgb, srgb


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base",type=Path,required=True)
    parser.add_argument("--witness",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    args=parser.parse_args()
    prior=json.loads((Path(__file__).parent/"reflection-depth-results.json").read_text())
    cases=[]
    for case in prior["cases"]:
        name=case["scene"]
        root=args.base/f"{name.lower()}-reflection-depth"
        new=args.base/f"{name.lower()}-reflection-depth64-diffuse32"
        ref=args.base/f"{name.lower()}-extended-cycles"
        old_meta=json.loads((root/"render.json").read_text())
        meta=json.loads((new/"render.json").read_text())
        for k in ["width","height","frames","triangles","materials","compare_reflection_depth","rust3d_relative_power","rust3d_baked_room_sky_strength"]:
            if old_meta[k]!=meta[k]: raise ValueError(f"Unmatched render {name}: {k}")
        w,h=meta["width"],meta["height"]
        frames=[]
        for i in range(meta["frames"]):
            leaf=f"{i:04}.rgba16f"
            low=rgb(root/leaf,w,h,"<f2",4)
            high=rgb(new/leaf,w,h,"<f2",4)
            box=rgb(new/"box-reflection"/leaf,w,h,"<f2",4)
            reference=srgb(rgb(ref/f"{i:04}.rgb32f",w,h,"<f4",3)*case["cycles_gain"])
            native_gain=case["native_gain"]
            d=np.abs(low-high)
            flag_pixels=int(np.count_nonzero(np.abs(high-box).max(axis=-1)))
            if name=="Sponza" and flag_pixels: raise ValueError("Rough-only material depth bypass failed")
            frames.append({"frame":i,"changed_32_64_pixels":int(np.count_nonzero(d.max(axis=-1))),
                "mean_abs_linear_rgb_difference":float(d.mean()),"64px_depth_vs_box_changed_pixels":flag_pixels,
                "32px_mean_abs_rgb8":float(np.abs(srgb(low*native_gain)-reference).mean()),
                "64px_mean_abs_rgb8":float(np.abs(srgb(high*native_gain)-reference).mean())})
        cases.append({"scene":name,"asset_sha256":case["asset_sha256"],"adapter":meta["adapter"],"frames":frames})
    witnesses=[]
    for i in range(6):
        stem=f"layout-{i//3}-camera-{i}"
        truth=np.fromfile(args.witness/f"{stem}-truth.mask",np.uint8).astype(bool)
        row={"layout":i//3,"camera_index":i}
        for key,kind in [("32px","depth32"),("64px","depth")]:
            pixels=np.fromfile(args.witness/f"{stem}-{kind}.rgba16f","<f2").reshape(-1,4)
            if len(pixels)!=len(truth) or not np.isfinite(pixels).all():raise ValueError("Invalid witness")
            mask=pixels[:,0]>.5
            row[key]={"mismatch":int(np.count_nonzero(mask!=truth)),
                      "intersection":int(np.count_nonzero(mask&truth)),
                      "union":int(np.count_nonzero(mask|truth))}
        witnesses.append(row)
    aggregate={k:{"mismatch":sum(f[k]["mismatch"] for f in witnesses),
                  "iou":sum(f[k]["intersection"] for f in witnesses)/sum(f[k]["union"] for f in witnesses)}
                  for k in ["32px","64px"]}
    report={"note":"Native 64px uses stricter intersection tolerance and conservative fallback as well as resolution. Imported reference errors reuse prior fixed gains; centre diffuse coefficients retain the original 32px capture. Analytic witnesses isolate reflected geometry at linear red threshold 0.5.",
            "witnesses":witnesses,"aggregate":aggregate,"cases":cases}
    args.output.write_text(json.dumps(report,indent=2)+"\n",encoding="utf8")
    print(aggregate)
    for case in cases:
        print(case["scene"],np.mean([f["32px_mean_abs_rgb8"] for f in case["frames"]]),
              np.mean([f["64px_mean_abs_rgb8"] for f in case["frames"]]),case["frames"])


if __name__=="__main__":
    main()
