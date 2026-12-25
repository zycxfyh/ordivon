import os
import unittest

class TemporaryGateTest(unittest.TestCase):
    def test_windows_failure_control(self):
        self.assertNotEqual(os.name, "nt", "synthetic Windows-only negative")
