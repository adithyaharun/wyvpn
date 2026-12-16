mod runtime;
mod tray;
mod view;

use std::time::Duration;

use gpui_kit::{App, AppContext, Entity, Global, QuitMode, TaskExt};
use tokio::sync::mpsc::unbounded_channel;

use tray::TrayCommand;
use view::Spike;

struct MainState(Entity<Spike>);

impl Global for MainState {}

fn main() {
    let app = gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(|cx| {
        if let Some(state) = cx.try_global::<MainState>() {
            open_main_window(state.0.clone(), cx);
        }
    });
    app.run(|cx| {
        gpui_kit::init(cx);
        runtime::init(cx);
        cx.set_app_identity("com.aprdth.wyvpn.native-spike", "WyVPN");

        let state = cx.new(|_| Spike::default());
        start_ticker(state.clone(), cx);
        start_tray(state.clone(), cx);
        cx.set_global(MainState(state.clone()));
        open_main_window(state, cx);
    });
}

fn open_main_window(state: Entity<Spike>, cx: &mut App) {
    cx.activate(true);
    if let Some(window) = cx.windows().into_iter().next() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let options = view::window_options(cx);
    gpui_kit::open_window(options, cx, move |_, _| state).detach_and_log_err(cx);
}

fn start_ticker(state: Entity<Spike>, cx: &mut App) {
    let (tx, mut rx) = unbounded_channel();
    runtime::spawn(cx, async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            if tx.send(()).is_err() {
                break;
            }
        }
    });
    cx.spawn(async move |cx| {
        while rx.recv().await.is_some() {
            state.update(cx, |spike, cx| {
                spike.ticks += 1;
                cx.notify();
            });
        }
    })
    .detach();
}

fn start_tray(state: Entity<Spike>, cx: &mut App) {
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
                TrayCommand::Show => cx.update(|cx| open_main_window(state.clone(), cx)),
                TrayCommand::Quit => break,
            }
        }
        drop(tray);
        cx.update(|cx| cx.quit());
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, TestAppContext, px, size};

    use crate::view::{Spike, WINDOW_SIZE};

    #[gpui_kit::test]
    fn clicking_the_button_updates_the_label(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut spike = None;
        let (width, height) = WINDOW_SIZE;
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            let view = cx.new(|_| Spike::default());
            spike = Some(view.clone());
            Root::new(view, window, cx)
        });
        let spike = spike.expect("window built");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("clicked").label(), Some("Clicked 0 times"));
            window.click("click", cx);
            assert_eq!(window.find("clicked").label(), Some("Clicked 1 times"));
        })
        .unwrap();

        cx.update(|cx| assert_eq!(spike.read(cx).clicks, 1));
    }
}
