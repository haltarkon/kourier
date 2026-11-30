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
    /// A picture, GIF, sticker or video.
    Image(ImageItem),
    /// Several pictures and videos of one message: the viewer steps through `items`, the grid
    /// draws `rows`.
    Album {
        /// Every picture and video of the album, in order.
        items: Vec<ImageItem>,
        /// The justified rows of the first tiles (the view model's `media_layout`, as it is).
        rows: Vec<AlbumRow>,
        /// How many items there are in all (the tiles show some of them; a "+N" is drawn for
        /// the rest).
        total: u32,
        /// The one ring of the "+N" tile while the pictures behind it wait or go up.
        more: Option<Upload>,
    },
    /// A file, audio file or voice note.
    File(FileItem),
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
            Self::Image(i) => f.debug_tuple("Image").field(i).finish(),
            Self::Album { items, total, .. } => f
                .debug_struct("Album")
                .field("items", &items.len())
                .field("total", total)
                .finish(),
            Self::File(i) => f.debug_tuple("File").field(i).finish(),
            Self::Note { .. } => f.write_str("Note"),
        }
    }
}

/// What a client may ask `media.thumb` for: the attachment, and which pictures exist for it
/// now (the view model's own rule: a thumbnail and a full picture once the file is here, a
/// placeholder when it has a blurhash).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaRef {
    /// The attachment's id (what every `media.*` method takes).
    #[ts(type = "number")]
    pub attachment: i64,
    /// A key that changes when the picture may differ (state, size, thumbnail): a client's
    /// cache key. Empty while nothing can be asked for.
    pub rev: String,
    /// `media.thumb` with variant `thumb` answers.
    pub thumb: bool,
    /// `media.thumb` with variant `full` answers.
    pub full: bool,
    /// `media.thumb` with variant `blurhash` answers.
    pub blurhash: bool,
}
safe_debug!(MediaRef {
    attachment,
    rev,
    thumb,
    full,
    blurhash
});

/// The ring on an own attachment that waits to go up or goes up.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    /// How much is up, 0 to 1.
    pub share: f32,
    /// The percentage as the ring's note writes it ("45%"), empty when nothing is reported.
    pub label: String,
    /// The core accepts `message.cancel` for the message now.
    pub cancel: bool,
}
safe_debug!(Upload { share, cancel });

/// One row of an album's grid.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRow {
    /// The index of the row's first tile in the album's shown tiles (the first items).
    pub first: u32,
    /// How many tiles the row has.
    pub count: u32,
    /// The sum of the tiles' aspects: the row is `1 / aspect` of the album's width tall.
    pub aspect: f64,
    /// For each tile of the row, the share (0 to 1) of the row's width at which it begins.
    pub prefix: Vec<f64>,
}
safe_debug!(AlbumRow { first, count });

/// A picture, GIF, sticker or video of a message (the fields of `image` and of an album's
/// items).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImageItem {
    /// What can be asked for.
    pub media: MediaRef,
    /// `image`, `gif` or `video`.
    pub kind: String,
    /// Pixel width, 0 when unknown.
    pub width: u32,
    /// Pixel height, 0 when unknown.
    pub height: u32,
    /// A GIF or WebP sticker that plays (`media.thumb` answers its own bytes while small).
    pub animated: bool,
    /// A sticker: no bubble.
    pub sticker: bool,
    /// A video, or a GIF that is one: no still can be asked for, only the placeholder.
    pub clip: bool,
    /// The type the SENDER stated is a well-known picture or video type (a video of another
    /// type asks before another application opens it). A claim of a contact: see
    /// [`FileItem::stated_media`].
    pub stated_media: bool,
    /// Size or duration ("1.2 MB", "0:42"), or "GIF".
    pub label: String,
    /// The download state: `remote`, `downloading`, `local`, `failed`, `expired`,
    /// `unavailable`, `asking`, `noanswer`, `nomessage` or `nofile`.
    pub state: String,
    /// What the state says in words (translated), empty for a state that needs none.
    pub note: String,
    /// `note` in a few words, for a pill on a picture.
    pub short_note: String,
    /// Download progress, 0 to 1.
    pub progress: f32,
    /// A click asks the user's phone to upload it again (`media.download` does).
    pub ask: bool,
    /// `media.save` accepts it.
    pub save: bool,
    /// The ring of an own picture on its way.
    pub upload: Option<Upload>,
}
safe_debug!(ImageItem {
    media,
    kind,
    width,
    height,
    animated,
    sticker,
    clip,
    stated_media,
    state,
    ask,
    save,
    upload
});

