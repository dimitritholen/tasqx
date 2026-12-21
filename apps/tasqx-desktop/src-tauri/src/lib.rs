//! Tauri host for Tasqx Desktop.
//!
//! Thin by design (DESIGN.md D160): the host owns the OS seam — the daemon
//! socket on Unix, the named pipe on Windows — plus the one local file the
//! graph's saved views live in, and opening a tasqx release page in the
//! browser, and nothing else. It never
//! parses a frame, never knows a method name, and never applies a task rule.
//! Lines go out as the frontend wrote them and come back as the daemon sent
//! them, over the `tasqx://line` / `tasqx://closed` events.

use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(windows)]
mod pipe;

/// The connection handle. `std::os::unix::net::UnixStream` and `pipe::Pipe`
/// both read, write and `try_clone`, which is the whole interface used here, so
/// one code path covers both platforms.
#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Stream = pipe::Pipe;

/// Emitted per line the daemon sends, as `{ attempt, line }`.
const EVENT_LINE: &str = "tasqx://line";
/// Emitted exactly once when a connection ends, as `{ attempt, reason }`.
const EVENT_CLOSED: &str = "tasqx://closed";

/// The error string `daemon_connect` returns when a disconnect or a later
/// connect overtook it while it was still opening.
const CONNECT_SUPERSEDED: &str = "connect superseded";

/// The prefix of the error `daemon_connect` returns when nothing listens on
/// the address, followed by `: <address>`. The client turns it into a banner
/// that says so and names the command that starts a daemon (D303).
const DAEMON_NOT_RUNNING: &str = "daemon_not_running";

/// The error string `daemon_send` returns when there is no connection; the
/// client maps it onto its `transport_unavailable` error code.
const TRANSPORT_UNAVAILABLE: &str = "transport_unavailable";

#[derive(Serialize)]
pub struct ConnectInfo {
    /// The address actually used, after defaulting.
    socket: String,
}

/// Where a connection's lines and its one close go: the webview in the app,
/// a channel in the tests.
trait Sink: Send + 'static {
    fn line(&self, line: String);
    fn closed(&self, reason: String);
}

/// The webview, with every event tagged by the generation of the connection
/// it belongs to, which is the `attempt` `daemon_reserve` handed out. A
/// replaced connection's thread can still emit after the replacement is up
/// (an emit happens outside the lock), so the frontend keeps only the events
/// of the attempt it is waiting on.
#[derive(Clone)]
struct Webview {
    app: AppHandle,
    attempt: u64,
}

#[derive(Clone, Serialize)]
struct LineEvent {
    attempt: u64,
    line: String,
}

#[derive(Clone, Serialize)]
struct ClosedEvent {
    attempt: u64,
    reason: String,
}

impl Sink for Webview {
    fn line(&self, line: String) {
        let attempt = self.attempt;
        let _ = self.app.emit(EVENT_LINE, LineEvent { attempt, line });
    }
    fn closed(&self, reason: String) {
        let attempt = self.attempt;
        let _ = self.app.emit(EVENT_CLOSED, ClosedEvent { attempt, reason });
    }
}

/// The live connection: the queue its writer thread drains, and a handle kept
/// only to shut it down.
struct Connection {
    generation: u64,
    lines: mpsc::Sender<String>,
    stream: Stream,
}

/// The single live connection. `generation` rises on every connect attempt
/// and every disconnect, so a connect still opening can tell it was
/// overtaken, and the threads of a replaced connection can recognise
/// themselves as stale and stay silent. It only changes under the `live`
/// lock, which is what makes the close event exactly once.
#[derive(Default)]
struct Daemon {
    live: Mutex<Option<Connection>>,
    generation: AtomicU64,
}

/// Resolve the socket address from an explicit `$TASQX_SOCK` value: a
/// non-empty one wins, anything else falls through to the platform default.
/// Split out from the env read so the rule is testable.
fn socket_from_env(env: Option<&str>) -> String {
    match env {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => platform_default_socket(),
    }
}

/// The stable default address, mirroring `default_socket` in
/// crates/tasqx-cli/src/backend.rs — the two must not drift, or the desktop
/// looks for a daemon where the CLI never starts one.
fn platform_default_socket() -> String {
    #[cfg(windows)]
    {
        "tasqx-default".to_string()
    }
    #[cfg(unix)]
    {
        if let Some(dirs) = directories::ProjectDirs::from("dev", "tasqx", "tasqx") {
            if let Some(rt) = dirs.runtime_dir() {
                return rt.join("tasqx.sock").to_string_lossy().into_owned();
            }
            return dirs
                .data_dir()
                .join("tasqx.sock")
                .to_string_lossy()
                .into_owned();
        }
        "/tmp/tasqx.sock".to_string()
    }
}

