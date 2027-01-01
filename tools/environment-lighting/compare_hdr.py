"""Compare isolated emission at identical camera samples, on a neutral world."""
from pathlib import Path
import json
import sys
import numpy as np


def compare(root, scene):
    cfg = json.loads((root / (scene + ".json")).read_text())
    h, w = cfg["height"], cfg["width"]
    def read(path, channels):
        raw = np.fromfile(path, dtype="<f2" if channels == 4 else "<f4")
        if not np.isfinite(raw).all() or raw.size != h*w*channels:
            raise ValueError(str(path))
        return raw.reshape(h, w, channels).astype(np.float32)
    for frame in range(len(cfg["frames"])):
        native = [read(root / f"{scene}-{mode}" / f"{frame:04}.rgba16f", 4)
                  for mode in ["off", "default", "source"]]
        alpha = native[0][:,:,3:]
        if not all(np.array_equal(alpha, x[:,:,3:]) for x in native):
            raise ValueError("coverage changed")
        off, old, new = [x[:,:,:3] + (1 - alpha)*cfg["world_strength"] for x in native]
        print(scene, frame, "peak", old.max(), new.max(), "changed",
              np.count_nonzero(np.any(new != old, axis=2)))
        if scene == "sponza":
            if not np.array_equal(old, new) or not np.array_equal(old, off):
                raise ValueError("non-emissive control changed")
            continue
        ref, dark = [read(root / f"cycles-{i}" / f"{frame:04}.rgb32f", 3) for i in [0, 1]]
        core = (new - off).min(axis=2) > 1400
        if not core.any():
            raise ValueError("test needs visible Playset emitter")
        medians = [np.median(x[core]) for x in (old - off, new - off, ref - dark)]
        print("emitter core pixels", core.sum(), "median deltas", *medians)
        # Binary16 precision is 1 at 1500. Do not gate on a noisy path-traced edge.
        if not np.allclose(medians[:2], [64., 1500.], rtol=0., atol=1.):
            raise ValueError("emitter intensity changed")
        # Estimate the remaining discrepancy outside the visible source.
        # Reject a 2-pixel margin to avoid conflating MSAA with transport.
        visible = np.any(new != off, axis=2)
        neighborhood = np.lib.stride_tricks.sliding_window_view(np.pad(visible, 2), (5, 5))
        rest = (alpha[:, :, 0] == 1) & ~neighborhood.any(axis=(-2, -1))
        if not rest.any():
            raise ValueError("test needs non-emitting geometry")
        print("other opaque pixels", rest.sum(), "MAE full / off",
              np.mean(np.abs(new[rest] - ref[rest])), np.mean(np.abs(off[rest] - dark[rest])))
        print("scene linear MAE, old / new / both off", *[np.mean(np.abs(x)) for x in
              (old - ref, new - ref, off - dark)])


if __name__ == "__main__":
    for case in ["playset", "sponza"]:
        compare(Path(sys.argv[1]), case)
