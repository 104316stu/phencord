"""Turns the Markdown of this repository into HTML for the site.

It knows the syntax that docs/ADVANCED.md and docs/PLUGINS.md use and nothing more. Everything else
raises a ValueError, so that a page never shows half converted text.
"""

import posixpath
import re
from collections.abc import Callable
from dataclasses import dataclass
from html import escape, unescape

REPO_FILES = "https://github.com/aerosstube/phencord/blob/main/"
DOCS = "docs"
SITE = ("", "install/", "plugins/", "themes/", "wallpapers/", "vencord/", "phoenix/", "manual/")
README = {
    "": "",
    "themes": "themes/",
    "custom-wallpapers": "wallpapers/",
    "what-works-where": "#what-works-where",
    "install": "install/",
    "the-warnings": "install/#the-warnings",
    "before-you-install": "install/#before-you-install",
}
GUIDES = {"docs/PLUGINS.md": "plugins/", "docs/ADVANCED.md": "manual/"}
SCHEMES = ("https", "http", "mailto")
MARKS = {"✓": ("yes", "Yes"), "part": ("part", "In part"), "-": ("no", "No")}

ENTITY = r"&(?:\#\w+|[A-Za-z]\w*);"
INNER = r"`[^`]+`|\\.|[^`\\]"
SPAN = re.compile(
    rf"""
      \\(?P<char>[!-/:-@\[-`{{-~])
    | (?<!`)(?P<ticks>`+)(?!`)(?P<code>.+?)(?<!`)(?P=ticks)(?!`)
    | !\[(?P<alt>[^\[\]]*)\]\((?P<src>[^()\s\\]+)\)
    | \[(?P<label>(?:`[^`]+`|!\[[^\[\]]*\]\([^()\s]+\)|\\.|[^\[\]`\\])+)\]\((?P<href>[^()\s\\]+)\)
    | \*\*(?=\S)(?P<strong>(?:{INNER})+?)(?<=\S)\*\*(?!\*)
    | \*(?=[^\s*])(?P<em>(?:\*\*.+?\*\*|`[^`]+`|\\.|[^*`\\])+?)(?<=\S)\*(?!\*)
    | (?P<br>(?:[ ]{{2,}}|\\)\n)
    | (?P<star>(?<!\S)\*+(?!\S))
    | (?P<address>https?://|\bwww\.)
    | (?P<unknown>`|\*|(?<!\w)_(?=\S)|\]\(|\[\^|<[A-Za-z/!?]|{ENTITY}|~{{1,2}}(?=\S)[^~]*(?<=\S)~)
    """,
    re.VERBOSE | re.DOTALL,
)

HEADING = re.compile(r"(#{1,6}) +(\S.*?)(?: +#+)? *$")
FENCE = re.compile(r"(`{3,}) *([\w+-]*) *$")
ITEM = re.compile(r"(?:-|(\d{1,9})\.) {1,4}(?=\S)")
RULE = re.compile(r"\|(?: *:?-+:? *\|)+ *$")
CELL_END = re.compile(r"(?<!\\)\|")
# What ends a paragraph without an empty line. A number other than 1 does not, it may be a year.
BLOCK = re.compile(r"#{1,6} |```|>|\||- |1\. ")
UNKNOWN_BLOCKS = (
    (re.compile(r"\s"), "an indented line outside of a list"),
    (re.compile(r"(?:[-*_] *){3,}$|[-=]+ *$"), "a line of dashes or equal signs"),
    (re.compile(r"(?!(?:-|\d{1,9}\.) {1,4}\S)(?:[-*+]|\d+[.)])(?:\s|$)"), "a list item that does not start like '- text' or '1. text'"),
    (re.compile(r"(?:-|\d+\.) +\[[ xX]\]\s"), "a list with check boxes"),
    (re.compile(r"#(?!#{0,5} +\S)"), "a heading without a space or text"),
    (re.compile(r"~~~"), "a code block with ~~~"),
    (re.compile(r"\[[^\]]+\]:"), "an address or a footnote apart from its text"),
    (re.compile(r"> ?\[!"), "a colored note"),
    (re.compile(r":?-+:? *\|[ :|-]*$"), "a table without | at the start of its lines"),
)


@dataclass(frozen=True)
class Page:
    title: str
    body: str
    headings: tuple[tuple[int, str, str], ...]


def _address(href, link):
    """Checked before and after `link`, because a browser would run what stands in such an address."""
    target = link(href)
    for address in (href, target):
        scheme = re.match(r"([A-Za-z][\w+.-]*):", re.sub(r"[\x00-\x20]", "", address))
        if (scheme and scheme[1] not in SCHEMES) or re.search(ENTITY, address):
            raise ValueError(f"this address is not allowed: {address!r}")
    return escape(target)


def _picture(match, link):
    source = _address(match["src"], link)
    if source.startswith(REPO_FILES):
        raise ValueError(f"the site has no file for the picture {match['src']!r}")
    return f'<img src="{source}" alt="{escape(plain(match["alt"]))}">'


