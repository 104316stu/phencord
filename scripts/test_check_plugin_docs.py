import re
import tempfile
import unittest
from pathlib import Path

import check_plugin_docs as cpd

NAMES = ["FakeNitro", "ClearURLs", "oneko"]
LIST = """Phencord comes with 3 built-in plugins.

| Plugin | What it does |
|---|---|
| **ClearURLs** | Cleans links |
| **FakeNitro** | Sends pictures |

| **oneko** | A cat |
"""


TOTALS = "| Plugins that do something today | 2 | 2 | 1 | 1 |\n"
README = f"""### 3 plugins with the names you know

All 3 built-in plugins work.

{TOTALS}"""
MARKED = f"""{TOTALS}
| **ClearURLs** | Cleans links | ✓ | ✓ | part | - |
| **FakeNitro** | Sends pictures. *Not all.* | part | ✓ | - | - |

| **oneko** | A cat | - | - | - | part |
"""


def problems(plugins=LIST, readme="There are 3 built-in plugins.", agents="runs **3 built-in plugins** in all"):
    return cpd.problems(NAMES, {"README.md": readme, cpd.LIST: plugins, "AGENTS.md": agents})


def wrong(plugins=MARKED, readme=README):
    return cpd.wrong_totals({"README.md": readme, cpd.LIST: plugins})


