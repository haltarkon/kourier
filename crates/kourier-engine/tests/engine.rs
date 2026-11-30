//! The engine binary against the fake network (`--fixture`): clients over the socket, as the
//! VS Code extension is one. No account, no network contact, no window, no sound.

use std::collections::{BTreeSet, VecDeque};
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
        Self::start_with_env(extra, &[])
    }

    fn start_with_env(extra: &[&str], env: &[(&str, &str)]) -> Self {
        let dir = short_tmp();
        let sock = dir.path().join("run").join("e.sock");
        let mut child = command(dir.path(), &sock, extra)
            .envs(env.iter().copied())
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
        Self::on(UnixStream::connect(sock).expect("connect"))
    }

    fn on(s: UnixStream) -> Self {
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
        self.call_within(name, params, WAIT)
    }

    fn call_within(
        &mut self,
        name: &str,
        params: Value,
        within: Duration,
    ) -> Result<Value, (i32, String)> {
        self.id += 1;
        let id = self.id;
        self.send_body(&rpc::request(id, name, &params));
        let until = Instant::now() + within;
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

    /// Sends every call before reading any answer, so the engine takes them one after the
    /// other with nothing from the core in between; returns the answers in order.
    fn pipeline(&mut self, calls: &[(&str, Value)]) -> Vec<Result<Value, (i32, String)>> {
        let mut ids = Vec::new();
        for (name, params) in calls {
            self.id += 1;
            ids.push(self.id);
            self.send_body(&rpc::request(self.id, name, params));
        }
        let mut out: Vec<Option<Result<Value, (i32, String)>>> = vec![None; ids.len()];
        let until = Instant::now() + WAIT;
        while out.iter().any(Option::is_none) {
            let body = self.read_body(until).expect("an answer");
            let v: Value = serde_json::from_slice(&body).expect("JSON");
            if let Some(i) = ids.iter().position(|id| v.get("id") == Some(&json!(id))) {
                out[i] = Some(match v.get("error") {
                    Some(e) => Err((
                        e["code"].as_i64().expect("code") as i32,
                        e["message"].as_str().unwrap_or_default().to_owned(),
                    )),
                    None => Ok(v["result"].clone()),
                });
            } else if let Some(m) = v.get("method").and_then(Value::as_str) {
                self.notes.push_back((m.to_owned(), v["params"].clone()));
            }
        }
        out.into_iter().map(|o| o.expect("answered")).collect()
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
    // (The list's diff may have come with the row's: look at the mirror first.)
    if m.chats.first().map(|r| r.id) != Some(chat) {
        c.wait("the list's new top row", |name, p| {
            m.apply(name, p);
            (m.chats.first().map(|r| r.id) == Some(chat)).then_some(())
        });
    }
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

    // X4d: the fake asks nothing first: its row is on and plain, and its link starts at once.
    let fake = hello
        .networks
        .iter()
        .find(|n| n.network == "Fake")
        .expect("the fake's row");
    assert!(
        fake.on && !fake.asks_first && !fake.experimental && !fake.description.is_empty(),
        "{fake:?}"
    );
    let first = login_start(&mut a, "Fake");
    assert_eq!(first.network, "Fake");
    assert_ne!(first.kind, "risk", "the fake links without a warning");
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

// ---- X3: Markdown, edit, react, delete, mark unread, notify

/// The first row of `chat` that `f` accepts: in the mirror now, else once a diff brings it.
fn row_where(
    c: &mut Client,
    m: &mut Mirror,
    chat: i64,
    what: &str,
    f: impl Fn(&dto::MessageRow) -> bool,
) -> dto::MessageRow {
    if let Some(r) = m.open[&chat].iter().find(|r| f(r)) {
        return r.clone();
    }
    c.wait(what, |name, p| {
        m.apply(name, p);
        m.open[&chat].iter().find(|r| f(r)).cloned()
    })
}

/// A client with a direct chat open and focused.
fn ready(engine: &Engine) -> (Client, Mirror, i64) {
    let mut c = engine.client();
    c.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut c);
    m.wait_list(&mut c);
    let chat = m
        .chats
        .iter()
        .find(|r| !r.is_self && !r.group)
        .expect("a direct chat")
        .id;
    m.open(&mut c, chat);
    c.ok(
        method::CLIENT_FOCUS,
        json!({ "focused": true, "activeChat": chat, "visibleChats": [chat] }),
    );
    (c, m, chat)
}

fn spans(r: &dto::MessageRow) -> Vec<dto::Span> {
    r.blocks
        .iter()
        .flat_map(|b| match b {
            Block::Text { spans, .. } => spans.clone(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn markdown_send_makes_spans_and_a_code_block() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let md = "**bold** *it* ~~gone~~ `mono` ||hid|| snake_case_name\n```rust\nfn x() {}\n```";
    c.ok(
        method::CHAT_SEND,
        json!({ "chat": chat, "text": md, "markdown": true }),
    );
    let row = row_where(&mut c, &mut m, chat, "the sent row", |r| {
        r.own && words(r).contains("fn x() {}")
    });
    let s = spans(&row);
    let has = |f: &dyn Fn(&dto::Span) -> bool, text: &str| s.iter().any(|x| f(x) && x.text == text);
    assert!(has(&|x| x.b, "bold"), "{s:?}");
    assert!(has(&|x| x.i, "it"));
    assert!(has(&|x| x.s, "gone"));
    assert!(has(&|x| x.code, "mono"));
    assert!(has(&|x| x.spoiler, "hid"));
    assert!(
        s.iter()
            .any(|x| x.text.contains("snake_case_name") && !x.b && !x.i),
        "a word with underscores stays plain"
    );
    assert!(!words(&row).contains("**"), "the markers are gone");
    let code: Vec<_> = row
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Code { lang, code } => Some((lang.as_str(), code.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(code, [("rust", "fn x() {}")]);
    // Without the flag the text goes as typed.
    c.ok(
        method::CHAT_SEND,
        json!({ "chat": chat, "text": "**typed** as is" }),
    );
    let plain = row_where(&mut c, &mut m, chat, "the plain row", |r| {
        r.own && words(r).contains("as is")
    });
    assert!(words(&plain).contains("**typed**"));
}

#[test]
fn edit_last_as_markdown_and_save_it() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    c.ok(
        method::CHAT_SEND,
        json!({ "chat": chat, "text": "plain **bold** end", "markdown": true }),
    );
    let sent = row_where(&mut c, &mut m, chat, "an editable own row", |r| {
        r.own && r.actions.edit && words(r).contains("plain bold end")
    });
    // Not open for this client: UNKNOWN_CHAT.
    let other = m
        .chats
        .iter()
        .map(|r| r.id)
        .find(|id| *id != chat)
        .expect("another chat");
    let r = c.call(
        method::CHAT_EDIT_TARGET,
        json!({ "chat": other, "message": null }),
    );
    assert_eq!(r.map_err(|e| e.0), Err(error::UNKNOWN_CHAT));
    let target: dto::EditTarget = serde_json::from_value(c.ok(
        method::CHAT_EDIT_TARGET,
        json!({ "chat": chat, "message": null }),
    ))
    .expect("an edit target");
    assert_eq!(
        Some(target.message),
        sent.message,
        "edit last is our newest"
    );
    assert_eq!(target.text, "plain **bold** end");
    c.ok(
        method::MESSAGE_EDIT,
        json!({ "chat": chat, "message": target.message, "text": "plain *italic* end", "markdown": true, "offer": target.offer }),
    );
    let edited = row_where(&mut c, &mut m, chat, "the edited row", |r| {
        r.message == sent.message && r.edited
    });
    assert!(words(&edited).contains("plain italic end"));
    assert!(spans(&edited).iter().any(|x| x.i && x.text == "italic"));
    assert!(!spans(&edited).iter().any(|x| x.b));
    // A message that is not ours cannot be edited: nothing to edit by its id.
    let incoming = m.open[&chat]
        .iter()
        .find(|r| !r.own && r.message.is_some())
        .expect("an incoming row")
        .clone();
    let r = c.call(
        method::CHAT_EDIT_TARGET,
        json!({ "chat": chat, "message": incoming.message }),
    );
    assert_eq!(r.map_err(|e| e.0), Err(error::NOT_FOUND));
}

#[test]
fn react_adds_a_chip_and_remove_takes_it_away() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let target = m.open[&chat]
        .iter()
        .find(|r| !r.own && r.actions.react && r.message.is_some())
        .expect("a message to react to")
        .clone();
    let id = target.message.expect("id");
    let mine = |r: &dto::MessageRow| r.message == Some(id) && r.reactions.iter().any(|x| x.mine);
    c.ok(
        method::MESSAGE_REACT,
        json!({ "chat": chat, "message": id, "emoji": "👍", "remove": false }),
    );
    let row = row_where(&mut c, &mut m, chat, "our reaction", mine);
    assert!(
        row.reactions
            .iter()
            .any(|x| x.emoji == "👍" && x.mine && x.count >= 1)
    );
    c.ok(
        method::MESSAGE_REACT,
        json!({ "chat": chat, "message": id, "emoji": "👍", "remove": true }),
    );
    row_where(&mut c, &mut m, chat, "the reaction gone", |r| {
        r.message == Some(id) && !r.reactions.iter().any(|x| x.mine)
    });
}

#[test]
fn delete_for_me_removes_the_row_and_known_refusals_are_answered_at_once() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    // Not ours: nothing to delete for everyone.
    let incoming = m.open[&chat]
        .iter()
        .find(|r| !r.own && r.message.is_some() && !r.actions.delete_for_everyone)
        .expect("an incoming row")
        .clone();
    let refused = c.call(
        method::MESSAGE_DELETE,
        json!({ "chat": chat, "message": incoming.message, "forEveryone": true }),
    );
    let (code, words_) = refused.expect_err("refused");
    assert_eq!(code, error::SEND_REFUSED);
    assert!(!words_.is_empty(), "with the view model's words");
    c.ok(
        method::CHAT_SEND,
        json!({ "chat": chat, "text": "to be deleted" }),
    );
    // The SENT row: a queued one (`take_back`) can be handed to the network between this read
    // and the delete, and the core refuses a delete of a message in flight (`BeingSent`), so
    // no diff would ever come (it failed so once, "no the row gone in time").
    let own = row_where(&mut c, &mut m, chat, "the own sent row", |r| {
        r.own
            && words(r).contains("to be deleted")
            && r.actions.delete_for_me
            && !r.actions.take_back
    });
    let id = own.message.expect("id");
    c.ok(
        method::MESSAGE_DELETE,
        json!({ "chat": chat, "message": id, "forEveryone": false }),
    );
    // Gone from the timeline (or left as a tombstone).
    while m.open[&chat]
        .iter()
        .any(|r| r.message == Some(id) && !r.deleted)
    {
        c.wait("the row gone", |name, p| m.apply(name, p).then_some(()));
    }
}

#[test]
fn mark_unread_sets_and_clears_the_list_state() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let state = |m: &Mirror| {
        m.chats
            .iter()
            .find(|r| r.id == chat)
            .map(|r| r.marked_unread)
    };
    assert_eq!(state(&m), Some(false));
    c.ok(
        method::CHAT_MARK_UNREAD,
        json!({ "chat": chat, "marked": true }),
    );
    while state(&m) != Some(true) {
        c.wait("the mark", |name, p| m.apply(name, p).then_some(()));
    }
    c.ok(
        method::CHAT_MARK_UNREAD,
        json!({ "chat": chat, "marked": false }),
    );
    while state(&m) != Some(false) {
        c.wait("the mark gone", |name, p| m.apply(name, p).then_some(()));
    }
}

#[test]
fn actions_differ_between_an_own_and_an_incoming_row() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let incoming = m.open[&chat]
        .iter()
        .find(|r| !r.own && r.message.is_some())
        .expect("an incoming row")
        .clone();
    assert!(incoming.actions.reply && incoming.actions.react && incoming.actions.copy);
    assert!(!incoming.actions.edit && !incoming.actions.delete_for_everyone);
    assert!(incoming.actions.delete_for_me);
    assert!(!incoming.actions.take_back);
    // Markers and dates offer nothing.
    let marker = m.open[&chat]
        .iter()
        .find(|r| r.message.is_none())
        .expect("a marker");
    assert_eq!(marker.actions, dto::MessageActions::default());
    c.ok(
        method::CHAT_SEND,
        json!({ "chat": chat, "text": "mine now" }),
    );
    let own = row_where(&mut c, &mut m, chat, "an editable own row", |r| {
        r.own && words(r).contains("mine now") && r.actions.edit && !r.actions.take_back
    });
    assert!(own.actions.edit && !own.actions.take_back && own.actions.copy);
}

#[test]
fn a_notification_carries_the_author_and_a_preview() {
    let engine = Engine::start(&["--arrivals", "8:1000", "--arrivals-unread"]);
    let mut c = engine.client();
    c.hello();
    let n: dto::NotifyEvent = c.wait("a notification", |name, p| {
        (name == method::NOTIFY).then(|| serde_json::from_value(p.clone()).expect("notify"))
    });
    assert!(!n.title.is_empty());
    assert!(!n.author.is_empty(), "who wrote it");
    assert!(n.preview.starts_with("Arrival "), "{:?}", n.preview.len());
    assert!(n.preview.chars().count() <= 121);
}

// ---- X4a part 2a: media blocks, media.thumb, media.facts, chat.media

/// Every row of every chat of a `--fixture-media` engine, with the chat's id: each chat is
/// opened and its older pages are loaded (`chat.older`) until its first message is here. The
/// chats stay open: downloads finish after the first rows (a picture is `remote` until its file
/// is here), so the rows are read again, from the diffs, until `settled` accepts them.
fn all_media_rows(c: &mut Client, m: &mut Mirror) -> Vec<(i64, dto::MessageRow)> {
    let chats: Vec<i64> = m.chats.iter().map(|r| r.id).collect();
    for chat in &chats {
        m.open(c, *chat);
        for _ in 0..8 {
            let more = c.ok(method::CHAT_OLDER, json!({ "chat": chat }));
            if more["more"] != json!(true) {
                break;
            }
            // The page arrives as a diff.
            let until = Instant::now() + Duration::from_secs(5);
            while let Some((n, p)) = c.next_note(until) {
                if m.apply(&n, &p) && n == method::CHAT_DIFF {
                    break;
                }
            }
        }
    }
    let collect = |m: &Mirror| -> Vec<(i64, dto::MessageRow)> {
        chats
            .iter()
            .flat_map(|chat| m.open[chat].iter().cloned().map(|r| (*chat, r)))
            .collect()
    };
    let until = Instant::now() + WAIT;
    loop {
        let rows = collect(m);
        if settled(&rows) {
            return rows;
        }
        let Some((n, p)) = c.next_note(until) else {
            panic!("the downloads did not finish: {}", unsettled(&rows));
        };
        m.apply(&n, &p);
    }
}

/// The downloads the tests wait for are done: a picture, a GIF, a sticker that plays and a
/// file are here (the fixture's other attachments stay remote or gone on purpose).
fn settled(rows: &[(i64, dto::MessageRow)]) -> bool {
    unsettled(rows).is_empty()
}

fn unsettled(rows: &[(i64, dto::MessageRow)]) -> String {
    let imgs = images(rows);
    let mut missing = Vec::new();
    if !imgs
        .iter()
        .any(|i| i.kind == "image" && !i.sticker && i.media.thumb && i.media.full)
    {
        missing.push("picture");
    }
    if !imgs
        .iter()
        .any(|i| i.kind == "gif" && !i.sticker && i.animated && i.media.thumb)
    {
        missing.push("gif");
    }
    if !imgs
        .iter()
        .any(|i| i.sticker && i.animated && i.media.thumb)
    {
        missing.push("sticker");
    }
    let file = rows
        .iter()
        .flat_map(|(_, r)| r.blocks.iter())
        .any(|b| matches!(b, Block::File(f) if f.kind == "file" && f.save));
    if !file {
        missing.push("file");
    }
    missing.join(", ")
}

fn media_engine() -> (Engine, Client, Mirror) {
    let engine = Engine::start(&["--fixture-media"]);
    let mut c = engine.client();
    c.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut c);
    m.wait_list(&mut c);
    (engine, c, m)
}

