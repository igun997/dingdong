//! A deliberately small Lottie interpreter. It understands the subset the dingdong scenes use and
//! turns one frame into a flat list of [`DrawOp`]s (transformed polylines + paint) that any
//! renderer can draw, so the UI crate needs no Lottie runtime.
//!
//! Supported: shape layers and null layers (parenting), layer/group transforms with animated or
//! slotted properties (bezier-eased keyframes), groups, ellipse / rect (no rounding) / bezier path
//! (static) shapes, fill, stroke (round caps and joins are the renderer's job), trim paths (no
//! offset), slot overrides. Anything else is ignored, never an error.

use std::collections::HashMap;

use serde_json::Value;

/// Up to four components (scalar, vec2/3, RGBA); unused ones are 0.
pub type V4 = [f32; 4];
type P2 = [f32; 2];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Fill,
    /// Width in composition units, already multiplied by the transform scale.
    Stroke {
        width: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawOp {
    pub paint: Paint,
    /// Composition coordinates (y down), already transformed.
    pub pts: Vec<P2>,
    pub closed: bool,
    pub rgb: [f32; 3],
    /// Final opacity: layer x group x paint x color alpha, 0..=1.
    pub alpha: f32,
}

#[derive(Debug, Default, Clone)]
pub struct Overrides {
    /// Replace slot values by id (colors as RGBA 0..=1, scalars in component 0, vec2 in 0..2).
    pub slots: HashMap<String, V4>,
    /// Do not draw layers with these names (e.g. the editor background).
    pub hide_layers: Vec<String>,
}

#[derive(Debug)]
pub struct Lottie {
    pub fr: f32,
    pub ip: f32,
    pub op: f32,
    pub w: f32,
    pub h: f32,
    layers: Vec<Layer>,
    slots: HashMap<String, Prop>,
}

// ---- model ------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Key {
    t: f32,
    v: V4,
    hold: bool,
    /// cubic-bezier(x1, y1, x2, y2) of the segment leaving this key.
    ease: Option<[f32; 4]>,
}

#[derive(Debug, Clone)]
enum Prop {
    Const(V4),
    Anim(Vec<Key>),
    Slot(String),
}

#[derive(Debug)]
struct Ks {
    o: Prop,
    r: Prop,
    a: Prop,
    s: Prop,
    p: Prop,
}

#[derive(Debug)]
struct Layer {
    ind: i64,
    parent: Option<i64>,
    name: String,
    ty: i64,
    ip: f32,
    op: f32,
    ks: Ks,
    shapes: Vec<Shape>,
}

#[derive(Debug)]
enum Shape {
    Group {
        items: Vec<Shape>,
        tr: Ks,
    },
    Ellipse {
        p: Prop,
        s: Prop,
    },
    Rect {
        p: Prop,
        s: Prop,
    },
    Path {
        closed: bool,
        v: Vec<P2>,
        i: Vec<P2>,
        o: Vec<P2>,
    },
    Fill {
        c: Prop,
        o: Prop,
    },
    Stroke {
        c: Prop,
        o: Prop,
        w: Prop,
    },
    Trim {
        s: Prop,
        e: Prop,
    },
}

// ---- parsing ----------------------------------------------------------------

fn num(v: &Value) -> Option<f32> {
    match v {
        Value::Number(n) => n.as_f64().map(|f| f as f32),
        Value::Array(a) => a.first().and_then(num),
        _ => None,
    }
}

fn v4(v: &Value) -> V4 {
    let mut out = [0.0; 4];
    match v {
        Value::Array(a) => {
            for (slot, x) in out.iter_mut().zip(a) {
                *slot = num(x).unwrap_or(0.0);
            }
        }
        other => out[0] = num(other).unwrap_or(0.0),
    }
    out
}

