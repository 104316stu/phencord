#!/usr/bin/env python3
"""Text of a GitHub release: files first, then what changed, sorted by the kind of commit.

Prints Markdown to stdout. The commits between the two tags come from git, the files
from the folder that is published.
"""

import argparse
import re
import subprocess
import sys
import tomllib
from pathlib import Path

REPO = "aerosstube/phencord"
INSTALLERS = (
    ("Windows, 64-bit", "PhencordInstaller-windows-x86_64.exe"),
    ("macOS, Apple Silicon and Intel", "PhencordInstaller-macos-universal.dmg"),
    ("Linux, 64-bit", "PhencordInstaller-linux-x86_64"),
    ("Windows on ARM", "PhencordInstaller-windows-aarch64.exe"),
    ("Linux on ARM", "PhencordInstaller-linux-aarch64"),
)
SECTIONS = (("feat", "New"), ("perf", "Faster"), ("fix", "Fixed"))
SUBJECT = re.compile(r"^(?P<kind>[a-z]+)(?:\((?P<scope>[^)]+)\))?!?: (?P<text>.+)$")
CODE_OR_NAME = re.compile(r"`[^`]*`|(?<![\w@])@\w[\w./-]*")


def mention_nobody(text):
    """Puts every @name into code marks. GitHub would tell a stranger with this name
    about the release and list them as a contributor."""
    return CODE_OR_NAME.sub(lambda found: found[0] if found[0][0] == "`" else f"`{found[0]}`", text)


def parse_commits(log):
    """Lines `<short hash> <subject>` as (kind, line of the list), unknown subjects have no kind."""
    commits = []
    for line in log.splitlines():
        if not line.strip():
            continue
        sha, subject = line.split(" ", 1)
        subject = mention_nobody(subject)
        match = SUBJECT.match(subject)
        if not match:
            commits.append((None, f"- {subject} (`{sha}`)"))
            continue
        scope = f"**{match['scope']}** " if match["scope"] else ""
        commits.append((match["kind"], f"- {scope}{match['text']} (`{sha}`)"))
    return commits


def folded(title, lines):
    return ["<details>", f"<summary>{title}</summary>", "", *lines, "", "</details>", ""]


def download_table(rows, base):
    table = ["| Your computer | File |", "|---|---|"]
    return table + [f"| {who} | [{name}]({base}/{name}) |" for who, name in rows]


def release_notes(tag, channel, previous, commits, files, phoenix, commit, built=None):
    base = f"https://github.com/{REPO}/releases/download/{tag}"
    installers = [row for row in INSTALLERS if row[1] in files]
    others = sorted(set(files) - {name for _, name in INSTALLERS})

    out = []
    if channel == "nightly":
        out += [f"A test build of `main`. Most people want [the latest release](https://github.com/{REPO}/releases/latest).", ""]
    else:
        # Search engines show the page of releases, so it has to say what this is.
        out += [
            "Phencord is an open-source client mod for Discord Phoenix on Windows, macOS and Linux. "
            "It brings Vencord-style plugins, themes and custom wallpapers, "
            f"but [not everything works on every system](https://github.com/{REPO}#what-works-where).",
            "",
        ]
    out += ["## Download", "", *download_table(installers, base), ""]
    out += [
        "The installers are not signed, so Windows and macOS warn about them. "
        f"[What you will see and what to click](https://github.com/{REPO}#the-warnings).",
        "",
        "In the Terminal of a Mac this command installs the same files without the warning.",
        "",
        "```sh",
        f"curl -fsSL https://raw.githubusercontent.com/{REPO}/main/scripts/install.sh"
        f" | PHENCORD_CHANNEL={channel} sh",
        "```",
        "",
    ]

    named = {kind for kind, _ in SECTIONS}
    for kind, title in SECTIONS:
        lines = [line for k, line in commits if k == kind]
        if lines:
            out += [f"## {title}", "", *lines, ""]
    rest = [line for k, line in commits if k not in named]
    if rest:
        out += folded(f"Other changes ({len(rest)})", rest)
    if not commits:
        out += ["No changes in the code since the last release.", ""]
    if previous:
        out += [f"[All changes since {previous}](https://github.com/{REPO}/compare/{previous}...{tag})", ""]

    if others:
        out += folded("Archives, plugins and checksums", [f"- [{name}]({base}/{name})" for name in others])
    # Every installed Phencord reads these two lines, so both keep their first words.
    if phoenix:
        out.append(f"- Discord Phoenix: `{phoenix}`")
    built = f", built {built} UTC" if built else ""
    out.append(f"- Commit: `{commit[:7]}`, channel `{channel}`{built}")
    return "\n".join(out) + "\n"


def git_log(previous, count):
    span = [f"{previous}..HEAD"] if previous else ["-n", str(count), "HEAD"]
    command = ["git", "log", "--no-merges", "--pretty=format:%h %s", *span]
    return subprocess.run(command, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--tag", required=True)
    args.add_argument("--channel", required=True, choices=("beta", "nightly"))
    args.add_argument("--previous", default="", help="tag of the release before, empty for the first one")
    args.add_argument("--files", required=True, type=Path, help="folder with the files of the release")
    args.add_argument("--commit", required=True)
    args.add_argument("--built", help="date of a nightly build")
    args = args.parse_args()

    cargo = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))
    phoenix = cargo["workspace"].get("metadata", {}).get("phencord", {}).get("phoenix_version")
    sys.stdout.write(
        release_notes(
            args.tag,
            args.channel,
            args.previous,
            parse_commits(git_log(args.previous, 25)),
            [path.name for path in args.files.iterdir()],
            phoenix,
            args.commit,
            args.built,
        )
    )


if __name__ == "__main__":
    main()
