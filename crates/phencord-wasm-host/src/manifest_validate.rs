//! Strict structural validation, bounds checks, and full cross-checking for plugin manifests.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use phencord_sdk::types::{Grant, PluginManifest, SettingKind, ABI_VERSION, ALL_PLUGIN_TAGS};

use crate::manifest::{HostInitError, MAX_PLUGIN_ID_LEN, MAX_SETTING_KEY_LEN};

const MAX_MANIFEST_NAME_LEN: usize = 128;
const MAX_MANIFEST_VERSION_LEN: usize = 64;
const MAX_MANIFEST_DESCRIPTION_LEN: usize = 1024;
const MAX_MANIFEST_AUTHORS: usize = 16;
const MAX_MANIFEST_AUTHOR_LEN: usize = 128;
const MAX_MANIFEST_DEPENDENCIES: usize = 32;
const MAX_MANIFEST_SETTINGS: usize = 128;
const MAX_SETTING_OPTIONS: usize = 128;
const MAX_SETTING_LABEL_LEN: usize = 256;
const MAX_SETTING_DESC_LEN: usize = 1024;
const MAX_SETTING_VALUE_LEN: usize = 1024;
const MAX_SETTING_UNIT_LEN: usize = 32;

/// Checks whether `id` matches `^[a-zA-Z0-9._/-]{1,64}$` without empty, `.`, or `..` segments.
pub fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_PLUGIN_ID_LEN
        && !id.contains("..")
        && id.split('/').all(|seg| !seg.is_empty() && seg != ".")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

/// Validates all manifest fields, bounds, uniqueness constraints, tag allowlist, and settings.
pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), HostInitError> {
    validate_manifest_with_abi(manifest, ABI_VERSION)
}

pub(crate) fn validate_manifest_with_abi(
    manifest: &PluginManifest,
    expected_abi: u32,
) -> Result<(), HostInitError> {
    if manifest.abi_version != expected_abi {
        return Err(HostInitError::InvalidManifest(format!(
            "unsupported abi_version {} (expected {expected_abi})",
            manifest.abi_version
        )));
    }
    if !is_valid_plugin_id(&manifest.id) {
        return Err(HostInitError::InvalidManifest(format!(
            "invalid plugin id `{}`",
            manifest.id
        )));
    }
    validate_required_text("plugin name", &manifest.name, MAX_MANIFEST_NAME_LEN)?;
    validate_required_text("plugin version", &manifest.version, MAX_MANIFEST_VERSION_LEN)?;
    validate_bounded_text(
        "plugin description",
        &manifest.description,
        MAX_MANIFEST_DESCRIPTION_LEN,
    )?;

    if manifest.authors.len() > MAX_MANIFEST_AUTHORS {
        return Err(HostInitError::InvalidManifest(format!(
            "too many authors ({} > {MAX_MANIFEST_AUTHORS})",
            manifest.authors.len()
        )));
    }
    for author in &manifest.authors {
        validate_required_text("author", author, MAX_MANIFEST_AUTHOR_LEN)?;
    }

    if manifest.tags.len() > ALL_PLUGIN_TAGS.len() {
        return Err(HostInitError::InvalidManifest(format!(
            "too many plugin tags ({} > {})",
            manifest.tags.len(),
            ALL_PLUGIN_TAGS.len()
        )));
    }
    let mut seen_tags = HashSet::with_capacity(manifest.tags.len());
    for tag in &manifest.tags {
        if !ALL_PLUGIN_TAGS.contains(&tag.as_str()) {
            return Err(HostInitError::InvalidManifest(format!(
                "unknown plugin tag `{tag}`"
            )));
        }
        if !seen_tags.insert(tag.as_str()) {
            return Err(HostInitError::InvalidManifest(format!(
                "duplicate plugin tag `{tag}`"
            )));
        }
    }

    if manifest.needs.len() > Grant::ALL.len() {
        return Err(HostInitError::InvalidManifest(format!(
            "too many declared grants ({} > {})",
            manifest.needs.len(),
            Grant::ALL.len()
        )));
    }
    let mut seen_needs = HashSet::with_capacity(manifest.needs.len());
    for &grant in &manifest.needs {
        if !seen_needs.insert(grant) {
            return Err(HostInitError::InvalidManifest(format!(
                "duplicate declared grant `{}`",
                grant.as_str()
            )));
        }
    }

    if manifest.dependencies.len() > MAX_MANIFEST_DEPENDENCIES {
        return Err(HostInitError::InvalidManifest(format!(
            "too many dependencies ({} > {MAX_MANIFEST_DEPENDENCIES})",
            manifest.dependencies.len()
        )));
    }
    let mut seen_deps = HashSet::with_capacity(manifest.dependencies.len());
    for dep in &manifest.dependencies {
        if !is_valid_plugin_id(dep) {
            return Err(HostInitError::InvalidManifest(format!(
                "invalid dependency plugin id `{dep}`"
            )));
        }
        if dep == &manifest.id {
            return Err(HostInitError::InvalidManifest(format!(
                "plugin `{}` must not depend on itself",
                manifest.id
            )));
        }
        if !seen_deps.insert(dep.as_str()) {
            return Err(HostInitError::InvalidManifest(format!(
                "duplicate dependency `{dep}`"
            )));
        }
    }

    if manifest.settings.len() > MAX_MANIFEST_SETTINGS {
        return Err(HostInitError::InvalidManifest(format!(
            "too many settings ({} > {MAX_MANIFEST_SETTINGS})",
            manifest.settings.len()
        )));
    }
    let mut seen_keys = HashSet::with_capacity(manifest.settings.len());
    for def in &manifest.settings {
        if def.key.trim().is_empty()
            || def.key.trim() != def.key
            || def.key.len() > MAX_SETTING_KEY_LEN
        {
            return Err(HostInitError::InvalidManifest(format!(
                "invalid setting key `{}`",
                def.key
            )));
        }
        if !seen_keys.insert(def.key.as_str()) {
            return Err(HostInitError::InvalidManifest(format!(
                "duplicate setting key `{}`",
                def.key
            )));
        }
        validate_bounded_text(
            &format!("setting `{}` label", def.key),
            &def.label,
            MAX_SETTING_LABEL_LEN,
        )?;
        validate_bounded_text(
            &format!("setting `{}` description", def.key),
            &def.description,
            MAX_SETTING_DESC_LEN,
        )?;
        validate_setting_kind(&def.key, &def.kind)?;
    }

    Ok(())
}

