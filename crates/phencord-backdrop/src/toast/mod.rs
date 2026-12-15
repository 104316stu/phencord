//! Bottom-right floating update toast anchored to Discord Phoenix's active window
//! (Vencord-style update notification that still works even when a Discord update breaks GPUI hooks).

#[cfg(any(target_os = "macos", test))]
#[forbid(unsafe_code)]
mod layout;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_objc;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub use macos::show_update_toast;

#[cfg(target_os = "windows")]
pub use windows::show_update_toast;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn show_update_toast(title: &str, body: &str) {
    log::info!("toast: {title} - {body}");
}
