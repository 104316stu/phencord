//! WASM `@0.2.0` port of `Dearrow` (`dearrow`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod json_rewrite;
mod lenient;
pub mod youtube;

use std::collections::{
   BTreeMap,
   HashMap,
   VecDeque,
};

use json_rewrite::{
   rewrite_youtube_embeds,
   scan_message,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   HostError,
   HttpMethod,
   HttpRequest,
   HttpResponseEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   UiActionEvent,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
};
use youtube::{
   DearrowEntry,
   MAX_CACHE_ENTRIES,
   branding_url,
   is_valid_video_id,
   parse_branding_response,
   videos_in,
};

const MAX_IN_FLIGHT_HTTP: usize = 2;
const MAX_WAITING: usize = 64;
/// After the website asked for a pause.
const RATE_LIMIT_BACKOFF_MS: u64 = 15_000;
/// Phencord lets four requests through at once and then one in this time.
const NEXT_REQUEST_MS: u64 = 6_000;
const TOGGLE_ACTION: &str = "dearrow.toggle";
/// The name of a title, behind it stand the message and the place of the embed.
/// Discord draws every word by itself, the words after the first one have
/// `.p1`, `.p2` and so on at the end.
const EMBED_TITLE_PREFIX: &str = "embed-title-";
/// The card around it is named the same way.
const EMBED_PREFIX: &str = "embed-article-";

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct DearrowSettings {
   #[setting(
      key = "hideButton",
      label = "Hide Button",
      description = "Leave out the button on YouTube cards that switches between the old and the new title",
      default = false,
      requires_restart = false
   )]
   pub hide_button:        bool,
   #[setting(
        key = "replaceElements",
        label = "Replace Elements",
        description = "What to replace on YouTube cards. Pictures change only in messages loaded from now on.",
        default = "0",
        options = [
            ("Titles and thumbnails", "0"),
            ("Titles", "1"),
            ("Thumbnails", "2"),
        ],
        requires_restart = false
    )]
   pub replace_elements:   String,
   #[setting(
      key = "dearrowByDefault",
      label = "Dearrow By Default",
      description = "Replace titles and thumbnails right away. When this is off, the button of a card changes only its title.",
      default = true,
      requires_restart = false
   )]
   pub dearrow_by_default: bool,
}

fn replace_flags(settings: &DearrowSettings) -> (bool, bool) {
   match settings.replace_elements.as_str() {
      "1" => (true, false),
      "2" => (false, true),
      _ => (true, true),
   }
}

/// A title that Discord draws.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Title {
   video_id: String,
   original: String,
   /// What Discord knows, which is the new title when it was there in time.
   drawn:    String,
}

/// Which title a word belongs to and whether it is the first one of it.
fn title_word(name: &str) -> Option<(&str, bool)> {
   let title = name.strip_prefix(EMBED_TITLE_PREFIX)?;
   Some(match title.split_once(".p") {
      Some((title, _)) => (title, false),
      None => (title, true),
   })
}

/// Verified `embed-title-*` text scope.
pub fn dearrow_text_scopes() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
      EMBED_TITLE_PREFIX.to_owned(),
   ))]
}

#[phencord_sdk::plugin_v2(
    id = "dearrow",
    name = "Dearrow",
    description = "Swaps clickbait YouTube titles and pictures for ones suggested by DeArrow users, and a button on the card brings the title back",
    authors = ["aerosstube"],
    tags = ["Media", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, UiSurface, Time],
    needs_v2 = [HttpFetch, UiTapLayout, UiTapText, Timers],
    hooks = [IncomingMessage, UiLayout, UiText, UiAction, HttpResponse, TimerCallback],
)]
#[derive(Debug)]
pub struct Dearrow {
   enabled:          bool,
   entries:          BoundedCache<DearrowEntry>,
   /// YouTube embed titles per message, keyed by message id.
   titles:           BoundedCache<Vec<(usize, Title)>>,
   toggled_original: BoundedCache<bool>,
   pending_http:     BTreeMap<u64, String>,
   waiting:          VecDeque<String>,
   backoff_until_ms: Option<u64>,
   /// Goes on with the videos that wait once the pause is over.
   retry_timer:      Option<u64>,
}

impl Default for Dearrow {
   fn default() -> Self {
      Self {
         enabled:          false,
         entries:          BoundedCache::new(MAX_CACHE_ENTRIES),
         titles:           BoundedCache::new(MAX_CACHE_ENTRIES),
         toggled_original: BoundedCache::new(MAX_CACHE_ENTRIES),
         pending_http:     BTreeMap::new(),
         waiting:          VecDeque::new(),
         backoff_until_ms: None,
         retry_timer:      None,
      }
   }
}

impl Dearrow {
   pub fn cached_entry(&self, video_id: &str) -> Option<&DearrowEntry> {
      self.entries.get(video_id)
   }

   fn is_showing_dearrow(&self, video_id: &str, settings: &DearrowSettings) -> bool {
      let user_orig = self.toggled_original.get(video_id).copied();
      match user_orig {
         Some(show_original) => !show_original,
         None => settings.dearrow_by_default,
      }
   }

