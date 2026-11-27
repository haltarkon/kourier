//! The hub: one thread that owns every view-model source and every client's state.
//!
//! Sources (round 4, "One source per open chat"): slot 0 is the chat list's `CoreSource`; each
//! chat that some client has open gets a slot of its own whose `CoreSource` has that chat open,
//! shared by every client that opened it. The view model stays as it is: each source asks the
//! core its own queries, and the hub routes the answers back:
//! - a source's `Query` token gets `model + slot * SLOT_STRIDE`; the answer's token says the
//!   slot and loses the offset again before that source sees it;
//! - every other event goes to every source;
//! - the sources' own `SetPresence` is dropped: the hub tells the core one presence for all
//!   windows, from the clients' focus reports (the focused window's active chat is visible, its
//!   other visible chats are `shown`); each chat source hears it has focus only while it is
//!   the focused window's active chat, so only that one marks read.
//!
//! After each batch of messages the dirty slots are read again and diffed against what was sent
//! last; the diffs go to the clients that subscribed.
//!
//! Linking (X2): the list's source (slot 0) runs the link, for ONE client at a time (the
//! linker); its page goes to that client alone as `login.view`. The client that leaves, or says
//! `login.cancel`, ends its link. The networks offered are those a link can start on now without
//! a warning first (Signal; the fake one in fixture mode): an experimental network's risk notice
//! is a later step.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use kourier_app::facade::{QueryToken, UiCommand, UiEvent};
use kourier_app::{AppHandle, NetworkInfo};
use kourier_model::{ConversationId, MessageId, NetworkKind};
use kourier_viewmodel::login::network_choices;
use kourier_viewmodel::{
    AvatarUrls, Calendar, Changes, ConversationFilter, CoreSource, CoreSourceConfig, FixedOffset,
    NetworkChoice, NetworkEntry, SourceError, UiSource,
};
use kourier_wire::dto::{self, FocusParams};
use kourier_wire::rpc::{self, Incoming, RpcError};
use kourier_wire::{PROTOCOL, error, method};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::convert;

/// The query-model offset of one slot (the view model's model ids are far below it).
pub const SLOT_STRIDE: u32 = 1000;

/// How often a source with timers (typing, the line under a message on its way) is ticked.
const TICK: Duration = Duration::from_secs(1);

/// What reaches the hub.
pub enum HubMsg {
    /// A client connected; frames for it go to `tx`.
    Joined {
        /// Its number.
        conn: u32,
        /// Its writer.
        tx: Sender<Vec<u8>>,
    },
    /// A client sent a message body.
    Body {
        /// Who.
        conn: u32,
        /// The JSON.
        body: Vec<u8>,
    },
    /// A client left (or its stream broke).
    Gone {
        /// Who.
        conn: u32,
    },
    /// A core event.
    Event(Box<UiEvent>),
    /// The event channel lagged: everything is read again.
    Lagged,
    /// The core's event channel closed.
    CoreClosed,
    /// SIGTERM or SIGINT: stop in order.
    Stop,
}

/// The hub's settings.
pub struct HubConfig {
    /// The profile's name (for `hello`).
    pub profile: String,
    /// How long the engine stays without clients.
    pub grace: Duration,
}

struct Conn {
    tx: Sender<Vec<u8>>,
    hello: bool,
    chats: bool,
    open: BTreeSet<ConversationId>,
    focus: FocusParams,
    /// When it last said it has focus (the newest focused client is the focused one).
    focus_seq: u64,
}

struct Slot {
    source: CoreSource,
    chat: Option<ConversationId>,
    subs: BTreeSet<u32>,
    rows: Vec<dto::MessageRow>,
    header: Option<dto::ChatHeader>,
    paging: dto::Paging,
    dirty: bool,
}

impl Slot {
    fn mark(&mut self, ch: Changes) {
        if ch.any() {
            self.dirty = true;
        }
    }
}

