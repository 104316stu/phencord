"""The things on the site that are made of cord, paper and brass, drawn as SVG.

They are the ones of the installer window, crates/phencord-installer/src/picture. The light comes from
the top left there, so every shadow here falls to the lower right as well.
"""

import hashlib
import math
import re
from html import escape

SHADOW = "#03161c"
# What the phoenix is dyed with, from its crest to its tail, the same as PALETTES in paint.rs. The first is the one of the logo.
DYES = (
    ((0, (255, 228, 122)), (0.22, (255, 166, 62)), (0.45, (255, 94, 80)), (0.66, (235, 78, 150)), (0.84, (160, 108, 255)), (1, (128, 136, 255))),
    ((0, (240, 252, 255)), (0.25, (150, 232, 255)), (0.5, (84, 186, 255)), (0.72, (120, 150, 255)), (1, (214, 170, 255))),
    ((0, (255, 246, 196)), (0.28, (226, 238, 110)), (0.52, (140, 224, 120)), (0.76, (104, 224, 178)), (1, (190, 250, 236))),
    ((0, (255, 236, 214)), (0.28, (255, 190, 170)), (0.52, (255, 138, 176)), (0.76, (240, 116, 214)), (1, (255, 206, 122))),
)
# One gradient has the stops of all dyes, so that each color can turn into the one of the next dye.
STOPS = sorted({at for colors in DYES for at, _ in colors})

# The pin that the cord of the first screen goes to and the upper edge of the card there, both in phoenix.svg.
PIN, CARD_TOP = (773.7, 445.8), 457.6

