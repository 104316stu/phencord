#!/usr/bin/env python3
"""Unit tests for `pr_labels.py` and for what `labels.yml` and `CONTRIBUTING.md` promise about it."""

from __future__ import annotations

import contextlib
import io
import json
import re
import subprocess
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pr_labels  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = ROOT / ".github" / "workflows"
LABELS_WORKFLOW = (WORKFLOWS / "labels.yml").read_text(encoding="utf-8")
CONVENTIONS_WORKFLOW = (WORKFLOWS / "conventions.yml").read_text(encoding="utf-8")
CONTRIBUTING = (ROOT / "CONTRIBUTING.md").read_text(encoding="utf-8")

BODY = "Closes #1\n\n## Problem\n\nSlow.\n\n## Change\n\nFast.\n\n## Verification\n\n2 s before, 1 s after.\n"
PASSED = {"databaseId": 1, "name": "check", "conclusion": "SUCCESS"}


def a_thread(resolved: bool, who: str = "OWNER") -> dict[str, Any]:
    return {"isResolved": resolved, "comments": {"nodes": [{"authorAssociation": who}]}}


def a_pull(**changes: Any) -> dict[str, Any]:
    """A pull request of a stranger with nothing to complain about."""
    return {
        "state": "OPEN",
        "title": "feat(plugins): add a plugin",
        "body": BODY,
        "isDraft": False,
        "mergeable": "MERGEABLE",
        "authorAssociation": "FIRST_TIME_CONTRIBUTOR",
        "labels": set(),
        "checks": [PASSED],
        "threads": [a_thread(True)],
    } | changes


class FakeGitHub:
    """Answers like `gh` does and writes down what was changed."""

    def __init__(self, pulls: list[dict[str, Any]], labels: str = "", refuses: str = "", why: str = "") -> None:
        self.pulls, self.labels, self.refuses, self.why = pulls, labels, refuses, why
        self.files: list[dict[str, str]] = [{"filename": "plugins/wasm/x/src/lib.rs"}]
        self.changes: list[list[str]] = []
        # What another run writes right after our first change.
        self.meanwhile: dict[str, Any] = {}

    def __call__(self, args: list[str]) -> str:
        if "-X" in args:
            self.changes.append(args[args.index("-X") + 1 :])
            if self.refuses:
                raise subprocess.CalledProcessError(1, args, output=self.why, stderr=f"gh: {self.refuses}")
            self.write(*self.changes[-1])
            return ""
        if args[-1] == ".[].number":
            return "7\n8\n"
        if "graphql" in args:
            pull = self.pulls.pop(0) if len(self.pulls) > 1 else self.pulls[0]
            half = len(pull["threads"]) // 2
            answer = pull | {
                "labels": {"nodes": [{"name": name} for name in sorted(pull["labels"])]},
                "commits": {"nodes": [{"commit": {"statusCheckRollup": self.rollup(pull["checks"])}}]},
            }
            pages = [pull["threads"][:half], pull["threads"][half:]]
            return json.dumps([self.page(answer | {"reviewThreads": self.threads(page)}) for page in pages])
        if "/files" in args[-1]:
            return json.dumps([self.files[:1], self.files[1:]])
        return self.labels

    def write(self, how: str, address: str, *words: str) -> None:
        added = {word.removeprefix("labels[]=") for word in words[1::2]} if how == "POST" else set()
        gone = {address.rpartition("/")[2].replace("%20", " ")} if how == "DELETE" else set()
        for pull in self.pulls:
            others = self.meanwhile.pop("labels", set())
            pull.update({"labels": (pull["labels"] | added | others) - gone} | self.meanwhile)

    @staticmethod
    def rollup(checks: list[dict[str, Any]]) -> dict[str, Any] | None:
        return {"contexts": {"nodes": checks}} if checks else None

    @staticmethod
    def threads(some: list[dict[str, Any]]) -> dict[str, Any]:
        return {"nodes": some}

    @staticmethod
    def page(pull: dict[str, Any]) -> dict[str, Any]:
        return {"data": {"repository": {"pullRequest": pull}}}