/// A file, audio file or voice note of a message.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileItem {
    /// The attachment's id.
    #[ts(type = "number")]
    pub attachment: i64,
    /// `file`, `audio` or `voice`.
    pub kind: String,
    /// The type the SENDER stated is a picture, sound or video type. It is a claim of a contact:
    /// a client may hand the copy to another application without asking only when the sniffed
    /// type of the copy (`OpenResult.mime`) is a picture, sound or video type as well.
    pub stated_media: bool,
    /// The file's name ("Voice message" for a voice note).
    pub name: String,
    /// "2.4 MB · PDF", or a voice note's length.
    pub detail: String,
    /// The Breeze icon name for its type.
    pub icon: String,
    /// A voice note.
    pub voice: bool,
    /// The download state, as for [`ImageItem::state`].
    pub state: String,
    /// What the state says in words (translated), empty for a state that needs none.
    pub note: String,
    /// `note` in a few words.
    pub short_note: String,
    /// Download progress, 0 to 1.
    pub progress: f32,
    /// A click asks the user's phone to upload it again.
    pub ask: bool,
    /// `media.save` accepts it.
    pub save: bool,
    /// The ring of an own file on its way.
    pub upload: Option<Upload>,
}
safe_debug!(FileItem {
    attachment,
    kind,
    stated_media,
    voice,
    state,
    ask,
    save,
    upload
});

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

/// What the user may do with a message right now: the core's own checks (its `MessageActions`,
/// each the answer of the check its command runs), so a client's menus and keys offer exactly
/// these and decide none of it. All false for markers and system rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct MessageActions {
    /// A new message may quote it (`chat.send` with `replyTo`).
    pub reply: bool,
    /// A reaction may be added or removed (`message.react`).
    pub react: bool,
    /// Its text may be edited (`chat.editTarget`, `message.edit`).
    pub edit: bool,
    /// It has text to copy.
    pub copy: bool,
    /// It may be deleted on this account (`message.delete`, `forEveryone` false).
    pub delete_for_me: bool,
    /// It may be deleted for everyone (`message.delete`, `forEveryone` true).
    pub delete_for_everyone: bool,
    /// Nobody has it yet (queued or failed): a delete takes it back, so a menu offers one entry
    /// and no "for everyone" choice.
    pub take_back: bool,
}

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
    /// What the user may do with it now.
    #[serde(default)]
    pub actions: MessageActions,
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
    /// The directory every [`OpenResult::path`] lies inside (the profile's tmpfs media
    /// directory), for the client's `localResourceRoots`. A path (never logged).
    #[serde(default)]
    pub media_dir: String,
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
    /// The network is on: a link of it can start in this run. An experimental network the
    /// person has not turned on is off; accepting its warning turns it on and restarts the
    /// engine ([`LoginAcceptResult::restarting`]). It follows the PREFERENCE, not what this run
    /// registered.
    #[serde(default)]
    pub on: bool,
    /// The network is experimental (it is off until the person turns it on).
    #[serde(default)]
    pub experimental: bool,
    /// [`crate::method::LOGIN_START`] answers the warning page (`kind` `risk`) first and starts
    /// nothing; [`crate::method::LOGIN_ACCEPT`] goes on.
    #[serde(default)]
    pub asks_first: bool,
    /// The row's quiet line ("Off · experimental" while an experimental network is off; empty:
    /// none). The view model's words.
    #[serde(default)]
    pub description: String,
}

