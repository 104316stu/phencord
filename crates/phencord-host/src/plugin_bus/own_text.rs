//! Keeps incoming plugins from changing text the user can send back.

/// Runs the incoming plugins, then undoes their changes to text Discord can
/// send back.
///
/// The edit box of an own message is filled from the stored `content` (Windows
/// 0x6e6f36e -> 0x6cb4e39 -> 0x6c22990 -> 0xa4d0d70) and sent as it stands, so
/// plugins may change `content` only on messages known to come from another
/// user: the author is known and none of the signed-in accounts (`own`).
/// An unknown author, or no account known yet, keeps the original text. The
/// same applies to a `referenced_message` that was already in the payload.
/// `FakeNitro` runs before this and has its own inverse on the edit path.
pub(super) fn run_keeping_own_text(
   msg: &mut serde_json::Value,
   own: &[u64],
   run: impl FnOnce(&mut serde_json::Value) -> bool,
) -> bool {
   let top = SentText::of(msg);
   let reply = msg
      .get("referenced_message")
      .filter(|r| r.is_object())
      .map(SentText::of);
   if !run(msg) {
      return false;
   }
   top.restore_unless_foreign(msg, own);
   if let (Some(saved), Some(r)) = (reply, msg.get_mut("referenced_message")) {
      saved.restore_unless_foreign(r, own);
   }
   true
}

struct SentText {
   author:  Option<u64>,
   content: Option<serde_json::Value>,
}

impl SentText {
   fn of(msg: &serde_json::Value) -> Self {
      let id = msg.get("author").and_then(|a| a.get("id"));
      Self {
         author:  id.and_then(|v| {
            v.as_str()
               .and_then(|s| s.parse().ok())
               .or_else(|| v.as_u64())
         }),
         content: msg.get("content").cloned(),
      }
   }

   fn restore_unless_foreign(self, msg: &mut serde_json::Value, own: &[u64]) {
      if self
         .author
         .is_some_and(|a| !own.is_empty() && !own.contains(&a))
      {
         return;
      }
      let Some(obj) = msg.as_object_mut() else {
         return;
      };
      match self.content {
         Some(c) => {
            obj.insert("content".to_owned(), c);
         },
         None => {
            obj.remove("content");
         },
      }
   }
}
