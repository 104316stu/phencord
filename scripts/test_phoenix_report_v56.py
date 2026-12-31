#!/usr/bin/env python3
"""Unit tests for schema v56 (`sidebar_collapse`) validation in scripts/check-phoenix-report.py."""

from __future__ import annotations

import copy
import math
import unittest

from test_check_phoenix_report import (
    PINS_PATH,
    cpr,
    make_report,
)


class SchemaV56Tests(unittest.TestCase):
    def _validate(self, report: dict, target: str) -> list[str]:
        return cpr.validate_report(report, target, cpr.load_expect(PINS_PATH, target))[0]

    def test_v55_does_not_require_sidebar_collapse(self) -> None:
        v55 = make_report("macho", "arm64", schema=55)
        del v55["sidebar_collapse"]
        self.assertEqual(self._validate(v55, "osx-arm64"), [])

    def test_v56_requires_sidebar_collapse_on_macos_and_windows(self) -> None:
        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("osx-x64", "macho", "x64"),
            ("win-x64", "pe", "x64"),
            ("win-arm64", "pe", "arm64"),
        ):
            rep = make_report(fmt, arch, schema=56)
            self.assertEqual(self._validate(rep, target), [], f"base v56 {target}")

            missing = copy.deepcopy(rep)
            del missing["sidebar_collapse"]
            self.assertTrue(self._validate(missing, target), f"{target} missing")

            err_rep = copy.deepcopy(rep)
            err_rep["sidebar_collapse"] = {"Err": "width not found"}
            self.assertTrue(self._validate(err_rep, target), f"{target} Err")

            for field in ("width_rva", "end_drag_rva", "rail_rva"):
                for bad_val in (None, 0, -1, True, "0x100"):
                    bad = copy.deepcopy(rep)
                    bad["sidebar_collapse"]["Ok"][field] = bad_val
                    self.assertTrue(self._validate(bad, target), f"{target} {field}={bad_val!r}")

            for bad_border in (None, 0, 0.0, -1.0, True, "1.0", math.nan, math.inf):
                bad = copy.deepcopy(rep)
                bad["sidebar_collapse"]["Ok"]["border"] = bad_border
                self.assertTrue(self._validate(bad, target), f"{target} border={bad_border!r}")

    def test_v56_allows_err_on_linux_and_rejects_malformed(self) -> None:
        for target, arch in (("linux-x64", "x64"), ("linux-arm64", "arm64")):
            rep = make_report("elf", arch, schema=56)
            rep["sidebar_collapse"] = {"Err": "width not called by Workspace::render"}
            self.assertEqual(self._validate(rep, target), [], f"elf Err {target}")

            empty_err = copy.deepcopy(rep)
            empty_err["sidebar_collapse"] = {"Err": ""}
            self.assertTrue(self._validate(empty_err, target), f"empty Err {target}")

            null_sc = copy.deepcopy(rep)
            null_sc["sidebar_collapse"] = None
            self.assertTrue(self._validate(null_sc, target), f"null {target}")

            bad_ok = copy.deepcopy(rep)
            bad_ok["sidebar_collapse"] = {"Ok": {"width_rva": 10, "end_drag_rva": 20, "rail_rva": 0, "border": 1.0}}
            self.assertTrue(self._validate(bad_ok, target), f"bad Ok {target}")


if __name__ == "__main__":
    unittest.main()
