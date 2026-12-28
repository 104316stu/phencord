#!/usr/bin/env python3
"""Fetch, update, and validate `.github/phoenix-pins.json` from Discord Phoenix manifests."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path, PurePosixPath
from typing import Any, Callable

MANIFEST_URL = "https://updates.discord.com/distributions/phoenix/manifests/latest"
DEFAULT_USER_AGENT = "curl/8.7.1"
VALID_PLATFORMS = ("osx", "win", "linux")
VALID_ARCHES = ("arm64", "x64")
VALID_CHANNELS = ("development", "canary", "ptb", "stable")
HEX64 = re.compile(r"^[0-9a-f]{64}$")
LABEL = re.compile(r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$")
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")
# Discord answers 500 for a build it does not have, and now and then for others.
RETRY_PAUSES = (2, 5)


class ManifestUnavailableError(RuntimeError):
    """Raised when Discord has no Phoenix manifest for a platform/arch/channel."""

    def __init__(self, status: int, detail: str) -> None:
        super().__init__(f"HTTP {status}: {detail}")
        self.status = status
        self.detail = detail


def is_distro_url(url: str) -> bool:
    """Validate that `url` is a clean HTTPS Discord Phoenix `full.distro` URL."""
    if not url or any(not (0x21 <= ord(c) <= 0x7E) for c in url):
        return False
    if not url.startswith("https://") or "?" in url or "#" in url or not url.endswith("/full.distro"):
        return False
    rest = url[len("https://") :]
    idx = rest.find("/")
    if idx <= 0:
        return False
    authority = rest[:idx]
    if "@" in authority or ":" in authority:
        return False
    host = authority.lower()
    if len(host) > 253 or not all(LABEL.match(part) for part in host.split(".")):
        return False
    if host == "dl.discordapp.net":
        return True
    if host.endswith(".discordapp.net"):
        sub = host[: -len(".discordapp.net")]
        if sub.startswith("dl-") and LABEL.match(sub[3:]):
            return True
        if sub.endswith(".dl2") and LABEL.match(sub[:-4]):
            return True
    return False


def default_binary_relpath(platform: str, channel: str) -> str:
    """Return the relative path of the Discord Phoenix binary inside extracted `files/`."""
    if platform == "linux":
        return "bin/discord-phoenix"
    if platform == "osx":
        app = {
            "stable": "Discord",
            "development": "Discord Development",
            "canary": "Discord Canary",
            "ptb": "Discord PTB",
        }.get(channel)
        if app is not None:
            return f"{app}.app/Contents/MacOS/{app}"
    if platform == "win":
        exe = {
            "stable": "Discord.exe",
            "development": "DiscordDevelopment.exe",
            "canary": "DiscordCanary.exe",
            "ptb": "DiscordPTB.exe",
        }.get(channel)
        if exe is not None:
            return exe
    raise ValueError(f"unsupported platform/channel combination: {platform!r}/{channel!r}")


def validate_relpath(raw_rel: Any, tid: str) -> PurePosixPath:
    if not isinstance(raw_rel, str) or "\\" in raw_rel or "\x00" in raw_rel:
        raise ValueError(f"phoenix-pins.json: unsafe binary_relpath for {tid}: {raw_rel!r}")
    rel = PurePosixPath(raw_rel)
    if rel.is_absolute() or ".." in rel.parts or not rel.parts or any(p in ("", ".") for p in rel.parts):
        raise ValueError(f"phoenix-pins.json: unsafe binary_relpath for {tid}: {raw_rel!r}")
    return rel


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_no_symlinks(root: Path, rel: PurePosixPath) -> Path:
    cur = root
    for part in rel.parts:
        cur = cur / part
        if cur.is_symlink():
            raise RuntimeError(f"refusing symlink component in binary_relpath: {cur}")
    resolved_root = root.resolve()
    resolved_cur = cur.resolve()
    if not cur.is_file() or not resolved_cur.is_relative_to(resolved_root):
        raise RuntimeError(f"binary_relpath missing or escaped extract dir: {rel}")
    return cur


def parse_manifest_payload(payload: dict[str, Any], tid: str) -> dict[str, Any]:
    """Extract and validate `{version, url, sha256, size}` from a Discord manifest JSON object."""
    if not isinstance(payload, dict):
        raise ValueError(f"{tid}: manifest root must be a JSON object")
    full = payload.get("full")
    if not isinstance(full, dict):
        raise ValueError(f"{tid}: manifest missing 'full' object")
    raw_ver = full.get("host_version")
    if (
        not isinstance(raw_ver, list)
        or len(raw_ver) != 3
        or not all(isinstance(x, int) and not isinstance(x, bool) and x >= 0 for x in raw_ver)
    ):
        raise ValueError(f"{tid}: invalid host_version: {raw_ver!r}")
    version = ".".join(str(x) for x in raw_ver)
    url = str(full.get("url", "")).strip()
    if not is_distro_url(url):
        raise ValueError(f"{tid}: invalid Discord distro url: {url!r}")
    sha = str(full.get("package_sha256", "")).strip().lower()
    if not HEX64.match(sha):
        raise ValueError(f"{tid}: malformed package_sha256: {sha!r}")
    size = full.get("package_size")
    if not isinstance(size, int) or isinstance(size, bool) or size <= 0:
        raise ValueError(f"{tid}: invalid package_size: {size!r}")
    return {"version": version, "url": url, "sha256": sha, "size": size}


def fetch_manifest(
    platform: str,
    arch: str,
    channel: str = "stable",
    *,
    user_agent: str = DEFAULT_USER_AGENT,
    timeout: int = 30,
) -> dict[str, Any]:
    """Query Discord's official Phoenix manifest endpoint for one target."""
    if platform not in VALID_PLATFORMS:
        raise ValueError(f"invalid platform: {platform!r}")
    if arch not in VALID_ARCHES:
        raise ValueError(f"invalid arch: {arch!r}")
    if channel not in VALID_CHANNELS:
        raise ValueError(f"invalid channel: {channel!r}")
    query = urllib.parse.urlencode({"platform": platform, "arch": arch, "channel": channel})
    req = urllib.request.Request(f"{MANIFEST_URL}?{query}", headers={"User-Agent": user_agent})
    tid = f"{platform}-{arch}"
    for pause in (*RETRY_PAUSES, None):
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                raw = resp.read(2 * 1024 * 1024).decode("utf-8")
            break
        except urllib.error.HTTPError as exc:
            body = exc.read(512).decode("utf-8", errors="replace").strip()
            if pause is None or exc.code < 500:
                if exc.code in (404, 500):
                    raise ManifestUnavailableError(exc.code, body or exc.reason) from exc
                raise RuntimeError(f"{tid}: manifest HTTP {exc.code}: {body or exc.reason}") from exc
        except OSError as exc:
            if pause is None:
                raise RuntimeError(f"{tid}: manifest not reachable: {exc}") from exc
        time.sleep(pause)
    return parse_manifest_payload(json.loads(raw), tid)


