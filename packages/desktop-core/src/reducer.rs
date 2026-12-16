use std::collections::HashMap;

use wyvpn_ipc::{AuthMode, ConnectionState, ConnectionStatus, Event, LogLine, ProfileSummary};

use crate::error::CmdError;
use crate::model::{AvailabilityPayload, DaemonStatus};

pub const LOG_CAPACITY: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCredentials {
    pub profile_id: String,
    pub mode: AuthMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogState {
    pub profile_id: Option<String>,
    pub lines: Vec<LogLine>,
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonState {
    pub availability: AvailabilityPayload,
    pub profiles: Vec<ProfileSummary>,
    pub statuses: Vec<ConnectionStatus>,
    pub pending_credentials: Option<PendingCredentials>,
    pub suppressed_awaiting: Vec<String>,
    pub log: LogState,
    pub last_profile_id: Option<String>,
}

#[derive(Debug, Clone)]
pub enum StoreEvent {
    Daemon(Event),
    Availability(AvailabilityPayload),
    Profiles(Vec<ProfileSummary>),
    Statuses(Vec<ConnectionStatus>),
    CredentialsCleared {
        profile_id: String,
    },
    ProfileUpdated(ProfileSummary),
    LogLoaded {
        profile_id: Option<String>,
        lines: Vec<LogLine>,
    },
}

impl Default for DaemonState {
    fn default() -> Self {
        Self {
            availability: AvailabilityPayload {
                available: false,
                socket: String::new(),
                status: DaemonStatus::Unreachable,
                mismatch: None,
                setup: None,
            },
            profiles: Vec::new(),
            statuses: Vec::new(),
            pending_credentials: None,
            suppressed_awaiting: Vec::new(),
            log: LogState {
                profile_id: None,
                lines: Vec::new(),
                stale: true,
            },
            last_profile_id: None,
        }
    }
}

impl DaemonState {
    pub fn status(&self, profile_id: &str) -> Option<&ConnectionStatus> {
        self.statuses.iter().find(|s| s.profile_id == profile_id)
    }
}

pub fn is_active(state: ConnectionState) -> bool {
    matches!(
        state,
        ConnectionState::Connecting | ConnectionState::Connected | ConnectionState::Disconnecting
    )
}

pub fn active_session(state: &DaemonState) -> Option<&ConnectionStatus> {
    if let Some(active) = state.statuses.iter().find(|s| is_active(s.state)) {
        return Some(active);
    }
    if let Some(last) = state
        .last_profile_id
        .as_deref()
        .and_then(|id| state.status(id))
    {
        return (last.state == ConnectionState::Error).then_some(last);
    }
    state
        .statuses
        .iter()
        .find(|s| s.state == ConnectionState::Error)
}

pub fn session_profile(state: &DaemonState) -> Option<&ProfileSummary> {
    let session = active_session(state)?;
    state.profiles.iter().find(|p| p.id == session.profile_id)
}

pub fn vpn_active(state: &DaemonState) -> bool {
    state.pending_credentials.is_some()
        || state
            .statuses
            .iter()
            .any(|s| is_active(s.state) || s.awaiting.is_some())
}

pub fn pending_name(state: &DaemonState) -> Option<&str> {
    let pending = state.pending_credentials.as_ref()?;
    Some(
        state
            .profiles
            .iter()
            .find(|p| p.id == pending.profile_id)
            .map_or("", |p| p.name.as_str()),
    )
}

pub fn active_id(state: &DaemonState) -> Option<&str> {
    state
        .statuses
        .iter()
        .find(|s| is_active(s.state))
        .map(|s| s.profile_id.as_str())
}

fn blank_status(profile_id: &str, profiles: &[ProfileSummary]) -> ConnectionStatus {
    let mut status = ConnectionStatus::disconnected(profile_id);
    if let Some(profile) = profiles.iter().find(|p| p.id == profile_id) {
        status.profile_name.clone_from(&profile.name);
    }
    status
}

fn clear_pending(state: &mut DaemonState, profile_id: &str) {
    if state
        .pending_credentials
        .as_ref()
        .is_some_and(|p| p.profile_id == profile_id)
    {
        state.pending_credentials = None;
    }
}

fn reconcile_pending(
    pending: Option<PendingCredentials>,
    statuses: &[ConnectionStatus],
    suppressed: &[String],
) -> Option<PendingCredentials> {
    if let Some(pending) = pending {
        let status = statuses.iter().find(|s| s.profile_id == pending.profile_id);
        return status
            .is_some_and(|s| s.awaiting.is_some() || s.state == ConnectionState::Connecting)
            .then_some(pending);
    }
    statuses
        .iter()
        .find(|s| s.awaiting.is_some() && !suppressed.contains(&s.profile_id))
        .and_then(|s| {
            s.awaiting.map(|mode| PendingCredentials {
                profile_id: s.profile_id.clone(),
                mode,
            })
        })
}

fn upsert_status(statuses: &mut Vec<ConnectionStatus>, next: ConnectionStatus) {
    match statuses
        .iter_mut()
        .find(|s| s.profile_id == next.profile_id)
    {
        Some(slot) => *slot = next,
        None => statuses.push(next),
    }
}

fn capped(mut lines: Vec<LogLine>) -> Vec<LogLine> {
    if lines.len() > LOG_CAPACITY {
        lines.drain(..lines.len() - LOG_CAPACITY);
    }
    lines
}

fn append_log(log: &mut LogState, profile_id: &str, incoming: Vec<LogLine>) {
    let Some(first) = incoming.first() else {
        return;
    };
    let first_seq = first.seq;
    let replace = |incoming: Vec<LogLine>, stale: bool| LogState {
        profile_id: Some(profile_id.to_owned()),
        lines: capped(incoming),
        stale,
    };

    if log.profile_id.as_deref() != Some(profile_id) {
        let stale = log.profile_id.is_some() || first_seq != 0;
        *log = replace(incoming, stale);
        return;
    }
    let last_seq = log.lines.last().map(|last| last.seq);
    if let Some(last_seq) = last_seq.filter(|last| first_seq <= *last) {
        let known = log.lines.iter().find(|line| line.seq == first_seq);
        if known.is_some_and(|k| k.at_ms == first.at_ms && k.text == first.text) {
            let fresh: Vec<LogLine> = incoming
                .into_iter()
                .filter(|line| line.seq > last_seq)
                .collect();
            if !fresh.is_empty() {
                log.lines.extend(fresh);
                log.lines = capped(std::mem::take(&mut log.lines));
            }
            return;
        }
    }
    if first_seq == 0 {
        *log = replace(incoming, false);
        return;
    }
    match last_seq {
        Some(last_seq) if first_seq > last_seq => {
            log.stale = log.stale || first_seq != last_seq + 1;
            log.lines.extend(incoming);
            log.lines = capped(std::mem::take(&mut log.lines));
        }
        _ => *log = replace(incoming, true),
    }
}

pub fn apply(state: &mut DaemonState, event: StoreEvent) {
    match event {
        StoreEvent::Availability(availability) => {
            if !availability.available {
                state.pending_credentials = None;
                state.suppressed_awaiting.clear();
            }
            state.availability = availability;
        }

        StoreEvent::Profiles(profiles) => {
            if state
                .pending_credentials
                .as_ref()
                .is_some_and(|p| !profiles.iter().any(|profile| profile.id == p.profile_id))
            {
                state.pending_credentials = None;
            }
            state
                .suppressed_awaiting
                .retain(|id| profiles.iter().any(|profile| &profile.id == id));
            state.profiles = profiles;
        }

        StoreEvent::Statuses(incoming) => {
            let mut statuses = Vec::with_capacity(incoming.len());
            for status in incoming {
                upsert_status(&mut statuses, status);
            }
            state.suppressed_awaiting.retain(|id| {
                statuses
                    .iter()
                    .any(|s| &s.profile_id == id && s.awaiting.is_some())
            });
            state.pending_credentials = reconcile_pending(
                state.pending_credentials.take(),
                &statuses,
                &state.suppressed_awaiting,
            );
            state.statuses = statuses;
        }

        StoreEvent::CredentialsCleared { profile_id } => {
            clear_pending(state, &profile_id);
            if !state.suppressed_awaiting.contains(&profile_id) {
                state.suppressed_awaiting.push(profile_id);
            }
        }

        StoreEvent::ProfileUpdated(profile) => {
            let Some(slot) = state.profiles.iter_mut().find(|p| p.id == profile.id) else {
                return;
            };
            if let Some(status) = state
                .statuses
                .iter_mut()
                .find(|s| s.profile_id == profile.id)
            {
                status.profile_name.clone_from(&profile.name);
            }
            *slot = profile;
        }

        StoreEvent::LogLoaded { profile_id, lines } => {
            state.log = LogState {
                profile_id,
                lines: capped(lines),
                stale: false,
            };
        }

        StoreEvent::Daemon(event) => apply_daemon(state, event),
    }
}

fn apply_daemon(state: &mut DaemonState, event: Event) {
    match event {
        Event::StateChanged {
            profile_id,
            state: connection,
            error,
        } => {
            let previous = state
                .status(&profile_id)
                .cloned()
                .unwrap_or_else(|| blank_status(&profile_id, &state.profiles));
            let error = error.or_else(|| {
                (connection == ConnectionState::Error)
                    .then(|| previous.error.clone())
                    .flatten()
            });
            let connected_since = if connection == ConnectionState::Connected {
                previous.connected_since
            } else {
                None
            };
            upsert_status(
                &mut state.statuses,
                ConnectionStatus {
                    state: connection,
                    error,
                    connected_since,
                    ..previous
                },
            );
            if connection != ConnectionState::Connecting {
                clear_pending(state, &profile_id);
            }
            state.last_profile_id = Some(profile_id);
        }

        Event::CredentialsRequired { profile_id, mode } => {
            state.suppressed_awaiting.retain(|id| id != &profile_id);
            state.last_profile_id = Some(profile_id.clone());
            state.pending_credentials = Some(PendingCredentials { profile_id, mode });
        }

        Event::Log { profile_id, lines } => append_log(&mut state.log, &profile_id, lines),

        Event::Stats {
            profile_id,
            rx_bytes,
            tx_bytes,
        } => {
            if let Some(status) = state
                .statuses
                .iter_mut()
                .find(|s| s.profile_id == profile_id)
            {
                status.rx_bytes = rx_bytes;
                status.tx_bytes = tx_bytes;
            }
        }

        Event::ProfilesChanged | Event::Unknown => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    FetchProfiles(Ticket),
    FetchStatuses(Ticket),
    // The store already counts this fetch as in flight and must be told its outcome.
    FetchLog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusyAction {
    Connect,
    Disconnect,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLog {
    pub profile_id: Option<String>,
    pub lines: Vec<LogLine>,
}

#[derive(Debug, Default)]
pub struct Store {
    state: DaemonState,
    profiles_seq: u64,
    status_seq: u64,
    log_fetching: bool,
    log_replay: Vec<Event>,
    log_error: Option<CmdError>,
    last_error: Option<CmdError>,
    busy: HashMap<String, BusyAction>,
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &DaemonState {
        &self.state
    }

    pub fn session(&self) -> Option<&ConnectionStatus> {
        active_session(&self.state)
    }

    pub fn log_error(&self) -> Option<&CmdError> {
        self.log_error.as_ref()
    }

    pub fn last_error(&self) -> Option<&CmdError> {
        self.last_error.as_ref()
    }

    pub fn busy(&self, profile_id: &str) -> Option<BusyAction> {
        self.busy.get(profile_id).copied()
    }

    pub fn dispatch(&mut self, event: StoreEvent) -> Vec<Effect> {
        if matches!(event, StoreEvent::Daemon(Event::CredentialsRequired { .. })) {
            self.status_seq += 1;
        }
        let mut effects = Vec::new();
        let mut replay = None;
        match &event {
            StoreEvent::Availability(availability) if availability.available => {
                effects.push(Effect::FetchProfiles(self.begin_profiles_refresh()));
                effects.push(Effect::FetchStatuses(self.begin_status_refresh()));
            }
            StoreEvent::Daemon(Event::StateChanged { .. }) => {
                effects.push(Effect::FetchStatuses(self.begin_status_refresh()));
            }
            StoreEvent::Daemon(batch @ Event::Log { .. }) if self.log_fetching => {
                replay = Some(batch.clone());
            }
            _ => {}
        }
        let is_log = matches!(event, StoreEvent::Daemon(Event::Log { .. }));
        apply(&mut self.state, event);
        if let Some(batch) = replay {
            self.log_replay.push(batch);
        } else if is_log && !self.log_fetching && (self.state.log.stale || self.log_error.is_some())
        {
            self.begin_log_fetch();
            effects.push(Effect::FetchLog);
        }
        effects
    }

    pub fn push_statuses(&mut self, statuses: Vec<ConnectionStatus>) -> Vec<Effect> {
        self.status_seq += 1;
        self.dispatch(StoreEvent::Statuses(statuses))
    }

    pub fn push_profiles(&mut self, profiles: Vec<ProfileSummary>) -> Vec<Effect> {
        self.profiles_seq += 1;
        self.dispatch(StoreEvent::Profiles(profiles))
    }

    pub fn begin_profiles_refresh(&mut self) -> Ticket {
        self.profiles_seq += 1;
        Ticket(self.profiles_seq)
    }

    pub fn begin_status_refresh(&mut self) -> Ticket {
        self.status_seq += 1;
        Ticket(self.status_seq)
    }

    pub fn finish_profiles_refresh(
        &mut self,
        ticket: Ticket,
        profiles: Vec<ProfileSummary>,
    ) -> bool {
        let current = ticket.0 == self.profiles_seq;
        if current {
            self.dispatch(StoreEvent::Profiles(profiles));
        }
        current
    }

    pub fn finish_status_refresh(
        &mut self,
        ticket: Ticket,
        statuses: Vec<ConnectionStatus>,
    ) -> bool {
        let current = ticket.0 == self.status_seq;
        if current {
            self.dispatch(StoreEvent::Statuses(statuses));
        }
        current
    }

    pub fn begin_log_fetch(&mut self) -> bool {
        if self.log_fetching {
            return false;
        }
        self.log_fetching = true;
        self.log_replay.clear();
        true
    }

    pub fn finish_log_fetch(&mut self, result: Result<SessionLog, CmdError>) {
        self.log_fetching = false;
        let replay = std::mem::take(&mut self.log_replay);
        match result {
            Ok(log) => {
                self.log_error = None;
                apply(
                    &mut self.state,
                    StoreEvent::LogLoaded {
                        profile_id: log.profile_id,
                        lines: log.lines,
                    },
                );
                for batch in replay {
                    apply(&mut self.state, StoreEvent::Daemon(batch));
                }
            }
            Err(error) => self.log_error = Some(error),
        }
    }

    pub fn renamed(&mut self, profile: ProfileSummary) {
        self.profiles_seq += 1;
        apply(&mut self.state, StoreEvent::ProfileUpdated(profile));
    }

    pub fn begin_submit(&mut self, profile_id: &str) {
        self.last_error = None;
        self.cancel_credentials(profile_id);
    }

    pub fn cancel_credentials(&mut self, profile_id: &str) {
        apply(
            &mut self.state,
            StoreEvent::CredentialsCleared {
                profile_id: profile_id.to_owned(),
            },
        );
    }

    pub fn begin_action(&mut self, profile_id: &str, action: BusyAction) -> bool {
        if self.busy.contains_key(profile_id) {
            return false;
        }
        self.last_error = None;
        self.busy.insert(profile_id.to_owned(), action);
        true
    }

    pub fn end_action(&mut self, profile_id: &str) {
        self.busy.remove(profile_id);
    }

    pub fn fail(&mut self, error: CmdError) {
        self.last_error = Some(error);
    }

    pub fn fail_quietly(&mut self, error: CmdError) {
        if error.code != "daemon_unavailable" {
            self.last_error = Some(error);
        }
    }

    pub fn dismiss_error(&mut self) {
        self.last_error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Mismatch;
    use wyvpn_ipc::{ErrorBody, ErrorCode, LogSource, Transport};

    fn profile() -> ProfileSummary {
        ProfileSummary {
            id: "p1".to_owned(),
            name: "Office".to_owned(),
            server_name: "gw".to_owned(),
            server_host: "vpn.example.com".to_owned(),
            user: "alice".to_owned(),
            auth_mode: AuthMode::Pin,
            transports: vec![Transport::WireGuard],
            imported_name: None,
        }
    }

    fn connected() -> ConnectionStatus {
        ConnectionStatus {
            profile_name: "Office".to_owned(),
            state: ConnectionState::Connected,
            transport: Some(Transport::WireGuard),
            tunnel_ip: Some("10.0.0.2".to_owned()),
            server_endpoint: Some("vpn.example.com:51820".to_owned()),
            connected_since: Some(1_700_000_000),
            rx_bytes: 10,
            tx_bytes: 20,
            ..ConnectionStatus::disconnected("p1")
        }
    }

    fn availability(available: bool, socket: &str) -> StoreEvent {
        let status = if available {
            DaemonStatus::Available
        } else {
            DaemonStatus::Unreachable
        };
        availability_with(available, socket, status, None)
    }

    fn availability_with(
        available: bool,
        socket: &str,
        status: DaemonStatus,
        mismatch: Option<Mismatch>,
    ) -> StoreEvent {
        StoreEvent::Availability(AvailabilityPayload {
            available,
            socket: socket.to_owned(),
            status,
            mismatch,
            setup: None,
        })
    }

    fn with_data() -> DaemonState {
        let mut state = DaemonState::default();
        apply(&mut state, availability(true, "/tmp/w.sock"));
        apply(&mut state, StoreEvent::Profiles(vec![profile()]));
        apply(&mut state, StoreEvent::Statuses(vec![connected()]));
        state
    }

    fn daemon(event: Event) -> StoreEvent {
        StoreEvent::Daemon(event)
    }

    fn state_changed(id: &str, state: ConnectionState) -> StoreEvent {
        daemon(Event::StateChanged {
            profile_id: id.to_owned(),
            state,
            error: None,
        })
    }

    fn state_error(state: ConnectionState, code: ErrorCode, message: &str) -> StoreEvent {
        daemon(Event::StateChanged {
            profile_id: "p1".to_owned(),
            state,
            error: Some(ErrorBody::new(code, message)),
        })
    }

    fn required(id: &str, mode: AuthMode) -> StoreEvent {
        daemon(Event::CredentialsRequired {
            profile_id: id.to_owned(),
            mode,
        })
    }

    fn cleared(id: &str) -> StoreEvent {
        StoreEvent::CredentialsCleared {
            profile_id: id.to_owned(),
        }
    }

    fn pending(id: &str, mode: AuthMode) -> Option<PendingCredentials> {
        Some(PendingCredentials {
            profile_id: id.to_owned(),
            mode,
        })
    }

    fn outdated() -> Mismatch {
        Mismatch {
            client_version: "0.1.2".to_owned(),
            client_protocol: 1,
            daemon_version: Some("0.1.1".to_owned()),
            daemon_protocol: Some(1),
        }
    }

    #[test]
    fn tracks_availability_and_drops_pending_credentials_when_the_daemon_goes_away() {
        let mut state = DaemonState::default();
        apply(&mut state, availability(true, "/run/w.sock"));
        assert!(state.availability.available);
        assert_eq!(state.availability.socket, "/run/w.sock");

        apply(&mut state, required("p1", AuthMode::Pin));
        apply(&mut state, availability(false, "/run/w.sock"));
        assert!(!state.availability.available);
        assert_eq!(state.pending_credentials, None);
    }

    #[test]
    fn keeps_the_starting_status_while_the_service_is_unreachable() {
        let mut state = DaemonState::default();
        apply(
            &mut state,
            availability_with(false, "/run/w.sock", DaemonStatus::Starting, None),
        );
        assert!(!state.availability.available);
        assert_eq!(state.availability.status, DaemonStatus::Starting);
    }

    #[test]
    fn stays_available_and_keeps_the_mismatch_for_an_outdated_service() {
        let mut state = DaemonState::default();
        apply(
            &mut state,
            availability_with(
                true,
                "/run/w.sock",
                DaemonStatus::Available,
                Some(outdated()),
            ),
        );
        assert!(state.availability.available);
        assert_eq!(state.availability.status, DaemonStatus::Available);
        assert_eq!(state.availability.mismatch, Some(outdated()));
    }

    #[test]
    fn clears_the_mismatch_once_the_service_reports_without_one() {
        let mut state = DaemonState::default();
        apply(
            &mut state,
            availability_with(
                true,
                "/run/w.sock",
                DaemonStatus::Available,
                Some(outdated()),
            ),
        );
        apply(
            &mut state,
            availability_with(true, "/run/w.sock", DaemonStatus::Available, None),
        );
        assert!(state.availability.available);
        assert_eq!(state.availability.mismatch, None);
    }

    #[test]
    fn applies_state_changed_to_an_existing_status() {
        let mut state = with_data();
        apply(
            &mut state,
            state_error(ConnectionState::Error, ErrorCode::AuthFailed, "rejected"),
        );
        let status = state.status("p1").unwrap();
        assert_eq!(status.state, ConnectionState::Error);
        assert_eq!(
            status.error,
            Some(ErrorBody::new(ErrorCode::AuthFailed, "rejected"))
        );
        assert_eq!(status.connected_since, None);
    }

    #[test]
    fn creates_a_status_for_an_unknown_session_using_the_profile_name() {
        let mut state = DaemonState::default();
        apply(&mut state, StoreEvent::Profiles(vec![profile()]));
        apply(&mut state, state_changed("p1", ConnectionState::Connecting));
        let status = state.status("p1").unwrap();
        assert_eq!(status.state, ConnectionState::Connecting);
        assert_eq!(status.profile_name, "Office");
        assert_eq!(status.error, None);
        assert_eq!(active_session(&state).unwrap().profile_id, "p1");
    }

    #[test]
    fn clears_an_old_error_once_the_session_moves_on() {
        let mut state = with_data();
        apply(
            &mut state,
            state_error(ConnectionState::Error, ErrorCode::Timeout, "slow"),
        );
        apply(&mut state, state_changed("p1", ConnectionState::Connecting));
        assert_eq!(state.status("p1").unwrap().error, None);
    }

    #[test]
    fn keeps_the_previous_error_when_an_error_state_carries_none() {
        let mut state = with_data();
        apply(
            &mut state,
            state_error(ConnectionState::Error, ErrorCode::Timeout, "slow"),
        );
        apply(&mut state, state_changed("p1", ConnectionState::Error));
        assert_eq!(
            state.status("p1").unwrap().error,
            Some(ErrorBody::new(ErrorCode::Timeout, "slow"))
        );
    }

    #[test]
    fn opens_and_resolves_credential_requests() {
        let mut state = with_data();
        apply(&mut state, required("p1", AuthMode::Pin));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));

        apply(&mut state, state_changed("p1", ConnectionState::Connecting));
        assert!(state.pending_credentials.is_some());

        apply(
            &mut state,
            state_changed("p1", ConnectionState::Disconnected),
        );
        assert_eq!(state.pending_credentials, None);
    }

    #[test]
    fn keeps_the_requested_mode_for_unsupported_sign_in_methods() {
        let mut state = DaemonState::default();
        apply(&mut state, required("p1", AuthMode::Otp));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Otp));
    }

    #[test]
    fn clears_pending_credentials_locally_for_the_matching_profile_only() {
        let mut state = with_data();
        apply(&mut state, required("p1", AuthMode::Pin));
        apply(&mut state, cleared("other"));
        assert!(state.pending_credentials.is_some());
        apply(&mut state, cleared("p1"));
        assert_eq!(state.pending_credentials, None);
    }

    #[test]
    fn applies_stats_to_a_known_session_and_ignores_unknown_ones() {
        let before = with_data();
        let mut after = before.clone();
        apply(
            &mut after,
            daemon(Event::Stats {
                profile_id: "p1".to_owned(),
                rx_bytes: 4096,
                tx_bytes: 512,
            }),
        );
        let status = after.status("p1").unwrap();
        assert_eq!((status.rx_bytes, status.tx_bytes), (4096, 512));
        assert_eq!(status.tunnel_ip.as_deref(), Some("10.0.0.2"));
        assert_eq!(before.status("p1").unwrap().rx_bytes, 10);

        let mut ignored = before.clone();
        apply(
            &mut ignored,
            daemon(Event::Stats {
                profile_id: "nope".to_owned(),
                rx_bytes: 1,
                tx_bytes: 1,
            }),
        );
        assert_eq!(ignored, before);
    }

    #[test]
    fn drops_a_pending_request_when_its_profile_disappears() {
        let mut state = with_data();
        apply(&mut state, required("p1", AuthMode::Pin));
        apply(&mut state, StoreEvent::Profiles(vec![]));
        assert_eq!(state.pending_credentials, None);
    }

    #[test]
    fn replaces_statuses_from_a_heartbeat_so_a_missed_state_change_heals() {
        let mut state = with_data();
        apply(
            &mut state,
            state_changed("p1", ConnectionState::Disconnecting),
        );
        apply(
            &mut state,
            StoreEvent::Statuses(vec![ConnectionStatus {
                state: ConnectionState::Disconnected,
                tunnel_ip: None,
                ..connected()
            }]),
        );
        let status = state.status("p1").unwrap();
        assert_eq!(status.state, ConnectionState::Disconnected);
        assert_eq!(status.tunnel_ip, None);

        apply(&mut state, StoreEvent::Statuses(vec![]));
        assert!(state.statuses.is_empty());
        assert_eq!(active_session(&state), None);
    }

    #[test]
    fn shows_the_latest_session_not_an_older_profiles_error() {
        let mut state = DaemonState::default();
        apply(
            &mut state,
            StoreEvent::Statuses(vec![
                ConnectionStatus {
                    profile_id: "a".to_owned(),
                    state: ConnectionState::Error,
                    tunnel_ip: None,
                    error: Some(ErrorBody::new(ErrorCode::AuthFailed, "bad pin")),
                    ..connected()
                },
                ConnectionStatus {
                    profile_id: "b".to_owned(),
                    state: ConnectionState::Disconnected,
                    tunnel_ip: None,
                    ..connected()
                },
            ]),
        );
        assert_eq!(active_session(&state).unwrap().profile_id, "a");

        apply(&mut state, state_changed("b", ConnectionState::Connecting));
        apply(&mut state, state_changed("b", ConnectionState::Connected));
        assert_eq!(active_session(&state).unwrap().profile_id, "b");

        apply(
            &mut state,
            state_changed("b", ConnectionState::Disconnected),
        );
        assert_eq!(active_session(&state), None);
    }

    #[test]
    fn replaces_the_profile_list_from_a_profiles_event() {
        let home = ProfileSummary {
            id: "p2".to_owned(),
            name: "Home".to_owned(),
            ..profile()
        };
        let mut state = with_data();
        apply(
            &mut state,
            StoreEvent::Profiles(vec![profile(), home.clone()]),
        );
        let names: Vec<&str> = state.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Office", "Home"]);

        apply(&mut state, StoreEvent::Profiles(vec![home]));
        let ids: Vec<&str> = state.profiles.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["p2"]);
    }

    fn awaiting() -> ConnectionStatus {
        ConnectionStatus {
            state: ConnectionState::Connecting,
            connected_since: None,
            awaiting: Some(AuthMode::Pin),
            ..connected()
        }
    }

    fn connecting() -> ConnectionStatus {
        ConnectionStatus {
            awaiting: None,
            ..awaiting()
        }
    }

    #[test]
    fn restores_a_missed_prompt_from_a_status() {
        let mut state = with_data();
        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));
    }

    #[test]
    fn keeps_the_prompt_while_connecting_and_clears_it_once_the_session_moves_on() {
        let mut state = with_data();
        apply(&mut state, required("p1", AuthMode::Pin));
        apply(&mut state, StoreEvent::Statuses(vec![connecting()]));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));

        apply(
            &mut state,
            StoreEvent::Statuses(vec![ConnectionStatus {
                state: ConnectionState::Error,
                ..connecting()
            }]),
        );
        assert_eq!(state.pending_credentials, None);
    }

    #[test]
    fn clears_the_prompt_when_its_session_is_gone() {
        let mut state = with_data();
        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        apply(&mut state, StoreEvent::Statuses(vec![]));
        assert_eq!(state.pending_credentials, None);
    }

    #[test]
    fn ignores_a_stale_awaiting_status_after_the_prompt_is_resolved_locally() {
        let mut state = with_data();
        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        apply(&mut state, cleared("p1"));
        assert_eq!(state.pending_credentials, None);

        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        assert_eq!(state.pending_credentials, None);

        apply(&mut state, StoreEvent::Statuses(vec![connecting()]));
        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));
    }

    #[test]
    fn re_opens_immediately_when_the_daemon_asks_again() {
        let mut state = with_data();
        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        apply(&mut state, cleared("p1"));
        apply(&mut state, required("p1", AuthMode::Pin));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));

        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));
    }

    #[test]
    fn forgets_suppressed_prompts_when_the_daemon_goes_away() {
        let mut state = with_data();
        apply(&mut state, cleared("p1"));
        apply(&mut state, availability(false, ""));
        apply(&mut state, availability(true, ""));
        apply(&mut state, StoreEvent::Statuses(vec![awaiting()]));
        assert_eq!(state.pending_credentials, pending("p1", AuthMode::Pin));
    }

    #[test]
    fn leaves_state_untouched_on_profiles_changed_until_the_new_list_arrives() {
        let before = with_data();
        let mut after = before.clone();
        apply(&mut after, daemon(Event::ProfilesChanged));
        assert_eq!(after, before);

        let renamed = ProfileSummary {
            name: "Work".to_owned(),
            imported_name: Some("Office".to_owned()),
            ..profile()
        };
        apply(&mut after, StoreEvent::Profiles(vec![renamed]));
        assert_eq!(after.profiles[0].name, "Work");
        assert_eq!(after.profiles[0].imported_name.as_deref(), Some("Office"));
    }

    #[test]
    fn applies_a_renamed_profile_to_the_list_and_the_active_status() {
        let renamed = ProfileSummary {
            name: "Work".to_owned(),
            imported_name: Some("Office".to_owned()),
            ..profile()
        };
        let mut state = with_data();
        apply(&mut state, StoreEvent::ProfileUpdated(renamed.clone()));
        assert_eq!(state.profiles, [renamed]);
        assert_eq!(state.status("p1").unwrap().profile_name, "Work");
    }

    #[test]
    fn ignores_an_update_for_a_profile_that_is_no_longer_listed() {
        let before = with_data();
        let mut after = before.clone();
        apply(
            &mut after,
            StoreEvent::ProfileUpdated(ProfileSummary {
                id: "gone".to_owned(),
                ..profile()
            }),
        );
        assert_eq!(after, before);
    }

    fn line(seq: u64) -> LogLine {
        line_with(seq, &format!("line {seq}"))
    }

    fn line_with(seq: u64, text: &str) -> LogLine {
        LogLine {
            seq,
            at_ms: 1_700_000_000_000 + seq,
            source: LogSource::Tunnel,
            text: text.to_owned(),
        }
    }

    fn lines(range: std::ops::Range<u64>) -> Vec<LogLine> {
        range.map(line).collect()
    }

    fn loaded(lines: Vec<LogLine>) -> DaemonState {
        let mut state = with_data();
        apply(
            &mut state,
            StoreEvent::LogLoaded {
                profile_id: Some("p1".to_owned()),
                lines,
            },
        );
        state
    }

    fn log_batch(profile_id: &str, lines: Vec<LogLine>) -> StoreEvent {
        daemon(Event::Log {
            profile_id: profile_id.to_owned(),
            lines,
        })
    }

    fn seqs(state: &DaemonState) -> Vec<u64> {
        state.log.lines.iter().map(|l| l.seq).collect()
    }

    fn log_state(profile_id: &str, lines: Vec<LogLine>, stale: bool) -> LogState {
        LogState {
            profile_id: Some(profile_id.to_owned()),
            lines,
            stale,
        }
    }

    #[test]
    fn starts_stale_so_the_first_batch_triggers_a_fetch() {
        assert_eq!(
            DaemonState::default().log,
            LogState {
                profile_id: None,
                lines: vec![],
                stale: true
            }
        );
    }

    #[test]
    fn replaces_the_buffer_from_a_fetch() {
        let state = loaded(lines(0..2));
        assert_eq!(state.log, log_state("p1", lines(0..2), false));
    }

    #[test]
    fn appends_contiguous_lines() {
        let mut state = loaded(lines(0..2));
        apply(&mut state, log_batch("p1", lines(2..4)));
        assert_eq!(seqs(&state), [0, 1, 2, 3]);
        assert!(!state.log.stale);
    }

    #[test]
    fn marks_a_sequence_gap_as_stale_and_keeps_the_lines() {
        let mut state = loaded(lines(0..2));
        apply(&mut state, log_batch("p1", vec![line(5)]));
        assert!(state.log.stale);
        assert_eq!(seqs(&state), [0, 1, 5]);
    }

    #[test]
    fn drops_lines_it_already_holds() {
        let mut state = loaded(lines(0..3));
        apply(&mut state, log_batch("p1", lines(1..4)));
        assert_eq!(seqs(&state), [0, 1, 2, 3]);
        assert!(!state.log.stale);
    }

    #[test]
    fn starts_over_when_a_new_session_restarts_the_sequence() {
        let mut state = loaded(vec![line_with(0, "old"), line_with(1, "old")]);
        apply(&mut state, log_batch("p1", vec![line_with(0, "new")]));
        assert_eq!(state.log, log_state("p1", vec![line_with(0, "new")], false));
    }

    #[test]
    fn marks_a_batch_from_another_profile_that_misses_its_start_as_stale() {
        let mut state = loaded(vec![line(0)]);
        apply(&mut state, log_batch("p2", vec![line(4)]));
        assert_eq!(state.log.profile_id.as_deref(), Some("p2"));
        assert!(state.log.stale);
        assert_eq!(state.log.lines, [line(4)]);
    }

    #[test]
    fn treats_a_batch_from_another_profile_as_a_new_session_that_needs_a_fetch() {
        let mut state = loaded(lines(0..2));
        apply(&mut state, log_batch("p2", vec![line(0)]));
        assert_eq!(state.log, log_state("p2", vec![line(0)], true));
    }

    #[test]
    fn replaces_the_buffer_when_the_overlapping_line_differs() {
        let mut state = loaded(lines(0..3));
        apply(
            &mut state,
            log_batch("p1", vec![line_with(1, "other"), line(2)]),
        );
        assert_eq!(seqs(&state), [1, 2]);
        assert!(state.log.stale);
    }

    #[test]
    fn vpn_is_active_for_a_pending_prompt_an_active_session_or_an_awaiting_status() {
        let mut state = DaemonState::default();
        assert!(!vpn_active(&state));

        apply(&mut state, required("p1", AuthMode::Pin));
        assert!(vpn_active(&state));

        let mut state = with_data();
        assert!(vpn_active(&state));
        apply(
            &mut state,
            state_changed("p1", ConnectionState::Disconnected),
        );
        assert!(!vpn_active(&state));

        let idle_awaiting = ConnectionStatus {
            state: ConnectionState::Error,
            ..awaiting()
        };
        apply(&mut state, StoreEvent::Statuses(vec![idle_awaiting]));
        state.pending_credentials = None;
        assert!(vpn_active(&state));
        assert_eq!(active_id(&state), None);
    }

    #[test]
    fn names_the_pending_profile_and_the_session_profile() {
        let mut state = with_data();
        assert_eq!(pending_name(&state), None);
        assert_eq!(session_profile(&state).unwrap().name, "Office");
        assert_eq!(active_id(&state), Some("p1"));

        apply(&mut state, required("p1", AuthMode::Pin));
        assert_eq!(pending_name(&state), Some("Office"));
        apply(&mut state, required("gone", AuthMode::Pin));
        assert_eq!(pending_name(&state), Some(""));

        apply(&mut state, StoreEvent::Profiles(vec![]));
        assert_eq!(session_profile(&state), None);
    }

    #[test]
    fn takes_a_session_start_as_complete_when_no_log_is_held_yet() {
        let mut state = with_data();
        apply(&mut state, log_batch("p1", lines(0..2)));
        assert_eq!(state.log, log_state("p1", lines(0..2), false));
    }

    #[test]
    fn stays_stale_after_a_gap_until_a_fetch_or_a_session_start_replaces_the_buffer() {
        let mut state = loaded(lines(0..2));
        apply(&mut state, log_batch("p1", vec![line(15)]));
        apply(&mut state, log_batch("p1", vec![line(16)]));
        assert!(state.log.stale);

        apply(&mut state, log_batch("p1", vec![line_with(0, "new")]));
        assert_eq!(state.log, log_state("p1", vec![line_with(0, "new")], false));
    }

    #[test]
    fn keeps_at_most_the_daemons_capacity() {
        let capacity = LOG_CAPACITY as u64;
        let mut state = loaded(lines(0..capacity));
        apply(&mut state, log_batch("p1", vec![line(capacity)]));
        assert_eq!(state.log.lines.len(), LOG_CAPACITY);
        assert_eq!(state.log.lines[0].seq, 1);
        assert_eq!(state.log.lines.last().unwrap().seq, capacity);
    }

    fn store() -> Store {
        let mut store = Store::new();
        store.dispatch(availability(true, "/tmp/w.sock"));
        store.dispatch(StoreEvent::Profiles(vec![profile()]));
        store
    }

    fn awaiting_pin() -> ConnectionStatus {
        ConnectionStatus {
            state: ConnectionState::Connecting,
            transport: None,
            tunnel_ip: None,
            server_endpoint: None,
            connected_since: None,
            rx_bytes: 0,
            tx_bytes: 0,
            awaiting: Some(AuthMode::Pin),
            ..connected()
        }
    }

    fn fetch_log(store: &mut Store, profile_id: &str, lines: Vec<LogLine>) {
        assert!(store.begin_log_fetch());
        store.finish_log_fetch(Ok(SessionLog {
            profile_id: Some(profile_id.to_owned()),
            lines,
        }));
    }

    fn internal(message: &str) -> CmdError {
        CmdError {
            code: "internal".to_owned(),
            message: message.to_owned(),
            retry: None,
        }
    }

    #[test]
    fn applies_pushed_statuses_and_profiles() {
        let mut store = store();
        store.push_statuses(vec![connected()]);
        assert_eq!(store.session().unwrap().state, ConnectionState::Connected);

        store.push_profiles(vec![]);
        assert!(store.state().profiles.is_empty());
    }

    #[test]
    fn restores_a_prompt_from_a_heartbeat() {
        let mut store = store();
        store.push_statuses(vec![awaiting_pin()]);
        assert_eq!(
            store.state().pending_credentials,
            pending("p1", AuthMode::Pin)
        );
    }

    #[test]
    fn does_not_re_open_the_prompt_after_submit() {
        let mut store = store();
        store.push_statuses(vec![awaiting_pin()]);
        store.begin_submit("p1");
        store.push_statuses(vec![awaiting_pin()]);
        assert_eq!(store.state().pending_credentials, None);
    }

    #[test]
    fn does_not_re_open_the_prompt_after_cancel() {
        let mut store = store();
        store.push_statuses(vec![awaiting_pin()]);
        store.cancel_credentials("p1");
        store.push_statuses(vec![awaiting_pin()]);
        assert_eq!(store.state().pending_credentials, None);
    }

    #[test]
    fn ignores_a_status_fetched_before_a_prompt_opened() {
        let mut store = store();
        let ticket = store.begin_status_refresh();
        store.dispatch(required("p1", AuthMode::Pin));
        assert!(!store.finish_status_refresh(ticket, vec![]));
        assert_eq!(
            store.state().pending_credentials,
            pending("p1", AuthMode::Pin)
        );
    }

    #[test]
    fn drops_a_profile_fetch_superseded_by_a_push() {
        let mut store = store();
        let ticket = store.begin_profiles_refresh();
        store.push_profiles(vec![]);
        assert!(!store.finish_profiles_refresh(ticket, vec![profile()]));
        assert!(store.state().profiles.is_empty());

        let ticket = store.begin_profiles_refresh();
        assert!(store.finish_profiles_refresh(ticket, vec![profile()]));
        assert_eq!(store.state().profiles.len(), 1);
    }

    #[test]
    fn refreshes_once_the_daemon_becomes_available_and_after_a_state_change() {
        let mut store = Store::new();
        let effects = store.dispatch(availability(true, "/s"));
        assert!(matches!(
            effects.as_slice(),
            [Effect::FetchProfiles(_), Effect::FetchStatuses(_)]
        ));
        assert!(store.dispatch(availability(false, "/s")).is_empty());
        let effects = store.dispatch(state_changed("p1", ConnectionState::Connecting));
        assert!(matches!(effects.as_slice(), [Effect::FetchStatuses(_)]));
    }

    #[test]
    fn re_fetches_the_log_on_a_sequence_gap() {
        let mut store = store();
        fetch_log(&mut store, "p1", lines(0..4));
        assert_eq!(store.state().log.lines.len(), 4);

        assert!(store.dispatch(log_batch("p1", vec![line(4)])).is_empty());

        let effects = store.dispatch(log_batch("p1", vec![line(7)]));
        assert_eq!(effects, [Effect::FetchLog]);
        store.finish_log_fetch(Ok(SessionLog {
            profile_id: Some("p1".to_owned()),
            lines: lines(0..8),
        }));
        assert!(!store.state().log.stale);
        assert_eq!(seqs(store.state()), [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn keeps_lines_that_arrive_while_the_log_is_being_fetched() {
        let mut store = store();
        assert!(store.begin_log_fetch());
        store.dispatch(log_batch("p1", vec![line(2), line(3)]));
        store.finish_log_fetch(Ok(SessionLog {
            profile_id: Some("p1".to_owned()),
            lines: lines(0..3),
        }));
        assert_eq!(seqs(store.state()), [0, 1, 2, 3]);
        assert!(!store.state().log.stale);
    }

    #[test]
    fn reports_an_older_daemon_that_rejects_the_log_request() {
        let mut store = store();
        assert!(store.begin_log_fetch());
        store.finish_log_fetch(Err(CmdError {
            code: "invalid_request".to_owned(),
            message: "unknown variant `session_log`".to_owned(),
            retry: None,
        }));
        assert_eq!(store.log_error().unwrap().code, "invalid_request");
    }

    #[test]
    fn re_fetches_on_the_next_batch_after_a_failed_fetch_and_clears_the_error() {
        let mut store = store();
        fetch_log(&mut store, "p1", lines(0..3));
        let effects = store.dispatch(log_batch("p1", vec![line(9)]));
        assert_eq!(effects, [Effect::FetchLog]);
        store.finish_log_fetch(Err(internal("busy")));
        assert_eq!(store.log_error().unwrap().code, "internal");
        assert!(store.state().log.stale);

        let effects = store.dispatch(log_batch("p1", vec![line(5)]));
        assert_eq!(effects, [Effect::FetchLog]);
        store.finish_log_fetch(Ok(SessionLog {
            profile_id: Some("p1".to_owned()),
            lines: lines(0..6),
        }));
        assert_eq!(store.log_error(), None);
        assert_eq!(store.state().log, log_state("p1", lines(0..6), false));
    }

    #[test]
    fn keeps_one_log_fetch_in_flight_and_retries_only_when_a_batch_arrives() {
        let mut store = store();
        assert!(store.begin_log_fetch());
        assert!(!store.begin_log_fetch());
        assert!(store.dispatch(log_batch("p1", vec![line(4)])).is_empty());
        assert!(store.dispatch(log_batch("p1", vec![line(5)])).is_empty());
        store.finish_log_fetch(Err(internal("busy")));

        assert_eq!(
            store.dispatch(log_batch("p1", vec![line(6)])),
            [Effect::FetchLog]
        );
        assert!(!store.begin_log_fetch());
    }

    #[test]
    fn re_fetches_when_a_batch_belongs_to_a_different_profile_than_the_held_log() {
        let mut store = store();
        fetch_log(&mut store, "p1", lines(0..2));

        let effects = store.dispatch(log_batch("p2", vec![line(0)]));
        assert_eq!(effects, [Effect::FetchLog]);
        store.finish_log_fetch(Ok(SessionLog {
            profile_id: Some("p2".to_owned()),
            lines: lines(0..2),
        }));
        assert_eq!(store.state().log, log_state("p2", lines(0..2), false));
    }

    #[test]
    fn shows_a_rename_in_the_list_without_waiting_for_a_reload() {
        let mut store = store();
        let renamed = ProfileSummary {
            name: "Work".to_owned(),
            imported_name: Some("Office".to_owned()),
            ..profile()
        };
        let ticket = store.begin_profiles_refresh();
        store.renamed(renamed.clone());
        assert_eq!(store.state().profiles, [renamed]);
        assert!(!store.finish_profiles_refresh(ticket, vec![profile()]));
    }

    #[test]
    fn allows_one_action_per_profile_and_clears_the_last_error_when_one_starts() {
        let mut store = store();
        store.fail(internal("boom"));
        assert!(store.begin_action("p1", BusyAction::Connect));
        assert_eq!(store.last_error(), None);
        assert_eq!(store.busy("p1"), Some(BusyAction::Connect));
        assert!(!store.begin_action("p1", BusyAction::Remove));
        store.end_action("p1");
        assert_eq!(store.busy("p1"), None);
    }

    #[test]
    fn hides_unavailable_daemon_failures_from_quiet_refreshes() {
        let mut store = store();
        store.fail_quietly(CmdError::unavailable("down"));
        assert_eq!(store.last_error(), None);
        store.fail_quietly(internal("boom"));
        assert_eq!(store.last_error().unwrap().message, "boom");
        store.dismiss_error();
        assert_eq!(store.last_error(), None);
    }
}
