//! What the messages carry. Field names are camelCase on the wire; ids and instants are numbers.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A log-safe `Debug` (§9.1): only the listed fields (ids, kinds, flags, counts).
macro_rules! safe_debug {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl ::std::fmt::Debug for $ty {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.debug_struct(stringify!($ty))
                    $(.field(stringify!($field), &self.$field))*
                    .finish_non_exhaustive()
            }
        }
    };
}

// ---- Rows ----

/// One account.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// Account id.
    #[ts(type = "number")]
    pub id: i64,
    /// The account's own name (or number), as the drawer shows it.
    pub name: String,
    /// The network's key (`signal`, `whatsapp`, `fake`, …).
    pub network: String,
    /// The network's name.
    pub network_name: String,
    /// The account's colour, `#rrggbb`.
    pub tint: String,
    /// The connection state's key (`online`, `connecting`, `offline`, …).
    pub status: String,
    /// The state as the UI says it.
    pub status_label: String,
    /// Unread messages of its chats.
    pub unread: u32,
    /// The avatar's key for [`AvatarParams`]; `None` for initials.
    pub avatar: Option<String>,
}
safe_debug!(Account {
    id,
    network,
    status,
    unread
});

/// One row of the chat list.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatRow {
    /// Conversation id.
    #[ts(type = "number")]
    pub id: i64,
    /// Its account.
    #[ts(type = "number")]
    pub account: i64,
    /// The account's network key.
    pub network: String,
    /// A group-like chat.
    pub group: bool,
    /// Note to self.
    pub is_self: bool,
    /// The chat's title.
    pub title: String,
    /// The avatar's key; `None` for initials.
    pub avatar: Option<String>,
    /// Who wrote the preview ("You", a member's name), empty when nobody is named.
    pub preview_author: String,
    /// The last message, one line (or the typing label while someone types).
    pub preview: String,
    /// Someone is typing (the preview is the typing label).
    pub typing: bool,
    /// The time of the last activity as the list says it ("12:41", "Yesterday").
    pub time_label: String,
    /// The last activity (ms since the epoch), 0 when none.
    #[ts(type = "number")]
    pub last_activity: i64,
    /// Unread messages.
    pub unread: u32,
    /// Unread mentions of us.
    pub mentions: u32,
    /// Marked as unread by hand.
    pub marked_unread: bool,
    /// Muted now.
    pub muted: bool,
    /// Pinned to the top.
    pub pinned: bool,
    /// The account's colour, `#rrggbb`.
    pub tint: String,
}
safe_debug!(ChatRow {
    id,
    account,
    unread,
    muted,
    pinned
});

/// A chat's header.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatHeader {
    /// Conversation id.
    #[ts(type = "number")]
    pub id: i64,
    /// Its account.
    #[ts(type = "number")]
    pub account: i64,
    /// Title.
    pub title: String,
    /// The typing label, else the member count, else the network.
    pub subtitle: String,
    /// Someone is typing (the subtitle says so).
    pub typing: bool,
    /// The avatar's key; `None` for initials.
    pub avatar: Option<String>,
    /// A group-like chat.
    pub group: bool,
    /// Note to self.
    pub is_self: bool,
    /// Muted now.
    pub muted: bool,
    /// Why sending is impossible; empty when it is possible.
    pub cannot_send: String,
    /// The account's colour, `#rrggbb`.
    pub tint: String,
}
safe_debug!(ChatHeader {
    id,
    account,
    typing,
    muted
});

/// What a timeline row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RowKind {
    /// A message (own or not).
    Message,
    /// A date header (`text` says the date).
    Date,
    /// The "unread messages" line.
    Unread,
    /// A system line (calls, timer changes, safety numbers…).
    System,
    /// A page is loading.
    Loading,
}

/// Delivery state of an own message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Receipt {
    /// Not an own message, or nothing known.
    None,
    /// On its way.
    Pending,
    /// The server has it.
    Sent,
    /// Delivered.
    Delivered,
    /// Read.
    Read,
    /// It failed.
    Failed,
}

/// A run of text with one style.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    /// The text; `\n` breaks the line.
    pub text: String,
    /// Bold.
    pub b: bool,
    /// Italic.
    pub i: bool,
    /// Struck through.
    pub s: bool,
    /// Monospace (inline code).
    pub code: bool,
    /// A link target (`https://…`, `http://…`, `sgnl://…`); `None` for plain text. Open only
    /// after the user confirms it.
    pub link: Option<String>,
    /// A mention of a person.
    pub mention: bool,
    /// Under a spoiler: hidden until the user reveals it (never a link while hidden).
    pub spoiler: bool,
}
safe_debug!(Span {
    b,
    i,
    s,
    code,
    mention,
    spoiler
});

