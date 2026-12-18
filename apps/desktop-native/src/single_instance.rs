use std::io;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use gpui_kit::{App, Task};
use interprocess::local_socket::tokio::{Listener, Stream, prelude::*};
use interprocess::local_socket::{ListenerOptions, Name};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::runtime::Builder;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{sleep, timeout};

use crate::shell;

pub const INSTANCE_ID: &str = "com.aprdth.wyvpn.native";

const SHOW: &str = "show";
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const CONNECT_RETRY: Duration = Duration::from_millis(50);
const CONNECT_ATTEMPTS: u32 = 20;
const MAX_LINE: u64 = 64;
const MAX_CONNECTIONS: usize = 4;
const NOTIFY_ATTEMPTS: u32 = 2;
const NOTIFY_RETRY_DELAY: Duration = Duration::from_millis(500);
#[cfg(unix)]
const MAX_SOCKET_PATH: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    name: String,
    #[cfg(unix)]
    lock: std::path::PathBuf,
    #[cfg(windows)]
    sid: String,
}

impl Endpoint {
    #[cfg(unix)]
    pub fn in_dir(dir: &std::path::Path, id: &str) -> Self {
        Self {
            name: dir
                .join(format!("{id}.sock"))
                .to_string_lossy()
                .into_owned(),
            lock: dir.join(format!("{id}.lock")),
        }
    }

    #[cfg(windows)]
    pub fn named(id: &str, sid: &str, session: u32) -> Self {
        Self {
            name: format!("{id}-{sid}-{session}"),
            sid: sid.to_owned(),
        }
    }

    #[cfg(unix)]
    pub fn current() -> io::Result<Self> {
        let dir = state_dir(|name| std::env::var_os(name))
            .ok_or_else(|| io::Error::other("no per-user state directory"))?;
        ensure_private_dir(&dir)?;
        let endpoint = Self::in_dir(&dir, "instance");
        if endpoint.name.len() > MAX_SOCKET_PATH {
            return Err(io::Error::other("socket path too long"));
        }
        Ok(endpoint)
    }

    #[cfg(windows)]
    pub fn current() -> io::Result<Self> {
        let sid = current_user_sid().ok_or_else(|| io::Error::other("user SID unavailable"))?;
        let session =
            current_session_id().ok_or_else(|| io::Error::other("session id unavailable"))?;
        Ok(Self::named(INSTANCE_ID, &sid, session))
    }

    fn local_name(&self) -> io::Result<Name<'_>> {
        #[cfg(unix)]
        {
            self.name
                .as_str()
                .to_fs_name::<interprocess::local_socket::GenericFilePath>()
        }
        #[cfg(windows)]
        {
            self.name
                .as_str()
                .to_ns_name::<interprocess::local_socket::GenericNamespaced>()
        }
    }

    async fn connect(&self) -> io::Result<Stream> {
        with_timeout(Stream::connect(self.local_name()?)).await
    }

    async fn connect_with_retry(&self) -> io::Result<Stream> {
        let mut attempt = 0;
        loop {
            match self.connect().await {
                Err(error)
                    if attempt + 1 < CONNECT_ATTEMPTS
                        && matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) =>
                {
                    attempt += 1;
                    sleep(CONNECT_RETRY).await;
                }
                result => return result,
            }
        }
    }

    #[cfg(unix)]
    fn verify_server(&self, connection: &Stream) -> io::Result<()> {
        match connection.peer_creds()?.euid() {
            Some(uid) if uid == euid() => Ok(()),
            _ => Err(impostor()),
        }
    }

    #[cfg(windows)]
    fn verify_server(&self, connection: &Stream) -> io::Result<()> {
        match peer_pid(connection).and_then(process_sid) {
            Some(sid) if sid == self.sid => Ok(()),
            _ => Err(impostor()),
        }
    }

    #[cfg(windows)]
    fn security_descriptor(
        &self,
    ) -> io::Result<interprocess::os::windows::security_descriptor::SecurityDescriptor> {
        let sddl = widestring::U16CString::from_str(format!("D:P(A;;GA;;;{})", self.sid))
            .map_err(io::Error::other)?;
        interprocess::os::windows::security_descriptor::SecurityDescriptor::deserialize(&sddl)
    }
}

