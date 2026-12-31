#!/usr/bin/env python3
"""Validate `phencord check --json` output against target-aware expectations."""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path
from typing import Any

_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from phoenix_report_fields import (
    ACTIONS_CORE_FIELDS,
    ACTIONS_LAYOUT_FIELDS,
    ACTIONS_OPS_FIELDS,
    ACTIONS_OPS_MARK_GUILDS_LEGACY_FIELDS,
    ACTIONS_OPS_V54_OPTIONAL_FIELDS,
    ACTIONS_REST_FIELDS,
    ACTIONS_REST_INTERCEPT_FIELDS,
    ACTIONS_STORE_FIELDS,
    FAKE_NITRO_FIELDS,
    GPUI_REQUIRED_INTS,
    MENU_FIELDS,
    MIN_SCHEMA_VERSION,
    PH_CHANNEL_LIST_V52_NOT_ON_WIN_ARM64_FIELDS,
    PH_CHANNEL_LIST_V52_REQUIRED_FIELDS,
    PH_CLIENT_FIELDS,
    PH_COMPOSER_FIELDS,
    PH_COMPOSER_SITES,
    PH_COMPOSER_V54_FIELDS,
    PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS,
    PH_MESSAGE_GATE_FIELDS,
    PH_PRESENCE_LOOP_FIELDS,
    PH_PRESENCE_LOOP_V54_FIELDS,
    PH_SCHEMA_V50_MACOS_ARM64_ONLY_FIELDS,
    PH_SCHEMA_V50_REQUIRED_FIELDS,
    PH_SCHEMA_V54_NOT_ON_WIN_ARM64_FIELDS,
    PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS,
    PH_TELEMETRY_SITES,
    PH_WAVE3_OPTIONAL_FIELDS,
    PH_WAVE3_REQUIRED_FIELDS,
    PH_WAVE4B_REQUIRED_FIELDS,
    PH_WAVE4C_REQUIRED_FIELDS,
    PH_WAVE4D_REQUIRED_FIELDS,
    PH_WAVE4E_MACOS_ARM64_ONLY_FIELDS,
    PH_WAVE4E_REQUIRED_FIELDS,
    PH_WAVE4E_UNTIL_V53_FIELDS,
    PH_WAVE4_REQUIRED_FIELDS,
    PLUGIN_HOOKS_ELF_OPTIONAL_INTS,
    PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES,
    PLUGIN_HOOKS_REQUIRED_INTS,
    PLUGIN_HOOKS_REQUIRED_PATCHES,
    SCHEMA_V40,
    SCHEMA_V41,
    SCHEMA_V42,
    SCHEMA_V43,
    SCHEMA_V44,
    SCHEMA_V45,
    SCHEMA_V46,
    SCHEMA_V47,
    SCHEMA_V48,
    SCHEMA_V49,
    SCHEMA_V50,
    SCHEMA_V52,
    SCHEMA_V53,
    SCHEMA_V54,
    SCHEMA_V55,
    SCHEMA_V56,
    SECTIONS,
    SETTINGS_REQUIRED_INTS,
    SIDEBAR_COLLAPSE_V56_FIELDS,
    THEME_P2_FONT_FIELDS,
    THEME_P2_NODE_FIELDS,
    THEME_P2_PAINT_FIELDS,
    THEME_P2_RESOLVED_STYLE_FIELDS,
    UI_TAP_FIELDS,
    WINDOW_BACKGROUND_V53_FIELDS,
)

from phoenix_report_helpers import (
    allow_missing_set,
    default_expect,
    field_ok,
    is_code_patch,
    is_int,
    is_nonempty_pos_int_list,
    is_nonneg_int,
    is_pos_int,
    load_expect,
    require_fields,
    require_poll_site,
    require_subdict_fields,
)


