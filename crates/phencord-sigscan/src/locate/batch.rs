//! Single-pass batched Phoenix binary scanner (`locate_all`).

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   ACCESS_EXPERIMENTS,
   AccessGateSigs,
   GatewaySigs,
   SCAN_SCHEMA_VERSION,
   ScanReport,
   core::build_mana_theme_sigs,
   find_access_gate_slots,
   find_code_refs,
   fn_returns_loaded_u32,
};
use crate::{
   image::BinaryImage,
   locate_actions,
   locate_fakenitro,
   locate_gpui,
   locate_menus,
   locate_pages,
   locate_plugins,
   locate_settings,
};

fn rodata_set(img: &BinaryImage<'_>, needle: &[u8]) -> HashSet<u64> {
   img.find_bytes_in_rodata(needle).into_iter().collect()
}

fn crate_location_slots(img: &BinaryImage<'_>, root: &[u8], segs: &[&[u8]]) -> HashSet<u64> {
   let mut paths = vec![root.to_vec()];
   for seg in segs {
      let mut next = Vec::with_capacity(paths.len() * 2);
      for prefix in &paths {
         for sep in *b"/\\" {
            let mut p = Vec::with_capacity(prefix.len() + 1 + seg.len());
            p.extend_from_slice(prefix);
            p.push(sep);
            p.extend_from_slice(seg);
            next.push(p);
         }
      }
      paths = next;
   }
   let mut out = HashSet::new();
   for path in &paths {
      for slot in locate_plugins::find_location_slots_by_suffix(img, path) {
         let (Some(ptr), Some(len)) = (img.read_ptr(slot), img.read_u64(slot + 8)) else {
            continue;
         };
         let len = len as usize;
         let ok = if len == path.len() {
            true
         } else if len > path.len() {
            ptr.checked_add((len - path.len() - 1) as u64)
               .and_then(|va| img.read_va(va, 1))
               .is_some_and(|b| matches!(b, b"/" | b"\\"))
         } else {
            false
         };
         if ok {
            out.insert(slot);
         }
      }
   }
   out
}

fn gpui_location_slots(img: &BinaryImage<'_>, segs: &[&[u8]]) -> HashSet<u64> {
   crate_location_slots(img, b"gpui", segs)
}

fn gpui_backend_location_slots(img: &BinaryImage<'_>) -> HashSet<u64> {
   let mut out = crate_location_slots(img, b"leyline", &[b"src", b"gpui_backend.rs"]);
   out.extend(crate_location_slots(img, b"mana-html", &[
      b"src",
      b"gpui_backend.rs",
   ]));
   out
}