/// Open a client stream. Unix connects to the socket path; Windows opens the
/// named pipe for overlapped read and write (see `pipe`), waiting out a busy
/// pipe as `connect_stream` in crates/tasqx-core/src/daemon/socket.rs does through
/// `interprocess`. A bare name is given the `\\.\pipe\` prefix the daemon
/// listens on.
#[cfg(unix)]
fn open_stream(socket: &str) -> std::io::Result<Stream> {
    Stream::connect(socket)
}

#[cfg(windows)]
fn open_stream(socket: &str) -> std::io::Result<Stream> {
    let path = if socket.starts_with(r"\\") {
        socket.to_string()
    } else {
        format!(r"\\.\pipe\{socket}")
    };
    pipe::Pipe::open(&path)
}

/// Unblock the reader and writer threads parked on clones of `stream`.
fn shutdown(stream: &Stream) {
    #[cfg(unix)]
    let _ = stream.shutdown(std::net::Shutdown::Both);
    #[cfg(windows)]
    stream.shutdown();
}

/// Drop any live connection, silence its threads, and overtake every connect
/// still opening. Answers the new generation, which only a connect reserved by
/// this call may install.
fn reserve(daemon: &Daemon) -> u64 {
    let mut live = daemon.live.lock().expect("daemon connection lock");
    if let Some(conn) = live.take() {
        shutdown(&conn.stream);
    }
    daemon.generation.fetch_add(1, Ordering::SeqCst) + 1
}

/// A disconnect is a reservation nobody claims.
fn close_connection(daemon: &Daemon) {
    reserve(daemon);
}

/// End connection `generation` from one of its own threads. True only for the
/// first caller while it is still the live one, which is the one that emits
/// the close event.
fn end_connection(daemon: &Daemon, generation: u64) -> bool {
    let mut live = daemon.live.lock().expect("daemon connection lock");
    if live.as_ref().map(|conn| conn.generation) != Some(generation) {
        return false;
    }
    daemon.generation.fetch_add(1, Ordering::SeqCst);
    if let Some(conn) = live.take() {
        shutdown(&conn.stream);
    }
    true
}

/// One line per daemon frame until EOF or an I/O error, then one close event.
fn read_lines(sink: impl Sink, daemon: Arc<Daemon>, reader: Stream, generation: u64) {
    let current = || daemon.generation.load(Ordering::SeqCst) == generation;
    let mut reason = "eof".to_string();
    for line in BufReader::new(reader).lines() {
        if !current() {
            return;
        }
        match line {
            Ok(line) => sink.line(line),
            Err(err) => {
                reason = err.to_string();
                break;
            }
        }
    }
    if end_connection(&daemon, generation) {
        sink.closed(reason);
    }
}

/// Write each queued frame in the order `daemon_send` queued it, until the
/// connection is dropped. A failed write ends the connection, and its reason
/// is the close event's.
fn write_lines(
    sink: impl Sink,
    daemon: Arc<Daemon>,
    mut writer: Stream,
    lines: mpsc::Receiver<String>,
    generation: u64,
) {
    for line in lines {
        let write = writer
            .write_all(line.as_bytes())
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| writer.flush());
        if let Err(err) = write {
            if end_connection(&daemon, generation) {
                sink.closed(err.to_string());
            }
            return;
        }
    }
}

/// Connect to `socket`, replacing any live connection, and start its reader
/// and writer threads. Blocks for as long as the open does.
fn connect<S: Sink + Clone>(
    daemon: &Arc<Daemon>,
    sink: S,
    generation: u64,
    socket: &str,
) -> Result<(), String> {
    connect_with(daemon, sink, generation, || open_stream(socket)).map_err(|err| {
        if err == DAEMON_NOT_RUNNING {
            format!("{DAEMON_NOT_RUNNING}: {socket}")
        } else {
            err
        }
    })
}

/// The reason a failed open reports. A missing pipe or socket file is "not
/// found", and a Unix socket file a dead daemon left behind refuses the
/// connection: both mean no daemon, which the app explains with a next step.
/// Anything else goes on in the OS's own words.
fn open_failure(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
            DAEMON_NOT_RUNNING.to_string()
        }
        _ => err.to_string(),
    }
}

