//! Cross-platform (`aarch64` & `x86_64`) signature locators for Discord Phoenix core actions:
//! - App update wrapper (`AppCell::borrow_mut`, `finish_update`, guard drop, `pending_updates` offset)
//! - Generic entity lookup (`EntityMap::read`) and one-view repaint (`App::notify`)
//! - Signed-in account & client pointers (`try_global::<Accounts>`, `first_account`, `shared_client`, `account_key`)
//! - Deep-link navigation (`handle_deep_link`)
//! - Composer / visible chat panes (`PlatformState`, `window_workspace`, `composer_mention`, offsets)
//! - Native toast & confirm dialog
//! - Discord clipboard (`ClipboardItem::new_string`, `App::write_to_clipboard`, `Task::detach`)
//! - External URL opener (`App::open_url`)

mod core;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::image::{BinaryFormat, BinaryImage, CodeRef};
use crate::locate_plugins::find_location_slots_by_suffix;

type Func = (u64, u64);
type Funcs = BTreeSet<Func>;

/// Dynamically located RVAs & struct offsets powering `phencord-loader/src/actions`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionSigs {
    /// `AppCell::borrow_mut(cell = App - 0x70, loc = &Location) -> (App, &flag)`.
    pub app_borrow_mut_rva: Option<u64>,
    /// `App::finish_update(app)` (flushes effects when `pending_updates == 1`, then decrements).
    pub app_finish_update_rva: Option<u64>,
    /// Drop glue for the `AppCell::borrow_mut` guard (`&{App, &flag}`).
    pub app_guard_drop_rva: Option<u64>,
    /// Byte offset of `App::pending_updates` (`0x5e8` on Windows x64, `0x5e0` on macOS arm64).
    pub pending_updates_off: Option<usize>,
    /// Valid `&'static core::panic::Location` slot inside Discord's read-only data.
    pub location_rva: Option<u64>,
    /// `EntityMap::read(App + 0x28, id.lo, id.hi) -> (*mut T, vtable)`.
    pub entity_map_read_rva: Option<u64>,
    /// `App::notify(app, id.lo, id.hi)` (also scanned by `locate_settings`).
    pub app_notify_rva: Option<u64>,
    /// `App::try_global::<Accounts>(app) -> *const Accounts`.
    pub try_global_accounts_rva: Option<u64>,
    /// First signed-in account lookup (`accounts -> *const Shared`).
    pub first_account_rva: Option<u64>,
    /// Returns `&Arc<Client>` from `&Shared` (`shared + 0x20`).
    pub shared_client_rva: Option<u64>,
    /// Returns the account key `(key.0, key.1)` from `&Shared`.
    pub account_key_rva: Option<u64>,
    /// Deep-link entry `handle_deep_link(url_ptr, url_len, app)`.
    pub deep_link_rva: Option<u64>,
    /// `App::global::<PlatformState>(app, loc) -> *const PlatformState`.
    pub platform_state_rva: Option<u64>,
    /// Resolves `WeakEntity<Workspace>` from a `PlatformState` account entry.
    pub window_workspace_rva: Option<u64>,
    /// Byte offset of `WindowId` inside a `PlatformState` entry (`0xe8`).
    pub entry_window_off: Option<usize>,
    /// Higher-level mention helper (`&mut Workspace, 1, channel_id, text_ptr, text_len, window, &mut Context`).
    pub composer_mention_rva: Option<u64>,
    /// Byte offset of the visible chat-panes host object inside `Workspace` (`0xd28`).
    pub workspace_panes_off: Option<usize>,
    /// Native bottom toast (`key.0, key.1, app, &SharedString, kind`).
    pub toast_rva: Option<u64>,
    /// Native OK/Cancel confirm dialog (`&WindowId, 1, text_ptr, text_len, rc_data, rc_vtable, app`).
    pub confirm_rva: Option<u64>,
    /// `ClipboardItem::new_string(out, &String)` (consumes a Discord-allocated `String`).
    pub clipboard_new_string_rva: Option<u64>,
    /// `App::write_to_clipboard(out_task, app, &item)`.
    pub write_to_clipboard_rva: Option<u64>,
    /// `Task::detach(&task, app, &Location)`.
    pub task_detach_rva: Option<u64>,
    /// `App::open_url(app, url_ptr, url_len)`.
    pub open_url_rva: Option<u64>,
    /// Discord's `__rust_alloc(size, align)` (from `locate_gpui::ui_tap`).
    pub alloc_rva: Option<u64>,
    /// Discord's `__rust_dealloc(ptr, size, align)` (from `locate_gpui::ui_tap`).
    pub dealloc_rva: Option<u64>,
}

