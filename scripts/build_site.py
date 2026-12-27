#!/usr/bin/env python3
"""Builds the website from docs/site, docs/PLUGINS.md, docs/ADVANCED.md, README.md and the code of the plugins.

    python3 scripts/build_site.py --out target/site --url https://phencord.com/ --release latest.json

latest.json is https://api.github.com/repos/aerosstube/phencord/releases/latest. The pages link to each other with relative addresses, so the result also opens from a folder.
"""

import argparse
import json
import re
import shutil
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from datetime import date
from html import escape, unescape
from pathlib import Path
from urllib.parse import urlsplit

import readme_buttons
import release_notes
import site_cord as cord
import site_markdown as markdown
import site_plugins
from site_pictures import compare, figure, image, live, shot
from site_themes import SHOWN, THEMES, WITH_WALLPAPER

ROOT = Path(__file__).resolve().parent.parent
SITE = "docs/site"
GITHUB = f"https://github.com/{release_notes.REPO}"
DOWNLOAD = f"{GITHUB}/releases/latest/download/"
# Files that go to the site as they are.
FILES = {
    **{f"{SITE}/{name}": name for name in ("style.css", "site.js", "new-year.css", "new-year.js", "snow.js", "bird.js", "indexnow.txt")},
    "assets/phencord.svg": "media/phencord.svg",
    "assets/phencord-128.png": "media/phencord-128.png",
    "assets/phencord-logo.svg": "media/phencord-logo.svg",
}
LIVING_BIRD = '<script type="module" src="/bird.js"></script>\n'
ICON = "assets/phencord.ico"
SYSTEMS = {"windows": "Windows", "apple": "Apple Silicon Mac", "intel": "Intel Mac", "linux": "Linux"}
STATES = {"yes": "Works", "part": "Partly works", "no": "Does not work"}
# Nobody has tried an Intel Mac yet, so its marks promise less.
UNTRIED = {"intel": {"yes": "Should work", "part": "Should work in part"}}
UNTRIED_NOTE = "not tried yet"
# What works besides plugins, by system.
THEMES_WORK = ("windows", "apple", "linux")
WALLPAPERS_WORK = ("windows", "apple")
WALLPAPERS = (30, 60, 72)
# Plugins that a picture shows at work: the file, how wide it is shown and its text.
PICTURES = {
    "show-hidden-channels": ("channels", "list", "The channel list of Discord Phoenix with ShowHiddenChannels. Two text channels and a voice channel have a lock and the name No Access"),
    "who-reacted": ("discord-phoenix-with-phencord", "wide", "WhoReacted in Discord Phoenix. The names Mia, Leo and Nora appear next to each reaction"),
}
# The size of the channel list and where the hidden channels are in it.
CHANNELS, HIDDEN = (302, 645), (156, 366, 546)
PAGES = ("home", "install", "plugins", "themes", "wallpapers", "vencord", "phoenix", "manual", "404")
CALL = re.compile(r"\{\{([\w-]+)((?:[^{}]|\{\w+\})*)\}\}")
ADDRESS = re.compile(r'\b(href|src|srcset)="([^"]*)"')


@dataclass(frozen=True)
class Page:
    path: str
    title: str
    description: str
    body: str
    sources: tuple[str, ...]
    data: tuple[dict, ...] = ()
    image: str = "social.jpg"


@dataclass(frozen=True)
class Release:
    """What the pages say about the files people download. Without the answer of GitHub it is only the version."""

    version: str
    day: str = ""
    sizes: tuple[tuple[str, int], ...] = ()

    def size(self, file):
        """In millions of bytes. A release without a file that the pages offer is not one to publish."""
        if not self.sizes:
            return 0
        sizes = dict(self.sizes)
        if file not in sizes:
            raise ValueError(f"the release {self.version} has no file {file}")
        return max(round(sizes[file] / 1e6), 1)


def read_release(text):
    answer = json.loads(text)
    day = date.fromisoformat(answer["published_at"][:10])
    sizes = tuple((asset["name"], asset["size"]) for asset in answer["assets"])
    if not sizes:
        raise ValueError(f"the release {answer['tag_name']} has no files")
    return Release(answer["tag_name"].removeprefix("v"), f"{day:%B} {day.day}, {day.year}", sizes)


def fill(text, parts):
    """`{{name a | b}}` becomes what `parts[name]` returns for "a" and "b", or its text. Values are not read again."""

    def part(match):
        value = parts[match[1]]
        if not callable(value):
            return str(value)
        given = [word.strip().replace("{github}", GITHUB) for word in match[2].split("|")]
        return value(*(given if match[2].strip() else ()))

    return CALL.sub(part, text)


