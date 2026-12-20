#!/usr/bin/env python3
"""Validate `phencord check --json` output against target-aware expectations."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

MIN_SCHEMA_VERSION, SCHEMA_V40, SCHEMA_V41, SCHEMA_V42, SCHEMA_V43, SCHEMA_V44, SCHEMA_V45 = (36, 40, 41, 42, 43, 44, 45)
SECTIONS = ("access_gate", "mana_theme", "gateway", "settings", "gpui", "fake_nitro", "plugin_hooks", "actions", "menus")

FAKE_NITRO_FIELDS = (
    "has_premium_feature_rva", "build_user_caps_rva", "can_stream_core_rva",
    "custom_themes_nitro_rva", "emoji_disabled_reason_rva", "sticker_pack_disabled_rva",
    "create_message_to_value_rva", "sched_message_to_value_rva", "parse_json_value_rva",
    "edit_message_poll_rva", "json_str_to_value_rva", "from_str_message_rva",
    "emoji_ctx_builder_rva", "channel_perms_rva", "golive_promo_guard_rva",
    "trigger_typing_rva", "sticker_send_reason_rva",
)

ACTIONS_CORE_FIELDS = (
    "app_borrow_mut_rva", "app_finish_update_rva", "app_guard_drop_rva",
    "pending_updates_off", "location_rva", "entity_map_read_rva", "app_notify_rva",
    "try_global_accounts_rva", "first_account_rva", "shared_client_rva",
    "account_key_rva", "deep_link_rva", "platform_state_rva", "window_workspace_rva",
    "entry_window_off", "composer_mention_rva", "workspace_panes_off", "toast_rva",
    "confirm_rva", "clipboard_new_string_rva", "write_to_clipboard_rva",
    "task_detach_rva", "open_url_rva", "alloc_rva", "dealloc_rva",
)

ACTIONS_LAYOUT_FIELDS = (
    "entity_map_off", "app_windows_ptr_off", "app_windows_len_off",
    "app_windows_slot_size", "app_weak_self_off", "app_platform_off",
    "platform_active_window_slot", "platform_state_ptr_off", "platform_state_len_off",
    "platform_state_entry_stride", "panes_host_list_slot", "chat_pane_channel_slot",
    "chat_pane_in_window_slot", "chat_pane_insert_slot", "chat_pane_get_text_slot",
    "chat_pane_replace_slot",
)

ACTIONS_REST_FIELDS = (
    "request_rva", "options_default_rva", "options_drop_rva", "boxed_future_drop_rva",
    "response_drop_rva", "json_parse_rva", "json_value_drop_rva", "http_error_drop_rva",
    "client_spawn_rva", "join_handle_drop_rva", "client_http_off", "client_store_off",
)

ACTIONS_REST_INTERCEPT_FIELDS = (
    "box_request_future_rva", "request_future_vtable_rva",
    "request_future_drop_rva", "request_future_poll_rva",
    "request_future_size", "request_future_align", "request_future_state_off",
)

ACTIONS_STORE_FIELDS = (
    "read_lock_rva", "read_unlock_rva", "user_get_rva", "channel_get_rva",
    "guild_get_rva", "current_user_off", "users_off", "channels_off",
    "guilds_off", "read_states_off", "relationships_off", "voice_guilds_off",
)

ACTIONS_OPS_FIELDS = (
    "save_to_downloads_rva", "fetch_attachment_rva", "mark_channel_read_spawn_rva",
    "mark_channel_read_detach_rva", "mark_channel_read_fut_size",
    "mark_guilds_read_spawn_rva", "mark_guilds_read_detach_rva",
    "mark_guilds_read_fut_size", "pick_status_rva", "status_label_rva",
)

MENU_FIELDS = (
    "convert_app_menu_rva", "msg_menu_items_rva", "guild_menu_items_rva",
    "channel_menu_items_rva", "role_menu_items_rva", "role_settings_menu_items_rva",
    "search_result_menu_rva", "search_result_open_rva", "alloc_rva", "dealloc_rva",
    "hosted_menu_render_rva", "expr_picker_menu_rva", "user_menu_rva",
    "media_viewer_more_rva", "media_viewer_image_menu_rva",
    "search_query_serialize_rva", "search_query_params_rva", "search_query_core_rva",
    "motion_enter_rva", "motion_exit_rva",
)

UI_TAP_FIELDS = (
    "div_layout_rva", "text_model_rva", "alloc_rva", "dealloc_rva",
    "element_id_off", "style_off", "automation_id_off", "mouse_down_vec_off",
    "mouse_up_vec_off", "click_vec_off", "aux_click_vec_off",
    "app_propagate_off", "hitbox_is_hovered_rva", "window_id_stack_off",
)

THEME_P2_PAINT_FIELDS = (
    "paint_svg_rva", "paint_image_rva", "paint_quad_rva", "paint_glyph_rva",
    "window_opacity_off", "window_scale_factor_off", "window_rem_size_off",
    "window_rem_size_stack_off",
)

THEME_P2_FONT_FIELDS = (
    "window_resolve_font_rva", "text_resolve_font_rva",
    "style_font_family_off", "text_add_fonts_rva",
)

THEME_P2_NODE_FIELDS = (
    "svg_request_layout_rva", "taffy_request_layout_rva",
    "div_emit_layout_rva", "div_children_layout_rva",
)

THEME_P2_RESOLVED_STYLE_FIELDS = (
    "border_widths", "corner_radii", "opacity", "padding", "gap", "background",
    "inset", "size", "min_size", "max_size", "margin", "border_color",
    "flex_grow", "flex_shrink", "overflow", "position", "flex_wrap", "display",
    "flex_direction", "align_items", "align_self", "justify_content",
)

SETTINGS_REQUIRED_INTS = (
    "section_rva", "sidebar_rva", "overlay_render_rva", "window_set_dirty_rva",
    "selected_rva", "page_changed_rva", "setter_rva", "select_rva", "app_notify_rva",
)

GPUI_REQUIRED_INTS = (
    "caller_loc_rva", "div_new_rva", "div_flex_rva", "div_flex_col_rva",
    "div_child_div_rva", "div_into_any_rva", "text_block_rva", "switch_new_rva",
    "switch_into_div_rva", "button_new_rva", "action_row_rva",
)

PLUGIN_HOOKS_REQUIRED_INTS = (
    "sound_cmd_send_rva", "call_idle_poll_rva", "gateway_dispatch_rva",
    "voice_join_guard_rva", "experiments_page_vis_rva", "presence_update_rva",
    "expand_roles_rva", "translate_i18n_rva", "mosaic_layout_rva", "mosaic_row_grow_rva",
)
PLUGIN_HOOKS_ELF_OPTIONAL_INTS = frozenset({"sound_cmd_send_rva", "gateway_dispatch_rva", "presence_update_rva"})
PLUGIN_HOOKS_REQUIRED_PATCHES = ("typing_dots_anim_patch", "typing_dots_leaf_anim_patch", "loading_quote_branch_patch")
PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES = frozenset({"typing_dots_anim_patch", "typing_dots_leaf_anim_patch"})

PH_PRESENCE_LOOP_FIELDS = ("idle_task_poll_rva", "presence_publish_rva")
PH_CLIENT_FIELDS = (
    "message_alert_rva", "afk_move_rva", "afk_disconnect_rva", "remote_volume_rva",
    "select_channel_rva", "voice_tick_rva", "streamer_set_rva", "streamer_get_rva",
)
PH_TELEMETRY_SITES = ("science", "beaker", "metrics")
PH_COMPOSER_SITES = ("gif_picker_send", "sticker_picker_send")
PH_COMPOSER_FIELDS = (
    "gif_url_off", "masked_url_paste_rva", "burst_playing_count_rva",
    "open_emoji_picker_rva", "toggle_burst_rva", "chat_pane_picker_off",
    "chat_pane_intention_off", "chat_pane_burst_off", "quick_reactions_take_rva",
    "hover_bar_shift_rva",
)
PH_MESSAGE_GATE_FIELDS = (
    "jump_alert_rva", "jump_gate_rva", "jump_confirm_defer_rva",
    "forum_post_to_value_rva", "upload_filename_off", "upload_map_insert_rva",
    "upload_drop_opt_val_rva",
)
PH_WAVE3_REQUIRED_FIELDS = (
    "link_open_checked_rva", "suspicious_download_rva",
    "gif_picker_front_page_rva", "gif_picker_front_page_poll_rva",
    "gif_picker_load_favorites_rva", "gif_picker_load_favorites_poll_rva",
    "media_pip_gate_1_rva", "media_pip_gate_2_rva", "media_pip_gate_3_rva",
    "voice_msg_recording_gate_rva", "voice_msg_recording_exp_rva",
    "spoiler_inline_revealed_rva", "spoiler_app_revealed_rva", "spoiler_state_revealed_rva",
    "avatar_zoom_slider_rva", "avatar_zoom_set_rva",
    "avatar_status_geom_rva", "profile_theme_render_rva",
    "syntax_highlight_dispatch_rva",
    "tooltip_builder_off", "hoverable_tooltip_off",
    "media_viewer_zoom_rva", "media_viewer_zoom_off",
    "upload_file_action_rva", "channel_attach_open_rva",
    "friend_requests_sort_rva", "folder_toggle_rva", "folder_collapse_all_rva",
    "timeout_perm_gate_rva", "mod_view_perm_gate_rva",
)
PH_WAVE3_V45_REQUIRED_FIELDS = ("max_zoom_formula_rva", "zoom_wheel_step_rva", "zoom_out_step_rva")
PH_WAVE3_OPTIONAL_FIELDS = ("chat_start_edit_rva", "chat_set_reply_rva", "emoji_autocomplete_rva", "pending_count_rva", "guild_muted_badge_rva")
PH_WAVE4_REQUIRED_FIELDS = ("animate_gifs_rva", "animate_emojis_rva", "animate_stickers_rva", "forum_default_sort_rva", "forum_default_layout_rva", "forum_default_tag_setting_rva")

DEFAULT_EXPECT_BY_OS = {"osx": ("macho", False), "win": ("pe", True), "linux": ("elf", False)}


def is_int(val: Any) -> bool:
    return isinstance(val, int) and not isinstance(val, bool)


def is_nonneg_int(val: Any) -> bool:
    return is_int(val) and val >= 0


def is_pos_int(val: Any) -> bool:
    return is_int(val) and val > 0


def field_ok(name: str, val: Any) -> bool:
    return is_pos_int(val) if name.endswith("_rva") else is_nonneg_int(val)


def is_nonempty_pos_int_list(val: Any) -> bool:
    return isinstance(val, list) and len(val) > 0 and all(is_pos_int(x) for x in val)


def is_byte_list(val: Any) -> bool:
    return isinstance(val, list) and len(val) > 0 and all(is_nonneg_int(b) and b <= 255 for b in val)


def is_code_patch(val: Any) -> bool:
    if not isinstance(val, dict) or not is_pos_int(val.get("rva")):
        return False
    orig, patch = val.get("orig_bytes"), val.get("patch_bytes")
    return is_byte_list(orig) and is_byte_list(patch) and len(orig) == len(patch) and orig != patch


def default_expect(target: str) -> dict[str, Any]:
    parts = target.split("-", 1)
    if len(parts) != 2 or parts[0] not in DEFAULT_EXPECT_BY_OS or parts[1] not in ("arm64", "x64"):
        raise ValueError(f"unknown target id {target!r} (expected e.g. osx-arm64, win-x64, linux-x64)")
    fmt, req_shell = DEFAULT_EXPECT_BY_OS[parts[0]]
    is_elf = fmt == "elf"
    return {
        "format": fmt,
        "arch": parts[1],
        "fake_nitro_min": 14 if is_elf else len(FAKE_NITRO_FIELDS),
        "actions_core_min": 0 if is_elf else len(ACTIONS_CORE_FIELDS),
        "actions_total_min": 0 if is_elf else 74,
        "menus_total_min": len(MENU_FIELDS),
        "require_shell_execute": req_shell,
        "require_taskbar_patches": parts[0] == "win" and parts[1] == "x64",
        "require_client_hooks": not is_elf,
        "require_composer_hooks": not is_elf,
    }


def load_expect(pins_path: Path | None, target: str) -> dict[str, Any]:
    if pins_path is None or not pins_path.is_file():
        return default_expect(target)
    pins = json.loads(pins_path.read_text(encoding="utf-8"))
    for entry in pins.get("targets", []):
        if entry.get("id") == target:
            base = default_expect(target)
            base.update(entry.get("expect", {}))
            return base
    raise ValueError(f"target {target!r} not found in {pins_path}")


def require_fields(obj: dict[str, Any], fields: tuple[str, ...], prefix: str, errors: list[str]) -> None:
    for name in fields:
        if not field_ok(name, obj.get(name)):
            kind = "positive integer" if name.endswith("_rva") else "non-negative integer"
            errors.append(f"{prefix}.{name} is missing or not a {kind}")


def require_subdict_fields(
    parent: dict[str, Any], key: str, fields: tuple[str, ...], prefix: str, errors: list[str]
) -> dict[str, Any] | None:
    sub = parent.get(key)
    if not isinstance(sub, dict):
        errors.append(f"{prefix}.{key} is missing or not an object")
        return None
    require_fields(sub, fields, f"{prefix}.{key}", errors)
    return sub


def require_poll_site(parent: dict[str, Any], key: str, prefix: str, errors: list[str]) -> None:
    site = parent.get(key)
    if not isinstance(site, dict):
        errors.append(f"{prefix}.{key} is missing or not an object")
        return
    if not is_pos_int(site.get("rva")):
        errors.append(f"{prefix}.{key}.rva must be a positive integer")
    if not is_nonneg_int(site.get("state_offset")):
        errors.append(f"{prefix}.{key}.state_offset must be a non-negative integer")


def validate_theme_p2(gpui: dict[str, Any], is_v40: bool, errors: list[str]) -> str:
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
    require_subdict_fields(tp2, "paint", THEME_P2_PAINT_FIELDS, "gpui.theme_p2", errors)
    require_subdict_fields(tp2, "fonts", THEME_P2_FONT_FIELDS, "gpui.theme_p2", errors)
    node = require_subdict_fields(tp2, "node", THEME_P2_NODE_FIELDS, "gpui.theme_p2", errors)
    if node is not None:
        rstyle = require_subdict_fields(
            node, "resolved_style", THEME_P2_RESOLVED_STYLE_FIELDS, "gpui.theme_p2.node", errors
        )
        if rstyle is not None and not is_pos_int(rstyle.get("size_bytes")):
            errors.append("gpui.theme_p2.node.resolved_style.size_bytes must be > 0")
    return "ok" if len(errors) == before else "invalid"


def validate_core_sections(ok_sections: dict[str, dict[str, Any]], is_v40: bool, errors: list[str]) -> str:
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
            "mana_theme", errors,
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
        require_fields(st, SETTINGS_REQUIRED_INTS, "settings", errors)
        has_guards = isinstance(st.get("visibility_guards"), list) and len(st["visibility_guards"]) > 0
        if not has_guards and not is_pos_int(st.get("is_page_visible_rva")):
            errors.append("settings requires visibility_guards or positive is_page_visible_rva")
        if not is_pos_int(st.get("push_rva")) and not (is_pos_int(st.get("entry_grow_one_rva")) and is_pos_int(st.get("sidebar_entries_rva"))):
            errors.append("settings requires push_rva or (entry_grow_one_rva and sidebar_entries_rva)")
        if not is_pos_int(st.get("overlay_vec_push_rva")) and not is_pos_int(st.get("overlay_grow_one_rva")):
            errors.append("settings requires overlay_vec_push_rva or overlay_grow_one_rva")
        icons = st.get("icons")
        if not isinstance(icons, dict) or not isinstance(icons.get("names"), list) or not icons["names"]:
            errors.append("settings.icons.names is empty or missing")

    if "gpui" in ok_sections:
        gpui = ok_sections["gpui"]
        require_fields(gpui, GPUI_REQUIRED_INTS, "gpui", errors)
        style = gpui.get("style")
        if not isinstance(style, dict) or not is_pos_int(style.get("bytes")):
            errors.append("gpui.style is missing or has invalid bytes")
        elif is_v40:
            require_fields(style, ("display", "flex_direction", "align_self"), "gpui.style", errors)
        ui_tap = require_subdict_fields(gpui, "ui_tap", UI_TAP_FIELDS, "gpui", errors)
        if ui_tap is not None and is_v40:
            if not is_pos_int(ui_tap.get("style_alloc_size")):
                errors.append("gpui.ui_tap.style_alloc_size must be a positive integer")
            if not is_nonneg_int(ui_tap.get("hover_style_off")):
                errors.append("gpui.ui_tap.hover_style_off must be a non-negative integer")
        return validate_theme_p2(gpui, is_v40, errors)
    return "absent"


def validate_wave3(ph: dict[str, Any], is_elf: bool, is_v43: bool, is_v44: bool, is_v45: bool, errors: list[str]) -> None:
    w3 = ph.get("wave3")
    if w3 is None:
        if is_v43:
            errors.append("plugin_hooks.wave3 is missing or not an object for schema_version >= 43")
        return
    if not isinstance(w3, dict):
        errors.append("plugin_hooks.wave3 must be an object")
        return
    if is_v43 and not is_elf:
        require_fields(w3, PH_WAVE3_REQUIRED_FIELDS, "plugin_hooks.wave3", errors)
        if not is_nonempty_pos_int_list(w3.get("blocked_row_builder_rvas")):
            errors.append("plugin_hooks.wave3.blocked_row_builder_rvas must be a non-empty list of positive integers")
    if is_v44 and not is_elf:
        require_fields(w3, PH_WAVE4_REQUIRED_FIELDS, "plugin_hooks.wave3", errors)
    if is_v45 and not is_elf:
        require_fields(w3, PH_WAVE3_V45_REQUIRED_FIELDS, "plugin_hooks.wave3", errors)
    for name in PH_WAVE3_REQUIRED_FIELDS + PH_WAVE3_OPTIONAL_FIELDS + PH_WAVE4_REQUIRED_FIELDS + PH_WAVE3_V45_REQUIRED_FIELDS:
        val = w3.get(name)
        if val is not None and not field_ok(name, val):
            kind = "positive integer" if name.endswith("_rva") else "non-negative integer"
            errors.append(f"plugin_hooks.wave3.{name} must be null or a {kind}")
    blocked = w3.get("blocked_row_builder_rvas")
    if blocked is not None and (not isinstance(blocked, list) or not all(is_pos_int(x) for x in blocked)):
        errors.append("plugin_hooks.wave3.blocked_row_builder_rvas must be a list of positive integers")


def validate_plugin_hooks(ph: dict[str, Any], expect: dict[str, Any], is_v40: bool, is_v42: bool, is_v43: bool, is_v44: bool, is_v45: bool, errors: list[str]) -> None:
    is_elf = expect["format"] == "elf"
    req_ints = tuple(
        n for n in PLUGIN_HOOKS_REQUIRED_INTS
        if not (is_elf and n in PLUGIN_HOOKS_ELF_OPTIONAL_INTS)
    )
    require_fields(ph, req_ints, "plugin_hooks", errors)
    if is_v42 and not isinstance(ph.get("presence_update_is_sret"), bool):
        errors.append("plugin_hooks.presence_update_is_sret must be a boolean for schema_version >= 42")
    for name in PLUGIN_HOOKS_REQUIRED_PATCHES:
        if is_elf and name in PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES:
            continue
        if not is_code_patch(ph.get(name)):
            errors.append(f"plugin_hooks.{name} is missing or malformed")
    mg = ph.get("message_gates")
    if not isinstance(mg, dict):
        errors.append("plugin_hooks.message_gates is missing or not an object")
    else:
        if not is_pos_int(mg.get("upload_string_from_rva")) and not (
            is_pos_int(mg.get("upload_slot_req_rva")) and is_pos_int(mg.get("upload_value_from_str_rva"))
        ):
            errors.append("plugin_hooks.message_gates requires upload_string_from_rva or (upload_slot_req_rva and upload_value_from_str_rva)")
        if is_v40:
            require_fields(mg, PH_MESSAGE_GATE_FIELDS, "plugin_hooks.message_gates", errors)
    if is_v40 or "presence_loop" in ph:
        require_subdict_fields(ph, "presence_loop", PH_PRESENCE_LOOP_FIELDS, "plugin_hooks", errors)
    if expect.get("require_client_hooks", expect["format"] != "elf") and (is_v40 or "client" in ph):
        require_subdict_fields(ph, "client", PH_CLIENT_FIELDS, "plugin_hooks", errors)
    if is_v40 or "telemetry" in ph:
        tel = ph.get("telemetry")
        if not isinstance(tel, dict):
            errors.append("plugin_hooks.telemetry is missing or not an object")
        else:
            for site in PH_TELEMETRY_SITES:
                require_poll_site(tel, site, "plugin_hooks.telemetry", errors)
    if expect.get("require_composer_hooks", expect["format"] != "elf") and (is_v40 or "composer" in ph):
        comp = require_subdict_fields(ph, "composer", PH_COMPOSER_FIELDS, "plugin_hooks", errors)
        if comp is not None:
            for site in PH_COMPOSER_SITES:
                require_poll_site(comp, site, "plugin_hooks.composer", errors)
    if expect["require_shell_execute"] and not is_nonempty_pos_int_list(ph.get("shell_execute_slot_rvas")):
        errors.append("plugin_hooks.shell_execute_slot_rvas must be non-empty on this target")
    if expect["require_taskbar_patches"]:
        for name in ("taskbar_overlay_patch", "tray_unread_patch"):
            if not is_code_patch(ph.get(name)):
                errors.append(f"plugin_hooks.{name} is required on this target")
    validate_wave3(ph, is_elf, is_v43, is_v44, is_v45, errors)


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
    is_v40 = is_int(schema_ver) and schema_ver >= SCHEMA_V40
    is_v41 = is_int(schema_ver) and schema_ver >= SCHEMA_V41
    is_v42 = is_int(schema_ver) and schema_ver >= SCHEMA_V42
    is_v43 = is_int(schema_ver) and schema_ver >= SCHEMA_V43
    is_v44 = is_int(schema_ver) and schema_ver >= SCHEMA_V44
    is_v45 = is_int(schema_ver) and schema_ver >= SCHEMA_V45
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
    ok_sections: dict[str, dict[str, Any]] = {}
    for sec in SECTIONS:
        val = report.get(sec)
        if not isinstance(val, dict) or not isinstance(val.get("Ok"), dict):
            errors.append(f"section {sec} failed: {val.get('Err') if isinstance(val, dict) else repr(val)}")
        else:
            ok_sections[sec] = val["Ok"]
    theme_p2_state = validate_core_sections(ok_sections, is_v40, errors)
    fn_count = 0
    if "fake_nitro" in ok_sections:
        fn = ok_sections["fake_nitro"]
        missing_fn = [n for n in FAKE_NITRO_FIELDS if not field_ok(n, fn.get(n))]
        fn_count = len(FAKE_NITRO_FIELDS) - len(missing_fn)
        if fn_count < int(expect["fake_nitro_min"]):
            errors.append(f"fake_nitro resolved {fn_count}/17 (min {expect['fake_nitro_min']}); missing={missing_fn}")
    if "plugin_hooks" in ok_sections:
        validate_plugin_hooks(ok_sections["plugin_hooks"], expect, is_v40, is_v42, is_v43, is_v44, is_v45, errors)
    act_core = act_raw = act_eff = rest_ic_ok = 0
    if "actions" in ok_sections:
        act = ok_sections["actions"]
        rest = act.get("rest") if isinstance(act.get("rest"), dict) else {}
        store = act.get("store") if isinstance(act.get("store"), dict) else {}
        ops = act.get("ops") if isinstance(act.get("ops"), dict) else {}
        if is_v41:
            missing_ic = [n for n in ACTIONS_REST_INTERCEPT_FIELDS if not field_ok(n, rest.get(n))]
            rest_ic_ok = len(ACTIONS_REST_INTERCEPT_FIELDS) - len(missing_ic)
            for n in missing_ic:
                kind = "positive integer" if n.endswith("_rva") else "non-negative integer"
                errors.append(f"actions.rest.{n} is missing or not a {kind}")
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
    menu_count = 0
    if "menus" in ok_sections:
        menus = ok_sections["menus"]
        missing_menus = [n for n in MENU_FIELDS if not field_ok(n, menus.get(n))]
        menu_count = len(MENU_FIELDS) - len(missing_menus)
        if menu_count < int(expect["menus_total_min"]):
            errors.append(f"menus resolved {menu_count}/20 (min {expect['menus_total_min']}); missing={missing_menus}")
        for key in ("menu_item_stride", "msg_target_msg_off", "hosted_item_stride"):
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
