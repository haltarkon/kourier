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
//! `login.cancel`, ends its link. The networks offered (X4d): Signal, the fake one in fixture
//! mode and WhatsApp, on or off, each as its row shows it under the PREFERENCE (`hello`'s
//! `networks`); Telegram and Threema never ([`NOT_LINKED_HERE`]). `login.start` on a network that
//! asks first answers its warning (a page of the kind `risk`) to that client and starts nothing;
//! `login.accept` from the same client goes on: the network on, its link starts; off, the hub
//! turns it on in the profile's preferences, asks the app for a restart and stops with the reason
//! `restart` (`lib.rs` then replaces the process by a new engine on the same socket).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use kourier_app::facade::{
    ChatMediaQuery, MediaCursor, MediaKind, Query, QueryData, QueryToken, TimelineAnchor,
    TimelineQuery, UiCommand, UiEvent,
};
use kourier_app::{AppHandle, NetworkInfo, NotificationContent};
use kourier_model::{AttachmentId, ConversationId, MessageId, NetworkKind};
use kourier_viewmodel::i18n::trc;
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
use crate::media::{ANSWER_TIMEOUT, DecodePool, Job, QUEUE, WORKERS, look_at_copy};
use crate::opens::{Looked, Opens};

mod strip;
pub use strip::StripNews;

/// The query-model offset of one slot (the view model's model ids are far below it).
pub const SLOT_STRIDE: u32 = 1000;

/// The stop reason of an accepted warning that turned a network on: the engine replaces itself
/// (`engine.closing`'s `reason`).
pub const RESTART: &str = "restart";

/// The most attachments one `chat.media` page holds.
const MAX_MEDIA_LIMIT: u32 = 200;

/// How long a `media.save` call may wait for its answer (a big file is decrypted into the
/// folder). The core answers saves in the order they were sent, so a call that timed out keeps
/// its place in [`Hub::saves`] until its answer comes (or [`SAVE_KEEP`] passes): a later save of
/// the same attachment must never take an older save's answer.
const SAVE_TIMEOUT: Duration = Duration::from_secs(600);
/// How long an unanswered save keeps its place in [`Hub::saves`]: long past any save the core
/// still works on, so only an answer that will never come (the core lost it) is given up. After
/// a lagged event channel, whose lost events may hold answers, a waiting save keeps its place
/// for [`SAVE_TIMEOUT`] more at most.
const SAVE_KEEP: Duration = Duration::from_secs(3600);
/// How long `media.open` may take: the core decrypts the whole file into tmpfs, one open after
/// another, so a big video (or opens queued behind it) needs more than a thumbnail's 10 s.
const OPEN_TIMEOUT: Duration = Duration::from_secs(120);

/// The most copies one client holds open or waits for.
const MAX_OPENS_PER_CLIENT: usize = 256;

/// The most `media.save` calls in flight for all clients together.
const MAX_SAVES: usize = 64;

/// How often a source with timers (typing, the line under a message on its way) is ticked.
const TICK: Duration = Duration::from_secs(1);

/// The most bytes of frames that may wait for one client's writer. A client that stops reading
/// (a paused extension host) while it has many `media.thumb` calls out would otherwise queue
/// up to 258 answers of 16 MiB each: past this it is let go (its socket is closed) and its
/// copies are released as for any client that leaves.
pub const MAX_QUEUED_BYTES: usize = 64 * 1024 * 1024;

/// The way to a client's writer thread: a queue that counts the bytes waiting in it.
#[derive(Clone)]
pub struct ClientTx {
    tx: Sender<Vec<u8>>,
    queued: Arc<std::sync::atomic::AtomicUsize>,
    over: Arc<AtomicBool>,
    budget: usize,
    /// The client's socket, shut down when it goes over its budget: its writer may be blocked
    /// in a write the client never reads, and only the shutdown ends that write and lets the
    /// reader see the end (so the hub's leave path runs).
    closer: Option<Arc<std::os::unix::net::UnixStream>>,
}

impl ClientTx {
    /// A queue for one client: the sender, and the receiver for its writer. The writer calls
    /// [`ClientRx::next`].
    pub fn pair(budget: usize) -> (Self, ClientRx) {
        let (tx, rx) = std::sync::mpsc::channel();
        let queued = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let over = Arc::new(AtomicBool::new(false));
        (
            Self {
                tx,
                queued: Arc::clone(&queued),
                over: Arc::clone(&over),
                budget,
                closer: None,
            },
            ClientRx { rx, queued, over },
        )
    }

    /// The same queue, shutting `stream` (a clone of the client's socket) down when the client
    /// goes over its budget.
    pub fn closing(mut self, stream: std::os::unix::net::UnixStream) -> Self {
        self.closer = Some(Arc::new(stream));
        self
    }

    /// Queues `body`; `false` when the client is gone or is over its budget (it is let go).
    pub fn send(&self, body: Vec<u8>) -> bool {
        if self.over.load(Ordering::Relaxed) {
            return false;
        }
        let len = body.len();
        let before = self.queued.fetch_add(len, Ordering::Relaxed);
        // One frame that alone is over the budget still goes when nothing waits.
        if before > 0 && before.saturating_add(len) > self.budget {
            self.queued.fetch_sub(len, Ordering::Relaxed);
            self.over.store(true, Ordering::Relaxed);
            tracing::warn!("a client does not read: it is let go");
            if let Some(stream) = &self.closer {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            return false;
        }
        if self.tx.send(body).is_err() {
            self.queued.fetch_sub(len, Ordering::Relaxed);
            return false;
        }
        true
    }

    /// Bytes waiting for the writer.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.queued.load(Ordering::Relaxed)
    }

