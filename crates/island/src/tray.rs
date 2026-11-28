//! System tray icon (StatusNotifierItem on Linux): the island hides here between notifications.
//! Shows a bell, with a source-colored badge while something is unread; the menu lists recent
//! events (click = open + mark read), "Show latest", "Mark all read", mute and quit.

use async_channel::Sender;
use dingdong_core::Source;

use crate::settings::Standby;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    /// Left click: show the newest unread event again (stays until the pointer leaves).
    Peek,
    Open(i64),
    MarkAllRead,
    ToggleMute,
    SetStandby(Standby),
    ToggleFly,
    ToggleFx,
    ToggleFire,
    Quit,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Item {
    pub id: i64,
    pub label: String,
    pub read: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub standby: Standby,
    pub fly: bool,
    pub rocket_fx: bool,
    pub fire: bool,
    pub unread: usize,
    /// Newest first.
    pub items: Vec<Item>,
    pub muted: bool,
    /// Source of the newest unread event, for the badge color.
    pub accent: Option<Source>,
}

impl Default for State {
    fn default() -> Self {
        let s = crate::settings::Settings::default();
        Self {
            standby: s.standby,
            fly: s.fly,
            rocket_fx: s.rocket_fx,
            fire: s.fire,
            unread: 0,
            items: Vec::new(),
            muted: s.muted,
            accent: None,
        }
    }
}

#[cfg(target_os = "linux")]
pub use imp::Tray;

#[cfg(not(target_os = "linux"))]
pub struct Tray;

#[cfg(not(target_os = "linux"))]
impl Tray {
    pub fn spawn(_: Sender<Cmd>, _: &crate::icon::Icons) -> Option<Tray> {
        None
    }

