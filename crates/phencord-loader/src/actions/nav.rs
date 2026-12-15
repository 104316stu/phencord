//! External URL opening (`App::open_url`, `https://` only) and guarded deep-link navigation.

use crate::plugins::api::actions::NavigateStatus;

use super::jobs::EnqueueStatus;
use super::{app, jobs};

const MAX_URL_LEN: usize = 4096;
const MAX_NAV_LEN: usize = 2048;

/// Returns `true` iff `url` is a valid `https://` URL with a non-empty host and no control/whitespace.
pub(crate) fn validate_open_url(url: &str) -> bool {
    if url.len() <= "https://".len() || url.len() > MAX_URL_LEN {
        return false;
    }
    if !url.starts_with("https://") {
        return false;
    }
    if url.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return false;
    }
    let after_scheme = &url["https://".len()..];
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    !host.is_empty() && !host.starts_with('.') && !host.starts_with(':')
}

/// Validates and normalizes a deep-link path into a full `discord://-` or `https://discord.com`
/// URL, refusing `/channels/<guild>/...` unless `known_guild(guild)` returns `true`.
pub(crate) fn normalize_navigate_url(
    path: &str,
    known_guild: impl Fn(u64) -> bool,
) -> Option<String> {
    if path.is_empty() || path.len() > MAX_NAV_LEN {
        return None;
    }
    if path.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    let (route, full) = if let Some(rest) = path.strip_prefix("discord://-") {
        if !rest.starts_with('/') {
            return None;
        }
        (rest, path.to_owned())
    } else if let Some(rest) = path
        .strip_prefix("https://discord.com")
        .or_else(|| path.strip_prefix("https://ptb.discord.com"))
        .or_else(|| path.strip_prefix("https://canary.discord.com"))
    {
        if !rest.starts_with('/') {
            return None;
        }
        (rest, path.to_owned())
    } else if path.starts_with('/') {
        (path, format!("discord://-{path}"))
    } else {
        return None;
    };

    if let Some(after_channels) = route.strip_prefix("/channels/") {
        let seg = after_channels
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("");
        match seg {
            "@me" | "@favorites" => {}
            other => {
                let guild_id: u64 = other.parse().ok()?;
                if guild_id == 0 || !known_guild(guild_id) {
                    log::warn!("actions: navigate refused unknown guild {guild_id} ({path})");
                    return None;
                }
            }
        }
    }

    Some(full)
}

/// Opens `url` in the default browser via Discord's `App::open_url` (`https://` only).
pub(crate) fn open_url(url: &str) -> bool {
    if !validate_open_url(url) {
        log::warn!("actions: open_url rejected non-https or malformed URL");
        return false;
    }
    let Some(addrs) = app::addrs_if_ready() else {
        return false;
    };
    if !addrs.has_update_wrapper() || addrs.open_url.is_none() {
        app::warn_once(
            app::WARN_OPEN_URL,
            "actions: open_url skipped (missing scanner addresses)",
        );
        return false;
    }
    let owned = url.to_owned();
    jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            let Some(fn_addr) = a.open_url else {
                return;
            };
            #[cfg(test)]
            if super::tests::record_action_call("open_url", &owned) {
                return;
            }
            // SAFETY: `fn_addr` is `App::open_url(app, url_ptr, url_len)` verified by sigscan,
            // called inside the App update wrapper on the UI thread; Discord copies the URL.
            unsafe {
                let f: unsafe extern "C" fn(usize, *const u8, usize) = std::mem::transmute(fn_addr);
                f(app_ptr, owned.as_ptr(), owned.len());
            }
        });
    }))
}

/// Navigates Discord to `path` via `handle_deep_link`, reporting queue-full separately from
/// guard-refused and missing-address / disabled-platform unavailability.
pub(crate) fn navigate(path: &str, known_guild: impl Fn(u64) -> bool) -> NavigateStatus {
    let Some(full_url) = normalize_navigate_url(path, known_guild) else {
        return NavigateStatus::Refused;
    };
    let Some(addrs) = app::addrs_if_ready() else {
        return NavigateStatus::Unavailable;
    };
    if !addrs.has_update_wrapper() || addrs.deep_link.is_none() {
        app::warn_once(
            app::WARN_NAVIGATE,
            "actions: navigate skipped (missing scanner addresses)",
        );
        return NavigateStatus::Unavailable;
    }
    match jobs::enqueue_status(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            let Some(fn_addr) = a.deep_link else {
                return;
            };
            #[cfg(test)]
            if super::tests::record_action_call("navigate", &full_url) {
                return;
            }
            // SAFETY: `fn_addr` is `handle_deep_link(url_ptr, url_len, app)` verified by sigscan,
            // called inside the App update wrapper on the UI thread.
            unsafe {
                let f: unsafe extern "C" fn(*const u8, usize, usize) = std::mem::transmute(fn_addr);
                f(full_url.as_ptr(), full_url.len(), app_ptr);
            }
        });
    })) {
        EnqueueStatus::Queued => NavigateStatus::Queued,
        EnqueueStatus::QueueFull => NavigateStatus::QueueFull,
        EnqueueStatus::Unavailable => NavigateStatus::Unavailable,
    }
}
