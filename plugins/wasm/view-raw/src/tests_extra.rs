//! Additional tests for `viewRaw`: copy error handling, 256 KiB cap, dotted
//! chat-row, and snowflakes.

use phencord_sdk::{
   Cx,
   CxV2,
   HostError,
   MenuKind,
   MenuTarget,
   Plugin,
   PluginV2,
   StoreSnapshotEntry,
   ToastKind,
   UiAncestorInfo,
   UiNodeSnapshot,
};
use serde_json::json;

use super::MockRawHost;
use crate::ViewRaw;

#[test]
fn handles_dotted_chat_row_copy_failures_oversized_snapshot_and_short_snowflakes() {
   let mut host = MockRawHost::default();
   let mut p = ViewRaw::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let mid = 140_000_000_000_000_011u64;
   let msg = json!({ "id": mid.to_string(), "content": "dotted" }).to_string();
   let _ = p.on_incoming_message(&mut Cx::new(&mut host), &msg);

   let ops = p.on_ui(&mut CxV2::new(&mut host), &UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            None,
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        3,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       None,
         id_number:     None,
         automation_id: Some(format!("chat-row-{mid}.3.0.0.0.0.ktext-0.1")),
         label:         None,
      }],
   });
   assert_eq!(ops.len(), 1);

   // Invalid short snowflake rejected before StoreQuery.
   let bad_guild = MenuTarget {
      kind:       MenuKind::Guild,
      guild_id:   Some("1001".to_owned()),
      channel_id: None,
      message_id: None,
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   assert!(
      p.build_menu_items(&mut CxV2::new(&mut host), &bad_guild)
         .is_empty()
   );
   p.on_menu_click(
      &mut CxV2::new(&mut host),
      "phencord-view-raw-guild",
      &bad_guild,
   );
   assert!(host.store_reads.is_empty());

   // copy_text error must emit Failure toast, never Success.
   host.copy_ok = Some(Err(HostError::LimitExceeded));
   p.copy_cached_message(&mut CxV2::new(&mut host), &mid.to_string());
   assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));

   host.toasts.clear();
   host.copy_ok = Some(Ok(false));
   p.copy_cached_message(&mut CxV2::new(&mut host), &mid.to_string());
   assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));

   // Oversized store snapshot (> 256 KiB pretty JSON) emits Failure toast
   // before copy_text.
   host.toasts.clear();
   host.copy_ok = None;
   let good_guild = MenuTarget {
      guild_id: Some("110000000000001001".to_owned()),
      ..bad_guild
   };
   p.on_menu_click(
      &mut CxV2::new(&mut host),
      "phencord-view-raw-guild",
      &good_guild,
   );
   let (req, _) = host.store_reads.pop().unwrap();
   let huge = json!({ "id": "110000000000001001", "blob": "A".repeat(260 * 1024) }).to_string();
   p.on_store_response(
      &mut CxV2::new(&mut host),
      req,
      Ok(&[StoreSnapshotEntry {
         query_index:   0,
         found:         true,
         snapshot_json: Some(huge),
      }]),
   );
   assert!(host.clipboard.is_empty());
   assert!(matches!(host.toasts.as_slice(), [(_, ToastKind::Failure)]));
}
