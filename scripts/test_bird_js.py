import json
import shutil
import subprocess
import unittest
from pathlib import Path

BIRD_JS = Path(__file__).resolve().parent.parent / "docs" / "site" / "bird.js"

# Headless Node harness for docs/site/bird.js (ES module) with controllable DOM, rAF, observers, and WASM mock.
BIRD = """
import { pathToFileURL } from 'node:url';
const [file, scenario] = process.argv.slice(1);
const calls = [], events = [], fetches = [], rafQueue = new Map(), listeners = { win: {}, doc: {} };
let nextRaf = 1, nowMs = 1000, movingFrames = scenario === 'moving' ? 3 : 1, palette = 0, w = 860, h = 620, dpr = 2, lift = 0;
let rect = scenario === 'offscreen' ? { left: 0, top: 2000, width: 860, height: 620, bottom: 2620, right: 860 } : { left: 10, top: 20, width: 860, height: 620, bottom: 640, right: 870 };
let visibility = 'visible', isCalm = scenario === 'calm' || scenario === 'wakes', resizeCb = null, ioCb = null, dprListeners = [], motionListeners = [], worker = null;

const makeEl = (tag) => {
  const el = {
    tagName: tag.toUpperCase(), dataset: {}, style: {}, children: [], _ev: {},
    setAttribute(k, v) { this[k] = v; },
    appendChild(child) { this.children.push(child); child.parent = this; return child; },
    remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); },
    getBoundingClientRect: () => rect,
    addEventListener(n, fn) { (this._ev[n] ??= []).push(fn); },
    removeEventListener(n, fn) { this._ev[n] = (this._ev[n] ?? []).filter((f) => f !== fn); },
    dispatchEvent(ev) { events.push([ev.type, ev.detail]); return true; },
    getContext: () => ({ putImageData: (...a) => calls.push(['putImageData', a[1], a[2]]) }),
  };
  if (scenario === 'worker') el.transferControlToOffscreen = () => ({});
  return el;
};
const host = makeEl('DIV');
host.dataset.bird = '';
if (scenario === 'stage') {
  host.dataset.birdStage = '.bird';
  host.closest = (selector) => (selector === '.bird' ? { getBoundingClientRect: () => ({ left: 110, top: 60, width: 430, height: 310 }) } : null);
}
const fallback = makeEl('IMG');
host.appendChild(fallback);

globalThis.CustomEvent = class { constructor(type, opts = {}) { this.type = type; this.detail = opts.detail; } };
globalThis.ImageData = class { constructor(data, width, height) { this.data = data; this.width = width; this.height = height; } };
globalThis.requestAnimationFrame = (cb) => { const id = nextRaf++; rafQueue.set(id, cb); return id; };
globalThis.cancelAnimationFrame = (id) => { rafQueue.delete(id); };
globalThis.performance = { now: () => nowMs };
globalThis.getComputedStyle = () => ({ position: 'static', getPropertyValue: (name) => (name === '--thick' ? ' 2.1' : '') });
globalThis.ResizeObserver = class { constructor(cb) { resizeCb = cb; } observe() {} disconnect() { calls.push(['ro.disconnect']); } };
globalThis.IntersectionObserver = class { constructor(cb) { ioCb = cb; } observe() {} disconnect() { calls.push(['io.disconnect']); } };
if (scenario === 'worker') globalThis.Worker = class { constructor() { worker = this; } postMessage(msg) { calls.push(['post', msg.type]); } terminate() { calls.push(['terminate']); } };
globalThis.matchMedia = (q) => ({
  matches: q.includes('reduced-motion') ? isCalm : true,
  addEventListener: (_n, fn) => { (q.includes('resolution') ? dprListeners : motionListeners).push(fn); },
  removeEventListener: () => {},
});
globalThis.window = {
  get devicePixelRatio() { return dpr; },
  innerWidth: 1280, innerHeight: 800,
  addEventListener: (n, fn) => { (listeners.win[n] ??= []).push(fn); },
};
globalThis.document = {
  baseURI: 'https://phencord.com/',
  readyState: scenario === 'defer' ? 'interactive' : 'complete',
  get visibilityState() { return visibility; },
  createElement: makeEl,
  querySelector: () => null,
  querySelectorAll: (sel) => (sel === '[data-bird]' ? [host] : []),
  addEventListener: (n, fn) => { (listeners.doc[n] ??= []).push(fn); },
  removeEventListener: (n, fn) => { listeners.doc[n] = (listeners.doc[n] ?? []).filter((f) => f !== fn); },
};
globalThis.fetch = async (url) => {
  fetches.push(url);
  if (scenario === '404') return { ok: false, status: 404 };
  return { ok: true, status: 200, clone() { return this; }, arrayBuffer: async () => new ArrayBuffer(8) };
};
if (scenario === 'no-wasm') {
  delete globalThis.WebAssembly;
} else {
  const mem = new WebAssembly.Memory({ initial: 64 });
  const exports = {
    memory: mem,
    bird_new: (calm) => (calls.push(['new', calm]), 1),
    bird_free: (id) => calls.push(['free', id]),
    bird_set_calm: (_h, c) => calls.push(['calm', c]),
    bird_resize: (_h, rw, rh, rd) => { w = Math.round(rw * rd); h = Math.round(rh * rd); calls.push(['resize', rw, rh, +rd.toFixed(2)]); },
    bird_resize_stage: (_h, rw, rh, rd, ...stage) => { w = Math.round(rw * rd); h = Math.round(rh * rd); calls.push(['stage', rw, rh, rd, ...stage]); },
    bird_head: (_h, which) => [460, 120, 1.1][which],
    bird_show_preset: (_h, p, inst) => calls.push(['preset', p, inst]),
    bird_set_look: (...a) => calls.push(['look', ...a.slice(1)]),
    bird_start_laying: (_h, d, s) => { movingFrames = 2; calls.push(['startLaying', d, s]); },
    bird_set_share: (_h, sh, sl, d) => { movingFrames = 1; calls.push(['setShare', sh, sl, d]); },
    bird_fly: () => { movingFrames = 2; calls.push(['fly']); },
    bird_land: () => { movingFrames = 1; calls.push(['land']); },
    bird_next_dye: () => { palette = (palette + 1) % 4; movingFrames = 1; calls.push(['nextDye', palette]); return palette; },
    bird_set_palette: (_h, idx) => { palette = idx % 4; calls.push(['setPalette', palette]); return palette; },
    bird_set_lost_pins: (_h, n) => { movingFrames = 1; calls.push(['lostPins', n]); },
    bird_set_unplugged: (_h, u, s) => { movingFrames = 1; calls.push(['unplugged', u, s]); },
    bird_set_knot: (_h, k) => { movingFrames = 1; calls.push(['knot', k]); },
    bird_set_eager: (_h, e) => { movingFrames = 1; calls.push(['eager', e]); },
    bird_play_chord: (_h, st, sc, ft) => { movingFrames = 1; calls.push(['chord', st, sc, ft]); },
    bird_pluck_stage: (_h, ...a) => { movingFrames = 1; calls.push(['pluck', ...a]); return 1; },
    bird_pointer_move: (_h, x, y) => { calls.push(['move', x, y]); if (x > 100 && x < 200) { movingFrames = 1; return 3; } return 0; },
    bird_pointer_leave: () => calls.push(['leave']),
    bird_click: (_h, x, y) => { calls.push(['click', x, y]); if (x > 100 && x < 200) { palette = (palette + 1) % 4; movingFrames = 1; return 1; } return 0; },
    bird_advance: (_h, dt) => { calls.push(['advance', +dt.toFixed(4)]); const m = movingFrames > 0 ? 1 : 0; if (movingFrames > 0) movingFrames -= 1; return m | 2; },
    bird_pixels_ptr: () => 0,
    bird_pixels_len: () => Math.min(w * h * 4, mem.buffer.byteLength),
    bird_width: () => w,
    bird_height: () => h,
    bird_laid_share: () => 1,
    bird_dyed_share: () => 1,
    bird_palette: () => palette,
    bird_away_pins: () => 0,
    bird_lift: () => lift,
    bird_is_over_bird: () => 0,
    bird_is_flown: () => 0,
    bird_is_calm: () => (isCalm ? 1 : 0),
  };
  globalThis.WebAssembly = {
    compileStreaming: async () => ({}),
    compile: async () => ({}),
    instantiate: async () => ({ exports }),
  };
}

const flush = async () => { for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0)); };
const stepRaf = () => {
  const list = [...rafQueue.entries()];
  rafQueue.clear();
  nowMs += 16;
  for (const [, fn] of list) fn(nowMs);
  return list.length;
};

const mod = await import(pathToFileURL(file).href);
const bird = mod.getBird(host);
await flush();

if (scenario === 'no-wasm' || scenario === 'calm' || scenario === '404') {
  const st = await bird.getState();
  console.log(JSON.stringify({ mode: host.dataset.birdMode, ready: host.dataset.birdReady ?? null, fallbackVis: fallback.style.visibility ?? '', fetches: fetches.length, children: host.children.length, stateMode: st.mode }));
} else if (scenario === 'defer') {
  const beforeLoad = fetches.length;
  for (const fn of listeners.win.load ?? []) fn();
  await flush();
  const afterLoad = fetches.length;
  const ran = stepRaf();
  console.log(JSON.stringify({ beforeLoad, afterLoad, ran, ready: host.dataset.birdReady, fallbackVis: fallback.style.visibility, events: events.map((e) => e[0]) }));
} else if (scenario === 'offscreen') {
  const initialRafs = rafQueue.size;
  ioCb([{ isIntersecting: true }]);
  const afterEnterRafs = rafQueue.size;
  stepRaf();
  console.log(JSON.stringify({ initialRafs, afterEnterRafs, ready: host.dataset.birdReady }));
} else if (scenario === 'moving') {
  const r1 = stepRaf();
  visibility = 'hidden';
  for (const fn of listeners.doc.visibilitychange ?? []) fn();
  const hiddenRafs = rafQueue.size;
  visibility = 'visible';
  for (const fn of listeners.doc.visibilitychange ?? []) fn();
  const resumedRafs = rafQueue.size;
  ioCb([{ isIntersecting: false }]);
  const awayRafs = rafQueue.size;
  ioCb([{ isIntersecting: true }]);
  stepRaf();
  stepRaf();
  stepRaf();
  const settledRafs = rafQueue.size;
  console.log(JSON.stringify({ r1, hiddenRafs, resumedRafs, awayRafs, settledRafs }));
} else if (scenario === 'stage') {
  stepRaf();
  lift = 1;
  bird.fly();
  stepRaf();
  lift = 0;
  stepRaf();
  bird.land();
  stepRaf();
  console.log(JSON.stringify({ stage: calls.filter((c) => c[0] === 'stage')[0], plain: calls.filter((c) => c[0] === 'resize').length, air: events.filter((e) => e[0] === 'bird:air').map((e) => e[1]) }));
} else if (scenario === 'calms') {
  stepRaf();
  isCalm = true;
  for (const fn of motionListeners) fn();
  const { mode } = await bird.getState();
  console.log(JSON.stringify({ mode, calm: calls.filter((c) => c[0] === 'calm'), ready: host.dataset.birdReady ?? null, events: events.map((e) => e[0]) }));
} else if (scenario === 'wakes') {
  const before = host.dataset.birdMode;
  isCalm = false;
  for (const fn of motionListeners) fn();
  const asked = bird.getState();
  await flush();
  stepRaf();
  const { mode, frames } = await asked;
  console.log(JSON.stringify({ before, mode, frames, ready: host.dataset.birdReady ?? null }));
} else if (scenario === 'worker') {
  worker.onmessage({ data: { type: 'firstFrame', data: { laid: 0.5 } } });
  const ready = host.dataset.birdReady;
  const asked = [bird.getState(), bird.readPixels()];
  worker.onerror();
  const [state, pixels] = await Promise.all(asked);
  const later = await bird.getState();
  console.log(JSON.stringify({ ready, mode: state.mode, laid: state.laid, width: pixels.width, later: later.mode, after: host.dataset.birdReady ?? null, fallbackVis: fallback.style.visibility, events: events.map((e) => e[0]) }));
} else if (scenario === 'controls') {
  bird.startLaying({ dyed: true, slack: 0.2 });
  bird.setShare(0.4, { slack: 0.5, dyed: 0 });
  bird.fly();
  bird.land();
  bird.nextDye();
  bird.setLostPins(2);
  bird.setUnplugged(true, 0.45);
  bird.setKnot(true);
  bird.setEager(true);
  stepRaf();
  const canvas = host.children.find((c) => c.tagName === 'CANVAS');
  // Mouse move over bird + click; then drag >= 14px should NOT click.
  canvas._ev.pointermove.forEach((f) => f({ clientX: 160, clientY: 120, pointerType: 'mouse' }));
  const cursorOver = canvas.style.cursor;
  canvas._ev.pointerdown.forEach((f) => f({ clientX: 160, clientY: 120, pointerType: 'mouse' }));
  canvas._ev.click.forEach((f) => f({ clientX: 162, clientY: 121, pointerType: 'mouse' }));
  canvas._ev.pointerdown.forEach((f) => f({ clientX: 160, clientY: 120, pointerType: 'mouse' }));
  canvas._ev.click.forEach((f) => f({ clientX: 200, clientY: 120, pointerType: 'mouse' }));
  // Touch drag plucks and does NOT click; short touch tap clicks and leaves pointer. The browser sends its click after both.
  canvas._ev.pointerdown.forEach((f) => f({ clientX: 140, clientY: 120, pointerType: 'touch' }));
  canvas._ev.pointermove.forEach((f) => f({ clientX: 180, clientY: 120, pointerType: 'touch' }));
  canvas._ev.pointerup.forEach((f) => f({ clientX: 180, clientY: 120, pointerType: 'touch' }));
  canvas._ev.pointerleave.forEach((f) => f({ clientX: 180, clientY: 120, pointerType: 'touch' }));
  canvas._ev.click.forEach((f) => f({ clientX: 180, clientY: 120, pointerType: 'touch' }));
  canvas._ev.pointerdown.forEach((f) => f({ clientX: 150, clientY: 120, pointerType: 'touch' }));
  canvas._ev.pointerup.forEach((f) => f({ clientX: 152, clientY: 121, pointerType: 'touch' }));
  canvas._ev.pointerleave.forEach((f) => f({ clientX: 152, clientY: 121, pointerType: 'touch' }));
  canvas._ev.click.forEach((f) => f({ clientX: 152, clientY: 121, pointerType: 'touch' }));
  // Resize and DPR change.
  rect = { left: 0, top: 0, width: 600, height: 400, bottom: 400, right: 600 };
  dpr = 1;
  resizeCb();
  for (const fn of dprListeners.splice(0)) fn();
  bird.destroy();
  console.log(JSON.stringify({
    cursorOver,
    calls: calls.map((c) => c[0]),
    clicks: calls.filter((c) => c[0] === 'click'),
    resizes: calls.filter((c) => c[0] === 'resize'),
    dyeEvents: events.filter((e) => e[0] === 'bird:dye').length,
    fallbackAfterDestroy: fallback.style.visibility,
  }));
}
"""


