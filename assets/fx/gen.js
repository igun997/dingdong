#!/usr/bin/env node
// Generates the dingdong rocket pet and effect sprites with Codixel's pixel core.
//
//   node assets/fx/gen.js            # writes crates/island/assets/*.png + sprites.json, previews in assets/fx/preview/
//
// Everything is drawn in code from shapes (no reference images): a Falcon 9 style rocket, its
// construction (crane, welding), idle, launch, flight and landing; plus the "on fire" screen
// effects (explosions, a wall of fire). Art is 72x72 px per rocket cell and is exported at 3x.
"use strict";

const fs = require("fs");
const path = require("path");
const P = require("./vendor/codixel/pixel.js");

const OUT = path.join(__dirname, "..", "..", "crates", "island", "assets");
const PREV = path.join(__dirname, "preview");
fs.mkdirSync(OUT, { recursive: true });
fs.mkdirSync(PREV, { recursive: true });

const CELL = 72; // art pixels per rocket cell
const S = 3; // export scale (3x: a ~115 px tall rocket)
const HEADINGS = 16;

const c = (r, g, b) => P.rgb(r, g, b);
const K = {
  outline: c(24, 30, 46),
  w0: c(250, 251, 254), w1: c(226, 233, 245), w2: c(192, 205, 228), w3: c(148, 163, 198),
  black: c(30, 34, 44), dgray: c(62, 70, 88), mgray: c(110, 121, 142), lgray: c(172, 181, 198),
  soot: c(120, 128, 148),
  rust: c(168, 92, 60),
  slab: c(86, 94, 112), slab2: c(122, 132, 152), stripe: c(236, 190, 60),
  green: c(90, 230, 130), red: c(255, 80, 80),
  spark: c(255, 236, 160), sparkw: c(255, 252, 230),
  tower: c(96, 108, 132), tower2: c(150, 162, 186),
};
const BODY = [K.w0, K.w0, K.w1, K.w2, K.w2, K.w3]; // light from the left
const FLAME = [[96, 24, 10], [190, 62, 14], [248, 130, 36], [255, 196, 84], [255, 240, 190], [255, 252, 236]];
const SMOKE = [c(122, 132, 154), c(168, 178, 198), c(214, 221, 236), c(246, 248, 253)];

// ---- small helpers -----------------------------------------------------------

const rng = (seed) => P.rng(seed);
const ease = P.ease;
const lerp = P.lerp;
const clamp = P.clamp;

function outlineInPlace(b, color) {
  const mask = new Uint8Array(b.w * b.h);
  for (let i = 0; i < mask.length; i++) mask[i] = b.px[i] >>> 24 ? 1 : 0;
  for (let y = 0; y < b.h; y++)
    for (let x = 0; x < b.w; x++) {
      if (mask[y * b.w + x]) continue;
      const n = (xx, yy) => xx >= 0 && yy >= 0 && xx < b.w && yy < b.h && mask[yy * b.w + xx];
      if (n(x - 1, y) || n(x + 1, y) || n(x, y - 1) || n(x, y + 1)) b.px[y * b.w + x] = color;
    }
}

function vflip(b) {
  const o = new P.Buf(b.w, b.h);
  for (let y = 0; y < b.h; y++) o.px.set(b.px.subarray(y * b.w, (y + 1) * b.w), (b.h - 1 - y) * b.w);
  return o;
}

/** Alpha-over `src` onto `dst` at (x, y) (src is opaque or clear per pixel). */
function over(dst, src, x, y) {
  for (let j = 0; j < src.h; j++)
    for (let i = 0; i < src.w; i++) {
      const col = src.px[j * src.w + i];
      if (col >>> 24) dst.pset(x + i, y + j, col);
    }
}

// ---- the rocket (Falcon 9 style: capsule, 2nd stage, interstage, 1st stage with grid fins) -----

const CX = 36; // columns CX-3 .. CX+2
const TOP = 17; // rest pose: top of the capsule
const R = { cap: 0, s2: 8, inter: 17, s1: 19, eng: 35 }; // first row of each part, from the top
const H_ALL = 38;

function drawCap(b, y0) {
  const widths = [2, 4, 4, 6, 6, 6, 6, 6];
  widths.forEach((w, r) => {
    const off = (6 - w) / 2;
    for (let k = 0; k < w; k++) {
      const col = k + off;
      let px = BODY[col];
      if (r <= 1) px = col < 2 ? K.mgray : K.dgray; // dark nose cap
      if (r === 7) px = col < 3 ? K.w2 : K.w3;
      b.pset(CX - 3 + col, y0 + r, px);
    }
  });
}

