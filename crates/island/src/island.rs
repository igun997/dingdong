use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use async_channel::Sender;
use dingdong_core::{Event, Source};
use gpui::{
    AppContext, Bounds, ClickEvent, Context, FontWeight, IntoElement, Pixels, Render, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowKind,
    WindowOptions, div, point, prelude::*, px, rgb, rgba, size,
};

use crate::{
    feed::{self, Msg, RECENT},
    fx::{self, FireFx},
    icon::{self, Icons},
    pet::{self, Evt as PetEvt, Pet},
    placement::{Input, Placer},
    settings::{Settings, Standby},
    sound::{Fx as SoundFx, Sounds},
    spring::Spring,
    sprites::Sprites,
    tray::{self, Cmd, Item, Tray},
};

pub const WIN_W: f32 = 440.0;
/// Tall enough for the notification list; the window is click-through outside the pill.
pub const WIN_H: f32 = 300.0;
pub const TOP_MARGIN: f32 = 8.0;

const IDLE_W: f32 = 84.0;
const IDLE_H: f32 = 30.0;
const EXP_W: f32 = 400.0;
const EXP_H: f32 = 76.0;
const EXP_RADIUS: f32 = 28.0;
const LIST_RADIUS: f32 = 22.0;
/// The list shows at most this many rows (the rest is a "+N more" line), so it never overflows.
const MAX_ROWS: usize = 5;
const ROW_H: f32 = 46.0;
const HEAD_H: f32 = 36.0;
const FOOT_H: f32 = 26.0;
const QUEUE_CAP: usize = 20;
/// Room kept free at the bottom of the screen for a panel.
const PANEL_ROOM: f32 = 44.0;

const SHOW_FOR: Duration = Duration::from_secs(6);
const HOVER_LINGER: Duration = Duration::from_millis(1500);
/// Pointer must rest on a card this long to dismiss it (a fly-by across the top of the screen should not).
const HOVER_DISMISS: Duration = Duration::from_millis(300);
/// Lets the card spring open a little before the icon starts moving.
const ICON_DELAY: Duration = Duration::from_millis(180);
const ICON_SIZE: f32 = 56.0;
/// If the pet never lands, show the notification anyway.
const LANDING_TIMEOUT: Duration = Duration::from_millis(2500);
const MIN_SOUND_GAP: Duration = Duration::from_millis(1500);
const SETTINGS_POLL: Duration = Duration::from_secs(2);
/// This many notifications within `BURST_WINDOW` set the screen on fire.
const BURST_N: usize = 6;
const BURST_WINDOW: Duration = Duration::from_secs(5);
const MIN_BOOM_GAP: Duration = Duration::from_millis(280);
/// The fire keeps burning this long while the rocket docks in the middle of the screen.
const FINALE_BURN: Duration = Duration::from_secs(16);
/// ...and winds down this long after it lifts off.
const AFTER_LIFTOFF: Duration = Duration::from_secs(3);

/// A notification waiting to be shown.
struct Shown {
    ev: Event,
    sound: bool,
    /// Opened from the tray or the pet: stays until the pointer has been on it and left.
    peek: bool,
}

pub struct Island {
    api: String,
    settings: Settings,
    screen: Bounds<Pixels>,
    /// Newest first.
    recent: Vec<Event>,
    current: Option<Event>,
    /// Notifications on screen right now, newest first; two or more are shown as a list.
    queue: Vec<Event>,
    pending: Option<Shown>,
    /// Events that arrived while the pet was still flying in.
    held: Vec<Event>,
    pending_task: Option<Task<()>>,
    unread: usize,
    expanded: bool,
    peek: bool,
    /// 0 = hidden, 1 = idle pill visible.
    show: Spring,
    /// 0 = idle pill, 1 = expanded card. Underdamped: overshoots like the iOS island.
    expand: Spring,
    /// Height of the expanded pill: one card, or the list.
    exp_h: Spring,
    last_frame: Option<Instant>,
    collapse_task: Option<Task<()>>,
    hover_task: Option<Task<()>>,
    icons: Icons,
    /// When the icon animation starts (may be in the future); `None` = resting on its last frame.
    icon_start: Option<Instant>,
    tray: Option<Tray>,
    sounds: Option<Sounds>,
    last_sound: Option<Instant>,
    placer: Placer,
    scale: f32,
    input_state: Input,
    sprites: Arc<Sprites>,
    pet: Option<WindowHandle<Pet>>,
    pet_tx: Sender<PetEvt>,
    /// One overlay per display: the fire covers every screen, wherever the pet and island are.
    fire: Vec<WindowHandle<FireFx>>,
    fire_left: usize,
    /// The rocket is busy with the on-fire finale (dock in the middle, launch, return).
    finale_active: bool,
    fx_tx: Sender<fx::Evt>,
    burst: VecDeque<Instant>,
    last_boom: Option<Instant>,
    _tasks: Vec<Task<()>>,
}

