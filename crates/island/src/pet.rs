//! The rocket pet: a small transparent window that idles on the desktop, can be dragged, and
//! flies (by moving its own window) to where the island will appear. The art is the atlas made by
//! `assets/pet/gen_pet.py`: 16 headings x 4 states (idle 0/1, fly 0/1), `CELL` px per cell.

use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
    time::{Duration, Instant},
};

use async_channel::Sender;
use gpui::{
    Bounds, Context, Image, ImageFormat, IntoElement, MouseButton, ObjectFit, Pixels, Point,
    Render, Subscription, Task, Window, div, img, prelude::*, px, rgb,
};

use crate::placement::{Input, Placer};

pub const SIZE: f32 = 96.0;
const ANGLES: usize = 16;
const ROWS: usize = 4;
const ATLAS_PNG: &[u8] = include_bytes!("../assets/pet.png");

/// Critically damped spring toward the target: a ~500 px flight takes about a second.
const STIFFNESS: f32 = 40.0;
const MAX_SPEED: f32 = 1500.0;
/// Below this the rocket sits upright with a small flame; above it flies nose-first.
const FLY_SPEED: f32 = 60.0;
const DRAG_START: f32 = 4.0;
/// Our own window moves also come back as bounds changes: ignore those for a moment.
const ECHO: Duration = Duration::from_millis(500);
const IDLE_TICK: Duration = Duration::from_millis(150);

pub enum Evt {
    /// Landed at the spot given to `fly_to(.., announce = true)`.
    Arrived,
    /// The user dropped the pet somewhere new (top-left, logical px).
    Moved(i32, i32),
    /// Clicked (pressed and released without dragging).
    Clicked,
}

pub struct Pet {
    atlas: Arc<Image>,
    placer: Placer,
    tx: Sender<Evt>,
    pos: [f32; 2],
    vel: [f32; 2],
    target: [f32; 2],
    /// A flight is under way; announce the landing when `announce`.
    flying: bool,
    announce: bool,
    angle: f32,
    started: Instant,
    last_frame: Option<Instant>,
    last_cmd: Option<Instant>,
    unread: usize,
    press: Option<Point<Pixels>>,
    moved_task: Option<Task<()>>,
    _bounds_sub: Subscription,
    _idle: Task<()>,
}

fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

impl Pet {
    pub fn new(
        x: i32,
        y: i32,
        tx: Sender<Evt>,
        placer: Placer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe_window_bounds(window, |this, window, cx| {
            this.on_bounds(window.bounds(), cx)
        });
        let idle = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        placer.set_input(Input::Full);
        Self {
            atlas: Arc::new(Image::from_bytes(ImageFormat::Png, ATLAS_PNG.to_vec())),
            placer,
            tx,
            pos: [x as f32, y as f32],
            vel: [0.0; 2],
            target: [x as f32, y as f32],
            flying: false,
            announce: false,
            angle: 0.0,
            started: Instant::now(),
            last_frame: None,
            last_cmd: None,
            unread: 0,
            press: None,
            moved_task: None,
            _bounds_sub: sub,
            _idle: idle,
        }
    }

    pub fn set_unread(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.unread != n {
            self.unread = n;
            cx.notify();
        }
    }

    /// Fly to `(x, y)` (top-left, logical px). `announce`: send `Evt::Arrived` on landing.
    pub fn fly_to(&mut self, x: f32, y: f32, announce: bool, cx: &mut Context<Self>) {
        self.target = [x, y];
        self.flying = true;
        self.announce = announce;
        cx.notify();
    }