def read_page(name):
    """A file in docs/site/pages: lines `name: value`, an empty line, then the body."""
    head, _, body = (ROOT / SITE / "pages" / f"{name}.html").read_text(encoding="utf-8").partition("\n\n")
    return dict(re.findall(r"^(\w+): ?(.*)$", head, re.MULTILINE)), body


def picture_of(plugin):
    """The plugin at work. The names in the channel list are small, so its picture is a cutout, and a cord leads from the hidden channels to the caption."""
    if plugin.slug not in PICTURES:
        return live(plugin.slug)
    name, width, alt = PICTURES[plugin.slug]
    if name != "channels":
        return f'<section class="part">{shot(name, alt, width)}</section>'
    picture = image(name, alt, width) + cord.pointer(HIDDEN, CHANNELS)
    return f'<figure class="part channels">{cord.held(picture)}<figcaption>The rows named No&nbsp;Access are channels you cannot open.</figcaption></figure>'


def choice(kind, options, legend, color, caption=""):
    """Spools above pictures of one window, one is shown. `options` are file, label, what the button shows and the text of the picture."""
    said = f'<p class="said-by">{caption}</p>' if caption else ""
    # The first one is shown, so the others wait behind it.
    pictures = "".join(image(name, alt, "stack", ' fetchpriority="low"' if i else "") for i, (name, _, _, alt) in enumerate(options))
    buttons = "".join(
        f'<label><input type="radio" name="{kind}"{" checked" if i == 0 else ""}><span>{escape(label)}</span>{art}</label>'
        for i, (_, label, art, _) in enumerate(options)
    )
    return (
        f'<fieldset class="choice"><legend>{legend}</legend>{said}<div class="spools" style="--all:{len(options)}">{buttons}</div>'
        f'{cord.held(f"""<div class="stack">{pictures}</div>""", color)}</fieldset>'
    )


def themes(kind, shown, color):
    options = [(theme.picture, theme.name.removesuffix(" Dark"), cord.spool(theme.colors), picture_words(theme)) for theme in shown]
    return choice(kind, options, "Theme shown in the picture", color)


def picture_words(theme, mode=""):
    return f"Discord Phoenix with the {theme.name} theme{mode and f' in {mode} mode'}"


def other_themes(theme, shown):
    return "".join(f'<li><a href="/{other.path}">{cord.spool(other.colors)}<span>{other.name}</span></a></li>' for other in shown if other != theme)


def theme_rows():
    cell = '<td role="cell">{}</td>'.format
    return "".join(
        '<tr role="row"><th scope="row" role="rowheader">'
        + (f'<a href="/{theme.path}">{theme.name}</a>' if theme.colors else theme.name)
        + "</th>" + cell(f'<a href="{theme.home}">{theme.author}</a>') + cell(f"<code>{theme.file}</code>") + "</tr>\n"
        for theme in THEMES
    )


def theme_page(theme, parts):
    """What the theme looks like and how to use it, for people who search for it by name."""
    values = {
        **parts,
        "name": theme.name,
        "words": theme.words,
        "picture": shot(theme.picture, picture_words(theme), color="rose").replace(' loading="lazy"', ' fetchpriority="high"', 1),
        "author": theme.author,
        "home": theme.home,
        "file": theme.file,
        "others": other_themes(theme, SHOWN),
    }
    title = f"{theme.name} theme for Discord Phoenix - Phencord"
    description = f"See {theme.name} in a real Discord Phoenix window. Built into Phencord, so you can turn it on in settings without downloading a file."
    body = fill((ROOT / SITE / "pages/theme.html").read_text(encoding="utf-8"), values)
    trails = (trail(("Themes", "themes/"), (theme.name, theme.path)),)
    return Page(theme.path, title, description, body, ("docs/site/pages/theme.html",), trails, "social-themes.jpg")


