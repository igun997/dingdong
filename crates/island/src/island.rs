use std::time::{Duration, Instant};

use async_channel::Sender;
use dingdong_core::{Event, Source};
use gpui::{
    AppContext, Bounds, ClickEvent, Context, FontWeight, IntoElement, Pixels, Render, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowKind,
    WindowOptions, div, point, prelude::*, px, rgb, rgba, size,
};

use crate::{
    feed::{self, Msg, RECENT},
    icon::{self, Icons},
    pet::{self, Evt as PetEvt, Pet},
    placement::{Input, Placer},
    settings::{Settings, Standby},
    sound::Sounds,
    spring::Spring,
    tray::{self, Cmd, Item, Tray},
};

pub const WIN_W: f32 = 440.0;
pub const WIN_H: f32 = 96.0;
pub const TOP_MARGIN: f32 = 8.0;

const IDLE_W: f32 = 84.0;
const IDLE_H: f32 = 30.0;
const EXP_W: f32 = 400.0;
const EXP_H: f32 = 76.0;
const EXP_RADIUS: f32 = 28.0;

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
    pending: Option<Shown>,
    pending_task: Option<Task<()>>,
    unread: usize,
    expanded: bool,
    peek: bool,
    /// 0 = hidden, 1 = idle pill visible.
    show: Spring,
    /// 0 = idle pill, 1 = expanded card. Underdamped: overshoots like the iOS island.
    expand: Spring,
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
    input_on: bool,
    pet: Option<WindowHandle<Pet>>,
    pet_tx: Sender<PetEvt>,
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
    pub fn new(api: String, placer: Placer, cx: &mut Context<Self>) -> Self {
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
            pending: None,
            pending_task: None,
            unread: 0,
            expanded: false,
            peek: false,
            show: Spring::new(0.0, 420.0, 0.8),
            expand: Spring::new(0.0, 360.0, 0.62),
            last_frame: None,
            collapse_task: None,
            hover_task: None,
            icons,
            icon_start: None,
            tray,
            sounds: Sounds::new(),
            last_sound: None,
            placer,
            input_on: true,
            pet: None,
            pet_tx,
            _tasks: vec![feed_task, tray_task, pet_task, reload_task],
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
        match (self.settings.pet_x, self.settings.pet_y) {
            (Some(x), Some(y)) => (x, y),
            _ => (
                (f32::from(s.origin.x) + f32::from(s.size.width) - pet::SIZE - 24.0) as i32,
                (f32::from(s.origin.y) + f32::from(s.size.height) - pet::SIZE - 72.0) as i32,
            ),
        }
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
                cx.new(|cx| Pet::new(x, y, tx, placer, window, cx))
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
            self.pet_fly((x as f32, y as f32), false, cx);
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
        }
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
        let fly = self.settings.fly && self.pet.is_some() && !self.expanded;
        if !fly {
            self.show_card(s, cx);
            return;
        }
        self.pending = Some(s);
        self.pet_fly(self.dock(), true, cx);
        self.pending_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LANDING_TIMEOUT).await;
            this.update(cx, |t, cx| t.on_pet(PetEvt::Arrived, cx)).ok();
        }));
    }

    fn show_card(&mut self, s: Shown, cx: &mut Context<Self>) {
        let outcome = s.ev.outcome();
        self.current = Some(s.ev);
        self.peek = s.peek;
        self.restart_icon();
        self.set_expanded(true, cx);
        self.schedule_collapse(SHOW_FOR, cx);
        if s.sound {
            self.play_sound(outcome);
        }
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
        let was_unread = self
            .recent
            .iter()
            .find(|e| e.id == id)
            .is_some_and(|e| !e.read);
        for e in self
            .recent
            .iter_mut()
            .chain(self.current.iter_mut())
            .filter(|e| e.id == id)
        {
            e.read = true;
        }
        if was_unread {
            self.unread = self.unread.saturating_sub(1);
            let api = self.api.clone();
            cx.background_executor()
                .spawn(async move { feed::mark_read(&api, &[id]) })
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
        let (standby, fly, muted) = (new.standby, new.fly, new.muted);
        let changed = (standby, fly, muted)
            != (
                self.settings.standby,
                self.settings.fly,
                self.settings.muted,
            );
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
        self.retarget(cx);
        self.sync_tray();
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

    fn retarget(&mut self, cx: &mut Context<Self>) {
        let visible = self.expanded || self.idle_pill();
        self.expand.target = if self.expanded { 1.0 } else { 0.0 };
        self.show.target = if visible { 1.0 } else { 0.0 };
        self.update_input();
        cx.notify();
    }

    /// The transparent canvas takes clicks only while something is drawn on it.
    fn update_input(&mut self) {
        let want = self.expanded || self.idle_pill();
        if want != self.input_on {
            self.input_on = want;
            self.placer
                .set_input(if want { Input::Full } else { Input::Off });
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
            if !self.expanded || self.peek {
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
        let moving = self.show.step(dt) | self.expand.step(dt);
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
        let h = (base_h + (EXP_H - base_h) * e).max(0.0);
        let radius = (IDLE_H / 2.0 + (EXP_RADIUS - IDLE_H / 2.0) * e)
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

        let card = self.current.as_ref().zip(icon_ops).map(|(ev, ops)| {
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

        root.child(
            div()
                .id("pill")
                .relative()
                .w(px(w))
                .h(px(h))
                .rounded(px(radius))
                .bg(rgb(0x000000))
                .border_1()
                .border_color(rgba(0xFFFFFF1A))
                .overflow_hidden()
                .cursor_pointer()
                .on_click(cx.listener(Self::on_click))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.on_hover(*hovered, cx)))
                .child(idle)
                .children(card),
        )
    }
}
