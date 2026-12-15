use gpui_kit::base::v_flex;
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::Button;
use gpui_kit::{
    ActivationPolicy, App, Bounds, Context, IntoElement, ParentElement, Render, SharedString,
    Styled, SystemNotification, TestSupportExt, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, point, prelude::*, px, size,
};

pub const WINDOW_SIZE: (f32, f32) = (380., 560.);

#[derive(Default)]
pub struct Spike {
    pub clicks: u32,
    pub ticks: u32,
    pub dock_hidden: bool,
}

impl Spike {
    pub fn clicked_text(&self) -> SharedString {
        format!("Clicked {} times", self.clicks).into()
    }
}

impl Render for Spike {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let clicked = self.clicked_text();
        let ticks: SharedString = format!("Tokio ticks: {}", self.ticks).into();
        v_flex().size_full().child(title_bar()).child(
            v_flex()
                .p_4()
                .gap_3()
                .child(
                    div()
                        .id("clicked")
                        .test_support()
                        .aria_label(clicked.clone())
                        .child(clicked),
                )
                .child(div().child(ticks))
                .child(Button::new("click").label("Click").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.clicks += 1;
                        cx.notify();
                    },
                )))
                .child(
                    Button::new("notify")
                        .label("Send notification")
                        .on_click(|_, _, cx| notify(cx)),
                )
                .when(cfg!(target_os = "macos"), |this| {
                    this.child(
                        Button::new("dock")
                            .label("Toggle Dock icon")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dock_hidden = !this.dock_hidden;
                                cx.set_activation_policy(if this.dock_hidden {
                                    ActivationPolicy::Accessory
                                } else {
                                    ActivationPolicy::Regular
                                });
                                if !this.dock_hidden {
                                    cx.activate(true);
                                }
                            })),
                    )
                }),
        )
    }
}

fn notify(cx: &mut App) {
    cx.show_system_notification(SystemNotification {
        tag: "spike".into(),
        title: "WyVPN".into(),
        body: "Notification from the native spike".into(),
        actions: Vec::new(),
    });
}

fn title_bar() -> impl IntoElement {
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
