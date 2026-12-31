import tempfile
import unittest
from pathlib import Path

import numpy as np

from compare_sky_visibility import measure


class SkyVisibilityReport(unittest.TestCase):
    def test_local_bounce_uses_its_own_pair(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            args = {"height": 1, "width": 1, "frames": [0, 1, 0]}
            for mode, gain in [("fixed", 0.25), ("tiled", 0.0625), ("reference", 0.)]:
                for i, x in enumerate(args["frames"]):
                    np.array([gain, x, 0, 1], "<f2").tofile(root / f"{i:04}-{mode}.rgba16f")
            report = measure(root, args, local=True)
            self.assertEqual(report["fixed"]["peak_absolute"], 0.25)
            self.assertEqual(report["tiled"]["peak_absolute"], 0.0625)

            self.assertNotIn("guided", report)
            for i, x in enumerate(args["frames"]):
                np.array([0.03125, x, 0, 1], "<f2").tofile(root / f"{i:04}-guided.rgba16f")
            self.assertEqual(measure(root, args, local=True)["guided"]["peak_absolute"], 0.03125)
            (root / "0001-guided.rgba16f").unlink()
            with self.assertRaises(FileNotFoundError):
                measure(root, args, local=True)

    def test_scores_and_bad_captures(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            args = {"height": 1, "width": 1, "frames": [0, 1, 0]}
            for mode, gain in [("legacy", 0.5), ("projected", 0.125), ("interleaved", 0.0625), ("reference", 0.)]:
                for i, x in enumerate(args["frames"]):
                    np.array([gain, x, 0, 1], "<f2").tofile(root / f"{i:04}-{mode}.rgba16f")
            report = measure(root, args)
            self.assertAlmostEqual(report["legacy"]["mean_absolute"], 0.5 / 3)
            self.assertAlmostEqual(report["projected"]["mean_absolute"], 0.125 / 3)
            self.assertAlmostEqual(report["interleaved"]["mean_absolute"], 0.0625 / 3)
            (root / "0000-interleaved.rgba16f").unlink()
            with self.assertRaises(FileNotFoundError):
                measure(root, args)
            for path in root.glob("*-interleaved.rgba16f"):
                path.unlink()
            self.assertEqual(set(measure(root, args)), {"legacy", "projected"})
            # Changing only the return pose must not pass as camera motion.
            broken = root / "0002-projected.rgba16f"
            np.array([0.125, 1, 0, 1], "<f2").tofile(broken)
            with self.assertRaisesRegex(ValueError, "return"):
                measure(root, args)
            np.array([np.inf, 0, 0, 1], "<f2").tofile(broken)
            with self.assertRaisesRegex(ValueError, "nonfinite"):
                measure(root, args)


if __name__ == "__main__":
    unittest.main()
