//! `betterFolders` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
    Settings,
};

/// `POLICY_BETTER_FOLDERS_CLOSE_OTHERS` bit matching `phencord_host::plugin_bus::wave3_policy`.
pub const POLICY_BETTER_FOLDERS_CLOSE_OTHERS: u32 = 1 << 10;

/// Exact 9 declarative settings matching the `betterFolders` catalog entry 1-to-1.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct BetterFoldersSettings {
    #[setting(
        key = "sidebar",
        label = "Sidebar",
        description = "Display servers from folder on dedicated sidebar",
        default = true,
        requires_restart = true
    )]
    pub sidebar: bool,
    #[setting(
        key = "sidebarAnim",
        label = "Sidebar Anim",
        description = "Animate opening the folder sidebar",
        default = true
    )]
    pub sidebar_anim: bool,
    #[setting(
        key = "closeAllFolders",
        label = "Close All Folders",
        description = "Close all folders when selecting a server not in a folder",
        default = false
    )]
    pub close_all_folders: bool,
    #[setting(
        key = "closeAllHomeButton",
        label = "Close All Home Button",
        description = "Close all folders when clicking on the home button",
        default = false,
        requires_restart = true
    )]
    pub close_all_home_button: bool,
    #[setting(
        key = "closeOthers",
        label = "Close Others",
        description = "Close other folders when opening a folder",
        default = false
    )]
    pub close_others: bool,
    #[setting(
        key = "closeServerFolder",
        label = "Close Server Folder",
        description = "Close folder when selecting a server in that folder",
        default = false
    )]
    pub close_server_folder: bool,
    #[setting(
        key = "forceOpen",
        label = "Force Open",
        description = "Force a folder to open when switching to a server of that folder",
        default = false
    )]
    pub force_open: bool,
    #[setting(
        key = "keepIcons",
        label = "Keep Icons",
        description = "Keep showing guild icons in the primary guild bar folder when it's open in the BetterFolders sidebar",
        default = false,
        requires_restart = true
    )]
    pub keep_icons: bool,
    #[setting(
        key = "showFolderIcon",
        label = "Show Folder Icon",
        description = "Show the folder icon above the folder guilds in the BetterFolders sidebar",
        default = "1",
        options = [
            ("Never", "0"),
            ("Always", "1"),
            ("When more than one folder is expanded", "2"),
        ],
        requires_restart = true
    )]
    pub show_folder_icon: String,
}

impl Default for BetterFoldersSettings {
    fn default() -> Self {
        Self {
            sidebar: true,
            sidebar_anim: true,
            close_all_folders: false,
            close_all_home_button: false,
            close_others: false,
            close_server_folder: false,
            force_open: false,
            keep_icons: false,
            show_folder_icon: "1".to_owned(),
        }
    }
}

/// Returns `POLICY_BETTER_FOLDERS_CLOSE_OTHERS` strictly when `closeOthers == true`.
pub fn policy_bits(settings: &BetterFoldersSettings) -> u32 {
    if settings.close_others {
        POLICY_BETTER_FOLDERS_CLOSE_OTHERS
    } else {
        0
    }
}

fn sanitize_folder_icon_mode(value: &str) -> &'static str {
    match value {
        "0" => "0",
        "2" => "2",
        _ => "1",
    }
}

/// Builds non-destructive CSS exposing folder sidebar settings.
pub fn build_css(s: &BetterFoldersSettings) -> String {
    let icon_mode = sanitize_folder_icon_mode(&s.show_folder_icon);
    let anim = if s.sidebar_anim { "" } else {
        "[class*=\"expandedFolderBackground\"], [class*=\"folderGroup\"] { transition: none !important; animation: none !important; }\n"
    };
    format!(
        "/* Phencord: BetterFolders */\n\
         :root {{\n\
           --phencord-bf-sidebar: {};\n\
           --phencord-bf-sidebar-anim: {};\n\
           --phencord-bf-close-all-folders: {};\n\
           --phencord-bf-close-all-home: {};\n\
           --phencord-bf-close-others: {};\n\
           --phencord-bf-close-server-folder: {};\n\
           --phencord-bf-force-open: {};\n\
           --phencord-bf-keep-icons: {};\n\
           --phencord-bf-show-folder-icon: {icon_mode};\n\
         }}\n\
         {anim}",
        u8::from(s.sidebar),
        u8::from(s.sidebar_anim),
        u8::from(s.close_all_folders),
        u8::from(s.close_all_home_button),
        u8::from(s.close_others),
        u8::from(s.close_server_folder),
        u8::from(s.force_open),
        u8::from(s.keep_icons),
    )
}