fn images(rows: &[(i64, dto::MessageRow)]) -> Vec<dto::ImageItem> {
    rows.iter()
        .flat_map(|(_, r)| r.blocks.iter())
        .filter_map(|b| match b {
            Block::Image(i) => Some(i.clone()),
            _ => None,
        })
        .collect()
}

fn thumb(
    c: &mut Client,
    id: i64,
    variant: &str,
    edge: u32,
) -> Result<dto::ThumbResult, (i32, String)> {
    c.call(
        method::MEDIA_THUMB,
        json!({ "attachment": id, "rev": "", "variant": variant, "edge": edge }),
    )
    .map(|v| serde_json::from_value(v).expect("a thumb result"))
}

fn picture_bytes(t: &dto::ThumbResult) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(&t.data)
        .expect("base64")
}

#[test]
fn media_blocks_carry_refs_for_every_kind() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let imgs = images(&rows);
    // A picture that is here: thumb and full are asked for by id.
    let photo = imgs
        .iter()
        .find(|i| i.kind == "image" && !i.sticker && i.media.thumb && i.media.full)
        .expect("a downloaded picture");
    assert_eq!(photo.state, "local");
    assert!(photo.media.attachment > 0 && !photo.media.rev.is_empty());
    // A GIF that plays and a sticker.
    assert!(
        imgs.iter()
            .any(|i| i.kind == "gif" && i.animated && i.media.thumb)
    );
    assert!(imgs.iter().any(|i| i.sticker));
    // A video that waits for a click: no still, only its placeholder.
    let clip = imgs.iter().find(|i| i.clip).expect("a video");
    assert_eq!(clip.kind, "video");
    assert!(!clip.media.thumb && !clip.media.full);
    // An album of six or more.
    let album = rows
        .iter()
        .flat_map(|(_, r)| r.blocks.iter())
        .find_map(|b| match b {
            Block::Album {
                items, rows, total, ..
            } if items.len() >= 6 => Some((items.len(), rows.len(), *total)),
            _ => None,
        })
        .expect("an album of six or more");
    assert_eq!(album.0 as u32, album.2);
    assert!(album.1 >= 1);
    // The rows index the tiles: none points past them, and together they cover the shown ones.
    for b in rows.iter().flat_map(|(_, r)| r.blocks.iter()) {
        if let Block::Album { items, rows, .. } = b {
            assert!(
                rows.iter()
                    .all(|r| (r.first + r.count) as usize <= items.len())
            );
            let covered: u32 = rows.iter().map(|r| r.count).sum();
            assert_eq!(
                covered as usize,
                items.len().min(5),
                "the first tiles are in rows"
            );
        }
    }
    // The type the sender stated is carried, never decided: a picture type here.
    assert!(imgs.iter().any(|i| i.stated_media));
    // A file, a voice note, and the gone and not-downloaded states.
    let files: Vec<&dto::FileItem> = rows
        .iter()
        .flat_map(|(_, r)| r.blocks.iter())
        .filter_map(|b| match b {
            Block::File(f) => Some(f),
            _ => None,
        })
        .collect();
    assert!(files.iter().any(|f| f.kind == "file" && !f.name.is_empty()));
    assert!(files.iter().any(|f| f.voice && f.kind == "voice"));
    let states: Vec<&str> = imgs
        .iter()
        .map(|i| i.state.as_str())
        .chain(files.iter().map(|f| f.state.as_str()))
        .collect();
    assert!(states.contains(&"expired"), "{states:?}");
    assert!(states.contains(&"remote"), "{states:?}");
    // An expired attachment says so in words.
    let gone = imgs
        .iter()
        .find(|i| i.state == "expired")
        .map(|i| i.note.clone())
        .or_else(|| {
            files
                .iter()
                .find(|f| f.state == "expired")
                .map(|f| f.note.clone())
        })
        .expect("an expired one");
    assert!(!gone.is_empty());
}

#[test]
fn media_thumb_gives_pictures_within_the_edge_and_a_sticker_its_own_bytes() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let imgs = images(&rows);
    let photo = imgs
        .iter()
        .find(|i| i.kind == "image" && !i.sticker && i.media.thumb && i.media.full)
        .expect("a picture");
    for variant in ["thumb", "full"] {
        for edge in [48u32, 120, 100_000] {
            let t = thumb(&mut c, photo.media.attachment, variant, edge).expect("a picture");
            let bytes = picture_bytes(&t);
            let info = kourier_media::probe(&bytes).expect("a picture");
            assert!(
                matches!(t.mime.as_str(), "image/jpeg" | "image/png"),
                "{}",
                t.mime
            );
            assert_eq!(info.mime, t.mime, "the mime is the bytes'");
            assert_eq!((info.width, info.height), (t.width, t.height));
            let cap = edge.min(kourier_media::MAX_PREVIEW_EDGE);
            assert!(
                t.width.max(t.height) <= cap,
                "{variant} {edge}: {}x{}",
                t.width,
                t.height
            );
            assert!(bytes.len() <= kourier_media::MAX_PREVIEW_BYTES);
        }
    }
    // A GIF sticker is its own GIF bytes (it animates); a still WebP sticker (animated by the
    // view model's rule) is re-encoded, never passed on raw.
    let stickers: Vec<&dto::ImageItem> = imgs
        .iter()
        .filter(|i| i.sticker && i.animated && i.media.thumb)
        .collect();
    assert!(!stickers.is_empty(), "a sticker that plays");
    let mut gifs = 0;
    for st in stickers {
        let t = thumb(&mut c, st.media.attachment, "thumb", 256).expect("the sticker");
        let bytes = picture_bytes(&t);
        if t.mime == "image/gif" {
            assert!(bytes.starts_with(b"GIF8"));
            gifs += 1;
        } else {
            assert!(matches!(
                t.mime.as_str(),
                "image/png" | "image/jpeg" | "image/webp"
            ));
        }
    }
    assert!(gifs >= 1, "the GIF sticker answers its own bytes");
    // A still sticker or picture the core derived a thumbnail for answers as a still too.
    let blur = thumb(
        &mut c,
        imgs.iter().find(|i| i.clip).unwrap().media.attachment,
        "blurhash",
        32,
    );
    let blur = blur.expect("the video's blurhash");
    assert_eq!(blur.mime, "image/png");
    assert!(blur.width.max(blur.height) <= 32);
}

#[test]
fn a_remote_attachment_has_a_blurhash_but_no_picture_and_unknown_ids_are_not_found() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let imgs = images(&rows);
    let remote = imgs
        .iter()
        .find(|i| i.state == "remote" && i.media.blurhash)
        .expect("a remote picture with a blurhash");
    assert!(!remote.media.thumb && !remote.media.full);
    for variant in ["thumb", "full"] {
        let e = thumb(&mut c, remote.media.attachment, variant, 200).unwrap_err();
        assert_eq!(e.0, error::NOT_FOUND, "{variant}");
    }
    let t = thumb(&mut c, remote.media.attachment, "blurhash", 200).expect("a blurhash");
    assert_eq!(t.mime, "image/png");
    assert!(t.width.max(t.height) <= 32);
    for variant in ["thumb", "full", "blurhash"] {
        let e = thumb(&mut c, 987_654_321, variant, 100).unwrap_err();
        assert_eq!(e.0, error::NOT_FOUND, "{variant}");
    }
    // A bad variant is a parameter error.
    let e = c
        .call(
            method::MEDIA_THUMB,
            json!({ "attachment": 1, "variant": "huge", "edge": 100 }),
        )
        .unwrap_err();
    assert_eq!(e.0, rpc::code::INVALID_PARAMS);
}

#[test]
fn media_thumb_needs_hello_and_a_burst_is_answered_in_full() {
    let (engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let photo = images(&rows)
        .into_iter()
        .find(|i| i.kind == "image" && i.media.thumb)
        .expect("a picture");
    let mut other = engine.client();
    let e = other
        .call(
            method::MEDIA_THUMB,
            json!({ "attachment": 1, "variant": "thumb", "edge": 10 }),
        )
        .unwrap_err();
    assert_eq!(e.0, error::NO_HELLO);
    // 40 requests at once: two workers answer each of them, none is lost or crossed.
    let ids: Vec<u64> = (0..40u64)
        .map(|n| {
            c.id += 1;
            let id = c.id;
            let edge = 16 + n;
            c.send_body(&rpc::request(
                id,
                method::MEDIA_THUMB,
                &json!({ "attachment": photo.media.attachment, "variant": "thumb", "edge": edge }),
            ));
            id
        })
        .collect();
    let mut seen = std::collections::HashMap::new();
    let until = Instant::now() + WAIT;
    while seen.len() < ids.len() {
        let body = c.read_body(until).expect("an answer");
        let v: Value = serde_json::from_slice(&body).expect("JSON");
        if let Some(id) = v["id"].as_u64() {
            let t: dto::ThumbResult = serde_json::from_value(v["result"].clone()).expect("a thumb");
            seen.insert(id, t);
        }
    }
    for (n, id) in ids.iter().enumerate() {
        let t = &seen[id];
        assert!(t.width.max(t.height) <= 16 + n as u32, "answer {n} crossed");
    }
}

#[test]
fn media_facts_names_a_file_and_chat_media_pages() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let (chat, file) = rows
        .iter()
        .find_map(|(chat, r)| {
            r.blocks.iter().find_map(|b| match b {
                Block::File(f) if f.kind == "file" && f.save => Some((*chat, f.clone())),
                _ => None,
            })
        })
        .expect("a saveable file");
    let facts: dto::FactsResult = serde_json::from_value(c.ok(
        method::MEDIA_FACTS,
        json!({ "attachment": file.attachment }),
    ))
    .expect("facts");
    assert!(
        !facts.name.is_empty() && !facts.name.contains('/'),
        "{facts:?}"
    );
    assert!(
        facts.size.is_some_and(|n| n > 0),
        "the plaintext size is answered: {facts:?}"
    );
    let e = c
        .call(method::MEDIA_FACTS, json!({ "attachment": 987_654_321 }))
        .unwrap_err();
    assert_eq!(e.0, error::NOT_FOUND);
    // Asks for a file and for a gone attachment in flight together: the core answers its
    // queries in any order, and each answer goes to its own request.
    for _ in 0..8 {
        let mut ids = Vec::new();
        for att in [file.attachment, 987_654_321, file.attachment, 987_654_322] {
            c.id += 1;
            ids.push((c.id, att));
            let body = rpc::request(c.id, method::MEDIA_FACTS, &json!({ "attachment": att }));
            c.send_body(&body);
        }
        let mut got = std::collections::HashMap::new();
        let until = Instant::now() + WAIT;
        while got.len() < ids.len() {
            let body = c.read_body(until).expect("an answer to every ask");
            let v: Value = serde_json::from_slice(&body).expect("JSON");
            if let Some(id) = v.get("id").and_then(Value::as_u64) {
                got.insert(id, v);
            }
        }
        for (id, att) in ids {
            let v = &got[&id];
            if att == file.attachment {
                assert!(v.get("error").is_none(), "{v}");
                assert_eq!(v["result"]["name"].as_str(), Some(facts.name.as_str()));
            } else {
                assert_eq!(
                    v["error"]["code"].as_i64(),
                    Some(i64::from(error::NOT_FOUND)),
                    "{v}"
                );
            }
        }
    }

    // The chat with the pictures: pages of two, newest first, joined by the cursor.
    let (pics_chat, _) = rows
        .iter()
        .find(|(_, r)| r.blocks.iter().any(|b| matches!(b, Block::Album { .. })))
        .expect("a chat with an album");
    let page = |c: &mut Client, before: Value, kind: &str, limit: u32| -> dto::ChatMediaResult {
        serde_json::from_value(c.ok(
            method::CHAT_MEDIA,
            json!({ "chat": pics_chat, "kind": kind, "before": before, "limit": limit }),
        ))
        .expect("a page")
    };
    let first = page(&mut c, Value::Null, "visual", 2);
    assert_eq!(first.items.len(), 2);
    assert!(first.more);
    let last = first.items.last().unwrap();
    let second = page(
        &mut c,
        json!({ "sortKey": last.sort_key, "message": last.message, "idx": last.idx }),
        "visual",
        2,
    );
    assert!(!second.items.is_empty());
    assert!(
        first
            .items
            .iter()
            .all(|a| second.items.iter().all(|b| a.attachment != b.attachment)),
        "pages do not overlap"
    );
    assert!(
        first
            .items
            .iter()
            .all(|i| matches!(i.kind.as_str(), "image" | "gif" | "video"))
    );
    // idx null starts AT the message's first attachment: the page's first item is that
    // message's (a dropped cursor would start at the newest message of the chat).
    let everything = page(&mut c, Value::Null, "visual", 1000);
    let newest_message = everything.items[0].message;
    let old = everything
        .items
        .iter()
        .find(|i| i.message != newest_message)
        .expect("the fixture's pictures are in more than one message");
    let at = page(
        &mut c,
        json!({ "sortKey": old.sort_key, "message": old.message, "idx": null }),
        "visual",
        1000,
    );
    assert_eq!(at.items[0].message, old.message);
    assert!(
        at.items.len() < everything.items.len(),
        "the newer messages are not on the page"
    );
    let first_of_old = everything
        .items
        .iter()
        .filter(|i| i.message == old.message)
        .map(|i| i.idx)
        .min();
    assert!(
        at.items
            .iter()
            .any(|i| i.message == old.message && Some(i.idx) == first_of_old),
        "the whole message is on the page"
    );
    // A huge limit is held, files are another kind, and a chat with files lists them.
    let files = serde_json::from_value::<dto::ChatMediaResult>(c.ok(
        method::CHAT_MEDIA,
        json!({ "chat": chat, "kind": "files", "limit": 1_000_000 }),
    ))
    .expect("files");
    assert!(
        files
            .items
            .iter()
            .all(|i| matches!(i.kind.as_str(), "file" | "audio"))
    );
    assert!(files.items.len() <= 200);
}

// ---- X4a part 2b: media.open / close / download / save, message.cancel

/// A picture that is here (the first `image` with a file), by its attachment id.
fn local_picture(rows: &[(i64, dto::MessageRow)]) -> i64 {
    images(rows)
        .iter()
        .find(|i| i.kind == "image" && !i.sticker && i.media.full)
        .expect("a local picture")
        .media
        .attachment
}

fn open_copy(c: &mut Client, attachment: i64) -> Result<dto::OpenResult, (i32, String)> {
    c.call(method::MEDIA_OPEN, json!({ "attachment": attachment }))
        .map(|v| serde_json::from_value(v).expect("an open result"))
}