fn impostor() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the instance socket is not owned by this user",
    )
}

#[cfg(windows)]
fn peer_pid(connection: &Stream) -> Option<u32> {
    connection.peer_creds().ok()?.pid().and_then(pid_u32)
}

#[cfg(windows)]
fn pid_u32(pid: u32) -> Option<u32> {
    Some(pid)
}

#[cfg(any(windows, test))]
fn validated_pid(os_reported: Option<u32>, reply: &str) -> io::Result<u32> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "unexpected reply");
    let replied: u32 = reply.trim().parse().map_err(|_| invalid())?;
    if replied == 0 || replied == u32::MAX || os_reported.is_some_and(|pid| pid != replied) {
        return Err(invalid());
    }
    Ok(os_reported.unwrap_or(replied))
}

#[cfg(unix)]
fn euid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn state_dir(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;

    let absolute = |name: &str| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(target_os = "macos") {
        absolute("HOME")?.join("Library/Application Support")
    } else {
        absolute("XDG_STATE_HOME")
            .or_else(|| absolute("HOME").map(|home| home.join(".local/state")))?
    };
    Some(base.join(INSTANCE_ID))
}

#[cfg(unix)]
fn ensure_private_dir(dir: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let handle = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)?;
    let meta = handle.metadata()?;
    if !meta.is_dir() || meta.uid() != euid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the state directory is not owned by this user",
        ));
    }
    if meta.mode() & 0o077 != 0 {
        handle.set_permissions(std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(windows)]
fn current_session_id() -> Option<u32> {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;

    let mut session = 0u32;
    // SAFETY: the out-pointer is a live u32.
    (unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } != 0).then_some(session)
}

#[cfg(windows)]
fn current_user_sid() -> Option<String> {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;

    // SAFETY: GetCurrentProcessId has no preconditions.
    process_sid(unsafe { GetCurrentProcessId() })
}

#[cfg(windows)]
fn process_sid(pid: u32) -> Option<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::TOKEN_QUERY;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: plain Win32 call; a null result means the process is unavailable.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut token: HANDLE = null_mut();
    // SAFETY: `process` is a live handle and the out-pointer is a live HANDLE.
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } != 0;
    let sid = if opened { token_sid(token) } else { None };
    // SAFETY: each handle was opened above and is closed exactly once.
    unsafe {
        if opened {
            CloseHandle(token);
        }
        CloseHandle(process);
    }
    sid
}

#[cfg(windows)]
fn token_sid(token: windows_sys::Win32::Foundation::HANDLE) -> Option<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_USER, TokenUser};

    let mut len = 0u32;
    // SAFETY: a null buffer of size 0 asks only for the required length.
    unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len) };
    if len == 0 {
        return None;
    }
    let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: the buffer holds at least `len` bytes and is 8-aligned.
    if unsafe { GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), len, &mut len) }
        == 0
    {
        return None;
    }
    // SAFETY: a successful TokenUser query wrote a TOKEN_USER at the start of the buffer.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut wide: *mut u16 = null_mut();
    // SAFETY: `sid` points into the buffer, which outlives the call; `wide` receives a LocalAlloc string.
    if unsafe { ConvertSidToStringSidW(sid, &mut wide) } == 0 {
        return None;
    }
    // SAFETY: `wide` is a NUL-terminated UTF-16 string owned until LocalFree.
    unsafe {
        let mut length = 0;
        while *wide.add(length) != 0 {
            length += 1;
        }
        let text = String::from_utf16(std::slice::from_raw_parts(wide, length)).ok();
        LocalFree(wide.cast());
        text
    }
}

#[cfg(windows)]
pub fn grant_foreground(pid: u32) {
    // SAFETY: plain Win32 call with a process id.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
}

#[cfg(not(windows))]
pub fn grant_foreground(_: u32) {}

