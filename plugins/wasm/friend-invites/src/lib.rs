//! WASM `@0.2.0` port of `FriendInvites` (`friendInvites`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod decode;

use std::collections::{
   BTreeMap,
   VecDeque,
};

use decode::{
   FriendInvite,
   FriendInviteCmd,
   MAX_PARSED_INVITES,
   OutgoingMessagePayload,
   clamp_utf8,
   is_valid_invite_code,
   parse_command,
   parse_invite_list,
   parse_invite_object,
};
use phencord_sdk::{
   Cx,
   CxV2,
   HostError,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestResponse,
   RestRoute,
   ToastKind,
   Verdict,
};

pub const MAX_TOAST_BYTES: usize = 256;
/// What surely fits into the two lines that Discord shows of a toast.
const TOAST_CHARS: usize = 60;
const MAX_CONCURRENT_REVOKES: usize = 3;
const MAX_PENDING_OPS: usize = 16;

#[derive(Clone, Debug)]
enum PendingOp {
   Create,
   List,
   ListForRevokeAll,
   RevokeOne(String),
   RevokeBatchItem,
}

#[derive(Clone, Debug, Default)]
struct RevokeBatchState {
   ok:        usize,
   fail:      usize,
   in_flight: usize,
}

#[phencord_sdk::plugin_v2(
    id = "friendInvites",
    name = "FriendInvites",
    description = "Makes, lists and cancels friend invite links. Type /friendinvite create, view or revoke in the message box.",
    authors = ["aerosstube"],
    tags = ["Friends", "Commands"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, Notifications],
    needs_v2 = [DiscordRestRead, DiscordRestWrite, ClipboardWrite],
    hooks = [OutgoingMessage, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct FriendInvites {
   enabled:      bool,
   pending:      BTreeMap<u64, PendingOp>,
   revoke_queue: VecDeque<String>,
   revoke_batch: Option<RevokeBatchState>,
}

impl FriendInvites {
   pub fn format_invite_link(code: &str) -> Option<String> {
      is_valid_invite_code(code).then(|| format!("https://discord.gg/{code}"))
   }

   fn toast(&self, cx: &mut CxV2<'_, NoSettings>, body: &str, kind: ToastKind) {
      let _ = cx
         .system()
         .show_typed_toast(&clamp_utf8(body, MAX_TOAST_BYTES), kind);
   }

   fn send_op(&mut self, cx: &mut CxV2<'_, NoSettings>, route: &RestRoute, op: PendingOp) {
      if self.pending.len() >= MAX_PENDING_OPS {
         self.toast(
            cx,
            "Too many friend invite requests in flight",
            ToastKind::Warning,
         );
         return;
      }
      match cx.rest().rest_send(route) {
         Ok(req_id) => {
            self.pending.insert(req_id, op);
         },
         Err(HostError::LimitExceeded) => {
            self.toast(cx, "Rate limited; try again shortly", ToastKind::Warning);
         },
         Err(_) => {
            self.toast(cx, "Friend invite request failed", ToastKind::Failure);
         },
      }
   }

   fn pump_revoke_queue(&mut self, cx: &mut CxV2<'_, NoSettings>) {
      loop {
         let can_send = self
            .revoke_batch
            .as_ref()
            .is_some_and(|b| b.in_flight < MAX_CONCURRENT_REVOKES)
            && self.pending.len() < MAX_PENDING_OPS;
         if !can_send {
            break;
         }
         let Some(code) = self.revoke_queue.pop_front() else {
            break;
         };
         match cx.rest().rest_send(&RestRoute::RevokeFriendInvite(code)) {
            Ok(req_id) => {
               self.pending.insert(req_id, PendingOp::RevokeBatchItem);
               if let Some(batch) = self.revoke_batch.as_mut() {
                  batch.in_flight = batch.in_flight.saturating_add(1);
               }
            },
            Err(_) => {
               if let Some(batch) = self.revoke_batch.as_mut() {
                  batch.fail = batch.fail.saturating_add(1);
               }
            },
         }
      }
      let done = self
         .revoke_batch
         .as_ref()
         .is_some_and(|b| b.in_flight == 0 && self.revoke_queue.is_empty());
      if done {
         if let Some(batch) = self.revoke_batch.take() {
            let (msg, kind) = if batch.fail == 0 && batch.ok > 0 {
               let s = if batch.ok == 1 { "" } else { "s" };
               (
                  format!("Revoked {} friend invite{s}", batch.ok),
                  ToastKind::Success,
               )
            } else if batch.ok > 0 {
               (
                  format!(
                     "Revoked {} friend invite(s), {} failed",
                     batch.ok, batch.fail
                  ),
                  ToastKind::Warning,
               )
            } else {
               (
                  "Failed to revoke friend invites".to_owned(),
                  ToastKind::Failure,
               )
            };
            self.toast(cx, &msg, kind);
         }
      }
   }

   /// The codes of all invites, with how often each was used while there is
   /// room for that.
   fn format_list_summary(invites: &[FriendInvite]) -> String {
      let codes = invites.iter().filter_map(|invite| invite.code.clone());
      let codes = codes.collect::<Vec<_>>().join(", ");
      let used = invites.iter().filter_map(|invite| {
         let code = invite.code.as_deref()?;
         Some(match (invite.uses, invite.max_uses) {
            (Some(uses), Some(max)) if max > 0 => format!("{code} ({uses}/{max})"),
            _ => code.to_owned(),
         })
      });
      let used = used.collect::<Vec<_>>().join(", ");
      let texts = [
         format!("Friend invites: {used}"),
         format!("Friend invites: {codes}"),
      ];
      let short = texts.into_iter().find(|text| text.len() <= TOAST_CHARS);
      clamp_utf8(&short.unwrap_or(codes), MAX_TOAST_BYTES)
   }

   fn handle_create_resp(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      res: Result<&RestResponse, HostError>,
   ) {
      match res {
         Ok(resp) if (200..300).contains(&resp.status_code) => {
            let Some(inv) = parse_invite_object(&resp.body_json) else {
               self.toast(
                  cx,
                  "Created friend invite (unrecognized response)",
                  ToastKind::Warning,
               );
               return;
            };
            let Some(code) = inv.code.as_deref() else {
               return;
            };
            let Some(link) = Self::format_invite_link(code) else {
               return;
            };
            let copied = cx.system().copy_text(&link).unwrap_or(false);
            if copied {
               self.toast(
                  cx,
                  &format!("Copied friend invite: {link}"),
                  ToastKind::Success,
               );
            } else {
               self.toast(
                  cx,
                  &format!("Created friend invite: {link}"),
                  ToastKind::Info,
               );
            }
         },
         Ok(resp) if resp.status_code == 403 => {
            self.toast(cx, "Friend invites unavailable (403)", ToastKind::Failure);
         },
         Ok(resp) if resp.status_code == 429 => {
            self.toast(
               cx,
               "Rate limited creating friend invite (429)",
               ToastKind::Warning,
            );
         },
         Ok(resp) => {
            self.toast(
               cx,
               &format!("Failed to create friend invite ({})", resp.status_code),
               ToastKind::Failure,
            );
         },
         Err(_) => {
            self.toast(cx, "Failed to create friend invite", ToastKind::Failure);
         },
      }
   }

   fn handle_list_resp(
      &mut self,
      cx: &mut CxV2<'_, NoSettings>,
      res: Result<&RestResponse, HostError>,
      revoke_all: bool,
   ) {
      let Ok(resp) = res else {
         self.toast(cx, "Failed to fetch friend invites", ToastKind::Failure);
         return;
      };
      if !(200..300).contains(&resp.status_code) {
         self.toast(
            cx,
            &format!("Failed to fetch friend invites ({})", resp.status_code),
            ToastKind::Failure,
         );
         return;
      }
      let invites = parse_invite_list(&resp.body_json);
      if invites.is_empty() {
         let msg = if revoke_all {
            "No active friend invites to revoke"
         } else {
            "No active friend invites"
         };
         self.toast(cx, msg, ToastKind::Info);
         return;
      }
      if revoke_all {
         for inv in invites {
            if self.revoke_queue.len() >= MAX_PARSED_INVITES {
               break;
            }
            if let Some(code) = inv.code.filter(|c| is_valid_invite_code(c)) {
               self.revoke_queue.push_back(code);
            }
         }
         if self.revoke_batch.is_none() {
            self.revoke_batch = Some(RevokeBatchState::default());
         }
         self.pump_revoke_queue(cx);
      } else {
         let summary = Self::format_list_summary(&invites);
         self.toast(cx, &summary, ToastKind::Info);
      }
   }
}

impl Plugin for FriendInvites {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      FriendInvites::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for FriendInvites {
   fn manifest_v2() -> PluginManifestV2 {
      FriendInvites::manifest_v2()
   }

   fn enable_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let ids: Vec<u64> = self.pending.keys().copied().collect();
      self.pending.clear();
      self.revoke_queue.clear();
      self.revoke_batch = None;
      for id in ids {
         let _ = cx.rest().cancel_request(id);
      }
   }

   fn on_outgoing_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled
         || (!payload_json.contains('/')
            && !payload_json.contains("\\u002f")
            && !payload_json.contains("\\u002F"))
      {
         return Verdict::Pass;
      }
      let Ok(payload) = serde_json::from_str::<OutgoingMessagePayload>(payload_json) else {
         return Verdict::Pass;
      };
      let Some(content) = payload.content.as_deref() else {
         return Verdict::Pass;
      };
      let Some(cmd) = parse_command(content) else {
         return Verdict::Pass;
      };
      match cmd {
         FriendInviteCmd::Create => {
            self.send_op(cx, &RestRoute::CreateFriendInvite, PendingOp::Create);
         },
         FriendInviteCmd::List => {
            self.send_op(cx, &RestRoute::ListFriendInvites, PendingOp::List);
         },
         FriendInviteCmd::RevokeAll => {
            self.send_op(
               cx,
               &RestRoute::ListFriendInvites,
               PendingOp::ListForRevokeAll,
            );
         },
         FriendInviteCmd::RevokeOne(code) => {
            self.send_op(
               cx,
               &RestRoute::RevokeFriendInvite(code.clone()),
               PendingOp::RevokeOne(code),
            );
         },
         FriendInviteCmd::InvalidCode => {
            self.toast(cx, "Invalid friend invite code", ToastKind::Failure);
         },
      }
      Verdict::Block
   }

   fn on_rest_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) {
      let Some(op) = self.pending.remove(&req_id) else {
         return;
      };
      if !self.enabled {
         return;
      }
      match op {
         PendingOp::Create => self.handle_create_resp(cx, res),
         PendingOp::List => self.handle_list_resp(cx, res, false),
         PendingOp::ListForRevokeAll => self.handle_list_resp(cx, res, true),
         PendingOp::RevokeOne(code) => {
            match res {
               Ok(resp) if (200..300).contains(&resp.status_code) => {
                  self.toast(
                     cx,
                     &format!("Revoked friend invite {code}"),
                     ToastKind::Success,
                  );
               },
               Ok(resp) if resp.status_code == 404 => {
                  self.toast(
                     cx,
                     &format!("Friend invite {code} not found (404)"),
                     ToastKind::Warning,
                  );
               },
               _ => {
                  self.toast(
                     cx,
                     &format!("Failed to revoke friend invite {code}"),
                     ToastKind::Failure,
                  );
               },
            }
         },
         PendingOp::RevokeBatchItem => {
            if let Some(batch) = self.revoke_batch.as_mut() {
               batch.in_flight = batch.in_flight.saturating_sub(1);
               if matches!(res, Ok(resp) if (200..300).contains(&resp.status_code)) {
                  batch.ok = batch.ok.saturating_add(1);
               } else {
                  batch.fail = batch.fail.saturating_add(1);
               }
            }
            self.pump_revoke_queue(cx);
         },
      }
   }
}

#[cfg(test)] mod tests;
