"""Field schemas and version constants for scripts/check-phoenix-report.py."""

from __future__ import annotations

MIN_SCHEMA_VERSION = 36
SCHEMA_V40 = 40
SCHEMA_V41 = 41
SCHEMA_V42 = 42
SCHEMA_V43 = 43
SCHEMA_V44 = 44
SCHEMA_V45 = 45
SCHEMA_V46 = 46
SCHEMA_V47 = 47
SCHEMA_V48 = 48
SCHEMA_V49 = 49
SCHEMA_V50 = 50
SCHEMA_V51 = 51
SCHEMA_V52 = 52
SCHEMA_V53 = 53
SCHEMA_V54 = 54
SCHEMA_V55 = 55
SCHEMA_V56 = 56

SECTIONS = (
    "access_gate", "mana_theme", "gateway", "settings", "gpui",
    "fake_nitro", "plugin_hooks", "actions", "menus",
)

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
ACTIONS_OPS_MARK_GUILDS_LEGACY_FIELDS = (
    "mark_guilds_read_spawn_rva", "mark_guilds_read_detach_rva",
    "mark_guilds_read_fut_size",
)
ACTIONS_OPS_V54_OPTIONAL_FIELDS = ("mark_guilds_read_fn_rva",)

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
    "select_selected_off",
)

# Only there Phencord can call into Discord's window. Windows has a solid layer to hide as well.
_WINDOW_SWITCH_FIELDS = ("window_vtable_rva", "set_background_rva")
WINDOW_BACKGROUND_V53_FIELDS = {
    ("macho", "arm64"): _WINDOW_SWITCH_FIELDS,
    ("pe", "x64"): (*_WINDOW_SWITCH_FIELDS, "hwnd_off", "hide_base_layer_rva"),
}

SIDEBAR_COLLAPSE_V56_FIELDS = ("width_rva", "end_drag_rva", "rail_rva")

PLUGIN_HOOKS_REQUIRED_INTS = (
    "sound_cmd_send_rva", "call_idle_poll_rva", "gateway_dispatch_rva",
    "voice_join_guard_rva", "experiments_page_vis_rva", "presence_update_rva",
    "expand_roles_rva", "translate_i18n_rva", "mosaic_layout_rva", "mosaic_row_grow_rva",
)
PLUGIN_HOOKS_ELF_OPTIONAL_INTS = frozenset({
    "sound_cmd_send_rva", "gateway_dispatch_rva", "presence_update_rva",
})

PLUGIN_HOOKS_REQUIRED_PATCHES = (
    "typing_dots_anim_patch", "typing_dots_leaf_anim_patch", "loading_quote_branch_patch",
)
PLUGIN_HOOKS_ELF_OPTIONAL_PATCHES = frozenset({
    "typing_dots_anim_patch", "typing_dots_leaf_anim_patch",
})

PH_PRESENCE_LOOP_FIELDS = ("idle_task_poll_rva", "presence_publish_rva")
PH_PRESENCE_LOOP_V54_FIELDS = ("idle_threshold_off",)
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
PH_COMPOSER_V54_FIELDS = ("sticker_picked_rva",)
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
PH_WAVE3_OPTIONAL_FIELDS = (
    "chat_start_edit_rva", "chat_set_reply_rva", "emoji_autocomplete_rva",
    "pending_count_rva",
)
PH_WAVE4_REQUIRED_FIELDS = (
    "animate_gifs_rva", "animate_emojis_rva", "animate_stickers_rva",
    "forum_default_sort_rva", "forum_default_layout_rva", "forum_default_tag_setting_rva",
)
PH_WAVE4B_REQUIRED_FIELDS = (
    "guild_activity_badge_rva", "guild_muted_badge_rva",
    "emoji_sort_truncate_rva", "emoji_drop_slice_rva", "emoji_frecency_lookup_rva",
    "state_frecency_off", "state_favorite_emojis_off",
)
PH_WAVE4C_REQUIRED_FIELDS = (
    "gif_picker_new_rva",
)
PH_WAVE4D_REQUIRED_FIELDS = (
    "view_server_profile_menu_rva", "open_user_profile_rva",
    "open_user_profile_drop_rva", "user_panel_account_trigger_rva",
)
PH_WAVE4E_REQUIRED_FIELDS = (
    "window_dispatch_action_rva",
    "nav_upload_file_typeid_rva",
    "nav_upload_file_handler_rva",
    "chat_pane_ops_typeid_rva",
    "chat_pane_ops_get_rva",
    "chat_pane_reply_rva",
    "chat_pane_edit_rva",
    "mention_bounds_overlay_rva",
    "mention_div_children_rva",
    "bind_user_mention_rva",
    "user_mention_vtable_rva",
    "role_mention_vtable_rva",
)
# Nobody looks for them since schema 54.
PH_WAVE4E_UNTIL_V53_FIELDS = frozenset({
    "mention_bounds_overlay_rva",
    "mention_div_children_rva",
    "bind_user_mention_rva",
    "user_mention_vtable_rva",
    "role_mention_vtable_rva",
})
PH_WAVE4E_MACOS_ARM64_ONLY_FIELDS = frozenset({
    "nav_upload_file_typeid_rva",
    "nav_upload_file_handler_rva",
    "chat_pane_ops_typeid_rva",
    "chat_pane_ops_get_rva",
    "chat_pane_reply_rva",
    "chat_pane_edit_rva",
})
PH_IMAGE_ZOOM_V49_REQUIRED_FIELDS = (
    "max_zoom_formula_rva",
    "zoom_wheel_step_rva",
    "zoom_out_step_rva",
)
PH_SCHEMA_V50_REQUIRED_FIELDS = (
    "chat_pane_view_typeid_rva",
    "gif_picker_struct_len",
    "gif_picker_ctx_off",
    "gif_picker_view_off",
    "gif_picker_flag_off",
)
PH_SCHEMA_V50_MACOS_ARM64_ONLY_FIELDS = frozenset({
    "chat_pane_view_typeid_rva",
})
PH_CHANNEL_LIST_V52_REQUIRED_FIELDS = (
    "channel_list_memo_rva",
    "channel_list_rows_rva",
    "channel_access_rva",
    "channel_list_update_rva",
    "announce_games_rva",
    "leaves_channel_rva",
)
# Discord Phoenix for Windows ARM64 has both (0x808b650 and 0xb318248 on
# 2.0.102043), the scanner does not find them there yet.
PH_CHANNEL_LIST_V52_NOT_ON_WIN_ARM64_FIELDS = frozenset({
    "channel_list_update_rva",
    "announce_games_rva",
})
PH_SCHEMA_V54_WAVE3_REQUIRED_FIELDS = (
    "media_pip_settings_rva",
    "gif_view_new_rva",
    "gif_view_load_rva",
    "gif_view_struct_len",
    "gif_view_page_off",
    "emoji_view_new_rva",
    "emoji_view_sends_burst_rva",
    "emoji_view_struct_len",
    "emoji_view_intention_off",
    "emoji_view_burst_off",
    "relative_time_rva",
    "relative_time_next_rva",
    "mosaic_targets_rva",
    "lossy_preview_rva",
    "avatar_render_rva",
    "avatar_mobile_off",
    "avatar_status_off",
    "avatar_color_off",
)
# Not yet resolved on Windows ARM64 2.0.102043.
PH_SCHEMA_V54_NOT_ON_WIN_ARM64_FIELDS = frozenset({
    "media_pip_settings_rva",
    "relative_time_rva",
    "relative_time_next_rva",
})

DEFAULT_EXPECT_BY_OS = {"osx": ("macho", False), "win": ("pe", True), "linux": ("elf", False)}
