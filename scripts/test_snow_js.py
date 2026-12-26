import hashlib
import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SNOW_JS = ROOT / "docs" / "site" / "snow.js"
PILE_RS = ROOT / "crates" / "phencord-host" / "src" / "lying_snow" / "pile.rs"
SNOW_RS = ROOT / "crates" / "phencord-backdrop" / "src" / "snow.rs"

# Exact SHA-256 of the 17-checkpoint golden JSON emitted by crates/phencord-host/src/lying_snow/pile.rs
# and the falling-snow summary emitted by crates/phencord-backdrop/src/snow.rs.
RUST_PILE_TEST = r'''
#[path = "__PILE__"]
mod pile;
use pile::Pile;

fn dump(tag: &str, p: &Pile, width: f32, extra: &str) {
    let stretches: Vec<String> = p.stretches(width).iter()
        .map(|s| format!("{{\"from\":{:.7},\"to\":{:.7},\"depth\":{:.7}}}", s.from, s.to, s.depth))
        .collect();
    let grains: Vec<String> = p.grains().iter()
        .map(|g| format!("{{\"x\":{:.7},\"y\":{:.7},\"r\":{:.7},\"a\":{:.7}}}", g.x, g.y, g.radius, g.alpha))
        .collect();
    println!("GOLDEN:{{\"tag\":\"{tag}\",\"extra\":{extra},\"stretches\":[{}],\"grains\":[{}]}}", stretches.join(","), grains.join(","));
}

#[test]
fn emit_golden() {
    let frame = 1.0f32 / 60.0;
    let mut p = Pile::new(42);
    dump("init", &p, 400.0, "null");
    for _ in 0..3 { p.grow(30.0); }
    dump("grow90", &p, 400.0, "null");
    let r1 = p.sweep([[150.0, -3.0], [250.0, -3.0]], frame, [400.0, 12.0]);
    dump("sweep1", &p, 400.0, if r1 { "true" } else { "false" });
    p.fall(frame);
    dump("fall1", &p, 400.0, "null");
    for _ in 0..4 { p.fall(frame); }
    dump("fall5", &p, 400.0, "null");
    p.grow(200.0);
    dump("grow200", &p, 400.0, "null");
    let r2 = p.sweep([[200.0, -100.0], [260.0, 100.0]], 1.0 / 120.0, [400.0, 12.0]);
    dump("sweep_diag", &p, 400.0, if r2 { "true" } else { "false" });
    for _ in 0..10 { p.fall(0.05); }
    dump("fall_long", &p, 400.0, "null");
    dump("resize200", &p, 200.0, "null");
    dump("resize750", &p, 750.0, "null");
    let r3 = p.sweep([[100.0, -4.0], [140.0, -4.0]], frame, [750.0, 12.0]);
    dump("sweep750", &p, 750.0, if r3 { "true" } else { "false" });
    p.grow(600.0);
    dump("regrown", &p, 750.0, "null");

    let mut f = Pile::full(7);
    let r4 = f.sweep([[20.0, -4.0], [380.0, -4.0]], frame, [400.0, 16.0]);
    dump("full_cap90", &f, 400.0, if r4 { "true" } else { "false" });
    f.fall(5.0);
    dump("fall_clamped", &f, 400.0, "null");

    let mut s = Pile::full(5);
    let r5 = s.drop_all(300.0, [40.0, 10.0]);
    dump("drop1", &s, 40.0, if r5 { "true" } else { "false" });
    let r6 = s.drop_all(300.0, [40.0, 10.0]);
    dump("drop2", &s, 40.0, if r6 { "true" } else { "false" });
    s.grow(-50.0);
    let r7 = s.sweep([[f32::NAN, -4.0], [20.0, -4.0]], frame, [40.0, 10.0]);
    dump("edge_nan", &s, 40.0, if r7 { "true" } else { "false" });
}
'''

