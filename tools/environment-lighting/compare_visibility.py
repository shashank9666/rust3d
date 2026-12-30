"""Compare one matched spatial probe bake with/without receiver visibility.

All inputs are from one native_classroom_motion_capture with compare_visibility
enabled. Cycles must use the same shared asset and camera/light match JSON.
See README for the exact command and display gains. These gains are fixed from
prior reference registrations, not fitted to either new variant.
"""
import argparse
import hashlib
import json
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw

p = argparse.ArgumentParser()
p.add_argument("output", type=Path)
p.add_argument("--case", nargs=5, action="append", metavar=("NAME", "ASSET", "ROOT", "NATIVE_GAIN", "REFERENCE_GAIN"), required=True)
a = p.parse_args()
a.output.mkdir(parents=True, exist_ok=False)
report = {}
rows = []
def display(rgb, gain):
    x = np.clip(rgb * gain, 0., 1.)
    return np.rint(255*np.where(x <= 0.0031308, 12.92*x, 1.055*x**(1/2.4)-0.055)).astype(np.uint8)
for name, asset, root, ng, rg in a.case:
    root = Path(root)
    config = json.loads((root / "match-visibility.json").read_text())
    w, h = config["width"], config["height"]
    assert config["compare_visibility"] and len(config["frames"]) == 2
    render = json.loads((root / "native/render.json").read_text())
    assert (render["width"], render["height"], render["frames"]) == (w,h,2)
    ng, rg = float(ng), float(rg)
    values = []
    for i in range(2):
        filename = f"{i:04}"
        before = np.fromfile(root/"native/no-probe-visibility"/f"{filename}.rgba16f",dtype="<f2").astype(np.float32).reshape(h,w,4)[...,:3]
        after = np.fromfile(root/"native"/f"{filename}.rgba16f",dtype="<f2").astype(np.float32).reshape(h,w,4)[...,:3]
        reference = np.fromfile(root/"cycles-linear"/f"{filename}.rgb32f",dtype="<f4").reshape(h,w,3)
        assert all(np.isfinite(x).all() for x in (before,after,reference))
        old,new,ref = display(before,ng),display(after,ng),display(reference,rg)
        metric = lambda img: float(np.abs(img.astype(float)-ref).mean())
        scores = {"before_mean_abs_rgb8":metric(old), "visibility_mean_abs_rgb8":metric(new),
                  "pixels_changed_ge_2_rgb8":int((np.abs(old.astype(int)-new).max(axis=-1)>=2).sum())}
        values.append(scores)
        rows.append((f"{name} · view {i+1}   |   mean RGB error {metric(old):.2f} to {metric(new):.2f}", old, new, ref))
    report[name] = {"asset_sha256":hashlib.sha256(Path(asset).read_bytes()).hexdigest(),
                    "native_gain":ng,"cycles_gain":rg,"capture":render,"match":config,
                    "frames":values,"before_mean":float(np.mean([v["before_mean_abs_rgb8"] for v in values])),
                    "visibility_mean":float(np.mean([v["visibility_mean_abs_rgb8"] for v in values]))}
(a.output/"visibility-results.json").write_text(json.dumps(report,indent=2)+"\n")
w,h=rows[0][1].shape[1::-1]
canvas=Image.new("RGB",(3*w+32, len(rows)*(h+32)+42),(19,25,32))
draw=ImageDraw.Draw(canvas)
for j,label in enumerate(("Original directional blend","Static probe visibility","Cycles · CPU reference")):
    draw.text((8+j*(w+8),10),label,fill=(220,232,244))
for i,(label,*images) in enumerate(rows):
    y=34+i*(h+32)
    draw.text((8,y),label,fill=(220,232,244))
    for j,img in enumerate(images):
        canvas.paste(Image.fromarray(img),(8+j*(w+8),y+20))
canvas.save(a.output/"Rust3D-Visibility-Comparison.png")
