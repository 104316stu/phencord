//! WASM `@0.2.0` port of `VencordToolbox` (`vencordToolbox`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings, ToastKind, UiActionEvent, UiElement, UiIconButtonSpec, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiTarget,
};
use serde::Serialize;

pub const PANEL_ID: &str = "vencordToolbox";
pub const ANCHOR_TITLE_BAR_INBOX: &str = "title-bar-inbox";
pub const TOOLBOX_ICON: &str = "Wrench";
pub const TOOLBOX_TOOLTIP: &str = "Phencord Toolbox";
pub const MAX_TOOLTIP_BYTES: usize = 256;

pub const ACTION_TOGGLE_PANEL: &str = "toggle_toolbox";
pub const ACTION_COPY_DIAGNOSTICS: &str = "copy_diagnostics";
pub const ACTION_TOGGLE_QUICK_CSS: &str = "toggle_quick_css";
pub const ACTION_REFRESH_UI: &str = "refresh_ui";
pub const ACTION_OPEN_PLUGINS: &str = "open_plugins";

const TARGET_INBOX: u16 = 0;

const QUICK_CSS_MARKER: &str = ":root { --phencord-toolbox-quick-css: 1; }\n";

/// Catalog settings for `VencordToolbox` (1-to-1 with `plugins/catalog/entries_c.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct VencordToolboxSettings {
    #[setting(
        key = "showPluginMenu",
        label = "Show Plugin Menu",
        description = "Show the plugins menu in the toolbox",
        default = true,
        requires_restart = false
    )]
    pub show_plugin_menu: bool,
}

#[derive(Serialize)]
struct ToolboxActionItem {
    id: &'static str,
    label: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolboxPanelSnapshot {
    open: bool,
    show_plugin_menu: bool,
    quick_css_enabled: bool,
    active_section: &'static str,
    quick_actions: Vec<ToolboxActionItem>,
}

/// Clamps a tooltip string to `<= 256` UTF-8 bytes on a char boundary.
pub fn clamp_tooltip(raw: &str) -> String {
    if raw.len() <= MAX_TOOLTIP_BYTES {
        return raw.to_owned();
    }
    let mut end = MAX_TOOLTIP_BYTES;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    raw[..end].to_owned()
}

/// Single verified titlebar anchor matching `title-bar-inbox`.
pub fn toolbox_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        ANCHOR_TITLE_BAR_INBOX.to_owned(),
    ))]
}

#[phencord_sdk::plugin_v2(
    id = "vencordToolbox",
    name = "VencordToolbox",
    description = "Adds a button to the titlebar that houses Vencord quick actions",
    authors = ["aerosstube"],
    tags = ["Utility", "Developers"],
    default_enabled = false,
    requires_restart = false,
    needs = [Notifications, DynamicTheme],
    needs_v2 = [UiTapLayout, SettingsPanelSnapshot, ClipboardWrite],
    hooks = [UiLayout, UiAction],
)]
#[derive(Debug, Default)]
pub struct VencordToolbox {
    enabled: bool,
    panel_open: bool,
    quick_css_enabled: bool,
    active_section: &'static str,
}

impl VencordToolbox {
    pub fn is_panel_open(&self) -> bool {
        self.panel_open
    }

    pub fn is_quick_css_enabled(&self) -> bool {
        self.quick_css_enabled
    }

    fn build_snapshot_json(&self, show_plugin_menu: bool) -> Option<String> {
        let mut quick_actions = Vec::with_capacity(4);
        quick_actions.push(ToolboxActionItem {
            id: ACTION_COPY_DIAGNOSTICS,
            label: "Copy Diagnostics",
        });
        quick_actions.push(ToolboxActionItem {
            id: ACTION_TOGGLE_QUICK_CSS,
            label: if self.quick_css_enabled {
                "Disable Quick CSS"
            } else {
                "Enable Quick CSS"
            },
        });
        quick_actions.push(ToolboxActionItem {
            id: ACTION_REFRESH_UI,
            label: "Refresh UI",
        });
        if show_plugin_menu {
            quick_actions.push(ToolboxActionItem {
                id: ACTION_OPEN_PLUGINS,
                label: "Plugins Menu",
            });
        }
        let section = if self.active_section.is_empty() {
            "actions"
        } else {
            self.active_section
        };
        let snap = ToolboxPanelSnapshot {
            open: self.panel_open,
            show_plugin_menu,
            quick_css_enabled: self.quick_css_enabled,
            active_section: section,
            quick_actions,
        };
        serde_json::to_string(&snap).ok()
    }