fn source_color(s: Source) -> u32 {
    match s {
        Source::Github => 0xA371F7,
        Source::Gitlab => 0xFC6D26,
        Source::Jira => 0x2684FF,
    }
}

fn source_label(s: Source) -> &'static str {
    match s {
        Source::Github => "GitHub",
        Source::Gitlab => "GitLab",
        Source::Jira => "Jira",
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

impl Island {
    pub fn new(api: String, placer: Placer, scale: f32, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let screen = cx.primary_display().map_or_else(
            || Bounds::new(point(px(0.0), px(0.0)), size(px(1366.0), px(768.0))),
            |d| d.bounds(),
        );

        let rx = feed::spawn(api.clone());
        let feed_task = cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                if this.update(cx, |s, cx| s.on_msg(msg, cx)).is_err() {
                    break;
                }
            }
        });

        let icons = Icons::load();
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let tray = if std::env::var("DINGDONG_TRAY").is_ok_and(|v| v == "0") {
            None
        } else {
            Tray::spawn(cmd_tx, &icons)
        };
        let tray_task = cx.spawn(async move |this, cx| {
            while let Ok(c) = cmd_rx.recv().await {
                if this.update(cx, |s, cx| s.on_tray(c, cx)).is_err() {
                    break;
                }
            }
        });

        let (pet_tx, pet_rx) = async_channel::unbounded();
        let pet_task = cx.spawn(async move |this, cx| {
            while let Ok(e) = pet_rx.recv().await {
                if this.update(cx, |s, cx| s.on_pet(e, cx)).is_err() {
                    break;
                }
            }
        });

        let (fx_tx, fx_rx) = async_channel::unbounded();
        let fx_task = cx.spawn(async move |this, cx| {
            while let Ok(e) = fx_rx.recv().await {
                if this.update(cx, |s, cx| s.on_fx(e, cx)).is_err() {
                    break;
                }
            }
        });

        // Settings can also be changed from the command line (`dingdong-island set ...`).
        let reload_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SETTINGS_POLL).await;
                if this.update(cx, |s, cx| s.reload_settings(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            api,
            settings,
            screen,
            recent: Vec::new(),
            current: None,
            queue: Vec::new(),
            pending: None,
            held: Vec::new(),
            pending_task: None,
            unread: 0,
            expanded: false,
            peek: false,
            show: Spring::new(0.0, 420.0, 0.8),
            expand: Spring::new(0.0, 360.0, 0.62),
            exp_h: Spring::new(EXP_H, 300.0, 0.85),
            last_frame: None,
            collapse_task: None,
            hover_task: None,
            icons,
            icon_start: None,
            tray,
            sounds: Sounds::new(),
            last_sound: None,
            placer,
            scale,
            input_state: Input::Full,
            sprites: Arc::new(Sprites::load()),
            pet: None,
            pet_tx,
            fire: Vec::new(),
            fire_left: 0,
            finale_active: false,
            fx_tx,
            burst: VecDeque::new(),
            last_boom: None,
            _tasks: vec![feed_task, tray_task, pet_task, fx_task, reload_task],
        }
    }

    /// Called once the window exists: click-through while hidden, pet out if that is the standby.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.update_input();
        if self.settings.standby == Standby::Pet {
            self.open_pet(cx);
        }
        self.sync_tray();
    }

    // ---- pet ------------------------------------------------------------------

    fn home(&self) -> (i32, i32) {
        let s = &self.screen;
        let (sx, sy) = (f32::from(s.origin.x), f32::from(s.origin.y));
        let (sw, sh) = (f32::from(s.size.width), f32::from(s.size.height));
        let (x, y) = match (self.settings.pet_x, self.settings.pet_y) {
            (Some(x), Some(y)) => (x as f32, y as f32),
            _ => (sx + sw - pet::SIZE - 24.0, sy + sh - pet::SIZE - 72.0),
        };
        // keep it fully on screen and clear of a bottom panel, whatever was saved
        (
            x.clamp(sx, (sx + sw - pet::SIZE).max(sx)) as i32,
            y.clamp(sy, (sy + sh - pet::SIZE - PANEL_ROOM).max(sy)) as i32,
        )
    }

    /// Beside the left edge of the card, where the island will appear.
    fn dock(&self) -> (f32, f32) {
        let s = &self.screen;
        let card_left = f32::from(s.origin.x) + (f32::from(s.size.width) - EXP_W) / 2.0;
        (
            (card_left - pet::SIZE - 6.0).max(f32::from(s.origin.x) + 4.0),
            (f32::from(s.origin.y) + TOP_MARGIN + (EXP_H - pet::SIZE) / 2.0)
                .max(f32::from(s.origin.y)),
        )
    }

    fn open_pet(&mut self, cx: &mut Context<Self>) {
        if self.pet.is_some() {
            return;
        }
        let (x, y) = self.home();
        let tx = self.pet_tx.clone();
        let sprites = Arc::clone(&self.sprites);
        let fx = self.settings.rocket_fx;
        let bounds = Bounds::new(
            point(px(x as f32), px(y as f32)),
            size(px(pet::SIZE), px(pet::SIZE)),
        );
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                focus: false,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Client),
                app_id: Some("dingdong-pet".into()),
                ..Default::default()
            },
            move |window, cx| {
                let s = window.scale_factor();
                let placer =
                    Placer::start("dingdong-pet", (x as f32 * s) as i32, (y as f32 * s) as i32);
                cx.new(|cx| {
                    Pet::new(
                        pet::Setup {
                            x,
                            y,
                            fx,
                            sprites,
                            tx,
                            placer,
                        },
                        window,
                        cx,
                    )
                })
            },
        );
        match opened {
            Ok(h) => {
                let n = self.unread;
                let _ = h.update(cx, |p, _, cx| p.set_unread(n, cx));
                self.pet = Some(h);
            }
            Err(e) => eprintln!("dingdong-island: cannot open the pet window: {e}"),
        }
    }

    fn close_pet(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = self.pet.take() {
            let _ = h.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn pet_fly(&self, to: (f32, f32), announce: bool, cx: &mut Context<Self>) {
        if let Some(h) = &self.pet {
            let _ = h.update(cx, |p, _, cx| p.fly_to(to.0, to.1, announce, cx));
        }
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_none() {
            let (x, y) = self.home();
            if let Some(h) = &self.pet {
                let _ = h.update(cx, |p, _, cx| p.go_home(x as f32, y as f32, cx));
            }
        }
    }

    fn on_pet(&mut self, e: PetEvt, cx: &mut Context<Self>) {
        match e {
            PetEvt::Arrived => {
                self.pending_task = None;
                if let Some(s) = self.pending.take() {
                    self.show_card(s, cx);
                }
            }
            PetEvt::Moved(x, y) => {
                self.settings.pet_x = Some(x);
                self.settings.pet_y = Some(y);
                self.settings.save();
            }
            PetEvt::Clicked => self.on_tray(Cmd::Peek, cx),
            PetEvt::Launched => self.play_effect(SoundFx::Launch),
            PetEvt::FinaleLaunched => {
                for h in &self.fire {
                    let _ = h.update(cx, |f, _, _| f.burn_down(AFTER_LIFTOFF));
                }
            }
            PetEvt::FinaleDone => self.finale_active = false,
        }
    }

    fn play_effect(&mut self, k: SoundFx) {
        if self.settings.muted {
            return;
        }
        if k == SoundFx::Boom {
            if self.last_boom.is_some_and(|t| t.elapsed() < MIN_BOOM_GAP) {
                return;
            }
            self.last_boom = Some(Instant::now());
        }
        if let Some(s) = &self.sounds {
            s.play_fx(k);
        }
    }

    // ---- on fire ----------------------------------------------------------------

    fn on_fx(&mut self, e: fx::Evt, _cx: &mut Context<Self>) {
        match e {
            fx::Evt::Boom => self.play_effect(SoundFx::Boom),
            fx::Evt::Done => {
                self.fire_left = self.fire_left.saturating_sub(1);
                if self.fire_left == 0 {
                    self.fire.clear();
                }
            }
        }
    }

    /// A burst of notifications sets the screen on fire; while it goes on, it keeps burning.
    fn note_burst(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.burst.push_back(now);
        while self
            .burst
            .front()
            .is_some_and(|t| now.duration_since(*t) > BURST_WINDOW)
        {
            self.burst.pop_front();
        }
        if !self.settings.fire {
            return;
        }
        if !self.fire.is_empty() {
            for h in &self.fire {
                let _ = h.update(cx, |f, _, _| f.extend());
            }
        } else if self.burst.len() >= BURST_N {
            self.start_fire(cx);
        }
    }

    /// Open a click-through overlay over every display.
    fn start_fire(&mut self, cx: &mut Context<Self>) {
        let screens: Vec<Bounds<Pixels>> = cx.displays().iter().map(|d| d.bounds()).collect();
        let screens = if screens.is_empty() {
            vec![self.screen]
        } else {
            screens
        };
        for (n, screen) in screens.into_iter().enumerate() {
            let sprites = Arc::clone(&self.sprites);
            let tx = self.fx_tx.clone();
            let (x, y) = (f32::from(screen.origin.x), f32::from(screen.origin.y));
            let dims = (f32::from(screen.size.width), f32::from(screen.size.height));
            // one class per display, so each placer finds its own window
            let class = format!("dingdong-fx-{n}");
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(screen)),
                    titlebar: None,
                    focus: false,
                    show: true,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    window_decorations: Some(WindowDecorations::Client),
                    app_id: Some(class.clone()),
                    ..Default::default()
                },
                move |window, cx| {
                    let s = window.scale_factor();
                    let placer = Placer::start(class, (x * s) as i32, (y * s) as i32);
                    placer.set_input(Input::Off); // never in the way
                    cx.new(|_| FireFx::new(sprites, tx, dims, 0x9E37_79B9 ^ (n as u32 * 7919)))
                },
            );
            match opened {
                Ok(h) => {
                    self.fire.push(h);
                    self.fire_left += 1;
                }
                Err(e) => eprintln!("dingdong-island: cannot open the fire window: {e}"),
            }
        }
        self.start_finale(cx);
    }

    /// The whole-screen fire calls the rocket to the middle of the screen: it docks, then launches
    /// up and away, then comes home.
    fn start_finale(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.pet else { return };
        let s = &self.screen;
        let (sx, sy) = (f32::from(s.origin.x), f32::from(s.origin.y));
        let (sw, sh) = (f32::from(s.size.width), f32::from(s.size.height));
        let center = [
            sx + sw / 2.0 - pet::SIZE / 2.0,
            sy + sh / 2.0 - pet::SIZE / 2.0,
        ];
        let exit = [center[0], sy - pet::SIZE * 2.2];
        let (hx, hy) = self.home();
        self.finale_active = true;
        self.pending = None;
        self.pending_task = None;
        let _ = h.update(cx, |p, _, cx| {
            p.finale(center, exit, [hx as f32, hy as f32], cx)
        });
        for f in &self.fire {
            let _ = f.update(cx, |f, _, _| f.set_burn(FINALE_BURN));
        }
    }

    fn stop_fire(&mut self, cx: &mut Context<Self>) {
        for h in std::mem::take(&mut self.fire) {
            let _ = h.update(cx, |_, window, _| window.remove_window());
        }
        self.fire_left = 0;
    }

    // ---- events ---------------------------------------------------------------

    fn on_msg(&mut self, msg: Msg, cx: &mut Context<Self>) {
        match msg {
            Msg::Sync { unread, recent } => {
                self.unread = unread;
                self.current = recent
                    .iter()
                    .find(|e| !e.read)
                    .or_else(|| recent.first())
                    .cloned();
                self.recent = recent;
                self.retarget(cx);
                self.sync_tray();
                self.sync_pet(cx);
            }
            Msg::New(ev) => {
                self.unread += 1;
                self.recent.insert(0, ev.clone());
                self.recent.truncate(RECENT);
                self.sync_tray();
                self.sync_pet(cx);
                self.note_burst(cx);
                self.announce(
                    Shown {
                        ev,
                        sound: true,
                        peek: false,
                    },
                    cx,
                );
            }
        }
    }

    /// Show an event: the pet flies to the island first when it is out and allowed to.
    fn announce(&mut self, s: Shown, cx: &mut Context<Self>) {
        let fly = self.settings.fly && self.pet.is_some() && !self.expanded && !self.finale_active;
        if !fly {
            self.show_card(s, cx);
            return;
        }
        if let Some(old) = self.pending.replace(s) {
            self.held.push(old.ev);
        }
        self.pet_fly(self.dock(), true, cx);
        self.pending_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LANDING_TIMEOUT).await;
            this.update(cx, |t, cx| t.on_pet(PetEvt::Arrived, cx)).ok();
        }));
    }

    fn show_card(&mut self, s: Shown, cx: &mut Context<Self>) {
        let outcome = s.ev.outcome();
        if s.peek {
            self.queue = vec![s.ev.clone()];
        } else {
            // newest first; whatever arrived while the pet was flying in goes right behind it
            let mut q = vec![s.ev.clone()];
            q.extend(std::mem::take(&mut self.held).into_iter().rev());
            q.extend(std::mem::take(&mut self.queue));
            let mut seen = std::collections::HashSet::new();
            q.retain(|e| seen.insert(e.id));
            q.truncate(QUEUE_CAP);
            self.queue = q;
        }
        if self.list_mode() {
            self.hover_task = None;
        }
        self.current = Some(s.ev);
        self.peek = s.peek;
        self.restart_icon();
        self.set_expanded(true, cx);
        self.schedule_collapse(SHOW_FOR, cx);
        if s.sound {
            self.play_sound(outcome);
        }
    }

    fn list_mode(&self) -> bool {
        self.queue.len() >= 2
    }

    fn play_sound(&mut self, outcome: dingdong_core::Outcome) {
        let recently = self.last_sound.is_some_and(|t| t.elapsed() < MIN_SOUND_GAP);
        if self.settings.muted || recently {
            return;
        }
        if let Some(s) = &self.sounds {
            s.play(outcome);
            self.last_sound = Some(Instant::now());
        }
    }

    fn mark_read(&mut self, id: i64, cx: &mut Context<Self>) {
        self.mark_many(&[id], cx);
    }

    fn mark_many(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        let newly: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|id| self.recent.iter().any(|e| e.id == *id && !e.read))
            .collect();
        for e in self
            .recent
            .iter_mut()
            .chain(self.current.iter_mut())
            .chain(self.queue.iter_mut())
            .filter(|e| ids.contains(&e.id))
        {
            e.read = true;
        }
        if !newly.is_empty() {
            self.unread = self.unread.saturating_sub(newly.len());
            let api = self.api.clone();
            cx.background_executor()
                .spawn(async move { feed::mark_read(&api, &newly) })
                .detach();
        }
        self.retarget(cx);
        self.sync_tray();
        self.sync_pet(cx);
    }

    /// Apply what `dingdong-island set ...` wrote to the settings file.
    fn reload_settings(&mut self, cx: &mut Context<Self>) {
        let new = Settings::load();
        if new == self.settings {
            return;
        }
        let flags = |s: &Settings| (s.standby, s.fly, s.muted, s.rocket_fx, s.fire);
        let standby = new.standby;
        let changed = flags(&new) != flags(&self.settings);
        // keep the pet position we know (a drag may not have been saved yet)
        let (px, py) = (self.settings.pet_x, self.settings.pet_y);
        self.settings = Settings {
            pet_x: px,
            pet_y: py,
            ..new
        };
        if !changed {
            return;
        }
        match standby {
            Standby::Pet => self.open_pet(cx),
            Standby::Tray => {
                self.pending = None;
                self.pending_task = None;
                self.close_pet(cx);
            }
        }
        self.apply_fx(cx);
        if !self.settings.fire {
            self.stop_fire(cx);
        }
        self.retarget(cx);
        self.sync_tray();
    }

    /// Tell the pet whether the build / launch / landing sequences are on.
    fn apply_fx(&self, cx: &mut Context<Self>) {
        if let Some(h) = &self.pet {
            let on = self.settings.rocket_fx;
            let _ = h.update(cx, |p, _, _| p.set_fx(on));
        }
    }

    fn on_tray(&mut self, c: Cmd, cx: &mut Context<Self>) {
        match c {
            Cmd::Peek => {
                let ev = self
                    .recent
                    .iter()
                    .find(|e| !e.read)
                    .or_else(|| self.recent.first())
                    .cloned();
                if let Some(ev) = ev {
                    self.announce(
                        Shown {
                            ev,
                            sound: false,
                            peek: true,
                        },
                        cx,
                    );
                }
            }
            Cmd::Open(id) => {
                if let Some(url) = self
                    .recent
                    .iter()
                    .find(|e| e.id == id)
                    .and_then(|e| e.url.clone())
                {
                    cx.open_url(&url);
                }
                self.mark_read(id, cx);
            }
            Cmd::MarkAllRead => {
                for e in self.recent.iter_mut().chain(self.current.iter_mut()) {
                    e.read = true;
                }
                self.unread = 0;
                let api = self.api.clone();
                cx.background_executor()
                    .spawn(async move { feed::mark_read(&api, &[]) })
                    .detach();
                self.retarget(cx);
                self.sync_tray();
                self.sync_pet(cx);
            }
            Cmd::ToggleMute => {
                self.settings.muted = !self.settings.muted;
                self.settings.save();
                self.sync_tray();
            }
            Cmd::ToggleFly => {
                self.settings.fly = !self.settings.fly;
                self.settings.save();
                self.sync_tray();
            }
            Cmd::ToggleFx => {
                self.settings.rocket_fx = !self.settings.rocket_fx;
                self.settings.save();
                self.apply_fx(cx);
                self.sync_tray();
            }
            Cmd::ToggleFire => {
                self.settings.fire = !self.settings.fire;
                self.settings.save();
                if !self.settings.fire {
                    self.stop_fire(cx);
                }
                self.sync_tray();
            }
            Cmd::SetStandby(s) => {
                self.settings.standby = s;
                self.settings.save();
                match s {
                    Standby::Pet => self.open_pet(cx),
                    Standby::Tray => {
                        self.pending = None;
                        self.pending_task = None;
                        self.close_pet(cx);
                    }
                }
                self.retarget(cx);
                self.sync_tray();
            }
            Cmd::Quit => cx.quit(),
        }
    }

    fn sync_tray(&self) {
        let Some(t) = &self.tray else { return };
        t.set(tray::State {
            standby: self.settings.standby,
            fly: self.settings.fly,
            rocket_fx: self.settings.rocket_fx,
            fire: self.settings.fire,
            unread: self.unread,
            items: self
                .recent
                .iter()
                .map(|e| Item {
                    id: e.id,
                    label: format!("[{}] {}", source_label(e.source), clip(&e.title, 60)),
                    read: e.read,
                })
                .collect(),
            muted: self.settings.muted,
            accent: self.recent.iter().find(|e| !e.read).map(|e| e.source),
        });
    }

    fn sync_pet(&self, cx: &mut Context<Self>) {
        if let Some(h) = &self.pet {
            let n = self.unread;
            let _ = h.update(cx, |p, _, cx| p.set_unread(n, cx));
        }
    }

    // ---- card -----------------------------------------------------------------

    fn restart_icon(&mut self) {
        self.icon_start = Some(Instant::now() + ICON_DELAY);
    }

    fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if expanded && !self.expanded {
            self.restart_icon();
            self.placer.pin();
        }
        let collapsed = !expanded && self.expanded;
        if !expanded {
            self.queue.clear();
            self.held.clear();
        }
        self.expanded = expanded;
        self.retarget(cx);
        if collapsed {
            self.go_home(cx);
        }
    }

    /// Without a tray the old idle pill stays as the only trace of unread events.
    fn idle_pill(&self) -> bool {
        self.tray.is_none() && self.settings.standby == Standby::Tray && self.unread > 0
    }

    /// Height the expanded pill wants: one card, or header + at most `MAX_ROWS` rows (+ a footer).
    fn target_h(&self) -> f32 {
        let n = self.queue.len();
        if n < 2 {
            return EXP_H;
        }
        let footer = if n > MAX_ROWS { FOOT_H } else { 0.0 };
        HEAD_H + n.min(MAX_ROWS) as f32 * ROW_H + footer + 8.0
    }

    fn retarget(&mut self, cx: &mut Context<Self>) {
        let visible = self.expanded || self.idle_pill();
        self.expand.target = if self.expanded { 1.0 } else { 0.0 };
        self.show.target = if visible { 1.0 } else { 0.0 };
        if self.expanded {
            self.exp_h.target = self.target_h();
        }
        self.update_input();
        cx.notify();
    }

    /// The transparent canvas takes clicks only where the pill is (with room for the spring's overshoot).
    fn update_input(&mut self) {
        let s = self.scale;
        let want = if self.expanded {
            Input::Rect {
                x: ((WIN_W - EXP_W) / 2.0 * s) as i16,
                y: 0,
                w: (EXP_W * s) as u16,
                h: ((self.target_h() + 14.0).min(WIN_H) * s) as u16,
            }
        } else if self.idle_pill() {
            Input::Rect {
                x: ((WIN_W - IDLE_W) / 2.0 * s) as i16,
                y: 0,
                w: (IDLE_W * s) as u16,
                h: (IDLE_H * s) as u16,
            }
        } else {
            Input::Off
        };
        if want != self.input_state {
            self.input_state = want;
            self.placer.set_input(want);
        }
    }

    fn schedule_collapse(&mut self, after: Duration, cx: &mut Context<Self>) {
        // Replacing the task drops (cancels) the previous timer.
        self.collapse_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |s, cx| s.set_expanded(false, cx)).ok();
        }));
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.collapse_task = None;
        self.hover_task = None;
        self.set_expanded(false, cx);
    }

    fn close_row(&mut self, id: i64, cx: &mut Context<Self>) {
        self.mark_read(id, cx);
        self.queue.retain(|e| e.id != id);
        match self.queue.first() {
            None => self.dismiss(cx),
            Some(e) => {
                self.current = Some(e.clone());
                self.retarget(cx);
            }
        }
    }

    fn open_row(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(url) = self
            .queue
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.url.clone())
        {
            cx.open_url(&url);
        }
        self.close_row(id, cx);
    }

    /// Mark everything in the list read and close it.
    fn clear_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self.queue.iter().map(|e| e.id).collect();
        self.mark_many(&ids, cx);
        self.dismiss(cx);
    }

    fn on_click(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.expanded {
            // idle pill (no tray)
            self.on_tray(Cmd::Peek, cx);
            return;
        }
        if let Some(ev) = self.current.clone() {
            if let Some(url) = &ev.url {
                cx.open_url(url);
            }
            self.mark_read(ev.id, cx);
        }
        self.dismiss(cx);
    }

    /// Resting the pointer on a notification dismisses it: it stays unread in the tray.
    /// A peek (opened on purpose) stays while the pointer is on it and leaves after it.
    fn on_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.collapse_task = None;
            if !self.expanded || self.peek || self.list_mode() {
                return;
            }
            self.hover_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(HOVER_DISMISS).await;
                this.update(cx, |s, cx| s.dismiss(cx)).ok();
            }));
        } else {
            self.hover_task = None;
            if self.expanded {
                self.schedule_collapse(HOVER_LINGER, cx);
            }
        }
    }

    /// Advance springs by real elapsed time; keep requesting frames only while moving.
    fn tick(&mut self, window: &mut Window) {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32())
            .min(1.0 / 30.0);
        let moving = self.show.step(dt) | self.expand.step(dt) | self.exp_h.step(dt);
        if moving {
            self.last_frame = Some(now);
            window.request_animation_frame();
        } else {
            self.last_frame = None;
        }
    }
}

