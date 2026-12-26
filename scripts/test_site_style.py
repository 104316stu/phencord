import math
import re
import unittest

import build_site as site
import site_cord as cord

STYLE, SCRIPT = ((site.ROOT / site.SITE / name).read_text(encoding="utf-8") for name in ("style.css", "site.js"))
# Where the cord of the first screen starts on the card, and where the loop of the tag goes through it.
START, HOLE, CARD_HOLE = (318.6, 36.7), (14, 28), (-32.2, 28)
PIN = (cord.PIN[0], cord.PIN[1] - cord.CARD_TOP)
UNDER_THE_MOUSE, PRESSED = 1, -0.6


def parts(text, ends):
    """`text` without what is between brackets, cut at every `ends`."""
    found, depth = [""], 0
    for letter in text:
        depth += (letter == "(") - (letter == ")")
        if letter in ends and not depth:
            found.append("")
        else:
            found[-1] += letter
    return [part.strip() for part in found if part.strip()]


def look(*selectors):
    """What rules of one line in style.css say together."""
    rules = [re.search(rf"^{re.escape(selector)} {{ (.*) }}$", STYLE, re.MULTILINE)[1] for selector in selectors]
    return dict(re.findall(r"([\w-]+): ([^;]+);", " ".join(rules)))


def number(text, own=0, frame=0, **given):
    """A length or a number of style.css in points of the drawings. One em is 16 of them, a percent is one of its `own` width
    and a cqw one of the width of the `frame`."""
    text = re.sub(r"var\(--([a-z]+)(?:, 0)?\)", lambda name: f"({given[name[1]]})", text)
    for unit, points in {"em": 16, "px": 1, "%": own / 100, "cqw": frame / 100}.items():
        text = re.sub(rf"(?<=\d){unit}", f" * {points}", text)
    return eval(text.replace("calc", ""), {"__builtins__": {}, "round": lambda length, step: math.floor(length / step + 0.5) * step})


def moved(selectors, point, **given):
    """Where style.css puts a point of a drawing."""
    rule = look(*selectors)
    x0, y0 = (number(part) for part in parts(rule.get("transform-origin", "0px 0px"), " "))
    x, y = point[0] - x0, point[1] - y0
    for step in reversed(parts(rule["transform"], " ")):
        name, _, inside = step.partition("(")
        a, b, c, d, e, f = (1, 0, 0, 1, 0, 0)
        numbers = [number(part, **given) for part in parts(inside.removesuffix(")"), ",")]
        if name == "translate":
            e, f = numbers
        else:
            a, b, c, d, e, f = numbers
        x, y = a * x + c * y + e, b * x + d * y + f
    return x + x0, y + y0


