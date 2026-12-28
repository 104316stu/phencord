#!/usr/bin/env python3
"""Unit tests for `discord_watch.py`, `discord_watch_issue.py`, and workflow security."""

from __future__ import annotations

import json
import re
import subprocess
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import discord_watch  # noqa: E402
import discord_watch_issue  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parent.parent
WATCH_WORKFLOW = REPO_ROOT / ".github/workflows/discord-watch.yml"
CI_WORKFLOW = REPO_ROOT / ".github/workflows/ci.yml"
PINS_PATH = REPO_ROOT / ".github/phoenix-pins.json"

HEX_A = "a" * 64
HEX_B = "b" * 64
HEX_C = "c" * 64


def sample_pins() -> dict[str, Any]:
    return {
        "schema": 1,
        "channel": "stable",
        "targets": [
            {
                "id": "osx-arm64",
                "platform": "osx",
                "arch": "arm64",
                "channel": "stable",
                "version": "2.0.102170",
                "binary_relpath": "Discord.app/Contents/MacOS/Discord",
                "url": "https://stable.dl2.discordapp.net/distro/app/stable/osx/arm64/2.0.102170/full.distro",
                "sha256": HEX_A,
                "size": 300000000,
                "binary_sha256": HEX_B,
                "enabled": True,
            },
            {
                "id": "linux-arm64",
                "platform": "linux",
                "arch": "arm64",
                "channel": "stable",
                "version": "",
                "binary_relpath": "bin/discord-phoenix",
                "url": "",
                "sha256": "",
                "size": 0,
                "binary_sha256": "",
                "enabled": False,
                "disabled_reason": "no stable build",
            },
        ],
    }


def make_table(status_map: dict[str, dict[str, dict[str, str]]]) -> dict[str, Any]:
    plugins = []
    for pid, targets in status_map.items():
        plugins.append({"id": pid, "name": pid.capitalize(), "targets": targets})
    return {"schema_version": 1, "plugin_count": len(plugins), "targets": [], "promised_failures": [], "plugins": plugins}


