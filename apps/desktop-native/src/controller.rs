use std::cell::RefCell;
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity, Task};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use wyvpn_desktop_core::bridge::{Bridge, BridgeMsg};
use wyvpn_desktop_core::error::CmdError;
use wyvpn_desktop_core::files::read_import_file;
use wyvpn_desktop_core::reducer::{BusyAction, Effect, SessionLog, Ticket};
use wyvpn_desktop_core::retry::RetryStore;
use wyvpn_desktop_core::settings::Settings;
use wyvpn_ipc::{ImportSource, MAX_IMPORT_BYTES, ProfileSummary, Request, Sensitive, Transport};

use crate::runtime;
use crate::store::DaemonStore;

fn detach<R: 'static>(cx: &App, work: impl Future<Output = R> + 'static) -> oneshot::Receiver<R> {
    let (tx, rx) = oneshot::channel();
    cx.spawn(async move |_| {
        let _ = tx.send(work.await);
    })
    .detach();
    rx
}

fn outcome<T: 'static>(
    cx: &App,
    work: impl Future<Output = Result<T, CmdError>> + 'static,
) -> Task<Result<T, CmdError>> {
    let rx = detach(cx, work);
    cx.spawn(async move |_| {
        rx.await
            .unwrap_or_else(|_| Err(CmdError::internal("the request was interrupted")))
    })
}

fn finished(cx: &App, work: impl Future<Output = ()> + 'static) -> Task<()> {
    let rx = detach(cx, work);
    cx.spawn(async move |_| {
        let _ = rx.await;
    })
}

#[derive(Clone)]
pub struct Controller {
    bridge: Arc<Bridge>,
    handle: Handle,
    store: Entity<DaemonStore>,
    retry: Arc<RetryStore>,
    settings: Settings,
    log_waiters: Rc<RefCell<Vec<oneshot::Sender<()>>>>,
}

impl Controller {
    pub fn new(
        bridge: Arc<Bridge>,
        store: Entity<DaemonStore>,
        settings: Settings,
        cx: &App,
    ) -> Self {
        Self {
            bridge,
            handle: runtime::handle(cx),
            store,
            retry: Arc::new(RetryStore::default()),
            settings,
            log_waiters: Rc::default(),
        }
    }

    pub fn bridge(&self) -> &Arc<Bridge> {
        &self.bridge
    }

    pub fn apply(&self, msg: BridgeMsg, cx: &mut AsyncApp) {
        let effects = self.store.update(cx, |store, cx| store.apply(msg, cx));
        for effect in effects {
            let this = self.clone();
            cx.spawn(async move |cx| this.run_effect(effect, cx).await)
                .detach();
        }
    }

    pub fn refresh(&self, cx: &mut App) -> Task<()> {
        let this = self.clone();
        let mut acx = cx.to_async();
        finished(cx, async move { this.refresh_all(&mut acx).await })
    }

    pub fn refresh_profiles(&self, cx: &mut App) -> Task<()> {
        let this = self.clone();
        let mut acx = cx.to_async();
        finished(cx, async move { this.refresh_profile_list(&mut acx).await })
    }

    pub fn refresh_status(&self, cx: &mut App) -> Task<()> {
        let this = self.clone();
        let mut acx = cx.to_async();
        finished(cx, async move { this.refresh_status_list(&mut acx).await })
    }

    pub fn refresh_log(&self, cx: &mut App) -> Task<()> {
        let began = self
            .store
            .update(cx, |store, cx| store.edit(cx, |s| s.begin_log_fetch()));
        let (tx, rx) = oneshot::channel();
        self.log_waiters.borrow_mut().push(tx);
        if began {
            let this = self.clone();
            let mut acx = cx.to_async();
            cx.spawn(async move |_| this.fetch_log_started(&mut acx).await)
                .detach();
        }
        cx.spawn(async move |_| {
            let _ = rx.await;
        })
    }

    pub fn connect(
        &self,
        profile_id: String,
        transport: Option<Transport>,
        cx: &mut App,
    ) -> Task<Result<(), CmdError>> {
        let request = self.settings.connect_request(profile_id.clone(), transport);
        self.run_busy(
            profile_id,
            BusyAction::Connect,
            request,
            Refresh::Status,
            cx,
        )
    }

    pub fn disconnect(&self, profile_id: String, cx: &mut App) -> Task<Result<(), CmdError>> {
        let request = Request::Disconnect {
            profile_id: profile_id.clone(),
        };
        self.run_busy(
            profile_id,
            BusyAction::Disconnect,
            request,
            Refresh::Status,
            cx,
        )
    }

