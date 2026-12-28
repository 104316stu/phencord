#!/usr/bin/env python3
"""Unit tests for scripts/check-phoenix-report.py."""

from __future__ import annotations

import copy
import importlib.util
import sys
import unittest
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
if str(REPO_ROOT / "scripts") not in sys.path:
    sys.path.insert(0, str(REPO_ROOT / "scripts"))
from phoenix_report_test_helpers import (
    fill as _fill,
    make_elf_report as _make_elf_report,
    make_report as _make_report,
)

SCRIPT_PATH = REPO_ROOT / "scripts" / "check-phoenix-report.py"
PINS_PATH = REPO_ROOT / ".github" / "phoenix-pins.json"

_SPEC = importlib.util.spec_from_file_location("check_phoenix_report", SCRIPT_PATH)
assert _SPEC and _SPEC.loader
cpr = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(cpr)


def make_report(fmt: str = "macho", arch: str = "arm64", schema: int = 53) -> dict[str, Any]:
    return _make_report(cpr, fmt, arch, schema)


def make_elf_report(schema: int, wave3_fields: tuple[str, ...]) -> dict[str, Any]:
    return _make_elf_report(cpr, schema, wave3_fields)


class CheckPhoenixReportTests(unittest.TestCase):
    def _validate(self, report: dict[str, Any], target: str = "osx-arm64", expect: dict[str, Any] | None = None) -> list[str]:
        exp = expect if expect is not None else cpr.load_expect(PINS_PATH, target)
        errors, _ = cpr.validate_report(report, target, exp)
        return errors

    def test_valid_osx_and_windows_taskbar_rules(self) -> None:
        self.assertEqual(self._validate(make_report("macho", "arm64"), "osx-arm64"), [])
        self.assertEqual(self._validate(make_report("pe", "x64"), "win-x64"), [])
        self.assertEqual(self._validate(make_report("pe", "arm64"), "win-arm64"), [])
        # Default expectations (without pins file) must match win-arm64 taskbar rule too.
        self.assertEqual(self._validate(make_report("pe", "arm64"), "win-arm64", cpr.default_expect("win-arm64")), [])

        win_x64_missing_tb = make_report("pe", "x64")
        win_x64_missing_tb["plugin_hooks"]["Ok"]["taskbar_overlay_patch"] = None
        self.assertTrue(self._validate(win_x64_missing_tb, "win-x64"))

        win_arm64_missing_shell = make_report("pe", "arm64")
        win_arm64_missing_shell["plugin_hooks"]["Ok"]["shell_execute_slot_rvas"] = []
        self.assertTrue(self._validate(win_arm64_missing_shell, "win-arm64"))

    def test_catches_stale_schema_missing_fields_and_err_sections(self) -> None:
        # M9: stale schema_version
        stale = make_report(schema=35)
        self.assertTrue(self._validate(stale))
        # M10 / M12: null required fields including theme_p2.paint.paint_quad_rva
        for path in [
            ("settings", "Ok", "section_rva"),
            ("gpui", "Ok", "div_new_rva"),
            ("gpui", "Ok", "select_selected_off"),
            ("mana_theme", "Ok", "active_theme_rva"),
            ("gpui", "Ok", "theme_p2", "paint", "paint_quad_rva"),
        ]:
            bad = make_report()
            cur = bad
            for k in path[:-1]:
                cur = cur[k]
            cur[path[-1]] = None
            self.assertTrue(self._validate(bad), f"expected failure for {path}")
        # M11: Err section
        for sec in ("gpui", "settings", "access_gate"):
            bad = make_report()
            bad[sec] = {"Err": "boom"}
            self.assertTrue(self._validate(bad), f"expected failure for Err section {sec}")

    def test_schema_v40_requires_theme_p2_ui_tap_style_and_plugin_subblocks(self) -> None:
        omitted_tp2 = make_report(schema=40)
        del omitted_tp2["gpui"]["Ok"]["theme_p2"]
        self.assertTrue(self._validate(omitted_tp2))

        older_ok = make_report(schema=39)
        del older_ok["gpui"]["Ok"]["theme_p2"]
        errors, summary = cpr.validate_report(older_ok, "osx-arm64", cpr.default_expect("osx-arm64"))
        self.assertEqual(errors, [])
        self.assertIn("theme_p2=absent", summary)

        for key in ("style_alloc_size", "hover_style_off"):
            bad = make_report(schema=40)
            del bad["gpui"]["Ok"]["ui_tap"][key]
            self.assertTrue(self._validate(bad), f"expected failure omitting ui_tap.{key}")
        for key in ("display", "flex_direction", "align_self"):
            bad = make_report(schema=40)
            del bad["gpui"]["Ok"]["style"][key]
            self.assertTrue(self._validate(bad), f"expected failure omitting style.{key}")
        for key in ("presence_loop", "client", "telemetry", "composer"):
            bad = make_report(schema=40)
            del bad["plugin_hooks"]["Ok"][key]
            self.assertTrue(self._validate(bad), f"expected failure omitting plugin_hooks.{key}")
        bad_mg = make_report(schema=40)
        bad_mg["plugin_hooks"]["Ok"]["message_gates"]["jump_alert_rva"] = None
        self.assertTrue(self._validate(bad_mg))

    def test_schema_v42_requires_bool_presence_update_is_sret(self) -> None:
        v41_ok = make_report(schema=41)
        del v41_ok["plugin_hooks"]["Ok"]["presence_update_is_sret"]
        self.assertEqual(self._validate(v41_ok), [])

        for bad_val in (None, 0, 1, "false"):
            bad = make_report(schema=42)
            bad["plugin_hooks"]["Ok"]["presence_update_is_sret"] = bad_val
            self.assertTrue(self._validate(bad), f"expected failure for {bad_val!r}")

        missing = make_report(schema=42)
        del missing["plugin_hooks"]["Ok"]["presence_update_is_sret"]
        self.assertTrue(self._validate(missing))

    def test_schema_v43_requires_wave3_and_keeps_v42_compatible(self) -> None:
        v42_ok = make_report(schema=42)
        del v42_ok["plugin_hooks"]["Ok"]["wave3"]
        self.assertEqual(self._validate(v42_ok), [])

        missing = make_report(schema=43)
        del missing["plugin_hooks"]["Ok"]["wave3"]
        self.assertTrue(self._validate(missing))

        bad_type = make_report(schema=43)
        bad_type["plugin_hooks"]["Ok"]["wave3"] = []
        self.assertTrue(self._validate(bad_type))

        for field in (
            "friend_requests_sort_rva",
            "folder_toggle_rva",
            "folder_collapse_all_rva",
            "timeout_perm_gate_rva",
            "mod_view_perm_gate_rva",
        ):
            self.assertIn(field, cpr.PH_WAVE3_REQUIRED_FIELDS)

        for field in cpr.PH_WAVE3_REQUIRED_FIELDS:
            bad = make_report(schema=43)
            bad["plugin_hooks"]["Ok"]["wave3"][field] = None
            self.assertTrue(self._validate(bad), f"expected failure for wave3.{field}=None")

        bad_blocked = make_report(schema=43)
        bad_blocked["plugin_hooks"]["Ok"]["wave3"]["blocked_row_builder_rvas"] = []
        self.assertTrue(self._validate(bad_blocked))
        bad_blocked["plugin_hooks"]["Ok"]["wave3"]["blocked_row_builder_rvas"] = [0]
        self.assertTrue(self._validate(bad_blocked))

        zero_off_w3 = make_report(schema=43)
        zero_off_w3["plugin_hooks"]["Ok"]["wave3"]["tooltip_builder_off"] = 0
        self.assertEqual(self._validate(zero_off_w3), [])

        for bad_val in (0, -1, True, "0x10"):
            bad = make_report(schema=43)
            bad["plugin_hooks"]["Ok"]["wave3"]["chat_start_edit_rva"] = bad_val
            self.assertTrue(self._validate(bad), f"expected failure for optional wave3={bad_val!r}")

    def test_schema_v44_requires_wave4_and_keeps_v43_compatible(self) -> None:
        v43_ok = make_report(schema=43)
        for field in cpr.PH_WAVE4_REQUIRED_FIELDS:
            v43_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(v43_ok), [])

        for field in (
            "animate_gifs_rva",
            "animate_emojis_rva",
            "animate_stickers_rva",
            "forum_default_sort_rva",
            "forum_default_layout_rva",
            "forum_default_tag_setting_rva",
        ):
            self.assertIn(field, cpr.PH_WAVE4_REQUIRED_FIELDS)
            bad = make_report(schema=44)
            bad["plugin_hooks"]["Ok"]["wave3"][field] = None
            self.assertTrue(self._validate(bad), f"expected failure for wave4.{field}=None")
            bad_zero = make_report(schema=44)
            bad_zero["plugin_hooks"]["Ok"]["wave3"][field] = 0
            self.assertTrue(self._validate(bad_zero), f"expected failure for wave4.{field}=0")

        elf_v44 = make_elf_report(
            44,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v44, "linux-x64"), [])

    def test_schema_v45_requires_wave4b_and_keeps_v44_compatible(self) -> None:
        v44_ok = make_report(schema=44)
        for field in cpr.PH_WAVE4B_REQUIRED_FIELDS:
            v44_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(v44_ok), [])

        for field in (
            "guild_activity_badge_rva",
            "guild_muted_badge_rva",
            "emoji_sort_truncate_rva",
            "emoji_drop_slice_rva",
            "emoji_frecency_lookup_rva",
            "state_frecency_off",
            "state_favorite_emojis_off",
        ):
            self.assertIn(field, cpr.PH_WAVE4B_REQUIRED_FIELDS)
            bad = make_report(schema=45)
            bad["plugin_hooks"]["Ok"]["wave3"][field] = None
            self.assertTrue(self._validate(bad), f"expected failure for wave4b.{field}=None")
            if field.endswith("_rva"):
                bad_zero = make_report(schema=45)
                bad_zero["plugin_hooks"]["Ok"]["wave3"][field] = 0
                self.assertTrue(self._validate(bad_zero), f"expected failure for wave4b.{field}=0")
            else:
                zero_off = make_report(schema=45)
                zero_off["plugin_hooks"]["Ok"]["wave3"][field] = 0
                self.assertEqual(self._validate(zero_off), [], f"expected zero ok for {field}")

        elf_v45 = make_elf_report(
            45,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v45, "linux-x64"), [])

    def test_schema_v46_requires_gif_picker_new_and_keeps_v45_compatible(self) -> None:
        v45_ok = make_report(schema=45)
        for field in cpr.PH_WAVE4C_REQUIRED_FIELDS:
            v45_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(v45_ok), [])

        for bad_val in (None, 0, -1, True, "0x10"):
            bad_gif = make_report(schema=46)
            bad_gif["plugin_hooks"]["Ok"]["wave3"]["gif_picker_new_rva"] = bad_val
            self.assertTrue(self._validate(bad_gif), f"expected failure for gif_picker_new_rva={bad_val!r}")
        ok_gif = make_report(schema=46)
        ok_gif["plugin_hooks"]["Ok"]["wave3"]["gif_picker_new_rva"] = 0x2604FB4
        self.assertEqual(self._validate(ok_gif), [])

        elf_v46 = make_elf_report(
            46,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS
            + cpr.PH_WAVE4C_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v46, "linux-x64"), [])

    def test_schema_v47_requires_wave4d_profile_and_keeps_v46_compatible(self) -> None:
        self.assertEqual(cpr.PH_WAVE4D_REQUIRED_FIELDS, (
            "view_server_profile_menu_rva", "open_user_profile_rva",
            "open_user_profile_drop_rva", "user_panel_account_trigger_rva",
        ))
        v46_ok = make_report(schema=46)
        for field in cpr.PH_WAVE4D_REQUIRED_FIELDS:
            v46_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(v46_ok), [])

        for field in cpr.PH_WAVE4D_REQUIRED_FIELDS:
            for bad_val in (None, 0, -1, True, "0x10"):
                bad = make_report(schema=47)
                bad["plugin_hooks"]["Ok"]["wave3"][field] = bad_val
                self.assertTrue(self._validate(bad), f"expected failure for {field}={bad_val!r}")

        v46_ok["plugin_hooks"]["Ok"]["wave3"]["mention_pill_builder_rvas"] = []
        self.assertEqual(self._validate(v46_ok), [])

        elf_v47 = make_elf_report(
            47,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS
            + cpr.PH_WAVE4C_REQUIRED_FIELDS
            + cpr.PH_WAVE4D_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v47, "linux-x64"), [])
        elf_v47_bad = copy.deepcopy(elf_v47)
        elf_v47_bad["plugin_hooks"]["Ok"]["wave3"]["mention_pill_builder_rvas"] = [0]
        self.assertTrue(self._validate(elf_v47_bad, "linux-x64"))

    def test_schema_v48_requires_wave4e_and_keeps_v47_compatible(self) -> None:
        v47_ok = make_report(schema=47)
        for field in cpr.PH_WAVE4E_REQUIRED_FIELDS:
            v47_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        v47_ok["plugin_hooks"]["Ok"]["wave3"]["mention_pill_builder_rvas"] = []
        self.assertEqual(self._validate(v47_ok), [])

        for field in cpr.PH_WAVE4E_REQUIRED_FIELDS:
            for bad_val in (None, 0, -1, True, "0x10"):
                bad = make_report(schema=48)
                bad["plugin_hooks"]["Ok"]["wave3"][field] = bad_val
                self.assertTrue(self._validate(bad), f"expected failure for {field}={bad_val!r}")

        for bad_mentions in (None, [], [0], ["0x10"]):
            bad = make_report(schema=48)
            bad["plugin_hooks"]["Ok"]["wave3"]["mention_pill_builder_rvas"] = bad_mentions
            self.assertTrue(self._validate(bad), f"expected failure for mention_pill_builder_rvas={bad_mentions!r}")

        elf_v48 = make_elf_report(
            48,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS
            + cpr.PH_WAVE4C_REQUIRED_FIELDS
            + cpr.PH_WAVE4D_REQUIRED_FIELDS
            + cpr.PH_WAVE4E_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v48, "linux-x64"), [])
        elf_v48_bad = copy.deepcopy(elf_v48)
        elf_v48_bad["plugin_hooks"]["Ok"]["wave3"]["bind_user_mention_rva"] = 0
        self.assertTrue(self._validate(elf_v48_bad, "linux-x64"))

    def test_schema_v49_requires_image_zoom_and_keeps_v48_compatible(self) -> None:
        v48_ok = make_report(schema=48)
        for field in cpr.PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS:
            del v48_ok["plugin_hooks"]["Ok"]["wave3"][field]
        self.assertEqual(self._validate(v48_ok), [])

        for field in cpr.PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS:
            bad = make_report(schema=49)
            bad["plugin_hooks"]["Ok"]["wave3"][field] = None
            self.assertTrue(self._validate(bad), f"expected failure for wave3.{field}=None")

        for bad_val in (0, -1, True, "0x10"):
            bad = make_report(schema=49)
            bad["plugin_hooks"]["Ok"]["wave3"]["max_zoom_formula_rva"] = bad_val
            self.assertTrue(self._validate(bad), f"expected failure for max_zoom_formula_rva={bad_val!r}")

        elf_v49 = make_elf_report(
            49,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS
            + cpr.PH_WAVE4C_REQUIRED_FIELDS
            + cpr.PH_WAVE4D_REQUIRED_FIELDS
            + cpr.PH_WAVE4E_REQUIRED_FIELDS
            + cpr.PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS
        + cpr.PH_SCHEMA_V50_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v49, "linux-x64", cpr.default_expect("linux-x64")), [])

    def test_schema_v50_requires_view_typeid_and_gif_picker_layout_and_keeps_v49_compatible(self) -> None:
        v49_ok = make_report(schema=49)
        for field in cpr.PH_SCHEMA_V50_REQUIRED_FIELDS:
            del v49_ok["plugin_hooks"]["Ok"]["wave3"][field]
        self.assertEqual(self._validate(v49_ok), [])

        for field in cpr.PH_SCHEMA_V50_REQUIRED_FIELDS:
            bad = make_report(schema=50)
            bad["plugin_hooks"]["Ok"]["wave3"][field] = None
            self.assertTrue(self._validate(bad), f"expected failure for wave3.{field}=None")

        for bad_val in (0, -1, True, "0x10"):
            bad = make_report(schema=50)
            bad["plugin_hooks"]["Ok"]["wave3"]["chat_pane_view_typeid_rva"] = bad_val
            self.assertTrue(self._validate(bad), f"expected failure for chat_pane_view_typeid_rva={bad_val!r}")

        elf_v50 = make_elf_report(
            50,
            cpr.PH_WAVE3_REQUIRED_FIELDS
            + cpr.PH_WAVE3_OPTIONAL_FIELDS
            + cpr.PH_WAVE4_REQUIRED_FIELDS
            + cpr.PH_WAVE4B_REQUIRED_FIELDS
            + cpr.PH_WAVE4C_REQUIRED_FIELDS
            + cpr.PH_WAVE4D_REQUIRED_FIELDS
            + cpr.PH_WAVE4E_REQUIRED_FIELDS
            + cpr.PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS
            + cpr.PH_SCHEMA_V50_REQUIRED_FIELDS,
        )
        self.assertEqual(self._validate(elf_v50, "linux-x64", cpr.default_expect("linux-x64")), [])

    def test_schema_v52_requires_the_channel_list_and_keeps_v51_compatible(self) -> None:
        fields = cpr.PH_CHANNEL_LIST_V52_REQUIRED_FIELDS
        not_found = cpr.PH_CHANNEL_LIST_V52_NOT_ON_WIN_ARM64_FIELDS
        v51_ok = make_report(schema=51)
        for field in fields:
            del v51_ok["plugin_hooks"]["Ok"]["wave3"][field]
        self.assertEqual(self._validate(v51_ok), [])

        for target, fmt, arch in (("osx-arm64", "macho", "arm64"), ("osx-x64", "macho", "x64"),
                                  ("win-x64", "pe", "x64"), ("win-arm64", "pe", "arm64"),
                                  ("linux-x64", "elf", "x64")):
            self.assertEqual(self._validate(make_report(fmt, arch), target), [])
            for field in fields:
                bad = make_report(fmt, arch)
                bad["plugin_hooks"]["Ok"]["wave3"][field] = None
                may_miss = target == "win-arm64" and field in not_found
                self.assertEqual(self._validate(bad, target) == [], may_miss, f"{target} {field}=None")
                bad["plugin_hooks"]["Ok"]["wave3"][field] = 0
                self.assertTrue(self._validate(bad, target), f"{target} {field}=0")
            bad = make_report(fmt, arch)
            bad["fake_nitro"]["Ok"]["channel_perms_rva"] = None
            self.assertTrue(self._validate(bad, target), f"{target} channel_perms_rva=None")

    def test_macos_arm64_only_wave4e_and_v50_fields_are_target_gated(self) -> None:
        mac_only = sorted(
            cpr.PH_WAVE4E_MACOS_ARM64_ONLY_FIELDS | cpr.PH_SCHEMA_V50_MACOS_ARM64_ONLY_FIELDS
        )
        self.assertEqual(len(mac_only), 7)

        for field in mac_only:
            bad_mac = make_report("macho", "arm64", schema=50)
            bad_mac["plugin_hooks"]["Ok"]["wave3"][field] = None
            self.assertTrue(self._validate(bad_mac, "osx-arm64"), f"osx-arm64 must require {field}")

        win_ok = make_report("pe", "x64", schema=50)
        for field in mac_only:
            win_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(win_ok, "win-x64"), [])

        win_arm64_ok = make_report("pe", "arm64", schema=50)
        for field in mac_only:
            win_arm64_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(win_arm64_ok, "win-arm64"), [])

        # Non-null malformed values for those 7 fields still fail on win-x64.
        for field in mac_only:
            bad_win = copy.deepcopy(win_ok)
            bad_win["plugin_hooks"]["Ok"]["wave3"][field] = 0
            self.assertTrue(self._validate(bad_win, "win-x64"), f"win-x64 must reject {field}=0")

        # Shared fields stay required on win-x64.
        for shared in ("window_dispatch_action_rva", "bind_user_mention_rva", "gif_picker_struct_len"):
            bad_win = copy.deepcopy(win_ok)
            bad_win["plugin_hooks"]["Ok"]["wave3"][shared] = None
            self.assertTrue(self._validate(bad_win, "win-x64"), f"win-x64 must require {shared}")

    def test_rejects_zero_negative_bool_rvas_and_bad_code_patches(self) -> None:
        # Zero offset is allowed.
        zero_off = make_report()
        zero_off["gpui"]["Ok"]["theme_p2"]["fonts"]["style_font_family_off"] = 0
        self.assertEqual(self._validate(zero_off), [])

        for bad_val in (0, -1, True, False):
            bad = make_report()
            bad["fake_nitro"]["Ok"]["has_premium_feature_rva"] = bad_val
            self.assertTrue(self._validate(bad), f"expected failure for rva={bad_val!r}")

        bad_patches = [
            {"rva": 0, "orig_bytes": [1], "patch_bytes": [2]},
            {"rva": -5, "orig_bytes": [1], "patch_bytes": [2]},
            {"rva": 100, "orig_bytes": [1, 2], "patch_bytes": [3]},
            {"rva": 100, "orig_bytes": [1, 2], "patch_bytes": [1, 2]},
            {"rva": 100, "orig_bytes": [256], "patch_bytes": [1]},
            {"rva": 100, "orig_bytes": [-1], "patch_bytes": [1]},
            {"rva": 100, "orig_bytes": [True], "patch_bytes": [1]},
            {"rva": 100, "orig_bytes": [], "patch_bytes": []},
        ]
        for patch in bad_patches:
            bad = make_report()
            bad["plugin_hooks"]["Ok"]["typing_dots_anim_patch"] = patch
            self.assertTrue(self._validate(bad), f"expected failure for patch={patch!r}")

    def test_valid_linux_elf_and_base_va_rules(self) -> None:
        def make_elf(arch: str) -> dict[str, Any]:
            rep = make_report("elf", arch, schema=43)
            rep["base_va"] = 0
            fn = rep["fake_nitro"]["Ok"]
            for missing in ("has_premium_feature_rva", "from_str_message_rva", "channel_perms_rva"):
                fn[missing] = None
            ph = rep["plugin_hooks"]["Ok"]
            for opt in cpr.PLUGIN_HOOKS_ELF_OPTIONAL_INTS | cpr.PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
                ph[opt] = None
            ph["client"] = {k: None for k in cpr.PH_CLIENT_FIELDS}
            comp: dict[str, Any] = {k: None for k in cpr.PH_COMPOSER_FIELDS + cpr.PH_COMPOSER_SITES}
            comp["toggle_burst_takes_picker"] = False
            ph["composer"] = comp
            act: dict[str, Any] = {k: None for k in cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS}
            rest = {k: None for k in cpr.ACTIONS_REST_FIELDS}
            rest.update(_fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
            act["rest"] = rest
            act["store"] = {k: None for k in cpr.ACTIONS_STORE_FIELDS}
            act["ops"] = {k: None for k in cpr.ACTIONS_OPS_FIELDS}
            rep["actions"]["Ok"] = act
            return rep

        for target, arch in (("linux-x64", "x64"), ("linux-arm64", "arm64")):
            rep = make_elf(arch)
            errors, summary = cpr.validate_report(rep, target, cpr.load_expect(PINS_PATH, target))
            self.assertEqual(errors, [], f"{target} pins failed: {errors}")
            self.assertIn("theme_p2=ok", summary)
            self.assertIn("rest_intercept=7/7", summary)
            self.assertEqual(self._validate(rep, target, cpr.default_expect(target)), [])

        missing_ic = make_elf("x64")
        missing_ic["actions"]["Ok"]["rest"]["request_future_poll_rva"] = None
        self.assertTrue(self._validate(missing_ic, "linux-x64"))

        missing_tp2 = make_elf("x64")
        del missing_tp2["gpui"]["Ok"]["theme_p2"]
        self.assertTrue(self._validate(missing_tp2, "linux-x64"))

        for bad_base in (-1, False):
            bad_elf = make_elf("x64")
            bad_elf["base_va"] = bad_base
            self.assertTrue(self._validate(bad_elf, "linux-x64"))

        for target, fmt, arch in (("osx-arm64", "macho", "arm64"), ("win-x64", "pe", "x64")):
            zero_base = make_report(fmt, arch)
            zero_base["base_va"] = 0
            self.assertTrue(self._validate(zero_base, target))

        req_client = cpr.default_expect("linux-x64")
        req_client["require_client_hooks"] = True
        self.assertTrue(self._validate(make_elf("x64"), "linux-x64", req_client))

        req_composer = cpr.default_expect("linux-x64")
        req_composer["require_composer_hooks"] = True
        self.assertTrue(self._validate(make_elf("x64"), "linux-x64", req_composer))

        elf_opt_w3 = make_elf("x64")
        elf_opt_w3["plugin_hooks"]["Ok"]["wave3"] = {
            k: None
            for k in (
                cpr.PH_WAVE3_REQUIRED_FIELDS
                + cpr.PH_WAVE3_OPTIONAL_FIELDS
                + cpr.PH_WAVE4_REQUIRED_FIELDS
                + cpr.PH_WAVE4B_REQUIRED_FIELDS
            )
        }
        elf_opt_w3["plugin_hooks"]["Ok"]["wave3"]["blocked_row_builder_rvas"] = []
        self.assertEqual(self._validate(elf_opt_w3, "linux-x64"), [])

    def test_honors_lower_actions_total_min_without_hardcoded_75(self) -> None:
        rep = copy.deepcopy(make_report())
        for k in (
            "mark_channel_read_spawn_rva",
            "mark_channel_read_detach_rva",
            "mark_channel_read_fut_size",
            "mark_guilds_read_spawn_rva",
            "mark_guilds_read_detach_rva",
            "mark_guilds_read_fut_size",
        ):
            rep["actions"]["Ok"]["ops"][k] = None
        rep["menus"]["Ok"]["role_settings_menu_items_rva"] = None
        exp_low = cpr.default_expect("osx-arm64")
        exp_low["actions_total_min"] = 67
        # Pinned 2.0.101991 floors (actions=68, menus=19) pass when both
        # mark_channel_read_* and mark_guilds_read_* (6 fields) and
        # role_settings_menu_items_rva (1 field) are fail-closed None, while
        # still rejecting 67 raw actions or 18 menus.
        self.assertEqual(cpr.load_expect(PINS_PATH, "osx-arm64")["actions_total_min"], 68)
        self.assertEqual(cpr.load_expect(PINS_PATH, "win-x64")["actions_total_min"], 68)
        for target, exp_menus in (("osx-arm64", 19), ("win-x64", 19), ("linux-x64", 19), ("linux-arm64", 19), ("osx-x64", 17), ("win-arm64", 17)):
            self.assertEqual(cpr.load_expect(PINS_PATH, target)["menus_total_min"], exp_menus)
        self.assertEqual(self._validate(rep, "osx-arm64"), [])
        self.assertTrue(self._validate(rep, "osx-arm64", cpr.default_expect("osx-arm64")))

        rep_18_menus = copy.deepcopy(rep)
        rep_18_menus["menus"]["Ok"]["role_menu_items_rva"] = None
        self.assertTrue(self._validate(rep_18_menus, "osx-arm64"))

        win_101991 = copy.deepcopy(make_report("pe", "x64"))
        for k in (
            "mark_channel_read_spawn_rva",
            "mark_channel_read_detach_rva",
            "mark_channel_read_fut_size",
            "mark_guilds_read_spawn_rva",
            "mark_guilds_read_detach_rva",
            "mark_guilds_read_fut_size",
        ):
            win_101991["actions"]["Ok"]["ops"][k] = None
        win_101991["menus"]["Ok"]["role_settings_menu_items_rva"] = None
        self.assertEqual(self._validate(win_101991, "win-x64"), [])
        win_101991["actions"]["Ok"]["ops"]["pick_status_rva"] = None
        self.assertTrue(self._validate(win_101991, "win-x64"))

        # Exact 67/75 raw AND 67/75 eff (options_default_rva populated, not inlined) must pass.
        non_inlined = copy.deepcopy(make_report())
        non_inlined["actions"]["Ok"]["rest"]["options_default_rva"] = 7101
        for k in (
            "pick_status_rva",
            "status_label_rva",
            "mark_guilds_read_spawn_rva",
            "mark_guilds_read_detach_rva",
            "mark_guilds_read_fut_size",
            "mark_channel_read_spawn_rva",
            "mark_channel_read_detach_rva",
            "mark_channel_read_fut_size",
        ):
            non_inlined["actions"]["Ok"]["ops"][k] = None
        self.assertEqual(self._validate(non_inlined, "osx-arm64", exp_low), [])
        non_inlined["actions"]["Ok"]["ops"]["save_to_downloads_rva"] = None
        self.assertTrue(self._validate(non_inlined, "osx-arm64", exp_low))

        # Default actions_total_min=74 still requires 75 eff (rejects 74/75 non-inlined).
        non_inlined_74 = copy.deepcopy(make_report())
        non_inlined_74["actions"]["Ok"]["rest"]["options_default_rva"] = 7101
        non_inlined_74["actions"]["Ok"]["ops"]["pick_status_rva"] = None
        self.assertTrue(self._validate(non_inlined_74, "osx-arm64", cpr.default_expect("osx-arm64")))


if __name__ == "__main__":
    unittest.main()
