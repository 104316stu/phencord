import json
import math
import re
import unittest
import unittest.mock
from collections import Counter
from dataclasses import dataclass, replace
from html import escape, unescape
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin, urlsplit

import build_site as site
import site_cord as cord
import site_pictures as pictures

URL = "https://example.com/some/path/"
EMPTY = {"area", "base", "br", "circle", "col", "hr", "img", "input", "link", "meta", "path", "source", "stop", "use", "wbr"}


class Reader(HTMLParser):
    """What a page is made of, and whether its tags close in order."""

    def __init__(self, html):
        super().__init__()
        self.open, self.ids, self.links, self.files, self.images, self.wrong = [], [], [], [], [], []
        self.text, self.used = [], []
        self.feed(html)
        self.close()
        self.wrong += self.open

    def handle_starttag(self, tag, attrs):
        given = dict(attrs)
        if tag not in EMPTY:
            self.open.append(tag)
        if "id" in given:
            self.ids.append(given["id"])
        if tag == "a":
            self.links.append(given["href"])
        if tag == "use":
            self.used.append(given["href"].removeprefix("#"))
        if tag == "img":
            self.images.append(given)
        if tag in ("img", "source", "script") or (tag == "link" and given["rel"] in ("icon", "stylesheet", "apple-touch-icon")):
            sources = [given.get("src") or given.get("href")] + [part.split()[0] for part in given.get("srcset", "").split(", ") if part]
            self.files += [source for source in sources if source]

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in EMPTY:
            self.open.pop()

    def handle_endtag(self, tag):
        if not self.open or self.open.pop() != tag:
            self.wrong.append(tag)

    def handle_data(self, data):
        if not self.open or self.open[-1] not in ("script", "style"):
            self.text.append(data)


@dataclass
class SETTINGS:
    """The part of a plugin that its settings are written from."""

    settings: tuple = ()
    silent: tuple = ()


FILES = site.build(URL, (("google-site-verification", "abc"), ("msvalidate.01", "")))
HTML = {path: text for path, text in FILES.items() if path.endswith(".html")}
PAGES = {path: Reader(text) for path, text in HTML.items()}


def tag(path, pattern):
    found = re.findall(pattern, HTML[path], re.DOTALL)
    return unescape(found[0]) if len(found) == 1 else found


def target(path, link):
    """The file of the site a link leads to, and its anchor."""
    whole = urlsplit(urljoin(URL + path, link))
    file = whole.path.removeprefix(urlsplit(URL).path)
    return (file + "index.html" if file.endswith("/") or not file else file), whole.fragment


def is_outside(link):
    return re.match(r"(https?|mailto):", link) and not link.startswith(URL)