function drawS2(b, y0) {
  for (let r = 0; r < 9; r++)
    for (let col = 0; col < 6; col++) {
      let px = BODY[col];
      if (r === 0) px = col < 3 ? K.dgray : K.black; // separation band
      b.pset(CX - 3 + col, y0 + r, px);
    }
  // tiny "logo" dashes
  for (const r of [3, 5, 7]) b.pset(CX - 1, y0 + r, K.dgray);
}

function drawInter(b, y0) {
  for (let r = 0; r < 2; r++)
    for (let col = 0; col < 6; col++) b.pset(CX - 3 + col, y0 + r, col < 1 ? K.dgray : K.black);
}

function drawS1(b, y0, fins = true) {
  const rnd = rng(5);
  for (let r = 0; r < 16; r++)
    for (let col = 0; col < 6; col++) {
      let px = BODY[col];
      if (r >= 11) {
        // soot toward the engines
        const k = (r - 10) / 6;
        if (rnd() < k * 0.55) px = col < 3 ? K.lgray : K.soot;
        if (r >= 14 && rnd() < 0.35) px = K.soot;
      }
      b.pset(CX - 3 + col, y0 + r, px);
    }
  for (const r of [4, 6, 8]) b.pset(CX, y0 + r, K.dgray); // logo dashes
  if (fins) {
    for (const r of [0, 1]) {
      b.pset(CX - 4, y0 + r, K.black);
      b.pset(CX - 5, y0 + r, K.dgray);
      b.pset(CX + 3, y0 + r, K.black);
      b.pset(CX + 4, y0 + r, K.dgray);
    }
  }
}

function drawEng(b, y0) {
  for (let col = 0; col < 6; col++) b.pset(CX - 3 + col, y0, K.black);
  const rows = [
    [K.dgray, K.black, K.dgray, K.dgray, K.black, K.dgray],
    [K.mgray, K.dgray, K.mgray, K.mgray, K.dgray, K.mgray],
  ];
  rows.forEach((row, i) => row.forEach((px, col) => b.pset(CX - 3 + col, y0 + 1 + i, px)));
}

/** Landing legs: `k` 0 = folded against the tank, 1 = deployed on the pad. */
function drawLegs(b, y0, k) {
  const hip = y0 + R.s1 + 11; // where the legs hinge on the tank
  const foot = y0 + H_ALL + 1;
  for (const side of [-1, 1]) {
    const x0 = side < 0 ? CX - 4 : CX + 3;
    const x1 = x0 + side * Math.round(lerp(0, 4, k));
    const y1 = Math.round(lerp(y0 + H_ALL - 4, foot, k));
    b.line(x0, hip, x1, y1, K.dgray, 1);
    if (k > 0.6) b.pset(x1 + (side < 0 ? -1 : 1), y1, K.black); // foot pad
  }
}

/** The whole rocket on its own buffer, outlined. `parts` selects what exists (for the build). */
function rocketLayer(opt = {}) {
  const y0 = opt.y ?? TOP;
  const parts = opt.parts ?? { cap: 0, s2: 0, inter: 0, s1: 0, eng: 0 }; // per-part extra y offset (null = absent)
  const lay = new P.Buf(CELL, CELL);
  if (parts.eng != null) drawEng(lay, y0 + R.eng + parts.eng);
  if (parts.s1 != null) drawS1(lay, y0 + R.s1 + parts.s1, opt.fins ?? true);
  if (parts.inter != null) drawInter(lay, y0 + R.inter + parts.inter);
  if (parts.s2 != null) drawS2(lay, y0 + R.s2 + parts.s2);
  if (parts.cap != null) drawCap(lay, y0 + R.cap + parts.cap);
  if (opt.legs != null) drawLegs(lay, y0, opt.legs);
  outlineInPlace(lay, K.outline);
  return lay;
}

// ---- effects ----------------------------------------------------------------------------