/// `login.start`'s parameters: link a new account on `network` ([`LinkNetwork::network`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginStartParams {
    /// The network's key.
    pub network: String,
}

/// `login.accept`'s parameters: the person ticked the warning that
/// [`crate::method::LOGIN_START`] answered for `network` and pressed its `accept` button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginAcceptParams {
    /// The network's key (the one of the warning this connection was shown).
    pub network: String,
    /// Restart although work still runs ([`LoginAcceptResult::busy`] asked first and the
    /// person agreed). Without it an accept that would restart while a pushed history, a
    /// history transfer or the update after a link runs does not restart.
    #[serde(default)]
    pub force: bool,
}

/// What a restart would cut off, as the Qt window's "Restart Kourier?" question words it
/// (`MainWindow.restartAsking`). The view model's words, translated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestartBusy {
    /// The question's title ("Restart Kourier?").
    pub title: String,
    /// What still runs and what a restart does to it.
    pub question: String,
    /// The confirming button ("Restart"): [`LoginAcceptParams::force`] goes on.
    pub restart: String,
    /// The button that keeps the engine running ("Cancel"): the default answer.
    pub cancel: String,
}

/// `login.accept`'s answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginAcceptResult {
    /// The network was off: the engine turned it on in the profile's preferences and restarts
    /// (every client gets [`EngineClosing`] with the reason `restart`, then the engine replaces
    /// itself on the same socket path). No link started: after the reattach the client that
    /// accepted sends [`crate::method::LOGIN_START`] and [`crate::method::LOGIN_ACCEPT`] again.
    pub restarting: bool,
    /// The network was on: the link's first page, as [`crate::method::LOGIN_START`] answers it
    /// for a network that asks nothing first. `None` while restarting.
    pub view: Option<LoginView>,
    /// The network was off but work still runs that a restart would cut off (the Qt window
    /// asks first, `MainWindow.restartAsking`): NOTHING was written, `restarting` is false and
    /// `view` is `None`. Put the question to the person; "Restart" sends
    /// [`LoginAcceptParams::force`] `true`, "Cancel" sends nothing.
    #[serde(default)]
    pub busy: Option<RestartBusy>,
}

/// `login.switchFlow`'s parameters: link the same network the other way the page offers
/// ([`LoginView::other_flow`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LoginSwitchFlowParams {
    /// The flow's id (`qr`, `pair-code`), the page's [`LoginView::other_flow`].
    pub flow: String,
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
    /// What to draw: `waiting`, `qr`, `code`, `emoji`, `input`, `progress`, `done`, `failed`, or
    /// `risk`: the warning before a link of a network that asks first (the fields from
    /// [`LoginView::paragraphs`] to [`LoginView::restart_note`]; nothing started yet).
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
    /// The other way of linking this network that the page offers (`qr`, `pair-code`; empty:
    /// none): [`crate::method::LOGIN_SWITCH_FLOW`] with it switches.
    #[serde(default)]
    pub other_flow: String,
    /// The label of the button that switches ("Link with Phone Number Instead").
    #[serde(default)]
    pub other_flow_label: String,
    /// `risk`: the warning's paragraphs, plain text (empty for every other kind).
    #[serde(default)]
    pub paragraphs: Vec<String>,
    /// `risk`: the label of the box the person ticks before `accept` works (never ticked at
    /// first, never remembered; empty: no box).
    #[serde(default)]
    pub confirm: String,
    /// `risk`: the button that goes on ([`crate::method::LOGIN_ACCEPT`]): "Continue", or "Turn
    /// On and Restart" while the network is off.
    #[serde(default)]
    pub accept: String,
    /// `risk`: the button that goes back without linking ([`crate::method::LOGIN_CANCEL`]).
    #[serde(default)]
    pub cancel: String,
    /// `risk`: what the disabled `accept` says to the screen reader (its accessible
    /// description).
    #[serde(default)]
    pub accept_hint: String,
    /// `risk`: the line under the box when accepting restarts the engine (empty: the network is
    /// on).
    #[serde(default)]
    pub restart_note: String,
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
    /// The text is Markdown: its bold, italic, strike, inline code, `||spoilers||` and links
    /// go out in the network's own form (what the chat cannot carry goes as plain text);
    /// fenced code blocks go as typed, fences included. False: the text goes as typed.
    #[serde(default)]
    pub markdown: bool,
}
safe_debug!(SendParams {
    chat,
    reply_to,
    markdown
});

