//! Zero-Wasmtime ABI v2 manifest validation, cross-check, and 64-bit grant utilities.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use phencord_sdk::types::{Grant, PluginManifest};
use phencord_sdk::types_v2::{
    GrantV2, PluginManifestV2, ABI_VERSION_V2, ALLOWED_GATEWAY_EVENTS, MAX_GATEWAY_EVENTS,
};

use crate::manifest::{GrantSet, HostInitError};
use crate::manifest_validate::{cross_check_manifests_with_abi, validate_manifest_with_abi};

/// Top-level custom section name storing ABI v2 JSON manifest metadata.
pub const MANIFEST_V2_SECTION_NAME: &str = "phencord-manifest-v2";

/// Allowed `@0.2.0` component imports in addition to `@0.1.0`.
pub const ALLOWED_IMPORTS_V2: &[&str] = &[
    "phencord:plugin/types-v2@0.2.0",
    "phencord:plugin/host-urls@0.2.0",
    "phencord:plugin/host-ui-tap@0.2.0",
    "phencord:plugin/host-composer@0.2.0",
    "phencord:plugin/host-rest@0.2.0",
    "phencord:plugin/host-http@0.2.0",
    "phencord:plugin/host-actions@0.2.0",
    "phencord:plugin/host-keybinds@0.2.0",
    "phencord:plugin/host-policy@0.2.0",
    "phencord:plugin/host-presence@0.2.0",
    "phencord:plugin/host-system@0.2.0",
];

/// Returns `true` for allowed `phencord:plugin/*@0.1.0` and `phencord:plugin/*@0.2.0` imports.
pub fn is_allowed_import_v2(name: &str) -> bool {
    crate::manifest::is_allowed_import(name) || ALLOWED_IMPORTS_V2.contains(&name)
}

/// Discovered plugin manifest supporting both frozen `@0.1.0` and additive `@0.2.0` binaries.
#[derive(Clone, Debug, PartialEq)]
pub enum DiscoveredManifest {
    V1(PluginManifest),
    V2(PluginManifestV2),
}

impl DiscoveredManifest {
    pub fn base(&self) -> &PluginManifest {
        match self {
            Self::V1(m) => m,
            Self::V2(m) => &m.base,
        }
    }

    pub fn into_base(self) -> PluginManifest {
        match self {
            Self::V1(m) => m,
            Self::V2(m) => m.base,
        }
    }

    pub fn abi_version(&self) -> u32 {
        self.base().abi_version
    }

    pub fn id(&self) -> &str {
        &self.base().id
    }

    pub fn grants(&self) -> GrantSet {
        match self {
            Self::V1(m) => GrantSet::from_grants(&m.needs),
            Self::V2(m) => GrantSet::from_all_grants(&m.base.needs, &m.needs_v2),
        }
    }

    pub fn v2(&self) -> Option<&PluginManifestV2> {
        match self {
            Self::V1(_) => None,
            Self::V2(m) => Some(m),
        }
    }
}

/// Lock-free atomic wrapper over the full 64-bit [`GrantSet`] (v0.1 bits `0..=14` + v0.2 bits `16..=51`).
#[derive(Debug, Default)]
pub struct AtomicGrantSet(AtomicU64);

impl AtomicGrantSet {
    pub const fn new(grants: GrantSet) -> Self {
        Self(AtomicU64::new(grants.bits_u64()))
    }

    pub const fn empty() -> Self {
        Self(AtomicU64::new(0))
    }

    pub fn load(&self, ordering: Ordering) -> GrantSet {
        GrantSet::from_bits_u64(self.0.load(ordering))
    }

    pub fn store(&self, grants: GrantSet, ordering: Ordering) {
        self.0.store(grants.bits_u64(), ordering);
    }

    pub fn fetch_or(&self, grants: GrantSet, ordering: Ordering) -> GrantSet {
        GrantSet::from_bits_u64(self.0.fetch_or(grants.bits_u64(), ordering))
    }

    pub fn contains(&self, grant: Grant) -> bool {
        self.load(Ordering::Acquire).contains(grant)
    }

