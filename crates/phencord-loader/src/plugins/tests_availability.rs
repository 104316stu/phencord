//! Unit tests for `ScanAvailability::from_report`, table-driven `CAP_SCAN_CHECKS`,
//! OS/architecture availability rules, partial availability notes, and static mark precedence.

use phencord_sigscan::image::{Arch, BinaryFormat};
use phencord_sigscan::locate_gpui::UiTapSigs;
use phencord_sigscan::locate_plugins::{PollSite, TelemetrySigs};
use phencord_sigscan::{
    AccessGateSigs, ActionSigs, ClientActionSigs, CodePatch, ComposerHookSigs, FakeNitroSigs,
    GatewaySigs, GpuiSigs, ManaThemeSigs, OpsActionSigs, PluginHookSigs, PresenceLoopSigs,
    RestActionSigs, ScanReport, SettingsIcons, SettingsSigs, StoreActionSigs, StyleOffsets,
};

use super::availability::{
    support_entry, ScanAvailability, TargetPlatform, UnavailabilityKind, CAP_SCAN_CHECKS,
};
use super::*;

fn sample_action_sigs_full() -> ActionSigs {
    ActionSigs {
        app_borrow_mut_rva: Some(0x700),
        app_finish_update_rva: Some(0x710),
        app_guard_drop_rva: Some(0x720),
        pending_updates_off: Some(0x5e8),
        location_rva: Some(0x730),
        entity_map_read_rva: Some(0x740),
        app_notify_rva: Some(0x750),
        try_global_accounts_rva: Some(0x760),
        first_account_rva: Some(0x770),
        shared_client_rva: Some(0x780),
        account_key_rva: Some(0x790),
        deep_link_rva: Some(0x7a0),
        platform_state_rva: Some(0x7b0),
        window_workspace_rva: Some(0x7c0),
        entry_window_off: Some(0xe8),
        composer_mention_rva: Some(0x7d0),
        workspace_panes_off: Some(0xd28),
        toast_rva: Some(0x7e0),
        confirm_rva: Some(0x7f0),
        clipboard_new_string_rva: Some(0x800),
        write_to_clipboard_rva: Some(0x810),
        task_detach_rva: Some(0x820),
        open_url_rva: Some(0x830),
        alloc_rva: Some(0x840),
        dealloc_rva: Some(0x850),
        entity_map_off: Some(0x28),
        app_windows_ptr_off: Some(0x108),
        app_windows_len_off: Some(0x110),
        app_windows_slot_size: Some(16),
        app_weak_self_off: Some(0x300),
        app_platform_off: Some(0x308),
        platform_active_window_slot: Some(0xa0),
        platform_state_ptr_off: Some(0x8),
        platform_state_len_off: Some(0x10),
        platform_state_entry_stride: Some(0x138),
        panes_host_list_slot: Some(0x38),
        chat_pane_channel_slot: Some(0x40),
        chat_pane_in_window_slot: Some(0x88),
        chat_pane_insert_slot: Some(0xc8),
        chat_pane_get_text_slot: Some(0x118),
        chat_pane_replace_slot: Some(0x120),
        rest: RestActionSigs {
            request_rva: Some(0x900),
            options_default_rva: Some(0x904),
            options_drop_rva: Some(0x908),
            boxed_future_drop_rva: Some(0x90c),
            response_drop_rva: Some(0x910),
            json_parse_rva: Some(0x914),
            json_value_drop_rva: Some(0x918),
            http_error_drop_rva: Some(0x91c),
            client_spawn_rva: Some(0x920),
            join_handle_drop_rva: Some(0x924),
            client_http_off: Some(0x790),
            client_store_off: Some(0x798),
        },
        store: StoreActionSigs {
            read_lock_rva: Some(0x930),
            read_unlock_rva: Some(0x934),
            user_get_rva: Some(0x938),
            channel_get_rva: Some(0x93c),
            guild_get_rva: Some(0x940),
            current_user_off: Some(0x1450),
            users_off: Some(0x1a90),
            channels_off: Some(0x1ad0),
            guilds_off: Some(0xac40),
            read_states_off: Some(0xad80),
            relationships_off: Some(0xadd0),
            voice_guilds_off: Some(0x2dd0),
        },
        ops: OpsActionSigs {
            save_to_downloads_rva: Some(0x950),
            fetch_attachment_rva: Some(0x954),
            mark_channel_read_spawn_rva: Some(0x958),
            mark_channel_read_detach_rva: Some(0x95c),
            mark_channel_read_fut_size: Some(0x198),
            mark_guilds_read_spawn_rva: Some(0x960),
            mark_guilds_read_detach_rva: Some(0x964),
            mark_guilds_read_fut_size: Some(0x48),
            pick_status_rva: Some(0x968),
            status_label_rva: Some(0x96c),
        },
    }
}