   fn title_for(&self, key: &str) -> Option<&Title> {
      let (msg_id, idx) = key.rsplit_once('-')?;
      let idx: usize = idx.parse().ok()?;
      self
         .titles
         .get(msg_id)?
         .iter()
         .find(|(at, _)| *at == idx)
         .map(|(_, title)| title)
   }

   fn is_backed_off(&self, cx: &mut CxV2<'_, DearrowSettings>) -> bool {
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self.backoff_until_ms.is_some_and(|u| now_ms < u)
   }

   /// Asks about a video now or as soon as there is room.
   fn fetch_or_wait(&mut self, cx: &mut CxV2<'_, DearrowSettings>, video_id: &str) {
      if !self.is_known(video_id)
         && self.waiting.len() < MAX_WAITING
         && !self.waiting.iter().any(|v| v == video_id)
      {
         self.waiting.push_back(video_id.to_owned());
      }
      self.drain_waiting(cx);
   }

   /// Whether the answer about a video is there or on its way.
   fn is_known(&self, video_id: &str) -> bool {
      self.entries.contains_key(video_id) || self.pending_http.values().any(|v| v == video_id)
   }

   fn drain_waiting(&mut self, cx: &mut CxV2<'_, DearrowSettings>) {
      while self.pending_http.len() < MAX_IN_FLIGHT_HTTP && !self.is_backed_off(cx) {
         let Some(next) = self.waiting.pop_front() else {
            break;
         };
         if self.is_known(&next) {
            continue;
         }
         match Self::fetch_video(cx, &next) {
            Some(Ok(req_id)) => {
               self.pending_http.insert(req_id, next);
            },
            Some(Err(HostError::LimitExceeded)) => self.pause(cx, next, NEXT_REQUEST_MS),
            Some(Err(_)) | None => {},
         }
      }
   }

   /// Nobody is asked for a while. `video_id` is the first one after it.
   fn pause(&mut self, cx: &mut CxV2<'_, DearrowSettings>, video_id: String, delay_ms: u64) {
      if !self.waiting.contains(&video_id) {
         self.waiting.push_front(video_id);
      }
      let now_ms = cx.time().now_ms().unwrap_or(0);
      self.backoff_until_ms = Some(now_ms.saturating_add(delay_ms));
      self.stop_timer(cx);
      self.retry_timer = cx.system().set_timer(delay_ms, false).ok();
   }

   fn stop_timer(&mut self, cx: &mut CxV2<'_, DearrowSettings>) {
      if let Some(timer) = self.retry_timer.take() {
         let _ = cx.system().cancel_timer(timer);
      }
   }

   fn fetch_video(
      cx: &mut CxV2<'_, DearrowSettings>,
      video_id: &str,
   ) -> Option<Result<u64, HostError>> {
      let url = branding_url(video_id)?;
      if !cx.http().is_allowed_http_url(&url) {
         return None;
      }
      Some(cx.http().http_fetch(&HttpRequest {
         method: HttpMethod::Get,
         url,
         headers: Vec::new(),
         body: None,
         timeout_ms: Some(6_000),
      }))
   }

   fn apply_ui_targets(&self, cx: &mut CxV2<'_, DearrowSettings>) -> Result<(), PluginError> {
      cx.ui_tap().set_ui_text_scopes(&dearrow_text_scopes())?;
      if cx.settings().hide_button {
         cx.ui_tap().set_ui_targets(&[])?;
      } else {
         cx.ui_tap()
            .set_ui_targets(&[UiTarget::Within(UiLeafTarget::IdOrAutomationPrefix(
               EMBED_PREFIX.to_owned(),
            ))])?;
      }
      Ok(())
   }
}

impl Plugin for Dearrow {
   type Settings = DearrowSettings;

   fn manifest() -> PluginManifest {
      Dearrow::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
   }
}