/// `connect` with the open supplied, so the tests can hold it.
///
/// `generation` comes from `reserve`, which ran in order with every other
/// connect and disconnect. Anything reserved or disconnected since moves the
/// generation on, before the open (which can block for seconds on a busy
/// pipe) or after it, and then nothing is installed: the last request wins,
/// not the last open to finish.
fn connect_with<S: Sink + Clone>(
    daemon: &Arc<Daemon>,
    sink: S,
    generation: u64,
    open: impl FnOnce() -> std::io::Result<Stream>,
) -> Result<(), String> {
    if daemon.generation.load(Ordering::SeqCst) != generation {
        return Err(CONNECT_SUPERSEDED.to_string());
    }
    let stream = open().map_err(|e| open_failure(&e))?;
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    let writer = stream.try_clone().map_err(|e| e.to_string())?;
    let (lines, queue) = mpsc::channel();

    let mut live = daemon.live.lock().expect("daemon connection lock");
    if daemon.generation.load(Ordering::SeqCst) != generation {
        drop(live);
        shutdown(&stream);
        return Err(CONNECT_SUPERSEDED.to_string());
    }
    *live = Some(Connection {
        generation,
        lines,
        stream,
    });
    drop(live);

    let (d, s) = (Arc::clone(daemon), sink.clone());
    std::thread::spawn(move || read_lines(s, d, reader, generation));
    let d = Arc::clone(daemon);
    std::thread::spawn(move || write_lines(sink, d, writer, queue, generation));
    Ok(())
}

/// Queue one frame for the writer thread. Never blocks on the daemon, so it
/// stays a main-thread command and frames leave in the order they were sent.
fn send(daemon: &Daemon, line: String) -> Result<(), String> {
    let live = daemon.live.lock().expect("daemon connection lock");
    let conn = live.as_ref().ok_or(TRANSPORT_UNAVAILABLE)?;
    conn.lines
        .send(line)
        .map_err(|_| TRANSPORT_UNAVAILABLE.to_string())
}

/// `$TASQX_SOCK` if non-empty, else the platform default.
#[tauri::command]
fn daemon_default_socket() -> String {
    socket_from_env(std::env::var("TASQX_SOCK").ok().as_deref())
}

/// Drop any live connection and answer the attempt a `daemon_connect` may
/// claim. A plain command, so it runs on the main thread in order with
/// `daemon_disconnect` and every other reservation: the order of the
/// requests, not of the opens, decides which connect wins.
#[tauri::command]
fn daemon_reserve(daemon: State<'_, Arc<Daemon>>) -> u64 {
    reserve(&daemon)
}

/// Open the connection `attempt` reserved, and start its reader and writer
/// threads; every event it emits carries `attempt`. Answers `connect
/// superseded` once a later reservation or a disconnect has overtaken it.
/// `async`: Tauri runs a plain command on the main thread, and the open can
/// wait seconds for a busy pipe.
#[tauri::command(async)]
fn daemon_connect(
    app: AppHandle,
    daemon: State<'_, Arc<Daemon>>,
    socket: Option<String>,
    attempt: u64,
) -> Result<ConnectInfo, String> {
    let socket = match socket {
        Some(s) if !s.is_empty() => s,
        _ => daemon_default_socket(),
    };
    connect(&daemon, Webview { app, attempt }, attempt, &socket)?;
    Ok(ConnectInfo { socket })
}

/// Queue one newline-terminated frame. Deliberately not `async`: an async
/// command runs on a thread pool, which could reorder frames the client sends
/// without waiting; the writer thread does the blocking part.
#[tauri::command]
fn daemon_send(daemon: State<'_, Arc<Daemon>>, line: String) -> Result<(), String> {
    send(&daemon, line)
}

#[tauri::command]
fn daemon_disconnect(daemon: State<'_, Arc<Daemon>>) -> Result<(), String> {
    close_connection(&daemon);
    Ok(())
}

/// Saved graph views (D160): presentation state in `appDataDir()`, never in
/// the tasqx store. The host only moves bytes — what the JSON means, and when
/// a file is corrupt, is decided in src/state/graphViews.ts.
const VIEWS_FILE: &str = "graph-views.json";

fn views_read_in(dir: &std::path::Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(dir.join(VIEWS_FILE)) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Write a temp file beside the target, flush it to disk, then rename it over:
/// a crash mid-write leaves the old file or the new one, never half of either.
fn views_write_in(dir: &std::path::Path, contents: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{VIEWS_FILE}.tmp"));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, dir.join(VIEWS_FILE))
}

/// Move an unreadable file aside as `graph-views.json.corrupt-<unix secs>.bak`
/// and answer that name. The stamp keeps an earlier casualty from being
/// overwritten; the `.bak` suffix is the one D160 names.
fn views_quarantine_in(dir: &std::path::Path, stamp: u64) -> std::io::Result<String> {
    let name = format!("{VIEWS_FILE}.corrupt-{stamp}.bak");
    std::fs::rename(dir.join(VIEWS_FILE), dir.join(&name))?;
    Ok(name)
}

fn app_data_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command]
fn graph_views_read(app: AppHandle) -> Result<Option<String>, String> {
    views_read_in(&app_data_dir(&app)?).map_err(|e| e.to_string())
}