    fn on_bounds(&mut self, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let busy = self.flying || self.last_cmd.is_some_and(|t| t.elapsed() < ECHO);
        if busy {
            return;
        }
        let (x, y) = (f32::from(b.origin.x), f32::from(b.origin.y));
        if (x - self.pos[0]).abs() < 1.0 && (y - self.pos[1]).abs() < 1.0 {
            return;
        }
        // The user moved us (window-manager drag): follow, and report where it ended after a pause.
        self.pos = [x, y];
        self.target = [x, y];
        let tx = self.tx.clone();
        self.moved_task = Some(cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = tx.try_send(Evt::Moved(x.round() as i32, y.round() as i32));
        }));
    }

    /// Advance the flight by `dt`; returns whether the rocket is moving.
    fn step(&mut self, dt: f32, scale: f32) -> bool {
        let mut moving = false;
        let was_flying = self.flying;
        if self.flying {
            let d = [self.target[0] - self.pos[0], self.target[1] - self.pos[1]];
            let damping = 2.0 * STIFFNESS.sqrt();
            // semi-implicit Euler in small steps keeps the spring stable at low frame rates
            let n = (dt / (1.0 / 240.0)).ceil().max(1.0) as u32;
            let h = dt / n as f32;
            for _ in 0..n {
                for i in 0..2 {
                    let a = STIFFNESS * (self.target[i] - self.pos[i]) - damping * self.vel[i];
                    self.vel[i] += a * h;
                }
                let speed = self.vel[0].hypot(self.vel[1]);
                if speed > MAX_SPEED {
                    self.vel = [
                        self.vel[0] / speed * MAX_SPEED,
                        self.vel[1] / speed * MAX_SPEED,
                    ];
                }
                for i in 0..2 {
                    self.pos[i] += self.vel[i] * h;
                }
            }
            let speed = self.vel[0].hypot(self.vel[1]);
            let dist = (self.target[0] - self.pos[0]).hypot(self.target[1] - self.pos[1]);
            let want = if speed > 25.0 {
                self.vel[0].atan2(-self.vel[1])
            } else if dist > 20.0 {
                d[0].atan2(-d[1])
            } else {
                0.0
            };
            self.angle = wrap(self.angle + wrap(want - self.angle) * (dt * 10.0).min(1.0));
            if dist < 1.5 && speed < 15.0 {
                self.pos = self.target;
                self.vel = [0.0; 2];
                self.flying = false;
                if std::mem::take(&mut self.announce) {
                    let _ = self.tx.try_send(Evt::Arrived);
                }
            }
            moving = true;
        } else {
            self.angle = wrap(self.angle - self.angle * (dt * 10.0).min(1.0));
            if self.angle.abs() < 0.01 {
                self.angle = 0.0;
            } else {
                moving = true;
            }
        }
        if was_flying {
            self.last_cmd = Some(Instant::now());
            self.placer.move_to(
                (self.pos[0] * scale).round() as i32,
                (self.pos[1] * scale).round() as i32,
            );
        }
        moving
    }
}

impl Render for Pet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32())
            .min(1.0 / 20.0);
        self.last_frame = Some(now);
        let moving = self.step(dt, window.scale_factor());
        if self.flying || moving {
            window.request_animation_frame();
        } else {
            self.last_frame = None;
        }

        let t = self.started.elapsed().as_secs_f32();
        let speed = self.vel[0].hypot(self.vel[1]);
        let fast = self.flying && speed > FLY_SPEED;
        let flicker = (t / if fast { 0.07 } else { 0.15 }) as usize % 2;
        let row = if fast { 2 + flicker } else { flicker };
        // nearest of the 16 pre-rotated headings
        let col = ((self.angle.rem_euclid(TAU) / TAU * ANGLES as f32).round() as usize) % ANGLES;
        let bob = if self.flying {
            0.0
        } else {
            2.0 * (t * 2.6).sin()
        };

        div()
            .id("pet")
            .relative()
            .size(px(SIZE))
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, _| this.press = Some(ev.position)),
            )
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, _| {
                if let Some(p) = this.press {
                    let d = ev.position - p;
                    if f32::from(d.x).hypot(f32::from(d.y)) > DRAG_START {
                        this.press = None;
                        window.start_window_move();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseUpEvent, _, _| {
                    if this.press.take().is_some() {
                        let _ = this.tx.try_send(Evt::Clicked);
                    }
                }),
            )
            .child(
                img(self.atlas.clone())
                    .absolute()
                    .left(px(-(col as f32) * SIZE))
                    .top(px(-(row as f32) * SIZE + bob))
                    .w(px(ANGLES as f32 * SIZE))
                    .h(px(ROWS as f32 * SIZE))
                    .object_fit(ObjectFit::Fill),
            )
            .children((self.unread > 0).then(|| {
                div()
                    .absolute()
                    .top(px(14.0))
                    .right(px(24.0))
                    .size(px(13.0))
                    .rounded_full()
                    .bg(rgb(0xE8454B))
                    .border_2()
                    .border_color(rgb(0xFFFFFF))
            }))
    }
}
