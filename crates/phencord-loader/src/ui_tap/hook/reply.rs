//! Pure reply-bar state machine tracked on `el#BODY` as its direct child `Div`s are laid out.

/// No reply-bar element seen yet.
pub(super) const REPLY_NONE: u8 = 0;
/// Saw the childless labelled `el` (`Jump To Reply` spine) at child ordinal 2 (`div 1`).
const REPLY_AFTER_SPINE: u8 = 1;
/// Saw an unlabelled `el` (avatar) at child ordinal 2 (`div 1`).
const REPLY_AFTER_AVATAR: u8 = 2;
/// Reply-bar author slot has already passed.
const REPLY_DONE: u8 = 3;

/// Updates an enclosing `el`'s reply-bar state for a direct child `Div` at 1-based `ordinal`,
/// returning whether this child is the reply author `el`.
///
/// In a message reply bar, Discord lays out either:
/// - a childless labelled `el` (`Jump To Reply` spine) at ordinal 2, an optional unlabelled 16x16
///   avatar `el` at ordinal 3 (cozy only), then the labelled reply author `el` at ordinal 3 or 4,
/// - or (cozy attachment-only reply with no `Jump To Reply` spine) the unlabelled 16x16 avatar `el`
///   at ordinal 2 immediately followed by the labelled reply author `el` at ordinal 3.
///
/// Component buttons on normal or grouped messages never match: grouped empty-content buttons at
/// ordinal 2 have children (`!child_empty()`), and normal cozy messages have an unnamed header
/// wrapper at ordinal 3 after their 40x40 avatar.
pub(super) fn advance_reply_bar(
    state: &mut u8,
    ordinal: u32,
    child_is_el: bool,
    has_label: bool,
    child_empty: impl FnOnce() -> bool,
) -> bool {
    if !child_is_el {
        if *state == REPLY_AFTER_AVATAR && ordinal >= 3 {
            *state = REPLY_DONE;
        }
        return false;
    }
    match *state {
        REPLY_NONE if ordinal == 2 => {
            if has_label {
                if child_empty() {
                    *state = REPLY_AFTER_SPINE;
                }
            } else {
                *state = REPLY_AFTER_AVATAR;
            }
            false
        }
        REPLY_AFTER_SPINE if ordinal <= 4 && has_label => {
            *state = REPLY_DONE;
            true
        }
        REPLY_AFTER_SPINE if ordinal > 4 => {
            *state = REPLY_DONE;
            false
        }
        REPLY_AFTER_AVATAR => {
            *state = REPLY_DONE;
            ordinal == 3 && has_label
        }
        _ => false,
    }
}