def wallpaper_theme_page(theme, parts):
    values = {
        **parts,
        "name": theme.name,
        "words": theme.words,
        "other-mode": theme.other_mode,
        "follows": theme.follows,
        "more": f"<p>{theme.more}</p>" if theme.more else "",
        "picture": shot(theme.picture, picture_words(theme), color="coral").replace(' loading="lazy"', ' fetchpriority="high"', 1),
        "other-side": shot(f"{theme.picture}-{theme.other_mode}", picture_words(theme, theme.other_mode), "half", "lilac"),
        "others": other_themes(theme, WITH_WALLPAPER),
    }
    title = f"{theme.name} theme for Discord Phoenix - Phencord"
    description = f"{theme.words.partition('.')[0]}. A dark and light wallpaper theme in Phencord, the mod for Discord Phoenix."
    body = fill((ROOT / SITE / "pages/theme-wallpaper.html").read_text(encoding="utf-8"), values)
    trails = (trail(("Themes", "themes/"), (theme.name, theme.path)),)
    return Page(theme.path, title, description, body, ("docs/site/pages/theme-wallpaper.html",), trails, "social-themes.jpg")


def wallpapers():
    """The more solid Discord is, the more of the spool is gray."""
    options = []
    for solid in WALLPAPERS:
        colors = [cord.dye(0.3 + 0.06 * i) if i * 10 >= solid else "#4a5056" for i in range(10)]
        alt = f"A chat in Discord Phoenix with a mountain sunset behind it, with How much the window hides at {solid}%"
        options.append((f"wallpaper-{solid}", f"{solid}%", cord.spool(colors), alt))
    return choice("wallpaper", options, "How much the window hides shown in the picture", "lilac", "How much the window hides")


# The hole is for the loop of the tag, style.css shows it where there is one.
CARD = '<svg aria-hidden="true"><use href="#card"/><use class="hole" href="#card-hole"/></svg>'


def card(label, address, extra="", art=CARD):
    return f'<a class="card" href="{address}"{extra}>{art}<b>{label}</b></a>'


def get(place=""):
    """The main button. site.js puts the name of the visitor's system and its file into it."""
    files = {file: name for name, file in (("windows", "PhencordInstaller-windows-x86_64.exe"), ("macos", "PhencordInstaller-macos-universal.dmg"), ("linux", "PhencordInstaller-linux-x86_64"))}
    known = {file for _, file in release_notes.INSTALLERS}
    if missing := files.keys() - known:
        raise ValueError(f"no such installer: {sorted(missing)}")
    return card("Get the installer", "/install/#files", "".join(f' data-{name}="{DOWNLOAD}{file}"' for file, name in files.items()), cord.leaving_card() if place == "hero" else CARD)


def tag(label, address):
    return f'<a class="tag" href="{address}"><svg class="behind" aria-hidden="true"><use href="#tag-behind"/></svg><svg aria-hidden="true"><use href="#tag"/></svg><span>{label}</span></a>'


def installer(label, file, words, release):
    """A file to download, for whom it is and how large."""
    if file not in {name for _, name in release_notes.INSTALLERS}:
        raise ValueError(f"no such installer: {file}")
    size = f" {release.size(file)} MB." if release.sizes else ""
    return f"<li>{card(label, DOWNLOAD + file)}<p>{words}{size}</p></li>"


def release_facts(release):
    """The line under the files. The checksums are a file of the release as well."""
    if not release.sizes:
        return f"Version {release.version}."
    release.size("checksums.sha256")
    return f'Version {release.version}, released on {release.day}. <a href="{DOWNLOAD}checksums.sha256">checksums.sha256</a> has the checksum of every file.'


def one_file(release):
    """How large the file is that people download first."""
    sizes = sorted(release.size(file) for _, file in release_notes.INSTALLERS[:3])
    if not sizes[-1]:
        return "One small file."
    return f"One file of {sizes[0]} MB." if sizes[0] == sizes[-1] else f"One file of {sizes[0]} to {sizes[-1]} MB."


def window(name, alt):
    """The bar is the one a Mac draws, measured in a picture of the program. Its three buttons are a picture and do nothing."""
    lights = "".join(f'<circle cx="{x}" cy="7" r="7" fill="{color}"/>' for x, color in ((7, "#ff5c5f"), (30, "#fac800"), (53, "#34c759")))
    return f'<div class="window"><p><svg width="60" height="14" viewBox="0 0 60 14" aria-hidden="true">{lights}</svg>Phencord Installer</p>{image(name, alt, "half")}</div>'


def anchor(heading):
    return re.sub(r"[^\w\- ]", "", heading.lower()).replace(" ", "-")


def breakable(name):
    """A long name breaks between its words."""
    return site_plugins.WORDS.sub("<wbr>", escape(name))


def neighbors_of(plugin, plugins):
    """The other plugins of the group, each with its star."""
    others = [(i, other) for i, other in enumerate(plugins) if other.group == plugin.group and other != plugin]
    return "".join(f'<li><a href="/plugins/{other.slug}/">{cord.star(other.slug, i, len(plugins))}<span>{breakable(other.name)}</span></a></li>' for i, other in others)