impl ActionSigs {
    /// Number of non-`None` core address/offset fields resolved in this scan.
    pub fn resolved_count(&self) -> usize {
        let flags = [
            self.app_borrow_mut_rva.is_some(),
            self.app_finish_update_rva.is_some(),
            self.app_guard_drop_rva.is_some(),
            self.pending_updates_off.is_some(),
            self.location_rva.is_some(),
            self.entity_map_read_rva.is_some(),
            self.app_notify_rva.is_some(),
            self.try_global_accounts_rva.is_some(),
            self.first_account_rva.is_some(),
            self.shared_client_rva.is_some(),
            self.account_key_rva.is_some(),
            self.deep_link_rva.is_some(),
            self.platform_state_rva.is_some(),
            self.window_workspace_rva.is_some(),
            self.entry_window_off.is_some(),
            self.composer_mention_rva.is_some(),
            self.workspace_panes_off.is_some(),
            self.toast_rva.is_some(),
            self.confirm_rva.is_some(),
            self.clipboard_new_string_rva.is_some(),
            self.write_to_clipboard_rva.is_some(),
            self.task_detach_rva.is_some(),
            self.open_url_rva.is_some(),
            self.alloc_rva.is_some(),
            self.dealloc_rva.is_some(),
        ];
        flags.into_iter().filter(|&b| b).count()
    }
}

/// String and `core::panic::Location` anchor VAs collected before the shared `.text` ref scan.
pub(crate) struct ActionAnchors {
    deep_links_127: HashSet<u64>,
    app_2372: HashSet<u64>,
    async_context_178: HashSet<u64>,
    entity_map_303: HashSet<u64>,
    bridge_1201: HashSet<u64>,
    nothing_in_app: HashSet<u64>,
    window_workspaces_174: HashSet<u64>,
    overlay_cover_121: HashSet<u64>,
    mfa_670: HashSet<u64>,
    ok_cancel: HashSet<u64>,
    pane_msg_actions_176: HashSet<u64>,
    external_url_110: HashSet<u64>,
}

pub(crate) fn find_location_slots_at_line(
    img: &BinaryImage<'_>,
    path_slash: &str,
    line: u32,
) -> HashSet<u64> {
    let filename = path_slash.rsplit('/').next().unwrap_or(path_slash);
    find_location_slots_by_suffix(img, filename.as_bytes())
        .into_iter()
        .filter(|&slot| {
            if img.read_u32(slot + 16) != Some(line) {
                return false;
            }
            let (Some(ptr), Some(len)) = (img.read_ptr(slot), img.read_u64(slot + 8)) else {
                return false;
            };
            let Some(raw) = img.read_va(ptr, len as usize) else {
                return false;
            };
            let normalized: String = raw
                .iter()
                .map(|&b| if b == b'\\' { '/' } else { b as char })
                .collect();
            normalized.ends_with(path_slash)
        })
        .collect()
}

