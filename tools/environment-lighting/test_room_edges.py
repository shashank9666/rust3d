"""Reference motion, diffuse isolation and repeat checks without external assets."""
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np

from compare_room_edges import compare


class RoomEdgeTests(unittest.TestCase):
    def test_camera_motion_and_control_cancel_separately(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "render.json").write_text(json.dumps({
                "height": 1, "width": 1, "frames": 4, "adapter": "fixture",
                "aa": "4x MSAA", "isolated_lighting": True,
            }))
            for mode in ("sample", "center", ""):
                off = root / mode / "no-baked-diffuse"
                off.mkdir(parents=True)
                for i, motion in enumerate((0, 1, 2, 0)):
                    # A moving direct term is common to both plates. Only
                    # the centre variant adds an alternating diffuse error.
                    direct = 4 * motion + int(mode == "sample") * motion
                    error = int(mode == "center") * (-1) ** motion
                    path = f"{i:04}.rgba16f"
                    for folder, value in ((off, direct), (off.parent, direct + 2 + error)):
                        np.array([value, value, value, 1], "<f2").tofile(folder / path)
            result = compare(root)
            self.assertEqual(result["control_pixels"], 0)
            self.assertEqual(result["improved_diffuse_steps"], 2)
            self.assertEqual(result["control_vs_sample_peak"], 2)
            self.assertEqual(result["changed_pixels"], 3)
            self.assertEqual(result["errors"]["diffuse_center"]["temporal_rmse"], 2)
            self.assertEqual(result["errors"]["diffuse_centroid"]["temporal_rmse"], 0)
            self.assertEqual(result["errors"]["full_centroid"]["temporal_rmse"], 1)
            (root / "sample/0003.rgba16f").write_bytes(bytes(8))
            with self.assertRaisesRegex(ValueError, "return"):
                compare(root)


if __name__ == "__main__":
    unittest.main()