def by_group(plugins):
    groups = {}
    for plugin in plugins:
        groups.setdefault(plugin.group, []).append(plugin)
    return groups


def word(system, state):
    return UNTRIED.get(system, {}).get(state, STATES[state])


def head_of(system):
    """The name of a system in a table."""
    return SYSTEMS[system] + (f' <span class="note">{UNTRIED_NOTE}</span>' if system in UNTRIED else "")


def mark(system, state):
    """A cell of the list. Phones show the name of the system next to it."""
    note = f' data-note="{UNTRIED_NOTE}"' if system in UNTRIED and state != "no" else ""
    return f'<td role="cell" data-system="{SYSTEMS[system]}"{note}><span class="{state}"><span class="said">{word(system, state)}</span></span></td>'


def legend():
    return '<p class="legend">' + " ".join(f'<span class="{state}">{text}</span>' for state, text in STATES.items()) + "</p>"


def groups(plugins):
    """Links to the parts of the list. site.js counts anew when somebody filters it."""
    return " ".join(f'<a href="#{anchor(group)}">{escape(group)} <span>{len(members)}</span></a>' for group, members in by_group(plugins).items())


def plugin_list(plugins, link):
    """Every group is a table, each row starts with the star of the plugin. The roles stay when style.css makes blocks of it."""
    order = {plugin.name: i for i, plugin in enumerate(plugins)}
    heads = "".join(f'<th scope="col" role="columnheader">{head_of(system)}</th>' for system in SYSTEMS)
    tables = []
    for group, members in by_group(plugins).items():
        rows = []
        for plugin in members:
            limits = f' <span class="soft">{markdown.inline(plugin.limits, link)}</span>' if plugin.limits else ""
            works = " ".join(system for system, state in plugin.marks.items() if state != "no")
            marks = "".join(mark(system, state) for system, state in plugin.marks.items())
            rows.append(
                f'<tr role="row" data-works="{works}"><th scope="row" role="rowheader"><span>{cord.star(plugin.slug, order[plugin.name], len(plugins))}'
                f'<a href="/plugins/{plugin.slug}/">{escape(plugin.name)}</a></span></th>'
                f'<td role="cell">{markdown.inline(plugin.does, link)}{limits}</td>{marks}</tr>'
            )
        tables.append(
            f'<table id="{anchor(group)}" role="table"><caption><h2>{escape(group)}</h2></caption><thead role="rowgroup"><tr role="row">'
            f'<th scope="col" role="columnheader">Plugin</th><th scope="col" role="columnheader">What it does</th>{heads}</tr></thead>'
            f'<tbody role="rowgroup">{"".join(rows)}</tbody></table>'
        )
    return "\n".join(tables)


def where(totals):
    rows = []
    for system in SYSTEMS:
        states = [(what, "yes" if system in works else "no") for what, works in (("Themes", THEMES_WORK), ("Wallpaper", WALLPAPERS_WORK))]
        cells = "".join(f'<td role="cell" data-what="{what}"><span class="{state}">{word(system, state)}</span></td>' for what, state in states)
        rows.append(
            f'<tr role="row"><th scope="row" role="rowheader">{head_of(system)}</th><td role="cell"><div><b>{totals[system]}</b>'
            f'{cord.thread(totals[system], totals["all"])}</div></td>{cells}</tr>'
        )
    names = "".join(f'<th scope="col" role="columnheader">{name}</th>' for name in ("System", "Plugins that work, fully or partly", "Themes", "Wallpaper"))
    return (
        f'<table class="where" role="table"><thead role="rowgroup"><tr role="row">{names}</tr></thead>'
        f'<tbody role="rowgroup">{"".join(rows)}</tbody></table>'
    )


def in_a_row(words):
    """`a`, `a and b` or `a, b and c`."""
    return " and ".join(part for part in (", ".join(words[:-1]), words[-1]) if part)


