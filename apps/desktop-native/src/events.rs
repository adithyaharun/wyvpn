use gpui_kit::{App, Task};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use wyvpn_desktop_core::bridge::{BridgeMsg, EventConfig};

use crate::controller::Controller;
use crate::runtime;

pub fn start(controller: &Controller, cx: &mut App) {
    let (tx, rx) = unbounded_channel();
    let bridge = controller.bridge().clone();
    runtime::spawn(cx, async move {
        bridge.run_events(tx, EventConfig::default()).await;
    })
    .detach();
    drain(controller.clone(), rx, cx).detach();
}

pub fn drain(
    controller: Controller,
    mut rx: UnboundedReceiver<BridgeMsg>,
    cx: &mut App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Some(msg) = rx.recv().await {
            controller.apply(msg, cx);
        }
    })
}
