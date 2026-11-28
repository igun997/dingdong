mod feed;
mod fx;
mod icon;
mod island;
mod pet;
mod placement;
mod raster;
mod settings;
mod sound;
mod spring;
mod sprites;
mod tray;

use gpui::{
    App, AppContext, Application, Bounds, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowKind, WindowOptions, px, size,
};

const USAGE: &str = "dingdong-island            run the island
dingdong-island status     show the settings
dingdong-island set standby pet|tray   rocket pet on the desktop, or hide in the tray
dingdong-island set fly on|off         pet flies to where notifications appear
dingdong-island set sound on|off       notification sounds
dingdong-island set fx on|off          rocket construction / launch / landing animations
dingdong-island set fire on|off        on-fire mode: explosions across the screen on a burst
(a running island picks the change up within two seconds)";

/// Tiny settings CLI, so the island is controllable on desktops without a usable tray.
/// `Some(exit code)` when the arguments were a command.
fn cli(args: &[String]) -> Option<i32> {
    use settings::{Settings, Standby};
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut s = Settings::load();
    match a.as_slice() {
        [] => return None,
        ["status"] => {
            println!(
                "standby: {}\nfly: {}\nsound: {}\nfx: {}\nfire: {}",
                if s.standby == Standby::Pet {
                    "pet"
                } else {
                    "tray"
                },
                if s.fly { "on" } else { "off" },
                if s.muted { "off" } else { "on" },
                if s.rocket_fx { "on" } else { "off" },
                if s.fire { "on" } else { "off" }
            );
            return Some(0);
        }
        ["set", "standby", v @ ("pet" | "tray")] => {
            s.standby = if *v == "pet" {
                Standby::Pet
            } else {
                Standby::Tray
            }
        }
        ["set", "fly", v @ ("on" | "off")] => s.fly = *v == "on",
        ["set", "sound", v @ ("on" | "off")] => s.muted = *v == "off",
        ["set", "fx", v @ ("on" | "off")] => s.rocket_fx = *v == "on",
        ["set", "fire", v @ ("on" | "off")] => s.fire = *v == "on",
        _ => {
            eprintln!("{USAGE}");
            return Some(2);
        }
    }
    s.save();
    println!("ok");
    Some(0)
}

fn main() {
    if let Some(code) = cli(&std::env::args().skip(1).collect::<Vec<_>>()) {
        std::process::exit(code);
    }
    let api = std::env::var("DINGDONG_API_ADDR")
        .unwrap_or_else(|_| dingdong_core::DEFAULT_API_ADDR.into());

    Application::new().run(move |cx: &mut App| {
        // The window is a fixed transparent canvas; the pill animates inside it.
        let mut bounds = Bounds::centered(None, size(px(island::WIN_W), px(island::WIN_H)), cx);
        if let Some(d) = cx.primary_display() {
            bounds.origin.y = d.bounds().origin.y + px(island::TOP_MARGIN);
        }

        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    focus: false,
                    show: true,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    window_background: WindowBackgroundAppearance::Transparent,
                    // No WM frame around the transparent canvas.
                    window_decorations: Some(WindowDecorations::Client),
                    app_id: Some("dingdong-island".into()),
                    ..Default::default()
                },
                move |window, cx| {
                    let s = window.scale_factor();
                    let placer = placement::Placer::start(
                        "dingdong-island",
                        (f32::from(bounds.origin.x) * s) as i32,
                        (f32::from(bounds.origin.y) * s) as i32,
                    );
                    cx.new(|cx| island::Island::new(api, placer, s, cx))
                },
            )
            .expect("open island window");
        let _ = handle.update(cx, |island, _, cx| island.start(cx));

        // Closing the island window ends the app; the pet window is only a satellite.
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}
