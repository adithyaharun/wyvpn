// Adapted from gpui_tokio (Apache-2.0, Zed Industries); see NOTICE.
use std::future::Future;

use gpui_kit::{App, AppContext as _, Global, Task};
use tokio::runtime::{Handle, Runtime};
use tokio::task::{AbortHandle, JoinError};

pub struct Tokio {
    runtime: Runtime,
}

impl Global for Tokio {}

struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn init(cx: &mut App) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("wyvpn-tokio")
        .enable_all()
        .build()
        .expect("tokio runtime");
    cx.set_global(Tokio { runtime });
}

pub fn handle(cx: &App) -> Handle {
    cx.global::<Tokio>().runtime.handle().clone()
}

pub fn spawn<F>(cx: &App, future: F) -> Task<Result<F::Output, JoinError>>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let join = cx.global::<Tokio>().runtime.spawn(future);
    let guard = AbortOnDrop(join.abort_handle());
    cx.background_spawn(async move {
        let _guard = guard;
        join.await
    })
}