/// `chat.send`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    /// The new message's id, when it was stored at once.
    #[ts(type = "number | null")]
    pub message: Option<i64>,
}

/// `message.react`'s parameters: add or take back our reaction.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReactParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The message.
    #[ts(type = "number")]
    pub message: i64,
    /// The emoji.
    pub emoji: String,
    /// Take our reaction back instead.
    #[serde(default)]
    pub remove: bool,
}
safe_debug!(ReactParams {
    chat,
    message,
    remove
});

/// `message.edit`'s parameters: the new text of an own message (`actions.edit`). The chat must
/// be open for this client.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EditParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The message.
    #[ts(type = "number")]
    pub message: i64,
    /// The new text.
    pub text: String,
    /// The text is Markdown, as in [`SendParams::markdown`].
    #[serde(default)]
    pub markdown: bool,
    /// The offer `chat.editTarget` gave for this editor.
    #[ts(type = "number | null")]
    #[serde(default)]
    pub offer: Option<i64>,
}
safe_debug!(EditParams {
    chat,
    message,
    markdown
});

/// `message.delete`'s parameters (`actions.deleteForMe`, `deleteForEveryone`, `takeBack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeleteParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The message.
    #[ts(type = "number")]
    pub message: i64,
    /// For everyone (`actions.deleteForEveryone`); false: on this account only, or taken back
    /// when `actions.takeBack`.
    #[serde(default)]
    pub for_everyone: bool,
}

/// `chat.markUnread`'s parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MarkUnreadParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// Marked as unread (false: the mark is taken away).
    pub marked: bool,
}

/// `chat.editTarget`'s parameters: which message to edit. The chat must be open for this
/// client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EditTargetParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The message; `None`: our newest message that may be edited ("edit last").
    #[ts(type = "number | null")]
    #[serde(default)]
    pub message: Option<i64>,
}

/// `chat.editTarget`'s answer ([`crate::error::NOT_FOUND`] when there is nothing to edit).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EditTarget {
    /// The message.
    #[ts(type = "number")]
    pub message: i64,
    /// Its text as Markdown, for the composer (sent back with `message.edit`, `markdown` true).
    pub text: String,
    /// This editor's offer: send it back with `message.edit`.
    #[ts(type = "number")]
    pub offer: i64,
    /// The Markdown could not say a spoiler of the message: hidden text the composer does not
    /// show. A save keeps it hidden where the text around it is left unchanged.
    pub hidden_lost: bool,
}
safe_debug!(EditTarget {
    message,
    offer,
    hidden_lost
});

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

/// Which picture `media.thumb` makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ThumbVariant {
    /// The timeline's picture.
    Thumb,
    /// The viewer's picture.
    Full,
    /// The small stand-in made from the blurhash.
    Blurhash,
}

/// `media.thumb`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ThumbParams {
    /// The attachment's id.
    #[ts(type = "number")]
    pub attachment: i64,
    /// The row's [`MediaRef::rev`]: only the client's cache key, the answer is the picture now.
    #[serde(default)]
    pub rev: String,
    /// Which picture.
    pub variant: ThumbVariant,
    /// The longest edge wanted in pixels (at most 2048; a picture is never made larger).
    pub edge: u32,
}

