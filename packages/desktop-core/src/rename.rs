use wyvpn_ipc::ProfileSummary;

use crate::format::js_trim;

pub use crate::errors::describe_rename_error as error_message;

pub const NAME_LIMIT: usize = 64;
pub const DEFAULT_HINT: &str = "Press Enter to save or Escape to cancel.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submission {
    Blocked,
    Close,
    Save(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hint<'a> {
    Error(&'a str),
    TooLong,
    Reset(&'a str),
    Default,
}

impl Hint<'_> {
    pub fn text(&self) -> String {
        match self {
            Self::Error(message) => (*message).to_owned(),
            Self::TooLong => format!("Use {NAME_LIMIT} characters or fewer."),
            Self::Reset(name) => format!("Reset to {name}"),
            Self::Default => DEFAULT_HINT.to_owned(),
        }
    }
}

pub fn too_long(draft: &str) -> bool {
    js_trim(draft).chars().count() > NAME_LIMIT
}

pub fn submission(draft: &str, profile: &ProfileSummary) -> Submission {
    if too_long(draft) {
        return Submission::Blocked;
    }
    let name = js_trim(draft);
    if name == profile.name || (name.is_empty() && imported_name(profile).is_none()) {
        Submission::Close
    } else {
        Submission::Save(name.to_owned())
    }
}

pub fn hint<'a>(draft: &str, profile: &'a ProfileSummary, error: Option<&'a str>) -> Hint<'a> {
    if let Some(message) = error {
        return Hint::Error(message);
    }
    if too_long(draft) {
        return Hint::TooLong;
    }
    match imported_name(profile) {
        Some(name) if js_trim(draft).is_empty() => Hint::Reset(name),
        _ => Hint::Default,
    }
}

fn imported_name(profile: &ProfileSummary) -> Option<&str> {
    profile
        .imported_name
        .as_deref()
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CmdError;
    use wyvpn_ipc::{AuthMode, Transport};

    fn profile(name: &str, imported: Option<&str>) -> ProfileSummary {
        ProfileSummary {
            id: "p1".to_owned(),
            name: name.to_owned(),
            server_name: "gw".to_owned(),
            server_host: "vpn.example.com".to_owned(),
            user: "alice".to_owned(),
            auth_mode: AuthMode::Pin,
            transports: vec![Transport::WireGuard],
            imported_name: imported.map(str::to_owned),
        }
    }

    fn rejection(message: &str) -> CmdError {
        CmdError {
            code: "invalid_request".to_owned(),
            message: message.to_owned(),
            retry: None,
        }
    }

    #[test]
    fn saves_a_new_name_trimmed() {
        assert_eq!(
            submission("  Work  ", &profile("Office", None)),
            Submission::Save("Work".to_owned())
        );
    }

    #[test]
    fn resets_to_the_imported_name_when_the_value_is_cleared() {
        let renamed = profile("Work", Some("Office"));
        assert_eq!(hint("", &renamed, None).text(), "Reset to Office");
        assert_eq!(submission("", &renamed), Submission::Save(String::new()));
    }

    #[test]
    fn closes_without_saving_when_an_unrenamed_profile_is_cleared() {
        assert_eq!(submission(" ", &profile("Office", None)), Submission::Close);
    }

    #[test]
    fn closes_without_saving_when_the_name_is_unchanged() {
        assert_eq!(
            submission(" Office ", &profile("Office", None)),
            Submission::Close
        );
    }

    #[test]
    fn keeps_editing_and_shows_the_daemons_reason_when_a_name_is_rejected() {
        let message = error_message(&rejection("name must not contain control characters"));
        assert_eq!(message, "name must not contain control characters");
        assert_eq!(
            hint("Work", &profile("Office", None), Some(&message)),
            Hint::Error("name must not contain control characters")
        );
    }

    #[test]
    fn asks_to_update_the_daemon_when_it_does_not_know_rename() {
        let message = error_message(&rejection(
            "unknown variant `rename_profile`, expected one of `connect`",
        ));
        assert!(message.contains("Update the daemon"));
    }

    #[test]
    fn counts_emoji_as_one_character_each_toward_the_name_limit() {
        let name = "😀".repeat(40);
        assert!(!too_long(&name));
        assert_eq!(hint(&name, &profile("Office", None), None), Hint::Default);
        assert_eq!(
            submission(&name, &profile("Office", None)),
            Submission::Save(name)
        );
    }

    #[test]
    fn blocks_saving_a_name_over_64_characters() {
        let office = profile("Office", None);
        let over = "😀".repeat(65);
        assert!(too_long(&over));
        assert_eq!(
            hint(&over, &office, None).text(),
            "Use 64 characters or fewer."
        );
        assert_eq!(submission(&over, &office), Submission::Blocked);

        let padded = format!(" {} ", "😀".repeat(64));
        assert!(!too_long(&padded));
        assert_eq!(hint(&padded, &office, None), Hint::Default);
        assert!(matches!(submission(&padded, &office), Submission::Save(_)));
    }

    #[test]
    fn blank_draft_on_a_renamed_profile_resets_to_the_imported_name() {
        let renamed = profile("Work", Some("Office"));
        assert_eq!(hint("  ", &renamed, None), Hint::Reset("Office"));
        assert_eq!(submission("  ", &renamed), Submission::Save(String::new()));
    }

    #[test]
    fn an_error_takes_precedence_over_the_length_hint() {
        let over = "x".repeat(NAME_LIMIT + 1);
        assert_eq!(
            hint(&over, &profile("Office", None), Some("rejected")),
            Hint::Error("rejected")
        );
    }

    #[test]
    fn the_length_hint_names_the_limit() {
        assert_eq!(Hint::TooLong.text(), "Use 64 characters or fewer.");
    }

    #[test]
    fn prompts_for_save_or_cancel_by_default() {
        assert_eq!(
            hint("Work", &profile("Office", None), None).text(),
            "Press Enter to save or Escape to cancel."
        );
    }
}