class TestDiscordWatch(unittest.TestCase):
    def test_check_ignores_cdn_hostname_rotation_and_detects_real_update(self) -> None:
        pins = sample_pins()

        # Same version/sha256/size on a different Discord CDN hostname -> caught up.
        same = discord_watch.check_stable_updates(
            pins,
            fetcher=lambda _p, _a, _c: {
                "version": "2.0.102170",
                "url": "https://dl.discordapp.net/distro/app/stable/osx/arm64/2.0.102170/full.distro",
                "sha256": HEX_A,
                "size": 300000000,
            },
        )
        self.assertFalse(same["has_updates"])
        self.assertTrue(same["all_caught_up"])
        self.assertEqual(same["changed_targets"], [])

        # New version/sha256 -> update detected.
        newer = discord_watch.check_stable_updates(
            pins,
            fetcher=lambda _p, _a, _c: {
                "version": "2.0.102250",
                "url": "https://dl.discordapp.net/distro/app/stable/osx/arm64/2.0.102250/full.distro",
                "sha256": HEX_C,
                "size": 301000000,
            },
        )
        self.assertTrue(newer["has_updates"])
        self.assertFalse(newer["all_caught_up"])
        self.assertEqual(newer["changed_targets"], ["osx-arm64"])
        self.assertTrue(newer["osx_arm64_changed"])

    def test_diff_scan_reports_counts_failed_section_and_individual_losses(self) -> None:
        old = {
            "gpui": {"Ok": {"a_rva": 1, "b_rva": 2}},
            "settings": {"Ok": {"sidebar_rva": 3, "overlay_rva": 4}},
            "menus": {"Ok": {"item_rva": 5}},
        }
        new = {
            "gpui": {"Err": "Switch::description offset not decoded @user 🚀"},
            "settings": {"Ok": {"sidebar_rva": 30, "overlay_rva": None}},
            "menus": {"Ok": {"item_rva": 50, "extra_rva": 60}},
        }
        diff = discord_watch_issue.diff_scan_reports(old, new)
        self.assertEqual(diff["lost_count"], 3)
        self.assertEqual(diff["gained_count"], 1)
        self.assertIn("gpui", diff["failed_sections"])
        self.assertEqual(diff["failed_sections"]["gpui"]["lost_count"], 2)
        self.assertNotIn("@", diff["failed_sections"]["gpui"]["error"])
        self.assertNotIn("🚀", diff["failed_sections"]["gpui"]["error"])
        self.assertEqual(diff["individual_lost"], ["settings.overlay_rva"])

    def test_a_shorter_list_is_not_lost_and_an_empty_one_is(self) -> None:
        old = {"settings": {"Ok": {"names": ["Gear", "Eye", "Bell"], "guards": [{"cmp_rva": 1}], "bytes": [0x0F, 0x84]}}}
        new = {"settings": {"Ok": {"names": ["Gear", "Eye"], "guards": [], "bytes": [0x74]}}}
        diff = discord_watch_issue.diff_scan_reports(old, new)
        self.assertEqual(diff["individual_lost"], ["settings.guards"])
        self.assertEqual((diff["lost_count"], diff["gained_count"]), (1, 0))

    def test_render_clean_update_states_nothing_is_lost_in_first_line(self) -> None:
        check = {
            "targets": [
                {
                    "id": "osx-arm64",
                    "pinned": {"version": "2.0.102170"},
                    "latest": {"version": "2.0.102250"},
                    "changed": True,
                }
            ]
        }
        table = make_table({"fakeNitro": {"osx-arm64": {"status": "works"}}})
        title, body = discord_watch_issue.render_issue(
            check,
            {"osx-arm64": {"lost_count": 0, "failed_sections": {}, "individual_lost": []}},
            table,
            table,
            abi_diff={"compared": 275, "changed_count": 0, "changes": []},
        )
        self.assertEqual(title, "Discord Stable update: 2.0.102250")
        self.assertTrue(body.startswith("Nothing is lost in the new Discord Stable build.\n"))
        self.assertNotIn("Find the lost places", body)
        self.assertNotIn("@", title + body)
        self.assertTrue(all(ch == "\n" or (0x20 <= ord(ch) <= 0x7E) for ch in title + body))

    def test_render_breaking_update_sanitizes_mentions_and_emoji_and_lists_changes(self) -> None:
        check = {
            "targets": [
                {
                    "id": "osx-arm64",
                    "pinned": {"version": "2.0.102170"},
                    "latest": {"version": "2.0.102300"},
                    "changed": True,
                }
            ]
        }
        base_tbl = make_table(
            {
                "alpha": {"osx-arm64": {"status": "works"}},
                "beta": {"osx-arm64": {"status": "works"}},
            }
        )
        new_tbl = make_table(
            {
                "alpha": {"osx-arm64": {"status": "broken", "missing": "the UI layout tap hook @everyone 🔥"}},
                "beta": {"osx-arm64": {"status": "partly", "reason": "Only @fallback works 🎉"}},
            }
        )
        title, body = discord_watch_issue.render_issue(
            check,
            {
                "osx-arm64": {
                    "lost_count": 2,
                    "failed_sections": {"gpui": {"error": "Switch @fail 💥", "lost_count": 2}},
                    "individual_lost": [],
                }
            },
            base_tbl,
            new_tbl,
            abi_diff={
                "compared": 193,
                "changed_count": 1,
                "changes": [
                    {
                        "field": "settings.sidebar_rva",
                        "old_regs": "x0 x1 x2 x3 x8",
                        "new_regs": "x0 x1 x2 x3 x4 x8",
                    }
                ],
            },
        )
        self.assertNotIn("Nothing is lost", body.splitlines()[0])
        self.assertIn("1. Find the lost places again", body)
        self.assertIn("Alpha", body)
        self.assertIn("Beta", body)
        self.assertIn("settings.sidebar_rva", body)
        self.assertIn("x0 x1 x2 x3 x4 x8", body)
        self.assertNotIn("@", title + body)
        self.assertTrue(all(ch == "\n" or (0x20 <= ord(ch) <= 0x7E) for ch in title + body))

    def test_sync_issue_creates_edits_deduplicates_and_closes(self) -> None:
        calls: list[list[str]] = []

        def make_runner(open_issues: list[dict[str, Any]]):
            def run(args: list[str]) -> subprocess.CompletedProcess[str]:
                calls.append(args)
                if args[:2] == ["issue", "list"]:
                    return subprocess.CompletedProcess(args, 0, json.dumps(open_issues), "")
                return subprocess.CompletedProcess(args, 0, "", "")

            return run

        # 1. Create when none open
        calls.clear()
        res = discord_watch_issue.sync_issue(
            repo="aerosstube/phencord",
            title="Discord Stable update: 2.0.102250",
            body="Nothing is lost in the new Discord Stable build.\n",
            runner=make_runner([]),
        )
        self.assertEqual(res, "created tracking issue")
        self.assertTrue(any(c[:2] == ["issue", "create"] and "--body-file" in c for c in calls))

        # 2. No-op when single open issue already matches
        calls.clear()
        res = discord_watch_issue.sync_issue(
            repo="aerosstube/phencord",
            title="Discord Stable update: 2.0.102250",
            body="Nothing is lost in the new Discord Stable build.\n",
            runner=make_runner(
                [
                    {
                        "number": 42,
                        "title": "Discord Stable update: 2.0.102250",
                        "body": "Nothing is lost in the new Discord Stable build.\n",
                    }
                ]
            ),
        )
        self.assertEqual(res, "issue #42 already up to date")
        self.assertFalse(any(c[:2] == ["issue", "edit"] for c in calls))

        # 3. Update primary and close duplicate when >1 open
        calls.clear()
        res = discord_watch_issue.sync_issue(
            repo="aerosstube/phencord",
            title="Discord Stable update: 2.0.102260",
            body="Updated body\n",
            runner=make_runner(
                [
                    {"number": 50, "title": "Old dup", "body": "old"},
                    {"number": 42, "title": "Old primary", "body": "old"},
                ]
            ),
        )
        self.assertIn("updated issue #42", res)
        self.assertIn("closed 1 duplicate", res)
        self.assertTrue(any(c[:3] == ["issue", "edit", "42"] for c in calls))
        self.assertTrue(any(c[:3] == ["issue", "close", "50"] for c in calls))

        # 4. Close all when pins caught up
        calls.clear()
        res = discord_watch_issue.sync_issue(
            repo="aerosstube/phencord",
            close=True,
            runner=make_runner([{"number": 42, "title": "Old", "body": "old"}]),
        )
        self.assertEqual(res, "closed 1 tracking issue(s)")
        self.assertTrue(any(c[:3] == ["issue", "close", "42"] for c in calls))

        # 5. Dry-run executes zero gh commands
        calls.clear()
        res = discord_watch_issue.sync_issue(
            repo="aerosstube/phencord",
            title="Discord Stable update: 2.0.102260",
            body="Body\n",
            dry_run=True,
            runner=make_runner([]),
        )
        self.assertTrue(res.startswith("dry-run:"))
        self.assertEqual(calls, [])

    def test_a_state_that_the_issue_tells_about_is_not_scanned_again(self) -> None:
        def newer(_p: str, _a: str, _c: str) -> dict[str, Any]:
            url = "https://dl.discordapp.net/distro/app/stable/osx/arm64/2.0.102250/full.distro"
            return {"version": "2.0.102250", "url": url, "sha256": HEX_C, "size": 301000000}

        check = discord_watch.check_stable_updates(sample_pins(), fetcher=newer)
        key = discord_watch.report_key(check, "commit-1")
        self.assertNotEqual(key, discord_watch.report_key(check, "commit-2"), "a repair has to be looked at")
        other = json.loads(json.dumps(check))
        other["targets"][0]["latest"]["sha256"] = HEX_A
        self.assertNotEqual(key, discord_watch.report_key(other, "commit-1"), "a new build has to be looked at")

        table = make_table({"fakeNitro": {"osx-arm64": {"status": "works"}}})
        lost = {"osx-arm64": {"lost_count": 0, "failed_sections": {}, "individual_lost": []}}
        _, body = discord_watch_issue.render_issue({**check, "report_key": key}, lost, table, table)

        def runner(args: list[str]) -> subprocess.CompletedProcess[str]:
            self.assertEqual(args[:2], ["issue", "list"])
            return subprocess.CompletedProcess(args, 0, json.dumps([{"number": 7, "title": "", "body": body}]), "")

        self.assertTrue(discord_watch_issue.is_reported("aerosstube/phencord", key, runner=runner))
        self.assertFalse(discord_watch_issue.is_reported("aerosstube/phencord", "0" * 16, runner=runner))

    def test_workflows_satisfy_security_and_fork_guard_invariants(self) -> None:
        watch_text = WATCH_WORKFLOW.read_text(encoding="utf-8")
        ci_text = CI_WORKFLOW.read_text(encoding="utf-8")

        # Fork guard on every job in discord-watch.yml
        self.assertIn('cron: "23 */3 * * *"', watch_text)
        self.assertIn("workflow_dispatch:", watch_text)
        self.assertIn("permissions: {}", watch_text)
        self.assertGreaterEqual(watch_text.count("github.repository == 'aerosstube/phencord'"), 3)
        self.assertGreaterEqual(watch_text.count("timeout-minutes:"), 3)

        # Every third-party action (non-`actions/*`) must be pinned to a full 40-hex commit SHA.
        uses_re = re.compile(r"uses:\s*([^\s#]+)")
        sha_re = re.compile(r"@[0-9a-f]{40}$")
        for path, text in ((WATCH_WORKFLOW, watch_text), (CI_WORKFLOW, ci_text)):
            for ref in uses_re.findall(text):
                if not ref.startswith("actions/"):
                    self.assertRegex(ref, sha_re, f"unpinned third-party action in {path.name}: {ref}")

        # No `${{ ... }}` interpolation inside `run:` blocks of discord-watch.yml.
        in_run = False
        run_indent = 0
        for lineno, line in enumerate(watch_text.splitlines(), 1):
            stripped = line.lstrip()
            indent = len(line) - len(stripped)
            if stripped.startswith("run:"):
                rest = stripped[4:].strip()
                self.assertNotIn("${{", rest, f"expression in run: line {lineno}")
                in_run = rest.startswith(("|", ">"))
                run_indent = indent
                continue
            if in_run:
                if stripped and indent <= run_indent:
                    in_run = False
                else:
                    self.assertNotIn("${{", line, f"expression in run block line {lineno}")

        # Verify phoenix-sigscan-check in ci.yml has timeout-minutes and plugin table step
        self.assertIn("PHENCORD_SCAN_REPORTS_DIR: phoenix-reports", ci_text)
        self.assertIn("plugins::table::tests::generate_plugin_table_from_env", ci_text)


if __name__ == "__main__":
    unittest.main()
