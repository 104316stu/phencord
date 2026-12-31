#!/usr/bin/env python3
"""Keeps the labels of open pull requests right: what they are, what they touch and whose turn it is.

The workflow `labels.yml` runs this from `main` with the right to write labels, for pull requests from forks too.
So it only asks GitHub about them and never fetches or runs anything of theirs.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import time
from typing import Any, Callable, Iterable, NamedTuple
from urllib.parse import quote

Runner = Callable[[list[str]], str]
Sleep = Callable[[float], None]


class Label(NamedTuple):
    name: str
    color: str
    description: str


# From the title, `feat: ...` and so on. The first three come with every repository on GitHub.
KINDS = {
    "feat": Label("enhancement", "a2eeef", "New feature or request"),
    "fix": Label("bug", "d73a4a", "Something isn't working"),
    "docs": Label("documentation", "0075ca", "Improvements or additions to documentation"),
    "perf": Label("performance", "1d76db", "Faster, or needs less memory"),
}
MAINTENANCE = Label("maintenance", "bfdadc", "Nothing changes for people who use Phencord")
OTHER_KINDS = ("style", "refactor", "test", "build", "ci", "chore", "revert")

# From the files. The first area that fits a file is the one it counts for.
AREAS = (
    (Label("plugins", "bfd4f2", "Built-in plugins"), ("plugins/",)),
    (
        Label("core", "bfd4f2", "Runs inside Discord, so a mistake here can take Discord down"),
        (
            "crates/phencord-common/",
            "crates/phencord-hook/",
            "crates/phencord-host/",
            "crates/phencord-loader/",
            "crates/phencord-sigscan/",
            "crates/phencord-wasm-host/",
        ),
    ),
    (
        Label("sdk", "bfd4f2", "What plugins are written with, also those of other people"),
        ("wit/", "crates/phencord-sdk", "crates/phencord-wasm-build/"),
    ),
    (
        Label("themes", "bfd4f2", "Themes, wallpapers and snow"),
        ("themes/", "crates/phencord-themes/", "crates/phencord-backdrop/"),
    ),
    (
        Label("installer", "bfd4f2", "Installs, starts and updates Phencord and Discord"),
        (
            "crates/phencord-installer/",
            "crates/phencord-launcher/",
            "crates/phencord-setup/",
            "crates/phencord-processes/",
            "crates/phencord-updater/",
            "scripts/create-dmg.sh",
            "scripts/dmg-background.html",
            "scripts/install.",
            "scripts/package-",
        ),
    ),
    (
        Label("website", "bfd4f2", "phencord.com"),
        (
            ".github/workflows/pages.yml",
            "crates/phencord-site-bird/",
            "docs/site/",
            "scripts/build_site.py",
            "scripts/site_",
        ),
    ),
    (Label("ci", "bfd4f2", "Checks, builds and scripts"), (".githooks/", ".github/", "scripts/")),
)

READY = Label("ready", "0e8a16", "Our turn: nothing is missing from the author")
NEEDS_WORK = Label("needs work", "fbca04", "The author's turn: open comments, failed checks or gaps in the text")
NEEDS_REBASE = Label("needs rebase", "d93f0b", "The author's turn: it conflicts with main")
STATES = (READY, NEEDS_WORK, NEEDS_REBASE)
COMMUNITY = Label("community", "006b75", "Sent by somebody from outside the project")

# Put on by hand, and then nothing is ready.
ON_HOLD = Label("on hold", "b60205", "Not to be merged yet, a comment says why")

SET_HERE = (*KINDS.values(), MAINTENANCE, *(label for label, _ in AREAS), *STATES, COMMUNITY)

# The same titles pass scripts/check-git-conventions.sh.
TITLE = re.compile(r"([a-z]+)(?:\([a-z0-9][a-z0-9._/-]*\))?!?: \S")
PARTS = ("problem", "change", "verification")
TEAM = ("OWNER", "MEMBER", "COLLABORATOR")
# The job of labels.yml, which is still running when it looks at the checks.
OWN_CHECK = "labels"
# A canceled check is left out, it says that GitHub had no machine and not that the change is wrong.
FAILED = {"FAILURE", "ERROR", "TIMED_OUT", "STARTUP_FAILURE", "ACTION_REQUIRED"}
RUNNING = {"PENDING", "EXPECTED"}

PULL_QUERY = """
query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      state title body isDraft mergeable authorAssociation
      labels(first: 100) { nodes { name } }
      commits(last: 1) { nodes { commit { statusCheckRollup { contexts(last: 100) { nodes {
        ... on CheckRun { databaseId name conclusion }
        ... on StatusContext { context state }
      } } } } } }
      reviewThreads(first: 100, after: $endCursor) {
        pageInfo { hasNextPage endCursor }
        nodes { isResolved comments(first: 1) { nodes { authorAssociation } } }
      }
    }
  }
}
"""


def gh(args: list[str]) -> str:
    return subprocess.run(["gh", *args], capture_output=True, text=True, check=True, encoding="utf-8").stdout


def write(run: Runner, words: list[str], done_already: str) -> None:
    """Changes something on GitHub. When another run or somebody by hand was faster, there is nothing left to do."""
    try:
        run(["api", "-X", *words])
    except subprocess.CalledProcessError as error:
        if done_already not in f"{error.stdout}{error.stderr}":
            raise


def kind_of(title: str) -> Label | None:
    # The button of GitHub that takes a pull request back writes such a title.
    if title.startswith('Revert "'):
        return MAINTENANCE
    match = TITLE.match(title)
    if not match:
        return None
    return KINDS.get(match[1]) or (MAINTENANCE if match[1] in OTHER_KINDS else None)


def areas_of(paths: Iterable[str]) -> set[Label]:
    found = set()
    for path in paths:
        found.update([label for label, starts in AREAS if path.startswith(starts)][:1])
    return found


def empty_parts(body: str) -> list[str]:
    """The parts of the template that say nothing."""
    text = re.sub(r"<!--.*?(?:-->|\Z)", "", body, flags=re.DOTALL)
    _, *pieces = re.split(r"^## +(.+)$", text, flags=re.MULTILINE)
    filled = [title.lower() for title, words in zip(pieces[::2], pieces[1::2]) if words.strip()]
    return [part for part in PARTS if not any(title.startswith(part) for title in filled)]


def results_of(checks: Iterable[dict[str, Any]]) -> set[str]:
    """How the checks of a commit ended. One that ran again, for a new title for example, counts with its last run."""
    last = {}
    for check in sorted(checks, key=lambda check: check.get("databaseId", 0)):
        last[check.get("name") or check.get("context")] = check.get("conclusion") or check.get("state") or "PENDING"
    last.pop(OWN_CHECK, None)
    return set(last.values())


def is_open_comment(thread: dict[str, Any]) -> bool:
    """Only for what one of us began, or any stranger could take `ready` from the pull request of another."""
    ours = any(comment["authorAssociation"] in TEAM for comment in thread["comments"]["nodes"])
    return ours and not thread["isResolved"]


def is_put_off(pull: dict[str, Any]) -> bool:
    return pull["isDraft"] or ON_HOLD.name in pull["labels"]


def whose_turn(pull: dict[str, Any]) -> Label | None:
    """None while it is a draft, on hold or being checked."""
    if is_put_off(pull):
        return None
    if pull["mergeable"] == "UNKNOWN":
        return next((label for label in STATES if label.name in pull["labels"]), None)
    if pull["mergeable"] == "CONFLICTING":
        return NEEDS_REBASE
    results = results_of(pull["checks"])
    if (
        any(map(is_open_comment, pull["threads"]))
        or results & FAILED
        or kind_of(pull["title"]) is None
        or empty_parts(pull["body"])
    ):
        return NEEDS_WORK
    return None if results & RUNNING else READY


def wanted_labels(pull: dict[str, Any], paths: Iterable[str]) -> set[str]:
    wanted = {label.name for label in areas_of(paths)}
    if kind := kind_of(pull["title"]):
        wanted.add(kind.name)
    if pull["authorAssociation"] not in TEAM:
        wanted.add(COMMUNITY.name)
    if turn := whose_turn(pull):
        wanted.add(turn.name)
    return wanted


def read_pull(repo: str, number: int, run: Runner) -> dict[str, Any]:
    owner, name = repo.split("/")
    fields = ["-f", f"query={PULL_QUERY}", "-f", f"owner={owner}", "-f", f"name={name}", "-F", f"number={number}"]
    pages = json.loads(run(["api", "graphql", "--paginate", "--slurp", *fields]))
    pulls = [page["data"]["repository"]["pullRequest"] for page in pages]
    pull = pulls[0]
    commit = pull["commits"]["nodes"][0]["commit"] if pull["commits"]["nodes"] else {}
    return pull | {
        "body": pull["body"] or "",
        "labels": {label["name"] for label in pull["labels"]["nodes"]},
        "checks": ((commit.get("statusCheckRollup") or {}).get("contexts") or {}).get("nodes") or [],
        "threads": [thread for page in pulls for thread in page["reviewThreads"]["nodes"]],
    }


def read_when_known(repo: str, number: int, run: Runner, sleep: Sleep) -> dict[str, Any]:
    """The first question makes GitHub look for conflicts, it knows the answer a moment later."""
    pull = read_pull(repo, number, run)
    for _ in range(4):
        # A merged one never gets an answer, and nobody needs it for one that is put off.
        if pull["mergeable"] != "UNKNOWN" or pull["state"] != "OPEN" or is_put_off(pull):
            break
        sleep(3)
        pull = read_pull(repo, number, run)
    return pull


def read_paths(repo: str, number: int, run: Runner) -> list[str]:
    """The files of a pull request, and where moved ones were before."""
    pages = json.loads(run(["api", "--paginate", "--slurp", f"repos/{repo}/pulls/{number}/files?per_page=100"]))
    files = [file for page in pages for file in page]
    return [file[key] for file in files for key in ("filename", "previous_filename") if file.get(key)]


def update_pull(repo: str, number: int, run: Runner, sleep: Sleep, looks: int = 3) -> str:
    """Puts the labels of one pull request right and says what changed."""
    address = f"repos/{repo}/issues/{number}/labels"
    changes = ""
    for look in range(looks):
        if look:
            # Looks again after it has written. Another run may have done so at the same moment and known less.
            sleep(1)
        pull = read_when_known(repo, number, run, sleep)
        if pull["state"] != "OPEN":
            return f"#{number} is not open"
        wanted = wanted_labels(pull, read_paths(repo, number, run))
        new = sorted(wanted - pull["labels"])
        old = sorted((pull["labels"] & {label.name for label in SET_HERE}) - wanted)
        if not new and not old:
            break
        if new:
            run(["api", "-X", "POST", address, *(word for name in new for word in ("-f", f"labels[]={name}"))])
        for name in old:
            write(run, ["DELETE", f"{address}/{quote(name)}"], done_already="HTTP 404")
        changes += "".join(f" +{name}" for name in new) + "".join(f" -{name}" for name in old)
    return f"#{number}{changes}"


def update_descriptions(repo: str, run: Runner) -> list[str]:
    """Creates the labels that the repository does not have yet and brings their colors and texts up to date."""
    fields = ".[] | [.name, .color, .description] | @json"
    lines = run(["api", "--paginate", f"repos/{repo}/labels?per_page=100", "--jq", fields])
    there = {label[0].lower(): Label(*label) for label in map(json.loads, lines.splitlines())}
    changed = []
    for name, color, text in (*SET_HERE, ON_HOLD):
        if there.get(name.lower()) == (name, color, text):
            continue
        words = ["-f", f"color={color}", "-f", f"description={text}"]
        if name.lower() in there:
            run(["api", "-X", "PATCH", f"repos/{repo}/labels/{quote(name)}", "-f", f"new_name={name}", *words])
        else:
            write(run, ["POST", f"repos/{repo}/labels", "-f", f"name={name}", *words], done_already="already_exists")
        changed.append(name)
    return changed


def main(words: list[str] | None = None, github: Runner = gh, sleep: Sleep = time.sleep) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True, help="owner/name")
    parser.add_argument("--pull", default="", help="number of the pull request, all open ones without it")
    parser.add_argument("--dry-run", action="store_true", help="only say what would change")
    args = parser.parse_args(words)

    def run(call: list[str]) -> str:
        return "" if args.dry_run and "-X" in call else github(call)

    for name in update_descriptions(args.repo, run):
        print(f"label {name} is up to date now")
    numbers = args.pull or run(["api", "--paginate", f"repos/{args.repo}/pulls?per_page=100", "--jq", ".[].number"])
    failed = 0
    for number in numbers.split():
        try:
            print(update_pull(args.repo, int(number), run, sleep, looks=1 if args.dry_run else 3))
        except subprocess.CalledProcessError as error:
            # The others still get theirs.
            print(f"#{number} failed, {error.stderr.strip()}")
            failed = 1
    return failed


if __name__ == "__main__":
    sys.exit(main())
