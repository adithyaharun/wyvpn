mod tray;

use gpui_kit::{App, AppContext as _, QuitMode, TaskExt};
use tokio::sync::mpsc::unbounded_channel;
use wyvpn_app_native::app::{self, AppState};
use wyvpn_app_native::icons::AppAssets;
use wyvpn_app_native::root::MainView;
use wyvpn_app_native::{events, motion, runtime, theme, view};
use wyvpn_desktop_core::settings::Settings;

use tray::TrayCommand;

fn main() {
    let application = gpui_kit::application()
        .with_assets(AppAssets)
        .with_quit_mode(QuitMode::Explicit);
    application.on_reopen(open_main_window);
    application.run(|cx| {
        gpui_kit::init(cx);
        runtime::init(cx);
        theme::init(cx);
        cx.set_app_identity("com.aprdth.wyvpn.native-spike", "WyVPN");

        let settings = app::settings_path(|name| std::env::var_os(name))
            .map(|path| Settings::load(&path))
            .unwrap_or_default();
        let state = app::build(wyvpn_ipc::socket_path(), settings, cx);
        events::start(&state.controller, cx);
        start_tray(cx);
        open_main_window(cx);
    });
}

fn open_main_window(cx: &mut App) {
    let Some(state) = cx.try_global::<AppState>().cloned() else {
        return;
    };
    cx.activate(true);
    if let Some(window) = cx.windows().into_iter().next() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    motion::refresh(cx);
    let options = view::window_options(cx);
    gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| MainView::new(state.store, state.toasts, state.controller, window, cx))
    })
    .detach_and_log_err(cx);
}

fn start_tray(cx: &mut App) {
    let (tx, mut rx) = unbounded_channel();
    let tray = match tray::spawn(tx) {
        Ok(tray) => tray,
        Err(error) => {
            eprintln!("tray unavailable: {error}");
            cx.set_quit_mode(QuitMode::LastWindowClosed);
            return;
        }
    };
    cx.spawn(async move |cx| {
        let tray = tray;
        while let Some(command) = rx.recv().await {
            match command {
                TrayCommand::Show => cx.update(open_main_window),
                TrayCommand::Quit => break,
            }
        }
        drop(tray);
        cx.update(|cx| cx.quit());
    })
    .detach();
}