    pub fn remove_profile(&self, profile_id: String, cx: &mut App) -> Task<Result<(), CmdError>> {
        let request = Request::RemoveProfile {
            profile_id: profile_id.clone(),
        };
        self.run_busy(profile_id, BusyAction::Remove, request, Refresh::All, cx)
    }

    pub fn submit_pin(
        &self,
        profile_id: String,
        pin: Sensitive,
        cx: &mut App,
    ) -> Task<Result<(), CmdError>> {
        self.store.update(cx, |store, cx| {
            store.edit(cx, |s| s.begin_submit(&profile_id))
        });
        let request = Request::SubmitCredentials {
            profile_id,
            pin: Some(pin),
            otp: None,
        };
        let this = self.clone();
        let mut acx = cx.to_async();
        outcome(
            cx,
            async move { this.send_or_fail(request, &mut acx).await },
        )
    }

    pub fn cancel_credentials(
        &self,
        profile_id: String,
        cx: &mut App,
    ) -> Task<Result<(), CmdError>> {
        self.store.update(cx, |store, cx| {
            store.edit(cx, |s| s.cancel_credentials(&profile_id));
        });
        let this = self.clone();
        let mut acx = cx.to_async();
        outcome(cx, async move {
            this.send_or_fail(Request::Disconnect { profile_id }, &mut acx)
                .await
        })
    }

    pub fn rename_profile(
        &self,
        profile_id: String,
        name: String,
        cx: &mut App,
    ) -> Task<Result<ProfileSummary, CmdError>> {
        let this = self.clone();
        let mut acx = cx.to_async();
        outcome(cx, async move {
            let bridge = this.bridge.clone();
            let profile = this
                .on_tokio(async move { bridge.rename_profile(profile_id, name).await })
                .await?;
            this.store.update(&mut acx, |store, cx| {
                store.edit(cx, |s| s.renamed(profile.clone()));
            });
            Ok(profile)
        })
    }

    pub fn import_file(
        &self,
        path: PathBuf,
        replace: bool,
        cx: &mut App,
    ) -> Task<Result<Vec<ProfileSummary>, CmdError>> {
        let bridge = self.bridge.clone();
        let retry = self.retry.clone();
        self.import(
            async move {
                let file =
                    tokio::task::spawn_blocking(move || read_import_file(&path, MAX_IMPORT_BYTES))
                        .await
                        .map_err(|_| CmdError::internal("file read failed"))??;
                match bridge
                    .import(ImportSource::file(&file.name, &file.bytes), replace)
                    .await
                {
                    Err(error) if error.code == "already_exists" => {
                        Err(error.with_retry(retry.put(file)))
                    }
                    other => other,
                }
            },
            cx,
        )
    }

    pub fn replace_import(
        &self,
        token: String,
        cx: &mut App,
    ) -> Task<Result<Vec<ProfileSummary>, CmdError>> {
        let bridge = self.bridge.clone();
        let retry = self.retry.clone();
        self.import(
            async move {
                let file = retry.take(&token).ok_or_else(|| {
                    CmdError::invalid_request("the import expired; choose the file again")
                })?;
                bridge
                    .import(ImportSource::file(&file.name, &file.bytes), true)
                    .await
            },
            cx,
        )
    }

    pub fn import_link(
        &self,
        link: String,
        replace: bool,
        cx: &mut App,
    ) -> Task<Result<Vec<ProfileSummary>, CmdError>> {
        let bridge = self.bridge.clone();
        self.import(
            async move {
                if link.len() > MAX_IMPORT_BYTES {
                    return Err(CmdError::too_large(MAX_IMPORT_BYTES));
                }
                bridge.import(ImportSource::uri(link), replace).await
            },
            cx,
        )
    }

    pub fn dismiss_error(&self, cx: &mut App) {
        self.store
            .update(cx, |store, cx| store.edit(cx, |s| s.dismiss_error()));
    }

    fn import(
        &self,
        request: impl Future<Output = Result<Vec<ProfileSummary>, CmdError>> + Send + 'static,
        cx: &mut App,
    ) -> Task<Result<Vec<ProfileSummary>, CmdError>> {
        let this = self.clone();
        let mut acx = cx.to_async();
        outcome(cx, async move {
            let profiles = this.on_tokio(request).await?;
            this.refresh_profile_list(&mut acx).await;
            Ok(profiles)
        })
    }