class SiteTests(unittest.TestCase):
    def test_tags_close_in_order_and_nothing_is_left_to_fill_in(self):
        for path, page in PAGES.items():
            self.assertEqual(page.wrong, [], path)
            self.assertEqual([name for name, count in Counter(page.ids).items() if count > 1], [], path)
            self.assertLessEqual(set(page.used), set(page.ids), path)
            self.assertNotRegex(HTML[path], r"\{\{[a-z]", path)

    def test_every_link_leads_to_a_page_and_to_a_place_on_it(self):
        for path, page in PAGES.items():
            for link in page.links:
                if not is_outside(link):
                    file, anchor = target(path, link)
                    self.assertIn(file, FILES, f"{path}: {link}")
                    self.assertIn(file, HTML, f"{path}: {link}")
                    if anchor:
                        self.assertIn(anchor, PAGES[file].ids, f"{path}: {link}")

    def test_the_list_leads_to_every_plugin(self):
        plugins = {path for path in HTML if re.fullmatch(r"plugins/[^/]+/index\.html", path)}
        self.assertEqual(len(plugins), len(site.site_plugins.read_plugins(site.ROOT)))
        linked = lambda start: {target(start, link)[0] for link in PAGES[start].links if not is_outside(link)}
        self.assertLessEqual(plugins, linked("plugins/index.html"))
        self.assertIn("plugins/index.html", linked("index.html"))

    def test_pages_load_files_of_the_site_only(self):
        self.assertIn("snow.js", FILES)
        for path, page in PAGES.items():
            for file in page.files:
                self.assertFalse(is_outside(file), f"{path}: {file}")
                self.assertIn(target(path, file)[0], FILES, f"{path}: {file}")
                self.assertNotIn("snow.js", file, path)
        for path in re.findall(r"url\(([^)#]+)\)", (site.ROOT / site.SITE / "style.css").read_text(encoding="utf-8")):
            self.assertIn(path, FILES)

    def test_pictures_have_their_real_size_and_words_for_people_who_cannot_see_them(self):
        for path, page in PAGES.items():
            for image in page.images:
                file = FILES[target(path, image["src"])[0]]
                self.assertIn("alt", image, path)
                if file.suffix == ".webp":
                    # A cutout is shown at half of its size.
                    times = 2 if file.name.startswith("plugin-") else 1
                    self.assertEqual((times * int(image["width"]), times * int(image["height"])), pictures.picture_size(file), image["src"])
                    self.assertGreater(len(image["alt"]), 20, image["src"])
                for small in re.findall(r"(\S+) (\d+)w", image.get("srcset", "")):
                    self.assertEqual(pictures.picture_size(FILES[target(path, small[0])[0]])[0], int(small[1]), small[0])

    def test_pictures_are_sharp_on_sharp_screens(self):
        """The largest file has about two pixels for every point, and a smaller one is there for screens that need no more."""
        shown = {(image["src"].rpartition("/")[2], image["sizes"], image["srcset"]) for page in PAGES.values() for image in page.images if "srcset" in image}
        self.assertGreater(len(shown), 10)
        for name, sizes, files in shown:
            points = 16 * float(re.search(r"\) ([\d.]+)rem, 92vw$", sizes)[1])
            pixels = [int(wide) for wide in re.findall(r" (\d+)w", files)]
            self.assertEqual(pixels, sorted(set(pixels)), name)
            self.assertGreaterEqual(pixels[-1], 1.85 * points, name)
            self.assertLessEqual(min(wide for wide in pixels if wide >= points), 1.5 * max(points, 600), name)

    def test_phones_get_a_file_for_the_part_that_they_show(self):
        """There style.css cuts pictures that lie on each other to a square, so they are wider than the screen."""
        for path in ("index.html", "themes/index.html", "wallpapers/index.html"):
            stacks = re.findall(r'<div class="stack">(.*?)</div>', HTML[path])
            self.assertTrue(stacks, path)
            for image in re.findall(r"<img [^>]+>", "".join(stacks)):
                size, wide, high = re.search(r'sizes="\(max-width: 40rem\) (\d+)vw, .*? width="(\d+)" height="(\d+)"', image).groups()
                self.assertAlmostEqual(int(size), 92 * int(wide) / int(high), delta=1, msg=image)

    def test_search_engines_can_tell_the_pages_apart(self):
        titles = {path: tag(path, r"<title>(.*?)</title>") for path in HTML}
        words = {path: tag(path, r'<meta name="description" content="(.*?)">') for path in HTML}
        for path in HTML:
            self.assertEqual(len(re.findall(r"<h1[ >]", HTML[path])), 1, path)
            self.assertTrue(15 <= len(titles[path]) <= 65, titles[path])
            self.assertTrue(20 <= len(words[path]) <= 320, words[path])
        self.assertEqual([title for title, count in Counter(titles.values()).items() if count > 1], [])
        self.assertEqual([text for text, count in Counter(words.values()).items() if count > 1], [])

    def test_a_page_says_its_own_address(self):
        listed = re.findall(r"<loc>(.*?)</loc>", FILES["sitemap.xml"])
        addresses = {path: URL + path.removesuffix("index.html") for path in HTML if path != "404.html"}
        self.assertEqual(sorted(listed), sorted(addresses.values()))
        for path, address in addresses.items():
            self.assertEqual(tag(path, r'<link rel="canonical" href="(.*?)">'), address)
            self.assertEqual(tag(path, r'<meta property="og:url" content="(.*?)">'), address)
        self.assertIn('<meta name="robots" content="noindex">', HTML["404.html"])
        self.assertIn(f"Sitemap: {URL}sitemap.xml", FILES["robots.txt"])

    def test_the_picture_of_a_shared_link_exists(self):
        shown = {path: tag(path, r'<meta property="og:image" content="(.*?)">').removeprefix(URL) for path in HTML}
        self.assertLessEqual(set(shown.values()), set(FILES))
        self.assertEqual(shown["themes/index.html"], "media/social-themes.jpg")
        self.assertEqual(shown["wallpapers/index.html"], "media/social-wallpapers.jpg")
        self.assertEqual(shown["index.html"], "media/social.jpg")

    def test_a_missing_page_works_at_any_address(self):
        for link in [*PAGES["404.html"].links, *PAGES["404.html"].files]:
            self.assertRegex(link, r"^(https://|/some/path/|#main$)", link)

    def test_the_site_lives_at_phencord_com(self):
        script = (site.ROOT / "scripts/build_site.py").read_text(encoding="utf-8")
        self.assertIn('default="https://phencord.com/"', script)
        for rel in ("README.md", "scripts/build_site.py", ".github/workflows/pages.yml", "CONTRIBUTING.md"):
            self.assertNotIn("aerosstube.github.io/phencord", (site.ROOT / rel).read_text(encoding="utf-8"), rel)
        self.assertIn("https://phencord.com/", (site.ROOT / "README.md").read_text(encoding="utf-8"))
        root_files = site.build("https://phencord.com/")
        self.assertIn('<link rel="canonical" href="https://phencord.com/">', root_files["index.html"])
        self.assertIn("Sitemap: https://phencord.com/sitemap.xml", root_files["robots.txt"])
        for link in [*Reader(root_files["404.html"]).links, *Reader(root_files["404.html"]).files]:
            self.assertRegex(link, r"^(https://|/|#main$)", link)
        for path, text in HTML.items():
            self.assertNotIn("aerosstube.github.io/phencord", text, path)

    def test_only_the_first_page_proves_who_owns_the_site(self):
        self.assertIn('<meta name="google-site-verification" content="abc">', HTML["index.html"])
        self.assertNotIn("msvalidate.01", HTML["index.html"])
        self.assertNotIn("google-site-verification", HTML["install/index.html"])

    def test_structured_data_agrees_with_the_page(self):
        for path in HTML:
            data = json.loads(tag(path, r'<script type="application/ld\+json">(.*?)</script>'))
            for item in data["@graph"]:
                for step in item.get("itemListElement", ()):
                    self.assertTrue(step["item"].startswith(URL), path)
                for question in item.get("mainEntity", ()):
                    text = " ".join("".join(PAGES[path].text).split())
                    self.assertIn(question["name"], text)
                    self.assertIn(question["acceptedAnswer"]["text"], text)
        kinds = {path: {item["@type"] for item in json.loads(tag(path, r'<script type="application/ld\+json">(.*?)</script>'))["@graph"]} for path in ("index.html", "vencord/index.html", "phoenix/index.html")}
        answers = {"BreadcrumbList", "FAQPage"}
        self.assertEqual(kinds, {"index.html": {"SoftwareApplication"}, "vencord/index.html": answers, "phoenix/index.html": answers})

    def test_downloads_are_files_of_a_release(self):
        known = {name for _, name in site.release_notes.INSTALLERS}
        for path, text in HTML.items():
            self.assertLessEqual({file for file in re.findall(r"/releases/latest/download/([^\"]+)", text)}, known, path)
        self.assertEqual(len(re.findall(r'<a class="card" href="https://[^"]+/releases/latest/download/', HTML["install/index.html"])), 3)
        # Without site.js the main button leads to the page that has all files.
        self.assertRegex(HTML["index.html"], r'<a class="card" href="install/#files" data-windows="[^"]+\.exe" data-macos="[^"]+\.dmg" data-linux="[^"]+">')
        for path in HTML:
            self.assertGreaterEqual(len(re.findall(r'<a class="card"', HTML[path])), path not in ("404.html", "manual/index.html", "plugins/index.html"), path)

    def test_numbers_come_from_the_list_of_plugins(self):
        totals = site.site_plugins.read_totals(site.ROOT)
        rows = re.findall(r'<th scope="row" role="rowheader">([^<]+?)(?: <span class="note">[^<]+</span>)?</th><td role="cell"><div><b>(\d+)</b><span class="thread" style="--n:(\d+);--all:(\d+)"', HTML["index.html"])
        self.assertEqual(rows, [(name, *[str(totals[system])] * 2, str(totals["all"])) for system, name in site.SYSTEMS.items()])
        self.assertIn(f"{totals['all']} plugins for Discord Phoenix", "".join(PAGES["plugins/index.html"].text))
        for path in ("index.html", "plugins/index.html", "vencord/index.html", "phoenix/index.html"):
            page = " ".join("".join(PAGES[path].text).split())
            self.assertRegex(page, rf"\b{totals['all']} (Vencord-style )?plugins\b", path)
        groups = re.findall(r'<a href="#([^"]+)">[^<]+ <span>(\d+)</span></a>', HTML["plugins/index.html"])
        self.assertEqual(sum(int(count) for _, count in groups), totals["all"])
        for group, count in groups:
            self.assertEqual(HTML["plugins/index.html"].partition(f'<table id="{group}"')[2].partition("</table>")[0].count("<tr role=\"row\" data-works="), int(count), group)
        works = re.findall(r'<tr role="row" data-works="([^"]*)">', HTML["plugins/index.html"])
        self.assertEqual({system: sum(system in row.split() for row in works) for system in site.SYSTEMS}, {system: totals[system] for system in site.SYSTEMS})

    def test_a_page_about_a_plugin_says_what_the_code_says(self):
        page = " ".join("".join(PAGES["plugins/fakenitro/index.html"].text).split())
        for words in ("FakeNitro is on by default", "Discord has to restart", "{{NAME}} becomes the name of the emoji", "It is native code inside Discord", "Other choices: 16px, 32px"):
            self.assertIn(words, page)
        page = " ".join("".join(PAGES["plugins/dearrow/index.html"].text).split())
        for words in ("Install Phencord, then open", "You can turn it on or off without restarting Discord.", "sponsor.ajay.app", "can do nothing beyond this list, except reach other websites from Phencord's fixed list."):
            self.assertIn(words, page)
        page = " ".join("".join(PAGES["plugins/call-timer/index.html"].text).split())
        self.assertIn("Discord also shows Show In Hover Card. It does nothing yet.", page)
        self.assertIn("can do nothing beyond this list. It cannot open", page)
        page = " ".join("".join(PAGES["plugins/show-hidden-channels/index.html"].text).split())
        self.assertIn("ShowHiddenChannels takes its name and idea from Vencord", page)

    def test_a_page_names_new_hosts_and_a_restart(self):
        plugins = site.site_plugins.read_plugins(site.ROOT)
        plugin = replace(plugins[0], hosts=("a.example", "b.example"), needs_restart=True, is_on=False)
        parts = {"get": "", "github": "", "counted": 0}
        body = site.plugin_page(plugin, [plugin], parts).body
        self.assertIn("<li>Connect to a.example, b.example</li>", body)
        self.assertIn("Discord has to restart", body)
        self.assertNotIn("without restarting", body)

    def test_a_page_about_a_plugin_ends_with_its_neighbors_and_their_stars(self):
        plugins = site.site_plugins.read_plugins(site.ROOT)
        names = HTML["plugins/fakenitro/index.html"].partition('<ul class="names">')[2].partition("</ul>")[0]
        found = re.findall(r'<li><a href="\.\./\.\./plugins/([^/]+)/">(<svg class="star" .*?</svg>)<span>(.*?)</span></a></li>', names)
        own = next(plugin.group for plugin in plugins if plugin.slug == "fakenitro")
        others = [(i, plugin) for i, plugin in enumerate(plugins) if plugin.group == own and plugin.slug != "fakenitro"]
        self.assertEqual([(slug, star, name.replace("<wbr>", "")) for slug, star, name in found], [(plugin.slug, cord.star(plugin.slug, i, len(plugins)), plugin.name) for i, plugin in others])
        self.assertEqual(names.count("<li>"), len(others))
        # A narrow window breaks a long name between its words.
        self.assertIn("<h1>Show<wbr>Hidden<wbr>Channels</h1>", HTML["plugins/show-hidden-channels/index.html"])

    def test_marks_have_words_and_the_list_explains_them(self):
        page = HTML["plugins/index.html"]
        self.assertLess(page.index('<p class="legend">'), page.index("<table"))
        self.assertEqual(re.findall(r'<span class="(yes|part|no)">([^<]+)</span>', page.partition('<p class="legend">')[2].partition("</p>")[0]), list(site.STATES.items()))
        words = Counter(re.findall(r'data-system="([^"]+)"[^>]*><span class="(yes|part|no)"><span class="said">([^<]+)</span>', page))
        self.assertEqual(sum(words.values()), 4 * page.count("data-works="))
        for system, state, text in words:
            self.assertEqual(text, site.UNTRIED["intel"].get(state, "Does not work") if system == "Intel Mac" else site.STATES[state])
        # Nobody has tried an Intel Mac, and every place that marks it says so.
        self.assertEqual(page.count('Intel Mac <span class="note">not tried yet</span></th>'), page.count("<table"))
        self.assertIn('Intel Mac <span class="note">not tried yet</span></th>', HTML["index.html"])
        notes = Counter(re.findall(r'<td role="cell" data-system="([^"]+)" data-note="not tried yet"><span class="(\w+)">', page))
        self.assertEqual(notes, Counter({(system, state): count for (system, state, _), count in words.items() if system == "Intel Mac" and state != "no"}))
        for path in HTML:
            self.assertNotRegex(HTML[path], r'<b>Intel Mac</b> <span class="(?:yes|part)">(?!Should)', path)

    def test_the_installer_is_shown_as_on_a_mac(self):
        for path in ("index.html", "install/index.html"):
            bar = HTML[path].partition('<div class="window">')[2].partition("<img")[0]
            self.assertEqual(re.findall(r'<circle [^>]*fill="(#\w+)"', bar), ["#ff5c5f", "#fac800", "#34c759"], path)
            self.assertTrue(bar.endswith("</svg>Phencord Installer</p>"), path)

    def test_rows_that_people_have_to_read_are_open(self):
        page = HTML["install/index.html"]
        before, warnings = (page.partition(f'id="{anchor}"')[2].partition("</section>")[0] for anchor in ("before-you-install", "the-warnings"))
        rows = re.findall(r"<details( open)?><summary>(.*?)</summary>", before)
        self.assertEqual(rows[0], (" open", "Your account"))
        self.assertGreater(len(rows), 3)
        self.assertEqual({is_open for is_open, _ in rows[1:]}, {""})
        # Without site.js nobody knows the system, so all three warnings are open.
        self.assertEqual(re.findall(r'<details data-system="(\w+)" open><summary>(\w+)</summary>', warnings), [("windows", "Windows"), ("macos", "macOS"), ("linux", "Linux")])

    def test_phoenix_is_shown_where_it_is_explained(self):
        first = HTML["phoenix/index.html"].partition('<p class="lead">')[2].partition("</section>")[0]
        self.assertRegex(first, r'<figure><div class="pinned"><img src="\.\./media/discord-phoenix\.webp".*<figcaption>Discord Phoenix without Phencord\.')

    def test_a_cord_leads_from_the_hidden_channels_to_the_caption(self):
        page = HTML["plugins/show-hidden-channels/index.html"]
        figure = page.partition('<figure class="part channels">')[2].partition("</figure>")[0]
        self.assertRegex(figure, r"<figcaption>The rows named No&nbsp;Access are channels")
        width, height = map(int, re.search(r'<svg class="pointer" viewBox="0 0 (\d+) (\d+)"', figure).groups())
        whole = pictures.picture_size(site.ROOT / site.SITE / "media/channels.webp")
        self.assertAlmostEqual(whole[1] / whole[0], height / width, places=2)
        # Three pins in the picture and one next to it.
        pins = [float(x) for x in re.findall(r'<use href="#pin" x="([\d.]+)"', figure)]
        self.assertEqual([x < width for x in pins], [True, True, True, False])

    def test_every_cutout_belongs_to_a_plugin_and_is_light(self):
        slugs = {plugin.slug for plugin in site.site_plugins.read_plugins(site.ROOT)}
        files = {path.stem.removeprefix("plugin-"): path for path in (site.ROOT / site.SITE / "media").glob("plugin-*.webp")}
        self.assertEqual(set(pictures.LIVE), set(files))
        self.assertLessEqual(set(pictures.LIVE), slugs - set(site.PICTURES))
        for slug, path in files.items():
            self.assertLessEqual(path.stat().st_size, 60_000, slug)
            self.assertIn(path, FILES.values(), slug)

    def test_a_cutout_says_what_it_shows(self):
        for slug, shown in pictures.LIVE.items():
            # One short sentence without a period, in the letters of an English keyboard.
            self.assertRegex(shown["words"], r"^[A-Z0-9][ -~]{9,89}(?<![.!;])$", slug)
            self.assertNotRegex(shown["words"], r" - |--", slug)
            page = HTML[f"plugins/{slug}/index.html"]
            figure = page.partition('<figure class="part live">')[2].partition("</figure>")[0]
            self.assertIn(f'alt="{escape(shown["words"])}"', figure)
            self.assertIn(f'<figcaption>{escape(shown["words"], quote=False)}</figcaption>', figure)
        for slug in ("vc-narrator", "show-hidden-channels"):
            self.assertNotIn(slug, pictures.LIVE)
            self.assertNotIn('class="part live"', HTML[f"plugins/{slug}/index.html"])

    def test_the_loop_stays_inside_the_cutout(self):
        for slug, shown in pictures.LIVE.items():
            figure = HTML[f"plugins/{slug}/index.html"].partition('<figure class="part live">')[2].partition("</figure>")[0]
            self.assertEqual('<svg class="pointer"' in figure, "spot" in shown, slug)
            if "spot" in shown:
                width, height = map(int, re.search(r'<svg class="pointer" viewBox="0 0 (\d+) (\d+)"', figure).groups())
                self.assertEqual((2 * width, 2 * height), pictures.picture_size(site.ROOT / site.SITE / f"media/plugin-{slug}.webp"), slug)
                points = [tuple(map(float, point.split())) for point in re.search(r'<path class="cord" d="M([^"]+)"', figure)[1].split("L")]
                self.assertTrue(all(1 <= x <= width - 1 and 1 <= y <= height - 1 for x, y in points), slug)

    def test_the_tail_and_its_pin_stay_inside_the_cutout(self):
        radius = float(re.search(r'<circle id="pin" r="([\d.]+)"', (site.ROOT / site.SITE / "materials.svg").read_text(encoding="utf-8"))[1])
        for slug, shown in pictures.LIVE.items():
            if "spot" not in shown:
                self.assertNotIn("tail", shown, slug)
                continue
            figure = HTML[f"plugins/{slug}/index.html"].partition('<figure class="part live">')[2].partition("</figure>")[0]
            width, height = pictures.live_size(slug)
            points = [tuple(map(float, point.split())) for point in re.search(r'<path class="cord" d="M([^"]+)"', figure)[1].split("L")]
            pins = [tuple(map(float, pin)) for pin in re.findall(r'<use href="#pin" x="([-\d.]+)" y="([-\d.]+)"', figure)]
            # The pin holds the end of the cord, so the page has the tail that plugins.json asks for.
            self.assertEqual(pins, points[-1:], slug)
            self.assertAlmostEqual(math.dist(*points[-2:]), shown.get("tail", ("", 22))[1], delta=0.2, msg=slug)
            (x, y), = pins
            self.assertTrue(radius <= x <= width - radius and radius <= y <= height - radius, slug)

    def test_the_first_picture_is_loaded_at_once(self):
        for path in ("themes/index.html", "wallpapers/index.html"):
            first, second, *others = [image for image in PAGES[path].images if "srcset" in image]
            self.assertEqual((first.get("loading"), first.get("fetchpriority"), second.get("loading")), (None, "high", "lazy"), path)
            # The first picture below another row of spools is shown as well, so it is not one of those that wait.
            self.assertEqual([image.get("fetchpriority") for image in [second, *others]].count(None), HTML[path].count('<fieldset class="choice">') - 1, path)
            self.assertLessEqual({image.get("fetchpriority") for image in [second, *others]}, {"low", None}, path)

    def test_descriptions_fit_into_a_search_result(self):
        for path in HTML:
            words = tag(path, r'<meta name="description" content="(.*?)">')
            self.assertLessEqual(len(unescape(words)), 160, path)
            if re.fullmatch(r"plugins/[^/]+/index\.html", path):
                self.assertRegex(words, r"^[^ ].*\w\.$", path)
                self.assertNotIn("Mac, ", words, path)
                for systems in re.findall(r" A Phencord plugin for (.*)$", words):
                    self.assertRegex(systems, r"^Discord Phoenix on [^.,]+(, [^.,]+)*( and [^.,]+)?\.$", path)
        # Only one that says a lot has no room for the systems.
        self.assertGreater(sum(" A Phencord plugin for " in page for page in HTML.values()), 90)

    def test_text_is_escaped(self):
        for path, text in HTML.items():
            self.assertNotRegex(re.sub(r"<script.*?</script>", "", text, flags=re.DOTALL), r"&(?!#?\w+;)", path)
        self.assertIn("Enable Client Themes", HTML["plugins/fakenitro/index.html"])

    def test_names_from_the_guides_are_escaped(self):
        plugins, convert = site.site_plugins.read_plugins(site.ROOT), site.markdown.convert
        odd = [replace(plugin, name=f"{plugin.name}<i>", group=f"{plugin.group} & <i>") for plugin in plugins]
        with (
            unittest.mock.patch.object(site.site_plugins, "read_plugins", lambda root: odd),
            unittest.mock.patch.object(site.markdown, "convert", lambda *given: replace(convert(*given), title="Manual<i>")),
        ):
            made = {page.path: page.body for page in site.pages()}
        for path, body in made.items():
            self.assertNotIn("<i>", body.replace('<span class="pull" aria-hidden="true"><i></i></span>', ""), path)
        self.assertIn("<h1>Manual&lt;i&gt;</h1>", made["manual/"])
        self.assertIn("ShowHiddenChannels&lt;i&gt;</a>", made[""])
        group = f"{escape(plugins[0].group)} &amp; &lt;i&gt;"
        for part in (f"<h2>{group}</h2>", f'">{group} <span>'):
            self.assertIn(part, made["plugins/"])
        for part in (f"<h2>More in {group}</h2>", f'">{group}</a></p>'):
            self.assertIn(part, made[f"plugins/{plugins[0].slug}/"])

    def test_text_cannot_leave_the_structured_data(self):
        words = "Write <!-- <script> or </script>"
        found = re.search(r'<script type="application/ld\+json">(.*)</script>$', site.head(site.Page("", "T", "D", "", (), ({"text": words},)), URL, ()))[1]
        self.assertNotIn("<", found)
        self.assertEqual(json.loads(found)["@graph"], [{"text": words}])

    def test_without_scripts_there_is_no_control_that_does_nothing(self):
        self.assertIn("<noscript><style>.filter, .compare input, .pull i { display: none; }</style></noscript>", HTML["index.html"])
        for control in ('class="pull" aria-hidden="true"><i>', '<input type="range"'):
            self.assertIn(control, HTML["index.html"].partition('class="compare"')[2])

    def test_the_cord_between_two_pictures_moves_without_steps(self):
        self.assertIn('<input type="range" min="0" max="100" step="any"', HTML["index.html"])

    def test_words_are_calm(self):
        for path, page in PAGES.items():
            text = "".join(page.text)
            self.assertNotRegex(text, "[\u2013\u2014]", path)
            self.assertNotRegex(text, r"\b180 plugins\b|\bseamless|\bpowerful\b", path)


