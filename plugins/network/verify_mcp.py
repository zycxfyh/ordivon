"""Strict synthetic MCP protocol qualification; run from the repository root."""
import sys
import unittest

if __name__ == "__main__":
    suite = unittest.defaultTestLoader.discover("plugins/network/tests")
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    sys.exit(not (result.testsRun > 0 and result.wasSuccessful()
                  and not result.skipped and not result.expectedFailures))
