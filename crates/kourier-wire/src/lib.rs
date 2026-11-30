//! The wire of `kourier-engine` (architecture §8.10): JSON-RPC 2.0 messages between the engine
//! and its clients, framed as LSP frames (`Content-Length: <n>\r\n\r\n<body>`), over the
//! private socket `$XDG_RUNTIME_DIR/kourier-vscode/engine.sock`.
//!
//! - [`codec`]: the framing (an incremental decoder, an encoder).
//! - [`rpc`]: requests, notifications and responses as JSON values.
//! - [`dto`]: what the messages carry (rows, diffs, parameters, results), with serde and
//!   TypeScript declarations (`bindings/kourier-wire.ts`, kept current by a test: run
//!   `KOURIER_BLESS=1 cargo test -p kourier-wire` after a change).
//! - [`method`]: the method and notification names.
//!
//! The DTOs are the engine's own projection of the view-model rows (which carry no serde): only
//! what a client draws. Ids and instants are JSON numbers (`i64` rowids and milliseconds, well
//! inside 2^53).
//!
//! Log safety (§9.1): DTOs carry names and message texts. Their `Debug` prints only ids, kinds
//! and counts; never log a message body.

pub mod codec;
pub mod dto;
pub mod rpc;

#[cfg(test)]
mod bindings;

/// The protocol version both sides name in `hello`; a change that breaks old clients bumps it.
pub const PROTOCOL: u32 = 2;

