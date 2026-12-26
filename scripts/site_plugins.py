"""What the site tells about each plugin, read from docs/PLUGINS.md and the code of the plugins.

The list says what a plugin does and where. Its settings, permissions and hosts come from
the Rust sources, so a page changes together with the plugin and nobody has to keep it up.
"""

import re
from collections import deque
from dataclasses import dataclass
from pathlib import Path

import check_plugin_docs as docs

SYSTEMS = ("windows", "apple", "intel", "linux")
MARKS = {"✓": "yes", "part": "part", "-": "no"}
WASM = "plugins/wasm"
NATIVE = "plugins/fakenitro"
NATIVE_SPEC = "crates/phencord-host/src/plugins/registry.rs"
NATIVE_WINDOW = "crates/phencord-host/src/gpui/modal_fakenitro.rs"
NATIVE_DEFAULTS = "crates/phencord-common/src/config.rs"
HTTP_HOSTS = "crates/phencord-wasm-host/src/security_v2_http.rs"
MUSIC = "crates/phencord-host/src/rpc_ipc/music.rs"

# What the host lets a plugin do with a permission. The weightiest come first, a page keeps this order.
POWERS = {
    "MessageActions": "Send, edit and delete messages and add reactions in your name",
    "DiscordRestWrite": "Send a few kinds of requests to Discord in your name: hide link previews, change server notifications, pause invites, make or cancel friend invites and send greetings",
    "DiscordRestRead": "Ask Discord in your name for messages, reactions, profiles, friend invites and the devices you are logged in on",
    "OutgoingMessage": "Read, change or stop messages you send",
    "EditMessage": "Read and change the new text when you edit a message",
    "IncomingMessage": "Read messages from the chat and change or hide what you see of them",
    "Gateway": "Read what Discord tells your app while you are online, such as messages, friends, servers and who is in a voice channel",
    "DiscordRestIntercept": "Read the messages, reactions and profiles that Discord loads for you",
    "DiscordStoreRead": "Read what Discord keeps in memory, such as people, servers, channels, roles and friends",
    "ComposerRead": "Read what you type in the message box",
    "ComposerWrite": "Put text into the message box or replace what is there",
    "PickerSend": "See the GIF or sticker you pick, keep it from being sent and put text into the message box instead",
    "UploadFilename": "See and change the names of files you upload",
    "ReadStateActions": "Mark channels and servers as read",
    "PresenceControl": "Change your status and hide your activities from other people",
    "RpcIpc": "Show an activity on your profile",
    "TypingPolicy": "Keep Discord from telling others that you are typing",
    "HttpFetch": "Send and receive data over the internet, but only with a fixed list of websites",
    "AttachmentFetch": "Load files that were posted on Discord",
    "DownloadsWrite": "Save files in your Downloads folder",
    "OpenUrl": "See the links you click, change or stop them, and open pages in your browser or links in other apps",
    "LocalNotifier": "Send data to another program on the same computer",
    "MediaControl": "Control the Spotify app, with previous, play, pause and next",
    "Keybind": "React to hotkeys with arrow keys, F keys and a few other keys, never with letters or numbers",
    "UiTapText": "Read names and other text in Discord's window and change its words and colors",
    "UiTapLayout": "See parts of Discord's window, hide them and add its own buttons and text",
    "UiTapMouse": "React to your clicks in Discord's window",
    "ContextMenus": "Add entries to right-click menus",
    "Navigation": "See which channel is open and open other channels, messages and settings",
    "ClipboardWrite": "Copy text to your clipboard, without reading what is there",
    "NitroCapabilities": "Turn on Nitro features in your own app, such as emoji, stickers, themes and stream quality",
    "ClientPolicy": "Change how parts of Discord work, such as lists, animations, message buttons or warnings",
    "ClientUiPolicy": "Change how parts of Discord work, such as lists, animations, message buttons or warnings",
    "ClientExperiments": "Show Discord's hidden pages for experiments and developers",
    "InputPolicy": "Turn off the F1 key and pasting with the middle mouse button",
    "MessageAlertPolicy": "Mute the sound of new messages",
    "TelemetryPolicy": "Stop Discord from sending usage statistics and crash reports",
    "SystemBadge": "Hide the unread badge on Discord's icon",
    "Sound": "Swap ringtones and lower or mute Discord's sounds",
    "VoiceVolume": "Change how loud people and streams are",
    "VoiceCallIdle": "Keep Discord from ending a quiet call or moving you to another channel",
    "VoiceJoin": "Decide whether a click joins a voice channel",
    "StreamerMode": "Turn Streamer Mode on and off",
    "Narrator": "Read text aloud with the voice of your computer",
    "Notifications": "Show short pop-ups in Discord",
    "DynamicTheme": "Change the colors of Discord",
    "UiSurface": "Make Discord redraw its window, so that changes show",
    "SettingsPanelSnapshot": "Pass its settings and lists to Phencord, which uses them on your computer",
    "LocalStore": "Save its own data on your computer",
    "LocalTimezone": "See the time zone of your computer",
    "Time": "Read the clock and do something at regular intervals",
    "Timers": "Read the clock and do something at regular intervals",
}
NATIVE_POWER = "Run as part of Phencord, outside the sandbox, with no permission limits"
# What some plugins do that no permission says. For those that ask the internet these words replace the
# general ones, they say what is sent and name every website.
OWN_POWERS = {
    "dearrow": "Send the IDs of YouTube videos in your chats to sponsor.ajay.app, and take new thumbnails from dearrow-thumb.ajay.app",
    "decor": "Send the IDs of people whose profiles you open to decor.fieryflames.dev",
    "expression-manager": "Add, rename and delete emoji and rename and delete stickers on servers where you are allowed to",
    "music-rich-presence": "Send the username and API key you enter to ws.audioscrobbler.com, or the username to api.listenbrainz.org or a ListenBrainz server you choose, to learn which song is playing",
    "review-db": "Send your own ID, the IDs of people whose profiles you open and your ReviewDB key, if you enter one, to manti.vendicated.dev",
    "shiki-codeblocks": "Load your own theme from raw.githubusercontent.com, unpkg.com or cdn.jsdelivr.net",
    "translate": "Send the messages and drafts you want translated to translate.googleapis.com or translate-pa.googleapis.com, or with your key to api-free.deepl.com, api.deepl.com or translate.kagi.com",
    "user-messages-pronouns": "Send the IDs of people whose messages you load to pronoundb.org",
    "usrbg": "Send the IDs of people whose profiles you open to usrbg.is-hardly.online",
}