def settings_of(plugin):
    """What people can set, and what Discord shows as well although it does nothing."""
    text = lambda words: escape(words, quote=False)
    rows = []
    for setting in plugin.settings:
        about = f'<span class="soft">{text(setting.about)}</span>' if setting.about else ""
        others = ", ".join(choice for choice in setting.choices if choice != setting.default)
        choices = f'<span class="soft">Other choices: {text(others)}</span>' if others else ""
        rows.append(f"<div><dt>{text(setting.label)}{about}</dt><dd>{text(setting.default)}{choices}</dd></div>")
    silent = ""
    if plugin.silent:
        verb = "They do" if len(plugin.silent) > 1 else "It does"
        silent = f'<p class="soft">Discord also shows {text(in_a_row(plugin.silent))}. {verb} nothing yet.</p>'
    if not rows:
        return f"<h2>Settings</h2>{silent}" if silent else ""
    shown = "Each one is shown with its default value." if len(rows) > 1 else "Shown with its default value."
    return f'<h2>Settings</h2><p class="soft">{shown}</p><dl class="settings{" one" if len(rows) == 1 else ""}">{"".join(rows)}</dl>{silent}'


def systems_of(plugin):
    """Where a plugin works, in the words of a sentence."""
    on = {system for system, state in plugin.marks.items() if state != "no"}
    mac = {("apple", "intel"): "macOS", ("apple",): "Macs with Apple Silicon", ("intel",): "Intel Macs"}.get(tuple(sorted(on & {"apple", "intel"})))
    return in_a_row([name for name in ("windows" in on and "Windows", mac, "linux" in on and "Linux") if name])


def limits_of_powers(plugin):
    """What the list of permissions leaves open."""
    if plugin.is_native:
        return "It is native code inside Discord, like Phencord itself."
    # The host has one list of websites for all plugins that may ask the internet.
    web = ", except reach other websites from Phencord's fixed list" if "HttpFetch" in site_plugins.read_code(ROOT / plugin.source) else ""
    return f"It runs in a WebAssembly sandbox and can do nothing beyond this list{web}. It cannot open the files on your computer."


def plugin_page(plugin, plugins, parts):
    link = markdown.site_link(f"plugins/{plugin.slug}/")
    name = escape(plugin.name)
    if plugin.is_on:
        how = f"{name} is on by default. You can find it in Discord under <b>User Settings &gt; Phencord Settings &gt; Plugins</b>."
    else:
        how = f"Install Phencord, then open <b>User Settings &gt; Phencord Settings &gt; Plugins</b> in Discord, look for <b>{name}</b> and flip its switch."
    start = "You can turn it on or off without restarting Discord."
    if plugin.needs_restart:
        start = "Discord has to restart after you turn it on or off, and Phencord tells you so."
    hosts = [f"Connect to {', '.join(plugin.hosts)}"] if plugin.hosts else []
    marks = "".join(f'<li><b>{SYSTEMS[system]}</b> <span class="{state}">{word(system, state)}</span></li>' for system, state in plugin.marks.items())
    values = {
        **parts,
        "name": name,
        "heading": breakable(plugin.name),
        "group": escape(plugin.group),
        "group-anchor": anchor(plugin.group),
        "does": markdown.inline(plugin.does, link),
        "limits": f'<p class="soft">{markdown.inline(plugin.limits, link)}</p>' if plugin.limits else "",
        "marks": marks,
        "picture": picture_of(plugin),
        "knot": cord.knot(plugin.slug, plugins.index(plugin), len(plugins)),
        "how": how,
        "start": start,
        "settings": settings_of(plugin),
        "powers": "".join(f"<li>{escape(power, quote=False)}</li>" for power in (*plugin.powers, *hosts)),
        "limits-of-powers": limits_of_powers(plugin),
        "source": plugin.source,
        "neighbors": neighbors_of(plugin, plugins),
    }
    title = f"{plugin.words} for Discord Phoenix - Phencord"
    does, tail = markdown.plain(plugin.does), f" A Phencord plugin for Discord Phoenix on {systems_of(plugin)}."
    # Search engines cut what is longer than about 160 letters.
    choices = (markdown.plain(f"{plugin.does} {plugin.limits}").strip() + tail, does + tail, f"{does} A plugin for Discord Phoenix.", does)
    description = next((words for words in choices if len(words) <= 160), does)
    body = fill((ROOT / SITE / "pages/plugin.html").read_text(encoding="utf-8"), values)
    return Page(f"plugins/{plugin.slug}/", title, description, body, (f"{plugin.source}/",), (trail(("Plugins", "plugins/"), (plugin.name, f"plugins/{plugin.slug}/")),))


ROW = re.compile(r"<li><strong>(.+?)</strong> *(.+?)</li>")


