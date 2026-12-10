//! Where the UI models get their rows: a small trait the Qt layer depends on, implemented by
//! the core facade ([`crate::CoreSource`], the app), the fixture data set ([`FixtureSource`],
//! pure UI tests) and an empty source.
//!
//! The getters build rows from what the source holds now. Events and commands return
//! [`Changes`]: which models to refresh. The fixture answers synchronously; the core answers
//! through `UiEvent::QueryResult` (§8.5), which the Qt layer feeds to [`UiSource::on_event`].

use std::path::PathBuf;
use std::time::Instant;

use kourier_core::facade::UiEvent;
use kourier_model::{AccountId, AttachmentId, ConversationId, MessageId, NetworkKind, UserId};

use kourier_core::facade::FileRefusal;
use kourier_core::facade::{SearchHit, Snippet, SnippetMark};

use crate::account_actions::{AccountAction, LogoutNotice};
use crate::conversations::{
    AccountRow, Banner, Banners, ChatHeader, ConversationFilter, ConversationRow,
};
use crate::core_source::{Changes, Paging};
use crate::files::{ArchiveRule, PlanAnswer, PlanRequest, StripRules};
use crate::fixture::Fixture;
use crate::login::{LoginView, NetworkChoice, NetworkEntry, network_choices};
use crate::person::{CopyPart, CopyTarget, CopyUpdate};
use crate::richtext::RichText;
use crate::roaming::{ChatOffer, ChatTold};
use crate::search::SearchView;
use crate::time::{Calendar, TimeContext};
use crate::timeline::{self, MessageRow, QuoteBlock, RowKind, WaitLine};
use crate::transfer::{AbandonQuestion, ReplaceQuestion};

/// Why a source refused a command.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// The conversation does not exist (any more).
    #[error("unknown conversation")]
    UnknownConversation,
    /// The text is empty after normalisation.
    #[error("nothing to send")]
    Empty,
    /// Sending is not possible here; user-facing reason.
    #[error("cannot send: {0}")]
    CannotSend(String),
    /// The source has no backend for this.
    #[error("not available")]
    Unavailable,
    /// The built-in fixture data could not be built (a bug).
    #[error("invalid fixture data")]
    InvalidFixture,
}

/// The answer to one [`UiSource::open_media`].
#[derive(Clone, PartialEq, Eq)]
pub enum MediaAnswer {
    /// The plaintext copy in the tmpfs media cache (personal data: never log the path).
    Opened(AttachmentId, PathBuf),
    /// An open failed, for the attachment the core names (`ActionSubject::Attachment`).
    /// `None` only if a failure ever comes without one: it then belongs to the oldest
    /// [`UiSource::open_media`] without an answer (the core answers opens in order).
    Failed(Option<AttachmentId>),
}

impl std::fmt::Debug for MediaAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Opened(id, _) => f.debug_tuple("Opened").field(id).finish_non_exhaustive(),
            Self::Failed(id) => f.debug_tuple("Failed").field(id).finish(),
        }
    }
}

/// The answer to one [`UiSource::open_model`].
#[derive(Clone)]
pub enum ModelAnswer {
    /// The parsed model, shared with the core's event: nobody copies it.
    Opened(
        AttachmentId,
        std::sync::Arc<kourier_core::facade::ModelMesh>,
    ),
    /// An open failed, for the attachment the core names; `None` when it names none.
    Failed(Option<AttachmentId>),
}

impl std::fmt::Debug for ModelAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Opened(id, mesh) => f.debug_tuple("Opened").field(id).field(mesh).finish(),
            Self::Failed(id) => f.debug_tuple("Failed").field(id).finish(),
        }
    }
}

/// Why a save did not write a file (F3b): the class the notice names, never a path or a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFailure {
    /// The disk is full.
    NoSpace,
    /// The folder does not let this user write.
    NotWritable,
    /// The folder is gone.
    NoFolder,
    /// The message is gone, deleted or no longer savable.
    Gone,
    /// The file is not on this PC (any more).
    NotHere,
    /// The file could not be read or written for another reason.
    Other,
}

/// The choice about videos on the settings page ([`UiSource::video_download`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoDownload {
    /// Videos are downloaded as they arrive.
    pub on: bool,
    /// This computer can make still frames of videos (FFmpeg is installed).
    pub frames: bool,
}

/// What "Save as Markdown…" writes, read from the open timeline when the dialog is accepted
/// ([`UiSource::markdown_job`]): the message's text as it is NOW and the names of the people it
/// mentions only, so the worker thread that writes holds no borrow of the source.
#[derive(Clone)]
pub struct MarkdownJob {
    /// The text with its ranges (cloned; never logged).
    pub text: kourier_model::Text,
    /// The mentioned people's names, and no one else's.
    pub names: crate::names::NameMap,
}

// Log-safe (§9.1): a job holds the message's text, so its `Debug` prints the name table's size only.
crate::safe_debug!(MarkdownJob { names });

/// The answer of Save as Markdown of the selection ([`UiSource::take_markdown_selected`]): the
/// file as it will be written and the name the dialog starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectionMarkdown {
    /// The messages were read and give a file.
    Ready {
        /// The chat and the messages this answer was read for: what the front end asks again at the
        /// dialog's accept (the file is made anew then, from the core's rows of that moment).
        conv: ConversationId,
        ids: Vec<MessageId>,
        /// The suggested name, `<chat> <date> <time>.md` of the oldest message (personal data).
        name: kourier_model::Redacted<String>,
        /// The file's text (never logged, never through QML).
        text: kourier_model::Redacted<String>,
        /// How many runs of a style the writer could not write.
        lost_styles: u32,
    },
    /// The rows give nothing to write (the messages are gone).
    Empty,
    /// The core could not read the messages.
    Failed,
}

/// What a save call answers, taken with [`UiSource::take_saves`].
#[derive(Clone, PartialEq, Eq)]
pub enum SaveAnswer {
    /// The name `attachment` is offered under in the dialog ([`UiSource::ask_save`]).
    Suggested {
        /// The attachment.
        attachment: AttachmentId,
        /// The cleaned name (personal data: never log it).
        name: String,
        /// The plaintext size the core recorded, when it did.
        size: Option<u64>,
    },
    /// A save ([`UiSource::save_to`]) or a batch ([`UiSource::save_all`]) ended.
    Done(SaveOutcome),
}

/// How a save or a batch of saves ended.
#[derive(Clone, PartialEq, Eq)]
pub struct SaveOutcome {
    /// Files written.
    pub saved: u32,
    /// Files that were not written.
    pub failed: u32,
    /// The name of the last file written (the notice names it when `saved == 1`); empty when none.
    pub name: String,
    /// The folder they went into (personal data: never log it).
    pub dir: PathBuf,
    /// The class of the last failure, when `failed > 0`.
    pub failure: Option<SaveFailure>,
    /// For the end of a name ask ([`UiSource::ask_save`]) that found no attachment: the
    /// attachment asked about (the core answers its queries in any order, so a front-end that
    /// has several asks out matches the answer by it). `None` for a save or a batch.
    pub asked: Option<AttachmentId>,
}

impl std::fmt::Debug for SaveAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Suggested { attachment, .. } => f
                .debug_struct("Suggested")
                .field("attachment", attachment)
                .finish_non_exhaustive(),
            Self::Done(o) => f
                .debug_struct("Done")
                .field("saved", &o.saved)
                .field("failed", &o.failed)
                .field("failure", &o.failure)
                .finish_non_exhaustive(),
        }
    }
}

/// Files of a `SendFiles` the core did not take, handed back to the composer. Either the
/// whole request (nothing of it was queued: the files and the quote return, and the caption
/// comes back as the chat's draft, [`UiSource::draft`]), or, when the core named the files it
/// cannot take, only those: the others went out again without them ([`Self::resent`]), so
/// one file the network cannot carry never holds the others back.
#[derive(Clone, PartialEq, Eq)]
pub struct RefusedSend {
    /// The conversation it was for.
    pub conv: ConversationId,
    /// The request the core refused ([`UiSource::send_files`] returned it).
    pub request: u64,
    /// The files that come back.
    pub files: Vec<ReturnedFile>,
    /// The quoted message; `None` when the quote went out with the other files.
    pub reply_to: Option<MessageId>,
    /// How many files of the request were sent again without the refused ones.
    pub resent: usize,
    /// The request those files went out again with (`Some` exactly when `resent > 0`): the
    /// composer keeps looking after their source files under this id.
    pub resent_request: Option<u64>,
}

/// One file of a refused send on its way back to the composer.
#[derive(Clone, PartialEq, Eq)]
pub struct ReturnedFile {
    /// The file (personal data: never logged).
    pub path: PathBuf,
    /// The user had chosen to send it as the file it is.
    pub as_file: bool,
    /// Why the network cannot take it; `None`: the file could go, the request was refused
    /// for another reason.
    pub reason: Option<FileRefusal>,
}

crate::safe_debug!(ReturnedFile { as_file, reason });

impl RefusedSend {
    /// The files that come back.
    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.iter().map(|f| &f.path)
    }
}

impl std::fmt::Debug for RefusedSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RefusedSend")
            .field("conv", &self.conv)
            .field("request", &self.request)
            .field("files", &self.files.len())
            .field("reply_to", &self.reply_to)
            .field("resent", &self.resent)
            .finish_non_exhaustive()
    }
}

/// How a [`UiSource::send_files`] request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// Its messages are stored and queued: the core has its own copies of the files.
    Stored,
    /// The core did not take it; what comes back is in [`UiSource::take_refused_files`].
    Refused,
    /// Events were lost (a lagged channel): the request may still be copied, so files made
    /// for it must stay where they are.
    Unknown,
}

/// A [`UiSource::send_files`] request that is over ([`UiSource::take_finished_sends`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinishedSend {
    /// The request.
    pub request: u64,
    /// The conversation it was for.
    pub conv: ConversationId,
    /// How it ended.
    pub outcome: SendOutcome,
}

/// One version of a message in its edit history.
#[derive(Clone, PartialEq)]
pub struct RevisionRow {
    /// The text of this version; `None`: a message with files that had no caption then.
    pub text: Option<RichText>,
    /// When it was written ("Today 14:02", "12 Mar 09:15").
    pub when: String,
    /// The message as first sent.
    pub original: bool,
    /// The version the timeline shows.
    pub current: bool,
}