def _span(match, link, in_link):
    if match["char"]:
        return escape(match["char"], quote=False)
    if match["code"]:
        code = match["code"].replace("\n", " ")
        if code.strip() and code[0] == code[-1] == " ":
            code = code[1:-1]
        return f"<code>{escape(code, quote=False)}</code>"
    if match["src"]:
        return _picture(match, link)
    if match["href"]:
        return f'<a href="{_address(match["href"], link)}">{_spans(match["label"], link, True)}</a>'
    for tag in ("strong", "em"):
        if match[tag]:
            return f"<{tag}>{_spans(match[tag], link, in_link)}</{tag}>"
    if match["br"]:
        return "<br>\n"
    if match["star"] or (match["address"] and in_link):
        return match[0]
    raise ValueError(f"cannot convert this: {match.string[match.start() :][:40]!r}")


def _spans(text, link, in_link):
    html, at = [], 0
    for match in SPAN.finditer(text):
        html += [escape(text[at : match.start()], quote=False), _span(match, link, in_link)]
        at = match.end()
    return "".join(html) + escape(text[at:], quote=False)


def inline(text: str, link: Callable[[str], str]) -> str:
    """HTML of one line of Markdown. `link` turns an address of the text into one for the site."""
    return _spans(text, link, False)


def plain(text: str) -> str:
    """The words of one line of Markdown, not escaped. A picture gives its description."""
    html = re.sub(r'<img [^>]*alt="([^"]*)">', r"\1", inline(text, lambda href: href))
    return " ".join(unescape(re.sub(r"<[^>]+>", "", html)).split())


def _anchor(text, headings):
    """The same anchor GitHub makes, links from everywhere depend on it."""
    first = anchor = re.sub(r"[^\w\- ]", "", text.lower()).replace(" ", "-")
    used = {anchor for _, anchor, _ in headings}
    count = 0
    while anchor in used:
        count += 1
        anchor = f"{first}-{count}"
    return anchor


def _error(number, what):
    return ValueError(f"line {number}: {what}")


def _line(number, text, link):
    try:
        return inline(text, link)
    except ValueError as error:
        raise _error(number, error) from None


def _check(number, line):
    for pattern, what in UNKNOWN_BLOCKS:
        if pattern.match(line):
            raise _error(number, f"cannot convert {what}: {line[:40]!r}")


def _check_end(lines, at):
    """GitHub reads text right below a list, a quote or a table as a part of it, which is hardly meant."""
    if at < len(lines) and lines[at - 1][1].strip() and lines[at][1].strip():
        if not (BLOCK.match(lines[at][1]) or ITEM.match(lines[at][1])):
            raise _error(lines[at][0], "an empty line is missing above, or spaces at the start")


def _heading(lines, at, link, headings):
    number, line = lines[at]
    marks, text = HEADING.match(line).groups()
    if len(marks) == 1:
        raise _error(number, "a page has one title")
    html, words = _line(number, text, link), plain(text)
    anchor = _anchor(words, headings)
    headings.append((len(marks), anchor, words))
    return at + 1, f'<h{len(marks)} id="{escape(anchor)}">{html}</h{len(marks)}>'


def _code(lines, at, link, headings):
    number, line = lines[at]
    fence = FENCE.match(line)
    if not fence:
        raise _error(number, f"cannot convert the start of this code block: {line[:40]!r}")
    end = re.compile(rf"`{{{len(fence[1])},}} *$")
    close = next((i for i in range(at + 1, len(lines)) if end.match(lines[i][1])), None)
    if close is None:
        raise _error(number, "this code block has no end")
    language = f' class="language-{fence[2]}"' if fence[2] else ""
    code = escape("\n".join(line for _, line in lines[at + 1 : close]), quote=False)
    return close + 1, f'<pre tabindex="0"><code{language}>{code}</code></pre>'


def _quote(lines, at, link, headings):
    start = at
    while at < len(lines) and lines[at][1].startswith(">"):
        at += 1
    _check_end(lines, at)
    inside = [(number, re.sub(r"^> ?", "", line)) for number, line in lines[start:at]]
    return at, "\n".join(["<blockquote>", *_blocks(inside, link, headings), "</blockquote>"])


def _list(lines, at, link, headings):
    first = ITEM.match(lines[at][1])[1]
    tag = "ol" if first else "ul"
    start = f' start="{int(first)}"' if first and int(first) != 1 else ""
    items = []
    while at < len(lines) and (mark := ITEM.match(lines[at][1])) and bool(mark[1]) == bool(first):
        _check(*lines[at])
        width = mark.end()
        item = [(lines[at][0], lines[at][1][width:])]
        at += 1
        while at < len(lines) and (not lines[at][1].strip() or lines[at][1].startswith(" " * width)):
            item.append((lines[at][0], lines[at][1][width:]))
            at += 1
        _check_end(lines, at)
        blocks = _blocks(item, link, headings)
        if blocks[0].startswith("<p>") and all(block.startswith(("<ul", "<ol")) for block in blocks[1:]):
            blocks[0] = blocks[0].removeprefix("<p>").removesuffix("</p>")
        items.append("<li>" + "\n".join(blocks) + "</li>")
    return at, "\n".join([f"<{tag}{start}>", *items, f"</{tag}>"])


