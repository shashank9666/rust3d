"""Small synthetic readbacks for the native pre-grade A/B report."""
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np

from compare_spot_linear import compare


class SpotAudit(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        (self.root / "spot-audit.json").write_text(
            json.dumps({"width": 3, "height": 1, "frames": 1}))
        for mode in ["off", "standard", "dense"]:
            prefix = self.root / ("0000-" + mode)
            # Equal first pixel after weight normalization. Second pixel
            # has sub-code light, third has a visible difference.
            values = [[1, 0, 0, 2], [1, 1, 1, 2], [0, 0, 0, 2]]
            codes = [100, 100, 0]
            if mode != "off":
                values = [[0.5, 0, 0, 1], [0.501, 0.5, 0.5, 1], [0, 0.1, 0, 1]]
                codes[-1] = 3
            np.asarray(values, dtype="<f2").tofile(prefix.with_suffix(".pregrade.rgba16f"))
            sdr = np.zeros((3, 4), dtype="u1")
            sdr[:, 3] = 255
            sdr.tofile(prefix.with_suffix(".inspect.rgba8"))
            sdr[:, 1] = codes
            sdr.tofile(prefix.with_suffix(".movie.rgba8"))

    def test_subcode_and_weighted_signal(self):
        for row in compare(self.root)["results"]:
            self.assertEqual(row["positive_linear_pixels"], 2)
            self.assertEqual(row["positive_but_same_sdr"], 1)
            self.assertEqual(row["sdr_over_two"], 1)
            self.assertEqual(row["negative_linear_pixels"], 0)

    def test_invalid_shutter_rejected(self):
        for value in (0, -1, np.nan, np.inf):
            with self.subTest(value=value):
                bad = np.ones((3, 4), dtype="<f2")
                bad[0, -1] = value
                bad.tofile(self.root / "0000-standard.pregrade.rgba16f")
                with self.assertRaisesRegex(ValueError, "shutter"):
                    compare(self.root)


if __name__ == "__main__":
    unittest.main()
