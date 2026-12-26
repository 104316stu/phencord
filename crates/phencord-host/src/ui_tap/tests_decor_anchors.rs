//! Unit tests for `2.0.101686` GPUI decoration anchors, `IdOrAutomation*` /
//! `AutomationPrefix` deduped matching, `ancestor_infos`, and
//! `ancestor_message_id` / `ancestor_member_id` (with legacy `2.0.101081`
//! fallbacks).

use std::{
   ptr,
   sync::Arc,
};

use super::{
   TapSyms,
   anchors,
   node::{
      self,
      AncestorInfo,
      UiNode,
   },
   raw::IdPath,
   table::{
      Hit,
      Names,
      Table,
   },
   text::{
      TextContext,
      UiText,
   },
};
use crate::plugins::{
   UiPlugin,
   api::UiTarget,
};

const MODEL_RUNS_PTR_OFF: usize = 8;
const MODEL_RUNS_LEN_OFF: usize = 0x10;
const MODEL_TEXT_OFF: usize = 0x18;

unsafe extern "C" fn no_inter(_: *mut u8) -> *mut u8 {
   ptr::null_mut()
}

static SYMS: TapSyms = TapSyms {
   div_layout:          0,
   text_model:          None,
   div_interactivity:   no_inter,
   element_id_off:      0,
   style_off:           0,
   automation_id_off:   Some(0x28),
   display_off:         None,
   background_off:      None,
   mouse_down_vec_off:  None,
   mouse_up_vec_off:    None,
   click_vec_off:       None,
   aux_click_vec_off:   None,
   app_propagate_off:   None,
   hitbox_is_hovered:   None,
   window_id_stack_off: None,
   occlude_off:         None,
   style_offsets:       None,
   hover_style_off:     None,
   style_alloc_size:    None,
};

fn static_shared(s: &str) -> [u64; 3] {
   [0x18u64, s.as_ptr() as u64, s.len() as u64]
}

fn make_inter(
   id_name: Option<&str>,
   id_number: Option<u64>,
   automation: Option<&str>,
   label: Option<&str>,
) -> [u8; 0x60] {
   let mut buf = [0u8; 0x60];
   buf[0] = 0xFF;
   buf[0x28] = 0xFF;
   buf[0x40] = 0xFF;
   // SAFETY: `buf` is 0x60 bytes; writes stay inside `+0x00..+0x58`.
   unsafe {
      if let Some(name) = id_name {
         let words = buf.as_mut_ptr().cast::<u64>();
         let ss = static_shared(name);
         if let Some(num) = id_number {
            words.write_unaligned(5);
            words.add(1).write_unaligned(num);
            for (k, w) in ss.into_iter().enumerate() {
               words.add(2 + k).write_unaligned(w);
            }
         } else {
            words.write_unaligned(2);
            for (k, w) in ss.into_iter().enumerate() {
               words.add(1 + k).write_unaligned(w);
            }
         }
      }
      if let Some(auto) = automation {
         let words = buf.as_mut_ptr().add(0x28).cast::<u64>();
         for (k, w) in static_shared(auto).into_iter().enumerate() {
            words.add(k).write_unaligned(w);
         }
      }
      if let Some(lbl) = label {
         let words = buf.as_mut_ptr().add(0x40).cast::<u64>();
         for (k, w) in static_shared(lbl).into_iter().enumerate() {
            words.add(k).write_unaligned(w);
         }
      }
   }
   buf
}

fn build_id_path_buf(entries: &[(&str, Option<u64>)]) -> Vec<u64> {
   let mut buf = vec![0u64; 2 + entries.len() * 5];
   for (idx, &(name, num)) in entries.iter().enumerate() {
      let at = 2 + idx * 5;
      let ss = static_shared(name);
      if let Some(n) = num {
         buf[at] = 5;
         buf[at + 1] = n;
         buf[at + 2..at + 5].copy_from_slice(&ss);
      } else {
         buf[at] = 2;
         buf[at + 1..at + 4].copy_from_slice(&ss);
      }
   }
   buf
}

fn names<'a>(id: Option<&'a str>, automation: Option<&'a str>) -> Names<'a> {
   Names {
      id,
      automation,
      label: None,
   }
}