def validate_theme_p2(
    gpui: dict[str, Any],
    is_v40: bool,
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> str:
    if "theme_p2" not in gpui:
        if is_v40:
            errors.append(f"gpui.theme_p2 is required for schema_version >= {SCHEMA_V40}")
            return "missing"
        return "absent"
    tp2 = gpui["theme_p2"]
    if not isinstance(tp2, dict):
        errors.append("gpui.theme_p2 is present but null or not an object")
        return "invalid"
    before = len(errors)
    require_subdict_fields(tp2, "paint", THEME_P2_PAINT_FIELDS, "gpui.theme_p2", errors, allow_missing)
    require_subdict_fields(tp2, "fonts", THEME_P2_FONT_FIELDS, "gpui.theme_p2", errors, allow_missing)
    node = require_subdict_fields(tp2, "node", THEME_P2_NODE_FIELDS, "gpui.theme_p2", errors, allow_missing)
    if node is not None:
        rstyle = require_subdict_fields(
            node, "resolved_style", THEME_P2_RESOLVED_STYLE_FIELDS, "gpui.theme_p2.node", errors, allow_missing
        )
        if rstyle is not None and not is_pos_int(rstyle.get("size_bytes")):
            errors.append("gpui.theme_p2.node.resolved_style.size_bytes must be > 0")
    return "ok" if len(errors) == before else "invalid"


def validate_core_sections(
    ok_sections: dict[str, dict[str, Any]],
    is_v40: bool,
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> str:
    if "access_gate" in ok_sections:
        ag = ok_sections["access_gate"]
        if not is_nonempty_pos_int_list(ag.get("evaluator_rvas")):
            errors.append("access_gate.evaluator_rvas is empty or invalid")
        exps = ag.get("matched_experiments")
        if not isinstance(exps, list) or not exps or not all(isinstance(x, str) for x in exps):
            errors.append("access_gate.matched_experiments is empty or invalid")

    if "mana_theme" in ok_sections:
        mt = ok_sections["mana_theme"]
        if not is_nonempty_pos_int_list(mt.get("mana_theme_ref_rvas")):
            errors.append("mana_theme.mana_theme_ref_rvas is empty or invalid")
        require_fields(
            mt, ("active_theme_rva", "global_theme_rva", "semantic_get_mut_rva", "semantic_get_rva"),
            "mana_theme", errors, allow_missing,
        )
        for key in ("mana_theme_bytes", "semantic_table_bytes", "semantic_anchor_count", "semantic_tag1_offset"):
            if not is_pos_int(mt.get(key)):
                errors.append(f"mana_theme.{key} must be a positive integer")

    if "gateway" in ok_sections:
        gw = ok_sections["gateway"]
        if not is_nonempty_pos_int_list(gw.get("socket_adopt_rvas")):
            errors.append("gateway.socket_adopt_rvas is empty or invalid")
        if not is_nonempty_pos_int_list(gw.get("dispatch_observer_rvas")):
            errors.append("gateway.dispatch_observer_rvas is empty or invalid")

    if "settings" in ok_sections:
        st = ok_sections["settings"]
        require_fields(st, SETTINGS_REQUIRED_INTS, "settings", errors, allow_missing)
        has_guards = isinstance(st.get("visibility_guards"), list) and len(st["visibility_guards"]) > 0
        if not has_guards and not is_pos_int(st.get("is_page_visible_rva")):
            if not ("settings.visibility_guards" in allow_missing and st.get("is_page_visible_rva") is None):
                errors.append("settings requires visibility_guards or positive is_page_visible_rva")
        if not is_pos_int(st.get("push_rva")) and not (is_pos_int(st.get("entry_grow_one_rva")) and is_pos_int(st.get("sidebar_entries_rva"))):
            if not (
                "settings.push_rva" in allow_missing
                and st.get("push_rva") is None
                and st.get("sidebar_entries_rva") is None
            ):
                errors.append("settings requires push_rva or (entry_grow_one_rva and sidebar_entries_rva)")
        if not is_pos_int(st.get("overlay_vec_push_rva")) and not is_pos_int(st.get("overlay_grow_one_rva")):
            errors.append("settings requires overlay_vec_push_rva or overlay_grow_one_rva")
        icons = st.get("icons")
        if not isinstance(icons, dict) or not isinstance(icons.get("names"), list) or not icons["names"]:
            errors.append("settings.icons.names is empty or missing")

    if "gpui" in ok_sections:
        gpui = ok_sections["gpui"]
        require_fields(gpui, GPUI_REQUIRED_INTS, "gpui", errors, allow_missing)
        style = gpui.get("style")
        if not isinstance(style, dict) or not is_pos_int(style.get("bytes")):
            errors.append("gpui.style is missing or has invalid bytes")
        elif is_v40:
            require_fields(style, ("display", "flex_direction", "align_self"), "gpui.style", errors, allow_missing)
        ui_tap = require_subdict_fields(gpui, "ui_tap", UI_TAP_FIELDS, "gpui", errors, allow_missing)
        if ui_tap is not None and is_v40:
            if not is_pos_int(ui_tap.get("style_alloc_size")):
                errors.append("gpui.ui_tap.style_alloc_size must be a positive integer")
            if not is_nonneg_int(ui_tap.get("hover_style_off")):
                errors.append("gpui.ui_tap.hover_style_off must be a non-negative integer")
        return validate_theme_p2(gpui, is_v40, errors, allow_missing)
    return "absent"


def validate_wave3(
    ph: dict[str, Any],
    expect: dict[str, Any],
    schema_int: int,
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> None:
    is_elf = expect["format"] == "elf"
    is_osx_arm64 = expect["format"] == "macho" and expect["arch"] == "arm64"
    is_win_arm64 = expect["format"] == "pe" and expect["arch"] == "arm64"
    is_linux_arm64 = is_elf and expect["arch"] == "arm64"
    w3 = ph.get("wave3")
    if w3 is None:
        if schema_int >= SCHEMA_V43:
            errors.append("plugin_hooks.wave3 is missing or not an object for schema_version >= 43")
        return
    if not isinstance(w3, dict):
        errors.append("plugin_hooks.wave3 must be an object")
        return
    if schema_int >= SCHEMA_V43 and not is_elf:
        require_fields(w3, PH_WAVE3_REQUIRED_FIELDS, "plugin_hooks.wave3", errors, allow_missing)
        if not is_nonempty_pos_int_list(w3.get("blocked_row_builder_rvas")):
            errors.append("plugin_hooks.wave3.blocked_row_builder_rvas must be a non-empty list of positive integers")
    if schema_int >= SCHEMA_V44 and not is_elf:
        require_fields(w3, PH_WAVE4_REQUIRED_FIELDS, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V45 and not is_elf:
        require_fields(w3, PH_WAVE4B_REQUIRED_FIELDS, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V46 and not is_elf:
        require_fields(w3, PH_WAVE4C_REQUIRED_FIELDS, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V47 and not is_elf:
        require_fields(w3, PH_WAVE4D_REQUIRED_FIELDS, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V48 and not is_elf:
        req_4e = tuple(
            n for n in PH_WAVE4E_REQUIRED_FIELDS
            if (is_osx_arm64 or n not in PH_WAVE4E_MACOS_ARM64_ONLY_FIELDS)
            and (schema_int < SCHEMA_V54 or n not in PH_WAVE4E_UNTIL_V53_FIELDS)
        )
        require_fields(w3, req_4e, "plugin_hooks.wave3", errors, allow_missing)
        if schema_int < SCHEMA_V54 and not is_nonempty_pos_int_list(w3.get("mention_pill_builder_rvas")):
            errors.append("plugin_hooks.wave3.mention_pill_builder_rvas must be a non-empty list of positive integers")
    if schema_int >= SCHEMA_V49 and not is_elf:
        require_fields(w3, PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V50 and not is_elf:
        req_50 = tuple(
            n for n in PH_SCHEMA_V50_REQUIRED_FIELDS
            if is_osx_arm64 or n not in PH_SCHEMA_V50_MACOS_ARM64_ONLY_FIELDS
        )
        require_fields(w3, req_50, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V52 and not is_linux_arm64:
        req_52 = tuple(
            n for n in PH_CHANNEL_LIST_V52_REQUIRED_FIELDS
            if not is_win_arm64 or n not in PH_CHANNEL_LIST_V52_NOT_ON_WIN_ARM64_FIELDS
        )
        require_fields(w3, req_52, "plugin_hooks.wave3", errors, allow_missing)
    if schema_int >= SCHEMA_V54 and not is_linux_arm64:
        req_54 = tuple(
            n for n in PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS
            if not is_win_arm64 or n not in PH_SCHEMA_V54_NOT_ON_WIN_ARM64_FIELDS
        )
        require_fields(w3, req_54, "plugin_hooks.wave3", errors, allow_missing)
    for name in (
        PH_WAVE3_REQUIRED_FIELDS
        + PH_WAVE3_OPTIONAL_FIELDS
        + PH_WAVE4_REQUIRED_FIELDS
        + PH_WAVE4B_REQUIRED_FIELDS
        + PH_WAVE4C_REQUIRED_FIELDS
        + PH_WAVE4D_REQUIRED_FIELDS
        + PH_WAVE4E_REQUIRED_FIELDS
        + PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS
        + PH_SCHEMA_V50_REQUIRED_FIELDS
        + PH_CHANNEL_LIST_V52_REQUIRED_FIELDS
        + PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS
    ):
        val = w3.get(name)
        if val is not None and not field_ok(name, val):
            kind = "positive integer" if name.endswith("_rva") else "non-negative integer"
            errors.append(f"plugin_hooks.wave3.{name} must be null or a {kind}")
    for list_name in ("blocked_row_builder_rvas", "mention_pill_builder_rvas"):
        list_val = w3.get(list_name)
        if list_val is not None and (not isinstance(list_val, list) or not all(is_pos_int(x) for x in list_val)):
            errors.append(f"plugin_hooks.wave3.{list_name} must be a list of positive integers")


def validate_plugin_hooks(
    ph: dict[str, Any],
    expect: dict[str, Any],
    schema_int: int,
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> None:
    is_elf = expect["format"] == "elf"
    is_v40 = schema_int >= SCHEMA_V40
    is_v42 = schema_int >= SCHEMA_V42
    req_ints = tuple(
        n for n in PLUGIN_HOOKS_REQUIRED_INTS
        if not (is_elf and n in PLUGIN_HOOKS_ELF_OPTIONAL_INTS)
    )
    require_fields(ph, req_ints, "plugin_hooks", errors, allow_missing)
    if is_v42 and not isinstance(ph.get("presence_update_is_sret"), bool):
        errors.append("plugin_hooks.presence_update_is_sret must be a boolean for schema_version >= 42")
    for name in PLUGIN_HOOKS_REQUIRED_PATCHES:
        if is_elf and name in PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
            continue
        if ph.get(name) is None and f"plugin_hooks.{name}" in allow_missing:
            continue
        if not is_code_patch(ph.get(name)):
            errors.append(f"plugin_hooks.{name} is missing or malformed")
    mg = ph.get("message_gates")
    if not isinstance(mg, dict):
        errors.append("plugin_hooks.message_gates is missing or not an object")
    else:
        upload_keys = ("upload_string_from_rva", "upload_slot_req_rva", "upload_value_from_str_rva")
        has_upload = is_pos_int(mg.get("upload_string_from_rva")) or (
            is_pos_int(mg.get("upload_slot_req_rva")) and is_pos_int(mg.get("upload_value_from_str_rva"))
        )
        if not has_upload:
            all_none = all(mg.get(k) is None for k in upload_keys)
            if not (all_none and "plugin_hooks.message_gates.upload_slot" in allow_missing):
                errors.append("plugin_hooks.message_gates requires upload_string_from_rva or (upload_slot_req_rva and upload_value_from_str_rva)")
        if is_v40:
            require_fields(mg, PH_MESSAGE_GATE_FIELDS, "plugin_hooks.message_gates", errors, allow_missing)
    if is_v40 or "presence_loop" in ph:
        pl_fields = PH_PRESENCE_LOOP_FIELDS + (PH_PRESENCE_LOOP_V54_FIELDS if schema_int >= SCHEMA_V54 else ())
        pl = require_subdict_fields(ph, "presence_loop", pl_fields, "plugin_hooks", errors, allow_missing)
        if pl is not None and schema_int < SCHEMA_V54:
            for name in PH_PRESENCE_LOOP_V54_FIELDS:
                if pl.get(name) is not None and not field_ok(name, pl.get(name)):
                    errors.append(f"plugin_hooks.presence_loop.{name} must be null or a non-negative integer")
    if expect.get("require_client_hooks", expect["format"] != "elf") and (is_v40 or "client" in ph):
        require_subdict_fields(ph, "client", PH_CLIENT_FIELDS, "plugin_hooks", errors, allow_missing)
    if is_v40 or "telemetry" in ph:
        tel = ph.get("telemetry")
        if not isinstance(tel, dict):
            errors.append("plugin_hooks.telemetry is missing or not an object")
        else:
            for site in PH_TELEMETRY_SITES:
                require_poll_site(tel, site, "plugin_hooks.telemetry", errors)
    if expect.get("require_composer_hooks", expect["format"] != "elf") and (is_v40 or "composer" in ph):
        comp = require_subdict_fields(ph, "composer", PH_COMPOSER_FIELDS, "plugin_hooks", errors, allow_missing)
        if comp is not None:
            for site in PH_COMPOSER_SITES:
                require_poll_site(comp, site, "plugin_hooks.composer", errors)
    comp_obj = ph.get("composer")
    if schema_int >= SCHEMA_V54:
        require_subdict_fields(ph, "composer", PH_COMPOSER_V54_FIELDS, "plugin_hooks", errors, allow_missing)
    elif isinstance(comp_obj, dict):
        for name in PH_COMPOSER_V54_FIELDS:
            if comp_obj.get(name) is not None and not field_ok(name, comp_obj.get(name)):
                errors.append(f"plugin_hooks.composer.{name} must be null or a positive integer")
    if expect["require_shell_execute"] and not is_nonempty_pos_int_list(ph.get("shell_execute_slot_rvas")):
        errors.append("plugin_hooks.shell_execute_slot_rvas must be non-empty on this target")
    if expect["require_taskbar_patches"]:
        for name in ("taskbar_overlay_patch", "tray_unread_patch"):
            if not is_code_patch(ph.get(name)):
                errors.append(f"plugin_hooks.{name} is required on this target")
    validate_wave3(ph, expect, schema_int, errors, allow_missing)


def validate_sidebar_collapse(
    report: dict[str, Any],
    expect: dict[str, Any],
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> None:
    sc = report.get("sidebar_collapse")
    is_elf = expect["format"] == "elf"
    if isinstance(sc, dict) and isinstance(sc.get("Ok"), dict):
        ok = sc["Ok"]
        require_fields(ok, SIDEBAR_COLLAPSE_V56_FIELDS, "sidebar_collapse", errors, allow_missing)
        border = ok.get("border")
        if (
            isinstance(border, bool)
            or not isinstance(border, (int, float))
            or not math.isfinite(border)
            or border <= 0
        ):
            errors.append(f"sidebar_collapse.border must be a positive finite number, got {border!r}")
    elif is_elf:
        if not (isinstance(sc, dict) and isinstance(sc.get("Err"), str) and sc["Err"]):
            errors.append(f"sidebar_collapse must be Ok or Err(str) on elf, got {sc!r}")
    elif "sidebar_collapse" in allow_missing and isinstance(sc, dict) and isinstance(sc.get("Err"), str):
        return
    else:
        errors.append(
            f"section sidebar_collapse failed: {sc.get('Err') if isinstance(sc, dict) else repr(sc)}"
        )


def validate_report(
    report: dict[str, Any], target: str, expect: dict[str, Any], exact_schema_version: int | None = None
) -> tuple[list[str], str]:
    errors: list[str] = []
    if not isinstance(report, dict):
        return (["report root must be a JSON object"], "")
    schema_ver = report.get("schema_version")
    if exact_schema_version is not None:
        if not is_int(schema_ver) or schema_ver != exact_schema_version:
            errors.append(f"schema_version mismatch: expected {exact_schema_version}, got {schema_ver!r}")
    elif not is_int(schema_ver) or schema_ver < MIN_SCHEMA_VERSION:
        errors.append(f"schema_version must be an integer >= {MIN_SCHEMA_VERSION}, got {schema_ver!r}")
    schema_int = schema_ver if is_int(schema_ver) else -1
    is_v40 = schema_int >= SCHEMA_V40
    is_v41 = schema_int >= SCHEMA_V41
    if report.get("format") != expect["format"]:
        errors.append(f"format mismatch: expected {expect['format']!r}, got {report.get('format')!r}")
    if report.get("arch") != expect["arch"]:
        errors.append(f"arch mismatch: expected {expect['arch']!r}, got {report.get('arch')!r}")
    base_va_ok = is_nonneg_int if expect["format"] == "elf" else is_pos_int
    if not base_va_ok(report.get("base_va")):
        kind = "non-negative" if expect["format"] == "elf" else "positive"
        errors.append(f"base_va must be a {kind} integer, got {report.get('base_va')!r}")
    for key in ("text_size", "function_count"):
        if not is_pos_int(report.get(key)):
            errors.append(f"{key} must be a positive integer, got {report.get(key)!r}")
    allow_missing = allow_missing_set(expect)
    ok_sections: dict[str, dict[str, Any]] = {}
    for sec in SECTIONS:
        val = report.get(sec)
        if isinstance(val, dict) and isinstance(val.get("Ok"), dict):
            ok_sections[sec] = val["Ok"]
        elif sec in allow_missing and isinstance(val, dict) and isinstance(val.get("Err"), str):
            continue
        else:
            errors.append(f"section {sec} failed: {val.get('Err') if isinstance(val, dict) else repr(val)}")
    theme_p2_state = validate_core_sections(ok_sections, is_v40, errors, allow_missing)
    window_fields = WINDOW_BACKGROUND_V53_FIELDS.get((expect["format"], expect["arch"]))
    if schema_int >= SCHEMA_V53 and "gpui" in ok_sections and window_fields:
        require_subdict_fields(ok_sections["gpui"], "window_background", window_fields, "gpui", errors)
    if schema_int >= SCHEMA_V55 and "gpui" in ok_sections:
        ui_tap = ok_sections["gpui"].get("ui_tap")
        if isinstance(ui_tap, dict):
            if not is_code_patch(ui_tap.get("keep_boxes_patch")):
                errors.append("gpui.ui_tap.keep_boxes_patch must be a valid CodePatch")
            require_fields(ui_tap, ("mouse_move_vec_off", "mouse_exit_vec_off"), "gpui.ui_tap", errors)
        is_linux_arm64 = expect["format"] == "elf" and expect["arch"] == "arm64"
        kind = ok_sections["gpui"].get("img_file_kind")
        if is_linux_arm64:
            if kind is not None and not is_nonneg_int(kind):
                errors.append(f"gpui.img_file_kind must be null or a non-negative integer, got {kind!r}")
        elif not is_nonneg_int(kind):
            errors.append(f"gpui.img_file_kind must be a non-negative integer, got {kind!r}")
        fit = ok_sections["gpui"].get("img_object_fit")
        if not isinstance(fit, dict):
            errors.append("gpui.img_object_fit is missing or not an object")
        else:
            if not is_pos_int(fit.get("handle_off")):
                errors.append("gpui.img_object_fit.handle_off must be a positive integer")
            require_fields(fit, ("fill", "contain", "cover"), "gpui.img_object_fit", errors)
            vals = (fit.get("fill"), fit.get("contain"), fit.get("cover"))
            if all(is_nonneg_int(v) for v in vals) and len(set(vals)) != 3:
                errors.append("gpui.img_object_fit fill/contain/cover must be distinct")
    if schema_int >= SCHEMA_V55 and "settings" in ok_sections:
        if not is_pos_int(ok_sections["settings"].get("host_state_drop_rva")):
            errors.append("settings.host_state_drop_rva is missing or not a positive integer")
    if schema_int >= SCHEMA_V56:
        validate_sidebar_collapse(report, expect, errors, allow_missing)
    fn_count = 0
    if "fake_nitro" in ok_sections:
        fn = ok_sections["fake_nitro"]
        missing_fn = [n for n in FAKE_NITRO_FIELDS if not field_ok(n, fn.get(n))]
        fn_count = len(FAKE_NITRO_FIELDS) - len(missing_fn)
        if fn_count < int(expect["fake_nitro_min"]):
            errors.append(f"fake_nitro resolved {fn_count}/17 (min {expect['fake_nitro_min']}); missing={missing_fn}")
        # The hooks of the channel list are not attached without it.
        is_linux_arm64 = expect["format"] == "elf" and expect["arch"] == "arm64"
        if schema_int >= SCHEMA_V52 and not is_linux_arm64 and "channel_perms_rva" in missing_fn:
            errors.append("fake_nitro.channel_perms_rva must be a positive integer")
    if "plugin_hooks" in ok_sections:
        validate_plugin_hooks(ok_sections["plugin_hooks"], expect, schema_int, errors, allow_missing)
    act_core = act_raw = act_eff = rest_ic_ok = 0
    if "actions" in ok_sections:
        act = ok_sections["actions"]
        rest = act.get("rest") if isinstance(act.get("rest"), dict) else {}
        store = act.get("store") if isinstance(act.get("store"), dict) else {}
        ops = act.get("ops") if isinstance(act.get("ops"), dict) else {}
        if is_v41:
            missing_ic = [n for n in ACTIONS_REST_INTERCEPT_FIELDS if not field_ok(n, rest.get(n))]
            rest_ic_ok = len(ACTIONS_REST_INTERCEPT_FIELDS) - len(missing_ic)
            if expect.get("require_rest_intercept", True):
                for n in missing_ic:
                    kind = "positive integer" if n.endswith("_rva") else "non-negative integer"
                    errors.append(f"actions.rest.{n} is missing or not a {kind}")
            else:
                for n in ACTIONS_REST_INTERCEPT_FIELDS:
                    if rest.get(n) is not None and not field_ok(n, rest.get(n)):
                        kind = "positive integer" if n.endswith("_rva") else "non-negative integer"
                        errors.append(f"actions.rest.{n} must be null or a {kind}")
        missing_core = [n for n in ACTIONS_CORE_FIELDS if not field_ok(n, act.get(n))]
        all_missing = (
            missing_core
            + [n for n in ACTIONS_LAYOUT_FIELDS if not field_ok(n, act.get(n))]
            + [f"rest.{n}" for n in ACTIONS_REST_FIELDS if not field_ok(n, rest.get(n))]
            + [f"store.{n}" for n in ACTIONS_STORE_FIELDS if not field_ok(n, store.get(n))]
            + [f"ops.{n}" for n in ACTIONS_OPS_FIELDS if not field_ok(n, ops.get(n))]
        )
        inlined_opts_ok = (
            not is_pos_int(rest.get("options_default_rva"))
            and is_pos_int(rest.get("request_rva"))
            and is_pos_int(rest.get("options_drop_rva"))
        )
        act_core = len(ACTIONS_CORE_FIELDS) - len(missing_core)
        act_raw = 75 - len(all_missing)
        act_eff = act_raw + (1 if inlined_opts_ok else 0)
        if act_core < int(expect["actions_core_min"]):
            errors.append(f"actions core resolved {act_core}/25 (min {expect['actions_core_min']}); missing={missing_core}")
        req_total = int(expect["actions_total_min"])
        default_req_eff = 75 if req_total == 74 else req_total
        req_eff = int(expect.get("actions_eff_min", default_req_eff))
        if act_raw < req_total or act_eff < req_eff:
            errors.append(f"actions total resolved {act_raw}/75 raw ({act_eff}/75 eff, min {req_total}/{req_eff}); missing={all_missing}")
        for name in ACTIONS_OPS_V54_OPTIONAL_FIELDS:
            if ops.get(name) is not None and not field_ok(name, ops.get(name)):
                errors.append(f"actions.ops.{name} must be null or a positive integer")
        if schema_int >= SCHEMA_V54 and expect["format"] != "elf":
            has_legacy_mg = all(field_ok(n, ops.get(n)) for n in ACTIONS_OPS_MARK_GUILDS_LEGACY_FIELDS)
            if not has_legacy_mg and not is_pos_int(ops.get("mark_guilds_read_fn_rva")):
                errors.append("actions.ops requires mark_guilds_read_fn_rva or legacy mark_guilds_read_{spawn,detach,fut_size}")
    menu_count = 0
    if "menus" in ok_sections:
        menus = ok_sections["menus"]
        missing_menus = [n for n in MENU_FIELDS if not field_ok(n, menus.get(n))]
        menu_count = len(MENU_FIELDS) - len(missing_menus)
        if menu_count < int(expect["menus_total_min"]):
            errors.append(f"menus resolved {menu_count}/20 (min {expect['menus_total_min']}); missing={missing_menus}")
        for key in ("menu_item_stride", "msg_target_msg_off", "hosted_item_stride"):
            if menus.get(key) is None and f"menus.{key}" in allow_missing:
                continue
            if not is_pos_int(menus.get(key)):
                errors.append(f"menus.{key} must be a positive integer")
    summary = (
        f"PASS {target}: schema={schema_ver}, {report.get('format')}/{report.get('arch')}, "
        f"fake_nitro={fn_count}/17, actions={act_core}/25 core {act_raw}/75 raw ({act_eff}/75 eff), "
        f"rest_intercept={rest_ic_ok}/{len(ACTIONS_REST_INTERCEPT_FIELDS)}, "
        f"menus={menu_count}/20, theme_p2={theme_p2_state}"
    )
    return (errors, summary)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate phencord check --json output.")
    parser.add_argument("--target", required=True, help="Target id, e.g. osx-arm64, win-x64, linux-x64")
    parser.add_argument("--pins", type=Path, default=None, help="Path to .github/phoenix-pins.json")
    parser.add_argument("--report", type=Path, default=None, help="Path to phencord check JSON report")
    parser.add_argument("--schema-version", type=int, default=None, help="Require an exact schema_version integer")
    parser.add_argument("report_pos", nargs="?", type=Path, help="Positional path to phencord check JSON report")
    args = parser.parse_args(argv)
    if (args.report is None) == (args.report_pos is None):
        parser.error("provide exactly one report path via --report or positional argument")
    report_path: Path = args.report if args.report is not None else args.report_pos
    pins_path = args.pins
    if pins_path is None:
        candidate = Path(__file__).resolve().parent.parent / ".github" / "phoenix-pins.json"
        if candidate.is_file():
            pins_path = candidate
    try:
        expect = load_expect(pins_path, args.target)
        report = json.loads(report_path.read_text(encoding="utf-8"))
    except (OSError, ValueError, json.JSONDecodeError) as exc:
        print(f"FAIL {args.target}: {exc}", file=sys.stderr)
        return 1
    errors, summary = validate_report(report, args.target, expect, args.schema_version)
    if errors:
        print(f"FAIL {args.target}: {len(errors)} violation(s)", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1
    print(summary)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
