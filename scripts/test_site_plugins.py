import re
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

import check_plugin_docs as docs
import site_plugins as sp

PLUGINS = {plugin.name: plugin for plugin in sp.read_plugins(docs.ROOT)}
LIST = """Text above the list.

## Reading chat

| Plugin | What it does | Windows | Apple Silicon | Intel Mac | Linux |
|---|---|:--:|:--:|:--:|:--:|
| **LoudDMs** | Makes `a | b` loud. *Not on Linux.* | ✓ | ✓ | part | - |
| **FakeNitro** | Sends pictures | part | ✓ | ✓ | - |

## Look and feel

| **oneko** | Show a [cat](https://example.com) | - | - | ✓ | - |
"""
BY_ATTRIBUTE = """
#[derive(Settings)]
pub struct LoudSettings {
   // default = "wrong"
   #[setting(key = "mode", label = "Mode", description = "Say \\"hi\\", or [a = b)", default = "1",
      options = [("Quiet", "0"), ("Very loud", "1")])]
   pub mode: String,
   #[setting(key = "wait", label = "Wait", description = "Wait.", default = 1.5, min = 0.0, max = 60.0, unit = "s")]
   pub wait: f64,
   #[setting(key = "boost", label = "Boost", description = "How much louder.", default = 2.0, min = 1.0, max = 5.0, unit = "x")]
   pub boost: f64,
   #[setting(key = "who", label = "Who", description = "IDs", default = "1234567890123445,1234567890123445")]
   pub who: String,
   #[setting(key = "names", label = "Names", default = "", requires_restart = true)]
   pub names: String,
   #[setting(key = "all", label = "All", default = false)]
   pub all: bool,
}

#[phencord_sdk::plugin_v2(
   id = "loud", name = "LoudDMs", default_enabled = true, requires_restart = true,
   needs = [Gateway, Time],
   needs_v2 = [
      HttpFetch, // asks one host
      Timers,
   ],
)]
struct Loud;
impl Plugin for Loud { type Settings = LoudSettings; }
const API: &str = "https://api.example.com/v1";
"""
BY_HAND = """
const STEP: f64 = 1_000.0;
const MODES: &[(&str, &str)] = &[("Off", "off"), ("On", "on")];
fn text_def(key: &str, label: &str, default_val: &str) -> SettingDef {
   SettingDef { key: key.to_owned(), label: label.to_owned(), kind: SettingKind::String(StringSpec {
      default_val: default_val.to_owned(), placeholder: "x".to_owned() }) }
}
impl Settings for CatSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef { key: "run".to_owned(), label: "Run".to_owned(), kind: SettingKind::Bool(true) },
         text_def("name", "Name", "Tom"),
         SettingDef { key: "mode".to_owned(), label: "Mode".to_owned(), kind: SettingKind::Select(SelectSpec {
            default_val: "off".to_owned(),
            options: MODES.iter().map(|&(label, value)| SelectChoice { label: label.to_owned() }).collect(),
         }) },
         SettingDef { key: "step".to_owned(), label: "Step".to_owned(), kind: SettingKind::Number(NumberRange {
            default_val: STEP, unit: String::new() }) },
      ]
   }
}
impl Plugin for Cat { type Settings = CatSettings; }
"""


def shown(settings):
    return [(setting.label, setting.default, setting.choices) for setting in settings]


def small_repository(folder):
    """Two plugins next to the real files of the host."""
    root = Path(folder)
    for path in (sp.NATIVE_SPEC, sp.NATIVE_WINDOW, sp.NATIVE_DEFAULTS, sp.MUSIC, "plugins/fakenitro/state.rs"):
        write(root / path, (docs.ROOT / path).read_text(encoding="utf-8"))
    write(root / sp.HTTP_HOSTS, 'host_rule(\n "api.example.com", &["/"]), host_rule("other.example.com", &["/"])')
    write(root / docs.LIST, LIST)
    write(root / "plugins/wasm/loud/src/lib.rs", BY_ATTRIBUTE)
    write(root / "plugins/wasm/loud/src/tests.rs", 'const URL: &str = "https://other.example.com/";')
    write(root / "plugins/wasm/oneko/src/lib.rs", '#[phencord_sdk::plugin(name = "oneko")]\nstruct Cat;' + BY_HAND)
    return root


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


