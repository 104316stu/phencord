import os
import re
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parent.parent / ".github" / "workflows"
PAGES = (WORKFLOWS / "pages.yml").read_text(encoding="utf-8")
# The text of every job.
JOBS = dict(re.findall(r"^  (\w+):\n((?:(?:    .*)?\n)+)", PAGES.partition("\njobs:\n")[2], re.MULTILINE))
SCRIPT = re.compile(r"^( +)run: \|\n((?:(?:\1  .*)?\n)+)", re.MULTILINE)
LATEST, OLDER, CHOSEN = "1" * 40, "2" * 40, "3" * 40

# Stands in for GitHub and knows one question.
GH = f"""#!/bin/sh
[ "$*" = "api repos/ann/phencord/releases/latest --jq .target_commitish" ] || exit 1
[ -z "$BROKEN" ] || exit 1
echo {LATEST}
"""


class PagesWorkflowTests(unittest.TestCase):
    def asked(self, released, **more):
        """What the first job says and passes on after a release was made from the commit `released`."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "gh").write_text(GH, encoding="utf-8")
            (root / "gh").chmod(0o755)
            (root / "output").touch()
            script = textwrap.dedent(SCRIPT.search(JOBS["release"])[2])
            env = {"PATH": f"{root}:/usr/bin:/bin", "GITHUB_REPOSITORY": "ann/phencord", "GITHUB_OUTPUT": str(root / "output"), "GITHUB_SHA": CHOSEN, "RELEASED": released, **more}
            done = subprocess.run(["bash", "-e", "-c", script], env=env, capture_output=True, text=True, timeout=60)
            return done.returncode, (root / "output").read_text(encoding="utf-8")

    @unittest.skipIf(os.name == "nt", "the job runs on Linux")
    def test_only_the_latest_release_is_published(self):
        self.assertEqual(self.asked(LATEST), (0, f"commit={LATEST}\n"))
        # A prerelease, or a run of Release that made nothing.
        self.assertEqual(self.asked(OLDER), (0, ""))
        # Started by hand there is no run of Release, only the branch somebody has chosen.
        self.assertEqual(self.asked(""), (0, f"commit={CHOSEN}\n"))

    @unittest.skipIf(os.name == "nt", "the job runs on Linux")
    def test_nothing_is_published_when_github_does_not_answer(self):
        code, output = self.asked(LATEST, BROKEN="1")
        self.assertNotEqual(code, 0)
        self.assertEqual(output, "")

    def test_the_site_is_built_from_the_commit_of_the_release(self):
        self.assertEqual(list(JOBS), ["release", "site"])
        self.assertIn("RELEASED: ${{ github.event.workflow_run.head_sha }}\n", JOBS["release"])
        self.assertIn("      commit: ${{ steps.latest.outputs.commit }}\n", JOBS["release"])
        self.assertIn("    needs: release\n    if: needs.release.outputs.commit != ''\n", JOBS["site"])
        self.assertEqual(re.findall(r"ref: (.*)", JOBS["site"]), ["${{ needs.release.outputs.commit }}"])
        for step in ("build_site.py", "actions/upload-pages-artifact@", "actions/deploy-pages@", "api.indexnow.org"):
            self.assertNotIn(step, JOBS["release"])
            self.assertIn(step, JOBS["site"])
        # The release keeps the commit it was built from.
        self.assertIn("target_commitish: ${{ github.sha }}\n", (WORKFLOWS / "release.yml").read_text(encoding="utf-8"))

    def test_values_reach_the_scripts_as_variables(self):
        scripts = [script for _, script in SCRIPT.findall(PAGES)]
        self.assertEqual(len(scripts), PAGES.count("run: "))
        for script in scripts:
            self.assertNotIn("${{", script)

    def test_bird_wasm_is_built_and_passed_to_build_site(self):
        site_job = JOBS["site"]
        self.assertIn("targets: wasm32-unknown-unknown", site_job)
        self.assertIn("cargo build --release --target wasm32-unknown-unknown -p phencord-site-bird", site_job)
        self.assertIn("--bird-wasm target/wasm32-unknown-unknown/release/phencord_site_bird.wasm", site_job)
        # Third-party actions in pages.yml must be pinned to full 40-char commit SHAs.
        for action, ref in re.findall(r"uses:\s*([^\s@]+)@([^\s#]+)", site_job):
            if not action.startswith("actions/"):
                self.assertRegex(ref, r"^[0-9a-f]{40}$", f"{action}@{ref}")


if __name__ == "__main__":
    unittest.main()