def validate_pins(data: dict[str, Any]) -> tuple[list[tuple[Any, ...]], list[str], str]:
    """Validate `.github/phoenix-pins.json` and return `(enabled_rows, skipped_lines, cache_key)`."""
    if not isinstance(data, dict):
        raise ValueError("phoenix-pins.json: root must be a JSON object")
    if data.get("schema") != 1:
        raise ValueError(f"phoenix-pins.json: unsupported schema {data.get('schema')!r}")
    targets = data.get("targets")
    if not isinstance(targets, list) or not targets:
        raise ValueError("phoenix-pins.json: targets must be a non-empty list")

    seen: set[str] = set()
    enabled: list[tuple[Any, ...]] = []
    skipped: list[str] = []
    for entry in targets:
        if not isinstance(entry, dict):
            raise ValueError("phoenix-pins.json: each target must be a JSON object")
        tid = entry.get("id")
        if not isinstance(tid, str) or not tid:
            raise ValueError(f"phoenix-pins.json: missing target id: {tid!r}")
        if tid in seen:
            raise ValueError(f"phoenix-pins.json: duplicate target id {tid!r}")
        seen.add(tid)
        platform = entry.get("platform")
        arch = entry.get("arch")
        channel = entry.get("channel")
        if platform not in VALID_PLATFORMS:
            raise ValueError(f"phoenix-pins.json: invalid platform for {tid}: {platform!r}")
        if arch not in VALID_ARCHES:
            raise ValueError(f"phoenix-pins.json: invalid arch for {tid}: {arch!r}")
        expected_tid = f"{platform}-{arch}"
        if tid != expected_tid:
            raise ValueError(f"phoenix-pins.json: target id {tid!r} must equal {expected_tid!r}")
        if channel not in VALID_CHANNELS:
            raise ValueError(f"phoenix-pins.json: invalid channel for {tid}: {channel!r}")
        raw_rel = entry.get("binary_relpath", "")
        validate_relpath(raw_rel, tid)
        is_enabled = entry.get("enabled", False)
        if not isinstance(is_enabled, bool):
            raise ValueError(f"phoenix-pins.json: enabled must be boolean for {tid}")
        raw_size = entry.get("size", 0)
        if not isinstance(raw_size, int) or isinstance(raw_size, bool) or raw_size < 0:
            raise ValueError(f"phoenix-pins.json: size must be a non-negative integer for {tid}: {raw_size!r}")
        version = str(entry.get("version", "")).strip()
        sha = str(entry.get("sha256", "")).strip().lower()
        url = str(entry.get("url", "")).strip()
        bin_sha = str(entry.get("binary_sha256", "")).strip().lower()

        if not is_enabled:
            reason = str(entry.get("disabled_reason") or entry.get("todo") or "disabled in .github/phoenix-pins.json")
            skipped.append(f"SKIP {tid}: {reason}")
            continue
        if not VERSION_RE.match(version):
            raise ValueError(f"phoenix-pins.json: enabled target {tid} has invalid version {version!r}")
        if not sha or not url or raw_size <= 0 or not bin_sha:
            raise ValueError(
                f"phoenix-pins.json: enabled target {tid} must populate url, sha256, size > 0, and binary_sha256"
            )
        if not HEX64.match(sha):
            raise ValueError(f"phoenix-pins.json: malformed sha256 for {tid}")
        if not HEX64.match(bin_sha):
            raise ValueError(f"phoenix-pins.json: malformed binary_sha256 for {tid}")
        if not is_distro_url(url):
            raise ValueError(f"phoenix-pins.json: invalid Discord distro url for {tid}: {url!r}")
        enabled.append((tid, version, url, sha, raw_size, raw_rel, bin_sha))

    enabled.sort()
    cache_key = hashlib.sha256(json.dumps(enabled, separators=(",", ":")).encode("utf-8")).hexdigest()[:16]
    return enabled, skipped, cache_key


