//! Makes the next message a reply.

#![forbid(unsafe_code)]

use phencord_sdk::json_id_str;
use serde_json::{
   Value,
   json,
};

use crate::decode::CachedMessageMeta;

/// `payload_json` as a reply to `to`, `None` when the message goes to another
/// channel or is a reply already.
pub(crate) fn reply_to(
   payload_json: &str,
   to: &CachedMessageMeta,
   active_channel: Option<&str>,
) -> Option<String> {
   let mut payload: Value = serde_json::from_str(payload_json).ok()?;
   let message = payload.as_object_mut()?;
   let channel_id = to.channel_id.to_string();
   let channel = json_id_str(message.get("channel_id"))
      .or_else(|| active_channel.filter(|s| !s.is_empty()).map(str::to_owned));
   let elsewhere = channel.is_some_and(|id| id != channel_id);
   let answers = message
      .get("message_reference")
      .is_some_and(|r| !r.is_null());
   if elsewhere || answers {
      return None;
   }
   message.insert(
      "message_reference".to_owned(),
      json!({ "channel_id": channel_id, "message_id": to.message_id.to_string() }),
   );
   serde_json::to_string(&payload).ok()
}