class Kinds(unittest.TestCase):
    def test_the_title_says_what_it_is(self) -> None:
        for title, name in (
            ("feat(plugins): add ChannelListCollapse", "enhancement"),
            ("fix: keep the sign-in", "bug"),
            ("perf(host)!: search faster", "performance"),
            ("docs: say where to click", "documentation"),
            ("ci: build on the PC", "maintenance"),
            ("refactor(sdk): split a file", "maintenance"),
        ):
            with self.subTest(title):
                self.assertEqual(pr_labels.kind_of(title).name, name)

    def test_a_title_has_a_label_when_the_title_check_takes_it(self) -> None:
        script = ROOT / "scripts" / "check-git-conventions.sh"
        types = re.search(r"COMMIT_REGEX='\^\(([a-z|]+)\)", script.read_text(encoding="utf-8"))[1].split("|")
        self.assertEqual(set(types), {*pr_labels.KINDS, *pr_labels.OTHER_KINDS})
        good = ("feat: a", "fix(wasm-host/x_1.2)!: a", "ci!: a", 'Revert "feat: a"')
        bad = ("Add a", "feature: a", "feat a", "feat:", "feat:a", "Feat: a")
        bad_scope = ("feat(): a", "fix(Host): a", "fix(a b): a", "fix(-a): a", "fix (a): a")
        for title in (*good, *bad, *bad_scope):
            with self.subTest(title):
                done = subprocess.run(["sh", str(script), "subject", title], capture_output=True, check=False)
                self.assertEqual(done.returncode == 0, title in good)
                self.assertEqual(pr_labels.kind_of(title) is not None, title in good)


class Areas(unittest.TestCase):
    def names(self, *paths: str) -> set[str]:
        return {label.name for label in pr_labels.areas_of(paths)}

    def test_the_files_say_what_it_touches(self) -> None:
        for path, name in (
            ("plugins/wasm/x/src/lib.rs", "plugins"),
            ("crates/phencord-host/src/lib.rs", "core"),
            ("wit/v3/host-ui-tap.wit", "sdk"),
            ("crates/phencord-sdk-macros/src/lib.rs", "sdk"),
            ("themes/new-year.theme.css", "themes"),
            ("scripts/install.ps1", "installer"),
            ("scripts/site_cord.py", "website"),
            (".github/workflows/pages.yml", "website"),
            (".github/workflows/ci.yml", "ci"),
            ("scripts/release_notes.py", "ci"),
        ):
            with self.subTest(path):
                self.assertEqual(self.names(path), {name})
        self.assertEqual(self.names("README.md", "Cargo.lock", "docs/PLUGINS.md"), set())
        self.assertEqual(self.names("wit/v3/world.wit", "plugins/api.rs"), {"sdk", "plugins"})

    def test_no_crate_is_forgotten(self) -> None:
        for crate in sorted(path.name for path in (ROOT / "crates").iterdir() if (path / "Cargo.toml").exists()):
            with self.subTest(crate):
                self.assertTrue(self.names(f"crates/{crate}/src/lib.rs"))