#[tauri::command]
fn graph_views_write(app: AppHandle, contents: String) -> Result<(), String> {
    views_write_in(&app_data_dir(&app)?, &contents).map_err(|e| e.to_string())
}

#[tauri::command]
fn graph_views_quarantine(app: AppHandle) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    views_quarantine_in(&app_data_dir(&app)?, stamp).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// The pages the newer-release notice links (D230), and the only URLs the host
/// opens. A fixed prefix and a plain character set, so the string handed to
/// the OS opener can only ever be one of those pages.
const RELEASE_PAGES: &str = "https://github.com/dimitritholen/tasqx/releases/";

fn release_page(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(RELEASE_PAGES)?;
    let plain = !rest.is_empty()
        && !rest.contains("..")
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b));
    plain.then_some(url)
}

/// Open a tasqx release page in the default browser. The app never downloads
/// or installs anything itself (D10); this is the whole of "update".
#[tauri::command]
fn open_release_page(url: String) -> Result<(), String> {
    let url = release_page(&url).ok_or("not a tasqx release page")?;
    open_in_browser(url)
}

/// The longest link `open_url` hands on; a note's link is a page, not a payload.
const MAX_URL_LEN: usize = 2048;

/// A link out of a note body, as the one string the OS opener gets (D241):
/// http or https with a host and no userinfo, no whitespace or control
/// character anywhere (checked before parsing, which would quietly strip
/// some), no backslash once normalised, at most `MAX_URL_LEN` bytes. Answers
/// the parser's serialization, so what is opened is exactly what was validated.
fn link_to_open(raw: &str) -> Result<String, String> {
    if raw.len() > MAX_URL_LEN {
        return Err(format!("link longer than {MAX_URL_LEN} bytes"));
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("link holds whitespace or a control character".into());
    }
    let url = tauri::Url::parse(raw).map_err(|e| format!("not a link: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https links are opened".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("link has no host".into());
    }
    // `https://google.com@evil.com/` reads as google.com and goes to evil.com.
    if !url.username().is_empty() || url.password().is_some() {
        return Err("link carries a user name or password".into());
    }
    if url.as_str().contains('\\') {
        return Err("link holds a backslash".into());
    }
    Ok(url.into())
}

/// Open a link from a note in the default browser.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    open_in_browser(&link_to_open(&url)?)
}

/// The program and arguments that open `url` on `os` (`std::env::consts::OS`).
/// Never `explorer` on Windows: it splits its argument on commas and honours
/// `/root,<path>` and `/select,`, so a URL could name a local binary.
/// `FileProtocolHandler` hands its whole argument to the URL handler.
fn opener_for<'a>(os: &str, url: &'a str) -> (&'static str, Vec<&'a str>) {
    match os {
        "windows" => ("rundll32", vec!["url.dll,FileProtocolHandler", url]),
        "macos" => ("open", vec![url]),
        _ => ("xdg-open", vec![url]),
    }
}

