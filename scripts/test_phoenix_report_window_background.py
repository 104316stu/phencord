#!/usr/bin/env python3
"""Unit tests for the window background in scripts/check-phoenix-report.py."""

from __future__ import annotations

import unittest
from typing import Any

from test_check_phoenix_report import (
    PINS_PATH,
    cpr,
    make_report,
)

SWITCH = {"window_vtable_rva", "set_background_rva"}
LAYER = {"hwnd_off", "hide_base_layer_rva"}
# The last value is what a wallpaper needs there, nothing where it cannot show.
TARGETS = (
    ("osx-arm64", "macho", "arm64", SWITCH),
    ("osx-x64", "macho", "x64", set()),
    ("win-x64", "pe", "x64", SWITCH | LAYER),
    ("win-arm64", "pe", "arm64", set()),
    ("linux-x64", "elf", "x64", set()),
)


def validate(report: dict[str, Any], target: str) -> list[str]:
    return cpr.validate_report(report, target, cpr.load_expect(PINS_PATH, target))[0]


class WindowBackgroundTests(unittest.TestCase):
    def test_schema_v53_requires_it_where_a_wallpaper_can_show(self) -> None:
        for target, fmt, arch, needed in TARGETS:
            self.assertEqual(validate(make_report(fmt, arch), target), [])
            for field in SWITCH | LAYER:
                report = make_report(fmt, arch)
                report["gpui"]["Ok"]["window_background"][field] = None
                self.assertEqual(validate(report, target) != [], field in needed, f"{target} {field}=None")

    def test_schema_v52_does_without_it(self) -> None:
        report = make_report(schema=52)
        del report["gpui"]["Ok"]["window_background"]
        self.assertEqual(validate(report, "osx-arm64"), [])


if __name__ == "__main__":
    unittest.main()
