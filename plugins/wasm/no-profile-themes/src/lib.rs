//! `noProfileThemes` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{HashSet, VecDeque};
use std::fmt;

use phencord_sdk::{
    Cx, CxV2, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    RestInterceptClass, RestInterceptEvent, Verdict,
};
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;

/// `POLICY_NO_PROFILE_THEMES` bit matching `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_NO_PROFILE_THEMES: u32 = 1 << 7;
const MAX_TRACKED_PROFILES: usize = 512;
const MAX_THEME_COLORS: usize = 8;
const MAX_SCANNED_THEME_COLORS: usize = 64;

/// Non-destructive fallback stylesheet overriding foreign Nitro profile theme variables.
pub const NO_PROFILE_THEMES_CSS: &str = "\
/* Phencord: NoProfileThemes */\n\
[class*=\"userProfile\"] [class*=\"profileThemes\"],\n\
[class*=\"userPopout\"] [class*=\"profileThemes\"] {\n\
  --profile-gradient-primary-color: initial;\n\
  --profile-gradient-secondary-color: initial;\n\
  --profile-gradient-overlay-color: initial;\n\
  --profile-gradient-button-color: initial;\n\
  --profile-avatar-border-color: initial;\n\
  --profile-body-background-color: initial;\n\
  background: none !important;\n\
}\n";

#[derive(Debug, Deserialize)]
struct UserProfilePayload {
    user: Option<ProfileUser>,
    user_profile: Option<ProfileThemeSection>,
    guild_member_profile: Option<ProfileThemeSection>,
}

fn deserialize_opt_snowflake<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    struct OptSnowflakeVisitor;

    impl<'de> Visitor<'de> for OptSnowflakeVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a snowflake string, unsigned integer, or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            let trimmed = v.trim();
            Ok(is_valid_snowflake(trimmed).then(|| trimmed.to_owned()))
        }

        fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
            let trimmed = v.trim();
            if !is_valid_snowflake(trimmed) {
                return Ok(None);
            }
            if trimmed.len() == v.len() {
                Ok(Some(v))
            } else {
                Ok(Some(trimmed.to_owned()))
            }
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(parse_u64_snowflake(v))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(u64::try_from(v).ok().and_then(parse_u64_snowflake))
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(None)
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }

    deserializer.deserialize_any(OptSnowflakeVisitor)
}

fn deserialize_bounded_theme_colors<'de, D>(deserializer: D) -> Result<Vec<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    struct ThemeColorsVisitor;

    impl<'de> Visitor<'de> for ThemeColorsVisitor {
        type Value = Vec<u32>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an array of theme color integers or null")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            let mut scanned = 0usize;
            while scanned < MAX_SCANNED_THEME_COLORS && out.len() < MAX_THEME_COLORS {
                let Some(item) = seq.next_element::<Option<u32>>()? else {
                    return Ok(out);
                };
                scanned += 1;
                if let Some(color) = item {
                    out.push(color);
                }
            }
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(out)
        }
    }

    deserializer.deserialize_any(ThemeColorsVisitor)
}

#[derive(Debug, Deserialize)]
struct ProfileUser {
    #[serde(default, deserialize_with = "deserialize_opt_snowflake")]
    id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProfileThemeSection {
    #[serde(default, deserialize_with = "deserialize_bounded_theme_colors")]
    theme_colors: Vec<u32>,
}

fn is_valid_snowflake(id: &str) -> bool {
    (17..=22).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok_and(|n| n > 0)
}

fn parse_u64_snowflake(v: u64) -> Option<String> {
    if v < 10_000_000_000_000_000 {
        return None;
    }
    let s = v.to_string();
    is_valid_snowflake(&s).then_some(s)
}

fn has_theme_colors(section: Option<&ProfileThemeSection>) -> bool {
    section.is_some_and(|s| !s.theme_colors.is_empty())
}

fn build_css(tracked_count: usize) -> String {
    format!(
        "{NO_PROFILE_THEMES_CSS}:root {{ --phencord-no-profile-themes-count: {tracked_count}; }}\n"
    )
}

/// Removes Nitro profile themes from everyone except the current user.
#[phencord_sdk::plugin_v2(
    id = "noProfileThemes",
    name = "NoProfileThemes",
    description = "Completely removes Nitro profile themes from everyone but yourself",
    authors = ["aerosstube"],
    tags = ["Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, Gateway],
    needs_v2 = [ClientPolicy, DiscordRestIntercept],
    hooks = [AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct NoProfileThemesPlugin {
    active: bool,
    themed_foreign_profiles: HashSet<String>,
    profile_order: VecDeque<String>,
}

impl NoProfileThemesPlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_tracked_foreign(&self, user_id: &str) -> bool {
        self.themed_foreign_profiles.contains(user_id)
    }

    pub fn tracked_foreign_count(&self) -> usize {
        self.themed_foreign_profiles.len()
    }

    fn record_foreign_profile(&mut self, user_id: &str) -> bool {
        if self.themed_foreign_profiles.contains(user_id) {
            return false;
        }
        while self.profile_order.len() >= MAX_TRACKED_PROFILES {
            if let Some(old) = self.profile_order.pop_front() {
                self.themed_foreign_profiles.remove(&old);
            }
        }
        let owned = user_id.to_owned();
        self.profile_order.push_back(owned.clone());
        self.themed_foreign_profiles.insert(owned);
        true
    }
}

impl Plugin for NoProfileThemesPlugin {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        NoProfileThemesPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for NoProfileThemesPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        NoProfileThemesPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.policy()
            .set_client_ui_policy(POLICY_NO_PROFILE_THEMES, None, None)?;
        if let Err(err) = cx
            .rest()
            .subscribe_rest_responses(&[RestInterceptClass::UserProfile])
        {
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.themed_foreign_profiles.clear();
        self.profile_order.clear();
        if let Err(err) = cx.ui().set_css(&build_css(0)) {
            let _ = cx.rest().subscribe_rest_responses(&[]);
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        self.themed_foreign_profiles.clear();
        self.profile_order.clear();
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.policy().set_client_ui_policy(0, None, None);
        let _ = cx.ui().clear_css();
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.active
            || ev.class != RestInterceptClass::UserProfile
            || !(200..300).contains(&ev.status_code)
        {
            return Verdict::Pass;
        }
        let Ok(payload) = serde_json::from_str::<UserProfilePayload>(&ev.body_json) else {
            return Verdict::Pass;
        };
        if !has_theme_colors(payload.user_profile.as_ref())
            && !has_theme_colors(payload.guild_member_profile.as_ref())
        {
            return Verdict::Pass;
        }
        let Some(uid) = payload.user.and_then(|u| u.id) else {
            return Verdict::Pass;
        };
        // Keep own profile intact; skip when account ownership cannot be confirmed.
        if !matches!(cx.gateway().is_own_account(&uid), Ok(false)) {
            return Verdict::Pass;
        }
        if self.record_foreign_profile(&uid) {
            let _ = cx.ui().set_css(&build_css(self.themed_foreign_profiles.len()));
        }
        Verdict::Pass
    }
}

#[cfg(test)]
mod tests;
