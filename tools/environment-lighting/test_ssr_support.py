import unittest

import numpy as np

from compare_ssr_support import spikes


class SupportTests(unittest.TestCase):
    def test_rejects_border_dark_and_connected_responses(self):
        signal = np.zeros((4, 5, 6, 3), dtype=np.float32)
        signal[0, 0, 2, 1] = 100
        signal[1, 2, 2] = -60
        signal[2, 2, 2, 0] = 26
        signal[2, 3, 3, 1] = 15
        signal[3, 2, 2, 2] = 16
        signal[3, 2, 3, 1] = 4
        self.assertEqual(np.argwhere(spikes(signal)).tolist(), [[3, 1, 1]])


if __name__ == "__main__":
    unittest.main()