impl Render for Island {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(window);

        let root = div().size_full().flex().justify_center().items_start();
        let (show, e) = (self.show.x, self.expand.x);
        if show < 0.005 && e < 0.005 {
            return root;
        }

        // Current frame of the event's icon animation; keep frames coming until it rests.
        let icon_ops = self.current.as_ref().map(|ev| {
            let outcome = ev.outcome();
            let hold = self.icons.hold_frame(outcome);
            let frame = match self.icon_start {
                Some(start) => {
                    let f = Instant::now()
                        .saturating_duration_since(start)
                        .as_secs_f32()
                        * self.icons.fps(outcome);
                    if f >= hold {
                        self.icon_start = None;
                        hold
                    } else {
                        window.request_animation_frame();
                        f
                    }
                }
                None => hold,
            };
            self.icons.ops(outcome, ev.source, frame)
        });

        let base_w = IDLE_W * show;
        let base_h = IDLE_H * show;
        let w = (base_w + (EXP_W - base_w) * e).max(0.0);
        let exp_h = self.exp_h.x;
        let h = (base_h + (exp_h - base_h) * e).max(0.0);
        let list = self.list_mode();
        let exp_radius = if list { LIST_RADIUS } else { EXP_RADIUS };
        let radius = (IDLE_H / 2.0 + (exp_radius - IDLE_H / 2.0) * e)
            .max(0.0)
            .min(w.min(h) / 2.0);