    /// Whether the client was let go for not reading.
    #[cfg(test)]
    pub fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

/// The writer's end of a [`ClientTx`].
pub struct ClientRx {
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    queued: Arc<std::sync::atomic::AtomicUsize>,
    over: Arc<AtomicBool>,
}

impl ClientRx {
    /// The next frame, waiting for it; `None` when the hub let the client go or it is over its
    /// budget (what waits is dropped).
    pub fn next(&self) -> Option<Vec<u8>> {
        let body = self.rx.recv().ok()?;
        self.queued.fetch_sub(body.len(), Ordering::Relaxed);
        if self.over.load(Ordering::Relaxed) {
            return None;
        }
        Some(body)
    }
}

/// What reaches the hub.
pub enum HubMsg {
    /// A client connected; frames for it go to `tx`.
    Joined {
        /// Its number.
        conn: u32,
        /// Its writer.
        tx: ClientTx,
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
    /// A notification's author and preview were read from the core: it goes out now.
    Notified(Box<ReadyNotice>),
    /// A request that was answered off the hub's thread (a decode, a query): the answer goes
    /// to the client that asked, unless it left or the answer came too late.
    Answered {
        /// What [`Deferred::add`] gave the request.
        ticket: u64,
        /// The answer.
        answer: Answer,
    },
    /// The paths of a request were checked off the hub's thread (X4c1): it runs now, or is
    /// refused with `result`, and the requests that waited behind it follow.
    Prechecked {
        /// Who asked.
        conn: u32,
        /// The request's id.
        id: Value,
        /// The method.
        method: String,
        /// Its parameters.
        params: Value,
        /// Whether the paths passed.
        result: Result<(), RpcError>,
    },
    /// A strip's look at files or a folder job's report (X4c1).
    Strip {
        /// The client that owns the strip.
        conn: u32,
        /// The chat.
        chat: ConversationId,
        /// What happened.
        news: StripNews,
    },
}

/// A new-message notification with what the core says of the message.
pub struct ReadyNotice {
    chat: ConversationId,
    message: MessageId,
    mentions_me: bool,
    /// The chat's title by the core, when the list has none.
    title: String,
    author: String,
    preview: String,
}

/// The hub's settings.
pub struct HubConfig {
    /// The profile's name (for `hello`).
    pub profile: String,
    /// How long the engine stays without clients.
    pub grace: Duration,
    /// This run is a fixture that a restart started with WhatsApp on
    /// ([`crate::FIXTURE_WHATSAPP_ON`]): it never restarts for WhatsApp again.
    pub fixture_whatsapp_on: bool,
    /// `--fixture-busy`: its work shows up a moment after the start. A plain accept before
    /// that answers UNAVAILABLE instead of restarting, so a test can poll it (nothing written).
    pub fixture_busy: bool,
}

/// What the hub keeps of one client's use of media: `gone` tells the decode pool to skip its
/// queued work once it left. The copies it holds open are in [`Hub::opens`].
#[derive(Default)]
struct ClientMedia {
    /// Set when the client left.
    gone: Arc<AtomicBool>,
}

struct Conn {
    media: ClientMedia,
    tx: ClientTx,
    hello: bool,
    chats: bool,
    open: BTreeSet<ConversationId>,
    focus: FocusParams,
    /// When it last said it has focus (the newest focused client is the focused one).
    focus_seq: u64,
    /// The network whose warning `login.start` answered this client last: the one
    /// `login.accept` may go on with (nothing else is accepted).
    risk_asked: Option<NetworkKind>,
    /// A path check of one of its requests runs off the hub's thread: the requests after it
    /// wait here, so a client's calls are still taken in order.
    gate: bool,
    queued: std::collections::VecDeque<(Value, String, Value)>,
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
    /// The client whose link runs (slot 0's login).
    linker: Option<u32>,
    /// The link page as it was sent to the linker last.
    login: Option<dto::LoginView>,
    /// The hub's own inbox, for answers of reads that run off its thread.
    feed: Option<Sender<HubMsg>>,
    /// The decode threads of `media.thumb` (made with the feed).
    pool: Option<DecodePool>,
    /// The requests whose answer comes later.
    deferred: Deferred,
    /// `media.facts` asks in flight, oldest first: the attachment and the request's ticket.
    facts: Vec<(AttachmentId, u64)>,
    /// The `media.open` requests and the copies every client holds (one `MediaRequests` for
    /// all clients: the core's answers name only the attachment).
    opens: Opens,
    /// `media.save` calls in flight, oldest first, with the instant the entry is given up
    /// ([`SAVE_KEEP`]). The core answers saves in the order they were sent and names only the
    /// attachment, so the answer belongs to the oldest call for it; an entry whose ticket is
    /// gone (timeout, client left) still takes its answer.
    saves: std::collections::VecDeque<(AttachmentId, u64, Instant)>,
    /// The profile's media directory: every copy `media.open` hands out lies inside it.
    media_dir: std::path::PathBuf,
    /// The composer's file strips, one per (client, chat) (X4c1, C1).
    strips: HashMap<(u32, ConversationId), strip::Machine>,
    /// The free list of strip origins.
    origins: strip::Origins,
    /// The folder jobs of every strip (entry ids are disjoint by origin).
    folder_jobs: kourier_app::attach::FolderJobs,
    /// `SendFiles` requests by the strip that sent them (C2): refusals and finished sends
    /// go to that client only.
    requests: HashMap<u64, (u32, ConversationId)>,
    /// The pasted files of sends whose strip went away (its client left) before the core
    /// answered: released at that request's end.
    orphans: kourier_viewmodel::files::composer::PastedOut,
    /// The path checks (off the hub's thread).
    guard: strip::PathGuard,
    /// The request being run had its paths checked already (`on_prechecked`).
    paths_checked: bool,
    /// Counts the sources made, so a request id never repeats in the engine's life (C2).
    generation: u64,
    /// The open `strip.paste` uploads by token: the strip that owns each (C3).
    uploads: HashMap<u64, (u32, ConversationId)>,
}

/// A request that waits for its answer.
struct Waiting {
    conn: u32,
    id: Value,
    deadline: Instant,
}

/// The requests whose answer comes later, by ticket. A request that is not answered within its
/// time is answered "unavailable" by [`Deferred::expired`]; the late answer finds no ticket.
#[derive(Default)]
struct Deferred {
    next: u64,
    waiting: HashMap<u64, Waiting>,
}

impl Deferred {
    /// A new ticket for the request `id` of `conn`, due within `within`.
    fn add(&mut self, conn: u32, id: Value, within: Duration) -> u64 {
        self.next += 1;
        self.waiting.insert(
            self.next,
            Waiting {
                conn,
                id,
                deadline: Instant::now() + within,
            },
        );
        self.next
    }

    fn take(&mut self, ticket: u64) -> Option<Waiting> {
        self.waiting.remove(&ticket)
    }

    /// Forgets what `conn` waits for.
    fn forget(&mut self, conn: u32) {
        self.waiting.retain(|_, w| w.conn != conn);
    }

    /// The requests past their time, removed, with their tickets.
    fn expired(&mut self, now: Instant) -> Vec<(u64, Waiting)> {
        let due: Vec<u64> = self
            .waiting
            .iter()
            .filter(|(_, w)| w.deadline <= now)
            .map(|(t, _)| *t)
            .collect();
        due.into_iter()
            .filter_map(|t| self.waiting.remove(&t).map(|w| (t, w)))
            .collect()
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.waiting.values().map(|w| w.deadline).min()
    }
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

/// The networks the engine never offers to link, the ONE place that keeps them out (the lead's
/// decision for X4d): their link pages (Telegram's two-step password and e-mail steps,
/// Threema's emoji) are not built in the extension's link tab, and agents never contact
/// Threema. `login.start` and `login.accept` on one of them are refused like a network that is
/// not in the build.
const NOT_LINKED_HERE: [NetworkKind; 2] = [NetworkKind::Telegram, NetworkKind::Threema];

/// Whether the engine offers `n` to link: in the build and a choice (not one this build cannot
/// log in to), and not kept out ([`NOT_LINKED_HERE`]). Off or on: an experimental network that is
/// off is offered too, its warning turns it on.
fn is_offered(n: &NetworkChoice) -> bool {
    n.available && n.missing.is_none() && !NOT_LINKED_HERE.contains(&n.kind)
}

/// `n` as the PREFERENCE has it (the rule of the Qt front-end, `kourier-qt` `network_risk` and
/// `MainWindow.acceptRisk`): an experimental network counts as on only while `wanted` (the
/// profile's `networks-on` names it), whatever this start registered. A row, the warning's
/// buttons and `login.accept` all go by it.
fn preferred(mut n: NetworkChoice, wanted: bool) -> NetworkChoice {
    if n.experimental && !wanted {
        n.on = false;
    }
    n
}

/// A restart for `network` would loop: this run is a fixture that already asked for WhatsApp
/// on (`--fixture-whatsapp-on`), so a network that is still off after that start means the flag
/// did nothing, and another restart would end the same way.
fn restart_would_loop(fixture_whatsapp_on: bool, network: NetworkKind) -> bool {
    fixture_whatsapp_on && network == NetworkKind::WhatsApp
}

/// Who hears a `chat.notice`. The words of a refused file send go to the client whose
/// request it was (N8), and to nobody when that client has left: nobody else hears them in
/// its place (n1). A notice without a known owner goes to every client with the chat `open`,
/// else to the `focused` one.
fn notice_targets(
    owner: Option<u32>,
    connected: impl Fn(u32) -> bool,
    open: Vec<u32>,
    focused: Option<u32>,
) -> Vec<u32> {
    match owner {
        Some(n) => connected(n).then_some(n).into_iter().collect(),
        None if open.is_empty() => focused.into_iter().collect(),
        None => open,
    }
}

/// A source of `slot`: its queries carry the slot in their token; presence is the hub's.
fn new_source(
    app: &AppHandle,
    slot: usize,
    generation: u64,
    networks: Vec<NetworkChoice>,
) -> CoreSource {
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
    // Request ids of two sources never meet: the hub hears every source's answers (C2).
    source.set_request_origin(generation << 40);
    source
}

/// What the row of `message` offers now, when the slot has it loaded.
fn row_actions(slot: &Slot, message: MessageId) -> Option<dto::MessageActions> {
    let key = format!("m{}", message.0);
    slot.rows.iter().find(|r| r.key == key).map(|r| r.actions)
}

fn params<T: DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    let v = if v.is_null() {
        Value::Object(Default::default())
    } else {
        v
    };
    serde_json::from_value(v).map_err(|e| RpcError::params(&e))
}

/// What a notification shows under the profile's preference: name and message (all three),
/// name only (title and author), hidden (none).
fn shape_notice(
    mode: NotificationContent,
    title: String,
    author: String,
    preview: String,
) -> (String, String, String) {
    match mode {
        NotificationContent::NameAndMessage => (title, author, preview),
        NotificationContent::NameOnly => (title, author, String::new()),
        NotificationContent::Hidden => Default::default(),
    }
}

/// What a call answers: the result, or the error.
pub type Answer = Result<Value, RpcError>;

fn ok(v: impl Serialize) -> Answer {
    serde_json::to_value(v).map_err(|e| RpcError::new(rpc::code::INTERNAL_ERROR, e.to_string()))
}

/// The code of a failed `OpenMedia`: the file is not here (gone, not downloaded) or the core
/// could not do it.
fn open_failure(e: &kourier_app::facade::CoreError) -> i32 {
    use kourier_app::facade::CoreError;
    match e {
        CoreError::Refused { .. } | CoreError::InvalidInput(_) => error::NOT_FOUND,
        _ => error::UNAVAILABLE,
    }
}

/// What a failed `SaveAttachment` answers: "exists" for a taken name, "not found" for a file that
/// is gone, else "save failed" with the kind in words (never a name or a path).
fn save_failure(e: &kourier_app::facade::CoreError) -> RpcError {
    use kourier_app::facade::{CoreError, SaveError};
    match e {
        CoreError::Save(SaveError::Exists) => {
            RpcError::new(error::EXISTS, "a file of that name exists")
        }
        CoreError::Save(SaveError::BadName) => {
            RpcError::new(rpc::code::INVALID_PARAMS, "the file name is not usable")
        }
        CoreError::Save(SaveError::NoFolder) => {
            RpcError::new(error::SAVE_FAILED, "the folder does not exist")
        }
        CoreError::Save(SaveError::NotWritable) => {
            RpcError::new(error::SAVE_FAILED, "the folder is not writable")
        }
        CoreError::Save(SaveError::NoSpace) => {
            RpcError::new(error::SAVE_FAILED, "no space left on the device")
        }
        CoreError::Save(_) => RpcError::new(error::SAVE_FAILED, "the file could not be written"),
        CoreError::Refused { .. } | CoreError::InvalidInput(_) => {
            RpcError::new(error::NOT_FOUND, "the file is not available")
        }
        _ => RpcError::new(error::UNAVAILABLE, "the core could not save the file"),
    }
}

/// `media.save`'s target, checked before the core is asked: the folder is absolute, the name is
/// ONE path component (the writer checks it again).
fn save_target(p: &dto::SaveParams) -> Result<kourier_app::facade::SaveTarget, RpcError> {
    let bad =
        |why: &str| RpcError::new(rpc::code::INVALID_PARAMS, format!("invalid params: {why}"));
    let name = p.name.as_str();
    if name.is_empty()
        || name.len() > 255
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\0')
    {
        return Err(bad("name must be one path component"));
    }
    let dir = std::path::Path::new(&p.dir);
    if !dir.is_absolute() || p.dir.contains('\0') || p.dir.len() > 4096 {
        return Err(bad("dir must be an absolute path"));
    }
    Ok(kourier_app::facade::SaveTarget {
        dir: dir.to_path_buf(),
        name: p.name.clone(),
    })
}

impl Hub {
    /// A hub over `app` (call on the thread that runs it: the sources stay there).
    pub fn new(app: AppHandle, cfg: HubConfig) -> Self {
        let origins = match std::env::var("KOURIER_FIXTURE_STRIP_ORIGINS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
        {
            // Test hook, fixture runs only: a short list, so a test reaches its end.
            Some(n) if app.is_fixture() => strip::Origins::with_max(n),
            _ => strip::Origins::default(),
        };
        let media_dir = app.media_dir().to_path_buf();
        let guard = strip::PathGuard::new(app.clone(), media_dir.clone());
        let folder_jobs = {
            let g = guard.clone();
            kourier_app::attach::FolderJobs::with_check(Arc::new(move |p| g.root(p)))
        };
        let choices = choices(&app);
        let mut list = new_source(&app, 0, 1, choices.clone());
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
            linker: None,
            login: None,
            feed: None,
            pool: None,
            deferred: Deferred::default(),
            facts: Vec::new(),
            opens: Opens::default(),
            saves: std::collections::VecDeque::new(),
            media_dir,
            strips: HashMap::new(),
            origins,
            folder_jobs,
            requests: HashMap::new(),
            orphans: Default::default(),
            guard: guard.clone(),
            paths_checked: false,
            uploads: HashMap::new(),
            generation: 1,
        }
    }

