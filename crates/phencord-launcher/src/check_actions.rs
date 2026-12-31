//! Human-readable `phencord check` formatters for `ActionSigs` and `MenuSigs`.

use std::fmt::Write as _;

use phencord_sigscan::{
   ActionSigs,
   BinaryFormat,
   ComposerHookSigs,
   MenuSigs,
   MessageGateSigs,
   PageSigs,
   RestActionSigs,
   ScanReport,
   Wave3HookSigs,
};

/// Formats the `actions` section of `phencord check`, showing core (`n/25`) and
/// total (`m/84`) counts (or ELF REST-only status) plus per-field `[OK]`,
/// `[SKIP]`, or `[FAIL]` lines.
pub(crate) fn format_actions_report(
   format: BinaryFormat,
   actions: &Result<ActionSigs, String>,
) -> String {
   let mut out = String::new();
   match actions {
      Ok(a) => {
         let inlined_opts_ok = a.rest.options_default_rva.is_none()
            && a.rest.request_rva.is_some()
            && a.rest.options_drop_rva.is_some();
         let optional_inner_ok =
            a.rest.inner_attempt_poll_rva.is_none() && a.rest.has_rest_intercept();
         if format == BinaryFormat::Elf {
            let rest_ok = a.rest.resolved_count();
            let rest_total = RestActionSigs::TOTAL_FIELDS;
            let status = if a.rest.has_rest_intercept() {
               "[OK]  "
            } else {
               "[FAIL]"
            };
            let _ = writeln!(
               out,
               "{status} actions      -> (ELF REST-only: {rest_ok}/{rest_total} rest)"
            );
            for (name, val) in a.all_fields() {
               if !name.starts_with("rest.") {
                  continue;
               }
               match val {
                  Some(v) => {
                     let _ = writeln!(out, "       [OK]   {name:<34} = {v:#x}");
                  },
                  None if name == "rest.options_default_rva" && inlined_opts_ok => {
                     let _ = writeln!(out, "       [SKIP] {name:<34} = inlined (inline init)");
                  },
                  None if name == "rest.inner_attempt_poll_rva" && optional_inner_ok => {
                     let _ = writeln!(out, "       [SKIP] {name:<34} = optional (not resolved)");
                  },
                  None => {
                     let _ = writeln!(out, "       [FAIL] {name:<34} = NONE");
                  },
               }
            }
            return out;
         }
         let core_ok = a.core_resolved_count();
         let total_ok = a.resolved_count();
         let total = ActionSigs::TOTAL_FIELDS;
         let legacy_mark_guilds_ok = a.ops.mark_guilds_read_spawn_rva.is_some()
            && a.ops.mark_guilds_read_detach_rva.is_some()
            && a.ops.mark_guilds_read_fut_size.is_some();
         let skip_mark_guilds_fn = a.ops.mark_guilds_read_fn_rva.is_none() && legacy_mark_guilds_ok;
         let skip_mark_guilds_legacy = a.ops.mark_guilds_read_fn_rva.is_some()
            && a.ops.mark_guilds_read_spawn_rva.is_none()
            && a.ops.mark_guilds_read_detach_rva.is_none()
            && a.ops.mark_guilds_read_fut_size.is_none();
         let effective_ok = total_ok
            + usize::from(inlined_opts_ok)
            + usize::from(optional_inner_ok)
            + usize::from(skip_mark_guilds_fn)
            + if skip_mark_guilds_legacy { 3 } else { 0 };
         let status = if core_ok == ActionSigs::CORE_FIELDS && effective_ok == total {
            "[OK]  "
         } else {
            "[FAIL]"
         };
         let _ = writeln!(
            out,
            "{status} actions      -> ({core_ok}/{} core, {total_ok}/{total} total)",
            ActionSigs::CORE_FIELDS
         );
         for (name, val) in a.all_fields() {
            match val {
               Some(v) => {
                  let _ = writeln!(out, "       [OK]   {name:<34} = {v:#x}");
               },
               None if name == "rest.options_default_rva" && inlined_opts_ok => {
                  let _ = writeln!(out, "       [SKIP] {name:<34} = inlined (inline init)");
               },
               None if name == "rest.inner_attempt_poll_rva" && optional_inner_ok => {
                  let _ = writeln!(out, "       [SKIP] {name:<34} = optional (not resolved)");
               },
               None if name == "ops.mark_guilds_read_fn_rva" && skip_mark_guilds_fn => {
                  let _ = writeln!(
                     out,
                     "       [SKIP] {name:<34} = unused (legacy op resolved)"
                  );
               },
               None
                  if matches!(
                     name,
                     "ops.mark_guilds_read_spawn_rva"
                        | "ops.mark_guilds_read_detach_rva"
                        | "ops.mark_guilds_read_fut_size"
                  ) && skip_mark_guilds_legacy =>
               {
                  let _ = writeln!(
                     out,
                     "       [SKIP] {name:<34} = unused (direct fn resolved)"
                  );
               },
               None => {
                  let _ = writeln!(out, "       [FAIL] {name:<34} = NONE");
               },
            }
         }
      },
      Err(e) => {
         let _ = writeln!(out, "[FAIL] actions      -> {e}");
      },
   }
   out
}

