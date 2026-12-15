use std::future::Future;

use gpui_kit::{App, Global};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

pub struct Tokio {
    runtime: Runtime,
}

impl Global for Tokio {}

pub fn init(cx: &mut App) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("wyvpn-tokio")
        .enable_all()
        .build()
        .expect("tokio runtime");
    cx.set_global(Tokio { runtime });
}

pub fn spawn<F>(cx: &App, future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    cx.global::<Tokio>().runtime.spawn(future)
}