pub struct Primary {
    listener: Listener,
    #[cfg(unix)]
    _lock: std::fs::File,
}

pub enum Claim {
    Primary(Primary),
    Existing,
}

pub async fn claim(endpoint: &Endpoint) -> io::Result<Claim> {
    #[cfg(unix)]
    let lock = {
        use std::os::unix::fs::OpenOptionsExt as _;

        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&endpoint.lock)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(Claim::Existing),
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        // Holding the lock makes any socket file left here a corpse of a dead instance.
        match std::fs::remove_file(&endpoint.name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        lock
    };
    let options = ListenerOptions::new().name(endpoint.local_name()?);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt as _;
        options.security_descriptor(endpoint.security_descriptor()?)
    };
    match options.create_tokio() {
        Ok(listener) => Ok(Claim::Primary(Primary {
            listener,
            #[cfg(unix)]
            _lock: lock,
        })),
        Err(error) => match endpoint.connect().await {
            Ok(_) => Ok(Claim::Existing),
            Err(_) => Err(error),
        },
    }
}

impl Primary {
    pub async fn serve(self, commands: UnboundedSender<Command>, mut stop: oneshot::Receiver<()>) {
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        loop {
            let permit = tokio::select! {
                biased;
                _ = &mut stop => return,
                permit = slots.clone().acquire_owned() => match permit {
                    Ok(permit) => permit,
                    Err(_) => return,
                },
            };
            let accepted = tokio::select! {
                accepted = self.listener.accept() => accepted,
                _ = &mut stop => return,
            };
            match accepted {
                Ok(connection) => {
                    let commands = commands.clone();
                    tokio::spawn(async move {
                        if let Err(error) = handle(connection, &commands).await {
                            eprintln!("single instance: {error}");
                        }
                        drop(permit);
                    });
                }
                Err(error) => {
                    eprintln!("single instance: {error}");
                    sleep(CONNECT_RETRY).await;
                }
            }
        }
    }
}

async fn with_timeout<T>(future: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(IO_TIMEOUT, future)
        .await
        .map_err(|_| io::ErrorKind::TimedOut)?
}

async fn handle(connection: Stream, commands: &UnboundedSender<Command>) -> io::Result<()> {
    let mut reader = BufReader::new(&connection);
    let mut line = String::new();
    with_timeout((&mut reader).take(MAX_LINE).read_line(&mut line)).await?;
    if line.trim() != SHOW {
        return Ok(());
    }
    let mut writer = &connection;
    with_timeout(writer.write_all(format!("{}\n", std::process::id()).as_bytes())).await?;
    // The client closes after granting foreground rights; showing earlier would race them.
    let _ = with_timeout(reader.read(&mut [0u8; 1])).await;
    let _ = commands.send(Command::Show);
    Ok(())
}

pub async fn notify(endpoint: &Endpoint, grant_foreground: impl FnOnce(u32)) -> io::Result<()> {
    let connection = endpoint.connect_with_retry().await?;
    endpoint.verify_server(&connection)?;
    let mut writer = &connection;
    with_timeout(writer.write_all(format!("{SHOW}\n").as_bytes())).await?;
    let mut reader = BufReader::new(&connection);
    let mut line = String::new();
    with_timeout((&mut reader).take(MAX_LINE).read_line(&mut line)).await?;
    #[cfg(windows)]
    grant_foreground(validated_pid(peer_pid(&connection), &line)?);
    #[cfg(not(windows))]
    let _ = (grant_foreground, line);
    Ok(())
}

