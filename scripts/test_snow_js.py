import hashlib
import json
import math
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SNOW_JS = ROOT / "docs" / "site" / "snow.js"
PILE_RS = ROOT / "crates" / "phencord-host" / "src" / "lying_snow" / "pile.rs"
STAGES_RS = ROOT / "crates" / "phencord-backdrop" / "src" / "snow_stages.rs"
SNOW_RS = ROOT / "crates" / "phencord-backdrop" / "src" / "snow.rs"

# The same story told by crates/phencord-host/src/lying_snow/pile.rs and by snow.js, 20 looks at the pile.
RUST_PILE_TEST = r'''
#[path = "__PILE__"]
mod pile;
use pile::Pile;

fn dump(tag: &str, p: &Pile, width: f32, extra: &str) {
    let depths: Vec<String> = (0..80)
        .map(|i| format!("{:.7}", p.depth_at((i as f32 + 0.5) * width / 80.0, width)))
        .collect();
    let grains: Vec<String> = p.grains().iter()
        .map(|g| format!("[{:.7},{:.7},{:.7},{:.7}]", g.x, g.y, g.radius, g.alpha))
        .collect();
    println!("GOLDEN:{{\"tag\":\"{tag}\",\"extra\":{extra},\"full\":{},\"pace\":{:.7},\"depths\":[{}],\"grains\":[{}]}}", p.is_full(), p.pace(), depths.join(","), grains.join(","));
}

#[test]
fn emit_golden() {
    let frame = 1.0f32 / 60.0;
    let mut p = Pile::new(42);
    dump("init", &p, 400.0, "null");
    for _ in 0..240 { p.grow(frame); }
    dump("grow4", &p, 400.0, "null");
    let r1 = p.sweep([[150.0, -3.0], [250.0, -3.0]], frame, [400.0, 12.0], None);
    dump("sweep1", &p, 400.0, if r1 { "true" } else { "false" });
    p.fall(frame);
    dump("fall1", &p, 400.0, "null");
    for _ in 0..4 { p.fall(frame); }
    dump("fall5", &p, 400.0, "null");
    for _ in 0..60 { p.grow(frame); }
    dump("slid1", &p, 400.0, "null");
    p.grow(4.0);
    dump("grow4more", &p, 400.0, "null");
    let r2 = p.sweep([[200.0, -100.0], [260.0, 100.0]], 1.0 / 120.0, [400.0, 12.0], None);
    dump("sweep_diag", &p, 400.0, if r2 { "true" } else { "false" });
    for _ in 0..10 { p.fall(0.05); }
    dump("fall_long", &p, 400.0, "null");
    dump("resize200", &p, 200.0, "null");
    dump("resize750", &p, 750.0, "null");
    let r3 = p.sweep([[100.0, -4.0], [140.0, -4.0]], frame, [750.0, 12.0], None);
    dump("sweep750", &p, 750.0, if r3 { "true" } else { "false" });
    p.grow(2.5);
    dump("half_grown", &p, 750.0, "null");
    p.grow(14.0);
    dump("regrown", &p, 750.0, "null");

    let mut f = Pile::full(7);
    let r4 = f.sweep([[20.0, -4.0], [380.0, -4.0]], frame, [400.0, 16.0], None);
    dump("full_cap90", &f, 400.0, if r4 { "true" } else { "false" });
    f.fall(5.0);
    dump("fall_clamped", &f, 400.0, "null");

    let mut s = Pile::full(5);
    let r5 = s.drop_all(300.0, [40.0, 10.0]);
    dump("drop1", &s, 40.0, if r5 { "true" } else { "false" });
    let r6 = s.drop_all(300.0, [40.0, 10.0]);
    dump("drop2", &s, 40.0, if r6 { "true" } else { "false" });
    s.grow(-50.0);
    s.grow(f32::NAN);
    let r7 = s.sweep([[f32::NAN, -4.0], [20.0, -4.0]], frame, [40.0, 10.0], None);
    dump("edge_nan", &s, 40.0, if r7 { "true" } else { "false" });
    s.grow(1.0e6);
    dump("ages", &s, 40.0, "null");
}
'''