crate::safe_debug!(RevisionRow { original, current });

/// The versions of a message, newest first ([`UiSource::take_revisions`]).
#[derive(Clone, PartialEq)]
pub struct RevisionList {
    /// The message.
    pub message: MessageId,
    /// Its versions, newest first; empty when the message is gone or was deleted.
    pub rows: Vec<RevisionRow>,
}

crate::safe_debug!(RevisionList { message });

/// What the details panel is told about the person it shows ([`UiSource::take_person`]).
#[derive(Clone, PartialEq)]
pub enum PersonUpdate {
    /// The page, new or fresher than the one on screen.
    Show(Box<crate::person::PersonView>),
    /// There is nothing to show any more: the chat or the account it belongs to is gone, the
    /// account cannot be used, or the core no longer knows the account. The panel closes.
    Ended,
}

impl std::fmt::Debug for PersonUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Show(view) => write!(f, "PersonUpdate::Show({view:?})"),
            Self::Ended => f.write_str("PersonUpdate::Ended"),
        }
    }
}

/// What the details panel is told about the group it shows ([`UiSource::take_group`]).
#[derive(Clone, PartialEq)]
pub enum GroupUpdate {
    /// The page, new or fresher than the one on screen.
    Show(Box<crate::group::GroupView>),
    /// There is nothing to show any more: the group is gone, its account cannot be used, or the
    /// core no longer knows the group. The panel closes.
    Ended,
}

impl std::fmt::Debug for GroupUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Show(view) => write!(f, "GroupUpdate::Show({view:?})"),
            Self::Ended => f.write_str("GroupUpdate::Ended"),
        }
    }
}

/// What an edit of a message starts from.
#[derive(Clone, PartialEq, Eq)]
pub struct EditTarget {
    /// The message.
    pub message: MessageId,
    /// Its text, or its caption (empty for files without one), as the composer edits it:
    /// plain text, each mention written out as "@Name".
    pub text: String,
    /// It is the caption of a message with files: it may be emptied, which removes it.
    pub caption: bool,
    /// The id of this offer (`CoreSource::edit_target_markdown`): the editor gives it back when
    /// it saves. 0 where the source makes no offers.
    pub offer: u64,
}

crate::safe_debug!(EditTarget {
    message,
    caption,
    offer
});

/// The end of a replace's own login ([`UiSource::take_replace_news`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceNews {
    /// The core announced the account the replace's link made.
    Answered {
        /// The replaced account.
        old: AccountId,
        /// The new account.
        new: AccountId,
    },
    /// No new account comes.
    Ended {
        /// The replaced account.
        old: AccountId,
    },
}

/// Rows and commands for the UI models.
pub trait UiSource {
    /// "Now" and the local calendar the row labels were built with.
    fn time(&self) -> TimeContext<'_>;
    /// Accounts for the drawer.
    fn accounts(&self) -> Vec<AccountRow>;
    /// Conversation-list rows passing `filter`, in list order.
    fn conversations(&self, filter: &ConversationFilter) -> Vec<ConversationRow>;
    /// How many archived chats the accounts of `filter` have (the number on the list's
    /// "Archived Chats" entry); not by the filter's query or view.
    fn archived_count(&self, filter: &ConversationFilter) -> u32 {
        let archive = ConversationFilter {
            hidden: filter.hidden.clone(),
            query: String::new(),
            archived: true,
            ..Default::default()
        };
        u32::try_from(self.conversations(&archive).len()).unwrap_or(u32::MAX)
    }
    /// Whether the accounts have answered, so the uuids of a filter's hidden set can be told
    /// from the ids of the rows (a source that knows its accounts from the start says so).
    /// Until then a non-empty hidden set lists nothing, and the shown accounts' choice
    /// ([`crate::shown_accounts`]) forgets nothing.
    fn accounts_known(&self) -> bool {
        true
    }
    /// Header of a conversation.
    fn chat(&self, id: ConversationId) -> Option<ChatHeader>;
    /// Timeline rows of a conversation, newest first.
    fn timeline(&self, id: ConversationId) -> Vec<MessageRow>;
    /// The lines under the own messages of the open conversation that are on its way, as the
    /// rows of [`timeline`](Self::timeline) would show them now: what [`Changes::waits`]
    /// asks the UI to bring up to date, row by row, without rebuilding the timeline.
    fn wait_lines(&self, _id: ConversationId) -> Vec<(MessageId, WaitLine)> {
        Vec::new()
    }
    /// The rings on the files of the open conversation's own messages that wait or upload, as
    /// the rows of [`timeline`](Self::timeline) would show them now, for the rows of the
    /// model that differ (`shown` is the model's rows, newest first; the answer is `(index,
    /// row)`): what [`Changes::uploads`] asks the UI to bring up to date, row by row, without
    /// rebuilding the timeline.
    fn upload_rows(&self, _id: ConversationId, _shown: &[MessageRow]) -> Vec<(usize, MessageRow)> {
        Vec::new()
    }
    /// Networks offered on the welcome page.
    fn networks(&self) -> Vec<NetworkChoice> {
        network_choices(&[NetworkEntry::plain(NetworkKind::Signal)], false)
    }
    /// The conversation `--page=chat` opens (the fixture's long chat); `None` for real data.
    fn demo_conversation(&self) -> Option<ConversationId> {
        None
    }
    /// Starts linking an account; returns the first step to show.
    fn start_login(&mut self, network: NetworkKind) -> Result<LoginView, SourceError>;
    /// Sends a text (optionally as a reply); the timeline shows it on the next query. The
    /// fixture returns the new row's id; the core assigns it asynchronously (`None`).
    fn send_text(
        &mut self,
        id: ConversationId,
        text: &str,
        reply_to: Option<MessageId>,
    ) -> Result<Option<MessageId>, SourceError>;

