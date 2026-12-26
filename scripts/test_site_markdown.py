import unittest
from html.parser import HTMLParser
from pathlib import Path

import site_markdown as sm

ROOT = Path(__file__).resolve().parent.parent
FILES = {"docs/ADVANCED.md": "manual/", "docs/PLUGINS.md": "plugins/"}
VOID = {"br", "img"}
PHRASES = {"p", "h2", "h3", "h4", "h5", "h6"}
BLOCKS = {"p", "ul", "ol", "table", "div", "pre", "blockquote", *PHRASES}
REPO = "https://github.com/aerosstube/phencord/blob/main/"


class Reader(HTMLParser):
    """Reads a page the way a browser does and complains about tags that do not fit into each other."""

    def __init__(self, html):
        super().__init__()
        self.open, self.ids, self.links, self.wrong = [], [], [], []
        self.feed(html)
        self.close()
        self.wrong += [f"{tag} stays open" for tag in self.open]

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        self.ids += [attrs["id"]] if "id" in attrs else []
        self.links += [attrs["href"]] if "href" in attrs else []
        if tag in BLOCKS and PHRASES & set(self.open):
            self.wrong.append(f"{tag} inside of {self.open}")
        if tag not in VOID:
            self.open.append(tag)

    def handle_endtag(self, tag):
        if not self.open or self.open.pop() != tag:
            self.wrong.append(f"/{tag} closes something else")


def same(href):
    return href


def body(text):
    return sm.convert(f"# Title\n\n{text}", same).body


