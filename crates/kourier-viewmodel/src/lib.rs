//! Qt-free UI projections (architecture §8.4): rows for the accounts drawer, the conversation
//! list and the timeline; grouping flags, date headers and the unread marker; previews and
//! relative time labels; message text as whitelisted RichText with spoiler ranges; UTF-16
//! helpers for the composer; the `ListOp` diff engine; and a fixture data set.
//!
//! Nothing here touches Qt or a database: the Qt layer (`kourier-qt`) converts rows to
//! `QString`/`QVariant` and applies [`diff::ListOp`]s, and a [`source::UiSource`] supplies the
//! rows: [`CoreSource`] over the core facade (§8.5), or the fixture for pure UI tests.
//! Everything is tested with plain `cargo test`. Of `kourier_core` only `facade` is used.
//!
//! Log safety (§9.1): rows contain names and message texts. Never log a row or a field of one.
//! The `Debug` impls of rows and blocks print only ids, kinds, flags and counts.

/// Implements a log-safe `Debug` (§9.1) that prints only the listed fields (ids, kinds, flags,
/// counts) and leaves names and texts out.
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
pub(crate) use safe_debug;

pub mod account_actions;
pub mod chat_media;
pub mod composer;
pub mod conversations;
pub mod core_source;
pub mod diff;
pub mod edit;
pub mod emoji;
pub mod export;
pub mod files;
pub mod filter_marks;
pub mod filters;
pub mod fixture;
pub mod forward;
pub mod group;
pub mod i18n;
pub mod layout;
pub mod login;
pub mod markdown;
pub mod markdown_in;
pub mod markdown_keep;
pub mod media;
pub mod media_layout;
pub mod names;
pub mod notify;
pub mod pagetext;
pub mod person;
pub mod preview;
pub mod printer_boxes;
pub mod readmore;
pub mod richtext;
pub mod roaming;
pub mod safety;
pub mod save_name;
pub mod search;
pub mod selection;
pub mod share;
pub mod shown_accounts;
pub mod source;
pub mod time;
pub mod timeline;
pub mod transfer;

pub use account_actions::{AccountAction, LogoutNotice};
pub use conversations::{
    AccountRow, AccountStatus, AccountTable, Banners, ChatHeader, ConversationFilter,
    ConversationRow, Hidden, PreviewSource, TableAccount, hidden_unread,
};
pub use core_source::{
    ArchiveMove, AvatarUrls, Changes, CommandSink, CoreSource, CoreSourceConfig, Paging,
    QueryTracker,
};
pub use diff::{ListOp, RoleSet};
pub use files::{
    ArchiveRule, AskedFile, Counted, FileFacts, FileRow, FileStrip, FolderCount, FolderJob,
    FolderQuestion, FolderStage, HandedFile, ListedFile, LocationAnswer, LocationOutcome,
    LocationPref, LocationQuestion, LocationSend, LocationSnapshot, PlanAnswer, PlanRequest,
    StripRules, StripSummary,
};
/// The parsed model a `ModelOpened` carries (a front-end names it without the core crate).
pub use kourier_core::facade::ModelMesh;
pub use login::{LoginView, LoginViewKind, NetworkChoice, NetworkEntry, NetworkMissing, RiskView};
pub use names::{NameMap, Names};
pub use readmore::ReadMore;
pub use richtext::{RichText, Span16};
pub use roaming::{
    AccountFacts, ChatOffer, ChatTold, LocalPick, MuteChoice, local_to_ms, mute_end,
    offer_in_account, offer_of, until_allowed, until_start,
};
pub use search::{SearchRow, SearchView, SnippetLine};
pub use shown_accounts::ShownAccounts;
pub use source::{
    EmptySource, FinishedSend, FixtureSource, MediaAnswer, ModelAnswer, RefusedSend, ReplaceNews,
    ReturnedFile, RevisionList, RevisionRow, SelectionMarkdown, SendOutcome, SourceError, UiSource,
    VideoDownload,
};
pub use time::{Calendar, FixedOffset, TimeContext};
pub use timeline::{Block, MessageRow, ModelInfo, Receipt, RowKey, RowKind};
pub use transfer::{AbandonQuestion, ReplaceQuestion, TransferPhase, TransferView};
