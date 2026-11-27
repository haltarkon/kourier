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
pub const PROTOCOL: u32 = 1;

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
    /// Request: stop the engine now (every client gets [`ENGINE_CLOSING`]).
    pub const ENGINE_STOP: &str = "engine.stop";
    /// Request: link a new account ([`crate::dto::LoginStartParams`] →
    /// [`crate::dto::LoginView`]), then [`LOGIN_VIEW`] to this client. One link at a time:
    /// another client's link is refused with [`crate::error::LOGIN_BUSY`]; after a failed
    /// step the same call is "Try Again".
    pub const LOGIN_START: &str = "login.start";
    /// Request: the values of the input step shown ([`crate::dto::LoginSubmitParams`]).
    pub const LOGIN_SUBMIT: &str = "login.submit";
    /// Request: stop this client's link (a client that leaves stops it too).
    pub const LOGIN_CANCEL: &str = "login.cancel";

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

    /// Every name, as the TypeScript `Methods` constant lists them (key, name).
    pub const ALL: [(&str, &str); 21] = [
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
        ("engineStop", ENGINE_STOP),
        ("loginStart", LOGIN_START),
        ("loginSubmit", LOGIN_SUBMIT),
        ("loginCancel", LOGIN_CANCEL),
        ("chatsDiff", CHATS_DIFF),
        ("accountsChanged", ACCOUNTS_CHANGED),
        ("chatDiff", CHAT_DIFF),
        ("chatHeader", CHAT_HEADER),
        ("notify", NOTIFY),
        ("engineClosing", ENGINE_CLOSING),
        ("loginView", LOGIN_VIEW),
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
}
