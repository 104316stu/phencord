//! WASM `@0.2.0` port of `USRBG` (`usrbg`). Asks USRBG about the people whose
//! profiles are opened, its list of everybody is far too long for a plugin.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod banner;
mod lenient;

use std::collections::BTreeMap;

use banner::{
   banner_url,
   parse_profile_banner,
};
use phencord_sdk::{
   BoundedCache,
   Cx,
   CxV2,
   HttpHeader,
   HttpMethod,
   HttpRequest,
   HttpResponseEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   SettingValue,
   Settings,
   UiBadge,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   UiSurfaceKind,
   UiTextSpec,
   Verdict,
   profile::{
      OpenProfile,
      Profile,
   },
};

const MAX_PEOPLE: usize = 1_024;
const BACKOFF_MS: u64 = 15_000;
const BADGE_ID: &str = "usrbg-active";

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct UsrbgSettings {
   #[setting(
        key = "nitroFirst",
        label = "Nitro First",
        description = "Which profiles get the USRBG mark. USRBG banner also marks people who have a Nitro banner.",
        default = "true",
        options = [
            ("Nitro banner", "true"),
            ("USRBG banner", "false"),
        ],
        requires_restart = false
    )]
   pub nitro_first:      String,
   #[setting(
      key = "voiceBackground",
      label = "Voice Background",
      description = "Changes nothing yet, Phencord cannot show pictures from USRBG in voice channels",
      default = true,
      requires_restart = false
   )]
   pub voice_background: bool,
}

fn build_css(settings: &UsrbgSettings) -> String {
   let voice = if settings.voice_background { "1" } else { "0" };
   let nitro_first = if settings.nitro_first == "true" {
      "1"
   } else {
      "0"
   };
   let voice_rule = if settings.voice_background {
      ".vc-usrbg-voice { background-size: cover; background-position: center; }"
   } else {
      ".vc-usrbg-voice { background-image: none; }"
   };
   format!(
      ":root {{ --phencord-usrbg-nitro-first: {nitro_first}; --phencord-usrbg-voice: {voice}; }}\n{voice_rule}"
   )
}

#[phencord_sdk::plugin_v2(
    id = "usrbg",
    name = "USRBG",
    description = "Marks profiles of people who have a banner on USRBG",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, UiSurface, Time],
    needs_v2 = [HttpFetch, DiscordRestIntercept, UiTapLayout],
    hooks = [UiLayout, AsyncCallbacks, HttpResponse],
)]
#[derive(Debug)]
pub struct Usrbg {
   enabled:          bool,
   /// Who has a banner, of those USRBG was asked about.
   banners:          BoundedCache<bool>,
   nitro_banners:    BoundedCache<bool>,
   pending_http:     BTreeMap<u64, String>,
   backoff_until_ms: Option<u64>,
   profile:          OpenProfile,
}

impl Default for Usrbg {
   fn default() -> Self {
      Self {
         enabled:          false,
         banners:          BoundedCache::new(MAX_PEOPLE),
         nitro_banners:    BoundedCache::new(MAX_PEOPLE),
         pending_http:     BTreeMap::new(),
         backoff_until_ms: None,
         profile:          OpenProfile::default(),
      }
   }
}

impl Usrbg {
   fn ask(&mut self, cx: &mut CxV2<'_, UsrbgSettings>, user_id: String) {
      let now_ms = cx.time().now_ms().unwrap_or(0);
      if self.pending_http.values().any(|asked| *asked == user_id)
         || self.backoff_until_ms.is_some_and(|until| now_ms < until)
      {
         return;
      }
      let request = HttpRequest {
         method:     HttpMethod::Get,
         url:        banner_url(&user_id),
         // One byte of the picture tells that there is one.
         headers:    vec![HttpHeader {
            name:  "range".to_owned(),
            value: "bytes=0-0".to_owned(),
         }],
         body:       None,
         timeout_ms: Some(10_000),
      };
      match cx.http().http_fetch(&request) {
         Ok(req_id) => {
            self.pending_http.insert(req_id, user_id);
         },
         Err(_) => self.backoff_until_ms = Some(now_ms.saturating_add(BACKOFF_MS)),
      }
   }
}