    /// The hub's own inbox: a notification's text is read off the hub's thread and comes back
    /// through it.
    pub fn feed(&mut self, tx: Sender<HubMsg>) {
        self.pool = Some(DecodePool::new(WORKERS, QUEUE, tx.clone()));
        self.feed = Some(tx);
    }

    /// Runs until a client stops the engine, the grace time passes without clients, the core
    /// ends, a signal comes, or an accepted warning turned a network on; returns why (`stop`,
    /// `idle`, `core`, `signal`, `restart`). `before_bye` runs right before `engine.closing` is
    /// sent (the engine removes its socket file there): a client that reads the bye and connects
    /// again at once is refused, never taken by the listener of the engine that is going.
    pub fn run(mut self, rx: Receiver<HubMsg>, before_bye: impl FnOnce()) -> &'static str {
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
                // A call still in flight (a name, a copy, a save, a page of media) is answered
                // now, before the bye: the client learns "closing" from the error, not only
                // from the socket's end.
                let waiting: Vec<u64> = self.deferred.waiting.keys().copied().collect();
                self.fail_tickets(&waiting, error::UNAVAILABLE, "the engine is closing");
                // Every copy a client holds is closed before the core stops.
                let conns: Vec<u32> = self.conns.keys().copied().collect();
                for conn in conns {
                    self.close_copies_of(conn);
                }
                before_bye();
                let bye = rpc::notification(
                    method::ENGINE_CLOSING,
                    &dto::EngineClosing {
                        reason: reason.to_owned(),
                    },
                );
                for c in self.conns.values() {
                    c.tx.send(bye.clone());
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
        if let Some(due) = self.deferred.next_deadline() {
            wait = wait.min(
                due.saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(10)),
            );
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
        // A save whose answer will not come (lost with a lagged channel, say) does not hold its
        // place for ever.
        let now = Instant::now();
        self.saves.retain(|(_, _, deadline)| *deadline > now);
        self.expire_uploads();
        for (ticket, w) in self.deferred.expired(Instant::now()) {
            // An open that ran out of time closes the copy it may already hold.
            if let Some(attachment) = self.opens.expired(ticket) {
                self.close_media(attachment);
            }
            let e = RpcError::new(error::UNAVAILABLE, "no answer in time");
            self.send(w.conn, rpc::error_response(&w.id, &e));
        }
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
                        media: ClientMedia::default(),
                        tx,
                        hello: false,
                        chats: false,
                        open: BTreeSet::new(),
                        focus: FocusParams::default(),
                        focus_seq: 0,
                        risk_asked: None,
                        gate: false,
                        queued: std::collections::VecDeque::new(),
                    },
                );
                self.idle_since = None;
            }
            HubMsg::Gone { conn } => self.drop_conn(conn),
            HubMsg::Body { conn, body } => self.on_body(conn, &body),
            HubMsg::Event(e) => self.on_event(*e),
            HubMsg::Lagged => {
                // Answers of opens and saves may be among the lost events.
                let lost = self.opens.on_lagged();
                self.fail_tickets(&lost, error::UNAVAILABLE, "events were lost, ask again");
                // The calls fail, but their entries keep their place until the save's own
                // timeout: the core answers saves in order, and a save whose answer was lost
                // may still be queued, so a late answer must not go to the retry.
                let saves: Vec<u64> = self.saves.iter().map(|(_, t, _)| *t).collect();
                self.fail_tickets(&saves, error::UNAVAILABLE, "events were lost, ask again");
                let soon = Instant::now() + SAVE_TIMEOUT;
                for (_, _, keep_until) in &mut self.saves {
                    *keep_until = (*keep_until).min(soon);
                }
                for slot in self.slots.iter_mut().flatten() {
                    let ch = slot.source.reload();
                    slot.mark(ch);
                    slot.dirty = true;
                }
            }
            HubMsg::CoreClosed => self.stop = Some("core"),
            HubMsg::Stop => self.stop = Some("signal"),
            HubMsg::Notified(n) => self.deliver_notice(*n),
            HubMsg::Answered { ticket, answer } => self.answer_later(ticket, &answer),
            HubMsg::Strip { conn, chat, news } => self.on_strip_news(conn, chat, news),
            HubMsg::Prechecked {
                conn,
                id,
                method,
                params,
                result,
            } => self.on_prechecked(conn, id, method, params, result),
        }
    }

    fn drop_conn(&mut self, conn: u32) {
        let Some(c) = self.conns.remove(&conn) else {
            return;
        };
        tracing::info!(conn, "client left");
        // Queued decodes for it are skipped; its answers are dropped; its open copies close.
        c.media.gone.store(true, Ordering::Relaxed);
        self.deferred.forget(conn);
        self.drop_strips_of(conn);
        self.close_copies_of(conn);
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
                    let drain = ch.files || ch.plan;
                    let chat = s.chat.filter(|_| ch.header);
                    s.mark(ch);
                    if drain {
                        self.drain_slot(slot);
                    }
                    if let Some(chat) = chat {
                        self.refresh_rules(chat);
                    }
                }
            }
            // The answers of `media.open` and `media.save` name only the attachment and belong to
            // ONE client's call: they are handled here, once, and never reach the sources
            // (each source would buffer a copy in its own `media_answers` / save answers, which
            // only `take_media` drains, and every slot would hear it).
            UiEvent::MediaOpened { attachment, path } => self.on_media_opened(attachment, &path),
            UiEvent::AttachmentSaved { attachment, bytes } => {
                self.answer_save(attachment, ok(dto::SaveResult { bytes }));
            }
            UiEvent::ActionFailed {
                action: "OpenMedia",
                subject,
                error,
                ..
            } => {
                let attachment = match subject {
                    kourier_app::facade::ActionSubject::Attachment(a) => Some(a),
                    _ => None,
                };
                let code = open_failure(&error);
                let tickets = self.opens.on_failed(attachment);
                self.fail_tickets(&tickets, code, "the file cannot be opened");
            }
            UiEvent::ActionFailed {
                action: "SaveAttachment",
                subject: kourier_app::facade::ActionSubject::Attachment(attachment),
                error,
                ..
            } => self.answer_save(attachment, Err(save_failure(&error))),
            e => {
                let failed = matches!(&e, UiEvent::ActionFailed { .. });
                // Whose request a refused file send was (N8): read before the drain below
                // takes the entry out of `requests`.
                let owner = match &e {
                    UiEvent::ActionFailed {
                        subject: kourier_app::facade::ActionSubject::Files(r),
                        ..
                    } => self.requests.get(&r.request.0).map(|k| k.0),
                    _ => None,
                };
                let mut noticed = Vec::new();
                let mut files = Vec::new();
                let mut headers = Vec::new();
                for (i, slot) in self.slots.iter_mut().enumerate() {
                    let Some(slot) = slot else { continue };
                    let ch = slot.source.on_event(&e);
                    if ch.header
                        && let Some(chat) = slot.chat
                    {
                        headers.push(chat);
                    }
                    if failed && ch.notice {
                        noticed.push(i);
                    }
                    if ch.files || ch.plan {
                        files.push(i);
                    }
                    slot.mark(ch);
                }
                for i in files {
                    self.drain_slot(i);
                }
                for chat in headers {
                    self.refresh_rules(chat);
                }
                if let UiEvent::Notify(n) = &e {
                    self.notify(n.conv, n.message, n.mentions_me);
                }
                if let UiEvent::ActionFailed { subject, .. } = &e {
                    self.notice_of(subject, &noticed, owner);
                }
            }
        }
    }

    /// One `CloseMedia` for one answered open.
    fn close_media(&self, attachment: AttachmentId) {
        let _ = self.app.send(UiCommand::CloseMedia { attachment });
    }

    /// Answers every ticket in `tickets` that still waits with the error `code`.
    fn fail_tickets(&mut self, tickets: &[u64], code: i32, why: &str) {
        for t in tickets {
            if let Some(w) = self.deferred.take(*t) {
                self.send(
                    w.conn,
                    rpc::error_response(&w.id, &RpcError::new(code, why)),
                );
            }
        }
    }

    /// Everything of `conn` that holds a copy open ends: one `CloseMedia` per copy.
    fn close_copies_of(&mut self, conn: u32) {
        for attachment in self.opens.leave(conn) {
            self.close_media(attachment);
        }
    }

    /// The core opened a copy: it goes to the client whose request is the oldest for it, after
    /// its type and place are looked at on a pool thread ([`look_at_copy`]).
    fn on_media_opened(&mut self, attachment: AttachmentId, path: &std::path::Path) {
        let got = self.opens.on_opened(attachment);
        self.fail_tickets(
            &got.lost,
            error::UNAVAILABLE,
            "the answer was lost, ask again",
        );
        if let Some(a) = got.close {
            self.close_media(a);
        }
        let Some(sniff) = got.sniff else { return };
        let gone = self
            .conns
            .get(&sniff.conn)
            .map(|c| Arc::clone(&c.media.gone))
            .unwrap_or_default();
        let submitted = match self.pool.as_ref() {
            Some(pool) => {
                let (dir, path) = (self.media_dir.clone(), path.to_path_buf());
                pool.submit(Job {
                    ticket: sniff.ticket,
                    run: Box::new(move || look_at_copy(&dir, &path).and_then(ok)),
                    gone,
                    deadline: Instant::now() + ANSWER_TIMEOUT,
                })
            }
            None => Err(RpcError::new(error::UNAVAILABLE, "no decode pool")),
        };
        if let Err(e) = submitted {
            // Not looked at: the copy is closed and the client hears why.
            if let Looked::Close(a) = self.opens.looked(sniff.ticket, false) {
                self.close_media(a);
            }
            if let Some(w) = self.deferred.take(sniff.ticket) {
                self.send(w.conn, rpc::error_response(&w.id, &e));
            }
        }
    }

    /// The answer of a `media.save`: to the oldest call for `attachment`.
    fn answer_save(&mut self, attachment: AttachmentId, answer: Answer) {
        let Some(at) = self.saves.iter().position(|(a, _, _)| *a == attachment) else {
            return;
        };
        if let Some((_, ticket, _)) = self.saves.remove(at) {
            self.answer_later(ticket, &answer);
        }
    }

    /// A refused edit, reaction or delete (the network said no, later): the view model's words
    /// as `chat.notice` to the clients that have the chat open, else to the focused one (a
    /// refused file send: to the client whose request it was, `owner`). The
    /// words are read from the source that holds the message's chat; no source keeps the
    /// notice afterwards. Nothing of it is logged.
    fn notice_of(
        &mut self,
        subject: &kourier_app::facade::ActionSubject,
        noticed: &[usize],
        owner: Option<u32>,
    ) {
        use kourier_app::facade::ActionSubject;
        let by_message = |s: &Option<Slot>, id: MessageId| {
            let key = format!("m{}", id.0);
            s.as_ref()
                .is_some_and(|s| s.rows.iter().any(|r| r.key == key))
        };
        let mut from = match subject {
            ActionSubject::Message(id) => noticed
                .iter()
                .copied()
                .find(|&i| i > 0 && by_message(&self.slots[i], *id)),
            ActionSubject::Conversation(c) => {
                self.by_chat.get(c).copied().filter(|i| noticed.contains(i))
            }
            _ => None,
        };
        from = from.or_else(|| noticed.iter().copied().find(|&i| i > 0));
        from = from.or_else(|| noticed.first().copied());
        let Some(i) = from else { return };
        let (text, chat) = match self.slots[i].as_ref() {
            Some(s) => (s.source.notice(), s.chat),
            None => return,
        };
        for slot in self.slots.iter_mut().flatten() {
            slot.source.clear_notice();
        }
        if text.is_empty() {
            return;
        }
        let body = rpc::notification(
            method::CHAT_NOTICE,
            &dto::ChatNotice {
                chat: chat.map(|c| c.0),
                text,
            },
        );
        let open: Vec<u32> = chat
            .map(|c| {
                self.conns
                    .iter()
                    .filter(|(_, k)| k.hello && k.open.contains(&c))
                    .map(|(n, _)| *n)
                    .collect()
            })
            .unwrap_or_default();
        let to = notice_targets(
            owner,
            |n| self.conns.contains_key(&n),
            open,
            self.focused_conn(),
        );
        for n in to {
            self.send(n, body.clone());
        }
    }

    /// The client a message without a chat of its own goes to: the focused one, else the one
    /// focused last.
    fn focused_conn(&self) -> Option<u32> {
        self.conns
            .iter()
            .filter(|(_, c)| c.hello)
            .max_by_key(|(_, c)| (c.focus.focused, c.focus_seq))
            .map(|(n, _)| *n)
    }

    /// A new message to tell of: to the focused client, else to the one focused last (its
    /// window shows the toast when the user comes back). The desktop's own notification while
    /// no window has focus (decision D3) is a later step.
    fn notify(&mut self, chat: ConversationId, message: MessageId, mentions_me: bool) {
        if self.focused_conn().is_none() {
            return;
        }
        let mode = self.app.desktop().prefs().notification_content;
        tracing::debug!(chat = chat.0, ?mode, "notify: to tell of");
        let ready = move |title: String, author: String, preview: String| {
            Box::new(ReadyNotice {
                chat,
                message,
                mentions_me,
                title,
                author,
                preview,
            })
        };
        let feed = self.feed.clone();
        let (Some(feed), true) = (feed, mode != NotificationContent::Hidden) else {
            // Hidden: not even the message is read.
            self.deliver_notice(*ready(String::new(), String::new(), String::new()));
            return;
        };
        // The author and the preview come from the core's own rows, read off the hub's thread
        // (the chat need not be open anywhere); the notification follows through the inbox.
        let app = self.app.clone();
        self.app.runtime().spawn(async move {
            let detail = match app.query(Query::Conversation(chat)).await {
                Ok(QueryData::Conversation(d)) => d.map(|d| *d),
                _ => None,
            };
            let row = match &detail {
                Some(_) => {
                    let q = Query::Timeline(TimelineQuery {
                        conv: chat,
                        anchor: TimelineAnchor::Around(message),
                        limit: 2,
                    });
                    match app.query(q).await {
                        Ok(QueryData::Timeline(page)) => {
                            page.rows.into_iter().find(|r| r.id == message)
                        }
                        _ => None,
                    }
                }
                None => None,
            };
            let (title, author, preview) = match (&detail, &row) {
                (Some(d), Some(m)) => {
                    let (author, preview) = kourier_viewmodel::notify::notice_parts(d, m);
                    (
                        kourier_viewmodel::notify::conversation_title(&d.row),
                        author,
                        preview,
                    )
                }
                (Some(d), None) => (
                    kourier_viewmodel::notify::conversation_title(&d.row),
                    String::new(),
                    String::new(),
                ),
                _ => Default::default(),
            };
            tracing::debug!(chat = chat.0, "notify: read from the core");
            let _ = feed.send(HubMsg::Notified(ready(title, author, preview)));
        });
    }

    /// The notification to the focused client, else to the one focused last (its window shows
    /// the toast when the user comes back). The profile's notification-content preference
    /// blanks what it hides ([`shape_notice`]); a chat the user protects elsewhere names no
    /// author and no message ([`kourier_viewmodel::notify::notice_parts`]).
    fn deliver_notice(&mut self, n: ReadyNotice) {
        let Some(conn) = self.focused_conn() else {
            return;
        };
        let title = self
            .list
            .iter()
            .find(|r| r.id == n.chat.0)
            .map(|r| r.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or(n.title);
        let mode = self.app.desktop().prefs().notification_content;
        let (title, author, preview) = shape_notice(mode, title, n.author, n.preview);
        self.send(
            conn,
            rpc::notification(
                method::NOTIFY,
                &dto::NotifyEvent {
                    chat: n.chat.0,
                    message: n.message.0,
                    title,
                    mentions_me: n.mentions_me,
                    author,
                    preview,
                },
            ),
        );
    }

    fn send(&self, conn: u32, body: Vec<u8>) {
        if let Some(c) = self.conns.get(&conn) {
            c.tx.send(body);
        }
    }

    /// A request of a client: held behind a path check of an earlier one, checked first when it
    /// names paths (`strip.add`, a send of the strip), else run at once.
    fn on_request(&mut self, conn: u32, id: Value, method: String, params: Value) {
        if let Some(c) = self.conns.get_mut(&conn)
            && c.gate
        {
            c.queued.push_back((id, method, params));
            return;
        }
        let paths = self.paths_to_precheck(conn, &method, &params);
        if !paths.is_empty()
            && let Some(tx) = self.feed.clone()
            && let Some(c) = self.conns.get_mut(&conn)
        {
            c.gate = true;
            let guard = self.guard.clone();
            self.app.runtime().spawn_blocking(move || {
                let result = guard.check(&paths);
                let _ = tx.send(HubMsg::Prechecked {
                    conn,
                    id,
                    method,
                    params,
                    result,
                });
            });
            return;
        }
        self.run_request(conn, id, &method, params);
    }

    fn on_prechecked(
        &mut self,
        conn: u32,
        id: Value,
        method: String,
        params: Value,
        result: Result<(), RpcError>,
    ) {
        let Some(c) = self.conns.get_mut(&conn) else {
            return;
        };
        c.gate = false;
        match result {
            Ok(()) => {
                self.paths_checked = true;
                self.run_request(conn, id, &method, params);
                self.paths_checked = false;
            }
            Err(e) => {
                self.note_check_failed(conn, &params, &e);
                self.send_answer(conn, &id, &Err(e));
            }
        }
        loop {
            let next = match self.conns.get_mut(&conn) {
                Some(c) if !c.gate => c.queued.pop_front(),
                _ => None,
            };
            let Some((id, method, params)) = next else {
                break;
            };
            self.on_request(conn, id, method, params);
        }
    }

    fn run_request(&mut self, conn: u32, id: Value, method: &str, params: Value) {
        let answer = match method {
            method::MEDIA_THUMB
            | method::MEDIA_FACTS
            | method::CHAT_MEDIA
            | method::MEDIA_OPEN
            | method::MEDIA_SAVE
            | method::STRIP_THUMB => self.call_later(conn, &id, method, params),
            _ => Some(self.call(conn, method, params)),
        };
        // `None`: the answer comes later, through `answer_later`.
        if let Some(answer) = answer {
            self.send_answer(conn, &id, &answer);
        }
    }

    fn on_body(&mut self, conn: u32, body: &[u8]) {
        match rpc::parse(body) {
            Incoming::Request { id, method, params } => self.on_request(conn, id, method, params),
            Incoming::Notification { method, params } => {
                let _ = self.call(conn, &method, params);
            }
            Incoming::Response => {}
            Incoming::Invalid { id, error } => self.send(conn, rpc::error_response(&id, &error)),
        }
    }

    fn send_answer(&self, conn: u32, id: &Value, answer: &Answer) {
        let out = match answer {
            Ok(v) => rpc::response(id, v),
            Err(e) => rpc::error_response(id, e),
        };
        self.send(conn, out);
    }

    /// An answer that came off the hub's thread goes to whoever still waits for it.
    fn answer_later(&mut self, ticket: u64, answer: &Answer) {
        let waiting = self.deferred.take(ticket);
        // The end of the look at an opened copy: the client holds it from now on, or it is
        // closed (a failed look, or a client that is gone or too late).
        let fit = answer.is_ok()
            && waiting
                .as_ref()
                .is_some_and(|w| self.conns.contains_key(&w.conn));
        match self.opens.looked(ticket, fit) {
            Looked::Close(attachment) => self.close_media(attachment),
            Looked::Held | Looked::Unknown => {}
        }
        if let Some(w) = waiting {
            self.send_answer(w.conn, &w.id, answer);
        }
    }

    /// The methods whose answer comes off the hub's thread: `None` when it comes later (the
    /// ticket is in `deferred`), else the answer now (a refusal).
    fn call_later(&mut self, conn: u32, id: &Value, name: &str, p: Value) -> Option<Answer> {
        if !self.conns.get(&conn).is_some_and(|c| c.hello) {
            return Some(Err(RpcError::new(error::NO_HELLO, "hello first")));
        }
        match self.start_later(conn, id, name, p) {
            Ok(()) => None,
            Err(e) => Some(Err(e)),
        }
    }

    fn start_later(&mut self, conn: u32, id: &Value, name: &str, p: Value) -> Result<(), RpcError> {
        match name {
            method::STRIP_THUMB => self.strip_thumb(conn, id, p),
            method::MEDIA_THUMB => {
                let p: dto::ThumbParams = params(p)?;
                let gone = self
                    .conns
                    .get(&conn)
                    .map(|c| Arc::clone(&c.media.gone))
                    .unwrap_or_default();
                let pool = self
                    .pool
                    .as_ref()
                    .ok_or_else(|| RpcError::new(error::UNAVAILABLE, "no decode pool"))?;
                let ticket = self.deferred.add(conn, id.clone(), ANSWER_TIMEOUT);
                let app = self.app.clone();
                let job = Job {
                    ticket,
                    run: Box::new(move || crate::media::thumb(&app, &p).and_then(ok)),
                    gone,
                    deadline: Instant::now() + ANSWER_TIMEOUT,
                };
                pool.submit(job).inspect_err(|_| {
                    self.deferred.take(ticket);
                })
            }
            method::MEDIA_OPEN => {
                let p: dto::AttachmentParams = params(p)?;
                let attachment = AttachmentId(p.attachment);
                if self.opens.count(conn) >= MAX_OPENS_PER_CLIENT {
                    return Err(RpcError::new(
                        error::BUSY,
                        "too many copies open, close some",
                    ));
                }
                if self.pool.is_none() {
                    return Err(RpcError::new(error::UNAVAILABLE, "no decode pool"));
                }
                // The copy is plaintext: it may be written only where it never reaches a disk
                // (a fixture run holds made-up files only).
                if !self.app.is_fixture() && !self.app.media_dir_in_memory() {
                    return Err(RpcError::new(
                        error::UNAVAILABLE,
                        "the media directory is not in memory, files are not opened",
                    ));
                }
                let ticket = self.deferred.add(conn, id.clone(), OPEN_TIMEOUT);
                let token = self.opens.request(conn, ticket, attachment);
                if self.app.send(UiCommand::OpenMedia { attachment }).is_err() {
                    self.opens.unsent(token);
                    self.deferred.take(ticket);
                    return Err(RpcError::new(error::UNAVAILABLE, "the core is not running"));
                }
                Ok(())
            }
            method::MEDIA_SAVE => {
                let p: dto::SaveParams = params(p)?;
                let target = save_target(&p)?;
                if self.app.is_profile_dir(&target.dir) {
                    // The profile's database, settings and open copies live there.
                    return Err(RpcError::new(
                        rpc::code::INVALID_PARAMS,
                        "invalid params: dir is one of the profile's own folders",
                    ));
                }
                let attachment = AttachmentId(p.attachment);
                let now = Instant::now();
                self.saves.retain(|(_, _, deadline)| *deadline > now);
                if self.saves.len() >= MAX_SAVES {
                    return Err(RpcError::new(error::BUSY, "too many saves, ask again"));
                }
                let ticket = self.deferred.add(conn, id.clone(), SAVE_TIMEOUT);
                self.saves
                    .push_back((attachment, ticket, Instant::now() + SAVE_KEEP));
                let mode = if p.replace {
                    kourier_app::facade::SaveMode::Replace
                } else {
                    kourier_app::facade::SaveMode::NoReplace
                };
                let sent = self.app.send(UiCommand::SaveAttachment {
                    attachment,
                    target,
                    mode,
                });
                if sent.is_err() {
                    self.saves.pop_back();
                    self.deferred.take(ticket);
                    return Err(RpcError::new(error::UNAVAILABLE, "the core is not running"));
                }
                Ok(())
            }
            method::MEDIA_FACTS => {
                let p: dto::AttachmentParams = params(p)?;
                let attachment = AttachmentId(p.attachment);
                let list = self.slots[0].as_mut().expect("the list's slot");
                if !list.source.ask_save(attachment) {
                    return Err(RpcError::new(error::UNAVAILABLE, "the core is not running"));
                }
                let ticket = self.deferred.add(conn, id.clone(), ANSWER_TIMEOUT);
                self.facts.push((attachment, ticket));
                Ok(())
            }
            method::CHAT_MEDIA => {
                let p: dto::ChatMediaParams = params(p)?;
                let feed = self
                    .feed
                    .clone()
                    .ok_or_else(|| RpcError::new(error::UNAVAILABLE, "no inbox"))?;
                let query = Query::ChatMedia(ChatMediaQuery {
                    conv: ConversationId(p.chat),
                    kind: match p.kind {
                        dto::MediaPageKind::Visual => MediaKind::Visual,
                        dto::MediaPageKind::Files => MediaKind::Files,
                    },
                    before: p.before.map(|c| MediaCursor {
                        sort_key: c.sort_key,
                        message: MessageId(c.message),
                        idx: c.idx,
                    }),
                    limit: p.limit.clamp(1, MAX_MEDIA_LIMIT),
                });
                let ticket = self.deferred.add(conn, id.clone(), ANSWER_TIMEOUT);
                let app = self.app.clone();
                self.app.runtime().spawn(async move {
                    let answer = match app.query(query).await {
                        Ok(QueryData::ChatMedia(page)) => ok(dto::ChatMediaResult {
                            items: page
                                .items
                                .iter()
                                .filter_map(convert::chat_media_entry)
                                .collect(),
                            more: page.more,
                            other: page.other,
                        }),
                        Ok(_) => Err(RpcError::new(rpc::code::INTERNAL_ERROR, "wrong answer")),
                        Err(_) => Err(RpcError::new(error::UNAVAILABLE, "the core did not answer")),
                    };
                    let _ = feed.send(HubMsg::Answered { ticket, answer });
                });
                Ok(())
            }
            _ => Err(RpcError::new(
                rpc::code::METHOD_NOT_FOUND,
                format!("no method {name}"),
            )),
        }
    }

    /// The names the list's source made for `media.facts` asks go to their requests (the
    /// oldest ask of that attachment first).
    fn answer_facts(&mut self) {
        let Some(list) = self.slots[0].as_mut() else {
            return;
        };
        for a in list.source.take_saves() {
            let (attachment, answer) = match a {
                kourier_viewmodel::source::SaveAnswer::Suggested {
                    attachment,
                    name,
                    size,
                } => (Some(attachment), ok(dto::FactsResult { name, size })),
                // The core has no such attachment (or no facts for it).
                // It names the attachment asked about: the core answers its queries in any order.
                kourier_viewmodel::source::SaveAnswer::Done(o) => (
                    o.asked,
                    Err(RpcError::new(error::NOT_FOUND, "no such attachment")),
                ),
            };
            // An answer that names no ask of ours (a save's end) goes to nobody.
            let at = attachment.and_then(|att| self.facts.iter().position(|(a, _)| *a == att));
            if let Some(at) = at {
                let (_, ticket) = self.facts.remove(at);
                self.answer_later(ticket, &answer);
            }
        }
        // A request that timed out has no ticket any more.
        let live: Vec<(AttachmentId, u64)> = self
            .facts
            .iter()
            .filter(|(_, t)| self.deferred.waiting.contains_key(t))
            .copied()
            .collect();
        self.facts = live;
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
                    networks: self.offered(),
                    media_dir: self.media_dir.to_string_lossy().into_owned(),
                })
            }
            method::MEDIA_CLOSE => {
                let p: dto::AttachmentParams = params(p)?;
                match self.opens.close_one(conn, AttachmentId(p.attachment)) {
                    Some(attachment) => {
                        self.close_media(attachment);
                        ok(dto::Empty {})
                    }
                    None => Err(RpcError::new(
                        error::NOT_FOUND,
                        "this client holds no copy of it",
                    )),
                }
            }
            method::MEDIA_DOWNLOAD => {
                let p: dto::AttachmentParams = params(p)?;
                let attachment = AttachmentId(p.attachment);
                // Progress and the new state come back as row changes (`chat.diff`); a refusal
                // as a `chat.notice`.
                match self.app.send(UiCommand::DownloadAttachment { attachment }) {
                    Ok(()) => ok(dto::Empty {}),
                    Err(_) => Err(RpcError::new(error::UNAVAILABLE, "the core is not running")),
                }
            }
            method::MESSAGE_CANCEL => {
                let p: dto::CancelParams = params(p)?;
                match self.app.send(UiCommand::CancelMessage {
                    message: MessageId(p.message),
                }) {
                    Ok(()) => ok(dto::Empty {}),
                    Err(_) => Err(RpcError::new(error::UNAVAILABLE, "the core is not running")),
                }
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
                self.wake_strip(conn, chat);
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
                self.abort_uploads_of_chat(conn, chat);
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
                let reply = p.reply_to.map(MessageId);
                let sent = if p.markdown {
                    slot.source.send_markdown(chat, &p.text, reply)
                } else {
                    slot.source.send_text(chat, &p.text, reply)
                };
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
            method::MESSAGE_REACT => {
                let p: dto::ReactParams = params(p)?;
                let chat = ConversationId(p.chat);
                let message = MessageId(p.message);
                let slot = self.chat_or_list(chat);
                if let Some(a) = row_actions(slot, message)
                    && !a.react
                {
                    return Err(RpcError::new(
                        error::SEND_REFUSED,
                        trc("@info:status", "This reaction is not possible here.").into_owned(),
                    ));
                }
                if !slot.source.react(message, &p.emoji, p.remove) {
                    return Err(RpcError::new(
                        error::SEND_REFUSED,
                        trc("@info:status", "The reaction could not be sent.").into_owned(),
                    ));
                }
                slot.dirty = true;
                ok(dto::Empty {})
            }
            method::MESSAGE_DELETE => {
                let p: dto::DeleteParams = params(p)?;
                let chat = ConversationId(p.chat);
                let message = MessageId(p.message);
                let slot = self.chat_or_list(chat);
                let known = row_actions(slot, message);
                if let Some(a) = known {
                    let refused = if a.take_back {
                        None
                    } else if p.for_everyone && !a.delete_for_everyone {
                        Some(if a.delete_for_me {
                            trc(
                                "@info:status",
                                "This message can no longer be deleted for everyone.",
                            )
                        } else {
                            trc("@info:status", "This message cannot be deleted.")
                        })
                    } else if !p.for_everyone && !a.delete_for_me {
                        Some(trc("@info:status", "This message cannot be deleted."))
                    } else {
                        None
                    };
                    if let Some(words) = refused {
                        return Err(RpcError::new(error::SEND_REFUSED, words.into_owned()));
                    }
                }
                // A message nobody has yet is taken back (the Qt menu's "take back"); any other
                // is deleted on this account or for everyone.
                let done = if known.is_some_and(|a| a.take_back) {
                    slot.source.cancel_message(message)
                } else {
                    slot.source.delete_message(message, p.for_everyone)
                };
                slot.dirty = true;
                if !done {
                    return Err(RpcError::new(
                        error::SEND_REFUSED,
                        trc("@info:status", "This message cannot be deleted.").into_owned(),
                    ));
                }
                ok(dto::Empty {})
            }
            method::MESSAGE_EDIT => {
                let p: dto::EditParams = params(p)?;
                let chat = ConversationId(p.chat);
                self.require_open(conn, chat)?;
                let slot = self.chat_slot(chat)?;
                let message = MessageId(p.message);
                let done = if p.markdown {
                    slot.source.edit_markdown(
                        chat,
                        message,
                        &p.text,
                        p.offer.and_then(|o| u64::try_from(o).ok()),
                    )
                } else {
                    slot.source.edit_message(chat, message, &p.text)
                };
                slot.dirty = true;
                match done {
                    Ok(_) => ok(dto::Empty {}),
                    Err(e) => Err(RpcError::new(error::SEND_REFUSED, e.to_string())),
                }
            }
            method::CHAT_EDIT_TARGET => {
                let p: dto::EditTargetParams = params(p)?;
                let chat = ConversationId(p.chat);
                self.require_open(conn, chat)?;
                let slot = self.chat_slot(chat)?;
                let target = p
                    .message
                    .map(MessageId)
                    .or_else(|| slot.source.last_editable(chat))
                    .and_then(|m| slot.source.edit_target_markdown(chat, m))
                    .ok_or_else(|| RpcError::new(error::NOT_FOUND, "nothing to edit"))?;
                ok(dto::EditTarget {
                    message: target.message.0,
                    hidden_lost: slot.source.offer_hides_lost(target.offer),
                    text: target.text,
                    offer: i64::try_from(target.offer).unwrap_or(0),
                })
            }
            method::CHAT_MARK_UNREAD => {
                let p: dto::MarkUnreadParams = params(p)?;
                let slot = self.chat_or_list(ConversationId(p.chat));
                let done = slot
                    .source
                    .set_marked_unread(ConversationId(p.chat), p.marked);
                slot.dirty = true;
                if let Some(list) = self.slots[0].as_mut() {
                    list.dirty = true;
                }
                if !done {
                    return Err(RpcError::new(
                        error::UNAVAILABLE,
                        "the chat cannot be marked now",
                    ));
                }
                ok(dto::Empty {})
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
                // A warning an earlier start showed this connection is withdrawn by every
                // later start: `login.accept` goes with the warning shown last.
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.risk_asked = None;
                }
                let choice = self.offered_choice(&p.network)?;
                let network = choice.kind;
                self.refuse_if_another_links(conn)?;
                if let Some(risk) = choice.risk_view() {
                    // The warning first: nothing starts; `login.accept` from this client goes on.
                    if let Some(c) = self.conns.get_mut(&conn) {
                        c.risk_asked = Some(network);
                    }
                    tracing::info!(conn, network = network.as_str(), "link warning shown");
                    return ok(convert::risk_view(&risk, network));
                }
                ok(self.start_link(conn, &choice)?)
            }
            method::LOGIN_ACCEPT => {
                let p: dto::LoginAcceptParams = params(p)?;
                let choice = self.offered_choice(&p.network)?;
                let network = choice.kind;
                let asked = self.conns.get(&conn).and_then(|c| c.risk_asked);
                if !choice.asks_first || asked != Some(network) {
                    return Err(RpcError::new(
                        error::UNAVAILABLE,
                        "no warning of this network was shown to this window",
                    ));
                }
                // The engine is stopping already (a stop or a signal came first): an accept
                // must not turn that into a restart.
                if self.stop.is_some() {
                    return Err(RpcError::new(error::UNAVAILABLE, "the engine is stopping"));
                }
                self.refuse_if_another_links(conn)?;
                if choice.on {
                    if let Some(c) = self.conns.get_mut(&conn) {
                        c.risk_asked = None;
                    }
                    let view = self.start_link(conn, &choice)?;
                    return ok(dto::LoginAcceptResult {
                        restarting: false,
                        view: Some(view),
                        busy: None,
                    });
                }
                // Off: a restart. A run that checks the linked number (a development run's
                // `KOURIER_DEV_EXPECT_NUMBER_TAIL`) would lose the check across the restart (the
                // tail is a secret the new process never gets): it stays as it is.
                if !self.app.is_fixture() && self.app.expected_number_check() {
                    return Err(RpcError::new(
                        error::UNAVAILABLE,
                        "this run checks the linked number; restart it with the network on",
                    ));
                }
                if restart_would_loop(self.cfg.fixture_whatsapp_on, network) {
                    return Err(RpcError::new(
                        error::UNAVAILABLE,
                        "this run restarted for this network already",
                    ));
                }
                // Work a restart would cut off (a pushed history, a history transfer, the
                // update after a link): the Qt window asks first (`restartAsking`), so the
                // engine answers the question and writes nothing; `force` goes on.
                if !p.force {
                    // Work in any slot: the list's (a history, an import) and the chats' (files
                    // prepared or uploading, C5).
                    let quit = self
                        .slots
                        .iter()
                        .flatten()
                        .find_map(|s| s.source.restart_question());
                    if quit.is_none() && self.cfg.fixture_busy {
                        return Err(RpcError::new(
                            error::UNAVAILABLE,
                            "the fixture's work is not reported yet",
                        ));
                    }
                    if let Some(quit) = quit {
                        let q = quit;
                        tracing::info!(
                            conn,
                            network = network.as_str(),
                            "restart asks first: work still runs"
                        );
                        return ok(dto::LoginAcceptResult {
                            restarting: false,
                            view: None,
                            busy: Some(dto::RestartBusy {
                                title: q.title,
                                question: q.text,
                                restart: q.confirm,
                                cancel: q.cancel,
                            }),
                        });
                    }
                }
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.risk_asked = None;
                }
                // Turned on in THIS profile's preferences (`App::shutdown` writes them for the
                // restart), then the engine stops with `restart` and replaces itself. No
                // `pending-link` is written: the client that accepted starts the link again
                // after it reattached.
                self.app
                    .desktop()
                    .update_prefs(|prefs| prefs.set_network_on(network, true));
                self.app.request_restart();
                self.stop.get_or_insert(RESTART);
                tracing::info!(
                    conn,
                    network = network.as_str(),
                    "network turned on: the engine restarts"
                );
                ok(dto::LoginAcceptResult {
                    restarting: true,
                    view: None,
                    busy: None,
                })
            }
            method::LOGIN_SWITCH_FLOW => {
                let p: dto::LoginSwitchFlowParams = params(p)?;
                if self.linker != Some(conn) {
                    return Err(RpcError::new(error::LOGIN_BUSY, "no link of this window"));
                }
                let list = self.slots[0].as_mut().expect("the list's slot");
                let network = list.source.login_network();
                let view = list.source.switch_login_flow(&p.flow);
                list.dirty = true;
                let (view, network) = view.ok().zip(network).ok_or_else(|| {
                    RpcError::new(error::UNAVAILABLE, "the page offers no such way")
                })?;
                tracing::info!(conn, network = network.as_str(), "link switched its way");
                let view = convert::login_view(&view, network);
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
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.risk_asked = None;
                }
                if self.linker == Some(conn) {
                    tracing::info!(conn, "link cancelled");
                    self.end_link();
                }
                ok(dto::Empty {})
            }
            n if n.starts_with("strip.") => self.strip_call(conn, n, p),
            method::PREFS_GET | method::PREFS_SET => self.prefs_call(name, p),
            _ => Err(RpcError::new(
                rpc::code::METHOD_NOT_FOUND,
                format!("no method {name}"),
            )),
        }
    }

    /// What `hello` offers to link on, each row as the PREFERENCE has it (read now: the profile's
    /// `networks-on` is the one the next start reads).
    fn offered(&self) -> Vec<dto::LinkNetwork> {
        let prefs = self.app.desktop().prefs();
        self.choices
            .iter()
            .filter(|n| is_offered(n))
            .map(|n| {
                let wanted = prefs.network_on(n.kind);
                convert::link_network(&preferred(n.clone(), wanted), wanted)
            })
            .collect()
    }

    /// The offered network of the key `network`, as the PREFERENCE has it; a network that is
    /// not offered (not in the build, unknown, or [`NOT_LINKED_HERE`]) is refused.
    fn offered_choice(&self, network: &str) -> Result<NetworkChoice, RpcError> {
        let refused = || RpcError::new(error::UNAVAILABLE, "this network cannot be linked here");
        let kind = network.parse::<NetworkKind>().map_err(|_| refused())?;
        let n = self
            .choices
            .iter()
            .find(|n| n.kind == kind && is_offered(n))
            .ok_or_else(refused)?;
        let wanted = self.app.desktop().prefs().network_on(kind);
        Ok(preferred(n.clone(), wanted))
    }

    /// One link at a time: another client's link refuses this one's start (and its restart:
    /// that would end the other link).
    fn refuse_if_another_links(&self, conn: u32) -> Result<(), RpcError> {
        match self.linker {
            Some(other) if other != conn => Err(RpcError::new(
                error::LOGIN_BUSY,
                "another window is linking an account",
            )),
            _ => Ok(()),
        }
    }

    /// Starts the link of `choice` (on, as the PREFERENCE has it) for `conn`, which becomes the
    /// linker; its first page.
    fn start_link(
        &mut self,
        conn: u32,
        choice: &NetworkChoice,
    ) -> Result<dto::LoginView, RpcError> {
        let network = choice.kind;
        if !choice.on {
            return Err(RpcError::new(
                error::UNAVAILABLE,
                "this network is off: its warning turns it on",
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
        Ok(view)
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

    /// The chat's own source, else the list's (a mark or a reaction needs no open chat).
    fn chat_or_list(&mut self, chat: ConversationId) -> &mut Slot {
        let i = self
            .by_chat
            .get(&chat)
            .copied()
            .filter(|i| self.slots[*i].is_some())
            .unwrap_or(0);
        self.slots[i].as_mut().expect("the slot exists")
    }

    /// The chat must be open for this client (the core's edit path works on the open chat).
    fn require_open(&self, conn: u32, chat: ConversationId) -> Result<(), RpcError> {
        if self
            .conns
            .get(&conn)
            .is_some_and(|c| c.open.contains(&chat))
        {
            Ok(())
        } else {
            Err(RpcError::new(error::UNKNOWN_CHAT, "the chat is not open"))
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
        self.generation += 1;
        let mut source = new_source(&self.app, i, self.generation, self.choices.clone());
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
            self.reap_slot(i);
        }
    }

    /// Drops the slot `i` when no client has its chat open and its source answers for no
    /// `SendFiles` request: the source alone holds the refusal and resend logic of those, so a
    /// slot with such requests lives on without subscribers until the core answers (it is
    /// reaped again from `drain_slot`).
    pub(super) fn reap_slot(&mut self, i: usize) {
        let Some(Some(s)) = self.slots.get(i) else {
            return;
        };
        if i == 0 || !s.subs.is_empty() || s.source.has_preparing() {
            return;
        }
        let Some(chat) = s.chat else { return };
        self.by_chat.remove(&chat);
        if let Some(mut s) = self.slots[i].take() {
            let _ = s.source.open_conversation(None);
        }
        tracing::info!(slot = i, "chat source closed");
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
        self.answer_facts();
        self.flush_strips();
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
                    c.tx.send(body.clone());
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
                    c.tx.send(body.clone());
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
                        c.tx.send(body.clone());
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
                        c.tx.send(body.clone());
                    }
                }
            }
            slot.rows = rows;
        }
    }
}

