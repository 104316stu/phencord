import json
import shutil
import subprocess
import unittest
from pathlib import Path

SITE_JS = Path(__file__).resolve().parent.parent / "docs" / "site" / "site.js"

# A page with one command and one address of a theme, and a browser around it. It prints what the visitor sees.
PAGE = """
const [script, clipboard] = [require('fs').readFileSync(process.argv[1], 'utf8'), process.argv[2]];
const buttons = [], copied = [], timers = [], classes = [];
const element = (text) => ({
  textContent: text,
  classList: { add: (name) => classes.push(name) },
  after: (button) => buttons.push(button),
  closest: () => element(''),
  parentElement: { after: (button) => buttons.push(button) },
  addEventListener(name, run) { this[name] = run; },
});
const found = { '.steps pre code': element(' command '), '.addresses code': element(' address ') };
const document = {
  querySelector: () => null,
  querySelectorAll: (selector) => Object.keys(found).filter((name) => selector.startsWith(name)).map((name) => found[name]),
  createElement: () => element(''),
};
const navigator = { userAgent: '' };
if (clipboard !== 'none') navigator.clipboard = { writeText: async (text) => {
  if (clipboard === 'refuses') throw new Error('NotAllowedError');
  copied.push(text);
} };
new Function('document', 'navigator', 'setTimeout', script)(document, navigator, (run, wait) => timers.push([run, wait]));
(async () => {
  const words = () => buttons.map((button) => button.textContent);
  const before = words();
  for (const button of buttons) await button.click();
  const after = words(), waits = timers.map(([, wait]) => wait);
  for (const [run] of timers) run();
  console.log(JSON.stringify({ before, after, waits, later: words(), copied, classes }));
})();
"""


