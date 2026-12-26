// Live string-art phoenix for the website, running the installer's Rust picture code compiled to
// WebAssembly. Works as an ES module on the main thread and hosts itself as a module Worker with
// OffscreenCanvas when available, falling back to the main thread otherwise. Until WASM paints its
// first frame, without WebAssembly, or under prefers-reduced-motion: reduce, the static picture
// inside [data-bird] stays untouched.

const PRESETS = {
  empty: 0,
  without: 1,
  plugged: 2,
  partly: 3,
  faded: 4,
  damaged: 5,
  refused: 6,
  unplugged: 7,
  flying: 8,
  downloading: 9,
  tightening: 10,
  coloring: 11,
  bleaching: 12,
};

const COLORS = { undyed: 0, faded: 1 };
const WORKS = { none: 0, tighten: 1, color: 2, bleach: 3 };
const STEP_MOVING = 1;
const STEP_PAINTED = 2;
const STEP_FLOWN = 4;
const PTR_PLUCKED = 1;
const PTR_OVER_BIRD = 2;
const FIRST_DT = 1 / 60;
const MAX_DT = 0.05;
const TAP_DISTANCE = 14;
const MAIN_THREAD_MAX_PIXELS = 650_000;

const IS_WORKER = typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope;

const compiledModules = new Map();

async function loadWasmModule(url) {
  if (!compiledModules.has(url)) {
    compiledModules.set(
      url,
      (async () => {
        const res = await fetch(url);
        if (!res.ok) throw new Error(`bird wasm fetch failed: ${res.status}`);
        if (typeof WebAssembly.compileStreaming === 'function') {
          try {
            return await WebAssembly.compileStreaming(res.clone());
          } catch {
            // Fall back when the server does not send application/wasm.
          }
        }
        return WebAssembly.compile(await res.arrayBuffer());
      })().catch((err) => {
        compiledModules.delete(url);
        throw err;
      }),
    );
  }
  return compiledModules.get(url);
}

function encodeColor(color) {
  if (color == null) return -1;
  if (typeof color === 'number') return 10 + (((color % 4) + 4) % 4);
  return COLORS[color] ?? -1;
}

function encodeWork(work) {
  if (typeof work === 'number') return work;
  return WORKS[work] ?? 0;
}

function presetId(name) {
  if (typeof name === 'number') return name;
  return PRESETS[name] ?? PRESETS.plugged;
}

// ---- Core WASM + Canvas 2D runner (used both inside Worker and on main-thread fallback) ----