/// Waits until `path` is gone (the core deletes a copy after the last close, off its caller).
fn gone_within(path: &str, d: Duration) -> bool {
    let until = Instant::now() + d;
    while Instant::now() < until {
        if !Path::new(path).exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !Path::new(path).exists()
}

#[test]
fn media_open_gives_a_copy_inside_the_media_dir_and_close_removes_it() {
    let (engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let dir = c.hello().media_dir;
    assert!(!dir.is_empty() && Path::new(&dir).is_absolute());
    let photo = local_picture(&rows);
    let opened = open_copy(&mut c, photo).expect("a copy");
    assert!(
        Path::new(&opened.path).starts_with(&dir),
        "a copy lies inside the media dir"
    );
    // The type comes from the bytes of the copy.
    let bytes = std::fs::read(&opened.path).expect("the copy is there");
    assert_eq!(opened.size, bytes.len() as u64);
    assert_eq!(
        opened.mime,
        kourier_media::sniff_mime(&bytes).unwrap_or("application/octet-stream")
    );
    assert!(opened.mime.starts_with("image/"), "{}", opened.mime);
    // A file that is not here, and an attachment nobody knows.
    let remote = images(&rows)
        .into_iter()
        .find(|i| i.state == "remote")
        .expect("a remote attachment");
    assert_eq!(
        open_copy(&mut c, remote.media.attachment).unwrap_err().0,
        error::NOT_FOUND
    );
    assert_eq!(
        open_copy(&mut c, 987_654_321).unwrap_err().0,
        error::NOT_FOUND
    );
    // The copy goes with its close, once.
    c.ok(method::MEDIA_CLOSE, json!({ "attachment": photo }));
    assert!(gone_within(&opened.path, Duration::from_secs(20)), "closed");
    let e = c
        .call(method::MEDIA_CLOSE, json!({ "attachment": photo }))
        .unwrap_err();
    assert_eq!(e.0, error::NOT_FOUND);
    drop(engine);
}

#[test]
fn a_client_that_leaves_has_its_copies_closed() {
    let (engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let photo = local_picture(&rows);
    let mut other = engine.client();
    other.hello();
    let opened = open_copy(&mut other, photo).expect("a copy");
    assert!(Path::new(&opened.path).exists());
    drop(other);
    assert!(
        gone_within(&opened.path, Duration::from_secs(20)),
        "the copy of a client that left is closed"
    );
    // The engine and the other client go on.
    assert!(open_copy(&mut c, photo).is_ok());
}

#[test]
fn two_clients_open_one_attachment_and_closing_one_keeps_the_other_copy() {
    let (engine, mut a, mut m) = media_engine();
    let rows = all_media_rows(&mut a, &mut m);
    let photo = local_picture(&rows);
    let mut b = engine.client();
    b.hello();
    let from_a = open_copy(&mut a, photo).expect("a's copy");
    let from_b = open_copy(&mut b, photo).expect("b's copy");
    assert_eq!(from_a.path, from_b.path, "the core keeps one file for both");
    assert_eq!(from_a.mime, from_b.mime);
    // a closes: b's copy stays, however long we look.
    a.ok(method::MEDIA_CLOSE, json!({ "attachment": photo }));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(Path::new(&from_b.path).exists(), "b still holds the copy");
    // a holds nothing now; b's close is the last one.
    assert_eq!(
        a.call(method::MEDIA_CLOSE, json!({ "attachment": photo }))
            .unwrap_err()
            .0,
        error::NOT_FOUND
    );
    b.ok(method::MEDIA_CLOSE, json!({ "attachment": photo }));
    assert!(gone_within(&from_b.path, Duration::from_secs(20)));
}

#[test]
fn media_save_writes_the_file_and_refuses_a_taken_or_bad_name() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let file = rows
        .iter()
        .flat_map(|(_, r)| r.blocks.iter())
        .find_map(|b| match b {
            Block::File(f) if f.kind == "file" && f.save => Some(f.attachment),
            _ => None,
        })
        .expect("a saveable file");
    let tmp = tempfile::tempdir().expect("a folder");
    let dir = tmp.path().to_string_lossy().into_owned();
    let save = |c: &mut Client, d: &str, name: &str, replace: bool| {
        c.call(
            method::MEDIA_SAVE,
            json!({ "attachment": file, "dir": d, "name": name, "replace": replace }),
        )
    };
    // The profile's own folders are no place for a saved file (the database and the open
    // copies live there), whatever the name or `replace`: nothing is written.
    let media = c.hello().media_dir;
    for own in [media.clone(), format!("{media}/sub/..")] {
        let e = save(&mut c, &own, "core.db", true).unwrap_err();
        assert_eq!(e.0, rpc::code::INVALID_PARAMS, "{e:?}");
    }
    if let Some(runtime) = Path::new(&media).parent() {
        let e = save(&mut c, &runtime.to_string_lossy(), "x", true).unwrap_err();
        assert_eq!(e.0, rpc::code::INVALID_PARAMS, "{e:?}");
    }
    let done: dto::SaveResult =
        serde_json::from_value(save(&mut c, &dir, "saved.bin", false).expect("saved"))
            .expect("a save result");
    let on_disk = std::fs::metadata(tmp.path().join("saved.bin")).expect("the file");
    assert!(done.bytes > 0 && on_disk.len() == done.bytes);
    // A taken name is "exists" unless replace is set; the file is not touched by the refusal.
    assert_eq!(
        save(&mut c, &dir, "saved.bin", false).unwrap_err().0,
        error::EXISTS
    );
    assert!(save(&mut c, &dir, "saved.bin", true).is_ok());
    // A name must be one component; the folder absolute.
    for bad in ["a/b", "..", ".", "", "x\u{0}y", "/etc/passwd"] {
        let e = save(&mut c, &dir, bad, false).unwrap_err();
        assert_eq!(e.0, rpc::code::INVALID_PARAMS, "name {bad:?}");
    }
    assert_eq!(
        save(&mut c, "relative/dir", "n", false).unwrap_err().0,
        rpc::code::INVALID_PARAMS
    );
    assert_eq!(
        save(&mut c, "", "n", false).unwrap_err().0,
        rpc::code::INVALID_PARAMS
    );
    assert!(!tmp.path().join("a").exists() && !tmp.path().join("n").exists());
    // A folder that is not there, and an attachment that is not.
    let nowhere = tmp.path().join("nowhere").to_string_lossy().into_owned();
    assert_eq!(
        save(&mut c, &nowhere, "n", false).unwrap_err().0,
        error::SAVE_FAILED
    );
    let e = c
        .call(
            method::MEDIA_SAVE,
            json!({ "attachment": 987_654_321, "dir": dir, "name": "g", "replace": false }),
        )
        .unwrap_err();
    assert_eq!(e.0, error::NOT_FOUND);
    // Exactly the one file was written.
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn media_download_changes_the_state_of_a_remote_row_and_cancel_answers() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let remote = images(&rows)
        .into_iter()
        .find(|i| i.state == "remote")
        .expect("a remote attachment")
        .media
        .attachment;
    c.ok(method::MEDIA_DOWNLOAD, json!({ "attachment": remote }));
    // The row's state or progress changes in a chat.diff.
    let state_of = |m: &Mirror| {
        let all: Vec<(i64, dto::MessageRow)> = m
            .open
            .iter()
            .flat_map(|(chat, rows)| rows.iter().cloned().map(|r| (*chat, r)))
            .collect();
        images(&all)
            .into_iter()
            .find(|i| i.media.attachment == remote)
            .map(|i| (i.state, i.progress))
    };
    let before = state_of(&m).expect("the row");
    assert_eq!(before.0, "remote");
    let until = Instant::now() + WAIT;
    loop {
        let now = state_of(&m).expect("the row stays");
        if now != before {
            break;
        }
        let Some((n, p)) = c.next_note(until) else {
            panic!("the row did not change after media.download: {now:?}");
        };
        m.apply(&n, &p);
    }
    // message.cancel answers (the core says nothing of a message that is not uploading).
    c.ok(method::MESSAGE_CANCEL, json!({ "message": 987_654_321 }));
    assert_eq!(
        c.call(method::MESSAGE_CANCEL, json!({})).unwrap_err().0,
        rpc::code::INVALID_PARAMS
    );
}

#[test]
fn the_action_methods_need_hello() {
    let engine = Engine::start(&["--fixture-media"]);
    let mut c = engine.client();
    for (name, p) in [
        (method::MEDIA_OPEN, json!({ "attachment": 1 })),
        (method::MEDIA_CLOSE, json!({ "attachment": 1 })),
        (method::MEDIA_DOWNLOAD, json!({ "attachment": 1 })),
        (
            method::MEDIA_SAVE,
            json!({ "attachment": 1, "dir": "/tmp", "name": "n", "replace": false }),
        ),
        (method::MESSAGE_CANCEL, json!({ "message": 1 })),
    ] {
        assert_eq!(c.call(name, p).unwrap_err().0, error::NO_HELLO, "{name}");
    }
}

// ---- X4d: WhatsApp's warning, the restart on the same socket, the fake's WhatsApp link

/// A development secret the restart must not hand on (`kourier_app::restart`'s `SECRETS`).
const TAIL_ENV: &str = "KOURIER_DEV_EXPECT_NUMBER_TAIL";
/// Synthetic digits, nobody's number; no other value of these tests holds them.
const TAIL: &str = "583920174";
/// The number typed at the fake's pair-code step: synthetic (555-01xx is a fictional range).
const PAIR_NUMBER: &str = "+15550123987";

fn environ_of(pid: u32) -> Vec<u8> {
    std::fs::read(format!("/proc/{pid}/environ")).expect("the engine's environment")
}

fn holds(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// The fixture profiles below `dir` (a fixture's temporary home, `kourier-fixture-*`).
fn fixture_homes(dir: &Path) -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("the test's directory")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("kourier-fixture-"))
        })
        .collect();
    homes.sort();
    homes
}

/// The first file named `name` below `dir`.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

/// The process on the other end of a socket.
fn peer_pid(s: &UnixStream) -> i32 {
    use std::os::fd::AsRawFd;
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for the call and sized for SO_PEERCRED.
    let rc = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    assert_eq!(rc, 0, "SO_PEERCRED");
    cred.pid
}

fn network_row<'a>(h: &'a dto::HelloResult, network: &str) -> &'a dto::LinkNetwork {
    h.networks
        .iter()
        .find(|n| n.network == network)
        .unwrap_or_else(|| panic!("{network} is offered: {:?}", h.networks))
}

fn accept(c: &mut Client, network: &str) -> Result<dto::LoginAcceptResult, (i32, String)> {
    c.call(method::LOGIN_ACCEPT, json!({ "network": network }))
        .map(|v| serde_json::from_value(v).expect("an accept result"))
}

/// The reason of the `engine.closing` a client gets.
fn closing_reason(c: &mut Client) -> String {
    c.wait("engine.closing", |m, p| {
        (m == method::ENGINE_CLOSING).then(|| {
            serde_json::from_value::<dto::EngineClosing>(p.clone())
                .expect("engine.closing")
                .reason
        })
    })
}

/// The number of WhatsApp accounts an `accounts.changed` lists (`None` for another note).
fn whatsapp_count(name: &str, p: &Value) -> Option<usize> {
    (name == method::ACCOUNTS_CHANGED).then(|| {
        serde_json::from_value::<dto::AccountsChanged>(p.clone())
            .expect("accounts.changed")
            .accounts
            .iter()
            .filter(|a| a.network == "WhatsApp")
            .count()
    })
}

/// The kinds of attachment a chat's rows show.
fn media_kinds(rows: &[dto::MessageRow]) -> BTreeSet<&'static str> {
    rows.iter()
        .flat_map(|r| r.blocks.iter())
        .filter_map(|b| match b {
            Block::Image(_) => Some("picture"),
            Block::Album { .. } => Some("album"),
            Block::File(f) if f.voice => Some("voice"),
            Block::File(_) => Some("file"),
            _ => None,
        })
        .collect()
}

