use std::time::{Duration, Instant};

use dingdong_core::{Event, Source};
use gpui::{
    ClickEvent, Context, FontWeight, IntoElement, Render, Task, Window, div, prelude::*, px, rgb,
    rgba,
};

use crate::{
    feed::{self, Msg},
    icon::{self, Icons},
    placement,
    spring::Spring,
};

pub const WIN_W: f32 = 440.0;
pub const WIN_H: f32 = 96.0;

const IDLE_W: f32 = 84.0;
const IDLE_H: f32 = 30.0;
const EXP_W: f32 = 400.0;
const EXP_H: f32 = 76.0;
const EXP_RADIUS: f32 = 28.0;

const SHOW_FOR: Duration = Duration::from_secs(6);
const HOVER_LINGER: Duration = Duration::from_millis(1500);
/// Lets the card spring open a little before the icon starts moving.
const ICON_DELAY: Duration = Duration::from_millis(180);
const ICON_SIZE: f32 = 56.0;

pub struct Island {
    api: String,
    current: Option<Event>,
    unread: usize,
    expanded: bool,
    /// 0 = hidden, 1 = idle pill visible.
    show: Spring,
    /// 0 = idle pill, 1 = expanded card. Underdamped: overshoots like the iOS island.
    expand: Spring,
    last_frame: Option<Instant>,
    collapse_task: Option<Task<()>>,
    icons: Icons,
    /// When the icon animation starts (may be in the future); `None` = resting on its last frame.
    icon_start: Option<Instant>,
    _feed: Task<()>,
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

impl Island {
    pub fn new(api: String, cx: &mut Context<Self>) -> Self {
        let rx = feed::spawn(api.clone());
        let feed_task = cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                if this.update(cx, |s, cx| s.on_msg(msg, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            api,
            current: None,
            unread: 0,
            expanded: false,
            show: Spring::new(0.0, 420.0, 0.8),
            expand: Spring::new(0.0, 360.0, 0.62),
            last_frame: None,
            collapse_task: None,
            icons: Icons::load(),
            icon_start: None,
            _feed: feed_task,
        }
    }

    fn on_msg(&mut self, msg: Msg, cx: &mut Context<Self>) {
        match msg {
            Msg::Sync { unread, latest } => {
                self.unread = unread;
                self.current = latest;
                self.retarget(cx);
            }
            Msg::New(ev) => {
                self.unread += 1;
                self.current = Some(ev);
                self.restart_icon();
                self.set_expanded(true, cx);
                self.schedule_collapse(SHOW_FOR, cx);
            }
        }
    }

    fn restart_icon(&mut self) {
        self.icon_start = Some(Instant::now() + ICON_DELAY);
    }

    fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if expanded && !self.expanded {
            self.restart_icon();
            placement::repin();
        }
        self.expanded = expanded;
        self.retarget(cx);
    }

    fn retarget(&mut self, cx: &mut Context<Self>) {
        self.expand.target = if self.expanded { 1.0 } else { 0.0 };
        self.show.target = if self.expanded || self.unread > 0 {
            1.0
        } else {
            0.0
        };
        cx.notify();
    }

    fn schedule_collapse(&mut self, after: Duration, cx: &mut Context<Self>) {
        // Replacing the task drops (cancels) the previous timer.
        self.collapse_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |s, cx| s.set_expanded(false, cx)).ok();
        }));
    }

    fn on_click(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.expanded {
            if self.current.is_some() {
                self.set_expanded(true, cx);
                self.schedule_collapse(SHOW_FOR, cx);
            }
            return;
        }
        if let Some(ev) = &self.current {
            if let Some(url) = &ev.url {
                cx.open_url(url);
            }
            if !ev.read {
                let (api, id) = (self.api.clone(), ev.id);
                cx.background_executor()
                    .spawn(async move { feed::mark_read(&api, &[id]) })
                    .detach();
                self.unread = self.unread.saturating_sub(1);
                if let Some(ev) = &mut self.current {
                    ev.read = true;
                }
            }
        }
        self.collapse_task = None;
        self.set_expanded(false, cx);
    }

    fn on_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.collapse_task = None;
            if !self.expanded && self.current.is_some() && self.unread > 0 {
                self.set_expanded(true, cx);
            }
        } else if self.expanded {
            self.schedule_collapse(HOVER_LINGER, cx);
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