impl Plugin for Usrbg {
   type Settings = UsrbgSettings;

   fn manifest() -> PluginManifest {
      Usrbg::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }

   fn disable(&mut self, _cx: &mut Cx<'_, Self::Settings>) {
      self.enabled = false;
   }
}

impl PluginV2 for Usrbg {
   fn manifest_v2() -> PluginManifestV2 {
      Usrbg::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      self.backoff_until_ms = None;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
      cx.ui_tap().set_ui_targets(&OpenProfile::targets())?;
      let css = build_css(cx.settings());
      let _ = cx.ui().set_css(&css);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let ids: Vec<u64> = self.pending_http.keys().copied().collect();
      for id in ids {
         let _ = cx.http().cancel_http(id);
      }
      self.pending_http.clear();
      self.banners.clear();
      self.nitro_banners.clear();
      self.profile = OpenProfile::default();
      self.backoff_until_ms = None;
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().remove_badge(BADGE_ID);
      let _ = cx.ui().clear_css();
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if !self.enabled {
         return;
      }
      let css = build_css(cx.settings());
      let _ = cx.ui().set_css(&css);
      let _ = cx.ui().request_refresh();
   }

   fn on_rest_intercept(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if !self.enabled || ev.class != RestInterceptClass::UserProfile {
         return Verdict::Pass;
      }
      if let Some((uid, has_banner)) = parse_profile_banner(&ev.body_json) {
         self.nitro_banners.insert(uid, has_banner);
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      if let Some(changed) = self.profile.name(node) {
         if changed {
            let _ = cx.ui().request_refresh();
         }
         return Vec::new();
      }
      let Some(Profile {
         user_id: uid,
         beside_dm,
      }) = self.profile.body(node)
      else {
         return Vec::new();
      };
      let nitro_first = cx.settings().nitro_first != "false";
      if nitro_first && self.nitro_banners.get(&uid) == Some(&true) {
         return Vec::new();
      }
      match self.banners.get(&uid) {
         Some(true) => {},
         Some(false) => return Vec::new(),
         None => {
            self.ask(cx, uid);
            return Vec::new();
         },
      }
      let tip = format!("USRBG banner: {}", banner_url(&uid));
      let _ = cx.ui().upsert_badge(&UiBadge {
         id:        BADGE_ID.to_owned(),
         target_id: uid,
         surface:   UiSurfaceKind::UserProfile,
         text:      "USRBG".to_owned(),
         tooltip:   Some(tip.clone()),
         color_hex: Some("#5865F2".to_owned()),
      });
      let mark = UiLeafElement::Text(UiTextSpec {
         text:         "USRBG Banner".to_owned(),
         color:        Some(UiColor::SemanticToken("muted".to_owned())),
         font_size_px: Some(11.0),
         bold:         false,
         tooltip:      Some(tip),
      });
      vec![UiOp::PushElement(if beside_dm {
         UiElement::Row(UiBoxSpec {
            gap_px:     None,
            padding_px: Some(12.0),
            children:   vec![mark],
         })
      } else {
         UiElement::Leaf(mark)
      })]
   }

   fn on_http_response(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &HttpResponseEvent) {
      let Some(user_id) = self.pending_http.remove(&ev.req_id) else {
         return;
      };
      if !self.enabled {
         return;
      }
      match (&ev.error, ev.status) {
         (None, 200..=299) => {
            self.banners.insert(user_id, true);
            let _ = cx.ui().request_refresh();
         },
         (None, 404) => {
            self.banners.insert(user_id, false);
         },
         _ => {
            let now_ms = cx.time().now_ms().unwrap_or(0);
            self.backoff_until_ms = Some(now_ms.saturating_add(BACKOFF_MS));
         },
      }
   }
}

#[cfg(test)] mod tests;