@unittest.skipUnless(shutil.which("node"), "site.js needs Node.js to run")
class CopyButtonTests(unittest.TestCase):
    def click(self, clipboard):
        done = subprocess.run(["node", "-e", PAGE, str(SITE_JS), clipboard], capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_a_click_copies_and_says_so_for_two_seconds(self):
        words = ["Copy", "Copy address"]
        self.assertEqual(
            self.click("works"),
            {"before": words, "after": ["Copied", "Copied"], "waits": [2000, 2000], "later": words, "copied": ["command", "address"], "classes": ["copied"]},
        )

    def test_a_refusal_gets_an_answer(self):
        seen = self.click("refuses")
        self.assertEqual((seen["after"], seen["waits"], seen["copied"]), (["Not copied", "Not copied"], [2000, 2000], []))
        self.assertEqual(seen["later"], seen["before"])

    def test_without_a_clipboard_the_addresses_stay_in_sight(self):
        seen = self.click("none")
        self.assertEqual((seen["before"], seen["classes"]), ([], []))

# Three pictures below their spools. The steps say what happens one after the other: somebody chooses a picture, its file is
# ready, it has come through. It prints the classes of the pictures after every step.
CHOICE = """
const [script, steps, isCalm] = [require('fs').readFileSync(process.argv[1], 'utf8'), process.argv[2].split(' '), process.argv[3] === 'calm'];
const listed = () => { const names = new Set(); return { names, add: (...more) => more.forEach((name) => names.add(name)), remove: (...less) => less.forEach((name) => names.delete(name)) }; };
const inputs = [{ checked: true }, { checked: false }, { checked: false }], waiting = {}, long = [];
const later = (name) => new Promise((ok) => (waiting[name] = [...(waiting[name] ?? []), ok]));
const pictures = inputs.map((_, i) => ({ classList: listed(), decode: () => later(`ready${i}`), animate: (_, { duration }) => (long.push(duration), { finished: later(`done${i}`) }) }));
const stack = { children: pictures, classList: listed() };
const choice = { querySelector: () => stack, querySelectorAll: () => inputs, addEventListener(name, run) { this[name] = run; } };
const document = { querySelector: () => null, querySelectorAll: (selector) => (selector === '.choice' ? [choice] : []) }, page = {};
new Function('document', 'navigator', 'matchMedia', 'addEventListener', script)(document, { userAgent: '' }, () => ({ matches: isCalm }), (name, run) => (page[name] = run));
(async () => {
  const seen = [], see = () => seen.push(pictures.map((picture) => [...picture.classList.names].join(' ')));
  see();
  for (const step of steps) {
    const which = step.at(-1);
    if (step.startsWith('choose')) {
      inputs.forEach((input, i) => (input.checked = i === +which));
      (step.startsWith('chooseback') ? page.pageshow : choice.change)();
    } else (waiting[step] ?? []).splice(0).forEach((ok) => ok());
    await new Promise((ok) => setImmediate(ok));
    see();
  }
  console.log(JSON.stringify({ seen, long, stack: [...stack.classList.names] }));
})();
"""
FIRST, SECOND, THIRD = ["shown", "", ""], ["", "shown", ""], ["", "", "shown"]


@unittest.skipUnless(shutil.which("node"), "site.js needs Node.js to run")
class ChoiceTests(unittest.TestCase):
    def see(self, steps, motion="any"):
        done = subprocess.run(["node", "-e", CHOICE, str(SITE_JS), steps, motion], capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_the_picture_before_stays_until_the_new_one_has_come_through(self):
        answer = self.see("choose1 ready1 done1")
        self.assertEqual(answer["seen"], [FIRST, FIRST, ["shown", "shown coming", ""], SECOND])
        self.assertEqual((answer["stack"], answer["long"]), (["fades"], [250]))

    def test_only_the_last_of_several_quick_choices_comes_through(self):
        coming = ["shown", "shown coming", ""]
        self.assertEqual(self.see("choose1 ready1 choose2 ready2 choose0 ready0 done1 done0")["seen"], [FIRST, FIRST, coming, coming, coming, coming, coming, ["shown coming", "shown", ""], FIRST])

    def test_a_slow_file_does_not_hold_up_the_next_choice(self):
        self.assertEqual(self.see("choose1 choose2 ready2 done2 ready1")["seen"], [FIRST, FIRST, FIRST, ["shown", "", "shown coming"], THIRD, THIRD])

    def test_the_way_back_to_the_picture_that_is_just_coming(self):
        self.assertEqual(self.see("choose1 ready1 choose0 ready0 choose1 ready1 done1")["seen"][-1], SECOND)

    def test_the_same_picture_chosen_again_before_it_is_there(self):
        for steps in ("choose1 choose0 choose1 ready1 done1", "choose1 chooseback1 ready1 done1", "choose1 ready1 choose2 ready2 choose0 ready0 choose2 ready2 done1 done2"):
            self.assertEqual(self.see(steps)["seen"][-1], THIRD if steps.endswith("2") else SECOND, steps)

    def test_a_choice_that_the_browser_brings_back_is_shown(self):
        self.assertEqual(self.see("chooseback2 ready2 done2")["seen"][-1], THIRD)

    def test_people_who_asked_for_less_motion_get_it_at_once(self):
        self.assertEqual(self.see("choose1 ready1 done1", "calm")["long"], [0])


# The first page with its bird. The steps say what happens: the living bird is there, the drawing has laid its cord, some time
# passes, the bird is in the air, it is gone because something went wrong, somebody clicks. It prints after every step whether
# the living bird is shown in place of the drawing, and in the end what the bird was asked for and what is left of its flight.
BIRD = """
const [script, steps] = [require('fs').readFileSync(process.argv[1], 'utf8'), process.argv[2].split(' ')];
const listed = () => { const names = new Set(); return { names, add: (name) => names.add(name), remove: (name) => names.delete(name) }; };
const element = (more) => ({ style: { set: {}, setProperty(name, value) { this.set[name] = value; }, removeProperty(name) { delete this.set[name]; } }, addEventListener(name, run) { this[name] = run; }, ...more });
let laid; const timers = [], asked = [], marks = new Set(), stops = [{ style: {} }, { style: {} }];
const card = element({ href: 'https://x/download/y', dataset: {}, querySelector: () => ({}) }), touch = element({});
const hero = element({ classList: listed(), querySelector: () => card, getAnimations: () => [{ animationName: 'lay', finished: new Promise((ok) => (laid = ok)) }] });
const stage = element({ offsetWidth: 860, closest: () => hero, toggleAttribute: (name) => marks.add(name), removeAttribute: (name) => marks.delete(name) });
const hint = element({ dataset: { dyes: '[["a","b"],["c","d"]]' }, parentElement: element({ classList: listed() }) });
const bird = new Proxy({}, { get: (_, name) => (...with_) => { asked.push(name); return Promise.resolve({ laid: 1 }); } });
const found = { '.hint': hint, '.bird': stage, '.hero .touch': touch };
const document = { querySelector: (selector) => found[selector] ?? null, querySelectorAll: (selector) => (selector === '#dye stop' ? stops : []) };
new Function('document', 'navigator', 'matchMedia', 'setTimeout', script)(document, { userAgent: '' }, () => ({ matches: false }), (run) => timers.push(run));
(async () => {
  const shown = [];
  const what = {
    ready: () => void stage['bird:ready']({ detail: { bird } }),
    laid: () => laid(),
    wait: () => timers.splice(0).forEach((run) => run()),
    air: () => void stage['bird:air']({ detail: { head: [500, 90, 0.5], up: true, flown: false } }),
    gone: () => stage['bird:gone'](),
    click: () => hint.click(),
  };
  for (const step of steps) {
    what[step]();
    for (let i = 0; i < 3; i++) await new Promise((ok) => setImmediate(ok));
    shown.push(hero.classList.names.has('alive'));
  }
  console.log(JSON.stringify({ shown, asked, color: stops[0].style.stopColor ?? null, head: '--head' in stage.style.set, marks: [...marks] }));
})();
"""


@unittest.skipUnless(shutil.which("node"), "site.js needs Node.js to run")
class BirdTests(unittest.TestCase):
    def see(self, steps):
        done = subprocess.run(["node", "-e", BIRD, str(SITE_JS), steps], capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_the_living_bird_takes_its_place_when_the_drawing_is_done(self):
        seen = self.see("ready laid wait wait click")
        self.assertEqual(seen["shown"], [False, False, True, True, True])
        self.assertEqual((seen["asked"], seen["color"]), (["setPreset", "setPalette", "playChord", "nextDye"], None))

    def test_a_bird_that_is_gone_before_it_was_shown_leaves_the_drawing(self):
        for steps in ("ready gone laid wait wait click", "ready laid gone wait wait click"):
            seen = self.see(steps)
            self.assertEqual((set(seen["shown"]), seen["asked"], seen["color"]), ({False}, ["setPreset", "setPalette"], "c"), steps)

    def test_nobody_plays_on_a_bird_that_is_gone(self):
        self.assertEqual(self.see("ready laid wait gone wait")["asked"], ["setPreset", "setPalette"])

    def test_a_bird_that_is_gone_on_its_flight_leaves_nothing_behind(self):
        self.assertTrue(self.see("ready laid wait wait air")["head"])
        seen = self.see("ready laid wait wait air gone click")
        self.assertEqual((seen["shown"][-1], seen["head"], seen["marks"], seen["color"]), (False, False, [], "c"))
        self.assertNotIn("nextDye", seen["asked"])


# The comparison with its cord at 66 hundredths. The steps say what happens: the mouse or a finger goes down, it pulls the cord
# somewhere, it is let go, and some milliseconds pass. It prints the place that the cord gets, where one sees it after every
# step, every way that it glides, in hundredths of the width and in milliseconds, and where the browser thinks that it is.
COMPARE = """
const [script, steps, isCalm] = [require('fs').readFileSync(process.argv[1], 'utf8'), process.argv[2].split(' '), process.argv[3] === 'calm'];
const exact = (number) => +number.toFixed(3), places = [], glides = [], seen = [], running = new Set();
let to = 66, now = 1000;
// The youngest one counts, and when it ends an older one that still runs counts again.
const rest = () => [...running].filter((glide) => now < glide.end).map(({ way, end, long }) => (way * (end - now)) / long).at(-1) ?? 0;
const frame = {
  style: { setProperty: (name, value) => places.push((to = +value)) },
  animate({ '--rest': way }, { duration }) {
    const glide = { way: way[0], long: duration, end: now + duration };
    glides.push([...way, duration].map(exact)), running.add(glide);
    return { cancel: () => running.delete(glide) };
  },
};
const input = { value: '46', parentElement: frame, addEventListener(name, run) { this[name] = run; } };
const document = { querySelector: () => null, querySelectorAll: (selector) => (selector === '.compare input' ? [input] : []) };
const look = (element) => ({ getPropertyValue: (name) => (element === frame ? ` ${name === '--to' ? to : rest()}` : '') });
new Function('document', 'navigator', 'matchMedia', 'getComputedStyle', 'performance', script)(document, { userAgent: '' }, () => ({ matches: isCalm }), look, { now: () => now });
const first = +input.value;
for (const step of steps) {
  const [what, where] = step.split(':');
  if (what === 'wait') now += +where;
  else if (what === 'pull') (input.value = where), input.input();
  else if (what === 'mouse' || what === 'touch') input.pointerdown({ pointerType: what });
  else input[what]();
  seen.push(exact(to + rest()));
}
console.log(JSON.stringify({ first, places, seen, glides, last: +input.value }));
"""


@unittest.skipUnless(shutil.which("node"), "site.js needs Node.js to run")
class CompareTests(unittest.TestCase):
    def see(self, steps, motion="any"):
        done = subprocess.run(["node", "-e", COMPARE, str(SITE_JS), steps, motion], capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_a_click_makes_the_cord_glide_and_then_it_goes_along_with_the_hand(self):
        answer = self.see("mouse pull:20 wait:125 wait:125 pull:20.4 pull:21.75 change")
        self.assertEqual((answer["first"], answer["last"], answer["glides"]), (66, 21.75, [[46, 0, 250]]))
        self.assertEqual((answer["places"], answer["seen"]), ([20, 20.4, 21.75], [66, 66, 43, 20, 20.4, 21.75, 21.75]))

    def test_a_hand_on_the_cord_moves_it_at_once(self):
        self.assertEqual(self.see("mouse pull:66.2 wait:8 pull:67 wait:8 pull:70 pull:90")["seen"], [66, 66, 66.2, 67, 67, 70, 90])

    def test_every_key_makes_it_glide(self):
        self.assertEqual(self.see("pull:67 change wait:250 pull:68 change wait:250 pull:78 change")["glides"], [[-1, 0, 250], [-1, 0, 250], [-10, 0, 250]])

    def test_a_key_makes_it_glide_after_a_hand_that_changed_nothing(self):
        for hand in ("mouse", "mouse pull:90 pull:66 wait:250", "touch pointercancel", "touch pull:24.6 pointercancel"):
            answer = self.see(f"{hand} keydown pull:67 change")
            self.assertEqual((answer["places"][-1], answer["glides"][-1]), (67, [-1, 0, 250]), hand)

    def test_the_next_click_makes_it_glide_even_when_the_last_one_changed_nothing(self):
        self.assertEqual(self.see("mouse pull:50 wait:250 pull:66 mouse pull:40")["glides"], [[16, 0, 250], [26, 0, 250]])

    def test_a_cord_on_its_way_goes_on_from_where_it_is(self):
        answer = self.see("mouse pull:20 change wait:125 mouse pull:80 wait:250")
        self.assertEqual((answer["seen"], answer["glides"]), ([66, 66, 66, 43, 43, 43, 80], [[46, 0, 250], [-37, 0, 250]]))

    def test_a_hand_that_catches_the_cord_on_its_way_keeps_it(self):
        self.assertEqual(self.see("mouse pull:20 change wait:125 mouse pull:43 wait:25 pull:44")["seen"], [66, 66, 66, 43, 43, 43, 43, 44])

    def test_a_hand_that_goes_on_meanwhile_gets_the_cord_at_the_same_time(self):
        """It neither jumps nor flies past the hand."""
        answer = self.see("mouse pull:10 wait:50 pull:90 wait:100 pull:100 wait:50 pull:99 wait:50 pull:30")
        self.assertEqual(answer["seen"], [66, 66, 54.8, 54.8, 72.4, 72.4, 86.2, 86.2, 99, 30])
        self.assertEqual([glide[2] for glide in answer["glides"]], [250, 200, 100, 50])

    def test_a_finger_that_scrolls_the_page_leaves_the_cord_alone(self):
        for end in ("pointercancel", "pointercancel change"):
            answer = self.see(f"touch pull:24.6 {end}")
            self.assertEqual((answer["places"], answer["glides"], answer["last"]), ([], [], 66))

    def test_a_finger_pulls_the_cord_or_taps_somewhere(self):
        pulled, tapped = self.see("touch pull:64 pull:61 pull:59 wait:125 change"), self.see("touch pull:83 change")
        self.assertEqual((pulled["places"], pulled["seen"][-1], pulled["glides"][0]), ([61, 59], 59, [5, 0, 125]))
        self.assertEqual((tapped["places"], tapped["glides"]), ([83], [[-17, 0, 250]]))

    def test_the_mouse_and_the_keys_work_after_a_finger(self):
        self.assertEqual(self.see("touch pull:24.6 pointercancel mouse pull:30 pull:31 change pull:32 change")["places"], [30, 31, 32])

    def test_people_who_asked_for_less_motion_see_the_cord_there_at_once(self):
        answer = self.see("mouse pull:20 pull:80", "calm")
        self.assertEqual((answer["seen"], answer["glides"]), ([66, 20, 80], []))


SNOW_LOADER = """
const [script, iso, search, ownSrc, existing] = process.argv.slice(1);
const appended = [];
const FixedDate = class extends Date { constructor(...a) { super(...(a.length ? a : [iso])); } };
const head = { appendChild: (node) => appended.push({ src: node.src, async: node.async }) };
const document = {
  head,
  currentScript: ownSrc ? { getAttribute: () => ownSrc } : null,
  querySelector: (sel) => (existing === 'yes' && sel.includes('snow.js') ? {} : null),
  querySelectorAll: () => [],
  createElement: () => ({}),
};
new Function('document', 'navigator', 'location', 'Date', script)(document, { userAgent: '' }, { search }, FixedDate);
console.log(JSON.stringify(appended));
"""


@unittest.skipUnless(shutil.which("node"), "site.js needs Node.js to run")
class HolidaySnowLoaderTests(unittest.TestCase):
    def loaded(self, iso, search="", own_src="site.js", existing="no"):
        done = subprocess.run(["node", "-e", SNOW_LOADER, SITE_JS.read_text(encoding="utf-8"), iso, search, own_src, existing], capture_output=True, text=True, encoding="utf-8", timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_snow_is_not_fetched_outside_the_holidays(self):
        for iso in ("2026-12-14T12:00:00", "2027-01-26T12:00:00", "2027-07-01T12:00:00"):
            self.assertEqual(self.loaded(iso), [], iso)

    def test_snow_loads_async_during_the_holidays_and_resolves_relative_paths(self):
        for iso in ("2026-12-15T12:00:00", "2026-12-25T12:00:00", "2027-01-25T12:00:00"):
            self.assertEqual(self.loaded(iso, "", "../../site.js"), [{"src": "../../snow.js", "async": True}], iso)
        self.assertEqual(self.loaded("2026-12-25T12:00:00", "", "/some/path/site.js"), [{"src": "/some/path/snow.js", "async": True}])

    def test_query_flag_overrides_the_date_and_avoids_duplicates(self):
        self.assertEqual(self.loaded("2027-07-01T12:00:00", "?newyear=1"), [{"src": "snow.js", "async": True}])
        self.assertEqual(self.loaded("2026-12-25T12:00:00", "?newyear=0"), [])
        self.assertEqual(self.loaded("2026-12-25T12:00:00", "", "site.js", "yes"), [])


if __name__ == "__main__":
    unittest.main()