    fn publish_snapshot(&self, cx: &mut CxV2<'_, VencordToolboxSettings>) {
        let show_plugin_menu = cx.settings().show_plugin_menu;
        if let Some(json) = self.build_snapshot_json(show_plugin_menu) {
            let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
        }
    }

    fn diagnostics_text(&self, show_plugin_menu: bool) -> String {
        format!(
            "Phencord Toolbox Diagnostics\nplugin=vencordToolbox\nversion={}\npanelOpen={}\nquickCssEnabled={}\nshowPluginMenu={}",
            env!("CARGO_PKG_VERSION"),
            self.panel_open,
            self.quick_css_enabled,
            show_plugin_menu
        )
    }
}

impl Plugin for VencordToolbox {
    type Settings = VencordToolboxSettings;

    fn manifest() -> PluginManifest {
        VencordToolbox::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for VencordToolbox {
    fn manifest_v2() -> PluginManifestV2 {
        VencordToolbox::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        cx.ui_tap().set_ui_targets(&toolbox_targets())?;
        self.enabled = true;
        self.panel_open = false;
        self.quick_css_enabled = false;
        self.active_section = "actions";
        self.publish_snapshot(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.panel_open = false;
        self.quick_css_enabled = false;
        self.active_section = "actions";
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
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
        if !cx.settings().show_plugin_menu && self.active_section == "plugins" {
            self.active_section = "actions";
        }
        self.publish_snapshot(cx);
    }

    fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
        if !self.enabled || node.matched_target_idx != TARGET_INBOX {
            return Vec::new();
        }
        vec![UiOp::PushElement(UiElement::Leaf(
            UiLeafElement::IconButton(UiIconButtonSpec {
                action_id: ACTION_TOGGLE_PANEL.to_owned(),
                icon_name: TOOLBOX_ICON.to_owned(),
                tooltip: Some(clamp_tooltip(TOOLBOX_TOOLTIP)),
                target_id: None,
                payload_json: None,
                color: None,
                active: self.panel_open,
            }),
        ))]
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled {
            return;
        }
        match action.action_id.as_str() {
            ACTION_TOGGLE_PANEL => {
                self.panel_open = !self.panel_open;
                self.active_section = "actions";
                self.publish_snapshot(cx);
                let msg = if self.panel_open {
                    "Toolbox opened"
                } else {
                    "Toolbox closed"
                };
                let _ = cx.system().show_typed_toast(msg, ToastKind::Info);
            }
            ACTION_COPY_DIAGNOSTICS => {
                let diag = self.diagnostics_text(cx.settings().show_plugin_menu);
                let copied = cx.system().copy_text(&diag).unwrap_or(false);
                let (msg, kind) = if copied {
                    ("Diagnostics copied", ToastKind::Success)
                } else {
                    ("Failed to copy diagnostics", ToastKind::Failure)
                };
                let _ = cx.system().show_typed_toast(msg, kind);
            }
            ACTION_TOGGLE_QUICK_CSS => {
                self.quick_css_enabled = !self.quick_css_enabled;
                let res = if self.quick_css_enabled {
                    cx.ui().set_css(QUICK_CSS_MARKER)
                } else {
                    cx.ui().clear_css()
                };
                if res.is_err() {
                    self.quick_css_enabled = !self.quick_css_enabled;
                    let _ = cx
                        .system()
                        .show_typed_toast("Could not update Quick CSS", ToastKind::Failure);
                    return;
                }
                self.publish_snapshot(cx);
                let msg = if self.quick_css_enabled {
                    "Quick CSS enabled"
                } else {
                    "Quick CSS disabled"
                };
                let _ = cx.system().show_typed_toast(msg, ToastKind::Success);
            }
            ACTION_REFRESH_UI => {
                let (msg, kind) = if cx.ui().request_refresh().is_ok() {
                    ("UI refreshed", ToastKind::Success)
                } else {
                    ("Failed to refresh UI", ToastKind::Failure)
                };
                let _ = cx.system().show_typed_toast(msg, kind);
            }
            ACTION_OPEN_PLUGINS => {
                if !cx.settings().show_plugin_menu {
                    return;
                }
                self.panel_open = true;
                self.active_section = "plugins";
                self.publish_snapshot(cx);
                let _ = cx
                    .system()
                    .show_typed_toast("Plugins menu: Settings > Phencord > Plugins", ToastKind::Info);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
