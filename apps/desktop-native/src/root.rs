use gpui_kit::base::v_flex;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyView, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div,
};
use wyvpn_desktop_core::availability::{Screen, screen};
use wyvpn_desktop_core::error::sanitize;
use wyvpn_desktop_core::errors::describe;
use wyvpn_desktop_core::toast::ErrorDetails;
use wyvpn_ipc::ConnectionState;

use crate::controller::Controller;
use crate::error_boundary::ErrorBoundary;
use crate::shell::{self, WindowRequest};
use crate::store::DaemonStore;
use crate::theme;
use crate::toasts::Toasts;
use crate::view::title_bar;

pub struct MainView {
    body: Entity<ErrorBoundary>,
    toasts: Entity<Toasts>,
    requests: Vec<WindowRequest>,
}

impl MainView {
    pub fn new(
        store: Entity<DaemonStore>,
        toasts: Entity<Toasts>,
        controller: Controller,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::follow_appearance(window, cx);
        // On Linux the compositor's decoration choice arrives through the appearance callback.
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        shell::register_view(cx.weak_entity(), cx);
        let requests = shell::take_window_requests(cx);
        let reporter = toasts.clone();
        let body = cx.new(|cx| {
            ErrorBoundary::new(
                move |_, cx| {
                    Ok(AnyView::from(cx.new(|cx| {
                        Skeleton::new(store.clone(), controller.clone(), cx)
                    })))
                },
                move |message, cx| {
                    reporter.update(cx, |toasts, cx| {
                        toasts.report(
                            ErrorDetails {
                                name: "Error".to_owned(),
                                message: message.to_string(),
                                stack: None,
                            },
                            cx,
                        );
                    });
                },
                window,
                cx,
            )
        });
        Self {
            body,
            toasts,
            requests,
        }
    }

    pub fn receive(&mut self, request: WindowRequest, cx: &mut Context<Self>) {
        if !self.requests.contains(&request) {
            self.requests.push(request);
        }
        cx.notify();
    }

    pub fn requests(&self) -> &[WindowRequest] {
        &self.requests
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .relative()
            .size_full()
            .child(title_bar(window))
            .child(div().flex_1().child(self.body.clone()))
            .child(self.toasts.clone())
    }
}

struct Skeleton {
    store: Entity<DaemonStore>,
    controller: Controller,
}

impl Skeleton {
    fn new(store: Entity<DaemonStore>, controller: Controller, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store, controller }
    }
}

impl Render for Skeleton {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let daemon = self.store.read(cx);
        let banner: Option<SharedString> = daemon
            .store()
            .last_error()
            .map(|error| describe(error).into());
        let state = daemon.state();
        let heading: SharedString = match screen(&state.availability) {
            Screen::Main { outdated: None } => "Service available".into(),
            Screen::Main { outdated: Some(_) } => "Service available but outdated".into(),
            Screen::Incompatible { .. } => "Service is incompatible".into(),
            Screen::NotPermitted => "Not permitted to reach the service".into(),
            Screen::Setup { .. } => "Service needs setup".into(),
            Screen::Starting { .. } => "Service is starting".into(),
            Screen::Unavailable { socket } => format!("Service unavailable ({socket})").into(),
        };
        let rows: Vec<SharedString> = state
            .profiles
            .iter()
            .map(|profile| {
                let status = state
                    .status(&profile.id)
                    .map_or(ConnectionState::Disconnected, |status| status.state);
                format!("{}: {}", sanitize(&profile.name), state_label(status)).into()
            })
            .collect();

        v_flex()
            .p_4()
            .gap_3()
            .children(banner.map(|message| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .id("error-banner")
                            .test_support()
                            .aria_label(message.clone())
                            .child(message),
                    )
                    .child(
                        Button::new("dismiss-error")
                            .label("Dismiss")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.controller.dismiss_error(cx);
                            })),
                    )
            }))
            .child(
                div()
                    .id("availability")
                    .test_support()
                    .aria_label(heading.clone())
                    .child(heading),
            )
            .children(rows.into_iter().enumerate().map(|(index, row)| {
                div()
                    .id(("profile", index))
                    .test_support()
                    .aria_label(row.clone())
                    .child(row)
            }))
    }
}

fn state_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Disconnected => "Disconnected",
        ConnectionState::Connecting => "Connecting",
        ConnectionState::Connected => "Connected",
        ConnectionState::Disconnecting => "Disconnecting",
        ConnectionState::Error => "Error",
    }
}