/// One block of a message.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Block {
    /// Formatted text.
    Text {
        /// The runs in order.
        spans: Vec<Span>,
        /// One to three emoji only: show it large.
        jumbo: bool,
        /// The text goes on beyond what is shown ("Read more").
        more: bool,
    },
    /// A fenced code block (```` ```lang ````).
    Code {
        /// The language after the opening fence, empty when none.
        lang: String,
        /// The code, without the fences.
        code: String,
    },
    /// A quote of another message.
    Quote {
        /// Who wrote it.
        author: String,
        /// Its text, one line.
        text: String,
    },
    /// A picture, video, album, file or voice note: shown as a line in this version.
    Attachment {
        /// What it is ("Photo", "Voice message", the file's name).
        label: String,
        /// More about it (size, length), may be empty.
        detail: String,
    },
    /// A stand-in (deleted, unsupported, a contact, a location …).
    Note {
        /// What stands there.
        text: String,
    },
}

impl std::fmt::Debug for Block {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text { spans, jumbo, more } => f
                .debug_struct("Text")
                .field("spans", &spans.len())
                .field("jumbo", jumbo)
                .field("more", more)
                .finish(),
            Self::Code { code, .. } => f.debug_struct("Code").field("len", &code.len()).finish(),
            Self::Quote { .. } => f.write_str("Quote"),
            Self::Attachment { .. } => f.write_str("Attachment"),
            Self::Note { .. } => f.write_str("Note"),
        }
    }
}

/// A reaction chip.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// The emoji.
    pub emoji: String,
    /// How many reacted so.
    pub count: u32,
    /// We are one of them.
    pub mine: bool,
}
safe_debug!(Reaction { count, mine });

/// One timeline row (oldest first in a list).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MessageRow {
    /// The row's identity in diffs: `m<id>` for a message, `d<day>` for a date header,
    /// `unread`, `loading`.
    pub key: String,
    /// What the row is.
    pub kind: RowKind,
    /// The message id, for messages.
    #[ts(type = "number | null")]
    pub message: Option<i64>,
    /// Sent by our account.
    pub own: bool,
    /// The author's name ("You" for own messages).
    pub author: String,
    /// The grouping key of the author (empty for own messages and markers).
    pub author_key: String,
    /// The author's avatar key; `None` for initials.
    pub avatar: Option<String>,
    /// Show the author line (the first message of a run in a group).
    pub show_author: bool,
    /// The oldest message of a run of one sender.
    pub group_start: bool,
    /// The newest message of a run of one sender.
    pub group_end: bool,
    /// `HH:MM`.
    pub time_label: String,
    /// Sent (ms since the epoch).
    #[ts(type = "number")]
    pub sent_at: i64,
    /// The content.
    pub blocks: Vec<Block>,
    /// Reaction chips.
    pub reactions: Vec<Reaction>,
    /// Edited at least once.
    pub edited: bool,
    /// A tombstone.
    pub deleted: bool,
    /// Delivery state of an own message.
    pub receipt: Receipt,
    /// The text of a date header, the unread line or a system row.
    pub text: String,
    /// What the disappearing timer says; empty when the message stays.
    pub expiry: String,
    /// Why an own message still waits; empty otherwise.
    pub wait: String,
}
safe_debug!(MessageRow {
    key,
    kind,
    own,
    receipt,
    blocks,
    edited,
    deleted
});

/// Paging state of an open chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Paging {
    /// Older rows exist (`chat.older` loads them).
    pub has_older: bool,
    /// Newer rows exist than the loaded ones.
    pub has_newer: bool,
    /// A page is loading.
    pub loading: bool,
}

/// One change of a list, applied in order to the client's current list. After each op the rows
/// before its position are final; `insert` and `change` carry the new rows.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ListDiff<R> {
    /// Replace everything.
    Reset {
        /// The whole new list.
        rows: Vec<R>,
    },
    /// Insert `rows` at `at`.
    Insert {
        /// Position (also in the new list).
        at: u32,
        /// The new rows.
        rows: Vec<R>,
    },
    /// Remove `n` rows from `at`.
    Remove {
        /// Position.
        at: u32,
        /// Count.
        n: u32,
    },
    /// Move one row from `from` to `to` (`to` is its index after the move).
    Move {
        /// Current position.
        from: u32,
        /// Position after the move.
        to: u32,
    },
    /// The row at `at` is now `row`.
    Change {
        /// Position.
        at: u32,
        /// The new row.
        row: R,
    },
}