    fn run_busy(
        &self,
        profile_id: String,
        action: BusyAction,
        request: Request,
        refresh: Refresh,
        cx: &mut App,
    ) -> Task<Result<(), CmdError>> {
        let started = self.store.update(cx, |store, cx| {
            store.edit(cx, |s| s.begin_action(&profile_id, action))
        });
        if !started {
            return Task::ready(Ok(()));
        }
        let this = self.clone();
        let mut acx = cx.to_async();
        outcome(cx, async move {
            let result = this.send_or_fail(request, &mut acx).await;
            if result.is_ok() {
                match refresh {
                    Refresh::Status => this.refresh_status_list(&mut acx).await,
                    Refresh::All => this.refresh_all(&mut acx).await,
                }
            }
            this.store.update(&mut acx, |store, cx| {
                store.edit(cx, |s| s.end_action(&profile_id));
            });
            result
        })
    }

    async fn send_or_fail(&self, request: Request, cx: &mut AsyncApp) -> Result<(), CmdError> {
        let bridge = self.bridge.clone();
        let result = self.on_tokio(async move { bridge.ok(request).await }).await;
        if let Err(error) = &result {
            self.fail(error, false, cx);
        }
        result
    }

    async fn run_effect(&self, effect: Effect, cx: &mut AsyncApp) {
        match effect {
            Effect::FetchProfiles(ticket) => self.fetch_profiles(ticket, cx).await,
            Effect::FetchStatuses(ticket) => self.fetch_statuses(ticket, cx).await,
            Effect::FetchLog => self.fetch_log_started(cx).await,
        }
    }

    async fn refresh_all(&self, cx: &mut AsyncApp) {
        let this = self.clone();
        let profiles = cx.spawn(async move |cx| this.refresh_profile_list(cx).await);
        self.refresh_status_list(cx).await;
        profiles.await;
    }

    async fn refresh_profile_list(&self, cx: &mut AsyncApp) {
        let ticket = self.store.update(cx, |store, cx| {
            store.edit(cx, |s| s.begin_profiles_refresh())
        });
        self.fetch_profiles(ticket, cx).await;
    }

    async fn refresh_status_list(&self, cx: &mut AsyncApp) {
        let ticket = self
            .store
            .update(cx, |store, cx| store.edit(cx, |s| s.begin_status_refresh()));
        self.fetch_statuses(ticket, cx).await;
    }

    async fn fetch_profiles(&self, ticket: Ticket, cx: &mut AsyncApp) {
        let bridge = self.bridge.clone();
        match self
            .on_tokio(async move { bridge.list_profiles().await })
            .await
        {
            Ok(profiles) => self.store.update(cx, |store, cx| {
                store.edit(cx, |s| s.finish_profiles_refresh(ticket, profiles));
            }),
            Err(error) => self.fail(&error, true, cx),
        }
    }

    async fn fetch_statuses(&self, ticket: Ticket, cx: &mut AsyncApp) {
        let bridge = self.bridge.clone();
        match self.on_tokio(async move { bridge.statuses().await }).await {
            Ok(statuses) => self.store.update(cx, |store, cx| {
                store.edit(cx, |s| s.finish_status_refresh(ticket, statuses));
            }),
            Err(error) => self.fail(&error, true, cx),
        }
    }

    async fn fetch_log_started(&self, cx: &mut AsyncApp) {
        let bridge = self.bridge.clone();
        let result = self
            .on_tokio(async move { bridge.session_log().await })
            .await
            .map(|reply| SessionLog {
                profile_id: reply.profile_id,
                lines: reply.lines,
            });
        self.store.update(cx, |store, cx| {
            store.edit(cx, |s| s.finish_log_fetch(result));
        });
        for waiter in self.log_waiters.take() {
            let _ = waiter.send(());
        }
    }

    fn fail(&self, error: &CmdError, quiet: bool, cx: &mut AsyncApp) {
        self.store.update(cx, |store, cx| {
            store.edit(cx, |s| {
                if quiet {
                    s.fail_quietly(error.clone());
                } else {
                    s.fail(error.clone());
                }
            });
        });
    }

    async fn on_tokio<R>(
        &self,
        future: impl Future<Output = Result<R, CmdError>> + Send + 'static,
    ) -> Result<R, CmdError>
    where
        R: Send + 'static,
    {
        match self.handle.spawn(future).await {
            Ok(result) => result,
            Err(_) => Err(CmdError::internal("the request was interrupted")),
        }
    }
}

#[derive(Clone, Copy)]
enum Refresh {
    Status,
    All,
}
