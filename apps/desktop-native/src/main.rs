mod tray;

use gpui_kit::{App, QuitMode};
use tokio::sync::mpsc::unbounded_channel;
use wyvpn_app_native::app;
use wyvpn_app_native::icons::AppAssets;
use wyvpn_app_native::single_instance::{self, Acquired, Endpoint};
use wyvpn_app_native::{events, runtime, shell, theme};
use wyvpn_desktop_core::settings::Settings;

use tray::TrayCommand;

fn main() {
    let instance = claim_instance();
    let autostarted = shell::is_autostart(std::env::args_os().skip(1));
    let application = gpui_kit::application()
        .with_assets(AppAssets)
        .with_quit_mode(QuitMode::Explicit);
    application.on_reopen(shell::show_main);
    application.run(move |cx| {
        gpui_kit::init(cx);
        runtime::init(cx);
        theme::init(cx);
        cx.set_app_identity("com.aprdth.wyvpn.native-spike", "WyVPN");

        let settings = app::settings_path(|name| std::env::var_os(name))
            .map(|path| Settings::load(&path))
            .unwrap_or_default();
        let state = app::build(wyvpn_ipc::socket_path(), settings, cx);
        events::start(&state.controller, cx);
        let tray = start_tray(cx);
        shell::init(tray, cx);
        #[cfg(target_os = "macos")]
        wyvpn_app_native::menus::install(cx);
        if let Some(instance) = instance {
            single_instance::forward(instance, cx).detach();
        }
        shell::start(autostarted, cx);
    });
}

fn claim_instance() -> Option<single_instance::Instance> {
    let endpoint = match Endpoint::current() {
        Ok(endpoint) => endpoint,
        Err(error) => {
            eprintln!("single instance unavailable: {error}");
            return None;
        }
    };
    match single_instance::acquire(&endpoint, single_instance::grant_foreground) {
        Acquired::Primary(instance) => Some(instance),
        Acquired::Standalone => None,
        Acquired::Notified => std::process::exit(0),
        Acquired::Unreachable => std::process::exit(1),
    }
}

fn start_tray(cx: &mut App) -> bool {
    let (tx, mut rx) = unbounded_channel();
    let tray = match tray::spawn(tx) {
        Ok(tray) => tray,
        Err(error) => {
            eprintln!("tray unavailable: {error}");
            return false;
        }
    };
    cx.spawn(async move |cx| {
        let tray = tray;
        while let Some(command) = rx.recv().await {
            match command {
                TrayCommand::Show => cx.update(shell::show_main),
                TrayCommand::Quit => break,
            }
        }
        drop(tray);
        cx.update(|cx| cx.quit());
    })
    .detach();
    true
}