class MotionTests(unittest.TestCase):
    def assertNear(self, first, second):
        for a, b in zip(first, second, strict=True):
            self.assertAlmostEqual(a, b, delta=0.05)

    def lift(self, up):
        return [number(part, up=up) for part in parts(look(".card, .tag > *")["translate"], " ")]

    def test_the_drawings_are_where_the_style_expects_them(self):
        self.assertIn(f'd="M{START[0]} {START[1]}C', cord.leaving_card())
        self.assertIn(f"{cord.number(PIN[0])} {cord.number(PIN[1])}\"", cord.leaving_card())
        self.assertEqual(len(re.findall(rf'd="M{CARD_HOLE[0]} {CARD_HOLE[1]}C[^"]+ {HOLE[0]} {HOLE[1]}"', cord.tag())), 4)

    def test_the_card_rises_and_goes_down(self):
        (x, y), (x_down, y_down) = self.lift(UNDER_THE_MOUSE), self.lift(PRESSED)
        self.assertTrue(x < 0 and y < 0 and x_down > 0 and y_down > 0)
        self.assertEqual(self.lift(0), [0, 0])
        # The higher the paper, the farther its shadow.
        far = [moved([".cast"], (0, 0), up=up) for up in (PRESSED, 0, UNDER_THE_MOUSE)]
        self.assertEqual(far[1], (5, 7))
        self.assertTrue(far[0] < far[1] < far[2] and far[0][0] > 0 and far[0][1] > 0)

    def test_the_cord_stays_on_the_card_and_on_the_pin_of_the_bird(self):
        for up in (0, UNDER_THE_MOUSE, PRESSED):
            dx, dy = self.lift(up)
            self.assertNear(moved([".wide .run"], START, up=up), START)
            self.assertNear(moved([".wide .run"], PIN, up=up), (PIN[0] - dx, PIN[1] - dy))
            # Its shadow is as far away as the one of the card at this end, and where it was at the other.
            near, rest, now = moved([".wide .run", ".wide .shadow"], START, up=up), moved([".cast"], (0, 0), up=0), moved([".cast"], (0, 0), up=up)
            self.assertNear(near, (START[0] + 6 + now[0] - rest[0], START[1] + 9 + now[1] - rest[1]))
            self.assertNear(moved([".wide .run", ".wide .shadow"], PIN, up=up), (PIN[0] + 6 - dx, PIN[1] + 9 - dy))

    def test_the_loop_stays_in_the_holes_of_the_card_and_of_the_tag(self):
        for card, tag in ((0, 0), (UNDER_THE_MOUSE, 0), (0, UNDER_THE_MOUSE), (PRESSED, 0), (0, PRESSED), (UNDER_THE_MOUSE, UNDER_THE_MOUSE)):
            pull = number(look(".strand")["--pull"], card=card, tag=tag)
            (x, y), (x_tag, y_tag) = self.lift(card), self.lift(tag)
            self.assertNear(moved([".strand"], HOLE, pull=pull), HOLE)
            self.assertNear(moved([".strand"], CARD_HOLE, pull=pull), (CARD_HOLE[0] + x - x_tag, CARD_HOLE[1] + y - y_tag))

    def test_in_narrow_windows_the_card_stays_below_the_cord_that_comes_down_to_it(self):
        narrow = STYLE.partition("@media (max-width: 60rem) {")[2].partition("\n}")[0]
        way = parts(re.search(r"\.hero \.card \{[^}]* translate: ([^;]+);", narrow)[1], " ")
        for up in (0, UNDER_THE_MOUSE, PRESSED):
            self.assertEqual([number(part, up=up) for part in way], [0, self.lift(up)[1]])
        # The cord ends behind the card, also when the first turn on it has gone down with the card.
        end = number(re.search(r"\.hero \.down\.line \{[^}]* height: calc\(100% \+ ([\d.]+em) \+ 1px\);", narrow)[1])
        turn = float(re.search(r'<symbol id="card-left".*?<g fill="none".*?<path d="M[\d.]+ ([\d.]+)Q', cord.card())[1])
        self.assertGreater(end, turn + self.lift(PRESSED)[1])

    def test_nothing_moves_for_people_who_asked_for_less_motion(self):
        calm = re.sub(r"@media \(prefers-reduced-motion: no-preference\) \{.*?\n\}", "", STYLE, flags=re.DOTALL)
        self.assertNotEqual(calm, STYLE)
        self.assertNotIn("animation:", calm)
        self.assertNotIn("transition: --", calm)


class CompareTests(unittest.TestCase):
    def test_the_picture_stays_and_is_cut_at_the_cord(self):
        rounded = re.search(r"@supports \(width: round\(1px, 1px\)\) \{ \.compare \.frame \{ --at: ([^;]+); \} \}", STYLE)[1]
        cord_width = number(look(".pull")["width"])
        for at in (look(".compare .frame")["--at"], rounded):
            for frame, to, rest in ((1120, 46, 0), (931.95, 20, 0), (931.95, 73.37, -12.5), (350, 100, 3), (350, 0, 0)):
                place = number(at, frame=frame, to=to, rest=rest)
                self.assertAlmostEqual(place, (to + rest) * frame / 100, delta=0.5)
                box = number(look(".compare .with")["translate"], own=frame, at=place)
                self.assertAlmostEqual(frame + box, place, places=6)
                self.assertAlmostEqual(box + number(look(".compare .with img")["translate"], own=frame, at=place), 0, places=6)
                self.assertAlmostEqual(number(look(".pull")["translate"], own=cord_width, at=place) + cord_width / 2, place, places=6)
                # On a whole pixel it is sharp. On the way it takes every place, else it would jerk.
                if at == rounded and not rest:
                    self.assertEqual(place, round(place))

    def test_a_pull_paints_nothing_again(self):
        self.assertEqual(look(".compare .with, .compare .with img, .pull"), {"will-change": "translate"})

    def test_pictures_stay_sharp_in_layers_of_their_own(self):
        self.assertRegex(look(".stack img")["background"], r"^rgb\(0 0 0 / 0\.\d*[1-9]\)$")


class ScriptTests(unittest.TestCase):
    def test_the_style_knows_every_class_that_the_script_gives(self):
        given = {name for words in re.findall(r"classList\.add\(([^)]+)\)", SCRIPT) for name in re.findall(r"'([\w-]+)'", words)} | set(re.findall(r"className = '([\w-]+)'", SCRIPT))
        self.assertGreaterEqual(given, {"fades", "shown", "coming", "copy"})
        for name in given:
            self.assertRegex(STYLE, rf"\.{name}\b", name)


if __name__ == "__main__":
    unittest.main()