/// X4d, the whole walk on one socket: the plain fixture lists WhatsApp OFF (with its words) and
/// never Telegram or Threema; `login.start` on WhatsApp answers its warning (`risk`, "Turn On and
/// Restart") and starts nothing; `login.accept` is refused without that warning, from another
/// client, and while another client links; accepted, every client gets `engine.closing` with
/// `restart` and the process replaces itself: a client that connects in the gap is refused, a
/// second engine started then exits 3, and the same PID serves the same path again (stdout
/// closed by then: its ready line is no failure) with WhatsApp ON, a new temporary profile (the
/// old one is gone), `networks-on` and no `pending-link`, and without the development secret in
/// its environment. There the warning says "Continue", `login.accept` gives the QR page, the
/// page's other way is the pair code (the phone number, then the code), and the QR link ends
/// with a WhatsApp account whose chat holds avatars, a picture, an album, a file and a voice note.
#[test]
fn accepting_whatsapps_warning_restarts_the_engine_on_its_socket_and_links_whatsapp() {
    let dir = short_tmp();
    let sock = dir.path().join("run").join("e.sock");
    let err_log = dir.path().join("engine.err");
    let mut child = command(dir.path(), &sock, &[])
        .env(TAIL_ENV, TAIL)
        .stderr(std::fs::File::create(&err_log).expect("the engine's log"))
        .spawn()
        .expect("the engine starts");
    let pid = child.id();
    // As the extension does: stdout is read until the ready line, then the pipe is closed.
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let ready = BufReader::new(out)
            .lines()
            .map_while(Result::ok)
            .any(|l| l.starts_with("kourier-engine: ready"));
        let _ = tx.send(ready);
        // The reader (and the pipe's last read end) goes here.
    });
    let mut engine = Engine {
        child,
        sock: sock.clone(),
        _dir: dir,
    };
    assert_eq!(
        rx.recv_timeout(START),
        Ok(true),
        "the engine did not say ready"
    );
    let home = engine._dir.path().to_path_buf();
    assert!(
        holds(&environ_of(pid), TAIL),
        "the control: the secret is in the first engine's environment"
    );
    let first_homes = fixture_homes(&home);
    assert_eq!(first_homes.len(), 1, "one fixture profile: {first_homes:?}");

    let mut a = engine.client();
    let hello = a.hello();
    let whatsapp = network_row(&hello, "WhatsApp");
    assert!(
        !whatsapp.on && whatsapp.experimental && whatsapp.asks_first,
        "{whatsapp:?}"
    );
    assert_eq!(whatsapp.description, "Off · experimental");
    assert!(!whatsapp.name.is_empty());
    let fake = network_row(&hello, "Fake");
    assert!(fake.on && !fake.asks_first, "{fake:?}");
    for kept_out in ["Telegram", "Threema", "Signal"] {
        assert!(
            !hello.networks.iter().any(|n| n.network == kept_out),
            "{kept_out} is not offered here: {:?}",
            hello.networks
        );
    }
    let mut b = engine.client();
    b.hello();

    // The gates: no accept without the warning, none for a network kept out.
    let refused = accept(&mut a, "WhatsApp");
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.0),
        Err(error::UNAVAILABLE),
        "no warning was shown"
    );
    for kept_out in ["Telegram", "Threema"] {
        let refused = a.call(method::LOGIN_START, json!({ "network": kept_out }));
        assert_eq!(
            refused.map_err(|e| e.0),
            Err(error::UNAVAILABLE),
            "{kept_out}"
        );
        let refused = accept(&mut a, kept_out);
        assert_eq!(
            refused.map(|_| ()).map_err(|e| e.0),
            Err(error::UNAVAILABLE),
            "{kept_out}"
        );
    }

    let risk = login_start(&mut a, "WhatsApp");
    assert_eq!((risk.kind.as_str(), risk.step.as_str()), ("risk", "risk"));
    assert_eq!(risk.network, "WhatsApp");
    assert!(
        !risk.title.is_empty()
            && !risk.paragraphs.is_empty()
            && !risk.confirm.is_empty()
            && !risk.cancel.is_empty()
            && !risk.accept_hint.is_empty(),
        "the warning has its words: {risk:?}"
    );
    assert_eq!(risk.accept, "Turn On and Restart");
    assert!(!risk.restart_note.is_empty(), "the restart is said");
    assert!(risk.qr.is_empty() && risk.fields.is_empty());
    let seen = drain_notes(&mut a);
    assert!(
        !seen.iter().any(|n| n == method::LOGIN_VIEW),
        "the warning starts no link: {seen:?}"
    );
    // Another client was shown no warning; and while it links, the accept waits its turn.
    let refused = accept(&mut b, "WhatsApp");
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.0),
        Err(error::UNAVAILABLE),
        "only the window that was warned accepts"
    );
    let other = login_start(&mut b, "Fake");
    assert_ne!(other.kind, "risk", "the fake links without a warning");
    let busy = accept(&mut a, "WhatsApp");
    assert_eq!(
        busy.map(|_| ()).map_err(|e| e.0),
        Err(error::LOGIN_BUSY),
        "a restart would end another window's link"
    );
    // The other way is the linker's alone (b links, a does not).
    let not_linker = a.call(method::LOGIN_SWITCH_FLOW, json!({ "flow": "pair-code" }));
    assert_eq!(
        not_linker.map_err(|e| e.0),
        Err(error::LOGIN_BUSY),
        "only the linker switches the way"
    );
    b.ok(method::LOGIN_CANCEL, json!({}));

    let accepted = accept(&mut a, "WhatsApp").expect("the warning is accepted");
    assert!(
        accepted.restarting && accepted.view.is_none(),
        "{accepted:?}"
    );
    assert_eq!(closing_reason(&mut a), "restart");
    let bye_at = Instant::now();
    assert_eq!(closing_reason(&mut b), "restart");

    // The gap: a second engine loses, a client is refused until the new engine listens.
    let second_dir = short_tmp();
    let second_sock = sock.clone();
    let second = std::thread::spawn(move || {
        command(second_dir.path(), &second_sock, &[])
            .stdout(Stdio::null())
            .status()
            .expect("a second engine runs")
    });
    let until = Instant::now() + START;
    let mut refusals = 0u32;
    let stream = loop {
        match UnixStream::connect(&sock) {
            Ok(s) => break s,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                refusals += 1;
                assert!(Instant::now() < until, "no engine came back on the socket");
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("connect in the gap: {e}"),
        }
    };
    assert!(refusals > 0, "a client in the gap is refused");
    let status = second.join().expect("the second engine's thread");
    assert_eq!(status.code(), Some(3), "a second engine in the gap exits 3");
    assert_eq!(
        peer_pid(&stream),
        i32::try_from(pid).expect("a pid"),
        "the same process serves the socket again"
    );
    let mut c = Client::on(stream);
    // The new engine seeds its fixture before it answers.
    let hello: dto::HelloResult = serde_json::from_value(
        c.call_within(
            method::HELLO,
            json!({ "client": "test", "protocol": kourier_wire::PROTOCOL }),
            START,
        )
        .expect("the new engine answers"),
    )
    .expect("a hello result");
    // The client's reattach waits 30 s (kourier-vscode `reattach.ts`): the gap, from the bye to
    // the first answered hello, stays well under it.
    let gap = bye_at.elapsed();
    eprintln!("restart gap (bye to the first answered hello): {gap:?}");
    assert!(gap < Duration::from_secs(20), "the restart took {gap:?}");
    assert!(
        engine.exit_within(Duration::ZERO).is_none(),
        "the first process still runs (stdout closed: the ready line did not end it)"
    );
    // The new process took the old one's lock over (the kept descriptor), it did not open it
    // afresh: the engine says so in its log.
    let log = std::fs::read_to_string(&err_log).expect("the engine's log");
    assert!(
        log.contains("the restart's lock is taken over"),
        "the lock came across the exec: {log}"
    );
    // Its descriptors: the lock once, nothing of the old profile, nothing deleted.
    let targets: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .expect("the engine's descriptors")
        .filter_map(Result::ok)
        .filter_map(|e| std::fs::read_link(e.path()).ok())
        .map(|t| t.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        targets
            .iter()
            .filter(|t| t.ends_with("e.sock.lock"))
            .count(),
        1,
        "one lock descriptor: {targets:?}"
    );
    let old_home = first_homes[0].to_string_lossy().into_owned();
    assert!(
        !targets.iter().any(|t| t.starts_with(&old_home)),
        "nothing of the old profile stays open: {targets:?}"
    );
    assert!(
        !targets.iter().any(|t| t.ends_with(" (deleted)")),
        "nothing deleted stays open: {targets:?}"
    );
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).expect("cmdline");
    assert!(
        holds(&cmdline, "--fixture-whatsapp-on"),
        "the restarted fixture has WhatsApp on"
    );
    let whatsapp = network_row(&hello, "WhatsApp");
    assert!(
        whatsapp.on && whatsapp.experimental && whatsapp.asks_first,
        "{whatsapp:?}"
    );
    assert_ne!(whatsapp.description, "Off · experimental");
    assert!(!whatsapp.description.is_empty());
    // (`hello`'s accounts are what the hub has read so far: right after a start the list may
    // still be empty, so only "no WhatsApp account" is asserted, not a count.)
    assert!(
        !hello
            .accounts
            .iter()
            .any(|a| a.network.eq_ignore_ascii_case("whatsapp")),
        "no WhatsApp account yet"
    );

    // The old profile went before the exec; the new one turns WhatsApp on and asks for no link.
    let environ = environ_of(pid);
    assert!(
        !holds(&environ, TAIL),
        "the secret did not reach the new engine"
    );
    assert!(
        holds(&environ, "KOURIER_DEV_KEYRING="),
        "the control: the rest of the environment stays"
    );
    assert!(
        !first_homes[0].exists(),
        "the old temporary profile is gone"
    );
    let homes = fixture_homes(&home);
    assert_eq!(homes.len(), 1, "one fixture profile: {homes:?}");
    let prefs = find_file(&homes[0], "kourier.toml").expect("the new profile's preferences");
    let prefs = std::fs::read_to_string(prefs).expect("kourier.toml");
    // `networks-on = ["WhatsApp"]` (the file names a network by its display key).
    assert!(
        prefs
            .lines()
            .any(|l| l.starts_with("networks-on") && l.to_lowercase().contains("whatsapp")),
        "{prefs}"
    );
    assert!(!prefs.contains("pending-link"), "{prefs}");

    // Now on: the warning goes on with "Continue", and the link starts (its QR page).
    let risk = login_start(&mut c, "WhatsApp");
    assert_eq!(risk.kind, "risk");
    assert_eq!(risk.accept, "Continue");
    assert!(risk.restart_note.is_empty());
    let accepted = accept(&mut c, "WhatsApp").expect("accepted");
    assert!(!accepted.restarting);
    assert!(accepted.view.is_some(), "the link's first page");
    let qr = wait_page(&mut c, accepted.view, "qr");
    assert!(!qr.qr.is_empty(), "the QR page carries its code");
    assert_eq!(qr.other_flow, "pair-code");
    assert!(!qr.other_flow_label.is_empty());
    let again = accept(&mut c, "WhatsApp");
    assert_eq!(
        again.map(|_| ()).map_err(|e| e.0),
        Err(error::UNAVAILABLE),
        "an accept goes with one warning"
    );
    // The other way: the phone number, then the code the phone types.
    let wrong_way = c.call(method::LOGIN_SWITCH_FLOW, json!({ "flow": "nonesuch" }));
    assert_eq!(wrong_way.map_err(|e| e.0), Err(error::UNAVAILABLE));
    let switched: dto::LoginView =
        serde_json::from_value(c.ok(method::LOGIN_SWITCH_FLOW, json!({ "flow": "pair-code" })))
            .expect("a link page");
    let phone = wait_page(&mut c, Some(switched), "input");
    assert!(
        phone.fields.iter().any(|f| f.id == "phone"),
        "the number is asked: {phone:?}"
    );
    c.ok(
        method::LOGIN_SUBMIT,
        json!({ "values": [{ "id": "phone", "value": PAIR_NUMBER }] }),
    );
    let code = wait_page(&mut c, None, "code");
    let shown: String = code
        .code
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    assert_eq!(shown, "ABCD1234");
    c.ok(method::LOGIN_CANCEL, json!({}));

    // The QR way to the end: done, null, the WhatsApp account and its chat with media. The
    // list is mirrored from here on (every note below goes through `m`).
    let mut m = Mirror::default();
    m.subscribe(&mut c);
    let risk = login_start(&mut c, "WhatsApp");
    assert_eq!(risk.kind, "risk");
    let accepted = accept(&mut c, "WhatsApp").expect("accepted");
    assert!(accepted.view.is_some(), "the link's first page");
    // `accounts.changed` may come before or after the link's last pages: counted wherever.
    let mut whatsapp_accounts = 0;
    let mut qr_shown = accepted.view.is_some_and(|v| v.kind == "qr");
    c.wait("the done page", |name, p| {
        m.apply(name, p);
        whatsapp_accounts = whatsapp_count(name, p).unwrap_or(whatsapp_accounts);
        match login_view_of(name, p) {
            Some(Some(v)) if v.kind == "done" => {
                assert!(qr_shown, "the QR page came before done");
                Some(())
            }
            Some(Some(v)) if v.kind == "qr" => {
                qr_shown = true;
                None
            }
            Some(Some(v)) => {
                assert_ne!(v.kind, "failed", "the link failed: {}", v.error);
                None
            }
            Some(None) => panic!("the link ended before done"),
            None => None,
        }
    });
    c.wait("the end of the link", |name, p| {
        m.apply(name, p);
        whatsapp_accounts = whatsapp_count(name, p).unwrap_or(whatsapp_accounts);
        login_view_of(name, p).map(|v| assert!(v.is_none(), "null follows done"))
    });
    while whatsapp_accounts == 0 {
        whatsapp_accounts = c.wait("the WhatsApp account", |name, p| {
            m.apply(name, p);
            whatsapp_count(name, p)
        });
    }
    assert_eq!(whatsapp_accounts, 1);
    let until = Instant::now() + WAIT;
    let mut opened = BTreeSet::new();
    let media_chat = loop {
        let whatsapp_chats: Vec<i64> = m
            .chats
            .iter()
            .filter(|r| r.network == "WhatsApp")
            .map(|r| r.id)
            .collect();
        for chat in whatsapp_chats {
            if opened.insert(chat) {
                m.open(&mut c, chat);
            }
        }
        let full = opened.iter().copied().find(|chat| {
            let kinds = media_kinds(&m.open[chat]);
            ["picture", "album", "file", "voice"]
                .iter()
                .all(|k| kinds.contains(k))
        });
        if let Some(chat) = full {
            break chat;
        }
        let Some((n, p)) = c.next_note(until) else {
            let kinds: Vec<_> = opened
                .iter()
                .map(|chat| media_kinds(&m.open[chat]))
                .collect();
            panic!("no WhatsApp chat with a picture, an album, a file and a voice note: {kinds:?}");
        };
        m.apply(&n, &p);
    };
    let row = m
        .chats
        .iter()
        .find(|r| r.id == media_chat)
        .expect("the chat's row");
    let key = row.avatar.clone().expect("the chat has an avatar");
    let avatar: dto::AvatarResult =
        serde_json::from_value(c.ok(method::AVATAR_GET, json!({ "key": key }))).expect("avatar");
    assert!(avatar.mime.starts_with("image/"), "{}", avatar.mime);
    assert!(!avatar.data.is_empty());
}

/// L1 (review of X4d, E1): the warning an earlier `login.start` showed is withdrawn by
/// `login.cancel` and by any later `login.start`: `login.accept` goes with the warning shown last.
#[test]
fn a_warning_is_withdrawn_by_cancel_and_by_a_later_start() {
    let engine = Engine::start(&[]);
    let mut a = engine.client();
    a.hello();
    // Warning, then cancel: no accept.
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
    a.ok(method::LOGIN_CANCEL, json!({}));
    let refused = accept(&mut a, "WhatsApp");
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.0),
        Err(error::UNAVAILABLE),
        "a cancel withdraws the warning"
    );
    // Warning, then the fake's link starts (this client links): no accept either.
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
    assert_ne!(login_start(&mut a, "Fake").kind, "risk");
    let refused = accept(&mut a, "WhatsApp");
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.0),
        Err(error::UNAVAILABLE),
        "a later start withdraws the warning"
    );
    a.ok(method::LOGIN_CANCEL, json!({}));
    // The engine still runs on this socket (nothing restarted).
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
}

/// L3: an accept that comes after a stop is refused (or never answered: the hub may stop between
/// the two frames) and the engine stops, it does not restart. The refusal itself is reached only
/// when both frames land in one batch, which no test can force: this pins the invariant, not
/// the line.
#[test]
fn an_accept_after_a_stop_does_not_turn_it_into_a_restart() {
    let mut engine = Engine::start(&[]);
    let mut a = engine.client();
    a.hello();
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
    let (stop_id, accept_id) = (a.id + 1, a.id + 2);
    a.id += 2;
    let mut frames = codec::encode(&rpc::request(stop_id, method::ENGINE_STOP, &json!({})));
    frames.extend(codec::encode(&rpc::request(
        accept_id,
        method::LOGIN_ACCEPT,
        &json!({ "network": "WhatsApp" }),
    )));
    a.s.write_all(&frames).expect("write");
    let until = Instant::now() + WAIT;
    let (mut accept_code, mut reason) = (None, None);
    while let Some(body) = a.read_body(until) {
        let v: Value = serde_json::from_slice(&body).expect("JSON");
        if v.get("id") == Some(&json!(accept_id)) {
            accept_code = Some(v["error"]["code"].as_i64().map(|c| c as i32));
        }
        if v.get("method").and_then(Value::as_str) == Some(method::ENGINE_CLOSING) {
            reason = v["params"]["reason"].as_str().map(str::to_owned);
        }
    }
    // The hub may stop between the two frames (they reach it as separate reads): then the
    // accept gets no answer at all. What must never happen is an answer that restarts.
    assert!(
        matches!(accept_code, None | Some(Some(error::UNAVAILABLE))),
        "the accept of a stopping engine is refused or never answered: {accept_code:?}"
    );
    assert_eq!(reason.as_deref(), Some("stop"));
    let status = engine.exit_within(WAIT).expect("the engine exits");
    assert!(status.success(), "{status:?}");
}

/// L8: a call still in flight when the engine closes is answered (an error) before the bye: six
/// `media.facts` and a `engine.stop` go in one write, so the answers are still on their way
/// when the hub stops.
#[test]
fn calls_in_flight_are_answered_before_the_engine_closes() {
    let (_engine, mut c, mut m) = media_engine();
    let rows = all_media_rows(&mut c, &mut m);
    let file = rows
        .iter()
        .find_map(|(_, r)| {
            r.blocks.iter().find_map(|b| match b {
                Block::File(f) if f.kind == "file" && f.save => Some(f.attachment),
                _ => None,
            })
        })
        .expect("a saveable file");
    let mut frames = Vec::new();
    let mut ids = Vec::new();
    for _ in 0..6 {
        c.id += 1;
        ids.push(c.id);
        frames.extend(codec::encode(&rpc::request(
            c.id,
            method::MEDIA_FACTS,
            &json!({ "attachment": file }),
        )));
    }
    c.id += 1;
    frames.extend(codec::encode(&rpc::request(
        c.id,
        method::ENGINE_STOP,
        &json!({}),
    )));
    c.s.write_all(&frames).expect("write");
    let until = Instant::now() + WAIT;
    let mut answered = BTreeSet::new();
    let mut closing_at = None;
    while let Some(body) = c.read_body(until) {
        let v: Value = serde_json::from_slice(&body).expect("JSON");
        if let Some(id) = v.get("id").and_then(Value::as_u64) {
            assert!(closing_at.is_none(), "an answer after the bye: {v}");
            answered.insert(id);
        }
        if v.get("method").and_then(Value::as_str) == Some(method::ENGINE_CLOSING) {
            closing_at = Some(answered.len());
        }
    }
    assert!(closing_at.is_some(), "the bye came");
    for id in ids {
        assert!(
            answered.contains(&id),
            "call {id} got no answer before the bye"
        );
    }
}

