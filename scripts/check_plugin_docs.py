#!/usr/bin/env python3
"""The list of plugins people read has to match the plugins that are built.

Every plugin in plugins/wasm and the native FakeNitro have one row in docs/PLUGINS.md,
under the name the Plugins page shows, and every "N built-in plugins" is the right number.
Its card on that page says the same as the row, only without the small print.
The numbers for each system are the count of the rows that work there, fully or in part. A plugin
that works on no system does not belong into the program. One that asks for something Phencord does
not get from Discord on a system cannot work there fully.
A way through the settings starts with the heading that Discord's sidebar shows.
"""

import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIST = "docs/PLUGINS.md"
COUNTED = ("README.md", LIST, "AGENTS.md")
GUIDES = (*COUNTED, "docs/ADVANCED.md")
HEADING = "crates/phencord-host/src/settings/mod.rs"
NATIVE = "FakeNitro"
NATIVE_SPEC = "crates/phencord-host/src/plugins/registry.rs"

ATTRIBUTE_NAME = re.compile(r'#\[(?:phencord_sdk::)?plugin(?:_v\d+)?\([^#]*?\bname\s*=\s*"([^"]+)"')
NATIVE_NAME = re.compile(rf'\bPluginSpec \{{[^}}]*?\bname:\s*"{NATIVE}"')
# A field stands on a line of its own, so one behind // is none. The attribute or the spec around it ends with a bracket.
DESCRIPTION = re.compile(r'^\s*description\s*[=:]\s*("(?:[^"\\]|\\.)*")', re.MULTILINE | re.DOTALL)
END = re.compile(r"^\s*[)}](?:\]|;)", re.MULTILINE)
ROW = re.compile(r"^\| \*\*(.+?)\*\* \|", re.MULTILINE)
# What a plugin does, with the small print in italics behind it.
CELL = re.compile(r"(.+?)(?: \*([^*]+)\*)?")
COUNT = re.compile(r"\b(\d+) built-in plugins\b")
MARKS = re.compile(r"^\| \*\*.+?\*\* \| .* \| (✓|part|-) \| (✓|part|-) \| (✓|part|-) \| (✓|part|-) \|$", re.MULTILINE)
TOTALS = re.compile(r"^\| Plugins that do something\b[^|]*\| (\d+) \| (\d+) \| (\d+) \| (\d+) \|$", re.MULTILINE)
NOWHERE = ("-",) * 4
NEEDS = re.compile(r"\bneeds(?:_v2)?\s*=\s*\[([^\]]*)\]")
# The column in the list, and what the plugins there do without.
MISSING = {
    "an Intel Mac": (2, {"UiTapLayout", "UiTapMouse", "UiTapText"}),
    "Linux": (3, {"Gateway", "IncomingMessage"}),
}
# Without its events it takes the color of a folder from the window.
WHOLE_ANYWAY = {("PlainFolderIcon", "Linux")}
SECTION_TEXT = re.compile(r'\bSECTION_TEXT: &CStr = c"([^"]+)"')
WAY = re.compile(r"\bPhencord(?: \w+)*(?= > )")
HEADLINE = re.compile(r"\b(\d+) plugins with the names\b")


def built_plugins(root):
    names = [NATIVE]
    for plugin in sorted((root / "plugins" / "wasm").iterdir()):
        sources = sorted((plugin / "src").rglob("*.rs"))
        found = [name for path in sources for name in ATTRIBUTE_NAME.findall(path.read_text(encoding="utf-8"))]
        if sources and len(found) != 1:
            sys.exit(f"{plugin.relative_to(root)}: expected one plugin name, found {found}")
        names += found
    return names


def needs(root):
    """What every plugin asks for, by its name."""
    sources = [path.read_text(encoding="utf-8") for path in (root / "plugins" / "wasm").glob("*/src/**/*.rs")]
    return {name[1]: set(re.findall(r"\w+", " ".join(NEEDS.findall(text)))) for text in sources if (name := ATTRIBUTE_NAME.search(text))}


def too_good(plugins, asked):
    """Marks of `plugins`, the text of the list, that promise more than `asked` allows."""
    marks = {ROW.match(line)[1]: MARKS.match(line).groups() for line in plugins.splitlines() if MARKS.match(line)}
    return [
        f"{LIST}: {name} cannot work fully on {system}, it needs {', '.join(sorted(asked[name] & missing))}"
        for name in marks
        for system, (column, missing) in MISSING.items()
        if marks[name][column] == "✓" and asked.get(name, set()) & missing and (name, system) not in WHOLE_ANYWAY
    ]