/// Formats the `menus` section of `phencord check`, showing total resolved
/// count plus an explicit `[OK]` or `[FAIL]` line for every context-menu,
/// search, and floating-motion field.
pub(crate) fn format_menus_report(menus: &Result<MenuSigs, String>) -> String {
   let mut out = String::new();
   match menus {
      Ok(m) => {
         let total_ok = m.resolved_count();
         let total = MenuSigs::TOTAL_FIELDS;
         let status = if total_ok == total {
            "[OK]  "
         } else {
            "[FAIL]"
         };
         let _ = writeln!(
            out,
            "{status} menus        -> ({total_ok}/{total} total, p1={}, p2={}, search={}, motion={}, item={:?}, target_msg={:?}, hosted={:?})",
            m.has_pipeline1(),
            m.has_pipeline2(),
            m.has_search_serializer(),
            m.has_motion_fade(),
            m.menu_item_stride.map(|v| format!("{v:#x}")),
            m.msg_target_msg_off.map(|v| format!("{v:#x}")),
            m.hosted_item_stride.map(|v| format!("{v:#x}")),
         );
         for (name, val) in m.all_fields() {
            match val {
               Some(v) => {
                  let _ = writeln!(out, "       [OK]   {name:<34} = {v:#x}");
               },
               None => {
                  let _ = writeln!(out, "       [FAIL] {name:<34} = NONE");
               },
            }
         }
      },
      Err(e) => {
         let _ = writeln!(out, "[FAIL] menus        -> {e}");
      },
   }
   out
}

pub(crate) fn print_extended_reports(report: &ScanReport) {
   print!("{}", format_actions_report(report.format, &report.actions));
   print!("{}", format_menus_report(&report.menus));
   match &report.sidebar_collapse {
      Ok(s) => {
         println!(
            "[OK]   sidebar_col  -> width={:#x}, end_drag={:#x}, rail={:#x}, border={}",
            s.width_rva, s.end_drag_rva, s.rail_rva, s.border
         );
      },
      Err(e) => {
         println!("[SKIP] sidebar_col  -> {e}");
      },
   }
   print!("{}", format_pages_report(&report.pages));
}

/// Formats the `pages` section of `phencord check`: Discord's page registry,
/// known on Windows x64 only.
fn format_pages_report(pages: &PageSigs) -> String {
   let missing = pages.missing();
   let status = if missing.is_empty() {
      "[OK]  "
   } else {
      "[WARN]"
   };
   let mut out = format!("{status} pages        -> {} missing\n", missing.len());
   for (name, val) in pages.all_fields() {
      let _ = match val {
         Some(v) => writeln!(out, "       [OK]   {name:<34} = {v:#x}"),
         None => writeln!(out, "       [WARN] {name:<34} = NONE"),
      };
   }
   out
}

pub(crate) fn format_message_gates_report(mg: &MessageGateSigs) -> String {
   let mut out = String::new();
   let _ = writeln!(
      out,
      "       msg_gates    -> jump_alert={:?}, jump_gate={:?}, jump_defer={:?}, forum_post={:?}, upload_slot=({:?}, alt={:?}, fn_off={:?}, str={:?}, val={:?}, ins={:?}, drop={:?}, full={}, bare_drop={})",
      mg.jump_alert_rva.map(|r| format!("{r:#x}")),
      mg.jump_gate_rva.map(|r| format!("{r:#x}")),
      mg.jump_confirm_defer_rva.map(|r| format!("{r:#x}")),
      mg.forum_post_to_value_rva.map(|r| format!("{r:#x}")),
      mg.upload_slot_req_rva.map(|r| format!("{r:#x}")),
      mg.upload_slot_req_alt_rva.map(|r| format!("{r:#x}")),
      mg.upload_filename_off.map(|o| format!("{o:#x}")),
      mg.upload_string_from_rva.map(|r| format!("{r:#x}")),
      mg.upload_value_from_str_rva.map(|r| format!("{r:#x}")),
      mg.upload_map_insert_rva.map(|r| format!("{r:#x}")),
      mg.upload_drop_opt_val_rva.map(|r| format!("{r:#x}")),
      mg.upload_insert_returns_full,
      mg.upload_drop_is_bare_value,
   );
   out
}