class BirdRunner {
  constructor(canvas, wasm, calm, onUpdate) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    this.e = wasm.exports;
    this.h = this.e.bird_new(calm ? 1 : 0);
    this.onUpdate = onUpdate;
    this.active = true;
    this.moving = false;
    this.needsPaint = false;
    this.rafId = 0;
    this.lastTime = 0;
    this.frames = 0;
    this.lastFrameMs = 0;
    this.maxFrameMs = 0;
    this.overBird = false;
    this.palette = 0;
    this.flown = false;
    this.width = 0;
    this.height = 0;
    this.dpr = 1;
    this.cachedBuf = null;
    this.cachedPtr = 0;
    this.cachedW = 0;
    this.cachedH = 0;
    this.cachedImage = null;
  }

  resize(width, height, dpr, stage) {
    if (!(width > 0 && height > 0)) return;
    this.width = width;
    this.height = height;
    this.dpr = dpr;
    if (stage) this.e.bird_resize_stage(this.h, width, height, dpr, stage.left, stage.top, stage.scale, stage.thick);
    else this.e.bird_resize(this.h, width, height, dpr);
    this.needsPaint = true;
    this.schedule();
  }

  setActive(active) {
    const next = Boolean(active);
    if (this.active === next) return;
    this.active = next;
    if (!next) {
      if (this.rafId) {
        cancelAnimationFrame(this.rafId);
        this.rafId = 0;
      }
      this.lastTime = 0;
    } else if (this.moving || this.needsPaint) {
      this.schedule();
    }
  }

  applyCommand(cmd) {
    const e = this.e;
    const h = this.h;
    switch (cmd.type) {
      case 'preset':
        e.bird_show_preset(h, presetId(cmd.name), cmd.instant ? 1 : 0);
        this.moving = true;
        break;
      case 'look': {
        const l = cmd.look || {};
        e.bird_set_look(
          h,
          l.laid === null ? -1 : (l.laid ?? 1),
          l.slack ?? 0,
          l.dyed ?? 0,
          encodeColor(l.color),
          l.brass ? 1 : 0,
          l.card ?? 0,
          l.lost ?? 0,
          l.knot ? 1 : 0,
          l.unplugged ? 1 : 0,
          l.flying ? 1 : 0,
          encodeWork(l.work),
          l.dyeable ? 1 : 0,
          cmd.instant ? 1 : 0,
        );
        this.moving = true;
        break;
      }
      case 'startLaying':
        e.bird_start_laying(h, cmd.dyed === false ? 0 : 1, cmd.slack ?? 0);
        this.moving = true;
        break;
      case 'setShare':
        e.bird_set_share(h, cmd.share == null ? -1 : cmd.share, cmd.slack ?? 0, cmd.dyed ?? 0);
        this.moving = true;
        break;
      case 'fly':
        e.bird_fly(h);
        this.moving = true;
        break;
      case 'land':
        e.bird_land(h);
        this.moving = true;
        break;
      case 'nextDye':
        this.palette = e.bird_next_dye(h);
        this.moving = true;
        this.onUpdate('dye', this.snapshot());
        break;
      case 'setPalette':
        this.palette = e.bird_set_palette(h, cmd.index | 0);
        this.moving = true;
        this.onUpdate('dye', this.snapshot());
        break;
      case 'setLostPins':
        e.bird_set_lost_pins(h, cmd.count | 0);
        this.moving = true;
        break;
      case 'setUnplugged':
        e.bird_set_unplugged(h, cmd.unplugged ? 1 : 0, cmd.slack ?? 0.45);
        this.moving = true;
        break;
      case 'setKnot':
        e.bird_set_knot(h, cmd.knot ? 1 : 0);
        this.moving = true;
        break;
      case 'setEager':
        e.bird_set_eager(h, cmd.eager ? 1 : 0);
        this.moving = true;
        break;
      case 'playChord':
        e.bird_play_chord(h, cmd.strength ?? 3, cmd.seconds ?? 0.8, cmd.fromTail ? 1 : 0);
        this.moving = true;
        break;
      case 'pluck':
        if (e.bird_pluck_stage(h, cmd.x1, cmd.y1, cmd.x2, cmd.y2)) this.moving = true;
        break;
      case 'setCalm':
        e.bird_set_calm(h, cmd.calm ? 1 : 0);
        this.moving = true;
        break;
      case 'pointerMove': {
        const flags = e.bird_pointer_move(h, cmd.x, cmd.y);
        const over = Boolean(flags & PTR_OVER_BIRD);
        if (over !== this.overBird) {
          this.overBird = over;
          this.onUpdate('hover', { overBird: over });
        }
        if (flags & PTR_PLUCKED) this.moving = true;
        break;
      }
      case 'pointerLeave':
        e.bird_pointer_leave(h);
        if (this.overBird) {
          this.overBird = false;
          this.onUpdate('hover', { overBird: false });
        }
        return;
      case 'click':
        if (e.bird_click(h, cmd.x, cmd.y)) {
          this.palette = e.bird_palette(h);
          this.moving = true;
          this.onUpdate('dye', this.snapshot());
        }
        break;
      case 'resize':
        this.resize(cmd.width, cmd.height, cmd.dpr, cmd.stage);
        return;
      case 'active':
        this.setActive(cmd.active);
        return;
      case 'step':
        this.tick(cmd.dt ?? FIRST_DT, true);
        return;
      case 'settle':
        this.settleSync(cmd.maxFrames ?? 2400);
        return;
      default:
        return;
    }
    this.schedule();
  }

  schedule() {
    if (!this.active || this.rafId || (!this.moving && !this.needsPaint)) return;
    this.rafId = requestAnimationFrame((now) => {
      this.rafId = 0;
      const dt = this.lastTime ? Math.min(Math.max((now - this.lastTime) / 1000, 0), MAX_DT) : FIRST_DT;
      this.lastTime = now;
      this.tick(dt, false);
      if (this.moving && this.active) this.schedule();
      else this.lastTime = 0;
    });
  }

  tick(dt, forcePaint) {
    const start = performance.now();
    const flags = this.e.bird_advance(this.h, dt);
    const painted = Boolean(flags & STEP_PAINTED);
    this.moving = Boolean(flags & STEP_MOVING);
    this.flown = Boolean(flags & STEP_FLOWN);
    if (this.e.bird_lift(this.h) > 0 || this.wasUp) {
      this.wasUp = this.e.bird_lift(this.h) > 0;
      this.onUpdate('air', { head: [0, 1, 2].map((which) => this.e.bird_head(this.h, which)), up: this.wasUp, flown: this.flown });
    }
    if (painted || forcePaint) {
      this.blit();
      this.needsPaint = false;
      const elapsed = performance.now() - start;
      this.frames += 1;
      this.lastFrameMs = elapsed;
      if (this.frames > 1 && elapsed > this.maxFrameMs) this.maxFrameMs = elapsed;
      if (this.frames === 1) this.onUpdate('firstFrame', this.snapshot());
    }
  }

  settleSync(maxFrames) {
    const start = performance.now();
    for (let i = 0; i < maxFrames; i += 1) {
      const flags = this.e.bird_advance(this.h, FIRST_DT);
      this.moving = Boolean(flags & STEP_MOVING);
      this.flown = Boolean(flags & STEP_FLOWN);
      if (!this.moving) break;
    }
    this.blit();
    this.needsPaint = false;
    this.frames += 1;
    this.lastFrameMs = performance.now() - start;
    if (this.frames === 1) this.onUpdate('firstFrame', this.snapshot());
    else this.onUpdate('state', this.snapshot());
  }

  readPixels() {
    const e = this.e;
    const h = this.h;
    const width = e.bird_width(h);
    const height = e.bird_height(h);
    const ptr = e.bird_pixels_ptr(h);
    const len = e.bird_pixels_len(h);
    const pixels = len ? new Uint8Array(e.memory.buffer, ptr, len).slice() : new Uint8Array(0);
    return { width, height, pixels };
  }

  blit() {
    const e = this.e;
    const h = this.h;
    const w = e.bird_width(h);
    const ht = e.bird_height(h);
    const ptr = e.bird_pixels_ptr(h);
    const len = e.bird_pixels_len(h);
    if (!w || !ht || !len || !this.ctx) return;
    if (this.canvas.width !== w || this.canvas.height !== ht) {
      this.canvas.width = w;
      this.canvas.height = ht;
    }
    const buf = e.memory.buffer;
    if (buf !== this.cachedBuf || ptr !== this.cachedPtr || w !== this.cachedW || ht !== this.cachedH) {
      this.cachedBuf = buf;
      this.cachedPtr = ptr;
      this.cachedW = w;
      this.cachedH = ht;
      this.cachedImage = new ImageData(new Uint8ClampedArray(buf, ptr, len), w, ht);
    }
    this.ctx.putImageData(this.cachedImage, 0, 0);
  }

  snapshot() {
    const e = this.e;
    const h = this.h;
    return {
      ready: this.frames > 0,
      moving: this.moving,
      laid: e.bird_laid_share(h),
      dyed: e.bird_dyed_share(h),
      palette: e.bird_palette(h),
      awayPins: e.bird_away_pins(h),
      lift: e.bird_lift(h),
      flown: Boolean(e.bird_is_flown(h)),
      overBird: Boolean(e.bird_is_over_bird(h)),
      calm: Boolean(e.bird_is_calm(h)),
      width: this.width,
      height: this.height,
      pixelWidth: e.bird_width(h),
      pixelHeight: e.bird_height(h),
      dpr: this.dpr,
      frames: this.frames,
      lastFrameMs: this.lastFrameMs,
      maxFrameMs: this.maxFrameMs,
    };
  }

  destroy() {
    if (this.rafId) cancelAnimationFrame(this.rafId);
    this.rafId = 0;
    this.e.bird_free(this.h);
    this.h = 0;
  }
}

