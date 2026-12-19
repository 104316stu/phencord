//! WASM `@0.2.0` port of `CharacterCounter` (`characterCounter`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, Settings,
    UiAncestorInfo, UiColor, UiElement, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp,
    UiTarget, UiTextSpec,
};

pub const DISCORD_CHAR_LIMIT: usize = 2000;
pub const COMPOSER_POLL_MIN_INTERVAL_MS: u64 = 150;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct CharacterCounterSettings {
    #[setting(
        key = "colorEffects",
        label = "Color Effects",
        description = "Enable yellow/red colouring as you get closer to the character limit",
        default = true
    )]
    pub color_effects: bool,
}

/// Character counter diagnostic summary for a composer or message string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharCountDiag {
    pub count: usize,
    pub limit: usize,
    pub remaining: isize,
    pub tier: &'static str,
    pub color_hex: &'static str,
}

/// Evaluates Discord character limit diagnostics from a character count, honoring `colorEffects`.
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

/// Targets `composer-area` via either `element_id` or `automation_id`.
pub fn character_counter_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        "composer-area".to_owned(),
    ))]
}

/// Builds the native character-counter badge for `composer-area`, or `None` when empty.
pub fn character_counter_badge(count: usize, color_effects: bool) -> Option<UiElement> {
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
        text: format!("{count} / {DISCORD_CHAR_LIMIT}"),
        color: Some(color),
        font_size_px: Some(11.0),
        bold,
        tooltip: None,
    })))
}

fn hash_pane_label(label: Option<&str>) -> u64 {
    let Some(s) = label else {
        return 0;
    };
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01B3);
    }
    h.max(1)
}

fn find_chat_pane_label(ancestors: &[UiAncestorInfo]) -> Option<&str> {
    for anc in ancestors {
        if anc.id_name.as_deref() == Some("chat-pane")
            || anc.automation_id.as_deref() == Some("chat-pane")
        {
            return anc.label.as_deref();
        }
    }
    None
}

#[phencord_sdk::plugin_v2(
    id = "characterCounter",
    name = "CharacterCounter",
    description = "Adds a character counter to the chat input",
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
    enabled: bool,
    last_char_count: usize,
    in_flight_req: Option<u64>,
    last_poll_ms: Option<u64>,
    last_pane_hash: u64,
}

impl CharacterCounter {
    pub fn last_observed_char_count(&self) -> usize {
        self.last_char_count
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, CharacterCounterSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.last_poll_ms = None;
        self.last_pane_hash = 0;
        self.in_flight_req = None;
        cx.ui_tap().set_ui_targets(&character_counter_targets())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, CharacterCounterSettings>) {
        self.enabled = false;
        self.last_char_count = 0;
        self.in_flight_req = None;
        self.last_poll_ms = None;
        self.last_pane_hash = 0;
        let _ = cx.ui_tap().set_ui_targets(&[]);
    }

    /// Schedules an async `composer-read` poll gated by an in-flight flag and 150 ms throttle.
    /// Passing `force = true` (channel switches) bypasses the 150 ms throttle.
    pub fn poll_live_composer_count_at(
        &mut self,
        cx: &mut CxV2<'_, CharacterCounterSettings>,
        now_ms: u64,
        force: bool,
    ) -> bool {
        if !force
            && self
                .last_poll_ms
                .is_some_and(|prev| now_ms.saturating_sub(prev) < COMPOSER_POLL_MIN_INTERVAL_MS)
        {
            return false;
        }
        if self.in_flight_req.is_some() {
            return false;
        }
        self.last_poll_ms = Some(now_ms);
        match cx.composer().request_composer_text() {
            Ok(req_id) => {
                self.in_flight_req = Some(req_id);
                true
            }
            Err(_) => false,
        }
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
        let pane_hash = hash_pane_label(find_chat_pane_label(&node.ancestors));
        let pane_changed = pane_hash != 0 && self.last_pane_hash != pane_hash;
        if pane_changed {
            self.last_pane_hash = pane_hash;
        }
        let now_ms = cx.time().now_ms().unwrap_or(0);
        let _ = self.poll_live_composer_count_at(cx, now_ms, pane_changed);
        let color_effects = cx.settings().color_effects;
        character_counter_badge(self.last_char_count, color_effects)
            .map(|el| vec![UiOp::PushElement(el)])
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
            let _ = cx.ui().request_refresh();
        }
    }
}

#[cfg(test)]
mod tests;