/** Exhaust from the nozzles at (x, y) pointing down; `len` px long. */
function exhaust(b, x, y, len, t, seed = 3) {
  if (len < 2) return;
  const tmp = new P.Buf(30, Math.ceil(len) + 12);
  const f = new P.Flame({ height: len, width: 3.2, cols: FLAME, speed: 2.6, fx: 0.3, fy: 0.22, rough: 0.8, sway: 1.4, swayAmp: 1.8, bits: 0, dither: 0.1, gain: 1.7, cut: 0.03, seed });
  f.draw(tmp, 15, tmp.h - 4, t);
  over(b, vflip(tmp), x - 15, y - 3);
}

function puff(b, x, y, r0, fade, seed) {
  const r = r0 * (1 - 0.35 * clamp(fade));
  if (r < 1) return;
  const dens = clamp(1 - Math.max(0, fade - 0.55) * 2.2); // solid first, dithers away only at the end
  if (dens <= 0.02) return;
  b.blob(x + 1, y + 1, r, SMOKE[0], dens, 0.3);
  b.blob(x, y, r * 0.86, SMOKE[1], dens, 0.3);
  b.blob(x - 1, y - 1, r * 0.55, SMOKE[2], dens, 0.3);
  if (r > 5) b.blob(x - 2, y - 2, r * 0.25, SMOKE[3], dens, 0.3);
}

/** Billowing ground smoke around the pad. u: 0..1 age of the cloud, spread/size grow, fade at the end. */
function groundSmoke(b, u, strength, seed = 11) {
  const rnd = rng(seed);
  const baseY = TOP + H_ALL + 1;
  const n = 8;
  for (let i = 0; i < n; i++) {
    const side = i % 2 ? 1 : -1;
    const a = rnd(), r0 = 3 + rnd() * 4;
    const reach = (6 + a * 22) * ease.out(clamp(u * 1.3));
    const x = CX + side * reach + (rnd() - 0.5) * 3;
    const y = baseY - 1 - rnd() * 6 - u * (3 + a * 5);
    puff(b, x, y, r0 + u * (3 + a * 3), clamp((u - 0.4) * 1.9) + (1 - strength), seed + i);
  }
}

function sparks(b, x, y, t01, n, seed, spread = 5) {
  const rnd = rng(seed);
  for (let i = 0; i < n; i++) {
    const ang = rnd() * Math.PI * 2, sp = (0.4 + rnd()) * spread;
    const px = x + Math.cos(ang) * sp * t01, py = y + Math.sin(ang) * sp * t01 + 8 * t01 * t01;
    if (rnd() < 1 - t01 * 0.8) b.pset(px, py, t01 < 0.4 ? K.sparkw : K.spark);
  }
}

// ---- layers: slab, crane ----------------------------------------------------------------

function slab(b, grow = 1) {
  const y = TOP + H_ALL + 2;
  const half = Math.round(lerp(0, 9, grow));
  for (let x = CX - half; x < CX + 1 + half; x++) {
    b.pset(x, y, K.slab2);
    b.pset(x, y + 1, K.slab);
    b.pset(x, y + 2, K.black);
    if ((x - CX) % 4 === 0 && grow > 0.9) b.pset(x, y + 1, K.stripe);
  }
}

/** Crane: lattice mast at the right with a jib over the rocket; `slide` pushes it off the right edge. */
function crane(b, slide = 0, hookY = null) {
  const mx = CX + 15 + Math.round(slide);
  const yTop = 8, yBot = TOP + H_ALL + 1;
  for (let y = yTop; y < yBot; y++) {
    b.pset(mx, y, K.tower);
    b.pset(mx + 3, y, K.tower);
    if (y % 4 === 0) {
      for (let k = 0; k < 4; k++) b.pset(mx + k, y + (k % 2 ? 1 : 0), K.tower2);
    }
  }
  b.rect(mx - 24, yTop - 1, mx + 4, yTop + 1, K.tower); // jib
  b.rect(mx - 24, yTop + 1, mx + 4, yTop + 2, K.dgray);
  b.pset(mx + 6, yTop, K.red); // counter weight lamp
  if (hookY != null) {
    const hx = CX - 1;
    b.line(hx, yTop + 2, hx, hookY, K.lgray, 1);
    b.rect(hx - 1, hookY, hx + 2, hookY + 1, K.mgray);
  }
}

// ---- sheets -----------------------------------------------------------------------------

function sheetToBuf(frames, cols) {
  return P.pack(frames.map((f) => f.scaled(S)), { cols });
}

