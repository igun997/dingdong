// Generates the dingdong island Lottie scenes into public/projects/dingdong/scene-N.
// Run: node script/gen-dingdong.mjs
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const OUT = join(dirname(fileURLToPath(import.meta.url)), "..", "public", "projects", "dingdong");
const W = 512;
const FR = 60;

// ---- value helpers ---------------------------------------------------------
const V = (k) => ({ a: 0, k });
const bez = (x1, y1, x2, y2) => ({ o: { x: [x1], y: [y1] }, i: { x: [x2], y: [y2] } });
const EASE = {
  out: bez(0.215, 0.61, 0.355, 1), // decelerate
  inOut: bez(0.65, 0, 0.35, 1),
  back: bez(0.34, 1.56, 0.64, 1), // overshoot, the "island" pop
  inBack: bez(0.36, 0, 0.66, -0.4),
};
/** frames: [t, value, easeName?]; the ease shapes the segment leaving that keyframe. */
const A = (frames) => ({
  a: 1,
  k: frames.map(([t, v, e], n) => {
    const s = Array.isArray(v) ? v : [v];
    if (n === frames.length - 1) return { t, s };
    return { t, s, ...EASE[e ?? "inOut"] };
  }),
});

const color = (c) => (typeof c === "string" ? { sid: c } : V(c));

// ---- shape helpers ---------------------------------------------------------
const tr = (o = {}) => ({
  ty: "tr",
  p: o.p ?? V([0, 0]),
  a: o.a ?? V([0, 0]),
  s: o.s ?? V([100, 100]),
  r: o.r ?? V(0),
  o: o.o ?? V(100),
});
const grp = (nm, items, t) => ({ ty: "gr", nm, it: [...items, tr(t)] });
const ellipse = (size, pos = [0, 0]) => ({
  ty: "el",
  p: pos.a !== undefined ? pos : V(pos),
  s: size.a !== undefined ? size : V(Array.isArray(size) ? size : [size, size]),
});
const path = (v, i, o, closed = false) => ({
  ty: "sh",
  ks: V({ c: closed, v, i: i ?? v.map(() => [0, 0]), o: o ?? v.map(() => [0, 0]) }),
});
const fill = (c, op = 100) => ({ ty: "fl", c: color(c), o: V(op), r: 1 });
const stroke = (c, w, op = 100) => ({
  ty: "st",
  c: color(c),
  o: V(op),
  w: w.a !== undefined ? w : V(w),
  lc: 2,
  lj: 2,
});
const trim = (end) => ({ ty: "tm", s: V(0), e: end, o: V(0), m: 1 });

// ---- layer helpers ---------------------------------------------------------
let ind = 0;
const layer = (nm, op, shapes, ks = {}, extra = {}) => ({
  ty: 4,
  nm,
  ind: ++ind,
  ip: 0,
  op,
  st: 0,
  ks: {
    o: ks.o ?? V(100),
    r: ks.r ?? V(0),
    a: ks.a ?? V([0, 0, 0]),
    s: ks.s ?? V([100, 100, 100]),
    p: ks.p ?? V([W / 2, W / 2, 0]),
  },
  shapes,
  ...extra,
});
const nullLayer = (nm, op, ks) => ({
  ty: 3,
  nm,
  ind: ++ind,
  ip: 0,
  op,
  st: 0,
  ks: {
    o: V(0),
    r: ks.r ?? V(0),
    a: V([0, 0, 0]),
    s: ks.s ?? V([100, 100, 100]),
    p: ks.p ?? V([W / 2, W / 2, 0]),
  },
});
const background = (op) =>
  layer("background", op, [
    grp("bg", [{ ty: "rc", p: V([0, 0]), s: V([W, W]), r: V(0) }, fill("bgColor")]),
  ]);

const doc = (nm, op, slots, layers) => ({
  v: "5.7.0",
  fr: FR,
  ip: 0,
  op,
  w: W,
  h: W,
  nm,
  ddd: 0,
  assets: [],
  slots: Object.fromEntries(Object.entries(slots).map(([k, c]) => [k, { p: { a: 0, k: c } }])),
  layers,
});

const controls = (extra = []) => ({
  controls: [
    { sid: "bgColor", label: "Background color" },
    ...extra,
    { sid: "iconColor", label: "Icon color" },
  ],
});

const fadeOut = (op, len = 14) => A([[op - len - 2, 100, "inOut"], [op - 2, 0]]);

// The island embeds these (crates/island/assets) so it builds without the studio folder.
const ISLAND_ASSETS = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "crates", "island", "assets");