fn apply_setting_update(
    s: &mut BetterFoldersSettings,
    cx: &mut CxV2<'_, BetterFoldersSettings>,
    key: &str,
    value: &SettingValue,
) -> bool {
    let read_b = |cx: &mut CxV2<'_, BetterFoldersSettings>, pick: fn(&BetterFoldersSettings) -> bool| {
        match value {
            SettingValue::Bool(v) => *v,
            _ => {
                cx.reload_settings();
                pick(cx.settings())
            }
        }
    };
    match key {
        "sidebar" => s.sidebar = read_b(cx, |x| x.sidebar),
        "sidebarAnim" => s.sidebar_anim = read_b(cx, |x| x.sidebar_anim),
        "closeAllFolders" => s.close_all_folders = read_b(cx, |x| x.close_all_folders),
        "closeAllHomeButton" => s.close_all_home_button = read_b(cx, |x| x.close_all_home_button),
        "closeOthers" => s.close_others = read_b(cx, |x| x.close_others),
        "closeServerFolder" => s.close_server_folder = read_b(cx, |x| x.close_server_folder),
        "forceOpen" => s.force_open = read_b(cx, |x| x.force_open),
        "keepIcons" => s.keep_icons = read_b(cx, |x| x.keep_icons),
        "showFolderIcon" => {
            s.show_folder_icon = match value {
                SettingValue::String(v) => sanitize_folder_icon_mode(v).to_owned(),
                _ => {
                    cx.reload_settings();
                    sanitize_folder_icon_mode(&cx.settings().show_folder_icon).to_owned()
                }
            };
        }
        _ => return false,
    }
    true
}

/// Drives Phencord's `folder_toggle` -> `folder_collapse_all` detour when
/// `closeOthers` is enabled.
#[phencord_sdk::plugin_v2(
    id = "betterFolders",
    name = "BetterFolders",
    description = "Shows server folders on dedicated sidebar and adds folder related improvements",
    authors = ["aerosstube"],
    tags = ["Organisation", "Servers", "Appearance"],
    default_enabled = false,
    requires_restart = true,
    needs = [DynamicTheme],
    needs_v2 = [ClientPolicy],
)]
#[derive(Debug, Default)]
pub struct BetterFoldersPlugin {
    active: bool,
    settings: BetterFoldersSettings,
}

impl BetterFoldersPlugin {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn current_settings(&self) -> &BetterFoldersSettings {
        &self.settings
    }
}

impl Plugin for BetterFoldersPlugin {
    type Settings = BetterFoldersSettings;

    fn manifest() -> PluginManifest {
        BetterFoldersPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for BetterFoldersPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        BetterFoldersPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let settings = cx.settings().clone();
        cx.policy()
            .set_client_ui_policy(policy_bits(&settings), None, None)?;
        if let Err(err) = cx.ui().set_css(&build_css(&settings)) {
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err.into());
        }
        self.settings = settings;
        self.active = true;
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.active = false;
        let _ = cx.policy().set_client_ui_policy(0, None, None);
        let _ = cx.ui().clear_css();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        value: &SettingValue,
    ) {
        if !self.active {
            return;
        }
        let mut next = self.settings.clone();
        if !apply_setting_update(&mut next, cx, key, value) {
            return;
        }
        let prev_bits = policy_bits(&self.settings);
        let next_bits = policy_bits(&next);
        if next_bits != prev_bits
            && cx
                .policy()
                .set_client_ui_policy(next_bits, None, None)
                .is_err()
        {
            return;
        }
        if cx.ui().set_css(&build_css(&next)).is_ok() {
            self.settings = next;
        } else if next_bits != prev_bits {
            let _ = cx.policy().set_client_ui_policy(prev_bits, None, None);
        }
    }
}

#[cfg(test)]
mod tests;