    /// Sends `paths`, any number of files of any kinds, with the composer text as `caption`
    /// (§5.8), optionally as a reply; `as_file[i]` sends file `i` as the file it is and
    /// `with_location[i]` says the user agreed that file `i` leaves with the place it holds
    /// (missing entries are `false`; the core refuses a located file without it). The core makes as many messages of them as the network needs to
    /// show every file ([`UiSource::plan_files`] says how many); the rows show them on a
    /// later query, each with its own state. Returns the id of the request: it is named
    /// again when the request ends ([`UiSource::take_finished_sends`],
    /// [`RefusedSend::request`]), until when the files must stay where they are.
    fn send_files(
        &mut self,
        _id: ConversationId,
        _paths: Vec<PathBuf>,
        _as_file: Vec<bool>,
        _with_location: Vec<bool>,
        _caption: &str,
        _reply_to: Option<MessageId>,
    ) -> Result<u64, SourceError> {
        Err(SourceError::Unavailable)
    }
    /// The oldest lot of files a `SendFiles` was refused for that was not taken yet; call
    /// until `None` ([`Changes::files`]): several lots can wait.
    fn take_refused_files(&mut self) -> Option<RefusedSend> {
        None
    }
    /// Files of sends to `conv` the core is still preparing (copying, encrypting): their
    /// messages are not in the timeline yet ([`Changes::files`] when it changes). A send
    /// counts from [`UiSource::send_files`] until the core says its messages are stored or
    /// refuses it, whichever chat is open meanwhile. Only events lost to a lagged channel end
    /// the count without an answer.
    fn preparing_files(&self, _conv: ConversationId) -> usize {
        0
    }
    /// Of [`UiSource::preparing_files`], how many the core has copied already.
    fn prepared_files(&self, _conv: ConversationId) -> usize {
        0
    }
    /// The [`UiSource::send_files`] requests that ended since the last call
    /// ([`Changes::files`]): the composer may now delete the files it made for them.
    fn take_finished_sends(&mut self) -> Vec<FinishedSend> {
        Vec::new()
    }
    /// What the network of `conv` says about files that the composer only passes on to the
    /// user (types some client will not save).
    fn strip_rules(&self, _conv: ConversationId) -> StripRules {
        StripRules::default()
    }
    /// The longest text one message of `conv` carries, in bytes, when the network states
    /// one: a longer caption goes first as several messages, and the plan needs its text.
    fn max_text_bytes(&self, _conv: ConversationId) -> Option<u32> {
        None
    }
    /// What `conv` takes as one plain file: whether a folder can go there as one archive,
    /// and how large that archive may be.
    fn archive_rule(&self, _conv: ConversationId) -> ArchiveRule {
        ArchiveRule::default()
    }
    /// The merges since the last call: `(merged away, surviving)`, oldest first
    /// ([`Changes::merged`]).
    fn take_merges(&mut self) -> Vec<(ConversationId, ConversationId)> {
        Vec::new()
    }
    /// Asks the core for the settings it keeps ([`Self::expiry_policy`]); the answer comes
    /// with [`Changes::settings`]. The settings page asks when it is shown: nothing is read
    /// for it at the start.
    fn load_settings(&mut self) {}
    /// What happens to disappearing messages whose time has come while this computer's
    /// clock is unconfirmed (§9.6), by the core's stable name of the option (`hide`, `keep`
    /// or `erase`); `None` until the core has said
    /// ([`Self::load_settings`]).
    fn expiry_policy(&self) -> Option<&'static str> {
        None
    }
    /// Chooses that option by its name. It holds at once and is stored by the core; if it
    /// cannot be stored, [`Self::expiry_policy`] reads what it was again
    /// ([`Changes::settings`]) and a notice says so. `false`: no such option, or no core.
    fn set_expiry_policy(&mut self, _name: &str) -> bool {
        false
    }
    /// Whether quiet notices (a safety number that changed, a refreshed session, a changed
    /// number, an accepted request) count for the conversation list: `Some(true)` they are
    /// shown there as any message, `Some(false)` (the default) the list shows the chat's
    /// last real message and the notice does not move it. `None` until the core has said
    /// ([`Self::load_settings`]) and for a source without the setting (the fixture).
    fn quiet_notices(&self) -> Option<bool> {
        None
    }
    /// Chooses that. It holds at once and is stored by the core, which then gives every
    /// chat the sort time that choice says; the list is read again behind the command (the
    /// order and the previews come from the core, §8.10). If it cannot be stored,
    /// [`Self::quiet_notices`] reads what it was again ([`Changes::settings`]) and a notice
    /// says so. `false`: the command did not leave (the core has stopped), or no core.
    fn set_quiet_notices(&mut self, _shown: bool) -> bool {
        false
    }
    /// Whether videos are downloaded as they arrive, and whether this computer can make their
    /// still frames. `None` until the core has said ([`Self::load_settings`]) and for a source
    /// without the setting.
    fn video_download(&self) -> Option<VideoDownload> {
        None
    }
    /// Chooses that. It holds at once and is stored by the core; if it cannot be stored,
    /// [`Self::video_download`] reads what it was again ([`Changes::settings`]) and a notice
    /// says so. `false`: the command did not leave, or the core has not said yet.
    fn set_video_download(&mut self, _on: bool) -> bool {
        false
    }
    /// Asks the core for the saved RegExp filters ([`Self::filter_rows`]); the answer comes with
    /// [`Changes::filters`]. The settings page asks when it is shown; a change of the list
    /// (`FiltersChanged`) is read again by itself.
    fn load_filters(&mut self) {}
    /// The saved filters in the user's order; `None` until the core has said and for a source
    /// without filters.
    fn filter_rows(&self) -> Option<Vec<crate::filters::FilterRow>> {
        None
    }
    /// Saves a filter: a new one (`id` `None`) or the edit of `id`. The core validates it
    /// again; a refusal comes through [`Self::take_filter_refusal`] ([`Changes::filters`]).
    /// `false`: the command did not leave.
    fn save_filter(
        &mut self,
        _id: Option<kourier_core::facade::FilterId>,
        _spec: kourier_core::facade::FilterSpec,
    ) -> bool {
        false
    }
    /// Deletes a filter. `false`: the command did not leave.
    fn delete_filter(&mut self, _id: kourier_core::facade::FilterId) -> bool {
        false
    }
    /// Moves a filter to place `to` (0 is the first). `false`: the command did not leave.
    fn move_filter(&mut self, _id: kourier_core::facade::FilterId, _to: usize) -> bool {
        false
    }
    /// The core's refusal of the last save, worded and placed under a dialog input.
    fn take_filter_refusal(&mut self) -> Option<crate::filters::FilterNote> {
        None
    }
    /// Asks how the composer's files would be sent to `conv`: how many messages, which files
    /// the network cannot take. The answer comes through [`UiSource::take_file_plan`]
    /// ([`Changes::plan`]); a newer request replaces one that is still waiting. `false`:
    /// this source cannot say.
    fn plan_files(&mut self, _conv: ConversationId, _request: PlanRequest) -> bool {
        false
    }
    /// The answer to the last [`UiSource::plan_files`], once.
    fn take_file_plan(&mut self) -> Option<PlanAnswer> {
        None
    }
    /// The serial of a [`UiSource::plan_files`] request the source could not answer, once
    /// ([`Changes::plan`]): the composer stops waiting for that plan.
    fn take_plan_failure(&mut self) -> Option<u64> {
        None
    }
    /// Asks for the versions of an edited message; the answer comes through
    /// [`UiSource::take_revisions`] ([`Changes::revisions`]). `false`: not available.
    fn request_revisions(&mut self, _message: MessageId) -> bool {
        false
    }
    /// The answer to the last [`UiSource::request_revisions`], once. While the history of a
    /// message is shown ([`UiSource::close_revisions`] ends that) a change of the open
    /// conversation asks again by itself, so another answer may follow.
    fn take_revisions(&mut self) -> Option<RevisionList> {
        None
    }
    /// The history asked for with [`UiSource::request_revisions`] is no longer shown.
    fn close_revisions(&mut self) {}

    /// Asks for the page of `user` (people pages P1): the answer comes through
    /// [`UiSource::take_person`] ([`Changes::person`]), and again whenever the contact, the
    /// chat or the groups change while the page is shown ([`UiSource::close_person`] ends that).
    /// A fresh profile is asked of the network once for each call. `origin` is the chat the
    /// panel was opened from (the open chat: the person's own 1:1 chat, or the group whose member
    /// list the page was opened from): the page ends with it, and with nothing else of the
    /// person's (a 1:1 chat of theirs that is deleted meanwhile only changes what the page
    /// offers). `false`: not available.
    fn request_person(
        &mut self,
        _account: AccountId,
        _user: UserId,
        _origin: Option<ConversationId>,
    ) -> bool {
        false
    }
    /// The newest answer to [`UiSource::request_person`], once.
    fn take_person(&mut self) -> Option<PersonUpdate> {
        None
    }
    /// The page asked for with [`UiSource::request_person`] is no longer shown.
    fn close_person(&mut self) {}

    /// A copy action about a person (the menu of a chat, an account or a member): the answer
    /// comes through [`UiSource::take_copy`] ([`Changes::copy`]). Only the newest action is
    /// answered: what the user clicked last is what lands on the clipboard. `false`: not asked.
    fn request_copy(&mut self, _part: CopyPart, _target: CopyTarget) -> bool {
        false
    }
    /// Asks the network about a group's invite link; the answer comes as a copy
    /// ([`UiSource::take_copy`]). `false`: nothing was asked.
    fn request_group_invite(
        &mut self,
        _conversation: ConversationId,
        _action: kourier_model::GroupInviteAction,
    ) -> bool {
        false
    }
    /// The answer to [`UiSource::request_copy`], once.
    fn take_copy(&mut self) -> Option<CopyUpdate> {
        None
    }

    /// Asks for the safety number of `user` (P5a, the details panel's "safety" level): the
    /// answer comes through [`UiSource::take_safety`] ([`Changes::safety`]), and again whenever
    /// the account's contacts or the accounts change while the level is shown (one query in
    /// flight; an answer equal to the one on screen hands nothing over), and after a refused
    /// Mark, Clear or Confirm of that person (with the line of [`crate::safety::refused_text`] or
    /// [`crate::safety::not_saved_text`]); a number that turned into another one under the level
    /// carries [`crate::safety::swapped_text`]; the line stays until the next click or the close.
    /// [`UiSource::close_safety`] ends that. `false`: not available.
    fn request_safety(&mut self, _account: AccountId, _user: UserId) -> bool {
        false
    }
    /// The newest answer to [`UiSource::request_safety`], once.
    fn take_safety(&mut self) -> Option<crate::safety::SafetyView> {
        None
    }
    /// The level asked for with [`UiSource::request_safety`] is no longer shown.
    fn close_safety(&mut self) {}
    /// A button of the safety-number level was pressed (P5a): `Mark` and `Clear` send
    /// `UiCommand::SetVerified`, `Confirm` sends `UiCommand::ConfirmIdentity` (BQ-2b: never a
    /// Clear), each with `key`, the key of the number ON SCREEN (the front end keeps the
    /// [`crate::safety::SafetyView`] it shows and passes its key; a key that changed meanwhile
    /// is refused by the backend and the level asks again). `false`: not available.
    fn safety_action(
        &mut self,
        _account: AccountId,
        _user: UserId,
        _action: crate::safety::SafetyAction,
        _key: kourier_model::IdentityFingerprint,
    ) -> bool {
        false
    }

    /// The chats a contact card may go to (P5c, the share picker): every chat of the list the
    /// source holds, with whether the user can send there, before the person's account and the
    /// search narrow them ([`crate::share::listed_targets`]).
    fn share_targets(&self) -> Vec<crate::share::ShareTarget> {
        Vec::new()
    }
    /// "Send" of the share picker (P5c): a contact card of `user`, a person of `account`, into
    /// `conv`. Only the core builds the card (from the contact row, with the page's number rule
    /// and the profile name) and refuses what is not allowed (another account's chat, a person
    /// without a card); a refusal arrives later as a notice. `false`: the command did not leave.
    fn send_contact(&mut self, _conv: ConversationId, _account: AccountId, _user: UserId) -> bool {
        false
    }

    /// Asks for the page of the group `conv` (people pages P2): the answer comes through
    /// [`UiSource::take_group`] ([`Changes::group`]), and again whenever the group, a member's
    /// contact or the accounts change while the page is shown ([`UiSource::close_group`] ends
    /// that). The group is the page's origin: the page ends with it. `false`: not available.
    fn request_group(&mut self, _account: AccountId, _conv: ConversationId) -> bool {
        false
    }
    /// The newest answer to [`UiSource::request_group`], once.
    fn take_group(&mut self) -> Option<GroupUpdate> {
        None
    }
    /// The page asked for with [`UiSource::request_group`] is no longer shown.
    fn close_group(&mut self) {}

    /// Shows the gallery of the chat `conv` of `account` in `slot` (people pages P4: the section
    /// of a page, the grid or the list of the level of all media): the rows come through
    /// [`UiSource::take_chat_media`] ([`Changes::chat_media`]), and again whenever the chat's
    /// messages change while the slot is open ([`UiSource::close_chat_media`] ends that); the
    /// slot ends, shown empty, with its chat (removed) and with its account (removed).
    /// `false`: not available.
    fn open_chat_media(
        &mut self,
        _slot: crate::chat_media::MediaSlot,
        _account: AccountId,
        _conv: ConversationId,
    ) -> bool {
        false
    }
    /// Opens the picture viewer's own slot ([`crate::chat_media::MediaSlot::Viewer`]) for the
    /// pictures of `message`, a message among the rows of `from` (a section or the level's grid):
    /// the whole album, read AT the message, and kept up to date as the chat changes, whatever
    /// the rows of `from` do (a section holds six squares); it is empty when the message has no
    /// picture left. The rows come through [`UiSource::take_chat_media`]; [`UiSource::close_chat_media`]
    /// ends it. `false`: the message is not among the rows of `from` (or not available).
    fn open_media_viewer(
        &mut self,
        _from: crate::chat_media::MediaSlot,
        _message: MessageId,
    ) -> bool {
        false
    }
    /// Asks for the next page of a slot of the level of all media (after its last row); a section
    /// never goes on. The rows come through [`UiSource::take_chat_media`].
    fn more_chat_media(&mut self, _slot: crate::chat_media::MediaSlot) {}
    /// The slot shows nothing any more.
    fn close_chat_media(&mut self, _slot: crate::chat_media::MediaSlot) {}
    /// What the slots changed since the last call, once per slot (the newest of each).
    fn take_chat_media(&mut self) -> Vec<crate::chat_media::MediaUpdate> {
        Vec::new()
    }

    /// What a reply to `message` quotes, for the composer's banner; `None` when the message
    /// cannot be replied to (a tombstone, a notice, a chat without replies).
    fn reply_target(&self, conv: ConversationId, message: MessageId) -> Option<QuoteBlock> {
        self.timeline(conv)
            .iter()
            .find(|r| r.message_id() == Some(message) && r.actions.reply)
            .and_then(timeline::quote_of_row)
    }
    /// What an edit of `message` starts from; `None` when it cannot be edited now.
    fn edit_target(&self, conv: ConversationId, message: MessageId) -> Option<EditTarget> {
        self.timeline(conv)
            .iter()
            .find(|r| r.message_id() == Some(message) && r.actions.edit)
            .map(|r| {
                let (text, caption) = timeline::edit_text_of_row(r);
                EditTarget {
                    message,
                    text,
                    caption,
                    offer: 0,
                }
            })
    }
    /// The newest own message of `conv` that can be edited now (Up in an empty composer).
    fn last_editable(&self, conv: ConversationId) -> Option<MessageId> {
        self.timeline(conv)
            .iter()
            .filter(|r| r.kind == RowKind::Message && r.own)
            .find(|r| r.actions.edit)
            .and_then(MessageRow::message_id)
    }
    /// Replaces the text (or the caption) of an own message with what the composer holds.
    /// `Ok(false)`: nothing to do, the text is what it was. Formatting and mentions of the
    /// message that the change did not touch are kept ([`crate::edit::EditForm`]).
    fn edit_message(
        &mut self,
        _conv: ConversationId,
        _message: MessageId,
        _text: &str,
    ) -> Result<bool, SourceError> {
        Err(SourceError::Unavailable)
    }
    /// Deletes a message, for everyone or for this account only.
    fn delete_message(&mut self, _message: MessageId, _for_everyone: bool) -> bool {
        false
    }
    /// Adds (or with `remove` takes back) our reaction `emoji` on a message.
    fn react(&mut self, _message: MessageId, _emoji: &str, _remove: bool) -> bool {
        false
    }
    /// Sends a failed own message again.
    fn retry_message(&mut self, _message: MessageId) -> bool {
        false
    }
    /// Takes back an own message nobody has yet.
    fn cancel_message(&mut self, _message: MessageId) -> bool {
        false
    }
    /// Sets the conversation's disappearing-message timer (`0` turns it off): one of the
    /// offered values, or any value of the range the chat states ([`ChatHeader::timer_range`]).
    fn set_timer(&mut self, _conv: ConversationId, _secs: u32) -> bool {
        false
    }
    /// Deletes every message of the conversation for this account; the chat stays in the
    /// list. Other people keep their copies ([`ChatHeader::deletes_sync`] says whether the
    /// account's other devices follow).
    fn clear_conversation(&mut self, _conv: ConversationId) -> bool {
        false
    }
    /// Deletes the conversation for this account: its messages and its draft; it leaves the
    /// list until its next message.
    fn delete_conversation(&mut self, _conv: ConversationId) -> bool {
        false
    }
    /// Marks everything in `conv` read, up to its newest message, because the user asked: any
    /// chat of the list, whether or not it is the open one and whether or not the window has
    /// the focus (the open chat is marked by itself only under those conditions). The core
    /// sends the read receipts and the read sync as it does for the open chat. `false`: no
    /// core.
    fn mark_read(&mut self, _conv: ConversationId) -> bool {
        false
    }
    /// What the menu of `conv` offers of Archive, Pin, Mute and Mark as Unread
    /// ([`ChatOffer`]): the chat's own account's statement, read from the core's row, in the
    /// list or not. Nothing shown for a chat the source does not know.
    fn chat_offer(&self, _conv: ConversationId) -> ChatOffer {
        ChatOffer::default()
    }
    /// Archives (`true`) or unarchives `conv`. The notice ("Chat archived") comes later, once
    /// the core's row says so ([`UiSource::take_told`]).
    fn set_archived(&mut self, _conv: ConversationId, _archived: bool) -> bool {
        false
    }
    /// Pins or unpins `conv`.
    fn set_pinned(&mut self, _conv: ConversationId, _pinned: bool) -> bool {
        false
    }
    /// Mutes `conv` until `until` (ms since the epoch; `i64::MAX` = always), or unmutes it
    /// (`None`).
    fn set_muted(&mut self, _conv: ConversationId, _until: Option<i64>) -> bool {
        false
    }
    /// Marks `conv` unread (`true`) or removes the mark. Marking the open chat unread keeps
    /// the mark until the chat is read for real.
    fn set_marked_unread(&mut self, _conv: ConversationId, _marked: bool) -> bool {
        false
    }
    /// Takes an archive back (Undo): unarchives `conv` and pins it again when the archive took
    /// a pin with it. Leaves no notice of its own.
    fn undo_archive(&mut self, _conv: ConversationId, _was_pinned: bool) -> bool {
        false
    }
    /// Turns the account's switch for writing the chat settings to its other devices on or off.
    fn set_roaming_writes(&mut self, _account: AccountId, _on: bool) -> bool {
        false
    }
    /// The short notices these changes left since the last call, in order
    /// ([`Changes::told`]).
    fn take_told(&mut self) -> Vec<ChatTold> {
        Vec::new()
    }
    /// Removes one attachment of a message for this account (the message stays).
    fn delete_attachment(&mut self, _attachment: AttachmentId) -> bool {
        false
    }
    /// Shows `message` of the open conversation: [`Changes::jump`] names it once it is among
    /// the rows (at once when it is loaded, else after the window around it arrived).
    fn jump_to(&mut self, _message: MessageId) -> Changes {
        Changes::default()
    }
    /// Loads the newest messages of the open conversation when the window ends before them.
    fn jump_to_latest(&mut self) -> Changes {
        Changes::default()
    }

    /// Opens `id` in the chat page AT `message` (a search hit), in place of
    /// [`UiSource::open_conversation`]: the window is read around the message BEFORE any page at
    /// the newest messages, so an old hit marks nothing read and sends no read receipt (critic
    /// B1); [`Changes::jump`] names the message once it is among the rows. A hit at the newest
    /// messages reads as any open does. On the open chat: a loaded row at once, else the window
    /// moves around it (as [`UiSource::jump_to`]). A message that went away meanwhile: a notice
    /// says so, then the chat opens at its newest messages as any open does. The default opens
    /// the chat and names the message when its timeline holds it.
    fn open_at(&mut self, id: ConversationId, message: MessageId) -> Changes {
        let mut ch = self.open_conversation(Some(id));
        if self
            .timeline(id)
            .iter()
            .any(|r| r.message_id() == Some(message))
        {
            ch.jump = Some(message);
        }
        ch
    }

    /// Searches the messages for `text` (as typed: the core cuts it into words), in `chat` only
    /// (`None`: every chat of every account, both views). A new text or chat replaces the search
    /// and every answer still on its way for the old one is dropped; the same text and chat again
    /// changes nothing; a text of white space alone ends the search. The rows come through
    /// [`UiSource::search_view`] ([`Changes::search`]).
    fn search_messages(&mut self, _text: &str, _chat: Option<ConversationId>) -> Changes {
        Changes::default()
    }
    /// The search field's `.*` (a regular expression) and `Aa` (match case) toggles: the mode
    /// the message search asks in; a search that runs starts again in it (R5).
    fn set_search_mode(&mut self, _regex: bool, _match_case: bool) -> Changes {
        Changes::default()
    }
    /// The compiled pattern of the running pattern search once the core answered it: the chat
    /// list's titles are filtered with it (`ConversationFilter::regex`).
    fn search_pattern(&self) -> Option<kourier_core::facade::SearchPattern> {
        None
    }
    /// The page of hits after the last row (the list scrolled to its end). `false`: no search,
    /// or no more hits.
    fn more_search(&mut self) -> bool {
        false
    }
    /// The search ended (Escape, the field emptied): nothing of it is shown or asked any more.
    fn close_search(&mut self) -> Changes {
        Changes::default()
    }
    /// What the message search shows, its rows decorated for the accounts `filter` leaves
    /// shown (the account chips, as the list's rows while searching). A hit shows only while
    /// the list holds its chat and does not call it protected (S-P, fail closed).
    fn search_view(&self, _filter: &ConversationFilter) -> SearchView {
        SearchView::default()
    }
    /// When the shown hits are read again: a change of one of their chats came (critic H5,
    /// [`crate::search::REREAD_AFTER`] after the first). The front-end arms one wake-up for it,
    /// as for [`UiSource::flags_deadline`], and calls [`UiSource::search_due`]. `None`: nothing
    /// waits.
    fn search_deadline(&self) -> Option<Instant> {
        None
    }
    /// The [`UiSource::search_deadline`] may have passed: reads the hits again if so (the
    /// answer comes as [`Changes::search`]).
    fn search_due(&mut self) -> Changes {
        Changes::default()
    }
    /// When the rows' action flags must be read again: the first edit or delete window of a
    /// loaded message ends then (the core sends no event for time). `None`: nothing ends.
    fn flags_deadline(&self) -> Option<Instant> {
        None
    }
    /// How many of the models' reads are asked of the core and not applied yet (a query in
    /// flight, or an invalidation that waits for the one in flight to be followed up): the
    /// rows on screen are going to change. A screenshot waits for 0.
    fn queries_in_flight(&self) -> usize {
        0
    }
    /// Test-only (G1h): the kinds of the open chat's timeline reads so far ("reload", "older",
    /// "newer", "around", "newest"), oldest first; empty for a source that does not keep them.
    fn timeline_fetches(&self) -> Vec<&'static str> {
        Vec::new()
    }
    /// The [`UiSource::flags_deadline`] may have passed: re-reads the open timeline if so.
    fn refresh_flags(&mut self) -> Changes {
        Changes::default()
    }

    /// What the accounts shown by `account` (`None` = all) need the user to know or do: the
    /// most pressing state among them. Never a history transfer: that is
    /// [`Self::transfer_banner`], chosen apart, so that one account's state does not hide
    /// another account's transfer.
    fn banner(&self, _account: Option<AccountId>) -> Option<Banner> {
        None
    }
    /// The history transfer the main window shows for the accounts shown by `account`
    /// (`None` = all): one that runs (after a restart in the middle of it, or once the link
    /// page was left), or one that failed and was not dismissed; a failed one before a
    /// running one, the first account among equals. Its `transfer` is the view. An account
    /// whose own state presses more than its transfer (the order of
    /// [`crate::conversations::BannerKind`]) shows that state in [`Self::banner`] and no
    /// transfer; the link page's own account shows its running transfer on the page only.
    fn transfer_banner(&self, _account: Option<AccountId>) -> Option<Banner> {
        None
    }
    /// The banners above the list for the accounts `filter` leaves shown: [`Self::banner`] and
    /// [`Self::transfer_banner`] over every account, where an account in `filter.hidden` speaks
    /// only when it needs the user (a history transfer whatever its state, or `Error`,
    /// `Restricted`, `Clock`, `Challenge`, `LoggedOut`), plus the transfer of the shown
    /// accounts alone. The default knows no hidden account: the three over all accounts.
    fn banners(&self, _filter: &ConversationFilter) -> Banners {
        Banners {
            state: self.banner(None),
            transfer: self.transfer_banner(None),
            shown_transfer: self.transfer_banner(None),
        }
    }
    /// "Link again" for a logged-out account: starts its login; returns the first step.
    fn relink(&mut self, _account: AccountId) -> Result<LoginView, SourceError> {
        Err(SourceError::Unavailable)
    }
    /// Switches the link page to another way of linking the same network (`qr`, `pair-code`):
    /// the running login is stopped and the other flow starts at once, with no question (the
    /// person did not leave the page). Returns the first view of the new login; a second call
    /// while it has shown no step changes nothing. `Unavailable`: no login, a flow the network
    /// does not offer, or a step where the page offers no switch.
    fn switch_login_flow(&mut self, _flow: &str) -> Result<LoginView, SourceError> {
        Err(SourceError::Unavailable)
    }
    /// Restarts an account the supervisor gave up on.
    fn restart_account(&mut self, _account: AccountId) -> bool {
        false
    }
    /// Hands the network what the browser gave back after the user solved the account's
    /// challenge (the solution token or the whole redirect link). A secret: never logged.
    fn submit_challenge(&mut self, _account: AccountId, _answer: &str) -> bool {
        false
    }
    /// The account that waits for a solved challenge, whatever the banner shows (another
    /// account's more pressing state may be in front of it): where an answer that comes back
    /// from the browser by itself goes.
    fn challenged_account(&self) -> Option<AccountId> {
        None
    }

    /// "Continue Without History": ends the wait for the history of `account`, or its
    /// download. `false` when its transfer cannot be skipped now (none runs, or it is being
    /// read). The view stays until the backend reports the end, and that end is not
    /// announced: the user asked for it.
    fn skip_transfer(&mut self, _account: AccountId) -> bool {
        false
    }
    /// "Dismiss" on the banner of a failed history transfer: the banner goes and the
    /// backend forgets the failure. `false` when `account` shows none.
    fn dismiss_transfer(&mut self, _account: AccountId) -> bool {
        false
    }
    /// What the user is told once about transfers that ended ([`Changes::transfer`]): "the
    /// message history was transferred", or that it was not when this UI did not skip it.
    /// Taken once; the dismissal went to the backend when the notice was made.
    fn take_transfer_notices(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// "Transfer History from Phone…" of an account, and "Try Again…" on the banner of a
    /// failed transfer: the question to put before anything happens. `None`: the account
    /// does not exist (any more) or is being removed. Nothing is sent; the source remembers
    /// that the question is open ([`Self::confirm_replace`], [`Self::cancel_replace`]).
    fn ask_replace(&mut self, _account: AccountId) -> Option<ReplaceQuestion> {
        None
    }
    /// The user confirmed the question about `account`: the account is removed from this
    /// computer and a new account of the same network is linked (the first step to show is
    /// returned; the link page opens). It answers the question that [`Self::ask_replace`]
    /// opened last and only that: without an open question, for a second confirmation of
    /// the same one, and for a question about another account than the open one (a dialog
    /// that outlived its question), nothing is removed and the answer is
    /// [`SourceError::Unavailable`].
    fn confirm_replace(&mut self, _account: AccountId) -> Result<LoginView, SourceError> {
        Err(SourceError::Unavailable)
    }
    /// The user closed the question without confirming: nothing happens.
    fn cancel_replace(&mut self) {}
    /// What became of the login of a confirmed replace, once, in order: its new account's id
    /// (the choice of shown accounts passes to it) or its end without an account (cancelled,
    /// failed, lost with the core's channel; also after the announcement: the announced
    /// account's link cancelled or failed, or the account gone before it was visible).
    fn take_replace_news(&mut self) -> Vec<ReplaceNews> {
        Vec::new()
    }

    /// "Remove Account…" (`AccountAction::Remove`) or "Unlink…" (`AccountAction::Unlink`) of an
    /// account: the question to put first. `None`: the account does not exist (any more), is
    /// being removed, or does not offer the action (an account that is logged out or still
    /// linking cannot be unlinked). Nothing is sent; the source remembers which question is
    /// open, and opening it closes any other question about an account.
    fn ask_account_action(
        &mut self,
        _account: AccountId,
        _action: AccountAction,
    ) -> Option<ReplaceQuestion> {
        None
    }
    /// The user confirmed the open question about `account` and `action`: the command goes
    /// out, alone (no other login is cancelled, nothing is linked). Only that very question,
    /// and only once: anything else sends nothing and answers `false`.
    fn confirm_account_action(&mut self, _account: AccountId, _action: AccountAction) -> bool {
        false
    }
    /// The question about an account action was closed without confirming.
    fn cancel_account_action(&mut self) {}
    /// What the user is told once about the device of an account that was removed or
    /// unlinked ([`crate::Changes::account_notice`]). Taken once.
    fn take_logout_notices(&mut self) -> Vec<LogoutNotice> {
        Vec::new()
    }

    /// Downloads an attachment the policy left for a click, or retries a failed download.
    fn download_attachment(&mut self, _id: AttachmentId) -> bool {
        false
    }
    /// Asks for a plaintext copy of a downloaded attachment (GIFs, voice notes, "open"); the
    /// answer comes later through [`UiSource::take_media`].
    fn open_media(&mut self, _id: AttachmentId) -> bool {
        false
    }
    /// The view of an opened copy closed (one call per answered open).
    fn close_media(&mut self, _id: AttachmentId) {}
    /// Asks the name `id` is offered under in the "Save As" dialog; the answer comes later through
    /// [`UiSource::take_saves`] as [`SaveAnswer::Suggested`] (or, when the attachment is gone,
    /// as a [`SaveAnswer::Done`] that failed).
    fn ask_save(&mut self, _id: AttachmentId) -> bool {
        false
    }
    /// Saves `id` as the file `name` in `dir` (the user's choice in the dialog, which asked
    /// about replacing): `name` is used EXACTLY as given, replacing a file of that name (it is
    /// never cleaned on the way: the dialog's question was about this very name, and the
    /// writer alone refuses a name that is no file name). The answer comes through
    /// [`UiSource::take_saves`].
    fn save_to(&mut self, _id: AttachmentId, _dir: PathBuf, _name: String) -> bool {
        false
    }
    /// Saves every one of `ids` into `dir` under the name it is offered with, never replacing a
    /// file (a clash gets " (1)", " (2)"): ONE [`SaveAnswer::Done`] when the last one ended.
    fn save_all(&mut self, _ids: Vec<AttachmentId>, _dir: PathBuf) -> bool {
        false
    }
    /// The name "Save as Markdown…" offers for the message `id` of the open chat
    /// ([`crate::save_name::markdown_name`]); `None` when the row is not loaded or does not offer
    /// the entry.
    fn markdown_name(&self, _id: MessageId) -> Option<String> {
        None
    }
    /// What "Save as Markdown…" writes for `id`, looked at NOW (when the dialog is accepted): the
    /// row must still be loaded with its `save_markdown` flag true (a message deleted, turned
    /// view-once or gone while the dialog stood gives `None` and no file), and an edit made while
    /// the dialog was open is the text that is written. The CHAT's verdict (Export Selected's
    /// `export_off`) is the caller's to ask again.
    fn markdown_job(&self, _id: MessageId) -> Option<MarkdownJob> {
        None
    }
    /// The answers to the save calls since the last call, in the order they came.
    fn take_saves(&mut self) -> Vec<SaveAnswer> {
        Vec::new()
    }
    /// Answers to [`UiSource::open_media`] since the last call, in the order the opens were
    /// asked for.
    fn take_media(&mut self) -> Vec<MediaAnswer> {
        Vec::new()
    }

    /// Asks the core to read and parse the 3D model `id` for the viewer; the answer comes later
    /// through [`UiSource::take_models`] (flagged as `Changes::media`).
    fn open_model(&mut self, _id: AttachmentId) -> bool {
        false
    }
    /// Answers to [`UiSource::open_model`] since the last call.
    fn take_models(&mut self) -> Vec<ModelAnswer> {
        Vec::new()
    }

    /// Whether the first answers arrived (the UI picks its start page then).
    fn loaded(&self) -> bool {
        true
    }
    /// Whether `id` is (still) the open conversation.
    fn is_open(&self, _id: ConversationId) -> bool {
        true
    }
    /// Opens `id` in pane `slot` (0..[`crate::core_source::MAX_PANES`]), at `at` when given.
    /// The pane in hand: as `open_conversation` / `open_at`; a parked slot: a visit; a slot with
    /// no pane: a new pane (the empty pane in hand is re-keyed when no pane holds a chat). The
    /// focus does not move. A chat another pane shows is refused (nothing changes). A source
    /// without panes does nothing.
    fn open_in_pane(&mut self, _slot: u8, _id: ConversationId, _at: Option<MessageId>) -> Changes {
        Changes::default()
    }
    /// Closes pane `slot`. Closing the pane in hand brings the parked pane of the lowest slot
    /// into hand; without parked panes it closes the open chat.
    fn close_pane(&mut self, _slot: u8) -> Changes {
        self.open_conversation(None)
    }
    /// Focuses pane `slot` ([`Changes::pane`]); `None`: the focused group shows no chat
    /// (Settings, a viewer): the pane in hand stays in hand, nothing marks read, presence has
    /// no `visible`.
    fn focus_pane(&mut self, _slot: Option<u8>) -> Changes {
        Changes::default()
    }
    /// The two panes `a` and `b` exchange slot numbers; rows, queries and trackers stay with
    /// their chats ([`Changes::pane`]).
    fn swap_slots(&mut self, _a: u8, _b: u8) -> Changes {
        Changes::default()
    }
    /// The slot of the pane that shows `id`.
    fn pane_of(&self, id: ConversationId) -> Option<u8> {
        self.is_open(id).then_some(0)
    }
    /// Every pane with a chat, by slot.
    fn panes(&self) -> Vec<(u8, ConversationId)> {
        Vec::new()
    }
    /// Lends the getters and the paging calls to the pane in `slot` until
    /// [`UiSource::end_visit`] (no mark-read, no presence meanwhile). No effect for the pane
    /// in hand or a slot with no pane.
    fn visit_pane(&mut self, _slot: u8) {}
    /// Ends a visit ([`UiSource::visit_pane`]).
    fn end_visit(&mut self) {}
    /// The front-end says which slots are on screen (a narrow window shows one): the
    /// notification rule counts their chats only while shown.
    fn set_shown_slots(&mut self, _slots: &[u8]) -> Changes {
        Changes::default()
    }

    // The next five are the two-pane Qt layer's calls, thin wrappers over the slot-based ones
    // above; L3 replaces that layer and removes them.

    /// Two-pane layer: a pane shows `id`: focus it; else open it in slot 1 (creating the pane)
    /// and focus it.
    fn open_side(&mut self, _id: ConversationId) -> Changes {
        Changes::default()
    }
    /// Two-pane layer: [`UiSource::focus_pane`] of `Some(pane)`.
    fn activate_pane(&mut self, _pane: u8) -> Changes {
        Changes::default()
    }
    /// Two-pane layer: [`UiSource::swap_slots`] of 0 and 1.
    fn swap_sides(&mut self) -> Changes {
        Changes::default()
    }
    /// The focused pane's slot.
    fn active_pane(&self) -> u8 {
        0
    }
    /// Two-pane layer: whether there is more than one pane.
    fn side_open(&self) -> bool {
        false
    }
    /// Two-pane layer: every slot shown, or only the slot in hand.
    fn set_side_shown(&mut self, _shown: bool) -> Changes {
        Changes::default()
    }
    /// What the source already holds about each chat for its tab (title, avatar, colour,
    /// unread), one entry per id, from its own list rows: unfiltered by the list's search, the
    /// archive view or the hidden accounts, no core query. `None` for a chat the source holds no
    /// row of (the list has not answered yet, or the chat is gone). A source with no list says
    /// `None` for all.
    fn tab_rows(&self, ids: &[ConversationId]) -> Vec<Option<crate::layout::TabFacts>> {
        vec![None; ids.len()]
    }
    /// The account of chat `id` from the source's own list (no core query); `None` for a chat it holds
    /// no row of. A restored group page asks for its page through it.
    fn chat_account(&self, _id: ConversationId) -> Option<AccountId> {
        None
    }
    /// Takes one core event (§8.5).
    fn on_event(&mut self, _event: &UiEvent) -> Changes {
        Changes::default()
    }
    /// Re-reads everything visible (after the event channel lagged).
    fn reload(&mut self) -> Changes {
        Changes::ALL
    }
    /// Opens a conversation in the chat page (`None` closes it).
    fn open_conversation(&mut self, _id: Option<ConversationId>) -> Changes {
        Changes {
            timeline: true,
            header: true,
            ..Changes::default()
        }
    }
    /// "Read more" on a long text of the open conversation: shows one step more of `message`
    /// ([`Changes::timeline`] when its row changed). The shown length is forgotten when
    /// another conversation is opened.
    fn read_more(&mut self, _message: MessageId) -> Changes {
        Changes::default()
    }
    /// Copy as Text of the selection mode: the text of the messages `ids` of `conv` goes
    /// through the copy channel ([`UiSource::take_copy`], [`Changes::copy`]), oldest first
    /// ([`crate::selection::copy_text`]). A core-backed source asks the core for the messages
    /// by id, so the answer may come later.
    fn copy_selected(&mut self, _conv: ConversationId, _ids: Vec<MessageId>) -> Changes {
        Changes::default()
    }
    /// Save as Markdown of the selection mode: the messages `ids` of `conv` are read like Copy as
    /// Text reads them and written by [`crate::markdown::write_selection`]; the answer comes
    /// through [`UiSource::take_markdown_selected`] ([`Changes::markdown_selected`]), later for a
    /// core-backed source.
    fn markdown_selected(&mut self, _conv: ConversationId, _ids: Vec<MessageId>) -> Changes {
        Changes::default()
    }
    /// The answer to [`UiSource::markdown_selected`], once.
    fn take_markdown_selected(&mut self) -> Option<SelectionMarkdown> {
        None
    }
    /// Export Selected, the bar's button: asks for the plan of the messages `ids` of `conv`; the
    /// dialog's numbers come through [`UiSource::take_export`]. Refused (nothing happens) while
    /// an export is under way.
    fn export_plan(&mut self, _conv: ConversationId, _ids: Vec<MessageId>) -> Changes {
        Changes::default()
    }
    /// The dialog's Export…: the ticks are taken and the save dialog's name follows
    /// ([`crate::export::flow::ExportUpdate::SaveName`]); `false` when no dialog stands.
    fn export_choose(&mut self, _ticks: crate::export::Ticks) -> bool {
        false
    }
    /// The dialog, or the save dialog after it, closed with no answer: the plan is dropped.
    fn export_abandon(&mut self) {}
    /// The save dialog's folder and file name: the job a worker thread runs
    /// ([`crate::export::flow::ExportJob::run`]), then [`UiSource::export_built`].
    fn export_target(
        &mut self,
        _dir: PathBuf,
        _name: String,
    ) -> Option<crate::export::flow::ExportJob> {
        None
    }
    /// The worker's documents: the export command goes out.
    fn export_built(&mut self, _built: crate::export::flow::ExportBuilt) -> Changes {
        Changes::default()
    }
    /// Cancel, at any stage.
    fn export_cancel(&mut self) -> Changes {
        Changes::default()
    }
    /// An export runs: the plan is asked for, the documents are made or the archive is written
    /// (the button is off and the bar shows progress). Not while the dialog or the save dialog
    /// stands: nothing runs then, and a second plan is refused anyway.
    fn export_busy(&self) -> bool {
        false
    }
    /// The dialog's numbers for these ticks (JSON, numbers and sizes only), from the plan the
    /// open dialog holds; `None` while no dialog stands.
    fn export_numbers(&self, _ticks: crate::export::Ticks) -> Option<String> {
        None
    }
    /// What the export flow has to tell, in order.
    fn take_export(&mut self) -> Vec<crate::export::flow::ExportUpdate> {
        Vec::new()
    }

    /// Forward, the dialog: opens it for the messages `messages` of `source`. The view arrives
    /// through [`UiSource::take_forward`] as [`crate::forward::ForwardUpdate::Dialog`].
    fn forward_open(&mut self, _source: ConversationId, _messages: Vec<MessageId>) -> Changes {
        Changes::default()
    }
    /// Every chat of the list as a forward target, before
    /// [`crate::forward::listed_forward_targets`] narrows them.
    fn forward_targets(&self) -> Vec<crate::forward::ForwardTarget> {
        Vec::new()
    }
    /// The dialog's ticked chats changed: the plan is asked again (the newest ticks win).
    fn forward_tick(&mut self, _targets: Vec<ConversationId>) -> Changes {
        Changes::default()
    }
    /// The dialog's Forward: starts a job and returns its request id; `None` when the forward
    /// may not go.
    fn forward_send(
        &mut self,
        _look: kourier_core::facade::ForwardLook,
        _comment: &str,
    ) -> Option<u64> {
        None
    }
    /// The dialog closed without Forward.
    fn forward_abandon(&mut self) {}
    /// The answer to [`crate::forward::ForwardUpdate::AskWithout`]: `send` goes on without the
    /// files the network no longer has, else the job ends.
    fn forward_without(&mut self, _request: u64, _send: bool) -> Changes {
        Changes::default()
    }
    /// Cancel of a running forward job (downloads it asked stay).
    fn forward_cancel(&mut self, _request: u64) -> Changes {
        Changes::default()
    }
    /// The rows the picture look of job `request` draws (F7): the going messages as the open
    /// timeline builds its rows, newest first (empty: none).
    fn forward_render_rows(&self, _request: u64) -> Vec<MessageRow> {
        Vec::new()
    }
    /// The pictures the front end rendered for
    /// [`crate::forward::ForwardUpdate::RenderPictures`] (empty: none could be made).
    fn forward_pictures(&mut self, _request: u64, _paths: Vec<std::path::PathBuf>) -> Changes {
        Changes::default()
    }
    /// THE CONTRACT with the split-view line: stages a forward of `messages` of `source` into
    /// `target`'s composer. `false` when the chat cannot take it or none of the messages may be
    /// forwarded. One staged forward per target; a new one replaces the old.
    fn stage_forward(
        &mut self,
        _target: ConversationId,
        _source: ConversationId,
        _messages: Vec<MessageId>,
    ) -> bool {
        false
    }
    /// The staged forward of `conv`, for the composer's card.
    fn forward_of(&self, _conv: ConversationId) -> Option<crate::forward::StagedForward> {
        None
    }
    /// Changes the staged forward's look.
    fn set_forward_look(
        &mut self,
        _conv: ConversationId,
        _look: kourier_core::facade::ForwardLook,
    ) -> bool {
        false
    }
    /// Drops the staged forward (and cancels its job).
    fn drop_forward(&mut self, _conv: ConversationId) -> bool {
        false
    }
    /// Sends the staged forward with `comment` (the composer's text): a job with that one
    /// target; the stage stays, waiting, until the job ends.
    fn send_staged_forward(&mut self, _conv: ConversationId, _comment: &str) -> bool {
        false
    }
    /// The Settings default look (from the `forward-look` pref).
    fn set_forward_default(&mut self, _look: kourier_core::facade::ForwardLook) {}
    /// The look a new forward starts with (`Header` until set).
    fn forward_default(&self) -> kourier_core::facade::ForwardLook {
        kourier_core::facade::ForwardLook::Header
    }
    /// What the forward flow tells the window.
    fn take_forward(&mut self) -> Vec<crate::forward::ForwardUpdate> {
        Vec::new()
    }
    /// Loads the page before the oldest loaded row; `false` when there is none.
    fn fetch_older(&mut self) -> bool {
        false
    }
    /// Loads the page after the newest loaded row; `false` when there is none.
    fn fetch_newer(&mut self) -> bool {
        false
    }
    /// Paging state of the open timeline.
    fn paging(&self) -> Paging {
        Paging::default()
    }
    /// The login step to show, while linking.
    fn login_view(&self) -> Option<LoginView> {
        None
    }
    /// The network of the login in progress (the link page shows its icon and its steps).
    fn login_network(&self) -> Option<NetworkKind> {
        None
    }
    /// Answers an input login step with `(field id, value)` pairs.
    fn submit_login(&mut self, _values: Vec<(String, String)>) -> Result<(), SourceError> {
        Err(SourceError::Unavailable)
    }
    /// Abandons the login. It may end a replace ([`Self::take_replace_news`]): the front-end
    /// reads the accounts after it.
    fn cancel_login(&mut self) {}
    /// The question to put before an action that would abandon the login in progress
    /// ([`Self::cancel_login`] would stop it: a link not taken by the core yet, e.g. one
    /// waiting at its QR code). `None`: nothing would be lost, go on without asking.
    fn abandon_question(&self) -> Option<AbandonQuestion> {
        None
    }
    /// The question to put before the application quits (`buttons.md` F8): while a history
    /// transfer runs or a new link still fetches its contacts and groups. `None`: quit at once.
    fn quit_question(&self) -> Option<AbandonQuestion> {
        None
    }
    /// Window focus and whether the chat page is on screen (notifications, read markers).
    /// The colors the person gave accounts (uuid to `#rrggbb`); the others have their network's.
    fn set_account_tints(
        &mut self,
        _tints: std::collections::HashMap<kourier_model::AccountUuid, String>,
    ) -> Changes {
        Changes::default()
    }

    /// How the conversation list is ordered and labelled (the preferences `drafts-on-top`,
    /// `show-account-tags` and `account-tags`).
    fn set_list_look(&mut self, _look: ListLook) -> Changes {
        Changes::default()
    }

    fn set_presence(&mut self, _focused: bool, _chat_visible: bool) -> Changes {
        Changes::default()
    }
    /// Stores the composer text of a conversation being left (empty clears it).
    fn save_draft(&mut self, _id: ConversationId, _text: &str) {}
    /// The draft of a conversation (this session).
    fn draft(&self, _id: ConversationId) -> String {
        String::new()
    }
    /// The user typed (`true`) or stopped (`false`) in a conversation's composer.
    fn set_typing(&mut self, _id: ConversationId, _on: bool) {}
    /// A short notice for the composer ("Sending is not available yet"); empty for none.
    fn notice(&self) -> String {
        String::new()
    }
    /// The message the notice is about, when the notice offers "Delete for Everyone" for it
    /// (the X came after the message went out: "Already sent"); `None` for every other notice.
    fn notice_message(&self) -> Option<MessageId> {
        None
    }
    /// Hides the notice.
    fn clear_notice(&mut self) {}
    /// Expires timed state (typing indicators).
    fn tick(&mut self) -> Changes {
        Changes::default()
    }
    /// Whether [`UiSource::tick`] has work (a timer should run).
    fn has_timers(&self) -> bool {
        false
    }
    /// Unread messages of the conversations that are not muted (the taskbar badge and the
    /// tray's attention state); a conversation marked unread counts as one.
    fn unread_total(&self) -> u32 {
        self.conversations(&ConversationFilter::default())
            .iter()
            .filter(|c| !c.muted)
            .map(|c| c.unread.max(u32::from(c.marked_unread)))
            .fold(0, u32::saturating_add)
    }
}