/// `media.thumb`'s answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ThumbResult {
    /// `image/jpeg`, `image/png`, `image/gif` or `image/webp`, from the bytes themselves.
    pub mime: String,
    /// The picture, base64.
    pub data: String,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}
safe_debug!(ThumbResult {
    mime,
    width,
    height
});

/// The parameters of the methods that name one attachment (`media.facts`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentParams {
    /// The attachment's id.
    #[ts(type = "number")]
    pub attachment: i64,
}

/// `media.facts`' answer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FactsResult {
    /// The file name the app would offer for "Save As" (sender, date, type; one path
    /// component).
    pub name: String,
    /// The attachment's plaintext size in bytes, as the core recorded it; `None` when it did
    /// not (a client that must refuse a file over its cap before a copy treats that as unknown).
    #[serde(default)]
    #[ts(type = "number | null")]
    pub size: Option<u64>,
}
safe_debug!(FactsResult {});

/// `media.open`'s answer: the plaintext copy.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenResult {
    /// The copy's absolute path, inside [`HelloResult::media_dir`] (never logged).
    pub path: String,
    /// The type of the copy, read from its first bytes (never the sender's stated type);
    /// `application/octet-stream` when the bytes name none.
    pub mime: String,
    /// The copy's length in bytes.
    #[ts(type = "number")]
    pub size: u64,
}
safe_debug!(OpenResult { mime, size });

/// `media.save`'s parameters.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SaveParams {
    /// The attachment's id.
    #[ts(type = "number")]
    pub attachment: i64,
    /// The folder: an absolute path (never logged).
    pub dir: String,
    /// The file name: ONE path component (no `/`, not `.` or `..`, not empty, no NUL; never
    /// logged).
    pub name: String,
    /// Replace a file of that name instead of answering [`crate::error::EXISTS`].
    #[serde(default)]
    pub replace: bool,
}
safe_debug!(SaveParams {
    attachment,
    replace
});

/// `media.save`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveResult {
    /// The length of the written file in bytes.
    #[ts(type = "number")]
    pub bytes: u64,
}

/// `message.cancel`'s parameters: the message whose upload stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    /// The message's id.
    #[ts(type = "number")]
    pub message: i64,
}

/// Which attachments `chat.media` lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MediaPageKind {
    /// Pictures, videos and GIFs.
    Visual,
    /// Files and audio files.
    Files,
}

/// Where a `chat.media` page goes on (newest first). `idx: null` starts AT the message's first
/// attachment: the way a viewer reads a whole album.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaCursor {
    /// The message's sort key (an entry's `sortKey`).
    #[ts(type = "number")]
    pub sort_key: i64,
    /// The message.
    #[ts(type = "number")]
    pub message: i64,
    /// After the attachment at this place in the message; `null`: from its first one.
    #[serde(default)]
    pub idx: Option<u32>,
}

/// `chat.media`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatMediaParams {
    /// The chat.
    #[ts(type = "number")]
    pub chat: i64,
    /// Which attachments.
    pub kind: MediaPageKind,
    /// Where to go on; `null` or absent: the newest.
    #[serde(default)]
    pub before: Option<MediaCursor>,
    /// How many at most (the engine holds it to 1 to 200).
    pub limit: u32,
}

/// One attachment of a `chat.media` page.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatMediaEntry {
    /// The message it belongs to.
    #[ts(type = "number")]
    pub message: i64,
    /// The message's sort key (with `message` and `idx`: the next page's cursor).
    #[ts(type = "number")]
    pub sort_key: i64,
    /// The attachment's place in its message.
    pub idx: u32,
    /// The attachment's id.
    #[ts(type = "number")]
    pub attachment: i64,
    /// `image`, `gif`, `video`, `audio`, `voice` or `file`.
    pub kind: String,
    /// The type the sender stated (a hint: `media.thumb` sniffs the bytes).
    pub mime: String,
    /// Pixel width, 0 when unknown.
    pub width: u32,
    /// Pixel height, 0 when unknown.
    pub height: u32,
    /// The download state, as for [`ImageItem::state`].
    pub state: String,
    /// `media.save` accepts it.
    pub save: bool,
    /// The [`MediaRef::rev`] key.
    pub rev: String,
}
safe_debug!(ChatMediaEntry {
    message,
    sort_key,
    idx,
    attachment,
    kind,
    state,
    save
});