pub struct Instance {
    commands: UnboundedReceiver<Command>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

pub enum Startup {
    Primary(Instance),
    Existing,
}

pub fn start(endpoint: &Endpoint) -> io::Result<Startup> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<io::Result<bool>>();
    let (command_tx, commands) = unbounded_channel();
    let (stop_tx, stop_rx) = oneshot::channel();
    let endpoint = endpoint.clone();
    let thread = std::thread::Builder::new()
        .name("wyvpn-instance".to_owned())
        .spawn(move || {
            let runtime = match Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            runtime.block_on(async move {
                match claim(&endpoint).await {
                    Ok(Claim::Primary(primary)) => {
                        let _ = ready_tx.send(Ok(true));
                        primary.serve(command_tx, stop_rx).await;
                    }
                    Ok(Claim::Existing) => {
                        let _ = ready_tx.send(Ok(false));
                    }
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                    }
                }
            });
            runtime.shutdown_background();
        })?;
    let ready = ready_rx
        .recv()
        .map_err(|_| io::Error::other("instance thread exited"))
        .and_then(|result| result);
    match ready {
        Ok(true) => Ok(Startup::Primary(Instance {
            commands,
            stop: Some(stop_tx),
            thread: Some(thread),
        })),
        other => {
            let _ = thread.join();
            other.map(|_| Startup::Existing)
        }
    }
}

