import json
import re
import shutil
import subprocess
import unittest

import build_site as site

SITE = site.ROOT / site.SITE
STYLE = (SITE / "new-year.css").read_text(encoding="utf-8")
LAYOUT = (SITE / "layout.html").read_text(encoding="utf-8")
PICTURES = sorted((SITE / "media/new-year").iterdir())
# The script without an address is the one that knows the days.
SCRIPT = re.search(r"<script>\n(.*?)\n</script>\n", LAYOUT, re.DOTALL)[1]
# A browser on some day. It prints whether the page is dressed and what else is loaded for it.
PAGE = """
const [script, ...visits] = process.argv.slice(1);
const seen = visits.map((visit) => {
  const [day, search] = visit.split('?');
  const root = { dataset: {} }, written = [];
  const Day = class extends Date { constructor() { const [y, m, d] = day.split('-'); super(+y, m - 1, +d, 12); } };
  new Function('document', 'location', 'Date', script)({ documentElement: root, write: (html) => written.push(html) }, { search: search ? `?${search}` : '' }, Day);
  return ['newYear' in root.dataset, written.join('')];
});
console.log(JSON.stringify(seen));
"""


@unittest.skipUnless(shutil.which("node"), "node is not installed")
class DayTests(unittest.TestCase):
    def visit(self, *visits):
        run = subprocess.run(["node", "-e", PAGE, SCRIPT, *visits], capture_output=True, text=True, check=True)
        return json.loads(run.stdout)

    def test_the_sweater_is_there_from_december_15_to_january_25(self):
        days = {"2026-12-14": False, "2026-12-15": True, "2026-12-31": True, "2027-01-01": True, "2027-01-25": True, "2027-01-26": False, "2027-07-01": False, "2027-11-20": False}
        for (day, wanted), (dressed, _) in zip(days.items(), self.visit(*days), strict=True):
            self.assertEqual(dressed, wanted, day)

    def test_the_address_can_ask_for_it_and_refuse_it(self):
        self.assertEqual([dressed for dressed, _ in self.visit("2026-07-01?newyear=1", "2026-12-31?newyear=0", "2026-12-31?other=1")], [True, False, True])

    def test_nothing_is_loaded_for_it_on_other_days(self):
        (_, holiday), (_, workday) = self.visit("2026-12-31", "2026-07-01")
        self.assertEqual(re.findall(r'(?:href|src)="([^"]+)"', holiday), ["/new-year.css", "/new-year.js"])
        self.assertEqual(workday, "")


class DressTests(unittest.TestCase):
    def test_the_style_changes_nothing_without_the_mark(self):
        rules = re.sub(r"/\*.*?\*/|@keyframes \w+ \{.*?\}\s*\}", "", STYLE, flags=re.DOTALL)
        selectors = [part.strip() for rule in re.findall(r"(?:^|[{}])\s*([^{}@]+)\{", rules) for part in re.split(r",(?![^(]*\))", rule)]
        self.assertGreater(len(selectors), 20)
        for selector in selectors:
            self.assertRegex(selector, r"^\[data-(new-year|no-snow)\]")

    def test_what_hangs_over_the_page_lets_the_mouse_through(self):
        """The bird has its strings and its colors under the hat and the scarf."""
        for over in ("body::after", ".bird::after", ".hero + .compare::before"):
            rule = re.search(rf"\[data-new-year\] {re.escape(over)} \{{([^}}]*content:[^}}]*)\}}", STYLE)[1]
            self.assertIn("pointer-events: none", rule, over)

    def test_every_picture_is_used_and_exists(self):
        script = (SITE / "new-year.js").read_text(encoding="utf-8")
        named = set(re.findall(r"media/new-year/[\w-]+\.webp", STYLE + script))
        self.assertEqual(named, {f"media/new-year/{path.name}" for path in PICTURES})
        self.assertLessEqual(named | {"new-year.css", "new-year.js"}, set(site.build("https://example.org/")))

    def test_the_theme_that_goes_first_has_a_spool_on_the_first_page(self):
        self.assertIn("=== 'New Year'", (SITE / "new-year.js").read_text(encoding="utf-8"))
        self.assertIn("<span>New Year</span>", site.build("https://example.org/")["index.html"])

    def test_the_pictures_are_light(self):
        self.assertLessEqual(sum(path.stat().st_size for path in PICTURES), 400_000)

    def test_pages_do_not_name_the_pictures(self):
        """Else a browser would load them on every day."""
        for path, text in site.build("https://example.org/").items():
            if path.endswith(".html") or path == "style.css":
                self.assertNotIn("media/new-year", text if isinstance(text, str) else text.read_text(encoding="utf-8"), path)


if __name__ == "__main__":
    unittest.main()