fn validate_required_text(field: &str, value: &str, max_len: usize) -> Result<(), HostInitError> {
    if value.trim().is_empty() {
        return Err(HostInitError::InvalidManifest(format!(
            "{field} must not be empty"
        )));
    }
    validate_bounded_text(field, value, max_len)
}

fn validate_bounded_text(field: &str, value: &str, max_len: usize) -> Result<(), HostInitError> {
    if value.len() > max_len {
        return Err(HostInitError::InvalidManifest(format!(
            "{field} exceeds maximum length of {max_len} bytes"
        )));
    }
    Ok(())
}

fn validate_setting_kind(key: &str, kind: &SettingKind) -> Result<(), HostInitError> {
    match kind {
        SettingKind::Bool(_) => Ok(()),
        SettingKind::String(spec) => {
            validate_bounded_text(
                &format!("string setting `{key}` default"),
                &spec.default_val,
                MAX_SETTING_VALUE_LEN,
            )?;
            validate_bounded_text(
                &format!("string setting `{key}` placeholder"),
                &spec.placeholder,
                MAX_SETTING_LABEL_LEN,
            )
        }
        SettingKind::Select(spec) => {
            if spec.options.is_empty() {
                return Err(HostInitError::InvalidManifest(format!(
                    "select setting `{key}` must declare at least one option"
                )));
            }
            if spec.options.len() > MAX_SETTING_OPTIONS {
                return Err(HostInitError::InvalidManifest(format!(
                    "select setting `{key}` exceeds {MAX_SETTING_OPTIONS} options"
                )));
            }
            validate_bounded_text(
                &format!("select setting `{key}` default"),
                &spec.default_val,
                MAX_SETTING_LABEL_LEN,
            )?;
            let mut seen_values = HashSet::with_capacity(spec.options.len());
            for opt in &spec.options {
                validate_bounded_text(
                    &format!("select setting `{key}` option label"),
                    &opt.label,
                    MAX_SETTING_LABEL_LEN,
                )?;
                validate_bounded_text(
                    &format!("select setting `{key}` option value"),
                    &opt.value,
                    MAX_SETTING_LABEL_LEN,
                )?;
                if !seen_values.insert(opt.value.as_str()) {
                    return Err(HostInitError::InvalidManifest(format!(
                        "select setting `{key}` has duplicate option value `{}`",
                        opt.value
                    )));
                }
            }
            if !seen_values.contains(spec.default_val.as_str()) {
                return Err(HostInitError::InvalidManifest(format!(
                    "select setting `{key}` default `{}` is not in options",
                    spec.default_val
                )));
            }
            Ok(())
        }
        SettingKind::Number(range) => {
            if !range.min.is_finite()
                || !range.max.is_finite()
                || !range.step.is_finite()
                || !range.default_val.is_finite()
            {
                return Err(HostInitError::InvalidManifest(format!(
                    "number setting `{key}` bounds and default must be finite"
                )));
            }
            if range.min > range.max {
                return Err(HostInitError::InvalidManifest(format!(
                    "number setting `{key}` has min ({}) > max ({})",
                    range.min, range.max
                )));
            }
            if range.step <= 0.0 {
                return Err(HostInitError::InvalidManifest(format!(
                    "number setting `{key}` step ({}) must be > 0",
                    range.step
                )));
            }
            if range.default_val < range.min || range.default_val > range.max {
                return Err(HostInitError::InvalidManifest(format!(
                    "number setting `{key}` default ({}) is outside {}..={}",
                    range.default_val, range.min, range.max
                )));
            }
            validate_bounded_text(
                &format!("number setting `{key}` unit"),
                &range.unit,
                MAX_SETTING_UNIT_LEN,
            )
        }
    }
}

