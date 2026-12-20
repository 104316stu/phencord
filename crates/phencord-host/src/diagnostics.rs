//! Built-in host diagnostics report and local path redaction for Copy Debug
//! Info.

use std::collections::BTreeMap;

use phencord_common::{
   PhencordConfig,
   health,
};
use phencord_themes::ThemeEngine;
use serde::{
   Deserialize,
   Serialize,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupportDiagnosticsSnapshot {
   pub os:                         String,
   pub arch:                       String,
   pub safe_mode:                  bool,
   pub active_theme:               Option<String>,
   pub plugin_override_count:      usize,
   pub configured_enabled_plugins: Vec<String>,
   pub subsystem_states:           BTreeMap<String, String>,
}

/// Redacts OS user home directories and local filesystem paths from support
/// debug strings so usernames and machine paths are never leaked.
pub fn redact_local_paths(raw: &str) -> String {
   let mut text = raw.to_owned();
   for env_key in ["HOME", "USERPROFILE"] {
      if let Ok(home) = std::env::var(env_key) {
         let trimmed = home.trim_end_matches(['/', '\\']);
         if trimmed.len() >= 3 {
            text = text.replace(trimmed, "<home>");
         }
      }
   }

   for prefix in ["/Users/", "/home/"] {
      let mut out = String::with_capacity(text.len());
      let mut rest = text.as_str();
      while let Some(pos) = rest.find(prefix) {
         out.push_str(&rest[..pos]);
         let after = &rest[pos + prefix.len()..];
         let user_len = after
            .find([
               '/', '\\', ' ', '\t', '\n', '\r', '"', '\'', ')', '`', ',', ';',
            ])
            .unwrap_or(after.len());
         if user_len > 0 {
            out.push_str("<home>");
            rest = &after[user_len..];
         } else {
            out.push_str(prefix);
            rest = after;
         }
      }
      out.push_str(rest);
      text = out;
   }

   let mut out = String::with_capacity(text.len());
   let bytes = text.as_bytes();
   let mut i = 0usize;
   while i < bytes.len() {
      if i + 9 <= bytes.len()
         && bytes[i].is_ascii_alphabetic()
         && bytes[i + 1] == b':'
         && matches!(bytes[i + 2], b'\\' | b'/')
         && bytes[i + 3..i + 8].eq_ignore_ascii_case(b"users")
         && matches!(bytes[i + 8], b'\\' | b'/')
      {
         let after = &text[i + 9..];
         let user_len = after
            .find([
               '/', '\\', ' ', '\t', '\n', '\r', '"', '\'', ')', '`', ',', ';',
            ])
            .unwrap_or(after.len());
         if user_len > 0 {
            out.push_str("<home>");
            i += 9 + user_len;
            continue;
         }
      }
      if let Some(ch) = text[i..].chars().next() {
         out.push(ch);
         i += ch.len_utf8();
      } else {
         break;
      }
   }
   out
}

fn sanitize_theme_name_for_support(raw: &str) -> String {
   if raw.contains('/') || raw.contains('\\') {
      let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
      if !base.is_empty() {
         return base.to_owned();
      }
   }
   redact_local_paths(raw)
}

fn collect_support_snapshot(cfg: &PhencordConfig) -> SupportDiagnosticsSnapshot {
   let health_snap = health::snapshot();
   let theme_snap = ThemeEngine::global().snapshot();
   let mut configured_enabled: Vec<String> = cfg
      .plugins
      .iter()
      .filter_map(|(k, &v)| if v { Some(k.clone()) } else { None })
      .collect();
   if cfg.fake_nitro.enabled {
      configured_enabled.push("fakeNitro".to_owned());
   }
   configured_enabled.sort();
   configured_enabled.dedup();

   let subsystem_states = health_snap
      .subsystems
      .into_iter()
      .map(|(k, v)| {
         (
            k,
            format!("{:?}: {}", v.state, redact_local_paths(&v.detail)),
         )
      })
      .collect();

   SupportDiagnosticsSnapshot {
      os: std::env::consts::OS.to_owned(),
      arch: std::env::consts::ARCH.to_owned(),
      safe_mode: cfg.safe_mode || health_snap.safe_mode,
      active_theme: theme_snap
         .active_theme
         .map(|t| sanitize_theme_name_for_support(&t)),
      plugin_override_count: ThemeEngine::global().plugin_override_count(),
      configured_enabled_plugins: configured_enabled,
      subsystem_states,
   }
}

/// Debug report for a support request, built from live host state.
pub fn support_debug_report(cfg: &PhencordConfig) -> String {
   format_support_debug_report(&collect_support_snapshot(cfg))
}

pub fn format_support_debug_report(snap: &SupportDiagnosticsSnapshot) -> String {
   let theme = snap
      .active_theme
      .as_deref()
      .map(sanitize_theme_name_for_support)
      .unwrap_or_else(|| "none".to_owned());
   let mut lines = vec![
      "**Phencord Debug Info**".to_owned(),
      format!("- Platform: `{}/{}`", snap.os, snap.arch),
      format!("- Safe Mode: `{}`", snap.safe_mode),
      format!("- Active Theme: `{theme}`"),
      format!("- Theme Plugin Overrides: `{}`", snap.plugin_override_count),
      format!(
         "- Enabled Plugins (config): `{}`",
         snap.configured_enabled_plugins.len()
      ),
   ];
   for (name, status) in &snap.subsystem_states {
      lines.push(format!(
         "- Subsystem `{name}`: {}",
         redact_local_paths(status)
      ));
   }
   lines.join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn redacts_unix_and_windows_user_paths_and_formats_report() {
      assert_eq!(
         redact_local_paths("Loaded /Users/alice/phencord/theme.css and /home/bob/.config"),
         "Loaded <home>/phencord/theme.css and <home>/.config"
      );
      assert_eq!(
         redact_local_paths(r"Path C:\Users\eve\AppData\Roaming\phencord"),
         r"Path <home>\AppData\Roaming\phencord"
      );
      assert_eq!(
         redact_local_paths(r"D:\Документы\тема.css and C:\Users\Иван\AppData"),
         r"D:\Документы\тема.css and <home>\AppData"
      );
      assert_eq!(redact_local_paths(r"C:\Us€"), r"C:\Us€");

      let cfg = PhencordConfig::default();
      let report = support_debug_report(&cfg);
      assert!(report.contains("Phencord Debug Info"));
      assert!(report.contains("Enabled Plugins (config):"));
   }
}
