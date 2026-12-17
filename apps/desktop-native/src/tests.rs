use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyView, AppContext as _, AssetSource as _, Context, Decorations, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestAppContext, TestSupportExt as _, Window, WindowAppearance, div, px, size,
};
use tokio::sync::mpsc::unbounded_channel;
use wyvpn_desktop_core::bridge::{BridgeMsg, DaemonAvailability};
use wyvpn_desktop_core::reducer::Effect;
use wyvpn_desktop_core::settings::Settings;
use wyvpn_desktop_core::toast::{Hold, TOAST_LIFETIME};
use wyvpn_ipc::{AuthMode, ConnectionState, ConnectionStatus, Event, ProfileSummary, Transport};

use crate::app::{self, AppState};
use crate::error_boundary::ErrorBoundary;
use crate::icons::{AppAssets, USED};
use crate::root::MainView;
use crate::theme::{self, FONT_SIZE, Tokens};
use crate::view::WINDOW_SIZE;
use crate::{events, motion, runtime};

fn setup(cx: &mut TestAppContext) -> AppState {
    cx.update(|cx| {
        gpui_kit::init(cx);
        runtime::init(cx);
        theme::init(cx);
        app::build(
            "/nonexistent/wyvpn.sock".to_owned(),
            Settings::default(),
            cx,
        )
    })
}

fn profile(id: &str, name: &str) -> ProfileSummary {
    ProfileSummary {
        id: id.to_owned(),
        name: name.to_owned(),
        server_name: "gw".to_owned(),
        server_host: "vpn.example.com".to_owned(),
        user: "alice".to_owned(),
        auth_mode: AuthMode::Pin,
        transports: vec![Transport::WireGuard],
        imported_name: None,
    }
}

fn connected(id: &str) -> ConnectionStatus {
    ConnectionStatus {
        state: ConnectionState::Connected,
        ..ConnectionStatus::disconnected(id)
    }
}

fn open_main(cx: &mut TestAppContext, state: &AppState) -> gpui_kit::WindowHandle<Root> {
    let (store, toasts) = (state.store.clone(), state.toasts.clone());
    let controller = state.controller.clone();
    let (width, height) = WINDOW_SIZE;
    cx.open_window(size(px(width), px(height)), move |window, cx| {
        let view = cx.new(|cx| MainView::new(store, toasts, controller, window, cx));
        Root::new(view, window, cx)
    })
}

