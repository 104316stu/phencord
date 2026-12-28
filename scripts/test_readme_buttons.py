import re
import unittest

import build_site as site
import readme_buttons as buttons


class ReadmeButtonTests(unittest.TestCase):
    def setUp(self):
        self.said = {}
        for name, file in buttons.BUTTONS.items():
            # The text for screen readers and the one that is drawn.
            label, shown = buttons.SIZE.findall((buttons.ROOT / name).read_text(encoding="utf-8"))
            self.assertEqual(label, shown, name)
            self.said[file] = int(shown)

    def stale(self, factor):
        """With files that are `factor` times as large as the buttons say."""
        return buttons.stale(site.Release("1.2.3", sizes=tuple((file, round(size * factor * 1e6)) for file, size in self.said.items())))

    def test_every_button_leads_to_its_file(self):
        readme = (buttons.ROOT / "README.md").read_text(encoding="utf-8")
        for name, file in buttons.BUTTONS.items():
            # A fork has its own release for the systems it is made for.
            self.assertRegex(readme, rf'github\.com/[\w-]+/phencord/releases/latest/download/{re.escape(file)}"><img src="{re.escape(name)}"')

    def test_a_button_may_be_off_by_a_little(self):
        for factor in (0.95, 1, 1.05):
            self.assertEqual(self.stale(factor), {})

    def test_a_button_with_another_size_is_named(self):
        for factor in (0.8, 1.25):
            self.assertEqual(list(self.stale(factor)), list(buttons.BUTTONS))
        size = self.said["PhencordInstaller-macos-universal.dmg"]
        self.assertEqual(self.stale(2)["docs/media/get-macos.svg"], f"The button in README.md says {size} MB, PhencordInstaller-macos-universal.dmg has {2 * size} MB")


if __name__ == "__main__":
    unittest.main()
