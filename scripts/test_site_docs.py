import re
import unittest

import build_site as site
from test_build_site import HTML, PAGES, Reader


class SiteDocsTests(unittest.TestCase):
    def test_built_in_themes_and_palette_credits_are_explained(self):
        themes_text = " ".join("".join(PAGES["themes/index.html"].text).split())
        self.assertIn("12 built-in themes", themes_text)
        self.assertIn("no download needed", themes_text.lower())
        for theme in site.SHOWN:
            page_text = " ".join("".join(PAGES[f"themes/{theme.slug}/index.html"].text).split())
            self.assertIn("built right into Phencord", page_text, theme.slug)
            self.assertIn("No download needed", page_text, theme.slug)
        footer = re.search(r"<footer\b.*?</footer>", HTML["index.html"], re.S).group(0)
        readme_credits = site.section((site.ROOT / "README.md").read_text(encoding="utf-8"), "Credits and license")
        for where, text in (("footer", footer), ("README credits", readme_credits)):
            for credit in ("Catppuccin", "Tokyo Night", "Gruvbox", "Midnight", "MIT"):
                self.assertIn(credit, text, where)

    def test_root_site_build_links_without_subpath(self):
        files = site.build("https://phencord.com/")
        for path in ("index.html", "themes/index.html", "manual/index.html"):
            self.assertIn(f'<link rel="canonical" href="https://phencord.com/{path.removesuffix("index.html")}">', files[path], path)
        self.assertNotIn("aerosstube.github.io/phencord", HTML["themes/index.html"])
        for link in [*Reader(files["404.html"]).links, *Reader(files["404.html"]).files]:
            if not link.startswith("https://"):
                self.assertFalse(link.startswith("/phencord/"), link)

    def test_manual_documents_039_themes_snow_and_updates(self):
        manual = HTML["manual/index.html"]
        text = " ".join("".join(PAGES["manual/index.html"].text).split())
        for anchor in ("built-in-themes-and-wallpapers", "add-a-picture", "wallpaper-variables", "pictures-and-snow-in-element-rules", "new-year-theme", "automatic-updates"):
            self.assertIn(f'id="{anchor}"', manual, anchor)
        for phrase in (
            "--phencord-bg-image",
            "--phencord-bg-opacity",
            "--phencord-bg-dim",
            "--phencord-bg-blur",
            "--phencord-bg-fit",
            "--phencord-bg-snow",
            "-phencord-effect: snow",
            "-phencord-pick",
            "Lying snow",
            "lying_snow",
            "Theme files",
            "December 15 and January 25",
            "Default hangs first",
            "New Year hangs right after Default",
            "Take It Off",
            "check_every_hours",
            "1 to 168",
        ):
            self.assertIn(phrase, text, phrase)

    def test_wallpaper_docs_use_new_settings_labels(self):
        stale = (
            "Background Wallpaper",
            "Choose Image...",
            "Surface Opacity",
            "Fit Mode",
            "Enable Background Wallpaper",
            "Enable Wallpaper Backdrop",
        )
        for path, html in HTML.items():
            for old in stale:
                self.assertNotIn(old, html, f"{old} in {path}")
        for rel in ("README.md", "docs/ADVANCED.md"):
            body = (site.ROOT / rel).read_text(encoding="utf-8")
            for old in stale:
                self.assertNotIn(old, body, f"{old} in {rel}")
        wallpapers_text = " ".join("".join(PAGES["wallpapers/index.html"].text).split())
        for label in (
            "With a wallpaper",
            "Add a picture",
            "Use another picture...",
            "Show the wallpaper",
            "How much the window hides",
            "Shade on the picture",
            "Blur",
            "Size",
            "Fill the window",
            "Show all of it",
            "Stretch",
        ):
            self.assertIn(label, wallpapers_text, label)


if __name__ == "__main__":
    unittest.main()