impl<R> std::fmt::Debug for ListDiff<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reset { rows } => write!(f, "Reset({})", rows.len()),
            Self::Insert { at, rows } => write!(f, "Insert({at}, {})", rows.len()),
            Self::Remove { at, n } => write!(f, "Remove({at}, {n})"),
            Self::Move { from, to } => write!(f, "Move({from}, {to})"),
            Self::Change { at, .. } => write!(f, "Change({at})"),
        }
    }
}

impl<R: Clone> ListDiff<R> {
    /// Applies the op to `list` (what a client does; the engine's tests check with it).
    pub fn apply(&self, list: &mut Vec<R>) {
        match self {
            Self::Reset { rows } => *list = rows.clone(),
            Self::Insert { at, rows } => {
                let at = (*at as usize).min(list.len());
                list.splice(at..at, rows.iter().cloned());
            }
            Self::Remove { at, n } => {
                let at = (*at as usize).min(list.len());
                let end = (at + *n as usize).min(list.len());
                list.drain(at..end);
            }
            Self::Move { from, to } => {
                let from = *from as usize;
                if from < list.len() {
                    let row = list.remove(from);
                    list.insert((*to as usize).min(list.len()), row);
                }
            }
            Self::Change { at, row } => {
                if let Some(slot) = list.get_mut(*at as usize) {
                    *slot = row.clone();
                }
            }
        }
    }
}

// ---- Requests ----

/// `hello`'s parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HelloParams {
    /// Who asks ("vscode 1.x", "test").
    pub client: String,
    /// [`crate::PROTOCOL`] of the client.
    pub protocol: u32,
}

/// `hello`'s answer.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HelloResult {
    /// The engine's [`crate::PROTOCOL`].
    pub protocol: u32,
    /// The engine's version.
    pub engine: String,
    /// The engine runs on the test network (`--fixture`).
    pub fixture: bool,
    /// The profile's name (`vscode`).
    pub profile: String,
    /// This connection's number (for the engine's own logs).
    pub client_id: u32,
    /// The accounts as they stand.
    pub accounts: Vec<Account>,
    /// The networks a new account can be linked on here ([`crate::method::LOGIN_START`]), in
    /// the order the engine offers them. An older engine sends none.
    #[serde(default)]
    pub networks: Vec<LinkNetwork>,
}
safe_debug!(HelloResult {
    protocol,
    fixture,
    client_id,
    networks
});

/// A network a new account can be linked on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkNetwork {
    /// The network's key, as [`Account::network`] names it and [`LoginStartParams`] takes it.
    pub network: String,
    /// Its name ("Signal").
    pub name: String,
}

/// `login.start`'s parameters: link a new account on `network` ([`LinkNetwork::network`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginStartParams {
    /// The network's key.
    pub network: String,
}

/// One value typed into a field of an input step.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginValue {
    /// The field's id ([`LoginField::id`]).
    pub id: String,
    /// What was typed (never logged).
    pub value: String,
}
safe_debug!(LoginValue { id });

/// `login.submit`'s parameters: the values of the input step that is shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginSubmitParams {
    /// One per field.
    pub values: Vec<LoginValue>,
}

/// An input field of a link step.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginField {
    /// The key of its value in [`LoginSubmitParams`].
    pub id: String,
    /// Its label.
    pub label: String,
    /// `text`, `secret` or `phone`.
    pub kind: String,
    /// What it holds at first.
    pub value: String,
    /// It must not be empty.
    pub required: bool,
    /// The quiet line under it (empty: none).
    pub note: String,
}
safe_debug!(LoginField { id, kind, required });

/// One emoji to compare with the phone's.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginEmoji {
    /// The emoji.
    pub glyph: String,
    /// Its name (for the screen reader).
    pub name: String,
}
safe_debug!(LoginEmoji {});

/// The link page as it stands: what [`crate::method::LOGIN_START`] answers and
/// [`LoginViewEvent`] carries. The words are the view model's, as the app shows them.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginView {
    /// What to draw: `waiting`, `qr`, `code`, `emoji`, `input`, `progress`, `done`, `failed`.
    pub kind: String,
    /// The step's id (`device-name`, `qr`, `linking`, `done`, …).
    pub step: String,
    /// The network's key.
    pub network: String,
    /// The heading.
    pub title: String,
    /// The line below it.
    pub hint: String,
    /// Numbered instructions (empty: the hint stands alone).
    pub steps: Vec<String>,
    /// The line above input fields (empty: none).
    pub explain: String,
    /// The QR code's text (a secret: never logged); empty when the step shows none.
    pub qr: String,
    /// The QR code is replaced while the page waits (the page says so).
    pub rotates: bool,
    /// The pairing code to type on the phone (a secret); empty when none.
    pub code: String,
    /// Emoji to compare.
    pub emoji: Vec<LoginEmoji>,
    /// Input fields.
    pub fields: Vec<LoginField>,
    /// Progress 0 … 1, or -1 when it cannot be told.
    pub progress: f64,
    /// The error of a failed step.
    pub error: String,
    /// "Try Again" is offered (a new [`crate::method::LOGIN_START`] does it).
    pub retry: bool,
    /// The label of the button that leaves a failed link (empty: none).
    pub leave: String,
}
safe_debug!(LoginView {
    kind,
    step,
    network,
    rotates,
    progress,
    retry
});

