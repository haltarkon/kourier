//! `kourier-engine`: the app's core and view model behind a JSON-RPC wire, for the VS Code
//! extension (architecture §8.10: a second front-end, whose "toolkit" is the wire).
//!
//! One engine serves every VS Code window of the user: it listens on a private Unix socket
//! (`$XDG_RUNTIME_DIR/kourier-vscode/engine.sock`, [`socket`]), speaks JSON-RPC 2.0 with LSP's
//! `Content-Length` framing ([`kourier_wire::codec`]) and stops a grace time after the last
//! window left (decision D4). It runs as its own profile (`--profile vscode`): its own linked
//! device, data directories and bus name, beside the Kourier app. `--fixture` runs it on the
//! test network, for tests and the extension's hidden runs.
//!
//! Threads: the hub (the caller's thread: the view-model sources are not `Send`), the core's
//! event pump, the acceptor, and a reader and a writer per client.

mod convert;
mod html;
mod hub;
mod socket;

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kourier_app::desktop::{DesktopMode, DesktopOptions, SystemBus};
use kourier_app::{App, AppError, Arrivals, FixtureOptions, Launch, Profile, StartOptions};
use kourier_wire::codec::{self, Decoder};
use tokio::sync::broadcast::error::RecvError;

pub use hub::SLOT_STRIDE;
pub use socket::{BindError, default_path};

/// The engine's profile unless `--profile` names another.
pub const DEFAULT_PROFILE: &str = "vscode";
/// How long the engine waits for a window after the last one left (D4: "about a minute").
pub const DEFAULT_GRACE: Duration = Duration::from_secs(60);

/// The usage text.
pub const USAGE: &str = "\
usage: kourier-engine [options]
  --profile <name>        the profile (default: vscode)
  --socket <path>         the socket (default: $XDG_RUNTIME_DIR/kourier-vscode/engine.sock)
  --grace <seconds>       stop this long after the last client left (default: 60)
  --fixture               run on the test network (no account, no network contact)
  --arrivals <n>:<ms>     with --fixture: n messages arrive, one every ms milliseconds
  --fixture-link          with --fixture: start without an account; a link adds the fake one
  --hold-link             with --fixture-link: the first QR code stays and nobody scans it
  --version               print the version
";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// `--profile`.
    pub profile: String,
    /// `--socket`; `None`: [`default_path`].
    pub socket: Option<PathBuf>,
    /// `--grace`.
    pub grace: Duration,
    /// `--fixture`.
    pub fixture: bool,
    /// `--arrivals <count>:<every-ms>`.
    pub arrivals: Option<(u32, Duration)>,
    /// `--fixture-link`: no account at the start; `login.start` links the fake one through its
    /// rotating QR codes (the last one is scanned).
    pub fixture_link: bool,
    /// `--hold-link`: the link's first QR code stays for ten minutes and is never scanned (the
    /// page's picture).
    pub hold_link: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            profile: DEFAULT_PROFILE.to_owned(),
            socket: None,
            grace: DEFAULT_GRACE,
            fixture: false,
            arrivals: None,
            fixture_link: false,
            hold_link: false,
        }
    }
}

/// What a command line is.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Run the engine.
    Run(Options),
    /// `--help`.
    Help,
    /// `--version`.
    Version,
}