function emit(n, slug, d, c, forIsland = true) {
  const dir = join(OUT, `scene-${n}`);
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "lottie.json"), JSON.stringify(d));
  writeFileSync(join(dir, "controls.json"), JSON.stringify(c, null, 2) + "\n");
  if (forIsland) {
    mkdirSync(ISLAND_ASSETS, { recursive: true });
    writeFileSync(join(ISLAND_ASSETS, `${slug}.json`), JSON.stringify(d));
  }
  console.log(`scene-${n}  ${slug}  (${d.op} frames)`);
}

const BG = [0, 0, 0, 1]; // matches the island pill
const WHITE = [1, 1, 1, 1];

// ---- scene-1: new event (bell rings, ripples, badge pops) -------------------
function newEvent() {
  ind = 0;
  const OP = 120;
  // vertices: lip-left, lip-right, right shoulder, crown, left shoulder
  const bell = path(
    [[-72, 50], [72, 50], [50, -6], [0, -76], [-50, -6]],
    [[4, -22], [0, 0], [8, 22], [30, 0], [2, -34]],
    [[0, 0], [-4, -22], [-2, -34], [-30, 0], [-8, 22]],
    true,
  );
  const swing = A([
    [4, 0, "inOut"],
    [12, -18, "inOut"],
    [22, 15, "inOut"],
    [32, -11, "inOut"],
    [42, 7, "inOut"],
    [52, -3, "inOut"],
    [62, 0],
  ]);
  const clapper = A([
    [4, 0, "inOut"],
    [14, 22, "inOut"],
    [24, -18, "inOut"],
    [34, 12, "inOut"],
    [44, -6, "inOut"],
    [60, 0],
  ]);
  const ring = (nm, start) =>
    layer(
      nm,
      OP,
      [
        grp(nm, [
          ellipse(A([[start, [150, 150], "out"], [start + 44, [400, 400]]])),
          stroke("accent", A([[start, 16, "out"], [start + 44, 3]])),
        ], { o: A([[start, 0, "out"], [start + 6, 80, "out"], [start + 44, 0]]) }),
      ],
      { o: fadeOut(OP) },
    );

  const bellLayer = layer(
    "bell",
    OP,
    [
      grp("clapper", [ellipse(28, [0, 70]), fill("iconColor")], { r: clapper, a: V([0, -90]), p: V([0, -90]) }),
      grp("body", [bell, fill("iconColor"), stroke("iconColor", 10)]),
      grp("knob", [ellipse(18, [0, -86]), fill("iconColor")]),
      grp(
        "badge",
        [ellipse(46), fill("accent"), stroke("bgColor", 10)],
        {
          p: V([66, -62]),
          s: A([[12, [0, 0], "back"], [28, [100, 100]]]),
        },
      ),
    ],
    {
      p: V([256, 156, 0]),
      a: V([0, -90, 0]),
      r: swing,
      s: A([[0, [100, 100, 100], "out"], [4, [104, 104, 100], "out"], [14, [100, 100, 100]]]),
      o: fadeOut(OP),
    },
  );
  return doc("dingdong - new event", OP, { bgColor: BG, accent: [0.25, 0.6, 1, 1], iconColor: WHITE }, [
    bellLayer,
    ring("ripple-2", 14),
    ring("ripple-1", 6),
    background(OP),
  ]);
}

// ---- scene-2: pipeline success ----------------------------------------------
function success() {
  ind = 0;
  const OP = 120;
  const fade = { o: fadeOut(OP) };
  const dots = Array.from({ length: 10 }, (_, n) => {
    const a = (n / 10) * Math.PI * 2 + 0.2;
    const near = [Math.cos(a) * 112, Math.sin(a) * 112];
    const far = [Math.cos(a) * (158 + (n % 2) * 18), Math.sin(a) * (158 + (n % 2) * 18)];
    return grp(
      `spark-${n}`,
      [ellipse(n % 2 ? 12 : 18), fill("accent")],
      {
        p: A([[30, near, "out"], [62, far]]),
        s: A([[30, [0, 0], "out"], [38, [100, 100], "inOut"], [62, [30, 30]]]),
        o: A([[30, 0, "out"], [36, 100, "inOut"], [62, 0]]),
      },
    );
  });
  const ring = layer(
    "ring",
    OP,
    [grp("ring", [ellipse(268), trim(A([[0, 0, "inOut"], [28, 100]])), stroke("accent", 14)], { r: V(-90) })],
    fade,
  );
  const disc = layer(
    "disc",
    OP,
    [grp("disc", [ellipse(236), fill("accent")], { s: A([[20, [0, 0], "back"], [42, [100, 100]]]) })],
    fade,
  );
  const check = layer(
    "check",
    OP,
    [
      grp("check", [
        path([[-52, 6], [-14, 44], [56, -38]]),
        trim(A([[38, 0, "out"], [54, 100]])),
        stroke("iconColor", 26),
      ]),
    ],
    {
      o: fadeOut(OP),
      s: A([[54, [100, 100, 100], "out"], [60, [110, 110, 100], "inOut"], [70, [100, 100, 100]]]),
    },
  );
  return doc("dingdong - pipeline success", OP, { bgColor: BG, accent: [0.19, 0.82, 0.45, 1], iconColor: WHITE }, [
    check,
    disc,
    ring,
    layer("sparks", OP, dots, fade),
    background(OP),
  ]);
}

