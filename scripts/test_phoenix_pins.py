#!/usr/bin/env python3
"""Unit tests for scripts/phoenix_pins.py and .github/phoenix-pins.json."""

from __future__ import annotations

import copy
import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
if str(REPO_ROOT / "scripts") not in sys.path:
    sys.path.insert(0, str(REPO_ROOT / "scripts"))

import phoenix_pins as pp

PINS_PATH = REPO_ROOT / ".github" / "phoenix-pins.json"


def _sample_manifest(platform: str, arch: str, version: str = "2.0.102170") -> dict[str, object]:
    return {
        "version": version,
        "url": f"https://stable.dl2.discordapp.net/distro/phoenix/stable/{platform}/{arch}/{version}/full.distro",
        "sha256": hashlib.sha256(f"{platform}-{arch}-{version}".encode()).hexdigest(),
        "size": 123456789,
    }


class PhoenixPinsTests(unittest.TestCase):
    def test_repo_pins_are_valid_stable_with_per_target_versions(self) -> None:
        data = json.loads(PINS_PATH.read_text(encoding="utf-8"))
        self.assertNotIn("version", data, "version must be per target, not top-level")
        self.assertEqual(data.get("channel"), "stable")
        enabled, skipped, cache_key = pp.validate_pins(data)
        self.assertEqual(len(cache_key), 16)
        by_id = {row[0]: row for row in enabled}
        self.assertEqual(sorted(by_id), ["linux-x64", "osx-arm64", "osx-x64", "win-arm64", "win-x64"])
        for tid in ("osx-arm64", "osx-x64", "win-x64", "win-arm64"):
            self.assertEqual(by_id[tid][1], "2.0.102170")
        self.assertEqual(by_id["linux-x64"][1], "2.0.102204")
        self.assertEqual(len(skipped), 1)
        self.assertIn("linux-arm64", skipped[0])
        self.assertIn("Stable", skipped[0])

    def test_is_distro_url_and_default_relpath(self) -> None:
        self.assertTrue(pp.is_distro_url("https://stable.dl2.discordapp.net/distro/phoenix/stable/osx/arm64/2.0.102170/full.distro"))
        self.assertTrue(pp.is_distro_url("https://dl.discordapp.net/distro/phoenix/stable/win/x64/2.0.102170/full.distro"))
        self.assertTrue(pp.is_distro_url("https://dl-canary.discordapp.net/a/full.distro"))
        for bad in (
            "http://dl.discordapp.net/a/full.distro",
            "https://evil.example/full.distro",
            "https://dl.discordapp.net/a/full.distro?x=1",
            "https://dl.discordapp.net/a/full.distro#frag",
            "https://user@dl.discordapp.net/a/full.distro",
            "https://dl.discordapp.net:443/a/full.distro",
            "https://dl.discordapp.net/a/other.tar",
        ):
            self.assertFalse(pp.is_distro_url(bad), f"must reject {bad!r}")

        self.assertEqual(pp.default_binary_relpath("osx", "stable"), "Discord.app/Contents/MacOS/Discord")
        self.assertEqual(pp.default_binary_relpath("win", "stable"), "Discord.exe")
        self.assertEqual(pp.default_binary_relpath("linux", "stable"), "bin/discord-phoenix")

    def test_parse_manifest_payload_validates_fields(self) -> None:
        raw = {
            "full": {
                "host_version": [2, 0, 102204],
                "package_sha256": "A" * 64,
                "package_size": 42,
                "url": "https://stable.dl2.discordapp.net/distro/phoenix/stable/linux/x64/2.0.102204/full.distro",
            }
        }
        parsed = pp.parse_manifest_payload(raw, "linux-x64")
        self.assertEqual(parsed["version"], "2.0.102204")
        self.assertEqual(parsed["sha256"], "a" * 64)
        self.assertEqual(parsed["size"], 42)

        bad_ver = copy.deepcopy(raw)
        bad_ver["full"]["host_version"] = [2, 0]
        with self.assertRaises(ValueError):
            pp.parse_manifest_payload(bad_ver, "linux-x64")

        bad_url = copy.deepcopy(raw)
        bad_url["full"]["url"] = "https://attacker.example/full.distro"
        with self.assertRaises(ValueError):
            pp.parse_manifest_payload(bad_url, "linux-x64")

    def test_update_pins_preserves_expect_handles_500_and_reuses_same_sum_across_cdn_hosts(self) -> None:
        base = json.loads(PINS_PATH.read_text(encoding="utf-8"))
        base["version"] = "2.0.0"  # Stale top-level version must be dropped.

        def fake_fetch(platform: str, arch: str, channel: str) -> dict[str, object]:
            if (platform, arch) == ("linux", "arm64"):
                raise pp.ManifestUnavailableError(500, "could not build manifest")
            ver = "2.0.102999" if platform == "linux" else "2.0.102888"
            return _sample_manifest(platform, arch, ver)

        with tempfile.TemporaryDirectory() as tmp:
            bins: dict[str, Path] = {}
            for tid in ("osx-arm64", "osx-x64", "win-x64", "win-arm64", "linux-x64"):
                p = Path(tmp) / f"{tid}.bin"
                p.write_bytes(tid.encode())
                bins[tid] = p

            updated = pp.update_pins_data(base, channel="stable", binaries=bins, fetcher=fake_fetch)
            self.assertNotIn("version", updated)
            by_id = {t["id"]: t for t in updated["targets"]}
            self.assertEqual(by_id["osx-arm64"]["version"], "2.0.102888")
            self.assertEqual(by_id["linux-x64"]["version"], "2.0.102999")
            self.assertEqual(by_id["win-x64"]["expect"], [t for t in base["targets"] if t["id"] == "win-x64"][0]["expect"])
            self.assertFalse(by_id["linux-arm64"]["enabled"])
            self.assertIn("HTTP 500", by_id["linux-arm64"]["disabled_reason"])

            # Re-running when Discord rotates CDN hostnames (`dl.discordapp.net` vs `stable.dl2.discordapp.net`)
            # with identical version/sha256/size reuses existing binary_sha256 without needing --binary or --phencord.
            def flipped_cdn_fetch(platform: str, arch: str, channel: str) -> dict[str, object]:
                m = fake_fetch(platform, arch, channel)
                m["url"] = str(m["url"]).replace("stable.dl2.discordapp.net", "dl.discordapp.net")
                return m

            reused = pp.update_pins_data(updated, channel="stable", fetcher=flipped_cdn_fetch)
            reused_by_id = {t["id"]: t for t in reused["targets"]}
            self.assertEqual(reused_by_id["win-x64"]["binary_sha256"], by_id["win-x64"]["binary_sha256"])

    def test_validate_pins_rejects_malformed_entries_and_unsafe_paths(self) -> None:
        base = json.loads(PINS_PATH.read_text(encoding="utf-8"))
        for mut in (
            lambda d: d["targets"][0].update(version="not-a-ver"),
            lambda d: d["targets"][0].update(binary_relpath="../escape"),
            lambda d: d["targets"][0].update(binary_relpath="/abs/path"),
            lambda d: d["targets"][0].update(sha256="short"),
            lambda d: d["targets"][0].update(binary_sha256="zzzz"),
            lambda d: d["targets"][0].update(url="https://evil.example/full.distro"),
            lambda d: d["targets"][0].update(size=True),
            lambda d: d["targets"][0].update(id="wrong-id"),
        ):
            bad = copy.deepcopy(base)
            mut(bad)
            with self.assertRaises(ValueError):
                pp.validate_pins(bad)


if __name__ == "__main__":
    unittest.main()