#[cfg(test)]
mod tests {
    /// L7: a fixture that a restart started with WhatsApp on never restarts for WhatsApp again
    /// (the flag did nothing if the network is still off); other runs and networks may.
    #[test]
    fn a_restarted_fixture_does_not_restart_for_whatsapp_again() {
        assert!(restart_would_loop(true, NetworkKind::WhatsApp));
        assert!(!restart_would_loop(false, NetworkKind::WhatsApp));
        assert!(!restart_would_loop(true, NetworkKind::Signal));
    }

    /// N8, n1: a refused file send's words go to its owner only, and to nobody once the owner
    /// has left; a notice of no one's goes to the chat's clients, else to the focused one.
    #[test]
    fn a_notice_goes_to_its_owner_or_to_nobody_and_else_to_the_chat() {
        let here = |n: u32| n == 1 || n == 2;
        assert_eq!(notice_targets(Some(1), here, vec![1, 2], Some(2)), vec![1]);
        assert_eq!(
            notice_targets(Some(3), here, vec![1, 2], Some(2)),
            Vec::<u32>::new(),
            "the owner left: nobody hears it in its place"
        );
        assert_eq!(notice_targets(None, here, vec![1, 2], Some(2)), vec![1, 2]);
        assert_eq!(notice_targets(None, here, vec![], Some(2)), vec![2]);
        assert_eq!(notice_targets(None, here, vec![], None), Vec::<u32>::new());
    }

