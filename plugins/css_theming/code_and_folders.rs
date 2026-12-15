use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, Ui, UiColor, UiNode, UiTarget,
};

// ---------------------------------------------------------------------------
// 5. FixCodeblockGap (`fixCodeblockGap`)
// ---------------------------------------------------------------------------

const FIX_CODEBLOCK_GAP_SPEC: PluginSpec = PluginSpec {
    id: "fixCodeblockGap",
    name: "FixCodeblockGap",
    description: "Removes the gap between codeblocks and text below it",
    authors: &["aerosstube"],
    tags: &["Appearance"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    // Phoenix draws text right under a code block (lab, one line break). The only gap is a blank
    // line the author typed, and removing it changed the stored message, so the plugin edits nothing.
    capabilities: HookCaps::DYNAMIC_THEME,
    settings: &[],
};

pub(super) struct FixCodeblockGapPlugin;

impl NativePlugin for FixCodeblockGapPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &FIX_CODEBLOCK_GAP_SPEC
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ":root {\n\
             \x20   --phencord-codeblock-gap: 0px;\n\
             }\n\
             [class*=\"markup\"] pre {\n\
             \x20   margin-top: 4px !important;\n\
             \x20   margin-bottom: 0 !important;\n\
             }\n\
             [class*=\"markup\"] pre > code {\n\
             \x20   padding-top: 6px !important;\n\
             \x20   padding-bottom: 6px !important;\n\
             \x20   margin-bottom: 0 !important;\n\
             }\n\
             [class*=\"markup\"] pre + br,\n\
             [class*=\"codeContainer\"] + br {\n\
             \x20   display: none !important;\n\
             }\n"
            .to_owned(),
        )
    }

}

// ---------------------------------------------------------------------------
// 8. PlainFolderIcon (`plainFolderIcon`)
// ---------------------------------------------------------------------------

const PLAIN_FOLDER_ICON_SPEC: PluginSpec = PluginSpec {
    id: "plainFolderIcon",
    name: "PlainFolderIcon",
    description: "Dont show the small guild icons in folders",
    authors: &["aerosstube"],
    tags: &["Appearance", "Customisation"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::UI.0 | HookCaps::DYNAMIC_THEME.0),
    settings: &[],
};

const NAV_ITEM_TEXT: UiTarget = UiTarget::Id("nav-item-text");
const PLAIN_FOLDER_TARGETS: &[UiTarget] = &[UiTarget::ParentOf(&NAV_ITEM_TEXT)];
const FOLDER_FACE_ICON_PX: f32 = 24.0;

/// Builds the non-interactive folder glyph rendered in place of the mini-guild preview grid.
pub(super) fn plain_folder_icon_ui(tint_rgb: Option<u32>) -> Ui {
    let color = tint_rgb
        .filter(|&rgb| rgb != 0)
        .map(UiColor::Rgb)
        .unwrap_or(UiColor::Normal);
    Ui::icon("Folder", FOLDER_FACE_ICON_PX).color(color)
}

pub(super) struct PlainFolderIconPlugin;

impl NativePlugin for PlainFolderIconPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &PLAIN_FOLDER_ICON_SPEC
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        PLAIN_FOLDER_TARGETS
    }

    fn on_ui(&self, node: &mut UiNode<'_>, _ctx: &PluginContext<'_>) {
        // Match only the inner 48x48 face wrapper inside a guild rail `folder#<id>` tile,
        // leaving Home and standalone guild icons untouched.
        if !node.has_ancestor(UiTarget::Id("folder")) || node.len() < 2 {
            return;
        }
        // Child 0 is the 1x1 `nav-item-text` label; child 1 holds the BlobMask mini-guild preview.
        // Removing child 1 and inserting a non-interactive `Ui::Icon` preserves `folder#<id>`'s
        // native mouse-down toggle handler.
        let tint = node.background();
        if node.remove(1) {
            let _ = node.push(&plain_folder_icon_ui(tint));
        }
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ":root {\n\
             \x20   --phencord-plain-folder-icon: 1;\n\
             \x20   --guild-folder-preview-display: none;\n\
             }\n\
             [class*=\"closedFolderIconWrapper\"],\n\
             [class*=\"folderPreview\"],\n\
             [class*=\"folderPreviewGuildIcon\"] {\n\
             \x20   display: none !important;\n\
             \x20   visibility: hidden !important;\n\
             }\n\
             [class*=\"folderIconWrapper\"] > svg,\n\
             [class*=\"expandedFolderIconWrapper\"] > svg {\n\
             \x20   display: block !important;\n\
             \x20   opacity: 1 !important;\n\
             }\n"
            .to_owned(),
        )
    }
}

// ---------------------------------------------------------------------------
// 10. ThemeAttributes (`themeAttributes`)
// ---------------------------------------------------------------------------

const THEME_ATTRIBUTES_SPEC: PluginSpec = PluginSpec {
    id: "themeAttributes",
    name: "ThemeAttributes",
    description: "Adds data attributes to various elements for theming purposes",
    authors: &["aerosstube"],
    tags: &["Appearance", "Customisation"],
    required: false,
    hidden: false,
    requires_restart: true,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::DYNAMIC_THEME,
    settings: &[],
};

pub(super) struct ThemeAttributesPlugin;

impl NativePlugin for ThemeAttributesPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &THEME_ATTRIBUTES_SPEC
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ":root {\n\
             \x20   --vc-theme-attributes: 1;\n\
             }\n\
             [data-author-self=\"true\"],\n\
             [data-is-self=\"true\"] {\n\
             \x20   --vc-message-is-self: 1;\n\
             }\n\
             [data-author-id] {\n\
             \x20   --vc-message-has-author: 1;\n\
             }\n\
             [data-tab-id] {\n\
             \x20   --vc-settings-tab-attributed: 1;\n\
             }\n\
             [data-avatar-id] {\n\
             \x20   --vc-avatar-attributed: 1;\n\
             }\n"
            .to_owned(),
        )
    }
}
