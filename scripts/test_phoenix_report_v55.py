#!/usr/bin/env python3
"""Unit tests for schema v55 field validation in scripts/check-phoenix-report.py."""

from __future__ import annotations

import copy
import unittest

from test_check_phoenix_report import (
    PINS_PATH,
    cpr,
    make_report,
)


class SchemaV55Tests(unittest.TestCase):
    def _validate(self, report: dict, target: str) -> list[str]:
        return cpr.validate_report(report, target, cpr.load_expect(PINS_PATH, target))[0]

    def test_v55_requires_valid_keep_boxes_patch(self) -> None:
        v54 = make_report("macho", "arm64", schema=54)
        del v54["gpui"]["Ok"]["ui_tap"]["keep_boxes_patch"]
        del v54["gpui"]["Ok"]["img_file_kind"]
        self.assertEqual(self._validate(v54, "osx-arm64"), [])

        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("linux-x64", "elf", "x64"),
        ):
            rep = make_report(fmt, arch, schema=55)
            self.assertEqual(self._validate(rep, target), [], f"base v55 {target}")
            for bad_patch in (
                None,
                {"rva": 0, "orig_bytes": [1], "patch_bytes": [2]},
                {"rva": 100, "orig_bytes": [1], "patch_bytes": [1]},
                {"rva": 100, "orig_bytes": [1], "patch_bytes": [1, 2]},
            ):
                bad = copy.deepcopy(rep)
                bad["gpui"]["Ok"]["ui_tap"]["keep_boxes_patch"] = bad_patch
                self.assertTrue(self._validate(bad, target), f"{target} bad={bad_patch!r}")

    def test_v55_requires_img_file_kind_except_linux_arm64(self) -> None:
        v54 = make_report("macho", "arm64", schema=54)
        v54["gpui"]["Ok"]["img_file_kind"] = None
        self.assertEqual(self._validate(v54, "osx-arm64"), [])

        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("linux-x64", "elf", "x64"),
        ):
            rep = make_report(fmt, arch, schema=55)
            for valid_kind in (0, 1, 3):
                ok = copy.deepcopy(rep)
                ok["gpui"]["Ok"]["img_file_kind"] = valid_kind
                self.assertEqual(self._validate(ok, target), [], f"{target} kind={valid_kind}")
            for bad_kind in (None, -1, True, "1"):
                bad = copy.deepcopy(rep)
                bad["gpui"]["Ok"]["img_file_kind"] = bad_kind
                self.assertTrue(self._validate(bad, target), f"{target} bad={bad_kind!r}")

        linuxa = make_report("elf", "arm64", schema=55)
        linuxa["gpui"]["Ok"]["img_file_kind"] = None
        self.assertEqual(self._validate(linuxa, "linux-arm64"), [])
        linuxa_bad = copy.deepcopy(linuxa)
        linuxa_bad["gpui"]["Ok"]["img_file_kind"] = -1
        self.assertTrue(self._validate(linuxa_bad, "linux-arm64"))

    def test_v55_requires_positive_host_state_drop_rva(self) -> None:
        v54 = make_report("macho", "arm64", schema=54)
        del v54["settings"]["Ok"]["host_state_drop_rva"]
        self.assertEqual(self._validate(v54, "osx-arm64"), [])

        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("linux-x64", "elf", "x64"),
        ):
            rep = make_report(fmt, arch, schema=55)
            for bad_rva in (None, 0, -1, True, "0x100"):
                bad = copy.deepcopy(rep)
                bad["settings"]["Ok"]["host_state_drop_rva"] = bad_rva
                self.assertTrue(self._validate(bad, target), f"{target} bad={bad_rva!r}")

    def test_v55_requires_mouse_move_and_exit_offsets(self) -> None:
        v54 = make_report("macho", "arm64", schema=54)
        del v54["gpui"]["Ok"]["ui_tap"]["mouse_move_vec_off"]
        del v54["gpui"]["Ok"]["ui_tap"]["mouse_exit_vec_off"]
        self.assertEqual(self._validate(v54, "osx-arm64"), [])

        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("linux-x64", "elf", "x64"),
        ):
            rep = make_report(fmt, arch, schema=55)
            for field in ("mouse_move_vec_off", "mouse_exit_vec_off"):
                zero_ok = copy.deepcopy(rep)
                zero_ok["gpui"]["Ok"]["ui_tap"][field] = 0
                self.assertEqual(self._validate(zero_ok, target), [], f"{target} {field}=0")

                missing = copy.deepcopy(rep)
                del missing["gpui"]["Ok"]["ui_tap"][field]
                self.assertTrue(self._validate(missing, target), f"{target} missing {field}")

                for bad_val in (None, -1, True, "0x1e0"):
                    bad = copy.deepcopy(rep)
                    bad["gpui"]["Ok"]["ui_tap"][field] = bad_val
                    self.assertTrue(self._validate(bad, target), f"{target} {field}={bad_val!r}")

    def test_v55_requires_valid_img_object_fit(self) -> None:
        v54 = make_report("macho", "arm64", schema=54)
        del v54["gpui"]["Ok"]["img_object_fit"]
        self.assertEqual(self._validate(v54, "osx-arm64"), [])

        for target, fmt, arch in (
            ("osx-arm64", "macho", "arm64"),
            ("win-x64", "pe", "x64"),
            ("linux-x64", "elf", "x64"),
            ("linux-arm64", "elf", "arm64"),
        ):
            rep = make_report(fmt, arch, schema=55)
            self.assertEqual(self._validate(rep, target), [], f"base v55 {target}")

            missing = copy.deepcopy(rep)
            del missing["gpui"]["Ok"]["img_object_fit"]
            self.assertTrue(self._validate(missing, target), f"{target} missing img_object_fit")

            for bad_fit in (
                None,
                [],
                {"handle_off": 0, "fill": 3, "contain": 0, "cover": 1},
                {"handle_off": -1, "fill": 3, "contain": 0, "cover": 1},
                {"handle_off": True, "fill": 3, "contain": 0, "cover": 1},
                {"handle_off": 134, "fill": None, "contain": 0, "cover": 1},
                {"handle_off": 134, "fill": -1, "contain": 0, "cover": 1},
                {"handle_off": 134, "fill": 3, "contain": True, "cover": 1},
                {"handle_off": 134, "fill": 3, "contain": 0, "cover": "1"},
                {"handle_off": 134, "fill": 1, "contain": 0, "cover": 1},
                {"handle_off": 134, "fill": 0, "contain": 0, "cover": 1},
            ):
                bad = copy.deepcopy(rep)
                bad["gpui"]["Ok"]["img_object_fit"] = bad_fit
                self.assertTrue(self._validate(bad, target), f"{target} bad_fit={bad_fit!r}")

    def test_v55_handles_empty_gpui_and_ui_tap_cleanly(self) -> None:
        # Strict defaults reject Err gpui and null ui_tap cleanly without crashing.
        err_gpui = make_report("pe", "arm64", schema=55)
        err_gpui["gpui"] = {"Err": "Switch::description offset not decoded"}
        errs = cpr.validate_report(err_gpui, "win-arm64", cpr.default_expect("win-arm64"))[0]
        self.assertEqual(errs, ["section gpui failed: Switch::description offset not decoded"])
        # Real win-arm64 pin allows gpui Err (baseline gap), while rejecting malformed non-Err gpui.
        self.assertEqual(self._validate(err_gpui, "win-arm64"), [])
        err_gpui["gpui"] = None
        self.assertTrue(self._validate(err_gpui, "win-arm64"))

        no_ui_tap = make_report("macho", "x64", schema=55)
        no_ui_tap["gpui"]["Ok"]["ui_tap"] = None
        errs_macx = cpr.validate_report(no_ui_tap, "osx-x64", cpr.default_expect("osx-x64"))[0]
        self.assertEqual(errs_macx, ["gpui.ui_tap is missing or not an object"])
        # Real osx-x64 pin allows null ui_tap, while still failing on unlisted regressions.
        self.assertEqual(self._validate(no_ui_tap, "osx-x64"), [])
        no_ui_tap["gpui"]["Ok"]["div_new_rva"] = None
        self.assertTrue(self._validate(no_ui_tap, "osx-x64"))

    def test_allow_missing_still_rejects_malformed_non_null_values(self) -> None:
        macx = make_report("macho", "x64", schema=55)
        macx["mana_theme"]["Ok"]["semantic_get_mut_rva"] = None
        self.assertEqual(self._validate(macx, "osx-x64"), [])
        macx["mana_theme"]["Ok"]["semantic_get_mut_rva"] = 0
        self.assertTrue(self._validate(macx, "osx-x64"))

        macx_rest = make_report("macho", "x64", schema=55)
        for name in cpr.ACTIONS_REST_INTERCEPT_FIELDS:
            macx_rest["actions"]["Ok"]["rest"][name] = None
        self.assertEqual(self._validate(macx_rest, "osx-x64"), [])
        macx_rest["actions"]["Ok"]["rest"]["box_request_future_rva"] = 0
        self.assertTrue(self._validate(macx_rest, "osx-x64"))


if __name__ == "__main__":
    unittest.main()