pub(crate) fn format_composer_hooks_report(c: &ComposerHookSigs) -> String {
   let fmt_rva = |v: Option<u64>| v.map(|r| format!("{r:#x}"));
   let fmt_poll = |p: Option<phencord_sigscan::locate_plugins::PollSite>| {
      p.map(|s| format!("{:#x}@{:#x}", s.rva, s.state_offset))
   };
   format!(
      "       composer     -> ({}/{}) gif_send={:?} (url_off={:?}), sticker_send={:?}, sticker_picked={:?}, masked_paste={:?}, burst_count={:?}, emoji_picker={:?}, toggle_burst={:?} (picker={:?}, intent={:?}, burst={:?}, takes_picker={}), quick_react={:?}, hover_shift={:?}\n",
      c.resolved_count(),
      ComposerHookSigs::TOTAL_HOOKS,
      fmt_poll(c.gif_picker_send),
      c.gif_url_off.map(|o| format!("{o:#x}")),
      fmt_poll(c.sticker_picker_send),
      fmt_rva(c.sticker_picked_rva),
      fmt_rva(c.masked_url_paste_rva),
      fmt_rva(c.burst_playing_count_rva),
      fmt_rva(c.open_emoji_picker_rva),
      fmt_rva(c.toggle_burst_rva),
      c.chat_pane_picker_off.map(|o| format!("{o:#x}")),
      c.chat_pane_intention_off.map(|o| format!("{o:#x}")),
      c.chat_pane_burst_off.map(|o| format!("{o:#x}")),
      c.toggle_burst_takes_picker,
      fmt_rva(c.quick_reactions_take_rva),
      fmt_rva(c.hover_bar_shift_rva),
   )
}

