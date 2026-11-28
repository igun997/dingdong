//! Window placement and input shaping. GPUI 0.2.2 has no layer-shell, "place at" or click-through
//! API, and some X11 WMs (e.g. Muffin) recenter freshly mapped windows. A small worker thread per
//! window finds it (by `_NET_WM_PID` + `WM_CLASS` in the WM's client list) and
//!
//! - puts it where we want, nudging repeatedly after a pin because the WM may recenter late,
//! - moves it on request (the pet flies by moving its window),
//! - shapes its input region: empty = click-through, so a transparent canvas never steals clicks.
//!
//! No-ops on other platforms and on Wayland.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Click-through.
    Off,
    /// The whole window takes pointer input.
    Full,
    /// Only this rectangle (window coordinates, device pixels) does; the rest is click-through.
    Rect { x: i16, y: i16, w: u16, h: u16 },
}

#[cfg(target_os = "linux")]
pub use x11::Placer;

#[cfg(not(target_os = "linux"))]
#[derive(Clone)]
pub struct Placer;

#[cfg(not(target_os = "linux"))]
impl Placer {
    pub fn start(_: impl Into<String>, _: i32, _: i32) -> Placer {
        Placer
    }
    pub fn pin(&self) {}
    pub fn move_to(&self, _: i32, _: i32) {}
    pub fn set_input(&self, _: Input) {}
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::{sync::mpsc, time::Duration};

    use x11rb::{
        connection::Connection,
        protocol::{
            shape::{ConnectionExt as _, SK, SO},
            xproto::{AtomEnum, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, Rectangle},
        },
        rust_connection::RustConnection,
    };

    use super::Input;

    enum Cmd {
        Pin,
        Move(i32, i32),
        Input(Input),
    }

    #[derive(Clone)]
    pub struct Placer {
        tx: mpsc::Sender<Cmd>,
    }

    impl Placer {
        /// Start a worker for the window of this process whose `WM_CLASS` is `class`;
        /// `(x, y)` is where its top-left belongs, in device pixels.
        pub fn start(class: impl Into<String>, x: i32, y: i32) -> Placer {
            let class: String = class.into();
            let (tx, rx) = mpsc::channel();
            let _ = std::thread::Builder::new()
                .name(format!("{class}-place"))
                .spawn(move || worker(&class, x, y, &rx));
            let p = Placer { tx };
            p.pin();
            p
        }

        /// Move to the stored spot again, a few times (call when the window opens or shows).
        pub fn pin(&self) {
            let _ = self.tx.send(Cmd::Pin);
        }

        pub fn move_to(&self, x: i32, y: i32) {
            let _ = self.tx.send(Cmd::Move(x, y));
        }

        pub fn set_input(&self, i: Input) {
            let _ = self.tx.send(Cmd::Input(i));
        }
    }

    fn find_window(
        conn: &RustConnection,
        root: u32,
        class: &str,
    ) -> Result<Option<u32>, Box<dyn std::error::Error>> {
        let client_list = conn.intern_atom(false, b"_NET_CLIENT_LIST")?.reply()?.atom;
        let pid_atom = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
        let list = conn
            .get_property(false, root, client_list, AtomEnum::WINDOW, 0, 4096)?
            .reply()?;
        let me = std::process::id();
        for win in list.value32().into_iter().flatten() {
            let pid = conn
                .get_property(false, win, pid_atom, AtomEnum::CARDINAL, 0, 1)?
                .reply()?;
            if pid.value32().and_then(|mut v| v.next()) != Some(me) {
                continue;
            }
            let wm_class = conn
                .get_property(false, win, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?
                .reply()?;
            if wm_class
                .value
                .split(|b| *b == 0)
                .any(|part| part == class.as_bytes())
            {
                return Ok(Some(win));
            }
        }
        Ok(None)
    }

    fn apply_input(
        conn: &RustConnection,
        win: u32,
        input: Input,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match input {
            Input::Full => conn.shape_mask(SO::SET, SK::INPUT, win, 0, 0, x11rb::NONE)?,
            Input::Rect { x, y, w, h } => conn.shape_rectangles(
                SO::SET,
                SK::INPUT,
                ClipOrdering::UNSORTED,
                win,
                0,
                0,
                &[Rectangle {
                    x,
                    y,
                    width: w,
                    height: h,
                }],
            )?,
            Input::Off => {
                conn.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[])?
            }
        };
        conn.flush()?;
        Ok(())
    }

    /// What the worker has been asked for and what it has done so far.
    struct Work {
        x: i32,
        y: i32,
        /// The WM may recenter right after mapping, so a pin is repeated a few times.
        nudges: u32,
        moved: bool,
        input: Option<Input>,
        input_dirty: bool,
        polls: u32,
    }

    impl Work {
        fn take(&mut self, c: Cmd) {
            self.polls = 0;
            match c {
                Cmd::Pin => self.nudges = 6,
                Cmd::Move(x, y) => {
                    (self.x, self.y) = (x, y);
                    self.moved = true;
                }
                Cmd::Input(i) => {
                    self.input = Some(i);
                    self.input_dirty = true;
                }
            }
        }
    }

    fn worker(class: &str, x: i32, y: i32, rx: &mpsc::Receiver<Cmd>) {
        let Ok((conn, screen)) = RustConnection::connect(None) else {
            return;
        };
        let root = conn.setup().roots[screen].root;
        let mut win: Option<u32> = None;
        let mut w = Work {
            x,
            y,
            nudges: 0,
            moved: false,
            input: None,
            input_dirty: false,
            polls: 0,
        };

        loop {
            let searching =
                win.is_none() && (w.nudges > 0 || w.moved || w.input_dirty) && w.polls < 300;
            let wait = if searching {
                Some(Duration::from_millis(100))
            } else if win.is_some() && w.nudges > 0 {
                Some(Duration::from_millis(300))
            } else {
                None
            };
            let first = match wait {
                Some(d) => match rx.recv_timeout(d) {
                    Ok(c) => Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
            };
            // Drain what piled up (a flying pet sends a move per frame): only the last position matters.
            for c in first
                .into_iter()
                .chain(std::iter::from_fn(|| rx.try_recv().ok()))
            {
                w.take(c);
            }
            if win.is_none() {
                w.polls += 1;
                win = find_window(&conn, root, class).ok().flatten();
            }
            let Some(id) = win else { continue };
            if w.nudges > 0 || w.moved {
                let _ = conn.configure_window(id, &ConfigureWindowAux::new().x(w.x).y(w.y));
                let _ = conn.flush();
                w.nudges = w.nudges.saturating_sub(1);
                w.moved = false;
            }
            if w.input_dirty {
                if let Some(i) = w.input {
                    let _ = apply_input(&conn, id, i);
                }
                w.input_dirty = false;
            }
        }
    }
}