/// X4d fix round, the Qt window's `restartAsking`: while work runs (here a history transfer left
/// in the middle) an accept that would restart does NOT restart; it answers the question
/// (`busy`) and writes nothing, however often it is asked; `force` restarts anyway.
#[test]
fn a_restart_asks_first_while_work_runs_and_force_restarts_anyway() {
    let mut engine = Engine::start(&["--fixture-busy"]);
    let pid = engine.child.id();
    let sock = engine.sock.clone();
    let home = engine._dir.path().to_path_buf();
    let mut a = engine.client();
    a.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut a);
    m.wait_list(&mut a);
    let prefs_of = || {
        fixture_homes(&home)
            .first()
            .and_then(|h| find_file(h, "kourier.toml"))
            .map(|p| std::fs::read_to_string(p).unwrap_or_default())
            .unwrap_or_default()
    };
    let before = prefs_of();
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
    // The backend reports the transfer a moment after the start. Until then a plain accept
    // answers UNAVAILABLE ("not reported yet": a busy fixture never restarts without work) and
    // writes nothing, so it is polled, at most 400 tries 50 ms apart.
    let mut polls = 0;
    let first = loop {
        match accept(&mut a, "WhatsApp") {
            Ok(answer) => break answer,
            Err((_, why)) => {
                polls += 1;
                assert!(polls < 400, "the busy state never showed: {why}");
                assert_eq!(prefs_of(), before, "a poll writes nothing");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    assert!(first.busy.is_some(), "the first answer is the question");
    for _ in 0..2 {
        let answer = accept(&mut a, "WhatsApp").expect("the question is answered");
        assert!(!answer.restarting && answer.view.is_none(), "{answer:?}");
        let busy = answer.busy.expect("the engine asks first");
        assert_eq!(busy.title, "Restart Kourier?");
        assert_eq!(busy.restart, "Restart");
        assert!(
            !busy.question.is_empty() && !busy.cancel.is_empty(),
            "{busy:?}"
        );
        assert_eq!(prefs_of(), before, "nothing is written before the answer");
    }
    assert!(
        !drain_notes(&mut a)
            .iter()
            .any(|n| n == method::ENGINE_CLOSING),
        "the engine did not stop"
    );
    assert!(engine.exit_within(Duration::ZERO).is_none());
    // "Restart": the same call with force.
    let forced: dto::LoginAcceptResult = serde_json::from_value(a.ok(
        method::LOGIN_ACCEPT,
        json!({ "network": "WhatsApp", "force": true }),
    ))
    .expect("an accept result");
    assert!(forced.restarting && forced.busy.is_none(), "{forced:?}");
    assert_eq!(closing_reason(&mut a), "restart");
    let until = Instant::now() + START;
    let stream = loop {
        match UnixStream::connect(&sock) {
            Ok(s) => break s,
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("no engine came back: {e}"),
        }
    };
    assert_eq!(peer_pid(&stream), i32::try_from(pid).expect("a pid"));
    let mut c = Client::on(stream);
    let hello: dto::HelloResult = serde_json::from_value(
        c.call_within(
            method::HELLO,
            json!({ "client": "test", "protocol": kourier_wire::PROTOCOL }),
            START,
        )
        .expect("the new engine answers"),
    )
    .expect("a hello");
    assert!(
        network_row(&hello, "WhatsApp").on,
        "WhatsApp is on after the restart"
    );
}

/// X4d fix 3, L3: a SIGTERM that arrives while a restart drains or shuts down stops the engine
/// instead of exec'ing a new one. The fixture-only hook `KOURIER_FIXTURE_SHUTDOWN_DELAY_MS`
/// holds the shutdown for 3 s after the clients heard `engine.closing`, so the signal lands in it
/// every time.
#[test]
fn a_signal_during_a_restart_stops_the_engine() {
    let dir = short_tmp();
    let sock = dir.path().join("run").join("e.sock");
    let mut cmd = command(dir.path(), &sock, &[]);
    cmd.env("KOURIER_FIXTURE_SHUTDOWN_DELAY_MS", "3000");
    let mut child = cmd.spawn().expect("the engine starts");
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            let _ = tx.send(line);
        }
    });
    let ready = rx.recv_timeout(START).expect("ready");
    assert!(ready.starts_with("kourier-engine: ready"), "{ready}");
    let engine = Engine {
        child,
        sock: sock.clone(),
        _dir: dir,
    };
    let mut engine = engine;
    let pid = engine.child.id();
    let mut a = engine.client();
    a.hello();
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
    let answer = accept(&mut a, "WhatsApp").expect("answered");
    assert!(answer.restarting, "{answer:?}");
    assert_eq!(closing_reason(&mut a), "restart");
    // Inside the held shutdown.
    assert_eq!(
        unsafe { libc::kill(i32::try_from(pid).expect("pid"), libc::SIGTERM) },
        0
    );
    // The 3 s hold plus the stop; an exec'd engine would live on until its idle grace.
    let status = engine
        .exit_within(Duration::from_secs(12))
        .expect("the engine stopped instead of restarting");
    assert!(status.success(), "{status:?}");
    // No new engine on the socket.
    std::thread::sleep(Duration::from_millis(500));
    assert!(UnixStream::connect(&sock).is_err(), "nothing was exec'd");
}

// ---- X4d fix round, E3: the restart of a REAL profile, with no network at all -----------------
//
// The test starts the engine WITHOUT `--fixture` on a temporary home (HOME and the XDG
// directories, `KOURIER_HOME`, the development keyring) with a private `dbus-daemon`, all inside
// `unshare -rn` (an empty network namespace: no interface but a down `lo`, no route): the
// engine can contact nobody. The parent runs this binary again under `unshare`, the child is
// the test that does the work. (The bus runs INSIDE the namespace too: its EXTERNAL
// authentication compares user ids, and inside `unshare -r` every process is root.)

/// Set by the parent for the child that runs inside the namespace.
const REAL_CHILD_ENV: &str = "KOURIER_ENGINE_REAL_RESTART_CHILD";
/// What the whatsapp tests read: a missing `unshare` is a failure when this is `1`.
const REQUIRE_UNSHARE_ENV: &str = "KOURIER_REQUIRE_UNSHARE";

struct PrivateBus {
    child: Child,
    address: String,
}

impl PrivateBus {
    fn start(dir: &Path) -> Self {
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                dir.display()
            ),
        )
        .expect("bus config");
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("bus address");
        let address = line.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        Self { child, address }
    }

    /// The output of a call to the bus daemon itself.
    fn ask(&self, member: &str, arg: Option<&str>) -> String {
        let mut c = Command::new("dbus-send");
        c.arg(format!("--bus={}", self.address))
            .args(["--print-reply", "--dest=org.freedesktop.DBus"])
            .args(["/org/freedesktop/DBus", member]);
        if let Some(a) = arg {
            c.arg(format!("string:{a}"));
        }
        let out = c.output().expect("dbus-send");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// The names of the instances of Kourier on this bus.
    fn kourier_names(&self) -> Vec<String> {
        self.ask("org.freedesktop.DBus.ListNames", None)
            .lines()
            .filter_map(|l| l.trim().strip_prefix("string \""))
            .filter_map(|l| l.strip_suffix('"'))
            .filter(|n| n.starts_with("app.kourier."))
            .map(str::to_owned)
            .collect()
    }

    /// The unique name that owns `name` now.
    fn owner(&self, name: &str) -> Option<String> {
        self.ask("org.freedesktop.DBus.GetNameOwner", Some(name))
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("string \"")?
                    .strip_suffix('"')
                    .map(str::to_owned)
            })
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A real (no `--fixture`) engine on a temporary home and the private bus.
fn real_command(dir: &Path, bus: &PrivateBus, sock: &Path, tail: Option<&str>) -> Command {
    let home = dir.join("home");
    let mut c = Command::new(env!("CARGO_BIN_EXE_kourier-engine"));
    c.arg("--socket")
        .arg(sock)
        .args(["--grace", "600"])
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_RUNTIME_DIR", dir)
        .env("TMPDIR", dir)
        .env("KOURIER_HOME", dir.join("kh"))
        .env("KOURIER_DEV_KEYRING", "passphrase")
        // Desktop services on although there is no desktop: the bus is private.
        .env("KOURIER_DESKTOP", "1")
        .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
        .env_remove("DBUS_SYSTEM_BUS_ADDRESS")
        .env("LANG", "en_US.UTF-8")
        .env("LANGUAGE", "en")
        .env("PULSE_SERVER", "unix:/nonexistent/pulse")
        .env("PIPEWIRE_REMOTE", "nonexistent")
        .env_remove("PULSE_RUNTIME_PATH")
        .env_remove("KOURIER_SIGNAL_ENV")
        .env_remove("KOURIER_FAILPOINT")
        .env_remove(TAIL_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(
            std::fs::File::create(dir.join("engine.err")).expect("the engine's log"),
        ));
    if let Some(tail) = tail {
        c.env(TAIL_ENV, tail);
    }
    c
}

/// Starts `c` and waits for its ready line; the pipe is closed after it, as the extension does.
fn spawn_ready(mut c: Command) -> Child {
    let mut child = c.spawn().expect("the engine starts");
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let ready = BufReader::new(out)
            .lines()
            .map_while(Result::ok)
            .any(|l| l.starts_with("kourier-engine: ready"));
        let _ = tx.send(ready);
    });
    assert_eq!(
        rx.recv_timeout(START),
        Ok(true),
        "the engine did not say ready (status {:?})",
        child.try_wait()
    );
    child
}

/// The parent: this binary again, for the one child test, under `unshare -rn`.
#[test]
fn a_real_profile_restarts_on_its_socket_with_no_network_at_all() {
    if std::env::var_os(REAL_CHILD_ENV).is_some() {
        return;
    }
    let available = Command::new("unshare")
        .args(["-rn", "true"])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !available {
        assert_ne!(
            std::env::var(REQUIRE_UNSHARE_ENV).as_deref(),
            Ok("1"),
            "`unshare -rn` is not available and {REQUIRE_UNSHARE_ENV}=1: this test must run"
        );
        eprintln!("SKIPPED: `unshare -rn` is not available (user namespaces)");
        return;
    }
    let out = Command::new("unshare")
        .args(["-rn", "--"])
        .arg(std::env::current_exe().expect("the test binary"))
        .args(["--exact", "real_profile_restart_child", "--nocapture"])
        .args(["--test-threads=1"])
        .env(REAL_CHILD_ENV, "1")
        .output()
        .expect("spawn the child under unshare");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "the child failed ({:?}):\n{stdout}{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Every Kourier engine process whose command line names `sock`.
fn engines_on(sock: &Path) -> Vec<u32> {
    let want = sock.to_string_lossy().into_owned();
    std::fs::read_dir("/proc")
        .expect("/proc")
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| {
                let text = String::from_utf8_lossy(&c).into_owned();
                text.contains("kourier-engine") && text.contains(&want)
            })
        })
        .collect()
}

/// The child, inside the empty network namespace. E3 (X4d fix round): no `--fixture`; WhatsApp's
/// warning is accepted; the same PID serves the same socket again, the bus name is served again
/// (a new connection owns it), `networks-on` is written, WhatsApp is listed on, no second
/// engine runs. Then a run with a number tail (M1) refuses the restart and writes nothing.
#[test]
fn real_profile_restart_child() {
    if std::env::var_os(REAL_CHILD_ENV).is_none() {
        return;
    }
    // No network at all: no interface but loopback.
    let net = std::fs::read_to_string("/proc/net/dev").expect("/proc/net/dev");
    let ifaces: Vec<&str> = net
        .lines()
        .skip(2)
        .filter_map(|l| l.split(':').next())
        .map(str::trim)
        .collect();
    assert_eq!(ifaces, ["lo"], "an empty network namespace");

    let dir = short_tmp();
    let bus = PrivateBus::start(dir.path());
    let sock = dir.path().join("run").join("e.sock");
    let mut engine = Engine {
        child: spawn_ready(real_command(dir.path(), &bus, &sock, None)),
        sock: sock.clone(),
        _dir: tempfile::Builder::new()
            .prefix("ke-keep")
            .tempdir_in("/tmp")
            .expect("a placeholder directory"),
    };
    let pid = engine.child.id();
    let names = bus.kourier_names();
    assert_eq!(
        names.len(),
        1,
        "the engine owns one instance name: {names:?}"
    );
    let name = names[0].clone();
    let owner = bus.owner(&name).expect("the name has an owner");

    let mut a = engine.client();
    let hello = a.hello();
    assert!(!hello.fixture, "a real profile, not the fixture");
    let whatsapp = network_row(&hello, "WhatsApp");
    assert!(!whatsapp.on && whatsapp.asks_first, "{whatsapp:?}");
    assert_eq!(login_start(&mut a, "WhatsApp").kind, "risk");
    let accepted = accept(&mut a, "WhatsApp").expect("the warning is accepted");
    assert!(
        accepted.restarting && accepted.busy.is_none(),
        "no work runs in a fresh profile: {accepted:?}"
    );
    assert_eq!(closing_reason(&mut a), "restart");

    let until = Instant::now() + START;
    let stream = loop {
        match UnixStream::connect(&sock) {
            Ok(s) => break s,
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!(
                "no engine came back on the socket: {e}; status {:?}; log:\n{}",
                engine.child.try_wait(),
                std::fs::read_to_string(dir.path().join("engine.err")).unwrap_or_default()
            ),
        }
    };
    assert_eq!(
        peer_pid(&stream),
        i32::try_from(pid).expect("a pid"),
        "the same PID"
    );
    let mut c = Client::on(stream);
    let hello: dto::HelloResult = serde_json::from_value(
        c.call_within(
            method::HELLO,
            json!({ "client": "test", "protocol": kourier_wire::PROTOCOL }),
            START,
        )
        .expect("the new engine answers"),
    )
    .expect("a hello");
    assert!(network_row(&hello, "WhatsApp").on, "WhatsApp is listed on");
    assert!(
        engine.child.try_wait().expect("try_wait").is_none(),
        "the same process runs"
    );
    assert_eq!(engines_on(&sock), [pid], "no second engine");
    // The single-instance name is served again, by the new connection.
    let until = Instant::now() + Duration::from_secs(10);
    let after = loop {
        if let Some(o) = bus.owner(&name) {
            break o;
        }
        assert!(Instant::now() < until, "the bus name is not served again");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_ne!(after, owner, "a new connection owns the name");
    assert_eq!(bus.kourier_names(), [name], "still one instance name");
    let prefs = find_file(&dir.path().join("kh"), "kourier.toml").expect("the preferences");
    let prefs = std::fs::read_to_string(prefs).expect("kourier.toml");
    assert!(
        prefs
            .lines()
            .any(|l| l.starts_with("networks-on") && l.to_lowercase().contains("whatsapp")),
        "{prefs}"
    );
    assert!(!prefs.contains("pending-link"), "{prefs}");
    c.ok(method::ENGINE_STOP, json!({}));
    assert!(
        engine.exit_within(WAIT).is_some(),
        "the engine stops when asked"
    );
    drop(engine);

    // M1: a run that checks the linked number does not restart (the check would be lost).
    let dir2 = short_tmp();
    let sock2 = dir2.path().join("run").join("e.sock");
    let mut tailed = Engine {
        child: spawn_ready(real_command(dir2.path(), &bus, &sock2, Some(TAIL))),
        sock: sock2,
        _dir: dir2,
    };
    assert!(
        holds(&environ_of(tailed.child.id()), TAIL),
        "the control: the tail is set"
    );
    let mut t = tailed.client();
    t.hello();
    assert_eq!(login_start(&mut t, "WhatsApp").kind, "risk");
    let refused = accept(&mut t, "WhatsApp");
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.0),
        Err(error::UNAVAILABLE),
        "a restart would drop the number check"
    );
    let prefs = find_file(&tailed._dir.path().join("kh"), "kourier.toml")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    assert!(
        !prefs.contains("networks-on"),
        "nothing was written: {prefs}"
    );
    assert!(
        !drain_notes(&mut t)
            .iter()
            .any(|n| n == method::ENGINE_CLOSING),
        "the engine did not stop"
    );
    assert!(tailed.exit_within(Duration::ZERO).is_none());
}