/// Method and notification names.
pub mod method {
    /// Client → engine, request: [`crate::dto::HelloParams`] → [`crate::dto::HelloResult`].
    pub const HELLO: &str = "hello";
    /// Request: the chat list, then [`CHATS_DIFF`] notifications.
    pub const CHATS_SUBSCRIBE: &str = "chats.subscribe";
    /// Request: no more [`CHATS_DIFF`].
    pub const CHATS_UNSUBSCRIBE: &str = "chats.unsubscribe";
    /// Request: open a chat for this client ([`crate::dto::ChatParams`] →
    /// [`crate::dto::ChatOpenResult`]), then [`CHAT_DIFF`] and [`CHAT_HEADER`].
    pub const CHAT_OPEN: &str = "chat.open";
    /// Request: this client closed the chat.
    pub const CHAT_CLOSE: &str = "chat.close";
    /// Request: load the page before the oldest loaded row.
    pub const CHAT_OLDER: &str = "chat.older";
    /// Request: send a text ([`crate::dto::SendParams`] → [`crate::dto::SendResult`]).
    pub const CHAT_SEND: &str = "chat.send";
    /// Request: mark the chat read.
    pub const CHAT_MARK_READ: &str = "chat.markRead";
    /// Notification or request: where this client's focus is ([`crate::dto::FocusParams`]).
    pub const CLIENT_FOCUS: &str = "client.focus";
    /// Request: an avatar picture ([`crate::dto::AvatarParams`] → [`crate::dto::AvatarResult`]).
    pub const AVATAR_GET: &str = "avatar.get";
    /// Request: a picture of an attachment ([`crate::dto::ThumbParams`] →
    /// [`crate::dto::ThumbResult`]). Decoded off the hub's thread; [`crate::error::BUSY`] when
    /// the queue is full, [`crate::error::NOT_FOUND`] when nothing can be shown.
    pub const MEDIA_THUMB: &str = "media.thumb";
    /// Request: the file name "Save As" would offer ([`crate::dto::AttachmentParams`] →
    /// [`crate::dto::FactsResult`]).
    pub const MEDIA_FACTS: &str = "media.facts";
    /// Request: a page of a chat's pictures or files ([`crate::dto::ChatMediaParams`] →
    /// [`crate::dto::ChatMediaResult`]).
    pub const CHAT_MEDIA: &str = "chat.media";
    /// Request: a plaintext copy of an attachment's file for the viewer, a player or "open
    /// with" ([`crate::dto::AttachmentParams`] → [`crate::dto::OpenResult`]). The copy is inside
    /// [`crate::dto::HelloResult::media_dir`] and stays until [`MEDIA_CLOSE`] (or until the
    /// client leaves); the mime type is read from the copy's own bytes.
    /// [`crate::error::NOT_FOUND`] when the file is not here (gone, not downloaded),
    /// [`crate::error::UNAVAILABLE`] without an answer in time, [`crate::error::BUSY`] when the
    /// client holds too many copies or asks too fast.
    pub const MEDIA_OPEN: &str = "media.open";
    /// Request: this client is done with one copy it opened ([`crate::dto::AttachmentParams`]
    /// → [`crate::dto::Empty`]); one close per open.
    pub const MEDIA_CLOSE: &str = "media.close";
    /// Request: fetch an attachment that is not here yet, or ask the phone again
    /// ([`crate::dto::AttachmentParams`] → [`crate::dto::Empty`]). Progress and the new state
    /// come as [`CHAT_DIFF`] row changes; a refusal as [`CHAT_NOTICE`].
    pub const MEDIA_DOWNLOAD: &str = "media.download";
    /// Request: write an attachment's file as `name` into the folder `dir`
    /// ([`crate::dto::SaveParams`] → [`crate::dto::SaveResult`]). `name` is one path component
    /// and `dir` is absolute ([`rpc::code::INVALID_PARAMS`] otherwise);
    /// [`crate::error::EXISTS`] when the name is taken and `replace` is not set.
    pub const MEDIA_SAVE: &str = "media.save";
    /// Request: stop a message that is uploading ([`crate::dto::CancelParams`] →
    /// [`crate::dto::Empty`]).
    pub const MESSAGE_CANCEL: &str = "message.cancel";
    /// Request: stop the engine now (every client gets [`ENGINE_CLOSING`]).
    pub const ENGINE_STOP: &str = "engine.stop";
    /// Request: link a new account ([`crate::dto::LoginStartParams`] →
    /// [`crate::dto::LoginView`]), then [`LOGIN_VIEW`] to this client. One link at a time:
    /// another client's link is refused with [`crate::error::LOGIN_BUSY`]; after a failed
    /// step the same call is "Try Again". A network that asks first
    /// ([`crate::dto::LinkNetwork::asks_first`]) answers the warning (`kind` `risk`) and starts
    /// nothing; [`LOGIN_ACCEPT`] goes on (also after a failed step: "Try Again" on such a network
    /// shows its warning again, the failed link stays with this client until it ends or cancels).
    /// A network the engine does not offer: [`crate::error::UNAVAILABLE`]. Every
    /// `login.start` (and [`LOGIN_CANCEL`]) withdraws the warning an earlier one showed this
    /// connection: [`LOGIN_ACCEPT`] goes with the warning shown last.
    pub const LOGIN_START: &str = "login.start";
    /// Request: go on past the warning [`LOGIN_START`] answered to THIS connection
    /// ([`crate::dto::LoginAcceptParams`] → [`crate::dto::LoginAcceptResult`]). The network
    /// on: the link starts (its first page, then [`LOGIN_VIEW`]). Off: the engine turns it on
    /// in the profile's preferences and restarts ([`ENGINE_CLOSING`] with `restart`), unless
    /// work still runs that a restart would cut off (a pushed history, a history transfer, the
    /// update after a link: the Qt window's `restartAsking`): then nothing is written, the
    /// answer's [`crate::dto::LoginAcceptResult::busy`] holds the question, and the same call
    /// with [`crate::dto::LoginAcceptParams::force`] `true` restarts anyway. Without the warning
    /// asked on this connection, while the engine is already stopping, or when this run checks
    /// the linked number of a development run (a restart would drop that check):
    /// [`crate::error::UNAVAILABLE`].
    pub const LOGIN_ACCEPT: &str = "login.accept";
    /// Request: link the same network the other way the page offers
    /// ([`crate::dto::LoginSwitchFlowParams`] → [`crate::dto::LoginView`]); only the client
    /// whose link runs, only the page's [`crate::dto::LoginView::other_flow`]
    /// ([`crate::error::UNAVAILABLE`] otherwise).
    pub const LOGIN_SWITCH_FLOW: &str = "login.switchFlow";
    /// Request: the values of the input step shown ([`crate::dto::LoginSubmitParams`]).
    pub const LOGIN_SUBMIT: &str = "login.submit";
    /// Request: stop this client's link (a client that leaves stops it too).
    pub const LOGIN_CANCEL: &str = "login.cancel";
    /// Request: add or take back our reaction ([`crate::dto::ReactParams`] →
    /// [`crate::dto::Empty`]).
    pub const MESSAGE_REACT: &str = "message.react";
    /// Request: edit an own message ([`crate::dto::EditParams`] → [`crate::dto::Empty`];
    /// [`crate::error::SEND_REFUSED`] when the core refuses it).
    pub const MESSAGE_EDIT: &str = "message.edit";
    /// Request: delete a message ([`crate::dto::DeleteParams`] → [`crate::dto::Empty`]).
    pub const MESSAGE_DELETE: &str = "message.delete";
    /// Request: mark a chat unread or take the mark away ([`crate::dto::MarkUnreadParams`]).
    pub const CHAT_MARK_UNREAD: &str = "chat.markUnread";
    /// Request: the message to edit and its text ([`crate::dto::EditTargetParams`] →
    /// [`crate::dto::EditTarget`]).
    pub const CHAT_EDIT_TARGET: &str = "chat.editTarget";