def _cells(number, line):
    ends = [match.start() for match in CELL_END.finditer(line.rstrip())]
    if len(ends) < 2 or ends[-1] != len(line.rstrip()) - 1:
        raise _error(number, "a line of a table starts and ends with |")
    return [line[a + 1 : b].strip().replace("\\|", "|") for a, b in zip(ends, ends[1:])]


def _cell(number, text, link):
    if text in MARKS:
        name, word = MARKS[text]
        return f'<td role="cell"><span class="{name}">{word}</span></td>'
    return f'<td role="cell">{_line(number, text, link)}</td>'


def _table(lines, at, link, headings):
    """Phones show the rows as blocks, and then only the roles still say that it is a table."""
    number, line = lines[at]
    names = _cells(number, line)
    if at + 1 == len(lines) or not RULE.match(lines[at + 1][1]) or len(_cells(*lines[at + 1])) != len(names):
        raise _error(number, "a table needs a second line such as |---|---| with as many columns")
    head = [f'<th scope="col" role="columnheader">{_line(number, name, link)}</th>' if name else '<td role="cell"></td>' for name in names]
    label = escape(headings[-1][2])
    html = [f'<div class="table" tabindex="0" role="region" aria-label="{label}">', '<table role="table">']
    html += [f'<thead role="rowgroup"><tr role="row">{"".join(head)}</tr></thead>', '<tbody role="rowgroup">']
    at += 2
    while at < len(lines) and lines[at][1].startswith("|"):
        number, line = lines[at]
        name, *cells = _cells(number, line)
        if len(cells) + 1 != len(names):
            raise _error(number, f"{len(cells) + 1} cells in a table with {len(names)} columns")
        row = "".join(_cell(number, cell, link) for cell in cells)
        html.append(f'<tr role="row"><th scope="row" role="rowheader">{_line(number, name, link)}</th>{row}</tr>')
        at += 1
    _check_end(lines, at)
    return at, "\n".join([*html, "</tbody>", "</table>", "</div>"])


def _paragraph(lines, at, link, headings):
    start = at
    while at < len(lines) and lines[at][1].strip() and (at == start or not BLOCK.match(lines[at][1].lstrip())):
        _check(lines[at][0], lines[at][1].lstrip())
        at += 1
    text = "\n".join(line.lstrip() for _, line in lines[start:at]).rstrip()
    return at, f"<p>{_line(lines[start][0], text, link)}</p>"


def _blocks(lines, link, headings):
    """`lines` are pairs of number and text. New headings are added to `headings`, the title is its first."""
    kinds = ((HEADING, _heading), (re.compile("```"), _code), (re.compile(">"), _quote), (ITEM, _list), (re.compile(r"\|"), _table))
    html, at = [], 0
    while at < len(lines):
        if not lines[at][1].strip():
            at += 1
            continue
        _check(*lines[at])
        block = next((block for pattern, block in kinds if pattern.match(lines[at][1])), _paragraph)
        at, text = block(lines, at, link, headings)
        html.append(text)
    return html


def convert(text: str, link: Callable[[str], str]) -> Page:
    """The page of a Markdown file that starts with its title. `headings` are those below the title."""
    lines = list(enumerate(text.replace("\r\n", "\n").split("\n"), 1))
    while lines and not lines[0][1].strip():
        lines.pop(0)
    title = HEADING.match(lines[0][1]) if lines else None
    if not title or title[1] != "#":
        raise _error(lines[0][0] if lines else 1, "the page has to start with its title, such as '# Title'")
    _line(lines[0][0], title[2], link)
    words = plain(title[2])
    headings = [(1, _anchor(words, []), words)]
    body = "\n".join(_blocks(lines[1:], link, headings))
    return Page(words, body, tuple(headings[1:]))


def site_link(page: str) -> Callable[[str], str]:
    """Links of the files in docs/ for the site. They are relative, the site may live below a path."""
    if page not in SITE and not re.fullmatch(r"plugins/[a-z0-9-]+/", page):
        raise ValueError(f"the site has no page {page!r}")
    home = "../" * page.count("/")

    def link(href):
        if href.startswith(("#", "https://")):
            return href
        path, _, anchor = href.partition("#")
        if ":" in path or path.startswith("/"):
            raise ValueError(f"neither https nor a file of the repository: {href!r}")
        file = path if path in ("README.md", *GUIDES) else posixpath.normpath(posixpath.join(DOCS, path))
        if file == "README.md":
            if anchor not in README:
                raise ValueError(f"no page of the site stands for {href!r}")
            return home + README[anchor] or "./"
        if file.startswith(".."):
            raise ValueError(f"outside of the repository: {href!r}")
        target = home + GUIDES[file] if file in GUIDES else REPO_FILES + file
        return f"{target}#{anchor}" if anchor else target

    return link