/// The hub.
pub struct Hub {
    app: AppHandle,
    cfg: HubConfig,
    slots: Vec<Option<Slot>>,
    by_chat: HashMap<ConversationId, usize>,
    conns: BTreeMap<u32, Conn>,
    list: Vec<dto::ChatRow>,
    accounts: Vec<dto::Account>,
    unread_total: u32,
    presence: Option<(bool, Option<ConversationId>, Vec<ConversationId>)>,
    focus_seq: u64,
    idle_since: Option<Instant>,
    stop: Option<&'static str>,
    /// The networks of this start, as every source is given them.
    choices: Vec<NetworkChoice>,
    /// What `hello` offers to link on.
    linkable: Vec<dto::LinkNetwork>,
    /// The client whose link runs (slot 0's login).
    linker: Option<u32>,
    /// The link page as it was sent to the linker last.
    login: Option<dto::LoginView>,
}

struct Avatars(AppHandle);

impl AvatarUrls for Avatars {
    fn url(
        &self,
        account: &kourier_model::AccountUuid,
        avatar: &kourier_model::BlobRef,
    ) -> Option<String> {
        self.0.avatar_url(account, avatar)
    }
}

/// The local time zone's offset (glibc's `localtime_r`).
struct LocalCalendar;

impl Calendar for LocalCalendar {
    fn utc_offset_s(&self, ts_ms: i64) -> i32 {
        let t = ts_ms.div_euclid(1000) as libc::time_t;
        // SAFETY: an all-zero `tm` is a valid value of the plain C struct.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are valid for the call; localtime_r is thread-safe.
        let r = unsafe { libc::localtime_r(&t, &mut tm) };
        if r.is_null() { 0 } else { tm.tm_gmtoff as i32 }
    }
}

fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The networks of this start, built as the Qt front-end builds them (`kourier-qt` `choices`):
/// the registered ones on, the experimental ones of this build that are off listed as off. A
/// network this build cannot log in to is left out: nothing here could link it.
fn choices(app: &AppHandle) -> Vec<NetworkChoice> {
    let entry = |n: &NetworkInfo, on: bool| NetworkEntry {
        kind: n.kind,
        flows: n
            .flows
            .iter()
            .map(|f| (f.id.clone(), f.label.clone()))
            .collect(),
        experimental: n.experimental,
        risk_notice: n
            .risk_notice
            .as_ref()
            .map(|r| (r.title.clone(), r.body.clone())),
        history_transfer: n.history_transfer,
        history: n.history,
        on,
        receipts_always_sent: n.receipts_always_sent,
        missing: None,
    };
    let entries: Vec<NetworkEntry> = app
        .networks()
        .iter()
        .map(|n| entry(n, true))
        .chain(app.networks_off().iter().map(|n| entry(n, false)))
        .collect();
    network_choices(&entries, app.is_fixture())
}

/// Whether a link on `n` may start from a client: on at this start, and no warning to accept
/// first (the risk notice of an experimental network is not built here yet).
fn linkable(n: &NetworkChoice) -> bool {
    n.available && n.on && !n.experimental && !n.asks_first
}

/// A source of `slot`: its queries carry the slot in their token; presence is the hub's.
fn new_source(app: &AppHandle, slot: usize, networks: Vec<NetworkChoice>) -> CoreSource {
    let fixture = app.fixture();
    // The fixture's core clock runs from its start instant: arrivals get sensible times.
    let now: Box<dyn Fn() -> i64> = if fixture.is_some() {
        let core = app.clone();
        Box::new(move || core.core_now_ms())
    } else {
        Box::new(system_now_ms)
    };
    // Fixture runs must not depend on the machine's time zone.
    let calendar: Box<dyn Calendar> = if app.is_fixture() {
        Box::new(FixedOffset(0))
    } else {
        Box::new(LocalCalendar)
    };
    let config = CoreSourceConfig {
        now,
        calendar,
        // The list's source links new accounts (X2); every source knows the same networks.
        networks,
        hostname: app.hostname().to_owned(),
        demo: fixture.and_then(|f| f.demo_conversation),
    };
    let sink = app.clone();
    let offset = slot as u32 * SLOT_STRIDE;
    let mut source = CoreSource::new(
        Box::new(move |cmd: UiCommand| match cmd {
            UiCommand::Query { token, query } => sink
                .send(UiCommand::Query {
                    token: QueryToken {
                        model: token.model + offset,
                        generation: token.generation,
                    },
                    query,
                })
                .is_ok(),
            UiCommand::SetPresence { .. } | UiCommand::UiReady => true,
            other => sink.send(other).is_ok(),
        }),
        config,
    );
    source.set_avatar_urls(Box::new(Avatars(app.clone())));
    source
}