JS_PILE_TRACE = """
const { Pile } = require(process.argv[1]);
const f32 = Math.fround, frame = f32(1 / 60), out = [];
const dump = (tag, p, width, extra) => out.push({
  tag, extra, full: p.isFull(), pace: +p.pace().toFixed(7),
  depths: Array.from({ length: 80 }, (_, i) => +p.depthAt(f32(f32(f32(i + 0.5) * width) / 80), width).toFixed(7)),
  grains: p.grains.map((g) => [g.x, g.y, g.radius, g.alpha].map((v) => +v.toFixed(7))),
});
const p = new Pile(42);
dump('init', p, 400, null);
for (let i = 0; i < 240; i++) p.grow(frame);
dump('grow4', p, 400, null);
dump('sweep1', p, 400, p.sweep([[150, -3], [250, -3]], frame, [400, 12]));
p.fall(frame); dump('fall1', p, 400, null);
for (let i = 0; i < 4; i++) p.fall(frame); dump('fall5', p, 400, null);
for (let i = 0; i < 60; i++) p.grow(frame); dump('slid1', p, 400, null);
p.grow(4); dump('grow4more', p, 400, null);
dump('sweep_diag', p, 400, p.sweep([[200, -100], [260, 100]], f32(1 / 120), [400, 12]));
for (let i = 0; i < 10; i++) p.fall(0.05); dump('fall_long', p, 400, null);
dump('resize200', p, 200, null); dump('resize750', p, 750, null);
dump('sweep750', p, 750, p.sweep([[100, -4], [140, -4]], frame, [750, 12]));
p.grow(2.5); dump('half_grown', p, 750, null);
p.grow(14); dump('regrown', p, 750, null);
const f = Pile.full(7);
dump('full_cap90', f, 400, f.sweep([[20, -4], [380, -4]], frame, [400, 16]));
f.fall(5.0); dump('fall_clamped', f, 400, null);
const s = Pile.full(5);
dump('drop1', s, 40, s.dropAll(300, [40, 10]));
dump('drop2', s, 40, s.dropAll(300, [40, 10]));
s.grow(-50); s.grow(NaN);
dump('edge_nan', s, 40, s.sweep([[NaN, -4], [20, -4]], frame, [40, 10]));
s.grow(1e6); dump('ages', s, 40, null);
console.log(JSON.stringify(out));
"""

# What growing snow looks like, drawn by crates/phencord-backdrop/src/snow_stages.rs and by snow.js.
RUST_LOOK_TEST = r'''
#[allow(dead_code, unused_imports)]
#[path = "__STAGES__"]
mod snow_stages;
use snow_stages::{Snow, TEXELS};

#[test]
fn emit_looks() {
    for (width, height, tall, edge) in [__SIZES__] {
        let picture = std::fs::read(format!("__FOLDER__/{width}.rgba")).unwrap();
        let snow = Snow::in_one_piece(&picture, [width, height], [tall, edge]).unwrap();
        let (columns, rows) = (snow.width(), snow.part.rows);
        for depth in [0.0f32, 0.02, 0.15, 0.3, 0.55, 0.9, 1.0, -1.0] {
            // Below 0 every column has a depth of its own.
            let look = snow.look(|x| if depth < 0.0 { x as f32 / columns as f32 } else { depth });
            std::fs::write(format!("__FOLDER__/{width}-{depth}.look"), look).unwrap();
        }
        println!("LOOK:{width} {columns} {rows} {}", snow.part.top * TEXELS);
    }
}
'''

JS_LOOK_TRACE = """
const fs = require('fs'), { Look } = require(process.argv[1]), [folder, sizes] = [process.argv[2], JSON.parse(process.argv[3])];
const out = [];
for (const [width, height, tall, edge] of sizes) {
  const look = Look.of({ data: fs.readFileSync(`${folder}/${width}.rgba`), width, height }, tall, edge);
  out.push([width, look.columns, look.rows]);
  for (const depth of [0, 0.02, 0.15, 0.3, 0.55, 0.9, 1, -1]) {
    const pixels = new Uint8ClampedArray(look.columns * look.rows * 4).fill(77);
    look.draw((x) => (depth < 0 ? x / look.columns : depth), pixels);
    fs.writeFileSync(`${folder}/${width}-${depth}.js-look`, pixels);
  }
}
const nothing = Look.of({ data: new Uint8ClampedArray(40 * 20 * 4), width: 40, height: 20 }, 10, 5);
console.log(JSON.stringify({ out, nothing }));
"""


def painted_snow(width, height, scale, has_gap):
    """White snow with hills and drips and a dark soft shadow, `scale` pixels for a point, as RGBA. In a gap there is hardly any."""
    rgba = bytearray(width * height * 4)
    for x in range(width):
        p = x / scale
        end = min(p, (width - 1 - x) / scale)
        round_end = max(0.0, 6.0 - end) ** 2 / 9.0
        crest = 3.0 + 2.0 * math.sin(p / 9.0) + round_end
        foot = 17.0 + 3.5 * max(0.0, math.sin(p / 7.0 + 1.0)) - round_end / 3.0
        for y in range(height):
            at = (y + 0.5) / scale
            snow = min(max((at - crest) * scale + 0.5, 0.0), 1.0) * min(max((foot - at) * scale + 0.5, 0.0), 1.0)
            shadow = 0.45 * min(max(1.0 - (at - foot) / 4.0, 0.0), 1.0) if at > crest and crest < foot else 0.0
            if has_gap and 0.4 < x / width < 0.6:
                snow, shadow = 0.4 if crest + 4.0 < at < foot - 5.0 else 0.0, 0.0
            alpha = snow + shadow * (1.0 - snow)
            if alpha <= 0.0:
                continue
            light = (1.0 - 0.25 * max(0.0, (at - crest) / 20.0)) * 255.0
            color = [(tone * snow + dark * shadow * (1.0 - snow)) / alpha for tone, dark in ((light, 3), (light, 14), (255.0, 24))]
            rgba[(y * width + x) * 4:(y * width + x) * 4 + 4] = bytes(min(255, round(value)) for value in (*color, alpha * 255.0))
    return bytes(rgba)