/// `chat.media`'s answer.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatMediaResult {
    /// The attachments, newest message first.
    pub items: Vec<ChatMediaEntry>,
    /// More of this kind lie after the last item.
    pub more: bool,
    /// The other kind has attachments in this chat too (only said with the first page).
    pub other: bool,
}
safe_debug!(ChatMediaResult { items, more, other });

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
    /// The chat's title as the list has it (may be empty for a chat the list does not show,
    /// and is empty when the notification-content preference hides names).
    pub title: String,
    /// We are mentioned.
    pub mentions_me: bool,
    /// Who wrote it (empty when the preference hides names).
    #[serde(default)]
    pub author: String,
    /// The message in one short line, as the chat list previews it (empty when the preference
    /// hides messages).
    #[serde(default)]
    pub preview: String,
}
safe_debug!(NotifyEvent {
    chat,
    message,
    mentions_me
});

/// `chat.notice`: something the user asked for did not happen (an edit, reaction or delete the
/// network refused), in the view model's words. Sent to the clients that have the chat open,
/// else to the focused one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatNotice {
    /// Conversation id, when the notice is about one chat.
    #[ts(type = "number | null")]
    pub chat: Option<i64>,
    /// The words to show.
    pub text: String,
}
safe_debug!(ChatNotice { chat });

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
    /// `stop` (asked), `idle` (no client for the grace time), `core` (the core stopped),
    /// `signal` (SIGTERM or SIGINT), or `restart`: the engine replaces itself on the same socket
    /// path ([`LoginAcceptResult::restarting`]); a client reconnects (connect only, never starts
    /// an engine) and sends `hello` again. A fixture engine comes back with a NEW profile: every
    /// id it gave before (accounts, chats, messages, media, avatars) is void.
    pub reason: String,
}

// ---- The composer's file strip (X4c1) ----

/// `strip.add`'s parameters.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripAddParams {
    /// Conversation id (the client must have it open).
    #[ts(type = "number")]
    pub chat: i64,
    /// Absolute paths of files or folders (no NUL, no `..`).
    pub paths: Vec<String>,
}
safe_debug!(StripAddParams { chat });

/// `strip.add`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripAddResult {
    /// How many entries joined the strip.
    pub added: u32,
}

/// `strip.paste`'s parameters: a pasted file in chunks (at most 4 MiB raw per call).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripPasteParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The file's name, when the clipboard gave one (first call only).
    #[serde(default)]
    pub name: Option<String>,
    /// The bytes of this chunk, base64.
    pub data: String,
    /// The `upload` an earlier call answered; absent on the first call.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub upload: Option<u64>,
    /// This chunk is the last: the file is closed and added.
    #[serde(default)]
    pub last: bool,
}
safe_debug!(StripPasteParams { chat, upload, last });

/// `strip.paste`'s answer: `upload` while more chunks are expected, `id` once the row is added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripPasteResult {
    /// The upload to continue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "number | null")]
    pub upload: Option<u64>,
    /// The new row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "number | null")]
    pub id: Option<u64>,
}

/// The parameters of `strip.remove` and `strip.thumb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripRowParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The row's id.
    #[ts(type = "number")]
    pub id: u64,
}

/// `strip.asFile`'s parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripAsFileParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The row's id.
    #[ts(type = "number")]
    pub id: u64,
    /// Send it as the file it is.
    pub as_file: bool,
}

