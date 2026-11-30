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
//! X3 (architecture §8.10.1): Markdown in `chat.send` and `message.edit`, `chat.editTarget`,
//! `message.react` / `delete`, `chat.markUnread`, `chat.notice` for a refusal that comes late,
//! and `notify` with the author and a preview shaped by the notification-content preference.
//!
//! X4d (architecture §8.10.1): WhatsApp is offered (on or off), `login.start` answers its
//! warning (`risk`) first, `login.accept` goes on. Accepting while it is off turns it on in the
//! profile's preferences and RESTARTS the engine: every client gets `engine.closing` with the
//! reason `restart`, the app shuts down in order (a fixture's temporary profile is removed),
//! and the process replaces itself ([`kourier_app::restart::Restart::same_command`]: the same
//! arguments, a fixture's plus `--fixture-whatsapp-on`, and the environment rule of a session's
//! restart) on the same socket path, its lock kept across the exec ([`socket`]).
//!
//! Threads: the hub (the caller's thread: the view-model sources are not `Send`), the core's
//! event pump, the acceptor, and a reader and a writer per client.

mod convert;
mod html;
mod hub;
mod media;
mod opens;
mod socket;

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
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
  --arrivals-unread       with --arrivals: they arrive unread, so each one notifies
  --fixture-media         with --fixture: the showcase chats (an album of 6, a sticker, a voice
                          note, a file, expired and not-downloaded attachments) plus a GIF, a GIF
                          sticker and a video clip, for the media methods (media.thumb, chat.media)
  --fixture-link          with --fixture: start without an account; a link adds the fake one
  --hold-link             with --fixture-link: the first QR code stays and nobody scans it
  --fixture-whatsapp-on   with --fixture: the fake that plays WhatsApp is on, with no account; its
                          link (QR code, or the pair code ABCD1234) adds one whose chat has
                          pictures, an album, a voice note and a file. A fixture engine's restart
                          after \"Turn On and Restart\" adds it (a new temporary profile)
  --fixture-busy          with --fixture: the account stands in the middle of a history transfer, so
                          a restart asks first (login.accept answers busy until it is forced)
  --fixture-uploads       with --fixture: the uploads of the lowest plain direct chat (the last one
                          of the list) are held, so a message with files stays uploading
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
    /// `--arrivals-unread`: the arrivals are not read where they arrive (each is notified).
    pub arrivals_unread: bool,
    /// `--fixture-media`: the showcase chats with the media kinds of
    /// [`FixtureOptions::media_kinds`].
    pub fixture_media: bool,
    /// `--fixture-link`: no account at the start; `login.start` links the fake one through its
    /// rotating QR codes (the last one is scanned).
    pub fixture_link: bool,
    /// `--hold-link`: the link's first QR code stays for ten minutes and is never scanned (the
    /// page's picture).
    pub hold_link: bool,
    /// `--fixture-whatsapp-on`: the fixture with the fake that plays WhatsApp turned on and no
    /// account of it ([`FixtureOptions::whatsapp_on`]); what a fixture engine's restart adds
    /// ([`restart_args`]).
    pub fixture_whatsapp_on: bool,
    /// `--fixture-busy`: the fixture account stands in the middle of a history transfer, the
    /// work a restart would cut off (the view model's `quit_question`): `login.accept` that
    /// would restart asks first.
    pub fixture_busy: bool,
    /// `--fixture-uploads`: the files sent into one direct chat stay in their upload (the
    /// work a restart would cut off, C5).
    pub fixture_uploads: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            profile: DEFAULT_PROFILE.to_owned(),
            socket: None,
            grace: DEFAULT_GRACE,
            fixture: false,
            arrivals: None,
            arrivals_unread: false,
            fixture_media: false,
            fixture_link: false,
            hold_link: false,
            fixture_whatsapp_on: false,
            fixture_busy: false,
            fixture_uploads: false,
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
            "--fixture-media" => o.fixture_media = true,
            "--fixture-link" => o.fixture_link = true,
            "--hold-link" => o.hold_link = true,
            FIXTURE_WHATSAPP_ON => o.fixture_whatsapp_on = true,
            "--fixture-busy" => o.fixture_busy = true,
            "--fixture-uploads" => o.fixture_uploads = true,
            "--arrivals-unread" => o.arrivals_unread = true,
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
    if o.arrivals_unread && o.arrivals.is_none() {
        return Err("--arrivals-unread needs --arrivals".into());
    }
    if o.fixture_media && !o.fixture {
        return Err("--fixture-media needs --fixture".into());
    }
    if o.fixture_link && !o.fixture {
        return Err("--fixture-link needs --fixture".into());
    }
    if o.hold_link && !o.fixture_link {
        return Err("--hold-link needs --fixture-link".into());
    }
    if o.fixture_busy && !o.fixture {
        return Err("--fixture-busy needs --fixture".into());
    }
    if o.fixture_busy && o.arrivals.is_some() {
        // The arrivals' script takes the place of the busy one: the busy state would silently
        // never show.
        return Err("--fixture-busy cannot be combined with --arrivals".into());
    }
    if o.fixture_uploads && !o.fixture {
        return Err("--fixture-uploads needs --fixture".into());
    }
    if o.fixture_whatsapp_on && !o.fixture {
        return Err(format!("{FIXTURE_WHATSAPP_ON} needs --fixture"));
    }
    Ok(Command::Run(o))
}