fn params<T: DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    let v = if v.is_null() {
        Value::Object(Default::default())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| RpcError::params(&e))
}

type Answer = Result<Value, RpcError>;

fn ok(v: impl Serialize) -> Answer {
    serde_json::to_value(v).map_err(|e| RpcError::new(rpc::code::INTERNAL_ERROR, e.to_string()))
}

impl Hub {
    /// A hub over `app` (call on the thread that runs it: the sources stay there).
    pub fn new(app: AppHandle, cfg: HubConfig) -> Self {
        let choices = choices(&app);
        let linkable = choices
            .iter()
            .filter(|n| linkable(n))
            .map(convert::link_network)
            .collect();
        let mut list = new_source(&app, 0, choices.clone());
        let first = list.reload();
        let mut slot = Slot {
            source: list,
            chat: None,
            subs: BTreeSet::new(),
            rows: Vec::new(),
            header: None,
            paging: dto::Paging::default(),
            dirty: true,
        };
        slot.mark(first);
        // There is no first frame to wait for: backends may connect now (§8.2 step 4).
        let _ = app.send(UiCommand::UiReady);
        Self {
            app,
            cfg,
            slots: vec![Some(slot)],
            by_chat: HashMap::new(),
            conns: BTreeMap::new(),
            list: Vec::new(),
            accounts: Vec::new(),
            unread_total: 0,
            presence: None,
            focus_seq: 0,
            idle_since: Some(Instant::now()),
            stop: None,
            choices,
            linkable,
            linker: None,
            login: None,
        }
    }