@unittest.skipUnless(shutil.which("node"), "bird.js needs Node.js to run")
class BirdTests(unittest.TestCase):
    def run_bird(self, scenario):
        done = subprocess.run(["node", "--input-type=module", "-e", BIRD, str(BIRD_JS), scenario], capture_output=True, text=True, encoding="utf-8", timeout=20)
        self.assertEqual(done.returncode, 0, done.stderr)
        return json.loads(done.stdout)

    def test_the_stage_may_be_smaller_than_the_canvas_and_the_page_hears_of_the_flight(self):
        seen = self.run_bird("stage")
        # Width, height, density, then where the stage begins, its scale and how thick a cord is there.
        self.assertEqual(seen["stage"][1:3] + seen["stage"][4:], [860, 620, 100, 40, 0.5, 2.1])
        self.assertEqual(seen["plain"], 0)
        # Two frames: one in the air and the one in which it is over.
        self.assertEqual([air["up"] for air in seen["air"]], [True, False])
        self.assertEqual(seen["air"][0]["head"], [460, 120, 1.1])

    def test_static_fallback_stays_without_wasm_or_under_reduced_motion_or_on_404(self):
        for scenario, mode, expected_fetches in (("no-wasm", "no-wasm", 0), ("calm", "still", 0), ("404", "fallback", 1)):
            seen = self.run_bird(scenario)
            self.assertEqual(seen["mode"], mode, scenario)
            self.assertEqual(seen["stateMode"], mode, scenario)
            self.assertIsNone(seen["ready"], scenario)
            self.assertEqual(seen["fallbackVis"], "", scenario)
            self.assertEqual(seen["fetches"], expected_fetches, scenario)
            self.assertEqual(seen["children"], 1, scenario)

    def test_wasm_loads_only_after_page_load_and_hides_fallback_on_first_frame(self):
        seen = self.run_bird("defer")
        self.assertEqual((seen["beforeLoad"], seen["afterLoad"], seen["ran"]), (0, 1, 1))
        self.assertEqual((seen["ready"], seen["fallbackVis"]), ("1", "hidden"))
        self.assertIn("bird:ready", seen["events"])

    def test_zero_frames_when_offscreen_hidden_or_settled(self):
        off = self.run_bird("offscreen")
        self.assertEqual((off["initialRafs"], off["afterEnterRafs"], off["ready"]), (0, 1, "1"))
        mov = self.run_bird("moving")
        self.assertEqual((mov["r1"], mov["hiddenRafs"], mov["resumedRafs"], mov["awayRafs"], mov["settledRafs"]), (1, 0, 1, 0, 0))

    def test_a_living_bird_holds_still_when_somebody_asks_for_less_motion(self):
        seen = self.run_bird("calms")
        self.assertEqual((seen["mode"], seen["calm"], seen["ready"]), ("main", [["calm", 1]], "1"))
        self.assertNotIn("bird:gone", seen["events"])

    def test_the_bird_comes_when_motion_is_welcome_again_and_answers_then(self):
        self.assertEqual(self.run_bird("wakes"), {"before": "still", "mode": "main", "frames": 1, "ready": "1"})

    def test_when_the_worker_fails_the_drawing_is_back_and_nobody_waits(self):
        seen = self.run_bird("worker")
        self.assertEqual((seen["ready"], seen["mode"], seen["laid"], seen["width"], seen["later"]), ("1", "fallback", 0.5, 0, "fallback"))
        self.assertEqual((seen["after"], seen["fallbackVis"], seen["events"]), (None, "", ["bird:ready", "bird:gone"]))

    def test_handles_pointer_touch_resize_and_destroy(self):
        seen = self.run_bird("controls")
        self.assertEqual(seen["cursorOver"], "pointer")
        for expected in ("startLaying", "setShare", "fly", "land", "nextDye", "lostPins", "unplugged", "knot", "eager", "leave", "free", "ro.disconnect", "io.disconnect"):
            self.assertIn(expected, seen["calls"])
        # Exactly 2 clicks: mouse click at (152, 101) and short touch tap at (142, 101); long mouse drag and touch swipe must not click.
        self.assertEqual(seen["clicks"], [["click", 152, 101], ["click", 142, 101]])
        self.assertGreaterEqual(seen["dyeEvents"], 3)
        self.assertIn(["resize", 600, 400, 1], seen["resizes"])
        self.assertEqual(seen["fallbackAfterDestroy"], "")


if __name__ == "__main__":
    unittest.main()
