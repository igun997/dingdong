mod feed;
mod icon;
mod island;
mod placement;
mod spring;

use gpui::{
    App, AppContext, Application, Bounds, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowKind, WindowOptions, px, size,
};

const TOP_MARGIN: f32 = 8.0;

fn main() {
    let api = std::env::var("DINGDONG_API_ADDR")
        .unwrap_or_else(|_| dingdong_core::DEFAULT_API_ADDR.into());

    Application::new().run(move |cx: &mut App| {
        // The window is a fixed transparent canvas; the pill animates inside it.
        let mut bounds = Bounds::centered(None, size(px(island::WIN_W), px(island::WIN_H)), cx);
        if let Some(d) = cx.primary_display() {
            bounds.origin.y = d.bounds().origin.y + px(TOP_MARGIN);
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
                |_, cx| cx.new(|cx| island::Island::new(api, cx)),
            )
            .expect("open island window");

        let scale = handle
            .update(cx, |_, window, _| window.scale_factor())
            .unwrap_or(1.0);
        placement::pin_top(
            (f32::from(bounds.origin.x) * scale) as i32,
            (f32::from(bounds.origin.y) * scale) as i32,
        );

        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}
