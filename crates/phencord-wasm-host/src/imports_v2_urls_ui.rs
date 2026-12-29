//! ABI v2 WIT host imports: `types-v2`, `host-urls`, and `host-ui-tap`.

#![forbid(unsafe_code)]

use phencord_sdk::types_v2::GrantV2;

use crate::{
   bindings::phencord::plugin::types as wt,
   bindings_v3::phencord::plugin0_3_0::{
      host_ui_tap,
      host_urls,
      types_v2,
   },
   convert::host_error_to_wit,
   convert_v2::url_confirm_policy_from_wit,
   convert_v2_ui::{
      menu_kind_from_wit,
      ui_target_from_wit,
   },
   limits::MAX_ID_BYTES,
   security_v2::{
      MAX_PANEL_SNAPSHOT_BYTES,
      MAX_PANELS,
      validate_url_confirm_policy,
   },
   security_v2_ops::{
      MAX_MENU_KINDS,
      MAX_UI_TARGETS,
      MAX_UI_TEXT_SCOPES,
   },
   security_v2_validate::validate_ui_targets,
   store_state::PluginStoreState,
};

impl types_v2::Host for PluginStoreState {}

fn validate_panel_id(id: &str) -> Result<(), wt::HostError> {
   if id.is_empty() || id.len() > MAX_ID_BYTES || id.bytes().any(|b| b == 0) {
      Err(wt::HostError::InvalidArgument)
   } else {
      Ok(())
   }
}

impl host_urls::Host for PluginStoreState {
   fn set_url_intercept_enabled(&mut self, enabled: bool) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::OpenUrl, "host-urls::set-url-intercept-enabled")
         .map_err(host_error_to_wit)?;
      self
         .backend
         .set_url_intercept_enabled(&self.plugin_id, enabled)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_url_intercept = enabled;
      Ok(())
   }

   fn set_url_confirm_policy(
      &mut self,
      policy: Option<host_urls::UrlConfirmPolicy>,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::OpenUrl, "host-urls::set-url-confirm-policy")
         .map_err(host_error_to_wit)?;
      let converted = policy.map(url_confirm_policy_from_wit);
      if let Some(ref p) = converted {
         validate_url_confirm_policy(p).map_err(host_error_to_wit)?;
      }
      self
         .backend
         .set_url_confirm_policy(&self.plugin_id, converted.as_ref())
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_url_confirm_policy = converted.is_some();
      Ok(())
   }
}

impl host_ui_tap::Host for PluginStoreState {
   fn set_ui_targets(&mut self, targets: Vec<host_ui_tap::UiTarget>) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::UiTapLayout, "host-ui-tap::set-ui-targets")
         .map_err(host_error_to_wit)?;
      if targets.len() > MAX_UI_TARGETS {
         return Err(wt::HostError::LimitExceeded);
      }
      let converted: Vec<_> = targets.into_iter().map(ui_target_from_wit).collect();
      validate_ui_targets(&converted).map_err(host_error_to_wit)?;
      self
         .backend
         .set_ui_targets(&self.plugin_id, &converted)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_ui_targets = !converted.is_empty();
      Ok(())
   }

   fn set_sidebar_collapsed(&mut self, collapsed: bool) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::UiTapLayout, "host-ui-tap::set-sidebar-collapsed")
         .map_err(host_error_to_wit)?;
      self
         .backend
         .set_sidebar_collapsed(&self.plugin_id, collapsed)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_sidebar_collapsed = collapsed;
      Ok(())
   }

   fn set_ui_text_scopes(
      &mut self,
      scopes: Vec<host_ui_tap::UiTarget>,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::UiTapText, "host-ui-tap::set-ui-text-scopes")
         .map_err(host_error_to_wit)?;
      if scopes.len() > MAX_UI_TEXT_SCOPES {
         return Err(wt::HostError::LimitExceeded);
      }
      let converted: Vec<_> = scopes.into_iter().map(ui_target_from_wit).collect();
      validate_ui_targets(&converted).map_err(host_error_to_wit)?;
      self
         .backend
         .set_ui_text_scopes(&self.plugin_id, &converted)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_ui_text_scopes = !converted.is_empty();
      Ok(())
   }

   fn notify_view(&mut self, view_id: u64) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(GrantV2::UiTapLayout, "host-ui-tap::notify-view")
         .map_err(host_error_to_wit)?;
      let now_ms = self.backend.now_ms();
      if !self.refresh_limiter.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      self
         .backend
         .notify_view(&self.plugin_id, view_id)
         .map_err(host_error_to_wit)
   }

   fn register_menu_contributor(
      &mut self,
      kinds: Vec<host_ui_tap::MenuKind>,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::ContextMenus,
            "host-ui-tap::register-menu-contributor",
         )
         .map_err(host_error_to_wit)?;
      if kinds.len() > MAX_MENU_KINDS {
         return Err(wt::HostError::LimitExceeded);
      }
      let mut converted = Vec::with_capacity(kinds.len());
      for kind in kinds.into_iter().map(menu_kind_from_wit) {
         if !converted.contains(&kind) {
            converted.push(kind);
         }
      }
      self
         .backend
         .register_menu_contributor(&self.plugin_id, &converted)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_menu_contributors = !converted.is_empty();
      Ok(())
   }

   fn unregister_menu_contributors(&mut self) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::ContextMenus,
            "host-ui-tap::unregister-menu-contributors",
         )
         .map_err(host_error_to_wit)?;
      self
         .backend
         .unregister_menu_contributors(&self.plugin_id)
         .map_err(host_error_to_wit)?;
      self.owned_v2.has_menu_contributors = false;
      Ok(())
   }

   fn publish_panel_snapshot(
      &mut self,
      panel_id: String,
      snapshot_json: String,
   ) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::SettingsPanelSnapshot,
            "host-ui-tap::publish-panel-snapshot",
         )
         .map_err(host_error_to_wit)?;
      validate_panel_id(&panel_id)?;
      if snapshot_json.len() > MAX_PANEL_SNAPSHOT_BYTES {
         return Err(wt::HostError::LimitExceeded);
      }
      let now_ms = self.backend.now_ms();
      if !self.panel_limiter.try_acquire(now_ms) {
         return Err(wt::HostError::LimitExceeded);
      }
      if !self.owned_v2.panels.contains(&panel_id) && self.owned_v2.panels.len() >= MAX_PANELS {
         return Err(wt::HostError::LimitExceeded);
      }
      let parsed: serde_json::Value =
         serde_json::from_str(&snapshot_json).map_err(|_| wt::HostError::InvalidArgument)?;
      if !parsed.is_object() && !parsed.is_array() {
         return Err(wt::HostError::InvalidArgument);
      }
      self
         .backend
         .publish_panel_snapshot(&self.plugin_id, &panel_id, &snapshot_json)
         .map_err(host_error_to_wit)?;
      self.owned_v2.panels.insert(panel_id);
      Ok(())
   }

   fn clear_panel_snapshot(&mut self, panel_id: String) -> Result<(), wt::HostError> {
      self
         .require_grant_v2(
            GrantV2::SettingsPanelSnapshot,
            "host-ui-tap::clear-panel-snapshot",
         )
         .map_err(host_error_to_wit)?;
      validate_panel_id(&panel_id)?;
      self
         .backend
         .clear_panel_snapshot(&self.plugin_id, &panel_id)
         .map_err(host_error_to_wit)?;
      self.owned_v2.panels.remove(&panel_id);
      Ok(())
   }
}