pub(super) fn sample_scan_report_full() -> ScanReport {
    let patch = CodePatch {
        rva: 0x1000,
        orig_bytes: vec![0x90],
        patch_bytes: vec![0xc3],
    };
    let poll = PollSite {
        rva: 0x2000,
        state_offset: 8,
    };
    ScanReport {
        schema_version: phencord_sigscan::SCAN_SCHEMA_VERSION,
        format: BinaryFormat::Pe,
        arch: Arch::X64,
        base_va: 0x0001_4000_0000,
        text_size: 1024,
        function_count: 10,
        access_gate: Ok(AccessGateSigs {
            evaluator_rvas: vec![0x100],
            matched_experiments: vec![],
        }),
        mana_theme: Ok(ManaThemeSigs {
            mana_theme_ref_rvas: vec![0x200],
            active_theme_rva: Some(0x210),
            global_theme_rva: Some(0x220),
            mana_theme_bytes: 0x180,
            semantic_get_mut_rva: Some(0x230),
            semantic_get_rva: Some(0x240),
            semantic_table_bytes: 0xbb4,
            semantic_anchor_count: 2,
        }),
        gateway: Ok(GatewaySigs {
            socket_adopt_rvas: vec![0x300],
            dispatch_observer_rvas: vec![0x310],
        }),
        settings: Ok(SettingsSigs {
            icons: Some(SettingsIcons::default()),
            ..SettingsSigs::default()
        }),
        gpui: Ok(GpuiSigs {
            div_interactivity_rva: Some(0x350),
            hitbox_is_hovered_rva: Some(0x3a0),
            button_icon_off: Some(0x312),
            button_icon_only_off: Some(0x314),
            style: Some(StyleOffsets {
                display: Some(0x10),
                background: 0x150,
                ..StyleOffsets::default()
            }),
            ui_tap: Some(UiTapSigs {
                div_layout_rva: 0x360,
                text_model_rva: Some(0x370),
                alloc_rva: 0x380,
                dealloc_rva: 0x390,
                element_id_off: 0x10,
                style_off: 0x20,
                automation_id_off: Some(0x30),
                mouse_down_vec_off: Some(0x198),
                mouse_up_vec_off: Some(0x1b0),
                click_vec_off: Some(0x2e8),
                aux_click_vec_off: Some(0x300),
                app_propagate_off: Some(0x5f0),
                hitbox_is_hovered_rva: Some(0x3a0),
                window_id_stack_off: Some(0x38e0),
            }),
            ..GpuiSigs::default()
        }),
        fake_nitro: Ok(FakeNitroSigs {
            has_premium_feature_rva: Some(0x400),
            build_user_caps_rva: Some(0x410),
            can_stream_core_rva: Some(0x414),
            golive_promo_guard_rva: Some(0x418),
            custom_themes_nitro_rva: Some(0x41c),
            emoji_disabled_reason_rva: Some(0x420),
            sticker_pack_disabled_rva: Some(0x424),
            sticker_send_reason_rva: Some(0x428),
            emoji_ctx_builder_rva: Some(0x42c),
            channel_perms_rva: Some(0x430),
            create_message_to_value_rva: Some(0x434),
            parse_json_value_rva: Some(0x438),
            edit_message_poll_rva: Some(0x440),
            json_str_to_value_rva: Some(0x450),
            from_str_message_rva: Some(0x460),
            trigger_typing_rva: Some(0x470),
            ..FakeNitroSigs::default()
        }),
        plugin_hooks: Ok(PluginHookSigs {
            sound_cmd_send_rva: Some(0x500),
            call_idle_poll_rva: Some(0x510),
            gateway_dispatch_rva: Some(0x520),
            voice_join_guard_rva: Some(0x530),
            experiments_page_vis_rva: Some(0x540),
            presence_update_rva: Some(0x550),
            expand_roles_rva: Some(0x560),
            typing_dots_anim_patch: Some(patch.clone()),
            translate_i18n_rva: Some(0x570),
            loading_quote_branch_patch: Some(patch.clone()),
            mosaic_layout_rva: Some(0x580),
            mosaic_single_row_rva: Some(0x590),
            mosaic_row_grow_rva: Some(0x5a0),
            shell_execute_slot_rvas: vec![0x5b0],
            taskbar_overlay_patch: Some(patch.clone()),
            tray_unread_patch: Some(patch),
            presence_loop: PresenceLoopSigs {
                idle_task_poll_rva: Some(0x5c0),
                idle_threshold_ms: Some(600_000),
                note_activity_rva: Some(0x5c4),
                presence_publish_rva: Some(0x5c8),
            },
            client: ClientActionSigs {
                message_alert_rva: Some(0x5d0),
                remote_volume_rva: Some(0x5e0),
                select_channel_rva: Some(0x5f0),
                afk_move_rva: Some(0x5f4),
                afk_disconnect_rva: Some(0x5f8),
                voice_tick_rva: Some(0x600),
                streamer_set_rva: Some(0x610),
                streamer_get_rva: Some(0x620),
            },
            telemetry: TelemetrySigs {
                science: Some(poll),
                beaker: Some(poll),
                metrics: Some(poll),
            },
            composer: ComposerHookSigs {
                gif_picker_send: Some(poll),
                sticker_picker_send: Some(poll),
                masked_url_paste_rva: Some(0x630),
                burst_playing_count_rva: Some(0x638),
                open_emoji_picker_rva: Some(0x63c),
                toggle_burst_rva: Some(0x640),
                quick_reactions_take_rva: Some(0x644),
                hover_bar_shift_rva: Some(0x648),
            },
            ..PluginHookSigs::default()
        }),
        actions: Ok(sample_action_sigs_full()),
        menus: Ok(super::tests_availability_menus::sample_menu_sigs_full()),
    }
}