JS_PILE_TRACE = """
const { Pile } = require(process.argv[1]);
const f32 = Math.fround, frame = f32(1 / 60), out = [];
const dump = (tag, p, width, extra) => out.push({
  tag, extra,
  stretches: p.stretches(width).map((s) => ({ from: +s.from.toFixed(7), to: +s.to.toFixed(7), depth: +s.depth.toFixed(7) })),
  grains: p.grains.map((g) => ({ x: +g.x.toFixed(7), y: +g.y.toFixed(7), r: +g.radius.toFixed(7), a: +g.alpha.toFixed(7) })),
});
const p = new Pile(42);
dump('init', p, 400, null);
for (let i = 0; i < 3; i++) p.grow(30);
dump('grow90', p, 400, null);
dump('sweep1', p, 400, p.sweep([[150, -3], [250, -3]], frame, [400, 12]));
p.fall(frame); dump('fall1', p, 400, null);
for (let i = 0; i < 4; i++) p.fall(frame); dump('fall5', p, 400, null);
p.grow(200); dump('grow200', p, 400, null);
dump('sweep_diag', p, 400, p.sweep([[200, -100], [260, 100]], f32(1 / 120), [400, 12]));
for (let i = 0; i < 10; i++) p.fall(0.05); dump('fall_long', p, 400, null);
dump('resize200', p, 200, null); dump('resize750', p, 750, null);
dump('sweep750', p, 750, p.sweep([[100, -4], [140, -4]], frame, [750, 12]));
p.grow(600); dump('regrown', p, 750, null);
const f = Pile.full(7);
dump('full_cap90', f, 400, f.sweep([[20, -4], [380, -4]], frame, [400, 16]));
f.fall(5.0); dump('fall_clamped', f, 400, null);
const s = Pile.full(5);
dump('drop1', s, 40, s.dropAll(300, [40, 10]));
dump('drop2', s, 40, s.dropAll(300, [40, 10]));
s.grow(-50);
dump('edge_nan', s, 40, s.sweep([[NaN, -4], [20, -4]], frame, [40, 10]));
console.log(JSON.stringify(out));
"""

RUST_SNOW_TAIL = r'''
#[test]
fn emit_snow_golden() {
    let falls: Vec<Fall> = snowfall(1280.0, 800.0).collect();
    let mut counts = [0usize; 4];
    for f in &falls { counts[f.kind] += 1; }
    println!("COUNTS:{counts:?}");
    for &idx in &[0usize, 1, 50, 113, 140, 170, falls.len() - 1] {
        for &t in &[0.0f64, 1.5, 41.3, 1000.0] {
            let fl = falls[idx].after(t);
            println!("FLAKE:{idx}:{t}:{fl:?}");
        }
    }
    for (ki, kind) in KINDS.iter().enumerate() {
        let pixel = 1.0 / (kind.radius[1] * 2.0);
        for &(x, y) in &[(0.0f32, 0.0f32), (0.3, 0.2), (0.65, 0.0), (0.5, 0.5), (0.95, 0.0)] {
            println!("COVER:{ki}:{x}:{y}:{:.7}", kind.cover(x, y, pixel));
        }
    }
}
'''

JS_SNOW_TRACE = """
const { KINDS, cover, snowfall, flakeAt } = require(process.argv[1]);
const falls = snowfall(1280, 800), counts = [0, 0, 0, 0], flakes = [], covers = [];
for (const f of falls) counts[f.kind]++;
for (const idx of [0, 1, 50, 113, 140, 170, falls.length - 1]) {
  for (const t of [0.0, 1.5, 41.3, 1000.0]) {
    const fl = flakeAt(falls[idx], t);
    flakes.push([idx, t, fl.kind, fl.x, fl.y, fl.radius, fl.alpha, fl.turned[0], fl.turned[1]]);
  }
}
KINDS.forEach((kind, ki) => {
  const pixel = 1.0 / (kind.radius[1] * 2.0);
  for (const [x, y] of [[0, 0], [0.3, 0.2], [0.65, 0], [0.5, 0.5], [0.95, 0]]) covers.push([ki, x, y, cover(kind, x, y, pixel)]);
});
console.log(JSON.stringify({ counts, flakes, covers }));
"""