#[gpui_kit::test]
fn bridge_messages_update_the_store_and_the_view(cx: &mut TestAppContext) {
    let state = setup(cx);
    let window = open_main(cx, &state);
    let (tx, rx) = unbounded_channel();
    cx.update(|cx| events::drain(state.controller.clone(), rx, cx).detach());

    tx.send(BridgeMsg::Profiles(vec![profile("p1", "Office")]))
        .unwrap();
    tx.send(BridgeMsg::Statuses(vec![connected("p1")])).unwrap();
    tx.send(BridgeMsg::Event(Event::Stats {
        profile_id: "p1".to_owned(),
        rx_bytes: 10,
        tx_bytes: 20,
    }))
    .unwrap();
    cx.run_until_parked();

    state.store.read_with(cx, |store, _| {
        let status = store.state().status("p1").unwrap();
        assert_eq!(status.state, ConnectionState::Connected);
        assert_eq!((status.rx_bytes, status.tx_bytes), (10, 20));
        assert_eq!(store.state().profiles[0].name, "Office");
    });

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("availability").label(),
            Some("Service unavailable (/nonexistent/wyvpn.sock)")
        );
        assert_eq!(
            window.find(("profile", 0usize)).label(),
            Some("Office: Connected")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn availability_message_switches_the_screen(cx: &mut TestAppContext) {
    let state = setup(cx);
    let window = open_main(cx, &state);
    let (tx, rx) = unbounded_channel();
    cx.update(|cx| events::drain(state.controller.clone(), rx, cx).detach());
    cx.executor().allow_parking();

    tx.send(BridgeMsg::Availability(DaemonAvailability::Available))
        .unwrap();
    cx.run_until_parked();

    state.store.read_with(cx, |store, _| {
        assert!(store.state().availability.available);
        assert_eq!(store.state().availability.socket, "/nonexistent/wyvpn.sock");
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("availability").label(),
            Some("Service available")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn controller_error_becomes_a_banner_not_a_toast(cx: &mut TestAppContext) {
    let state = setup(cx);
    let window = open_main(cx, &state);
    cx.executor().allow_parking();

    let task = cx.update(|cx| state.controller.connect("p1".to_owned(), None, cx));
    let result = cx.foreground_executor().block_test(task);
    assert_eq!(result.unwrap_err().code, "daemon_unavailable");
    cx.run_until_parked();

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.find_by_label("The WyVPN service isn't running. Start wyvpnd and try again.");
        window.find("error-banner");
    })
    .unwrap();
    state
        .toasts
        .read_with(cx, |toasts, _| assert!(toasts.items().is_empty()));
    state.store.read_with(cx, |store, _| {
        assert!(store.store().last_error().is_some());
        assert_eq!(store.store().busy("p1"), None);
    });
}

#[gpui_kit::test]
fn daemon_unavailable_during_refresh_is_not_reported(cx: &mut TestAppContext) {
    let state = setup(cx);
    cx.executor().allow_parking();

    let task = cx.update(|cx| state.controller.refresh(cx));
    cx.foreground_executor().block_test(task);
    cx.run_until_parked();

    state.toasts.read_with(cx, |toasts, _| {
        assert!(toasts.items().is_empty());
    });
    state.store.read_with(cx, |store, _| {
        assert!(store.store().last_error().is_none());
    });
}

#[gpui_kit::test]
fn toasts_expire_on_their_deadline(cx: &mut TestAppContext) {
    let state = setup(cx);
    state.toasts.update(cx, |toasts, cx| {
        toasts.report(
            wyvpn_desktop_core::toast::ErrorDetails {
                name: "Error".to_owned(),
                message: "first".to_owned(),
                stack: None,
            },
            cx,
        );
    });
    cx.run_until_parked();
    state
        .toasts
        .read_with(cx, |toasts, _| assert_eq!(toasts.items().len(), 1));

    cx.executor()
        .advance_clock(TOAST_LIFETIME + Duration::from_millis(1));
    cx.run_until_parked();
    state
        .toasts
        .read_with(cx, |toasts, _| assert!(toasts.items().is_empty()));
}

#[gpui_kit::test]
fn theme_switches_with_the_window_appearance(cx: &mut TestAppContext) {
    let state = setup(cx);
    let window = open_main(cx, &state);
    cx.update(|cx| {
        assert_eq!(*cx.global::<Tokens>(), Tokens::light());
        assert_eq!(cx.theme().background, Tokens::light().paper);
        assert_eq!(cx.theme().font_size, px(FONT_SIZE));
        theme::apply_appearance(WindowAppearance::Dark, cx);
        assert!(Theme::global(cx).is_dark());
        assert_eq!(*cx.global::<Tokens>(), Tokens::dark());
        assert_eq!(cx.theme().background, Tokens::dark().paper);
        assert_eq!(cx.theme().danger, Tokens::dark().error);
    });

    cx.simulate_window_decorations_change(window.into(), Decorations::Server);
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(!Theme::global(cx).is_dark());
        assert_eq!(*cx.global::<Tokens>(), Tokens::light());
        assert_eq!(cx.theme().background, Tokens::light().paper);
        assert_eq!(cx.theme().font_size, px(FONT_SIZE));
    });
}

#[gpui_kit::test]
fn text_size_defaults_to_13_px(cx: &mut TestAppContext) {
    let state = setup(cx);
    let window = open_main(cx, &state);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.rem_size(), px(13.));
        assert!(
            cx.theme().font_family.contains("SystemUIFont") || !cx.theme().font_family.is_empty()
        );
    })
    .unwrap();
}

struct SpinnerHost;

impl Render for SpinnerHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        motion::Spinner::new("spinner")
    }
}

fn frames_requested_by_spinner(cx: &mut TestAppContext, reduce: bool) -> usize {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(reduce);
    });
    let window = cx.open_window(size(px(100.), px(100.)), |_, _| SpinnerHost);
    cx.run_until_parked();
    window
        .update(cx, |_, window, cx| window.simulate_next_frame(cx))
        .unwrap()
}

#[gpui_kit::test]
fn spinner_is_static_under_reduced_motion(cx: &mut TestAppContext) {
    assert_eq!(frames_requested_by_spinner(cx, true), 0);
}