# Settings the program shows that change nothing people can see. Their values only reach style sheets and labels
# that nobody draws, or wait for something that Discord, a website or the program never tells the plugin.
WITHOUT_EFFECT = {
    "call-timer": ("showInHoverCard",),
    "fake-profile-themes": ("nitroFirst",),
    "usrbg": ("voiceBackground",),
}
# Discord asks once, while it starts, whether to send crash reports (wasm_bridge/restart.rs in the host).
ASKED_AT_START = "no-telemetry"
UNITS = {"min": " minutes", "s": " seconds"}

HEADING = re.compile(r"^## (.+)$")
WORDS = re.compile(r"(?<=[a-z\d])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z]{2})")
TOKEN = re.compile(r'//[^\n]*|"(?:[^"\\]|\\.)*"|-?\d[\w.]*|\w+(?:::\w+)*!?|\S', re.DOTALL)
ATTRIBUTE = re.compile(r"#\[(?:phencord_sdk::)?(plugin(?:_v\d+)?\()")
SETTINGS_TYPE = re.compile(r"\btype Settings = (\w+);")
STRING = r'("(?:[^"\\]|\\.)*")'
NATIVE_SETTING = re.compile(rf'b\.switch_row\(\s*"[^"]*",\s*{STRING},\s*{STRING},\s*fn_cfg\.(\w+)|b\.setting\(\s*{STRING},\s*{STRING}', re.DOTALL)
EXAMPLE_IDS = re.compile(r"\d{15,}(?:,\d{15,})*")
WEBSITE = re.compile(r"[\w-]+(?:\.[\w-]+)+")