    /// Request: add files or folders by path to this client's strip of a chat
    /// ([`crate::dto::StripAddParams`] -> [`crate::dto::StripAddResult`]). Paths are absolute, no
    /// NUL, no `..`; one inside any Kourier profile (or a folder holding one) is refused with
    /// `INVALID_PARAMS`. [`crate::error::UNKNOWN_CHAT`] for a chat this client has not open.
    pub const STRIP_ADD: &str = "strip.add";
    /// Request: a pasted file in chunks ([`crate::dto::StripPasteParams`] ->
    /// [`crate::dto::StripPasteResult`]).
    pub const STRIP_PASTE: &str = "strip.paste";
    /// Request: take a row out of the strip ([`crate::dto::StripRowParams`]).
    pub const STRIP_REMOVE: &str = "strip.remove";
    /// Request: send a row as the file it is, or as what it holds ([`crate::dto::StripAsFileParams`]).
    pub const STRIP_AS_FILE: &str = "strip.asFile";
    /// Request: the composer's caption and quote, for the plan ([`crate::dto::StripContextParams`]).
    pub const STRIP_CONTEXT: &str = "strip.context";
    /// Request: answer the folder question ([`crate::dto::StripAnswerFoldersParams`]).
    pub const STRIP_ANSWER_FOLDERS: &str = "strip.answerFolders";
    /// Request: answer the location question ([`crate::dto::StripAnswerLocationParams`] ->
    /// [`crate::dto::StripAnswerLocationResult`]).
    pub const STRIP_ANSWER_LOCATION: &str = "strip.answerLocation";
    /// Request: send the strip's files with the caption ([`crate::dto::StripSendParams`] ->
    /// [`crate::dto::StripSendResult`]).
    pub const STRIP_SEND: &str = "strip.send";
    /// Request: empty the strip ([`crate::dto::ChatParams`]).
    pub const STRIP_CLEAR: &str = "strip.clear";
    /// Request: the strip as it stands ([`crate::dto::ChatParams`] -> [`crate::dto::StripState`]).
    pub const STRIP_GET: &str = "strip.get";
    /// Request: a small preview of a picture row ([`crate::dto::StripRowParams`] ->
    /// [`crate::dto::ThumbResult`]).
    pub const STRIP_THUMB: &str = "strip.thumb";

    /// Request: the profile's remembered choices ([`crate::dto::Empty`] ->
    /// [`crate::dto::PrefsState`]); today the one about files with location data.
    pub const PREFS_GET: &str = "prefs.get";
    /// Request: change a remembered choice ([`crate::dto::PrefsSetParams`] ->
    /// [`crate::dto::PrefsState`]). An absent field leaves that choice; an unknown word is
    /// `INVALID_PARAMS` and changes nothing.
    pub const PREFS_SET: &str = "prefs.set";

    /// Engine → client, notification: [`crate::dto::ChatsDiff`].
    pub const CHATS_DIFF: &str = "chats.diff";
    /// Notification: [`crate::dto::AccountsChanged`].
    pub const ACCOUNTS_CHANGED: &str = "accounts.changed";
    /// Notification: [`crate::dto::ChatDiff`].
    pub const CHAT_DIFF: &str = "chat.diff";
    /// Notification: [`crate::dto::ChatHeaderEvent`].
    pub const CHAT_HEADER: &str = "chat.header";
    /// Notification: [`crate::dto::NotifyEvent`].
    pub const NOTIFY: &str = "notify";
    /// Notification: [`crate::dto::EngineClosing`].
    pub const ENGINE_CLOSING: &str = "engine.closing";
    /// Notification: [`crate::dto::LoginViewEvent`].
    pub const LOGIN_VIEW: &str = "login.view";
    /// Notification: [`crate::dto::ChatNotice`].
    pub const CHAT_NOTICE: &str = "chat.notice";
    /// Notification: [`crate::dto::StripState`], to the client that owns the strip only.
    pub const STRIP_CHANGED: &str = "strip.changed";