    use super::*;
    use kourier_viewmodel::login::NetworkEntry;

    /// An experimental network with a warning, registered (`on`) or on the "off" list.
    fn experimental(kind: NetworkKind, on: bool) -> NetworkEntry {
        NetworkEntry {
            experimental: true,
            risk_notice: Some(("Before".into(), "Body".into())),
            on,
            ..NetworkEntry::plain(kind)
        }
    }

    fn choice_of(choices: &[NetworkChoice], kind: NetworkKind) -> NetworkChoice {
        choices
            .iter()
            .find(|n| n.kind == kind)
            .cloned()
            .unwrap_or_else(|| panic!("{kind} is a choice"))
    }

    /// X4d: Signal and WhatsApp are offered, Telegram and Threema never (on or not, they are
    /// choices of the view model: only `NOT_LINKED_HERE` keeps them out); WhatsApp's row follows
    /// the PREFERENCE, not this start's registry.
    #[test]
    fn the_offered_networks_and_their_rows_follow_the_preference() {
        let entries = [
            NetworkEntry::plain(NetworkKind::Signal),
            experimental(NetworkKind::WhatsApp, false),
            experimental(NetworkKind::Telegram, true),
            experimental(NetworkKind::Threema, true),
        ];
        let choices = network_choices(&entries, false);
        for kind in [NetworkKind::Telegram, NetworkKind::Threema] {
            let n = choice_of(&choices, kind);
            assert!(n.available, "{kind} is a choice of the view model");
            assert!(!is_offered(&n), "{kind} is not linked here");
        }
        let signal = choice_of(&choices, NetworkKind::Signal);
        assert!(is_offered(&signal));
        let row = convert::link_network(&preferred(signal.clone(), false), false);
        assert!(row.on && !row.asks_first && !row.experimental, "{row:?}");
        assert!(
            signal.risk_view().is_none(),
            "Signal links without a warning"
        );

        let whatsapp = choice_of(&choices, NetworkKind::WhatsApp);
        assert!(
            is_offered(&whatsapp),
            "an experimental network that is off is offered"
        );
        let off = convert::link_network(&preferred(whatsapp.clone(), false), false);
        assert!(!off.on && off.experimental && off.asks_first, "{off:?}");
        assert_eq!(off.description, "Off · experimental");
        let risk = preferred(whatsapp.clone(), false)
            .risk_view()
            .expect("WhatsApp asks first");
        assert_eq!(risk.accept, "Turn On and Restart");
        assert!(!risk.restart_note.is_empty());

        // Registered at this start but turned off in the preferences: off.
        let registered = choice_of(
            &network_choices(&[experimental(NetworkKind::WhatsApp, true)], false),
            NetworkKind::WhatsApp,
        );
        let unwanted = preferred(registered.clone(), false);
        assert!(!unwanted.on);
        assert_eq!(
            convert::link_network(&unwanted, false).description,
            "Off · experimental"
        );
        // Registered and wanted: on, with its own description and "Continue".
        let wanted = preferred(registered, true);
        let row = convert::link_network(&wanted, true);
        assert!(row.on && row.asks_first, "{row:?}");
        assert_ne!(row.description, "Off · experimental");
        let risk = wanted.risk_view().expect("asks first while on too");
        assert_eq!(risk.accept, "Continue");
        assert!(risk.restart_note.is_empty());
    }

