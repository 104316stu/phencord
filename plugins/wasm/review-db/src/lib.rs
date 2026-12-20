//! WASM `@0.2.0` port of `ReviewDB` (`reviewDB`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod api;
mod parse;

use std::collections::BTreeMap;

pub use api::ReviewDbSettings;
use api::{
   MAX_CACHE_ENTRIES,
   REVIEWDB_OAUTH_URL,
   ReviewList,
   clamp_tooltip,
   is_snowflake,
   parse_reviews_response,
   truncate_utf8_bytes,
   user_reviews_url,
   validate_auth_token,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   GatewayEvent,
   HostError,
   HttpHeader,
   HttpMethod,
   HttpRequest,
   HttpResponseEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   ToastKind,
   UiActionEvent,
   UiBoxSpec,
   UiButtonSpec,
   UiColor,
   UiElement,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
};

const MAX_IN_FLIGHT_HTTP: usize = 2;
const MAX_REVIEWS_TOAST_BYTES: usize = 512;
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;
const ACTION_VIEW: &str = "reviewdb.view";
const ACTION_AUTH: &str = "reviewdb.auth";
const PROFILE_PREFIXES: &[&str] = &["profile-body-", "user-profile-", "member-row-"];

/// Single verified `"profile-body"` anchor (no nested duplicate targets).
pub fn reviewdb_ui_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
      "profile-body".to_owned(),
   ))]
}

fn resolve_profile_user_id(node: &UiNodeSnapshot) -> Option<String> {
   if let Some(n) = node.id_number.filter(|&n| n != 0) {
      let s = n.to_string();
      if is_snowflake(&s) {
         return Some(s);
      }
   }
   for anc in &node.ancestors {
      for raw in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
         .into_iter()
         .flatten()
      {
         for prefix in PROFILE_PREFIXES {
            if let Some(rest) = raw.strip_prefix(prefix) {
               let head = rest.split(['-', '.']).next().unwrap_or("");
               if is_snowflake(head) {
                  return Some(head.to_owned());
               }
            }
         }
      }
      if let Some(n) = anc.id_number.filter(|&n| n != 0) {
         let s = n.to_string();
         if is_snowflake(&s) {
            return Some(s);
         }
      }
   }
   None
}

#[derive(Clone, Debug)]
struct PendingFetch {
   user_id:        String,
   is_self_notify: bool,
   show_on_load:   bool,
}

#[phencord_sdk::plugin_v2(
    id = "reviewDB",
    name = "ReviewDB",
    description = "Review other users (Adds a new settings to profiles)",
    authors = ["aerosstube"],
    tags = ["Friends", "Servers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Notifications, UiSurface, DynamicTheme, Time],
    needs_v2 = [HttpFetch, OpenUrl, UiTapLayout],
    gateway_events = ["READY"],
    hooks = [GatewayEvent, UiLayout, UiAction, HttpResponse],
)]
#[derive(Debug)]
pub struct ReviewDb {
   enabled:          bool,
   cache:            BoundedCache<ReviewList>,
   expanded_users:   BoundedCache<bool>,
   pending_http:     BTreeMap<u64, PendingFetch>,
   backoff_until_ms: Option<u64>,
   notified_once:    bool,
}

impl Default for ReviewDb {
   fn default() -> Self {
      Self {
         enabled:          false,
         cache:            BoundedCache::new(MAX_CACHE_ENTRIES),
         expanded_users:   BoundedCache::new(MAX_CACHE_ENTRIES),
         pending_http:     BTreeMap::new(),
         backoff_until_ms: None,
         notified_once:    false,
      }
   }
}

impl ReviewDb {
   pub fn cached_reviews(&self, user_id: &str) -> Option<&ReviewList> {
      self.cache.get(user_id)
   }