fn prop(v: Option<&Value>, default: V4) -> Prop {
    let Some(v) = v else {
        return Prop::Const(default);
    };
    if let Some(sid) = v.get("sid").and_then(Value::as_str) {
        return Prop::Slot(sid.to_owned());
    }
    let k = v.get("k");
    let animated = v.get("a").and_then(Value::as_i64) == Some(1);
    if animated && let Some(Value::Array(keys)) = k {
        let mut out: Vec<Key> = Vec::with_capacity(keys.len());
        for key in keys {
            let t = key.get("t").and_then(num).unwrap_or(0.0);
            let value = key
                .get("s")
                .map(v4)
                .or_else(|| out.last().map(|k| k.v))
                .unwrap_or(default);
            let ease = match (key.get("o"), key.get("i")) {
                (Some(o), Some(i)) => Some([
                    o.get("x").and_then(num).unwrap_or(0.0),
                    o.get("y").and_then(num).unwrap_or(0.0),
                    i.get("x").and_then(num).unwrap_or(1.0),
                    i.get("y").and_then(num).unwrap_or(1.0),
                ]),
                _ => None,
            };
            let hold = key.get("h").and_then(Value::as_i64) == Some(1);
            out.push(Key {
                t,
                v: value,
                hold,
                ease,
            });
        }
        if !out.is_empty() {
            return Prop::Anim(out);
        }
    }
    Prop::Const(k.map(v4).unwrap_or(default))
}

fn ks(v: Option<&Value>) -> Ks {
    let g = |name: &str, d: V4| prop(v.and_then(|v| v.get(name)), d);
    Ks {
        o: g("o", [100.0; 4]),
        r: g("r", [0.0; 4]),
        a: g("a", [0.0; 4]),
        s: g("s", [100.0, 100.0, 100.0, 0.0]),
        p: g("p", [0.0; 4]),
    }
}

fn pts(v: Option<&Value>) -> Vec<P2> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| {
                    let c = v4(p);
                    [c[0], c[1]]
                })
                .collect()
        })
        .unwrap_or_default()
}

fn shapes(items: &[Value]) -> Vec<Shape> {
    let mut out = Vec::new();
    for it in items {
        let Some(ty) = it.get("ty").and_then(Value::as_str) else {
            continue;
        };
        let g = |name: &str, d: V4| prop(it.get(name), d);
        match ty {
            "gr" => {
                let list = it
                    .get("it")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let tr = list
                    .iter()
                    .find(|i| i.get("ty").and_then(Value::as_str) == Some("tr"));
                out.push(Shape::Group {
                    items: shapes(list),
                    tr: ks(tr),
                });
            }
            "el" => out.push(Shape::Ellipse {
                p: g("p", [0.0; 4]),
                s: g("s", [0.0; 4]),
            }),
            "rc" => out.push(Shape::Rect {
                p: g("p", [0.0; 4]),
                s: g("s", [0.0; 4]),
            }),
            "sh" => {
                let ksv = it.get("ks");
                let animated = ksv.and_then(|k| k.get("a")).and_then(Value::as_i64) == Some(1);
                if let (false, Some(k)) = (animated, ksv.and_then(|k| k.get("k"))) {
                    out.push(Shape::Path {
                        closed: k.get("c").and_then(Value::as_bool).unwrap_or(false),
                        v: pts(k.get("v")),
                        i: pts(k.get("i")),
                        o: pts(k.get("o")),
                    });
                }
            }
            "fl" => out.push(Shape::Fill {
                c: g("c", [0.0, 0.0, 0.0, 1.0]),
                o: g("o", [100.0; 4]),
            }),
            "st" => out.push(Shape::Stroke {
                c: g("c", [0.0, 0.0, 0.0, 1.0]),
                o: g("o", [100.0; 4]),
                w: g("w", [1.0, 0.0, 0.0, 0.0]),
            }),
            "tm" => out.push(Shape::Trim {
                s: g("s", [0.0; 4]),
                e: g("e", [100.0, 0.0, 0.0, 0.0]),
            }),
            _ => {}
        }
    }
    out
}

// ---- evaluation -------------------------------------------------------------

fn bezier_y(x: f32, e: [f32; 4]) -> f32 {
    let [x1, y1, x2, y2] = e;
    let at = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(mid, x1, x2) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at((lo + hi) / 2.0, y1, y2)
}