// ---- Worker entrypoint (when spawned as new Worker(import.meta.url, { type: 'module' })) ----

if (IS_WORKER) {
  let runner = null;
  const reply = (type, payload) => self.postMessage({ type, ...payload });
  self.onmessage = async (event) => {
    const msg = event.data;
    if (msg.type === 'init') {
      try {
        const mod = await loadWasmModule(msg.wasmUrl);
        const wasm = await WebAssembly.instantiate(mod, {});
        runner = new BirdRunner(msg.canvas, wasm, msg.calm, (kind, data) => reply(kind, { data }));
        runner.setActive(msg.active);
        runner.resize(msg.width, msg.height, msg.dpr, msg.stage);
        for (const cmd of msg.queue) runner.applyCommand(cmd);
        reply('ready', { data: runner.snapshot() });
      } catch (err) {
        reply('error', { message: String(err) });
      }
      return;
    }
    if (!runner) return;
    if (msg.type === 'destroy') {
      runner.destroy();
      runner = null;
      self.close();
      return;
    }
    if (msg.type === 'state') {
      reply('reply', { id: msg.id, data: runner.snapshot() });
      return;
    }
    if (msg.type === 'readPixels') {
      const snap = runner.readPixels();
      self.postMessage({ type: 'reply', id: msg.id, data: snap }, [snap.pixels.buffer]);
      return;
    }
    if (msg.type === 'step' || msg.type === 'settle') {
      runner.applyCommand(msg);
      reply('reply', { id: msg.id, data: runner.snapshot() });
      return;
    }
    runner.applyCommand(msg);
  };
}

