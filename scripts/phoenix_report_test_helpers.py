"""Shared synthetic report builders for scripts/test_check_phoenix_report.py."""

from __future__ import annotations

from typing import Any

import phoenix_report_fields as prf


def patch(rva: int = 100) -> dict[str, Any]:
    return {"rva": rva, "orig_bytes": [1, 2, 3, 4], "patch_bytes": [5, 6, 7, 8]}


def site(rva: int = 200, off: int = 16) -> dict[str, int]:
    return {"rva": rva, "state_offset": off}


def fill(fields: tuple[str, ...], start: int = 100) -> dict[str, int]:
    return {name: start + idx for idx, name in enumerate(fields)}


def make_report(cpr: Any, fmt: str = "macho", arch: str = "arm64", schema: int = 53) -> dict[str, Any]:
    gpui: dict[str, Any] = fill(cpr.GPUI_REQUIRED_INTS, 1000)
    gpui["style"] = {"bytes": 648, "display": 631, "flex_direction": 632, "align_self": 634}
    ui_tap = fill(cpr.UI_TAP_FIELDS, 2000)
    ui_tap["mouse_move_vec_off"] = 2014
    ui_tap["mouse_exit_vec_off"] = 2015
    ui_tap["style_alloc_size"] = 640
    ui_tap["hover_style_off"] = 1176
    ui_tap["keep_boxes_patch"] = patch(2050)
    gpui["ui_tap"] = ui_tap
    gpui["img_file_kind"] = 1
    gpui["img_object_fit"] = {"handle_off": 134, "fill": 3, "contain": 0, "cover": 1}
    rstyle = fill(cpr.THEME_P2_RESOLVED_STYLE_FIELDS, 16)
    rstyle["size_bytes"] = 632
    node = fill(cpr.THEME_P2_NODE_FIELDS, 3000)
    node["resolved_style"] = rstyle
    gpui["theme_p2"] = {
        "paint": fill(cpr.THEME_P2_PAINT_FIELDS, 3100),
        "fonts": fill(cpr.THEME_P2_FONT_FIELDS, 3200),
        "node": node,
    }
    gpui["window_background"] = fill(cpr.WINDOW_BACKGROUND_V53_FIELDS["pe", "x64"], 3300)
    settings: dict[str, Any] = fill(cpr.SETTINGS_REQUIRED_INTS, 4000)
    settings.update(
        visibility_guards=[], is_page_visible_rva=4100, push_rva=None,
        entry_grow_one_rva=4200, sidebar_entries_rva=4300,
        host_state_drop_rva=4350,
        overlay_vec_push_rva=None, overlay_grow_one_rva=4400,
        icons={"names": ["Settings"]},
    )
    ph: dict[str, Any] = fill(cpr.PLUGIN_HOOKS_REQUIRED_INTS, 5000)
    ph["presence_update_is_sret"] = False
    for name in cpr.PLUGIN_HOOKS_REQUIRED_PATCHES:
        ph[name] = patch(5100)
    ph["shell_execute_slot_rvas"] = [6000] if fmt == "pe" else []
    ph["taskbar_overlay_patch"] = patch(6100) if (fmt == "pe" and arch == "x64") else None
    ph["tray_unread_patch"] = patch(6200) if (fmt == "pe" and arch == "x64") else None
    ph["presence_loop"] = fill(cpr.PH_PRESENCE_LOOP_FIELDS + prf.PH_PRESENCE_LOOP_V54_FIELDS, 5200)
    ph["client"] = fill(cpr.PH_CLIENT_FIELDS, 5300)
    ph["telemetry"] = {k: site(5400 + i) for i, k in enumerate(cpr.PH_TELEMETRY_SITES)}
    comp: dict[str, Any] = fill(cpr.PH_COMPOSER_FIELDS + prf.PH_COMPOSER_V54_FIELDS, 5500)
    for k in cpr.PH_COMPOSER_SITES:
        comp[k] = site(5600)
    ph["composer"] = comp
    mg: dict[str, Any] = fill(cpr.PH_MESSAGE_GATE_FIELDS, 5700)
    mg.update(upload_string_from_rva=None, upload_slot_req_rva=5800, upload_value_from_str_rva=5801)
    ph["message_gates"] = mg
    w3: dict[str, Any] = fill(
        cpr.PH_WAVE3_REQUIRED_FIELDS
        + cpr.PH_WAVE4_REQUIRED_FIELDS
        + cpr.PH_WAVE4B_REQUIRED_FIELDS
        + cpr.PH_WAVE4C_REQUIRED_FIELDS
        + cpr.PH_WAVE4D_REQUIRED_FIELDS
        + cpr.PH_WAVE4E_REQUIRED_FIELDS
        + cpr.PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS
        + cpr.PH_SCHEMA_V50_REQUIRED_FIELDS
        + cpr.PH_CHANNEL_LIST_V52_REQUIRED_FIELDS
        + prf.PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS,
        5900,
    )
    w3["blocked_row_builder_rvas"] = [5950, 5951]
    w3["mention_pill_builder_rvas"] = [5960, 5961]
    for k in cpr.PH_WAVE3_OPTIONAL_FIELDS:
        w3[k] = None
    ph["wave3"] = w3
    actions: dict[str, Any] = fill(cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS, 7000)
    rest = fill(cpr.ACTIONS_REST_FIELDS, 7100)
    rest.update(fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
    rest["options_default_rva"] = None
    rest["inner_attempt_poll_rva"] = None
    actions["rest"] = rest
    actions["store"] = fill(cpr.ACTIONS_STORE_FIELDS, 7200)
    actions["ops"] = fill(cpr.ACTIONS_OPS_FIELDS, 7300)
    actions["ops"]["mark_guilds_read_fn_rva"] = None
    menus = fill(cpr.MENU_FIELDS, 8000)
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
        "fake_nitro": {"Ok": fill(cpr.FAKE_NITRO_FIELDS, 9000)},
        "plugin_hooks": {"Ok": ph}, "actions": {"Ok": actions}, "menus": {"Ok": menus},
        "sidebar_collapse": {"Ok": {"width_rva": 9100, "end_drag_rva": 9101, "rail_rva": 9102, "border": 1.0}},
    }


