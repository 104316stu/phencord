import re
import unittest
from pathlib import Path

import release_notes as rn

LOG = """a1b2c3d feat(show-hidden-channels): list hidden channels in their place
b2c3d4e fix: keep the window open
c3d4e5f perf(host)!: start plugins later
d4e5f6a test(host): do not blame the watcher for a slow disk
e5f6a7b Update the picture
"""
FILES = [name for _, name in rn.INSTALLERS] + ["phencord-windows-x86_64.zip", "checksums.sha256"]


def notes(**changes):
    given = {
        "tag": "v0.3.6",
        "channel": "beta",
        "previous": "v0.3.5",
        "commits": rn.parse_commits(LOG),
        "files": FILES,
        "phoenix": "2.0.102043",
        "commit": "41d720aa1b2c3d4e5f",
    }
    return rn.release_notes(**{**given, **changes})


def phoenix_version_read_by_the_updater(body):
    """extract_supported_phoenix_version of crates/phencord-updater, the same since v0.1.0."""
    for line in body.splitlines():
        line = line.strip().lstrip("-*•").strip()
        label = re.match(r"(?:(?:supported )?discord |supported )?phoenix:", line, re.IGNORECASE)
        if label:
            token = next((t for t in re.split(r"[\s`,;()]", line[label.end() :]) if t), "")
            if re.fullmatch(r"[vV]*\d{1,10}(?:\.\d{1,10}){1,3}", token):
                return token.lstrip("vV")
    return None


def commit_read_by_the_updater(body):
    """The part of extract_nightly_commit that reads the text of a release."""
    for line in body.splitlines():
        label = re.match(r"(?:Commit|commit|- Commit):", line.strip())
        if label:
            token = re.match(r"[0-9a-fA-F]*", line.strip()[label.end() :].strip().strip("`"))[0]
            if 7 <= len(token) <= 40:
                return token[:7].lower()
    return None


class ReleaseNotesTests(unittest.TestCase):
    def test_every_installer_is_a_link_above_the_changes(self):
        text = notes()
        for _, name in rn.INSTALLERS:
            link = f"[{name}](https://github.com/aerosstube/phencord/releases/download/v0.3.6/{name})"
            self.assertLess(text.index(link), text.index("## New"))

    def test_links_into_the_readme_lead_to_a_part_of_it(self):
        readme = (Path(rn.__file__).resolve().parent.parent / "README.md").read_text(encoding="utf-8")
        headings = re.findall(r"^#+ (.+)$", readme, re.MULTILINE)
        parts = {re.sub(r"[^\w -]", "", heading.lower()).replace(" ", "-") for heading in headings}
        links = re.findall(rf"https://github\.com/{rn.REPO}#([\w-]+)", notes())
        self.assertEqual(links, ["what-works-where", "the-warnings"])
        self.assertLessEqual(set(links), parts)

    def test_a_release_says_first_what_phencord_is(self):
        text = notes()
        opening = text[: text.index("## Download")]
        self.assertTrue(opening.startswith("Phencord is an open-source client mod for Discord Phoenix"))
        self.assertEqual(len(opening.strip().splitlines()), 1)
        # Themes do not work on every Mac and wallpapers not on Linux, so the promise comes with its limits.
        self.assertIn("not everything works on every system", opening)
        self.assertNotRegex(opening, r"\d")
        self.assertNotIn("Phencord is", notes(channel="nightly"))

    def test_installed_versions_take_nothing_from_the_opening(self):
        opening = notes().partition("## Download")[0]
        self.assertIsNone(phoenix_version_read_by_the_updater(opening))
        self.assertIsNone(commit_read_by_the_updater(opening))
        self.assertEqual(commit_read_by_the_updater(notes()), "41d720a")

    def test_windows_for_usual_computers_comes_first(self):
        rows = [line for line in notes().splitlines() if line.startswith("| ") and "](" in line]
        self.assertIn("PhencordInstaller-windows-x86_64.exe", rows[0])

    def test_a_file_that_was_not_built_is_not_offered(self):
        text = notes(files=[name for name in FILES if "linux-aarch64" not in name])
        self.assertNotIn("linux-aarch64", text)

    def test_changes_are_sorted_by_kind(self):
        text = notes()
        new, faster, fixed, other = (text.index(t) for t in ("## New", "## Faster", "## Fixed", "Other changes (2)"))
        self.assertTrue(new < faster < fixed < other)
        self.assertIn("- **show-hidden-channels** list hidden channels in their place (`a1b2c3d`)", text[new:faster])
        self.assertIn("- **host** start plugins later (`c3d4e5f`)", text[faster:fixed])
        self.assertIn("- keep the window open (`b2c3d4e`)", text[fixed:other])
        self.assertIn("- **host** do not blame the watcher for a slow disk (`d4e5f6a`)", text[other:])
        self.assertIn("- Update the picture (`e5f6a7b`)", text[other:])

    def test_a_name_in_a_commit_mentions_nobody(self):
        log = (
            "a1b2c3d feat(plugins): let ValidUser find out whom @unknown-user means\n"
            "b2c3d4e fix: read @types/node and `@everyone` right\n"
            "c3d4e5f Write to somebody@example.com about @here"
        )
        lines = [line for _, line in rn.parse_commits(log)]
        self.assertEqual(
            lines,
            [
                "- **plugins** let ValidUser find out whom `@unknown-user` means (`a1b2c3d`)",
                "- read `@types/node` and `@everyone` right (`b2c3d4e`)",
                "- Write to somebody@example.com about `@here` (`c3d4e5f`)",
            ],
        )

    def test_other_files_are_folded_below_the_changes(self):
        text = notes()
        self.assertLess(text.index("## Fixed"), text.index("releases/download/v0.3.6/checksums.sha256"))
        self.assertEqual(text.count("<details>"), text.count("</details>"))

    def test_the_first_release_has_nothing_to_compare_with(self):
        self.assertIn("compare/v0.3.5...v0.3.6", notes())
        self.assertNotIn("compare/", notes(previous=""))

    def test_a_nightly_sends_people_to_the_latest_release(self):
        text = notes(tag="v0.3.6-nightly.20261224.9", channel="nightly", built="2026-12-24")
        self.assertTrue(text.startswith("A test build of `main`."))
        self.assertIn("/releases/latest)", text.splitlines()[0])
        self.assertIn("PHENCORD_CHANNEL=nightly sh", text)
        self.assertIn("built 2026-12-24 UTC", text)
        self.assertNotIn("/releases/latest)", notes())

    def test_installed_versions_find_the_supported_discord(self):
        for channel in ("beta", "nightly"):
            self.assertEqual(phoenix_version_read_by_the_updater(notes(channel=channel)), "2.0.102043")
        self.assertIsNone(phoenix_version_read_by_the_updater(notes(phoenix=None)))

    def test_installed_versions_find_the_commit_of_a_nightly(self):
        # A hash of digits only is not taken from the name of the release, the text is the one place left.
        for commit in ("41d720aa1b2c3d4e5f", "4172035918273645"):
            text = notes(channel="nightly", commit=commit, built="2026-12-24")
            self.assertEqual(commit_read_by_the_updater(text), commit[:7])

    def test_a_release_without_commits_says_so(self):
        self.assertIn("No changes in the code", notes(commits=[]))


if __name__ == "__main__":
    unittest.main()