def fetch_build(
    phencord_bin: Path,
    platform: str,
    arch: str,
    build: dict[str, Any],
    rel: PurePosixPath,
    dest: Path,
) -> None:
    """Download one Discord build and keep nothing but its program, as `dest`.

    The CLI checks the archive against `size` and `sha256` before it unpacks it."""
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=f"phencord-{platform}-{arch}-") as tmp:
        out_dir = Path(tmp) / "extract"
        subprocess.run(
            [
                str(phencord_bin),
                "download-phoenix",
                "--platform",
                platform,
                "--arch",
                arch,
                "--url",
                str(build["url"]),
                "--sha256",
                str(build["sha256"]),
                "--size",
                str(build["size"]),
                "--out",
                str(out_dir),
            ],
            check=True,
        )
        shutil.move(str(verify_no_symlinks(out_dir, rel)), str(dest))


def pinned_binary(phencord_bin: Path, target: dict[str, Any], bin_dir: Path) -> Path:
    """The pinned program of `target`, out of `bin_dir` or from Discord."""
    tid = str(target["id"])
    rel = validate_relpath(target["binary_relpath"], tid)
    binary = bin_dir / tid / rel.name
    if binary.is_symlink():
        raise RuntimeError(f"{tid}: cached binary must not be a symlink")
    if not binary.is_file():
        fetch_build(phencord_bin, target["platform"], target["arch"], target, rel, binary)
    expected = str(target["binary_sha256"]).lower()
    actual = sha256_file(binary)
    if actual != expected:
        raise RuntimeError(f"{tid}: binary SHA-256 mismatch: expected {expected}, got {actual}")
    return binary


def scan_binary(phencord_bin: Path, binary: Path, report: Path) -> None:
    report.parent.mkdir(parents=True, exist_ok=True)
    with report.open("w", encoding="utf-8") as out:
        subprocess.run([str(phencord_bin), "check", "--app", str(binary), "--json"], stdout=out, check=True)


def download_and_hash_binary(
    phencord_bin: Path,
    platform: str,
    arch: str,
    manifest: dict[str, Any],
    relpath: PurePosixPath,
) -> str:
    with tempfile.TemporaryDirectory(prefix=f"phencord-pin-{platform}-{arch}-") as tmp:
        binary = Path(tmp) / relpath.name
        fetch_build(phencord_bin, platform, arch, manifest, relpath, binary)
        return sha256_file(binary)


