//! The rocket pet: a small transparent window with a Falcon 9 style rocket. It is built by a crane
//! when it first appears, idles on its pad, lifts off when a notification arrives, flies (by moving
//! its own window) to where the island will appear, hovers there, and lands back on its pad.
//! Sprites come from `assets/fx/gen.js`; with `fx` off the build / launch / landing sequences are
//! skipped and the rocket just flies.

use std::{
    f32::consts::{PI, TAU},
    sync::Arc,
    time::{Duration, Instant},
};

use async_channel::Sender;
use gpui::{
    Bounds, Context, IntoElement, MouseButton, ObjectFit, Pixels, Point, Render, Subscription,
    Task, Window, div, img, prelude::*, px, rgb,
};

use crate::{
    placement::{Input, Placer},
    sprites::{Sheet, Sprites},
};

/// Window edge in px; equals the rocket cell in `sprites.json` (checked by a test).
pub const SIZE: f32 = 216.0;

/// Critically damped spring toward the target: a ~500 px flight takes about a second.
const STIFFNESS: f32 = 40.0;
/// The way home is gentler: a banked boostback to a point above the pad, then a slow vertical descent.
const STIFFNESS_BOOSTBACK: f32 = 26.0;
const STIFFNESS_DESCENT: f32 = 14.0;
/// How far above the landing burn's start the boostback ends, px.
const APPROACH: f32 = 220.0;
const MAX_SPEED: f32 = 1500.0;
const DRAG_START: f32 = 4.0;
/// Docked at the middle of the screen this long before the finale lift-off.
const DOCK_HOLD: Duration = Duration::from_millis(1400);
const ASCEND_ACC: f32 = 1700.0;
/// Our own window moves also come back as bounds changes: ignore those for a moment.
const ECHO: Duration = Duration::from_millis(500);
const IDLE_TICK: Duration = Duration::from_millis(100);
/// The part of the window that takes clicks and drags: the rocket and its legs.
const HIT: Input = Input::Rect {
    x: 60,
    y: 15,
    w: 96,
    h: 186,
};

pub enum Evt {
    /// Landed at the spot given to `fly_to(.., announce = true)`.
    Arrived,
    /// The user dropped the pet somewhere new (top-left, logical px).
    Moved(i32, i32),
    /// Clicked (pressed and released without dragging).
    Clicked,
    /// Engines lit for a lift-off (play the rumble).
    Launched,
    /// The finale rocket has docked at the middle of the screen and is lighting up to leave.
    FinaleLaunched,
    /// The finale is over: the rocket is back on its pad.
    FinaleDone,
}

#[derive(Clone, Copy)]
enum Phase {
    Building(Instant),
    Idle,
    Launching(Instant),
    /// Flying or hovering.
    Airborne,
    Landing(Instant),
}

/// How the current flight is being flown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    /// Straight at the target, nose first.
    Direct,
    /// Heading home: nose first, turning upright as it nears the point above the pad.
    Boostback,
    /// Heading home: straight down, legs coming out.
    Descent,
    /// Straight up and off the top of the screen, accelerating.
    Ascend,
}

/// The on-fire finale: dock at the middle of the screen, then launch up and away, then come home.
#[derive(Clone, Copy)]
enum Finale {
    /// Flying to (and landing on) the pad in the middle.
    ToPad,
    /// Docked; lights up when the hold is over.
    Dock(Instant),
    Ascend,
    /// Back from above the screen, heading for the home pad.
    Return,
}

#[derive(Clone, Copy)]
struct Spots {
    exit: [f32; 2],
    home: [f32; 2],
}

#[derive(Clone, Copy)]
struct Dest {
    x: f32,
    y: f32,
    /// Send `Evt::Arrived` on arrival.
    announce: bool,
    /// Heading back to the pad (lands on arrival).
    home: bool,
    /// A pad other than the one it stands on: it has to leave this one first.
    takeoff: bool,
    /// Straight up and out of the screen.
    ascend: bool,
}

impl Dest {
    fn to(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            announce: false,
            home: false,
            takeoff: false,
            ascend: false,
        }
    }
}

/// What a new pet needs to know.
pub struct Setup {
    /// Top-left of the resting window, logical px.
    pub x: i32,
    pub y: i32,
    pub fx: bool,
    pub sprites: Arc<Sprites>,
    pub tx: Sender<Evt>,
    pub placer: Placer,
}