@dataclass(frozen=True)
class Setting:
    label: str
    default: str
    choices: tuple[str, ...]
    # What it does in one short sentence. Empty when that would only repeat the label.
    about: str = ""


@dataclass(frozen=True)
class Plugin:
    name: str
    words: str
    slug: str
    group: str
    does: str
    limits: str
    marks: dict[str, str]
    settings: tuple[Setting, ...]
    powers: tuple[str, ...]
    hosts: tuple[str, ...]
    is_native: bool
    is_on: bool
    needs_restart: bool
    source: str
    # Labels of the settings that the program shows and that do nothing.
    silent: tuple[str, ...] = ()


def tokens_of(code):
    return deque(token for token in TOKEN.findall(code) if not token.startswith("//"))


def group_of(tokens, end, code, names):
    """Everything up to the closing bracket, as a list and as the `name = value` or `name: value` pairs."""
    values, pairs = [], {}
    while tokens[0] != end:
        if tokens[0] == ",":
            tokens.popleft()
        elif tokens[1] in "=:":
            name = tokens.popleft()
            tokens.popleft()
            pairs[name] = value_of(tokens, code, names)
        else:
            values.append(value_of(tokens, code, names))
    tokens.popleft()
    return values, pairs


def skip_methods(tokens):
    """`.to_owned()` and the like do not change what a value says."""
    while tokens and tokens[0] == ".":
        tokens.popleft()
        tokens.popleft()
        depth = 0
        while tokens and (depth or tokens[0] == "("):
            depth += {"(": 1, ")": -1}.get(tokens.popleft(), 0)


def value_of(tokens, code, names=None):
    """Reads the Rust value in front of `tokens`. Constants and small helper functions are looked up in `code`."""
    names = names or {}
    token = tokens.popleft()
    if token in ("&", "vec!"):
        return value_of(tokens, code, names)
    if token in "([":
        value = group_of(tokens, {"(": ")", "[": "]"}[token], code, names)[0]
    elif token[0] == '"':
        value = docs.text_of(token)
    elif re.match(r"-?\d", token):
        value = float(re.match(r"-?[\d_.]+", token)[0].replace("_", ""))
    elif token in ("true", "false"):
        value = token == "true"
    elif tokens and tokens[0] == "{":
        tokens.popleft()
        value = group_of(tokens, "}", code, names)[1]
    elif tokens and tokens[0] == "(":
        tokens.popleft()
        values, pairs = group_of(tokens, ")", code, names)
        value = pairs or called(token, values, code)
    else:
        value = names[token] if token in names else constant(token, code)
    skip_methods(tokens)
    return value


def called(name, values, code):
    """`String::new()` is an empty text, a wrapper like `SettingKind::Bool(true)` is what it holds."""
    helper = re.search(rf"\bfn {name}\(([^)]*)\)[^{{]*\{{(.*?)\n\}}", code, re.DOTALL)
    if helper:
        return value_of(tokens_of(helper[2]), code, dict(zip(re.findall(r"(\w+):", helper[1]), values)))
    return values[0] if values else ""


def constant(name, code):
    found = re.search(rf"\bconst {name}: [^=]+= (.*?);\n", code, re.DOTALL)
    return value_of(tokens_of(found[1]), code) if found else name


def digits(number):
    return f"{number:.2f}".rstrip("0").rstrip(".")


def spoken_number(number, unit, limits=()):
    """`limits` are the smallest and the largest number people can set."""
    # The only moments people can set are those of CustomRPC, and there 0 stands for none.
    if unit == "s" and not number:
        return "not set"
    sign = "" if unit in UNITS else unit
    span = " (from {} to {})".format(*(digits(limit) + sign for limit in limits)) if limits else ""
    return digits(number) + UNITS.get(unit, unit) + span


def spoken_about(description, label):
    """One short sentence, or nothing when it only says the label again."""
    words = description.rstrip(".")
    bare = [re.sub(r"\W", "", text).lower() for text in (words, label)]
    return "" if bare[0] in ("", bare[1]) else f"{words}."


