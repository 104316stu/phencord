#!/usr/bin/env python3
"""Issue rendering, report diffing, and GitHub issue sync for Discord Stable watch."""

from __future__ import annotations

import json
import os
import re
import subprocess
import tempfile
from collections import defaultdict
from pathlib import Path
from typing import Any, Callable

SCAN_SECTIONS = (
    "access_gate",
    "mana_theme",
    "gateway",
    "settings",
    "gpui",
    "fake_nitro",
    "plugin_hooks",
    "actions",
    "menus",
    "sidebar_collapse",
)

LABEL_NAME = "discord-update"
LABEL_COLOR = "d93f0b"
LABEL_DESCRIPTION = "Automated report for new Discord Stable builds"
MAX_INLINE_PLUGIN_REASONS = 5
MAX_INDIVIDUAL_LOST_PER_SYSTEM = 10


def sanitize_plain_text(text: str) -> str:
    """Keep plain printable ASCII without `@` mentions, control chars, or emoji."""
    cleaned = text.replace("\r", " ").replace("\n", " ").replace("\t", " ")
    cleaned = cleaned.replace("@", "")
    cleaned = "".join(ch for ch in cleaned if 0x20 <= ord(ch) <= 0x7E)
    return re.sub(r" {2,}", " ", cleaned).strip()


def sanitize_markdown_body(text: str) -> str:
    """Ensure the rendered issue body is strictly ASCII, has zero `@`, and clean newlines."""
    lines = []
    for raw_line in text.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        line = raw_line.replace("@", "")
        line = "".join(ch for ch in line if 0x20 <= ord(ch) <= 0x7E)
        lines.append(line.rstrip())
    text_out = "\n".join(lines).strip()
    return re.sub(r"\n{3,}", "\n\n", text_out) + "\n"


def _collect_section_leaves(value: Any, prefix: str, out: dict[str, Any]) -> None:
    if value is None:
        return
    if isinstance(value, dict):
        if set(value.keys()) == {"Ok"}:
            _collect_section_leaves(value["Ok"], prefix, out)
            return
        if set(value.keys()) == {"Err"}:
            return
        for key, child in value.items():
            child_prefix = f"{prefix}.{key}" if prefix else key
            _collect_section_leaves(child, child_prefix, out)
    elif isinstance(value, list):
        # One place, however long it is. Discord with an icon less has lost nothing.
        if value:
            out[prefix] = len(value)
    else:
        out[prefix] = value


def diff_scan_reports(old_report: dict[str, Any], new_report: dict[str, Any]) -> dict[str, Any]:
    """Compare two `phencord check --json` reports across all scanner sections."""
    old_leaves: dict[str, Any] = {}
    new_leaves: dict[str, Any] = {}
    failed_sections: dict[str, dict[str, Any]] = {}
    individual_lost: list[str] = []

    for section in SCAN_SECTIONS:
        old_sec = old_report.get(section)
        new_sec = new_report.get(section)
        sec_old: dict[str, Any] = {}
        sec_new: dict[str, Any] = {}
        _collect_section_leaves(old_sec, section, sec_old)
        _collect_section_leaves(new_sec, section, sec_new)
        old_leaves.update(sec_old)
        new_leaves.update(sec_new)

        sec_lost = sorted(k for k in sec_old if k not in sec_new)
        if isinstance(new_sec, dict) and "Err" in new_sec and isinstance(old_sec, dict) and "Ok" in old_sec:
            failed_sections[section] = {
                "error": sanitize_plain_text(str(new_sec["Err"])),
                "lost_count": len(sec_lost),
            }
        else:
            individual_lost.extend(sec_lost)

    total_lost = sum(1 for k in old_leaves if k not in new_leaves)
    total_gained = sum(1 for k in new_leaves if k not in old_leaves)
    return {
        "old_leaf_count": len(old_leaves),
        "new_leaf_count": len(new_leaves),
        "lost_count": total_lost,
        "gained_count": total_gained,
        "failed_sections": failed_sections,
        "individual_lost": individual_lost,
    }