#[test]
fn the_strip_adds_a_file_refuses_a_profile_path_and_sends_with_a_markdown_caption() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let dir = short_tmp();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, b"hello strip").expect("write");
    let hello = c.hello();
    // A path inside the engine's own media folder is refused for the whole call.
    let own = Path::new(&hello.media_dir).join("x");
    let refused = c.call(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [file.to_string_lossy(), own.to_string_lossy()] }),
    );
    assert_eq!(refused.expect_err("refused").0, -32602);
    let relative = c.call(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": ["rel/x"] }),
    );
    assert_eq!(relative.expect_err("relative").0, -32602);
    // A chat the client has not open has no strip.
    let unknown = c.call(method::STRIP_GET, json!({ "chat": chat + 99_999 }));
    assert_eq!(
        unknown.expect_err("unknown").0,
        kourier_wire::error::UNKNOWN_CHAT
    );
    // An empty paste is refused; a chunk of an upload nobody opened is not found.
    let empty = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": "", "last": true }),
    );
    assert_eq!(empty.expect_err("empty").0, -32602);
    let stray = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": "AAAA", "upload": 4242, "last": true }),
    );
    assert_eq!(stray.expect_err("stray").0, kourier_wire::error::NOT_FOUND);
    let added = c.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [file.to_string_lossy()] }),
    );
    assert_eq!(added["added"], 1);
    let state: dto::StripState = c.wait("the strip with a sized row", |name, p| {
        if name != method::STRIP_CHANGED {
            return None;
        }
        let s: dto::StripState = serde_json::from_value(p.clone()).ok()?;
        (s.chat == chat && s.rows.len() == 1 && !s.rows[0].size.is_empty()).then_some(s)
    });
    assert_eq!(state.rows[0].name, "note.txt");
    assert_eq!(state.counts.attachments, 1);
    let got: dto::StripState =
        serde_json::from_value(c.ok(method::STRIP_GET, json!({ "chat": chat }))).expect("state");
    assert_eq!(got.rows.len(), 1);
    // Send with a Markdown caption.
    let mut step = String::new();
    for _ in 0..50 {
        let r = c.ok(
            method::STRIP_SEND,
            json!({ "chat": chat, "text": "**cap** tion" }),
        );
        step = r["step"].as_str().unwrap_or_default().to_owned();
        if step != "wait" {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let dbg = c.ok(method::STRIP_GET, json!({ "chat": chat }));
    assert_eq!(step, "sent", "{dbg}");
    let row = row_where(&mut c, &mut m, chat, "the row with the file", |r| {
        r.own && words(r).contains("tion")
    });
    assert!(
        spans(&row).iter().any(|s| s.b && s.text == "cap"),
        "{row:?}"
    );
    let after: dto::StripState =
        serde_json::from_value(c.ok(method::STRIP_GET, json!({ "chat": chat }))).expect("state");
    assert!(after.rows.is_empty(), "the sent file left the strip");
    assert_eq!(after.chat, chat);
}

#[test]
fn a_pasted_picture_comes_in_chunks_shows_a_thumb_and_goes_with_its_client() {
    use base64::Engine as _;
    // A 1 x 1 PNG.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let png = base64::engine::general_purpose::STANDARD
        .decode(PNG)
        .expect("png");
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let paste_dir = Path::new(&c.hello().media_dir).join("paste");
    let held = || std::fs::read_dir(&paste_dir).map_or(0, Iterator::count);
    // A chunk over 4 MiB raw is refused as a whole.
    let big = vec![0u8; 4 * 1024 * 1024 + 1];
    let over = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&big), "last": false }),
    );
    assert_eq!(over.expect_err("over").0, -32602);
    assert_eq!(held(), 0, "a refused chunk opens nothing");
    // Two chunks.
    let first = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "name": "../shot.png", "data": b64(&png[..20]), "last": false }),
    );
    let upload = first["upload"].as_u64().expect("an upload token");
    assert!(first.get("id").is_none_or(Value::is_null));
    assert_eq!(held(), 1);
    let last = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "upload": upload, "data": b64(&png[20..]), "last": true }),
    );
    let id = last["id"].as_u64().expect("a row id");
    assert!(last.get("upload").is_none_or(Value::is_null));
    // The token is spent.
    let again = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "upload": upload, "data": "AAAA", "last": true }),
    );
    assert_eq!(again.expect_err("spent").0, kourier_wire::error::NOT_FOUND);
    let state: dto::StripState = c.wait("the pasted row, looked at", |name, p| {
        if name != method::STRIP_CHANGED {
            return None;
        }
        let s: dto::StripState = serde_json::from_value(p.clone()).ok()?;
        (s.chat == chat && s.rows.len() == 1 && s.rows[0].picture).then_some(s)
    });
    // The name is the plain file name of what the client said.
    assert_eq!(state.rows[0].name, "shot.png");
    assert_eq!(state.rows[0].id, id);
    let thumb = c.ok(method::STRIP_THUMB, json!({ "chat": chat, "id": id }));
    assert!(
        thumb["mime"]
            .as_str()
            .is_some_and(|m| m.starts_with("image/"))
    );
    assert!(thumb["data"].as_str().is_some_and(|d| !d.is_empty()));
    let no_row = c.call(method::STRIP_THUMB, json!({ "chat": chat, "id": id + 1 }));
    assert_eq!(
        no_row.expect_err("no row").0,
        kourier_wire::error::NOT_FOUND
    );
    // Removing the row deletes the file.
    c.ok(method::STRIP_REMOVE, json!({ "chat": chat, "id": id }));
    assert_eq!(held(), 0, "the removed paste is gone");
    // A paste left in the strip goes when the client leaves.
    let done = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&png), "last": true }),
    );
    assert!(done["id"].as_u64().is_some());
    // ... and so does an upload that was never finished.
    c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&png[..10]), "last": false }),
    );
    assert_eq!(held(), 2);
    drop(c);
    for _ in 0..100 {
        if held() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(held(), 0, "a client that left takes its pasted files along");
}

// ---- X4c1: the strip's engine tests (design 4.2) ----

const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn b64(b: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn png_bytes() -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(PNG_B64)
        .expect("png")
}

fn strip_now(c: &mut Client, chat: i64) -> dto::StripState {
    serde_json::from_value(c.ok(method::STRIP_GET, json!({ "chat": chat }))).expect("a strip")
}

/// Polls `strip.get` until `f` accepts the state.
fn strip_until(
    c: &mut Client,
    chat: i64,
    what: &str,
    f: impl Fn(&dto::StripState) -> bool,
) -> dto::StripState {
    let until = Instant::now() + WAIT;
    loop {
        let s = strip_now(c, chat);
        if f(&s) {
            return s;
        }
        assert!(Instant::now() < until, "no {what} in time: {:?}", s.counts);
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Presses Send until the plan is in; the step it ended with.
fn send_strip(c: &mut Client, chat: i64, text: &str) -> String {
    for _ in 0..200 {
        let r = c.ok(method::STRIP_SEND, json!({ "chat": chat, "text": text }));
        let step = r["step"].as_str().unwrap_or_default().to_owned();
        if step != "wait" {
            return step;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the plan never came");
}

/// The names of the files in the own rows of `chat`.
fn own_file_names(m: &Mirror, chat: i64) -> Vec<String> {
    let mut v = Vec::new();
    for r in m.open.get(&chat).into_iter().flatten().filter(|r| r.own) {
        for b in &r.blocks {
            if let Block::File(f) = b {
                v.push(f.name.clone());
            }
        }
    }
    v
}

/// Waits (events) until the own rows of `chat` name every file in `names`.
fn wait_files(c: &mut Client, m: &mut Mirror, chat: i64, names: &[&str]) {
    let have = |m: &Mirror| {
        let got = own_file_names(m, chat);
        names.iter().all(|n| got.iter().any(|g| g == n))
    };
    if have(m) {
        return;
    }
    c.wait("the files in the chat", |name, p| {
        m.apply(name, p);
        have(m).then_some(())
    });
}

fn write_file(dir: &Path, name: &str, body: &[u8]) -> String {
    let p = dir.join(name);
    std::fs::write(&p, body).expect("write");
    p.to_string_lossy().into_owned()
}

#[test]
fn a_strip_adds_plans_and_sends_two_files() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let dir = short_tmp();
    let a = write_file(dir.path(), "one.txt", b"first file");
    let b = write_file(dir.path(), "two.txt", b"second file, a little longer");
    let added = c.ok(method::STRIP_ADD, json!({ "chat": chat, "paths": [a, b] }));
    assert_eq!(added["added"], 2);
    let s = strip_until(&mut c, chat, "two sized, planned rows", |s| {
        s.rows.len() == 2 && s.rows.iter().all(|r| !r.size.is_empty()) && s.counts.planned
    });
    assert_eq!(s.summary.files, 2);
    assert!(s.summary.messages >= 1 && !s.summary.text.is_empty());
    assert_eq!(s.counts.sendable, 2);
    assert!(s.rows.iter().all(|r| r.reason.is_empty() && r.part >= 1));
    let step = send_strip(&mut c, chat, "two **files**");
    assert_eq!(step, "sent");
    wait_files(&mut c, &mut m, chat, &["one.txt", "two.txt"]);
    let rows: Vec<_> = m.open[&chat].iter().filter(|r| r.own).collect();
    assert!(
        rows.iter().any(|r| words(r).contains("files")),
        "the caption went with them"
    );
    let after = strip_now(&mut c, chat);
    assert!(after.rows.is_empty(), "the sent files left the strip");
}

#[test]
fn a_pasted_picture_is_sent_and_its_file_goes() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let paste_dir = Path::new(&c.hello().media_dir).join("paste");
    let held = || {
        std::fs::read_dir(&paste_dir)
            .map(|d| {
                d.flatten()
                    .map(|e| std::fs::read_dir(e.path()).map_or(1, Iterator::count))
                    .sum::<usize>()
            })
            .unwrap_or(0)
    };
    let png = png_bytes();
    let first = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "name": "snap.png", "data": b64(&png[..30]), "last": false }),
    );
    let upload = first["upload"].as_u64().expect("an upload token");
    let last = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "upload": upload, "data": b64(&png[30..]), "last": true }),
    );
    assert!(last["id"].as_u64().is_some());
    assert!(held() >= 1, "the paste is a file under the paste folder");
    strip_until(&mut c, chat, "the planned picture", |s| {
        s.rows.len() == 1 && s.rows[0].picture && s.counts.planned
    });
    assert_eq!(send_strip(&mut c, chat, ""), "sent");
    let row = row_where(&mut c, &mut m, chat, "the picture row", |r| {
        r.own && r.blocks.iter().any(|b| matches!(b, Block::Image(_)))
    });
    assert!(row.own);
    for _ in 0..100 {
        if held() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(held(), 0, "the pasted file goes once the core has it");
}

#[test]
fn a_paste_over_the_budget_is_busy_and_a_chunk_over_4_mib_is_refused() {
    let engine = Engine::start_with_env(&[], &[("KOURIER_FIXTURE_PASTE_BUDGET", "5000")]);
    let (mut c, _m, chat) = ready(&engine);
    let big = vec![0u8; 4 * 1024 * 1024 + 1];
    let over = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&big), "last": false }),
    );
    assert_eq!(over.expect_err("over 4 MiB").0, -32602);
    // 4000 bytes fit under the budget of 5000; the next 4000 do not.
    let chunk = vec![7u8; 4000];
    let first = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&chunk), "last": false }),
    );
    let upload = first["upload"].as_u64().expect("a token");
    let busy = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "upload": upload, "data": b64(&chunk), "last": false }),
    );
    assert_eq!(busy.expect_err("busy").0, error::BUSY);
    // The upload was dropped with its bytes: a new one fits again.
    let again = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&chunk), "last": false }),
    );
    assert!(again["upload"].as_u64().is_some());
}

#[test]
fn an_empty_chunk_opens_nothing_and_a_client_holds_at_most_eight_uploads() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let paste_dir = Path::new(&c.hello().media_dir).join("paste");
    let held = || std::fs::read_dir(&paste_dir).map_or(0, Iterator::count);
    // An empty first chunk opens no upload, last or not.
    for last in [false, true] {
        let r = c.call(
            method::STRIP_PASTE,
            json!({ "chat": chat, "data": "", "last": last }),
        );
        assert_eq!(r.expect_err("empty first chunk").0, -32602);
    }
    assert_eq!(held(), 0, "an empty chunk made no folder");
    let chunk = vec![1u8; 10];
    let mut tokens = Vec::new();
    for _ in 0..8 {
        let r = c.ok(
            method::STRIP_PASTE,
            json!({ "chat": chat, "data": b64(&chunk), "last": false }),
        );
        tokens.push(r["upload"].as_u64().expect("a token"));
    }
    let ninth = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&chunk), "last": false }),
    );
    assert_eq!(ninth.expect_err("the ninth").0, error::BUSY);
    assert_eq!(held(), 8);
    // An empty chunk in the middle of an open upload is refused too; an empty last chunk
    // closes it.
    let mid = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat, "upload": tokens[0], "data": "", "last": false }),
    );
    assert_eq!(mid.expect_err("empty middle chunk").0, -32602);
    let done = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "upload": tokens[0], "data": "", "last": true }),
    );
    assert!(done["id"].as_u64().is_some(), "{done}");
    // A place came free: a new upload opens again.
    let again = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&chunk), "last": false }),
    );
    assert!(again["upload"].as_u64().is_some());
}

#[test]
fn closing_a_chat_ends_its_open_uploads_so_the_cap_counts_open_chats_only() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat_a) = ready_nth(&engine, 0);
    let chat_b = m
        .chats
        .iter()
        .filter(|r| !r.is_self && !r.group)
        .nth(1)
        .expect("a second direct chat")
        .id;
    m.open(&mut c, chat_b);
    // A second client with chat A open, and one upload of its own there.
    let (mut d, _md, chat_d) = ready_nth(&engine, 0);
    assert_eq!(chat_d, chat_a);
    let chunk = b64(&[1u8; 10]);
    let open = |c: &mut Client, chat: i64| {
        let r = c.ok(
            method::STRIP_PASTE,
            json!({ "chat": chat, "data": chunk, "last": false }),
        );
        r["upload"].as_u64().expect("an upload")
    };
    let of_d = open(&mut d, chat_a);
    let of_a: Vec<u64> = (0..7).map(|_| open(&mut c, chat_a)).collect();
    let of_b = open(&mut c, chat_b);
    let full = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat_b, "data": chunk, "last": false }),
    );
    assert_eq!(full.expect_err("the ninth").0, error::BUSY);
    // The tab of chat A closes: that client's uploads of chat A go (r4), and no other.
    c.ok(method::CHAT_CLOSE, json!({ "chat": chat_a }));
    let end = |c: &mut Client, chat: i64, upload: u64| {
        c.call(
            method::STRIP_PASTE,
            json!({ "chat": chat, "data": chunk, "upload": upload, "last": true }),
        )
    };
    let r = end(&mut c, chat_b, of_b).expect("its upload of chat B goes on");
    assert!(r["id"].as_u64().is_some(), "{r}");
    let r = end(&mut d, chat_a, of_d).expect("the other client's upload of chat A goes on");
    assert!(r["id"].as_u64().is_some(), "{r}");
    // Its seven uploads of chat A are ended, not only left out of the count.
    m.open(&mut c, chat_a);
    for t in of_a {
        assert_eq!(
            end(&mut c, chat_a, t).expect_err("an ended upload").0,
            error::NOT_FOUND
        );
    }
    // The cap counts only what is open: eight new uploads open, the ninth is refused.
    for _ in 0..8 {
        open(&mut c, chat_b);
    }
    let full = c.call(
        method::STRIP_PASTE,
        json!({ "chat": chat_b, "data": chunk, "last": false }),
    );
    assert_eq!(full.expect_err("the ninth again").0, error::BUSY);
}

