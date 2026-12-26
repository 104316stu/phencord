"""The pictures of the website: windows with their own cord, two of one window to compare, and cutouts of plugins at work."""

import json
from html import escape
from pathlib import Path

import site_cord as cord

SITE = Path(__file__).resolve().parent.parent / "docs/site"
# What the picture of a plugin shows, media/plugin-<slug>.webp, the spot to look at and where the end of the cord goes.
LIVE = json.loads((SITE / "plugins.json").read_text(encoding="utf-8"))
# Next to NAME.webp, which has two pixels for every point it is shown at, there are NAME-800.webp and often NAME-1600.webp.
SMALLER = (800, 1600)
# How wide a picture is shown, so that a browser takes the smallest file that is sharp there. Phones show only the left part
# of the pictures that lie on each other, as high as the screen is wide.
WIDTHS = {
    "full": "(min-width: 78rem) 70rem, 92vw",
    "stack": "(max-width: 40rem) 147vw, (min-width: 78rem) 70rem, 92vw",
    "wide": "(min-width: 93rem) 85rem, 92vw",
    "half": "(min-width: 72rem) 46rem, 92vw",
    "list": "(min-width: 40rem) 19rem, 92vw",
}


def picture_size(path):
    """Width and height of a WebP file. Pages name them, so that nothing jumps while pictures load."""
    data = path.read_bytes()[:30]
    if data[12:16] == b"VP8X":
        return int.from_bytes(data[24:27], "little") + 1, int.from_bytes(data[27:30], "little") + 1
    if data[12:16] == b"VP8L":
        bits = int.from_bytes(data[21:25], "little")
        return (bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1
    return int.from_bytes(data[26:28], "little") & 0x3FFF, int.from_bytes(data[28:30], "little") & 0x3FFF


def image(name, alt, width="full", extra="", lazy=True):
    size = picture_size(SITE / "media" / f"{name}.webp")
    later = ' loading="lazy"' if lazy else ""
    files = [(f"{name}-{pixels}", pixels) for pixels in SMALLER if (SITE / "media" / f"{name}-{pixels}.webp").exists()] + [(name, size[0])]
    choice = ", ".join(f"/media/{file}.webp {pixels}w" for file, pixels in files)
    return (
        f'<img src="/media/{name}.webp" srcset="{choice}" sizes="{WIDTHS[width]}"'
        f' width="{size[0]}" height="{size[1]}" alt="{escape(alt)}" decoding="async"{later}{extra}>'
    )


def shot(name, alt, width="full", color=""):
    return cord.held(image(name, alt, width), color)


def compare(with_it, without, alt, alt_without):
    """Two pictures of one window with a cord between them. style.css says where the cord hangs at first."""
    below, above = image(without, alt_without, "stack", lazy=False), image(with_it, alt, "stack", lazy=False)
    handle = '<span class="pull" aria-hidden="true"><i></i></span><input type="range" min="0" max="100" step="any" value="46" aria-label="How much of the window shows Phencord">'
    return cord.held(f'<div class="stack">{below}<div class="with">{above}</div></div>') + handle


def figure(name, alt, caption):
    return f'<figure>{shot(name, alt)}<figcaption>{caption}</figcaption></figure>'


def live_size(slug):
    """How large a cutout is shown. Its file has two pixels for every point, so that it is sharp on every screen."""
    width, height = picture_size(SITE / "media" / f"plugin-{slug}.webp")
    return width // 2, height // 2


def live(slug):
    """A cutout of a real window with a loop of cord around what the plugin has changed."""
    if slug not in LIVE:
        return ""
    words = LIVE[slug]["words"]
    width, height = live_size(slug)
    picture = f'<img src="/media/plugin-{slug}.webp" width="{width}" height="{height}" alt="{escape(words)}" decoding="async">'
    laid = {name: LIVE[slug][name] for name in ("spot", "tail") if name in LIVE[slug]}
    around = cord.loop(size=(width, height), **laid) if laid else ""
    return f'<figure class="part live">{cord.held(picture + around)}<figcaption>{escape(words, quote=False)}</figcaption></figure>'
