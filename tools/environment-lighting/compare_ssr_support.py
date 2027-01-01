"""Compare reflected SDR contributions, not underlying scene motion.

Use with the SSR support audit. The prior shader's four jittered samples
are a sampling control, not ray-traced truth. Count positive isolated
responses rather than claiming all spikes are artifacts.
"""
import argparse
import json
from pathlib import Path

import numpy as np


def spikes(signal):
    """Brightest channel rises >=16 codes, >=12 above all 8 neighbors."""
    p = signal.max(axis=-1)
    _, height, width = p.shape
    center = p[:, 1:-1, 1:-1]
    neighbors = np.maximum.reduce([
        p[:, 1+y:height-1+y, 1+x:width-1+x]
        for y in (-1, 0, 1) for x in (-1, 0, 1) if x or y
    ])
    return (center >= 16) & (center - neighbors >= 12)


def rms(values):
    return float(np.sqrt(np.square(values, dtype=np.float64).mean()))


def compare(folder, match):
    shape = match["height"], match["width"], 4
    count = len(match["frames"])
    if min(shape[:2]) < 3 or count < 2:
        raise ValueError("need at least two frames of at least 3x3 pixels")

    def series(name):
        frames = [np.fromfile(folder / f"{name}-{i:02}.rgba8", np.uint8)
                  .reshape(shape)[..., :3] for i in range(count)]
        # Subtraction must be signed, including the second (motion) difference.
        return np.stack(frames).astype(np.float32)

    off = series("off")
    reference = series("ref") - series("ref-off")
    result = {"reference_spikes": int(spikes(reference).sum())}
    for label in ("old", "new"):
        signal = series(label) - off
        error = signal - reference
        result[label] = {
            "spikes": int(spikes(signal).sum()),
            "absolute_signal": float(np.abs(signal).sum(dtype=np.float64)),
            "rms": rms(error),
            "motion_rms": rms(np.diff(error, axis=0)),
            "large_errors": int((np.abs(error).max(axis=-1) >= 32).sum()),
        }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("match", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.folder, json.loads(args.match.read_text())), indent=2))