class Turns(unittest.TestCase):
    def test_whose_turn_it_is(self) -> None:
        failed = {"databaseId": 2, "name": "test-windows", "conclusion": "FAILURE"}
        good_before, good_after = (failed | {"databaseId": when, "conclusion": "SUCCESS"} for when in (1, 9))
        running = {"databaseId": 3, "name": "test-macos", "conclusion": None}
        for what, changes, name in (
            ("nothing is missing", {}, "ready"),
            ("GitHub waits for our yes to the checks", {"checks": []}, "ready"),
            ("a draft", {"isDraft": True}, None),
            ("put off by hand", {"labels": {"on hold"}}, None),
            ("being checked", {"checks": [PASSED, running]}, None),
            ("another service is not done", {"checks": [{"context": "x", "state": "PENDING"}]}, None),
            ("another service has not begun", {"checks": [{"context": "x", "state": "EXPECTED"}]}, None),
            ("a conflict", {"mergeable": "CONFLICTING"}, "needs rebase"),
            ("a draft without an answer", {"isDraft": True, "mergeable": "UNKNOWN", "labels": {"ready"}}, None),
            ("put off without an answer", {"mergeable": "UNKNOWN", "labels": {"ready", "on hold"}}, None),
            ("an open comment of ours", {"threads": [a_thread(True), a_thread(False)]}, "needs work"),
            ("an open comment of a stranger", {"threads": [a_thread(False, "NONE")]}, "ready"),
            ("an open comment of the author", {"threads": [a_thread(False, "CONTRIBUTOR")]}, "ready"),
            ("a failed check", {"checks": [PASSED, failed]}, "needs work"),
            ("a check that took too long", {"checks": [PASSED | {"conclusion": "TIMED_OUT"}]}, "needs work"),
            ("a check that wants something", {"checks": [PASSED | {"conclusion": "ACTION_REQUIRED"}]}, "needs work"),
            ("a good run after a failed one", {"checks": [good_after, failed]}, "ready"),
            ("a failed run after a good one", {"checks": [failed, good_before]}, "needs work"),
            ("a new run after a failed one", {"checks": [good_after | {"conclusion": None}, failed]}, None),
            ("another service says no", {"checks": [{"context": "x", "state": "FAILURE"}]}, "needs work"),
            ("a failed check while others run", {"checks": [running, failed]}, "needs work"),
            ("GitHub had no machine", {"checks": [PASSED | {"conclusion": "CANCELLED"}]}, "ready"),
            ("our own job, still running", {"checks": [running | {"name": "labels"}]}, "ready"),
            ("our own job, failed before", {"checks": [failed | {"name": "labels"}]}, "ready"),
            ("a title of another kind", {"title": "Add a plugin"}, "needs work"),
            ("no description", {"body": ""}, "needs work"),
        ):
            with self.subTest(what):
                turn = pr_labels.whose_turn(a_pull(**changes))
                self.assertEqual(turn and turn.name, name)

    def test_the_untouched_template_is_empty(self) -> None:
        template = (ROOT / ".github" / "PULL_REQUEST_TEMPLATE.md").read_text(encoding="utf-8")
        self.assertEqual(pr_labels.empty_parts(template), ["problem", "change", "verification"])
        filled = template.replace("## Problem\n", "## Problem\n\nIt is slow.\n")
        self.assertEqual(pr_labels.empty_parts(filled), ["change", "verification"])

    def test_a_description_from_the_browser_and_one_with_longer_headings(self) -> None:
        self.assertEqual(pr_labels.empty_parts(BODY.replace("\n", "\r\n")), [])
        self.assertEqual(pr_labels.empty_parts(BODY.replace("## Verification", "## Verification (pictures)")), [])
        # What nobody sees does not count, also when the hint has no end.
        self.assertEqual(pr_labels.empty_parts(BODY.replace("Fast.", "<!-- Fast. -->")), ["change"])
        self.assertEqual(pr_labels.empty_parts(BODY.replace("Fast.", "<!-- Fast.")), ["change", "verification"])
        # A smaller heading belongs to the part above it and is no part of its own.
        self.assertEqual(pr_labels.empty_parts(BODY.replace("## Change", "### Change")), ["change"])