def text_of(literal):
    """The text of a Rust string literal. A backslash at the end of a line joins it with the next one."""
    return re.sub(r"\\(?:\n\s*|(.))", lambda escape: escape[1] or "", literal[1:-1])


def description_of(name, code, start):
    """What the attribute or the spec at `start` says that the plugin does."""
    end = END.search(code, start)
    said = end and DESCRIPTION.search(code, start, end.start())
    if not said:
        sys.exit(f"{name}: no description in its attribute")
    return text_of(said[1])


def descriptions(root):
    """What the card of every plugin says, by its name."""
    sources = [path.read_text(encoding="utf-8") for path in (root / "plugins" / "wasm").glob("*/src/**/*.rs")]
    found = {name[1]: description_of(name[1], text, name.start()) for text in sources if (name := ATTRIBUTE_NAME.search(text))}
    spec = (root / NATIVE_SPEC).read_text(encoding="utf-8")
    return found | {NATIVE: description_of(NATIVE, spec, NATIVE_NAME.search(spec).start())}


def cell_of(line):
    """What the row of a plugin says it does, and its small print."""
    return CELL.fullmatch(line[ROW.match(line).end() : MARKS.match(line).start(1)].strip(" |")).groups()


def card_of(line):
    """The words of a row for the settings. A single sentence has a period only in front of small print."""
    does, small_print = cell_of(line)
    return does.removesuffix(".") if small_print and not re.search(r"[.!?] ", does) else does


def other_words(plugins, said):
    """Cards that say something else than `plugins`, the text of the list."""
    cards = {ROW.match(line)[1]: card_of(line) for line in plugins.splitlines() if MARKS.match(line)}
    return [f"{LIST}: {name} {card!r}, in the settings {said.get(name)!r}" for name, card in cards.items() if said.get(name) != card]


def problems(names, texts):
    """`texts` holds the files of COUNTED by path."""
    rows = Counter(ROW.findall(texts[LIST]))
    found = [f"{LIST}: no row for {name}" for name in names if name not in rows]
    found += [f"{LIST}: {name} is not a built-in plugin" for name in rows if name not in names]
    found += [f"{LIST}: {name} has {count} rows" for name, count in rows.items() if count > 1]
    for path, text in texts.items():
        counts = COUNT.findall(text)
        if not counts:
            found.append(f'{path}: says nowhere "{len(names)} built-in plugins"')
        found += [f"{path}: says {count} built-in plugins, there are {len(names)}" for count in counts if int(count) != len(names)]
    return found


def wrong_totals(texts):
    """The number of plugins for each system and of all, and plugins that work nowhere."""
    marks = MARKS.findall(texts[LIST])
    expected = [tuple(str(sum(mark != "-" for mark in column)) for column in zip(*marks))]
    found = [
        f"{path}: says {totals} plugins for the four systems, the rows of {LIST} give {expected}"
        for path in ("README.md", LIST)
        if (totals := TOTALS.findall(texts[path])) != expected
    ]
    rows = [line for line in texts[LIST].splitlines() if ROW.match(line)]
    found += [f"{LIST}: {ROW.match(line)[1]} works on no system" for line in rows if set(MARKS.findall(line) or [NOWHERE]) == {NOWHERE}]
    if (said := HEADLINE.findall(texts["README.md"])) != [str(len(rows))]:
        found.append(f"README.md: says {said} plugins with the names, there are {len(rows)}")
    return found


def wrong_ways(heading, texts):
    return [f"{path}: {way} > is {heading} > in Discord" for path, text in texts.items() for way in WAY.findall(text) if way != heading]


def settings_heading(root):
    return SECTION_TEXT.search((root / HEADING).read_text(encoding="utf-8"))[1]


def main():
    texts = {path: (ROOT / path).read_text(encoding="utf-8") for path in COUNTED}
    names = built_plugins(ROOT)
    guides = {path: (ROOT / path).read_text(encoding="utf-8") for path in GUIDES}
    found = problems(names, texts) + wrong_totals(texts) + too_good(texts[LIST], needs(ROOT)) + wrong_ways(settings_heading(ROOT), guides)
    found += other_words(texts[LIST], descriptions(ROOT))
    print("\n".join(found) or f"All {len(names)} built-in plugins are listed.")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main())
