//! Unit tests for `PlainFolderIcon` UI-tap rendering and ancestor gating.

use phencord_common::PhencordConfig;

use crate::plugins::api::{HookCaps, NativePlugin, PluginContext, Ui, UiColor};
use crate::ui_tap::{with_test_ui_node, TestNodeSpec, TestPathEntry};

use super::code_and_folders::{plain_folder_icon_ui, PlainFolderIconPlugin};

#[test]
fn plain_folder_icon_spec_uses_ui_tap_without_restart() {
    let plugin = PlainFolderIconPlugin;
    let spec = plugin.spec();
    assert!(!spec.requires_restart);
    assert!(spec.capabilities.contains(HookCaps::UI));
    assert!(!plugin.ui_targets().is_empty());
}

#[test]
fn plain_folder_icon_builds_non_interactive_folder_icon_with_optional_tint() {
    assert_eq!(
        plain_folder_icon_ui(None),
        Ui::Icon {
            icon: "Folder",
            size: 24.0,
            color: Some(UiColor::Normal),
        }
    );
    assert_eq!(
        plain_folder_icon_ui(Some(0)),
        Ui::Icon {
            icon: "Folder",
            size: 24.0,
            color: Some(UiColor::Normal),
        }
    );
    assert_eq!(
        plain_folder_icon_ui(Some(0x5865f2)),
        Ui::Icon {
            icon: "Folder",
            size: 24.0,
            color: Some(UiColor::Rgb(0x5865f2)),
        }
    );
}

#[test]
fn plain_folder_icon_ignores_non_folder_tiles_and_single_child_nodes() {
    let plugin = PlainFolderIconPlugin;
    let cfg = PhencordConfig::default();
    let ctx = PluginContext::new(plugin.spec(), &cfg);

    // Guild icon (not under `folder`) must not be touched or hidden.
    let outcome = with_test_ui_node(
        &TestNodeSpec {
            target: plugin.ui_targets()[0],
            id_name: None,
            id_number: None,
            label: None,
            background_rgb: Some(0x5865f2),
            own_path: &[],
            around_path: &[TestPathEntry::NamedInt("guild", 100)],
            child_count: 2,
        },
        |node| plugin.on_ui(node, &ctx),
    );
    assert!(!outcome.hidden);
    assert_eq!(outcome.click_listeners, 0);

    // Folder node with fewer than 2 children is skipped cleanly without panicking.
    let single = with_test_ui_node(
        &TestNodeSpec {
            target: plugin.ui_targets()[0],
            id_name: None,
            id_number: None,
            label: None,
            background_rgb: None,
            own_path: &[],
            around_path: &[TestPathEntry::NamedInt("folder", 777)],
            child_count: 1,
        },
        |node| plugin.on_ui(node, &ctx),
    );
    assert!(!single.hidden);
}
