"""Write even-sized, numbered comparison PNGs as limited-range BT.709 Y4M."""
import argparse
import sys
from pathlib import Path

import numpy as np
from PIL import Image

p = argparse.ArgumentParser()
p.add_argument("directory", type=Path)
p.add_argument("fps", type=int)
a = p.parse_args()
files = sorted(a.directory.glob("frame_*.png"))
if not files or any(path.name != f"frame_{i:04}.png" for i, path in enumerate(files)):
    raise ValueError("expected a contiguous frame_0000.png sequence")
with Image.open(files[0]) as image:
    w, h = image.size
if w % 2 or h % 2 or not 1 <= a.fps <= 60:
    raise ValueError("expected even dimensions and a positive video rate")
out = sys.stdout.buffer
out.write(f"YUV4MPEG2 W{w} H{h} F{a.fps}:1 Ip A1:1 C420jpeg XCOLORRANGE=LIMITED\n".encode())


def plane(values):
    return np.clip(np.rint(values), 0, 255).astype(np.uint8).tobytes()


def downsample(values):
    return values.reshape(h // 2, 2, w // 2, 2).mean(axis=(1, 3))


for image in files:
    with Image.open(image) as frame:
        rgb = np.asarray(frame.convert("RGB"), dtype=np.float32)
    if rgb.shape != (h, w, 3):
        raise ValueError(f"inconsistent dimensions in {image.name}")
    r, g, b = np.moveaxis(rgb, -1, 0)
    y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    out.write(b"FRAME\n")
    out.write(plane(16. + y * (219. / 255.)))
    out.write(plane(128. + downsample(b - y) * (112. / (255. * (1. - 0.0722)))))
    out.write(plane(128. + downsample(r - y) * (112. / (255. * (1. - 0.2126)))))
