use crate::error::CmdError;
use crate::errors::describe;
use crate::format::format_bytes;
use crate::updater::state::UpdateState;

const OPEN_PAGE_FAILED: &str = "WyVPN couldn't open your browser. Try again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    state: UpdateState,
    open: bool,
    error: Option<String>,
    seq: u64,
    undismissed: Option<String>,
    declined: Option<String>,
}

impl Default for Prompt {
    fn default() -> Self {
        Self::new()
    }
}

impl Prompt {
    pub fn new() -> Self {
        Self {
            state: UpdateState::Idle,
            open: false,
            error: None,
            seq: 0,
            undismissed: None,
            declined: None,
        }
    }

    pub fn state(&self) -> &UpdateState {
        &self.state
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn busy(&self) -> bool {
        self.state.busy()
    }

    pub fn installing(&self) -> bool {
        self.state.installing()
    }

    pub fn show(&mut self) {
        self.open = true;
    }

    pub fn prompt(&mut self) {
        self.open = true;
    }

    pub fn on_event(&mut self, next: UpdateState) {
        self.seq += 1;
        self.apply(next);
    }

    pub fn begin_refresh(&self) -> Ticket {
        Ticket(self.seq)
    }

    pub fn resolve(&mut self, ticket: Ticket, next: UpdateState) {
        if ticket.0 == self.seq {
            self.apply(next);
        }
    }

    pub fn begin_check(&mut self) -> Option<Ticket> {
        if self.busy() {
            return None;
        }
        self.error = None;
        Some(Ticket(self.seq))
    }

    pub fn begin_install(&mut self) -> bool {
        if self.busy() {
            return false;
        }
        self.error = None;
        true
    }

    pub fn begin_open_page(&mut self) {
        self.error = None;
    }

    pub fn open_page_failed(&mut self) {
        self.error = Some(OPEN_PAGE_FAILED.to_owned());
    }

    pub fn fail(&mut self, error: &CmdError) {
        self.error = Some(describe(error));
    }

    pub fn later(&mut self) -> Option<Ticket> {
        self.open = false;
        self.error = None;
        let version = match &self.state {
            UpdateState::Available(offer) => Some(offer.version.clone()),
            _ => self.undismissed.clone(),
        }?;
        self.declined = Some(version);
        self.undismissed = None;
        matches!(
            self.state,
            UpdateState::Available(_) | UpdateState::Checking
        )
        .then_some(Ticket(self.seq))
    }

    pub fn close(&mut self) -> Option<Ticket> {
        if self.installing() {
            None
        } else {
            self.later()
        }
    }

    fn apply(&mut self, next: UpdateState) {
        match &next {
            UpdateState::Available(offer) => {
                self.undismissed = Some(offer.version.clone());
                if self.declined.as_deref() != Some(offer.version.as_str()) {
                    self.open = true;
                }
            }
            UpdateState::Dismissed(offer) => {
                self.undismissed = None;
                self.declined = Some(offer.version.clone());
            }
            UpdateState::Checking => {}
            _ => self.undismissed = None,
        }
        self.state = next;
    }
}

pub fn progress_percent(received: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|total| *total > 0)?;
    let percent = (received as f64 / total as f64 * 100.0).floor();
    Some(percent.clamp(0.0, 100.0) as u8)
}