def folded(html):
    """A list whose items start with bold words becomes rows that unfold. The words name the row, and a sentence that begins
    with them keeps them. The first row is open. Rows about systems are all open, site.js closes those of the others."""
    names = [name for name, _ in ROW.findall(html)]
    if not names or "<li>" in ROW.sub("", html):
        raise ValueError("every item of a list that unfolds has to start with bold words")
    systems = {"Windows": "windows", "macOS": "macos", "Linux": "linux"}

    def row(match):
        name, words = match[1], match[2]
        text = words if name.endswith(".") else f"<strong>{name}</strong> {words}"
        which = f' data-system="{systems[name]}" open' if name in systems else " open" if name == names[0] else ""
        return f'<details{which}><summary>{name.removesuffix(".")}</summary><p>{text}</p></details>'

    return ROW.sub(row, html).replace("<ul>", '<div class="folds">').replace("</ul>", "</div>")


def section(text, heading):
    """The Markdown below a heading, up to the next one of the same weight."""
    start = re.search(rf"^(#+) {re.escape(heading)}$", text, re.MULTILINE)
    if not start:
        raise ValueError(f"no heading {heading!r}")
    return re.split(rf"^#{{1,{len(start[1])}}} ", text[start.end() :], maxsplit=1, flags=re.MULTILINE)[0]


def trail(*steps):
    """Where a page stands, for search engines."""
    items = [{"@type": "ListItem", "position": i, "name": name, "item": path} for i, (name, path) in enumerate((("Phencord", ""), *steps), 1)]
    return {"@type": "BreadcrumbList", "itemListElement": items}


def questions_of(body):
    """The questions a page answers, the way it shows them."""
    found = re.findall(r"<h3[^>]*>(.*?)</h3>\s*<p>(.*?)</p>", body.partition('class="part questions"')[2].partition("</section>")[0], re.DOTALL)
    text = lambda html: " ".join(unescape(re.sub(r"<[^>]+>", "", html)).split())
    return {"@type": "FAQPage", "mainEntity": [{"@type": "Question", "name": text(q), "acceptedAnswer": {"@type": "Answer", "text": text(a)}} for q, a in found]}


def program(version, description):
    return {
        "@type": "SoftwareApplication",
        "name": "Phencord",
        "description": description,
        "applicationCategory": "UtilitiesApplication",
        "operatingSystem": "Windows, macOS, Linux",
        "softwareVersion": version,
        "url": "",
        "image": "media/social.jpg",
        "downloadUrl": f"{GITHUB}/releases/latest",
        "license": "https://opensource.org/license/mit",
        "isAccessibleForFree": True,
        "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
        "sameAs": [GITHUB],
    }


def pages(release=None):
    """All pages, with addresses that start at the root of the site."""
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]
    release = release or Release(cargo["package"]["version"])
    plugins, totals = site_plugins.read_plugins(ROOT), site_plugins.read_totals(ROOT)
    readme, advanced = ((ROOT / path).read_text(encoding="utf-8") for path in ("README.md", "docs/ADVANCED.md"))
    manual = markdown.convert(advanced, markdown.site_link("manual/"))
    known = {plugin.slug: plugin for plugin in plugins}
    order = {plugin.name: i for i, plugin in enumerate(plugins)}

    def readme_part(path):
        def part(heading, words="", others=""):
            """A page has its parts in another order, so `words` such as "above" become `others`."""
            link, text = markdown.site_link(path), section(readme, heading)
            if words not in text:
                raise ValueError(f"README.md does not say {words!r} below {heading!r}")
            return markdown.convert(f"# {heading}\n{text.replace(words, others)}", lambda href: link(f"README.md{href}" if href[0] == "#" else href)).body

        return part

    def known_plugin(slug, words):
        plugin = known[slug]
        return f'<li>{cord.star(slug, order[plugin.name], len(plugins))}<p><a href="/plugins/{slug}/">{escape(plugin.name)}</a> {words}</p></li>'

    parts = {
        **totals,
        "github": GITHUB,
        "counted": len(plugins),
        "phoenix-version": cargo["metadata"]["phencord"]["phoenix_version"],
        "phoenix": (ROOT / SITE / "phoenix.svg").read_text(encoding="utf-8") + cord.pin(),
        "cord-down": cord.cord_down(),
        "torn": cord.torn(),
        "dyes": escape(json.dumps(cord.dyes(), separators=(",", ":"))),
        "version": release.version,
        "release": release_facts(release),
        "one-file": one_file(release),
        "get": get,
        "tag": tag,
        "file": lambda *given: installer(*given, release),
        "shot": shot,
        "figure": figure,
        "compare": compare,
        "wallpaper-themes": themes("theme", WITH_WALLPAPER, "coral"),
        "wallpaper-theme-links": in_a_row([f'<a href="/{theme.path}">{theme.name}</a>' for theme in WITH_WALLPAPER]),
        "color-themes": themes("colors", SHOWN, "rose"),
        "theme-rows": theme_rows(),
        "wallpapers": wallpapers(),
        "window": window,
        "where": where(totals),
        "known": known_plugin,
        "legend": legend(),
        "groups": groups(plugins),
        "system-choices": "".join(f'<label><input type="radio" name="system" value="{system}">{name}</label>' for system, name in SYSTEMS.items()),
        "plugin-list": plugin_list(plugins, markdown.site_link("plugins/")),
        "manual": manual.body.partition("</ul>")[2],
        "manual-title": escape(manual.title),
        "manual-contents": "".join(f'<a href="#{name}">{escape(text)}</a>' for level, name, text in manual.headings if level == 2),
    }
    made = []
    for name in PAGES:
        path = {"home": "", "404": "404.html"}.get(name, f"{name}/")
        head, body = read_page(name)
        readme_here = readme_part(path.removesuffix("404.html"))
        body = fill(body, {**parts, "readme": readme_here, "folded": lambda *given, part=readme_here: folded(part(*given))})
        if name in ("themes", "wallpapers"):
            # The first picture is on the first screen, so it is not one to load later.
            body = body.replace(' loading="lazy"', ' fetchpriority="high"', 1)
        title, description = (fill(head[key], parts) for key in ("title", "description"))
        data = [trail((title.partition(" - ")[0], path))] if path else [program(release.version, description)]
        if name in ("vencord", "phoenix"):
            data.append(questions_of(body))
        made.append(Page(path, title, description, body, tuple(head["sources"].split()), tuple(data), head.get("image", Page.image)))
    made += [wallpaper_theme_page(theme, parts) for theme in WITH_WALLPAPER] + [theme_page(theme, parts) for theme in SHOWN]
    return made + [plugin_page(plugin, plugins, parts) for plugin in plugins]


