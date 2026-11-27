//! The engine binary against the fake network (`--fixture`): clients over the socket, as the
//! VS Code extension is one. No account, no network contact, no window, no sound.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use kourier_wire::codec::{self, Decoder};
use kourier_wire::dto::{self, Block};
use kourier_wire::{error, method, rpc};
use serde_json::{Value, json};

/// A fixture start seeds its database first; under a loaded builder that takes a while.
const START: Duration = Duration::from_secs(180);
/// How long an answer or an event may take.
const WAIT: Duration = Duration::from_secs(60);

struct Engine {
    child: Child,
    sock: PathBuf,
    _dir: tempfile::TempDir,
}

/// A short base directory: a socket path has at most 107 bytes.
fn short_tmp() -> tempfile::TempDir {
    let base = std::env::temp_dir();
    let base = if base.as_os_str().len() > 48 {
        PathBuf::from("/tmp")
    } else {
        base
    };
    tempfile::Builder::new()
        .prefix("ke")
        .tempdir_in(base)
        .expect("a temporary directory")
}

fn command(dir: &Path, sock: &Path, extra: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kourier-engine"));
    c.args(["--fixture", "--socket"])
        .arg(sock)
        .args(extra)
        .env("TMPDIR", dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("KOURIER_HOME", dir.join("home"))
        .env("KOURIER_DESKTOP", "0")
        .env("KOURIER_DEV_KEYRING", "passphrase")
        .env("LANG", "en_US.UTF-8")
        .env("LANGUAGE", "en")
        .env("PULSE_SERVER", "unix:/nonexistent/pulse")
        .env("PIPEWIRE_REMOTE", "nonexistent")
        .env_remove("PULSE_RUNTIME_PATH")
        .env_remove("KOURIER_SIGNAL_ENV")
        .env_remove("KOURIER_FAILPOINT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    c
}

impl Engine {
    fn start(extra: &[&str]) -> Self {
        let dir = short_tmp();
        let sock = dir.path().join("run").join("e.sock");
        let mut child = command(dir.path(), &sock, extra)
            .spawn()
            .expect("the engine starts");
        let out = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                let _ = tx.send(line);
            }
        });
        let until = Instant::now() + START;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) if line.starts_with("kourier-engine: ready") => break,
                Ok(_) => {}
                Err(_) => {
                    let _ = child.kill();
                    panic!(
                        "the engine did not say ready (status {:?})",
                        child.try_wait()
                    );
                }
            }
        }
        Self {
            child,
            sock,
            _dir: dir,
        }
    }

    fn client(&self) -> Client {
        Client::connect(&self.sock)
    }

    fn exit_within(&mut self, d: Duration) -> Option<ExitStatus> {
        let until = Instant::now() + d;
        while Instant::now() < until {
            if let Some(s) = self.child.try_wait().expect("try_wait") {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct Client {
    s: UnixStream,
    dec: Decoder,
    id: u64,
    notes: VecDeque<(String, Value)>,
}

impl Client {
    fn connect(sock: &Path) -> Self {
        let s = UnixStream::connect(sock).expect("connect");
        s.set_read_timeout(Some(Duration::from_millis(200)))
            .expect("timeout");
        Self {
            s,
            dec: Decoder::new(),
            id: 0,
            notes: VecDeque::new(),
        }
    }

    fn send_body(&mut self, body: &[u8]) {
        self.s.write_all(&codec::encode(body)).expect("write");
    }

    /// The next body, `None` at the deadline or when the engine closed the stream.
    fn read_body(&mut self, until: Instant) -> Option<Vec<u8>> {
        loop {
            if let Some(b) = self.dec.next_body().expect("good frames") {
                return Some(b);
            }
            if Instant::now() >= until {
                return None;
            }
            let mut buf = [0u8; 65536];
            match self.s.read(&mut buf) {
                Ok(0) => return None,
                Ok(n) => self.dec.push(&buf[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => return None,
            }
        }
    }

    fn call(&mut self, name: &str, params: Value) -> Result<Value, (i32, String)> {
        self.id += 1;
        let id = self.id;
        self.send_body(&rpc::request(id, name, &params));
        let until = Instant::now() + WAIT;
        loop {
            let body = self
                .read_body(until)
                .unwrap_or_else(|| panic!("no answer to {name}"));
            let v: Value = serde_json::from_slice(&body).expect("JSON");
            if v.get("id") == Some(&json!(id)) {
                if let Some(e) = v.get("error") {
                    return Err((
                        e["code"].as_i64().expect("code") as i32,
                        e["message"].as_str().unwrap_or_default().to_owned(),
                    ));
                }
                return Ok(v["result"].clone());
            }
            if let Some(m) = v.get("method").and_then(Value::as_str) {
                self.notes.push_back((m.to_owned(), v["params"].clone()));
            }
        }
    }

    fn ok(&mut self, name: &str, params: Value) -> Value {
        self.call(name, params)
            .unwrap_or_else(|e| panic!("{name} failed: {e:?}"))
    }

    fn hello(&mut self) -> dto::HelloResult {
        let r = self.ok(
            method::HELLO,
            json!({ "client": "test", "protocol": kourier_wire::PROTOCOL }),
        );
        serde_json::from_value(r).expect("a hello result")
    }

    fn next_note(&mut self, until: Instant) -> Option<(String, Value)> {
        if let Some(n) = self.notes.pop_front() {
            return Some(n);
        }
        loop {
            let body = self.read_body(until)?;
            let v: Value = serde_json::from_slice(&body).expect("JSON");
            if let Some(m) = v.get("method").and_then(Value::as_str) {
                return Some((m.to_owned(), v["params"].clone()));
            }
        }
    }

    /// Reads events until `f` says it has what it waits for.
    fn wait<T>(&mut self, what: &str, mut f: impl FnMut(&str, &Value) -> Option<T>) -> T {
        let until = Instant::now() + WAIT;
        loop {
            let (m, p) = self
                .next_note(until)
                .unwrap_or_else(|| panic!("no {what} in time"));
            if let Some(t) = f(&m, &p) {
                return t;
            }
        }
    }
}

/// A message row's words: the runs of its text blocks and its code. (The row's own `text` is
/// only a date, unread or system line's.)
fn words(r: &dto::MessageRow) -> String {
    let mut s = String::new();
    for b in &r.blocks {
        match b {
            Block::Text { spans, .. } => spans.iter().for_each(|x| s.push_str(&x.text)),
            Block::Code { code, .. } => {
                s.push('\n');
                s.push_str(code);
            }
            _ => {}
        }
    }
    s
}

/// What a client keeps: the list and the open chats, from the answers and the diffs.
#[derive(Default)]
struct Mirror {
    chats: Vec<dto::ChatRow>,
    open: std::collections::HashMap<i64, Vec<dto::MessageRow>>,
}

impl Mirror {
    /// Applies an event; true when it was a diff.
    fn apply(&mut self, m: &str, p: &Value) -> bool {
        match m {
            method::CHATS_DIFF => {
                let d: dto::ChatsDiff = serde_json::from_value(p.clone()).expect("chats.diff");
                for op in &d.ops {
                    op.apply(&mut self.chats);
                }
                true
            }
            method::CHAT_DIFF => {
                let d: dto::ChatDiff = serde_json::from_value(p.clone()).expect("chat.diff");
                let rows = self.open.entry(d.chat).or_default();
                for op in &d.ops {
                    op.apply(rows);
                }
                true
            }
            _ => false,
        }
    }

    fn subscribe(&mut self, c: &mut Client) {
        let r: dto::ChatsSubscribeResult =
            serde_json::from_value(c.ok(method::CHATS_SUBSCRIBE, json!({}))).expect("rows");
        self.chats = r.rows;
    }

    /// Waits until the list has rows (the first read of the core may still be on its way).
    fn wait_list(&mut self, c: &mut Client) {
        while self.chats.is_empty() {
            c.wait("the chat list", |m, p| self.apply(m, p).then_some(()));
        }
    }

    /// Opens `chat` and waits for its first rows.
    fn open(&mut self, c: &mut Client, chat: i64) {
        let r: dto::ChatOpenResult =
            serde_json::from_value(c.ok(method::CHAT_OPEN, json!({ "chat": chat }))).expect("open");
        self.open.insert(chat, r.rows);
        while self.open[&chat].is_empty() {
            c.wait("the chat's rows", |m, p| self.apply(m, p).then_some(()));
        }
    }

    fn arrivals(&self, chat: i64) -> Vec<u32> {
        self.open.get(&chat).map_or_else(Vec::new, |rows| {
            rows.iter()
                .filter_map(|r| words(r).strip_prefix("Arrival ")?.trim().parse().ok())
                .collect()
        })
    }
}

#[test]
fn a_client_lists_opens_and_sends_a_code_block() {
    let engine = Engine::start(&[]);
    let mut c = engine.client();
    let hello = c.hello();
    assert!(hello.fixture, "a fixture engine says so");
    assert_eq!(hello.protocol, kourier_wire::PROTOCOL);
    let mut m = Mirror::default();
    m.subscribe(&mut c);
    m.wait_list(&mut c);
    assert!(m.chats.iter().all(|r| !r.title.is_empty()));
    let chat = m
        .chats
        .iter()
        .find(|r| !r.is_self && !r.group)
        .expect("a direct chat")
        .id;
    m.open(&mut c, chat);
    // Oldest first: the times do not go back.
    let times: Vec<i64> = m.open[&chat]
        .iter()
        .filter(|r| r.message.is_some())
        .map(|r| r.sent_at)
        .collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "oldest first");
    c.ok(
        method::CLIENT_FOCUS,
        json!({ "focused": true, "activeChat": chat, "visibleChats": [chat] }),
    );
    let text = "Look:\n```rust\nfn main() {}\n```\nDone.";
    c.ok(method::CHAT_SEND, json!({ "chat": chat, "text": text }));
    let row = c.wait("the sent row", |name, p| {
        m.apply(name, p);
        m.open[&chat]
            .iter()
            .find(|r| r.own && words(r).contains("fn main() {}"))
            .cloned()
    });
    let code: Vec<_> = row
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Code { lang, code } => Some((lang.as_str(), code.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        code,
        [("rust", "fn main() {}")],
        "the fence is a code block"
    );
    assert!(
        matches!(row.blocks.first(), Some(Block::Text { .. })),
        "the text before the fence stays text"
    );
    // The chat goes to the top of the list with the new preview.
    c.wait("the list's new top row", |name, p| {
        m.apply(name, p);
        (m.chats.first().map(|r| r.id) == Some(chat)).then_some(())
    });
    // An avatar of the list, when the fixture has one, is a picture.
    if let Some(key) = m.chats.iter().find_map(|r| r.avatar.clone()) {
        let a: dto::AvatarResult =
            serde_json::from_value(c.ok(method::AVATAR_GET, json!({ "key": key })))
                .expect("avatar");
        assert!(a.mime.starts_with("image/"), "{}", a.mime);
        assert!(!a.data.is_empty());
    }
    let missing = c.call(method::AVATAR_GET, json!({ "key": "avatar/999999?v=1" }));
    assert_eq!(missing.map_err(|e| e.0), Err(error::NOT_FOUND));
}

#[test]
fn arrivals_reach_every_client_that_has_the_chat_open() {
    let engine = Engine::start(&["--arrivals", "8:2000"]);
    let (mut a, mut b) = (engine.client(), engine.client());
    assert_ne!(a.hello().client_id, b.hello().client_id);
    let (mut ma, mut mb) = (Mirror::default(), Mirror::default());
    ma.subscribe(&mut a);
    mb.subscribe(&mut b);
    // The first arrival names the chat (its preview).
    let chat = a.wait("the first arrival in the list", |name, p| {
        ma.apply(name, p);
        ma.chats
            .iter()
            .find(|r| r.preview.starts_with("Arrival "))
            .map(|r| r.id)
    });
    ma.open(&mut a, chat);
    mb.open(&mut b, chat);
    a.ok(
        method::CLIENT_FOCUS,
        json!({ "focused": true, "activeChat": chat, "visibleChats": [chat] }),
    );
    let seen = |m: &Mirror| m.arrivals(chat).into_iter().max().unwrap_or(0);
    let (sa, sb) = (seen(&ma), seen(&mb));
    a.wait("a live arrival in the first client", |name, p| {
        ma.apply(name, p);
        (seen(&ma) > sa).then_some(())
    });
    b.wait("a live arrival in the second client", |name, p| {
        mb.apply(name, p);
        (seen(&mb) > sb).then_some(())
    });
    // Both clients' rows are the same rows (one source serves both).
    let keys = |m: &Mirror| -> Vec<String> {
        m.open[&chat]
            .iter()
            .filter(|r| r.message.is_some())
            .map(|r| r.key.clone())
            .take(3)
            .collect()
    };
    assert_eq!(keys(&ma), keys(&mb));
    // The second one closes the chat: the first still gets what comes.
    b.ok(method::CHAT_CLOSE, json!({ "chat": chat }));
    let now = seen(&ma);
    a.wait(
        "an arrival after the other client closed the chat",
        |name, p| {
            ma.apply(name, p);
            (seen(&ma) > now).then_some(())
        },
    );
}

#[test]
fn the_socket_is_private_and_a_second_engine_is_refused() {
    let engine = Engine::start(&[]);
    let dir = engine.sock.parent().expect("dir");
    assert_eq!(std::fs::metadata(dir).expect("dir").mode() & 0o777, 0o700);
    assert_eq!(
        std::fs::metadata(&engine.sock).expect("sock").mode() & 0o777,
        0o600
    );
    let tmp = short_tmp();
    let status = command(tmp.path(), &engine.sock, &[])
        .stdout(Stdio::null())
        .status()
        .expect("a second engine runs");
    assert_eq!(status.code(), Some(3), "already running");
    // The first one still serves.
    engine.client().hello();
}

#[test]
fn requests_are_checked() {
    let mut engine = Engine::start(&[]);
    let mut c = engine.client();
    let first = c.call(method::CHATS_SUBSCRIBE, json!({}));
    assert_eq!(first.map_err(|e| e.0), Err(error::NO_HELLO));
    let old = c.call(method::HELLO, json!({ "client": "test", "protocol": 99 }));
    assert_eq!(old.map_err(|e| e.0), Err(error::PROTOCOL));
    c.hello();
    let unknown = c.call("chat.frobnicate", json!({}));
    assert_eq!(unknown.map_err(|e| e.0), Err(rpc::code::METHOD_NOT_FOUND));
    let bad = c.call(method::CHAT_OPEN, json!({ "chat": "one" }));
    assert_eq!(bad.map_err(|e| e.0), Err(rpc::code::INVALID_PARAMS));
    let closed = c.call(method::CHAT_OLDER, json!({ "chat": 424242 }));
    assert_eq!(closed.map_err(|e| e.0), Err(error::UNKNOWN_CHAT));
    // Bytes that are no JSON: a parse error with a null id, the stream stays.
    c.send_body(b"{not json");
    let until = Instant::now() + WAIT;
    let body = c.read_body(until).expect("an error answer");
    let v: Value = serde_json::from_slice(&body).expect("JSON");
    assert_eq!(v["error"]["code"], json!(rpc::code::PARSE_ERROR));
    assert_eq!(v["id"], Value::Null);
    c.hello();
    // engine.stop: every client hears why, then the engine exits in order.
    c.ok(method::ENGINE_STOP, json!({}));
    let reason = c.wait("engine.closing", |name, p| {
        (name == method::ENGINE_CLOSING).then(|| p["reason"].as_str().unwrap_or("").to_owned())
    });
    assert_eq!(reason, "stop");
    let status = engine.exit_within(WAIT).expect("the engine exits");
    assert!(status.success(), "{status:?}");
    assert!(!engine.sock.exists(), "the socket is removed");
}

#[test]
fn the_engine_stops_a_grace_time_after_the_last_client() {
    let mut engine = Engine::start(&["--grace", "2"]);
    {
        let mut c = engine.client();
        c.hello();
        // While a client is there the engine stays.
        assert!(engine.exit_within(Duration::from_secs(3)).is_none());
    }
    let status = engine
        .exit_within(Duration::from_secs(30))
        .expect("the engine stops after the grace time");
    assert!(status.success(), "{status:?}");
    assert!(!engine.sock.exists(), "the socket is removed");
}

#[test]
fn sigterm_stops_the_engine_in_order() {
    let mut engine = Engine::start(&[]);
    let mut c = engine.client();
    c.hello();
    let pid = libc::pid_t::try_from(engine.child.id()).expect("pid");
    // SAFETY: the pid is our child's.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    let reason = c.wait("engine.closing", |name, p| {
        (name == method::ENGINE_CLOSING).then(|| p["reason"].as_str().unwrap_or("").to_owned())
    });
    assert_eq!(reason, "signal");
    let status = engine.exit_within(WAIT).expect("the engine exits");
    assert!(status.success(), "{status:?}");
    assert!(!engine.sock.exists(), "the socket is removed");
}

#[test]
fn a_client_that_sends_a_broken_frame_is_let_go() {
    let engine = Engine::start(&[]);
    let mut bad = engine.client();
    bad.s
        .write_all(b"Content-Length: nine\r\n\r\n")
        .expect("write");
    let until = Instant::now() + WAIT;
    assert!(bad.read_body(until).is_none(), "the stream is closed");
    // Others are served.
    let mut good = engine.client();
    good.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut good);
    m.wait_list(&mut good);
}

/// A `login.view` event's page, `None` for the end of the link.
fn login_view_of(m: &str, p: &Value) -> Option<Option<dto::LoginView>> {
    (m == method::LOGIN_VIEW).then(|| {
        serde_json::from_value::<dto::LoginViewEvent>(p.clone())
            .expect("login.view")
            .view
    })
}

/// Waits for the link page of `kind`, from the answer `first` or from the events.
fn wait_page(c: &mut Client, first: Option<dto::LoginView>, kind: &str) -> dto::LoginView {
    if let Some(v) = first.filter(|v| v.kind == kind) {
        return v;
    }
    c.wait(&format!("the {kind} page"), |m, p| {
        match login_view_of(m, p) {
            Some(Some(v)) if v.kind == kind => Some(v),
            Some(Some(v)) => {
                assert_ne!(v.kind, "failed", "the link failed: {}", v.error);
                None
            }
            Some(None) => panic!("the link ended before its {kind} page"),
            None => None,
        }
    })
}

fn login_start(c: &mut Client, network: &str) -> dto::LoginView {
    serde_json::from_value(c.ok(method::LOGIN_START, json!({ "network": network })))
        .expect("a link page")
}

/// The device name the fake asks for first (as Signal's link does).
fn submit_device_name(c: &mut Client) -> Result<Value, (i32, String)> {
    c.call(
        method::LOGIN_SUBMIT,
        json!({ "values": [{ "id": "device-name", "value": "Engine test" }] }),
    )
}

/// The events a client got within a short while, without waiting for one in particular.
fn drain_notes(c: &mut Client) -> Vec<String> {
    let until = Instant::now() + Duration::from_millis(500);
    std::iter::from_fn(|| c.next_note(until).map(|(m, _)| m)).collect()
}

/// X2: a start with no account (`--fixture-link`) offers the networks it can link, the fake one
/// and not Signal (unavailable in a fixture). One client links: the device name, the rotating QR
/// codes (the fake's phone scans the last), done, then `null`; the new account and its chats
/// reach it as they reach every client. A second client is refused while the link runs and gets
/// none of its pages.
#[test]
fn a_client_links_the_fake_account_through_its_pages() {
    let engine = Engine::start(&["--fixture-link"]);
    let mut a = engine.client();
    let hello = a.hello();
    assert!(hello.accounts.is_empty(), "no account before the link");
    let networks: Vec<&str> = hello.networks.iter().map(|n| n.network.as_str()).collect();
    assert!(networks.contains(&"Fake"), "{networks:?}");
    assert!(
        !networks.contains(&"Signal"),
        "Signal is not linkable in a fixture: {networks:?}"
    );
    assert!(hello.networks.iter().all(|n| !n.name.is_empty()));
    let mut b = engine.client();
    b.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut a);
    assert!(m.chats.is_empty(), "no chats before the link");

    let refused = a.call(method::LOGIN_START, json!({ "network": "Signal" }));
    assert_eq!(refused.map_err(|e| e.0), Err(error::UNAVAILABLE));
    let refused = a.call(method::LOGIN_START, json!({ "network": "Nonesuch" }));
    assert_eq!(refused.map_err(|e| e.0), Err(error::UNAVAILABLE));
    let refused = a.call(method::LOGIN_SUBMIT, json!({ "values": [] }));
    assert_eq!(
        refused.map_err(|e| e.0),
        Err(error::LOGIN_BUSY),
        "no link of this window to submit to"
    );

    let first = login_start(&mut a, "Fake");
    assert_eq!(first.network, "Fake");
    let busy = b.call(method::LOGIN_START, json!({ "network": "Fake" }));
    assert_eq!(busy.map_err(|e| e.0), Err(error::LOGIN_BUSY));
    let busy = submit_device_name(&mut b);
    assert_eq!(busy.map_err(|e| e.0), Err(error::LOGIN_BUSY));

    let input = wait_page(&mut a, Some(first), "input");
    assert!(
        input.fields.iter().any(|f| f.id == "device-name"),
        "the device name is asked"
    );
    submit_device_name(&mut a).expect("the name is taken");
    let qr = wait_page(&mut a, None, "qr");
    assert!(!qr.qr.is_empty(), "the QR page carries its code");
    assert!(qr.rotates, "the fake's codes rotate");
    // The fake has no numbered steps of its own (the view model gives them to real networks).
    assert!(
        !qr.title.is_empty() && !qr.hint.is_empty(),
        "the page says what to do"
    );
    let mut codes = vec![qr.qr.clone()];
    let mut ended = false;
    let done = a.wait("the done page", |name, p| {
        m.apply(name, p);
        match login_view_of(name, p) {
            Some(Some(v)) if v.kind == "done" => Some(v),
            Some(Some(v)) => {
                assert_ne!(v.kind, "failed", "the link failed: {}", v.error);
                if v.kind == "qr" && codes.last() != Some(&v.qr) {
                    codes.push(v.qr);
                }
                None
            }
            Some(None) => {
                ended = true;
                None
            }
            None => None,
        }
    });
    assert!(!ended, "the link did not end before done");
    assert!(!done.title.is_empty());
    assert!(codes.len() >= 2, "the code rotated: {} codes", codes.len());
    a.wait("the end of the link", |name, p| {
        m.apply(name, p);
        login_view_of(name, p).map(|v| assert!(v.is_none(), "null follows done"))
    });
    let mut accounts = Vec::new();
    while accounts.is_empty() {
        accounts = a.wait("the new account", |name, p| {
            m.apply(name, p);
            (name == method::ACCOUNTS_CHANGED).then(|| {
                serde_json::from_value::<dto::AccountsChanged>(p.clone())
                    .expect("accounts.changed")
                    .accounts
            })
        });
    }
    m.wait_list(&mut a);
    // The second client got the account but never a link page.
    let seen = drain_notes(&mut b);
    assert!(
        !seen.iter().any(|n| n == method::LOGIN_VIEW),
        "only the linker sees the link: {seen:?}"
    );
    assert!(b.hello().accounts.len() == 1, "the account is everyone's");
    // The link is over: a submit has nothing to go to.
    let after = submit_device_name(&mut a);
    assert_eq!(after.map_err(|e| e.0), Err(error::LOGIN_BUSY));
}

/// A link ends with its client: `login.cancel` stops it and the next `login.start` begins anew;
/// a client that leaves in the middle of its link stops it as well, and another may link then.
/// (`--hold-link`: the first QR code stays and is never scanned, so no account appears.)
#[test]
fn a_link_stops_when_its_client_cancels_or_leaves() {
    let engine = Engine::start(&["--fixture-link", "--hold-link"]);
    let mut a = engine.client();
    a.hello();
    let mut b = engine.client();
    b.hello();
    let first = login_start(&mut a, "Fake");
    wait_page(&mut a, Some(first), "input");
    a.ok(method::LOGIN_CANCEL, json!({}));
    // Cancel of a client that does not link changes nothing.
    b.ok(method::LOGIN_CANCEL, json!({}));
    let again = login_start(&mut a, "Fake");
    wait_page(&mut a, Some(again), "input");
    submit_device_name(&mut a).expect("the name is taken");
    wait_page(&mut a, None, "qr");
    let busy = b.call(method::LOGIN_START, json!({ "network": "Fake" }));
    assert_eq!(busy.map_err(|e| e.0), Err(error::LOGIN_BUSY));
    drop(a);
    // The engine notices the leave on its own time: ask until the link is free.
    let until = Instant::now() + WAIT;
    let view = loop {
        match b.call(method::LOGIN_START, json!({ "network": "Fake" })) {
            Ok(v) => break v,
            Err((code, _)) if code == error::LOGIN_BUSY && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => panic!("the leaver's link was not stopped: {e:?}"),
        }
    };
    let view: dto::LoginView = serde_json::from_value(view).expect("a link page");
    wait_page(&mut b, Some(view), "input");
    assert!(b.hello().accounts.is_empty(), "a held link adds no account");
}
