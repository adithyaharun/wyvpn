use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::about::AppInfo;
use crate::format::format_app_version;

pub type ToastId = u64;

pub const TOAST_LIMIT: usize = 3;
pub const TOAST_LIFETIME: Duration = Duration::from_millis(8_000);
const RESUME_FLOOR: Duration = Duration::from_millis(2_000);
const BURST_LIMIT: usize = 10;
const BURST_WINDOW: Duration = Duration::from_millis(10_000);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorDetails {
    pub name: String,
    pub message: String,
    pub stack: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub id: ToastId,
    pub details: ErrorDetails,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hold {
    Hover,
    Focus,
}

#[derive(Debug)]
struct Timer {
    deadline: Option<Instant>,
    remaining: Duration,
    holds: HashSet<Hold>,
}

#[derive(Debug)]
pub struct Queue {
    items: Vec<Toast>,
    timers: HashMap<ToastId, Timer>,
    recent: Vec<Instant>,
    next: ToastId,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            timers: HashMap::new(),
            recent: Vec::new(),
            next: 1,
        }
    }

    pub fn items(&self) -> &[Toast] {
        &self.items
    }

    pub fn report(
        &mut self,
        details: ErrorDetails,
        source: Option<&str>,
        now: Instant,
    ) -> Option<ToastId> {
        if is_ignorable(&details, source) {
            return None;
        }
        if let Some(existing) = self.items.iter().find(|toast| {
            toast.details.name == details.name && toast.details.message == details.message
        }) {
            return Some(existing.id);
        }

        self.recent
            .retain(|at| now.saturating_duration_since(*at) < BURST_WINDOW);
        if self.recent.len() >= BURST_LIMIT {
            return None;
        }
        self.recent.push(now);

        let id = self.next;
        self.next += 1;
        self.items.push(Toast { id, details });
        while self.items.len() > TOAST_LIMIT {
            let dropped = self.items.remove(0);
            self.timers.remove(&dropped.id);
        }
        self.timers.insert(
            id,
            Timer {
                deadline: Some(now + TOAST_LIFETIME),
                remaining: TOAST_LIFETIME,
                holds: HashSet::new(),
            },
        );
        Some(id)
    }

    pub fn dismiss(&mut self, id: ToastId) {
        self.timers.remove(&id);
        self.items.retain(|toast| toast.id != id);
    }

    pub fn pause(&mut self, id: ToastId, hold: Hold, now: Instant) {
        let Some(timer) = self.timers.get_mut(&id) else {
            return;
        };
        if timer.deadline.is_some_and(|deadline| deadline <= now) {
            self.dismiss(id);
            return;
        }
        timer.holds.insert(hold);
        if let Some(deadline) = timer.deadline.take() {
            timer.remaining = deadline.saturating_duration_since(now);
        }
    }

    pub fn resume(&mut self, id: ToastId, hold: Hold, now: Instant) {
        let Some(timer) = self.timers.get_mut(&id) else {
            return;
        };
        timer.holds.remove(&hold);
        if timer.holds.is_empty() && timer.deadline.is_none() {
            timer.deadline = Some(now + timer.remaining.max(RESUME_FLOOR));
        }
    }

    pub fn expire(&mut self, now: Instant) {
        let due: Vec<ToastId> = self
            .timers
            .iter()
            .filter(|(_, timer)| timer.deadline.is_some_and(|deadline| deadline <= now))
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.dismiss(id);
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.timers
            .values()
            .filter_map(|timer| timer.deadline)
            .min()
    }

    pub fn clear(&mut self) {
        self.timers.clear();
        self.recent.clear();
        self.items.clear();
    }
}

pub fn is_ignorable(details: &ErrorDetails, source: Option<&str>) -> bool {
    is_noise(&details.message)
        || source.is_some_and(from_extension)
        || details.stack.as_deref().is_some_and(from_extension)
}

fn is_noise(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("resizeobserver loop") || lower == "script error" || lower == "script error."
}

