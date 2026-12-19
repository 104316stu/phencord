//! Strict validation for artifact names, plugin manifests, and component binary headers.

use std::collections::HashSet;

use anyhow::{bail, Result};
use phencord_sdk::{
    Grant, GrantV2, PluginManifest, PluginManifestV2, SettingKind, ABI_VERSION, ABI_VERSION_V2,
    ALLOWED_GATEWAY_EVENTS, ALL_PLUGIN_TAGS, MAX_GATEWAY_EVENTS,
};

/// Maximum accepted `.wasm` component size (8 MiB), matching `phencord-wasm-host`.
pub const MAX_WASM_BYTES: usize = 8 * 1024 * 1024;
/// Maximum accepted `"phencord-manifest-v1"` JSON custom section size (64 KiB).
pub const MAX_MANIFEST_SECTION_BYTES: usize = 64 * 1024;

const MAX_ARTIFACT_NAME_LEN: usize = 128;
const MAX_PLUGIN_ID_LEN: usize = 64;
const MAX_PLUGIN_NAME_LEN: usize = 128;
const MAX_PLUGIN_VERSION_LEN: usize = 64;
const MAX_PLUGIN_DESC_LEN: usize = 1024;
const MAX_PLUGIN_AUTHORS: usize = 16;
const MAX_PLUGIN_DEPENDENCIES: usize = 32;
const MAX_PLUGIN_SETTINGS: usize = 128;
const MAX_SETTING_KEY_LEN: usize = 128;
const MAX_SETTING_LABEL_LEN: usize = 256;
const MAX_SETTING_DESC_LEN: usize = 1024;
const MAX_SETTING_VALUE_LEN: usize = 1024;
const MAX_SETTING_UNIT_LEN: usize = 32;
const MAX_SELECT_OPTIONS: usize = 128;

const WASM_MAGIC: &[u8; 4] = b"\0asm";
const CORE_MODULE_VERSION: [u8; 4] = [0x01, 0x00, 0x00, 0x00];
const COMPONENT_VERSION: [u8; 4] = [0x0d, 0x00, 0x01, 0x00];

/// Checks whether a package name, lib name, or plugin slug is safe for filenames and Cargo args.
pub fn is_valid_artifact_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ARTIFACT_NAME_LEN
        && !name.contains("..")
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Validates a package name, lib name, or plugin slug against path traversal and control chars.
pub fn validate_artifact_name(name: &str, kind: &str) -> Result<()> {
    if !is_valid_artifact_name(name) {
        bail!(
            "invalid {kind} `{name}`: must be 1..={MAX_ARTIFACT_NAME_LEN} ASCII [a-zA-Z0-9._-] chars without `..` or leading/trailing `.`"
        );
    }
    Ok(())
}

/// Checks whether `id` matches `^[a-zA-Z0-9._/-]{1,64}$` without empty, `.`, or `..` segments.
pub fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_PLUGIN_ID_LEN
        && !id.contains("..")
        && !id.starts_with('/')
        && !id.ends_with('/')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && id.split('/').all(|seg| !seg.is_empty() && seg != ".")
}

/// Validates manifest ABI, identifier rules, bounds, duplicate entries, and setting definitions.
pub fn validate_manifest(manifest: &PluginManifest) -> Result<()> {
    validate_manifest_with_abi(manifest, ABI_VERSION)
}

/// Validates an ABI v2 manifest (base with `abi_version = 2`, `needs_v2`, `gateway_events`, `hooks`).
pub fn validate_manifest_v2(manifest: &PluginManifestV2) -> Result<()> {
    validate_manifest_with_abi(&manifest.base, ABI_VERSION_V2)?;
    if manifest.needs_v2.len() > GrantV2::ALL.len() {
        bail!(
            "plugin declares {} v2 grants, exceeding limit of {}",
            manifest.needs_v2.len(),
            GrantV2::ALL.len()
        );
    }
    let mut seen_v2 = HashSet::with_capacity(manifest.needs_v2.len());
    for grant in &manifest.needs_v2 {
        if !seen_v2.insert(*grant) {
            bail!("duplicate grant `{}` in manifest.needs_v2", grant.as_str());
        }
    }
    if !manifest.gateway_events.is_empty() && !manifest.base.needs.contains(&Grant::Gateway) {
        bail!("manifest.gateway_events requires `Gateway` in manifest.base.needs");
    }
    if manifest.gateway_events.len() > MAX_GATEWAY_EVENTS {
        bail!(
            "plugin declares {} gateway_events, exceeding limit of {MAX_GATEWAY_EVENTS}",
            manifest.gateway_events.len()
        );
    }
    let mut seen_events = HashSet::with_capacity(manifest.gateway_events.len());
    for ev in &manifest.gateway_events {
        if !ALLOWED_GATEWAY_EVENTS.contains(&ev.as_str()) {
            bail!("unknown or disallowed gateway event `{ev}`");
        }
        if !seen_events.insert(ev.as_str()) {
            bail!("duplicate gateway event `{ev}`");
        }
    }
    if manifest.hooks.has_unknown_bits() {
        bail!("manifest.hooks contains unknown flag bits");
    }
    Ok(())
}