        let idle_opacity = ((1.0 - e * 2.5).clamp(0.0, 1.0)) * show.clamp(0.0, 1.0);
        let card_opacity = ((e - 0.4) / 0.6).clamp(0.0, 1.0);

        let count = if self.unread > 99 {
            "99+".to_string()
        } else {
            self.unread.to_string()
        };
        let accent = self
            .current
            .as_ref()
            .map_or(0xA371F7, |ev| source_color(ev.source));

        let idle = div()
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .opacity(idle_opacity)
            .child(div().size(px(8.0)).rounded_full().bg(rgb(accent)))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(count),
            );

        let card = self
            .current
            .as_ref()
            .zip(icon_ops)
            .filter(|_| !list)
            .map(|(ev, ops)| {
                let meta = [ev.repo.as_deref(), ev.actor.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(EXP_W))
                    .h(px(EXP_H))
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .opacity(card_opacity)
                    .child(icon::element(ops, ICON_SIZE))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xFFFFFF))
                                    .child(ev.title.clone()),
                            )
                            .children(ev.body.clone().map(|b| {
                                div()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(rgb(0xC4C4C8))
                                    .child(b)
                            }))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .text_size(px(11.0))
                                    .child(
                                        div()
                                            .flex_none()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(source_color(ev.source)))
                                            .child(source_label(ev.source)),
                                    )
                                    .child(div().truncate().text_color(rgb(0x8E8E93)).child(meta)),
                            ),
                    )
            });

        let list_view = if list {
            Some(self.list_view(exp_h, card_opacity, &*cx))
        } else {
            None
        };

        let pill = div()
            .id("pill")
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded(px(radius))
            .bg(rgb(0x000000))
            .border_1()
            .border_color(rgba(0xFFFFFF1A))
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.on_hover(*hovered, cx)))
            .child(idle)
            .children(card)
            .children(list_view);
        // A single card is one big click target; in the list every row and button has its own.
        root.child(if list {
            pill
        } else {
            pill.cursor_pointer().on_click(cx.listener(Self::on_click))
        })
    }
}

