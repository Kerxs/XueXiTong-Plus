# -*- coding: utf-8 -*-
"""The statistics always carry the app version: a task process started without the window (no
XXTPLUS_VERSION) used to report none, listed as "unknown" by the collector."""
import os
import re
import unittest
from pathlib import Path
from unittest import mock

from api import telemetry
from core.version import APP_VERSION


class VersionTest(unittest.TestCase):
    def test_shared_version_equals_the_window_version(self):
        text = (Path(__file__).resolve().parents[1] / "ui" / "controller.py").read_text(encoding="utf-8")
        self.assertEqual(re.search(r'^APP_VERSION = "([^"]+)"', text, re.M).group(1), APP_VERSION)

    def test_without_the_window_the_own_version_is_used(self):
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("XXTPLUS_VERSION", None)
            self.assertEqual(telemetry.app_version(), APP_VERSION)

    def test_the_window_value_wins(self):
        with mock.patch.dict(os.environ, {"XXTPLUS_VERSION": "9.9.9"}):
            self.assertEqual(telemetry.app_version(), "9.9.9")

    def test_reports_carry_it(self):
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("XXTPLUS_VERSION", None)
            with mock.patch.object(telemetry, "install_id", return_value="0" * 32):   # writes nothing
                report = telemetry._report("run", {"runs": 1})
        self.assertRegex(report["app"], r"^\d+(\.\d+){1,3}$")


if __name__ == "__main__":
    unittest.main()