impl PluginV2 for Dearrow {
   fn manifest_v2() -> PluginManifestV2 {
      Dearrow::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.backoff_until_ms = None;
      self.apply_ui_targets(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let ids: Vec<u64> = self.pending_http.keys().copied().collect();
      for id in ids {
         let _ = cx.http().cancel_http(id);
      }
      self.pending_http.clear();
      self.entries.clear();
      self.titles.clear();
      self.waiting.clear();
      self.toggled_original.clear();
      self.backoff_until_ms = None;
      self.stop_timer(cx);
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      if key == "hideButton" {
         let _ = self.apply_ui_targets(cx);
      }
      let _ = cx.ui().request_refresh();
   }

   fn on_incoming_message_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      payload_json: &str,
   ) -> Verdict {
      if !self.enabled {
         return Verdict::Pass;
      }
      if !payload_json.contains("youtu") {
         if !self.titles.is_empty() && payload_json.contains("\"embeds\"") {
            let message = scan_message(payload_json);
            if message.embeds.is_some() {
               if let Some(id) = message.id.as_deref() {
                  self.titles.remove(id);
               }
            }
         }
         return Verdict::Pass;
      }
      let message = scan_message(payload_json);
      let embeds = message.embeds.as_deref().unwrap_or(&[]);
      let settings = cx.settings().clone();
      if settings.dearrow_by_default {
         // Discord sends the card a moment after the link. Asking for the link
         // already often has the new title and picture ready by then.
         let linked = videos_in(message.content.as_deref().unwrap_or_default());
         let shown = embeds.iter().map(|embed| embed.video_id.clone());
         for video_id in linked.chain(shown).collect::<Vec<_>>() {
            self.fetch_or_wait(cx, &video_id);
         }
      }
      let (rep_titles, rep_thumbs) = replace_flags(&settings);
      let mut active: HashMap<&str, &DearrowEntry> = HashMap::new();
      let mut next_titles = Vec::new();
      for embed in embeds {
         let entry = self
            .entries
            .get(&embed.video_id)
            .filter(|_| self.is_showing_dearrow(&embed.video_id, &settings));
         if let Some(entry) = entry {
            active.insert(embed.video_id.as_str(), entry);
         }
         if let Some(original) = &embed.original_title {
            let new = entry
               .and_then(|entry| entry.title.as_ref())
               .filter(|_| rep_titles);
            next_titles.push((embed.index, Title {
               video_id: embed.video_id.clone(),
               original: original.clone(),
               drawn:    new.unwrap_or(original).clone(),
            }));
         }
      }
      if message.embeds.is_some() {
         if let Some(id) = message.id {
            if next_titles.is_empty() {
               self.titles.remove(&id);
            } else {
               self.titles.insert(id, next_titles);
            }
         }
      }
      match rewrite_youtube_embeds(payload_json, &active, rep_titles, rep_thumbs) {
         Some(next) => Verdict::Modified(next),
         None => Verdict::Pass,
      }
   }

   fn on_ui_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      if !self.enabled {
         return Vec::new();
      }
      let word = snap.id_path.iter().find_map(|name| title_word(name));
      let Some((title, is_first)) =
         word.and_then(|(key, is_first)| Some((self.title_for(key)?, is_first)))
      else {
         return Vec::new();
      };
      let settings = cx.settings();
      let new = self
         .entries
         .get(&title.video_id)
         .and_then(|entry| entry.title.as_ref())
         .filter(|_| {
            replace_flags(settings).0 && self.is_showing_dearrow(&title.video_id, settings)
         });
      let wanted = new.unwrap_or(&title.original);
      if *wanted == title.drawn {
         return Vec::new();
      }
      // The first word becomes the whole title, the others go.
      vec![UiTextOp::SetText(if is_first {
         wanted.clone()
      } else {
         String::new()
      })]
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || cx.settings().hide_button {
         return Vec::new();
      }
      // The card itself is the only element right in the named one.
      let title = node
         .ancestors
         .first()
         .and_then(|a| a.id_name.as_deref()?.strip_prefix(EMBED_PREFIX))
         .and_then(|key| self.title_for(key));
      let Some(title) = title else {
         return Vec::new();
      };
      let settings = cx.settings();
      let showing = self.is_showing_dearrow(&title.video_id, settings);
      let has_new = match self.entries.get(&title.video_id) {
         Some(entry) => entry.title.is_some() && replace_flags(settings).0,
         // Nobody has asked yet, a click does.
         None => !settings.dearrow_by_default,
      };
      if !has_new {
         return Vec::new();
      }
      let tooltip = if showing {
         "Show the original title"
      } else {
         "Show the title from DeArrow"
      };
      vec![UiOp::PushElement(UiElement::Leaf(
         UiLeafElement::IconButton(UiIconButtonSpec {
            action_id:    TOGGLE_ACTION.to_owned(),
            icon_name:    "PencilSparkle".to_owned(),
            tooltip:      Some(tooltip.to_owned()),
            target_id:    Some(title.video_id.clone()),
            payload_json: None,
            color:        None,
            active:       showing,
         }),
      ))]
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled || action.action_id != TOGGLE_ACTION {
         return;
      }
      if let Some(vid) = action.target_id.as_deref().filter(|s| is_valid_video_id(s)) {
         let currently_dearrow = self.is_showing_dearrow(vid, cx.settings());
         self
            .toggled_original
            .insert(vid.to_owned(), currently_dearrow);
         if !currently_dearrow && !self.entries.contains_key(vid) {
            self.fetch_or_wait(cx, vid);
         }
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
      let Some(video_id) = self.pending_http.remove(&ev.req_id) else {
         return;
      };
      if !self.enabled {
         return;
      }
      if ev.status == 429 || matches!(ev.error, Some(HostError::LimitExceeded)) {
         self.pause(cx, video_id, RATE_LIMIT_BACKOFF_MS);
      } else if ev.error.is_none() && (200..300).contains(&ev.status) {
         if let Some(entry) = parse_branding_response(&video_id, &ev.body) {
            self.entries.insert(video_id, entry);
            let _ = cx.ui().request_refresh();
         }
      }
      self.drain_waiting(cx);
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _now_ms: u64) {
      if self.retry_timer == Some(timer_id) {
         self.retry_timer = None;
         self.backoff_until_ms = None;
         self.drain_waiting(cx);
      }
   }
}

#[cfg(test)] mod tests;
