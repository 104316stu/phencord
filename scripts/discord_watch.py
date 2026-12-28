#!/usr/bin/env python3
"""Check Discord Stable manifests, scan new builds, and maintain the update issue."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any, Callable

sys.path.insert(0, str(Path(__file__).resolve().parent))
import discord_watch_issue  # noqa: E402
import phoenix_pins  # noqa: E402


def build_changed(pinned: dict[str, Any], latest: dict[str, Any]) -> bool:
    """Compare build identity `(version, sha256, size)` while ignoring CDN hostname rotation."""
    return (
        str(pinned.get("version", "")).strip() != str(latest.get("version", "")).strip()
        or str(pinned.get("sha256", "")).strip().lower() != str(latest.get("sha256", "")).strip().lower()
        or int(pinned.get("size", 0)) != int(latest.get("size", 0))
    )


def check_stable_updates(
    pins_data: dict[str, Any],
    *,
    fetcher: Callable[[str, str, str], dict[str, Any]] = phoenix_pins.fetch_manifest,
) -> dict[str, Any]:
    """Query Discord manifests for all enabled targets in `phoenix-pins.json`."""
    _, _, cache_key = phoenix_pins.validate_pins(pins_data)
    results: list[dict[str, Any]] = []
    changed_targets: list[str] = []

    for entry in pins_data["targets"]:
        if not entry.get("enabled", False):
            continue
        tid = str(entry["id"])
        platform = str(entry["platform"])
        arch = str(entry["arch"])
        channel = str(entry["channel"])
        pinned = {
            "version": str(entry["version"]).strip(),
            "url": str(entry["url"]).strip(),
            "sha256": str(entry["sha256"]).strip().lower(),
            "size": int(entry["size"]),
            "binary_sha256": str(entry["binary_sha256"]).strip().lower(),
        }
        latest = fetcher(platform, arch, channel)
        changed = build_changed(pinned, latest)
        if changed:
            changed_targets.append(tid)
        results.append(
            {
                "id": tid,
                "platform": platform,
                "arch": arch,
                "channel": channel,
                "binary_relpath": str(entry["binary_relpath"]),
                "pinned": pinned,
                "latest": latest,
                "changed": changed,
            }
        )

    return {
        "channel": str(pins_data.get("channel", "stable")),
        "has_updates": bool(changed_targets),
        "all_caught_up": not changed_targets,
        "changed_targets": changed_targets,
        "osx_arm64_changed": "osx-arm64" in changed_targets,
        "pins_cache_key": cache_key,
        "targets": results,
    }


def report_key(check: dict[str, Any], commit: str) -> str:
    """Names one state of the world: these builds of Discord, this commit of Phencord."""
    builds = [[t["id"], t["latest"]["version"], t["latest"]["sha256"]] for t in check["targets"]]
    raw = json.dumps([commit, builds], separators=(",", ":"))
    return hashlib.sha256(raw.encode("utf-8")).hexdigest()[:16]


def _cmd_check(args: argparse.Namespace) -> int:
    pins_data = json.loads(args.pins.read_text(encoding="utf-8"))
    check = check_stable_updates(pins_data)
    check["report_key"] = report_key(check, os.environ.get("GITHUB_SHA", ""))
    # Nothing new since the last time means nothing to download and scan again.
    check["needs_report"] = check["has_updates"] and not (
        args.repo and discord_watch_issue.is_reported(args.repo, check["report_key"])
    )
    if args.out is not None:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(check, indent=2) + "\n", encoding="utf-8")
    if args.github_output is not None:
        with args.github_output.open("a", encoding="utf-8") as out:
            out.write(f"needs_report={'true' if check['needs_report'] else 'false'}\n")
            out.write(f"all_caught_up={'true' if check['all_caught_up'] else 'false'}\n")
            out.write(f"osx_arm64_changed={'true' if check['osx_arm64_changed'] else 'false'}\n")
            out.write(f"pins_cache_key={check['pins_cache_key']}\n")
    summary_lines = ["### Discord Stable Watch"]
    if check["has_updates"]:
        summary_lines.append(f"- New Stable builds found: {', '.join(check['changed_targets'])}")
        if not check["needs_report"]:
            summary_lines.append("- The open issue tells about them already.")
    else:
        summary_lines.append("- All pinned Discord Stable builds are up to date.")
    summary_text = "\n".join(summary_lines) + "\n"
    print(summary_text, end="")
    if args.summary is not None:
        with args.summary.open("a", encoding="utf-8") as fh:
            fh.write(summary_text)
    return 0


def _cmd_scan(args: argparse.Namespace) -> int:
    check = json.loads(args.check.read_text(encoding="utf-8"))
    for entry in check["targets"]:
        tid = entry["id"]
        base_report = args.baseline_reports / f"{tid}.json"
        new_report = args.new_reports / f"{tid}.json"
        pinned = phoenix_pins.pinned_binary(args.phencord, {**entry, **entry["pinned"]}, args.baseline_bin_dir)
        phoenix_pins.scan_binary(args.phencord, pinned, base_report)
        if entry["changed"]:
            rel = phoenix_pins.validate_relpath(entry["binary_relpath"], tid)
            new_bin = args.new_bin_dir / tid / rel.name
            phoenix_pins.fetch_build(args.phencord, entry["platform"], entry["arch"], entry["latest"], rel, new_bin)
            phoenix_pins.scan_binary(args.phencord, new_bin, new_report)
        else:
            new_report.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(base_report, new_report)
    return 0


def _cmd_render(args: argparse.Namespace) -> int:
    check = json.loads(args.check.read_text(encoding="utf-8"))
    baseline_table = json.loads(args.baseline_table.read_text(encoding="utf-8"))
    new_table = json.loads(args.new_table.read_text(encoding="utf-8"))
    abi_diff = json.loads(args.abi_diff.read_text(encoding="utf-8")) if args.abi_diff else None

    report_diffs: dict[str, dict[str, Any]] = {}
    for entry in check["targets"]:
        if not entry.get("changed"):
            continue
        tid = str(entry["id"])
        old_rep, new_rep = (
            json.loads((folder / f"{tid}.json").read_text(encoding="utf-8"))
            for folder in (args.baseline_reports, args.new_reports)
        )
        report_diffs[tid] = discord_watch_issue.diff_scan_reports(old_rep, new_rep)

    title, body = discord_watch_issue.render_issue(
        check,
        report_diffs,
        baseline_table,
        new_table,
        abi_diff=abi_diff,
    )
    if args.out_json is not None:
        args.out_json.parent.mkdir(parents=True, exist_ok=True)
        args.out_json.write_text(json.dumps({"title": title, "body": body}, indent=2) + "\n", encoding="utf-8")
    if args.out_body is not None:
        args.out_body.parent.mkdir(parents=True, exist_ok=True)
        args.out_body.write_text(body, encoding="utf-8")
    print(f"# {title}\n\n{body}", end="")
    return 0


def _cmd_sync_issue(args: argparse.Namespace) -> int:
    repo = args.repo or os.environ.get("GITHUB_REPOSITORY", "")
    if not repo:
        raise ValueError("--repo or GITHUB_REPOSITORY is required")
    title = None
    body = None
    if not args.close:
        if args.issue_json is None:
            raise ValueError("--issue-json is required unless --close is set")
        payload = json.loads(args.issue_json.read_text(encoding="utf-8"))
        title = str(payload["title"])
        body = str(payload["body"])
    status = discord_watch_issue.sync_issue(
        repo=repo,
        label=args.label,
        title=title,
        body=body,
        close=args.close,
        dry_run=args.dry_run,
    )
    print(status)
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Discord Stable build watcher and issue sync.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_chk = sub.add_parser("check", help="Check Discord Stable manifests against phoenix-pins.json.")
    p_chk.add_argument("--pins", type=Path, default=Path(".github/phoenix-pins.json"))
    p_chk.add_argument("--out", type=Path, default=None)
    p_chk.add_argument("--github-output", type=Path, default=None)
    p_chk.add_argument("--summary", type=Path, default=None)
    p_chk.add_argument("--repo", default="", help="Look into the open issue of this repository first")

    p_scan = sub.add_parser("scan", help="Download and scan pinned and changed Stable builds.")
    p_scan.add_argument("--check", type=Path, required=True)
    p_scan.add_argument("--phencord", type=Path, required=True)
    p_scan.add_argument("--baseline-bin-dir", type=Path, required=True)
    p_scan.add_argument("--new-bin-dir", type=Path, required=True)
    p_scan.add_argument("--baseline-reports", type=Path, required=True)
    p_scan.add_argument("--new-reports", type=Path, required=True)

    p_ren = sub.add_parser("render", help="Render the single discord-update issue title and body.")
    p_ren.add_argument("--check", type=Path, required=True)
    p_ren.add_argument("--baseline-reports", type=Path, required=True)
    p_ren.add_argument("--new-reports", type=Path, required=True)
    p_ren.add_argument("--baseline-table", type=Path, required=True)
    p_ren.add_argument("--new-table", type=Path, required=True)
    p_ren.add_argument("--abi-diff", type=Path, default=None)
    p_ren.add_argument("--out-json", type=Path, default=None)
    p_ren.add_argument("--out-body", type=Path, default=None)

    p_sync = sub.add_parser("sync-issue", help="Create, update, deduplicate, or close the tracking issue.")
    p_sync.add_argument("--repo", default="")
    p_sync.add_argument("--label", default=discord_watch_issue.LABEL_NAME)
    p_sync.add_argument("--issue-json", type=Path, default=None)
    p_sync.add_argument("--close", action="store_true")
    p_sync.add_argument("--dry-run", action="store_true")

    args = parser.parse_args(argv)
    try:
        if args.command == "check":
            return _cmd_check(args)
        if args.command == "scan":
            return _cmd_scan(args)
        if args.command == "render":
            return _cmd_render(args)
        return _cmd_sync_issue(args)
    except (OSError, ValueError, RuntimeError, json.JSONDecodeError, subprocess.CalledProcessError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
