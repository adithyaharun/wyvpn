use gpui_kit::component::TitleBar;
use gpui_kit::{
    App, Bounds, IntoElement, ParentElement, TitlebarOptions, WindowBounds, WindowOptions, point,
    px, size,
};
#[cfg(target_os = "windows")]
use gpui_kit::{InteractiveElement, Styled, div, prelude::*};

pub const WINDOW_SIZE: (f32, f32) = (380., 560.);

pub fn title_bar() -> impl IntoElement {
    let bar = TitleBar::new()
        .window_controls(cfg!(target_os = "linux"))
        .child("WyVPN");
    #[cfg(target_os = "windows")]
    let bar = bar.child(caption_buttons());
    bar
}

#[cfg(target_os = "windows")]
fn caption_buttons() -> impl IntoElement {
    use gpui_kit::WindowControlArea;
    gpui_kit::base::h_flex()
        .ml_auto()
        .h_full()
        .child(
            div()
                .id("minimize")
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .window_control_area(WindowControlArea::Min)
                .hover(|style| style.bg(gpui_kit::hsla(0., 0., 0.5, 0.2)))
                .child("—"),
        )
        .child(
            div()
                .id("close")
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .window_control_area(WindowControlArea::Close)
                .hover(|style| {
                    style
                        .bg(gpui_kit::rgb(0xc42b1c))
                        .text_color(gpui_kit::white())
                })
                .child("✕"),
        )
}

pub fn window_options(cx: &App) -> WindowOptions {
    let (width, height) = WINDOW_SIZE;
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("WyVPN".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(22.))),
        }),
        app_owns_titlebar_drag: true,
        is_resizable: false,
        app_id: Some("com.aprdth.wyvpn.native-spike".into()),
        ..Default::default()
    }
}