LATEST = {
    "tag_name": "v1.2.3",
    "published_at": "2026-01-05T23:28:08Z",
    "assets": [{"name": name, "size": 40_000_000 + 1_000_000 * i} for i, (_, name) in enumerate(site.release_notes.INSTALLERS)] + [{"name": "checksums.sha256", "size": 900}],
}


class ReleaseTests(unittest.TestCase):
    def pages(self, release):
        return {page.path: " ".join(unescape(re.sub(r"<[^>]+>", "", page.body)).split()) for page in site.pages(release)}

    def test_the_pages_say_what_people_download(self):
        release = site.read_release(json.dumps(LATEST))
        made = self.pages(release)
        self.assertIn("One file of 40 to 42 MB. It downloads", made["install/"])
        self.assertIn("Version 1.2.3, released on January 5, 2026. checksums.sha256 has", made["install/"])
        for words in ("standard 64-bit PCs. 40 MB.", "Intel Macs. 41 MB.", "supports Vulkan. 42 MB."):
            self.assertIn(words, made["install/"])
        self.assertIn("Version 1.2.3, free and open source", made[""])
        self.assertIn('/releases/latest/download/checksums.sha256"', next(page.body for page in site.pages(release) if page.path == "install/"))
        self.assertEqual(next(page.data[0]["softwareVersion"] for page in site.pages(release) if not page.path), "1.2.3")

    def test_without_a_release_only_the_version_is_known(self):
        version = re.search(r'^version = "([^"]+)"', (site.ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.MULTILINE)[1]
        page = " ".join("".join(PAGES["install/index.html"].text).split())
        self.assertIn("One small file. It downloads", page)
        self.assertIn(f"Version {version}. There are files", page)
        self.assertNotRegex(page.partition("Before you install")[0], r"\d MB|released on")

    def test_a_release_without_a_file_is_not_published(self):
        for name in ("PhencordInstaller-linux-x86_64", "checksums.sha256"):
            less = LATEST | {"assets": [asset for asset in LATEST["assets"] if asset["name"] != name]}
            with self.assertRaisesRegex(ValueError, name):
                site.pages(site.read_release(json.dumps(less)))
        with self.assertRaises(ValueError):
            site.read_release(json.dumps(LATEST | {"assets": []}))


class PartTests(unittest.TestCase):
    def test_values_are_not_filled_in_again(self):
        self.assertEqual(site.fill("{{a}} {{b x | y}}", {"a": "{{b}}", "b": lambda x, y: x + y}), "{{b}} xy")
        with self.assertRaises(KeyError):
            site.fill("{{typo}}", {})

    def test_the_sitemap_has_the_day_of_the_newest_change(self):
        log = "day 2026-12-24\n\ndocs/a.md\nplugins/wasm/b-c/src/lib.rs\nday 2026-12-20\n\ndocs/a.md\nplugins/wasm/b/src/lib.rs\n"
        page = lambda path, *sources: site.Page(path, "", "", "", sources)
        made = [page("a/", "docs/a.md", "plugins/wasm/b/"), page("b/", "plugins/wasm/b/"), page("c/", "docs/c.md")]
        entries = re.findall(r"<loc>x/(.*?)</loc>(?:<lastmod>(.*?)</lastmod>)?", site.sitemap(made, "x/", site.last_changes(log)))
        self.assertEqual(entries, [("a/", "2026-12-24"), ("b/", "2026-12-20"), ("c/", "")])

    def test_every_plugin_has_a_star_of_its_own(self):
        slugs = [plugin.slug for plugin in site.site_plugins.read_plugins(site.ROOT)]
        shape = lambda slug, index=0, count=1: re.findall(r' d="(.*?)"', cord.star(slug, index, count))
        shapes = [shape(slug) for slug in slugs]
        self.assertEqual(len(set(map(tuple, shapes))), len(slugs))
        # A new plugin moves the others, and that changes only their colors.
        self.assertEqual([shape(slug, i + 1, len(slugs) + 1) for i, slug in enumerate(slugs)], shapes)
        self.assertNotEqual(cord.star(slugs[0], 0, 2), cord.star(slugs[0], 1, 2))
        # It stays the same from release to release.
        self.assertEqual(shape("fakenitro")[0][:20], "M86.1 218.3L101.7 20")

    def test_stars_next_to_each_other_do_not_look_alike(self):
        def holes(slug):
            """The radius of the hole that each of the two cords leaves in the middle."""
            _, *cords = cord._stars(slug, 0, 1)
            ways = [[tuple(map(float, point.split())) for point in way[1:].split("L")] for way, _ in cords]
            return [max(math.dist((120, 120), ((ax + bx) / 2, (ay + by) / 2)) for (ax, ay), (bx, by) in zip(way, way[1:])) for way in ways]

        looks = [holes(plugin.slug) for plugin in site.site_plugins.read_plugins(site.ROOT)]
        alike = [pair for pair in zip(looks, looks[1:]) if all(abs(a - b) < 9 for a, b in zip(*pair))]
        # Today there is none. A few may come with new plugins, that is no reason to give all of them another star.
        self.assertLessEqual(len(alike), 3)

    def test_one_cord_comes_around_to_every_pin(self):
        for pins, narrow, wide in cord.STARS:
            self.assertEqual({len({i * step % pins for i in range(pins)}) for step in (narrow, wide)}, {pins})

    def test_the_cord_of_the_first_screen_starts_at_the_last_turn(self):
        turns = [float(x) for x in re.findall(r'M([\d.]+) [\d.]+Q', re.search(r'<symbol id="card-cord".*?</symbol>', cord.card())[0])]
        starts = {float(x) for x in re.findall(r'<path class="run[^"]*" d="M([\d.]+) ', cord.leaving_card())}
        self.assertEqual(len(starts), 1)
        self.assertLess(abs(starts.pop() - max(turns)), 1.5)

    def test_the_tail_of_a_loop_goes_where_its_name_says(self):
        for name in cord.TAILS:
            for wide, high in ((30, 30), (150, 16), (15, 100)):
                way = re.search(r'<path class="cord" d="M([^"]+)"', cord.loop((200, 200, wide, high), (400, 400), (name, 22)))[1]
                *_, (ax, ay), (bx, by) = [tuple(map(float, point.split())) for point in way.split("L")]
                sides = {"right": bx - 200, "left": 200 - bx, "down": by - ay, "up": ay - by}
                self.assertTrue(all(sides[word] > 0 for word in name.split()), (name, wide, high))
        self.assertEqual(cord.loop((200, 200, 30, 30), (400, 400)), cord.loop((200, 200, 30, 30), (400, 400), ("down right", 22)))

    def test_half_of_the_loop_is_behind_the_tag(self):
        self.assertRegex(site.tag("Words", "address"), r'^<a class="tag" href="address"><svg class="behind" .*?<use href="#tag-behind"/></svg><svg .*?<use href="#tag"/></svg>')
        halves = [re.findall(r'd="(M-32.2[^"]+)"', symbol) for symbol in re.findall(r"<symbol.*?</symbol>", cord.tag())]
        self.assertEqual([len(set(half)) for half in halves], [1, 1])
        self.assertNotEqual(*halves)

    def test_a_list_becomes_rows_that_unfold(self):
        rows = site.folded("<p>Before</p>\n<ul>\n<li><strong>One.</strong> Text.</li>\n<li><strong>macOS</strong> says <strong>no</strong>.</li>\n</ul>\n<p>After</p>")
        self.assertEqual(rows.split("\n"), ["<p>Before</p>", '<div class="folds">', "<details open><summary>One</summary><p>Text.</p></details>", '<details data-system="macos" open><summary>macOS</summary><p><strong>macOS</strong> says <strong>no</strong>.</p></details>', "</div>", "<p>After</p>"])
        for wrong in ("<ul><li>No name</li></ul>", "<ul><li><strong>A.</strong> b</li><li>No name</li></ul>", "<p>No list</p>"):
            with self.assertRaises(ValueError):
                site.folded(wrong)

    def test_the_dye_runs_from_the_crest_to_the_tail(self):
        self.assertEqual([cord.dye(share) for share in (-1, 0, 0.11, 0.22, 1, 2)], ["#ffe47a", "#ffe47a", "#ffc55c", "#ffa63e", "#8088ff", "#8088ff"])

    def test_the_dyes_are_those_of_the_installer(self):
        code = (site.ROOT / "crates/phencord-installer/src/picture/paint.rs").read_text(encoding="utf-8")
        palettes = code.partition("const PALETTES")[2].partition("\n];")[0].split("stops:")[1:]
        numbers = [[tuple(map(float, stop)) for stop in re.findall(r"\(([\d.]+), \[([\d.]+), ([\d.]+), ([\d.]+)\]\)", palette)] for palette in palettes]
        self.assertEqual([[(at, *color) for at, color in colors] for colors in cord.DYES], numbers)
        # Every dye has a color for every stop of the one gradient on the page.
        stops = re.findall(r'<stop offset="([\d.]+)" stop-color="(#\w+)"/>', cord.gradients())
        self.assertEqual([color for _, color in stops], cord.dyes()[0])
        self.assertEqual({len(colors) for colors in cord.dyes()}, {len(stops)})
        self.assertEqual(json.loads(tag("index.html", r'data-dyes="(.*?)"')), cord.dyes())

    def test_the_small_icon_has_three_sizes(self):
        icon = FILES["favicon.ico"]
        self.assertEqual(icon[:6], b"\0\0\1\0\3\0")
        entries = [icon[6 + 16 * i : 22 + 16 * i] for i in range(3)]
        self.assertEqual([entry[0] for entry in entries], [16, 32, 48])
        self.assertLess(len(icon), 20_000)
        whole = (site.ROOT / site.ICON).read_bytes()
        end = 6 + 16 * 3
        for entry in entries:
            length, start = int.from_bytes(entry[8:12], "little"), int.from_bytes(entry[12:16], "little")
            self.assertEqual(start, end)
            self.assertIn(icon[start : start + length], whole)
            end += length
        self.assertEqual(end, len(icon))
        with self.assertRaises(ValueError):
            site.small_icon(whole, (16, 17))

    def test_words_stand_in_a_row(self):
        self.assertEqual([site.in_a_row(words) for words in (["a"], ["a", "b"], ["a", "b", "c"])], ["a", "a and b", "a, b and c"])
        self.assertEqual(site.settings_of(SETTINGS()), "")
        self.assertIn("Discord also shows X. It does nothing yet.", site.settings_of(SETTINGS(silent=("X",))))
        rows = site.settings_of(SETTINGS(settings=(site.site_plugins.Setting("A <b>", "on", (), "Says <i>."), site.site_plugins.Setting("C", "one", ("one", "two", "three"), ""))))
        self.assertIn('<dt>A &lt;b&gt;<span class="soft">Says &lt;i&gt;.</span></dt><dd>on</dd>', rows)
        self.assertIn('<dt>C</dt><dd>one<span class="soft">Other choices: two, three</span></dd>', rows)

    def test_addresses_of_groups_are_plain_words(self):
        self.assertEqual([site.anchor(heading) for heading in ("Messages", "Voice & sound")], ["messages", "voice--sound"])

    def test_a_section_of_the_readme_ends_where_the_next_begins(self):
        text = "# T\n## A\none\n### B\ntwo\n## C\nthree\n"
        self.assertEqual([site.section(text, heading).split() for heading in "ABC"], [["one", "###", "B", "two"], ["two"], ["three"]])
        with self.assertRaises(ValueError):
            site.section(text, "D")

    def test_bird_wasm_is_optional_and_checked(self):
        import tempfile

        self.assertIn("bird.js", FILES)
        self.assertNotIn("bird.wasm", FILES)
        with tempfile.TemporaryDirectory() as folder:
            valid = Path(folder) / "bird.wasm"
            valid.write_bytes(b"\x00asm\x01\x00\x00\x00")
            built = site.build(URL, bird_wasm=valid)
            self.assertEqual(built["bird.wasm"], valid)
            bad = Path(folder) / "bad.wasm"
            bad.write_bytes(b"not-wasm")
            with self.assertRaises(ValueError):
                site.build(URL, bird_wasm=bad)
            with self.assertRaises(ValueError):
                site.build(URL, bird_wasm=Path(folder) / "missing.wasm")


if __name__ == "__main__":
    unittest.main()