   fn fetch_reviews(
      &mut self,
      cx: &mut CxV2<'_, ReviewDbSettings>,
      user_id: &str,
      is_self_notify: bool,
      show_on_load: bool,
   ) {
      if self.pending_http.len() >= MAX_IN_FLIGHT_HTTP
         || self.pending_http.values().any(|p| p.user_id == user_id)
      {
         return;
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if self.backoff_until_ms.is_some_and(|u| now_ms < u) {
         return;
      }
      let Some(url) = user_reviews_url(user_id) else {
         return;
      };
      if !cx.http().is_allowed_http_url(&url) {
         return;
      }
      let mut headers = vec![HttpHeader {
         name:  "accept".to_owned(),
         value: "application/json".to_owned(),
      }];
      if let Some(tok) = validate_auth_token(&cx.settings().authorize) {
         headers.push(HttpHeader {
            name:  "authorization".to_owned(),
            value: tok,
         });
      }
      let req = HttpRequest {
         method: HttpMethod::Get,
         url,
         headers,
         body: None,
         timeout_ms: Some(8_000),
      };
      match cx.http().http_fetch(&req) {
         Ok(req_id) => {
            self.pending_http.insert(req_id, PendingFetch {
               user_id: user_id.to_owned(),
               is_self_notify,
               show_on_load,
            });
         },
         Err(HostError::LimitExceeded) => {
            self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         },
         Err(_) => {},
      }
   }

   fn format_review_line(rev: &api::ReviewItem, hide_timestamps: bool) -> String {
      let author = if rev.sender_name.is_empty() {
         "User"
      } else {
         &rev.sender_name
      };
      if hide_timestamps {
         format!("{author}: {}", rev.comment)
      } else if let Some(ts) = rev.timestamp {
         format!("{author} [{ts}]: {}", rev.comment)
      } else {
         format!("{author}: {}", rev.comment)
      }
   }

   fn format_reviews_toast(list: &ReviewList, settings: &ReviewDbSettings) -> String {
      let visible: Vec<String> = list
         .reviews
         .iter()
         .filter(|r| !settings.hide_blocked_users || !r.is_blocked)
         .map(|r| Self::format_review_line(r, settings.hide_timestamps))
         .collect();
      if visible.is_empty() {
         return if list.review_count == 0 {
            "ReviewDB: no reviews yet".to_owned()
         } else {
            "ReviewDB: all reviews hidden by your filters".to_owned()
         };
      }
      let header = format!("ReviewDB ({} review(s)):", list.review_count);
      let mut out = header;
      for line in visible {
         let next = format!("\n- {line}");
         if out.len().saturating_add(next.len()) > MAX_REVIEWS_TOAST_BYTES {
            break;
         }
         out.push_str(&next);
      }
      truncate_utf8_bytes(&out, MAX_REVIEWS_TOAST_BYTES)
   }

   fn build_profile_widget(&self, user_id: &str, settings: &ReviewDbSettings) -> UiOp {
      let mut children = Vec::new();
      let summary_text = match self.cache.get(user_id) {
         Some(list) => format!("ReviewDB • {} review(s)", list.review_count),
         None => "ReviewDB • Loading reviews...".to_owned(),
      };
      children.push(UiLeafElement::Text(UiTextSpec {
         text:         summary_text,
         color:        Some(UiColor::SemanticToken("normal".to_owned())),
         font_size_px: Some(12.0),
         bold:         true,
         tooltip:      Some(clamp_tooltip("Community reviews from ReviewDB")),
      }));
      if settings.show_warning {
         children.push(UiLeafElement::Text(UiTextSpec {
            text:         "Please be respectful when reviewing users.".to_owned(),
            color:        Some(UiColor::SemanticToken("muted".to_owned())),
            font_size_px: Some(11.0),
            bold:         false,
            tooltip:      None,
         }));
      }
      if let Some(list) = self.cache.get(user_id) {
         // Host `security_v2_ops::MAX_UI_BOX_CHILDREN` caps every
         // `UiElement::Column` at 16 children; reserve slots for the summary
         // header, optional warning banner, View Reviews button, and optional
         // Authorize button.
         const MAX_UI_BOX_CHILDREN: usize = 16;
         let fixed_children = 2
            + usize::from(settings.show_warning)
            + usize::from(settings.authorize.trim().is_empty());
         let max_expanded = MAX_UI_BOX_CHILDREN.saturating_sub(fixed_children);
         let limit = if self.expanded_users.contains_key(user_id) {
            api::MAX_REVIEWS_STORED.min(max_expanded)
         } else {
            3.min(max_expanded)
         };
         for rev in list
            .reviews
            .iter()
            .filter(|r| !settings.hide_blocked_users || !r.is_blocked)
            .take(limit)
         {
            let line = Self::format_review_line(rev, settings.hide_timestamps);
            children.push(UiLeafElement::Text(UiTextSpec {
               text:         truncate_utf8_bytes(&line, 180),
               color:        Some(UiColor::SemanticToken("muted".to_owned())),
               font_size_px: Some(11.0),
               bold:         false,
               tooltip:      Some(clamp_tooltip(&rev.comment)),
            }));
         }
      }
      children.push(UiLeafElement::Button(UiButtonSpec {
         action_id:    ACTION_VIEW.to_owned(),
         label:        "View Reviews".to_owned(),
         tooltip:      Some(clamp_tooltip("Show fetched reviews")),
         target_id:    Some(user_id.to_owned()),
         payload_json: None,
      }));
      if settings.authorize.trim().is_empty() {
         children.push(UiLeafElement::Button(UiButtonSpec {
            action_id:    ACTION_AUTH.to_owned(),
            label:        "Authorize ReviewDB".to_owned(),
            tooltip:      Some(clamp_tooltip("Sign in with Discord OAuth for ReviewDB")),
            target_id:    None,
            payload_json: None,
         }));
      }
      UiOp::PushElement(UiElement::Column(UiBoxSpec {
         gap_px: Some(4.0),
         padding_px: Some(6.0),
         children,
      }))
   }
}

impl Plugin for ReviewDb {
   type Settings = ReviewDbSettings;

