//! WASM `@0.2.0` port of `CharacterCounter` (`characterCounter`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   Settings,
   UiColor,
   UiElement,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
};

pub const DISCORD_CHAR_LIMIT: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct CharacterCounterSettings {
   #[setting(
      key = "colorEffects",
      label = "Color Effects",
      description = "Turn the number yellow and then red as you get close to the limit",
      default = true
   )]
   pub color_effects: bool,
}

/// Character counter diagnostic summary for a composer or message string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharCountDiag {
   pub count:     usize,
   pub limit:     usize,
   pub remaining: isize,
   pub tier:      &'static str,
   pub color_hex: &'static str,
}

/// Evaluates Discord character limit diagnostics from a character count,
/// honoring `colorEffects`.
pub fn evaluate_char_count_len(count: usize, color_effects: bool) -> CharCountDiag {
   let remaining = DISCORD_CHAR_LIMIT as isize - count as isize;
   let tier = if count > DISCORD_CHAR_LIMIT {
      "over_limit"
   } else if count >= 1800 {
      "danger"
   } else if count >= 1500 {
      "warning"
   } else {
      "normal"
   };
   let color_hex = if !color_effects {
      "#949ba4"
   } else {
      match tier {
         "over_limit" | "danger" => "#f04747",
         "warning" => "#faa61a",
         _ => "#949ba4",
      }
   };
   CharCountDiag {
      count,
      limit: DISCORD_CHAR_LIMIT,
      remaining,
      tier,
      color_hex,
   }
}

/// Evaluates Discord character limit diagnostics for `content`.
pub fn evaluate_char_count(content: &str, color_effects: bool) -> CharCountDiag {
   evaluate_char_count_len(content.chars().count(), color_effects)
}

/// The row with the gift, GIF and emoji buttons in the message box.
pub fn character_counter_targets() -> Vec<UiTarget> {
   vec![UiTarget::ParentOf(ParentTarget {
      child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
      depth: 1,
   })]
}

/// Discord leaves out the GIF and sticker buttons when the message box is
/// narrow. More buttons than these mean that there is room.
const BUTTONS_WHEN_NARROW: u32 = 3;
/// Minimum interval between composer reads while rapid unchanged repaints are
/// arriving (animations, scrolling).
const IDLE_POLL_INTERVAL_MS: u64 = 150;
/// Two unchanged replies closer than this mean the window is repainting while
/// idle rather than on sparse events like a blinking cursor.
const IDLE_BURST_WINDOW_MS: u64 = 250;

/// Builds the native character-counter badge, or `None` when empty. A `short`
/// one leaves out the limit.
pub fn character_counter_badge(
   count: usize,
   color_effects: bool,
   short: bool,
) -> Option<UiElement> {
   if count == 0 {
      return None;
   }
   let diag = evaluate_char_count_len(count, color_effects);
   let color = if !color_effects {
      UiColor::SemanticToken("muted".to_owned())
   } else {
      match diag.tier {
         "over_limit" | "danger" => UiColor::Rgba(0xF047_47FF),
         "warning" => UiColor::Rgba(0xFAA6_1AFF),
         _ => UiColor::SemanticToken("muted".to_owned()),
      }
   };
   let bold = matches!(diag.tier, "over_limit" | "danger");
   Some(UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
      text: if short {
         count.to_string()
      } else {
         format!("{count} / {DISCORD_CHAR_LIMIT}")
      },
      color: Some(color),
      font_size_px: Some(11.0),
      bold,
      tooltip: None,
   })))
}

#[phencord_sdk::plugin_v2(
    id = "characterCounter",
    name = "CharacterCounter",
    description = "Shows in the message box how many of the 2000 characters you have used, in red near the limit",
    authors = ["aerosstube"],
    tags = ["Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Time],
    needs_v2 = [UiTapLayout, ComposerRead],
    hooks = [UiLayout, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct CharacterCounter {
   enabled:           bool,
   last_char_count:   usize,
   in_flight_req:     Option<u64>,
   /// The box was drawn again after the text was asked for.
   asked_too_early:   bool,
   last_unchanged_ms: Option<u64>,
   idle_throttled:    bool,
}

impl CharacterCounter {
   pub fn last_observed_char_count(&self) -> usize {
      self.last_char_count
   }

   pub fn apply_enable(
      &mut self,
      cx: &mut CxV2<'_, CharacterCounterSettings>,
   ) -> Result<(), PluginError> {
      self.enabled = true;
      self.in_flight_req = None;
      self.asked_too_early = false;
      self.last_unchanged_ms = None;
      self.idle_throttled = false;
      cx.ui_tap().set_ui_targets(&character_counter_targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, CharacterCounterSettings>) {
      self.enabled = false;
      self.last_char_count = 0;
      self.in_flight_req = None;
      self.asked_too_early = false;
      self.last_unchanged_ms = None;
      self.idle_throttled = false;
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   /// Asks for the text in the message box. One question at a time, the answer
   /// asks again when the text may have changed meanwhile. Rapid unchanged
   /// repaints slow down while idle.
   fn ask_for_text(&mut self, cx: &mut CxV2<'_, CharacterCounterSettings>) {
      if self.in_flight_req.is_some() {
         self.asked_too_early = true;
         return;
      }
      self.asked_too_early = false;
      if self.idle_throttled {
         if let (Ok(now_ms), Some(last_ms)) = (cx.time().now_ms(), self.last_unchanged_ms) {
            if now_ms.saturating_sub(last_ms) < IDLE_POLL_INTERVAL_MS {
               return;
            }
         }
      }
      self.in_flight_req = cx.composer().request_composer_text().ok();
   }
}

impl Plugin for CharacterCounter {
   type Settings = CharacterCounterSettings;

   fn manifest() -> PluginManifest {
      CharacterCounter::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for CharacterCounter {
   fn manifest_v2() -> PluginManifestV2 {
      CharacterCounter::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled || node.matched_target_idx != 0 {
         return Vec::new();
      }
      self.ask_for_text(cx);
      let color_effects = cx.settings().color_effects;
      character_counter_badge(
         self.last_char_count,
         color_effects,
         node.child_count <= BUTTONS_WHEN_NARROW,
      )
      .map(|element| vec![UiOp::InsertElement(UiInsert { index: 0, element })])
      .unwrap_or_default()
   }

   fn on_composer_text(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      text: Option<&str>,
   ) {
      if !self.enabled || self.in_flight_req != Some(req_id) {
         return;
      }
      self.in_flight_req = None;
      let next_count = text.map_or(0, |s| s.chars().count());
      if self.last_char_count != next_count {
         self.last_char_count = next_count;
         self.last_unchanged_ms = None;
         self.idle_throttled = false;
         let _ = cx.ui().request_refresh();
      } else if let Ok(now_ms) = cx.time().now_ms() {
         self.idle_throttled = self
            .last_unchanged_ms
            .is_some_and(|prev| now_ms.saturating_sub(prev) < IDLE_BURST_WINDOW_MS);
         self.last_unchanged_ms = Some(now_ms);
      }
      if self.asked_too_early {
         self.ask_for_text(cx);
      }
   }
}

#[cfg(test)] mod tests;
