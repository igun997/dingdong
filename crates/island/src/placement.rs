//! Pin the island to the top of the screen. GPUI 0.2.2 has no layer-shell or
//! "place at" API, and some X11 WMs (e.g. Muffin) recenter freshly mapped
//! windows, so on X11 we find our own window (via `_NET_WM_PID` in the WM's
//! client list) and move it. No-op on other platforms and on Wayland.

#[cfg(target_os = "linux")]
pub fn pin_top(x: i32, y: i32) {
    std::thread::Builder::new()
        .name("dingdong-place".into())
        .spawn(move || {
            // The WM maps the window asynchronously: poll briefly for it.
            for _ in 0..40 {
                if x11::move_own_window(x, y).unwrap_or(false) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        })
        .ok();
}

#[cfg(not(target_os = "linux"))]
pub fn pin_top(_: i32, _: i32) {}

#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt},
        rust_connection::RustConnection,
    };

    /// Returns `Ok(true)` once the window was found and moved.
    pub fn move_own_window(x: i32, y: i32) -> Result<bool, Box<dyn std::error::Error>> {
        let (conn, screen) = RustConnection::connect(None)?;
        let root = conn.setup().roots[screen].root;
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
            if pid.value32().and_then(|mut v| v.next()) == Some(me) {
                conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y))?;
                conn.flush()?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}