   fn manifest() -> PluginManifest {
      ReviewDb::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
   }
}

impl PluginV2 for ReviewDb {
   fn manifest_v2() -> PluginManifestV2 {
      ReviewDb::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.notified_once = false;
      self.backoff_until_ms = None;
      cx.ui_tap().set_ui_targets(&reviewdb_ui_targets())?;
      let _ = cx
         .ui()
         .set_css(".vc-rdb-box { gap: 4px; font-size: 12px; }");
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let ids: Vec<u64> = self.pending_http.keys().copied().collect();
      for id in ids {
         let _ = cx.http().cancel_http(id);
      }
      self.pending_http.clear();
      self.cache.clear();
      self.expanded_users.clear();
      self.backoff_until_ms = None;
      self.notified_once = false;
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().clear_css();
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled || event.name != "READY" || self.notified_once {
         return;
      }
      if !cx.settings().notify_reviews {
         return;
      }
      let uid = event
         .current_user_id
         .clone()
         .or_else(|| cx.gateway().current_user_id().ok().flatten());
      if let Some(id) = uid.filter(|s| is_snowflake(s)) {
         self.notified_once = true;
         self.fetch_reviews(cx, &id, true, false);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let anchor = node.id_name.as_deref().or(node.automation_id.as_deref());
      if anchor != Some("profile-body") {
         return Vec::new();
      }
      let Some(user_id) = resolve_profile_user_id(node) else {
         return Vec::new();
      };
      if !self.cache.contains_key(&user_id) {
         self.fetch_reviews(cx, &user_id, false, false);
      }
      let settings = cx.settings().clone();
      vec![self.build_profile_widget(&user_id, &settings)]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled {
         return;
      }
      match action.action_id.as_str() {
         ACTION_AUTH => {
            let _ = cx.system().open_url(REVIEWDB_OAUTH_URL);
         },
         ACTION_VIEW => {
            if let Some(uid) = action.target_id.as_deref().filter(|s| is_snowflake(s)) {
               self.expanded_users.insert(uid.to_owned(), true);
               if let Some(list) = self.cache.get(uid) {
                  let summary = Self::format_reviews_toast(list, cx.settings());
                  let _ = cx.system().show_typed_toast(&summary, ToastKind::Info);
                  let _ = cx.ui().request_refresh();
               } else {
                  if let Some(pending) = self.pending_http.values_mut().find(|p| p.user_id == uid) {
                     pending.show_on_load = true;
                  } else {
                     self.fetch_reviews(cx, uid, false, true);
                  }
                  let _ = cx
                     .system()
                     .show_typed_toast("ReviewDB: loading reviews...", ToastKind::Info);
               }
            }
         },
         _ => {},
      }
   }

   fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
      let Some(pending) = self.pending_http.remove(&ev.req_id) else {
         return;
      };
      if !self.enabled {
         return;
      }
      if ev.status == 429 || matches!(ev.error, Some(HostError::LimitExceeded)) {
         let now_ms = cx.time().now_ms().unwrap_or(0);
         self.backoff_until_ms = Some(now_ms.saturating_add(RATE_LIMIT_BACKOFF_MS));
         return;
      }
      if ev.error.is_some() || !(200..300).contains(&ev.status) {
         return;
      }
      let Some(list) = parse_reviews_response(&ev.body) else {
         return;
      };
      let count = list.review_count;
      let toast_summary = pending
         .show_on_load
         .then(|| Self::format_reviews_toast(&list, cx.settings()));
      self.cache.insert(pending.user_id, list);
      if let Some(summary) = toast_summary {
         let _ = cx.system().show_typed_toast(&summary, ToastKind::Info);
      } else if pending.is_self_notify && count > 0 {
         let _ = cx.system().show_typed_toast(
            &format!("ReviewDB: you have {count} review(s)"),
            ToastKind::Info,
         );
      }
      let _ = cx.ui().request_refresh();
   }
}

#[cfg(test)] mod tests;