def setting_of(entry):
    """A `#[setting(..)]` attribute and a `SettingDef { .. }` say the same with other names."""
    kind = entry.get("kind", entry)
    if isinstance(kind, bool):
        kind = {"default": kind}
    default = kind["default_val"] if "default_val" in kind else kind["default"]
    pairs = [tuple(option.values()) if isinstance(option, dict) else tuple(option) for option in kind.get("options", ())]
    labels = {pair[-1]: pair[0].replace(" \u2014 ", ", ") for pair in pairs}
    if isinstance(default, bool):
        spoken = "on" if default else "off"
    elif isinstance(default, float):
        spoken = spoken_number(default, kind.get("unit", ""), (kind["min"], kind["max"]) if "max" in kind else ())
    elif default in ("", "[]"):
        spoken = "empty"
    else:
        spoken = "an example ID" if EXAMPLE_IDS.fullmatch(default) else labels.get(default, default)
    return Setting(entry["label"], spoken, tuple(labels.values()), spoken_about(entry.get("description", ""), entry["label"]))


def settings_of(folder, code):
    """In the order of the program: those that change something, then the labels of those that do nothing."""
    owner = SETTINGS_TYPE.search(code)[1]
    if owner == "NoSettings":
        return (), ()
    by_hand = re.search(rf"\bimpl (?:phencord_sdk::)?Settings for {owner} \{{.*?\b(vec!.*?)\n\}}\n", code, re.DOTALL)
    if by_hand:
        entries = value_of(tokens_of(by_hand[1]), code)
    else:
        fields = re.search(rf"\bstruct {owner} \{{(.*?)\n\}}\n", code, re.DOTALL)[1]
        entries = [value_of(tokens_of(part), code) for part in re.split(r"#\[(?=setting\()", fields)[1:]]
    silent = WITHOUT_EFFECT.get(folder, ())
    works = tuple(setting_of(entry) for entry in entries if entry["key"] not in silent)
    return works, tuple(entry["label"] for entry in entries if entry["key"] in silent)


def powers_of(permissions, own=""):
    """Words for the permissions, the weightiest first. An unknown permission has to get its words."""
    if unknown := set(permissions) - set(POWERS):
        raise ValueError(f"no words for the permissions {sorted(unknown)}")
    names = set(permissions) - ({"HttpFetch"} if own else set())
    return tuple(dict.fromkeys(([own] if own else []) + [words for name, words in POWERS.items() if name in names]))


def hosts_of(folder, permissions, code, root):
    """The websites a plugin can ask and that its own words do not name yet.

    The host lets every plugin with HttpFetch ask the same ones. This one uses those that its code names."""
    allowed = []
    if folder == "music-rich-presence":
        allowed = re.findall(r'"https://((?:ws|api)\.[\w.]+)', (root / MUSIC).read_text(encoding="utf-8"))
    elif "HttpFetch" in permissions:
        rules = re.findall(r'\bhost_rule\(\s*"([^"]+)"', (root / HTTP_HOSTS).read_text(encoding="utf-8"))
        allowed = [host for host in rules if re.search(rf'(?:"|//){re.escape(host)}\b', code)]
    named = tuple(WEBSITE.findall(OWN_POWERS.get(folder, "")))
    return tuple(host for host in allowed if not host.endswith(named))


def read_code(folder):
    """The sources of a plugin without its tests, which name permissions, hosts and settings of their own."""
    sources = folder / "src"
    paths = sorted(path for path in sources.rglob("*.rs") if not path.relative_to(sources).parts[0].startswith("test"))
    return "\n".join(path.read_text(encoding="utf-8").split("#[cfg(test)]\nmod ")[0] for path in paths)


def wasm_plugins(root):
    """What the code says about each plugin in the sandbox, by the name on the Plugins page."""
    found = {}
    for folder in sorted((root / WASM).iterdir()):
        code = read_code(folder)
        attribute = ATTRIBUTE.search(code)
        if not attribute:
            continue
        about = value_of(tokens_of(code[attribute.start(1) :]), "")
        permissions = about.get("needs", []) + about.get("needs_v2", [])
        settings, silent = settings_of(folder.name, code)
        found[about["name"]] = {
            "settings": settings,
            "silent": silent,
            "powers": powers_of(permissions, OWN_POWERS.get(folder.name, "")),
            "hosts": hosts_of(folder.name, permissions, code, root),
            "is_native": False,
            "is_on": about.get("default_enabled", False),
            "needs_restart": about.get("requires_restart", False) or folder.name == ASKED_AT_START,
            "source": f"{WASM}/{folder.name}",
        }
    return found