/// Runs all Phoenix locators in a single batched pass over `__TEXT,__text` for
/// maximum speed.
pub fn locate_all(img: &BinaryImage<'_>) -> ScanReport {
   let _index_guard = crate::index::enter(img);
   // Collect ALL target addresses up front so we only scan the 140MB text
   // section ONCE!
   let mut access_direct_slots = HashSet::new();
   let mut access_struct_slots = HashSet::new();
   let mut matched_exps = Vec::new();
   for &exp in ACCESS_EXPERIMENTS {
      let vas = rodata_set(img, exp.as_bytes());
      if !vas.is_empty() {
         matched_exps.push(exp.to_owned());
         let (direct, structs) = find_access_gate_slots(img, &vas, exp.len() as u64);
         access_direct_slots.extend(direct);
         access_struct_slots.extend(structs);
      }
   }

   let mana_vas = rodata_set(img, b"mana_gpui::theme::ManaTheme");
   let tok_a_vas = rodata_set(img, b"activity-timebar-progress-background");
   let tok_b_vas = rodata_set(img, b"android-navigation-bar-background");
   let tok_c_vas = rodata_set(img, b"android-navigation-scrim-background");
   let adopt_vas = rodata_set(img, b"gateway connect adopted the early socket");
   let dispatch_vas = rodata_set(img, b"dispatch observer panicked");
   let settings_vas = rodata_set(img, b"DESKTOP_PHOENIX");
   let privacy_vas = {
      let mut s = rodata_set(img, b"privacy-loading");
      s.extend(rodata_set(img, b"billing-loading"));
      s.extend(rodata_set(img, b"accessibility-loading"));
      s.extend(rodata_set(img, b"family-center-loading"));
      s
   };
   let notif_vas = rodata_set(img, b"notifications-loading");
   let logout_vas = rodata_set(img, b"us-logout");
   let lang_time_vas = rodata_set(img, b"LANGUAGE_AND_TIME");
   let devmode_vas = rodata_set(img, b"set-devmode");
   let a11y_switch_vas = rodata_set(img, b"a11y-switch-icons");
   let upload_logs_vas = rodata_set(img, b"phoenix-upload-logs");
   let style_ref_vas = rodata_set(img, b"StyleRefinement");
   let justify_vas = rodata_set(img, b"justify_content");
   let sidebar_landmark_vas = rodata_set(img, b"user-settings-sidebar-landmark");
   let nav_overlay_vas = rodata_set(img, b"nav-overlay");
   let overlay_dialog_vas = rodata_set(img, b"overlay-dialog");
   let tooltip_hover_vas = rodata_set(img, b"mana-tooltip-hover");
   let fn_can_stream_vas = rodata_set(img, b"canStreamWithSettings");
   let fn_custom_theme_vas = rodata_set(img, b"New! Custom Themes");
   let fn_premium_locked_vas = rodata_set(img, b"PREMIUM_LOCKED");
   let fn_sticker_ids_vas = rodata_set(img, b"sticker_ids");
   let fn_shared_theme_vas = rodata_set(img, b"shared_client_theme");
   let fn_sched_ts_vas = rodata_set(img, b"scheduled_timestamp");
   let fn_edit_url_vas = rodata_set(img, b"\n/channels/\xc0\n/messages/\xc0\x00");
   let fn_allowed_mentions_vas = rodata_set(img, b"allowed_mentions");
   let fn_msg_struct_vas = rodata_set(img, b"Messagemembertimestamp");
   let fn_golive_promo_vas = rodata_set(img, b"GoLiveModal.GO_LIVE_MODAL_GET_NITRO");
   let fn_typing_url_vas = rodata_set(img, b"\n/channels/\xc0\x07/typing\x00");
   let banner_art_vas = rodata_set(img, b"custom-themes-banner-art");
   let add_game_select_vas = rodata_set(img, b"add-game-select");
   let pl_ringtone_vas = rodata_set(img, b"call_ringing_beat");
   let pl_call_idle_vas = rodata_set(img, b"call_idle_disconnect");
   let mut pl_presence_vas = rodata_set(img, b"PresenceUpdatestatussinceactivitiesafk");
   let presence_uses_legacy_sret_anchor = !pl_presence_vas.is_empty();
   if !presence_uses_legacy_sret_anchor {
      pl_presence_vas = rodata_set(img, b"statussinceactivitiesafk");
   }
   let pl_roles_list_vas = rodata_set(img, b"pb-roles-list");
   let pl_typing_dots_vas = rodata_set(img, b"typing-dots");
   let pl_typing_dots_leaf_vas = rodata_set(img, b"typing-dots-leaf");
   let pl_loading_dyk_vas = rodata_set(img, b"LOADING_DID_YOU_KNOW");
   let pl_embed_audio_hidden_vas = rodata_set(img, b"embed-audio-hidden");
   let mut pl_voice_joins_slots =
      locate_plugins::find_location_slots_by_suffix(img, b"voice\\joins.rs");
   if pl_voice_joins_slots.is_empty() {
      pl_voice_joins_slots = locate_plugins::find_location_slots_by_suffix(img, b"voice/joins.rs");
   }
   let mut pl_presence_ops_slots =
      locate_plugins::find_location_slots_by_suffix(img, b"ops\\presence.rs");
   if pl_presence_ops_slots.is_empty() {
      pl_presence_ops_slots =
         locate_plugins::find_location_slots_by_suffix(img, b"ops/presence.rs");
   }
   let mut gpui_div_rs_slots =
      locate_plugins::find_location_slots_by_suffix(img, b"elements\\div.rs");
   if gpui_div_rs_slots.is_empty() {
      gpui_div_rs_slots = locate_plugins::find_location_slots_by_suffix(img, b"elements/div.rs");
   }
   let mut gpui_invalidation_rs_slots =
      locate_plugins::find_location_slots_by_suffix(img, b"window\\discord_invalidation.rs");
   if gpui_invalidation_rs_slots.is_empty() {
      gpui_invalidation_rs_slots =
         locate_plugins::find_location_slots_by_suffix(img, b"window/discord_invalidation.rs");
   }
   let gpui_svg_rs_slots = gpui_location_slots(img, &[b"src", b"elements", b"svg.rs"]);
   let gpui_img_rs_slots = gpui_location_slots(img, &[b"src", b"elements", b"img.rs"]);
   let layout_image_rs_slots =
      crate_location_slots(img, b"mana-gpui", &[b"src", b"media", b"layout_image.rs"]);
   let gpui_taffy_rs_slots = gpui_location_slots(img, &[b"src", b"taffy.rs"]);
   let gpui_text_system_rs_slots = gpui_location_slots(img, &[b"src", b"text_system.rs"]);
   let gpui_backend_rs_slots = gpui_backend_location_slots(img);
   let failed_register_font_vas = rodata_set(img, b"mana-gpui: failed to register a font");
   let pl_select_panic_vas: HashSet<u64> = img
      .find_bytes_in_rodata(b"all branches are disabled and there is no else branch")
      .into_iter()
      .collect();
   let pl_client_anchors = locate_plugins::ClientActionAnchors::collect(img);
   let window_background_anchors = locate_gpui::WindowBackgroundAnchors::collect(img);

   let mut all_targets = HashSet::new();
   all_targets.extend(&access_direct_slots);
   all_targets.extend(&access_struct_slots);
   all_targets.extend(&mana_vas);
   all_targets.extend(&tok_a_vas);
   all_targets.extend(&tok_b_vas);
   all_targets.extend(&tok_c_vas);
   all_targets.extend(&adopt_vas);
   all_targets.extend(&dispatch_vas);
   all_targets.extend(&settings_vas);
   all_targets.extend(&privacy_vas);
   all_targets.extend(&notif_vas);
   all_targets.extend(&logout_vas);
   all_targets.extend(&lang_time_vas);
   all_targets.extend(&devmode_vas);
   all_targets.extend(&a11y_switch_vas);
   all_targets.extend(&upload_logs_vas);
   all_targets.extend(&style_ref_vas);
   all_targets.extend(&justify_vas);
   all_targets.extend(&sidebar_landmark_vas);
   all_targets.extend(&nav_overlay_vas);
   all_targets.extend(&overlay_dialog_vas);
   all_targets.extend(&tooltip_hover_vas);
   all_targets.extend(&fn_can_stream_vas);
   all_targets.extend(&fn_custom_theme_vas);
   all_targets.extend(&fn_premium_locked_vas);
   all_targets.extend(&fn_sticker_ids_vas);
   all_targets.extend(&fn_shared_theme_vas);
   all_targets.extend(&fn_sched_ts_vas);
   all_targets.extend(&fn_edit_url_vas);
   all_targets.extend(&fn_allowed_mentions_vas);
   all_targets.extend(&fn_msg_struct_vas);
   all_targets.extend(&fn_golive_promo_vas);
   all_targets.extend(&fn_typing_url_vas);
   all_targets.extend(&banner_art_vas);
   all_targets.extend(&add_game_select_vas);
   all_targets.extend(&pl_ringtone_vas);
   all_targets.extend(&pl_call_idle_vas);
   all_targets.extend(&pl_presence_vas);
   all_targets.extend(&pl_roles_list_vas);
   all_targets.extend(&pl_typing_dots_vas);
   all_targets.extend(&pl_typing_dots_leaf_vas);
   all_targets.extend(&pl_loading_dyk_vas);
   all_targets.extend(&pl_embed_audio_hidden_vas);
   all_targets.extend(&pl_voice_joins_slots);
   all_targets.extend(locate_plugins::taskbar_badge_anchor_vas(img));
   all_targets.extend(&pl_presence_ops_slots);
   all_targets.extend(&gpui_div_rs_slots);
   all_targets.extend(&gpui_invalidation_rs_slots);
   all_targets.extend(&gpui_svg_rs_slots);
   all_targets.extend(&gpui_img_rs_slots);
   all_targets.extend(&layout_image_rs_slots);
   all_targets.extend(&gpui_taffy_rs_slots);
   all_targets.extend(&gpui_text_system_rs_slots);
   all_targets.extend(&gpui_backend_rs_slots);
   all_targets.extend(&failed_register_font_vas);
   all_targets.extend(&pl_select_panic_vas);
   pl_client_anchors.extend_targets(&mut all_targets);
   window_background_anchors.extend_targets(&mut all_targets);

   let pl_telemetry = locate_plugins::TelemetryAnchors::collect(img);
   all_targets.extend(pl_telemetry.vas());

   let pl_composer = locate_plugins::ComposerHookAnchors::collect(img);
   pl_composer.extend_targets(&mut all_targets);

   let pl_message_gates = locate_plugins::MessageGateAnchors::collect(img);
   pl_message_gates.extend_targets(&mut all_targets);

   let pl_wave3 = locate_plugins::Wave3Anchors::collect(img);
   pl_wave3.extend_targets(&mut all_targets);
   let pl_embed_script = locate_plugins::EmbedScriptAnchors::collect(img);
   pl_embed_script.extend_targets(&mut all_targets);
   let pl_message_page = locate_plugins::MessagePageAnchors::collect(img);
   pl_message_page.extend_targets(&mut all_targets);

   let action_anchors = locate_actions::ActionAnchors::collect(img);
   action_anchors.extend_targets(&mut all_targets);

   let menu_anchors = locate_menus::MenuAnchors::collect(img);
   menu_anchors.extend_targets(&mut all_targets);

   let page_anchors = locate_pages::PageAnchors::collect(img);
   page_anchors.extend_targets(&mut all_targets);
   let sidebar_collapse_anchors = locate_plugins::SidebarCollapseAnchors::collect(img);
   sidebar_collapse_anchors.extend_targets(&mut all_targets);

   let refs = find_code_refs(img, &all_targets);

   let mut gate_direct_funcs = BTreeSet::new();
   let mut gate_struct_funcs = BTreeSet::new();
   let mut mana_funcs = BTreeSet::new();
   let mut tok_hits: BTreeMap<u64, (u64, u8)> = BTreeMap::new();
   let mut adopt_funcs = BTreeSet::new();
   let mut dispatch_funcs = BTreeSet::new();

   for r in &refs {
      let Some(range) = img.find_function(r.insn_va) else {
         continue;
      };
      let rva = img.va_to_rva(range.start);
      if access_direct_slots.contains(&r.target_va) {
         gate_direct_funcs.insert(rva);
      } else if access_struct_slots.contains(&r.target_va) {
         gate_struct_funcs.insert(rva);
      }
      if mana_vas.contains(&r.target_va) {
         mana_funcs.insert(rva);
      }
      let mut bit = 0u8;
      if tok_a_vas.contains(&r.target_va) {
         bit |= 1;
      }
      if tok_b_vas.contains(&r.target_va) {
         bit |= 2;
      }
      if tok_c_vas.contains(&r.target_va) {
         bit |= 4;
      }
      if bit != 0 {
         let entry = tok_hits.entry(range.start).or_insert((range.end, 0));
         entry.1 |= bit;
      }
      if adopt_vas.contains(&r.target_va) {
         adopt_funcs.insert(rva);
      }
      if dispatch_vas.contains(&r.target_va) {
         dispatch_funcs.insert(rva);
      }
   }

   let gate_direct_bool: BTreeSet<u64> = gate_direct_funcs
      .into_iter()
      .filter(|&rva| super::core::is_bool_access_gate(img, rva))
      .collect();
   let gate_struct_bool: BTreeSet<u64> = gate_struct_funcs
      .into_iter()
      .filter(|&rva| super::core::is_bool_access_gate(img, rva))
      .collect();
   let gate_funcs = if gate_direct_bool.is_empty() {
      gate_struct_bool
   } else {
      gate_direct_bool
   };
   let access_gate = if matched_exps.is_empty() {
      Err("no phoenix-app-access experiment strings found".to_owned())
   } else if gate_funcs.is_empty() {
      Err("no code references resolved to access gate functions".to_owned())
   } else {
      Ok(AccessGateSigs {
         evaluator_rvas:      gate_funcs.into_iter().collect(),
         matched_experiments: matched_exps,
      })
   };

   let semantic_candidates: Vec<(u64, u64)> = tok_hits
      .into_iter()
      .filter(|(_, (_, mask))| *mask == 0b111)
      .map(|(s, (e, _))| (s, e))
      .collect();
   let mut semantic_get_rva = None;
   let mut semantic_get_mut_rva = None;
   for &(start, end) in &semantic_candidates {
      if fn_returns_loaded_u32(img, start, end) {
         semantic_get_rva = Some(img.va_to_rva(start));
      } else {
         semantic_get_mut_rva = Some(img.va_to_rva(start));
      }
   }

   let mana_theme = if mana_vas.is_empty() {
      Err("missing mana_gpui::theme::ManaTheme anchor".to_owned())
   } else {
      Ok(build_mana_theme_sigs(
         img,
         &mana_funcs,
         semantic_get_mut_rva,
         semantic_get_rva,
         semantic_candidates.len(),
      ))
   };

   let gateway = if adopt_vas.is_empty() && dispatch_vas.is_empty() {
      Err("missing gateway anchors".to_owned())
   } else {
      Ok(GatewaySigs {
         socket_adopt_rvas:      adopt_funcs.into_iter().collect(),
         dispatch_observer_rvas: dispatch_funcs.into_iter().collect(),
      })
   };

   let settings = locate_settings::locate_settings_from_refs(
      img,
      &settings_vas,
      &privacy_vas,
      &notif_vas,
      &logout_vas,
      &lang_time_vas,
      &nav_overlay_vas,
      &overlay_dialog_vas,
      &sidebar_landmark_vas,
      &refs,
   );

   let theme_p2_anchors = locate_gpui::ThemeP2Anchors {
      svg_rs_slots:             &gpui_svg_rs_slots,
      img_rs_slots:             &gpui_img_rs_slots,
      taffy_rs_slots:           &gpui_taffy_rs_slots,
      text_system_rs_slots:     &gpui_text_system_rs_slots,
      failed_register_font_vas: &failed_register_font_vas,
   };
   let gpui = locate_gpui::locate_gpui_from_refs(
      img,
      &devmode_vas,
      &a11y_switch_vas,
      &upload_logs_vas,
      &style_ref_vas,
      &justify_vas,
      &sidebar_landmark_vas,
      &tooltip_hover_vas,
      &banner_art_vas,
      &add_game_select_vas,
      &gpui_div_rs_slots,
      &gpui_invalidation_rs_slots,
      &gpui_backend_rs_slots,
      &theme_p2_anchors,
      &refs,
   )
   .map(|mut gpui| {
      gpui.window_background = window_background_anchors.locate(img, &refs);
      gpui.img_object_fit = locate_gpui::locate_img_object_fit(img, &layout_image_rs_slots, &refs);
      gpui
   });

   let fake_nitro = locate_fakenitro::locate_fakenitro_from_refs(
      img,
      &fn_can_stream_vas,
      &fn_custom_theme_vas,
      &fn_premium_locked_vas,
      &fn_sticker_ids_vas,
      &fn_shared_theme_vas,
      &fn_sched_ts_vas,
      &fn_edit_url_vas,
      &fn_allowed_mentions_vas,
      &fn_msg_struct_vas,
      &fn_golive_promo_vas,
      &fn_typing_url_vas,
      &refs,
   );

   let dispatch_rvas: &[u64] = gateway
      .as_ref()
      .map(|g| g.dispatch_observer_rvas.as_slice())
      .unwrap_or(&[]);
   let visibility_guards = settings
      .as_ref()
      .map(|s| s.visibility_guards.as_slice())
      .unwrap_or(&[]);
   let is_page_visible_rva = settings.as_ref().ok().and_then(|s| s.is_page_visible_rva);
   let translate_rva = settings.as_ref().ok().and_then(|s| s.translate_rva);
   let plugin_hooks = locate_plugins::locate_plugin_hooks_from_refs(
      img,
      &pl_ringtone_vas,
      &pl_call_idle_vas,
      &pl_presence_vas,
      presence_uses_legacy_sret_anchor,
      &pl_voice_joins_slots,
      &pl_roles_list_vas,
      &pl_typing_dots_vas,
      &pl_typing_dots_leaf_vas,
      &pl_loading_dyk_vas,
      &pl_embed_audio_hidden_vas,
      &pl_presence_ops_slots,
      &pl_select_panic_vas,
      dispatch_rvas,
      visibility_guards,
      is_page_visible_rva,
      translate_rva,
      &pl_client_anchors,
      &refs,
   );

   let app_notify_rva = settings.as_ref().ok().and_then(|s| s.app_notify_rva);
   let ui_tap_sigs = gpui.as_ref().ok().and_then(|g| g.ui_tap.as_ref());
   let fn_sigs_ok = fake_nitro.as_ref().ok();
   let parse_json_value_rva = fn_sigs_ok.and_then(|f| f.parse_json_value_rva);
   let create_message_to_value_rva = fn_sigs_ok.and_then(|f| f.create_message_to_value_rva);
   let sched_message_to_value_rva = fn_sigs_ok.and_then(|f| f.sched_message_to_value_rva);
   let actions = action_anchors.locate_all_actions(
      img,
      &refs,
      app_notify_rva,
      translate_rva,
      ui_tap_sigs.map(|t| t.alloc_rva),
      ui_tap_sigs.map(|t| t.dealloc_rva),
      parse_json_value_rva,
      fn_sigs_ok.and_then(|f| f.trigger_typing_rva),
   );
   let menus = menu_anchors.locate(
      img,
      &refs,
      ui_tap_sigs.map(|t| t.alloc_rva),
      ui_tap_sigs.map(|t| t.dealloc_rva),
   );

   ScanReport {
      schema_version: SCAN_SCHEMA_VERSION,
      format: img.format,
      arch: img.arch,
      base_va: img.base_va,
      text_size: img.text.bytes.len(),
      function_count: img.function_starts.len(),
      access_gate,
      mana_theme,
      gateway,
      settings,
      gpui,
      fake_nitro,
      plugin_hooks: plugin_hooks.map(|mut hooks| {
         hooks.telemetry = locate_plugins::locate_telemetry(img, &pl_telemetry, &refs);
         hooks.composer = pl_composer.locate(img, &refs);
         hooks.message_gates = locate_plugins::locate_message_gates(
            img,
            &pl_message_gates,
            &refs,
            parse_json_value_rva,
            create_message_to_value_rva,
            sched_message_to_value_rva,
         );
         hooks.wave3 = locate_plugins::locate_wave3_with_gpui(
            img,
            &pl_wave3,
            &refs,
            &tooltip_hover_vas,
            &gpui_div_rs_slots,
         );
         hooks.document_script_rva =
            locate_plugins::locate_document_script(img, &pl_embed_script, &refs);
         hooks.message_page = locate_plugins::locate_message_page(img, &pl_message_page, &refs);
         hooks
      }),
      actions,
      menus,
      pages: page_anchors.locate(img, &refs),
      sidebar_collapse: locate_plugins::locate_sidebar_collapse_from_refs(
         img,
         &sidebar_collapse_anchors,
         &refs,
      ),
   }
}