pub fn format_progress(received: u64, total: Option<u64>) -> String {
    match (progress_percent(received, total), total) {
        (Some(percent), Some(total)) => format!(
            "{} of {} ({percent}%)",
            format_bytes(received),
            format_bytes(total)
        ),
        _ => format_bytes(received),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseDate {
    pub unix_secs: i64,
}

pub fn parse_release_date(text: &str) -> Option<ReleaseDate> {
    let bytes = text.as_bytes();
    if !text.is_ascii() || bytes.len() < 10 {
        return None;
    }
    let digits = |from: usize, len: usize| -> Option<i64> {
        let part = bytes.get(from..from + len)?;
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')))
    };
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let (year, month, day) = (digits(0, 4)?, digits(5, 2)?, digits(8, 2)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > days_in_month {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if bytes.len() == 10 {
        return Some(ReleaseDate {
            unix_secs: days * 86_400,
        });
    }

    if !matches!(bytes[10], b'T' | b't' | b' ') || bytes.get(13) != Some(&b':') {
        return None;
    }
    let (hour, minute) = (digits(11, 2)?, digits(14, 2)?);
    if bytes.get(16) != Some(&b':') {
        return None;
    }
    let second = digits(17, 2)?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let mut at = 19;
    if bytes.get(at) == Some(&b'.') {
        let fraction = bytes[at + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if fraction == 0 {
            return None;
        }
        at += 1 + fraction;
    }
    let offset = match bytes.get(at..)? {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let (hours, minutes) = (digits(at + 1, 2)?, digits(at + 4, 2)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let total = hours * 3600 + minutes * 60;
            if *sign == b'+' { total } else { -total }
        }
        _ => return None,
    };
    Some(ReleaseDate {
        unix_secs: days * 86_400 + hour * 3600 + minute * 60 + second - offset,
    })
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

pub fn update_summary(state: &UpdateState) -> Option<String> {
    match state {
        UpdateState::Idle => None,
        UpdateState::Checking => Some("Checking for updates…".to_owned()),
        UpdateState::UpToDate => Some("WyVPN is up to date.".to_owned()),
        UpdateState::Available(offer) | UpdateState::Dismissed(offer) => {
            Some(format!("Version {} is available.", offer.version))
        }
        UpdateState::Disconnecting { version }
        | UpdateState::Downloading { version, .. }
        | UpdateState::Installing { version } => Some(format!("Installing version {version}…")),
        UpdateState::Relaunching { .. } => Some("Restarting WyVPN…".to_owned()),
        UpdateState::Failed { message } if message.is_empty() => {
            Some("The update check failed.".to_owned())
        }
        UpdateState::Failed { message } => Some(message.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::state::Offer;

    fn offer(version: &str) -> Offer {
        Offer {
            version: version.to_owned(),
            notes: "Fixes".to_owned(),
            date: Some("2026-10-20T10:00:00Z".to_owned()),
            installable: true,
            release_url: format!("https://github.com/adithyaharun/wyvpn/releases/tag/v{version}"),
        }
    }

    fn available() -> UpdateState {
        UpdateState::Available(offer("0.3.0"))
    }

    fn dismissed() -> UpdateState {
        UpdateState::Dismissed(offer("0.3.0"))
    }

    fn started(initial: UpdateState) -> Prompt {
        let mut prompt = Prompt::new();
        let ticket = prompt.begin_refresh();
        prompt.resolve(ticket, initial);
        prompt
    }

    fn rejection(message: &str) -> CmdError {
        CmdError {
            code: "invalid_request".to_owned(),
            message: message.to_owned(),
            retry: None,
        }
    }

    #[test]
    fn computes_a_percentage_only_when_the_total_is_known() {
        assert_eq!(progress_percent(250, Some(1000)), Some(25));
        assert_eq!(progress_percent(999, Some(1000)), Some(99));
        assert_eq!(progress_percent(2000, Some(1000)), Some(100));
        assert_eq!(progress_percent(10, None), None);
        assert_eq!(progress_percent(10, Some(0)), None);
    }

    #[test]
    fn formats_progress_with_and_without_a_total() {
        assert_eq!(
            format_progress(1_500_000, Some(6_000_000)),
            "1.5 MB of 6.0 MB (25%)"
        );
        assert_eq!(format_progress(1_500_000, None), "1.5 MB");
    }

    #[test]
    fn parses_a_date_only_release_date_as_utc_midnight() {
        assert_eq!(
            parse_release_date("2026-10-20"),
            Some(ReleaseDate {
                unix_secs: 1_792_454_400
            })
        );
    }

    #[test]
    fn parses_a_timestamp_with_an_offset() {
        let utc = parse_release_date("2026-10-20T10:00:00Z");
        assert_eq!(utc.map(|d| d.unix_secs), Some(1_792_454_400 + 36_000));
        assert_eq!(parse_release_date("2026-10-20 12:30:00+02:30"), utc);
        assert_eq!(parse_release_date("2026-10-20T10:00:00.250Z"), utc);
    }

    #[test]
    fn rejects_invalid_release_dates() {
        for text in [
            "soon",
            "",
            "2026-02-30",
            "2026-13-01",
            "2026-10-20Tjunk",
            "2026-10-20T10:00:00",
            "2026-10-20T25:00:00Z",
            "2026-10-20T10:00:00+24:00",
            "2026-10-20T10:00:00Zjunk",
            "2026-10-20T10:00:00.Z",
            "+202-+1-+5",
            "2026-10-2",
            "2026-10-20 ",
        ] {
            assert_eq!(parse_release_date(text), None, "{text}");
        }
    }

    #[test]
    fn treats_checks_and_installs_as_busy() {
        let busy = |state: UpdateState| started(state).busy();
        assert!(busy(UpdateState::Checking));
        assert!(busy(UpdateState::Downloading {
            version: "1".to_owned(),
            received: 0,
            total: None
        }));
        assert!(busy(UpdateState::Relaunching {
            version: "1".to_owned()
        }));
        assert!(!busy(available()));
        assert!(!busy(UpdateState::Failed {
            message: "x".to_owned()
        }));
    }

    #[test]
    fn summarizes_each_result() {
        assert_eq!(update_summary(&UpdateState::Idle), None);
        assert_eq!(
            update_summary(&UpdateState::UpToDate).as_deref(),
            Some("WyVPN is up to date.")
        );
        assert_eq!(
            update_summary(&available()).as_deref(),
            Some("Version 0.3.0 is available.")
        );
        assert_eq!(
            update_summary(&UpdateState::Failed {
                message: "Could not reach the update server.".to_owned()
            })
            .as_deref(),
            Some("Could not reach the update server.")
        );
        assert_eq!(
            update_summary(&UpdateState::Failed {
                message: String::new()
            })
            .as_deref(),
            Some("The update check failed.")
        );
    }

    #[test]
    fn opens_when_the_backend_already_has_an_undismissed_update() {
        assert!(started(available()).is_open());
    }

    #[test]
    fn stays_closed_for_a_dismissed_update() {
        let prompt = started(dismissed());
        assert_eq!(prompt.state(), &dismissed());
        assert!(!prompt.is_open());
    }

    #[test]
    fn follows_state_events_and_opens_when_an_update_is_found() {
        let mut prompt = started(UpdateState::Idle);
        prompt.on_event(UpdateState::Checking);
        assert_eq!(prompt.state(), &UpdateState::Checking);
        assert!(!prompt.is_open());
        prompt.on_event(available());
        assert!(prompt.is_open());
    }

    #[test]
    fn asks_the_backend_again_when_the_window_is_shown() {
        let mut prompt = started(dismissed());
        let ticket = prompt.begin_refresh();
        prompt.resolve(ticket, UpdateState::Available(offer("0.3.1")));
        assert!(prompt.is_open());
    }

    #[test]
    fn does_not_reopen_a_dismissed_version_when_the_window_is_shown() {
        let mut prompt = started(dismissed());
        let ticket = prompt.begin_refresh();
        prompt.resolve(ticket, available());
        assert_eq!(prompt.state(), &available());
        assert!(!prompt.is_open());
    }

    fn closed_while_checking() -> (Prompt, Ticket) {
        let mut prompt = started(available());
        assert!(prompt.is_open());
        prompt.on_event(UpdateState::Checking);
        let ticket = prompt.close().expect("dismiss requested");
        assert!(!prompt.is_open());
        (prompt, ticket)
    }

    #[test]
    fn dismisses_the_offer_that_was_showing() {
        let (mut prompt, ticket) = closed_while_checking();
        prompt.resolve(ticket, UpdateState::Checking);
        prompt.on_event(dismissed());
        assert!(!prompt.is_open());
    }

    #[test]
    fn keeps_the_sheet_closed_when_the_same_version_comes_back_available() {
        let (mut prompt, _) = closed_while_checking();
        prompt.on_event(available());
        assert_eq!(prompt.state(), &available());
        assert!(!prompt.is_open());
        assert_eq!(prompt.error(), None);
    }

    #[test]
    fn opens_again_for_a_newer_version() {
        let (mut prompt, ticket) = closed_while_checking();
        prompt.resolve(ticket, UpdateState::Checking);
        prompt.on_event(UpdateState::Available(offer("0.3.1")));
        assert!(prompt.is_open());
    }

    #[test]
    fn does_not_dismiss_when_closed_during_a_check_that_had_no_offer() {
        let mut prompt = started(UpdateState::UpToDate);
        prompt.show();
        prompt.on_event(UpdateState::Checking);
        assert_eq!(prompt.close(), None);
        assert!(!prompt.is_open());
    }

    #[test]
    fn offers_the_same_version_again_after_a_failed_install() {
        let mut prompt = started(available());
        assert!(prompt.is_open());
        prompt.on_event(UpdateState::Disconnecting {
            version: "0.3.0".to_owned(),
        });
        prompt.on_event(UpdateState::Failed {
            message: "The update could not be downloaded.".to_owned(),
        });
        assert_eq!(prompt.close(), None);
        assert!(!prompt.is_open());

        prompt.on_event(UpdateState::Checking);
        prompt.on_event(available());
        assert!(prompt.is_open());
    }

    #[test]
    fn prompt_opens_the_sheet() {
        let mut prompt = started(UpdateState::Idle);
        prompt.prompt();
        assert!(prompt.is_open());
    }

    #[test]
    fn keeps_the_result_of_its_own_check_inline_unless_an_update_is_found() {
        let mut prompt = started(UpdateState::Idle);
        let ticket = prompt.begin_check().expect("not busy");
        prompt.on_event(UpdateState::UpToDate);
        prompt.resolve(ticket, UpdateState::UpToDate);
        assert_eq!(prompt.state(), &UpdateState::UpToDate);
        assert!(!prompt.is_open());

        let ticket = prompt.begin_check().expect("not busy");
        prompt.on_event(available());
        prompt.resolve(ticket, available());
        assert!(prompt.is_open());
    }

    #[test]
    fn opens_for_a_menu_check_prompt_that_arrives_after_its_own_check() {
        let mut prompt = started(UpdateState::Idle);
        let ticket = prompt.begin_check().expect("not busy");
        prompt.resolve(ticket, UpdateState::UpToDate);
        assert!(!prompt.is_open());

        prompt.prompt();
        assert!(prompt.is_open());
    }

    #[test]
    fn shows_a_rejected_check_inline() {
        let mut prompt = started(UpdateState::Idle);
        prompt.begin_check().expect("not busy");
        prompt.fail(&rejection("an update is already in progress"));
        assert_eq!(prompt.error(), Some("an update is already in progress"));
        assert!(!prompt.is_open());
    }

    #[test]
    fn does_not_start_a_check_while_busy() {
        let mut prompt = started(UpdateState::Checking);
        assert_eq!(prompt.begin_check(), None);
        assert!(!prompt.begin_install());
    }

    #[test]
    fn later_dismisses_an_available_update_and_closes() {
        let mut prompt = started(available());
        assert!(prompt.is_open());
        let ticket = prompt.later().expect("dismiss requested");
        prompt.resolve(ticket, dismissed());
        assert!(!prompt.is_open());
        assert_eq!(prompt.state(), &dismissed());
    }

    #[test]
    fn closes_a_dismissed_offer_without_calling_the_backend() {
        let mut prompt = started(dismissed());
        prompt.show();
        assert_eq!(prompt.close(), None);
        assert!(!prompt.is_open());
    }

    #[test]
    fn cannot_be_closed_while_installing() {
        let mut prompt = started(available());
        prompt.on_event(UpdateState::Downloading {
            version: "0.3.0".to_owned(),
            received: 1,
            total: Some(2),
        });
        assert_eq!(prompt.close(), None);
        assert!(prompt.is_open());
    }

    #[test]
    fn reports_an_install_that_the_backend_rejects() {
        let mut prompt = started(available());
        assert!(prompt.begin_install());
        prompt.fail(&rejection("there is no update to install"));
        assert_eq!(prompt.error(), Some("there is no update to install"));
    }

    #[test]
    fn reports_a_browser_that_would_not_open() {
        let mut prompt = started(available());
        prompt.begin_open_page();
        prompt.open_page_failed();
        assert_eq!(
            prompt.error(),
            Some("WyVPN couldn't open your browser. Try again.")
        );
    }
}