/** Rotate a (already scaled) cell about its centre by `deg` clockwise, nearest-neighbour. */
function rotate(cell, deg) {
  if (!deg) return cell;
  const o = new P.Buf(cell.w, cell.h), cx = cell.w / 2, cy = cell.h / 2, a = (deg * Math.PI) / 180, ca = Math.cos(a), sa = Math.sin(a);
  for (let y = 0; y < o.h; y++)
    for (let x = 0; x < o.w; x++) {
      const dx = x + 0.5 - cx, dy = y + 0.5 - cy;
      const sx = Math.floor(cx + dx * ca + dy * sa), sy = Math.floor(cy - dx * sa + dy * ca);
      if (sx >= 0 && sy >= 0 && sx < cell.w && sy < cell.h) o.px[y * o.w + x] = cell.px[sy * cell.w + sx];
    }
  return o;
}

const sheets = {};
const save = (name, buf, extra) => {
  fs.writeFileSync(path.join(OUT, `${name}.png`), P.png(buf));
  sheets[name] = { cols: buf.frame.cols, frames: buf.frame.count, cell: buf.frame.w, cell_h: buf.frame.h, ...extra };
};

function newCell() {
  return new P.Buf(CELL, CELL);
}

// idle: standing on the pad with legs out, LOX venting, beacon blinking
function idleFrames() {
  const out = [];
  for (let f = 0; f < 8; f++) {
    const b = newCell();
    slab(b);
    // LOX vapor venting beside the upper stage, drifting up and thinning (behind the rocket)
    for (let i = 0; i < 3; i++) {
      const u = (f / 8 + i / 3) % 1;
      puff(b, CX + 5 + Math.sin((u + i) * 6) * 1.5 + u * 2, TOP + R.s2 + 3 - u * 11, 1.2 + u * 2, u, 40 + i);
    }
    over(b, rocketLayer({ legs: 1 }), 0, 0);
    b.pset(CX - 8, TOP + H_ALL + 1, f % 4 < 2 ? K.green : K.dgray); // beacon on the pad
    out.push(b);
  }
  return out;
}

// build: slab, crane, parts lowered one by one with welding sparks, legs unfold, crane clears
function constructFrames() {
  const out = [];
  const N = 48;
  const plan = [
    // part, start frame, end frame (lowered), then weld flash for 4 frames
    ["eng", 7, 13],
    ["s1", 13, 22],
    ["inter", 22, 26],
    ["s2", 26, 32],
    ["cap", 32, 38],
  ];
  for (let f = 0; f < N; f++) {
    const b = newCell();
    slab(b, ease.out(clamp(f / 5)));
    const craneSlide = f < 6 ? (1 - ease.out(f / 6)) * 30 : f >= 42 ? ease.io((f - 42) / 6) * 34 : 0;
    const parts = {};
    let hook = null, weld = null;
    for (const [name, a, z] of plan) {
      if (f < a) {
        parts[name] = null;
        continue;
      }
      const u = clamp((f - a) / (z - a));
      const drop = (1 - ease.io(u)) * 46; // starts above the cell
      parts[name] = -drop;
      if (u < 1) hook = TOP + R[name] - drop - 1;
      if (f >= z && f < z + 4) weld = { y: TOP + R[name] + (name === "eng" ? 0 : 0), k: (f - z) / 4, seed: z };
    }
    const legs = f < 38 ? 0 : clamp((f - 38) / 4);
    if (hook != null || f < 44) crane(b, craneSlide, hook != null ? Math.max(10, hook) : null);
    const layer = rocketLayer({ parts, legs: f >= 36 ? legs : null, fins: true });
    over(b, layer, 0, 0);
    if (weld) {
      sparks(b, CX - 1, weld.y, weld.k, 9, weld.seed, 6);
      if (weld.k < 0.5) b.blob(CX - 1, weld.y, 2.6 - weld.k * 3, K.sparkw, 1, 0.5);
    }
    if (f >= 44) {
      // finishing glint on the nose, beacon on the pad
      const g = (f - 44) / 4;
      if (g < 0.8) {
        b.pset(CX - 1, TOP - 2, K.sparkw);
        b.pset(CX - 1, TOP - 3, K.spark);
        b.pset(CX - 3, TOP, K.spark);
        b.pset(CX + 1, TOP, K.spark);
      }
      b.pset(CX - 8, TOP + H_ALL + 1, f % 2 ? K.green : K.dgray);
    }
    out.push(b);
  }
  return out;
}