def diff_plugin_tables(
    baseline_table: dict[str, Any],
    new_table: dict[str, Any],
    changed_targets: list[str],
) -> dict[str, dict[str, list[dict[str, str]]]]:
    """Compare baseline and new plugin availability tables on `changed_targets`."""
    base_by_id = {row["id"]: row for row in baseline_table.get("plugins", [])}
    new_by_id = {row["id"]: row for row in new_table.get("plugins", [])}
    result: dict[str, dict[str, list[dict[str, str]]]] = {}

    for tid in changed_targets:
        stopped: list[dict[str, str]] = []
        degraded: list[dict[str, str]] = []
        recovered: list[dict[str, str]] = []
        for pid, new_row in sorted(new_by_id.items(), key=lambda item: item[1].get("name", item[0])):
            old_row = base_by_id.get(pid)
            if old_row is None:
                continue
            old_st = old_row.get("targets", {}).get(tid)
            new_st = new_row.get("targets", {}).get(tid)
            if not isinstance(old_st, dict) or not isinstance(new_st, dict):
                continue
            old_kind = old_st.get("status")
            new_kind = new_st.get("status")
            name = sanitize_plain_text(str(new_row.get("name", pid)))
            if old_kind in ("works", "partly") and new_kind == "broken":
                stopped.append(
                    {
                        "id": pid,
                        "name": name,
                        "prev": str(old_kind),
                        "missing": sanitize_plain_text(str(new_st.get("missing", "unknown hook"))),
                    }
                )
            elif old_kind == "works" and new_kind == "partly":
                degraded.append(
                    {
                        "id": pid,
                        "name": name,
                        "reason": sanitize_plain_text(str(new_st.get("reason", "partial hooks missing"))),
                    }
                )
            elif old_kind == "broken" and new_kind in ("works", "partly"):
                recovered.append({"id": pid, "name": name, "status": str(new_kind)})
        result[tid] = {"stopped": stopped, "degraded": degraded, "recovered": recovered}
    return result


def build_issue_title(changed_entries: list[dict[str, Any]]) -> str:
    """Build a short, deterministic plain-ASCII title listing new Stable versions."""
    versions_by_ver: dict[str, list[str]] = defaultdict(list)
    for entry in changed_entries:
        ver = sanitize_plain_text(str(entry["latest"]["version"]))
        tid = sanitize_plain_text(str(entry["id"]))
        versions_by_ver[ver].append(tid)
    if not versions_by_ver:
        return "Discord Stable update check"
    if len(versions_by_ver) == 1:
        ver = next(iter(versions_by_ver))
        return f"Discord Stable update: {ver}"
    parts = [f"{ver} ({', '.join(tids)})" for ver, tids in sorted(versions_by_ver.items())]
    return sanitize_plain_text(f"Discord Stable update: {'; '.join(parts)}")


def _format_plugin_list(items: list[dict[str, str]], detail_key: str) -> list[str]:
    ordered = sorted(items, key=lambda item: item["name"].lower())
    if len(ordered) <= MAX_INLINE_PLUGIN_REASONS:
        return [f"  - {item['name']} ({item[detail_key]})" for item in ordered]
    names = ", ".join(item["name"] for item in ordered)
    return [f"  {names}"]


def _section_counts(paths: list[str]) -> str:
    counts: dict[str, int] = defaultdict(int)
    for path in paths:
        sec = path.split(".", 1)[0]
        counts[sec] += 1
    parts = [f"{sec} ({cnt})" for sec, cnt in sorted(counts.items(), key=lambda pair: (-pair[1], pair[0]))]
    return ", ".join(parts)


