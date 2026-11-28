//! "On fire" mode: when notifications pour in, a click-through window covers the screen with a wall
//! of fire along the bottom and explosions popping up everywhere. Sprites by `assets/fx/gen.js`.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use async_channel::Sender;
use gpui::{Context, IntoElement, ObjectFit, Render, Window, div, img, prelude::*, px, rgba};

use crate::sprites::{Sheet, Sprites};

/// How long it burns after the last trigger.
pub const BURN: Duration = Duration::from_millis(3500);
/// A burst can keep it going, but never longer than this in total.
const MAX_TOTAL: Duration = Duration::from_secs(25);
const RAMP_UP: f32 = 0.9;
const RAMP_DOWN: f32 = 0.8;
const MAX_BLASTS: usize = 14;

pub enum Evt {
    /// A new explosion went off (play the sound).
    Boom,
    /// The effect is over and its window has been closed.
    Done,
}

struct Blast {
    x: f32,
    y: f32,
    kind: usize,
    t0: Instant,
}

pub struct FireFx {
    sprites: Arc<Sprites>,
    tx: Sender<Evt>,
    size: (f32, f32),
    started: Instant,
    until: Instant,
    ending: Option<Instant>,
    blasts: Vec<Blast>,
    last_spawn: Instant,
    seed: u32,
}

impl FireFx {
    pub fn new(sprites: Arc<Sprites>, tx: Sender<Evt>, size: (f32, f32), seed: u32) -> Self {
        let now = Instant::now();
        Self {
            sprites,
            tx,
            size,
            started: now,
            until: now + BURN,
            ending: None,
            blasts: Vec::new(),
            last_spawn: now,
            seed: seed | 1,
        }
    }

    /// More notifications arrived: keep burning.
    pub fn extend(&mut self) {
        self.set_burn(BURN);
    }

    /// Burn for at least `d` more (never shortening what is already scheduled).
    pub fn set_burn(&mut self, d: Duration) {
        if self.ending.is_none() {
            self.until = self
                .until
                .max((Instant::now() + d).min(self.started + MAX_TOTAL));
        }
    }

    /// Wind down: stop `d` from now even if a longer burn was scheduled.
    pub fn burn_down(&mut self, d: Duration) {
        if self.ending.is_none() {
            self.until = (Instant::now() + d).min(self.until);
        }
    }

    fn rand(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }

    /// 0..1 strength of the flames and flash: ramps up, burns, dies down.
    fn intensity(&self, now: Instant) -> f32 {
        let up = (now.duration_since(self.started).as_secs_f32() / RAMP_UP).min(1.0);
        let down = self.ending.map_or(1.0, |e| {
            1.0 - (now.duration_since(e).as_secs_f32() / RAMP_DOWN).min(1.0)
        });
        up * up * (3.0 - 2.0 * up) * down
    }
}

fn frame(t0: Instant, sheet: &Sheet, per_row: bool) -> usize {
    let f = (t0.elapsed().as_secs_f32() * sheet.layout.fps) as usize;
    if per_row {
        f.min(sheet.layout.cols - 1)
    } else {
        f
    }
}

impl Render for FireFx {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if now >= self.until && self.ending.is_none() {
            self.ending = Some(now);
        }
        if let Some(e) = self.ending
            && now.duration_since(e).as_secs_f32() >= RAMP_DOWN
            && self.blasts.is_empty()
        {
            let _ = self.tx.try_send(Evt::Done);
            window.remove_window();
            return div();
        }

        // new explosions while it burns
        let per_row = self.sprites.explosion.layout.cols;
        let life = per_row as f32 / self.sprites.explosion.layout.fps;
        self.blasts
            .retain(|b| now.duration_since(b.t0).as_secs_f32() < life);
        let gap = Duration::from_millis(90 + (self.rand() * 130.0) as u64);
        if self.ending.is_none()
            && now.duration_since(self.last_spawn) >= gap
            && self.blasts.len() < MAX_BLASTS
        {
            let cell = self.sprites.explosion.layout.cell;
            let (w, h) = self.size;
            let (rx, ry, rk) = (self.rand(), self.rand(), self.rand());
            self.blasts.push(Blast {
                x: rx * (w - cell).max(1.0),
                // mostly the lower two thirds, where the fire is
                y: (0.15 + ry * 0.85) * (h - cell).max(1.0),
                kind: ((rk * 3.0) as usize).min(2),
                t0: now,
            });
            self.last_spawn = now;
            let _ = self.tx.try_send(Evt::Boom);
        }
        window.request_animation_frame();

        let k = self.intensity(now);
        let t = now.duration_since(self.started).as_secs_f32();

        // flash at the start
        let flash = ((0.28 * (-t * 3.2).exp()) * 255.0) as u32;
        let flash_layer = div()
            .absolute()
            .size_full()
            .bg(rgba(0xFF8C2800 | flash.min(255)));

        // the wall of fire: tiles along the bottom, each on its own frame
        let fire = &self.sprites.fire;
        let (tw, th) = (fire.layout.cell, fire.layout.cell_h);
        let (sw, sh) = fire.size();
        let tiles = (self.size.0 / tw).ceil() as usize + 1;
        let base = (t * fire.layout.fps) as usize;
        let wall = div()
            .absolute()
            .bottom_0()
            .left_0()
            .w(px(self.size.0))
            .h(px(th * k))
            .overflow_hidden()
            .children((0..tiles).map(|i| {
                let (ox, oy) = fire.origin((base + i * 3) % fire.layout.frames);
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(i as f32 * tw))
                    .w(px(tw))
                    .h(px(th))
                    .overflow_hidden()
                    .child(
                        img(fire.image.clone())
                            .absolute()
                            .left(px(-ox))
                            .top(px(-oy))
                            .w(px(sw))
                            .h(px(sh))
                            .object_fit(ObjectFit::Fill),
                    )
            }));

        let ex = &self.sprites.explosion;
        let (ew, eh) = ex.size();
        let cell = ex.layout.cell;
        let blasts = self.blasts.iter().map(|b| {
            let (ox, oy) = ex.origin(b.kind * per_row + frame(b.t0, ex, true));
            div()
                .absolute()
                .left(px(b.x))
                .top(px(b.y))
                .w(px(cell))
                .h(px(ex.layout.cell_h))
                .overflow_hidden()
                .child(
                    img(ex.image.clone())
                        .absolute()
                        .left(px(-ox))
                        .top(px(-oy))
                        .w(px(ew))
                        .h(px(eh))
                        .object_fit(ObjectFit::Fill),
                )
        });

        div()
            .size_full()
            .relative()
            .child(flash_layer)
            .child(wall)
            .children(blasts)
    }
}
