//! Pure-safe placement, screen fallback, and click/timer lifecycle logic for native toasts.

pub(super) const TOAST_WIDTH: f64 = 370.0;
pub(super) const TOAST_HEIGHT: f64 = 84.0;
pub(super) const TOAST_MARGIN: f64 = 18.0;
pub(super) const TOAST_MIN_PAD: f64 = 8.0;

/// Window or screen rectangle in bottom-left origin points (AppKit coordinate space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ToastRect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
}

impl ToastRect {
    pub(super) fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }
}

/// How the toast window should be positioned and attached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ToastPlacement {
    /// Attached as a child window of a visible Discord window.
    ChildOfHost { frame: ToastRect },
    /// Standalone non-activating floating window anchored to the primary screen's visible frame
    /// (used when Discord is hidden, minimized, or has no visible titled window yet).
    StandaloneOnScreen { frame: ToastRect },
}

impl ToastPlacement {
    pub(super) fn frame(self) -> ToastRect {
        match self {
            Self::ChildOfHost { frame } | Self::StandaloneOnScreen { frame } => frame,
        }
    }
}

/// Anchors a toast to the bottom-right corner of `anchor`, clamping cleanly for narrow bounds.
pub(super) fn anchor_bottom_right(anchor: ToastRect) -> ToastRect {
    let x = (anchor.x + anchor.width - TOAST_WIDTH - TOAST_MARGIN).max(anchor.x + TOAST_MIN_PAD);
    let max_y = (anchor.y + anchor.height - TOAST_HEIGHT - TOAST_MIN_PAD).max(anchor.y);
    let y = (anchor.y + TOAST_MARGIN).min(max_y);
    ToastRect {
        x,
        y,
        width: TOAST_WIDTH,
        height: TOAST_HEIGHT,
    }
}

/// Chooses whether to attach the toast to a visible Discord host window or fall back to a
/// standalone screen-corner floating window when Discord is hidden, minimized, or booting.
pub(super) fn resolve_toast_placement(
    app_hidden: bool,
    host_frame: Option<ToastRect>,
    screen_visible_frame: Option<ToastRect>,
) -> Option<ToastPlacement> {
    if !app_hidden {
        if let Some(hf) = host_frame.filter(|r| r.is_valid()) {
            return Some(ToastPlacement::ChildOfHost {
                frame: anchor_bottom_right(hf),
            });
        }
    }
    screen_visible_frame
        .filter(|r| r.is_valid())
        .map(|sf| ToastPlacement::StandaloneOnScreen {
            frame: anchor_bottom_right(sf),
        })
}

/// Tracks toast generations, active window identity, and click-to-dismiss idempotency so rapid
/// updates, 7 s auto-dismiss timers, and clicks never race or dismiss the wrong toast.
#[derive(Debug, Default)]
pub(super) struct ToastLifecycle {
    current_gen: u64,
    active_window: Option<usize>,
    click_dismissed: bool,
}

impl ToastLifecycle {
    pub(super) const fn new() -> Self {
        Self {
            current_gen: 0,
            active_window: None,
            click_dismissed: false,
        }
    }

    /// Starts a new toast presentation generation, superseding any earlier pending payload.
    pub(super) fn begin_show(&mut self) -> u64 {
        self.current_gen = self.current_gen.wrapping_add(1);
        if self.current_gen == 0 {
            self.current_gen = 1;
        }
        self.current_gen
    }

    /// Returns `true` only if `gen` has not been superseded by a newer `show_update_toast` call.
    pub(super) fn should_present(&self, gen: u64) -> bool {
        self.current_gen == gen
    }

    /// Records the live native window backing `gen`.
    pub(super) fn mark_shown(&mut self, gen: u64, window_id: usize) -> bool {
        if self.current_gen != gen || window_id == 0 {
            return false;
        }
        self.active_window = Some(window_id);
        self.click_dismissed = false;
        true
    }

    /// Requests immediate dismissal when `window_id` is clicked.
    ///
    /// Returns `Some(gen)` on the first click for the currently active toast so the caller can
    /// hide the window immediately and schedule async teardown; returns `None` on duplicate clicks
    /// or clicks belonging to an already-replaced toast.
    pub(super) fn request_click_dismiss(&mut self, window_id: usize) -> Option<u64> {
        if self.active_window == Some(window_id) && !self.click_dismissed {
            self.click_dismissed = true;
            Some(self.current_gen)
        } else {
            None
        }
    }

    /// Returns `true` if a timer or async click teardown for `gen` still applies to the live toast.
    pub(super) fn should_teardown_for_gen(&self, gen: u64) -> bool {
        self.current_gen == gen
    }

