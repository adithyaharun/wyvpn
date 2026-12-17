use gpui_kit::base::h_flex;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Decorations, Div, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    TitlebarOptions, Window, WindowBounds, WindowControlArea, WindowDecorations, WindowOptions,
    div, point, px, size,
};

use crate::shell;

pub const WINDOW_SIZE: (f32, f32) = (380., 560.);

const CAPTION_BUTTON_WIDTH: f32 = 46.;
const TOOLBAR_INSET: f32 = if cfg!(target_os = "macos") { 80. } else { 12. };

#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Close,
}

pub fn draws_caption_buttons(windows: bool, linux: bool, decorations: Decorations) -> bool {
    windows || (linux && matches!(decorations, Decorations::Client { .. }))
}

pub fn title_bar(window: &Window) -> impl IntoElement {
    let drawn = draws_caption_buttons(
        cfg!(target_os = "windows"),
        cfg!(target_os = "linux"),
        window.window_decorations(),
    );
    let can_minimize = !cfg!(target_os = "linux") || window.window_controls().minimize;
    let content = toolbar_content().child("WyVPN").when(drawn, |this| {
        this.child(
            h_flex()
                .ml_auto()
                .h_full()
                .when(can_minimize, |this| {
                    this.child(caption_button(Caption::Minimize))
                })
                .child(caption_button(Caption::Close)),
        )
    });
    TitleBar::new()
        .window_controls(false)
        .pl(px(0.))
        .child(content)
}

pub(crate) fn toolbar_content() -> Div {
    h_flex()
        .size_full()
        .items_center()
        .pl(px(TOOLBAR_INSET))
        // The bar's own double-click handler zooms the window on Linux and macOS.
        .on_mouse_up(MouseButton::Left, |event, _, cx| {
            if event.click_count >= 2 {
                cx.stop_propagation();
            }
        })
}

fn caption_button(kind: Caption) -> impl IntoElement {
    let (id, label, glyph, area) = match kind {
        Caption::Minimize => ("minimize", "Minimize", "—", WindowControlArea::Min),
        Caption::Close => ("close", "Close", "✕", WindowControlArea::Close),
    };
    let windows = cfg!(target_os = "windows");
    div()
        .id(id)
        .test_support()
        .aria_label(label)
        .w(px(CAPTION_BUTTON_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .when(windows, |this| this.window_control_area(area))
        .when(!windows, |this| {
            this.on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                match kind {
                    Caption::Minimize => window.minimize_window(),
                    Caption::Close => shell::close_main(window),
                }
            })
        })
        .hover(move |style| match kind {
            Caption::Minimize => style.bg(gpui_kit::hsla(0., 0., 0.5, 0.2)),
            Caption::Close => style
                .bg(gpui_kit::rgb(0xc42b1c))
                .text_color(gpui_kit::white()),
        })
        .child(glyph)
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
        window_decorations: Some(WindowDecorations::Server),
        window_min_size: cfg!(target_os = "linux").then(|| size(px(width), px(height))),
        app_id: Some("com.aprdth.wyvpn.native-spike".into()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Tiling;

    use super::*;

    fn client() -> Decorations {
        Decorations::Client {
            tiling: Tiling::default(),
        }
    }

    #[test]
    fn windows_always_draws_its_caption_buttons() {
        assert!(draws_caption_buttons(true, false, Decorations::Server));
    }

    #[test]
    fn linux_draws_buttons_only_under_client_decorations() {
        assert!(draws_caption_buttons(false, true, client()));
        assert!(!draws_caption_buttons(false, true, Decorations::Server));
    }

    #[test]
    fn macos_never_draws_caption_buttons() {
        assert!(!draws_caption_buttons(false, false, client()));
        assert!(!draws_caption_buttons(false, false, Decorations::Server));
    }
}
