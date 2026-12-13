use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, fmt};

pub const LOG_DIR_ENV: &str = "WYVPN_LOG_DIR";
const MAX_LOG_FILES: usize = 8;
const DAILY_BYTES: u64 = 64 * 1024 * 1024;
const SESSION_TARGET_OFF: &str = "wyvpnd::session=off";

pub fn init(filter: impl Fn() -> EnvFilter) -> Option<WorkerGuard> {
    let mut failures = Vec::new();
    let mut opened = None;
    for dir in log_dirs(std::env::var_os(LOG_DIR_ENV)) {
        match file_writer(&dir) {
            Ok(writer) => {
                opened = Some(writer);
                break;
            }
            Err(err) => failures.push((dir, err)),
        }
    }
    let (file_layer, guard) = match opened {
        Some((writer, guard)) => {
            let writer = Budgeted::new(writer, DAILY_BYTES);
            let layer = fmt::layer()
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .with_filter(filter());
            (Some(layer), Some(guard))
        }
        None => (None, None),
    };
    let stdout_filter = match SESSION_TARGET_OFF.parse() {
        Ok(directive) => filter().add_directive(directive),
        Err(_) => filter(),
    };
    tracing_subscriber::registry()
        .with(fmt::layer().with_filter(stdout_filter))
        .with(file_layer)
        .init();
    for (dir, err) in failures {
        tracing::warn!(dir = %dir.display(), %err, "cannot use the log directory");
    }
    guard
}

fn log_dirs(env: Option<OsString>) -> Vec<PathBuf> {
    match env.filter(|dir| !dir.is_empty()) {
        Some(dir) => vec![PathBuf::from(dir)],
        None => platform_dirs(),
    }
}

fn data_logs_dir() -> PathBuf {
    crate::storage::default_dir().join("logs")
}

#[cfg(target_os = "macos")]
fn platform_dirs() -> Vec<PathBuf> {
    vec![PathBuf::from("/Library/Logs/WyVPN"), data_logs_dir()]
}

#[cfg(windows)]
fn platform_dirs() -> Vec<PathBuf> {
    vec![data_logs_dir()]
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_dirs() -> Vec<PathBuf> {
    Vec::new()
}

fn file_writer(dir: &Path) -> io::Result<(NonBlocking, WorkerGuard)> {
    if dir == data_logs_dir() {
        crate::storage::prepare_dir(&crate::storage::default_dir())?;
    }
    prepare_dir(dir)?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("wyvpnd")
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(dir)
        .map_err(io::Error::other)?;
    Ok(tracing_appender::non_blocking(appender))
}

#[cfg(unix)]
fn prepare_dir(dir: &Path) -> io::Result<()> {
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(dir)?;
    let metadata = fs::symlink_metadata(dir)?;
    if !metadata.file_type().is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a real directory",
            dir.display()
        )));
    }
    if metadata.uid() != nix::unistd::geteuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not owned by the daemon user", dir.display()),
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o755))
}

#[cfg(windows)]
fn prepare_dir(dir: &Path) -> io::Result<()> {
    crate::storage::prepare_dir(dir)
}

#[derive(Clone)]
struct Budgeted<W> {
    inner: W,
    budget: Arc<Budget>,
}

struct Budget {
    limit: u64,
    day: AtomicU64,
    used: AtomicU64,
}

impl<W> Budgeted<W> {
    fn new(inner: W, limit: u64) -> Self {
        Self {
            inner,
            budget: Arc::new(Budget {
                limit,
                day: AtomicU64::new(utc_day()),
                used: AtomicU64::new(0),
            }),
        }
    }
}

fn utc_day() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() / 86_400)
}

impl<W: Write> Write for Budgeted<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let today = utc_day();
        if self.budget.day.swap(today, Ordering::Relaxed) != today {
            self.budget.used.store(0, Ordering::Relaxed);
        }
        let len = bytes.len() as u64;
        if self.budget.used.fetch_add(len, Ordering::Relaxed) + len > self.budget.limit {
            return Ok(bytes.len());
        }
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn override_variable_wins() {
        assert_eq!(
            log_dirs(Some("/tmp/wyvpn-logs".into())),
            vec![PathBuf::from("/tmp/wyvpn-logs")]
        );
        assert_eq!(log_dirs(Some("".into())), platform_dirs());
        assert_eq!(log_dirs(None), platform_dirs());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_falls_back_to_the_data_directory() {
        assert_eq!(platform_dirs()[1], data_logs_dir());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directory_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        fs::create_dir(&real).unwrap();
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(prepare_dir(&link).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn own_directory_is_accepted_and_tightened() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("logs");
        prepare_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).unwrap();
        prepare_dir(&dir).unwrap();
        let mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn file_writer_creates_a_daily_log_file() {
        let temp = tempfile::tempdir().unwrap();
        let (mut writer, guard) = file_writer(temp.path()).unwrap();
        writer.write_all(b"hello\n").unwrap();
        drop(guard);
        let names: Vec<String> = fs::read_dir(temp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 1);
        assert!(names[0].starts_with("wyvpnd.") && names[0].ends_with(".log"));
        let content = fs::read_to_string(temp.path().join(&names[0])).unwrap();
        assert_eq!(content, "hello\n");
    }

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn writes_past_the_daily_budget_are_dropped() {
        let sink = Sink::default();
        let mut writer = Budgeted::new(sink.clone(), 10);
        writer.write_all(b"12345").unwrap();
        writer.clone().write_all(b"67890").unwrap();
        writer.write_all(b"x").unwrap();
        assert_eq!(sink.0.lock().unwrap().as_slice(), b"1234567890");
    }

    #[test]
    fn budget_resets_on_a_new_day() {
        let sink = Sink::default();
        let mut writer = Budgeted::new(sink.clone(), 3);
        writer.write_all(b"abc").unwrap();
        writer.budget.day.store(0, Ordering::Relaxed);
        writer.write_all(b"d").unwrap();
        assert_eq!(sink.0.lock().unwrap().as_slice(), b"abcd");
    }
}