def render_issue(
    check_data: dict[str, Any],
    report_diffs: dict[str, dict[str, Any]],
    baseline_table: dict[str, Any],
    new_table: dict[str, Any],
    abi_diff: dict[str, Any] | None = None,
) -> tuple[str, str]:
    """Render `(title, body)` for the single `discord-update` GitHub issue."""
    targets = list(check_data.get("targets", []))
    changed_entries = [t for t in targets if t.get("changed")]
    unchanged_entries = [t for t in targets if not t.get("changed")]
    changed_ids = [str(t["id"]) for t in changed_entries]

    plugin_diffs = diff_plugin_tables(baseline_table, new_table, changed_ids)
    total_lost = sum(report_diffs.get(tid, {}).get("lost_count", 0) for tid in changed_ids)
    affected_stopped = {item["id"] for tid in changed_ids for item in plugin_diffs[tid]["stopped"]}
    affected_degraded = {item["id"] for tid in changed_ids for item in plugin_diffs[tid]["degraded"]}
    affected_plugins = affected_stopped | affected_degraded
    abi_changes = list(abi_diff.get("changes", [])) if abi_diff else []

    title = build_issue_title(changed_entries)
    lines: list[str] = []

    is_broken = bool(total_lost or affected_plugins or abi_changes)
    if not is_broken:
        lines.append("Nothing is lost in the new Discord Stable build.")
    else:
        summary_parts: list[str] = []
        if total_lost:
            summary_parts.append(f"{total_lost} scanner places lost")
        if affected_stopped:
            summary_parts.append(f"{len(affected_stopped)} plugins stopped working")
        if affected_degraded:
            summary_parts.append(f"{len(affected_degraded)} plugins reduced to partial")
        if abi_changes:
            summary_parts.append(f"{len(abi_changes)} ARM64 function parameter changes")
        lines.append(
            f"New Discord Stable build needs attention across {len(changed_entries)} "
            f"system{'s' if len(changed_entries) != 1 else ''}: {', '.join(summary_parts)}."
        )

    lines.extend(
        [
            "",
            "## Builds",
            "",
            "| System | Pinned | New Stable | Lost places | Stopped | Works in part |",
            "|---|---|---|---|---|---|",
        ]
    )
    for entry in changed_entries:
        tid = sanitize_plain_text(str(entry["id"]))
        old_ver = sanitize_plain_text(str(entry["pinned"]["version"]))
        new_ver = sanitize_plain_text(str(entry["latest"]["version"]))
        lost = report_diffs.get(tid, {}).get("lost_count", 0)
        pdiff = plugin_diffs[tid]
        lines.append(
            f"| `{tid}` | `{old_ver}` | `{new_ver}` | {lost} | {len(pdiff['stopped'])} | {len(pdiff['degraded'])} |"
        )
    if unchanged_entries:
        still = ", ".join(
            f"{sanitize_plain_text(str(e['id']))} ({sanitize_plain_text(str(e['pinned']['version']))})"
            for e in unchanged_entries
        )
        lines.extend(["", f"Unchanged systems: {still}."])

    lines.extend(["", "## Plugins", ""])
    any_plugin_change = False
    for tid in changed_ids:
        pdiff = plugin_diffs[tid]
        stopped = pdiff["stopped"]
        degraded = pdiff["degraded"]
        recovered = pdiff["recovered"]
        if not stopped and not degraded and not recovered:
            continue
        any_plugin_change = True
        safe_tid = sanitize_plain_text(tid)
        lines.append(f"### `{safe_tid}`")
        if stopped:
            lines.append(f"- Stopped working ({len(stopped)}):")
            lines.extend(_format_plugin_list(stopped, "missing"))
        if degraded:
            lines.append(f"- Works in part ({len(degraded)}):")
            lines.extend(_format_plugin_list(degraded, "reason"))
        if recovered:
            rec_names = ", ".join(sorted(item["name"] for item in recovered))
            lines.append(f"- Recovered ({len(recovered)}): {rec_names}")
        lines.append("")
    if not any_plugin_change:
        lines.append("No plugin lost support on the updated systems.")

    if abi_diff is not None:
        compared = int(abi_diff.get("compared", 0))
        lines.extend(["", "## ARM64 function parameters", ""])
        if not abi_changes:
            lines.append(f"Compared {compared} macOS arm64 functions: no parameter changes.")
        else:
            lines.append(f"Compared {compared} macOS arm64 functions: {len(abi_changes)} changed.")
            lines.extend(
                [
                    "",
                    "| Function | Pinned registers | New registers |",
                    "|---|---|---|",
                ]
            )
            for item in abi_changes:
                field = sanitize_plain_text(str(item["field"]))
                old_regs = sanitize_plain_text(str(item["old_regs"]))
                new_regs = sanitize_plain_text(str(item["new_regs"]))
                lines.append(f"| `{field}` | `{old_regs}` | `{new_regs}` |")

    if total_lost > 0:
        lines.extend(["", "## Lost scanner places", ""])
        for tid in changed_ids:
            rdiff = report_diffs.get(tid, {})
            lost_cnt = rdiff.get("lost_count", 0)
            if lost_cnt == 0:
                continue
            safe_tid = sanitize_plain_text(tid)
            parts: list[str] = []
            for sec, info in sorted(rdiff.get("failed_sections", {}).items()):
                parts.append(f"`{sec}` failed ({info['lost_count']} places: {info['error']})")
            indiv = rdiff.get("individual_lost", [])
            if indiv:
                if len(indiv) <= MAX_INDIVIDUAL_LOST_PER_SYSTEM:
                    listed = ", ".join(f"`{sanitize_plain_text(p)}`" for p in indiv)
                    parts.append(listed)
                else:
                    parts.append(f"{len(indiv)} individual places: {_section_counts(indiv)}")
            lines.append(f"- `{safe_tid}` ({lost_cnt} lost): {'; '.join(parts)}")
        lines.append("")

    lines.extend(
        [
            "",
            "## What to do",
            "",
            "Phencord does not offer this build to anybody yet, and a build of Discord stops 14 days after it was made.",
            "",
            *(["1. Find the lost places again, see `docs/SIGSCAN_FIX_GUIDE.md`."] if is_broken else []),
            "1. Refresh the pins with `python3 -B scripts/phoenix_pins.py update --phencord target/release/phencord`.",
            "1. Set `phoenix_version` in `Cargo.toml` to the new version and publish a release.",
            "",
            "---",
            "The Discord Stable watch workflow keeps this issue up to date. "
            "It closes when `.github/phoenix-pins.json` has the latest builds.",
            "",
            _marker(str(check_data.get("report_key", ""))),
        ]
    )

    body = sanitize_markdown_body("\n".join(lines))
    return sanitize_plain_text(title), body