// launch: clamp release, ignition, billowing smoke, lift-off (the window takes over afterwards)
const LIFT = 14; // art px the rocket has risen at the end of the sheet
function launchFrames() {
  const out = [];
  const N = 36;
  for (let f = 0; f < N; f++) {
    const b = newCell();
    const up = f < 10 ? 0 : ease.in(clamp((f - 10) / 26)) * LIFT; // slow at first, then away
    const u = f / (N - 1);
    slab(b);
    groundSmoke(b, clamp((f - 3) / 28), clamp(f / 8), 21);
    // legs fold as it leaves the pad
    const legs = 1 - clamp((f - 12) / 10);
    const y = TOP - up;
    const flameLen = f < 3 ? 2 + f : f < 10 ? 6 + (f - 3) * 1.6 : 17 + clamp((f - 10) / 14) * 7;
    if (f >= 1) exhaust(b, CX, y + H_ALL - 1, flameLen, f * 0.6, 3);
    over(b, rocketLayer({ y, legs }), 0, 0);
    if (f < 6) {
      // ignition flash at the nozzles
      b.blob(CX, TOP + H_ALL, 3 + f * 0.8, K.sparkw, 1 - f / 7, 0.5);
    }
    if (f >= 6) sparks(b, CX, TOP + H_ALL + 2, ((f * 2) % 10) / 10, 6, 200 + f, 12);
    out.push(b);
    void u;
  }
  return out;
}

// flight: nose-up and flame, 3 thrust frames, 16 headings (rotated at export scale)
function flightFrames() {
  const rows = [];
  for (let t = 0; t < 3; t++) {
    const b = newCell();
    exhaust(b, CX, TOP + H_ALL - 1, 16 + t * 2, t * 1.7 + 0.3, 7);
    over(b, rocketLayer({ legs: 0 }), 0, 0);
    // a few engine sparks
    sparks(b, CX, TOP + H_ALL + 3, (t * 0.35) % 1, 4, 90 + t, 9);
    rows.push(b.scaled(S));
  }
  const frames = [];
  for (const r of rows) for (let h = 0; h < HEADINGS; h++) frames.push(rotate(r, (h * 360) / HEADINGS));
  return frames;
}

// descent: upright with the burn on, legs folded / half / out (the rocket comes down in these)
function descentFrames() {
  const out = [];
  for (const k of [0, 0.5, 1])
    for (let t = 0; t < 3; t++) {
      const b = newCell();
      exhaust(b, CX, TOP + H_ALL - 1, 15 + t * 1.5, t * 1.7 + 0.3, 7);
      over(b, rocketLayer({ legs: k }), 0, 0);
      out.push(b.scaled(S));
    }
  return out;
}

// landing: the last LIFT px with the burn throttling down, dust, touchdown, settle (legs already out)
function landFrames() {
  const out = [];
  const N = 30;
  const TOUCH = 17;
  for (let f = 0; f < N; f++) {
    const b = newCell();
    const down = f < TOUCH ? ease.io(f / TOUCH) : 1; // soft start, soft touch
    const y = TOP - LIFT * (1 - down);
    slab(b);
    const throttle = f < TOUCH ? lerp(15, 6.5, ease.io(f / TOUCH)) : f < TOUCH + 2 ? 3 : 0;
    // ground effect: the burn kicks up dust as it nears the pad, then it rolls out and clears
    if (f >= 7) groundSmoke(b, clamp((f - 7) / 19), clamp((f - 7) / 6), 33);
    if (throttle > 1.5) exhaust(b, CX, y + H_ALL - 1, throttle, f * 0.55, 3);
    // the legs take the touchdown: one px of compression, a little rebound, then still
    const press = f === TOUCH || f === TOUCH + 1 ? 1 : f === TOUCH + 2 ? 0 : 0;
    over(b, rocketLayer({ y: y + press, legs: 1 }), 0, 0);
    if (f >= TOUCH) b.pset(CX - 8, TOP + H_ALL + 1, f < N - 1 ? K.green : K.green); // beacon: down and safe
    if (f === TOUCH) sparks(b, CX - 6, TOP + H_ALL + 1, 0.2, 4, 77, 6);
    out.push(b);
  }
  return out;
}

// ---- screen effects -----------------------------------------------------------------------