/// The fixture-only flag a fixture engine's restart adds ([`Options::fixture_whatsapp_on`]).
pub const FIXTURE_WHATSAPP_ON: &str = "--fixture-whatsapp-on";

/// The arguments of the engine that replaces this one after "Turn On and Restart": `args` (this
/// process's, without the program's name) as they are, the same profile, socket and options. A
/// fixture's temporary profile, which held the preference, is gone after the exec, so a
/// fixture's restart adds [`FIXTURE_WHATSAPP_ON`] (once); a real profile reads the preference
/// from its `kourier.toml`.
pub fn restart_args(mut args: Vec<OsString>, fixture: bool) -> Vec<OsString> {
    if fixture && !args.iter().any(|a| a == FIXTURE_WHATSAPP_ON) {
        args.push(FIXTURE_WHATSAPP_ON.into());
    }
    args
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
    /// The engine stopped to restart and could not replace itself.
    Restart(std::io::Error),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning => f.write_str("already running"),
            Self::Socket(e) => write!(f, "socket: {e}"),
            Self::App(e) => write!(f, "{e}"),
            Self::Options(e) => f.write_str(e),
            Self::Restart(e) => write!(f, "cannot start again: {e}"),
        }
    }
}

fn start_options(o: &Options) -> Result<StartOptions, RunError> {
    let profile = Profile::named(&o.profile).map_err(|e| RunError::Options(e.to_string()))?;
    let (launch, desktop) = if o.fixture {
        let launch = Launch::Fixture(FixtureOptions {
            // The showcase chats: the arrivals come in one of them.
            showcase: o.arrivals.is_some() || o.fixture_media,
            media_kinds: o.fixture_media,
            arrivals: o.arrivals.map(|(count, every)| Arrivals {
                count,
                every,
                lifetime: None,
            }),
            arrivals_unread: o.arrivals_unread,
            link: o.fixture_link,
            hold_link: o.hold_link,
            whatsapp_on: o.fixture_whatsapp_on,
            transfer: o.fixture_busy.then_some(kourier_app::FixtureTransfer::Left(
                kourier_app::HistoryTransfer::Downloading {
                    done: 12_300_000,
                    total: Some(45_600_000),
                },
            )),
            sends: o
                .fixture_uploads
                .then_some(kourier_app::FixtureSends::Uploading(
                    kourier_app::FixtureUpload::Idle,
                )),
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

/// Set by the handler for every SIGTERM/SIGINT: a restart that is draining or shutting down
/// checks it right before the exec, because the hub's channel is gone by then.
static SIGNALLED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::SeqCst);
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
    let closer = stream.try_clone().ok();
    let mut writer = stream;
    let (tx, rx) = hub::ClientTx::pair(hub::MAX_QUEUED_BYTES);
    let tx = match closer {
        Some(s) => tx.closing(s),
        None => tx,
    };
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
            while let Some(body) = rx.next() {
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

/// Runs the engine until it stops; returns why (`stop`, `idle`, `signal`, `core`). A stop for a
/// restart (`restart`) does not return: the process replaces itself ([`restart`]), and only a
/// failure of that comes back ([`RunError::Restart`]).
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
    if bound.adopted {
        tracing::info!("the restart's lock is taken over");
    }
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
    let mut hub = hub::Hub::new(
        handle,
        hub::HubConfig {
            profile: o.profile.clone(),
            grace: o.grace,
            fixture_whatsapp_on: o.fixture_whatsapp_on,
            fixture_busy: o.fixture_busy,
        },
    );
    hub.feed(tx);
    // Clients and tools wait for this line (stdout, nothing else is printed there). The
    // extension reads stdout until this line and then closes the pipe: a restarted engine
    // writes into a closed pipe, which is no failure (`println!` would panic on EPIPE).
    let mut stdout = std::io::stdout();
    let _ = writeln!(
        stdout,
        "kourier-engine: ready (protocol {})",
        kourier_wire::PROTOCOL
    );
    let _ = stdout.flush();
    // The socket file goes before the clients hear `engine.closing`: no new client from here
    // (a restart's clients reconnect to the new engine on the same path).
    let reason = hub.run(rx, || bound.remove());
    // The clients' last frames (`engine.closing`) are written out.
    let until = Instant::now() + Duration::from_secs(2);
    if let Ok(ws) = writers.lock() {
        while ws.iter().any(|h| !h.is_finished()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    // A restart's fixture: its temporary profile goes here (the App is dropped; an exec runs
    // no destructor).
    app.shutdown();
    // Test hook, fixture runs only: holds the shutdown so a signal can arrive inside it.
    let delay = o
        .fixture
        .then(|| std::env::var("KOURIER_FIXTURE_SHUTDOWN_DELAY_MS").ok())
        .flatten()
        .and_then(|v| v.parse::<u64>().ok());
    if let Some(ms) = delay {
        std::thread::sleep(Duration::from_millis(ms.min(10_000)));
    }
    if reason == hub::RESTART {
        // A SIGTERM/SIGINT during the drain or the shutdown stops the engine: it must not
        // exec a new one that nobody asked for.
        if SIGNALLED.load(Ordering::SeqCst) {
            tracing::info!("a signal came during the restart: the engine stops");
            return Ok("signal");
        }
        return Err(restart(&bound, o));
    }
    Ok(reason)
}

/// Replaces this process by a new engine (after "Turn On and Restart": the app is shut down,
/// its preferences written, the socket file removed): the same program, the arguments of
/// [`restart_args`], the environment without what the engine set itself and without the
/// development secrets ([`kourier_app::restart::Restart::exec`]'s rule). The socket's lock is
/// kept across the exec, so no second engine starts in the gap. Returns only on a failure.
fn restart(bound: &socket::Bound, o: &Options) -> RunError {
    if let Err(e) = bound.keep_lock_across_exec() {
        return RunError::Restart(e);
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return RunError::Restart(e),
    };
    let args = restart_args(std::env::args_os().skip(1).collect(), o.fixture);
    tracing::info!("the engine starts again");
    let restart = kourier_app::restart::Restart::same_command(&exe, args);
    RunError::Restart(restart.exec(&[kourier_app::HISTORY_TRANSFER_ENV]))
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
                arrivals_unread: false,
                fixture_media: false,
                fixture_link: false,
                hold_link: false,
                fixture_whatsapp_on: false,
                fixture_busy: false,
                fixture_uploads: false,
            }
        );
        let Ok(Command::Run(o)) = args(&["--fixture", "--fixture-media"]) else {
            panic!("the media fixture");
        };
        assert!(o.fixture && o.fixture_media);
        assert!(
            args(&["--fixture-media"]).is_err(),
            "the media fixture needs the fixture"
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
        let Ok(Command::Run(o)) = args(&["--fixture", "--fixture-whatsapp-on"]) else {
            panic!("WhatsApp on in the fixture");
        };
        assert!(o.fixture && o.fixture_whatsapp_on);
        let Ok(Command::Run(o)) = args(&["--fixture", "--fixture-busy"]) else {
            panic!("a busy fixture");
        };
        assert!(o.fixture && o.fixture_busy);
        assert!(args(&["--fixture-busy"]).is_err(), "busy needs the fixture");
        let both = args(&["--fixture", "--fixture-busy", "--arrivals", "3:250"]);
        assert_eq!(
            both,
            Err("--fixture-busy cannot be combined with --arrivals".into()),
            "busy and arrivals exclude each other"
        );
        assert!(args(&["--fixture", "--arrivals", "3:250", "--fixture-busy"]).is_err());
        assert!(
            args(&["--fixture-whatsapp-on"]).is_err(),
            "WhatsApp on in the fixture needs the fixture"
        );
        assert!(args(&["--fixture", "--arrivals", "0:250"]).is_err());
        assert!(args(&["--fixture", "--arrivals", "3"]).is_err());
        assert!(args(&["--grace", "soon"]).is_err());
        assert!(args(&["--profile", "a/b"]).is_err());
        assert!(args(&["--socket"]).is_err());
        assert!(args(&["--frobnicate"]).is_err());
    }

    /// A restart keeps every argument; a fixture's adds the WhatsApp flag once, a real run's
    /// adds nothing.
    #[test]
    fn a_restart_keeps_the_arguments_and_a_fixture_adds_whatsapp_on() {
        let os = |a: &[&str]| a.iter().map(OsString::from).collect::<Vec<_>>();
        let fixture = os(&["--fixture", "--socket", "/x/e.sock", "--grace", "5"]);
        assert_eq!(
            restart_args(fixture.clone(), true),
            os(&[
                "--fixture",
                "--socket",
                "/x/e.sock",
                "--grace",
                "5",
                "--fixture-whatsapp-on"
            ])
        );
        let twice = restart_args(restart_args(fixture, true), true);
        assert_eq!(
            twice.iter().filter(|a| *a == FIXTURE_WHATSAPP_ON).count(),
            1
        );
        let real = os(&["--profile", "vscode", "--socket", "/x/e.sock"]);
        assert_eq!(restart_args(real.clone(), false), real);
        // What it adds parses back with the rest.
        let back: Vec<String> = restart_args(os(&["--fixture"]), true)
            .into_iter()
            .map(|a| a.into_string().expect("text"))
            .collect();
        assert!(matches!(
            parse_args(back),
            Ok(Command::Run(Options {
                fixture: true,
                fixture_whatsapp_on: true,
                ..
            }))
        ));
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