class Updates(unittest.TestCase):
    def update(self, github: FakeGitHub) -> str:
        self.waits: list[float] = []
        return pr_labels.update_pull("o/r", 7, github, self.waits.append)

    def test_new_labels_come_and_old_ones_go_but_those_of_people_stay(self) -> None:
        github = FakeGitHub([a_pull(labels={"bug", "needs work", "help wanted", "discord-update"})])
        self.assertEqual(self.update(github), "#7 +community +enhancement +plugins +ready -bug -needs work")
        added, *removed = github.changes
        self.assertEqual(added[:2], ["POST", "repos/o/r/issues/7/labels"])
        new = [f"labels[]={name}" for name in ("community", "enhancement", "plugins", "ready")]
        self.assertEqual((added[2::2], added[3::2]), (["-f"] * 4, new))
        gone = [["DELETE", f"repos/o/r/issues/7/labels/{name}"] for name in ("bug", "needs%20work")]
        self.assertEqual(removed, gone)

    def test_nothing_is_written_when_the_labels_are_right_or_it_is_closed(self) -> None:
        right = {"community", "enhancement", "plugins", "ready"}
        # GitHub never says about a merged one whether it conflicts.
        merged = a_pull(state="MERGED", mergeable="UNKNOWN")
        # And nobody asks about these.
        draft = a_pull(isDraft=True, mergeable="UNKNOWN", labels=right - {"ready"})
        on_hold = a_pull(mergeable="UNKNOWN", labels=right - {"ready"} | {"on hold"})
        for pull in (a_pull(labels=right), merged, a_pull(state="CLOSED"), draft, on_hold):
            github = FakeGitHub([pull])
            self.update(github)
            self.assertEqual((github.changes, self.waits), ([], []))

    def test_a_label_that_is_gone_already_is_no_failure(self) -> None:
        right = {"bug", "community", "enhancement", "plugins", "ready"}
        github = FakeGitHub([a_pull(labels=right)], refuses="Label does not exist (HTTP 404)")
        self.assertIn(" -bug", self.update(github))
        github.refuses = "Resource not accessible by integration (HTTP 403)"
        with self.assertRaises(subprocess.CalledProcessError):
            self.update(github)

    def test_a_label_for_strangers_only(self) -> None:
        for who, stranger in (("NONE", True), ("CONTRIBUTOR", True), ("OWNER", False), ("COLLABORATOR", False)):
            with self.subTest(who):
                done = self.update(FakeGitHub([a_pull(authorAssociation=who)]))
                self.assertEqual("community" in done, stranger)

    def test_open_comments_on_every_page_count(self) -> None:
        done, still_open = a_thread(True), a_thread(False)
        self.assertIn("+needs work", self.update(FakeGitHub([a_pull(threads=[done, done, done, still_open])])))
        self.assertIn("+needs work", self.update(FakeGitHub([a_pull(threads=[still_open, done, done, done])])))

    def test_it_waits_until_github_has_looked_for_conflicts(self) -> None:
        unknown = a_pull(mergeable="UNKNOWN", labels={"needs rebase"})
        done = self.update(FakeGitHub([unknown, unknown, a_pull(labels={"needs rebase"})]))
        self.assertEqual((done, self.waits), ("#7 +community +enhancement +plugins +ready -needs rebase", [3, 3, 1]))
        # Without an answer the label from the last time stays.
        self.assertEqual(self.update(FakeGitHub([unknown])), "#7 +community +enhancement +plugins")
        self.assertLess(sum(self.waits), 30)

    def test_two_runs_at_the_same_moment_agree_in_the_end(self) -> None:
        # We saw nothing wrong, and while we write another run sees the comment that has just come.
        github = FakeGitHub([a_pull()])
        github.meanwhile = {"labels": {"needs work"}, "threads": [a_thread(False)]}
        self.assertEqual(self.update(github), "#7 +community +enhancement +plugins +ready -ready")
        self.assertEqual(github.pulls[0]["labels"], {"community", "enhancement", "plugins", "needs work"})
        # Runs that never agree stop all the same.
        github = FakeGitHub([a_pull()], refuses="Label does not exist (HTTP 404)")
        github.pulls[0]["labels"] = {"bug", "community", "enhancement", "plugins", "ready"}
        self.assertEqual(self.update(github), "#7 -bug -bug -bug")

    def test_a_moved_file_counts_for_both_places(self) -> None:
        github = FakeGitHub([a_pull()])
        moved = {"filename": "crates/phencord-host/src/x.rs", "previous_filename": "scripts/site_x.py"}
        github.files = [{"filename": "README.md"}, moved]
        self.assertIn("+core +enhancement +ready +website", self.update(github))

    def test_labels_are_created_once_and_corrected_when_they_differ(self) -> None:
        every = (*pr_labels.SET_HERE, pr_labels.ON_HOLD)
        lines = "".join(json.dumps(label) + "\n" for label in every)
        github = FakeGitHub([a_pull()], labels=lines)
        self.assertEqual(pr_labels.update_descriptions("o/r", github), [])
        self.assertEqual(github.changes, [])

        ready, on_hold = json.dumps(pr_labels.READY), json.dumps(pr_labels.ON_HOLD) + "\n"
        github.labels = lines.replace(ready, '["Ready", "ffffff", null]').replace(on_hold, "")
        self.assertEqual(pr_labels.update_descriptions("o/r", github), ["ready", "on hold"])
        patch, post = github.changes
        self.assertEqual(patch[:4], ["PATCH", "repos/o/r/labels/ready", "-f", "new_name=ready"])
        self.assertEqual(post[:4], ["POST", "repos/o/r/labels", "-f", "name=on hold"])
        github.labels = lines.replace('["ready"', '["Ready"')
        self.assertEqual(pr_labels.update_descriptions("o/r", github), ["ready"])

    def test_a_label_that_another_run_has_just_created_is_no_failure(self) -> None:
        # What GitHub answered on 2026-12-29.
        why = '{"message":"Validation Failed","errors":[{"resource":"Label","code":"already_exists","field":"name"}]}'
        github = FakeGitHub([a_pull()], refuses="Validation Failed (HTTP 422)", why=why)
        self.assertIn("ready", pr_labels.update_descriptions("o/r", github))
        github.why = why.replace("already_exists", "invalid")
        with self.assertRaises(subprocess.CalledProcessError):
            pr_labels.update_descriptions("o/r", github)


