//! Linux no-op state stub for the `oneko` overlay.
#![forbid(unsafe_code)]

use std::sync::atomic::{
   AtomicBool,
   Ordering,
};

use super::OnekoConfig;

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn set_config(cfg: OnekoConfig) {
   ACTIVE.store(cfg.enabled, Ordering::Release);
}

pub(super) fn shutdown() {
   ACTIVE.store(false, Ordering::Release);
}

pub(super) fn is_active() -> bool {
   ACTIVE.load(Ordering::Acquire)
}