const FIRE_BALL = [c(40, 22, 20), c(110, 28, 14), c(196, 56, 16), c(244, 118, 30), c(255, 186, 70), c(255, 232, 150), c(255, 252, 232)];
const BLUE_BALL = [c(18, 22, 60), c(40, 56, 150), c(70, 120, 230), c(130, 190, 255), c(210, 240, 255), c(255, 255, 255)];
const SMOKE_DARK = [c(34, 32, 40), c(58, 54, 64), c(88, 82, 94)];

/** One explosion frame. t: 0..1. kind: 0 fireball + smoke, 1 flash + shock rings, 2 chain of small blasts. */
function explosionFrame(size, t, seed, kind) {
  const b = new P.Buf(size, size);
  const cx = size / 2, cy = size / 2;
  const maxR = size * 0.44;
  const grow = ease.out(clamp(t * 1.5));
  const rnd = rng(seed);
  const hot = clamp(1 - t * 1.25);

  if (kind === 1) {
    const r = maxR * ease.out(t);
    b.ring(cx, cy, r, 2 + (1 - t) * 3, BLUE_BALL[3], clamp(1.3 - t * 1.3), 0.9);
    b.ring(cx, cy, r * 0.7, 1.5, BLUE_BALL[2], clamp(1.1 - t * 1.4), 0.9);
    b.blob(cx, cy, maxR * 0.55 * clamp(1 - t * 2.2), BLUE_BALL[5], 1, 0.4);
    b.blob(cx, cy, maxR * 0.8 * clamp(1 - t * 1.6), BLUE_BALL[3], clamp(1 - t * 1.4), 0.6);
    for (let i = 0; i < 14; i++) {
      const a = rnd() * 6.283, d = maxR * (0.4 + rnd() * 0.7) * ease.out(t);
      b.pset(cx + Math.cos(a) * d, cy + Math.sin(a) * d, BLUE_BALL[4]);
    }
    return b;
  }

  const blasts = kind === 2 ? [[0, 0, 0.55, 0], [-0.45, -0.2, 0.4, 0.12], [0.4, 0.25, 0.45, 0.2], [0.1, -0.5, 0.35, 0.3], [-0.3, 0.45, 0.35, 0.38]] : [[0, 0, 1, 0]];
  for (const [ox, oy, sc, delay] of blasts) {
    const tt = clamp((t - delay) / (1 - delay));
    if (t < delay) continue;
    const R0 = maxR * sc * ease.out(clamp(tt * 1.5));
    const px = cx + ox * maxR, py = cy + oy * maxR;
    const heat = clamp(1 - tt * 1.2);
    // smoke first (dark, behind), then the fire body
    if (tt > 0.15) {
      const sr = R0 * (0.9 + tt * 0.5);
      b.blob(px, py - tt * 4, sr, SMOKE_DARK[0], Math.pow(clamp(1 - tt), 1.3) * 0.9, 0.5);
      b.blob(px - 1, py - tt * 4 - 1, sr * 0.7, SMOKE_DARK[1], Math.pow(clamp(1 - tt), 1.3) * 0.8, 0.5);
    }
    const lo = Math.floor(px - R0 - 2), hi = Math.ceil(px + R0 + 2);
    for (let y = Math.floor(py - R0 - 2); y <= Math.ceil(py + R0 + 2); y++)
      for (let x = lo; x <= hi; x++) {
        const d = Math.hypot(x + 0.5 - px, (y + 0.5 - py) * 1.05) / Math.max(R0, 1);
        if (d > 1.15) continue;
        const nz = P.fbm(x * 0.28 + seed, y * 0.28 + tt * 3, 3, seed);
        const v = (1 - d * 0.95) + (nz - 0.5) * 0.9;
        if (v <= 0.04 + Math.pow(tt, 1.4) * 0.62) continue; // the blast shrinks away as it dies
        const k = clamp(v * (0.35 + heat * 0.85));
        if (k <= 0.02) continue;
        b.pset(x, y, FIRE_BALL[P.ditherIndex(k, FIRE_BALL.length, x, y, 0.4)]);
      }
    // shock ring early
    if (tt < 0.45 && sc >= 0.5) b.ring(px, py, R0 * 1.18, 1, FIRE_BALL[5], clamp(1 - tt * 2.4), 0.95);
    // embers flying out
    for (let i = 0; i < 12 * sc; i++) {
      const a = rnd() * 6.283, d = R0 * (0.8 + rnd() * 0.9) * (0.4 + tt);
      if (rnd() < 1 - tt * 0.9) b.pset(px + Math.cos(a) * d, py + Math.sin(a) * d + tt * tt * 6, tt < 0.4 ? FIRE_BALL[5] : FIRE_BALL[3]);
    }
  }
  return b;
}