#[gpui_kit::test]
fn spinner_animates_otherwise(cx: &mut TestAppContext) {
    assert!(frames_requested_by_spinner(cx, false) > 0);
}

#[gpui_kit::test]
fn sheet_transitions_are_instant_under_reduced_motion(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_reduce_motion(false);
        assert_eq!(
            motion::sheet_duration(false, cx),
            Duration::from_millis(180)
        );
        assert_eq!(motion::sheet_duration(true, cx), Duration::from_millis(140));
        cx.set_reduce_motion(true);
        assert_eq!(motion::sheet_duration(false, cx), Duration::ZERO);
        assert_eq!(motion::sheet_duration(true, cx), Duration::ZERO);
    });
}

#[test]
fn gsettings_false_means_reduced_motion() {
    assert!(motion::animations_disabled("false\n"));
    assert!(!motion::animations_disabled("true\n"));
    assert!(!motion::animations_disabled(""));
}

struct Recovered;

impl Render for Recovered {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("recovered")
            .test_support()
            .aria_label("Recovered")
            .child("Recovered")
    }
}

struct BoundaryHost {
    boundary: gpui_kit::Entity<ErrorBoundary>,
}

impl Render for BoundaryHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.boundary.clone())
    }
}

#[gpui_kit::test]
fn error_boundary_shows_a_fallback_and_try_again_rebuilds(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let broken = Rc::new(Cell::new(true));
    let reported = Rc::new(RefCell::new(Vec::<SharedString>::new()));
    let mut boundary = None;
    let window = cx.open_window(size(px(300.), px(200.)), |window, cx| {
        let broken = broken.clone();
        let reported = reported.clone();
        let entity = cx.new(|cx| {
            ErrorBoundary::new(
                move |_, cx| {
                    if broken.get() {
                        Err("view broke".into())
                    } else {
                        Ok(AnyView::from(cx.new(|_| Recovered)))
                    }
                },
                move |message, _| reported.borrow_mut().push(message),
                window,
                cx,
            )
        });
        boundary = Some(entity.clone());
        let host = cx.new(|_| BoundaryHost { boundary: entity });
        Root::new(host, window, cx)
    });
    let boundary = boundary.expect("boundary built");

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("boundary-message").label(),
            Some("This view couldn't be shown.")
        );
        assert!(window.try_find("recovered").is_none());
    })
    .unwrap();
    assert_eq!(reported.borrow().as_slice(), ["view broke"]);
    cx.update(|cx| assert!(boundary.read(cx).failed()));

    broken.set(false);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("retry", cx);
        window.render_frame(cx);
        assert_eq!(window.find("recovered").label(), Some("Recovered"));
        assert!(window.try_find("boundary-message").is_none());
    })
    .unwrap();
    cx.update(|cx| assert!(!boundary.read(cx).failed()));
}

#[test]
fn every_icon_the_ui_uses_is_bundled() {
    for icon in USED {
        let path = icon.path();
        let bytes = AppAssets
            .load(&path)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        assert!(bytes.is_some_and(|bytes| !bytes.is_empty()), "{path}");
    }
}

#[gpui_kit::test]
fn a_reopened_window_starts_with_its_own_appearance(cx: &mut TestAppContext) {
    let state = setup(cx);
    cx.update(|cx| theme::apply_appearance(WindowAppearance::Dark, cx));
    open_main(cx, &state);
    cx.update(|cx| assert_eq!(*cx.global::<Tokens>(), Tokens::light()));
}

fn wait_until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) {
    cx.executor().allow_parking();
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("condition not reached");
}

#[gpui_kit::test]
fn dropping_a_busy_task_still_clears_the_busy_flag(cx: &mut TestAppContext) {
    let state = setup(cx);
    let task = cx.update(|cx| state.controller.connect("p1".to_owned(), None, cx));
    state.store.read_with(cx, |store, _| {
        assert!(store.store().busy("p1").is_some());
    });
    let second = cx.update(|cx| state.controller.connect("p1".to_owned(), None, cx));
    assert!(cx.foreground_executor().block_test(second).is_ok());
    drop(task);
    let store = state.store.clone();
    wait_until(cx, |cx| {
        store.read_with(cx, |s, _| s.store().busy("p1").is_none())
    });
}