class PluginDocsTests(unittest.TestCase):
    def test_a_complete_list_with_the_right_numbers_passes(self):
        self.assertEqual(problems(), [])

    def test_every_plugin_has_exactly_one_row(self):
        self.assertEqual(problems(LIST.replace("| **oneko** | A cat |\n", "")), ["docs/PLUGINS.md: no row for oneko"])
        self.assertEqual(problems(LIST + "| **oneko** | Again |\n"), ["docs/PLUGINS.md: oneko has 2 rows"])
        self.assertEqual(problems(LIST + "| **Gone** | Removed |\n"), ["docs/PLUGINS.md: Gone is not a built-in plugin"])

    def test_every_number_is_the_real_one(self):
        self.assertEqual(problems(readme="3 built-in plugins, 180 built-in plugins"), ["README.md: says 180 built-in plugins, there are 3"])
        self.assertEqual(problems(plugins=LIST.replace("with 3", "with 4")), ["docs/PLUGINS.md: says 4 built-in plugins, there are 3"])
        self.assertEqual(problems(agents="many plugins"), ['AGENTS.md: says nowhere "3 built-in plugins"'])

    def test_the_numbers_of_the_systems_are_counted_from_the_rows(self):
        self.assertEqual(wrong(), [])
        self.assertEqual([line[:9] for line in wrong(readme=README.replace("| 1 |", "| 2 |"))], ["README.md"])
        self.assertEqual([line[:9] for line in wrong(readme=README.replace(TOTALS, "no table"))], ["README.md"])
        self.assertEqual(len(wrong(MARKED.replace("| part | - |", "| - | - |"))), 2)

    def test_every_plugin_works_on_at_least_one_system(self):
        nowhere = "docs/PLUGINS.md: oneko works on no system"
        self.assertIn(nowhere, wrong(MARKED.replace("| - | - | - | part |", "| - | - | - | - |")))
        self.assertIn(nowhere, wrong(MARKED.replace("| A cat | - | - | - | part |", "| A cat |")))

    def test_a_plugin_is_not_whole_where_it_misses_something(self):
        full = "| **ClearURLs** | Cleans links | ✓ | ✓ | ✓ | ✓ |"
        self.assertEqual(cpd.too_good(full, {"ClearURLs": {"OutgoingMessage"}}), [])
        for need, system in (("UiTapText", "an Intel Mac"), ("IncomingMessage", "Linux"), ("Gateway", "Linux")):
            line = f"docs/PLUGINS.md: ClearURLs cannot work fully on {system}, it needs {need}"
            self.assertEqual(cpd.too_good(full, {"ClearURLs": {"OutgoingMessage", need}}), [line])
        for mark in ("part", "-"):
            self.assertEqual(cpd.too_good(full.replace("✓", mark), {"ClearURLs": {"UiTapText", "Gateway"}}), [])

    def test_what_a_plugin_needs_comes_out_of_its_attribute(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "plugins/wasm/oneko/src/lib.rs"
            source.parent.mkdir(parents=True)
            source.write_text('#[phencord_sdk::plugin_v2(\n    name = "oneko",\n    needs = [Gateway],\n    needs_v2 = [\n        UiTapLayout,\n        Timers,\n    ],\n)]\nstruct A;')
            self.assertEqual(cpd.needs(Path(folder)), {"oneko": {"Gateway", "UiTapLayout", "Timers"}})

    def test_the_card_in_the_settings_says_the_same_as_the_list(self):
        said = {"ClearURLs": "Cleans links", "FakeNitro": "Sends pictures", "oneko": "A cat"}
        self.assertEqual(cpd.other_words(MARKED, said), [])
        self.assertEqual(cpd.other_words(MARKED, said | {"oneko": "A dog"}), ["docs/PLUGINS.md: oneko 'A cat', in the settings 'A dog'"])
        self.assertEqual(cpd.other_words(MARKED, {name: said[name] for name in ("ClearURLs", "FakeNitro")}), ["docs/PLUGINS.md: oneko 'A cat', in the settings None"])
        for small_print in ("Sends pictures.", "Sends pictures. Not all.", "Sends pictures. *Not all.*"):
            self.assertEqual(len(cpd.other_words(MARKED, said | {"FakeNitro": small_print})), 1)

    def test_a_card_with_two_sentences_keeps_both_periods(self):
        two = MARKED.replace("| A cat |", "| A cat. It runs 2.5 times a day. *Sleeps a lot. Eats.* |")
        said = {"ClearURLs": "Cleans links", "FakeNitro": "Sends pictures", "oneko": "A cat. It runs 2.5 times a day."}
        self.assertEqual(cpd.other_words(two, said), [])
        self.assertEqual(cpd.other_words(MARKED.replace("| A cat |", "| Purrs! It sleeps. *A lot.* |"), said | {"oneko": "Purrs! It sleeps."}), [])

    def test_a_single_sentence_has_a_period_only_in_front_of_small_print(self):
        said = {"ClearURLs": "Cleans links", "FakeNitro": "Sends pictures", "oneko": "Shows *a* cat 2.5 times a day"}
        for cell, wrong_cards in (("day", 0), ("day. *Not on | Linux.*", 0), ("day.", 1), ("day.. *Not on Linux.*", 1)):
            rows = MARKED.replace("| A cat |", f"| Shows *a* cat 2.5 times a {cell} |")
            self.assertEqual(len(cpd.other_words(rows, said)), wrong_cards, cell)

    def test_what_a_card_says_comes_out_of_the_code(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            sources = {
                "plugins/wasm/oneko/src/lib.rs": '#[phencord_sdk::plugin_v2(\n    name = "oneko",\n    // description = "Old",\n    description = "Says \\"meow\\" \\\n        once",\n)]\nstruct A;\n    #[setting(\n        description = "Other"\n    )]',
                cpd.NATIVE_SPEC: 'description: "Not this one"\nconst A: PluginSpec = PluginSpec {\n   id: "fakeNitro",\n   name:             "FakeNitro",\n   description:      "Sends pictures",\n};',
            }
            for path, text in sources.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text, encoding="utf-8")
            self.assertEqual(cpd.descriptions(root), {"oneko": 'Says "meow" once', "FakeNitro": "Sends pictures"})
            for path, text in sources.items():
                (root / path).write_text(re.sub(r'\n +description\b[^,]*,', "", text), encoding="utf-8")
                with self.assertRaisesRegex(SystemExit, "no description"):
                    cpd.descriptions(root)
                (root / path).write_text(text, encoding="utf-8")

    def test_the_headline_counts_all_plugins(self):
        self.assertEqual(wrong(readme=README.replace("### 3", "### 2")), ["README.md: says ['2'] plugins with the names, there are 3"])
        self.assertEqual(wrong(readme=README.replace("### 3 plugins with", "### Plugins with")), ["README.md: says [] plugins with the names, there are 3"])

    def test_a_way_through_the_settings_starts_with_the_heading_of_the_sidebar(self):
        right = "Open **User Settings > Phencord Settings > Plugins** or `Phencord Settings > Updater`."
        self.assertEqual(cpd.wrong_ways("Phencord Settings", {"a.md": right}), [])
        for way in ("User Settings > Phencord > Plugins", "`Phencord > Updater`"):
            self.assertEqual(cpd.wrong_ways("Phencord Settings", {"a.md": way}), ["a.md: Phencord > is Phencord Settings > in Discord"])

    def test_names_come_out_of_the_plugin_attribute(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            sources = {
                "clear-urls/src/lib.rs": '#[phencord_sdk::plugin(\n    id = "clearURLs",\n    name = "ClearURLs",\n)]\nstruct A;',
                "clear-urls/src/other.rs": 'const LABEL: &str = "name";',
                "oneko/src/model/mod.rs": '#[phencord_sdk::plugin_v3(id = "oneko", name = "oneko")]\nstruct B;',
            }
            for path, text in sources.items():
                file = root / "plugins/wasm" / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(text, encoding="utf-8")
            self.assertEqual(cpd.built_plugins(root), NAMES)
            (root / "plugins/wasm/oneko/src/model/mod.rs").write_text("struct B;", encoding="utf-8")
            with self.assertRaises(SystemExit):
                cpd.built_plugins(root)

    def test_the_repository_itself(self):
        texts = {path: (cpd.ROOT / path).read_text(encoding="utf-8") for path in cpd.COUNTED}
        self.assertEqual(cpd.problems(cpd.built_plugins(cpd.ROOT), texts), [])
        self.assertEqual(cpd.wrong_totals(texts), [])
        self.assertEqual(cpd.too_good(texts[cpd.LIST], cpd.needs(cpd.ROOT)), [])
        self.assertEqual(cpd.other_words(texts[cpd.LIST], cpd.descriptions(cpd.ROOT)), [])
        guides = {path: (cpd.ROOT / path).read_text(encoding="utf-8") for path in cpd.GUIDES}
        self.assertEqual(cpd.wrong_ways(cpd.settings_heading(cpd.ROOT), guides), [])


if __name__ == "__main__":
    unittest.main()
