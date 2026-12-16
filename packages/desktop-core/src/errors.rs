use serde_json::Value;

use crate::error::CmdError;
use crate::format::is_js_space;

const KNOWN_CODES: [&str; 15] = [
    "not_implemented",
    "not_found",
    "invalid_request",
    "invalid_state",
    "already_exists",
    "unsupported_auth",
    "auth_failed",
    "timeout",
    "server",
    "internal",
    "daemon_unavailable",
    "too_large",
    "io",
    "permission_denied",
    "service_setup",
];

const MAX_MESSAGE_CHARS: usize = 256;

pub const OUTDATED_RENAME: &str =
    "Renaming needs a newer WyVPN service. Update the daemon, then try again.";
pub const OUTDATED_LOG: &str =
    "The connection log needs a newer WyVPN service. Update the daemon, then open the log again.";

pub fn from_json(value: &Value) -> CmdError {
    match value {
        Value::Object(fields) => {
            let code = fields
                .get("code")
                .and_then(Value::as_str)
                .filter(|code| KNOWN_CODES.contains(code))
                .unwrap_or("internal");
            CmdError {
                code: code.to_owned(),
                message: fields
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                retry: fields
                    .get("retry")
                    .and_then(Value::as_str)
                    .filter(|token| !token.is_empty())
                    .map(str::to_owned),
            }
        }
        Value::String(message) => CmdError {
            code: "internal".to_owned(),
            message: message.clone(),
            retry: None,
        },
        _ => CmdError {
            code: "internal".to_owned(),
            message: String::new(),
            retry: None,
        },
    }
}

pub fn describe(error: &CmdError) -> String {
    match error.code.as_str() {
        "auth_failed" => "The PIN was rejected. Try again.".to_owned(),
        "daemon_unavailable" => {
            "The WyVPN service isn't running. Start wyvpnd and try again.".to_owned()
        }
        "permission_denied" => {
            "Your account isn't allowed to do that. Ask an administrator.".to_owned()
        }
        "too_large" => {
            "That file is too large to be a profile. Choose a different file.".to_owned()
        }
        "io" => "The file couldn't be read. Check that you can open it and try again.".to_owned(),
        "timeout" => {
            "The server didn't respond in time. Check your network and try again.".to_owned()
        }
        "unsupported_auth" => {
            "This profile uses a sign-in method that isn't supported yet.".to_owned()
        }
        _ if error.message.is_empty() => "Something went wrong. Try again.".to_owned(),
        _ => error.message.clone(),
    }
}

pub fn is_duplicate_import(error: &CmdError) -> bool {
    error.code == "already_exists"
}

pub fn duplicate_name(error: &CmdError) -> Option<String> {
    let chars: Vec<char> = error.message.chars().take(MAX_MESSAGE_CHARS).collect();
    (0..chars.len()).find_map(|start| match_duplicate(&chars, start))
}

pub fn is_unknown_request(error: &CmdError) -> bool {
    error.code == "invalid_request"
        && error
            .message
            .to_ascii_lowercase()
            .contains("unknown variant")
}

pub fn describe_rename_error(error: &CmdError) -> String {
    if is_unknown_request(error) {
        OUTDATED_RENAME.to_owned()
    } else if error.code == "not_found" {
        "This profile no longer exists. It may have been removed.".to_owned()
    } else {
        describe(error)
    }
}

pub fn describe_log_error(error: &CmdError) -> String {
    if error.code == "invalid_request" {
        OUTDATED_LOG.to_owned()
    } else {
        describe(error)
    }
}

fn is_quote(c: char) -> bool {
    c == '"' || c == '\''
}

fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn starts_with_ignore_case(chars: &[char], at: usize, word: &str) -> bool {
    let word: Vec<char> = word.chars().collect();
    chars.get(at..at + word.len()).is_some_and(|slice| {
        slice
            .iter()
            .zip(&word)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

fn space_run(chars: &[char], at: usize) -> usize {
    chars[at.min(chars.len())..]
        .iter()
        .take_while(|c| is_js_space(**c))
        .count()
}

// Backtracks in the order of /profile\s+["']?(.+?)["']?\s+already exists/i.
fn match_duplicate(chars: &[char], start: usize) -> Option<String> {
    if !starts_with_ignore_case(chars, start, "profile") {
        return None;
    }
    let after_word = start + "profile".len();
    for spaces in (1..=space_run(chars, after_word)).rev() {
        let body = after_word + spaces;
        let opening: &[usize] = if chars.get(body).is_some_and(|c| is_quote(*c)) {
            &[1, 0]
        } else {
            &[0]
        };
        for &quote in opening {
            let name_start = body + quote;
            let line_end = chars[name_start.min(chars.len())..]
                .iter()
                .position(|c| is_line_end(*c))
                .map_or(chars.len(), |at| name_start + at);
            let mut name_end = name_start + 1;
            while name_end <= line_end {
                let closing: &[usize] = if chars.get(name_end).is_some_and(|c| is_quote(*c)) {
                    &[1, 0]
                } else {
                    &[0]
                };
                for &close in closing {
                    let gap = name_end + close;
                    for run in (1..=space_run(chars, gap)).rev() {
                        if starts_with_ignore_case(chars, gap + run, "already exists") {
                            return Some(chars[name_start..name_end].iter().collect());
                        }
                    }
                }
                name_end += 1;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn error(code: &str, message: &str) -> CmdError {
        CmdError {
            code: code.to_owned(),
            message: message.to_owned(),
            retry: None,
        }
    }

    #[test]
    fn normalizes_command_rejections() {
        assert_eq!(
            from_json(&json!({"code": "auth_failed", "message": "x"})).code,
            "auth_failed"
        );
        assert_eq!(
            from_json(&json!({"code": "weird", "message": "x"})).code,
            "internal"
        );
        assert_eq!(from_json(&json!("boom")).message, "boom");
    }

    #[test]
    fn describes_auth_failures_without_echoing_input() {
        assert_eq!(
            describe(&error("auth_failed", "bad pin 1234")),
            "The PIN was rejected. Try again."
        );
    }

    #[test]
    fn detects_duplicate_imports_by_code_only() {
        let duplicate = error(
            "already_exists",
            "profile Office already exists; use replace to overwrite",
        );
        assert!(is_duplicate_import(&duplicate));
        assert_eq!(duplicate_name(&duplicate).as_deref(), Some("Office"));
        assert!(!is_duplicate_import(&CmdError {
            code: "invalid_state".to_owned(),
            ..duplicate
        }));
    }

    #[test]
    fn keeps_the_retry_token_from_a_rejection() {
        let with_token =
            from_json(&json!({"code": "already_exists", "message": "x", "retry": "tok"}));
        assert_eq!(with_token.code, "already_exists");
        assert_eq!(
            serde_json::to_value(&with_token).unwrap(),
            json!({"code": "already_exists", "message": "x", "retry": "tok"})
        );
        let numeric = from_json(&json!({"code": "already_exists", "message": "x", "retry": 7}));
        assert_eq!(
            serde_json::to_value(&numeric).unwrap(),
            json!({"code": "already_exists", "message": "x"})
        );
    }

    fn unknown() -> CmdError {
        error(
            "invalid_request",
            "unknown variant `rename_profile`, expected one of `list_profiles`, `connect` at line 1 column 40",
        )
    }

    fn bad_name() -> CmdError {
        error("invalid_request", "name must be at most 64 characters")
    }

    #[test]
    fn recognises_an_unknown_request_type() {
        assert!(is_unknown_request(&unknown()));
        assert!(!is_unknown_request(&bad_name()));
        assert!(!is_unknown_request(&error("internal", "unknown variant")));
    }

    #[test]
    fn asks_to_update_the_daemon_only_when_rename_is_unknown() {
        assert_eq!(describe_rename_error(&unknown()), OUTDATED_RENAME);
        assert!(OUTDATED_RENAME.contains("Update the daemon"));
        assert_eq!(
            describe_rename_error(&bad_name()),
            "name must be at most 64 characters"
        );
    }

    #[test]
    fn treats_any_invalid_log_request_as_an_older_daemon() {
        assert_eq!(
            describe_log_error(&error("invalid_request", "anything")),
            OUTDATED_LOG
        );
        assert!(OUTDATED_LOG.contains("Update the daemon"));
        assert!(describe_log_error(&error("timeout", "")).contains("didn't respond"));
    }

    #[test]
    fn extracts_quoted_and_spaced_duplicate_names() {
        let name = |message: &str| duplicate_name(&error("already_exists", message));
        assert_eq!(
            name("Profile \"My VPN\" already exists").as_deref(),
            Some("My VPN")
        );
        assert_eq!(
            name("profile 'Home' ALREADY EXISTS").as_deref(),
            Some("Home")
        );
        assert_eq!(
            name("profile  Work  already exists").as_deref(),
            Some("Work")
        );
        assert_eq!(name("no such thing"), None);
    }

    #[test]
    fn ignores_names_past_the_message_cap() {
        let long = format!("{}profile X already exists", "a".repeat(300));
        assert_eq!(duplicate_name(&error("already_exists", &long)), None);
        let multiline = error("already_exists", "profile A\nB already exists");
        assert_eq!(duplicate_name(&multiline), None);
    }

    #[test]
    fn falls_back_to_a_generic_message() {
        assert_eq!(
            describe(&error("server", "")),
            "Something went wrong. Try again."
        );
        assert_eq!(describe(&error("server", "boom")), "boom");
    }
}