    /// Clears the active window record once teardown has taken ownership of the native handle.
    pub(super) fn clear_active_window(&mut self) {
        self.active_window = None;
        self.click_dismissed = false;
    }

    #[cfg(test)]
    pub(super) fn active_window(&self) -> Option<usize> {
        self.active_window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: ToastRect = ToastRect {
        x: 100.0,
        y: 120.0,
        width: 1280.0,
        height: 800.0,
    };
    const SCREEN: ToastRect = ToastRect {
        x: 0.0,
        y: 44.0,
        width: 1512.0,
        height: 910.0,
    };

    #[test]
    fn attaches_to_visible_host_and_falls_back_to_screen_when_hidden_or_minimized() {
        let child = resolve_toast_placement(false, Some(HOST), Some(SCREEN))
            .expect("visible host should resolve");
        assert_eq!(
            child,
            ToastPlacement::ChildOfHost {
                frame: ToastRect {
                    x: 100.0 + 1280.0 - TOAST_WIDTH - TOAST_MARGIN,
                    y: 120.0 + TOAST_MARGIN,
                    width: TOAST_WIDTH,
                    height: TOAST_HEIGHT,
                }
            }
        );

        // App hidden via Cmd+H: must NOT attach to a hidden host window; must fall back to screen.
        let hidden = resolve_toast_placement(true, Some(HOST), Some(SCREEN))
            .expect("hidden app must fall back to screen");
        assert_eq!(
            hidden,
            ToastPlacement::StandaloneOnScreen {
                frame: ToastRect {
                    x: 1512.0 - TOAST_WIDTH - TOAST_MARGIN,
                    y: 44.0 + TOAST_MARGIN,
                    width: TOAST_WIDTH,
                    height: TOAST_HEIGHT,
                }
            }
        );

        // Minimized or early-boot (no visible titled window): must fall back to screen.
        let minimized = resolve_toast_placement(false, None, Some(SCREEN))
            .expect("minimized window must fall back to screen");
        assert!(matches!(
            minimized,
            ToastPlacement::StandaloneOnScreen { .. }
        ));
        assert_eq!(minimized.frame(), hidden.frame());

        // Degenerate host rect falls back cleanly to valid screen rect; neither returns None.
        let invalid_host = ToastRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 800.0,
        };
        assert_eq!(
            resolve_toast_placement(false, Some(invalid_host), Some(SCREEN)),
            Some(hidden)
        );
        assert_eq!(resolve_toast_placement(false, None, None), None);
    }

    #[test]
    fn narrow_anchor_clamps_toast_origin_inside_bounds() {
        let narrow = ToastRect {
            x: 50.0,
            y: 60.0,
            width: 240.0,
            height: 90.0,
        };
        let rect = anchor_bottom_right(narrow);
        assert!((rect.x - (50.0 + TOAST_MIN_PAD)).abs() < 1e-6);
        assert!((rect.y - 60.0).abs() < 1e-6);
        assert!((rect.width - TOAST_WIDTH).abs() < 1e-6);
        assert!((rect.height - TOAST_HEIGHT).abs() < 1e-6);
    }

    #[test]
    fn lifecycle_coalesces_bursts_and_dismisses_cleanly_on_click() {
        let mut lc = ToastLifecycle::new();
        let g1 = lc.begin_show();
        let g2 = lc.begin_show();
        assert!(!lc.should_present(g1));
        assert!(lc.should_present(g2));

        assert!(!lc.mark_shown(g1, 0x1001));
        assert!(lc.mark_shown(g2, 0x2002));
        assert_eq!(lc.active_window(), Some(0x2002));

        // Click on an unrelated or stale window is ignored.
        assert_eq!(lc.request_click_dismiss(0x1001), None);
        // First click on active toast returns generation once; duplicate click is ignored.
        assert_eq!(lc.request_click_dismiss(0x2002), Some(g2));
        assert_eq!(lc.request_click_dismiss(0x2002), None);
        assert!(lc.should_teardown_for_gen(g2));
        assert!(!lc.should_teardown_for_gen(g1));

        // New toast arriving before g2's async teardown supersedes g2 cleanly.
        let g3 = lc.begin_show();
        assert!(!lc.should_teardown_for_gen(g2));
        lc.clear_active_window();
        assert!(lc.mark_shown(g3, 0x3003));
        assert_eq!(lc.request_click_dismiss(0x3003), Some(g3));
        lc.clear_active_window();
        assert_eq!(lc.active_window(), None);
    }
}