#[test]
fn a_link_to_a_picture_gets_a_thumbnail() {
    use base64::Engine as _;
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let png = base64::engine::general_purpose::STANDARD
        .decode(PNG)
        .expect("png");
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let dir = short_tmp();
    std::fs::create_dir(dir.path().join("real")).expect("dir");
    write_file(&dir.path().join("real"), "pic.png", &png);
    // A link to the file, and a link in a middle component.
    std::os::unix::fs::symlink(dir.path().join("real/pic.png"), dir.path().join("link.png"))
        .expect("link");
    std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("dirlink")).expect("link");
    c.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [
            dir.path().join("link.png").to_string_lossy(),
            dir.path().join("dirlink/pic.png").to_string_lossy(),
        ] }),
    );
    let s = strip_until(&mut c, chat, "both rows looked at", |s| {
        s.rows.len() == 2 && s.rows.iter().all(|r| r.picture)
    });
    for row in &s.rows {
        let thumb = c.ok(method::STRIP_THUMB, json!({ "chat": chat, "id": row.id }));
        assert!(
            thumb["data"].as_str().is_some_and(|d| !d.is_empty()),
            "{}: {thumb}",
            row.name
        );
    }
}

#[test]
fn a_folder_asks_and_is_sent_as_one_archive() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let dir = short_tmp();
    let folder = dir.path().join("docs");
    std::fs::create_dir_all(folder.join("sub")).expect("dirs");
    write_file(&folder, "a.txt", b"alpha");
    write_file(&folder.join("sub"), "b.txt", b"beta beta");
    c.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [folder.to_string_lossy()] }),
    );
    let s = strip_until(&mut c, chat, "the folder question", |s| {
        s.folder_question.is_some()
    });
    let q = s.folder_question.expect("a question");
    assert!(q.can_zip, "{}", q.text);
    c.ok(
        method::STRIP_ANSWER_FOLDERS,
        json!({ "chat": chat, "answer": "zip" }),
    );
    // Without a question standing the answer is stale.
    let stale = c.call(
        method::STRIP_ANSWER_FOLDERS,
        json!({ "chat": chat, "answer": "zip" }),
    );
    assert_eq!(stale.expect_err("stale").0, error::NOT_FOUND);
    strip_until(&mut c, chat, "the packed folder, planned", |s| {
        s.rows.len() == 1
            && s.folder_question.is_none()
            && s.counts.sendable == 1
            && s.counts.planned
    });
    assert_eq!(send_strip(&mut c, chat, ""), "sent");
    let row = row_where(&mut c, &mut m, chat, "the archive row", |r| {
        r.own
            && r.blocks
                .iter()
                .any(|b| matches!(b, Block::File(f) if f.name.starts_with("docs")))
    });
    let names: Vec<String> = own_file_names(&m, chat)
        .into_iter()
        .filter(|n| n.starts_with("docs"))
        .collect();
    assert_eq!(names.len(), 1, "one archive: {names:?} {row:?}");
    assert!(names[0].ends_with(".zip"), "{names:?}");
}

#[test]
fn a_located_picture_asks_before_it_goes() {
    let engine = Engine::start(&[]);
    let (mut c, mut m, chat) = ready(&engine);
    let images = |m: &Mirror| {
        own_file_names(m, chat)
            .iter()
            .filter(|n| *n == "place.jpg")
            .count()
    };
    let before = images(&m);
    let dir = short_tmp();
    let photo = write_file(
        dir.path(),
        "place.jpg",
        &kourier_media::sample_located(kourier_media::SampleLocated::Jpeg),
    );
    c.ok(method::STRIP_ADD, json!({ "chat": chat, "paths": [photo] }));
    // (A photo the network cleans loses its place on the way; sent as the file it is, the
    // place stays in it, so the question comes.)
    let row = strip_until(&mut c, chat, "the row", |s| {
        s.rows.len() == 1 && s.rows[0].can_original
    });
    c.ok(
        method::STRIP_AS_FILE,
        json!({ "chat": chat, "id": row.rows[0].id, "asFile": true }),
    );
    strip_until(&mut c, chat, "the located row", |s| {
        s.rows.len() == 1 && s.rows[0].located && s.counts.planned
    });
    assert_eq!(send_strip(&mut c, chat, ""), "asked");
    let s = strip_now(&mut c, chat);
    let q = s.location_question.expect("the location question");
    assert_eq!(q.count, 1);
    assert_eq!(s.rows.len(), 1, "nothing went before the answer");
    assert_eq!(images(&m), before, "no picture was sent");
    let answer = c.ok(
        method::STRIP_ANSWER_LOCATION,
        json!({ "chat": chat, "answer": "send" }),
    );
    assert_eq!(answer["applied"], true);
    assert_eq!(answer["sent"], true);
    while images(&m) == before {
        c.wait("the picture row", |name, p| m.apply(name, p).then_some(()));
    }
}

#[test]
fn two_clients_on_one_chat_both_get_their_plan() {
    let engine = Engine::start(&[]);
    let (mut a, _ma, chat) = ready(&engine);
    let (mut b, _mb, chat_b) = ready(&engine);
    assert_eq!(chat, chat_b);
    let dir = short_tmp();
    let fa = write_file(dir.path(), "fa.txt", b"from a");
    let fb = write_file(dir.path(), "fb.txt", b"from b, longer");
    a.ok(method::STRIP_ADD, json!({ "chat": chat, "paths": [fa] }));
    b.ok(method::STRIP_ADD, json!({ "chat": chat, "paths": [fb] }));
    // Both share the chat's one plan slot; each must still end up planned.
    let sa = strip_until(&mut a, chat, "A's plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    let sb = strip_until(&mut b, chat, "B's plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    assert_eq!(sa.rows[0].name, "fa.txt");
    assert_eq!(sb.rows[0].name, "fb.txt");
    // Each strip keeps its own file; the plans stay after both ask again.
    a.ok(
        method::STRIP_CONTEXT,
        json!({ "chat": chat, "text": "from a" }),
    );
    b.ok(
        method::STRIP_CONTEXT,
        json!({ "chat": chat, "text": "from b" }),
    );
    strip_until(&mut a, chat, "A's plan again", |s| s.counts.planned);
    strip_until(&mut b, chat, "B's plan again", |s| s.counts.planned);
    assert_eq!(send_strip(&mut a, chat, "from a"), "sent");
    assert_eq!(send_strip(&mut b, chat, "from b"), "sent");
}

/// A client with the `nth` direct chat of the list open and focused.
fn ready_nth(engine: &Engine, nth: usize) -> (Client, Mirror, i64) {
    let mut c = engine.client();
    c.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut c);
    m.wait_list(&mut c);
    let chat = m
        .chats
        .iter()
        .filter(|r| !r.is_self && !r.group)
        .nth(nth)
        .expect("a direct chat")
        .id;
    m.open(&mut c, chat);
    c.ok(
        method::CLIENT_FOCUS,
        json!({ "focused": true, "activeChat": chat, "visibleChats": [chat] }),
    );
    (c, m, chat)
}

#[test]
fn a_refused_send_comes_back_to_the_client_that_sent_it_and_is_not_resent_by_another() {
    let engine = Engine::start(&[]);
    let (mut a, mut ma, chat_a) = ready_nth(&engine, 0);
    let (mut b, mut mb, chat_b) = ready_nth(&engine, 1);
    assert_ne!(chat_a, chat_b);
    let dir = short_tmp();
    let gone = write_file(dir.path(), "gone.txt", b"about to vanish");
    let stays = write_file(dir.path(), "stays.txt", b"this one is fine");
    let other = write_file(dir.path(), "other.txt", b"B's own file");
    a.ok(
        method::STRIP_ADD,
        json!({ "chat": chat_a, "paths": [gone.clone(), stays] }),
    );
    b.ok(
        method::STRIP_ADD,
        json!({ "chat": chat_b, "paths": [other] }),
    );
    strip_until(&mut a, chat_a, "A's plan", |s| {
        s.rows.len() == 2 && s.counts.planned
    });
    strip_until(&mut b, chat_b, "B's plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    // The file vanishes after it was looked at: the core refuses the request.
    std::fs::remove_file(&gone).expect("remove");
    let step = send_strip(&mut a, chat_a, "");
    assert_eq!(
        step, "sent",
        "the press is answered before the core refuses"
    );
    // The refusal comes back to A's strip (the gone file is marked), B hears nothing of it.
    let s = strip_until(&mut a, chat_a, "the refusal in A's strip", |s| {
        s.rows
            .iter()
            .any(|r| r.name == "gone.txt" && !r.reason.is_empty())
    });
    assert!(s.rows.iter().any(|r| r.name == "gone.txt"));
    // Give a wrong resend time to show: A's chat gets "stays.txt" at most once, B's chat none.
    std::thread::sleep(Duration::from_secs(2));
    let drain = |c: &mut Client, m: &mut Mirror| {
        let until = Instant::now() + Duration::from_millis(500);
        while let Some((name, p)) = c.next_note(until) {
            m.apply(&name, &p);
        }
    };
    drain(&mut a, &mut ma);
    drain(&mut b, &mut mb);
    let in_a = own_file_names(&ma, chat_a)
        .iter()
        .filter(|n| *n == "stays.txt")
        .count();
    assert!(in_a <= 1, "stays.txt went {in_a} times into A's chat");
    assert!(
        !own_file_names(&mb, chat_a).contains(&"stays.txt".to_owned()),
        "B's mirror is of its own chat"
    );
    assert!(
        !own_file_names(&mb, chat_b).contains(&"stays.txt".to_owned()),
        "another client's file never goes into B's chat"
    );
    let sb = strip_now(&mut b, chat_b);
    assert_eq!(sb.rows.len(), 1, "B's strip is untouched: {:?}", sb.counts);
    assert_eq!(sb.rows[0].name, "other.txt");
    assert!(sb.error.is_none() && sb.rows[0].reason.is_empty());
}

#[test]
fn the_words_of_a_refused_file_send_go_to_the_client_that_sent_it() {
    let engine = Engine::start(&[]);
    // Two clients with the same chat open.
    let (mut a, _ma, chat) = ready_nth(&engine, 0);
    let (mut b, _mb, chat_b) = ready_nth(&engine, 0);
    assert_eq!(chat, chat_b);
    let dir = short_tmp();
    let gone = write_file(dir.path(), "gone.txt", b"about to vanish");
    a.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [gone.clone()] }),
    );
    strip_until(&mut a, chat, "A's plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    std::fs::remove_file(&gone).expect("remove");
    assert_eq!(send_strip(&mut a, chat, ""), "sent");
    // A hears the refusal in its words.
    let text = a.wait("the notice for A", |name, p| {
        (name == method::CHAT_NOTICE).then(|| p["text"].as_str().unwrap_or_default().to_owned())
    });
    assert!(!text.is_empty());
    // B has the chat open too and hears nothing of it.
    let until = Instant::now() + Duration::from_secs(2);
    while let Some((name, p)) = b.next_note(until) {
        assert_ne!(name, method::CHAT_NOTICE, "B got A's notice: {p}");
    }
    // A sends again and leaves: B still hears nothing (n1). Whether the hub takes the leave
    // or the refusal first is not set by this test, so it catches a notice handed to B only
    // in the first order; the routing itself is pinned by the hub's unit test
    // `a_notice_goes_to_its_owner_or_to_nobody_and_else_to_the_chat` (r5).
    let (mut a2, _m2, chat2) = ready_nth(&engine, 0);
    assert_eq!(chat, chat2);
    let gone2 = write_file(dir.path(), "gone2.txt", b"about to vanish too");
    a2.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [gone2.clone()] }),
    );
    strip_until(&mut a2, chat, "A2's plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    std::fs::remove_file(&gone2).expect("remove");
    assert_eq!(send_strip(&mut a2, chat, ""), "sent");
    drop(a2);
    let until = Instant::now() + Duration::from_secs(2);
    while let Some((name, p)) = b.next_note(until) {
        assert_ne!(
            name,
            method::CHAT_NOTICE,
            "B got the notice of a client that left: {p}"
        );
    }
}

#[test]
fn a_send_refused_as_a_whole_gives_back_its_files_and_its_quote() {
    let engine = Engine::start(&[]);
    let (mut c, m, chat) = ready_nth(&engine, 0);
    let quoted = m.open[&chat]
        .iter()
        .find_map(|r| r.message)
        .expect("a message to quote");
    let dir = short_tmp();
    let gone = write_file(dir.path(), "gone.txt", b"about to vanish");
    c.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [gone.clone()] }),
    );
    c.ok(
        method::STRIP_CONTEXT,
        json!({ "chat": chat, "text": "", "replyTo": quoted }),
    );
    strip_until(&mut c, chat, "the plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    assert!(strip_now(&mut c, chat).reply_to.is_none());
    std::fs::remove_file(&gone).expect("remove");
    // (`strip.send` carries the quote itself, as `strip.context` does.)
    let sent = c.ok(
        method::STRIP_SEND,
        json!({ "chat": chat, "text": "", "replyTo": quoted }),
    );
    assert_eq!(sent["step"], "sent", "{sent}");
    // The file comes back with its reason, and the quote with it.
    strip_until(&mut c, chat, "the refusal", |s| {
        s.rows.iter().any(|r| !r.reason.is_empty())
    });
    let s = strip_until(&mut c, chat, "the quote with the refusal", |s| {
        s.reply_to.is_some()
    });
    assert_eq!(s.reply_to, Some(quoted), "{s:?}");
    // The client dismisses the quote it was given: it is not given back again (n2).
    c.ok(
        method::STRIP_CONTEXT,
        json!({ "chat": chat, "text": "", "replyTo": null }),
    );
    assert!(strip_now(&mut c, chat).reply_to.is_none());
}

/// Some regular file anywhere under `dir`.
fn any_file(dir: &Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = any_file(&p) {
                return Some(f);
            }
        } else if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn add_refused(c: &mut Client, chat: i64, path: &Path) -> i32 {
    c.call(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [path.to_string_lossy()] }),
    )
    .expect_err("the path is refused")
    .0
}

#[test]
fn paths_into_the_profile_and_relative_paths_are_refused() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let home = fixture_homes(engine._dir.path())
        .into_iter()
        .next()
        .expect("the fixture's profile");
    let inside = any_file(&home).expect("a file of the profile");
    assert_eq!(add_refused(&mut c, chat, &inside), -32602);
    assert_eq!(
        add_refused(&mut c, chat, &home.join("nothing-here")),
        -32602
    );
    // The engine's media folder.
    let media = PathBuf::from(c.hello().media_dir);
    assert_eq!(add_refused(&mut c, chat, &media.join("x")), -32602);
    // Relative, empty, dot-dot and NUL.
    for bad in ["rel/x", "", "/tmp/../etc/passwd", "/tmp/a\u{0}b"] {
        let r = c.call(method::STRIP_ADD, json!({ "chat": chat, "paths": [bad] }));
        assert_eq!(r.expect_err("refused").0, -32602, "{bad:?}");
    }
    // A refused path in a call refuses the whole call: the good file is not added either.
    let dir = short_tmp();
    let ok_file = write_file(dir.path(), "fine.txt", b"fine");
    let r = c.call(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [ok_file, inside.to_string_lossy()] }),
    );
    assert_eq!(r.expect_err("whole call").0, -32602);
    assert!(strip_now(&mut c, chat).rows.is_empty());
}

#[test]
fn a_folder_holding_the_profile_is_refused() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    // The test directory is the engine's runtime dir and holds the fixture's profile.
    assert_eq!(add_refused(&mut c, chat, engine._dir.path()), -32602);
    let home = fixture_homes(engine._dir.path())
        .into_iter()
        .next()
        .expect("the fixture's profile");
    assert_eq!(add_refused(&mut c, chat, &home), -32602);
    // A folder next to it, holding nothing of Kourier's, is fine.
    let dir = short_tmp();
    std::fs::create_dir(dir.path().join("plain")).expect("dir");
    write_file(&dir.path().join("plain"), "f.txt", b"x");
    let ok = c.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [dir.path().join("plain").to_string_lossy()] }),
    );
    assert_eq!(ok["added"], 1);
}

