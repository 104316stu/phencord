//! Unified Native Plugin API for Phencord.
//!
//! Every built-in native plugin lives inside the top-level `plugins/` directory
//! and implements [`NativePlugin`]. Plugins declare their exact Vencord
//! metadata, tags, settings schema, and required [`HookCaps`]. Disabled plugins
//! NEVER activate, install ZERO native hooks, and consume ZERO runtime CPU or
//! memory.

#[path = "api/actions.rs"] pub mod actions;
#[path = "api/context.rs"] mod context;
#[path = "api/helpers.rs"] mod helpers;
#[path = "api/menus.rs"] pub mod menus;
#[path = "api/types.rs"] mod types;
#[path = "api/ui.rs"] mod ui;

#[cfg(test)]
#[allow(unused_imports)]
pub use context::take_test_clipboard;
#[allow(unused_imports)]
pub use context::{
   NativePlugin,
   PluginContext,
   save_plugin_store_async,
};
#[allow(unused_imports)]
pub use helpers::{
   deterministic_irc_color,
   filter_url_query_params,
   hsl_to_color,
   mutate_json_content,
   parse_hex_color,
   parse_id_list,
   rewrite_urls_in_text,
   snowflake_timestamp_ms,
   transform_outside_code,
   transform_segments,
};
#[allow(unused_imports)]
pub use types::{
   ALL_PLUGIN_TAGS,
   HookCaps,
   PluginSpec,
   SelectChoice,
   SettingDef,
   SettingKind,
   current_user_id,
   is_foreign_user,
   is_own_account,
   set_current_user_id_if_unknown,
   with_dispatch_user_id,
};
#[cfg(test)]
#[allow(unused_imports)]
pub use types::{
   THEME_TEST_LOCK,
   clear_current_user_id_for_tests,
   set_current_user_id,
};
#[allow(unused_imports)]
pub use ui::{
   DispatchPhase,
   MOD_ALT,
   MOD_CTRL,
   MOD_PLATFORM,
   MOD_SHIFT,
   MouseButton,
   Ui,
   UiAction,
   UiColor,
   UiMouseAction,
   UiTarget,
};

#[allow(unused_imports)]
pub use crate::ui_tap::{
   TextContext,
   UiNode,
   UiText,
};
