use wyvpn_ipc::{ConnectionState, Transport};

use crate::about::AppInfo;

const BYTE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < BYTE_UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let digits = if value < 100.0 { 1 } else { 0 };
    format!("{} {}", to_fixed(value, digits), BYTE_UNITS[unit])
}

// Exact ties round up; Rust's formatter rounds them to even.
fn to_fixed(value: f64, digits: usize) -> String {
    let exact = format!("{value:.60}");
    let (whole, fraction) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut whole: u64 = whole.parse().unwrap_or(0);
    let mut kept: u64 = fraction[..digits].parse().unwrap_or(0);
    if fraction.as_bytes()[digits] >= b'5' {
        kept += 1;
        if kept == 10_u64.pow(digits as u32) {
            kept = 0;
            whole += 1;
        }
    }
    if digits == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{kept:0digits$}")
    }
}

pub fn uptime_secs(now_secs: u64, since_secs: u64) -> u64 {
    now_secs.saturating_sub(since_secs)
}

pub fn format_uptime(total_seconds: u64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    let clock = format!("{hours}:{minutes:02}:{seconds:02}");
    if days > 0 {
        format!("{days}d {clock}")
    } else {
        clock
    }
}

pub fn transport_label(transport: Transport) -> &'static str {
    match transport {
        Transport::WireGuard => "WireGuard",
        Transport::OpenVpn => "OpenVPN",
    }
}

pub fn state_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Disconnected => "Disconnected",
        ConnectionState::Connecting => "Connecting",
        ConnectionState::Connected => "Connected",
        ConnectionState::Disconnecting => "Disconnecting",
        ConnectionState::Error => "Error",
    }
}

pub fn join_names<S: AsRef<str>>(names: &[S]) -> String {
    match names {
        [] => String::new(),
        [only] => only.as_ref().to_owned(),
        [init @ .., last] => {
            let head: Vec<&str> = init.iter().map(AsRef::as_ref).collect();
            format!("{} and {}", head.join(", "), last.as_ref())
        }
    }
}

pub(crate) fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}'
}

pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn format_clock(time: LocalTime) -> String {
    format!("{:02}:{:02}:{:02}", time.hour, time.minute, time.second)
}

pub fn format_app_version(info: &AppInfo) -> String {
    format!("WyVPN {} ({} {})", info.version, info.os, info.arch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_in_human_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1_234), "1.2 KB");
        assert_eq!(format_bytes(345_000_000), "345 MB");
        assert_eq!(format_bytes(2_500_000_000), "2.5 GB");
    }

    #[test]
    fn rounds_exact_ties_up() {
        assert_eq!(format_bytes(1_250), "1.3 KB");
        assert_eq!(format_bytes(999_500), "1000 KB");
        assert_eq!(format_bytes(100_500), "101 KB");
    }

    #[test]
    fn formats_uptime_as_a_clock() {
        assert_eq!(format_uptime(0), "0:00:00");
        assert_eq!(format_uptime(3_723), "1:02:03");
        assert_eq!(format_uptime(90_061), "1d 1:01:01");
    }

    #[test]
    fn clamps_uptime_at_zero_under_clock_skew() {
        assert_eq!(uptime_secs(100, 40), 60);
        assert_eq!(uptime_secs(40, 100), 0);
    }

    #[test]
    fn zero_pads_local_clock_parts() {
        let time = LocalTime {
            hour: 0,
            minute: 9,
            second: 0,
        };
        assert_eq!(format_clock(time), "00:09:00");
        let time = LocalTime {
            hour: 9,
            minute: 0,
            second: 9,
        };
        assert_eq!(format_clock(time), "09:00:09");
    }

    #[test]
    fn labels_transports_and_joins_names() {
        assert_eq!(transport_label(Transport::WireGuard), "WireGuard");
        assert_eq!(transport_label(Transport::OpenVpn), "OpenVPN");
        assert_eq!(join_names(&["Office"]), "Office");
        assert_eq!(join_names(&["A", "B", "C"]), "A, B and C");
        assert_eq!(join_names::<&str>(&[]), "");
    }
}