def _default_gh_runner(args: list[str]) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["gh", *args],
        capture_output=True,
        text=True,
        check=True,
        shell=False,
    )


def _list_open_tracking_issues(
    repo: str,
    label: str,
    runner: Callable[[list[str]], subprocess.CompletedProcess[str]],
) -> list[dict[str, Any]]:
    proc = runner(
        [
            "issue",
            "list",
            "--repo",
            repo,
            "--label",
            label,
            "--state",
            "open",
            "--json",
            "number,title,body",
            "--limit",
            "50",
        ]
    )
    issues = json.loads(proc.stdout or "[]")
    return sorted(issues, key=lambda item: int(item["number"]))


def _marker(key: str) -> str:
    return f"<!-- phencord-watch: {sanitize_plain_text(key)} -->"


def is_reported(
    repo: str,
    key: str,
    *,
    label: str = LABEL_NAME,
    runner: Callable[[list[str]], subprocess.CompletedProcess[str]] = _default_gh_runner,
) -> bool:
    """Says whether the open issue is about exactly this state, see `discord_watch.report_key`."""
    return any(_marker(key) in str(issue.get("body", "")) for issue in _list_open_tracking_issues(repo, label, runner))


def _ensure_label(
    repo: str,
    label: str,
    runner: Callable[[list[str]], subprocess.CompletedProcess[str]],
) -> None:
    runner(
        [
            "label",
            "create",
            label,
            "--repo",
            repo,
            "--color",
            LABEL_COLOR,
            "--description",
            LABEL_DESCRIPTION,
            "--force",
        ]
    )


def sync_issue(
    *,
    repo: str,
    label: str = LABEL_NAME,
    title: str | None = None,
    body: str | None = None,
    close: bool = False,
    close_comment: str = "Pinned Discord Stable builds now match the latest release. Closing this issue.",
    dry_run: bool = False,
    runner: Callable[[list[str]], subprocess.CompletedProcess[str]] = _default_gh_runner,
) -> str:
    """Create, update, deduplicate, or close the single `discord-update` tracking issue."""
    if not close and (not title or not body):
        raise ValueError("title and body are required unless close=True")
    if dry_run:
        return "dry-run: close open tracking issues" if close else f"dry-run: sync issue {title!r}"

    if close:
        open_issues = _list_open_tracking_issues(repo, label, runner)
        if not open_issues:
            return "no open tracking issue to close"
        safe_comment = sanitize_plain_text(close_comment)
        for issue in open_issues:
            num = str(issue["number"])
            runner(["issue", "close", num, "--repo", repo, "--comment", safe_comment])
        return f"closed {len(open_issues)} tracking issue(s)"

    assert title is not None and body is not None
    safe_title = sanitize_plain_text(title)
    safe_body = sanitize_markdown_body(body)
    _ensure_label(repo, label, runner)
    open_issues = _list_open_tracking_issues(repo, label, runner)

    with tempfile.NamedTemporaryFile("w", encoding="utf-8", suffix=".md", delete=False) as tmp:
        tmp.write(safe_body)
        body_file = tmp.name

    try:
        if not open_issues:
            runner(
                [
                    "issue",
                    "create",
                    "--repo",
                    repo,
                    "--label",
                    label,
                    "--title",
                    safe_title,
                    "--body-file",
                    body_file,
                ]
            )
            return "created tracking issue"

        primary = open_issues[0]
        primary_num = str(primary["number"])
        same_title = str(primary.get("title", "")).strip() == safe_title
        same_body = sanitize_markdown_body(str(primary.get("body", ""))) == safe_body
        action = f"issue #{primary_num} already up to date"
        if not (same_title and same_body):
            runner(
                [
                    "issue",
                    "edit",
                    primary_num,
                    "--repo",
                    repo,
                    "--title",
                    safe_title,
                    "--body-file",
                    body_file,
                ]
            )
            action = f"updated issue #{primary_num}"

        for duplicate in open_issues[1:]:
            dup_num = str(duplicate["number"])
            runner(
                [
                    "issue",
                    "close",
                    dup_num,
                    "--repo",
                    repo,
                    "--comment",
                    f"Closing duplicate tracking issue in favor of #{primary_num}.",
                ]
            )
        if len(open_issues) > 1:
            action += f" and closed {len(open_issues) - 1} duplicate(s)"
        return action
    finally:
        if os.path.exists(body_file):
            os.unlink(body_file)