fn validate_manifest_with_abi(manifest: &PluginManifest, expected_abi: u32) -> Result<()> {
    if manifest.abi_version != expected_abi {
        bail!(
            "unsupported abi_version {} (expected {expected_abi})",
            manifest.abi_version
        );
    }
    if !is_valid_plugin_id(&manifest.id) {
        bail!("invalid plugin id `{}`", manifest.id);
    }
    if manifest.name.trim().is_empty() || manifest.name.len() > MAX_PLUGIN_NAME_LEN {
        bail!(
            "plugin name must be non-empty and at most {MAX_PLUGIN_NAME_LEN} bytes"
        );
    }
    if manifest.version.trim().is_empty() || manifest.version.len() > MAX_PLUGIN_VERSION_LEN {
        bail!(
            "plugin version must be non-empty and at most {MAX_PLUGIN_VERSION_LEN} bytes"
        );
    }
    if manifest.description.len() > MAX_PLUGIN_DESC_LEN {
        bail!(
            "plugin description is {} bytes, exceeding limit of {MAX_PLUGIN_DESC_LEN}",
            manifest.description.len()
        );
    }
    if manifest.authors.len() > MAX_PLUGIN_AUTHORS {
        bail!(
            "plugin declares {} authors, exceeding limit of {MAX_PLUGIN_AUTHORS}",
            manifest.authors.len()
        );
    }
    for author in &manifest.authors {
        if author.trim().is_empty() || author.len() > MAX_PLUGIN_NAME_LEN {
            bail!("invalid plugin author `{author}`");
        }
    }

    if manifest.tags.len() > ALL_PLUGIN_TAGS.len() {
        bail!(
            "plugin declares {} tags, exceeding limit of {}",
            manifest.tags.len(),
            ALL_PLUGIN_TAGS.len()
        );
    }
    let mut seen_tags = HashSet::with_capacity(manifest.tags.len());
    for tag in &manifest.tags {
        if !ALL_PLUGIN_TAGS.contains(&tag.as_str()) {
            bail!("unknown plugin tag `{tag}`");
        }
        if !seen_tags.insert(tag.as_str()) {
            bail!("duplicate plugin tag `{tag}`");
        }
    }

    if manifest.needs.len() > Grant::ALL.len() {
        bail!(
            "plugin declares {} grants, exceeding limit of {}",
            manifest.needs.len(),
            Grant::ALL.len()
        );
    }
    let mut seen_needs = HashSet::with_capacity(manifest.needs.len());
    for grant in &manifest.needs {
        if !seen_needs.insert(*grant) {
            bail!("duplicate grant `{}` in manifest.needs", grant.as_str());
        }
    }

    if manifest.dependencies.len() > MAX_PLUGIN_DEPENDENCIES {
        bail!(
            "plugin declares {} dependencies, exceeding limit of {MAX_PLUGIN_DEPENDENCIES}",
            manifest.dependencies.len()
        );
    }
    let mut seen_deps = HashSet::with_capacity(manifest.dependencies.len());
    for dep in &manifest.dependencies {
        if !is_valid_plugin_id(dep) {
            bail!("invalid dependency plugin id `{dep}`");
        }
        if dep == &manifest.id {
            bail!("plugin `{}` must not depend on itself", manifest.id);
        }
        if !seen_deps.insert(dep.as_str()) {
            bail!("duplicate dependency `{dep}`");
        }
    }

    if manifest.settings.len() > MAX_PLUGIN_SETTINGS {
        bail!(
            "plugin declares {} settings, exceeding limit of {MAX_PLUGIN_SETTINGS}",
            manifest.settings.len()
        );
    }
    let mut seen_keys = HashSet::with_capacity(manifest.settings.len());
    for def in &manifest.settings {
        if def.key.trim().is_empty()
            || def.key.trim() != def.key
            || def.key.len() > MAX_SETTING_KEY_LEN
        {
            bail!("invalid setting key `{}`", def.key);
        }
        if !seen_keys.insert(def.key.as_str()) {
            bail!("duplicate setting key `{}`", def.key);
        }
        if def.label.len() > MAX_SETTING_LABEL_LEN {
            bail!(
                "setting `{}` label exceeds {MAX_SETTING_LABEL_LEN} bytes",
                def.key
            );
        }
        if def.description.len() > MAX_SETTING_DESC_LEN {
            bail!(
                "setting `{}` description exceeds {MAX_SETTING_DESC_LEN} bytes",
                def.key
            );
        }
        validate_setting_kind(&def.key, &def.kind)?;
    }

    Ok(())
}

