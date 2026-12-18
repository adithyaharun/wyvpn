use std::ffi::OsStr;
use std::mem;

#[cfg(target_os = "macos")]
use gpui_kit::ActivationPolicy;
use gpui_kit::{App, AppContext as _, Global, WeakEntity, Window};

use crate::app::AppState;
use crate::root::MainView;
use crate::{motion, view};

pub const AUTOSTART_ARG: &str = "--autostart";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePromptOutcome {
    Available,
    UpToDate,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowRequest {
    Licenses,
    UpdatePrompt { outcome: UpdatePromptOutcome },
}

#[derive(Debug, Default)]
pub struct WindowRequests(Vec<WindowRequest>);

impl WindowRequests {
    pub fn push(&mut self, request: WindowRequest) {
        if !self.0.contains(&request) {
            self.0.push(request);
        }
    }

    pub fn take(&mut self) -> Vec<WindowRequest> {
        mem::take(&mut self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    KeepRunning,
    Quit,
}

pub fn close_outcome(tray: bool) -> CloseOutcome {
    if tray {
        CloseOutcome::KeepRunning
    } else {
        CloseOutcome::Quit
    }
}

pub fn failed_open_exit_code(tray: bool) -> Option<i32> {
    (!tray).then_some(1)
}

pub fn starts_visible(tray: bool, autostarted: bool) -> bool {
    !tray || !autostarted
}

pub fn is_autostart<S: AsRef<OsStr>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().any(|arg| arg.as_ref() == AUTOSTART_ARG)
}

#[derive(Default)]
struct Shell {
    tray: bool,
    opening: bool,
    requests: WindowRequests,
    view: Option<WeakEntity<MainView>>,
    quit_requested: bool,
}

impl Global for Shell {}

pub fn init(tray: bool, cx: &mut App) {
    cx.default_global::<Shell>().tray = tray;
    cx.on_window_closed(|cx, _| window_closed(cx)).detach();
}

pub fn start(autostarted: bool, cx: &mut App) {
    if starts_visible(cx.default_global::<Shell>().tray, autostarted) {
        show_main(cx);
    } else {
        set_dock_visible(false, cx);
    }
}

pub fn show_main_with(request: WindowRequest, cx: &mut App) {
    let live = cx
        .default_global::<Shell>()
        .view
        .as_ref()
        .and_then(WeakEntity::upgrade);
    match live {
        Some(view) => view.update(cx, |view, cx| view.receive(request, cx)),
        None => cx.default_global::<Shell>().requests.push(request),
    }
    show_main(cx);
}

pub fn register_view(view: WeakEntity<MainView>, cx: &mut App) {
    cx.default_global::<Shell>().view = Some(view);
}

pub fn quit_requested(cx: &mut App) -> bool {
    cx.default_global::<Shell>().quit_requested
}

fn quit(cx: &mut App) {
    cx.default_global::<Shell>().quit_requested = true;
    cx.quit();
}

pub fn take_window_requests(cx: &mut App) -> Vec<WindowRequest> {
    cx.default_global::<Shell>().requests.take()
}

pub fn show_main(cx: &mut App) {
    let Some(state) = cx.try_global::<AppState>().cloned() else {
        return;
    };
    set_dock_visible(true, cx);
    cx.activate(true);
    if let Some(window) = cx.windows().into_iter().next() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let shell = cx.default_global::<Shell>();
    if mem::replace(&mut shell.opening, true) {
        return;
    }
    motion::refresh(cx);
    let options = view::window_options(cx);
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| MainView::new(state.store, state.toasts, state.controller, window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opened.await;
        cx.update(|cx| {
            cx.default_global::<Shell>().opening = false;
            if let Err(error) = result {
                eprintln!("main window unavailable: {error}");
                open_failed(cx);
            }
        });
    })
    .detach();
}

pub fn close_main(window: &mut Window) {
    window.remove_window();
}

pub(crate) fn open_failed(cx: &mut App) {
    let tray = cx.default_global::<Shell>().tray;
    match failed_open_exit_code(tray) {
        Some(code) => std::process::exit(code),
        None => {
            cx.default_global::<Shell>().requests.take();
            set_dock_visible(false, cx);
        }
    }
}

fn window_closed(cx: &mut App) {
    if !cx.windows().is_empty() {
        return;
    }
    let shell = cx.default_global::<Shell>();
    shell.requests.take();
    shell.view = None;
    let outcome = close_outcome(shell.tray);
    match outcome {
        CloseOutcome::KeepRunning => set_dock_visible(false, cx),
        CloseOutcome::Quit => quit(cx),
    }
}

#[cfg(target_os = "macos")]
fn set_dock_visible(visible: bool, cx: &mut App) {
    cx.set_activation_policy(if visible {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    });
}

#[cfg(not(target_os = "macos"))]
fn set_dock_visible(_: bool, _: &mut App) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_keeps_running_with_a_tray_and_quits_without() {
        assert_eq!(close_outcome(true), CloseOutcome::KeepRunning);
        assert_eq!(close_outcome(false), CloseOutcome::Quit);
    }

    #[test]
    fn a_failed_window_open_exits_only_without_a_tray() {
        assert_eq!(failed_open_exit_code(false), Some(1));
        assert_eq!(failed_open_exit_code(true), None);
    }

    #[test]
    fn autostart_with_a_tray_starts_hidden() {
        assert!(!starts_visible(true, true));
    }

    #[test]
    fn normal_launch_starts_visible() {
        assert!(starts_visible(true, false));
        assert!(starts_visible(false, false));
    }

    #[test]
    fn autostart_without_a_tray_still_shows_the_window() {
        assert!(starts_visible(false, true));
    }

    #[test]
    fn autostart_is_detected_from_arguments() {
        assert!(is_autostart(["wyvpn", "--autostart"]));
        assert!(!is_autostart(["wyvpn", "--autostart=1", "autostart"]));
        assert!(!is_autostart(std::iter::empty::<&str>()));
    }

    #[test]
    fn window_requests_drain_in_order() {
        let mut requests = WindowRequests::default();
        requests.push(WindowRequest::Licenses);
        requests.push(WindowRequest::UpdatePrompt {
            outcome: UpdatePromptOutcome::Available,
        });
        assert_eq!(
            requests.take(),
            vec![
                WindowRequest::Licenses,
                WindowRequest::UpdatePrompt {
                    outcome: UpdatePromptOutcome::Available
                }
            ]
        );
    }

    #[test]
    fn a_repeated_window_request_is_kept_once() {
        let mut requests = WindowRequests::default();
        requests.push(WindowRequest::Licenses);
        requests.push(WindowRequest::Licenses);
        assert_eq!(requests.take(), vec![WindowRequest::Licenses]);
    }

    #[test]
    fn window_requests_are_empty_after_a_take() {
        let mut requests = WindowRequests::default();
        requests.push(WindowRequest::Licenses);
        requests.take();
        assert!(requests.take().is_empty());
    }
}