// ---- Main-thread controller & DOM mount ----

function defaultWasmUrl(el) {
  const attr = el.dataset.birdWasm || el.dataset.bird;
  if (attr) return new URL(attr, document.baseURI).href;
  return new URL('./bird.wasm', import.meta.url).href;
}

function reducedMotionMatches() {
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function computeDpr(width, height, rawDpr, maxDpr, isWorker) {
  const capped = Math.min(Math.max(rawDpr || 1, 0.5), maxDpr);
  if (isWorker || !(width > 0 && height > 0)) return capped;
  const maxByBudget = Math.sqrt(MAIN_THREAD_MAX_PIXELS / (width * height));
  return Math.max(0.75, Math.min(capped, maxByBudget));
}

function canUseWorker(canvas, option) {
  if (option === false || option === 'off') return false;
  if (typeof Worker !== 'function' || typeof canvas.transferControlToOffscreen !== 'function') return false;
  if (typeof location !== 'undefined' && location.protocol === 'file:') return false;
  return true;
}

const mounted = new WeakMap();

export function mountBird(el, options = {}) {
  if (!el || IS_WORKER) return null;
  if (mounted.has(el)) return mounted.get(el);

  const reducedMode = options.reducedMotion || el.dataset.birdReducedMotion || 'still';
  const wasmUrl = options.wasmUrl || defaultWasmUrl(el);
  const initialPreset = options.preset || el.dataset.birdPreset || 'plugged';
  const initialShare = options.share ?? (el.dataset.birdShare != null ? Number(el.dataset.birdShare) : null);
  const maxDpr = options.maxDpr ?? (el.dataset.birdDpr ? Number(el.dataset.birdDpr) : 2);
  const workerOpt = options.worker ?? (el.dataset.birdWorker === 'off' ? false : true);
  const deferLoad = options.defer !== false;

  const fallbackNodes = [...el.children];
  const queue = [];
  const pendingReplies = new Map();
  const waiting = [];
  let nextReplyId = 1;
  let canvas = null;
  let worker = null;
  let runner = null;
  let mode = 'idle';
  let started = false;
  let destroyed = false;
  let readyShown = false;
  let inView = true;
  let tabVisible = typeof document === 'undefined' || document.visibilityState !== 'hidden';
  let downAt = null;
  let lastSnapshot = { ready: false, mode: 'still', palette: 0, frames: 0, lastFrameMs: 0, maxFrameMs: 0 };
  let resizeObserver = null;
  let intersectionObserver = null;
  let dprMedia = null;
  let resolveReady;
  const ready = new Promise((resolve) => {
    resolveReady = resolve;
  });

  if (initialShare != null && Number.isFinite(initialShare)) {
    queue.push({ type: 'preset', name: 'empty', instant: true });
    queue.push({ type: 'setShare', share: initialShare, slack: options.slack ?? 0, dyed: options.dyed ?? 0 });
  } else {
    queue.push({ type: 'preset', name: initialPreset, instant: options.instant !== false });
  }

  const isActive = () => tabVisible && inView && !destroyed;

  const showCanvas = () => {
    if (readyShown || destroyed || !canvas) return;
    readyShown = true;
    canvas.style.opacity = '1';
    for (const node of fallbackNodes) {
      if (node !== canvas) node.style.visibility = 'hidden';
    }
    el.dataset.birdReady = '1';
    el.dataset.birdMode = mode;
    el.dispatchEvent(new CustomEvent('bird:ready', { bubbles: true, detail: { mode, bird: handle } }));
    resolveReady(handle);
    for (const ask of waiting.splice(0)) ask();
  };

  // Shows the drawing again. Whoever still waits for the bird gets what was known last.
  const restoreFallback = (state) => {
    const wasShown = readyShown;
    readyShown = false;
    runner = null;
    for (const node of fallbackNodes) {
      if (node !== canvas) node.style.visibility = '';
    }
    if (canvas) {
      canvas.remove();
      canvas = null;
    }
    delete el.dataset.birdReady;
    el.dataset.birdMode = state;
    mode = state;
    for (const { cmd, done } of pendingReplies.values()) done(lastKnown(cmd));
    pendingReplies.clear();
    for (const ask of waiting.splice(0)) ask();
    if (wasShown) el.dispatchEvent(new CustomEvent('bird:gone', { bubbles: true, detail: { mode } }));
  };

  const handleUpdate = (kind, data) => {
    if (destroyed) return;
    if (kind === 'hover') {
      if (canvas) canvas.style.cursor = data.overBird ? 'pointer' : '';
      return;
    }
    if (kind === 'air') {
      el.dispatchEvent(new CustomEvent('bird:air', { bubbles: true, detail: data }));
      return;
    }
    if (data) lastSnapshot = { ...lastSnapshot, ...data, mode };
    if (kind === 'firstFrame') showCanvas();
    if (kind === 'dye') {
      el.dispatchEvent(new CustomEvent('bird:dye', { bubbles: true, detail: { palette: data.palette } }));
    }
  };

  const send = (cmd) => {
    if (destroyed) return;
    if (worker) worker.postMessage(cmd);
    else if (runner) runner.applyCommand(cmd);
    else queue.push(cmd);
  };

  const lastKnown = (cmd) => (cmd.type === 'readPixels' ? { width: 0, height: 0, pixels: new Uint8Array(0) } : { ...lastSnapshot, mode });

  const request = (cmd) => {
    if (worker) {
      const id = nextReplyId++;
      return new Promise((done) => {
        pendingReplies.set(id, { cmd, done });
        worker.postMessage({ ...cmd, id });
      });
    }
    if (runner) {
      if (cmd.type === 'readPixels') return Promise.resolve(runner.readPixels());
      if (cmd.type !== 'state') runner.applyCommand(cmd);
      const snap = { ...runner.snapshot(), mode };
      lastSnapshot = snap;
      return Promise.resolve(snap);
    }
    // The bird is still to come, or only its drawing is shown and there is nobody to ask.
    if (mode !== 'idle' && mode !== 'main' && mode !== 'worker') return Promise.resolve(lastKnown(cmd));
    return new Promise((done) => waiting.push(() => done(request(cmd))));
  };

  const measure = () => {
    const rect = el.getBoundingClientRect();
    const width = Math.round(rect.width);
    const height = Math.round(rect.height);
    const dpr = computeDpr(width, height, window.devicePixelRatio || 1, maxDpr, mode === 'worker');
    return { width, height, dpr, stage: stageOf(rect) };
  };
  // `data-bird-stage` names the element around this one that the stage covers. The canvas may be larger, the bird flies there.
  const stageOf = (rect) => {
    const stage = el.dataset.birdStage && el.closest(el.dataset.birdStage);
    if (!stage) return null;
    const box = stage.getBoundingClientRect();
    return { left: box.left - rect.left, top: box.top - rect.top, scale: box.width / 860, thick: parseFloat(getComputedStyle(el).getPropertyValue('--thick')) || 1.3 };
  };

  const pushResize = () => {
    if (!started || destroyed) return;
    const { width, height, dpr, stage } = measure();
    if (width > 0 && height > 0) send({ type: 'resize', width, height, dpr, stage });
  };

  let onDprChange = null;
  const watchDpr = () => {
    if (destroyed || typeof matchMedia !== 'function') return;
    if (dprMedia && onDprChange) dprMedia.removeEventListener?.('change', onDprChange);
    const current = window.devicePixelRatio || 1;
    dprMedia = matchMedia(`(resolution: ${current}dppx)`);
    onDprChange = () => {
      if (destroyed) return;
      pushResize();
      watchDpr();
    };
    dprMedia.addEventListener?.('change', onDprChange, { once: true });
  };

  const relPos = (event) => {
    const rect = canvas.getBoundingClientRect();
    return [event.clientX - rect.left, event.clientY - rect.top];
  };

  const onPointerDown = (event) => {
    if (!canvas) return;
    const [x, y] = relPos(event);
    downAt = { x, y };
    if (event.pointerType !== 'mouse') send({ type: 'pointerMove', x, y });
  };

  const onPointerMove = (event) => {
    if (!canvas) return;
    const [x, y] = relPos(event);
    send({ type: 'pointerMove', x, y });
  };

  const onPointerUp = (event) => {
    if (canvas && event.pointerType !== 'mouse') send({ type: 'pointerLeave' });
  };

  const onPointerLeave = () => send({ type: 'pointerLeave' });

  // The browser sends a click for the mouse, a finger and a pen alike, after the pointer has been lifted. The color changes here only.
  const onClick = (event) => {
    if (!canvas) return;
    const [x, y] = relPos(event);
    const hasMoved = downAt && Math.hypot(x - downAt.x, y - downAt.y) >= TAP_DISTANCE;
    downAt = null;
    if (!hasMoved) send({ type: 'click', x, y });
  };

  const onVisibility = () => {
    tabVisible = document.visibilityState !== 'hidden';
    send({ type: 'active', active: isActive() });
  };

  const start = async () => {
    if (started || destroyed) return;
    if (typeof WebAssembly !== 'object') {
      restoreFallback('no-wasm');
      resolveReady(null);
      return;
    }
    const calm = reducedMotionMatches();
    if (calm && reducedMode === 'still') {
      restoreFallback('still');
      resolveReady(null);
      return;
    }
    started = true;
    const initRect = el.getBoundingClientRect();
    if (typeof window !== 'undefined' && initRect.width > 0 && initRect.height > 0) {
      inView =
        initRect.bottom > 0 &&
        initRect.top < window.innerHeight &&
        initRect.right > 0 &&
        initRect.left < window.innerWidth;
    }

    if (typeof getComputedStyle === 'function' && getComputedStyle(el).position === 'static') {
      el.style.position = 'relative';
    }
    canvas = document.createElement('canvas');
    canvas.setAttribute('aria-hidden', 'true');
    Object.assign(canvas.style, {
      position: 'absolute',
      inset: '0',
      width: '100%',
      height: '100%',
      display: 'block',
      opacity: '0',
      touchAction: el.dataset.birdTouch || 'pan-y',
    });
    el.appendChild(canvas);

    canvas.addEventListener('pointerdown', onPointerDown);
    canvas.addEventListener('pointermove', onPointerMove);
    canvas.addEventListener('pointerup', onPointerUp);
    canvas.addEventListener('pointercancel', onPointerLeave);
    canvas.addEventListener('pointerleave', onPointerLeave);
    canvas.addEventListener('click', onClick);
    document.addEventListener('visibilitychange', onVisibility);

    if (typeof IntersectionObserver === 'function') {
      intersectionObserver = new IntersectionObserver(
        (entries) => {
          inView = entries.some((entry) => entry.isIntersecting);
          send({ type: 'active', active: isActive() });
        },
        { threshold: 0 },
      );
      intersectionObserver.observe(el);
    }

    if (typeof ResizeObserver === 'function') {
      resizeObserver = new ResizeObserver(() => pushResize());
      resizeObserver.observe(el);
    }
    watchDpr();

    const tryMainThread = async () => {
      mode = 'main';
      const { width, height, dpr, stage } = measure();
      try {
        const mod = await loadWasmModule(wasmUrl);
        if (destroyed) return;
        const wasm = await WebAssembly.instantiate(mod, {});
        if (destroyed) return;
        runner = new BirdRunner(canvas, wasm, calm, handleUpdate);
        runner.setActive(isActive());
        runner.resize(width || 860, height || 620, dpr, stage);
        for (const cmd of queue.splice(0)) runner.applyCommand(cmd);
        if (calm && runner.frames === 0) runner.tick(FIRST_DT, true);
      } catch {
        restoreFallback('fallback');
        resolveReady(null);
      }
    };

    if (canUseWorker(canvas, workerOpt)) {
      try {
        mode = 'worker';
        const { width, height, dpr, stage } = measure();
        const offscreen = canvas.transferControlToOffscreen();
        worker = new Worker(import.meta.url, { type: 'module' });
        worker.onmessage = (event) => {
          const msg = event.data;
          if (msg.type === 'error') {
            worker.terminate();
            worker = null;
            restoreFallback('fallback');
            resolveReady(null);
            return;
          }
          if (msg.type === 'reply') {
            const done = pendingReplies.get(msg.id)?.done;
            pendingReplies.delete(msg.id);
            if (msg.data && msg.data.pixels) {
              if (done) done(msg.data);
              return;
            }
            if (msg.data) lastSnapshot = { ...lastSnapshot, ...msg.data, mode };
            if (done) done(lastSnapshot);
            return;
          }
          if (msg.type === 'ready') {
            lastSnapshot = { ...lastSnapshot, ...msg.data, mode };
            return;
          }
          handleUpdate(msg.type, msg.data);
        };
        worker.onerror = () => {
          if (!worker) return;
          worker.terminate();
          worker = null;
          restoreFallback('fallback');
          resolveReady(null);
        };
        worker.postMessage(
          {
            type: 'init',
            canvas: offscreen,
            wasmUrl,
            calm,
            active: isActive(),
            width: width || 860,
            height: height || 620,
            dpr,
            stage,
            queue: queue.splice(0),
          },
          [offscreen],
        );
        return;
      } catch {
        worker = null;
        // Recreate canvas if control was not cleanly usable.
        if (canvas) {
          canvas.remove();
          canvas = document.createElement('canvas');
          canvas.setAttribute('aria-hidden', 'true');
          Object.assign(canvas.style, {
            position: 'absolute',
            inset: '0',
            width: '100%',
            height: '100%',
            display: 'block',
            opacity: '0',
            touchAction: el.dataset.birdTouch || 'pan-y',
          });
          el.appendChild(canvas);
          canvas.addEventListener('pointerdown', onPointerDown);
          canvas.addEventListener('pointermove', onPointerMove);
          canvas.addEventListener('pointerup', onPointerUp);
          canvas.addEventListener('pointercancel', onPointerLeave);
          canvas.addEventListener('pointerleave', onPointerLeave);
          canvas.addEventListener('click', onClick);
        }
      }
    }
    await tryMainThread();
  };

  // Wire optional eager target selector (e.g. a download card button).
  const eagerSelector = options.eagerTarget || el.dataset.birdEager;
  const eagerEl = eagerSelector ? document.querySelector(eagerSelector) : null;
  const onEagerOn = () => handle.setEager(true);
  const onEagerOff = () => handle.setEager(false);
  if (eagerEl) {
    eagerEl.addEventListener('pointerenter', onEagerOn);
    eagerEl.addEventListener('pointerleave', onEagerOff);
  }

  // Somebody switches reduced motion while the page is open. A bird that is there already only holds still from then on.
  const reducedQuery = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : null;
  const onReducedChange = () => {
    const calm = reducedMotionMatches();
    if (started) send({ type: 'setCalm', calm });
    else if (!calm && mode === 'still') start();
  };
  reducedQuery?.addEventListener?.('change', onReducedChange);

  const handle = {
    element: el,
    ready,
    startLaying: ({ dyed = true, slack = 0 } = {}) => send({ type: 'startLaying', dyed, slack }),
    setShare: (share, { slack = 0, dyed = 0 } = {}) => send({ type: 'setShare', share, slack, dyed }),
    fly: () => send({ type: 'fly' }),
    land: () => send({ type: 'land' }),
    nextDye: () => send({ type: 'nextDye' }),
    setPalette: (index) => send({ type: 'setPalette', index }),
    setPreset: (name, { instant = false } = {}) => send({ type: 'preset', name, instant }),
    setLook: (look, { instant = false } = {}) => send({ type: 'look', look, instant }),
    setLostPins: (count) => send({ type: 'setLostPins', count }),
    setUnplugged: (unplugged, slack = 0.45) => send({ type: 'setUnplugged', unplugged, slack }),
    setKnot: (knot) => send({ type: 'setKnot', knot }),
    setEager: (eager) => send({ type: 'setEager', eager }),
    playChord: (strength = 3, seconds = 0.8, fromTail = false) =>
      send({ type: 'playChord', strength, seconds, fromTail }),
    pluck: (x1, y1, x2, y2) => send({ type: 'pluck', x1, y1, x2, y2 }),
    setCalm: (calm) => send({ type: 'setCalm', calm }),
    step: (dt = FIRST_DT) => request({ type: 'step', dt }),
    settle: (maxFrames = 2400) => request({ type: 'settle', maxFrames }),
    readPixels: () => request({ type: 'readPixels' }),
    getState: () => request({ type: 'state' }),
    destroy: () => {
      if (destroyed) return;
      destroyed = true;
      mounted.delete(el);
      delete el.bird;
      document.removeEventListener('visibilitychange', onVisibility);
      reducedQuery?.removeEventListener?.('change', onReducedChange);
      if (dprMedia && onDprChange) dprMedia.removeEventListener?.('change', onDprChange);
      if (eagerEl) {
        eagerEl.removeEventListener('pointerenter', onEagerOn);
        eagerEl.removeEventListener('pointerleave', onEagerOff);
      }
      resizeObserver?.disconnect();
      intersectionObserver?.disconnect();
      if (worker) {
        worker.postMessage({ type: 'destroy' });
        worker.terminate();
        worker = null;
      }
      if (runner) {
        runner.destroy();
        runner = null;
      }
      restoreFallback('destroyed');
    },
  };

  mounted.set(el, handle);
  el.bird = handle;

  const scheduleStart = () => {
    if (destroyed) return;
    if (typeof requestIdleCallback === 'function') requestIdleCallback(() => start(), { timeout: 300 });
    else setTimeout(() => start(), 0);
  };

  if (!deferLoad || document.readyState === 'complete') {
    if (deferLoad) scheduleStart();
    else start();
  } else {
    window.addEventListener('load', scheduleStart, { once: true });
  }

  return handle;
}

export function mountAll(root = document, options = {}) {
  if (IS_WORKER || !root) return [];
  return [...root.querySelectorAll('[data-bird]')].map((el) => mountBird(el, options));
}

export function getBird(el) {
  return mounted.get(el) ?? null;
}

if (!IS_WORKER && typeof window !== 'undefined' && typeof document !== 'undefined') {
  window.PhencordBird = { mountBird, mountAll, getBird, PRESETS };
  const autoMount = () => queueMicrotask(() => mountAll());
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', autoMount, { once: true });
  } else {
    autoMount();
  }
}