/// `strip.context`'s parameters: the composer's caption and quote.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripContextParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The caption as typed (Markdown).
    pub text: String,
    /// The quoted message.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub reply_to: Option<i64>,
}
safe_debug!(StripContextParams { chat, reply_to });

/// `strip.answerFolders`'s parameters.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripAnswerFoldersParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// `add`, `zip`, `back` or `cancel`.
    pub answer: String,
}
safe_debug!(StripAnswerFoldersParams { chat, answer });

/// `strip.answerLocation`'s parameters.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripAnswerLocationParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// `send`, `hold` or `dismiss`.
    pub answer: String,
    /// "Remember my choice": `ask`, `always` or `never` (applied answers only).
    #[serde(default)]
    pub remember: Option<String>,
}
safe_debug!(StripAnswerLocationParams {
    chat,
    answer,
    remember
});

/// `strip.answerLocation`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripAnswerLocationResult {
    /// The answer did something (not stale, a question stood).
    pub applied: bool,
    /// Files went out with it.
    pub sent: bool,
}

/// One way a remembered choice can stand.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PrefOption {
    /// The word the wire uses: `ask`, `always` or `never`.
    pub id: String,
    /// The menu entry ("Ask each time").
    pub label: String,
    /// The sentence that says what it does.
    pub detail: String,
}
safe_debug!(PrefOption { id });

/// A remembered choice with its words and the way it stands.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PrefChoice {
    /// What it is about ("Files with location data").
    pub title: String,
    /// The `id` of the choice that stands.
    pub value: String,
    /// Every choice, in the order to show.
    pub choices: Vec<PrefOption>,
}
safe_debug!(PrefChoice { value });

/// `prefs.get`'s and `prefs.set`'s answer: the remembered choices as they stand.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PrefsState {
    /// What is done with files that hold where they were taken (the question of
    /// `strip.send`; the choice `strip.answerLocation`'s `remember` writes).
    pub location_files: PrefChoice,
}
safe_debug!(PrefsState { location_files });

/// `prefs.set`'s parameters.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PrefsSetParams {
    /// `ask`, `always` or `never`; absent or null leaves the choice as it is.
    #[serde(default)]
    pub location_files: Option<String>,
}
safe_debug!(PrefsSetParams { location_files });

/// `strip.send`'s parameters.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripSendParams {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The caption (Markdown).
    pub text: String,
    /// The quoted message.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub reply_to: Option<i64>,
}
safe_debug!(StripSendParams { chat, reply_to });

/// `strip.send`'s answer: `sent`, `asked` (the location question is open), `wait`, `busy`,
/// `held` or `text` (the strip had no files: send the text with `chat.send`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripSendResult {
    /// What the press did.
    pub step: String,
}

/// One row of the strip (no path, no icon: the client knows what it added).
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripRow {
    /// The row's id.
    #[ts(type = "number")]
    pub id: u64,
    /// The file name.
    pub name: String,
    /// `image`, `gif`, `video`, `audio`, `voice` or `file`.
    pub kind: String,
    /// The file may be previewed (`strip.thumb`).
    pub picture: bool,
    /// "1.2 MB"; empty while unknown.
    pub size: String,
    /// Why it cannot be sent; empty when it can.
    pub reason: String,
    /// The message it travels in, from 1; 0 unknown.
    pub part: u32,
    /// First file of its message.
    pub part_first: bool,
    /// Last file of its message.
    pub part_last: bool,
    /// The joining line passes this row.
    pub part_through: bool,
    /// It can be sent as the file it is instead.
    pub can_original: bool,
    /// It is sent as the file it is.
    pub as_file: bool,
    /// A line worth knowing that holds nothing back.
    pub note: String,
    /// For a folder: where it stands; empty for a file.
    pub stage: String,
    /// For a folder being packed: thousandths.
    pub progress: u16,
    /// The second line speaks of the location.
    pub located: bool,
}
safe_debug!(StripRow {
    id,
    kind,
    picture,
    part,
    stage
});

