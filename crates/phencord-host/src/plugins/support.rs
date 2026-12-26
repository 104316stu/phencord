//! Whether a plugin can work on this platform and Discord build, and how the
//! Plugins page says so.

use std::sync::Arc;

use super::availability::{
   TargetPlatform,
   UnavailabilityKind,
   cached_modal_notice,
   cached_partial_notice,
   cached_support,
};

/// Runtime support tier for a built-in Phencord plugin on Discord Phoenix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSupport {
   /// Works natively on Discord Phoenix (binary/bus/OS/UI/ManaTheme hook).
   Native,
   /// Works on other platforms/builds, but this platform or Discord scan lacks
   /// what it needs.
   UnavailableOnPlatform {
      platform: TargetPlatform,
      kind:     UnavailabilityKind,
      missing:  Arc<str>,
   },
}

impl PluginSupport {
   /// Returns `true` when the plugin has an active native implementation on
   /// this platform/build.
   pub fn is_working(&self) -> bool {
      matches!(self, Self::Native)
   }

   /// Returns `true` when this platform or running Discord build lacks what the
   /// plugin needs.
   #[cfg(test)]
   pub fn is_unavailable_on_platform(&self) -> bool {
      matches!(self, Self::UnavailableOnPlatform { .. })
   }

   /// Short badge text rendered on plugin cards for non-working plugins.
   pub fn card_badge(&self) -> Option<&'static str> {
      match self {
         Self::Native => None,
         Self::UnavailableOnPlatform { platform, kind, .. } => {
            Some(platform.unavailable_badge(*kind))
         },
      }
   }

   /// Human-readable reason string for logs and subsystem health status when
   /// unavailable.
   pub fn unavailable_reason(&self) -> Option<&str> {
      match self {
         Self::UnavailableOnPlatform { missing, .. } => Some(missing.as_ref()),
         _ => None,
      }
   }

   /// Detailed warning card `(title, body)` rendered inside the plugin
   /// info/settings modal.
   pub fn modal_notice(&self) -> Option<(Arc<str>, Arc<str>)> {
      match self {
         Self::Native => None,
         Self::UnavailableOnPlatform {
            platform,
            kind,
            missing,
         } => {
            let title = Arc::from(platform.unavailable_badge(*kind));
            let body = match kind {
               UnavailabilityKind::Scan => {
                  Arc::from(format!(
                     "This Discord build lacks {missing}, so Phencord attaches no hooks for this plugin."
                  ))
               },
               UnavailabilityKind::Os => {
                  Arc::from(format!(
                     "Phencord does not have {missing} on {} yet, so this plugin attaches no hooks here.",
                     platform.os.label()
                  ))
               },
               UnavailabilityKind::Arch => {
                  Arc::from(format!(
                     "This plugin depends on {missing}, which is not supported on {} yet, so its hooks will not be attached.",
                     platform.arch_label()
                  ))
               },
            };
            Some((title, body))
         },
      }
   }
}

/// Returns the cached Discord Phoenix runtime support status for `plugin_id`
/// without allocating.
pub fn plugin_support(plugin_id: &str) -> PluginSupport {
   cached_support(plugin_id).unwrap_or(PluginSupport::Native)
}

/// Returns the cached modal notice `(title, body)` for a `Native` plugin
/// running with partial hook or architecture support on this platform/build, or
/// `None` when fully supported.
pub fn plugin_partial_notice(plugin_id: &str) -> Option<(Arc<str>, Arc<str>)> {
   cached_partial_notice(plugin_id)
}

/// Returns the cached warning card `(title, body)` rendered by both the generic
/// plugin modal and the FakeNitro modal (status notice when non-Native, else
/// partial-availability notice).
pub fn plugin_modal_notice(plugin_id: &str) -> Option<(Arc<str>, Arc<str>)> {
   cached_modal_notice(plugin_id)
}