#[gpui_kit::test]
fn dropping_a_log_refresh_finishes_the_fetch(cx: &mut TestAppContext) {
    let state = setup(cx);
    let first = cx.update(|cx| state.controller.refresh_log(cx));
    let second = cx.update(|cx| state.controller.refresh_log(cx));
    drop(first);
    cx.executor().allow_parking();
    cx.foreground_executor().block_test(second);
    state.store.update(cx, |store, cx| {
        assert!(store.edit(cx, |s| s.begin_log_fetch()));
    });
}

#[gpui_kit::test]
fn toasts_hold_while_hovered_and_resume_after(cx: &mut TestAppContext) {
    let state = setup(cx);
    let window = open_main(cx, &state);
    state.toasts.update(cx, |toasts, cx| {
        toasts.report(
            wyvpn_desktop_core::toast::ErrorDetails {
                name: "Error".to_owned(),
                message: "held".to_owned(),
                stack: None,
            },
            cx,
        );
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.hover(("toast", 1u64), cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.executor().advance_clock(TOAST_LIFETIME * 2);
    cx.run_until_parked();
    state
        .toasts
        .read_with(cx, |toasts, _| assert_eq!(toasts.items().len(), 1));

    state
        .toasts
        .update(cx, |toasts, cx| toasts.hold(1, Hold::Hover, false, cx));
    cx.executor().advance_clock(TOAST_LIFETIME);
    cx.run_until_parked();
    state
        .toasts
        .read_with(cx, |toasts, _| assert!(toasts.items().is_empty()));
}

#[gpui_kit::test]
fn store_apply_skips_unchanged_profiles_and_drops_stale_fetches(cx: &mut TestAppContext) {
    let state = setup(cx);
    let apply = |cx: &mut TestAppContext, msg: BridgeMsg| {
        state.store.update(cx, |store, cx| store.apply(msg, cx))
    };
    let profiles = vec![profile("p1", "Office")];

    assert!(apply(cx, BridgeMsg::Profiles(profiles.clone())).is_empty());
    let ticket = state.store.update(cx, |store, cx| {
        store.edit(cx, |s| s.begin_profiles_refresh())
    });
    assert!(apply(cx, BridgeMsg::Profiles(profiles.clone())).is_empty());
    let current = state.store.update(cx, |store, cx| {
        store.edit(cx, |s| s.finish_profiles_refresh(ticket, profiles.clone()))
    });
    assert!(
        current,
        "an unchanged heartbeat must not invalidate a fetch"
    );

    let ticket = state.store.update(cx, |store, cx| {
        store.edit(cx, |s| s.begin_profiles_refresh())
    });
    apply(cx, BridgeMsg::Profiles(vec![profile("p2", "Lab")]));
    let current = state.store.update(cx, |store, cx| {
        store.edit(cx, |s| s.finish_profiles_refresh(ticket, profiles.clone()))
    });
    assert!(!current);
    state.store.read_with(cx, |store, _| {
        assert_eq!(store.state().profiles[0].id, "p2");
    });

    apply(
        cx,
        BridgeMsg::Event(Event::CredentialsRequired {
            profile_id: "ghost".to_owned(),
            mode: AuthMode::Pin,
        }),
    );
    state.store.read_with(cx, |store, _| {
        assert!(store.state().pending_credentials.is_some());
    });
    apply(cx, BridgeMsg::Profiles(vec![profile("p2", "Lab")]));
    state.store.read_with(cx, |store, _| {
        assert!(store.state().pending_credentials.is_none());
    });

    let effects = apply(cx, BridgeMsg::Event(Event::ProfilesChanged));
    assert!(matches!(effects.as_slice(), [Effect::FetchProfiles(_)]));
}

#[test]
fn settings_live_next_to_the_tauri_config() {
    let path = app::settings_path(|name| match name {
        "HOME" => Some("/home/u".into()),
        "APPDATA" => Some("/appdata".into()),
        "XDG_CONFIG_HOME" => Some("relative".into()),
        _ => None,
    })
    .unwrap();
    assert!(path.ends_with("com.aprdth.wyvpn.app/settings.json"));
    assert!(!path.starts_with("relative"));
    assert!(app::settings_path(|_| None).is_none());
}
