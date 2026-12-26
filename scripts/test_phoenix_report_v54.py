#!/usr/bin/env python3
"""Unit tests for schema v54 field validation in scripts/check-phoenix-report.py."""

from __future__ import annotations

import copy
import unittest

import phoenix_report_fields as prf
from test_check_phoenix_report import (
    PINS_PATH,
    cpr,
    make_elf_report,
    make_report,
)


class SchemaV54FieldsTests(unittest.TestCase):
    def _validate(self, report: dict, target: str) -> list[str]:
        return cpr.validate_report(report, target, cpr.load_expect(PINS_PATH, target))[0]

    def test_v54_wave3_fields_are_required_by_target_and_type_checked(self) -> None:
        fields = prf.PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS
        not_on_wina = prf.PH_SCHEMA_V54_NOT_ON_WIN_ARM64_FIELDS

        # Schema 53 stays backward compatible when v54 fields are absent.
        v53 = make_report("macho", "arm64", schema=53)
        for name in fields:
            del v53["plugin_hooks"]["Ok"]["wave3"][name]
        del v53["plugin_hooks"]["Ok"]["composer"]["sticker_picked_rva"]
        del v53["plugin_hooks"]["Ok"]["presence_loop"]["idle_threshold_off"]
        del v53["actions"]["Ok"]["ops"]["mark_guilds_read_fn_rva"]
        self.assertEqual(self._validate(v53, "osx-arm64"), [])

        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("win-arm64", "pe", "arm64"),
            ("linux-x64", "elf", "x64"),
        ):
            rep = make_report(fmt, arch, schema=54)
            self.assertEqual(self._validate(rep, target), [], f"base v54 {target}")
            for name in fields:
                bad = copy.deepcopy(rep)
                bad["plugin_hooks"]["Ok"]["wave3"][name] = None
                may_miss = target == "win-arm64" and name in not_on_wina
                self.assertEqual(self._validate(bad, target) == [], may_miss, f"{target} {name}=None")
                bad["plugin_hooks"]["Ok"]["wave3"][name] = 0 if name.endswith("_rva") else -1
                self.assertTrue(self._validate(bad, target), f"{target} bad {name}")

    def test_v54_composer_presence_and_mark_guilds_read_rules(self) -> None:
        # composer.sticker_picked_rva required across non-ELF and ELF targets.
        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("linux-x64", "elf", "x64"),
            ("linux-arm64", "elf", "arm64"),
        ):
            rep = make_elf_report(54, prf.PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS) if fmt == "elf" else make_report(fmt, arch, schema=54)
            if fmt == "elf":
                rep["arch"] = arch
                rep["plugin_hooks"]["Ok"]["composer"]["sticker_picked_rva"] = 1234
                if arch == "x64":
                    rep["fake_nitro"]["Ok"]["channel_perms_rva"] = 9013
                    for name in cpr.PH_CHANNEL_LIST_V52_REQUIRED_FIELDS + prf.PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS:
                        rep["plugin_hooks"]["Ok"]["wave3"][name] = 5901
            self.assertEqual(self._validate(rep, target), [], f"valid {target}")
            missing_sp = copy.deepcopy(rep)
            missing_sp["plugin_hooks"]["Ok"]["composer"]["sticker_picked_rva"] = None
            self.assertTrue(self._validate(missing_sp, target), f"{target} missing sticker_picked_rva")
            zero_sp = copy.deepcopy(rep)
            zero_sp["plugin_hooks"]["Ok"]["composer"]["sticker_picked_rva"] = 0
            self.assertTrue(self._validate(zero_sp, target), f"{target} zero sticker_picked_rva")

        # presence_loop.idle_threshold_off allows 0, rejects None or negative.
        rep = make_report("macho", "arm64", schema=54)
        rep["plugin_hooks"]["Ok"]["presence_loop"]["idle_threshold_off"] = 0
        self.assertEqual(self._validate(rep, "osx-arm64"), [])
        for bad_val in (None, -1, True):
            bad = copy.deepcopy(rep)
            bad["plugin_hooks"]["Ok"]["presence_loop"]["idle_threshold_off"] = bad_val
            self.assertTrue(self._validate(bad, "osx-arm64"), f"idle_threshold_off={bad_val!r}")

        # ops.mark_guilds_read_fn_rva OR legacy trio required on non-ELF v54.
        direct_only = make_report("macho", "arm64", schema=54)
        for name in prf.ACTIONS_OPS_MARK_GUILDS_LEGACY_FIELDS:
            direct_only["actions"]["Ok"]["ops"][name] = None
        direct_only["actions"]["Ok"]["ops"]["mark_guilds_read_fn_rva"] = 7399
        self.assertEqual(self._validate(direct_only, "osx-arm64"), [])

        neither = copy.deepcopy(direct_only)
        neither["actions"]["Ok"]["ops"]["mark_guilds_read_fn_rva"] = None
        self.assertTrue(self._validate(neither, "osx-arm64"))

        bad_fn = copy.deepcopy(direct_only)
        bad_fn["actions"]["Ok"]["ops"]["mark_guilds_read_fn_rva"] = 0
        self.assertTrue(self._validate(bad_fn, "osx-arm64"))


if __name__ == "__main__":
    unittest.main()