# Pins of a star and two steps from pin to pin. The number of pins is prime, so one cord comes around to each of them.
STARS = [(pins, narrow, wide) for pins in (13, 17, 19, 23, 11) for wide in range(4, pins // 2 + 1) for narrow in range(3, wide)]
# With this number no two neighbors in the list of plugins look alike. Another one would give every plugin another star.
SEED = 9751


def dye(share, colors=DYES[0]):
    """The color at a share of the way from the crest to the tail."""
    at = min(max(share, 0), 1)
    (low, first), (high, second) = next(pair for pair in zip(colors, colors[1:]) if at <= pair[1][0])
    return "#" + "".join(f"{round(a + (b - a) * (at - low) / (high - low)):02x}" for a, b in zip(first, second))


def dyes():
    """The colors of every stop in every dye, for site.js."""
    return [[dye(at, colors) for at in STOPS] for colors in DYES]


def gradients():
    """The dye on the bird, on the cards and on the cord between them. The others take their stops from the first."""
    stops = "".join(f'<stop offset="{at:g}" stop-color="{dye(at)}"/>' for at in STOPS)
    run = 312 + (PIN[0] - 312) / 0.16
    along = {"wound": (255, 325), "wound-left": (79, 9), "run": (number(run), 312)}
    others = "".join(f'<linearGradient id="{name}" href="#dye" x1="{a}" y1="0" x2="{b}" y2="0"/>' for name, (a, b) in along.items())
    return f'<linearGradient id="dye" gradientUnits="userSpaceOnUse" x1="0" y1="30" x2="0" y2="575">{stops}</linearGradient>{others}'


def number(value):
    return f"{value:.1f}".removesuffix(".0")


def _way(points):
    return "M" + "L".join(f"{number(x)} {number(y)}" for x, y in points)


def _pins(points):
    return "".join(f'<use href="#pin" x="{number(x)}" y="{number(y)}"/>' for x, y in points)


def _strung(way, pins, color=""):
    """A cord around its pins, with its shadow on the board and a dark edge that parts it from the cords below."""
    look = f' style="--cord:{color}"' if color else ""
    return f'<path class="shade" d="{way}"/><g{look}><path class="edge" d="{way}"/><path class="cord" d="{way}"/></g>{pins}'


def _card_shape(width, height, left, right, deep):
    """Cardboard with a waist between `left` and `right`, the cord is wound there."""
    top = (
        f"H{left - 2}Q{left} 0 {left + 0.6} 2.2Q{left + 1.4} {deep} {left + 4} {deep}"
        f"H{right - 4}Q{right - 1.4} {deep} {right - 0.6} 2.2Q{right} 0 {right + 2} 0"
    )
    bottom = (
        f"H{right + 2}Q{right} {height} {right - 0.6} {height - 2.2}Q{right - 1.4} {height - deep} {right - 4} {height - deep}"
        f"H{left + 4}Q{left + 1.4} {height - deep} {left + 0.6} {height - 2.2}Q{left} {height} {left - 2} {height}"
    )
    return f"M3 0{top}H{width - 3}Q{width} 0 {width} 3V{height - 3}Q{width} {height} {width - 3} {height}{bottom}H3Q0 {height} 0 {height - 3}V3Q0 0 3 0Z"


def _paper(shape, paint, on_top=""):
    """A piece of paper and the shadow it casts. style.css says how far from the paper the shadow falls."""
    return (
        f'<path class="cast" d="{shape}" fill="{SHADOW}" fill-opacity=".42"/>'
        f'<path d="{shape}" fill="url(#{paint})" stroke="#6b5228" stroke-opacity=".5" stroke-width=".8"/>{on_top}'
    )


def _windings(left, right, height, deep, colors):
    """`colors` are those of the turns, one after the other."""
    step = (right - left - 13) / (len(colors) - 1)
    lines = []
    for i, color in enumerate(colors):
        x = left + 6.5 + i * step
        way = f"M{number(x - 0.6)} {number(deep - 1.6)}Q{number(x)} {number(height / 2)} {number(x + 0.6)} {number(height - deep + 1.6)}"
        lines.append(f'<path d="{way}" stroke="{color}"/>')
    dark = re.sub(r' stroke="[^"]+"', "", "".join(lines))
    return (
        '<g fill="none" stroke-linecap="round" stroke-width="2.2">'
        f'<g stroke="#05181e" stroke-opacity=".5" stroke-width="3" transform="translate(1 0)">{dark}</g>{"".join(lines)}</g>'
    )


def _symbol(name, size, drawn):
    return f'<symbol id="{name}" viewBox="0 0 {size}" overflow="visible">{drawn}</symbol>'


def card():
    """The main button of the installer: a card with the dyed cord of the phoenix on it. The one on the first screen
    comes in two layers, so that its cord leaves from under the last turns. The other one has its cord at the left end,
    where it comes down from above. The hole is for the loop of a tag."""
    paper = _paper(_card_shape(336, 70, 255, 325, 5), "ivory")
    left = _paper(_card_shape(336, 70, 9, 79, 5), "ivory")
    wound, wound_left = _windings(255, 325, 70, 5, ["url(#wound)"] * 27), _windings(9, 79, 70, 5, ["url(#wound-left)"] * 27)
    hole = '<circle cx="330.7" cy="35" r="2.9" fill="#0f3b45" stroke="#8a6430" stroke-width="1.3"/>'
    layers = {"card": paper + wound, "card-paper": paper, "card-cord": wound, "card-left": left + wound_left, "card-hole": hole}
    return "".join(_symbol(name, "336 70", drawn) for name, drawn in layers.items())


def leaving_card():
    """The card on the first screen. Its cord starts at the last turn and goes to a pin of the bird."""
    pin = f"{number(PIN[0])} {number(PIN[1] - CARD_TOP)}"
    way = f"M318.6 36.7C421 62.5 492 50.1 586 38.4S714 4.4 {pin}"
    shadow, dark, run = (f'<path class="run{kind}" d="{way}"/>' for kind in (" shadow", " dark", ""))
    layers = f'{shadow}<use href="#card-paper"/>{dark}{run}<use href="#card-cord"/>'
    return f'<svg viewBox="0 0 336 70" aria-hidden="true"><g class="wide">{layers}</g><use class="small" href="#card-left"/></svg>'


def cord_down():
    """The same cord on a small screen: it leaves the pin between two feathers of the tail and goes down beside the words to
    the card. The boxes of the bend and of the straight part are stretched, style.css knows their places."""
    drawn = []
    for part, way in (("bend", "M100 0C78 5 47 12 28 24S0 50 0 100"), ("line", "M0 0V100")):
        paths = (f'<path class="run shadow" d="{way}"/>', f'<path class="run dark" d="{way}"/><path class="run" d="{way}"/>')
        drawn.append([f'<svg class="down {part}{kind}" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">{path}</svg>' for kind, path in zip((" dim", ""), paths)])
    return "".join(svg for layer in zip(*drawn) for svg in layer)


def pin():
    """The pin that holds the cord of the first screen lies on top of it."""
    return f'<svg class="phoenix over" viewBox="0 0 1360 626" aria-hidden="true">{_pins([PIN])}</svg>'


def torn():
    """A cord that comes in from the right, goes around a pin and ends there, with the threads apart."""
    way = "M4000 -180C1900 96 900 62 240 58.5A11.5 11.5 0 0 0 228.5 70C228.5 150 250 226 226 322"
    hairs = "".join(f"M226.5 320q{bend} {y / 2} {x} {y}" for bend, x, y in ((-3, -22, 34), (-7, -9, 46), (-1, 3, 42), (6, 15, 40), (6, 24, 26)))
    ways = "".join(f'<path class="run{kind}" d="{way}"/><path class="run hair{kind}" d="{hairs}"/>' for kind in (" shadow", " dark", ""))
    return f'<svg class="torn" viewBox="0 0 480 380" aria-hidden="true">{ways}<use href="#pin" transform="translate(240 70) scale(3.4)"/></svg>'


def tag():
    """The tag that hangs on the card. One half of its loop lies on both, the other one is behind them."""
    shape = "M20 0H164.5Q168 0 168 3.5V52.5Q168 56 164.5 56H20L2 39Q0 37 0 34V22Q0 19 2 17Z"

    def strand(way):
        return f'<g class="strand" fill="none" stroke-linecap="round"><path d="{way}" stroke="#05181e" stroke-opacity=".55" stroke-width="3.2"/><path d="{way}" stroke="#f1e9d7" stroke-width="2"/></g>'

    hole = '<circle cx="14" cy="28" r="4.4" fill="#0f3b45" stroke="#8a6430" stroke-width="1.6"/>'
    behind, above = strand("M-32.2 28C-20 43 2 41 14 28"), strand("M-32.2 28C-20 13 2 15 14 28")
    return _symbol("tag-behind", "168 56", behind) + _symbol("tag", "168 56", _paper(shape, "kraft", hole) + above)


def corners():
    """Photo corners. Straight cords between the pins of two edges bend into a curve."""
    count, step, room, reach = 6, 11, 12, 7
    size = room + (count + 1) * step
    symbols = []
    for name in ("tl", "tr", "bl", "br"):

        def place(x, y, name=name):
            return (size - x if name[1] == "r" else x, size - y if name[0] == "b" else y)

        along = [place(room + (i + 1) * step, room - reach) for i in range(count)]
        down = [place(room - reach, room + (i + 1) * step) for i in range(count)]
        ways = [(a, b) if i % 2 == 0 else (b, a) for i, (a, b) in enumerate(zip(along, reversed(down)))]
        drawn = _strung(_way([point for pair in ways for point in pair]), _pins(along + down))
        symbols.append(_symbol(f"corner-{name}", f"{size} {size}", drawn))
    return "".join(symbols)


def spool(colors):
    """A small card with cord in the colors of a theme."""
    wound = [colors[i * len(colors) // 25] for i in range(25)]
    return f'<svg viewBox="0 0 104 40" aria-hidden="true">{_paper(_card_shape(104, 40, 11, 93, 4), "ivory", _windings(11, 93, 40, 4, wound))}</svg>'


def _stars(slug, index, count):
    """Two stars around one ring of pins, with their colors. The shape comes from the name, so that a new plugin changes
    nobody else's. The color comes from the place in the list."""
    mark = int.from_bytes(hashlib.sha256(f"{SEED}{slug}".encode()).digest()[:8], "big")
    mark, shape = divmod(mark, len(STARS))
    mark, tilt = divmod(mark, 3)
    (pins, narrow, wide), flat, turn = STARS[shape], 1 - 0.09 * tilt, math.radians(mark % 180)
    ring = []
    for i in range(pins):
        x, y = 104 * math.cos(math.tau * i / pins), 104 * flat * math.sin(math.tau * i / pins)
        ring.append((120 + x * math.cos(turn) - y * math.sin(turn), 120 + x * math.sin(turn) + y * math.cos(turn)))
    share = index / max(count - 1, 1)
    inner, outer = (_way([ring[i * step % pins] for i in range(pins + 1)]) for step in (wide, narrow))
    return ring, (inner, dye(share + (0.14 if share < 0.5 else -0.14))), (outer, dye(share))


def knot(slug, index, count):
    """The mark of a plugin. The tail of the phoenix ends in three such stars."""
    ring, inner, outer = _stars(slug, index, count)
    return f'<svg class="knot" viewBox="0 0 240 240" aria-hidden="true">{_strung(inner[0], "", inner[1])}{_strung(outer[0], _pins(ring), outer[1])}</svg>'


def star(slug, index, count):
    """The same mark next to a name, small and without pins."""
    _, *stars = _stars(slug, index, count)
    ways = "".join(f'<path d="{way}" stroke="{color}"/>' for way, color in stars)
    return f'<svg class="star" viewBox="0 0 240 240" aria-hidden="true">{ways}</svg>'


def thread(plugins, every):
    """A bar of windings, one for each plugin."""
    return f'<span class="thread" style="--n:{plugins};--all:{every}" aria-hidden="true"></span>'


def held(picture, color=""):
    """A picture on the board, held by four corners of cord."""
    name = escape(f"hold {color}".strip())
    hold = "".join(f'<svg class="{name} {corner}" aria-hidden="true"><use href="#corner-{corner}"/></svg>' for corner in ("tl", "tr", "bl", "br"))
    return f'<div class="pinned">{picture}{hold}</div>'


# Where the free end of a loop goes: whether the loop is turned over from left to right and from top to bottom, and whether its end leaves to the side.
TAILS = {
    "down right": (1, 1, False),
    "down left": (-1, 1, False),
    "up right": (1, -1, False),
    "up left": (-1, -1, False),
    "right": (1, -1, True),
    "left": (-1, -1, True),
}


def loop(spot, size, tail=("down right", 22)):
    """A cord laid once around the middle `spot` of a picture, its ends cross and one of them is pinned. `spot` is x, y, half the width and half the height, `tail` where that end goes and how long it is."""
    x, y, wide, high = spot
    width, height = size
    across, along, aside = TAILS[tail[0]]
    end, steps = -math.atan2(4 * high, wide) if aside else 0.147, 60
    # The way around is a bit longer than a circle and gets wider, like a cord that somebody has put down by hand.
    turns = [(end - 7.05 * (1 - i / steps), 1 + 0.16 * i / steps) for i in range(steps + 1)]
    way = [(x + across * wide * far * math.cos(turn), y + along * high * far * math.sin(turn)) for turn, far in turns]
    (ax, ay), (bx, by) = way[-2:]
    long = tail[1] / math.hypot(bx - ax, by - ay)
    way.append((bx + (bx - ax) * long, by + (by - ay) * long))
    return f'<svg class="pointer" viewBox="0 0 {width} {height}" aria-hidden="true">{_strung(_way(way), _pins([way[-1]]))}</svg>'


def pointer(rows, size):
    """One cord from the pins at `rows` of a picture to the pin of its caption, that hangs to the right of the picture."""
    width, height = size
    end = (width + 138, height / 2)
    pins = [(132, y) for y in rows]
    way = _way([point for pin in pins for point in (pin, end)])
    return f'<svg class="pointer" viewBox="0 0 {width} {height}" aria-hidden="true">{_strung(way, _pins([*pins, end]))}</svg>'