#[test]
fn from_report_checks_every_field_and_multi_field_conjunction() {
    let base = sample_scan_report_full();
    assert_eq!(
        ScanAvailability::from_report(&base),
        ScanAvailability::all_present()
    );

    type Mutation = (&'static str, fn(&mut ScanReport), fn(&ScanAvailability) -> bool);
    let cases: &[Mutation] = &[
        ("access_gate empty", |r| r.access_gate.as_mut().unwrap().evaluator_rvas.clear(), |s| !s.access_gate),
        ("mana_theme get_mut", |r| r.mana_theme.as_mut().unwrap().semantic_get_mut_rva = None, |s| !s.mana_theme),
        ("mana_theme sem=0", |r| r.mana_theme.as_mut().unwrap().semantic_table_bytes = 0, |s| !s.mana_theme),
        ("mana_theme sem>MAX", |r| r.mana_theme.as_mut().unwrap().semantic_table_bytes = 0x4001, |s| !s.mana_theme),
        ("mana_theme bytes<0x20", |r| r.mana_theme.as_mut().unwrap().mana_theme_bytes = 0x10, |s| !s.mana_theme),
        ("mana_theme both accessors", |r| { let m = r.mana_theme.as_mut().unwrap(); m.active_theme_rva = None; m.global_theme_rva = None; }, |s| !s.mana_theme),
        ("settings err", |r| r.settings = Err("missing".into()), |s| !s.settings),
        ("ui_tap none", |r| r.gpui.as_mut().unwrap().ui_tap = None, |s| !s.ui_tap_div && !s.ui_tap_text),
        ("ui_tap div_interactivity", |r| r.gpui.as_mut().unwrap().div_interactivity_rva = None, |s| !s.ui_tap_div),
        ("ui_tap text_model", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().text_model_rva = None, |s| s.ui_tap_div && !s.ui_tap_text),
        ("ui_tap display", |r| r.gpui.as_mut().unwrap().style.as_mut().unwrap().display = None, |s| !s.ui_tap_display),
        ("nitro premium", |r| r.fake_nitro.as_mut().unwrap().has_premium_feature_rva = None, |s| !s.nitro_premium_feature && s.has_any_core_nitro_hook()),
        ("nitro user_caps", |r| r.fake_nitro.as_mut().unwrap().build_user_caps_rva = None, |s| !s.nitro_user_caps),
        ("nitro stream", |r| r.fake_nitro.as_mut().unwrap().can_stream_core_rva = None, |s| !s.nitro_stream_quality),
        ("nitro golive", |r| r.fake_nitro.as_mut().unwrap().golive_promo_guard_rva = None, |s| !s.nitro_golive_promo),
        ("nitro themes", |r| r.fake_nitro.as_mut().unwrap().custom_themes_nitro_rva = None, |s| !s.nitro_custom_themes),
        ("nitro emoji", |r| r.fake_nitro.as_mut().unwrap().emoji_disabled_reason_rva = None, |s| !s.nitro_emoji_picker),
        ("nitro sticker_picker", |r| r.fake_nitro.as_mut().unwrap().sticker_pack_disabled_rva = None, |s| !s.nitro_sticker_picker),
        ("nitro sticker_check", |r| r.fake_nitro.as_mut().unwrap().sticker_send_reason_rva = None, |s| !s.nitro_sticker_check),
        ("nitro embed_perms ctx", |r| r.fake_nitro.as_mut().unwrap().emoji_ctx_builder_rva = None, |s| !s.nitro_embed_perms),
        ("nitro embed_perms perms", |r| r.fake_nitro.as_mut().unwrap().channel_perms_rva = None, |s| !s.nitro_embed_perms),
        ("nitro none core (embed_perms alone)", |r| {
            let f = r.fake_nitro.as_mut().unwrap();
            f.has_premium_feature_rva = None;
            f.build_user_caps_rva = None;
            f.can_stream_core_rva = None;
            f.golive_promo_guard_rva = None;
            f.custom_themes_nitro_rva = None;
            f.emoji_disabled_reason_rva = None;
            f.sticker_pack_disabled_rva = None;
            f.sticker_send_reason_rva = None;
        }, |s| s.nitro_embed_perms && !s.has_any_core_nitro_hook()),
        ("outgoing parse", |r| r.fake_nitro.as_mut().unwrap().parse_json_value_rva = None, |s| !s.outgoing_message),
        ("outgoing sched fallback", |r| { let f = r.fake_nitro.as_mut().unwrap(); f.create_message_to_value_rva = None; f.sched_message_to_value_rva = Some(1); }, |s| s.outgoing_message),
        ("outgoing neither create nor sched", |r| r.fake_nitro.as_mut().unwrap().create_message_to_value_rva = None, |s| !s.outgoing_message),
        ("edit poll", |r| r.fake_nitro.as_mut().unwrap().edit_message_poll_rva = None, |s| !s.edit_message),
        ("edit json_str", |r| r.fake_nitro.as_mut().unwrap().json_str_to_value_rva = None, |s| !s.edit_message),
        ("incoming", |r| r.fake_nitro.as_mut().unwrap().from_str_message_rva = None, |s| !s.incoming_message),
        ("trigger_typing", |r| r.fake_nitro.as_mut().unwrap().trigger_typing_rva = None, |s| !s.trigger_typing),
        ("sound_cmd_send", |r| r.plugin_hooks.as_mut().unwrap().sound_cmd_send_rva = None, |s| !s.sound_cmd_send),
        ("remote_volume", |r| r.plugin_hooks.as_mut().unwrap().client.remote_volume_rva = None, |s| !s.remote_volume),
        ("call_idle_poll", |r| r.plugin_hooks.as_mut().unwrap().call_idle_poll_rva = None, |s| !s.call_idle_poll),
        ("afk_move", |r| r.plugin_hooks.as_mut().unwrap().client.afk_move_rva = None, |s| !s.afk_move),
        ("afk_disconnect", |r| r.plugin_hooks.as_mut().unwrap().client.afk_disconnect_rva = None, |s| !s.afk_disconnect),
        ("gateway_dispatch", |r| r.plugin_hooks.as_mut().unwrap().gateway_dispatch_rva = None, |s| !s.gateway_dispatch),
        ("voice_join_guard", |r| r.plugin_hooks.as_mut().unwrap().voice_join_guard_rva = None, |s| !s.voice_join_guard),
        ("select_channel", |r| r.plugin_hooks.as_mut().unwrap().client.select_channel_rva = None, |s| !s.select_channel),
        ("experiments", |r| r.plugin_hooks.as_mut().unwrap().experiments_page_vis_rva = None, |s| !s.experiments_page_vis),
        ("presence_update", |r| r.plugin_hooks.as_mut().unwrap().presence_update_rva = None, |s| !s.presence_update),
        ("idle poll", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.idle_task_poll_rva = None, |s| !s.idle_task_poll),
        ("idle threshold", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.idle_threshold_ms = None, |s| !s.idle_task_poll),
        ("force publish note", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.note_activity_rva = None, |s| !s.presence_force_publish),
        ("force publish fn", |r| r.plugin_hooks.as_mut().unwrap().presence_loop.presence_publish_rva = None, |s| !s.presence_force_publish),
        ("expand_roles", |r| r.plugin_hooks.as_mut().unwrap().expand_roles_rva = None, |s| !s.expand_roles),
        ("typing_anim", |r| r.plugin_hooks.as_mut().unwrap().typing_dots_anim_patch = None, |s| !s.typing_animation),
        ("translate_i18n", |r| r.plugin_hooks.as_mut().unwrap().translate_i18n_rva = None, |s| !s.translate_i18n),
        ("loading_quote_branch", |r| r.plugin_hooks.as_mut().unwrap().loading_quote_branch_patch = None, |s| !s.loading_quote_branch),
        ("mosaic layout", |r| r.plugin_hooks.as_mut().unwrap().mosaic_layout_rva = None, |s| !s.mosaic_layout),
        ("mosaic single", |r| r.plugin_hooks.as_mut().unwrap().mosaic_single_row_rva = None, |s| !s.mosaic_layout),
        ("mosaic grow", |r| r.plugin_hooks.as_mut().unwrap().mosaic_row_grow_rva = None, |s| !s.mosaic_layout),
        ("message_alert", |r| r.plugin_hooks.as_mut().unwrap().client.message_alert_rva = None, |s| !s.message_alert),
        ("streamer set", |r| r.plugin_hooks.as_mut().unwrap().client.streamer_set_rva = None, |s| !s.streamer_mode),
        ("streamer get", |r| r.plugin_hooks.as_mut().unwrap().client.streamer_get_rva = None, |s| !s.streamer_mode),
        ("streamer tick", |r| r.plugin_hooks.as_mut().unwrap().client.voice_tick_rva = None, |s| !s.streamer_mode),
        ("shell_execute", |r| r.plugin_hooks.as_mut().unwrap().shell_execute_slot_rvas.clear(), |s| !s.shell_execute_slots),
        ("taskbar_overlay", |r| r.plugin_hooks.as_mut().unwrap().taskbar_overlay_patch = None, |s| !s.taskbar_overlay_patch),
        ("tray_unread", |r| r.plugin_hooks.as_mut().unwrap().tray_unread_patch = None, |s| !s.tray_unread_patch),
        ("telemetry science", |r| r.plugin_hooks.as_mut().unwrap().telemetry.science = None, |s| !s.telemetry_science),
        ("telemetry beaker", |r| r.plugin_hooks.as_mut().unwrap().telemetry.beaker = None, |s| !s.telemetry_beaker),
        ("telemetry metrics", |r| r.plugin_hooks.as_mut().unwrap().telemetry.metrics = None, |s| !s.telemetry_metrics),
        ("actions err", |r| r.actions = Err("missing".into()), |s| !s.actions_view_raw && !s.actions_keep_current_channel && !s.actions_toast && !s.actions_rest && !s.actions_store && !s.actions_set_status && !s.actions_composer_insert && !s.actions_composer_mention && !s.actions_composer_text),
        ("actions toast", |r| r.actions.as_mut().unwrap().toast_rva = None, |s| !s.actions_view_raw && !s.actions_toast && s.actions_keep_current_channel && s.actions_rest),
        ("actions clipboard", |r| r.actions.as_mut().unwrap().write_to_clipboard_rva = None, |s| !s.actions_view_raw && s.actions_toast && s.actions_keep_current_channel),
        ("actions deep_link", |r| r.actions.as_mut().unwrap().deep_link_rva = None, |s| s.actions_view_raw && !s.actions_keep_current_channel),
        ("actions pane slot", |r| r.actions.as_mut().unwrap().chat_pane_channel_slot = None, |s| s.actions_view_raw && !s.actions_keep_current_channel && !s.actions_composer_insert && !s.actions_composer_text),
        ("actions get_text slot", |r| r.actions.as_mut().unwrap().chat_pane_get_text_slot = None, |s| !s.actions_composer_text && !s.actions_composer_insert),
        ("actions mention", |r| r.actions.as_mut().unwrap().composer_mention_rva = None, |s| s.actions_composer_insert && s.actions_composer_text && !s.actions_composer_mention),
        ("actions wrapper weak_self", |r| r.actions.as_mut().unwrap().app_weak_self_off = None, |s| !s.actions_view_raw && !s.actions_keep_current_channel && !s.actions_rest && !s.actions_store && !s.actions_set_status && !s.actions_composer_insert && !s.actions_composer_mention && !s.actions_composer_text),
        ("actions rest request", |r| r.actions.as_mut().unwrap().rest.request_rva = None, |s| !s.actions_rest && s.actions_store && s.actions_set_status),
        ("actions store read_lock", |r| r.actions.as_mut().unwrap().store.read_lock_rva = None, |s| s.actions_rest && !s.actions_store && s.actions_set_status),
        ("actions ops pick_status", |r| r.actions.as_mut().unwrap().ops.pick_status_rva = None, |s| s.actions_rest && s.actions_store && !s.actions_set_status),
        ("composer gif_send", |r| r.plugin_hooks.as_mut().unwrap().composer.gif_picker_send = None, |s| !s.gif_picker_send),
        ("composer sticker_send", |r| r.plugin_hooks.as_mut().unwrap().composer.sticker_picker_send = None, |s| !s.sticker_picker_send),
        ("composer masked_paste", |r| r.plugin_hooks.as_mut().unwrap().composer.masked_url_paste_rva = None, |s| !s.masked_url_paste),
        ("composer burst_count", |r| r.plugin_hooks.as_mut().unwrap().composer.burst_playing_count_rva = None, |s| !s.burst_playing_count),
        ("composer open_picker", |r| r.plugin_hooks.as_mut().unwrap().composer.open_emoji_picker_rva = None, |s| !s.super_react_default),
        ("composer toggle_burst", |r| r.plugin_hooks.as_mut().unwrap().composer.toggle_burst_rva = None, |s| !s.super_react_default),
        ("composer quick_react", |r| r.plugin_hooks.as_mut().unwrap().composer.quick_reactions_take_rva = None, |s| !s.quick_reactions_take),
        ("composer hover_shift", |r| r.plugin_hooks.as_mut().unwrap().composer.hover_bar_shift_rva = None, |s| !s.hover_bar_shift),
        ("ui_tap click vec", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().click_vec_off = None, |s| !s.ui_tap_listeners),
        ("ui_tap aux_click vec", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().aux_click_vec_off = None, |s| !s.ui_tap_listeners),
        ("ui_tap mouse_down vec", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().mouse_down_vec_off = None, |s| !s.ui_tap_listeners),
        ("ui_tap mouse_up vec", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().mouse_up_vec_off = None, |s| !s.ui_tap_listeners),
        ("ui_tap app_propagate", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().app_propagate_off = None, |s| !s.ui_tap_listeners),
        ("ui_tap hitbox_hovered", |r| { let g = r.gpui.as_mut().unwrap(); g.hitbox_is_hovered_rva = None; g.ui_tap.as_mut().unwrap().hitbox_is_hovered_rva = None; }, |s| !s.ui_tap_listeners),
        ("ui_tap window_id_stack", |r| r.gpui.as_mut().unwrap().ui_tap.as_mut().unwrap().window_id_stack_off = None, |s| !s.ui_tap_listeners),
        ("ui_tap style missing", |r| r.gpui.as_mut().unwrap().style = None, |s| !s.ui_tap_listeners && !s.ui_tap_display),
        ("ui_tap icons settings", |r| r.settings.as_mut().unwrap().icons = None, |s| !s.ui_tap_icons),
        ("ui_tap icons button", |r| r.gpui.as_mut().unwrap().button_icon_off = None, |s| !s.ui_tap_icons),
    ];

    for &(name, mutate, check) in cases {
        let mut r = base.clone();
        mutate(&mut r);
        let avail = ScanAvailability::from_report(&r);
        assert!(check(&avail), "from_report case '{name}' failed: {avail:?}");
    }
}

#[test]
fn table_driven_cap_scan_checks_and_dedicated_scan_rules() {
    let full = ScanAvailability::all_present();

    // Every CAP_SCAN_CHECKS row must flip a spec carrying that cap to UnavailableOnPlatform.
    assert_eq!(CAP_SCAN_CHECKS.len(), 15);
    type RuleCase = (&'static str, fn(&mut ScanAvailability), &'static str);
    let cases: &[RuleCase] = &[
        ("textReplace", |s| s.outgoing_message = false, "outgoing message hook"),
        ("clearURLs", |s| { s.outgoing_message = false; s.edit_message = false; }, "edit message hook"),
        ("betterGifAltText", |s| s.incoming_message = false, "incoming message hook"),
        ("fakeNitro", |s| s.clear_all_nitro_hooks(), "Nitro capability hooks"),
        ("silentTyping", |s| s.trigger_typing = false, "typing trigger hook"),
        ("secretRingTone", |s| s.sound_cmd_send = false, "sound command hook"),
        ("volumeBooster", |s| s.remote_volume = false, "remote voice volume hook"),
        ("disableCallIdle", |s| { s.call_idle_poll = false; s.afk_move = false; s.afk_disconnect = false; }, "call idle and AFK hooks"),
        ("memberCount", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("vcDoubleClick", |s| s.voice_join_guard = false, "voice join guard hook"),
        ("vcDoubleClick", |s| s.select_channel = false, "channel select hook"),
        ("experiments", |s| s.experiments_page_vis = false, "experiments visibility hook"),
        ("alwaysExpandRoles", |s| s.expand_roles = false, "expand roles hook"),
        ("noTypingAnimation", |s| s.typing_animation = false, "typing animation patch"),
        ("loadingQuotes", |s| s.translate_i18n = false, "i18n translate hook"),
        ("noMosaic", |s| s.mosaic_layout = false, "mosaic layout hooks"),
        ("onePingPerDM", |s| s.message_alert = false, "message alert hook"),
        ("streamerModeOnStream", |s| s.streamer_mode = false, "streamer mode hooks"),
        ("clientTheme", |s| s.mana_theme = false, "ManaTheme hook"),
        ("customIdle", |s| s.idle_task_poll = false, "idle task poll hook"),
        ("gameActivityToggle", |s| s.presence_update = false, "presence update hook"),
        ("messageLogger", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("messageLatency", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("_core/accessGate", |s| s.access_gate = false, "access gate evaluators"),
        ("_core/settings", |s| s.settings = false, "Settings UI hooks"),
        ("openInApp", |s| s.shell_execute_slots = false, "ShellExecuteW import slot"),
        ("noSystemBadge.discordDesktop", |s| { s.taskbar_overlay_patch = false; s.tray_unread_patch = false; }, "taskbar overlay and tray unread patches"),
        ("ircColors", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("ircColors", |s| s.ui_tap_text = false, "UI text model hook"),
        ("hideAttachments", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("hideAttachments", |s| s.ui_tap_display = false, "element display style offset"),
        ("viewRaw", |s| s.actions_view_raw = false, "Discord clipboard and toast action hooks"),
        ("viewRaw", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("viewRaw", |s| s.incoming_message = false, "incoming message hook"),
        ("keepCurrentChannel", |s| s.actions_keep_current_channel = false, "Discord navigation and visible-channel action hooks"),
        ("keepCurrentChannel", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("keepCurrentChannel", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("newGuildSettings", |s| s.actions_rest = false, "Discord REST action hooks"),
        ("newGuildSettings", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("betterSessions", |s| s.actions_rest = false, "Discord REST action hooks"),
        ("betterSessions", |s| s.actions_toast = false, "Discord toast action hooks"),
        ("betterSessions", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("autoDndWhilePlaying.discordDesktop", |s| s.actions_set_status = false, "Discord status action hooks"),
        ("autoDndWhilePlaying.discordDesktop", |s| s.presence_update = false, "presence update hook"),
        ("autoDndWhilePlaying.discordDesktop", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("serverInfo", |s| { s.actions_store = false; s.gateway_dispatch = false; }, "Discord store action hooks"),
        ("characterCounter", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("characterCounter", |s| s.actions_composer_text = false, "Discord composer text action hooks"),
        ("gifPaste", |s| s.gif_picker_send = false, "GIF picker send hook"),
        ("gifPaste", |s| s.actions_composer_insert = false, "Discord composer insert action hooks"),
        ("stickerPaste", |s| s.sticker_picker_send = false, "sticker picker send hook"),
        ("stickerPaste", |s| s.actions_composer_insert = false, "Discord composer insert action hooks"),
        ("stickerPaste", |s| s.outgoing_message = false, "outgoing message hook"),
        ("quickMention", |s| s.actions_composer_mention = false, "Discord composer mention action hooks"),
        ("quickMention", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("quickMention", |s| s.incoming_message = false, "incoming message hook"),
        ("noMaskedUrlPaste", |s| s.masked_url_paste = false, "masked URL paste hook"),
        ("moreQuickReactions", |s| s.quick_reactions_take = false, "quick reactions hook"),
        ("showAllMessageButtons", |s| s.hover_bar_shift = false, "hover bar visibility hook"),
        ("superReactionTweaks", |s| { s.burst_playing_count = false; s.super_react_default = false; }, "super reaction hooks"),
        ("plainFolderIcon", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("plainFolderIcon", |s| s.ui_tap_icons = false, "GPUI icon builder hooks"),
        ("typingIndicator", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("typingIndicator", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("typingTweaks", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("typingTweaks", |s| s.ui_tap_text = false, "UI text model hook"),
        ("typingTweaks", |s| s.gateway_dispatch = false, "Gateway dispatch hook"),
        ("betterRoleDot", |s| s.ui_tap_div = false, "UI layout tap hook"),
        ("betterRoleDot", |s| s.ui_tap_listeners = false, "UI element listener hooks"),
    ];

    for &(id, drop_hook, expected_phrase) in cases {
        let spec = find_spec(id).unwrap_or_else(|| panic!("missing spec {id}"));
        assert_eq!(
            support_entry(spec, TargetPlatform::WINDOWS_X64, Some(&full)).support,
            PluginSupport::Native,
            "{id} should be Native with full scan"
        );
        let mut scan = full;
        drop_hook(&mut scan);
        let entry = support_entry(spec, TargetPlatform::WINDOWS_X64, Some(&scan));
        let support = entry.support;
        assert!(
            matches!(support, PluginSupport::UnavailableOnPlatform { kind: UnavailabilityKind::Scan, .. }),
            "{id} must become Scan-unavailable when '{expected_phrase}' is missing, got {support:?}"
        );
        assert_eq!(support.card_badge(), Some("Not available on Windows"));
        let (title, body) = entry.modal_notice.expect("modal notice");
        assert_eq!(&*title, "Not available on Windows");
        assert!(
            body.contains(expected_phrase),
            "{id} modal body must mention '{expected_phrase}', got: {body}"
        );
        assert!(
            !body.contains("Missing:"),
            "{id} modal body must not put capital 'Missing:' mid-sentence: {body}"
        );
    }

    // `customIdle` uses `idle_task_poll`, NOT `presence_update`.
    let mut no_presence = full;
    no_presence.presence_update = false;
    assert_eq!(
        support_entry(find_spec("customIdle").unwrap(), TargetPlatform::WINDOWS_X64, Some(&no_presence)).support,
        PluginSupport::Native
    );

    // `characterCounter` polls `actions::composer_text` from `on_ui` and does NOT depend on `ui_tap_text`.
    let mut no_text_tap = full;
    no_text_tap.ui_tap_text = false;
    assert_eq!(
        support_entry(
            find_spec("characterCounter").unwrap(),
            TargetPlatform::WINDOWS_X64,
            Some(&no_text_tap),
        )
        .support,
        PluginSupport::Native
    );
}
