use gpui_kit::Context;
use wyvpn_desktop_core::bridge::{BridgeMsg, DaemonAvailability, refreshes_profiles};
use wyvpn_desktop_core::model::AvailabilityPayload;
use wyvpn_desktop_core::reducer::{DaemonState, Effect, Store, StoreEvent};

pub struct DaemonStore {
    store: Store,
    socket: String,
}

impl DaemonStore {
    pub fn new(socket: String) -> Self {
        let mut store = Store::new();
        store.dispatch(StoreEvent::Availability(AvailabilityPayload::new(
            &socket,
            &DaemonAvailability::Unreachable,
            None,
        )));
        Self { store, socket }
    }

    pub fn state(&self) -> &DaemonState {
        self.store.state()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn edit<R>(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Store) -> R) -> R {
        let result = change(&mut self.store);
        cx.notify();
        result
    }

    pub fn apply(&mut self, msg: BridgeMsg, cx: &mut Context<Self>) -> Vec<Effect> {
        let reload_profiles = refreshes_profiles(&msg);
        let mut effects = match msg {
            BridgeMsg::Subscribed => Vec::new(),
            BridgeMsg::Availability(availability) => {
                self.store
                    .dispatch(StoreEvent::Availability(AvailabilityPayload::new(
                        &self.socket,
                        &availability,
                        None,
                    )))
            }
            BridgeMsg::Event(event) => self.store.dispatch(StoreEvent::Daemon(event)),
            BridgeMsg::Statuses(statuses) => self.store.push_statuses(statuses),
            BridgeMsg::Profiles(profiles) if profiles == self.store.state().profiles => {
                self.store.dispatch(StoreEvent::Profiles(profiles))
            }
            BridgeMsg::Profiles(profiles) => self.store.push_profiles(profiles),
        };
        if reload_profiles {
            effects.push(Effect::FetchProfiles(self.store.begin_profiles_refresh()));
        }
        cx.notify();
        effects
    }
}