class PageTests(unittest.TestCase):
    def raises(self, words, function, *args):
        with self.assertRaises(ValueError) as caught:
            function(*args)
        self.assertIn(words, str(caught.exception))

    def test_the_guides_of_the_repository_become_whole_pages(self):
        for file, page in FILES.items():
            with self.subTest(file):
                text = (ROOT / file).read_text(encoding="utf-8")
                result = sm.convert(text, sm.site_link(page))
                reader = Reader(result.body)
                self.assertEqual(reader.wrong, [])
                self.assertEqual(f"# {result.title}", text.splitlines()[0])
                self.assertEqual(reader.ids, [anchor for _, anchor, _ in result.headings])
                self.assertEqual(len(set(reader.ids)), len(reader.ids))
                inside = [link[1:] for link in reader.links if link.startswith("#")]
                self.assertTrue(inside)
                self.assertEqual([anchor for anchor in inside if anchor not in reader.ids], [])

    def test_links_from_one_guide_to_the_other_arrive(self):
        pages = {page: sm.convert((ROOT / file).read_text(encoding="utf-8"), sm.site_link(page)) for file, page in FILES.items()}
        anchors = {f"../{page}#{anchor}" for page, result in pages.items() for _, anchor, _ in result.headings}
        links = [link for result in pages.values() for link in Reader(result.body).links]
        between = [link for link in links if link.startswith(("../manual/#", "../plugins/#"))]
        self.assertTrue(between)
        self.assertEqual([link for link in between if link not in anchors], [])

    def test_title_and_headings_have_the_anchors_of_github(self):
        page = sm.convert(
            "# About `phencord` & *you*\n\n## Emoji, stickers and GIFs\n\n### What's `config.json`? A_b - c\n\n"
            "## Same\n\n## Same\n\n## Same ##\n",
            same,
        )
        self.assertEqual(page.title, "About phencord & you")
        self.assertEqual(
            page.headings,
            (
                (2, "emoji-stickers-and-gifs", "Emoji, stickers and GIFs"),
                (3, "whats-configjson-a_b---c", "What's config.json? A_b - c"),
                (2, "same", "Same"),
                (2, "same-1", "Same"),
                (2, "same-2", "Same"),
            ),
        )
        self.assertIn("<h3 id=\"whats-configjson-a_b---c\">What's <code>config.json</code>? A_b - c</h3>", page.body)
        self.assertNotIn("<h1", page.body)

    def test_a_heading_like_the_title_gets_a_number_too(self):
        self.assertEqual(sm.convert("# Themes\n\n## Themes\n", same).headings, ((2, "themes-1", "Themes"),))

    def test_marks_inside_of_a_line(self):
        for text, html in {
            "**bold** and *italic*": "<strong>bold</strong> and <em>italic</em>",
            "**bold with *italic* and `a**b`**": "<strong>bold with <em>italic</em> and <code>a**b</code></strong>",
            "*italic with **bold***": "<em>italic with <strong>bold</strong></em>",
            "***both***": "<strong><em>both</em></strong>",
            "`` a`b `` and `*.wasm`": "<code>a`b</code> and <code>*.wasm</code>",
            "**[See `all`](a.md)**, now": '<strong><a href="a.md">See <code>all</code></a></strong>, now',
            "[https://rustup.rs](https://rustup.rs)": '<a href="https://rustup.rs">https://rustup.rs</a>',
            '![A "cat"](cat.png)': '<img src="cat.png" alt="A &quot;cat&quot;">',
            r"\*no\* 5 * 3, snake_case [x]": "*no* 5 * 3, snake_case [x]",
            "one  \ntwo": "one<br>\ntwo",
        }.items():
            with self.subTest(text):
                self.assertEqual(sm.inline(text, same), html)

    def test_what_is_no_markup_is_escaped(self):
        self.assertEqual(sm.inline("a < b & c > d", same), "a &lt; b &amp; c &gt; d")
        self.assertEqual(sm.inline("a < b & **c** <", same), "a &lt; b &amp; <strong>c</strong> &lt;")
        self.assertEqual(sm.inline("`<b>&amp;`", same), "<code>&lt;b&gt;&amp;amp;</code>")
        self.assertEqual(sm.inline('[x](https://a.b/?q="><b>&c=1)', same), '<a href="https://a.b/?q=&quot;&gt;&lt;b&gt;&amp;c=1">x</a>')
        self.assertEqual(sm.inline("[x](a)", lambda href: '"><script>'), '<a href="&quot;&gt;&lt;script&gt;">x</a>')
        self.assertIn('<code class="language-sh">echo "&lt;b&gt; &amp;&amp; **x**"</code>', body('```sh\necho "<b> && **x**"\n```'))
        self.assertIn('aria-label="A &quot;b&quot; &amp; c"', body('## A "b" & c\n\n| a |\n|---|\n| b |'))

    def test_an_address_that_runs_code_is_refused(self):
        for href in ("javascript:alert`1`", "JavaScript:x", "data:text/html,x", "vbscript:x", "javascript&#58;x", "java&Tab;script:x"):
            with self.subTest(href):
                self.raises("not allowed", sm.inline, f"[x]({href})", same)
                self.raises("not allowed", sm.inline, f"![x]({href})", same)
        self.raises("not allowed", sm.inline, "[x](a.md)", lambda href: " java\nscript:x")
        self.raises("not allowed", sm.inline, "[x](data:x)", lambda href: "safe/")
        self.raises("line 3: ", body, "[x](data:x)")

    def test_plain_text_has_no_markdown_and_no_html(self):
        text = "**Bold** `<b>` & *it*  \n[a \"link\"](x.md) ![a 'cat'](c.png)"
        self.assertEqual(sm.plain(text), "Bold <b> & it a \"link\" a 'cat'")

    def test_a_table_can_be_scrolled_and_read_aloud(self):
        text = "## Voice\n\n| | Win | Mac | Linux | More |\n|---|:--:|:--:|:--:|--:|\n| **A** | ✓ | part | - | a \\| `b\\|c` |\nNext"
        self.raises("line 8: an empty line is missing", body, text)
        columns = "".join(f'<th scope="col" role="columnheader">{name}</th>' for name in ("Win", "Mac", "Linux", "More"))
        self.assertEqual(
            body(text.replace("\nNext", "\n\nNext")).split("\n", 1)[1],
            '<div class="table" tabindex="0" role="region" aria-label="Voice">\n<table role="table">\n'
            f'<thead role="rowgroup"><tr role="row"><td role="cell"></td>{columns}</tr></thead>\n'
            '<tbody role="rowgroup">\n<tr role="row"><th scope="row" role="rowheader"><strong>A</strong></th>'
            '<td role="cell"><span class="yes">Yes</span></td><td role="cell"><span class="part">In part</span></td><td role="cell"><span class="no">No</span></td>'
            '<td role="cell">a | <code>b|c</code></td></tr>\n</tbody>\n</table>\n</div>\n<p>Next</p>',
        )
        self.assertIn('<td role="cell">works - in part</td>', body("| a | b |\n|---|---|\n| c | works - in part |"))

    def test_a_table_is_named_after_the_heading_right_above(self):
        table = "| a |\n|---|\n| b |\n\n"
        page = body(f"{table}## One\n\n{table}### Two\n\n{table}")
        self.assertEqual([part.split('"')[0] for part in page.split('aria-label="')[1:]], ["Title", "One", "Two"])

    def test_lists(self):
        for text, html in {
            "- a\n- b": "<ul>\n<li>a</li>\n<li>b</li>\n</ul>",
            "Text\n- a\n\n- b": "<p>Text</p>\n<ul>\n<li>a</li>\n<li>b</li>\n</ul>",
            "- a\n  1. b\n  2. c\n- d": "<ul>\n<li>a\n<ol>\n<li>b</li>\n<li>c</li>\n</ol></li>\n<li>d</li>\n</ul>",
            "3. a\n4. b\n- c": '<ol start="3">\n<li>a</li>\n<li>b</li>\n</ol>\n<ul>\n<li>c</li>\n</ul>',
            "1. a\n\n   b\n2. c": "<ol>\n<li><p>a</p>\n<p>b</p></li>\n<li>c</li>\n</ol>",
            "1. a\n   ```sh\n   b\n\n     c\n   ```": "<ol>\n<li><p>a</p>\n"
            '<pre tabindex="0"><code class="language-sh">b\n\n  c</code></pre></li>\n</ol>',
        }.items():
            with self.subTest(text):
                self.assertEqual(body(text), html)

    def test_paragraphs_quotes_and_code(self):
        self.assertEqual(body("It came in\n2024. A year."), "<p>It came in\n2024. A year.</p>")
        self.assertEqual(body("> a\n> b\n>\n> - c"), "<blockquote>\n<p>a\nb</p>\n<ul>\n<li>c</li>\n</ul>\n</blockquote>")
        self.assertEqual(body("a\n```\n# no\n- no\n```\nb"), '<p>a</p>\n<pre tabindex="0"><code># no\n- no</code></pre>\n<p>b</p>')
        self.assertEqual(body("````text\n```\n````"), '<pre tabindex="0"><code class="language-text">```</code></pre>')

    def test_text_it_does_not_know_stops_with_the_line(self):
        for text in (
            "<br>", "<!-- note -->", "&nbsp;", "a **bold", "a *.wasm file", "`code", "_italic_", "__bold__", "~~gone~~", "~gone~",
            "[a](b c)", '[a](b "title")',
            "[a](https://x.y/z_(w))", "[a [b] c](d)", "[a]()", "note[^1]", "[a]: https://x.y", "https://x.y", "www.x.y",
            "* a", "+ a", "1) a", "-", "-      a", "- [ ] a", "    code", "\tcode", "~~~\na\n~~~", "---", "* * *", "- - -", "#a", "##",
            "# Second title", "> [!NOTE]\n> a", "```sh title=x\na\n```", "```sh\na", "| a |", "| a | b |\n|---|\n| c | d |",
        ):  # fmt: skip
            with self.subTest(text):
                self.raises("line 5: ", body, f"Before\n\n{text}")
        for text in ("Head\n===", "Head\n---", "a | b\n---|---", "- a\nb", "> a\nb", "- a\n - b", "- a\n- [x] b", "- a\n\n  <b>"):
            with self.subTest(text):
                self.raises(f"line {3 + text.count(chr(10))}: ", body, text)
        for row in ("| b | c |", "| b", "| <b> |"):
            with self.subTest(row):
                self.raises("line 5: ", body, f"| a |\n|---|\n{row}")

    def test_a_page_starts_with_its_title(self):
        for text in ("", "Text\n\n# Title", "## Title"):
            with self.subTest(text):
                self.raises("line 1: the page has to start", sm.convert, text, same)
        self.assertEqual(sm.convert("\n# Title\r\n\r\nText\r\n", same).body, "<p>Text</p>")


