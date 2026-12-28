"""Type predicates and expectation loaders shared by scripts/check-phoenix-report.py."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from phoenix_report_fields import (
    ACTIONS_CORE_FIELDS,
    DEFAULT_EXPECT_BY_OS,
    FAKE_NITRO_FIELDS,
    MENU_FIELDS,
)


def is_int(val: Any) -> bool:
    return isinstance(val, int) and not isinstance(val, bool)


def is_nonneg_int(val: Any) -> bool:
    return is_int(val) and val >= 0


def is_pos_int(val: Any) -> bool:
    return is_int(val) and val > 0


def field_ok(name: str, val: Any) -> bool:
    return is_pos_int(val) if name.endswith("_rva") else is_nonneg_int(val)


def is_nonempty_pos_int_list(val: Any) -> bool:
    return isinstance(val, list) and len(val) > 0 and all(is_pos_int(x) for x in val)


def is_byte_list(val: Any) -> bool:
    return isinstance(val, list) and len(val) > 0 and all(is_nonneg_int(b) and b <= 255 for b in val)


def is_code_patch(val: Any) -> bool:
    if not isinstance(val, dict) or not is_pos_int(val.get("rva")):
        return False
    orig, patch = val.get("orig_bytes"), val.get("patch_bytes")
    return is_byte_list(orig) and is_byte_list(patch) and len(orig) == len(patch) and orig != patch


def default_expect(target: str) -> dict[str, Any]:
    parts = target.split("-", 1)
    if len(parts) != 2 or parts[0] not in DEFAULT_EXPECT_BY_OS or parts[1] not in ("arm64", "x64"):
        raise ValueError(f"unknown target id {target!r} (expected e.g. osx-arm64, win-x64, linux-x64)")
    fmt, req_shell = DEFAULT_EXPECT_BY_OS[parts[0]]
    is_elf = fmt == "elf"
    return {
        "format": fmt,
        "arch": parts[1],
        "fake_nitro_min": 14 if is_elf else len(FAKE_NITRO_FIELDS),
        "actions_core_min": 0 if is_elf else len(ACTIONS_CORE_FIELDS),
        "actions_total_min": 0 if is_elf else 74,
        "menus_total_min": len(MENU_FIELDS),
        "require_shell_execute": req_shell,
        "require_taskbar_patches": parts[0] == "win" and parts[1] == "x64",
        "require_client_hooks": not is_elf,
        "require_composer_hooks": not is_elf,
        "require_rest_intercept": True,
        "allow_missing": [],
    }


def allow_missing_set(expect: dict[str, Any]) -> frozenset[str]:
    raw = expect.get("allow_missing", ())
    if isinstance(raw, (list, tuple, set, frozenset)):
        return frozenset(str(item) for item in raw)
    return frozenset()


def load_expect(pins_path: Path | None, target: str) -> dict[str, Any]:
    if pins_path is None or not pins_path.is_file():
        return default_expect(target)
    pins = json.loads(pins_path.read_text(encoding="utf-8"))
    for entry in pins.get("targets", []):
        if entry.get("id") == target:
            base = default_expect(target)
            base.update(entry.get("expect", {}))
            return base
    raise ValueError(f"target {target!r} not found in {pins_path}")


def require_fields(
    obj: dict[str, Any],
    fields: tuple[str, ...],
    prefix: str,
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> None:
    for name in fields:
        val = obj.get(name)
        if val is None and f"{prefix}.{name}" in allow_missing:
            continue
        if not field_ok(name, val):
            kind = "positive integer" if name.endswith("_rva") else "non-negative integer"
            errors.append(f"{prefix}.{name} is missing or not a {kind}")


def require_subdict_fields(
    parent: dict[str, Any],
    key: str,
    fields: tuple[str, ...],
    prefix: str,
    errors: list[str],
    allow_missing: frozenset[str] = frozenset(),
) -> dict[str, Any] | None:
    sub = parent.get(key)
    if sub is None and f"{prefix}.{key}" in allow_missing:
        return None
    if not isinstance(sub, dict):
        errors.append(f"{prefix}.{key} is missing or not an object")
        return None
    require_fields(sub, fields, f"{prefix}.{key}", errors, allow_missing)
    return sub


def require_poll_site(parent: dict[str, Any], key: str, prefix: str, errors: list[str]) -> None:
    site = parent.get(key)
    if not isinstance(site, dict):
        errors.append(f"{prefix}.{key} is missing or not an object")
        return
    if not is_pos_int(site.get("rva")):
        errors.append(f"{prefix}.{key}.rva must be a positive integer")
    if not is_nonneg_int(site.get("state_offset")):
        errors.append(f"{prefix}.{key}.state_offset must be a non-negative integer")
