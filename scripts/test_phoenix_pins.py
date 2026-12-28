#!/usr/bin/env python3
"""Unit tests for scripts/phoenix_pins.py and .github/phoenix-pins.json."""

from __future__ import annotations

import copy
import hashlib
import io
import json
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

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

    def test_a_bad_moment_of_the_server_switches_no_system_off(self) -> None:
        pins = json.loads(PINS_PATH.read_text(encoding="utf-8"))

        def down(_platform: str, _arch: str, _channel: str) -> dict[str, object]:
            raise pp.ManifestUnavailableError(500, "could not build manifest")

        for channel in ("stable", "ptb"):
            with self.assertRaisesRegex(RuntimeError, "osx-arm64: no .* build at the moment"):
                pp.update_pins_data(pins, channel=channel, fetcher=down)

        for target in pins["targets"]:
            target["enabled"] = False
        updated = pp.update_pins_data(pins, fetcher=down)
        self.assertFalse(any(target["enabled"] for target in updated["targets"]))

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


class ManifestRetryTests(unittest.TestCase):
    def ask(self, answers: list[object]) -> tuple[dict[str, object], list[int]]:
        """Asks for a manifest while the server gives `answers` one after the other."""
        pauses: list[int] = []

        def urlopen(_req: object, timeout: int) -> object:
            answer = answers.pop(0)
            if isinstance(answer, Exception):
                raise answer
            return io.BytesIO(json.dumps(answer).encode())

        with mock.patch.object(pp.urllib.request, "urlopen", urlopen), mock.patch.object(pp.time, "sleep", pauses.append):
            return pp.fetch_manifest("osx", "arm64"), pauses

    @staticmethod
    def error(code: int) -> urllib.error.HTTPError:
        return urllib.error.HTTPError("https://updates.discord.com", code, "no", None, io.BytesIO(b"could not build manifest"))  # type: ignore[arg-type]

    GOOD = {
        "full": {
            "host_version": [2, 0, 102170],
            "package_sha256": "a" * 64,
            "package_size": 42,
            "url": "https://dl.discordapp.net/distro/phoenix/stable/osx/arm64/2.0.102170/full.distro",
        }
    }

    def test_a_server_with_a_bad_moment_is_asked_again(self) -> None:
        build, pauses = self.ask([self.error(500), OSError("timed out"), self.GOOD])
        self.assertEqual(build["version"], "2.0.102170")
        self.assertEqual(pauses, list(pp.RETRY_PAUSES))

    def test_a_build_that_does_not_exist_is_told_apart(self) -> None:
        for answers in ([self.error(404)], [self.error(500)] * 3):
            with self.assertRaises(pp.ManifestUnavailableError):
                self.ask(answers)
            self.assertEqual(answers, [])
        with self.assertRaises(RuntimeError) as told:
            self.ask([OSError("no route")] * 3)
        self.assertNotIsInstance(told.exception, pp.ManifestUnavailableError)


# Stands in for the phencord CLI. A download writes the program, a check writes a report.
FAKE_CLI = """#!/bin/sh
echo "$1" >> "$(dirname "$0")/calls.txt"
if [ "$1" = download-phoenix ]; then
  while [ "$1" != --out ]; do shift; done
  mkdir -p "$2/bin" && printf 'the program' > "$2/bin/discord-phoenix"
else
  printf '{"schema_version": 1}'
fi
"""


class ScanPinsTests(unittest.TestCase):
    def test_a_build_is_downloaded_once_and_checked_every_time(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cli = root / "phencord"
            cli.write_text(FAKE_CLI, encoding="utf-8")
            cli.chmod(0o755)
            target = {
                "id": "linux-x64",
                "platform": "linux",
                "arch": "x64",
                "binary_relpath": "bin/discord-phoenix",
                "binary_sha256": hashlib.sha256(b"the program").hexdigest(),
                **_sample_manifest("linux", "x64"),
            }
            for _ in range(2):
                binary = pp.pinned_binary(cli, target, root / "bin")
                self.assertEqual(binary.read_bytes(), b"the program")
            pp.scan_binary(cli, binary, root / "reports" / "linux-x64.json")
            self.assertEqual((root / "calls.txt").read_text().split(), ["download-phoenix", "check"])
            self.assertEqual(json.loads((root / "reports" / "linux-x64.json").read_text()), {"schema_version": 1})

            binary.write_bytes(b"something else")
            with self.assertRaisesRegex(RuntimeError, "SHA-256 mismatch"):
                pp.pinned_binary(cli, target, root / "bin")
            binary.unlink()
            binary.symlink_to(cli)
            with self.assertRaisesRegex(RuntimeError, "symlink"):
                pp.pinned_binary(cli, target, root / "bin")


if __name__ == "__main__":
    unittest.main()