// ---- scene-3: pipeline failed ------------------------------------------------
function failed() {
  ind = 0;
  const OP = 120;
  const fade = { o: fadeOut(OP) };
  const shake = nullLayer("shake", OP, {
    p: A([
      [52, [256, 256, 0], "inOut"],
      [56, [236, 256, 0], "inOut"],
      [60, [276, 256, 0], "inOut"],
      [64, [243, 256, 0], "inOut"],
      [68, [269, 256, 0], "inOut"],
      [72, [250, 256, 0], "inOut"],
      [76, [256, 256, 0]],
    ]),
  });
  const P = shake.ind;
  const child = (nm, shapes, ks = {}) => layer(nm, OP, shapes, { ...ks, p: V([0, 0, 0]) }, { parent: P });
  const x = (nm, a, b, t0) =>
    child(nm, [grp(nm, [path([a, b]), trim(A([[t0, 0, "out"], [t0 + 12, 100]])), stroke("iconColor", 26)])], fade);
  const ping = layer(
    "ping",
    OP,
    [
      grp("ping", [
        ellipse(A([[44, [268, 268], "out"], [84, [420, 420]]])),
        stroke("accent", A([[44, 10, "out"], [84, 2]])),
      ], { o: A([[44, 0, "out"], [48, 90, "out"], [84, 0]]) }),
    ],
    fade,
  );
  return doc("dingdong - pipeline failed", OP, { bgColor: BG, accent: [1, 0.27, 0.27, 1], iconColor: WHITE }, [
    shake,
    x("x-b", [46, -46], [-46, 46], 40),
    x("x-a", [-46, -46], [46, 46], 30),
    child("disc", [grp("disc", [ellipse(236), fill("accent", 22)], { s: A([[16, [0, 0], "back"], [38, [100, 100]]]) })], fade),
    child("ring", [grp("ring", [ellipse(268), trim(A([[0, 0, "inOut"], [26, 100]])), stroke("accent", 14)], { r: V(-90) })], fade),
    ping,
    background(OP),
  ]);
}

// ---- scene-4: connecting (daemon offline / reconnecting) ----------------------
function connecting() {
  ind = 0;
  const OP = 60; // every dot is at rest on frame 0 and from frame 46 on: seamless loop
  const dot = (n) => {
    const t0 = n * 8;
    return layer(`dot-${n + 1}`, OP, [grp("dot", [ellipse(46), fill("accent")])], {
      p: A([
        [t0, [256 + (n - 1) * 78, 256, 0], "out"],
        [t0 + 12, [256 + (n - 1) * 78, 214, 0], "inOut"],
        [t0 + 26, [256 + (n - 1) * 78, 256, 0]],
      ]),
      s: A([
        [t0, [100, 100, 100], "out"],
        [t0 + 12, [112, 112, 100], "inOut"],
        [t0 + 26, [100, 100, 100]],
      ]),
      o: A([
        [t0, 55, "out"],
        [t0 + 12, 100, "inOut"],
        [t0 + 26, 55],
      ]),
    });
  };
  return doc("dingdong - connecting", OP, { bgColor: BG, accent: [0.64, 0.44, 0.97, 1], iconColor: WHITE }, [
    dot(2),
    dot(1),
    dot(0),
    background(OP),
  ]);
}

emit(1, "new-event", newEvent(), controls([{ sid: "accent", label: "Ripple + badge color" }]));
emit(2, "pipeline-success", success(), controls([{ sid: "accent", label: "Success color" }]));
emit(3, "pipeline-failed", failed(), controls([{ sid: "accent", label: "Failure color" }]));
emit(4, "connecting", connecting(), { controls: [{ sid: "bgColor", label: "Background color" }, { sid: "accent", label: "Dot color" }] }, false);