pub fn notify_existing(endpoint: &Endpoint, grant_foreground: impl FnOnce(u32)) -> io::Result<()> {
    let runtime = Builder::new_current_thread().enable_all().build()?;
    let result = runtime.block_on(notify(endpoint, grant_foreground));
    // A named-pipe connect can sit in the blocking pool; dropping the runtime would wait for it.
    runtime.shutdown_background();
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Retry {
    Again,
    Unreachable,
    Standalone,
}

fn after_notify_failure(kind: io::ErrorKind, attempt: u32) -> Retry {
    if kind == io::ErrorKind::PermissionDenied {
        Retry::Standalone
    } else if attempt + 1 < NOTIFY_ATTEMPTS {
        Retry::Again
    } else {
        Retry::Unreachable
    }
}

pub enum Acquired {
    Primary(Instance),
    Notified,
    Standalone,
    Unreachable,
}

pub fn acquire(endpoint: &Endpoint, grant_foreground: impl Fn(u32)) -> Acquired {
    acquire_with(endpoint, grant_foreground, NOTIFY_RETRY_DELAY)
}

fn acquire_with(
    endpoint: &Endpoint,
    grant_foreground: impl Fn(u32),
    retry_delay: Duration,
) -> Acquired {
    let mut attempt = 0;
    loop {
        match start(endpoint) {
            Ok(Startup::Primary(instance)) => return Acquired::Primary(instance),
            Ok(Startup::Existing) => match notify_existing(endpoint, &grant_foreground) {
                Ok(()) => return Acquired::Notified,
                Err(error) => {
                    eprintln!("could not reach the running instance: {error}");
                    match after_notify_failure(error.kind(), attempt) {
                        Retry::Again => {
                            attempt += 1;
                            std::thread::sleep(retry_delay);
                        }
                        Retry::Unreachable => return Acquired::Unreachable,
                        Retry::Standalone => return Acquired::Standalone,
                    }
                }
            },
            Err(error) => {
                eprintln!("single instance unavailable: {error}");
                return Acquired::Standalone;
            }
        }
    }
}

impl Instance {
    pub async fn next(&mut self) -> Option<Command> {
        self.commands.recv().await
    }

    #[cfg(test)]
    pub fn recv_timeout(&mut self, limit: Duration) -> Option<Command> {
        let deadline = std::time::Instant::now() + limit;
        loop {
            if let Ok(command) = self.commands.try_recv() {
                return Some(command);
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn forward(mut instance: Instance, cx: &mut App) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Some(Command::Show) = instance.next().await {
            cx.update(shell::show_main);
        }
    })
}

#[cfg(test)]
pub(crate) struct TestEndpoint {
    pub endpoint: Endpoint,
    #[cfg(unix)]
    dir: std::path::PathBuf,
}

#[cfg(test)]
impl TestEndpoint {
    pub fn new(tag: &str) -> Self {
        #[cfg(unix)]
        {
            let dir = std::env::temp_dir().join(format!("wsi-{}-{tag}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self {
                endpoint: Endpoint::in_dir(&dir, "t"),
                dir,
            }
        }
        #[cfg(windows)]
        {
            Self {
                endpoint: Endpoint::named(
                    &format!("wyvpn-test-{}-{tag}", std::process::id()),
                    &current_user_sid().unwrap(),
                    0,
                ),
            }
        }
    }
}

#[cfg(all(test, unix))]
impl Drop for TestEndpoint {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    fn primary(endpoint: &Endpoint) -> Instance {
        match start(endpoint).unwrap() {
            Startup::Primary(instance) => instance,
            Startup::Existing => panic!("expected to be the first instance"),
        }
    }

    fn send_raw(endpoint: &Endpoint, bytes: &[u8]) {
        Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let connection = endpoint.connect().await.unwrap();
                let mut writer = &connection;
                writer.write_all(bytes).await.unwrap();
            });
    }

    #[test]
    fn a_second_launch_shows_the_first_instance() {
        let test = TestEndpoint::new("show");
        let mut first = primary(&test.endpoint);

        let mut granted = None;
        notify_existing(&test.endpoint, |pid| granted = Some(pid)).unwrap();

        assert_eq!(granted, cfg!(windows).then(std::process::id));
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[test]
    fn every_launch_is_forwarded() {
        let test = TestEndpoint::new("many");
        let mut first = primary(&test.endpoint);

        notify_existing(&test.endpoint, |_| {}).unwrap();
        notify_existing(&test.endpoint, |_| {}).unwrap();

        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[test]
    fn a_running_instance_is_detected() {
        let test = TestEndpoint::new("dup");
        let _first = primary(&test.endpoint);
        assert!(matches!(start(&test.endpoint).unwrap(), Startup::Existing));
    }

    #[test]
    fn unknown_messages_do_not_show_the_window() {
        let test = TestEndpoint::new("junk");
        let mut first = primary(&test.endpoint);
        send_raw(&test.endpoint, b"quit\n");
        assert_eq!(first.recv_timeout(Duration::from_millis(300)), None);

        notify_existing(&test.endpoint, |_| {}).unwrap();
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[test]
    fn an_oversized_request_line_is_ignored() {
        let test = TestEndpoint::new("long");
        let mut first = primary(&test.endpoint);
        let mut line = vec![b'a'; 100];
        line.extend_from_slice(b"show\n");
        send_raw(&test.endpoint, &line);
        assert_eq!(first.recv_timeout(Duration::from_millis(300)), None);

        notify_existing(&test.endpoint, |_| {}).unwrap();
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[test]
    fn a_non_utf8_request_is_ignored() {
        let test = TestEndpoint::new("utf8");
        let mut first = primary(&test.endpoint);
        send_raw(&test.endpoint, &[0xff, 0xfe, b'\n']);
        assert_eq!(first.recv_timeout(Duration::from_millis(300)), None);

        notify_existing(&test.endpoint, |_| {}).unwrap();
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[test]
    fn a_client_gives_up_on_a_server_that_never_replies() {
        let test = TestEndpoint::new("mute");
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let Claim::Primary(primary) = claim(&test.endpoint).await.unwrap() else {
                panic!("expected to claim the endpoint");
            };
            let server = tokio::spawn(async move {
                let _held = primary.listener.accept().await;
                sleep(Duration::from_secs(30)).await;
            });
            let started = std::time::Instant::now();
            let error = notify(&test.endpoint, |_| panic!("no pid was granted"))
                .await
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            assert!(started.elapsed() < Duration::from_secs(10));
            server.abort();
        });
    }

    #[test]
    fn the_pid_comes_from_the_os_and_must_match_the_reply() {
        assert_eq!(validated_pid(Some(42), "42\n").unwrap(), 42);
        assert_eq!(validated_pid(None, "42\n").unwrap(), 42);
        assert!(validated_pid(Some(42), "43\n").is_err());
        assert!(validated_pid(None, "0\n").is_err());
        assert!(validated_pid(None, "4294967295\n").is_err());
        assert!(validated_pid(None, "-1\n").is_err());
        assert!(validated_pid(None, "show\n").is_err());
    }

    #[test]
    fn failed_notifications_are_retried_once_then_reported() {
        let denied = io::ErrorKind::PermissionDenied;
        assert_eq!(after_notify_failure(denied, 0), Retry::Standalone);
        assert_eq!(
            after_notify_failure(io::ErrorKind::NotFound, 0),
            Retry::Again
        );
        assert_eq!(
            after_notify_failure(io::ErrorKind::TimedOut, NOTIFY_ATTEMPTS - 1),
            Retry::Unreachable
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_held_lock_without_a_socket_is_unreachable_not_a_second_instance() {
        let test = TestEndpoint::new("hung");
        let lock = std::fs::File::create(&test.endpoint.lock).unwrap();
        lock.lock().unwrap();
        let result = acquire_with(&test.endpoint, |_| {}, Duration::from_millis(10));
        assert!(matches!(result, Acquired::Unreachable));
    }

    #[test]
    fn acquire_notifies_a_running_instance() {
        let test = TestEndpoint::new("acquire");
        let mut first = primary(&test.endpoint);
        let result = acquire_with(&test.endpoint, |_| {}, Duration::from_millis(10));
        assert!(matches!(result, Acquired::Notified));
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[cfg(unix)]
    #[test]
    fn a_stale_socket_file_is_replaced() {
        let test = TestEndpoint::new("stale");
        drop(std::os::unix::net::UnixListener::bind(&test.endpoint.name).unwrap());
        assert!(std::path::Path::new(&test.endpoint.name).exists());

        let mut first = primary(&test.endpoint);
        notify_existing(&test.endpoint, |_| {}).unwrap();
        assert_eq!(first.recv_timeout(WAIT), Some(Command::Show));
    }

    #[cfg(unix)]
    #[test]
    fn a_new_instance_can_start_after_the_first_exits() {
        let test = TestEndpoint::new("restart");
        drop(primary(&test.endpoint));
        let mut second = primary(&test.endpoint);
        notify_existing(&test.endpoint, |_| {}).unwrap();
        assert_eq!(second.recv_timeout(WAIT), Some(Command::Show));
    }

    #[cfg(unix)]
    #[test]
    fn the_state_directory_is_per_user() {
        use std::ffi::OsString;
        use std::path::PathBuf;

        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        if cfg!(target_os = "macos") {
            let dir = state_dir(env(&[("HOME", "/Users/u")]));
            assert_eq!(
                dir,
                Some(PathBuf::from(
                    "/Users/u/Library/Application Support/com.aprdth.wyvpn.native"
                ))
            );
            assert_eq!(state_dir(env(&[("HOME", "relative")])), None);
        } else {
            let dir = state_dir(env(&[("XDG_STATE_HOME", "/state"), ("HOME", "/home/u")]));
            assert_eq!(dir, Some(PathBuf::from("/state/com.aprdth.wyvpn.native")));
            let dir = state_dir(env(&[("XDG_STATE_HOME", "state"), ("HOME", "/home/u")]));
            assert_eq!(
                dir,
                Some(PathBuf::from(
                    "/home/u/.local/state/com.aprdth.wyvpn.native"
                ))
            );
        }
        assert_eq!(state_dir(env(&[])), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_open_to_others_is_tightened() {
        use std::os::unix::fs::PermissionsExt as _;

        let test = TestEndpoint::new("mode");
        let dir = test.endpoint.lock.parent().unwrap().join("state");
        ensure_private_dir(&dir).unwrap();
        let mode =
            |dir: &std::path::Path| std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);

        for open in [0o755, 0o770, 0o707] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(open)).unwrap();
            ensure_private_dir(&dir).unwrap();
            assert_eq!(mode(&dir), 0o700);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_state_directory_is_rejected() {
        let test = TestEndpoint::new("link");
        let parent = test.endpoint.lock.parent().unwrap().to_owned();
        let target = parent.join("real");
        std::fs::create_dir(&target).unwrap();
        let link = parent.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(ensure_private_dir(&link).is_err());
    }
}