/// Cross-checks every field of runtime `export manifest()` against the embedded custom section.
///
/// `needs` is compared as a sorted deduplicated set so declaration ordering does not cause false
/// mismatches; every other field must match exactly.
pub fn cross_check_manifests(
    section: &PluginManifest,
    runtime: &PluginManifest,
) -> Result<(), HostInitError> {
    cross_check_manifests_with_abi(section, runtime, ABI_VERSION)
}

pub(crate) fn cross_check_manifests_with_abi(
    section: &PluginManifest,
    runtime: &PluginManifest,
    expected_abi: u32,
) -> Result<(), HostInitError> {
    validate_manifest_with_abi(section, expected_abi)
        .map_err(|e| HostInitError::ManifestMismatch(format!("invalid section manifest: {e}")))?;
    validate_manifest_with_abi(runtime, expected_abi)
        .map_err(|e| HostInitError::ManifestMismatch(format!("invalid runtime manifest: {e}")))?;

    if section.abi_version != runtime.abi_version {
        return Err(HostInitError::ManifestMismatch(format!(
            "abi_version mismatch: section={}, runtime={}",
            section.abi_version, runtime.abi_version
        )));
    }
    if section.id != runtime.id {
        return Err(HostInitError::ManifestMismatch(format!(
            "id mismatch: section=`{}`, runtime=`{}`",
            section.id, runtime.id
        )));
    }

    let mut section_needs = section.needs.clone();
    let mut runtime_needs = runtime.needs.clone();
    section_needs.sort();
    section_needs.dedup();
    runtime_needs.sort();
    runtime_needs.dedup();
    if section_needs != runtime_needs {
        return Err(HostInitError::ManifestMismatch(format!(
            "needs mismatch: section={section_needs:?}, runtime={runtime_needs:?}"
        )));
    }

    if section.name != runtime.name {
        return Err(HostInitError::ManifestMismatch("name mismatch".to_owned()));
    }
    if section.version != runtime.version {
        return Err(HostInitError::ManifestMismatch(
            "version mismatch".to_owned(),
        ));
    }
    if section.description != runtime.description {
        return Err(HostInitError::ManifestMismatch(
            "description mismatch".to_owned(),
        ));
    }
    if section.authors != runtime.authors {
        return Err(HostInitError::ManifestMismatch(
            "authors mismatch".to_owned(),
        ));
    }
    if section.tags != runtime.tags {
        return Err(HostInitError::ManifestMismatch("tags mismatch".to_owned()));
    }
    if section.default_enabled != runtime.default_enabled {
        return Err(HostInitError::ManifestMismatch(
            "default_enabled mismatch".to_owned(),
        ));
    }
    if section.requires_restart != runtime.requires_restart {
        return Err(HostInitError::ManifestMismatch(
            "requires_restart mismatch".to_owned(),
        ));
    }
    if section.dependencies != runtime.dependencies {
        return Err(HostInitError::ManifestMismatch(
            "dependencies mismatch".to_owned(),
        ));
    }
    if section.settings != runtime.settings {
        return Err(HostInitError::ManifestMismatch(
            "settings mismatch".to_owned(),
        ));
    }

    Ok(())
}
