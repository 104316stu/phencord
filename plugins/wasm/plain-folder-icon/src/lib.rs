//! WASM `@0.2.0` port of `PlainFolderIcon` (`plainFolderIcon`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod folder_colors;

use folder_colors::FolderColorCache;
use phencord_sdk::{
    Cx, CxV2, GatewayEvent, NoSettings, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, UiAncestorInfo, UiColor, UiElement, UiIconSpec, UiLeafElement, UiLeafTarget,
    UiNodeSnapshot, UiOp, UiTarget,
};

pub const BLOB_MASK_ID: &str = "mana_gpui::components::blob_mask::BlobMask";
const FOLDER_FACE_ICON_PX: f32 = 24.0;
const MAX_REMOVALS_PER_NODE: u32 = 15;

pub const DYNAMIC_CSS: &str = "\
:root {\n\
    --phencord-plain-folder-icon: 1;\n\
    --guild-folder-preview-display: none;\n\
}\n\
[class*=\"closedFolderIconWrapper\"],\n\
[class*=\"folderPreview\"],\n\
[class*=\"folderPreviewGuildIcon\"] {\n\
    display: none !important;\n\
    visibility: hidden !important;\n\
}\n\
[class*=\"folderIconWrapper\"] > svg,\n\
[class*=\"expandedFolderIconWrapper\"] > svg {\n\
    display: block !important;\n\
    opacity: 1 !important;\n\
}\n";

/// Targets the `BlobMask` tile used for closed guild folders (supports `id` or `automation_id`).
pub fn plain_folder_targets() -> Vec<UiTarget> {
    vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
        BLOB_MASK_ID.to_owned(),
    ))]
}

/// Builds the non-interactive folder glyph rendered in place of the mini-guild preview grid.
pub fn plain_folder_icon_element(tint_rgb: Option<u32>) -> UiElement {
    let color = tint_rgb
        .filter(|&rgb| (rgb & 0x00FF_FFFF) != 0)
        .map(|rgb| UiColor::Rgba(((rgb & 0x00FF_FFFF) << 8) | 0xFF))
        .unwrap_or_else(|| UiColor::SemanticToken("normal".to_owned()));
    UiElement::Leaf(UiLeafElement::Icon(UiIconSpec {
        icon_name: "Folder".to_owned(),
        size_px: Some(FOLDER_FACE_ICON_PX),
        color: Some(color),
        tooltip: None,
    }))
}

fn parse_prefixed_u64(s: &str, prefix: &str) -> Option<u64> {
    let head = s.strip_prefix(prefix)?.split(['-', '.']).next()?;
    if head.is_empty() || !head.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    head.parse::<u64>().ok().filter(|&n| n != 0)
}

fn find_folder_ancestor(ancestors: &[UiAncestorInfo]) -> Option<Option<u64>> {
    for anc in ancestors {
        let id = anc.id_name.as_deref();
        let auto = anc.automation_id.as_deref();
        if id == Some("folder") || auto == Some("folder") {
            return Some(anc.id_number.filter(|&n| n != 0));
        }
        if let Some(n) = id
            .and_then(|s| parse_prefixed_u64(s, "folder-"))
            .or_else(|| auto.and_then(|s| parse_prefixed_u64(s, "folder-")))
        {
            return Some(Some(n));
        }
    }
    None
}

#[phencord_sdk::plugin_v2(
    id = "plainFolderIcon",
    name = "PlainFolderIcon",
    description = "Dont show the small guild icons in folders",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, DynamicTheme],
    needs_v2 = [UiTapLayout],
    gateway_events = ["READY", "USER_SETTINGS_PROTO_UPDATE"],
    hooks = [GatewayEvent, UiLayout],
)]
#[derive(Debug, Default)]
pub struct PlainFolderIcon {
    enabled: bool,
    folder_colors: FolderColorCache,
}

impl PlainFolderIcon {
    pub fn folder_color(&self, folder_id: u64) -> Option<u32> {
        self.folder_colors.get(folder_id)
    }

    pub fn apply_enable(&mut self, cx: &mut CxV2<'_, NoSettings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.ui().set_css(DYNAMIC_CSS)?;
        cx.ui_tap().set_ui_targets(&plain_folder_targets())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, NoSettings>) {
        self.enabled = false;
        self.folder_colors.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
    }
}

impl Plugin for PlainFolderIcon {
    type Settings = NoSettings;

    fn manifest() -> PluginManifest {
        PlainFolderIcon::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_gateway_event(&mut self, cx: &mut Cx<'_, Self::Settings>, event: &GatewayEvent) {
        if !self.enabled {
            return;
        }
        if self
            .folder_colors
            .ingest_gateway(&event.name, &event.payload_json)
        {
            let _ = cx.ui().request_refresh();
        }
    }
}

impl PluginV2 for PlainFolderIcon {
    fn manifest_v2() -> PluginManifestV2 {
        PlainFolderIcon::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_ui(
        &mut self,
        _cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled || node.child_count < 2 {
            return Vec::new();
        }
        let Some(folder_id) = find_folder_ancestor(&node.ancestors) else {
            return Vec::new();
        };
        let bg_rgb = node
            .background_rgba
            .map(|rgba| rgba >> 8)
            .filter(|&rgb| rgb != 0);
        let tint = folder_id
            .and_then(|id| self.folder_colors.get(id))
            .or(bg_rgb);

        // Push the Folder icon before removing preview tiles so a failed push never empties it.
        let removals = (node.child_count - 1).min(MAX_REMOVALS_PER_NODE);
        let mut ops = Vec::with_capacity(1 + removals as usize);
        ops.push(UiOp::PushElement(plain_folder_icon_element(tint)));
        for _ in 0..removals {
            ops.push(UiOp::RemoveChild(1));
        }
        ops
    }
}

#[cfg(test)]
mod tests;