def absolute(value, url):
    """Structured data names pages and pictures with their whole address."""
    if isinstance(value, dict):
        return {key: url + item if key in ("item", "url", "image") else absolute(item, url) for key, item in value.items()}
    return [absolute(item, url) for item in value] if isinstance(value, list) else value


def head(page, url, proofs):
    address = url + page.path
    lines = [f'<link rel="canonical" href="{address}">'] if page.path != "404.html" else ['<meta name="robots" content="noindex">']
    title, description = page.title.removesuffix(" - Phencord"), page.description
    lines += [f'<meta name="{name}" content="{escape(content)}">' for name, content in proofs if content and not page.path]
    lines += [f'<meta property="og:{name}" content="{escape(content)}">' for name, content in (("type", "website"), ("site_name", "Phencord"), ("title", title), ("description", description), ("url", address), ("image", f"{url}media/{page.image}"), ("image:width", "1280"), ("image:height", "640"))]
    lines.append('<meta name="twitter:card" content="summary_large_image">')
    data = {"@context": "https://schema.org", "@graph": [absolute(item, url) for item in page.data]}
    # With "<!--" and "<script" inside, a browser would not see the end of the script.
    lines.append(f'<script type="application/ld+json">{json.dumps(data, ensure_ascii=False).replace("<", "\\u003c")}</script>')
    return "\n".join(lines)


def relative(html, page, url):
    """Addresses that start with / become relative to the page. A missing page is shown at any address, so its links are whole."""
    home = urlsplit(url).path if page.path == "404.html" else "../" * page.path.count("/")

    def address(match):
        name, value = match.groups()
        fixed = [home + part[1:] or "./" if part.startswith("/") else part for part in value.split(", ")]
        return f'{name}="{", ".join(fixed)}"'

    return ADDRESS.sub(address, html)


