use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Entity, Global};
use wyvpn_desktop_core::bridge::Bridge;
use wyvpn_desktop_core::settings::Settings;

use crate::controller::Controller;
use crate::store::DaemonStore;
use crate::toasts::Toasts;

const IDENTIFIER: &str = "com.aprdth.wyvpn.app";

#[derive(Clone)]
pub struct AppState {
    pub store: Entity<DaemonStore>,
    pub toasts: Entity<Toasts>,
    pub controller: Controller,
}

impl Global for AppState {}

pub fn settings_path(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Application Support")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(var("APPDATA")?)
    } else {
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".config")))?
    };
    Some(base.join(IDENTIFIER).join("settings.json"))
}

pub fn build(socket: String, settings: Settings, cx: &mut App) -> AppState {
    let bridge = Arc::new(Bridge::new(socket.clone()));
    let store = cx.new(|_| DaemonStore::new(socket));
    let toasts = cx.new(|_| Toasts::default());
    let controller = Controller::new(bridge, store.clone(), settings, cx);
    let state = AppState {
        store,
        toasts,
        controller,
    };
    cx.set_global(state.clone());
    state
}
