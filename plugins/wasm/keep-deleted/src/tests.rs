//! Unit tests for `KeepDeleted`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   UiNodeSnapshot,
   testing::TestHarnessV2,
};

use crate::{
   KeepDeleted,
   MAX_DELETED,
};

fn row(id: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(id.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        1,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
}

fn delete(h: &mut TestHarnessV2<KeepDeleted>, payload: &str) {
   h.dispatch_gateway(&GatewayEvent {
      name:            "MESSAGE_DELETE".to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   });
}

#[test]
fn marks_only_deleted_rows() {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.enable().unwrap();
   delete(&mut h, r#"{"id":"100000000000000001","channel_id":"2"}"#);
   delete(&mut h, "[]");
   assert_eq!(
      h.dispatch_ui(&row("message-row-100000000000000001")).len(),
      1
   );
   assert_eq!(
      h.dispatch_ui(&row("message-row-100000000000000001-0"))
         .len(),
      1
   );
   assert!(
      h.dispatch_ui(&row("message-row-100000000000000002"))
         .is_empty()
   );
   assert!(h.dispatch_ui(&row("message-row-")).is_empty());
   let mut message = row("msg");
   message.automation_id = Some("chat-messages-2-100000000000000001".to_owned());
   assert_eq!(h.dispatch_ui(&message).len(), 1);
   message.automation_id = Some("chat-messages-100000000000000001-2".to_owned());
   assert!(h.dispatch_ui(&message).is_empty(), "the channel is not it");
   assert!(h.dispatch_ui(&row("chat-messages-section")).is_empty());
   h.disable();
   h.enable().unwrap();
   assert!(
      h.dispatch_ui(&row("message-row-100000000000000001"))
         .is_empty(),
      "off forgets everything"
   );
}

#[test]
fn memory_is_bounded() {
   let mut h = TestHarnessV2::<KeepDeleted>::new();
   h.enable().unwrap();
   for id in 1..=(MAX_DELETED + 1) {
      delete(&mut h, &format!(r#"{{"id":"{id}"}}"#));
   }
   assert!(h.dispatch_ui(&row("message-row-1")).is_empty());
   assert_eq!(h.dispatch_ui(&row("message-row-2")).len(), 1);
}
