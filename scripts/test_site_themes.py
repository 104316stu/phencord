#!/usr/bin/env python3
"""The pages about themes, the ones with a wallpaper and the ones of other people."""

import re
import unittest

import build_site as site
from test_build_site import HTML


class ThemePagesTests(unittest.TestCase):
    def test_spools_hang_above_their_pictures(self):
        for path in ("index.html", "themes/index.html", "wallpapers/index.html"):
            parts = HTML[path].partition('<fieldset class="choice">')[2].partition("</fieldset>")[0]
            spools, _, pictures = parts.partition('<div class="pinned">')
            labels = re.findall(r'<label><input type="radio" [^>]*><span>[^<]+</span><svg ', spools)
            self.assertEqual(len(labels), pictures.count("<img "), path)
            self.assertGreater(len(labels), 2, path)
        self.assertRegex(HTML["wallpapers/index.html"], r'<p class="said-by">How much the window hides</p><div class="spools" ')

    def test_a_theme_with_a_picture_has_a_page(self):
        table = HTML["themes/index.html"].partition('<div class="table addresses">')[2].partition("</table>")[0]
        rows = re.findall(r'<th scope="row" role="rowheader">(.*?)</th>.*?<code>(.*?)</code>', table)
        self.assertEqual([re.sub(r"<[^>]+>", "", name) for name, _ in rows], [theme.name for theme in site.THEMES])
        for theme, (cell, address) in zip(site.THEMES, rows):
            page = HTML.get(f"themes/{theme.slug}/index.html")
            self.assertEqual((address, "<a " in cell), (theme.file, page is not None), theme.name)
            self.assertEqual((site.ROOT / site.SITE / f"media/theme-{theme.slug}.webp").exists(), page is not None, theme.name)
            if page:
                self.assertIn(f"<pre><code>{theme.file}</code></pre>", page)
                self.assertIn(f'<a href="{theme.home}">{theme.author}</a>', page)
                self.assertRegex(page, rf'<img src="\.\./\.\./media/theme-{theme.slug}\.webp"[^>]* alt="Discord Phoenix with the {theme.name} theme"[^>]* fetchpriority="high"')
                others = page.partition("More themes")[2].partition("</ul>")[0].split("<li>")[1:]
                self.assertEqual([other.slug for other in site.SHOWN if other != theme], [re.search(r'themes/([\w-]+)/"><svg ', other)[1] for other in others], theme.name)

    def test_a_theme_with_a_wallpaper_is_shown_dark_and_light(self):
        css = {path.name.removesuffix(".theme.css"): path.read_text(encoding="utf-8") for path in (site.ROOT / "themes").glob("*.theme.css")}
        with_picture = {slug for slug, text in css.items() if "--phencord-bg-image" in text and slug != "phencord-glass"}
        self.assertEqual({theme.slug for theme in site.WITH_WALLPAPER}, with_picture)
        links = HTML["themes/index.html"]
        for theme in site.WITH_WALLPAPER:
            self.assertIn(f" * @name {theme.name}\n", css[theme.slug])
            page = HTML[f"themes/{theme.slug}/index.html"]
            self.assertRegex(page, rf'<img src="\.\./\.\./media/theme-{theme.slug}\.webp"[^>]* alt="Discord Phoenix with the {theme.name} theme"[^>]* fetchpriority="high"')
            self.assertRegex(page, rf'<img src="\.\./\.\./media/theme-{theme.slug}-{theme.other_mode}\.webp"[^>]* alt="Discord Phoenix with the {theme.name} theme in {theme.other_mode} mode"[^>]* loading="lazy"')
            others = page.partition("More themes with a wallpaper")[2].partition("</ul>")[0].split("<li>")[1:]
            self.assertEqual([other.slug for other in site.WITH_WALLPAPER if other != theme], [re.search(r'themes/([\w-]+)/"><svg ', other)[1] for other in others], theme.name)
            self.assertIn(f'href="../themes/{theme.slug}/">{theme.name}</a>', links)
            self.assertIn(f"<h2>It has a {theme.other_mode} side too</h2>", page)
        self.assertEqual([theme.slug for theme in site.WITH_WALLPAPER if theme.mode == "light"], ["above-the-clouds"])
        self.assertIn("From December 15 to January 25", HTML["themes/new-year/index.html"])


if __name__ == "__main__":
    unittest.main()