#[test]
fn parses_verified_prefixed_snowflakes_and_dual_suffixes() {
   assert_eq!(
      anchors::parse_prefixed_snowflake("message-row-1300000000000000001", "message-row-"),
      Some(1_300_000_000_000_000_001)
   );
   assert_eq!(
      anchors::parse_prefixed_snowflake("member-row-42-0", "member-row-"),
      Some(42)
   );
   // `member-row-host-*` must not parse as a member snowflake.
   assert_eq!(
      anchors::parse_prefixed_snowflake("member-row-host-123-4", "member-row-"),
      None
   );
   assert_eq!(
      anchors::parse_prefixed_snowflake("member-row-0", "member-row-"),
      None
   );
   assert_eq!(
      anchors::parse_prefixed_snowflake("message-row-abc", "message-row-"),
      None
   );
   assert_eq!(
      anchors::parse_dual_u64_suffix("member-row-host-123-4", anchors::MEMBER_ROW_HOST_PREFIX),
      Some((123, 4))
   );
   assert_eq!(
      anchors::parse_dual_u64_suffix("member-row-42-0", anchors::MEMBER_ROW_PREFIX),
      Some((42, 0))
   );
   assert_eq!(
      anchors::parse_dual_u64_suffix("rail-dm-11-22", anchors::RAIL_DM_PREFIX),
      Some((11, 22))
   );
   assert_eq!(
      anchors::parse_dual_u64_suffix("rail-dm-0-22", anchors::RAIL_DM_PREFIX),
      None
   );
   assert!(anchors::is_member_row_anchor(Some("member"), None));
   assert!(anchors::is_member_row_anchor(None, Some("member-row")));
   assert!(anchors::is_member_row_anchor(None, Some("member-row-42-1")));
   assert!(!anchors::is_member_row_anchor(
      Some("member-row-host-123-4"),
      Some("member-row-host-123-4")
   ));
}

#[test]
fn dual_slot_targets_deduplicate_and_automation_prefix_matches() {
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "decor",
      targets:     &[
         anchors::TARGET_ACCOUNT_ROW,
         anchors::TARGET_RTC_PANEL,
         UiTarget::IdOrAutomation(anchors::PB_ROLES_LIST),
         anchors::TARGET_MESSAGE_ROW,
         anchors::TARGET_RAIL_DM,
         UiTarget::AutomationPrefix("auto-only-"),
      ],
      text_scopes: &[anchors::TARGET_MESSAGE_ROW, anchors::TARGET_MEMBER_ROW],
   }];
   let table = Table::new(plugins, Arc::default());
   let mut out = Vec::new();

   // Dual-slot exact nodes (`account-row`, `rtc-panel`, `pb-roles-list`) emit
   // exactly ONE `Hit` directly from `Index::find` (no post-hoc dedup needed).
   for (slot_idx, key) in [
      (0usize, anchors::ACCOUNT_ROW),
      (1, anchors::RTC_PANEL),
      (2, anchors::PB_ROLES_LIST),
   ] {
      out.clear();
      table.direct.find(names(Some(key), Some(key)), &mut out);
      assert_eq!(out, [Hit {
         slot:   0,
         target: slot_idx,
      }]);

      out.clear();
      table.direct.find(names(None, Some(key)), &mut out);
      assert_eq!(out, [Hit {
         slot:   0,
         target: slot_idx,
      }]);
   }

   // `message-row-*` and `rail-dm-*` match via automation_id alone and emit
   // exactly ONE `Hit` even when both slots match with different strings.
   out.clear();
   table.direct.find(
      names(None, Some("message-row-1300000000000000001")),
      &mut out,
   );
   assert_eq!(out, [Hit {
      slot:   0,
      target: 3,
   }]);
   out.clear();
   table.direct.find(
      names(Some("message-row-111"), Some("message-row-222")),
      &mut out,
   );
   assert_eq!(out, [Hit {
      slot:   0,
      target: 3,
   }]);

   out.clear();
   table
      .direct
      .find(names(None, Some("rail-dm-11-22")), &mut out);
   assert_eq!(out, [Hit {
      slot:   0,
      target: 4,
   }]);

   // `AutomationPrefix` matches automation slot only, never element_id.
   out.clear();
   table
      .direct
      .find(names(Some("auto-only-1"), None), &mut out);
   assert!(out.is_empty());
   table
      .direct
      .find(names(None, Some("auto-only-1")), &mut out);
   assert_eq!(out, [Hit {
      slot:   0,
      target: 5,
   }]);

   // Text scopes inherit `IdOrAutomationPrefix`.
   let mut scratch = Vec::new();
   assert_eq!(
      table.scope_mask(names(None, Some("message-row-999")), &mut scratch),
      1
   );
   assert_eq!(
      table.scope_mask(names(None, Some("member-row-42-0")), &mut scratch),
      1
   );

   // `node::matches` stays consistent with `Index::find`.
   assert!(node::matches(
      UiTarget::AutomationPrefix("auto-"),
      None,
      Some("auto-1"),
      None
   ));
   assert!(node::matches(
      anchors::TARGET_ACCOUNT_ROW,
      None,
      Some("account-row"),
      None
   ));
   assert!(node::matches(
      anchors::TARGET_MESSAGE_ROW,
      None,
      Some("message-row-55"),
      None
   ));
}

