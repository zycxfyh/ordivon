"""Core verification must observe an ordinary pass and no suppressed outcomes."""
import sys

import pytest


class CoreEvidenceGate:
    def __init__(self):
        self.passed = False
        self.suppressed = False

    def pytest_collectreport(self, report):
        self.suppressed |= report.skipped

    def pytest_runtest_logreport(self, report):
        suppressed = report.skipped or hasattr(report, "wasxfail")
        self.suppressed |= suppressed
        self.passed |= report.when == "call" and report.passed and not suppressed

    def pytest_sessionfinish(self, session, exitstatus):
        # Preserve every native nonzero exit, including collection failures.
        if exitstatus == pytest.ExitCode.OK and (not self.passed or self.suppressed):
            print("Core gate: require an ordinary pass and no skipped/xfailed/xpassed outcomes", file=sys.stderr)
            session.exitstatus = pytest.ExitCode.TESTS_FAILED


def pytest_configure(config):
    config.pluginmanager.register(CoreEvidenceGate(), "ordivon-core-evidence-gate")