fn from_extension(text: &str) -> bool {
    const PREFIXES: [&str; 5] = ["chrome", "moz", "safari", "safari-web", "ms-browser"];
    const MARKER: &str = "-extension://";
    let lower = text.to_ascii_lowercase();
    lower.match_indices(MARKER).any(|(at, _)| {
        PREFIXES.iter().any(|prefix| {
            lower[..at].strip_suffix(prefix).is_some_and(|before| {
                !before
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        })
    })
}

pub fn format_details(details: &ErrorDetails, info: Option<&AppInfo>) -> String {
    let heading = if details.message.is_empty() {
        details.name.clone()
    } else {
        format!("{}: {}", details.name, details.message)
    };
    let frames = details
        .stack
        .as_deref()
        .map(|stack| match stack.strip_prefix(heading.as_str()) {
            Some(rest) => rest.strip_prefix('\n').unwrap_or(rest),
            None => stack,
        });
    let mut lines = Vec::new();
    if let Some(info) = info {
        lines.push(format_app_version(info));
    }
    lines.push(heading);
    if let Some(frames) = frames.filter(|frames| !frames.is_empty()) {
        lines.push(frames.to_owned());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn error(message: &str) -> ErrorDetails {
        ErrorDetails {
            name: "Error".to_owned(),
            message: message.to_owned(),
            stack: None,
        }
    }

    fn messages(queue: &Queue) -> Vec<&str> {
        queue
            .items()
            .iter()
            .map(|toast| toast.details.message.as_str())
            .collect()
    }

    #[test]
    fn adds_a_toast_for_an_error() {
        let mut queue = Queue::new();
        let details = ErrorDetails {
            name: "TypeError".to_owned(),
            message: "boom".to_owned(),
            stack: None,
        };
        assert!(queue.report(details, None, Instant::now()).is_some());
        assert_eq!(queue.items().len(), 1);
        assert_eq!(queue.items()[0].details.name, "TypeError");
        assert_eq!(queue.items()[0].details.message, "boom");
    }

    #[test]
    fn de_duplicates_identical_messages() {
        let mut queue = Queue::new();
        let now = Instant::now();
        let first = queue.report(error("same"), None, now);
        let second = queue.report(error("same"), None, now);
        assert_eq!(second, first);
        assert_eq!(messages(&queue), ["same"]);
    }

    #[test]
    fn keeps_only_the_newest_toasts() {
        let mut queue = Queue::new();
        let now = Instant::now();
        for i in 0..TOAST_LIMIT + 2 {
            queue.report(error(&format!("error {i}")), None, now);
        }
        assert_eq!(messages(&queue), ["error 2", "error 3", "error 4"]);
    }

    #[test]
    fn dismisses_after_a_while() {
        let mut queue = Queue::new();
        let start = Instant::now();
        queue.report(error("fades"), None, start);
        queue.expire(start + TOAST_LIFETIME - ms(1));
        assert_eq!(queue.items().len(), 1);
        queue.expire(start + TOAST_LIFETIME);
        assert_eq!(queue.items().len(), 0);
    }

    #[test]
    fn pauses_while_hovered_or_focused() {
        let mut queue = Queue::new();
        let start = Instant::now();
        let id = queue.report(error("held"), None, start).unwrap();

        let paused = start + TOAST_LIFETIME - ms(1000);
        queue.pause(id, Hold::Hover, paused);
        queue.pause(id, Hold::Focus, paused);
        let later = paused + TOAST_LIFETIME * 2;
        queue.expire(later);
        assert_eq!(queue.items().len(), 1);

        queue.resume(id, Hold::Hover, later);
        let much_later = later + TOAST_LIFETIME * 2;
        queue.expire(much_later);
        assert_eq!(queue.items().len(), 1);

        queue.resume(id, Hold::Focus, much_later);
        queue.expire(much_later + ms(1999));
        assert_eq!(queue.items().len(), 1);
        queue.expire(much_later + ms(2000));
        assert_eq!(queue.items().len(), 0);
    }

    #[test]
    fn pausing_an_overdue_toast_dismisses_it() {
        let mut queue = Queue::new();
        let start = Instant::now();
        let id = queue.report(error("late"), None, start).unwrap();
        queue.pause(id, Hold::Hover, start + TOAST_LIFETIME + ms(1));
        assert_eq!(queue.items().len(), 0);
        assert_eq!(queue.next_deadline(), None);
    }

    #[test]
    fn a_toast_pushed_out_by_the_limit_loses_its_timer() {
        let mut queue = Queue::new();
        let start = Instant::now();
        for i in 0..=TOAST_LIMIT as u64 {
            queue.report(error(&format!("e{i}")), None, start + ms(i * 1000));
        }
        assert_eq!(queue.items().len(), TOAST_LIMIT);
        assert_eq!(
            queue.next_deadline(),
            Some(start + ms(1000) + TOAST_LIFETIME)
        );
    }

    #[test]
    fn clearing_resets_the_burst_window() {
        let mut queue = Queue::new();
        let now = Instant::now();
        for i in 0..10 {
            queue.report(error(&format!("b{i}")), None, now);
        }
        assert_eq!(queue.report(error("blocked"), None, now), None);
        queue.clear();
        assert!(queue.report(error("again"), None, now).is_some());
    }

    #[test]
    fn dismisses_on_request() {
        let mut queue = Queue::new();
        let id = queue.report(error("bye"), None, Instant::now()).unwrap();
        queue.dismiss(id);
        assert_eq!(queue.items().len(), 0);
    }

    #[test]
    fn ignores_resize_observer_noise_and_extension_errors() {
        let mut queue = Queue::new();
        let now = Instant::now();
        assert_eq!(
            queue.report(
                error("ResizeObserver loop completed with undelivered notifications."),
                None,
                now
            ),
            None
        );
        assert_eq!(
            queue.report(error("x"), Some("chrome-extension://abc/content.js"), now),
            None
        );
        let from_extension = ErrorDetails {
            stack: Some("Error: y\n    at moz-extension://abc/inject.js:1:1".to_owned()),
            ..error("y")
        };
        assert_eq!(queue.report(from_extension, None, now), None);
        assert_eq!(queue.items().len(), 0);
    }

    #[test]
    fn recognises_extension_schemes_on_word_boundaries() {
        assert!(from_extension("safari-web-extension://x/a.js"));
        assert!(from_extension("at (ms-browser-extension://x)"));
        assert!(!from_extension("notchrome-extension://x"));
        assert!(!from_extension("https://example.com/extension://"));
        assert!(is_noise("Script error."));
        assert!(!is_noise("Script error: more"));
    }

    #[test]
    fn stops_accepting_reports_during_a_burst() {
        let mut queue = Queue::new();
        let now = Instant::now();
        for i in 0..50 {
            queue.report(error(&format!("burst {i}")), None, now);
        }
        assert_eq!(messages(&queue), ["burst 7", "burst 8", "burst 9"]);
    }

    #[test]
    fn accepts_reports_again_once_the_burst_window_passes() {
        let mut queue = Queue::new();
        let now = Instant::now();
        for i in 0..10 {
            queue.report(error(&format!("burst {i}")), None, now);
        }
        assert_eq!(queue.report(error("blocked"), None, now + ms(9_999)), None);
        assert!(
            queue
                .report(error("open"), None, now + ms(10_000))
                .is_some()
        );
    }

    #[test]
    fn reports_the_next_deadline() {
        let mut queue = Queue::new();
        let now = Instant::now();
        assert_eq!(queue.next_deadline(), None);
        queue.report(error("a"), None, now);
        queue.report(error("b"), None, now + ms(500));
        assert_eq!(queue.next_deadline(), Some(now + TOAST_LIFETIME));
    }

    #[test]
    fn joins_the_version_error_and_stack_without_repeating_the_heading() {
        let details = ErrorDetails {
            name: "TypeError".to_owned(),
            message: "boom".to_owned(),
            stack: Some("TypeError: boom\n    at run (app.js:1:1)".to_owned()),
        };
        let info = AppInfo {
            version: "0.1.0".to_owned(),
            os: "macOS".to_owned(),
            arch: "aarch64".to_owned(),
        };
        assert_eq!(
            format_details(&details, Some(&info)),
            "WyVPN 0.1.0 (macOS aarch64)\nTypeError: boom\n    at run (app.js:1:1)"
        );
    }

    #[test]
    fn leaves_out_what_is_not_known() {
        assert_eq!(format_details(&error("x"), None), "Error: x");
    }
}