pub struct Pet {
    sprites: Arc<Sprites>,
    fx: bool,
    placer: Placer,
    tx: Sender<Evt>,
    phase: Phase,
    /// Next order, held until the current build / launch / landing is over.
    queued: Option<Dest>,
    dest: Option<Dest>,
    pos: [f32; 2],
    vel: [f32; 2],
    target: [f32; 2],
    flying: bool,
    run: Run,
    finale: Option<Finale>,
    spots: Option<Spots>,
    /// 0..1 progress of the descent (picks the leg state).
    descent_k: f32,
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

fn done(t0: Instant, sheet: &Sheet) -> bool {
    t0.elapsed().as_secs_f32() * sheet.layout.fps >= sheet.layout.frames as f32
}

fn frame(t0: Instant, sheet: &Sheet) -> usize {
    ((t0.elapsed().as_secs_f32() * sheet.layout.fps) as usize).min(sheet.layout.frames - 1)
}

impl Pet {
    pub fn new(setup: Setup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Setup {
            x,
            y,
            fx,
            sprites,
            tx,
            placer,
        } = setup;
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
        placer.set_input(HIT);
        let now = Instant::now();
        Self {
            sprites,
            fx,
            placer,
            tx,
            // a new pet is built by the crane; without effects it simply stands there
            phase: if fx {
                Phase::Building(now)
            } else {
                Phase::Idle
            },
            queued: None,
            dest: None,
            pos: [x as f32, y as f32],
            vel: [0.0; 2],
            target: [x as f32, y as f32],
            flying: false,
            run: Run::Direct,
            finale: None,
            spots: None,
            descent_k: 0.0,
            angle: 0.0,
            started: now,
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

    pub fn set_fx(&mut self, fx: bool) {
        self.fx = fx;
    }

    /// Fly to `(x, y)` (top-left, logical px). `announce`: send `Evt::Arrived` on landing there.
    pub fn fly_to(&mut self, x: f32, y: f32, announce: bool, cx: &mut Context<Self>) {
        if self.finale.is_some() {
            return;
        }
        self.order(
            Dest {
                announce,
                ..Dest::to(x, y)
            },
            cx,
        );
    }

    /// Fly back to the pad at `(x, y)` (top-left of the resting window) and land.
    pub fn go_home(&mut self, x: f32, y: f32, cx: &mut Context<Self>) {
        if self.finale.is_some() {
            return;
        }
        self.order(
            Dest {
                home: true,
                ..Dest::to(x, y)
            },
            cx,
        );
    }

    /// The on-fire finale, wherever the rocket is: fly to `center` (top-left of the resting window),
    /// dock there, launch up past `exit`, then come back and land on `home`.
    pub fn finale(
        &mut self,
        center: [f32; 2],
        exit: [f32; 2],
        home: [f32; 2],
        cx: &mut Context<Self>,
    ) {
        self.spots = Some(Spots { exit, home });
        self.finale = Some(Finale::ToPad);
        self.queued = None;
        let d = Dest {
            home: true,
            takeoff: true,
            ..Dest::to(center[0], center[1])
        };
        self.order(d, cx);
    }

    fn order(&mut self, d: Dest, cx: &mut Context<Self>) {
        self.order_inner(d);
        cx.notify();
    }

    fn order_inner(&mut self, d: Dest) {
        match self.phase {
            Phase::Idle if d.home && !d.takeoff => {} // already there
            Phase::Idle => self.take_off(d),
            // already on the way home: don't restart the approach
            Phase::Airborne if d.home && matches!(self.run, Run::Boostback | Run::Descent) => {}
            Phase::Airborne => self.head_to(d),
            // a build, launch or landing is never cut short
            Phase::Building(_) | Phase::Launching(_) | Phase::Landing(_) => self.queued = Some(d),
        }
    }

    fn take_off(&mut self, d: Dest) {
        self.dest = Some(d);
        if self.fx {
            self.phase = Phase::Launching(Instant::now());
            let _ = self.tx.try_send(Evt::Launched);
        } else {
            self.phase = Phase::Airborne;
            self.head_to(d);
        }
    }

    /// The landing burn starts `lift` px above the pad, so a flight home aims there.
    fn head_to(&mut self, d: Dest) {
        self.dest = Some(d);
        if d.ascend {
            self.run = Run::Ascend;
            self.target = [d.x, d.y];
        } else if d.home && self.fx {
            // aim above the pad first; the burn starts `lift` px over it
            self.run = Run::Boostback;
            self.target = [d.x, d.y - self.sprites.lift - APPROACH];
        } else {
            self.run = Run::Direct;
            self.target = [d.x, d.y];
        }
        self.flying = true;
    }

    fn on_bounds(&mut self, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        let still = matches!(self.phase, Phase::Idle | Phase::Airborne);
        let busy = self.flying
            || !still
            || self.finale.is_some()
            || self.last_cmd.is_some_and(|t| t.elapsed() < ECHO);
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

    fn command(&mut self, scale: f32) {
        self.last_cmd = Some(Instant::now());
        self.placer.move_to(
            (self.pos[0] * scale).round() as i32,
            (self.pos[1] * scale).round() as i32,
        );
    }

    /// Phase changes that depend on the clock.
    fn advance(&mut self, scale: f32) {
        let sp = Arc::clone(&self.sprites);
        match self.phase {
            Phase::Building(t0) if done(t0, &sp.construct) => self.settle(),
            Phase::Landing(t0) if done(t0, &sp.land) => self.settle(),
            Phase::Launching(t0) if done(t0, &sp.launch) => {
                // the sheet's last frame has the rocket `lift` px above the pad: carry on from there
                self.pos[1] -= sp.lift;
                self.command(scale);
                self.started = Instant::now();
                self.phase = Phase::Airborne;
                // the latest order wins (a notification may have been dismissed while it lifted off)
                if let Some(d) = self.queued.take().or(self.dest) {
                    self.head_to(d);
                }
            }
            Phase::Idle => {
                if let Some(Finale::Dock(t0)) = self.finale
                    && t0.elapsed() >= DOCK_HOLD
                    && let Some(sp) = self.spots
                {
                    // docked long enough: light up and go
                    self.finale = Some(Finale::Ascend);
                    let _ = self.tx.try_send(Evt::FinaleLaunched);
                    self.take_off(Dest {
                        ascend: true,
                        ..Dest::to(sp.exit[0], sp.exit[1])
                    });
                }
            }
            _ => {}
        }
    }

    /// On the pad again: the finale moves on from here.
    fn landed(&mut self) {
        match self.finale {
            Some(Finale::ToPad) => self.finale = Some(Finale::Dock(Instant::now())),
            Some(Finale::Return) => {
                self.finale = None;
                let _ = self.tx.try_send(Evt::FinaleDone);
            }
            _ => {}
        }
    }

    fn settle(&mut self) {
        self.phase = Phase::Idle;
        self.started = Instant::now();
        self.landed();
        if let Some(d) = self.queued.take()
            && (!d.home || d.takeoff)
        {
            self.take_off(d);
        }
    }

    /// Advance the flight by `dt`; returns whether the rocket is turning or moving.
    fn step(&mut self, dt: f32, scale: f32) -> bool {
        let mut moving = false;
        let was_flying = self.flying;
        if self.flying && self.run == Run::Ascend {
            // no spring: it just keeps accelerating until it is off the top of the screen
            self.vel[1] -= ASCEND_ACC * dt;
            self.vel[0] *= 1.0 - (dt * 6.0).min(1.0);
            for i in 0..2 {
                self.pos[i] += self.vel[i] * dt;
            }
            self.angle = wrap(self.angle - self.angle * (dt * 10.0).min(1.0));
            if self.pos[1] <= self.target[1] {
                self.flying = false;
                self.run = Run::Direct;
                self.vel = [0.0; 2];
                self.dest = None;
                if let Some(sp) = self.spots {
                    // back in from above, down onto the home pad
                    self.finale = Some(Finale::Return);
                    self.order_inner(Dest {
                        home: true,
                        ..Dest::to(sp.home[0], sp.home[1])
                    });
                }
            }
            self.command(scale);
            return true;
        }
        if self.flying {
            let d = [self.target[0] - self.pos[0], self.target[1] - self.pos[1]];
            let stiffness = match self.run {
                Run::Direct | Run::Ascend => STIFFNESS,
                Run::Boostback => STIFFNESS_BOOSTBACK,
                Run::Descent => STIFFNESS_DESCENT,
            };
            let damping = 2.0 * stiffness.sqrt();
            // semi-implicit Euler in small steps keeps the spring stable at low frame rates
            let n = (dt / (1.0 / 240.0)).ceil().max(1.0) as u32;
            let h = dt / n as f32;
            for _ in 0..n {
                for i in 0..2 {
                    let a = stiffness * (self.target[i] - self.pos[i]) - damping * self.vel[i];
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
            // nose toward where it is going; upright for the final approach and the descent
            let want = if self.run == Run::Descent || (self.run == Run::Boostback && dist < 200.0) {
                0.0
            } else if speed > 25.0 {
                self.vel[0].atan2(-self.vel[1])
            } else if dist > 20.0 {
                d[0].atan2(-d[1])
            } else {
                0.0
            };
            self.angle = wrap(self.angle + wrap(want - self.angle) * (dt * 10.0).min(1.0));
            if self.run == Run::Boostback && dist < 12.0 {
                // over the pad: now straight down
                self.run = Run::Descent;
                if let Some(d) = self.dest {
                    self.target = [d.x, d.y - self.sprites.lift];
                }
            }
            self.descent_k = if self.run == Run::Descent {
                (1.0 - dist / APPROACH).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let settled = dist < 1.5 && speed < 15.0;
            let touched = self.run == Run::Descent && dist < 3.0 && speed < 30.0;
            if settled || touched {
                self.pos = self.target;
                self.vel = [0.0; 2];
                self.flying = false;
                self.run = Run::Direct;
                if let Some(d) = self.dest.take() {
                    if d.announce {
                        let _ = self.tx.try_send(Evt::Arrived);
                    }
                    if d.home {
                        self.angle = 0.0;
                        if self.fx {
                            // the landing sheet starts `lift` px lower in its cell than the flight sheet
                            self.pos[1] += self.sprites.lift;
                            self.phase = Phase::Landing(Instant::now());
                        } else {
                            self.phase = Phase::Idle;
                            self.started = Instant::now();
                            self.landed();
                        }
                    } else {
                        // hovering at the island
                        self.dest = None;
                    }
                }
            }
            moving = true;
        } else if matches!(self.phase, Phase::Airborne) {
            // hovering: stay upright
            self.angle = wrap(self.angle - self.angle * (dt * 10.0).min(1.0));
            if self.angle.abs() < 0.01 {
                self.angle = 0.0;
            } else {
                moving = true;
            }
        }
        if was_flying {
            self.command(scale);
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
        let scale = window.scale_factor();
        self.advance(scale);
        let moving = self.step(dt, scale);
        if moving || !matches!(self.phase, Phase::Idle | Phase::Airborne) {
            window.request_animation_frame();
        } else {
            self.last_frame = None;
        }

        let sp = Arc::clone(&self.sprites);
        let t = self.started.elapsed().as_secs_f32();
        let mut bob = 0.0;
        let (sheet, idx) = match self.phase {
            Phase::Building(t0) => (&sp.construct, frame(t0, &sp.construct)),
            Phase::Launching(t0) => (&sp.launch, frame(t0, &sp.launch)),
            Phase::Landing(t0) => (&sp.land, frame(t0, &sp.land)),
            Phase::Idle => (
                &sp.idle,
                (t * sp.idle.layout.fps) as usize % sp.idle.layout.frames,
            ),
            Phase::Airborne => {
                if !self.flying {
                    bob = 3.0 * (t * 2.6).sin();
                }
                if self.flying && self.run == Run::Descent {
                    // coming down: legs folded, half out, out as it nears the pad
                    let legs = match self.descent_k {
                        k if k < 0.3 => 0,
                        k if k < 0.6 => 1,
                        _ => 2,
                    };
                    let col = (t * sp.descent.layout.fps) as usize % 3;
                    (&sp.descent, legs * 3 + col)
                } else {
                    // nearest of the pre-rotated headings; the thrust frame cycles with time
                    let col = ((self.angle.rem_euclid(TAU) / TAU * sp.headings as f32).round()
                        as usize)
                        % sp.headings;
                    let row = (t * sp.flight.layout.fps) as usize % 3;
                    (&sp.flight, row * sp.headings + col)
                }
            }
        };
        let (ox, oy) = sheet.origin(idx);
        let (sw, sh) = sheet.size();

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
                img(sheet.image.clone())
                    .absolute()
                    .left(px(-ox))
                    .top(px(-oy + bob))
                    .w(px(sw))
                    .h(px(sh))
                    .object_fit(ObjectFit::Fill),
            )
            .children((self.unread > 0).then(|| {
                div()
                    .absolute()
                    .top(px(33.0))
                    .right(px(60.0))
                    .size(px(16.0))
                    .rounded_full()
                    .bg(rgb(0xE8454B))
                    .border_2()
                    .border_color(rgb(0xFFFFFF))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_matches_the_sprite_cell() {
        assert_eq!(Sprites::load().idle.layout.cell, SIZE);
    }

    #[test]
    fn heading_wraps_the_short_way() {
        assert!((wrap(3.0 * PI) - PI).abs() < 1e-4 || (wrap(3.0 * PI) + PI).abs() < 1e-4);
        assert!((wrap(0.2 - TAU + 0.1) - 0.3).abs() < 1e-4);
    }
}