JS_PILE_BEHAVIOR = """
const snow = require(process.argv[1]);
const { Pile, TIME_TO_GROW, MOST_GRAINS, KINDS, cover, snowfall, flakeAt, isHoliday, shouldRun } = snow;
const SIZE = [400, 12], FRAME = 1 / 60;
const depthAt = (pile, x) => (pile.stretches(SIZE[0]).find((s) => x >= s.from && x < s.to) || { depth: 0 }).depth;
const wipe = (pile, from, to, y) => {
  const step = (to - from) / 20;
  let any = false;
  for (let i = 0; i < 20; i++) any = pile.sweep([[from + step * i, y], [from + step * (i + 1), y]], FRAME, SIZE) || any;
  return any;
};

// 1. Slow growth & cap.
const g = new Pile(1);
const first = depthAt(g, 200);
let prev = first, maxJump = 0;
for (let i = 0; i < 20; i++) {
  g.grow(30);
  const now = depthAt(g, 200);
  if (now < prev) throw new Error('shrank');
  maxJump = Math.max(maxJump, now - prev);
  prev = now;
}
g.grow(1e6);
const capped = g.stretches(SIZE[0]);

// 2. Local sweep + smooth slopes.
const s = Pile.full(1);
const swept = wipe(s, 150, 250, -4);
const bareMid = [150, 200, 250].map((x) => depthAt(s, x));
const untouched = [1, 130, 270, 399].map((x) => depthAt(s, x));
const slope = Array.from({ length: 20 }, (_, i) => depthAt(s, 130 + i));
let slopeSorted = true, maxStep = 0;
for (let i = 1; i < slope.length; i++) {
  if (slope[i] > slope[i - 1]) slopeSorted = false;
  maxStep = Math.max(maxStep, slope[i - 1] - slope[i]);
}

// 3. Fast sweep leaves no gaps (horizontal & vertical).
const fh = Pile.full(1);
const fhOk = fh.sweep([[-50, -3], [450, -3]], FRAME, SIZE);
const fhLeft = fh.stretches(SIZE[0]).length;
const fv = Pile.full(1);
const fvOk = fv.sweep([[200, -300], [200, 300]], FRAME, SIZE);
const fvAt200 = depthAt(fv, 200), fvAt230 = depthAt(fv, 230);

// 4. Regrowth of swept place back to 1 stretch.
const rg = Pile.full(1);
wipe(rg, 150, 250, -4);
let regrewMonotonic = true, lastMid = 0;
for (let i = 0; i < 19; i++) {
  rg.grow(TIME_TO_GROW / 20);
  const mid = depthAt(rg, 200);
  if (!(mid > lastMid && mid < 1) || depthAt(rg, 20) !== 1) regrewMonotonic = false;
  lastMid = mid;
}
rg.grow(TIME_TO_GROW / 10);
const rgFinalLen = rg.stretches(SIZE[0]).length;

// 5. Falling grains fade out cleanly under gravity.
const gr = Pile.full(7);
wipe(gr, 100, 300, -4);
const startGrains = gr.grains.length;
const avgY = () => gr.grains.reduce((a, b) => a + b.y, 0) / gr.grains.length;
const y0 = avgY();
let y20 = 0, frames = 0, alphaOk = true;
while (gr.grains.length > 0 && frames < 100) {
  if (frames === 20) y20 = avgY();
  for (const item of gr.grains) if (!(item.alpha >= 0 && item.alpha <= 1 && item.radius > 0)) alphaOk = false;
  gr.fall(FRAME);
  frames++;
}

// 6. Star cover has 3 bars (6 arms) and gaps between them; falling snow has 4 kinds.
const starArms = Array.from({ length: 12 }, (_, k) => {
  const a = (k * Math.PI) / 6;
  return cover(KINDS[2], Math.cos(a) * 0.65, Math.sin(a) * 0.65, 0.08);
});
const desktopCount = snowfall(1280, 800, 1).length;
const mobileCount = snowfall(1280, 800, snow.MOBILE_DENSITY).length;
const phoneCount = snowfall(390, 844, snow.MOBILE_DENSITY).length;
const f0 = snowfall(1000, 1000, 1)[0];
const p0 = flakeAt(f0, 0), p1 = flakeAt(f0, 0.05);

// 7. Holiday dates & URL flags.
const dates = [
  ['2026-12-14', isHoliday(new Date(2026, 11, 14))],
  ['2026-12-15', isHoliday(new Date(2026, 11, 15))],
  ['2026-12-31', isHoliday(new Date(2026, 11, 31))],
  ['2027-01-01', isHoliday(new Date(2027, 0, 1))],
  ['2027-01-25', isHoliday(new Date(2027, 0, 25))],
  ['2027-01-26', isHoliday(new Date(2027, 0, 26))],
  ['2027-07-01', isHoliday(new Date(2027, 6, 1))],
];
const flags = {
  julyForced: shouldRun({ date: new Date(2027, 6, 1), search: '?newyear=1' }),
  julyDefault: shouldRun({ date: new Date(2027, 6, 1), search: '' }),
  decForcedOff: shouldRun({ date: new Date(2026, 11, 25), search: '?newyear=0' }),
  decDefault: shouldRun({ date: new Date(2026, 11, 25), search: '' }),
};

console.log(JSON.stringify({
  first, prev, maxJump, capped, swept, bareMid, untouched, slopeSorted, maxStep,
  fhOk, fhLeft, fvOk, fvAt200, fvAt230, regrewMonotonic, rgFinalLen,
  startGrains, MOST_GRAINS, yDrop: y20 - y0, frames, alphaOk,
  starArms, desktopCount, mobileCount, phoneCount, flakeMoved: p1.y !== p0.y,
  dates, flags,
}));
"""