    /// Every name, as the TypeScript `Methods` constant lists them (key, name).
    pub const ALL: [(&str, &str); 51] = [
        ("hello", HELLO),
        ("chatsSubscribe", CHATS_SUBSCRIBE),
        ("chatsUnsubscribe", CHATS_UNSUBSCRIBE),
        ("chatOpen", CHAT_OPEN),
        ("chatClose", CHAT_CLOSE),
        ("chatOlder", CHAT_OLDER),
        ("chatSend", CHAT_SEND),
        ("chatMarkRead", CHAT_MARK_READ),
        ("clientFocus", CLIENT_FOCUS),
        ("avatarGet", AVATAR_GET),
        ("mediaThumb", MEDIA_THUMB),
        ("mediaFacts", MEDIA_FACTS),
        ("chatMedia", CHAT_MEDIA),
        ("mediaOpen", MEDIA_OPEN),
        ("mediaClose", MEDIA_CLOSE),
        ("mediaDownload", MEDIA_DOWNLOAD),
        ("mediaSave", MEDIA_SAVE),
        ("messageCancel", MESSAGE_CANCEL),
        ("engineStop", ENGINE_STOP),
        ("loginStart", LOGIN_START),
        ("loginSubmit", LOGIN_SUBMIT),
        ("loginCancel", LOGIN_CANCEL),
        ("loginAccept", LOGIN_ACCEPT),
        ("loginSwitchFlow", LOGIN_SWITCH_FLOW),
        ("messageReact", MESSAGE_REACT),
        ("messageEdit", MESSAGE_EDIT),
        ("messageDelete", MESSAGE_DELETE),
        ("chatMarkUnread", CHAT_MARK_UNREAD),
        ("chatEditTarget", CHAT_EDIT_TARGET),
        ("stripAdd", STRIP_ADD),
        ("stripPaste", STRIP_PASTE),
        ("stripRemove", STRIP_REMOVE),
        ("stripAsFile", STRIP_AS_FILE),
        ("stripContext", STRIP_CONTEXT),
        ("stripAnswerFolders", STRIP_ANSWER_FOLDERS),
        ("stripAnswerLocation", STRIP_ANSWER_LOCATION),
        ("stripSend", STRIP_SEND),
        ("stripClear", STRIP_CLEAR),
        ("stripGet", STRIP_GET),
        ("stripThumb", STRIP_THUMB),
        ("prefsGet", PREFS_GET),
        ("prefsSet", PREFS_SET),
        ("chatsDiff", CHATS_DIFF),
        ("accountsChanged", ACCOUNTS_CHANGED),
        ("chatDiff", CHAT_DIFF),
        ("chatHeader", CHAT_HEADER),
        ("notify", NOTIFY),
        ("engineClosing", ENGINE_CLOSING),
        ("loginView", LOGIN_VIEW),
        ("chatNotice", CHAT_NOTICE),
        ("stripChanged", STRIP_CHANGED),
    ];
}

/// Application error codes (JSON-RPC's own are in [`rpc::code`]).
pub mod error {
    /// The chat is not known (no such conversation, or not open for this client).
    pub const UNKNOWN_CHAT: i32 = 1;
    /// The send was refused (the reason is the message).
    pub const SEND_REFUSED: i32 = 2;
    /// What was asked is not there (an avatar that is gone).
    pub const NOT_FOUND: i32 = 3;
    /// `hello` first.
    pub const NO_HELLO: i32 = 4;
    /// The client's protocol is not ours.
    pub const PROTOCOL: i32 = 5;
    /// Another client is linking an account (one link at a time), or this client has no link
    /// to submit to.
    pub const LOGIN_BUSY: i32 = 6;
    /// The network cannot be linked here (not in this build, off, or not offered by the
    /// engine).
    pub const UNAVAILABLE: i32 = 7;
    /// The engine is busy with other work (a full decode queue): ask again later.
    pub const BUSY: i32 = 8;
    /// `media.save`: a file of that name exists and `replace` was not set.
    pub const EXISTS: i32 = 9;
    /// `media.save`: the copy could not be written (no such folder, not writable, no space, the
    /// source unreadable); the message says which kind, never a name or a path.
    pub const SAVE_FAILED: i32 = 10;
}