    fn shaped(mode: NotificationContent) -> (String, String, String) {
        shape_notice(mode, "Chat".into(), "Ari".into(), "hello".into())
    }

    #[test]
    fn the_preference_blanks_what_it_hides() {
        assert_eq!(
            shaped(NotificationContent::NameAndMessage),
            ("Chat".into(), "Ari".into(), "hello".into())
        );
        assert_eq!(
            shaped(NotificationContent::NameOnly),
            ("Chat".into(), "Ari".into(), String::new())
        );
        assert_eq!(shaped(NotificationContent::Hidden), Default::default());
    }

    #[test]
    fn a_client_that_does_not_read_is_let_go_past_its_byte_budget() {
        let (tx, rx) = ClientTx::pair(100);
        // One frame over the budget still goes when nothing waits.
        assert!(tx.send(vec![0; 150]));
        assert_eq!(tx.queued(), 150);
        // The writer reads it: the queue is empty again, and two small frames fit.
        assert_eq!(rx.next().map(|b| b.len()), Some(150));
        assert_eq!(tx.queued(), 0);
        assert!(tx.send(vec![1; 40]));
        assert!(tx.send(vec![2; 40]));
        // The next does not: the client is let go, and what waits is dropped by the writer.
        assert!(!tx.send(vec![3; 40]));
        assert!(tx.is_over());
        assert!(!tx.send(vec![4]));
        assert_eq!(rx.next(), None);
    }

