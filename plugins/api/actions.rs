//! Safe actions API for native plugins to ask Discord Phoenix to perform UI/app actions.
//!
//! Every function here is safe to call from any thread, including plugin hooks. Work is posted to
//! Discord's UI thread and runs inside a GPUI `App` update once `[App - 8] == 0`. Callbacks run on
//! Discord's UI thread outside any Discord callback. Missing scanner addresses or unsupported
//! platforms (Linux) turn every action into a logged no-op.

/// Visual style of Discord's bottom toast notification.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Plain,
    Success,
    Error,
}

/// Shows Discord's own bottom toast notification.
#[allow(dead_code)]
pub fn toast(text: &str, kind: ToastKind) {
    crate::actions::toast(text, kind);
}

/// Shows Discord's native OK / Cancel confirm dialog and delivers the first answer to `on_answer`
/// on the UI thread outside any Discord callback.
#[allow(dead_code)]
pub fn confirm(text: &str, on_answer: impl FnOnce(bool) + Send + 'static) {
    crate::actions::confirm(text, on_answer);
}

/// Copies `text` to the system clipboard through Discord's own clipboard path.
#[allow(dead_code)]
pub fn copy_text(text: &str) {
    crate::actions::copy_text(text);
}

/// Opens an external `https://` URL in the default browser via Discord's `App::open_url`.
/// Returns `false` if the URL is not `https://` or the action cannot be scheduled.
#[allow(dead_code)]
pub fn open_url(url: &str) -> bool {
    crate::actions::open_url(url)
}

/// Navigates Discord to a deep-link path (e.g. `/channels/<g>/<c>` or `/channels/@me/<dm>`).
/// Refuses `/channels/<g>/...` unless `known_guild(g)` returns `true`, preventing lurker joins.
#[allow(dead_code)]
pub fn navigate(path: &str, known_guild: impl Fn(u64) -> bool) -> bool {
    crate::actions::navigate(path, known_guild)
}

/// Reads the channel ID of the currently visible chat pane and passes it to `cb` on the UI thread.
#[allow(dead_code)]
pub fn visible_channel(cb: impl FnOnce(Option<u64>) + Send + 'static) {
    crate::actions::visible_channel(cb);
}

/// Inserts `text` at the cursor / over the selection in the visible chat pane composer.
#[allow(dead_code)]
pub fn composer_insert(text: &str, focus: bool) {
    crate::actions::composer_insert(text, focus);
}

/// Replaces the entire text in the visible chat pane composer.
#[allow(dead_code)]
pub fn composer_replace(text: &str) {
    crate::actions::composer_replace(text);
}

/// Reads the current text in the visible chat pane composer and passes it to `cb` on the UI thread.
#[allow(dead_code)]
pub fn composer_text(cb: impl FnOnce(Option<String>) + Send + 'static) {
    crate::actions::composer_text(cb);
}

/// Inserts a mention of `user` into the visible composer for `channel` and focuses it.
#[allow(dead_code)]
pub fn composer_mention(channel: u64, user: u64) {
    crate::actions::composer_mention(channel, user);
}

/// Notifies a single cached GPUI view (`EntityId` packed as `lo | (hi << 32)`) so only that view
/// re-lays out on the next frame. Never call directly from `on_ui` / `on_ui_text` expecting an
/// immediate synchronous repaint; this schedules a coalesced UI-thread update job.
#[allow(dead_code)]
pub fn notify_view(view: u64) {
    crate::actions::notify_view(view);
}