/// Hand one validated URL to the OS opener as its own argument, no shell.
fn open_in_browser(url: &str) -> Result<(), String> {
    let (program, args) = opener_for(std::env::consts::OS, url);
    let mut child = std::process::Command::new(program)
        .args(args)
        .spawn()
        .map_err(|e| e.to_string())?;
    // Reaped off the command thread; the opener's exit status says nothing
    // useful.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Whether the webview may navigate to `url`: only the app's own pages, the
/// bundled origin (`tauri://localhost`, or `http(s)://tauri.localhost` on
/// Windows) and, in a dev run, the dev server's origin. A link clicked past
/// `open_url` (a middle click, the context menu) goes nowhere.
fn app_navigation(url: &tauri::Url, dev: Option<&tauri::Url>) -> bool {
    let bundled = match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        _ => false,
    };
    bundled || dev.is_some_and(|dev| dev.origin() == url.origin())
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(Arc::new(Daemon::default()));
            // The window is built here and not from the config alone
            // (`create: false`), so its webview carries the navigation guard.
            let dev = tauri::is_dev()
                .then(|| app.config().build.dev_url.clone())
                .flatten();
            let config = app
                .config()
                .app
                .windows
                .first()
                .ok_or("tauri.conf.json declares no window")?
                .clone();
            tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                .on_navigation(move |url| app_navigation(url, dev.as_ref()))
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            daemon_default_socket,
            daemon_connect,
            daemon_send,
            daemon_reserve,
            daemon_disconnect,
            graph_views_read,
            graph_views_write,
            graph_views_quarantine,
            open_release_page,
            open_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running tasqx desktop");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real `tasqx daemon` (the root workspace's debug build) on a scratch
    /// store and its own socket, so nothing here reaches a real store or the
    /// default socket. Killed and cleaned up on drop.
    struct ScratchDaemon {
        child: std::process::Child,
        dir: std::path::PathBuf,
        socket: String,
    }

    impl ScratchDaemon {
        fn start(tag: &str) -> Self {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
            let bin = root
                .join("target/debug")
                .join(format!("tasqx{}", std::env::consts::EXE_SUFFIX));
            assert!(
                bin.exists(),
                "no tasqx binary at {} — run `cargo build -p tasqx-cli` at the repo root",
                bin.display()
            );
            // Short: a macOS temp dir plus this name plus /d.sock has to stay
            // under the 104-byte Unix socket path limit.
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos();
            let name = format!("tqd-{tag}-{}-{stamp}", std::process::id());
            let dir = std::env::temp_dir().join(&name);
            std::fs::create_dir_all(&dir).unwrap();
            let db = dir.join("tasks.db");
            // Windows takes a bare pipe name; Unix a socket path.
            let socket = if cfg!(windows) {
                name
            } else {
                dir.join("d.sock").to_string_lossy().into_owned()
            };
            let child = std::process::Command::new(&bin)
                .args(["--no-daemon", "--socket", &socket, "daemon", "--db"])
                .arg(&db)
                .env("TASQX_DB", &db)
                .env("TASQX_SOCK", &socket)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn the scratch daemon");
            let daemon = ScratchDaemon { child, dir, socket };
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while open_stream(&daemon.socket).is_err() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the scratch daemon never listened on {}",
                    daemon.socket
                );
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            daemon
        }
    }

    impl Drop for ScratchDaemon {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// What a connection hands the webview, caught on channels.
    #[derive(Clone)]
    struct Caught {
        lines: mpsc::Sender<String>,
        closed: mpsc::Sender<String>,
    }

    impl Sink for Caught {
        fn line(&self, line: String) {
            let _ = self.lines.send(line);
        }
        fn closed(&self, reason: String) {
            let _ = self.closed.send(reason);
        }
    }

    fn caught() -> (Caught, mpsc::Receiver<String>, mpsc::Receiver<String>) {
        let (lines, lines_rx) = mpsc::channel();
        let (closed, closed_rx) = mpsc::channel();
        (Caught { lines, closed }, lines_rx, closed_rx)
    }

    /// The wait for something that has to happen: generous, so a loaded CI
    /// runner does not flake, and a deadlock still fails rather than hangs.
    const REPLY: std::time::Duration = std::time::Duration::from_secs(10);
    /// The window in which something that must not happen is looked for.
    const QUIET: std::time::Duration = std::time::Duration::from_millis(300);

    fn capabilities(id: &str) -> String {
        format!(r#"{{"tasqx":"1","id":"{id}","method":"core.capabilities","params":{{}}}}"#)
    }

    /// Return once the live connection's reader is parked in a read the
    /// kernel holds pending (`ERROR_IO_PENDING`), which is the state the old
    /// synchronous handle deadlocked in. A Unix socket's read and write never
    /// wait on each other, and it offers no such signal, so there a short
    /// pause stands in.
    fn wait_until_the_reader_is_parked(daemon: &Daemon) {
        #[cfg(windows)]
        {
            let deadline = std::time::Instant::now() + REPLY;
            loop {
                let parked = daemon
                    .live
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map_or(0, |conn| conn.stream.parked_reads());
                if parked > 0 {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the reader never parked in a pending read"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        #[cfg(unix)]
        {
            let _ = daemon;
            std::thread::sleep(QUIET);
        }
    }

    /// An open the test holds: it reports when it has started, then waits for
    /// the test's go before it opens `socket`.
    fn held_open(
        socket: String,
    ) -> (
        impl FnOnce() -> std::io::Result<Stream> + Send + 'static,
        mpsc::Receiver<()>,
        mpsc::Sender<()>,
    ) {
        let (started_tx, started) = mpsc::channel();
        let (go, go_rx) = mpsc::channel::<()>();
        let open = move || {
            let _ = started_tx.send(());
            let _ = go_rx.recv();
            open_stream(&socket)
        };
        (open, started, go)
    }

    /// Task 38: the reader thread parks in a read before anything is sent (the
    /// daemon sends no greeting), then frames are sent, and every one is
    /// answered. On the old shared synchronous pipe handle the first write
    /// never returned. The connect also comes straight after the startup
    /// probe took the pipe instance, which on Windows is the busy pipe
    /// `open_stream` has to wait out.
    #[test]
    fn frames_are_answered_while_the_reader_is_parked_in_a_read() {
        let scratch = ScratchDaemon::start("parked");
        let daemon = Arc::new(Daemon::default());
        let (sink, lines, closed) = caught();
        connect(&daemon, sink, reserve(&daemon), &scratch.socket).expect("connect");
        wait_until_the_reader_is_parked(&daemon);

        for id in ["t38-a", "t38-b", "t38-c"] {
            send(&daemon, capabilities(id)).expect("send");
        }
        for id in ["t38-a", "t38-b", "t38-c"] {
            let line = lines
                .recv_timeout(REPLY)
                .unwrap_or_else(|_| panic!("no reply to {id} within {REPLY:?}"));
            assert!(line.contains(&format!(r#""id":"{id}""#)), "{id}: {line}");
        }

        close_connection(&daemon);
        assert_eq!(
            send(&daemon, capabilities("late")),
            Err(TRANSPORT_UNAVAILABLE.into())
        );
        assert!(
            closed.recv_timeout(QUIET).is_err(),
            "a disconnect on our terms raises no close event"
        );
    }

    /// The daemon going away ends the connection with exactly one close event,
    /// and `daemon_send` answers transport_unavailable after it.
    #[test]
    fn the_daemon_going_away_closes_the_connection_once() {
        let mut scratch = ScratchDaemon::start("gone");
        let daemon = Arc::new(Daemon::default());
        let (sink, _lines, closed) = caught();
        connect(&daemon, sink, reserve(&daemon), &scratch.socket).expect("connect");
        wait_until_the_reader_is_parked(&daemon);

        scratch.child.kill().expect("kill the scratch daemon");
        scratch.child.wait().expect("reap the scratch daemon");
        closed
            .recv_timeout(REPLY)
            .expect("a close event once the daemon is gone");
        assert!(
            closed.recv_timeout(QUIET).is_err(),
            "exactly one close event"
        );
        assert_eq!(
            send(&daemon, capabilities("late")),
            Err(TRANSPORT_UNAVAILABLE.into())
        );
    }

    /// A second connect replaces the first: the old threads stay silent and
    /// the new connection answers.
    #[test]
    fn a_reconnect_replaces_the_connection_quietly() {
        let scratch = ScratchDaemon::start("again");
        let daemon = Arc::new(Daemon::default());
        let (first, _, first_closed) = caught();
        connect(&daemon, first, reserve(&daemon), &scratch.socket).expect("first connect");
        wait_until_the_reader_is_parked(&daemon);
        let (second, lines, second_closed) = caught();
        connect(&daemon, second, reserve(&daemon), &scratch.socket).expect("second connect");

        send(&daemon, capabilities("t38-again")).expect("send");
        let line = lines
            .recv_timeout(REPLY)
            .expect("a reply on the new connection");
        assert!(line.contains(r#""id":"t38-again""#), "{line}");
        assert!(
            first_closed.recv_timeout(QUIET).is_err(),
            "the replaced one is silent"
        );
        assert!(second_closed.try_recv().is_err());
    }

    /// A disconnect while a connect is still opening (a busy pipe can hold it
    /// for seconds) wins: the open's stream is never installed.
    #[test]
    fn a_disconnect_during_a_slow_open_leaves_nothing_connected() {
        let scratch = ScratchDaemon::start("stop");
        let daemon = Arc::new(Daemon::default());
        let (open, started, go) = held_open(scratch.socket.clone());
        let (sink, lines, closed) = caught();
        let generation = reserve(&daemon);
        let connecting = std::thread::spawn({
            let daemon = Arc::clone(&daemon);
            move || connect_with(&daemon, sink, generation, open)
        });
        started.recv_timeout(REPLY).expect("the open started");

        close_connection(&daemon);
        go.send(()).unwrap();
        let connected = connecting.join().expect("connect thread");

        assert!(connected.is_err(), "a stopped connect reports so");
        assert_eq!(
            send(&daemon, capabilities("after-stop")),
            Err(TRANSPORT_UNAVAILABLE.into())
        );
        assert!(lines.recv_timeout(QUIET).is_err());
        assert!(closed.try_recv().is_err());
    }

    /// Of two connects, the one asked for last wins, even when the first one's
    /// open finishes after it.
    #[test]
    fn a_slow_open_never_replaces_a_later_connect() {
        let scratch = ScratchDaemon::start("late");
        let daemon = Arc::new(Daemon::default());
        let (open, started, go) = held_open(scratch.socket.clone());
        let (slow, slow_lines, slow_closed) = caught();
        let generation = reserve(&daemon);
        let connecting = std::thread::spawn({
            let daemon = Arc::clone(&daemon);
            move || connect_with(&daemon, slow, generation, open)
        });
        started.recv_timeout(REPLY).expect("the slow open started");

        let (later, lines, later_closed) = caught();
        connect(&daemon, later, reserve(&daemon), &scratch.socket).expect("the later connect");
        go.send(()).unwrap();
        let slow_connected = connecting.join().expect("connect thread");
        assert!(slow_connected.is_err(), "the superseded connect reports so");

        send(&daemon, capabilities("t38-later")).expect("send");
        let line = lines
            .recv_timeout(REPLY)
            .expect("the later connection answers");
        assert!(line.contains(r#""id":"t38-later""#), "{line}");
        assert!(slow_lines.recv_timeout(QUIET).is_err());
        assert!(slow_closed.try_recv().is_err());
        assert!(later_closed.try_recv().is_err());
    }

    /// Codex round 2: `daemon_connect` is async, so an older connect can be
    /// scheduled after a later disconnect or reservation. It holds an old
    /// generation then, and gives up before it ever opens.
    #[test]
    fn a_connect_scheduled_after_a_later_request_never_opens() {
        let scratch = ScratchDaemon::start("queued");
        let daemon = Arc::new(Daemon::default());
        let never = || -> std::io::Result<Stream> { panic!("a superseded connect opened") };

        let stopped = reserve(&daemon);
        close_connection(&daemon);
        let (sink, _, _) = caught();
        let connected = connect_with(&daemon, sink, stopped, never);
        assert_eq!(
            connected,
            Err(CONNECT_SUPERSEDED.into()),
            "after a disconnect"
        );

        let older = reserve(&daemon);
        let later = reserve(&daemon);
        let (sink, _, _) = caught();
        let connected = connect_with(&daemon, sink, older, never);
        assert_eq!(
            connected,
            Err(CONNECT_SUPERSEDED.into()),
            "after a later reservation"
        );

        let (sink, lines, _) = caught();
        connect(&daemon, sink, later, &scratch.socket).expect("the later connect");
        send(&daemon, capabilities("t38-queued")).expect("send");
        let line = lines
            .recv_timeout(REPLY)
            .expect("the later connect answers");
        assert!(line.contains(r#""id":"t38-queued""#), "{line}");
    }

    /// Task 100: with no daemon on the address the open fails at once with the
    /// OS's "file not found", which the app only ever showed as an attempt
    /// count. The host names the case and the address, so the app can say
    /// what is wrong and what to run.
    #[test]
    fn no_daemon_on_the_address_is_named_with_the_address() {
        let name = format!("tqd-none-{}", std::process::id());
        let socket = if cfg!(windows) {
            name
        } else {
            std::env::temp_dir()
                .join(format!("{name}.sock"))
                .to_string_lossy()
                .into_owned()
        };
        let (sink, _lines, _closed) = caught();
        let daemon = Arc::new(Daemon::default());
        let generation = reserve(&daemon);
        let err = connect(&daemon, sink, generation, &socket).unwrap_err();
        assert_eq!(err, format!("daemon_not_running: {socket}"));
        assert!(daemon.live.lock().unwrap().is_none());
    }

    #[test]
    fn env_socket_wins_only_when_non_empty() {
        assert_eq!(
            socket_from_env(Some("/tmp/custom.sock")),
            "/tmp/custom.sock"
        );
        let default = platform_default_socket();
        assert_eq!(socket_from_env(Some("")), default);
        assert_eq!(socket_from_env(None), default);
        assert!(!default.is_empty());
    }

    #[test]
    fn views_file_is_replaced_whole_and_moved_aside_on_demand() {
        let dir = std::env::temp_dir().join(format!("tasqx-views-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(views_read_in(&dir).unwrap(), None);
        views_write_in(&dir, "{\"schema\":1,\"views\":[]}").unwrap();
        views_write_in(&dir, "second").unwrap();
        assert_eq!(views_read_in(&dir).unwrap().as_deref(), Some("second"));
        assert!(!dir.join(format!("{VIEWS_FILE}.tmp")).exists());

        let name = views_quarantine_in(&dir, 42).unwrap();
        assert_eq!(name, "graph-views.json.corrupt-42.bak");
        assert_eq!(std::fs::read_to_string(dir.join(&name)).unwrap(), "second");
        assert_eq!(views_read_in(&dir).unwrap(), None);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_plain_tasqx_release_page_is_opened() {
        let page = "https://github.com/dimitritholen/tasqx/releases/tag/v0.16.0";
        assert_eq!(release_page(page), Some(page));
        for refused in [
            "https://github.com/dimitritholen/tasqx/releases/",
            "https://github.com/dimitritholen/tasqx/releases/../../evil",
            "https://github.com/dimitritholen/tasqx/releases/tag/v1 & calc",
            "https://github.com/dimitritholen/tasqx/releases/tag/v1?x=\"y\"",
            "https://example.com/dimitritholen/tasqx/releases/tag/v1",
            "file:///etc/passwd",
        ] {
            assert_eq!(release_page(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_plain_http_or_https_link_is_opened() {
        for (given, opened) in [
            ("https://example.com", "https://example.com/"),
            (
                "http://example.com/a/b?q=1#frag",
                "http://example.com/a/b?q=1#frag",
            ),
            ("HTTPS://Example.COM/path", "https://example.com/path"),
            ("https://127.0.0.1:8080/x", "https://127.0.0.1:8080/x"),
            ("https://[::1]/", "https://[::1]/"),
            (
                "https://example.com/caf%C3%A9",
                "https://example.com/caf%C3%A9",
            ),
        ] {
            assert_eq!(link_to_open(given).as_deref(), Ok(opened), "{given}");
        }
    }

    #[test]
    fn anything_but_a_plain_web_link_is_refused() {
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        for refused in [
            "",
            "example.com",
            "/etc/passwd",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<b>x</b>",
            "mailto:me@example.com",
            "ftp://example.com/",
            "httpx://example.com/",
            "https:",
            "https://",
            "https://exa mple.com/",
            " https://example.com/",
            "https://example.com/ ",
            "https://example.com/\tx",
            "https://example.com/\nx",
            "https://example.com/\u{7f}",
            "https://example.com/\u{85}",
            "https://example.com/\u{a0}",
            "https://example.com/\u{2028}",
            "https://example.com/\0",
            "https://google.com@evil.com/",
            "https://user:pass@example.com/",
            "https://:pass@example.com/",
            "https://example.com/?a=\\b",
            long.as_str(),
        ] {
            assert!(link_to_open(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn the_explorer_comma_payload_never_reaches_explorer() {
        // Explorer splits its argument on commas and honours `/root,<path>`;
        // the URL itself is legal, so the opener is what has to be safe.
        let payload = "https://x/?a,/root,C:\\Windows\\System32\\calc.exe";
        assert!(
            link_to_open(payload).is_err(),
            "a backslash survives in the query"
        );
        let commas = link_to_open("https://x/?a,/root,C:/Windows/calc.exe").unwrap();
        let (program, args) = opener_for("windows", &commas);
        assert_eq!(program, "rundll32");
        assert_eq!(args, ["url.dll,FileProtocolHandler", commas.as_str()]);
        assert_ne!(program, "explorer");
    }

    #[test]
    fn each_platform_hands_the_url_on_as_one_argument() {
        let url = "https://example.com/";
        assert_eq!(opener_for("macos", url), ("open", vec![url]));
        assert_eq!(opener_for("linux", url), ("xdg-open", vec![url]));
        assert_eq!(opener_for("freebsd", url), ("xdg-open", vec![url]));
    }

    #[test]
    fn the_webview_stays_on_the_app_origin() {
        let dev = tauri::Url::parse("http://localhost:1420/").unwrap();
        let ok = |raw: &str, dev: Option<&tauri::Url>| {
            app_navigation(&tauri::Url::parse(raw).unwrap(), dev)
        };
        assert!(ok("tauri://localhost/#/notes", None));
        assert!(ok("http://tauri.localhost/index.html", None));
        assert!(ok("https://tauri.localhost/", None));
        assert!(ok("http://localhost:1420/#/notes", Some(&dev)));
        for refused in [
            "https://example.com/",
            "http://localhost:1420/",
            "http://tauri.localhost.evil.com/",
            "tauri://evil/",
            "file:///etc/passwd",
        ] {
            assert!(!ok(refused, None), "{refused}");
        }
        assert!(!ok("http://localhost:1421/", Some(&dev)));
    }
}