/// Parses the arguments (without the program's name).
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Command, String> {
    let mut o = Options::default();
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--version" => return Ok(Command::Version),
            "--profile" => {
                let name = value("--profile")?;
                Profile::named(&name).map_err(|e| e.to_string())?;
                o.profile = name;
            }
            "--socket" => o.socket = Some(PathBuf::from(value("--socket")?)),
            "--grace" => {
                let v = value("--grace")?;
                let s: u64 = v.parse().map_err(|_| format!("--grace {v}: not seconds"))?;
                o.grace = Duration::from_secs(s);
            }
            "--fixture" => o.fixture = true,
            "--fixture-link" => o.fixture_link = true,
            "--hold-link" => o.hold_link = true,
            "--arrivals" => {
                let v = value("--arrivals")?;
                let bad = || format!("--arrivals {v}: wanted <count>:<milliseconds>");
                let (n, ms) = v.split_once(':').ok_or_else(bad)?;
                let n: u32 = n.parse().map_err(|_| bad())?;
                let ms: u64 = ms.parse().map_err(|_| bad())?;
                if n == 0 || ms == 0 {
                    return Err(bad());
                }
                o.arrivals = Some((n, Duration::from_millis(ms)));
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if o.arrivals.is_some() && !o.fixture {
        return Err("--arrivals needs --fixture".into());
    }
    if o.fixture_link && !o.fixture {
        return Err("--fixture-link needs --fixture".into());
    }
    if o.hold_link && !o.fixture_link {
        return Err("--hold-link needs --fixture-link".into());
    }
    Ok(Command::Run(o))
}

/// Switches off the history transfer at link time for this process (decision of X2: "Not in
/// X2"): a new Signal link does not offer it, so the phone asks nothing and the chats fill with
/// new messages. Call it first in `main`, before any thread exists: it writes the environment,
/// which the app reads when it registers its networks ([`kourier_app::HISTORY_TRANSFER_ENV`],
/// logged as a WARN at each start).
pub fn switch_off_history_transfer() {
    // SAFETY: called by `main` before any thread is started (no other thread reads or writes
    // the environment at the same time).
    unsafe { std::env::set_var(kourier_app::HISTORY_TRANSFER_ENV, "0") };
}

/// Why the engine could not run.
#[derive(Debug)]
pub enum RunError {
    /// Another engine serves this socket.
    AlreadyRunning,
    /// The socket.
    Socket(BindError),
    /// The app.
    App(AppError),
    /// Bad options.
    Options(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning => f.write_str("already running"),
            Self::Socket(e) => write!(f, "socket: {e}"),
            Self::App(e) => write!(f, "{e}"),
            Self::Options(e) => f.write_str(e),
        }
    }
}

fn start_options(o: &Options) -> Result<StartOptions, RunError> {
    let profile = Profile::named(&o.profile).map_err(|e| RunError::Options(e.to_string()))?;
    let (launch, desktop) = if o.fixture {
        let launch = Launch::Fixture(FixtureOptions {
            // The showcase chats: the arrivals come in one of them.
            showcase: o.arrivals.is_some(),
            arrivals: o.arrivals.map(|(count, every)| Arrivals {
                count,
                every,
                lifetime: None,
            }),
            link: o.fixture_link,
            hold_link: o.hold_link,
            ..FixtureOptions::default()
        });
        // No D-Bus in a fixture run: nothing on the session bus, no notifications.
        (launch, DesktopOptions::default())
    } else {
        // Its own bus name from the profile; no presenter, so no tray and no window to show.
        let mode = DesktopMode::from_env(|k| std::env::var(k).ok());
        let desktop = DesktopOptions {
            mode,
            system_bus: SystemBus::from_env(mode, |k| std::env::var(k).ok()),
            ..DesktopOptions::default()
        };
        (Launch::Normal, desktop)
    };
    Ok(StartOptions {
        profile,
        launch,
        desktop,
    })
}

/// The write end of the signal pipe (`-1` until [`stop_on_signals`] made it).
static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(_: libc::c_int) {
    let fd = SIGNAL_FD.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: write(2) is async-signal-safe; the byte is a static.
        unsafe {
            libc::write(fd, b"x".as_ptr().cast(), 1);
        }
    }
}

