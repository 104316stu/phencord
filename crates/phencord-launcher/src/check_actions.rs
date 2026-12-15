//! Human-readable `phencord check` formatter for `ActionSigs` (core RVAs + derived layouts).

use std::fmt::Write as _;

use phencord_sigscan::{ActionSigs, ComposerHookSigs};

/// Formats the `actions` section of `phencord check`, showing core (`n/25`) and total (`m/75`)
/// counts plus an explicit `[OK]` or `[FAIL]` line for every field.
pub(crate) fn format_actions_report(actions: &Result<ActionSigs, String>) -> String {
    let mut out = String::new();
    match actions {
        Ok(a) => {
            let core_ok = a.core_resolved_count();
            let total_ok = a.resolved_count();
            let total = ActionSigs::TOTAL_FIELDS;
            let status = if core_ok == ActionSigs::CORE_FIELDS && total_ok == total {
                "[OK]  "
            } else {
                "[FAIL]"
            };
            let _ = writeln!(
                out,
                "{status} actions      -> ({core_ok}/{} core, {total_ok}/{total} total)",
                ActionSigs::CORE_FIELDS
            );
            for (name, val) in a.all_fields() {
                match val {
                    Some(v) => {
                        let _ = writeln!(out, "       [OK]   {name:<34} = {v:#x}");
                    }
                    None => {
                        let _ = writeln!(out, "       [FAIL] {name:<34} = NONE");
                    }
                }
            }
        }
        Err(e) => {
            let _ = writeln!(out, "[FAIL] actions      -> {e}");
        }
    }
    out
}

pub(crate) fn print_actions_report(actions: &Result<ActionSigs, String>) {
    print!("{}", format_actions_report(actions));
}

pub(crate) fn format_composer_hooks_report(c: &ComposerHookSigs) -> String {
    let fmt_rva = |v: Option<u64>| v.map(|r| format!("{r:#x}"));
    let fmt_poll = |p: Option<phencord_sigscan::locate_plugins::PollSite>| {
        p.map(|s| format!("{:#x}@{:#x}", s.rva, s.state_offset))
    };
    format!(
        "       composer     -> ({}/{}) gif_send={:?}, sticker_send={:?}, masked_paste={:?}, burst_count={:?}, emoji_picker={:?}, toggle_burst={:?}, quick_react={:?}, hover_shift={:?}\n",
        c.resolved_count(),
        ComposerHookSigs::TOTAL_HOOKS,
        fmt_poll(c.gif_picker_send),
        fmt_poll(c.sticker_picker_send),
        fmt_rva(c.masked_url_paste_rva),
        fmt_rva(c.burst_playing_count_rva),
        fmt_rva(c.open_emoji_picker_rva),
        fmt_rva(c.toggle_burst_rva),
        fmt_rva(c.quick_reactions_take_rva),
        fmt_rva(c.hover_bar_shift_rva),
    )
}

pub(crate) fn print_composer_hooks_report(p: &phencord_sigscan::PluginHookSigs) {
    println!(
        "       client       -> message_alert={:?}, afk=({:?}, {:?}), remote_volume={:?}, select_channel={:?}, voice_tick={:?}, streamer_mode=(set={:?}, get={:?})",
        p.client.message_alert_rva.map(|r| format!("{r:#x}")),
        p.client.afk_move_rva.map(|r| format!("{r:#x}")),
        p.client.afk_disconnect_rva.map(|r| format!("{r:#x}")),
        p.client.remote_volume_rva.map(|r| format!("{r:#x}")),
        p.client.select_channel_rva.map(|r| format!("{r:#x}")),
        p.client.voice_tick_rva.map(|r| format!("{r:#x}")),
        p.client.streamer_set_rva.map(|r| format!("{r:#x}")),
        p.client.streamer_get_rva.map(|r| format!("{r:#x}")),
    );
    print!("{}", format_composer_hooks_report(&p.composer));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_every_action_field_with_ok_or_fail_and_counts() {
        let mut sigs = ActionSigs {
            app_borrow_mut_rva: Some(0x1234),
            entity_map_off: Some(0x28),
            ..ActionSigs::default()
        };
        sigs.rest.request_rva = Some(0x5678);
        sigs.store.read_lock_rva = Some(0x9abc);
        sigs.ops.pick_status_rva = Some(0xdef0);
        let text = format_actions_report(&Ok(sigs));
        assert!(text.starts_with("[FAIL] actions      -> (1/25 core, 5/75 total)\n"));
        assert!(text.contains("[OK]   app_borrow_mut_rva                 = 0x1234\n"));
        assert!(text.contains("[OK]   entity_map_off                     = 0x28\n"));
        assert!(text.contains("[OK]   rest.request_rva                   = 0x5678\n"));
        assert!(text.contains("[OK]   store.read_lock_rva                = 0x9abc\n"));
        assert!(text.contains("[OK]   ops.pick_status_rva                = 0xdef0\n"));
        assert!(text.contains("[FAIL] toast_rva                          = NONE\n"));
        // 1 summary line + 75 field lines.
        assert_eq!(text.lines().count(), 1 + ActionSigs::TOTAL_FIELDS);
    }

    #[test]
    fn formats_err_as_single_fail_line() {
        let text = format_actions_report(&Err("no action anchors resolved".to_owned()));
        assert_eq!(text, "[FAIL] actions      -> no action anchors resolved\n");
    }
}