impl ActionAnchors {
    pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
        let text = |needle: &str| -> HashSet<u64> {
            img.find_bytes_in_rodata(needle.as_bytes())
                .into_iter()
                .collect()
        };
        let loc = |path: &str, line: u32| find_location_slots_at_line(img, path, line);
        Self {
            deep_links_127: loc("deep_links.rs", 127),
            app_2372: loc("gpui-pre/src/app.rs", 2372),
            async_context_178: loc("app/async_context.rs", 178),
            entity_map_303: loc("app/entity_map.rs", 303),
            bridge_1201: loc("discord-desktop-shared/src/bridge.rs", 1201),
            nothing_in_app: text("deep link: nothing in the app"),
            window_workspaces_174: loc("window_workspaces.rs", 174),
            overlay_cover_121: loc("nav/overlay_cover.rs", 121),
            mfa_670: loc("account_security/mfa.rs", 670),
            ok_cancel: text("OKCANCEL"),
            pane_msg_actions_176: loc("chat/pane_message_actions.rs", 176),
            external_url_110: loc("mana-foundation/src/external_url.rs", 110),
        }
    }

    /// Registers every action anchor VA in the batched `.text` reference scan set.
    pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
        for set in [
            &self.deep_links_127,
            &self.app_2372,
            &self.entity_map_303,
            &self.bridge_1201,
            &self.nothing_in_app,
            &self.window_workspaces_174,
            &self.overlay_cover_121,
            &self.mfa_670,
            &self.ok_cancel,
            &self.pane_msg_actions_176,
            &self.external_url_110,
        ] {
            targets.extend(set);
        }
    }

    pub(crate) fn locate(
        &self,
        img: &BinaryImage<'_>,
        refs: &[CodeRef],
        app_notify_rva: Option<u64>,
        translate_rva: Option<u64>,
        alloc_rva: Option<u64>,
        dealloc_rva: Option<u64>,
    ) -> Result<ActionSigs, String> {
        if img.format == BinaryFormat::Elf {
            return Ok(ActionSigs::default());
        }
        let funcs = |anchors: &HashSet<u64>| -> Funcs {
            refs.iter()
                .filter(|r| anchors.contains(&r.target_va))
                .filter_map(|r| img.find_function(r.insn_va))
                .map(|f| (f.start, f.end))
                .collect()
        };

        let (app_borrow_mut_rva, app_finish_update_rva, app_guard_drop_rva, pending_updates_off) =
            core::locate_app_update(img, &funcs(&self.deep_links_127), &funcs(&self.app_2372));
        let location_rva = self
            .async_context_178
            .iter()
            .copied()
            .min()
            .or_else(|| self.deep_links_127.iter().copied().min())
            .map(|va| img.va_to_rva(va));
        let entity_map_read_rva =
            core::only(funcs(&self.entity_map_303)).map(|(s, _)| img.va_to_rva(s));
        let (try_global_accounts_rva, first_account_rva) =
            core::locate_accounts(img, &funcs(&self.bridge_1201));
        let (deep_link_rva, shared_client_rva, account_key_rva) =
            core::locate_deep_link_and_shared(img, &funcs(&self.nothing_in_app));
        let composer = core::locate_composer(
            img,
            &funcs(&self.window_workspaces_174),
            &funcs(&self.overlay_cover_121),
        );
        let (toast_rva, confirm_rva) = core::locate_notice(
            img,
            &funcs(&self.mfa_670),
            &funcs(&self.ok_cancel),
            translate_rva,
        );
        let (clipboard_new_string_rva, write_to_clipboard_rva, task_detach_rva) =
            core::locate_clipboard(img, &funcs(&self.pane_msg_actions_176));
        let open_url_rva = core::locate_open_url(img, &funcs(&self.external_url_110));

        let sigs = ActionSigs {
            app_borrow_mut_rva,
            app_finish_update_rva,
            app_guard_drop_rva,
            pending_updates_off,
            location_rva,
            entity_map_read_rva,
            app_notify_rva,
            try_global_accounts_rva,
            first_account_rva,
            shared_client_rva,
            account_key_rva,
            deep_link_rva,
            platform_state_rva: composer.platform_state_rva,
            window_workspace_rva: composer.window_workspace_rva,
            entry_window_off: composer.entry_window_off,
            composer_mention_rva: composer.composer_mention_rva,
            workspace_panes_off: composer.workspace_panes_off,
            toast_rva,
            confirm_rva,
            clipboard_new_string_rva,
            write_to_clipboard_rva,
            task_detach_rva,
            open_url_rva,
            alloc_rva,
            dealloc_rva,
        };
        if sigs.resolved_count() == 0 {
            return Err("no action anchors resolved".to_owned());
        }
        Ok(sigs)
    }
}
