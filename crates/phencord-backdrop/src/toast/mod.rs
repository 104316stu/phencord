//! Discord-styled bottom-right update popup and notification toasts anchored to Discord Phoenix
//! (with automatic screen fallback when Discord is hidden or minimized).

use std::sync::Arc;

#[cfg(any(target_os = "macos", target_os = "windows", test))]
#[forbid(unsafe_code)]
mod anim;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
#[forbid(unsafe_code)]
mod layout;
#[cfg(any(target_os = "macos", target_os = "windows", test))]
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
#[forbid(unsafe_code)]
mod style;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_classes;
#[cfg(target_os = "macos")]
mod macos_draw;
#[cfg(target_os = "macos")]
mod macos_draw_card;
#[cfg(target_os = "macos")]
mod macos_events;
#[cfg(target_os = "macos")]
mod macos_objc;
#[cfg(target_os = "macos")]
mod macos_window;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
mod windows_gdi;
#[cfg(target_os = "windows")]
mod windows_paint;
#[cfg(target_os = "windows")]
mod windows_proc;

/// Callback invoked on a background worker thread when the user starts an update from the popup.
pub type PromptCallback = Arc<dyn Fn() + Send + Sync>;

/// How the user dismissed the interactive update popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissKind {
    /// Clicked the secondary `Later` button (caller may persist dismissal for this version).
    Later,
    /// Clicked the top-right `×` close icon (dismiss for current session only).
    Close,
}

/// Callback invoked on a background worker thread when the user dismisses the update popup.
pub type DismissCallback = Arc<dyn Fn(DismissKind) + Send + Sync>;

/// Visual progress indicator state rendered inside the interactive update popup.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PromptProgress {
    /// Progress bar hidden (Ready or Error state).
    #[default]
    Hidden,
    /// Smooth indeterminate sliding Blurple shimmer (checking, verifying, extracting, restarting).
    Indeterminate,
    /// Determinate download bar (`0.0..=1.0`) with optional right-aligned meta (`"65% · 4.2 / 6.5 MB"`).
    Determinate {
        fraction: f32,
        meta: Option<String>,
    },
    /// Verification succeeded; 100% Discord Green bar + green checkmark medallion before restart.
    Complete,
}

/// Specification for the persistent Discord-styled interactive update popup.
pub struct UpdatePromptSpec {
    pub title: String,
    pub current_version: String,
    pub target_version: String,
    pub body: String,
    pub primary_label: String,
    pub secondary_label: String,
    pub on_update: PromptCallback,
    pub on_dismiss: DismissCallback,
}

#[cfg(target_os = "macos")]
pub use macos::{
    dismiss_update_prompt, show_update_prompt, show_update_toast, update_prompt_status,
};

#[cfg(target_os = "windows")]
pub use windows::{
    dismiss_update_prompt, show_update_prompt, show_update_toast, update_prompt_status,
};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn show_update_toast(title: &str, body: &str) {
    log::info!("toast: {title} - {body}");
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn show_update_prompt(spec: UpdatePromptSpec) {
    log::info!(
        "update prompt: {} ({} -> {}) - {}",
        spec.title,
        spec.current_version,
        spec.target_version,
        spec.body
    );
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn update_prompt_status(text: &str, _progress: PromptProgress, is_error: bool, _busy: bool) {
    if is_error {
        log::warn!("update prompt error: {text}");
    } else {
        log::info!("update prompt status: {text}");
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn dismiss_update_prompt() {}