pub(crate) fn format_wave3_report(w3: &Wave3HookSigs) -> String {
   let fmt_rva = |v: Option<u64>| v.map(|r| format!("{r:#x}"));
   let fmt_off = |v: Option<usize>| v.map(|o| format!("{o:#x}"));
   let total = Wave3HookSigs::TOTAL_FIELDS + Wave3HookSigs::TOTAL_OFFSET_FIELDS + 1;
   let blocked: Vec<String> = w3
      .blocked_row_builder_rvas
      .iter()
      .map(|r| format!("{r:#x}"))
      .collect();
   format!(
      "       wave3        -> ({}/{total}) link_open={:?}, suspicious_dl={:?}, gif_front=({:?}, poll={:?}), gif_fav=({:?}, poll={:?}), gif_new={:?} (len={:?}, ctx={:?}, view={:?}, flag={:?})\n       wave3b       -> pip=({:?}, {:?}, {:?}), voice=({:?}, {:?}), spoilers=(in={:?}, app={:?}, state={:?}), avatar_zoom=({:?}, set={:?}), status_geom={:?}, profile_theme={:?}, shiki={:?}, blocked={blocked:?}, tooltip=(b={:?}, h={:?}), mv_zoom=({:?}, off={:?}), img_zoom=(max={:?}, wheel={:?}, out={:?}), upload=({:?}, attach={:?})\n       wave3c       -> friend_req_sort={:?}, folders=(toggle={:?}, collapse_all={:?}), hidden_things=(timeout={:?}, mod_view={:?})\n       wave4        -> animate=(gifs={:?}, emojis={:?}, stickers={:?}), forum_defaults=(sort={:?}, layout={:?}, tag={:?}), muted_badge=(activity={:?}, muted={:?}), dm_avatar=({:?}, icon={:?}), emoji=(sort={:?}, drop={:?}, frecency={:?}, frecency_off={:?}, fav_off={:?}), profile=(view={:?}, open={:?}, drop={:?}, acct_trigger={:?})\n       wave4e       -> dispatch_action={:?}, upload_file=(typeid={:?}, handler={:?}), chat_pane_ops=(view_typeid={:?}, typeid={:?}, get={:?}, reply={:?}, edit={:?})\n       channel_list -> memo={:?}, rows={:?}, access={:?}, update={:?}, announce_games={:?}, leaves={:?}\n       dm_pins      -> list_ids={:?}, menu_rows=({:?}, pin_tag={:?}), group_menu={:?}\n       server_hints -> member_rows={:x?}, tooltip={:?}, timeout=(until={:?}, now={:?})\n       old_edits    -> reuse={:x?}, prepare={:?}, lower={:?}, parse={:?}, note={:?}\n",
      w3.resolved_count(),
      fmt_rva(w3.link_open_checked_rva),
      fmt_rva(w3.suspicious_download_rva),
      fmt_rva(w3.gif_picker_front_page_rva),
      fmt_rva(w3.gif_picker_front_page_poll_rva),
      fmt_rva(w3.gif_picker_load_favorites_rva),
      fmt_rva(w3.gif_picker_load_favorites_poll_rva),
      fmt_rva(w3.gif_picker_new_rva),
      fmt_off(w3.gif_picker_struct_len),
      fmt_off(w3.gif_picker_ctx_off),
      fmt_off(w3.gif_picker_view_off),
      fmt_off(w3.gif_picker_flag_off),
      fmt_rva(w3.media_pip_gate_1_rva),
      fmt_rva(w3.media_pip_gate_2_rva),
      fmt_rva(w3.media_pip_gate_3_rva),
      fmt_rva(w3.voice_msg_recording_gate_rva),
      fmt_rva(w3.voice_msg_recording_exp_rva),
      fmt_rva(w3.spoiler_inline_revealed_rva),
      fmt_rva(w3.spoiler_app_revealed_rva),
      fmt_rva(w3.spoiler_state_revealed_rva),
      fmt_rva(w3.avatar_zoom_slider_rva),
      fmt_rva(w3.avatar_zoom_set_rva),
      fmt_rva(w3.avatar_status_geom_rva),
      fmt_rva(w3.profile_theme_render_rva),
      fmt_rva(w3.syntax_highlight_dispatch_rva),
      fmt_off(w3.tooltip_builder_off),
      fmt_off(w3.hoverable_tooltip_off),
      fmt_rva(w3.media_viewer_zoom_rva),
      fmt_off(w3.media_viewer_zoom_off),
      fmt_rva(w3.max_zoom_formula_rva),
      fmt_rva(w3.zoom_wheel_step_rva),
      fmt_rva(w3.zoom_out_step_rva),
      fmt_rva(w3.upload_file_action_rva),
      fmt_rva(w3.channel_attach_open_rva),
      fmt_rva(w3.friend_requests_sort_rva),
      fmt_rva(w3.folder_toggle_rva),
      fmt_rva(w3.folder_collapse_all_rva),
      fmt_rva(w3.timeout_perm_gate_rva),
      fmt_rva(w3.mod_view_perm_gate_rva),
      fmt_rva(w3.animate_gifs_rva),
      fmt_rva(w3.animate_emojis_rva),
      fmt_rva(w3.animate_stickers_rva),
      fmt_rva(w3.forum_default_sort_rva),
      fmt_rva(w3.forum_default_layout_rva),
      fmt_rva(w3.forum_default_tag_setting_rva),
      fmt_rva(w3.guild_activity_badge_rva),
      fmt_rva(w3.guild_muted_badge_rva),
      fmt_rva(w3.dm_call_avatar_rva),
      fmt_off(w3.dm_call_avatar_icon_off),
      fmt_rva(w3.emoji_sort_truncate_rva),
      fmt_rva(w3.emoji_drop_slice_rva),
      fmt_rva(w3.emoji_frecency_lookup_rva),
      fmt_off(w3.state_frecency_off.map(|o| o as usize)),
      fmt_off(w3.state_favorite_emojis_off.map(|o| o as usize)),
      fmt_rva(w3.view_server_profile_menu_rva),
      fmt_rva(w3.open_user_profile_rva),
      fmt_rva(w3.open_user_profile_drop_rva),
      fmt_rva(w3.user_panel_account_trigger_rva),
      fmt_rva(w3.window_dispatch_action_rva),
      fmt_rva(w3.nav_upload_file_typeid_rva),
      fmt_rva(w3.nav_upload_file_handler_rva),
      fmt_rva(w3.chat_pane_view_typeid_rva),
      fmt_rva(w3.chat_pane_ops_typeid_rva),
      fmt_rva(w3.chat_pane_ops_get_rva),
      fmt_rva(w3.chat_pane_reply_rva),
      fmt_rva(w3.chat_pane_edit_rva),
      fmt_rva(w3.channel_list_memo_rva),
      fmt_rva(w3.channel_list_rows_rva),
      fmt_rva(w3.channel_access_rva),
      fmt_rva(w3.channel_list_update_rva),
      fmt_rva(w3.announce_games_rva),
      fmt_rva(w3.leaves_channel_rva),
      fmt_rva(w3.dm_list_ids_rva),
      fmt_rva(w3.dm_menu_rows_rva),
      fmt_off(w3.dm_menu_pin_tag),
      fmt_rva(w3.group_dm_menu_rva),
      w3.member_rows,
      fmt_rva(w3.guild_tooltip_rva),
      fmt_rva(w3.timeout_until_rva),
      fmt_rva(w3.timeout_now_rva),
      w3.edit_reuse_rvas,
      fmt_rva(w3.edit_prepare_rva),
      fmt_rva(w3.edit_lower_rva),
      fmt_rva(w3.edit_parse_rva),
      fmt_rva(w3.edit_note_rva),
   )
}

