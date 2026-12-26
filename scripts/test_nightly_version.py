import re
import unittest
from pathlib import Path

NIGHTLY = Path(__file__).resolve().parent.parent / ".github" / "workflows" / "nightly.yml"
VERSION = "PHENCORD_BUILD_VERSION: ${{ needs.meta.outputs.version }}"


class NightlyVersionTests(unittest.TestCase):
    def test_every_nightly_build_is_told_its_version(self):
        # Cargo.toml still has the version of the last release.
        jobs = re.split(r"^  (?=[\w-]+:$)", NIGHTLY.read_text(encoding="utf-8"), flags=re.MULTILINE)
        builds = [job for job in jobs if re.search(r"-p phencord-(loader|installer)|scripts/package-", job)]
        self.assertEqual(len(builds), 3)
        for job in builds:
            with self.subTest(job=job.split(":")[0]):
                self.assertIn("PHENCORD_BUILD_CHANNEL: nightly", job)
                self.assertIn(VERSION, job)


if __name__ == "__main__":
    unittest.main()
