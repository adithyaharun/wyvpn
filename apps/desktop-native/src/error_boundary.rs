use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyView, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
};

type Build = dyn Fn(&mut Window, &mut Context<ErrorBoundary>) -> Result<AnyView, SharedString>;
type Report = dyn Fn(SharedString, &mut App);

pub struct ErrorBoundary {
    build: Box<Build>,
    report: Box<Report>,
    child: Option<AnyView>,
}

impl ErrorBoundary {
    pub fn new(
        build: impl Fn(&mut Window, &mut Context<Self>) -> Result<AnyView, SharedString> + 'static,
        report: impl Fn(SharedString, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut boundary = Self {
            build: Box::new(build),
            report: Box::new(report),
            child: None,
        };
        boundary.rebuild(window, cx);
        boundary
    }

    pub fn failed(&self) -> bool {
        self.child.is_none()
    }

    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.child = match (self.build)(window, cx) {
            Ok(child) => Some(child),
            Err(message) => {
                (self.report)(message, cx);
                None
            }
        };
        cx.notify();
    }
}

impl Render for ErrorBoundary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.child {
            Some(child) => child.clone().into_any_element(),
            None => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .id("boundary-message")
                        .test_support()
                        .aria_label("This view couldn't be shown.")
                        .child("This view couldn't be shown."),
                )
                .child(
                    Button::new("retry")
                        .label("Try again")
                        .on_click(cx.listener(|this, _, window, cx| this.rebuild(window, cx))),
                )
                .into_any_element(),
        }
    }
}