def git_log():
    """The newest commit comes first. Without the history of the repository this is empty."""
    command = ["git", "log", "--format=day %cs", "--name-only", "--no-merges", "--", "docs", "plugins", "README.md"]
    return subprocess.run(command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8").stdout


def last_changes(log):
    """The day each file was changed last."""
    days, day = {}, ""
    for line in log.splitlines():
        if line.startswith("day "):
            day = line[4:]
        elif line:
            days.setdefault(line, day)
    return days


def sitemap(made, url, days):
    entries = []
    for page in made:
        if page.path != "404.html":
            dates = [day for path, day in days.items() if path.startswith(page.sources)]
            entries.append(f"<url><loc>{url}{page.path}</loc>{f'<lastmod>{max(dates)}</lastmod>' if dates else ''}</url>")
    return '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n' + "\n".join(entries) + "\n</urlset>\n"


def small_icon(data, sizes=(16, 32, 48)):
    """An .ico with the pictures that browsers and search results show, the large ones are for programs."""
    entries = [data[6 + 16 * i : 22 + 16 * i] for i in range(int.from_bytes(data[4:6], "little"))]
    kept = [entry for entry in entries if entry[0] in sizes]
    if len(kept) != len(sizes):
        raise ValueError(f"the icon has no pictures of {sizes} pixels")
    head, body, start = data[:4] + len(kept).to_bytes(2, "little"), b"", 6 + 16 * len(kept)
    for entry in kept:
        length, at = (int.from_bytes(entry[i : i + 4], "little") for i in (8, 12))
        head += entry[:12] + (start + len(body)).to_bytes(4, "little")
        body += data[at : at + length]
    return head + body


def build(url, proofs=(), release=None, bird_wasm=None):
    """The files of the site as path: text, bytes or the file to copy."""
    layout = (ROOT / SITE / "layout.html").read_text(encoding="utf-8")
    materials = cord.gradients() + (ROOT / SITE / "materials.svg").read_text(encoding="utf-8") + cord.card() + cord.tag() + cord.corners()
    files = {target: ROOT / source for source, target in FILES.items()} | {"favicon.ico": small_icon((ROOT / ICON).read_bytes())}
    if bird_wasm is not None:
        wasm = Path(bird_wasm)
        if not wasm.is_file() or wasm.read_bytes()[:4] != b"\x00asm":
            raise ValueError(f"--bird-wasm is not a valid WebAssembly module: {wasm}")
        files["bird.wasm"] = wasm
    made = pages(release)
    for page in made:
        parts = {"title": escape(page.title), "description": escape(page.description), "head": head(page, url, proofs), "materials": materials, "github": GITHUB, "body": page.body}
        html = fill(layout, parts).replace(f'<a href="/{page.path}">', f'<a href="/{page.path}" aria-current="page">')
        if bird_wasm is None:
            # Without its program the bird stays a drawing, and nobody has to ask for it.
            html = html.replace(LIVING_BIRD, "")
        files[page.path if page.path.endswith(".html") else f"{page.path}index.html"] = relative(html, page, url)
    # Only the pictures that a page or style.css names.
    used = set(re.findall(r"media/([\w-]+\.(?:webp|jpg))", "".join(text for text in files.values() if isinstance(text, str)) + (ROOT / SITE / "style.css").read_text(encoding="utf-8")))
    files |= {f"media/{name}": path for name in sorted(used) if (path := ROOT / SITE / "media" / name).exists()}
    files |= {f"media/new-year/{path.name}": path for path in sorted((ROOT / SITE / "media/new-year").glob("*.webp"))}
    files["sitemap.xml"] = sitemap(made, url, last_changes(git_log()))
    files["robots.txt"] = f"User-agent: *\nAllow: /\n\nSitemap: {url}sitemap.xml\n"
    return files


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--out", required=True, type=Path, help="folder for the site, it is emptied first")
    args.add_argument("--url", default="https://phencord.com/", help="address of the first page")
    args.add_argument("--google", default="", help="code that proves to Google who owns the site")
    args.add_argument("--bing", default="", help="the same for Bing")
    args.add_argument("--release", type=Path, help="what GitHub says about the newest release, for the sizes and the day")
    args.add_argument("--bird-wasm", type=Path, help="compiled phencord-site-bird WebAssembly file; omit for static pictures only")
    args = args.parse_args()
    if not re.fullmatch(r"https://[\w.-]+/(?:[\w.-]+/)*", args.url):
        sys.exit(f"--url has to start with https:// and end with /: {args.url}")

    release = read_release(args.release.read_text(encoding="utf-8")) if args.release else None
    for name, what in (readme_buttons.stale(release) if release else {}).items():
        print(f"::warning file={name}::{what}")
    files = build(args.url, (("google-site-verification", args.google), ("msvalidate.01", args.bing)), release, args.bird_wasm)
    if args.out.exists():
        shutil.rmtree(args.out)
    for path, content in files.items():
        target = args.out / path
        target.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, Path):
            shutil.copyfile(content, target)
        elif isinstance(content, bytes):
            target.write_bytes(content)
        else:
            target.write_text(content, encoding="utf-8")
    print(f"{sum(path.endswith('.html') for path in files)} pages, {len(files)} files in {args.out}")


if __name__ == "__main__":
    main()