    pub fn set(&self, _: State) {}
}

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::mpsc;

    use dingdong_core::Source;
    use ksni::{
        Icon, MenuItem, ToolTip,
        blocking::TrayMethods,
        menu::{CheckmarkItem, StandardItem},
    };

    use super::{Cmd, Sender, State};
    use crate::settings::Standby;
    use crate::{icon::Icons, raster};

    const SIZES: [usize; 3] = [22, 32, 48];
    const BADGES: [Option<Source>; 4] = [
        None,
        Some(Source::Github),
        Some(Source::Gitlab),
        Some(Source::Jira),
    ];

    struct Model {
        state: State,
        tx: Sender<Cmd>,
        icons: Vec<(Option<Source>, Vec<Icon>)>,
        /// Folder with `dingdong-bell*.png`. Hosts differ: some read pixmaps, some resolve the icon
        /// name, some only take a file path as the name, so all three are offered.
        theme_dir: String,
    }

    fn icon_name(badge: Option<Source>) -> String {
        match badge {
            None => "dingdong-bell".into(),
            Some(s) => format!("dingdong-bell-{}", s.as_str()),
        }
    }

    fn cache_dir() -> Option<std::path::PathBuf> {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache"))
            })?;
        let dir = base.join("dingdong").join("tray");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir)
    }

    impl Model {
        fn send(&self, c: Cmd) {
            let _ = self.tx.try_send(c);
        }

        fn badge(&self) -> Option<Source> {
            (self.state.unread > 0).then(|| self.state.accent.unwrap_or(Source::Github))
        }
    }

    /// `_` marks an access key in menu labels; `__` is a literal underscore.
    fn escape(s: &str) -> String {
        s.replace('_', "__")
    }

    impl ksni::Tray for Model {
        fn id(&self) -> String {
            "dingdong-island".into()
        }

        fn title(&self) -> String {
            "dingdong".into()
        }

        fn icon_name(&self) -> String {
            if self.theme_dir.is_empty() {
                String::new()
            } else {
                format!("{}/{}.png", self.theme_dir, icon_name(self.badge()))
            }
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            let b = self.badge();
            self.icons
                .iter()
                .find(|(k, _)| *k == b)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        }

        fn tool_tip(&self) -> ToolTip {
            let description = match self.state.unread {
                0 => "No unread events".to_string(),
                1 => "1 unread event".to_string(),
                n => format!("{n} unread events"),
            };
            ToolTip {
                title: "dingdong".into(),
                description,
                ..Default::default()
            }
        }

        fn activate(&mut self, _: i32, _: i32) {
            self.send(Cmd::Peek);
        }

        fn secondary_activate(&mut self, _: i32, _: i32) {
            self.send(Cmd::MarkAllRead);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let unread = self.state.unread;
            let mut m: Vec<MenuItem<Self>> = vec![
                StandardItem {
                    label: match unread {
                        0 => "No unread events".into(),
                        n => format!("{n} unread"),
                    },
                    enabled: false,
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
            ];
            if self.state.items.is_empty() {
                m.push(
                    StandardItem {
                        label: "Nothing yet".into(),
                        enabled: false,
                        ..Default::default()
                    }
                    .into(),
                );
            }
            for it in &self.state.items {
                let id = it.id;
                m.push(
                    StandardItem {
                        label: format!("{}{}", if it.read { "" } else { "● " }, escape(&it.label)),
                        activate: Box::new(move |t: &mut Self| t.send(Cmd::Open(id))),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            m.push(MenuItem::Separator);
            m.push(
                StandardItem {
                    label: "Show latest".into(),
                    enabled: !self.state.items.is_empty(),
                    activate: Box::new(|t: &mut Self| t.send(Cmd::Peek)),
                    ..Default::default()
                }
                .into(),
            );
            m.push(
                StandardItem {
                    label: "Mark all read".into(),
                    enabled: unread > 0,
                    activate: Box::new(|t: &mut Self| t.send(Cmd::MarkAllRead)),
                    ..Default::default()
                }
                .into(),
            );
            m.push(
                CheckmarkItem {
                    label: "Mute sound".into(),
                    checked: self.state.muted,
                    activate: Box::new(|t: &mut Self| {
                        t.state.muted = !t.state.muted;
                        t.send(Cmd::ToggleMute);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            let pet = self.state.standby == Standby::Pet;
            m.push(
                CheckmarkItem {
                    label: "Rocket pet on the desktop (off: hide in the tray)".into(),
                    checked: pet,
                    activate: Box::new(|t: &mut Self| {
                        let s = if t.state.standby == Standby::Pet {
                            Standby::Tray
                        } else {
                            Standby::Pet
                        };
                        t.state.standby = s;
                        t.send(Cmd::SetStandby(s));
                    }),
                    ..Default::default()
                }
                .into(),
            );
            m.push(
                CheckmarkItem {
                    label: "Pet flies to notifications".into(),
                    enabled: pet,
                    checked: self.state.fly,
                    activate: Box::new(|t: &mut Self| {
                        t.state.fly = !t.state.fly;
                        t.send(Cmd::ToggleFly);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            m.push(
                CheckmarkItem {
                    label: "Rocket build and launch animations".into(),
                    enabled: pet,
                    checked: self.state.rocket_fx,
                    activate: Box::new(|t: &mut Self| {
                        t.state.rocket_fx = !t.state.rocket_fx;
                        t.send(Cmd::ToggleFx);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            m.push(
                CheckmarkItem {
                    label: "On-fire mode (many notifications)".into(),
                    checked: self.state.fire,
                    activate: Box::new(|t: &mut Self| {
                        t.state.fire = !t.state.fire;
                        t.send(Cmd::ToggleFire);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            m.push(MenuItem::Separator);
            m.push(
                StandardItem {
                    label: "Quit dingdong island".into(),
                    activate: Box::new(|t: &mut Self| t.send(Cmd::Quit)),
                    ..Default::default()
                }
                .into(),
            );
            m
        }
    }

    pub struct Tray {
        updates: mpsc::Sender<State>,
    }

    impl Tray {
        /// `None` when no StatusNotifier host is running (the island then keeps a small idle pill).
        pub fn spawn(tx: Sender<Cmd>, icons: &Icons) -> Option<Tray> {
            let view = raster::bounds(&icons.tray_ops(Some(Source::Github)));
            let dir = cache_dir();
            let icons = BADGES
                .into_iter()
                .map(|badge| {
                    let ops = icons.tray_ops(badge);
                    if let Some(dir) = &dir {
                        let big = raster::argb(&ops, view, 48);
                        let _ = std::fs::write(
                            dir.join(format!("{}.png", icon_name(badge))),
                            raster::png(&big, 48),
                        );
                    }
                    let imgs = SIZES
                        .into_iter()
                        .map(|s| Icon {
                            width: s as i32,
                            height: s as i32,
                            data: raster::argb(&ops, view, s),
                        })
                        .collect();
                    (badge, imgs)
                })
                .collect();
            let handle = match (Model {
                state: State::default(),
                tx,
                icons,
                theme_dir: dir
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })
            .spawn()
            {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("dingdong-island: no system tray ({e}); keeping the idle pill");
                    return None;
                }
            };
            // One worker applies updates in order; `update` blocks until the tray thread ran it.
            let (updates, rx) = mpsc::channel::<State>();
            std::thread::Builder::new()
                .name("dingdong-tray".into())
                .spawn(move || {
                    for s in rx {
                        if handle.update(|m| m.state = s).is_none() {
                            break;
                        }
                    }
                })
                .ok()?;
            Some(Tray { updates })
        }

        pub fn set(&self, s: State) {
            let _ = self.updates.send(s);
        }
    }
}