def update_pins_data(
    data: dict[str, Any],
    *,
    channel: str = "stable",
    binaries: dict[str, Path] | None = None,
    phencord_bin: Path | None = None,
    fetcher: Callable[[str, str, str], dict[str, Any]] = fetch_manifest,
    hasher: Callable[[Path], str] = sha256_file,
    downloader: Callable[[Path, str, str, dict[str, Any], PurePosixPath], str] = download_and_hash_binary,
) -> dict[str, Any]:
    """Return an updated copy of `phoenix-pins.json` populated from official manifests."""
    if channel not in VALID_CHANNELS:
        raise ValueError(f"invalid channel: {channel!r}")
    binaries = binaries or {}
    updated = json.loads(json.dumps(data))
    updated.pop("version", None)
    updated["channel"] = channel

    targets = updated.get("targets")
    if not isinstance(targets, list) or not targets:
        raise ValueError("phoenix-pins.json: targets must be a non-empty list")

    for target in targets:
        tid = target["id"]
        platform = target["platform"]
        arch = target["arch"]
        rel_str = default_binary_relpath(platform, channel)
        rel = validate_relpath(rel_str, tid)
        try:
            manifest = fetcher(platform, arch, channel)
        except ManifestUnavailableError as exc:
            if target.get("enabled"):
                raise RuntimeError(
                    f"{tid}: no {channel.title()} build at the moment ({exc}). Discord also answers like this "
                    "when something is wrong on its side, so try again later. If the build is really gone, "
                    f"first set `enabled` of {tid} to false in the file."
                ) from exc
            target["enabled"] = False
            target.pop("todo", None)
            target["disabled_reason"] = (
                f"Discord has no {channel.title()} build for {tid} (manifest returned HTTP {exc.status})."
            )
            target["channel"] = channel
            target["version"] = ""
            target["binary_relpath"] = rel_str
            target["url"] = ""
            target["sha256"] = ""
            target["size"] = 0
            target["binary_sha256"] = ""
            continue

        if tid in binaries:
            bin_sha = hasher(binaries[tid])
        elif (
            str(target.get("version", "")).strip() == manifest["version"]
            and str(target.get("sha256", "")).lower() == manifest["sha256"]
            and target.get("size") == manifest["size"]
            and target.get("binary_relpath") == rel_str
            and HEX64.match(str(target.get("binary_sha256", "")).lower())
        ):
            bin_sha = str(target["binary_sha256"]).lower()
        elif phencord_bin is not None:
            bin_sha = downloader(phencord_bin, platform, arch, manifest, rel)
        else:
            raise ValueError(
                f"{tid}: pass --binary {tid}=<path> or --phencord <bin> to compute binary_sha256 for {manifest['version']}"
            )

        target["enabled"] = True
        target.pop("todo", None)
        target.pop("disabled_reason", None)
        target["channel"] = channel
        target["version"] = manifest["version"]
        target["binary_relpath"] = rel_str
        target["url"] = manifest["url"]
        target["sha256"] = manifest["sha256"]
        target["size"] = manifest["size"]
        target["binary_sha256"] = bin_sha.lower()

    validate_pins(updated)
    return updated


