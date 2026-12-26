// Falling and lying holiday snow for phencord.com.
// Falling flakes match crates/phencord-backdrop/src/snow.rs.
// Lying snow growth, sweeping, slopes and grains match crates/phencord-host/src/lying_snow/pile.rs.
// What growing snow looks like matches Snow::look in crates/phencord-backdrop/src/snow_stages.rs.
(function (root) {
  'use strict';

  const f32 = Math.fround;
  const TAU = Math.PI * 2;
  const clamp = (v, lo, hi) => (v < lo ? lo : v > hi ? hi : v);

  // Falling snow constants (crates/phencord-backdrop/src/snow.rs), what a pair in an outline means is written there.
  const SHARD = [[0.074, 2.122], [-1.062, 0], [-0.817, -1.046], [0.443, -1.654], [1.145, -0.462], [1.018, 0.371]];
  const CHIP = [[0.567, 1.559], [-0.708, 1.331], [-1.034, 0.072], [-0.266, -1.895], [0.98, -0.766], [0.985, 0.138]];
  const CRUMB = [[-0.149, 1.414], [-0.967, 0.559], [-0.952, -0.424], [-0.056, -1.617], [0.67, -1.161], [0.957, 0.033], [0.836, 0.865]];
  const KINDS = Object.freeze([
    { half: 1.7, speed: 17, sides: SHARD }, { half: 2.0, speed: 22, sides: CHIP }, { half: 2.3, speed: 26, sides: CRUMB },
    { half: 2.6, speed: 31, sides: SHARD }, { half: 2.9, speed: 35, sides: CHIP }, { half: 3.2, speed: 40, sides: CRUMB },
  ]);
  const CROWD = 20;
  const MOST_OF_A_KIND = 130;
  const STEP = 64;
  const WIND = 0.12;
  const ARM = [0.2, 0.34];
  const TURN = [8, 14];
  const GOLDEN = 0.618033988749895;
  const COLOR = Object.freeze([240, 246, 255]);
  const PICTURE_SCALE = 2;
  const MOBILE_DENSITY = 0.55;
  // A faster screen gets every second or third picture, the snow looks the same.
  const SHORTEST_FRAME = 9.5;

  // Lying snow constants (crates/phencord-host/src/lying_snow/pile.rs).
  const TIME_TO_GROW = f32(14.0);
  const PLACES = 2.0;
  const SLIDE = f32(3.0);
  const ALIKE = f32(1.0 / 112.0);
  const BRUSH = f32(18.0);
  const BARE = f32(0.3);
  const REACH = f32(3.0);
  const MOST_GRAINS = 90;
  const SNOW_OF_A_GRAIN = f32(5.0);
  const GRAVITY = f32(300.0);
  const PUSH = f32(0.16);
  const FASTEST_PUSH = f32(90.0);
  const EMPTY_F32 = new Float32Array(0);

  // How growing snow is drawn (crates/phencord-backdrop/src/snow_stages.rs).
  const TEXELS = 2;
  const WIDE = 160;
  const UNEVEN = 0.3;
  const DRIPS = 0.2;
  const THIN = 3;
  const SOFT = 2;
  const OVERLAP = 0.4;
  const ROUND = 2.1;
  const LOOKS = 4;
  // What a shadow is made of.
  const DARK = [3 / 255, 14 / 255, 24 / 255];
  // It is drawn again after its fastest place has won or lost so much depth, about a fifth of a pixel.
  const GROWN_UNSEEN = 1 / 200;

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
    let there = 0;
    for (const [right, down] of kind.sides) there += Math.max(x * right + y * down, 0) ** 7;
    there **= 1 / 7;
    return there < 1e-3 ? 1 : clamp(Math.hypot(x, y) * (1 / there - 1) / pixel + 0.5, 0, 1);
  }

  function snowfall(width, height, density = 1) {
    const list = [];
    if (!(width > 0 && height > 0 && density > 0)) return list;
    const wide = Math.ceil(width / STEP) * STEP, high = Math.ceil(height / STEP) * STEP;
    KINDS.forEach(({ half, speed }, kind) => {
      const out = speed * ARM[1] + half, way = high + 2 * out, left = -out - WIND * (high + out), span = wide + out + WIND * out - left;
      const part = Math.max(1e6 / (CROWD * density * way), span / MOST_OF_A_KIND), ofKind = BigInt(kind) << 32n;
      for (let number = 0; number < Math.ceil(span / part); number++) {
        const name = ofKind | BigInt(number), arm = speed * between(ARM, dice(name, 2n)), angle = TAU * dice(name, 3n);
        list.push({
          kind, x: left + (number + dice(name, 4n)) * part, arm: [arm * Math.cos(angle), arm * Math.sin(angle)], out, way, time: way / speed,
          start: (dice(ofKind, 0n) + 0.03 * dice(name, 1n) + number * GOLDEN) % 1,
          turnTime: between(TURN, dice(name, 5n)), turn: dice(name, 6n), side: number % 2 === 0 ? 1 : -1,
        });
      }
    });
    return list;
  }

  function flakeAt(fall, time) {
    const angle = fall.side * TAU * ((fall.turn + time / fall.turnTime) % 1), sin = Math.sin(angle), cos = Math.cos(angle), [right, down] = fall.arm;
    const y = ((fall.start + time / fall.time) % 1) * fall.way - fall.out - (right * sin + down * cos);
    return { kind: fall.kind, x: fall.x - (right * cos - down * sin) + WIND * y, y, turned: [sin, cos] };
  }

  const smooth = (way) => f32(f32(way * way) * f32(3 - f32(2 * way)));
  const growth = (depth) => f32(Math.sqrt(Math.max(f32(1 - depth), 0)));
  // What a depth has become after another part of the time a bare place needs.
  function grown(depth, part) {
    const missing = Math.max(f32(growth(depth) - part), 0);
    return f32(1 - f32(missing * missing));
  }

  // Lying snow model: line-for-line port of crates/phencord-host/src/lying_snow/pile.rs.
  class Pile {
    constructor(seed) {
      this.depth = 0;
      this.places = EMPTY_F32;
      this.grains = [];
      this.dice = ((seed >>> 0) | 1) >>> 0;
    }

    static full(seed) {
      const pile = new Pile(seed);
      pile.depth = 1;
      return pile;
    }

    isFull() { return this.places.length === 0 && this.depth >= 1; }

    grow(time) {
      const t = f32(time);
      if (!(t > 0)) return;
      const part = f32(t / TIME_TO_GROW), places = this.places;
      this.depth = grown(this.depth, part);
      if (places.length === 0) return;
      for (let i = 0; i < places.length; i++) places[i] = grown(places[i], part);
      this._slide(t);
      if (places.every((depth) => depth === this.depth)) this.places = EMPTY_F32;
    }

    // Steep snow slides down a little to both sides.
    _slide(time) {
      const places = this.places, last = places.length - 1, way = f32(f32(f32(SLIDE * PLACES) * PLACES) * time);
      const rounds = clamp(Math.ceil(f32(way / 0.25)), 1, 40), part = Math.min(f32(way / rounds), 0.25);
      for (let round = 0; round < rounds; round++) {
        let before = places[0];
        for (let i = 0; i <= last; i++) {
          const here = places[i], next = i < last ? places[i + 1] : here;
          places[i] = f32(here + f32(part * f32(f32(before - here) + f32(next - here))));
          before = here;
        }
      }
    }

    // How much depth the fastest place wins or loses in a second.
    pace() {
      const places = this.places, last = places.length - 1, fast = f32(2 / TIME_TO_GROW);
      if (last < 0) return f32(fast * growth(this.depth));
      let fastest = 0, before = places[0];
      for (let i = 0; i <= last; i++) {
        const here = places[i], next = i < last ? places[i + 1] : here;
        const slides = f32(f32(f32(SLIDE * PLACES) * PLACES) * f32(f32(before - here) + f32(next - here)));
        fastest = Math.max(fastest, Math.abs(f32(f32(fast * growth(here)) + slides)));
        before = here;
      }
      return fastest;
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

    sweep(segment, time, size) {
      const [[fx, fy], [tx, ty]] = segment.map((at) => at.map(f32));
      const w = f32(size[0]), h = f32(size[1]);
      if (!(w >= 1 && h > 0) || ![w, h, fx, fy, tx, ty].every(Number.isFinite)) return false;
      const wx = f32(tx - fx), wy = f32(ty - fy), denom = Math.max(f32(time), f32(1 / 240));
      const sx = clamp(f32(f32(wx / denom) * PUSH), -FASTEST_PUSH, FASTEST_PUSH);
      const sy = clamp(f32(f32(wy / denom) * PUSH), -FASTEST_PUSH, FASTEST_PUSH);
      const steps = clamp(Math.ceil(f32(f32(Math.hypot(wx, wy)) / 3)), 1, 2000);
      let isSwept = false;
      for (let step = 1; step <= steps; step++) {
        const part = f32(step / steps), ax = f32(fx + f32(wx * part)), ay = f32(fy + f32(wy * part));
        const nearMax = Math.max(
          this.depthAt(f32(ax + f32(f32(-0.8) * BRUSH)), w),
          this.depthAt(ax, w),
          this.depthAt(f32(ax + f32(f32(0.8) * BRUSH)), w),
        );
        const top = f32(f32(-h) * nearMax);
        if (top < 0 && ay >= f32(top - REACH) && ay <= REACH && this._brush(ax, sx, sy, w, h)) isSwept = true;
      }
      return isSwept;
    }

    dropAll(push, size) {
      const w = f32(size[0]), h = f32(size[1]);
      if (!(w >= 1 && h > 0) || !Number.isFinite(w) || !Number.isFinite(h)) return false;
      this._fit(w);
      const isTaken = this._take(Number.isFinite(push) ? clamp(f32(push), -FASTEST_PUSH, FASTEST_PUSH) : 0, 0, w, h, () => 0);
      // It comes back everywhere at once.
      this.depth = 0;
      this.places = EMPTY_F32;
      return isTaken;
    }

    depthAt(x, width) {
      if (!(x >= 0 && x < width)) return 0;
      const place = Math.trunc(f32(f32(x / width) * f32(this.places.length)));
      return place < this.places.length ? this.places[place] : this.depth;
    }

    _brush(middle, sx, sy, width, height) {
      this._fit(width);
      const span = f32(1 - BARE);
      return this._take(sx, sy, width, height, (x) => smooth(clamp(f32(f32(f32(Math.abs(f32(x - middle)) / BRUSH) - BARE) / span), 0, 1)));
    }

    _take(sx, sy, width, height, keep) {
      const places = this.places, one = f32(width / f32(places.length));
      let loose = 0, isTaken = false;
      for (let place = 0; place < places.length; place++) {
        const x = f32(f32(place + 0.5) * one), depth = places[place];
        const left = Math.min(depth, keep(x));
        // Nothing at all stays right under the mouse, the rests would come back as dots.
        if (depth <= 0 || (left > 0 && f32(depth - left) < ALIKE)) continue;
        places[place] = left;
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
      const count = clamp(Math.round(f32(width * PLACES)), 1, 8192), old = this.places;
      if (old.length === 0) this.places = new Float32Array(count).fill(this.depth);
      else if (old.length !== count) {
        const scale = f32(f32(old.length) / f32(count)), last = old.length - 1;
        this.places = Float32Array.from({ length: count }, (_, i) => old[Math.min(Math.trunc(f32(f32(i + 0.5) * scale)), last)]);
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

  // From -1 to 1, with a hill about every length of 1. Always the same, and another one for every kind.
  function noise(x, kind) {
    const first = Math.floor(x), part = x - first;
    const height = (number) => {
      let d = Math.imul((number + Math.imul(kind, 7919)) ^ 0x9E3779B9, 0x85EBCA6B);
      d = Math.imul(d ^ (d >>> 13), 0xC2B2AE35);
      return ((d ^ (d >>> 16)) >>> 8) / 16777216;
    };
    const here = height(first);
    return (here + (height(first + 1) - here) * part * part * (3 - 2 * part)) * 2 - 1;
  }

  // How far a round corner is below the upper side of its panel, so far from the end of the snow, which lies on the corner too.
  function corner(way, deep) {
    const wide = ROUND * deep;
    if (way >= wide) return 0;
    const radius = (deep * deep + wide * wide) / (2 * deep);
    return radius - Math.sqrt(radius * radius - (wide - way) * (wide - way));
  }

  // The snow on a picture, and how it looks while there is less of it: port of Snow::look. The picture is shown `tall` points high,
  // the upper side of what the snow lies on is `edge` points below its own.
  class Look {
    static of({ data, width, height }, tall, edge) {
      const look = new Look(data, width, height, tall);
      if (!look._findLines(edge)) return null;
      look._takeShadow();
      return look;
    }

    // One column for a point is enough for wide snow, it has long hills.
    constructor(data, width, height, tall) {
      const ofAPoint = height / tall, across = width / ofAPoint > WIDE ? 1 : TEXELS;
      const share = Math.max(Math.round(ofAPoint / across), 1), columns = Math.ceil(width / share);
      const colors = new Float32Array(columns * height * 4);
      for (let i = 0; i < width * height; i++) {
        const alpha = data[i * 4 + 3];
        if (alpha === 0) continue;
        const x = i % width, first = x - (x % share), at = ((x / share | 0) * height + (i / width | 0)) * 4;
        const part = alpha / 255 / Math.min(width - first, share);
        for (let k = 0; k < 3; k++) colors[at + k] += data[i * 4 + k] / 255 * part;
        colors[at + 3] += part;
      }
      Object.assign(this, { colors, columns, height, tall, ofAPoint, across, rows: Math.ceil(tall * TEXELS) });
    }

    // Where the snow of every column begins and ends, and the upper side of what it lies on. Drips hang below that.
    _findLines(edge) {
      const { colors, columns, height, ofAPoint, across } = this, ends = [];
      const snow = (x, y) => {
        if (y < 0 || y >= height) return 0;
        const at = (x * height + y) * 4, alpha = colors[at + 3];
        return colors[at] + colors[at + 1] + colors[at + 2] > 1.4 * alpha ? alpha : 0;
      };
      for (let x = 0; x < columns; x++) {
        let first = 0, last = height - 1;
        while (first < height && snow(x, first) <= 0.5) first++;
        while (last > first && snow(x, last) <= 0.5) last--;
        // To a part of a pixel, from how much of the outer ones is covered.
        const crest = first - snow(x, first - 1) + 1 - snow(x, first), foot = last + snow(x, last) + snow(x, last + 1);
        ends.push(first < height && foot > crest ? [crest / ofAPoint, foot / ofAPoint] : null);
      }
      const from = ends.findIndex(Boolean), to = ends.findLastIndex(Boolean);
      if (from < 0) return false;
      const deep = [from, to].map((x) => Math.max(ends[x][1] - edge, 0)), hill = clamp(columns / across / 7, 9, 64);
      const lines = new Float32Array(columns * 6);
      let near = null;
      this.deep = 0;
      for (let i = from; i < columns + from; i++) {
        // The shadow reaches a bit beyond the snow, it goes with the end of it.
        const x = i < columns ? i : i - columns, at = clamp(x, from, to), p = x / across;
        near = (i < columns ? ends[at] : ends[from]) || near;
        const ground = edge + OVERLAP + Math.max(corner((at - from) / across, deep[0]), corner((to - at) / across, deep[1]));
        const [crest, foot] = near, line = clamp(ground, crest, foot);
        const uneven = clamp(0.78 * noise(p / hill, 0) + 0.4 * noise(p / (hill * 0.37), 1), -1, 1) * UNEVEN;
        lines.set([crest, foot, line, uneven], x * 6);
        this.deep = Math.max(this.deep, foot - line);
      }
      this.lines = lines;
      return true;
    }

    // Leaves nothing but the snow in its columns. The shadow is drawn on its own, it goes down with the drips.
    _takeShadow() {
      const { colors, columns, height, ofAPoint, across, lines } = this, dark = (DARK[0] + DARK[1] + DARK[2]) / 3;
      // How bright the snow is where it is darkest, that is where drips end. Not the very darkest, that one may be half in the shadow.
      const bins = new Uint32Array(2049);
      let count = 0, bright = 1;
      for (let at = 0; at < colors.length; at += 4) {
        const light = (colors[at] + colors[at + 1] + colors[at + 2]) / 3 / colors[at + 3];
        if (colors[at + 3] > 0.98 && light > 0.5) { bins[clamp(Math.floor((light - 0.5) * 4096), 0, 2048)]++; count++; }
      }
      if (count) {
        let bin = 0;
        for (let left = Math.floor(count / 50); left >= bins[bin]; bin++) left -= bins[bin];
        bright = 0.5 + (bin + 0.5) / 4096;
      }
      const shades = new Float32Array(columns * height), darkest = new Float32Array(columns);
      for (let x = 0; x < columns; x++) {
        let above = height, below = 0;
        for (let y = 0; y < height; y++) {
          const at = (x * height + y) * 4, alpha = colors[at + 3];
          let snow = ((colors[at] + colors[at + 1] + colors[at + 2]) / 3 - alpha * dark) / (bright - dark);
          // What is between bright and dark is the soft border of the snow over its shadow.
          if (snow < 0.97 * alpha) {
            snow = clamp(snow, 0, alpha);
            for (let k = 0; k < 3; k++) colors[at + k] = clamp(colors[at + k] - (alpha - snow) * DARK[k], 0, snow);
            colors[at + 3] = snow;
            if (snow < 0.98) shades[x * height + y] = Math.min((alpha - snow) / (1 - snow), 1);
          }
          if (colors[at + 3] > 0) { above = Math.min(above, y); below = y + 1; }
          if (colors[at + 3] <= 0.02) darkest[x] = Math.max(darkest[x], shades[x * height + y]);
        }
        // How far its soft borders reach. A column with hardly any snow has the ends of another one, only without any it is left out.
        const soft = [lines[x * 6] - above / ofAPoint, below / ofAPoint - lines[x * 6 + 1]];
        lines.set(below > 0 ? soft.map((way) => Math.max(way, 0)) : soft, x * 6 + 4);
      }
      const mean = (values, near) => values.map((_, x) => {
        const from = Math.max(x - near, 0), to = Math.min(x + near + 1, columns);
        let sum = 0;
        for (let i = from; i < to; i++) sum += values[i];
        return sum / (to - from);
      });
      // Nobody has seen it under the snow. There it is as dark as next to it.
      const next = mean(darkest, 4);
      for (let i = 0; i < shades.length; i++) if (colors[i * 4 + 3] > 0.02) shades[i] = next[i / height | 0];
      // How far down the shadow goes, as if there was a ball at the end of each drip, and without the little steps the drips have.
      const near = SOFT * across, drips = mean(darkest.map((_, x) => {
        let most = 0;
        for (let i = Math.max(x - near, 0); i < Math.min(x + near + 1, columns); i++) {
          const way = (i - x) / across;
          most = Math.max(most, lines[i * 6 + 1] - lines[i * 6 + 2] + Math.sqrt(SOFT * SOFT - way * way) - SOFT);
        }
        return most;
      }), near);
      // What the snow has left in single columns would be thin upright lines. So a column is as dark as it is around it, as far from the drips.
      const smooth = new Float32Array(shades.length);
      for (let x = 0; x < columns; x++) {
        const from = Math.max(x - 2, 0), to = Math.min(x + 3, columns);
        for (let i = from; i < to; i++) {
          const shift = (drips[i] - drips[x]) * ofAPoint, whole = Math.floor(shift), part = shift - whole;
          for (let y = 0; y < height; y++) {
            const upper = y + whole;
            if (upper >= height) break;
            const here = shades[i * height + Math.max(upper, 0)], after = upper < 0 ? here : upper + 1 < height ? shades[i * height + upper + 1] : 0;
            smooth[x * height + y] += (here + (after - here) * part) / (to - from);
          }
        }
      }
      Object.assign(this, { shades: smooth, drips });
    }

    // Draws it into the pixels of a picture as large as `columns` and `rows`. `depthOf` says how deep the snow is in a column.
    draw(depthOf, data) {
      const { colors, shades, drips, columns, height, ofAPoint, rows, lines, deep } = this;
      for (let x = 0; x < columns; x++) {
        const [crest0, foot0, ground, uneven, above, below] = lines.subarray(x * 6, x * 6 + 6), depth = depthOf(x), looks = depth < 1 ? LOOKS : 1;
        // So much of the longest drip is still behind the edge.
        const behind = deep * (1 - Math.max((depth - DRIPS) / (1 - DRIPS), 0)), drip = foot0 - ground;
        const up = depth + uneven * depth * (1 - depth), crest = ground - (ground - crest0) * up, foot = ground + Math.max(drip - behind, 0);
        const down = drip > 0 ? (foot - ground) / drip : 0, shadow = Math.min((foot - crest) / clamp(foot0 - crest0, 0.01, THIN), 1);
        const isThere = foot - crest >= 0.01, hidden = Math.min(behind, drips[x]), column = x * height;
        const first = Math.floor((crest - above) * TEXELS) - 1, last = Math.ceil((foot + below) * TEXELS) + 1;
        for (let row = 0; row < rows; row++) {
          const o = (row * columns + x) * 4, middle = (row + 0.5) / TEXELS;
          let r = 0, g = 0, b = 0, a = 0;
          for (let look = isThere && row >= first && row <= last ? 0 : looks; look < looks; look++) {
            const y = (row + (look + 0.5) / looks) / TEXELS;
            // Outside of the snow its soft borders keep their size, only the snow itself is thinner.
            const from = y < crest ? crest0 - (crest - y) : y < ground ? ground - (ground - y) / up : y < foot ? ground + (y - ground) / down : foot0 + (y - foot);
            const at = from * ofAPoint - 0.5, upper = Math.floor(at), part = at - upper, opacity = (y < foot ? 1 : shadow) / looks;
            for (let k = 0; k < 2; k++) {
              const place = upper + k, much = (k ? part : 1 - part) * opacity;
              if (place < 0 || place >= height) continue;
              const i = (column + place) * 4;
              r += colors[i] * much; g += colors[i + 1] * much; b += colors[i + 2] * much; a += colors[i + 3] * much;
            }
          }
          // The upper border of the snow is soft, but nothing is dark there.
          if (shadow > 0 && a < 1 && middle >= crest + 0.5) {
            const at = Math.max((middle + hidden) * ofAPoint - 0.5, 0), upper = Math.floor(at), part = at - upper;
            const here = upper < height ? shades[column + upper] : 0, after = upper + 1 < height ? shades[column + upper + 1] : 0;
            const dark = (here + (after - here) * part) * shadow * (1 - a);
            r += DARK[0] * dark; g += DARK[1] * dark; b += DARK[2] * dark; a += dark;
          }
          if (a > 0) { data[o] = r / a * 255; data[o + 1] = g / a * 255; data[o + 2] = b / a * 255; }
          data[o + 3] = a * 255;
        }
      }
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
      // One clear pixel is around a flake, so that it stays soft however it is turned.
      const half = kind.half * PICTURE_SCALE, side = Math.ceil(half * 2) + 2, canvas = doc.createElement('canvas');
      canvas.width = canvas.height = side;
      const ctx = canvas.getContext('2d');
      if (!ctx) return canvas;
      const image = ctx.createImageData(side, side);
      for (let y = 0, at = 0; y < side; y++) {
        for (let x = 0; x < side; x++, at += 4) {
          image.data.set(COLOR, at);
          image.data[at + 3] = Math.round(cover(kind, (x + 0.5 - side / 2) / half, (y + 0.5 - side / 2) / half, 1 / half) * 255);
        }
      }
      ctx.putImageData(image, 0, 0);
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
    let viewW = 0, viewH = 0, dpr = 1, rafId = 0, lastFrameMs = 0, snowTime = 0, snowClock = 0, lastSyncAt = 0;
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
      // Paper keeps its children apart and its text narrow, the snow lies on all of its edge.
      box.style.cssText = `position:absolute;margin:0;max-width:none;pointer-events:none;z-index:${cfg.z || '5'};`;
      item.box = box; item.external = clipped;
      const img = item.img = doc.createElement('img');
      img.alt = ''; img.decoding = 'async'; img.draggable = false;
      img.style.cssText = 'position:absolute;display:none;left:0;width:100%;max-width:none;pointer-events:none;user-select:none;';
      img.addEventListener('load', () => {
        item.naturalHeight = img.naturalHeight || 0;
        item.isLoaded = true;
        if (!running) return;
        measureItem(item); positionCap(item);
        // The next frame draws it, if somebody sees it.
        item.isStale = true;
        if (reducedMotion) renderPile(item);
      }, { once: true });
      img.src = cfg.src;
      box.appendChild(img);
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

    // The snow on the picture, for drawing less of it. `null` when there is none, or when this browser lets nobody read pictures.
    function lookOf({ img, height, edge }) {
      const canvas = doc.createElement('canvas'), { naturalWidth: w, naturalHeight: h } = img;
      try {
        [canvas.width, canvas.height] = [w, h];
        const pen = canvas.getContext('2d', { willReadFrequently: true });
        if (pen.getImageData(0, 0, 1, 1).data.some(Boolean)) return null;
        pen.drawImage(img, 0, 0);
        return Look.of(pen.getImageData(0, 0, w, h), height, edge);
      } catch { return null; }
    }

    function renderPile(item) {
      const { box, img, pile } = item;
      if (!box || !item.isLoaded) return;
      const isSeen = item.width >= 1 && item.height > 0, isFull = pile.isFull();
      if (isSeen && !isFull && item.look === undefined) item.look = lookOf(item);
      const look = isSeen && !isFull ? item.look : null;
      item.isStale = false;
      item.wait = GROWN_UNSEEN / pile.pace();
      if (!look) {
        item.canvas?.remove(); item.canvas = item.pen = item.pixels = null;
        const depth = isFull ? 1 : pile.depth;
        Object.assign(img.style, { display: isSeen ? 'block' : 'none', top: `${item.edge * (1 - depth)}px`, height: `${item.height * depth}px` });
        return;
      }
      if (!item.canvas) {
        const canvas = item.canvas = doc.createElement('canvas');
        [canvas.width, canvas.height] = [look.columns, look.rows];
        canvas.style.cssText = `position:absolute;display:block;left:0;top:0;width:100%;height:${look.rows / TEXELS}px;max-width:none;pointer-events:none;`;
        item.pen = canvas.getContext('2d');
        item.pixels = item.pen.createImageData(look.columns, look.rows);
        box.insertBefore(canvas, img);
      }
      const wide = item.width / look.columns;
      look.draw((x) => pile.depthAt((x + 0.5) * wide, item.width), item.pixels.data);
      item.pen.putImageData(item.pixels, 0, 0);
      img.style.display = 'none';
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
          height: cfg.height, edge: cfg.edge, naturalHeight: 0, width: 0, rect: null, box: null, img: null, canvas: null, pen: null, pixels: null,
          look: undefined, isLoaded: false, isStale: false, wait: 0,
          external: false, prevPosition: undefined, grainPool: [], grownAt: snowClock, visible: !io,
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
        if (!r || item.width < 1 || item.edge <= 0 || !item.isLoaded) continue;
        const ox = r.left + item.cfg.left, oy = r.top + item.cfg.top;
        const lfx = fx - ox, lfy = fy - oy, ltx = tx - ox, lty = ty - oy, w = item.width, h = item.edge;
        const isSmall = item.cfg.dropAll || w < 64, reach = isSmall ? REACH : BRUSH;
        if (!segmentHitsRect(lfx, lfy, ltx, lty, -reach, -h - REACH, w + reach, isSmall ? w : REACH)) continue;
        if (item.look === undefined) item.look = lookOf(item);
        // Holes cannot be shown, so nobody makes any.
        if (!item.look) continue;
        // What fell while nobody saw it lies there before the mouse comes.
        const missed = snowClock - item.grownAt;
        if (missed > 0) {
          item.isStale ||= !item.pile.isFull();
          item.pile.grow(missed);
          item.grownAt = snowClock;
        }
        const swept = isSmall
          ? item.pile.dropAll(((tx - fx) / Math.max(dt, 1 / 240)) * PUSH, [w, h])
          : item.pile.sweep([[lfx, lfy], [ltx, lty]], dt, [w, h]);
        if (!swept) continue;
        if (reducedMotion) { item.pile.grains.length = 0; renderPile(item); continue; }
        item.isStale = true;
        if (item.pile.grains.length > 0) { renderItemGrains(item); grainPiles.add(item); }
        ensureLoop();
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
      const scale = dpr / PICTURE_SCALE;
      for (const fall of flakes) {
        const { x, y, turned: [sin, cos] } = flakeAt(fall, snowTime), sprite = sprites[fall.kind], half = sprite.width / 2;
        if (x < -half || y < -half || x > viewW + half || y > viewH + half) continue;
        fallCtx.setTransform(cos * scale, sin * scale, -sin * scale, cos * scale, x * dpr, y * dpr);
        fallCtx.drawImage(sprite, -half, -half);
      }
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
        let hasRead = false;
        for (const item of visiblePiles) {
          const delta = snowClock - item.grownAt;
          item.grownAt = snowClock;
          if (!item.isLoaded || (item.pile.isFull() && !item.isStale)) continue;
          item.pile.grow(delta);
          item.wait -= delta;
          if (!item.isStale && item.wait > 0 && !item.pile.isFull()) continue;
          // One picture in a frame is enough to read.
          if (item.look === undefined && hasRead) { item.isStale = true; continue; }
          hasRead ||= item.look === undefined;
          renderPile(item);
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
      if (lastFrameMs && nowMs - lastFrameMs < SHORTEST_FRAME) { rafId = win.requestAnimationFrame(tick); return; }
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
            // What fell meanwhile comes with the next frame.
            if (entry.isIntersecting) { visiblePiles.add(item); rectsDirty = true; } else visiblePiles.delete(item);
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
    TIME_TO_GROW, BRUSH, BARE, REACH, MOST_GRAINS, SNOW_OF_A_GRAIN, GRAVITY, PUSH, FASTEST_PUSH, STORAGE_KEY,
    cover, dice, snowfall, flakeAt, Pile, Look,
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
