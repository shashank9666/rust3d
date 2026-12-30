import tempfile
import unittest
from pathlib import Path

import numpy as np

from compare_spot_relay import compare


class RelayReport(unittest.TestCase):
    def test_measurement_and_repeat(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            setup = {"width": 1, "height": 1, "frames": [0, 1, 0]}
            for i in range(3):
                for label, red in [("one", 1), ("two", 2)]:
                    name = root / f"{i:04}-{label}"
                    np.array([red, i % 2, 0, 2], "<f2").tofile(name.with_suffix(".rgba16f"))
                    np.array([0, i % 2, 0, 255], "u1").tofile(name.with_suffix(".rgba8"))
            result = compare(root, setup)
            self.assertEqual(result["rgba16f"][0]["peak_abs"], 0.5)
            self.assertEqual(result["rgba8"][0]["pixels_brighter"], 0)
            bad = root / "0002-two.rgba16f"
            np.array([3, 0, 0, 2], "<f2").tofile(bad)
            with self.assertRaisesRegex(ValueError, "History"):
                compare(root, setup)
            np.array([np.nan, 0, 0, 2], "<f2").tofile(bad)
            with self.assertRaisesRegex(ValueError, "Invalid"):
                compare(root, setup)


if __name__ == "__main__":
    unittest.main()