fn validate_setting_kind(key: &str, kind: &SettingKind) -> Result<()> {
    match kind {
        SettingKind::Bool(_) => Ok(()),
        SettingKind::String(spec) => {
            if spec.default_val.len() > MAX_SETTING_VALUE_LEN {
                bail!("string setting `{key}` default exceeds {MAX_SETTING_VALUE_LEN} bytes");
            }
            if spec.placeholder.len() > MAX_SETTING_LABEL_LEN {
                bail!("string setting `{key}` placeholder exceeds {MAX_SETTING_LABEL_LEN} bytes");
            }
            Ok(())
        }
        SettingKind::Select(spec) => {
            if spec.options.is_empty() {
                bail!("select setting `{key}` must declare at least one option");
            }
            if spec.options.len() > MAX_SELECT_OPTIONS {
                bail!(
                    "select setting `{key}` declares {} options, exceeding limit of {MAX_SELECT_OPTIONS}",
                    spec.options.len()
                );
            }
            if spec.default_val.len() > MAX_SETTING_LABEL_LEN {
                bail!("select setting `{key}` default exceeds {MAX_SETTING_LABEL_LEN} bytes");
            }
            let mut seen_values = HashSet::with_capacity(spec.options.len());
            for opt in &spec.options {
                if opt.label.len() > MAX_SETTING_LABEL_LEN {
                    bail!("select setting `{key}` option label exceeds {MAX_SETTING_LABEL_LEN} bytes");
                }
                if opt.value.len() > MAX_SETTING_LABEL_LEN {
                    bail!("select setting `{key}` option value exceeds {MAX_SETTING_LABEL_LEN} bytes");
                }
                if !seen_values.insert(opt.value.as_str()) {
                    bail!(
                        "select setting `{key}` has duplicate option value `{}`",
                        opt.value
                    );
                }
            }
            if !seen_values.contains(spec.default_val.as_str()) {
                bail!(
                    "select setting `{key}` default `{}` is not in options",
                    spec.default_val
                );
            }
            Ok(())
        }
        SettingKind::Number(range) => {
            if !range.min.is_finite()
                || !range.max.is_finite()
                || !range.step.is_finite()
                || !range.default_val.is_finite()
            {
                bail!("number setting `{key}` bounds and default must be finite");
            }
            if range.min > range.max {
                bail!(
                    "number setting `{key}` has min ({}) > max ({})",
                    range.min,
                    range.max
                );
            }
            if range.step <= 0.0 {
                bail!(
                    "number setting `{key}` step ({}) must be > 0",
                    range.step
                );
            }
            if range.default_val < range.min || range.default_val > range.max {
                bail!(
                    "number setting `{key}` default ({}) is outside {}..={}",
                    range.default_val,
                    range.min,
                    range.max
                );
            }
            if range.unit.len() > MAX_SETTING_UNIT_LEN {
                bail!("number setting `{key}` unit exceeds {MAX_SETTING_UNIT_LEN} bytes");
            }
            Ok(())
        }
    }
}

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> Result<u32> {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        let Some(&byte) = bytes.get(*pos) else {
            bail!("truncated LEB128 u32 in wasm component");
        };
        *pos += 1;
        if shift == 28 && (byte & 0xf0) != 0 {
            bail!("LEB128 u32 overflow in wasm component");
        }
        result |= u32::from(byte & 0x7f) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 35 {
            bail!("LEB128 u32 exceeded 5 bytes in wasm component");
        }
    }
}

/// Verifies `bytes` uses `Encoding::Component` and counts top-level custom sections named `wanted_name`.
pub(crate) fn count_top_level_custom_sections(bytes: &[u8], wanted_name: &str) -> Result<usize> {
    if bytes.len() < 8 || &bytes[0..4] != WASM_MAGIC {
        bail!("invalid wasm binary: missing `\\0asm` header");
    }
    if bytes[4..8] == CORE_MODULE_VERSION {
        bail!("expected WebAssembly Component binary (`Encoding::Component`), got core module");
    }
    if bytes[4..8] != COMPONENT_VERSION {
        bail!(
            "expected WebAssembly Component binary header {:?}, got {:?}",
            COMPONENT_VERSION,
            &bytes[4..8]
        );
    }

    let mut pos = 8usize;
    let mut count = 0usize;
    while pos < bytes.len() {
        let section_id = bytes[pos];
        pos += 1;
        let section_len = read_leb_u32(bytes, &mut pos)? as usize;
        let Some(section_end) = pos.checked_add(section_len) else {
            bail!("wasm section length overflow");
        };
        if section_end > bytes.len() {
            bail!("truncated wasm section payload");
        }
        if section_id == 0 {
            let mut sec_pos = pos;
            let name_len = read_leb_u32(bytes, &mut sec_pos)? as usize;
            let Some(name_end) = sec_pos.checked_add(name_len) else {
                bail!("wasm custom section name length overflow");
            };
            if name_end > section_end {
                bail!("truncated wasm custom section name");
            }
            let name = std::str::from_utf8(&bytes[sec_pos..name_end])
                .map_err(|e| anyhow::anyhow!("invalid UTF-8 in wasm custom section name: {e}"))?;
            if name == wanted_name {
                count = count.saturating_add(1);
            }
        }
        pos = section_end;
    }

    Ok(count)
}