/// The line above the strip.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripSummary {
    /// Files.
    pub files: u32,
    /// Folders that wait or work.
    pub folders: u32,
    /// Files the network cannot take.
    pub refused: u32,
    /// Messages the files become (0 while unplanned).
    pub messages: u32,
    /// The caption goes first as text of its own.
    pub lead_text: bool,
    /// "7 files, 4 messages · 12.4 MB".
    pub text: String,
}
safe_debug!(StripSummary {
    files,
    folders,
    refused,
    messages,
    lead_text
});

/// The counts a send button needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripCounts {
    /// Rows (files and folders).
    pub attachments: u32,
    /// What a press of Send would take now.
    pub sendable: u32,
    /// Refused files.
    pub refused: u32,
    /// Messages (files plus the caption's).
    pub messages: u32,
    /// The core's plan is in.
    pub planned: bool,
}

/// Files the core is still preparing for this chat: the CHAT's count, every client's sends in it
/// together, not only the receiving client's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripPreparing {
    /// Files being prepared.
    pub files: u32,
    /// Of them, copied already.
    pub done: u32,
}

/// The folder question, with Qt's keys and words.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripFolderQuestion {
    /// "Send a Folder".
    pub title: String,
    /// What the folders hold.
    pub text: String,
    /// What a walk left out.
    pub skipped: String,
    /// The first answer.
    pub add_label: String,
    /// What it does.
    pub add_hint: String,
    /// The second answer.
    pub zip_label: String,
    /// What it does.
    pub zip_hint: String,
    /// The second answer can be given.
    pub can_zip: bool,
    /// The second question.
    pub confirm: String,
    /// Its yes.
    pub confirm_label: String,
    /// The user is at the second step.
    pub confirming: bool,
}

/// The location question, with Qt's keys and words.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripLocationQuestion {
    /// The title.
    pub title: String,
    /// The text.
    pub text: String,
    /// "and %1 more".
    pub more: String,
    /// What Don't Send still sends.
    pub still_goes: String,
    /// The focus belongs on Don't Send.
    pub focus_dont_send: bool,
    /// What a screen reader is told.
    pub accessible: String,
    /// "Send with Location".
    pub send_label: String,
    /// "Don't Send".
    pub hold_label: String,
    /// "Remember my choice".
    pub remember_label: String,
    /// "You can change this in Settings."
    pub settings_hint: String,
    /// The names of the files.
    pub names: Vec<String>,
    /// How many files.
    pub count: u32,
}

/// `strip.changed` and `strip.get`: the strip as it stands.
#[derive(Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StripState {
    /// Conversation id.
    #[ts(type = "number")]
    pub chat: i64,
    /// The rows.
    pub rows: Vec<StripRow>,
    /// The summary.
    pub summary: StripSummary,
    /// The counts.
    pub counts: StripCounts,
    /// The hint under the strip.
    pub hint: String,
    /// What the core still prepares.
    pub preparing: StripPreparing,
    /// The folder question, when one stands.
    #[serde(default)]
    pub folder_question: Option<StripFolderQuestion>,
    /// The location question, when one stands.
    #[serde(default)]
    pub location_question: Option<StripLocationQuestion>,
    /// A notice.
    #[serde(default)]
    pub notice: Option<String>,
    /// An error.
    #[serde(default)]
    pub error: Option<String>,
    /// The message a send was quoting, given back with any refusal that gives files back
    /// (whole or partial, as the Qt composer does) while the strip has no quote (one the
    /// client chose meanwhile stays). The client opens the quote when it gets this and has
    /// none, then tells the engine its quote with `strip.context`; the engine stops telling it
    /// at the next `strip.context` (with a quote, or with none once a state with this went
    /// out), `strip.send` or `strip.clear` (additive; absent when nothing was given back).
    #[ts(type = "number | null")]
    #[serde(default)]
    pub reply_to: Option<i64>,
}
safe_debug!(StripState {
    chat,
    counts,
    preparing
});