def atomic_write_json(path: Path, data: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(data, indent=2) + "\n"
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(text)
        os.replace(tmp_name, path)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise


def parse_binary_args(items: list[str]) -> dict[str, Path]:
    out: dict[str, Path] = {}
    for item in items:
        if "=" not in item:
            raise ValueError(f"expected TARGET=PATH for --binary, got {item!r}")
        tid, raw_path = item.split("=", 1)
        tid = tid.strip()
        path = Path(raw_path)
        if not path.is_file():
            raise ValueError(f"--binary for {tid}: file not found: {path}")
        out[tid] = path
    return out


def cmd_validate(args: argparse.Namespace) -> int:
    data = json.loads(args.pins.read_text(encoding="utf-8"))
    enabled, skipped, cache_key = validate_pins(data)
    if args.github_output is not None:
        with args.github_output.open("a", encoding="utf-8") as out:
            out.write(f"has_enabled={'true' if enabled else 'false'}\n")
            out.write(f"cache_key={cache_key}\n")
    lines = ["### Phoenix Sigscan Check"]
    lines.extend(f"- {line}" for line in skipped)
    if not enabled:
        lines.append("- No enabled pins with populated SHA-256 yet; skipping download and scan.")
    else:
        pinned_desc = ", ".join(f"{row[0]} ({row[1]})" for row in enabled)
        lines.append(f"- Enabled pins to verify: {pinned_desc}")
    text = "\n".join(lines) + "\n"
    print(text, end="")
    if args.summary is not None:
        with args.summary.open("a", encoding="utf-8") as fh:
            fh.write(text)
    return 0


def cmd_update(args: argparse.Namespace) -> int:
    data = json.loads(args.pins.read_text(encoding="utf-8"))
    binaries = parse_binary_args(args.binary or [])
    phencord_bin = args.phencord
    if phencord_bin is not None and not phencord_bin.is_file():
        raise ValueError(f"--phencord binary not found: {phencord_bin}")
    updated = update_pins_data(
        data,
        channel=args.channel,
        binaries=binaries,
        phencord_bin=phencord_bin,
    )
    if args.dry_run:
        print(json.dumps(updated, indent=2))
        return 0
    atomic_write_json(args.pins, updated)
    enabled, skipped, cache_key = validate_pins(updated)
    print(f"Updated {args.pins} ({len(enabled)} enabled, {len(skipped)} disabled, cache_key={cache_key})")
    for row in enabled:
        print(f"  {row[0]}: {row[1]} sha256={row[3][:12]} binary_sha256={row[6][:12]}")
    for line in skipped:
        print(f"  {line}")
    return 0


def cmd_scan(args: argparse.Namespace) -> int:
    """Scan every pinned build and hold the reports against what the pins expect."""
    data = json.loads(args.pins.read_text(encoding="utf-8"))
    validate_pins(data)
    checker = Path(__file__).resolve().parent / "check-phoenix-report.py"
    failed = False
    for target in data["targets"]:
        if not target.get("enabled", False):
            continue
        tid = target["id"]
        report = args.reports / f"{tid}.json"
        try:
            scan_binary(args.phencord, pinned_binary(args.phencord, target, args.bin_dir), report)
            res = subprocess.run(
                [sys.executable, "-B", str(checker), "--pins", str(args.pins), "--target", tid, "--report", str(report)],
                capture_output=True,
                text=True,
                check=False,
            )
            line = (res.stdout + res.stderr).strip()
            failed |= res.returncode != 0
        except (subprocess.CalledProcessError, RuntimeError, OSError, ValueError) as exc:
            line = f"FAIL {tid}: {exc}"
            failed = True
        print(line, flush=True)
        if args.summary is not None:
            with args.summary.open("a", encoding="utf-8") as out:
                out.write(f"- {line}\n")
    return 1 if failed else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Update, validate and scan .github/phoenix-pins.json.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_val = sub.add_parser("validate", help="Validate phoenix-pins.json and emit GitHub outputs.")
    p_val.add_argument("--pins", type=Path, default=Path(".github/phoenix-pins.json"))
    p_val.add_argument("--github-output", type=Path, default=None)
    p_val.add_argument("--summary", type=Path, default=None)

    p_upd = sub.add_parser("update", help="Refresh phoenix-pins.json from official Discord manifests.")
    p_upd.add_argument("--pins", type=Path, default=Path(".github/phoenix-pins.json"))
    p_upd.add_argument("--channel", default="stable", choices=VALID_CHANNELS)
    p_upd.add_argument("--binary", action="append", default=[], help="Local binary TARGET=PATH to hash without downloading")
    p_upd.add_argument("--phencord", type=Path, default=None, help="Path to phencord CLI for downloading missing binaries")
    p_upd.add_argument("--dry-run", action="store_true", help="Print updated JSON to stdout without writing")

    p_scan = sub.add_parser("scan", help="Scan every pinned build and check the reports.")
    p_scan.add_argument("--pins", type=Path, default=Path(".github/phoenix-pins.json"))
    p_scan.add_argument("--phencord", type=Path, required=True, help="Path to the phencord CLI")
    p_scan.add_argument("--bin-dir", type=Path, required=True, help="Folder that keeps the programs of Discord")
    p_scan.add_argument("--reports", type=Path, required=True, help="Folder for the reports, <target>.json")
    p_scan.add_argument("--summary", type=Path, default=None)

    args = parser.parse_args(argv)
    try:
        if args.command == "validate":
            return cmd_validate(args)
        if args.command == "scan":
            return cmd_scan(args)
        return cmd_update(args)
    except (OSError, ValueError, RuntimeError, json.JSONDecodeError, subprocess.CalledProcessError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