def make_elf_report(cpr: Any, schema: int, wave3_fields: tuple[str, ...]) -> dict[str, Any]:
    rep = make_report(cpr, "elf", "x64", schema=schema)
    rep["base_va"] = 0
    for missing in ("has_premium_feature_rva", "from_str_message_rva", "channel_perms_rva"):
        rep["fake_nitro"]["Ok"][missing] = None
    ph = rep["plugin_hooks"]["Ok"]
    for opt in cpr.PLUGIN_HOOKS_ELF_OPTIONAL_INTS | cpr.PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
        ph[opt] = None
    ph["client"] = {k: None for k in cpr.PH_CLIENT_FIELDS}
    comp: dict[str, Any] = {k: None for k in cpr.PH_COMPOSER_FIELDS + cpr.PH_COMPOSER_SITES}
    comp["toggle_burst_takes_picker"] = False
    ph["composer"] = comp
    ph["wave3"] = {k: None for k in wave3_fields}
    ph["wave3"]["blocked_row_builder_rvas"] = []
    ph["wave3"]["mention_pill_builder_rvas"] = []
    act: dict[str, Any] = {k: None for k in cpr.ACTIONS_CORE_FIELDS + cpr.ACTIONS_LAYOUT_FIELDS}
    rest = {k: None for k in cpr.ACTIONS_REST_FIELDS}
    rest.update(fill(cpr.ACTIONS_REST_INTERCEPT_FIELDS, 7150))
    act["rest"] = rest
    act["store"] = {k: None for k in cpr.ACTIONS_STORE_FIELDS}
    act["ops"] = {k: None for k in cpr.ACTIONS_OPS_FIELDS}
    rep["actions"]["Ok"] = act
    rep["sidebar_collapse"] = {"Err": "sidebar_collapse: width function called by Workspace::render not found"}
    return rep
