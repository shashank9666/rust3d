"""Small matched-shot checks; no scene assets required."""
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np

from compare_spot_motion import compare, metrics


class SpotMotion(unittest.TestCase):
    def test_reference_motion_cancels_but_flicker_does_not(self):
        ref = np.array([0., 10., 20., 30.])
        self.assertEqual(metrics(ref + 2, ref)["temporal_mae"], 0)
        self.assertEqual(metrics(ref + [1, -1, 1, -1], ref)["temporal_mae"], 2)
        self.assertRaises(ValueError, metrics, ref * np.nan, ref)

    def test_return_pose_and_weights(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "sequence.json").write_text(json.dumps(
                {"width": 1, "height": 1, "frames": 4}))
            for i, val in enumerate([1, 2, 3, 1]):
                for mode in ("reference", "legacy", "repair"):
                    stem = root / f"{i:04}-{mode}"
                    w = 2 if mode == "legacy" else 1
                    np.array([w*val, 0, 0, w], "<f2").tofile(stem.with_suffix(".rgba16f"))
                    np.array([val, 0, 0, 255], "u1").tofile(stem.with_suffix(".rgba8"))
            self.assertEqual(compare(root)["rgba16f"]["legacy"]["mae"], 0)
            (root / "0003-repair.rgba8").write_bytes(bytes([9, 0, 0, 255]))
            with self.assertRaisesRegex(ValueError, "camera return"):
                compare(root)


if __name__ == "__main__":
    unittest.main()