class ReadingTests(unittest.TestCase):
    def test_a_page_says_what_the_list_and_the_code_say(self):
        with tempfile.TemporaryDirectory() as folder:
            root = small_repository(folder)
            loud, native, cat = sp.read_plugins(root)
            self.assertEqual(sp.read_totals(root), {"windows": 2, "apple": 2, "intel": 3, "linux": 0, "all": 3})
        self.assertEqual((cat.group, cat.does), ("Look and feel", "Show a [cat](https://example.com)."))
        self.assertEqual((loud.name, loud.words, loud.slug, loud.source), ("LoudDMs", "Loud DMs", "loud-dms", "plugins/wasm/loud"))
        self.assertEqual((loud.group, loud.does, loud.limits), ("Reading chat", "Makes `a | b` loud.", "Not on Linux."))
        self.assertEqual(loud.marks, {"windows": "yes", "apple": "yes", "intel": "part", "linux": "no"})
        self.assertEqual((loud.is_native, loud.is_on, loud.needs_restart), (False, True, True))
        self.assertEqual(loud.powers, (sp.POWERS["Gateway"], sp.POWERS["HttpFetch"], sp.POWERS["Time"]))
        self.assertEqual(loud.hosts, ("api.example.com",))
        self.assertEqual((native.name, native.does, native.limits), ("FakeNitro", "Sends pictures.", ""))
        self.assertEqual((loud.settings[0].about, loud.silent, native.silent), ('Say "hi", or [a = b).', (), ()))

    def test_a_plugin_is_described_in_whole_sentences(self):
        for cell, does in (("Say hi", "Say hi."), ("Say hi.", "Say hi."), ("Say hi! *Not on Linux.*", "Say hi!")):
            with tempfile.TemporaryDirectory() as folder:
                root = small_repository(folder)
                write(root / docs.LIST, LIST.replace("Show a [cat](https://example.com)", cell))
                self.assertEqual(sp.read_plugins(root)[2].does, does)

    def test_settings_read_like_the_window_of_the_program(self):
        attribute = [
            ("Mode", "Very loud", ("Quiet", "Very loud")),
            ("Wait", "1.5 seconds (from 0 to 60)", ()),
            ("Boost", "2x (from 1x to 5x)", ()),
            ("Who", "an example ID", ()),
            ("Names", "empty", ()),
            ("All", "off", ()),
        ]
        self.assertEqual(shown(sp.settings_of("loud", BY_ATTRIBUTE)[0]), attribute)
        by_hand = [("Run", "on", ()), ("Name", "Tom", ()), ("Mode", "Off", ("Off", "On")), ("Step", "1000", ())]
        self.assertEqual(shown(sp.settings_of("oneko", BY_HAND)[0]), by_hand)
        self.assertEqual(sp.settings_of("x", "type Settings = NoSettings;"), ((), ()))

    def test_a_setting_says_what_it_does_in_a_sentence(self):
        self.assertEqual([setting.about for setting in sp.settings_of("loud", BY_ATTRIBUTE)[0]][:4], ['Say "hi", or [a = b).', "", "How much louder.", "IDs."])
        self.assertEqual([sp.spoken_about(words, "Web Socket Port") for words in ("", "Websocket port.")], ["", ""])

    def test_settings_without_effect_are_named_apart(self):
        with mock.patch.dict(sp.WITHOUT_EFFECT, {"loud": ("wait", "all")}):
            settings, silent = sp.settings_of("loud", BY_ATTRIBUTE)
        self.assertEqual(([setting.label for setting in settings], silent), (["Mode", "Boost", "Who", "Names"], ("Wait", "All")))

    def test_words_of_a_plugin_take_the_place_of_the_general_ones(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.dict(sp.OWN_POWERS, {"loud": "Send your name to example.com"}):
            loud = sp.read_plugins(small_repository(folder))[0]
            self.assertEqual(loud.powers, ("Send your name to example.com", sp.POWERS["Gateway"], sp.POWERS["Time"]))
            self.assertEqual(loud.hosts, ())
            sp.OWN_POWERS["loud"] = "Send your name to example.org"
            self.assertEqual(sp.read_plugins(Path(folder))[0].hosts, ("api.example.com",))

    def test_a_permission_without_words_stops_the_build(self):
        with self.assertRaisesRegex(ValueError, "ReadMail"):
            sp.powers_of(["Gateway", "ReadMail"])

    def test_names_become_words(self):
        names = {
            "ShowHiddenChannels": "Show Hidden Channels",
            "iLoveSpam": "I Love Spam",
            "AutoDNDWhilePlaying": "Auto DND While Playing",
            "MutualGroupDMs": "Mutual Group DMs",
            "ClearURLs": "Clear URLs",
            "NoF1": "No F1",
            "USRBG": "USRBG",
            "petpet": "petpet",
        }
        self.assertEqual({name: sp.in_words(name) for name in names}, names)
        self.assertEqual([sp.slug_of(name) for name in ("NoTrack", "MutualGroupDMs", "FakeNitro")], ["no-track", "mutual-group-dms", "fakenitro"])


class RepositoryTests(unittest.TestCase):
    def test_show_hidden_channels(self):
        plugin = PLUGINS["ShowHiddenChannels"]
        choices = ("All hidden channels", "Voice and stage channels", "Voice and stage channels with people in them")
        self.assertEqual(shown(plugin.settings), [("Channel Filter", "All hidden channels", choices)])
        self.assertEqual((plugin.slug, plugin.group), ("show-hidden-channels", "Servers and channels"))
        self.assertEqual(plugin.powers, (sp.POWERS["ClientPolicy"],))
        self.assertEqual((plugin.hosts, plugin.is_native, plugin.is_on, plugin.needs_restart), ((), False, False, False))
        self.assertEqual({plugin.marks["windows"], plugin.marks["linux"]}, {"yes", "part"})
        self.assertRegex(plugin.does, r"^Lists channels .*\.$")
        self.assertRegex(plugin.limits, r"names.* stay hidden.*\.$")

    def test_fakenitro_is_native_and_on(self):
        plugin = PLUGINS["FakeNitro"]
        settings = {setting.label: setting for setting in plugin.settings}
        window = (docs.ROOT / sp.NATIVE_WINDOW).read_text(encoding="utf-8")
        self.assertEqual((plugin.slug, plugin.is_native, plugin.is_on, plugin.needs_restart), ("fakenitro", True, True, True))
        self.assertEqual(len(settings), len(re.findall(r"^   // \d+\. ", window, re.MULTILINE)))
        self.assertEqual((settings["Emoji Size"].default, settings["Sticker Size"].default), ("48px", "160px"))
        self.assertEqual(settings["Emoji Size"].choices[::10], ("16px", "1024px"))
        self.assertEqual((settings["Enable Emoji Bypass"].default, settings["Transform Compound Sentence"].default), ("on", "off"))
        self.assertEqual((settings["Hyper Link Text"].default, settings["Hyper Link Text"].choices), ("{{NAME}}", ()))
        self.assertEqual(plugin.powers[0], sp.NATIVE_POWER)
        self.assertIn(sp.POWERS["OutgoingMessage"], plugin.powers)

    def test_other_pages(self):
        self.assertEqual(shown(PLUGINS["VolumeBooster"].settings), [("Multiplier", "2x (from 1x to 5x)", ())])
        self.assertIn(("Volume", "1 (from 0 to 1)", ()), shown(PLUGINS["VcNarrator"].settings))
        self.assertEqual({setting.default for setting in PLUGINS["NoReplyMention"].settings[:2]}, {"empty"})
        colors = {setting.label: setting.default for setting in PLUGINS["IrcColors"].settings}
        self.assertEqual((colors["Lightness"], colors["Seed"]), ("70% (from 0% to 100%)", "empty"))
        self.assertIn(("Custom Start Time", "not set", ()), shown(PLUGINS["CustomRPC"].settings))
        self.assertEqual(PLUGINS["NoBlockedMessages"].marks, {"windows": "yes", "apple": "yes", "intel": "part", "linux": "no"})
        self.assertRegex(PLUGINS["NoBlockedMessages"].limits, "Intel Mac")
        # Discord asks for a restart after NoTrack was turned off, because crash reports are decided at its start.
        for names in ({name for name, plugin in PLUGINS.items() if plugin.is_on}, {name for name, plugin in PLUGINS.items() if plugin.needs_restart}):
            self.assertEqual(names, {"FakeNitro", "NoTrack"})

    def test_every_website_a_plugin_can_ask_is_named_once(self):
        self.assertEqual({name: plugin.hosts for name, plugin in PLUGINS.items() if plugin.hosts}, {})
        asking = {name for name, plugin in PLUGINS.items() if sp.WEBSITE.search(plugin.powers[0])}
        self.assertEqual(asking, {"Dearrow", "Decor", "MusicRichPresence", "ReviewDB", "ShikiCodeblocks", "Translate", "USRBG", "UserMessagesPronouns"})
        self.assertFalse([name for name, plugin in PLUGINS.items() if sp.POWERS["HttpFetch"] in plugin.powers])
        with mock.patch.dict(sp.OWN_POWERS, clear=True):
            plugins = {plugin.name: plugin for plugin in sp.read_plugins(docs.ROOT)}
        hosts = {name: plugin.hosts for name, plugin in plugins.items() if plugin.hosts}
        self.assertEqual(set(hosts), asking)
        self.assertEqual(hosts["MusicRichPresence"], ("api.listenbrainz.org", "ws.audioscrobbler.com"))
        self.assertEqual(hosts["ShikiCodeblocks"], ("raw.githubusercontent.com", "unpkg.com", "cdn.jsdelivr.net"))
        self.assertIn(sp.POWERS["HttpFetch"], plugins["ReviewDB"].powers)

    def test_expression_manager_says_that_it_deletes(self):
        self.assertRegex(PLUGINS["ExpressionManager"].powers[0], "delete emoji .*delete stickers")

    def test_a_plugin_that_acts_in_your_name_says_so(self):
        names = {name for name, plugin in PLUGINS.items() if any("in your name" in power for power in plugin.powers)}
        self.assertLessEqual({"FriendInvites", "GreetStickerPicker", "WhoReacted", "BetterSessions", "PauseInvitesForever"}, names)
        self.assertNotIn("ShowHiddenChannels", names)

    def test_settings_without_effect_are_left_out_and_still_exist(self):
        timer = [setting.label for setting in PLUGINS["CallTimer"].settings]
        self.assertEqual(timer, ["Format"])
        self.assertEqual(PLUGINS["CallTimer"].silent, ("Show In Hover Card",))
        for folder, keys in sp.WITHOUT_EFFECT.items():
            code = sp.read_code(docs.ROOT / sp.WASM / folder)
            for key in keys:
                self.assertIn(f'key = "{key}"' if f'key = "{key}"' in code else f'"{key}".to_owned()', code, folder)

    def test_what_a_page_says_is_missing_is_still_missing(self):
        """These gaps are told in the settings and in WITHOUT_EFFECT. Whoever closes one in the code has to change the words too."""
        music = sp.read_code(docs.ROOT / sp.WASM / "music-rich-presence")
        self.assertIn("build_music_rpc_snapshot(&settings, validated_lb, None)", music)
        self.assertIn("not filled in yet", {setting.label: setting.about for setting in PLUGINS["MusicRichPresence"].settings}["Status Name"])
        self.assertIn('format_fake_link(url, "sticker"', (docs.ROOT / sp.NATIVE / "outgoing.rs").read_text(encoding="utf-8"))
        # A field for settings keeps one line, so "one rule per line" would lead people wrong.
        fields = (docs.ROOT / "crates/phencord-host/src/native_input/state.rs").read_text(encoding="utf-8")
        self.assertIn("let multiline = field == InputField::OnlineThemeUrl;", fields)
        self.assertFalse([plugin.name for plugin in PLUGINS.values() for setting in plugin.settings if "per line" in setting.about])

    def test_every_setting_of_every_plugin_is_read(self):
        for plugin in PLUGINS.values():
            if plugin.is_native:
                continue
            code = sp.read_code(docs.ROOT / plugin.source)
            count = len(re.findall(r"#\[setting\(|\bSettingDef \{\s*key:\s*\"|^\s+string_def\(", code, re.MULTILINE))
            self.assertEqual(len(plugin.settings) + len(plugin.silent), count, plugin.name)
            for setting in plugin.settings:
                self.assertTrue(setting.label and setting.default, plugin.name)
                if setting.choices:
                    self.assertIn(setting.default, setting.choices, plugin.name)

    def test_the_settings_of_fakenitro_are_the_ones_of_its_window(self):
        fields = re.findall(r"^   pub (\w+):", re.search(r"pub struct FakeNitroConfig \{(.*?)\n\}", sp.native_code(docs.ROOT), re.DOTALL)[1], re.MULTILINE)
        window = (docs.ROOT / sp.NATIVE_WINDOW).read_text(encoding="utf-8")
        self.assertEqual({field for _, _, field in sp.native_settings(window)}, set(fields) - {"enabled"})

    def test_the_window_of_fakenitro_may_quote(self):
        with tempfile.TemporaryDirectory() as folder:
            root = small_repository(folder)
            window = (root / sp.NATIVE_WINDOW).read_text(encoding="utf-8")
            plain = '"Show emoji sent this way like real ones, only on your screen"'
            self.assertIn(plain, window)
            write(root / sp.NATIVE_WINDOW, window.replace(plain, '"Show \\"fake\\" emoji \\\n            like real ones"'))
            native = sp.read_plugins(root)[1]
        self.assertEqual({setting.label: setting.about for setting in native.settings}["Transform Emojis"], 'Show "fake" emoji like real ones.')

    def test_what_a_setting_does_is_said_in_plain_words(self):
        for plugin in PLUGINS.values():
            for setting in plugin.settings:
                # A mode is explained by its choices, and this one is a button.
                self.assertTrue(setting.about or setting.choices or setting.label == "Manage Translate Settings", f"{plugin.name}: {setting.label}")
                self.assertRegex(setting.about, r"^$|^[A-Z][\x20-\x7e]{4,130}\.$", plugin.name)
                # MessageLogger says it in Vencord's own words.
                if plugin.name == "MessageLogger":
                    continue
                self.assertNotRegex(setting.about, r"(?i)colour|\w+ise\b(?<!otherwise)(?<!noise)|;|!|\bWhether to\b", plugin.name)

    def test_every_plugin_has_a_page_of_its_own_and_a_source(self):
        slugs = Counter(plugin.slug for plugin in PLUGINS.values())
        self.assertEqual(slugs.most_common(1)[0][1], 1)
        for plugin in PLUGINS.values():
            self.assertRegex(plugin.slug, r"^[a-z0-9-]+$")
            self.assertTrue((docs.ROOT / plugin.source).is_dir(), plugin.source)
            self.assertTrue(plugin.powers and plugin.group and plugin.does, plugin.name)
            self.assertEqual(len(set(plugin.powers)), len(plugin.powers), plugin.name)

    def test_the_words_of_the_powers_are_plain(self):
        for words in (*sp.POWERS.values(), sp.NATIVE_POWER, *sp.OWN_POWERS.values()):
            self.assertRegex(words, r"^[A-Z][\x20-\x7e]+[^.]$")

    def test_totals_are_the_counted_plugins(self):
        totals = sp.read_totals(docs.ROOT)
        for system in sp.SYSTEMS:
            self.assertEqual(totals[system], sum(plugin.marks[system] != "no" for plugin in PLUGINS.values()), system)
        self.assertEqual((totals["all"], len(PLUGINS)), (len(docs.built_plugins(docs.ROOT)),) * 2)


if __name__ == "__main__":
    unittest.main()