impl Island {
    /// Several notifications at once: a header (count, clear all, hide), up to `MAX_ROWS` rows each
    /// with its own close button, and a "+N more" line. Fixed row height, titles truncated.
    fn list_view(&self, height: f32, opacity: f32, cx: &Context<Self>) -> impl IntoElement + use<> {
        let n = self.queue.len();
        let button = |id: &'static str, label: &'static str, wide: bool| {
            div()
                .id(id)
                .flex_none()
                .h(px(24.0))
                .min_w(px(24.0))
                .px(px(if wide { 10.0 } else { 0.0 }))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(rgb(0xC4C4C8))
                .bg(rgba(0xFFFFFF14))
                .cursor_pointer()
                .hover(|st| st.bg(rgba(0xFFFFFF2E)).text_color(rgb(0xFFFFFF)))
                .child(label)
        };
        let header = div()
            .w_full()
            .h(px(HEAD_H))
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(format!("{n} notifications")),
            )
            .child(
                button("clear", "Clear all", true).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.clear_all(cx);
                })),
            )
            .child(
                button("hide", "×", false).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dismiss(cx);
                })),
            );

        let rows = self.queue.iter().take(MAX_ROWS).map(|ev| {
            let id = ev.id;
            let dot = match ev.outcome() {
                dingdong_core::Outcome::Success => 0x30D173,
                dingdong_core::Outcome::Failure => 0xFF4545,
                dingdong_core::Outcome::Info => source_color(ev.source),
            };
            // second line: what happened (commit message, issue title...), else where
            let meta = format!(
                "{} · {}",
                source_label(ev.source),
                ev.body.as_deref().or(ev.repo.as_deref()).unwrap_or("")
            );
            div()
                .id(("row", id as usize))
                .w_full()
                .h(px(ROW_H))
                .px(px(14.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|st| st.bg(rgba(0xFFFFFF10)))
                .on_click(cx.listener(move |this, _, _, cx| this.open_row(id, cx)))
                .child(div().flex_none().size(px(8.0)).rounded_full().bg(rgb(dot)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child(ev.title.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(rgb(0x8E8E93))
                                .child(meta),
                        ),
                )
                .child(
                    button("close", "×", false)
                        .id(("close", id as usize))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_row(id, cx);
                        })),
                )
        });

        div()
            .absolute()
            .top_0()
            .left_0()
            .w(px(EXP_W))
            .h(px(height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .opacity(opacity)
            .child(header)
            .children(rows)
            .children((n > MAX_ROWS).then(|| {
                div()
                    .w_full()
                    .h(px(FOOT_H))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .text_color(rgb(0x8E8E93))
                    .child(format!("+{} more", n - MAX_ROWS))
            }))
    }
}
