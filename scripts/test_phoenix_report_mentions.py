#!/usr/bin/env python3
"""Unit tests for the places of mentions in scripts/check-phoenix-report.py."""

from __future__ import annotations

import unittest

from test_check_phoenix_report import (
    PINS_PATH,
    cpr,
    make_report,
)


class MentionPlacesTests(unittest.TestCase):
    def test_only_reports_before_schema_v54_have_them(self) -> None:
        expect = cpr.load_expect(PINS_PATH, "osx-arm64")
        for name in (*cpr.PH_WAVE4E_UNTIL_V53_FIELDS, "mention_pill_builder_rvas"):
            for schema, fine in ((53, False), (54, True)):
                report = make_report(schema=schema)
                del report["plugin_hooks"]["Ok"]["wave3"][name]
                errors = cpr.validate_report(report, "osx-arm64", expect)[0]
                self.assertEqual(errors == [], fine, f"schema {schema} without {name}")


if __name__ == "__main__":
    unittest.main()