    /// Runs until a client stops the engine, the grace time passes without clients, or the
    /// core ends; returns why (`stop`, `idle`, `core`).
    pub fn run(mut self, rx: Receiver<HubMsg>) -> &'static str {
        self.apply_presence();
        self.flush();
        loop {
            let wait = self.next_wait();
            match rx.recv_timeout(wait) {
                Ok(msg) => {
                    self.handle(msg);
                    // A batch: what is queued now, then one flush.
                    for _ in 0..256 {
                        match rx.try_recv() {
                            Ok(msg) => self.handle(msg),
                            Err(_) => break,
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.stop = self.stop.or(Some("core")),
            }
            self.tick();
            self.flush();
            if self.stop.is_none()
                && self.conns.is_empty()
                && self
                    .idle_since
                    .is_some_and(|t| t.elapsed() >= self.cfg.grace)
            {
                self.stop = Some("idle");
            }
            if let Some(reason) = self.stop {
                tracing::info!(reason, "engine stops");
                let bye = rpc::notification(
                    method::ENGINE_CLOSING,
                    &dto::EngineClosing {
                        reason: reason.to_owned(),
                    },
                );
                for c in self.conns.values() {
                    let _ = c.tx.send(bye.clone());
                }
                return reason;
            }
        }
    }

    fn next_wait(&self) -> Duration {
        let mut wait = Duration::from_secs(5);
        if self.slots.iter().flatten().any(|s| s.source.has_timers()) {
            wait = wait.min(TICK);
        }
        if self.conns.is_empty()
            && let Some(t) = self.idle_since
        {
            wait = wait.min(
                self.cfg
                    .grace
                    .saturating_sub(t.elapsed())
                    .max(Duration::from_millis(10)),
            );
        }
        wait
    }

    fn tick(&mut self) {
        for slot in self.slots.iter_mut().flatten() {
            if slot.source.has_timers() {
                let ch = slot.source.tick();
                slot.mark(ch);
            }
        }
    }

    fn handle(&mut self, msg: HubMsg) {
        match msg {
            HubMsg::Joined { conn, tx } => {
                tracing::info!(conn, "client connected");
                self.conns.insert(
                    conn,
                    Conn {
                        tx,
                        hello: false,
                        chats: false,
                        open: BTreeSet::new(),
                        focus: FocusParams::default(),
                        focus_seq: 0,
                    },
                );
                self.idle_since = None;
            }
            HubMsg::Gone { conn } => self.drop_conn(conn),
            HubMsg::Body { conn, body } => self.on_body(conn, &body),
            HubMsg::Event(e) => self.on_event(*e),
            HubMsg::Lagged => {
                for slot in self.slots.iter_mut().flatten() {
                    let ch = slot.source.reload();
                    slot.mark(ch);
                    slot.dirty = true;
                }
            }
            HubMsg::CoreClosed => self.stop = Some("core"),
            HubMsg::Stop => self.stop = Some("signal"),
        }
    }

    fn drop_conn(&mut self, conn: u32) {
        let Some(c) = self.conns.remove(&conn) else {
            return;
        };
        tracing::info!(conn, "client left");
        for chat in c.open {
            self.unsubscribe(conn, chat);
        }
        if self.linker == Some(conn) {
            tracing::info!(conn, "the linking client left: its link stops");
            self.end_link();
        }
        if self.conns.is_empty() {
            self.idle_since = Some(Instant::now());
        }
        self.apply_presence();
    }

    fn on_event(&mut self, e: UiEvent) {
        match e {
            UiEvent::QueryResult { token, result } => {
                let slot = (token.model / SLOT_STRIDE) as usize;
                let e = UiEvent::QueryResult {
                    token: QueryToken {
                        model: token.model % SLOT_STRIDE,
                        generation: token.generation,
                    },
                    result,
                };
                if let Some(Some(s)) = self.slots.get_mut(slot) {
                    let ch = s.source.on_event(&e);
                    s.mark(ch);
                }
            }
            e => {
                for slot in self.slots.iter_mut().flatten() {
                    let ch = slot.source.on_event(&e);
                    slot.mark(ch);
                }
                if let UiEvent::Notify(n) = &e {
                    self.notify(n.conv, n.message, n.mentions_me);
                }
            }
        }
    }

    /// A new message to tell of: to the focused client, else to the one focused last (its
    /// window shows the toast when the user comes back). The desktop's own notification while
    /// no window has focus (decision D3) is a later step.
    fn notify(&mut self, chat: ConversationId, message: MessageId, mentions_me: bool) {
        let Some((_, c)) = self
            .conns
            .iter()
            .filter(|(_, c)| c.hello)
            .max_by_key(|(_, c)| (c.focus.focused, c.focus_seq))
        else {
            return;
        };
        let title = self
            .list
            .iter()
            .find(|r| r.id == chat.0)
            .map(|r| r.title.clone())
            .unwrap_or_default();
        let _ = c.tx.send(rpc::notification(
            method::NOTIFY,
            &dto::NotifyEvent {
                chat: chat.0,
                message: message.0,
                title,
                mentions_me,
            },
        ));
    }

    fn send(&self, conn: u32, body: Vec<u8>) {
        if let Some(c) = self.conns.get(&conn) {
            let _ = c.tx.send(body);
        }
    }

    fn on_body(&mut self, conn: u32, body: &[u8]) {
        match rpc::parse(body) {
            Incoming::Request { id, method, params } => {
                let answer = self.call(conn, &method, params);
                let out = match &answer {
                    Ok(v) => rpc::response(&id, v),
                    Err(e) => rpc::error_response(&id, e),
                };
                self.send(conn, out);
                // `chat.open` answered: a slot that already has rows needs no first diff; one
                // that has none sends its reset when the core answers.
            }
            Incoming::Notification { method, params } => {
                let _ = self.call(conn, &method, params);
            }
            Incoming::Response => {}
            Incoming::Invalid { id, error } => self.send(conn, rpc::error_response(&id, &error)),
        }
    }

    fn call(&mut self, conn: u32, name: &str, p: Value) -> Answer {
        let hello = self.conns.get(&conn).is_some_and(|c| c.hello);
        if name != method::HELLO && !hello {
            return Err(RpcError::new(error::NO_HELLO, "hello first"));
        }
        match name {
            method::HELLO => {
                let p: dto::HelloParams = params(p)?;
                if p.protocol != PROTOCOL {
                    return Err(RpcError::new(
                        error::PROTOCOL,
                        format!("protocol {} wanted, {} offered", PROTOCOL, p.protocol),
                    ));
                }
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.hello = true;
                }
                ok(dto::HelloResult {
                    protocol: PROTOCOL,
                    engine: env!("CARGO_PKG_VERSION").to_owned(),
                    fixture: self.app.is_fixture(),
                    profile: self.cfg.profile.clone(),
                    client_id: conn,
                    accounts: self.accounts.clone(),
                    networks: self.linkable.clone(),
                })
            }
            method::CHATS_SUBSCRIBE => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.chats = true;
                }
                ok(dto::ChatsSubscribeResult {
                    rows: self.list.clone(),
                    unread_total: self.unread_total,
                })
            }
            method::CHATS_UNSUBSCRIBE => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.chats = false;
                }
                ok(dto::Empty {})
            }
            method::CHAT_OPEN => {
                let p: dto::ChatParams = params(p)?;
                let chat = ConversationId(p.chat);
                let slot = self.subscribe(conn, chat);
                self.apply_presence();
                let s = self.slots[slot].as_ref().expect("the slot just made");
                ok(dto::ChatOpenResult {
                    header: s.header.clone(),
                    rows: s.rows.clone(),
                    paging: s.paging,
                    loaded: !s.rows.is_empty(),
                })
            }
            method::CHAT_CLOSE => {
                let p: dto::ChatParams = params(p)?;
                let chat = ConversationId(p.chat);
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.open.remove(&chat);
                }
                self.unsubscribe(conn, chat);
                self.apply_presence();
                ok(dto::Empty {})
            }
            method::CHAT_OLDER => {
                let p: dto::ChatParams = params(p)?;
                let slot = self.chat_slot(ConversationId(p.chat))?;
                let more = slot.source.fetch_older();
                slot.dirty = true;
                ok(serde_json::json!({ "more": more }))
            }
            method::CHAT_SEND => {
                let p: dto::SendParams = params(p)?;
                let chat = ConversationId(p.chat);
                let slot = match self.chat_slot(chat) {
                    Ok(s) => s,
                    Err(_) => self.slots[0].as_mut().expect("the list's slot"),
                };
                let sent = slot
                    .source
                    .send_text(chat, &p.text, p.reply_to.map(MessageId));
                slot.dirty = true;
                match sent {
                    Ok(message) => ok(dto::SendResult {
                        message: message.map(|m| m.0),
                    }),
                    Err(e) => Err(RpcError::new(error::SEND_REFUSED, e.to_string())),
                }
            }
            method::CHAT_MARK_READ => {
                let p: dto::ChatParams = params(p)?;
                let chat = ConversationId(p.chat);
                let slot = match self.chat_slot(chat) {
                    Ok(s) => s,
                    Err(_) => self.slots[0].as_mut().expect("the list's slot"),
                };
                let done = slot.source.mark_read(chat);
                slot.dirty = true;
                ok(serde_json::json!({ "marked": done }))
            }
            method::CLIENT_FOCUS => {
                let p: FocusParams = params(p)?;
                self.focus_seq += 1;
                let seq = self.focus_seq;
                if let Some(c) = self.conns.get_mut(&conn) {
                    if p.focused {
                        c.focus_seq = seq;
                    }
                    c.focus = p;
                }
                self.apply_presence();
                ok(dto::Empty {})
            }
            method::AVATAR_GET => {
                let p: dto::AvatarParams = params(p)?;
                let handle = convert::avatar_handle(&p.key)
                    .ok_or_else(|| RpcError::new(error::NOT_FOUND, "no such avatar"))?;
                // Decrypting blocks: never on the hub's thread.
                let app = self.app.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::Builder::new()
                    .name("engine-avatar".into())
                    .spawn(move || {
                        let _ = tx.send(app.read_avatar(handle));
                    })
                    .map_err(|e| RpcError::new(rpc::code::INTERNAL_ERROR, e.to_string()))?;
                let bytes = rx
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(|_| RpcError::new(error::NOT_FOUND, "avatar not readable"))?
                    .map_err(|_| RpcError::new(error::NOT_FOUND, "avatar not readable"))?;
                let mime = convert::sniff(&bytes)
                    .ok_or_else(|| RpcError::new(error::NOT_FOUND, "not a picture"))?;
                use base64::Engine as _;
                ok(dto::AvatarResult {
                    mime: mime.to_owned(),
                    data: base64::engine::general_purpose::STANDARD.encode(&*bytes),
                })
            }
            method::ENGINE_STOP => {
                self.stop = Some("stop");
                ok(dto::Empty {})
            }
            method::LOGIN_START => {
                let p: dto::LoginStartParams = params(p)?;
                let network = p
                    .network
                    .parse::<NetworkKind>()
                    .ok()
                    .filter(|k| self.linkable.iter().any(|n| n.network == k.as_str()))
                    .ok_or_else(|| {
                        RpcError::new(error::UNAVAILABLE, "this network cannot be linked here")
                    })?;
                if let Some(other) = self.linker
                    && other != conn
                {
                    return Err(RpcError::new(
                        error::LOGIN_BUSY,
                        "another window is linking an account",
                    ));
                }
                let list = self.slots[0].as_mut().expect("the list's slot");
                let view = match list.source.start_login(network) {
                    Ok(v) => v,
                    Err(SourceError::Unavailable) => {
                        return Err(RpcError::new(
                            error::UNAVAILABLE,
                            "this network cannot be linked now",
                        ));
                    }
                    Err(e) => return Err(RpcError::new(error::UNAVAILABLE, e.to_string())),
                };
                list.dirty = true;
                tracing::info!(conn, network = network.as_str(), "link started");
                let view = convert::login_view(&view, network);
                self.linker = Some(conn);
                self.login = Some(view.clone());
                ok(view)
            }
            method::LOGIN_SUBMIT => {
                let p: dto::LoginSubmitParams = params(p)?;
                if self.linker != Some(conn) {
                    return Err(RpcError::new(error::LOGIN_BUSY, "no link of this window"));
                }
                let list = self.slots[0].as_mut().expect("the list's slot");
                let done = list
                    .source
                    .submit_login(p.values.into_iter().map(|v| (v.id, v.value)).collect());
                list.dirty = true;
                done.map_err(|_| {
                    RpcError::new(error::UNAVAILABLE, "the link asks for nothing now")
                })?;
                ok(dto::Empty {})
            }
            method::LOGIN_CANCEL => {
                if self.linker == Some(conn) {
                    tracing::info!(conn, "link cancelled");
                    self.end_link();
                }
                ok(dto::Empty {})
            }
            _ => Err(RpcError::new(
                rpc::code::METHOD_NOT_FOUND,
                format!("no method {name}"),
            )),
        }
    }

    /// The linker's link ends: the source stops it (or only forgets it once it is done or
    /// failed), and no page goes to anyone.
    fn end_link(&mut self) {
        if let Some(list) = self.slots[0].as_mut() {
            list.source.cancel_login();
            list.dirty = true;
        }
        self.linker = None;
        self.login = None;
    }

    /// The link page to the linker when it changed. `done` is sent, then the link is forgotten
    /// and `null` follows: the new account and its chats come as for every client.
    fn flush_login(&mut self) {
        let Some(conn) = self.linker else { return };
        let Some(list) = self.slots[0].as_ref() else {
            return;
        };
        let network = list.source.login_network();
        let view = list
            .source
            .login_view()
            .zip(network)
            .map(|(v, n)| convert::login_view(&v, n));
        if view != self.login {
            tracing::debug!(
                conn,
                kind = view.as_ref().map(|v| v.kind.as_str()),
                "link page"
            );
            self.send(
                conn,
                rpc::notification(
                    method::LOGIN_VIEW,
                    &dto::LoginViewEvent { view: view.clone() },
                ),
            );
        }
        match view {
            Some(v) if v.kind == "done" => {
                tracing::info!(conn, "link done");
                self.end_link();
                self.send(
                    conn,
                    rpc::notification(method::LOGIN_VIEW, &dto::LoginViewEvent { view: None }),
                );
            }
            Some(v) => self.login = Some(v),
            None => {
                self.linker = None;
                self.login = None;
            }
        }
    }

    fn chat_slot(&mut self, chat: ConversationId) -> Result<&mut Slot, RpcError> {
        self.by_chat
            .get(&chat)
            .and_then(|i| self.slots[*i].as_mut())
            .ok_or_else(|| RpcError::new(error::UNKNOWN_CHAT, "the chat is not open"))
    }

    /// `conn` opens `chat`: its slot (made now when no client had it open).
    fn subscribe(&mut self, conn: u32, chat: ConversationId) -> usize {
        if let Some(c) = self.conns.get_mut(&conn) {
            c.open.insert(chat);
        }
        if let Some(&i) = self.by_chat.get(&chat) {
            if let Some(s) = self.slots[i].as_mut() {
                s.subs.insert(conn);
            }
            return i;
        }
        let i = self
            .slots
            .iter()
            .skip(1)
            .position(Option::is_none)
            .map_or(self.slots.len(), |p| p + 1);
        let mut source = new_source(&self.app, i, self.choices.clone());
        let mut ch = source.reload();
        ch.merge(source.open_conversation(Some(chat)));
        let mut slot = Slot {
            source,
            chat: Some(chat),
            subs: BTreeSet::from([conn]),
            rows: Vec::new(),
            header: None,
            paging: dto::Paging::default(),
            dirty: true,
        };
        slot.mark(ch);
        // The header from the list's row at once (the source seeds it from its own list,
        // which it has not read yet).
        slot.header = self.slots[0]
            .as_ref()
            .and_then(|s| s.source.chat(chat))
            .map(|h| convert::header(&h));
        if i == self.slots.len() {
            self.slots.push(Some(slot));
        } else {
            self.slots[i] = Some(slot);
        }
        self.by_chat.insert(chat, i);
        tracing::info!(slot = i, "chat source opened");
        i
    }

    fn unsubscribe(&mut self, conn: u32, chat: ConversationId) {
        let Some(&i) = self.by_chat.get(&chat) else {
            return;
        };
        let empty = match self.slots[i].as_mut() {
            Some(s) => {
                s.subs.remove(&conn);
                s.subs.is_empty()
            }
            None => true,
        };
        if empty {
            self.by_chat.remove(&chat);
            if let Some(mut s) = self.slots[i].take() {
                let _ = s.source.open_conversation(None);
            }
            tracing::info!(slot = i, "chat source closed");
        }
    }

    fn apply_presence(&mut self) {
        let focused = self
            .conns
            .values()
            .filter(|c| c.hello && c.focus.focused)
            .max_by_key(|c| c.focus_seq);
        let any = focused.is_some();
        let active = focused
            .and_then(|c| c.focus.active_chat)
            .map(ConversationId);
        // The core's rule for `shown`: every other chat on screen, sorted, no duplicates,
        // never the visible one.
        let mut shown: Vec<ConversationId> = focused
            .map(|c| {
                c.focus
                    .visible_chats
                    .iter()
                    .copied()
                    .filter(|v| Some(*v) != active.map(|a| a.0))
                    .map(ConversationId)
                    .collect()
            })
            .unwrap_or_default();
        shown.sort();
        shown.dedup();
        for slot in self.slots.iter_mut().skip(1).flatten() {
            let mine = any && slot.chat == active;
            let ch = slot.source.set_presence(mine, true);
            slot.mark(ch);
        }
        let now = (any, active, shown);
        if self.presence.as_ref() != Some(&now) {
            self.presence = Some(now.clone());
            let _ = self.app.send(UiCommand::SetPresence {
                focused: any,
                visible: active,
                shown: now.2,
            });
        }
    }

    /// Reads the dirty slots again and sends what changed.
    fn flush(&mut self) {
        self.flush_login();
        if let Some(list) = self.slots[0].as_mut()
            && list.dirty
        {
            list.dirty = false;
            let accounts: Vec<dto::Account> = list
                .source
                .accounts()
                .iter()
                .map(convert::account)
                .collect();
            let rows: Vec<dto::ChatRow> = list
                .source
                .conversations(&ConversationFilter::default())
                .iter()
                .map(convert::chat_row)
                .collect();
            let unread = list.source.unread_total();
            if accounts != self.accounts {
                self.accounts = accounts;
                let body = rpc::notification(
                    method::ACCOUNTS_CHANGED,
                    &dto::AccountsChanged {
                        accounts: self.accounts.clone(),
                    },
                );
                for c in self.conns.values().filter(|c| c.hello) {
                    let _ = c.tx.send(body.clone());
                }
            }
            let ops = convert::list_diff(&self.list, &rows, |r| r.id);
            if !ops.is_empty() || unread != self.unread_total {
                self.unread_total = unread;
                let body = rpc::notification(
                    method::CHATS_DIFF,
                    &dto::ChatsDiff {
                        ops,
                        unread_total: unread,
                    },
                );
                for c in self.conns.values().filter(|c| c.chats) {
                    let _ = c.tx.send(body.clone());
                }
            }
            self.list = rows;
        }
        for slot in self.slots.iter_mut().skip(1).flatten() {
            if !slot.dirty {
                continue;
            }
            slot.dirty = false;
            let Some(chat) = slot.chat else { continue };
            let header = slot.source.chat(chat).map(|h| convert::header(&h));
            if header.is_some() && header != slot.header {
                slot.header = header;
                let body = rpc::notification(
                    method::CHAT_HEADER,
                    &dto::ChatHeaderEvent {
                        chat: chat.0,
                        header: slot.header.clone(),
                    },
                );
                for conn in &slot.subs {
                    if let Some(c) = self.conns.get(conn) {
                        let _ = c.tx.send(body.clone());
                    }
                }
            }
            // The view model's timeline is newest first; the wire's is oldest first.
            let rows: Vec<dto::MessageRow> = slot
                .source
                .timeline(chat)
                .iter()
                .rev()
                .map(convert::message_row)
                .collect();
            let p = slot.source.paging();
            let paging = dto::Paging {
                has_older: p.has_older,
                has_newer: p.has_newer,
                loading: p.loading,
            };
            let ops = convert::list_diff(&slot.rows, &rows, |r| r.key.clone());
            if !ops.is_empty() || paging != slot.paging {
                slot.paging = paging;
                let body = rpc::notification(
                    method::CHAT_DIFF,
                    &dto::ChatDiff {
                        chat: chat.0,
                        ops,
                        paging,
                    },
                );
                for conn in &slot.subs {
                    if let Some(c) = self.conns.get(conn) {
                        let _ = c.tx.send(body.clone());
                    }
                }
            }
            slot.rows = rows;
        }
    }
}
