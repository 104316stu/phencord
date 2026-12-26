// Falling and lying holiday snow for phencord.com.
// Falling flakes match crates/phencord-backdrop/src/snow.rs and macos/snow.rs.
// Lying snow growth, sweeping, slopes and grains match crates/phencord-host/src/lying_snow/pile.rs.
(function (root) {
  'use strict';

  const f32 = Math.fround;
  const TAU = Math.PI * 2;
  const clamp = (v, lo, hi) => (v < lo ? lo : v > hi ? hi : v);

  // Falling snow constants (crates/phencord-backdrop/src/snow.rs & macos/snow.rs).
  const KINDS = Object.freeze([
    Object.freeze({ shape: 'dot', crowd: 110.0, radius: [f32(0.8), f32(1.7)], speed: [15.0, 26.0], alpha: [f32(0.60), f32(0.95)], blur: f32(0.5), swing: 4.0 }),
    Object.freeze({ shape: 'dot', crowd: 52.0, radius: [f32(1.8), f32(3.1)], speed: [28.0, 46.0], alpha: [f32(0.80), f32(1.00)], blur: f32(0.35), swing: 9.0 }),
    Object.freeze({ shape: 'star', crowd: 34.0, radius: [f32(3.4), f32(6.2)], speed: [26.0, 44.0], alpha: [f32(0.85), f32(1.00)], blur: 0.0, swing: 10.0 }),
    Object.freeze({ shape: 'star', crowd: 4.5, radius: [10.0, 15.0], speed: [60.0, 88.0], alpha: [f32(0.50), f32(0.75)], blur: f32(0.36), swing: 18.0 }),
  ]);
  const MOST_OF_A_KIND = 400.0;
  const WIND = f32(0.10);
  const COLOR = Object.freeze([240, 246, 255]);
  const PICTURE_SCALE = 2.0;
  const BAR = f32(0.17);
  const STAR_AXES = [[1, 0], [0.5, f32(0.8660254)], [-0.5, f32(0.8660254)]];
  const MOBILE_DENSITY = 0.55;

  // Lying snow constants (crates/phencord-host/src/lying_snow/pile.rs).
  const FIRST_DEPTH = f32(0.25);
  const TIME_TO_GROW = f32(600.0);
  const DEPTH_STEP = f32(1.0 / 48.0);
  const BRUSH = f32(15.0);
  const BARE = f32(0.45);
  const REACH = f32(3.0);
  const MOST_GRAINS = 90;
  const SNOW_OF_A_GRAIN = f32(5.0);
  const GRAVITY = f32(300.0);
  const PUSH = f32(0.16);
  const FASTEST_PUSH = f32(90.0);
  const EMPTY_F32 = new Float32Array(0);
  const STORAGE_KEY = 'phencord-snow';
  const VOID_TAGS = new Set(['AREA', 'BASE', 'BR', 'COL', 'EMBED', 'HR', 'IMG', 'INPUT', 'LINK', 'META', 'SOURCE', 'TRACK', 'WBR']);

  const MASK64 = 0xFFFFFFFFFFFFFFFFn;
  const [DICE_A, DICE_B, DICE_C, DICE_D] = [0x9E3779B97F4A7C15n, 0xD1B54A32D192ED03n, 0xBF58476D1CE4E5B9n, 0x94D049BB133111EBn];

  function dice(a, b) {
    let x = ((BigInt(a) * DICE_A) + (BigInt(b) * DICE_B)) & MASK64;
    x = ((x ^ (x >> 30n)) * DICE_C) & MASK64;
    x = ((x ^ (x >> 27n)) * DICE_D) & MASK64;
    return f32(Number((x ^ (x >> 31n)) >> 40n) / 16777216);
  }

  function between(pair, part) {
    const lo = f32(pair[0]), hi = f32(pair[1]);
    return f32(lo + f32(f32(hi - lo) * f32(part)));
  }

  function cover(kind, x, y, pixel) {
    const fx = f32(x), fy = f32(y), soft = Math.max(kind.blur, f32(pixel));
    let inside;
    if (kind.shape === 'dot') {
      inside = f32(f32(1 - f32(Math.hypot(fx, fy))) / soft);
    } else {
      const end = f32(f32(1 - BAR) - f32(soft / 2));
      let away = Infinity;
      for (const [dx, dy] of STAR_AXES) {
        const along = clamp(f32(f32(fx * dx) + f32(fy * dy)), -end, end);
        const d = f32(Math.hypot(f32(fx - f32(along * dx)), f32(fy - f32(along * dy))));
        if (d < away) away = d;
      }
      inside = f32(f32(f32(BAR - away) / soft) + 0.5);
    }
    inside = clamp(inside, 0, 1);
    return f32(f32(inside * inside) * f32(3 - f32(2 * inside)));
  }

  const fallFrom = (fall, round) => between(fall.from, dice(fall.name, 5n + BigInt(round >>> 0)));

  function snowfall(width, height, density = 1) {
    const w = f32(width), h = f32(height), d = f32(density), list = [];
    if (!(w > 0 && h > 0 && d > 0)) return list;
    for (let place = 0; place < KINDS.length; place++) {
      const kind = KINDS[place];
      const count = Math.min(Math.round(f32(f32(f32(f32(kind.crowd * d) * w) * h) / 1e6)), MOST_OF_A_KIND);
      for (let num = 0; num < count; num++) {
        const name = (BigInt(place) << 32n) | BigInt(num);
        const near = dice(name, 1n);
        const radius = between(kind.radius, near);
        const way = f32(h + f32(2 * radius));
        const lean = f32(WIND * way);
        const beside = f32(radius + kind.swing);
        list.push({
          name, kind: place, radius, diam: radius * 2, alpha: between(kind.alpha, dice(name, 0n)),
          way, time: f32(way / between(kind.speed, near)), start: dice(name, 2n), lean, swing: kind.swing,
          turnTime: between([8.0, 18.0], dice(name, 3n)), turn: dice(name, 4n),
          spin: kind.shape === 'star' ? f32(between([f32(0.07), f32(0.025)], near) * (num % 2 === 0 ? 1 : -1)) : 0,
          from: [f32(f32(-lean) - beside), f32(w + beside)], round: -1, fromX: 0,
        });
      }
    }
    return list;
  }

  function flakeAt(fall, time) {
    const ways = fall.start + time / fall.time, round = Math.trunc(ways), part = f32(ways - round);
    const turnW = fall.turn + time / fall.turnTime, turn = f32(turnW - Math.trunc(turnW));
    const spinW = time * fall.spin, spin = f32(spinW - Math.trunc(spinW));
    const x0 = fallFrom(fall, round), ang = f32(spin * f32(TAU));
    return {
      kind: fall.kind,
      x: f32(f32(x0 + f32(fall.lean * part)) + f32(fall.swing * f32(Math.sin(f32(turn * f32(TAU)))))),
      y: f32(f32(part * fall.way) - fall.radius),
      radius: fall.radius, alpha: fall.alpha, turned: [f32(Math.sin(ang)), f32(Math.cos(ang))],
    };
  }

  // Lying snow model: line-for-line port of crates/phencord-host/src/lying_snow/pile.rs.
  class Pile {
    constructor(seed) {
      this.depth = FIRST_DEPTH;
      this.lack = EMPTY_F32;
      this.grains = [];
      this.dice = ((seed >>> 0) | 1) >>> 0;
    }

    static full(seed) {
      const pile = new Pile(seed);
      pile.depth = f32(1.0);
      return pile;
    }

    grow(time) {
      const more = f32(Math.max(f32(time), 0) / TIME_TO_GROW);
      const over = Math.max(f32(f32(this.depth + more) - 1), 0);
      this.depth = Math.min(f32(this.depth + more), 1);
      if (over > 0) {
        let allZero = true;
        for (let i = 0; i < this.lack.length; i++) {
          const v = Math.max(f32(this.lack[i] - over), 0);
          this.lack[i] = v;
          if (v !== 0) allZero = false;
        }
        if (allZero) this.lack = EMPTY_F32;
      }
    }

    fall(time) {
      const dt = clamp(f32(time), 0, f32(0.1));
      let keep = 0;
      for (let i = 0; i < this.grains.length; i++) {
        const g = this.grains[i];
        g.vy = f32(g.vy + f32(GRAVITY * dt));
        g.x = f32(g.x + f32(g.vx * dt));
        g.y = f32(g.y + f32(g.vy * dt));
        g.alpha = f32(g.alpha - f32(g.fades * dt));
        if (g.alpha > 0) this.grains[keep++] = g;
      }
      this.grains.length = keep;
    }

    stretches(width) {
      const w = f32(width), found = [];
      const add = (from, to, lack) => {
        const depth = f32(Math.max(Math.round(f32(f32(this.depth - lack) / DEPTH_STEP)), 0) * DEPTH_STEP);
        const last = found[found.length - 1];
        if (last && last.depth === depth) last.to = to;
        else found.push({ from, to, depth });
      };
      if (this.lack.length === 0) add(0, w, 0);
      else {
        const count = f32(this.lack.length);
        for (let i = 0; i < this.lack.length; i++) add(f32(f32(i / count) * w), f32(f32((i + 1) / count) * w), this.lack[i]);
      }
      return found.filter((s) => s.depth > 0);
    }

    sweep(segment, time, size) {
      const fx = f32(segment[0][0]), fy = f32(segment[0][1]), tx = f32(segment[1][0]), ty = f32(segment[1][1]);
      const w = f32(size[0]), h = f32(size[1]), t = f32(time);
      if (w < 1 || !Number.isFinite(fx) || !Number.isFinite(fy) || !Number.isFinite(tx) || !Number.isFinite(ty)) return false;
      const wx = f32(tx - fx), wy = f32(ty - fy), denom = Math.max(t, f32(1 / 240));
      const sx = clamp(f32(f32(wx / denom) * PUSH), -FASTEST_PUSH, FASTEST_PUSH);
      const sy = clamp(f32(f32(wy / denom) * PUSH), -FASTEST_PUSH, FASTEST_PUSH);
      const steps = clamp(Math.ceil(f32(f32(Math.hypot(wx, wy)) / 3)), 1, 2000);
      let isSwept = false;
      for (let step = 1; step <= steps; step++) {
        const part = f32(step / steps), ax = f32(fx + f32(wx * part)), ay = f32(fy + f32(wy * part));
        const nearMax = Math.max(
          this._depthAt(f32(ax + f32(f32(-0.8) * BRUSH)), w),
          this._depthAt(ax, w),
          this._depthAt(f32(ax + f32(f32(0.8) * BRUSH)), w),
        );
        const top = f32(f32(-h) * nearMax);
        if (top < 0 && ay >= f32(top - REACH) && ay <= REACH && this._brush(ax, sx, sy, w, h)) isSwept = true;
      }
      return isSwept;
    }

    dropAll(push, size) {
      const w = f32(size[0]), h = f32(size[1]);
      this._fit(w);
      return this._take(clamp(f32(push), -FASTEST_PUSH, FASTEST_PUSH), 0, w, h, () => 0);
    }

    _depthAt(x, width) {
      if (!(x >= 0 && x < width)) return 0;
      const place = Math.trunc(f32(f32(x / width) * f32(this.lack.length)));
      return Math.max(f32(this.depth - (place < this.lack.length ? this.lack[place] : 0)), 0);
    }

    _brush(middle, sx, sy, width, height) {
      this._fit(width);
      const span = f32(1 - BARE);
      return this._take(sx, sy, width, height, (x) => {
        const away = clamp(f32(f32(f32(Math.abs(f32(x - middle)) / BRUSH) - BARE) / span), 0, 1);
        return f32(f32(away * away) * f32(3 - f32(2 * away)));
      });
    }

    _take(sx, sy, width, height, keep) {
      const len = this.lack.length, one = f32(width / f32(len)), halfStep = f32(DEPTH_STEP / 2);
      let loose = 0, isTaken = false;
      for (let place = 0; place < len; place++) {
        const x = f32(f32(place + 0.5) * one), depth = f32(this.depth - this.lack[place]);
        const left = Math.min(depth, keep(x));
        // Nothing at all stays right under the mouse, the rests would come back as dots.
        if (depth <= 0 || (left > 0 && f32(depth - left) < halfStep)) continue;
        this.lack[place] = f32(this.depth - left);
        isTaken = true;
        loose = f32(loose + f32(f32(f32(depth - left) * height) * one));
        while (loose > f32(f32(SNOW_OF_A_GRAIN * this._random()) * 2) && this.grains.length < MOST_GRAINS) {
          loose = f32(loose - SNOW_OF_A_GRAIN);
          const up = f32(left + f32(f32(depth - left) * this._random()));
          const r1 = this._random(), r2 = this._random(), r3 = this._random();
          const r4 = this._random(), r5 = this._random(), r6 = this._random();
          this.grains.push({
            x, y: f32(f32(-height) * up),
            radius: f32(f32(0.6) + f32(f32(f32(1.3) * r1) * r2)),
            alpha: 1,
            vx: f32(f32(sx * f32(f32(0.4) + r3)) + f32(44 * f32(r4 - 0.5))),
            vy: f32(f32(sy * f32(0.3)) - f32(46 * r5)),
            fades: f32(f32(1.1) + f32(f32(0.9) * r6)),
          });
        }
      }
      return isTaken;
    }

    _fit(width) {
      const count = clamp(Math.round(width), 1, 8192);
      if (this.lack.length === 0) this.lack = new Float32Array(count);
      else if (this.lack.length !== count) {
        const old = this.lack, next = new Float32Array(count), scale = f32(f32(old.length) / f32(count)), last = old.length - 1;
        for (let i = 0; i < count; i++) {
          const idx = Math.trunc(f32(f32(i + 0.5) * scale));
          next[i] = old[idx < last ? idx : last];
        }
        this.lack = next;
      }
    }

    _random() {
      let d = this.dice >>> 0;
      d = (d ^ (d << 13)) >>> 0;
      d = (d ^ (d >>> 17)) >>> 0;
      d = (d ^ (d << 5)) >>> 0;
      this.dice = d;
      return f32((d >>> 8) / 16777216);
    }
  }

  // Season, URL override and storage helpers.
  function isHoliday(date = new Date()) {
    const month = date.getMonth() + 1, day = date.getDate();
    return (month === 12 && day >= 15) || (month === 1 && day <= 25);
  }

  function shouldRun(options = {}) {
    const flag = new URLSearchParams(options.search ?? (typeof location !== 'undefined' ? location.search : '')).get('newyear');
    return flag === '1' ? true : flag === '0' ? false : isHoliday(options.date ?? new Date());
  }

  function readStopped(storage) {
    try {
      const s = storage !== undefined ? storage : (typeof localStorage !== 'undefined' ? localStorage : null);
      return s ? s.getItem(STORAGE_KEY) === '0' : false;
    } catch { return false; }
  }

  function writeStopped(stopped, storage) {
    try {
      const s = storage !== undefined ? storage : (typeof localStorage !== 'undefined' ? localStorage : null);
      if (!s) return false;
      if (stopped) s.setItem(STORAGE_KEY, '0');
      else s.removeItem(STORAGE_KEY);
      return true;
    } catch { return false; }
  }

  function isMobileDevice(win, nav) {
    const agent = nav?.userAgent || '';
    if (/Android|iPhone|iPad|Mobile/.test(agent) || (/Macintosh/.test(agent) && (nav?.maxTouchPoints || 0) > 1)) return true;
    return !!(win?.matchMedia?.('(pointer: coarse)')?.matches) || (win?.innerWidth || 1024) <= 640;
  }

  function makeSprites(doc) {
    return KINDS.map((kind) => {
      const side = Math.ceil(kind.radius[1] * PICTURE_SCALE * 2), middle = side / 2;
      const canvas = doc.createElement('canvas');
      canvas.width = canvas.height = side;
      const ctx = canvas.getContext('2d');
      if (!ctx) return canvas;
      const img = ctx.createImageData(side, side), data = img.data;
      let o = 0;
      for (let y = 0; y < side; y++) {
        for (let x = 0; x < side; x++) {
          const there = cover(kind, (x + 0.5 - middle) / middle, (y + 0.5 - middle) / middle, 1 / middle);
          data[o++] = COLOR[0]; data[o++] = COLOR[1]; data[o++] = COLOR[2]; data[o++] = Math.round(there * 255);
        }
      }
      ctx.putImageData(img, 0, 0);
      return canvas;
    });
  }

  const numAttr = (val, fallback) => (val === null || val === undefined || val === '' || !Number.isFinite(Number(val)) ? fallback : Number(val));

  function parseCapConfig(el, defaultSrc, index) {
    const attr = el.getAttribute('data-snow') || '';
    const src = el.getAttribute('data-snow-src') || (attr && attr !== '1' && attr !== 'true' ? attr : defaultSrc || '');
    if (!src) return null;
    const parts = (el.getAttribute('data-snow-inset') || '').trim().split(/\s+/).filter(Boolean);
    const inL = parts.length ? numAttr(parts[0], 0) : 0;
    const inR = parts.length > 1 ? numAttr(parts[1], inL) : inL;
    return {
      src, left: numAttr(el.getAttribute('data-snow-left'), inL), right: numAttr(el.getAttribute('data-snow-right'), inR),
      top: numAttr(el.getAttribute('data-snow-top'), 0), height: numAttr(el.getAttribute('data-snow-height'), 0),
      edge: numAttr(el.getAttribute('data-snow-edge'), 0), fixedWidth: numAttr(el.getAttribute('data-snow-width'), 0),
      z: el.getAttribute('data-snow-z'), seed: numAttr(el.getAttribute('data-snow-seed'), (index + 1) * 2654435761) >>> 0,
      dropAll: el.getAttribute('data-snow-drop') === 'all',
    };
  }

  function segmentHitsRect(fx, fy, tx, ty, x0, y0, x1, y1) {
    let t0 = 0, t1 = 1;
    const dx = tx - fx, dy = ty - fy;
    for (const [p, q] of [[-dx, fx - x0], [dx, x1 - fx], [-dy, fy - y0], [dy, y1 - fy]]) {
      if (p === 0) { if (q < 0) return false; }
      else {
        const r = q / p;
        if (p < 0) { if (r > t1) return false; if (r > t0) t0 = r; }
        else { if (r < t0) return false; if (r < t1) t1 = r; }
      }
    }
    return t0 <= t1;
  }

  const resolveLayerZ = (layer) => (layer === 'over' ? '20' : !layer || layer === 'under' ? '0' : String(layer));

  // Browser controller: one full-window canvas for falling snow + lying caps on [data-snow] elements.
  function createSnow(options = {}) {
    const win = options.window || (typeof window !== 'undefined' ? window : null);
    const doc = options.document || (typeof document !== 'undefined' ? document : null);
    const nav = options.navigator || (typeof navigator !== 'undefined' ? navigator : null);
    const perf = options.performance || (typeof performance !== 'undefined' ? performance : { now: () => Date.now() });
    if (!win || !doc || !doc.body) return null;

    const motionQuery = win.matchMedia ? win.matchMedia('(prefers-reduced-motion: reduce)') : null;
    let reducedMotion = options.reducedMotion !== undefined ? !!options.reducedMotion : !!(motionQuery && motionQuery.matches);
    let layer = options.layer ?? doc.documentElement?.getAttribute('data-snow-layer') ?? doc.body.getAttribute('data-snow-layer') ?? 'under';
    let timeScale = numAttr(options.timeScale ?? doc.documentElement?.getAttribute('data-snow-speed'), 1);
    if (!(timeScale > 0)) timeScale = 1;
    let running = false, destroyed = false;

    let fallCanvas = null, fallCtx = null, externalHost = null, sprites = null, flakes = [];
    let viewW = 0, viewH = 0, dpr = 1, rafId = 0, lastFrameMs = 0, snowTime = 0, snowClock = 0, lastGrowAt = 0, lastSyncAt = 0;
    let rectsDirty = true, seenTouch = false, mousePrev = null, io = null, ro = null, frameCount = 0;
    const touchPrev = new Map(), piles = [], visiblePiles = new Set(), grainPiles = new Set(), frameTimes = [];

    let toggleBtn = options.toggle || doc.querySelector('[data-snow-toggle]');
    const ownsToggle = !toggleBtn;
    if (ownsToggle) {
      toggleBtn = doc.createElement('button');
      toggleBtn.type = 'button';
      toggleBtn.setAttribute('data-snow-toggle', 'auto');
      toggleBtn.style.cssText = 'position:fixed;right:1rem;bottom:0.75rem;z-index:30;padding:0.32rem 0.65rem;border:1px solid rgb(246 238 221 / 0.24);border-radius:3px;background:rgb(5 24 30 / 0.72);color:var(--soft,#c5dad5);font:0.875rem/1.3 var(--plain,system-ui,sans-serif);cursor:pointer;';
      doc.body.appendChild(toggleBtn);
    }

    const syncToggle = () => {
      if (!toggleBtn) return;
      toggleBtn.hidden = false;
      toggleBtn.textContent = running ? 'Stop the snow' : 'Start the snow';
    };
    const onToggleClick = () => {
      const nextStopped = running;
      writeStopped(nextStopped, options.storage);
      if (nextStopped) stop();
      else start();
    };
    toggleBtn?.addEventListener('click', onToggleClick);
    syncToggle();

    function ensureFallCanvas() {
      if (fallCanvas || reducedMotion) return;
      sprites = sprites || makeSprites(doc);
      fallCanvas = doc.createElement('canvas');
      fallCanvas.setAttribute('aria-hidden', 'true');
      fallCanvas.style.cssText = `position:fixed;inset:0;width:100%;height:100%;pointer-events:none;z-index:${resolveLayerZ(layer)};`;
      fallCtx = fallCanvas.getContext('2d');
      doc.body.insertBefore(fallCanvas, doc.body.firstChild);
      rebuildFall(true);
    }

    function rebuildFall(force) {
      if (!fallCanvas) return;
      const nw = win.innerWidth || doc.documentElement.clientWidth || 0;
      const nh = win.innerHeight || doc.documentElement.clientHeight || 0;
      const ndpr = Math.min(Math.max(win.devicePixelRatio || 1, 1), 2);
      if (!force && Math.abs(nw - viewW) < 2 && Math.abs(nh - viewH) < 2 && ndpr === dpr) return;
      viewW = nw; viewH = nh; dpr = ndpr;
      const bw = Math.max(1, Math.round(viewW * dpr)), bh = Math.max(1, Math.round(viewH * dpr));
      if (fallCanvas.width !== bw || fallCanvas.height !== bh) { fallCanvas.width = bw; fallCanvas.height = bh; }
      fallCtx?.setTransform(dpr, 0, 0, dpr, 0, 0);
      flakes = snowfall(viewW, viewH, options.density ?? (isMobileDevice(win, nav) ? MOBILE_DENSITY : 1));
    }

    function measureItem(item) {
      const rect = item.el.getBoundingClientRect();
      item.rect = rect;
      item.width = item.cfg.fixedWidth > 0 ? item.cfg.fixedWidth : Math.max(0, rect.width - item.cfg.left - item.cfg.right);
      if (item.height <= 0 && item.naturalHeight > 0) item.height = item.naturalHeight / 2;
      if (item.edge <= 0 && item.height > 0) item.edge = Math.round(item.height * 0.55);
    }

    function positionCap(item) {
      const { box, cfg } = item;
      if (!box) return;
      if (item.external) {
        const r = item.rect || item.el.getBoundingClientRect();
        const b = doc.body.getBoundingClientRect ? doc.body.getBoundingClientRect() : { left: -(win.scrollX || 0), top: -(win.scrollY || 0) };
        const x = r.left - b.left + cfg.left, y = r.top - b.top + cfg.top - item.edge;
        if (item.extX === x && item.extY === y && item.extW === item.width && item.extH === item.height) return;
        item.extX = x; item.extY = y; item.extW = item.width; item.extH = item.height;
        Object.assign(box.style, { left: `${x}px`, top: `${y}px`, width: `${item.width}px`, height: `${item.height}px` });
      } else {
        const cs = win.getComputedStyle ? win.getComputedStyle(item.el) : null;
        const bt = cs ? parseFloat(cs.borderTopWidth) || 0 : 0, bl = cs ? parseFloat(cs.borderLeftWidth) || 0 : 0, br = cs ? parseFloat(cs.borderRightWidth) || 0 : 0;
        Object.assign(box.style, {
          left: `${cfg.left - bl}px`, top: `${cfg.top - item.edge - bt}px`, height: `${item.height}px`,
          width: cfg.fixedWidth > 0 ? `${cfg.fixedWidth}px` : '', right: cfg.fixedWidth > 0 ? '' : `${cfg.right - br}px`,
        });
      }
    }

    function mountCap(item) {
      const { el, cfg } = item;
      const cs = win.getComputedStyle ? win.getComputedStyle(el) : null;
      const clipped = VOID_TAGS.has(el.tagName) || !!(cs && (cs.overflowX !== 'visible' || cs.overflowY !== 'visible'));
      const box = doc.createElement('div');
      box.setAttribute('aria-hidden', 'true');
      box.className = 'phencord-snow-cap';
      box.style.cssText = `position:absolute;pointer-events:none;z-index:${cfg.z || '5'};`;
      item.box = box; item.external = clipped;
      if (!clipped) {
        if (cs && cs.position === 'static') { item.prevPosition = el.style.position ?? ''; el.style.position = 'relative'; }
        el.appendChild(box);
      } else {
        if (!externalHost) {
          externalHost = doc.createElement('div');
          externalHost.setAttribute('aria-hidden', 'true');
          externalHost.style.cssText = 'position:absolute;top:0;left:0;width:0;height:0;pointer-events:none;z-index:15;';
          doc.body.appendChild(externalHost);
        }
        externalHost.appendChild(box);
      }
      positionCap(item);
    }

    function ensureSlicePool(item, count) {
      while (item.pool.length < count) {
        const frame = doc.createElement('div');
        frame.style.cssText = 'position:absolute;top:0;height:100%;overflow:hidden;pointer-events:none;';
        const img = doc.createElement('img');
        img.src = item.cfg.src; img.alt = ''; img.decoding = 'async'; img.draggable = false;
        img.style.cssText = 'position:absolute;display:block;max-width:none;pointer-events:none;user-select:none;';
        if (item.height <= 0) {
          img.addEventListener('load', () => {
            if (!running || item.height > 0) return;
            item.naturalHeight = img.naturalHeight || 0;
            measureItem(item); positionCap(item); item.lastKey = ''; renderPile(item);
          }, { once: true });
        }
        frame.appendChild(img);
        item.box.appendChild(frame);
        item.pool.push({ frame, img });
      }
    }

    function renderPile(item) {
      if (!item.box) return;
      if (item.width < 1 || item.height <= 0) {
        if (item.cfg.src && item.height <= 0 && item.pool.length === 0) ensureSlicePool(item, 1);
        for (const slot of item.pool) slot.frame.style.display = 'none';
        item.lastKey = 'empty';
        return;
      }
      const stretches = item.pile.stretches(item.width);
      let key = `${item.width}|${item.height}|${item.edge}|${stretches.length}`;
      for (const s of stretches) key += `;${s.from},${s.to},${s.depth}`;
      if (key === item.lastKey) return;
      item.lastKey = key;
      ensureSlicePool(item, stretches.length);
      const fullSingle = stretches.length === 1 && stretches[0].from === 0 && Math.abs(stretches[0].to - item.width) < 1e-3;
      for (let i = 0; i < item.pool.length; i++) {
        const { frame, img } = item.pool[i];
        if (i >= stretches.length) { frame.style.display = 'none'; continue; }
        const s = stretches[i];
        Object.assign(frame.style, { display: 'block', left: fullSingle ? '0' : `${s.from}px`, width: fullSingle ? '100%' : `${s.to - s.from}px` });
        Object.assign(img.style, { left: fullSingle ? '0' : `${-s.from}px`, width: fullSingle ? '100%' : `${item.width}px`, top: `${item.edge * (1 - s.depth)}px`, height: `${item.height * s.depth}px` });
      }
    }

    function renderItemGrains(item) {
      const gs = item.pile.grains, pool = item.grainPool;
      while (pool.length < gs.length) {
        const dot = doc.createElement('span');
        dot.style.cssText = 'position:absolute;left:0;top:0;border-radius:50%;background:#fff;pointer-events:none;will-change:transform,opacity;';
        item.box.appendChild(dot);
        pool.push(dot);
      }
      for (let i = 0; i < pool.length; i++) {
        const dot = pool[i];
        if (i >= gs.length) { dot.style.display = 'none'; continue; }
        const g = gs[i], d = g.radius * 2;
        Object.assign(dot.style, { display: 'block', width: `${d}px`, height: `${d}px`, opacity: String(clamp(g.alpha, 0, 1)), transform: `translate3d(${g.x - g.radius}px,${item.edge + g.y - g.radius}px,0)` });
      }
    }

    function scanElements() {
      if (!running) return;
      for (let i = piles.length - 1; i >= 0; i--) {
        const item = piles[i];
        if (item.el.isConnected === false) {
          io?.unobserve?.(item.el); ro?.unobserve?.(item.el);
          item.box?.remove();
          if (item.prevPosition !== undefined) item.el.style.position = item.prevPosition;
          visiblePiles.delete(item); grainPiles.delete(item);
          piles.splice(i, 1);
        }
      }
      for (const el of doc.querySelectorAll('[data-snow]')) {
        if (piles.some((p) => p.el === el)) continue;
        const cfg = parseCapConfig(el, options.capSrc, piles.length);
        if (!cfg) continue;
        const item = {
          el, cfg, pile: reducedMotion ? Pile.full(cfg.seed) : new Pile(cfg.seed),
          height: cfg.height, edge: cfg.edge, naturalHeight: 0, width: 0, rect: null, box: null,
          external: false, prevPosition: undefined, pool: [], grainPool: [], lastKey: '', grownAt: snowClock, visible: !io,
        };
        measureItem(item); mountCap(item); piles.push(item);
        const vh = win.innerHeight || doc.documentElement.clientHeight || 0;
        const inView = !io || !item.rect || (item.rect.bottom >= -80 && item.rect.top <= (vh || 9999) + 80);
        item.visible = inView;
        if (inView) visiblePiles.add(item);
        if (io) io.observe(el);
        if (ro) {
          ro.observe(el);
          if (item.external && el.parentElement) ro.observe(el.parentElement);
        }
        renderPile(item);
      }
    }

    function syncExternal() {
      for (const item of piles) {
        if (!item.external) continue;
        item.rect = item.el.getBoundingClientRect();
        const w = item.cfg.fixedWidth > 0 ? item.cfg.fixedWidth : Math.max(0, item.rect.width - item.cfg.left - item.cfg.right);
        if (Math.abs(w - item.width) >= 0.5) { item.width = w; renderPile(item); }
        positionCap(item);
      }
    }

    function refreshVisibleRects() {
      if (!rectsDirty) return;
      rectsDirty = false;
      for (const item of visiblePiles) {
        const r = item.el.getBoundingClientRect();
        item.rect = r;
        const w = item.cfg.fixedWidth > 0 ? item.cfg.fixedWidth : Math.max(0, r.width - item.cfg.left - item.cfg.right);
        if (Math.abs(w - item.width) >= 0.5) { item.width = w; positionCap(item); renderPile(item); }
        else if (item.external) positionCap(item);
      }
    }

    function sweepSegment(fx, fy, tx, ty, dt) {
      if (!running || visiblePiles.size === 0) return;
      refreshVisibleRects();
      for (const item of visiblePiles) {
        const r = item.rect;
        if (!r || item.width < 1 || item.edge <= 0) continue;
        const ox = r.left + item.cfg.left, oy = r.top + item.cfg.top;
        const lfx = fx - ox, lfy = fy - oy, ltx = tx - ox, lty = ty - oy, w = item.width, h = item.edge;
        let swept = false;
        if (item.cfg.dropAll || w < 64) {
          if (segmentHitsRect(lfx, lfy, ltx, lty, -REACH, -h - REACH, w + REACH, w)) {
            swept = item.pile.dropAll(((tx - fx) / Math.max(dt, 1 / 240)) * PUSH, [w, h]);
          }
        } else if (segmentHitsRect(lfx, lfy, ltx, lty, -BRUSH, -h - REACH, w + BRUSH, REACH)) {
          swept = item.pile.sweep([[lfx, lfy], [ltx, lty]], dt, [w, h]);
        }
        if (swept) {
          if (reducedMotion) item.pile.grains.length = 0;
          renderPile(item);
          if (item.pile.grains.length > 0) { renderItemGrains(item); grainPiles.add(item); ensureLoop(); }
        }
      }
    }

    const onPointerMove = (e) => {
      if (!running || (e.pointerType === 'touch' && seenTouch)) return;
      const list = typeof e.getCoalescedEvents === 'function' && e.getCoalescedEvents().length ? e.getCoalescedEvents() : [e];
      for (const ev of list) {
        const t = (ev.timeStamp || perf.now()) / 1000;
        if (mousePrev) sweepSegment(mousePrev.x, mousePrev.y, ev.clientX, ev.clientY, t > mousePrev.t ? t - mousePrev.t : 1 / 60);
        mousePrev = { x: ev.clientX, y: ev.clientY, t };
      }
    };
    const onPointerReset = () => { mousePrev = null; };
    const onPointerOut = (e) => { if (!e.relatedTarget) mousePrev = null; };
    const onTouchStart = (e) => {
      seenTouch = true;
      const t = perf.now() / 1000;
      for (const tc of e.changedTouches) touchPrev.set(tc.identifier, { x: tc.clientX, y: tc.clientY, t });
    };
    const onTouchMove = (e) => {
      seenTouch = true;
      const t = perf.now() / 1000;
      for (const tc of e.changedTouches) {
        const prev = touchPrev.get(tc.identifier);
        if (prev) sweepSegment(prev.x, prev.y, tc.clientX, tc.clientY, Math.max(t - prev.t, 1 / 240));
        touchPrev.set(tc.identifier, { x: tc.clientX, y: tc.clientY, t });
      }
    };
    const onTouchEnd = (e) => { for (const tc of e.changedTouches) touchPrev.delete(tc.identifier); };
    const onScroll = () => { rectsDirty = true; };
    const onResize = () => { rectsDirty = true; rebuildFall(false); syncExternal(); };

    function drawFall() {
      if (!fallCtx || !sprites || reducedMotion) return;
      fallCtx.setTransform(1, 0, 0, 1, 0, 0);
      fallCtx.clearRect(0, 0, fallCanvas.width, fallCanvas.height);
      fallCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
      let inDots = true;
      for (let i = 0; i < flakes.length; i++) {
        const f = flakes[i], ways = f.start + snowTime / f.time, round = Math.trunc(ways);
        if (round !== f.round) { f.round = round; f.fromX = fallFrom(f, round); }
        const part = ways - round, y = part * f.way - f.radius;
        if (y + f.radius < 0 || y - f.radius > viewH) continue;
        const x = f.fromX + f.lean * part + f.swing * Math.sin(((f.turn + snowTime / f.turnTime) % 1) * TAU);
        if (x + f.radius < 0 || x - f.radius > viewW) continue;
        fallCtx.globalAlpha = f.alpha;
        const sprite = sprites[f.kind];
        if (f.spin === 0) {
          if (!inDots) { fallCtx.setTransform(dpr, 0, 0, dpr, 0, 0); inDots = true; }
          fallCtx.drawImage(sprite, x - f.radius, y - f.radius, f.diam, f.diam);
        } else {
          inDots = false;
          const ang = ((snowTime * f.spin) % 1) * TAU, c = Math.cos(ang) * dpr, s = Math.sin(ang) * dpr;
          fallCtx.setTransform(c, s, -s, c, x * dpr, y * dpr);
          fallCtx.drawImage(sprite, -f.radius, -f.radius, f.diam, f.diam);
        }
      }
      fallCtx.globalAlpha = 1;
    }

    function step(rawDt) {
      if (!running || doc.hidden) return;
      const t0 = perf.now(), dt = clamp(rawDt, 0, 0.1);
      if (!reducedMotion) {
        snowTime += dt; snowClock += dt * timeScale;
        drawFall();
        if (snowTime - lastSyncAt >= 0.25) {
          lastSyncAt = snowTime;
          for (const item of visiblePiles) {
            if (!item.external) continue;
            item.rect = item.el.getBoundingClientRect();
            positionCap(item);
          }
        }
        if (snowTime - lastGrowAt >= Math.min(4.0, 4.0 / timeScale)) {
          lastGrowAt = snowTime;
          for (const item of visiblePiles) {
            const delta = snowClock - item.grownAt;
            if (delta > 0) { item.pile.grow(delta); item.grownAt = snowClock; renderPile(item); }
          }
        }
      }
      for (const item of grainPiles) {
        item.pile.fall(dt); renderItemGrains(item);
        if (item.pile.grains.length === 0) grainPiles.delete(item);
      }
      const took = perf.now() - t0;
      frameCount++;
      if (frameTimes.length < 300) frameTimes.push(took); else frameTimes[frameCount % 300] = took;
    }

    function tick(nowMs) {
      rafId = 0;
      if (!running || doc.hidden) return;
      const dt = lastFrameMs ? (nowMs - lastFrameMs) / 1000 : 1 / 60;
      lastFrameMs = nowMs;
      step(dt);
      if (!reducedMotion || grainPiles.size > 0) rafId = win.requestAnimationFrame(tick);
    }

    const ensureLoop = () => { if (running && !doc.hidden && !rafId && (!reducedMotion || grainPiles.size > 0)) { lastFrameMs = 0; rafId = win.requestAnimationFrame(tick); } };
    const stopLoop = () => { if (rafId) { win.cancelAnimationFrame(rafId); rafId = 0; } lastFrameMs = 0; };
    const onVisibility = () => { mousePrev = null; touchPrev.clear(); if (doc.hidden) stopLoop(); else ensureLoop(); };
    const onMotionChange = (e) => {
      reducedMotion = !!e.matches;
      if (!running) return;
      if (reducedMotion) {
        stopLoop(); fallCanvas?.remove(); fallCanvas = fallCtx = null; flakes = [];
        for (const item of piles) { item.pile = Pile.full(item.cfg.seed); item.grownAt = snowClock; renderPile(item); renderItemGrains(item); }
        grainPiles.clear();
      } else { ensureFallCanvas(); ensureLoop(); }
    };

    const listeners = [
      [win, 'pointermove', onPointerMove, { passive: true }], [win, 'pointerout', onPointerOut, { passive: true }],
      [doc, 'mouseleave', onPointerReset, { passive: true }], [win, 'blur', onPointerReset, { passive: true }],
      [win, 'touchstart', onTouchStart, { passive: true }], [win, 'touchmove', onTouchMove, { passive: true }],
      [win, 'touchend', onTouchEnd, { passive: true }], [win, 'touchcancel', onTouchEnd, { passive: true }],
      [win, 'scroll', onScroll, { passive: true }], [win, 'resize', onResize, { passive: true }],
      [win, 'load', syncExternal, { passive: true }],
      [doc, 'visibilitychange', onVisibility, false],
    ];

    function start() {
      if (running || destroyed) return;
      running = true;
      if (options.reducedMotion === undefined && motionQuery) reducedMotion = !!motionQuery.matches;
      ensureFallCanvas();
      if (typeof win.IntersectionObserver === 'function') {
        io = new win.IntersectionObserver((entries) => {
          for (const entry of entries) {
            const item = piles.find((p) => p.el === entry.target);
            if (!item) continue;
            item.visible = entry.isIntersecting;
            if (entry.isIntersecting) {
              visiblePiles.add(item); rectsDirty = true;
              if (!reducedMotion && snowClock > item.grownAt) { item.pile.grow(snowClock - item.grownAt); item.grownAt = snowClock; renderPile(item); }
            } else visiblePiles.delete(item);
          }
        }, { rootMargin: '80px 0px' });
      }
      if (typeof win.ResizeObserver === 'function') {
        ro = new win.ResizeObserver((entries) => {
          rectsDirty = true;
          for (const entry of entries) {
            const item = piles.find((p) => p.el === entry.target);
            if (item) { measureItem(item); positionCap(item); renderPile(item); }
          }
          syncExternal();
        });
        ro.observe(doc.body);
      }
      scanElements();
      doc.fonts?.ready?.then?.(() => { if (running) syncExternal(); });
      for (const [target, ev, fn, opts] of listeners) target.addEventListener(ev, fn, opts);
      motionQuery?.addEventListener?.('change', onMotionChange);
      ensureLoop(); syncToggle();
    }

    function stop() {
      if (!running) return;
      running = false; stopLoop();
      for (const [target, ev, fn] of listeners) target.removeEventListener(ev, fn);
      motionQuery?.removeEventListener?.('change', onMotionChange);
      io?.disconnect(); io = null; ro?.disconnect(); ro = null;
      fallCanvas?.remove(); fallCanvas = fallCtx = null; flakes = [];
      externalHost?.remove(); externalHost = null;
      for (const item of piles) { item.box?.remove(); if (item.prevPosition !== undefined) item.el.style.position = item.prevPosition; }
      piles.length = 0; visiblePiles.clear(); grainPiles.clear(); mousePrev = null; touchPrev.clear();
      syncToggle();
    }

    function destroy() {
      stop(); destroyed = true;
      toggleBtn?.removeEventListener('click', onToggleClick);
      if (ownsToggle) toggleBtn?.remove();
    }

    if (!(options.stopped !== undefined ? !!options.stopped : readStopped(options.storage))) start();

    return {
      start, stop, destroy, step, refresh: scanElements,
      isRunning: () => running, isReducedMotion: () => reducedMotion, getLayer: () => layer,
      setLayer(next) { layer = next; if (fallCanvas) fallCanvas.style.zIndex = resolveLayerZ(layer); },
      setTimeScale(scale) { if (Number.isFinite(scale) && scale > 0) timeScale = scale; },
      getPiles: () => piles,
      stats() {
        const sorted = [...frameTimes].sort((a, b) => a - b);
        const avg = sorted.length ? sorted.reduce((a, b) => a + b, 0) / sorted.length : 0;
        const p95 = sorted.length ? sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95))] : 0;
        const max = sorted.length ? sorted[sorted.length - 1] : 0;
        let grains = 0;
        for (const p of piles) grains += p.pile.grains.length;
        return { flakes: flakes.length, piles: piles.length, visiblePiles: visiblePiles.size, grains, frames: frameCount, avgMs: +avg.toFixed(3), p95Ms: +p95.toFixed(3), maxMs: +max.toFixed(3) };
      },
    };
  }

  const api = {
    KINDS, WIND, COLOR, PICTURE_SCALE, MOST_OF_A_KIND, MOBILE_DENSITY,
    FIRST_DEPTH, TIME_TO_GROW, DEPTH_STEP, BRUSH, BARE, REACH, MOST_GRAINS, SNOW_OF_A_GRAIN, GRAVITY, PUSH, FASTEST_PUSH, STORAGE_KEY,
    cover, dice, snowfall, flakeAt, Pile,
    isHoliday, shouldRun, readStopped, writeStopped, isMobileDevice, createSnow, instance: null,
  };

  if (typeof module === 'object' && module.exports) module.exports = api;
  root.PhencordSnow = api;

  if (typeof document !== 'undefined' && typeof window !== 'undefined' && !document.documentElement?.hasAttribute('data-snow-manual')) {
    const boot = () => { if (!api.instance && shouldRun()) api.instance = createSnow(); };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot, { once: true });
    else boot();
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