JS_DOM_CONTROLLER = """
const snow = require(process.argv[1]);
const mode = process.argv[2];

function makeDom({ width = 1280, height = 800, reducedMotion = false, storageMode = 'ok', layer = 'under', userAgent = 'Mozilla/5.0 (Macintosh)' } = {}) {
  const listeners = new Map(), rafs = new Map(), bodyChildren = [], attrsRoot = { 'data-snow-layer': layer };
  let nextRaf = 1, nowMs = 1000, drawCalls = 0, hidden = false, ioCb = null;
  const makeNode = (tag) => {
    const el = {
      tagName: tag.toUpperCase(), style: {}, children: [], attrs: {}, textContent: '', hidden: false, className: '',
      _listeners: new Map(), _rect: { left: 100, top: 200, width: 400, height: 100, right: 500, bottom: 300 },
      _cs: { position: 'static', overflowX: 'visible', overflowY: 'visible', borderTopWidth: '0px', borderLeftWidth: '0px', borderRightWidth: '0px' },
      setAttribute(k, v) { this.attrs[k] = String(v); },
      getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; },
      hasAttribute(k) { return k in this.attrs; },
      appendChild(c) { c.parentElement = this; this.children.push(c); return c; },
      insertBefore(c, ref) { c.parentElement = this; const i = this.children.indexOf(ref); if (i >= 0) this.children.splice(i, 0, c); else this.children.unshift(c); return c; },
      remove() { if (this.parentElement) { const i = this.parentElement.children.indexOf(this); if (i >= 0) this.parentElement.children.splice(i, 1); this.parentElement = null; } },
      addEventListener(k, fn) { this._listeners.set(k, [...(this._listeners.get(k) || []), fn]); },
      removeEventListener(k, fn) { this._listeners.set(k, (this._listeners.get(k) || []).filter((f) => f !== fn)); },
      emit(k, ev = {}) { for (const fn of this._listeners.get(k) || []) fn(ev); },
      getBoundingClientRect() { return this._rect; },
      getContext() {
        return {
          setTransform() {}, clearRect() {},
          createImageData(w, h) { return { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) }; },
          putImageData(img) { this._img = img; },
          drawImage() { drawCalls++; },
        };
      },
    };
    Object.defineProperty(el, 'firstChild', { get() { return this.children[0] || null; } });
    return el;
  };
  const body = makeNode('body');
  body.children = bodyChildren;
  body._rect = { left: 0, top: 0, width, height, right: width, bottom: height };
  const snowEls = [];
  const doc = {
    body,
    documentElement: { clientWidth: width, clientHeight: height, getAttribute: (k) => attrsRoot[k] ?? null, hasAttribute: () => true },
    get hidden() { return hidden; },
    createElement: makeNode,
    querySelector: () => null,
    querySelectorAll: (sel) => (sel === '[data-snow]' ? snowEls : []),
    addEventListener(k, fn) { listeners.set('doc:' + k, [...(listeners.get('doc:' + k) || []), fn]); },
    removeEventListener(k, fn) { listeners.set('doc:' + k, (listeners.get('doc:' + k) || []).filter((f) => f !== fn)); },
  };
  const win = {
    innerWidth: width, innerHeight: height, devicePixelRatio: 2, scrollX: 0, scrollY: 0,
    matchMedia: (q) => ({ matches: q.includes('reduced-motion') ? reducedMotion : false, addEventListener() {}, removeEventListener() {} }),
    getComputedStyle: (el) => el._cs,
    requestAnimationFrame(fn) { const id = nextRaf++; rafs.set(id, fn); return id; },
    cancelAnimationFrame(id) { rafs.delete(id); },
    addEventListener(k, fn) { listeners.set('win:' + k, [...(listeners.get('win:' + k) || []), fn]); },
    removeEventListener(k, fn) { listeners.set('win:' + k, (listeners.get('win:' + k) || []).filter((f) => f !== fn)); },
    IntersectionObserver: class {
      constructor(cb) { ioCb = cb; }
      observe() {}
      disconnect() {}
    },
  };
  const storeData = new Map();
  const storage = storageMode === 'throw'
    ? { getItem() { throw new Error('SecurityError'); }, setItem() { throw new Error('SecurityError'); }, removeItem() { throw new Error('SecurityError'); } }
    : storageMode === 'stopped'
      ? (storeData.set(snow.STORAGE_KEY, '0'), { getItem: (k) => storeData.get(k) ?? null, setItem: (k, v) => storeData.set(k, v), removeItem: (k) => storeData.delete(k) })
      : { getItem: (k) => storeData.get(k) ?? null, setItem: (k, v) => storeData.set(k, v), removeItem: (k) => storeData.delete(k) };

  const emitWin = (k, ev) => { for (const fn of listeners.get('win:' + k) || []) fn(ev); };
  const emitDoc = (k, ev) => { for (const fn of listeners.get('doc:' + k) || []) fn(ev); };
  const addSnowEl = (attrs, rect, cs) => {
    const el = makeNode('div');
    Object.assign(el.attrs, attrs);
    el._rect = rect;
    if (cs) Object.assign(el._cs, cs);
    snowEls.push(el);
    return el;
  };
  const setHidden = (v) => { hidden = v; emitDoc('visibilitychange', {}); };
  const triggerIO = (entries) => ioCb && ioCb(entries);
  const canvases = () => body.children.filter((c) => c.tagName === 'CANVAS');
  const toggle = () => body.children.find((c) => c.attrs['data-snow-toggle']);
  return { win, doc, storage, storeData, rafs, addSnowEl, emitWin, emitDoc, setHidden, triggerIO, canvases, toggle, getDraws: () => drawCalls, perf: { now: () => (nowMs += 16) }, nav: { userAgent, maxTouchPoints: 0 } };
}

if (mode === 'core') {
  const env = makeDom({ layer: 'under' });
  const wide = env.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16', 'data-snow-inset': '-4' }, { left: 100, top: 200, width: 400, height: 120, right: 500, bottom: 320 });
  const small = env.addSnowEl({ 'data-snow': 'icon.webp', 'data-snow-height': '22', 'data-snow-edge': '10' }, { left: 600, top: 200, width: 46, height: 46, right: 646, bottom: 246 });
  const clipped = env.addSnowEl({ 'data-snow': 'bar.webp', 'data-snow-height': '33', 'data-snow-edge': '18' }, { left: 100, top: 400, width: 300, height: 80, right: 400, bottom: 480 }, { overflowX: 'hidden', overflowY: 'hidden', position: 'relative' });
  const ctrl = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });

  const oneCanvas = env.canvases().length === 1;
  const underZ = env.canvases()[0].style.cssText.includes('z-index:0');
  const pointerNone = env.canvases()[0].style.cssText.includes('pointer-events:none');
  ctrl.setLayer('over');
  const overZ = env.canvases()[0].style.zIndex === '20';
  const staticPromoted = wide.style.position === 'relative';
  const clippedExternal = clipped.children.length === 0 && ctrl.getPiles()[2].external === true;

  // Initial single stretch uses width: 100% and depth=0.25 -> height = 30*0.25 = 7.5, top = 16*0.75 = 12.
  const firstSlice = ctrl.getPiles()[0].pool[0];
  const initSliceStyle = { frameW: firstSlice.frame.style.width, imgH: firstSlice.img.style.height, imgTop: firstSlice.img.style.top };

  // First pointermove enters window -> no sweep segment yet!
  env.emitWin('pointermove', { clientX: 250, clientY: 198, timeStamp: 1000, pointerType: 'mouse' });
  const stretchesAfterEnter = ctrl.getPiles()[0].pile.stretches(408).length;
  // Sweep across center of wide card (y=198 -> local y=-2, x=250->350 -> local x=154->254).
  env.emitWin('pointermove', { clientX: 350, clientY: 198, timeStamp: 1016, pointerType: 'mouse' });
  const stretchesAfterSweep = ctrl.getPiles()[0].pile.stretches(408).length;
  const grainsAfterSweep = ctrl.getPiles()[0].pile.grains.length;
  // Reset on mouseleave -> next pointermove must NOT sweep a teleport line across small icon!
  env.emitDoc('mouseleave', {});
  env.emitWin('pointermove', { clientX: 620, clientY: 220, timeStamp: 1032, pointerType: 'mouse' });
  const smallStillFull = ctrl.getPiles()[1].pile.stretches(46).length === 1;
  // Move inside small icon square -> dropAll!
  env.emitWin('pointermove', { clientX: 625, clientY: 220, timeStamp: 1048, pointerType: 'mouse' });
  const smallDropped = ctrl.getPiles()[1].pile.stretches(46).length === 0 && ctrl.getPiles()[1].pile.grains.length > 0;

  // Layout shift moves clipped element vertically without resizing it -> external cap tracks new top!
  clipped._rect = { left: 100, top: 448, width: 300, height: 80, right: 400, bottom: 528 };
  for (let i = 0; i < 4; i++) ctrl.step(0.08);
  const clippedShiftedTop = ctrl.getPiles()[2].box.style.top;

  // Touch sweep on clipped bar (y=446 -> local y=-2).
  env.emitWin('touchstart', { changedTouches: [{ identifier: 1, clientX: 150, clientY: 446 }] });
  env.emitWin('touchmove', { changedTouches: [{ identifier: 1, clientX: 260, clientY: 446 }] });
  env.emitWin('touchend', { changedTouches: [{ identifier: 1, clientX: 260, clientY: 446 }] });
  const clippedSweptByTouch = ctrl.getPiles()[2].pile.stretches(300).length > 1;

  // Toggle Stop -> removes canvas, caps, restores static position, writes storage.
  const btn = env.toggle();
  const labelBefore = btn.textContent;
  btn.emit('click');
  const stoppedState = { running: ctrl.isRunning(), canvases: env.canvases().length, label: btn.textContent, stored: env.storeData.get(snow.STORAGE_KEY), restoredPos: wide.style.position };
  btn.emit('click');
  const resumedState = { running: ctrl.isRunning(), canvases: env.canvases().length, label: btn.textContent, stored: env.storeData.get(snow.STORAGE_KEY) ?? null };

  console.log(JSON.stringify({ oneCanvas, underZ, pointerNone, overZ, staticPromoted, clippedExternal, clippedShiftedTop, initSliceStyle, stretchesAfterEnter, stretchesAfterSweep, grainsAfterSweep, smallStillFull, smallDropped, clippedSweptByTouch, labelBefore, stoppedState, resumedState }));
} else if (mode === 'reduced') {
  const env = makeDom({ reducedMotion: true });
  env.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 0, top: 100, width: 300, height: 80, right: 300, bottom: 180 });
  const ctrl = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
  const depth = ctrl.getPiles()[0].pile.stretches(300)[0].depth;
  env.emitWin('pointermove', { clientX: 100, clientY: 96, timeStamp: 1000, pointerType: 'mouse' });
  env.emitWin('pointermove', { clientX: 180, clientY: 96, timeStamp: 1016, pointerType: 'mouse' });
  console.log(JSON.stringify({ canvases: env.canvases().length, rafs: env.rafs.size, depth, swept: ctrl.getPiles()[0].pile.stretches(300).length > 1, grains: ctrl.getPiles()[0].pile.grains.length }));
} else if (mode === 'visibility_and_storage') {
  const env = makeDom({ storageMode: 'throw' });
  const off = env.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 0, top: 2000, width: 300, height: 80, right: 300, bottom: 2080 });
  const ctrl = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
  env.triggerIO([{ target: off, isIntersecting: false }]);
  const beforeHidden = env.rafs.size;
  env.setHidden(true);
  const whileHiddenRafs = env.rafs.size;
  const drawsBefore = env.getDraws();
  ctrl.step(0.05);
  const drawsWhileHidden = env.getDraws() - drawsBefore;
  env.setHidden(false);
  const resumedRafs = env.rafs.size;
  // Step 50 seconds with off-screen element -> depth stays at 0.25 until it intersects!
  for (let i = 0; i < 600; i++) ctrl.step(0.1);
  const offDepthWhileAway = ctrl.getPiles()[0].pile.depth;
  env.triggerIO([{ target: off, isIntersecting: true }]);
  const offDepthAfterReturn = ctrl.getPiles()[0].pile.depth;
  // Toggle works even when localStorage throws SecurityError.
  env.toggle().emit('click');
  const stoppedWithoutStorage = !ctrl.isRunning();
  // Starting with persisted stopped=0 starts idle.
  const env2 = makeDom({ storageMode: 'stopped' });
  env2.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 0, top: 100, width: 300, height: 80, right: 300, bottom: 180 });
  const ctrl2 = snow.createSnow({ window: env2.win, document: env2.doc, navigator: env2.nav, performance: env2.perf, storage: env2.storage });
  // The page says that its pictures of snow are ready now. That does not start anything.
  ctrl2.refresh();
  const idlePiles = ctrl2.getPiles().length;
  const persistedIdle = !ctrl2.isRunning() && env2.canvases().length === 0 && env2.toggle().textContent === 'Start the snow';
  ctrl2.start();
  const startedPiles = ctrl2.getPiles().length;
  console.log(JSON.stringify({ idlePiles, startedPiles, beforeHidden, whileHiddenRafs, drawsWhileHidden, resumedRafs, offDepthWhileAway, offDepthAfterReturn, stoppedWithoutStorage, persistedIdle }));
}
"""