/// The fixture data set as a source (`--fixture`, tests, screenshots).
pub struct FixtureSource {
    fixture: Fixture,
    /// The message search asked last: the text and the one chat (G1g).
    search: Option<(String, Option<ConversationId>)>,
    /// What its answers say of the index: `(ready, percent)`.
    search_index: (bool, u8),
    /// The answer of the last Copy as Text, until it is taken.
    copied: Option<crate::person::CopyUpdate>,
    /// The answer of the last Save as Markdown of the selection, until it is taken.
    markdown_answer: Option<SelectionMarkdown>,
}

impl FixtureSource {
    /// The standard fixture.
    pub fn new() -> Result<Self, SourceError> {
        Ok(Self {
            fixture: Fixture::build().map_err(|_| SourceError::InvalidFixture)?,
            search: None,
            search_index: (true, 100),
            copied: None,
            markdown_answer: None,
        })
    }

    /// The data behind the source.
    pub fn fixture(&self) -> &Fixture {
        &self.fixture
    }

    /// What the search's answers say of the index from now on (the page that shows an index
    /// still being filled: `false`, `40`; critic M2, no hold needed).
    pub fn set_search_index(&mut self, ready: bool, percent: u8) {
        self.search_index = (ready, percent.min(100));
    }
}

/// The hits of the fixture for `text` in `chat` (or every chat), newest first: the messages
/// whose text, caption or file name holds a word that starts with each typed word (letters and
/// digits, any case). Not the core's rules (`search::normalize`): enough for the fixture's pages.
/// A snippet is the piece on one line, cut around the first match as the core cuts it (40
/// characters before, 120 in all); a piece with spoilers or mentions is shown whole or not at
/// all (no cut moves its ranges).
fn fixture_hits(fixture: &Fixture, text: &str, chat: Option<ConversationId>) -> Vec<SearchHit> {
    let terms: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let words = |s: &str| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in s.char_indices() {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(i),
                (false, Some(st)) => {
                    out.push((st, i));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(st) = start {
            out.push((st, s.len()));
        }
        out
    };
    let holds = |s: &str, term: &str| {
        words(s)
            .iter()
            .any(|(a, b)| s[*a..*b].to_lowercase().starts_with(term))
    };
    let mut hits = Vec::new();
    for c in &fixture.conversations {
        if c.protected || chat.is_some_and(|only| only != c.id) {
            continue;
        }
        for m in fixture.messages.get(&c.id).into_iter().flatten() {
            if m.deleted.is_some() || m.view_once {
                continue;
            }
            let names: Vec<kourier_model::Text>;
            let mut pieces: Vec<(&kourier_model::Text, Option<u32>)> = Vec::new();
            match &m.body {
                kourier_model::Body::Text(t) => pieces.push((t, None)),
                kourier_model::Body::Media {
                    attachments,
                    caption,
                } => {
                    if let Some(t) = caption {
                        pieces.push((t, None));
                    }
                    names = attachments
                        .iter()
                        .map(|a| {
                            kourier_model::Text::plain(a.file_name.clone().unwrap_or_default())
                        })
                        .collect();
                    for (i, t) in names.iter().enumerate() {
                        pieces.push((t, u32::try_from(i).ok()));
                    }
                }
                _ => continue,
            }
            let Some((piece, file)) = pieces
                .into_iter()
                .find(|(t, _)| terms.iter().all(|term| holds(&t.body, term)))
            else {
                continue;
            };
            let Some(snippet) = fixture_snippet(piece, file, &terms, &words) else {
                continue;
            };
            let author = m.origin.author().cloned();
            hits.push(SearchHit {
                message: m.id,
                conv: c.id,
                account: c.account,
                sort_key: m.sort_key,
                sent_at: m.sent_at,
                own: m.origin.is_own(),
                author_name: author
                    .as_ref()
                    .and_then(|a| fixture.names.get(a))
                    .map(|n| kourier_model::Redacted::new(n.to_owned())),
                author,
                snippet,
            });
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse((h.sort_key, h.message)));
    hits.truncate(kourier_core::facade::MAX_SEARCH_PAGE as usize);
    hits
}

/// The fixture's snippet of `piece` (see [`fixture_hits`]).
fn fixture_snippet(
    piece: &kourier_model::Text,
    file: Option<u32>,
    terms: &[String],
    words: &dyn Fn(&str) -> Vec<(usize, usize)>,
) -> Option<Snippet> {
    let (text, ranges) = if piece.ranges.is_empty() {
        let line = crate::names::single_line(&piece.body);
        let first = words(&line)
            .into_iter()
            .find(|(a, b)| {
                let w = line[*a..*b].to_lowercase();
                terms.iter().any(|t| w.starts_with(t.as_str()))
            })
            .map_or(0, |(a, _)| a);
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let at = chars.iter().position(|(i, _)| *i == first).unwrap_or(0);
        let from = at.saturating_sub(40);
        let to = (from + 120).min(chars.len());
        let start = chars.get(from).map_or(line.len(), |(i, _)| *i);
        let end = chars.get(to).map_or(line.len(), |(i, _)| *i);
        let mut text = String::new();
        if start > 0 {
            text.push('\u{2026}');
        }
        text.push_str(&line[start..end]);
        if end < line.len() {
            text.push('\u{2026}');
        }
        (text, Vec::new())
    } else if piece.body.chars().count() <= 120 && !piece.body.contains(['\n', '\t', '\r']) {
        (
            piece.body.clone(),
            piece
                .ranges
                .iter()
                .filter(|r| {
                    matches!(
                        r.kind,
                        kourier_model::RangeKind::Spoiler
                            | kourier_model::RangeKind::Mention(_)
                            | kourier_model::RangeKind::MentionAll
                    )
                })
                .cloned()
                .collect(),
        )
    } else {
        return None;
    };
    let spoiled = |a: usize, b: usize| {
        ranges.iter().any(|r: &kourier_model::TextRange| {
            r.kind == kourier_model::RangeKind::Spoiler
                && (r.start as usize) <= b
                && a <= (r.start + r.len) as usize
        })
    };
    let marks = words(&text)
        .into_iter()
        .filter(|(a, b)| {
            let w = text[*a..*b].to_lowercase();
            terms.iter().any(|t| w.starts_with(t.as_str())) && !spoiled(*a, *b)
        })
        .map(|(a, b)| SnippetMark {
            start: u32::try_from(a).unwrap_or(u32::MAX),
            len: u32::try_from(b - a).unwrap_or(0),
        })
        .collect();
    Some(Snippet {
        text,
        marks,
        ranges,
        file,
    })
}

impl UiSource for FixtureSource {
    fn time(&self) -> TimeContext<'_> {
        TimeContext::new(self.fixture.now_ms, &self.fixture.calendar)
    }

    fn accounts(&self) -> Vec<AccountRow> {
        self.fixture.account_rows()
    }

    fn conversations(&self, filter: &ConversationFilter) -> Vec<ConversationRow> {
        let hidden = filter.resolve(
            self.fixture.accounts.iter().map(|(a, _, _)| (a.id, a.uuid)),
            self.accounts_known(),
        );
        self.fixture.listed_rows(filter, &hidden, &self.time())
    }

    fn chat(&self, id: ConversationId) -> Option<ChatHeader> {
        self.fixture.chat_header(id, &self.time())
    }

    fn timeline(&self, id: ConversationId) -> Vec<MessageRow> {
        self.fixture.timeline_rows(id, &self.time())
    }

    fn copy_selected(&mut self, conv: ConversationId, ids: Vec<MessageId>) -> Changes {
        let rows: Vec<MessageRow> = self
            .timeline(conv)
            .into_iter()
            .filter(|r| r.message_id().is_some_and(|m| ids.contains(&m)))
            .collect();
        let text = crate::selection::copy_text(&rows, &self.time());
        self.copied = Some(crate::selection::copied(&text));
        Changes {
            copy: true,
            ..Changes::default()
        }
    }

    fn take_copy(&mut self) -> Option<crate::person::CopyUpdate> {
        self.copied.take()
    }

    fn markdown_selected(&mut self, conv: ConversationId, ids: Vec<MessageId>) -> Changes {
        let rows: Vec<MessageRow> = self
            .timeline(conv)
            .into_iter()
            .filter(|r| r.message_id().is_some_and(|m| ids.contains(&m)))
            .collect();
        let time = self.time();
        let written = crate::markdown::write_selection(
            &rows,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
            &crate::names::NameMap::new(),
            &time,
        );
        self.markdown_answer = Some(match rows.last() {
            Some(oldest) if !written.text.is_empty() => SelectionMarkdown::Ready {
                conv,
                ids: ids.clone(),
                name: kourier_model::Redacted::new(crate::save_name::selection_markdown_name(
                    "Chat",
                    oldest.sent_at,
                    self.time().calendar,
                )),
                text: kourier_model::Redacted::new(written.text),
                lost_styles: written.lost_styles,
            },
            _ => SelectionMarkdown::Empty,
        });
        Changes {
            markdown_selected: true,
            ..Changes::default()
        }
    }

    fn take_markdown_selected(&mut self) -> Option<SelectionMarkdown> {
        self.markdown_answer.take()
    }

    fn demo_conversation(&self) -> Option<ConversationId> {
        Some(self.fixture.long_chat)
    }

    fn share_targets(&self) -> Vec<crate::share::ShareTarget> {
        let time = self.time();
        self.fixture
            .conversation_rows(&time)
            .into_iter()
            .map(|r| crate::share::ShareTarget {
                can_send: self
                    .fixture
                    .chat_header(r.id, &time)
                    .is_none_or(|h| h.cannot_send.is_empty()),
                id: r.id,
                account: r.account,
                title: r.title,
                avatar_url: r.avatar_url,
                is_self: r.is_self,
                archived: r.archived,
                pinned_order: r.pinned_order,
                last_activity: r.last_activity,
            })
            .collect()
    }

    fn start_login(&mut self, network: NetworkKind) -> Result<LoginView, SourceError> {
        if network != NetworkKind::Signal {
            return Err(SourceError::Unavailable);
        }
        Ok(crate::login::login_view(&self.fixture.login_qr(), network))
    }

    fn send_text(
        &mut self,
        id: ConversationId,
        text: &str,
        reply_to: Option<MessageId>,
    ) -> Result<Option<MessageId>, SourceError> {
        let text = crate::composer::outgoing_text(text).ok_or(SourceError::Empty)?;
        self.fixture.send_text(id, text, reply_to).map(Some)
    }

    fn search_messages(&mut self, text: &str, chat: Option<ConversationId>) -> Changes {
        if text.trim().is_empty() {
            return self.close_search();
        }
        let asked = Some((text.to_owned(), chat));
        if self.search == asked {
            return Changes::default();
        }
        self.search = asked;
        Changes {
            search: true,
            ..Changes::default()
        }
    }

    fn close_search(&mut self) -> Changes {
        Changes {
            search: self.search.take().is_some(),
            ..Changes::default()
        }
    }

    fn search_view(&self, filter: &ConversationFilter) -> SearchView {
        let Some((text, chat)) = &self.search else {
            return SearchView::default();
        };
        let time = self.time();
        let hidden = filter.resolve(
            self.fixture.accounts.iter().map(|(a, _, _)| (a.id, a.uuid)),
            self.accounts_known(),
        );
        let table = self.fixture.account_table(&hidden, true);
        let chats = self.fixture.conversation_rows(&time);
        let hits = fixture_hits(&self.fixture, text, *chat);
        let rows = crate::search::hit_rows(
            &hits,
            |conv| chats.iter().find(|c| c.id == conv && !c.protected).cloned(),
            &table,
            &self.fixture.names,
            &time,
        );
        SearchView {
            active: true,
            chat: *chat,
            rows,
            more: false,
            loading: false,
            index_ready: self.search_index.0,
            index_percent: self.search_index.1,
            capped: false,
            answered: true,
            chat_gone: chat.is_some_and(|c| !chats.iter().any(|x| x.id == c)),
            refusal: String::new(),
        }
    }
}

/// A first-run source: no accounts, nothing to show (until S4 wires the core).
pub struct EmptySource {
    calendar: SystemUtc,
    now_ms: i64,
}

/// UTC calendar used by [`EmptySource`] (it has no rows to label).
struct SystemUtc;

impl Calendar for SystemUtc {
    fn utc_offset_s(&self, _ts_ms: i64) -> i32 {
        0
    }
}

impl EmptySource {
    /// An empty source at `now_ms`.
    pub fn new(now_ms: i64) -> Self {
        Self {
            calendar: SystemUtc,
            now_ms,
        }
    }
}

impl UiSource for EmptySource {
    fn time(&self) -> TimeContext<'_> {
        TimeContext::new(self.now_ms, &self.calendar)
    }

    fn accounts(&self) -> Vec<AccountRow> {
        Vec::new()
    }

    fn conversations(&self, _filter: &ConversationFilter) -> Vec<ConversationRow> {
        Vec::new()
    }

    fn chat(&self, _id: ConversationId) -> Option<ChatHeader> {
        None
    }

    fn timeline(&self, _id: ConversationId) -> Vec<MessageRow> {
        Vec::new()
    }

    fn start_login(&mut self, _network: NetworkKind) -> Result<LoginView, SourceError> {
        Err(SourceError::Unavailable)
    }

    fn send_text(
        &mut self,
        _id: ConversationId,
        _text: &str,
        _reply_to: Option<MessageId>,
    ) -> Result<Option<MessageId>, SourceError> {
        Err(SourceError::UnknownConversation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{ListOp, RoleSet, diff};
    use crate::timeline::{Receipt, RowKey};

    #[test]
    fn sending_appends_a_pending_row_at_the_bottom() {
        let mut src = FixtureSource::new().expect("fixture");
        let conv = src.fixture().long_chat;
        let before = src.timeline(conv);
        let id = src
            .send_text(conv, "  hello\r\n", None)
            .expect("send")
            .expect("fixture ids");
        let after = src.timeline(conv);
        assert_eq!(after[0].key, RowKey::Message(id));
        assert_eq!(after[0].receipt, Receipt::Pending);
        let ops = diff(
            &before,
            &after,
            |r| r.key,
            |a, b| RoleSet::EMPTY.with_if(0, a != b),
        );
        assert_eq!(ops.first(), Some(&ListOp::Insert { at: 0, n: 1 }));
        assert_eq!(src.send_text(conv, " \n", None), Err(SourceError::Empty));
        assert_eq!(
            src.send_text(ConversationId(999), "x", None),
            Err(SourceError::UnknownConversation)
        );
    }

    #[test]
    fn conversation_list_follows_activity() {
        let mut src = FixtureSource::new().expect("fixture");
        let all = ConversationFilter::default();
        let rows = src.conversations(&all);
        let last = rows.last().expect("rows").id;
        src.send_text(last, "bump", None).expect("send");
        let rows = src.conversations(&all);
        let pinned = rows.iter().take_while(|r| r.pinned()).count();
        assert_eq!(
            rows[pinned].id, last,
            "the bumped chat is first after the pins"
        );
        assert_eq!(rows[pinned].preview, "bump");
        assert_eq!(rows[pinned].preview_author, "You");
        assert_eq!(rows[pinned].preview_source, crate::PreviewSource::Own);
    }
}

/// The preferences that shape the conversation list ([`UiSource::set_list_look`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListLook {
    /// A chat left with a draft sorts by the draft's time while that is newer than its last
    /// message ("Move chats with a draft to the top").
    pub drafts_on_top: bool,
    /// The rows show their account's tag or name ("Show account tags in the chat list"); off,
    /// no row names its account.
    pub show_tags: bool,
    /// The tags the person gave accounts; an account without one shows its name.
    pub tags: std::collections::HashMap<kourier_model::AccountUuid, String>,
}

impl Default for ListLook {
    fn default() -> Self {
        Self {
            drafts_on_top: true,
            show_tags: true,
            tags: std::collections::HashMap::new(),
        }
    }
}