class Runs(unittest.TestCase):
    def main(self, github: FakeGitHub, *words: str) -> tuple[int, list[str]]:
        with contextlib.redirect_stdout(io.StringIO()) as said:
            code = pr_labels.main(["--repo", "o/r", *words], github, lambda _: None)
        return code, said.getvalue().splitlines()[-2:]

    def setUp(self) -> None:
        self.labels = "".join(json.dumps(label) + "\n" for label in (*pr_labels.SET_HERE, pr_labels.ON_HOLD))

    def test_all_open_ones_or_the_one_that_is_asked_for(self) -> None:
        new = "+community +enhancement +plugins +ready"
        for words in ((), ("--pull", "")):
            # The second one has them already, because the pretended GitHub has only one.
            self.assertEqual(self.main(FakeGitHub([a_pull()], self.labels), *words), (0, [f"#7 {new}", "#8"]))
        self.assertEqual(self.main(FakeGitHub([a_pull()], self.labels), "--pull", "5"), (0, [f"#5 {new}"]))

    def test_a_dry_run_changes_nothing(self) -> None:
        github = FakeGitHub([a_pull(labels={"bug"})])
        code, said = self.main(github, "--dry-run")
        self.assertEqual((code, said[0]), (0, "#7 +community +enhancement +plugins +ready -bug"))
        self.assertEqual(github.changes, [])

    def test_one_that_fails_does_not_stop_the_others(self) -> None:
        code, said = self.main(FakeGitHub([a_pull()], self.labels, refuses="no (HTTP 500)"))
        self.assertEqual((code, said), (1, ["#7 failed, gh: no (HTTP 500)", "#8 failed, gh: no (HTTP 500)"]))