def run_node(code, *args):
    done = subprocess.run(["node", "-e", code, str(SNOW_JS), *args], capture_output=True, text=True, encoding="utf-8", timeout=60)
    if done.returncode != 0:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


def compile_and_run_rust(source):
    with tempfile.TemporaryDirectory() as td:
        src, exe = Path(td) / "t.rs", Path(td) / "t"
        src.write_text(source, encoding="utf-8")
        built = subprocess.run(["rustc", "--edition=2024", "--test", str(src), "-o", str(exe)], capture_output=True, text=True, timeout=60)
        if built.returncode != 0:
            raise AssertionError(built.stderr)
        ran = subprocess.run([str(exe), "--nocapture"], capture_output=True, text=True, timeout=60)
        if ran.returncode != 0:
            raise AssertionError(ran.stdout + ran.stderr)
        return ran.stdout


# Golden SHA-256 of the canonical 17-checkpoint Rust Pile trace (verified live against pile.rs when rustc is available).
EXPECTED_PILE_SHA256 = "ecf3041a230a40a5933f18991bc8f91e5ac389cb77443671798fd1368bda6aa5"


def canonical_pile_digest(rows):
    norm = [{
        "tag": r["tag"],
        "extra": r["extra"],
        "stretches": [[f"{s[k]:.7f}" for k in ("from", "to", "depth")] for s in r["stretches"]],
        "grains": [[f"{g[k]:.7f}" for k in ("x", "y", "r", "a")] for g in r["grains"]],
    } for r in rows]
    return hashlib.sha256(json.dumps(norm, separators=(",", ":")).encode()).hexdigest()