pub(crate) fn print_composer_hooks_report(p: &phencord_sigscan::PluginHookSigs) {
   println!(
      "       client       -> message_alert={:?}, afk=({:?}, {:?}), remote_volume={:?}, select_channel={:?}, voice_tick={:?}, streamer_mode=(set={:?}, get={:?})",
      p.client.message_alert_rva.map(|r| format!("{r:#x}")),
      p.client.afk_move_rva.map(|r| format!("{r:#x}")),
      p.client.afk_disconnect_rva.map(|r| format!("{r:#x}")),
      p.client.remote_volume_rva.map(|r| format!("{r:#x}")),
      p.client.select_channel_rva.map(|r| format!("{r:#x}")),
      p.client.voice_tick_rva.map(|r| format!("{r:#x}")),
      p.client.streamer_set_rva.map(|r| format!("{r:#x}")),
      p.client.streamer_get_rva.map(|r| format!("{r:#x}")),
   );
   print!("{}", format_composer_hooks_report(&p.composer));
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn formats_every_action_field_with_ok_or_fail_and_counts() {
      let mut sigs = ActionSigs {
         app_borrow_mut_rva: Some(0x1234),
         entity_map_off: Some(0x28),
         ..ActionSigs::default()
      };
      sigs.rest.request_rva = Some(0x5678);
      sigs.store.read_lock_rva = Some(0x9ABC);
      sigs.ops.pick_status_rva = Some(0xDEF0);
      let text = format_actions_report(BinaryFormat::MachO, &Ok(sigs));
      assert!(text.starts_with("[FAIL] actions      -> (1/25 core, 5/84 total)\n"));
      assert!(text.contains("[OK]   app_borrow_mut_rva                 = 0x1234\n"));
      assert!(text.contains("[OK]   entity_map_off                     = 0x28\n"));
      assert!(text.contains("[OK]   rest.request_rva                   = 0x5678\n"));
      assert!(text.contains("[OK]   store.read_lock_rva                = 0x9abc\n"));
      assert!(text.contains("[OK]   ops.pick_status_rva                = 0xdef0\n"));
      assert!(text.contains("[FAIL] toast_rva                          = NONE\n"));
      // 1 summary line + 84 field lines.
      assert_eq!(text.lines().count(), 1 + ActionSigs::TOTAL_FIELDS);
   }

   #[test]
   fn formats_elf_rest_only_and_treats_inner_attempt_poll_as_optional() {
      let mut sigs = ActionSigs {
         alloc_rva: Some(0x10),
         dealloc_rva: Some(0x20),
         ..ActionSigs::default()
      };
      sigs.rest.box_request_future_rva = Some(0x100);
      sigs.rest.request_future_vtable_rva = Some(0x200);
      sigs.rest.request_future_drop_rva = Some(0x300);
      sigs.rest.request_future_poll_rva = Some(0x400);
      sigs.rest.request_future_size = Some(0x1EF8);
      sigs.rest.request_future_align = Some(8);
      sigs.rest.request_future_state_off = Some(0x1EF0);
      let ok_text = format_actions_report(BinaryFormat::Elf, &Ok(sigs.clone()));
      assert!(ok_text.starts_with("[OK]   actions      -> (ELF REST-only: 7/20 rest)\n"));
      assert!(
         ok_text.contains("[SKIP] rest.inner_attempt_poll_rva        = optional (not resolved)\n")
      );
      assert!(!ok_text.contains("toast_rva"));
      assert_eq!(ok_text.lines().count(), 1 + RestActionSigs::TOTAL_FIELDS);

      sigs.rest.request_future_poll_rva = None;
      let fail_text = format_actions_report(BinaryFormat::Elf, &Ok(sigs));
      assert!(fail_text.starts_with("[FAIL] actions      -> (ELF REST-only: 6/20 rest)\n"));
   }

   #[test]
   fn formats_non_elf_ok_when_only_optional_inner_attempt_poll_is_none() {
      let sigs = ActionSigs {
         app_borrow_mut_rva: Some(1),
         app_finish_update_rva: Some(2),
         app_guard_drop_rva: Some(3),
         pending_updates_off: Some(4),
         location_rva: Some(5),
         entity_map_read_rva: Some(6),
         app_notify_rva: Some(7),
         try_global_accounts_rva: Some(8),
         first_account_rva: Some(9),
         shared_client_rva: Some(10),
         account_key_rva: Some(11),
         deep_link_rva: Some(12),
         platform_state_rva: Some(13),
         window_workspace_rva: Some(14),
         entry_window_off: Some(15),
         composer_mention_rva: Some(16),
         workspace_panes_off: Some(17),
         toast_rva: Some(18),
         confirm_rva: Some(19),
         clipboard_new_string_rva: Some(20),
         write_to_clipboard_rva: Some(21),
         task_detach_rva: Some(22),
         open_url_rva: Some(23),
         alloc_rva: Some(24),
         dealloc_rva: Some(25),
         entity_map_off: Some(26),
         app_windows_ptr_off: Some(27),
         app_windows_len_off: Some(28),
         app_windows_slot_size: Some(29),
         app_weak_self_off: Some(30),
         app_platform_off: Some(31),
         platform_active_window_slot: Some(32),
         platform_state_ptr_off: Some(33),
         platform_state_len_off: Some(34),
         platform_state_entry_stride: Some(35),
         panes_host_list_slot: Some(36),
         chat_pane_channel_slot: Some(37),
         chat_pane_in_window_slot: Some(38),
         chat_pane_insert_slot: Some(39),
         chat_pane_get_text_slot: Some(40),
         chat_pane_replace_slot: Some(41),
         rest: RestActionSigs {
            request_rva:               Some(42),
            options_default_rva:       Some(43),
            options_drop_rva:          Some(44),
            boxed_future_drop_rva:     Some(45),
            response_drop_rva:         Some(46),
            json_parse_rva:            Some(47),
            json_value_drop_rva:       Some(48),
            http_error_drop_rva:       Some(49),
            client_spawn_rva:          Some(50),
            join_handle_drop_rva:      Some(51),
            client_http_off:           Some(52),
            client_store_off:          Some(53),
            box_request_future_rva:    Some(54),
            request_future_vtable_rva: Some(55),
            request_future_drop_rva:   Some(56),
            request_future_poll_rva:   Some(57),
            inner_attempt_poll_rva:    None,
            request_future_size:       Some(0x1EF8),
            request_future_align:      Some(8),
            request_future_state_off:  Some(0x1EF0),
         },
         store: phencord_sigscan::StoreActionSigs {
            read_lock_rva: Some(58),
            read_unlock_rva: Some(59),
            user_get_rva: Some(60),
            channel_get_rva: Some(61),
            guild_get_rva: Some(62),
            current_user_off: Some(63),
            users_off: Some(64),
            channels_off: Some(65),
            guilds_off: Some(66),
            read_states_off: Some(67),
            relationships_off: Some(68),
            voice_guilds_off: Some(69),
            ..Default::default()
         },
         ops: phencord_sigscan::OpsActionSigs {
            save_to_downloads_rva:        Some(70),
            fetch_attachment_rva:         Some(71),
            mark_channel_read_spawn_rva:  Some(72),
            mark_channel_read_detach_rva: Some(73),
            mark_channel_read_fut_size:   Some(74),
            mark_guilds_read_spawn_rva:   Some(75),
            mark_guilds_read_detach_rva:  Some(76),
            mark_guilds_read_fut_size:    Some(77),
            mark_guilds_read_fn_rva:      None,
            pick_status_rva:              Some(78),
            status_label_rva:             Some(79),
         },
         ..ActionSigs::default()
      };
      // Legacy layout: spawn/detach/fut_size resolved, fn_rva skipped.
      let legacy_text = format_actions_report(BinaryFormat::MachO, &Ok(sigs.clone()));
      assert!(legacy_text.starts_with("[OK]   actions      -> (25/25 core, 82/84 total)\n"));
      assert!(
         legacy_text
            .contains("[SKIP] rest.inner_attempt_poll_rva        = optional (not resolved)\n")
      );
      assert!(
         legacy_text
            .contains("[SKIP] ops.mark_guilds_read_fn_rva        = unused (legacy op resolved)\n")
      );
      assert!(!legacy_text.contains("[FAIL]"));

      // Direct fn layout: fn_rva resolved, legacy trio skipped.
      let mut direct = sigs.clone();
      direct.ops.mark_guilds_read_spawn_rva = None;
      direct.ops.mark_guilds_read_detach_rva = None;
      direct.ops.mark_guilds_read_fut_size = None;
      direct.ops.mark_guilds_read_fn_rva = Some(80);
      let direct_text = format_actions_report(BinaryFormat::MachO, &Ok(direct));
      assert!(direct_text.starts_with("[OK]   actions      -> (25/25 core, 80/84 total)\n"));
      assert!(
         direct_text
            .contains("[SKIP] ops.mark_guilds_read_spawn_rva     = unused (direct fn resolved)\n")
      );
      assert!(
         direct_text
            .contains("[SKIP] ops.mark_guilds_read_detach_rva    = unused (direct fn resolved)\n")
      );
      assert!(
         direct_text
            .contains("[SKIP] ops.mark_guilds_read_fut_size      = unused (direct fn resolved)\n")
      );
      assert!(!direct_text.contains("[FAIL]"));

      // Neither variant resolved -> FAIL.
      let mut neither = sigs.clone();
      neither.ops.mark_guilds_read_spawn_rva = None;
      neither.ops.mark_guilds_read_detach_rva = None;
      neither.ops.mark_guilds_read_fut_size = None;
      let neither_text = format_actions_report(BinaryFormat::MachO, &Ok(neither));
      assert!(neither_text.starts_with("[FAIL] actions      -> (25/25 core, 79/84 total)\n"));

      // Partial legacy trio without fn_rva -> FAIL.
      let mut partial = sigs;
      partial.ops.mark_guilds_read_detach_rva = None;
      let partial_text = format_actions_report(BinaryFormat::MachO, &Ok(partial));
      assert!(partial_text.starts_with("[FAIL] actions      -> (25/25 core, 81/84 total)\n"));
      assert!(partial_text.contains("[FAIL] ops.mark_guilds_read_fn_rva        = NONE\n"));
   }

   #[test]
   fn formats_err_as_single_fail_line() {
      let text = format_actions_report(
         BinaryFormat::MachO,
         &Err("no action anchors resolved".to_owned()),
      );
      assert_eq!(text, "[FAIL] actions      -> no action anchors resolved\n");
   }

   #[test]
   fn formats_every_menu_field_with_ok_or_fail_and_counts() {
      let sigs = MenuSigs {
         convert_app_menu_rva: Some(0x70C_138F),
         hosted_menu_render_rva: Some(0x8A3_F4B0),
         alloc_rva: Some(0x100),
         dealloc_rva: Some(0x200),
         search_query_serialize_rva: Some(0xC6A_D38F),
         motion_enter_rva: Some(0x97C_8610),
         ..MenuSigs::default()
      };
      let text = format_menus_report(&Ok(sigs));
      assert!(text.starts_with(
            "[FAIL] menus        -> (6/20 total, p1=true, p2=true, search=true, motion=false, item=None, target_msg=None, hosted=None)\n"
        ));
      assert!(text.contains("[OK]   convert_app_menu_rva               = 0x70c138f\n"));
      assert!(text.contains("[FAIL] motion_exit_rva                    = NONE\n"));
      assert_eq!(text.lines().count(), 1 + MenuSigs::TOTAL_FIELDS);
      assert_eq!(
         format_menus_report(&Err("missing".to_owned())),
         "[FAIL] menus        -> missing\n"
      );
   }
}