    pub fn contains_v2(&self, grant: GrantV2) -> bool {
        self.load(Ordering::Acquire).contains_v2(grant)
    }
}

/// Validates an ABI v2 manifest (base fields with `abi_version = 2`, `needs_v2`, `gateway_events`, `hooks`).
pub fn validate_manifest_v2(manifest: &PluginManifestV2) -> Result<(), HostInitError> {
    validate_manifest_with_abi(&manifest.base, ABI_VERSION_V2)?;

    if manifest.needs_v2.len() > GrantV2::ALL.len() {
        return Err(HostInitError::InvalidManifest(format!(
            "too many v2 grants ({} > {})",
            manifest.needs_v2.len(),
            GrantV2::ALL.len()
        )));
    }
    let mut seen_v2 = HashSet::with_capacity(manifest.needs_v2.len());
    for &grant in &manifest.needs_v2 {
        if !seen_v2.insert(grant) {
            return Err(HostInitError::InvalidManifest(format!(
                "duplicate declared v2 grant `{}`",
                grant.as_str()
            )));
        }
    }

    if !manifest.gateway_events.is_empty() && !manifest.base.needs.contains(&Grant::Gateway) {
        return Err(HostInitError::InvalidManifest(
            "gateway_events requires Grant::Gateway in base.needs".to_owned(),
        ));
    }
    if manifest.gateway_events.len() > MAX_GATEWAY_EVENTS {
        return Err(HostInitError::InvalidManifest(format!(
            "too many gateway_events ({} > {MAX_GATEWAY_EVENTS})",
            manifest.gateway_events.len()
        )));
    }
    let mut seen_events = HashSet::with_capacity(manifest.gateway_events.len());
    for ev in &manifest.gateway_events {
        if !ALLOWED_GATEWAY_EVENTS.contains(&ev.as_str()) {
            return Err(HostInitError::InvalidManifest(format!(
                "unknown or disallowed gateway event `{ev}`"
            )));
        }
        if !seen_events.insert(ev.as_str()) {
            return Err(HostInitError::InvalidManifest(format!(
                "duplicate gateway event `{ev}`"
            )));
        }
    }

    if manifest.hooks.has_unknown_bits() {
        return Err(HostInitError::InvalidManifest(
            "manifest.hooks contains unknown flag bits".to_owned(),
        ));
    }

    Ok(())
}

/// Cross-checks every field of runtime `export manifest-v2()` against the embedded section.
pub fn cross_check_manifests_v2(
    section: &PluginManifestV2,
    runtime: &PluginManifestV2,
) -> Result<(), HostInitError> {
    validate_manifest_v2(section)
        .map_err(|e| HostInitError::ManifestMismatch(format!("invalid section v2 manifest: {e}")))?;
    validate_manifest_v2(runtime)
        .map_err(|e| HostInitError::ManifestMismatch(format!("invalid runtime v2 manifest: {e}")))?;

    cross_check_manifests_with_abi(&section.base, &runtime.base, ABI_VERSION_V2)?;

    let mut sec_v2 = section.needs_v2.clone();
    let mut run_v2 = runtime.needs_v2.clone();
    sec_v2.sort();
    sec_v2.dedup();
    run_v2.sort();
    run_v2.dedup();
    if sec_v2 != run_v2 {
        return Err(HostInitError::ManifestMismatch(format!(
            "needs_v2 mismatch: section={sec_v2:?}, runtime={run_v2:?}"
        )));
    }

    let mut sec_ev = section.gateway_events.clone();
    let mut run_ev = runtime.gateway_events.clone();
    sec_ev.sort();
    sec_ev.dedup();
    run_ev.sort();
    run_ev.dedup();
    if sec_ev != run_ev {
        return Err(HostInitError::ManifestMismatch(format!(
            "gateway_events mismatch: section={sec_ev:?}, runtime={run_ev:?}"
        )));
    }

    if section.hooks != runtime.hooks {
        return Err(HostInitError::ManifestMismatch(format!(
            "hooks mismatch: section={:?}, runtime={:?}",
            section.hooks, runtime.hooks
        )));
    }

    Ok(())
}