@unittest.skipUnless(shutil.which("node"), "snow.js tests require Node.js")
class SnowParityTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("rustc"), "live Rust parity check requires rustc")
    def test_pile_matches_rust_line_for_line(self):
        rust_out = compile_and_run_rust(RUST_PILE_TEST.replace("__PILE__", str(PILE_RS)))
        rust_rows = [json.loads(line[7:]) for line in rust_out.splitlines() if line.startswith("GOLDEN:")]
        js_rows = run_node(JS_PILE_TRACE)
        self.assertEqual(len(rust_rows), 17)
        self.assertEqual(canonical_pile_digest(rust_rows), EXPECTED_PILE_SHA256)
        self.assertEqual(canonical_pile_digest(js_rows), canonical_pile_digest(rust_rows))

    @unittest.skipUnless(shutil.which("rustc"), "live Rust parity check requires rustc")
    def test_falling_snow_matches_rust_snow_rs(self):
        stripped = SNOW_RS.read_text(encoding="utf-8").split('#[cfg(test)]\n#[path = "snow_tests.rs"]')[0]
        rust_out = compile_and_run_rust(stripped + RUST_SNOW_TAIL)
        js_data = run_node(JS_SNOW_TRACE)
        import re

        counts = None
        flakes, covers = [], []
        fl_re = re.compile(r"FLAKE:(\d+):([\d.]+):Flake \{ kind: (\d+), x: ([-\d.e]+), y: ([-\d.e]+), radius: ([-\d.e]+), alpha: ([-\d.e]+), turned: \(([-\d.e]+), ([-\d.e]+)\) \}")
        for line in rust_out.splitlines():
            if line.startswith("COUNTS:"):
                counts = json.loads(line[7:])
            elif line.startswith("FLAKE:"):
                m = fl_re.match(line)
                self.assertIsNotNone(m, line)
                flakes.append([int(m[1]), float(m[2]), int(m[3]), *[float(m[i]) for i in range(4, 10)]])
            elif line.startswith("COVER:"):
                p = line[6:].split(":")
                covers.append([int(p[0]), float(p[1]), float(p[2]), float(p[3])])
        self.assertEqual(counts, js_data["counts"])
        for rf, jf in zip(flakes, js_data["flakes"], strict=True):
            self.assertEqual(rf[:3], jf[:3])
            for a, b in zip(rf[3:], jf[3:], strict=True):
                self.assertAlmostEqual(a, b, delta=1e-4)
        for rc, jc in zip(covers, js_data["covers"], strict=True):
            self.assertAlmostEqual(rc[3], jc[3], delta=1e-5)

    def test_pile_trace_matches_frozen_rust_golden_digest(self):
        js_rows = run_node(JS_PILE_TRACE)
        self.assertEqual(len(js_rows), 17)
        self.assertEqual(canonical_pile_digest(js_rows), EXPECTED_PILE_SHA256)


