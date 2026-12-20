//! Conversion and IPC dispatch helpers for ABI v2 `CustomRPC` and
//! `MusicRichPresence` snapshots.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2_system::{
   CustomRpcSnapshot,
   MusicRpcSnapshot,
};
use serde_json::{
   Map,
   Value,
   json,
};

fn to_ipc_custom_rpc(snap: &CustomRpcSnapshot) -> crate::rpc_ipc::CustomRpcSnapshot {
   let mut activity = Map::new();
   activity.insert(
      "application_id".to_owned(),
      Value::String(snap.app_id.clone()),
   );
   if !snap.app_name.is_empty() {
      activity.insert("name".to_owned(), Value::String(snap.app_name.clone()));
   }
   activity.insert("type".to_owned(), Value::from(snap.activity_type));
   if let Some(ref d) = snap.details {
      activity.insert("details".to_owned(), Value::String(d.clone()));
   }
   if let Some(ref s) = snap.state {
      activity.insert("state".to_owned(), Value::String(s.clone()));
   }
   let mut ts = Map::new();
   if let Some(start) = snap.start_timestamp_ms {
      ts.insert("start".to_owned(), Value::from(start));
   }
   if let Some(end) = snap.end_timestamp_ms {
      ts.insert("end".to_owned(), Value::from(end));
   }
   if !ts.is_empty() {
      activity.insert("timestamps".to_owned(), Value::Object(ts));
   }
   let mut assets = Map::new();
   if let Some(ref k) = snap.large_image_key {
      assets.insert("large_image".to_owned(), Value::String(k.clone()));
   }
   if let Some(ref t) = snap.large_image_text {
      assets.insert("large_text".to_owned(), Value::String(t.clone()));
   }
   if let Some(ref k) = snap.small_image_key {
      assets.insert("small_image".to_owned(), Value::String(k.clone()));
   }
   if let Some(ref t) = snap.small_image_text {
      assets.insert("small_text".to_owned(), Value::String(t.clone()));
   }
   if !assets.is_empty() {
      activity.insert("assets".to_owned(), Value::Object(assets));
   }
   if !snap.buttons.is_empty() {
      let labels: Vec<Value> = snap
         .buttons
         .iter()
         .map(|b| Value::String(b.label.clone()))
         .collect();
      let urls: Vec<Value> = snap
         .buttons
         .iter()
         .map(|b| Value::String(b.url.clone()))
         .collect();
      activity.insert("buttons".to_owned(), Value::Array(labels));
      activity.insert("metadata".to_owned(), json!({ "button_urls": urls }));
   }
   crate::rpc_ipc::CustomRpcSnapshot {
      active:   true,
      app_id:   snap.app_id.clone(),
      activity: Some(Value::Object(activity)),
   }
}

fn to_ipc_music_rpc(
   snap: &MusicRpcSnapshot,
) -> (
   crate::rpc_ipc::MusicRpcSnapshot,
   crate::rpc_ipc::MusicTypedConfig,
) {
   let ipc = crate::rpc_ipc::MusicRpcSnapshot {
      active:           !snap.username.trim().is_empty(),
      backend:          snap.provider.clone(),
      username:         snap.username.clone(),
      api_key:          snap.api_key.clone().unwrap_or_default(),
      custom_endpoint:  snap.api_base.clone().unwrap_or_default(),
      app_id:           "1108588077900898414".to_owned(),
      hide_when_paused: snap.hide_when_paused,
      settings:         None,
   };
   let typed = crate::rpc_ipc::MusicTypedConfig {
      provider:             snap.provider.clone(),
      username:             snap.username.clone(),
      api_base:             snap.api_base.clone(),
      share_username:       snap.share_username,
      clickable_links:      snap.clickable_links,
      status_display_type:  snap.status_display_type,
      name_format:          snap.name_format,
      missing_art:          snap.missing_art,
      show_logo:            snap.show_logo,
      show_album_cover:     snap.show_album_cover,
      app_name:             snap.app_name.clone(),
      activity_type:        snap.activity_type,
      hide_when_paused:     snap.hide_when_paused,
      show_timestamps:      snap.show_timestamps,
      use_listening_status: snap.use_listening_status,
   };
   (ipc, typed)
}

pub(super) fn push_custom_rpc(next: Option<&CustomRpcSnapshot>) {
   #[cfg(not(test))]
   crate::rpc_ipc::update_custom_rpc(next.map_or_else(
      crate::rpc_ipc::CustomRpcSnapshot::default,
      to_ipc_custom_rpc,
   ));
   #[cfg(test)]
   let _ = next.map(to_ipc_custom_rpc);
}

pub(super) fn push_music_rpc(next: Option<&MusicRpcSnapshot>) {
   #[cfg(not(test))]
   match next {
      Some(s) => {
         let (ipc, typed) = to_ipc_music_rpc(s);
         crate::rpc_ipc::update_music_rpc_typed(ipc, typed);
      },
      None => crate::rpc_ipc::update_music_rpc(crate::rpc_ipc::MusicRpcSnapshot::default()),
   }
   #[cfg(test)]
   let _ = next.map(to_ipc_music_rpc);
}