class Promises(unittest.TestCase):
    def test_github_takes_the_labels(self) -> None:
        every = [*pr_labels.SET_HERE, pr_labels.ON_HOLD]
        self.assertEqual(len({label.name for label in every}), len(every))
        for name, color, description in every:
            with self.subTest(name):
                self.assertRegex(color, r"^[0-9a-f]{6}$")
                self.assertTrue(0 < len(description) <= 100)

    def test_the_guide_explains_every_label(self) -> None:
        section = CONTRIBUTING.split("\n## Labels\n")[1].split("\n## ")[0]
        rows = [line.split("|")[1] for line in section.splitlines() if line.startswith("| `")]
        explained = [name for row in rows for name in re.findall(r"`([^`]+)`", row)]
        self.assertEqual(sorted(explained), sorted(label.name for label in (*pr_labels.SET_HERE, pr_labels.ON_HOLD)))

    def test_the_workflow_never_touches_the_code_of_a_pull_request(self) -> None:
        # It has the rights of the repository, so a checkout of a fork would hand them to a stranger.
        self.assertEqual(re.findall(r"^\s+ref: (.+)$", LABELS_WORKFLOW, re.MULTILINE), ["main"])
        self.assertEqual(LABELS_WORKFLOW.count("actions/checkout@"), 1)
        self.assertNotIn("pull_request.head", LABELS_WORKFLOW)
        self.assertNotIn("refs/pull", LABELS_WORKFLOW)
        self.assertIn("persist-credentials: false", LABELS_WORKFLOW)
        self.assertEqual(re.findall(r"\buses:\s*(\S+)", LABELS_WORKFLOW), ["actions/checkout@v7"])
        # Never on the computers of the owner.
        self.assertEqual(re.findall(r"runs-on: (.+)", LABELS_WORKFLOW), ["ubuntu-24.04"])
        self.assertIn("\npermissions: {}\n", LABELS_WORKFLOW)
        self.assertEqual(re.findall(r"^\s+([a-z-]+): write$", LABELS_WORKFLOW, re.MULTILINE), ["pull-requests"])
        # What strangers write reaches the script through GitHub only, never through the shell.
        self.assertEqual(re.findall(r"run: (.+)", LABELS_WORKFLOW), [
            'python3 -B scripts/pr_labels.py --repo "$GITHUB_REPOSITORY" --pull "$PULL"',
        ])

    def test_the_script_knows_the_name_of_its_own_check(self) -> None:
        self.assertIn(f"\n    name: {pr_labels.OWN_CHECK}\n", LABELS_WORKFLOW)

    def test_the_labels_follow_everything_that_can_change_them(self) -> None:
        # Both run on pull requests, and the turn depends on how they end.
        self.assertIn("workflows: [CI, Conventions]\n    types: [completed]\n", LABELS_WORKFLOW)
        self.assertTrue(CONVENTIONS_WORKFLOW.startswith("name: Conventions\n"))
        self.assertTrue((WORKFLOWS / "ci.yml").read_text(encoding="utf-8").startswith("name: CI\n"))
        types = re.search(r"pull_request_target:\n    types: \[(.+)\]", LABELS_WORKFLOW)[1].split(", ")
        for what in ("opened", "edited", "synchronize", "converted_to_draft", "labeled", "unlabeled"):
            self.assertIn(what, types)
        self.assertIn("issue_comment:\n    types: [created, edited]\n", LABELS_WORKFLOW)
        self.assertIn("push:\n    branches: [main]\n", LABELS_WORKFLOW)

    def test_a_fork_only_has_to_get_the_title_right(self) -> None:
        steps = {step.split("\n")[0]: step for step in CONVENTIONS_WORKFLOW.split("      - name: ")[1:]}
        ours = "if: github.event_name == 'push' || github.event.pull_request.head.repo.full_name == github.repository\n"
        self.assertIn(ours, steps["Check branch name"])
        self.assertIn(ours, steps["Check commit messages (Conventional Commits)"])
        self.assertIn("if: github.event_name == 'pull_request'\n", steps["Check PR title (Conventional Commits)"])


if __name__ == "__main__":
    unittest.main()