@unittest.skipUnless(shutil.which("node"), "snow.js tests require Node.js")
class SnowBehaviorTests(unittest.TestCase):
    def test_pile_and_falling_snow_properties(self):
        got = run_node(JS_PILE_BEHAVIOR)
        self.assertTrue(0.1 < got["first"] < 0.5 and got["prev"] == 1 and got["maxJump"] < 0.1)
        self.assertEqual(got["capped"], [{"from": 0, "to": 400, "depth": 1}])
        self.assertTrue(got["swept"] and got["bareMid"] == [0, 0, 0] and got["untouched"] == [1, 1, 1, 1])
        self.assertTrue(got["slopeSorted"] and got["maxStep"] < 0.25)
        self.assertTrue(got["fhOk"] and got["fhLeft"] == 0 and got["fvOk"] and got["fvAt200"] == 0 and got["fvAt230"] == 1)
        self.assertTrue(got["regrewMonotonic"] and got["rgFinalLen"] == 1)
        self.assertTrue(20 <= got["startGrains"] <= got["MOST_GRAINS"] and got["yDrop"] > 5 and got["frames"] < 80 and got["alphaOk"])
        self.assertEqual(got["starArms"], [1 if i % 2 == 0 else 0 for i in range(12)])
        self.assertEqual(got["desktopCount"], 206)
        self.assertLess(got["mobileCount"], got["desktopCount"])
        self.assertLess(got["phoneCount"], got["mobileCount"])
        self.assertTrue(got["flakeMoved"])
        self.assertEqual(got["dates"], [
            ["2026-12-14", False], ["2026-12-15", True], ["2026-12-31", True],
            ["2027-01-01", True], ["2027-01-25", True], ["2027-01-26", False], ["2027-07-01", False],
        ])
        self.assertEqual(got["flags"], {"julyForced": True, "julyDefault": False, "decForcedOff": False, "decDefault": True})

    def test_dom_layering_sweeping_touch_and_stop_button(self):
        got = run_node(JS_DOM_CONTROLLER, "core")
        self.assertTrue(got["oneCanvas"] and got["underZ"] and got["pointerNone"] and got["overZ"])
        self.assertTrue(got["staticPromoted"] and got["clippedExternal"])
        self.assertEqual(got["clippedShiftedTop"], "430px")
        self.assertEqual(got["initSliceStyle"], {"frameW": "100%", "imgH": "7.5px", "imgTop": "12px"})
        self.assertEqual(got["stretchesAfterEnter"], 1)
        self.assertGreater(got["stretchesAfterSweep"], 1)
        self.assertGreater(got["grainsAfterSweep"], 0)
        self.assertTrue(got["smallStillFull"] and got["smallDropped"] and got["clippedSweptByTouch"])
        self.assertEqual(got["labelBefore"], "Stop the snow")
        self.assertEqual(got["stoppedState"], {"running": False, "canvases": 0, "label": "Start the snow", "stored": "0", "restoredPos": ""})
        self.assertEqual(got["resumedState"], {"running": True, "canvases": 1, "label": "Stop the snow", "stored": None})

    def test_reduced_motion_shows_full_lying_snow_without_falling(self):
        got = run_node(JS_DOM_CONTROLLER, "reduced")
        self.assertEqual(got, {"canvases": 0, "rafs": 0, "depth": 1, "swept": True, "grains": 0})

    def test_hidden_tab_offscreen_elements_and_storage_fallback(self):
        got = run_node(JS_DOM_CONTROLLER, "visibility_and_storage")
        self.assertEqual((got["beforeHidden"], got["whileHiddenRafs"], got["drawsWhileHidden"], got["resumedRafs"]), (1, 0, 0, 1))
        self.assertEqual(got["offDepthWhileAway"], 0.25)
        self.assertGreater(got["offDepthAfterReturn"], 0.3)
        self.assertTrue(got["stoppedWithoutStorage"] and got["persistedIdle"])
        self.assertEqual((got["idlePiles"], got["startedPiles"]), (0, 1))


if __name__ == "__main__":
    unittest.main()