const EX_CELL = 56;
const EX_FRAMES = 14;
function explosionSheet() {
  const frames = [];
  for (let kind = 0; kind < 3; kind++)
    for (let f = 0; f < EX_FRAMES; f++) frames.push(explosionFrame(EX_CELL, f / (EX_FRAMES - 1), 100 + kind * 7, kind));
  return frames;
}

const FIRE_W = 48, FIRE_H = 56, FIRE_FRAMES = 12;
function fireFrames() {
  const hf = new P.HellFire(FIRE_W, FIRE_H, { cols: [[30, 6, 6], [120, 20, 8], [210, 60, 12], [250, 140, 32], [255, 214, 100], [255, 250, 214]], seed: 12345 });
  for (let i = 0; i < 80; i++) hf.step(0.95, 2.6, 1);
  const out = [];
  for (let f = 0; f < FIRE_FRAMES; f++) {
    for (let i = 0; i < 2; i++) hf.step(0.95, 2.6, 1);
    const b = new P.Buf(FIRE_W, FIRE_H);
    hf.draw(b, 0, FIRE_H);
    out.push(b);
  }
  return out;
}

// ---- go -----------------------------------------------------------------------------------

function preview(name, frames, delay, scale = 3) {
  const light = frames.map((f) => {
    const b = new P.Buf(f.w, f.h);
    b.clear(c(40, 44, 56));
    over(b, f, 0, 0);
    return b;
  });
  fs.writeFileSync(path.join(PREV, `${name}.gif`), Buffer.from(P.gif(light, { delay, scale })));
  const cols = Math.min(12, light.length);
  const sheet = P.sheet(light.map((f, i) => ({ buf: f, label: String(i) })), { cols, scale: 1, gap: 2 });
  P.save(sheet, path.join(PREV, `${name}-frames.png`));
  // a bigger look at a dozen evenly spaced frames
  const picks = Array.from({ length: Math.min(12, light.length) }, (_, i) => Math.round((i * (light.length - 1)) / Math.max(1, Math.min(12, light.length) - 1)));
  const big = P.sheet(picks.map((i) => ({ buf: light[i], label: String(i), scale: Math.max(1, Math.round(scale))})), { cols: 6, gap: 4 });
  P.save(big, path.join(PREV, `${name}-big.png`));
}

const idle = idleFrames();
save("rocket-idle", sheetToBuf(idle, 8), { fps: 6 });
preview("idle", idle, 160);

const construct = constructFrames();
save("rocket-construct", sheetToBuf(construct, 12), { fps: 12 });
preview("construct", construct, 83);

const launch = launchFrames();
save("rocket-launch", sheetToBuf(launch, 12), { fps: 15, lift: LIFT * S });
preview("launch", launch, 66);

const flight = flightFrames();
save("rocket-flight", P.pack(flight, { cols: HEADINGS }), { fps: 14, headings: HEADINGS, rows: 3 });
preview("flight", flight.slice(0, HEADINGS), 120, 1);

const descent = descentFrames();
save("rocket-descent", P.pack(descent, { cols: 3 }), { fps: 14 });

const land = landFrames();
save("rocket-land", sheetToBuf(land, 15), { fps: 15, lift: LIFT * S });
preview("land", land, 66);

const ex = explosionSheet();
save("fx-explosion", P.pack(ex.map((f) => f.scaled(3)), { cols: EX_FRAMES }), { fps: 24, kinds: 3, scale: 3 });
preview("explosion", ex.slice(0, EX_FRAMES), 42, 3);

const fire = fireFrames();
save("fx-fire", P.pack(fire.map((f) => f.scaled(4)), { cols: FIRE_FRAMES }), { fps: 16, scale: 4 });
preview("fire", fire, 60, 4);

sheets.meta = { rocket_cell: CELL * S, headings: HEADINGS, lift: LIFT * S };
fs.writeFileSync(path.join(OUT, "sprites.json"), JSON.stringify(sheets, null, 1) + "\n");
console.log(Object.entries(sheets).map(([k, v]) => `${k}: ${JSON.stringify(v)}`).join("\n"));