RUST_SNOW_TAIL = r'''
#[test]
fn emit_snow_golden() {
    let falls: Vec<Fall> = snowfall(1280.0, 800.0).collect();
    let mut counts = [0usize; KINDS.len()];
    for f in &falls { counts[f.kind] += 1; }
    println!("COUNTS:{counts:?}");
    for &idx in &[0usize, 1, 50, 73, 113, 140, falls.len() - 1] {
        for &t in &[0.0f64, 1.5, 41.3, 1000.0] {
            let Flake { kind, x, y, turned: (sin, cos) } = falls[idx].after(t);
            println!("FLAKE:{idx}:{t}:{kind}:{x}:{y}:{sin}:{cos}");
        }
    }
    for (ki, kind) in KINDS.iter().enumerate() {
        let pixel = 1.0 / (kind.half * 2.0);
        for &(x, y) in &[(0.0f32, 0.0f32), (0.3, 0.2), (0.65, 0.0), (0.5, 0.5), (0.95, 0.0)] {
            println!("COVER:{ki}:{x}:{y}:{:.7}", kind.cover(x, y, pixel));
        }
    }
}
'''

JS_SNOW_TRACE = """
const { KINDS, cover, snowfall, flakeAt } = require(process.argv[1]);
const falls = snowfall(1280, 800), counts = KINDS.map(() => 0), flakes = [], covers = [];
for (const f of falls) counts[f.kind]++;
for (const idx of [0, 1, 50, 73, 113, 140, falls.length - 1]) {
  for (const t of [0.0, 1.5, 41.3, 1000.0]) {
    const { kind, x, y, turned } = flakeAt(falls[idx], t);
    flakes.push([idx, t, kind, x, y, ...turned]);
  }
}
KINDS.forEach((kind, ki) => {
  const pixel = 1.0 / (kind.half * 2.0);
  for (const [x, y] of [[0, 0], [0.3, 0.2], [0.65, 0], [0.5, 0.5], [0.95, 0]]) covers.push([ki, x, y, cover(kind, x, y, pixel)]);
});
console.log(JSON.stringify({ counts, flakes, covers }));
"""

JS_PILE_BEHAVIOR = """
const snow = require(process.argv[1]);
const { Pile, TIME_TO_GROW, MOST_GRAINS, KINDS, cover, snowfall, flakeAt, isHoliday, shouldRun } = snow;
const SIZE = [400, 12], FRAME = 1 / 60;
const depthAt = (pile, x) => pile.depthAt(x, SIZE[0]);
const wipe = (pile, from, to, y) => {
  const step = (to - from) / 20;
  let any = false;
  for (let i = 0; i < 20; i++) any = pile.sweep([[from + step * i, y], [from + step * (i + 1), y]], FRAME, SIZE) || any;
  return any;
};

// 1. It grows from nothing, never by more than a bit in a frame, and stops when it is full.
const g = new Pile(1), first = depthAt(g, 200);
let prev = first, maxJump = 0, half = 0, time = 0;
while (!g.isFull() && time < 60) {
  g.grow(FRAME);
  time += FRAME;
  const now = depthAt(g, 200);
  if (now < prev) throw new Error('shrank');
  if (!half && now >= 0.5) half = time;
  maxJump = Math.max(maxJump, now - prev);
  prev = now;
}

// 2. Local sweep + smooth slopes.
const s = Pile.full(1);
const swept = wipe(s, 150, 250, -4);
const bareMid = [150, 200, 250].map((x) => depthAt(s, x));
const untouched = [1, 125, 275, 399].map((x) => depthAt(s, x));
const slope = Array.from({ length: 40 }, (_, i) => depthAt(s, 130 + i / 2));
let slopeSorted = true, maxStep = 0;
for (let i = 1; i < slope.length; i++) {
  if (slope[i] > slope[i - 1]) slopeSorted = false;
  maxStep = Math.max(maxStep, slope[i - 1] - slope[i]);
}

// 3. Fast sweep leaves no gaps (horizontal & vertical).
const fh = Pile.full(1);
const fhOk = fh.sweep([[-50, -3], [450, -3]], FRAME, SIZE);
const fhLeft = Math.max(...fh.places);
const fv = Pile.full(1);
const fvOk = fv.sweep([[200, -300], [200, 300]], FRAME, SIZE);
const fvAt200 = depthAt(fv, 200), fvAt230 = depthAt(fv, 230);

// 4. A hole fills up again and is one with the rest then.
const rg = Pile.full(1);
wipe(rg, 150, 250, -4);
let regrewMonotonic = true, lastMid = 0;
for (let i = 0; i < 19; i++) {
  rg.grow(TIME_TO_GROW / 20);
  const mid = depthAt(rg, 200);
  if (!(mid > lastMid && mid < 1) || depthAt(rg, 20) !== 1) regrewMonotonic = false;
  lastMid = mid;
}
rg.grow(TIME_TO_GROW / 5);
const rgFull = rg.isFull();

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

// 6. A flake is a small uneven piece: there in its middle, nowhere outside, and not equally wide in all directions.
const pieces = KINDS.map((kind) => {
  const edge = Array.from({ length: 64 }, (_, k) => {
    const a = (k * Math.PI) / 32;
    let far = 0;
    while (cover(kind, Math.cos(a) * far, Math.sin(a) * far, 0.01) > 0.5) far += 0.01;
    return far;
  });
  return [cover(kind, 0, 0, 0.1), Math.min(...edge), Math.max(...edge)];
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
  first, prev, maxJump, half, time, swept, bareMid, untouched, slopeSorted, maxStep,
  fhOk, fhLeft, fvOk, fvAt200, fvAt230, regrewMonotonic, rgFull,
  startGrains, MOST_GRAINS, yDrop: y20 - y0, frames, alphaOk,
  pieces, desktopCount, mobileCount, phoneCount, flakeMoved: p1.y !== p0.y,
  dates, flags,
}));
"""