/// SIGTERM and SIGINT stop the engine in order (the core closes its database): the handler
/// writes a byte into a pipe, a thread turns it into [`hub::HubMsg::Stop`].
fn stop_on_signals(hub: Sender<hub::HubMsg>) {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` has room for the two descriptors.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        tracing::warn!("no signal pipe: SIGTERM ends the engine at once");
        return;
    }
    SIGNAL_FD.store(fds[1], Ordering::Relaxed);
    let read_fd = fds[0];
    let spawned = std::thread::Builder::new()
        .name("engine-signals".into())
        .spawn(move || {
            let mut b = [0u8; 1];
            // SAFETY: the descriptor is ours and open for the thread's life.
            let n = unsafe { libc::read(read_fd, b.as_mut_ptr().cast(), 1) };
            if n == 1 {
                let _ = hub.send(hub::HubMsg::Stop);
            }
        });
    if spawned.is_err() {
        return;
    }
    for sig in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: an all-zero sigaction is valid; the handler only writes to a pipe.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_signal as *const () as usize;
            sa.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

/// One client: a reader thread (frames → hub) and a writer thread (hub → frames).
fn serve(conn: u32, stream: UnixStream, hub: Sender<hub::HubMsg>) -> Option<JoinHandle<()>> {
    let mut reader = stream.try_clone().ok()?;
    let mut writer = stream;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    if hub.send(hub::HubMsg::Joined { conn, tx }).is_err() {
        return None;
    }
    let hub_r = hub.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("engine-read-{conn}"))
        .spawn(move || {
            let mut dec = Decoder::new();
            let mut buf = vec![0u8; 64 * 1024];
            'read: loop {
                let n = match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                dec.push(&buf[..n]);
                loop {
                    match dec.next_body() {
                        Ok(Some(body)) => {
                            if hub_r.send(hub::HubMsg::Body { conn, body }).is_err() {
                                break 'read;
                            }
                        }
                        Ok(None) => break,
                        Err(e) => {
                            tracing::warn!(conn, error = %e, "bad frame: the client is closed");
                            break 'read;
                        }
                    }
                }
            }
            let _ = reader.shutdown(std::net::Shutdown::Both);
            let _ = hub_r.send(hub::HubMsg::Gone { conn });
        });
    if spawned.is_err() {
        let _ = hub.send(hub::HubMsg::Gone { conn });
        return None;
    }
    std::thread::Builder::new()
        .name(format!("engine-write-{conn}"))
        .spawn(move || {
            for body in rx {
                if writer.write_all(&codec::encode(&body)).is_err() {
                    break;
                }
            }
            // The hub let the client go (or the engine stops): the reader sees the end too.
            let _ = writer.flush();
            let _ = writer.shutdown(std::net::Shutdown::Both);
        })
        .ok()
}

/// Runs the engine until it stops; returns why (`stop`, `idle`, `signal`, `core`).
pub fn run(o: &Options) -> Result<&'static str, RunError> {
    let path = match &o.socket {
        Some(p) => p.clone(),
        None => default_path().map_err(RunError::Socket)?,
    };
    // The socket first: a second engine stops here, before it opens a profile.
    let bound = socket::bind(&path).map_err(|e| match e {
        BindError::Running => RunError::AlreadyRunning,
        e => RunError::Socket(e),
    })?;
    let app = App::start(start_options(o)?).map_err(|e| match e {
        AppError::AlreadyRunning | AppError::ProfileInUse => RunError::AlreadyRunning,
        e => RunError::App(e),
    })?;
    let handle = app.handle();
    let (tx, rx) = mpsc::channel::<hub::HubMsg>();
    stop_on_signals(tx.clone());
    // Subscribed before the first source asks anything: no answer is missed.
    let mut events = handle.subscribe();
    let pump_tx = tx.clone();
    std::thread::Builder::new()
        .name("engine-events".into())
        .spawn(move || {
            loop {
                let msg = match events.blocking_recv() {
                    Ok(e) => hub::HubMsg::Event(Box::new(e)),
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!(
                            missed = n,
                            "event channel lagged: everything is read again"
                        );
                        hub::HubMsg::Lagged
                    }
                    Err(RecvError::Closed) => {
                        let _ = pump_tx.send(hub::HubMsg::CoreClosed);
                        break;
                    }
                };
                if pump_tx.send(msg).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| RunError::Options(format!("event thread: {e}")))?;
    let writers: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::default();
    let listener = bound
        .listener
        .try_clone()
        .map_err(|e| RunError::Socket(BindError::Io("clone the listener", e)))?;
    let accept_tx = tx.clone();
    let accept_writers = Arc::clone(&writers);
    std::thread::Builder::new()
        .name("engine-accept".into())
        .spawn(move || {
            let mut next = 1u32;
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let conn = next;
                next = next.wrapping_add(1).max(1);
                match serve(conn, stream, accept_tx.clone()) {
                    Some(w) => {
                        if let Ok(mut ws) = accept_writers.lock() {
                            ws.retain(|h| !h.is_finished());
                            ws.push(w);
                        }
                    }
                    None => break,
                }
            }
        })
        .map_err(|e| RunError::Options(format!("accept thread: {e}")))?;
    drop(tx);
    let hub = hub::Hub::new(
        handle,
        hub::HubConfig {
            profile: o.profile.clone(),
            grace: o.grace,
        },
    );
    // Clients and tools wait for this line (stdout, nothing else is printed there).
    println!(
        "kourier-engine: ready (protocol {})",
        kourier_wire::PROTOCOL
    );
    let _ = std::io::stdout().flush();
    let reason = hub.run(rx);
    // No new client from here; the clients' last frames (`engine.closing`) are written out.
    bound.remove();
    let until = Instant::now() + Duration::from_secs(2);
    if let Ok(ws) = writers.lock() {
        while ws.iter().any(|h| !h.is_finished()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    app.shutdown();
    Ok(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Command, String> {
        parse_args(a.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn the_command_line_is_read_and_checked() {
        assert_eq!(args(&[]), Ok(Command::Run(Options::default())));
        assert_eq!(args(&["--help"]), Ok(Command::Help));
        let Ok(Command::Run(o)) = args(&[
            "--fixture",
            "--socket",
            "/x/e.sock",
            "--grace",
            "5",
            "--arrivals",
            "3:250",
            "--profile",
            "vs-test",
        ]) else {
            panic!("a full command line");
        };
        assert_eq!(
            o,
            Options {
                profile: "vs-test".into(),
                socket: Some("/x/e.sock".into()),
                grace: Duration::from_secs(5),
                fixture: true,
                arrivals: Some((3, Duration::from_millis(250))),
                fixture_link: false,
                hold_link: false,
            }
        );
        let Ok(Command::Run(o)) = args(&["--fixture", "--fixture-link", "--hold-link"]) else {
            panic!("a held link");
        };
        assert!(o.fixture && o.fixture_link && o.hold_link);
        assert!(
            args(&["--fixture-link"]).is_err(),
            "a fixture link needs the fixture"
        );
        assert!(
            args(&["--fixture", "--hold-link"]).is_err(),
            "a held link needs the fixture link"
        );
        assert!(
            args(&["--arrivals", "3:250"]).is_err(),
            "arrivals need the fixture"
        );
        assert!(args(&["--fixture", "--arrivals", "0:250"]).is_err());
        assert!(args(&["--fixture", "--arrivals", "3"]).is_err());
        assert!(args(&["--grace", "soon"]).is_err());
        assert!(args(&["--profile", "a/b"]).is_err());
        assert!(args(&["--socket"]).is_err());
        assert!(args(&["--frobnicate"]).is_err());
    }

    /// The history offer is off before anything else runs: `main` switches it off first (a
    /// source check: the switch writes the environment of the whole process, so it is not
    /// called from a test).
    #[test]
    fn main_switches_the_history_transfer_off_first() {
        let main = include_str!("main.rs");
        let body = main
            .split_once("fn main() -> ExitCode {")
            .map(|(_, b)| b)
            .expect("main");
        let first = body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("//"))
            .expect("a first statement");
        assert_eq!(first, "kourier_engine::switch_off_history_transfer();");
        assert_eq!(
            kourier_app::HISTORY_TRANSFER_ENV,
            "KOURIER_HISTORY_TRANSFER"
        );
    }
}