def native_settings(window):
    """`(label, about, field)` for each FakeNitro setting in `modal_fakenitro.rs`, in order."""
    found, prev = [], 0
    for match in NATIVE_SETTING.finditer(window):
        if match[1]:
            raw_label, raw_about, field = match[1], match[2], match[3]
        else:
            raw_label, raw_about = match[4], match[5]
            field = re.findall(r"\bfn_cfg\.(\w+)", window[prev : match.start()])[-1]
        prev = match.end()
        found.append((*map(docs.text_of, (raw_label, raw_about)), field))
    return found


def native_plugin(root):
    """FakeNitro has a window of its own and keeps its defaults in the settings file of Phencord."""
    spec = re.search(r"\bFAKENITRO_SPEC\b.*?\n\};", (root / NATIVE_SPEC).read_text(encoding="utf-8"), re.DOTALL)[0]
    code = native_code(root)
    defaults = re.search(r"impl Default for FakeNitroConfig \{.*?\n +(Self \{.*?)\n   \}", code, re.DOTALL)[1]
    defaults = value_of(tokens_of(defaults), code)
    sizes = tuple(spoken_number(size, "px") for size in constant("MEDIA_SIZES", code))
    settings = []
    for label, about, field in native_settings((root / NATIVE_WINDOW).read_text(encoding="utf-8")):
        unit = "px" if field.endswith("_size") else ""
        plain = setting_of({"label": label, "description": about, "default": defaults[field], "unit": unit})
        settings.append(Setting(label, plain.default, sizes if unit else (), plain.about))
    permissions = [name.title().replace("_", "") for name in re.findall(r"\bHookCaps::(\w+)", spec)]
    return {
        "settings": tuple(settings),
        "powers": powers_of(permissions, NATIVE_POWER),
        "hosts": (),
        "is_native": True,
        "is_on": bool(re.search(r"default_enabled:\s+true", spec)),
        "needs_restart": bool(re.search(r"requires_restart:\s+true", spec)),
        "source": NATIVE,
    }


def native_code(root):
    return "\n".join((root / path).read_text(encoding="utf-8") for path in (NATIVE_DEFAULTS, f"{NATIVE}/state.rs"))


def read_rows(root):
    """The rows of docs/PLUGINS.md as (heading, name, what it does, small print, marks)."""
    group, rows = "", []
    for line in (root / docs.LIST).read_text(encoding="utf-8").splitlines():
        if heading := HEADING.match(line):
            group = heading[1]
        if row := docs.ROW.match(line):
            marks = docs.MARKS.match(line)
            if not marks:
                raise ValueError(f"{docs.LIST} does not say where {row[1]} works")
            rows.append((group, row[1], *docs.cell_of(line), marks.groups()))
    return rows


def in_words(name):
    """The way people write it when they search. FakeNitro is one word for everybody."""
    words = WORDS.sub(" ", name)
    return name if words == name or name == docs.NATIVE else words[0].upper() + words[1:]


def slug_of(name):
    return in_words(name).lower().replace(" ", "-")


def read_plugins(root):
    """All plugins, in the order of docs/PLUGINS.md."""
    code = {docs.NATIVE: native_plugin(root), **wasm_plugins(root)}
    plugins = []
    for group, name, does, limits, marks in read_rows(root):
        systems = {system: MARKS[mark] for system, mark in zip(SYSTEMS, marks)}
        texts = {"group": group, "does": does if does.endswith((".", "!", "?")) else f"{does}.", "limits": limits or ""}
        plugins.append(Plugin(name, in_words(name), slug_of(name), marks=systems, **texts, **code[name]))
    return plugins


def read_totals(root):
    marks = [marks for *_, marks in read_rows(root)]
    totals = {system: sum(mark != "-" for mark in column) for system, column in zip(SYSTEMS, zip(*marks))}
    return totals | {"all": len(marks)}
