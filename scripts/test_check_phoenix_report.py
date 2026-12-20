#!/usr/bin/env python3
"""Unit tests for scripts/check-phoenix-report.py."""

from __future__ import annotations

import copy
import importlib.util
import unittest
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
SCRIPT_PATH = REPO_ROOT / "scripts" / "check-phoenix-report.py"
PINS_PATH = REPO_ROOT / ".github" / "phoenix-pins.json"

_SPEC = importlib.util.spec_from_file_location("check_phoenix_report", SCRIPT_PATH)
assert _SPEC and _SPEC.loader
cpr = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(cpr)


def _patch(rva: int = 100) -> dict[str, Any]:
    return {"rva": rva, "orig_bytes": [1, 2, 3, 4], "patch_bytes": [5, 6, 7, 8]}


def _site(rva: int = 200, off: int = 16) -> dict[str, int]:
    return {"rva": rva, "state_offset": off}


def _fill(fields: tuple[str, ...], start: int = 100) -> dict[str, int]:
    return {name: start + idx for idx, name in enumerate(fields)}


def make_report(fmt: str = "macho", arch: str = "arm64", schema: int = 47) -> dict[str, Any]:
    gpui: dict[str, Any] = _fill(cpr.GPUI_REQUIRED_INTS, 1000)
    gpui["style"] = {"bytes": 648, "display": 631, "flex_direction": 632, "align_self": 634}
    ui_tap = _fill(cpr.UI_TAP_FIELDS, 2000)
    ui_tap["style_alloc_size"] = 640
    ui_tap["hover_style_off"] = 1176
    gpui["ui_tap"] = ui_tap
    rstyle = _fill(cpr.THEME_P2_RESOLVED_STYLE_FIELDS, 16)
    rstyle["size_bytes"] = 632
    node = _fill(cpr.THEME_P2_NODE_FIELDS, 3000)
    node["resolved_style"] = rstyle
    gpui["theme_p2"] = {
        "paint": _fill(cpr.THEME_P2_PAINT_FIELDS, 3100),
        "fonts": _fill(cpr.THEME_P2_FONT_FIELDS, 3200),
        "node": node,
    }
    settings: dict[str, Any] = _fill(cpr.SETTINGS_REQUIRED_INTS, 4000)
    settings.update(
        visibility_guards=[], is_page_visible_rva=4100, push_rva=None,
        entry_grow_one_rva=4200, sidebar_entries_rva=4300,
        overlay_vec_push_rva=None, overlay_grow_one_rva=4400,
        icons={"names": ["Settings"]},
    )
    ph: dict[str, Any] = _fill(cpr.PLUGIN_HOOKS_REQUIRED_INTS, 5000)
    ph["presence_update_is_sret"] = False
    for name in cpr.PLUGIN_HOOKS_REQUIRED_PATCHES:
        ph[name] = _patch(5100)
    ph["shell_execute_slot_rvas"] = [6000] if fmt == "pe" else []
    ph["taskbar_overlay_patch"] = _patch(6100) if (fmt == "pe" and arch == "x64") else None
    ph["tray_unread_patch"] = _patch(6200) if (fmt == "pe" and arch == "x64") else None
    ph["presence_loop"] = _fill(cpr.PH_PRESENCE_LOOP_FIELDS, 5200)
    ph["client"] = _fill(cpr.PH_CLIENT_FIELDS, 5300)
    ph["telemetry"] = {k: _site(5400 + i) for i, k in enumerate(cpr.PH_TELEMETRY_SITES)}
    comp: dict[str, Any] = _fill(cpr.PH_COMPOSER_FIELDS, 5500)
    for k in cpr.PH_COMPOSER_SITES:
        comp[k] = _site(5600)
    ph["composer"] = comp
    mg: dict[str, Any] = _fill(cpr.PH_MESSAGE_GATE_FIELDS, 5700)
    mg.update(upload_string_from_rva=None, upload_slot_req_rva=5800, upload_value_from_str_rva=5801)
    ph["message_gates"] = mg
    w3: dict[str, Any] = _fill(
        cpr.PH_WAVE3_REQUIRED_FIELDS
        + cpr.PH_WAVE4_REQUIRED_FIELDS
        + cpr.PH_WAVE4B_REQUIRED_FIELDS
        + cpr.PH_WAVE4C_REQUIRED_FIELDS
        + cpr.PH_WAVE4D_REQUIRED_FIELDS,
        5900,
    )
    w3["blocked_row_builder_rvas"] = [5950, 5951]
    for k in cpr.PH_WAVE3_OPTIONAL_FIELDS:
        w3[k] = None
    ph["wave3"] = w3
    actions: dict[str, Any] = _fill(cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS, 7000)
    rest = _fill(cpr.ACTIONS_REST_FIELDS, 7100)
    rest.update(_fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
    rest["options_default_rva"] = None
    rest["inner_attempt_poll_rva"] = None
    actions["rest"] = rest
    actions["store"] = _fill(cpr.ACTIONS_STORE_FIELDS, 7200)
    actions["ops"] = _fill(cpr.ACTIONS_OPS_FIELDS, 7300)
    menus = _fill(cpr.MENU_FIELDS, 8000)
    menus.update(menu_item_stride=544, msg_target_msg_off=128, hosted_item_stride=232)
    return {
        "schema_version": schema, "format": fmt, "arch": arch,
        "base_va": 4096, "text_size": 8192, "function_count": 1024,
        "access_gate": {"Ok": {"evaluator_rvas": [100], "matched_experiments": ["exp"]}},
        "mana_theme": {"Ok": {
            "mana_theme_ref_rvas": [110], "active_theme_rva": 111, "global_theme_rva": 112,
            "semantic_get_mut_rva": 113, "semantic_get_rva": 114,
            "mana_theme_bytes": 384, "semantic_table_bytes": 3012,
            "semantic_anchor_count": 2, "semantic_tag1_offset": 112,
        }},
        "gateway": {"Ok": {"socket_adopt_rvas": [120], "dispatch_observer_rvas": [121]}},
        "settings": {"Ok": settings}, "gpui": {"Ok": gpui},
        "fake_nitro": {"Ok": _fill(cpr.FAKE_NITRO_FIELDS, 9000)},
        "plugin_hooks": {"Ok": ph}, "actions": {"Ok": actions}, "menus": {"Ok": menus},
    }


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

        elf_v44 = make_report("elf", "x64", schema=44)
        elf_v44["base_va"] = 0
        for missing in ("has_premium_feature_rva", "from_str_message_rva", "channel_perms_rva"):
            elf_v44["fake_nitro"]["Ok"][missing] = None
        ph = elf_v44["plugin_hooks"]["Ok"]
        for opt in cpr.PLUGIN_HOOKS_ELF_OPTIONAL_INTS | cpr.PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
            ph[opt] = None
        ph["client"] = {k: None for k in cpr.PH_CLIENT_FIELDS}
        comp: dict[str, Any] = {k: None for k in cpr.PH_COMPOSER_FIELDS + cpr.PH_COMPOSER_SITES}
        comp["toggle_burst_takes_picker"] = False
        ph["composer"] = comp
        ph["wave3"] = {
            k: None
            for k in (
                cpr.PH_WAVE3_REQUIRED_FIELDS
                + cpr.PH_WAVE3_OPTIONAL_FIELDS
                + cpr.PH_WAVE4_REQUIRED_FIELDS
                + cpr.PH_WAVE4B_REQUIRED_FIELDS
            )
        }
        ph["wave3"]["blocked_row_builder_rvas"] = []
        act: dict[str, Any] = {k: None for k in cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS}
        rest = {k: None for k in cpr.ACTIONS_REST_FIELDS}
        rest.update(_fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
        act["rest"] = rest
        act["store"] = {k: None for k in cpr.ACTIONS_STORE_FIELDS}
        act["ops"] = {k: None for k in cpr.ACTIONS_OPS_FIELDS}
        elf_v44["actions"]["Ok"] = act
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

        elf_v45 = make_report("elf", "x64", schema=45)
        elf_v45["base_va"] = 0
        for missing in ("has_premium_feature_rva", "from_str_message_rva", "channel_perms_rva"):
            elf_v45["fake_nitro"]["Ok"][missing] = None
        ph = elf_v45["plugin_hooks"]["Ok"]
        for opt in cpr.PLUGIN_HOOKS_ELF_OPTIONAL_INTS | cpr.PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
            ph[opt] = None
        ph["client"] = {k: None for k in cpr.PH_CLIENT_FIELDS}
        comp: dict[str, Any] = {k: None for k in cpr.PH_COMPOSER_FIELDS + cpr.PH_COMPOSER_SITES}
        comp["toggle_burst_takes_picker"] = False
        ph["composer"] = comp
        ph["wave3"] = {
            k: None
            for k in (
                cpr.PH_WAVE3_REQUIRED_FIELDS
                + cpr.PH_WAVE3_OPTIONAL_FIELDS
                + cpr.PH_WAVE4_REQUIRED_FIELDS
                + cpr.PH_WAVE4B_REQUIRED_FIELDS
            )
        }
        ph["wave3"]["blocked_row_builder_rvas"] = []
        act: dict[str, Any] = {k: None for k in cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS}
        rest = {k: None for k in cpr.ACTIONS_REST_FIELDS}
        rest.update(_fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
        act["rest"] = rest
        act["store"] = {k: None for k in cpr.ACTIONS_STORE_FIELDS}
        act["ops"] = {k: None for k in cpr.ACTIONS_OPS_FIELDS}
        elf_v45["actions"]["Ok"] = act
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

        elf_v46 = make_report("elf", "x64", schema=46)
        elf_v46["base_va"] = 0
        for missing in ("has_premium_feature_rva", "from_str_message_rva", "channel_perms_rva"):
            elf_v46["fake_nitro"]["Ok"][missing] = None
        ph = elf_v46["plugin_hooks"]["Ok"]
        for opt in cpr.PLUGIN_HOOKS_ELF_OPTIONAL_INTS | cpr.PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
            ph[opt] = None
        ph["client"] = {k: None for k in cpr.PH_CLIENT_FIELDS}
        comp: dict[str, Any] = {k: None for k in cpr.PH_COMPOSER_FIELDS + cpr.PH_COMPOSER_SITES}
        comp["toggle_burst_takes_picker"] = False
        ph["composer"] = comp
        ph["wave3"] = {
            k: None
            for k in (
                cpr.PH_WAVE3_REQUIRED_FIELDS
                + cpr.PH_WAVE3_OPTIONAL_FIELDS
                + cpr.PH_WAVE4_REQUIRED_FIELDS
                + cpr.PH_WAVE4B_REQUIRED_FIELDS
                + cpr.PH_WAVE4C_REQUIRED_FIELDS
            )
        }
        ph["wave3"]["blocked_row_builder_rvas"] = []
        act: dict[str, Any] = {k: None for k in cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS}
        rest = {k: None for k in cpr.ACTIONS_REST_FIELDS}
        rest.update(_fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
        act["rest"] = rest
        act["store"] = {k: None for k in cpr.ACTIONS_STORE_FIELDS}
        act["ops"] = {k: None for k in cpr.ACTIONS_OPS_FIELDS}
        elf_v46["actions"]["Ok"] = act
        self.assertEqual(self._validate(elf_v46, "linux-x64"), [])

    def test_schema_v47_requires_wave4d_profile_and_keeps_v46_compatible(self) -> None:
        self.assertEqual(
            cpr.PH_WAVE4D_REQUIRED_FIELDS,
            (
                "view_server_profile_menu_rva",
                "open_user_profile_rva",
                "open_user_profile_drop_rva",
                "user_panel_account_trigger_rva",
            ),
        )
        v46_ok = make_report(schema=46)
        for field in cpr.PH_WAVE4D_REQUIRED_FIELDS:
            v46_ok["plugin_hooks"]["Ok"]["wave3"][field] = None
        self.assertEqual(self._validate(v46_ok), [])

        for field in cpr.PH_WAVE4D_REQUIRED_FIELDS:
            for bad_val in (None, 0, -1, True, "0x10"):
                bad = make_report(schema=47)
                bad["plugin_hooks"]["Ok"]["wave3"][field] = bad_val
                self.assertTrue(self._validate(bad), f"expected failure for {field}={bad_val!r}")

        elf_v47 = make_report("elf", "x64", schema=47)
        elf_v47["base_va"] = 0
        for missing in ("has_premium_feature_rva", "from_str_message_rva", "channel_perms_rva"):
            elf_v47["fake_nitro"]["Ok"][missing] = None
        ph = elf_v47["plugin_hooks"]["Ok"]
        for opt in cpr.PLUGIN_HOOKS_ELF_OPTIONAL_INTS | cpr.PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
            ph[opt] = None
        ph["client"] = {k: None for k in cpr.PH_CLIENT_FIELDS}
        comp: dict[str, Any] = {k: None for k in cpr.PH_COMPOSER_FIELDS + cpr.PH_COMPOSER_SITES}
        comp["toggle_burst_takes_picker"] = False
        ph["composer"] = comp
        ph["wave3"] = {
            k: None
            for k in (
                cpr.PH_WAVE3_REQUIRED_FIELDS
                + cpr.PH_WAVE3_OPTIONAL_FIELDS
                + cpr.PH_WAVE4_REQUIRED_FIELDS
                + cpr.PH_WAVE4B_REQUIRED_FIELDS
                + cpr.PH_WAVE4C_REQUIRED_FIELDS
                + cpr.PH_WAVE4D_REQUIRED_FIELDS
            )
        }
        ph["wave3"]["blocked_row_builder_rvas"] = []
        act: dict[str, Any] = {k: None for k in cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS}
        rest = {k: None for k in cpr.ACTIONS_REST_FIELDS}
        rest.update(_fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
        act["rest"] = rest
        act["store"] = {k: None for k in cpr.ACTIONS_STORE_FIELDS}
        act["ops"] = {k: None for k in cpr.ACTIONS_OPS_FIELDS}
        elf_v47["actions"]["Ok"] = act
        self.assertEqual(self._validate(elf_v47, "linux-x64"), [])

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
        rep["actions"]["Ok"]["ops"]["pick_status_rva"] = None
        rep["actions"]["Ok"]["ops"]["status_label_rva"] = None
        rep["actions"]["Ok"]["ops"]["mark_guilds_read_fut_size"] = None
        exp_low = cpr.default_expect("osx-arm64")
        exp_low["actions_total_min"] = 70
        self.assertEqual(self._validate(rep, "osx-arm64", exp_low), [])
        self.assertTrue(self._validate(rep, "osx-arm64"))

        # Exact 70/75 raw AND 70/75 eff (options_default_rva populated, not inlined) must pass.
        non_inlined = copy.deepcopy(make_report())
        non_inlined["actions"]["Ok"]["rest"]["options_default_rva"] = 7101
        for k in (
            "pick_status_rva",
            "status_label_rva",
            "mark_guilds_read_fut_size",
            "mark_channel_read_fut_size",
            "fetch_attachment_rva",
        ):
            non_inlined["actions"]["Ok"]["ops"][k] = None
        self.assertEqual(self._validate(non_inlined, "osx-arm64", exp_low), [])
        non_inlined["actions"]["Ok"]["ops"]["save_to_downloads_rva"] = None
        self.assertTrue(self._validate(non_inlined, "osx-arm64", exp_low))

        # Default actions_total_min=74 still requires 75 eff (rejects 74/75 non-inlined).
        non_inlined_74 = copy.deepcopy(make_report())
        non_inlined_74["actions"]["Ok"]["rest"]["options_default_rva"] = 7101
        non_inlined_74["actions"]["Ok"]["ops"]["pick_status_rva"] = None
        self.assertTrue(self._validate(non_inlined_74, "osx-arm64"))


if __name__ == "__main__":
    unittest.main()