class SiteLinkTests(unittest.TestCase):
    def test_addresses_on_the_site(self):
        for href, address in {
            "README.md": "../",
            "../README.md": "../",
            "README.md#install": "../install/",
            "../README.md#the-warnings": "../install/#the-warnings",
            "PLUGINS.md": "../plugins/",
            "docs/PLUGINS.md#privacy": "../plugins/#privacy",
            "ADVANCED.md#remove-everything": "../manual/#remove-everything",
            "#themes": "#themes",
            "https://rustup.rs/#x": "https://rustup.rs/#x",
            "../CONTRIBUTING.md": f"{REPO}CONTRIBUTING.md",
            "../plugins/wasm": f"{REPO}plugins/wasm",
            "SIGSCAN_FIX_GUIDE.md#a": f"{REPO}docs/SIGSCAN_FIX_GUIDE.md#a",
        }.items():
            with self.subTest(href):
                self.assertEqual(sm.site_link("manual/")(href), address)

    def test_the_home_page_lies_above_the_others(self):
        link = sm.site_link("")
        self.assertEqual([link("README.md"), link("README.md#install"), link("ADVANCED.md#themes")], ["./", "install/", "manual/#themes"])

    def test_an_address_that_leads_nowhere_is_refused(self):
        for href in ("README.md#gone", "http://a.b", "mailto:a@b.c", "javascript:x", "//a.b/c", "/docs", "../../other"):
            with self.subTest(href), self.assertRaises(ValueError):
                sm.site_link("manual/")(href)
        with self.assertRaises(ValueError):
            sm.site_link("manuel/")

    def test_a_picture_of_the_repository_needs_a_file_on_the_site(self):
        with self.assertRaisesRegex(ValueError, "no file for the picture"):
            sm.inline("![a](media/hero.webp)", sm.site_link("manual/"))


if __name__ == "__main__":
    unittest.main()
