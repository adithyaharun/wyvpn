use std::collections::HashMap;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    TestSupportExt as _, Window, WindowId, div,
};
use wyvpn_desktop_core::toast::{ErrorDetails, Hold, Queue, Toast, ToastId};

#[derive(Default)]
pub struct Toasts {
    queue: Queue,
    timer: Option<Task<()>>,
    focus: HashMap<ToastId, (WindowId, FocusHandle, [Subscription; 2])>,
}

impl Toasts {
    pub fn items(&self) -> &[Toast] {
        self.queue.items()
    }

    pub fn report(&mut self, details: ErrorDetails, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.queue.report(details, None, now);
        self.rearm(cx);
        cx.notify();
    }

    pub fn dismiss(&mut self, id: ToastId, cx: &mut Context<Self>) {
        self.queue.dismiss(id);
        self.rearm(cx);
        cx.notify();
    }

    pub fn hold(&mut self, id: ToastId, hold: Hold, active: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if active {
            self.queue.pause(id, hold, now);
        } else {
            self.queue.resume(id, hold, now);
        }
        self.rearm(cx);
        cx.notify();
    }

    fn track_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live: Vec<ToastId> = self.queue.items().iter().map(|toast| toast.id).collect();
        let window_id = window.window_handle().window_id();
        self.focus.retain(|id, _| live.contains(id));
        let now = cx.background_executor().now();
        for id in live {
            if let Some((owner, _, _)) = self.focus.get(&id) {
                if *owner == window_id {
                    continue;
                }
                self.focus.remove(&id);
                self.queue.resume(id, Hold::Focus, now);
                self.rearm(cx);
            }
            let handle = cx.focus_handle();
            let entered = cx.on_focus_in(&handle, window, move |this, _, cx| {
                this.hold(id, Hold::Focus, true, cx);
            });
            let left = cx.on_focus_out(&handle, window, move |this, _, _, cx| {
                this.hold(id, Hold::Focus, false, cx);
            });
            self.focus.insert(id, (window_id, handle, [entered, left]));
        }
    }

    fn rearm(&mut self, cx: &mut Context<Self>) {
        self.timer = self.queue.next_deadline().map(|deadline| {
            cx.spawn(async move |this, cx| {
                let wait = cx.update(|cx| {
                    deadline.saturating_duration_since(cx.background_executor().now())
                });
                cx.background_executor().timer(wait).await;
                this.update(cx, |this, cx| {
                    this.queue.expire(cx.background_executor().now());
                    this.rearm(cx);
                    cx.notify();
                })
                .ok();
            })
        });
    }
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.track_focus(window, cx);
        let theme = cx.theme();
        let (surface, border, danger) = (theme.popover, theme.border, theme.danger);
        div()
            .absolute()
            .bottom_3()
            .left_3()
            .right_3()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.queue.items().iter().map(|toast| {
                let id = toast.id;
                let message: SharedString = toast.details.message.clone().into();
                let mut dismiss = div().id(("dismiss-focus", id));
                if let Some((_, handle, _)) = self.focus.get(&id) {
                    dismiss = dismiss.track_focus(handle);
                }
                div()
                    .id(("toast", id))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.hold(id, Hold::Hover, *hovered, cx);
                    }))
                    .test_support()
                    .aria_label(message.clone())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .bg(surface)
                    .text_color(danger)
                    .child(message)
                    .child(
                        dismiss.child(
                            Button::new(("dismiss", id))
                                .label("Dismiss")
                                .on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx))),
                        ),
                    )
            }))
    }
}