#[test]
fn node_and_text_resolve_ancestor_infos_message_id_member_id_and_legacy_fallback() {
   let mut div = [0u8; 0x90];
   let mut self_inter = make_inter(Some("hover-bar"), None, None, None);
   let mut msg_auto = make_inter(
      None,
      None,
      Some("message-row-1300000000000000009"),
      Some("msg-lbl"),
   );
   let mut member_host = make_inter(
      Some("member-row-host-10-2"),
      None,
      Some("member-row-host-10-2"),
      None,
   );
   let mut member_row = make_inter(None, None, Some("member-row-1300000000000000077-1"), None);
   let ancestors = [
      msg_auto.as_mut_ptr(),
      member_host.as_mut_ptr(),
      member_row.as_mut_ptr(),
   ];

   // SAFETY: All fake buffers live across the scope of `UiNode`.
   let ui_node = unsafe {
      UiNode::new(
         div.as_mut_ptr(),
         self_inter.as_mut_ptr(),
         anchors::TARGET_MESSAGE_ROW,
         1,
         &SYMS,
         &ancestors,
         None,
         None,
      )
   };
   let infos: Vec<AncestorInfo<'_>> = ui_node.ancestor_infos().collect();
   assert_eq!(infos.len(), 3);
   assert_eq!(infos[0], AncestorInfo {
      id_name:       None,
      id_number:     None,
      automation_id: Some("message-row-1300000000000000009"),
      label:         Some("msg-lbl"),
   });
   assert_eq!(
      ui_node.ancestor_automation_id("message-row-"),
      Some("message-row-1300000000000000009")
   );
   assert_eq!(
      ui_node.ancestor_message_id(),
      Some(1_300_000_000_000_000_009)
   );
   // Skips `member-row-host-10-2` and resolves
   // `member-row-1300000000000000077-1`.
   assert_eq!(
      ui_node.ancestor_member_id(),
      Some(1_300_000_000_000_000_077)
   );

   // Legacy `2.0.101081` `ElementId::NamedInteger("msg", id)` and `"member"`
   // fallbacks still resolve on both `UiNode` and `UiText`.
   let path_buf = build_id_path_buf(&[("member", Some(700)), ("msg", Some(800))]);
   let gid = [path_buf.as_ptr() as u64, 2u64];
   // SAFETY: `gid` points to live `path_buf` matching `IdPath` layout.
   let legacy_path = unsafe { IdPath::read(gid.as_ptr().cast()) };

   let legacy_node =
      // SAFETY: All fake buffers live across the call.
      unsafe {
         UiNode::new(
            div.as_mut_ptr(),
            self_inter.as_mut_ptr(),
            UiTarget::Id("msg"),
            1,
            &SYMS,
            &[],
            None,
            legacy_path,
         )
      };
   assert_eq!(legacy_node.ancestor_message_id(), Some(800));
   assert_eq!(legacy_node.ancestor_member_id(), Some(700));

   let mut run = [0u8; 0x90];
   let mut model = [0u8; 0x100];
   model[MODEL_RUNS_PTR_OFF..MODEL_RUNS_PTR_OFF + 8]
      .copy_from_slice(&(run.as_mut_ptr() as usize).to_ne_bytes());
   model[MODEL_RUNS_LEN_OFF..MODEL_RUNS_LEN_OFF + 8].copy_from_slice(&1usize.to_ne_bytes());
   let ss = static_shared("alice");
   for (k, w) in ss.into_iter().enumerate() {
      let at = MODEL_TEXT_OFF + k * 8;
      model[at..at + 8].copy_from_slice(&w.to_ne_bytes());
   }
   // SAFETY: All fake buffers live across `ui_text`.
   let ui_text = unsafe {
      UiText::new(
         model.as_mut_ptr(),
         &SYMS,
         &ancestors,
         legacy_path,
         TextContext::default(),
      )
   };
   assert_eq!(ui_text.ancestor_infos().count(), 3);
   // Nearest `automation_id` `message-row-...` wins over outer legacy
   // `msg#800`.
   assert_eq!(
      ui_text.ancestor_message_id(),
      Some(1_300_000_000_000_000_009)
   );
   assert_eq!(
      ui_text.ancestor_member_id(),
      Some(1_300_000_000_000_000_077)
   );

   // Dotted `chat-row-<id>.<child>` fallback parses cleanly and
   // `IdOrAutomationPrefix(MESSAGE_CONTENT_PREFIX)` matches automation-only
   // ancestors.
   assert_eq!(
      anchors::parse_prefixed_snowflake(
         "chat-row-140000000000000011.3.0.0.0.0.ktext-0.1",
         anchors::CHAT_ROW_PREFIX,
      ),
      Some(140_000_000_000_000_011)
   );
   // Only what stands in a line of text is a word.
   assert!(anchors::is_word("chat-row-42.2.0.0.0.r1"));
   assert!(anchors::is_word("chat-row-42.2.0.0.kembed-0.1.0.r12"));
   for other in [
      "chat-row-42",
      "chat-row-42.3.0.ktext-0.1",
      "chat-row-42.r",
      "row-42.1.r0",
   ] {
      assert!(!anchors::is_word(other), "{other}");
   }
   let mut msg_content_auto =
      make_inter(None, None, Some("message-content-140000000000000011"), None);
   let content_ancestors = [msg_content_auto.as_mut_ptr()];
   // SAFETY: Synthetic buffers live across `content_node`.
   let content_node = unsafe {
      UiNode::new(
         div.as_mut_ptr(),
         self_inter.as_mut_ptr(),
         anchors::TARGET_MESSAGE_ROW,
         1,
         &SYMS,
         &content_ancestors,
         None,
         None,
      )
   };
   assert!(content_node.has_ancestor(UiTarget::IdOrAutomationPrefix(
      anchors::MESSAGE_CONTENT_PREFIX
   )));
}