#[test]
fn a_link_into_the_profile_is_refused_by_its_canonical_form() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let home = fixture_homes(engine._dir.path())
        .into_iter()
        .next()
        .expect("the fixture's profile");
    let dir = short_tmp();
    // A link to the profile folder and a link to a file inside it.
    let dir_link = dir.path().join("looks-harmless");
    std::os::unix::fs::symlink(&home, &dir_link).expect("link");
    assert_eq!(add_refused(&mut c, chat, &dir_link), -32602);
    let file = any_file(&home).expect("a file in the profile");
    let file_link = dir.path().join("notes.txt");
    std::os::unix::fs::symlink(&file, &file_link).expect("link");
    assert_eq!(add_refused(&mut c, chat, &file_link), -32602);
    assert!(strip_now(&mut c, chat).rows.is_empty());
}

#[test]
fn a_path_into_another_kourier_profile_is_refused() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    // Beside the fixture's profile, in the engine's runtime dir, another profile's folder.
    let other = engine._dir.path().join("kourier-other-profile");
    std::fs::create_dir_all(other.join("keys")).expect("dirs");
    let secret = write_file(&other.join("keys"), "key.bin", b"not for the chat");
    assert_eq!(add_refused(&mut c, chat, Path::new(&secret)), -32602);
    assert_eq!(add_refused(&mut c, chat, &other), -32602);
    // The folder that holds it (the runtime dir) is refused too.
    assert_eq!(add_refused(&mut c, chat, engine._dir.path()), -32602);
}

#[test]
fn a_client_that_leaves_takes_its_pasted_files_with_it() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let paste_dir = Path::new(&c.hello().media_dir).join("paste");
    let held = || std::fs::read_dir(&paste_dir).map_or(0, Iterator::count);
    let png = png_bytes();
    let done = c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&png), "last": true }),
    );
    assert!(done["id"].as_u64().is_some());
    c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "data": b64(&png[..10]), "last": false }),
    );
    assert_eq!(held(), 2);
    drop(c);
    for _ in 0..100 {
        if held() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(held(), 0, "a paste in the strip and an open upload both go");
    // The engine still serves a new client.
    let (mut c2, _m2, chat2) = ready(&engine);
    assert!(strip_now(&mut c2, chat2).rows.is_empty());
}

#[test]
fn login_accept_asks_first_while_files_upload() {
    let engine = Engine::start(&["--fixture-uploads"]);
    let mut c = engine.client();
    c.hello();
    let mut m = Mirror::default();
    m.subscribe(&mut c);
    m.wait_list(&mut c);
    // The fixture holds the uploads of the lowest plain direct chat, the last of the list.
    let chat = m
        .chats
        .iter()
        .rfind(|r| !r.is_self && !r.group)
        .expect("a direct chat")
        .id;
    m.open(&mut c, chat);
    c.ok(
        method::CLIENT_FOCUS,
        json!({ "focused": true, "activeChat": chat, "visibleChats": [chat] }),
    );
    let dir = short_tmp();
    let file = write_file(dir.path(), "slow.txt", b"held in its upload");
    c.ok(method::STRIP_ADD, json!({ "chat": chat, "paths": [file] }));
    strip_until(&mut c, chat, "the plan", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    assert_eq!(send_strip(&mut c, chat, ""), "sent");
    // Wait for the ring: the file's upload is reported, so the core has work a restart cuts.
    let uploading = |m: &Mirror| {
        m.open[&chat].iter().any(|r| {
            r.own
                && r.blocks.iter().any(
                    |b| matches!(b, Block::File(f) if f.name == "slow.txt" && f.upload.is_some()),
                )
        })
    };
    while !uploading(&m) {
        c.wait("the upload ring", |name, p| m.apply(name, p).then_some(()));
    }
    assert_eq!(login_start(&mut c, "WhatsApp").kind, "risk");
    // Only now: an accept without work would restart the engine. It asks instead, every time.
    for _ in 0..2 {
        let answer = accept(&mut c, "WhatsApp").expect("the question is answered");
        assert!(!answer.restarting && answer.view.is_none(), "{answer:?}");
        let busy = answer
            .busy
            .expect("the engine asks first while files upload");
        assert_eq!(busy.title, "Restart Kourier?");
        assert!(!busy.question.is_empty() && !busy.cancel.is_empty());
    }
    assert!(
        !drain_notes(&mut c)
            .iter()
            .any(|n| n == method::ENGINE_CLOSING),
        "the engine did not stop"
    );
}

/// The files under the paste folder (one folder per paste).
fn pasted_files(c: &mut Client) -> usize {
    let dir = Path::new(&c.hello().media_dir).join("paste");
    std::fs::read_dir(&dir)
        .map(|d| {
            d.flatten()
                .map(|e| std::fs::read_dir(e.path()).map_or(1, Iterator::count))
                .sum::<usize>()
        })
        .unwrap_or(0)
}

fn paste_then_send_with(
    c: &mut Client,
    chat: i64,
    then: Value,
    then_name: &str,
) -> Vec<Result<Value, (i32, String)>> {
    let png = png_bytes();
    c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "name": "snap.png", "data": b64(&png), "last": true }),
    );
    strip_until(c, chat, "the planned picture", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    c.pipeline(&[
        (method::STRIP_SEND, json!({ "chat": chat, "text": "" })),
        (then_name, then),
    ])
}

#[test]
fn closing_the_last_tab_while_a_send_is_in_flight_still_releases_its_pasted_file() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let answers = paste_then_send_with(&mut c, chat, json!({ "chat": chat }), method::CHAT_CLOSE);
    assert_eq!(answers[0].as_ref().expect("sent")["step"], "sent");
    let mut left = 1;
    for _ in 0..100 {
        left = pasted_files(&mut c);
        if left == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(left, 0, "the slot lived on to hear the core's answer");
}

#[test]
fn a_client_that_leaves_with_a_send_in_flight_still_releases_its_pasted_file() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let mut watcher = engine.client();
    watcher.hello();
    let png = png_bytes();
    c.ok(
        method::STRIP_PASTE,
        json!({ "chat": chat, "name": "snap.png", "data": b64(&png), "last": true }),
    );
    strip_until(&mut c, chat, "the planned picture", |s| {
        s.rows.len() == 1 && s.counts.planned
    });
    c.id += 1;
    let id = c.id;
    c.send_body(&rpc::request(
        id,
        method::STRIP_SEND,
        &json!({ "chat": chat, "text": "" }),
    ));
    drop(c);
    let mut left = 1;
    for _ in 0..100 {
        left = pasted_files(&mut watcher);
        if left == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(left, 0, "the hub kept the request after its client left");
}

#[test]
fn empty_strips_give_their_origin_back() {
    let engine = Engine::start_with_env(&[], &[("KOURIER_FIXTURE_STRIP_ORIGINS", "2")]);
    let (mut c, mut m, _first) = ready(&engine);
    let chats: Vec<i64> = m
        .chats
        .iter()
        .filter(|r| !r.is_self && !r.group)
        .map(|r| r.id)
        .take(5)
        .collect();
    assert!(chats.len() >= 4, "the fixture has direct chats");
    for chat in &chats {
        m.open(&mut c, *chat);
    }
    // Only two origins exist. Chats that only asked for their (empty) strip, as the extension
    // does after typing and when a tab is ready, must not keep one each.
    for chat in &chats {
        let r = c.call(method::STRIP_GET, json!({ "chat": chat }));
        assert!(r.is_ok(), "{chat}: {r:?}");
        std::thread::sleep(Duration::from_millis(300));
    }
    // And a strip with a file still holds its origin and works.
    let dir = short_tmp();
    let f = write_file(dir.path(), "a.txt", b"a");
    c.ok(method::STRIP_ADD, json!({ "chat": chats[0], "paths": [f] }));
    assert_eq!(strip_now(&mut c, chats[0]).rows.len(), 1);
}

/// A folder is added, its question shows, then the folder is swapped for a link into another
/// Kourier profile (the Qt app's data, say) before the user answers.
fn swapped_folder_answer(answer: &str) {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let other = engine._dir.path().join("kourier-other-profile");
    std::fs::create_dir_all(other.join("keys")).expect("dirs");
    write_file(&other.join("keys"), "key.bin", b"not for the chat");
    let dir = short_tmp();
    let folder = dir.path().join("proj");
    std::fs::create_dir(&folder).expect("dir");
    write_file(&folder, "a.txt", b"fine");
    c.ok(
        method::STRIP_ADD,
        json!({ "chat": chat, "paths": [folder.to_string_lossy()] }),
    );
    strip_until(&mut c, chat, "the folder question", |s| {
        s.folder_question.is_some()
    });
    std::fs::rename(&folder, dir.path().join("proj-away")).expect("rename");
    std::os::unix::fs::symlink(&other, &folder).expect("link");
    c.ok(
        method::STRIP_ANSWER_FOLDERS,
        json!({ "chat": chat, "answer": answer }),
    );
    // Whatever the strip shows next, the other profile's file never becomes a sendable row.
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        let s = strip_now(&mut c, chat);
        assert_eq!(s.counts.sendable, 0, "{s:?}");
        assert!(!s.rows.iter().any(|r| r.name.contains("key.bin")), "{s:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_folder_swapped_for_a_profile_link_is_not_zipped() {
    swapped_folder_answer("zip");
}

#[test]
fn a_folder_swapped_for_a_profile_link_is_not_listed() {
    swapped_folder_answer("add");
}

#[test]
fn a_call_after_strip_add_sees_the_added_file() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let dir = short_tmp();
    let f = write_file(dir.path(), "one.txt", b"first");
    // The path check of the add runs off the hub's thread; the next call must still come after.
    let answers = c.pipeline(&[
        (method::STRIP_ADD, json!({ "chat": chat, "paths": [f] })),
        (method::STRIP_GET, json!({ "chat": chat })),
    ]);
    assert_eq!(answers[0].as_ref().expect("added")["added"], 1);
    let state: dto::StripState =
        serde_json::from_value(answers[1].clone().expect("a strip")).expect("state");
    assert_eq!(state.rows.len(), 1, "the get ran after the add");
}

// ---- X4c3: the remembered choice about files with location data ----

fn prefs_state(c: &mut Client) -> dto::PrefsState {
    serde_json::from_value(c.ok(method::PREFS_GET, json!({}))).expect("the prefs")
}

/// A located photo in the strip of `chat`, to be sent as the file it is, planned.
fn add_located(c: &mut Client, chat: i64, dir: &Path) -> dto::StripState {
    let photo = write_file(
        dir,
        "place.jpg",
        &kourier_media::sample_located(kourier_media::SampleLocated::Jpeg),
    );
    c.ok(method::STRIP_ADD, json!({ "chat": chat, "paths": [photo] }));
    let row = strip_until(c, chat, "the row", |s| {
        s.rows.len() == 1 && s.rows[0].can_original
    });
    c.ok(
        method::STRIP_AS_FILE,
        json!({ "chat": chat, "id": row.rows[0].id, "asFile": true }),
    );
    strip_until(c, chat, "the located row", |s| {
        s.rows.len() == 1 && s.rows[0].located && s.counts.planned
    })
}

#[test]
fn prefs_get_says_ask_with_the_three_choices_and_their_words() {
    let engine = Engine::start(&[]);
    let mut c = engine.client();
    c.hello();
    let p = prefs_state(&mut c).location_files;
    assert_eq!(p.title, "Files with location data");
    assert_eq!(p.value, "ask");
    let ids: Vec<(&str, &str)> = p
        .choices
        .iter()
        .map(|o| (o.id.as_str(), o.label.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("ask", "Ask each time"),
            ("always", "Always send"),
            ("never", "Never send")
        ]
    );
    assert!(p.choices.iter().all(|o| !o.detail.is_empty()));
}

#[test]
fn setting_never_holds_a_located_file_and_ask_brings_the_question_back() {
    let engine = Engine::start(&[]);
    let (mut c, _m, chat) = ready(&engine);
    let dir = short_tmp();
    let before = add_located(&mut c, chat, dir.path());
    assert!(
        !before.rows[0].reason.contains("Settings"),
        "{}",
        before.rows[0].reason
    );
    let set: dto::PrefsState =
        serde_json::from_value(c.ok(method::PREFS_SET, json!({ "locationFiles": "never" })))
            .expect("state");
    assert_eq!(set.location_files.value, "never");
    assert_eq!(prefs_state(&mut c).location_files.value, "never");
    // The row was computed under "ask": it says what "never" does without any other event
    // (the strip is published again by the change itself).
    let after = strip_until(&mut c, chat, "the row under never", |s| {
        s.rows.len() == 1 && s.rows[0].reason.contains("Settings")
    });
    assert_eq!(after.counts.sendable, 0, "{:?}", after.counts);
    assert_eq!(send_strip(&mut c, chat, ""), "held");
    // Back to ask: the question comes again, and the row's reason is gone.
    c.ok(method::PREFS_SET, json!({ "locationFiles": "ask" }));
    strip_until(&mut c, chat, "the row under ask", |s| {
        s.rows.len() == 1 && !s.rows[0].reason.contains("Settings") && s.counts.sendable == 1
    });
    assert_eq!(send_strip(&mut c, chat, ""), "asked");
    assert!(strip_now(&mut c, chat).location_question.is_some());
}

#[test]
fn an_unknown_word_changes_nothing_and_an_absent_field_leaves_the_choice() {
    let engine = Engine::start(&[]);
    let mut c = engine.client();
    c.hello();
    c.ok(method::PREFS_SET, json!({ "locationFiles": "always" }));
    for bad in ["sometimes", "Never", "", " ask"] {
        let e = c.call(method::PREFS_SET, json!({ "locationFiles": bad }));
        assert_eq!(
            e.expect_err("refused").0,
            rpc::code::INVALID_PARAMS,
            "{bad:?}"
        );
        assert_eq!(
            prefs_state(&mut c).location_files.value,
            "always",
            "{bad:?}"
        );
    }
    let e = c.call(method::PREFS_SET, json!({ "locationFiles": 3 }));
    assert_eq!(e.expect_err("refused").0, rpc::code::INVALID_PARAMS);
    c.ok(method::PREFS_SET, json!({}));
    c.ok(method::PREFS_SET, json!({ "locationFiles": null }));
    assert_eq!(prefs_state(&mut c).location_files.value, "always");
    // A word the other door takes is parsed the same way there.
    let e = c.call(method::PREFS_GET, json!({ "x": 1 }));
    assert!(e.is_ok(), "an extra field on get is ignored: {e:?}");
}

#[test]
fn a_remembered_dont_send_is_seen_by_prefs_get_and_by_a_second_client() {
    let engine = Engine::start(&[]);
    let (mut a, _ma, chat) = ready(&engine);
    let dir = short_tmp();
    add_located(&mut a, chat, dir.path());
    assert_eq!(send_strip(&mut a, chat, ""), "asked");
    let answer = a.ok(
        method::STRIP_ANSWER_LOCATION,
        json!({ "chat": chat, "answer": "hold", "remember": "never" }),
    );
    assert_eq!(answer["applied"], true);
    assert_eq!(prefs_state(&mut a).location_files.value, "never");
    let mut b = engine.client();
    b.hello();
    assert_eq!(prefs_state(&mut b).location_files.value, "never");
    // An unknown `remember` is refused by the same parse.
    let e = a.call(
        method::STRIP_ANSWER_LOCATION,
        json!({ "chat": chat, "answer": "hold", "remember": "maybe" }),
    );
    assert_eq!(e.expect_err("refused").0, rpc::code::INVALID_PARAMS);
}