/// `chats.subscribe`'s answer: the list as it stands; [`ChatsDiff`] follows.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatsSubscribeResult {
    /// The rows, in list order.
    pub rows: Vec<ChatRow>,
    /// Unread messages of the chats that are not muted.
    pub unread_total: u32,
}
safe_debug!(ChatsSubscribeResult { unread_total });

/// The parameters of the methods about one chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
}

/// `chat.open`'s answer: the chat as it stands now (`loaded` false: the rows come with the first
/// [`ChatDiff`]).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatOpenResult {
    /// The header, when known yet.
    pub header: Option<ChatHeader>,
    /// The rows, oldest first.
    pub rows: Vec<MessageRow>,
    /// Paging.
    pub paging: Paging,
    /// The first page is there.
    pub loaded: bool,
}
safe_debug!(ChatOpenResult { paging, loaded });

/// `chat.send`'s parameters.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The text as typed.
    pub text: String,
    /// The message it answers.
    #[ts(type = "number | null")]
    #[serde(default)]
    pub reply_to: Option<i64>,
}
safe_debug!(SendParams { chat, reply_to });

/// `chat.send`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    /// The new message's id, when it was stored at once.
    #[ts(type = "number | null")]
    pub message: Option<i64>,
}

/// `client.focus`'s parameters: this window's state.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FocusParams {
    /// The window has the keyboard focus.
    pub focused: bool,
    /// The chat of the active editor tab, when it is a chat.
    #[ts(type = "number | null")]
    #[serde(default)]
    pub active_chat: Option<i64>,
    /// Every chat whose tab is visible (the active one included).
    #[ts(type = "Array<number>")]
    #[serde(default)]
    pub visible_chats: Vec<i64>,
}

/// `avatar.get`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AvatarParams {
    /// A row's avatar key.
    pub key: String,
}

/// `avatar.get`'s answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AvatarResult {
    /// `image/png`, `image/jpeg`, `image/webp` or `image/gif`.
    pub mime: String,
    /// The picture, base64.
    pub data: String,
}
safe_debug!(AvatarResult { mime });

/// An empty answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Empty {}

// ---- Notifications ----

/// `chats.diff`.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatsDiff {
    /// The ops, in order.
    pub ops: Vec<ListDiff<ChatRow>>,
    /// Unread messages of the chats that are not muted.
    pub unread_total: u32,
}
safe_debug!(ChatsDiff { ops, unread_total });

/// `accounts.changed`: the whole account list (it is short).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountsChanged {
    /// The accounts.
    pub accounts: Vec<Account>,
}
safe_debug!(AccountsChanged { accounts });

/// `chat.diff`: the rows of an open chat changed.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatDiff {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The ops, in order (rows oldest first).
    pub ops: Vec<ListDiff<MessageRow>>,
    /// Paging after them.
    pub paging: Paging,
}
safe_debug!(ChatDiff { chat, ops, paging });

/// `chat.header`.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatHeaderEvent {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The header (`None`: the chat is gone).
    pub header: Option<ChatHeader>,
}
safe_debug!(ChatHeaderEvent { chat });

/// `notify`: a new incoming message that the user should hear of. Sent to one client: the
/// focused one, else the one that had the focus last (its window shows it when the user is back).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NotifyEvent {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The message.
    #[ts(type = "number")]
    pub message: i64,
    /// The chat's title as the list has it (may be empty for a chat the list does not show).
    pub title: String,
    /// We are mentioned.
    pub mentions_me: bool,
}
safe_debug!(NotifyEvent {
    chat,
    message,
    mentions_me
});

/// `login.view`: the link page changed; it goes to the client that started the link only.
/// `None`: the link is over (cancelled, or the engine let it go); after `done` comes `None`
/// once the new account is in the list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginViewEvent {
    /// The page, or `None` when the link is over.
    pub view: Option<LoginView>,
}

/// `engine.closing`: the engine stops; the connection ends after this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EngineClosing {
    /// `stop` (asked), `idle` (no client for the grace time), `core` (the core stopped).
    pub reason: String,
}