    #[test]
    fn a_client_over_its_budget_has_its_socket_shut_down() {
        use std::io::Read as _;
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let (tx, _rx) = ClientTx::pair(100);
        let tx = tx.closing(ours.try_clone().unwrap());
        assert!(tx.send(vec![0; 80]));
        assert!(!tx.send(vec![0; 80]));
        // The client's side sees the end at once (nothing was written), and our side's reads
        // end too: the engine's reader thread reports the client gone.
        theirs
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut buf = [0u8; 8];
        assert_eq!((&theirs).read(&mut buf).unwrap(), 0);
        ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!((&ours).read(&mut buf).unwrap(), 0);
    }

    #[test]
    fn a_request_is_answered_once_and_expires_when_late() {
        let mut d = Deferred::default();
        let a = d.add(1, Value::from(1), Duration::from_secs(10));
        let b = d.add(1, Value::from(2), Duration::ZERO);
        let c = d.add(2, Value::from(3), Duration::from_secs(10));
        // The one past its time is due, and only that one.
        let due = d.expired(Instant::now());
        assert_eq!(due.len(), 1);
        assert_eq!((due[0].0, &due[0].1.id), (b, &Value::from(2)));
        assert!(
            d.take(b).is_none(),
            "an expired ticket takes no late answer"
        );
        // An answer takes its ticket once.
        assert!(d.take(a).is_some());
        assert!(d.take(a).is_none());
        // A client that left forgets its requests.
        d.forget(2);
        assert!(d.take(c).is_none());
        assert!(d.next_deadline().is_none());
    }
}