JS_DOM_CONTROLLER = """
const snow = require(process.argv[1]);
const mode = process.argv[2];

// Every picture is snow, 100 by 60 pixels, that lies 30 points high on an edge 16 points below its upper side.
const [PICTURE_W, PICTURE_H] = [100, 60];
const snowPicture = (drawn, w, h) => {
  const data = new Uint8ClampedArray(w * h * 4);
  if (drawn) for (let y = 4; y < 40; y++) for (let x = 2; x < 98; x++) data.set([240, 246, 255, 255], (y * w + x) * 4);
  return { data, width: w, height: h };
};

function makeDom({ width = 1280, height = 800, reducedMotion = false, storageMode = 'ok', layer = 'under', userAgent = 'Mozilla/5.0 (Macintosh)', canRead = true, loads = true } = {}) {
  const listeners = new Map(), rafs = new Map(), bodyChildren = [], attrsRoot = { 'data-snow-layer': layer }, images = [];
  let nextRaf = 1, nowMs = 1000, drawCalls = 0, puts = 0, hidden = false, ioCb = null;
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
        return this._pen ??= {
          setTransform() {}, clearRect() {},
          createImageData(w, h) { return { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) }; },
          putImageData(img) { this.img = img; puts++; },
          // A browser that hides what it has drawn says something else, also about nothing.
          getImageData(x, y, w, h) {
            if (canRead === 'throws') throw new Error('SecurityError');
            return canRead ? snowPicture(this.isDrawn, w, h) : { data: new Uint8ClampedArray(w * h * 4).fill(255), width: w, height: h };
          },
          drawImage() { drawCalls++; this.isDrawn = true; },
        };
      },
    };
    Object.defineProperty(el, 'firstChild', { get() { return this.children[0] || null; } });
    if (tag === 'img') {
      images.push(el);
      el.load = () => { [el.naturalWidth, el.naturalHeight] = [PICTURE_W, PICTURE_H]; el.emit('load'); };
      Object.defineProperty(el, 'src', { set(value) { this.attrs.src = value; if (loads) this.load(); }, get() { return this.attrs.src; } });
    }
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
  return { win, doc, storage, storeData, rafs, images, addSnowEl, emitWin, emitDoc, setHidden, triggerIO, canvases, toggle, getDraws: () => drawCalls, getPuts: () => puts, perf: { now: () => (nowMs += 16) }, nav: { userAgent, maxTouchPoints: 0 } };
}

// What a panel shows now: how many of the 100 columns have snow, the first row of it in the middle, or the whole picture.
const shows = (item) => {
  if (!item.canvas) return { picture: item.img.style.display, top: item.img.style.top, height: item.img.style.height };
  const { data, width, height } = item.pen.img, alpha = (x, y) => data[(y * width + x) * 4 + 3];
  const columns = Array.from({ length: width }, (_, x) => Array.from({ length: height }, (_, y) => alpha(x, y)));
  return { picture: item.img.style.display, snowy: columns.filter((c) => c.some((a) => a > 200)).length, wide: width, top: columns[width >> 1].findIndex((a) => a > 127) };
};
const pass = (ctrl, seconds) => { for (let i = 0; i < Math.round(seconds * 20); i++) ctrl.step(0.05); };

if (mode === 'core') {
  const env = makeDom({ layer: 'under' });
  const wide = env.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16', 'data-snow-inset': '-4' }, { left: 100, top: 200, width: 400, height: 120, right: 500, bottom: 320 });
  const small = env.addSnowEl({ 'data-snow': 'icon.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 600, top: 200, width: 46, height: 46, right: 646, bottom: 246 });
  const clipped = env.addSnowEl({ 'data-snow': 'bar.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 100, top: 400, width: 300, height: 80, right: 400, bottom: 480 }, { overflowX: 'hidden', overflowY: 'hidden', position: 'relative' });
  const ctrl = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
  const [first, icon, bar] = ctrl.getPiles();

  const oneCanvas = env.canvases().length === 1;
  const underZ = env.canvases()[0].style.cssText.includes('z-index:0');
  const pointerNone = env.canvases()[0].style.cssText.includes('pointer-events:none');
  ctrl.setLayer('over');
  const overZ = env.canvases()[0].style.zIndex === '20';
  const staticPromoted = wide.style.position === 'relative';
  const clippedExternal = clipped.children.length === 0 && bar.external === true;
  const css = first.box.style.cssText;
  const ownPlace = css.includes('margin:0') && css.includes('max-width:none');

  // It begins with nothing, gets higher in every look at it, and is the picture itself after 14 seconds.
  const growth = [0.05, 0.5, 1, 2, 4, 4].map((seconds) => { pass(ctrl, seconds); return shows(first); });
  pass(ctrl, 3);
  const grown = [shows(first), first.canvas];
  const putsThen = env.getPuts();
  pass(ctrl, 5);
  const isAtRest = env.getPuts() === putsThen;

  // First pointermove enters window -> no sweep segment yet!
  env.emitWin('pointermove', { clientX: 250, clientY: 198, timeStamp: 1000, pointerType: 'mouse' });
  const fullAfterEnter = first.pile.isFull();
  // Sweep across center of wide card (y=198 -> local y=-2, x=250->350 -> local x=154->254).
  env.emitWin('pointermove', { clientX: 350, clientY: 198, timeStamp: 1016, pointerType: 'mouse' });
  const grainsAfterSweep = first.pile.grains.length;
  pass(ctrl, 0.05);
  const hole = shows(first);
  // Reset on mouseleave -> next pointermove must NOT sweep a teleport line across small icon!
  env.emitDoc('mouseleave', {});
  env.emitWin('pointermove', { clientX: 620, clientY: 220, timeStamp: 1032, pointerType: 'mouse' });
  const smallStillFull = icon.pile.isFull();
  // Move inside small icon square -> dropAll!
  env.emitWin('pointermove', { clientX: 625, clientY: 220, timeStamp: 1048, pointerType: 'mouse' });
  const smallDropped = icon.pile.depth === 0 && icon.pile.grains.length > 0;

  // Layout shift moves clipped element vertically without resizing it -> external cap tracks new top!
  clipped._rect = { left: 100, top: 448, width: 300, height: 80, right: 400, bottom: 528 };
  for (let i = 0; i < 4; i++) ctrl.step(0.08);
  const clippedShiftedTop = bar.box.style.top;

  // Touch sweep on clipped bar (y=446 -> local y=-2).
  env.emitWin('touchstart', { changedTouches: [{ identifier: 1, clientX: 150, clientY: 446 }] });
  env.emitWin('touchmove', { changedTouches: [{ identifier: 1, clientX: 260, clientY: 446 }] });
  env.emitWin('touchend', { changedTouches: [{ identifier: 1, clientX: 260, clientY: 446 }] });
  const clippedSweptByTouch = bar.pile.depthAt(100, 300) === 0 && bar.pile.depthAt(250, 300) === 1;

  // Toggle Stop -> removes canvas, caps, restores static position, writes storage.
  const btn = env.toggle();
  const labelBefore = btn.textContent;
  btn.emit('click');
  const stoppedState = { running: ctrl.isRunning(), canvases: env.canvases().length, label: btn.textContent, stored: env.storeData.get(snow.STORAGE_KEY), restoredPos: wide.style.position };
  btn.emit('click');
  const resumedState = { running: ctrl.isRunning(), canvases: env.canvases().length, label: btn.textContent, stored: env.storeData.get(snow.STORAGE_KEY) ?? null };

  console.log(JSON.stringify({ oneCanvas, underZ, pointerNone, overZ, staticPromoted, clippedExternal, ownPlace, growth, grown, isAtRest, clippedShiftedTop, fullAfterEnter, hole, grainsAfterSweep, smallStillFull, smallDropped, clippedSweptByTouch, labelBefore, stoppedState, resumedState }));
} else if (mode === 'pictures') {
  // Nothing is shown before the picture is there, and none of its time is lost.
  const late = makeDom({ loads: false });
  const panel = { 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, rect = { left: 0, top: 100, width: 300, height: 80, right: 300, bottom: 180 };
  late.addSnowEl(panel, rect); late.addSnowEl(panel, rect);
  const ctrl = snow.createSnow({ window: late.win, document: late.doc, navigator: late.nav, performance: late.perf, storage: late.storage });
  pass(ctrl, 20);
  const waits = ctrl.getPiles().map((item) => [item.isLoaded, item.canvas, item.pile.depth]);
  for (const image of late.images) image.load();
  // Only one picture is read in a frame.
  const reads = [0, 1, 2].map(() => { ctrl.step(0.05); return ctrl.getPiles().filter((item) => item.look).length; });
  const begins = ctrl.getPiles().map((item) => item.pile.depth < 0.05);
  // Browsers that hide what they have drawn show the picture, and nobody makes holes there.
  const hidden = [false, 'throws'].map((canRead) => {
    const env = makeDom({ canRead });
    env.addSnowEl(panel, rect);
    const one = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
    pass(one, 2);
    const [item] = one.getPiles(), young = shows(item);
    pass(one, 14);
    env.emitWin('pointermove', { clientX: 100, clientY: 96, timeStamp: 1000, pointerType: 'mouse' });
    env.emitWin('pointermove', { clientX: 180, clientY: 96, timeStamp: 1016, pointerType: 'mouse' });
    return { young, old: shows(item), isFull: item.pile.isFull(), grains: item.pile.grains.length };
  });
  console.log(JSON.stringify({ waits, reads, begins, hidden }));
} else if (mode === 'back_in_view') {
  // For how long somebody saw it, and for how long nobody did. Then the mouse goes through it, or passes next to it, before the next frame.
  const looks = [[2, 5], [2, 20], [20, 20]].map(([seen, away]) => [100, 83].map((from) => {
    const env = makeDom();
    const el = env.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 100, top: 100, width: 300, height: 80, right: 400, bottom: 180 });
    const ctrl = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
    const [item] = ctrl.getPiles();
    pass(ctrl, seen);
    env.triggerIO([{ target: el, isIntersecting: false }]);
    pass(ctrl, away);
    env.triggerIO([{ target: el, isIntersecting: true }]);
    env.emitWin('pointermove', { clientX: from, clientY: 96, timeStamp: 1000, pointerType: 'mouse' });
    env.emitWin('pointermove', { clientX: from === 83 ? 85 : 200, clientY: 96, timeStamp: 1016, pointerType: 'mouse' });
    const grains = item.pile.grains.length;
    ctrl.step(0.05);
    return { hole: item.pile.depthAt(60, 300), rest: item.pile.depthAt(250, 300), grains, look: shows(item), kept: [item.canvas, item.pen, item.pixels].filter(Boolean).length };
  }));
  console.log(JSON.stringify(looks));
} else if (mode === 'reduced') {
  const env = makeDom({ reducedMotion: true });
  env.addSnowEl({ 'data-snow': 'card.webp', 'data-snow-height': '30', 'data-snow-edge': '16' }, { left: 0, top: 100, width: 300, height: 80, right: 300, bottom: 180 });
  const ctrl = snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
  const [item] = ctrl.getPiles(), before = shows(item);
  env.emitWin('pointermove', { clientX: 100, clientY: 96, timeStamp: 1000, pointerType: 'mouse' });
  env.emitWin('pointermove', { clientX: 180, clientY: 96, timeStamp: 1016, pointerType: 'mouse' });
  const after = shows(item);
  console.log(JSON.stringify({ canvases: env.canvases().length, rafs: env.rafs.size, before, holeIsSeen: after.snowy > 20 && after.snowy < after.wide - 20, grains: item.pile.grains.length }));
} else if (mode === 'screens') {
  // In how many frames of a second something is drawn on a screen that shows so many.
  const pictures = (rate) => {
    const env = makeDom();
    snow.createSnow({ window: env.win, document: env.doc, navigator: env.nav, performance: env.perf, storage: env.storage });
    const isDrawn = (at) => { const before = env.getDraws(), [[id, frame]] = env.rafs; env.rafs.delete(id); frame(at); return env.getDraws() !== before; };
    isDrawn(1000);
    return Array.from({ length: rate }, (_, i) => isDrawn(1000 + (i + 1) * 1000 / rate)).filter(Boolean).length;
  };
  console.log(JSON.stringify([60, 75, 120, 144, 240].map(pictures)));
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
  // 7 seconds with an off-screen element -> nobody reads or draws its snow until somebody sees it, then it is as deep as all other snow.
  pass(ctrl, 7);
  const [item] = ctrl.getPiles();
  const away = [item.pile.depth, item.look === undefined, item.canvas];
  env.triggerIO([{ target: off, isIntersecting: true }]);
  ctrl.step(0.05);
  const back = [item.pile.depth, shows(item).snowy];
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
  console.log(JSON.stringify({ idlePiles, startedPiles, beforeHidden, whileHiddenRafs, drawsWhileHidden, resumedRafs, away, back, stoppedWithoutStorage, persistedIdle }));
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


def rows_of(name, rust_out):
    """The test runner may have begun a line of its own, like `test a ... `, when a row is printed."""
    return [line.split(name, 1)[1] for line in rust_out.splitlines() if name in line]


# Golden SHA-256 of the canonical 20-checkpoint Rust Pile trace (verified live against pile.rs when rustc is available).
EXPECTED_PILE_SHA256 = "68c67f51e9f4913abdeffb0ae8a03e0325f09b4317946db1ce088f69d04722fd"


def canonical_pile_digest(rows):
    norm = [[r["tag"], r["extra"], r["full"], f"{r['pace']:.7f}", [f"{d:.7f}" for d in r["depths"]], [[f"{v:.7f}" for v in g] for g in r["grains"]]] for r in rows]
    return hashlib.sha256(json.dumps(norm, separators=(",", ":")).encode()).hexdigest()


# Pixels, and how many points high the picture is shown and where the edge is on it. The first one is wide, the third one has
# four pixels for a point, the last one has a gap.
LOOK_SIZES = [[812, 62, 31.0, 17.0], [212, 62, 31.0, 17.0], [184, 124, 31.0, 17.0], [200, 62, 31.0, 17.0]]


@unittest.skipUnless(shutil.which("node"), "snow.js tests require Node.js")
class SnowParityTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("rustc"), "live Rust parity check requires rustc")
    def test_pile_matches_rust_line_for_line(self):
        rust_out = compile_and_run_rust(RUST_PILE_TEST.replace("__PILE__", str(PILE_RS)))
        rust_rows = [json.loads(row) for row in rows_of("GOLDEN:", rust_out)]
        js_rows = run_node(JS_PILE_TRACE)
        self.assertEqual(len(rust_rows), 20)
        self.assertEqual(canonical_pile_digest(rust_rows), EXPECTED_PILE_SHA256)
        self.assertEqual(canonical_pile_digest(js_rows), canonical_pile_digest(rust_rows))

    @unittest.skipUnless(shutil.which("rustc"), "live Rust parity check requires rustc")
    def test_growing_snow_looks_as_in_discord(self):
        with tempfile.TemporaryDirectory() as folder:
            for width, height, tall, _ in LOOK_SIZES:
                (Path(folder) / f"{width}.rgba").write_bytes(painted_snow(width, height, round(height / tall), width == 200))
            sizes = ", ".join(f"({w}, {h}, {tall}, {edge})" for w, h, tall, edge in LOOK_SIZES)
            source = RUST_LOOK_TEST.replace("__STAGES__", str(STAGES_RS)).replace("__SIZES__", sizes).replace("__FOLDER__", folder)
            rust = [row.split() for row in rows_of("LOOK:", compile_and_run_rust(source))]
            js = run_node(JS_LOOK_TRACE, folder, json.dumps(LOOK_SIZES))
            self.assertIsNone(js["nothing"])
            self.assertEqual(len(rust), len(LOOK_SIZES))
            for (width, columns, rows, top), (js_width, js_columns, js_rows) in zip(rust, js["out"], strict=True):
                line, hidden = int(columns) * 4, int(float(top))
                self.assertEqual((int(width), int(columns), int(rows) + hidden), (js_width, js_columns, js_rows))
                for depth in ("0", "0.02", "0.15", "0.3", "0.55", "0.9", "1", "-1"):
                    ours = (Path(folder) / f"{width}-{depth}.js-look").read_bytes()
                    theirs = (Path(folder) / f"{width}-{depth}.look").read_bytes()
                    self.assertFalse(any(ours[3 : hidden * line : 4]), "there is no snow above it")
                    ours = ours[hidden * line :]
                    self.assertEqual(len(ours), len(theirs))
                    # The color of what is hardly there is a matter of rounding, so it is compared as it is seen.
                    for at in range(0, len(ours), 4):
                        a, b = ours[at : at + 4], theirs[at : at + 4]
                        seen = [abs(x * a[3] - y * b[3]) / 255 for x, y in zip(a[:3], b[:3], strict=True)]
                        self.assertLessEqual(max(abs(a[3] - b[3]), *seen), 3, f"{width} at {depth}, pixel {at // 4}: {a} {b}")

    @unittest.skipUnless(shutil.which("rustc"), "live Rust parity check requires rustc")
    def test_falling_snow_matches_rust_snow_rs(self):
        stripped = SNOW_RS.read_text(encoding="utf-8").split('#[cfg(test)]\n#[path = "snow_tests.rs"]')[0]
        rust_out = compile_and_run_rust(stripped + RUST_SNOW_TAIL)
        js_data = run_node(JS_SNOW_TRACE)
        counts = None
        flakes, covers = [], []
        for line in rust_out.splitlines():
            if line.startswith("COUNTS:"):
                counts = json.loads(line[7:])
            elif line.startswith("FLAKE:"):
                flakes.append([float(part) for part in line[6:].split(":")])
            elif line.startswith("COVER:"):
                p = line[6:].split(":")
                covers.append([int(p[0]), float(p[1]), float(p[2]), float(p[3])])
        self.assertEqual(counts, js_data["counts"])
        for rf, jf in zip(flakes, js_data["flakes"], strict=True):
            self.assertEqual(rf[:3], jf[:3])
            for a, b in zip(rf[3:], jf[3:], strict=True):
                self.assertAlmostEqual(a, b, delta=1e-2)
        for rc, jc in zip(covers, js_data["covers"], strict=True):
            self.assertAlmostEqual(rc[3], jc[3], delta=1e-4)

    def test_pile_trace_matches_frozen_rust_golden_digest(self):
        js_rows = run_node(JS_PILE_TRACE)
        self.assertEqual(len(js_rows), 20)
        self.assertEqual(canonical_pile_digest(js_rows), EXPECTED_PILE_SHA256)


@unittest.skipUnless(shutil.which("node"), "snow.js tests require Node.js")
class SnowBehaviorTests(unittest.TestCase):
    def test_pile_and_falling_snow_properties(self):
        got = run_node(JS_PILE_BEHAVIOR)
        self.assertTrue(got["first"] == 0 and got["prev"] == 1 and got["maxJump"] < 0.003)
        self.assertTrue(3 < got["half"] < 5 and 13.9 < got["time"] < 14.1, "half of it in the first third, all of it in 14 seconds")
        self.assertTrue(got["swept"] and got["bareMid"] == [0, 0, 0] and got["untouched"] == [1, 1, 1, 1])
        self.assertTrue(got["slopeSorted"] and got["maxStep"] < 0.1)
        self.assertTrue(got["fhOk"] and got["fhLeft"] == 0 and got["fvOk"] and got["fvAt200"] == 0 and got["fvAt230"] == 1)
        self.assertTrue(got["regrewMonotonic"] and got["rgFull"])
        self.assertTrue(20 <= got["startGrains"] <= got["MOST_GRAINS"] and got["yDrop"] > 5 and got["frames"] < 80 and got["alphaOk"])
        for middle, near, far in got["pieces"]:
            self.assertTrue(middle == 1 and near < 0.72 and 0.93 < far < 1.02, got["pieces"])
        self.assertTrue(130 < got["desktopCount"] < 170, got["desktopCount"])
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
        self.assertTrue(got["staticPromoted"] and got["clippedExternal"] and got["ownPlace"])
        self.assertEqual(got["clippedShiftedTop"], "432px")
        self.assertTrue(got["fullAfterEnter"])
        self.assertGreater(got["grainsAfterSweep"], 0)
        self.assertTrue(got["smallStillFull"] and got["smallDropped"] and got["clippedSweptByTouch"])
        # A bare edge, then more and more snow on a canvas, and the picture itself when there is all of it.
        growth = got["growth"]
        self.assertEqual({look["picture"] for look in growth}, {"none"})
        self.assertEqual(growth[0]["snowy"], 0)
        self.assertTrue(all(look["snowy"] > 90 for look in growth[2:]), growth)
        tops = [look["top"] for look in growth[2:]]
        self.assertTrue(tops == sorted(tops, reverse=True) and tops[0] - tops[-1] > 15, tops)
        self.assertEqual(got["grown"], [{"picture": "block", "top": "0px", "height": "30px"}, None])
        self.assertTrue(got["isAtRest"], "nothing is drawn any more")
        hole = got["hole"]
        self.assertTrue(hole["picture"] == "none" and 40 < hole["snowy"] < 85, hole)
        self.assertEqual(got["labelBefore"], "Stop the snow")
        self.assertEqual(got["stoppedState"], {"running": False, "canvases": 0, "label": "Start the snow", "stored": "0", "restoredPos": ""})
        self.assertEqual(got["resumedState"], {"running": True, "canvases": 1, "label": "Stop the snow", "stored": None})

    def test_a_fast_screen_gets_every_second_or_third_picture(self):
        self.assertEqual(run_node(JS_DOM_CONTROLLER, "screens"), [60, 75, 60, 72, 80])

    def test_reduced_motion_shows_full_lying_snow_without_falling(self):
        got = run_node(JS_DOM_CONTROLLER, "reduced")
        full = {"picture": "block", "top": "0px", "height": "30px"}
        self.assertEqual(got, {"canvases": 0, "rafs": 0, "before": full, "holeIsSeen": True, "grains": 0})

    def test_pictures_that_come_late_or_cannot_be_read(self):
        got = run_node(JS_DOM_CONTROLLER, "pictures")
        self.assertEqual(got["waits"], [[False, None, 0], [False, None, 0]])
        self.assertEqual(got["reads"], [1, 2, 2])
        self.assertEqual(got["begins"], [True, True])
        for hidden in got["hidden"]:
            # The picture is stretched, as long as there is less snow.
            young, old = hidden["young"], hidden["old"]
            self.assertEqual((young["picture"], old), ("block", {"picture": "block", "top": "0px", "height": "30px"}))
            self.assertTrue(5 < float(young["height"][:-2]) < 12 and 8 < float(young["top"][:-2]) < 14, young)
            self.assertTrue(hidden["isFull"] and hidden["grains"] == 0)

    def test_the_mouse_is_faster_than_the_first_frame(self):
        picture = {"picture": "block", "top": "0px", "height": "30px"}
        young, now_full, was_full = run_node(JS_DOM_CONTROLLER, "back_in_view")
        for swept, passed in (young, now_full, was_full):
            self.assertTrue(swept["hole"] < 0.01 and swept["grains"] > 10, swept)
            self.assertEqual((swept["look"]["picture"], swept["kept"]), ("none", 3))
            self.assertTrue(40 < swept["look"]["snowy"] < 85, swept)
            self.assertEqual((swept["rest"], passed["grains"]), (passed["rest"], 0))
        self.assertTrue(0.7 < young[1]["rest"] < 0.8, young)
        for _, passed in (now_full, was_full):
            self.assertEqual((passed["rest"], passed["look"], passed["kept"]), (1, picture, 0))

    def test_hidden_tab_offscreen_elements_and_storage_fallback(self):
        got = run_node(JS_DOM_CONTROLLER, "visibility_and_storage")
        self.assertEqual((got["beforeHidden"], got["whileHiddenRafs"], got["drawsWhileHidden"], got["resumedRafs"]), (1, 0, 0, 1))
        self.assertEqual(got["away"], [0, True, None])
        self.assertTrue(0.7 < got["back"][0] < 0.8 and got["back"][1] > 90, got["back"])
        self.assertTrue(got["stoppedWithoutStorage"] and got["persistedIdle"])
        self.assertEqual((got["idlePiles"], got["startedPiles"]), (0, 1))


if __name__ == "__main__":
    unittest.main()