#[cfg(test)]
mod tests {
   use super::gpui_location_slots;
   use crate::image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      Section,
   };

   #[test]
   fn gpui_location_slots_requires_separator_boundary_before_gpui() {
      let cases: &[(&[u8], bool)] = &[
         (b"vendor/mana_gpui/src/text_system.rs", false),
         (b"vendor/mana-gpui/src/text_system.rs", false),
         (b"vendor/gpui/src\\text_system.rs", true),
         (b"/gpui/src/text_system.rs", true),
         (b"\\gpui\\src\\text_system.rs", true),
         (b"gpui/src/text_system.rs", true),
      ];
      let mut rodata = Vec::new();
      let mut data = Vec::new();
      let mut expected = Vec::new();
      let ro_va = 0x2000u64;
      let data_va = 0x3000u64;
      for (path, want) in cases {
         let ptr = ro_va + rodata.len() as u64;
         rodata.extend_from_slice(path);
         let slot = data_va + data.len() as u64;
         data.extend_from_slice(&ptr.to_le_bytes());
         data.extend_from_slice(&(path.len() as u64).to_le_bytes());
         data.extend_from_slice(&10u32.to_le_bytes());
         data.extend_from_slice(&1u32.to_le_bytes());
         if *want {
            expected.push(slot);
         }
      }
      let img = BinaryImage {
         format:          BinaryFormat::Elf,
         arch:            Arch::X64,
         base_va:         0,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         0x1000,
            bytes:      &[0xC3],
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rodata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".data".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts: vec![0x1000],
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let found = gpui_location_slots(&img, &[b"src", b"text_system.rs"]);
      assert_eq!(found, expected.into_iter().collect());
   }

   fn arm64_adrp_add(pc: u64, target: u64, rd: u32) -> [u32; 2] {
      let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
      [
         0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd,
         0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (rd << 5) | rd,
      ]
   }

   fn arm64_bl(pc: u64, target: u64) -> u32 {
      0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)
   }

   fn access_gate_test_image<'a>(
      format: BinaryFormat,
      arch: Arch,
      base: u64,
      text: &'a [u8],
      rodata: &'a [u8],
      data: &'a [u8],
      starts: Vec<u64>,
   ) -> BinaryImage<'a> {
      BinaryImage {
         format,
         arch,
         base_va: base,
         slide: 0,
         text: Section {
            name:       ".text".to_owned(),
            va:         base,
            bytes:      text,
            executable: true,
         },
         rodata: vec![Section {
            name:       ".rodata".to_owned(),
            va:         base + 0x10_0000,
            bytes:      rodata,
            executable: false,
         }],
         data: vec![Section {
            name:       ".data".to_owned(),
            va:         base + 0x20_0000,
            bytes:      data,
            executable: false,
         }],
         function_starts: starts,
         pointer_mode: PointerMode::Direct,
         relocs: Vec::new(),
         build_id: None,
      }
   }

   #[test]
   fn locate_all_and_access_gate_filter_enum_decoys_arm64() {
      let exp = b"2026-11-phoenix-app-access";
      let base = 0x1_0000_1000u64;
      let ro_va = base + 0x10_0000;
      let data_va = base + 0x20_0000;
      let mut rodata = exp.to_vec();
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }
      // Reserve 0x10 bytes before the descriptor slot so `data_va` is the
      // struct header (`slot - 0x10`) and `data_va + 0x10` is the direct slot.
      let mut data = vec![0u8; 0x10];
      let slot_va = data_va + 0x10;
      data.extend_from_slice(&ro_va.to_le_bytes());
      data.extend_from_slice(&(exp.len() as u64).to_le_bytes());

      for target_va in [slot_va, data_va] {
         let mut text = Vec::new();
         let push = |buf: &mut Vec<u8>, ws: &[u32]| {
            for w in ws {
               buf.extend_from_slice(&w.to_le_bytes());
            }
         };
         let decoy_va = base;
         let drop_va = base + 0x20;
         let gate_va = base + 0x30;
         let [a0, a1] = arm64_adrp_add(decoy_va + 4, target_va, 8);
         push(&mut text, &[
            0x5280_0093, // mov w19, #4
            a0,
            a1,
            arm64_bl(decoy_va + 12, drop_va),
            0xAA13_03E0, // mov x0, x19
            0xD65F_03C0, // ret
         ]);
         text.resize(0x20, 0);
         push(&mut text, &[0xD65F_03C0]); // drop: ret
         text.resize(0x30, 0);
         let [g0, g1] = arm64_adrp_add(gate_va, target_va, 8);
         push(&mut text, &[
            g0,
            g1,
            0x5280_0040, // mov w0, #2
            0xD65F_03C0, // ret
         ]);
         let end_va = base + text.len() as u64;
         let img = access_gate_test_image(
            BinaryFormat::MachO,
            Arch::Arm64,
            base,
            &text,
            &rodata,
            &data,
            vec![decoy_va, drop_va, gate_va, end_va],
         );
         let want = vec![gate_va - base];
         let standalone = super::super::locate_access_gate(&img).expect("access gate");
         assert_eq!(standalone.evaluator_rvas, want);
         let report = super::locate_all(&img);
         assert_eq!(
            report
               .access_gate
               .expect("locate_all access gate")
               .evaluator_rvas,
            want
         );
      }
   }

   #[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
   #[test]
   fn locate_all_and_access_gate_filter_enum_decoys_x64() {
      let exp = b"2026-11-phoenix-app-access";
      let base = 0x1_4000_1000u64;
      let ro_va = base + 0x10_0000;
      let data_va = base + 0x20_0000;
      let mut rodata = exp.to_vec();
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }
      let mut data = vec![0u8; 0x10];
      let slot_va = data_va + 0x10;
      data.extend_from_slice(&ro_va.to_le_bytes());
      data.extend_from_slice(&(exp.len() as u64).to_le_bytes());

      let emit_lea = |buf: &mut Vec<u8>, pc: u64, target: u64| {
         let disp = (target as i64 - (pc + 7) as i64) as i32;
         buf.extend_from_slice(&[0x48, 0x8D, 0x0D]); // lea rcx, [rip + disp32]
         buf.extend_from_slice(&disp.to_le_bytes());
      };

      for target_va in [slot_va, data_va] {
         let mut text = Vec::new();
         let decoy_va = base;
         let drop_va = base + 0x20;
         let gate_va = base + 0x30;
         // mov r14d, 4; lea rcx, [rip+target]; call drop; mov rax, r14; ret
         text.extend_from_slice(&[0x41, 0xBE, 0x04, 0x00, 0x00, 0x00]);
         let lea_pc = decoy_va + text.len() as u64;
         emit_lea(&mut text, lea_pc, target_va);
         let call_rel = (drop_va as i64 - (decoy_va + text.len() as u64 + 5) as i64) as i32;
         text.push(0xE8);
         text.extend_from_slice(&call_rel.to_le_bytes());
         text.extend_from_slice(&[0x4C, 0x89, 0xF0, 0xC3]);
         text.resize(0x20, 0x90);
         text.push(0xC3); // drop: ret
         text.resize(0x30, 0x90);
         // lea rcx, [rip+target]; mov eax, 2; ret
         emit_lea(&mut text, gate_va, target_va);
         text.extend_from_slice(&[0xB8, 0x02, 0x00, 0x00, 0x00, 0xC3]);
         let end_va = base + text.len() as u64;
         let img = access_gate_test_image(
            BinaryFormat::Pe,
            Arch::X64,
            base,
            &text,
            &rodata,
            &data,
            vec![decoy_va, drop_va, gate_va, end_va],
         );
         let want = vec![gate_va - base];
         let standalone = super::super::locate_access_gate(&img).expect("x64 access gate");
         assert_eq!(standalone.evaluator_rvas, want);
         let report = super::locate_all(&img);
         assert_eq!(
            report
               .access_gate
               .expect("locate_all x64 access gate")
               .evaluator_rvas,
            want
         );
      }
   }

   #[test]
   fn locate_all_resolves_settings_section_without_privacy_loading() {
      let base = 0x1_0000_1000u64;
      let ro_va = base + 0x10_0000;
      let billing = b"billing-loading\0";
      let notif = b"notifications-loading\0";
      let mut rodata = billing.to_vec();
      let notif_off = rodata.len();
      rodata.extend_from_slice(notif);

      let mut text = Vec::new();
      let [b0, b1] = arm64_adrp_add(base, ro_va, 8);
      let [n0, n1] = arm64_adrp_add(base + 8, ro_va + notif_off as u64, 9);
      for w in [
         b0,
         b1,
         n0,
         n1,
         0x394F_22C8, // ldrb w8, [x22, #0x3c8]
         0xD65F_03C0, // ret
      ] {
         text.extend_from_slice(&w.to_le_bytes());
      }
      let end_va = base + text.len() as u64;
      let img = access_gate_test_image(
         BinaryFormat::MachO,
         Arch::Arm64,
         base,
         &text,
         &rodata,
         &[],
         vec![base, end_va],
      );
      let report = super::locate_all(&img);
      let settings = report
         .settings
         .expect("settings resolved without privacy-loading");
      assert_eq!(settings.section_rva, Some(0));
      assert_eq!(settings.page_offset, Some(0x3C8));
   }

   #[test]
   fn gpui_backend_location_slots_matches_leyline_and_mana_html_separators() {
      let cases: &[(&[u8], bool)] = &[
         (b"desktop/leyline/src/gpui_backend.rs", true),
         (b"desktop/leyline/src\\gpui_backend.rs", true),
         (b"desktop\\leyline\\src\\gpui_backend.rs", true),
         (b"desktop/mana-html/src/gpui_backend.rs", true),
         (b"desktop/mana-html/src\\gpui_backend.rs", true),
         (b"leyline/src/gpui_backend.rs", true),
         (b"desktop/not_leyline/src/gpui_backend.rs", false),
         (b"desktop/mana_html/src/gpui_backend.rs", false),
      ];
      let mut rodata = Vec::new();
      let mut data = Vec::new();
      let mut expected = Vec::new();
      let ro_va = 0x2000u64;
      let data_va = 0x3000u64;
      for (path, want) in cases {
         let ptr = ro_va + rodata.len() as u64;
         rodata.extend_from_slice(path);
         let slot = data_va + data.len() as u64;
         data.extend_from_slice(&ptr.to_le_bytes());
         data.extend_from_slice(&(path.len() as u64).to_le_bytes());
         data.extend_from_slice(&10936u32.to_le_bytes());
         data.extend_from_slice(&1u32.to_le_bytes());
         if *want {
            expected.push(slot);
         }
      }
      let img = BinaryImage {
         format:          BinaryFormat::Elf,
         arch:            Arch::X64,
         base_va:         0,
         slide:           0,
         text:            Section {
            name:       ".text".to_owned(),
            va:         0x1000,
            bytes:      &[0xC3],
            executable: true,
         },
         rodata:          vec![Section {
            name:       ".rodata".to_owned(),
            va:         ro_va,
            bytes:      &rodata,
            executable: false,
         }],
         data:            vec![Section {
            name:       ".data".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts: vec![0x1000],
         pointer_mode:    PointerMode::Direct,
         relocs:          Vec::new(),
         build_id:        None,
      };
      let found = super::gpui_backend_location_slots(&img);
      assert_eq!(found, expected.into_iter().collect());
   }
}