impl Prop {
    fn eval(&self, frame: f32, doc: &Lottie, ov: &Overrides) -> V4 {
        match self {
            Prop::Const(v) => *v,
            Prop::Slot(id) => ov
                .slots
                .get(id)
                .copied()
                .or_else(|| match doc.slots.get(id) {
                    Some(Prop::Slot(_)) | None => None,
                    Some(p) => Some(p.eval(frame, doc, ov)),
                })
                .unwrap_or([0.0, 0.0, 0.0, 1.0]),
            Prop::Anim(keys) => {
                let first = &keys[0];
                let last = &keys[keys.len() - 1];
                if frame <= first.t {
                    return first.v;
                }
                if frame >= last.t {
                    return last.v;
                }
                let i = keys.partition_point(|k| k.t <= frame) - 1;
                let (a, b) = (&keys[i], &keys[i + 1]);
                if a.hold || b.t <= a.t {
                    return a.v;
                }
                let u = (frame - a.t) / (b.t - a.t);
                let y = a.ease.map_or(u, |e| bezier_y(u, e));
                let mut out = [0.0; 4];
                for (n, o) in out.iter_mut().enumerate() {
                    *o = a.v[n] + (b.v[n] - a.v[n]) * y;
                }
                out
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Xf {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Xf {
    const ID: Xf = Xf {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// `self` after `o`: the result applies `o` first.
    fn mul(self, o: Xf) -> Xf {
        Xf {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }

    fn apply(self, p: P2) -> P2 {
        [
            self.a * p[0] + self.c * p[1] + self.e,
            self.b * p[0] + self.d * p[1] + self.f,
        ]
    }

    /// Uniform scale factor (used for stroke widths).
    fn scale(self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    /// T(position) * R(rotation) * S(scale) * T(-anchor)
    fn from_ks(k: &Ks, frame: f32, doc: &Lottie, ov: &Overrides) -> Xf {
        let p = k.p.eval(frame, doc, ov);
        let a = k.a.eval(frame, doc, ov);
        let s = k.s.eval(frame, doc, ov);
        let r = k.r.eval(frame, doc, ov)[0].to_radians();
        let (sin, cos) = r.sin_cos();
        let t = |x: f32, y: f32| Xf {
            e: x,
            f: y,
            ..Xf::ID
        };
        let rot = Xf {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        };
        let sc = Xf {
            a: s[0] / 100.0,
            d: s[1] / 100.0,
            ..Xf::ID
        };
        t(p[0], p[1]).mul(rot).mul(sc).mul(t(-a[0], -a[1]))
    }
}

fn flatten_path(closed: bool, v: &[P2], i: &[P2], o: &[P2]) -> Vec<P2> {
    const STEPS: usize = 12;
    let n = v.len();
    if n < 2 {
        return v.to_vec();
    }
    let seg_count = if closed { n } else { n - 1 };
    let get = |s: &[P2], k: usize| s.get(k).copied().unwrap_or([0.0, 0.0]);
    let mut out = Vec::with_capacity(seg_count * STEPS + 1);
    for s in 0..seg_count {
        let (a, b) = (s, (s + 1) % n);
        let p0 = v[a];
        let p1 = [p0[0] + get(o, a)[0], p0[1] + get(o, a)[1]];
        let p3 = v[b];
        let p2 = [p3[0] + get(i, b)[0], p3[1] + get(i, b)[1]];
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            out.push([
                w[0] * p0[0] + w[1] * p1[0] + w[2] * p2[0] + w[3] * p3[0],
                w[0] * p0[1] + w[1] * p1[1] + w[2] * p2[1] + w[3] * p3[1],
            ]);
        }
    }
    if !closed {
        out.push(v[n - 1]);
    }
    out
}

fn ellipse(c: P2, size: P2) -> Vec<P2> {
    // Starts at 12 o'clock and runs clockwise, like Lottie.
    const N: usize = 72;
    (0..N)
        .map(|k| {
            let th = std::f32::consts::TAU * k as f32 / N as f32;
            [
                c[0] + size[0] / 2.0 * th.sin(),
                c[1] - size[1] / 2.0 * th.cos(),
            ]
        })
        .collect()
}

/// Sub-polyline between `start` and `end` (fractions of total length). Always open.
fn trim(pts: &[P2], closed: bool, start: f32, end: f32) -> Option<Vec<P2>> {
    let mut p = pts.to_vec();
    if closed && let Some(&f) = p.first() {
        p.push(f);
    }
    let len = |a: P2, b: P2| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let total: f32 = p.windows(2).map(|w| len(w[0], w[1])).sum();
    let (s, e) = (total * start.clamp(0.0, 1.0), total * end.clamp(0.0, 1.0));
    if e - s <= 1e-4 {
        return None;
    }
    let lerp = |a: P2, b: P2, t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let mut out: Vec<P2> = Vec::new();
    let mut d0 = 0.0;
    for w in p.windows(2) {
        let l = len(w[0], w[1]);
        let d1 = d0 + l;
        if l > 0.0 && d1 > s && d0 < e {
            let t0 = (s.max(d0) - d0) / l;
            let t1 = (e.min(d1) - d0) / l;
            if out.is_empty() {
                out.push(lerp(w[0], w[1], t0));
            }
            out.push(lerp(w[0], w[1], t1));
        }
        d0 = d1;
    }
    (out.len() >= 2).then_some(out)
}

struct Cx<'a> {
    frame: f32,
    doc: &'a Lottie,
    ov: &'a Overrides,
    out: Vec<DrawOp>,
}

impl Cx<'_> {
    fn draw(&mut self, items: &[Shape], xf: Xf, alpha: f32) {
        let (frame, doc, ov) = (self.frame, self.doc, self.ov);
        let mut geo: Vec<(Vec<P2>, bool)> = Vec::new();
        for it in items {
            match it {
                Shape::Ellipse { p, s } => {
                    let (p, s) = (p.eval(frame, doc, ov), s.eval(frame, doc, ov));
                    geo.push((ellipse([p[0], p[1]], [s[0], s[1]]), true));
                }
                Shape::Rect { p, s } => {
                    let (p, s) = (p.eval(frame, doc, ov), s.eval(frame, doc, ov));
                    let (hx, hy) = (s[0] / 2.0, s[1] / 2.0);
                    geo.push((
                        vec![
                            [p[0] - hx, p[1] - hy],
                            [p[0] + hx, p[1] - hy],
                            [p[0] + hx, p[1] + hy],
                            [p[0] - hx, p[1] + hy],
                        ],
                        true,
                    ));
                }
                Shape::Path { closed, v, i, o } => {
                    geo.push((flatten_path(*closed, v, i, o), *closed))
                }
                _ => {}
            }
        }
        for it in items {
            if let Shape::Trim { s, e } = it {
                let (s, e) = (
                    s.eval(frame, doc, ov)[0] / 100.0,
                    e.eval(frame, doc, ov)[0] / 100.0,
                );
                if s <= 0.0 && e >= 1.0 {
                    continue;
                }
                geo = geo
                    .into_iter()
                    .filter_map(|(p, closed)| {
                        trim(&p, closed, s.min(e), s.max(e)).map(|t| (t, false))
                    })
                    .collect();
            }
        }

        let scale = xf.scale();
        // Items are listed top-first, so paint them back to front.
        for it in items.iter().rev() {
            match it {
                Shape::Group { items, tr } => {
                    let t = Xf::from_ks(tr, frame, doc, ov);
                    let a = (tr.o.eval(frame, doc, ov)[0] / 100.0).clamp(0.0, 1.0);
                    self.draw(items, xf.mul(t), alpha * a);
                }
                Shape::Fill { c, o } | Shape::Stroke { c, o, .. } if scale > 1e-4 => {
                    let col = c.eval(frame, doc, ov);
                    let a = alpha
                        * (o.eval(frame, doc, ov)[0] / 100.0).clamp(0.0, 1.0)
                        * col[3].clamp(0.0, 1.0);
                    if a <= 0.0 {
                        continue;
                    }
                    let paint = match it {
                        Shape::Stroke { w, .. } => {
                            let width = w.eval(frame, doc, ov)[0] * scale;
                            if width <= 0.0 {
                                continue;
                            }
                            Paint::Stroke { width }
                        }
                        _ => Paint::Fill,
                    };
                    for (p, closed) in &geo {
                        if p.len() < 2 {
                            continue;
                        }
                        self.out.push(DrawOp {
                            paint,
                            pts: p.iter().map(|&q| xf.apply(q)).collect(),
                            closed: *closed,
                            rgb: [col[0], col[1], col[2]],
                            alpha: a,
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

impl Lottie {
    pub fn parse(json: &str) -> Result<Lottie, serde_json::Error> {
        let v: Value = serde_json::from_str(json)?;
        let f = |k: &str, d: f32| v.get(k).and_then(num).unwrap_or(d);
        let layers = v
            .get("layers")
            .and_then(Value::as_array)
            .map(|ls| {
                ls.iter()
                    .map(|l| Layer {
                        ind: l.get("ind").and_then(Value::as_i64).unwrap_or(-1),
                        parent: l.get("parent").and_then(Value::as_i64),
                        name: l.get("nm").and_then(Value::as_str).unwrap_or("").to_owned(),
                        ty: l.get("ty").and_then(Value::as_i64).unwrap_or(-1),
                        ip: l.get("ip").and_then(num).unwrap_or(f32::MIN),
                        op: l.get("op").and_then(num).unwrap_or(f32::MAX),
                        ks: ks(l.get("ks")),
                        shapes: l
                            .get("shapes")
                            .and_then(Value::as_array)
                            .map(|s| shapes(s))
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let slots = v
            .get("slots")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .map(|(k, s)| (k.clone(), prop(s.get("p"), [0.0, 0.0, 0.0, 1.0])))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Lottie {
            fr: f("fr", 60.0),
            ip: f("ip", 0.0),
            op: f("op", 0.0),
            w: f("w", 0.0),
            h: f("h", 0.0),
            layers,
            slots,
        })
    }

    fn layer_xf(&self, idx: usize, frame: f32, ov: &Overrides) -> Xf {
        let mut xf = Xf::from_ks(&self.layers[idx].ks, frame, self, ov);
        let mut parent = self.layers[idx].parent;
        for _ in 0..8 {
            let Some(p) = parent else { break };
            let Some(pl) = self.layers.iter().position(|l| l.ind == p) else {
                break;
            };
            xf = Xf::from_ks(&self.layers[pl].ks, frame, self, ov).mul(xf);
            parent = self.layers[pl].parent;
        }
        xf
    }

    /// Draw operations for `frame`, back to front.
    pub fn render(&self, frame: f32, ov: &Overrides) -> Vec<DrawOp> {
        let mut cx = Cx {
            frame,
            doc: self,
            ov,
            out: Vec::new(),
        };
        for (idx, l) in self.layers.iter().enumerate().rev() {
            if l.ty != 4 || frame < l.ip || frame >= l.op || ov.hide_layers.contains(&l.name) {
                continue;
            }
            let alpha = (l.ks.o.eval(frame, self, ov)[0] / 100.0).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let xf = self.layer_xf(idx, frame, ov);
            cx.draw(&l.shapes, xf, alpha);
        }
        cx.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bbox(ops: &[DrawOp]) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in ops.iter().flat_map(|o| &o.pts) {
            b = (b.0.min(p[0]), b.1.min(p[1]), b.2.max(p[0]), b.3.max(p[1]));
        }
        b
    }

    const DOC: &str = r##"{"fr":60,"ip":0,"op":60,"w":100,"h":100,"slots":{"col":{"p":{"a":0,"k":[1,0,0,1]}}},
      "layers":[
       {"ty":4,"ind":1,"nm":"dot","ip":0,"op":60,"parent":2,"ks":{"p":{"a":0,"k":[0,0,0]}},
        "shapes":[{"ty":"gr","it":[
          {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":1,"k":[
             {"t":0,"s":[0,0],"o":{"x":[0],"y":[0]},"i":{"x":[1],"y":[1]}},
             {"t":10,"s":[100,100]}]}},
          {"ty":"fl","c":{"sid":"col"},"o":{"a":0,"k":100}},
          {"ty":"tr"}]}]},
       {"ty":3,"ind":2,"nm":"mover","ip":0,"op":60,"ks":{"p":{"a":1,"k":[
          {"t":0,"s":[10,20,0],"o":{"x":[0.5],"y":[0.5]},"i":{"x":[0.5],"y":[0.5]}},
          {"t":10,"s":[50,20,0]}]}}},
       {"ty":4,"ind":3,"nm":"line","ip":0,"op":60,"ks":{},
        "shapes":[{"ty":"gr","it":[
          {"ty":"sh","ks":{"a":0,"k":{"c":false,"v":[[0,0],[100,0]],"i":[[0,0],[0,0]],"o":[[0,0],[0,0]]}}},
          {"ty":"tm","s":{"a":0,"k":0},"e":{"a":1,"k":[{"t":0,"s":[0],"o":{"x":[0],"y":[0]},"i":{"x":[1],"y":[1]}},{"t":10,"s":[50]}]},"o":{"a":0,"k":0},"m":1},
          {"ty":"st","c":{"a":0,"k":[0,1,0,1]},"o":{"a":0,"k":50},"w":{"a":0,"k":4}},
          {"ty":"tr","s":{"a":0,"k":[200,200]}}]}]}
      ]}"##;

    #[test]
    fn linear_ease_parent_and_slot() {
        let doc = Lottie::parse(DOC).unwrap();
        let ops = doc.render(5.0, &Overrides::default());
        let dot = ops.iter().find(|o| o.paint == Paint::Fill).unwrap();
        // size 0 -> 100 linearly: radius 25 at t=5, centered on the parent's x=30
        let (x0, _, x1, _) = bbox(std::slice::from_ref(dot));
        assert!((x1 - x0 - 50.0).abs() < 0.5, "diameter {}", x1 - x0);
        assert!(((x0 + x1) / 2.0 - 30.0).abs() < 0.5);
        assert_eq!(dot.rgb, [1.0, 0.0, 0.0]);

        let mut ov = Overrides::default();
        ov.slots.insert("col".into(), [0.0, 0.0, 1.0, 1.0]);
        let blue = doc.render(5.0, &ov);
        assert_eq!(
            blue.iter().find(|o| o.paint == Paint::Fill).unwrap().rgb,
            [0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn trim_group_scale_and_alpha() {
        let doc = Lottie::parse(DOC).unwrap();
        let ops = doc.render(10.0, &Overrides::default());
        let line = ops
            .iter()
            .find(|o| matches!(o.paint, Paint::Stroke { .. }))
            .unwrap();
        // 50% of a 100-long line, group scaled x2 -> 100 long; width 4 * 2
        let (x0, _, x1, _) = bbox(std::slice::from_ref(line));
        assert!(
            (x0 - 0.0).abs() < 1e-3 && (x1 - 100.0).abs() < 1e-3,
            "{x0}..{x1}"
        );
        assert_eq!(line.paint, Paint::Stroke { width: 8.0 });
        assert!((line.alpha - 0.5).abs() < 1e-6);
        assert!(!line.closed);
    }

    #[test]
    fn back_easing_overshoots_and_hidden_layers_skip() {
        let e = [0.34, 1.56, 0.64, 1.0];
        let peak = (0..=100)
            .map(|i| bezier_y(i as f32 / 100.0, e))
            .fold(0.0f32, f32::max);
        assert!(peak > 1.05, "peak {peak}");
        assert!((bezier_y(0.0, e)).abs() < 1e-3 && (bezier_y(1.0, e) - 1.0).abs() < 1e-3);

        let doc = Lottie::parse(DOC).unwrap();
        let ov = Overrides {
            hide_layers: vec!["line".into()],
            ..Default::default()
        };
        assert!(doc.render(10.0, &ov).iter().all(|o| o.paint == Paint::Fill));
    }

    #[test]
    fn unknown_input_is_ignored_not_fatal() {
        let doc = Lottie::parse(
            r#"{"layers":[{"ty":4,"ks":{},"shapes":[{"ty":"zz"},{"ty":"gr","it":[]}]}]}"#,
        )
        .unwrap();
        assert!(doc.render(0.0, &Overrides::default()).is_empty());
        assert!(Lottie::parse("not json").is_err());
    }
}
