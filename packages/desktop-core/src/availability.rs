use crate::client::Mismatch;
use crate::model::{AvailabilityPayload, DaemonStatus};
use crate::service::ServiceStatus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen<'a> {
    Main { outdated: Option<&'a Mismatch> },
    Incompatible { mismatch: Option<&'a Mismatch> },
    NotPermitted,
    Setup { setup: Option<ServiceStatus> },
    Starting { socket: &'a str },
    Unavailable { socket: &'a str },
}

pub fn screen(availability: &AvailabilityPayload) -> Screen<'_> {
    if availability.available {
        return Screen::Main {
            outdated: availability.mismatch.as_ref(),
        };
    }
    match availability.status {
        DaemonStatus::Incompatible => Screen::Incompatible {
            mismatch: availability.mismatch.as_ref(),
        },
        DaemonStatus::NotPermitted => Screen::NotPermitted,
        DaemonStatus::NeedsSetup => Screen::Setup {
            setup: availability.setup,
        },
        DaemonStatus::Starting => Screen::Starting {
            socket: &availability.socket,
        },
        DaemonStatus::Available | DaemonStatus::Unreachable => Screen::Unavailable {
            socket: &availability.socket,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reducer::{DaemonState, StoreEvent, apply};

    fn payload(
        available: bool,
        status: DaemonStatus,
        mismatch: Option<Mismatch>,
        setup: Option<ServiceStatus>,
    ) -> AvailabilityPayload {
        AvailabilityPayload {
            available,
            socket: "/s".to_owned(),
            status,
            mismatch,
            setup,
        }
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
    fn incompatible_service_carries_both_versions() {
        let mismatch = Mismatch {
            client_version: "0.2.0".to_owned(),
            client_protocol: 2,
            daemon_version: Some("0.1.0".to_owned()),
            daemon_protocol: Some(1),
        };
        let state = payload(
            false,
            DaemonStatus::Incompatible,
            Some(mismatch.clone()),
            None,
        );
        assert_eq!(
            screen(&state),
            Screen::Incompatible {
                mismatch: Some(&mismatch)
            }
        );
    }

    #[test]
    fn incompatible_service_without_a_daemon_version_carries_the_mismatch() {
        let mismatch = Mismatch {
            client_version: "0.2.0".to_owned(),
            client_protocol: 2,
            daemon_version: None,
            daemon_protocol: None,
        };
        let state = payload(
            false,
            DaemonStatus::Incompatible,
            Some(mismatch.clone()),
            None,
        );
        assert_eq!(
            screen(&state),
            Screen::Incompatible {
                mismatch: Some(&mismatch)
            }
        );
    }

    #[test]
    fn not_permitted_shows_its_own_screen() {
        let state = payload(false, DaemonStatus::NotPermitted, None, None);
        assert_eq!(screen(&state), Screen::NotPermitted);
    }

    #[test]
    fn needs_setup_carries_the_approval_status() {
        let state = payload(
            false,
            DaemonStatus::NeedsSetup,
            None,
            Some(ServiceStatus::RequiresApproval),
        );
        assert_eq!(
            screen(&state),
            Screen::Setup {
                setup: Some(ServiceStatus::RequiresApproval)
            }
        );
    }

    #[test]
    fn keeps_the_plain_unavailable_screen_for_an_unreachable_service() {
        let state = payload(false, DaemonStatus::Unreachable, None, None);
        assert_eq!(screen(&state), Screen::Unavailable { socket: "/s" });
    }

    #[test]
    fn starting_carries_the_socket() {
        let state = payload(false, DaemonStatus::Starting, None, None);
        assert_eq!(screen(&state), Screen::Starting { socket: "/s" });
    }

    #[test]
    fn switches_screens_when_an_availability_event_arrives() {
        let mut state = DaemonState::default();
        apply(
            &mut state,
            StoreEvent::Availability(payload(false, DaemonStatus::Unreachable, None, None)),
        );
        assert_eq!(
            screen(&state.availability),
            Screen::Unavailable { socket: "/s" }
        );

        apply(
            &mut state,
            StoreEvent::Availability(payload(false, DaemonStatus::NotPermitted, None, None)),
        );
        assert_eq!(screen(&state.availability), Screen::NotPermitted);
    }

    #[test]
    fn available_but_outdated_shows_main_with_the_notice() {
        let mismatch = outdated();
        let state = payload(true, DaemonStatus::Available, Some(mismatch.clone()), None);
        assert_eq!(
            screen(&state),
            Screen::Main {
                outdated: Some(&mismatch)
            }
        );
    }

    #[test]
    fn omits_the_outdated_notice_when_the_versions_match() {
        let state = payload(true, DaemonStatus::Available, None, None);
        assert_eq!(screen(&state), Screen::Main { outdated: None });
    }

    #[test]
    fn removes_the_outdated_notice_once_the_service_restarts() {
        let mut state = DaemonState::default();
        apply(
            &mut state,
            StoreEvent::Availability(payload(
                true,
                DaemonStatus::Available,
                Some(outdated()),
                None,
            )),
        );
        assert!(matches!(
            screen(&state.availability),
            Screen::Main { outdated: Some(_) }
        ));

        apply(
            &mut state,
            StoreEvent::Availability(payload(true, DaemonStatus::Available, None, None)),
        );
        assert_eq!(screen(&state.availability), Screen::Main { outdated: None });
    }
}
